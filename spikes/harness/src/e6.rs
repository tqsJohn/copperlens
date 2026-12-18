//! E6 primitive polygons (no i_overlay mesh / stroke code).
//!
//! - Circles: vertices on the global 1/1024-turn grid anchored at the centre,
//!   `r * (cos, sin)` truncated toward the centre, so every vertex satisfies
//!   (x - cx)^2 + (y - cy)^2 <= r^2 (strictly inscribed polygon).
//! - Step: the largest grid step k (1..=256 units of 1/1024 turn) whose ideal
//!   chord height r * (1 - cos(pi k / 1024)) <= eps, solved with the integer
//!   cos table (no f64). k = 1 (= MIN_STEP) is the floor; `capped_by_min_step`
//!   reports when even MIN_STEP exceeds eps.
//! - Capsule: Minkowski sum of segment [a, b] and the inscribed circle polygon
//!   (convex, n + 2 vertices, inside the true capsule).
//! - Annulus: inscribed outer polygon and a circumscribed hole (vertices at
//!   r_in + eps rounded away from the centre, step solved with eps - 2 so all
//!   hole edges stay outside the inner circle).
//!
//! Chord heights are reported in input units x 1000 (nm x 1000 at 1 nm
//! resolution), as upper bounds computed from the actual integer vertices.

use crate::trig::{self, Trig, GRID};
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShape};
use spike_corpus::sa::{EdgeModel, Primitive};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Coarsest allowed step: a quarter turn (at least four vertices).
pub const MAX_STEP_UNITS: u32 = 256;
/// i_float `Angle` bits per grid unit (1/1024 turn = `ArcOptions::MIN_STEP`).
pub const STEP_BITS_PER_UNIT: u32 = 1 << 22;
/// Extra clearance (input units) kept between hole edges and the inner circle.
pub const HOLE_MARGIN: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChordReport {
    /// Grid step in i_float `Angle` bits (MIN_STEP = 1 << 22).
    pub step_bits: u32,
    /// Largest distance between the polygon and the true outline, input units x 1000.
    pub actual_chord_nm_x1000: i64,
    /// True when even MIN_STEP gives a chord height above eps.
    pub capped_by_min_step: bool,
}

impl ChordReport {
    pub const EXACT: ChordReport = ChordReport {
        step_bits: 0,
        actual_chord_nm_x1000: 0,
        capped_by_min_step: false,
    };

    pub fn max(self, o: ChordReport) -> ChordReport {
        ChordReport {
            step_bits: self.step_bits.max(o.step_bits),
            actual_chord_nm_x1000: self.actual_chord_nm_x1000.max(o.actual_chord_nm_x1000),
            capped_by_min_step: self.capped_by_min_step || o.capped_by_min_step,
        }
    }
}

/// Largest grid step whose ideal chord height for radius `r` is <= `eps`;
/// `true` when the step had to be clamped to MIN_STEP.
pub fn step_for(r: i64, eps: i64, trig: Trig) -> (u32, bool) {
    if r <= eps {
        return (MAX_STEP_UNITS, false);
    }
    let table = trig::table(trig);
    // r (1 - cos(t/2)) <= eps  <=>  2 (r - eps)^2 <= r^2 (1 + cos t)   (r > eps)
    let d = (r - eps) as u128;
    let lhs_a = 2 * d * d;
    let rr = r as u128 * r as u128;
    let ok = |k: u32| -> bool {
        let c = table[k as usize].0;
        let one_plus_cos = ((1i128 << 62) + c as i128) as u128;
        trig::mul_wide(lhs_a, 1u128 << 62) <= trig::mul_wide(rr, one_plus_cos)
    };
    if !ok(1) {
        return (1, true);
    }
    let (mut lo, mut hi) = (1u32, MAX_STEP_UNITS);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if ok(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    (lo, false)
}

/// Inscribed polygon of a circle of radius `r` centred at the origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CirclePoly {
    pub r: i64,
    pub k: u32,
    pub capped: bool,
    /// Counter-clockwise vertices relative to the centre.
    pub verts: Vec<(i64, i64)>,
    pub chord_x1000: i64,
}

