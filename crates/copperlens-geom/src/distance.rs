//! 解析几何距离（线宽 / 线距 / 环宽）。所有者：TASK-016
//!
//! 全部为整数精确运算，不经浮点：
//!
//! - 平方距离用 [`Dist2`] 表示：端点距离为整数 d²；垂足落在线段内部时距离 = |cross| / √len²
//!   （有理数 cross² / len²），以 (|cross|, len²) 保存；
//! - 输出 m 倍距离的 floor 与 ceil（[`DistBound`]）：m = 2 即 2 倍单位，直径为奇数时半径仍是整数，
//!   线距 = (2·中心距 − 直径和) / 2 只在最后除一次 2；开方只做一次，比较用 256 位乘积；
//! - 坐标差与叉积用 i128 checked，溢出返回 None；坐标差不超过 2^62 时不会溢出（线距“图元对”路径
//!   的层外包框边长上限见 S-D Decision 的 ANALYTIC_COORD_BOUND_NM，engine measure/config.rs）。

use crate::flatten::mul_wide;
use crate::polygon::ScaledPoint;

/// m 倍距离的整数界：floor ≤ m·距离 ≤ ceil，ceil − floor ∈ {0, 1}，相等即 m·距离恰为整数。
///
/// 多个距离取最小值时 floor、ceil 分别取最小：结果仍是最小距离的 floor / ceil。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DistBound {
    pub floor: u128,
    pub ceil: u128,
}

impl DistBound {
    pub const ZERO: DistBound = DistBound { floor: 0, ceil: 0 };

    /// m·距离恰为整数。
    pub fn is_exact(self) -> bool {
        self.floor == self.ceil
    }

    /// 两个距离中较小者的界。
    pub fn min(self, other: DistBound) -> DistBound {
        DistBound {
            floor: self.floor.min(other.floor),
            ceil: self.ceil.min(other.ceil),
        }
    }
}

/// 精确的平方距离。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dist2 {
    /// 距离² = v。
    Square(u128),
    /// 距离 = cross / √len2（len2 > 0）。
    Ratio { cross: u128, len2: u128 },
}

impl Dist2 {
    pub const ZERO: Dist2 = Dist2::Square(0);

    /// m·距离的 floor / ceil（m ≥ 1）；m·距离 ≥ 2^64 或运算溢出时返回 None。
    pub fn bound(self, m: u128) -> Option<DistBound> {
        let (a, l2) = match self {
            // m·√v = m·v / √v；v = 0 时为 0
            Dist2::Square(0) => return Some(DistBound::ZERO),
            Dist2::Square(v) => return square_bound(v, m),
            Dist2::Ratio { cross, len2 } => (cross.checked_mul(m)?, len2),
        };
        if l2 == 0 {
            return None;
        }
        let floor = floor_div_sqrt(a, l2)?;
        // floor < 2^64，floor² 不溢出 u128
        let exact = mul_wide(floor * floor, l2) == mul_wide(a, a);
        Some(DistBound {
            floor,
            ceil: floor + u128::from(!exact),
        })
    }
}

/// ⌊√v⌋ 与 ⌈√v⌉。
pub fn isqrt_floor_ceil(v: u128) -> (u128, u128) {
    let s = v.isqrt();
    (s, if s * s == v { s } else { s + 1 })
}

/// m·√v 的 floor / ceil（v > 0）：m·⌊√v⌋ ≤ m·√v < m·(⌊√v⌋ + 1)，在其间二分，比较 t² ≤ m²·v（256 位）。
fn square_bound(v: u128, m: u128) -> Option<DistBound> {
    let s = v.isqrt();
    let target = mul_wide(m.checked_mul(m)?, v);
    let (mut lo, mut hi) = (m.checked_mul(s)?, m.checked_mul(s.checked_add(1)?)?);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if mul_wide(mid, mid) <= target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let exact = mul_wide(lo, lo) == target;
    Some(DistBound {
        floor: lo,
        ceil: lo + u128::from(!exact),
    })
}

