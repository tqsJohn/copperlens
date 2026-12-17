//! Injected counterexamples (TASK-002): three mutations of a clean boolean
//! output, each a deterministic function of (output, D, seed). The caller
//! keeps a mutation only when it is a real defect (it fails the reference
//! oracle), so every kept mutation belongs to the counterexample set.

use super::certificate::{contour_segments, within, Pt};
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use spike_corpus::prng::SplitMix64;

/// Mean width bound (units) of a contour that `drop_thin_strip` may remove:
/// |2A| <= THIN_WIDTH * perimeter.
pub const THIN_WIDTH: u128 = 4;
/// Largest gap (units) between two holes that `merge_holes` may merge.
pub const MERGE_GAP: i64 = 8;

/// Moves one random output vertex along the normal of its incoming edge (to
/// a random side) by s in [D + 1, max(D + 1, 4 D)] units; both components are
/// rounded away from zero, so the move along the normal is at least s.
pub fn shift_vertex(
    output: &IntShapes<i64>,
    d_units: i64,
    seed: u64,
) -> Option<(IntShapes<i64>, String)> {
    let mut rng = SplitMix64::new(seed);
    let total: usize = output.iter().flatten().map(Vec::len).sum();
    if total == 0 {
        return None;
    }
    let mut k = rng.index(total);
    let s = rng.range_i64(d_units + 1, (4 * d_units).max(d_units + 1));
    let left = rng.chance(50);
    let (mut si, mut ci) = (0, 0);
    'find: for (i, shape) in output.iter().enumerate() {
        for (j, contour) in shape.iter().enumerate() {
            if k < contour.len() {
                (si, ci) = (i, j);
                break 'find;
            }
            k -= contour.len();
        }
    }
    let contour = &output[si][ci];
    let n = contour.len();
    let (prev, v) = (contour[(k + n - 1) % n], contour[k]);
    let (ex, ey) = (v.x - prev.x, v.y - prev.y);
    let len2 = ex as i128 * ex as i128 + ey as i128 * ey as i128;
    if len2 == 0 {
        return None;
    }
    let (nx, ny) = if left { (-ey, ex) } else { (ey, -ex) };
    let away = |c: i64| -> i64 {
        let m = ceil_scaled(s, c.unsigned_abs(), len2 as u128);
        if c < 0 {
            -m
        } else {
            m
        }
    };
    let (dx, dy) = (away(nx), away(ny));
    let mut out = output.clone();
    out[si][ci][k] = IntPoint::new(v.x + dx, v.y + dy);
    let side = if left { "left" } else { "right" };
    Some((
        out,
        format!("shape {si} contour {ci} vertex {k}: s={s} {side} shift=({dx},{dy})"),
    ))
}

/// ceil(s c / sqrt(len2)) for 0 <= c <= sqrt(len2): the smallest m with
/// m^2 len2 >= s^2 c^2.
fn ceil_scaled(s: i64, c: u64, len2: u128) -> i64 {
    let target = (s as u128 * s as u128) * (c as u128 * c as u128);
    let mut m = (target / len2).isqrt();
    while m * m * len2 < target {
        m += 1;
    }
    m as i64
}

fn area2(c: &IntContour<i64>) -> i128 {
    let Some(o) = c.first() else { return 0 };
    let n = c.len();
    (0..n)
        .map(|i| {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let (ax, ay) = ((a.x - o.x) as i128, (a.y - o.y) as i128);
            let (bx, by) = ((b.x - o.x) as i128, (b.y - o.y) as i128);
            ax * by - ay * bx
        })
        .sum()
}

fn perimeter_ceil(c: &IntContour<i64>) -> u128 {
    contour_segments([c])
        .iter()
        .map(|&(a, b)| {
            let (dx, dy) = ((b.0 - a.0) as i128, (b.1 - a.1) as i128);
            let l2 = (dx * dx + dy * dy) as u128;
            let r = l2.isqrt();
            if r * r == l2 {
                r
            } else {
                r + 1
            }
        })
        .sum()
}

/// Mean width |2A| / perimeter <= THIN_WIDTH units.
pub fn is_thin(c: &IntContour<i64>) -> bool {
    area2(c).unsigned_abs() <= THIN_WIDTH * perimeter_ceil(c)
}

