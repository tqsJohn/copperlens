//! annular_ring：镀铜孔在各铜层焊盘上的环宽。所有者：TASK-016
//!
//! 孔取自全部 Excellon 文件的钻孔：槽孔计入 excluded.slots，NonPlated 孔（含 tool 直径 Blocked 的）
//! 计入 excluded.nonplated_holes，镀铜未知的孔单独汇总到 unknown_plating（每个文件一条
//! measure_annular_plating_unknown，resolve_with drill_plating）。钻孔格式的判定先于焊盘查找：任一
//! 钻孔文件的格式 Blocked（或孔位 Blocked）时 annular_ring 直接为 null，并输出
//! measure_annular_drill_format_blocked（resolve_with 取自上游的 excellon_format 候选），与是否存在
//! 铜层无关。镀铜或镀铜未知的孔所用 tool 不在 tool 表中或直径 Blocked 时，这些孔可能是最小值，
//! annular_ring 同样为 null（每个文件一条 measure_annular_tool_diameter_blocked，引用上游诊断 id）。
//!
//! 焊盘 = 铜层上包含孔心的 Dark flash 图元（不含 draw 与 region；包含判定精确，边界上算包含）。
//! Q = 2·环宽（2 倍缩放单位）：
//!
//! - 单个焊盘、其后没有与之相交的 Clear 对象：圆 Q = D_pad − D_hole − 2|Δc|，长圆（Stroke）
//!   Q = W − D_hole − 2·dist(c, 中线)，多边形 Q = 2·dist(c, ∂P) − D_hole；2 倍距离的 floor / ceil
//!   精确，bound_kind = proven；圆、长圆与轴对齐矩形 method = "analytic"，其余多边形 "polygon_e6"；
//!   只有一个 On 部件的 Group 按该部件计算；
//! - 其余情况（宏 / 带孔光圈等多部件 Group、多个焊盘包含孔心、焊盘之后有 Clear 对象与之相交）：
//!   用 compose_layer 合成这些图元，Q = 2·dist(c, ∂合成结果) − D_hole，真实值与之相差至多
//!   2·(s + D_EMP_NM)（s 为各图元 TASK-013 多边形的偏差上界），bound_kind = empirical；单个焊盘为
//!   "polygon_e6"，否则 "boolean_e6"。合成结果不含孔心（被 Clear 挖去）时按没有焊盘处理。
//!
//! per_layer 为每个铜层上全部镀铜孔的最小值与已测孔数；plated / unknown_plating 为全部铜层的最小值；
//! 没有候选时为 `{"not_applicable": "no_measured_holes"}`。每层没有焊盘包含孔心的镀铜孔汇总为一条
//! measure_hole_without_pad（warning）。被拒绝出数的层 min 为 null（其拒绝诊断登记了
//! `layer:<path>/annular_ring`）；子集上的最小值不能冒充全板最小值，所以有被拒绝的层时，对应类别
//! 有孔的 plated / unknown_plating 也为 null，并在该层的拒绝诊断中追加
//! `board:board/annular_ring/plated`（或 `/unknown_plating`）。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
use copperlens_geom::distance::{point_point_dist2, point_seg_dist, DistBound};
use copperlens_geom::expand::{Exposure, Item, Shape};
use copperlens_geom::index::ItemIndex;
use copperlens_geom::spacing::{scale, scaled, shift, Deviations, Poly, P};
use copperlens_model::board::{BoardModel, LayerContent};
use copperlens_model::diag::{
    CommonCode, DiagCode, DiagId, Diagnostic, ExcellonCode, IngestCode, MeasureCode, ResolveArg,
};
use copperlens_model::drill::{DrillDoc, Plating};
use copperlens_model::graphics::{BBox, GraphicsStream, Polarity, SrcPos};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::Point;
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use serde::Serialize;

