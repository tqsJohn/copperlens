//! E6 图元多边形（胶囊、环形扇区、各类 flash）。所有者：TASK-013
//!
//! 把 L3 图元（[`Item`]）变成缩放坐标下的整数多边形（E6 + E2）：
//!
//! - 坐标单位 1/S nm（S = [`SCALE_S`]），nm → 缩放坐标一律 checked_mul(SCALE_S)；
//! - 多边形 ⊆ 真实形状：凸圆弧内接、凹圆弧外切（[`crate::flatten`]），直线段与多边形顶点精确。
//!   圆是内接多边形；胶囊是两端内接圆多边形的 Minkowski 和，两条直边连接两端同一网格方向的顶点，
//!   与中心线精确平行；圆弧 stroke 是两端的内接圆加上按 ≤ 90° 切开的环形扇区（外弧内接、内弧外切）；
//! - 被丢弃的条带面积上界（sliver，单位 (1/S nm)²）= Σ 每段弧（径向间隙上界 × 弧长上界），按
//!   极性 × exposure 记号：净 +1（Dark × On、Clear × Off）记入 sliver_plus（真实面积可能比多边形
//!   多出这么多），净 −1 记入 sliver_minus（区间证明见 [`crate::boolean::compose`]）；
//! - contours 按 NonZero 解释：外轮廓逆时针、孔顺时针，不同轮廓可以相互重叠（取并集）。region 的
//!   轮廓保持文件中的走向，填充规则由 compose 处理；Group 的部件在局部坐标按顺序合成（On 并、
//!   Off 减）后平移到 at。

mod arc_stroke;
mod circle;
mod group;
mod region;
mod stroke;

use std::fmt;

use copperlens_model::graphics::Polarity;
use copperlens_model::nm::{Nm, Point};

use crate::boolean::BooleanError;
use crate::expand::{Item, Shape};
use crate::flatten::GridOrder;
use crate::precheck::PrecheckError;

pub(crate) use group::compose_local;

// spike: SCALE_S=1
/// 缩放系数 S（E2）：缩放坐标的单位是 1/S nm，取自 docs/spikes/S-A.md 的 SCALE_S。
pub const SCALE_S: i64 = 1;

/// 缩放坐标下的点（单位 1/S nm）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ScaledPoint {
    pub x: i64,
    pub y: i64,
}

/// 布尔结果中的一个形状：外轮廓逆时针，孔顺时针。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScaledShape {
    pub outer: Vec<ScaledPoint>,
    pub holes: Vec<Vec<ScaledPoint>>,
}

/// 一个图元的多边形与两侧的 sliver 面积上界（单位 (1/S nm)²）。
///
/// contours 按 NonZero 解释（可以相互重叠）；真实形状的面积 ∈ [多边形面积 − sliver_minus,
/// 多边形面积 + sliver_plus]。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Polygonized {
    pub contours: Vec<Vec<ScaledPoint>>,
    pub sliver_plus: u128,
    pub sliver_minus: u128,
}

/// 多边形化失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeomError {
    /// nm → 缩放坐标、平移或多边形化中的整数运算超出 i64 / i128。
    Overflow,
    /// Group 本地合成前的范围预检未通过。
    Precheck(PrecheckError),
    /// Group 本地合成时布尔引擎 panic。
    Boolean(BooleanError),
}

impl fmt::Display for GeomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeomError::Overflow => write!(
                f,
                "polygon arithmetic overflows the i64 / i128 range at scale S = {SCALE_S}"
            ),
            GeomError::Precheck(e) => e.fmt(f),
            GeomError::Boolean(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for GeomError {}

impl From<PrecheckError> for GeomError {
    fn from(e: PrecheckError) -> Self {
        GeomError::Precheck(e)
    }
}

impl From<BooleanError> for GeomError {
    fn from(e: BooleanError) -> Self {
        GeomError::Boolean(e)
    }
}

/// 把一个图元多边形化。Group 在局部坐标按部件顺序合成后平移到 at（会调用布尔引擎）。
pub fn polygonize(item: &Item) -> Result<Polygonized, GeomError> {
    polygonize_with(item, &mut Tally::default())
}

/// [`polygonize`]，同时把统计计入 tally。
pub(crate) fn polygonize_with(item: &Item, tally: &mut Tally) -> Result<Polygonized, GeomError> {
    Ok(shape_piece(&item.shape, tally)?.signed(item.polarity == Polarity::Dark))
}

/// 一个形状（或 Group 的局部合成）的多边形与两侧误差；记号由使用方按极性 × exposure 决定。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) contours: Vec<Vec<ScaledPoint>>,
    /// 真实形状 ∖ 多边形 的面积上界。
    pub(crate) inner: u128,
    /// 多边形 ∖ 真实形状 的面积上界：只有多轮廓 region 的圆弧条带计入（轮廓之间可能嵌套，单看
    /// 轮廓自身走向不能确定条带落在填充区的哪一侧，两侧都计入）。
    pub(crate) outer: u128,
}

