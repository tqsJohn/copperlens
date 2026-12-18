//! 手写 MCP JSON-RPC stdio（G1 C+）。所有者：TASK-006
//!
//! 同步单线程，不引入 tokio / rmcp 等运行期依赖。
//!
//! - 分帧：只按换行分帧，不解析 Content-Length。每行先去掉 UTF-8 BOM 与行尾 `\r`，空白行忽略；
//!   行长超过 [`MAX_LINE_BYTES`] → 丢弃到下一个换行并回 −32600（id null）；非 UTF-8 或非 JSON →
//!   −32700（id null），随后继续读下一行；stdin EOF → [`serve`] 返回 Ok（进程退出码 0）。
//! - 消息：无 id 的通知（含 notifications/initialized、notifications/cancelled）不回复；id 只接受
//!   字符串或整数，以 RawValue 原样回显；客户端发来的响应（无 method、有 result / error）忽略；
//!   不支持 JSON-RPC batch（数组回 −32600）。
//! - 代际：本服务只实现 legacy 代际（initialize 握手，协议版本 2024-11-05 至 2025-11-25）。每个
//!   请求先由 [`route`] 按会话状态判定所属代际再分派：initialize 之前只接受 initialize 与 ping，
//!   server/discover（modern 探测）立即回 −32601，其余请求（含带 `_meta.protocolVersion` 的 modern
//!   请求与 tools/call）立即回 −32600 "server not initialized"，从不沉默等待。以后增加 modern 代际时
//!   在 route 上增加分支。
//! - 协商：客户端版本属于 [`SUPPORTED_PROTOCOL_VERSIONS`] 则原样回显，否则回
//!   [`LATEST_PROTOCOL_VERSION`]；重复 initialize → −32600；capabilities 只声明
//!   `{"tools":{"listChanged":false}}`。
//! - 工具：tools/list 由 `copperlens_spec::schema::mcp_tools()` 生成，tools/call 的工具名只经
//!   `copperlens_spec::command_spec::find_tool` 认识（与 CommandSpec 投影同一来源）。未知工具 →
//!   −32602；参数校验失败、命令失败与 handler panic（catch_unwind，error_code internal，会话继续）
//!   都是 isError = true 的工具结果（失败信封）；Blocked 是 isError = false 的正常结果。协商版本
//!   ≥ 2025-06-18 时附 structuredContent（与 TextContent 同一段信封，RawValue 嵌入）；S1 不声明
//!   outputSchema（D9）。结果信封超过 [`MAX_RESULT_BYTES`] 时改为 isError = true、error_code
//!   resource_limit 的失败信封，会话继续。
//! - 错误码：只用 −32700 / −32600 / −32601 / −32602 / −32603（−32603 只用于协议层内部错误），
//!   不使用 JSON-RPC 保留给实现自定义的错误码区段。
//! - 日志只写 stderr。

use std::any::Any;
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::ExitCode;

use copperlens_model::error::ErrorCode;
use copperlens_spec::command_spec::find_tool;
use copperlens_spec::envelope::{error_json, success_json, CommandError, CommandOutput};
use copperlens_spec::schema::{mcp_tools, McpTool};
use serde::de::{Deserializer, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use crate::dispatch::DefaultHandler;

/// 支持的 legacy 协议版本，按时间顺序。
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 4] =
    ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// 客户端请求的版本不受支持时回复的版本。
pub const LATEST_PROTOCOL_VERSION: &str = "2025-11-25";

/// 一行（不含换行符）的最大字节数。
pub const MAX_LINE_BYTES: usize = 33_554_432;

/// 一次 tools/call 结果信封的最大字节数（16 MiB，MAX_LINE_BYTES 的一半：structuredContent 再复制
/// 一份时单行回复约 32 MiB）。
pub const MAX_RESULT_BYTES: usize = 16_777_216;

/// 从该协议版本起，tools/call 结果附 structuredContent。
const STRUCTURED_CONTENT_SINCE: &str = "2025-06-18";

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;

/// tools/call 的执行者。tool 为已经 `find_tool` 确认的 MCP 工具名。
pub trait ToolHandler {
    fn call(&self, tool: &str, args: &Map<String, Value>) -> Result<CommandOutput, CommandError>;
}

