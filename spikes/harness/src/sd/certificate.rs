//! Post-hoc certificates for one boolean output (TASK-002, G13). They use only
//! the input contours, the output and D (no reference), so they can run at
//! measure time. All distance tests are exact integer comparisons (no f64):
//! dist(p, ab) <= d  <=>  cross^2 <= d^2 |ab|^2 (256-bit products), or the
//! squared distance to the nearer end point.
//!
//! - C1 (one-sided): every output vertex lies within D of some input segment.
//!   G13: this check has counterexamples (a dropped contour leaves every
//!   remaining vertex on the input).
//! - C2 (two-sided): C1, and every input vertex lies within D of some output
//!   segment.
//! - C3 (exact-boundary, added candidate): every output edge lies within D of
//!   one maximal collinear run of input segments (both end points within D of
//!   the same run, hence the whole edge, by convexity), and every sample of
//!   the exact result boundary lies within D of some output segment. Samples
//!   are input vertices and input edge midpoints, taken from each incident
//!   edge; a sample is on the exact boundary when the two sides of its edge
//!   next to it have different fill under the boolean rule (NonZero winding
//!   per operand, decided exactly with symbolic perturbation).
//! - C4 (corners, added candidate): C3, and every output vertex lies within D
//!   of a corner candidate of the exact result: an input vertex on the exact
//!   boundary, or two input segments that cross properly (every corner of an
//!   exact boolean is one of the two; rounding moves it by at most D from
//!   both crossing segments).

use crate::trig::mul_wide;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use std::cmp::Ordering;

pub type Pt = (i64, i64);
pub type Seg = (Pt, Pt);

/// Closed polygon edges of `contours` (zero-length edges skipped).
pub fn contour_segments<'a>(contours: impl IntoIterator<Item = &'a IntContour<i64>>) -> Vec<Seg> {
    let mut out = Vec::new();
    for c in contours {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            if a != b {
                out.push(((a.x, a.y), (b.x, b.y)));
            }
        }
    }
    out
}

pub fn output_segments(output: &IntShapes<i64>) -> Vec<Seg> {
    contour_segments(output.iter().flatten())
}

fn diff(a: Pt, b: Pt) -> (i128, i128) {
    (a.0 as i128 - b.0 as i128, a.1 as i128 - b.1 as i128)
}

/// dist(p, segment s) <= d, exact. Coordinates up to 2^61 in magnitude.
pub fn within(p: Pt, s: Seg, d: i64) -> bool {
    debug_assert!(d >= 0);
    let (a, b) = s;
    let d2 = d as u128 * d as u128;
    let (ex, ey) = diff(b, a);
    let (wx, wy) = diff(p, a);
    let t = wx * ex + wy * ey;
    let len2 = ex * ex + ey * ey;
    if t <= 0 || len2 == 0 {
        return ((wx * wx + wy * wy) as u128) <= d2;
    }
    if t >= len2 {
        let (vx, vy) = diff(p, b);
        return ((vx * vx + vy * vy) as u128) <= d2;
    }
    let cross = (ex * wy - ey * wx).unsigned_abs();
    mul_wide(cross, cross) <= mul_wide(d2, len2 as u128)
}

