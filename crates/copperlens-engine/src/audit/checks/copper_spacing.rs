//! copper_spacing 检查。所有者：TASK-009
//!
//! 逐铜层（scope = 层，path 字节序）用阈值模式线距（[`scan_same_layer`]）列出间距可能低于阈值的
//! 铜岛对：实体为 possible 分岛的岛对，basis 为 net_basis = "geometric_island"、route = "pairs" |
//! "boolean"；半径外的岛对按 judge_beyond 计数（候选缺阈值 → uncertain）。没有铜层时 board scope 为 not_applicable(no_copper_layer)。
//! 底片混有板框等其他内容的铜层（`load::is_mixed_copper_film`）不给 pass，改为 uncertain，fail 保留：这些线
//! 可能把间距不足的铜连成一块。
//! 检查不另行合成（所用几何已在 prepare 中准入、合成并结算）；工作量按每层 SPACING_PAIR_EVAL_MAX
//! 封顶（先计数后求值），超限该层 blocked（measure_work_budget_exceeded），不输出部分列表。

use std::collections::BTreeMap;

use copperlens_geom::spacing::Overflow;
use copperlens_spec::request::AuditCheck;

use super::CheckCtx;
use crate::audit::context::layer_position;
use crate::audit::findings::{FindingSink, Scope, ScopeReport, ScopeResult};
use crate::audit::judge::{ThresholdSet, THRESHOLD_NOT_PROVIDED};
use crate::audit::prepare::{LayerGeometry, PreparedLayer};
use crate::audit::threshold_spacing::{
    overflow_diag, pair_budget_diag, push_entity, radius_nm, scan_same_layer, EntityMeta,
    SameLayer, SameLayerPairs, SameLayerScan, BOOLEAN_HIDDEN_MERGE_POSSIBLE,
};
use crate::load::is_mixed_copper_film;
use crate::measure::config::SPACING_PAIR_EVAL_MAX;
use crate::measure::uncertain::NON_COPPER_CONTENT_ON_FILM;

const CHECK: AuditCheck = AuditCheck::CopperSpacing;

/// copper_spacing 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    let pkg = ctx.pkg;
    if pkg.copper.is_empty() {
        return vec![ScopeReport {
            scope: Scope::Board,
            result: ScopeResult::NotApplicable("no_copper_layer"),
        }];
    }
    pkg.copper
        .iter()
        .map(|layer| scope(ctx, layer, SPACING_PAIR_EVAL_MAX))
        .collect()
}

