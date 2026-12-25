//! 钻孔 / 路由状态机（PITFALLS E5 / E9 / E11）：选刀、hit、R 重复码（按增量展开）、G85 槽孔、
//! G00 → M15 → G01 / G02 / G03 → M16 路由（XNC 的 A 半径取 ≤ 180° 的圆心，或方言 I / J 相对圆心）、
//! 图案 / 镜像等罕见命令，以及按 tool 的 hit / slot 计数（孔数先按每文件上限计费再保存孔位）。
//!
//! 格式未定时（format = None）仍完整执行以统计 counts，但不解码坐标、不构造 DrillHit / DrillSlot；
//! 不依赖格式的诊断（选刀、路由结构、罕见命令）在两种模式下相同。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_model::decimal::{parse_decimal, Decimal, DecimalError, LengthUnit};
use copperlens_model::diag::{Candidate, CommonCode, DiagCode, Diagnostic, ExcellonCode};
use copperlens_model::drill::{
    DrillHit, DrillSlot, ExcellonFormat, NumberFormat, SlotPath, ToolCounts,
};
use copperlens_model::graphics::{Arc, ArcDir, BBox, Segment, SrcPos};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::div_round_half_even;

use super::coord::{self, Axis, CoordError};
use super::header::Scan;
use super::holesize::Holesize;

/// 合理孔径的下限与上限（PITFALLS E6）：超出时告警，不自动换算。
const MIN_DIAMETER: Nm = Nm(50_000);
const MAX_DIAMETER: Nm = Nm(10_000_000);

/// 每个文件的孔数上限（原始孔 + R 展开）：先计费再保存孔位，越过上限后不再保存。
const HITS_PER_FILE_MAX: u64 = 2_000_000;

/// 一条可执行的语句及其位置（行内代码部分）。
#[derive(Debug, Clone)]
pub(super) struct Stmt<'a> {
    pub pos: SrcPos,
    pub kind: StmtKind<'a>,
}

/// 可能是孔而无法解析的行（`X1.0Y`、`G05X..Y..`、`R3.5X1.0` 等），由 `header` 的 `unknown` 推入。
pub(super) const UNPARSED_HOLE: &str = "X / Y / R";

/// 语句种类。
#[derive(Debug, Clone)]
pub(super) enum StmtKind<'a> {
    /// `T<n>C<d>…`：定义 tool；select 为 true 时同时选刀（无头文件开头与体中的内联定义）。
    ToolDef {
        number: u32,
        diameter: &'a [u8],
        select: bool,
    },
    /// `T<n>`：选刀；`T0` 为卸刀。
    ToolSelect(u32),
    /// 坐标行（可带 G00–G03、A / I / J、G85）。
    Coord(Coord<'a>),
    /// `G05` / `G81`：钻孔模式。
    Drill,
    /// `G90` / 头中的 `ICI,OFF`：绝对坐标。
    Absolute,
    /// `G91` / 头中的 `ICI,ON`：增量坐标。
    Incremental,
    /// `M15`：落刀，开始一条路由。
    RouteDown,
    /// `M16` / `M17`：抬刀，结束路由。
    RouteUp,
    /// 体中的 `M71` / `M72`。
    UnitSwitch(LengthUnit),
    /// `M30`。
    End,
    /// R<n>：按 X / Y 增量再钻 n 个孔（缺省轴为 0）。
    Repeat {
        count: u32,
        x: Option<&'a [u8]>,
        y: Option<&'a [u8]>,
    },
    /// M48 头中的 R（含体中再次进入的头）：不展开，孔数不可信。
    RepeatInHeader,
    /// 影响孔数且未实现的命令：M25 / M01 / M02 / M08 图案、M97 / M98 文字、格式不对的 R，以及可能是孔而无法
    /// 解析的行（[`UNPARSED_HOLE`]）。
    Untrusted(&'static str),
    /// 影响几何且未实现的命令：M70 / M80 / M90、非零 G93、钻孔固定循环。
    Unsupported(&'static str),
    /// M00：程序暂停（Allegro 用它分隔不换刀的孔组）。
    Pause,
    /// 无几何影响的命令：G93X0Y0、G40–G42、F / S、M45 / M47。
    NoOp,
    /// 无法识别。只有形如坐标的行进入语句序列（它可能移动了当前位置，其后的 R 不展开）。
    Unknown,
}

/// 路由中的运动方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Motion {
    /// G00：快速定位（抬刀）。
    Rapid,
    /// G01。
    Linear,
    /// G02。
    Cw,
    /// G03。
    Ccw,
}

/// 圆弧的半径或圆心。
#[derive(Debug, Clone, Copy)]
pub(super) enum Center<'a> {
    /// XNC 的 `A<半径>`：取扫角 ≤ 180° 的圆心。
    Radius(&'a [u8]),
    /// 方言 `I` / `J`：相对起点的圆心偏移。
    Offset {
        i: Option<&'a [u8]>,
        j: Option<&'a [u8]>,
    },
}

/// 一对可选的 X / Y 数字串。
pub(super) type Axes<'a> = (Option<&'a [u8]>, Option<&'a [u8]>);

/// 一行坐标。
#[derive(Debug, Clone, Default)]
pub(super) struct Coord<'a> {
    pub motion: Option<Motion>,
    pub x: Option<&'a [u8]>,
    pub y: Option<&'a [u8]>,
    pub center: Option<Center<'a>>,
    /// `G85` 之后的槽孔终点坐标。
    pub slot_end: Option<Axes<'a>>,
}

impl<'a> Coord<'a> {
    /// 行中的全部数字串（X、Y、A / I / J、G85 终点），供位数统计。
    pub(super) fn numbers(&self) -> Vec<&'a [u8]> {
        let mut out: Vec<&'a [u8]> = [self.x, self.y].into_iter().flatten().collect();
        match self.center {
            Some(Center::Radius(r)) => out.push(r),
            Some(Center::Offset { i, j }) => out.extend([i, j].into_iter().flatten()),
            None => {}
        }
        if let Some((x, y)) = self.slot_end {
            out.extend([x, y].into_iter().flatten());
        }
        out
    }
}

/// 一个字：大写字母 + 紧随的数值字符（数字、符号、小数点），值可以为空。
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    letter: u8,
    value: &'a [u8],
}

/// 把一行代码切成字；出现字母与数值字符以外的字符时返回 None。字之间可以有空白。
fn words(code: &[u8]) -> Option<Vec<Word<'_>>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < code.len() {
        let letter = code[i];
        if letter.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if !letter.is_ascii_uppercase() {
            return None;
        }
        let start = i + 1;
        let len = code[start..]
            .iter()
            .take_while(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.'))
            .count();
        out.push(Word {
            letter,
            value: &code[start..start + len],
        });
        i = start + len;
    }
    Some(out)
}

/// 1–9 位纯数字的整数值。
fn integer(value: &[u8]) -> Option<u32> {
    if value.is_empty() || value.len() > 9 || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0u32, |acc, &b| acc * 10 + u32::from(b - b'0')),
    )
}

/// 数值为 0（`0`、`00`、`0.0`、`-0` 等）。
fn is_zero(value: &[u8]) -> bool {
    value.iter().any(u8::is_ascii_digit)
        && value.iter().all(|b| matches!(b, b'0' | b'.' | b'+' | b'-'))
}

/// 解析一行体代码（`%`、`M48`、`M95` 与头命令由扫描器先处理）。
pub(super) fn parse_stmt(code: &[u8]) -> StmtKind<'_> {
    // 逗号后为任意文本的命令：M45 / M47 操作员消息、M97 / M98 文字
    for (prefix, kind) in [
        (&b"M45,"[..], StmtKind::NoOp),
        (b"M47,", StmtKind::NoOp),
        (b"M97,", StmtKind::Untrusted("M97")),
        (b"M98,", StmtKind::Untrusted("M98")),
    ] {
        if code.starts_with(prefix) {
            return kind;
        }
    }
    let Some(words) = words(code) else {
        return StmtKind::Unknown;
    };
    let Some((first, rest)) = words.split_first() else {
        return StmtKind::Unknown;
    };
    match first.letter {
        b'T' => tool(first.value, rest),
        b'M' => m_code(first.value, rest),
        b'G' => g_code(first.value, rest),
        b'X' | b'Y' => coord(None, &words),
        b'R' if only(rest, b"XY") => match integer(first.value) {
            Some(count) => repeat(count, rest),
            None => StmtKind::Unknown,
        },
        b'F' | b'S' if only(&words, b"FS") => StmtKind::NoOp,
        _ => StmtKind::Unknown,
    }
}

