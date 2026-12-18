//! 测试支持：hermetic 子进程运行 copperlens CLI 与 `copperlens mcp`。所有者：TASK-014
//!
//! 供多个测试文件以 `mod support;` 引用（inspect / query / measure / render 的对拍测试）：
//!
//! - 子进程清除全部 COPPERLENS_* 环境变量，stdin 为空（MCP 为管道），工作目录为新建的临时目录，
//!   因此输入应传绝对路径；
//! - [`run_cli`] 原样传入 argv（需要 JSON 时由调用方带 `--json`），返回 stdout 与退出码；
//! - [`run_mcp_tool`] 在一个会话中依次发送 initialize（2025-06-18）→ notifications/initialized →
//!   tools/call（按换行分帧），返回 content[0].text 与 isError；
//! - 子进程都经 [`wait_with_deadline`] 等待（BP2-007）：超时即 kill 并 panic，DoS 回归不会挂住测试。

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");
const PROTOCOL_VERSION: &str = "2025-06-18";

/// 工作目录设为 cwd，并清除 COPPERLENS_* 环境变量。
fn hermetic(cmd: &mut Command, cwd: &Path) {
    cmd.current_dir(cwd);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(key);
        }
    }
}

/// 运行 `copperlens <args…>`，返回 (stdout, 退出码)。
pub fn run_cli(args: &[&str]) -> (String, i32) {
    let cwd = tempfile::tempdir().expect("create temp dir");
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hermetic(&mut cmd, cwd.path());
    let child = cmd.spawn().expect("spawn copperlens");
    let output = wait_with_deadline(child, Duration::from_secs(120), "copperlens cli");
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let code = output.status.code().expect("copperlens exits with a code");
    (stdout, code)
}

/// 经 `copperlens mcp` 调用一次工具，返回 (content[0].text, isError)。
pub fn run_mcp_tool(tool: &str, arguments: Value) -> (String, bool) {
    let cwd = tempfile::tempdir().expect("create temp dir");
    let lines = [
        json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "copperlens-tests", "version": "0"}
            }
        }),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}
        }),
    ];
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();

    let mut cmd = Command::new(BIN);
    cmd.arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hermetic(&mut cmd, cwd.path());
    let mut child = cmd.spawn().expect("spawn copperlens mcp");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let writer = thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = wait_with_deadline(child, Duration::from_secs(120), "copperlens mcp");
    writer.join().expect("stdin writer").expect("write stdin");
    assert_eq!(output.status.code(), Some(0), "copperlens mcp exit code");

    let stdout = String::from_utf8(output.stdout).expect("responses are UTF-8");
    let responses: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        responses.len(),
        2,
        "initialize + tools/call responses: {stdout}"
    );
    let init: Value = serde_json::from_str(responses[0]).expect("initialize response");
    assert_eq!(
        init["result"]["protocolVersion"], PROTOCOL_VERSION,
        "{stdout}"
    );
    let call: Value = serde_json::from_str(responses[1]).expect("tools/call response");
    assert_eq!(call["id"], 1, "{stdout}");
    let result = &call["result"];
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("tools/call result has text content: {stdout}"))
        .to_owned();
    let is_error = result["isError"]
        .as_bool()
        .unwrap_or_else(|| panic!("tools/call result has isError: {stdout}"));
    (text, is_error)
}

/// 等待子进程退出并收集 stdout / stderr（各由一个线程读到 Vec）；超过 limit 时 kill、回收后 panic。
pub fn wait_with_deadline(mut child: Child, limit: Duration, what: &str) -> Output {
    fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                pipe.read_to_end(&mut buf).expect("read child pipe");
            }
            buf
        })
    }
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll child") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill child");
            child.wait().expect("reap child");
            panic!("{what} did not exit within {limit:?}");
        }
        thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: stdout.join().expect("stdout reader"),
        stderr: stderr.join().expect("stderr reader"),
    }
}
