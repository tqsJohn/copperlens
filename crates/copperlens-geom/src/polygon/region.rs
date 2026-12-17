//! region 轮廓：直线段精确，圆弧按轮廓走向分凸 / 凹（凸弧内接、凹弧外切）。所有者：TASK-013

use copperlens_model::graphics::{Arc, ArcDir, Contour, Segment};

use super::{rel, scale_point, GeomError, Piece, ScaledPoint, Tally};
use crate::area::contour_area2;
use crate::flatten::{
    arc_grid_steps, ceil_sqrt, concave_arc_vertices, convex_arc_vertices, grid_dir, norm2, ArcSpan,
};

/// region 的各条轮廓（保持文件中的走向；未闭合的轮廓不补点，由布尔引擎按直线隐式闭合）。
///
/// 每条轮廓先用弦多边形（圆弧替换为 90° 网格上的内接点）的有向面积定走向：与轮廓同向转的圆弧是
/// 凸弧（内接，chord 在填充侧），反向转的是凹弧（外切），所以单轮廓 region（含 cut-in 孔）的
/// 多边形 ⊆ 真实 region。region 的变换已由展开阶段处理（LM / LR / LS 不作用于 region）。
/// 多轮廓时轮廓之间可能嵌套，单看轮廓自身的走向不能确定条带落在填充区的哪一侧，条带两侧都计入。
pub(super) fn region(contours: &[Contour], tally: &mut Tally) -> Result<Piece, GeomError> {
    let mut out = Vec::with_capacity(contours.len());
    let mut sliver = 0u128;
    for contour in contours {
        let ccw = orientation(contour)?;
        let mut points = vec![scale_point(contour.start)?];
        for segment in &contour.segments {
            match segment {
                Segment::Line { to } => points.push(scale_point(*to)?),
                Segment::Arc(arc) => {
                    sliver = sliver.saturating_add(arc_chain(arc, ccw, &mut points, tally)?);
                }
            }
        }
        out.push(points);
    }
    let outer = if contours.len() > 1 { sliver } else { 0 };
    Ok(Piece {
        contours: out,
        inner: sliver,
        outer,
    })
}

/// 把一段圆弧的顶点链接到 points 后（起点与上一点相同时跳过），返回其条带面积上界。起点或终点
/// 与圆心重合、或非整圆且起止点相同的退化圆弧按直线处理。起止半径不等时，内接用较小半径、外切用
/// 较大半径，条带按差值放宽。
fn arc_chain(
    arc: &Arc,
    contour_ccw: bool,
    points: &mut Vec<ScaledPoint>,
    tally: &mut Tally,
) -> Result<u128, GeomError> {
    let (s, e, c) = (
        scale_point(arc.start)?,
        scale_point(arc.end)?,
        scale_point(arc.center)?,
    );
    if s == c || e == c || (s == e && !arc.full_circle) {
        points.push(e);
        return Ok(0);
    }
    let (Some(rho2_s), Some(rho2_e)) = (norm2(rel(c, s)), norm2(rel(c, e))) else {
        return Err(GeomError::Overflow);
    };
    let to_i64 = |v: u128| i64::try_from(v).map_err(|_| GeomError::Overflow);
    let r_lo = to_i64(rho2_s.min(rho2_e).isqrt())?;
    let r_hi = to_i64(ceil_sqrt(rho2_s.max(rho2_e)))?;
    let span = ArcSpan::Arc {
        arc,
        from: s,
        to: e,
    };
    let chain = if (arc.dir == ArcDir::Ccw) == contour_ccw {
        convex_arc_vertices(c, r_lo, span)
    } else {
        concave_arc_vertices(c, r_hi, span)
    }
    .ok_or(GeomError::Overflow)?;
    tally.note(&chain.order);
    let sliver = chain
        .sliver(r_hi.abs_diff(r_lo).into())
        .ok_or(GeomError::Overflow)?;
    let skip = usize::from(points.last() == Some(&s));
    points.extend(chain.vertices.into_iter().skip(skip));
    Ok(sliver)
}

/// 轮廓走向：弦多边形（圆弧替换为起点半径上 0° / 90° / 180° / 270° 中扫过的方向的点，再接终点）
/// 的有向面积 ≥ 0 时为逆时针。
fn orientation(contour: &Contour) -> Result<bool, GeomError> {
    let mut points = vec![scale_point(contour.start)?];
    for segment in &contour.segments {
        match segment {
            Segment::Line { to } => points.push(scale_point(*to)?),
            Segment::Arc(arc) => {
                let (s, e, c) = (
                    scale_point(arc.start)?,
                    scale_point(arc.end)?,
                    scale_point(arc.center)?,
                );
                let r = norm2(rel(c, s))
                    .and_then(|r2| i128::try_from(r2.isqrt()).ok())
                    .ok_or(GeomError::Overflow)?;
                for k in arc_grid_steps(arc, 4) {
                    // 4 等分的网格方向是坐标轴，分量为 0 或 ±2^62，偏移精确
                    let (dx, dy) = grid_dir(k);
                    let axis = |base: i64, d: i64| {
                        let v = i128::from(base) + r * i128::from(d.signum());
                        i64::try_from(v).map_err(|_| GeomError::Overflow)
                    };
                    points.push(ScaledPoint {
                        x: axis(c.x, dx)?,
                        y: axis(c.y, dy)?,
                    });
                }
                points.push(e);
            }
        }
    }
    contour_area2(&points)
        .map(|a| a >= 0)
        .ok_or(GeomError::Overflow)
}
