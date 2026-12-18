//! Fixed engine configuration: i64 coordinates, explicit single-thread Solver,
//! `Overlay::new_custom` + `add_contour` + `overlay(rule, NonZero)` only.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{IntOverlayOptions, Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::{Precision, Solver, Strategy};
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};

pub fn solver_single(precision: Precision) -> Solver {
    Solver {
        strategy: Strategy::Auto,
        precision,
        multithreading: None,
    }
}

pub fn boolean(
    subj: &[IntContour<i64>],
    clip: &[IntContour<i64>],
    rule: OverlayRule,
    solver: Solver,
) -> IntShapes<i64> {
    let capacity = subj.iter().chain(clip).map(Vec::len).sum();
    let mut overlay = Overlay::<i64>::new_custom(capacity, IntOverlayOptions::default(), solver);
    for c in subj {
        overlay.add_contour(c, ShapeType::Subject);
    }
    for c in clip {
        overlay.add_contour(c, ShapeType::Clip);
    }
    overlay.overlay(rule, FillRule::NonZero)
}

#[cfg(test)]
mod tests {
    #[test]
    fn solver_single_is_single_threaded() {
        use super::*;
        let s = solver_single(Precision::HIGH);
        assert!(s.multithreading.is_none());
        assert_eq!(s.precision, Precision::HIGH);
    }

    #[test]
    fn union_and_difference_of_squares() {
        use super::*;
        use i_overlay::i_float::int::point::IntPoint;
        let square = |x: i64, y: i64, d: i64| -> IntContour<i64> {
            vec![
                IntPoint::new(x, y),
                IntPoint::new(x + d, y),
                IntPoint::new(x + d, y + d),
                IntPoint::new(x, y + d),
            ]
        };
        let solver = solver_single(Precision::HIGH);
        let u = boolean(
            &[square(0, 0, 10), square(5, 0, 10)],
            &[],
            OverlayRule::Union,
            solver,
        );
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].len(), 1);
        let d = boolean(
            &[square(0, 0, 10)],
            &[square(2, 2, 4)],
            OverlayRule::Difference,
            solver,
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].len(), 2);
    }
}
