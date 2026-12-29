//! hole_to_copper 检查。所有者：TASK-013
//!
//! 逐铜层（scope = 层，path 字节序）× 每个孔：孔壁到非本孔铜岛的最小距离区间，与孔类别对应的阈值比较。
//!
//! - 孔取自全部 Excellon 文件（hits 与 slots）。文件的格式 / 孔位 / 槽孔 Blocked，或有孔的 tool 不在表中 /
//!   直径 Blocked 时，每个这样的文件一条 audit_hole_tool_diameter_blocked；消息中的上游诊断 id 与缺失 tool
//!   列表按 DIAG_OUTPUTS_LISTED_MAX 封顶。整包有直径已知的孔时只跳过直径未知的孔（例如 Allegro .rou 的槽，
//!   没有刀径或没有选刀，给出格式也不能比较），按可能漏读处理（见下）；孔位未知而给出格式后可能有直径的文件，或
//!   整包没有直径已知的孔时，全部铜层 scope 为 blocked；
//! - 孔类别只来自 Excellon `TA.AperFunction` 的功能字段与镀铜属性（[`class_set`]），不按孔径推测；
//!   类别部分已知时对候选类别逐一取阈值并合并（ambiguity 加 `hole_class_undeclared`），交 judge 做集合
//!   比较，不取最严；
//! - 孔径放量取 profile 的 pth_drill_allowance [min, max]（直径增量）：只含 NPTH 时 [0, 0]，镀铜已知
//!   时 [min, max]，镀铜未知时 [0, max]；profile 未给时 [0, 0]（basis.diameter_basis = "tool_diameter"）；
//! - 铜几何为 prepare 已合成的形状（每个形状一个岛，单侧偏差 [`shape_slack`]），检查不另行合成；
//!   孔核心由 [`build_prims`] 从孔的图元（圆 / 描边 / 圆弧描边，槽孔按胶囊）得到；
//! - owner 三分（[`hole_ownership`]，孔半径区间 [r_lo, r_hi] = 孔径 + 放量 [a_min, a_max] 的一半）：
//!   - 孔心（槽孔取起点）被形状包含 → owner；
//!   - 孔心在形状外轮廓内、且被形状的某个孔轮廓包住（带孔焊盘：光圈自带孔或钻孔位 clear）→ 取该孔轮廓
//!     到孔中心线的距离上界 rmax（圆孔为退化线段 (c, c)，即全部顶点到孔心的最大距离；直线槽为起点到终点，
//!     纯直线路由为各段）：每条孔轮廓边须两端点落在同一段胶囊内（胶囊凸、胶囊并集不凸），取可行段中两端点
//!     距离较大者的最小值，再对全部边取最大。rmax ≤ r_lo + slack → owner（焊盘孔整个被钻掉）；
//!     rmax ≤ r_hi + slack → possible owner；否则为外来铜；含圆弧段的路由只认包含；
//!   - 不按外轮廓包含判 owner：NPTH 外留有间隙的铜环（孔轮廓大于孔）是外来铜，照常比较；
//!   - 是否排除比较由 [`exclusion`] 按孔类别决定。NPTH 没有自家焊环：类别只含 npth 的孔，带孔焊盘即使按
//!     孔轮廓判 owner / possible owner，也按外来铜参与 NPTH 间距比较，只额外产生 npth_copper_ring 的
//!     pad_hole 实体（附加 warning）；孔心被包含仍为 owner；
//!   - 类别含 npth 但不唯一（镀铜未知）时孔轮廓 owner 降为 possible owner，只给下界；
//!   - owner 不参与比较；possible owner 及与 owner / possible owner possible 同岛的其余形状只给下界
//!     （upper = UNBOUNDED2）；
//! - NPTH 孔心落在铜内：额外一个 warning 实体（rule = "npth_copper_ring"，阈值 0nm、min_exclusive，
//!   measured 精确 [0, 0]，method = "containment"），判 fail；孔心不在铜内但有带孔焊盘的 owner /
//!   possible owner 时同一规则的实体 measured = [0, ⌈rmax + slack − r_lo⌉]（empirical，method =
//!   "pad_hole"，取最大的 rmax），上界为 0 时判 fail，否则 uncertain；
//! - 底片混有板框等其他内容的铜层（[`is_mixed_copper_film`]）不给 pass，改为 uncertain，fail 保留：这些线
//!   可能把近处的铜与孔的焊盘连成一块，使它不参与比较；NPTH 铜环实体的判定不变；
//! - 可能漏读钻孔（`BoardModel::drill_gaps`，以及直径未知而跳过的孔）时同样不给 pass：已读到的孔的 fail 不受别的孔
//!   影响，保留；一个孔也没有读到时全部铜层 blocked，不给 no_measured_holes；已读到的孔在某铜层都没有阈值，而
//!   profile 对该层的某类孔有阈值时，该层 blocked，不给 threshold_not_provided；
//! - 工作量按每层 SPACING_PAIR_EVAL_MAX 封顶（分岛与孔扫描合计，先计数后求值），超限该层 blocked
//!   （measure_work_budget_exceeded），不输出部分列表。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::expand::{Item, ItemOrigin, Shape};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{ScaledShape, SCALE_S};
use copperlens_geom::spacing::{
    boolean_possible_islands, build_prims, closest_pair, core_distance, gap_point_from,
    hole_ownership, outward_deviation, ovf, point_box, scale, scaled, search_limit, shape_polys,
    Core, Deviations, HoleOwnership as Ownership, Overflow, PossibleScan, Prim, Seg, UNBOUNDED2,
};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::diag::{
    AuditCode, DiagCode, DiagId, Diagnostic, ExcellonCode, ResolveArg, DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::drill::{DrillDoc, DrillFunction, Plating, SlotPath};
use copperlens_model::graphics::{BBox, Polarity, Segment, SrcPos};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_spec::request::AuditCheck;

use super::CheckCtx;
use crate::audit::context::{layer_position, HoleClass, LayerPosition};
use crate::audit::findings::{
    FindingDraft, FindingSink, MeasuredOut, Scope, ScopeReport, ScopeResult, ThresholdOut,
};
use crate::audit::judge::{
    judge, Comparator, MeasuredInterval, Rational, RuleSeverity, Threshold, ThresholdCandidate,
    ThresholdSet, Unit, THRESHOLD_NOT_PROVIDED,
};
use crate::audit::prepare::{layer_output, LayerGeometry, PreparedLayer, PreparedPackage};
use crate::audit::profile::Allowance;
use crate::audit::threshold_spacing::{
    evidence_at, overflow_diag, pair_budget_diag, push_entity, radius_nm, shape_slack, EntityMeta,
    BOOLEAN_HIDDEN_MERGE_POSSIBLE,
};
use crate::load::{gap_ids, is_mixed_copper_film, synthetic_kind};
use crate::measure::area::file_start;
use crate::measure::config::{D_EMP_NM, SPACING_PAIR_EVAL_MAX};
use crate::measure::uncertain::NON_COPPER_CONTENT_ON_FILM;
use crate::measure::{id_list, Candidate, MinTracker};

const CHECK: AuditCheck = AuditCheck::HoleToCopper;

/// 可能漏读钻孔时 scope 的 coverage_loss。
const HOLES_MAY_BE_MISSING: &str = "holes_may_be_missing";

/// 孔类别不唯一（候选类别逐一取阈值后合并）时 ThresholdSet 的 ambiguity。
const HOLE_CLASS_UNDECLARED: &str = "hole_class_undeclared";

/// NPTH 孔心落在铜内的规则名。
const NPTH_COPPER_RING: &str = "npth_copper_ring";

/// 孔类别集合（Via < Pth < Npth 有序）。
const VIA: &[HoleClass] = &[HoleClass::Via];
const PTH: &[HoleClass] = &[HoleClass::Pth];
const NPTH: &[HoleClass] = &[HoleClass::Npth];
const VIA_PTH: &[HoleClass] = &[HoleClass::Via, HoleClass::Pth];
const VIA_NPTH: &[HoleClass] = &[HoleClass::Via, HoleClass::Npth];
const PTH_NPTH: &[HoleClass] = &[HoleClass::Pth, HoleClass::Npth];
const ALL_CLASSES: &[HoleClass] = &[HoleClass::Via, HoleClass::Pth, HoleClass::Npth];

/// 孔的候选类别：只由镀铜属性与 `TA.AperFunction` 功能字段决定（与孔径无关）。
fn class_set(plating: Plating, function: Option<DrillFunction>) -> &'static [HoleClass] {
    match (plating, function) {
        (Plating::NonPlated, _) => NPTH,
        (Plating::Plated, Some(DrillFunction::Via)) => VIA,
        (Plating::Plated, Some(DrillFunction::Component)) => PTH,
        (Plating::Plated, None) => VIA_PTH,
        (Plating::Unknown, Some(DrillFunction::Via)) => VIA_NPTH,
        (Plating::Unknown, Some(DrillFunction::Component)) => PTH_NPTH,
        (Plating::Unknown, None) => ALL_CLASSES,
    }
}

