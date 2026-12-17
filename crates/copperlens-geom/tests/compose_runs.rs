//! 推迟布尔阶段（PERF-003）：final = ∪ₖ (Dₖ ∖ 其后包围盒相交的 Clear)。交替 run 与分组 run 的
//! 同一几何结果相同、送入布尔引擎的顶点数与 run 数无关（O(N)）、Clear 只挖去之前的 Dark、单个
//! Dark run 只调用一次布尔引擎、嵌套的 Dark / Clear 按顺序语义合成。

mod common;

use common::{circle, expand, known, pt, Layer, PATH};
use copperlens_geom::area::area2_checked;
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, Composed};
use copperlens_geom::expand::Item;
use copperlens_geom::polygon::{polygonize, SCALE_S};
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::Polarity;
use copperlens_model::nm::Point;

const MM: i64 = 1_000_000;

fn options() -> ComposeOptions {
    ComposeOptions {
        layer_path: PATH.to_owned(),
        region_fill: None,
    }
}

/// 中心 (cx, cy)、边长 side 的逆时针方形。
fn square_at(cx: i64, cy: i64, side: i64) -> Vec<Point> {
    let h = side / 2;
    vec![
        pt(cx - h, cy - h),
        pt(cx + h, cy - h),
        pt(cx + h, cy + h),
        pt(cx - h, cy + h),
    ]
}

/// 未被阻断的 shapes 的两倍面积。
fn area2(composed: &Composed) -> i128 {
    let shapes = composed
        .shapes
        .known()
        .unwrap_or_else(|| panic!("shapes blocked: {:#?}", composed.diagnostics));
    area2_checked(shapes).expect("area fits i128")
}

/// a mm² 的两倍面积（缩放单位）。
fn mm2x2(a: i128) -> i128 {
    2 * a * 10i128.pow(12) * i128::from(SCALE_S).pow(2)
}

fn assert_clean(composed: &Composed) {
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
}

/// 与 scripts/perf/gen-compose-runs.sh 相同的格子语料：n×n 格、间距 5 mm，每格一个 4.5 mm 见方的
/// Dark region、4 个 C0.8 Clear flash 与 4 个 C0.4 Dark flash（格子原点 + 1.125 | 3.375 mm）。
/// alternating：逐格 LPD region → LPC → LPD flash（相邻格子的 Dark flash 与下一格 region 同极性，
/// 合并后 2n² + 1 个 run）；否则全部 region → 全部 Clear → 全部 Dark flash（3 个 run）。
fn grid(n: i64, alternating: bool) -> Vec<Item> {
    const PITCH: i64 = 5 * MM;
    const SIDE: i64 = 4_500_000;
    const OFFSETS: [(i64, i64); 4] = [
        (1_125_000, 1_125_000),
        (3_375_000, 1_125_000),
        (1_125_000, 3_375_000),
        (3_375_000, 3_375_000),
    ];
    let cells: Vec<(i64, i64)> = (0..n)
        .flat_map(|j| (0..n).map(move |i| (i * PITCH, j * PITCH)))
        .collect();
    let region = |layer: &mut Layer, (x, y): (i64, i64)| {
        layer.lp(Polarity::Dark);
        layer.region(&[
            pt(x, y),
            pt(x + SIDE, y),
            pt(x + SIDE, y + SIDE),
            pt(x, y + SIDE),
        ]);
    };
    let flashes = |layer: &mut Layer, (x, y): (i64, i64), d: u32, polarity: Polarity| {
        layer.lp(polarity);
        for (dx, dy) in OFFSETS {
            layer.flash(d, x + dx, y + dy);
        }
    };
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.8", None));
    layer.ad(11, circle("0.4", None));
    if alternating {
        for &cell in &cells {
            region(&mut layer, cell);
            flashes(&mut layer, cell, 10, Polarity::Clear);
            flashes(&mut layer, cell, 11, Polarity::Dark);
        }
    } else {
        for &cell in &cells {
            region(&mut layer, cell);
        }
        for &cell in &cells {
            flashes(&mut layer, cell, 10, Polarity::Clear);
        }
        for &cell in &cells {
            flashes(&mut layer, cell, 11, Polarity::Dark);
        }
    }
    known(&expand(&layer.build())).to_vec()
}

