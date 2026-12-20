//! min_spacing：同层不同铜岛之间的最小距离。所有者：TASK-016
//!
//! 距离都在 2 倍缩放单位上精确计算（[`copperlens_geom::distance`]），区间最后一次定向舍入。两条路径：
//!
//! - 图元对路径（层内没有 Clear 极性、没有含 Off 部件的 Group，且层外包框边长 ≤
//!   ANALYTIC_COORD_BOUND_NM）：每个 Dark 图元拆成“核心 ⊕ 半径”的基元——圆为点、圆光圈直线为线段
//!   （圆与胶囊之间解析，method = "analytic"）、圆弧 stroke 为圆弧的内接折线、多边形与 region 为
//!   填充多边形（region 的圆弧同样内接离散，涉及它们的对 method = "polygon_e6"）。近似核心与真实核心
//!   在同一方向上的径向差 ≤ e（离散偏差，圆、胶囊与多边形为 0），所以真实间隙 ∈
//!   [近似 − e_a − e_b, 近似 + e_a + e_b]，近似间隙 = max(0, 核心距离 − 两侧半径)，bound_kind = proven。
//!   岛用两套 union-find（按基元）夹逼真实分岛：certain 只合并确定相接 / 重叠的对（精确锚点——圆心、
//!   直线与圆弧 stroke 的端点——相距不超过两侧半径之和，两侧精确边——region 的 Line 边与 Polygon 的
//!   边——闭线段相交，间隙上界 ≤ 0，或核心相交且有顶点深入对方足够深）；
//!   possible 另外合并间隙下界为 0 的对。候选只取 certain 中不同岛的对（下界）；其中 possible 同岛的对
//!   上界取 UNBOUNDED2，不参与上界，所以区间包含真实最小值。全部候选都是这种对时为 Blocked
//!   （measure_spacing_contact_undecided）；
//! - 布尔路径（其余层）：compose_layer 输出的每个 ScaledShape 为一个候选岛，岛间边距离 g。每个岛边界在
//!   任一方向上偏离真实边界至多 s + D_EMP_NM（s 为全部图元 TASK-013 多边形相对真实形状的偏差上界
//!   [`Deviations`] 的最大值；Off 部件与多轮廓圆弧 region 会使多边形超出真实形状），所以间隙两侧
//!   对称放宽 2·(s + D_EMP_NM)：真实间隙 ∈ [g − 2·(s + D), g + 2·(s + D)]，bound_kind = empirical，
//!   method = "boolean_e6"。形状不一定等于真实岛（ISS-20261219-001）：放宽后间隙下界为 0 的形状对
//!   并入同一 possible 岛（[`boolean_possible_islands`]），这种对的上界取 UNBOUNDED2，全部候选都是
//!   这种对时为 Blocked（measure_spacing_contact_undecided）；Clear 图元、含 Off 部件的 Dark Group
//!   或多轮廓圆弧 region 的偏差 > 0 时（[`outward_deviation`]），合成可能把真实分开的岛合并成一个
//!   形状、漏测其间的间隙，整层下界取 0。
//!
//! 候选对用 rstar 索引（[`ItemIndex`]）按包围盒筛选：搜索半径 R 从 2^16 缩放单位起逐次加倍，直到已找到
//! 的最小上界 ≤ R（未检查的对包围盒相距 > R，间隙必然更大）或 R 覆盖整层。平局按
//! (value, 图元 a 的对象, 图元 b 的对象) 取最小。
//!
//! 工作量（SEC-003）：两条路径对每次核心距离求值（岛阶段与半径循环中的 core_distance / poly_poly）
//! 计数，超过 [`SPACING_PAIR_EVAL_MAX`] 时该层 min_spacing 为 Blocked（measure_work_budget_exceeded）。
//! 最佳对的最近点（[`closest_pair`]）经边索引只看最小距离附近的边对（PERF-004）；poly_poly 的接触
//! 检测只看落在对方包围盒内的顶点与边，布尔路径的形状两两内部不相交，只算边距离（PERF-005）。

