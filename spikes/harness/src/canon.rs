//! Canonical output hashes and exact areas (shared by S-A / S-B / S-C / S-D).
//!
//! Byte stream: every point as x then y, i64 little endian; 8 bytes 0xFF after
//! each contour and 8 bytes 0xFE after each shape (so that the grouping of
//! contours into shapes is part of the hash).

use i_overlay::i_shape::int::shape::{IntContour, IntShape, IntShapes};
use sha2::{Digest, Sha256};
use spike_corpus::sa::{LayerCorpus, Primitive};
use std::cmp::Ordering;

const CONTOUR_END: [u8; 8] = [0xFF; 8];
const SHAPE_END: [u8; 8] = [0xFE; 8];

fn write_shapes(h: &mut Sha256, s: &IntShapes<i64>) {
    for shape in s {
        for contour in shape {
            for p in contour {
                h.update(p.x.to_le_bytes());
                h.update(p.y.to_le_bytes());
            }
            h.update(CONTOUR_END);
        }
        h.update(SHAPE_END);
    }
}

/// SHA-256 of the output in its original order.
pub fn hash_ordered(s: &IntShapes<i64>) -> [u8; 32] {
    let mut h = Sha256::new();
    write_shapes(&mut h, s);
    h.finalize().into()
}

/// SHA-256 after canonical ordering: each contour starts at its smallest
/// (x, y) point with its direction kept, holes are sorted inside each shape
/// (the outer contour stays first), then shapes are sorted.
pub fn hash_sorted(s: &IntShapes<i64>) -> [u8; 32] {
    let mut shapes: IntShapes<i64> = s
        .iter()
        .map(|shape| {
            let mut contours: IntShape<i64> = shape.iter().map(|c| rotate_to_min(c)).collect();
            if contours.len() > 2 {
                contours[1..].sort_by(cmp_contour);
            }
            contours
        })
        .collect();
    shapes.sort_by(cmp_shape);
    hash_ordered(&shapes)
}

fn rotate_to_min(c: &IntContour<i64>) -> IntContour<i64> {
    let start = (0..c.len()).min_by_key(|&i| (c[i].x, c[i].y)).unwrap_or(0);
    c[start..].iter().chain(&c[..start]).copied().collect()
}

fn cmp_contour(a: &IntContour<i64>, b: &IntContour<i64>) -> Ordering {
    a.iter()
        .map(|p| (p.x, p.y))
        .cmp(b.iter().map(|p| (p.x, p.y)))
}

fn cmp_shape(a: &IntShape<i64>, b: &IntShape<i64>) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(x, y)| cmp_contour(x, y))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// Twice the signed area summed over all contours (shoelace, outer contours
/// counter-clockwise positive, holes negative); `None` on i128 overflow.
pub fn area_i128(s: &IntShapes<i64>) -> Option<i128> {
    let mut total: i128 = 0;
    for contour in s.iter().flatten() {
        let n = contour.len();
        for i in 0..n {
            let (a, b) = (contour[i], contour[(i + 1) % n]);
            let term = (a.x as i128 * b.y as i128).checked_sub(b.x as i128 * a.y as i128)?;
            total = total.checked_add(term)?;
        }
    }
    Some(total)
}

