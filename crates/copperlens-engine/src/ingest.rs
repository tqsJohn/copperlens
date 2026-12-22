//! L0 ingest（zip / 目录 / 文件、预算、去重、排序、嗅探）。所有者：TASK-008
//!
//! [`ingest_paths`] 把文件、目录与 zip（含嵌套）读成 [`SourceFile`] 列表（ARCHITECTURE F2 L0）：
//!
//! - 只在内存中读取，不解压落盘；受 [`IngestLimits`] 约束，检查顺序为“条目数 → 声明值 → 实际
//!   读取值 → 累计值”，任一超限立即返回 resource_limit，不继续读取；
//! - path 不含绝对路径或输入的父目录：普通文件 → `"<basename>"`；目录 → `"<目录 basename>/<相对
//!   路径>"`（basename 不存在时，例如输入 "."，直接用相对路径）；zip 成员 → `"<zip 的 path>!/<成员
//!   路径>"`，嵌套 zip 继续追加 `"!/"`；分隔符统一为 `/`；archive_chain 依次记录外层 zip 的 path；
//!   raw_name 为原始名称字节（文件系统输入为 path 对应的各段原始字节，zip 成员为 `name_raw()`）；
//! - zip 按魔数（`PK\x03\x04` / `PK\x05\x06`）判定，不看扩展名；
//! - 收尾：按 path 的 UTF-8 字节序排序 → 按 SHA-256 去重（保留排序最前者，其余发
//!   ingest_duplicate_content）→ 依次分配 SourceFileId(0..) → 按内容嗅探 format（无法识别的文件
//!   保留并发 ingest_unrecognized_file）。
//!
//! 致命错误（[`IngestError`]）与诊断分开（ARCHITECTURE F8）：输入不存在 → input_not_found；
//! 顶层输入 basename 重复 → invalid_args；读失败、zip 无法解析、成员名不安全、加密成员、规范化后
//! path 重复 → input_unreadable；超出预算 → resource_limit。跳过并发诊断：资源分叉
//! （`__MACOSX/` 下或 basename 以 `._` 开头）、符号链接（不跟随；顶层输入本身可以是符号链接）；
//! zip 目录成员直接忽略。诊断的 span 为 `{path: 该文件 path, byte 0, line 1, col 1}`，都不填
//! affected_outputs。

mod archive;
mod names;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use copperlens_formats::sniff::detect;
use copperlens_model::diag::{assign_ids, sort_diagnostics, Diagnostic, IngestCode};
use copperlens_model::error::ErrorCode;
use copperlens_model::source::{NameEncoding, SourceFile, SourceFileId, Span};

/// ingest 的资源预算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IngestLimits {
    /// 条目数上限：每个读入内存的磁盘文件计 1，每个 zip（含嵌套）另计其全部条目（`archive.len()`）。
    pub max_entries: usize,
    /// 累计读入内存的字节上限（磁盘文件 + 解压后的 zip 成员，含嵌套 zip 容器）。
    pub max_total_bytes: u64,
    /// 单个文件或 zip 成员（解压后）的字节上限。
    pub max_file_bytes: u64,
    /// 压缩成员的解压比上限：size ≤ max_ratio × max(compressed_size, 1)。
    pub max_ratio: u64,
    /// zip 嵌套深度上限（顶层 zip 为 1）。
    pub max_zip_depth: u32,
}

/// 默认预算。
pub const DEFAULT_LIMITS: IngestLimits = IngestLimits {
    max_entries: 4096,
    max_total_bytes: 512 * 1024 * 1024,
    max_file_bytes: 128 * 1024 * 1024,
    max_ratio: 200,
    max_zip_depth: 2,
};

/// 因内容（SHA-256）重复而丢弃的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    pub path: String,
    /// 保留的那份。
    pub kept: SourceFileId,
}

