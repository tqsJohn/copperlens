//! 距离原语（由 engine measure/spacing.rs 迁入，DEF-G1）。
//!
//! 缩放坐标（[`SCALE_S`]）上的整数 checked 几何：坐标换算与包围盒、填充多边形 [`Poly`]、TASK-013
//! 多边形的偏差上界 [`Deviations`]、图元对路径的基元 [`Prim`] 与核心距离、分岛扫描
//! [`prim_islands`]、最近点 [`closest_pair`] 与间隙中点 [`gap_point_from`]，以及布尔路径的 possible
//! 分岛 [`boolean_possible_islands`] 与外扩偏差 [`outward_deviation`]。溢出统一为 [`Overflow`]。
//! 另有钻孔 owner 判定（hole_to_copper 与 annular 共用）：[`hole_ownership`]。

use std::collections::HashMap;

use copperlens_model::graphics::{Arc, BBox, Contour, Polarity, RegionValidity, Segment};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::div_round_half_even;

use crate::area::area2_checked;
use crate::boolean::compose::RegionFill;
use crate::boolean::{overlay_checked, BoolOp, Fill};
use crate::distance::{
    isqrt_floor_ceil, orient, point_seg_dist, point_seg_dist2, seg_seg_dist, segments_intersect,
    Dist2, DistBound,
};
use crate::expand::{Exposure, Item, Shape};
use crate::flatten::{concave_arc_vertices, convex_arc_vertices, ArcSpan};
use crate::index::{inflate, ItemIndex};
use crate::polygon::{polygonize, ScaledPoint, ScaledShape, SCALE_S};
use crate::precheck::CheckedEngineInput;

pub type P = ScaledPoint;
pub type Seg = (P, P);

/// 每个轮廓各边是否精确（见 [`Poly::with_exact`]）。
type EdgeMarks = Vec<Vec<bool>>;

/// 多边形边数超过它时建边索引。
const EDGE_INDEX_MIN: usize = 32;

/// 不参与上界的候选的 upper2（可能接触的对）。
pub const UNBOUNDED2: i128 = i128::MAX / 8;

/// 整数运算溢出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overflow;

pub fn ovf<T>(v: Option<T>) -> Result<T, Overflow> {
    v.ok_or(Overflow)
}

/// 包围盒较长边的边长。
pub fn span_of(b: BBox) -> i128 {
    (i128::from(b.max.x.0) - i128::from(b.min.x.0))
        .max(i128::from(b.max.y.0) - i128::from(b.min.y.0))
}

