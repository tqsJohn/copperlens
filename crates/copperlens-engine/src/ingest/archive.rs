//! zip 内存读取与预算。所有者：TASK-008（ingest 子模块）
//!
//! 只在内存中读取，不解压落盘。每个条目先用 by_index_raw 读元数据并检查名称、类型与声明值，
//! 再用 by_index + take(上限 + 1) 读入，按实际长度复查单文件、压缩比与累计预算。

use std::collections::BTreeSet;
use std::io::Cursor;

use zip::result::ZipResult;
use zip::{CompressionMethod, ZipArchive};

use copperlens_model::diag::{Diagnostic, IngestCode};
use copperlens_model::error::ErrorCode;
use copperlens_model::source::NameEncoding;

use super::{diagnostic, names, read_capped, Budget, IngestError, Leaf};

/// 内容以 zip 魔数开头（本地文件头 `PK\x03\x04` 或空归档的目录结尾 `PK\x05\x06`）。
pub(super) fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

/// zip 通用位标志 bit 11（Language encoding flag，名称为 UTF-8）。
const UTF8_NAME_FLAG: u16 = 0x0800;

/// 一个条目的元数据（by_index_raw，不解压）。
struct EntryMeta {
    raw_name: Vec<u8>,
    /// `ZipFile::name()`：合法 UTF-8 原样，否则按 CP437 解码。
    decoded_name: String,
    utf8_flag: bool,
    is_dir: bool,
    is_symlink: bool,
    encrypted: bool,
    size: u64,
    compressed_size: u64,
    stored: bool,
}

fn entry_meta(archive: &mut ZipArchive<Cursor<&[u8]>>, index: usize) -> ZipResult<EntryMeta> {
    let entry = archive.by_index_raw(index)?;
    Ok(EntryMeta {
        raw_name: entry.name_raw().to_vec(),
        decoded_name: entry.name()?.into_owned(),
        utf8_flag: entry.flags().as_u16() & UTF8_NAME_FLAG != 0,
        is_dir: entry.is_dir(),
        is_symlink: entry.is_symlink(),
        encrypted: entry.encrypted(),
        size: entry.size(),
        compressed_size: entry.compressed_size(),
        stored: entry.compression() == CompressionMethod::Stored,
    })
}

/// 展开内存中的 zip：label 是它的 path，chain 是它自己的 archive_chain，depth 从 1 起（顶层 zip
/// 为 1）。成员 path 为 `"<label>!/<规范化成员名>"`，archive_chain 为 chain + [label]；成员内容
/// 仍是 zip 时以 depth + 1 递归，不作为文件输出。
pub(super) fn expand_zip(
    label: &str,
    bytes: &[u8],
    depth: u32,
    chain: &[String],
    budget: &mut Budget,
    out: &mut Vec<Leaf>,
    diags: &mut Vec<Diagnostic>,
) -> Result<(), IngestError> {
    let limits = budget.limits;
    if depth > limits.max_zip_depth {
        return Err(IngestError::new(
            ErrorCode::ResourceLimit,
            format!(
                "{label}: zip nesting depth {depth} exceeds the limit {}",
                limits.max_zip_depth
            ),
        ));
    }
    let unreadable = |what: String| IngestError::new(ErrorCode::InputUnreadable, what);
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| unreadable(format!("{label}: cannot read the zip archive: {e}")))?;
    if archive.has_duplicate_names() {
        return Err(unreadable(format!(
            "{label}: the zip archive lists the same member name more than once"
        )));
    }
    budget.charge_entries(archive.len(), label)?;

    let prefix = format!("{label}!");
    let mut member_chain = chain.to_vec();
    member_chain.push(label.to_owned());
    let mut seen = BTreeSet::new();

    for index in 0..archive.len() {
        let meta = entry_meta(&mut archive, index)
            .map_err(|e| unreadable(format!("{label}: cannot read zip member #{index}: {e}")))?;
        if meta.is_dir {
            continue;
        }
        let (name, name_encoding, guessed) =
            names::decode_entry_name(&meta.raw_name, meta.utf8_flag, &meta.decoded_name);
        let rel = names::normalize_member(&name).map_err(|why| {
            unreadable(format!("{label}: unsafe zip member name {name:?}: {why}"))
        })?;
        if !seen.insert(rel.clone()) {
            return Err(unreadable(format!(
                "{label}: more than one zip member normalizes to {rel:?}"
            )));
        }
        let path = names::join(&prefix, &rel);
        if guessed {
            diags.push(name_guess_diagnostic(&path, &meta.raw_name, name_encoding));
        }
        if names::is_resource_fork(&rel) {
            let message = "macOS resource fork (__MACOSX/ or ._*) skipped";
            diags.push(diagnostic(IngestCode::ResourceForkSkipped, &path, message));
            continue;
        }
        if meta.is_symlink {
            let message = "zip symbolic link member not followed; skipped";
            diags.push(diagnostic(IngestCode::SymlinkSkipped, &path, message));
            continue;
        }
        if meta.encrypted {
            return Err(unreadable(format!("{path}: encrypted zip member")));
        }

        // 声明值：单文件 → 压缩比 → 累计
        budget.check_file(&path, meta.size)?;
        check_ratio(&path, meta.size, &meta, limits.max_ratio)?;
        budget.check_total(&path, meta.size)?;

        // 实际值：最多读到上限 + 1 字节
        let data = {
            let member = archive
                .by_index(index)
                .map_err(|e| unreadable(format!("{path}: cannot open the zip member: {e}")))?;
            read_capped(member, budget.read_cap(), meta.size)
                .map_err(|e| unreadable(format!("{path}: cannot decompress: {e}")))?
        };
        let actual = u64::try_from(data.len()).unwrap_or(u64::MAX);
        budget.check_file(&path, actual)?;
        check_ratio(&path, actual, &meta, limits.max_ratio)?;
        budget.charge_bytes(&path, actual)?;

        if is_zip(&data) {
            expand_zip(&path, &data, depth + 1, &member_chain, budget, out, diags)?;
        } else {
            out.push(Leaf {
                path,
                raw_name: meta.raw_name,
                name_encoding,
                archive_chain: member_chain.clone(),
                bytes: data,
            });
        }
    }
    Ok(())
}

/// 压缩成员：size 不得超过 max_ratio × max(compressed_size, 1)；Stored 成员不检查。
fn check_ratio(path: &str, size: u64, meta: &EntryMeta, max_ratio: u64) -> Result<(), IngestError> {
    if meta.stored || size <= max_ratio.saturating_mul(meta.compressed_size.max(1)) {
        return Ok(());
    }
    Err(IngestError::new(
        ErrorCode::ResourceLimit,
        format!(
            "{path}: {size} bytes from {} compressed bytes exceeds the compression ratio limit {max_ratio}:1",
            meta.compressed_size
        ),
    ))
}

/// 名称编码是猜测的：message 写明解码方式与原始字节十六进制。
fn name_guess_diagnostic(path: &str, raw: &[u8], encoding: NameEncoding) -> Diagnostic {
    let how = match encoding {
        NameEncoding::Cp437 => "zip member name is not valid UTF-8; decoded as CP437",
        _ => "zip member name is valid UTF-8 but not flagged as UTF-8 (bit 11); decoded as UTF-8",
    };
    let message = format!("{how} (raw bytes {})", names::hex(raw));
    diagnostic(IngestCode::NameEncodingGuessed, path, message)
}
