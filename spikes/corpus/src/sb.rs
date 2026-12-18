//! S-B corpora (TASK-003): single layers whose Union / Difference must reach
//! the parallel code paths of i_overlay `allow_multithreading` in release
//! builds, a layer built around equal-key ties, and a small control layer.
//!
//! Thresholds in i_overlay 9.3.0 / i_key_sort 0.12.0 (release builds):
//! - the split step uses the fragment solver, whose per-column work runs in
//!   `par_iter_mut`, when there are more than `MIN_FRAGMENT_COUNT` = 32,000
//!   segments or the strategy is `Strategy::Frag` (core/solver.rs:146);
//! - the key sorts run in parallel when the slice has at least
//!   2 * 2^15 = 65,536 items and rayon has more than one thread
//!   (sort/parallel/cpu_count.rs:11). The graph builder sorts one `End` per
//!   boundary link of the result by (x, y) only, so equal points (nodes of
//!   degree >= 3) are ties (build/graph.rs:96-107).
//!
//! The harness checks both thresholds on the E6 polygons (input edges and
//! result vertices; every result vertex ends at least one link).
//!
//! Coordinates are board-local nanometres shifted by the S-A origin offset
//! (x + 0.3 m, y - 0.3 m). Directions come from integer walks around a square
//! (no floating point), so every platform generates the same layer.

use crate::prng::SplitMix64;
use crate::sa::{LayerCorpus, Primitive, Pt, MM, ORIGIN_OFFSET_NM, UM};
use i_overlay::i_float::int::point::IntPoint;

/// Seeds used by the harness (`0x5B00_0000 + i`).
pub const SEED_PARALLEL: u64 = 0x5B00_0000;
pub const SEED_TIE: u64 = 0x5B00_0001;
pub const SEED_CONTROL: u64 = 0x5B00_0002;

/// Resolution of [`square_dir`]: a direction is a point on the boundary of
/// the square [-DIR, DIR]^2.
pub const DIR: i64 = 1_000;

/// Grid of the parallel-path layer (cells per side).
pub const PARALLEL_GRID: i64 = 26;
/// Checkerboard of the tie layer (cells per side).
pub const CHECKER_CELLS: i64 = 96;

struct Layer {
    corpus: LayerCorpus,
}

impl Layer {
    fn new() -> Self {
        Self {
            corpus: LayerCorpus::default(),
        }
    }

    fn pos(&mut self, p: Primitive) {
        self.corpus.positive.push(shift(p));
    }

    fn clear(&mut self, p: Primitive) {
        self.corpus.clear.push(shift(p));
    }
}

fn pt(x: i64, y: i64) -> Pt {
    IntPoint::new(x, y)
}

fn moved(p: Pt) -> Pt {
    pt(p.x + ORIGIN_OFFSET_NM, p.y - ORIGIN_OFFSET_NM)
}

fn shift(p: Primitive) -> Primitive {
    match p {
        Primitive::Track { a, b, r } => Primitive::Track {
            a: moved(a),
            b: moved(b),
            r,
        },
        Primitive::Circle { c, r } => Primitive::Circle { c: moved(c), r },
        Primitive::Annulus { c, r_out, r_in } => Primitive::Annulus {
            c: moved(c),
            r_out,
            r_in,
        },
        Primitive::Region { pts } => Primitive::Region {
            pts: pts.into_iter().map(moved).collect(),
        },
    }
}

fn track(a: Pt, b: Pt, r: i64) -> Primitive {
    Primitive::Track { a, b, r }
}

fn circle(c: Pt, r: i64) -> Primitive {
    Primitive::Circle { c, r }
}

fn region(pts: &[(i64, i64)]) -> Primitive {
    Primitive::Region {
        pts: pts.iter().map(|&(x, y)| pt(x, y)).collect(),
    }
}

