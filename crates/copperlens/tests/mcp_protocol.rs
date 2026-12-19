//! MCP stdio 协议健壮性（G1 C+）。所有者：TASK-006
//!
//! 主证据是原始行：会话既在进程内经 `mcp::serve` 运行（输入经小容量 BufReader 逐块读取，覆盖跨块
//! 分帧），也经 `copperlens mcp` 子进程运行（真实 stdin / stdout）。每个会话的全部错误响应都检查
//! error.code 不落在 −32099…−32000。

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use copperlens::dispatch::DefaultHandler;
use copperlens::mcp::{
    serve, ToolHandler, LATEST_PROTOCOL_VERSION, MAX_LINE_BYTES, SUPPORTED_PROTOCOL_VERSIONS,
};
use copperlens_model::diag::{CommonCode, Diagnostic};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::schema::mcp_tools;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;

fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn ping(id: u64) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"ping"}}"#)
}

fn pong(id: u64) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{}}}}"#)
}

fn initialize(id: u64, version: &str) -> String {
    request(
        id,
        "initialize",
        json!({
            "protocolVersion": version,
            "capabilities": {},
            "clientInfo": {"name": "mcp-protocol-test", "version": "0"}
        }),
    )
}

fn call(id: u64, tool: &str, arguments: Value) -> String {
    request(
        id,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    )
}

