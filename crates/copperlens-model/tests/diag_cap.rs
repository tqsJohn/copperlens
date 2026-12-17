//! DiagCap / cap_per_code：按 (首个 span 的 path, code) 保留前 N 条；阻断诊断只在其
//! affected_outputs 已被同组保留者覆盖时截断。

use copperlens_model::diag::{cap_per_code, CommonCode, DiagCode, Diagnostic, Suppressed};
use copperlens_model::source::Span;

const MAX: usize = 100;

fn span(path: &str, byte_start: u64) -> Span {
    Span {
        path: path.to_owned(),
        byte_start,
        byte_end: byte_start + 1,
        line: 1,
        col: 1,
    }
}

/// 同一 path、同一 code 的 n 条诊断，第 k 条位于 byte k。
fn series(path: &str, n: u64) -> Vec<Diagnostic> {
    (0..n)
        .map(|k| {
            Diagnostic::new(CommonCode::DecimalSyntaxInvalid, format!("d{k}"))
                .with_span(span(path, k))
        })
        .collect()
}

#[test]
fn cap_keeps_first_n_per_path_and_code() {
    let diags = series("a.gbr", 150);
    let expected_kept = diags[..MAX].to_vec();
    let (kept, suppressed) = cap_per_code(diags, MAX);
    assert_eq!(kept, expected_kept);
    assert_eq!(
        suppressed,
        [Suppressed {
            code: DiagCode::Common(CommonCode::DecimalSyntaxInvalid),
            first: Some(span("a.gbr", 100)),
            count: 50,
        }]
    );
}

#[test]
fn cap_groups_by_path() {
    let mut diags = series("a.gbr", 80);
    diags.extend(series("b.gbr", 80));
    let all = diags.clone();
    let (kept, suppressed) = cap_per_code(diags, MAX);
    assert_eq!(kept, all);
    assert!(suppressed.is_empty());
}

#[test]
fn cap_drops_blocking_only_when_outputs_covered() {
    // 同一输出：前 100 条保留，其余被覆盖而截断
    let same: Vec<Diagnostic> = series("a.gbr", 150)
        .into_iter()
        .map(|d| d.blocking(["layer:a/geometry"]))
        .collect();
    let (kept, suppressed) = cap_per_code(same, MAX);
    assert_eq!(kept.len(), MAX);
    assert_eq!(suppressed.len(), 1);
    assert_eq!(suppressed[0].count, 50);
    assert_eq!(suppressed[0].first, Some(span("a.gbr", 100)));

    // 两两不同的输出：一条都不截断
    let distinct: Vec<Diagnostic> = series("a.gbr", 150)
        .into_iter()
        .enumerate()
        .map(|(k, d)| d.blocking([format!("file:a/tools/T{k}/diameter")]))
        .collect();
    let all = distinct.clone();
    let (kept, suppressed) = cap_per_code(distinct, MAX);
    assert_eq!(kept, all);
    assert!(suppressed.is_empty());
}