/// 在 input / output 上运行一个 MCP 会话，直到 input EOF（返回 Ok）或 I/O 出错。
pub fn serve<R: BufRead, W: Write>(
    mut input: R,
    mut output: W,
    handler: &dyn ToolHandler,
) -> io::Result<()> {
    let mut server = Server {
        session: Session::Uninitialized,
        handler,
    };
    let mut line = Vec::new();
    loop {
        let reply = match read_line(&mut input, &mut line)? {
            Frame::Eof => return Ok(()),
            Frame::TooLong => Some(error_reply(
                None,
                INVALID_REQUEST,
                &format!("invalid request: message exceeds {MAX_LINE_BYTES} bytes"),
            )),
            Frame::Line => server.handle_line(&line),
        };
        if let Some(reply) = reply {
            output.write_all(reply.as_bytes())?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

/// `copperlens mcp`：在 stdin / stdout 上运行 [`serve`]（[`DefaultHandler`]）。
pub fn run_stdio() -> ExitCode {
    let stdin = io::stdin();
    let stdout = io::stdout();
    match serve(stdin.lock(), stdout.lock(), &DefaultHandler) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error [internal]: MCP stdio transport failed: {e}");
            ExitCode::from(ErrorCode::Internal.exit_code())
        }
    }
}

/// 一次读行的结果。
#[derive(Debug, PartialEq, Eq)]
enum Frame {
    /// 没有更多输入。
    Eof,
    /// `line` 中是一行内容（不含换行符；输入末尾没有换行的最后一行也算）。
    Line,
    /// 该行超过 MAX_LINE_BYTES，已丢弃到换行处。
    TooLong,
}

/// 读到下一个 `\n`（或 EOF）为止；超长行不缓存超出部分。
fn read_line<R: BufRead>(input: &mut R, line: &mut Vec<u8>) -> io::Result<Frame> {
    line.clear();
    let mut started = false;
    let mut too_long = false;
    loop {
        let (used, complete) = {
            let available = match input.fill_buf() {
                Ok(available) => available,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if available.is_empty() {
                return Ok(match (started, too_long) {
                    (false, _) => Frame::Eof,
                    (true, true) => Frame::TooLong,
                    (true, false) => Frame::Line,
                });
            }
            started = true;
            let newline = available.iter().position(|&b| b == b'\n');
            let content = &available[..newline.unwrap_or(available.len())];
            if !too_long {
                if line.len() + content.len() > MAX_LINE_BYTES {
                    too_long = true;
                    line.clear();
                } else {
                    line.extend_from_slice(content);
                }
            }
            match newline {
                Some(i) => (i + 1, true),
                None => (available.len(), false),
            }
        };
        input.consume(used);
        if complete {
            return Ok(if too_long {
                Frame::TooLong
            } else {
                Frame::Line
            });
        }
    }
}

/// 会话状态（legacy 代际）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Session {
    Uninitialized,
    Initialized { version: &'static str },
}

/// 一个请求的去向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Initialize,
    Ping,
    ToolsList,
    ToolsCall { version: &'static str },
    NotInitialized,
    AlreadyInitialized,
    MethodNotFound,
}

/// 按会话状态判定请求所属代际并分派（见模块文档）。
fn route(session: Session, method: &str) -> Route {
    match session {
        Session::Uninitialized => match method {
            "initialize" => Route::Initialize,
            "ping" => Route::Ping,
            "server/discover" => Route::MethodNotFound,
            _ => Route::NotInitialized,
        },
        Session::Initialized { version } => match method {
            "initialize" => Route::AlreadyInitialized,
            "ping" => Route::Ping,
            "tools/list" => Route::ToolsList,
            "tools/call" => Route::ToolsCall { version },
            _ => Route::MethodNotFound,
        },
    }
}

/// 一条 JSON-RPC 消息（请求、通知或客户端发来的响应）。
#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    jsonrpc: Option<String>,
    #[serde(default, deserialize_with = "present")]
    id: Option<Box<RawValue>>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    params: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "present")]
    result: Option<IgnoredAny>,
    #[serde(default, deserialize_with = "present")]
    error: Option<IgnoredAny>,
}

