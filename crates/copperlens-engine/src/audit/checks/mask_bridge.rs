//! mask_bridge 检查。所有者：B 的 mask_bridge 任务（当前为 TASK-007 的过渡桩，B 替换桩体并 bless
//! audit-*-mask_bridge 单检查 golden）。

use super::CheckCtx;
use crate::audit::findings::ScopeReport;

/// mask_bridge 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    super::not_implemented(ctx)
}
