//! JSON 语法的 job（Gerber Job Format 2020.08，KiCad 5.1+）。所有者：TASK-008
//!
//! 逐层用借用的 `Option<&RawValue>` 私有结构读取已知键，其他键忽略：
//! `Header.GenerationSoftware{Vendor, Application, Version}`、
//! `GeneralSpecs{Size{X, Y}, LayerNumber, BoardThickness, Finish, ImpedanceControlled, Castellated,
//! Press-fit, EdgePlating, EdgeConnector, EdgeConnectorBevelled}`、
//! `FilesAttributes[]{Path, FileFunction, FilePolarity}`、
//! `MaterialStackup[]{Type, Name, Color, Thickness, Material}`。
//!
//! - 键缺失或值为 null → None（absent ≠ false）；类型不符 → gbrjob_value_type_invalid，字段为 None；
//! - 长度取 `RawValue::get()` 原文 → `parse_json_decimal` → `decimal_to_nm(d, LengthUnit::Mm)`，
//!   错误映射到 decimal_syntax_invalid / decimal_out_of_range；
//! - 值的 span 由原文切片相对输入文本的字节偏移得到（`&RawValue` 借用自同一输入）。

use serde::Deserialize;
use serde_json::value::RawValue;

use copperlens_model::decimal::{decimal_to_nm, parse_json_decimal, DecimalError, LengthUnit};
use copperlens_model::diag::{CommonCode, Diagnostic, GbrJobCode};
use copperlens_model::nm::Nm;
use copperlens_model::source::{SourceFile, Span};

use super::{
    parse_count, GbrJobDoc, GbrJobSyntax, GenerationSoftware, JobFile, LineStarts, StackupLayer,
};

#[derive(Deserialize)]
struct Root<'a> {
    #[serde(rename = "Header", borrow, default)]
    header: Option<&'a RawValue>,
    #[serde(rename = "GeneralSpecs", borrow, default)]
    general_specs: Option<&'a RawValue>,
    #[serde(rename = "FilesAttributes", borrow, default)]
    files_attributes: Option<&'a RawValue>,
    #[serde(rename = "MaterialStackup", borrow, default)]
    material_stackup: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Header<'a> {
    #[serde(rename = "GenerationSoftware", borrow, default)]
    generation_software: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Software<'a> {
    #[serde(rename = "Vendor", borrow, default)]
    vendor: Option<&'a RawValue>,
    #[serde(rename = "Application", borrow, default)]
    application: Option<&'a RawValue>,
    #[serde(rename = "Version", borrow, default)]
    version: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct GeneralSpecs<'a> {
    #[serde(rename = "Size", borrow, default)]
    size: Option<&'a RawValue>,
    #[serde(rename = "LayerNumber", borrow, default)]
    layer_number: Option<&'a RawValue>,
    #[serde(rename = "BoardThickness", borrow, default)]
    board_thickness: Option<&'a RawValue>,
    #[serde(rename = "Finish", borrow, default)]
    finish: Option<&'a RawValue>,
    #[serde(rename = "ImpedanceControlled", borrow, default)]
    impedance_controlled: Option<&'a RawValue>,
    #[serde(rename = "Castellated", borrow, default)]
    castellated: Option<&'a RawValue>,
    #[serde(rename = "Press-fit", borrow, default)]
    press_fit: Option<&'a RawValue>,
    #[serde(rename = "EdgePlating", borrow, default)]
    edge_plating: Option<&'a RawValue>,
    #[serde(rename = "EdgeConnector", borrow, default)]
    edge_connector: Option<&'a RawValue>,
    #[serde(rename = "EdgeConnectorBevelled", borrow, default)]
    edge_connector_bevelled: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Size<'a> {
    #[serde(rename = "X", borrow, default)]
    x: Option<&'a RawValue>,
    #[serde(rename = "Y", borrow, default)]
    y: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct FileEntry<'a> {
    #[serde(rename = "Path", borrow, default)]
    path: Option<&'a RawValue>,
    #[serde(rename = "FileFunction", borrow, default)]
    file_function: Option<&'a RawValue>,
    #[serde(rename = "FilePolarity", borrow, default)]
    file_polarity: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct StackEntry<'a> {
    #[serde(rename = "Type", borrow, default)]
    layer_type: Option<&'a RawValue>,
    #[serde(rename = "Name", borrow, default)]
    name: Option<&'a RawValue>,
    #[serde(rename = "Color", borrow, default)]
    color: Option<&'a RawValue>,
    #[serde(rename = "Thickness", borrow, default)]
    thickness: Option<&'a RawValue>,
    #[serde(rename = "Material", borrow, default)]
    material: Option<&'a RawValue>,
}

