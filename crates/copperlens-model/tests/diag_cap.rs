//! DiagCap / cap_per_code：按 (首个 span 的 path, code) 保留前 N 条；阻断诊断只在其
//! affected_outputs 已被同组保留者覆盖时截断。BlockFolder / fold_blocking：每组前 N 条阻断诊断
//! 保留、其余折叠为一条汇总；BlockIndex：一次建索引的 blocked_by；compact_outputs / output_matches：
//! affected_outputs 的通配段压缩。

use copperlens_model::diag::{
    assign_ids, cap_per_code, compact_outputs, fold_blocking, output_matches, BlockIndex,
    CommonCode, DiagCode, DiagId, Diagnostic, ExcellonCode, GerberCode, Suppressed,
};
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

/// 150 条同 path 同 code、输出两两不同的阻断诊断。
fn distinct_blocking(path: &str, n: u64) -> Vec<Diagnostic> {
    series(path, n)
        .into_iter()
        .enumerate()
        .map(|(k, d)| d.blocking([format!("file:a/tools/T{k}/diameter")]))
        .collect()
}

#[test]
fn fold_keeps_first_n_blocking_and_folds_rest() {
    let diags = distinct_blocking("a.gbr", 150);
    let expected_kept = diags[..MAX].to_vec();
    let folded_outputs: Vec<String> = diags[MAX..]
        .iter()
        .flat_map(|d| d.affected_outputs.iter().cloned())
        .collect();
    let out = fold_blocking(diags, MAX);
    assert_eq!(out.len(), MAX + 1);
    assert_eq!(out[..MAX], expected_kept[..]);
    let summary = &out[MAX];
    assert_eq!(
        summary.code,
        DiagCode::Common(CommonCode::DecimalSyntaxInvalid)
    );
    assert_eq!(summary.spans, [span("a.gbr", 100)]);
    let mut expected_outputs = folded_outputs;
    expected_outputs.sort();
    assert_eq!(summary.affected_outputs, expected_outputs);
    assert!(
        summary.message.contains(
            "50 more decimal_syntax_invalid diagnostic(s) in this file are folded into this one"
        ),
        "{}",
        summary.message
    );
}

#[test]
fn fold_passes_nonblocking_through() {
    let diags = series("a.gbr", 1000);
    let all = diags.clone();
    assert_eq!(fold_blocking(diags, MAX), all);
}

#[test]
fn block_index_matches_linear_scan() {
    // 300 条：不阻断、独占输出、共享输出与同一诊断内重复的输出混合
    let mut diags: Vec<Diagnostic> = (0..300u64)
        .map(|k| {
            let d = Diagnostic::new(CommonCode::DecimalSyntaxInvalid, format!("d{k}"))
                .with_span(span(&format!("p{}", k % 7), k));
            match k % 4 {
                0 => d,
                1 => d.blocking([format!("file:p/tools/T{k}/diameter")]),
                2 => d.blocking([format!("file:p/shared{}", k % 5), "file:p/hits".to_owned()]),
                _ => d.blocking(["file:p/slots", "file:p/slots"]),
            }
        })
        .collect();
    assign_ids(&mut diags);
    let index = BlockIndex::new(&diags);
    let mut outputs: Vec<String> = diags
        .iter()
        .flat_map(|d| d.affected_outputs.iter().cloned())
        .collect();
    outputs.push("file:p/never".to_owned());
    for output in &outputs {
        let linear: Vec<DiagId> = diags
            .iter()
            .filter(|d| d.affected_outputs.iter().any(|o| o == output))
            .map(|d| d.id.clone())
            .collect();
        assert_eq!(index.blocked_by(output), linear, "{output}");
    }
    assert!(index.blocked_by("file:p/never").is_empty());
}

#[test]
fn compact_outputs_keeps_short_lists() {
    let mut outputs: Vec<String> = (0..100)
        .map(|k| format!("file:a/tools/T{k}/diameter"))
        .collect();
    let original = outputs.clone();
    compact_outputs(&mut outputs);
    assert_eq!(outputs, original);
}

#[test]
fn compact_outputs_generalizes_large_family() {
    let mut outputs = vec!["file:a/hits".to_owned(), "file:a/slots".to_owned()];
    outputs.extend((0..150).map(|k| format!("file:a/tools/T{k}/diameter")));
    compact_outputs(&mut outputs);
    assert_eq!(
        outputs,
        ["file:a/hits", "file:a/slots", "file:a/tools/*/diameter"]
    );
}

#[test]
fn output_matches_wildcard_segment() {
    assert!(output_matches(
        "file:a/tools/*/diameter",
        "file:a/tools/T7/diameter"
    ));
    assert!(!output_matches(
        "file:a/tools/*/diameter",
        "file:a/tools/T7"
    ));
    assert!(!output_matches(
        "file:a/tools/*/diameter",
        "file:b/tools/T7/diameter"
    ));
    assert!(output_matches("file:a/hits", "file:a/hits"));
}

#[test]
fn suppressed_to_diagnostic_message() {
    let group = Suppressed {
        code: DiagCode::Gerber(GerberCode::UnknownCommand),
        first: Some(span("a.gbr", 9)),
        count: 150,
    };
    let d = group.to_diagnostic(GerberCode::DiagnosticsSuppressed);
    assert_eq!(d.code, DiagCode::Gerber(GerberCode::DiagnosticsSuppressed));
    assert_eq!(
        d.message,
        "150 more gerber_unknown_command diagnostic(s) in this file are not listed; only the first 100 are kept"
    );
    assert_eq!(d.spans, [span("a.gbr", 9)]);
    assert!(d.affected_outputs.is_empty());

    let without_span = Suppressed {
        code: DiagCode::Excellon(ExcellonCode::UnknownCommand),
        first: None,
        count: 3,
    }
    .to_diagnostic(ExcellonCode::DiagnosticsSuppressed);
    assert_eq!(
        without_span.message,
        "3 more excellon_unknown_command diagnostic(s) in this file are not listed; only the first 100 are kept"
    );
    assert!(without_span.spans.is_empty());
}
