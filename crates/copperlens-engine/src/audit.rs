//! audit。骨架所有者：TASK-003；各子模块由其所有者任务填充。
//!
//! 子模块分工：
//!
//! - [`profile`]（TASK-005）：profile JSON 解析、内置 jlcpcb / pcbway / oshpark、按检查与选择器匹配规则；
//! - [`context`]（TASK-004）：选择器上下文（铜厚、阻焊颜色、板边类型、层数等；CLI 显式值优先，其次
//!   gbrjob）；
//! - [`judge`]（TASK-004）：测量区间与阈值的有理精确比较，给出 pass / fail / uncertain 等判定；
//! - [`budget`]（TASK-006）：audit 的工作量预算，预算超限复用 measure_work_budget_exceeded；
//! - [`prepare`]（TASK-006）：prepared package——选出铜层、阻焊层、丝印层、板框与钻孔并完成合成；
//! - [`mask_gate`] / [`legend_gate`]（TASK-006 桩，B 实现）：阻焊 / 丝印层的极性闸门；
//! - [`findings`]（TASK-007）：每 scope 的发现收集、截断、检查级 verdict 聚合与 data 的 JSON 结构；
//! - [`checks`]（TASK-007 分发表与桩，B 逐个实现）：6 个检查。
//!
//! [`run`] / [`evaluate`]（TASK-007）：解析 profile → 加载 → 选择器上下文 → prepare → 按 AuditCheck
//! 顺序运行检查（profile 对该检查没有规则时不运行，直接为 not_applicable(threshold_not_provided)）
//! → 组装 data。findings 不影响退出码。
//!
//! 计费顺序固定：铜层 → 阻焊（mask）层 → 丝印（legend）层 → 按 AuditCheck 声明顺序执行的检查。

pub mod budget;
pub mod checks;
pub mod context;
pub mod findings;
pub mod judge;
pub mod legend_gate;
pub mod mask_gate;
pub mod prepare;
pub mod profile;
pub mod threshold_spacing;

use copperlens_geom::expand::WorkMeter;
use copperlens_geom::flatten::FLATTEN_TOLERANCE_NM;
use copperlens_model::diag::{assign_ids, sort_diagnostics, Diagnostic};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::{AuditParams, AuditRequest};

use self::checks::CheckCtx;
use self::context::selector_context;
use self::findings::{AuditData, Scope, ScopeReport, ScopeResult};
use self::judge::THRESHOLD_NOT_PROVIDED;
use self::prepare::prepare;
use self::profile::Profile;
use crate::load::{load_board, ExpandedLayers, LoadedBoard};
use crate::measure::budget::Limits;

/// [`evaluate`] 的结果：diagnostics 未排序、未分配 id（由调用方并入 load 诊断后统一处理）。
#[derive(Debug)]
pub struct AuditEvaluation {
    pub data: AuditData,
    pub diagnostics: Vec<Diagnostic>,
    /// 本次已展开（已计入 expand_meter）的层的图元，键为 layer path（annotate 交给 render 复用）。
    pub expanded: ExpandedLayers,
    /// 一条命令唯一的包级展开 meter（annotate 交给 render 继续计费）。
    pub expand_meter: WorkMeter,
}

/// `copperlens audit` / `pcb_audit`。
pub fn run(req: &AuditRequest) -> Result<CommandOutput, CommandError> {
    run_with_limits(req, &Limits::DEFAULT)
}

/// [`run`]，工作量上限由调用方给出（测试用；CLI / MCP 只走 [`run`]）。
pub fn run_with_limits(req: &AuditRequest, limits: &Limits) -> Result<CommandOutput, CommandError> {
    let profile = profile::resolve(&req.params)?;
    let loaded = load_board(&req.params.inputs, &req.params.overrides)?;
    let AuditEvaluation {
        data,
        diagnostics: found,
        ..
    } = evaluate(&loaded, &req.params, &profile, limits)?;
    let LoadedBoard {
        mut diagnostics, ..
    } = loaded;
    diagnostics.extend(found);
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(FLATTEN_TOLERANCE_NM))
}

/// 对已加载的包运行 params.checks（annotate 复用）：
///
/// - profile 对某检查没有规则：board scope 为 not_applicable(threshold_not_provided)，不运行该检查，
///   prepare 也不为它准备层；
/// - 其余检查按 AuditCheck 声明顺序经 [`checks::dispatch`] 运行。
pub fn evaluate(
    loaded: &LoadedBoard,
    params: &AuditParams,
    profile: &Profile,
    limits: &Limits,
) -> Result<AuditEvaluation, CommandError> {
    let mut diags = Vec::new();
    let context = selector_context(&loaded.board, params, &mut diags);
    let runnable = AuditParams {
        checks: params
            .checks
            .iter()
            .copied()
            .filter(|&c| profile.has_rules(c))
            .collect(),
        ..params.clone()
    };
    let (pkg, mut budget) = prepare(loaded, &runnable, limits, &mut diags);
    let mut reports = Vec::with_capacity(params.checks.len());
    for &check in &params.checks {
        let scopes = if profile.has_rules(check) {
            checks::dispatch(&mut CheckCtx {
                check,
                pkg: &pkg,
                profile,
                context: &context,
                budget: &mut budget,
                diags: &mut diags,
            })
        } else {
            vec![ScopeReport {
                scope: Scope::Board,
                result: ScopeResult::NotApplicable(THRESHOLD_NOT_PROVIDED),
            }]
        };
        reports.push((check, scopes));
    }
    let data = findings::assemble(profile, &context, reports)?;
    let (expand_meter, mut expanded) = budget.into_expansion();
    for layer in pkg.copper.into_iter().chain(pkg.masks).chain(pkg.legends) {
        let path = layer.path.to_owned();
        if let Some(items) = layer.into_expanded() {
            expanded.entry(path).or_insert(items);
        }
    }
    Ok(AuditEvaluation {
        data,
        diagnostics: diags,
        expanded,
        expand_meter,
    })
}