fn class_name(c: HoleClass) -> &'static str {
    match c {
        HoleClass::Via => "via",
        HoleClass::Pth => "pth",
        HoleClass::Npth => "npth",
    }
}

/// 孔径放量（直径增量，nm）[a_min, a_max] 与 basis.diameter_basis。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HoleAllowance {
    min: i64,
    max: i64,
    basis: &'static str,
}

/// 只含 NPTH → [0, 0]；镀铜已知 → [⌊min⌋, ⌈max⌉]；镀铜未知 → [0, ⌈max⌉]；profile 未给 → [0, 0]。
fn allowance(
    classes: &[HoleClass],
    plating: Plating,
    profile: Option<&Allowance>,
) -> Result<HoleAllowance, Overflow> {
    let none = HoleAllowance {
        min: 0,
        max: 0,
        basis: "tool_diameter",
    };
    let Some(a) = profile else {
        return Ok(none);
    };
    if classes == NPTH {
        return Ok(none);
    }
    let int = |v: i128| ovf(i64::try_from(v).ok());
    let max = int(a.max.hi.ceil())?;
    let min = match plating {
        Plating::Unknown => 0,
        Plating::Plated | Plating::NonPlated => int(a.min.lo.floor())?,
    };
    Ok(HoleAllowance {
        min,
        max,
        basis: "tool_diameter_plus_allowance",
    })
}

/// 一个孔（钻孔或槽孔）。
struct Hole<'a> {
    /// pkg.drills 中的文件下标。
    file: usize,
    /// 文件内的孔下标（hits 在前，slots 接续）。
    index: usize,
    path: &'a str,
    /// 孔心（槽孔取起点），nm。
    center: Point,
    pos: SrcPos,
    classes: &'static [HoleClass],
    plating: Plating,
    function: Option<DrillFunction>,
    allowance: HoleAllowance,
    /// 本孔在 [`HoleTable::prims`] 中的基元（直径为 0 的孔没有基元）。
    prims: Vec<usize>,
    /// 圆孔（hits）；直径为 0 时用于取退化中心线。
    round: bool,
    /// 孔中心线（缩放坐标，见 [`centerline`]）；None 时孔轮廓规则不适用（含圆弧段的路由、直径为 0 的槽孔）。
    centerline: Option<Vec<Seg>>,
}

/// 全部孔与孔核心。
struct HoleTable<'a> {
    holes: Vec<Hole<'a>>,
    prims: Vec<Prim>,
    /// 可能漏读钻孔（`BoardModel::drill_gaps`）或跳过了直径未知的孔的文件。
    missing: Vec<&'a str>,
}

/// hole_to_copper 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    run_with(ctx, SPACING_PAIR_EVAL_MAX)
}

/// pair_max 为每层的求值次数上限（run 传 SPACING_PAIR_EVAL_MAX）。
fn run_with(ctx: &mut CheckCtx<'_, '_>, pair_max: u64) -> Vec<ScopeReport> {
    let pkg = ctx.pkg;
    let board = |reason| {
        vec![ScopeReport {
            scope: Scope::Board,
            result: ScopeResult::NotApplicable(reason),
        }]
    };
    if pkg.copper.is_empty() {
        return board("no_copper_layer");
    }
    let holes: u64 = pkg
        .drills
        .iter()
        .flat_map(|(_, doc)| doc.counts.values())
        .map(|c| c.hits.saturating_add(c.slots))
        .fold(0, u64::saturating_add);
    let gaps = pkg.board.drill_gaps();
    if holes == 0 && gaps.is_empty() {
        return board("no_measured_holes");
    }

    let layer_report = |layer: &PreparedLayer<'_>, result| ScopeReport {
        scope: Scope::Layer(layer.path.to_owned()),
        result,
    };
    if drills_blocked(ctx, if holes == 0 { &gaps } else { &[] }) {
        return pkg
            .copper
            .iter()
            .map(|layer| layer_report(layer, ScopeResult::Blocked))
            .collect();
    }
    let table = match hole_table(ctx) {
        Ok(table) => table,
        Err(Overflow) => {
            return pkg
                .copper
                .iter()
                .map(|layer| {
                    if !matches!(layer.geometry, LayerGeometry::Blocked) {
                        ctx.diags.push(overflow_diag(layer.path, CHECK));
                    }
                    layer_report(layer, ScopeResult::Blocked)
                })
                .collect();
        }
    };
    let mut uncompared = Vec::new();
    let reports = pkg
        .copper
        .iter()
        .map(|layer| scope(ctx, layer, &table, pair_max, &mut uncompared))
        .collect();
    if !uncompared.is_empty() {
        for path in &table.missing {
            let reason = "the profile has no threshold for the holes that were read";
            let d = missing_holes(pkg, path, reason).blocking(uncompared.iter().cloned());
            ctx.diags.push(d);
        }
    }
    reports
}

// ---------------------------------------------------------------------------
// 钻孔可用性与孔表