/// ingest 的结果：按 path 字节序排列、已去重并嗅探格式的文件，丢弃的重复文件，与 ingest 诊断（已
/// 排序并分配 id）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingested {
    pub files: Vec<SourceFile>,
    pub duplicates: Vec<Duplicate>,
    pub diagnostics: Vec<Diagnostic>,
}

/// ingest 的致命错误；与 CommandError { code, message } 字段同名同型（转换由 load.rs 实现）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestError {
    pub code: ErrorCode,
    pub message: String,
}

impl IngestError {
    fn new(code: ErrorCode, message: impl Into<String>) -> IngestError {
        IngestError {
            code,
            message: message.into(),
        }
    }
}

/// 读入全部输入（规则见模块文档）。
pub fn ingest_paths(inputs: &[PathBuf], limits: &IngestLimits) -> Result<Ingested, IngestError> {
    // 先检查全部输入（不存在 / 标签重复），再读取内容
    let mut labels = BTreeSet::new();
    let mut checked = Vec::with_capacity(inputs.len());
    for input in inputs {
        let label_raw = input
            .file_name()
            .map(|name| name.as_encoded_bytes().to_vec())
            .unwrap_or_default();
        let label = String::from_utf8_lossy(&label_raw).into_owned();
        // 跟随顶层符号链接
        let meta = fs::metadata(input).map_err(|e| match e.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => IngestError::new(
                ErrorCode::InputNotFound,
                format!("input {label:?} does not exist"),
            ),
            _ => IngestError::new(
                ErrorCode::InputUnreadable,
                format!("input {label:?} cannot be accessed: {e}"),
            ),
        })?;
        if !labels.insert(label.clone()) {
            return Err(IngestError::new(
                ErrorCode::InvalidArgs,
                format!("more than one input is named {label:?}; package paths would collide"),
            ));
        }
        checked.push((input, label_raw, meta));
    }

    let mut budget = Budget {
        limits,
        entries: 0,
        total_bytes: 0,
    };
    let mut leaves = Vec::new();
    let mut diags = Vec::new();
    for (input, label_raw, meta) in checked {
        if meta.is_dir() {
            walk_dir(input, &label_raw, &mut budget, &mut leaves, &mut diags)?;
        } else if meta.is_file() {
            read_disk_file(input, label_raw, &mut budget, &mut leaves, &mut diags)?;
        } else {
            let label = String::from_utf8_lossy(&label_raw);
            return Err(IngestError::new(
                ErrorCode::InputUnreadable,
                format!("input {label:?} is neither a regular file nor a directory"),
            ));
        }
    }
    finish(leaves, diags)
}

/// 收集阶段的一个文件（排序、去重、嗅探之前）。
struct Leaf {
    path: String,
    raw_name: Vec<u8>,
    name_encoding: NameEncoding,
    archive_chain: Vec<String>,
    bytes: Vec<u8>,
}

/// 预算账本：先检查、通过后才扣减；超限立即返回 resource_limit。
struct Budget<'l> {
    limits: &'l IngestLimits,
    entries: usize,
    total_bytes: u64,
}

