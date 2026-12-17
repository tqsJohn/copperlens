//! measure 工作量预算的展平顶点估计（SEC-003）。所有者：TASK-008
//!
//! compose / 面积证书 / 线距之前，按图元估计多边形化后的顶点数，与单层上限
//! [`MEASURE_LAYER_VERTEX_MAX`](super::config::MEASURE_LAYER_VERTEX_MAX) 及包级计数器比较（见
//! measure.rs 的 `charge_layer_work`）。n(r) 为半径 r 的整圆离散阶数
//! [`flatten_order`]`(r).n`（8..=GRID_N_MAX），与 TASK-013 多边形化的取值一致：
//!
//! - Circle：直径 ≤ 0 时为 0，否则 n(⌈d/2⌉)；
//! - Stroke：宽 0 时为 2，否则 n(⌈w/2⌉) + 2（两个半圆端帽与两条侧边）；
//! - ArcStroke：r_hi = ⌈√max(|s − c|², |e − c|²)⌉；宽 0 时为 n(r_hi) + 2，否则
//!   2·n(r_hi + ⌈w/2⌉) + n(⌈w/2⌉) + 4（内外两条弧与两个端帽）；
//! - Polygon：顶点数；Region：Σ 轮廓 (1 + Σ 段（Line 计 1，Arc 计 n(该弧的 r_hi)）)；
//! - Group：Σ 部件。部件按 GroupKey 共享，但每次 flash 都要多边形化全部部件，所以每个 Group 图元都
//!   按其部件重新计（flash × parts）。
//!
//! 全部加法与乘法饱和，估计只用于与上限比较。

use copperlens_geom::distance::isqrt_floor_ceil;
use copperlens_geom::expand::{Item, Shape};
use copperlens_geom::flatten::flatten_order;
use copperlens_geom::polygon::SCALE_S;
use copperlens_model::graphics::{Arc, Segment};
use copperlens_model::nm::Point;

/// 一个形状展平后的顶点数估计（见模块文档）。
pub(super) fn shape_vertex_estimate(shape: &Shape) -> u64 {
    match shape {
        Shape::Circle { diameter, .. } => {
            if diameter.0 <= 0 {
                0
            } else {
                order(half_up(diameter.0))
            }
        }
        Shape::Stroke { width, .. } => {
            if width.0 == 0 {
                2
            } else {
                order(half_up(width.0)).saturating_add(2)
            }
        }
        Shape::ArcStroke { arc, width } => {
            let r_hi = arc_r_hi(arc);
            if width.0 == 0 {
                order(r_hi).saturating_add(2)
            } else {
                let h = half_up(width.0);
                order(r_hi.saturating_add(h))
                    .saturating_mul(2)
                    .saturating_add(order(h))
                    .saturating_add(4)
            }
        }
        Shape::Polygon { vertices } => count(vertices.len()),
        Shape::Region { contours, .. } => contours
            .iter()
            .map(|contour| {
                contour
                    .segments
                    .iter()
                    .map(|segment| match segment {
                        Segment::Line { .. } => 1,
                        Segment::Arc(arc) => order(arc_r_hi(arc)),
                    })
                    .fold(1, u64::saturating_add)
            })
            .fold(0, u64::saturating_add),
        Shape::Group { parts, .. } => parts
            .iter()
            .map(|(_, part)| shape_vertex_estimate(part))
            .fold(0, u64::saturating_add),
    }
}

/// 一层全部图元的展平顶点估计之和。
pub(super) fn layer_vertex_estimate(items: &[Item]) -> u64 {
    items
        .iter()
        .map(|item| shape_vertex_estimate(&item.shape))
        .fold(0, u64::saturating_add)
}

/// 半径 r（nm）的整圆离散阶数 N。
fn order(r_nm: i64) -> u64 {
    u64::from(flatten_order(r_nm.saturating_mul(SCALE_S)).n)
}

/// ⌈v / 2⌉（v 取绝对值）。
fn half_up(v: i64) -> i64 {
    let v = v.saturating_abs();
    v / 2 + v % 2
}

/// 圆弧起止半径的较大者，向上取整（nm）。
fn arc_r_hi(arc: &Arc) -> i64 {
    let r2 = dist2(arc.start, arc.center).max(dist2(arc.end, arc.center));
    i64::try_from(isqrt_floor_ceil(r2).1).unwrap_or(i64::MAX)
}

fn dist2(p: Point, c: Point) -> u128 {
    let dx = (i128::from(p.x.0) - i128::from(c.x.0)).unsigned_abs();
    let dy = (i128::from(p.y.0) - i128::from(c.y.0)).unsigned_abs();
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc as Shared;

    use copperlens_geom::expand::{Exposure, GroupKey, Item, ItemOrigin, Shape};
    use copperlens_model::graphics::{ApertureTransform, DCode, Polarity, SrcPos};
    use copperlens_model::nm::{Nm, Point};

    use super::{layer_vertex_estimate, shape_vertex_estimate};
    use crate::measure::config::MEASURE_LAYER_VERTEX_MAX;

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn circle(x: i64, y: i64, diameter: i64) -> Shape {
        Shape::Circle {
            center: pt(x, y),
            diameter: Nm(diameter),
        }
    }

    fn item(shape: Shape) -> Item {
        Item {
            polarity: Polarity::Dark,
            shape,
            origin: ItemOrigin {
                object: 0,
                instance: 0,
                pos: SrcPos {
                    byte_start: 0,
                    byte_end: 0,
                    line: 1,
                    col: 1,
                },
                aperture: None,
            },
        }
    }

    #[test]
    fn vertex_estimate_c06_flash_is_128() {
        assert_eq!(shape_vertex_estimate(&circle(0, 0, 600_000)), 128);
        assert_eq!(shape_vertex_estimate(&circle(0, 0, 0)), 0);
    }

    #[test]
    fn vertex_estimate_group_counts_parts() {
        let parts: Shared<[(Exposure, Shape)]> = Shared::from(vec![
            (Exposure::On, circle(0, 0, 600_000)),
            (Exposure::Off, circle(0, 0, 600_000)),
            (
                Exposure::On,
                Shape::Polygon {
                    vertices: vec![pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10)],
                },
            ),
        ]);
        let group = |x: i64| {
            item(Shape::Group {
                key: GroupKey {
                    aperture: DCode(10),
                    transform: ApertureTransform::IDENTITY,
                },
                at: pt(x, 0),
                parts: parts.clone(),
            })
        };
        assert_eq!(shape_vertex_estimate(&group(0).shape), 128 + 128 + 4);
        // 部件共享，但每次 flash 都重新计
        let items: Vec<Item> = (0..3).map(|k| group(k * 1_000_000)).collect();
        assert_eq!(layer_vertex_estimate(&items), 3 * 260);
    }

    #[test]
    fn gap1_scale_layer_under_layer_max() {
        let mut items: Vec<Item> = Vec::new();
        for j in 0..100 {
            for i in 0..100 {
                items.push(item(circle(i * 1_000_000, j * 1_000_000, 600_000)));
            }
        }
        for k in 0..134 {
            items.push(item(Shape::Stroke {
                from: pt(0, k * 700_000),
                to: pt(99_000_000, k * 700_000),
                width: Nm(250_000),
            }));
        }
        let estimate = layer_vertex_estimate(&items);
        println!("GAP-1 scale vertex estimate: {estimate}");
        assert!(estimate < MEASURE_LAYER_VERTEX_MAX / 2, "{estimate}");
    }
}
