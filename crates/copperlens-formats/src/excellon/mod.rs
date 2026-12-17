//! Excellon 解析器与格式推断诊断。所有者：TASK-011
//!
//! 流程：lexer（切行）→ header（扫描头与体、提取声明与镀铜线索）→ format（D4 + C3 判定格式）→
//! body（按格式执行；格式未定时只统计 counts）→ plating（PTH / NPTH 三值）→ 本文件诊断
//! sort_diagnostics + assign_ids，再把阻断诊断的 DiagId 写入 Blocked 字段。
//!
//! - chosen 只来自声明（M48 头 / XNC 属性 / 白名单生成器注释）与用户覆盖；没有声明时 format / hits /
//!   slots / 各 tool.diameter 为 Blocked，counts 照常统计（AC4：去头 Excellon 输出诊断与候选，不输出数值）；
//! - 坐标先构造 Decimal，换算只经 `copperlens_model::decimal::decimal_to_nm`；
//! - 包级辅助（TASK-014 调用）：[`sidecar::hints_from_package`] / [`apply_hints`]、
//!   [`rerank_with_geometry`]、[`plating::unknown_plating_diagnostic`]、[`overrides::validate`]。

mod body;
mod coord;
mod format;
mod header;
mod lexer;
pub mod overrides;
pub mod plating;
mod rerank;
pub mod sidecar;

pub use rerank::rerank_with_geometry;
pub use sidecar::apply_hints;

use std::collections::BTreeMap;

use copperlens_model::diag::{
    assign_ids, cap_per_code, sort_diagnostics, DiagId, Diagnostic, ExcellonCode, DIAG_PER_CODE_MAX,
};
use copperlens_model::drill::{DrillDoc, Plating, PlatingInfo, Tool};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, FormatKind, SourceFile};

use crate::importer::Importer;

use overrides::FileOverrides;

/// 解析一个 Excellon 文件。overrides 中只有 `file == SourceFile.path` 的项生效。
///
/// 总是返回 DrillDoc：格式无法确定时 format / hits / slots / tool.diameter 为 Blocked，counts 仍为已知值。
pub fn parse(file: &SourceFile, overrides: &[FileOverride]) -> (Option<DrillDoc>, Vec<Diagnostic>) {
    let path = file.path.as_str();
    let lines = lexer::lex(&file.bytes);
    let scan = header::scan(&lines, path, lexer::eof_pos(&file.bytes));
    let ovr = FileOverrides::collect(overrides, path);
    let decision = format::decide(&scan, ovr.format, path);
    let exec = body::execute(&scan.stmts, decision.format, path);
    let tool_pos: Vec<(u32, _)> = exec.tools.iter().map(|(&n, t)| (n, t.pos)).collect();
    let (plating, plating_diags) = plating::resolve(&scan.claims, &tool_pos, ovr.plating, path);

    let mut diags: Vec<Diagnostic> = scan
        .diags
        .into_iter()
        .chain(decision.diags)
        .chain(exec.diags)
        .chain(plating_diags)
        .collect();
    sort_diagnostics(&mut diags);
    // 每个 (file, code) 只保留前 DIAG_PER_CODE_MAX 条；阻断诊断只在其输出已被保留者覆盖时截断，
    // 所以下面的 Blocked 字段只引用保留的诊断且不会丢失阻断来源
    let (mut diags, suppressed) = cap_per_code(diags, DIAG_PER_CODE_MAX);
    for group in suppressed {
        let mut diag = Diagnostic::new(
            ExcellonCode::DiagnosticsSuppressed,
            format!(
                "{} more {} diagnostic(s) in this file are not listed; only the first {DIAG_PER_CODE_MAX} are kept",
                group.count,
                group.code.as_str()
            ),
        );
        if let Some(span) = group.first {
            diag = diag.with_span(span);
        }
        diags.push(diag);
    }
    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);

    // 阻断 output 的诊断 id（排序后的顺序）
    let blocked_by = |output: &str| -> Vec<DiagId> {
        diags
            .iter()
            .filter(|d| d.affected_outputs.iter().any(|o| o == output))
            .map(|d| d.id.clone())
            .collect()
    };
    let field = |name: &str| format!("file:{path}/{name}");
    let tools_blocked = blocked_by(&field("tools"));
    let tools: BTreeMap<u32, Tool> = exec
        .tools
        .iter()
        .map(|(&number, entry)| {
            let mut ids = tools_blocked.clone();
            ids.extend(blocked_by(&field(&format!("tools/T{number}/diameter"))));
            let diameter = match entry.diameter {
                Some(nm) if ids.is_empty() => ResultValue::Known(nm),
                _ => ResultValue::Blocked(ids),
            };
            let tool = Tool {
                number,
                diameter,
                diameter_text: entry
                    .definition
                    .as_ref()
                    .and_then(|(_, parsed)| parsed.ok()),
                plating: plating.get(&number).cloned().unwrap_or(PlatingInfo {
                    value: Plating::Unknown,
                    source: None,
                    detail: None,
                }),
                pos: entry.pos,
            };
            (number, tool)
        })
        .collect();
    let doc = DrillDoc {
        format: known_unless(decision.format, blocked_by(&field("format"))),
        format_provenance: decision.provenance,
        tools,
        hits: known_unless(Some(exec.hits), blocked_by(&field("hits"))),
        slots: known_unless(Some(exec.slots), blocked_by(&field("slots"))),
        counts: exec.counts,
        counts_trusted: exec.counts_trusted,
        file_attrs: scan.file_attrs,
        hints: Vec::new(),
    };
    (Some(doc), diags)
}

/// 没有阻断诊断且有值时为 Known，否则为 Blocked（附阻断诊断的 id）。
fn known_unless<T>(value: Option<T>, blocked: Vec<DiagId>) -> ResultValue<T> {
    match value {
        Some(value) if blocked.is_empty() => ResultValue::Known(value),
        _ => ResultValue::Blocked(blocked),
    }
}

/// Excellon 的 [`Importer`]：import 委托 [`parse`]，sniff 使用默认实现。
pub struct ExcellonImporter;

impl Importer for ExcellonImporter {
    type FormatDoc = DrillDoc;
    const KIND: FormatKind = FormatKind::Excellon;

    fn import(
        file: &SourceFile,
        overrides: &[FileOverride],
    ) -> (Option<DrillDoc>, Vec<Diagnostic>) {
        parse(file, overrides)
    }
}