/// 所有字的字母都在 letters 中。
fn only(words: &[Word<'_>], letters: &[u8]) -> bool {
    words.iter().all(|w| letters.contains(&w.letter))
}

/// `R<n>[X<dx>][Y<dy>]`：每个轴至多一次且值非空，否则为格式不对的 R。
fn repeat<'a>(count: u32, rest: &[Word<'a>]) -> StmtKind<'a> {
    let (mut x, mut y) = (None, None);
    for w in rest {
        let axis = if w.letter == b'X' { &mut x } else { &mut y };
        if axis.is_some() || w.value.is_empty() {
            return StmtKind::Untrusted("R");
        }
        *axis = Some(w.value);
    }
    StmtKind::Repeat { count, x, y }
}

fn tool<'a>(value: &[u8], rest: &[Word<'a>]) -> StmtKind<'a> {
    let Some(number) = integer(value) else {
        return StmtKind::Unknown;
    };
    let mut diameter = None;
    for w in rest {
        match w.letter {
            b'C' if diameter.is_none() && !w.value.is_empty() => diameter = Some(w.value),
            // 进给、转速、退刀、最大孔数、深度：不影响几何
            b'F' | b'S' | b'B' | b'H' | b'Z' => {}
            _ => return StmtKind::Unknown,
        }
    }
    match diameter {
        Some(diameter) if number != 0 => StmtKind::ToolDef {
            number,
            diameter,
            select: true,
        },
        Some(_) => StmtKind::Unknown,
        None => StmtKind::ToolSelect(number),
    }
}

fn m_code<'a>(value: &[u8], rest: &[Word<'a>]) -> StmtKind<'a> {
    let Some(n) = integer(value) else {
        return StmtKind::Unknown;
    };
    let kind = match n {
        0 => StmtKind::Pause,
        45 | 47 => StmtKind::NoOp,
        1 => StmtKind::Untrusted("M01"),
        2 => StmtKind::Untrusted("M02"),
        8 => StmtKind::Untrusted("M08"),
        25 => StmtKind::Untrusted("M25"),
        97 => StmtKind::Untrusted("M97"),
        98 => StmtKind::Untrusted("M98"),
        15 => StmtKind::RouteDown,
        16 | 17 => StmtKind::RouteUp,
        30 => StmtKind::End,
        70 => StmtKind::Unsupported("M70"),
        80 => StmtKind::Unsupported("M80"),
        90 => StmtKind::Unsupported("M90"),
        71 => StmtKind::UnitSwitch(LengthUnit::Mm),
        72 => StmtKind::UnitSwitch(LengthUnit::Inch),
        _ => return StmtKind::Unknown,
    };
    // M02 之后可带图案偏移坐标；其余 M 码独占一行
    if rest.is_empty() || (n == 2 && only(rest, b"XY")) {
        kind
    } else {
        StmtKind::Unknown
    }
}

fn g_code<'a>(value: &[u8], rest: &[Word<'a>]) -> StmtKind<'a> {
    let Some(n) = integer(value) else {
        return StmtKind::Unknown;
    };
    let alone = |kind: StmtKind<'a>| {
        if only(rest, b"FS") {
            kind
        } else {
            StmtKind::Unknown
        }
    };
    match n {
        0 => coord(Some(Motion::Rapid), rest),
        1 => coord(Some(Motion::Linear), rest),
        2 => coord(Some(Motion::Cw), rest),
        3 => coord(Some(Motion::Ccw), rest),
        5 | 81 => alone(StmtKind::Drill),
        90 => alone(StmtKind::Absolute),
        91 => alone(StmtKind::Incremental),
        40..=42 => alone(StmtKind::NoOp),
        // G93X0Y0（Siemens）无几何影响；其他零点设置会平移坐标，未实现
        93 if !rest.is_empty()
            && rest
                .iter()
                .all(|w| matches!(w.letter, b'X' | b'Y') && is_zero(w.value)) =>
        {
            StmtKind::NoOp
        }
        93 => StmtKind::Unsupported("G93"),
        32 => StmtKind::Unsupported("G32"),
        33 => StmtKind::Unsupported("G33"),
        82 => StmtKind::Unsupported("G82"),
        83 => StmtKind::Unsupported("G83"),
        84 => StmtKind::Unsupported("G84"),
        87 => StmtKind::Unsupported("G87"),
        _ => StmtKind::Unknown,
    }
}

/// 坐标行：`[X][Y][A | I J][G85 [X][Y]]`，F / S 可出现在任意位置并被忽略。
fn coord<'a>(motion: Option<Motion>, words: &[Word<'a>]) -> StmtKind<'a> {
    let mut c = Coord {
        motion,
        ..Coord::default()
    };
    let mut slot: Option<Axes<'a>> = None;
    for w in words {
        let v = w.value;
        if matches!(w.letter, b'F' | b'S') {
            continue;
        }
        if w.letter == b'G' && integer(v) == Some(85) && motion.is_none() && slot.is_none() {
            slot = Some((None, None));
            continue;
        }
        if v.is_empty() {
            return StmtKind::Unknown;
        }
        let accepted = match (&mut slot, w.letter) {
            (Some((x @ None, None)), b'X') => {
                *x = Some(v);
                true
            }
            (Some((_, y @ None)), b'Y') => {
                *y = Some(v);
                true
            }
            (Some(_), _) => false,
            (None, b'X') if c.x.is_none() && c.y.is_none() && c.center.is_none() => {
                c.x = Some(v);
                true
            }
            (None, b'Y') if c.y.is_none() && c.center.is_none() => {
                c.y = Some(v);
                true
            }
            (None, b'A') if c.center.is_none() => {
                c.center = Some(Center::Radius(v));
                true
            }
            (None, b'I') if c.center.is_none() => {
                c.center = Some(Center::Offset {
                    i: Some(v),
                    j: None,
                });
                true
            }
            (None, b'J') => match &mut c.center {
                None => {
                    c.center = Some(Center::Offset {
                        i: None,
                        j: Some(v),
                    });
                    true
                }
                Some(Center::Offset { j: j @ None, .. }) => {
                    *j = Some(v);
                    true
                }
                Some(_) => false,
            },
            _ => false,
        };
        if !accepted {
            return StmtKind::Unknown;
        }
    }
    if let Some((None, None)) = slot {
        // G85 之后没有终点
        return StmtKind::Unknown;
    }
    c.slot_end = slot;
    StmtKind::Coord(c)
}

/// 执行结果。
#[derive(Debug, Default)]
pub(super) struct Exec {
    /// 定义过或选用过的 tool。
    pub tools: BTreeMap<u32, ToolEntry>,
    pub hits: Vec<DrillHit>,
    pub slots: Vec<DrillSlot>,
    pub counts: BTreeMap<u32, ToolCounts>,
    pub counts_trusted: bool,
    pub diags: Vec<Diagnostic>,
    /// 每个单位下成功解码的非零 X / Y 坐标数字串的最大小数位数（见 `DrillDoc::coord_decimals`）。
    pub coord_decimals: BTreeMap<LengthUnit, u8>,
    /// 按 M00 懒分段的孔数（空段不计；M00 之后第一个孔开新段）。
    pub sections: Vec<u64>,
}

