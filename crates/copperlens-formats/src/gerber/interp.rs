//! 图形状态机：按文件顺序执行 token，生成对象流、aperture 字典、宏模板、属性快照与诊断。
//! 所有者：TASK-010
//!
//! - 先扫描 FS / MO / G70 / G71 声明（跳过宏体，到第一个 M02 / M00 为止），连同覆盖参数确定全文件
//!   的坐标格式与单位；缺失或矛盾时不用默认值，坐标保持未知，仍完成全文件扫描（计数、文件属性）；
//! - 当前点按轴分别跟踪：未定义（Unset）、已知（nm）或不可知（Opaque，原因已另有诊断）；
//! - 大量重复出现的情形（modal D01、缺操作码、缺轴、圆弧问题、坐标错误）按 code 合并为一条
//!   诊断，span 指向第一处，message 给出次数；
//! - SR 与 AB 嵌套保存不展开；region 不应用 aperture，也不要求当前 aperture 已定义；
//! - 结束时（M02 / M00 或文件末尾）隐式关闭未关闭的 region 与 SR，未关闭的 AB 报错。

use std::collections::{BTreeMap, BTreeSet};
use std::iter;

use copperlens_model::aperture::{ApertureDef, ApertureEntry, MacroTemplate};
use copperlens_model::attrs::{AttrSetId, AttrTable, FileAttribute};
use copperlens_model::decimal::{decimal_to_nm, parse_decimal, Decimal, DecimalError, LengthUnit};
use copperlens_model::diag::{
    Candidate, CommonCode, Confidence, ConsequenceValue, DiagCap, DiagCode, Diagnostic, Evidence,
    GerberCode, ResolveArg, Stance, DIAG_PER_CODE_MAX,
};
use copperlens_model::graphics::{
    ApertureTransform, ArcDir, Contour, CoordFormat, DCode, FilePolarity, GerberStats,
    GraphicsObject, GraphicsStream, ImagePolarity, Mirror, Notation, ObjectKind, Polarity,
    RegionValidity, Segment, SrcPos, StepRepeat, ZeroOmission,
};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::{Provenance, Source};

use super::aperture_def::{parse_ad, parse_dcode};
use super::arcs::{resolve_arc, QuadrantMode, Shape, ARC_DEVIATION_FLOOR_NM, ARC_TINY_CHORD_NM};
use super::attributes::{self, AttrCmd, AttrKind, AttrState};
use super::coord;
use super::lexer::{LineIndex, Token, Word};
use super::macro_parse::parse_am;
use super::overrides::{polarity_str, units_str, Overrides};

/// gerber_fs_missing 的候选格式（PITFALLS G15 列出的常见输出），按此顺序列出。
const COMMON_FORMATS: [&str; 5] = ["LAX46Y46", "LAX44Y44", "LAX35Y35", "LAX25Y25", "LAX34Y34"];

const NONSTANDARD_DIGITS: &str =
    "command code is not written with exactly two digits (only the G01 / D01 style is allowed)";
const COMBINED_G: &str =
    "G code combined with coordinate data or another code in one word (deprecated, GS §8.3.1)";
const COMBINED_M: &str = "M code combined with other codes in one word (e.g. D02M02)";
const PLOT_ASSUMED: &str =
    "D01 without I / J before any G01 / G02 / G03: the plot state is undefined (GS §2.7) and only the linear D01 syntax matches, so it is drawn as a line (GS §4.8.2)";

/// 本文件各输出字段在 affected_outputs 中的键。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keys {
    pub format: String,
    pub units: String,
    pub image_polarity: String,
    pub geometry: String,
}

impl Keys {
    pub(crate) fn new(path: &str) -> Keys {
        Keys {
            format: format!("file:{path}/format"),
            units: format!("file:{path}/units"),
            image_polarity: format!("file:{path}/image_polarity"),
            geometry: format!("layer:{path}/geometry"),
        }
    }
}

/// 解释结果；诊断尚未排序与分配 id，阻断关系记在各诊断的 affected_outputs 中。
#[derive(Debug)]
pub(crate) struct Outcome {
    pub format: Option<CoordFormat>,
    pub units: Option<LengthUnit>,
    pub image_polarity: Option<ImagePolarity>,
    pub file_polarity: Option<FilePolarity>,
    pub file_attrs: Vec<FileAttribute>,
    pub attrs: AttrTable,
    /// 单位未知时为 None（此时 geometry 必然被阻断）。
    pub stream: Option<GraphicsStream>,
    pub stats: GerberStats,
    pub diags: Vec<Diagnostic>,
}

/// 执行全部 token。file_len 用于定位文件末尾（gerber_end_missing）。
pub(crate) fn run(
    path: &str,
    tokens: &[Token<'_>],
    lines: &LineIndex,
    file_len: usize,
    ov: &Overrides,
) -> Outcome {
    let keys = Keys::new(path);
    let decls = scan_decls(tokens);
    let file_fmt = match distinct(decls.fs.iter().filter_map(|d| d.parsed.clone().ok())) {
        fmts if fmts.len() == 1 && decls.fs.iter().all(|d| d.parsed.is_ok()) => Some(fmts[0]),
        _ => None,
    };
    let file_unit = match distinct(decls.units.iter().map(|d| d.unit)) {
        units if units.len() == 1 => Some(units[0]),
        _ => None,
    };
    let mut it = Interp {
        path,
        keys: &keys,
        origin: lines.pos(0, 0),
        fmt: ov.format.as_ref().map(|(fmt, _)| *fmt).or(file_fmt),
        unit: ov.units.or(file_unit),
        arc_override: ov.arc_mode,
        current: (Axis::Unset, Axis::Unset),
        aperture: None,
        plot: None,
        plot_assumed: false,
        quadrant: None,
        last_op: None,
        polarity: Polarity::Dark,
        transform: ApertureTransform::IDENTITY,
        apertures: BTreeMap::new(),
        macros: BTreeMap::new(),
        top: Vec::new(),
        frames: Vec::new(),
        region: None,
        attr_state: AttrState::default(),
        table: AttrTable::new(),
        file_attrs: Vec::new(),
        file_polarity: None,
        stats: GerberStats::default(),
        extent: [None, None],
        max_digits: 0,
        first_coord: None,
        ip_decl: None,
        ip_neg: Vec::new(),
        quadrant_decls: Vec::new(),
        negative_offset: false,
        undefined_reported: BTreeSet::new(),
        tallies: Tallies::default(),
        ended: false,
        cap: DiagCap::default(),
        diags: Vec::new(),
    };
    it.execute(tokens);
    it.finish(lines.pos(file_len, file_len));
    it.tally_diagnostics();
    it.format_diagnostics(&decls, ov);
    it.unit_diagnostics(&decls, ov);
    let image_polarity = it.image_polarity_diagnostics(ov);
    it.arc_mode_diagnostics(ov);
    it.suppressed_diagnostics();
    let stream = it.unit.map(|unit| GraphicsStream {
        unit,
        apertures: it.apertures,
        macros: it.macros,
        objects: it.top,
    });
    Outcome {
        format: it.fmt,
        units: it.unit,
        image_polarity,
        file_polarity: it.file_polarity,
        file_attrs: it.file_attrs,
        attrs: it.table,
        stream,
        stats: it.stats,
        diags: it.diags,
    }
}

/// 一条 %FS 声明。
#[derive(Debug, Clone)]
struct FsDecl {
    parsed: Result<CoordFormat, String>,
    pos: SrcPos,
}

/// 单位声明的写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitVia {
    Mo,
    G70,
    G71,
}

/// 一条单位声明（%MO、G70 或 G71）。
#[derive(Debug, Clone, Copy)]
struct UnitDecl {
    unit: LengthUnit,
    via: UnitVia,
    pos: SrcPos,
}

/// 文件中的格式与单位声明（第一个 M02 / M00 之前）。
#[derive(Debug, Clone, Default)]
struct Decls {
    fs: Vec<FsDecl>,
    units: Vec<UnitDecl>,
}

/// 扫描 FS / MO / G70 / G71 声明；宏体中的语句不是命令，被跳过。
fn scan_decls(tokens: &[Token<'_>]) -> Decls {
    let mut decls = Decls::default();
    for token in tokens {
        match token {
            Token::Extended { words, .. } => {
                for w in commands(words) {
                    if let Some(rest) = w.text.strip_prefix(b"FS") {
                        let parsed = std::str::from_utf8(rest)
                            .map_err(|_| "format specification is not ASCII".to_owned())
                            .and_then(coord::parse_fs);
                        decls.fs.push(FsDecl { parsed, pos: w.pos });
                    } else if let Some(unit) = mo_unit(&w.text) {
                        decls.units.push(UnitDecl {
                            unit,
                            via: UnitVia::Mo,
                            pos: w.pos,
                        });
                    }
                }
            }
            Token::Word(w) => {
                let Some(cmd) = std::str::from_utf8(&w.text).ok().and_then(parse_word) else {
                    continue;
                };
                let via = match cmd.g.map(|g| g.value) {
                    Some(70) => Some((LengthUnit::Inch, UnitVia::G70)),
                    Some(71) => Some((LengthUnit::Mm, UnitVia::G71)),
                    _ => None,
                };
                if let Some((unit, via)) = via {
                    decls.units.push(UnitDecl {
                        unit,
                        via,
                        pos: w.pos,
                    });
                }
                if cmd.m.is_some_and(|m| m.value == 0 || m.value == 2) {
                    break;
                }
            }
            Token::Comment { .. } | Token::X2Comment { .. } => {}
        }
    }
    decls
}

/// 扩展块中作为命令执行的 word：第一个 `AM` 之后的 word 都是宏体。
fn commands<'w, 'a>(words: &'w [Word<'a>]) -> &'w [Word<'a>] {
    let am = words
        .iter()
        .position(|w| w.text.starts_with(b"AM"))
        .unwrap_or(words.len());
    &words[..am]
}

