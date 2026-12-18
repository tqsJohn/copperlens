//! 超长 %AM 运算符链不再使 CLI / MCP 进程中止（SEC-001）。所有者：TASK-001
//!
//! 修复前 `1+1+…`（约 16 万项以上）在构造 / 释放宏表达式时递归爆栈，进程以 exit 134 中止，
//! MCP 会话整体退出。现在解析期按树高度拒绝：CLI 正常退出，MCP 回复工具结果后会话继续。

mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use support::{run_cli, run_mcp_tool};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");

/// 在 dir 中写 chain.gbr：铜层，宏 CHAIN 的直径为 `1` 后接 200_000 个 `+1`，并在原点闪光。
fn write_chain(dir: &Path) -> PathBuf {
    let mut text = String::from("%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n");
    text.push_str("%AMCHAIN*1,1,1");
    text.push_str(&"+1".repeat(200_000));
    text.push_str(",0,0*%\n%ADD10CHAIN*%\nD10*\nX0Y0D03*\nM02*\n");
    let path = dir.join("chain.gbr");
    std::fs::write(&path, text).expect("write chain.gbr");
    path
}

/// 信封 ok 为 true，且诊断中有 gerber_macro_invalid。
fn assert_envelope(text: &str) {
    let envelope: Value = serde_json::from_str(text).expect("JSON envelope");
    assert_eq!(envelope["ok"], true, "{text}");
    let codes: Vec<&str> = envelope["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"gerber_macro_invalid"), "{codes:?}");
}

#[test]
fn cli_inspect_long_macro_chain_exits_zero() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_chain(dir.path());
    let (stdout, code) = run_cli(&["inspect", path.to_str().expect("UTF-8 path"), "--json"]);
    assert_eq!(code, 0, "{stdout}");
    assert_envelope(&stdout);
}

#[test]
fn mcp_inspect_long_macro_chain_replies_and_session_continues() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_chain(dir.path());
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
            "params": {"name": "pcb_inspect", "arguments": {"inputs": [path]}}
        }),
        json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
    ];
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();

    let mut cmd = Command::new(BIN);
    cmd.arg("mcp")
        .current_dir(dir.path())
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
    let output = support::wait_with_deadline(child, Duration::from_secs(60), "copperlens mcp");
    writer.join().expect("stdin writer").expect("write stdin");

    let stdout = String::from_utf8(output.stdout).expect("responses are UTF-8");
    let responses: Vec<&str> = stdout.lines().collect();
    assert_eq!(responses.len(), 3, "{stdout}");
    let call: Value = serde_json::from_str(responses[1]).expect("tools/call response");
    assert_eq!(call["id"], 1, "{stdout}");
    assert_eq!(call["result"]["isError"], false, "{stdout}");
    assert_envelope(
        call["result"]["content"][0]["text"]
            .as_str()
            .expect("text content"),
    );
    assert_eq!(responses[2], r#"{"jsonrpc":"2.0","id":2,"result":{}}"#);
    assert_eq!(output.status.code(), Some(0), "copperlens mcp exit code");
}

#[test]
fn mcp_measure_long_macro_chain_replies() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_chain(dir.path());
    // run_mcp_tool 断言 mcp 子进程退出码为 0
    let (text, is_error) = run_mcp_tool("pcb_measure", json!({"inputs": [path]}));
    assert!(!is_error, "{text}");
    assert_envelope(&text);
}