/// 执行中记录的一把 tool。
#[derive(Debug, Clone)]
pub(super) struct ToolEntry {
    /// 最后一次 C 定义的孔径原文（文件单位）与解析结果；没有 C 定义时为 None。
    pub definition: Option<(String, Result<Decimal, DecimalError>)>,
    /// 没有 C 定义时 Holesize 注释给出的孔径（D-2 / D-3）：Holesize 序号与换成 Excellon 长度单位的值
    /// （见 `Holesize::length`）。它不是 C 原文，不进入 diameter_text 与 C 值的诊断文字。
    pub holesize: Option<(u32, Decimal, LengthUnit)>,
    /// C 定义时的单位（孔径按它换算；格式未定时为 None）。
    pub unit: Option<LengthUnit>,
    /// 换算后的孔径：只在格式已定且换算成功时为 Some。
    pub diameter: Option<Nm>,
    /// 最后一次定义的位置；从未定义时为第一次选用的位置。
    pub pos: SrcPos,
}

impl Exec {
    /// 全部孔位与槽孔路径顶点的包围盒。
    pub(super) fn bbox(&self) -> Option<BBox> {
        let mut points = self
            .hits
            .iter()
            .map(|h| h.at)
            .chain(self.slots.iter().flat_map(slot_points));
        let first = points.next()?;
        Some(points.fold(BBox::from_point(first), |b, p| b.union(BBox::from_point(p))))
    }

    /// 已换算孔径的最小值与最大值。
    pub(super) fn diameter_range(&self) -> Option<(Nm, Nm)> {
        let mut diameters = self.tools.values().filter_map(|t| t.diameter);
        let first = diameters.next()?;
        Some(diameters.fold((first, first), |(lo, hi), d| (lo.min(d), hi.max(d))))
    }
}

/// 槽孔路径的顶点（起点与各段终点）。
fn slot_points(slot: &DrillSlot) -> Vec<Point> {
    match &slot.path {
        SlotPath::Line { from, to } => vec![*from, *to],
        SlotPath::Route { start, segments } => std::iter::once(*start)
            .chain(segments.iter().map(|s| match s {
                Segment::Line { to } => *to,
                Segment::Arc(arc) => arc.end,
            }))
            .collect(),
    }
}

/// 按格式执行全部语句；format 为 None 时只统计、不解码。Holesize 注释随扫描结果一起进入执行。
pub(super) fn execute(scan: &Scan<'_>, format: Option<ExcellonFormat>, path: &str) -> Exec {
    let mut machine = Machine::new(path, format, scan);
    for stmt in &scan.stmts {
        machine.step(stmt);
    }
    machine.finish()
}

/// 一条进行中的路由（M15 之后、M16 之前）。
struct Route {
    start: Option<Point>,
    segments: Vec<Segment>,
    /// 落刀后的移动次数（与格式无关）。
    moves: u32,
    /// 几何已无法完整表示（已出 slot_unsupported）。
    broken: bool,
    pos: SrcPos,
    tool: Option<u32>,
}

/// 最近一次落刀的几何（R 重复码只在上一次是钻孔时展开）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    None,
    Hit,
    Slot,
    Route,
    /// 不钻孔的行：钻孔模式下带 A / I / J 的行（按不支持的槽处理，带坐标时位置已经移动）与无法解析的
    /// 坐标行（可能移动了位置）。当前位置不再是最后一个孔。
    Undrilled,
}

/// 去重后的诊断：同一 (code, 类别) 只出一条，位置取第一次出现，message 附出现次数。
type Notes = BTreeMap<(DiagCode, &'static str), (SrcPos, String, u32)>;

struct Machine<'p> {
    path: &'p str,
    /// 扫描到的 Holesize 注释（D-2：带 T 前缀的给出该 tool 的孔径）。
    holesizes: &'p [(Holesize, SrcPos)],
    /// M00 分段归属的 tool（D-3，第 i 段的孔属于 assigned[i]）；没有归属时为空。
    assigned: &'p [u32],
    /// 分段归属的守卫不成立时的候选，附在 excellon_tool_change_missing 上。
    section_candidate: Option<&'p Candidate>,
    /// M00 之后尚未出现孔：下一个孔开新段。
    paused: bool,
    number: Option<NumberFormat>,
    unit: Option<LengthUnit>,
    incremental: bool,
    /// G00–G03 之后、G05 之前。
    route_mode: bool,
    /// 最近的运动 G 码是 G00。
    rapid: bool,
    /// 最近的 G01 / G02 / G03（M15 之后的裸坐标沿用它）。
    cut: Motion,
    route: Option<Route>,
    x: Axis,
    y: Axis,
    tool: Option<u32>,
    last: Last,
    /// 已计费的孔数（含 R 展开，与格式无关）。
    holes: u64,
    /// 已越过 HITS_PER_FILE_MAX：此后不再保存孔位。
    over_budget: bool,
    out: Exec,
    /// excellon_tool_change_missing 在 out.diags 中的下标。
    missing_tool: Option<usize>,
    notes: Notes,
}

impl<'p> Machine<'p> {
    fn new(path: &'p str, format: Option<ExcellonFormat>, scan: &'p Scan<'_>) -> Self {
        Machine {
            path,
            holesizes: &scan.holesizes,
            assigned: &scan.sections,
            section_candidate: scan.section_candidate.as_ref(),
            paused: false,
            number: format.map(|f| f.number),
            unit: format.map(|f| f.unit),
            incremental: false,
            route_mode: false,
            rapid: false,
            cut: Motion::Linear,
            route: None,
            x: Axis::ORIGIN,
            y: Axis::ORIGIN,
            tool: None,
            last: Last::None,
            holes: 0,
            over_budget: false,
            out: Exec {
                counts_trusted: true,
                ..Exec::default()
            },
            missing_tool: None,
            notes: Notes::new(),
        }
    }

    /// 解码所需的数字格式与当前单位；格式未定时为 None。
    fn grid(&self) -> Option<(NumberFormat, LengthUnit)> {
        Some((self.number?, self.unit?))
    }

    fn step(&mut self, stmt: &Stmt<'_>) {
        let pos = stmt.pos;
        match &stmt.kind {
            StmtKind::ToolDef {
                number,
                diameter,
                select,
            } => {
                self.define(*number, diameter, pos);
                if *select {
                    self.select(*number, pos);
                }
            }
            StmtKind::ToolSelect(number) => self.select(*number, pos),
            StmtKind::Coord(c) => self.coord(c, pos),
            StmtKind::Drill => {
                self.abandon_route();
                self.route_mode = false;
            }
            StmtKind::Absolute => self.incremental = false,
            StmtKind::Incremental => self.incremental = true,
            StmtKind::RouteDown => self.route_down(pos),
            StmtKind::RouteUp => self.route_up(pos),
            StmtKind::UnitSwitch(unit) => self.unit_switch(*unit, pos),
            StmtKind::End => self.abandon_route(),
            StmtKind::Pause => self.paused = true,
            StmtKind::Repeat { count, x, y } => self.repeat(*count, *x, *y, pos),
            StmtKind::RepeatInHeader => self.note(
                ExcellonCode::HitCountUntrusted.into(),
                "R inside the M48 header",
                pos,
                "R inside the M48 header is not expanded; hole counts are not trusted and hit positions are withheld".to_owned(),
            ),
            StmtKind::Untrusted(what) => {
                let kind = match *what {
                    "M97" | "M98" => "text",
                    "R" => "malformed repeat code",
                    UNPARSED_HOLE => "a coordinate or repeat line that cannot be parsed",
                    _ => "pattern",
                };
                self.note(
                    ExcellonCode::HitCountUntrusted.into(),
                    what,
                    pos,
                    format!("{what} ({kind}) is not supported; hole counts are not trusted and hit positions are withheld"),
                );
            }
            StmtKind::Unsupported(what) => self.note(
                ExcellonCode::UnsupportedCommand.into(),
                what,
                pos,
                format!("{what} (mirror, axis swap, zero set or canned cycle) is not supported; hit and slot positions are withheld"),
            ),
            StmtKind::Unknown => self.last = Last::Undrilled,
            StmtKind::NoOp => {}
        }
    }

