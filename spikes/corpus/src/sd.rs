//! S-D corpus (TASK-002): random oblique polygons with near-coincident edges
//! (gap 0-3 grid units) and thin strips (1-3 units), and concentric arcs on the
//! global 1/1024-turn angle grid. Integer arithmetic only (no f64).
//!
//! # Random oblique group (`random_oblique`)
//!
//! Contour 0 is the subject: a "roofed" polygon P with 4-40 vertices,
//! `[A, B, D1, roof.., D2]`, whose first edge AB has a primitive Pythagorean
//! direction p (|p| = c is an integer). Above the rectangle A-B-D1-D2 sits an
//! x-monotone roof of random oblique edges. Every other contour belongs to the
//! clip. In the local frame of AB (u along AB, v towards the inside of P, both
//! in grid units; L = |AB|, h = height of the rectangle):
//!
//! | contour | feature | Union | Difference |
//! |---|---|---|---|
//! | 1 T1 | strip of width t crossing AB once (70-110 degrees) | protrusion | slot |
//! | 2 T2 | strip of width t crossing P from side to side | two protrusions | slit (P in two) |
//! | 3 T3 | free strip of width t below AB | separate thin shape | - |
//! | 4 T4 | free strip of width t inside P | - | thin hole |
//! | 5 N_cup | U shape below AB, inner edge on v = -g, legs cross AB | thin hole of width g | two notches |
//! | 6 N_arch | arch above AB, inner edge on v = +g, legs cross AB | two bumps | thin island of width g |
//! | 7.. L1-L3 | 2-3 holes separated by walls of width t | - | adjacent holes |
//! | last Q | random star polygon (3-12 vertices) across the roof | bump | bite |
//!
//! With g = 0 the inner edges of N_cup / N_arch lie exactly on AB (collinear
//! overlap, no gap). The features occupy separate bands of the frame
//! (u: T1 6-24 %, N_cup 30-52 %, N_arch 56-76 %, ladder 80-96 % of L;
//! v: T3 about -0.4 h, T4 about 0.44 h, T2 0.55-0.9 h, Q above 0.92 h), so the
//! only narrow features are the designed ones.
//!
//! Exact widths: two parallel lines with a primitive Pythagorean direction
//! d = (a, b), |d| = c, are w units apart iff an integer offset o between them
//! has cross(d, o) = w * c; [`offset`] solves that with the extended Euclid
//! algorithm, so every designed width (g, t) is an exact integer.
//!
//! # Concentric arcs (`concentric_arcs`)
//!
//! Circles and annular sectors around one centre, radii 0.1 / 1 / 5 / 25 mm,
//! inscribed at the S-A tolerance with vertices on the global 1/1024-turn grid
//! (the same vertices as the harness E6 circles: `trunc(r * (cos, sin))`).
//! Sector end angles lie on the global grid but not necessarily on the step of
//! each radius. The corpus crate cannot depend on the harness, so the grid
//! (step solver and trigonometry) is passed in as an [`ArcGrid`].

use crate::prng::SplitMix64;
use crate::sa::ORIGIN_OFFSET_NM;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::IntContour;
use std::cmp::Ordering;

/// Seed of group 0; group `i` uses `SEED_BASE + i`.
pub const SEED_BASE: u64 = 0x5D00_0001;
pub const GROUPS: usize = 1000;
/// Input coordinate bound |x|, |y| <= 2^40, so that the 2^20 reference stays
/// within 2^60 < 2^62 (i64 engine range).
pub const MAX_ABS_COORD: i64 = 1 << 40;
/// Group origins are drawn from [-OFFSET_RANGE, OFFSET_RANGE]^2.
pub const OFFSET_RANGE: i64 = 1 << 38;
pub const GAPS: [i64; 4] = [0, 1, 2, 3];
pub const STRIPS: [i64; 3] = [1, 2, 3];
/// `random_oblique` returns the subject first; the rest is the clip.
pub const SUBJECT_CONTOURS: usize = 1;

