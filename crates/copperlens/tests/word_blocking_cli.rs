//! COR-004 / SEC-005 端到端：畸形的操作 word 使 measure 的 copper_area 被阻断（CLI 与 MCP 相同）；
//! 大量未知命令的 inspect 输出有界。

mod support;

use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\nD10*\n";

/// COR-004 复现：第二条走线的起点 word 带 N 序号后缀。
const N1_REPRO: &str = "X0Y0D02*\nX1000000Y0D01*\nX5000000Y0D02N1*\nX6000000Y0D01*\nM02*\n";

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).expect("write input");
    path.to_str().expect("temp path is UTF-8").to_owned()
}

fn codes(envelope: &Value) -> Vec<&str> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|diag| diag["code"].as_str().expect("code"))
        .collect()
}

#[test]
fn measure_blocks_copper_area_after_malformed_word() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let path = write(
        dir.path(),
        "top.gbr",
        &format!("%TF.FileFunction,Copper,L1,Top*%\n{HEAD}{N1_REPRO}"),
    );
    let (stdout, code) = run_cli(&["measure", &path, "--only", "copper_area", "--json"]);
    assert_eq!(code, 0, "{stdout}");
    let envelope: Value = serde_json::from_str(&stdout).expect("envelope is JSON");
    assert_eq!(envelope["status"], "blocked", "{envelope}");
    assert!(
        envelope["data"]["layers"][0]["copper_area"].is_null(),
        "{envelope}"
    );
    assert!(
        codes(&envelope).contains(&"gerber_operation_malformed"),
        "{:?}",
        codes(&envelope)
    );

    let (mcp_text, is_error) = run_mcp_tool(
        "pcb_measure",
        json!({"inputs": [path], "only": ["copper_area"]}),
    );
    assert!(!is_error);
    assert_eq!(mcp_text, stdout.trim_end_matches('\n'));
}

#[test]
fn inspect_unknown_flood_output_is_bounded() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let mut text = HEAD.to_owned();
    text.push_str(&"Q*\n".repeat(200_000));
    text.push_str("M02*\n");
    let path = write(dir.path(), "flood.gbr", &text);
    let (stdout, code) = run_cli(&["inspect", &path, "--json"]);
    assert_eq!(code, 0);
    assert!(stdout.len() < 200_000, "stdout is {} bytes", stdout.len());
    let envelope: Value = serde_json::from_str(&stdout).expect("envelope is JSON");
    let diagnostics = envelope["diagnostics"].as_array().expect("diagnostics");
    assert!(
        diagnostics.len() <= 105,
        "{} diagnostics",
        diagnostics.len()
    );
    assert!(codes(&envelope).contains(&"gerber_diagnostics_suppressed"));
}