    fn define(&mut self, number: u32, text: &[u8], pos: SrcPos) {
        let raw = String::from_utf8_lossy(text).into_owned();
        let parsed = parse_decimal(&raw);
        if let Some((old, old_parsed)) = self
            .out
            .tools
            .get(&number)
            .and_then(|t| t.definition.as_ref())
        {
            let same = matches!((old_parsed, &parsed), (Ok(a), Ok(b)) if same_value(*a, *b));
            if !same {
                let message = format!(
                    "T{number} is redefined (C{old} then C{raw}); the last definition is used"
                );
                self.out.diags.push(
                    Diagnostic::new(ExcellonCode::ToolRedefined, message)
                        .with_span(pos.to_span(self.path)),
                );
            }
        }
        self.out.tools.insert(
            number,
            ToolEntry {
                definition: Some((raw, parsed)),
                holesize: None,
                unit: self.unit,
                diameter: None,
                pos,
            },
        );
        self.out.counts.entry(number).or_default();
    }

    fn select(&mut self, number: u32, pos: SrcPos) {
        self.abandon_route();
        if number == 0 {
            self.tool = None;
            return;
        }
        self.tool = Some(number);
        let unit = self.unit;
        self.out.tools.entry(number).or_insert(ToolEntry {
            definition: None,
            holesize: None,
            unit,
            diameter: None,
            pos,
        });
        self.out.counts.entry(number).or_default();
    }

    fn coord(&mut self, c: &Coord<'_>, pos: SrcPos) {
        let has_axes = c.x.is_some() || c.y.is_some();
        let from_axes = (self.x, self.y);
        let from = self.point();
        let target = if has_axes {
            self.apply_axes(c.x, c.y, pos)
        } else {
            from
        };
        if c.motion.is_some() {
            self.last = Last::Route;
        }
        match c.motion {
            Some(Motion::Rapid) => {
                self.route_mode = true;
                self.rapid = true;
                if c.center.is_some() {
                    self.slot_note(pos, "A / I / J on a G00 move");
                }
                if has_axes && self.route.is_some() {
                    self.break_route(pos, "G00 rapid move while the tool is down (after M15)");
                }
            }
            Some(motion) => {
                self.route_mode = true;
                self.rapid = false;
                self.cut = motion;
                if has_axes {
                    if self.route.is_some() {
                        self.segment(motion, (from, target), from_axes, c.center, pos);
                    } else {
                        self.slot_note(pos, "G01 / G02 / G03 move outside M15 / M16");
                    }
                }
            }
            None => {
                if let Some((end_x, end_y)) = c.slot_end {
                    if self.route.is_some() {
                        self.break_route(pos, "G85 slot while the tool is down (after M15)");
                    } else {
                        self.g85(target, end_x, end_y, pos);
                    }
                } else if !has_axes {
                    // 只有 A / I / J：不是一次移动
                    if c.center.is_some() {
                        self.slot_note(pos, "A / I / J without coordinates");
                    }
                } else if self.route.is_some() {
                    // M15 之后的裸坐标沿用上一个 G01 / G02 / G03（Siemens 写法）
                    self.segment(self.cut, (from, target), from_axes, c.center, pos);
                } else if self.route_mode {
                    if !self.rapid {
                        self.slot_note(pos, "G01 / G02 / G03 move outside M15 / M16");
                    } else if c.center.is_some() {
                        self.slot_note(pos, "A / I / J on a G00 move");
                    }
                } else if c.center.is_some() {
                    // 位置已经移动却没有钻孔：其后的 R 不能从这里展开
                    self.last = Last::Undrilled;
                    self.slot_note(pos, "A / I / J on a drill hit");
                } else {
                    self.hit(target, pos);
                }
            }
        }
    }

    /// 应用本行的 X / Y（绝对替换或在文件网格上累加），返回新位置；格式未定或出错时为 None。
    fn apply_axes(&mut self, x: Option<&[u8]>, y: Option<&[u8]>, pos: SrcPos) -> Option<Point> {
        let (number, unit) = self.grid()?;
        let mut valid = true;
        for (text, is_x) in [(x, true), (y, false)] {
            let Some(text) = text else {
                continue;
            };
            let Some(value) = self.decode_value(text, number, pos) else {
                valid = false;
                continue;
            };
            self.record_decimals(text, value, unit);
            let incremental = self.incremental;
            let axis = if is_x { &mut self.x } else { &mut self.y };
            let result = if incremental {
                axis.add(value)
            } else {
                axis.set(value);
                Ok(())
            };
            if let Err(e) = result {
                valid = false;
                self.decimal_note(e, text, pos);
            }
        }
        // 某个轴解码失败时不给出位置（诊断已阻断孔位与槽孔）
        if !valid {
            return None;
        }
        match (self.x.nm(unit), self.y.nm(unit)) {
            (Ok(x), Ok(y)) => Some(Point { x, y }),
            (Err(e), _) | (_, Err(e)) => {
                self.decimal_note(e, b"", pos);
                None
            }
        }
    }

    /// 记录成功解码的非零坐标数字串的小数位数（见 `Exec::coord_decimals`）。
    fn record_decimals(&mut self, text: &[u8], value: Decimal, unit: LengthUnit) {
        if coord::shape(text) != coord::Shape::Zero {
            // scale ≤ decimal::MAX_DIGITS，转换不会失败；u8::MAX 兜底只会让 diff 容差溢出而被阻断
            let s = u8::try_from(value.scale).unwrap_or(u8::MAX);
            self.out
                .coord_decimals
                .entry(unit)
                .and_modify(|d| *d = (*d).max(s))
                .or_insert(s);
        }
    }

    /// 当前位置（不出诊断）；格式未定或无法换算时为 None。
    fn point(&self) -> Option<Point> {
        let (_, unit) = self.grid()?;
        Some(Point {
            x: self.x.nm(unit).ok()?,
            y: self.y.nm(unit).ok()?,
        })
    }

    /// 解码一个数字串；失败时出坐标诊断并返回 None。
    fn decode_value(&mut self, text: &[u8], number: NumberFormat, pos: SrcPos) -> Option<Decimal> {
        match coord::decode(text, number) {
            Ok(value) => Some(value),
            Err(CoordError::TooManyDigits { len, int, dec }) => {
                let message = format!(
                    "coordinate {} has {len} digits, more than the {int}:{dec} format allows",
                    String::from_utf8_lossy(text)
                );
                self.note(
                    ExcellonCode::CoordinateInvalid.into(),
                    "digits",
                    pos,
                    message,
                );
                None
            }
            Err(CoordError::NoFixedFormat) => {
                let message = format!(
                    "coordinate {} has no decimal point but no zero mode and digits are known",
                    String::from_utf8_lossy(text)
                );
                self.note(
                    ExcellonCode::CoordinateInvalid.into(),
                    "format",
                    pos,
                    message,
                );
                None
            }
            Err(CoordError::Decimal(e)) => {
                self.decimal_note(e, text, pos);
                None
            }
        }
    }

    /// 十进制解析 / 换算错误（TASK-005 的映射）：孔位与槽孔被阻断。text 为空表示换算位置时出错。
    fn decimal_note(&mut self, e: DecimalError, text: &[u8], pos: SrcPos) {
        let message = if text.is_empty() {
            format!("position cannot be converted to nm: {e}")
        } else {
            format!(
                "coordinate {} cannot be decoded: {e}",
                String::from_utf8_lossy(text)
            )
        };
        self.note(decimal_code(e), "coordinate", pos, message);
    }

    fn hit(&mut self, at: Option<Point>, pos: SrcPos) {
        self.last = Last::Hit;
        let store = self.charge(1, pos);
        let section = self.section_hole(1);
        let Some(tool) = self.hole_tool(section) else {
            self.tool_missing(pos, false);
            return;
        };
        self.out.counts.entry(tool).or_default().hits += 1;
        if let (Some(at), true) = (at, store) {
            self.out.hits.push(DrillHit { tool, at, pos });
        }
    }

    /// 记入当前 M00 懒分段（空段不计：M00 之后的第一个孔才开新段），返回段下标。没有选刀的孔也计入。
    fn section_hole(&mut self, n: u64) -> usize {
        if self.out.sections.is_empty() || self.paused {
            self.out.sections.push(0);
            self.paused = false;
        }
        if let Some(count) = self.out.sections.last_mut() {
            *count = count.saturating_add(n);
        }
        self.out.sections.len() - 1
    }

