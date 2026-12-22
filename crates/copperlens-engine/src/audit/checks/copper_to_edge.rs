//! copper_to_edge 检查。所有者：TASK-014
//!
//! 铜到板框（locked D11）：逐铜层（scope = 层，path 字节序）列出离 Profile 中心线可能近于阈值的铜岛。
//!
//! - 板框为唯一 Profile 层（角色 profile 的 Gerber 层，与 load.rs 的规则相同）中 Dark 的 Stroke /
//!   ArcStroke 的中心线：Gerber 规定 profile 的中心线就是板框，所以量到中心线，不减描边宽度或刀具
//!   半径。宽度为 0 的描边按宽度 1 nm 构造基元（宽度不参与距离）。其余 Dark 图元（flash、region 等）
//!   不参与距离，每个铜 scope 记 coverage_loss "profile_non_draw_items"（不能判 pass）。
//! - Profile 层是推断的（`LayerIdentity::inferred`）时，板框未必真是板框：每个铜 scope 记 coverage_loss
//!   "profile_inferred"（不能判 pass），fail 保留，finding 的 basis 另有 edge_source = "inferred"。
//! - Profile 层在检查内展开，权重计入包级展开计数器（budget.expand_meter()）。
//! - 铜侧为 prepare 的合成形状，每个形状一个岛（实体），单侧偏差 slack = [`shape_slack`]；中心线基元的
//!   核心为线段或圆弧内接折线（偏差 dev）。区间 = 核心距离 ∓ (slack + dev)，bound_kind empirical、
//!   method boolean_e6。
//! - 阈值按 edge_type 选择器取（只来自 CLI）；未声明时 profile 给出 routed / vcut 两个候选，由 judge
//!   集合比较（不一致时 uncertain，原因 edge_type_undeclared）。basis：edge_basis =
//!   "profile_centerline"、edge_type = routed | vcut | undeclared。
//! - 搜索半径 R = scale(阈值上端) + slack + max(dev) + 1（缩放单位）：包围盒相距 > R 或核心距离 > R 的
//!   （岛, 中心线基元）对，真实距离 > 阈值上端；每对的核心距离上限用该对自身的偏差
//!   （[`pair_limit`]：scale(阈值上端) + slack + 本基元 dev + 1）；没有候选的岛按 judge_beyond 计数。
//! - 板框外铜（ISS-20261219-012 方案 B）：铜岛不接触中心线（没有候选，或区间下界 > 0），且外轮廓有顶点在
//!   全部中心线核心的包围盒（外扩 dev_max + slack）之外时，必在全部闭合板框环之外：距离判定为 fail 的
//!   保持 fail，否则判 uncertain、原因 copper_outside_outline（半径外的计入 counts、记 scope reasons，
//!   半径内的列 finding，见 [`push_outside`]）。不串链、不判闭合，包围盒内的板外铜（异形板凹口、
//!   cutout）仍只按距离判，是已知限制（ISS-20261219-007）。
//! - board scope：没有铜层 → not_applicable(no_copper_layer)；没有 Profile 层 →
//!   not_applicable(no_profile_layer)；多于一个 → blocked(audit_profile_layer_ambiguous)；Profile 几何
//!   被阻断 → blocked(audit_layer_geometry_blocked)；没有中心线 → not_applicable(no_profile_centerline)。
//! - 检查不另行合成；工作量按每个铜 scope 的核心距离求值次数封顶（SPACING_PAIR_EVAL_MAX，先计数后
//!   求值），超限该层 blocked（measure_work_budget_exceeded），不输出部分列表。

use std::collections::BTreeMap;