use super::area::file_start;
use super::config::D_EMP_NM;
use super::width::draw_positions;
use super::{id_list, Candidate, Length, MeasureValue, MinTracker, NotApplicable};

/// annular_ring 的输出路径。
pub(super) const OUTPUT: &str = "board:board/annular_ring";
const PLATED_OUTPUT: &str = "board:board/annular_ring/plated";
const UNKNOWN_OUTPUT: &str = "board:board/annular_ring/unknown_plating";

/// 一个铜层：path 与可测量时的图形流和展开图元（被拒绝出数的层为 None）。
pub(super) struct CopperLayer<'a> {
    pub path: &'a str,
    pub geometry: Option<(&'a GraphicsStream, &'a [Item])>,
}

/// annular_ring 的输出。
#[derive(Debug, Serialize)]
pub(super) struct AnnularRing {
    plated: MeasureValue<Length>,
    unknown_plating: MeasureValue<Length>,
    per_layer: Vec<PerLayer>,
}

/// 一个铜层上镀铜孔的最小环宽与已测孔数。
#[derive(Debug, Serialize)]
struct PerLayer {
    path: String,
    min: MeasureValue<Length>,
    hole_count: u64,
}

/// 一个钻孔文件中 tool 直径未定的镀铜 / 镀铜未知孔：孔数、tool 号、上游诊断 id 与第一个孔的位置。
struct BlockedTools {
    holes: u64,
    tools: BTreeSet<u32>,
    ids: BTreeSet<DiagId>,
    first: SrcPos,
}

/// annular_ring 与排除计数；ring 为 None 时输出 null（diags 中有阻断诊断）。
pub(super) struct AnnularOutcome {
    pub ring: Option<AnnularRing>,
    pub slots: u64,
    pub nonplated_holes: u64,
}

/// 一个钻孔：所在文件、孔心、直径（nm）与源位置。
struct Hole<'a> {
    file: &'a str,
    at: Point,
    diameter: i64,
    pos: SrcPos,
}

/// 一个孔在一层上的环宽候选与证据。
struct Measured {
    floor2: i128,
    exact: bool,
    lower2: i128,
    upper2: i128,
    kind: BoundKind,
    method: &'static str,
    pads: Vec<usize>,
}