/// 格式 / 孔位 / 槽孔 Blocked，或被使用的 tool 不在表中 / 直径 Blocked 的文件各出一条
/// audit_hole_tool_diameter_blocked，阻断全部非 Blocked 铜层的 hole_to_copper；整包有直径已知的孔时，只跳过直径
/// 未知的孔的文件不阻断。gaps 为一个孔也没有读到时可能漏读钻孔的文件，同样各出一条。有任一阻断时返回 true。
fn drills_blocked(ctx: &mut CheckCtx<'_, '_>, gaps: &[&str]) -> bool {
    let pkg = ctx.pkg;
    let outputs: Vec<String> = pkg
        .copper
        .iter()
        .filter(|l| !matches!(l.geometry, LayerGeometry::Blocked))
        .map(|l| layer_output(l.path, CHECK))
        .collect();
    let sized = pkg.drills.iter().any(|(_, doc)| has_sized_hole(doc));
    let mut reported: Vec<&str> = Vec::new();
    for &(path, doc) in &pkg.drills {
        let skip = sized && (is_located(doc) || is_unsized(doc, pkg.upstream));
        let Some(mut d) = file_blocked(path, doc, pkg.upstream, skip) else {
            continue;
        };
        if !skip {
            reported.push(path);
            d = d.blocking(outputs.iter().cloned());
        }
        if !outputs.is_empty() {
            ctx.diags.push(d);
        }
    }
    for &path in gaps {
        if reported.contains(&path) {
            continue;
        }
        reported.push(path);
        if !outputs.is_empty() {
            let d = missing_holes(pkg, path, "no hole was read");
            ctx.diags.push(d.blocking(outputs.iter().cloned()));
        }
    }
    !reported.is_empty()
}