use copperlens_geom::expand::{Item, Shape};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::ScaledShape;
use copperlens_geom::spacing::{
    boxes_meet, build_prims, closest_pair, core_distance, gap_point_from, ovf, point_box, scale,
    search_limit, shape_polys, Core, Overflow, Prim,
};
use copperlens_model::board::{BoardLayer, LayerContent};
use copperlens_model::diag::{
    AuditCode, CommonCode, DiagId, Diagnostic, ResolveArg, DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use copperlens_spec::request::AuditCheck;

use super::CheckCtx;
use crate::audit::budget::AuditBudget;
use crate::audit::context::layer_position;
use crate::audit::findings::{
    FindingDraft, FindingSink, MeasuredOut, Scope, ScopeReport, ScopeResult, ThresholdOut,
};
use crate::audit::judge::{
    judge, CheckVerdict, MeasuredInterval, ThresholdSet, THRESHOLD_NOT_PROVIDED,
};
use crate::audit::prepare::{board_output, LayerGeometry, PreparedLayer};
use crate::audit::threshold_spacing::{
    evidence_at, overflow_diag, pair_budget_diag, push_entity, radius_nm, shape_slack, EntityMeta,
};
use crate::load::expand_one;
use crate::measure::area::file_start;
use crate::measure::config::SPACING_PAIR_EVAL_MAX;
use crate::measure::{id_list, Candidate, MinTracker};

const CHECK: AuditCheck = AuditCheck::CopperToEdge;

/// Profile 层含中心线以外的 Dark 图元时各铜 scope 的 coverage_loss。
const PROFILE_NON_DRAW_ITEMS: &str = "profile_non_draw_items";

/// Profile 层是推断的（不是声明的）时各铜 scope 的 coverage_loss。
const PROFILE_INFERRED: &str = "profile_inferred";

/// 不接触板框中心线、且外轮廓有顶点在中心线核心包围盒（外扩 dev_max + slack）之外的铜岛：必在全部闭合
/// 板框环之外（ISS-20261219-012 方案 B）。
const COPPER_OUTSIDE_OUTLINE: &str = "copper_outside_outline";

/// copper_to_edge 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    run_with(ctx, SPACING_PAIR_EVAL_MAX)
}

/// [`run`]，每个铜 scope 的求值次数上限为 pair_max。
fn run_with(ctx: &mut CheckCtx<'_, '_>, pair_max: u64) -> Vec<ScopeReport> {
    let pkg = ctx.pkg;
    let board = |result| {
        vec![ScopeReport {
            scope: Scope::Board,
            result,
        }]
    };
    if pkg.copper.is_empty() {
        return board(ScopeResult::NotApplicable("no_copper_layer"));
    }
    let layer = match pkg.profiles.as_slice() {
        [] => return board(ScopeResult::NotApplicable("no_profile_layer")),
        [layer] => *layer,
        layers => {
            ctx.diags.push(ambiguous_diag(layers));
            return board(ScopeResult::Blocked);
        }
    };
    let edge = match centerline(layer, ctx.budget, ctx.diags) {
        Ok(edge) => edge,
        Err(result) => return board(result),
    };
    pkg.copper
        .iter()
        .map(|copper| scope(ctx, copper, &edge, pair_max))
        .collect()
}

/// Profile 中心线：参与距离的描边图元、其基元与索引。
struct Centerline<'a> {
    path: &'a str,
    /// Dark 的 Stroke / ArcStroke（宽度 0 改为 1 nm）；基元的 item 为本列表下标。
    items: Vec<Item>,
    prims: Vec<Prim>,
    index: ItemIndex,
    /// 基元偏差的最大值（缩放单位）。
    dev_max: i64,
    /// 全部基元核心线段端点的包围盒（缩放单位；真实中心线在其外扩 dev_max 以内）。
    core_box: BBox,
    /// 有其他 Dark 图元（不参与距离）。
    non_draw: bool,
    /// Profile 角色是推断的（见 `LayerIdentity::inferred`）。
    inferred: bool,
}

/// 展开唯一的 Profile 层并取中心线；失败时返回 board scope 的结果（阻断诊断已推入 diags）。展开结果
/// （Known 或 Blocked）经 [`AuditBudget::keep_expanded`] 留给后续阶段复用。
fn centerline<'a>(
    layer: &'a BoardLayer,
    budget: &mut AuditBudget,
    diags: &mut Vec<Diagnostic>,
) -> Result<Centerline<'a>, ScopeResult> {
    let path = layer.path.as_str();
    let Some(expanded) = expand_one(layer, budget.expand_meter()) else {
        diags.push(geometry_blocked(path, &geometry_ids(layer)));
        return Err(ScopeResult::Blocked);
    };
    diags.extend(expanded.diagnostics);
    let items = match expanded.items {
        ResultValue::Known(items) => items,
        ResultValue::Blocked(ids) => {
            budget.keep_expanded(path, ResultValue::Blocked(ids.clone()));
            diags.push(geometry_blocked(path, &ids));
            return Err(ScopeResult::Blocked);
        }
    };
    let edge = Centerline::new(path, &items, layer.identity.inferred);
    budget.keep_expanded(path, ResultValue::Known(items));
    match edge {
        Ok(Some(edge)) => Ok(edge),
        Ok(None) => Err(ScopeResult::NotApplicable("no_profile_centerline")),
        Err(Overflow) => {
            diags.push(board_overflow_diag(path));
            Err(ScopeResult::Blocked)
        }
    }
}