/// 极性 run 数。
fn run_count(items: &[Item]) -> usize {
    items.chunk_by(|a, b| a.polarity == b.polarity).count()
}

/// N：全部图元多边形化后的轮廓顶点总数。
fn vertex_count(items: &[Item]) -> u64 {
    items
        .iter()
        .flat_map(|item| polygonize(item).expect("polygonize").contours)
        .map(|c| u64::try_from(c.len()).unwrap())
        .sum()
}

#[test]
fn alternating_runs_same_area_as_grouped_runs() {
    let alternating = grid(4, true);
    let grouped = grid(4, false);
    assert_eq!(run_count(&alternating), 2 * 16 + 1);
    assert_eq!(run_count(&grouped), 3);
    let a = compose_layer(&alternating, &options());
    let g = compose_layer(&grouped, &options());
    assert_clean(&a);
    assert_clean(&g);
    assert_eq!(area2(&a), area2(&g));
    assert_eq!(
        (a.sliver_plus, a.sliver_minus),
        (g.sliver_plus, g.sliver_minus)
    );
}

#[test]
fn alternating_runs_overlay_input_edges_linear() {
    let items = grid(6, true);
    assert_eq!(run_count(&items), 2 * 36 + 1);
    let n = vertex_count(&items);
    let composed = compose_layer(&items, &options());
    assert_clean(&composed);
    let edges = composed.stats.overlay_input_edges;
    assert!(edges <= 4 * n, "overlay_input_edges = {edges}, N = {n}");
}

#[test]
fn clear_run_only_removes_earlier_dark_runs() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.region(&square_at(0, 0, 10 * MM));
    layer.lp(Polarity::Clear);
    layer.region(&square_at(0, 0, 4 * MM));
    layer.lp(Polarity::Dark);
    layer.region(&square_at(0, 0, 2 * MM));
    layer.region(&square_at(50 * MM, 50 * MM, MM));
    let composed = compose_layer(known(&expand(&layer.build())), &options());
    assert_clean(&composed);
    // 100 − 16 + 4 + 1 = 89 mm²
    assert_eq!(area2(&composed), mm2x2(89));
    assert_eq!(composed.shapes.known().expect("known").len(), 3);
    assert_eq!((composed.sliver_plus, composed.sliver_minus), (0, 0));
}

#[test]
fn single_dark_run_uses_one_overlay() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("1.0", None));
    for x in [0, 3 * MM, 6 * MM] {
        layer.flash(10, x, 0);
    }
    let items = known(&expand(&layer.build())).to_vec();
    let composed = compose_layer(&items, &options());
    assert_clean(&composed);
    assert_eq!(composed.stats.overlay_calls, 1);
    assert_eq!(composed.stats.overlay_input_edges, vertex_count(&items));
    assert_eq!(composed.shapes.known().expect("known").len(), 3);
}

#[test]
fn nested_dark_clear_runs_match_sequential_semantics() {
    let mut layer = Layer::new(LengthUnit::Mm);
    for (side, polarity) in [
        (10, Polarity::Dark),
        (6, Polarity::Clear),
        (4, Polarity::Dark),
        (2, Polarity::Clear),
    ] {
        layer.lp(polarity);
        layer.region(&square_at(0, 0, side * MM));
    }
    let composed = compose_layer(known(&expand(&layer.build())), &options());
    assert_clean(&composed);
    // 100 − 36 + 16 − 4 = 76 mm²
    assert_eq!(area2(&composed), mm2x2(76));
    let shapes = composed.shapes.known().expect("known");
    assert_eq!(shapes.len(), 2);
    assert!(shapes.iter().all(|s| s.holes.len() == 1), "{shapes:#?}");
}