/// ⌊a / √l2⌋（l2 > 0）：在 [a / ⌈√l2⌉, a / ⌊√l2⌋ + 1) 内二分，比较 t²·l2 ≤ a²（256 位）。
/// 结果 ≥ 2^64 时返回 None（t² 需在 u128 内）。
fn floor_div_sqrt(a: u128, l2: u128) -> Option<u128> {
    let (root_lo, root_hi) = isqrt_floor_ceil(l2);
    let a2 = mul_wide(a, a);
    let (mut lo, mut hi) = (a / root_hi, (a / root_lo).checked_add(1)?);
    if hi > 1 << 64 {
        return None;
    }
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if mul_wide(mid * mid, l2) <= a2 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// q − p（i128）。
fn sub(q: ScaledPoint, p: ScaledPoint) -> (i128, i128) {
    (
        i128::from(q.x) - i128::from(p.x),
        i128::from(q.y) - i128::from(p.y),
    )
}

fn cross(u: (i128, i128), v: (i128, i128)) -> Option<i128> {
    u.0.checked_mul(v.1)?.checked_sub(u.1.checked_mul(v.0)?)
}

fn dot(u: (i128, i128), v: (i128, i128)) -> Option<i128> {
    u.0.checked_mul(v.0)?.checked_add(u.1.checked_mul(v.1)?)
}

fn norm2(u: (i128, i128)) -> Option<u128> {
    let (x, y) = (u.0.unsigned_abs(), u.1.unsigned_abs());
    x.checked_mul(x)?.checked_add(y.checked_mul(y)?)
}

/// (b − a) × (p − a) 的符号：> 0 表示 p 在有向直线 a→b 左侧。
pub fn orient(a: ScaledPoint, b: ScaledPoint, p: ScaledPoint) -> Option<i128> {
    cross(sub(b, a), sub(p, a)).map(i128::signum)
}

/// 两点距离的平方。
pub fn point_point_dist2(p: ScaledPoint, q: ScaledPoint) -> Option<Dist2> {
    norm2(sub(q, p)).map(Dist2::Square)
}

/// 点 p 到线段 ab 的平方距离（a == b 时为到点 a 的距离）。
pub fn point_seg_dist2(p: ScaledPoint, a: ScaledPoint, b: ScaledPoint) -> Option<Dist2> {
    let e = sub(b, a);
    let w = sub(p, a);
    let len2 = norm2(e)?;
    let t = dot(w, e)?;
    if len2 == 0 || t <= 0 {
        return norm2(w).map(Dist2::Square);
    }
    if t.unsigned_abs() >= len2 {
        return point_point_dist2(p, b);
    }
    match cross(e, w)?.unsigned_abs() {
        0 => Some(Dist2::ZERO),
        cross => Some(Dist2::Ratio { cross, len2 }),
    }
}

/// 点 p 到线段 ab 的 m 倍距离界。
pub fn point_seg_dist(
    p: ScaledPoint,
    a: ScaledPoint,
    b: ScaledPoint,
    m: u128,
) -> Option<DistBound> {
    point_seg_dist2(p, a, b)?.bound(m)
}

/// 闭线段 ab 与 cd 是否有公共点（相交、端点接触或共线重叠）。
pub fn segments_intersect(
    a: ScaledPoint,
    b: ScaledPoint,
    c: ScaledPoint,
    d: ScaledPoint,
) -> Option<bool> {
    let (d1, d2) = (orient(a, b, c)?, orient(a, b, d)?);
    let (d3, d4) = (orient(c, d, a)?, orient(c, d, b)?);
    if d1 * d2 < 0 && d3 * d4 < 0 {
        return Some(true);
    }
    let on = |p: ScaledPoint, q: ScaledPoint, r: ScaledPoint, o: i128| {
        o == 0
            && r.x >= p.x.min(q.x)
            && r.x <= p.x.max(q.x)
            && r.y >= p.y.min(q.y)
            && r.y <= p.y.max(q.y)
    };
    Some(on(a, b, c, d1) || on(a, b, d, d2) || on(c, d, a, d3) || on(c, d, b, d4))
}

/// 线段 ab 与 cd 的 m 倍距离界：相交为 0，否则取四个端点到对边距离的最小值。
pub fn seg_seg_dist(
    a: ScaledPoint,
    b: ScaledPoint,
    c: ScaledPoint,
    d: ScaledPoint,
    m: u128,
) -> Option<DistBound> {
    if segments_intersect(a, b, c, d)? {
        return Some(DistBound::ZERO);
    }
    Some(
        point_seg_dist(a, c, d, m)?
            .min(point_seg_dist(b, c, d, m)?)
            .min(point_seg_dist(c, a, b, m)?)
            .min(point_seg_dist(d, a, b, m)?),
    )
}

/// 2 倍单位（m = 2）的线段距离界：线距 = (该值 − 两侧直径) / 2。
pub fn seg_seg_dist_2x(
    a: ScaledPoint,
    b: ScaledPoint,
    c: ScaledPoint,
    d: ScaledPoint,
) -> Option<DistBound> {
    seg_seg_dist(a, b, c, d, 2)
}

/// 闭合轮廓（首尾不重复）的边，零长度边跳过。
pub fn contour_edges(
    contour: &[ScaledPoint],
) -> impl Iterator<Item = (ScaledPoint, ScaledPoint)> + '_ {
    let n = contour.len();
    (0..n)
        .map(move |i| (contour[i], contour[(i + 1) % n]))
        .filter(|(a, b)| a != b)
}

