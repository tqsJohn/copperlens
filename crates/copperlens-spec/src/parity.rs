//! 规格不变式校验。所有者：TASK-006
//!
//! [`check_spec`] 返回 CommandSpec 表中违反不变式的条目（空表示通过）。clap 与 CommandSpec 的
//! 一一对应由 bin crate 的 `cli::tests::clap_matches_command_spec_1_to_1` 反射检查。

use std::collections::BTreeSet;

use copperlens_model::diag::DiagCode;

use crate::command_spec::{
    all_commands, find_command, ArgSpec, ArgType, CliForm, CommandSpec, COMMAND_SPECS,
    FILE_OVERRIDE_ARGS, META_SPECS,
};
use crate::request::json_value;

/// 必须接受 8 个按文件覆盖参数的命令。
#[rustfmt::skip]
const OVERRIDE_COMMANDS: [&str; 7] = ["inspect", "query", "measure", "render", "audit", "diff", "annotate"];

/// clap 自动生成的参数 id，CommandSpec 不能使用。
const RESERVED_ARG_NAMES: [&str; 2] = ["help", "version"];

/// 检查：命令名唯一；原语的 MCP 名为 `"pcb_" + name`，元命令没有 MCP 名；同一命令内参数名唯一且为
/// snake_case；inspect / query / measure / render / audit / diff / annotate 都含 8 个消歧参数；`DiagCode::all()` 的每个
/// resolve 参数都是某个命令的参数；以及每个参数声明自洽（enum / range / default / 位置参数）。
pub fn check_spec() -> Vec<String> {
    let mut problems = Vec::new();

    let mut names = BTreeSet::new();
    for spec in all_commands() {
        if !names.insert(spec.name) {
            problems.push(format!("command '{}' is declared twice", spec.name));
        }
        if spec.summary.is_empty() {
            problems.push(format!("command '{}' has no summary", spec.name));
        }
        check_args(spec, &mut problems);
    }

    for spec in COMMAND_SPECS {
        let expected = format!("pcb_{}", spec.name);
        if spec.mcp_tool_name != Some(expected.as_str()) {
            problems.push(format!(
                "command '{}' has MCP tool name {:?}, expected {expected:?}",
                spec.name, spec.mcp_tool_name
            ));
        }
    }
    for spec in META_SPECS {
        if let Some(tool) = spec.mcp_tool_name {
            problems.push(format!(
                "meta command '{}' must not have an MCP tool name, has {tool:?}",
                spec.name
            ));
        }
    }

    for name in OVERRIDE_COMMANDS {
        let Some(spec) = find_command(name) else {
            problems.push(format!("command '{name}' is missing"));
            continue;
        };
        for arg in FILE_OVERRIDE_ARGS {
            if spec.arg(arg.name) != Some(arg) {
                problems.push(format!(
                    "command '{name}' must declare the file override argument '{}'",
                    arg.name
                ));
            }
        }
    }

    for code in DiagCode::all() {
        for arg in code.resolve_args() {
            if !all_commands().any(|spec| spec.arg(arg).is_some()) {
                problems.push(format!(
                    "diagnostic '{}' resolves with '{arg}', which no command declares",
                    code.as_str()
                ));
            }
        }
    }

    problems
}

