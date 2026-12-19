//! 阈值模式线距与 audit 几何公共件。所有者：TASK-009
//!
//! measure 的 min_spacing（[`crate::measure::spacing`]）只求每层的全局最小；audit 要列出所有可能违反
//! 阈值的岛对。本模块在同一套几何原语（[`copperlens_geom::spacing`]）与候选构造
//! （[`pair_candidate`]、[`MinTracker`]）上做固定半径的扫描：
//!
//! - 搜索半径固定为阈值上端（[`radius_nm`]），不做 measure 的倍增搜索；
//! - 路径选择与 measure 相同（[`pair_route`] 不出诊断）：无 Clear 图元、层外包框边长 ≤
//!   ANALYTIC_COORD_BOUND_NM、无含 Off 部件的 Group → 图元对路径，否则布尔路径；
//! - 实体为 possible 分岛的根对 `(min(root_a, root_b), max(root_a, root_b))`，每个实体一个
//!   [`MinTracker`]；possible 同根的对（键两端相同）上界为 UNBOUNDED2，只给下界；
//! - 未访问的 possible 不同岛对（真实间隙 > radius_nm ≥ 每个候选 hi）按 judge_beyond 计数
//!   （[`SameLayerPairs::pass_beyond`] = k·(k − 1)/2 − 已访问的不同根键数，k 为 possible 根数）；
//! - 布尔路径的合成可能隐藏合并（[`outward_deviation`] > 0）时 [`SameLayerPairs::hidden_merge`]
//!   为真，使用者记 coverage_loss（该 scope 不能判 pass）；
//! - 核心距离 / 边距离求值次数（分岛与半径扫描合计）超过 pair_max 时整层 BudgetExceeded，不给部分结果。
//!
//! 不变式（单测 `radius_invariant_unvisited_pairs_exceed_threshold` 守护）：未被访问的 certain 不同
//! 岛对，真实间隙 > radius_nm。图元对路径的搜索半径 R = scale(radius_nm) + 2·max(dev) + 1：基元
//! 包围盒同时包含近似与真实形状，包围盒相距 > R 的对真实间隙 > R；核心距离超过 reach + R
//! （reach 含两侧半径与偏差）的对近似间隙 > R + e_a + e_b，真实间隙 > R。布尔路径的
//! R = scale(radius_nm) + 2·slack + 1（slack 为单侧偏差 [`shape_slack`]）：边距离 > R 的形状对真实
//! 间隙 > R − 2·slack > scale(radius_nm)。
//!
//! 后续检查（mask_bridge、silk_over_pad、hole_to_copper、copper_to_edge、acid_trap）复用
//! [`push_entity`]（判定、定位、finding 组装）、[`evidence_at`]、[`shape_slack`] 与两个阻断诊断
//! [`pair_budget_diag`] / [`overflow_diag`]。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::boolean::compose::RegionFill;
use copperlens_geom::expand::Item;
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{ScaledShape, SCALE_S};
use copperlens_geom::spacing::{
    boolean_possible_islands, boxes_meet, build_prims, closest_pair, core_distance, gap_point_from,
    has_off_parts, outward_deviation, ovf, pair_terms, poly_poly, prim_islands, scale,
    search_limit, shape_polys, span_of, unscale, within, Deviations, IslandScan, Islands, Overflow,
    Poly, PossibleScan, Prim, Side, UnionFind, P, UNBOUNDED2,
};
use copperlens_model::diag::{CommonCode, Diagnostic, MeasureCode};
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::Point;
use copperlens_model::num::div_floor;
use copperlens_model::source::Span;
use copperlens_spec::request::AuditCheck;

use super::findings::{FindingDraft, FindingSink, MeasuredOut, ThresholdOut};
use super::judge::{judge, CheckVerdict, MeasuredInterval, ThresholdSet, Unit};
use super::prepare::layer_output;
use crate::measure::area::file_start;
use crate::measure::config::{ANALYTIC_COORD_BOUND_NM, D_EMP_NM, SPACING_PAIR_EVAL_MAX};
use crate::measure::spacing::{pair_candidate, SpacingInput};
use crate::measure::{Candidate, MinTracker};

