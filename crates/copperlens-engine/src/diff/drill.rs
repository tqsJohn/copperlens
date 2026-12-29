//! 钻孔池：按镀铜把两侧的钻孔与槽孔分池比较。所有者：TASK-011
//!
//! 两侧全部钻孔层（Excellon 与 Gerber 格式钻孔层）的孔与槽按镀铜三值（plated / non_plated /
//! unknown）合池后匹配，对 tool 重排与 PTH / NPTH 文件拆合不敏感（UD-10）：
//!
//! - 键：孔 = (池, 孔心)，孔径不进键（同孔心孔径变化为 resized）；槽 = 路径全部端点（Line 为
//!   from / to，Route 为 start 与各段终点）按 (x, y) 升序去重的集合 + 孔径。tool 号不进任何键，只经
//!   [`ObjRef`] 回溯：Excellon 的 ObjRef.object 为 hits / slots 各自从 0 的下标、先 hits 后 slots
//!   （与 query 的钻孔行同一编号）；
//! - Excellon 孔 / 槽的属性 = [`drill_attrs`]（tool 定义时的 XNC TA 原值）去掉 `.AperFunction`：镀铜
//!   与功能已由 plating_of / function_of 比较，避免同一变化报告两次（DD-16）；TA.DrillTolerance 等
//!   其余 tool 级属性的变化经 [`attribute_changes`] 报告；
//! - Gerber 格式钻孔层（角色为 drill 的 Gerber 层）的键规则（UD-10 末句与 UD-04 的协调解读，DD-03）：
//!   flash 带 `.P` 时用 (refdes, pin) X2 键（两侧池内都有对象级 X2 时走 X2 层级）；否则按
//!   (镀铜, 孔心) 进钻孔池；`.N` 只作为被比较属性，不进键。暗极性圆 flash 为孔、暗极性直线 draw 为槽
//!   （端点 + 线宽），其余图元保留 Gerber 几何键；池 = 层身份的镀铜（未知为 unknown）；
//! - 匹配复用 [`match_objects`]（多重集消去、容差候选图、一对多 / 多对一为歧义组，不贪心、不按距离
//!   挑选）；孔径虽不进键，但经 [`MatchObject::drill_diameter`] 参与消去的“完全相同”判定：同孔心
//!   多孔径先按孔径消去，剩余同孔心两侧各 1 个 → resized，多对多 → 歧义组（review locked 3）；容差 = [`match_tolerance_nm`](old 池 LSB, new 池 LSB)，一侧池的 LSB 为池内各文件 LSB
//!   经 [`lsb_max`] 折叠（Excellon 用 [`excellon_lsb`]，Gerber 用 [`gerber_lsb`]）；
//! - 跨池：unknown 池剩余的 removed 与对侧 plated / non_plated 池剩余的 added（及反向）再按同一匹配
//!   规则配对，只取一对一的结果记入 unknown 池的 cross（镀铜变化恒为 uncertain）；跨池不成对的对象
//!   仍是各自池内的 removed / added，跨池匹配的歧义不另成组、不出诊断。
//!
//! Blocked 传播（不跳过后输出比较结果）：
//!
//! 1. 任一侧有被 skip 的钻孔层（Excellon hits / slots Blocked、Gerber 钻孔层几何或展开 Blocked、
//!    未解析），或可能漏读钻孔（`BoardModel::unread_drills`：像钻孔而没有读入的文件，以及孔数不可信的
//!    Excellon）→ 全部池 Blocked（DD-18：缺失的孔不能报成 removed / added）。这时两侧都没有
//!    读到孔则给出一个 Blocked 的 unknown 池；
//! 2. 池内对象引用的 tool 孔径为 Blocked → 该池 Blocked；
//! 3. 池的 LSB 或容差不可得 → 该池 Blocked；
//! 4. 跨池依赖（review locked 4）：池 P 未 Blocked 但池内匹配后仍有 removed 或 added，且跨池关系的
//!    对侧（P 为 unknown 时为任一 plated / non_plated 池，P 为 plated / non_plated 时为 unknown 池）
//!    有 Blocked 的池 Q → P 整池 Blocked，[`PoolOutcome::blocked_via`] 列出这些 Q（剩余对象可能与 Q
//!    中未比较的对象配对，不能报成确定的 removed / added）；反复应用直到不再变化（双向、可传递）。
//!    P 没有剩余对象时不扩大。在跨池配对之前判定。
//!
//! 每个 Blocked 池一条 diff_drill_pool_blocked：span 为相关层的文件开头（带侧前缀），message 引用
//! 上游 Blocked 的已映射 id，resolve_with 照搬这些上游诊断（已改写侧前缀）中的 excellon_format，
//! affected_outputs 为 `board:board/drill_pools/<plating>`。规则 4 的诊断 message 点名 Q 并列出 Q 的
//! 同一组上游 id，span 为 P 的第一层（先 old 后 new），resolve_with 照搬 Q 的；diff 的池输出另在
//! blocked_by 中引用 Q 的诊断。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::expand::{Item, ItemKind};
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::decimal::nm_per_unit;
use copperlens_model::diag::{DiagId, Diagnostic, DiffCode, ResolveArg, DIAG_OUTPUTS_LISTED_MAX};
use copperlens_model::drill::{DrillDoc, DrillFunction, Plating, SlotPath, Tool};
use copperlens_model::graphics::{Polarity, Segment, SrcPos};
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;

use super::matcher::{
    gerber_lsb, lsb_max, match_objects, match_tolerance_nm, AmbiguousGroup, Lsb, MatchInput, Tier,
};
use super::objects::{
    attribute_changes, gerber_objects, AttrChange, GeoClass, GeoKey, MatchObject, ObjRef,
    PointKind, SizeClass,
};
use super::side::{IdMap, Side};
use crate::load::gap_ids;
use crate::x2::drill_attrs;

