//! 块 aperture（AB）：LPC 下逐层翻转极性、块原点为文件原点、flash 变换作用于整个块、深度上限。

mod common;

use common::{arc, circle, codes, expand, known, pt, Layer};
use copperlens_geom::expand::{Expanded, Item, Shape};
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::{ArcDir, Mirror, Polarity, Segment};

const MM: i64 = 1_000_000;

fn center(item: &Item) -> (i64, i64) {
    match &item.shape {
        Shape::Circle { center, .. } => (center.x.0, center.y.0),
        other => panic!("circle expected, got {other:?}"),
    }
}

#[test]
fn ab_lpc_flips_polarity_nested() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(20, circle("0.5", None));
    // B1：一个 Dark 对象
    layer.begin_block(10);
    layer.lp(Polarity::Dark);
    layer.flash(20, 0, 0);
    layer.end();
    // B2：在 LPC 下 flash B1
    layer.begin_block(11);
    layer.lp(Polarity::Clear);
    layer.flash(10, 0, 0);
    layer.end();
    // B2 在 LPC 下 flash：翻转两次 → Dark；在 LPD 下 flash：翻转一次 → Clear
    layer.lp(Polarity::Clear);
    layer.flash(11, 0, 0);
    layer.lp(Polarity::Dark);
    layer.flash(11, 10 * MM, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    let polarities: Vec<Polarity> = items.iter().map(|item| item.polarity).collect();
    assert_eq!(polarities, [Polarity::Dark, Polarity::Clear]);
    // 最内层对象的 D 码与顶层对象下标
    assert!(items
        .iter()
        .all(|item| item.origin.aperture.is_some_and(|d| d.0 == 20)));
    assert_eq!(items[0].origin.object, 0);
    assert_eq!(items[1].origin.object, 1);
}

#[test]
fn ab_origin_is_file_origin() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(20, circle("0.5", None));
    layer.begin_block(10);
    layer.flash(20, MM, MM);
    layer.end();
    layer.flash(10, 10 * MM, 10 * MM);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(items.len(), 1);
    assert_eq!(center(&items[0]), (11 * MM, 11 * MM));
}

/// levels 层嵌套的块：D100 含一个圆 flash，D(100 + i) 含 D(100 + i − 1) 的 flash，顶层 flash 最外层。
fn nested(levels: u32) -> Expanded {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(20, circle("0.5", None));
    layer.begin_block(100);
    layer.flash(20, 0, 0);
    layer.end();
    for i in 1..levels {
        layer.begin_block(100 + i);
        layer.flash(100 + i - 1, 0, 0);
        layer.end();
    }
    layer.flash(100 + levels - 1, 0, 0);
    expand(&layer.build())
}

#[test]
fn ab_depth_exceeded_blocked() {
    // 32 层：允许
    assert_eq!(known(&nested(32)).len(), 1);
    // 33 层：超过 max_block_depth = 32
    let expanded = nested(33);
    assert!(expanded.items.is_blocked());
    assert_eq!(codes(&expanded), ["geom_block_depth_exceeded"]);
    assert_eq!(
        expanded.diagnostics[0].affected_outputs,
        ["layer:test.gbr/items"]
    );
}

#[test]
fn ab_flash_transform_applies_to_whole_block() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(20, circle("0.5", None));
    layer.ad(21, circle("0.1", None));
    layer.begin_block(10);
    layer.flash(20, MM, 0);
    layer.line(21, pt(0, 0), pt(MM, 0));
    layer.arc(21, arc(pt(MM, 0), pt(0, MM), pt(0, 0), ArcDir::Ccw));
    layer.region(&[pt(0, 0), pt(MM, 0), pt(0, MM)]);
    layer.end();
    // LR90：(1, 0) → (0, 1)
    layer.transform(Mirror::None, "90", "1");
    layer.flash(10, 10 * MM, 10 * MM);
    // LMX 再 LR90：(1, 0) → (−1, 0) → (0, −1)；单轴镜像使圆弧方向反转
    layer.transform(Mirror::X, "90", "1");
    layer.flash(10, 10 * MM, 10 * MM);
    // LS2：块内坐标与光圈尺寸都放大
    layer.transform(Mirror::None, "0", "2");
    layer.flash(10, 0, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(items.len(), 12);

    assert_eq!(center(&items[0]), (10 * MM, 11 * MM));
    assert_eq!(
        items[1].shape,
        Shape::Stroke {
            from: pt(10 * MM, 10 * MM),
            to: pt(10 * MM, 11 * MM),
            width: copperlens_model::nm::Nm(100_000)
        }
    );
    let Shape::ArcStroke { arc: a, .. } = &items[2].shape else {
        panic!("arc expected");
    };
    assert_eq!(
        (a.start, a.end, a.dir),
        (pt(10 * MM, 11 * MM), pt(9 * MM, 10 * MM), ArcDir::Ccw)
    );
    // region 随块变换放置（自身的 LM / LR / LS 不生效，但块的变换照常作用）
    let Shape::Region { contours, .. } = &items[3].shape else {
        panic!("region expected");
    };
    assert_eq!(contours[0].start, pt(10 * MM, 10 * MM));
    assert_eq!(
        contours[0].segments[0],
        Segment::Line {
            to: pt(10 * MM, 11 * MM)
        }
    );

    assert_eq!(center(&items[4]), (10 * MM, 9 * MM));
    let Shape::ArcStroke { arc: a, .. } = &items[6].shape else {
        panic!("arc expected");
    };
    assert_eq!(
        (a.start, a.end, a.dir),
        (pt(10 * MM, 9 * MM), pt(9 * MM, 10 * MM), ArcDir::Cw)
    );

    assert_eq!(center(&items[8]), (2 * MM, 0));
    assert_eq!(
        items[8].shape,
        Shape::Circle {
            center: pt(2 * MM, 0),
            diameter: copperlens_model::nm::Nm(MM)
        }
    );
}
