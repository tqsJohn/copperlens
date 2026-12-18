//! 圆弧圆心与圆弧判定。所有者：TASK-010
//!
//! - G75（多象限，GS §4.7.2）：圆心 = 起点 + (I, J)；起点 == 终点为 360° 整圆；
//! - G74（单象限，GS §8.1.10）：I / J 取绝对值，4 个候选圆心按 (+,+)、(−,+)、(+,−)、(−,−) 顺序，
//!   只保留在给定方向上扫角 ≤ 90° 的候选（dot(v0, v1) ≥ 0，且 cross(v0, v1) 在 CCW 时 ≥ 0、CW 时
//!   ≤ 0；cross == 0 的共线圆心按 GS §4.7.2.2 视为 nonsensical 并排除），取 |r0² − r1²| 最小者
//!   （相同时取靠前者）；起点 == 终点为 0° 弧；
//! - 圆心选择全部为 i128 精确运算；半径只在统计偏差时用 u128::isqrt 开方；
//! - G75 端点相距 > 0 且 < [`ARC_TINY_CHORD_NM`] 时可能在极小弧与近整圆之间翻转（GS §4.14.2）。

use copperlens_model::graphics::{Arc, ArcDir};
use copperlens_model::nm::{Nm, Point};

/// G75 圆弧端点距离的下限：小于它（且不为 0）时报 gerber_arc_tiny_chord。
pub(crate) const ARC_TINY_CHORD_NM: i64 = 1_000;

/// 半径偏差告警阈值的下限：阈值 = max(本值, 2 × 坐标分辨率)。
pub(crate) const ARC_DEVIATION_FLOOR_NM: i64 = 1_000;

/// 象限模式（G74 / G75，或覆盖参数 arc_mode）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum QuadrantMode {
    Single,
    Multi,
}

impl QuadrantMode {
    /// 覆盖参数 arc_mode 的取值。
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            QuadrantMode::Single => "single",
            QuadrantMode::Multi => "multi",
        }
    }
}

/// 解出的形状。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Arc(Arc),
    /// G74 起点 == 终点：0° 弧，按零长直线处理。
    ZeroLength,
}

/// 一段圆弧的判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub shape: Shape,
    /// 起点半径与终点半径之差（nm，非负）。
    pub deviation_nm: i64,
    /// G75 端点相距 > 0 且 < ARC_TINY_CHORD_NM。
    pub tiny_chord: bool,
}

/// 由起点、终点、I / J（nm）、方向与象限模式解出圆弧；G74 没有合格候选或运算溢出时返回 None。
pub(crate) fn resolve_arc(
    start: Point,
    end: Point,
    offset: (Nm, Nm),
    dir: ArcDir,
    mode: QuadrantMode,
) -> Option<Resolved> {
    match mode {
        QuadrantMode::Multi => {
            let center = Point {
                x: start.x.checked_add(offset.0)?,
                y: start.y.checked_add(offset.1)?,
            };
            let (v0, v1) = (vector(center, start), vector(center, end));
            let chord2 = norm2(vector(start, end))?;
            Some(Resolved {
                shape: Shape::Arc(Arc {
                    start,
                    end,
                    center,
                    dir,
                    full_circle: start == end,
                }),
                deviation_nm: deviation(norm2(v0)?, norm2(v1)?),
                tiny_chord: chord2 > 0 && chord2 < i128::from(ARC_TINY_CHORD_NM).pow(2),
            })
        }
        QuadrantMode::Single => {
            if start == end {
                return Some(Resolved {
                    shape: Shape::ZeroLength,
                    deviation_nm: 0,
                    tiny_chord: false,
                });
            }
            let (di, dj) = (offset.0 .0.checked_abs()?, offset.1 .0.checked_abs()?);
            let mut best: Option<(i128, Point, i128, i128)> = None;
            for (sx, sy) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
                let Some(center) = candidate(start, di * sx, dj * sy) else {
                    continue;
                };
                let (v0, v1) = (vector(center, start), vector(center, end));
                let (Some(dot), Some(cross)) = (dot(v0, v1), cross(v0, v1)) else {
                    continue;
                };
                let turns_right_way = match dir {
                    ArcDir::Ccw => cross >= 0,
                    ArcDir::Cw => cross <= 0,
                };
                // cross == 0（起点 ≠ 终点）时圆心与两端点共线或与端点重合，扫角为 0°，
                // 属于 GS §4.7.2.2 所说的 nonsensical 圆心，不作为候选
                if dot < 0 || cross == 0 || !turns_right_way {
                    continue;
                }
                let (Some(r0), Some(r1)) = (norm2(v0), norm2(v1)) else {
                    continue;
                };
                let score = (r0 - r1).abs();
                if best.is_none_or(|(s, ..)| score < s) {
                    best = Some((score, center, r0, r1));
                }
            }
            let (_, center, r0, r1) = best?;
            Some(Resolved {
                shape: Shape::Arc(Arc {
                    start,
                    end,
                    center,
                    dir,
                    full_circle: false,
                }),
                deviation_nm: deviation(r0, r1),
                tiny_chord: false,
            })
        }
    }
}

