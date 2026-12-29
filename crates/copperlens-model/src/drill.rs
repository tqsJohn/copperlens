//! 孔 / 刀具 / 槽孔 / PTH-NPTH 三值。所有者：TASK-009
//!
//! Excellon 文件的 L2 结果。格式（单位 / 零省略 / 位数）无法确定时，counts 仍是已知值，
//! hits、slots 与各 tool 的 diameter 为 Blocked（D4）。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::attrs::{Attribute, FileAttribute};
use crate::decimal::{Decimal, LengthUnit};
use crate::graphics::{Segment, SrcPos};
use crate::nm::{Nm, Point};
use crate::result::ResultValue;
use crate::source::{Provenance, Source};

/// 镀铜状态三值（PITFALLS E10）：无法确定时为 Unknown，不猜测。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Plating {
    Plated,
    NonPlated,
    Unknown,
}

impl Plating {
    /// JSON 中的字符串（与序列化结果相同）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Plating::Plated => "plated",
            Plating::NonPlated => "non_plated",
            Plating::Unknown => "unknown",
        }
    }
}

/// 钻孔功能：XNC `TA.AperFunction` 第三字段（ViaDrill / ComponentDrill）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DrillFunction {
    Via,
    Component,
}

impl DrillFunction {
    /// audit basis 中的字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            DrillFunction::Via => "via_drill",
            DrillFunction::Component => "component_drill",
        }
    }
}

/// Excellon 零省略模式（PITFALLS E2）。
///
/// 含义与 Gerber FS 相反，不能按字母对应：
/// - `Lz`（Excellon `LZ`）= 保留前导零、省略尾随零：数字串按整数位左对齐补零；
/// - `Tz`（Excellon `TZ`）= 保留尾随零、省略前导零：数字串按小数位右对齐；
/// - 而 Gerber FS 的 `L` 表示省略前导零（[`crate::graphics::ZeroOmission::Leading`]），
///   对应的是 Excellon 的 `TZ`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ZeroMode {
    Lz,
    Tz,
}

/// Excellon 坐标数字格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumberFormat {
    /// 坐标带小数点。
    Decimal,
    /// 无小数点的定长整数网格。
    Fixed {
        zeros: ZeroMode,
        int_digits: u8,
        dec_digits: u8,
    },
}

/// Excellon 格式：单位与数字格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExcellonFormat {
    pub unit: LengthUnit,
    pub number: NumberFormat,
}

/// 只作提示的格式线索（如旁路参数文件），不能决定 chosen。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatHint {
    pub source: Source,
    pub detail: String,
    pub unit: Option<LengthUnit>,
    pub zeros: Option<ZeroMode>,
    /// (整数位, 小数位)。
    pub digits: Option<(u8, u8)>,
}

/// tool 的镀铜状态及其来源；没有任何信息时 value 为 Unknown、source 为 None。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatingInfo {
    pub value: Plating,
    pub source: Option<Source>,
    pub detail: Option<String>,
}

/// 一把刀具。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub number: u32,
    /// 格式未定时为 Blocked。
    pub diameter: ResultValue<Nm>,
    /// 文件中的孔径原文（文件单位）。
    pub diameter_text: Option<Decimal>,
    pub plating: PlatingInfo,
    /// XNC `TA.AperFunction` 第三字段 ViaDrill / ComponentDrill；其余值或缺失为 None（不按孔径猜测）。
    pub function: Option<DrillFunction>,
    /// tool 定义时 XNC `TA.*` 字典的原值：名称带前导 "."，按名称排序，字段不做转义解码
    /// （undecodable 恒 false）；没有时为空。
    pub attrs: Vec<Attribute>,
    pub pos: SrcPos,
}

/// 一次钻孔。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DrillHit {
    pub tool: u32,
    pub at: Point,
    pub pos: SrcPos,
}

/// 槽孔路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotPath {
    /// G85 直线槽。
    Line { from: Point, to: Point },
    /// M15 … M16 路由。
    Route {
        start: Point,
        segments: Vec<Segment>,
    },
}

/// 一条槽孔。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrillSlot {
    pub tool: u32,
    pub path: SlotPath,
    pub pos: SrcPos,
}

/// 一把刀具的钻孔数与槽孔数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ToolCounts {
    pub hits: u64,
    pub slots: u64,
    /// slots 中的路由槽（M15 … M16）；其余为 G85 直线槽。
    pub routed_slots: u64,
}

/// 一个 Excellon 文件的 L2 结果。
///
/// 格式未定时 counts 仍为已知值，hits、slots 与 tool.diameter 为 Blocked；
/// counts_trusted 为 false 表示存在影响计数的未支持命令，或没有 M30（可能被截断）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrillDoc {
    pub format: ResultValue<ExcellonFormat>,
    pub format_provenance: Vec<Provenance>,
    pub tools: BTreeMap<u32, Tool>,
    pub hits: ResultValue<Vec<DrillHit>>,
    pub slots: ResultValue<Vec<DrillSlot>>,
    pub counts: BTreeMap<u32, ToolCounts>,
    pub counts_trusted: bool,
    pub file_attrs: Vec<FileAttribute>,
    pub hints: Vec<FormatHint>,
    /// 每个单位下成功解码的 X / Y 坐标数字串的最大小数位数：含小数点的串取小数点后位数，定长串取
    /// 格式的 dec_digits；全零串（值恰为 0）不计；体中 M71 / M72 切换单位后按切换后的单位记。只供
    /// diff 跨文件容差推导，不进入任何输出。
    pub coord_decimals: BTreeMap<LengthUnit, u8>,
}