fn check_args(spec: &CommandSpec, problems: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    let mut positionals = 0;
    for arg in spec.args {
        let at = format!("{}.{}", spec.name, arg.name);
        if !seen.insert(arg.name) {
            problems.push(format!("argument '{at}' is declared twice"));
        }
        if !is_snake_case(arg.name) {
            problems.push(format!("argument '{at}' is not snake_case"));
        }
        if RESERVED_ARG_NAMES.contains(&arg.name) {
            problems.push(format!("argument '{at}' uses a name reserved by clap"));
        }
        if arg.description.is_empty() {
            problems.push(format!("argument '{at}' has no description"));
        }
        if arg.arg_type.is_enum() == arg.enum_values.is_empty() {
            problems.push(format!(
                "argument '{at}': enum_values must be set exactly for enum types"
            ));
        }
        match arg.range {
            Some((min, max)) if arg.arg_type != ArgType::Integer || min > max => {
                problems.push(format!(
                    "argument '{at}' has an invalid range ({min}, {max})"
                ));
            }
            _ => {}
        }
        if arg.required && arg.default_json.is_some() {
            problems.push(format!("required argument '{at}' must not have a default"));
        }
        if arg.required && arg.cli_only {
            problems.push(format!(
                "argument '{at}' is required but CLI only, so MCP could never provide it"
            ));
        }
        if let Some(json) = arg.default_json {
            check_default(&at, arg, json, problems);
        }
        if arg.cli == CliForm::Positional {
            positionals += 1;
            if !matches!(arg.arg_type, ArgType::Path | ArgType::PathList) || arg.cli_only {
                problems.push(format!(
                    "positional argument '{at}' must be a path or a path list available to MCP"
                ));
            }
        }
    }
    if positionals > 1 {
        problems.push(format!(
            "command '{}' declares {positionals} positional arguments; at most one is allowed",
            spec.name
        ));
    }
}

/// 默认值必须是该类型的合法取值，Integer 还要落在 range 内。
fn check_default(at: &str, arg: &ArgSpec, json: &str, problems: &mut Vec<String>) {
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(e) => {
            problems.push(format!("default of '{at}' is not valid JSON: {e}"));
            return;
        }
    };
    if let Err(e) = json_value(arg, &value) {
        problems.push(format!("default of '{at}' is invalid: {}", e.message));
    }
    if let (Some((min, max)), Some(v)) = (arg.range, value.as_i64()) {
        if !(min..=max).contains(&v) {
            problems.push(format!("default of '{at}' is outside [{min}, {max}]"));
        }
    }
}

/// 小写 ASCII 字母开头，只含 `[a-z0-9_]`，没有连续或末尾的 `_`。
fn is_snake_case(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !name.contains("__")
        && !name.ends_with('_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_case_rule() {
        for ok in ["inputs", "excellon_format", "x2"] {
            assert!(is_snake_case(ok), "{ok}");
        }
        for bad in ["", "Inputs", "excellon-format", "_x", "x_", "a__b", "2x"] {
            assert!(!is_snake_case(bad), "{bad}");
        }
    }

    #[test]
    fn check_args_reports_inconsistent_declarations() {
        const BAD: CommandSpec = CommandSpec {
            name: "bad",
            mcp_tool_name: None,
            summary: "s",
            args: &[
                ArgSpec {
                    name: "Limit",
                    cli: CliForm::Positional,
                    arg_type: ArgType::Integer,
                    required: true,
                    default_json: Some("0"),
                    enum_values: &["a"],
                    range: Some((1, 10)),
                    description: "",
                    cli_only: true,
                },
                ArgSpec {
                    name: "help",
                    cli: CliForm::Flag,
                    arg_type: ArgType::String,
                    required: false,
                    default_json: Some("{"),
                    enum_values: &[],
                    range: Some((1, 2)),
                    description: "d",
                    cli_only: false,
                },
            ],
            examples: &[],
        };
        let mut problems = Vec::new();
        check_args(&BAD, &mut problems);
        let expected = [
            "argument 'bad.Limit' is not snake_case",
            "argument 'bad.Limit' has no description",
            "argument 'bad.Limit': enum_values must be set exactly for enum types",
            "required argument 'bad.Limit' must not have a default",
            "argument 'bad.Limit' is required but CLI only, so MCP could never provide it",
            "default of 'bad.Limit' is outside [1, 10]",
            "positional argument 'bad.Limit' must be a path or a path list available to MCP",
            "argument 'bad.help' uses a name reserved by clap",
            "argument 'bad.help' has an invalid range (1, 2)",
        ];
        for message in expected {
            assert!(
                problems.iter().any(|p| p == message),
                "missing {message:?} in {problems:#?}"
            );
        }
        assert!(problems
            .iter()
            .any(|p| p.starts_with("default of 'bad.help' is not valid JSON")));
    }
}