/// 一侧一个镀铜类别的钻孔池。plating_of / diameter_of / function_of 与 objects 下标对齐。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolSide {
    /// 有对象落入本池的层（`board.layers` 下标，升序）。
    pub layers: Vec<usize>,
    pub objects: Vec<MatchObject>,
    pub plating_of: Vec<Plating>,
    /// Excellon 为 tool 孔径（Blocked 时 None）；Gerber 孔为圆直径、槽为线宽，其余图元 None。
    pub diameter_of: Vec<Option<Nm>>,
    /// Excellon 为 `Tool.function`；Gerber 为 None。
    pub function_of: Vec<Option<DrillFunction>>,
    /// 池内各文件 LSB 的最大者（[`lsb_max`] 逐个折叠）；任一文件为 None 或折叠溢出时为 None。
    pub lsb: Option<Lsb>,
    /// 本池对象引用的 tool 中孔径为 Blocked 者：层下标 → 该侧 load 阶段的原 id（去重，按出现顺序）。
    pub diameter_blocked_by: BTreeMap<usize, Vec<DiagId>>,
}

impl PoolSide {
    /// 空池：没有对象，LSB 为 Exact（不放宽对侧的容差）。一侧没有该镀铜的池时以空池参与比较。
    pub fn empty() -> PoolSide {
        PoolSide {
            layers: Vec::new(),
            objects: Vec::new(),
            plating_of: Vec::new(),
            diameter_of: Vec::new(),
            function_of: Vec::new(),
            lsb: Some(Lsb::Exact),
            diameter_blocked_by: BTreeMap::new(),
        }
    }

    fn push(
        &mut self,
        object: MatchObject,
        plating: Plating,
        diameter: Option<Nm>,
        function: Option<DrillFunction>,
    ) {
        self.objects.push(object);
        self.plating_of.push(plating);
        self.diameter_of.push(diameter);
        self.function_of.push(function);
    }
}

/// 一侧的钻孔池输入。
#[derive(Debug, Clone, Copy)]
pub struct PoolInput<'a> {
    pub pools: &'a BTreeMap<Plating, PoolSide>,
    /// 本侧被 skip 的钻孔层（[`pool_sides`] 的第二个返回值）。
    pub skipped: &'a [usize],
    pub board: &'a BoardModel,
}

/// 一个池的比较结果。下标指向两侧 [`PoolSide::objects`]；Blocked 时 tier / tol_nm 为 None、各列表
/// 为空，diagnostics 为一条 diff_drill_pool_blocked（或匹配阶段的 arithmetic_overflow）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolOutcome {
    pub plating: Plating,
    pub tier: Option<Tier>,
    pub tol_nm: Option<i64>,
    pub matched: Vec<(usize, usize, Tier)>,
    pub removed: Vec<(usize, Tier)>,
    pub added: Vec<(usize, Tier)>,
    pub ambiguous: Vec<AmbiguousGroup>,
    /// 跨池 Unknown ↔ Known 配对 (old 池, old 下标, new 池, new 下标)，只记在 unknown 池上，层级为
    /// geometry。
    pub cross: Vec<(Plating, usize, Plating, usize)>,
    pub blocked: bool,
    /// 因跨池依赖被阻断（模块文档规则 4）时，可能与本池跨池配对的被阻断池（按 Plating 序）；其余
    /// 情况为空。
    pub blocked_via: Vec<Plating>,
    pub diagnostics: Vec<Diagnostic>,
}

impl PoolOutcome {
    fn blocked(plating: Plating, diagnostic: Diagnostic) -> PoolOutcome {
        PoolOutcome {
            plating,
            tier: None,
            tol_nm: None,
            matched: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
            ambiguous: Vec::new(),
            cross: Vec::new(),
            blocked: true,
            blocked_via: Vec::new(),
            diagnostics: vec![diagnostic],
        }
    }
}

/// 一对匹配上的孔 / 槽的分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrillClassified {
    Unchanged,
    /// 孔径变化（优先于其他字段）。
    Resized {
        old_nm: Nm,
        new_nm: Nm,
    },
    Modified {
        /// (old, new, uncertain)：任一侧为 Unknown 时 uncertain。
        plating: Option<(Plating, Plating, bool)>,
        function: Option<(Option<DrillFunction>, Option<DrillFunction>)>,
        attributes: Vec<AttrChange>,
        /// 新侧中心减去 align 再减去旧侧中心。
        delta_nm: Point,
    },
}

/// Excellon 文件的 LSB（按实际打印精度，DD-22）：format Blocked → None；否则对
/// `doc.coord_decimals` 的每个 (单位, 小数位) 取 Known 并经 [`lsb_max`] 折叠（溢出 → None）；表为空
/// （没有非零坐标）→ Exact。
pub fn excellon_lsb(doc: &DrillDoc) -> Option<Lsb> {
    doc.format.known()?;
    doc.coord_decimals
        .iter()
        .try_fold(Lsb::Exact, |acc, (&unit, &dec_digits)| {
            let unit_nm = i64::try_from(nm_per_unit(unit)).ok()?;
            lsb_max(
                acc,
                Lsb::Known {
                    unit_nm,
                    dec_digits,
                },
            )
        })
}

/// 一侧的钻孔池（键为镀铜）与被 skip 的钻孔层（升序）。gerber_drill_items 为 Gerber 格式钻孔层的
/// 已展开图元（键为 `board.layers` 下标，展开 Blocked 的层不在其中）。
pub fn pool_sides(
    side: Side,
    board: &BoardModel,
    gerber_drill_items: &BTreeMap<usize, Vec<Item>>,
) -> (BTreeMap<Plating, PoolSide>, Vec<usize>) {
    let mut pools: BTreeMap<Plating, PoolSide> = BTreeMap::new();
    let mut skipped = Vec::new();
    for (index, layer) in board.layers.iter().enumerate() {
        let path = side.label(&layer.path);
        match &layer.content {
            LayerContent::Drill(doc) => match (doc.hits.known(), doc.slots.known()) {
                (Some(_), Some(_)) => excellon_layer(&mut pools, index, &path, doc),
                _ => skipped.push(index),
            },
            LayerContent::Gerber(doc) if is_drill(layer) => {
                let items = gerber_drill_items
                    .get(&index)
                    .filter(|_| doc.geometry.known().is_some());
                let Some(items) = items else {
                    skipped.push(index);
                    continue;
                };
                let plating = layer.identity.plating.unwrap_or(Plating::Unknown);
                let lsb = gerber_lsb(doc);
                for object in gerber_objects(side, layer, doc, items) {
                    let (object, diameter) = gerber_drill_object(object);
                    pool_of(&mut pools, plating, index, lsb).push(object, plating, diameter, None);
                }
            }
            LayerContent::Unparsed if is_drill(layer) => skipped.push(index),
            _ => {}
        }
    }
    (pools, skipped)
}