/// 把若干行拼成以换行结尾的输入。
fn input(lines: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

/// 进程内运行一个会话：serve 必须在 EOF 时返回 Ok；返回全部输出行。
fn serve_bytes(handler: &dyn ToolHandler, bytes: &[u8], capacity: usize) -> Vec<String> {
    let mut output = Vec::new();
    serve(
        BufReader::with_capacity(capacity, bytes),
        &mut output,
        handler,
    )
    .expect("serve returns Ok at EOF");
    let text = String::from_utf8(output).expect("responses are UTF-8");
    assert!(
        text.is_empty() || text.ends_with('\n'),
        "every response ends with a newline: {text:?}"
    );
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    assert_no_reserved_codes(&lines);
    lines
}

fn session(lines: &[&str]) -> Vec<String> {
    serve_bytes(&DefaultHandler, &input(lines), 7)
}

fn parse(line: &str) -> Value {
    serde_json::from_str(line).unwrap_or_else(|e| panic!("response is not JSON ({e}): {line}"))
}

/// 所有响应的 error.code 都不在 −32099…−32000。
fn assert_no_reserved_codes(lines: &[String]) {
    for line in lines {
        let response = parse(line);
        assert_eq!(response["jsonrpc"], "2.0", "{line}");
        if let Some(code) = response.get("error").map(|e| &e["code"]) {
            let code = code
                .as_i64()
                .unwrap_or_else(|| panic!("integer code: {line}"));
            assert!(!(-32099..=-32000).contains(&code), "{line}");
        }
    }
}

/// 断言一条错误响应的 code 与 id，返回 message。
fn expect_error(line: &str, id: Value, code: i64) -> String {
    let response = parse(line);
    assert_eq!(response["id"], id, "{line}");
    assert_eq!(response["error"]["code"], code, "{line}");
    assert!(response.get("result").is_none(), "{line}");
    response["error"]["message"]
        .as_str()
        .unwrap_or_else(|| panic!("string message: {line}"))
        .to_owned()
}

/// tools/call 的结果。
struct ToolResult {
    text: String,
    structured: Option<Value>,
    is_error: bool,
}

fn tool_result(line: &str, id: u64) -> ToolResult {
    let response = parse(line);
    assert_eq!(response["id"], id, "{line}");
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("tools/call answers with a result: {line}"));
    let content = result["content"]
        .as_array()
        .unwrap_or_else(|| panic!("content array: {line}"));
    assert_eq!(content.len(), 1, "{line}");
    assert_eq!(content[0]["type"], "text", "{line}");
    let text = content[0]["text"].as_str().expect("text").to_owned();
    let structured = result.get("structuredContent").cloned();
    if structured.is_some() {
        // structuredContent 以 RawValue 嵌入，与 TextContent 是同一段文本
        assert!(
            line.contains(&format!(r#""structuredContent":{text}"#)),
            "{line}"
        );
    }
    assert!(result.get("outputSchema").is_none(), "{line}");
    ToolResult {
        text,
        structured,
        is_error: result["isError"]
            .as_bool()
            .unwrap_or_else(|| panic!("isError is a boolean: {line}")),
    }
}

/// 失败信封的 error_code。
fn error_code_of(text: &str) -> String {
    let envelope = parse(text);
    assert_eq!(envelope["ok"], false, "{text}");
    envelope["error_code"]
        .as_str()
        .unwrap_or_else(|| panic!("error_code: {text}"))
        .to_owned()
}

#[test]
fn bom_prefixed_initialize_is_answered() {
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice(initialize(1, "2025-06-18").as_bytes());
    bytes.extend_from_slice(b"\r\n");
    bytes.extend_from_slice(INITIALIZED.as_bytes());
    bytes.extend_from_slice(b"\r\n");
    bytes.extend_from_slice(ping(2).as_bytes());
    bytes.extend_from_slice(b"\r\n");
    let out = serve_bytes(&DefaultHandler, &bytes, 7);
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(
        out[0],
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","#,
            r#""capabilities":{"tools":{"listChanged":false}},"#,
            r#""serverInfo":{"name":"copperlens","version":"0.0.0"}}}"#
        )
    );
    assert_eq!(out[1], pong(2));
}

#[test]
fn non_json_line_is_a_parse_error_and_the_session_continues() {
    let out = session(&["this is not json", "{\"jsonrpc\":", &ping(2)]);
    assert_eq!(out.len(), 3, "{out:?}");
    expect_error(&out[0], Value::Null, PARSE_ERROR);
    expect_error(&out[1], Value::Null, PARSE_ERROR);
    assert_eq!(out[2], pong(2));
}

#[test]
fn non_utf8_line_is_a_parse_error_and_the_session_continues() {
    let mut bytes = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"p\xFFng\"}\n".to_vec();
    bytes.extend_from_slice(b"\xC3\x28\n");
    bytes.extend_from_slice(&input(&[&ping(2)]));
    let out = serve_bytes(&DefaultHandler, &bytes, 7);
    assert_eq!(out.len(), 3, "{out:?}");
    expect_error(&out[0], Value::Null, PARSE_ERROR);
    expect_error(&out[1], Value::Null, PARSE_ERROR);
    assert_eq!(out[2], pong(2));
}

/// 超长行：内容恰好 MAX_LINE_BYTES 的行照常处理，多 1 字节即 −32600（id null），会话继续。
fn oversized_input() -> Vec<u8> {
    let filler = |len: usize| {
        let mut line = br#"{"jsonrpc":"2.0","id":7,"method":"ping","params":{"pad":""#.to_vec();
        let tail = br#""}}"#;
        let pad = len - line.len() - tail.len();
        line.resize(line.len() + pad, b'x');
        line.extend_from_slice(tail);
        assert_eq!(line.len(), len);
        line
    };
    let mut bytes = filler(MAX_LINE_BYTES);
    bytes.push(b'\n');
    bytes.extend(filler(MAX_LINE_BYTES + 1));
    bytes.push(b'\n');
    bytes.extend_from_slice(&input(&[&ping(2)]));
    bytes
}

fn check_oversized_replies(out: &[String]) {
    assert_eq!(
        out.len(),
        3,
        "{:?}",
        out.iter()
            .map(|l| &l[..l.len().min(200)])
            .collect::<Vec<_>>()
    );
    assert_eq!(out[0], pong(7));
    let message = expect_error(&out[1], Value::Null, INVALID_REQUEST);
    assert!(message.contains("33554432"), "{message}");
    assert_eq!(out[2], pong(2));
}

#[test]
fn oversized_line_is_an_invalid_request_and_the_session_continues() {
    let bytes = oversized_input();
    check_oversized_replies(&serve_bytes(&DefaultHandler, &bytes, 8192));
}

#[test]
fn binary_rejects_an_oversized_line_and_continues() {
    let (code, out) = run_binary(&oversized_input());
    assert_eq!(code, 0);
    check_oversized_replies(&out);
}

#[test]
fn eof_ends_the_session_cleanly() {
    assert!(serve_bytes(&DefaultHandler, b"", 7).is_empty());
    // 最后一行没有换行也会被处理
    let out = serve_bytes(&DefaultHandler, ping(3).as_bytes(), 7);
    assert_eq!(out, [pong(3)]);

    let (code, out) = run_binary(b"");
    assert_eq!(code, 0);
    assert!(out.is_empty(), "{out:?}");
    let (code, out) = run_binary(&input(&[
        &initialize(1, "2025-11-25"),
        INITIALIZED,
        &ping(2),
    ]));
    assert_eq!(code, 0);
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(parse(&out[0])["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(out[1], pong(2));
}

#[test]
fn server_discover_first_gets_method_not_found_within_1000_ms() {
    let mut child = mcp_command().spawn().expect("spawn copperlens mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if tx.send(line.expect("read stdout")).is_err() {
                break;
            }
        }
    });

    // stdin 保持打开：服务端必须立即回复，而不是等待更多输入
    let started = Instant::now();
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":1,"method":"server/discover"}}"#
    )
    .unwrap();
    stdin.flush().unwrap();
    let line = rx
        .recv_timeout(Duration::from_millis(1000))
        .expect("server/discover is answered within 1000 ms");
    let elapsed = started.elapsed();
    let message = expect_error(&line, json!(1), METHOD_NOT_FOUND);
    assert!(message.contains("server/discover"), "{message}");
    assert!(elapsed < Duration::from_millis(1000), "{elapsed:?}");

    // 随后在同一连接上回退到 initialize
    writeln!(stdin, "{}", initialize(2, "2025-06-18")).unwrap();
    stdin.flush().unwrap();
    let line = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("initialize is answered");
    assert_eq!(parse(&line)["result"]["protocolVersion"], "2025-06-18");

    drop(stdin);
    let status = child.wait().expect("wait for copperlens mcp");
    assert!(status.success(), "{status:?}");
    reader.join().expect("stdout reader");
    assert!(rx.try_recv().is_err(), "no further output");
}

