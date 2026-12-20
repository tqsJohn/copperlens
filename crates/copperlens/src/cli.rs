//! clap derive CLI。所有者：TASK-006
//!
//! 子命令与参数和 `copperlens_spec::command_spec` 一一对应：clap id = ArgSpec.name，long =
//! kebab(name)，帮助文本与 Enum 取值直接取自 CommandSpec，列表参数 action = Append；
//! `tests::clap_matches_command_spec_1_to_1` 反射比对两者。[`Cli::into_request`] 把解析结果写入
//! ArgValues，交给与 MCP 共用的 `Request::build`。

use std::path::PathBuf;

use clap::builder::PossibleValuesParser;
use clap::{ArgAction, Args, Parser, Subcommand};
use copperlens_spec::command_spec::{
    find_command, ARC_MODE, AUDIT_CHECKS, DRILL_PLATING, EXCELLON_FORMAT, GERBER_FORMAT,
    GERBER_UNITS, IMAGE_POLARITY, INPUTS, JSON, LAYER_ROLE, MEASURE_KINDS, REGION_FILL,
};
use copperlens_spec::envelope::CommandError;
use copperlens_spec::request::{ArgValue, ArgValues, Request};

/// CommandSpec.summary（找不到时为空串，由反射测试发现）。
fn about(command: &str) -> &'static str {
    find_command(command).map_or("", |spec| spec.summary)
}

/// ArgSpec.description（找不到时为空串，由反射测试发现）。
fn help(command: &str, arg: &str) -> &'static str {
    find_command(command)
        .and_then(|spec| spec.arg(arg))
        .map_or("", |arg| arg.description)
}

/// Enum / EnumList 参数的取值（ArgSpec.enum_values）。
fn possible(command: &str, arg: &str) -> PossibleValuesParser {
    let values: &'static [&'static str] = find_command(command)
        .and_then(|spec| spec.arg(arg))
        .map_or(&[], |arg| arg.enum_values);
    PossibleValuesParser::new(values.iter().copied())
}

#[derive(Debug, Parser)]
#[command(
    name = "copperlens",
    version,
    about = "Deterministic PCB fabrication file analysis for AI agents (CLI and MCP stdio). \
             Run `copperlens schema --json` for the machine-readable command schema."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: CliCommand,
}

#[derive(Debug, Subcommand)]
pub enum CliCommand {
    #[command(about = about("inspect"))]
    Inspect(InspectArgs),
    #[command(about = about("query"))]
    Query(QueryArgs),
    #[command(about = about("measure"))]
    Measure(MeasureArgs),
    #[command(about = about("render"))]
    Render(RenderArgs),
    #[command(about = about("audit"))]
    Audit(AuditArgs),
    #[command(about = about("diff"))]
    Diff(DiffArgs),
    #[command(about = about("annotate"))]
    Annotate(AnnotateArgs),
    #[command(about = about("doctor"))]
    Doctor(JsonOnlyArgs),
    #[command(about = about("schema"))]
    Schema(JsonOnlyArgs),
    #[command(about = about("mcp"))]
    Mcp,
}

/// 8 个按文件覆盖参数（`<file>=<value>`，可重复）；允许以 `-` 开头的文件名，使 resolve_with 的
/// CLI 形式总能直接复制执行。
#[derive(Debug, Args)]
pub struct OverrideArgs {
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = EXCELLON_FORMAT.description)]
    pub excellon_format: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = DRILL_PLATING.description)]
    pub drill_plating: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = LAYER_ROLE.description)]
    pub layer_role: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = GERBER_UNITS.description)]
    pub gerber_units: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = GERBER_FORMAT.description)]
    pub gerber_format: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = IMAGE_POLARITY.description)]
    pub image_polarity: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = ARC_MODE.description)]
    pub arc_mode: Vec<String>,
    #[arg(long, value_name = "FILE=VALUE", action = ArgAction::Append, allow_hyphen_values = true,
          help = REGION_FILL.description)]
    pub region_fill: Vec<String>,
}