    /// 孔所属的 tool：当前选用的 tool，否则为该 M00 分段归属的 tool（只有文件完全不选刀时才有归属）。
    fn hole_tool(&self, section: usize) -> Option<u32> {
        self.tool.or_else(|| self.assigned.get(section).copied())
    }

    /// 孔数上限计费（在保存任何孔位之前）：返回这一批 n 个孔是否可以保存。越过上限的那一批及其后的
    /// 孔都不保存，只出一条 excellon_hit_budget_exceeded；孔数仍照常精确统计。
    fn charge(&mut self, n: u64, pos: SrcPos) -> bool {
        let total = self.holes.checked_add(n);
        self.holes = total.unwrap_or(u64::MAX);
        let store = !self.over_budget && total.is_some_and(|t| t <= HITS_PER_FILE_MAX);
        if !store && !self.over_budget {
            self.over_budget = true;
            self.note(
                ExcellonCode::HitBudgetExceeded.into(),
                "budget",
                pos,
                format!(
                    "the file produces more than {HITS_PER_FILE_MAX} holes (including R repeats); \
                     positions beyond the limit are not stored, so hits are withheld; hole counts \
                     stay exact"
                ),
            );
        }
        store
    }

    /// `R<n>`：从当前位置起按 (dx, dy) 在文件网格上再钻 n 个孔（G90 下同样是增量，缺省轴为 0，换刀不
    /// 重置位置）；展开的孔属于当前 tool、共用 R 行的位置，之后的当前位置是最后一个展开的孔。孔数与格式
    /// 无关；R0、没有 X / Y、尚无孔、槽孔或路由之后、不钻孔的行（`Last::Undrilled`）之后的 R 不展开，
    /// 孔数不可信。
    fn repeat(&mut self, count: u32, x: Option<&[u8]>, y: Option<&[u8]>, pos: SrcPos) {
        let untrusted: Option<(&'static str, &str)> = if count == 0 {
            Some(("R0", "R0 repeats no hole"))
        } else if x.is_none() && y.is_none() {
            Some(("R without X / Y", "R without an X or Y increment"))
        } else if self.route_mode
            || self.route.is_some()
            || matches!(self.last, Last::Slot | Last::Route)
        {
            Some((
                "R after a slot or route",
                "R after a G85 slot or a route (G00–G03 / M15) is not expanded",
            ))
        } else if self.last == Last::Undrilled {
            Some((
                "R after an undrilled line",
                "R after a line that is not drilled as a hole (A / I / J in drill mode or an \
                 unparsed coordinate line) is not expanded",
            ))
        } else if self.last == Last::None {
            Some((
                "R before any hole",
                "R before any hole has been drilled has no start position",
            ))
        } else {
            None
        };
        if let Some((key, reason)) = untrusted {
            self.note(
                ExcellonCode::HitCountUntrusted.into(),
                key,
                pos,
                format!("{reason}; hole counts are not trusted and hit positions are withheld"),
            );
            return;
        }
        let n = u64::from(count);
        let store = self.charge(n, pos);
        let section = self.section_hole(n);
        let tool = self.hole_tool(section);
        match tool {
            Some(tool) => {
                let counts = self.out.counts.entry(tool).or_default();
                counts.hits = counts.hits.saturating_add(n);
            }
            None => self.tool_missing(pos, false),
        }
        self.last = Last::Hit;
        let Some((number, unit)) = self.grid() else {
            return;
        };
        let mut deltas = Vec::with_capacity(2);
        for (text, is_x) in [(x, true), (y, false)] {
            let Some(text) = text else {
                continue;
            };
            let value = self.decode_value(text, number, pos);
            let Some(value) = value else {
                return;
            };
            self.record_decimals(text, value, unit);
            deltas.push((text, is_x, value));
        }
        match tool {
            Some(tool) if store => {
                for _ in 0..count {
                    for &(text, is_x, delta) in &deltas {
                        let axis = if is_x { &mut self.x } else { &mut self.y };
                        if let Err(e) = axis.add(delta) {
                            self.decimal_note(e, text, pos);
                            return;
                        }
                    }
                    match (self.x.nm(unit), self.y.nm(unit)) {
                        (Ok(x), Ok(y)) => self.out.hits.push(DrillHit {
                            tool,
                            at: Point { x, y },
                            pos,
                        }),
                        (Err(e), _) | (_, Err(e)) => {
                            self.decimal_note(e, b"", pos);
                            return;
                        }
                    }
                }
            }
            // 不保存孔位：一次跳到最后一个孔
            _ => {
                for &(text, is_x, delta) in &deltas {
                    let axis = if is_x { &mut self.x } else { &mut self.y };
                    let moved = delta
                        .checked_mul_int(i64::from(count))
                        .ok_or(DecimalError::Overflow)
                        .and_then(|total| axis.add(total));
                    if let Err(e) = moved {
                        self.decimal_note(e, text, pos);
                    }
                }
            }
        }
    }

    /// `X..Y..G85X..Y..`：从本行起点到 G85 之后的终点的直线槽（终点在增量模式下相对起点）。
    fn g85(
        &mut self,
        from: Option<Point>,
        end_x: Option<&[u8]>,
        end_y: Option<&[u8]>,
        pos: SrcPos,
    ) {
        self.last = Last::Slot;
        let to = self.apply_axes(end_x, end_y, pos);
        let Some(tool) = self.tool else {
            self.tool_missing(pos, true);
            return;
        };
        self.out.counts.entry(tool).or_default().slots += 1;
        if let (Some(from), Some(to)) = (from, to) {
            self.out.slots.push(DrillSlot {
                tool,
                path: SlotPath::Line { from, to },
                pos,
            });
        }
    }

    fn route_down(&mut self, pos: SrcPos) {
        self.route_mode = true;
        self.last = Last::Route;
        if self.route.is_none() {
            self.route = Some(Route {
                start: self.point(),
                segments: Vec::new(),
                moves: 0,
                broken: false,
                pos,
                tool: self.tool,
            });
        }
    }

    fn route_up(&mut self, pos: SrcPos) {
        let Some(route) = self.route.take() else {
            return;
        };
        if route.moves == 0 {
            self.slot_note(route.pos, "M15 … M16 route without any movement");
            return;
        }
        let Some(tool) = route.tool else {
            self.tool_missing(route.pos, true);
            return;
        };
        let counts = self.out.counts.entry(tool).or_default();
        counts.slots += 1;
        counts.routed_slots += 1;
        if self.grid().is_none() || route.broken {
            return;
        }
        if let Some(start) = route.start {
            self.out.slots.push(DrillSlot {
                tool,
                path: SlotPath::Route {
                    start,
                    segments: route.segments,
                },
                pos: SrcPos {
                    byte_start: route.pos.byte_start,
                    byte_end: pos.byte_end.max(route.pos.byte_end),
                    line: route.pos.line,
                    col: route.pos.col,
                },
            });
        }
    }

    /// 没有被 M16 / M17 结束的路由（遇到 G05、选刀、M30 或文件结束）。
    fn abandon_route(&mut self) {
        if let Some(route) = self.route.take() {
            self.slot_note(route.pos, "M15 route is not closed by M16 / M17");
        }
    }

    fn break_route(&mut self, pos: SrcPos, reason: &'static str) {
        self.slot_note(pos, reason);
        if let Some(route) = self.route.as_mut() {
            route.broken = true;
        }
    }

    /// 落刀状态下的一段移动。
    fn segment(
        &mut self,
        motion: Motion,
        (from, target): (Option<Point>, Option<Point>),
        from_axes: (Axis, Axis),
        center: Option<Center<'_>>,
        pos: SrcPos,
    ) {
        if let Some(route) = self.route.as_mut() {
            route.moves += 1;
        }
        let dir = match motion {
            Motion::Cw => Some(ArcDir::Cw),
            Motion::Ccw => Some(ArcDir::Ccw),
            Motion::Linear | Motion::Rapid => None,
        };
        let segment = match (dir, center) {
            (None, Some(_)) => {
                self.break_route(pos, "A / I / J on a linear route move");
                return;
            }
            (Some(_), None) => {
                self.break_route(pos, "G02 / G03 arc without A radius or I / J center");
                return;
            }
            _ if self.grid().is_none() => return,
            (None, None) => target.map(|to| Segment::Line { to }),
            (Some(dir), Some(center)) => match (from, target) {
                (Some(start), Some(end)) => {
                    match self.arc_center(dir, start, end, from_axes, center, pos) {
                        Some(c) => Some(Segment::Arc(Arc {
                            start,
                            end,
                            center: c,
                            dir,
                            // A 半径要求端点不同；I / J 圆心下端点重合即整圆
                            full_circle: start == end,
                        })),
                        None => return,
                    }
                }
                _ => None,
            },
        };
        match (segment, self.route.as_mut()) {
            (Some(segment), Some(route)) => route.segments.push(segment),
            // 坐标错误已出诊断（孔位与槽孔被阻断）
            (None, Some(route)) => route.broken = true,
            _ => {}
        }
    }