/// possible 同岛实体（上界无界）的 measured.uncertain_reasons。
pub(crate) const ISLAND_CONTACT_UNDECIDED: &str = "island_contact_undecided";

/// 布尔路径可能隐藏合并时 scope 的 coverage_loss。
pub(crate) const BOOLEAN_HIDDEN_MERGE_POSSIBLE: &str = "boolean_hidden_merge_possible";

/// 单侧偏差（缩放单位）：各图元 TASK-013 多边形偏差的最大值 + D_EMP_NM（与 measure 布尔路径的
/// deviation() + D_EMP_NM 同义）。形状边界在任一方向上偏离真实边界至多此值。
pub(crate) fn shape_slack(items: &[Item]) -> Result<i64, Overflow> {
    let d_emp = ovf(scale(D_EMP_NM))?;
    let mut dev = Deviations::new(d_emp);
    let mut s = 0i64;
    for item in items {
        s = s.max(ovf(dev.of(&item.shape))?);
    }
    ovf(s.checked_add(d_emp))
}

/// 搜索半径（nm）：有阈值的候选中阈值上端 ⌈hi⌉ 的最大值；全部候选没有阈值（或超出 i64）时为 None。
pub(crate) fn radius_nm(set: &ThresholdSet) -> Option<i64> {
    set.candidates
        .iter()
        .filter_map(|c| c.threshold.as_ref())
        .map(|t| i64::try_from(t.hi.ceil()).ok())
        .collect::<Option<Vec<i64>>>()?
        .into_iter()
        .max()
}

/// 证据：每个点（缩放坐标）unscale 后，取包围盒含该点的第一个 Dark 图元的 span（与
/// measure::spacing::covering_items 同规则）；没有这样的图元时该点不出证据。
pub(crate) fn evidence_at(path: &str, items: &[Item], points: &[P]) -> Result<Vec<Span>, Overflow> {
    let mut spans = Vec::new();
    for &p in points {
        let q = BBox::from_point(ovf(unscale(p))?);
        let found = items
            .iter()
            .find(|item| item.polarity == Polarity::Dark && boxes_meet(item.bbox(), q));
        if let Some(item) = found {
            spans.push(item.origin.pos.to_span(path));
        }
    }
    Ok(spans)
}

/// finding 中与几何无关的部分：所涉层与 basis 键值。
pub(crate) struct EntityMeta {
    pub layers: Vec<String>,
    pub basis: BTreeMap<&'static str, String>,
}

/// 一个实体（一组候选的最小值）的判定与推入：
///
/// - 区间 = tracker 的 [lower2, upper2]（2 倍缩放单位，upper2 = UNBOUNDED2 为无上界）；
/// - judge 为 pass → 只计数，不定位；
/// - 否则 locate(best) 给出位置与证据；有上界时 measured 取 [`MinTracker::finish`] 的长度，无上界时
///   upper 为 null、uncertain_reasons = [island_contact_undecided]；rank_key = 2·measured.lower，
///   tie_key = best.key。
pub(crate) fn push_entity(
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
    let judgement = judge(&interval, set, coverage_loss);
    if judgement.verdict == CheckVerdict::Pass {
        sink.count_pass(1);
        return Ok(());
    }
    let best = ovf(tracker.best().cloned())?;
    let (location, evidence) = locate(&best)?;
    let measured = if upper2 < UNBOUNDED2 {
        MeasuredOut::from_length(&ovf(tracker.finish(location, evidence.clone()))?)
    } else {
        let den = ovf(i128::from(SCALE_S).checked_mul(2))?;
        let nm = |v2: i128| ovf(div_floor(v2, den).and_then(|v| i64::try_from(v).ok()));
        MeasuredOut {
            value: nm(best.floor2)?,
            lower: nm(lower2)?,
            upper: None,
            unit: Unit::Nm,
            bound_kind: best.kind,
            uncertain: true,
            uncertain_reasons: vec![ISLAND_CONTACT_UNDECIDED],
            method: best.method,
        }
    };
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

// ---------------------------------------------------------------------------
// 同层线距

/// 同层线距的输入：一层展开后的图元、region_fill 覆盖与 compose 的输出形状（布尔路径用）。
pub(crate) struct SameLayer<'a> {
    pub path: &'a str,
    pub items: &'a [Item],
    pub shapes: &'a [ScaledShape],
    pub region_fill: Option<RegionFill>,
}