/// Removes one random thin contour; an outer contour takes its shape (and
/// holes) with it.
pub fn drop_thin_strip(output: &IntShapes<i64>, seed: u64) -> Option<(IntShapes<i64>, String)> {
    let cands: Vec<(usize, usize)> = output
        .iter()
        .enumerate()
        .flat_map(|(si, shape)| {
            shape
                .iter()
                .enumerate()
                .filter(|(_, c)| is_thin(c))
                .map(move |(ci, _)| (si, ci))
        })
        .collect();
    if cands.is_empty() {
        return None;
    }
    let mut rng = SplitMix64::new(seed);
    let (si, ci) = cands[rng.index(cands.len())];
    let mut out = output.clone();
    let what = if ci == 0 {
        out.remove(si);
        "shape"
    } else {
        out[si].remove(ci);
        "hole"
    };
    Some((
        out,
        format!(
            "{what}: shape {si} contour {ci} ({} thin contours)",
            cands.len()
        ),
    ))
}

/// Replaces two holes of one shape that are at most MERGE_GAP units apart by
/// their convex hull (one clockwise hole), when the hull neither contains nor
/// crosses any other contour of the shape.
pub fn merge_holes(output: &IntShapes<i64>, seed: u64) -> Option<(IntShapes<i64>, String)> {
    let mut cands = Vec::new();
    for (si, shape) in output.iter().enumerate() {
        for i in 1..shape.len() {
            for j in i + 1..shape.len() {
                if close(&shape[i], &shape[j]) {
                    cands.push((si, i, j));
                }
            }
        }
    }
    let mut rng = SplitMix64::new(seed);
    for k in 0..cands.len() {
        let j = k + rng.index(cands.len() - k);
        cands.swap(k, j);
    }
    for &(si, i, j) in &cands {
        let shape = &output[si];
        let hull = convex_hull(
            shape[i]
                .iter()
                .chain(&shape[j])
                .map(|p| (p.x, p.y))
                .collect(),
        );
        if hull.len() < 3 || !clear(&hull, shape, i, j) {
            continue;
        }
        let mut out = output.clone();
        out[si][i] = hull
            .iter()
            .rev()
            .map(|&(x, y)| IntPoint::new(x, y))
            .collect();
        out[si].remove(j);
        return Some((
            out,
            format!(
                "shape {si} holes {i}+{j} -> hull of {} vertices ({} candidate pairs)",
                hull.len(),
                cands.len()
            ),
        ));
    }
    None
}

fn close(a: &IntContour<i64>, b: &IntContour<i64>) -> bool {
    let (sa, sb) = (contour_segments([a]), contour_segments([b]));
    a.iter()
        .any(|p| sb.iter().any(|&s| within((p.x, p.y), s, MERGE_GAP)))
        || b.iter()
            .any(|p| sa.iter().any(|&s| within((p.x, p.y), s, MERGE_GAP)))
}

fn cross3(o: Pt, a: Pt, b: Pt) -> i128 {
    let (ax, ay) = (a.0 as i128 - o.0 as i128, a.1 as i128 - o.1 as i128);
    let (bx, by) = (b.0 as i128 - o.0 as i128, b.1 as i128 - o.1 as i128);
    ax * by - ay * bx
}