/// Radii of the concentric arcs (0.1 / 1 / 5 / 25 mm).
pub const ARC_RADII_NM: [i64; 4] = [100_000, 1_000_000, 5_000_000, 25_000_000];
/// Angular ranges of the annular sectors in 1/1024 turn (values >= 1024 wrap).
/// (0, 256) has axis-aligned ends; (500, 1100) spans more than half a turn.
pub const ARC_RANGES: [(u32, u32); 4] = [(0, 256), (37, 251), (301, 717), (500, 1100)];
pub const ARC_GRID: u32 = 1024;
pub const ARC_CENTRE: (i64, i64) = (ORIGIN_OFFSET_NM, -ORIGIN_OFFSET_NM);

/// (seed, near-coincident gap, thin strip width) of group `group`.
pub fn group_params(group: usize) -> (u64, i64, i64) {
    (
        SEED_BASE + group as u64,
        GAPS[group % GAPS.len()],
        STRIPS[(group / GAPS.len()) % STRIPS.len()],
    )
}

/// Primitive Pythagorean triples (a, b, c) used for AB (c <= 41, so that the
/// along-AB resolution of the frame stays fine).
const TRIPLES_AB: [(i64, i64, i64); 7] = [
    (3, 4, 5),
    (5, 12, 13),
    (8, 15, 17),
    (7, 24, 25),
    (20, 21, 29),
    (12, 35, 37),
    (9, 40, 41),
];
/// Primitive Pythagorean triples used for feature directions (c <= 65).
const TRIPLES: [(i64, i64, i64); 11] = [
    (3, 4, 5),
    (5, 12, 13),
    (8, 15, 17),
    (7, 24, 25),
    (20, 21, 29),
    (12, 35, 37),
    (9, 40, 41),
    (28, 45, 53),
    (11, 60, 61),
    (33, 56, 65),
    (16, 63, 65),
];

type Pt = (i64, i64);

/// Integer direction with integer length `c`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Dir {
    x: i64,
    y: i64,
    c: i64,
}

fn dirs(triples: &[(i64, i64, i64)]) -> Vec<Dir> {
    let mut v = Vec::new();
    for &(a, b, c) in triples {
        for (x, y) in [(a, b), (b, a)] {
            for (sx, sy) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
                v.push(Dir {
                    x: sx * x,
                    y: sy * y,
                    c,
                });
            }
        }
    }
    v
}

fn cross(a: Pt, b: Pt) -> i128 {
    a.0 as i128 * b.1 as i128 - a.1 as i128 * b.0 as i128
}

fn dot(a: Pt, b: Pt) -> i128 {
    a.0 as i128 * b.0 as i128 + a.1 as i128 * b.1 as i128
}

fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}

fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}

fn times(d: Dir, k: i64) -> Pt {
    (d.x * k, d.y * k)
}

fn dv(d: Dir) -> Pt {
    (d.x, d.y)
}

/// Ceiling of a / b for b > 0.
fn ceil_div(a: i64, b: i64) -> i64 {
    (a + b - 1).div_euclid(b)
}

fn ext_gcd(a: i128, b: i128) -> (i128, i128, i128) {
    if b == 0 {
        (a, 1, 0)
    } else {
        let (g, x, y) = ext_gcd(b, a % b);
        (g, y, x - (a / b) * y)
    }
}

/// Integer vector o with cross(d, o) = w * c, i.e. exactly w units to the left
/// of d (negative w: to the right), with the smallest |dot(d, o)| (the point
/// slides at most c / 2 units along d).
fn offset(d: Dir, w: i64) -> Pt {
    let (dx, dy) = (d.x as i128, d.y as i128);
    let (g, s, t) = ext_gcd(dx, dy);
    let (s, t) = if g < 0 { (-s, -t) } else { (s, t) };
    assert_eq!(g.abs(), 1, "direction {d:?} is not primitive");
    let k = w as i128 * d.c as i128;
    // dx * s + dy * t = 1  =>  cross(d, (-k t, k s)) = k
    let (ox, oy) = (-k * t, k * s);
    let c2 = d.c as i128 * d.c as i128;
    let j = -(2 * (ox * dx + oy * dy) + c2).div_euclid(2 * c2);
    ((ox + j * dx) as i64, (oy + j * dy) as i64)
}

/// Local frame of AB: `at(k, v)` = A + k p + offset(p, v) lies exactly v units
/// to the left of line AB, k * c + slide (|slide| <= c / 2) units along it.
struct Frame {
    a: Pt,
    p: Dir,
}

