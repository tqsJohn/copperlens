//! SEC2-006 / SEC2-008 端到端回归（CLI / MCP 子进程）：同一 (文件, code) 输出各不相同的阻断诊断，
//! 前 DIAG_PER_CODE_MAX 条逐条列出，其余折叠为一条汇总阻断诊断，信封把汇总诊断超长的
//! affected_outputs 压缩为含 `*` 段的模式；每个为 null 的字段仍有诊断登记其路径。所有者：TASK-001

mod support;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use copperlens_model::diag::{output_matches, DIAG_PER_CODE_MAX};
use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

/// T1 有定义，T2..=T20001 未定义、各打一个孔。
const UNDEFINED_TOOLS: u32 = 20_000;
/// D10..=D5009 的直径都超出 JSON 安全整数。
const FAR_APERTURES: u32 = 5_000;

fn undefined_tools_drill() -> String {
    let mut text = "M48\nMETRIC\nT1C0.5\n%\n".to_owned();
    for n in 2..=UNDEFINED_TOOLS + 1 {
        writeln!(text, "T{n}\nX1.0Y1.0").expect("write to String");
    }
    text.push_str("M30\n");
    text
}

fn far_apertures_gerber() -> String {
    let mut text = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%%MOMM*%\n".to_owned();
    for n in 10..10 + FAR_APERTURES {
        writeln!(text, "%ADD{n}C,99999999999*%").expect("write to String");
    }
    text.push_str("M02*\n");
    text
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path.to_str().expect("path is UTF-8").to_owned()
}

/// 运行 CLI inspect --json，断言退出码 0 与 ok:true，返回 envelope。
fn inspect_ok(input: &str) -> Value {
    let (stdout, code) = run_cli(&["inspect", input, "--json"]);
    let envelope: Value = serde_json::from_str(&stdout).expect("envelope is JSON");
    assert_eq!(code, 0, "{}", &stdout[..stdout.len().min(4000)]);
    assert_eq!(envelope["ok"], true);
    envelope
}

fn with_code<'a>(envelope: &'a Value, code: &str) -> Vec<&'a Value> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

fn outputs(d: &Value) -> Vec<&str> {
    d["affected_outputs"]
        .as_array()
        .expect("affected_outputs")
        .iter()
        .map(|o| o.as_str().expect("output is a string"))
        .collect()
}

/// 每个 diameter_nm 为 null 的 tool，都有某条诊断的 affected_outputs 中某项匹配
/// `file:<path>/tools/T<n>/diameter`（含通配段）或等于 `file:<path>/tools`。
fn assert_blocked_fields_covered(envelope: &Value, path: &str, tools: &[Value]) {
    let listed: Vec<&str> = envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .flat_map(outputs)
        .collect();
    let whole = format!("file:{path}/tools");
    for tool in tools.iter().filter(|t| t["diameter_nm"].is_null()) {
        let label = tool["tool"].as_str().expect("tool label");
        let n: u32 = label[1..].parse().expect("tool number");
        let field = format!("file:{path}/tools/T{n}/diameter");
        assert!(
            listed
                .iter()
                .any(|item| output_matches(item, &field) || *item == whole),
            "{field} is null but no diagnostic covers it"
        );
    }
}

#[test]
fn inspect_many_undefined_tools_folds_blocking() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drill = write(dir.path(), "many.drl", &undefined_tools_drill());
    let out = inspect_ok(&drill);

    let path = out["data"]["files"][0]["path"].as_str().expect("file path");
    let undefined = with_code(&out, "excellon_tool_undefined");
    assert_eq!(undefined.len(), DIAG_PER_CODE_MAX + 1);
    let pattern = format!("file:{path}/tools/*/diameter");
    let folded: Vec<&&Value> = undefined
        .iter()
        .filter(|d| outputs(d) == [pattern.as_str()])
        .collect();
    assert_eq!(folded.len(), 1, "{undefined:#?}");

    let layer = &out["data"]["layers"][0];
    let tools = layer["drill"]["tools"].as_array().expect("drill tools");
    assert_eq!(
        tools.len(),
        usize::try_from(UNDEFINED_TOOLS + 1).expect("count")
    );
    assert!(!tools[0]["diameter_nm"].is_null());
    assert!(tools[1..].iter().all(|t| t["diameter_nm"].is_null()));
    assert_blocked_fields_covered(&out, path, tools);

    let diagnostics = serde_json::to_string(&out["diagnostics"]).expect("serialize");
    assert!(diagnostics.len() < 300_000, "{} bytes", diagnostics.len());
}

#[test]
fn inspect_many_far_apertures_folds_blocking() {
    let dir = tempfile::tempdir().expect("temp dir");
    let gerber = write(dir.path(), "far.gbr", &far_apertures_gerber());
    let out = inspect_ok(&gerber);

    let layer = &out["data"]["layers"][0];
    let path = layer["path"].as_str().expect("layer path");
    let far = with_code(&out, "json_integer_out_of_range");
    assert_eq!(far.len(), DIAG_PER_CODE_MAX + 1);
    let pattern = format!("layer:{path}/apertures/*");
    assert_eq!(
        far.iter()
            .filter(|d| outputs(d) == [pattern.as_str()])
            .count(),
        1,
        "{far:#?}"
    );
    let apertures = layer["apertures"].as_array().expect("apertures");
    assert_eq!(
        apertures.len(),
        usize::try_from(FAR_APERTURES).expect("count")
    );
    assert!(apertures.iter().all(|a| a["size_nm"].is_null()));
    for aperture in apertures {
        let field = format!(
            "layer:{path}/apertures/{}",
            aperture["dcode"].as_str().expect("dcode")
        );
        assert!(
            far.iter()
                .flat_map(|d| outputs(d))
                .any(|item| output_matches(item, &field)),
            "{field} is null but no diagnostic covers it"
        );
    }
}

#[test]
fn mcp_inspect_many_undefined_tools_is_bounded() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drill = write(dir.path(), "many.drl", &undefined_tools_drill());
    let (text, is_error) = run_mcp_tool("pcb_inspect", json!({ "inputs": [drill] }));

    assert!(!is_error, "{}", &text[..text.len().min(4000)]);
    // structuredContent 与 TextContent 是同一段 JSON（D9），这里校验其文本
    let envelope: Value = serde_json::from_str(&text).expect("text is the JSON envelope");
    assert_eq!(envelope["ok"], true);
    assert_eq!(
        with_code(&envelope, "excellon_tool_undefined").len(),
        DIAG_PER_CODE_MAX + 1
    );
}
