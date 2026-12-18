//! 输出信封 / CommandOutput / CommandError。所有者：TASK-006
//!
//! CLI `--json` 的 stdout（去掉末尾换行）与 MCP tools/call 的 TextContent 是同一段紧凑 JSON；
//! MCP structuredContent 以 RawValue 嵌入同一段文本（D9）。
//!
//! - 成功：`{"ok":true,"status":"ok"|"blocked","command":..,"version":..,
//!   "units":{"length":"nm","area":"mm2"},"area_quantum":0.000001,
//!   "flatten_tolerance_nm":<int|null>,"data":{..},"diagnostics":[..]}`
//! - 失败：`{"ok":false,"error_code":..,"message":..,"hint":..}`
//!
//! 全程用 typed 结构 + RawValue 序列化，不经 `serde_json::Value` / `json!`（G2：那会把 area_mm2
//! 之类的 RawValue 数字转成浮点文本）。

use copperlens_model::diag::{
    assign_ids, compact_outputs, sort_diagnostics, CommonCode, Diagnostic,
    DIAG_RESPONSE_NONBLOCKING_MAX,
};
use copperlens_model::error::ErrorCode;
use copperlens_model::json::AreaQuantum;
use serde::Serialize;
use serde_json::value::RawValue;

/// 信封的 version 字段。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 结果状态：有诊断阻断了某个输出字段（置为 null）时为 blocked。blocked 仍是成功结果：
/// CLI 退出码 0，MCP isError = false。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Blocked,
}

/// 命令 handler 的成功输出。
#[derive(Debug, Clone)]
pub struct CommandOutput {
    /// 命令数据（已序列化的 JSON object）。
    pub data: Box<RawValue>,
    /// 本命令产生的全部诊断；输出前统一 sort_diagnostics + assign_ids。
    pub diagnostics: Vec<Diagnostic>,
    /// 展平容差（nm），只由 measure / render 填写，其余命令为 null。
    pub flatten_tolerance_nm: Option<i64>,
}

impl CommandOutput {
    /// 序列化 data（`serde_json::value::to_raw_value`，不经 Value）；失败为 internal 错误。
    pub fn new<T: Serialize>(data: &T, diagnostics: Vec<Diagnostic>) -> Result<Self, CommandError> {
        let data = serde_json::value::to_raw_value(data).map_err(|e| {
            CommandError::internal(format!("failed to serialize the command data: {e}"))
        })?;
        Ok(CommandOutput {
            data,
            diagnostics,
            flatten_tolerance_nm: None,
        })
    }

    /// 回显本命令实际使用的展平容差：measure 传 `FLATTEN_TOLERANCE_NM`，render 传
    /// `25_400_000 / (4 · dpi)`。
    pub fn with_flatten_tolerance_nm(mut self, tol_nm: i64) -> Self {
        self.flatten_tolerance_nm = Some(tol_nm);
        self
    }
}

/// 命令失败：没有产生结果。退出码由 `code.exit_code()` 决定，MCP 中为 isError = true 的工具结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    pub code: ErrorCode,
    pub message: String,
}

impl CommandError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        CommandError {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_args(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgs, message)
    }

    /// 已登记、由后续任务接入的命令。
    pub fn not_implemented(command: &str) -> Self {
        Self::new(
            ErrorCode::NotImplemented,
            format!("{command} is registered but not implemented yet"),
        )
    }

    /// 已登记、本版本不支持的命令（audit / diff / annotate）。
    pub fn unsupported(command: &str) -> Self {
        Self::new(
            ErrorCode::UnsupportedCommand,
            format!("{command} is registered but not supported in this release (S1)"),
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }
}

/// 任一诊断的 affected_outputs 非空 → Blocked。
pub fn status_of(d: &[Diagnostic]) -> Status {
    if d.iter().any(|diag| !diag.affected_outputs.is_empty()) {
        Status::Blocked
    } else {
        Status::Ok
    }
}

#[derive(Serialize)]
struct Units {
    length: &'static str,
    area: &'static str,
}

/// 成功信封，字段顺序即输出键顺序。
#[derive(Serialize)]
struct Envelope<'a> {
    ok: bool,
    status: Status,
    command: &'a str,
    version: &'static str,
    units: Units,
    area_quantum: AreaQuantum,
    flatten_tolerance_nm: Option<i64>,
    data: &'a RawValue,
    diagnostics: &'a [Diagnostic],
}

