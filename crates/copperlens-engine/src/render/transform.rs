//! 整数域坐标变换与展平。所有者：TASK-015
//!
//! - 画布：bbox（nm，闭区间）按 dpi 换算为像素网格，宽高 = div_ceil((x1 − x0) · dpi, 25_400_000)
//!   （至少 1 像素）；超出 [`RENDER_MAX_DIM_PX`] / [`RENDER_MAX_PIXELS`] 时返回 [`CanvasTooLarge`]；
//! - 坐标：Q8 定点（1/256 像素；PDF 页面用 72 dpi，即 1/256 pt），
//!   `q8 = div_round_half_even(d · dpi · 256, 25_400_000)`，全部在 i128 中计算。x 取 d = x − x0，
//!   底面视角镜像时取 d = x1 − x；y 取 d = y1 − y（图像 y 向下）；
//! - 圆与圆弧在 nm 整数域用全局角度网格展平（grid_order / arc_grid_steps / grid_dir，容差为 1/4
//!   像素），网格顶点只舍入一次得到 nm，再换算为 Q8；
//! - f32 只由 [`CanvasTransform::to_f32`] 从 Q8 整数产生：|q8| < 2^24 时转换精确；画布外很远处的点
//!   按 IEEE 就近舍入，结果仍是确定的。
//!
//! 每英寸纳米数一律取自 `nm_per_unit(LengthUnit::Inch)`，不另写常量。

use copperlens_geom::expand::Shape;
use copperlens_geom::flatten::{arc_grid_steps, grid_dir, grid_order, GRID_N_MAX};
use copperlens_model::decimal::{nm_per_unit, LengthUnit};
use copperlens_model::graphics::{Arc, BBox, Contour, Segment};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::{div_ceil, div_round_half_even};
use copperlens_spec::request::Side;

/// 画布单边像素数上限。
pub const RENDER_MAX_DIM_PX: u32 = 32_768;
/// 画布总像素数上限。
pub const RENDER_MAX_PIXELS: u64 = 100_000_000;

/// PDF 页面坐标的每英寸点数（1 pt = 1/72 inch）。
pub(crate) const PT_PER_INCH: u32 = 72;

/// Q8 定点的 1：1/256 像素（或 pt）。
const Q8_ONE: i128 = 256;

/// [`grid_dir`] 单位向量的小数位数（Q62）。
const DIR_FRAC_BITS: u32 = 62;

/// Q8 坐标点 (x, y)。
pub(crate) type Q8Point = (i32, i32);

pub(super) fn nm_per_inch() -> i128 {
    nm_per_unit(LengthUnit::Inch)
}

/// render 的展平容差：1/4 像素 = 25_400_000 / (4 · dpi) nm（整数除法）。dpi = 254 时为 25000。
pub fn flatten_tolerance_nm(dpi: u32) -> i64 {
    let tol = nm_per_inch() / (4 * i128::from(dpi.max(1)));
    i64::try_from(tol).unwrap_or(i64::MAX)
}

/// 画布超出上限（[`RENDER_MAX_DIM_PX`] / [`RENDER_MAX_PIXELS`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasTooLarge {
    pub width_px: u64,
    pub height_px: u64,
    /// 能放下该画布的最大 dpi（不超过请求的 dpi）；0 表示 1 dpi 也放不下。
    pub max_dpi: u32,
}

/// 画布坐标变换：nm → Q8 像素（或 Q8 pt）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasTransform {
    bbox: BBox,
    dpi: u32,
    mirror_x: bool,
    width_px: u32,
    height_px: u32,
}

impl CanvasTransform {
    /// 像素画布（side = bottom 时 x 镜像）；宽高超出上限时返回 [`CanvasTooLarge`]。
    pub fn new(bbox: BBox, dpi: u32, side: Side) -> Result<CanvasTransform, CanvasTooLarge> {
        let (width, height) = canvas_dims(bbox, dpi);
        if !fits(width, height) {
            return Err(CanvasTooLarge {
                width_px: width,
                height_px: height,
                max_dpi: max_fitting_dpi(bbox, dpi),
            });
        }
        Ok(CanvasTransform {
            bbox,
            dpi,
            mirror_x: side == Side::Bottom,
            width_px: saturate_u32(width),
            height_px: saturate_u32(height),
        })
    }