impl Piece {
    /// 净 +1（add）时 inner 记入 sliver_plus、outer 记入 sliver_minus，净 −1 时相反。
    pub(crate) fn signed(self, add: bool) -> Polygonized {
        let (sliver_plus, sliver_minus) = if add {
            (self.inner, self.outer)
        } else {
            (self.outer, self.inner)
        };
        Polygonized {
            contours: self.contours,
            sliver_plus,
            sliver_minus,
        }
    }

    /// 整体平移 d（缩放坐标）。
    pub(crate) fn translated(&self, d: ScaledPoint) -> Result<Piece, GeomError> {
        let contours = self
            .contours
            .iter()
            .map(|contour| {
                contour
                    .iter()
                    .map(|p| {
                        Some(ScaledPoint {
                            x: p.x.checked_add(d.x)?,
                            y: p.y.checked_add(d.y)?,
                        })
                    })
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(GeomError::Overflow)?;
        Ok(Piece {
            contours,
            inner: self.inner,
            outer: self.outer,
        })
    }
}

/// 多边形化过程中的计数，compose 用来填 ComposeStats 与 info 诊断。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tally {
    /// 布尔引擎调用次数。
    pub(crate) overlay_calls: u64,
    /// 宽度为 0、不参与布尔的 stroke / 圆弧 stroke 数。
    pub(crate) zero_width_strokes: u64,
    /// N = 1024 仍超过容差的圆弧离散次数。
    pub(crate) flatten_capped: u64,
    /// 其中最大的理论弦高（nm，向上取整）。
    pub(crate) capped_sagitta_nm: i64,
}

impl Tally {
    /// 记录一次圆弧离散所用的网格阶数。
    pub(crate) fn note(&mut self, order: &GridOrder) {
        if order.capped {
            self.flatten_capped += 1;
            self.capped_sagitta_nm = self.capped_sagitta_nm.max(order.sagitta_nm_ceil);
        }
    }
}

/// 形状 → Piece。Group（含嵌套在部件中的 Group）在局部坐标合成后平移到 at。
pub(crate) fn shape_piece(shape: &Shape, tally: &mut Tally) -> Result<Piece, GeomError> {
    match shape {
        Shape::Circle { center, diameter } => {
            circle::circle(scale_point(*center)?, scale(*diameter)?, tally)
        }
        Shape::Stroke { from, to, width } => stroke_piece(*from, *to, *width, tally),
        Shape::ArcStroke { arc, width } => arc_stroke::arc_stroke(arc, *width, tally),
        Shape::Polygon { vertices } => {
            let contour = vertices
                .iter()
                .map(|p| scale_point(*p))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Piece {
                contours: proper(contour),
                inner: 0,
                outer: 0,
            })
        }
        Shape::Region { contours, .. } => region::region(contours, tally),
        Shape::Group { at, parts, .. } => {
            compose_local(parts, tally)?.translated(scale_point(*at)?)
        }
    }
}

/// 圆光圈直线（胶囊）；width ≤ 0 时计入 zero_width_strokes 并返回空。
pub(crate) fn stroke_piece(
    from: Point,
    to: Point,
    width: Nm,
    tally: &mut Tally,
) -> Result<Piece, GeomError> {
    stroke::stroke(from, to, width, tally)
}

/// nm → 缩放坐标。
pub(crate) fn scale(v: Nm) -> Result<i64, GeomError> {
    v.0.checked_mul(SCALE_S).ok_or(GeomError::Overflow)
}

/// nm 点 → 缩放坐标。
pub(crate) fn scale_point(p: Point) -> Result<ScaledPoint, GeomError> {
    Ok(ScaledPoint {
        x: scale(p.x)?,
        y: scale(p.y)?,
    })
}

/// p − center（i128）。
pub(crate) fn rel(center: ScaledPoint, p: ScaledPoint) -> (i128, i128) {
    (
        i128::from(p.x) - i128::from(center.x),
        i128::from(p.y) - i128::from(center.y),
    )
}

/// 逆时针轮廓：有向面积 > 0 时保留，退化（≤ 0）时丢弃；面积溢出时保留，交给预检。
pub(crate) fn proper(contour: Vec<ScaledPoint>) -> Vec<Vec<ScaledPoint>> {
    match crate::area::contour_area2(&contour) {
        Some(a) if a <= 0 => Vec::new(),
        _ => vec![contour],
    }
}