/// [`scan_same_layer`] 的结果。
pub(crate) enum SameLayerScan {
    /// certain 分岛只有一个岛（或不足两个基元 / 形状）。
    FewerThanTwoIslands,
    /// 求值次数超过 pair_max。
    BudgetExceeded,
    Evaluated(SameLayerPairs),
}

/// 半径内的岛对（按 possible 根对聚合）与半径外按 judge_beyond 计数的岛对数。
pub(crate) struct SameLayerPairs {
    /// "pairs" | "boolean"。
    pub route: &'static str,
    /// (min 根, max 根) → 该岛对的最小间距；两端相同为 possible 同岛（上界 UNBOUNDED2）。
    pub entities: BTreeMap<(usize, usize), MinTracker>,
    /// 未访问的 possible 不同岛对数（真实间隙 > radius_nm ≥ 每个候选 hi），使用者按 judge_beyond 计数。
    pub pass_beyond: u64,
    /// 布尔路径的合成可能隐藏合并。
    pub hidden_merge: bool,
    geometry: Geometry,
    /// 搜索半径 R（缩放单位）。
    radius: i64,
}

/// [`SameLayerPairs::locate`] 所需的几何。
enum Geometry {
    Prims(Vec<Prim>),
    Polys(Vec<Poly>),
}

/// 固定半径的同层线距扫描（见模块文档）。radius_nm 为阈值上端（nm），pair_max 为求值次数上限
/// （检查一律传 SPACING_PAIR_EVAL_MAX）。
pub(crate) fn scan_same_layer(
    input: &SameLayer<'_>,
    radius_nm: i64,
    pair_max: u64,
) -> Result<SameLayerScan, Overflow> {
    if pair_route(input.items) {
        scan_pairs(input, radius_nm, pair_max)
    } else {
        scan_boolean(input, radius_nm, pair_max)
    }
}

impl SameLayerPairs {
    /// 候选 c 的位置与证据：图元对路径与 measure pair_path 收尾相同（core_distance → search_limit →
    /// closest_pair → gap_point_from，证据为两图元 span）；布尔路径取两形状的最近点
    /// （gap_point_from(…, 0, 0)，证据见 [`evidence_at`]）。这些求值不计入 pair_max。
    pub(crate) fn locate(
        &self,
        input: &SameLayer<'_>,
        c: &Candidate,
    ) -> Result<(Point, Vec<Span>), Overflow> {
        let (i, j) = c.pair;
        match &self.geometry {
            Geometry::Prims(prims) => {
                let (a, b) = (&prims[i], &prims[j]);
                let (reach, need2) = pair_terms(a, b)?;
                let limit = ovf(reach.checked_add(self.radius))?;
                let near = core_distance(&a.core, &b.core, limit, need2)?.map(|cd| cd.bound);
                let (dist, pa, pb) =
                    closest_pair(a.core.side(), b.core.side(), search_limit(near))?;
                let location = gap_point_from(dist, pa, pb, a.diameter, b.diameter)?;
                let evidence = vec![
                    input.items[a.item as usize].origin.pos.to_span(input.path),
                    input.items[b.item as usize].origin.pos.to_span(input.path),
                ];
                Ok((location, evidence))
            }
            Geometry::Polys(polys) => {
                let (a, b) = (&polys[i], &polys[j]);
                let near = poly_poly(a, b, self.radius, 0, true)?.map(|cd| cd.bound);
                let (dist, pa, pb) =
                    closest_pair(Side::Poly(a), Side::Poly(b), search_limit(near))?;
                let location = gap_point_from(dist, pa, pb, 0, 0)?;
                let evidence = evidence_at(input.path, input.items, &[pa, pb])?;
                Ok((location, evidence))
            }
        }
    }
}

/// 路径选择（与 measure::spacing::route 条件相同，不出诊断）：true 为图元对路径。
fn pair_route(items: &[Item]) -> bool {
    if items.iter().any(|i| i.polarity == Polarity::Clear) {
        return false;
    }
    let too_wide = items
        .iter()
        .map(Item::bbox)
        .reduce(BBox::union)
        .is_some_and(|b| span_of(b) > i128::from(ANALYTIC_COORD_BOUND_NM));
    !too_wide && !items.iter().any(|i| has_off_parts(&i.shape))
}