/// 失败信封，字段顺序即输出键顺序。
#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    ok: bool,
    error_code: ErrorCode,
    message: &'a str,
    hint: &'static str,
}

/// 成功信封的紧凑 JSON：先 sort_diagnostics + assign_ids，再由 [`cap_response`] 限制不阻断诊断
/// 的条数，status 由 [`status_of`] 决定。
///
/// consequence 中越界的整数在序列化时被省略；其他整数由生产方保证在 JSON 安全范围内，
/// 序列化失败视为 internal。
pub fn success_json(command: &str, out: CommandOutput) -> Result<String, CommandError> {
    let CommandOutput {
        data,
        mut diagnostics,
        flatten_tolerance_nm,
    } = out;
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    cap_response(&mut diagnostics);
    let envelope = Envelope {
        ok: true,
        status: status_of(&diagnostics),
        command,
        version: VERSION,
        units: Units {
            length: "nm",
            area: "mm2",
        },
        area_quantum: AreaQuantum,
        flatten_tolerance_nm,
        data: &data,
        diagnostics: &diagnostics,
    };
    serde_json::to_string(&envelope).map_err(|e| {
        CommandError::internal(format!("failed to serialize the {command} result: {e}"))
    })
}

/// 信封兜底：按当前顺序保留全部阻断诊断与前 DIAG_RESPONSE_NONBLOCKING_MAX 条不阻断诊断，
/// 有丢弃时追加一条 diagnostics_truncated；保留诊断的 affected_outputs 经 [`compact_outputs`]
/// 压缩（超过 DIAG_OUTPUTS_LISTED_MAX 个时，同族超过该数的输出写成含 `*` 段的模式）。
///
/// 在 assign_ids 之后执行且只删除不阻断诊断、只改 affected_outputs：data 中 Blocked 引用的都是
/// 阻断诊断，必然保留，保留诊断的 id 不变（不重新分配）。
fn cap_response(diagnostics: &mut Vec<Diagnostic>) {
    let mut nonblocking = 0usize;
    diagnostics.retain(|d| {
        if !d.affected_outputs.is_empty() {
            return true;
        }
        nonblocking += 1;
        nonblocking <= DIAG_RESPONSE_NONBLOCKING_MAX
    });
    for d in diagnostics.iter_mut() {
        compact_outputs(&mut d.affected_outputs);
    }
    let dropped = nonblocking.saturating_sub(DIAG_RESPONSE_NONBLOCKING_MAX);
    if dropped == 0 {
        return;
    }
    let mut truncated = Diagnostic::new(
        CommonCode::DiagnosticsTruncated,
        format!(
            "{dropped} more non-blocking diagnostic(s) are not listed; the response keeps every blocking diagnostic and the first {DIAG_RESPONSE_NONBLOCKING_MAX} others"
        ),
    );
    // 无 span：assign_ids 给出 "diagnostics_truncated@-"（code 只有这一个生产者，不会重复）
    assign_ids(std::slice::from_mut(&mut truncated));
    diagnostics.push(truncated);
    sort_diagnostics(diagnostics);
}

/// 失败信封的紧凑 JSON；hint 取自 `ErrorCode::hint()`。
pub fn error_json(e: &CommandError) -> String {
    let envelope = ErrorEnvelope {
        ok: false,
        error_code: e.code,
        message: &e.message,
        hint: e.code.hint(),
    };
    serde_json::to_string(&envelope).expect(
        "an error envelope holds only a bool, a unit enum and strings, which always serialize",
    )
}

