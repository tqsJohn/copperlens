//! ResultValue::{Known, Blocked}。所有者：TASK-005

use serde::{Serialize, Serializer};

use crate::diag::DiagId;

/// 可能被诊断阻断的输出值。
///
/// `Known(v)` 序列化为 v；`Blocked(ids)` 序列化为 null，ids 是阻断它的诊断，这些诊断的
/// affected_outputs 登记了本字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultValue<T> {
    Known(T),
    Blocked(Vec<DiagId>),
}

impl<T> ResultValue<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            ResultValue::Known(v) => Some(v),
            ResultValue::Blocked(_) => None,
        }
    }

    pub fn is_blocked(&self) -> bool {
        matches!(self, ResultValue::Blocked(_))
    }
}

impl<T: Serialize> Serialize for ResultValue<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ResultValue::Known(v) => v.serialize(serializer),
            ResultValue::Blocked(_) => serializer.serialize_none(),
        }
    }
}