/// audit 与 annotate 共用的 profile、选择器、检查与层过滤参数（覆盖参数另由 [`OverrideArgs`] 提供）。
#[derive(Debug, Args)]
pub struct AuditOptions {
    #[arg(long, value_parser = possible("audit", "profile"), help = help("audit", "profile"))]
    pub profile: Option<String>,
    #[arg(long, help = help("audit", "profile_file"))]
    pub profile_file: Option<PathBuf>,
    #[arg(long, value_parser = possible("audit", "copper_weight"),
          help = help("audit", "copper_weight"))]
    pub copper_weight: Option<String>,
    #[arg(long, value_parser = possible("audit", "mask_color"),
          help = help("audit", "mask_color"))]
    pub mask_color: Option<String>,
    #[arg(long, value_parser = possible("audit", "edge_type"),
          help = help("audit", "edge_type"))]
    pub edge_type: Option<String>,
    #[arg(long, action = ArgAction::Append, value_parser = possible("audit", "checks"),
          default_values = AUDIT_CHECKS.iter().copied(), help = help("audit", "checks"))]
    pub checks: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = help("audit", "layer"))]
    pub layer: Vec<String>,
}

#[derive(Debug, Args)]
pub struct InspectArgs {
    #[arg(required = true, help = INPUTS.description)]
    pub inputs: Vec<PathBuf>,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct QueryArgs {
    #[arg(required = true, help = INPUTS.description)]
    pub inputs: Vec<PathBuf>,
    #[arg(long, action = ArgAction::Append, help = help("query", "layer"))]
    pub layer: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = help("query", "role"))]
    pub role: Vec<String>,
    #[arg(long, value_name = "X0,Y0,X1,Y1", allow_hyphen_values = true,
          help = help("query", "bbox"))]
    pub bbox: Option<String>,
    #[arg(long, action = ArgAction::Append, help = help("query", "aperture"))]
    pub aperture: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = help("query", "tool"))]
    pub tool: Vec<String>,
    #[arg(long, action = ArgAction::Append, allow_hyphen_values = true,
          help = help("query", "net"))]
    pub net: Vec<String>,
    #[arg(long, action = ArgAction::Append, allow_hyphen_values = true,
          help = help("query", "component"))]
    pub component: Vec<String>,
    #[arg(long, action = ArgAction::Append, allow_hyphen_values = true,
          help = help("query", "pin"))]
    pub pin: Vec<String>,
    #[arg(long, action = ArgAction::Append, allow_hyphen_values = true,
          help = help("query", "aper_function"))]
    pub aper_function: Vec<String>,
    #[arg(long, default_value = "100", allow_negative_numbers = true,
          help = help("query", "limit"))]
    pub limit: i64,
    #[arg(long, help = help("query", "cursor"))]
    pub cursor: Option<String>,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct MeasureArgs {
    #[arg(required = true, help = INPUTS.description)]
    pub inputs: Vec<PathBuf>,
    #[arg(long, action = ArgAction::Append, value_parser = possible("measure", "only"),
          default_values = MEASURE_KINDS.iter().copied(), help = help("measure", "only"))]
    pub only: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = help("measure", "layer"))]
    pub layer: Vec<String>,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    #[arg(required = true, help = INPUTS.description)]
    pub inputs: Vec<PathBuf>,
    #[arg(long, help = help("render", "out"))]
    pub out: PathBuf,
    #[arg(long, action = ArgAction::Append, help = help("render", "layer"))]
    pub layer: Vec<String>,
    #[arg(long, default_value = "top", value_parser = possible("render", "side"),
          help = help("render", "side"))]
    pub side: String,
    #[arg(long, default_value = "600", allow_negative_numbers = true,
          help = help("render", "dpi"))]
    pub dpi: i64,
    #[arg(long, value_name = "X0,Y0,X1,Y1", allow_hyphen_values = true,
          help = help("render", "bbox"))]
    pub bbox: Option<String>,
    #[arg(long, help = help("render", "force"))]
    pub force: bool,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct AuditArgs {
    #[arg(required = true, help = INPUTS.description)]
    pub inputs: Vec<PathBuf>,
    #[command(flatten)]
    pub audit: AuditOptions,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    #[arg(long, required = true, action = ArgAction::Append, help = help("diff", "old"))]
    pub old: Vec<PathBuf>,
    #[arg(long, required = true, action = ArgAction::Append, help = help("diff", "new"))]
    pub new: Vec<PathBuf>,
    #[arg(long, value_name = "OLD=NEW", action = ArgAction::Append, allow_hyphen_values = true,
          help = help("diff", "pair"))]
    pub pair: Vec<String>,
    #[arg(long, value_name = "DX,DY", allow_hyphen_values = true, help = help("diff", "align"))]
    pub align: Option<String>,
    #[arg(long, default_value = "100", allow_negative_numbers = true,
          help = help("diff", "limit"))]
    pub limit: i64,
    #[arg(long, help = help("diff", "cursor"))]
    pub cursor: Option<String>,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct AnnotateArgs {
    #[arg(required = true, help = INPUTS.description)]
    pub inputs: Vec<PathBuf>,
    #[arg(long, help = help("annotate", "out"))]
    pub out: PathBuf,
    #[command(flatten)]
    pub audit: AuditOptions,
    #[arg(long, default_value = "top", value_parser = possible("annotate", "side"),
          help = help("annotate", "side"))]
    pub side: String,
    #[arg(long, default_value = "600", allow_negative_numbers = true,
          help = help("annotate", "dpi"))]
    pub dpi: i64,
    #[arg(long, value_name = "X0,Y0,X1,Y1", allow_hyphen_values = true,
          help = help("annotate", "bbox"))]
    pub bbox: Option<String>,
    #[arg(long, help = help("annotate", "force"))]
    pub force: bool,
    #[command(flatten)]
    pub overrides: OverrideArgs,
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct JsonOnlyArgs {
    #[arg(long, help = JSON.description)]
    pub json: bool,
}

