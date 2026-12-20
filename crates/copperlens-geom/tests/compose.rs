//! 按极性 run 合成：dark → clear → dark 的精确面积、clear 只作用于之前的对象、region 填充规则
//! 歧义与 region_fill 覆盖、Group 只合成一次并平移、同一 run 内共线 stroke 先合并。

mod common;

use common::{expand, known, macro_ap, pt, Layer, PATH};
use copperlens_geom::area::area2_checked;
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, Composed, RegionFill};
use copperlens_geom::expand::{Item, ItemKind, ItemOrigin, Shape};
use copperlens_geom::polygon::{polygonize, ScaledPoint, ScaledShape, SCALE_S};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::decimal::LengthUnit;
use copperlens_model::diag::{ConsequenceValue, ResolveArg, Severity};
use copperlens_model::graphics::{Contour, Polarity, RegionValidity, Segment, SrcPos};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;

const MM: i64 = 1_000_000;

const POS: SrcPos = SrcPos {
    byte_start: 100,
    byte_end: 110,
    line: 3,
    col: 1,
};

fn options(region_fill: Option<RegionFill>) -> ComposeOptions {
    ComposeOptions {
        layer_path: PATH.to_owned(),
        region_fill,
    }
}

fn item(polarity: Polarity, shape: Shape) -> Item {
    Item {
        polarity,
        origin: ItemOrigin {
            object: 0,
            instance: 0,
            pos: POS,
            aperture: None,
            kind: shape_kind(&shape),
            attrs: AttrSetId::EMPTY,
            block: None,
        },
        shape,
    }
}

/// 合成图元按形状取对象种类：Stroke → draw、ArcStroke → arc、Region → region，其余 → flash。
fn shape_kind(shape: &Shape) -> ItemKind {
    match shape {
        Shape::Stroke { .. } => ItemKind::Draw,
        Shape::ArcStroke { .. } => ItemKind::Arc,
        Shape::Region { .. } => ItemKind::Region,
        Shape::Circle { .. } | Shape::Polygon { .. } | Shape::Group { .. } => ItemKind::Flash,
    }
}

/// 以原点为中心、边长 side 的逆时针方形。
fn square(side: i64) -> Vec<Point> {
    let h = side / 2;
    vec![pt(-h, -h), pt(h, -h), pt(h, h), pt(-h, h)]
}

/// 由直线段组成、回到起点的轮廓。
fn contour(points: &[Point]) -> Contour {
    Contour {
        start: points[0],
        segments: points[1..]
            .iter()
            .chain(&points[..1])
            .map(|p| Segment::Line { to: *p })
            .collect(),
        pos: POS,
    }
}

/// S²。
fn s2() -> i128 {
    i128::from(SCALE_S).pow(2)
}

/// 未被阻断的 shapes 的两倍面积。
fn area2(composed: &Composed) -> i128 {
    let shapes = composed
        .shapes
        .known()
        .unwrap_or_else(|| panic!("shapes blocked: {:#?}", composed.diagnostics));
    area2_checked(shapes).expect("area fits i128")
}

fn compose_stream(layer: Layer, region_fill: Option<RegionFill>) -> Composed {
    let expanded = expand(&layer.build());
    compose_layer(known(&expanded), &options(region_fill))
}

#[test]
fn dark_clear_dark_golden_area() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.region(&square(10 * MM));
    layer.lp(Polarity::Clear);
    layer.region(&square(4 * MM));
    layer.lp(Polarity::Dark);
    layer.region(&square(2 * MM));
    let composed = compose_stream(layer, None);
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
    // 100 − 16 + 4 = 88 mm²
    assert_eq!(area2(&composed), 2 * 88 * 10i128.pow(12) * s2());
    // 只有直线段：多边形精确，区间宽度为 0
    assert_eq!((composed.sliver_plus, composed.sliver_minus), (0, 0));
}

#[test]
fn clear_before_dark_does_not_clear_later_dark() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.lp(Polarity::Clear);
    layer.region(&square(4 * MM));
    layer.lp(Polarity::Dark);
    layer.region(&square(2 * MM));
    let composed = compose_stream(layer, None);
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
    assert_eq!(area2(&composed), 2 * 4 * 10i128.pow(12) * s2());
}

