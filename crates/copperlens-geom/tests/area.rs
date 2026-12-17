//! 面积与周长：π r² 落在 [A, A + sliver] 内、clear 的条带计入 sliver_minus、i128 溢出返回 None、
//! 与手算 shoelace 一致。

mod common;

use common::{circle, expand, known, pt, Layer, PATH};
use copperlens_geom::area::{area2_checked, perimeter_ceil};
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
use copperlens_geom::polygon::{ScaledPoint, ScaledShape, SCALE_S};
use copperlens_geom::precheck::PRECHECK_BOUND;
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::Polarity;

fn options() -> ComposeOptions {
    ComposeOptions {
        layer_path: PATH.to_owned(),
        region_fill: None,
    }
}

fn shape(outer: &[(i64, i64)], holes: &[&[(i64, i64)]]) -> ScaledShape {
    let contour = |points: &[(i64, i64)]| {
        points
            .iter()
            .map(|&(x, y)| ScaledPoint { x, y })
            .collect::<Vec<_>>()
    };
    ScaledShape {
        outer: contour(outer),
        holes: holes.iter().map(|h| contour(h)).collect(),
    }
}

#[test]
fn interval_contains_pi_r2_for_circle() {
    // C 1.0 mm flash：π·(500 000 nm)² ∈ (785 398 163 397, 785 398 163 398) nm²
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("1.0", None));
    layer.flash(10, 0, 0);
    let expanded = expand(&layer.build());
    let composed = compose_layer(known(&expanded), &options());
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
    let area2 = area2_checked(composed.shapes.known().expect("known")).expect("area");
    let s2 = i128::from(SCALE_S).pow(2);
    let sliver = i128::try_from(composed.sliver_plus).expect("sliver fits i128");
    // A ≤ π r²
    assert!(area2 <= 2 * 785_398_163_397 * s2, "A = {area2}/2");
    // π r² ≤ A + sliver_plus
    assert!(
        2 * 785_398_163_398 * s2 <= area2 + 2 * sliver,
        "A = {area2}/2, sliver = {sliver}"
    );
    assert_eq!(composed.sliver_minus, 0);
}

#[test]
fn clear_circle_counts_sliver_minus() {
    // 2 × 2 mm 深色方形中清除 C 1.0 mm：A − sliver_minus ≤ 4 mm² − π r² ≤ A
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("1.0", None));
    let h = 1_000_000;
    layer.region(&[pt(-h, -h), pt(h, -h), pt(h, h), pt(-h, h)]);
    layer.lp(Polarity::Clear);
    layer.flash(10, 0, 0);
    let expanded = expand(&layer.build());
    let composed = compose_layer(known(&expanded), &options());
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
    let area2 = area2_checked(composed.shapes.known().expect("known")).expect("area");
    let s2 = i128::from(SCALE_S).pow(2);
    let sliver = i128::try_from(composed.sliver_minus).expect("sliver fits i128");
    let square2 = 2 * 4 * 10i128.pow(12) * s2;
    assert_eq!(composed.sliver_plus, 0);
    // 4 mm² − π r² ≤ A
    assert!(square2 - 2 * 785_398_163_397 * s2 <= area2);
    // A − sliver_minus ≤ 4 mm² − π r²
    assert!(area2 - 2 * sliver <= square2 - 2 * 785_398_163_398 * s2);
}

#[test]
fn area_overflow_is_blocked() {
    // 顶点在 ±PRECHECK_BOUND 上的方形：两倍面积 8B² = 2^127 − 2^66 + 8，恰好放得进 i128
    let b = PRECHECK_BOUND;
    let square = shape(&[(-b, -b), (b, -b), (b, b), (-b, b)], &[]);
    let b2 = i128::from(b) * i128::from(b);
    assert_eq!(area2_checked(std::slice::from_ref(&square)), Some(8 * b2));
    // 再加一个就溢出 i128：返回 None（调用方输出 geom_area_overflow 并阻断面积）
    assert_eq!(area2_checked(&[square.clone(), square.clone()]), None);
    // 周长 8B 远小于 u128 上限
    assert_eq!(
        perimeter_ceil(&[square]),
        Some(8 * u128::try_from(b).unwrap())
    );
}

#[test]
fn shoelace_matches_hand_computation() {
    // L 形：4 × 1 + 1 × 2 = 6
    let l_shape = shape(&[(0, 0), (4, 0), (4, 1), (1, 1), (1, 3), (0, 3)], &[]);
    assert_eq!(area2_checked(std::slice::from_ref(&l_shape)), Some(2 * 6));
    // 4 × 3 矩形挖去顺时针的 1 × 1 孔：12 − 1 = 11；两个形状相加 17
    let framed = shape(
        &[(0, 0), (4, 0), (4, 3), (0, 3)],
        &[&[(1, 1), (1, 2), (2, 2), (2, 1)]],
    );
    assert_eq!(area2_checked(std::slice::from_ref(&framed)), Some(2 * 11));
    assert_eq!(
        area2_checked(&[l_shape.clone(), framed.clone()]),
        Some(2 * 17)
    );
    // 远离原点（相对首顶点计算，不受平移影响）
    let far = 1i64 << 61;
    let moved = shape(
        &[
            (far, far),
            (far + 4, far),
            (far + 4, far + 3),
            (far, far + 3),
        ],
        &[],
    );
    assert_eq!(area2_checked(&[moved]), Some(2 * 12));
    // 周长：L 形 4 + 1 + 3 + 2 + 1 + 3 = 14；矩形 14 加孔 4
    assert_eq!(perimeter_ceil(&[l_shape]), Some(14));
    assert_eq!(perimeter_ceil(&[framed]), Some(18));
    // 3-4-5 三角形精确 12；(1, 1) 的边 ⌈√2⌉ = 2
    let triangle = shape(&[(0, 0), (3, 0), (0, 4)], &[]);
    assert_eq!(perimeter_ceil(&[triangle]), Some(12));
    let diamond = shape(&[(1, 0), (2, 1), (1, 2), (0, 1)], &[]);
    assert_eq!(perimeter_ceil(std::slice::from_ref(&diamond)), Some(8));
    assert_eq!(area2_checked(&[diamond]), Some(4));
    assert_eq!(area2_checked(&[]), Some(0));
}