/// 搜索半径 R = scale(radius_nm) + 2·slack + 1（缩放单位）。
fn search_radius(radius_nm: i64, slack: i64) -> Result<i64, Overflow> {
    ovf(scale(radius_nm)
        .and_then(|r| r.checked_add(slack.checked_mul(2)?))
        .and_then(|r| r.checked_add(1)))
}

/// 实体键：两端 possible 根的 (min, max)。
fn entity_key(possible: &mut UnionFind, i: usize, j: usize) -> (usize, usize) {
    let (pi, pj) = (possible.find(i), possible.find(j));
    (pi.min(pj), pi.max(pj))
}

/// 未访问的 possible 不同岛对数：k·(k − 1)/2 − 已访问的不同根键数。
fn pass_beyond(
    possible: &mut UnionFind,
    n: usize,
    entities: &BTreeMap<(usize, usize), MinTracker>,
) -> u64 {
    let roots: BTreeSet<usize> = (0..n).map(|i| possible.find(i)).collect();
    let k = u64::try_from(roots.len()).unwrap_or(u64::MAX);
    let visited =
        u64::try_from(entities.keys().filter(|(a, b)| a != b).count()).unwrap_or(u64::MAX);
    (k.saturating_mul(k.saturating_sub(1)) / 2).saturating_sub(visited)
}

/// 图元对路径。
fn scan_pairs(
    input: &SameLayer<'_>,
    radius_nm: i64,
    pair_max: u64,
) -> Result<SameLayerScan, Overflow> {
    let prims = build_prims(input.items, input.region_fill)?;
    if prims.len() < 2 {
        return Ok(SameLayerScan::FewerThanTwoIslands);
    }
    let boxes: Vec<BBox> = prims.iter().map(|p| p.bbox).collect();
    let index = ItemIndex::new(&boxes);
    let mut evals = 0u64;
    let Islands {
        mut certain,
        mut possible,
    } = match prim_islands(&prims, &index, pair_max, &mut evals)? {
        IslandScan::Done(found) => found,
        IslandScan::BudgetExceeded => return Ok(SameLayerScan::BudgetExceeded),
    };
    let first = certain.find(0);
    if (1..prims.len()).all(|i| certain.find(i) == first) {
        return Ok(SameLayerScan::FewerThanTwoIslands);
    }

    let dev_max = prims.iter().map(|p| p.dev).max().unwrap_or(0);
    let radius = search_radius(radius_nm, dev_max)?;
    let spacing = SpacingInput {
        layer_path: input.path,
        items: input.items,
        region_fill: input.region_fill,
        shapes: input.shapes,
    };
    let mut entities: BTreeMap<(usize, usize), MinTracker> = BTreeMap::new();
    for (i, a) in prims.iter().enumerate() {
        for j in index.intersecting(inflate(a.bbox, radius)) {
            let j = j as usize;
            if j <= i || certain.find(i) == certain.find(j) {
                continue;
            }
            evals += 1;
            if evals > pair_max {
                return Ok(SameLayerScan::BudgetExceeded);
            }
            let b = &prims[j];
            let (reach, need2) = pair_terms(a, b)?;
            let limit = ovf(reach.checked_add(radius))?;
            let Some(cd) = core_distance(&a.core, &b.core, limit, need2)? else {
                continue;
            };
            let mut candidate = pair_candidate(&spacing, &prims, i, j, &cd)?;
            let key = entity_key(&mut possible, i, j);
            // 可能同岛：间隙只能作为下界
            if key.0 == key.1 {
                candidate.upper2 = UNBOUNDED2;
            }
            entities.entry(key).or_default().push(candidate);
        }
    }
    let pass_beyond = pass_beyond(&mut possible, prims.len(), &entities);
    Ok(SameLayerScan::Evaluated(SameLayerPairs {
        route: "pairs",
        entities,
        pass_beyond,
        hidden_merge: false,
        geometry: Geometry::Prims(prims),
        radius,
    }))
}