#[test]
fn requests_before_initialize_are_rejected_immediately() {
    let modern = request(
        3,
        "tools/list",
        json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}),
    );
    let out = session(&[
        &call(1, "pcb_inspect", json!({"inputs": ["a.gbr"]})),
        &request(2, "tools/list", json!({})),
        &modern,
        &request(4, "server/discover", json!({})),
        &ping(5),
        &initialize(6, "2025-06-18"),
        &ping(7),
    ]);
    assert_eq!(out.len(), 7, "{out:?}");
    for (line, id) in out[..3].iter().zip(1..) {
        let message = expect_error(line, json!(id), INVALID_REQUEST);
        assert_eq!(message, "server not initialized");
    }
    expect_error(&out[3], json!(4), METHOD_NOT_FOUND);
    assert_eq!(out[4], pong(5));
    assert_eq!(parse(&out[5])["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(out[6], pong(7));
}

#[test]
fn notifications_get_no_reply() {
    let out = session(&[
        INITIALIZED,
        &initialize(1, "2025-06-18"),
        INITIALIZED,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/unknown"}"#,
        r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"pcb_nope"}}"#,
        // 客户端发来的响应与空白行同样不回复
        r#"{"jsonrpc":"2.0","id":99,"result":{}}"#,
        r#"{"jsonrpc":"2.0","id":98,"error":{"code":-1,"message":"x"}}"#,
        "",
        "   \t",
        &ping(2),
    ]);
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(parse(&out[0])["id"], 1);
    assert_eq!(out[1], pong(2));
}

#[test]
fn protocol_version_negotiation() {
    let cases = [
        ("2024-11-05", "2024-11-05", false),
        ("2025-03-26", "2025-03-26", false),
        ("2025-06-18", "2025-06-18", true),
        ("2025-11-25", "2025-11-25", true),
        ("2099-01-01", LATEST_PROTOCOL_VERSION, true),
        ("2026-07-28", LATEST_PROTOCOL_VERSION, true),
    ];
    for (requested, negotiated, structured) in cases {
        let out = session(&[
            &initialize(1, requested),
            INITIALIZED,
            &call(2, "pcb_diff", json!({"old": ["a.gbr"], "new": ["b.gbr"]})),
        ]);
        assert_eq!(out.len(), 2, "{requested}: {out:?}");
        assert_eq!(
            parse(&out[0])["result"]["protocolVersion"],
            negotiated,
            "{requested}"
        );
        let result = tool_result(&out[1], 2);
        assert!(result.is_error, "{requested}");
        assert_eq!(error_code_of(&result.text), "unsupported_command");
        assert_eq!(result.structured.is_some(), structured, "{requested}");
        if let Some(structured) = result.structured {
            assert_eq!(structured, parse(&result.text), "{requested}");
        }
    }
    assert_eq!(LATEST_PROTOCOL_VERSION, "2025-11-25");
    assert_eq!(
        SUPPORTED_PROTOCOL_VERSIONS,
        ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"]
    );
}

