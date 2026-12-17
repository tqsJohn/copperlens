//! 标准光圈与 LM / LR / LS：孔不清除下层、矩形孔不随旋转、先镜像后旋转、region 忽略变换、
//! 矩形光圈直线的 Minkowski 凸包、矩形光圈圆弧不受支持、零尺寸，以及图元包围盒。

mod common;

use common::{arc, circle, codes, dec, expand, known, macro_ap, pt, rect, Layer};
use copperlens_geom::expand::{Expanded, Exposure, Shape};
use copperlens_model::aperture::ApertureDef;
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::{ArcDir, BBox, Mirror, Polarity, Segment};
use copperlens_model::nm::Nm;

const MM: i64 = 1_000_000;

fn vertices(shape: &Shape) -> Vec<(i64, i64)> {
    match shape {
        Shape::Polygon { vertices } => vertices.iter().map(|p| (p.x.0, p.y.0)).collect(),
        other => panic!("polygon expected, got {other:?}"),
    }
}

fn sorted(mut v: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    v.sort_unstable();
    v
}

fn group_parts(expanded: &Expanded, index: usize) -> Vec<(Exposure, Shape)> {
    match &known(expanded)[index].shape {
        Shape::Group { parts, .. } => parts.to_vec(),
        other => panic!("group expected, got {other:?}"),
    }
}

#[test]
fn standard_aperture_hole_is_group_not_clearing() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("1.0", Some("0.4")));
    layer.flash(10, 3 * MM, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(items.len(), 1);
    // 孔只挖去光圈自身，图元极性仍为 Dark，不清除下层图形
    assert_eq!(items[0].polarity, Polarity::Dark);
    let Shape::Group { at, parts, .. } = &items[0].shape else {
        panic!("group expected");
    };
    assert_eq!(*at, pt(3 * MM, 0));
    assert_eq!(
        parts[..],
        [
            (
                Exposure::On,
                Shape::Circle {
                    center: pt(0, 0),
                    diameter: Nm(MM)
                }
            ),
            (
                Exposure::Off,
                Shape::Circle {
                    center: pt(0, 0),
                    diameter: Nm(400_000)
                }
            ),
        ]
    );
}

#[test]
fn rect_hole_not_rotated() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, rect("2.0", "1.0", Some(("0.5", "0.3"))));
    layer.transform(Mirror::None, "90", "1");
    layer.flash(10, 0, 0);
    let expanded = expand(&layer.build());
    let parts = group_parts(&expanded, 0);
    assert_eq!(parts.len(), 2);
    // 外形旋转 90°
    assert_eq!(parts[0].0, Exposure::On);
    assert_eq!(
        sorted(vertices(&parts[0].1)),
        [
            (-500_000, -MM),
            (-500_000, MM),
            (500_000, -MM),
            (500_000, MM)
        ]
    );
    // 矩形孔保持原方向
    assert_eq!(parts[1].0, Exposure::Off);
    assert_eq!(
        sorted(vertices(&parts[1].1)),
        [
            (-250_000, -150_000),
            (-250_000, 150_000),
            (250_000, -150_000),
            (250_000, 150_000)
        ]
    );
    assert_eq!(codes(&expanded), ["geom_deprecated_rect_hole"]);
}

#[test]
fn lm_lr_order_mirror_then_rotate() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, rect("2.0", "1.0", None));
    // 中心在 (1, 0) 的 2 × 1 矩形：x ∈ [0, 2]，y ∈ [−0.5, 0.5]，关于 flash 点不对称
    layer.am("OFF", "21,1,2.0,1.0,1,0,0*");
    layer.ad(11, macro_ap("OFF", &[]));
    layer.transform(Mirror::X, "90", "1");
    layer.flash(10, 0, 0);
    layer.flash(11, 0, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    // 标准矩形：镜像后旋转 90°，顶点为 (±0.5, ±1)
    assert_eq!(
        sorted(vertices(&items[0].shape)),
        [
            (-500_000, -MM),
            (-500_000, MM),
            (500_000, -MM),
            (500_000, MM)
        ]
    );
    // 先镜像（x → −x：x ∈ [−2, 0]）再旋转 90°（(x, y) → (−y, x)）：x ∈ [−0.5, 0.5]，y ∈ [−2, 0]；
    // 若先旋转再镜像会得到 y ∈ [0, 2]
    let parts = group_parts(&expanded, 1);
    assert_eq!(
        sorted(vertices(&parts[0].1)),
        [
            (-500_000, -2 * MM),
            (-500_000, 0),
            (500_000, -2 * MM),
            (500_000, 0)
        ]
    );
    // 镜像后顶点仍为逆时针
    let v = vertices(&parts[0].1);
    let area2: i128 = (0..v.len())
        .map(|i| {
            let (p, q) = (v[i], v[(i + 1) % v.len()]);
            i128::from(p.0) * i128::from(q.1) - i128::from(q.0) * i128::from(p.1)
        })
        .sum();
    assert!(area2 > 0);
}

#[test]
fn transforms_ignored_for_regions() {
    let square = [pt(0, 0), pt(MM, 0), pt(MM, MM), pt(0, MM)];
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.transform(Mirror::XY, "45", "2");
    layer.region(&square);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    let Shape::Region { contours, .. } = &items[0].shape else {
        panic!("region expected");
    };
    assert_eq!(contours[0].start, square[0]);
    let ends: Vec<Segment> = square[1..]
        .iter()
        .chain(&square[..1])
        .map(|p| Segment::Line { to: *p })
        .collect();
    assert_eq!(contours[0].segments, ends);
    assert_eq!(items[0].origin.aperture, None);
}