/// 布尔路径。
fn scan_boolean(
    input: &SameLayer<'_>,
    radius_nm: i64,
    pair_max: u64,
) -> Result<SameLayerScan, Overflow> {
    let polys = shape_polys(input.shapes);
    if polys.len() < 2 {
        return Ok(SameLayerScan::FewerThanTwoIslands);
    }
    let boxes: Vec<BBox> = polys
        .iter()
        .map(|p| ovf(p.bbox()))
        .collect::<Result<_, _>>()?;
    let index = ItemIndex::new(&boxes);
    let slack = shape_slack(input.items)?;
    // 两个岛的边界都可能在真实边界的任一侧：每侧 2·slack，2 倍单位（与 measure 相同）
    let widen = 4 * i128::from(slack);
    let mut evals = 0u64;
    let mut possible =
        match boolean_possible_islands(&polys, &boxes, &index, widen, pair_max, &mut evals)? {
            PossibleScan::Done(found) => found,
            PossibleScan::BudgetExceeded => return Ok(SameLayerScan::BudgetExceeded),
        };

    let radius = search_radius(radius_nm, slack)?;
    let mut entities: BTreeMap<(usize, usize), MinTracker> = BTreeMap::new();
    for i in 0..polys.len() {
        for j in index.intersecting(inflate(boxes[i], radius)) {
            let j = j as usize;
            if j <= i {
                continue;
            }
            evals += 1;
            if evals > pair_max {
                return Ok(SameLayerScan::BudgetExceeded);
            }
            let found = poly_poly(&polys[i], &polys[j], radius, 0, true)?
                .filter(|d| within(d.bound, radius));
            let Some(cd) = found else {
                continue;
            };
            let floor = ovf(i128::try_from(cd.bound.floor).ok())?;
            let ceil = ovf(i128::try_from(cd.bound.ceil).ok())?;
            let key = entity_key(&mut possible, i, j);
            let candidate = Candidate {
                floor2: floor,
                exact: cd.bound.is_exact(),
                lower2: (floor - widen).max(0),
                // 可能同岛：间隙只能作为下界
                upper2: if key.0 == key.1 {
                    UNBOUNDED2
                } else {
                    ceil + widen
                },
                kind: BoundKind::Empirical,
                method: "boolean_e6",
                key: [i as u64, j as u64, 0, 0, 0, 0],
                pair: (i, j),
            };
            entities.entry(key).or_default().push(candidate);
        }
    }
    let d_emp = ovf(scale(D_EMP_NM))?;
    let hidden_merge = outward_deviation(input.items, &mut Deviations::new(d_emp))? > 0;
    let pass_beyond = pass_beyond(&mut possible, polys.len(), &entities);
    Ok(SameLayerScan::Evaluated(SameLayerPairs {
        route: "boolean",
        entities,
        pass_beyond,
        hidden_merge,
        geometry: Geometry::Polys(polys),
        radius,
    }))
}

// ---------------------------------------------------------------------------
// 阻断诊断

/// 求值次数超过 SPACING_PAIR_EVAL_MAX：measure_work_budget_exceeded，阻断 `layer:<path>/audit/<check>`。
pub(crate) fn pair_budget_diag(path: &str, check: AuditCheck) -> Diagnostic {
    let name = check.as_str();
    Diagnostic::new(
        MeasureCode::WorkBudgetExceeded,
        format!(
            "{name} of layer {path} needs more than {SPACING_PAIR_EVAL_MAX} pair evaluations; it is not audited"
        ),
    )
    .with_span(file_start(path))
    .blocking([layer_output(path, check)])
}

/// 整数运算溢出：arithmetic_overflow，阻断 `layer:<path>/audit/<check>`。
pub(crate) fn overflow_diag(path: &str, check: AuditCheck) -> Diagnostic {
    let name = check.as_str();
    Diagnostic::new(
        CommonCode::ArithmeticOverflow,
        format!("{name} arithmetic of layer {path} overflows i128; it is not audited"),
    )
    .with_span(file_start(path))
    .blocking([layer_output(path, check)])
}

#[cfg(test)]
mod tests {
    use std::fs;