/// 两组闭合轮廓的边对边最小 m 倍距离（只看边，不判断包含；任一组没有边时返回 None）。
pub fn polygon_edge_distance(
    a: &[Vec<ScaledPoint>],
    b: &[Vec<ScaledPoint>],
    m: u128,
) -> Option<DistBound> {
    let mut best: Option<DistBound> = None;
    for (p, q) in a.iter().flat_map(|c| contour_edges(c)) {
        for (r, s) in b.iter().flat_map(|c| contour_edges(c)) {
            let d = seg_seg_dist(p, q, r, s, m)?;
            best = Some(best.map_or(d, |x| x.min(d)));
            if d == DistBound::ZERO {
                return best;
            }
        }
    }
    best
}

/// 点相对闭合轮廓的环绕数（点在边上时返回 None 以外的任意值，调用方先判断是否在边上）。
///
/// 水平射线向右，向上穿过的边在点左侧计 +1，向下穿过的边在点右侧计 −1（端点按半开区间处理）。
pub fn winding(p: ScaledPoint, contour: &[ScaledPoint]) -> Option<i64> {
    let mut w = 0i64;
    for (a, b) in contour_edges(contour) {
        if a.y <= p.y {
            if b.y > p.y && orient(a, b, p)? > 0 {
                w += 1;
            }
        } else if b.y <= p.y && orient(a, b, p)? < 0 {
            w -= 1;
        }
    }
    Some(w)
}