fn is_drill(layer: &BoardLayer) -> bool {
    layer.identity.role.known() == Some(&LayerRole::Drill)
}

/// 取（必要时新建）镀铜为 plating 的池，并登记该层与其 LSB（同一层只登记一次：层按下标顺序处理）。
fn pool_of(
    pools: &mut BTreeMap<Plating, PoolSide>,
    plating: Plating,
    layer: usize,
    lsb: Option<Lsb>,
) -> &mut PoolSide {
    let pool = pools.entry(plating).or_insert_with(PoolSide::empty);
    if pool.layers.last() != Some(&layer) {
        pool.layers.push(layer);
        pool.lsb = pool.lsb.zip(lsb).and_then(|(a, b)| lsb_max(a, b));
    }
    pool
}

/// 一个 hits 与 slots 都 Known 的 Excellon 层：先 hits 后 slots，各自从 0 编号。
fn excellon_layer(
    pools: &mut BTreeMap<Plating, PoolSide>,
    index: usize,
    path: &str,
    doc: &DrillDoc,
) {
    let (Some(hits), Some(slots)) = (doc.hits.known(), doc.slots.known()) else {
        return;
    };
    let lsb = excellon_lsb(doc);
    for (object, hit) in hits.iter().enumerate() {
        let tool = doc.tools.get(&hit.tool);
        let geo = drill_geo(GeoClass::Hole, Vec::new(), vec![hit.at]);
        let object = excellon_object(path, "hole", object, hit.pos, geo, hit.at, tool);
        excellon_push(pools, index, lsb, tool, object);
    }
    for (object, slot) in slots.iter().enumerate() {
        let tool = doc.tools.get(&slot.tool);
        let size = tool
            .and_then(|t| t.diameter.known())
            .map(|d| vec![d.0])
            .unwrap_or_default();
        let points = slot_points(&slot.path);
        let center = points_center(&points);
        let geo = drill_geo(GeoClass::Slot, size, points);
        let object = excellon_object(path, "slot", object, slot.pos, geo, center, tool);
        excellon_push(pools, index, lsb, tool, object);
    }
}

/// 按 tool 的镀铜入池，并登记 Blocked 的孔径。
fn excellon_push(
    pools: &mut BTreeMap<Plating, PoolSide>,
    layer: usize,
    lsb: Option<Lsb>,
    tool: Option<&Tool>,
    object: MatchObject,
) {
    let plating = tool.map_or(Plating::Unknown, |t| t.plating.value);
    let pool = pool_of(pools, plating, layer, lsb);
    if let Some(ResultValue::Blocked(ids)) = tool.map(|t| &t.diameter) {
        let known = pool.diameter_blocked_by.entry(layer).or_default();
        for id in ids {
            if !known.contains(id) {
                known.push(id.clone());
            }
        }
    }
    let diameter = tool.and_then(|t| t.diameter.known().copied());
    pool.push(object, plating, diameter, tool.and_then(|t| t.function));
}

fn drill_geo(class: GeoClass, size_nm: Vec<i64>, points: Vec<Point>) -> GeoKey {
    GeoKey {
        class,
        size_nm,
        point_kinds: vec![PointKind::Direct; points.len()],
        points,
        polarity: None,
        transform: None,
        extra: Vec::new(),
        size_class: SizeClass::default(),
    }
}

fn excellon_object(
    path: &str,
    shape: &'static str,
    object: usize,
    pos: SrcPos,
    geo: GeoKey,
    center: Point,
    tool: Option<&Tool>,
) -> MatchObject {
    let mut attrs = drill_attrs(tool);
    attrs.remove(".AperFunction");
    MatchObject {
        r: ObjRef {
            layer: path.to_owned(),
            shape,
            object: object as u64,
            instance: 0,
            span: pos.to_span(path),
        },
        kind: None,
        geo,
        x2: None,
        has_object_x2: false,
        attrs,
        undecodable: BTreeSet::new(),
        inner_attrs: None,
        inner_undecodable: BTreeSet::new(),
        aperture: None,
        drill_diameter: tool.and_then(|t| t.diameter.known().copied()),
        center,
    }
}

/// 槽孔路径的全部端点（Line 为 from / to，Route 为 start 与各段终点），按 (x, y) 升序去重。
fn slot_points(path: &SlotPath) -> Vec<Point> {
    let mut points = match path {
        SlotPath::Line { from, to } => vec![*from, *to],
        SlotPath::Route { start, segments } => std::iter::once(*start)
            .chain(segments.iter().map(|s| match s {
                Segment::Line { to } => *to,
                Segment::Arc(arc) => arc.end,
            }))
            .collect(),
    };
    points.sort_unstable();
    points.dedup();
    points
}

/// 点集包围盒的中心（向下取整）；空集为原点。
fn points_center(points: &[Point]) -> Point {
    let span = |axis: fn(&Point) -> i64| {
        let lo = points.iter().map(axis).min().unwrap_or(0);
        let hi = points.iter().map(axis).max().unwrap_or(0);
        lo.div_euclid(2) + hi.div_euclid(2) + (lo.rem_euclid(2) + hi.rem_euclid(2)).div_euclid(2)
    };
    Point {
        x: Nm(span(|p| p.x.0)),
        y: Nm(span(|p| p.y.0)),
    }
}