impl Budget<'_> {
    fn charge_entries(&mut self, count: usize, path: &str) -> Result<(), IngestError> {
        let next = self.entries.saturating_add(count);
        if next > self.limits.max_entries {
            return Err(IngestError::new(
                ErrorCode::ResourceLimit,
                format!(
                    "{path}: the input has more than {} entries (files and zip members)",
                    self.limits.max_entries
                ),
            ));
        }
        self.entries = next;
        Ok(())
    }

    /// 单文件（或解压后的成员）字节数。
    fn check_file(&self, path: &str, size: u64) -> Result<(), IngestError> {
        if size > self.limits.max_file_bytes {
            return Err(IngestError::new(
                ErrorCode::ResourceLimit,
                format!(
                    "{path}: {size} bytes exceeds the per-file limit of {} bytes",
                    self.limits.max_file_bytes
                ),
            ));
        }
        Ok(())
    }

    /// 读入 size 字节后累计值是否仍在预算内（不扣减）。
    fn check_total(&self, path: &str, size: u64) -> Result<(), IngestError> {
        if self.total_bytes.saturating_add(size) > self.limits.max_total_bytes {
            return Err(IngestError::new(
                ErrorCode::ResourceLimit,
                format!(
                    "{path}: reading {size} more bytes exceeds the total limit of {} bytes",
                    self.limits.max_total_bytes
                ),
            ));
        }
        Ok(())
    }

    fn charge_bytes(&mut self, path: &str, size: u64) -> Result<(), IngestError> {
        self.check_total(path, size)?;
        self.total_bytes += size;
        Ok(())
    }

    /// 下一次读取最多需要的字节数：单文件上限与剩余累计额度中的较小者（实际读到它 + 1 字节）。
    fn read_cap(&self) -> u64 {
        let remaining = self.limits.max_total_bytes.saturating_sub(self.total_bytes);
        self.limits.max_file_bytes.min(remaining)
    }
}

/// 读到 EOF，但最多 cap + 1 字节（多出的 1 字节用来发现超限）；size_hint 只用于预分配。
fn read_capped(reader: impl Read, cap: u64, size_hint: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(usize::try_from(size_hint.min(cap)).unwrap_or(0));
    reader.take(cap.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// ingest 诊断：span 为该文件 byte 0（line 1、col 1）。
fn diagnostic(code: IngestCode, path: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, message).with_span(Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    })
}

/// 文件系统名称 → path（不是合法 UTF-8 时有损解码并发 ingest_name_encoding_guessed）。
fn fs_path(raw: &[u8], diags: &mut Vec<Diagnostic>) -> String {
    let path = String::from_utf8_lossy(raw).into_owned();
    if std::str::from_utf8(raw).is_err() {
        let message = format!(
            "file name is not valid UTF-8; invalid bytes are shown as U+FFFD (raw bytes {})",
            names::hex(raw)
        );
        diags.push(diagnostic(IngestCode::NameEncodingGuessed, &path, message));
    }
    path
}

/// 读入一个磁盘文件（raw 为其 path 的原始字节）；zip 交给 archive 展开，其他作为文件输出。
fn read_disk_file(
    fs_file: &Path,
    raw: Vec<u8>,
    budget: &mut Budget,
    leaves: &mut Vec<Leaf>,
    diags: &mut Vec<Diagnostic>,
) -> Result<(), IngestError> {
    let path = fs_path(&raw, diags);
    if names::is_resource_fork(&path) {
        let message = "macOS resource fork (__MACOSX/ or ._*) skipped";
        diags.push(diagnostic(IngestCode::ResourceForkSkipped, &path, message));
        return Ok(());
    }
    budget.charge_entries(1, &path)?;
    let unreadable = |e: io::Error| {
        IngestError::new(
            ErrorCode::InputUnreadable,
            format!("{path}: cannot read: {e}"),
        )
    };
    let file = fs::File::open(fs_file).map_err(unreadable)?;
    let declared = file.metadata().map_err(unreadable)?.len();
    budget.check_file(&path, declared)?;
    budget.check_total(&path, declared)?;
    let bytes = read_capped(file, budget.read_cap(), declared).map_err(unreadable)?;
    let actual = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    budget.check_file(&path, actual)?;
    budget.charge_bytes(&path, actual)?;

    if archive::is_zip(&bytes) {
        archive::expand_zip(&path, &bytes, 1, &[], budget, leaves, diags)
    } else {
        leaves.push(Leaf {
            path,
            raw_name: raw,
            name_encoding: NameEncoding::FileSystem,
            archive_chain: Vec::new(),
            bytes,
        });
        Ok(())
    }
}

