//! 布尔引擎调用前的范围预检（S-C）。所有者：TASK-013
//!
//! 整数布尔引擎在运行时不检查坐标范围：越界时 debug 构建 panic，release 构建静默回绕。送入
//! [`crate::boolean::overlay_checked`] 的输入只能是 [`CheckedEngineInput`]，它只能经
//! [`CheckedEngineInput::new`] 构造；new 按 docs/spikes/S-C.md `## 强制预检清单` 的顺序逐条检查
//! （[`PRECHECK_ITEMS`]），任一条不满足就拒绝，不调用布尔引擎。
//!
//! S-C 的其余结论在此只记录取值：ABSOLUTE 精度不使用；release 构建开启 overflow-checks
//! 作为第二道防线（根 Cargo.toml）；病态输入不会使布尔引擎挂起，不需要进程隔离。

use std::fmt;

use crate::polygon::ScaledPoint;

// spike: PRECHECK_BOUND=2^(N-2)-1
/// 坐标界 B = 2^(N−2) − 1（N = 64）：送入布尔引擎的坐标必须满足 |x|, |y| ≤ B。
pub const PRECHECK_BOUND: i64 = (1 << 62) - 1;
// spike: ABSOLUTE=disabled
// spike: OVERFLOW_CHECKS_SECOND_LINE=adopted
// spike: HANG_ISOLATION=not_needed

/// 引擎文档的坐标闭区间 [−2^(N−2), 2^(N−2) − 1]（N = 64）。
const ENGINE_MIN: i64 = -(1 << 62);
const ENGINE_MAX: i64 = (1 << 62) - 1;

/// 一次运算内坐标跨度的上限（不含）：2^(N−1)。
const SPAN_LIMIT: i128 = 1 << 63;

/// S-C 强制预检清单的一条。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrecheckItem {
    /// 1. 坐标界：|x|, |y| ≤ PRECHECK_BOUND。
    CoordinateBound,
    /// 2. JustOutside：坐标在引擎文档闭区间 [−2^62, 2^62 − 1] 内。
    EngineRange,
    /// 3. Span2N1：同一次运算内 x、y 的跨度（max − min）都 < 2^63。
    Span,
}

/// 清单顺序（docs/spikes/S-C.md `## 强制预检清单` 的编号 1..=3）。第 2、3 条的输入都会先被第 1 条
/// 拒绝，仍单独检查，以便诊断指出具体原因。
pub const PRECHECK_ITEMS: [PrecheckItem; 3] = [
    PrecheckItem::CoordinateBound,
    PrecheckItem::EngineRange,
    PrecheckItem::Span,
];

/// 预检未通过。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrecheckError {
    /// 第 1 条：value 是超出 ±bound 的坐标中绝对值最大的一个。
    OutOfRange { bound: i64, value: i64 },
    /// 第 2 条：value 落在引擎文档区间之外。
    OutsideEngineRange { value: i64 },
    /// 第 3 条：某一轴上的最小、最大坐标，差值 ≥ 2^63。
    SpanTooLarge { min: i64, max: i64 },
}

impl fmt::Display for PrecheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hint = "check the unit conversion, SCALE_S and the origin offset";
        match *self {
            PrecheckError::OutOfRange { bound, value } => write!(
                f,
                "coordinate {value} (1/S nm) is outside ±{bound}, the boolean engine range; the layer is rejected before any boolean operation; {hint}"
            ),
            PrecheckError::OutsideEngineRange { value } => write!(
                f,
                "coordinate {value} (1/S nm) is just outside the documented engine range [{ENGINE_MIN}, {ENGINE_MAX}]; {hint}"
            ),
            PrecheckError::SpanTooLarge { min, max } => write!(
                f,
                "coordinates span from {min} to {max} (1/S nm), at least 2^63, which i64 differences cannot represent; {hint}"
            ),
        }
    }
}

impl std::error::Error for PrecheckError {}

impl PrecheckItem {
    /// 对全部轮廓的全部顶点执行本条检查。
    pub fn check(self, contours: &[Vec<ScaledPoint>]) -> Result<(), PrecheckError> {
        let coords = || contours.iter().flatten().flat_map(|p| [p.x, p.y]);
        match self {
            PrecheckItem::CoordinateBound => {
                let bound = -PRECHECK_BOUND..=PRECHECK_BOUND;
                match coords()
                    .filter(|v| !bound.contains(v))
                    .max_by_key(|v| v.unsigned_abs())
                {
                    Some(value) => Err(PrecheckError::OutOfRange {
                        bound: PRECHECK_BOUND,
                        value,
                    }),
                    None => Ok(()),
                }
            }
            PrecheckItem::EngineRange => {
                match coords().find(|v| !(ENGINE_MIN..=ENGINE_MAX).contains(v)) {
                    Some(value) => Err(PrecheckError::OutsideEngineRange { value }),
                    None => Ok(()),
                }
            }
            PrecheckItem::Span => {
                let axes: [fn(&ScaledPoint) -> i64; 2] = [|p| p.x, |p| p.y];
                for axis in axes {
                    let values = contours.iter().flatten().map(axis);
                    let (Some(min), Some(max)) = (values.clone().min(), values.max()) else {
                        return Ok(());
                    };
                    if i128::from(max) - i128::from(min) >= SPAN_LIMIT {
                        return Err(PrecheckError::SpanTooLarge { min, max });
                    }
                }
                Ok(())
            }
        }
    }
}

/// 按清单顺序执行全部检查。
pub(crate) fn check(contours: &[Vec<ScaledPoint>]) -> Result<(), PrecheckError> {
    PRECHECK_ITEMS
        .iter()
        .try_for_each(|item| item.check(contours))
}

/// 通过预检的布尔引擎输入（轮廓，缩放坐标）。
///
/// 两个各自通过预检的输入合在同一次运算中，跨度仍 ≤ 2·PRECHECK_BOUND < 2^63，第 3 条对整次运算
/// 依然成立。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedEngineInput {
    contours: Vec<Vec<ScaledPoint>>,
}

impl CheckedEngineInput {
    /// 依次执行 S-C 强制预检清单的每一条，全部通过才构造。
    pub fn new(contours: Vec<Vec<ScaledPoint>>) -> Result<Self, PrecheckError> {
        check(&contours)?;
        Ok(CheckedEngineInput { contours })
    }

    pub fn contours(&self) -> &[Vec<ScaledPoint>] {
        &self.contours
    }

    pub(crate) fn into_contours(self) -> Vec<Vec<ScaledPoint>> {
        self.contours
    }
}