#[test]
fn malformed_initialize_params_negotiate_the_latest_version() {
    let out = session(&[r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#]);
    assert_eq!(
        parse(&out[0])["result"]["protocolVersion"],
        LATEST_PROTOCOL_VERSION
    );
    let out = session(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":7}}"#,
    ]);
    assert_eq!(
        parse(&out[0])["result"]["protocolVersion"],
        LATEST_PROTOCOL_VERSION
    );
}

#[test]
fn second_initialize_is_an_invalid_request() {
    let out = session(&[
        &initialize(1, "2025-06-18"),
        &initialize(2, "2024-11-05"),
        &call(3, "pcb_diff", json!({"old": ["a.gbr"], "new": ["b.gbr"]})),
    ]);
    assert_eq!(out.len(), 3, "{out:?}");
    expect_error(&out[1], json!(2), INVALID_REQUEST);
    // 会话仍按第一次协商的版本运行
    assert!(tool_result(&out[2], 3).structured.is_some());
}

#[test]
fn tools_list_is_the_command_spec_projection() {
    let out = session(&[
        &initialize(1, "2025-06-18"),
        &request(2, "tools/list", json!({})),
    ]);
    let tools = serde_json::to_string(&mcp_tools()).unwrap();
    assert_eq!(
        out[1],
        format!(r#"{{"jsonrpc":"2.0","id":2,"result":{{"tools":{tools}}}}}"#)
    );
    let names: Vec<String> = parse(&out[1])["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        [
            "pcb_inspect",
            "pcb_query",
            "pcb_measure",
            "pcb_render",
            "pcb_audit",
            "pcb_diff",
            "pcb_annotate"
        ]
    );
    assert!(!out[1].contains("outputSchema"));
}

#[test]
fn unknown_method_and_unknown_tool() {
    let out = session(&[
        &initialize(1, "2025-06-18"),
        &request(2, "resources/list", json!({})),
        &request(3, "server/discover", json!({})),
        &call(4, "pcb_nope", json!({})),
        &call(5, "inspect", json!({"inputs": ["a.gbr"]})),
        &request(6, "tools/call", json!({"arguments": {}})),
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#,
        &request(
            8,
            "tools/call",
            json!({"name": "pcb_query", "arguments": ["a.gbr"]}),
        ),
        &ping(9),
    ]);
    assert_eq!(out.len(), 9, "{out:?}");
    expect_error(&out[1], json!(2), METHOD_NOT_FOUND);
    expect_error(&out[2], json!(3), METHOD_NOT_FOUND);
    for (line, id) in out[3..8].iter().zip(4..) {
        expect_error(line, json!(id), INVALID_PARAMS);
    }
    assert_eq!(out[8], pong(9));
}

#[test]
fn argument_errors_are_tool_errors() {
    let calls = [
        ("pcb_query", json!({"inputs": "a.gbr"})),
        ("pcb_query", json!({"inputs": ["a.gbr"], "limit": "10"})),
        ("pcb_query", json!({"inputs": ["a.gbr"], "limit": 0})),
        (
            "pcb_query",
            json!({"inputs": ["a.gbr"], "bbox": "10,0,0,10"}),
        ),
        ("pcb_inspect", json!({})),
        ("pcb_inspect", json!({"inputs": ["a.gbr"], "bogus": 1})),
        (
            "pcb_inspect",
            json!({"inputs": ["a.gbr"], "excellon_format": ["metric"]}),
        ),
        (
            "pcb_measure",
            json!({"inputs": ["a.gbr"], "only": ["volume"]}),
        ),
        // force 只属于 CLI（cli_only），pcb_render 不接受
        (
            "pcb_render",
            json!({"inputs": ["a.gbr"], "out": "o.png", "force": true}),
        ),
        ("pcb_render", json!({"inputs": ["a.gbr"], "out": "o.svg"})),
    ];
    let mut lines = vec![initialize(1, "2025-06-18")];
    lines.extend(
        calls
            .iter()
            .zip(2..)
            .map(|((tool, args), id)| call(id, tool, args.clone())),
    );
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let out = session(&refs);
    assert_eq!(out.len(), calls.len() + 1, "{out:?}");
    for ((line, id), (tool, args)) in out[1..].iter().zip(2..).zip(&calls) {
        let result = tool_result(line, id);
        assert!(result.is_error, "{tool} {args}");
        assert_eq!(error_code_of(&result.text), "invalid_args", "{tool} {args}");
    }
}

/// 对 pcb_inspect panic 的 handler；其余工具交给默认 handler。
struct PanicOnInspect;

impl ToolHandler for PanicOnInspect {
    fn call(&self, tool: &str, args: &Map<String, Value>) -> Result<CommandOutput, CommandError> {
        if tool == "pcb_inspect" {
            panic!("injected failure");
        }
        DefaultHandler.call(tool, args)
    }
}

#[test]
fn handler_panic_is_an_internal_tool_error_and_the_session_continues() {
    let bytes = input(&[
        &initialize(1, "2025-06-18"),
        &call(2, "pcb_inspect", json!({"inputs": ["a.gbr"]})),
        &ping(3),
        &call(4, "pcb_diff", json!({"old": ["a.gbr"], "new": ["b.gbr"]})),
    ]);
    let out = serve_bytes(&PanicOnInspect, &bytes, 7);
    assert_eq!(out.len(), 4, "{out:?}");
    let result = tool_result(&out[1], 2);
    assert!(result.is_error);
    assert_eq!(error_code_of(&result.text), "internal");
    assert!(result.text.contains("injected failure"), "{}", result.text);
    assert_eq!(out[2], pong(3));
    assert_eq!(
        error_code_of(&tool_result(&out[3], 4).text),
        "unsupported_command"
    );
}

/// 返回 Blocked 结果的 handler；data 含 6 位小数的原始数字文本。
struct BlockedHandler;

impl ToolHandler for BlockedHandler {
    fn call(&self, _tool: &str, _args: &Map<String, Value>) -> Result<CommandOutput, CommandError> {
        let data = RawValue::from_string(r#"{"area_mm2":1.500000}"#.to_owned()).unwrap();
        let diagnostic = Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "bad number")
            .blocking(["file:a.gbr/units"]);
        CommandOutput::new(&data, vec![diagnostic])
    }
}

#[test]
fn blocked_results_are_not_tool_errors() {
    let bytes = input(&[
        &initialize(1, "2025-06-18"),
        &call(2, "pcb_measure", json!({"inputs": ["a.gbr"]})),
    ]);
    let out = serve_bytes(&BlockedHandler, &bytes, 7);
    let result = tool_result(&out[1], 2);
    assert!(!result.is_error);
    assert!(
        result
            .text
            .starts_with(r#"{"ok":true,"status":"blocked","command":"measure","version":"0.0.0","#),
        "{}",
        result.text
    );
    // G2：数字文本原样保留（TextContent 与 structuredContent 都是 1.500000）
    assert!(
        result.text.contains(r#""data":{"area_mm2":1.500000}"#),
        "{}",
        result.text
    );
    assert!(
        out[1].contains(r#""structuredContent":{"ok":true"#),
        "{}",
        out[1]
    );
    assert!(out[1].contains(r#""area_mm2":1.500000}"#), "{}", out[1]);
}

#[test]
fn ids_are_echoed_verbatim_and_validated() {
    let out = session(&[
        r#"{"jsonrpc":"2.0","id":"req-1","method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":18446744073709551615,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":-5,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":{"a":1},"method":"ping"}"#,
        r#"{"id":3,"method":"ping"}"#,
        r#"{"jsonrpc":"1.0","id":4,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":5}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":7}"#,
        r#"[{"jsonrpc":"2.0","id":8,"method":"ping"}]"#,
        r#""ping""#,
    ]);
    assert_eq!(out.len(), 12, "{out:?}");
    assert_eq!(out[0], r#"{"jsonrpc":"2.0","id":"req-1","result":{}}"#);
    assert_eq!(
        out[1],
        r#"{"jsonrpc":"2.0","id":18446744073709551615,"result":{}}"#
    );
    assert_eq!(out[2], r#"{"jsonrpc":"2.0","id":-5,"result":{}}"#);
    for line in &out[3..6] {
        expect_error(line, Value::Null, INVALID_REQUEST);
    }
    expect_error(&out[6], json!(3), INVALID_REQUEST);
    expect_error(&out[7], json!(4), INVALID_REQUEST);
    expect_error(&out[8], json!(5), INVALID_REQUEST);
    expect_error(&out[9], Value::Null, INVALID_REQUEST);
    expect_error(&out[10], Value::Null, INVALID_REQUEST);
    expect_error(&out[11], Value::Null, INVALID_REQUEST);
}

fn mcp_command() -> Command {
    let mut cmd = Command::new(BIN);
    cmd.arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(key);
        }
    }
    cmd
}

/// 子进程会话：写完全部输入后关闭 stdin，返回退出码与输出行。
fn run_binary(bytes: &[u8]) -> (i32, Vec<String>) {
    let mut child = mcp_command().spawn().expect("spawn copperlens mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    let bytes = bytes.to_vec();
    let writer = thread::spawn(move || stdin.write_all(&bytes));
    let output = child.wait_with_output().expect("wait for copperlens mcp");
    writer.join().expect("stdin writer").expect("write stdin");
    assert!(
        output.stderr.is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).expect("responses are UTF-8");
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    assert_no_reserved_codes(&lines);
    (output.status.code().expect("exit code"), lines)
}
