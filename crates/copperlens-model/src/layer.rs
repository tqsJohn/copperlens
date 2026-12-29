//! LayerIdentity { source } / 层角色 / 层极性。所有者：TASK-009
//!
//! 层角色 [`LayerRole`]、X2 `.FileFunction` 与 layer_role 覆盖值的解析、按来源记录的角色声明
//! [`RoleClaim`] 与层识别结果 [`LayerIdentity`]。文件极性见 [`crate::graphics::FilePolarity`]。

use serde::Serialize;

use crate::diag::Confidence;
use crate::drill::Plating;
use crate::result::ResultValue;
use crate::source::{Source, Span};

/// 层角色，JSON 中为 snake_case 字符串（"copper_top" … "unknown"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    CopperTop,
    CopperInner,
    CopperBottom,
    SoldermaskTop,
    SoldermaskBottom,
    LegendTop,
    LegendBottom,
    PasteTop,
    PasteBottom,
    Profile,
    Drill,
    Other,
    Unknown,
}

impl LayerRole {
    /// 全部角色，按声明顺序。
    pub const ALL: [LayerRole; 13] = [
        LayerRole::CopperTop,
        LayerRole::CopperInner,
        LayerRole::CopperBottom,
        LayerRole::SoldermaskTop,
        LayerRole::SoldermaskBottom,
        LayerRole::LegendTop,
        LayerRole::LegendBottom,
        LayerRole::PasteTop,
        LayerRole::PasteBottom,
        LayerRole::Profile,
        LayerRole::Drill,
        LayerRole::Other,
        LayerRole::Unknown,
    ];

    /// 是否为铜层（顶层、内层或底层）。
    pub const fn is_copper(self) -> bool {
        matches!(
            self,
            LayerRole::CopperTop | LayerRole::CopperInner | LayerRole::CopperBottom
        )
    }

    /// 所在的板面；内层、板框、钻孔、其他与未知没有板面。
    pub const fn side(self) -> Option<LayerSide> {
        match self {
            LayerRole::CopperTop
            | LayerRole::SoldermaskTop
            | LayerRole::LegendTop
            | LayerRole::PasteTop => Some(LayerSide::Top),
            LayerRole::CopperBottom
            | LayerRole::SoldermaskBottom
            | LayerRole::LegendBottom
            | LayerRole::PasteBottom => Some(LayerSide::Bottom),
            LayerRole::CopperInner
            | LayerRole::Profile
            | LayerRole::Drill
            | LayerRole::Other
            | LayerRole::Unknown => None,
        }
    }

    /// JSON 中的字符串（与序列化结果相同）。
    pub const fn as_str(self) -> &'static str {
        match self {
            LayerRole::CopperTop => "copper_top",
            LayerRole::CopperInner => "copper_inner",
            LayerRole::CopperBottom => "copper_bottom",
            LayerRole::SoldermaskTop => "soldermask_top",
            LayerRole::SoldermaskBottom => "soldermask_bottom",
            LayerRole::LegendTop => "legend_top",
            LayerRole::LegendBottom => "legend_bottom",
            LayerRole::PasteTop => "paste_top",
            LayerRole::PasteBottom => "paste_bottom",
            LayerRole::Profile => "profile",
            LayerRole::Drill => "drill",
            LayerRole::Other => "other",
            LayerRole::Unknown => "unknown",
        }
    }
}

/// 板面。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LayerSide {
    Top,
    Bottom,
}

/// X2 铜层位置（Top / Inr / Bot）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CopperPosition {
    Top,
    Inr,
    Bot,
}

/// 解析后的 X2 `.FileFunction`。
///
/// 只保留层识别需要的部分：铜层类型、序号、钻孔类型标签等其余字段解析时校验但不保存。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FileFunction {
    Copper {
        index: u32,
        position: CopperPosition,
    },
    Soldermask {
        side: LayerSide,
    },
    Legend {
        side: LayerSide,
    },
    Paste {
        side: LayerSide,
    },
    Profile {
        plated: bool,
    },
    /// 镀铜钻孔 / 铣削，跨铜层 from..=to。
    Plated {
        from: u32,
        to: u32,
    },
    /// 非镀铜钻孔 / 铣削，跨铜层 from..=to。
    NonPlated {
        from: u32,
        to: u32,
    },
    /// 元件层 `Component,L<n>,Top|Bot`，n ≥ 1；角色为 [`LayerRole::Other`]。
    #[rustfmt::skip]
    Component { index: u32, side: LayerSide },
    /// 规范中的其他函数（Glue、AssemblyDrawing 等），name 为函数名。
    Other {
        name: String,
    },
}