/// Gerber 钻孔层对象：暗极性圆 flash → 孔（直径记入 diameter 与 drill_diameter），暗极性直线 →
/// 槽（端点 + 线宽，线宽同样记入）；其余保留 Gerber 几何键，孔径为 None。
fn gerber_drill_object(mut object: MatchObject) -> (MatchObject, Option<Nm>) {
    let dark = object.geo.polarity == Some(Polarity::Dark);
    let size = object.geo.size_nm.first().copied();
    let diameter = match (object.geo.class, size) {
        (GeoClass::Circle, Some(d)) if dark && object.kind == Some(ItemKind::Flash) => {
            object.geo = drill_geo(GeoClass::Hole, Vec::new(), object.geo.points.clone());
            Some(Nm(d))
        }
        (GeoClass::Stroke, Some(w)) if dark => {
            let mut points = object.geo.points.clone();
            points.dedup();
            object.geo = drill_geo(GeoClass::Slot, vec![w], points);
            Some(Nm(w))
        }
        _ => None,
    };
    object.drill_diameter = diameter;
    (object, diameter)
}

/// 比较两侧的钻孔池（规则见模块文档），按 Plated、NonPlated、Unknown 顺序给出两侧出现过的池。
/// upstream 为两侧合并、改写侧前缀并重新分配 id 后的 load 诊断（`merge_side_diagnostics`），ids 为
/// 其 id 映射。
pub fn diff_pools(
    old: &PoolInput,
    new: &PoolInput,
    align: Point,
    ids: &IdMap,
    upstream: &[Diagnostic],
) -> Vec<PoolOutcome> {
    let ctx = Ctx {
        old,
        new,
        ids,
        upstream,
    };
    let skipped = ctx.skipped_blocking();
    let mut platings: BTreeSet<Plating> =
        old.pools.keys().chain(new.pools.keys()).copied().collect();
    if platings.is_empty() && skipped.is_some() {
        platings.insert(Plating::Unknown);
    }
    let empty = PoolSide::empty();
    let mut outcomes = Vec::new();
    // 规则 1–3 的阻断原因与各池的诊断 span 层（规则 4 用）
    let mut reasons: BTreeMap<Plating, Blocking> = BTreeMap::new();
    let mut paths: BTreeMap<Plating, String> = BTreeMap::new();
    for plating in platings {
        let o = old.pools.get(&plating).unwrap_or(&empty);
        let n = new.pools.get(&plating).unwrap_or(&empty);
        paths.insert(plating, ctx.first_path(o, n));
        let (outcome, reason) = ctx.compare_pool(plating, o, n, skipped.as_ref(), align);
        if let Some(b) = reason {
            reasons.insert(plating, b);
        }
        outcomes.push(outcome);
    }
    propagate_blocked(&mut outcomes, &mut reasons, &paths);
    cross_match(&mut outcomes, old.pools, new.pools, align);
    outcomes
}

/// P 与 Q 之间有跨池配对关系：恰有一个是 unknown 池。
fn crosses(p: Plating, q: Plating) -> bool {
    (p == Plating::Unknown) != (q == Plating::Unknown)
}

/// 规则 4（见模块文档）：反复把“仍有剩余 removed / added、且跨池对侧有 Blocked 池”的池改为
/// Blocked，直到不再变化。outcomes 中的池两侧至少一侧有对象（池只在放入对象时建立）。reasons 为
/// 被阻断池的原因（匹配阶段溢出而 Blocked 的池没有），新阻断的池的原因随之加入；paths 为各池诊断
/// span 所在的层（带前缀）。
fn propagate_blocked(
    outcomes: &mut [PoolOutcome],
    reasons: &mut BTreeMap<Plating, Blocking>,
    paths: &BTreeMap<Plating, String>,
) {
    loop {
        let blocked: Vec<Plating> = outcomes
            .iter()
            .filter(|o| o.blocked)
            .map(|o| o.plating)
            .collect();
        let mut changed = false;
        for outcome in outcomes.iter_mut() {
            let plating = outcome.plating;
            let via: Vec<Plating> = blocked
                .iter()
                .copied()
                .filter(|&q| crosses(plating, q))
                .collect();
            let leftovers = !(outcome.removed.is_empty() && outcome.added.is_empty());
            if outcome.blocked || via.is_empty() || !leftovers {
                continue;
            }
            let path = paths.get(&plating).cloned().unwrap_or_default();
            let b = dependent_blocking(&via, reasons, path);
            *outcome = PoolOutcome {
                blocked_via: via,
                ..PoolOutcome::blocked(plating, b.diagnostic(plating))
            };
            reasons.insert(plating, b);
            changed = true;
        }
        if !changed {
            return;
        }
    }
}

/// 规则 4 的阻断原因：点名 via 中的池，列出并照搬它们的上游 id 与消歧参数（去重，按池序）。
fn dependent_blocking(
    via: &[Plating],
    reasons: &BTreeMap<Plating, Blocking>,
    path: String,
) -> Blocking {
    let mut ids = Vec::new();
    let mut resolve: Vec<ResolveArg> = Vec::new();
    for b in via.iter().filter_map(|q| reasons.get(q)) {
        push_unique(&mut ids, b.ids.iter().cloned());
        for arg in &b.resolve {
            if !resolve.contains(arg) {
                resolve.push(arg.clone());
            }
        }
    }
    let pools = via
        .iter()
        .map(|q| format!("drill pool {}", q.as_str()))
        .collect::<Vec<_>>()
        .join(" and ");
    let verb = if via.len() > 1 { "are" } else { "is" };
    Blocking {
        path,
        reason: format!(
            "its remaining holes or slots may pair across pools with {pools}, which {verb} not \
             compared{}",
            see(&ids)
        ),
        resolve,
        ids,
    }
}

fn pool_output(plating: Plating) -> String {
    format!("board:board/drill_pools/{}", plating.as_str())
}

