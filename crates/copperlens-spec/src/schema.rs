//! CLI schema 与 MCP tools/list 生成。所有者：TASK-006
//!
//! 两者都是 CommandSpec 的投影，用 typed 结构直接序列化（不经 serde_json::Value）：
//!
//! - [`cli_schema`]：`copperlens schema` 的 data，含全部 10 个命令；
//! - [`mcp_tools`]：MCP tools/list 的 tools，只含 7 个原语，inputSchema 属性按 ArgSpec 顺序、
//!   跳过 cli_only 参数、`additionalProperties: false`；S1 不声明 outputSchema（D9）。

use copperlens_model::error::ErrorCode;
use serde::ser::Error as _;
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;

use crate::command_spec::{all_commands, ArgSpec, ArgType, CliForm, CommandSpec, COMMAND_SPECS};
use crate::envelope::VERSION;

/// ArgSpec.default_json：序列化时作为原始 JSON 写出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawDefault(pub &'static str);

impl Serialize for RawDefault {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let raw: &RawValue = serde_json::from_str(self.0).map_err(S::Error::custom)?;
        raw.serialize(serializer)
    }
}

/// `copperlens schema` 的 data。
#[derive(Debug, Serialize)]
pub struct CliSchema {
    pub version: &'static str,
    pub commands: Vec<CliCommandSchema>,
    pub exit_codes: ExitCodes,
    pub error_codes: Vec<ErrorCodeSchema>,
}

#[derive(Debug, Serialize)]
pub struct CliCommandSchema {
    pub name: &'static str,
    pub mcp_tool_name: Option<&'static str>,
    pub summary: &'static str,
    pub args: Vec<CliArgSchema>,
    pub examples: &'static [&'static str],
}

#[derive(Debug, Serialize)]
pub struct CliArgSchema {
    pub name: &'static str,
    /// CLI 写法：`--<kebab(name)>`，位置参数为 `<name>`（列表为 `<name>...`）。
    pub cli: String,
    #[serde(rename = "type")]
    pub arg_type: &'static str,
    pub required: bool,
    pub default: Option<RawDefault>,
    #[serde(rename = "enum")]
    pub enum_values: Option<&'static [&'static str]>,
    pub minimum: Option<i64>,
    pub maximum: Option<i64>,
    pub description: &'static str,
    pub cli_only: bool,
}

#[derive(Debug, Serialize)]
pub struct ExitCodes {
    #[serde(rename = "0")]
    pub success: &'static str,
    #[serde(rename = "1")]
    pub failure: &'static str,
    #[serde(rename = "2")]
    pub invalid_args: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ErrorCodeSchema {
    pub code: ErrorCode,
    pub exit_code: u8,
    pub hint: &'static str,
}

/// CLI schema：全部命令（原语在前、元命令在后）、退出码与错误码。
pub fn cli_schema() -> CliSchema {
    CliSchema {
        version: VERSION,
        commands: all_commands().map(cli_command).collect(),
        exit_codes: ExitCodes {
            success: "Success, including results blocked by diagnostics (status \"blocked\": \
                      affected fields are null and each diagnostic lists resolve arguments).",
            failure: "The command failed; error_code names the reason (see error_codes).",
            invalid_args: "Invalid arguments (error_code invalid_args).",
        },
        error_codes: ErrorCode::ALL
            .into_iter()
            .map(|code| ErrorCodeSchema {
                code,
                exit_code: code.exit_code(),
                hint: code.hint(),
            })
            .collect(),
    }
}

fn cli_command(spec: &'static CommandSpec) -> CliCommandSchema {
    CliCommandSchema {
        name: spec.name,
        mcp_tool_name: spec.mcp_tool_name,
        summary: spec.summary,
        args: spec.args.iter().map(cli_arg).collect(),
        examples: spec.examples,
    }
}

fn cli_arg(arg: &'static ArgSpec) -> CliArgSchema {
    let cli = match (arg.cli, arg.arg_type.is_list()) {
        (CliForm::Flag, _) => format!("--{}", arg.name.replace('_', "-")),
        (CliForm::Positional, true) => format!("<{}>...", arg.name),
        (CliForm::Positional, false) => format!("<{}>", arg.name),
    };
    CliArgSchema {
        name: arg.name,
        cli,
        arg_type: arg.arg_type.as_str(),
        required: arg.required,
        default: arg.default_json.map(RawDefault),
        enum_values: enum_values(arg),
        minimum: arg.range.map(|(min, _)| min),
        maximum: arg.range.map(|(_, max)| max),
        description: arg.description,
        cli_only: arg.cli_only,
    }
}

fn enum_values(arg: &'static ArgSpec) -> Option<&'static [&'static str]> {
    arg.arg_type.is_enum().then_some(arg.enum_values)
}

/// MCP tools/list 中的一个工具。
#[derive(Debug, Serialize)]
pub struct McpTool {
    pub name: &'static str,
    pub description: &'static str,
    #[serde(rename = "inputSchema")]
    pub input_schema: InputSchema,
}

/// 工具的 inputSchema（JSON Schema object）。
#[derive(Debug, Serialize)]
pub struct InputSchema {
    #[serde(rename = "type")]
    pub schema_type: &'static str,
    pub properties: Properties,
    pub required: Vec<&'static str>,
    #[serde(rename = "additionalProperties")]
    pub additional_properties: bool,
}

/// 有序的属性表，按 ArgSpec 顺序序列化为 JSON object。
#[derive(Debug)]
pub struct Properties(pub Vec<(&'static str, Property)>);

impl Serialize for Properties {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(name, property)| (name, property)))
    }
}

/// 一个参数的 JSON Schema。
#[derive(Debug, Serialize)]
pub struct Property {
    #[serde(rename = "type")]
    pub schema_type: &'static str,
    #[serde(rename = "minLength", skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Items>,
    #[serde(rename = "minItems", skip_serializing_if = "Option::is_none")]
    pub min_items: Option<u32>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_values: Option<&'static [&'static str]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<RawDefault>,
    pub description: &'static str,
}