#[test]
fn region_nonzero_vs_evenodd_ambiguous() {
    // 同一个 2 × 2 mm 方形绕两圈：nonzero 4 mm²，evenodd 0
    let side = square(2 * MM);
    let twice: Vec<Point> = side.iter().chain(&side).copied().collect();
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.region(&twice);
    let composed = compose_stream(layer, None);
    let [d] = composed.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {:#?}", composed.diagnostics);
    };
    assert_eq!(d.code.as_str(), "geom_region_fill_ambiguous");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(d.spans[0].path, PATH);
    assert_eq!(d.affected_outputs, ["layer:test.gbr/copper_area"]);
    assert_eq!(composed.shapes, ResultValue::Blocked(vec![d.id.clone()]));
    let fills: Vec<&str> = d
        .candidates
        .iter()
        .map(|c| c.interpretation["region_fill"].as_str())
        .collect();
    assert_eq!(fills, ["nonzero", "evenodd", "skip"]);
    let areas: Vec<&ConsequenceValue> = d
        .candidates
        .iter()
        .map(|c| &c.consequence["area_um2"])
        .collect();
    assert_eq!(
        areas,
        [
            &ConsequenceValue::Int(4_000_000),
            &ConsequenceValue::Int(0),
            &ConsequenceValue::Int(0)
        ]
    );
    let resolve: Vec<ResolveArg> = fills
        .iter()
        .map(|v| ResolveArg::file_override("region_fill", PATH, v))
        .collect();
    assert_eq!(d.resolve_with, resolve);
}

#[test]
fn region_fill_override_resolves() {
    // 同向嵌套的两个方形在同一个 region 中：nonzero 4 mm²、evenodd 3 mm²、skip 0
    let items = [item(
        Polarity::Dark,
        Shape::Region {
            contours: vec![contour(&square(2 * MM)), contour(&square(MM))],
            validity: RegionValidity::Valid,
        },
    )];
    let blocked = compose_layer(&items, &options(None));
    let [d] = blocked.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {:#?}", blocked.diagnostics);
    };
    assert_eq!(d.code.as_str(), "geom_region_fill_ambiguous");
    let expected = [
        (RegionFill::NonZero, 4_000_000),
        (RegionFill::EvenOdd, 3_000_000),
        (RegionFill::Skip, 0),
    ];
    for (fill, um2) in expected {
        let candidate = d
            .candidates
            .iter()
            .find(|c| c.interpretation["region_fill"] == fill.as_str())
            .unwrap_or_else(|| panic!("candidate {} missing", fill.as_str()));
        assert_eq!(
            candidate.consequence["area_um2"],
            ConsequenceValue::Int(um2)
        );
        let resolved = compose_layer(&items, &options(Some(fill)));
        assert!(
            resolved.diagnostics.is_empty(),
            "{:#?}",
            resolved.diagnostics
        );
        // µm² → 两倍面积（(1/S nm)²）
        assert_eq!(
            area2(&resolved),
            i128::from(um2) * 2_000_000 * s2(),
            "{fill:?}"
        );
    }
}

#[test]
fn invalid_region_needs_region_fill() {
    // 未闭合的轮廓：布尔引擎按直线隐式闭合，两种规则都是 4 mm²，但仍需 region_fill
    let mut open = contour(&square(2 * MM));
    open.segments.pop();
    let items = [item(
        Polarity::Dark,
        Shape::Region {
            contours: vec![open],
            validity: RegionValidity::Unclosed,
        },
    )];
    let blocked = compose_layer(&items, &options(None));
    let [d] = blocked.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {:#?}", blocked.diagnostics);
    };
    assert_eq!(d.code.as_str(), "geom_region_invalid");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.candidates.len(), 3);
    assert_eq!(blocked.shapes, ResultValue::Blocked(vec![d.id.clone()]));

    let resolved = compose_layer(&items, &options(Some(RegionFill::NonZero)));
    assert!(
        resolved.diagnostics.is_empty(),
        "{:#?}",
        resolved.diagnostics
    );
    assert_eq!(area2(&resolved), 2 * 4 * 10i128.pow(12) * s2());
    let skipped = compose_layer(&items, &options(Some(RegionFill::Skip)));
    assert_eq!(skipped.shapes, ResultValue::Known(Vec::new()));
}