fn file_span(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

/// 一个池被阻断的原因：诊断 span 所在的层（带前缀）、说明（含已映射的上游 id）、照搬的消歧参数与
/// 说明引用的上游 id。
#[derive(Debug, Clone)]
struct Blocking {
    path: String,
    reason: String,
    resolve: Vec<ResolveArg>,
    ids: Vec<DiagId>,
}

impl Blocking {
    fn diagnostic(&self, plating: Plating) -> Diagnostic {
        let message = format!(
            "drill pool {} is not compared: {}",
            plating.as_str(),
            self.reason
        );
        self.resolve.iter().fold(
            Diagnostic::new(DiffCode::DrillPoolBlocked, message)
                .with_span(file_span(&self.path))
                .blocking([pool_output(plating)]),
            |d, arg| d.with_resolve(arg.clone()),
        )
    }
}

/// `" (see a, b and N more)"`；没有 id 时为空串。
fn see(ids: &[DiagId]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let mut text = ids
        .iter()
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .map(|id| id.0.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if ids.len() > DIAG_OUTPUTS_LISTED_MAX {
        text.push_str(&format!(
            " and {} more",
            ids.len() - DIAG_OUTPUTS_LISTED_MAX
        ));
    }
    format!(" (see {text})")
}

fn push_unique(into: &mut Vec<DiagId>, ids: impl IntoIterator<Item = DiagId>) {
    for id in ids {
        if !into.contains(&id) {
            into.push(id);
        }
    }
}

fn blocked_ids<T>(value: &ResultValue<T>) -> &[DiagId] {
    match value {
        ResultValue::Known(_) => &[],
        ResultValue::Blocked(ids) => ids,
    }
}

struct Ctx<'a> {
    old: &'a PoolInput<'a>,
    new: &'a PoolInput<'a>,
    ids: &'a IdMap,
    upstream: &'a [Diagnostic],
}

impl Ctx<'_> {
    fn input(&self, side: Side) -> &PoolInput<'_> {
        match side {
            Side::Old => self.old,
            Side::New => self.new,
        }
    }

    fn layer(&self, side: Side, index: usize) -> Option<&BoardLayer> {
        self.input(side).board.layers.get(index)
    }

    /// 层的带前缀 path。
    fn path(&self, side: Side, index: usize) -> String {
        self.layer(side, index)
            .map_or_else(|| side.prefix().to_owned(), |l| side.label(&l.path))
    }

    /// 上游诊断中这些 id 的 excellon_format 消歧参数（去重，按诊断与参数顺序）。
    fn resolve(&self, ids: &[DiagId]) -> Vec<ResolveArg> {
        let mut out: Vec<ResolveArg> = Vec::new();
        for d in self.upstream.iter().filter(|d| ids.contains(&d.id)) {
            for arg in &d.resolve_with {
                if arg.arg == "excellon_format" && !out.contains(arg) {
                    out.push(arg.clone());
                }
            }
        }
        out
    }

    /// 被 skip 的层上 Blocked 的已映射 id：Excellon 为 hits 与 slots，Gerber 为 geometry。
    fn skipped_ids(&self, side: Side, index: usize) -> Vec<DiagId> {
        let original: Vec<DiagId> = match self.layer(side, index).map(|l| &l.content) {
            Some(LayerContent::Drill(doc)) => {
                let mut ids = blocked_ids(&doc.hits).to_vec();
                push_unique(&mut ids, blocked_ids(&doc.slots).iter().cloned());
                ids
            }
            Some(LayerContent::Gerber(doc)) => blocked_ids(&doc.geometry).to_vec(),
            _ => Vec::new(),
        };
        self.ids.map(side, &original)
    }

    /// 规则 1：任一侧有被 skip 的钻孔层时全部池的阻断原因（span 为第一个被 skip 的层，先 old 后 new）。
    fn skipped_blocking(&self) -> Option<Blocking> {
        self.unpositioned_blocking().or_else(|| self.gap_blocking())
    }

    /// 可能漏读钻孔的文件（带前缀 path），先 old 后 new。
    fn gaps(&self) -> Vec<String> {
        [Side::Old, Side::New]
            .into_iter()
            .flat_map(|side| {
                let gaps = self.input(side).board.unread_drills();
                gaps.into_iter().map(move |path| side.label(path))
            })
            .collect()
    }

    /// 规则 1 中可能漏读钻孔的部分（span 为第一个这样的文件）。
    fn gap_blocking(&self) -> Option<Blocking> {
        let gaps = self.gaps();
        let (first, rest) = gaps.split_first()?;
        let mut all = Vec::new();
        for path in &gaps {
            push_unique(&mut all, gap_ids(self.upstream, path));
        }
        let more = match rest.len() {
            0 => String::new(),
            n => format!(" and {n} more file(s)"),
        };
        Some(Blocking {
            reason: format!(
                "holes of {first}{more} may be missing{}; holes cannot be reported as removed, \
                 added or unchanged",
                see(&all)
            ),
            path: first.clone(),
            resolve: self.resolve(&all),
            ids: all,
        })
    }

    fn unpositioned_blocking(&self) -> Option<Blocking> {
        let layers: Vec<(Side, usize)> = [Side::Old, Side::New]
            .into_iter()
            .flat_map(|side| self.input(side).skipped.iter().map(move |&i| (side, i)))
            .collect();
        let (&(side, first), rest) = layers.split_first()?;
        let mut all = Vec::new();
        for &(s, i) in &layers {
            push_unique(&mut all, self.skipped_ids(s, i));
        }
        let path = self.path(side, first);
        let mut reason = format!(
            "drill layer {path} has no determined hole or slot positions{}",
            see(&self.skipped_ids(side, first))
        );
        if !rest.is_empty() {
            reason.push_str(&format!(
                ", and {} more drill layer(s) are skipped",
                rest.len()
            ));
        }
        reason
            .push_str("; with a drill layer missing, holes cannot be reported as removed or added");
        Some(Blocking {
            path,
            reason,
            resolve: self.resolve(&all),
            ids: all,
        })
    }

    /// 规则 2：池内对象引用的 tool 孔径为 Blocked（span 为第一个这样的层，先 old 后 new）。
    fn diameter_blocking(&self, old: &PoolSide, new: &PoolSide) -> Option<Blocking> {
        let layers: Vec<(Side, usize, &Vec<DiagId>)> = [(Side::Old, old), (Side::New, new)]
            .into_iter()
            .flat_map(|(side, pool)| {
                pool.diameter_blocked_by
                    .iter()
                    .map(move |(&i, ids)| (side, i, ids))
            })
            .collect();
        let &(side, first, _) = layers.first()?;
        let mut all = Vec::new();
        for &(s, _, ids) in &layers {
            push_unique(&mut all, self.ids.map(s, ids));
        }
        let path = self.path(side, first);
        Some(Blocking {
            reason: format!(
                "tool diameters used by holes or slots in {path}{} are not determined{}",
                if layers.len() > 1 {
                    format!(" and {} more drill layer(s)", layers.len() - 1)
                } else {
                    String::new()
                },
                see(&all)
            ),
            resolve: self.resolve(&all),
            path,
            ids: all,
        })
    }

    /// 规则 3：池的 LSB 或容差不可得（span 为 LSB 不可得一侧的第一层；两侧都可得但容差溢出时为
    /// old 侧第一层）。
    fn precision_blocking(&self, old: &PoolSide, new: &PoolSide) -> Blocking {
        let sides: Vec<(Side, &PoolSide)> = [(Side::Old, old), (Side::New, new)]
            .into_iter()
            .filter(|(_, pool)| pool.lsb.is_none())
            .collect();
        let sides = if sides.is_empty() {
            vec![(Side::Old, old), (Side::New, new)]
        } else {
            sides
        };
        let mut all = Vec::new();
        for &(side, pool) in &sides {
            for &i in &pool.layers {
                let original: Vec<DiagId> = match self.layer(side, i).map(|l| &l.content) {
                    Some(LayerContent::Drill(doc)) => blocked_ids(&doc.format).to_vec(),
                    Some(LayerContent::Gerber(doc)) => {
                        let mut ids = blocked_ids(&doc.format).to_vec();
                        push_unique(&mut ids, blocked_ids(&doc.units).iter().cloned());
                        ids
                    }
                    _ => Vec::new(),
                };
                push_unique(&mut all, self.ids.map(side, &original));
            }
        }
        let path = sides
            .iter()
            .find_map(|&(side, pool)| pool.layers.first().map(|&i| self.path(side, i)))
            .unwrap_or_default();
        Blocking {
            reason: format!(
                "the coordinate precision of {path} does not give a usable match tolerance{}",
                see(&all)
            ),
            resolve: self.resolve(&all),
            path,
            ids: all,
        }
    }

    /// 池的诊断 span 所在的层：old 侧第一层，否则 new 侧第一层（两侧都为空时为空串）。
    fn first_path(&self, old: &PoolSide, new: &PoolSide) -> String {
        [(Side::Old, old), (Side::New, new)]
            .into_iter()
            .find_map(|(side, pool)| pool.layers.first().map(|&i| self.path(side, i)))
            .unwrap_or_default()
    }

    /// 一个池的比较（规则 1–3 与池内匹配）；按规则 1–3 被阻断时一并返回原因。
    fn compare_pool(
        &self,
        plating: Plating,
        old: &PoolSide,
        new: &PoolSide,
        skipped: Option<&Blocking>,
        align: Point,
    ) -> (PoolOutcome, Option<Blocking>) {
        let blocked = |b: Blocking| {
            (
                PoolOutcome::blocked(plating, b.diagnostic(plating)),
                Some(b),
            )
        };
        if let Some(b) = skipped
            .cloned()
            .or_else(|| self.diameter_blocking(old, new))
        {
            return blocked(b);
        }
        let tol = old
            .lsb
            .zip(new.lsb)
            .and_then(|(a, b)| match_tolerance_nm(a, b));
        let Some(tol) = tol else {
            return blocked(self.precision_blocking(old, new));
        };
        (self.match_pool(plating, old, new, tol, align), None)
    }

    /// 池内匹配：一侧为空时另一侧全部为 removed / added（geometry）。
    fn match_pool(
        &self,
        plating: Plating,
        old: &PoolSide,
        new: &PoolSide,
        tol: i64,
        align: Point,
    ) -> PoolOutcome {
        let mut outcome = PoolOutcome {
            plating,
            tier: Some(Tier::Geometry),
            tol_nm: Some(tol),
            matched: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
            ambiguous: Vec::new(),
            cross: Vec::new(),
            blocked: false,
            blocked_via: Vec::new(),
            diagnostics: Vec::new(),
        };
        if old.objects.is_empty() || new.objects.is_empty() {
            outcome.removed = (0..old.objects.len())
                .map(|i| (i, Tier::Geometry))
                .collect();
            outcome.added = (0..new.objects.len())
                .map(|j| (j, Tier::Geometry))
                .collect();
            return outcome;
        }
        let first_path = |side: Side, pool: &PoolSide| {
            pool.layers
                .first()
                .map_or_else(|| side.prefix().to_owned(), |&i| self.path(side, i))
        };
        let (old_path, new_path) = (first_path(Side::Old, old), first_path(Side::New, new));
        let result = match_objects(&MatchInput {
            old: &old.objects,
            new: &new.objects,
            tol_nm: tol,
            // 钻孔孔径比较保持现状（不在 MAT-003 范围）
            size_tol_nm: None,
            align,
            old_path: &old_path,
            new_path: &new_path,
        });
        match result {
            Ok(m) => {
                outcome.tier = Some(m.tier);
                outcome.matched = m.matched.iter().map(|p| (p.old, p.new, p.tier)).collect();
                outcome.removed = m.removed;
                outcome.added = m.added;
                outcome.ambiguous = m.ambiguous;
                outcome.diagnostics = m.diagnostics;
                outcome
            }
            Err(d) => PoolOutcome::blocked(plating, d.blocking([pool_output(plating)])),
        }
    }
}

