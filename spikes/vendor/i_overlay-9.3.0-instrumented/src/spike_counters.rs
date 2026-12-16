//! Spike-only instrumentation, compiled only with the `spike-instrument` feature.
//! Not part of upstream i_overlay 9.3.0; see NOTICE in the crate root.
//!
//! Records, per thread and between [`reset`] and [`take`]:
//! - split-loop iterations of the list / tree / fragment split solvers
//!   (`repair_rounds` = iterations after the first one);
//! - marks found in each iteration;
//! - the observed displacement of every rounded or snapped split: the distance
//!   from the split point to the line of the segment being split, kept as an
//!   exact squared rational `num / den` (engine units squared).

use ::alloc::vec::Vec;
use ::core::cell::RefCell;
use i_float::int::number::uint::UIntNumber;

/// Squared displacement `num / den`; `den == 0` means "no event".
pub type SqRatio = (u128, u128);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counters {
    /// Split-loop iterations after the first one, summed over split calls.
    pub repair_rounds: u32,
    /// Marks found in each split-loop iteration (index 0 is the initial pass).
    pub marks_per_round: Vec<u32>,
    /// Largest observed squared displacement, numerator.
    pub d_obs_sq_num: u128,
    /// Largest observed squared displacement, denominator (0 when no event).
    pub d_obs_sq_den: u128,
    /// Largest squared displacement in each iteration, aligned with `marks_per_round`.
    pub round_d_obs_sq: Vec<SqRatio>,
    /// Split calls that entered a split loop.
    pub split_calls: u32,
    /// Split-loop iterations of each split call, in call order.
    pub rounds_per_call: Vec<u32>,
    /// Splits at a rounded crossing point (`CrossType::Pure`, `is_round`).
    pub rounded_events: u64,
    /// Splits snapped to a nearby segment end (`is_round` with an end point).
    pub snapped_events: u64,
    /// Snap-radius increments (`SnapRadius::increment` calls).
    pub snap_radius_increments: u32,
    /// Largest squared snap radius reached.
    pub max_snap_radius_sq: u128,
}

#[derive(Default)]
struct State {
    counters: Counters,
    iterations: u32,
}

std::thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Clears the counters of the current thread.
pub fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

/// Returns and clears the counters of the current thread.
pub fn take() -> Counters {
    STATE.with(|s| {
        let state = ::core::mem::take(&mut *s.borrow_mut());
        let mut counters = state.counters;
        counters.repair_rounds = state.iterations.saturating_sub(counters.split_calls);
        let mut best: SqRatio = (0, 0);
        for &r in counters.round_d_obs_sq.iter() {
            if sq_ratio_gt(r, best) {
                best = r;
            }
        }
        counters.d_obs_sq_num = best.0;
        counters.d_obs_sq_den = best.1;
        counters
    })
}

pub(crate) fn split_call() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.counters.split_calls += 1;
        s.counters.rounds_per_call.push(0);
    });
}

pub(crate) fn round_begin() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.iterations += 1;
        if let Some(last) = s.counters.rounds_per_call.last_mut() {
            *last += 1;
        }
        s.counters.marks_per_round.push(0);
        s.counters.round_d_obs_sq.push((0, 0));
    });
}

pub(crate) fn round_marks(count: usize) {
    STATE.with(|s| {
        if let Some(last) = s.borrow_mut().counters.marks_per_round.last_mut() {
            *last = u32::try_from(count).unwrap_or(u32::MAX);
        }
    });
}

pub(crate) fn snap_increment<U: UIntNumber>(radius_squared: U) {
    let r = uint_to_u128(radius_squared);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.counters.snap_radius_increments += 1;
        if r > s.counters.max_snap_radius_sq {
            s.counters.max_snap_radius_sq = r;
        }
    });
}

/// Records one split whose point lies `|cross| / sqrt(sqr_len)` away from the
/// line of the segment being split. `snapped` selects the event counter.
pub(crate) fn displacement<U: UIntNumber>(abs_cross: U, sqr_len: U, snapped: bool) {
    let ratio = sq_ratio(uint_to_u128(abs_cross), uint_to_u128(sqr_len));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if snapped {
            s.counters.snapped_events += 1;
        } else {
            s.counters.rounded_events += 1;
        }
        if let Some(last) = s.counters.round_d_obs_sq.last_mut() {
            if sq_ratio_gt(ratio, *last) {
                *last = ratio;
            }
        }
    });
}

/// `cross^2 / len2` as an upper-bounding ratio that fits u128. Exact while
/// `cross < 2^63`; otherwise both terms are shifted, rounding the numerator up
/// and the denominator down.
fn sq_ratio(cross: u128, len2: u128) -> SqRatio {
    if len2 == 0 {
        return (u128::MAX, 1);
    }
    let bits = 128 - cross.leading_zeros();
    if bits <= 63 {
        return (cross * cross, len2);
    }
    let k = bits - 63;
    let c = (cross >> k) + 1;
    let l = len2 >> (2 * k);
    if l == 0 {
        (u128::MAX, 1)
    } else {
        (c * c, l)
    }
}

/// `a > b` for `num / den` ratios, with `den == 0` meaning "no event".
pub fn sq_ratio_gt(a: SqRatio, b: SqRatio) -> bool {
    if a.1 == 0 {
        return false;
    }
    if b.1 == 0 {
        return true;
    }
    mul_wide(a.0, b.1) > mul_wide(b.0, a.1)
}

/// Full 256-bit product as (high, low).
pub fn mul_wide(a: u128, b: u128) -> (u128, u128) {
    const M: u128 = u64::MAX as u128;
    let (a1, a0) = (a >> 64, a & M);
    let (b1, b0) = (b >> 64, b & M);
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 64) + (p01 & M) + (p10 & M);
    let lo = (p00 & M) | (mid << 64);
    let hi = p11 + (p01 >> 64) + (p10 >> 64) + (mid >> 64);
    (hi, lo)
}

fn uint_to_u128<U: UIntNumber>(x: U) -> u128 {
    if U::BITS <= 64 {
        x.to_usize() as u128
    } else {
        let lo = (x & U::from_u64(u64::MAX)).to_usize() as u128;
        let hi = (x >> 64).to_usize() as u128;
        (hi << 64) | lo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_compare_and_wide_product() {
        assert_eq!(mul_wide(u128::MAX, u128::MAX), (u128::MAX - 1, 1));
        assert!(sq_ratio_gt((1, 2), (1, 3)));
        assert!(!sq_ratio_gt((1, 3), (1, 2)));
        assert!(sq_ratio_gt((1, 3), (0, 0)));
        assert_eq!(sq_ratio(3, 4), (9, 4));
    }

    #[test]
    fn counters_track_rounds() {
        reset();
        split_call();
        round_begin();
        displacement(3u128, 25u128, false);
        round_marks(4);
        round_begin();
        round_marks(0);
        let c = take();
        assert_eq!(c.repair_rounds, 1);
        assert_eq!(c.rounds_per_call, [2]);
        assert_eq!(c.marks_per_round, [4, 0]);
        assert_eq!((c.d_obs_sq_num, c.d_obs_sq_den), (9, 25));
        assert_eq!(c.rounded_events, 1);
    }
}
