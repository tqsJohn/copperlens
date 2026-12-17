//! render 的 CLI 与 MCP 对拍。所有者：TASK-015
//!
//! 同一请求先经 `copperlens render … --json` 写出 out 并记录文件 SHA-256，删除该文件后再经
//! `copperlens mcp` 的 pcb_render 写同一路径：CLI stdout 去掉末尾换行后与 MCP content[0].text 逐字节
//! 相同，两次写出的文件字节相同。out 已存在时两侧都拒绝（invalid_args）且原文件不变，只有 CLI 的
//! --force 能覆盖。

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use support::{run_cli, run_mcp_tool};

fn fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
        .to_str()
        .expect("fixture path is UTF-8")
        .to_owned()
}

fn envelope(text: &str) -> Value {
    serde_json::from_str(text).expect("envelope is JSON")
}

fn sha256_of(path: &Path) -> String {
    format!("{:x}", Sha256::digest(fs::read(path).expect("read output")))
}

/// CLI stdout 去掉末尾换行。
fn json_text(stdout: &str) -> &str {
    stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("stdout ends with a newline: {stdout:?}"))
}

#[test]
fn render_cli_json_equals_mcp_text() {
    let kicad = fixture("generated/packages/kicad-style");
    let dir = tempfile::tempdir().expect("temp dir");
    for name in ["board.png", "board.pdf"] {
        let out_path = dir.path().join(name);
        let out = out_path.to_str().expect("out path is UTF-8");
        let cli = ["render", &kicad, "--out", out, "--dpi", "254", "--json"];

        let (stdout, code) = run_cli(&cli);
        assert_eq!(code, 0, "{name}: {stdout}");
        let cli_text = json_text(&stdout);
        let cli_sha = sha256_of(&out_path);
        assert_eq!(envelope(cli_text)["status"], "ok", "{name}");
        assert_eq!(envelope(cli_text)["data"]["sha256"], cli_sha.as_str());
        fs::remove_file(&out_path).expect("remove the CLI output");

        let arguments = json!({"inputs": [kicad], "out": out, "dpi": 254});
        let (mcp_text, is_error) = run_mcp_tool("pcb_render", arguments.clone());
        assert!(!is_error, "{name}: {mcp_text}");
        assert_eq!(cli_text, mcp_text, "{name}: CLI --json != MCP TextContent");
        assert_eq!(sha256_of(&out_path), cli_sha, "{name}: output bytes differ");

        // out 已存在：MCP 永不覆盖，CLI 不加 --force 也拒绝；两侧错误相同，原文件不变
        let (mcp_error, is_error) = run_mcp_tool("pcb_render", arguments);
        assert!(is_error, "{name}: {mcp_error}");
        assert_eq!(envelope(&mcp_error)["error_code"], "invalid_args");
        let (stdout, code) = run_cli(&cli);
        assert_eq!(code, 2, "{name}: {stdout}");
        assert_eq!(json_text(&stdout), mcp_error, "{name}: refusal parity");
        assert_eq!(sha256_of(&out_path), cli_sha, "{name}: file kept");

        let (stdout, code) = run_cli(&[
            "render", &kicad, "--out", out, "--dpi", "254", "--force", "--json",
        ]);
        assert_eq!(code, 0, "{name}: {stdout}");
        assert_eq!(json_text(&stdout), cli_text, "{name}: --force output");
        assert_eq!(sha256_of(&out_path), cli_sha, "{name}: --force bytes");
    }
}
