//! 图元多边形化：内接 / 外切的 i128 精确校验、面积区间（sliver 上界）、零宽 stroke 与弦高封顶。
//!
//! π 用有理上下界夹逼：103993/33102 < π < 104348/33215。

use copperlens_geom::area::area2_checked;
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, Composed};
use copperlens_geom::expand::{Item, ItemKind, ItemOrigin, Shape};
use copperlens_geom::flatten::{concave_arc_vertices, ArcSpan};
use copperlens_geom::polygon::{polygonize, ScaledPoint, ScaledShape, SCALE_S};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::diag::Severity;
use copperlens_model::graphics::{Arc, ArcDir, Polarity, SrcPos};
use copperlens_model::nm::{Nm, Point};

const MM: i64 = 1_000_000;
const PATH: &str = "test.gbr";

/// π 的有理下界与上界（分子, 分母）。
const PI_LO: (i128, i128) = (103_993, 33_102);
const PI_HI: (i128, i128) = (104_348, 33_215);

fn pt(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

fn item(shape: Shape) -> Item {
    Item {
        polarity: Polarity::Dark,
        origin: ItemOrigin {
            object: 0,
            instance: 0,
            pos: SrcPos {
                byte_start: 10,
                byte_end: 15,
                line: 1,
                col: 1,
            },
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

fn compose(items: &[Item]) -> Composed {
    let opts = ComposeOptions {
        layer_path: PATH.to_owned(),
        region_fill: None,
    };
    compose_layer(items, &opts)
}

fn scaled(p: Point) -> ScaledPoint {
    ScaledPoint {
        x: p.x.0 * SCALE_S,
        y: p.y.0 * SCALE_S,
    }
}

/// 一条轮廓的两倍有向面积。
fn contour_area2(contour: &[ScaledPoint]) -> i128 {
    let shape = ScaledShape {
        outer: contour.to_vec(),
        holes: Vec::new(),
    };
    area2_checked(&[shape]).expect("area fits i128")
}

/// 断言 A ≤ 真实面积 ≤ A + sliver，真实面积 = base + π·pi_coef（nm² × S² 单位，A = area2 / 2）。
fn assert_interval(area2: i128, sliver: u128, base: i128, pi_coef: i128, what: &str) {
    let sliver = i128::try_from(sliver).expect("sliver fits i128");
    // 2A ≤ 2·(base + π_lo·pi_coef)
    assert!(
        area2 * PI_LO.1 <= 2 * (base * PI_LO.1 + PI_LO.0 * pi_coef),
        "{what}: polygon area exceeds the true area"
    );
    // 2·(base + π_hi·pi_coef) ≤ 2A + 2·sliver
    assert!(
        2 * (base * PI_HI.1 + PI_HI.0 * pi_coef) <= (area2 + 2 * sliver) * PI_HI.1,
        "{what}: sliver {sliver} does not cover the true area"
    );
}

/// 线段 pq 到 c 的距离的平方 ≥ r²（i128 精确）。
fn segment_outside(c: ScaledPoint, p: ScaledPoint, q: ScaledPoint, r: i128) -> bool {
    let (px, py) = (i128::from(p.x - c.x), i128::from(p.y - c.y));
    let (qx, qy) = (i128::from(q.x - c.x), i128::from(q.y - c.y));
    let (dx, dy) = (qx - px, qy - py);
    let len2 = dx * dx + dy * dy;
    let t = -(px * dx + py * dy);
    if len2 == 0 || t <= 0 {
        px * px + py * py >= r * r
    } else if t >= len2 {
        qx * qx + qy * qy >= r * r
    } else {
        let cross = px * dy - py * dx;
        cross * cross >= r * r * len2
    }
}

fn assert_chain_outside(c: ScaledPoint, r: i128, chain: &[ScaledPoint], closed: bool, what: &str) {
    let n = chain.len();
    let edges = if closed { n } else { n - 1 };
    for i in 0..edges {
        let (p, q) = (chain[i], chain[(i + 1) % n]);
        assert!(
            segment_outside(c, p, q, r),
            "{what}: edge {p:?} → {q:?} enters the circle of radius {r}"
        );
    }
}

#[test]
fn circle_polygon_inscribed_exact_check() {
    let center = pt(123_457, -98_765);
    let c = scaled(center);
    for r in [1, 999, 50_000, 500_000, 21_000_000] {
        let poly = polygonize(&item(Shape::Circle {
            center,
            diameter: Nm(2 * r),
        }))
        .expect("polygonize");
        assert!(r < 999 || poly.contours.len() == 1, "r = {r}");
        let rs = i128::from(r * SCALE_S);
        for v in poly.contours.iter().flatten() {
            let (dx, dy) = (i128::from(v.x - c.x), i128::from(v.y - c.y));
            assert!(
                dx * dx + dy * dy <= rs * rs,
                "r = {r}: vertex {v:?} outside"
            );
        }
        let area2: i128 = poly.contours.iter().map(|c| contour_area2(c)).sum();
        assert_eq!(poly.sliver_minus, 0);
        assert_interval(
            area2,
            poly.sliver_plus,
            0,
            rs * rs,
            &format!("circle r = {r}"),
        );
    }
}

#[test]
fn concave_chords_outside_inner_circle_exact() {
    // 外切顶点链本身：整圆，以及端点在圆上或圆外的圆弧
    let c = ScaledPoint { x: 7, y: -3 };
    for r in [1i64, 17, 999, 50_000, 1 << 18] {
        let ring = concave_arc_vertices(c, r, ArcSpan::FullCircle).expect("ring");
        assert_chain_outside(c, r.into(), &ring.vertices, true, &format!("ring r = {r}"));
    }
    let center = pt(1_000, -2_000);
    let rel = |x: i64, y: i64| pt(1_000 + x, -2_000 + y);
    // ρ² = 200001² + 100003²，ρ ≈ 223609.9；外切半径取 ⌊ρ⌋，端点都在圆外（调用方的前提）。
    // 最后一段从 a 逆时针转到 a 稍偏顺时针的一点（|·| ≈ 223609.9），扫角接近一整圈
    let (a, b) = (rel(200_001, 100_003), rel(-100_003, 200_001));
    for (start, end, dir) in [
        (a, b, ArcDir::Ccw),
        (a, b, ArcDir::Cw),
        (b, a, ArcDir::Ccw),
        (a, rel(200_002, 100_001), ArcDir::Ccw),
    ] {
        let arc = Arc {
            start,
            end,
            center,
            dir,
            full_circle: false,
        };
        let span = ArcSpan::Arc {
            arc: &arc,
            from: scaled(start),
            to: scaled(end),
        };
        let r = 223_609 * SCALE_S;
        let chain = concave_arc_vertices(scaled(center), r, span).expect("chain");
        assert_chain_outside(
            scaled(center),
            r.into(),
            &chain.vertices,
            false,
            "arc chain",
        );
    }

    // 圆弧 stroke（ρ = 300 µm，宽 100 µm，内半径 250 µm ≤ 2^18 nm）的全部多边形边都不进入内圆：
    // 内弧外切、外弧与端帽内接都 ⊆ 真实形状，而真实形状在内圆之外
    let origin = pt(0, 0);
    let (s, e) = (pt(300_000, 0), pt(0, 300_000));
    for (start, end, dir) in [(s, e, ArcDir::Ccw), (s, e, ArcDir::Cw), (s, s, ArcDir::Ccw)] {
        let arc = Arc {
            start,
            end,
            center: origin,
            dir,
            full_circle: start == end,
        };
        let poly = polygonize(&item(Shape::ArcStroke {
            arc,
            width: Nm(100_000),
        }))
        .expect("polygonize");
        assert!(!poly.contours.is_empty());
        let r_in = i128::from(250_000 * SCALE_S);
        for contour in &poly.contours {
            assert_chain_outside(scaled(origin), r_in, contour, true, &format!("{arc:?}"));
        }
    }
}

#[test]
fn stroke_and_arc_stroke_intervals_contain_true_area() {
    let s2 = i128::from(SCALE_S).pow(2);
    // 胶囊：长 5 mm（3-4-5），宽 0.3 mm：面积 = w·L + π(w/2)²
    let capsule = [item(Shape::Stroke {
        from: pt(0, 0),
        to: pt(3 * MM, 4 * MM),
        width: Nm(300_000),
    })];
    let composed = compose(&capsule);
    let area2 = area2_checked(composed.shapes.known().expect("known")).expect("area");
    let (w, l) = (300_000i128, 5_000_000i128);
    assert_interval(
        area2,
        composed.sliver_plus,
        w * l * s2,
        w * w / 4 * s2,
        "capsule",
    );
    assert!(200 * composed.sliver_plus < area2.unsigned_abs(), "capsule");

    // 圆弧 stroke：ρ = 300 µm、宽 100 µm
    let origin = pt(0, 0);
    let (rho, w) = (300_000i128, 100_000i128);
    let quarter = Arc {
        start: pt(300_000, 0),
        end: pt(0, 300_000),
        center: origin,
        dir: ArcDir::Ccw,
        full_circle: false,
    };
    let full = Arc {
        end: pt(300_000, 0),
        full_circle: true,
        ..quarter
    };
    let three_quarters = Arc {
        dir: ArcDir::Cw,
        ..quarter
    };
    // 扫角 θ = k·π/2：面积 = θ·ρ·w + π(w/2)²（两端半圆互不重叠）；整圆为 2πρw
    for (arc, pi_coef) in [
        (quarter, rho * w / 2 + w * w / 4),
        (three_quarters, 3 * rho * w / 2 + w * w / 4),
        (full, 2 * rho * w),
    ] {
        let composed = compose(&[item(Shape::ArcStroke {
            arc,
            width: Nm(100_000),
        })]);
        assert!(
            composed.diagnostics.is_empty(),
            "{:#?}",
            composed.diagnostics
        );
        let area2 = area2_checked(composed.shapes.known().expect("known")).expect("area");
        assert_eq!(composed.sliver_minus, 0);
        assert_interval(
            area2,
            composed.sliver_plus,
            0,
            pi_coef * s2,
            &format!("{arc:?}"),
        );
        // 区间不是空话：sliver < A / 100（环形条带没有被整块丢弃）
        assert!(200 * composed.sliver_plus < area2.unsigned_abs(), "{arc:?}");
    }
}

#[test]
fn zero_width_stroke_excluded_info() {
    let zero = item(Shape::Stroke {
        from: pt(0, 0),
        to: pt(MM, 0),
        width: Nm(0),
    });
    let poly = polygonize(&zero).expect("polygonize");
    assert!(poly.contours.is_empty());
    assert_eq!((poly.sliver_plus, poly.sliver_minus), (0, 0));

    let disc = item(Shape::Circle {
        center: pt(0, 0),
        diameter: Nm(MM),
    });
    let composed = compose(&[zero, disc.clone()]);
    assert_eq!(composed.stats.zero_width_strokes, 1);
    let [d] = composed.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {:#?}", composed.diagnostics);
    };
    assert_eq!(d.code.as_str(), "geom_zero_width_stroke");
    assert_eq!(d.severity, Severity::Info);
    assert!(d.affected_outputs.is_empty());
    assert!(
        d.message.starts_with("1 zero-width stroke"),
        "{}",
        d.message
    );
    // 不参与布尔：结果与只有圆时相同
    let alone = compose(&[disc]);
    assert_eq!(composed.shapes, alone.shapes);
    assert_eq!(composed.stats.overlay_calls, alone.stats.overlay_calls);
}

#[test]
fn flatten_capped_reports_actual_sagitta() {
    // r = 22 mm：N = 1024 时弦高 ⌈22e6·(1 − cos(π/1024))⌉ = 104 nm > ε = 100 nm
    let r = 22 * MM;
    let disc = item(Shape::Circle {
        center: pt(0, 0),
        diameter: Nm(2 * r),
    });
    let poly = polygonize(&disc).expect("polygonize");
    assert_eq!(poly.contours[0].len(), 1024);
    let composed = compose(&[disc]);
    assert_eq!(composed.stats.flatten_capped, 1);
    let [d] = composed.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {:#?}", composed.diagnostics);
    };
    assert_eq!(d.code.as_str(), "geom_flatten_capped");
    assert_eq!(d.severity, Severity::Info);
    assert!(d.affected_outputs.is_empty());
    assert!(d.message.contains("104 nm"), "{}", d.message);
    // 封顶后区间依然成立
    let area2 = area2_checked(composed.shapes.known().expect("known")).expect("area");
    let rs = i128::from(r * SCALE_S);
    assert_interval(area2, composed.sliver_plus, 0, rs * rs, "capped circle");
}
