//! GraphicsStream（有序对象流）与 Arc。所有者：TASK-009
//!
//! L2 图形数据（D1）：坐标为整数 nm；aperture、SR 步长与 LM / LR / LS 参数保留精确 Decimal；
//! 对象级位置只存 [`SrcPos`]（字节区间 + 行列），不在每个对象上复制 path 字符串。
//! SR 与 AB 在 L2 中嵌套保存、不展开（展开属于 L3）。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::aperture::{ApertureEntry, MacroTemplate};
use crate::attrs::{AttrSetId, AttrTable, FileAttribute};
use crate::decimal::{Decimal, LengthUnit};
use crate::nm::{Nm, Point};
use crate::result::ResultValue;
use crate::source::Span;

/// 对象在源文件中的位置：[byte_start, byte_end)，line / col 从 1 起。
///
/// 与 [`Span`] 相同但不含 path，需要输出诊断时用 [`SrcPos::to_span`] 补上文件 path。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SrcPos {
    pub byte_start: u64,
    pub byte_end: u64,
    pub line: u32,
    pub col: u32,
}

impl SrcPos {
    /// 补上文件 path，得到诊断用的 Span。
    pub fn to_span(&self, path: &str) -> Span {
        Span {
            path: path.to_owned(),
            byte_start: self.byte_start,
            byte_end: self.byte_end,
            line: self.line,
            col: self.col,
        }
    }
}

/// 对象极性（%LP）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Polarity {
    Dark,
    Clear,
}

/// 圆弧方向（G02 顺时针 / G03 逆时针）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ArcDir {
    Cw,
    Ccw,
}

/// 圆弧（nm）。
///
/// full_circle 只在 G75 且起点 == 终点时为 true（由 Gerber 解析器设置）；其他情况下起点与
/// 终点重合的圆弧不是整圆。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Arc {
    pub start: Point,
    pub end: Point,
    pub center: Point,
    pub dir: ArcDir,
    pub full_circle: bool,
}

/// 轴对齐包围盒，min 与 max 都包含在内（闭区间）。
///
/// 只做 i64 比较或 checked 运算：会溢出的方法返回 None，不回绕、不 panic。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct BBox {
    pub min: Point,
    pub max: Point,
}

impl BBox {
    /// 只含一个点的包围盒。
    pub fn from_point(p: Point) -> BBox {
        BBox { min: p, max: p }
    }

    /// 同时包含两者的最小包围盒。
    pub fn union(self, other: BBox) -> BBox {
        BBox {
            min: Point {
                x: self.min.x.min(other.min.x),
                y: self.min.y.min(other.min.y),
            },
            max: Point {
                x: self.max.x.max(other.max.x),
                y: self.max.y.max(other.max.y),
            },
        }
    }

    /// 两个包围盒是否相交；只共享一条边或一个角也算相交。
    pub fn intersects(self, other: BBox) -> bool {
        self.min.x <= other.max.x
            && other.min.x <= self.max.x
            && self.min.y <= other.max.y
            && other.min.y <= self.max.y
    }

    /// 点是否落在包围盒内（含边界）。
    pub fn contains(self, p: Point) -> bool {
        self.min.x <= p.x && p.x <= self.max.x && self.min.y <= p.y && p.y <= self.max.y
    }

    /// 宽度 max.x − min.x；超出 i64 时返回 None。
    pub fn width(self) -> Option<Nm> {
        self.max.x.checked_sub(self.min.x)
    }

    /// 高度 max.y − min.y；超出 i64 时返回 None。
    pub fn height(self) -> Option<Nm> {
        self.max.y.checked_sub(self.min.y)
    }
}

/// aperture 编号（D 码）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DCode(pub u32);

/// aperture 镜像（%LM）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mirror {
    None,
    X,
    Y,
    XY,
}

/// aperture 变换（%LM / %LR / %LS），作用于其后的 flash 与 draw（region 不应用，GS §4.9.1）。
///
/// rotation_deg 与 scale 保留文件中的精确 Decimal。Decimal 按表示比较，`%LS1.0*%` 解析出的
/// scale（mantissa 10、scale 1）与 [`ApertureTransform::IDENTITY`] 的 scale 不相等。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApertureTransform {
    pub mirror: Mirror,
    pub rotation_deg: Decimal,
    pub scale: Decimal,
}

impl ApertureTransform {
    /// 恒等变换：不镜像、旋转 0°、缩放 1。
    pub const IDENTITY: ApertureTransform = ApertureTransform {
        mirror: Mirror::None,
        rotation_deg: Decimal {
            mantissa: 0,
            scale: 0,
        },
        scale: Decimal {
            mantissa: 1,
            scale: 0,
        },
    };
}