use copperlens_geom::boolean::compose::RegionFill;
use copperlens_geom::expand::Item;
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::ScaledShape;
use copperlens_geom::spacing::{
    boolean_possible_islands, boxes_meet, build_prims, closest_pair, core_distance, gap_point_from,
    has_off_parts, outward_deviation, ovf, pair_terms, poly_poly, prim_islands, scale,
    search_limit, shape_polys, span_of, unscale, within, CoreDist, Deviations, IslandScan, Islands,
    Overflow, PossibleScan, Prim, Side, P, UNBOUNDED2,
};
use copperlens_model::diag::{CommonCode, Diagnostic, MeasureCode};
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::interval::BoundKind;
use copperlens_model::source::Span;

use super::area::file_start;
use super::config::{ANALYTIC_COORD_BOUND_NM, D_EMP_NM, SPACING_PAIR_EVAL_MAX};
use super::{Candidate, Length, MeasureValue, MinTracker, NotApplicable};

pub(super) use copperlens_geom::spacing::region_needs_fill;

/// 初始搜索半径（缩放单位）。
const START_RADIUS: i64 = 1 << 16;

/// 线距的输入：一层展开后的图元、该层的 region_fill 覆盖与 compose 的输出形状（布尔路径用）。
pub(crate) struct SpacingInput<'a> {
    pub layer_path: &'a str,
    pub items: &'a [Item],
    pub region_fill: Option<RegionFill>,
    pub shapes: &'a [ScaledShape],
}

/// 一层的 min_spacing。不足两个岛为 NotApplicable（另有 info 诊断 measure_spacing_not_applicable）；
/// 岛的连通无法判定为 Blocked（measure_spacing_contact_undecided）；核心距离求值次数超过
/// SPACING_PAIR_EVAL_MAX 为 Blocked（measure_work_budget_exceeded）；整数运算溢出为 Blocked
/// （arithmetic_overflow）。三种 Blocked 的诊断都登记 `layer:<path>/min_spacing`。
pub(super) fn min_spacing(
    input: &SpacingInput<'_>,
    diags: &mut Vec<Diagnostic>,
) -> MeasureValue<Length> {
    let path = input.layer_path;
    let outcome = match route(input, diags) {
        Route::Pairs => pair_path(input, SPACING_PAIR_EVAL_MAX),
        Route::Boolean => boolean_path(input, SPACING_PAIR_EVAL_MAX),
    };
    match outcome {
        Ok(Spacing::Found(length)) => MeasureValue::Known(length),
        Ok(Spacing::NoPair) => {
            diags.push(
                Diagnostic::new(
                    MeasureCode::SpacingNotApplicable,
                    "the layer has fewer than two separate copper islands; min_spacing does not apply",
                )
                .with_span(file_start(path)),
            );
            MeasureValue::NotApplicable(NotApplicable::FewerThanTwoIslands)
        }
        Ok(Spacing::Undecided { a, b }) => {
            let span = |i: u32| input.items[i as usize].origin.pos.to_span(path);
            let (sa, sb) = (span(a), span(b));
            let at = |s: &Span| format!("{}:{}:{}", s.path, s.line, s.col);
            diags.push(
                Diagnostic::new(
                    MeasureCode::SpacingContactUndecided,
                    format!(
                        "objects at {} and {} may touch (their contact depends on arc discretization); island connectivity cannot be decided, min_spacing is not computed",
                        at(&sa),
                        at(&sb)
                    ),
                )
                .with_span(sa)
                .with_span(sb)
                .blocking([format!("layer:{path}/min_spacing")]),
            );
            MeasureValue::Blocked
        }
        Ok(Spacing::UndecidedShapes { evidence }) => {
            let span = |k: usize| evidence.get(k).cloned().unwrap_or_else(|| file_start(path));
            let (sa, sb) = (span(0), span(1));
            let at = |s: &Span| format!("{}:{}:{}", s.path, s.line, s.col);
            diags.push(
                Diagnostic::new(
                    MeasureCode::SpacingContactUndecided,
                    format!(
                        "copper shapes near {} and {} may touch (their contact depends on arc discretization); island connectivity cannot be decided, min_spacing is not computed",
                        at(&sa),
                        at(&sb)
                    ),
                )
                .with_span(sa)
                .with_span(sb)
                .blocking([format!("layer:{path}/min_spacing")]),
            );
            MeasureValue::Blocked
        }
        Ok(Spacing::BudgetExceeded) => {
            diags.push(
                Diagnostic::new(
                    MeasureCode::WorkBudgetExceeded,
                    format!("min_spacing of layer {path} needs more than {SPACING_PAIR_EVAL_MAX} pair evaluations; it is not computed"),
                )
                .with_span(file_start(path))
                .blocking([format!("layer:{path}/min_spacing")]),
            );
            MeasureValue::Blocked
        }
        Err(Overflow) => {
            diags.push(
                Diagnostic::new(
                    CommonCode::ArithmeticOverflow,
                    "spacing arithmetic overflows i128; min_spacing cannot be computed",
                )
                .with_span(file_start(path))
                .blocking([format!("layer:{path}/min_spacing")]),
            );
            MeasureValue::Blocked
        }
    }
}

