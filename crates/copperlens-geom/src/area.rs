//! i128 checked 面积累加（F-08）。所有者：TASK-013
//!
//! 面积与周长由 copperlens 逐轮廓累加，不用布尔引擎自带的面积函数；全程 checked，溢出返回 None
//! （调用方输出 geom_area_overflow）。

use crate::flatten::ceil_sqrt;
use crate::polygon::{ScaledPoint, ScaledShape};

/// 全部形状的两倍面积（单位 (1/S nm)²）：每条轮廓相对其首顶点做 shoelace，外轮廓逆时针为正、
/// 孔顺时针为负，全部 checked_mul / checked_add。
pub fn area2_checked(shapes: &[ScaledShape]) -> Option<i128> {
    shapes.iter().try_fold(0i128, |total, shape| {
        let holes = shape
            .holes
            .iter()
            .try_fold(0i128, |sum, hole| sum.checked_add(contour_area2(hole)?))?;
        total
            .checked_add(contour_area2(&shape.outer)?)?
            .checked_add(holes)
    })
}

/// 全部轮廓（外轮廓与孔）的周长上界：每条边 ⌈√(dx² + dy²)⌉（u128 平方和 + isqrt 向上取整）之和。
pub fn perimeter_ceil(shapes: &[ScaledShape]) -> Option<u128> {
    shapes
        .iter()
        .flat_map(|shape| std::iter::once(&shape.outer).chain(&shape.holes))
        .try_fold(0u128, |total, contour| {
            total.checked_add(contour_perimeter(contour)?)
        })
}

/// 一条闭合轮廓的两倍有向面积（逆时针为正），坐标相对首顶点。
pub(crate) fn contour_area2(contour: &[ScaledPoint]) -> Option<i128> {
    let Some(&first) = contour.first() else {
        return Some(0);
    };
    let rel = |p: ScaledPoint| {
        (
            i128::from(p.x) - i128::from(first.x),
            i128::from(p.y) - i128::from(first.y),
        )
    };
    contour.windows(2).try_fold(0i128, |sum, pair| {
        let (a, b) = (rel(pair[0]), rel(pair[1]));
        sum.checked_add(a.0.checked_mul(b.1)?.checked_sub(a.1.checked_mul(b.0)?)?)
    })
}

/// 一条闭合轮廓的周长上界（含末顶点回到首顶点的边）。
fn contour_perimeter(contour: &[ScaledPoint]) -> Option<u128> {
    let closing = contour.last().zip(contour.first());
    contour
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .chain(closing.map(|(&a, &b)| (a, b)))
        .try_fold(0u128, |sum, (a, b)| {
            let dx = (i128::from(b.x) - i128::from(a.x)).unsigned_abs();
            let dy = (i128::from(b.y) - i128::from(a.y)).unsigned_abs();
            sum.checked_add(ceil_sqrt(
                dx.checked_mul(dx)?.checked_add(dy.checked_mul(dy)?)?,
            ))
        })
}