/// 解析 JSON job。text 是 file.bytes 去掉 BOM 后的后缀（已确认是合法 UTF-8）。
pub(super) fn parse(file: &SourceFile, text: &str) -> (Option<GbrJobDoc>, Vec<Diagnostic>) {
    let base = file.bytes.len() - text.len();
    let lines = LineStarts::new(&file.bytes);
    let root: Root = match serde_json::from_str(text) {
        Ok(root) => root,
        Err(e) => return (None, vec![json_invalid(file, &lines, text, base, &e)]),
    };
    let mut r = Reader {
        file,
        lines: &lines,
        text,
        base,
        diags: Vec::new(),
    };
    let mut doc = GbrJobDoc::empty(GbrJobSyntax::Json);

    if let Some(header) = r.object::<Header>(root.header, "Header") {
        let key = "Header.GenerationSoftware";
        if let Some(sw) = r.object::<Software>(header.generation_software, key) {
            doc.generation_software = Some(GenerationSoftware {
                vendor: r.string(sw.vendor, "Header.GenerationSoftware.Vendor"),
                application: r.string(sw.application, "Header.GenerationSoftware.Application"),
                version: r.string(sw.version, "Header.GenerationSoftware.Version"),
            });
        }
    }

    if let Some(specs) = r.object::<GeneralSpecs>(root.general_specs, "GeneralSpecs") {
        if let Some(size) = r.object::<Size>(specs.size, "GeneralSpecs.Size") {
            doc.size_x = r.length(size.x, "GeneralSpecs.Size.X");
            doc.size_y = r.length(size.y, "GeneralSpecs.Size.Y");
        }
        doc.layer_number = r.count(specs.layer_number, "GeneralSpecs.LayerNumber");
        doc.board_thickness = r.length(specs.board_thickness, "GeneralSpecs.BoardThickness");
        doc.finish = r.string(specs.finish, "GeneralSpecs.Finish");
        doc.impedance_controlled = r.boolean(
            specs.impedance_controlled,
            "GeneralSpecs.ImpedanceControlled",
        );
        doc.castellated = r.boolean(specs.castellated, "GeneralSpecs.Castellated");
        doc.press_fit = r.boolean(specs.press_fit, "GeneralSpecs.Press-fit");
        doc.edge_plating = r.boolean(specs.edge_plating, "GeneralSpecs.EdgePlating");
        doc.edge_connector = r.boolean(specs.edge_connector, "GeneralSpecs.EdgeConnector");
        doc.edge_connector_bevelled = r.boolean(
            specs.edge_connector_bevelled,
            "GeneralSpecs.EdgeConnectorBevelled",
        );
    }

    if let Some(items) = r.array(root.files_attributes, "FilesAttributes") {
        for (i, item) in items.into_iter().enumerate() {
            let key = format!("FilesAttributes[{i}]");
            let Some(entry) = r.object::<FileEntry>(Some(item), &key) else {
                continue;
            };
            let path_key = format!("{key}.Path");
            let path = match entry.path {
                Some(raw) => r.string(Some(raw), &path_key),
                None => {
                    r.push_type_invalid(
                        item,
                        format!("{path_key}: missing or null; entry ignored"),
                    );
                    None
                }
            };
            let Some(path) = path else {
                continue;
            };
            doc.files.push(JobFile {
                path,
                file_function: r.string(entry.file_function, &format!("{key}.FileFunction")),
                file_polarity: r.string(entry.file_polarity, &format!("{key}.FilePolarity")),
                span: r.span(item),
            });
        }
    }

    if let Some(items) = r.array(root.material_stackup, "MaterialStackup") {
        let mut layers = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            let key = format!("MaterialStackup[{i}]");
            let Some(layer) = r.object::<StackEntry>(Some(item), &key) else {
                continue;
            };
            layers.push(StackupLayer {
                layer_type: r.string(layer.layer_type, &format!("{key}.Type")),
                name: r.string(layer.name, &format!("{key}.Name")),
                color: r.string(layer.color, &format!("{key}.Color")),
                thickness: r.length(layer.thickness, &format!("{key}.Thickness")),
                material: r.string(layer.material, &format!("{key}.Material")),
            });
        }
        doc.material_stackup = Some(layers);
    }

    (Some(doc), r.diags)
}

/// serde_json 报错 → gbrjob_json_invalid，span 为出错位置（零长度）。
fn json_invalid(
    file: &SourceFile,
    lines: &LineStarts,
    text: &str,
    base: usize,
    e: &serde_json::Error,
) -> Diagnostic {
    let at = base + offset_of(text, e.line(), e.column());
    Diagnostic::new(
        GbrJobCode::JsonInvalid,
        format!("job file is not valid JSON: {e}"),
    )
    .with_span(lines.span(file, at, at))
}

/// serde_json 的 (line, column) → 出错字节在 text 中的偏移。line 从 1 起、按 `\n` 计数；column
/// 是读过出错字节后的行内字节数，所以出错字节 = 行首 + column − 1；column 为 0 表示出错字节是
/// 上一行末尾的 `\n`。结果不超过 text 长度。
fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let bytes = text.as_bytes();
    let line_start = match line.checked_sub(2) {
        None => 0,
        Some(newlines_before) => bytes
            .iter()
            .enumerate()
            .filter(|&(_, &b)| b == b'\n')
            .nth(newlines_before)
            .map_or(bytes.len(), |(i, _)| i + 1),
    };
    let offset = match column.checked_sub(1) {
        Some(in_line) => line_start + in_line,
        None => line_start.saturating_sub(1),
    };
    offset.min(bytes.len())
}