/// 跨池配对（见模块文档）：两个方向分别为 旧 unknown removed ↔ 新 plated / non_plated added、
/// 旧 plated / non_plated removed ↔ 新 unknown added；只用未 Blocked 的池。
fn cross_match(
    outcomes: &mut [PoolOutcome],
    old: &BTreeMap<Plating, PoolSide>,
    new: &BTreeMap<Plating, PoolSide>,
    align: Point,
) {
    let Some(u) = outcomes
        .iter()
        .position(|o| o.plating == Plating::Unknown && !o.blocked)
    else {
        return;
    };
    let known: Vec<usize> = (0..outcomes.len())
        .filter(|&k| outcomes[k].plating != Plating::Unknown && !outcomes[k].blocked)
        .collect();
    // 某些池的 removed（removed = true）或 added 中的对象：(池, 下标)
    let refs = |pools: &[usize], removed: bool| -> Vec<(Plating, usize)> {
        pools
            .iter()
            .flat_map(|&k| {
                let o = &outcomes[k];
                let list = if removed { &o.removed } else { &o.added };
                list.iter().map(move |&(i, _)| (o.plating, i))
            })
            .collect()
    };
    let directions = [
        (refs(&[u], true), refs(&known, false)),
        (refs(&known, true), refs(&[u], false)),
    ];
    let mut pairs = Vec::new();
    for (olds, news) in &directions {
        pairs.extend(cross_pairs(olds, old, news, new, align));
    }
    for &(po, i, pn, j) in &pairs {
        for o in outcomes.iter_mut() {
            if o.plating == po {
                o.removed.retain(|&(x, _)| x != i);
            }
            if o.plating == pn {
                o.added.retain(|&(x, _)| x != j);
            }
        }
    }
    outcomes[u].cross = pairs;
}