impl OverrideArgs {
    fn insert_into(self, values: &mut ArgValues) {
        let fields = [
            ("excellon_format", self.excellon_format),
            ("drill_plating", self.drill_plating),
            ("layer_role", self.layer_role),
            ("gerber_units", self.gerber_units),
            ("gerber_format", self.gerber_format),
            ("image_polarity", self.image_polarity),
            ("arc_mode", self.arc_mode),
            ("region_fill", self.region_fill),
        ];
        for (name, raw) in fields {
            values.insert(name, ArgValue::Texts(raw));
        }
    }
}

impl AuditOptions {
    fn insert_into(self, values: &mut ArgValues) {
        let choices = [
            ("profile", self.profile),
            ("copper_weight", self.copper_weight),
            ("mask_color", self.mask_color),
            ("edge_type", self.edge_type),
        ];
        for (name, choice) in choices {
            if let Some(text) = choice {
                values.insert(name, ArgValue::Text(text));
            }
        }
        if let Some(path) = self.profile_file {
            values.insert("profile_file", ArgValue::Path(path));
        }
        values.insert("checks", ArgValue::Texts(self.checks));
        values.insert("layer", ArgValue::Texts(self.layer));
    }
}

impl Cli {
    /// 解析结果 → (Request, 是否 --json)。语义校验由与 MCP 共用的 `Request::build` 完成；
    /// mcp 子命令不是请求，由 dispatch 先行处理。
    pub fn into_request(self) -> Result<(Request, bool), CommandError> {
        let (name, json, values) = self.command.into_values()?;
        let spec = find_command(name).ok_or_else(|| {
            CommandError::internal(format!("command '{name}' is missing from COMMAND_SPECS"))
        })?;
        Request::build(spec, values).map(|request| (request, json))
    }
}

