//! CLI 与 MCP 对拍。所有者：TASK-006
//!
//! 同一组用例分别经 `copperlens <verb> … --json` 与 `copperlens mcp` 的 tools/call 执行，全部子进程
//! 共用一个临时工作目录并清除 COPPERLENS_* 环境变量：
//!
//! - CLI stdout（去掉行尾换行）与 MCP TextContent 逐字节相同；协商 2025-06-18 时 structuredContent 是
//!   同一段文本，2024-11-05 时不附 structuredContent，两种版本的 TextContent 相同；
//! - CLI 退出码非 0 ⇔ isError，退出码 = 信封对应的退出码（ok → 0，invalid_args → 2，其余 → 1），
//!   失败时 stderr 首行为 `error [<error_code>]: <message>`；
//! - 同一 CLI 用例运行两次 stdout 逐字节相同。
//!
//! 只有永久语义（共享 Request 层的 invalid_args）才断言具体错误码；
//! inspect / query / measure / render / diff 只断言对拍性质，TASK-014 / 015 / 016 接入 handler 后仍成立。

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;

use copperlens_spec::command_spec::find_tool;
use copperlens_spec::schema::mcp_tools;
use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");

struct Case {
    cli: &'static [&'static str],
    tool: &'static str,
    args: Value,
    /// 永久语义下的 error_code；None 表示只断言对拍性质。
    expect: Option<&'static str>,
}

fn case(
    cli: &'static [&'static str],
    tool: &'static str,
    args: Value,
    expect: Option<&'static str>,
) -> Case {
    Case {
        cli,
        tool,
        args,
        expect,
    }
}