/// 用显式栈遍历目录（目录项按名称字节序处理）；不跟随目录内的符号链接。
fn walk_dir(
    root: &Path,
    label_raw: &[u8],
    budget: &mut Budget,
    leaves: &mut Vec<Leaf>,
    diags: &mut Vec<Diagnostic>,
) -> Result<(), IngestError> {
    let mut stack = vec![(root.to_path_buf(), label_raw.to_vec())];
    while let Some((dir, dir_raw)) = stack.pop() {
        let unreadable = |e: io::Error| {
            let shown = if dir_raw.is_empty() {
                ".".into()
            } else {
                String::from_utf8_lossy(&dir_raw)
            };
            IngestError::new(
                ErrorCode::InputUnreadable,
                format!("{shown}: cannot list the directory: {e}"),
            )
        };
        let mut entries = Vec::new();
        for entry in fs::read_dir(&dir).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let file_type = entry.file_type().map_err(unreadable)?;
            let raw = names::join_raw(&dir_raw, entry.file_name().as_encoded_bytes());
            entries.push((raw, entry.path(), file_type));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        let mut subdirs = Vec::new();
        for (raw, fs_entry, file_type) in entries {
            if file_type.is_dir() {
                subdirs.push((fs_entry, raw));
            } else if file_type.is_symlink() {
                let path = fs_path(&raw, diags);
                let message = "symbolic link inside a directory input not followed; skipped";
                diags.push(diagnostic(IngestCode::SymlinkSkipped, &path, message));
            } else if file_type.is_file() {
                read_disk_file(&fs_entry, raw, budget, leaves, diags)?;
            } else {
                let path = String::from_utf8_lossy(&raw);
                return Err(IngestError::new(
                    ErrorCode::InputUnreadable,
                    format!("{path}: neither a regular file nor a directory"),
                ));
            }
        }
        // 逆序入栈，使子目录按名称顺序出栈
        stack.extend(subdirs.into_iter().rev());
    }
    Ok(())
}

/// 排序、检查 path 唯一、SHA-256 去重、分配 id、嗅探格式，诊断排序并分配 id。
fn finish(mut leaves: Vec<Leaf>, mut diags: Vec<Diagnostic>) -> Result<Ingested, IngestError> {
    leaves.sort_by(|a, b| a.path.cmp(&b.path));
    if let Some(pair) = leaves.windows(2).find(|pair| pair[0].path == pair[1].path) {
        return Err(IngestError::new(
            ErrorCode::InputUnreadable,
            format!("more than one input file has the path {:?}", pair[0].path),
        ));
    }

    let mut first_by_hash: BTreeMap<[u8; 32], usize> = BTreeMap::new();
    let mut files: Vec<SourceFile> = Vec::with_capacity(leaves.len());
    let mut duplicates = Vec::new();
    for leaf in leaves {
        let sha256: [u8; 32] = Sha256::digest(&leaf.bytes).into();
        if let Some(&kept) = first_by_hash.get(&sha256) {
            let message = format!(
                "same content (SHA-256) as {}; this copy is dropped",
                files[kept].path
            );
            diags.push(diagnostic(
                IngestCode::DuplicateContent,
                &leaf.path,
                message,
            ));
            duplicates.push(Duplicate {
                path: leaf.path,
                kept: files[kept].id,
            });
            continue;
        }
        let id = u32::try_from(files.len()).map_err(|_| {
            IngestError::new(ErrorCode::ResourceLimit, "too many input files to number")
        })?;
        let format = detect(&leaf.bytes);
        if format.is_none() {
            let message =
                "format not recognized from the content; the file is kept without a format";
            diags.push(diagnostic(
                IngestCode::UnrecognizedFile,
                &leaf.path,
                message,
            ));
        }
        first_by_hash.insert(sha256, files.len());
        files.push(SourceFile {
            id: SourceFileId(id),
            path: leaf.path,
            raw_name: leaf.raw_name,
            name_encoding: leaf.name_encoding,
            archive_chain: leaf.archive_chain,
            sha256,
            bytes: leaf.bytes,
            format,
        });
    }

    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);
    Ok(Ingested {
        files,
        duplicates,
        diagnostics: diags,
    })
}