/// `MOMM` / `MOIN` 的单位。
fn mo_unit(text: &[u8]) -> Option<LengthUnit> {
    match text {
        b"MOMM" => Some(LengthUnit::Mm),
        b"MOIN" => Some(LengthUnit::Inch),
        _ => None,
    }
}

/// 按首次出现的顺序去重。
fn distinct<T: PartialEq>(items: impl Iterator<Item = T>) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// word 命令中的一个代码（G / D / M 与数字）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Code {
    value: u32,
    digits: usize,
    leading_zero: bool,
}

impl Code {
    /// D 码的标准写法：D01–D03 为两位数字，aperture 编号不带前导零。
    fn canonical_d(self) -> bool {
        if self.value < 10 {
            self.digits == 2
        } else {
            !self.leading_zero
        }
    }
}

/// 一个 word 命令拆分后的各部分：`[G..][X..][Y..][I..][J..][D..][M..]`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct WordCmd<'t> {
    g: Option<Code>,
    x: Option<&'t str>,
    y: Option<&'t str>,
    i: Option<&'t str>,
    j: Option<&'t str>,
    d: Option<Code>,
    m: Option<Code>,
}

impl WordCmd<'_> {
    fn has_coords(&self) -> bool {
        self.x.is_some() || self.y.is_some() || self.i.is_some() || self.j.is_some()
    }
}

/// 拆分 word 命令：G 码在最前，坐标 X / Y / I / J（各至多一次）之后是 D 码，最后是 M 码；
/// 坐标值取到下一个大写字母为止（合法性由坐标解码检查）。不符合时返回 None。
fn parse_word(text: &str) -> Option<WordCmd<'_>> {
    let bytes = text.as_bytes();
    let mut cmd = WordCmd::default();
    let mut stage = 0u8;
    let mut k = 0;
    while k < bytes.len() {
        let letter = bytes[k];
        if !letter.is_ascii_uppercase() {
            return None;
        }
        let start = k + 1;
        let end = start
            + bytes[start..]
                .iter()
                .take_while(|b| !b.is_ascii_uppercase())
                .count();
        let value = &text[start..end];
        k = end;
        match letter {
            b'G' if stage == 0 => {
                cmd.g = Some(code(value)?);
                stage = 1;
            }
            b'X' | b'Y' | b'I' | b'J' if stage <= 1 => {
                let slot = match letter {
                    b'X' => &mut cmd.x,
                    b'Y' => &mut cmd.y,
                    b'I' => &mut cmd.i,
                    _ => &mut cmd.j,
                };
                if slot.replace(value).is_some() {
                    return None;
                }
                stage = 1;
            }
            b'D' if stage <= 1 => {
                cmd.d = Some(code(value)?);
                stage = 2;
            }
            b'M' if stage <= 2 => {
                cmd.m = Some(code(value)?);
                stage = 3;
            }
            _ => return None,
        }
    }
    (stage > 0).then_some(cmd)
}

/// 被拒绝的 word 是否可能改变当前点或图形状态：含 X / Y / I / J / D / G（不分大小写）。
fn carries_state(text: &[u8]) -> bool {
    text.iter().any(|b| {
        matches!(
            b.to_ascii_uppercase(),
            b'X' | b'Y' | b'I' | b'J' | b'D' | b'G'
        )
    })
}

/// G / D / M 之后的数字串。
fn code(value: &str) -> Option<Code> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Code {
        value: value.parse().ok()?,
        digits: value.len(),
        leading_zero: value.starts_with('0'),
    })
}

/// 当前点的一个坐标轴。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    /// 尚未定义（文件开头、SR / AB 之后）。
    Unset,
    Known(Nm),
    /// 无法确定（格式 / 单位未知或坐标错误，原因已另有诊断）。
    Opaque,
}

/// 两个轴都已知时的点。
fn known(p: (Axis, Axis)) -> Option<Point> {
    match p {
        (Axis::Known(x), Axis::Known(y)) => Some(Point { x, y }),
        _ => None,
    }
}

fn has_unset(p: (Axis, Axis)) -> bool {
    p.0 == Axis::Unset || p.1 == Axis::Unset
}

/// 插补模式（G01 / G02 / G03）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plot {
    Linear,
    Arc(ArcDir),
}

/// 最近一次显式的 D 码：决定无 D 码坐标的含义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LastOp {
    D01,
    /// D02、D03 或 aperture 选择。
    Other,
}

/// 打开的 SR / AB。
#[derive(Debug)]
enum Frame {
    StepRepeat {
        sr: StepRepeat,
        pos: SrcPos,
    },
    /// code 为 None 表示 AB 编号不合法（已报错），关闭时丢弃。
    Block {
        code: Option<DCode>,
        objects: Vec<GraphicsObject>,
        pos: SrcPos,
    },
}

/// 打开的 region（G36 之后）。
#[derive(Debug)]
struct RegionState {
    pos: SrcPos,
    contours: Vec<Contour>,
    open: Option<Contour>,
    /// 有顶点不可知，region 无法构造（原因已另有诊断）。
    opaque: bool,
    /// 出现过 D01（用于计数）。
    has_draw: bool,
}

impl RegionState {
    fn close_contour(&mut self) {
        if let Some(contour) = self.open.take() {
            if !contour.segments.is_empty() {
                self.contours.push(contour);
            }
        }
    }

    /// D02：结束当前轮廓，从 start 开始新轮廓。
    fn start_contour(&mut self, start: Option<Point>, pos: SrcPos) {
        self.close_contour();
        match start {
            Some(start) => {
                self.open = Some(Contour {
                    start,
                    segments: Vec::new(),
                    pos,
                })
            }
            None => self.opaque = true,
        }
    }

    /// D01：追加一段；没有打开的轮廓时从 from 开始。
    fn push(&mut self, from: Option<Point>, segment: Option<Segment>, pos: SrcPos) {
        self.has_draw = true;
        let Some(segment) = segment else {
            self.opaque = true;
            return;
        };
        if self.open.is_none() {
            let Some(start) = from else {
                self.opaque = true;
                return;
            };
            self.open = Some(Contour {
                start,
                segments: Vec::new(),
                pos,
            });
        }
        if let Some(contour) = &mut self.open {
            contour.segments.push(segment);
        }
    }
}

fn segment_end(segment: &Segment) -> Point {
    match segment {
        Segment::Line { to } => *to,
        Segment::Arc(arc) => arc.end,
    }
}

/// 未闭合优先；不含圆弧且去重后不足 3 个顶点为退化。
fn validity(contours: &[Contour]) -> RegionValidity {
    let mut result = RegionValidity::Valid;
    for contour in contours {
        let end = contour.segments.last().map_or(contour.start, segment_end);
        if end != contour.start {
            return RegionValidity::Unclosed;
        }
        let has_arc = contour
            .segments
            .iter()
            .any(|s| matches!(s, Segment::Arc(_)));
        let vertices: BTreeSet<Point> = iter::once(contour.start)
            .chain(contour.segments.iter().map(segment_end))
            .collect();
        if !has_arc && vertices.len() < 3 {
            result = RegionValidity::Degenerate;
        }
    }
    result
}

/// 合并计数的诊断：第一处位置与次数。
#[derive(Debug, Clone, Copy, Default)]
struct Tally {
    first: Option<SrcPos>,
    count: u64,
}

impl Tally {
    fn hit(&mut self, pos: SrcPos) {
        self.first.get_or_insert(pos);
        self.count += 1;
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Tallies {
    modal_d01: Tally,
    operation_missing: Tally,
    plot_missing: Tally,
    axis_missing: Tally,
    quadrant_missing: Tally,
    center_unresolved: Tally,
    offset_missing: Tally,
    radius_mismatch: Tally,
    tiny_chord: Tally,
    coordinate_invalid: Tally,
    coordinate_range: Tally,
    overflow: Tally,
    malformed_operation: Tally,
}

/// %SR 的参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SrParams {
    nx: u32,
    ny: u32,
    step_x: Decimal,
    step_y: Decimal,
}

impl SrParams {
    /// `%SRX1Y1I0J0*%`：历史上用作关闭或文件头中的空 SR（GS §8.3.4）。
    fn is_identity(&self) -> bool {
        self.nx == 1 && self.ny == 1 && self.step_x.mantissa == 0 && self.step_y.mantissa == 0
    }
}

/// `SR` 之后的文本：空为关闭，否则 `X<n>Y<n>I<decimal>J<decimal>`（n ≥ 1，decimal ≥ 0）。
fn parse_sr(rest: &str) -> Result<Option<SrParams>, String> {
    if rest.is_empty() {
        return Ok(None);
    }
    let shape = || "expected X<count>Y<count>I<step>J<step>".to_owned();
    let (x, rest) = rest
        .strip_prefix('X')
        .and_then(|r| r.split_once('Y'))
        .ok_or_else(shape)?;
    let (y, rest) = rest.split_once('I').ok_or_else(shape)?;
    let (i, j) = rest.split_once('J').ok_or_else(shape)?;
    let count = |t: &str| {
        t.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| t.parse::<u32>().ok())
            .flatten()
            .filter(|n| *n >= 1)
            .ok_or_else(|| format!("repeat count {t:?} is not an integer >= 1"))
    };
    // 步长为 ≥ 0 的 decimal（GS §4.12）
    let step = |t: &str| match parse_decimal(t) {
        Ok(d) if d.mantissa < 0 => Err(format!("step {t:?} is negative")),
        Ok(d) => Ok(d),
        Err(e) => Err(format!("step {t:?}: {e}")),
    };
    Ok(Some(SrParams {
        nx: count(x)?,
        ny: count(y)?,
        step_x: step(i)?,
        step_y: step(j)?,
    }))
}

