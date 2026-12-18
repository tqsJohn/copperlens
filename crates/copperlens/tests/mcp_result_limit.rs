//! SEC-005：tools/call 的结果信封超过 MAX_RESULT_BYTES 时改为 isError = true、error_code
//! resource_limit 的失败信封，会话继续。

use std::io::BufReader;

use copperlens::mcp::{serve, ToolHandler, MAX_RESULT_BYTES};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use serde_json::{json, Map, Value};

/// 返回 bytes 字节长的字符串作为 data 的工具。
struct SizedHandler {
    bytes: usize,
}

impl ToolHandler for SizedHandler {
    fn call(&self, _tool: &str, _args: &Map<String, Value>) -> Result<CommandOutput, CommandError> {
        CommandOutput::new(&"x".repeat(self.bytes), vec![])
    }
}

fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// initialize → initialized → tools/call(pcb_inspect) → ping，返回全部回复行。
fn session(handler: &dyn ToolHandler) -> Vec<String> {
    let lines = [
        request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "mcp-result-limit-test", "version": "0"}
            }),
        ),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned(),
        request(
            2,
            "tools/call",
            json!({"name": "pcb_inspect", "arguments": {"path": "a.zip"}}),
        ),
        r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#.to_owned(),
    ];
    let mut input = Vec::new();
    for line in &lines {
        input.extend_from_slice(line.as_bytes());
        input.push(b'\n');
    }
    let mut output = Vec::new();
    serve(BufReader::new(input.as_slice()), &mut output, handler).expect("serve returns Ok");
    String::from_utf8(output)
        .expect("responses are UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn parse(line: &str) -> Value {
    serde_json::from_str(line).unwrap_or_else(|e| panic!("response is not JSON ({e})"))
}

#[test]
fn oversized_tool_result_becomes_resource_limit_error() {
    let out = session(&SizedHandler {
        bytes: 17 * 1024 * 1024,
    });
    assert_eq!(out.len(), 3, "initialize, tools/call and ping are answered");
    let call = &out[1];
    assert!(call.len() < 1024 * 1024, "reply is {} bytes", call.len());
    let reply = parse(call);
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["result"]["isError"], true);
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .expect("text content");
    let envelope = parse(text);
    assert_eq!(envelope["ok"], false);
    assert_eq!(envelope["error_code"], "resource_limit");
    let message = envelope["message"].as_str().expect("message");
    assert!(message.contains(&MAX_RESULT_BYTES.to_string()), "{message}");
    assert_eq!(out[2], r#"{"jsonrpc":"2.0","id":3,"result":{}}"#);
}

#[test]
fn result_at_limit_is_returned() {
    let out = session(&SizedHandler { bytes: 1024 * 1024 });
    assert_eq!(out.len(), 3);
    let reply = parse(&out[1]);
    assert_eq!(reply["result"]["isError"], false);
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .expect("text content");
    assert_eq!(parse(text)["ok"], true);
    assert_eq!(out[2], r#"{"jsonrpc":"2.0","id":3,"result":{}}"#);
}