/// 数组元素的 JSON Schema。
#[derive(Debug, Serialize)]
pub struct Items {
    #[serde(rename = "type")]
    pub schema_type: &'static str,
    #[serde(rename = "minLength", skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_values: Option<&'static [&'static str]>,
}

/// MCP tools/list：7 个原语，顺序与 COMMAND_SPECS 相同。
pub fn mcp_tools() -> Vec<McpTool> {
    COMMAND_SPECS
        .iter()
        .filter_map(|spec| {
            Some(McpTool {
                name: spec.mcp_tool_name?,
                description: spec.summary,
                input_schema: input_schema(spec),
            })
        })
        .collect()
}

fn input_schema(spec: &'static CommandSpec) -> InputSchema {
    let args = || spec.args.iter().filter(|arg| !arg.cli_only);
    InputSchema {
        schema_type: "object",
        properties: Properties(args().map(|arg| (arg.name, property(arg))).collect()),
        required: args()
            .filter(|arg| arg.required)
            .map(|arg| arg.name)
            .collect(),
        additional_properties: false,
    }
}

fn property(arg: &'static ArgSpec) -> Property {
    let path = matches!(arg.arg_type, ArgType::Path | ArgType::PathList);
    let items = arg.arg_type.is_list().then(|| Items {
        schema_type: "string",
        min_length: path.then_some(1),
        enum_values: enum_values(arg),
    });
    let schema_type = match arg.arg_type {
        ArgType::Path | ArgType::String | ArgType::Enum => "string",
        ArgType::PathList | ArgType::StringList | ArgType::EnumList => "array",
        ArgType::Integer => "integer",
        ArgType::Boolean => "boolean",
    };
    let scalar = !arg.arg_type.is_list();
    Property {
        schema_type,
        min_length: (scalar && path).then_some(1),
        items,
        min_items: (arg.arg_type.is_list() && arg.required).then_some(1),
        enum_values: if scalar { enum_values(arg) } else { None },
        minimum: arg.range.map(|(min, _)| min),
        maximum: arg.range.map(|(_, max)| max),
        default: arg.default_json.map(RawDefault),
        description: arg.description,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_shapes_per_type() {
        let tools = serde_json::to_string(&mcp_tools()).unwrap();
        let tools: serde_json::Value = serde_json::from_str(&tools).unwrap();
        let render = &tools[3]["inputSchema"]["properties"];
        assert_eq!(
            render["inputs"],
            serde_json::json!({"type": "array", "items": {"type": "string", "minLength": 1},
                "minItems": 1, "description": render["inputs"]["description"]})
        );
        assert_eq!(render["out"]["type"], "string");
        assert_eq!(render["out"]["minLength"], 1);
        assert_eq!(render["side"]["enum"], serde_json::json!(["top", "bottom"]));
        assert_eq!(render["side"]["default"], "top");
        assert_eq!(render["dpi"]["minimum"], 72);
        assert_eq!(render["dpi"]["maximum"], 2400);
        assert_eq!(render["dpi"]["default"], 600);
        assert_eq!(
            render["layer"]["items"],
            serde_json::json!({"type": "string"})
        );
        assert!(render["layer"].get("minItems").is_none());
        let only = &tools[2]["inputSchema"]["properties"]["only"];
        assert_eq!(only["type"], "array");
        assert_eq!(
            only["items"]["enum"],
            serde_json::json!(["copper_area", "min_width", "min_spacing", "annular_ring"])
        );
        assert_eq!(only["default"], only["items"]["enum"]);
    }

    #[test]
    fn raw_default_rejects_invalid_json() {
        assert!(serde_json::to_string(&RawDefault("{")).is_err());
        assert_eq!(
            serde_json::to_string(&RawDefault("[1, 2]")).unwrap(),
            "[1, 2]"
        );
    }
}
