//! 胶囊（圆光圈直线、oblong flash）：两端内接圆多边形的 Minkowski 和。所有者：TASK-013

use copperlens_model::nm::{Nm, Point};

use super::{circle, proper, scale, scale_point, GeomError, Piece, ScaledPoint, Tally};
use crate::flatten::{ceil_sqrt, convex_arc_vertices, norm2, ArcSpan};

/// 圆光圈从 from 画到 to、宽 width 的直线；width ≤ 0 时计入 zero_width_strokes 并返回空。
pub(super) fn stroke(
    from: Point,
    to: Point,
    width: Nm,
    tally: &mut Tally,
) -> Result<Piece, GeomError> {
    if width.0 <= 0 {
        tally.zero_width_strokes += 1;
        return Ok(Piece::default());
    }
    capsule(scale_point(from)?, scale_point(to)?, scale(width)?, tally)
}

/// 缩放坐标下宽 w（> 0）的胶囊 a→b，a == b 时为圆。
///
/// 端帽是半径 ⌊w/2⌋ 的内接圆多边形 Q（两端用同一组网格方向偏移）；多边形 = Q 沿 a→b 扫过的凸包：
/// 前半圈的顶点在 b、后半圈在 a，两条直边连接两端同一网格方向的顶点，与 a→b 精确平行。Q 的顶点都在
/// 半径 w/2 的圆内，所以凸包 ⊆ 真实胶囊。
///
/// sliver：多边形与胶囊都是凸的，胶囊内任一点到多边形的距离 ≤ g = w/2 − 圆心到 Q 各边的距离下界，
/// 被丢弃的面积 ≤ g × 胶囊周长（2π·w/2 + 2·|ab|），均向上取整。
pub(super) fn capsule(
    a: ScaledPoint,
    b: ScaledPoint,
    w: i64,
    tally: &mut Tally,
) -> Result<Piece, GeomError> {
    if a == b {
        return circle::circle(a, w, tally);
    }
    let radius = w / 2;
    let slack = u128::from(w % 2 != 0);
    let cap = convex_arc_vertices(ScaledPoint::default(), radius, ArcSpan::FullCircle)
        .ok_or(GeomError::Overflow)?;
    tally.note(&cap.order);
    let d = super::rel(a, b);
    let len = norm2(d).map(ceil_sqrt).ok_or(GeomError::Overflow)?;
    let gap = cap.sagitta_upper.checked_add(slack);
    let inner = cap
        .sliver(slack)
        .zip(gap)
        .and_then(|(ends, gap)| ends.checked_add(gap.checked_mul(len.checked_mul(2)?)?))
        .ok_or(GeomError::Overflow)?;
    let hull = convex(cap.vertices);
    let contours = if hull.len() < 3 {
        Vec::new()
    } else {
        proper(sweep(a, b, &hull, d).ok_or(GeomError::Overflow)?)
    };
    Ok(Piece {
        contours,
        inner,
        outer: 0,
    })
}

/// 严格凸、逆时针的偏移多边形沿 a→b（d = b − a ≠ 0）扫过的凸包：在 q 上找 d × q 最小（右侧）与
/// 最大（左侧）的顶点 R、L，逆时针从 R 到 L 的前半圈放在 b，从 L 回到 R 的后半圈放在 a。
fn sweep(
    a: ScaledPoint,
    b: ScaledPoint,
    q: &[ScaledPoint],
    d: (i128, i128),
) -> Option<Vec<ScaledPoint>> {
    let side = |p: &ScaledPoint| {
        d.0.checked_mul(i128::from(p.y))?
            .checked_sub(d.1.checked_mul(i128::from(p.x))?)
    };
    let sides = q.iter().map(side).collect::<Option<Vec<i128>>>()?;
    let right = (0..q.len()).min_by_key(|&i| sides[i])?;
    let left = (0..q.len()).max_by_key(|&i| sides[i])?;
    let at = |base: ScaledPoint, p: ScaledPoint| {
        Some(ScaledPoint {
            x: base.x.checked_add(p.x)?,
            y: base.y.checked_add(p.y)?,
        })
    };
    let n = q.len();
    let mut out = Vec::with_capacity(n + 2);
    let mut i = right;
    loop {
        out.push(at(b, q[i])?);
        if i == left {
            break;
        }
        i = (i + 1) % n;
    }
    let mut i = left;
    loop {
        out.push(at(a, q[i])?);
        if i == right {
            break;
        }
        i = (i + 1) % n;
    }
    Some(out)
}

/// 逆时针顶点序列的严格凸包：原序列已严格凸时原样返回（常见情形），否则用单调链重算
/// （半径很小时取整会产生重复或共线顶点）。
fn convex(points: Vec<ScaledPoint>) -> Vec<ScaledPoint> {
    // o→p→q 左转为正；溢出（坐标接近 i64 两端）按不左转处理
    let turn = |o: ScaledPoint, p: ScaledPoint, q: ScaledPoint| {
        let (u, v) = (super::rel(o, p), super::rel(o, q));
        u.0.checked_mul(v.1)
            .zip(u.1.checked_mul(v.0))
            .and_then(|(l, r)| l.checked_sub(r))
            .unwrap_or(0)
    };
    let n = points.len();
    if n >= 3 && (0..n).all(|i| turn(points[i], points[(i + 1) % n], points[(i + 2) % n]) > 0) {
        return points;
    }
    let mut sorted = points;
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let push = |hull: &mut Vec<ScaledPoint>, start: usize, p: ScaledPoint| {
        while hull.len() >= start + 2 && turn(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0 {
            hull.pop();
        }
        hull.push(p);
    };
    // 下链从最小点到最大点，上链从最大点回到最小点；两条链的末点各去掉一次
    let mut hull = Vec::with_capacity(sorted.len() + 1);
    for &p in &sorted {
        push(&mut hull, 0, p);
    }
    hull.pop();
    let start = hull.len();
    for &p in sorted.iter().rev() {
        push(&mut hull, start, p);
    }
    hull.pop();
    hull
}