impl CirclePoly {
    pub fn new(r: i64, eps: i64, trig: Trig) -> Self {
        let (k, capped) = step_for(r, eps, trig);
        let table = trig::table(trig);
        let verts = grid_vertices(k, |j| {
            let (c, s) = table[j];
            trig::scale_in(r, c, s)
        });
        let chord_x1000 = inscribed_chord_x1000(r, &verts);
        Self {
            r,
            k,
            capped,
            verts,
            chord_x1000,
        }
    }

    pub fn report(&self) -> ChordReport {
        ChordReport {
            step_bits: self.k * STEP_BITS_PER_UNIT,
            actual_chord_nm_x1000: self.chord_x1000,
            capped_by_min_step: self.capped,
        }
    }
}

/// Circumscribed hole polygon for an inner circle of radius `r_in`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolePoly {
    pub k: u32,
    /// Counter-clockwise vertices relative to the centre (reverse for a hole).
    pub verts: Vec<(i64, i64)>,
    /// Largest vertex distance beyond r_in, x 1000 (upper bound).
    pub excess_x1000: i64,
}

impl HolePoly {
    pub fn new(r_in: i64, eps: i64, trig: Trig) -> Self {
        let big = r_in + eps;
        let (k, _) = step_for(big, (eps - HOLE_MARGIN).max(1), trig);
        let table = trig::table(trig);
        let verts = grid_vertices(k, |j| {
            let (c, s) = table[j];
            trig::scale_out(big, c, s)
        });
        let excess_x1000 = verts
            .iter()
            .map(|&(x, y)| {
                let d2 = (x as i128 * x as i128 + y as i128 * y as i128) as u128 * 1_000_000;
                ceil_sqrt(d2) as i64 - r_in * 1000
            })
            .max()
            .unwrap_or(0);
        Self {
            k,
            verts,
            excess_x1000,
        }
    }
}

fn grid_vertices(k: u32, f: impl Fn(usize) -> (i64, i64)) -> Vec<(i64, i64)> {
    let n = (GRID as u32).div_ceil(k);
    let mut verts: Vec<(i64, i64)> = Vec::with_capacity(n as usize);
    for i in 0..n {
        let v = f((i * k) as usize);
        if verts.last() != Some(&v) {
            verts.push(v);
        }
    }
    while verts.len() > 1 && verts.first() == verts.last() {
        verts.pop();
    }
    verts
}

fn ceil_sqrt(x: u128) -> u128 {
    let s = x.isqrt();
    if s * s == x {
        s
    } else {
        s + 1
    }
}

/// Upper bound (x 1000) of r minus the distance from the centre to each edge.
fn inscribed_chord_x1000(r: i64, verts: &[(i64, i64)]) -> i64 {
    let n = verts.len();
    let mut worst = 0i64;
    for i in 0..n {
        let (ax, ay) = verts[i];
        let (bx, by) = verts[(i + 1) % n];
        let cross = (ax as i128 * by as i128 - ay as i128 * bx as i128).unsigned_abs();
        let (ex, ey) = ((bx - ax) as i128, (by - ay) as i128);
        let len2 = (ex * ex + ey * ey) as u128;
        if len2 == 0 {
            continue;
        }
        // distance * 1000 rounded down: cross * 10^6 / ceil(sqrt(len2 * 10^6))
        let dist_x1000 = (cross * 1_000_000 / ceil_sqrt(len2 * 1_000_000)) as i64;
        worst = worst.max(r * 1000 - dist_x1000);
    }
    worst
}

fn at(c: IntPoint<i64>, v: (i64, i64)) -> IntPoint<i64> {
    IntPoint::new(c.x + v.0, c.y + v.1)
}