impl FileFunction {
    /// 对应的层角色。
    pub fn role(&self) -> LayerRole {
        match self {
            FileFunction::Copper { position, .. } => match position {
                CopperPosition::Top => LayerRole::CopperTop,
                CopperPosition::Inr => LayerRole::CopperInner,
                CopperPosition::Bot => LayerRole::CopperBottom,
            },
            FileFunction::Soldermask { side } => match side {
                LayerSide::Top => LayerRole::SoldermaskTop,
                LayerSide::Bottom => LayerRole::SoldermaskBottom,
            },
            FileFunction::Legend { side } => match side {
                LayerSide::Top => LayerRole::LegendTop,
                LayerSide::Bottom => LayerRole::LegendBottom,
            },
            FileFunction::Paste { side } => match side {
                LayerSide::Top => LayerRole::PasteTop,
                LayerSide::Bottom => LayerRole::PasteBottom,
            },
            FileFunction::Profile { .. } => LayerRole::Profile,
            FileFunction::Plated { .. } | FileFunction::NonPlated { .. } => LayerRole::Drill,
            FileFunction::Component { .. } | FileFunction::Other { .. } => LayerRole::Other,
        }
    }

    /// 铜层序号 n（`L<n>`）；非铜层为 None。
    pub fn copper_index(&self) -> Option<u32> {
        match self {
            FileFunction::Copper { index, .. } => Some(*index),
            _ => None,
        }
    }

    /// 钻孔文件的镀铜状态；非钻孔为 None。
    pub fn plating(&self) -> Option<Plating> {
        match self {
            FileFunction::Plated { .. } => Some(Plating::Plated),
            FileFunction::NonPlated { .. } => Some(Plating::NonPlated),
            _ => None,
        }
    }
}

/// `.FileFunction` 值或 layer_role 覆盖值不合法。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid file function {value:?}: {reason}")]
pub struct FileFunctionError {
    /// 原始值（`.FileFunction` 的字段以 "," 连接；覆盖值为原文）。
    pub value: String,
    /// 不合法的原因。
    pub reason: &'static str,
}

/// 映射到 [`FileFunction::Other`] 的规范函数名。
const OTHER_FUNCTIONS: [&str; 18] = [
    "Glue",
    "Carbonmask",
    "Goldmask",
    "Heatsinkmask",
    "Peelablemask",
    "Silvermask",
    "Tinmask",
    "Depthrout",
    "Vcut",
    "Viafill",
    "Pads",
    "Other",
    "Component",
    "Drillmap",
    "FabricationDrawing",
    "ArrayDrawing",
    "AssemblyDrawing",
    "Keep-out",
];

/// 解析 X2 `.FileFunction` 的字段（已按 "," 切分）。
///
/// 文法（区分大小写）：
/// - `Copper,L<n>,Top|Inr|Bot[,Plane|Signal|Mixed|Hatched]`，n ≥ 1；
/// - `Soldermask|Legend|Paste,Top|Bot[,<序号>]`；
/// - `Profile,P|NP`；
/// - `Plated|NonPlated,<from>,<to>,PTH|NPTH|Blind|Buried[,Drill|Rout|Route|Mixed]`，1 ≤ from ≤ to；规范写
///   Rout，KiCad 6 与 Eagle 9 写 Route；
/// - `Component,L<n>,Top|Bot`，n ≥ 1 → [`FileFunction::Component`]；不满足该文法的 Component
///   值按其余规范函数名处理（[`FileFunction::Other`]）；
/// - 其余规范函数名（Glue、AssemblyDrawing 等）→ [`FileFunction::Other`]，后续字段不检查。
///
/// 未知函数名、字段缺失或多余、序号为 0 或非数字、from > to 都返回错误。
pub fn parse_file_function(fields: &[&str]) -> Result<FileFunction, FileFunctionError> {
    parse_fields(fields).map_err(|reason| FileFunctionError {
        value: fields.join(","),
        reason,
    })
}

