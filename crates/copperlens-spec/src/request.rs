//! 7 原语的 typed Request。所有者：TASK-006
//!
//! CLI 与 MCP 共享的请求层：两个入口先把参数归一为 [`ArgValues`]（键为 ArgSpec.name）——CLI 由
//! clap 解析后逐字段写入，MCP 由 [`Request::from_mcp`] 按 ArgSpec 校验 JSON 类型并拒绝未知键——
//! 再由同一个 [`Request::build`] 做语义校验（必填、默认值、取值范围、bbox、按文件覆盖参数、
//! render 输出格式）并组装 typed Request。同一请求经两个入口得到相同的 Request 与相同的错误文本。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use copperlens_model::json::checked_json_int;
use copperlens_model::nm::Nm;
use copperlens_model::source::FileOverride;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::command_spec::{find_tool, ArgSpec, ArgType, CommandSpec, FILE_OVERRIDE_ARGS};
use crate::envelope::CommandError;

/// 一次命令调用（mcp 子命令不是请求，由 bin 直接处理）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Inspect(InspectRequest),
    Query(QueryRequest),
    Measure(MeasureRequest),
    Render(RenderRequest),
    Audit(AuditRequest),
    Diff(DiffRequest),
    Annotate(AnnotateRequest),
    Doctor,
    Schema,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectRequest {
    pub inputs: Vec<PathBuf>,
    pub overrides: Vec<FileOverride>,
}

/// layer / role / aperture / tool / net / component / pin / aper_function：同一条件内任一值匹配即可，
/// 空表示不过滤。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryRequest {
    pub inputs: Vec<PathBuf>,
    pub overrides: Vec<FileOverride>,
    pub layer: Vec<String>,
    pub role: Vec<String>,
    pub bbox: Option<BBoxNm>,
    pub aperture: Vec<String>,
    pub tool: Vec<String>,
    /// X2 过滤值（原样，按原始属性值精确、区分大小写匹配）。
    pub net: Vec<String>,
    pub component: Vec<String>,
    pub pin: Vec<String>,
    pub aper_function: Vec<String>,
    /// 1–1000，默认 100。
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasureRequest {
    pub inputs: Vec<PathBuf>,
    pub overrides: Vec<FileOverride>,
    /// 非空，按 [`MeasureKind`] 声明顺序排列、去重；默认全部。
    pub only: Vec<MeasureKind>,
    pub layer: Vec<String>,
}

/// measure 的测量项，snake_case 名即 `--only` 的取值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasureKind {
    CopperArea,
    MinWidth,
    MinSpacing,
    AnnularRing,
}

impl MeasureKind {
    pub const ALL: [MeasureKind; 4] = [
        MeasureKind::CopperArea,
        MeasureKind::MinWidth,
        MeasureKind::MinSpacing,
        MeasureKind::AnnularRing,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            MeasureKind::CopperArea => "copper_area",
            MeasureKind::MinWidth => "min_width",
            MeasureKind::MinSpacing => "min_spacing",
            MeasureKind::AnnularRing => "annular_ring",
        }
    }

    pub fn from_name(name: &str) -> Option<MeasureKind> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderRequest {
    pub inputs: Vec<PathBuf>,
    pub overrides: Vec<FileOverride>,
    pub out: PathBuf,
    /// 由 out 的扩展名决定（.png / .pdf，不区分大小写）。
    pub format: RenderFormat,
    pub layer: Vec<String>,
    pub side: Side,
    /// 72–2400，默认 600。
    pub dpi: u32,
    pub bbox: Option<BBoxNm>,
    /// 只由 CLI 的 --force 设置；MCP 的 pcb_render 不接受该参数，恒为 false。
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderFormat {
    Png,
    Pdf,
}

impl RenderFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            RenderFormat::Png => "png",
            RenderFormat::Pdf => "pdf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    pub const fn as_str(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }

    pub fn from_name(name: &str) -> Option<Side> {
        [Side::Top, Side::Bottom]
            .into_iter()
            .find(|side| side.as_str() == name)
    }
}

/// 定义一个取值为固定名字的枚举：`ALL`（声明顺序，也是 Ord 顺序）、`as_str()` 与 `from_name()`。
/// 名字与 CommandSpec 中对应的取值常量一致（由 `tests::enum_names_match_command_spec` 断言）。
macro_rules! named_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident[$n:literal] { $($variant:ident => $text:literal),* $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($variant,)*
        }

        impl $name {
            pub const ALL: [Self; $n] = [$(Self::$variant),*];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            pub fn from_name(s: &str) -> Option<Self> {
                Self::ALL.into_iter().find(|v| v.as_str() == s)
            }
        }
    };
}

named_enum! {
    /// audit 的检查项，snake_case 名即 `--checks` 的取值；声明顺序即输出顺序与计费顺序。
    pub enum AuditCheck[6] {
        CopperSpacing => "copper_spacing",
        HoleToCopper => "hole_to_copper",
        CopperToEdge => "copper_to_edge",
        MaskBridge => "mask_bridge",
        SilkOverPad => "silk_over_pad",
        AcidTrap => "acid_trap",
    }
}

named_enum! {
    /// 内置厂商 profile（`--profile`）。
    pub enum ProfileId[3] {
        Jlcpcb => "jlcpcb",
        Pcbway => "pcbway",
        Oshpark => "oshpark",
    }
}

named_enum! {
    /// 铜厚选择器（`--copper-weight`）。
    pub enum CopperWeight[2] {
        Oz1 => "1oz",
        Oz2 => "2oz",
    }
}

named_enum! {
    /// 阻焊颜色选择器（`--mask-color`）。
    pub enum MaskColor[7] {
        Green => "green",
        Red => "red",
        Yellow => "yellow",
        Blue => "blue",
        Purple => "purple",
        Black => "black",
        White => "white",
    }
}

named_enum! {
    /// 板边类型选择器（`--edge-type`）。
    pub enum EdgeType[2] {
        Routed => "routed",
        Vcut => "vcut",
    }
}

/// audit 与 annotate 共用的参数。profile 与 profile_file 至少有一个。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditParams {
    pub inputs: Vec<PathBuf>,
    pub overrides: Vec<FileOverride>,
    pub profile: Option<ProfileId>,
    pub profile_file: Option<PathBuf>,
    pub copper_weight: Option<CopperWeight>,
    pub mask_color: Option<MaskColor>,
    pub edge_type: Option<EdgeType>,
    /// 非空，按 [`AuditCheck`] 声明顺序排列、去重；默认全部。
    pub checks: Vec<AuditCheck>,
    pub layer: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRequest {
    pub params: AuditParams,
}