/// 轮廓或路径中的一段，起点是上一段的终点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Segment {
    Line { to: Point },
    Arc(Arc),
}

/// region 的一条轮廓。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contour {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub pos: SrcPos,
}

/// region 的有效性（由解析器判定，填充规则另行处理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionValidity {
    Valid,
    /// 轮廓未闭合。
    Unclosed,
    /// 去重后不足 3 个顶点。
    Degenerate,
}

/// %SR 块：objects 在 X 方向重复 nx 次、Y 方向重复 ny 次。
///
/// 步长 I / J 保留文件单位下的精确 Decimal，副本偏移按 round(n × 步长) 只舍入一次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRepeat {
    pub nx: u32,
    pub ny: u32,
    pub step_x: Decimal,
    pub step_y: Decimal,
    pub objects: Vec<GraphicsObject>,
}

/// 图形对象的种类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectKind {
    /// D03。
    Flash { aperture: DCode, at: Point },
    /// D01 直线（G01）。
    Line {
        aperture: DCode,
        from: Point,
        to: Point,
    },
    /// D01 圆弧（G02 / G03）。
    ArcDraw { aperture: DCode, arc: Arc },
    /// G36 / G37 区域。
    Region {
        contours: Vec<Contour>,
        validity: RegionValidity,
    },
    /// 嵌套保存的 %SR 块。
    StepRepeat(StepRepeat),
}

/// 有序对象流中的一个对象。
///
/// transform 是对象生成时的 LM / LR / LS 状态，attrs 是当时的对象属性集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsObject {
    pub kind: ObjectKind,
    pub polarity: Polarity,
    pub transform: ApertureTransform,
    pub attrs: AttrSetId,
    pub pos: SrcPos,
}

/// 一个 Gerber 文件的图形内容：aperture 字典、宏模板与按文件顺序排列的对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsStream {
    pub unit: LengthUnit,
    pub apertures: BTreeMap<DCode, ApertureEntry>,
    pub macros: BTreeMap<String, MacroTemplate>,
    pub objects: Vec<GraphicsObject>,
}

/// Gerber FS 的零省略方式（L = 省略前导零，T = 省略尾随零）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ZeroOmission {
    Leading,
    Trailing,
}

/// Gerber FS 的坐标记法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Notation {
    Absolute,
    Incremental,
}

/// Gerber 坐标格式（%FS）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CoordFormat {
    pub zeros: ZeroOmission,
    pub notation: Notation,
    pub int_digits: u8,
    pub dec_digits: u8,
}

/// 图像极性（已弃用的 %IP）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImagePolarity {
    Positive,
    Negative,
}

/// 文件极性（X2 .FilePolarity）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FilePolarity {
    Positive,
    Negative,
}

/// 一个 aperture 被使用的次数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ApertureUse {
    pub flashes: u64,
    pub draws: u64,
}

/// Gerber 文件的对象统计。geometry 被阻断时仍按全文件扫描计数。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GerberStats {
    pub flashes: u64,
    pub lines: u64,
    pub arcs: u64,
    pub regions: u64,
    pub step_repeats: u64,
    pub aperture_use: BTreeMap<DCode, ApertureUse>,
    /// 圆弧起止半径之差的最大值（nm）。
    pub max_arc_deviation_nm: i64,
}

/// 文件头中的一条普通 G04 注释。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderComment {
    /// 删除 CR / LF、有损解码为 UTF-8 并去掉两端空白的文本，不为空。
    pub text: String,
    pub pos: SrcPos,
}

/// 第一条非空命令或扩展块之前的普通 G04 注释（不含 `#@!` 属性注释），供层识别使用。
///
/// 不实现 Serialize：文本可能含本机路径或人名（如 Allegro 的布局文件路径），不得进入任何输出。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GerberHeader {
    pub comments: Vec<HeaderComment>,
    /// 条数或某一条的长度超过读取上限：comments 不完整。
    pub truncated: bool,
}

/// 一个 Gerber 文件的 L2 结果。
///
/// geometry 为 Blocked 时整层几何不可用，下游跳过展开；file_attrs 与 stats 仍然有效。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GerberDoc {
    pub format: ResultValue<CoordFormat>,
    pub units: ResultValue<LengthUnit>,
    pub image_polarity: ResultValue<ImagePolarity>,
    pub file_polarity: Option<FilePolarity>,
    pub file_attrs: Vec<FileAttribute>,
    pub header: GerberHeader,
    pub attrs: AttrTable,
    pub geometry: ResultValue<GraphicsStream>,
    pub stats: GerberStats,
}
