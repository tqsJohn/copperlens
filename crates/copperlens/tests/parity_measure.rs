//! measure 的 CLI 与 MCP 对拍。所有者：TASK-016
//!
//! 同一请求分别经 `copperlens measure … --json` 与 `copperlens mcp` 的 pcb_measure 执行：
//! CLI stdout 去掉末尾换行后与 MCP content[0].text 逐字节相同，CLI 退出码非 0 ⇔ isError；
//! 协商 2025-06-18 时 structuredContent 与 CLI stdout 解析出的 JSON 值相同。

mod support;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");

fn fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
        .to_str()
        .expect("fixture path is UTF-8")
        .to_owned()
}

/// 经 `copperlens mcp`（协商 2025-06-18）调用一次 pcb_measure，返回 tools/call 结果的 structuredContent。
///
/// 子进程环境与 support 相同：清除 COPPERLENS_*，工作目录为新建的临时目录。
fn mcp_structured_content(arguments: Value) -> Value {
    let cwd = tempfile::tempdir().expect("create temp dir");
    let lines = [
        json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "copperlens-tests", "version": "0"}
            }
        }),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "pcb_measure", "arguments": arguments}
        }),
    ];
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();

    let mut cmd = Command::new(BIN);
    cmd.arg("mcp")
        .current_dir(cwd.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(key);
        }
    }
    let mut child = cmd.spawn().expect("spawn copperlens mcp");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let writer = thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().expect("wait for copperlens mcp");
    writer.join().expect("stdin writer").expect("write stdin");
    assert_eq!(output.status.code(), Some(0), "copperlens mcp exit code");

    let stdout = String::from_utf8(output.stdout).expect("responses are UTF-8");
    let call = stdout
        .lines()
        .nth(1)
        .unwrap_or_else(|| panic!("tools/call response: {stdout}"));
    let call: Value = serde_json::from_str(call).expect("tools/call response is JSON");
    assert_eq!(call["id"], 1, "{stdout}");
    call["result"]
        .get("structuredContent")
        .unwrap_or_else(|| panic!("2025-06-18 carries structuredContent: {stdout}"))
        .clone()
}

/// 对拍 `measure <input> --json` 与 pcb_measure {"inputs": [input]}，返回 CLI 输出解析出的信封。
fn assert_parity(input: &str) -> Value {
    let (stdout, code) = run_cli(&["measure", input, "--json"]);
    let cli_text = stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("{input}: stdout ends with a newline: {stdout:?}"));
    let arguments = json!({"inputs": [input]});
    let (mcp_text, is_error) = run_mcp_tool("pcb_measure", arguments.clone());
    assert_eq!(cli_text, mcp_text, "{input}: CLI --json != MCP TextContent");
    assert_eq!(code != 0, is_error, "{input}: exit code {code} vs isError");

    let envelope: Value = serde_json::from_str(cli_text).expect("envelope is JSON");
    assert_eq!(
        mcp_structured_content(arguments),
        envelope,
        "{input}: structuredContent != CLI JSON"
    );
    envelope
}

/// 信封里唯一一层的测量结果。
fn only_layer(envelope: &Value) -> &Value {
    let layers = envelope["data"]["layers"].as_array().expect("data.layers");
    assert_eq!(layers.len(), 1, "{envelope}");
    &layers[0]
}

/// 信封诊断中的 code 列表。
fn codes(envelope: &Value) -> Vec<&str> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|diag| diag["code"].as_str().expect("code"))
        .collect()
}

#[test]
fn measure_kicad_style_cli_json_equals_mcp() {
    let envelope = assert_parity(&fixture("generated/packages/kicad-style"));
    assert_eq!(envelope["ok"], true);
    assert_eq!(envelope["status"], "ok");
    let layers = envelope["data"]["layers"].as_array().expect("data.layers");
    assert!(!layers.is_empty(), "{envelope}");
    for layer in layers {
        assert!(layer["copper_area"]["area_mm2"].is_object(), "{layer}");
    }
    assert!(
        envelope["data"]["annular_ring"]["plated"].is_object(),
        "{envelope}"
    );
}

#[test]
fn measure_rejections_cli_json_equals_mcp() {
    let ipneg = assert_parity(&fixture("handwritten/negative/gerber-ipneg.gbr"));
    assert_eq!(ipneg["status"], "blocked");
    assert!(only_layer(&ipneg)["copper_area"].is_null(), "{ipneg}");
    assert!(codes(&ipneg).contains(&"measure_image_polarity_negative"));

    let region = assert_parity(&fixture("handwritten/negative/gerber-invalid-region.gbr"));
    assert_eq!(region["status"], "blocked");
    assert!(only_layer(&region)["copper_area"].is_null(), "{region}");

    let missing_fs = assert_parity(&fixture("handwritten/negative/gerber-missing-fs.gbr"));
    assert_eq!(missing_fs["status"], "blocked");
    assert!(
        codes(&missing_fs).contains(&"measure_layer_geometry_blocked"),
        "{missing_fs}"
    );

    let headless = assert_parity(&fixture("handwritten/negative/excellon-headless.drl"));
    assert_eq!(headless["status"], "blocked");
    assert!(headless["data"]["annular_ring"].is_null(), "{headless}");
    assert!(codes(&headless).contains(&"measure_annular_drill_format_blocked"));
}
