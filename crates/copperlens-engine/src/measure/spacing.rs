//! min_spacing：同层不同铜岛之间的最小距离。所有者：TASK-016
//!
//! 距离都在 2 倍缩放单位上精确计算（[`copperlens_geom::distance`]），区间最后一次定向舍入。两条路径：
//!
//! - 图元对路径（层内没有 Clear 极性、没有含 Off 部件的 Group，且层外包框边长 ≤
//!   ANALYTIC_COORD_BOUND_NM）：每个 Dark 图元拆成“核心 ⊕ 半径”的基元——圆为点、圆光圈直线为线段
//!   （圆与胶囊之间解析，method = "analytic"）、圆弧 stroke 为圆弧的内接折线、多边形与 region 为
//!   填充多边形（region 的圆弧同样内接离散，涉及它们的对 method = "polygon_e6"）。近似核心与真实核心
//!   在同一方向上的径向差 ≤ e（离散偏差，圆、胶囊与多边形为 0），所以真实间隙 ∈
//!   [近似 − e_a − e_b, 近似 + e_a + e_b]，近似间隙 = max(0, 核心距离 − 两侧半径)，bound_kind = proven。
//!   岛用两套 union-find（按基元）夹逼真实分岛：certain 只合并确定相接 / 重叠的对（两侧精确边——
//!   region 的 Line 边与 Polygon 的边——闭线段相交，间隙上界 ≤ 0，或核心相交且有顶点深入对方足够深）；
//!   possible 另外合并间隙下界为 0 的对。候选只取 certain 中不同岛的对（下界）；其中 possible 同岛的对
//!   上界取 UNBOUNDED2，不参与上界，所以区间包含真实最小值。全部候选都是这种对时为 Blocked
//!   （measure_spacing_contact_undecided）；
//! - 布尔路径（其余层）：compose_layer 输出的每个 ScaledShape 为一个岛，岛间边距离 g。每个岛边界在
//!   任一方向上偏离真实边界至多 s + D_EMP_NM（s 为全部图元 TASK-013 多边形相对真实形状的偏差上界
//!   [`Deviations`] 的最大值；Off 部件与多轮廓圆弧 region 会使多边形超出真实形状），所以间隙两侧
//!   对称放宽 2·(s + D_EMP_NM)：真实间隙 ∈ [g − 2·(s + D), g + 2·(s + D)]，bound_kind = empirical，
//!   method = "boolean_e6"。
//!
//! 候选对用 rstar 索引（[`ItemIndex`]）按包围盒筛选：搜索半径 R 从 2^16 缩放单位起逐次加倍，直到已找到
//! 的最小上界 ≤ R（未检查的对包围盒相距 > R，间隙必然更大）或 R 覆盖整层。平局按
//! (value, 图元 a 的对象, 图元 b 的对象) 取最小。

use std::collections::HashMap;

use copperlens_geom::area::area2_checked;
use copperlens_geom::boolean::compose::RegionFill;
use copperlens_geom::boolean::{overlay_checked, BoolOp, Fill};
use copperlens_geom::distance::{
    isqrt_floor_ceil, orient, point_seg_dist, point_seg_dist2, seg_seg_dist, segments_intersect,
    Dist2, DistBound,
};
use copperlens_geom::expand::{Exposure, Item, Shape};
use copperlens_geom::flatten::{concave_arc_vertices, convex_arc_vertices, ArcSpan};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{polygonize, ScaledPoint, ScaledShape, SCALE_S};
use copperlens_geom::precheck::CheckedEngineInput;
use copperlens_model::diag::{CommonCode, Diagnostic, MeasureCode};
use copperlens_model::graphics::{Arc, BBox, Contour, Polarity, RegionValidity, Segment};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::div_round_half_even;
use copperlens_model::source::Span;

use super::area::file_start;
use super::config::{ANALYTIC_COORD_BOUND_NM, D_EMP_NM};
use super::{Candidate, Length, MeasureValue, MinTracker, NotApplicable};

pub(super) type P = ScaledPoint;
type Seg = (P, P);

/// 每个轮廓各边是否精确（见 [`Poly::with_exact`]）。
type EdgeMarks = Vec<Vec<bool>>;

/// 初始搜索半径（缩放单位）。
const START_RADIUS: i64 = 1 << 16;

/// 多边形边数超过它时建边索引。
const EDGE_INDEX_MIN: usize = 32;

/// 不参与上界的候选的 upper2（可能接触的对）。
const UNBOUNDED2: i128 = i128::MAX / 8;

/// 线距的输入：一层展开后的图元、该层的 region_fill 覆盖与 compose 的输出形状（布尔路径用）。
pub(super) struct SpacingInput<'a> {
    pub layer_path: &'a str,
    pub items: &'a [Item],
    pub region_fill: Option<RegionFill>,
    pub shapes: &'a [ScaledShape],
}

/// 一层的 min_spacing。不足两个岛为 NotApplicable（另有 info 诊断 measure_spacing_not_applicable）；
/// 岛的连通无法判定为 Blocked（measure_spacing_contact_undecided）；整数运算溢出为 Blocked
/// （arithmetic_overflow）。两种 Blocked 的诊断都登记 `layer:<path>/min_spacing`。
pub(super) fn min_spacing(
    input: &SpacingInput<'_>,
    diags: &mut Vec<Diagnostic>,
) -> MeasureValue<Length> {
    let path = input.layer_path;
    let outcome = match route(input, diags) {
        Route::Pairs => pair_path(input),
        Route::Boolean => boolean_path(input),
    };
    match outcome {
        Ok(Spacing::Found(length)) => MeasureValue::Known(length),
        Ok(Spacing::NoPair) => {
            diags.push(
                Diagnostic::new(
                    MeasureCode::SpacingNotApplicable,
                    "the layer has fewer than two separate copper islands; min_spacing does not apply",
                )
                .with_span(file_start(path)),
            );
            MeasureValue::NotApplicable(NotApplicable::FewerThanTwoIslands)
        }
        Ok(Spacing::Undecided { a, b }) => {
            let span = |i: u32| input.items[i as usize].origin.pos.to_span(path);
            let (sa, sb) = (span(a), span(b));
            let at = |s: &Span| format!("{}:{}:{}", s.path, s.line, s.col);
            diags.push(
                Diagnostic::new(
                    MeasureCode::SpacingContactUndecided,
                    format!(
                        "objects at {} and {} may touch (their contact depends on arc discretization); island connectivity cannot be decided, min_spacing is not computed",
                        at(&sa),
                        at(&sb)
                    ),
                )
                .with_span(sa)
                .with_span(sb)
                .blocking([format!("layer:{path}/min_spacing")]),
            );
            MeasureValue::Blocked
        }
        Err(Overflow) => {
            diags.push(
                Diagnostic::new(
                    CommonCode::ArithmeticOverflow,
                    "spacing arithmetic overflows i128; min_spacing cannot be computed",
                )
                .with_span(file_start(path))
                .blocking([format!("layer:{path}/min_spacing")]),
            );
            MeasureValue::Blocked
        }
    }
}