impl<'a> Centerline<'a> {
    /// 没有描边图元时为 None。
    fn new(
        path: &'a str,
        items: &[Item],
        inferred: bool,
    ) -> Result<Option<Centerline<'a>>, Overflow> {
        let mut draws = Vec::new();
        let mut non_draw = false;
        for item in items.iter().filter(|i| i.polarity == Polarity::Dark) {
            let mut item = item.clone();
            match &mut item.shape {
                Shape::Stroke { width, .. } | Shape::ArcStroke { width, .. } => {
                    // 只为让 build_prims 产生核心；宽度不参与距离
                    *width = Nm(width.0.max(1));
                    draws.push(item);
                }
                _ => non_draw = true,
            }
        }
        let prims = build_prims(&draws, None)?;
        let Some(core_box) = prims
            .iter()
            .flat_map(|p| p.core.segments().iter().flat_map(|&(a, b)| [a, b]))
            .map(point_box)
            .reduce(BBox::union)
        else {
            return Ok(None);
        };
        let boxes: Vec<BBox> = prims.iter().map(|p| p.bbox).collect();
        Ok(Some(Centerline {
            path,
            items: draws,
            index: ItemIndex::new(&boxes),
            dev_max: prims.iter().map(|p| p.dev).max().unwrap_or(0),
            core_box,
            prims,
            non_draw,
            inferred,
        }))
    }

    /// 板框本身不足以判 pass：有不参与距离的图元，或角色是推断的。
    fn coverage_loss(&self) -> bool {
        self.non_draw || self.inferred
    }
}

/// 一个铜层的几何。
struct Copper<'a> {
    path: &'a str,
    items: &'a [Item],
    shapes: &'a [ScaledShape],
}

