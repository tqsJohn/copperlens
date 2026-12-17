//! 规格不变式：CommandSpec 自洽，CLI schema 与 MCP tools/list 是它的投影。

use copperlens_spec::command_spec::{find_command, CliForm, COMMAND_SPECS, META_SPECS};
use copperlens_spec::parity::check_spec;
use copperlens_spec::schema::{cli_schema, mcp_tools};
use serde_json::Value;

const MCP_TOOL_NAMES: [&str; 7] = [
    "pcb_inspect",
    "pcb_query",
    "pcb_measure",
    "pcb_render",
    "pcb_audit",
    "pcb_diff",
    "pcb_annotate",
];

fn tools_json() -> Value {
    serde_json::from_str(&serde_json::to_string(&mcp_tools()).unwrap()).unwrap()
}

fn cli_schema_json() -> Value {
    serde_json::from_str(&serde_json::to_string(&cli_schema()).unwrap()).unwrap()
}

#[test]
fn check_spec_reports_nothing() {
    let problems = check_spec();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn mcp_tool_names_follow_command_spec_order() {
    let names: Vec<&str> = mcp_tools().iter().map(|tool| tool.name).collect();
    assert_eq!(names, MCP_TOOL_NAMES);
    let spec_names: Vec<&str> = COMMAND_SPECS
        .iter()
        .filter_map(|spec| spec.mcp_tool_name)
        .collect();
    assert_eq!(spec_names, MCP_TOOL_NAMES);
}

#[test]
fn mcp_tools_declare_no_output_schema() {
    let text = serde_json::to_string(&mcp_tools()).unwrap();
    assert!(!text.contains("outputSchema"), "{text}");
}

#[test]
fn cli_schema_serializes_identically_twice() {
    let first = serde_json::to_string(&cli_schema()).unwrap();
    let second = serde_json::to_string(&cli_schema()).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        serde_json::to_string(&mcp_tools()).unwrap(),
        serde_json::to_string(&mcp_tools()).unwrap()
    );
}

/// PC-023：render 的 force 只在 CLI 中出现，pcb_render 不暴露它。
#[test]
fn render_force_cli_only() {
    let render = find_command("render").unwrap();
    let force = render.arg("force").unwrap();
    assert!(force.cli_only);
    assert_eq!(force.default_json, Some("false"));

    let tools = tools_json();
    let pcb_render = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "pcb_render")
        .unwrap();
    let properties = pcb_render["inputSchema"]["properties"].as_object().unwrap();
    assert!(!properties.contains_key("force"), "{properties:?}");
    assert!(properties.contains_key("out"));

    let schema = cli_schema_json();
    let cli_render = schema["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "render")
        .unwrap();
    let cli_force = cli_render["args"]
        .as_array()
        .unwrap()
        .iter()
        .find(|arg| arg["name"] == "force")
        .unwrap();
    assert_eq!(cli_force["cli"], "--force");
    assert_eq!(cli_force["cli_only"], true);
    assert_eq!(cli_force["type"], "boolean");
}

/// inputSchema：closed object，属性顺序 = 非 cli_only 的 ArgSpec 顺序，required = 必填参数。
#[test]
fn input_schemas_are_closed_objects_in_arg_order() {
    let tools = tools_json();
    for (spec, tool) in COMMAND_SPECS.iter().zip(tools.as_array().unwrap()) {
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "{}", spec.name);
        assert_eq!(schema["additionalProperties"], false, "{}", spec.name);
        let properties: Vec<&str> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let expected: Vec<&str> = spec
            .args
            .iter()
            .filter(|arg| !arg.cli_only)
            .map(|arg| arg.name)
            .collect();
        assert_eq!(properties, expected, "{}", spec.name);
        let required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let expected_required: Vec<&str> = spec
            .args
            .iter()
            .filter(|arg| arg.required)
            .map(|arg| arg.name)
            .collect();
        assert_eq!(required, expected_required, "{}", spec.name);
        assert_eq!(tool["description"], spec.summary);
        assert!(
            properties.iter().all(|name| *name != "json"),
            "{}",
            spec.name
        );
    }
}

/// CLI schema 含全部 10 个命令与它们的全部参数（含 cli_only），flag 恒为 "--" + kebab(name)。
#[test]
fn cli_schema_lists_every_command_and_flag() {
    let schema = cli_schema_json();
    let commands = schema["commands"].as_array().unwrap();
    let names: Vec<&str> = commands
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "inspect", "query", "measure", "render", "audit", "diff", "annotate", "doctor",
            "schema", "mcp"
        ]
    );
    for (spec, command) in COMMAND_SPECS.iter().chain(META_SPECS).zip(commands) {
        let args = command["args"].as_array().unwrap();
        assert_eq!(args.len(), spec.args.len(), "{}", spec.name);
        for (arg, cli_arg) in spec.args.iter().zip(args) {
            assert_eq!(cli_arg["name"], arg.name);
            let cli = cli_arg["cli"].as_str().unwrap();
            match arg.cli {
                CliForm::Flag => assert_eq!(cli, format!("--{}", arg.name.replace('_', "-"))),
                CliForm::Positional => assert_eq!(cli, format!("<{}>...", arg.name)),
            }
            assert_eq!(cli_arg["cli_only"], arg.cli_only);
            assert_eq!(cli_arg["required"], arg.required);
        }
        assert_eq!(
            command["mcp_tool_name"],
            serde_json::json!(spec.mcp_tool_name)
        );
    }
    assert_eq!(schema["exit_codes"].as_object().unwrap().len(), 3);
    let codes: Vec<&str> = schema["error_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        [
            "invalid_args",
            "input_not_found",
            "input_unreadable",
            "resource_limit",
            "unsupported_command",
            "not_implemented",
            "internal"
        ]
    );
}