/// 点在某条轮廓边上（含端点）。
pub fn on_contours(p: ScaledPoint, contours: &[Vec<ScaledPoint>]) -> Option<bool> {
    for (a, b) in contours.iter().flat_map(|c| contour_edges(c)) {
        if point_seg_dist2(p, a, b)? == Dist2::ZERO {
            return Some(true);
        }
    }
    Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: i64, y: i64) -> ScaledPoint {
        ScaledPoint { x, y }
    }

    fn b(floor: u128, ceil: u128) -> DistBound {
        DistBound { floor, ceil }
    }

    #[test]
    fn isqrt_floor_ceil_exact_and_between() {
        assert_eq!(isqrt_floor_ceil(0), (0, 0));
        assert_eq!(isqrt_floor_ceil(1), (1, 1));
        assert_eq!(isqrt_floor_ceil(2), (1, 2));
        assert_eq!(isqrt_floor_ceil(15), (3, 4));
        assert_eq!(isqrt_floor_ceil(16), (4, 4));
        // u128 上界：⌊√(2^128 − 1)⌋ = 2^64 − 1
        assert_eq!(isqrt_floor_ceil(u128::MAX), ((1 << 64) - 1, 1 << 64));
        let big = (1u128 << 62) * (1u128 << 62);
        assert_eq!(isqrt_floor_ceil(big), (1 << 62, 1 << 62));
        assert_eq!(isqrt_floor_ceil(big - 1), ((1 << 62) - 1, 1 << 62));
    }

    #[test]
    fn point_distances_in_2x_units() {
        // 3-4-5：2·5 = 10 精确
        assert_eq!(
            point_point_dist2(pt(0, 0), pt(3, 4)).unwrap().bound(2),
            Some(b(10, 10))
        );
        // √2·10^6：2·√2·10^6 = 2828427.12…
        assert_eq!(
            point_point_dist2(pt(0, 0), pt(1_000_000, 1_000_000))
                .unwrap()
                .bound(2),
            Some(b(2_828_427, 2_828_428))
        );
        // 垂足在线段内：(0, 1) 到 (0,0)-(300,400) 的距离 3/5，2 倍 = 1.2
        assert_eq!(
            point_seg_dist(pt(0, 1), pt(0, 0), pt(300, 400), 2),
            Some(b(1, 2))
        );
        // 垂足在端点外侧
        assert_eq!(
            point_seg_dist(pt(-3, -4), pt(0, 0), pt(10, 0), 2),
            Some(b(10, 10))
        );
        // 退化线段
        assert_eq!(
            point_seg_dist(pt(6, 8), pt(0, 0), pt(0, 0), 1),
            Some(b(10, 10))
        );
    }

    #[test]
    fn segment_distances_and_intersections() {
        let (a, bb) = (pt(0, 0), pt(10, 0));
        assert_eq!(segments_intersect(a, bb, pt(5, -1), pt(5, 1)), Some(true));
        assert_eq!(segments_intersect(a, bb, pt(10, 0), pt(12, 5)), Some(true));
        assert_eq!(segments_intersect(a, bb, pt(2, 0), pt(12, 0)), Some(true));
        assert_eq!(segments_intersect(a, bb, pt(11, 0), pt(12, 0)), Some(false));
        assert_eq!(
            seg_seg_dist_2x(a, bb, pt(5, -1), pt(5, 1)),
            Some(DistBound::ZERO)
        );
        assert_eq!(seg_seg_dist_2x(a, bb, pt(3, 7), pt(8, 7)), Some(b(14, 14)));
        // 端点之间：(10,0)-(11,1) 距离 √2
        assert_eq!(seg_seg_dist_2x(a, bb, pt(11, 1), pt(20, 10)), Some(b(2, 3)));
    }

    #[test]
    fn i128_extremes_do_not_overflow_silently() {
        let lim = (1i64 << 62) - 1;
        // 坐标差 2^63 − 2：平方和 < 2^127
        let d = point_point_dist2(pt(-lim, -lim), pt(lim, lim)).unwrap();
        let bound = d.bound(1).unwrap();
        assert_eq!(bound.floor, 13_043_817_825_332_782_209);
        assert!(!bound.is_exact());
        // 垂足在内部、大坐标：到 x 轴上长线段的距离精确
        let far = point_seg_dist(pt(0, lim), pt(-lim, 0), pt(lim, 0), 2).unwrap();
        assert_eq!(far, b(2 * lim as u128, 2 * lim as u128));
        // i64 两端的差超出 i128 叉积范围时返回 None，不回绕
        let max = pt(i64::MAX, i64::MAX);
        let min = pt(i64::MIN, i64::MIN);
        assert_eq!(point_seg_dist(pt(i64::MIN, i64::MAX), min, max, 2), None);
    }

    #[test]
    fn winding_and_polygon_distance() {
        let square = vec![pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10)];
        assert_eq!(winding(pt(5, 5), &square), Some(1));
        assert_eq!(winding(pt(15, 5), &square), Some(0));
        let cw: Vec<ScaledPoint> = square.iter().rev().copied().collect();
        assert_eq!(winding(pt(5, 5), &cw), Some(-1));
        assert_eq!(
            on_contours(pt(10, 5), std::slice::from_ref(&square)),
            Some(true)
        );
        let other = vec![pt(13, 4), pt(20, 4), pt(20, 6), pt(13, 6)];
        assert_eq!(polygon_edge_distance(&[square], &[other], 2), Some(b(6, 6)));
    }
}