/// 一个铜层的结果；pair_max 为求值次数上限。
fn scope(
    ctx: &mut CheckCtx<'_, '_>,
    layer: &PreparedLayer<'_>,
    edge: &Centerline<'_>,
    pair_max: u64,
) -> ScopeReport {
    let path = layer.path;
    let report = |result| ScopeReport {
        scope: Scope::Layer(path.to_owned()),
        result,
    };
    let copper = match &layer.geometry {
        LayerGeometry::Ready { items, shapes, .. } => Copper {
            path,
            items,
            shapes,
        },
        // prepare 已出阻断诊断
        LayerGeometry::Blocked => return report(ScopeResult::Blocked),
        // 按 prepare 契约，请求了 copper_to_edge 的铜层不会被跳过
        LayerGeometry::Skipped => return report(ScopeResult::NotApplicable("layer_not_prepared")),
    };
    let set = ctx.profile.thresholds(
        CHECK,
        &ctx.context.selectors(layer_position(layer.role), None),
    );
    let Some(radius) = radius_nm(&set) else {
        return report(ScopeResult::NotApplicable(THRESHOLD_NOT_PROVIDED));
    };
    let edge_type = ctx
        .context
        .edge_type
        .value
        .map_or("undeclared", |t| t.as_str());
    match evaluate(&copper, edge, &set, radius, edge_type, pair_max) {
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

/// 各铜岛到中心线的判定；求值次数超过 pair_max 时为 None，溢出时为 Err（都不出部分列表）。
fn evaluate(
    copper: &Copper<'_>,
    edge: &Centerline<'_>,
    set: &ThresholdSet,
    radius_nm: i64,
    edge_type: &str,
    pair_max: u64,
) -> Result<Option<FindingSink>, Overflow> {
    let polys = shape_polys(copper.shapes);
    let boxes: Vec<BBox> = polys
        .iter()
        .map(|p| ovf(p.bbox()))
        .collect::<Result<_, _>>()?;
    let cores: Vec<Core> = polys.into_iter().map(Core::Poly).collect();
    let slack = shape_slack(copper.items)?;
    let radius = ovf(scale(radius_nm)
        .and_then(|r| r.checked_add(slack))
        .and_then(|r| r.checked_add(edge.dev_max))
        .and_then(|r| r.checked_add(1)))?;
    // 真实铜在形状外 slack 以内、真实中心线在核心外 dev_max 以内：外轮廓有顶点在 outline 之外的岛，
    // 其真实铜有点在全部闭合板框环的包围盒之外
    let outline = inflate(edge.core_box, ovf(edge.dev_max.checked_add(slack))?);
    let outside: Vec<bool> = copper
        .shapes
        .iter()
        .map(|s| s.outer.iter().any(|&v| !boxes_meet(point_box(v), outline)))
        .collect();

    let mut trackers: BTreeMap<usize, MinTracker> = BTreeMap::new();
    let mut evals = 0u64;
    for (j, core) in cores.iter().enumerate() {
        for k in edge.index.intersecting(inflate(boxes[j], radius)) {
            let k = k as usize;
            evals += 1;
            if evals > pair_max {
                return Ok(None);
            }
            let prim = &edge.prims[k];
            // 每对的上限与下方 widen 用同一偏差：核心距离 > 该上限的对真实距离 > 阈值上端
            let limit = pair_limit(radius_nm, slack, prim.dev)?;
            let Some(cd) = core_distance(&prim.core, core, limit, 0)? else {
                continue;
            };
            let floor = ovf(i128::try_from(cd.bound.floor).ok())?;
            let ceil = ovf(i128::try_from(cd.bound.ceil).ok())?;
            // 铜侧单侧偏差 slack、中心线侧偏差 dev，2 倍单位
            let widen = ovf(i128::from(slack)
                .checked_add(i128::from(prim.dev))
                .and_then(|w| w.checked_mul(2)))?;
            trackers.entry(j).or_default().push(Candidate {
                floor2: floor,
                exact: cd.bound.is_exact(),
                lower2: (floor - widen).max(0),
                upper2: ovf(ceil.checked_add(widen))?,
                kind: BoundKind::Empirical,
                method: "boolean_e6",
                key: [j as u64, k as u64, 0, 0, 0, 0],
                pair: (j, k),
            });
        }
    }

    let mut sink = FindingSink::new(CHECK, Scope::Layer(copper.path.to_owned()));
    if edge.non_draw {
        sink.coverage_loss(PROFILE_NON_DRAW_ITEMS);
    }
    if edge.inferred {
        sink.coverage_loss(PROFILE_INFERRED);
    }
    // 没有候选的岛：板外的先取 judge_beyond 的原因再判 uncertain，其余照常按 judge_beyond 计数
    let beyond = cores.len().saturating_sub(trackers.len());
    let outside_beyond = (0..cores.len())
        .filter(|j| outside[*j] && !trackers.contains_key(j))
        .count();
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    sink.count_beyond(count(beyond - outside_beyond), set, edge.coverage_loss());
    sink.count_beyond_uncertain(
        count(outside_beyond),
        set,
        edge.coverage_loss(),
        COPPER_OUTSIDE_OUTLINE,
    );
    for (j, tracker) in trackers {
        let mut basis = BTreeMap::from([
            ("edge_basis", "profile_centerline".to_owned()),
            ("edge_type", edge_type.to_owned()),
        ]);
        if edge.inferred {
            basis.insert("edge_source", "inferred".to_owned());
        }
        let meta = EntityMeta {
            layers: vec![copper.path.to_owned(), edge.path.to_owned()],
            basis,
        };
        let at = |c: &Candidate| locate(copper, edge, &cores, radius, c);
        // 下界 0 的岛可能接触中心线，照常按距离判
        if outside[j] && ovf(tracker.lower2())? > 0 {
            push_outside(&mut sink, set, tracker, edge.coverage_loss(), meta, at)?;
        } else {
            push_entity(&mut sink, set, tracker, edge.coverage_loss(), meta, at)?;
        }
    }
    Ok(Some(sink))
}

/// 板外铜岛（不接触中心线、外轮廓有顶点在中心线包围盒外）的实体：距离判定为 fail 时与 push_entity 相同
/// （更严，不降级）；否则判 uncertain，reasons 加 copper_outside_outline，并列出 finding（measured 仍为到
/// 中心线的距离区间）。
fn push_outside(
    sink: &mut FindingSink,
    set: &ThresholdSet,
    tracker: MinTracker,
    coverage_loss: bool,
    meta: EntityMeta,
    locate: impl FnOnce(&Candidate) -> Result<(Point, Vec<Span>), Overflow>,
) -> Result<(), Overflow> {
    let lower2 = ovf(tracker.lower2())?;
    let upper2 = ovf(tracker.upper2())?;
    let interval = ovf(MeasuredInterval::from_scaled2(lower2, upper2))?;
    let mut judgement = judge(&interval, set, coverage_loss);
    if judgement.verdict == CheckVerdict::Fail {
        return push_entity(sink, set, tracker, coverage_loss, meta, locate);
    }
    judgement.verdict = CheckVerdict::Uncertain;
    judgement.decided_on = None;
    judgement.reasons.push(COPPER_OUTSIDE_OUTLINE);
    judgement.reasons.sort_unstable();
    judgement.reasons.dedup();
    let best = ovf(tracker.best().cloned())?;
    let (location, evidence) = locate(&best)?;
    // copper_to_edge 的 upper2 总有界（核心距离 ceil + widen）
    let measured = MeasuredOut::from_length(&ovf(tracker.finish(location, evidence.clone()))?);
    let rank_key = ovf(i128::from(measured.lower).checked_mul(2))?;
    sink.push(FindingDraft {
        layers: meta.layers,
        location,
        measured,
        threshold: ThresholdOut::from_set(set),
        judgement,
        rank_key,
        tie_key: best.key,
        basis: meta.basis,
        evidence,
    });
    Ok(())
}

/// （铜岛, 中心线基元）对的核心距离上限（缩放单位）= scale(radius_nm) + slack + dev + 1：铜侧单侧偏差
/// slack 与该基元自身的偏差 dev；核心距离超过它的对，真实距离 > radius_nm。
fn pair_limit(radius_nm: i64, slack: i64, dev: i64) -> Result<i64, Overflow> {
    ovf(scale(radius_nm)
        .and_then(|r| r.checked_add(slack))
        .and_then(|r| r.checked_add(dev))
        .and_then(|r| r.checked_add(1)))
}

/// 候选 c（pair = (岛, 中心线基元)）的位置与证据：中心线与铜岛最近点连线的中点（中心线侧半径取 0，
/// 不减刀具半径）；证据为中心线图元的 span 与铜侧最近点处的铜图元 span。
fn locate(
    copper: &Copper<'_>,
    edge: &Centerline<'_>,
    cores: &[Core],
    radius: i64,
    c: &Candidate,
) -> Result<(Point, Vec<Span>), Overflow> {
    let (j, k) = c.pair;
    let prim = &edge.prims[k];
    let near = core_distance(&prim.core, &cores[j], radius, 0)?.map(|cd| cd.bound);
    let (dist, pa, pb) = closest_pair(prim.core.side(), cores[j].side(), search_limit(near))?;
    let location = gap_point_from(dist, pa, pb, 0, 0)?;
    let mut evidence = vec![edge.items[prim.item as usize].origin.pos.to_span(edge.path)];
    evidence.extend(evidence_at(copper.path, copper.items, &[pb])?);
    Ok((location, evidence))
}

// ---------------------------------------------------------------------------
// board scope 的阻断诊断

/// 多个 Profile 层：audit_profile_layer_ambiguous，每层一个 layer_role 消歧参数。
fn ambiguous_diag(layers: &[&BoardLayer]) -> Diagnostic {
    let n = layers.len();
    let shown: Vec<&str> = layers
        .iter()
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .map(|l| l.path.as_str())
        .collect();
    let mut paths = shown.join(", ");
    if n > DIAG_OUTPUTS_LISTED_MAX {
        paths.push_str(&format!(" and {} more", n - DIAG_OUTPUTS_LISTED_MAX));
    }
    let mut d = Diagnostic::new(
        AuditCode::ProfileLayerAmbiguous,
        format!(
            "{n} layers have the profile role ({paths}); copper_to_edge needs exactly one board outline"
        ),
    );
    for layer in layers {
        d = d.with_resolve(ResolveArg::file_override(
            "layer_role",
            &layer.path,
            "other",
        ));
    }
    d.blocking([board_output(CHECK)])
}

/// Profile 层的 geometry 被阻断时的诊断 id（非 Gerber 层没有）。
fn geometry_ids(layer: &BoardLayer) -> Vec<DiagId> {
    match &layer.content {
        LayerContent::Gerber(doc) => match &doc.geometry {
            ResultValue::Blocked(ids) => ids.clone(),
            ResultValue::Known(_) => Vec::new(),
        },
        LayerContent::Drill(_) | LayerContent::Unparsed => Vec::new(),
    }
}

/// Profile 几何被阻断：audit_layer_geometry_blocked，阻断 `board:board/audit/copper_to_edge`。
fn geometry_blocked(path: &str, ids: &[DiagId]) -> Diagnostic {
    Diagnostic::new(
        AuditCode::LayerGeometryBlocked,
        format!(
            "the geometry of profile layer {path} is blocked (see {}); copper_to_edge is not audited",
            id_list(ids)
        ),
    )
    .with_span(file_start(path))
    .blocking([board_output(CHECK)])
}

/// 中心线基元构造溢出：arithmetic_overflow，阻断 `board:board/audit/copper_to_edge`。
fn board_overflow_diag(path: &str) -> Diagnostic {
    Diagnostic::new(
        CommonCode::ArithmeticOverflow,
        format!(
            "copper_to_edge arithmetic of profile layer {path} overflows i128; it is not audited"
        ),
    )
    .with_span(file_start(path))
    .blocking([board_output(CHECK)])
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use copperlens_geom::expand::WorkMeter;
    use copperlens_model::diag::{DiagCode, MeasureCode};
    use copperlens_spec::request::AuditParams;
    use serde_json::{json, Value};

    use super::*;
    use crate::audit::context::selector_context;
    use crate::audit::findings::assemble;
    use crate::audit::prepare::prepare;
    use crate::audit::profile::parse;
    use crate::load::{load_board, LoadedBoard};
    use crate::measure::budget::Limits;

    /// 顶层铜：C0.5 圆心 (0, 0)。
    const COPPER: &str = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
                          %ADD11C,0.5*%\nD11*\nX0Y0D03*\nM02*\n";

    /// 矩形板框 x, y ∈ [-5, 0.4] mm：焊盘边到右边与上边的中心线都是 0.15 mm。
    fn outline(aperture: &str) -> String {
        format!(
            "%TF.FileFunction,Profile,NP*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
             %ADD10C,{aperture}*%\nD10*\nX-5000000Y-5000000D02*\nX400000Y-5000000D01*\n\
             X400000Y400000D01*\nX-5000000Y400000D01*\nX-5000000Y-5000000D01*\nM02*\n"
        )
    }

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn load(dir: &Path, aperture: &str) -> LoadedBoard {
        let copper = write(dir, "l1.gbr", COPPER);
        let edge = write(dir, "edge.gbr", &outline(aperture));
        load_board(&[copper, edge], &[]).unwrap()
    }

    /// 在 load 出的包上以 pair_max 运行本检查（edge_type 未声明），返回 assemble 后的 data 与诊断。
    fn run_on(loaded: &LoadedBoard, pair_max: u64) -> (Value, Vec<Diagnostic>) {
        let profile = parse(
            r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"copper_to_edge","when":{"edge_type":"routed"},"threshold":"0.2mm"},{"check":"copper_to_edge","when":{"edge_type":"vcut"},"threshold":"0.4mm"}]}"#,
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
        let (pkg, mut budget) = prepare(loaded, &params, &Limits::DEFAULT, &mut upstream);
        assert!(upstream.is_empty(), "{upstream:?}");
        let mut diags = Vec::new();
        let mut ctx = CheckCtx {
            check: CHECK,
            pkg: &pkg,
            profile: &profile,
            context: &context,
            budget: &mut budget,
            diags: &mut diags,
        };
        let reports = run_with(&mut ctx, pair_max);
        let data = assemble(&profile, &context, vec![(CHECK, reports)]).unwrap();
        (serde_json::to_value(&data).unwrap(), diags)
    }

    fn copper_path(loaded: &LoadedBoard) -> String {
        let layer = loaded
            .board
            .layers
            .iter()
            .find(|l| l.path.ends_with("l1.gbr"));
        layer.unwrap().path.clone()
    }

    #[test]
    fn zero_width_profile_strokes_still_form_centerline() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(dir.path(), "0");
        let layer = loaded
            .board
            .layers
            .iter()
            .find(|l| l.path.ends_with("edge.gbr"))
            .unwrap();
        let expanded = expand_one(layer, &mut WorkMeter::new(u64::MAX)).unwrap();
        let items = expanded.items.known().unwrap();
        assert_eq!(items.len(), 4);
        assert!(items
            .iter()
            .all(|i| matches!(i.shape, Shape::Stroke { width: Nm(0), .. })));
        let edge = Centerline::new("edge.gbr", items, false).unwrap().unwrap();
        assert_eq!(edge.prims.len(), 4);
        assert!(!edge.non_draw);
        assert_eq!(edge.dev_max, 0);

        // 宽度为 0 的板框照常评估：焊盘到中心线 0.15 mm，低于 routed / vcut 两个阈值
        let (data, diags) = run_on(&loaded, SPACING_PAIR_EVAL_MAX);
        assert!(diags.is_empty(), "{diags:?}");
        let entry = &data["checks"][0];
        assert_eq!(entry["scope"], format!("layer:{}", copper_path(&loaded)));
        assert_eq!(entry["verdict"], "fail", "{data}");
        assert_eq!(
            entry["counts"],
            json!({"pass": 0, "fail": 1, "uncertain": 0})
        );
        let measured = &data["findings"][0]["measured"];
        let (lower, upper) = (
            measured["lower"].as_i64().unwrap(),
            measured["upper"].as_i64().unwrap(),
        );
        assert!(lower <= 150_000 && 150_000 <= upper, "{measured}");
    }

    #[test]
    fn edge_scope_budget_exceeded_blocks_layer() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(dir.path(), "0.1");
        let path = copper_path(&loaded);
        // 铜岛的搜索框与右边、上边两个中心线基元相交：需要 2 次求值
        let (data, diags) = run_on(&loaded, 1);
        let checks = data["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 1, "{data}");
        assert_eq!(checks[0]["scope"], format!("layer:{path}"));
        assert_eq!(checks[0]["verdict"], "blocked", "{data}");
        assert!(data["findings"].as_array().unwrap().is_empty(), "{data}");
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(
            diags[0].code,
            DiagCode::from(MeasureCode::WorkBudgetExceeded)
        );
        assert_eq!(
            diags[0].affected_outputs,
            vec![format!("layer:{path}/audit/copper_to_edge")]
        );

        // 上限足够时该层正常评估
        let (data, diags) = run_on(&loaded, 2);
        assert_eq!(data["checks"][0]["verdict"], "fail", "{data}");
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn centerline_core_box_spans_core_vertices() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(dir.path(), "0.1");
        let layer = loaded
            .board
            .layers
            .iter()
            .find(|l| l.path.ends_with("edge.gbr"))
            .unwrap();
        let expanded = expand_one(layer, &mut WorkMeter::new(u64::MAX)).unwrap();
        let items = expanded.items.known().unwrap();
        let edge = Centerline::new("edge.gbr", items, false).unwrap().unwrap();
        // 板框 x, y ∈ [-5, 0.4] mm（缩放单位，SCALE_S = 1）
        assert_eq!(
            edge.core_box,
            BBox {
                min: Point {
                    x: Nm(-5_000_000),
                    y: Nm(-5_000_000)
                },
                max: Point {
                    x: Nm(400_000),
                    y: Nm(400_000)
                },
            }
        );
    }

    #[test]
    fn pair_limit_uses_prim_dev() {
        // 上限只含本基元的 dev，不含全局 dev_max
        let base = scale(150_000).unwrap();
        assert_eq!(pair_limit(150_000, 7, 0), Ok(base + 8));
        assert_eq!(pair_limit(150_000, 7, 30), Ok(base + 38));
        assert_eq!(pair_limit(i64::MAX, 0, 0), Err(Overflow));
        assert_eq!(pair_limit(0, i64::MAX, 1), Err(Overflow));
    }
}