/// 候选圆心 start + (dx, dy)；溢出时为 None。
fn candidate(start: Point, dx: i64, dy: i64) -> Option<Point> {
    Some(Point {
        x: start.x.checked_add(Nm(dx))?,
        y: start.y.checked_add(Nm(dy))?,
    })
}

/// 向量 to − from（i128，不会溢出）。
fn vector(from: Point, to: Point) -> (i128, i128) {
    (
        i128::from(to.x.0) - i128::from(from.x.0),
        i128::from(to.y.0) - i128::from(from.y.0),
    )
}

fn dot(a: (i128, i128), b: (i128, i128)) -> Option<i128> {
    a.0.checked_mul(b.0)?.checked_add(a.1.checked_mul(b.1)?)
}

fn cross(a: (i128, i128), b: (i128, i128)) -> Option<i128> {
    a.0.checked_mul(b.1)?.checked_sub(a.1.checked_mul(b.0)?)
}

fn norm2(v: (i128, i128)) -> Option<i128> {
    v.0.checked_mul(v.0)?.checked_add(v.1.checked_mul(v.1)?)
}

/// |√r0² − √r1²|（整数平方根向下取整），只用于偏差统计。
fn deviation(r0_sq: i128, r1_sq: i128) -> i64 {
    let root = |v: i128| u128::try_from(v).map_or(0, u128::isqrt);
    i64::try_from(root(r0_sq).abs_diff(root(r1_sq))).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn center(r: Option<Resolved>) -> Point {
        match r.map(|r| r.shape) {
            Some(Shape::Arc(arc)) => arc.center,
            other => panic!("expected an arc, got {other:?}"),
        }
    }

    #[test]
    fn single_quadrant_picks_the_quarter_in_the_given_direction() {
        // 圆心 (0, 0)、半径 400：CCW 从 (400, 0) 到 (0, 400)，I / J 无符号
        let ccw = resolve_arc(
            p(400, 0),
            p(0, 400),
            (Nm(400), Nm(0)),
            ArcDir::Ccw,
            QuadrantMode::Single,
        );
        assert_eq!(center(ccw), p(0, 0));
        // 同样的端点按 CW 走：≤ 90° 的唯一圆心是 (400, 400)
        let cw = resolve_arc(
            p(400, 0),
            p(0, 400),
            (Nm(0), Nm(400)),
            ArcDir::Cw,
            QuadrantMode::Single,
        );
        assert_eq!(center(cw), p(400, 400));
        // 文件中带符号的 I / J 在 G74 下按绝对值处理
        let signed = resolve_arc(
            p(400, 0),
            p(0, 400),
            (Nm(-400), Nm(0)),
            ArcDir::Ccw,
            QuadrantMode::Single,
        );
        assert_eq!(center(signed), p(0, 0));
    }

    #[test]
    fn single_quadrant_without_candidate_is_unresolved() {
        // 半圆（180°）在单象限模式下没有合格候选
        let r = resolve_arc(
            p(400, 0),
            p(-400, 0),
            (Nm(400), Nm(0)),
            ArcDir::Ccw,
            QuadrantMode::Single,
        );
        assert_eq!(r, None);
    }

    #[test]
    fn zero_arc_full_circle_deviation_and_tiny_chord() {
        let zero = resolve_arc(
            p(5, 5),
            p(5, 5),
            (Nm(300), Nm(0)),
            ArcDir::Cw,
            QuadrantMode::Single,
        );
        assert_eq!(zero.map(|r| r.shape), Some(Shape::ZeroLength));
        let full = resolve_arc(
            p(5, 5),
            p(5, 5),
            (Nm(300), Nm(0)),
            ArcDir::Cw,
            QuadrantMode::Multi,
        )
        .expect("full circle");
        assert!(
            matches!(full.shape, Shape::Arc(arc) if arc.full_circle && arc.center == p(305, 5))
        );
        assert!(!full.tiny_chord);
        // 半径 5000 与 5007：偏差 7
        let off = resolve_arc(
            p(0, 0),
            p(5000, 5007),
            (Nm(5000), Nm(0)),
            ArcDir::Cw,
            QuadrantMode::Multi,
        )
        .expect("arc");
        assert_eq!(off.deviation_nm, 7);
        let tiny = resolve_arc(
            p(0, 0),
            p(500, 0),
            (Nm(250), Nm(9000)),
            ArcDir::Ccw,
            QuadrantMode::Multi,
        )
        .expect("tiny");
        assert!(tiny.tiny_chord);
    }
}