    /// 圆弧圆心：A 半径取扫角 ≤ 180° 的一侧，I / J 为相对起点的偏移；无法确定时已出诊断并返回 None。
    fn arc_center(
        &mut self,
        dir: ArcDir,
        start: Point,
        end: Point,
        (from_x, from_y): (Axis, Axis),
        center: Center<'_>,
        pos: SrcPos,
    ) -> Option<Point> {
        let (number, unit) = self.grid()?;
        match center {
            Center::Radius(text) => {
                let radius = self.decode_value(text, number, pos)?;
                let radius = match coord::to_nm(radius, unit) {
                    Ok(r) => r,
                    Err(e) => {
                        self.decimal_note(e, text, pos);
                        return None;
                    }
                };
                let center = radius_center(start, end, radius, dir);
                if center.is_none() {
                    self.break_route(
                        pos,
                        "A radius is smaller than half the chord (or the arc endpoints coincide)",
                    );
                }
                center
            }
            Center::Offset { i, j } => {
                let zero = Decimal {
                    mantissa: 0,
                    scale: 0,
                };
                let di = match i {
                    Some(text) => self.decode_value(text, number, pos)?,
                    None => zero,
                };
                let dj = match j {
                    Some(text) => self.decode_value(text, number, pos)?,
                    None => zero,
                };
                match (from_x.plus(di, unit), from_y.plus(dj, unit)) {
                    (Ok(x), Ok(y)) => Some(Point { x, y }),
                    (Err(e), _) | (_, Err(e)) => {
                        self.decimal_note(e, b"", pos);
                        None
                    }
                }
            }
        }
    }

    fn unit_switch(&mut self, unit: LengthUnit, pos: SrcPos) {
        let (command, name) = match unit {
            LengthUnit::Mm => ("M71", "mm"),
            LengthUnit::Inch => ("M72", "inch"),
        };
        let message = format!(
            "{command} in the program body switches units; following coordinates are decoded in {name}"
        );
        self.out.diags.push(
            Diagnostic::new(ExcellonCode::UnitSwitch, message).with_span(pos.to_span(self.path)),
        );
        if let Some((_, old)) = self.grid() {
            let results = [self.x.rebase(old), self.y.rebase(old)];
            for e in results.into_iter().filter_map(Result::err) {
                self.decimal_note(e, b"", pos);
            }
        }
        self.unit = Some(unit);
    }

    /// 有坐标却没有选刀：孔位（与受影响的槽孔）被阻断，计数不可信。
    fn tool_change_missing_outputs(&self, slot: bool) -> Vec<String> {
        let mut outputs = vec![format!("file:{}/hits", self.path)];
        if slot {
            outputs.push(format!("file:{}/slots", self.path));
        }
        outputs
    }

    fn tool_missing(&mut self, pos: SrcPos, slot: bool) {
        self.out.counts_trusted = false;
        let outputs = self.tool_change_missing_outputs(slot);
        match self.missing_tool.and_then(|i| self.out.diags.get_mut(i)) {
            Some(diag) => {
                for output in outputs {
                    if !diag.affected_outputs.contains(&output) {
                        diag.affected_outputs.push(output);
                    }
                }
            }
            None => {
                self.missing_tool = Some(self.out.diags.len());
                self.out.diags.push(
                    Diagnostic::new(
                        ExcellonCode::ToolChangeMissing,
                        "coordinates appear while no tool is selected (for example M00-separated \
                         sections without tool changes); the holes cannot be attributed to tools",
                    )
                    .with_span(pos.to_span(self.path))
                    .with_candidates(self.section_candidate.cloned())
                    .blocking(outputs),
                );
            }
        }
    }

    fn slot_note(&mut self, pos: SrcPos, reason: &'static str) {
        self.note(
            ExcellonCode::SlotUnsupported.into(),
            reason,
            pos,
            format!("{reason}: slot not supported; hole and slot counts are not trusted"),
        );
    }

    fn note(&mut self, code: DiagCode, key: &'static str, pos: SrcPos, message: String) {
        if matches!(
            code,
            DiagCode::Excellon(ExcellonCode::HitCountUntrusted | ExcellonCode::SlotUnsupported)
        ) {
            self.out.counts_trusted = false;
        }
        self.notes.entry((code, key)).or_insert((pos, message, 0)).2 += 1;
    }

    /// Allegro Holesize 注释给出的孔径（D-2，带 T 前缀的记录；按 M00 分段归属时也包括不带前缀的记录，
    /// 按文件顺序分两遍）：
    /// - 第一遍（只在能解码时）：有 C 定义的 tool，记录与 C 换算为 nm 后不同即冲突；
    /// - 第二遍：只被选用、没有 C 定义的 tool 取第一条记录的孔径（`ToolEntry::holesize`，不论是否解码），
    ///   能解码时其后的记录与第一条不同即冲突。
    ///
    /// 冲突双方不设优先级：excellon_tool_diameter_conflict 阻断该 tool 的孔径。
    fn holesize_definitions(&mut self, decoding: bool) {
        let path = self.path;
        let c_defined: BTreeSet<u32> = self
            .out
            .tools
            .iter()
            .filter(|(_, t)| t.definition.is_some())
            .map(|(&n, _)| n)
            .collect();
        let mut conflicts = Vec::new();
        for &(h, hpos) in self.holesizes {
            let Some(m) = h.tool.filter(|m| decoding && c_defined.contains(m)) else {
                continue;
            };
            let Some(entry) = self.out.tools.get(&m) else {
                continue;
            };
            let (Some((_, Ok(c))), Some(c_unit)) = (&entry.definition, entry.unit) else {
                continue;
            };
            let (d, unit) = h.length();
            if let (Ok(c_nm), Ok(h_nm)) = (coord::to_nm(*c, c_unit), coord::to_nm(d, unit)) {
                if c_nm != h_nm {
                    let message = format!(
                        "T{m} diameter is {} nm from its tool definition but {} nm from its \
                         Holesize comment; neither is preferred, so the diameter is withheld",
                        c_nm.0, h_nm.0
                    );
                    conflicts.push((m, entry.pos, hpos, message));
                }
            }
        }
        let mut first: BTreeMap<u32, (Decimal, LengthUnit, SrcPos)> = BTreeMap::new();
        for &(h, hpos) in self.holesizes {
            // 没有 T 前缀的记录只在按 M00 分段归属时才对应 tool（第 n 段即 Holesize n）
            let tool = h
                .tool
                .or_else(|| (!self.assigned.is_empty()).then_some(h.index));
            let Some(m) = tool.filter(|m| !c_defined.contains(m)) else {
                continue;
            };
            let (d, unit) = h.length();
            match first.get(&m) {
                None => {
                    let holesize = Some((h.index, d, unit));
                    if let Some(entry) = self.out.tools.get_mut(&m) {
                        entry.holesize = holesize;
                        entry.pos = hpos;
                    } else if self.out.counts.contains_key(&m) {
                        // 按分段归属、从未定义也未选用的 tool
                        self.out.tools.insert(
                            m,
                            ToolEntry {
                                definition: None,
                                holesize,
                                unit: None,
                                diameter: None,
                                pos: hpos,
                            },
                        );
                    } else {
                        continue;
                    }
                    first.insert(m, (d, unit, hpos));
                }
                Some(&(fd, f_unit, fpos)) if decoding => {
                    if let (Ok(a), Ok(b)) = (coord::to_nm(fd, f_unit), coord::to_nm(d, unit)) {
                        if a != b {
                            let message = format!(
                                "T{m} has Holesize comments of {} nm and {} nm; the diameter is \
                                 withheld",
                                a.0, b.0
                            );
                            conflicts.push((m, fpos, hpos, message));
                        }
                    }
                }
                Some(_) => {}
            }
        }
        for (m, a, b, message) in conflicts {
            self.out.diags.push(
                Diagnostic::new(ExcellonCode::ToolDiameterConflict, message)
                    .with_span(a.to_span(path))
                    .with_span(b.to_span(path))
                    .blocking([format!("file:{path}/tools/T{m}/diameter")]),
            );
        }
    }

