//! inspect / query 的 CLI 与 MCP 对拍。所有者：TASK-014
//!
//! 同一请求分别经 `copperlens <verb> … --json` 与 `copperlens mcp` 的 pcb_inspect / pcb_query 执行：
//! CLI stdout 去掉末尾换行后与 MCP content[0].text 逐字节相同，CLI 退出码非 0 ⇔ isError。

mod support;

use std::path::PathBuf;

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

fn fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
        .to_str()
        .expect("fixture path is UTF-8")
        .to_owned()
}

/// 对拍一个用例，返回 CLI 的 JSON 文本（不含末尾换行）。
fn assert_parity(cli: &[&str], tool: &str, arguments: Value) -> String {
    let mut args = cli.to_vec();
    args.push("--json");
    let (stdout, code) = run_cli(&args);
    let label = cli.join(" ");
    let cli_text = stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("{label}: stdout ends with a newline: {stdout:?}"));
    let (mcp_text, is_error) = run_mcp_tool(tool, arguments);
    assert_eq!(cli_text, mcp_text, "{label}: CLI --json != MCP TextContent");
    assert_eq!(code != 0, is_error, "{label}: exit code {code} vs isError");
    cli_text.to_owned()
}

fn envelope(text: &str) -> Value {
    serde_json::from_str(text).expect("envelope is JSON")
}

#[test]
fn inspect_cli_json_equals_mcp_text() {
    let kicad = fixture("generated/packages/kicad-style.zip");
    let altium = fixture("generated/packages/altium-style");
    let headless = fixture("handwritten/negative/excellon-headless.drl");

    let text = assert_parity(
        &["inspect", &kicad],
        "pcb_inspect",
        json!({"inputs": [kicad]}),
    );
    assert_eq!(envelope(&text)["status"], "ok");

    assert_parity(
        &["inspect", &altium],
        "pcb_inspect",
        json!({"inputs": [altium]}),
    );

    let text = assert_parity(
        &["inspect", &headless],
        "pcb_inspect",
        json!({"inputs": [headless]}),
    );
    assert_eq!(envelope(&text)["status"], "blocked");

    let text = assert_parity(
        &[
            "inspect",
            &headless,
            "--excellon-format",
            "excellon-headless.drl=inch,tz,2:4",
        ],
        "pcb_inspect",
        json!({"inputs": [headless], "excellon_format": ["excellon-headless.drl=inch,tz,2:4"]}),
    );
    assert_eq!(envelope(&text)["status"], "ok");

    // 覆盖参数指向不存在的 path：两侧都是 invalid_args
    let text = assert_parity(
        &["inspect", &headless, "--excellon-format", "nope.drl=inch"],
        "pcb_inspect",
        json!({"inputs": [headless], "excellon_format": ["nope.drl=inch"]}),
    );
    assert_eq!(envelope(&text)["error_code"], "invalid_args");
}

#[test]
fn query_cli_json_equals_mcp_text() {
    let kicad = fixture("generated/packages/kicad-style.zip");
    let altium = fixture("generated/packages/altium-style");

    let first = assert_parity(
        &["query", &kicad, "--role", "copper_top", "--limit", "5"],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_top"], "limit": 5}),
    );
    let cursor = envelope(&first)["data"]["next_cursor"]
        .as_str()
        .expect("the first page of copper_top has a next cursor")
        .to_owned();

    assert_parity(
        &["query", &kicad, "--tool", "T01", "--limit", "5"],
        "pcb_query",
        json!({"inputs": [kicad], "tool": ["T01"], "limit": 5}),
    );
    assert_parity(
        &["query", &altium, "--bbox", "0,0,10000000,10000000"],
        "pcb_query",
        json!({"inputs": [altium], "bbox": "0,0,10000000,10000000"}),
    );

    let second = assert_parity(
        &[
            "query",
            &kicad,
            "--role",
            "copper_top",
            "--limit",
            "5",
            "--cursor",
            &cursor,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_top"], "limit": 5, "cursor": cursor}),
    );
    assert_eq!(envelope(&second)["ok"], true);

    // 游标与查询不符：两侧都是 invalid_args
    let mismatch = assert_parity(
        &[
            "query",
            &kicad,
            "--role",
            "copper_bottom",
            "--cursor",
            &cursor,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_bottom"], "cursor": cursor}),
    );
    assert_eq!(envelope(&mismatch)["error_code"], "invalid_args");
}

#[test]
fn query_x2_filters_cli_mcp() {
    let kicad = fixture("generated/packages/kicad-style.zip");
    let text = assert_parity(
        &["query", &kicad, "--net", "GND"],
        "pcb_query",
        json!({"inputs": [kicad], "net": ["GND"]}),
    );
    let out = envelope(&text);
    let data = &out["data"];
    assert!(data["total"].as_u64().expect("total") >= 1, "{text}");
    for row in data["rows"].as_array().expect("rows") {
        let nets = row["attrs"][".N"].as_array().expect(".N");
        assert!(nets.contains(&json!("GND")), "{row}");
    }
    let unavailable = data["x2_unavailable_layers"]
        .as_array()
        .expect("x2_unavailable_layers");
    assert!(
        unavailable.contains(&json!({
            "path": "kicad-style.zip!/board-PTH.drl",
            "reason": "excellon_no_object_attributes"
        })),
        "{text}"
    );

    assert_parity(
        &["query", &kicad, "--pin", "U1:1"],
        "pcb_query",
        json!({"inputs": [kicad], "pin": ["U1:1"]}),
    );
    assert_parity(
        &["query", &kicad, "--component", "U1"],
        "pcb_query",
        json!({"inputs": [kicad], "component": ["U1"]}),
    );
    assert_parity(
        &["query", &kicad, "--aper-function", "ViaDrill"],
        "pcb_query",
        json!({"inputs": [kicad], "aper_function": ["ViaDrill"]}),
    );

    // 带 X2 过滤的分页与续页
    let first = assert_parity(
        &["query", &kicad, "--net", "GND", "--limit", "2"],
        "pcb_query",
        json!({"inputs": [kicad], "net": ["GND"], "limit": 2}),
    );
    let cursor = envelope(&first)["data"]["next_cursor"]
        .as_str()
        .expect("GND spans more than one page of 2")
        .to_owned();
    let second = assert_parity(
        &[
            "query", &kicad, "--net", "GND", "--limit", "2", "--cursor", &cursor,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "net": ["GND"], "limit": 2, "cursor": cursor}),
    );
    assert_eq!(envelope(&second)["ok"], true);

    // 改动前发出的游标（基线 golden query-kicad-style-copper-top）仍有效
    let old = "c1.0000000000000005.658dc808fec561bd";
    let text = assert_parity(
        &[
            "query",
            &kicad,
            "--role",
            "copper_top",
            "--limit",
            "5",
            "--cursor",
            old,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_top"], "limit": 5, "cursor": old}),
    );
    assert_eq!(envelope(&text)["data"]["returned"], 5);
}
