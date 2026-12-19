//! audit 检查的分发表。所有者：TASK-007（各检查文件由 B 的检查任务替换桩体）
//!
//! 每个检查一个子模块，签名固定为 `pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport>`：
//! 返回该检查各 scope 的结果；阻断诊断（affected_outputs 为 [`layer_output`] /
//! [`board_output`]）推入 ctx.diags。检查按 AuditCheck 声明顺序串行运行。
//!
//! [`layer_output`]: super::prepare::layer_output

pub mod acid_trap;
pub mod copper_spacing;
pub mod copper_to_edge;
pub mod hole_to_copper;
pub mod mask_bridge;
pub mod silk_over_pad;

use copperlens_model::diag::{AuditCode, Diagnostic};
use copperlens_spec::request::AuditCheck;

use super::budget::AuditBudget;
use super::context::SelectorContext;
use super::findings::{Scope, ScopeReport, ScopeResult};
use super::prepare::{board_output, PreparedPackage};
use super::profile::Profile;

/// 一个检查运行时可用的全部输入。
pub struct CheckCtx<'a, 'b> {
    pub check: AuditCheck,
    pub pkg: &'a PreparedPackage<'b>,
    pub profile: &'a Profile,
    pub context: &'a SelectorContext,
    pub budget: &'a mut AuditBudget,
    pub diags: &'a mut Vec<Diagnostic>,
}

/// 运行 ctx.check 对应的检查。
pub fn dispatch(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    match ctx.check {
        AuditCheck::CopperSpacing => copper_spacing::run(ctx),
        AuditCheck::HoleToCopper => hole_to_copper::run(ctx),
        AuditCheck::CopperToEdge => copper_to_edge::run(ctx),
        AuditCheck::MaskBridge => mask_bridge::run(ctx),
        AuditCheck::SilkOverPad => silk_over_pad::run(ctx),
        AuditCheck::AcidTrap => acid_trap::run(ctx),
    }
}

/// 过渡桩（6 个检查全部落地后由 TASK-016 删除本函数与 AuditCode::CheckNotImplemented）：board scope
/// 为 blocked，诊断 audit_check_not_implemented 登记 `board:board/audit/<check>`。
pub fn not_implemented(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    let check = ctx.check.as_str();
    ctx.diags.push(
        Diagnostic::new(
            AuditCode::CheckNotImplemented,
            format!("the {check} check is not implemented yet"),
        )
        .blocking([board_output(ctx.check)]),
    );
    vec![ScopeReport {
        scope: Scope::Board,
        result: ScopeResult::Blocked,
    }]
}