    /// PDF 页面坐标（1/256 pt）：与像素画布同一 bbox 与镜像，不检查像素上限。
    pub fn points(bbox: BBox, side: Side) -> CanvasTransform {
        let (width, height) = canvas_dims(bbox, PT_PER_INCH);
        CanvasTransform {
            bbox,
            dpi: PT_PER_INCH,
            mirror_x: side == Side::Bottom,
            width_px: saturate_u32(width),
            height_px: saturate_u32(height),
        }
    }

    pub fn width_px(&self) -> u32 {
        self.width_px
    }

    pub fn height_px(&self) -> u32 {
        self.height_px
    }

    pub fn dpi(&self) -> u32 {
        self.dpi
    }

    /// 画布宽高的 Q8 值 div_round_half_even((x1 − x0) · dpi · 256, 25_400_000)（PDF 页面尺寸），
    /// 至少为 1。
    pub fn extent_q8(&self) -> (i32, i32) {
        let width = self.scale_q8(span(self.bbox.min.x, self.bbox.max.x));
        let height = self.scale_q8(span(self.bbox.min.y, self.bbox.max.y));
        (width.max(1), height.max(1))
    }

    /// 画布坐标（Q8）：x = (x − x0)（镜像时 (x1 − x)），y = (y1 − y)，超出 i32 时饱和。
    pub fn px_q8(&self, p: Point) -> Q8Point {
        let dx = if self.mirror_x {
            span(p.x, self.bbox.max.x)
        } else {
            span(self.bbox.min.x, p.x)
        };
        let dy = span(p.y, self.bbox.max.y);
        (self.scale_q8(dx), self.scale_q8(dy))
    }

    /// 相对 Group 原点 at 的局部坐标（Q8）：只缩放、翻转 y（镜像时翻转 x），不加画布原点。
    pub fn local_q8(&self, p: Point) -> Q8Point {
        let x = i128::from(p.x.0);
        let dx = if self.mirror_x { -x } else { x };
        (self.scale_q8(dx), self.scale_q8(-i128::from(p.y.0)))
    }

    /// 长度（线宽）的 Q8 值。
    pub fn len_q8(&self, length: Nm) -> i32 {
        self.scale_q8(i128::from(length.0))
    }

    /// 长度（nm）的整像素数：div_ceil(max(length, 0) · dpi, 25_400_000)，超出 u64 时饱和。
    /// 用于栅格工作量估计（`raster::raster_cost`）。
    pub(crate) fn len_px(&self, length: i128) -> u64 {
        let px = length
            .max(0)
            .checked_mul(i128::from(self.dpi))
            .and_then(|v| div_ceil(v, nm_per_inch()))
            .unwrap_or(i128::MAX);
        u64::try_from(px).unwrap_or(u64::MAX)
    }

    /// Q8 → f32：本模块唯一产生 f32 的地方。
    pub fn to_f32(q8: i32) -> f32 {
        q8 as f32 / 256.0
    }

    /// 可能影响画布像素的 nm 范围：画布 bbox 四边各外扩 2 像素（覆盖像素网格向上取整的余量与
    /// 发丝线）。包围盒与它不相交的图元不改变任何像素。
    pub(crate) fn visible_nm(&self) -> BBox {
        let margin = div_ceil(2 * nm_per_inch(), i128::from(self.dpi.max(1)))
            .and_then(|m| i64::try_from(m).ok())
            .unwrap_or(i64::MAX);
        let grow = |v: Nm, d: i64| Nm(v.0.saturating_add(d));
        BBox {
            min: Point {
                x: grow(self.bbox.min.x, -margin),
                y: grow(self.bbox.min.y, -margin),
            },
            max: Point {
                x: grow(self.bbox.max.x, margin),
                y: grow(self.bbox.max.y, margin),
            },
        }
    }

    /// 包含 bbox（nm）的像素窗口 (x0, y0, x1, y1)（半开区间），四边各多取 1 像素并裁到画布内；
    /// 为空时返回 None。
    pub(crate) fn pixel_window(&self, bbox: BBox) -> Option<(u32, u32, u32, u32)> {
        let (ax, ay) = self.px_q8(bbox.min);
        let (bx, by) = self.px_q8(bbox.max);
        let floor_px = |v: i32| i64::from(v).div_euclid(256) - 1;
        let ceil_px = |v: i32| -(-i64::from(v)).div_euclid(256) + 1;
        let clip = |v: i64, limit: u32| u32::try_from(v.clamp(0, i64::from(limit))).unwrap_or(0);
        let x0 = clip(floor_px(ax.min(bx)), self.width_px);
        let x1 = clip(ceil_px(ax.max(bx)), self.width_px);
        let y0 = clip(floor_px(ay.min(by)), self.height_px);
        let y1 = clip(ceil_px(ay.max(by)), self.height_px);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }

