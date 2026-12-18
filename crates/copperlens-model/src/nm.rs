//! Nm(i64) 与 Point。所有者：TASK-005
//!
//! 全仓坐标与长度的基本单位是 1 nm 整数（D1）。L1 只保留源文件的 byte span
//! （[`crate::source::Span`]），不保留原始坐标文本。

use serde::{Serialize, Serializer};

use crate::json::serialize_json_int;

/// 1 nm 整数长度 / 坐标。
///
/// JSON 中序列化为整数。|v| > 2^53−1 时序列化返回错误 `json_integer_out_of_range`：这是
/// 最后一道防线，正常路径由生产方提前发 json_integer_out_of_range 诊断并把字段置为 Blocked。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Nm(pub i64);

impl Nm {
    pub const ZERO: Nm = Nm(0);

    pub fn checked_add(self, o: Nm) -> Option<Nm> {
        self.0.checked_add(o.0).map(Nm)
    }

    pub fn checked_sub(self, o: Nm) -> Option<Nm> {
        self.0.checked_sub(o.0).map(Nm)
    }
}

impl Serialize for Nm {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_json_int(self.0, serializer)
    }
}

/// 平面点（nm），序列化为 `{"x":..,"y":..}`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize)]
pub struct Point {
    pub x: Nm,
    pub y: Nm,
}
