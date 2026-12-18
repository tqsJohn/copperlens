//! 显式 Solver 的 i_overlay 布尔与按极性分段合成。所有者：TASK-013
//!
//! 全仓唯一引用 i_overlay 的文件（REC-04 / REC-07 / E6E2）：只用整数 API，`Overlay::new_custom`
//! 显式传入单线程 Solver（Strategy::Auto、Precision::HIGH、multithreading: None），轮廓逐条
//! add_contour，不用弃用的批量添加接口，也不用 ABSOLUTE 精度；输入只接受预检过的
//! [`CheckedEngineInput`]；整次调用包在 catch_unwind 中（panic = unwind），panic 变成
//! [`BooleanError::Panicked`]。ScaledPoint ↔ IntPoint<i64> 的转换只在本文件。
// spike: E6=adopted
// spike: D3_ENGINE=i64

pub mod compose;

use std::any::Any;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{ContourDirection, IntOverlayOptions, Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::{Precision, Solver, Strategy};
use i_overlay::i_float::int::point::IntPoint;

use crate::polygon::{GeomError, ScaledPoint, ScaledShape, Tally};
use crate::precheck::CheckedEngineInput;

/// 显式单线程 Solver（D10：不启用 allow_multithreading）。
const SOLVER: Solver = Solver {
    strategy: Strategy::Auto,
    precision: Precision::HIGH,
    multithreading: None,
};

/// 输出外轮廓逆时针、孔顺时针，不保留共线点，不按面积过滤，不做 OGC 整理。
const OVERLAY_OPTIONS: IntOverlayOptions<u128> = IntOverlayOptions {
    preserve_input_collinear: false,
    output_direction: ContourDirection::CounterClockwise,
    preserve_output_collinear: false,
    min_output_area: 0,
    ogc: false,
};

/// 布尔运算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoolOp {
    Union,
    Difference,
    /// 只按填充规则整理 subject（clip 忽略）。
    Subject,
}

/// 填充规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fill {
    NonZero,
    EvenOdd,
}

/// 布尔引擎失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BooleanError {
    /// 布尔引擎 panic（message 取自 panic payload，非字符串时为空）。
    Panicked { message: String },
}

impl fmt::Display for BooleanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BooleanError::Panicked { message } => {
                write!(f, "the boolean engine panicked: {message}")
            }
        }
    }
}

impl std::error::Error for BooleanError {}

impl From<BoolOp> for OverlayRule {
    fn from(op: BoolOp) -> Self {
        match op {
            BoolOp::Union => OverlayRule::Union,
            BoolOp::Difference => OverlayRule::Difference,
            BoolOp::Subject => OverlayRule::Subject,
        }
    }
}

impl From<Fill> for FillRule {
    fn from(fill: Fill) -> Self {
        match fill {
            Fill::NonZero => FillRule::NonZero,
            Fill::EvenOdd => FillRule::EvenOdd,
        }
    }
}

/// subject `rule` clip，subject 与 clip 都按 fill 解释。结果的外轮廓逆时针、孔顺时针。
pub fn overlay_checked(
    subject: CheckedEngineInput,
    clip: CheckedEngineInput,
    rule: BoolOp,
    fill: Fill,
) -> Result<Vec<ScaledShape>, BooleanError> {
    let subject = subject.into_contours();
    let clip = clip.into_contours();
    catch_unwind(AssertUnwindSafe(|| run(&subject, &clip, rule, fill))).map_err(|payload| {
        BooleanError::Panicked {
            message: panic_message(payload.as_ref()),
        }
    })
}

fn run(
    subject: &[Vec<ScaledPoint>],
    clip: &[Vec<ScaledPoint>],
    rule: BoolOp,
    fill: Fill,
) -> Vec<ScaledShape> {
    let capacity = subject.iter().chain(clip).map(Vec::len).sum();
    let mut overlay: Overlay<i64> = Overlay::new_custom(capacity, OVERLAY_OPTIONS, SOLVER);
    let mut buffer: Vec<IntPoint<i64>> = Vec::new();
    for (contours, shape_type) in [(subject, ShapeType::Subject), (clip, ShapeType::Clip)] {
        for contour in contours {
            buffer.clear();
            buffer.extend(contour.iter().map(|p| IntPoint::new(p.x, p.y)));
            overlay.add_contour(&buffer, shape_type);
        }
    }
    overlay
        .overlay(rule.into(), fill.into())
        .into_iter()
        .map(|shape| {
            let mut contours = shape.into_iter().map(|contour| {
                contour
                    .into_iter()
                    .map(|p| ScaledPoint { x: p.x, y: p.y })
                    .collect::<Vec<_>>()
            });
            ScaledShape {
                outer: contours.next().unwrap_or_default(),
                holes: contours.collect(),
            }
        })
        .collect()
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        String::new()
    }
}

/// 预检 subject / clip 后调用 [`overlay_checked`]，并计入 tally.overlay_calls；预检不通过时不调用。
pub(crate) fn overlay_contours(
    subject: Vec<Vec<ScaledPoint>>,
    clip: Vec<Vec<ScaledPoint>>,
    rule: BoolOp,
    fill: Fill,
    tally: &mut Tally,
) -> Result<Vec<ScaledShape>, GeomError> {
    let subject = CheckedEngineInput::new(subject)?;
    let clip = CheckedEngineInput::new(clip)?;
    tally.overlay_calls += 1;
    Ok(overlay_checked(subject, clip, rule, fill)?)
}

/// 布尔结果展平成轮廓（外轮廓逆时针、孔顺时针，按 NonZero 解释）。
pub(crate) fn shape_contours(shapes: Vec<ScaledShape>) -> Vec<Vec<ScaledPoint>> {
    shapes
        .into_iter()
        .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
        .collect()
}