/// Counter-clockwise rectangle.
fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Primitive {
    region(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// Point on the boundary of [-DIR, DIR]^2 at perimeter parameter `s`
/// (0 = (DIR, 0), increasing counter-clockwise, period 8 * DIR).
pub fn square_dir(s: i64) -> (i64, i64) {
    let r = DIR;
    let s = s.rem_euclid(8 * r);
    match s {
        _ if s < r => (r, s),
        _ if s < 3 * r => (2 * r - s, r),
        _ if s < 5 * r => (-r, 4 * r - s),
        _ if s < 7 * r => (s - 6 * r, -r),
        _ => (r, s - 8 * r),
    }
}

/// `c + dir * len / DIR` (integer division, toward zero).
fn along(c: Pt, d: (i64, i64), len: i64) -> Pt {
    pt(c.x + d.0 * len / DIR, c.y + d.1 * len / DIR)
}

// ------------------------------------------------------------ components

/// Pad / track cell of the parallel-path layer: a pad flash, tracks to the
/// right and upper neighbours, and sometimes a 45-degree jog to a via with a
/// drilled clearance.
fn pad_track_cell(l: &mut Layer, rng: &mut SplitMix64, c: Pt) {
    const P: i64 = MM;
    let r_pad = if rng.chance(50) { 150 * UM } else { 200 * UM };
    l.pos(circle(c, r_pad));
    if rng.chance(55) {
        l.pos(track(c, pt(c.x + P, c.y), 50 * UM));
    }
    if rng.chance(45) {
        l.pos(track(c, pt(c.x, c.y + P), 50 * UM));
    }
    if rng.chance(20) {
        let v = pt(c.x + P / 2, c.y + P / 2);
        l.pos(track(c, v, 50 * UM));
        l.pos(Primitive::Annulus {
            c: v,
            r_out: 125 * UM,
            r_in: 60 * UM,
        });
    }
    if rng.chance(10) {
        l.clear(circle(c, 60 * UM));
    }
}

/// Squares of side `s` on the even cells of an `n` x `n` board at `o`: filled
/// squares touch only at corners (nodes of degree 4).
fn checkerboard(l: &mut Layer, o: Pt, n: i64, s: i64) {
    for j in 0..n {
        for i in 0..n {
            if (i + j) % 2 == 0 {
                let (x, y) = (o.x + i * s, o.y + j * s);
                l.pos(rect(x, y, x + s, y + s));
            }
        }
    }
}

/// `k` triangular wedges sharing the apex `c` and nothing else (one node of
/// degree 2k), radius about `r`.
fn wedge_fan(l: &mut Layer, c: Pt, k: i64, r: i64) {
    let step = 8 * DIR / k;
    let w = step * 2 / 3;
    for j in 0..k {
        let s = j * step;
        let p1 = along(c, square_dir(s), r);
        let p2 = along(c, square_dir(s + w), r);
        l.pos(region(&[(c.x, c.y), (p1.x, p1.y), (p2.x, p2.y)]));
    }
}

/// `k` tracks starting at the centre of a pad (they overlap near the pad).
fn track_star(l: &mut Layer, c: Pt, k: i64, len: i64, r: i64) {
    l.pos(circle(c, 150 * UM));
    let step = 8 * DIR / k;
    for j in 0..k {
        l.pos(track(c, along(c, square_dir(j * step), len), r));
    }
}

/// Thermal relief: pad, ring and four spokes.
fn thermal(l: &mut Layer, c: Pt) {
    l.pos(circle(c, 250 * UM));
    l.pos(Primitive::Annulus {
        c,
        r_out: 600 * UM,
        r_in: 450 * UM,
    });
    let (a, b, h) = (200 * UM, 500 * UM, 75 * UM);
    l.pos(rect(c.x + a, c.y - h, c.x + b, c.y + h));
    l.pos(rect(c.x - b, c.y - h, c.x - a, c.y + h));
    l.pos(rect(c.x - h, c.y + a, c.x + h, c.y + b));
    l.pos(rect(c.x - h, c.y - b, c.x + h, c.y - a));
}

/// Square region with a square hole joined by a zero-width cut-in: the cut
/// is traversed down and back up (coincident opposite edges).
fn keyhole(l: &mut Layer, o: Pt, w: i64) {
    let (x, y) = (o.x, o.y);
    l.pos(region(&[
        (x, y),
        (x + 4 * w, y),
        (x + 4 * w, y + 4 * w),
        (x + 2 * w, y + 4 * w),
        (x + 2 * w, y + 3 * w),
        (x + 3 * w, y + 3 * w),
        (x + 3 * w, y + w),
        (x + w, y + w),
        (x + w, y + 3 * w),
        (x + 2 * w, y + 3 * w),
        (x + 2 * w, y + 4 * w),
        (x, y + 4 * w),
    ]));
}

/// Panel block: a frame of four bars along the block edges plus a small
/// checkerboard; copies placed side by side share frame edges and corners.
fn panel_block(l: &mut Layer, o: Pt, w: i64) {
    let t = w / 12;
    l.pos(rect(o.x, o.y, o.x + w, o.y + t));
    l.pos(rect(o.x, o.y + w - t, o.x + w, o.y + w));
    l.pos(rect(o.x, o.y, o.x + t, o.y + w));
    l.pos(rect(o.x + w - t, o.y, o.x + w, o.y + w));
    checkerboard(l, pt(o.x + 2 * t, o.y + 2 * t), 4, 2 * t);
}

/// Two partly overlapping collinear tracks (same aperture) along `d`.
fn collinear_pair(l: &mut Layer, o: Pt, d: (i64, i64)) {
    let r = 50 * UM;
    l.pos(track(o, along(o, d, 300 * UM), r));
    l.pos(track(along(o, d, 200 * UM), along(o, d, 500 * UM), r));
}

/// Repeats every `every`-th positive primitive (duplicate segments).
fn duplicate_some(l: &mut Layer, every: usize) {
    let dups: Vec<Primitive> = l.corpus.positive.iter().step_by(every).cloned().collect();
    l.corpus.positive.extend(dups);
}

// --------------------------------------------------------------- layers

/// Pad / track grid sized for the parallel paths: more than 32,000 E6 input
/// segments and more than 65,536 result vertices (checked by the harness).
pub fn parallel_path_corpus(seed: u64) -> LayerCorpus {
    let mut l = Layer::new();
    let mut rng = SplitMix64::new(seed);
    for j in 0..PARALLEL_GRID {
        for i in 0..PARALLEL_GRID {
            pad_track_cell(&mut l, &mut rng, pt(i * MM, j * MM));
        }
    }
    l.corpus
}

/// Layer built around nodes of degree >= 3 (End sort ties): a checkerboard
/// (corner-touching squares), wedge fans with 8-64 wedges on one apex, 8-64
/// tracks meeting at pad centres, thermal spokes, abutting panel copies,
/// coincident cut-ins, collinear overlaps and duplicated primitives; also
/// large enough for the parallel paths.
pub fn tie_corpus(seed: u64) -> LayerCorpus {
    let mut l = Layer::new();
    let mut rng = SplitMix64::new(seed);
    // Band 0: checkerboard, 200 um cells, with clearances on some corners.
    let s = 200 * UM;
    checkerboard(&mut l, pt(0, 0), CHECKER_CELLS, s);
    for _ in 0..64 {
        let (i, j) = (
            rng.range_i64(1, CHECKER_CELLS - 1),
            rng.range_i64(1, CHECKER_CELLS - 1),
        );
        l.clear(circle(pt(i * s, j * s), 30 * UM));
    }
    let band = CHECKER_CELLS * s + 2 * MM;
    // Band 1: wedge fans, 8-64 wedges each.
    for j in 0..20 {
        for i in 0..20 {
            let k = rng.range_i64(8, 64);
            wedge_fan(&mut l, pt(i * 2 * MM, band + j * 2 * MM), k, 800 * UM);
        }
    }
    let band = band + 42 * MM;
    // Band 2: 8-64 tracks meeting at pad centres.
    for j in 0..4 {
        for i in 0..5 {
            let k = rng.range_i64(8, 64);
            track_star(
                &mut l,
                pt(i * 4 * MM, band + j * 4 * MM),
                k,
                1_200 * UM,
                30 * UM,
            );
        }
    }
    let band = band + 18 * MM;
    // Band 3: thermal reliefs.
    for j in 0..6 {
        for i in 0..8 {
            thermal(&mut l, pt(i * 2 * MM, band + j * 2 * MM));
        }
    }
    let band = band + 14 * MM;
    // Band 4: 4 x 4 abutting panel blocks.
    let w = 1_200 * UM;
    for j in 0..4 {
        for i in 0..4 {
            panel_block(&mut l, pt(i * w, band + j * w), w);
        }
    }
    let band = band + 6 * MM;
    // Band 5: coincident cut-ins and collinear overlaps (axis and 45 degrees).
    for i in 0..60 {
        keyhole(&mut l, pt(i * 600 * UM, band), 100 * UM);
    }
    for i in 0..60 {
        let d = [(DIR, 0), (0, DIR), (DIR, DIR)][i % 3];
        collinear_pair(&mut l, pt(i as i64 * 800 * UM, band + 2 * MM), d);
    }
    duplicate_some(&mut l, 20);
    l.corpus
}

/// Small control layer (fewer than 2,000 E6 input segments, list solver).
pub fn control_corpus(seed: u64) -> LayerCorpus {
    let mut l = Layer::new();
    let mut rng = SplitMix64::new(seed);
    for j in 0..2 {
        for i in 0..2 {
            pad_track_cell(&mut l, &mut rng, pt(i * MM, j * MM));
        }
    }
    checkerboard(&mut l, pt(4 * MM, 0), 4, 200 * UM);
    wedge_fan(&mut l, pt(7 * MM, 0), 8, 800 * UM);
    keyhole(&mut l, pt(9 * MM, 0), 100 * UM);
    collinear_pair(&mut l, pt(11 * MM, 0), (DIR, 0));
    duplicate_some(&mut l, 10);
    l.corpus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_dir_walks_the_square_counter_clockwise() {
        assert_eq!(square_dir(0), (DIR, 0));
        assert_eq!(square_dir(DIR), (DIR, DIR));
        assert_eq!(square_dir(2 * DIR), (0, DIR));
        assert_eq!(square_dir(4 * DIR), (-DIR, 0));
        assert_eq!(square_dir(6 * DIR), (0, -DIR));
        assert_eq!(square_dir(8 * DIR), (DIR, 0));
        assert_eq!(square_dir(-1), (DIR, -1));
        for s in 0..8 * DIR {
            let (x, y) = square_dir(s);
            assert_eq!(x.abs().max(y.abs()), DIR, "s={s}");
        }
    }

    #[test]
    fn layers_are_deterministic_and_seed_dependent() {
        for f in [parallel_path_corpus, tie_corpus, control_corpus] {
            assert_eq!(f(7), f(7));
            assert_ne!(f(7), f(8));
        }
    }

    #[test]
    fn layers_contain_every_component() {
        let t = tie_corpus(SEED_TIE);
        let regions = t
            .positive
            .iter()
            .filter(|p| matches!(p, Primitive::Region { .. }))
            .count();
        let tracks = t
            .positive
            .iter()
            .filter(|p| matches!(p, Primitive::Track { .. }))
            .count();
        // checkerboard squares alone: 96^2 / 2
        assert!(regions > (CHECKER_CELLS * CHECKER_CELLS / 2) as usize);
        assert!(tracks > 20 * 8);
        assert!(!t.clear.is_empty());
        let p = parallel_path_corpus(SEED_PARALLEL);
        assert!(p.positive.len() > (PARALLEL_GRID * PARALLEL_GRID) as usize);
        let c = control_corpus(SEED_CONTROL);
        assert!(c.positive.len() < 100);
    }
}