/// 解析 layer_role 覆盖值：X2 `.FileFunction` 以 ":" 代替 ","，如 "Copper:L1:Top"、
/// "Plated:1:2:PTH"。
pub fn parse_layer_role_override(value: &str) -> Result<FileFunction, FileFunctionError> {
    let fields: Vec<&str> = value.split(':').collect();
    parse_fields(&fields).map_err(|reason| FileFunctionError {
        value: value.to_owned(),
        reason,
    })
}

fn parse_fields(fields: &[&str]) -> Result<FileFunction, &'static str> {
    let Some((&name, rest)) = fields.split_first() else {
        return Err("missing function name");
    };
    match name {
        "Copper" => parse_copper(rest),
        "Soldermask" => parse_side(rest).map(|side| FileFunction::Soldermask { side }),
        "Legend" => parse_side(rest).map(|side| FileFunction::Legend { side }),
        "Paste" => parse_side(rest).map(|side| FileFunction::Paste { side }),
        "Profile" => match rest {
            ["P"] => Ok(FileFunction::Profile { plated: true }),
            ["NP"] => Ok(FileFunction::Profile { plated: false }),
            _ => Err("Profile takes exactly one field, P or NP"),
        },
        "Plated" => parse_span(rest).map(|(from, to)| FileFunction::Plated { from, to }),
        "NonPlated" => parse_span(rest).map(|(from, to)| FileFunction::NonPlated { from, to }),
        "Component" => Ok(parse_component(rest).unwrap_or(FileFunction::Other {
            name: "Component".to_owned(),
        })),
        _ if OTHER_FUNCTIONS.contains(&name) => Ok(FileFunction::Other {
            name: name.to_owned(),
        }),
        _ => Err("unknown function name"),
    }
}

/// `L<n>,Top|Inr|Bot[,类型]`。
fn parse_copper(rest: &[&str]) -> Result<FileFunction, &'static str> {
    let (layer, position, kind) = match rest {
        [layer, position] => (layer, position, None),
        [layer, position, kind] => (layer, position, Some(kind)),
        _ => return Err("Copper takes L<n>, Top|Inr|Bot and an optional type"),
    };
    let index = layer
        .strip_prefix('L')
        .and_then(positive_int)
        .ok_or("copper layer must be L<n> with n >= 1")?;
    let position = match *position {
        "Top" => CopperPosition::Top,
        "Inr" => CopperPosition::Inr,
        "Bot" => CopperPosition::Bot,
        _ => return Err("copper position must be Top, Inr or Bot"),
    };
    if let Some(kind) = kind {
        if !["Plane", "Signal", "Mixed", "Hatched"].contains(kind) {
            return Err("copper type must be Plane, Signal, Mixed or Hatched");
        }
    }
    Ok(FileFunction::Copper { index, position })
}

/// `L<n>,Top|Bot`；不满足时为 None。
fn parse_component(rest: &[&str]) -> Option<FileFunction> {
    let [layer, side] = rest else {
        return None;
    };
    let index = layer.strip_prefix('L').and_then(positive_int)?;
    let side = match *side {
        "Top" => LayerSide::Top,
        "Bot" => LayerSide::Bottom,
        _ => return None,
    };
    Some(FileFunction::Component { index, side })
}

/// `Top|Bot[,序号]`。
fn parse_side(rest: &[&str]) -> Result<LayerSide, &'static str> {
    let (side, index) = match rest {
        [side] => (side, None),
        [side, index] => (side, Some(index)),
        _ => return Err("expected Top or Bot and an optional index"),
    };
    if index.is_some_and(|i| positive_int(i).is_none()) {
        return Err("index must be an integer >= 1");
    }
    match *side {
        "Top" => Ok(LayerSide::Top),
        "Bot" => Ok(LayerSide::Bottom),
        _ => Err("side must be Top or Bot"),
    }
}

