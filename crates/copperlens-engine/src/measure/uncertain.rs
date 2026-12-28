//! uncertain 判定（D5-4）。所有者：TASK-016
//!
//! 长度类区间（线宽、线距、环宽），任一成立即 uncertain，reasons 按固定顺序：
//! lower < 1 µm（"lower_below_1um"）、lower ≤ 0 ≤ upper（"interval_spans_zero"）、
//! value ≤ UNCERTAIN_D_FACTOR · D（"value_le_factor_d"，D 为该结果所用的布尔位移界：proven 路径为 0，
//! empirical 路径为 D_EMP_NM）。面积只判 lower ≤ 0 ≤ upper。系数按十进制原文做有理数比较
//! value · 10^scale ≤ mantissa · D，不经浮点。
//!
//! [`NON_COPPER_CONTENT_ON_FILM`] 不由区间判定，由 measure_layer 追加在上述原因之后。

use copperlens_model::interval::Interval;
use copperlens_model::json::AreaMm2;
use copperlens_model::nm::Nm;

use super::config::{UNCERTAIN_D_FACTOR, UNCERTAIN_LOWER_NM};

pub const LOWER_BELOW_1UM: &str = "lower_below_1um";
pub const INTERVAL_SPANS_ZERO: &str = "interval_spans_zero";
pub const VALUE_LE_FACTOR_D: &str = "value_le_factor_d";
/// 铜层底片还画有板框、图框等内容（[`crate::load::is_mixed_copper_film`]）：它们计入铜，还可能把不相连的铜连成
/// 一块。measure 的标记，也是 audit 中按铜岛判断的检查的 coverage_loss。
pub const NON_COPPER_CONTENT_ON_FILM: &str = "non_copper_content_on_film";

/// 长度区间的 uncertain 原因；d_nm 为该结果所用的 D。
pub fn judge_length(interval: &Interval<Nm>, d_nm: i64) -> Vec<&'static str> {
    let (lower, value, upper) = (interval.lower.0, interval.value.0, interval.upper.0);
    let mut reasons = Vec::new();
    if lower < UNCERTAIN_LOWER_NM {
        reasons.push(LOWER_BELOW_1UM);
    }
    if lower <= 0 && 0 <= upper {
        reasons.push(INTERVAL_SPANS_ZERO);
    }
    if value_le_factor_d(value, d_nm) {
        reasons.push(VALUE_LE_FACTOR_D);
    }
    reasons
}

/// 面积区间的 uncertain 原因：只判区间含 0。
pub fn judge_area(interval: &Interval<AreaMm2>) -> Vec<&'static str> {
    if interval.lower.um2() <= 0 && 0 <= interval.upper.um2() {
        vec![INTERVAL_SPANS_ZERO]
    } else {
        Vec::new()
    }
}

/// value ≤ mantissa / 10^scale · D 的等价整数式 value · 10^scale ≤ mantissa · D（溢出时左侧必然更大）。
fn value_le_factor_d(value: i64, d_nm: i64) -> bool {
    let factor = UNCERTAIN_D_FACTOR;
    let lhs = 10i128
        .checked_pow(factor.scale)
        .and_then(|p| i128::from(value).checked_mul(p));
    let rhs = factor.mantissa.checked_mul(i128::from(d_nm));
    match (lhs, rhs) {
        (Some(l), Some(r)) => l <= r,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use copperlens_model::interval::BoundKind;

    fn nm(lower: i64, value: i64, upper: i64) -> Interval<Nm> {
        Interval::new(Nm(lower), Nm(value), Nm(upper), BoundKind::Proven).unwrap()
    }

    #[test]
    fn length_reasons_in_fixed_order() {
        assert!(judge_length(&nm(1_000, 1_000, 1_000), 0).is_empty());
        assert_eq!(judge_length(&nm(999, 999, 999), 0), vec![LOWER_BELOW_1UM]);
        assert_eq!(
            judge_length(&nm(-3, 2, 5), 1),
            vec![LOWER_BELOW_1UM, INTERVAL_SPANS_ZERO, VALUE_LE_FACTOR_D]
        );
        assert_eq!(
            judge_length(&nm(1, 2, 3), 1),
            vec![LOWER_BELOW_1UM, VALUE_LE_FACTOR_D]
        );
        assert_eq!(judge_length(&nm(1, 3, 3), 1), vec![LOWER_BELOW_1UM]);
        // proven 路径 D = 0：value = 0 时成立
        assert_eq!(
            judge_length(&nm(0, 0, 1), 0),
            vec![LOWER_BELOW_1UM, INTERVAL_SPANS_ZERO, VALUE_LE_FACTOR_D]
        );
    }
}