/// 字段出现即为 Some（值为 null 也算）；配合 `#[serde(default)]`，缺省为 None。
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// JSON-RPC id 只接受字符串或整数（MCP 不允许 null）。
fn is_valid_id(id: &RawValue) -> bool {
    let text = id.get();
    text.starts_with('"')
        || serde_json::from_str::<i64>(text).is_ok()
        || serde_json::from_str::<u64>(text).is_ok()
}

struct Server<'h> {
    session: Session,
    handler: &'h dyn ToolHandler,
}

impl Server<'_> {
    /// 处理一行；需要回复时返回回复文本（不含换行符）。
    fn handle_line(&mut self, line: &[u8]) -> Option<String> {
        let line = line.strip_prefix(UTF8_BOM).unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.iter().all(u8::is_ascii_whitespace) {
            return None;
        }
        let Ok(text) = std::str::from_utf8(line) else {
            return Some(error_reply(
                None,
                PARSE_ERROR,
                "parse error: the message is not valid UTF-8",
            ));
        };
        let raw: &RawValue = match serde_json::from_str(text) {
            Ok(raw) => raw,
            Err(e) => return Some(error_reply(None, PARSE_ERROR, &format!("parse error: {e}"))),
        };
        if !raw.get().starts_with('{') {
            return Some(error_reply(
                None,
                INVALID_REQUEST,
                "invalid request: expected a JSON-RPC message object (batches are not supported)",
            ));
        }
        let message: Message = match serde_json::from_str(raw.get()) {
            Ok(message) => message,
            Err(e) => {
                return Some(error_reply(
                    None,
                    INVALID_REQUEST,
                    &format!("invalid request: {e}"),
                ))
            }
        };
        let id = match message.id {
            Some(id) if !is_valid_id(&id) => {
                return Some(error_reply(
                    None,
                    INVALID_REQUEST,
                    "invalid request: id must be a string or an integer",
                ))
            }
            id => id,
        };
        if message.jsonrpc.as_deref() != Some("2.0") {
            return Some(error_reply(
                id.as_deref(),
                INVALID_REQUEST,
                "invalid request: jsonrpc must be \"2.0\"",
            ));
        }
        let Some(method) = message.method else {
            // 客户端发来的响应（本服务从不发请求）不回复；其他缺 method 的消息无效
            let is_response = message.result.is_some() || message.error.is_some();
            return if id.is_some() && is_response {
                None
            } else {
                Some(error_reply(
                    id.as_deref(),
                    INVALID_REQUEST,
                    "invalid request: missing method",
                ))
            };
        };
        // 无 id 的通知不回复
        let id = id?;
        Some(self.handle_request(&id, &method, message.params.as_deref()))
    }

    fn handle_request(&mut self, id: &RawValue, method: &str, params: Option<&RawValue>) -> String {
        match route(self.session, method) {
            Route::Initialize => {
                let version = negotiate(params);
                self.session = Session::Initialized { version };
                reply(id, &InitializeResult::new(version))
            }
            Route::Ping => reply(id, &EmptyResult {}),
            Route::ToolsList => reply(id, &ToolsListResult { tools: mcp_tools() }),
            Route::ToolsCall { version } => self.call_tool(id, version, params),
            Route::NotInitialized => {
                error_reply(Some(id), INVALID_REQUEST, "server not initialized")
            }
            Route::AlreadyInitialized => error_reply(
                Some(id),
                INVALID_REQUEST,
                "invalid request: the server is already initialized",
            ),
            Route::MethodNotFound => error_reply(
                Some(id),
                METHOD_NOT_FOUND,
                &format!("method not found: {method}"),
            ),
        }
    }

    fn call_tool(&self, id: &RawValue, version: &'static str, params: Option<&RawValue>) -> String {
        let call: CallParams = match params.map(|p| serde_json::from_str(p.get())) {
            Some(Ok(call)) => call,
            Some(Err(e)) => {
                return error_reply(Some(id), INVALID_PARAMS, &format!("invalid params: {e}"))
            }
            None => {
                return error_reply(
                    Some(id),
                    INVALID_PARAMS,
                    "invalid params: tools/call needs params with a tool name",
                )
            }
        };
        let Some(spec) = find_tool(&call.name) else {
            return error_reply(
                Some(id),
                INVALID_PARAMS,
                &format!("invalid params: unknown tool '{}'", call.name),
            );
        };
        let args = call.arguments.unwrap_or_default();
        let handler = self.handler;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            handler
                .call(&call.name, &args)
                .and_then(|out| success_json(spec.name, out))
        }));
        let (text, is_error) = match outcome {
            Ok(Ok(text)) if text.len() > MAX_RESULT_BYTES => {
                let e = CommandError::new(
                    ErrorCode::ResourceLimit,
                    format!(
                        "the {} result is {} bytes, over the limit of {MAX_RESULT_BYTES} bytes for one MCP reply; narrow the request (layer, limit or bbox arguments) or run the CLI",
                        call.name,
                        text.len()
                    ),
                );
                (error_json(&e), true)
            }
            Ok(Ok(text)) => (text, false),
            Ok(Err(e)) => (error_json(&e), true),
            Err(payload) => {
                let e = CommandError::internal(format!(
                    "{} panicked: {}",
                    call.name,
                    panic_message(payload.as_ref())
                ));
                (error_json(&e), true)
            }
        };
        let structured_content = if version >= STRUCTURED_CONTENT_SINCE {
            match serde_json::from_str::<&RawValue>(&text) {
                Ok(raw) => Some(raw),
                Err(e) => {
                    return error_reply(
                        Some(id),
                        INTERNAL_ERROR,
                        &format!("internal error: the tool result is not valid JSON: {e}"),
                    )
                }
            }
        } else {
            None
        };
        reply(
            id,
            &CallToolResult {
                content: [TextContent {
                    kind: "text",
                    text: &text,
                }],
                structured_content,
                is_error,
            },
        )
    }
}