    use copperlens_geom::polygon::SCALE_S;
    use copperlens_model::num::{div_ceil, div_floor};
    use copperlens_spec::envelope::success_json;
    use copperlens_spec::request::{AuditCheck, AuditParams, MeasureKind, MeasureRequest};
    use serde_json::Value;

    use super::*;
    use crate::audit::judge::{parse_threshold, Comparator, RuleSeverity, ThresholdCandidate};
    use crate::audit::prepare::{prepare, LayerGeometry};
    use crate::load::load_board;
    use crate::measure::budget::Limits;

    /// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
    fn copper(body: &str) -> String {
        format!(
            "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n"
        )
    }

    /// 远处的 Clear 矩形 region（不碰任何铜，偏差为 0）：只为让该层走布尔路径。
    const FAR_CLEAR: &str =
        "%LPC*%\nG36*\nX10000000Y10000000D02*\nX10100000Y10000000D01*\nX10100000Y10100000D01*\nX10000000Y10100000D01*\nX10000000Y10000000D01*\nG37*\n";

    /// 三个 C0.5 圆：A–B 间隙 0.3 mm，B–C 0.6 mm，A–C 1.2 mm（圆心距 0.8 / 1.1 / 1.7 mm）。
    const THREE_CIRCLES: &str =
        "%ADD10C,0.5*%\nD10*\nX0Y0D03*\nX800000Y0D03*\nX1450000Y887412D03*\n";

    /// TASK-002 用例 1：A、B 两个 C2.6 圆真实重叠约 40 nm，内接多边形分开；C 与 A 的间隙 0.6 mm。
    const SPLIT_PAIR: &str = "%ADD10C,2.6*%\nD10*\nX0Y0D03*\nX2599764Y31906D03*\nX-3200000Y0D03*\n";