/// `<from>,<to>,PTH|NPTH|Blind|Buried[,Drill|Rout|Route|Mixed]`。
fn parse_span(rest: &[&str]) -> Result<(u32, u32), &'static str> {
    let (from, to, kind, label) = match rest {
        [from, to, kind] => (from, to, kind, None),
        [from, to, kind, label] => (from, to, kind, Some(label)),
        _ => return Err("drill span takes <from>, <to>, a hole type and an optional label"),
    };
    let (Some(from), Some(to)) = (positive_int(from), positive_int(to)) else {
        return Err("drill span layers must be integers >= 1");
    };
    if from > to {
        return Err("drill span from layer exceeds to layer");
    }
    if !["PTH", "NPTH", "Blind", "Buried"].contains(kind) {
        return Err("hole type must be PTH, NPTH, Blind or Buried");
    }
    if label.is_some_and(|l| !["Drill", "Rout", "Route", "Mixed"].contains(l)) {
        return Err("drill label must be Drill, Rout or Mixed");
    }
    Ok((from, to))
}

/// 只由 ASCII 数字组成且 ≥ 1 的 u32。
fn positive_int(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|&n| n >= 1)
}

/// 一个来源对层角色的声明。
///
/// detail 约定：X2 / XNC / gbrjob 来源为 `.FileFunction` 原文（逗号分隔），user_override 为
/// 覆盖值原文（冒号分隔），naming_rule 与 g04_metadata 为 `"<vendor>:<rule>"`（如 `kicad:F_Cu`、
/// `allegro:ETCH/TOP`），规则名是固定文本，不含文件头原文。weak 为 true 表示弱规则（例如含义因人而异的
/// 扩展名）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoleClaim {
    pub source: Source,
    pub role: LayerRole,
    pub copper_index: Option<u32>,
    pub plating: Option<Plating>,
    pub detail: String,
    pub span: Option<Span>,
    pub weak: bool,
}

/// 一层的识别结果。
///
/// source / detail / confidence 来自决定该角色的最高优先级来源；conflicted 表示各来源的
/// 声明不一致（详见诊断）；claims 保留全部来源的声明，按优先级排列。
///
/// 例外（板框回退，见 `copperlens_engine::identify::identify_layers_with_job`）：全板没有
/// Profile 层且 gbrjob 未声明 Size 时，唯一的 Altium GM1 层可被推断为 Profile；此时
/// source / detail / confidence 取自追加在 claims 末尾、优先级最低的回退声明（naming_rule、
/// confidence low、conflicted 为 true），不是 claims[0]，且 inferred 为 true。唯一的 GM<n>（n ≥ 2）层
/// 闭合并包住全部铜时同样提升（见 `copperlens_engine::outline_infer`），追加的声明来源为
/// geometry_evidence。没有任何声明的 DesignSpark Board Outline 文件闭合并包住全部可测的铜层时也同样
/// 提升：source / detail 取自文件名声明（naming_rule、`designspark:Board Outline`），其后另有一条
/// geometry_evidence 佐证。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayerIdentity {
    pub role: ResultValue<LayerRole>,
    pub copper_index: Option<u32>,
    pub plating: Option<Plating>,
    pub source: Option<Source>,
    pub detail: Option<String>,
    pub confidence: Confidence,
    pub conflicted: bool,
    /// true：角色由引擎在缺少板框时推断，不是任何来源的声明；用 layer_role 确认后为 false。
    pub inferred: bool,
    pub claims: Vec<RoleClaim>,
}

impl LayerIdentity {
    /// 由决定角色的来源原文重新解析出的 `.FileFunction`：X2 属性 / 注释、XNC 属性与 gbrjob 的
    /// detail 为逗号分隔原文，user_override 为冒号分隔原文；其他来源、没有 detail 或原文不合法时
    /// 为 None。
    pub fn file_function(&self) -> Option<FileFunction> {
        let detail = self.detail.as_deref()?;
        match self.source? {
            Source::X2Attribute | Source::X2Comment | Source::XncAttribute | Source::Gbrjob => {
                parse_file_function(&detail.split(',').collect::<Vec<_>>()).ok()
            }
            Source::UserOverride => parse_layer_role_override(detail).ok(),
            _ => None,
        }
    }
}