/// 一条路径的结果：最小线距；没有可比的岛对；全部候选都是可能接触的对（a、b 为最小候选的图元
/// 下标；布尔路径为形状对，见 UndecidedShapes）；或核心距离求值次数超过 pair_max。
enum Spacing {
    Found(Length),
    NoPair,
    Undecided {
        a: u32,
        b: u32,
    },
    /// 布尔路径：全部候选都是可能同岛的形状对（evidence 为最小候选两侧最近点处的图元）。
    UndecidedShapes {
        evidence: Vec<Span>,
    },
    BudgetExceeded,
}

enum Route {
    Pairs,
    Boolean,
}

/// 路径选择；因坐标范围或 Off 部件改走布尔路径时输出 measure_analytic_range_fallback（info），
/// Clear 极性不另行说明（min_width 的 warning 已指出）。
fn route(input: &SpacingInput<'_>, diags: &mut Vec<Diagnostic>) -> Route {
    let items = input.items;
    if items.iter().any(|i| i.polarity == Polarity::Clear) {
        return Route::Boolean;
    }
    let limit = i128::from(ANALYTIC_COORD_BOUND_NM);
    let too_wide = items
        .iter()
        .map(Item::bbox)
        .reduce(BBox::union)
        .is_some_and(|b| span_of(b) > limit);
    let reason = if too_wide {
        Some(format!(
            "the layer extent exceeds {ANALYTIC_COORD_BOUND_NM} nm; min_spacing uses the boolean path (empirical bound)"
        ))
    } else if items.iter().any(|i| has_off_parts(&i.shape)) {
        Some(
            "the layer has apertures with exposure-off parts (holes, macro clears); min_spacing uses the boolean path (empirical bound)"
                .to_owned(),
        )
    } else {
        None
    };
    match reason {
        Some(message) => {
            diags.push(
                Diagnostic::new(MeasureCode::AnalyticRangeFallback, message)
                    .with_span(file_start(input.layer_path)),
            );
            Route::Boolean
        }
        None => Route::Pairs,
    }
}

// ---------------------------------------------------------------------------
// 图元对路径