/// `A<decimal>B<decimal>`（两项都可省略）。
fn ab_params(rest: &str) -> Option<Vec<Decimal>> {
    let mut values = Vec::new();
    let mut rest = rest;
    for axis in ['A', 'B'] {
        if let Some(after) = rest.strip_prefix(axis) {
            let end = after
                .find(|c: char| c.is_ascii_uppercase())
                .unwrap_or(after.len());
            values.push(parse_decimal(&after[..end]).ok()?);
            rest = &after[end..];
        }
    }
    rest.is_empty().then_some(values)
}

fn is_one(d: Decimal) -> bool {
    10i128.checked_pow(d.scale) == Some(d.mantissa)
}

fn candidate(key: &str, value: &str) -> Candidate {
    Candidate {
        interpretation: BTreeMap::from([(key.to_owned(), value.to_owned())]),
        evidence: Vec::new(),
        consequence: BTreeMap::new(),
        confidence: Confidence::Low,
        recommended: false,
    }
}

fn evidence(stance: Stance, source: Source, detail: String) -> Evidence {
    Evidence {
        stance,
        provenance: Provenance {
            source,
            span: None,
            detail: Some(detail),
        },
    }
}

struct Interp<'a> {
    path: &'a str,
    keys: &'a Keys,
    /// 文件开头（没有对应声明时的诊断位置）。
    origin: SrcPos,
    fmt: Option<CoordFormat>,
    unit: Option<LengthUnit>,
    arc_override: Option<QuadrantMode>,

    current: (Axis, Axis),
    aperture: Option<DCode>,
    plot: Option<Plot>,
    /// plot state 未定义时按直线处理的 D01 已报过 syntax_variant（只报一次，不改变 plot state）。
    plot_assumed: bool,
    quadrant: Option<QuadrantMode>,
    last_op: Option<LastOp>,
    polarity: Polarity,
    transform: ApertureTransform,

    apertures: BTreeMap<DCode, ApertureEntry>,
    macros: BTreeMap<String, MacroTemplate>,
    top: Vec<GraphicsObject>,
    frames: Vec<Frame>,
    region: Option<RegionState>,
    attr_state: AttrState,
    table: AttrTable,
    file_attrs: Vec<FileAttribute>,
    file_polarity: Option<FilePolarity>,

    stats: GerberStats,
    /// X / Y 坐标网格值（格式已知时为解码后的 mantissa，否则为数字串的值）的最小 / 最大值。
    extent: [Option<(i128, i128)>; 2],
    /// 坐标数字串的最大位数（不含符号）。
    max_digits: usize,
    first_coord: Option<SrcPos>,
    ip_decl: Option<SrcPos>,
    ip_neg: Vec<SrcPos>,
    /// 每种象限模式第一次出现的位置。
    quadrant_decls: Vec<(QuadrantMode, SrcPos)>,
    /// 缺象限模式的圆弧中出现过负的 I / J。
    negative_offset: bool,
    /// 已报 gerber_aperture_undefined 的 D 码（None = 未选择 aperture）。
    undefined_reported: BTreeSet<Option<DCode>>,
    tallies: Tallies,
    ended: bool,
    /// report / report_blocking 按 (file, code) 截断，超出部分在文件结束时汇总。
    cap: DiagCap,
    diags: Vec<Diagnostic>,
}