/// 一个方向的跨池一对一配对。对象去掉 X2 键（跨池只按几何），容差取两侧涉及池的 LSB 最大者。
fn cross_pairs(
    olds: &[(Plating, usize)],
    old_pools: &BTreeMap<Plating, PoolSide>,
    news: &[(Plating, usize)],
    new_pools: &BTreeMap<Plating, PoolSide>,
    align: Point,
) -> Vec<(Plating, usize, Plating, usize)> {
    // 下标来自这些池的 removed / added，池与对象必然存在
    let objects = |refs: &[(Plating, usize)], pools: &BTreeMap<Plating, PoolSide>| {
        refs.iter()
            .map(|&(p, i)| MatchObject {
                x2: None,
                has_object_x2: false,
                ..pools[&p].objects[i].clone()
            })
            .collect::<Vec<_>>()
    };
    let lsb = |refs: &[(Plating, usize)], pools: &BTreeMap<Plating, PoolSide>| {
        let platings: BTreeSet<Plating> = refs.iter().map(|&(p, _)| p).collect();
        platings
            .into_iter()
            .try_fold(Lsb::Exact, |acc, p| lsb_max(acc, pools[&p].lsb?))
    };
    if olds.is_empty() || news.is_empty() {
        return Vec::new();
    }
    let tol = lsb(olds, old_pools)
        .zip(lsb(news, new_pools))
        .and_then(|(a, b)| match_tolerance_nm(a, b));
    let Some(tol) = tol else {
        return Vec::new();
    };
    let (old_objects, new_objects) = (objects(olds, old_pools), objects(news, new_pools));
    let input = MatchInput {
        old: &old_objects,
        new: &new_objects,
        tol_nm: tol,
        size_tol_nm: None,
        align,
        old_path: "",
        new_path: "",
    };
    // 这些对象已在各自池内以同一 align 匹配过，平移不会溢出
    let Ok(m) = match_objects(&input) else {
        return Vec::new();
    };
    m.matched
        .iter()
        .map(|p| {
            let ((po, i), (pn, j)) = (olds[p.old], news[p.new]);
            (po, i, pn, j)
        })
        .collect()
}

/// 分类一对匹配上的孔 / 槽（old / new 为该对所在的两侧池，跨池配对时是不同镀铜的池）：孔径不同 →
/// Resized；否则镀铜、功能、属性有变化或位置超出容差（只可能出现在 X2 层级）→ Modified；其余
/// Unchanged。
pub fn classify_hole(
    old: &PoolSide,
    oi: usize,
    new: &PoolSide,
    ni: usize,
    tier: Tier,
    align: Point,
) -> DrillClassified {
    let (o, n) = (&old.objects[oi], &new.objects[ni]);
    if let (Some(old_nm), Some(new_nm)) = (old.diameter_of[oi], new.diameter_of[ni]) {
        if old_nm != new_nm {
            return DrillClassified::Resized { old_nm, new_nm };
        }
    }
    let (po, pn) = (old.plating_of[oi], new.plating_of[ni]);
    let plating = (po != pn).then_some((po, pn, po == Plating::Unknown || pn == Plating::Unknown));
    let (fo, fnew) = (old.function_of[oi], new.function_of[ni]);
    let function = (fo != fnew).then_some((fo, fnew));
    let key = match tier {
        Tier::X2 => o.x2.as_ref(),
        Tier::Geometry => None,
    };
    let attributes = attribute_changes(&o.attrs, &o.undecodable, &n.attrs, &n.undecodable, key);
    let tol = old
        .lsb
        .zip(new.lsb)
        .and_then(|(a, b)| match_tolerance_nm(a, b))
        .unwrap_or(0);
    let moved = !within(&o.geo, &n.geo, align, tol);
    if plating.is_none() && function.is_none() && attributes.is_empty() && !moved {
        return DrillClassified::Unchanged;
    }
    // 坐标与 align 都在 ±JSON_SAFE_COORD_MAX（2^53）内，差不会溢出 i64
    let delta_nm = Point {
        x: Nm(n.center.x.0 - align.x.0 - o.center.x.0),
        y: Nm(n.center.y.0 - align.y.0 - o.center.y.0),
    };
    DrillClassified::Modified {
        plating,
        function,
        attributes,
        delta_nm,
    }
}

