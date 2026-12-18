//! 宏求值成本（SEC2-001、EC-108 修订）：每个不同 GroupKey 的一次宏求值在求值之前按“语句 +
//! 表达式节点 + 放置点”计入展开权重（LR 与原语旋转都是 90° 整数倍时放置点只计 outline 顶点，否则
//! 每点计 MACRO_ROTATED_POINT_WEIGHT），成功与失败都计，缓存命中不重复计；以及 Region / Group
//! 权重的共用函数（MAINT2-010）。

mod common;

use common::{circle, codes, known, macro_ap, pt, Layer, PATH};
use copperlens_geom::expand::{
    contours_weight, expand_layer, expand_layer_metered, parts_weight, shape_weight, ExpandBudget,
    Expanded, Exposure, GroupKey, Shape, WorkMeter, MACRO_ROTATED_POINT_WEIGHT as K,
    PACKAGE_WEIGHT_MAX,
};
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::{
    ApertureTransform, Contour, DCode, Mirror, RegionValidity, Segment, SrcPos,
};

/// 赋值、圆与三角形轮廓。成本 = 3 条语句 + 表达式节点（`1+2x3` 5 个、圆 4 个参数、轮廓 11 个
/// 参数；原语编号不是表达式）+ 轮廓顶点 11 / 2 = 5，共 28。
const SMALL: &str = "$1=1+2x3*1,1,0.1,0,0*4,1,3,0,0,1,0,1,1,0,0,0*";
const SMALL_COST: u64 = 3 + 5 + 4 + 11 + 5;
/// 非 90° 的 LR 下：圆心 1 个点 + 轮廓 11 / 2 = 5 个点，每点计 K。
const SMALL_ROTATED_COST: u64 = 3 + 5 + 4 + 11 + (1 + 5) * K;

/// 用 PACKAGE_WEIGHT_MAX 的包级计数器展开，返回结果与已计费的权重。
fn expand_metered(layer: Layer, budget: &ExpandBudget) -> (Expanded, u64) {
    let stream = layer.build();
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let expanded = expand_layer_metered(PATH, &stream, budget, &mut meter);
    (expanded, meter.used())
}

/// 每个图元的 Group 部件权重（全部相同时返回该值）。
fn group_parts_weight(expanded: &Expanded) -> u64 {
    let weights: Vec<u64> = known(expanded)
        .iter()
        .map(|item| match &item.shape {
            Shape::Group { parts, .. } => parts_weight(parts),
            other => panic!("group expected, got {other:?}"),
        })
        .collect();
    assert!(weights.windows(2).all(|w| w[0] == w[1]), "{weights:?}");
    weights[0]
}

/// n 次 flash D10，第 k 次（k = 1..=n）使用 LR = k / 1000 度：每次都是不同的 GroupKey。
fn flash_distinct_rotations(layer: &mut Layer, n: usize) {
    for k in 1..=n {
        layer.transform(Mirror::None, &format!("0.{k:03}"), "1");
        layer.flash(10, 0, 0);
    }
}

#[test]
fn eval_cost_counts_statements_nodes_and_vertices() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("M", SMALL);
    layer.ad(10, macro_ap("M", &[]));
    layer.flash(10, 0, 0);
    let (expanded, used) = expand_metered(layer, &ExpandBudget::DEFAULT);

    // 部件：圆 1 + 三角形 (1 + 3)，Group 头 1
    let parts = group_parts_weight(&expanded);
    assert_eq!(parts, 6);
    assert_eq!(used, SMALL_COST + parts);
}

#[test]
fn assignment_chain_with_distinct_rotations_is_blocked() {
    // 4000 条赋值语句只有 1 条原语：原语数上限不约束它；非 90° 的 LR 下求值成本 =
    // 2 + 4000 × 6 + 5 + 圆心 K = 24_007 + K
    let mut body = String::from("$1=1*");
    for _ in 0..4000 {
        body.push_str("$2=$1x3/7*");
    }
    body.push_str("1,1,0.1,0,0*");
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("CHAIN", &body);
    layer.ad(10, macro_ap("CHAIN", &[]));
    flash_distinct_rotations(&mut layer, 30);
    let budget = ExpandBudget {
        max_weight: 100_000,
        ..ExpandBudget::DEFAULT
    };
    let (expanded, used) = expand_metered(layer, &budget);

    // 修改前每次 flash 只计部件权重 2，30 次共 60，items 为 Known
    assert!(expanded.items.is_blocked(), "{:#?}", expanded.diagnostics);
    assert_eq!(codes(&expanded), ["geom_expand_budget_exceeded"]);
    // 第 5 次求值之前停止：4 × (求值 24_007 + K + 部件 2)
    assert_eq!(used, 4 * (24_007 + K + 2));
}

#[test]
fn failed_evaluation_is_charged() {
    // 101 个顶点的轮廓（102 个点，末点 = 起点），随后的赋值除零：每次求值都失败
    let mut points: Vec<(i64, i64)> = (0..100).map(|i| (i, 1 + i % 2)).collect();
    points.push((50, 0));
    points.push(points[0]);
    let coords: String = points.iter().map(|(x, y)| format!(",{x},{y}")).collect();
    let body = format!("4,1,101{coords},0*$9=1/0*");
    // 2 条语句 + 轮廓 207 个参数 + 207 / 2 = 103 个点（非 90° 的 LR，每点 K）+ `1/0` 3 个节点
    let cost = 2 + 207 + 103 * K + 3;
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("BAD", &body);
    layer.ad(10, macro_ap("BAD", &[]));
    flash_distinct_rotations(&mut layer, 10);
    let budget = ExpandBudget {
        max_weight: 5 * cost,
        ..ExpandBudget::DEFAULT
    };
    let (expanded, used) = expand_metered(layer, &budget);

    // 修改前失败的求值不计费，只有 geom_macro_div_zero
    let codes = codes(&expanded);
    assert!(codes.contains(&"geom_macro_div_zero"), "{codes:?}");
    assert!(codes.contains(&"geom_expand_budget_exceeded"), "{codes:?}");
    assert!(expanded.items.is_blocked());
    assert_eq!(used, 5 * cost);
}

