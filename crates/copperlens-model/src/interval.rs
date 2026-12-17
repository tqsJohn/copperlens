//! Interval{value, lower, upper, bound_kind}。所有者：TASK-005
//!
//! 测量结果的输出形态（D5-1）：value 用 round-half-even，lower 向下、upper 向上取整，
//! 舍入后真值仍落在 [lower, upper] 内。

use serde::Serialize;

use crate::json::{AreaMm2, Rounding};
use crate::nm::Nm;
use crate::num::{div_ceil, div_floor, div_round_half_even};

/// 区间界的依据。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundKind {
    /// 由推导保证，不依赖实测常数。
    Proven,
    /// 依赖 spike 实测的误差常数。
    Empirical,
    /// 由逐例证书确认（S-D）。
    Certified,
}

/// 带误差界的测量值，序列化字段顺序为 value, lower, upper, bound_kind。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Interval<T> {
    pub value: T,
    pub lower: T,
    pub upper: T,
    pub bound_kind: BoundKind,
}

impl<T: Ord> Interval<T> {
    /// lower ≤ value ≤ upper 时构造成功。
    pub fn new(lower: T, value: T, upper: T, kind: BoundKind) -> Option<Self> {
        (lower <= value && value <= upper).then_some(Interval {
            value,
            lower,
            upper,
            bound_kind: kind,
        })
    }
}

/// 把以 1/s nm 为单位的整数区间定向舍入为 nm 区间：lower 用 div_floor，value 用
/// div_round_half_even，upper 用 div_ceil。s ≤ 0、结果超出 i64 或违反 lower ≤ value ≤ upper
/// 时返回 None。
pub fn nm_interval_from_scaled(
    lower_s: i128,
    value_s: i128,
    upper_s: i128,
    s: i128,
    kind: BoundKind,
) -> Option<Interval<Nm>> {
    if s <= 0 {
        return None;
    }
    let to_nm = |v: i128| i64::try_from(v).ok().map(Nm);
    Interval::new(
        to_nm(div_floor(lower_s, s)?)?,
        to_nm(div_round_half_even(value_s, s)?)?,
        to_nm(div_ceil(upper_s, s)?)?,
        kind,
    )
}

/// 把 nm² 区间以同样的定向舍入转为 µm² 量化的面积区间；越界或违反顺序时返回 None。
pub fn area_interval_from_nm2(
    lower: i128,
    value: i128,
    upper: i128,
    kind: BoundKind,
) -> Option<Interval<AreaMm2>> {
    Interval::new(
        AreaMm2::from_nm2(lower, Rounding::Floor)?,
        AreaMm2::from_nm2(value, Rounding::HalfEven)?,
        AreaMm2::from_nm2(upper, Rounding::Ceil)?,
        kind,
    )
}