impl Frame {
    fn at(&self, steps: i64, v: i64) -> Pt {
        add(add(self.a, times(self.p, steps)), offset(self.p, v))
    }

    /// (u * c, v * c) of `q`: c times its along / across coordinates.
    fn uv_c(&self, q: Pt) -> (i128, i128) {
        let r = sub(q, self.a);
        (dot(dv(self.p), r), cross(dv(self.p), r))
    }

    /// Every point has u in [u_lo, u_hi] and v in [v_lo, v_hi] (grid units).
    fn inside(&self, pts: &[Pt], u: (i64, i64), v: (i64, i64)) -> bool {
        let c = self.p.c as i128;
        pts.iter().all(|&q| {
            let (uc, vc) = self.uv_c(q);
            (u.0 as i128 * c..=u.1 as i128 * c).contains(&uc)
                && (v.0 as i128 * c..=v.1 as i128 * c).contains(&vc)
        })
    }
}

/// Strip of exact width t to the left of the segment s0 .. s0 + n d.
fn strip(s0: Pt, d: Dir, n: i64, t: i64) -> Vec<Pt> {
    let o = offset(d, t);
    let s1 = add(s0, times(d, n));
    vec![s0, s1, add(s1, o), add(s0, o)]
}

/// Directions at 70-110 degrees to p (|cos| <= 0.342) pointing to its left.
fn steep(p: Dir, all: &[Dir]) -> Vec<Dir> {
    all.iter()
        .copied()
        .filter(|&d| {
            cross(dv(p), dv(d)) > 0 && 1000 * dot(dv(p), dv(d)).abs() <= 342 * (p.c * d.c) as i128
        })
        .collect()
}

/// Directions within 8 degrees of p (sin^2 <= 0.0194), same sense, not parallel.
fn shallow(p: Dir, all: &[Dir]) -> Vec<Dir> {
    let pc = (p.c * p.c) as i128;
    all.iter()
        .copied()
        .filter(|&d| {
            let cr = cross(dv(p), dv(d));
            dot(dv(p), dv(d)) > 0 && cr != 0 && 10_000 * cr * cr <= 194 * pc * (d.c * d.c) as i128
        })
        .collect()
}

fn half(d: Pt) -> u8 {
    u8::from(!(d.1 > 0 || (d.1 == 0 && d.0 > 0)))
}

fn angle_cmp(a: Pt, b: Pt) -> Ordering {
    half(a)
        .cmp(&half(b))
        .then_with(|| 0.cmp(&cross(a, b).signum()))
}

fn orient(a: Pt, b: Pt, c: Pt) -> i128 {
    cross(sub(b, a), sub(c, a)).signum()
}

fn on_seg(p: Pt, q: Pt, r: Pt) -> bool {
    q.0 >= p.0.min(r.0) && q.0 <= p.0.max(r.0) && q.1 >= p.1.min(r.1) && q.1 <= p.1.max(r.1)
}

/// Closed segments ab and cd share a point.
fn seg_touch(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    (o1 == 0 && on_seg(a, c, b))
        || (o2 == 0 && on_seg(a, d, b))
        || (o3 == 0 && on_seg(c, a, d))
        || (o4 == 0 && on_seg(c, b, d))
}

/// Twice the signed area (positive for counter-clockwise).
fn area2(pts: &[Pt]) -> i128 {
    let n = pts.len();
    (0..n).map(|i| cross(pts[i], pts[(i + 1) % n])).sum()
}