impl Interp<'_> {
    fn report(&mut self, code: impl Into<DiagCode>, pos: SrcPos, message: impl Into<String>) {
        let diag = Diagnostic::new(code, message).with_span(pos.to_span(self.path));
        self.push_diag(diag);
    }

    /// 使几何不可确定的诊断：阻断 `layer:<path>/geometry`。
    fn report_blocking(
        &mut self,
        code: impl Into<DiagCode>,
        pos: SrcPos,
        message: impl Into<String>,
    ) {
        let diag = Diagnostic::new(code, message)
            .with_span(pos.to_span(self.path))
            .blocking([self.keys.geometry.clone()]);
        self.push_diag(diag);
    }

    /// 经 [`DiagCap`] 登记：每个 (file, code) 只保留前 DIAG_PER_CODE_MAX 条，其余只计数。
    fn push_diag(&mut self, diag: Diagnostic) {
        if self.cap.admit(&diag, DIAG_PER_CODE_MAX) {
            self.diags.push(diag);
        }
    }

    /// 文件结束时为每个被截断的 code 输出一条 gerber_diagnostics_suppressed（不再经截断器）。
    fn suppressed_diagnostics(&mut self) {
        for group in std::mem::take(&mut self.cap).suppressed() {
            self.diags
                .push(group.to_diagnostic(GerberCode::DiagnosticsSuppressed));
        }
    }

    /// 被跳过的 word 含坐标、D 码或 G 码：可能是一次操作或状态切换，当前点不再可知。
    fn malformed(&mut self, pos: SrcPos) {
        self.current = (Axis::Opaque, Axis::Opaque);
        self.tallies.malformed_operation.hit(pos);
    }

    fn variant(&mut self, pos: SrcPos, reason: &str) {
        self.report(GerberCode::SyntaxVariant, pos, reason);
    }

    fn deprecated(&mut self, pos: SrcPos, message: impl Into<String>) {
        self.report(GerberCode::DeprecatedCommand, pos, message);
    }

    fn unknown(&mut self, pos: SrcPos, text: &str) {
        let shown: String = text.chars().take(40).collect();
        self.report(
            GerberCode::UnknownCommand,
            pos,
            format!("unknown or malformed command {shown:?} is skipped"),
        );
    }

    fn execute(&mut self, tokens: &[Token<'_>]) {
        for token in tokens {
            if self.ended {
                if matches!(token, Token::Comment { .. }) {
                    continue;
                }
                self.report(
                    GerberCode::DataAfterEnd,
                    token.pos(),
                    "data after the end of file command (M02) is ignored",
                );
                break;
            }
            match token {
                Token::Comment { pos, canonical, .. } => {
                    if !canonical {
                        self.variant(*pos, "comment code is not written as G04");
                    }
                }
                Token::X2Comment {
                    text,
                    pos,
                    canonical,
                } => {
                    if !canonical {
                        self.variant(*pos, "comment code is not written as G04");
                    }
                    if let Some(parsed) = attributes::parse(text) {
                        self.attribute(parsed, *pos, Source::X2Comment);
                    }
                }
                Token::Word(word) => self.word(word),
                Token::Extended { words, pos, closed } => self.extended(words, *pos, *closed),
            }
        }
    }

    // ---- 扩展命令 ----

    fn extended(&mut self, words: &[Word<'_>], pos: SrcPos, closed: bool) {
        if !closed {
            self.report(
                GerberCode::UnknownCommand,
                pos,
                "extended command block is not closed by %",
            );
        }
        if words.is_empty() {
            self.unknown(pos, "%%");
            return;
        }
        let cmds = commands(words);
        for word in cmds {
            self.extended_word(word);
        }
        if cmds.len() < words.len() {
            self.macro_def(&words[cmds.len()..], pos);
        }
    }

    fn extended_word(&mut self, word: &Word<'_>) {
        let pos = word.pos;
        if let Some(parsed) = attributes::parse(&word.text) {
            self.attribute(parsed, pos, Source::X2Attribute);
            return;
        }
        let Ok(text) = std::str::from_utf8(&word.text) else {
            self.unknown(pos, &String::from_utf8_lossy(&word.text));
            return;
        };
        let (Some(code), Some(rest)) = (text.get(..2), text.get(2..)) else {
            self.unknown(pos, text);
            return;
        };
        match code {
            // 由 scan_decls 统一处理
            "FS" => {}
            "MO" => {
                if mo_unit(text.as_bytes()).is_none() {
                    self.unknown(pos, text);
                }
            }
            "AD" => self.aperture_def(rest, pos),
            "AB" => self.block(rest, pos),
            "LP" => match rest {
                "D" => self.polarity = Polarity::Dark,
                "C" => self.polarity = Polarity::Clear,
                _ => self.unknown(pos, text),
            },
            "LM" => match rest {
                "N" => self.transform.mirror = Mirror::None,
                "X" => self.transform.mirror = Mirror::X,
                "Y" => self.transform.mirror = Mirror::Y,
                "XY" => self.transform.mirror = Mirror::XY,
                _ => self.unknown(pos, text),
            },
            "LR" => match parse_decimal(rest) {
                Ok(d) => self.transform.rotation_deg = d,
                Err(e) => self.decimal_error(pos, text, e),
            },
            "LS" => match parse_decimal(rest) {
                Ok(d) => self.transform.scale = d,
                Err(e) => self.decimal_error(pos, text, e),
            },
            "SR" => self.step_repeat(rest, pos),
            "IP" => self.image_polarity(rest, pos, text),
            "IR" | "MI" | "SF" | "OF" | "AS" => self.image_param(code, rest, pos, text),
            "IN" | "LN" => self.deprecated(
                pos,
                format!("deprecated %{code}*% is only a comment and is ignored (GS §8.1)"),
            ),
            "IF" => self.report_blocking(
                GerberCode::IncludeUnsupported,
                pos,
                "include command %IF is not supported; the referenced file is never read",
            ),
            _ => self.unknown(pos, text),
        }
    }

    fn decimal_error(&mut self, pos: SrcPos, text: &str, error: DecimalError) {
        let code = match error {
            DecimalError::Syntax => CommonCode::DecimalSyntaxInvalid,
            DecimalError::TooManyDigits | DecimalError::Overflow | DecimalError::OutOfRange => {
                CommonCode::DecimalOutOfRange
            }
        };
        self.report_blocking(code, pos, format!("%{text}*%: {error}"));
    }

    fn image_polarity(&mut self, rest: &str, pos: SrcPos, text: &str) {
        match rest {
            "POS" => self.deprecated(
                pos,
                "deprecated %IPPOS*% confirms the default image polarity and is ignored",
            ),
            "NEG" => self.ip_neg.push(pos),
            _ => {
                self.unknown(pos, text);
                return;
            }
        }
        self.ip_decl.get_or_insert(pos);
    }

    /// MI / SF / OF / IR / AS：取默认值时跳过，否则报错且不做变换（GS §8.1.1）。
    fn image_param(&mut self, code: &str, rest: &str, pos: SrcPos, text: &str) {
        let default = match code {
            "IR" => parse_decimal(rest).ok().map(|d| d.mantissa == 0),
            "MI" | "OF" => ab_params(rest).map(|v| v.iter().all(|d| d.mantissa == 0)),
            "SF" => ab_params(rest).map(|v| v.iter().all(|d| is_one(*d))),
            _ => match rest {
                "AXBY" => Some(true),
                "AYBX" => Some(false),
                _ => None,
            },
        };
        match default {
            Some(true) => self.deprecated(
                pos,
                format!("deprecated %{text}*% confirms the default and is ignored"),
            ),
            Some(false) => self.report_blocking(
                GerberCode::DeprecatedNondefault,
                pos,
                format!("deprecated %{text}*% sets a non-default value; the transformation is not applied"),
            ),
            None => self.report_blocking(
                GerberCode::DeprecatedNondefault,
                pos,
                format!("deprecated %{text}*% cannot be interpreted; the transformation is not applied"),
            ),
        }
    }

    fn attribute(&mut self, parsed: Result<AttrCmd, String>, pos: SrcPos, source: Source) {
        if self.region.is_some() {
            self.report(
                GerberCode::RegionAttributeInvalid,
                pos,
                "attribute command inside a region statement is ignored",
            );
            return;
        }
        let cmd = match parsed {
            Ok(cmd) => cmd,
            Err(reason) => {
                self.report(
                    GerberCode::AttributeInvalid,
                    pos,
                    format!("{reason}; the command is ignored"),
                );
                return;
            }
        };
        if let Some(reason) = &cmd.invalid {
            let message = format!("attribute {}: {reason}; the raw text is kept", cmd.name);
            self.report(GerberCode::AttributeInvalid, pos, message);
        }
        if cmd.kind == AttrKind::File {
            if let Some(polarity) = attributes::file_polarity(&cmd) {
                self.file_polarity = Some(polarity);
            }
            self.file_attrs.push(FileAttribute {
                name: cmd.name.clone(),
                fields: cmd.fields.clone(),
                source,
                pos,
            });
        }
        if self.attr_state.domain_conflict(&cmd) {
            self.report(
                GerberCode::AttributeDomainConflict,
                pos,
                format!(
                    "attribute {} is set both as an aperture attribute (TA) and an object attribute (TO); attribute names must be unique across domains, the TO value takes precedence for regions and effective attributes",
                    cmd.name
                ),
            );
        }
        self.attr_state.apply(&cmd);
    }

    fn aperture_def(&mut self, rest: &str, pos: SrcPos) {
        match parse_ad(rest, &self.macros) {
            Ok(ad) => {
                if ad.rect_hole {
                    self.deprecated(
                        pos,
                        "rectangular hole in a standard aperture is deprecated (GS §8.2.2)",
                    );
                }
                self.define(ad.code, ad.def, pos);
            }
            Err(reason) => self.report_blocking(GerberCode::ApertureInvalid, pos, reason),
        }
    }

    /// 定义 aperture（AD 或 AB 关闭时），快照当时的 TA 字典；重复定义保留第一个。
    fn define(&mut self, code: DCode, def: ApertureDef, pos: SrcPos) {
        if self.apertures.contains_key(&code) {
            self.report_blocking(
                GerberCode::ApertureRedefined,
                pos,
                format!(
                    "aperture D{} is defined again; the first definition is kept",
                    code.0
                ),
            );
            return;
        }
        let attrs = self.attr_state.aperture_set(&mut self.table);
        self.apertures
            .insert(code, ApertureEntry { def, attrs, pos });
    }

    fn macro_def(&mut self, words: &[Word<'_>], pos: SrcPos) {
        match parse_am(words, pos) {
            Ok(parsed) => {
                for &at in &parsed.uppercase_x {
                    self.variant(
                        at,
                        "uppercase X used as the multiplication operator in a macro expression",
                    );
                }
                for &(code, at) in &parsed.deprecated {
                    self.deprecated(
                        at,
                        format!("macro primitive {code} is deprecated (GS §8.2)"),
                    );
                }
                let name = parsed.template.name.clone();
                if self.macros.contains_key(&name) {
                    self.report_blocking(
                        GerberCode::MacroInvalid,
                        pos,
                        format!("macro {name:?} is defined twice; the first definition is kept"),
                    );
                    return;
                }
                self.macros.insert(name, parsed.template);
            }
            Err((reason, at)) => self.report_blocking(GerberCode::MacroInvalid, at, reason),
        }
    }

    /// region 内只允许 D01 / D02 / G01 / G02 / G03（GS §4.10.1）；SR / AB 会使块与 region 交叉，报错并忽略。
    fn block_in_region(&mut self, command: &str, pos: SrcPos) -> bool {
        if self.region.is_none() {
            return false;
        }
        self.report_blocking(
            GerberCode::BlockInvalid,
            pos,
            format!(
                "%{command} inside a region statement is not allowed and is ignored (GS §4.10.1)"
            ),
        );
        true
    }

    fn block(&mut self, rest: &str, pos: SrcPos) {
        if self.block_in_region("AB", pos) {
            return;
        }
        if !rest.is_empty() {
            let code = match parse_dcode(rest) {
                Ok((code, "")) => Some(code),
                _ => {
                    self.report_blocking(
                        GerberCode::BlockInvalid,
                        pos,
                        format!("%AB{rest}*% does not open a block with an aperture number D<nn> (nn >= 10)"),
                    );
                    None
                }
            };
            self.frames.push(Frame::Block {
                code,
                objects: Vec::new(),
                pos,
            });
            return;
        }
        match self.frames.pop() {
            Some(Frame::Block {
                code,
                objects,
                pos: open,
            }) => {
                // AB 之后当前点未定义（GS §4.11.2）
                self.current = (Axis::Unset, Axis::Unset);
                if let Some(code) = code {
                    self.define(code, ApertureDef::Block { objects }, open);
                }
            }
            other => {
                if let Some(frame) = other {
                    self.frames.push(frame);
                }
                self.report_blocking(
                    GerberCode::BlockInvalid,
                    pos,
                    "%AB*% does not close an open block aperture",
                );
            }
        }
    }

    fn step_repeat(&mut self, rest: &str, pos: SrcPos) {
        if self.block_in_region("SR", pos) {
            return;
        }
        if self.frames.iter().any(|f| matches!(f, Frame::Block { .. })) {
            self.report_blocking(
                GerberCode::BlockInvalid,
                pos,
                "step and repeat inside a block aperture is not allowed and is ignored",
            );
            return;
        }
        let params = match parse_sr(rest) {
            Ok(params) => params,
            Err(reason) => {
                self.report_blocking(
                    CommonCode::DecimalSyntaxInvalid,
                    pos,
                    format!("%SR{rest}*%: {reason}"),
                );
                return;
            }
        };
        let open = matches!(self.frames.last(), Some(Frame::StepRepeat { .. }));
        match params {
            None if open => self.close_step_repeat(),
            None => self.variant(pos, "%SR*% without an open step and repeat has no effect"),
            Some(p) if p.is_identity() => {
                if open {
                    self.close_step_repeat();
                    self.variant(
                        pos,
                        "%SRX1Y1I0J0*% used to close a step and repeat (deprecated, GS §8.3.4)",
                    );
                } else {
                    self.variant(
                        pos,
                        "%SRX1Y1I0J0*% outside a step and repeat has no effect (deprecated, GS §8.3.4)",
                    );
                }
            }
            Some(p) => {
                if open {
                    self.close_step_repeat();
                    self.variant(
                        pos,
                        "step and repeat opened while another is open; the open one is closed first (deprecated, GS §8.3.4)",
                    );
                }
                self.stats.step_repeats += 1;
                self.frames.push(Frame::StepRepeat {
                    sr: StepRepeat {
                        nx: p.nx,
                        ny: p.ny,
                        step_x: p.step_x,
                        step_y: p.step_y,
                        objects: Vec::new(),
                    },
                    pos,
                });
            }
        }
    }

    /// 关闭最内层的 SR。
    fn close_step_repeat(&mut self) {
        if let Some(Frame::StepRepeat { sr, pos }) = self.frames.pop() {
            self.wrap_step_repeat(sr, pos);
        }
    }

    /// 把关闭的 SR 作为一个对象放入外层；之后当前点未定义（GS §4.12）。
    fn wrap_step_repeat(&mut self, sr: StepRepeat, pos: SrcPos) {
        self.current = (Axis::Unset, Axis::Unset);
        self.push_object(GraphicsObject {
            kind: ObjectKind::StepRepeat(sr),
            polarity: Polarity::Dark,
            transform: ApertureTransform::IDENTITY,
            attrs: AttrSetId::EMPTY,
            pos,
        });
    }

    // ---- word 命令 ----

    fn word(&mut self, word: &Word<'_>) {
        let pos = word.pos;
        let Ok(text) = std::str::from_utf8(&word.text) else {
            if carries_state(&word.text) {
                self.malformed(pos);
            } else {
                self.unknown(pos, &String::from_utf8_lossy(&word.text));
            }
            return;
        };
        let Some(cmd) = parse_word(text) else {
            if carries_state(text.as_bytes()) {
                self.malformed(pos);
            } else {
                self.unknown(pos, text);
            }
            return;
        };
        let mut variant: Option<&'static str> = None;
        if let Some(g) = cmd.g {
            if !self.g_code(g, pos) {
                if cmd.has_coords() || cmd.d.is_some() {
                    self.malformed(pos);
                } else {
                    self.unknown(pos, &format!("G{:02}", g.value));
                }
                return;
            }
            if g.digits != 2 {
                variant.get_or_insert(NONSTANDARD_DIGITS);
            }
            let combined = cmd.has_coords() || cmd.d.is_some() || cmd.m.is_some();
            if combined && !matches!(g.value, 54 | 55) {
                variant.get_or_insert(COMBINED_G);
            }
        }
        if cmd.has_coords() {
            self.first_coord.get_or_insert(pos);
        }
        match cmd.d {
            Some(d) => {
                if !d.canonical_d() {
                    variant.get_or_insert(NONSTANDARD_DIGITS);
                }
                match d.value {
                    1 => {
                        self.last_op = Some(LastOp::D01);
                        self.d01(&cmd, pos, &mut variant);
                    }
                    2 => {
                        self.last_op = Some(LastOp::Other);
                        self.d02(&cmd, pos);
                    }
                    3 => {
                        self.last_op = Some(LastOp::Other);
                        self.d03(&cmd, pos);
                    }
                    n if n >= 10 => {
                        self.aperture = Some(DCode(n));
                        self.last_op = Some(LastOp::Other);
                        if cmd.has_coords() {
                            self.tallies.operation_missing.hit(pos);
                            self.current = self.target(&cmd, pos);
                        }
                    }
                    _ => {
                        self.malformed(pos);
                        return;
                    }
                }
            }
            None if cmd.has_coords() => {
                if self.last_op == Some(LastOp::D01) {
                    self.tallies.modal_d01.hit(pos);
                    self.d01(&cmd, pos, &mut variant);
                } else {
                    self.tallies.operation_missing.hit(pos);
                    self.current = self.target(&cmd, pos);
                }
            }
            None => {}
        }
        if let Some(m) = cmd.m {
            if m.digits != 2 {
                variant.get_or_insert(NONSTANDARD_DIGITS);
            }
            if cmd.g.is_some() || cmd.has_coords() || cmd.d.is_some() {
                variant.get_or_insert(COMBINED_M);
            }
            match m.value {
                2 => self.ended = true,
                0 => {
                    self.deprecated(pos, "M00 is deprecated and has the same effect as M02");
                    self.ended = true;
                }
                1 => self.deprecated(pos, "M01 is deprecated and has no effect"),
                _ => self.unknown(pos, text),
            }
        }
        if let Some(reason) = variant {
            self.variant(pos, reason);
        }
    }

    /// 执行 G 码；未知 G 码返回 false（整个 word 被跳过，由 word() 决定报告方式）。
    fn g_code(&mut self, g: Code, pos: SrcPos) -> bool {
        match g.value {
            1 => self.plot = Some(Plot::Linear),
            2 => self.plot = Some(Plot::Arc(ArcDir::Cw)),
            3 => self.plot = Some(Plot::Arc(ArcDir::Ccw)),
            36 => self.region_begin(pos),
            37 => self.region_end(pos),
            74 => {
                self.set_quadrant(QuadrantMode::Single, pos);
                self.deprecated(pos, "G74 (single quadrant mode) is deprecated (GS §8.1.10)");
            }
            75 => self.set_quadrant(QuadrantMode::Multi, pos),
            54 => self.deprecated(
                pos,
                "G54 before an aperture selection is deprecated and ignored",
            ),
            55 => self.deprecated(pos, "G55 before a flash is deprecated and ignored"),
            // 单位声明在 scan_decls 中处理（含 gerber_deprecated_command）
            70 | 71 => {}
            90 => self.deprecated(
                pos,
                "G90 is deprecated; absolute notation is the only supported notation",
            ),
            91 => self.report_blocking(
                GerberCode::IncrementalUnsupported,
                pos,
                "G91 incremental notation is not supported",
            ),
            _ => return false,
        }
        true
    }

    fn set_quadrant(&mut self, mode: QuadrantMode, pos: SrcPos) {
        self.quadrant = Some(mode);
        if !self.quadrant_decls.iter().any(|(m, _)| *m == mode) {
            self.quadrant_decls.push((mode, pos));
        }
    }

    /// 坐标解码为当前单位下的 nm；dim 为 Some(0 / 1) 时计入 X / Y 范围。
    fn coordinate(&mut self, text: &str, pos: SrcPos, dim: Option<usize>) -> Axis {
        let Some((negative, digits)) = coord::split_sign(text) else {
            self.tallies.coordinate_invalid.hit(pos);
            return Axis::Opaque;
        };
        self.max_digits = self.max_digits.max(digits.len());
        let Some(fmt) = self.fmt else {
            if let (Some(dim), Some(value)) = (dim, coord::digits_value(digits)) {
                self.extend(dim, if negative { -value } else { value });
            }
            return Axis::Opaque;
        };
        let decimal = match coord::decode(text, fmt) {
            Ok(decimal) => decimal,
            Err(_) => {
                self.tallies.coordinate_invalid.hit(pos);
                return Axis::Opaque;
            }
        };
        if let Some(dim) = dim {
            self.extend(dim, decimal.mantissa);
        }
        match self.unit.map(|unit| decimal_to_nm(decimal, unit)) {
            Some(Ok(nm)) => Axis::Known(nm),
            Some(Err(_)) => {
                self.tallies.coordinate_range.hit(pos);
                Axis::Opaque
            }
            None => Axis::Opaque,
        }
    }

    fn extend(&mut self, dim: usize, value: i128) {
        let slot = &mut self.extent[dim];
        *slot = Some(match *slot {
            Some((lo, hi)) => (lo.min(value), hi.max(value)),
            None => (value, value),
        });
    }

    /// 命令的目标点：缺省的轴沿用当前点。
    fn target(&mut self, cmd: &WordCmd<'_>, pos: SrcPos) -> (Axis, Axis) {
        let x = match cmd.x {
            Some(text) => self.coordinate(text, pos, Some(0)),
            None => self.current.0,
        };
        let y = match cmd.y {
            Some(text) => self.coordinate(text, pos, Some(1)),
            None => self.current.1,
        };
        (x, y)
    }

    /// 操作用到的点有未定义的轴时记一次 gerber_first_coordinate_axis_missing。
    fn check_axes(&mut self, points: &[(Axis, Axis)], pos: SrcPos) {
        if points.iter().any(|&p| has_unset(p)) {
            self.tallies.axis_missing.hit(pos);
        }
    }

    /// flash / draw 使用当前 aperture：计数，未选择或未定义时报错（每个 D 码一次）。
    fn use_aperture(&mut self, pos: SrcPos, flash: bool) -> Option<DCode> {
        let Some(code) = self.aperture else {
            if self.undefined_reported.insert(None) {
                self.report_blocking(
                    GerberCode::ApertureUndefined,
                    pos,
                    "flash or draw before any aperture is selected",
                );
            }
            return None;
        };
        let usage = self.stats.aperture_use.entry(code).or_default();
        if flash {
            usage.flashes += 1;
        } else {
            usage.draws += 1;
        }
        if !self.apertures.contains_key(&code) && self.undefined_reported.insert(Some(code)) {
            self.report_blocking(
                GerberCode::ApertureUndefined,
                pos,
                format!("aperture D{} is used before it is defined", code.0),
            );
        }
        Some(code)
    }

    fn d01(&mut self, cmd: &WordCmd<'_>, pos: SrcPos, variant: &mut Option<&'static str>) {
        // plot state 未定义（GS §2.7）：不带 I / J 的 D01 只符合直线语法（GS §4.8.2）；
        // 带 I / J 时可能是直线或任一方向的圆弧，无法确定
        let plot = match self.plot {
            Some(plot) => Some(plot),
            None if cmd.i.is_some() || cmd.j.is_some() => None,
            None => {
                if !self.plot_assumed {
                    self.plot_assumed = true;
                    variant.get_or_insert(PLOT_ASSUMED);
                }
                Some(Plot::Linear)
            }
        };
        let from = self.current;
        let to = self.target(cmd, pos);
        self.current = to;
        self.check_axes(&[from, to], pos);
        match plot {
            Some(Plot::Linear) => self.line(from, to, pos),
            Some(Plot::Arc(dir)) => self.arc(dir, from, to, cmd, pos),
            None => {
                self.tallies.plot_missing.hit(pos);
                match &mut self.region {
                    Some(region) => region.push(known(from), None, pos),
                    None => {
                        self.use_aperture(pos, false);
                    }
                }
            }
        }
    }

    fn line(&mut self, from: (Axis, Axis), to: (Axis, Axis), pos: SrcPos) {
        let (a, b) = (known(from), known(to));
        if let Some(region) = &mut self.region {
            region.push(a, b.map(|to| Segment::Line { to }), pos);
            return;
        }
        self.stats.lines += 1;
        let aperture = self.use_aperture(pos, false);
        if let (Some(aperture), Some(from), Some(to)) = (aperture, a, b) {
            self.push_kind(ObjectKind::Line { aperture, from, to }, pos);
        }
    }

    fn arc(
        &mut self,
        dir: ArcDir,
        from: (Axis, Axis),
        to: (Axis, Axis),
        cmd: &WordCmd<'_>,
        pos: SrcPos,
    ) {
        let in_region = self.region.is_some();
        let aperture = if in_region {
            None
        } else {
            self.stats.arcs += 1;
            self.use_aperture(pos, false)
        };
        // 没有默认偏移，偏移为 0 时也必须显式写出 I0 / J0（GS §4.8.2）
        if cmd.i.is_none() || cmd.j.is_none() {
            self.tallies.offset_missing.hit(pos);
        }
        let i = cmd
            .i
            .map_or(Axis::Opaque, |t| self.coordinate(t, pos, None));
        let j = cmd
            .j
            .map_or(Axis::Opaque, |t| self.coordinate(t, pos, None));
        if self.quadrant.is_none() {
            self.tallies.quadrant_missing.hit(pos);
            if [cmd.i, cmd.j].iter().flatten().any(|t| t.starts_with('-')) {
                self.negative_offset = true;
            }
        }
        let mode = self.arc_override.or(self.quadrant);
        let (a, b) = (known(from), known(to));
        let resolved = match (mode, a, b, i, j) {
            (Some(mode), Some(start), Some(end), Axis::Known(i), Axis::Known(j)) => {
                self.resolve(start, end, (i, j), dir, mode, pos)
            }
            _ => None,
        };
        let shape = resolved.zip(a.zip(b));
        if let Some(region) = &mut self.region {
            let segment = shape.map(|(shape, (_, end))| match shape {
                Shape::Arc(arc) => Segment::Arc(arc),
                Shape::ZeroLength => Segment::Line { to: end },
            });
            region.push(a, segment, pos);
            return;
        }
        if let (Some(aperture), Some((shape, (start, end)))) = (aperture, shape) {
            let kind = match shape {
                Shape::Arc(arc) => ObjectKind::ArcDraw { aperture, arc },
                Shape::ZeroLength => ObjectKind::Line {
                    aperture,
                    from: start,
                    to: end,
                },
            };
            self.push_kind(kind, pos);
        }
    }

    /// 解出圆弧并记录偏差、tiny chord 与无法确定圆心的情形。
    fn resolve(
        &mut self,
        start: Point,
        end: Point,
        offset: (Nm, Nm),
        dir: ArcDir,
        mode: QuadrantMode,
        pos: SrcPos,
    ) -> Option<Shape> {
        let Some(r) = resolve_arc(start, end, offset, dir, mode) else {
            match mode {
                QuadrantMode::Single => self.tallies.center_unresolved.hit(pos),
                QuadrantMode::Multi => self.tallies.overflow.hit(pos),
            }
            return None;
        };
        self.stats.max_arc_deviation_nm = self.stats.max_arc_deviation_nm.max(r.deviation_nm);
        if r.deviation_nm > self.deviation_threshold() {
            self.tallies.radius_mismatch.hit(pos);
        }
        if r.tiny_chord {
            self.tallies.tiny_chord.hit(pos);
        }
        Some(r.shape)
    }

    /// 半径偏差告警阈值：max(1 µm, 2 × 坐标分辨率)。
    fn deviation_threshold(&self) -> i64 {
        let resolution = match (self.fmt, self.unit) {
            (Some(fmt), Some(unit)) => coord::resolution_nm(fmt, unit).map_or(0, |nm| nm.0),
            _ => 0,
        };
        ARC_DEVIATION_FLOOR_NM.max(resolution.saturating_mul(2))
    }

    fn d02(&mut self, cmd: &WordCmd<'_>, pos: SrcPos) {
        let moved = cmd.x.is_some() || cmd.y.is_some();
        let to = self.target(cmd, pos);
        self.current = to;
        if moved || self.region.is_some() {
            self.check_axes(&[to], pos);
        }
        if let Some(region) = &mut self.region {
            region.start_contour(known(to), pos);
        }
    }

    fn d03(&mut self, cmd: &WordCmd<'_>, pos: SrcPos) {
        let at = self.target(cmd, pos);
        self.current = at;
        if self.region.is_some() {
            self.report_blocking(
                GerberCode::RegionFlashInvalid,
                pos,
                "D03 (flash) is not allowed inside a region statement",
            );
            return;
        }
        self.stats.flashes += 1;
        self.check_axes(&[at], pos);
        let aperture = self.use_aperture(pos, true);
        if let (Some(aperture), Some(at)) = (aperture, known(at)) {
            self.push_kind(ObjectKind::Flash { aperture, at }, pos);
        }
    }

    fn push_kind(&mut self, kind: ObjectKind, pos: SrcPos) {
        let attrs = self.attr_state.object_set(&mut self.table);
        self.push_object(GraphicsObject {
            kind,
            polarity: self.polarity,
            transform: self.transform,
            attrs,
            pos,
        });
    }

    fn push_object(&mut self, object: GraphicsObject) {
        match self.frames.last_mut() {
            Some(Frame::Block { objects, .. }) => objects.push(object),
            Some(Frame::StepRepeat { sr, .. }) => sr.objects.push(object),
            None => self.top.push(object),
        }
    }

    fn region_begin(&mut self, pos: SrcPos) {
        if self.region.is_some() {
            self.report(
                GerberCode::RegionInvalid,
                pos,
                "G36 inside an open region statement is ignored",
            );
            return;
        }
        self.region = Some(RegionState {
            pos,
            contours: Vec::new(),
            open: None,
            opaque: false,
            has_draw: false,
        });
    }

    fn region_end(&mut self, pos: SrcPos) {
        match self.region.take() {
            Some(region) => self.close_region(region, pos),
            None => self.report(
                GerberCode::RegionInvalid,
                pos,
                "G37 without an open region statement is ignored",
            ),
        }
    }

    /// 结束 region：判定有效性（不阻断，由几何层统一处理）并生成对象，属性取 TA ∪ TO。
    fn close_region(&mut self, mut region: RegionState, end: SrcPos) {
        region.close_contour();
        if region.has_draw {
            self.stats.regions += 1;
        }
        if region.opaque || region.contours.is_empty() {
            return;
        }
        let pos = SrcPos {
            byte_end: end.byte_end.max(region.pos.byte_end),
            ..region.pos
        };
        let validity = validity(&region.contours);
        match validity {
            RegionValidity::Valid => {}
            RegionValidity::Unclosed => self.report(
                GerberCode::RegionInvalid,
                pos,
                "region contour is not closed",
            ),
            RegionValidity::Degenerate => self.report(
                GerberCode::RegionInvalid,
                pos,
                "region contour has fewer than 3 distinct vertices",
            ),
        }
        let attrs = self.attr_state.region_set(&mut self.table);
        self.push_object(GraphicsObject {
            kind: ObjectKind::Region {
                contours: region.contours,
                validity,
            },
            polarity: self.polarity,
            transform: self.transform,
            attrs,
            pos,
        });
    }

    /// 文件结束（M02 / M00 或末尾）：隐式关闭 region 与 SR，未关闭的 AB 报错，缺 M02 告警。
    fn finish(&mut self, eof: SrcPos) {
        if let Some(region) = self.region.take() {
            self.report(
                GerberCode::RegionInvalid,
                region.pos,
                "region statement is not closed by G37 before the end of the file",
            );
            self.close_region(region, eof);
        }
        while let Some(frame) = self.frames.pop() {
            match frame {
                Frame::Block { pos, .. } => self.report_blocking(
                    GerberCode::BlockInvalid,
                    pos,
                    "block aperture is not closed by %AB*% before the end of the file",
                ),
                Frame::StepRepeat { sr, pos } => {
                    self.report(
                        GerberCode::StepRepeatUnclosed,
                        pos,
                        "step and repeat is not closed; it is closed implicitly at the end of the file",
                    );
                    self.wrap_step_repeat(sr, pos);
                }
            }
        }
        if !self.ended {
            self.report(
                GerberCode::EndMissing,
                eof,
                "file does not end with M02; it may be truncated",
            );
        }
    }

    // ---- 结束时生成的诊断 ----

    /// 合并计数的诊断：在第一处报一条，message 给出次数。
    fn emit_tally(
        &mut self,
        tally: Tally,
        code: impl Into<DiagCode>,
        blocking: bool,
        message: String,
    ) {
        let Some(first) = tally.first else {
            return;
        };
        if blocking {
            self.report_blocking(code, first, message);
        } else {
            self.report(code, first, message);
        }
    }

    fn tally_diagnostics(&mut self) {
        let t = self.tallies;
        let threshold = self.deviation_threshold();
        let max_dev = self.stats.max_arc_deviation_nm;
        let limit = self.fmt.map_or_else(
            || "a sign and digits only".to_owned(),
            |f| {
                format!(
                    "a sign and at most {} digits",
                    usize::from(f.int_digits) + usize::from(f.dec_digits)
                )
            },
        );
        self.emit_tally(
            t.modal_d01,
            GerberCode::ModalD01,
            false,
            format!(
                "{} coordinate word(s) without an operation code follow D01 and are executed as D01 (deprecated, GS §8.3.2)",
                t.modal_d01.count
            ),
        );
        self.emit_tally(
            t.operation_missing,
            GerberCode::OperationMissing,
            true,
            format!(
                "{} coordinate word(s) without an operation code follow D02, D03 or an aperture selection; the operation is undefined",
                t.operation_missing.count
            ),
        );
        self.emit_tally(
            t.plot_missing,
            GerberCode::OperationMissing,
            true,
            format!(
                "{} D01 operation(s) with I / J appear before any G01 / G02 / G03; the plot state is undefined (GS §2.7), so each may be a line or a clockwise or counterclockwise arc",
                t.plot_missing.count
            ),
        );
        self.emit_tally(
            t.axis_missing,
            GerberCode::FirstCoordinateAxisMissing,
            true,
            format!(
                "{} operation(s) use a coordinate axis whose value is not defined yet; a missing axis is not taken as 0",
                t.axis_missing.count
            ),
        );
        self.emit_tally(
            t.center_unresolved,
            GerberCode::ArcCenterUnresolved,
            true,
            format!(
                "{} single quadrant arc(s) have no candidate center that sweeps at most 90 degrees in the given direction",
                t.center_unresolved.count
            ),
        );
        self.emit_tally(
            t.offset_missing,
            GerberCode::ArcCenterUnresolved,
            true,
            format!(
                "{} circular D01 operation(s) lack I or J; there is no default offset (an offset of 0 must be written as I0 / J0, GS §4.8.2), so the arc center is undefined",
                t.offset_missing.count
            ),
        );
        self.emit_tally(
            t.radius_mismatch,
            GerberCode::ArcRadiusMismatch,
            false,
            format!(
                "{} arc(s) have start and end radii differing by more than {threshold} nm (largest difference {max_dev} nm)",
                t.radius_mismatch.count
            ),
        );
        self.emit_tally(
            t.tiny_chord,
            GerberCode::ArcTinyChord,
            true,
            format!(
                "{} multi quadrant arc(s) have distinct endpoints closer than {ARC_TINY_CHORD_NM} nm; they may be meant as a tiny arc or as a nearly full circle",
                t.tiny_chord.count
            ),
        );
        self.emit_tally(
            t.coordinate_invalid,
            GerberCode::CoordinateInvalid,
            true,
            format!(
                "{} coordinate value(s) are not valid ({limit} allowed)",
                t.coordinate_invalid.count
            ),
        );
        self.emit_tally(
            t.coordinate_range,
            CommonCode::DecimalOutOfRange,
            true,
            format!(
                "{} coordinate value(s) are out of range after conversion to nm",
                t.coordinate_range.count
            ),
        );
        self.emit_tally(
            t.overflow,
            CommonCode::ArithmeticOverflow,
            true,
            format!(
                "{} arc(s) overflow integer arithmetic while computing the center",
                t.overflow.count
            ),
        );
        self.emit_tally(
            t.malformed_operation,
            GerberCode::OperationMalformed,
            true,
            format!(
                "{} malformed word(s) carrying coordinates, an operation code or a G code were skipped; the current point and the layer geometry are undetermined",
                t.malformed_operation.count
            ),
        );
    }

    /// 可由覆盖参数消除的诊断：每个候选给出一条 resolve_with；有覆盖值时 chosen 指向它
    /// （候选中没有时先追加），不阻断；否则阻断 blocks 中的输出。
    fn resolvable(
        &mut self,
        diag: Diagnostic,
        arg: &str,
        key: &str,
        mut candidates: Vec<Candidate>,
        chosen: Option<&str>,
        blocks: &[&str],
    ) {
        let index = chosen.map(|value| {
            candidates
                .iter()
                .position(|c| c.interpretation.get(key).map(String::as_str) == Some(value))
                .unwrap_or_else(|| {
                    let mut c = candidate(key, value);
                    c.evidence.push(evidence(
                        Stance::Supports,
                        Source::UserOverride,
                        format!("{arg}={value}"),
                    ));
                    candidates.push(c);
                    candidates.len() - 1
                })
        });
        let mut diag = diag;
        for value in candidates.iter().filter_map(|c| c.interpretation.get(key)) {
            diag = diag.with_resolve(ResolveArg::file_override(arg, self.path, value));
        }
        let diag = diag.with_candidates(candidates);
        let diag = match index {
            Some(index) => match diag.clone().with_chosen(index, Source::UserOverride) {
                Ok(chosen) => chosen,
                Err(_) => diag,
            },
            None => diag.blocking(blocks.iter().copied()),
        };
        self.diags.push(diag);
    }

    fn override_applied(&mut self, pos: SrcPos, arg: &str, value: &str, why: &str) {
        self.report(
            GerberCode::OverrideApplied,
            pos,
            format!("override {arg}={value} is applied: {why}"),
        );
    }

    /// 后果预览：按网格值范围与 scale、单位换算的 bbox 宽高（只经 decimal_to_nm）。
    fn bbox(&self, scale: u8, unit: LengthUnit) -> BTreeMap<String, ConsequenceValue> {
        let mut out = BTreeMap::new();
        for (name, extent) in [
            ("bbox_width_nm", self.extent[0]),
            ("bbox_height_nm", self.extent[1]),
        ] {
            let nm = extent
                .and_then(|(lo, hi)| hi.checked_sub(lo))
                .and_then(|span| Decimal::from_scaled_int(span, u32::from(scale)).ok())
                .and_then(|d| decimal_to_nm(d, unit).ok());
            if let Some(v) = nm.and_then(|nm| ConsequenceValue::int(nm.0)) {
                out.insert(name.to_owned(), v);
            }
        }
        out
    }

    /// 坐标格式候选：常见格式中整数位 + 小数位不少于已观察最大位数者（都不满足时列出全部）。
    fn fs_candidates(&self) -> Vec<Candidate> {
        let all: Vec<CoordFormat> = COMMON_FORMATS
            .iter()
            .filter_map(|text| coord::parse_fs(text).ok())
            .collect();
        let fits = |f: &CoordFormat| {
            usize::from(f.int_digits) + usize::from(f.dec_digits) >= self.max_digits
        };
        let list: Vec<CoordFormat> = if all.iter().any(fits) {
            all.into_iter().filter(fits).collect()
        } else {
            all
        };
        list.into_iter()
            .map(|fmt| {
                let mut c = candidate("format", &coord::fs_text(fmt));
                let (stance, relation) = if fits(&fmt) {
                    (Stance::Supports, "fits within")
                } else {
                    (Stance::Contradicts, "exceeds")
                };
                c.evidence.push(evidence(
                    stance,
                    Source::GeometryEvidence,
                    format!(
                        "the longest coordinate has {} digits, which {relation} {} integer + {} decimal digits",
                        self.max_digits, fmt.int_digits, fmt.dec_digits
                    ),
                ));
                // 格式未知时范围是数字串的值（前导零省略），可按候选的小数位换算
                if let (None, Some(unit), ZeroOmission::Leading) = (self.fmt, self.unit, fmt.zeros) {
                    c.consequence = self.bbox(fmt.dec_digits, unit);
                }
                c
            })
            .collect()
    }

    fn format_diagnostics(&mut self, decls: &Decls, ov: &Overrides) {
        let chosen = ov.format.as_ref().map(|(fmt, _)| coord::fs_text(*fmt));
        let blocks = [self.keys.format.clone(), self.keys.geometry.clone()];
        let blocks: [&str; 2] = [&blocks[0], &blocks[1]];
        let mut problem = false;
        for decl in &decls.fs {
            match &decl.parsed {
                Err(reason) => {
                    problem = true;
                    let diag = Diagnostic::new(
                        GerberCode::FsInvalid,
                        format!("invalid coordinate format specification: {reason}"),
                    )
                    .with_span(decl.pos.to_span(self.path));
                    let candidates = self.fs_candidates();
                    self.resolvable(
                        diag,
                        "gerber_format",
                        "format",
                        candidates,
                        chosen.as_deref(),
                        &blocks,
                    );
                }
                Ok(fmt) => {
                    let text = coord::fs_text(*fmt);
                    if fmt.zeros == ZeroOmission::Trailing {
                        self.deprecated(
                            decl.pos,
                            format!(
                                "trailing zero omission in %FS{text}*% is deprecated (GS §8.2.1.1)"
                            ),
                        );
                    }
                    if fmt.notation == Notation::Incremental {
                        self.report_blocking(
                            GerberCode::IncrementalUnsupported,
                            decl.pos,
                            format!("incremental notation in %FS{text}*% is not supported (GS §8.2.1.2)"),
                        );
                    }
                    if fmt.dec_digits < 6 {
                        self.report(
                            GerberCode::FsLowResolution,
                            decl.pos,
                            format!(
                                "%FS{text}*% has {} decimal digits, fewer than 6 (GS §8.2.1.3)",
                                fmt.dec_digits
                            ),
                        );
                    }
                }
            }
        }
        let valid: Vec<(CoordFormat, SrcPos)> = decls
            .fs
            .iter()
            .filter_map(|d| d.parsed.as_ref().ok().map(|f| (*f, d.pos)))
            .collect();
        let formats = distinct(valid.iter().map(|(f, _)| *f));
        if formats.len() > 1 {
            problem = true;
            let mut diag = Diagnostic::new(
                GerberCode::FsConflict,
                format!(
                    "{} different coordinate formats are declared",
                    formats.len()
                ),
            );
            for (_, pos) in &valid {
                diag = diag.with_span(pos.to_span(self.path));
            }
            let candidates = formats
                .iter()
                .map(|fmt| {
                    let mut c = candidate("format", &coord::fs_text(*fmt));
                    for (f, pos) in valid.iter().filter(|(f, _)| f == fmt) {
                        c.evidence.push(Evidence {
                            stance: Stance::Supports,
                            provenance: Provenance {
                                source: Source::StandardHeader,
                                span: Some(pos.to_span(self.path)),
                                detail: Some(format!("%FS{}*%", coord::fs_text(*f))),
                            },
                        });
                    }
                    c
                })
                .collect();
            self.resolvable(
                diag,
                "gerber_format",
                "format",
                candidates,
                chosen.as_deref(),
                &blocks,
            );
        }
        if decls.fs.is_empty() {
            problem = true;
            let at = self.first_coord.unwrap_or(self.origin);
            let diag = Diagnostic::new(
                GerberCode::FsMissing,
                "the file has no coordinate format specification (%FS); no default is assumed",
            )
            .with_span(at.to_span(self.path));
            let candidates = self.fs_candidates();
            self.resolvable(
                diag,
                "gerber_format",
                "format",
                candidates,
                chosen.as_deref(),
                &blocks,
            );
        }
        if let (Some(value), Some((fmt, _))) = (chosen.as_deref(), &ov.format) {
            let at = decls.fs.first().map_or(self.origin, |d| d.pos);
            if problem {
                self.override_applied(
                    at,
                    "gerber_format",
                    value,
                    "it resolves the coordinate format",
                );
            } else if formats.first() != Some(fmt) {
                self.override_applied(
                    at,
                    "gerber_format",
                    value,
                    "it differs from the declared %FS",
                );
            }
        }
    }

    fn unit_candidates(&self) -> Vec<Candidate> {
        [LengthUnit::Mm, LengthUnit::Inch]
            .into_iter()
            .map(|unit| {
                let mut c = candidate("units", units_str(unit));
                if let (Some(fmt), None) = (self.fmt, self.unit) {
                    c.consequence = self.bbox(fmt.dec_digits, unit);
                }
                c
            })
            .collect()
    }

    fn unit_diagnostics(&mut self, decls: &Decls, ov: &Overrides) {
        let chosen = ov.units.map(units_str);
        let blocks = [self.keys.units.clone(), self.keys.geometry.clone()];
        let blocks: [&str; 2] = [&blocks[0], &blocks[1]];
        for decl in &decls.units {
            let code = match decl.via {
                UnitVia::Mo => continue,
                UnitVia::G70 => "G70",
                UnitVia::G71 => "G71",
            };
            self.deprecated(
                decl.pos,
                format!("{code} is deprecated; it is treated as the equivalent %MO (GS §8.1.1)"),
            );
        }
        let units = distinct(decls.units.iter().map(|d| d.unit));
        let mut problem = false;
        if units.is_empty() {
            problem = true;
            let at = self.first_coord.unwrap_or(self.origin);
            let diag = Diagnostic::new(
                GerberCode::MoMissing,
                "the file has no unit command (%MO, G70 or G71); no default is assumed",
            )
            .with_span(at.to_span(self.path));
            let candidates = self.unit_candidates();
            self.resolvable(diag, "gerber_units", "units", candidates, chosen, &blocks);
        } else if units.len() > 1 {
            problem = true;
            let mut diag = Diagnostic::new(
                GerberCode::UnitsConflict,
                "the unit commands (%MO, G70, G71) declare different units",
            );
            for decl in &decls.units {
                diag = diag.with_span(decl.pos.to_span(self.path));
            }
            let candidates = units
                .iter()
                .map(|unit| {
                    let mut c = candidate("units", units_str(*unit));
                    for decl in decls.units.iter().filter(|d| d.unit == *unit) {
                        c.evidence.push(Evidence {
                            stance: Stance::Supports,
                            provenance: Provenance {
                                source: Source::StandardHeader,
                                span: Some(decl.pos.to_span(self.path)),
                                detail: None,
                            },
                        });
                    }
                    c
                })
                .collect();
            self.resolvable(diag, "gerber_units", "units", candidates, chosen, &blocks);
        }
        if let (Some(value), Some(unit)) = (chosen, ov.units) {
            let at = decls.units.first().map_or(self.origin, |d| d.pos);
            if problem {
                self.override_applied(at, "gerber_units", value, "it resolves the unit");
            } else if units.first() != Some(&unit) {
                self.override_applied(
                    at,
                    "gerber_units",
                    value,
                    "it differs from the declared unit",
                );
            }
        }
    }

    /// IPNEG：候选 positive / negative，不选；有覆盖时由覆盖决定。返回 image_polarity 的值。
    fn image_polarity_diagnostics(&mut self, ov: &Overrides) -> Option<ImagePolarity> {
        let chosen = ov.image_polarity.map(polarity_str);
        let blocks = [self.keys.image_polarity.clone()];
        let blocks: [&str; 1] = [&blocks[0]];
        for at in self.ip_neg.clone() {
            let diag = Diagnostic::new(
                GerberCode::ImagePolarityNegative,
                "deprecated %IPNEG*%: it is not defined how a negative image must be handled (GS §8.1.4)",
            )
            .with_span(at.to_span(self.path));
            let candidates = [ImagePolarity::Positive, ImagePolarity::Negative]
                .map(|p| candidate("image_polarity", polarity_str(p)))
                .to_vec();
            self.resolvable(
                diag,
                "image_polarity",
                "image_polarity",
                candidates,
                chosen,
                &blocks,
            );
        }
        let declared = if self.ip_neg.is_empty() {
            Some(ImagePolarity::Positive)
        } else {
            None
        };
        if let (Some(value), Some(polarity)) = (chosen, ov.image_polarity) {
            let at = self.ip_decl.unwrap_or(self.origin);
            if declared.is_none() {
                self.override_applied(at, "image_polarity", value, "it resolves %IPNEG*%");
            } else if declared != Some(polarity) {
                self.override_applied(
                    at,
                    "image_polarity",
                    value,
                    "it differs from the image polarity of the file",
                );
            }
        }
        ov.image_polarity.or(declared)
    }

    fn arc_mode_diagnostics(&mut self, ov: &Overrides) {
        let chosen = ov.arc_mode.map(QuadrantMode::as_str);
        let geometry = self.keys.geometry.clone();
        if let Some(first) = self.tallies.quadrant_missing.first {
            let diag = Diagnostic::new(
                GerberCode::QuadrantModeMissing,
                format!(
                    "{} arc(s) appear before any G74 or G75; the quadrant mode is undefined (GS §4.7.2)",
                    self.tallies.quadrant_missing.count
                ),
            )
            .with_span(first.to_span(self.path));
            let negative = self.negative_offset;
            let candidates = [QuadrantMode::Single, QuadrantMode::Multi]
                .map(|mode| {
                    let mut c = candidate("arc_mode", mode.as_str());
                    if mode == QuadrantMode::Multi && negative {
                        c.evidence.push(evidence(
                            Stance::Supports,
                            Source::GeometryEvidence,
                            "signed (negative) I / J offsets are only meaningful in multi quadrant mode".to_owned(),
                        ));
                        c.confidence = Confidence::Medium;
                    }
                    c
                })
                .to_vec();
            self.resolvable(
                diag,
                "arc_mode",
                "arc_mode",
                candidates,
                chosen,
                &[&geometry],
            );
            if let Some(value) = chosen {
                self.override_applied(first, "arc_mode", value, "it resolves the quadrant mode");
            }
        } else if let Some(mode) = ov.arc_mode {
            if let Some(&(_, at)) = self.quadrant_decls.iter().find(|(m, _)| *m != mode) {
                self.override_applied(
                    at,
                    "arc_mode",
                    mode.as_str(),
                    "it differs from the G74 / G75 of the file",
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_split_into_codes() {
        let cmd = parse_word("G01X100Y-200I5J-6D01").expect("word");
        assert_eq!(cmd.g.map(|g| g.value), Some(1));
        assert_eq!(
            (cmd.x, cmd.y, cmd.i, cmd.j),
            (Some("100"), Some("-200"), Some("5"), Some("-6"))
        );
        assert_eq!(cmd.d.map(|d| d.value), Some(1));
        let end = parse_word("D02M02").expect("word");
        assert_eq!(
            (end.d.map(|d| d.value), end.m.map(|m| m.value)),
            (Some(2), Some(2))
        );
        let short = parse_word("D3").expect("word");
        assert!(!short.d.expect("d").canonical_d());
        assert!(parse_word("D010").expect("word").d.expect("d").leading_zero);
        for bad in [
            "", "N10G01", "X1X2D01", "D01X1", "M02D02", "G01G02", "x1D01", "G", "\u{e9}X1",
        ] {
            assert_eq!(parse_word(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn step_repeat_and_image_parameters() {
        let sr = parse_sr("X3Y2I5.5J4.25").expect("valid").expect("open");
        assert_eq!((sr.nx, sr.ny), (3, 2));
        assert_eq!(
            sr.step_x,
            Decimal {
                mantissa: 55,
                scale: 1
            }
        );
        assert!(parse_sr("X1Y1I0J0.0")
            .expect("valid")
            .expect("open")
            .is_identity());
        assert_eq!(parse_sr(""), Ok(None));
        for bad in [
            "X0Y1I0J0",
            "X1Y1I0",
            "Y1X1I0J0",
            "X1Y1IaJ0",
            "X+1Y1I0J0",
            "X2Y1I-1J0",
            "X1Y2I0J-0.5",
        ] {
            assert!(parse_sr(bad).is_err(), "{bad}");
        }
        assert_eq!(ab_params("A0B0").map(|v| v.len()), Some(2));
        assert_eq!(ab_params("").map(|v| v.len()), Some(0));
        assert_eq!(ab_params("A1C0"), None);
        assert!(is_one(Decimal {
            mantissa: 100,
            scale: 2
        }));
        assert!(!is_one(Decimal {
            mantissa: 5,
            scale: 1
        }));
    }

    #[test]
    fn region_validity_rules() {
        let p = |x: i64, y: i64| Point { x: Nm(x), y: Nm(y) };
        let pos = SrcPos {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            col: 1,
        };
        let contour = |start: Point, ends: &[Point]| Contour {
            start,
            segments: ends.iter().map(|&to| Segment::Line { to }).collect(),
            pos,
        };
        let square = contour(p(0, 0), &[p(5, 0), p(5, 5), p(0, 0)]);
        assert_eq!(
            validity(std::slice::from_ref(&square)),
            RegionValidity::Valid
        );
        let back_and_forth = contour(p(2, 2), &[p(8, 2), p(2, 2)]);
        assert_eq!(
            validity(&[square.clone(), back_and_forth]),
            RegionValidity::Degenerate
        );
        let open = contour(p(0, 0), &[p(5, 0), p(5, 5)]);
        assert_eq!(validity(&[open, square]), RegionValidity::Unclosed);
    }
}
