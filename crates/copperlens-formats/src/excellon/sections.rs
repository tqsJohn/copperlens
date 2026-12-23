//! 没有选刀的 Allegro 钻孔（D-3）：按 M00 懒分段的孔数与 Holesize Quantity 逐段相等时，第 n 段归第 n 条
//! Holesize 的 tool（有 T 前缀时为其刀号，否则为序号 n）。这是约定加文件内自校验的推断，不是声明。
//!
//! 全组守卫（任一条不成立即不归属，excellon_tool_change_missing 保留，附一个 Low、不推荐的候选，原因作为
//! 反对证据，来源为 Source::GeometryEvidence：它们是文件内容的印证，不是声明）：
//! - G1 文件没有任何选刀（`T<n>` 或体中的内联定义）；
//! - G2 Holesize 序号按文件顺序恰为 1..k；
//! - G3 T 前缀要么全无，要么全有且互不相同；
//! - G4 没有 T 前缀时也没有 `T<n>C…` 定义；
//! - G5 没有 G85 槽孔或 M15 路由；
//! - G6 含孔的 M00 分段恰为 k 段；
//! - G7 每段孔数（含 R 展开）等于同位置 Holesize 的 Quantity；
//! - G8 预计数中没有使孔数不可信的语句（excellon_hit_count_untrusted / excellon_slot_unsupported：不展开的
//!   R、M97 / M98、M25 等图案、钻孔模式下带 A / I / J 的行等），否则 G7 的逐段孔数无法成立。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_model::diag::{
    Candidate, Confidence, DiagCode, Evidence, ExcellonCode, Stance, DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::source::{Provenance, Source, Span};

use super::body::{Exec, StmtKind};
use super::header::Scan;

/// 分段归属的结果。
#[derive(Debug)]
pub(super) enum Assignment {
    /// 没有严格文法的 Holesize 注释，或文件没有任何孔。
    NotApplicable,
    /// 第 i 段的孔属于 tools[i]。
    Tools(Vec<u32>),
    /// 守卫不成立：按顺序归属的候选，证据为不成立的守卫。
    Rejected(Candidate),
}

