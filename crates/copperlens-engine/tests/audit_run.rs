//! audit 端到端：检查级结果覆盖请求的全部检查、blocked 必有登记该输出的阻断诊断、无规则的检查为
//! not_applicable、同输入输出逐字节一致、profile 文件只回显 basename、profile 错误为 invalid_args。
//! 只断言与各检查实现无关的性质（B 的检查任务落地后不需要改本文件）。所有者：TASK-007

use std::collections::BTreeSet;
use std::path::PathBuf;

use copperlens_engine::audit::run;
use copperlens_model::error::ErrorCode;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest, ProfileId};
use serde_json::Value;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn request(
    profile: Option<ProfileId>,
    profile_file: Option<&str>,
    checks: &[AuditCheck],
) -> AuditRequest {
    AuditRequest {
        params: AuditParams {
            inputs: vec![fixture("generated/packages/kicad-style")],
            overrides: Vec::new(),
            profile,
            profile_file: profile_file.map(fixture),
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: checks.to_vec(),
            layer: Vec::new(),
        },
    }
}

/// 成功信封的紧凑 JSON 文本。
fn audit_text(req: &AuditRequest) -> String {
    success_json("audit", run(req).expect("audit runs")).expect("envelope serializes")
}

fn audit_json(req: &AuditRequest) -> Value {
    serde_json::from_str(&audit_text(req)).expect("valid JSON")
}

/// 检查级结果对应的输出 id。
fn output_id(entry: &Value) -> String {
    let check = entry["check"].as_str().unwrap();
    match entry["scope"].as_str().unwrap() {
        "board" => format!("board:board/audit/{check}"),
        scope => format!("{scope}/audit/{check}"),
    }
}

#[test]
fn audit_blocked_checks_have_blocking_diagnostics() {
    let out = audit_json(&request(Some(ProfileId::Jlcpcb), None, &AuditCheck::ALL));
    let entries = out["data"]["checks"].as_array().unwrap();
    let checks: BTreeSet<&str> = entries
        .iter()
        .map(|c| c["check"].as_str().unwrap())
        .collect();
    assert_eq!(
        checks,
        AuditCheck::ALL
            .iter()
            .map(|c| c.as_str())
            .collect::<BTreeSet<_>>()
    );
    let diagnostics = out["diagnostics"].as_array().unwrap();
    let blocked_outputs: BTreeSet<&str> = diagnostics
        .iter()
        .flat_map(|d| d["affected_outputs"].as_array().unwrap())
        .map(|o| o.as_str().unwrap())
        .collect();
    for entry in entries.iter().filter(|c| c["verdict"] == "blocked") {
        let id = output_id(entry);
        assert!(
            blocked_outputs.contains(id.as_str()),
            "{id} has no blocking diagnostic: {out}"
        );
        assert!(
            entry["counts"].is_null() && entry["listed"].is_null(),
            "{entry}"
        );
    }
    let acid: Vec<&Value> = entries
        .iter()
        .filter(|c| c["check"] == "acid_trap")
        .collect();
    assert_eq!(acid.len(), 1);
    assert_eq!(acid[0]["verdict"], "not_applicable");
    assert_eq!(
        acid[0]["reasons"],
        serde_json::json!(["threshold_not_provided"])
    );
    assert!(diagnostics.iter().all(|d| d["code"] != "internal"), "{out}");
    assert_eq!(out["flatten_tolerance_nm"], 100);
}

#[test]
fn audit_without_rules_is_not_applicable() {
    let out = audit_json(&request(
        Some(ProfileId::Oshpark),
        None,
        &[AuditCheck::SilkOverPad],
    ));
    let entries = out["data"]["checks"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{out}");
    assert_eq!(entries[0]["check"], "silk_over_pad");
    assert_eq!(entries[0]["scope"], "board");
    assert_eq!(entries[0]["verdict"], "not_applicable");
    assert_eq!(
        entries[0]["reasons"],
        serde_json::json!(["threshold_not_provided"])
    );
    assert_eq!(out["data"]["findings"], serde_json::json!([]));
}

#[test]
fn audit_output_is_deterministic() {
    let req = request(Some(ProfileId::Jlcpcb), None, &AuditCheck::ALL);
    assert_eq!(audit_text(&req), audit_text(&req));
}

#[test]
fn audit_profile_file_echoes_basename_only() {
    let req = request(
        Some(ProfileId::Jlcpcb),
        Some("handwritten/audit-profiles/overlay-acid.json"),
        &[AuditCheck::AcidTrap],
    );
    let text = audit_text(&req);
    let out: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        out["data"]["profile"]["overlay"]["file"],
        "overlay-acid.json"
    );
    assert_eq!(out["data"]["profile"]["overlay"]["id"], "overlay-acid");
    assert_eq!(out["data"]["profile"]["base"], "jlcpcb");
    let fixtures = fixture("").canonicalize().expect("fixtures dir exists");
    assert!(!text.contains(fixtures.to_str().unwrap()), "{text}");
    assert!(!text.contains(env!("CARGO_MANIFEST_DIR")), "{text}");
}

#[test]
fn audit_bad_profile_is_invalid_args() {
    let req = request(
        None,
        Some("handwritten/audit-profiles/bad-unit.json"),
        &AuditCheck::ALL,
    );
    let err = run(&req).expect_err("profile with a deg spacing threshold is rejected");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert!(
        err.message
            .starts_with("profile_file bad-unit.json: /rules/0/threshold"),
        "{}",
        err.message
    );
}