/// 覆盖参数与 pair 中的文件以侧前缀 `old:` / `new:` 命名，这里已按侧拆分并去掉前缀。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRequest {
    pub old: Vec<PathBuf>,
    pub new: Vec<PathBuf>,
    /// 旧版本的覆盖参数，file 已去掉 "old:" 前缀。
    pub old_overrides: Vec<FileOverride>,
    /// 新版本的覆盖参数，file 已去掉 "new:" 前缀。
    pub new_overrides: Vec<FileOverride>,
    /// --pair：(旧版本 path, 新版本 path)，均不含侧前缀，按给出顺序。
    pub pairs: Vec<(String, String)>,
    /// --align (dx, dy)，nm：新版本坐标先减去它再匹配与 XOR。
    pub align: Option<(Nm, Nm)>,
    /// 1–1000，默认 100。
    pub limit: u32,
    pub cursor: Option<String>,
}

/// out / format / side / dpi / bbox / force 的含义与 [`RenderRequest`] 相同。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotateRequest {
    pub params: AuditParams,
    pub out: PathBuf,
    pub format: RenderFormat,
    pub side: Side,
    pub dpi: u32,
    pub bbox: Option<BBoxNm>,
    pub force: bool,
}

/// 轴对齐框（nm），x0 < x1 且 y0 < y1，各值 |v| ≤ 2^53−1。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BBoxNm {
    pub x0: Nm,
    pub y0: Nm,
    pub x1: Nm,
    pub y1: Nm,
}

/// 一个参数的取值：已按 ArgSpec 类型解析，未做语义校验。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgValue {
    Path(PathBuf),
    Paths(Vec<PathBuf>),
    Text(String),
    Texts(Vec<String>),
    Int(i64),
    Bool(bool),
}

/// 一次调用提供的参数，键为 ArgSpec.name；未提供的参数不出现（默认值由 [`Request::build`] 补）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArgValues {
    values: BTreeMap<&'static str, ArgValue>,
}

impl ArgValues {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: &'static str, value: ArgValue) {
        self.values.insert(name, value);
    }
}

/// 按文件生效的覆盖参数 `"<file>=<value>"`：在第一个 `=` 处切分，缺 `=` 或任一侧为空 →
/// invalid_args。
pub fn parse_file_override(arg: &str, raw: &str) -> Result<FileOverride, CommandError> {
    match raw.split_once('=') {
        Some((file, value)) if !file.is_empty() && !value.is_empty() => Ok(FileOverride {
            file: file.to_owned(),
            arg: arg.to_owned(),
            value: value.to_owned(),
        }),
        _ => Err(CommandError::invalid_args(format!(
            "argument '{arg}' must look like <file>=<value>, got '{raw}'"
        ))),
    }
}

/// `"x0,y0,x1,y1"`（整数 nm，各项可带首尾空白），要求 x0 < x1、y0 < y1、|v| ≤ 2^53−1。
pub fn parse_bbox(raw: &str) -> Result<BBoxNm, CommandError> {
    let invalid =
        |why: &str| CommandError::invalid_args(format!("argument 'bbox' {why}, got '{raw}'"));
    let parts: Vec<&str> = raw.split(',').collect();
    let mut v = [0i64; 4];
    if parts.len() != v.len() {
        return Err(invalid("must be four integers x0,y0,x1,y1 in nm"));
    }
    for (slot, part) in v.iter_mut().zip(&parts) {
        *slot = part
            .trim()
            .parse::<i64>()
            .ok()
            .and_then(checked_json_int)
            .ok_or_else(|| {
                invalid("must be four integers x0,y0,x1,y1 in nm with |value| <= 9007199254740991")
            })?;
    }
    let [x0, y0, x1, y1] = v;
    if x0 >= x1 || y0 >= y1 {
        return Err(invalid("must satisfy x0 < x1 and y0 < y1"));
    }
    Ok(BBoxNm {
        x0: Nm(x0),
        y0: Nm(y0),
        x1: Nm(x1),
        y1: Nm(y1),
    })
}

/// diff 的 `--pair`：`"old:<path>=new:<path>"`，在第一个 `"=new:"` 处切分，两侧 path 非空；
/// 返回去掉侧前缀的 (旧 path, 新 path)。
pub fn parse_pair(raw: &str) -> Result<(String, String), CommandError> {
    let split = raw
        .strip_prefix("old:")
        .and_then(|rest| rest.split_once("=new:"));
    match split {
        Some((old, new)) if !old.is_empty() && !new.is_empty() => {
            Ok((old.to_owned(), new.to_owned()))
        }
        _ => Err(CommandError::invalid_args(format!(
            "argument 'pair' must look like old:<path>=new:<path>, got '{raw}'"
        ))),
    }
}