#[test]
fn rect_draw_minkowski_hull() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, rect("0.2", "0.1", None));
    layer.line(10, pt(0, 0), pt(MM, MM));
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(
        vertices(&items[0].shape),
        [
            (-100_000, -50_000),
            (100_000, -50_000),
            (1_100_000, 950_000),
            (1_100_000, 1_050_000),
            (900_000, 1_050_000),
            (-100_000, 50_000)
        ]
    );
}

#[test]
fn arc_draw_with_rect_aperture_unsupported() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, rect("0.2", "0.1", None));
    layer.arc(10, arc(pt(MM, 0), pt(0, MM), pt(0, 0), ArcDir::Cw));
    let expanded = expand(&layer.build());
    assert!(expanded.items.is_blocked());
    assert_eq!(codes(&expanded), ["geom_draw_aperture_unsupported"]);
    assert_eq!(
        expanded.diagnostics[0].affected_outputs,
        ["layer:test.gbr/items"]
    );

    // 带孔的圆光圈也不能 draw
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(11, circle("0.2", Some("0.1")));
    layer.line(11, pt(0, 0), pt(MM, 0));
    let expanded = expand(&layer.build());
    assert_eq!(codes(&expanded), ["geom_draw_aperture_unsupported"]);
}

#[test]
fn zero_size_flash_skipped_with_info() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0", None));
    layer.flash(10, 0, 0);
    layer.flash(10, MM, 0);
    layer.line(10, pt(0, 0), pt(MM, 0));
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    // flash 跳过，draw 保留为宽度 0 的 Stroke
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].shape,
        Shape::Stroke {
            from: pt(0, 0),
            to: pt(MM, 0),
            width: Nm(0)
        }
    );
    // 每个 aperture 只报一次
    assert_eq!(codes(&expanded), ["geom_zero_size_aperture"]);
}

#[test]
fn obround_and_polygon_apertures() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(
        10,
        ApertureDef::Obround {
            x: dec("2.0"),
            y: dec("1.0"),
            hole: None,
        },
    );
    layer.ad(
        11,
        ApertureDef::Obround {
            x: dec("1.0"),
            y: dec("1.0"),
            hole: None,
        },
    );
    layer.ad(
        12,
        ApertureDef::Polygon {
            outer_diameter: dec("1.0"),
            vertices: 4,
            rotation_deg: dec("45"),
            hole: None,
        },
    );
    layer.flash(10, 0, 0);
    layer.flash(11, 0, 0);
    layer.transform(Mirror::None, "0", "0.5");
    layer.flash(10, 0, 0);
    layer.transform(Mirror::None, "0", "1");
    layer.flash(12, 0, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(
        items[0].shape,
        Shape::Stroke {
            from: pt(-500_000, 0),
            to: pt(500_000, 0),
            width: Nm(MM)
        }
    );
    assert_eq!(
        items[1].shape,
        Shape::Circle {
            center: pt(0, 0),
            diameter: Nm(MM)
        }
    );
    // LS0.5 缩放长度与宽度
    assert_eq!(
        items[2].shape,
        Shape::Stroke {
            from: pt(-250_000, 0),
            to: pt(250_000, 0),
            width: Nm(500_000)
        }
    );
    // 首顶点在 rotation = 45° 方向，半径 0.5：cos 45° = sin 45° 逐位相同
    assert_eq!(
        vertices(&items[3].shape),
        [
            (353_553, 353_553),
            (-353_553, 353_553),
            (-353_553, -353_553),
            (353_553, -353_553)
        ]
    );
}

#[test]
fn item_bbox_arcstroke_axis_extremes() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    // 圆心 (0, 0)、半径 5 mm，从 (3, 4) 逆时针到 (−3, 4)：跨过 90° 方向
    layer.arc(
        10,
        arc(
            pt(3 * MM, 4 * MM),
            pt(-3 * MM, 4 * MM),
            pt(0, 0),
            ArcDir::Ccw,
        ),
    );
    // 同一对端点顺时针：跨过 0°、270°、180°
    layer.arc(
        10,
        arc(
            pt(3 * MM, 4 * MM),
            pt(-3 * MM, 4 * MM),
            pt(0, 0),
            ArcDir::Cw,
        ),
    );
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    let half_width = 50_000;
    assert_eq!(
        items[0].bbox(),
        BBox {
            min: pt(-3 * MM - half_width, 4 * MM - half_width),
            max: pt(3 * MM + half_width, 5 * MM + half_width),
        }
    );
    assert_eq!(
        items[1].centerline_bbox(),
        BBox {
            min: pt(-5 * MM, -5 * MM),
            max: pt(5 * MM, 4 * MM),
        }
    );
}

#[test]
fn item_centerline_bbox_ignores_width() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    layer.line(10, pt(0, 0), pt(10 * MM, 0));
    let r = 2 * MM;
    layer.arc(10, arc(pt(r, 0), pt(r, 0), pt(0, 0), ArcDir::Ccw));
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(
        items[0].centerline_bbox(),
        BBox {
            min: pt(0, 0),
            max: pt(10 * MM, 0),
        }
    );
    assert_eq!(
        items[0].bbox(),
        BBox {
            min: pt(-50_000, -50_000),
            max: pt(10 * MM + 50_000, 50_000),
        }
    );
    let full = items[1].centerline_bbox();
    assert_eq!(full.width(), Some(Nm(2 * r)));
    assert_eq!(full.height(), Some(Nm(2 * r)));
    assert_eq!(items[1].bbox().width(), Some(Nm(2 * r + 100_000)));
}