    /// 非 Group 形状展平为 Q8 图形；local 为 true 时坐标相对所在 Group 的 at（[`Self::local_q8`]）。
    /// Group，以及画不出任何东西的形状（直径 ≤ 0 的圆、线宽 ≤ 0 的零长度描边）返回 None。
    pub(crate) fn figure(&self, shape: &Shape, tol_nm: i64, local: bool) -> Option<Figure> {
        match shape {
            Shape::Circle { center, diameter } => {
                let ring = circle_vertices(*center, *diameter, tol_nm)?;
                Some(Figure::Fill(vec![self.map_points(&ring, local)]))
            }
            Shape::Stroke { from, to, width } => {
                self.stroke_figure(&[*from, *to], *width, tol_nm, local)
            }
            Shape::ArcStroke { arc, width } => {
                let mut path = vec![arc.start];
                path.extend(arc_vertices(arc, tol_nm));
                path.push(arc.end);
                self.stroke_figure(&path, *width, tol_nm, local)
            }
            Shape::Polygon { vertices } => {
                Some(Figure::Fill(vec![self.map_points(vertices, local)]))
            }
            Shape::Region { contours, .. } => Some(Figure::Fill(
                contours
                    .iter()
                    .map(|c| self.map_points(&contour_vertices(c, tol_nm), local))
                    .collect(),
            )),
            Shape::Group { .. } => None,
        }
    }

    /// 圆头描边；所有点重合时是直径 = 线宽的圆点。
    fn stroke_figure(&self, path: &[Point], width: Nm, tol_nm: i64, local: bool) -> Option<Figure> {
        let first = *path.first()?;
        if path.iter().all(|p| *p == first) {
            let dot = Shape::Circle {
                center: first,
                diameter: width,
            };
            return self.figure(&dot, tol_nm, local);
        }
        Some(Figure::Stroke {
            points: self.map_points(path, local),
            width_q8: self.len_q8(width).max(0),
        })
    }

    fn map_points(&self, points: &[Point], local: bool) -> Vec<Q8Point> {
        points
            .iter()
            .map(|p| {
                if local {
                    self.local_q8(*p)
                } else {
                    self.px_q8(*p)
                }
            })
            .collect()
    }

    /// d（nm）→ Q8：div_round_half_even(d · dpi · 256, 25_400_000)，超出 i32 时饱和。
    fn scale_q8(&self, d: i128) -> i32 {
        let q = d
            .checked_mul(i128::from(self.dpi) * Q8_ONE)
            .and_then(|v| div_round_half_even(v, nm_per_inch()));
        match q {
            Some(q) => saturate_i32(q),
            None if d < 0 => i32::MIN,
            None => i32::MAX,
        }
    }
}

/// 展平后的图形（Q8 坐标）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Figure {
    /// 闭合轮廓组，按 nonzero（Winding）规则填充。
    Fill(Vec<Vec<Q8Point>>),
    /// 圆头、圆角连接的描边折线；width_q8 = 0 为 1 像素宽的发丝线（只影响显示）。
    Stroke { points: Vec<Q8Point>, width_q8: i32 },
}

impl Figure {
    /// 整体平移 (dx, dy)（Q8，饱和）。
    pub(crate) fn translated(&self, dx: i32, dy: i32) -> Figure {
        let shift = |points: &[Q8Point]| -> Vec<Q8Point> {
            points
                .iter()
                .map(|(x, y)| (x.saturating_add(dx), y.saturating_add(dy)))
                .collect()
        };
        match self {
            Figure::Fill(contours) => Figure::Fill(contours.iter().map(|c| shift(c)).collect()),
            Figure::Stroke { points, width_q8 } => Figure::Stroke {
                points: shift(points),
                width_q8: *width_q8,
            },
        }
    }