    fn finish(mut self) -> Exec {
        self.abandon_route();
        let path = self.path;
        let decoding = self.number.is_some();
        self.holesize_definitions(decoding);
        for (&number, tool) in self.out.tools.iter_mut() {
            let field = format!("file:{path}/tools/T{number}/diameter");
            let span = tool.pos.to_span(path);
            let diag = match (&tool.definition, tool.holesize) {
                (Some((raw, parsed)), _) => {
                    let converted = match (parsed, tool.unit) {
                        (Err(e), _) => Err(*e),
                        (Ok(d), Some(unit)) if decoding => {
                            coord::to_nm(*d, unit).map(|nm| (nm, unit))
                        }
                        (Ok(_), _) => continue,
                    };
                    match converted {
                        Ok((nm, unit)) => {
                            tool.diameter = Some(nm);
                            if nm >= MIN_DIAMETER && nm <= MAX_DIAMETER {
                                continue;
                            }
                            let unit = match unit {
                                LengthUnit::Mm => "mm",
                                LengthUnit::Inch => "inch",
                            };
                            let message = format!(
                                "T{number} diameter C{raw} ({unit}) is outside 0.05–10 mm; check the \
                                 unit and number format (the value is not converted automatically)"
                            );
                            Diagnostic::new(ExcellonCode::ToolDiameterSuspicious, message)
                        }
                        Err(e) => {
                            let message =
                                format!("T{number} diameter C{raw} cannot be decoded: {e}");
                            Diagnostic::new(decimal_code(e), message).blocking([field])
                        }
                    }
                }
                // Holesize 自带单位：消息按 nm 与 Holesize 序号表述，不写 C 值、不提示坐标格式
                (None, Some((index, d, unit))) if decoding => match coord::to_nm(d, unit) {
                    Ok(nm) => {
                        tool.diameter = Some(nm);
                        if nm >= MIN_DIAMETER && nm <= MAX_DIAMETER {
                            continue;
                        }
                        let message = format!(
                            "T{number} diameter {} nm from Holesize {index}. is outside 0.05–10 mm; \
                             check the Holesize comment (the value is not converted automatically)",
                            nm.0
                        );
                        Diagnostic::new(ExcellonCode::ToolDiameterSuspicious, message)
                    }
                    Err(e) => {
                        let message = format!(
                            "T{number} diameter from Holesize {index}. cannot be converted to nm: {e}"
                        );
                        Diagnostic::new(decimal_code(e), message).blocking([field])
                    }
                },
                (None, Some(_)) => continue,
                (None, None) => {
                    let message =
                        format!("T{number} is selected but never defined; its diameter is unknown");
                    Diagnostic::new(ExcellonCode::ToolUndefined, message).blocking([field])
                }
            };
            self.out.diags.push(diag.with_span(span));
        }
        for ((code, _), (pos, message, count)) in std::mem::take(&mut self.notes) {
            let message = if count > 1 {
                format!("{message} ({count} occurrences, the first is shown)")
            } else {
                message
            };
            let diag = Diagnostic::new(code, message).with_span(pos.to_span(path));
            let blocked: &[&str] = match code {
                DiagCode::Excellon(ExcellonCode::HitCountUntrusted) => &["hits", "counts"],
                DiagCode::Excellon(ExcellonCode::SlotUnsupported) => &[],
                DiagCode::Excellon(ExcellonCode::HitBudgetExceeded) => &["hits"],
                _ => &["hits", "slots"],
            };
            self.out
                .diags
                .push(diag.blocking(blocked.iter().map(|field| format!("file:{path}/{field}"))));
        }
        self.out
    }
}

/// 十进制错误的诊断码（TASK-005 的映射）。
fn decimal_code(e: DecimalError) -> DiagCode {
    match e {
        DecimalError::Syntax => CommonCode::DecimalSyntaxInvalid.into(),
        DecimalError::TooManyDigits | DecimalError::OutOfRange => {
            CommonCode::DecimalOutOfRange.into()
        }
        DecimalError::Overflow => CommonCode::ArithmeticOverflow.into(),
    }
}

/// 两个 Decimal 的数值是否相等（与表示无关：`0.80` == `0.8`）。
fn same_value(a: Decimal, b: Decimal) -> bool {
    let scale = a.scale.max(b.scale);
    let scaled = |d: Decimal| {
        10i128
            .checked_pow(scale - d.scale)
            .and_then(|p| d.mantissa.checked_mul(p))
    };
    matches!((scaled(a), scaled(b)), (Some(x), Some(y)) if x == y)
}

/// XNC `A<半径>` 圆弧的圆心：取扫角 ≤ 180° 的一侧（G03 逆时针在弦的左侧，G02 顺时针在右侧）。
///
/// 在 i128 中计算 4h² = 4r² − d²（d 为弦长），h 与 d 用 u128::isqrt 在 2^32 缩放后取整，
/// 圆心 = 弦中点 ± (h / d)·(−dy, dx)，最后只做一次 half-even 舍入到 nm。半径小于半弦长、
/// 端点重合或中间值溢出时返回 None。
fn radius_center(start: Point, end: Point, radius: Nm, dir: ArcDir) -> Option<Point> {
    let (sx, sy) = (i128::from(start.x.0), i128::from(start.y.0));
    let (ex, ey) = (i128::from(end.x.0), i128::from(end.y.0));
    let r = i128::from(radius.0);
    if r <= 0 {
        return None;
    }
    let (dx, dy) = (ex.checked_sub(sx)?, ey.checked_sub(sy)?);
    let d2 = dx.checked_mul(dx)?.checked_add(dy.checked_mul(dy)?)?;
    if d2 == 0 {
        return None;
    }
    let four_h2 = r.checked_mul(r)?.checked_mul(4)?.checked_sub(d2)?;
    if four_h2 < 0 {
        return None;
    }
    // h·2^32 = isqrt(4h²·2^62)，d·2^32 = isqrt(d²·2^64)
    let h_scaled = scaled_sqrt(four_h2, 62)?;
    let d_scaled = scaled_sqrt(d2, 64)?;
    let side: i128 = match dir {
        ArcDir::Ccw => 1,
        ArcDir::Cw => -1,
    };
    let den = d_scaled.checked_mul(2)?;
    let cx = sx.checked_add(ex)?.checked_mul(d_scaled)?.checked_sub(
        side.checked_mul(2)?
            .checked_mul(dy)?
            .checked_mul(h_scaled)?,
    )?;
    let cy = sy.checked_add(ey)?.checked_mul(d_scaled)?.checked_add(
        side.checked_mul(2)?
            .checked_mul(dx)?
            .checked_mul(h_scaled)?,
    )?;
    Some(Point {
        x: Nm(i64::try_from(div_round_half_even(cx, den)?).ok()?),
        y: Nm(i64::try_from(div_round_half_even(cy, den)?).ok()?),
    })
}

