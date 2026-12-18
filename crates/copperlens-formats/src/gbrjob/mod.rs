//! gbrjob 解析（JSON 与 Gerber 语法）。所有者：TASK-008
//!
//! - 两种语法按去掉 UTF-8 BOM 与前导空白后的首字节分派：`{` → JSON（Gerber Job Format），
//!   否则 → Gerber 属性语法（Eagle 9 的 `%TF.FileFunction,JobInfo*%` + `%TJ.…*%`）；
//! - 长度只取 JSON 数值原文，经 `parse_json_decimal` → `decimal_to_nm(d, LengthUnit::Mm)`
//!   （D2：唯一换算；JOB 单位为 mm）得到整数 nm，不经二进制浮点，也不经通用 JSON 值类型；
//! - 按条件写出的字段用 Option 表示：None = 文件未声明，不等于 false（absent ≠ false）；
//! - `TJ.B_Owner` 一律替换为 `"<redacted>"`，G04 注释不保存（PITFALLS J5）；
//! - job 中 Path 与包内文件的匹配需要整个包的文件列表，见 [`paths::match_paths`]。

mod gerber_syntax;
mod json;
pub mod paths;

use serde::Serialize;

use copperlens_model::diag::{
    assign_ids, cap_per_code, sort_diagnostics, Diagnostic, GbrJobCode, DIAG_PER_CODE_MAX,
};
use copperlens_model::nm::Nm;
use copperlens_model::source::{FileOverride, FormatKind, SourceFile, Span};

use crate::importer::Importer;

/// job 文件的语法。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GbrJobSyntax {
    /// JSON（Gerber Job Format）。
    Json,
    /// Gerber 属性语法（`%TF.…*%` / `%TJ.…*%`）。
    GerberAttributes,
}

/// `Header.GenerationSoftware`（Gerber 语法为 `TF.GenerationSoftware` 的前 3 个字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GenerationSoftware {
    pub vendor: Option<String>,
    pub application: Option<String>,
    pub version: Option<String>,
}

/// `FilesAttributes[]` 的一项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobFile {
    /// Path 原文（相对 job 文件所在位置，分隔符可能是 `\`）。
    pub path: String,
    pub file_function: Option<String>,
    pub file_polarity: Option<String>,
    /// 该项（JSON 对象）在 job 文件中的位置。
    pub span: Span,
}

/// `MaterialStackup[]` 的一层。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StackupLayer {
    /// `Type`。
    pub layer_type: Option<String>,
    pub name: Option<String>,
    pub color: Option<String>,
    pub thickness: Option<Nm>,
    pub material: Option<String>,
}

/// Gerber 语法 job 中的一个 `TF.` / `TJ.` 属性。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobAttribute {
    /// 属性名，含 `TF.` / `TJ.` 前缀（例如 `"TJ.B_LayerNum"`）。
    pub name: String,
    /// 名称之后按逗号切分的字段原文（`TJ.B_Owner` 为 `["<redacted>"]`）。
    pub fields: Vec<String>,
    pub span: Span,
}

/// 解析后的 job 文件。所有 Option 字段为 None 表示文件未声明，不等于 false。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GbrJobDoc {
    pub syntax: GbrJobSyntax,
    pub generation_software: Option<GenerationSoftware>,
    pub size_x: Option<Nm>,
    pub size_y: Option<Nm>,
    pub layer_number: Option<u32>,
    pub board_thickness: Option<Nm>,
    pub finish: Option<String>,
    pub impedance_controlled: Option<bool>,
    pub castellated: Option<bool>,
    pub press_fit: Option<bool>,
    pub edge_plating: Option<bool>,
    pub edge_connector: Option<bool>,
    pub edge_connector_bevelled: Option<bool>,
    /// JSON 的 `FilesAttributes[]`；Gerber 语法为空。
    pub files: Vec<JobFile>,
    /// JSON 的 `MaterialStackup[]`；未声明（含 Gerber 语法）为 None。
    pub material_stackup: Option<Vec<StackupLayer>>,
    /// Gerber 语法的全部 `TF.` / `TJ.` 属性（按出现顺序）；JSON 为空。
    pub attributes: Vec<JobAttribute>,
}