/// 新侧几何键减去 align 后与旧侧点数相同、逐点两坐标差都 ≤ tol。
fn within(old: &GeoKey, new: &GeoKey, align: Point, tol: i64) -> bool {
    let close = |p: i64, q: i64, a: i64| {
        (i128::from(q) - i128::from(a) - i128::from(p)).abs() <= i128::from(tol)
    };
    old.points.len() == new.points.len()
        && old
            .points
            .iter()
            .zip(&new.points)
            .all(|(p, q)| close(p.x.0, q.x.0, align.x.0) && close(p.y.0, q.y.0, align.y.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 未阻断的池：removed / added 各为 0..removed / 0..added（geometry）。
    fn open(plating: Plating, removed: usize, added: usize) -> PoolOutcome {
        PoolOutcome {
            plating,
            tier: Some(Tier::Geometry),
            tol_nm: Some(2),
            matched: Vec::new(),
            removed: (0..removed).map(|i| (i, Tier::Geometry)).collect(),
            added: (0..added).map(|j| (j, Tier::Geometry)).collect(),
            ambiguous: Vec::new(),
            cross: Vec::new(),
            blocked: false,
            blocked_via: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    /// 按规则 2 阻断的池及其原因（上游 id 为 upstream）。
    fn closed(plating: Plating, upstream: &str) -> (PoolOutcome, Blocking) {
        let b = Blocking {
            path: format!("old:{}.drl", plating.as_str()),
            reason: format!("tool diameters are not determined (see {upstream})"),
            resolve: Vec::new(),
            ids: vec![DiagId(upstream.to_owned())],
        };
        (PoolOutcome::blocked(plating, b.diagnostic(plating)), b)
    }

    fn paths() -> BTreeMap<Plating, String> {
        [Plating::Plated, Plating::NonPlated, Plating::Unknown]
            .into_iter()
            .map(|p| (p, format!("new:{}.drl", p.as_str())))
            .collect()
    }

    #[test]
    fn blocked_known_pool_blocks_unknown_pool_with_leftovers() {
        let (plated, reason) = closed(Plating::Plated, "e1");
        let mut outcomes = vec![plated, open(Plating::Unknown, 1, 0)];
        let mut reasons = BTreeMap::from([(Plating::Plated, reason)]);
        propagate_blocked(&mut outcomes, &mut reasons, &paths());
        let unknown = &outcomes[1];
        assert!(unknown.blocked, "{unknown:#?}");
        assert_eq!(unknown.blocked_via, [Plating::Plated]);
        assert!(unknown.removed.is_empty() && unknown.added.is_empty());
        assert_eq!((unknown.tier, unknown.tol_nm), (None, None));
        assert_eq!(unknown.diagnostics.len(), 1, "{unknown:#?}");
        let d = &unknown.diagnostics[0];
        assert_eq!(d.code.as_str(), "diff_drill_pool_blocked");
        assert_eq!(
            d.message,
            "drill pool unknown is not compared: its remaining holes or slots may pair across \
             pools with drill pool plated, which is not compared (see e1)"
        );
        assert_eq!(d.affected_outputs, ["board:board/drill_pools/unknown"]);
        assert_eq!(d.spans[0].path, "new:unknown.drl");
        assert!(reasons.contains_key(&Plating::Unknown));
        // 被依赖的池不变
        assert!(outcomes[0].blocked_via.is_empty());
    }

    #[test]
    fn propagation_reaches_fixpoint() {
        // plated Blocked → unknown（有 removed）Blocked → non_plated（有 added）Blocked
        let (plated, reason) = closed(Plating::Plated, "e1");
        let mut outcomes = vec![
            plated,
            open(Plating::NonPlated, 0, 1),
            open(Plating::Unknown, 1, 0),
        ];
        let mut reasons = BTreeMap::from([(Plating::Plated, reason)]);
        propagate_blocked(&mut outcomes, &mut reasons, &paths());
        assert!(outcomes.iter().all(|o| o.blocked), "{outcomes:#?}");
        assert_eq!(outcomes[2].blocked_via, [Plating::Plated]);
        assert_eq!(outcomes[1].blocked_via, [Plating::Unknown]);
        // 传递：non_plated 的诊断列出同一组上游 id
        assert!(
            outcomes[1].diagnostics[0]
                .message
                .ends_with("with drill pool unknown, which is not compared (see e1)"),
            "{}",
            outcomes[1].diagnostics[0].message
        );

        // 没有剩余对象的池不扩大；与被阻断池不构成跨池关系的池不受影响
        let (plated, reason) = closed(Plating::Plated, "e1");
        let mut outcomes = vec![
            plated,
            open(Plating::NonPlated, 1, 1),
            open(Plating::Unknown, 0, 0),
        ];
        let mut reasons = BTreeMap::from([(Plating::Plated, reason)]);
        propagate_blocked(&mut outcomes, &mut reasons, &paths());
        assert!(
            !outcomes[1].blocked && !outcomes[2].blocked,
            "{outcomes:#?}"
        );
        assert_eq!(reasons.len(), 1);

        // unknown Blocked 时两个已知池（都有剩余）各自阻断，blocked_via 都是 [Unknown]
        let (unknown, reason) = closed(Plating::Unknown, "e2");
        let mut outcomes = vec![
            open(Plating::Plated, 1, 0),
            open(Plating::NonPlated, 0, 2),
            unknown,
        ];
        let mut reasons = BTreeMap::from([(Plating::Unknown, reason)]);
        propagate_blocked(&mut outcomes, &mut reasons, &paths());
        for o in &outcomes[..2] {
            assert!(o.blocked, "{o:#?}");
            assert_eq!(o.blocked_via, [Plating::Unknown]);
        }
    }
}
