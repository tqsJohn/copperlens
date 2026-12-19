//! mask_bridge 检查。所有者：TASK-011
//!
//! 逐阻焊层（scope = 层，path 字节序）用阈值模式线距（[`scan_same_layer`]）列出宽度可能低于阈值的
//! 阻焊桥：桥 = 同一阻焊层上不同开窗岛之间的阻焊材料，即开窗岛间的线距。开窗几何为 prepare 在极性
//! 闸门放行后合成的 compose(L)（Negative 或未声明文件极性，dark = 开窗）；重叠的开窗合并为一个岛
//! （没有桥）。实体为 possible 分岛的开窗岛对，basis 为 net_basis = "geometric_island"、route、
//! opening_operand = "compose"、mask_polarity = "negative" | "unspecified"；半径外的岛对按 judge_beyond 计数
//! （候选缺阈值 → uncertain）。
//! 没有阻焊层时 board scope 为 not_applicable(no_mask_layer)。检查不另行合成（所用几何已在 prepare
//! 中准入、合成并结算）；工作量按每层 SPACING_PAIR_EVAL_MAX 封顶（先计数后求值），超限该层 blocked
//! （measure_work_budget_exceeded），不输出部分列表。开窗内部的 sliver 与开窗到板边的阻焊不检查。

use std::collections::BTreeMap;

use copperlens_geom::spacing::Overflow;
use copperlens_model::board::LayerContent;
use copperlens_model::graphics::FilePolarity;
use copperlens_spec::request::AuditCheck;

use super::CheckCtx;
use crate::audit::findings::{FindingSink, Scope, ScopeReport, ScopeResult};
use crate::audit::judge::{ThresholdSet, THRESHOLD_NOT_PROVIDED};
use crate::audit::prepare::{LayerGeometry, PreparedLayer};
use crate::audit::threshold_spacing::{
    overflow_diag, pair_budget_diag, push_entity, radius_nm, scan_same_layer, EntityMeta,
    SameLayer, SameLayerPairs, SameLayerScan, BOOLEAN_HIDDEN_MERGE_POSSIBLE,
};
use crate::measure::config::SPACING_PAIR_EVAL_MAX;

const CHECK: AuditCheck = AuditCheck::MaskBridge;

/// mask_bridge 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    let pkg = ctx.pkg;
    if pkg.masks.is_empty() {
        return vec![ScopeReport {
            scope: Scope::Board,
            result: ScopeResult::NotApplicable("no_mask_layer"),
        }];
    }
    pkg.masks
        .iter()
        .map(|layer| scope(ctx, layer, SPACING_PAIR_EVAL_MAX))
        .collect()
}

/// 一个阻焊层的结果；pair_max 为求值次数上限（run 传 SPACING_PAIR_EVAL_MAX）。
fn scope(ctx: &mut CheckCtx<'_, '_>, layer: &PreparedLayer<'_>, pair_max: u64) -> ScopeReport {
    let path = layer.path;
    let report = |result| ScopeReport {
        scope: Scope::Layer(path.to_owned()),
        result,
    };
    let (items, shapes) = match &layer.geometry {
        LayerGeometry::Ready { items, shapes, .. } => (items, shapes),
        // 闸门 / prepare 已出阻断诊断
        LayerGeometry::Blocked => return report(ScopeResult::Blocked),
        // 按 prepare 契约，请求了 mask_bridge 的阻焊层不会被跳过
        LayerGeometry::Skipped => return report(ScopeResult::NotApplicable("layer_not_prepared")),
    };
    let set = ctx
        .profile
        .thresholds(CHECK, &ctx.context.selectors(None, None));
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
    match evaluate(&input, pairs, &set, mask_polarity(layer)) {
        Ok(sink) => report(ScopeResult::Evaluated(sink)),
        Err(Overflow) => {
            ctx.diags.push(overflow_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
    }
}

/// basis 回显的文件极性：闸门只放行 Negative 与未声明。
fn mask_polarity(layer: &PreparedLayer<'_>) -> &'static str {
    match &layer.layer.content {
        LayerContent::Gerber(doc) if doc.file_polarity == Some(FilePolarity::Negative) => {
            "negative"
        }
        _ => "unspecified",
    }
}

/// 各开窗岛对的判定；溢出时返回 Err（丢弃 sink，不出部分列表）。
fn evaluate(
    input: &SameLayer<'_>,
    mut pairs: SameLayerPairs,
    set: &ThresholdSet,
    polarity: &'static str,
) -> Result<FindingSink, Overflow> {
    let path = input.path;
    let mut sink = FindingSink::new(CHECK, Scope::Layer(path.to_owned()));
    if pairs.hidden_merge {
        sink.coverage_loss(BOOLEAN_HIDDEN_MERGE_POSSIBLE);
    }
    sink.count_beyond(pairs.pass_beyond, set, pairs.hidden_merge);
    let entities = std::mem::take(&mut pairs.entities);
    for tracker in entities.into_values() {
        let meta = EntityMeta {
            layers: vec![path.to_owned()],
            basis: BTreeMap::from([
                ("net_basis", "geometric_island".to_owned()),
                ("route", pairs.route.to_owned()),
                ("opening_operand", "compose".to_owned()),
                ("mask_polarity", polarity.to_owned()),
            ]),
        };
        push_entity(&mut sink, set, tracker, pairs.hidden_merge, meta, |c| {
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
    fn mask_scope_budget_exceeded_blocks_layer() {
        // 三个 C0.5 开窗：A–B 间隙 0.3 mm、B–C 0.6 mm，阈值 0.5 mm 时半径扫描要求值 2 次
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mask.gbr");
        fs::write(
            &file,
            "%TF.FileFunction,Soldermask,Top*%\n%TF.FilePolarity,Negative*%\n%FSLAX46Y46*%\n\
             %MOMM*%\n%LPD*%\nG01*\n%ADD10C,0.5*%\nD10*\nX0Y0D03*\nX800000Y0D03*\n\
             X1450000Y887412D03*\nM02*\n",
        )
        .unwrap();
        let loaded = load_board(&[file], &[]).unwrap();
        let profile = parse(
            r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"mask_bridge","when":{},"threshold":"0.5mm"}]}"#,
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
        let layer = &pkg.masks[0];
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
            vec![format!("layer:{}/audit/mask_bridge", layer.path)]
        );

        // 上限足够时该层正常评估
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
