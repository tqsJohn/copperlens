//! silk_over_pad 检查。所有者：TASK-012
//!
//! 逐丝印层（scope = 层，path 字节序）列出离同面阻焊开窗过近、压上或被开窗包住的丝印：实体为丝印层
//! compose 输出的每个形状（legend 岛），取它到同面全部阻焊层开窗形状的最小跨层距离。两侧来自不同层，
//! 可能重叠或嵌套，所以用 [`poly_poly`] 的非 disjoint 模式（顶点 winding 包含 + 边相交，接触即 0），
//! 不只算边距离。区间为两侧单侧偏差（[`shape_slack`]）之和的双向放宽（empirical，boolean_e6）。
//! 半径内没有开窗的 legend 岛按 judge_beyond 计数；basis 为 operand = "mask_opening"、containment = "winding"。
//! severity 由 profile 给出（silk_over_pad 固定 warning），本检查不覆盖。
//!
//! 没有丝印层时 board scope 为 not_applicable(no_legend_layer)；丝印层 side 未知为
//! not_applicable(legend_side_unknown)；同面没有阻焊层为 not_applicable(no_mask_layer)；丝印层或任一
//! 同面阻焊层几何被阻断时该 scope 为 blocked（prepare 已把 `layer:<legend>/audit/silk_over_pad`
//! 写入阻断诊断，不另出诊断）。检查不另行合成；工作量按每 scope SPACING_PAIR_EVAL_MAX 封顶（先计数
//! 后求值），超限该 scope blocked（measure_work_budget_exceeded），不输出部分列表。
//!
//! 搜索半径 R = scale(radius_nm) + slack_l + max(slack_m) + 1（缩放单位）：形状边距离 > R 的对，
//! 真实间隙 > R − slack_l − slack_m > scale(radius_nm)；真实形状接触而近似形状分开时，近似边距离
//! ≤ slack_l + slack_m < R，一定被求值。R 只用于索引查询与 poly_poly 的搜索上限；每对的接受上限用该对
//! 自身的偏差（[`pair_limit`]：scale(radius_nm) + slack_l + 该开窗所属阻焊层的 slack_m + 1），与该对的
//! 区间放宽一致。

use std::collections::BTreeMap;

use copperlens_geom::expand::Item;
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::ScaledShape;
use copperlens_geom::spacing::{
    closest_pair, gap_point_from, ovf, poly_poly, scale, search_limit, shape_polys, within,
    Overflow, Poly, Side,
};
use copperlens_model::graphics::BBox;
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::Point;
use copperlens_model::source::Span;
use copperlens_spec::request::AuditCheck;

use super::CheckCtx;
use crate::audit::findings::{FindingSink, Scope, ScopeReport, ScopeResult};
use crate::audit::judge::{ThresholdSet, THRESHOLD_NOT_PROVIDED};
use crate::audit::prepare::{LayerGeometry, PreparedLayer};
use crate::audit::threshold_spacing::{
    evidence_at, overflow_diag, pair_budget_diag, push_entity, radius_nm, shape_slack, EntityMeta,
};
use crate::measure::config::SPACING_PAIR_EVAL_MAX;
use crate::measure::{Candidate, MinTracker};

const CHECK: AuditCheck = AuditCheck::SilkOverPad;

/// silk_over_pad 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    let pkg = ctx.pkg;
    if pkg.legends.is_empty() {
        return vec![ScopeReport {
            scope: Scope::Board,
            result: ScopeResult::NotApplicable("no_legend_layer"),
        }];
    }
    pkg.legends
        .iter()
        .map(|legend| scope(ctx, legend, SPACING_PAIR_EVAL_MAX))
        .collect()
}

/// 一层的几何（丝印层或阻焊层）。
struct Operand<'a> {
    path: &'a str,
    items: &'a [Item],
    shapes: &'a [ScaledShape],
}

/// 已就绪层的几何；Blocked / Skipped 时返回对应的 scope 结果。
fn operand<'a>(layer: &'a PreparedLayer<'_>) -> Result<Operand<'a>, ScopeResult> {
    match &layer.geometry {
        LayerGeometry::Ready { items, shapes, .. } => Ok(Operand {
            path: layer.path,
            items,
            shapes,
        }),
        // prepare 已出阻断诊断（含本 legend scope 的输出）
        LayerGeometry::Blocked => Err(ScopeResult::Blocked),
        // 按 prepare 契约，请求了 silk_over_pad 时丝印层与同面阻焊层不会被跳过
        LayerGeometry::Skipped => Err(ScopeResult::NotApplicable("layer_not_prepared")),
    }
}

