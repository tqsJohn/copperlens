//! annotate 的标记叠加层与 nm → 像素换算。所有者：TASK-016
//!
//! - 每个标记 = 一个圆环（整圆 ArcStroke）+ 水平 / 竖直两条描边组成的十字，中心在 finding 的位置；
//!   尺寸按像素固定（[`MARKER_RADIUS_PX`] / [`MARKER_STROKE_PX`] / [`MARKER_ARM_PX`]），按 dpi 换算为 nm：
//!   `div_round_half_even(px · 25_400_000, dpi)`；
//! - 颜色：fail (229, 53, 44)、uncertain (241, 145, 86)，alpha 255；blocked / pass 不画，不画文字；
//! - 叠加层顺序：先 uncertain、后 fail（fail 画在最上面）；没有该类标记时不生成该层；
//! - [`to_px`]：nm → 整像素（与画布同一原点与镜像），`div_floor(d · dpi, 25_400_000)`，d 取
//!   x − x0（bottom 视角镜像时 x1 − x）与 y1 − y。

use copperlens_geom::expand::{Item, ItemOrigin, Shape};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::graphics::{Arc, ArcDir, BBox, Polarity, SrcPos};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::{div_floor, div_round_half_even};
use copperlens_spec::request::Side;

use super::palette::{Rgb, Style};
use super::transform::nm_per_inch;
use crate::load::synthetic_kind;

/// 圆环（中心线）半径，像素。
pub(crate) const MARKER_RADIUS_PX: u32 = 12;
/// 圆环与十字的线宽，像素。
pub(crate) const MARKER_STROKE_PX: u32 = 3;
/// 十字的半长，像素。
pub(crate) const MARKER_ARM_PX: u32 = 8;

/// fail 标记颜色（CIS Medical）。
pub(crate) const FAIL_RGB: Rgb = Rgb(229, 53, 44);
/// uncertain 标记颜色（CIS Industrial）。
pub(crate) const UNCERTAIN_RGB: Rgb = Rgb(241, 145, 86);
/// 标记的固定 alpha。
pub(crate) const MARKER_ALPHA: u8 = 255;

/// 标记类别（对应 finding 的 verdict）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkerKind {
    Fail,
    Uncertain,
}

/// 一个标记：中心（nm）与类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Marker {
    pub at: Point,
    pub kind: MarkerKind,
}

/// 一个叠加层：画在全部层之上，不出现在 render data 的 layers 中。
#[derive(Debug)]
pub(crate) struct Overlay {
    /// "annotate_markers_uncertain" | "annotate_markers_fail"
    pub name: &'static str,
    pub items: Vec<Item>,
    pub style: Style,
}

/// px 像素在 dpi 下的 nm 长度：div_round_half_even(px · 25_400_000, dpi)，超出 i64 时饱和。
pub(crate) fn px_to_nm(px: u32, dpi: u32) -> Nm {
    let nm =
        div_round_half_even(i128::from(px) * nm_per_inch(), i128::from(dpi)).unwrap_or(i128::MAX);
    Nm(i64::try_from(nm).unwrap_or(i64::MAX))
}

/// 标记的叠加层：先 uncertain 层、后 fail 层；没有该类标记时不生成该层。
pub(crate) fn marker_overlays(markers: &[Marker], dpi: u32) -> Vec<Overlay> {
    let layers = [
        (
            MarkerKind::Uncertain,
            "annotate_markers_uncertain",
            UNCERTAIN_RGB,
        ),
        (MarkerKind::Fail, "annotate_markers_fail", FAIL_RGB),
    ];
    let mut overlays = Vec::with_capacity(layers.len());
    for (kind, name, rgb) in layers {
        let items: Vec<Item> = markers
            .iter()
            .enumerate()
            .filter(|(_, marker)| marker.kind == kind)
            .flat_map(|(index, marker)| marker_items(index, marker.at, dpi))
            .collect();
        if items.is_empty() {
            continue;
        }
        overlays.push(Overlay {
            name,
            items,
            style: Style {
                rgb,
                alpha: MARKER_ALPHA,
            },
        });
    }
    overlays
}

/// 一个标记的三个图元：圆环、水平描边、竖直描边。
fn marker_items(index: usize, at: Point, dpi: u32) -> [Item; 3] {
    let r = px_to_nm(MARKER_RADIUS_PX, dpi);
    let width = px_to_nm(MARKER_STROKE_PX, dpi);
    let a = px_to_nm(MARKER_ARM_PX, dpi);
    let start = offset(at, r, Nm(0));
    let ring = Shape::ArcStroke {
        arc: Arc {
            start,
            end: start,
            center: at,
            dir: ArcDir::Ccw,
            full_circle: true,
        },
        width,
    };
    let horizontal = Shape::Stroke {
        from: offset(at, Nm(-a.0), Nm(0)),
        to: offset(at, a, Nm(0)),
        width,
    };
    let vertical = Shape::Stroke {
        from: offset(at, Nm(0), Nm(-a.0)),
        to: offset(at, Nm(0), a),
        width,
    };
    [ring, horizontal, vertical].map(|shape| Item {
        polarity: Polarity::Dark,
        origin: ItemOrigin {
            object: u32::try_from(index).unwrap_or(u32::MAX),
            instance: 0,
            pos: SrcPos {
                byte_start: 0,
                byte_end: 0,
                line: 1,
                col: 1,
            },
            aperture: None,
            kind: synthetic_kind(&shape),
            attrs: AttrSetId::EMPTY,
            block: None,
        },
        shape,
    })
}