/// Capsule polygon for an already discretized circle.
pub fn capsule_from(poly: &CirclePoly, a: IntPoint<i64>, b: IntPoint<i64>) -> IntContour<i64> {
    let v = &poly.verts;
    if a == b {
        return v.iter().map(|&q| at(a, q)).collect();
    }
    let (nx, ny) = (-(b.y - a.y) as i128, (b.x - a.x) as i128);
    let dot = |q: (i64, i64)| q.0 as i128 * nx + q.1 as i128 * ny;
    let (mut i_min, mut i_max) = (0, 0);
    for i in 1..v.len() {
        if dot(v[i]) < dot(v[i_min]) {
            i_min = i;
        }
        if dot(v[i]) > dot(v[i_max]) {
            i_max = i;
        }
    }
    let n = v.len();
    let mut out = Vec::with_capacity(n + 2);
    let mut i = i_min;
    loop {
        out.push(at(b, v[i]));
        if i == i_max {
            break;
        }
        i = (i + 1) % n;
    }
    let mut i = i_max;
    loop {
        out.push(at(a, v[i]));
        if i == i_min {
            break;
        }
        i = (i + 1) % n;
    }
    out
}

pub fn capsule(
    a: IntPoint<i64>,
    b: IntPoint<i64>,
    r: i64,
    eps: i64,
    trig: Trig,
) -> (IntContour<i64>, ChordReport) {
    let poly = CirclePoly::new(r, eps, trig);
    (capsule_from(&poly, a, b), poly.report())
}

pub fn circle_flash(
    c: IntPoint<i64>,
    r: i64,
    eps: i64,
    trig: Trig,
) -> (IntContour<i64>, ChordReport) {
    let poly = CirclePoly::new(r, eps, trig);
    (capsule_from(&poly, c, c), poly.report())
}

/// Outer contour (counter-clockwise) and hole (clockwise); empty when the ring
/// is too thin to keep a circumscribed hole inside the inscribed outer edge.
pub fn annulus(
    c: IntPoint<i64>,
    r_out: i64,
    r_in: i64,
    eps: i64,
    trig: Trig,
) -> (IntShape<i64>, ChordReport) {
    let outer = CirclePoly::new(r_out, eps, trig);
    let hole = HolePoly::new(r_in, eps, trig);
    (
        annulus_from(&outer, &hole, c, r_out, r_in, eps),
        annulus_report(&outer, &hole),
    )
}

fn annulus_ok(r_out: i64, r_in: i64, eps: i64) -> bool {
    r_in + eps + HOLE_MARGIN < r_out - eps
}

fn annulus_from(
    outer: &CirclePoly,
    hole: &HolePoly,
    c: IntPoint<i64>,
    r_out: i64,
    r_in: i64,
    eps: i64,
) -> IntShape<i64> {
    if !annulus_ok(r_out, r_in, eps) {
        return Vec::new();
    }
    let o: IntContour<i64> = outer.verts.iter().map(|&q| at(c, q)).collect();
    let h: IntContour<i64> = hole.verts.iter().rev().map(|&q| at(c, q)).collect();
    vec![o, h]
}

fn annulus_report(outer: &CirclePoly, hole: &HolePoly) -> ChordReport {
    let mut r = outer.report();
    r.actual_chord_nm_x1000 = r.actual_chord_nm_x1000.max(hole.excess_x1000);
    r
}

/// Cached E6 discretizer for one (eps, trig); also the corpus edge model.
pub struct Discretizer {
    pub eps: i64,
    pub trig: Trig,
    polys: RefCell<HashMap<i64, Rc<CirclePoly>>>,
    holes: RefCell<HashMap<i64, Rc<HolePoly>>>,
}

impl Discretizer {
    pub fn new(eps: i64, trig: Trig) -> Self {
        Self {
            eps,
            trig,
            polys: RefCell::new(HashMap::new()),
            holes: RefCell::new(HashMap::new()),
        }
    }

    pub fn poly(&self, r: i64) -> Rc<CirclePoly> {
        self.polys
            .borrow_mut()
            .entry(r)
            .or_insert_with(|| Rc::new(CirclePoly::new(r, self.eps, self.trig)))
            .clone()
    }