/// pair_max：核心距离求值次数上限（岛阶段与半径循环合计）。
fn pair_path(input: &SpacingInput<'_>, pair_max: u64) -> Result<Spacing, Overflow> {
    let prims = build_prims(input.items, input.region_fill)?;
    if prims.len() < 2 {
        return Ok(Spacing::NoPair);
    }
    let boxes: Vec<BBox> = prims.iter().map(|p| p.bbox).collect();
    let index = ItemIndex::new(&boxes);

    // 岛：certain 合并确定相接 / 重叠的对，possible 另外合并间隙下界为 0 的对
    // （certain ⪯ 真实分岛 ⪯ possible）
    let mut evals = 0u64;
    let Islands {
        certain: mut islands,
        mut possible,
    } = match prim_islands(&prims, &index, pair_max, &mut evals)? {
        IslandScan::Done(found) => found,
        IslandScan::BudgetExceeded => return Ok(Spacing::BudgetExceeded),
    };

    // 只有一个岛时没有可比的对（否则搜索半径会一直加倍到整层）
    let first = islands.find(0);
    if (1..prims.len()).all(|i| islands.find(i) == first) {
        return Ok(Spacing::NoPair);
    }

    let extent = ovf(boxes.iter().copied().reduce(BBox::union))?;
    let mut radius = START_RADIUS;
    loop {
        let mut tracker = MinTracker::default();
        for (i, a) in prims.iter().enumerate() {
            for j in index.intersecting(inflate(a.bbox, radius)) {
                let j = j as usize;
                if j <= i || islands.find(i) == islands.find(j) {
                    continue;
                }
                evals += 1;
                if evals > pair_max {
                    return Ok(Spacing::BudgetExceeded);
                }
                let b = &prims[j];
                let (reach, need2) = pair_terms(a, b)?;
                let limit = ovf(reach.checked_add(radius))?;
                if let Some(cd) = core_distance(&a.core, &b.core, limit, need2)? {
                    let mut candidate = pair_candidate(input, &prims, i, j, &cd)?;
                    // 可能同岛：间隙只能作为下界
                    if possible.find(i) == possible.find(j) {
                        candidate.upper2 = UNBOUNDED2;
                    }
                    tracker.push(candidate);
                }
            }
        }
        if tracker
            .upper2()
            .is_some_and(|u| u <= 2 * i128::from(radius))
            || i128::from(radius) >= span_of(extent)
        {
            let Some(best) = tracker.best() else {
                return Ok(Spacing::NoPair);
            };
            let (a, b) = (&prims[best.pair.0], &prims[best.pair.1]);
            if tracker.upper2() == Some(UNBOUNDED2) {
                return Ok(Spacing::Undecided {
                    a: a.item,
                    b: b.item,
                });
            }
            // 最佳对的核心距离（不计入 pair_max）确定 closest_pair 的搜索范围
            let (reach, need2) = pair_terms(a, b)?;
            let limit = ovf(reach.checked_add(radius))?;
            let near = core_distance(&a.core, &b.core, limit, need2)?.map(|cd| cd.bound);
            let (dist, pa, pb) = closest_pair(a.core.side(), b.core.side(), search_limit(near))?;
            let location = gap_point_from(dist, pa, pb, a.diameter, b.diameter)?;
            let path = input.layer_path;
            let evidence = vec![
                input.items[a.item as usize].origin.pos.to_span(path),
                input.items[b.item as usize].origin.pos.to_span(path),
            ];
            return ovf(tracker.finish(location, evidence)).map(Spacing::Found);
        }
        radius = ovf(radius.checked_mul(2))?;
    }
}

/// 一对基元的间隙候选（2 倍缩放单位）：近似间隙 G = max(0, X − d_a − d_b)，真实值 ∈
/// [max(0, G − E), G + E]，E = 2·(e_a + e_b)。
pub(crate) fn pair_candidate(
    input: &SpacingInput<'_>,
    prims: &[Prim],
    i: usize,
    j: usize,
    cd: &CoreDist,
) -> Result<Candidate, Overflow> {
    let (a, b) = (&prims[i], &prims[j]);
    let diameters = i128::from(a.diameter) + i128::from(b.diameter);
    let e2 = 2 * (i128::from(a.dev) + i128::from(b.dev));
    let floor = ovf(i128::try_from(cd.bound.floor).ok())? - diameters;
    let ceil = ovf(i128::try_from(cd.bound.ceil).ok())? - diameters;
    let (floor2, exact) = if ceil <= 0 {
        (0, true)
    } else {
        (floor, cd.bound.is_exact())
    };
    let (oa, ob) = (
        &input.items[a.item as usize].origin,
        &input.items[b.item as usize].origin,
    );
    Ok(Candidate {
        floor2,
        exact,
        lower2: (floor2 - e2).max(0),
        upper2: ceil.max(0) + e2,
        kind: BoundKind::Proven,
        method: if a.analytic && b.analytic {
            "analytic"
        } else {
            "polygon_e6"
        },
        key: [
            u64::from(oa.object),
            u64::from(oa.instance),
            u64::from(ob.object),
            u64::from(ob.instance),
            i as u64,
            j as u64,
        ],
        pair: (i, j),
    })
}