/// diff 的 `--align`：`"dx,dy"`（整数 nm，各项可带首尾空白，|v| ≤ 2^53−1）。
pub fn parse_align(raw: &str) -> Result<(Nm, Nm), CommandError> {
    let invalid = || {
        CommandError::invalid_args(format!(
            "argument 'align' must be two integers dx,dy in nm with |value| <= \
             9007199254740991, got '{raw}'"
        ))
    };
    let int = |part: &str| {
        part.trim()
            .parse::<i64>()
            .ok()
            .and_then(checked_json_int)
            .map(Nm)
    };
    match raw.split(',').collect::<Vec<&str>>()[..] {
        [dx, dy] => match (int(dx), int(dy)) {
            (Some(dx), Some(dy)) => Ok((dx, dy)),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

/// diff 的按文件覆盖参数：file 必须以 `"old:"` / `"new:"` 开头且余下非空，去掉前缀后分入两侧
/// （保持给出顺序）。
pub fn split_side_overrides(
    overrides: Vec<FileOverride>,
) -> Result<(Vec<FileOverride>, Vec<FileOverride>), CommandError> {
    let mut old = Vec::new();
    let mut new = Vec::new();
    for o in overrides {
        let unprefixed = |prefix: &str| o.file.strip_prefix(prefix).filter(|f| !f.is_empty());
        let (list, file) = match (unprefixed("old:"), unprefixed("new:")) {
            (Some(file), _) => (&mut old, file.to_owned()),
            (None, Some(file)) => (&mut new, file.to_owned()),
            (None, None) => {
                return Err(CommandError::invalid_args(format!(
                    "argument '{}' of diff must name a file as old:<path> or new:<path>, \
                     got '{}={}'",
                    o.arg, o.file, o.value
                )))
            }
        };
        list.push(FileOverride { file, ..o });
    }
    Ok((old, new))
}

impl Request {
    /// MCP tools/call 入口：tool 为 MCP 工具名；按 ArgSpec 校验类型（null 视为未提供），
    /// 未知键与 cli_only 参数 → invalid_args，然后交给 [`Request::build`]。
    pub fn from_mcp(tool: &str, args: &Map<String, Value>) -> Result<Request, CommandError> {
        let spec = find_tool(tool)
            .ok_or_else(|| CommandError::invalid_args(format!("unknown tool '{tool}'")))?;
        let mut unknown: Vec<&str> = args
            .keys()
            .map(String::as_str)
            .filter(|key| !spec.args.iter().any(|a| !a.cli_only && a.name == *key))
            .collect();
        if !unknown.is_empty() {
            unknown.sort_unstable();
            let accepted: Vec<&str> = spec
                .args
                .iter()
                .filter(|a| !a.cli_only)
                .map(|a| a.name)
                .collect();
            return Err(CommandError::invalid_args(format!(
                "unknown argument(s) for {tool}: {}; accepted: {}",
                unknown.join(", "),
                accepted.join(", ")
            )));
        }
        let mut values = ArgValues::new();
        for arg in spec.args.iter().filter(|a| !a.cli_only) {
            match args.get(arg.name) {
                None | Some(Value::Null) => {}
                Some(value) => values.insert(arg.name, json_value(arg, value)?),
            }
        }
        Request::build(spec, values)
    }

    /// CLI 与 MCP 共用的组装与语义校验。校验顺序固定（必填 → 各参数按 ArgSpec 顺序 → 覆盖参数），
    /// 所以同一请求经两个入口报出同一个错误。
    pub fn build(spec: &'static CommandSpec, values: ArgValues) -> Result<Request, CommandError> {
        let mut a = Bound::new(spec, values)?;
        let request = match spec.name {
            "inspect" => Request::Inspect(InspectRequest {
                inputs: a.paths("inputs")?,
                overrides: a.overrides()?,
            }),
            "query" => Request::Query(QueryRequest {
                inputs: a.paths("inputs")?,
                layer: a.texts("layer")?,
                role: a.texts("role")?,
                bbox: a.bbox("bbox")?,
                aperture: a.texts("aperture")?,
                tool: a.texts("tool")?,
                net: a.texts("net")?,
                component: a.texts("component")?,
                pin: a.texts("pin")?,
                aper_function: a.texts("aper_function")?,
                limit: a.u32("limit")?,
                cursor: a.text("cursor")?,
                overrides: a.overrides()?,
            }),
            "measure" => Request::Measure(MeasureRequest {
                inputs: a.paths("inputs")?,
                only: a.enum_list("only", MeasureKind::from_name)?,
                layer: a.texts("layer")?,
                overrides: a.overrides()?,
            }),
            "render" => {
                let inputs = a.paths("inputs")?;
                let out = a.path("out")?;
                let format = render_format(&out)?;
                Request::Render(RenderRequest {
                    inputs,
                    out,
                    format,
                    layer: a.texts("layer")?,
                    side: a.side("side")?,
                    dpi: a.u32("dpi")?,
                    bbox: a.bbox("bbox")?,
                    force: a.flag("force")?,
                    overrides: a.overrides()?,
                })
            }
            "audit" => Request::Audit(AuditRequest {
                params: audit_params(&mut a)?,
            }),
            "diff" => {
                let old = a.paths("old")?;
                let new = a.paths("new")?;
                let pairs = a
                    .texts("pair")?
                    .iter()
                    .map(|raw| parse_pair(raw))
                    .collect::<Result<_, _>>()?;
                let align = a.text("align")?.as_deref().map(parse_align).transpose()?;
                let limit = a.u32("limit")?;
                let cursor = a.text("cursor")?;
                let (old_overrides, new_overrides) = split_side_overrides(a.overrides()?)?;
                Request::Diff(DiffRequest {
                    old,
                    new,
                    old_overrides,
                    new_overrides,
                    pairs,
                    align,
                    limit,
                    cursor,
                })
            }
            "annotate" => {
                // 视图参数先读，audit_params 最后读：缺 profile 的判定在全部参数解析之后
                let out = a.path("out")?;
                let format = render_format(&out)?;
                let side = a.side("side")?;
                let dpi = a.u32("dpi")?;
                let bbox = a.bbox("bbox")?;
                let force = a.flag("force")?;
                Request::Annotate(AnnotateRequest {
                    params: audit_params(&mut a)?,
                    out,
                    format,
                    side,
                    dpi,
                    bbox,
                    force,
                })
            }
            "doctor" => Request::Doctor,
            "schema" => Request::Schema,
            other => {
                return Err(CommandError::internal(format!(
                    "command '{other}' does not build a request"
                )))
            }
        };
        a.finish()?;
        Ok(request)
    }

    /// CLI 命令名（= CommandSpec.name），也是输出信封的 command 字段。
    pub fn command_name(&self) -> &'static str {
        match self {
            Request::Inspect(_) => "inspect",
            Request::Query(_) => "query",
            Request::Measure(_) => "measure",
            Request::Render(_) => "render",
            Request::Audit(_) => "audit",
            Request::Diff(_) => "diff",
            Request::Annotate(_) => "annotate",
            Request::Doctor => "doctor",
            Request::Schema => "schema",
        }
    }
}

/// JSON 值 → ArgValue（MCP 参数与 ArgSpec.default_json 共用）。
pub(crate) fn json_value(arg: &ArgSpec, value: &Value) -> Result<ArgValue, CommandError> {
    let expected = |what: String| {
        CommandError::invalid_args(format!("argument '{}' must be {what}", arg.name))
    };
    let in_enum = |s: &str| arg.enum_values.contains(&s);
    match arg.arg_type {
        ArgType::Path => match value.as_str() {
            Some(s) if !s.is_empty() => Ok(ArgValue::Path(PathBuf::from(s))),
            _ => Err(expected("a non-empty string".to_owned())),
        },
        ArgType::String => match value.as_str() {
            Some(s) => Ok(ArgValue::Text(s.to_owned())),
            None => Err(expected("a string".to_owned())),
        },
        ArgType::Enum => match value.as_str() {
            Some(s) if in_enum(s) => Ok(ArgValue::Text(s.to_owned())),
            _ => Err(expected(format!("one of: {}", arg.enum_values.join(", ")))),
        },
        ArgType::Integer => match value.as_i64() {
            Some(i) => Ok(ArgValue::Int(i)),
            None => Err(expected("an integer".to_owned())),
        },
        ArgType::Boolean => match value.as_bool() {
            Some(b) => Ok(ArgValue::Bool(b)),
            None => Err(expected("a boolean".to_owned())),
        },
        ArgType::PathList => match string_items(value) {
            Some(items) if items.iter().all(|s| !s.is_empty()) => Ok(ArgValue::Paths(
                items.into_iter().map(PathBuf::from).collect(),
            )),
            _ => Err(expected("an array of non-empty strings".to_owned())),
        },
        ArgType::StringList => match string_items(value) {
            Some(items) => Ok(ArgValue::Texts(
                items.into_iter().map(str::to_owned).collect(),
            )),
            None => Err(expected("an array of strings".to_owned())),
        },
        ArgType::EnumList => match string_items(value) {
            Some(items) if items.iter().all(|s| in_enum(s)) => Ok(ArgValue::Texts(
                items.into_iter().map(str::to_owned).collect(),
            )),
            _ => Err(expected(format!(
                "an array of: {}",
                arg.enum_values.join(", ")
            ))),
        },
    }
}

fn string_items(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

/// audit / annotate 共用参数，按 ArgSpec 顺序读取；全部解析完后才检查 profile 与 profile_file
/// 至少有一个，所以 CLI 与 MCP 报同一个错误。
fn audit_params(a: &mut Bound) -> Result<AuditParams, CommandError> {
    let params = AuditParams {
        inputs: a.paths("inputs")?,
        profile: a.choice("profile", ProfileId::from_name)?,
        profile_file: a.optional_path("profile_file")?,
        copper_weight: a.choice("copper_weight", CopperWeight::from_name)?,
        mask_color: a.choice("mask_color", MaskColor::from_name)?,
        edge_type: a.choice("edge_type", EdgeType::from_name)?,
        checks: a.enum_list("checks", AuditCheck::from_name)?,
        layer: a.texts("layer")?,
        overrides: a.overrides()?,
    };
    if params.profile.is_none() && params.profile_file.is_none() {
        return Err(CommandError::invalid_args(
            "one of the arguments 'profile' or 'profile_file' is required",
        ));
    }
    Ok(params)
}

/// out 的扩展名决定渲染格式。
fn render_format(out: &Path) -> Result<RenderFormat, CommandError> {
    let ext = out
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => Ok(RenderFormat::Png),
        Some("pdf") => Ok(RenderFormat::Pdf),
        _ => Err(CommandError::invalid_args(format!(
            "argument 'out' must end with .png or .pdf, got '{}'",
            out.display()
        ))),
    }
}

/// 绑定到某个命令的参数取值：按名称取用并补默认值，最后确认没有未取用的参数。
struct Bound {
    spec: &'static CommandSpec,
    values: BTreeMap<&'static str, ArgValue>,
}

impl Bound {
    fn new(spec: &'static CommandSpec, values: ArgValues) -> Result<Bound, CommandError> {
        let values = values.values;
        if let Some(name) = values.keys().find(|name| spec.arg(name).is_none()) {
            return Err(CommandError::internal(format!(
                "argument '{name}' is not declared for {}",
                spec.name
            )));
        }
        for arg in spec.args.iter().filter(|a| a.required) {
            match values.get(arg.name) {
                None => {
                    return Err(CommandError::invalid_args(format!(
                        "missing required argument '{}'",
                        arg.name
                    )))
                }
                Some(ArgValue::Paths(list)) if list.is_empty() => {
                    return Err(empty_list(arg));
                }
                Some(ArgValue::Texts(list)) if list.is_empty() => {
                    return Err(empty_list(arg));
                }
                Some(_) => {}
            }
        }
        Ok(Bound { spec, values })
    }

    /// 取出参数值；未提供时按 default_json 补默认值。
    fn take(&mut self, name: &str) -> Result<(&'static ArgSpec, Option<ArgValue>), CommandError> {
        let arg = self.spec.arg(name).ok_or_else(|| {
            CommandError::internal(format!(
                "argument '{name}' is not declared for {}",
                self.spec.name
            ))
        })?;
        if let Some(value) = self.values.remove(name) {
            return Ok((arg, Some(value)));
        }
        match arg.default_json {
            None => Ok((arg, None)),
            Some(json) => default_value(arg, json).map(|value| (arg, Some(value))),
        }
    }

    fn paths(&mut self, name: &str) -> Result<Vec<PathBuf>, CommandError> {
        match self.take(name)? {
            (_, Some(ArgValue::Paths(paths))) => Ok(paths),
            (_, None) => Ok(Vec::new()),
            (arg, Some(_)) => Err(wrong_type(arg)),
        }
    }

    fn path(&mut self, name: &str) -> Result<PathBuf, CommandError> {
        match self.take(name)? {
            (_, Some(ArgValue::Path(path))) => Ok(path),
            (arg, None) => Err(CommandError::invalid_args(format!(
                "missing required argument '{}'",
                arg.name
            ))),
            (arg, Some(_)) => Err(wrong_type(arg)),
        }
    }

    fn optional_path(&mut self, name: &str) -> Result<Option<PathBuf>, CommandError> {
        match self.take(name)? {
            (_, Some(ArgValue::Path(path))) => Ok(Some(path)),
            (_, None) => Ok(None),
            (arg, Some(_)) => Err(wrong_type(arg)),
        }
    }

    fn texts(&mut self, name: &str) -> Result<Vec<String>, CommandError> {
        match self.take(name)? {
            (_, Some(ArgValue::Texts(texts))) => Ok(texts),
            (_, None) => Ok(Vec::new()),
            (arg, Some(_)) => Err(wrong_type(arg)),
        }
    }

    fn text(&mut self, name: &str) -> Result<Option<String>, CommandError> {
        match self.take(name)? {
            (_, Some(ArgValue::Text(text))) => Ok(Some(text)),
            (_, None) => Ok(None),
            (arg, Some(_)) => Err(wrong_type(arg)),
        }
    }

    fn flag(&mut self, name: &str) -> Result<bool, CommandError> {
        match self.take(name)? {
            (_, Some(ArgValue::Bool(b))) => Ok(b),
            (_, None) => Ok(false),
            (arg, Some(_)) => Err(wrong_type(arg)),
        }
    }

    /// Integer 参数：检查 ArgSpec.range 后转为 u32。
    fn u32(&mut self, name: &str) -> Result<u32, CommandError> {
        let (arg, value) = match self.take(name)? {
            (arg, Some(ArgValue::Int(i))) => (arg, i),
            (arg, None) => {
                return Err(CommandError::invalid_args(format!(
                    "missing required argument '{}'",
                    arg.name
                )))
            }
            (arg, Some(_)) => return Err(wrong_type(arg)),
        };
        let (min, max) = arg.range.unwrap_or((0, i64::from(u32::MAX)));
        match u32::try_from(value) {
            Ok(v) if (min..=max).contains(&value) => Ok(v),
            _ => Err(CommandError::invalid_args(format!(
                "argument '{}' must be between {min} and {max}, got {value}",
                arg.name
            ))),
        }
    }

    fn bbox(&mut self, name: &str) -> Result<Option<BBoxNm>, CommandError> {
        self.text(name)?.as_deref().map(parse_bbox).transpose()
    }

    fn side(&mut self, name: &str) -> Result<Side, CommandError> {
        let (arg, value) = match self.take(name)? {
            (arg, Some(ArgValue::Text(text))) => (arg, text),
            (arg, _) => return Err(wrong_type(arg)),
        };
        Side::from_name(&value).ok_or_else(|| {
            CommandError::invalid_args(format!(
                "argument '{}' must be one of: {}, got '{value}'",
                arg.name,
                arg.enum_values.join(", ")
            ))
        })
    }

    /// Enum → typed 值（from_name 为该枚举的名字解析）；未提供为 None。
    fn choice<T>(
        &mut self,
        name: &str,
        from_name: fn(&str) -> Option<T>,
    ) -> Result<Option<T>, CommandError> {
        let (arg, value) = match self.take(name)? {
            (_, None) => return Ok(None),
            (arg, Some(ArgValue::Text(text))) => (arg, text),
            (arg, Some(_)) => return Err(wrong_type(arg)),
        };
        from_name(&value).map(Some).ok_or_else(|| {
            CommandError::invalid_args(format!(
                "argument '{}' must be one of: {}, got '{value}'",
                arg.name,
                arg.enum_values.join(", ")
            ))
        })
    }

    /// EnumList → typed 值（MeasureKind / AuditCheck）：非空，按声明顺序排列并去重。
    fn enum_list<T: Ord>(
        &mut self,
        name: &str,
        from_name: fn(&str) -> Option<T>,
    ) -> Result<Vec<T>, CommandError> {
        let arg = self.spec.arg(name);
        let names = self.texts(name)?;
        let mut kinds = Vec::with_capacity(names.len());
        for kind_name in &names {
            let kind = from_name(kind_name).ok_or_else(|| {
                CommandError::invalid_args(format!(
                    "argument '{name}' must be an array of: {}, got '{kind_name}'",
                    arg.map_or(String::new(), |a| a.enum_values.join(", "))
                ))
            })?;
            kinds.push(kind);
        }
        if kinds.is_empty() {
            return Err(CommandError::invalid_args(format!(
                "argument '{name}' must not be empty"
            )));
        }
        kinds.sort_unstable();
        kinds.dedup();
        Ok(kinds)
    }

    /// 8 个按文件覆盖参数，按 FILE_OVERRIDE_ARGS 顺序、同一参数内按给出顺序。
    fn overrides(&mut self) -> Result<Vec<FileOverride>, CommandError> {
        let mut overrides = Vec::new();
        for arg in FILE_OVERRIDE_ARGS {
            for raw in self.texts(arg.name)? {
                overrides.push(parse_file_override(arg.name, &raw)?);
            }
        }
        Ok(overrides)
    }

    /// 全部提供的参数都已取用；否则说明 build 与 CommandSpec 不一致。
    fn finish(self) -> Result<(), CommandError> {
        match self.values.keys().next() {
            None => Ok(()),
            Some(name) => Err(CommandError::internal(format!(
                "argument '{name}' of {} was not used",
                self.spec.name
            ))),
        }
    }
}

fn empty_list(arg: &ArgSpec) -> CommandError {
    CommandError::invalid_args(format!("argument '{}' must not be empty", arg.name))
}

fn wrong_type(arg: &ArgSpec) -> CommandError {
    CommandError::internal(format!(
        "argument '{}' holds a value that is not of type {}",
        arg.name,
        arg.arg_type.as_str()
    ))
}

fn default_value(arg: &ArgSpec, json: &str) -> Result<ArgValue, CommandError> {
    let value: Value = serde_json::from_str(json).map_err(|e| {
        CommandError::internal(format!("default of '{}' is not valid JSON: {e}", arg.name))
    })?;
    json_value(arg, &value).map_err(|e| {
        CommandError::internal(format!(
            "default of '{}' is invalid: {}",
            arg.name, e.message
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_spec::{
        all_commands, find_command, AUDIT_CHECKS, COMMAND_SPECS, COPPER_WEIGHTS, EDGE_TYPES,
        MASK_COLORS, PROFILE_IDS,
    };
    use copperlens_model::error::ErrorCode;
    use serde_json::json;

    fn args(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    fn mcp_err(tool: &str, value: Value) -> CommandError {
        Request::from_mcp(tool, &args(value)).unwrap_err()
    }

    #[test]
    fn parse_file_override_splits_at_first_equals() {
        assert_eq!(
            parse_file_override("excellon_format", "drill.drl=metric,tz,3:3").unwrap(),
            FileOverride {
                file: "drill.drl".to_owned(),
                arg: "excellon_format".to_owned(),
                value: "metric,tz,3:3".to_owned(),
            }
        );
        let split = parse_file_override("layer_role", "a.gbr=Copper:L1:Top=x").unwrap();
        assert_eq!(
            (split.file.as_str(), split.value.as_str()),
            ("a.gbr", "Copper:L1:Top=x")
        );
        for raw in ["drill.drl", "=metric", "drill.drl=", ""] {
            let err = parse_file_override("excellon_format", raw).unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidArgs, "{raw}");
            assert_eq!(
                err.message,
                format!("argument 'excellon_format' must look like <file>=<value>, got '{raw}'")
            );
        }
    }

    #[test]
    fn parse_bbox_requires_ordered_safe_integers() {
        assert_eq!(
            parse_bbox("0,0,10,10").unwrap(),
            BBoxNm {
                x0: Nm(0),
                y0: Nm(0),
                x1: Nm(10),
                y1: Nm(10)
            }
        );
        assert_eq!(parse_bbox(" -5, -6 ,7,8 ").unwrap().y0, Nm(-6));
        assert_eq!(
            parse_bbox("10,0,0,10").unwrap_err().message,
            "argument 'bbox' must satisfy x0 < x1 and y0 < y1, got '10,0,0,10'"
        );
        for raw in [
            "0,0,10",
            "0,0,10,10,1",
            "0,0,1.5,10",
            "a,b,c,d",
            "0,0,9007199254740992,1",
        ] {
            assert_eq!(
                parse_bbox(raw).unwrap_err().code,
                ErrorCode::InvalidArgs,
                "{raw}"
            );
        }
        assert!(parse_bbox("-9007199254740991,0,9007199254740991,1").is_ok());
        assert!(parse_bbox("0,0,0,10").is_err());
    }

    #[test]
    fn from_mcp_applies_defaults() {
        let req = Request::from_mcp("pcb_query", &args(json!({"inputs": ["a.zip"]}))).unwrap();
        assert_eq!(
            req,
            Request::Query(QueryRequest {
                inputs: vec![PathBuf::from("a.zip")],
                overrides: vec![],
                layer: vec![],
                role: vec![],
                bbox: None,
                aperture: vec![],
                tool: vec![],
                net: vec![],
                component: vec![],
                pin: vec![],
                aper_function: vec![],
                limit: 100,
                cursor: None,
            })
        );
        let req = Request::from_mcp(
            "pcb_render",
            &args(json!({"inputs": ["a.zip"], "out": "b.PDF", "bbox": null})),
        )
        .unwrap();
        let Request::Render(render) = req else {
            panic!("not a render request: {req:?}")
        };
        assert_eq!(
            (
                render.format,
                render.side,
                render.dpi,
                render.force,
                render.bbox
            ),
            (RenderFormat::Pdf, Side::Top, 600, false, None)
        );
        let req = Request::from_mcp("pcb_measure", &args(json!({"inputs": ["a.zip"]}))).unwrap();
        let Request::Measure(measure) = req else {
            panic!("not a measure request: {req:?}")
        };
        assert_eq!(measure.only, MeasureKind::ALL);
    }

    #[test]
    fn from_mcp_collects_overrides_in_spec_order() {
        let req = Request::from_mcp(
            "pcb_inspect",
            &args(json!({
                "inputs": ["pkg"],
                "region_fill": ["top.gbr=evenodd"],
                "excellon_format": ["drill.drl=inch", "npth.drl=metric,lz"],
            })),
        )
        .unwrap();
        let Request::Inspect(inspect) = req else {
            panic!("not an inspect request: {req:?}")
        };
        let got: Vec<(&str, &str, &str)> = inspect
            .overrides
            .iter()
            .map(|o| (o.arg.as_str(), o.file.as_str(), o.value.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("excellon_format", "drill.drl", "inch"),
                ("excellon_format", "npth.drl", "metric,lz"),
                ("region_fill", "top.gbr", "evenodd"),
            ]
        );
    }

    #[test]
    fn from_mcp_rejects_bad_arguments() {
        let cases = [
            (
                "pcb_query",
                json!({"inputs": ["a"], "limit": "5"}),
                "argument 'limit' must be an integer",
            ),
            (
                "pcb_query",
                json!({"inputs": ["a"], "limit": 1.5}),
                "argument 'limit' must be an integer",
            ),
            (
                "pcb_query",
                json!({"inputs": ["a"], "limit": 0}),
                "argument 'limit' must be between 1 and 1000, got 0",
            ),
            (
                "pcb_render",
                json!({"inputs": ["a"], "out": "x.png", "dpi": 2401}),
                "argument 'dpi' must be between 72 and 2400, got 2401",
            ),
            (
                "pcb_render",
                json!({"inputs": ["a"], "out": "x.svg"}),
                "argument 'out' must end with .png or .pdf, got 'x.svg'",
            ),
            (
                "pcb_render",
                json!({"inputs": ["a"], "out": "x.png", "side": "left"}),
                "argument 'side' must be one of: top, bottom",
            ),
            (
                "pcb_measure",
                json!({"inputs": ["a"], "only": ["area"]}),
                "argument 'only' must be an array of: copper_area, min_width, min_spacing, annular_ring",
            ),
            (
                "pcb_measure",
                json!({"inputs": ["a"], "only": []}),
                "argument 'only' must not be empty",
            ),
            ("pcb_inspect", json!({}), "missing required argument 'inputs'"),
            (
                "pcb_inspect",
                json!({"inputs": []}),
                "argument 'inputs' must not be empty",
            ),
            (
                "pcb_inspect",
                json!({"inputs": "a.zip"}),
                "argument 'inputs' must be an array of non-empty strings",
            ),
            (
                "pcb_inspect",
                json!({"inputs": [""]}),
                "argument 'inputs' must be an array of non-empty strings",
            ),
            (
                "pcb_inspect",
                json!({"inputs": ["a"], "gerber_units": ["top.gbr"]}),
                "argument 'gerber_units' must look like <file>=<value>, got 'top.gbr'",
            ),
            (
                "pcb_query",
                json!({"inputs": ["a"], "bbox": "1,1,0,0"}),
                "argument 'bbox' must satisfy x0 < x1 and y0 < y1, got '1,1,0,0'",
            ),
            (
                "pcb_diff",
                json!({"old": ["a"]}),
                "missing required argument 'new'",
            ),
            (
                "pcb_render",
                json!({"inputs": ["a"], "out": "x.png", "force": true, "json": true}),
                "unknown argument(s) for pcb_render: force, json; accepted: inputs, out, layer, \
                 side, dpi, bbox, excellon_format, drill_plating, layer_role, gerber_units, \
                 gerber_format, image_polarity, arc_mode, region_fill",
            ),
        ];
        for (tool, value, message) in cases {
            let err = mcp_err(tool, value.clone());
            assert_eq!(err.code, ErrorCode::InvalidArgs, "{tool} {value}");
            assert_eq!(err.message, message, "{tool} {value}");
        }
        assert_eq!(
            mcp_err("pcb_nope", json!({})).message,
            "unknown tool 'pcb_nope'"
        );
    }

    #[test]
    fn measure_only_is_sorted_and_deduplicated() {
        let req = Request::from_mcp(
            "pcb_measure",
            &args(
                json!({"inputs": ["a"], "only": ["annular_ring", "copper_area", "annular_ring"]}),
            ),
        )
        .unwrap();
        let Request::Measure(measure) = req else {
            panic!("not a measure request: {req:?}")
        };
        assert_eq!(
            measure.only,
            [MeasureKind::CopperArea, MeasureKind::AnnularRing]
        );
    }

    #[test]
    fn enum_names_match_command_spec() {
        let only = find_command("measure").and_then(|s| s.arg("only")).unwrap();
        let names: Vec<&str> = MeasureKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(names, only.enum_values);
        let side = find_command("render").and_then(|s| s.arg("side")).unwrap();
        let sides: Vec<&str> = side
            .enum_values
            .iter()
            .map(|name| Side::from_name(name).unwrap().as_str())
            .collect();
        assert_eq!(sides, side.enum_values);

        let names = |all: &[&'static str]| all.to_vec();
        assert_eq!(
            names(&AuditCheck::ALL.map(AuditCheck::as_str)),
            AUDIT_CHECKS
        );
        assert_eq!(names(&ProfileId::ALL.map(ProfileId::as_str)), PROFILE_IDS);
        assert_eq!(
            names(&CopperWeight::ALL.map(CopperWeight::as_str)),
            COPPER_WEIGHTS
        );
        assert_eq!(names(&MaskColor::ALL.map(MaskColor::as_str)), MASK_COLORS);
        assert_eq!(names(&EdgeType::ALL.map(EdgeType::as_str)), EDGE_TYPES);
        for command in ["audit", "annotate"] {
            let spec = find_command(command).unwrap();
            for (arg, values) in [
                ("profile", PROFILE_IDS),
                ("copper_weight", COPPER_WEIGHTS),
                ("mask_color", MASK_COLORS),
                ("edge_type", EDGE_TYPES),
                ("checks", AUDIT_CHECKS),
            ] {
                assert_eq!(
                    spec.arg(arg).unwrap().enum_values,
                    values,
                    "{command}.{arg}"
                );
            }
        }
        assert!(AuditCheck::ALL.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(CopperWeight::from_name("1oz"), Some(CopperWeight::Oz1));
        assert_eq!(ProfileId::from_name("JLCPCB"), None);
    }

    #[test]
    fn audit_params_defaults_and_checks_are_sorted_and_deduplicated() {
        let req = Request::from_mcp(
            "pcb_audit",
            &args(json!({"inputs": ["a"], "profile": "pcbway"})),
        )
        .unwrap();
        assert_eq!(
            req,
            Request::Audit(AuditRequest {
                params: AuditParams {
                    inputs: vec![PathBuf::from("a")],
                    overrides: vec![],
                    profile: Some(ProfileId::Pcbway),
                    profile_file: None,
                    copper_weight: None,
                    mask_color: None,
                    edge_type: None,
                    checks: AuditCheck::ALL.to_vec(),
                    layer: vec![],
                },
            })
        );
        let req = Request::from_mcp(
            "pcb_audit",
            &args(json!({"inputs": ["a"], "profile_file": "p.json",
                "checks": ["acid_trap", "copper_spacing", "acid_trap"], "copper_weight": "2oz",
                "mask_color": "black", "edge_type": "vcut"})),
        )
        .unwrap();
        let Request::Audit(AuditRequest { params }) = req else {
            panic!("not an audit request: {req:?}")
        };
        assert_eq!(
            params.checks,
            [AuditCheck::CopperSpacing, AuditCheck::AcidTrap]
        );
        assert_eq!(
            (
                params.profile,
                params.profile_file.as_deref(),
                params.copper_weight,
                params.mask_color,
                params.edge_type
            ),
            (
                None,
                Some(Path::new("p.json")),
                Some(CopperWeight::Oz2),
                Some(MaskColor::Black),
                Some(EdgeType::Vcut)
            )
        );
        let req = Request::from_mcp(
            "pcb_annotate",
            &args(json!({"inputs": ["a"], "out": "r.PNG", "profile": "oshpark"})),
        )
        .unwrap();
        let Request::Annotate(annotate) = req else {
            panic!("not an annotate request: {req:?}")
        };
        assert_eq!(
            (
                annotate.format,
                annotate.side,
                annotate.dpi,
                annotate.bbox,
                annotate.force,
                annotate.params.checks.len()
            ),
            (RenderFormat::Png, Side::Top, 600, None, false, 6)
        );
    }

    #[test]
    fn audit_params_reject_missing_profile_and_unknown_values() {
        let missing = "one of the arguments 'profile' or 'profile_file' is required";
        let cases = [
            ("pcb_audit", json!({"inputs": ["a"]}), missing),
            (
                "pcb_audit",
                json!({"inputs": ["a"], "profile": null}),
                missing,
            ),
            (
                "pcb_annotate",
                json!({"inputs": ["a"], "out": "o.png"}),
                missing,
            ),
            (
                "pcb_audit",
                json!({"inputs": ["a"], "profile": "acme"}),
                "argument 'profile' must be one of: jlcpcb, pcbway, oshpark",
            ),
            (
                "pcb_audit",
                json!({"inputs": ["a"], "profile": "jlcpcb", "copper_weight": "3oz"}),
                "argument 'copper_weight' must be one of: 1oz, 2oz",
            ),
            (
                "pcb_audit",
                json!({"inputs": ["a"], "profile": "jlcpcb", "checks": ["min_width"]}),
                "argument 'checks' must be an array of: copper_spacing, hole_to_copper, \
                 copper_to_edge, mask_bridge, silk_over_pad, acid_trap",
            ),
            (
                "pcb_audit",
                json!({"inputs": ["a"], "profile": "jlcpcb", "checks": []}),
                "argument 'checks' must not be empty",
            ),
            (
                "pcb_annotate",
                json!({"inputs": ["a"], "out": "o.svg", "profile": "jlcpcb"}),
                "argument 'out' must end with .png or .pdf, got 'o.svg'",
            ),
        ];
        for (tool, value, message) in cases {
            let err = mcp_err(tool, value.clone());
            assert_eq!(err.code, ErrorCode::InvalidArgs, "{tool} {value}");
            assert_eq!(err.message, message, "{tool} {value}");
        }

        // CLI 入口的取值已由 clap 校验；直接组装的 ArgValues 同样按 invalid_args 拒绝
        let spec = find_command("audit").unwrap();
        let mut values = ArgValues::new();
        values.insert("inputs", ArgValue::Paths(vec![PathBuf::from("a")]));
        values.insert("edge_type", ArgValue::Text("laser".to_owned()));
        let err = Request::build(spec, values).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidArgs);
        assert_eq!(
            err.message,
            "argument 'edge_type' must be one of: routed, vcut, got 'laser'"
        );
    }

    /// dispatch 键 = CommandSpec：每个命令（mcp 除外）都能组装出 command_name 相同的 Request；
    /// 每个 MCP 工具接受其 inputSchema 中的全部参数。
    #[test]
    fn every_command_builds_its_own_request() {
        for spec in all_commands() {
            let mut values = ArgValues::new();
            for arg in spec.args.iter().filter(|a| a.required) {
                let value = match arg.arg_type {
                    ArgType::Path => ArgValue::Path(PathBuf::from("out.png")),
                    ArgType::PathList => ArgValue::Paths(vec![PathBuf::from("a.zip")]),
                    other => panic!("unexpected required type {other:?}"),
                };
                values.insert(arg.name, value);
            }
            if spec.arg("profile").is_some() {
                values.insert("profile", ArgValue::Text("jlcpcb".to_owned()));
            }
            match Request::build(spec, values) {
                Ok(req) => assert_eq!(req.command_name(), spec.name),
                Err(e) => {
                    assert_eq!(spec.name, "mcp", "{}: {}", spec.name, e.message);
                    assert_eq!(e.code, ErrorCode::Internal);
                }
            }
        }
        let full = [
            (
                "pcb_query",
                json!({"inputs": ["a"], "layer": ["l"], "role": ["copper_top"], "bbox": "0,0,1,1",
                       "aperture": ["D10"], "tool": ["T01"], "net": ["GND"],
                       "component": ["U1"], "pin": ["U1:1"], "aper_function": ["SMDPad"],
                       "limit": 5, "cursor": "c1"}),
            ),
            (
                "pcb_measure",
                json!({"inputs": ["a"], "only": ["min_width"], "layer": ["l"]}),
            ),
            (
                "pcb_render",
                json!({"inputs": ["a"], "out": "o.png", "layer": ["l"], "side": "bottom",
                       "dpi": 72, "bbox": "0,0,1,1"}),
            ),
            (
                "pcb_audit",
                json!({"inputs": ["a"], "profile": "jlcpcb", "profile_file": "p.json",
                       "copper_weight": "1oz", "mask_color": "green", "edge_type": "routed",
                       "checks": ["mask_bridge"], "layer": ["l"]}),
            ),
            (
                "pcb_annotate",
                json!({"inputs": ["a"], "out": "o.png", "profile": "jlcpcb",
                       "profile_file": "p.json", "copper_weight": "1oz", "mask_color": "green",
                       "edge_type": "routed", "checks": ["mask_bridge"], "layer": ["l"],
                       "side": "bottom", "dpi": 72, "bbox": "0,0,1,1"}),
            ),
            (
                "pcb_diff",
                json!({"old": ["a"], "new": ["b"], "pair": ["old:l=new:m"], "align": "1,-2",
                       "limit": 5, "cursor": "c1"}),
            ),
        ];
        for (tool, value) in full {
            let mut value = value;
            // diff 的覆盖参数以侧前缀命名文件
            let file = if tool == "pcb_diff" {
                "old:f.gbr=v"
            } else {
                "f.gbr=v"
            };
            for arg in FILE_OVERRIDE_ARGS {
                value[arg.name] = json!([file]);
            }
            Request::from_mcp(tool, &args(value)).unwrap();
        }
        assert_eq!(COMMAND_SPECS.len(), 7);
    }

    #[test]
    fn diff_parses_pairs_align_and_side_overrides() {
        let req = Request::from_mcp(
            "pcb_diff",
            &args(json!({
                "old": ["a.zip"],
                "new": ["b.zip"],
                "pair": ["old:a.zip!/top.gbr=new:b.zip!/F_Cu.gbr", "old:x=y=new:z=new:w"],
                "align": " -5, 3 ",
                "limit": 7,
                "cursor": "c1",
                "excellon_format": ["new:d.drl=inch", "old:d.drl=metric"],
                "region_fill": ["old:t.gbr=evenodd"],
            })),
        )
        .unwrap();
        assert_eq!(
            req,
            Request::Diff(DiffRequest {
                old: vec![PathBuf::from("a.zip")],
                new: vec![PathBuf::from("b.zip")],
                old_overrides: vec![
                    FileOverride {
                        file: "d.drl".to_owned(),
                        arg: "excellon_format".to_owned(),
                        value: "metric".to_owned(),
                    },
                    FileOverride {
                        file: "t.gbr".to_owned(),
                        arg: "region_fill".to_owned(),
                        value: "evenodd".to_owned(),
                    },
                ],
                new_overrides: vec![FileOverride {
                    file: "d.drl".to_owned(),
                    arg: "excellon_format".to_owned(),
                    value: "inch".to_owned(),
                }],
                pairs: vec![
                    ("a.zip!/top.gbr".to_owned(), "b.zip!/F_Cu.gbr".to_owned()),
                    ("x=y".to_owned(), "z=new:w".to_owned()),
                ],
                align: Some((Nm(-5), Nm(3))),
                limit: 7,
                cursor: Some("c1".to_owned()),
            })
        );
        let req =
            Request::from_mcp("pcb_diff", &args(json!({"old": ["a"], "new": ["b"]}))).unwrap();
        let Request::Diff(diff) = req else {
            panic!("not a diff request: {req:?}")
        };
        assert_eq!(
            (diff.pairs.len(), diff.align, diff.limit, diff.cursor),
            (0, None, 100, None)
        );
        assert!(diff.old_overrides.is_empty() && diff.new_overrides.is_empty());
    }

    #[test]
    fn diff_rejects_unprefixed_overrides_and_bad_pair_or_align() {
        let base = || json!({"old": ["a"], "new": ["b"]});
        let with = |key: &str, value: Value| {
            let mut v = base();
            v[key] = value;
            v
        };
        let pair = |raw: &str| {
            format!("argument 'pair' must look like old:<path>=new:<path>, got '{raw}'")
        };
        let align = |raw: &str| {
            format!(
                "argument 'align' must be two integers dx,dy in nm with |value| <= \
                 9007199254740991, got '{raw}'"
            )
        };
        let cases = [
            (
                with("excellon_format", json!(["board-PTH.drl=metric"])),
                "argument 'excellon_format' of diff must name a file as old:<path> or new:<path>, \
                 got 'board-PTH.drl=metric'"
                    .to_owned(),
            ),
            (
                with("layer_role", json!(["old:=Copper:L1:Top"])),
                "argument 'layer_role' of diff must name a file as old:<path> or new:<path>, \
                 got 'old:=Copper:L1:Top'"
                    .to_owned(),
            ),
            (
                with("gerber_units", json!(["new:top.gbr"])),
                "argument 'gerber_units' must look like <file>=<value>, got 'new:top.gbr'"
                    .to_owned(),
            ),
            (with("pair", json!(["a=b"])), pair("a=b")),
            (with("pair", json!(["old:=new:b"])), pair("old:=new:b")),
            (with("pair", json!(["old:a=new:"])), pair("old:a=new:")),
            (with("pair", json!(["old:a=b"])), pair("old:a=b")),
            (with("pair", json!(["new:a=old:b"])), pair("new:a=old:b")),
            (with("align", json!("1,2,3")), align("1,2,3")),
            (with("align", json!("1")), align("1")),
            (with("align", json!("1.5,2")), align("1.5,2")),
            (
                with("align", json!("9007199254740992,0")),
                align("9007199254740992,0"),
            ),
            (
                with("limit", json!(0)),
                "argument 'limit' must be between 1 and 1000, got 0".to_owned(),
            ),
        ];
        for (value, message) in cases {
            let err = mcp_err("pcb_diff", value.clone());
            assert_eq!(err.code, ErrorCode::InvalidArgs, "{value}");
            assert_eq!(err.message, message, "{value}");
        }
        assert_eq!(
            parse_align("-9007199254740991,9007199254740991").unwrap(),
            (Nm(-9_007_199_254_740_991), Nm(9_007_199_254_740_991))
        );
        assert_eq!(
            parse_pair("old:a=new:b").unwrap(),
            ("a".to_owned(), "b".to_owned())
        );
    }

    #[test]
    fn query_x2_filters_keep_raw_values_from_both_entries() {
        let spec = find_command("query").unwrap();
        let mut values = ArgValues::new();
        values.insert("inputs", ArgValue::Paths(vec![PathBuf::from("a")]));
        values.insert("net", ArgValue::Texts(vec![String::new()]));
        values.insert("pin", ArgValue::Texts(vec!["U1:1".to_owned()]));
        let cli = Request::build(spec, values).unwrap();
        let mcp = Request::from_mcp(
            "pcb_query",
            &args(json!({"inputs": ["a"], "net": [""], "pin": ["U1:1"]})),
        )
        .unwrap();
        assert_eq!(cli, mcp);
        let Request::Query(query) = mcp else {
            panic!("not a query request: {mcp:?}")
        };
        // 空串是普通值，原样保留
        assert_eq!(query.net, [""]);
        assert_eq!(query.pin, ["U1:1"]);
        assert!(query.component.is_empty() && query.aper_function.is_empty());
    }

    #[test]
    fn build_reports_values_the_spec_does_not_declare() {
        let spec = find_command("diff").unwrap();
        let mut values = ArgValues::new();
        values.insert("old", ArgValue::Paths(vec![PathBuf::from("a")]));
        values.insert("new", ArgValue::Paths(vec![PathBuf::from("b")]));
        values.insert("layer", ArgValue::Texts(vec![]));
        let err = Request::build(spec, values).unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        let mut values = ArgValues::new();
        values.insert("old", ArgValue::Text("a".to_owned()));
        values.insert("new", ArgValue::Paths(vec![PathBuf::from("b")]));
        assert_eq!(
            Request::build(spec, values).unwrap_err().code,
            ErrorCode::Internal
        );
    }
}