/// 已读到的孔不足以给出结论，而 path 可能漏读钻孔的诊断（不含 affected_outputs）；原因为 [`gap_ids`] 与孔的直径未知。
fn missing_holes(pkg: &PreparedPackage<'_>, path: &str, reason: &str) -> Diagnostic {
    let mut ids = gap_ids(pkg.upstream, path);
    let doc = pkg.drills.iter().find(|(p, _)| *p == path);
    let unsized_ids = doc
        .into_iter()
        .flat_map(|(_, doc)| used_diameters(doc).flatten().filter_map(blocked_ids))
        .flatten();
    for id in unsized_ids {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    Diagnostic::new(
        AuditCode::HoleToolDiameterBlocked,
        format!(
            "{reason} and holes of {path} may be missing (see {}); hole_to_copper is not computed",
            id_list(&ids)
        ),
    )
    .with_span(file_start(path))
}

/// 有孔或槽的 tool 的直径；tool 不在表中时为 None。
fn used_diameters(doc: &DrillDoc) -> impl Iterator<Item = Option<&ResultValue<Nm>>> {
    doc.counts
        .iter()
        .filter(|(_, c)| c.hits > 0 || c.slots > 0)
        .map(|(tool, _)| doc.tools.get(tool).map(|t| &t.diameter))
}

/// 有直径已知的孔或槽。
fn has_sized_hole(doc: &DrillDoc) -> bool {
    used_diameters(doc).any(|d| d.is_some_and(|d| d.known().is_some()))
}

/// 格式、孔位与槽孔都已知（tool 直径不一定）。
fn is_located(doc: &DrillDoc) -> bool {
    doc.format.known().is_some() && doc.hits.known().is_some() && doc.slots.known().is_some()
}

/// 有没有选刀的孔或槽：不属于任何 tool，不在 counts 中。
fn has_toolless_hole(doc: &DrillDoc, upstream: &[Diagnostic]) -> bool {
    let missing = DiagCode::Excellon(ExcellonCode::ToolChangeMissing);
    blocked_ids(&doc.hits).is_some_and(|ids| {
        upstream
            .iter()
            .any(|d| d.code == missing && ids.contains(&d.id))
    })
}

/// 有孔或槽，它们的直径都未知（没有选刀的也算），而且不只是因为格式未知：给出格式也不能比较。
fn is_unsized(doc: &DrillDoc, upstream: &[Diagnostic]) -> bool {
    let format = blocked_ids(&doc.format).map_or(&[][..], Vec::as_slice);
    let mut used = used_diameters(doc).peekable();
    (used.peek().is_some() || has_toolless_hole(doc, upstream))
        && used.all(|d| match d {
            None => true,
            Some(ResultValue::Known(_)) => false,
            Some(ResultValue::Blocked(ids)) => ids.iter().any(|id| !format.contains(id)),
        })
}

/// 一个钻孔文件的阻断诊断（不含 affected_outputs）；孔全部可用时为 None。skip 时只跳过直径未知的孔。
fn file_blocked(
    path: &str,
    doc: &DrillDoc,
    upstream: &[Diagnostic],
    skip: bool,
) -> Option<Diagnostic> {
    let mut ids: BTreeSet<DiagId> = BTreeSet::new();
    let mut whole_file = false;
    for value in [
        blocked_ids(&doc.format),
        blocked_ids(&doc.hits),
        blocked_ids(&doc.slots),
    ]
    .into_iter()
    .flatten()
    {
        whole_file = true;
        ids.extend(value.iter().cloned());
    }
    let mut holes = 0u64;
    let mut first: Option<SrcPos> = None;
    let mut missing: BTreeSet<u32> = BTreeSet::new();
    if whole_file {
        holes = doc
            .counts
            .values()
            .map(|c| c.hits.saturating_add(c.slots))
            .fold(0, u64::saturating_add);
        if skip {
            let diameters = used_diameters(doc).flatten().filter_map(blocked_ids);
            ids.extend(diameters.flatten().cloned());
        }
    } else {
        let hits = doc
            .hits
            .known()
            .into_iter()
            .flatten()
            .map(|h| (h.tool, h.pos));
        let slots = doc
            .slots
            .known()
            .into_iter()
            .flatten()
            .map(|s| (s.tool, s.pos));
        for (tool, pos) in hits.chain(slots) {
            match doc.tools.get(&tool).map(|t| &t.diameter) {
                Some(ResultValue::Known(_)) => continue,
                Some(ResultValue::Blocked(more)) => ids.extend(more.iter().cloned()),
                None => {
                    missing.insert(tool);
                }
            }
            holes += 1;
            first.get_or_insert(pos);
        }
        if holes == 0 {
            return None;
        }
    }
    let ids: Vec<DiagId> = ids.into_iter().collect();
    let mut reasons = Vec::new();
    if !ids.is_empty() {
        let names: Vec<String> = ids.iter().map(|id| id.0.clone()).collect();
        reasons.push(format!("see {}", capped_list(&names)));
    }
    if !missing.is_empty() {
        let tools: Vec<String> = missing.iter().map(|t| format!("T{t}")).collect();
        reasons.push(format!(
            "tool(s) {} not in the tool table",
            capped_list(&tools)
        ));
    }
    let span = first.map_or_else(|| file_start(path), |pos| pos.to_span(path));
    let effect = if skip {
        "they are not compared and no layer passes"
    } else {
        "hole_to_copper is not computed"
    };
    // 跳过的孔都没有选刀时 counts 中没有它们的数目
    let holes = if skip && holes == 0 {
        "the".to_owned()
    } else {
        holes.to_string()
    };
    let mut d = Diagnostic::new(
        AuditCode::HoleToolDiameterBlocked,
        format!(
            "{holes} hole(s) in {path} have no determined position or tool diameter ({}); {effect}",
            reasons.join("; ")
        ),
    )
    .with_span(span);
    for source in upstream.iter().filter(|u| ids.contains(&u.id)) {
        for arg in &source.resolve_with {
            if arg.arg == "excellon_format" && !d.resolve_with.contains(arg) {
                d.resolve_with.push(arg.clone());
            }
        }
    }
    Some(d)
}

/// 前 DIAG_OUTPUTS_LISTED_MAX 项以 ", " 连接，超出时追加 " and N more"。
fn capped_list(items: &[String]) -> String {
    let mut text = items
        .iter()
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if items.len() > DIAG_OUTPUTS_LISTED_MAX {
        text.push_str(&format!(
            " and {} more",
            items.len() - DIAG_OUTPUTS_LISTED_MAX
        ));
    }
    text
}

fn blocked_ids<T>(value: &ResultValue<T>) -> Option<&Vec<DiagId>> {
    match value {
        ResultValue::Known(_) => None,
        ResultValue::Blocked(ids) => Some(ids),
    }
}

/// 全部直径已知的孔（孔位不可用而不能跳过的文件已由 [`drills_blocked`] 阻断）与孔核心；功能 / 镀铜未知的 Info
/// 诊断推入 ctx.diags。
fn hole_table<'a>(ctx: &mut CheckCtx<'_, 'a>) -> Result<HoleTable<'a>, Overflow> {
    let pkg = ctx.pkg;
    let profile_allowance = ctx.profile.pth_drill_allowance.as_ref();
    let mut missing = pkg.board.drill_gaps();
    let mut holes = Vec::new();
    let mut items = Vec::new();
    // items[k] 所属的孔
    let mut owner = Vec::new();
    for (file, &(path, doc)) in pkg.drills.iter().enumerate() {
        // 跳过的孔已由 drills_blocked 报过
        let mut skipped = !is_located(doc);
        let (mut function_unknown, mut plating_unknown) = (0u64, 0u64);
        let hits = doc.hits.known().into_iter().flatten();
        let slots = doc.slots.known().into_iter().flatten();
        let entries = hits
            .map(|h| (h.tool, h.pos, h.at, None))
            .chain(slots.map(|s| (s.tool, s.pos, slot_start(&s.path), Some(&s.path))));
        for (index, (tool, pos, center, slot)) in entries.enumerate() {
            let sized = doc
                .tools
                .get(&tool)
                .and_then(|t| t.diameter.known().map(|&d| (t, d)));
            let Some((tool, diameter)) = sized else {
                skipped = true;
                continue;
            };
            let plating = tool.plating.value;
            let classes = class_set(plating, tool.function);
            match (plating, tool.function) {
                (Plating::Plated, None) => function_unknown += 1,
                (Plating::Unknown, _) => plating_unknown += 1,
                _ => {}
            }
            let shapes = match slot {
                None => vec![Shape::Circle { center, diameter }],
                Some(path) => slot_shapes(path, diameter),
            };
            for shape in shapes {
                items.push(hole_item(index, pos, shape));
                owner.push(holes.len());
            }
            holes.push(Hole {
                file,
                index,
                path,
                center,
                pos,
                classes,
                plating,
                function: tool.function,
                allowance: allowance(classes, plating, profile_allowance)?,
                prims: Vec::new(),
                round: slot.is_none(),
                centerline: None,
            });
        }
        if skipped && !missing.contains(&path) {
            missing.push(path);
        }
        if function_unknown > 0 {
            ctx.diags.push(
                Diagnostic::new(
                    AuditCode::DrillFunctionUnknown,
                    format!(
                        "{function_unknown} plated hole(s) in {path} do not declare ViaDrill or ComponentDrill; via and PTH thresholds are both applied"
                    ),
                )
                .with_span(file_start(path)),
            );
        }
        if plating_unknown > 0 {
            let d = Diagnostic::new(
                AuditCode::DrillPlatingUnknown,
                format!(
                    "{plating_unknown} hole(s) in {path} have unknown plating; NPTH thresholds are also applied and the drill allowance is taken as [0, max]"
                ),
            )
            .with_span(file_start(path));
            ctx.diags
                .push(
                    [Plating::Plated, Plating::NonPlated]
                        .into_iter()
                        .fold(d, |d, value| {
                            d.with_resolve(ResolveArg::file_override(
                                "drill_plating",
                                path,
                                value.as_str(),
                            ))
                        }),
                );
        }
    }
    let prims = build_prims(&items, None)?;
    for (k, prim) in prims.iter().enumerate() {
        holes[owner[prim.item as usize]].prims.push(k);
    }
    for hole in &mut holes {
        hole.centerline = centerline(hole, &prims)?;
    }
    Ok(HoleTable {
        holes,
        prims,
        missing,
    })
}

/// 孔中心线：本孔全部基元的核心线段（圆孔为退化段 (c, c)，直线槽 / 纯直线路由为各段，顺序同基元）；任一基元非 analytic（圆弧段）时为 None；没有基元（直径为 0）时圆孔取 [(c, c)]，槽孔为 None。
fn centerline(hole: &Hole<'_>, prims: &[Prim]) -> Result<Option<Vec<Seg>>, Overflow> {
    if hole.prims.is_empty() {
        if !hole.round {
            return Ok(None);
        }
        let c = ovf(scaled(hole.center))?;
        return Ok(Some(vec![(c, c)]));
    }
    let mut segs = Vec::new();
    for &k in &hole.prims {
        let prim = &prims[k];
        if !prim.analytic {
            return Ok(None);
        }
        segs.extend_from_slice(prim.core.segments());
    }
    Ok(Some(segs))
}

/// 槽孔的孔心：起点。
fn slot_start(path: &SlotPath) -> Point {
    match path {
        SlotPath::Line { from, .. } => *from,
        SlotPath::Route { start, .. } => *start,
    }
}

/// 槽孔的形状（与 render 的 slot_shapes 相同）：直线槽一段描边，路由每段一条描边，没有段时为起点的圆。
fn slot_shapes(path: &SlotPath, width: Nm) -> Vec<Shape> {
    match path {
        SlotPath::Line { from, to } => vec![Shape::Stroke {
            from: *from,
            to: *to,
            width,
        }],
        SlotPath::Route { start, segments } => {
            let mut at = *start;
            let mut shapes = Vec::with_capacity(segments.len());
            for segment in segments {
                let (shape, end) = match segment {
                    Segment::Line { to } => (
                        Shape::Stroke {
                            from: at,
                            to: *to,
                            width,
                        },
                        *to,
                    ),
                    Segment::Arc(arc) => (Shape::ArcStroke { arc: *arc, width }, arc.end),
                };
                shapes.push(shape);
                at = end;
            }
            if shapes.is_empty() {
                shapes.push(Shape::Circle {
                    center: *start,
                    diameter: width,
                });
            }
            shapes
        }
    }
}

fn hole_item(index: usize, pos: SrcPos, shape: Shape) -> Item {
    Item {
        polarity: Polarity::Dark,
        origin: ItemOrigin {
            object: u32::try_from(index).unwrap_or(u32::MAX),
            instance: 0,
            pos,
            aperture: None,
            kind: synthetic_kind(&shape),
            attrs: AttrSetId::EMPTY,
            block: None,
        },
        shape,
    }
}

// ---------------------------------------------------------------------------
// 每铜层

/// 一个铜层的评估结果。
enum LayerOutcome {
    Evaluated(FindingSink),
    NotApplicable(&'static str),
    BudgetExceeded,
}

/// 一个铜层的结果；pair_max 为求值次数上限。可能漏读钻孔，已读到的孔都没有阈值，而 profile 对该层的某类孔有阈值时
/// 为 blocked，该层的输出加入 uncompared。
fn scope(
    ctx: &mut CheckCtx<'_, '_>,
    layer: &PreparedLayer<'_>,
    table: &HoleTable<'_>,
    pair_max: u64,
    uncompared: &mut Vec<String>,
) -> ScopeReport {
    let path = layer.path;
    let report = |result| ScopeReport {
        scope: Scope::Layer(path.to_owned()),
        result,
    };
    let (items, shapes) = match &layer.geometry {
        LayerGeometry::Ready { items, shapes, .. } => (items, shapes),
        // prepare 已出阻断诊断
        LayerGeometry::Blocked => return report(ScopeResult::Blocked),
        // 按 prepare 契约，请求了 hole_to_copper 的铜层不会被跳过
        LayerGeometry::Skipped => return report(ScopeResult::NotApplicable("layer_not_prepared")),
    };
    let position = layer_position(layer.role);
    let sets = class_thresholds(ctx, position, table);
    if !table.missing.is_empty()
        && sets.values().all(|s| s.radius.is_none())
        && ALL_CLASSES
            .iter()
            .any(|&c| radius_nm(&merged_thresholds(ctx, position, &[c])).is_some())
    {
        uncompared.push(layer_output(path, CHECK));
        return report(ScopeResult::Blocked);
    }
    let copper = Copper {
        path,
        items,
        shapes,
        mixed_film: is_mixed_copper_film(layer.layer),
    };
    match evaluate(&copper, table, &sets, pair_max) {
        Ok(LayerOutcome::Evaluated(sink)) => report(ScopeResult::Evaluated(sink)),
        Ok(LayerOutcome::NotApplicable(reason)) => report(ScopeResult::NotApplicable(reason)),
        Ok(LayerOutcome::BudgetExceeded) => {
            ctx.diags.push(pair_budget_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
        Err(Overflow) => {
            ctx.diags.push(overflow_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
    }
}

/// 一个类别集合的阈值与搜索半径（nm；没有有限阈值时为 None）。
struct ClassThresholds {
    set: ThresholdSet,
    radius: Option<i64>,
}

/// 每个出现的类别集合：逐类取阈值并合并候选（按 (rule, 阈值原文) 去重），多于一类时 ambiguity 加
/// hole_class_undeclared。
fn class_thresholds(
    ctx: &CheckCtx<'_, '_>,
    position: Option<LayerPosition>,
    table: &HoleTable<'_>,
) -> BTreeMap<&'static [HoleClass], ClassThresholds> {
    let mut sets = BTreeMap::new();
    for hole in &table.holes {
        sets.entry(hole.classes).or_insert_with(|| {
            let set = merged_thresholds(ctx, position, hole.classes);
            let radius = radius_nm(&set);
            ClassThresholds { set, radius }
        });
    }
    sets
}

fn merged_thresholds(
    ctx: &CheckCtx<'_, '_>,
    position: Option<LayerPosition>,
    classes: &[HoleClass],
) -> ThresholdSet {
    let mut candidates = Vec::new();
    let mut seen: BTreeSet<(Option<String>, Option<String>)> = BTreeSet::new();
    let mut ambiguity = Vec::new();
    for &class in classes {
        let set = ctx
            .profile
            .thresholds(CHECK, &ctx.context.selectors(position, Some(class)));
        ambiguity.extend(set.ambiguity);
        for c in set.candidates {
            let key = (c.rule.clone(), c.threshold.as_ref().map(|t| t.text.clone()));
            if seen.insert(key) {
                candidates.push(c);
            }
        }
    }
    if classes.len() > 1 {
        ambiguity.push(HOLE_CLASS_UNDECLARED);
    }
    ambiguity.sort_unstable();
    ambiguity.dedup();
    ThresholdSet {
        candidates,
        ambiguity,
    }
}

/// 一个铜层的几何。
struct Copper<'a> {
    path: &'a str,
    items: &'a [Item],
    shapes: &'a [ScaledShape],
    mixed_film: bool,
}

/// 一个形状对某孔的比较方式（由 Ownership 与孔类别决定，见模块文档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exclusion {
    /// 不参与比较（owner）。
    Owner,
    /// 参与比较但只给下界（possible owner，upper = UNBOUNDED2）。
    Possible,
    /// 作为外来铜照常比较。
    Compare,
}

/// 比较方式（见模块文档）：孔心被包含 → owner；外来铜 → 比较；带孔焊盘 owner / possible owner 在类别只含
/// NPTH 时照常比较（NPTH 没有自家焊环），类别含 NPTH 但不唯一时只给下界，其余类别保持三分结果。
fn exclusion(own: Ownership, classes: &[HoleClass]) -> Exclusion {
    match own {
        Ownership::Contains => Exclusion::Owner,
        Ownership::Foreign => Exclusion::Compare,
        Ownership::PadHole { .. } | Ownership::Possible { .. } if classes == NPTH => {
            Exclusion::Compare
        }
        Ownership::PadHole { .. } if !classes.contains(&HoleClass::Npth) => Exclusion::Owner,
        Ownership::PadHole { .. } | Ownership::Possible { .. } => Exclusion::Possible,
    }
}

/// pad_hole 实体的上界（nm）：⌈max(0, rmax2 + slack2 − r_lo2) / (2·SCALE_S)⌉。
fn pad_hole_upper(rmax2: i128, slack2: i128, r_lo2: i128) -> Result<i64, Overflow> {
    let excess = ovf(rmax2.checked_add(slack2).and_then(|v| v.checked_sub(r_lo2)))?.max(0);
    let den = ovf(i128::from(SCALE_S).checked_mul(2))?;
    let up = ovf(excess.checked_add(den - 1).map(|v| v / den))?;
    ovf(i64::try_from(up).ok())
}

/// 各孔的判定（见模块文档）；溢出时返回 Err（丢弃 sink，不出部分列表）。
fn evaluate(
    copper: &Copper<'_>,
    table: &HoleTable<'_>,
    sets: &BTreeMap<&'static [HoleClass], ClassThresholds>,
    pair_max: u64,
) -> Result<LayerOutcome, Overflow> {
    let Some(radius) = sets.values().filter_map(|s| s.radius).max() else {
        return Ok(LayerOutcome::NotApplicable(THRESHOLD_NOT_PROVIDED));
    };
    let path = copper.path;
    let polys = shape_polys(copper.shapes);
    let boxes: Vec<BBox> = polys
        .iter()
        .map(|p| ovf(p.bbox()))
        .collect::<Result<_, _>>()?;
    let index = ItemIndex::new(&boxes);
    let slack = shape_slack(copper.items)?;
    // 两个形状的边界都可能在真实边界的任一侧：每侧 2·slack，2 倍单位（与 threshold_spacing 相同）
    let widen = ovf(i128::from(slack).checked_mul(4))?;
    let mut evals = 0u64;
    let mut possible =
        match boolean_possible_islands(&polys, &boxes, &index, widen, pair_max, &mut evals)? {
            PossibleScan::Done(found) => found,
            PossibleScan::BudgetExceeded => return Ok(LayerOutcome::BudgetExceeded),
        };
    let cores: Vec<Core> = polys.into_iter().map(Core::Poly).collect();
    let d_emp = ovf(scale(D_EMP_NM))?;
    let hidden_merge = outward_deviation(copper.items, &mut Deviations::new(d_emp))? > 0;

    let mut sink = FindingSink::new(CHECK, Scope::Layer(path.to_owned()));
    if hidden_merge {
        sink.coverage_loss(BOOLEAN_HIDDEN_MERGE_POSSIBLE);
    }
    if copper.mixed_film {
        sink.coverage_loss(NON_COPPER_CONTENT_ON_FILM);
    }
    if !table.missing.is_empty() {
        sink.coverage_loss(HOLES_MAY_BE_MISSING);
    }
    let coverage_loss = hidden_merge || copper.mixed_film || !table.missing.is_empty();
    let slack2 = ovf(i128::from(slack).checked_mul(2))?;
    let radius_s = ovf(scale(radius))?;
    let ring = npth_ring_set();
    for hole in &table.holes {
        let center = ovf(scaled(hole.center))?;
        let a_min = ovf(scale(hole.allowance.min))?;
        let a_max = ovf(scale(hole.allowance.max))?;
        // 孔径（= 2 倍孔半径，缩放单位）；直径为 0 的孔没有基元，取 0
        let d_h = hole
            .prims
            .first()
            .map_or(0, |&k| i128::from(table.prims[k].diameter));
        let r_lo2 = d_h + i128::from(a_min);
        let r_hi2 = d_h + i128::from(a_max);
        // owner 三分（见模块文档）；pad_rmax2 为带孔焊盘 owner / possible owner 中最大的 rmax2
        let mut owners = Vec::new();
        let mut possibles = Vec::new();
        let mut contained = false;
        let mut pad_rmax2: Option<i128> = None;
        for j in index.intersecting(point_box(center)) {
            let j = j as usize;
            let own = hole_ownership(
                &copper.shapes[j],
                &cores[j],
                center,
                hole.centerline.as_deref(),
                r_lo2,
                r_hi2,
                slack2,
            )?;
            // ring 实体取最大 rmax2，与是否排除比较无关
            if let Ownership::PadHole { rmax2 } | Ownership::Possible { rmax2 } = own {
                pad_rmax2 = pad_rmax2.max(Some(rmax2));
            }
            if own == Ownership::Contains {
                contained = true;
            }
            match exclusion(own, hole.classes) {
                Exclusion::Owner => owners.push(j),
                Exclusion::Possible => possibles.push(j),
                Exclusion::Compare => {}
            }
        }
        // 与 owner / possible owner possible 同岛的形状只给下界
        let roots: BTreeSet<usize> = owners
            .iter()
            .chain(&possibles)
            .map(|&o| possible.find(o))
            .collect();
        let meta = || EntityMeta {
            layers: vec![path.to_owned(), hole.path.to_owned()],
            basis: BTreeMap::from([
                ("diameter_basis", hole.allowance.basis.to_owned()),
                (
                    "hole_class",
                    hole.classes
                        .iter()
                        .map(|&c| class_name(c))
                        .collect::<Vec<_>>()
                        .join("|"),
                ),
                ("plating", hole.plating.as_str().to_owned()),
                (
                    "function",
                    hole.function
                        .map_or("unknown", DrillFunction::as_str)
                        .to_owned(),
                ),
            ]),
        };
        let hole_span = hole.pos.to_span(hole.path);

        // NPTH 铜环：孔心在铜内 → [0, 0] proven；否则带孔焊盘 → [0, ⌈rmax + slack − r_lo⌉] empirical
        let ring_entity = match (contained, pad_rmax2) {
            (true, _) => Some((0, BoundKind::Proven, "containment")),
            (false, Some(rmax2)) => Some((
                pad_hole_upper(rmax2, slack2, r_lo2)?,
                BoundKind::Empirical,
                "pad_hole",
            )),
            (false, None) => None,
        };
        if let (true, Some((upper, bound_kind, method))) = (hole.classes == NPTH, ring_entity) {
            let m = meta();
            let mut evidence = vec![hole_span.clone()];
            evidence.extend(evidence_at(path, copper.items, &[center])?);
            let interval = MeasuredInterval {
                lower: Rational::from_int(0),
                upper: Some(Rational::from_int(upper)),
                unit: Unit::Nm,
            };
            sink.push(FindingDraft {
                layers: m.layers,
                location: hole.center,
                measured: MeasuredOut {
                    value: 0,
                    lower: 0,
                    upper: Some(upper),
                    unit: Unit::Nm,
                    bound_kind,
                    uncertain: false,
                    uncertain_reasons: Vec::new(),
                    method,
                },
                threshold: ThresholdOut::from_set(&ring),
                judgement: judge(&interval, &ring, false),
                rank_key: 0,
                tie_key: [hole.file as u64, hole.index as u64, u64::MAX, 0, 0, 0],
                basis: m.basis,
                evidence,
            });
        }

        let class = &sets[hole.classes];
        if class.radius.is_none() || hole.prims.is_empty() {
            // profile 对该类别没有阈值 / 直径为 0 的孔：不评估
            continue;
        }
        let mut tracker = MinTracker::default();
        for (sub, &k) in hole.prims.iter().enumerate() {
            let prim = &table.prims[k];
            let reach = search_reach(radius_s, a_max, prim, slack)?;
            let d_h = i128::from(prim.diameter);
            let dev2 = ovf(i128::from(prim.dev).checked_mul(2))?;
            for j in index.intersecting(inflate(prim.bbox, reach)) {
                let j = j as usize;
                if owners.contains(&j) {
                    continue;
                }
                evals += 1;
                if evals > pair_max {
                    return Ok(LayerOutcome::BudgetExceeded);
                }
                let Some(cd) = core_distance(&prim.core, &cores[j], reach, 0)? else {
                    continue;
                };
                let floor = ovf(i128::try_from(cd.bound.floor).ok())?;
                let ceil = ovf(i128::try_from(cd.bound.ceil).ok())?;
                let wall = floor - d_h;
                let upper2 = if roots.contains(&possible.find(j)) {
                    // 可能与 owner 同岛：间隙只能作为下界
                    UNBOUNDED2
                } else {
                    (ceil - d_h - i128::from(a_min)).max(0) + slack2 + dev2
                };
                tracker.push(Candidate {
                    // 近似值取放量下端处的孔壁间隙（≥ 0），保证 lower2 ≤ floor2 ≤ upper2
                    floor2: (wall - i128::from(a_min)).max(0),
                    exact: cd.bound.is_exact(),
                    lower2: (wall - i128::from(a_max) - slack2 - dev2).max(0),
                    upper2,
                    kind: BoundKind::Empirical,
                    method: "boolean_e6",
                    key: [
                        hole.file as u64,
                        hole.index as u64,
                        j as u64,
                        sub as u64,
                        0,
                        0,
                    ],
                    pair: (k, j),
                });
            }
        }
        if tracker.best().is_none() {
            sink.count_beyond(1, &class.set, coverage_loss);
            continue;
        }
        push_entity(&mut sink, &class.set, tracker, coverage_loss, meta(), |c| {
            let (k, j) = c.pair;
            let prim = &table.prims[k];
            let reach = search_reach(radius_s, a_max, prim, slack)?;
            let near = core_distance(&prim.core, &cores[j], reach, 0)?.map(|cd| cd.bound);
            let (dist, pa, pb) =
                closest_pair(prim.core.side(), cores[j].side(), search_limit(near))?;
            let location = gap_point_from(dist, pa, pb, prim.diameter, 0)?;
            let mut evidence = vec![hole_span.clone()];
            evidence.extend(evidence_at(path, copper.items, &[pb])?);
            Ok((location, evidence))
        })?;
    }
    Ok(LayerOutcome::Evaluated(sink))
}

/// 孔核心的搜索半径 R = scale(radius) + a_max / 2 + d / 2 + dev + slack + 1（缩放单位）：核心距离 > R
/// 的形状，真实孔壁间隙 > scale(radius)。
fn search_reach(radius_s: i64, a_max: i64, prim: &Prim, slack: i64) -> Result<i64, Overflow> {
    ovf(radius_s
        .checked_add(a_max / 2)
        .and_then(|r| r.checked_add(prim.diameter / 2))
        .and_then(|r| r.checked_add(prim.dev))
        .and_then(|r| r.checked_add(slack))
        .and_then(|r| r.checked_add(1)))
}

/// NPTH 铜环的阈值：0nm、min_exclusive、warning（measured [0, 0] 判 fail）。
fn npth_ring_set() -> ThresholdSet {
    ThresholdSet {
        candidates: vec![ThresholdCandidate {
            threshold: Some(Threshold {
                lo: Rational::from_int(0),
                hi: Rational::from_int(0),
                unit: Unit::Nm,
                text: "0nm".into(),
            }),
            comparator: Comparator::MinExclusive,
            severity: RuleSeverity::Warning,
            rule: Some(NPTH_COPPER_RING.into()),
            source: None,
        }],
        ambiguity: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use copperlens_model::diag::MeasureCode;
    use copperlens_spec::request::AuditParams;

    use super::*;
    use crate::audit::context::selector_context;
    use crate::audit::judge::parse_threshold;
    use crate::audit::prepare::prepare;
    use crate::audit::profile::parse;
    use crate::load::load_board;
    use crate::measure::budget::Limits;

    /// 三类孔各一条规则的 profile。
    const PROFILE: &str = r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[
        {"check":"hole_to_copper","when":{"hole_class":"via"},"threshold":"0.2mm"},
        {"check":"hole_to_copper","when":{"hole_class":"pth"},"threshold":"0.3mm"},
        {"check":"hole_to_copper","when":{"hole_class":"npth"},"threshold":"0.2mm"}]}"#;

    /// 写出 (文件名, 内容)，经 load_board + prepare 后以 CheckCtx 调用 f；返回 f 的结果与 ctx.diags。
    fn with_ctx<R>(
        files: &[(&str, &str)],
        f: impl FnOnce(&mut CheckCtx<'_, '_>) -> R,
    ) -> (R, Vec<Diagnostic>) {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = files
            .iter()
            .map(|(name, text)| {
                let path = dir.path().join(name);
                fs::write(&path, text).unwrap();
                path
            })
            .collect();
        let loaded = load_board(&paths, &[]).unwrap();
        let profile = parse(PROFILE, false).unwrap();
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
        let r = f(&mut ctx);
        (r, diags)
    }

    #[test]
    fn class_sets_never_guess_from_diameter() {
        // 同为 0.3 mm 的 Plated 孔：无功能字段 → {via, pth}；ViaDrill → {via}；ComponentDrill → {pth}；
        // 3.0 mm 的无功能孔同样是 {via, pth}（不按孔径推测）
        let drill = "M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH\nT1C0.300\nT2C3.000\n\
                     ; #@! TA.AperFunction,Plated,PTH,ViaDrill\nT3C0.300\n\
                     ; #@! TA.AperFunction,Plated,PTH,ComponentDrill\nT4C0.300\n%\n\
                     T1\nX0.0Y0.0\nT2\nX10.0Y0.0\nT3\nX20.0Y0.0\nT4\nX30.0Y0.0\nM30\n";
        let (classes, diags) = with_ctx(&[("holes.drl", drill)], |ctx| {
            let table = hole_table(ctx).unwrap();
            table.holes.iter().map(|h| h.classes).collect::<Vec<_>>()
        });
        assert_eq!(classes, vec![VIA_PTH, VIA_PTH, VIA, PTH]);
        // 无功能的镀铜孔：一条 audit_drill_function_unknown（2 个孔）
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(
            diags[0].code,
            DiagCode::from(AuditCode::DrillFunctionUnknown)
        );
        assert!(
            diags[0].message.starts_with("2 plated hole(s)"),
            "{diags:?}"
        );

        assert_eq!(
            class_set(Plating::NonPlated, Some(DrillFunction::Via)),
            NPTH
        );
        assert_eq!(class_set(Plating::Unknown, None), ALL_CLASSES);
        assert_eq!(
            class_set(Plating::Unknown, Some(DrillFunction::Component)),
            PTH_NPTH
        );
    }

    #[test]
    fn allowance_interval() {
        let a = Allowance {
            min: parse_threshold("0.05mm").unwrap(),
            max: parse_threshold("0.1mm").unwrap(),
        };
        let none = HoleAllowance {
            min: 0,
            max: 0,
            basis: "tool_diameter",
        };
        // profile 未给：[0, 0]
        assert_eq!(allowance(VIA, Plating::Plated, None), Ok(none));
        assert_eq!(allowance(ALL_CLASSES, Plating::Unknown, None), Ok(none));
        // 镀铜已知：[min, max]
        assert_eq!(
            allowance(VIA_PTH, Plating::Plated, Some(&a)),
            Ok(HoleAllowance {
                min: 50_000,
                max: 100_000,
                basis: "tool_diameter_plus_allowance",
            })
        );
        // 镀铜未知：[0, max]
        assert_eq!(
            allowance(ALL_CLASSES, Plating::Unknown, Some(&a)),
            Ok(HoleAllowance {
                min: 0,
                max: 100_000,
                basis: "tool_diameter_plus_allowance",
            })
        );
        // 只含 NPTH：[0, 0]
        assert_eq!(allowance(NPTH, Plating::NonPlated, Some(&a)), Ok(none));
    }

    #[test]
    fn exclusion_by_hole_class() {
        let pad = Ownership::PadHole { rmax2: 1 };
        let possible = Ownership::Possible { rmax2: 1 };
        // 孔心被包含：任何类别都是 owner（含 NPTH）
        assert_eq!(exclusion(Ownership::Contains, NPTH), Exclusion::Owner);
        assert_eq!(exclusion(Ownership::Contains, PTH), Exclusion::Owner);
        // 只含 NPTH：没有自家焊环，带孔焊盘按外来铜比较
        assert_eq!(exclusion(pad, NPTH), Exclusion::Compare);
        assert_eq!(exclusion(possible, NPTH), Exclusion::Compare);
        // 不含 NPTH：与三分结果相同
        assert_eq!(exclusion(pad, PTH), Exclusion::Owner);
        assert_eq!(exclusion(pad, VIA), Exclusion::Owner);
        assert_eq!(exclusion(pad, VIA_PTH), Exclusion::Owner);
        // 含 NPTH 但不唯一（镀铜未知）：owner 降为 possible owner
        assert_eq!(exclusion(pad, PTH_NPTH), Exclusion::Possible);
        assert_eq!(exclusion(pad, VIA_NPTH), Exclusion::Possible);
        assert_eq!(exclusion(pad, ALL_CLASSES), Exclusion::Possible);
        assert_eq!(exclusion(possible, PTH), Exclusion::Possible);
        assert_eq!(exclusion(possible, ALL_CLASSES), Exclusion::Possible);
        // 外来铜：任何类别都比较
        assert_eq!(exclusion(Ownership::Foreign, NPTH), Exclusion::Compare);
        assert_eq!(exclusion(Ownership::Foreign, PTH), Exclusion::Compare);
    }

    #[test]
    fn capped_list_caps_at_listed_max() {
        let items: Vec<String> = (1..=DIAG_OUTPUTS_LISTED_MAX + 1)
            .map(|i| format!("i{i}"))
            .collect();
        // 恰到上限：全部列出，不含 more
        let full = capped_list(&items[..DIAG_OUTPUTS_LISTED_MAX]);
        assert!(!full.contains("more"), "{full}");
        assert_eq!(full.split(", ").count(), DIAG_OUTPUTS_LISTED_MAX);
        // 超出 1 项：只列前 DIAG_OUTPUTS_LISTED_MAX 项，以 and 1 more 结尾
        let capped = capped_list(&items);
        assert_eq!(capped, format!("{full} and 1 more"));
        assert!(capped.ends_with(" and 1 more"), "{capped}");
        assert!(!capped.contains(&format!("i{}", DIAG_OUTPUTS_LISTED_MAX + 1)));
        assert_eq!(capped_list(&[]), "");
    }

    #[test]
    fn tool_blocked_lists_are_capped() {
        // 105 把刀各一孔：缺失 tool 列表与上游 id 列表都只列前 DIAG_OUTPUTS_LISTED_MAX 个
        let copper = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
                      %ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n";
        let mut drill = String::from("M48\nMETRIC\n");
        for n in 1..=105 {
            drill.push_str(&format!("T{n}C0.300\n"));
        }
        drill.push_str("%\n");
        for n in 1..=105 {
            drill.push_str(&format!("T{n}\nX{n}.0Y0.0\n"));
        }
        drill.push_str("M30\n");
        let files = [("l1.gbr", copper), ("holes.drl", drill.as_str())];
        let ((missing, upstream), _) = with_ctx(&files, |ctx| {
            let (path, doc) = ctx.pkg.drills[0];
            // (a) 缺失 tool 列表
            let mut doc_missing = doc.clone();
            doc_missing.tools.clear();
            let missing = file_blocked(path, &doc_missing, &[], false)
                .unwrap()
                .message;
            // (b) 上游 id 列表
            let mut doc_blocked = doc.clone();
            for (n, tool) in doc_blocked.tools.iter_mut() {
                tool.diameter = ResultValue::Blocked(vec![DiagId(format!("u@x.drl:{n:03}"))]);
            }
            let upstream = file_blocked(path, &doc_blocked, &[], false)
                .unwrap()
                .message;
            (missing, upstream)
        });
        let t_words = missing
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| {
                w.strip_prefix('T').is_some_and(|rest| {
                    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
                })
            })
            .count();
        assert!(t_words <= DIAG_OUTPUTS_LISTED_MAX, "{t_words}: {missing}");
        assert!(
            missing.contains(" and 5 more not in the tool table"),
            "{missing}"
        );
        assert!(missing.contains("T100"), "{missing}");
        assert!(!missing.contains("T101"), "{missing}");
        assert_eq!(
            upstream.matches("u@x.drl:").count(),
            DIAG_OUTPUTS_LISTED_MAX,
            "{upstream}"
        );
        assert!(upstream.contains(" and 5 more"), "{upstream}");
    }

    #[test]
    fn hole_scope_budget_exceeded_blocks_layer() {
        // 一个 via 两侧各一个 C0.5 焊盘（孔壁间隙 0.1 mm）：孔扫描要求值 2 次
        let copper = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
                      %ADD10C,0.5*%\nD10*\nX500000Y0D03*\nX-500000Y0D03*\nM02*\n";
        let drill = "M48\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\nMETRIC\nT1C0.300\n%\n\
                     T1\nX0.0Y0.0\nM30\n";
        let files = [("l1.gbr", copper), ("holes.drl", drill)];
        let ((reports, path), diags) = with_ctx(&files, |ctx| {
            (run_with(ctx, 1), ctx.pkg.copper[0].path.to_owned())
        });
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].scope, Scope::Layer(path.clone()));
        assert!(
            matches!(reports[0].result, ScopeResult::Blocked),
            "{reports:?}"
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(
            diags[0].code,
            DiagCode::from(MeasureCode::WorkBudgetExceeded)
        );
        assert_eq!(
            diags[0].affected_outputs,
            vec![format!("layer:{path}/audit/hole_to_copper")]
        );

        // 上限足够时该层正常评估：两个焊盘都在 0.2 mm 内，该孔为 fail
        let (reports, diags) = with_ctx(&files, |ctx| run_with(ctx, SPACING_PAIR_EVAL_MAX));
        assert!(diags.is_empty(), "{diags:?}");
        let ScopeResult::Evaluated(sink) = &reports[0].result else {
            panic!("{reports:?}");
        };
        assert!(format!("{sink:?}").contains("fail: 1"), "{sink:?}");
    }
}