/// 读取已知键时的上下文：诊断累积在 diags 中。
struct Reader<'f, 'l, 't> {
    file: &'f SourceFile,
    /// job 文件的行首表（每次解析建一次）。
    lines: &'l LineStarts,
    text: &'t str,
    /// text 在 file.bytes 中的起始偏移（BOM 长度）。
    base: usize,
    diags: Vec<Diagnostic>,
}

impl Reader<'_, '_, '_> {
    /// 值在 job 文件中的 span。RawValue 的原文借用自 text，偏移由两者的地址差得到。
    fn span(&self, raw: &RawValue) -> Span {
        let part = raw.get();
        let offset = part
            .as_ptr()
            .addr()
            .checked_sub(self.text.as_ptr().addr())
            .filter(|&o| o + part.len() <= self.text.len());
        debug_assert!(offset.is_some(), "RawValue must borrow from the job text");
        let start = self.base + offset.unwrap_or(0);
        self.lines.span(self.file, start, start + part.len())
    }

    fn push_type_invalid(&mut self, raw: &RawValue, message: String) {
        let diag = Diagnostic::new(GbrJobCode::ValueTypeInvalid, message).with_span(self.span(raw));
        self.diags.push(diag);
    }

    fn type_invalid(&mut self, raw: &RawValue, key: &str, expected: &str) {
        let found = match raw.get().as_bytes().first() {
            Some(b'"') => "a string",
            Some(b'{') => "an object",
            Some(b'[') => "an array",
            Some(b't' | b'f') => "a boolean",
            _ => "a number",
        };
        self.push_type_invalid(raw, format!("{key}: expected {expected}, found {found}"));
    }

    /// 对象。原文必须以 `{` 开头：serde 派生的结构体也接受数组（按位置填字段），这里不允许。
    fn object<'a, T: Deserialize<'a>>(
        &mut self,
        raw: Option<&'a RawValue>,
        key: &str,
    ) -> Option<T> {
        let raw = raw?;
        if !raw.get().starts_with('{') {
            self.type_invalid(raw, key, "an object");
            return None;
        }
        // 字段全是 Option<&RawValue>，合法 JSON 对象只会因键重复而失败
        match serde_json::from_str(raw.get()) {
            Ok(value) => Some(value),
            Err(_) => {
                self.push_type_invalid(raw, format!("{key}: object repeats a key; ignored"));
                None
            }
        }
    }

    fn array<'a>(&mut self, raw: Option<&'a RawValue>, key: &str) -> Option<Vec<&'a RawValue>> {
        let raw = raw?;
        match serde_json::from_str::<Vec<&RawValue>>(raw.get()) {
            Ok(items) => Some(items),
            Err(_) => {
                self.type_invalid(raw, key, "an array");
                None
            }
        }
    }

    fn string(&mut self, raw: Option<&RawValue>, key: &str) -> Option<String> {
        let raw = raw?;
        match serde_json::from_str::<String>(raw.get()) {
            Ok(text) => Some(text),
            Err(_) => {
                self.type_invalid(raw, key, "a string");
                None
            }
        }
    }

    fn boolean(&mut self, raw: Option<&RawValue>, key: &str) -> Option<bool> {
        let raw = raw?;
        match raw.get() {
            "true" => Some(true),
            "false" => Some(false),
            _ => {
                self.type_invalid(raw, key, "true or false");
                None
            }
        }
    }

    /// 非负整数原文 `[0-9]+`，不超过 u32::MAX。
    fn count(&mut self, raw: Option<&RawValue>, key: &str) -> Option<u32> {
        let raw = raw?;
        let count = parse_count(raw.get());
        if count.is_none() {
            self.type_invalid(raw, key, "an integer in 0..=4294967295");
        }
        count
    }

    /// 长度（mm）→ 整数 nm：数值原文经 parse_json_decimal 与 decimal_to_nm 换算。
    fn length(&mut self, raw: Option<&RawValue>, key: &str) -> Option<Nm> {
        let raw = raw?;
        let text = raw.get();
        if !text.starts_with(|c: char| c == '-' || c.is_ascii_digit()) {
            self.type_invalid(raw, key, "a number");
            return None;
        }
        match parse_json_decimal(text).and_then(|d| decimal_to_nm(d, LengthUnit::Mm)) {
            Ok(nm) => Some(nm),
            Err(e) => {
                let code = match e {
                    DecimalError::Syntax => CommonCode::DecimalSyntaxInvalid,
                    DecimalError::TooManyDigits
                    | DecimalError::Overflow
                    | DecimalError::OutOfRange => CommonCode::DecimalOutOfRange,
                };
                let message = format!("{key}: length in mm cannot be converted to nm: {e}");
                let diag = Diagnostic::new(code, message).with_span(self.span(raw));
                self.diags.push(diag);
                None
            }
        }
    }
}