    /// Q8 包围盒 (x0, y0, x1, y1)：描边按半线宽（向上取整）外扩；没有点时为 None。
    pub(crate) fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let (points, grow): (Vec<&Q8Point>, i32) = match self {
            Figure::Fill(contours) => (contours.iter().flatten().collect(), 0),
            Figure::Stroke { points, width_q8 } => {
                (points.iter().collect(), width_q8.saturating_add(1) / 2)
            }
        };
        let (&first, rest) = points.split_first()?;
        let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0, first.1);
        for &&(x, y) in rest {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        Some((
            x0.saturating_sub(grow),
            y0.saturating_sub(grow),
            x1.saturating_add(grow),
            y1.saturating_add(grow),
        ))
    }
}

/// [`CanvasTransform::figure`] 对 shape 产出的 Q8 点数（Fill 为各轮廓点数之和，Stroke 为折线点数，
/// None 为 0），按同一展平规则计算、不分配顶点（PDF 矢量预算的计量单位）：
///
/// - Circle：直径 ≤ 0 为 0，否则 `grid_order(⌈直径 / 2⌉, tol).n`；
/// - Stroke：两端重合时按直径 = 线宽的圆计，否则 2；
/// - ArcStroke：2 + 圆弧网格顶点数（半径为 0 时没有网格顶点），全部点重合时按圆计；
/// - Polygon：顶点数；Region：Σ 轮廓 (1 + 直线段数 + Σ 圆弧段 (网格顶点数 + 1))；
/// - Group：0（由调用方按部件计）。
///
/// 网格顶点坐标超出 i64 时 figure 会少产出点，这里不扣除：结果是 figure 点数的上界，合法坐标下
/// 二者相等（`figure_point_count_matches_figure` 对拍）。
pub(crate) fn figure_point_count(shape: &Shape, tol_nm: i64) -> u64 {
    match shape {
        Shape::Circle { diameter, .. } => circle_point_count(*diameter, tol_nm),
        Shape::Stroke { from, to, width } => {
            if from == to {
                circle_point_count(*width, tol_nm)
            } else {
                2
            }
        }
        Shape::ArcStroke { arc, width } => {
            // 起止点重合时才可能全部点重合（逐个比较网格顶点，遇到不同的即停）
            if arc.start == arc.end && arc_points(arc, tol_nm).all(|p| p == arc.start) {
                return circle_point_count(*width, tol_nm);
            }
            arc_vertex_count(arc, tol_nm).saturating_add(2)
        }
        Shape::Polygon { vertices } => count_u64(vertices.len()),
        Shape::Region { contours, .. } => contours
            .iter()
            .map(|contour| {
                contour.segments.iter().fold(1u64, |n, segment| {
                    let points = match segment {
                        Segment::Line { .. } => 1,
                        Segment::Arc(arc) => arc_vertex_count(arc, tol_nm).saturating_add(1),
                    };
                    n.saturating_add(points)
                })
            })
            .fold(0, u64::saturating_add),
        Shape::Group { .. } => 0,
    }
}

/// [`circle_vertices`] 的顶点数（不分配）。
fn circle_point_count(diameter: Nm, tol_nm: i64) -> u64 {
    if diameter.0 <= 0 {
        return 0;
    }
    u64::from(grid_order(diameter.0.saturating_add(1) / 2, tol_nm).n)
}

/// [`arc_vertices`] 的顶点数（不分配顶点）。
fn arc_vertex_count(arc: &Arc, tol_nm: i64) -> u64 {
    let radius = radius_nm(arc.start, arc.center);
    if radius == 0 {
        return 0;
    }
    count_u64(arc_grid_steps(arc, grid_order(radius, tol_nm).n).len())
}

fn count_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// 圆弧中心线扫过的网格方向上的顶点（不含起止点），逐个产生；半径取起点到圆心的距离（四舍五入到
/// nm），为 0 时没有顶点。
fn arc_points(arc: &Arc, tol_nm: i64) -> impl Iterator<Item = Point> + '_ {
    let radius = radius_nm(arc.start, arc.center);
    let steps = if radius == 0 {
        Vec::new()
    } else {
        arc_grid_steps(arc, grid_order(radius, tol_nm).n)
    };
    steps
        .into_iter()
        .filter_map(move |k| offset(arc.center, radius, DIR_FRAC_BITS, k))
}