pub(super) fn annular_ring(
    board: &BoardModel,
    upstream: &[Diagnostic],
    layers: &[CopperLayer<'_>],
    diags: &mut Vec<Diagnostic>,
) -> AnnularOutcome {
    let drills: Vec<(&str, &DrillDoc)> = board
        .layers
        .iter()
        .filter_map(|l| match &l.content {
            LayerContent::Drill(doc) => Some((l.path.as_str(), doc)),
            LayerContent::Gerber(_) | LayerContent::Unparsed => None,
        })
        .collect();
    let none = AnnularOutcome {
        ring: None,
        slots: 0,
        nonplated_holes: 0,
    };
    if drills_blocked(board, &drills, upstream, diags) {
        return none;
    }

    let mut plated = Vec::new();
    let mut unknown = Vec::new();
    let (mut slots, mut nonplated_holes) = (0u64, 0u64);
    let mut blocked: BTreeMap<&str, BlockedTools> = BTreeMap::new();
    for &(path, doc) in &drills {
        if let ResultValue::Known(s) = &doc.slots {
            slots += s.len() as u64;
        }
        let mut unknown_here = 0u64;
        for hit in doc.hits.known().into_iter().flatten() {
            let tool = doc.tools.get(&hit.tool);
            let diameter = tool.and_then(|t| t.diameter.known());
            let (Some(tool), Some(diameter)) = (tool, diameter) else {
                if tool.is_some_and(|t| t.plating.value == Plating::NonPlated) {
                    nonplated_holes += 1;
                    continue;
                }
                let entry = blocked.entry(path).or_insert_with(|| BlockedTools {
                    holes: 0,
                    tools: BTreeSet::new(),
                    ids: BTreeSet::new(),
                    first: hit.pos,
                });
                entry.holes += 1;
                entry.tools.insert(hit.tool);
                if let Some(ResultValue::Blocked(ids)) = tool.map(|t| &t.diameter) {
                    entry.ids.extend(ids.iter().cloned());
                }
                continue;
            };
            let hole = Hole {
                file: path,
                at: hit.at,
                diameter: diameter.0,
                pos: hit.pos,
            };
            match tool.plating.value {
                Plating::Plated => plated.push(hole),
                Plating::NonPlated => nonplated_holes += 1,
                Plating::Unknown => {
                    unknown.push(hole);
                    unknown_here += 1;
                }
            }
        }
        if unknown_here > 0 {
            diags.push(plating_unknown(path, unknown_here));
        }
    }

    if !blocked.is_empty() {
        for (path, b) in &blocked {
            diags.push(tool_diameter_blocked(path, b, &drills));
        }
        return AnnularOutcome {
            ring: None,
            slots,
            nonplated_holes,
        };
    }

    match measure_all(layers, &plated, &unknown, diags) {
        Some(ring) => AnnularOutcome {
            ring: Some(ring),
            slots,
            nonplated_holes,
        },
        None => {
            diags.push(
                Diagnostic::new(
                    CommonCode::ArithmeticOverflow,
                    "annular ring arithmetic overflows i128; annular_ring cannot be computed",
                )
                .blocking([OUTPUT]),
            );
            none
        }
    }
}

/// 钻孔格式或孔位 Blocked 的文件，以及其余可能漏读钻孔的文件（[`BoardModel::drill_gaps`]：漏掉的孔可能是
/// 最小值）各出一条阻断诊断；有任一时返回 true。
fn drills_blocked(
    board: &BoardModel,
    drills: &[(&str, &DrillDoc)],
    upstream: &[Diagnostic],
    diags: &mut Vec<Diagnostic>,
) -> bool {
    let mut reported: Vec<&str> = Vec::new();
    for &(path, doc) in drills {
        if let ResultValue::Blocked(ids) = &doc.format {
            let mut d = Diagnostic::new(
                MeasureCode::AnnularDrillFormatBlocked,
                format!(
                    "the number format of drill file {path} is not determined (see {}); annular_ring is not computed until excellon_format is given",
                    id_list(ids)
                ),
            )
            .with_span(file_start(path))
            .blocking([OUTPUT]);
            for source in upstream.iter().filter(|u| ids.contains(&u.id)) {
                for arg in &source.resolve_with {
                    if arg.arg == "excellon_format" && !d.resolve_with.contains(arg) {
                        d.resolve_with.push(arg.clone());
                    }
                }
            }
            diags.push(d);
            reported.push(path);
        } else if let ResultValue::Blocked(ids) = &doc.hits {
            diags.push(
                Diagnostic::new(
                    MeasureCode::LayerGeometryBlocked,
                    format!(
                        "the hole positions of drill file {path} are blocked (see {}); annular_ring is not computed",
                        id_list(ids)
                    ),
                )
                .with_span(file_start(path))
                .blocking([OUTPUT]),
            );
            reported.push(path);
        }
    }
    for path in board.drill_gaps() {
        if reported.contains(&path) {
            continue;
        }
        // 孔数不可信的其他原因都阻断孔位，已在上面报过
        let ids: Vec<DiagId> = upstream
            .iter()
            .filter(|d| {
                matches!(
                    d.code,
                    DiagCode::Ingest(IngestCode::SuspectedDrill)
                        | DiagCode::Excellon(ExcellonCode::SlotUnsupported)
                ) && d.spans.iter().any(|s| s.path == path)
            })
            .map(|d| d.id.clone())
            .collect();
        diags.push(
            Diagnostic::new(
                MeasureCode::LayerGeometryBlocked,
                format!(
                    "holes of {path} may be missing from the hole counts (see {}); annular_ring is not computed",
                    id_list(&ids)
                ),
            )
            .with_span(file_start(path))
            .blocking([OUTPUT]),
        );
        reported.push(path);
    }
    !reported.is_empty()
}

/// 一个钻孔文件中 tool 直径未定的镀铜 / 镀铜未知孔：阻断 annular_ring，message 引用上游诊断 id。
fn tool_diameter_blocked(path: &str, b: &BlockedTools, drills: &[(&str, &DrillDoc)]) -> Diagnostic {
    let tools: Vec<String> = b.tools.iter().map(|t| format!("T{t}")).collect();
    let ids: Vec<DiagId> = b.ids.iter().cloned().collect();
    let doc = drills.iter().find(|(p, _)| *p == path).map(|(_, d)| *d);
    let mut reasons = Vec::new();
    if !ids.is_empty() {
        reasons.push(format!("see {}", id_list(&ids)));
    }
    for t in &b.tools {
        if doc.is_some_and(|d| !d.tools.contains_key(t)) {
            reasons.push(format!("tool T{t} is not in the tool table"));
        }
    }
    Diagnostic::new(
        MeasureCode::AnnularToolDiameterBlocked,
        format!(
            "{} plated or unknown-plating hole(s) in {path} use tool(s) {} whose diameter is not determined ({}); annular_ring is not computed",
            b.holes,
            tools.join(", "),
            reasons.join("; ")
        ),
    )
    .with_span(b.first.to_span(path))
    .blocking([OUTPUT])
}

fn plating_unknown(path: &str, count: u64) -> Diagnostic {
    let d = Diagnostic::new(
        MeasureCode::AnnularPlatingUnknown,
        format!(
            "{count} hole(s) in {path} have unknown plating; their annular ring is reported under unknown_plating, not plated"
        ),
    )
    .with_span(file_start(path));
    [Plating::Plated, Plating::NonPlated]
        .into_iter()
        .fold(d, |d, value| {
            d.with_resolve(ResolveArg::file_override(
                "drill_plating",
                path,
                value.as_str(),
            ))
        })
}

/// 全部铜层上的测量；溢出时返回 None。
fn measure_all(
    layers: &[CopperLayer<'_>],
    plated: &[Hole<'_>],
    unknown: &[Hole<'_>],
    diags: &mut Vec<Diagnostic>,
) -> Option<AnnularRing> {
    let mut overall = MinTracker::default();
    let mut overall_unknown = MinTracker::default();
    // 候选的位置与证据，按 Candidate.pair.0 取回
    let mut found: Vec<(Point, Vec<Span>)> = Vec::new();
    let mut per_layer = Vec::with_capacity(layers.len());
    let mut rejected: Vec<&str> = Vec::new();
    for (li, layer) in layers.iter().enumerate() {
        let Some((stream, items)) = layer.geometry else {
            per_layer.push(PerLayer {
                path: layer.path.to_owned(),
                min: MeasureValue::Blocked,
                hole_count: 0,
            });
            rejected.push(layer.path);
            continue;
        };
        let pads = Pads::new(layer.path, stream, items);
        let mut tracker = MinTracker::default();
        let mut hole_count = 0u64;
        let mut missing: Vec<&Hole<'_>> = Vec::new();
        for (is_plated, holes) in [(true, plated), (false, unknown)] {
            for (hi, hole) in holes.iter().enumerate() {
                let Some(m) = pads.measure(hole)? else {
                    if is_plated {
                        missing.push(hole);
                    }
                    continue;
                };
                let mut evidence = vec![hole.pos.to_span(hole.file)];
                evidence.extend(
                    m.pads
                        .iter()
                        .map(|&i| items[i].origin.pos.to_span(layer.path)),
                );
                let candidate = Candidate {
                    floor2: m.floor2,
                    exact: m.exact,
                    lower2: m.lower2,
                    upper2: m.upper2,
                    kind: m.kind,
                    method: m.method,
                    key: [li as u64, u64::from(!is_plated), hi as u64, 0, 0, 0],
                    pair: (found.len(), 0),
                };
                found.push((hole.at, evidence));
                if is_plated {
                    hole_count += 1;
                    tracker.push(candidate.clone());
                    overall.push(candidate);
                } else {
                    overall_unknown.push(candidate);
                }
            }
        }
        if let Some(first) = missing.first() {
            diags.push(
                Diagnostic::new(
                    MeasureCode::HoleWithoutPad,
                    format!(
                        "{} plated hole(s) have no pad containing the hole center on layer {}; their annular ring is not measured",
                        missing.len(),
                        layer.path
                    ),
                )
                .with_span(first.pos.to_span(first.file)),
            );
        }
        per_layer.push(PerLayer {
            path: layer.path.to_owned(),
            min: finish(tracker, &found)?,
            hole_count,
        });
    }
    let mut ring = AnnularRing {
        plated: finish(overall, &found)?,
        unknown_plating: finish(overall_unknown, &found)?,
        per_layer,
    };
    // 被拒绝的层上可能有更小的环宽：该类别有孔时，全板最小值不能取自其余层
    if !rejected.is_empty() {
        for (holes, value, output) in [
            (plated, &mut ring.plated, PLATED_OUTPUT),
            (unknown, &mut ring.unknown_plating, UNKNOWN_OUTPUT),
        ] {
            if holes.is_empty() {
                continue;
            }
            *value = MeasureValue::Blocked;
            let layer_outputs: Vec<String> = rejected
                .iter()
                .map(|p| format!("layer:{p}/annular_ring"))
                .collect();
            for d in diags.iter_mut() {
                let rejects = d.affected_outputs.iter().any(|o| layer_outputs.contains(o));
                if rejects && !d.affected_outputs.iter().any(|o| o == output) {
                    d.affected_outputs.push(output.to_owned());
                }
            }
        }
    }
    Some(ring)
}

/// 没有候选时为 NotApplicable(NoMeasuredHoles)；溢出时为 None。
fn finish(tracker: MinTracker, found: &[(Point, Vec<Span>)]) -> Option<MeasureValue<Length>> {
    let Some(best) = tracker.best() else {
        return Some(MeasureValue::NotApplicable(NotApplicable::NoMeasuredHoles));
    };
    let (location, evidence) = found.get(best.pair.0)?.clone();
    tracker.finish(location, evidence).map(MeasureValue::Known)
}

/// 一个铜层上的焊盘（Dark flash 图元）与 Clear 图元的索引。
struct Pads<'a> {
    path: &'a str,
    items: &'a [Item],
    pads: Vec<usize>,
    pad_index: ItemIndex,
    clears: Vec<usize>,
    clear_index: ItemIndex,
}

impl<'a> Pads<'a> {
    fn new(path: &'a str, stream: &GraphicsStream, items: &'a [Item]) -> Pads<'a> {
        let draws = draw_positions(stream);
        let pads: Vec<usize> = (0..items.len())
            .filter(|&i| {
                let item = &items[i];
                item.polarity == Polarity::Dark
                    && !draws.contains(&item.origin.pos)
                    && !matches!(item.shape, Shape::Region { .. } | Shape::ArcStroke { .. })
            })
            .collect();
        let clears: Vec<usize> = (0..items.len())
            .filter(|&i| items[i].polarity == Polarity::Clear)
            .collect();
        let boxes = |list: &[usize]| list.iter().map(|&i| items[i].bbox()).collect::<Vec<_>>();
        Pads {
            path,
            items,
            pad_index: ItemIndex::new(&boxes(&pads)),
            clear_index: ItemIndex::new(&boxes(&clears)),
            pads,
            clears,
        }
    }

    /// 孔在本层的环宽：Some(None) 为没有焊盘包含孔心，None 为溢出。
    fn measure(&self, hole: &Hole<'_>) -> Option<Option<Measured>> {
        let h = scaled(hole.at)?;
        let d_h = i128::from(scale(hole.diameter)?);
        let mut found = Vec::new();
        for k in self.pad_index.intersecting(BBox::from_point(hole.at)) {
            let i = self.pads[k as usize];
            if covers(&self.items[i].shape, P::default(), h)? {
                found.push(i);
            }
        }
        let Some(&first) = found.first() else {
            return Some(None);
        };
        let pads_box = found
            .iter()
            .map(|&i| self.items[i].bbox())
            .reduce(BBox::union)?;
        let clears: Vec<usize> = self
            .clear_index
            .intersecting(pads_box)
            .into_iter()
            .map(|k| self.clears[k as usize])
            .filter(|&i| i > first)
            .collect();
        if found.len() == 1 && clears.is_empty() {
            if let Some(q) = single(&self.items[first].shape, P::default(), h)? {
                return proven(q, d_h, found).map(Some);
            }
        }
        self.composed(h, d_h, found, &clears)
    }

    /// 焊盘与其后的 Clear 图元按文件顺序合成后求环宽（empirical）。
    fn composed(
        &self,
        h: P,
        d_h: i128,
        pads: Vec<usize>,
        clears: &[usize],
    ) -> Option<Option<Measured>> {
        let subset: BTreeSet<usize> = pads.iter().chain(clears).copied().collect();
        let items: Vec<Item> = subset.iter().map(|&i| self.items[i].clone()).collect();
        let composed = compose_layer(
            &items,
            &ComposeOptions {
                layer_path: self.path.to_owned(),
                region_fill: None,
            },
        );
        let shapes = composed.shapes.known()?;
        let contours = shapes
            .iter()
            .flat_map(|s| std::iter::once(s.outer.clone()).chain(s.holes.iter().cloned()))
            .collect();
        let poly = Poly::new(contours, false);
        if !poly.contains(h)? {
            return Some(None);
        }
        let x = poly.boundary_distance(h)?;
        let mut deviations = Deviations::new(scale(D_EMP_NM)?);
        let mut s = 0i64;
        for item in &items {
            s = s.max(deviations.of(&item.shape)?);
        }
        let widen = 2 * (i128::from(s) + i128::from(scale(D_EMP_NM)?));
        let (f, c) = (i128::try_from(x.floor).ok()?, i128::try_from(x.ceil).ok()?);
        Some(Some(Measured {
            floor2: f - d_h,
            exact: x.is_exact(),
            lower2: f - d_h - widen,
            upper2: c - d_h + widen,
            kind: BoundKind::Empirical,
            method: if pads.len() == 1 && clears.is_empty() {
                "polygon_e6"
            } else {
                "boolean_e6"
            },
            pads,
        }))
    }
}

/// Q 的解析形式：Q = k − D_hole − X（圆 / 长圆，k 为直径 / 线宽，X 为孔心到圆心 / 中线的 2 倍距离）
/// 或 Q = X − D_hole（多边形，X 为孔心到边界的 2 倍距离）。
enum Analytic {
    MinusDistance { k: i128, x: DistBound },
    Distance { x: DistBound },
}

/// 单个焊盘形状（平移 at）的解析环宽；不能解析（多部件 Group）时为 Some(None)，溢出为 None。
fn single(shape: &Shape, at: P, h: P) -> Option<Option<(Analytic, &'static str)>> {
    Some(Some(match shape {
        Shape::Circle { center, diameter } => {
            let c = shift(scaled(*center)?, at)?;
            let x = point_point_dist2(h, c)?.bound(2)?;
            let k = i128::from(scale(diameter.0)?);
            (Analytic::MinusDistance { k, x }, "analytic")
        }
        Shape::Stroke { from, to, width } => {
            let (a, b) = (shift(scaled(*from)?, at)?, shift(scaled(*to)?, at)?);
            let x = point_seg_dist(h, a, b, 2)?;
            let k = i128::from(scale(width.0)?);
            (Analytic::MinusDistance { k, x }, "analytic")
        }
        Shape::Polygon { vertices } => {
            let contour = polygon_contour(vertices, at)?;
            let method = if axis_rect(&contour) {
                "analytic"
            } else {
                "polygon_e6"
            };
            let x = Poly::new(vec![contour], false).boundary_distance(h)?;
            (Analytic::Distance { x }, method)
        }
        Shape::Group { at: g, parts, .. } => match parts.as_ref() {
            [(Exposure::On, part)] => return single(part, shift(scaled(*g)?, at)?, h),
            _ => return Some(None),
        },
        Shape::ArcStroke { .. } | Shape::Region { .. } => return Some(None),
    }))
}

/// 解析结果 → proven 候选；溢出时返回 None。
fn proven(q: (Analytic, &'static str), d_h: i128, pads: Vec<usize>) -> Option<Measured> {
    let (form, method) = q;
    let bounds = |x: DistBound| Some((i128::try_from(x.floor).ok()?, i128::try_from(x.ceil).ok()?));
    let (floor2, exact, lower2, upper2) = match form {
        // Q = k − D_hole − X，X ∈ [f, c]：⌊Q⌋ = k − D_hole − c
        Analytic::MinusDistance { k, x } => {
            let base = k - d_h;
            let (f, c) = bounds(x)?;
            (base - c, x.is_exact(), base - c, base - f)
        }
        // Q = X − D_hole
        Analytic::Distance { x } => {
            let (f, c) = bounds(x)?;
            (f - d_h, x.is_exact(), f - d_h, c - d_h)
        }
    };
    Some(Measured {
        floor2,
        exact,
        lower2,
        upper2,
        kind: BoundKind::Proven,
        method,
        pads,
    })
}

fn polygon_contour(vertices: &[Point], at: P) -> Option<Vec<P>> {
    vertices.iter().map(|p| shift(scaled(*p)?, at)).collect()
}

/// 4 个顶点、各边与坐标轴平行的矩形。
fn axis_rect(contour: &[P]) -> bool {
    contour.len() == 4
        && (0..4).all(|i| {
            let (a, b) = (contour[i], contour[(i + 1) % 4]);
            (a.x == b.x) != (a.y == b.y)
        })
}

/// 形状（平移 at）是否覆盖 h（边界算覆盖）；Group 按部件顺序，最后一个覆盖 h 的部件为 On 时覆盖。
fn covers(shape: &Shape, at: P, h: P) -> Option<bool> {
    Some(match shape {
        Shape::Circle { center, diameter } => {
            let c = shift(scaled(*center)?, at)?;
            let x = point_point_dist2(h, c)?.bound(2)?;
            let d = u128::try_from(scale(diameter.0)?).ok()?;
            d > 0 && (x.floor < d || (x.floor == d && x.is_exact()))
        }
        Shape::Stroke { from, to, width } => {
            let (a, b) = (shift(scaled(*from)?, at)?, shift(scaled(*to)?, at)?);
            let x = point_seg_dist(h, a, b, 2)?;
            let w = u128::try_from(scale(width.0)?).ok()?;
            w > 0 && (x.floor < w || (x.floor == w && x.is_exact()))
        }
        Shape::Polygon { vertices } => {
            let contour = polygon_contour(vertices, at)?;
            Poly::new(vec![contour], false).contains(h)?
        }
        Shape::Group { at: g, parts, .. } => {
            let origin = shift(scaled(*g)?, at)?;
            let mut covered = false;
            for (exposure, part) in parts.iter() {
                if covers(part, origin, h)? {
                    covered = *exposure == Exposure::On;
                }
            }
            covered
        }
        Shape::ArcStroke { .. } | Shape::Region { .. } => false,
    })
}