/// floor(dist(p, s) * 1e6) for a pair with dist <= `cap` (checked by the
/// caller with [`within`]); test-scale coordinates (|coordinate| <= 2^52).
pub fn dist_micro(p: Pt, s: Seg, cap: i64) -> u64 {
    let (a, b) = s;
    let (ex, ey) = diff(b, a);
    let (wx, wy) = diff(p, a);
    let t = wx * ex + wy * ey;
    let len2 = ex * ex + ey * ey;
    let end = |(x, y): (i128, i128)| ((x * x + y * y) as u128 * 1_000_000_000_000).isqrt() as u64;
    if t <= 0 || len2 == 0 {
        return end((wx, wy));
    }
    if t >= len2 {
        return end(diff(p, b));
    }
    // Largest m with m^2 |ab|^2 <= cross^2 1e12.
    let c = (ex * wy - ey * wx).unsigned_abs() * 1_000_000;
    let target = mul_wide(c, c);
    let (mut lo, mut hi) = (0u128, cap as u128 * 1_000_000 + 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if mul_wide(mid * mid, len2 as u128) <= target {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo as u64
}

/// Uniform buckets over one axis; an item is listed in every bucket its
/// (widened) range touches.
struct Buckets {
    lo: i128,
    width: i128,
    lists: Vec<Vec<u32>>,
}

impl Buckets {
    fn new(ranges: &[(i128, i128)]) -> Self {
        let lo = ranges.iter().map(|r| r.0).min().unwrap_or(0);
        let hi = ranges.iter().map(|r| r.1).max().unwrap_or(0);
        let n = ranges.len().clamp(1, 4096) as i128;
        let width = (hi - lo + n).div_euclid(n).max(1);
        let mut lists = vec![Vec::new(); n as usize];
        for (i, r) in ranges.iter().enumerate() {
            for k in (r.0 - lo) / width..=(r.1 - lo) / width {
                lists[k as usize].push(i as u32);
            }
        }
        Self { lo, width, lists }
    }

    fn at(&self, v: i64) -> &[u32] {
        let k = (v as i128 - self.lo).div_euclid(self.width);
        if (0..self.lists.len() as i128).contains(&k) {
            &self.lists[k as usize]
        } else {
            &[]
        }
    }
}

/// Segments bucketed by x; queries with d <= `pad` see every segment within d.
pub struct SegIndex {
    segs: Vec<Seg>,
    buckets: Buckets,
    pad: i64,
}

impl SegIndex {
    pub fn new(segs: Vec<Seg>, pad: i64) -> Self {
        let ranges: Vec<(i128, i128)> = segs
            .iter()
            .map(|&((ax, _), (bx, _))| {
                (
                    ax.min(bx) as i128 - pad as i128,
                    ax.max(bx) as i128 + pad as i128,
                )
            })
            .collect();
        Self {
            buckets: Buckets::new(&ranges),
            segs,
            pad,
        }
    }

    /// Indices of the segments whose widened x range contains `x`.
    pub fn near(&self, x: i64) -> impl Iterator<Item = usize> + '_ {
        self.buckets.at(x).iter().map(|&i| i as usize)
    }

    pub fn seg(&self, i: usize) -> Seg {
        self.segs[i]
    }

    pub fn any_within(&self, p: Pt, d: i64) -> bool {
        debug_assert!(d <= self.pad);
        self.near(p.0).any(|i| within(p, self.segs[i], d))
    }
}

/// C1: every output vertex lies within `d_units` of some input segment.
pub fn c1_one_sided(input: &[IntContour<i64>], output: &IntShapes<i64>, d_units: i64) -> bool {
    let index = SegIndex::new(contour_segments(input), d_units);
    output
        .iter()
        .flatten()
        .flatten()
        .all(|p| index.any_within((p.x, p.y), d_units))
}

/// C2: C1, and every input vertex lies within `d_units` of some output segment.
pub fn c2_two_sided(input: &[IntContour<i64>], output: &IntShapes<i64>, d_units: i64) -> bool {
    if !c1_one_sided(input, output, d_units) {
        return false;
    }
    let index = SegIndex::new(output_segments(output), d_units);
    input
        .iter()
        .flatten()
        .all(|p| index.any_within((p.x, p.y), d_units))
}

/// C3: output edges within `d_units` of one collinear input run, and exact
/// boundary samples of the input within `d_units` of the output (see the
/// module documentation). Coordinates are doubled so that midpoints are
/// integer.
pub fn c3_boundary(
    subject: &[IntContour<i64>],
    clip: &[IntContour<i64>],
    rule: OverlayRule,
    output: &IntShapes<i64>,
    d_units: i64,
) -> bool {
    let dd = 2 * d_units;
    let twice = |(a, b): Seg| ((2 * a.0, 2 * a.1), (2 * b.0, 2 * b.1));
    let input = contour_segments(subject.iter().chain(clip));
    let runs = SegIndex::new(collinear_runs(&input).into_iter().map(twice).collect(), dd);
    let out_segs: Vec<Seg> = output_segments(output).into_iter().map(twice).collect();
    for &(a, b) in &out_segs {
        let mut near = runs.near(a.0).map(|i| runs.seg(i));
        if !near.any(|s| within(a, s, dd) && within(b, s, dd)) {
            return false;
        }
    }
    let out_index = SegIndex::new(out_segs, dd);
    let operands = Operands::new(subject, clip);
    for &(a, b) in &operands.edges {
        let e = (b.0 - a.0, b.1 - a.1);
        let back = (-e.0, -e.1);
        let mid = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
        for (q, v) in [(a, e), (b, back), (mid, e)] {
            if operands.on_boundary(q, v, rule) && !out_index.any_within(q, dd) {
                return false;
            }
        }
    }
    true
}

/// C4: C3, and every output vertex lies within `d_units` of an input vertex
/// on the exact boundary or of two input segments that cross properly.
pub fn c4_corners(
    subject: &[IntContour<i64>],
    clip: &[IntContour<i64>],
    rule: OverlayRule,
    output: &IntShapes<i64>,
    d_units: i64,
) -> bool {
    c3_boundary(subject, clip, rule, output, d_units)
        && corners_near(subject, clip, rule, output, d_units)
}

fn corners_near(
    subject: &[IntContour<i64>],
    clip: &[IntContour<i64>],
    rule: OverlayRule,
    output: &IntShapes<i64>,
    d_units: i64,
) -> bool {
    let dd = 2 * d_units;
    let operands = Operands::new(subject, clip);
    let mut corners = Vec::new();
    for c in subject.iter().chain(clip) {
        let n = c.len();
        for i in 0..n {
            let (z, a, b) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
            let q = (2 * a.x, 2 * a.y);
            let ahead = (2 * (b.x - a.x), 2 * (b.y - a.y));
            let back = (2 * (z.x - a.x), 2 * (z.y - a.y));
            let on = |v: Pt| v != (0, 0) && operands.on_boundary(q, v, rule);
            if on(ahead) || on(back) {
                corners.push((q, q));
            }
        }
    }
    let corners = SegIndex::new(corners, dd);
    let segs = SegIndex::new(operands.edges.clone(), dd);
    output.iter().flatten().flatten().all(|p| {
        let v = (2 * p.x, 2 * p.y);
        if corners.any_within(v, dd) {
            return true;
        }
        let near: Vec<Seg> = segs
            .near(v.0)
            .map(|i| segs.seg(i))
            .filter(|&s| within(v, s, dd))
            .collect();
        near.iter()
            .enumerate()
            .any(|(i, &e)| near[i + 1..].iter().any(|&f| crosses(e, f)))
    })
}

fn side(a: Pt, b: Pt, p: Pt) -> i128 {
    let (ex, ey) = diff(b, a);
    let (wx, wy) = diff(p, a);
    (ex * wy - ey * wx).signum()
}

/// The interiors of e and f cross at a single point (no shared end point,
/// no collinear overlap).
fn crosses(e: Seg, f: Seg) -> bool {
    side(e.0, e.1, f.0) * side(e.0, e.1, f.1) < 0 && side(f.0, f.1, e.0) * side(f.0, f.1, e.1) < 0
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Maximal runs of collinear, overlapping or touching segments.
pub fn collinear_runs(segs: &[Seg]) -> Vec<Seg> {
    type Run = ((i64, i64, i128), i128, Pt, i128, Pt);
    let mut items: Vec<Run> = segs
        .iter()
        .map(|&(a, b)| {
            let (mut dx, mut dy) = (b.0 - a.0, b.1 - a.1);
            let g = gcd(dx.unsigned_abs(), dy.unsigned_abs()) as i64;
            (dx, dy) = (dx / g, dy / g);
            if dx < 0 || (dx == 0 && dy < 0) {
                (dx, dy) = (-dx, -dy);
            }
            let line = dx as i128 * a.1 as i128 - dy as i128 * a.0 as i128;
            let t = |p: Pt| dx as i128 * p.0 as i128 + dy as i128 * p.1 as i128;
            let (ta, tb) = (t(a), t(b));
            if ta <= tb {
                ((dx, dy, line), ta, a, tb, b)
            } else {
                ((dx, dy, line), tb, b, ta, a)
            }
        })
        .collect();
    items.sort_by_key(|x| (x.0, x.1));
    let mut runs: Vec<Run> = Vec::new();
    for it in items {
        if let Some(last) = runs.last_mut() {
            if last.0 == it.0 && it.1 <= last.3 {
                if it.3 > last.3 {
                    (last.3, last.4) = (it.3, it.4);
                }
                continue;
            }
        }
        runs.push(it);
    }
    runs.into_iter().map(|r| (r.2, r.4)).collect()
}

/// Doubled input edges of both operands with a y-bucket index, for exact
/// NonZero winding numbers at symbolically perturbed points.
struct Operands {
    edges: Vec<Seg>,
    subject: Vec<bool>,
    buckets: Buckets,
}

impl Operands {
    fn new(subject: &[IntContour<i64>], clip: &[IntContour<i64>]) -> Self {
        let mut edges = Vec::new();
        let mut is_subject = Vec::new();
        for (list, flag) in [(subject, true), (clip, false)] {
            for (a, b) in contour_segments(list) {
                edges.push(((2 * a.0, 2 * a.1), (2 * b.0, 2 * b.1)));
                is_subject.push(flag);
            }
        }
        let ranges: Vec<(i128, i128)> = edges
            .iter()
            .map(|&(a, b)| (a.1.min(b.1) as i128, a.1.max(b.1) as i128))
            .collect();
        Self {
            buckets: Buckets::new(&ranges),
            edges,
            subject: is_subject,
        }
    }

    /// Result fill at q + eps u + eps^2 w (eps -> 0+); u and w independent.
    fn fill(&self, q: Pt, u: Pt, w: Pt, rule: OverlayRule) -> bool {
        let (mut ws, mut wc) = (0i64, 0i64);
        for &i in self.buckets.at(q.1) {
            let (a, b) = self.edges[i as usize];
            let (ab, bb) = (below(a.1, q, u, w), below(b.1, q, u, w));
            if ab == bb {
                continue;
            }
            let side = orient(a, b, q, u, w);
            let delta = match (ab, side) {
                (true, Ordering::Greater) => 1,
                (false, Ordering::Less) => -1,
                _ => 0,
            };
            if self.subject[i as usize] {
                ws += delta;
            } else {
                wc += delta;
            }
        }
        apply(rule, ws != 0, wc != 0)
    }

    /// q lies on the edge with tangent v (pointing into the edge from q): the
    /// fills just left and just right of the edge next to q differ.
    fn on_boundary(&self, q: Pt, v: Pt, rule: OverlayRule) -> bool {
        let n = (-v.1, v.0);
        self.fill(q, v, n, rule) != self.fill(q, v, (-n.0, -n.1), rule)
    }
}

/// y < (q + eps u + eps^2 w).y
fn below(y: i64, q: Pt, u: Pt, w: Pt) -> bool {
    match y.cmp(&q.1) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => u.1 > 0 || (u.1 == 0 && w.1 > 0),
    }
}

/// Side of p = q + eps u + eps^2 w relative to the directed line a -> b.
fn orient(a: Pt, b: Pt, q: Pt, u: Pt, w: Pt) -> Ordering {
    let (ex, ey) = diff(b, a);
    let cross = |(x, y): (i128, i128)| ex * y - ey * x;
    let terms = [
        cross(diff(q, a)),
        cross((u.0 as i128, u.1 as i128)),
        cross((w.0 as i128, w.1 as i128)),
    ];
    terms
        .iter()
        .map(|t| t.cmp(&0))
        .find(|o| o.is_ne())
        .unwrap_or(Ordering::Equal)
}

fn apply(rule: OverlayRule, s: bool, c: bool) -> bool {
    match rule {
        OverlayRule::Subject => s,
        OverlayRule::Clip => c,
        OverlayRule::Intersect => s && c,
        OverlayRule::Union => s || c,
        OverlayRule::Difference => s && !c,
        OverlayRule::InverseDifference => c && !s,
        OverlayRule::Xor => s != c,
    }
}

/// Every vertex and edge midpoint of `a` lies within `tol` of a segment of
/// `b`, and vice versa (both in the same units; |coordinate| <= 2^60).
pub fn two_sided_within(a: &[Seg], b: &[Seg], tol: i64) -> bool {
    let twice = |s: &[Seg]| -> Vec<Seg> {
        s.iter()
            .map(|&(p, q)| ((2 * p.0, 2 * p.1), (2 * q.0, 2 * q.1)))
            .collect()
    };
    let samples = |s: &[Seg]| -> Vec<Pt> {
        s.iter()
            .flat_map(|&(p, q)| [(2 * p.0, 2 * p.1), (p.0 + q.0, p.1 + q.1)])
            .collect()
    };
    let (ia, ib) = (
        SegIndex::new(twice(a), 2 * tol),
        SegIndex::new(twice(b), 2 * tol),
    );
    samples(a).into_iter().all(|q| ib.any_within(q, 2 * tol))
        && samples(b).into_iter().all(|q| ia.any_within(q, 2 * tol))
}

/// Smallest positive distance (floor, units x 1e6) from an input vertex to an
/// input segment not incident to it, when below `cap` units.
pub fn near_miss_micro(input: &[IntContour<i64>], cap: i64) -> Option<u64> {
    let mut segs = Vec::new();
    let mut owner = Vec::new();
    for (ci, c) in input.iter().enumerate() {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            if a != b {
                segs.push(((a.x, a.y), (b.x, b.y)));
                owner.push((ci, i));
            }
        }
    }
    let index = SegIndex::new(segs, cap);
    let mut best: Option<u64> = None;
    for (ci, c) in input.iter().enumerate() {
        let n = c.len();
        for (vi, v) in c.iter().enumerate() {
            let p = (v.x, v.y);
            for k in index.near(p.0) {
                let (oc, os) = owner[k];
                if oc == ci && (os == vi || (os + 1) % n == vi) {
                    continue;
                }
                let s = index.seg(k);
                if within(p, s, cap) && !within(p, s, 0) {
                    let m = dist_micro(p, s, cap);
                    best = Some(best.map_or(m, |b| b.min(m)));
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use i_overlay::i_float::int::point::IntPoint;

    fn c(pts: &[(i64, i64)]) -> IntContour<i64> {
        pts.iter().map(|&(x, y)| IntPoint::new(x, y)).collect()
    }

    fn square(x: i64, y: i64, d: i64) -> IntContour<i64> {
        c(&[(x, y), (x + d, y), (x + d, y + d), (x, y + d)])
    }

    #[test]
    fn within_is_exact() {
        let s = ((0, 0), (3, 4));
        // (4, -3) is exactly 5 from the end point (0, 0) direction-wise: the
        // foot lies before a, so the distance is |p - a| = 5.
        assert!(within((4, -3), s, 5));
        assert!(!within((4, -3), s, 4));
        // Perpendicular foot inside: p = (3, 4) + (8, -6) -> distance 10.
        assert!(within((11, -2), ((0, 0), (6, 8)), 10));
        assert!(!within((11, -2), ((0, 0), (6, 8)), 9));
        // Large coordinates: 2^60 offsets, distance 1.
        let big = 1i64 << 60;
        assert!(within((big, big + 1), ((big - 7, big), (big + 9, big)), 1));
        assert!(!within((big, big + 2), ((big - 7, big), (big + 9, big)), 1));
        assert_eq!(dist_micro((0, 1), ((-5, 0), (5, 0)), 4), 1_000_000);
        assert_eq!(dist_micro((1, 1), ((0, 0), (0, 0)), 4), 1_414_213);
        // Distance from (0, 1) to the line through (0, 0) and (3, 4): 3/5.
        assert_eq!(dist_micro((0, 1), ((0, 0), (300, 400)), 4), 600_000);
    }

    /// Unit test of the task: a vertex moved outwards by D + 1 makes C1 and
    /// C2 fail; the untouched output passes.
    #[test]
    fn vertex_moved_out_by_d_plus_one_fails_c1_and_c2() {
        let d = 2;
        let input = vec![square(0, 0, 100)];
        let good: IntShapes<i64> = vec![vec![square(0, 0, 100)]];
        assert!(c1_one_sided(&input, &good, d));
        assert!(c2_two_sided(&input, &good, d));
        assert!(c3_boundary(&input, &[], OverlayRule::Union, &good, d));
        let mut bad = good.clone();
        bad[0][0][2] = IntPoint::new(100 + d + 1, 100);
        assert!(!c1_one_sided(&input, &bad, d));
        assert!(!c2_two_sided(&input, &bad, d));
        assert!(!c3_boundary(&input, &[], OverlayRule::Union, &bad, d));
        // Exactly D away is still accepted.
        let mut edge = good.clone();
        edge[0][0][2] = IntPoint::new(100 + d, 100);
        assert!(c1_one_sided(&input, &edge, d));
        assert!(c2_two_sided(&input, &edge, d));
    }

    /// G13: dropping a whole contour passes the one-sided check.
    #[test]
    fn dropped_contour_passes_c1_but_not_c2_or_c3() {
        let (a, b) = (square(0, 0, 10), square(100, 0, 10));
        let full: IntShapes<i64> = vec![vec![a.clone()], vec![b.clone()]];
        let dropped: IntShapes<i64> = vec![vec![a.clone()]];
        let input = vec![a.clone(), b.clone()];
        assert!(c3_boundary(
            std::slice::from_ref(&a),
            std::slice::from_ref(&b),
            OverlayRule::Union,
            &full,
            0
        ));
        assert!(c1_one_sided(&input, &dropped, 0));
        assert!(!c2_two_sided(&input, &dropped, 0));
        assert!(!c3_boundary(&[a], &[b], OverlayRule::Union, &dropped, 0));
    }

    /// Interior input vertices are not on the result boundary: C2 rejects a
    /// correct union, C3 accepts it, also with a collinear shared edge.
    #[test]
    fn c3_only_samples_the_exact_boundary() {
        let (a, b) = (square(0, 0, 10), square(5, 5, 10));
        let union: IntShapes<i64> = vec![vec![c(&[
            (0, 0),
            (10, 0),
            (10, 5),
            (15, 5),
            (15, 15),
            (5, 15),
            (5, 10),
            (0, 10),
        ])]];
        let input = vec![a.clone(), b.clone()];
        assert!(c1_one_sided(&input, &union, 0));
        assert!(!c2_two_sided(&input, &union, 0));
        assert!(c3_boundary(
            std::slice::from_ref(&a),
            std::slice::from_ref(&b),
            OverlayRule::Union,
            &union,
            0
        ));
        // Two squares sharing the edge x = 10: the shared edge is interior.
        let (l, r) = (square(0, 0, 10), square(10, 0, 10));
        let merged: IntShapes<i64> = vec![vec![c(&[(0, 0), (20, 0), (20, 10), (0, 10)])]];
        assert!(c3_boundary(
            std::slice::from_ref(&l),
            std::slice::from_ref(&r),
            OverlayRule::Union,
            &merged,
            0
        ));
        // Difference keeps the shared edge as boundary of the left square.
        let left: IntShapes<i64> = vec![vec![l.clone()]];
        assert!(c3_boundary(
            std::slice::from_ref(&l),
            std::slice::from_ref(&r),
            OverlayRule::Difference,
            &left,
            0
        ));
        let empty: IntShapes<i64> = Vec::new();
        assert!(!c3_boundary(&[l], &[r], OverlayRule::Difference, &empty, 0));
    }

    /// A thin island (height 1 = D) stretched by 2 units along its axis stays
    /// within D of the input lines (C1 and C3 pass) but its new corner is
    /// near no exact corner candidate (C4 fails).
    #[test]
    fn c4_rejects_a_corner_moved_along_a_thin_island() {
        let p = vec![c(&[(0, 0), (100, 0), (100, 50), (0, 50)])];
        let arch = vec![c(&[
            (30, -5),
            (40, -5),
            (40, 1),
            (60, 1),
            (60, -5),
            (70, -5),
            (70, 20),
            (30, 20),
        ])];
        let main = c(&[
            (0, 0),
            (30, 0),
            (30, 20),
            (70, 20),
            (70, 0),
            (100, 0),
            (100, 50),
            (0, 50),
        ]);
        let exact: IntShapes<i64> = vec![
            vec![main.clone()],
            vec![c(&[(40, 0), (60, 0), (60, 1), (40, 1)])],
        ];
        let input: Vec<IntContour<i64>> = p.iter().chain(&arch).cloned().collect();
        let d = 1;
        assert!(c1_one_sided(&input, &exact, d));
        assert!(c3_boundary(&p, &arch, OverlayRule::Difference, &exact, d));
        assert!(c4_corners(&p, &arch, OverlayRule::Difference, &exact, d));
        let stretched: IntShapes<i64> =
            vec![vec![main], vec![c(&[(40, 0), (60, 0), (60, 1), (38, 1)])]];
        assert!(c1_one_sided(&input, &stretched, d));
        assert!(c3_boundary(
            &p,
            &arch,
            OverlayRule::Difference,
            &stretched,
            d
        ));
        assert!(!c4_corners(
            &p,
            &arch,
            OverlayRule::Difference,
            &stretched,
            d
        ));
        assert!(crosses(((0, 0), (10, 0)), ((5, -1), (5, 1))));
        assert!(!crosses(((0, 0), (10, 0)), ((5, 0), (5, 1))));
        assert!(!crosses(((0, 0), (10, 0)), ((2, 0), (12, 0))));
    }

    #[test]
    fn collinear_runs_merge_touching_segments_only() {
        let runs = collinear_runs(&[
            ((0, 0), (4, 0)),
            ((4, 0), (9, 0)),
            ((12, 0), (10, 0)),
            ((0, 1), (3, 1)),
        ]);
        assert_eq!(
            runs,
            vec![((0, 0), (9, 0)), ((10, 0), (12, 0)), ((0, 1), (3, 1))]
        );
    }

    #[test]
    fn two_sided_within_and_near_miss() {
        let a = contour_segments(&[square(0, 0, 100)]);
        let b = contour_segments(&[square(0, 0, 101)]);
        // (101, 101) is sqrt(2) from the corner (100, 100).
        assert!(two_sided_within(&a, &b, 2));
        assert!(!two_sided_within(&a, &b, 1));
        assert!(!two_sided_within(&a, &[], 5));
        let strip = vec![
            square(0, 0, 100),
            c(&[(10, 103), (90, 103), (90, 110), (10, 110)]),
        ];
        assert_eq!(near_miss_micro(&strip, 8), Some(3_000_000));
        assert_eq!(near_miss_micro(&strip, 2), None);
    }
}