// ---------------------------------------------------------------------------
// 布尔路径

/// pair_max：边距离求值次数上限（possible 分岛扫描与半径循环合计）。
fn boolean_path(input: &SpacingInput<'_>, pair_max: u64) -> Result<Spacing, Overflow> {
    let shapes = shape_polys(input.shapes);
    if shapes.len() < 2 {
        return Ok(Spacing::NoPair);
    }
    let boxes: Vec<BBox> = shapes
        .iter()
        .map(|s| ovf(s.bbox()))
        .collect::<Result<_, _>>()?;
    let index = ItemIndex::new(&boxes);
    let s = deviation(input.items)?;
    let d_emp = i128::from(ovf(scale(D_EMP_NM))?);
    // 两个岛的边界都可能在真实边界的任一侧：每侧 2·(s + D)，2 倍单位
    let widen = 4 * (i128::from(s) + d_emp);
    let mut evals = 0u64;
    // 真实分岛 ⪯ possible：放宽后间隙下界为 0 的形状对可能是同一个真实岛
    let mut possible =
        match boolean_possible_islands(&shapes, &boxes, &index, widen, pair_max, &mut evals)? {
            PossibleScan::Done(found) => found,
            PossibleScan::BudgetExceeded => return Ok(Spacing::BudgetExceeded),
        };
    // 合成多边形可能向外超出真实形状：真实分开的岛可能被合成一个形状，其间的间隙没有被测到
    let s_out = outward_deviation(input.items, &mut Deviations::new(ovf(scale(D_EMP_NM))?))?;
    let extent = ovf(boxes.iter().copied().reduce(BBox::union))?;
    let mut radius = START_RADIUS;
    loop {
        let mut tracker = MinTracker::default();
        for i in 0..shapes.len() {
            for j in index.intersecting(inflate(boxes[i], radius)) {
                let j = j as usize;
                if j <= i {
                    continue;
                }
                evals += 1;
                if evals > pair_max {
                    return Ok(Spacing::BudgetExceeded);
                }
                let found = poly_poly(&shapes[i], &shapes[j], radius, 0, true)?
                    .filter(|d| within(d.bound, radius));
                let Some(cd) = found else {
                    continue;
                };
                let floor = ovf(i128::try_from(cd.bound.floor).ok())?;
                let ceil = ovf(i128::try_from(cd.bound.ceil).ok())?;
                let mut candidate = Candidate {
                    floor2: floor,
                    exact: cd.bound.is_exact(),
                    lower2: (floor - widen).max(0),
                    upper2: ceil + widen,
                    kind: BoundKind::Empirical,
                    method: "boolean_e6",
                    key: [i as u64, j as u64, 0, 0, 0, 0],
                    pair: (i, j),
                };
                // 可能同岛：间隙只能作为下界
                if possible.find(i) == possible.find(j) {
                    candidate.upper2 = UNBOUNDED2;
                }
                tracker.push(candidate);
            }
        }
        if tracker
            .upper2()
            .is_some_and(|u| u <= 2 * i128::from(radius))
            || i128::from(radius) >= span_of(extent)
        {
            let Some(best) = tracker.best() else {
                return Ok(Spacing::NoPair);
            };
            let (a, b) = (&shapes[best.pair.0], &shapes[best.pair.1]);
            // 最佳对的边距离（不计入 pair_max）确定 closest_pair 的搜索范围；只算一次最近点
            let near = poly_poly(a, b, radius, 0, true)?.map(|cd| cd.bound);
            let (dist, pa, pb) = closest_pair(Side::Poly(a), Side::Poly(b), search_limit(near))?;
            let evidence = covering_items(input, [pa, pb])?;
            if tracker.upper2() == Some(UNBOUNDED2) {
                return Ok(Spacing::UndecidedShapes { evidence });
            }
            let location = gap_point_from(dist, pa, pb, 0, 0)?;
            if s_out > 0 {
                tracker.clamp_lower_to_zero();
            }
            return ovf(tracker.finish(location, evidence)).map(Spacing::Found);
        }
        radius = ovf(radius.checked_mul(2))?;
    }
}