/// 一条路径的结果：最小线距；没有可比的岛对；或全部候选都是可能接触的对（a、b 为最小候选的图元
/// 下标）。
enum Spacing {
    Found(Length),
    NoPair,
    Undecided { a: u32, b: u32 },
}

enum Route {
    Pairs,
    Boolean,
}

/// 整数运算溢出。
struct Overflow;

fn ovf<T>(v: Option<T>) -> Result<T, Overflow> {
    v.ok_or(Overflow)
}

/// 路径选择；因坐标范围或 Off 部件改走布尔路径时输出 measure_analytic_range_fallback（info），
/// Clear 极性不另行说明（min_width 的 warning 已指出）。
fn route(input: &SpacingInput<'_>, diags: &mut Vec<Diagnostic>) -> Route {
    let items = input.items;
    if items.iter().any(|i| i.polarity == Polarity::Clear) {
        return Route::Boolean;
    }
    let limit = i128::from(ANALYTIC_COORD_BOUND_NM);
    let too_wide = items
        .iter()
        .map(Item::bbox)
        .reduce(BBox::union)
        .is_some_and(|b| span_of(b) > limit);
    let reason = if too_wide {
        Some(format!(
            "the layer extent exceeds {ANALYTIC_COORD_BOUND_NM} nm; min_spacing uses the boolean path (empirical bound)"
        ))
    } else if items.iter().any(|i| has_off_parts(&i.shape)) {
        Some(
            "the layer has apertures with exposure-off parts (holes, macro clears); min_spacing uses the boolean path (empirical bound)"
                .to_owned(),
        )
    } else {
        None
    };
    match reason {
        Some(message) => {
            diags.push(
                Diagnostic::new(MeasureCode::AnalyticRangeFallback, message)
                    .with_span(file_start(input.layer_path)),
            );
            Route::Boolean
        }
        None => Route::Pairs,
    }
}

/// 包围盒较长边的边长。
fn span_of(b: BBox) -> i128 {
    (i128::from(b.max.x.0) - i128::from(b.min.x.0))
        .max(i128::from(b.max.y.0) - i128::from(b.min.y.0))
}