/// 一个丝印层的结果；pair_max 为求值次数上限（run 传 SPACING_PAIR_EVAL_MAX）。
fn scope(ctx: &mut CheckCtx<'_, '_>, legend: &PreparedLayer<'_>, pair_max: u64) -> ScopeReport {
    let path = legend.path;
    let report = |result| ScopeReport {
        scope: Scope::Layer(path.to_owned()),
        result,
    };
    let silk = match operand(legend) {
        Ok(silk) => silk,
        Err(result) => return report(result),
    };
    let Some(side) = legend.side else {
        return report(ScopeResult::NotApplicable("legend_side_unknown"));
    };
    let mask_layers = ctx.pkg.masks_on(side);
    if mask_layers.is_empty() {
        return report(ScopeResult::NotApplicable("no_mask_layer"));
    }
    let mut masks = Vec::with_capacity(mask_layers.len());
    for layer in mask_layers {
        match operand(layer) {
            Ok(mask) => masks.push(mask),
            Err(result) => return report(result),
        }
    }
    let set = ctx
        .profile
        .thresholds(CHECK, &ctx.context.selectors(None, None));
    let Some(radius) = radius_nm(&set) else {
        return report(ScopeResult::NotApplicable(THRESHOLD_NOT_PROVIDED));
    };
    match evaluate(&silk, &masks, radius, &set, pair_max) {
        Ok(Some(sink)) => report(ScopeResult::Evaluated(sink)),
        Ok(None) => {
            ctx.diags.push(pair_budget_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
        Err(Overflow) => {
            ctx.diags.push(overflow_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
    }
}

/// 同面阻焊层的开窗形状（按 mask path 字节序拼接）与各形状所属的阻焊层下标。
struct Openings {
    polys: Vec<Poly>,
    owner: Vec<usize>,
}

/// 各 legend 岛的判定；求值次数超过 pair_max 时为 Ok(None)，溢出时为 Err（都丢弃 sink，不出部分列表）。
fn evaluate(
    silk: &Operand<'_>,
    masks: &[Operand<'_>],
    radius_nm: i64,
    set: &ThresholdSet,
    pair_max: u64,
) -> Result<Option<FindingSink>, Overflow> {
    let legend_polys = shape_polys(silk.shapes);
    let slack_l = shape_slack(silk.items)?;
    let mut open = Openings {
        polys: Vec::new(),
        owner: Vec::new(),
    };
    let mut slack_m = Vec::with_capacity(masks.len());
    for (k, mask) in masks.iter().enumerate() {
        slack_m.push(shape_slack(mask.items)?);
        for poly in shape_polys(mask.shapes) {
            open.polys.push(poly);
            open.owner.push(k);
        }
    }
    let boxes: Vec<BBox> = open
        .polys
        .iter()
        .map(|p| ovf(p.bbox()))
        .collect::<Result<_, _>>()?;
    let index = ItemIndex::new(&boxes);
    let slack_m_max = slack_m.iter().copied().max().unwrap_or(0);
    let radius = ovf(scale(radius_nm)
        .and_then(|r| r.checked_add(slack_l))
        .and_then(|r| r.checked_add(slack_m_max))
        .and_then(|r| r.checked_add(1)))?;

    let mut trackers: BTreeMap<usize, MinTracker> = BTreeMap::new();
    let mut evals = 0u64;
    for (i, poly) in legend_polys.iter().enumerate() {
        let near = index.intersecting(inflate(ovf(poly.bbox())?, radius));
        for j in near {
            let j = j as usize;
            evals += 1;
            if evals > pair_max {
                return Ok(None);
            }
            let owner = open.owner[j];
            // 每对的接受上限与下方 widen 用同一偏差：边距离 > 该上限的对真实间隙 > radius_nm
            let limit = pair_limit(radius_nm, slack_l, slack_m[owner])?;
            // 非 disjoint：包含（顶点 winding）或边相交时 bound 为 0
            let found = poly_poly(poly, &open.polys[j], radius, 0, false)?
                .filter(|d| within(d.bound, limit));
            let Some(cd) = found else {
                continue;
            };
            let floor = ovf(i128::try_from(cd.bound.floor).ok())?;
            let ceil = ovf(i128::try_from(cd.bound.ceil).ok())?;
            // 两侧边界各可能在真实边界的任一侧：2·slack_l + 2·slack_m（2 倍单位）
            let widen = 2 * (i128::from(slack_l) + i128::from(slack_m[owner]));
            trackers.entry(i).or_default().push(Candidate {
                floor2: floor,
                exact: cd.bound.is_exact(),
                lower2: (floor - widen).max(0),
                upper2: ceil + widen,
                kind: BoundKind::Empirical,
                method: "boolean_e6",
                key: [i as u64, j as u64, owner as u64, 0, 0, 0],
                pair: (i, j),
            });
        }
    }

    let mut sink = FindingSink::new(CHECK, Scope::Layer(silk.path.to_owned()));
    let quiet = legend_polys.len() - trackers.len();
    sink.count_beyond(u64::try_from(quiet).unwrap_or(u64::MAX), set, false);
    for tracker in trackers.into_values() {
        let (_, j) = ovf(tracker.best().map(|c| c.pair))?;
        let mask = &masks[open.owner[j]];
        let meta = EntityMeta {
            layers: vec![silk.path.to_owned(), mask.path.to_owned()],
            basis: BTreeMap::from([
                ("operand", "mask_opening".to_owned()),
                ("containment", "winding".to_owned()),
            ]),
        };
        push_entity(&mut sink, set, tracker, false, meta, |c| {
            locate(silk, masks, &legend_polys, &open, radius, c)
        })?;
    }
    Ok(Some(sink))
}

/// (legend 岛, 开窗) 对的接受上限（缩放单位）= scale(radius_nm) + slack_l + slack_m + 1：丝印侧单侧偏差
/// slack_l 与该开窗所属阻焊层的单侧偏差 slack_m；边距离超过它的对，真实间隙 > radius_nm。
fn pair_limit(radius_nm: i64, slack_l: i64, slack_m: i64) -> Result<i64, Overflow> {
    ovf(scale(radius_nm)
        .and_then(|r| r.checked_add(slack_l))
        .and_then(|r| r.checked_add(slack_m))
        .and_then(|r| r.checked_add(1)))
}

/// 候选 c 的位置与证据：legend 岛与开窗边界的最近点（gap_point_from(…, 0, 0)）；证据为 legend 侧
/// 最近点处的丝印图元与开窗侧最近点处的阻焊图元（见 [`evidence_at`]）。这些求值不计入 pair_max。
fn locate(
    silk: &Operand<'_>,
    masks: &[Operand<'_>],
    legend_polys: &[Poly],
    open: &Openings,
    radius: i64,
    c: &Candidate,
) -> Result<(Point, Vec<Span>), Overflow> {
    let (i, j) = c.pair;
    let (a, b) = (&legend_polys[i], &open.polys[j]);
    let mask = &masks[open.owner[j]];
    let near = poly_poly(a, b, radius, 0, false)?.map(|cd| cd.bound);
    let (dist, pa, pb) = closest_pair(Side::Poly(a), Side::Poly(b), search_limit(near))?;
    let location = gap_point_from(dist, pa, pb, 0, 0)?;
    let mut evidence = evidence_at(silk.path, silk.items, &[pa])?;
    evidence.extend(evidence_at(mask.path, mask.items, &[pb])?);
    Ok((location, evidence))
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
    fn silk_scope_budget_exceeded_blocks_layer() {
        // 两条丝印描边分别离 R1.6X1.6 开窗 0.1 mm：阈值 0.15 mm 时要求值 2 次
        let dir = tempfile::tempdir().unwrap();
        let legend = dir.path().join("silk.gbr");
        let mask = dir.path().join("mask.gbr");
        fs::write(
            &legend,
            "%TF.FileFunction,Legend,Top*%\n%TF.FilePolarity,Positive*%\n%FSLAX46Y46*%\n%MOMM*%\n\
             %LPD*%\nG01*\n%ADD10C,0.15*%\nD10*\nX975000Y-500000D02*\nX975000Y500000D01*\n\
             X-975000Y-500000D02*\nX-975000Y500000D01*\nM02*\n",
        )
        .unwrap();
        fs::write(
            &mask,
            "%TF.FileFunction,Soldermask,Top*%\n%TF.FilePolarity,Negative*%\n%FSLAX46Y46*%\n\
             %MOMM*%\n%LPD*%\n%ADD10R,1.6X1.6*%\nD10*\nX0Y0D03*\nM02*\n",
        )
        .unwrap();
        let loaded = load_board(&[legend, mask], &[]).unwrap();
        let profile = parse(
            r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"silk_over_pad","when":{},"threshold":"0.15mm"}]}"#,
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
        let layer = &pkg.legends[0];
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
            vec![format!("layer:{}/audit/silk_over_pad", layer.path)]
        );

        // 上限足够时该层正常评估：两条描边都是 fail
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

    #[test]
    fn pair_limit_uses_owner_slack() {
        // 上限只含该开窗所属阻焊层的 slack_m，不含全部阻焊层的最大值
        let base = scale(100_000).unwrap();
        assert_eq!(pair_limit(100_000, 5, 0), Ok(base + 6));
        assert_eq!(pair_limit(100_000, 5, 40), Ok(base + 46));
        assert_eq!(pair_limit(i64::MAX, 0, 0), Err(Overflow));
        assert_eq!(pair_limit(0, 1, i64::MAX), Err(Overflow));
    }
}