fn cases() -> Vec<Case> {
    const INVALID: Option<&str> = Some("invalid_args");
    vec![
        case(
            &[
                "inspect",
                "a.gbr",
                "b.drl",
                "--excellon-format",
                "b.drl=inch,tz,2:4",
                "--layer-role",
                "a.gbr=Copper:L1:Top",
                "--region-fill",
                "a.gbr=evenodd",
            ],
            "pcb_inspect",
            json!({
                "inputs": ["a.gbr", "b.drl"],
                "excellon_format": ["b.drl=inch,tz,2:4"],
                "layer_role": ["a.gbr=Copper:L1:Top"],
                "region_fill": ["a.gbr=evenodd"]
            }),
            None,
        ),
        case(
            &[
                "query",
                "a.gbr",
                "--layer",
                "F.Cu",
                "--role",
                "copper_top",
                "--bbox",
                "0,0,10,10",
                "--aperture",
                "D10",
                "--tool",
                "T01",
                "--limit",
                "5",
            ],
            "pcb_query",
            json!({
                "inputs": ["a.gbr"],
                "layer": ["F.Cu"],
                "role": ["copper_top"],
                "bbox": "0,0,10,10",
                "aperture": ["D10"],
                "tool": ["T01"],
                "limit": 5
            }),
            None,
        ),
        case(
            &[
                "measure",
                "a.gbr",
                "--only",
                "min_width",
                "--only",
                "copper_area",
                "--layer",
                "F.Cu",
            ],
            "pcb_measure",
            json!({"inputs": ["a.gbr"], "only": ["min_width", "copper_area"], "layer": ["F.Cu"]}),
            None,
        ),
        case(
            &["measure", "a.gbr"],
            "pcb_measure",
            json!({"inputs": ["a.gbr"]}),
            None,
        ),
        case(
            &[
                "render",
                "a.gbr",
                "--out",
                "board.png",
                "--side",
                "bottom",
                "--dpi",
                "300",
            ],
            "pcb_render",
            json!({"inputs": ["a.gbr"], "out": "board.png", "side": "bottom", "dpi": 300}),
            None,
        ),
        case(
            &["render", "a.gbr", "--out", "board.pdf"],
            "pcb_render",
            json!({"inputs": ["a.gbr"], "out": "board.pdf"}),
            None,
        ),
        case(
            &["audit", "x.gbr"],
            "pcb_audit",
            json!({"inputs": ["x.gbr"]}),
            INVALID,
        ),
        case(
            &["diff", "--old", "a.gbr", "--new", "b.gbr"],
            "pcb_diff",
            json!({"old": ["a.gbr"], "new": ["b.gbr"]}),
            None,
        ),
        case(
            &[
                "diff",
                "--old",
                "a.gbr",
                "--old",
                "b.drl",
                "--new",
                "c.gbr",
                "--pair",
                "old:a.gbr=new:c.gbr",
                "--align",
                "-5,3",
                "--limit",
                "7",
                "--cursor",
                "c1.x",
                "--excellon-format",
                "old:b.drl=inch,tz,2:4",
                "--layer-role",
                "new:c.gbr=Copper:L1:Top",
            ],
            "pcb_diff",
            json!({"old": ["a.gbr", "b.drl"], "new": ["c.gbr"],
                "pair": ["old:a.gbr=new:c.gbr"], "align": "-5,3", "limit": 7,
                "cursor": "c1.x", "excellon_format": ["old:b.drl=inch,tz,2:4"],
                "layer_role": ["new:c.gbr=Copper:L1:Top"]}),
            None,
        ),
        case(
            &[
                "diff",
                "--old",
                "a.gbr",
                "--new",
                "b.gbr",
                "--excellon-format",
                "b.drl=metric",
            ],
            "pcb_diff",
            json!({"old": ["a.gbr"], "new": ["b.gbr"], "excellon_format": ["b.drl=metric"]}),
            INVALID,
        ),
        case(
            &[
                "diff", "--old", "a.gbr", "--new", "b.gbr", "--align", "1,2,3",
            ],
            "pcb_diff",
            json!({"old": ["a.gbr"], "new": ["b.gbr"], "align": "1,2,3"}),
            INVALID,
        ),
        case(
            &["diff", "--old", "a.gbr", "--new", "b.gbr", "--pair", "a=b"],
            "pcb_diff",
            json!({"old": ["a.gbr"], "new": ["b.gbr"], "pair": ["a=b"]}),
            INVALID,
        ),
        case(
            &["annotate", "a.gbr", "--out", "a.png", "--profile", "jlcpcb"],
            "pcb_annotate",
            json!({"inputs": ["a.gbr"], "out": "a.png", "profile": "jlcpcb"}),
            None,
        ),
        case(
            &["annotate", "a.gbr", "--out", "a.png"],
            "pcb_annotate",
            json!({"inputs": ["a.gbr"], "out": "a.png"}),
            INVALID,
        ),
        case(
            &["query", "a.gbr", "--bbox", "10,0,0,10"],
            "pcb_query",
            json!({"inputs": ["a.gbr"], "bbox": "10,0,0,10"}),
            INVALID,
        ),
        case(
            &["query", "a.gbr", "--bbox", "0,0,10"],
            "pcb_query",
            json!({"inputs": ["a.gbr"], "bbox": "0,0,10"}),
            INVALID,
        ),
        case(
            &["query", "a.gbr", "--limit", "0"],
            "pcb_query",
            json!({"inputs": ["a.gbr"], "limit": 0}),
            INVALID,
        ),
        case(
            &["query", "a.gbr", "--limit", "1001"],
            "pcb_query",
            json!({"inputs": ["a.gbr"], "limit": 1001}),
            INVALID,
        ),
        case(
            &["render", "a.gbr", "--out", "o.svg"],
            "pcb_render",
            json!({"inputs": ["a.gbr"], "out": "o.svg"}),
            INVALID,
        ),
        case(
            &["render", "a.gbr", "--out", "o.png", "--dpi", "71"],
            "pcb_render",
            json!({"inputs": ["a.gbr"], "out": "o.png", "dpi": 71}),
            INVALID,
        ),
        case(
            &["inspect", "a.gbr", "--gerber-units", "inch"],
            "pcb_inspect",
            json!({"inputs": ["a.gbr"], "gerber_units": ["inch"]}),
            INVALID,
        ),
        case(
            &["measure", "a.gbr", "--drill-plating", "=plated"],
            "pcb_measure",
            json!({"inputs": ["a.gbr"], "drill_plating": ["=plated"]}),
            INVALID,
        ),
    ]
}

fn hermetic(cmd: &mut Command, cwd: &Path) {
    cmd.current_dir(cwd);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(key);
        }
    }
}

fn run_cli(cli: &[&str], cwd: &Path) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.args(cli).arg("--json").stdin(Stdio::null());
    hermetic(&mut cmd, cwd);
    cmd.output().expect("spawn copperlens")
}

/// 一个 MCP 会话：initialize（version）→ notifications/initialized → 依次 tools/call；
/// 返回按用例顺序排列的 tools/call 响应行。
fn run_mcp(version: &str, cases: &[Case], cwd: &Path) -> Vec<String> {
    let mut lines = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": {"name": "cli-mcp-parity", "version": "0"}
            }
        })
        .to_string(),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned(),
    ];
    lines.extend(cases.iter().zip(1..).map(|(case, id)| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": case.tool, "arguments": case.args}
        })
        .to_string()
    }));
    let input = lines.join("\n") + "\n";

    let mut cmd = Command::new(BIN);
    cmd.arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hermetic(&mut cmd, cwd);
    let mut child = cmd.spawn().expect("spawn copperlens mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    let writer = thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().expect("wait for copperlens mcp");
    writer.join().expect("stdin writer").expect("write stdin");
    assert_eq!(output.status.code(), Some(0));
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = String::from_utf8(output.stdout).expect("responses are UTF-8");
    let mut responses: Vec<&str> = text.lines().collect();
    assert_eq!(responses.len(), cases.len() + 1, "{text}");
    let init: Value = serde_json::from_str(responses.remove(0)).unwrap();
    assert_eq!(init["result"]["protocolVersion"], version);
    for (line, id) in responses.iter().zip(1..) {
        let response: Value = serde_json::from_str(line).unwrap();
        assert_eq!(response["id"], id, "{line}");
    }
    responses.into_iter().map(str::to_owned).collect()
}