    /// 写出单层 Gerber，经 load_board + prepare 得到该层的几何后调用 f。
    fn with_layer<R>(body: &str, f: impl FnOnce(&SameLayer<'_>) -> R) -> R {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("l1.gbr");
        fs::write(&file, copper(body)).unwrap();
        let loaded = load_board(&[file], &[]).unwrap();
        let params = AuditParams {
            inputs: Vec::new(),
            overrides: Vec::new(),
            profile: None,
            profile_file: None,
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: vec![AuditCheck::CopperSpacing],
            layer: Vec::new(),
        };
        let mut diags = Vec::new();
        let (pkg, _) = prepare(&loaded, &params, &Limits::DEFAULT, &mut diags);
        let layer = &pkg.copper[0];
        let LayerGeometry::Ready { items, shapes, .. } = &layer.geometry else {
            panic!("layer not ready: {diags:?}");
        };
        f(&SameLayer {
            path: layer.path,
            items,
            shapes,
            region_fill: layer.region_fill,
        })
    }

    fn evaluated(scan: Result<SameLayerScan, Overflow>) -> SameLayerPairs {
        match scan {
            Ok(SameLayerScan::Evaluated(pairs)) => pairs,
            Ok(SameLayerScan::FewerThanTwoIslands) => panic!("fewer than two islands"),
            Ok(SameLayerScan::BudgetExceeded) => panic!("budget exceeded"),
            Err(Overflow) => panic!("overflow"),
        }
    }

    /// 2 倍缩放单位 → nm（lower 向下、upper 向上）。
    fn nm_bounds(t: &MinTracker) -> (i128, i128) {
        let den = 2 * i128::from(SCALE_S);
        (
            div_floor(t.lower2().unwrap(), den).unwrap(),
            div_ceil(t.upper2().unwrap(), den).unwrap(),
        )
    }

    #[test]
    fn radius_invariant_unvisited_pairs_exceed_threshold() {
        let pairs = with_layer(THREE_CIRCLES, |input| {
            evaluated(scan_same_layer(input, 500_000, u64::MAX))
        });
        assert_eq!(pairs.route, "pairs");
        assert!(!pairs.hidden_merge);
        // 只有 0.3 mm 的 A–B 在半径内；B–C（0.6 mm）与 A–C（1.2 mm）按 judge_beyond 计数
        assert_eq!(pairs.entities.len(), 1);
        let (&(a, b), tracker) = pairs.entities.iter().next().unwrap();
        assert_ne!(a, b);
        assert_eq!(tracker.best().unwrap().pair, (0, 1));
        let (lower, upper) = nm_bounds(tracker);
        assert!(lower <= 300_000 && 300_000 <= upper, "[{lower}, {upper}]");
        assert_eq!(pairs.pass_beyond, 2);
    }

    #[test]
    fn same_layer_budget_exceeded() {
        let scan = with_layer(THREE_CIRCLES, |input| scan_same_layer(input, 500_000, 1));
        assert!(matches!(scan, Ok(SameLayerScan::BudgetExceeded)));
    }

    #[test]
    fn possible_same_pair_is_unbounded() {
        let body = format!("{SPLIT_PAIR}{FAR_CLEAR}");
        let pairs = with_layer(&body, |input| {
            evaluated(scan_same_layer(input, 1_000_000, u64::MAX))
        });
        assert_eq!(pairs.route, "boolean");
        let same: Vec<&MinTracker> = pairs
            .entities
            .iter()
            .filter(|((a, b), _)| a == b)
            .map(|(_, t)| t)
            .collect();
        assert_eq!(same.len(), 1);
        assert_eq!(same[0].upper2(), Some(UNBOUNDED2));
        // A–C（0.6 mm）是 possible 不同岛对，区间有界且含真值
        let apart: Vec<&MinTracker> = pairs
            .entities
            .iter()
            .filter(|((a, b), _)| a != b)
            .map(|(_, t)| t)
            .collect();
        assert_eq!(apart.len(), 1);
        let (lower, upper) = nm_bounds(apart[0]);
        assert!(lower <= 600_000 && 600_000 <= upper, "[{lower}, {upper}]");
    }

    #[test]
    fn boolean_route_widens_both_sides() {
        let body = format!("%ADD10C,0.5*%\nD10*\nX0Y0D03*\nX800000Y0D03*\n{FAR_CLEAR}");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("l1.gbr");
        fs::write(&file, copper(&body)).unwrap();
        let out = crate::measure::run(&MeasureRequest {
            inputs: vec![file],
            overrides: Vec::new(),
            only: vec![MeasureKind::MinSpacing],
            layer: Vec::new(),
        })
        .unwrap();
        let measured: Value = serde_json::from_str(&success_json("measure", out).unwrap()).unwrap();
        let spacing = &measured["data"]["layers"][0]["min_spacing"];
        assert_eq!(spacing["method"], "boolean_e6", "{measured}");

        let pairs = with_layer(&body, |input| {
            evaluated(scan_same_layer(input, 500_000, u64::MAX))
        });
        assert_eq!(pairs.route, "boolean");
        assert!(!pairs.hidden_merge);
        assert_eq!(pairs.entities.len(), 1);
        let tracker = pairs.entities.values().next().unwrap();
        let (lower, upper) = nm_bounds(tracker);
        assert_eq!(
            (lower, upper),
            (
                i128::from(spacing["lower"].as_i64().unwrap()),
                i128::from(spacing["upper"].as_i64().unwrap())
            ),
            "audit [lower2, upper2] = [{:?}, {:?}], measure {spacing}",
            tracker.lower2(),
            tracker.upper2()
        );
        assert!(lower <= 300_000 && 300_000 <= upper);
    }

    #[test]
    fn radius_is_max_threshold_upper() {
        let candidate = |text: Option<&str>| ThresholdCandidate {
            threshold: text.map(|t| parse_threshold(t).unwrap()),
            comparator: Comparator::MinInclusive,
            severity: RuleSeverity::Error,
            rule: None,
            source: None,
        };
        let set = |texts: &[Option<&str>]| ThresholdSet {
            candidates: texts.iter().map(|&t| candidate(t)).collect(),
            ambiguity: Vec::new(),
        };
        assert_eq!(
            radius_nm(&set(&[Some("0.1mm"), Some("5mil")])),
            Some(127_000)
        );
        assert_eq!(radius_nm(&set(&[None, Some("0.1mm")])), Some(100_000));
        assert_eq!(radius_nm(&set(&[None])), None);
        assert_eq!(radius_nm(&set(&[])), None);
    }
}
