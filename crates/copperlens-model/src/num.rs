//! i128 整除舍入（half-even / floor / ceil）。所有者：TASK-005
//!
//! 三个函数在 `den == 0` 或运算溢出时返回 `None`；`den < 0` 时先把 `(num, den)` 同时取反
//! （checked），之后只处理正除数。

use std::cmp::Ordering;

/// 向下取整的商 q、余数 r（0 ≤ r < den）与规范化后的正除数 den。
fn floor_parts(num: i128, den: i128) -> Option<(i128, i128, i128)> {
    if den == 0 {
        return None;
    }
    let (num, den) = if den < 0 {
        (num.checked_neg()?, den.checked_neg()?)
    } else {
        (num, den)
    };
    Some((
        num.checked_div_euclid(den)?,
        num.checked_rem_euclid(den)?,
        den,
    ))
}

/// ⌊num / den⌋。
pub fn div_floor(num: i128, den: i128) -> Option<i128> {
    floor_parts(num, den).map(|(q, _, _)| q)
}

/// ⌈num / den⌉。
pub fn div_ceil(num: i128, den: i128) -> Option<i128> {
    let (q, r, _) = floor_parts(num, den)?;
    if r == 0 {
        Some(q)
    } else {
        q.checked_add(1)
    }
}

/// num / den 舍入到最近的整数，恰好居中时取偶数（round-half-even，D2）。
pub fn div_round_half_even(num: i128, den: i128) -> Option<i128> {
    let (q, r, den) = floor_parts(num, den)?;
    // 0 ≤ r < den：比较 r 与 den − r，避免计算 2r 时溢出
    match r.cmp(&(den - r)) {
        Ordering::Less => Some(q),
        Ordering::Greater => q.checked_add(1),
        Ordering::Equal if q % 2 == 0 => Some(q),
        Ordering::Equal => q.checked_add(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 参照答案的搜索范围：|num / den| ≤ 60，答案必在其中。
    const SEARCH: std::ops::RangeInclusive<i128> = -100..=100;

    /// q ≤ num / den（有理比较，den ≠ 0）。
    fn le_ratio(q: i128, num: i128, den: i128) -> bool {
        if den > 0 {
            q * den <= num
        } else {
            q * den >= num
        }
    }

    /// q ≥ num / den（有理比较，den ≠ 0）。
    fn ge_ratio(q: i128, num: i128, den: i128) -> bool {
        if den > 0 {
            q * den >= num
        } else {
            q * den <= num
        }
    }

    fn ref_floor(num: i128, den: i128) -> i128 {
        SEARCH.filter(|&q| le_ratio(q, num, den)).max().unwrap()
    }

    fn ref_ceil(num: i128, den: i128) -> i128 {
        SEARCH.filter(|&q| ge_ratio(q, num, den)).min().unwrap()
    }

    /// 距 num / den 最近的整数（距离 × |den| = |q·den − num|），等距取偶数。
    fn ref_half_even(num: i128, den: i128) -> i128 {
        let lo = ref_floor(num, den);
        let hi = lo + 1;
        let d_lo = (lo * den - num).abs();
        let d_hi = (hi * den - num).abs();
        match d_lo.cmp(&d_hi) {
            Ordering::Less => lo,
            Ordering::Greater => hi,
            Ordering::Equal => {
                if lo % 2 == 0 {
                    lo
                } else {
                    hi
                }
            }
        }
    }

    #[test]
    fn exhaustive_small_range() {
        for num in -60..=60_i128 {
            for den in (-7..=7_i128).filter(|&d| d != 0) {
                assert_eq!(
                    div_floor(num, den),
                    Some(ref_floor(num, den)),
                    "floor {num}/{den}"
                );
                assert_eq!(
                    div_ceil(num, den),
                    Some(ref_ceil(num, den)),
                    "ceil {num}/{den}"
                );
                assert_eq!(
                    div_round_half_even(num, den),
                    Some(ref_half_even(num, den)),
                    "half-even {num}/{den}"
                );
            }
        }
    }

    #[test]
    fn ties_go_to_even() {
        assert_eq!(div_round_half_even(1, 2), Some(0));
        assert_eq!(div_round_half_even(3, 2), Some(2));
        assert_eq!(div_round_half_even(5, 2), Some(2));
        assert_eq!(div_round_half_even(-1, 2), Some(0));
        assert_eq!(div_round_half_even(-3, 2), Some(-2));
        assert_eq!(div_round_half_even(-5, 2), Some(-2));
        assert_eq!(div_round_half_even(5, -2), Some(-2));
        assert_eq!(div_round_half_even(-5, -2), Some(2));
    }

    #[test]
    fn zero_divisor_is_none() {
        for num in [-1, 0, 1, i128::MIN, i128::MAX] {
            assert_eq!(div_floor(num, 0), None);
            assert_eq!(div_ceil(num, 0), None);
            assert_eq!(div_round_half_even(num, 0), None);
        }
    }

    #[test]
    fn extremes_without_overflow() {
        // 取反 i128::MIN 溢出 → None
        assert_eq!(div_floor(i128::MIN, -1), None);
        assert_eq!(div_ceil(i128::MIN, -2), None);
        assert_eq!(div_round_half_even(i128::MIN, -3), None);
        // 大除数下 r 与 den − r 的比较不溢出
        assert_eq!(div_round_half_even(i128::MAX, i128::MAX), Some(1));
        assert_eq!(div_round_half_even(i128::MAX / 2, i128::MAX), Some(0));
        assert_eq!(div_round_half_even(i128::MAX / 2 + 1, i128::MAX), Some(1));
        assert_eq!(div_round_half_even(i128::MIN, i128::MAX), Some(-1));
        assert_eq!(div_floor(i128::MIN, 1), Some(i128::MIN));
        assert_eq!(div_ceil(i128::MAX, 1), Some(i128::MAX));
        assert_eq!(div_ceil(i128::MAX, 2), Some(i128::MAX / 2 + 1));
        assert_eq!(div_floor(i128::MIN, 2), Some(i128::MIN / 2));
    }
}
