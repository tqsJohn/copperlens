//! 丝印层极性闸门（[`super::prepare`] 在合成丝印层之前调用）。所有者：B 的 mask_bridge /
//! silk_over_pad 任务替换桩体；当前为桩（TASK-006），所有丝印层都按“尚未实现”阻断。
//!
//! 返回 Some 时该层不合成、不计费；诊断不带 affected_outputs，由 prepare 补上依赖该层的 audit 输出。

use copperlens_model::diag::{AuditCode, Diagnostic};
use copperlens_model::graphics::GerberDoc;

use crate::measure::area::file_start;

/// 丝印层 path 能否按油墨极性合成；不能时返回阻断该层的诊断（不含 affected_outputs）。
pub fn legend_gate(path: &str, _doc: &GerberDoc, _upstream: &[Diagnostic]) -> Option<Diagnostic> {
    Some(
        Diagnostic::new(
            AuditCode::CheckNotImplemented,
            format!("legend polarity rules for layer {path} are not implemented yet; the layer is not audited"),
        )
        .with_span(file_start(path)),
    )
}