/// ⌊√(v·2^shift)⌋（v ≥ 0）；溢出时返回 None。
fn scaled_sqrt(v: i128, shift: u32) -> Option<i128> {
    let v = u128::try_from(v).ok()?;
    let scaled = v.checked_mul(1u128.checked_shl(shift)?)?;
    i128::try_from(scaled.isqrt()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mm(v: i64) -> Nm {
        Nm(v * 1_000)
    }

    #[test]
    fn radius_center_takes_minor_arc() {
        let start = Point {
            x: mm(12_000),
            y: mm(10_000),
        };
        let end = Point {
            x: mm(14_000),
            y: mm(12_000),
        };
        let cw = radius_center(start, end, mm(2_000), ArcDir::Cw).expect("center");
        assert_eq!(
            cw,
            Point {
                x: mm(14_000),
                y: mm(10_000)
            }
        );
        let ccw = radius_center(start, end, mm(2_000), ArcDir::Ccw).expect("center");
        assert_eq!(
            ccw,
            Point {
                x: mm(12_000),
                y: mm(12_000)
            }
        );
        // 半径小于半弦长、端点重合
        assert_eq!(radius_center(start, end, mm(1_000), ArcDir::Cw), None);
        assert_eq!(radius_center(start, start, mm(1_000), ArcDir::Cw), None);
    }

    #[test]
    fn statements_parse() {
        assert!(matches!(
            parse_stmt(b"T1F00S00C1.0000"),
            StmtKind::ToolDef {
                number: 1,
                diameter: b"1.0000",
                select: true
            }
        ));
        assert!(matches!(parse_stmt(b"T001"), StmtKind::ToolSelect(1)));
        assert!(matches!(parse_stmt(b"T0"), StmtKind::ToolSelect(0)));
        assert!(matches!(parse_stmt(b"G93X0Y0"), StmtKind::NoOp));
        assert!(matches!(
            parse_stmt(b"G93X1Y0"),
            StmtKind::Unsupported("G93")
        ));
        assert!(matches!(
            parse_stmt(b"R3X1.0"),
            StmtKind::Repeat {
                count: 3,
                x: Some(b"1.0"),
                y: None
            }
        ));
        assert!(matches!(
            parse_stmt(b"R03Y-10000"),
            StmtKind::Repeat {
                count: 3,
                x: None,
                y: Some(b"-10000")
            }
        ));
        assert!(matches!(
            parse_stmt(b"R3"),
            StmtKind::Repeat {
                count: 3,
                x: None,
                y: None
            }
        ));
        // 重复的轴或空值：格式不对的 R
        assert!(matches!(parse_stmt(b"R3X1X2"), StmtKind::Untrusted("R")));
        assert!(matches!(parse_stmt(b"R3X"), StmtKind::Untrusted("R")));
        // 非整数次数仍是未知命令
        assert!(matches!(parse_stmt(b"R3.5X1"), StmtKind::Unknown));
        assert!(matches!(parse_stmt(b"M97,ABC"), StmtKind::Untrusted("M97")));
        assert!(matches!(parse_stmt(b"M00"), StmtKind::Pause));
        assert!(matches!(parse_stmt(b"M00X1"), StmtKind::Unknown));
        assert!(matches!(parse_stmt(b"M47,TEXT"), StmtKind::NoOp));
        assert!(matches!(parse_stmt(b"METRIC"), StmtKind::Unknown));
        assert!(matches!(parse_stmt(b"G04X1"), StmtKind::Unknown));
        let StmtKind::Coord(c) = parse_stmt(b"X15.0Y5.0G85X20.0Y5.0") else {
            panic!("G85 line");
        };
        assert_eq!(c.numbers(), [&b"15.0"[..], b"5.0", b"20.0", b"5.0"]);
        let StmtKind::Coord(c) = parse_stmt(b"G02X14.0Y12.0A2.0") else {
            panic!("arc line");
        };
        assert_eq!(c.motion, Some(Motion::Cw));
        assert!(matches!(c.center, Some(Center::Radius(b"2.0"))));
        assert!(matches!(parse_stmt(b"X1Y2X3"), StmtKind::Unknown));
        assert!(matches!(parse_stmt(b"X1G85"), StmtKind::Unknown));
    }

    #[test]
    fn repeat_budget_charged_before_allocation() {
        use super::super::{header, lexer};
        let text = b"M48\nMETRIC\nT1C0.100\n%\nT1\nX0Y0\nR999999999X0.001\nM30\n";
        let scan = header::scan(&lexer::lex(text), "t.drl", lexer::eof_pos(text));
        let format = ExcellonFormat {
            unit: LengthUnit::Mm,
            number: NumberFormat::Decimal,
        };
        let exec = execute(&scan, Some(format), "t.drl");
        // 越过上限的那一批孔一个也不保存
        assert_eq!(exec.hits.len(), 1);
        assert_eq!(exec.counts[&1].hits, 1_000_000_000);
        let budget = exec
            .diags
            .iter()
            .filter(|d| d.code.as_str() == "excellon_hit_budget_exceeded")
            .count();
        assert_eq!(budget, 1);
    }

    #[test]
    fn repeat_budget_boundary() {
        // 上限为 2,000,000：恰好 2,000,000 个孔全部保存；多 1 个时越界的那一批一个也不保存，只出一条
        // excellon_hit_budget_exceeded，孔数仍精确（TEST-002）
        use super::super::{header, lexer};
        let format = ExcellonFormat {
            unit: LengthUnit::Mm,
            number: NumberFormat::Decimal,
        };
        for (repeats, stored, over) in [(1_999_999u64, 2_000_000u64, 0), (2_000_000, 1, 1)] {
            let text = format!("M48\nMETRIC\nT1C0.100\n%\nT1\nX0Y0\nR{repeats}X0.001\nM30\n");
            let scan = header::scan(
                &lexer::lex(text.as_bytes()),
                "t.drl",
                lexer::eof_pos(text.as_bytes()),
            );
            let exec = execute(&scan, Some(format), "t.drl");
            assert_eq!(exec.counts[&1].hits, repeats + 1);
            assert_eq!(u64::try_from(exec.hits.len()), Ok(stored));
            let budget = exec
                .diags
                .iter()
                .filter(|d| d.code.as_str() == "excellon_hit_budget_exceeded")
                .count();
            assert_eq!(budget, over, "{repeats}");
        }
    }

    #[test]
    fn lazy_sections_ignore_empty_and_take_r_after_m00() {
        use super::super::{header, lexer};
        let text = b"M48\nINCH,TZ\n%\nM00\nX1000Y1000\nM00\nM00\nR02Y-500\nX2000Y2000\nM00\nM30\n";
        let scan = header::scan(&lexer::lex(text), "t.drl", lexer::eof_pos(text));
        let exec = execute(&scan, None, "t.drl");
        assert_eq!(exec.sections, [1, 3]);
    }

    /// 解析一个 Excellon 文本，返回 DrillDoc.coord_decimals。
    fn coord_decimals(text: &str) -> BTreeMap<LengthUnit, u8> {
        use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId};
        let file = SourceFile {
            id: SourceFileId(0),
            path: "mem.drl".to_owned(),
            raw_name: b"mem.drl".to_vec(),
            name_encoding: NameEncoding::FileSystem,
            archive_chain: Vec::new(),
            sha256: [0; 32],
            bytes: text.as_bytes().to_vec(),
            format: Some(FormatKind::Excellon),
        };
        let (doc, _) = super::super::parse(&file, &[]);
        let doc = doc.expect("parse always returns a document");
        assert!(doc.hits.known().is_some(), "hits are known: {doc:?}");
        doc.coord_decimals
    }

    #[test]
    fn coord_decimals_record_printed_precision() {
        let body = |unit: &str, coords: &str| {
            format!("M48\n{unit}\nT1C0.400\n%\nG90\nG05\nT1\n{coords}M30\n")
        };
        assert_eq!(
            coord_decimals(&body("METRIC", "X1.5Y2.25\n")),
            BTreeMap::from([(LengthUnit::Mm, 2)])
        );
        // 全零串不计
        assert!(coord_decimals(&body("METRIC", "X0Y0\n")).is_empty());
        // 定长串取格式的小数位
        assert_eq!(
            coord_decimals(&body("METRIC,TZ,000.000", "X1000Y1000\n")),
            BTreeMap::from([(LengthUnit::Mm, 3)])
        );
        // M72 之后按英制记
        assert_eq!(
            coord_decimals(&body("METRIC", "X1.500Y1.500\nM72\nX0.1234Y0.1234\n")),
            BTreeMap::from([(LengthUnit::Mm, 3), (LengthUnit::Inch, 4)])
        );
    }
}