    pub fn hole(&self, r_in: i64) -> Rc<HolePoly> {
        self.holes
            .borrow_mut()
            .entry(r_in)
            .or_insert_with(|| Rc::new(HolePoly::new(r_in, self.eps, self.trig)))
            .clone()
    }

    /// Boolean input edges produced for `p`.
    pub fn edges(&self, p: &Primitive) -> usize {
        match p {
            Primitive::Track { a, b, r } => self.poly(*r).verts.len() + if a == b { 0 } else { 2 },
            Primitive::Circle { r, .. } => self.poly(*r).verts.len(),
            Primitive::Annulus { r_out, r_in, .. } => {
                if annulus_ok(*r_out, *r_in, self.eps) {
                    self.poly(*r_out).verts.len() + self.hole(*r_in).verts.len()
                } else {
                    0
                }
            }
            Primitive::Region { pts } => pts.len(),
        }
    }

    /// Appends the contours of `p`.
    pub fn contours(&self, p: &Primitive, out: &mut Vec<IntContour<i64>>) {
        match p {
            Primitive::Track { a, b, r } => out.push(capsule_from(&self.poly(*r), *a, *b)),
            Primitive::Circle { c, r } => out.push(capsule_from(&self.poly(*r), *c, *c)),
            Primitive::Annulus { c, r_out, r_in } => out.extend(annulus_from(
                &self.poly(*r_out),
                &self.hole(*r_in),
                *c,
                *r_out,
                *r_in,
                self.eps,
            )),
            Primitive::Region { pts } => out.push(pts.clone()),
        }
    }

    pub fn report(&self, p: &Primitive) -> ChordReport {
        match p {
            Primitive::Track { r, .. } | Primitive::Circle { r, .. } => self.poly(*r).report(),
            Primitive::Annulus { r_out, r_in, .. } => {
                annulus_report(&self.poly(*r_out), &self.hole(*r_in))
            }
            Primitive::Region { .. } => ChordReport::EXACT,
        }
    }
}