/// 整圆的网格顶点（逆时针，从 0° 起）：center + d·dir(k)/2（只舍入一次）；直径 ≤ 0 或坐标超出
/// i64 时为 None。
fn circle_vertices(center: Point, diameter: Nm, tol_nm: i64) -> Option<Vec<Point>> {
    if diameter.0 <= 0 {
        return None;
    }
    let order = grid_order(diameter.0.saturating_add(1) / 2, tol_nm);
    let stride = GRID_N_MAX / order.n;
    (0..order.n)
        .map(|j| offset(center, diameter.0, DIR_FRAC_BITS + 1, j * stride))
        .collect()
}

/// [`arc_points`] 收集为 Vec。
fn arc_vertices(arc: &Arc, tol_nm: i64) -> Vec<Point> {
    arc_points(arc, tol_nm).collect()
}

/// region 轮廓的顶点：起点、直线终点，圆弧段的网格顶点与终点。
fn contour_vertices(contour: &Contour, tol_nm: i64) -> Vec<Point> {
    let mut points = vec![contour.start];
    for segment in &contour.segments {
        match segment {
            Segment::Line { to } => points.push(*to),
            Segment::Arc(arc) => {
                points.extend(arc_vertices(arc, tol_nm));
                points.push(arc.end);
            }
        }
    }
    points
}

/// center + length · dir(k) / 2^shift（各分量 div_round_half_even 一次）；超出 i64 时为 None。
fn offset(center: Point, length: i64, shift: u32, k: u32) -> Option<Point> {
    let (cos, sin) = grid_dir(k);
    let den = 1i128 << shift;
    let along = |base: Nm, unit: i64| -> Option<Nm> {
        let d = div_round_half_even(i128::from(length) * i128::from(unit), den)?;
        let v = i128::from(base.0).checked_add(d)?;
        i64::try_from(v).ok().map(Nm)
    };
    Some(Point {
        x: along(center.x, cos)?,
        y: along(center.y, sin)?,
    })
}

/// |p − c| 四舍五入到 nm（超出 i64 时饱和）。
fn radius_nm(p: Point, c: Point) -> i64 {
    let dx = (i128::from(p.x.0) - i128::from(c.x.0)).unsigned_abs();
    let dy = (i128::from(p.y.0) - i128::from(c.y.0)).unsigned_abs();
    let Some(d2) = dx
        .checked_mul(dx)
        .zip(dy.checked_mul(dy))
        .and_then(|(a, b)| a.checked_add(b))
    else {
        return i64::MAX;
    };
    let root = d2.isqrt();
    // root² ≤ d2 < (root + 1)²；d2 − root² > root 时更接近 root + 1
    let rounded = if d2 - root * root > root {
        root + 1
    } else {
        root
    };
    i64::try_from(rounded).unwrap_or(i64::MAX)
}

/// b − a（i128，不溢出）。
fn span(a: Nm, b: Nm) -> i128 {
    i128::from(b.0) - i128::from(a.0)
}

/// 画布像素宽高：div_ceil(边长 · dpi, 25_400_000)，至少 1。
fn canvas_dims(bbox: BBox, dpi: u32) -> (u64, u64) {
    let side = |lo: Nm, hi: Nm| -> u64 {
        let px =
            div_ceil(span(lo, hi).max(0) * i128::from(dpi), nm_per_inch()).unwrap_or(i128::MAX);
        u64::try_from(px).unwrap_or(u64::MAX).max(1)
    };
    (side(bbox.min.x, bbox.max.x), side(bbox.min.y, bbox.max.y))
}

fn fits(width: u64, height: u64) -> bool {
    let max_dim = u64::from(RENDER_MAX_DIM_PX);
    width <= max_dim
        && height <= max_dim
        && width
            .checked_mul(height)
            .is_some_and(|pixels| pixels <= RENDER_MAX_PIXELS)
}