impl GbrJobDoc {
    /// 什么都没有声明的文档。
    fn empty(syntax: GbrJobSyntax) -> GbrJobDoc {
        GbrJobDoc {
            syntax,
            generation_software: None,
            size_x: None,
            size_y: None,
            layer_number: None,
            board_thickness: None,
            finish: None,
            impedance_controlled: None,
            castellated: None,
            press_fit: None,
            edge_plating: None,
            edge_connector: None,
            edge_connector_bevelled: None,
            files: Vec::new(),
            material_stackup: None,
            attributes: Vec::new(),
        }
    }
}

/// 解析 job 文件：去掉 UTF-8 BOM 与前导空白后首字节为 `{` → JSON，否则 → Gerber 语法。
///
/// 返回 None 表示整个文件无法解释（JSON 不是合法 UTF-8 / JSON），原因在诊断中；
/// 每个 (file, code) 只保留排序后的前 DIAG_PER_CODE_MAX 条，其余以 gbrjob_diagnostics_suppressed
/// 计数；诊断已按 `sort_diagnostics` 排序并分配 id。
pub fn parse(file: &SourceFile) -> (Option<GbrJobDoc>, Vec<Diagnostic>) {
    let start = bom_len(&file.bytes);
    let body = &file.bytes[start..];
    let (doc, mut diags) = if body.trim_ascii_start().first() == Some(&b'{') {
        match std::str::from_utf8(body) {
            Ok(text) => json::parse(file, text),
            Err(e) => {
                let at = start + e.valid_up_to();
                let message = format!("job file is not valid UTF-8 (first invalid byte at {at})");
                let diag = Diagnostic::new(GbrJobCode::JsonInvalid, message)
                    .with_span(LineStarts::new(&file.bytes).span(file, at, at));
                (None, vec![diag])
            }
        }
    } else {
        gerber_syntax::parse(file)
    };
    sort_diagnostics(&mut diags);
    // gbrjob 诊断都不阻断任何输出，所以只截断、不折叠
    let (mut diags, suppressed) = cap_per_code(diags, DIAG_PER_CODE_MAX);
    diags.extend(
        suppressed
            .iter()
            .map(|s| s.to_diagnostic(GbrJobCode::DiagnosticsSuppressed)),
    );
    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);
    (doc, diags)
}

/// gbrjob 的 Importer：KIND = GbrJob，import 委托 [`parse`]（job 文件没有覆盖参数）。
pub struct GbrJobImporter;

impl Importer for GbrJobImporter {
    type FormatDoc = GbrJobDoc;
    const KIND: FormatKind = FormatKind::GbrJob;

    fn import(
        file: &SourceFile,
        _overrides: &[FileOverride],
    ) -> (Option<GbrJobDoc>, Vec<Diagnostic>) {
        parse(file)
    }
}

/// 开头 UTF-8 BOM 的长度（0 或 3）。
fn bom_len(bytes: &[u8]) -> usize {
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    }
}

/// 行首偏移表：只按 `\n` 分行（单独的 `\r` 不算换行，与 gerber 的 LineIndex 不同）。
/// 每次解析建一次，span 用二分查找定位行，成本与 span 个数 × log(行数) 成正比。
pub(crate) struct LineStarts {
    /// 第 i 行（从 0 起）的首字节偏移；starts[0] = 0。
    starts: Vec<usize>,
}

impl LineStarts {
    pub(crate) fn new(bytes: &[u8]) -> LineStarts {
        let mut starts = vec![0];
        starts.extend(
            bytes
                .iter()
                .enumerate()
                .filter(|&(_, &b)| b == b'\n')
                .map(|(i, _)| i + 1),
        );
        LineStarts { starts }
    }

    /// file 中 `[start, end)` 的 span：line 按 `\n` 计数，col 为行内字节列，均从 1 起。
    pub(crate) fn span(&self, file: &SourceFile, start: usize, end: usize) -> Span {
        let start = start.min(file.bytes.len());
        let end = end.clamp(start, file.bytes.len());
        // starts[0] = 0 <= start，所以 line >= 1
        let line = self.starts.partition_point(|&s| s <= start);
        let line_start = self.starts[line - 1];
        Span {
            path: file.path.clone(),
            byte_start: to_u64(start),
            byte_end: to_u64(end),
            line: u32::try_from(line).unwrap_or(u32::MAX),
            col: u32::try_from(start - line_start + 1).unwrap_or(u32::MAX),
        }
    }
}

fn to_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// 字段原文是否为 `[0-9]+` 且不超过 u32::MAX。
fn parse_count(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}