impl EdgeModel for Discretizer {
    fn edges(&self, p: &Primitive) -> usize {
        Discretizer::edges(self, p)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn steps_follow_the_research_segment_counts() {
        use super::*;
        // eps = 100 nm: r = 0.1 / 1 / 5 mm give about 71 / 223 / 497 segments per
        // turn (round3 research); the 1/1024 grid rounds the step down.
        for (r, lo, hi) in [
            (100_000, 71, 80),
            (1_000_000, 223, 260),
            (5_000_000, 497, 520),
        ] {
            let p = CirclePoly::new(r, 100, Trig::Q62Table);
            assert!(
                (lo..=hi).contains(&p.verts.len()),
                "r={r}: {}",
                p.verts.len()
            );
            assert!(!p.capped);
            assert!(
                p.chord_x1000 <= 100_000 + 2_000,
                "r={r}: chord {}",
                p.chord_x1000
            );
        }
        // Above about 21 mm MIN_STEP caps the step and the chord exceeds eps.
        let (k, capped) = step_for(30_000_000, 100, Trig::Q62Table);
        assert_eq!((k, capped), (1, true));
        let p = CirclePoly::new(30_000_000, 100, Trig::Q62Table);
        assert!(p.chord_x1000 > 100_000);
        assert_eq!(step_for(40, 100, Trig::Q62Table), (MAX_STEP_UNITS, false));
    }

    #[test]
    fn capsule_vertices_inscribed_for_both_trig_candidates() {
        use super::*;
        let d2 = |p: IntPoint<i64>, c: IntPoint<i64>| -> i128 {
            let (dx, dy) = ((p.x - c.x) as i128, (p.y - c.y) as i128);
            dx * dx + dy * dy
        };
        let pts = [
            (IntPoint::new(0, 0), IntPoint::new(1_000_000, 0)),
            (IntPoint::new(-3, 7), IntPoint::new(250_001, 333_337)),
            (
                IntPoint::new(300_000_000, -300_000_000),
                IntPoint::new(299_000_001, -300_700_003),
            ),
            (IntPoint::new(5, 5), IntPoint::new(5, 5)),
        ];
        for trig in Trig::ALL {
            for r in [50_000, 75_000, 100_000, 999_999, 30_000_000] {
                for (a, b) in pts {
                    let (c, rep) = capsule(a, b, r, 100, trig);
                    let n = CirclePoly::new(r, 100, trig).verts.len();
                    assert_eq!(c.len(), if a == b { n } else { n + 2 });
                    for p in &c {
                        let rr = r as i128 * r as i128;
                        assert!(d2(*p, a) <= rr || d2(*p, b) <= rr, "{trig:?} r={r} {p:?}");
                    }
                    assert_eq!(rep.step_bits % STEP_BITS_PER_UNIT, 0);
                    // Convex and counter-clockwise.
                    let m = c.len();
                    for i in 0..m {
                        let (p0, p1, p2) = (c[i], c[(i + 1) % m], c[(i + 2) % m]);
                        let cross = (p1.x - p0.x) as i128 * (p2.y - p1.y) as i128
                            - (p1.y - p0.y) as i128 * (p2.x - p1.x) as i128;
                        assert!(cross >= 0, "{trig:?} r={r} not convex at {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn annulus_hole_edges_stay_outside_the_inner_circle() {
        use super::*;
        let d2 = |p: IntPoint<i64>, c: IntPoint<i64>| -> i128 {
            let (dx, dy) = ((p.x - c.x) as i128, (p.y - c.y) as i128);
            dx * dx + dy * dy
        };
        for trig in Trig::ALL {
            for (r_out, r_in) in [
                (300_000, 150_000),
                (1_600_000, 1_000_000),
                (3_000_000, 1_500_000),
            ] {
                let c = IntPoint::new(300_000_000, -300_000_000);
                let (shape, _) = annulus(c, r_out, r_in, 100, trig);
                assert_eq!(shape.len(), 2);
                for p in &shape[0] {
                    assert!(d2(*p, c) <= r_out as i128 * r_out as i128);
                }
                let h = &shape[1];
                for i in 0..h.len() {
                    let (p, q) = (h[i], h[(i + 1) % h.len()]);
                    let cross = (p.x - c.x) as i128 * (q.y - c.y) as i128
                        - (p.y - c.y) as i128 * (q.x - c.x) as i128;
                    let (ex, ey) = ((q.x - p.x) as i128, (q.y - p.y) as i128);
                    // distance(centre, edge line) >= r_in  <=>  cross^2 >= r_in^2 |e|^2
                    assert!(
                        cross * cross >= (r_in as i128 * r_in as i128) * (ex * ex + ey * ey),
                        "{trig:?}"
                    );
                    assert!(cross < 0, "hole must be clockwise");
                }
            }
        }
        assert!(
            annulus(IntPoint::new(0, 0), 1_000, 900, 100, Trig::Q62Table)
                .0
                .is_empty()
        );
    }

    #[test]
    fn discretizer_edge_model_matches_contours() {
        use super::*;
        let d = Discretizer::new(100, Trig::Q62Table);
        let prims = [
            Primitive::Track {
                a: IntPoint::new(0, 0),
                b: IntPoint::new(10_000, 5),
                r: 75_000,
            },
            Primitive::Circle {
                c: IntPoint::new(1, 2),
                r: 200_000,
            },
            Primitive::Annulus {
                c: IntPoint::new(0, 0),
                r_out: 300_000,
                r_in: 150_000,
            },
            Primitive::Region {
                pts: vec![
                    IntPoint::new(0, 0),
                    IntPoint::new(5, 0),
                    IntPoint::new(5, 5),
                ],
            },
        ];
        for p in &prims {
            let mut out = Vec::new();
            d.contours(p, &mut out);
            assert_eq!(out.iter().map(Vec::len).sum::<usize>(), d.edges(p), "{p:?}");
        }
    }
}