/// 布尔路径的证据：包围盒含两个最近点的 Dark 图元中下标最小者（各一个）。
fn covering_items(input: &SpacingInput<'_>, points: [P; 2]) -> Result<Vec<Span>, Overflow> {
    let mut spans = Vec::new();
    for p in points {
        let q = BBox::from_point(ovf(unscale(p))?);
        let found = input
            .items
            .iter()
            .find(|item| item.polarity == Polarity::Dark && boxes_meet(item.bbox(), q));
        if let Some(item) = found {
            spans.push(item.origin.pos.to_span(input.layer_path));
        }
    }
    Ok(spans)
}

/// 布尔路径的偏差上界（缩放单位）：全部图元（不分极性）偏差的最大值。
fn deviation(items: &[Item]) -> Result<i64, Overflow> {
    let mut dev = Deviations::new(ovf(scale(D_EMP_NM))?);
    let mut s = 0i64;
    for item in items {
        s = s.max(ovf(dev.of(&item.shape))?);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use copperlens_geom::expand::{Item, ItemKind, ItemOrigin, Shape};
    use copperlens_model::attrs::AttrSetId;
    use copperlens_model::graphics::{Polarity, SrcPos};
    use copperlens_model::nm::{Nm, Point};

    use super::{pair_path, Spacing, SpacingInput};

    #[test]
    fn pair_budget_exhaustion_is_reported() {
        // 100 条 45° 平行细线：宽 5 µm、间距 10 µm、长 10 mm，包围盒两两相交但不接触
        let step = 14_142; // 10 µm·√2（沿 x 平移）
        let items: Vec<Item> = (0..100)
            .map(|k| Item {
                polarity: Polarity::Dark,
                shape: Shape::Stroke {
                    from: Point {
                        x: Nm(k * step),
                        y: Nm(0),
                    },
                    to: Point {
                        x: Nm(k * step + 7_071_068),
                        y: Nm(7_071_068),
                    },
                    width: Nm(5_000),
                },
                origin: ItemOrigin {
                    object: u32::try_from(k).expect("small"),
                    instance: 0,
                    pos: SrcPos {
                        byte_start: 0,
                        byte_end: 0,
                        line: 1,
                        col: 1,
                    },
                    aperture: None,
                    kind: ItemKind::Draw,
                    attrs: AttrSetId::EMPTY,
                    block: None,
                },
            })
            .collect();
        let input = SpacingInput {
            layer_path: "lines.gbr",
            items: &items,
            region_fill: None,
            shapes: &[],
        };
        assert!(matches!(
            pair_path(&input, 1_000),
            Ok(Spacing::BudgetExceeded)
        ));
        // 预算足够时得到线距：10 µm 间距 − 5 µm 线宽
        match pair_path(&input, u64::MAX) {
            Ok(Spacing::Found(length)) => {
                assert!(length.lower.0 <= 5_000 && 5_000 <= length.upper.0);
            }
            _ => panic!("expected a spacing"),
        }
    }
}