impl CliCommand {
    fn into_values(self) -> Result<(&'static str, bool, ArgValues), CommandError> {
        let mut v = ArgValues::new();
        let (name, json) = match self {
            CliCommand::Inspect(a) => {
                v.insert("inputs", ArgValue::Paths(a.inputs));
                a.overrides.insert_into(&mut v);
                ("inspect", a.json)
            }
            CliCommand::Query(a) => {
                v.insert("inputs", ArgValue::Paths(a.inputs));
                v.insert("layer", ArgValue::Texts(a.layer));
                v.insert("role", ArgValue::Texts(a.role));
                if let Some(bbox) = a.bbox {
                    v.insert("bbox", ArgValue::Text(bbox));
                }
                v.insert("aperture", ArgValue::Texts(a.aperture));
                v.insert("tool", ArgValue::Texts(a.tool));
                v.insert("net", ArgValue::Texts(a.net));
                v.insert("component", ArgValue::Texts(a.component));
                v.insert("pin", ArgValue::Texts(a.pin));
                v.insert("aper_function", ArgValue::Texts(a.aper_function));
                v.insert("limit", ArgValue::Int(a.limit));
                if let Some(cursor) = a.cursor {
                    v.insert("cursor", ArgValue::Text(cursor));
                }
                a.overrides.insert_into(&mut v);
                ("query", a.json)
            }
            CliCommand::Measure(a) => {
                v.insert("inputs", ArgValue::Paths(a.inputs));
                v.insert("only", ArgValue::Texts(a.only));
                v.insert("layer", ArgValue::Texts(a.layer));
                a.overrides.insert_into(&mut v);
                ("measure", a.json)
            }
            CliCommand::Render(a) => {
                v.insert("inputs", ArgValue::Paths(a.inputs));
                v.insert("out", ArgValue::Path(a.out));
                v.insert("layer", ArgValue::Texts(a.layer));
                v.insert("side", ArgValue::Text(a.side));
                v.insert("dpi", ArgValue::Int(a.dpi));
                if let Some(bbox) = a.bbox {
                    v.insert("bbox", ArgValue::Text(bbox));
                }
                v.insert("force", ArgValue::Bool(a.force));
                a.overrides.insert_into(&mut v);
                ("render", a.json)
            }
            CliCommand::Audit(a) => {
                v.insert("inputs", ArgValue::Paths(a.inputs));
                a.audit.insert_into(&mut v);
                a.overrides.insert_into(&mut v);
                ("audit", a.json)
            }
            CliCommand::Diff(a) => {
                v.insert("old", ArgValue::Paths(a.old));
                v.insert("new", ArgValue::Paths(a.new));
                v.insert("pair", ArgValue::Texts(a.pair));
                if let Some(align) = a.align {
                    v.insert("align", ArgValue::Text(align));
                }
                v.insert("limit", ArgValue::Int(a.limit));
                if let Some(cursor) = a.cursor {
                    v.insert("cursor", ArgValue::Text(cursor));
                }
                a.overrides.insert_into(&mut v);
                ("diff", a.json)
            }
            CliCommand::Annotate(a) => {
                v.insert("inputs", ArgValue::Paths(a.inputs));
                v.insert("out", ArgValue::Path(a.out));
                a.audit.insert_into(&mut v);
                v.insert("side", ArgValue::Text(a.side));
                v.insert("dpi", ArgValue::Int(a.dpi));
                if let Some(bbox) = a.bbox {
                    v.insert("bbox", ArgValue::Text(bbox));
                }
                v.insert("force", ArgValue::Bool(a.force));
                a.overrides.insert_into(&mut v);
                ("annotate", a.json)
            }
            CliCommand::Doctor(a) => ("doctor", a.json),
            CliCommand::Schema(a) => ("schema", a.json),
            CliCommand::Mcp => {
                return Err(CommandError::internal(
                    "the mcp command serves MCP over stdio and does not build a request",
                ))
            }
        };
        Ok((name, json, v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use copperlens_spec::command_spec::{all_commands, ArgSpec, CliForm};

    /// 一个参数在 clap 与 CommandSpec 两侧可比较的属性。
    #[derive(Debug, PartialEq, Eq)]
    struct ArgShape {
        id: String,
        long: Option<String>,
        positional: bool,
        required: bool,
        defaults: Vec<String>,
        repeatable: bool,
        possible: Vec<String>,
        help: String,
    }

    fn clap_shape(arg: &clap::Arg) -> ArgShape {
        ArgShape {
            id: arg.get_id().as_str().to_owned(),
            long: arg.get_long().map(|long| format!("--{long}")),
            positional: arg.is_positional(),
            required: arg.is_required_set(),
            defaults: arg
                .get_default_values()
                .iter()
                .map(|v| v.to_string_lossy().into_owned())
                .collect(),
            repeatable: matches!(arg.get_action(), ArgAction::Append),
            possible: arg
                .get_possible_values()
                .iter()
                .map(|pv| pv.get_name().to_owned())
                .collect(),
            help: arg.get_help().map(ToString::to_string).unwrap_or_default(),
        }
    }

    /// default_json → clap 默认值文本：字符串去引号，数组逐项，其余取 JSON 文本。
    fn spec_defaults(arg: &ArgSpec) -> Vec<String> {
        let Some(json) = arg.default_json else {
            return Vec::new();
        };
        let text = |v: &serde_json::Value| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        match serde_json::from_str::<serde_json::Value>(json).unwrap() {
            serde_json::Value::Array(items) => items.iter().map(text).collect(),
            scalar => vec![text(&scalar)],
        }
    }

    fn spec_shape(arg: &ArgSpec) -> ArgShape {
        ArgShape {
            id: arg.name.to_owned(),
            long: arg.cli_flag(),
            positional: arg.cli == CliForm::Positional,
            required: arg.required,
            defaults: spec_defaults(arg),
            repeatable: arg.arg_type.is_list(),
            possible: if arg.arg_type.is_enum() {
                arg.enum_values.iter().map(|v| (*v).to_owned()).collect()
            } else {
                Vec::new()
            },
            help: arg.description.to_owned(),
        }
    }

    /// clap 反射：子命令集合、每个参数的 id / long / 位置 / required / 默认值 / 可重复 / 取值 /
    /// 帮助文本，与 COMMAND_SPECS ∪ META_SPECS 双向相等（按声明顺序比较）。
    #[test]
    fn clap_matches_command_spec_1_to_1() {
        let mut cli = Cli::command();
        cli.build();

        // clap 自动生成的 help 子命令与 --help / --version 一样不属于 CommandSpec
        let clap_names: Vec<&str> = cli
            .get_subcommands()
            .map(|sub| sub.get_name())
            .filter(|name| *name != "help")
            .collect();
        let spec_names: Vec<&str> = all_commands().map(|spec| spec.name).collect();
        assert_eq!(clap_names, spec_names);

        for spec in all_commands() {
            let sub = cli
                .find_subcommand(spec.name)
                .unwrap_or_else(|| panic!("clap has no subcommand {}", spec.name));
            assert_eq!(
                sub.get_about().map(ToString::to_string).unwrap_or_default(),
                spec.summary,
                "{}",
                spec.name
            );
            let clap_args: Vec<ArgShape> = sub
                .get_arguments()
                .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
                .map(clap_shape)
                .collect();
            let spec_args: Vec<ArgShape> = spec.args.iter().map(spec_shape).collect();
            assert_eq!(clap_args, spec_args, "{}", spec.name);
        }
    }

    #[test]
    fn examples_are_valid_invocations() {
        for spec in all_commands() {
            for example in spec.examples {
                let argv: Vec<&str> = example.split_whitespace().collect();
                assert_eq!(argv.first(), Some(&"copperlens"), "{example}");
                let cli = Cli::try_parse_from(&argv).unwrap_or_else(|e| panic!("{example}: {e}"));
                assert_eq!(argv[1], spec.name);
                if spec.name != "mcp" {
                    cli.into_request()
                        .unwrap_or_else(|e| panic!("{example}: {}", e.message));
                }
            }
        }
    }

    fn mcp_args(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        match value {
            serde_json::Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    /// 等价的 CLI 参数与 MCP arguments 组装出相同的 Request（含默认值与 CLI 独有的 force）。
    #[test]
    fn cli_and_mcp_build_the_same_request() {
        let cases: [(&[&str], &str, serde_json::Value); 11] = [
            (
                &[
                    "inspect",
                    "a.zip",
                    "b",
                    "--excellon-format",
                    "d.drl=inch",
                    "--layer-role",
                    "-t.gbr=Copper:L1:Top",
                    "--excellon-format",
                    "e.drl=metric,lz",
                ],
                "pcb_inspect",
                serde_json::json!({"inputs": ["a.zip", "b"],
                    "excellon_format": ["d.drl=inch", "e.drl=metric,lz"],
                    "layer_role": ["-t.gbr=Copper:L1:Top"]}),
            ),
            (
                &[
                    "query",
                    "a.zip",
                    "--bbox",
                    "-5,-5,5,5",
                    "--tool",
                    "T01",
                    "--tool",
                    "T2",
                    "--limit",
                    "7",
                    "--cursor",
                    "c1.x",
                ],
                "pcb_query",
                serde_json::json!({"inputs": ["a.zip"], "bbox": "-5,-5,5,5",
                    "tool": ["T01", "T2"], "limit": 7, "cursor": "c1.x"}),
            ),
            (
                &["query", "a.zip"],
                "pcb_query",
                serde_json::json!({"inputs": ["a.zip"]}),
            ),
            (
                &[
                    "measure",
                    "a.zip",
                    "--only",
                    "min_spacing",
                    "--only",
                    "copper_area",
                ],
                "pcb_measure",
                serde_json::json!({"inputs": ["a.zip"], "only": ["min_spacing", "copper_area"]}),
            ),
            (
                &["measure", "a.zip"],
                "pcb_measure",
                serde_json::json!({"inputs": ["a.zip"]}),
            ),
            (
                &[
                    "render", "a.zip", "--out", "o.PDF", "--side", "bottom", "--dpi", "72",
                ],
                "pcb_render",
                serde_json::json!({"inputs": ["a.zip"], "out": "o.PDF", "side": "bottom",
                    "dpi": 72}),
            ),
            (
                &[
                    "diff",
                    "--old",
                    "a",
                    "--old",
                    "b",
                    "--new",
                    "c",
                    "--pair",
                    "old:-t.gbr=new:t.gbr",
                    "--align",
                    "-5,3",
                    "--limit",
                    "7",
                    "--cursor",
                    "c1.x",
                    "--excellon-format",
                    "new:d.drl=inch",
                    "--layer-role",
                    "old:-t.gbr=Copper:L1:Top",
                ],
                "pcb_diff",
                serde_json::json!({"old": ["a", "b"], "new": ["c"],
                    "pair": ["old:-t.gbr=new:t.gbr"], "align": "-5,3", "limit": 7,
                    "cursor": "c1.x", "excellon_format": ["new:d.drl=inch"],
                    "layer_role": ["old:-t.gbr=Copper:L1:Top"]}),
            ),
            (
                &["diff", "--old", "a", "--new", "c"],
                "pcb_diff",
                serde_json::json!({"old": ["a"], "new": ["c"]}),
            ),
            (
                &[
                    "audit",
                    "a.zip",
                    "--profile",
                    "jlcpcb",
                    "--profile-file",
                    "p.json",
                    "--copper-weight",
                    "2oz",
                    "--mask-color",
                    "white",
                    "--edge-type",
                    "vcut",
                    "--checks",
                    "acid_trap",
                    "--checks",
                    "copper_spacing",
                    "--layer",
                    "top.gbr",
                    "--drill-plating",
                    "d.drl=plated",
                ],
                "pcb_audit",
                serde_json::json!({"inputs": ["a.zip"], "profile": "jlcpcb",
                    "profile_file": "p.json", "copper_weight": "2oz", "mask_color": "white",
                    "edge_type": "vcut", "checks": ["acid_trap", "copper_spacing"],
                    "layer": ["top.gbr"], "drill_plating": ["d.drl=plated"]}),
            ),
            (
                &["audit", "a.zip", "--profile-file", "p.json"],
                "pcb_audit",
                serde_json::json!({"inputs": ["a.zip"], "profile_file": "p.json"}),
            ),
            (
                &[
                    "annotate",
                    "a.zip",
                    "--out",
                    "r.pdf",
                    "--profile",
                    "oshpark",
                    "--side",
                    "bottom",
                    "--dpi",
                    "300",
                    "--bbox",
                    "-5,-5,5,5",
                    "--checks",
                    "mask_bridge",
                ],
                "pcb_annotate",
                serde_json::json!({"inputs": ["a.zip"], "out": "r.pdf", "profile": "oshpark",
                    "side": "bottom", "dpi": 300, "bbox": "-5,-5,5,5",
                    "checks": ["mask_bridge"]}),
            ),
        ];
        for (argv, tool, mcp) in cases {
            let cli =
                Cli::try_parse_from(std::iter::once("copperlens").chain(argv.iter().copied()))
                    .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            let (from_cli, json) = cli.into_request().unwrap();
            assert!(!json);
            let from_mcp = Request::from_mcp(tool, &mcp_args(mcp)).unwrap();
            assert_eq!(from_cli, from_mcp, "{argv:?}");
        }

        let cli = Cli::try_parse_from([
            "copperlens",
            "render",
            "a",
            "--out",
            "o.png",
            "--force",
            "--json",
        ])
        .unwrap();
        match cli.into_request().unwrap() {
            (Request::Render(render), true) => assert!(render.force),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 语义错误由共用的 Request::build 报出，CLI 与 MCP 文本相同。
    #[test]
    fn cli_and_mcp_report_the_same_semantic_errors() {
        let cases: [(&[&str], &str, serde_json::Value); 9] = [
            (
                &["query", "a", "--limit", "0"],
                "pcb_query",
                serde_json::json!({"inputs": ["a"], "limit": 0}),
            ),
            (
                &["render", "a", "--out", "o.svg"],
                "pcb_render",
                serde_json::json!({"inputs": ["a"], "out": "o.svg"}),
            ),
            (
                &["render", "a", "--out", "o.png", "--dpi", "-1"],
                "pcb_render",
                serde_json::json!({"inputs": ["a"], "out": "o.png", "dpi": -1}),
            ),
            (
                &["measure", "a", "--gerber-units", "top.gbr"],
                "pcb_measure",
                serde_json::json!({"inputs": ["a"], "gerber_units": ["top.gbr"]}),
            ),
            (
                &["audit", "a", "--copper-weight", "1oz"],
                "pcb_audit",
                serde_json::json!({"inputs": ["a"], "copper_weight": "1oz"}),
            ),
            (
                &["annotate", "a", "--out", "o.png"],
                "pcb_annotate",
                serde_json::json!({"inputs": ["a"], "out": "o.png"}),
            ),
            (
                &[
                    "diff",
                    "--old",
                    "a",
                    "--new",
                    "b",
                    "--drill-plating",
                    "d.drl=plated",
                ],
                "pcb_diff",
                serde_json::json!({"old": ["a"], "new": ["b"], "drill_plating": ["d.drl=plated"]}),
            ),
            (
                &["diff", "--old", "a", "--new", "b", "--align", "1,2,3"],
                "pcb_diff",
                serde_json::json!({"old": ["a"], "new": ["b"], "align": "1,2,3"}),
            ),
            (
                &["diff", "--old", "a", "--new", "b", "--pair", "a=b"],
                "pcb_diff",
                serde_json::json!({"old": ["a"], "new": ["b"], "pair": ["a=b"]}),
            ),
        ];
        for (argv, tool, mcp) in cases {
            let cli =
                Cli::try_parse_from(std::iter::once("copperlens").chain(argv.iter().copied()))
                    .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            let cli_err = cli.into_request().unwrap_err();
            let mcp_err = Request::from_mcp(tool, &mcp_args(mcp)).unwrap_err();
            assert_eq!(cli_err, mcp_err, "{argv:?}");
        }
    }
}