/// Simple, counter-clockwise polygon without repeated vertices or spikes.
fn simple_ccw(pts: &[Pt]) -> bool {
    let n = pts.len();
    if n < 3 || area2(pts) <= 0 {
        return false;
    }
    for i in 0..n {
        for j in i + 1..n {
            if pts[i] == pts[j] {
                return false;
            }
        }
        let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        if cross(sub(b, a), sub(c, b)) == 0 && dot(sub(b, a), sub(c, b)) < 0 {
            return false;
        }
    }
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let (c, d) = (pts[j], pts[(j + 1) % n]);
            if seg_touch(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

/// Draws until `f` returns a value (the PRNG keeps advancing, so the result
/// stays a function of the seed).
fn retry<T>(
    rng: &mut SplitMix64,
    what: &str,
    mut f: impl FnMut(&mut SplitMix64) -> Option<T>,
) -> T {
    for _ in 0..1024 {
        if let Some(v) = f(rng) {
            return v;
        }
    }
    panic!("random_oblique: cannot place {what}");
}

fn contour(pts: &[Pt]) -> IntContour<i64> {
    pts.iter().map(|&(x, y)| IntPoint::new(x, y)).collect()
}

/// One random oblique group: contour 0 is the subject polygon P, the rest is
/// the clip (see the module documentation for the layout). Deterministic in
/// `seed`; |x|, |y| <= 2^40 for every vertex.
pub fn random_oblique(
    seed: u64,
    near_coincident_gap_units: i64,
    thin_strip_units: i64,
) -> Vec<IntContour<i64>> {
    let (g, t) = (near_coincident_gap_units, thin_strip_units);
    assert!((0..=3).contains(&g), "gap {g} outside 0..=3");
    assert!((1..=3).contains(&t), "strip {t} outside 1..=3");
    let mut rng = SplitMix64::new(seed);
    let all = dirs(&TRIPLES);
    let ab = dirs(&TRIPLES_AB);
    let p = ab[rng.index(ab.len())];
    let e = rng.range_i64(12, 16);
    let l_target = rng.range_i64(1 << e, (1 << (e + 1)) - 1);
    let m = l_target / p.c; // AB = m steps of p
    let l = m * p.c; // |AB| in grid units
    let h = l * rng.range_i64(60, 120) / 100;
    let origin = (
        rng.range_i64(-OFFSET_RANGE, OFFSET_RANGE),
        rng.range_i64(-OFFSET_RANGE, OFFSET_RANGE),
    );
    let fr = Frame { a: origin, p };

    // P: rectangle A-B-D1-D2 (exact rails v = 0 and v = h) and an x-monotone
    // roof of random vertices above v = h, at even steps at least 2 apart.
    let max_roof = ((m - 4) / 2).clamp(0, 36);
    let n_roof = rng.range_i64(0, max_roof) as usize;
    let mut slots: Vec<i64> = (1..=(m - 2) / 2).map(|k| 2 * k).collect();
    for i in 0..n_roof {
        let j = i + rng.index(slots.len() - i);
        slots.swap(i, j);
    }
    let mut chosen = slots[..n_roof].to_vec();
    chosen.sort_unstable_by(|a, b| b.cmp(a));
    let roof_h = (h * rng.range_i64(10, 80) / 100).max(2);
    let roof: Vec<Pt> = chosen
        .iter()
        .map(|&k| {
            let v = h + rng.range_i64(1, roof_h);
            fr.at(k, v)
        })
        .collect();
    let mut poly = vec![fr.at(0, 0), fr.at(m, 0), fr.at(m, h)];
    poly.extend(&roof);
    poly.push(fr.at(0, h));
    assert!(simple_ccw(&poly), "seed {seed:#x}: P is not simple");

    let pct = |x: i64, pc: i64| x * pc / 100;

    // T1: steep strip crossing AB once (v from -0.10 h to about +0.14 h), band 0.
    let t1 = retry(&mut rng, "T1", |rng| {
        let st = steep(p, &all);
        let d = st[rng.index(st.len())];
        let (cr, dt) = (cross(dv(p), dv(d)) as i64, dot(dv(p), dv(d)) as i64);
        let n = ceil_div(24 * h * p.c, 100 * cr).max(1);
        let drift = n * dt / p.c;
        let k0 = (pct(l, 15) - drift / 2).div_euclid(p.c);
        let pts = strip(fr.at(k0, -pct(h, 10)), d, n, t);
        fr.inside(&pts, (pct(l, 6), pct(l, 24)), (-pct(h, 12), pct(h, 18)))
            .then_some(pts)
    });

    // T2: shallow strip from u < 0 to u > L at v in [0.55 h, 0.90 h] (slit).
    let t2 = retry(&mut rng, "T2", |rng| {
        let sh = shallow(p, &all);
        let d = sh[rng.index(sh.len())];
        let (cr, dt) = (cross(dv(p), dv(d)) as i64, dot(dv(p), dv(d)) as i64);
        let n = ceil_div(116 * l * p.c, 100 * dt);
        let rise = n * cr / p.c;
        let k0 = -(pct(l, 8) / p.c) - 1;
        let pts = strip(fr.at(k0, pct(h, 72) - rise / 2), d, n, t);
        let ok = fr.inside(&pts, (-pct(l, 20), pct(l, 120)), (pct(h, 55), pct(h, 90)))
            && pts
                .iter()
                .any(|&q| fr.uv_c(q).0 <= -(pct(l, 4) as i128) * p.c as i128)
            && pts
                .iter()
                .any(|&q| fr.uv_c(q).0 >= pct(l, 104) as i128 * p.c as i128);
        ok.then_some(pts)
    });

    // T3 (below AB, outside P) and T4 (inside P): free shallow strips.
    let mut free_strip = |what: &str, u0: i64, vc: i64, v_band: (i64, i64), u_band: (i64, i64)| {
        retry(&mut rng, what, |rng| {
            let sh = shallow(p, &all);
            let d = sh[rng.index(sh.len())];
            let (cr, dt) = (cross(dv(p), dv(d)) as i64, dot(dv(p), dv(d)) as i64);
            let n = ceil_div(50 * l * p.c, 100 * dt);
            let rise = n * cr / p.c;
            let pts = strip(fr.at(u0 / p.c, vc - rise / 2), d, n, t);
            fr.inside(&pts, u_band, v_band).then_some(pts)
        })
    };
    let t3 = free_strip(
        "T3",
        pct(l, 20),
        -pct(h, 40),
        (-pct(h, 47), -pct(h, 33)),
        (pct(l, 15), pct(l, 80)),
    );
    let t4 = free_strip(
        "T4",
        pct(l, 30),
        pct(h, 44),
        (pct(h, 37), pct(h, 51)),
        (pct(l, 25), pct(l, 90)),
    );

    // N_cup (band 1, below AB) and N_arch (band 2, above AB): legs cross AB,
    // the inner edge lies on the rail v = -g (cup) or v = +g (arch).
    let mut legged = |what: &str, band: (i64, i64), arch: bool| {
        retry(&mut rng, what, |rng| {
            let (lo, hi) = (pct(l, band.0) / p.c, pct(l, band.1) / p.c);
            let span = hi - lo - 4;
            let wl = rng.range_i64(4, (span / 5).max(4));
            let wr = rng.range_i64(4, (span / 5).max(4));
            let open = rng.range_i64(4, (span - wl - wr).max(4));
            let (uo1, ui1) = (lo + 2, lo + 2 + wl);
            let (ui2, uo2) = (ui1 + open, ui1 + open + wr);
            let body = pct(h, rng.range_i64(5, 20)).max(1);
            let leg = pct(h, rng.range_i64(4, 8)).max(1);
            let mut tilt = || rng.range_i64(-1, 1);
            let (a, b, c, d) = (tilt(), tilt(), tilt(), tilt());
            let pts = if arch {
                vec![
                    fr.at(uo1 + a, -leg),
                    fr.at(ui1 + b, -leg),
                    fr.at(ui1, g),
                    fr.at(ui2, g),
                    fr.at(ui2 + c, -leg),
                    fr.at(uo2 + d, -leg),
                    fr.at(uo2, g + body),
                    fr.at(uo1, g + body),
                ]
            } else {
                vec![
                    fr.at(uo1, -g - body),
                    fr.at(uo2, -g - body),
                    fr.at(uo2 + d, leg),
                    fr.at(ui2 + c, leg),
                    fr.at(ui2, -g),
                    fr.at(ui1, -g),
                    fr.at(ui1 + b, leg),
                    fr.at(uo1 + a, leg),
                ]
            };
            let v_band = (-pct(h, 21) - 3, pct(h, 21) + 3);
            (simple_ccw(&pts) && fr.inside(&pts, (pct(l, band.0 - 1), pct(l, band.1 + 1)), v_band))
                .then_some(pts)
        })
    };
    let cup = legged("N_cup", (30, 52), false);
    let arch = legged("N_arch", (56, 76), true);

    // Ladder (band 3): 2-3 parallelogram holes, walls of exact width t along a
    // steep direction w.
    let ladder = retry(&mut rng, "ladder", |rng| {
        let st = steep(p, &all);
        let w = st[rng.index(st.len())];
        let holes = rng.range_i64(2, 3);
        let crw = cross(dv(p), dv(w)) as i64;
        let beta = ceil_div(15 * h * p.c, 100 * crw).max(1);
        let avail = (pct(l, 96) - pct(l, 80)) / p.c;
        let alpha = rng.range_i64(1, (avail / (holes + 1)).max(1));
        let mut k = fr.at(pct(l, 80) / p.c + 1, pct(h, 10));
        let mut out = Vec::new();
        for _ in 0..holes {
            let k1 = add(k, times(p, alpha));
            out.push(vec![k, k1, add(k1, times(w, beta)), add(k, times(w, beta))]);
            k = add(k1, offset(w, -t));
        }
        out.iter()
            .all(|h4| {
                simple_ccw(h4) && fr.inside(h4, (pct(l, 79), pct(l, 97)), (pct(h, 8), pct(h, 34)))
            })
            .then_some(out)
    });

    // Q: random star polygon (3-12 vertices) centred on a roof vertex (or on
    // the top edge), radius 0.04-0.08 h.
    let mut sorted = all.clone();
    sorted.sort_by(|a, b| angle_cmp(dv(*a), dv(*b)));
    let q = retry(&mut rng, "Q", |rng| {
        let centre = if roof.is_empty() {
            fr.at(m / 2, h)
        } else {
            roof[rng.index(roof.len())]
        };
        let rq = pct(h, rng.range_i64(4, 8)).max(4 * 65);
        let k = rng.range_i64(3, 12) as usize;
        let mut idx: Vec<usize> = (0..sorted.len()).collect();
        for i in 0..k {
            let j = i + rng.index(idx.len() - i);
            idx.swap(i, j);
        }
        let mut pick = idx[..k].to_vec();
        pick.sort_unstable();
        let pts: Vec<Pt> = pick
            .iter()
            .map(|&i| {
                let d = sorted[i];
                let rad = rng.range_i64(rq / 2, rq);
                add(centre, (d.x * rad / d.c, d.y * rad / d.c))
            })
            .collect();
        let star = (0..k).all(|i| cross(sub(pts[i], centre), sub(pts[(i + 1) % k], centre)) > 0);
        (star && simple_ccw(&pts) && fr.inside(&pts, (-l, 2 * l), (pct(h, 91), 4 * h)))
            .then_some(pts)
    });

    let mut out = vec![contour(&poly)];
    for c in [&t1, &t2, &t3, &t4, &cup, &arch] {
        assert!(simple_ccw(c), "seed {seed:#x}: feature not simple");
        out.push(contour(c));
    }
    out.extend(ladder.iter().map(|h4| contour(h4)));
    out.push(contour(&q));
    for c in &out {
        for v in c {
            assert!(
                v.x.abs() <= MAX_ABS_COORD && v.y.abs() <= MAX_ABS_COORD,
                "seed {seed:#x}: coordinate beyond 2^40"
            );
        }
    }
    out
}

/// Discretization grid of the concentric arcs (implemented by the harness with
/// the S-A E6 step solver and the recommended trigonometry candidate).
pub trait ArcGrid {
    /// Grid step (1/1024 turn) of the inscribed polygon of radius `r` at `eps`.
    fn step(&self, r: i64, eps: i64) -> u32;
    /// Vertex of radius `r` at grid angle `j` (0..1024), relative to the centre.
    fn point(&self, r: i64, j: u32) -> (i64, i64);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcShape {
    Circle {
        r: i64,
    },
    Sector {
        r_in: i64,
        r_out: i64,
        a0: u32,
        a1: u32,
    },
}

/// Shapes of `concentric_arcs`, in order: one circle per radius, then one
/// sector per pair of radii (inner < outer) and per range of [`ARC_RANGES`].
pub fn arc_shapes(radii_nm: &[i64]) -> Vec<ArcShape> {
    let mut v: Vec<ArcShape> = radii_nm.iter().map(|&r| ArcShape::Circle { r }).collect();
    for i in 0..radii_nm.len() {
        for j in i + 1..radii_nm.len() {
            for &(a0, a1) in &ARC_RANGES {
                v.push(ArcShape::Sector {
                    r_in: radii_nm[i],
                    r_out: radii_nm[j],
                    a0,
                    a1,
                });
            }
        }
    }
    v
}

/// Counter-clockwise contours of [`arc_shapes`] around [`ARC_CENTRE`].
pub fn concentric_arcs(radii_nm: &[i64], eps_nm: i64, grid: &dyn ArcGrid) -> Vec<IntContour<i64>> {
    arc_shapes(radii_nm)
        .iter()
        .map(|s| arc_contour(s, eps_nm, grid))
        .collect()
}

fn grid_angles(k: u32, a0: u32, a1: u32) -> impl Iterator<Item = u32> {
    let first = (a0 / k + 1) * k;
    (first..a1).step_by(k as usize)
}

pub fn arc_contour(shape: &ArcShape, eps_nm: i64, grid: &dyn ArcGrid) -> IntContour<i64> {
    let at = |r: i64, j: u32| {
        let (x, y) = grid.point(r, j % ARC_GRID);
        (ARC_CENTRE.0 + x, ARC_CENTRE.1 + y)
    };
    let mut pts: Vec<Pt> = Vec::new();
    match *shape {
        ArcShape::Circle { r } => {
            let k = grid.step(r, eps_nm);
            pts.push(at(r, 0));
            pts.extend(grid_angles(k, 0, ARC_GRID).map(|j| at(r, j)));
        }
        ArcShape::Sector {
            r_in,
            r_out,
            a0,
            a1,
        } => {
            let (ko, ki) = (grid.step(r_out, eps_nm), grid.step(r_in, eps_nm));
            pts.push(at(r_out, a0));
            pts.extend(grid_angles(ko, a0, a1).map(|j| at(r_out, j)));
            pts.push(at(r_out, a1));
            pts.push(at(r_in, a1));
            let inner: Vec<u32> = grid_angles(ki, a0, a1).collect();
            pts.extend(inner.iter().rev().map(|&j| at(r_in, j)));
            pts.push(at(r_in, a0));
        }
    }
    pts.dedup();
    while pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    contour(&pts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(c: &IntContour<i64>) -> Vec<Pt> {
        c.iter().map(|p| (p.x, p.y)).collect()
    }

    /// Point strictly inside a counter-clockwise polygon (winding number).
    fn inside(q: Pt, poly: &[Pt]) -> bool {
        let n = poly.len();
        let mut w = 0;
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if a.1 <= q.1 {
                if b.1 > q.1 && orient(a, b, q) > 0 {
                    w += 1;
                }
            } else if b.1 <= q.1 && orient(a, b, q) < 0 {
                w -= 1;
            }
        }
        w != 0
    }

    #[test]
    fn offsets_are_exact_distances() {
        for d in dirs(&TRIPLES) {
            for w in -5..=5 {
                let o = offset(d, w);
                assert_eq!(cross(dv(d), o), w as i128 * d.c as i128, "{d:?} {w}");
                assert!(2 * dot(dv(d), o).abs() <= (d.c * d.c) as i128, "{d:?} {w}");
            }
        }
        // Every AB direction has steep and shallow partners.
        let all = dirs(&TRIPLES);
        for p in dirs(&TRIPLES_AB) {
            assert!(
                !steep(p, &all).is_empty() && !shallow(p, &all).is_empty(),
                "{p:?}"
            );
        }
    }

    #[test]
    fn same_seed_same_group_different_seed_differs() {
        let (s, g, t) = group_params(5);
        assert_eq!(random_oblique(s, g, t), random_oblique(s, g, t));
        assert_ne!(random_oblique(s, g, t), random_oblique(s + 1, g, t));
        assert_eq!(group_params(0), (0x5D00_0001, 0, 1));
        assert_eq!(group_params(13), (0x5D00_000E, 1, 1));
    }

    /// All 1000 groups: simple counter-clockwise contours, bounded
    /// coordinates, mutually disjoint clip features, and exact designed widths.
    #[test]
    fn all_groups_have_the_designed_layout() {
        for group in 0..GROUPS {
            let (seed, g, t) = group_params(group);
            let cs: Vec<Vec<Pt>> = random_oblique(seed, g, t).iter().map(pts).collect();
            assert!(
                (10..=11).contains(&cs.len()),
                "group {group}: {} contours",
                cs.len()
            );
            assert!((4..=40).contains(&cs[0].len()), "group {group}");
            for c in &cs {
                assert!(simple_ccw(c), "group {group}");
            }
            for i in 1..cs.len() {
                for j in i + 1..cs.len() {
                    let (a, b) = (&cs[i], &cs[j]);
                    for x in 0..a.len() {
                        for y in 0..b.len() {
                            let hit =
                                seg_touch(a[x], a[(x + 1) % a.len()], b[y], b[(y + 1) % b.len()]);
                            assert!(!hit, "group {group}: features {i} and {j} touch");
                        }
                    }
                    assert!(
                        !inside(a[0], b) && !inside(b[0], a),
                        "group {group}: nested {i} {j}"
                    );
                }
            }
            // Exact widths: |cross(e, q - a)| = w |e| for the designed pairs.
            let dist_is = |a: Pt, b: Pt, q: Pt, w: i64| {
                let e = sub(b, a);
                let cr = cross(e, sub(q, a));
                cr * cr == (w as i128 * w as i128) * dot(e, e)
            };
            let (a, b) = (cs[0][0], cs[0][1]);
            for (k, s) in cs.iter().enumerate().take(5).skip(1) {
                assert!(
                    dist_is(s[0], s[1], s[3], t),
                    "group {group}: strip {k} width"
                );
                assert!(
                    dist_is(s[0], s[1], s[2], t),
                    "group {group}: strip {k} width"
                );
            }
            // Cup inner edge (vertices 4, 5) at -g, arch inner edge (2, 3) at +g.
            let (cup, arch) = (&cs[5], &cs[6]);
            for q in [cup[4], cup[5]] {
                assert!(
                    dist_is(a, b, q, g) && cross(sub(b, a), sub(q, a)) <= 0,
                    "group {group}"
                );
            }
            for q in [arch[2], arch[3]] {
                assert!(
                    dist_is(a, b, q, g) && cross(sub(b, a), sub(q, a)) >= 0,
                    "group {group}"
                );
            }
            // Ladder walls: hole k+1 starts t units to the right of hole k's right side.
            let ladder = &cs[7..cs.len() - 1];
            assert!((2..=3).contains(&ladder.len()), "group {group}");
            for w in ladder.windows(2) {
                assert!(dist_is(w[0][1], w[0][2], w[1][0], t), "group {group}: wall");
            }
        }
    }

    /// Toy grid with a fixed step (test only; the harness supplies the E6 grid).
    struct Toy(u32);

    impl ArcGrid for Toy {
        fn step(&self, _r: i64, _eps: i64) -> u32 {
            self.0
        }

        fn point(&self, r: i64, j: u32) -> (i64, i64) {
            let a = std::f64::consts::TAU * f64::from(j) / f64::from(ARC_GRID);
            ((r as f64 * a.cos()) as i64, (r as f64 * a.sin()) as i64)
        }
    }

    #[test]
    fn arcs_follow_the_shape_list() {
        let shapes = arc_shapes(&ARC_RADII_NM);
        assert_eq!(shapes.len(), 4 + 6 * ARC_RANGES.len());
        for c in concentric_arcs(&ARC_RADII_NM, 100, &Toy(16)) {
            assert!(simple_ccw(&pts(&c)));
        }
        let cs = concentric_arcs(&ARC_RADII_NM, 100, &Toy(256));
        assert_eq!(cs.len(), shapes.len());
        let c = (ARC_CENTRE.0, ARC_CENTRE.1);
        assert_eq!(
            pts(&cs[0]),
            vec![
                (c.0 + 100_000, c.1),
                (c.0, c.1 + 100_000),
                (c.0 - 100_000, c.1),
                (c.0, c.1 - 100_000)
            ]
        );
        // Sector (0.1 mm, 1 mm, 0..256): outer arc, then inner arc reversed.
        assert_eq!(
            pts(&cs[4]),
            vec![
                (c.0 + 1_000_000, c.1),
                (c.0, c.1 + 1_000_000),
                (c.0, c.1 + 100_000),
                (c.0 + 100_000, c.1)
            ]
        );
    }
}