/// 按全组守卫判定分段归属；pre 是同一扫描结果按 format = None 的计数执行。
pub(super) fn assign(scan: &Scan<'_>, pre: &Exec, path: &str) -> Assignment {
    let records = &scan.holesizes;
    let (Some(&(_, first_record)), false) = (records.first(), pre.sections.is_empty()) else {
        return Assignment::NotApplicable;
    };
    let k = records.len();
    let mut failures: Vec<(Span, String)> = Vec::new();
    if let Some(stmt) = scan.stmts.iter().find(|s| {
        matches!(
            s.kind,
            StmtKind::ToolSelect(_) | StmtKind::ToolDef { select: true, .. }
        )
    }) {
        failures.push((
            stmt.pos.to_span(path),
            "m00_sections: the file selects tools (T<n>), so holes are not assigned by M00 sections"
                .to_owned(),
        ));
    }
    if let Some((_, pos)) = records
        .iter()
        .zip(1u64..)
        .find(|((h, _), n)| u64::from(h.index) != *n)
        .map(|(record, _)| record)
    {
        failures.push((
            pos.to_span(path),
            "m00_sections: Holesize indexes are not 1..k in file order".to_owned(),
        ));
    }
    let prefixes: Vec<u32> = records.iter().filter_map(|(h, _)| h.tool).collect();
    let distinct: BTreeSet<u32> = prefixes.iter().copied().collect();
    if !prefixes.is_empty() && (prefixes.len() != k || distinct.len() != k) {
        failures.push((
            first_record.to_span(path),
            "m00_sections: Holesize T prefixes are mixed or repeated".to_owned(),
        ));
    }
    if prefixes.is_empty() {
        if let Some(stmt) = scan
            .stmts
            .iter()
            .find(|s| matches!(s.kind, StmtKind::ToolDef { .. }))
        {
            failures.push((
                stmt.pos.to_span(path),
                "m00_sections: tools are defined (T<n>C…) but the Holesize lines carry no T prefix"
                    .to_owned(),
            ));
        }
    }
    if let Some(stmt) = scan.stmts.iter().find(|s| match &s.kind {
        StmtKind::Coord(c) => c.slot_end.is_some(),
        StmtKind::RouteDown => true,
        _ => false,
    }) {
        failures.push((
            stmt.pos.to_span(path),
            "m00_sections: the file has G85 slots or M15 routes".to_owned(),
        ));
    }
    // G8：预计数（format = None）中使孔数不可信的诊断，每个诊断一条
    for diag in pre.diags.iter().filter(|d| {
        matches!(
            d.code,
            DiagCode::Excellon(ExcellonCode::HitCountUntrusted | ExcellonCode::SlotUnsupported)
        )
    }) {
        let span = diag
            .spans
            .first()
            .cloned()
            .unwrap_or_else(|| first_record.to_span(path));
        failures.push((
            span,
            format!(
                "m00_sections: {} in the file makes hole counts untrusted, so the section counts \
                 cannot confirm the Quantity values",
                diag.code.as_str()
            ),
        ));
    }
    let sections = pre.sections.len();
    if sections != k {
        let pos = scan
            .stmts
            .iter()
            .find(|s| matches!(s.kind, StmtKind::Pause))
            .map_or(first_record, |s| s.pos);
        failures.push((
            pos.to_span(path),
            format!(
                "m00_sections: {sections} M00 sections contain holes but {k} Holesize lines are given"
            ),
        ));
    }
    for (i, (&count, (h, pos))) in pre.sections.iter().zip(records).enumerate() {
        if count != h.quantity {
            failures.push((
                pos.to_span(path),
                format!(
                    "m00_sections: section {} has {count} holes but Holesize {} declares Quantity = {}",
                    i + 1,
                    i + 1,
                    h.quantity
                ),
            ));
        }
    }
    if failures.is_empty() {
        return Assignment::Tools(
            records
                .iter()
                .map(|(h, _)| h.tool.unwrap_or(h.index))
                .collect(),
        );
    }
    let evidence = failures
        .into_iter()
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .map(|(span, detail)| Evidence {
            stance: Stance::Contradicts,
            provenance: Provenance {
                source: Source::GeometryEvidence,
                span: Some(span),
                detail: Some(detail),
            },
        })
        .collect();
    Assignment::Rejected(Candidate {
        interpretation: BTreeMap::from([(
            "tool_assignment".to_owned(),
            "m00_sections_in_holesize_order".to_owned(),
        )]),
        evidence,
        consequence: BTreeMap::new(),
        confidence: Confidence::Low,
        recommended: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::excellon::{body, header, lexer};

    fn assignment(text: &[u8]) -> Assignment {
        let scan = header::scan(&lexer::lex(text), "t.drl", lexer::eof_pos(text));
        let pre = body::execute(&scan, None, "t.drl");
        assign(&scan, &pre, "t.drl")
    }

    #[test]
    fn not_applicable_without_holesize_or_holes() {
        assert!(matches!(
            assignment(b"M48\nINCH,TZ\n%\nX1000Y1000\nM00\nX2000Y1000\nM30\n"),
            Assignment::NotApplicable
        ));
        assert!(matches!(
            assignment(
                b"M48\n;   Holesize 1. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\nINCH,TZ\n%\nM30\n"
            ),
            Assignment::NotApplicable
        ));
    }

    #[test]
    fn tools_follow_prefix_or_index() {
        let text = b"M48\n;T07 Holesize 1. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n\
                     ;T03 Holesize 2. = 20.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n\
                     INCH,TZ\n%\nX1000Y1000\nM00\nX2000Y1000\nM30\n";
        match assignment(text) {
            Assignment::Tools(tools) => assert_eq!(tools, [7, 3]),
            other => panic!("{other:?}"),
        }
    }
}