/// at + (dx, dy)，饱和加法。
fn offset(at: Point, dx: Nm, dy: Nm) -> Point {
    Point {
        x: Nm(at.x.0.saturating_add(dx.0)),
        y: Nm(at.y.0.saturating_add(dy.0)),
    }
}

/// 点 p（nm）在画布（bbox、side、dpi）上的整像素坐标：dx = x − x0（bottom 时 x1 − x）、
/// dy = y1 − y，各自 div_floor(d · dpi, 25_400_000)，超出 i64 时饱和。
pub(crate) fn to_px(bbox: BBox, side: Side, dpi: u32, p: Point) -> (i64, i64) {
    let span = |lo: Nm, hi: Nm| i128::from(hi.0) - i128::from(lo.0);
    let dx = match side {
        Side::Top => span(bbox.min.x, p.x),
        Side::Bottom => span(p.x, bbox.max.x),
    };
    let dy = span(p.y, bbox.max.y);
    let px = |d: i128| {
        let v = d
            .checked_mul(i128::from(dpi))
            .and_then(|v| div_floor(v, nm_per_inch()));
        match v {
            Some(v) => i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX }),
            None if d < 0 => i64::MIN,
            None => i64::MAX,
        }
    };
    (px(dx), px(dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: i64 = 1_000_000;

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    #[test]
    fn px_to_nm_at_254_dpi() {
        assert_eq!(px_to_nm(MARKER_RADIUS_PX, 254), Nm(1_200_000));
        assert_eq!(px_to_nm(MARKER_STROKE_PX, 254), Nm(300_000));
        assert_eq!(px_to_nm(MARKER_ARM_PX, 254), Nm(800_000));
        // 25_400_000 · 12 / 600 = 508_000
        assert_eq!(px_to_nm(MARKER_RADIUS_PX, 600), Nm(508_000));
    }

    #[test]
    fn to_px_mirrors_bottom() {
        let bbox = BBox {
            min: pt(-3 * MM, 0),
            max: pt(47 * MM + 123, 30 * MM),
        };
        let dpi = 254;
        let full = div_floor(
            i128::from(bbox.max.x.0 - bbox.min.x.0) * i128::from(dpi),
            nm_per_inch(),
        )
        .map(|v| i64::try_from(v).unwrap_or(i64::MAX));
        for p in [pt(0, 0), pt(12_345_678, 7 * MM), pt(47 * MM + 123, 30 * MM)] {
            let (top_x, top_y) = to_px(bbox, Side::Top, dpi, p);
            let (bottom_x, bottom_y) = to_px(bbox, Side::Bottom, dpi, p);
            assert_eq!(top_y, bottom_y);
            let sum = Some(top_x + bottom_x);
            assert!(
                sum == full || sum == full.map(|f| f - 1),
                "{p:?}: {sum:?} vs {full:?}"
            );
        }
        // 10 mm 在 254 dpi 下为 100 px
        assert_eq!(to_px(bbox, Side::Top, dpi, pt(7 * MM, 20 * MM)), (100, 100));
    }

    #[test]
    fn marker_overlays_order() {
        let markers = [
            Marker {
                at: pt(0, 0),
                kind: MarkerKind::Fail,
            },
            Marker {
                at: pt(MM, MM),
                kind: MarkerKind::Uncertain,
            },
            Marker {
                at: pt(2 * MM, 0),
                kind: MarkerKind::Fail,
            },
        ];
        let overlays = marker_overlays(&markers, 254);
        let names: Vec<&str> = overlays.iter().map(|o| o.name).collect();
        assert_eq!(
            names,
            ["annotate_markers_uncertain", "annotate_markers_fail"]
        );
        assert_eq!(overlays[0].style.rgb, UNCERTAIN_RGB);
        assert_eq!(overlays[1].style.rgb, FAIL_RGB);
        assert_eq!(overlays[0].items.len(), 3);
        assert_eq!(overlays[1].items.len(), 6);
        // 标记下标作为 origin.object
        let objects: Vec<u32> = overlays[1].items.iter().map(|i| i.origin.object).collect();
        assert_eq!(objects, [0, 0, 0, 2, 2, 2]);
        // 只有 fail 时只有 fail 层
        let only_fail = marker_overlays(&markers[..1], 254);
        assert_eq!(only_fail.len(), 1);
        assert_eq!(only_fail[0].name, "annotate_markers_fail");
        assert!(marker_overlays(&[], 254).is_empty());
    }

    #[test]
    fn marker_ring_and_cross_geometry() {
        let items = marker_items(0, pt(5 * MM, 5 * MM), 254);
        let Shape::ArcStroke { arc, width } = &items[0].shape else {
            panic!("ring is not an arc stroke: {:?}", items[0].shape);
        };
        assert_eq!(arc.start, pt(6_200_000, 5 * MM));
        assert_eq!(arc.end, arc.start);
        assert!(arc.full_circle);
        assert_eq!(*width, Nm(300_000));
        assert_eq!(
            items[1].shape,
            Shape::Stroke {
                from: pt(4_200_000, 5 * MM),
                to: pt(5_800_000, 5 * MM),
                width: Nm(300_000),
            }
        );
        assert_eq!(
            items[2].shape,
            Shape::Stroke {
                from: pt(5 * MM, 4_200_000),
                to: pt(5 * MM, 5_800_000),
                width: Nm(300_000),
            }
        );
    }
}