/// Counter-clockwise convex hull without collinear vertices (monotone chain).
fn convex_hull(mut pts: Vec<Pt>) -> Vec<Pt> {
    pts.sort_unstable();
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut hull: Vec<Pt> = Vec::with_capacity(2 * pts.len());
    for pass in 0..2 {
        let start = hull.len();
        let iter: Box<dyn Iterator<Item = &Pt>> = if pass == 0 {
            Box::new(pts.iter())
        } else {
            Box::new(pts.iter().rev())
        };
        for &p in iter {
            while hull.len() >= start + 2
                && cross3(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

fn seg_touch(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let (o1, o2) = (cross3(a, b, c).signum(), cross3(a, b, d).signum());
    let (o3, o4) = (cross3(c, d, a).signum(), cross3(c, d, b).signum());
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    let on = |p: Pt, q: Pt, r: Pt| {
        q.0 >= p.0.min(r.0) && q.0 <= p.0.max(r.0) && q.1 >= p.1.min(r.1) && q.1 <= p.1.max(r.1)
    };
    (o1 == 0 && on(a, c, b))
        || (o2 == 0 && on(a, d, b))
        || (o3 == 0 && on(c, a, d))
        || (o4 == 0 && on(c, b, d))
}

/// No vertex of another contour of `shape` lies in the (closed) hull and no
/// edge of another contour touches a hull edge.
fn clear(hull: &[Pt], shape: &[IntContour<i64>], i: usize, j: usize) -> bool {
    let n = hull.len();
    let inside = |p: Pt| (0..n).all(|t| cross3(hull[t], hull[(t + 1) % n], p) >= 0);
    for (k, c) in shape.iter().enumerate() {
        if k == i || k == j {
            continue;
        }
        if c.iter().any(|p| inside((p.x, p.y))) {
            return false;
        }
        for (a, b) in contour_segments([c]) {
            if (0..n).any(|t| seg_touch(a, b, hull[t], hull[(t + 1) % n])) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(pts: &[(i64, i64)]) -> IntContour<i64> {
        pts.iter().map(|&(x, y)| IntPoint::new(x, y)).collect()
    }

    /// Outer square with two clockwise holes 2 units apart and one far hole,
    /// plus a thin separate strip.
    fn sample() -> IntShapes<i64> {
        vec![
            vec![
                c(&[(0, 0), (1000, 0), (1000, 1000), (0, 1000)]),
                c(&[(100, 100), (100, 300), (300, 300), (300, 100)]),
                c(&[(302, 100), (302, 300), (500, 300), (500, 100)]),
                c(&[(700, 700), (700, 800), (800, 800), (800, 700)]),
            ],
            vec![c(&[(2000, 0), (2600, 0), (2600, 3), (2000, 3)])],
        ]
    }

    #[test]
    fn same_seed_same_injection() {
        let s = sample();
        for seed in 0..20 {
            assert_eq!(shift_vertex(&s, 2, seed), shift_vertex(&s, 2, seed));
            assert_eq!(drop_thin_strip(&s, seed), drop_thin_strip(&s, seed));
            assert_eq!(merge_holes(&s, seed), merge_holes(&s, seed));
        }
        let shifted: Vec<_> = (0..20).map(|seed| shift_vertex(&s, 2, seed)).collect();
        assert!(shifted.windows(2).any(|w| w[0] != w[1]));
    }

    #[test]
    fn shift_moves_a_vertex_at_least_d_plus_one_off_its_edge() {
        let s = sample();
        for d in [0, 1, 2, 5] {
            for seed in 0..200 {
                let (out, _) = shift_vertex(&s, d, seed).unwrap();
                let mut moved = Vec::new();
                for (si, shape) in s.iter().enumerate() {
                    for (ci, contour) in shape.iter().enumerate() {
                        for (k, p) in contour.iter().enumerate() {
                            if out[si][ci][k] != *p {
                                moved.push((si, ci, k));
                            }
                        }
                    }
                }
                assert_eq!(moved.len(), 1, "d {d} seed {seed}");
                let (si, ci, k) = moved[0];
                let contour = &s[si][ci];
                let n = contour.len();
                let (prev, v) = (contour[(k + n - 1) % n], contour[k]);
                let q = out[si][ci][k];
                let (ex, ey) = ((v.x - prev.x) as i128, (v.y - prev.y) as i128);
                let cross = ex * (q.y - v.y) as i128 - ey * (q.x - v.x) as i128;
                let s_max = (4 * d).max(d + 1) as i128;
                // |cross| / |e| is the move along the normal: >= D + 1, and the
                // rounding adds less than one unit per component.
                assert!(cross * cross >= (d as i128 + 1).pow(2) * (ex * ex + ey * ey));
                assert!(cross * cross <= (s_max + 2).pow(2) * (ex * ex + ey * ey));
            }
        }
    }

    #[test]
    fn drop_removes_only_thin_contours() {
        let s = sample();
        assert!(!is_thin(&s[0][0]) && !is_thin(&s[0][1]) && is_thin(&s[1][0]));
        let (out, _) = drop_thin_strip(&s, 7).unwrap();
        assert_eq!(out, vec![s[0].clone()]);
        let fat: IntShapes<i64> = vec![vec![s[0][0].clone()]];
        assert_eq!(drop_thin_strip(&fat, 7), None);
    }

    #[test]
    fn merge_replaces_two_close_holes_by_their_hull() {
        let s = sample();
        let (out, _) = merge_holes(&s, 3).unwrap();
        assert_eq!(out[0].len(), 3);
        assert_eq!(
            out[0][1],
            c(&[(100, 300), (500, 300), (500, 100), (100, 100)])
        );
        assert_eq!(out[0][2], s[0][3]);
        // A third hole in the hull (above the lower hole, next to the taller
        // one) blocks the merge.
        let mut blocked = s.clone();
        blocked[0][2] = c(&[(302, 100), (302, 600), (500, 600), (500, 100)]);
        blocked[0][3] = c(&[(150, 320), (150, 340), (170, 340), (170, 320)]);
        assert_eq!(merge_holes(&blocked, 3), None);
    }
}