/// tools/call 结果：(TextContent, structuredContent 是否存在, isError)。
fn tool_result(line: &str) -> (String, bool, bool) {
    let response: Value = serde_json::from_str(line).unwrap();
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("tools/call answers with a result: {line}"));
    let content = result["content"].as_array().expect("content");
    assert_eq!(content.len(), 1, "{line}");
    assert_eq!(content[0]["type"], "text", "{line}");
    let text = content[0]["text"].as_str().expect("text").to_owned();
    let structured = result.get("structuredContent");
    if let Some(structured) = structured {
        assert!(
            line.contains(&format!(r#""structuredContent":{text}"#)),
            "{line}"
        );
        assert_eq!(*structured, serde_json::from_str::<Value>(&text).unwrap());
    }
    let is_error = result["isError"].as_bool().expect("isError");
    (text, structured.is_some(), is_error)
}

/// 信封对应的 CLI 退出码与 error_code。
fn expected_exit(envelope: &Value) -> (i32, Option<String>) {
    if envelope["ok"] == true {
        return (0, None);
    }
    let code = envelope["error_code"]
        .as_str()
        .expect("error_code")
        .to_owned();
    let exit = if code == "invalid_args" { 2 } else { 1 };
    (exit, Some(code))
}

#[test]
fn cases_cover_every_mcp_tool() {
    let cases = cases();
    let covered: BTreeSet<&str> = cases.iter().map(|case| case.tool).collect();
    let tools: BTreeSet<&str> = mcp_tools().iter().map(|tool| tool.name).collect();
    assert_eq!(covered, tools);
    for case in &cases {
        let spec = find_tool(case.tool).expect("tool is in COMMAND_SPECS");
        assert_eq!(case.cli[0], spec.name, "{}", case.tool);
    }
}

#[test]
fn cli_json_and_mcp_tool_results_are_byte_identical() {
    let cases = cases();
    let tmp = tempfile::tempdir().expect("create temp dir");
    let modern = run_mcp("2025-06-18", &cases, tmp.path());
    let legacy = run_mcp("2024-11-05", &cases, tmp.path());

    for ((case, modern), legacy) in cases.iter().zip(&modern).zip(&legacy) {
        let label = case.cli.join(" ");
        let first = run_cli(case.cli, tmp.path());
        let second = run_cli(case.cli, tmp.path());
        assert_eq!(
            first.stdout, second.stdout,
            "{label}: CLI output is not reproducible"
        );
        assert_eq!(first.status.code(), second.status.code(), "{label}");

        let stdout = String::from_utf8(first.stdout).expect("stdout is UTF-8");
        let cli_text = stdout
            .strip_suffix('\n')
            .unwrap_or_else(|| panic!("{label}: stdout ends with a newline: {stdout:?}"));
        assert!(!cli_text.contains('\n'), "{label}: one line of JSON");

        let (text, structured, is_error) = tool_result(modern);
        assert!(structured, "{label}: 2025-06-18 carries structuredContent");
        assert_eq!(cli_text, text, "{label}: CLI --json != MCP TextContent");
        let (legacy_text, legacy_structured, legacy_is_error) = tool_result(legacy);
        assert!(
            !legacy_structured,
            "{label}: 2024-11-05 has no structuredContent"
        );
        assert_eq!(legacy_text, text, "{label}");
        assert_eq!(legacy_is_error, is_error, "{label}");

        let envelope: Value = serde_json::from_str(cli_text).unwrap();
        let (exit, error_code) = expected_exit(&envelope);
        let actual_exit = first.status.code().expect("exit code");
        assert_eq!(actual_exit, exit, "{label}: {cli_text}");
        assert_eq!(actual_exit != 0, is_error, "{label}: exit code vs isError");
        if let Some(expect) = case.expect {
            assert_eq!(error_code.as_deref(), Some(expect), "{label}: {cli_text}");
        }
        if let Some(code) = error_code {
            let stderr = String::from_utf8(first.stderr).expect("stderr is UTF-8");
            let message = envelope["message"].as_str().expect("message");
            assert_eq!(
                stderr.lines().next(),
                Some(format!("error [{code}]: {message}").as_str()),
                "{label}"
            );
        }
    }
}