/// (number of shapes, number of holes).
pub fn counts(s: &IntShapes<i64>) -> (usize, usize) {
    (
        s.len(),
        s.iter().map(|shape| shape.len().saturating_sub(1)).sum(),
    )
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of a generated layer: positive primitives, a separator, then clear
/// primitives; each primitive is a tag byte followed by its i64 fields (LE).
pub fn hash_corpus(c: &LayerCorpus) -> [u8; 32] {
    let mut h = Sha256::new();
    for (list, end) in [(&c.positive, 0xA0u8), (&c.clear, 0xA1u8)] {
        for p in list {
            write_primitive(&mut h, p);
        }
        h.update([end]);
    }
    h.finalize().into()
}

fn write_primitive(h: &mut Sha256, p: &Primitive) {
    let mut put = |v: i64| h.update(v.to_le_bytes());
    match p {
        Primitive::Track { a, b, r } => {
            put(1);
            [a.x, a.y, b.x, b.y, *r].into_iter().for_each(&mut put);
        }
        Primitive::Circle { c, r } => {
            put(2);
            [c.x, c.y, *r].into_iter().for_each(&mut put);
        }
        Primitive::Annulus { c, r_out, r_in } => {
            put(3);
            [c.x, c.y, *r_out, *r_in].into_iter().for_each(&mut put);
        }
        Primitive::Region { pts } => {
            put(4);
            put(pts.len() as i64);
            pts.iter().for_each(|q| {
                put(q.x);
                put(q.y);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use i_overlay::i_float::int::point::IntPoint;
    use spike_corpus::sa::{generate, Family, NoEdges, Resolution, ORIGIN_OFFSET_NM};

    fn c(pts: &[(i64, i64)]) -> IntContour<i64> {
        pts.iter().map(|&(x, y)| IntPoint::new(x, y)).collect()
    }

    fn sample() -> IntShapes<i64> {
        let outer = c(&[(0, 0), (100, 0), (100, 100), (0, 100)]);
        let h1 = c(&[(10, 10), (10, 20), (20, 20), (20, 10)]);
        let h2 = c(&[(50, 50), (50, 60), (60, 60), (60, 50)]);
        let other = c(&[(200, 0), (210, 0), (210, 10)]);
        vec![vec![outer, h1, h2], vec![other]]
    }

    #[test]
    fn sorted_hash_ignores_order_and_start_but_ordered_hash_does_not() {
        let a = sample();
        let mut b = sample();
        b.swap(0, 1);
        b[1].swap(1, 2);
        b[1][0].rotate_left(2);
        b[1][2].rotate_left(1);
        b[0][0].rotate_left(1);
        assert_eq!(hash_sorted(&a), hash_sorted(&b));
        assert_ne!(hash_ordered(&a), hash_ordered(&b));
        let mut swapped_holes = sample();
        swapped_holes[0].swap(1, 2);
        assert_ne!(hash_ordered(&a), hash_ordered(&swapped_holes));
        assert_eq!(hash_sorted(&a), hash_sorted(&swapped_holes));
        // Direction is part of the canonical form.
        let mut reversed = sample();
        reversed[1][0].reverse();
        assert_ne!(hash_sorted(&a), hash_sorted(&reversed));
        // Grouping of contours into shapes is part of the hash.
        let mut regrouped = sample();
        let hole = regrouped[0].pop().unwrap();
        regrouped.push(vec![hole]);
        assert_ne!(hash_ordered(&a), hash_ordered(&regrouped));
    }

    #[test]
    fn area_is_twice_the_signed_area_and_overflow_is_none() {
        let square = vec![vec![c(&[(0, 0), (10, 0), (10, 10), (0, 10)])]];
        assert_eq!(area_i128(&square), Some(200));
        let with_hole = vec![vec![
            c(&[(0, 0), (10, 0), (10, 10), (0, 10)]),
            c(&[(2, 2), (2, 4), (4, 4), (4, 2)]),
        ]];
        assert_eq!(area_i128(&with_hole), Some(200 - 8));
        let m = i64::MAX;
        let huge = vec![vec![c(&[(-m, -m), (m, -m), (m, m), (-m, m)])]];
        assert_eq!(area_i128(&huge), None);
        assert_eq!(counts(&sample()), (2, 2));
    }

    #[test]
    fn corpus_hash_same_seed_same_hash_different_seed_differs() {
        for f in Family::ALL {
            let gen = |seed| {
                generate(
                    f,
                    5_000,
                    ORIGIN_OFFSET_NM,
                    Resolution::Nm1,
                    seed,
                    &NoEdgesButCount,
                )
            };
            assert_eq!(
                hash_corpus(&gen(f.seed())),
                hash_corpus(&gen(f.seed())),
                "{}",
                f.name()
            );
            assert_ne!(
                hash_corpus(&gen(f.seed())),
                hash_corpus(&gen(f.seed() + 1)),
                "{}",
                f.name()
            );
        }
        let empty = generate(
            Family::PaintedPour,
            0,
            ORIGIN_OFFSET_NM,
            Resolution::Nm1,
            1,
            &NoEdges,
        );
        assert_eq!(hex(&hash_corpus(&empty)).len(), 64);
    }

    /// 50 edges per primitive, so that the generators terminate quickly.
    struct NoEdgesButCount;

    impl spike_corpus::sa::EdgeModel for NoEdgesButCount {
        fn edges(&self, _p: &Primitive) -> usize {
            50
        }
    }
}