/// 把紧凑 JSON 按 token 重新缩进（2 空格，`": "` 分隔键值，空对象 / 空数组保持 `{}` / `[]`）。
///
/// 只移动空白，不解析数值：数字文本（如 RawValue 写出的 `1.500000`）原样保留；字符串内的
/// 字符（含 `{`、`,`、`[` 与转义）原样复制。
pub fn pretty(compact: &str) -> String {
    let mut out = String::with_capacity(compact.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = compact.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                let close = if c == '{' { '}' } else { ']' };
                if chars.peek() == Some(&close) {
                    out.push(close);
                    chars.next();
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_ascii_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

fn newline(out: &mut String, depth: usize) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use copperlens_model::diag::CommonCode;
    use copperlens_model::json::AreaMm2;
    use copperlens_model::nm::Nm;
    use copperlens_model::source::Span;

    #[test]
    fn pretty_keeps_number_text_and_string_punctuation() {
        let compact =
            r#"{"area_mm2":1.500000,"s":"a{b,c[d]:e\"}","n":[1,-2.50,3e7],"e":{},"l":[]}"#;
        assert_eq!(
            pretty(compact),
            "{\n  \"area_mm2\": 1.500000,\n  \"s\": \"a{b,c[d]:e\\\"}\",\n  \"n\": [\n    1,\n    \
             -2.50,\n    3e7\n  ],\n  \"e\": {},\n  \"l\": []\n}"
        );
    }

    #[test]
    fn pretty_matches_serde_pretty_printer() {
        let compact =
            r#"{"ok":true,"a":[{"x":1,"y":[true,null]},{}],"b":"\\","c":[[]],"d":{"e":{"f":"g"}}}"#;
        let value: serde_json::Value = serde_json::from_str(compact).unwrap();
        assert_eq!(
            pretty(compact),
            serde_json::to_string_pretty(&value).unwrap()
        );
    }

    fn blocking_diag(path: &str) -> Diagnostic {
        Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "bad number")
            .with_span(Span {
                path: path.to_owned(),
                byte_start: 7,
                byte_end: 9,
                line: 1,
                col: 8,
            })
            .blocking(["file:a.gbr/units"])
    }

    #[test]
    fn status_of_blocked_iff_any_affected_outputs() {
        assert_eq!(status_of(&[]), Status::Ok);
        let info = Diagnostic::new(CommonCode::DecimalOutOfRange, "x");
        assert_eq!(status_of(std::slice::from_ref(&info)), Status::Ok);
        assert_eq!(status_of(&[info, blocking_diag("a.gbr")]), Status::Blocked);
    }

    #[derive(Serialize)]
    struct Data {
        area_mm2: AreaMm2,
        width_nm: Nm,
    }

    #[test]
    fn success_json_key_order_units_and_raw_numbers() {
        let data = Data {
            area_mm2: AreaMm2::from_um2(1_500_000).unwrap(),
            width_nm: Nm(150_000),
        };
        let out = CommandOutput::new(&data, vec![]).unwrap();
        assert_eq!(
            success_json("measure", out.with_flatten_tolerance_nm(250)).unwrap(),
            format!(
                "{{\"ok\":true,\"status\":\"ok\",\"command\":\"measure\",\"version\":\"{VERSION}\",\
                 \"units\":{{\"length\":\"nm\",\"area\":\"mm2\"}},\"area_quantum\":0.000001,\
                 \"flatten_tolerance_nm\":250,\"data\":{{\"area_mm2\":1.500000,\"width_nm\":150000}},\
                 \"diagnostics\":[]}}"
            )
        );
    }

    #[test]
    fn success_json_sorts_assigns_ids_and_reports_blocked() {
        let later = blocking_diag("b.gbr");
        let earlier = Diagnostic::new(CommonCode::DecimalOutOfRange, "too big");
        let out = CommandOutput::new(&serde_json::Map::new(), vec![later, earlier]).unwrap();
        let text = success_json("inspect", out).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["status"], "blocked");
        assert_eq!(value["flatten_tolerance_nm"], serde_json::Value::Null);
        let ids: Vec<&str> = value["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            ["decimal_out_of_range@-", "decimal_syntax_invalid@b.gbr:7"]
        );
        assert_eq!(value["diagnostics"][1]["severity"], "error");
    }

    #[test]
    fn command_output_new_maps_serialization_failure_to_internal() {
        let err = CommandOutput::new(&Nm(9_007_199_254_740_992), vec![]).unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(
            err.message.contains("json_integer_out_of_range"),
            "{}",
            err.message
        );
    }

    #[test]
    fn error_json_shape_and_constructors() {
        assert_eq!(
            error_json(&CommandError::unsupported("audit")),
            format!(
                "{{\"ok\":false,\"error_code\":\"unsupported_command\",\"message\":\"audit is \
                 registered but not supported in this release (S1)\",\"hint\":{}}}",
                serde_json::to_string(ErrorCode::UnsupportedCommand.hint()).unwrap()
            )
        );
        let e = CommandError::not_implemented("render");
        assert_eq!(e.code, ErrorCode::NotImplemented);
        assert_eq!(e.message, "render is registered but not implemented yet");
        assert_eq!(CommandError::invalid_args("x").code.exit_code(), 2);
        assert_eq!(CommandError::internal("x").code.exit_code(), 1);
    }
}