/// 客户端版本受支持则原样回显，否则回最新版本。
fn negotiate(params: Option<&RawValue>) -> &'static str {
    let requested = params
        .and_then(|p| serde_json::from_str::<InitializeParams>(p.get()).ok())
        .and_then(|p| p.protocol_version);
    SUPPORTED_PROTOCOL_VERSIONS
        .into_iter()
        .find(|version| requested.as_deref() == Some(*version))
        .unwrap_or(LATEST_PROTOCOL_VERSION)
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message
    } else {
        "non-string panic payload"
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeParams {
    #[serde(default)]
    protocol_version: Option<String>,
}

#[derive(Deserialize)]
struct CallParams {
    name: String,
    #[serde(default)]
    arguments: Option<Map<String, Value>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitializeResult {
    protocol_version: &'static str,
    capabilities: ServerCapabilities,
    server_info: ServerInfo,
}

impl InitializeResult {
    fn new(protocol_version: &'static str) -> Self {
        InitializeResult {
            protocol_version,
            capabilities: ServerCapabilities {
                tools: ToolsCapability {
                    list_changed: false,
                },
            },
            server_info: ServerInfo {
                name: "copperlens",
                version: env!("CARGO_PKG_VERSION"),
            },
        }
    }
}

#[derive(Serialize)]
struct ServerCapabilities {
    tools: ToolsCapability,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolsCapability {
    list_changed: bool,
}

#[derive(Serialize)]
struct ServerInfo {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct EmptyResult {}

#[derive(Serialize)]
struct ToolsListResult {
    tools: Vec<McpTool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CallToolResult<'a> {
    content: [TextContent<'a>; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    structured_content: Option<&'a RawValue>,
    is_error: bool,
}

#[derive(Serialize)]
struct TextContent<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct Success<'a, T> {
    jsonrpc: &'static str,
    id: &'a RawValue,
    result: &'a T,
}

#[derive(Serialize)]
struct Failure<'a> {
    jsonrpc: &'static str,
    id: &'a RawValue,
    error: ErrorObject<'a>,
}

#[derive(Serialize)]
struct ErrorObject<'a> {
    code: i32,
    message: &'a str,
}

/// 成功响应；结果无法序列化时改回 −32603。
fn reply<T: Serialize>(id: &RawValue, result: &T) -> String {
    let success = Success {
        jsonrpc: "2.0",
        id,
        result,
    };
    serde_json::to_string(&success).unwrap_or_else(|e| {
        error_reply(
            Some(id),
            INTERNAL_ERROR,
            &format!("internal error: cannot serialize the result: {e}"),
        )
    })
}

/// 错误响应；id 未知时为 null。
fn error_reply(id: Option<&RawValue>, code: i32, message: &str) -> String {
    let failure = Failure {
        jsonrpc: "2.0",
        id: id.unwrap_or(RawValue::NULL),
        error: ErrorObject { code, message },
    };
    serde_json::to_string(&failure)
        .expect("an error response holds only strings, an integer and an already validated id")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frames(input: &[u8]) -> Vec<(Frame, Vec<u8>)> {
        let mut reader = Cursor::new(input);
        let mut line = Vec::new();
        let mut out = Vec::new();
        loop {
            let frame = read_line(&mut reader, &mut line).unwrap();
            if frame == Frame::Eof {
                return out;
            }
            out.push((frame, line.clone()));
        }
    }

    #[test]
    fn read_line_splits_on_newline_only() {
        assert_eq!(
            frames(b"a\r\nb\n\nlast"),
            [
                (Frame::Line, b"a\r".to_vec()),
                (Frame::Line, b"b".to_vec()),
                (Frame::Line, Vec::new()),
                (Frame::Line, b"last".to_vec()),
            ]
        );
        assert!(frames(b"").is_empty());
    }

    #[test]
    fn read_line_limits_line_length() {
        let mut input = vec![b'x'; MAX_LINE_BYTES];
        input.push(b'\n');
        input.extend(vec![b'y'; MAX_LINE_BYTES + 1]);
        input.extend_from_slice(b"\nok\n");
        input.extend(vec![b'z'; MAX_LINE_BYTES + 1]);
        let got = frames(&input);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].0, Frame::Line);
        assert_eq!(got[0].1.len(), MAX_LINE_BYTES);
        assert_eq!(got[1], (Frame::TooLong, Vec::new()));
        assert_eq!(got[2], (Frame::Line, b"ok".to_vec()));
        assert_eq!(got[3], (Frame::TooLong, Vec::new()));
    }

    #[test]
    fn route_accepts_only_the_handshake_before_initialize() {
        let before = Session::Uninitialized;
        assert_eq!(route(before, "initialize"), Route::Initialize);
        assert_eq!(route(before, "ping"), Route::Ping);
        assert_eq!(route(before, "server/discover"), Route::MethodNotFound);
        for method in ["tools/list", "tools/call", "resources/list", "x"] {
            assert_eq!(route(before, method), Route::NotInitialized, "{method}");
        }
        let after = Session::Initialized {
            version: "2025-06-18",
        };
        assert_eq!(route(after, "initialize"), Route::AlreadyInitialized);
        assert_eq!(
            route(after, "tools/call"),
            Route::ToolsCall {
                version: "2025-06-18"
            }
        );
        assert_eq!(route(after, "server/discover"), Route::MethodNotFound);
    }

    #[test]
    fn negotiate_echoes_supported_versions() {
        let params =
            |v: &str| RawValue::from_string(format!(r#"{{"protocolVersion":{v}}}"#)).unwrap();
        for version in SUPPORTED_PROTOCOL_VERSIONS {
            assert_eq!(negotiate(Some(&params(&format!("\"{version}\"")))), version);
        }
        assert_eq!(
            negotiate(Some(&params("\"2099-01-01\""))),
            LATEST_PROTOCOL_VERSION
        );
        assert_eq!(negotiate(Some(&params("5"))), LATEST_PROTOCOL_VERSION);
        assert_eq!(negotiate(None), LATEST_PROTOCOL_VERSION);
        assert!(SUPPORTED_PROTOCOL_VERSIONS.windows(2).all(|w| w[0] < w[1]));
        assert!(SUPPORTED_PROTOCOL_VERSIONS.contains(&LATEST_PROTOCOL_VERSION));
        assert!(SUPPORTED_PROTOCOL_VERSIONS.contains(&STRUCTURED_CONTENT_SINCE));
    }

    #[test]
    fn ids_must_be_strings_or_integers() {
        for ok in ["1", "0", "-7", "\"a\"", "18446744073709551615"] {
            assert!(
                is_valid_id(&RawValue::from_string(ok.to_owned()).unwrap()),
                "{ok}"
            );
        }
        for bad in ["null", "1.5", "1e3", "true", "[1]", "{}"] {
            assert!(
                !is_valid_id(&RawValue::from_string(bad.to_owned()).unwrap()),
                "{bad}"
            );
        }
    }
}
