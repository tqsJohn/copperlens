//! JSON 互操作：2^53 整数界、AreaMm2 固定 6 位小数。所有者：TASK-005
//!
//! 规则（G2 / REC-05）：
//!
//! - 所有 JSON 整数 |v| ≤ 2^53−1（RFC 8259 §6 的互操作范围），越界由生产方发
//!   json_integer_out_of_range 诊断；
//! - 面积字段 area_mm2 是固定 6 位小数的 JSON number（µm² 量化），文本由整数格式化生成，
//!   以 RawValue 原样写出，全程不经浮点；
//! - 含 [`AreaMm2`] / [`AreaQuantum`] 的结构只能用 `serde_json::to_string` / `to_writer`
//!   序列化，禁止经 `serde_json::to_value` / `json!` 中转（那会把数值转成浮点并丢掉固定小数格式）。

use serde::ser::Error as _;
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;

use crate::diag::CommonCode;
use crate::num::{div_ceil, div_floor, div_round_half_even};

/// JSON 中可以精确往返的最大整数 2^53−1。
pub const JSON_SAFE_INT_MAX: i64 = 9_007_199_254_740_991;

/// |v| ≤ [`JSON_SAFE_INT_MAX`] 时返回 `Some(v)`。
pub fn checked_json_int(v: i64) -> Option<i64> {
    (-JSON_SAFE_INT_MAX..=JSON_SAFE_INT_MAX)
        .contains(&v)
        .then_some(v)
}

/// L3 几何坐标（nm）的绝对值上限：2^53−1 的一半，任意两坐标之差也是 JSON 安全整数（G2）。
pub const JSON_SAFE_COORD_MAX: i64 = JSON_SAFE_INT_MAX / 2;

/// |v| ≤ [`JSON_SAFE_COORD_MAX`] 时为 true。
pub fn coord_in_json_range(v: i64) -> bool {
    (-JSON_SAFE_COORD_MAX..=JSON_SAFE_COORD_MAX).contains(&v)
}

/// 序列化 JSON 整数；越界时返回错误 `json_integer_out_of_range`（Nm 与 ConsequenceValue::Int 共用）。
pub(crate) fn serialize_json_int<S: Serializer>(v: i64, serializer: S) -> Result<S::Ok, S::Error> {
    match checked_json_int(v) {
        Some(v) => serializer.serialize_i64(v),
        None => Err(S::Error::custom(CommonCode::JsonIntegerOutOfRange.as_str())),
    }
}

/// area_mm2 的上限（µm²）：999,999,999.999999 mm²，15 位有效数字，可经双精度安全往返。
pub const AREA_UM2_MAX: i64 = 999_999_999_999_999;

/// 面积量子 1 µm² 的 mm² 文本，envelope 的 area_quantum。
pub const AREA_QUANTUM_MM2_TEXT: &str = "0.000001";

/// 1 µm² = 1_000_000 nm²。
const NM2_PER_UM2: i128 = 1_000_000;

/// 整除舍入方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rounding {
    HalfEven,
    Floor,
    Ceil,
}

/// 面积（mm²），以 µm² 整数存储，|µm²| ≤ [`AREA_UM2_MAX`]。
///
/// JSON 中序列化为固定 6 位小数的 number（1 µm² → `0.000001`，1_500_000 µm² → `1.500000`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AreaMm2 {
    um2: i64,
}

impl AreaMm2 {
    /// |um2| ≤ AREA_UM2_MAX 时构造成功。
    pub fn from_um2(um2: i64) -> Option<Self> {
        (-AREA_UM2_MAX..=AREA_UM2_MAX)
            .contains(&um2)
            .then_some(AreaMm2 { um2 })
    }

    /// nm² 按舍入方式 r 除以 1_000_000 得到 µm²；溢出或越界返回 None。
    pub fn from_nm2(nm2: i128, r: Rounding) -> Option<Self> {
        let um2 = match r {
            Rounding::HalfEven => div_round_half_even(nm2, NM2_PER_UM2),
            Rounding::Floor => div_floor(nm2, NM2_PER_UM2),
            Rounding::Ceil => div_ceil(nm2, NM2_PER_UM2),
        }?;
        Self::from_um2(i64::try_from(um2).ok()?)
    }

    /// 以 µm² 计的整数值。
    pub const fn um2(self) -> i64 {
        self.um2
    }
}

/// µm² 整数格式化为固定 6 位小数的 mm² 文本：整数部分 |um2| / 1_000_000，小数部分
/// |um2| % 1_000_000 补零到 6 位，负值前加 "-"。纯整数运算。
pub fn format_mm2_fixed6(um2: i64) -> String {
    let sign = if um2 < 0 { "-" } else { "" };
    let abs = um2.unsigned_abs();
    format!("{sign}{}.{:06}", abs / 1_000_000, abs % 1_000_000)
}

/// 把 JSON number 文本原样写入输出。
fn serialize_raw_number<S: Serializer>(text: String, serializer: S) -> Result<S::Ok, S::Error> {
    RawValue::from_string(text)
        .map_err(S::Error::custom)?
        .serialize(serializer)
}

impl Serialize for AreaMm2 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_raw_number(format_mm2_fixed6(self.um2), serializer)
    }
}

/// envelope 的 area_quantum 字段，序列化为原始数字 `0.000001`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AreaQuantum;

impl Serialize for AreaQuantum {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_raw_number(AREA_QUANTUM_MM2_TEXT.to_owned(), serializer)
    }
}
