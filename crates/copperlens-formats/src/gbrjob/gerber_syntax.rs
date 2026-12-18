//! Gerber 属性语法的 job（Eagle 9：`%TF.FileFunction,JobInfo*%` 加 `%TJ.…*%`）。所有者：TASK-008
//!
//! 字节扫描 `%…%` 块，块内按 `*` 切分命令；以 `TF.` / `TJ.` 开头的命令记为 [`JobAttribute`]。
//! 块外的字命令（`G04` 注释、`M02` 等）读到下一个 `*` 为止并整条丢弃，不保存；G04 注释中的
//! `%` 不是块分界。只映射 `TF.GenerationSoftware` 与 `TJ.B_LayerNum`，其他属性只保留在
//! attributes 中；`TJ.B_Owner` 的字段替换为 `"<redacted>"`。

use copperlens_model::diag::{Diagnostic, GbrJobCode};
use copperlens_model::source::SourceFile;

use super::{
    bom_len, parse_count, GbrJobDoc, GbrJobSyntax, GenerationSoftware, JobAttribute, LineStarts,
};

/// 脱敏后的字段值。
const REDACTED: &str = "<redacted>";

pub(super) fn parse(file: &SourceFile) -> (Option<GbrJobDoc>, Vec<Diagnostic>) {
    let bytes = &file.bytes;
    let lines = LineStarts::new(bytes);
    let mut doc = GbrJobDoc::empty(GbrJobSyntax::GerberAttributes);
    let mut diags = Vec::new();
    let mut i = bom_len(bytes);
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let block_end = find(bytes, i + 1, b'%');
            let mut start = i + 1;
            // 只取以 * 结尾的完整命令；未闭合的块读到文件末尾
            while let Some(star) = bytes[start..block_end].iter().position(|&b| b == b'*') {
                let end = start + star;
                attribute(file, &lines, start, end, &mut doc, &mut diags);
                start = end + 1;
            }
            i = block_end + 1;
        } else if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else {
            i = find(bytes, i, b'*') + 1;
        }
    }
    (Some(doc), diags)
}

/// from 起第一个 needle 的位置；没有时为 bytes.len()。
fn find(bytes: &[u8], from: usize, needle: u8) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == needle)
        .map_or(bytes.len(), |p| from + p)
}

/// 处理块内 `[start, end)` 的一条命令（不含结尾的 `*`）。
fn attribute(
    file: &SourceFile,
    lines: &LineStarts,
    start: usize,
    end: usize,
    doc: &mut GbrJobDoc,
    diags: &mut Vec<Diagnostic>,
) {
    let leading = file.bytes[start..end]
        .iter()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    let start = start + leading;
    // CR / LF 在 Gerber 中可以出现在任何位置，不属于内容
    let text: String = String::from_utf8_lossy(&file.bytes[start..end])
        .chars()
        .filter(|&c| c != '\r' && c != '\n')
        .collect();
    if !(text.starts_with("TF.") || text.starts_with("TJ.")) {
        return;
    }
    let mut parts = text.split(',');
    let name = parts.next().unwrap_or_default().to_owned();
    let mut fields: Vec<String> = parts.map(str::to_owned).collect();
    let span = lines.span(file, start, end);

    match name.as_str() {
        "TF.GenerationSoftware" => {
            doc.generation_software = Some(GenerationSoftware {
                vendor: fields.first().cloned(),
                application: fields.get(1).cloned(),
                version: fields.get(2).cloned(),
            });
        }
        "TJ.B_LayerNum" => {
            doc.layer_number = match fields.as_slice() {
                [value] => parse_count(value),
                _ => None,
            };
            if doc.layer_number.is_none() {
                let message = "TJ.B_LayerNum: expected one integer field in 0..=4294967295";
                diags.push(
                    Diagnostic::new(GbrJobCode::ValueTypeInvalid, message).with_span(span.clone()),
                );
            }
        }
        "TJ.B_Owner" => {
            fields = vec![REDACTED.to_owned()];
            let message =
                "TJ.B_Owner may contain personal data; its fields are replaced with \"<redacted>\"";
            diags.push(Diagnostic::new(GbrJobCode::PiiRedacted, message).with_span(span.clone()));
        }
        _ => {}
    }
    doc.attributes.push(JobAttribute { name, fields, span });
}