pub fn has_off_parts(shape: &Shape) -> bool {
    match shape {
        Shape::Group { parts, .. } => parts
            .iter()
            .any(|(e, s)| *e == Exposure::Off || has_off_parts(s)),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// 坐标工具（annular 共用）

pub fn scale(v: i64) -> Option<i64> {
    v.checked_mul(SCALE_S)
}

/// nm 点 → 缩放坐标。
pub fn scaled(p: Point) -> Option<P> {
    Some(P {
        x: scale(p.x.0)?,
        y: scale(p.y.0)?,
    })
}

pub fn shift(p: P, d: P) -> Option<P> {
    Some(P {
        x: p.x.checked_add(d.x)?,
        y: p.y.checked_add(d.y)?,
    })
}

/// 缩放坐标 → nm（round-half-even）。
pub fn unscale(p: P) -> Option<Point> {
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
pub fn point_box(p: P) -> BBox {
    BBox::from_point(Point {
        x: Nm(p.x),
        y: Nm(p.y),
    })
}

pub fn seg_box((a, b): Seg) -> BBox {
    point_box(a).union(point_box(b))
}

pub fn boxes_meet(a: BBox, b: BBox) -> bool {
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

/// 填充多边形（缩放坐标）：填充规则、各轮廓的边、各边是否精确与（边数多时的）边索引。零长度边跳过；
/// 至少有两个不同点的轮廓，每个顶点都是一条边的起点，所以不另存轮廓（只有一个点的退化轮廓没有边，
/// 也不参与顶点包含检测）。
pub struct Poly {
    even_odd: bool,
    pub edges: Vec<Seg>,
    /// 与 edges 一一对应：该边就是真实边界的一段（坐标精确），不是圆弧的弦。
    exact: Vec<bool>,
    index: Option<ItemIndex>,
    bbox: Option<BBox>,
}

impl Poly {
    /// 全部边都不标为精确（annular、布尔路径）。
    pub fn new(contours: Vec<Vec<P>>, even_odd: bool) -> Poly {
        Poly::with_exact(contours, even_odd, Vec::new())
    }

    /// exact[c][k] 标记 contours[c][k] → contours[c][(k + 1) % n] 这条边（缺省为 false）；零长度边
    /// 与 contour_edges 一样跳过，edges 与 exact 保持一一对应。
    pub fn with_exact(contours: Vec<Vec<P>>, even_odd: bool, exact: Vec<Vec<bool>>) -> Poly {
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
            even_odd,
            edges,
            exact: flags,
            index,
            bbox,
        }
    }

    /// 全部边的包围盒；没有边时为 None。
    pub fn bbox(&self) -> Option<BBox> {
        self.bbox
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
    pub fn edges_near(&self, b: BBox, r: i64) -> Vec<usize> {
        self.candidates(inflate(b, r))
    }

    /// p 在多边形内或边上（环绕数只统计与向右水平射线相交的边）。
    pub fn contains(&self, p: P) -> Option<bool> {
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
    pub fn boundary_distance(&self, p: P) -> Option<DistBound> {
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
// 钻孔 owner（hole_to_copper 与 annular 共用）

/// 钻孔对一个铜形状的 owner 关系（与孔类别无关）；rmax2 为包住锚点的孔轮廓到孔中心线距离上界的 2 倍（缩放单位）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleOwnership {
    /// 锚点在形状内或边上。
    Contains,
    /// 孔轮廓整个在放量下端的钻孔内：自家焊环。
    PadHole {
        rmax2: i128,
    },
    /// 孔轮廓介于放量上下端之间：可能是自家焊环。
    Possible {
        rmax2: i128,
    },
    Foreign,
}

/// anchor 在外轮廓内（含边上）且被某个孔轮廓包住时，该孔轮廓的下标（同一形状的孔轮廓互不嵌套，至多一个）。
pub fn enclosing_hole(shape: &ScaledShape, anchor: P) -> Result<Option<usize>, Overflow> {
    let encloses = |contour: &[P]| ovf(Poly::new(vec![contour.to_vec()], false).contains(anchor));
    if !encloses(&shape.outer)? {
        return Ok(None);
    }
    for (k, hole) in shape.holes.iter().enumerate() {
        if encloses(hole)? {
            return Ok(Some(k));
        }
    }
    Ok(None)
}

/// 孔轮廓到孔中心线的距离上界的 2 倍：每条轮廓边（k → k + 1，含闭合边）取 min_段 max(⌈d(u, 段)⌉, ⌈d(v, 段)⌉)（两端点须落在同一段的胶囊内），再对全部边取最大。centerline 非空（空时 Err(Overflow)）。
pub fn contour_rmax2(contour: &[P], centerline: &[Seg]) -> Result<i128, Overflow> {
    if centerline.is_empty() {
        return Err(Overflow);
    }
    let n = contour.len();
    let mut rmax = 0u128;
    for k in 0..n {
        let (u, v) = (contour[k], contour[(k + 1) % n]);
        // 胶囊凸：两端点都在某一段的胶囊内，整条边就在该胶囊内（胶囊并集不凸，不能分段取）
        let mut edge = u128::MAX;
        for &(a, b) in centerline {
            let du = ovf(point_seg_dist(u, a, b, 1))?.ceil;
            let dv = ovf(point_seg_dist(v, a, b, 1))?.ceil;
            edge = edge.min(du.max(dv));
        }
        rmax = rmax.max(edge);
    }
    ovf(i128::try_from(rmax).ok().and_then(|r| r.checked_mul(2)))
}

/// 三分 owner：core 为形状的填充核心（Core::Poly；Core::Segs 视为不含 anchor）；centerline 为 None（含圆弧段的路由）时孔轮廓规则不适用。r_lo2 / r_hi2 为放量下端 / 上端孔径（2 倍半径），slack2 = 2·slack，均为 2 倍缩放单位。
pub fn hole_ownership(
    shape: &ScaledShape,
    core: &Core,
    anchor: P,
    centerline: Option<&[Seg]>,
    r_lo2: i128,
    r_hi2: i128,
    slack2: i128,
) -> Result<HoleOwnership, Overflow> {
    if let Core::Poly(poly) = core {
        if ovf(poly.contains(anchor))? {
            return Ok(HoleOwnership::Contains);
        }
    }
    let Some(centerline) = centerline else {
        return Ok(HoleOwnership::Foreign);
    };
    let Some(k) = enclosing_hole(shape, anchor)? else {
        return Ok(HoleOwnership::Foreign);
    };
    let rmax2 = contour_rmax2(&shape.holes[k], centerline)?;
    let within = |r2: i128| ovf(r2.checked_add(slack2)).map(|limit| rmax2 <= limit);
    Ok(if within(r_lo2)? {
        HoleOwnership::PadHole { rmax2 }
    } else if within(r_hi2)? {
        HoleOwnership::Possible { rmax2 }
    } else {
        HoleOwnership::Foreign
    })
}

// ---------------------------------------------------------------------------
// TASK-013 多边形的偏差上界（布尔路径与 annular 共用）

/// TASK-013 多边形与真实形状之间（双向、同方向径向）的偏差上界，缩放单位；整圆按直径缓存。
///
/// 圆 / 胶囊为内接整圆的实际弦高 + 奇数直径余量；圆弧 stroke 用与 TASK-013 相同的内外顶点链的
/// 实际弦高 + 起止半径差 + 奇数线宽余量 + 2（端边与径向线的横向偏差 < √2），条带被丢弃时为整个
/// 外接圆直径；region 的圆弧取凸 / 凹两种离散实际弦高的较大者 + 起止半径差；多边形为 0；Group 为
/// 各部件的最大值 + 局部合成的布尔取整 group_slack（由调用方给出）。
pub struct Deviations {
    circles: HashMap<i64, i64>,
    group_slack: i64,
}

impl Deviations {
    /// group_slack：Group 局部合成的布尔取整（缩放单位），加在各部件偏差的最大值上。
    pub fn new(group_slack: i64) -> Deviations {
        Deviations {
            circles: HashMap::new(),
            group_slack,
        }
    }

    /// 溢出时返回 None。
    pub fn of(&mut self, shape: &Shape) -> Option<i64> {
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
                dev.checked_add(self.group_slack)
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
pub fn region_deviation(contours: &[Contour]) -> Option<i64> {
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
pub struct Prim {
    pub item: u32,
    pub core: Core,
    /// 直径（缩放单位）。
    pub diameter: i64,
    /// 偏差上界（缩放单位）。
    pub dev: i64,
    /// 圆 / 胶囊（核心精确）。
    pub analytic: bool,
    /// 同时包含近似与真实形状的包围盒。
    pub bbox: BBox,
    /// 真实核心上的精确点（Gerber 坐标本身）：圆的圆心、直线的两端、圆弧 stroke 的起止点；
    /// 多边形与 region 没有。
    pub anchors: Vec<P>,
}

pub enum Core {
    /// 点（退化线段）、线段或折线。
    Segs(Vec<Seg>),
    /// 填充多边形。
    Poly(Poly),
}

impl Core {
    pub fn segments(&self) -> &[Seg] {
        self.side().segs()
    }

    pub fn side(&self) -> Side<'_> {
        match self {
            Core::Segs(segs) => Side::Segs(segs),
            Core::Poly(poly) => Side::Poly(poly),
        }
    }
}

/// [`closest_pair`] 的一侧：线段组，或多边形（边即线段，可经边索引查询）。
#[derive(Clone, Copy)]
pub enum Side<'a> {
    Segs(&'a [Seg]),
    Poly(&'a Poly),
}

impl<'a> Side<'a> {
    fn segs(self) -> &'a [Seg] {
        match self {
            Side::Segs(segs) => segs,
            Side::Poly(poly) => &poly.edges,
        }
    }
}

/// 把 Dark 图元拆成基元。region 的填充规则与 compose 相同：有效且 NonZero 与 EvenOdd 面积相同
/// 时为 NonZero，否则按 region_fill（skip 时丢弃）。
pub fn build_prims(items: &[Item], region_fill: Option<RegionFill>) -> Result<Vec<Prim>, Overflow> {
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
pub fn region_needs_fill(item: &Item, validity: RegionValidity) -> Option<bool> {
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
    let mut anchors = Vec::new();
    let (core, diameter, dev, analytic) = match shape {
        Shape::Circle { center, diameter } if diameter.0 > 0 => {
            let c = point(*center)?;
            anchors.push(c);
            (Core::Segs(vec![(c, c)]), ovf(scale(diameter.0))?, 0, true)
        }
        Shape::Stroke { from, to, width } if width.0 > 0 => {
            let (f, t) = (point(*from)?, point(*to)?);
            anchors.extend([f, t]);
            (Core::Segs(vec![(f, t)]), ovf(scale(width.0))?, 0, true)
        }
        Shape::ArcStroke { arc, width } if width.0 > 0 => {
            let (chain, dev) = ovf(arc_chain(arc, at))?;
            anchors.extend([point(arc.start)?, point(arc.end)?]);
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
        anchors,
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
pub struct CoreDist {
    pub bound: DistBound,
    pub deep: bool,
}

/// 核心距离 > limit（缩放单位）时返回 None：调用方只关心 limit 以内的对。
pub fn core_distance(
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
        (Core::Poly(p), Core::Poly(q)) => poly_poly(p, q, limit, need2, false)?,
    };
    Ok(found.filter(|d| within(d.bound, limit)))
}

/// 被包围盒剪掉的线段对距离 > limit；找到的最小值只有 ≤ 2·limit（2 倍单位）时才确定是全局最小。
pub fn within(bound: DistBound, limit: i64) -> bool {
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

/// 两个多边形的 2 倍距离界（接触时为 0，deep 表示有顶点深入对方 ≥ need2 / 2）。disjoint 表示两者
/// 内部不相交（同一次布尔运算输出的不同形状）：不会有顶点落在对方内部，接触时边距离就是 0，所以
/// 只算边距离。否则顶点包含只检查落在对方包围盒内的顶点（经边索引取边的起点，见 [`Poly`]），边相交
/// 遍历边数较少的一侧、查询较多一侧的索引。
pub fn poly_poly(
    p: &Poly,
    q: &Poly,
    limit: i64,
    need2: i128,
    disjoint: bool,
) -> Result<Option<CoreDist>, Overflow> {
    if exact_contact(p, q)? {
        return Ok(Some(CoreDist {
            bound: DistBound::ZERO,
            deep: true,
        }));
    }
    let (small, large) = if p.edges.len() <= q.edges.len() {
        (p, q)
    } else {
        (q, p)
    };
    if !disjoint {
        let mut touch = false;
        let mut deep = false;
        for (outer, inner) in [(p, q), (q, p)] {
            let (Some(outer_box), Some(inner_box)) = (outer.bbox, inner.bbox) else {
                continue;
            };
            if !boxes_meet(outer_box, inner_box) {
                continue;
            }
            for i in inner.candidates(outer_box) {
                let v = inner.edges[i].0;
                if ovf(outer.contains(v))? {
                    touch = true;
                    deep = deep || outer.deep(v, need2)?;
                }
            }
        }
        if !touch {
            'edges: for &(a, b) in &small.edges {
                for i in large.edges_near(seg_box((a, b)), 0) {
                    let (c, d) = large.edges[i];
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
    }
    Ok(edge_distance(large, &small.edges, limit)?.map(|bound| CoreDist { bound, deep: false }))
}

/// [`prim_islands`] 的结果：certain 只合并确定相接 / 重叠的对，possible 另外合并间隙下界为 0 的对
/// （certain ⪯ 真实分岛 ⪯ possible）。
pub struct Islands {
    pub certain: UnionFind,
    pub possible: UnionFind,
}

/// 分岛扫描的结果：完成，或核心距离求值次数超过 pair_max。
pub enum IslandScan {
    Done(Islands),
    BudgetExceeded,
}

/// 图元对路径的岛：对 index 中包围盒相交、certain 中尚不同岛的每一对基元求值一次（evals 加 1，
/// 超过 pair_max 时返回 BudgetExceeded）。evals 由调用方持有，之后的求值继续累加同一计数。
pub fn prim_islands(
    prims: &[Prim],
    index: &ItemIndex,
    pair_max: u64,
    evals: &mut u64,
) -> Result<IslandScan, Overflow> {
    let mut islands = UnionFind::new(prims.len());
    let mut possible = UnionFind::new(prims.len());
    for (i, a) in prims.iter().enumerate() {
        for j in index.intersecting(a.bbox) {
            let j = j as usize;
            if j <= i || islands.find(i) == islands.find(j) {
                continue;
            }
            *evals += 1;
            if *evals > pair_max {
                return Ok(IslandScan::BudgetExceeded);
            }
            let b = &prims[j];
            if anchors_touch(a, b)? {
                islands.union(i, j);
                possible.union(i, j);
                continue;
            }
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
    Ok(IslandScan::Done(Islands {
        certain: islands,
        possible,
    }))
}

/// 一对基元的核心搜索半径（两侧半径与偏差之和）与“深入”阈值 need2 = 2·(e_a + e_b) − d_a − d_b。
pub fn pair_terms(a: &Prim, b: &Prim) -> Result<(i64, i128), Overflow> {
    let half = |p: &Prim| p.diameter / 2 + p.diameter % 2;
    let reach = ovf(half(a)
        .checked_add(half(b))
        .and_then(|r| r.checked_add(a.dev))
        .and_then(|r| r.checked_add(b.dev)))?;
    let e2 = 2 * (i128::from(a.dev) + i128::from(b.dev));
    Ok((reach, e2 - i128::from(a.diameter) - i128::from(b.diameter)))
}

/// 精确锚点证明真实形状相接或重叠（与近似核心的偏差无关）：两侧各有一个锚点相距
/// ≤ (d_a + d_b) / 2，或一侧的锚点到另一侧精确核心（圆 / 胶囊）的距离 ≤ (d_a + d_b) / 2。
/// 锚点在真实核心上，以它为圆心、半径为半线宽的圆盘属于真实形状。
pub fn anchors_touch(a: &Prim, b: &Prim) -> Result<bool, Overflow> {
    let reach = i128::from(a.diameter) + i128::from(b.diameter);
    let reach2 = ovf(reach.checked_mul(reach))?;
    for &u in &a.anchors {
        for &v in &b.anchors {
            let d2 = ovf(norm2(rel(u, v)).and_then(|d| i128::try_from(d).ok()))?;
            if ovf(d2.checked_mul(4))? <= reach2 {
                return Ok(true);
            }
        }
    }
    for (x, y) in [(a, b), (b, a)] {
        if !y.analytic {
            continue;
        }
        for &u in &x.anchors {
            for &(s0, s1) in y.core.segments() {
                let d = ovf(point_seg_dist(u, s0, s1, 2))?;
                if ovf(i128::try_from(d.ceil).ok())? <= reach {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// 真实形状确定相接或重叠：间隙上界 ≤ 0（核心 2 倍距离 + need2 ≤ 0），或核心相交且有顶点深入。
pub fn certain_contact(cd: &CoreDist, need2: i128) -> Result<bool, Overflow> {
    if cd.bound == DistBound::ZERO {
        return Ok(need2 <= 0 || cd.deep);
    }
    Ok(ovf(i128::try_from(cd.bound.ceil).ok())? + need2 <= 0)
}

/// 真实形状可能相接：间隙下界 max(0, ⌊X⌋ − d_a − d_b) − 2·(e_a + e_b) ≤ 0。
pub fn possible_contact(a: &Prim, b: &Prim, cd: &CoreDist) -> Result<bool, Overflow> {
    let diameters = i128::from(a.diameter) + i128::from(b.diameter);
    let e2 = 2 * (i128::from(a.dev) + i128::from(b.dev));
    let floor = ovf(i128::try_from(cd.bound.floor).ok())? - diameters;
    Ok(floor.max(0) - e2 <= 0)
}

/// [`closest_pair`] 的初始搜索范围（缩放单位）：⌈bound.ceil / 2⌉ + 1；最佳对的核心距离未知时为
/// i64::MAX（全部线段对）。
pub fn search_limit(bound: Option<DistBound>) -> i64 {
    bound
        .and_then(|b| i64::try_from(b.ceil.div_ceil(2)).ok())
        .and_then(|r| r.checked_add(1))
        .unwrap_or(i64::MAX)
}

/// 两组线段之间最近的一对点（缩放坐标）与其 2 倍距离。结果（含平局选择）与按 x 外层、y 内层全量
/// 扫描、严格 `<` 更新相同：只求值包围盒相距 ≤ limit 的线段对，并按 (x 下标, y 下标) 的原顺序求值。
/// 被剪掉的对真实距离 > limit，2 倍距离的 floor ≥ 2·limit；所以找到的最小值 ceil < 2·limit 时，
/// 它就是全局最小，且全量扫描中首个达到它的对一定在候选中。否则 limit 加倍重试，直到候选覆盖全部
/// 线段对。
pub fn closest_pair(x: Side<'_>, y: Side<'_>, limit: i64) -> Result<(DistBound, P, P), Overflow> {
    let (xs, ys) = (x.segs(), y.segs());
    let total = xs.len().saturating_mul(ys.len());
    let mut limit = limit.max(0);
    loop {
        let pairs = near_pairs(x, y, limit);
        let full = pairs.len() == total;
        let found = scan_pairs(xs, ys, pairs)?;
        let reach2 = 2 * u128::try_from(limit).unwrap_or(0);
        match found {
            Some(best) if full || best.0.ceil < reach2 => return Ok(best),
            None if full => return Err(Overflow),
            _ => limit = limit.saturating_mul(2).max(1),
        }
    }
}

/// 包围盒相距 ≤ limit 的线段对 (x 下标, y 下标)，升序。多边形一侧经边索引查询（两侧都是多边形时
/// 遍历边数较少的一侧）。
fn near_pairs(x: Side<'_>, y: Side<'_>, limit: i64) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let query = |poly: &Poly, segs: &[Seg], swap: bool, pairs: &mut Vec<(usize, usize)>| {
        for (k, &s) in segs.iter().enumerate() {
            let near = poly.edges_near(seg_box(s), limit).into_iter();
            pairs.extend(near.map(|e| if swap { (e, k) } else { (k, e) }));
        }
    };
    match (x, y) {
        (Side::Poly(p), Side::Poly(q)) if p.edges.len() > q.edges.len() => {
            query(p, &q.edges, true, &mut pairs);
        }
        (_, Side::Poly(q)) => query(q, x.segs(), false, &mut pairs),
        (Side::Poly(p), Side::Segs(ys)) => query(p, ys, true, &mut pairs),
        (Side::Segs(xs), Side::Segs(ys)) => {
            for (xi, &a) in xs.iter().enumerate() {
                let near = inflate(seg_box(a), limit);
                let hits = ys.iter().enumerate();
                pairs.extend(
                    hits.filter(|&(_, &b)| boxes_meet(near, seg_box(b)))
                        .map(|(yi, _)| (xi, yi)),
                );
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// 按给定顺序求值线段对：每对检查 4 个端点到对方线段的距离，严格 `<` 时更新。
fn scan_pairs(
    xs: &[Seg],
    ys: &[Seg],
    pairs: Vec<(usize, usize)>,
) -> Result<Option<(DistBound, P, P)>, Overflow> {
    let mut best: Option<(DistBound, P, P)> = None;
    for (xi, yi) in pairs {
        let ((a, b), (c, d)) = (xs[xi], ys[yi]);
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
    Ok(best)
}

/// 最近点 pa、pb（2 倍距离 dist）连线上、按两侧直径偏移后的间隙中点（nm）。
pub fn gap_point_from(dist: DistBound, pa: P, pb: P, da: i64, db: i64) -> Result<Point, Overflow> {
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
// 布尔路径（compose 输出的形状）

/// compose 输出的每个形状（外轮廓 + 孔）为一个填充多边形（NonZero）。
pub fn shape_polys(shapes: &[ScaledShape]) -> Vec<Poly> {
    shapes
        .iter()
        .map(|s| {
            let mut contours = vec![s.outer.clone()];
            contours.extend(s.holes.iter().cloned());
            Poly::new(contours, false)
        })
        .collect()
}

/// [`boolean_possible_islands`] 的结果：完成（possible 分岛），或边距离求值次数超过 pair_max。
pub enum PossibleScan {
    Done(UnionFind),
    BudgetExceeded,
}

/// 布尔路径的 possible 分岛：两个形状的 2 倍边距离下界 ≤ widen2（放宽后间隙下界为 0）时真实形状
/// 可能相接，合并为同一 possible 岛（真实分岛 ⪯ possible）。widen2 为两侧对称放宽量
/// 4·(s + D)（2 倍单位）。只对包围盒相距 ≤ widen2 / 2 + 1、possible 中尚不同岛的对求值一次
/// （evals 加 1，超过 pair_max 时返回 BudgetExceeded）；evals 由调用方持有并继续累加。
pub fn boolean_possible_islands(
    polys: &[Poly],
    boxes: &[BBox],
    index: &ItemIndex,
    widen2: i128,
    pair_max: u64,
    evals: &mut u64,
) -> Result<PossibleScan, Overflow> {
    let reach = ovf(i64::try_from(widen2 / 2)
        .ok()
        .and_then(|r| r.checked_add(1)))?;
    let mut possible = UnionFind::new(polys.len());
    for (i, &b) in boxes.iter().enumerate() {
        for j in index.intersecting(inflate(b, reach)) {
            let j = j as usize;
            if j <= i || possible.find(i) == possible.find(j) {
                continue;
            }
            *evals += 1;
            if *evals > pair_max {
                return Ok(PossibleScan::BudgetExceeded);
            }
            if let Some(cd) = poly_poly(&polys[i], &polys[j], reach, 0, true)? {
                if ovf(i128::try_from(cd.bound.floor).ok())? <= widen2 {
                    possible.union(i, j);
                }
            }
        }
    }
    Ok(PossibleScan::Done(possible))
}

/// 可能使布尔合成的多边形向外超出真实形状的图元的偏差最大值（缩放单位），没有时为 0：Clear 极性
/// 的图元（内接的 Clear 多边形挖去的比真实少）、含 Off 部件的 Dark Group、轮廓数 ≥ 2 且含圆弧的
/// Dark Region。> 0 表示合成可能把真实分开的岛合并成一个形状。
pub fn outward_deviation(items: &[Item], dev: &mut Deviations) -> Result<i64, Overflow> {
    let mut s = 0i64;
    for item in items {
        let outward = match (item.polarity, &item.shape) {
            (Polarity::Clear, _) => true,
            (Polarity::Dark, shape @ Shape::Group { .. }) => has_off_parts(shape),
            (Polarity::Dark, Shape::Region { contours, .. }) => {
                contours.len() >= 2
                    && contours
                        .iter()
                        .any(|c| c.segments.iter().any(|g| matches!(g, Segment::Arc(_))))
            }
            (Polarity::Dark, _) => false,
        };
        if outward {
            s = s.max(ovf(dev.of(&item.shape))?);
        }
    }
    Ok(s)
}

// ---------------------------------------------------------------------------

/// 带路径压缩与按大小合并的并查集（只用于判断是否同岛）。
pub struct UnionFind {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl UnionFind {
    pub fn new(n: usize) -> UnionFind {
        UnionFind {
            parent: (0..n).collect(),
            size: vec![1; n],
        }
    }

    pub fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    pub fn union(&mut self, a: usize, b: usize) {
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
    use copperlens_model::graphics::{Arc, ArcDir};
    use copperlens_model::nm::{Nm, Point};

    use crate::boolean::{overlay_checked, BoolOp, Fill};
    use crate::distance::{contour_edges, point_seg_dist, segments_intersect, DistBound};
    use crate::expand::Shape;
    use crate::precheck::CheckedEngineInput;

    use super::{
        anchors_touch, arc_chain, closest_pair, core_distance, edge_distance, exact_contact, ovf,
        poly_poly, project, search_limit, seg_box, shape_prims, Core, CoreDist, Overflow, Poly,
        Prim, Seg, P,
    };

    type Contours = Vec<Vec<P>>;

    fn p(x: i64, y: i64) -> P {
        P { x, y }
    }

    /// 改动前的全量实现（PERF-004 对拍参照）。
    fn closest_pair_full(x: &[Seg], y: &[Seg]) -> Result<(DistBound, P, P), Overflow> {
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

    /// 改动前的实现（PERF-005 对拍参照）：遍历两侧全部轮廓顶点与 q 的全部边。
    fn poly_poly_full(
        (p, p_contours): (&Poly, &[Vec<P>]),
        (q, q_contours): (&Poly, &[Vec<P>]),
        limit: i64,
        need2: i128,
    ) -> Result<Option<CoreDist>, Overflow> {
        if exact_contact(p, q)? {
            return Ok(Some(CoreDist {
                bound: DistBound::ZERO,
                deep: true,
            }));
        }
        let mut touch = false;
        let mut deep = false;
        for ((outer, _), (_, inner)) in [
            ((p, p_contours), (q, q_contours)),
            ((q, q_contours), (p, p_contours)),
        ] {
            for &v in inner.iter().flatten() {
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

    /// 锯齿：底边 y0 → 沿齿边从 x = 2n·step 回到 0，奇数齿高 + tip（up 为 false 时齿朝下）。
    fn saw(n: i64, step: i64, base: i64, edge: i64, tip: i64) -> Vec<P> {
        let w = 2 * n * step;
        let mut c = vec![p(0, base), p(w, base)];
        for k in (0..=2 * n).rev() {
            c.push(p(k * step, edge + if k % 2 == 1 { tip } else { 0 }));
        }
        c
    }

    fn square(x0: i64, y0: i64, side: i64) -> Vec<P> {
        vec![
            p(x0, y0),
            p(x0 + side, y0),
            p(x0 + side, y0 + side),
            p(x0, y0 + side),
        ]
    }

    fn reversed(mut c: Vec<P>) -> Vec<P> {
        c.reverse();
        c
    }

    /// 八边形（近似圆，整数顶点），逆时针。
    fn octagon(cx: i64, cy: i64, r: i64) -> Vec<P> {
        let h = r * 5 / 12;
        vec![
            p(cx + r, cy - h),
            p(cx + r, cy + h),
            p(cx + h, cy + r),
            p(cx - h, cy + r),
            p(cx - r, cy + h),
            p(cx - r, cy - h),
            p(cx - h, cy - r),
            p(cx + h, cy - r),
        ]
    }

    fn poly(contours: &[Vec<P>]) -> Poly {
        Poly::new(contours.to_vec(), false)
    }

    /// 铺铜：外框 + 每格一个方孔（顺时针）。
    fn pour(cells: i64) -> Vec<Vec<P>> {
        let mut contours = vec![square(0, 0, cells * 2_000)];
        for j in 0..cells {
            for i in 0..cells {
                contours.push(reversed(square(i * 2_000 + 500, j * 2_000 + 500, 1_000)));
            }
        }
        contours
    }

    fn arc_segs() -> Vec<Seg> {
        let arc = Arc {
            start: Point {
                x: Nm(30_000),
                y: Nm(0),
            },
            end: Point {
                x: Nm(-30_000),
                y: Nm(0),
            },
            center: Point { x: Nm(0), y: Nm(0) },
            dir: ArcDir::Ccw,
            full_circle: false,
        };
        let (chain, _) = arc_chain(&arc, p(0, 0)).expect("arc chain");
        chain.windows(2).map(|w| (w[0], w[1])).collect()
    }

    #[test]
    fn closest_pair_indexed_matches_full_scan() {
        let short_a: Vec<Seg> = (0..40)
            .map(|k| (p(k * 300, 0), p(k * 300 + 200, 90)))
            .collect();
        let short_b: Vec<Seg> = (0..40)
            .map(|k| (p(k * 290 + 50, 700 + k % 3 * 40), p(k * 290 + 150, 650)))
            .collect();
        let cases: Vec<(Core, Core)> = vec![
            (
                Core::Poly(poly(&[saw(50, 50, 0, 1_000, 100)])),
                Core::Poly(poly(&[reversed(saw(50, 50, 3_000, 1_250, -100))])),
            ),
            (
                Core::Poly(poly(&pour(4))),
                Core::Poly(poly(&[octagon(2_000 + 1_000, 2_000 + 1_000, 300)])),
            ),
            (
                Core::Segs(arc_segs()),
                Core::Poly(poly(&[saw(50, 50, 40_000, 31_000, 100)])),
            ),
            (Core::Segs(short_a), Core::Segs(short_b)),
        ];
        for (x, y) in &cases {
            let near = core_distance(x, y, 1 << 40, 0)
                .ok()
                .flatten()
                .map(|cd| cd.bound);
            for (x, y) in [(x, y), (y, x)] {
                let full = closest_pair_full(x.segments(), y.segments()).expect("full");
                for limit in [search_limit(near), 0, 1, 1_000, i64::MAX] {
                    let got = closest_pair(x.side(), y.side(), limit).expect("indexed");
                    assert_eq!(got, full, "limit {limit}");
                }
            }
        }
    }

    #[test]
    fn poly_poly_pruned_matches_full() {
        let big = square(0, 0, 10_000);
        let groups: Vec<(Contours, Contours)> = vec![
            // 嵌套
            (
                vec![saw(20, 250, 0, 9_000, 500)],
                vec![octagon(5_000, 4_000, 1_000)],
            ),
            // 边接触
            (vec![big], vec![square(10_000, 2_000, 3_000)]),
            // 交叉
            (
                vec![saw(20, 250, 0, 9_000, 500)],
                vec![square(4_000, 8_000, 3_000)],
            ),
            // 分离
            (pour(3), vec![octagon(3_000, 3_000, 200)]),
            // 一侧 ≤ 32 条边（无索引）
            (
                vec![saw(20, 250, 0, 9_000, 500)],
                vec![square(12_000, 12_000, 1_000)],
            ),
        ];
        for (pc, qc) in &groups {
            let (pp, qq) = (poly(pc), poly(qc));
            for need2 in [-10, 0, 10] {
                for ((a, ac), (b, bc)) in [((&pp, pc), (&qq, qc)), ((&qq, qc), (&pp, pc))] {
                    let want = poly_poly_full((a, ac), (b, bc), 1 << 40, need2)
                        .ok()
                        .flatten()
                        .map(|cd| (cd.bound, cd.deep));
                    let got = poly_poly(a, b, 1 << 40, need2, false)
                        .ok()
                        .flatten()
                        .map(|cd| (cd.bound, cd.deep));
                    assert_eq!(got, want, "need2 {need2}");
                }
            }
        }

        // 同一次 Union 输出的形状（带孔外框与孔中的小块）：disjoint 与否 bound 相同
        let subject = vec![
            square(0, 0, 10_000),
            reversed(square(2_000, 2_000, 6_000)),
            square(4_000, 4_000, 2_000),
            square(12_000, 0, 1_000),
        ];
        let input = CheckedEngineInput::new(subject).expect("in range");
        let empty = CheckedEngineInput::new(Vec::new()).expect("empty");
        let shapes = overlay_checked(input, empty, BoolOp::Subject, Fill::NonZero).expect("union");
        assert_eq!(shapes.len(), 3);
        let polys: Vec<Poly> = shapes
            .iter()
            .map(|s| {
                let mut contours = vec![s.outer.clone()];
                contours.extend(s.holes.iter().cloned());
                Poly::new(contours, false)
            })
            .collect();
        for a in &polys {
            for b in &polys {
                let bound = |disjoint| {
                    poly_poly(a, b, 1 << 40, 0, disjoint)
                        .ok()
                        .flatten()
                        .map(|cd| cd.bound)
                };
                assert_eq!(bound(true), bound(false));
            }
        }
    }

    fn prim(shape: &Shape) -> Prim {
        let mut out = Vec::new();
        assert!(shape_prims(0, shape, p(0, 0), false, &mut out).is_ok());
        assert_eq!(out.len(), 1);
        out.remove(0)
    }

    #[test]
    fn anchors_touch_joined_line_and_arc() {
        let pt = |x: i64, y: i64| Point { x: Nm(x), y: Nm(y) };
        let w = Nm(250_000);
        // 直线终点 = 圆弧起点 x0；圆弧（r = 1 mm，45° 逆时针）从 x0 处沿 +x 方向离开
        let line = |x1: i64| Shape::Stroke {
            from: pt(-5_000_000, 0),
            to: pt(x1, 0),
            width: w,
        };
        let arc = |x0: i64| Shape::ArcStroke {
            arc: Arc {
                start: pt(x0, 0),
                end: pt(x0 + 707_107, 292_893),
                center: pt(x0, 1_000_000),
                dir: ArcDir::Ccw,
                full_circle: false,
            },
            width: w,
        };
        let touch = |a: &Shape, b: &Shape| {
            let (pa, pb) = (prim(a), prim(b));
            let ab = anchors_touch(&pa, &pb).expect("no overflow");
            let ba = anchors_touch(&pb, &pa).expect("no overflow");
            assert_eq!(ab, ba);
            ab
        };
        // 首尾相接
        assert!(touch(&line(0), &arc(0)));
        // 锚点相距 (d_a + d_b) / 2：两个端帽恰好相切
        assert!(touch(&line(0), &arc(250_000)));
        // 2·距离 = d_a + d_b + 2：间隙 1 nm
        assert!(!touch(&line(0), &arc(250_001)));
        // 圆弧起点落在直线（精确核心）中段的半宽内
        assert!(touch(&line(1_000_000), &arc(0)));
        // 两段圆弧首尾相接（只有锚点对锚点）
        let tail = Shape::ArcStroke {
            arc: Arc {
                start: pt(707_107, 292_893),
                end: pt(1_000_000, 1_000_000),
                center: pt(0, 1_000_000),
                dir: ArcDir::Ccw,
                full_circle: false,
            },
            width: w,
        };
        assert!(touch(&arc(0), &tail));
    }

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

    /// 半径 r 的 64 边形（顺时针）：顶点到原点的距离 ≤ r，(±r, 0) 与 (0, ±r) 恰为 r。
    fn polygon64(r: i64) -> Vec<P> {
        use crate::distance::isqrt_floor_ceil;
        let q: Vec<P> = (0..16)
            .map(|i| {
                let x = r * (16 - i) / 16;
                let y2 = u128::try_from(r * r - x * x).unwrap();
                let y = i64::try_from(isqrt_floor_ceil(y2).0).unwrap();
                P { x, y }
            })
            .collect();
        let mut hole: Vec<P> = Vec::new();
        for turn in 0..4 {
            hole.extend(q.iter().map(|&P { x, y }| match turn {
                0 => P { x, y },
                1 => P { x: -y, y: x },
                2 => P { x: -x, y: -y },
                _ => P { x: y, y: -x },
            }));
        }
        hole.reverse();
        hole
    }

    #[test]
    fn hole_ownership_three_way() {
        use super::{hole_ownership, shape_polys, HoleOwnership};
        use crate::polygon::ScaledShape;

        // 外轮廓：边长 2 mm 的正方形（逆时针）；孔轮廓：半径 r = 0.4 mm 的 64 边形（顺时针），顶点到圆心
        // 的距离 ≤ r，(±r, 0) 与 (0, ±r) 恰为 r，所以 rmax2 = 2r
        let r: i64 = 400_000;
        let hole = polygon64(r);
        let side = 1_000_000;
        let shape = ScaledShape {
            outer: vec![
                P { x: -side, y: -side },
                P { x: side, y: -side },
                P { x: side, y: side },
                P { x: -side, y: side },
            ],
            holes: vec![hole],
        };
        let core = Core::Poly(shape_polys(std::slice::from_ref(&shape)).remove(0));
        let own =
            |center: P, centerline: Option<&[Seg]>, r_lo2: i128, r_hi2: i128, slack2: i128| {
                hole_ownership(&shape, &core, center, centerline, r_lo2, r_hi2, slack2).unwrap()
            };
        let o = P { x: 0, y: 0 };
        let round = Some(&[(o, o)][..]);
        let rmax2 = 2 * i128::from(r);
        // rmax2 ≤ r_lo2 + slack2（含等号）→ PadHole
        assert_eq!(
            own(o, round, rmax2, rmax2, 0),
            HoleOwnership::PadHole { rmax2 }
        );
        assert_eq!(
            own(o, round, rmax2 - 2, rmax2 + 100_000, 2),
            HoleOwnership::PadHole { rmax2 }
        );
        // r_lo2 + slack2 < rmax2 ≤ r_hi2 + slack2 → Possible
        assert_eq!(
            own(o, round, rmax2 - 100_000, rmax2 + 100_000, 2),
            HoleOwnership::Possible { rmax2 }
        );
        assert_eq!(
            own(o, round, rmax2 - 3, rmax2 - 2, 2),
            HoleOwnership::Possible { rmax2 }
        );
        // rmax2 > r_hi2 + slack2 → Foreign（孔外留有间隙的铜环）
        assert_eq!(
            own(o, round, rmax2 - 200_000, rmax2 - 100_000, 2),
            HoleOwnership::Foreign
        );
        assert_eq!(
            own(o, round, rmax2 - 4, rmax2 - 3, 2),
            HoleOwnership::Foreign
        );
        // 孔心在外轮廓外 → Foreign
        let outside = P { x: 2_000_000, y: 0 };
        let outside_round = Some(&[(outside, outside)][..]);
        assert_eq!(
            own(outside, outside_round, rmax2, rmax2, 0),
            HoleOwnership::Foreign
        );
        // centerline None（含圆弧段的路由）不适用孔轮廓规则 → Foreign
        assert_eq!(own(o, None, rmax2, rmax2, 0), HoleOwnership::Foreign);
        // 直线槽中心线 (-0.1, 0) → (0.1, 0) mm：rmax 由 (0, ±r) 顶点取到，仍为 r
        let slot = [(P { x: -100_000, y: 0 }, P { x: 100_000, y: 0 })];
        assert_eq!(
            own(o, Some(&slot[..]), rmax2, rmax2, 0),
            HoleOwnership::PadHole { rmax2 }
        );
        // 孔心在铜内 → Contains（与 centerline 无关）
        let copper = P { x: 700_000, y: 0 };
        assert_eq!(
            own(copper, Some(&[(copper, copper)][..]), 0, 0, 0),
            HoleOwnership::Contains
        );
        assert_eq!(own(copper, None, 0, 0, 0), HoleOwnership::Contains);
    }

    #[test]
    fn contour_rmax2_round_matches_vertex_formula() {
        use super::contour_rmax2;
        use crate::distance::isqrt_floor_ceil;

        // HEAD 圆孔原式：2·max_v ⌈|v − c|⌉
        fn legacy(contour: &[P], c: P) -> i128 {
            let mut rmax_s = 0u128;
            for v in contour {
                let dx = i128::from(v.x) - i128::from(c.x);
                let dy = i128::from(v.y) - i128::from(c.y);
                let n2 = u128::try_from(dx * dx + dy * dy).unwrap();
                rmax_s = rmax_s.max(isqrt_floor_ceil(n2).1);
            }
            i128::try_from(rmax_s).unwrap() * 2
        }
        let o = P { x: 0, y: 0 };
        let round = polygon64(400_000);
        assert_eq!(contour_rmax2(&round, &[(o, o)]), Ok(legacy(&round, o)));
        for k in 0i64..200 {
            let n = 3 + k % 7;
            let contour: Vec<P> = (0..n)
                .map(|i| P {
                    x: (i * 7_919 + k * 104_729) % 2_000_001 - 1_000_000,
                    y: (i * 6_007 + k * 15_485_863) % 2_000_001 - 1_000_000,
                })
                .collect();
            let c = P {
                x: k * 37 - 3_700,
                y: -k * 53,
            };
            assert_eq!(
                contour_rmax2(&contour, &[(c, c)]),
                Ok(legacy(&contour, c)),
                "k = {k}: {contour:?}"
            );
        }
    }

    #[test]
    fn contour_rmax2_capsule_and_route() {
        use super::contour_rmax2;

        // 直线槽：每个顶点到中心线的距离都是 300_000
        let slot = [(p(-400_000, 0), p(400_000, 0))];
        let capsule = [
            p(-700_000, 0),
            p(-400_000, -300_000),
            p(400_000, -300_000),
            p(700_000, 0),
            p(400_000, 300_000),
            p(-400_000, 300_000),
        ];
        assert_eq!(contour_rmax2(&capsule, &slot), Ok(600_000));
        // L 形路由 (-0.8, 0) → (0, 0) → (0, 0.8) mm
        let route = [(p(-800_000, 0), p(0, 0)), (p(0, 0), p(0, 800_000))];
        let hug = [
            p(-1_000_000, -200_000),
            p(200_000, -200_000),
            p(200_000, 1_000_000),
            p(-200_000, 1_000_000),
            p(-200_000, 200_000),
            p(-1_000_000, 200_000),
        ];
        // 每条边的两端点都在同一段胶囊内：2·⌈√(2·200_000²)⌉
        assert_eq!(contour_rmax2(&hug, &route), Ok(565_686));
        // 去掉内拐角顶点：边 (-0.2, 1) → (-1, 0.2) 对两段的 max 都是 1_000_000
        let gap = [
            p(-1_000_000, -200_000),
            p(200_000, -200_000),
            p(200_000, 1_000_000),
            p(-200_000, 1_000_000),
            p(-1_000_000, 200_000),
        ];
        assert_eq!(contour_rmax2(&gap, &route), Ok(2_000_000));
        // 空中心线
        assert_eq!(contour_rmax2(&hug, &[]), Err(Overflow));
    }
}