fn has_off_parts(shape: &Shape) -> bool {
    match shape {
        Shape::Group { parts, .. } => parts
            .iter()
            .any(|(e, s)| *e == Exposure::Off || has_off_parts(s)),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// 坐标工具（annular 共用）

pub(super) fn scale(v: i64) -> Option<i64> {
    v.checked_mul(SCALE_S)
}

/// nm 点 → 缩放坐标。
pub(super) fn scaled(p: Point) -> Option<P> {
    Some(P {
        x: scale(p.x.0)?,
        y: scale(p.y.0)?,
    })
}

pub(super) fn shift(p: P, d: P) -> Option<P> {
    Some(P {
        x: p.x.checked_add(d.x)?,
        y: p.y.checked_add(d.y)?,
    })
}

/// 缩放坐标 → nm（round-half-even）。
pub(super) fn unscale(p: P) -> Option<Point> {
    let f = |v: i64| {
        div_round_half_even(i128::from(v), i128::from(SCALE_S))
            .and_then(|v| i64::try_from(v).ok())
            .map(Nm)
    };
    Some(Point {
        x: f(p.x)?,
        y: f(p.y)?,
    })
}

/// 缩放坐标点的包围盒（BBox 以缩放坐标的数值存放）。
fn point_box(p: P) -> BBox {
    BBox::from_point(Point {
        x: Nm(p.x),
        y: Nm(p.y),
    })
}

fn seg_box((a, b): Seg) -> BBox {
    point_box(a).union(point_box(b))
}

fn boxes_meet(a: BBox, b: BBox) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

fn rel(c: P, p: P) -> (i128, i128) {
    (
        i128::from(p.x) - i128::from(c.x),
        i128::from(p.y) - i128::from(c.y),
    )
}

fn norm2((x, y): (i128, i128)) -> Option<u128> {
    let (x, y) = (x.unsigned_abs(), y.unsigned_abs());
    x.checked_mul(x)?.checked_add(y.checked_mul(y)?)
}

/// 圆弧起止半径的 (⌊较小者⌋, ⌈较大者⌉)。
fn radii(s: P, e: P, c: P) -> Option<(i64, i64)> {
    let (rs, re) = (norm2(rel(c, s))?, norm2(rel(c, e))?);
    let lo = isqrt_floor_ceil(rs.min(re)).0;
    let hi = isqrt_floor_ceil(rs.max(re)).1;
    Some((i64::try_from(lo).ok()?, i64::try_from(hi).ok()?))
}

/// 两倍有向面积（i128 checked）。
fn area2(contour: &[P]) -> Option<i128> {
    let n = contour.len();
    let mut sum = 0i128;
    for k in 0..n {
        let (a, b) = (contour[k], contour[(k + 1) % n]);
        let term = i128::from(a.x)
            .checked_mul(i128::from(b.y))?
            .checked_sub(i128::from(a.y).checked_mul(i128::from(b.x))?)?;
        sum = sum.checked_add(term)?;
    }
    Some(sum)
}

// ---------------------------------------------------------------------------
// 填充多边形（annular 共用）

/// 填充多边形（缩放坐标）：轮廓、填充规则、边、各边是否精确与（边数多时的）边索引。
pub(super) struct Poly {
    pub contours: Vec<Vec<P>>,
    even_odd: bool,
    pub edges: Vec<Seg>,
    /// 与 edges 一一对应：该边就是真实边界的一段（坐标精确），不是圆弧的弦。
    exact: Vec<bool>,
    index: Option<ItemIndex>,
    bbox: Option<BBox>,
}

impl Poly {
    /// 全部边都不标为精确（annular、布尔路径）。
    pub(super) fn new(contours: Vec<Vec<P>>, even_odd: bool) -> Poly {
        Poly::with_exact(contours, even_odd, Vec::new())
    }

    /// exact[c][k] 标记 contours[c][k] → contours[c][(k + 1) % n] 这条边（缺省为 false）；零长度边
    /// 与 contour_edges 一样跳过，edges 与 exact 保持一一对应。
    pub(super) fn with_exact(contours: Vec<Vec<P>>, even_odd: bool, exact: Vec<Vec<bool>>) -> Poly {
        let mut edges: Vec<Seg> = Vec::new();
        let mut flags = Vec::new();
        for (ci, contour) in contours.iter().enumerate() {
            let n = contour.len();
            for k in 0..n {
                let (a, b) = (contour[k], contour[(k + 1) % n]);
                if a != b {
                    let flag = exact.get(ci).and_then(|m| m.get(k));
                    edges.push((a, b));
                    flags.push(flag.copied().unwrap_or(false));
                }
            }
        }
        let boxes: Vec<BBox> = edges.iter().map(|&e| seg_box(e)).collect();
        let bbox = boxes.iter().copied().reduce(BBox::union);
        let index = (edges.len() > EDGE_INDEX_MIN).then(|| ItemIndex::new(&boxes));
        Poly {
            contours,
            even_odd,
            edges,
            exact: flags,
            index,
            bbox,
        }
    }

    /// 包围盒与 q 相交的边。
    fn candidates(&self, q: BBox) -> Vec<usize> {
        match &self.index {
            Some(index) => index
                .intersecting(q)
                .into_iter()
                .map(|i| i as usize)
                .collect(),
            None => (0..self.edges.len())
                .filter(|&i| boxes_meet(seg_box(self.edges[i]), q))
                .collect(),
        }
    }

    /// 包围盒与 b（扩大 r）相交的边。
    fn edges_near(&self, b: BBox, r: i64) -> Vec<usize> {
        self.candidates(inflate(b, r))
    }

    /// p 在多边形内或边上（环绕数只统计与向右水平射线相交的边）。
    pub(super) fn contains(&self, p: P) -> Option<bool> {
        let Some(bbox) = self.bbox else {
            return Some(false);
        };
        let at = point_box(p);
        if !boxes_meet(bbox, at) {
            return Some(false);
        }
        let ray = at.union(BBox::from_point(Point {
            x: bbox.max.x,
            y: Nm(p.y),
        }));
        let mut wn = 0i64;
        for i in self.candidates(ray) {
            let (a, b) = self.edges[i];
            if point_seg_dist2(p, a, b)? == Dist2::ZERO {
                return Some(true);
            }
            wn += crossing(a, b, p)?;
        }
        Some(if self.even_odd { wn % 2 != 0 } else { wn != 0 })
    }

    /// p 到全部边的最小 2 倍距离；没有边时为 None。
    pub(super) fn boundary_distance(&self, p: P) -> Option<DistBound> {
        let mut best: Option<DistBound> = None;
        for &(a, b) in &self.edges {
            let d = point_seg_dist(p, a, b, 2)?;
            best = Some(best.map_or(d, |m| m.min(d)));
        }
        best
    }

    /// p 到边界的 2 倍距离 ≥ need2（只需检查 need2 / 2 范围内的边）。
    fn deep(&self, p: P, need2: i128) -> Result<bool, Overflow> {
        if need2 <= 0 {
            return Ok(true);
        }
        let r = ovf(i64::try_from(need2 / 2 + 1).ok())?;
        for i in self.edges_near(point_box(p), r) {
            let (a, b) = self.edges[i];
            let d = ovf(point_seg_dist(p, a, b, 2))?;
            if ovf(i128::try_from(d.floor).ok())? < need2 {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// 边 ab 对 p 的环绕数贡献（向右水平射线，半开规则与 distance::winding 相同）。
fn crossing(a: P, b: P, p: P) -> Option<i64> {
    if a.y <= p.y {
        if b.y > p.y && orient(a, b, p)? > 0 {
            return Some(1);
        }
    } else if b.y <= p.y && orient(a, b, p)? < 0 {
        return Some(-1);
    }
    Some(0)
}

// ---------------------------------------------------------------------------
// TASK-013 多边形的偏差上界（布尔路径与 annular 共用）

/// TASK-013 多边形与真实形状之间（双向、同方向径向）的偏差上界，缩放单位；整圆按直径缓存。
///
/// 圆 / 胶囊为内接整圆的实际弦高 + 奇数直径余量；圆弧 stroke 用与 TASK-013 相同的内外顶点链的
/// 实际弦高 + 起止半径差 + 奇数线宽余量 + 2（端边与径向线的横向偏差 < √2），条带被丢弃时为整个
/// 外接圆直径；region 的圆弧取凸 / 凹两种离散实际弦高的较大者 + 起止半径差；多边形为 0；Group 为
/// 各部件的最大值 + 局部合成的布尔取整 D_EMP_NM。
#[derive(Default)]
pub(super) struct Deviations {
    circles: HashMap<i64, i64>,
}

impl Deviations {
    /// 溢出时返回 None。
    pub(super) fn of(&mut self, shape: &Shape) -> Option<i64> {
        match shape {
            Shape::Circle { diameter, .. } => self.circle(scale(diameter.0)?),
            Shape::Stroke { width, .. } => self.circle(scale(width.0)?),
            Shape::ArcStroke { arc, width } => self.arc_stroke(arc, scale(width.0)?),
            Shape::Polygon { .. } => Some(0),
            Shape::Region { contours, .. } => region_deviation(contours),
            Shape::Group { parts, .. } => {
                let mut dev = 0i64;
                for (_, part) in parts.iter() {
                    dev = dev.max(self.of(part)?);
                }
                dev.checked_add(scale(D_EMP_NM)?)
            }
        }
    }

    fn circle(&mut self, d: i64) -> Option<i64> {
        if d <= 0 {
            return Some(0);
        }
        if let Some(&v) = self.circles.get(&d) {
            return Some(v);
        }
        let ring = convex_arc_vertices(P::default(), d / 2, ArcSpan::FullCircle)?;
        let v = i64::try_from(ring.sagitta_upper).ok()?.checked_add(d % 2)?;
        self.circles.insert(d, v);
        Some(v)
    }

    fn arc_stroke(&mut self, arc: &Arc, w: i64) -> Option<i64> {
        if w <= 0 {
            return Some(0);
        }
        let cap = self.circle(w)?;
        let (s, e, c) = (scaled(arc.start)?, scaled(arc.end)?, scaled(arc.center)?);
        if s == c || e == c || (s == e && !arc.full_circle) {
            return Some(cap);
        }
        let (r_lo, r_hi) = radii(s, e, c)?;
        let h = w / 2;
        let outer_r = r_lo.checked_add(h)?;
        let inner_r = r_hi - h;
        let slack = (r_hi - r_lo).checked_add(w % 2)?;
        let (outer, inner) = if arc.full_circle {
            let outer = convex_arc_vertices(c, outer_r, ArcSpan::FullCircle)?;
            let inner = if inner_r > 0 {
                Some(concave_arc_vertices(c, inner_r, ArcSpan::FullCircle)?)
            } else {
                None
            };
            (outer, inner)
        } else {
            let os = radial(rel(c, s), h)?;
            let oe = radial(rel(c, e), h)?;
            let outer_span = ArcSpan::Arc {
                arc,
                from: shift(s, os)?,
                to: shift(e, oe)?,
            };
            let outer = convex_arc_vertices(c, outer_r, outer_span)?;
            let inner = if inner_r > 0 {
                let inner_span = ArcSpan::Arc {
                    arc,
                    from: shift(s, neg(os)?)?,
                    to: shift(e, neg(oe)?)?,
                };
                Some(concave_arc_vertices(c, inner_r, inner_span)?)
            } else {
                None
            };
            (outer, inner)
        };
        let sag_inner = match &inner {
            Some(inner) => {
                let d_min = u128::try_from(outer_r)
                    .unwrap_or(0)
                    .saturating_sub(outer.sagitta_upper);
                let rho_max = u128::try_from(inner_r)
                    .unwrap_or(0)
                    .saturating_add(inner.sagitta_upper);
                if rho_max >= d_min {
                    // 条带被整块丢弃，多边形只剩端帽：两者都在圆心 r_hi + h + 1 范围内
                    return r_hi.checked_add(h)?.checked_add(1)?.checked_mul(2);
                }
                i64::try_from(inner.sagitta_upper).ok()?
            }
            None => 0,
        };
        let sag_outer = i64::try_from(outer.sagitta_upper).ok()?;
        let band = sag_outer
            .max(sag_inner)
            .checked_add(slack)?
            .checked_add(2)?;
        Some(band.max(cap))
    }
}

/// h·(p − c) / ⌈|p − c|⌉ 朝 0 截断（与 TASK-013 的端边偏移相同）。
fn radial(v: (i128, i128), h: i64) -> Option<P> {
    let len = i128::try_from(isqrt_floor_ceil(norm2(v)?).1).ok()?;
    if len == 0 {
        return None;
    }
    let h = i128::from(h);
    Some(P {
        x: i64::try_from(v.0.checked_mul(h)? / len).ok()?,
        y: i64::try_from(v.1.checked_mul(h)? / len).ok()?,
    })
}

fn neg(p: P) -> Option<P> {
    Some(P {
        x: p.x.checked_neg()?,
        y: p.y.checked_neg()?,
    })
}

/// region 圆弧离散的最大偏差：凸（r_lo 内接）与凹（r_hi 外切）实际弦高的较大者 + 起止半径差；
/// 顶点链可能经过圆心附近时取 2·r_hi + 弦高。退化圆弧按直线处理，偏差为 0。
fn region_deviation(contours: &[Contour]) -> Option<i64> {
    let mut dev = 0i64;
    for contour in contours {
        for segment in &contour.segments {
            let Segment::Arc(arc) = segment else {
                continue;
            };
            let (s, e, c) = (scaled(arc.start)?, scaled(arc.end)?, scaled(arc.center)?);
            if s == c || e == c || (s == e && !arc.full_circle) {
                continue;
            }
            let (r_lo, r_hi) = radii(s, e, c)?;
            let span = ArcSpan::Arc {
                arc,
                from: s,
                to: e,
            };
            let convex = convex_arc_vertices(c, r_lo, span).map(|v| v.sagitta_upper);
            let concave = concave_arc_vertices(c, r_hi, span).map(|v| v.sagitta_upper);
            let sag = match (convex, concave) {
                (Some(a), Some(b)) => a.max(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => return None,
            };
            let sag = i64::try_from(sag).ok()?;
            let arc_dev = if sag >= r_lo {
                r_hi.checked_mul(2)?.checked_add(sag)?
            } else {
                sag.checked_add(r_hi - r_lo)?
            };
            dev = dev.max(arc_dev);
        }
    }
    Some(dev)
}

// ---------------------------------------------------------------------------
// 基元

/// 图元对路径的基元：核心 ⊕ 半径（直径 / 2），近似核心与真实核心的偏差 ≤ dev。
struct Prim {
    item: u32,
    core: Core,
    /// 直径（缩放单位）。
    diameter: i64,
    /// 偏差上界（缩放单位）。
    dev: i64,
    /// 圆 / 胶囊（核心精确）。
    analytic: bool,
    /// 同时包含近似与真实形状的包围盒。
    bbox: BBox,
}

enum Core {
    /// 点（退化线段）、线段或折线。
    Segs(Vec<Seg>),
    /// 填充多边形。
    Poly(Poly),
}

impl Core {
    fn segments(&self) -> &[Seg] {
        match self {
            Core::Segs(segs) => segs,
            Core::Poly(poly) => &poly.edges,
        }
    }
}

/// 把 Dark 图元拆成基元。region 的填充规则与 compose 相同：有效且 NonZero 与 EvenOdd 面积相同
/// 时为 NonZero，否则按 region_fill（skip 时丢弃）。
fn build_prims(items: &[Item], region_fill: Option<RegionFill>) -> Result<Vec<Prim>, Overflow> {
    let mut prims = Vec::new();
    for (i, item) in (0u32..).zip(items) {
        if item.polarity != Polarity::Dark {
            continue;
        }
        let mut even_odd = false;
        if let (Shape::Region { validity, .. }, Some(fill)) = (&item.shape, region_fill) {
            if ovf(region_needs_fill(item, *validity))? {
                match fill {
                    RegionFill::Skip => continue,
                    RegionFill::EvenOdd => even_odd = true,
                    RegionFill::NonZero => {}
                }
            }
        }
        shape_prims(i, &item.shape, P::default(), even_odd, &mut prims)?;
    }
    Ok(prims)
}

/// region 是否需要 region_fill（与 compose 相同：无效，或 NonZero 与 EvenOdd 面积不同）；
/// 多边形化或布尔运算失败时为 None（此时 compose 已阻断）。certificate 共用。
pub(super) fn region_needs_fill(item: &Item, validity: RegionValidity) -> Option<bool> {
    if validity != RegionValidity::Valid {
        return Some(true);
    }
    let contours = polygonize(item).ok()?.contours;
    let nonzero = fill_area2(contours.clone(), Fill::NonZero).ok()?;
    Some(nonzero != fill_area2(contours, Fill::EvenOdd).ok()?)
}

/// 轮廓按填充规则整理后的两倍面积。
fn fill_area2(contours: Vec<Vec<P>>, fill: Fill) -> Result<i128, Overflow> {
    let subject = CheckedEngineInput::new(contours).map_err(|_| Overflow)?;
    let clip = CheckedEngineInput::new(Vec::new()).map_err(|_| Overflow)?;
    let shapes = overlay_checked(subject, clip, BoolOp::Subject, fill).map_err(|_| Overflow)?;
    ovf(area2_checked(&shapes))
}

/// 一个形状（平移 at，缩放坐标）的基元；无面积的形状不产生基元。
fn shape_prims(
    item: u32,
    shape: &Shape,
    at: P,
    even_odd: bool,
    out: &mut Vec<Prim>,
) -> Result<(), Overflow> {
    let point = |p: Point| ovf(scaled(p).and_then(|p| shift(p, at)));
    let (core, diameter, dev, analytic) = match shape {
        Shape::Circle { center, diameter } if diameter.0 > 0 => {
            let c = point(*center)?;
            (Core::Segs(vec![(c, c)]), ovf(scale(diameter.0))?, 0, true)
        }
        Shape::Stroke { from, to, width } if width.0 > 0 => {
            let segs = vec![(point(*from)?, point(*to)?)];
            (Core::Segs(segs), ovf(scale(width.0))?, 0, true)
        }
        Shape::ArcStroke { arc, width } if width.0 > 0 => {
            let (chain, dev) = ovf(arc_chain(arc, at))?;
            let segs = chain.windows(2).map(|w| (w[0], w[1])).collect();
            (Core::Segs(segs), ovf(scale(width.0))?, dev, false)
        }
        Shape::Polygon { vertices } => {
            let contour = vertices
                .iter()
                .map(|p| point(*p))
                .collect::<Result<Vec<_>, _>>()?;
            if ovf(area2(&contour))? == 0 {
                return Ok(());
            }
            let exact = vec![vec![true; contour.len()]];
            let poly = Poly::with_exact(vec![contour], false, exact);
            (Core::Poly(poly), 0, 0, false)
        }
        Shape::Region { contours, .. } => {
            let (contours, exact, dev) = ovf(region_contours(contours, at))?;
            let empty = if contours.len() == 1 {
                ovf(area2(&contours[0]))? == 0
            } else {
                let fill = if even_odd {
                    Fill::EvenOdd
                } else {
                    Fill::NonZero
                };
                fill_area2(contours.clone(), fill)? == 0
            };
            if empty {
                return Ok(());
            }
            let poly = Poly::with_exact(contours, even_odd, exact);
            (Core::Poly(poly), 0, dev, false)
        }
        Shape::Group { at: g, parts, .. } => {
            let origin = point(*g)?;
            for (exposure, part) in parts.iter() {
                if *exposure == Exposure::On {
                    shape_prims(item, part, origin, even_odd, out)?;
                }
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let vertices = core.segments().iter().flat_map(|&(a, b)| [a, b]);
    let Some(core_box) = vertices.map(point_box).reduce(BBox::union) else {
        return Ok(());
    };
    let grow = ovf((diameter / 2 + diameter % 2).checked_add(dev))?;
    out.push(Prim {
        item,
        core,
        diameter,
        dev,
        analytic,
        bbox: inflate(core_box, grow),
    });
    Ok(())
}

/// 圆弧（平移 at）的内接折线（首尾为圆弧端点）与偏差上界。凸离散在 r_lo 上：折线与真实圆弧
/// （半径介于起止半径之间、扫角单调）同一方向上的径向差 ≤ sagitta_upper + (r_hi − r_lo)；折线可能
/// 经过圆心附近时（sagitta_upper ≥ r_lo）取 2·r_hi + sagitta_upper。退化圆弧（起点或终点与圆心
/// 重合、非整圆且起止点相同）与 TASK-013 一样按直线处理。
fn arc_chain(arc: &Arc, at: P) -> Option<(Vec<P>, i64)> {
    let (s, e, c) = (
        shift(scaled(arc.start)?, at)?,
        shift(scaled(arc.end)?, at)?,
        shift(scaled(arc.center)?, at)?,
    );
    if s == c || e == c || (s == e && !arc.full_circle) {
        return Some((vec![s, e], 0));
    }
    let (r_lo, r_hi) = radii(s, e, c)?;
    let span = ArcSpan::Arc {
        arc,
        from: s,
        to: e,
    };
    let chain = convex_arc_vertices(c, r_lo, span)?;
    let sag = i64::try_from(chain.sagitta_upper).ok()?;
    let dev = if sag >= r_lo {
        r_hi.checked_mul(2)?.checked_add(sag)?
    } else {
        sag.checked_add(r_hi - r_lo)?
    };
    Some((chain.vertices, dev))
}

/// region 轮廓（平移 at）的多边形（圆弧内接离散）、各边是否精确（Segment::Line 的边为 true，圆弧的
/// 弦与隐式闭合边为 false；下标 k 为点 k → 点 k + 1 的边）与最大偏差。
fn region_contours(contours: &[Contour], at: P) -> Option<(Vec<Vec<P>>, EdgeMarks, i64)> {
    let mut out = Vec::with_capacity(contours.len());
    let mut marks = Vec::with_capacity(contours.len());
    let mut dev = 0i64;
    for contour in contours {
        let mut points = vec![shift(scaled(contour.start)?, at)?];
        let mut exact = Vec::new();
        for segment in &contour.segments {
            match segment {
                Segment::Line { to } => {
                    points.push(shift(scaled(*to)?, at)?);
                    exact.push(true);
                }
                Segment::Arc(arc) => {
                    let (chain, d) = arc_chain(arc, at)?;
                    dev = dev.max(d);
                    let skip = usize::from(points.last() == chain.first());
                    exact.extend(std::iter::repeat_n(false, chain.len() - skip));
                    points.extend(chain.into_iter().skip(skip));
                }
            }
        }
        // 最后一点 → 起点
        exact.push(false);
        out.push(points);
        marks.push(exact);
    }
    Some((out, marks, dev))
}

// ---------------------------------------------------------------------------
// 核心距离

/// 两个核心的 2 倍距离界；核心相交时 deep 表示有顶点深入对方 ≥ need2 / 2。
struct CoreDist {
    bound: DistBound,
    deep: bool,
}

/// 核心距离 > limit（缩放单位）时返回 None：调用方只关心 limit 以内的对。
fn core_distance(
    a: &Core,
    b: &Core,
    limit: i64,
    need2: i128,
) -> Result<Option<CoreDist>, Overflow> {
    let found = match (a, b) {
        (Core::Segs(x), Core::Segs(y)) => {
            segs_distance(x, y, limit)?.map(|bound| CoreDist { bound, deep: false })
        }
        (Core::Poly(p), Core::Segs(s)) | (Core::Segs(s), Core::Poly(p)) => {
            poly_segs(p, s, limit, need2)?
        }
        (Core::Poly(p), Core::Poly(q)) => poly_poly(p, q, limit, need2)?,
    };
    Ok(found.filter(|d| within(d.bound, limit)))
}

/// 被包围盒剪掉的线段对距离 > limit；找到的最小值只有 ≤ 2·limit（2 倍单位）时才确定是全局最小。
fn within(bound: DistBound, limit: i64) -> bool {
    bound.ceil <= 2 * u128::try_from(limit).unwrap_or(0)
}

/// 两组线段的最小 2 倍距离；包围盒相距超过 limit 的线段对跳过，全部跳过时为 None。
fn segs_distance(x: &[Seg], y: &[Seg], limit: i64) -> Result<Option<DistBound>, Overflow> {
    let mut best: Option<DistBound> = None;
    for &(a, b) in x {
        let near = inflate(seg_box((a, b)), limit);
        for &(c, d) in y {
            if !boxes_meet(near, seg_box((c, d))) {
                continue;
            }
            let dist = ovf(seg_seg_dist(a, b, c, d, 2))?;
            best = Some(best.map_or(dist, |m| m.min(dist)));
            if dist == DistBound::ZERO {
                return Ok(best);
            }
        }
    }
    Ok(best)
}

/// 多边形边与线段之间的最小 2 倍距离（只看 limit 以内的边）。
fn edge_distance(p: &Poly, s: &[Seg], limit: i64) -> Result<Option<DistBound>, Overflow> {
    let mut best: Option<DistBound> = None;
    for &(a, b) in s {
        for i in p.edges_near(seg_box((a, b)), limit) {
            let (c, d) = p.edges[i];
            let dist = ovf(seg_seg_dist(a, b, c, d, 2))?;
            best = Some(best.map_or(dist, |m| m.min(dist)));
        }
    }
    Ok(best)
}

fn poly_segs(p: &Poly, s: &[Seg], limit: i64, need2: i128) -> Result<Option<CoreDist>, Overflow> {
    let mut touch = false;
    let mut deep = false;
    for &(a, b) in s {
        for v in [a, b] {
            if ovf(p.contains(v))? {
                touch = true;
                deep = deep || p.deep(v, need2)?;
            }
        }
    }
    if touch {
        return Ok(Some(CoreDist {
            bound: DistBound::ZERO,
            deep,
        }));
    }
    // 端点都在外：线段穿过多边形时边距离为 0
    Ok(edge_distance(p, s, limit)?.map(|bound| CoreDist { bound, deep: false }))
}

/// 两侧各有一条精确边相交（闭线段：含端点接触与共线重叠）：真实形状有公共点。
fn exact_contact(p: &Poly, q: &Poly) -> Result<bool, Overflow> {
    let (small, large) = if p.edges.len() <= q.edges.len() {
        (p, q)
    } else {
        (q, p)
    };
    for (k, &(a, b)) in small.edges.iter().enumerate() {
        if !small.exact[k] {
            continue;
        }
        let mut near = large.edges_near(seg_box((a, b)), 0);
        near.sort_unstable();
        for i in near {
            let (c, d) = large.edges[i];
            if large.exact[i] && ovf(segments_intersect(a, b, c, d))? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn poly_poly(p: &Poly, q: &Poly, limit: i64, need2: i128) -> Result<Option<CoreDist>, Overflow> {
    if exact_contact(p, q)? {
        return Ok(Some(CoreDist {
            bound: DistBound::ZERO,
            deep: true,
        }));
    }
    let mut touch = false;
    let mut deep = false;
    for (outer, inner) in [(p, q), (q, p)] {
        for &v in inner.contours.iter().flatten() {
            if ovf(outer.contains(v))? {
                touch = true;
                deep = deep || outer.deep(v, need2)?;
            }
        }
    }
    if !touch {
        'edges: for &(a, b) in &q.edges {
            for i in p.edges_near(seg_box((a, b)), 0) {
                let (c, d) = p.edges[i];
                if ovf(segments_intersect(a, b, c, d))? {
                    touch = true;
                    break 'edges;
                }
            }
        }
    }
    if touch {
        return Ok(Some(CoreDist {
            bound: DistBound::ZERO,
            deep,
        }));
    }
    let (small, large) = if p.edges.len() <= q.edges.len() {
        (p, q)
    } else {
        (q, p)
    };
    Ok(edge_distance(large, &small.edges, limit)?.map(|bound| CoreDist { bound, deep: false }))
}

// ---------------------------------------------------------------------------
// 图元对路径

fn pair_path(input: &SpacingInput<'_>) -> Result<Spacing, Overflow> {
    let prims = build_prims(input.items, input.region_fill)?;
    if prims.len() < 2 {
        return Ok(Spacing::NoPair);
    }
    let boxes: Vec<BBox> = prims.iter().map(|p| p.bbox).collect();
    let index = ItemIndex::new(&boxes);

    // 岛：certain 合并确定相接 / 重叠的对，possible 另外合并间隙下界为 0 的对
    // （certain ⪯ 真实分岛 ⪯ possible）
    let mut islands = UnionFind::new(prims.len());
    let mut possible = UnionFind::new(prims.len());
    for (i, a) in prims.iter().enumerate() {
        for j in index.intersecting(a.bbox) {
            let j = j as usize;
            if j <= i || islands.find(i) == islands.find(j) {
                continue;
            }
            let b = &prims[j];
            let (reach, need2) = pair_terms(a, b)?;
            if let Some(cd) = core_distance(&a.core, &b.core, reach, need2)? {
                if certain_contact(&cd, need2)? {
                    islands.union(i, j);
                    possible.union(i, j);
                } else if possible_contact(a, b, &cd)? {
                    possible.union(i, j);
                }
            }
        }
    }

    // 只有一个岛时没有可比的对（否则搜索半径会一直加倍到整层）
    let first = islands.find(0);
    if (1..prims.len()).all(|i| islands.find(i) == first) {
        return Ok(Spacing::NoPair);
    }

    let extent = ovf(boxes.iter().copied().reduce(BBox::union))?;
    let mut radius = START_RADIUS;
    loop {
        let mut tracker = MinTracker::default();
        for (i, a) in prims.iter().enumerate() {
            for j in index.intersecting(inflate(a.bbox, radius)) {
                let j = j as usize;
                if j <= i || islands.find(i) == islands.find(j) {
                    continue;
                }
                let b = &prims[j];
                let (reach, need2) = pair_terms(a, b)?;
                let limit = ovf(reach.checked_add(radius))?;
                if let Some(cd) = core_distance(&a.core, &b.core, limit, need2)? {
                    let mut candidate = pair_candidate(input, &prims, i, j, &cd)?;
                    // 可能同岛：间隙只能作为下界
                    if possible.find(i) == possible.find(j) {
                        candidate.upper2 = UNBOUNDED2;
                    }
                    tracker.push(candidate);
                }
            }
        }
        if tracker
            .upper2()
            .is_some_and(|u| u <= 2 * i128::from(radius))
            || i128::from(radius) >= span_of(extent)
        {
            let Some(best) = tracker.best() else {
                return Ok(Spacing::NoPair);
            };
            let (a, b) = (&prims[best.pair.0], &prims[best.pair.1]);
            if tracker.upper2() == Some(UNBOUNDED2) {
                return Ok(Spacing::Undecided {
                    a: a.item,
                    b: b.item,
                });
            }
            let location = gap_point(a.core.segments(), b.core.segments(), a.diameter, b.diameter)?;
            let path = input.layer_path;
            let evidence = vec![
                input.items[a.item as usize].origin.pos.to_span(path),
                input.items[b.item as usize].origin.pos.to_span(path),
            ];
            return ovf(tracker.finish(location, evidence)).map(Spacing::Found);
        }
        radius = ovf(radius.checked_mul(2))?;
    }
}

/// 一对基元的核心搜索半径（两侧半径与偏差之和）与“深入”阈值 need2 = 2·(e_a + e_b) − d_a − d_b。
fn pair_terms(a: &Prim, b: &Prim) -> Result<(i64, i128), Overflow> {
    let half = |p: &Prim| p.diameter / 2 + p.diameter % 2;
    let reach = ovf(half(a)
        .checked_add(half(b))
        .and_then(|r| r.checked_add(a.dev))
        .and_then(|r| r.checked_add(b.dev)))?;
    let e2 = 2 * (i128::from(a.dev) + i128::from(b.dev));
    Ok((reach, e2 - i128::from(a.diameter) - i128::from(b.diameter)))
}

/// 真实形状确定相接或重叠：间隙上界 ≤ 0（核心 2 倍距离 + need2 ≤ 0），或核心相交且有顶点深入。
fn certain_contact(cd: &CoreDist, need2: i128) -> Result<bool, Overflow> {
    if cd.bound == DistBound::ZERO {
        return Ok(need2 <= 0 || cd.deep);
    }
    Ok(ovf(i128::try_from(cd.bound.ceil).ok())? + need2 <= 0)
}

/// 真实形状可能相接：间隙下界 max(0, ⌊X⌋ − d_a − d_b) − 2·(e_a + e_b) ≤ 0。
fn possible_contact(a: &Prim, b: &Prim, cd: &CoreDist) -> Result<bool, Overflow> {
    let diameters = i128::from(a.diameter) + i128::from(b.diameter);
    let e2 = 2 * (i128::from(a.dev) + i128::from(b.dev));
    let floor = ovf(i128::try_from(cd.bound.floor).ok())? - diameters;
    Ok(floor.max(0) - e2 <= 0)
}

/// 一对基元的间隙候选（2 倍缩放单位）：近似间隙 G = max(0, X − d_a − d_b)，真实值 ∈
/// [max(0, G − E), G + E]，E = 2·(e_a + e_b)。
fn pair_candidate(
    input: &SpacingInput<'_>,
    prims: &[Prim],
    i: usize,
    j: usize,
    cd: &CoreDist,
) -> Result<Candidate, Overflow> {
    let (a, b) = (&prims[i], &prims[j]);
    let diameters = i128::from(a.diameter) + i128::from(b.diameter);
    let e2 = 2 * (i128::from(a.dev) + i128::from(b.dev));
    let floor = ovf(i128::try_from(cd.bound.floor).ok())? - diameters;
    let ceil = ovf(i128::try_from(cd.bound.ceil).ok())? - diameters;
    let (floor2, exact) = if ceil <= 0 {
        (0, true)
    } else {
        (floor, cd.bound.is_exact())
    };
    let (oa, ob) = (
        &input.items[a.item as usize].origin,
        &input.items[b.item as usize].origin,
    );
    Ok(Candidate {
        floor2,
        exact,
        lower2: (floor2 - e2).max(0),
        upper2: ceil.max(0) + e2,
        kind: BoundKind::Proven,
        method: if a.analytic && b.analytic {
            "analytic"
        } else {
            "polygon_e6"
        },
        key: [
            u64::from(oa.object),
            u64::from(oa.instance),
            u64::from(ob.object),
            u64::from(ob.instance),
            i as u64,
            j as u64,
        ],
        pair: (i, j),
    })
}

/// 两组线段之间最近的一对点（缩放坐标）与其 2 倍距离。
fn closest_pair(x: &[Seg], y: &[Seg]) -> Result<(DistBound, P, P), Overflow> {
    let mut best: Option<(DistBound, P, P)> = None;
    for &(a, b) in x {
        for &(c, d) in y {
            let tries = [
                (a, (c, d), false),
                (b, (c, d), false),
                (c, (a, b), true),
                (d, (a, b), true),
            ];
            for (p, (s0, s1), flip) in tries {
                let dist = ovf(point_seg_dist(p, s0, s1, 2))?;
                if best.as_ref().is_none_or(|(m, _, _)| dist < *m) {
                    let foot = project(p, s0, s1)?;
                    best = Some(if flip {
                        (dist, foot, p)
                    } else {
                        (dist, p, foot)
                    });
                }
            }
        }
    }
    ovf(best)
}

/// 最近点连线上、按两侧直径偏移后的间隙中点（nm）。
fn gap_point(x: &[Seg], y: &[Seg], da: i64, db: i64) -> Result<Point, Overflow> {
    let (dist, pa, pb) = closest_pair(x, y)?;
    // pa + (pb − pa)·t，t = (X + d_a − d_b) / (2X)，X 为 2 倍距离
    let x2 = ovf(i128::try_from(dist.floor).ok())?;
    let at = if x2 == 0 {
        pa
    } else {
        let t_num = (x2 + i128::from(da) - i128::from(db)).clamp(0, 2 * x2);
        let lerp = |u: i64, v: i64| -> Result<i64, Overflow> {
            let d = ovf((i128::from(v) - i128::from(u)).checked_mul(t_num))?;
            let off = ovf(div_round_half_even(d, 2 * x2))?;
            ovf(i64::try_from(i128::from(u) + off).ok())
        };
        P {
            x: lerp(pa.x, pb.x)?,
            y: lerp(pa.y, pb.y)?,
        }
    };
    ovf(unscale(at))
}

/// p 在线段 ab 上的垂足（夹在线段内，四舍五入到整数）。
fn project(p: P, a: P, b: P) -> Result<P, Overflow> {
    let e = rel(a, b);
    let w = rel(a, p);
    let len2 = ovf(norm2(e).and_then(|v| i128::try_from(v).ok()))?;
    if len2 == 0 {
        return Ok(a);
    }
    let t = ovf(w
        .0
        .checked_mul(e.0)
        .zip(w.1.checked_mul(e.1))
        .and_then(|(x, y)| x.checked_add(y)))?
    .clamp(0, len2);
    let along = |a0: i64, e0: i128| -> Result<i64, Overflow> {
        let off = ovf(e0.checked_mul(t).and_then(|n| div_round_half_even(n, len2)))?;
        ovf(i64::try_from(i128::from(a0) + off).ok())
    };
    Ok(P {
        x: along(a.x, e.0)?,
        y: along(a.y, e.1)?,
    })
}

// ---------------------------------------------------------------------------
// 布尔路径

fn boolean_path(input: &SpacingInput<'_>) -> Result<Spacing, Overflow> {
    let shapes: Vec<Poly> = input
        .shapes
        .iter()
        .map(|s| {
            let mut contours = vec![s.outer.clone()];
            contours.extend(s.holes.iter().cloned());
            Poly::new(contours, false)
        })
        .collect();
    if shapes.len() < 2 {
        return Ok(Spacing::NoPair);
    }
    let boxes: Vec<BBox> = shapes
        .iter()
        .map(|s| ovf(s.bbox))
        .collect::<Result<_, _>>()?;
    let index = ItemIndex::new(&boxes);
    let s = deviation(input.items)?;
    let d_emp = i128::from(ovf(scale(D_EMP_NM))?);
    // 两个岛的边界都可能在真实边界的任一侧：每侧 2·(s + D)，2 倍单位
    let widen = 4 * (i128::from(s) + d_emp);
    let extent = ovf(boxes.iter().copied().reduce(BBox::union))?;
    let mut radius = START_RADIUS;
    loop {
        let mut tracker = MinTracker::default();
        for i in 0..shapes.len() {
            for j in index.intersecting(inflate(boxes[i], radius)) {
                let j = j as usize;
                if j <= i {
                    continue;
                }
                let found = poly_poly(&shapes[i], &shapes[j], radius, 0)?
                    .filter(|d| within(d.bound, radius));
                let Some(cd) = found else {
                    continue;
                };
                let floor = ovf(i128::try_from(cd.bound.floor).ok())?;
                let ceil = ovf(i128::try_from(cd.bound.ceil).ok())?;
                tracker.push(Candidate {
                    floor2: floor,
                    exact: cd.bound.is_exact(),
                    lower2: (floor - widen).max(0),
                    upper2: ceil + widen,
                    kind: BoundKind::Empirical,
                    method: "boolean_e6",
                    key: [i as u64, j as u64, 0, 0, 0, 0],
                    pair: (i, j),
                });
            }
        }
        if tracker
            .upper2()
            .is_some_and(|u| u <= 2 * i128::from(radius))
            || i128::from(radius) >= span_of(extent)
        {
            let Some(best) = tracker.best() else {
                return Ok(Spacing::NoPair);
            };
            let (a, b) = (&shapes[best.pair.0], &shapes[best.pair.1]);
            let (_, pa, pb) = closest_pair(&a.edges, &b.edges)?;
            let location = gap_point(&a.edges, &b.edges, 0, 0)?;
            let evidence = covering_items(input, [pa, pb])?;
            return ovf(tracker.finish(location, evidence)).map(Spacing::Found);
        }
        radius = ovf(radius.checked_mul(2))?;
    }
}

/// 布尔路径的证据：包围盒含两个最近点的 Dark 图元中下标最小者（各一个）。
fn covering_items(input: &SpacingInput<'_>, points: [P; 2]) -> Result<Vec<Span>, Overflow> {
    let mut spans = Vec::new();
    for p in points {
        let q = BBox::from_point(ovf(unscale(p))?);
        let found = input
            .items
            .iter()
            .find(|item| item.polarity == Polarity::Dark && boxes_meet(item.bbox(), q));
        if let Some(item) = found {
            spans.push(item.origin.pos.to_span(input.layer_path));
        }
    }
    Ok(spans)
}

/// 布尔路径的偏差上界（缩放单位）：全部图元（不分极性）偏差的最大值。
fn deviation(items: &[Item]) -> Result<i64, Overflow> {
    let mut dev = Deviations::default();
    let mut s = 0i64;
    for item in items {
        s = s.max(ovf(dev.of(&item.shape))?);
    }
    Ok(s)
}

// ---------------------------------------------------------------------------

/// 带路径压缩与按大小合并的并查集（只用于判断是否同岛）。
struct UnionFind {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> UnionFind {
        UnionFind {
            parent: (0..n).collect(),
            size: vec![1; n],
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (mut a, mut b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        if self.size[a] < self.size[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        self.size[a] += self.size[b];
    }
}

#[cfg(test)]
mod tests {
    use copperlens_geom::distance::contour_edges;

    use super::{Poly, P};

    #[test]
    fn with_exact_skips_zero_length_edges_in_step() {
        let p = |x: i64, y: i64| P { x, y };
        // 重复点 (10, 0) 与首尾重复的 (0, 0) 产生两条零长度边
        let contour = vec![p(0, 0), p(10, 0), p(10, 0), p(10, 10), p(0, 10), p(0, 0)];
        let exact = vec![true, false, false, true, false, true];
        let poly = Poly::with_exact(vec![contour.clone()], false, vec![exact]);
        let edges: Vec<_> = contour_edges(&contour).collect();
        assert_eq!(poly.edges, edges);
        assert_eq!(poly.exact.len(), poly.edges.len());
        // 0→1 true；1→2 零长度跳过；2→3 false；3→4 true；4→5 false；5→0 零长度跳过
        assert_eq!(poly.exact, [true, false, true, false]);
        let plain = Poly::new(vec![contour], false);
        assert_eq!(plain.exact, [false; 4]);
    }
}