/// 一个铜层的结果；pair_max 为求值次数上限（run 传 SPACING_PAIR_EVAL_MAX）。
fn scope(ctx: &mut CheckCtx<'_, '_>, layer: &PreparedLayer<'_>, pair_max: u64) -> ScopeReport {
    let path = layer.path;
    let report = |result| ScopeReport {
        scope: Scope::Layer(path.to_owned()),
        result,
    };
    let (items, shapes) = match &layer.geometry {
        LayerGeometry::Ready { items, shapes, .. } => (items, shapes),
        // prepare 已出阻断诊断
        LayerGeometry::Blocked => return report(ScopeResult::Blocked),
        // 按 prepare 契约，请求了 copper_spacing 的铜层不会被跳过
        LayerGeometry::Skipped => return report(ScopeResult::NotApplicable("layer_not_prepared")),
    };
    let set = ctx.profile.thresholds(
        CHECK,
        &ctx.context.selectors(layer_position(layer.role), None),
    );
    let Some(radius) = radius_nm(&set) else {
        return report(ScopeResult::NotApplicable(THRESHOLD_NOT_PROVIDED));
    };
    let input = SameLayer {
        path,
        items,
        shapes,
        region_fill: layer.region_fill,
    };
    let pairs = match scan_same_layer(&input, radius, pair_max) {
        Ok(SameLayerScan::FewerThanTwoIslands) => {
            return report(ScopeResult::NotApplicable("fewer_than_two_islands"))
        }
        Ok(SameLayerScan::BudgetExceeded) => {
            ctx.diags.push(pair_budget_diag(path, CHECK));
            return report(ScopeResult::Blocked);
        }
        Ok(SameLayerScan::Evaluated(pairs)) => pairs,
        Err(Overflow) => {
            ctx.diags.push(overflow_diag(path, CHECK));
            return report(ScopeResult::Blocked);
        }
    };
    match evaluate(&input, pairs, &set, is_mixed_copper_film(layer.layer)) {
        Ok(sink) => report(ScopeResult::Evaluated(sink)),
        Err(Overflow) => {
            ctx.diags.push(overflow_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
    }
}

/// 各岛对的判定；溢出时返回 Err（丢弃 sink，不出部分列表）。
fn evaluate(
    input: &SameLayer<'_>,
    mut pairs: SameLayerPairs,
    set: &ThresholdSet,
    mixed_film: bool,
) -> Result<FindingSink, Overflow> {
    let path = input.path;
    let mut sink = FindingSink::new(CHECK, Scope::Layer(path.to_owned()));
    if pairs.hidden_merge {
        sink.coverage_loss(BOOLEAN_HIDDEN_MERGE_POSSIBLE);
    }
    if mixed_film {
        sink.coverage_loss(NON_COPPER_CONTENT_ON_FILM);
    }
    let coverage_loss = pairs.hidden_merge || mixed_film;
    sink.count_beyond(pairs.pass_beyond, set, coverage_loss);
    let entities = std::mem::take(&mut pairs.entities);
    for tracker in entities.into_values() {
        let meta = EntityMeta {
            layers: vec![path.to_owned()],
            basis: BTreeMap::from([
                ("net_basis", "geometric_island".to_owned()),
                ("route", pairs.route.to_owned()),
            ]),
        };
        push_entity(&mut sink, set, tracker, coverage_loss, meta, |c| {
            pairs.locate(input, c)
        })?;
    }
    Ok(sink)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use copperlens_model::diag::{DiagCode, MeasureCode};
    use copperlens_spec::request::AuditParams;

    use super::*;
    use crate::audit::context::selector_context;
    use crate::audit::prepare::prepare;
    use crate::audit::profile::parse;
    use crate::load::load_board;
    use crate::measure::budget::Limits;

    #[test]
    fn scope_budget_exceeded_blocks_layer() {
        // 三个 C0.5 圆：A–B 间隙 0.3 mm、B–C 0.6 mm，阈值 0.5 mm 时半径扫描要求值 2 次
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("l1.gbr");
        fs::write(
            &file,
            "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
             %ADD10C,0.5*%\nD10*\nX0Y0D03*\nX800000Y0D03*\nX1450000Y887412D03*\nM02*\n",
        )
        .unwrap();
        let loaded = load_board(&[file], &[]).unwrap();
        let profile = parse(
            r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"copper_spacing","when":{},"threshold":"0.5mm"}]}"#,
            false,
        )
        .unwrap();
        let params = AuditParams {
            inputs: Vec::new(),
            overrides: Vec::new(),
            profile: None,
            profile_file: None,
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: vec![CHECK],
            layer: Vec::new(),
        };
        let mut upstream = Vec::new();
        let context = selector_context(&loaded.board, &params, &mut upstream);
        let (pkg, mut budget) = prepare(&loaded, &params, &Limits::DEFAULT, &mut upstream);
        let mut diags = Vec::new();
        let mut ctx = CheckCtx {
            check: CHECK,
            pkg: &pkg,
            profile: &profile,
            context: &context,
            budget: &mut budget,
            diags: &mut diags,
        };
        let layer = &pkg.copper[0];
        let report = scope(&mut ctx, layer, 1);
        assert_eq!(report.scope, Scope::Layer(layer.path.to_owned()));
        assert!(matches!(report.result, ScopeResult::Blocked), "{report:?}");
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(
            diags[0].code,
            DiagCode::from(MeasureCode::WorkBudgetExceeded)
        );
        assert_eq!(
            diags[0].affected_outputs,
            vec![format!("layer:{}/audit/copper_spacing", layer.path)]
        );

        // 上限足够时该层正常评估：A–B 为 fail，其余两对按 judge_beyond 计数
        let mut diags = Vec::new();
        let mut ctx = CheckCtx {
            check: CHECK,
            pkg: &pkg,
            profile: &profile,
            context: &context,
            budget: &mut budget,
            diags: &mut diags,
        };
        let report = scope(&mut ctx, layer, SPACING_PAIR_EVAL_MAX);
        assert!(
            matches!(report.result, ScopeResult::Evaluated(_)),
            "{report:?}"
        );
        assert!(diags.is_empty(), "{diags:?}");
    }
}