/// 0..=dpi 中能放下画布的最大 dpi（单调：dpi 越小画布越小；dpi = 0 时画布为 1 × 1）。
fn max_fitting_dpi(bbox: BBox, dpi: u32) -> u32 {
    let (mut lo, mut hi) = (0u32, dpi);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let (w, h) = canvas_dims(bbox, mid);
        if fits(w, h) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

fn saturate_u32(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

fn saturate_i32(v: i128) -> i32 {
    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
}

#[cfg(test)]
mod tests {
    use copperlens_model::graphics::{ArcDir, RegionValidity, SrcPos};

    use super::*;

    const MM: i64 = 1_000_000;

    const POS: SrcPos = SrcPos {
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    };

    fn bbox(x0: i64, y0: i64, x1: i64, y1: i64) -> BBox {
        BBox {
            min: Point {
                x: Nm(x0),
                y: Nm(y0),
            },
            max: Point {
                x: Nm(x1),
                y: Nm(y1),
            },
        }
    }

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    #[test]
    fn ten_mm_is_100_px_at_254_dpi() {
        let canvas = CanvasTransform::new(bbox(0, 0, 10 * MM, 8 * MM), 254, Side::Top).unwrap();
        assert_eq!((canvas.width_px(), canvas.height_px()), (100, 80));
        // (x − x0) 与 (y1 − y)：左上角为原点，1 px = 256
        assert_eq!(canvas.px_q8(pt(0, 8 * MM)), (0, 0));
        assert_eq!(canvas.px_q8(pt(10 * MM, 0)), (100 * 256, 80 * 256));
        assert_eq!(canvas.px_q8(pt(MM / 20, 8 * MM - MM / 20)), (128, 128));
        assert_eq!(canvas.len_q8(Nm(MM)), 10 * 256);
        assert_eq!(flatten_tolerance_nm(254), 25_000);
    }

    #[test]
    fn bottom_side_mirrors_x_only() {
        let canvas = CanvasTransform::new(bbox(0, 0, 10 * MM, 8 * MM), 254, Side::Bottom).unwrap();
        assert_eq!(canvas.px_q8(pt(MM, MM)), (90 * 256, 70 * 256));
        assert_eq!(canvas.local_q8(pt(MM, MM)), (-10 * 256, -10 * 256));
    }

    #[test]
    fn half_even_rounding_and_pt_extent() {
        // 1 nm 在 254 dpi 下 = 0.00256 Q8 → 0；50 nm = 0.128 → 0；200 nm = 0.512 → 1
        let canvas = CanvasTransform::new(bbox(0, 0, MM, MM), 254, Side::Top).unwrap();
        assert_eq!(canvas.px_q8(pt(200, MM)).0, 1);
        // 25.4 mm = 72 pt = 18432 Q8
        let page = CanvasTransform::points(bbox(0, 0, 25_400_000, 12_700_000), Side::Top);
        assert_eq!(page.extent_q8(), (72 * 256, 36 * 256));
    }

    #[test]
    fn canvas_limits_report_the_largest_fitting_dpi() {
        let too_large =
            CanvasTransform::new(bbox(0, 0, 1000 * MM, 1000 * MM), 2400, Side::Top).unwrap_err();
        assert_eq!((too_large.width_px, too_large.height_px), (94_489, 94_489));
        // 边长 ≤ 10_000 px（总像素 1e8）→ 254 dpi
        assert_eq!(too_large.max_dpi, 254);
        assert!(CanvasTransform::new(bbox(0, 0, 1000 * MM, 1000 * MM), 254, Side::Top).is_ok());
        // 退化的 bbox 至少 1 × 1 像素
        let dot = CanvasTransform::new(bbox(5, 5, 5, 5), 600, Side::Top).unwrap();
        assert_eq!((dot.width_px(), dot.height_px()), (1, 1));
    }

    #[test]
    fn circles_flatten_on_the_grid_within_tolerance() {
        let tol = flatten_tolerance_nm(254);
        let ring = circle_vertices(pt(0, 0), Nm(2 * MM), tol).unwrap();
        assert!(ring.len().is_power_of_two() && ring.len() >= 8);
        assert_eq!(ring[0], pt(MM, 0));
        for p in &ring {
            let r = radius_nm(*p, pt(0, 0));
            assert!((r - MM).abs() <= 1, "{p:?} radius {r}");
        }
        assert!(circle_vertices(pt(0, 0), Nm(0), tol).is_none());
    }

    /// figure() 产出的 Q8 点数：Fill 为各轮廓点数之和，Stroke 为折线点数，None 为 0。
    fn figure_points(canvas: &CanvasTransform, shape: &Shape, tol: i64) -> u64 {
        match canvas.figure(shape, tol, false) {
            Some(Figure::Fill(contours)) => contours.iter().map(|c| count_u64(c.len())).sum(),
            Some(Figure::Stroke { points, .. }) => count_u64(points.len()),
            None => 0,
        }
    }

    fn arc(start: Point, end: Point, center: Point, dir: ArcDir, full_circle: bool) -> Arc {
        Arc {
            start,
            end,
            center,
            dir,
            full_circle,
        }
    }

    #[test]
    fn figure_point_count_matches_figure() {
        let canvas =
            CanvasTransform::new(bbox(-50 * MM, -50 * MM, 50 * MM, 50 * MM), 254, Side::Top)
                .unwrap();
        let o = pt(0, 0);
        let mut shapes = Vec::new();
        for d in [0, 1, 1_000, 99_999, MM, 10 * MM, 100 * MM, 10_000 * MM] {
            shapes.push(Shape::Circle {
                center: pt(MM, -MM),
                diameter: Nm(d),
            });
            shapes.push(Shape::Stroke {
                from: pt(3, 4),
                to: pt(3, 4),
                width: Nm(d),
            });
        }
        shapes.push(Shape::Stroke {
            from: o,
            to: pt(5 * MM, 7 * MM),
            width: Nm(0),
        });
        let arcs = [
            // 四分之一圆（逆时针）、半圆（顺时针）、整圆、扫角为 0、半径为 0
            arc(pt(5 * MM, 0), pt(0, 5 * MM), o, ArcDir::Ccw, false),
            arc(pt(5 * MM, 0), pt(-5 * MM, 0), o, ArcDir::Cw, false),
            arc(
                pt(2 * MM, MM),
                pt(2 * MM, MM),
                pt(MM, MM),
                ArcDir::Ccw,
                true,
            ),
            arc(pt(5 * MM, 0), pt(5 * MM, 0), o, ArcDir::Ccw, false),
            arc(
                pt(3 * MM, 3),
                pt(4 * MM, 7),
                pt(3 * MM, 3),
                ArcDir::Cw,
                false,
            ),
            arc(o, o, o, ArcDir::Ccw, false),
            arc(pt(40 * MM, 1), pt(1, 40 * MM), o, ArcDir::Ccw, false),
        ];
        for a in arcs {
            for width in [0, 100_000] {
                shapes.push(Shape::ArcStroke {
                    arc: a,
                    width: Nm(width),
                });
            }
        }
        shapes.push(Shape::Polygon {
            vertices: vec![o, pt(MM, 0), pt(MM, MM), pt(0, MM), pt(-MM, MM / 2)],
        });
        shapes.push(Shape::Region {
            contours: vec![
                Contour {
                    start: pt(5 * MM, 0),
                    segments: vec![
                        Segment::Arc(arc(pt(5 * MM, 0), pt(-5 * MM, 0), o, ArcDir::Ccw, false)),
                        Segment::Line { to: pt(5 * MM, 0) },
                    ],
                    pos: POS,
                },
                Contour {
                    start: pt(MM, MM),
                    segments: vec![
                        Segment::Line { to: pt(2 * MM, MM) },
                        Segment::Line {
                            to: pt(2 * MM, 2 * MM),
                        },
                        Segment::Arc(arc(
                            pt(2 * MM, 2 * MM),
                            pt(2 * MM, 2 * MM),
                            pt(MM, 2 * MM),
                            ArcDir::Cw,
                            true,
                        )),
                    ],
                    pos: POS,
                },
            ],
            validity: RegionValidity::Valid,
        });
        for dpi in [72, 254, 600, 2400] {
            let tol = flatten_tolerance_nm(dpi);
            for shape in &shapes {
                assert_eq!(
                    figure_point_count(shape, tol),
                    figure_points(&canvas, shape, tol),
                    "{shape:?} at {dpi} dpi"
                );
            }
        }
        // 圆按网格阶数计：直径 100 mm 在 254 dpi（tol 25 µm）下为 256 点
        let big = Shape::Circle {
            center: o,
            diameter: Nm(100 * MM),
        };
        assert_eq!(
            figure_point_count(&big, flatten_tolerance_nm(254)),
            u64::from(grid_order(50 * MM, flatten_tolerance_nm(254)).n)
        );
    }

    #[test]
    fn len_px_rounds_up_and_clamps_at_zero() {
        let canvas = CanvasTransform::new(bbox(0, 0, MM, MM), 254, Side::Top).unwrap();
        // 254 dpi：1 px = 100 µm
        assert_eq!(canvas.len_px(i128::from(MM)), 10);
        assert_eq!(canvas.len_px(i128::from(MM) + 1), 11);
        assert_eq!(canvas.len_px(1), 1);
        assert_eq!(canvas.len_px(0), 0);
        assert_eq!(canvas.len_px(-5), 0);
        assert_eq!(canvas.len_px(i128::MAX), u64::MAX);
    }
}
