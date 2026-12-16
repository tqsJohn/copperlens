//! Local criterion benchmarks at 1e4 / 1e5 (reference only, never used by the
//! Decision). Summarize p50 / p95 with
//! `spike-harness sa-decide --results <dir> --measurements --criterion spikes/target/criterion`.

#[path = "../src/e6.rs"]
mod e6;
#[path = "../src/engine.rs"]
mod engine;
#[path = "../src/trig.rs"]
mod trig;

use criterion::{criterion_group, criterion_main, Criterion};
use e6::{ChordReport, Discretizer};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::Precision;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::IntContour;
use i_overlay::mesh::int::arc::ArcOptions;
use i_overlay::mesh::int::stroke::offset::IntStrokeOffset;
use i_overlay::mesh::int::style::{IntLineCap, IntLineJoin, IntStrokeStyle};
use spike_corpus::sa::{
    generate, painted_pour_strokes, track_polylines, Family, LayerCorpus, Primitive, Resolution,
    ORIGIN_OFFSET_NM, STROKES_SEED,
};
use std::time::Duration;
use trig::Trig;

const EPS: i64 = 100;
const TRIG: Trig = Trig::Q62Table;

fn corpus(f: Family, scale: usize) -> LayerCorpus {
    generate(
        f,
        scale,
        ORIGIN_OFFSET_NM,
        Resolution::Nm1,
        f.seed(),
        &Discretizer::new(EPS, TRIG),
    )
}

/// E6 polygonization with a fresh cache, plus the largest chord report.
fn polygonize(prims: &[Primitive]) -> (Vec<IntContour<i64>>, ChordReport) {
    let d = Discretizer::new(EPS, TRIG);
    let mut out = Vec::with_capacity(prims.len());
    let mut worst = ChordReport::EXACT;
    for p in prims {
        d.contours(p, &mut out);
        worst = worst.max(d.report(p));
    }
    (out, worst)
}

fn bench_scale(c: &mut Criterion, scale: usize) {
    let solver = engine::solver_single(Precision::HIGH);
    let mut g = c.benchmark_group(format!("sa-{scale}"));
    if scale >= 100_000 {
        g.sample_size(10).measurement_time(Duration::from_secs(30));
    }

    let pads = polygonize(&corpus(Family::PadFlashUnion, scale).positive).0;
    g.bench_function("union/PadFlashUnion", |b| {
        b.iter(|| engine::boolean(&pads, &[], OverlayRule::Union, solver))
    });

    let pour = corpus(Family::PourMinusClearance, scale);
    let (subj, clip) = (polygonize(&pour.positive).0, polygonize(&pour.clear).0);
    g.bench_function("difference/PourMinusClearance", |b| {
        b.iter(|| engine::boolean(&subj, &clip, OverlayRule::Difference, solver))
    });

    let grid = corpus(Family::CapsuleGridT, scale);
    g.bench_function("e6/CapsuleGridT", |b| b.iter(|| polygonize(&grid.positive)));

    let runs = track_polylines(&painted_pour_strokes(scale, STROKES_SEED));
    let paths: Vec<IntContour<i64>> = runs.iter().map(|(p, _)| p.clone()).collect();
    let arc = ArcOptions {
        max_step: ArcOptions::MIN_STEP,
        ..ArcOptions::default()
    };
    let style = IntStrokeStyle::new(2 * runs[0].1)
        .start_cap(IntLineCap::Round(arc))
        .end_cap(IntLineCap::Round(arc))
        .line_join(IntLineJoin::Round(arc));
    g.bench_function("stroke/PaintedPourStrokes", |b| {
        b.iter(|| paths.stroke(&style, false))
    });
    g.finish();
}

/// Per-primitive cost without the cache, and the trig candidates.
fn bench_primitives(c: &mut Criterion) {
    let mut g = c.benchmark_group("e6-primitive");
    let o = IntPoint::new(0, 0);
    g.bench_function("circle_flash/r100um", |b| {
        b.iter(|| e6::circle_flash(o, 100_000, EPS, TRIG))
    });
    g.bench_function("capsule/r100um", |b| {
        b.iter(|| e6::capsule(o, IntPoint::new(250_000, 0), 100_000, EPS, TRIG))
    });
    g.bench_function("annulus/300-150um", |b| {
        b.iter(|| e6::annulus(o, 300_000, 150_000, EPS, TRIG))
    });
    for t in Trig::ALL {
        g.bench_function(format!("unit_error/{}", t.name()), |b| {
            b.iter(|| trig::unit_error(t))
        });
    }
    g.bench_function("q62_series_table", |b| b.iter(trig::q62_series_table));
    g.finish();
}

fn benches(c: &mut Criterion) {
    bench_primitives(c);
    for scale in [10_000, 100_000] {
        bench_scale(c, scale);
    }
}

criterion_group!(sa, benches);
criterion_main!(sa);