/// 每条轮廓从最小顶点起，再把形状排序：与布尔引擎输出的起点无关的比较形式。
fn normalized(mut shapes: Vec<ScaledShape>) -> Vec<ScaledShape> {
    fn rotate(contour: &mut [ScaledPoint]) {
        if let Some(min) = (0..contour.len()).min_by_key(|&i| contour[i]) {
            contour.rotate_left(min);
        }
    }
    for shape in &mut shapes {
        rotate(&mut shape.outer);
        shape.holes.iter_mut().for_each(|h| rotate(h));
        shape.holes.sort();
    }
    shapes.sort_by(|a, b| a.outer.cmp(&b.outer));
    shapes
}

fn shifted(points: &[ScaledPoint], dx: i64) -> Vec<ScaledPoint> {
    points
        .iter()
        .map(|p| ScaledPoint {
            x: p.x + dx,
            y: p.y,
        })
        .collect()
}

#[test]
fn group_composed_once_and_translated() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("THERMAL", "7,0,0,1.0,0.6,0.2,0");
    layer.ad(10, macro_ap("THERMAL", &[]));
    layer.flash(10, 0, 0);
    layer.flash(10, 5 * MM, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    assert_eq!(items.len(), 2);

    let composed = compose_layer(items, &options(None));
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
    assert_eq!(composed.stats.group_cache_hits, 1);
    // Group 本地合成一次（On 并、Off 减）+ 本层 Dark run 的一次 Union
    assert_eq!(composed.stats.overlay_calls, 3);

    // 两处的多边形逐点相差 (5 mm, 0)
    let dx = 5 * MM * SCALE_S;
    let first = polygonize(&items[0]).expect("polygonize");
    let second = polygonize(&items[1]).expect("polygonize");
    let moved: Vec<Vec<ScaledPoint>> = first.contours.iter().map(|c| shifted(c, dx)).collect();
    assert_eq!(moved, second.contours);
    assert_eq!(
        (first.sliver_plus, first.sliver_minus),
        (second.sliver_plus, second.sliver_minus)
    );

    // 合成结果：左右两个 thermal 各 4 块，平移后相同
    let shapes = composed.shapes.known().expect("known").clone();
    let (left, right): (Vec<_>, Vec<_>) = shapes.into_iter().partition(|s| s.outer[0].x < dx / 2);
    assert_eq!(left.len(), 4);
    let left_moved = left
        .iter()
        .map(|s| ScaledShape {
            outer: shifted(&s.outer, dx),
            holes: s.holes.iter().map(|h| shifted(h, dx)).collect(),
        })
        .collect();
    assert_eq!(normalized(left_moved), normalized(right));
    assert_eq!(
        composed.sliver_plus,
        first.sliver_plus + second.sliver_plus,
        "dark × On 的条带计入 sliver_plus"
    );
}

#[test]
fn collinear_strokes_in_a_run_merge_before_polygonizing() {
    let stroke = |from: Point, to: Point| {
        item(
            Polarity::Dark,
            Shape::Stroke {
                from,
                to,
                width: Nm(100_000),
            },
        )
    };
    let split = [
        stroke(pt(0, 0), pt(MM, 0)),
        stroke(pt(MM, 0), pt(3 * MM, 0)),
    ];
    let whole = [stroke(pt(0, 0), pt(3 * MM, 0))];
    let merged = compose_layer(&split, &options(None));
    let single = compose_layer(&whole, &options(None));
    assert_eq!(merged.shapes, single.shapes);
    assert_eq!(
        (merged.sliver_plus, merged.sliver_minus),
        (single.sliver_plus, single.sliver_minus)
    );

    // 拐弯、折返或宽度不同的相邻 stroke 不合并：sliver 是各段之和
    for next in [
        stroke(pt(MM, 0), pt(MM, MM)),
        stroke(pt(MM, 0), pt(0, 0)),
        item(
            Polarity::Dark,
            Shape::Stroke {
                from: pt(MM, 0),
                to: pt(3 * MM, 0),
                width: Nm(200_000),
            },
        ),
    ] {
        let pair = [stroke(pt(0, 0), pt(MM, 0)), next];
        let composed = compose_layer(&pair, &options(None));
        let sum: u128 = pair
            .iter()
            .map(|i| polygonize(i).expect("polygonize").sliver_plus)
            .sum();
        assert_eq!(composed.sliver_plus, sum);
    }
}