/// 宏 body 在 LR = rotation 下 flash 一次的求值成本（已计费权重减去部件权重）。
fn single_flash_eval_cost(body: &str, rotation: &str) -> u64 {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("M", body);
    layer.ad(10, macro_ap("M", &["45"]));
    layer.transform(Mirror::None, rotation, "1");
    layer.flash(10, 0, 0);
    let (expanded, used) = expand_metered(layer, &ExpandBudget::DEFAULT);
    used - group_parts_weight(&expanded)
}

#[test]
fn rotated_points_cost_formula() {
    // 90° 整数倍（含无旋转、镜像后的负角）：原计费
    for rotation in ["0", "90", "180", "270", "-90", "450.0"] {
        assert_eq!(
            single_flash_eval_cost(SMALL, rotation),
            SMALL_COST,
            "LR {rotation}"
        );
    }
    // 非 90° 的 LR：每个放置点计 K，与 90° 下的差 = 6 × K − 5（轮廓顶点原本各计 1）
    for rotation in ["45", "0.001", "90.5"] {
        let cost = single_flash_eval_cost(SMALL, rotation);
        assert_eq!(cost, SMALL_ROTATED_COST, "LR {rotation}");
        assert_eq!(cost - SMALL_COST, 6 * K - 5);
    }

    // 原语自身的旋转：字面量 90° 整数倍按原计费，45° 或表达式（$1 = 45）按非 90° 计
    let triangle = |rot: &str| format!("4,1,3,0,0,1,0,1,1,0,0,{rot}*");
    // 1 条语句 + 11 个参数节点（$1 也是 1 个节点）
    assert_eq!(single_flash_eval_cost(&triangle("90"), "0"), 1 + 11 + 5);
    assert_eq!(single_flash_eval_cost(&triangle("45"), "0"), 1 + 11 + 5 * K);
    assert_eq!(single_flash_eval_cost(&triangle("$1"), "0"), 1 + 11 + 5 * K);
    // 矩形 4 个角：90° 下不计点，非 90° 下 4 × K
    assert_eq!(single_flash_eval_cost("21,1,1,1,0,0,0*", "0"), 1 + 6);
    assert_eq!(
        single_flash_eval_cost("21,1,1,1,0,0,0*", "30"),
        1 + 6 + 4 * K
    );
}

#[test]
fn same_key_charges_evaluation_once() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("M", SMALL);
    layer.ad(10, macro_ap("M", &[]));
    for k in 0..1000 {
        layer.flash(10, k * 1_000_000, 0);
    }
    let (expanded, used) = expand_metered(layer, &ExpandBudget::DEFAULT);

    assert_eq!(known(&expanded).len(), 1000);
    assert_eq!(used, SMALL_COST + 1000 * group_parts_weight(&expanded));
}

#[test]
fn shared_weight_helpers_match_shape_weight() {
    let pos = SrcPos {
        byte_start: 0,
        byte_end: 1,
        line: 1,
        col: 1,
    };
    let contour = |segments: i64| Contour {
        start: pt(0, 0),
        segments: (1..=segments)
            .map(|i| Segment::Line { to: pt(i, 0) })
            .collect(),
        pos,
    };
    for contours in [vec![], vec![contour(3)], vec![contour(3), contour(7)]] {
        let w = contours_weight(&contours);
        let region = Shape::Region {
            contours,
            validity: RegionValidity::Valid,
        };
        assert_eq!(w, shape_weight(&region));
    }

    let circle_shape = Shape::Circle {
        center: pt(0, 0),
        diameter: copperlens_model::nm::Nm(10),
    };
    let polygon = Shape::Polygon {
        vertices: vec![pt(0, 0), pt(10, 0), pt(10, 10)],
    };
    let region = Shape::Region {
        contours: vec![contour(4)],
        validity: RegionValidity::Valid,
    };
    let key = GroupKey {
        aperture: DCode(10),
        transform: ApertureTransform::IDENTITY,
    };
    for parts in [
        vec![],
        vec![(Exposure::On, circle_shape.clone())],
        vec![
            (Exposure::On, circle_shape),
            (Exposure::Off, polygon),
            (Exposure::On, region),
        ],
    ] {
        let w = parts_weight(&parts);
        let group = Shape::Group {
            key,
            at: pt(0, 0),
            parts: parts.into(),
        };
        assert_eq!(w, shape_weight(&group));
        // 嵌套一层：Group 部件本身是 Group
        let nested = vec![(Exposure::On, group.clone())];
        assert_eq!(parts_weight(&nested), 1 + shape_weight(&group));
    }

    // 实际展开出的 Group 与 flash 计费一致
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("M", SMALL);
    layer.ad(10, macro_ap("M", &[]));
    layer.ad(11, circle("0.1", None));
    layer.flash(10, 0, 0);
    layer.flash(11, 0, 0);
    let expanded = expand_layer(PATH, &layer.build(), &ExpandBudget::DEFAULT);
    for item in known(&expanded) {
        if let Shape::Group { parts, .. } = &item.shape {
            assert_eq!(parts_weight(parts), shape_weight(&item.shape));
        }
    }
}
