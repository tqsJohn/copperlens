//! 信封兜底：success_json 保留全部阻断诊断与排序后前 DIAG_RESPONSE_NONBLOCKING_MAX 条不阻断诊断，
//! 超出时追加一条 diagnostics_truncated；保留诊断的 id 与截断前相同。单条诊断的 affected_outputs
//! 超过 DIAG_OUTPUTS_LISTED_MAX 时，同族超过该数的输出压缩为含 `*` 段的模式。

use copperlens_model::diag::{assign_ids, sort_diagnostics, CommonCode, Diagnostic};
use copperlens_model::source::Span;
use copperlens_spec::envelope::{success_json, CommandOutput};
use serde_json::Value;

fn span(path: &str, byte_start: u64) -> Span {
    Span {
        path: path.to_owned(),
        byte_start,
        byte_end: byte_start + 1,
        line: 1,
        col: 1,
    }
}

#[test]
fn success_json_keeps_blocking_and_caps_nonblocking() {
    let mut diags: Vec<Diagnostic> = (0..1500)
        .map(|k| {
            Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "not blocking")
                .with_span(span(&format!("p{k:04}"), 0))
        })
        .collect();
    // 阻断诊断分散在排序后的前部、中部与尾部
    for k in [100, 700, 1400] {
        diags.push(
            Diagnostic::new(CommonCode::DecimalOutOfRange, "blocking")
                .with_span(span(&format!("p{k:04}"), 1))
                .blocking([format!("file:p{k:04}/units")]),
        );
    }
    let mut reference = diags.clone();
    sort_diagnostics(&mut reference);
    assign_ids(&mut reference);
    let expected_blocking: Vec<String> = reference
        .iter()
        .filter(|d| !d.affected_outputs.is_empty())
        .map(|d| d.id.0.clone())
        .collect();
    assert_eq!(expected_blocking.len(), 3);

    let out = CommandOutput::new(&serde_json::Map::new(), diags).expect("data serializes");
    let text = success_json("inspect", out).expect("envelope serializes");
    let json: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(json["status"], "blocked");
    let listed = json["diagnostics"].as_array().expect("diagnostics array");
    assert_eq!(listed.len(), 1004);

    let truncated: Vec<&Value> = listed
        .iter()
        .filter(|d| d["code"] == "diagnostics_truncated")
        .collect();
    assert_eq!(truncated.len(), 1);
    let message = truncated[0]["message"].as_str().expect("message");
    assert!(message.contains("500 more"), "{message}");
    assert_eq!(truncated[0]["id"], "diagnostics_truncated@-");

    let blocking: Vec<&str> = listed
        .iter()
        .filter(|d| !d["affected_outputs"].as_array().expect("array").is_empty())
        .map(|d| d["id"].as_str().expect("id"))
        .collect();
    assert_eq!(blocking, expected_blocking);

    // 保留的不阻断诊断是排序后的前 1000 条，id 不变
    let expected_nonblocking: Vec<&str> = reference
        .iter()
        .filter(|d| d.affected_outputs.is_empty())
        .take(1000)
        .map(|d| d.id.0.as_str())
        .collect();
    let nonblocking: Vec<&str> = listed
        .iter()
        .filter(|d| {
            d["affected_outputs"].as_array().expect("array").is_empty()
                && d["code"] != "diagnostics_truncated"
        })
        .map(|d| d["id"].as_str().expect("id"))
        .collect();
    assert_eq!(nonblocking, expected_nonblocking);
}

#[test]
fn success_json_below_cap_is_unchanged() {
    let diags: Vec<Diagnostic> = (0..1000)
        .map(|k| {
            Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "not blocking")
                .with_span(span(&format!("p{k:04}"), 0))
        })
        .collect();
    let out = CommandOutput::new(&serde_json::Map::new(), diags).expect("data serializes");
    let json: Value =
        serde_json::from_str(&success_json("inspect", out).expect("envelope")).expect("JSON");
    assert_eq!(json["status"], "ok");
    let listed = json["diagnostics"].as_array().expect("diagnostics array");
    assert_eq!(listed.len(), 1000);
    assert!(listed.iter().all(|d| d["code"] != "diagnostics_truncated"));
}

/// 一条阻断诊断，输出为 file:p/hits 与 n 个 file:p/tools/T<k>/diameter。
fn many_outputs(n: usize) -> Diagnostic {
    let mut outputs = vec!["file:p/hits".to_owned()];
    outputs.extend((0..n).map(|k| format!("file:p/tools/T{k}/diameter")));
    Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "blocking")
        .with_span(span("p", 3))
        .blocking(outputs)
}

fn envelope(diags: Vec<Diagnostic>) -> Value {
    let out = CommandOutput::new(&serde_json::Map::new(), diags).expect("data serializes");
    serde_json::from_str(&success_json("inspect", out).expect("envelope")).expect("JSON")
}

#[test]
fn success_json_compacts_large_output_families() {
    let diag = many_outputs(150);
    let mut reference = vec![diag.clone()];
    assign_ids(&mut reference);
    let json = envelope(vec![diag]);
    assert_eq!(json["status"], "blocked");
    let listed = json["diagnostics"].as_array().expect("diagnostics array");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["id"], reference[0].id.0.as_str());
    assert_eq!(
        listed[0]["affected_outputs"],
        serde_json::json!(["file:p/hits", "file:p/tools/*/diameter"])
    );
}

#[test]
fn success_json_keeps_short_output_lists() {
    // file:p/hits + 99 个 tool：共 100 个，逐一保留
    let diag = many_outputs(99);
    let expected = diag.affected_outputs.clone();
    assert_eq!(expected.len(), 100);
    let json = envelope(vec![diag]);
    let listed: Vec<&str> = json["diagnostics"][0]["affected_outputs"]
        .as_array()
        .expect("affected_outputs array")
        .iter()
        .map(|o| o.as_str().expect("string"))
        .collect();
    assert_eq!(listed, expected);
}
