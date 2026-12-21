//! diff：比较一个制造包的两个版本。所有者：TASK-006（骨架与两侧加载），各子模块见其所有者，
//! [`run`] 的接线：TASK-012
//!
//! 管线（各阶段在对应子模块中实现）：
//!
//! 1. 两侧加载（[`side`]）：旧版本与新版本各自 `load_board`，诊断与 Blocked id 保持原样；输出前
//!    把诊断中的 path（span、证据 span、affected_outputs、resolve_with）加侧前缀 `old:` / `new:`，
//!    合并排序后重新分配 id，并给出 (侧, 原 id) → 最终 id 的映射；
//! 2. 层配对（[`pairing`]）：按层身份（角色、铜层序号、钻孔镀铜与跨度）配对，`--pair` 显式配对；
//! 3. 逐层对象匹配与铜 XOR（[`objects`]、[`matcher`]、[`fields`]、[`xor`]）：按 X2 键或精确几何
//!    匹配对象并比较字段，铜层 XOR 面积以区间给出；
//! 4. 钻孔池（[`drill`]）：按镀铜分池比较钻孔与槽孔；
//! 5. 记录全序与分页（[`output`]）：全部记录按确定的全序排列，以不透明游标分页。
//!
//! 预算（UD-12）：diff 两侧各用一个包级 WorkMeter（每侧 PACKAGE_WEIGHT_MAX），XOR 阶段另计且在
//! 分配前计费。这是‘每条命令一个包级 WorkMeter’约束的显式例外，只适用于 diff，不是通用规则：
//! 其他命令（含未来的组合命令）仍只用一个包级 WorkMeter。预算超限复用
//! measure_work_budget_exceeded，坐标溢出复用 arithmetic_overflow。
//!
//! [`run`] 的接线（每页重新计算全部内容，无状态分页，与 query 相同）：
//!
//! - 层对按 layer_pairs 顺序处理：两侧 Gerber 层（非钻孔、已解析）用该侧的包级计数器以带前缀的 path
//!   展开（层对内先 old 后 new；未配对与 Blocked 层对的层也展开，用于行计数与 skipped 判定）；钻孔层
//!   （Excellon、角色为 drill 的 Gerber 与未解析层）只进钻孔池，Gerber 格式钻孔层在全部层对之后按
//!   path 字节序展开；
//! - 两侧都展开成功的 Paired 层对：匹配（容差由两侧坐标格式得出，不可得 → 该层对记录 Blocked；
//!   光圈尺寸容差由两侧 AD 小数位与 FS 小数位得出，见 [`matcher::aperture_lsb`]，不可得时尺寸精确
//!   比较）、分字段比较，layer_pairs[] 在 match_tolerance_nm 之后回显 size_tolerance_nm（整数或
//!   null；钻孔池不回显），未变的对计入 unchanged，其余为记录；一侧 skipped（或未解析）时另一侧的行计入
//!   layer_rows.blocked 并发 diff_layer_geometry_blocked；Paired 的另一侧是钻孔层时、以及 Added /
//!   Removed 层对，本侧全部行为 added / removed 记录（geometry 层级、几何键）；Blocked 层对的行计入
//!   blocked；
//! - 两侧角色都是铜层的 Paired 层对做 XOR，其余 Paired 为 not_copper_pair，Added / Removed 为
//!   layer_unpaired，Blocked 层对为 null；交叉标注 attribution 只在 XOR 已知且对象比较未被阻断时
//!   给出：upper = 0 → 有记录 representation_only / 无记录 none；lower > 0 → attributed /
//!   unattributed；其余 uncertain；
//! - 钻孔池（规则见 [`drill`]）：一侧没有某镀铜的池时以空池参与，所有池同一路径输出 matched /
//!   cross / removed / added / ambiguous，unchanged 为实际计数；Blocked 池的两侧对象计入
//!   layer_rows.blocked；
//! - 层对与钻孔池的 blocked_by 引用阻断它们任一输出（配对、对象比较、XOR、池）的诊断；因跨池依赖
//!   被阻断的池另引用其 blocked_via 池的诊断；
//! - 记录的 delta_nm 一律为 new_at − old_at（不减 align，Gerber 与钻孔同一口径）；
//! - diff 阶段诊断按 (path, code) 封顶 DIAG_PER_CODE_MAX（展开诊断与 load 诊断不在此列），与 load
//!   诊断、展开诊断一起排序编号后再回填 data 中的 id；输出的属性值与键文本经 PII 脱敏，每个带前缀的
//!   层至多一条 layer_pii_redacted；排序与 key_digest 用原始值。

pub mod drill;
pub mod fields;
pub mod matcher;
pub mod objects;
pub mod output;
pub mod pairing;
pub mod side;
pub mod xor;

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::expand::{Item, WorkMeter};
use copperlens_geom::flatten::FLATTEN_TOLERANCE_NM;
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::diag::{
    assign_ids, sort_key, CommonCode, DiagCap, DiagId, Diagnostic, DiffCode, DIAG_PER_CODE_MAX,
};
use copperlens_model::drill::Plating;
use copperlens_model::json::{coord_in_json_range, JSON_SAFE_COORD_MAX};
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, Span};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::DiffRequest;
use serde_json::Value;

use self::drill::{classify_hole, diff_pools, pool_sides, DrillClassified, PoolInput, PoolSide};
use self::fields::{
    classify, detect_origin_offset, offset_diagnostic, same_coordinates_check, Classified,
};
use self::matcher::{
    aperture_lsb, gerber_lsb, match_objects, match_tolerance_nm, MatchInput, Tier, Tolerance,
};
use self::objects::{gerber_objects, key_bytes, MatchObject};
use self::output::{
    diff_fingerprint, sort_records, DiffData, DrillPoolJson, LayerPairJson, LayerRowsJson,
    RecordChanges, RecordDraft, RecordKey, RecordKind, Redactors, SkippedLayer,
};
use self::pairing::{pair_layers, Change, LayerPair, PairStatus};
use self::side::{load_side, merge_side_diagnostics, IdMap, Side, SideBoard};
use self::xor::{layer_xor, xor_meter, XorSide, XorValue};
use crate::load::expand_one_labeled;
use crate::measure::area::file_start;
use crate::measure::{id_list, region_fill};
use crate::query::cursor;

/// 每页记录数的取值范围（与 query 相同）。
const LIMIT_MIN: u32 = 1;
const LIMIT_MAX: u32 = 1000;

/// `copperlens diff` / `pcb_diff`。
pub fn run(req: &DiffRequest) -> Result<CommandOutput, CommandError> {
    if !(LIMIT_MIN..=LIMIT_MAX).contains(&req.limit) {
        return Err(CommandError::invalid_args(format!(
            "argument 'limit' must be between {LIMIT_MIN} and {LIMIT_MAX}, got {}",
            req.limit
        )));
    }
    let resume = req.cursor.as_deref().map(cursor::decode).transpose()?;
    let old = load_side(Side::Old, &req.old, &req.old_overrides)?;
    let new = load_side(Side::New, &req.new, &req.new_overrides)?;
    let fingerprint = diff_fingerprint(&old.board, &new.board, req);
    let offset = match resume {
        None => 0,
        Some(c) if c.fingerprint == fingerprint => c.offset,
        Some(_) => return Err(cursor::mismatch()),
    };
    let (side_diags, ids) = merge_side_diagnostics(&old, &new);
    let pairing = pair_layers(&old, &new, &req.pairs)?;
    let align = req.align.map_or(Point::default(), |(x, y)| Point { x, y });

    let SideBoard {
        board: old_board,
        meter: old_meter,
        ..
    } = old;
    let SideBoard {
        board: new_board,
        meter: new_meter,
        ..
    } = new;
    let mut cmp = Compare {
        boards: [&old_board, &new_board],
        overrides: [&req.old_overrides, &req.new_overrides],
        meters: [old_meter, new_meter],
        ids: &ids,
        align,
        diags: Vec::new(),
        expansion: Vec::new(),
        rows: BTreeMap::new(),
        records: Vec::new(),
        deltas: Vec::new(),
        offset_span: None,
    };

    // 配对诊断：按其阻断的 `layer:<side>:<p>/pair` 找到 Blocked 层对
    let mut pair_diag: BTreeMap<String, usize> = BTreeMap::new();
    for d in pairing.diagnostics {
        let outputs = d.affected_outputs.clone();
        let handle = cmp.push(d);
        for output in outputs {
            pair_diag.insert(output, handle);
        }
    }
    let copper_pairs = pairing.pairs.iter().filter(|p| cmp.copper_pair(p)).count();
    let mut xmeter = xor_meter(copper_pairs);
    let mut pairs = Vec::new();
    for (index, pair) in pairing.pairs.iter().enumerate() {
        let mut out = cmp.layer_pair(index, pair, &mut xmeter);
        if pair.status == PairStatus::Blocked {
            for (side, layer) in [(Side::Old, pair.old), (Side::New, pair.new)] {
                let Some(i) = layer else { continue };
                let path = &cmp.boards[at(side)].layers[i].path;
                let key = format!("layer:{}:{path}/pair", side.name());
                out.blocked
                    .extend(pair_diag.get(&key).map(|&h| IdRef::Diag(h)));
            }
        }
        pairs.push(out);
    }
    if let Some(s) = detect_origin_offset(&cmp.deltas) {
        if let Some(span) = cmp.offset_span.clone() {
            cmp.push(offset_diagnostic(&s, span));
        }
    }
    let pools = cmp.drill_pools(pairing.pairs.len(), &side_diags);
    let mut board_changes = pairing.board_changes;
    cmp.guard_board_changes(&mut board_changes);
    let (layer_rows, skipped_layers) = cmp.layer_lists(&pairing.pairs);

    // 记录全序、编号与脱敏（全部记录，与页无关）
    let mut drafts = std::mem::take(&mut cmp.records);
    sort_records(&mut drafts);
    let total = drafts.len() as u64;
    if offset > total {
        return Err(cursor::mismatch());
    }
    let mut redactors = Redactors::new();
    let mut out_of_range: BTreeMap<String, Span> = BTreeMap::new();
    let mut records = Vec::with_capacity(drafts.len());
    for (i, draft) in drafts.into_iter().enumerate() {
        if !draft.key.in_json_range() {
            if let Some(r) = draft.home() {
                out_of_range
                    .entry(r.layer.clone())
                    .or_insert_with(|| r.span.clone());
            }
        }
        records.push(draft.into_json(i, &mut redactors));
    }
    for (path, redactor) in redactors {
        if let Some(d) = redactor.diagnostic(&path) {
            cmp.push(d);
        }
    }
    for (path, span) in out_of_range {
        cmp.push(
            Diagnostic::new(
                CommonCode::JsonIntegerOutOfRange,
                format!(
                    "record keys on {path} have points beyond ±{JSON_SAFE_COORD_MAX} nm, which \
                     cannot be reported as JSON integers (G2); their points_nm is null"
                ),
            )
            .with_span(span)
            .blocking([format!("layer:{path}/records/key/points_nm")]),
        );
    }

    let (diagnostics, final_ids) = cmp.finish(side_diags);
    let resolve = |refs: &[IdRef]| resolve_ids(refs, &final_ids);
    let layer_pairs = pairs
        .into_iter()
        .map(|p| LayerPairJson {
            blocked_by: resolve(&p.blocked),
            ..p.json
        })
        .collect();
    let drill_pools = pools
        .into_iter()
        .map(|p| DrillPoolJson {
            blocked_by: resolve(&p.blocked),
            ..p.json
        })
        .collect();

    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let page: Vec<_> = records
        .into_iter()
        .skip(start)
        .take(req.limit as usize)
        .collect();
    let returned = page.len() as u64;
    let next = offset + returned;
    let next_cursor = (next < total).then(|| cursor::encode(next, &fingerprint));
    let data = DiffData {
        align_nm: req.align.map(|(x, y)| Point { x, y }),
        board_changes,
        layer_pairs,
        drill_pools,
        layer_rows,
        skipped_layers,
        total,
        returned,
        truncated: next_cursor.is_some(),
        next_cursor,
        records: page,
    };
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(FLATTEN_TOLERANCE_NM))
}

/// 诊断引用：已有的最终 id（load / 展开阶段），或 diff 阶段诊断的句柄（统一排序编号后才有 id）。
#[derive(Debug, Clone)]
enum IdRef {
    Id(DiagId),
    Diag(usize),
}

/// 按顺序去重解析；被封顶截断的句柄没有 id，跳过（同组保留的诊断阻断同一输出）。
fn resolve_ids(refs: &[IdRef], final_ids: &BTreeMap<usize, DiagId>) -> Vec<DiagId> {
    let mut out: Vec<DiagId> = Vec::new();
    for r in refs {
        let id = match r {
            IdRef::Id(id) => Some(id.clone()),
            IdRef::Diag(h) => final_ids.get(h).cloned(),
        };
        if let Some(id) = id {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// 侧的数组下标。
const fn at(side: Side) -> usize {
    match side {
        Side::Old => 0,
        Side::New => 1,
    }
}

/// 一层的行计数；skipped 为 Some 时该层不产生行（blocked_by 为已是最终 id 的诊断）。
#[derive(Debug, Default)]
struct Rows {
    total: u64,
    unchanged: u64,
    blocked: u64,
    skipped: Option<Vec<DiagId>>,
}

/// 层对中一侧的状态。
enum SideState {
    Absent,
    /// 已展开的 Gerber 层。
    Known(Vec<Item>),
    /// 不产生行的 Gerber 层或未解析层（阻断诊断的最终 id）。
    Skipped(Vec<DiagId>),
    /// 钻孔层：只进钻孔池。
    Pool,
}

/// 层对的输出（blocked_by 待回填）。
struct PairOut {
    json: LayerPairJson,
    blocked: Vec<IdRef>,
}

/// 钻孔池的输出（blocked_by 待回填）。
struct PoolOut {
    json: DrillPoolJson,
    blocked: Vec<IdRef>,
}

/// 角色为 drill 的层。
fn is_drill(layer: &BoardLayer) -> bool {
    layer.identity.role.known() == Some(&LayerRole::Drill)
}

/// 钻孔层（只进钻孔池）：Excellon 与角色为 drill 的层。
fn is_pool_layer(layer: &BoardLayer) -> bool {
    matches!(layer.content, LayerContent::Drill(_)) || is_drill(layer)
}

fn is_copper(layer: &BoardLayer) -> bool {
    layer.identity.role.known().is_some_and(|r| r.is_copper())
}

fn blocked_ids<T>(value: &ResultValue<T>) -> &[DiagId] {
    match value {
        ResultValue::Known(_) => &[],
        ResultValue::Blocked(ids) => ids,
    }
}

fn push_unique(into: &mut Vec<DiagId>, ids: impl IntoIterator<Item = DiagId>) {
    for id in ids {
        if !into.contains(&id) {
            into.push(id);
        }
    }
}

/// `" (see a, b)"`；没有 id 时为空串。
fn see(ids: &[DiagId]) -> String {
    if ids.is_empty() {
        String::new()
    } else {
        format!(" (see {})", id_list(ids))
    }
}

fn sub(a: Point, b: Point) -> Option<Point> {
    Some(Point {
        x: Nm(a.x.0.checked_sub(b.x.0)?),
        y: Nm(a.y.0.checked_sub(b.y.0)?),
    })
}

/// 比较过程的状态。
struct Compare<'a> {
    boards: [&'a BoardModel; 2],
    overrides: [&'a [FileOverride]; 2],
    /// 两侧各一个包级展开计数器（UD-12）。
    meters: [WorkMeter; 2],
    ids: &'a IdMap,
    align: Point,
    /// diff 阶段诊断（句柄 = 下标），输出前封顶。
    diags: Vec<Diagnostic>,
    /// 展开诊断（id 已由展开阶段分配，不封顶）。
    expansion: Vec<Diagnostic>,
    /// 带前缀的层 path → 行计数。
    rows: BTreeMap<String, Rows>,
    records: Vec<RecordDraft>,
    /// X2 层级、键两侧各出现一次的焊盘 / 元件位移。
    deltas: Vec<Point>,
    /// 原点偏移诊断的 span：第一个提供位移的层对的新侧文件开头。
    offset_span: Option<Span>,
}

impl<'a> Compare<'a> {
    fn push(&mut self, d: Diagnostic) -> usize {
        self.diags.push(d);
        self.diags.len() - 1
    }

    fn layer(&self, side: Side, index: usize) -> &'a BoardLayer {
        &self.boards[at(side)].layers[index]
    }

    fn label(&self, side: Side, index: usize) -> String {
        side.label(&self.layer(side, index).path)
    }

    fn row(&mut self, label: &str) -> &mut Rows {
        self.rows.entry(label.to_owned()).or_default()
    }

    /// 两侧角色都是铜层的 Paired 层对（参与 XOR）。
    fn copper_pair(&self, pair: &LayerPair) -> bool {
        match (pair.status, pair.old, pair.new) {
            (PairStatus::Paired, Some(o), Some(n)) => {
                is_copper(self.layer(Side::Old, o)) && is_copper(self.layer(Side::New, n))
            }
            _ => false,
        }
    }

    /// 一侧层在层对处理阶段的状态：非钻孔 Gerber 层在此展开（权重计入该侧计数器）并登记行数或
    /// skipped；未解析层登记 skipped。
    fn side_state(&mut self, side: Side, index: Option<usize>) -> SideState {
        let Some(index) = index else {
            return SideState::Absent;
        };
        let layer = self.layer(side, index);
        if is_pool_layer(layer) {
            return SideState::Pool;
        }
        let label = side.label(&layer.path);
        let state = match &layer.content {
            LayerContent::Gerber(doc) => {
                match expand_one_labeled(layer, &label, &mut self.meters[at(side)]) {
                    None => SideState::Skipped(self.ids.map(side, blocked_ids(&doc.geometry))),
                    Some(expanded) => {
                        self.expansion.extend(expanded.diagnostics);
                        match expanded.items {
                            ResultValue::Known(items) => SideState::Known(items),
                            ResultValue::Blocked(ids) => SideState::Skipped(ids),
                        }
                    }
                }
            }
            LayerContent::Drill(_) | LayerContent::Unparsed => SideState::Skipped(Vec::new()),
        };
        let row = self.row(&label);
        match &state {
            SideState::Known(items) => row.total = items.len() as u64,
            SideState::Skipped(ids) => row.skipped = Some(ids.clone()),
            SideState::Absent | SideState::Pool => {}
        }
        state
    }

    /// 一个层对（见模块文档）。
    fn layer_pair(&mut self, index: usize, pair: &LayerPair, xmeter: &mut WorkMeter) -> PairOut {
        let old = self.side_state(Side::Old, pair.old);
        let new = self.side_state(Side::New, pair.new);
        let labels = [
            pair.old.map(|i| self.label(Side::Old, i)),
            pair.new.map(|i| self.label(Side::New, i)),
        ];
        let mut out = PairOut {
            json: LayerPairJson {
                index: index as u32,
                status: pair.status,
                old: labels[0].clone(),
                new: labels[1].clone(),
                key: pair.key.clone(),
                basis: pair.basis,
                confidence: pair.confidence,
                changes: pair.changes.clone(),
                tier: None,
                match_tolerance_nm: None,
                size_tolerance_nm: None,
                unchanged: None,
                aperture_code_only: None,
                xor: XorValue::Blocked,
                attribution: None,
                blocked_by: Vec::new(),
            },
            blocked: Vec::new(),
        };
        for state in [&old, &new] {
            if let SideState::Skipped(ids) = state {
                out.blocked.extend(ids.iter().cloned().map(IdRef::Id));
            }
        }
        let records_before = self.records.len();
        let mut records_blocked = false;
        let records_output = format!(
            "layer:{}/records",
            labels[1]
                .as_deref()
                .or(labels[0].as_deref())
                .unwrap_or_default()
        );
        match pair.status {
            PairStatus::Blocked => {
                for (state, label) in [(&old, &labels[0]), (&new, &labels[1])] {
                    if let (SideState::Known(items), Some(label)) = (state, label) {
                        self.row(label).blocked += items.len() as u64;
                    }
                }
            }
            PairStatus::Added | PairStatus::Removed => {
                self.unpaired(index, Side::Old, pair.old, &old);
                self.unpaired(index, Side::New, pair.new, &new);
            }
            PairStatus::Paired => match (&old, &new) {
                (SideState::Known(o), SideState::Known(n)) => {
                    let (Some(oi), Some(ni)) = (pair.old, pair.new) else {
                        unreachable!("a paired layer pair has both layers")
                    };
                    records_blocked =
                        !self.compare_gerber(index, (oi, o), (ni, n), &records_output, &mut out);
                }
                (SideState::Pool, _) | (_, SideState::Pool) => {
                    self.unpaired(index, Side::Old, pair.old, &old);
                    self.unpaired(index, Side::New, pair.new, &new);
                }
                _ => {
                    records_blocked = true;
                    self.geometry_blocked(&labels, [&old, &new], &records_output, &mut out);
                }
            },
        }
        if let (PairStatus::Paired, Some(o), Some(n)) = (pair.status, pair.old, pair.new) {
            let (ol, nl) = (self.layer(Side::Old, o), self.layer(Side::New, n));
            if let (LayerContent::Gerber(od), LayerContent::Gerber(nd)) = (&ol.content, &nl.content)
            {
                let (olabel, nlabel) = (self.label(Side::Old, o), self.label(Side::New, n));
                if let Some(d) =
                    same_coordinates_check(&olabel, &od.file_attrs, &nlabel, &nd.file_attrs)
                {
                    self.push(d);
                }
            }
        }
        out.json.xor = match pair.status {
            PairStatus::Blocked => XorValue::Blocked,
            PairStatus::Added | PairStatus::Removed => XorValue::NotApplicable("layer_unpaired"),
            PairStatus::Paired if self.copper_pair(pair) => {
                self.xor(pair, [&old, &new], xmeter, &mut out.blocked)
            }
            PairStatus::Paired => XorValue::NotApplicable("not_copper_pair"),
        };
        let has_records = self.records.len() > records_before;
        out.json.attribution = match &out.json.xor {
            XorValue::Known(x) if !records_blocked => Some(
                match (
                    x.area_mm2.upper.um2() == 0,
                    x.area_mm2.lower.um2() > 0,
                    has_records,
                ) {
                    (true, _, true) => "representation_only",
                    (true, _, false) => "none",
                    (false, true, true) => "attributed",
                    (false, true, false) => "unattributed",
                    (false, false, _) => "uncertain",
                },
            ),
            _ => None,
        };
        out
    }

    /// 未配对（或与钻孔层成对）的 Gerber 层：全部行为 added / removed 记录（geometry 层级）。
    fn unpaired(&mut self, pair: usize, side: Side, index: Option<usize>, state: &SideState) {
        let (Some(index), SideState::Known(items)) = (index, state) else {
            return;
        };
        let layer = self.layer(side, index);
        let LayerContent::Gerber(doc) = &layer.content else {
            return;
        };
        let objects = gerber_objects(side, layer, doc, items);
        let kind = match side {
            Side::Old => RecordKind::Removed,
            Side::New => RecordKind::Added,
        };
        for obj in &objects {
            let (o, n) = match side {
                Side::Old => (Some(obj), None),
                Side::New => (None, Some(obj)),
            };
            let draft = draft(Scope::Pair(pair), kind, Tier::Geometry, obj, None, o, n);
            self.records.push(draft);
        }
    }

    /// 一侧 skipped（或未解析）的 Paired 层对：另一侧的行计入 blocked，发 diff_layer_geometry_blocked。
    fn geometry_blocked(
        &mut self,
        labels: &[Option<String>; 2],
        states: [&SideState; 2],
        records_output: &str,
        out: &mut PairOut,
    ) {
        let mut reasons = Vec::new();
        let mut counted = Vec::new();
        for (state, label) in states.into_iter().zip(labels) {
            let Some(label) = label else { continue };
            match state {
                SideState::Skipped(ids) => {
                    reasons.push(format!("{label} has no determined geometry{}", see(ids)));
                }
                SideState::Known(items) => {
                    self.row(label).blocked += items.len() as u64;
                    counted.push(format!("{} rows of {label}", items.len()));
                }
                SideState::Absent | SideState::Pool => {}
            }
        }
        let counted = if counted.is_empty() {
            String::new()
        } else {
            format!("; the {} are counted as blocked", counted.join(" and "))
        };
        let path = records_output
            .strip_prefix("layer:")
            .and_then(|p| p.strip_suffix("/records"))
            .unwrap_or_default();
        let handle = self.push(
            Diagnostic::new(
                DiffCode::LayerGeometryBlocked,
                format!(
                    "objects of layer pair {} / {} are not compared: {}{counted}",
                    labels[0].as_deref().unwrap_or("-"),
                    labels[1].as_deref().unwrap_or("-"),
                    reasons.join(", ")
                ),
            )
            .with_span(file_start(path))
            .blocking([records_output.to_owned()]),
        );
        out.blocked.push(IdRef::Diag(handle));
    }

    /// 两侧都已展开的 Gerber 层对：匹配与分字段比较。返回 false 表示对象比较被阻断。
    fn compare_gerber(
        &mut self,
        pair: usize,
        (oi, old_items): (usize, &[Item]),
        (ni, new_items): (usize, &[Item]),
        records_output: &str,
        out: &mut PairOut,
    ) -> bool {
        let (ol, nl) = (self.layer(Side::Old, oi), self.layer(Side::New, ni));
        let (LayerContent::Gerber(od), LayerContent::Gerber(nd)) = (&ol.content, &nl.content)
        else {
            return false;
        };
        let (olabel, nlabel) = (self.label(Side::Old, oi), self.label(Side::New, ni));
        let rows = [
            (olabel.clone(), old_items.len()),
            (nlabel.clone(), new_items.len()),
        ];
        let tol = gerber_lsb(od)
            .zip(gerber_lsb(nd))
            .and_then(|(a, b)| match_tolerance_nm(a, b));
        let Some(tol) = tol else {
            let mut ids = self.ids.map(Side::Old, blocked_ids(&od.format));
            push_unique(&mut ids, self.ids.map(Side::Old, blocked_ids(&od.units)));
            push_unique(&mut ids, self.ids.map(Side::New, blocked_ids(&nd.format)));
            push_unique(&mut ids, self.ids.map(Side::New, blocked_ids(&nd.units)));
            let path = &records_output["layer:".len()..records_output.len() - "/records".len()];
            let handle = self.push(
                Diagnostic::new(
                    DiffCode::LayerGeometryBlocked,
                    format!(
                        "objects of layer pair {olabel} / {nlabel} are not compared: the \
                         coordinate precision does not give a usable match tolerance{}; the \
                         {} and {} rows are counted as blocked",
                        see(&ids),
                        old_items.len(),
                        new_items.len()
                    ),
                )
                .with_span(file_start(path))
                .blocking([records_output.to_owned()]),
            );
            out.blocked.push(IdRef::Diag(handle));
            for (label, n) in rows {
                self.row(&label).blocked += n as u64;
            }
            return false;
        };
        out.json.match_tolerance_nm = Some(tol);
        let size_tol = aperture_lsb(od)
            .zip(aperture_lsb(nd))
            .and_then(|(a, b)| match_tolerance_nm(a, b));
        out.json.size_tolerance_nm = size_tol;
        let tolerance = Tolerance {
            point_nm: tol,
            size_nm: size_tol,
        };
        let old_objects = gerber_objects(Side::Old, ol, od, old_items);
        let new_objects = gerber_objects(Side::New, nl, nd, new_items);
        let outcome = match match_objects(&MatchInput {
            old: &old_objects,
            new: &new_objects,
            tol_nm: tol,
            size_tol_nm: size_tol,
            align: self.align,
            old_path: &olabel,
            new_path: &nlabel,
        }) {
            Ok(outcome) => outcome,
            Err(d) => {
                let handle = self.push(d.blocking([records_output.to_owned()]));
                out.blocked.push(IdRef::Diag(handle));
                for (label, n) in rows {
                    self.row(&label).blocked += n as u64;
                }
                return false;
            }
        };
        for d in outcome.diagnostics {
            self.push(d);
        }
        out.json.tier = Some(outcome.tier.as_str());
        let scope = Scope::Pair(pair);
        let (mut unchanged, mut aperture_code_only) = (0u64, 0u64);
        for m in &outcome.matched {
            let (o, n) = (&old_objects[m.old], &new_objects[m.new]);
            match classify(o, n, m.tier, &tolerance, self.align) {
                Classified::Unchanged {
                    aperture_code_only: code_only,
                } => {
                    unchanged += 1;
                    aperture_code_only += u64::from(code_only);
                    self.row(&o.r.layer).unchanged += 1;
                    self.row(&n.r.layer).unchanged += 1;
                }
                Classified::Modified { changes, .. } => {
                    let mut d = draft(
                        scope,
                        RecordKind::Modified,
                        m.tier,
                        o,
                        None,
                        Some(o),
                        Some(n),
                    );
                    let changes = *changes;
                    d.changes = RecordChanges {
                        geometry: changes.geometry,
                        aperture: changes.aperture,
                        transform: changes.transform,
                        polarity: changes.polarity,
                        attributes: changes.attributes,
                        inner_attributes: changes.inner_attributes,
                        ..RecordChanges::default()
                    };
                    self.records.push(d);
                }
            }
        }
        out.json.unchanged = Some(unchanged);
        out.json.aperture_code_only = Some(aperture_code_only);
        for &(i, tier) in &outcome.removed {
            let o = &old_objects[i];
            let d = draft(scope, RecordKind::Removed, tier, o, None, Some(o), None);
            self.records.push(d);
        }
        for &(j, tier) in &outcome.added {
            let n = &new_objects[j];
            let d = draft(scope, RecordKind::Added, tier, n, None, None, Some(n));
            self.records.push(d);
        }
        for group in &outcome.ambiguous {
            let olds: Vec<&MatchObject> = group.old.iter().map(|&i| &old_objects[i]).collect();
            let news: Vec<&MatchObject> = group.new.iter().map(|&j| &new_objects[j]).collect();
            self.records
                .push(ambiguous(scope, group.tier, &group.key, &olds, &news, None));
        }
        self.collect_deltas(&old_objects, &new_objects, &outcome.matched, &nlabel);
        true
    }

    /// X2 层级、键两侧各出现一次的配对的位移 (new.center − align) − old.center。
    fn collect_deltas(
        &mut self,
        old: &[MatchObject],
        new: &[MatchObject],
        matched: &[matcher::Matched],
        new_label: &str,
    ) {
        fn count(objects: &[MatchObject]) -> BTreeMap<&objects::X2Key, u32> {
            let mut n = BTreeMap::new();
            for o in objects {
                if let Some(key) = &o.x2 {
                    *n.entry(key).or_default() += 1;
                }
            }
            n
        }
        let (old_n, new_n) = (count(old), count(new));
        let before = self.deltas.len();
        for m in matched.iter().filter(|m| m.tier == Tier::X2) {
            let (o, n) = (&old[m.old], &new[m.new]);
            let Some(key) = &o.x2 else { continue };
            if old_n.get(key) != Some(&1) || new_n.get(key) != Some(&1) {
                continue;
            }
            if let Some(d) = sub(n.center, self.align).and_then(|p| sub(p, o.center)) {
                self.deltas.push(d);
            }
        }
        if self.deltas.len() > before && self.offset_span.is_none() {
            self.offset_span = Some(file_start(new_label));
        }
    }

    /// 铜层对的 XOR；阻断诊断计入层对的 blocked_by。
    fn xor(
        &mut self,
        pair: &LayerPair,
        states: [&SideState; 2],
        xmeter: &mut WorkMeter,
        blocked: &mut Vec<IdRef>,
    ) -> XorValue {
        let (Some(o), Some(n)) = (pair.old, pair.new) else {
            return XorValue::Blocked;
        };
        let labels = [self.label(Side::Old, o), self.label(Side::New, n)];
        let old_side = self.xor_side(Side::Old, o, &labels[0], states[0]);
        let new_side = self.xor_side(Side::New, n, &labels[1], states[1]);
        let mut diags = Vec::new();
        let value = layer_xor(&old_side, &new_side, self.align, xmeter, &mut diags);
        for d in diags {
            let blocking = !d.affected_outputs.is_empty();
            let handle = self.push(d);
            if blocking {
                blocked.push(IdRef::Diag(handle));
            }
        }
        value
    }

    /// XOR 的一侧：图元与该侧阻断原因的最终 id（图像极性、几何、展开）。
    fn xor_side<'s>(
        &self,
        side: Side,
        index: usize,
        path: &'s str,
        state: &'s SideState,
    ) -> XorSide<'s>
    where
        'a: 's,
    {
        let layer = self.layer(side, index);
        let mut ids = Vec::new();
        if let LayerContent::Gerber(doc) = &layer.content {
            ids = self.ids.map(side, blocked_ids(&doc.image_polarity));
            push_unique(&mut ids, self.ids.map(side, blocked_ids(&doc.geometry)));
        }
        let items = match state {
            SideState::Known(items) => Some(items.as_slice()),
            SideState::Skipped(skip) => {
                push_unique(&mut ids, skip.iter().cloned());
                None
            }
            SideState::Absent | SideState::Pool => None,
        };
        XorSide {
            path,
            layer,
            items,
            blocked_by: ids,
            fill: region_fill(self.overrides[at(side)], &layer.path),
        }
    }

    /// 钻孔层的行计数与 skipped 登记，Gerber 格式钻孔层按 path 字节序展开（每侧），然后建池比较。
    fn drill_pools(&mut self, pair_count: usize, upstream: &[Diagnostic]) -> Vec<PoolOut> {
        let mut items: [BTreeMap<usize, Vec<Item>>; 2] = Default::default();
        for side in [Side::Old, Side::New] {
            let board = self.boards[at(side)];
            let mut gerber: Vec<usize> = Vec::new();
            for (index, layer) in board.layers.iter().enumerate() {
                let label = side.label(&layer.path);
                match &layer.content {
                    LayerContent::Drill(doc) => match (doc.hits.known(), doc.slots.known()) {
                        (Some(hits), Some(slots)) => {
                            self.row(&label).total = (hits.len() + slots.len()) as u64;
                        }
                        _ => {
                            let mut ids = self.ids.map(side, blocked_ids(&doc.hits));
                            push_unique(&mut ids, self.ids.map(side, blocked_ids(&doc.slots)));
                            self.row(&label).skipped = Some(ids);
                        }
                    },
                    LayerContent::Gerber(_) if is_drill(layer) => gerber.push(index),
                    LayerContent::Unparsed if is_drill(layer) => {
                        self.row(&label).skipped = Some(Vec::new());
                    }
                    _ => {}
                }
            }
            gerber.sort_by(|a, b| board.layers[*a].path.cmp(&board.layers[*b].path));
            for index in gerber {
                let layer = &board.layers[index];
                let LayerContent::Gerber(doc) = &layer.content else {
                    continue;
                };
                let label = side.label(&layer.path);
                match expand_one_labeled(layer, &label, &mut self.meters[at(side)]) {
                    None => {
                        let ids = self.ids.map(side, blocked_ids(&doc.geometry));
                        self.row(&label).skipped = Some(ids);
                    }
                    Some(expanded) => {
                        self.expansion.extend(expanded.diagnostics);
                        match expanded.items {
                            ResultValue::Known(known) => {
                                self.row(&label).total = known.len() as u64;
                                items[at(side)].insert(index, known);
                            }
                            ResultValue::Blocked(ids) => self.row(&label).skipped = Some(ids),
                        }
                    }
                }
            }
        }
        let (old_pools, old_skipped) = pool_sides(Side::Old, self.boards[0], &items[0]);
        let (new_pools, new_skipped) = pool_sides(Side::New, self.boards[1], &items[1]);
        drop(items);
        let mut outcomes = diff_pools(
            &PoolInput {
                pools: &old_pools,
                skipped: &old_skipped,
                board: self.boards[0],
            },
            &PoolInput {
                pools: &new_pools,
                skipped: &new_skipped,
                board: self.boards[1],
            },
            self.align,
            self.ids,
            upstream,
        );
        // 第一遍：推入全部池的诊断，按镀铜记下各池的阻断句柄（跨池依赖被阻断的池另引用之）
        let mut pool_blocked: BTreeMap<Plating, Vec<IdRef>> = BTreeMap::new();
        for outcome in &mut outcomes {
            let mut blocked = Vec::new();
            for d in std::mem::take(&mut outcome.diagnostics) {
                let blocking = !d.affected_outputs.is_empty();
                let handle = self.push(d);
                if blocking {
                    blocked.push(IdRef::Diag(handle));
                }
            }
            pool_blocked.insert(outcome.plating, blocked);
        }
        // 第二遍：一侧没有该镀铜的池时以空池参与，所有池走同一路径
        let empty = PoolSide::empty();
        let mut out = Vec::new();
        for outcome in outcomes {
            let plating = outcome.plating;
            let scope = Scope::Pool(pair_count, plating);
            let o = old_pools.get(&plating).unwrap_or(&empty);
            let n = new_pools.get(&plating).unwrap_or(&empty);
            let layers = |side: Side, pool: &PoolSide| -> Vec<String> {
                pool.layers.iter().map(|&i| self.label(side, i)).collect()
            };
            let mut json = DrillPoolJson {
                plating,
                old_layers: layers(Side::Old, o),
                new_layers: layers(Side::New, n),
                tier: outcome.tier.map(Tier::as_str),
                match_tolerance_nm: outcome.tol_nm,
                unchanged: None,
                blocked_by: Vec::new(),
            };
            let mut blocked = pool_blocked.get(&plating).cloned().unwrap_or_default();
            for q in &outcome.blocked_via {
                blocked.extend(pool_blocked.get(q).into_iter().flatten().cloned());
            }
            if outcome.blocked {
                for pool in [o, n] {
                    for obj in &pool.objects {
                        self.row(&obj.r.layer).blocked += 1;
                    }
                }
                out.push(PoolOut { json, blocked });
                continue;
            }
            let mut unchanged = 0u64;
            for &(oi, ni, tier) in &outcome.matched {
                unchanged += self.hole_pair(scope, tier, (o, oi), (n, ni));
            }
            for &(po, i, pn, j) in &outcome.cross {
                if let (Some(cp), Some(cn)) = (old_pools.get(&po), new_pools.get(&pn)) {
                    unchanged += self.hole_pair(scope, Tier::Geometry, (cp, i), (cn, j));
                }
            }
            for &(i, tier) in &outcome.removed {
                self.pool_record(scope, RecordKind::Removed, tier, (o, i), None);
            }
            for &(j, tier) in &outcome.added {
                self.pool_record(scope, RecordKind::Added, tier, (n, j), None);
            }
            for group in &outcome.ambiguous {
                let olds: Vec<&MatchObject> = group.old.iter().map(|&i| &o.objects[i]).collect();
                let news: Vec<&MatchObject> = group.new.iter().map(|&j| &n.objects[j]).collect();
                let rep_plating = group
                    .old
                    .first()
                    .map(|&i| o.plating_of[i])
                    .or_else(|| group.new.first().map(|&j| n.plating_of[j]));
                self.records.push(ambiguous(
                    scope,
                    group.tier,
                    &group.key,
                    &olds,
                    &news,
                    rep_plating,
                ));
            }
            json.unchanged = Some(unchanged);
            out.push(PoolOut { json, blocked });
        }
        out
    }

    /// 一对匹配上的孔 / 槽：未变返回 1（计入两侧层的 unchanged），否则推入 resized / modified 记录。
    fn hole_pair(
        &mut self,
        scope: Scope,
        tier: Tier,
        (op, oi): (&PoolSide, usize),
        (np, ni): (&PoolSide, usize),
    ) -> u64 {
        match classify_hole(op, oi, np, ni, tier, self.align) {
            DrillClassified::Unchanged => {
                self.row(&op.objects[oi].r.layer).unchanged += 1;
                self.row(&np.objects[ni].r.layer).unchanged += 1;
                1
            }
            DrillClassified::Resized { old_nm, new_nm } => {
                let changes = RecordChanges {
                    diameter_nm: Some((old_nm, new_nm)),
                    ..RecordChanges::default()
                };
                self.pool_record(
                    scope,
                    RecordKind::Resized,
                    tier,
                    (op, oi),
                    Some((np, ni, changes)),
                );
                0
            }
            DrillClassified::Modified {
                plating,
                function,
                attributes,
                ..
            } => {
                let changes = RecordChanges {
                    attributes,
                    plating,
                    function,
                    ..RecordChanges::default()
                };
                self.pool_record(
                    scope,
                    RecordKind::Modified,
                    tier,
                    (op, oi),
                    Some((np, ni, changes)),
                );
                0
            }
        }
    }

    /// 钻孔池记录：first 为旧侧对象（Removed 与成对记录）或新侧对象（Added）；成对记录另给新侧对象
    /// 与变化。
    fn pool_record(
        &mut self,
        scope: Scope,
        kind: RecordKind,
        tier: Tier,
        (pool, i): (&PoolSide, usize),
        paired: Option<(&PoolSide, usize, RecordChanges)>,
    ) {
        let obj = &pool.objects[i];
        let plating = Some(pool.plating_of[i]);
        let mut d = match (kind, paired) {
            (RecordKind::Added, _) => draft(scope, kind, tier, obj, plating, None, Some(obj)),
            (_, Some((np, ni, changes))) => {
                let mut d = draft(
                    scope,
                    kind,
                    tier,
                    obj,
                    plating,
                    Some(obj),
                    Some(&np.objects[ni]),
                );
                d.changes = changes;
                d
            }
            (_, None) => draft(scope, kind, tier, obj, plating, Some(obj), None),
        };
        d.pool = Some(scope.plating());
        self.records.push(d);
    }

    /// board_changes 中超出 JSON 安全范围的铜厚（load 阶段未做界检查）置为 null，每侧一条
    /// json_integer_out_of_range。
    fn guard_board_changes(&mut self, changes: &mut [Change]) {
        for change in changes
            .iter_mut()
            .filter(|c| c.field == "job/copper_thicknesses")
        {
            for (side, value) in [(Side::Old, &mut change.old), (Side::New, &mut change.new)] {
                let Value::Array(values) = value else {
                    continue;
                };
                let in_range = values
                    .iter()
                    .all(|v| v.as_i64().is_some_and(coord_in_json_range));
                if in_range {
                    continue;
                }
                *value = Value::Null;
                let job = self.boards[at(side)]
                    .job
                    .as_ref()
                    .map_or_else(String::new, |j| side.label(&j.path));
                self.push(
                    Diagnostic::new(
                        CommonCode::JsonIntegerOutOfRange,
                        format!(
                            "job file '{job}' declares copper thicknesses beyond                              ±{JSON_SAFE_COORD_MAX} nm, which cannot be reported as JSON                              integers (G2); board_changes reports them as null"
                        ),
                    )
                    .blocking([format!("board:{}:board/job/copper_thicknesses", side.name())]),
                );
            }
        }
    }

    /// layer_rows 与 skipped_layers：按 layer_pairs 顺序，层对内先 old 后 new。
    fn layer_lists(&mut self, pairs: &[LayerPair]) -> (Vec<LayerRowsJson>, Vec<SkippedLayer>) {
        let mut rows = Vec::new();
        let mut skipped = Vec::new();
        let mut seen = BTreeSet::new();
        for pair in pairs {
            for (side, index) in [(Side::Old, pair.old), (Side::New, pair.new)] {
                let Some(index) = index else { continue };
                let label = self.label(side, index);
                if !seen.insert(label.clone()) {
                    continue;
                }
                let row = self.rows.remove(&label).unwrap_or_default();
                match row.skipped {
                    Some(blocked_by) => skipped.push(SkippedLayer {
                        path: label,
                        blocked_by,
                    }),
                    None => rows.push(LayerRowsJson {
                        path: label,
                        total: row.total,
                        unchanged: row.unchanged,
                        blocked: row.blocked,
                    }),
                }
            }
        }
        (rows, skipped)
    }

    /// diff 阶段诊断按 (path, code) 封顶后与 load、展开诊断一起排序编号；返回全部诊断与句柄 → 最终 id。
    fn finish(self, side_diags: Vec<Diagnostic>) -> (Vec<Diagnostic>, BTreeMap<usize, DiagId>) {
        let mut own: Vec<(usize, Diagnostic)> = self.diags.into_iter().enumerate().collect();
        own.sort_by(|a, b| sort_key(&a.1).cmp(&sort_key(&b.1)));
        let mut cap = DiagCap::default();
        own.retain(|(_, d)| cap.admit(d, DIAG_PER_CODE_MAX));
        let suppressed = cap
            .suppressed()
            .into_iter()
            .map(|s| (None, s.to_diagnostic(DiffCode::DiagnosticsSuppressed)));
        let mut tagged: Vec<(Option<usize>, Diagnostic)> = side_diags
            .into_iter()
            .chain(self.expansion)
            .map(|d| (None, d))
            .chain(own.into_iter().map(|(h, d)| (Some(h), d)))
            .chain(suppressed)
            .collect();
        tagged.sort_by(|a, b| sort_key(&a.1).cmp(&sort_key(&b.1)));
        let (handles, mut diagnostics): (Vec<Option<usize>>, Vec<Diagnostic>) =
            tagged.into_iter().unzip();
        assign_ids(&mut diagnostics);
        let ids = handles
            .into_iter()
            .zip(&diagnostics)
            .filter_map(|(h, d)| h.map(|h| (h, d.id.clone())))
            .collect();
        (diagnostics, ids)
    }
}

/// 记录所在的范围：层对（下标）或钻孔池（层对数，镀铜）。
#[derive(Debug, Clone, Copy)]
enum Scope {
    Pair(usize),
    Pool(usize, Plating),
}

impl Scope {
    /// 全序中的范围序：层对下标；钻孔池排在全部层对之后，按 plated / non_plated / unknown。
    fn rank(self) -> usize {
        match self {
            Scope::Pair(index) => index,
            Scope::Pool(pairs, plating) => {
                pairs
                    + match plating {
                        Plating::Plated => 0,
                        Plating::NonPlated => 1,
                        Plating::Unknown => 2,
                    }
            }
        }
    }

    fn pair(self) -> Option<u32> {
        match self {
            Scope::Pair(index) => Some(index as u32),
            Scope::Pool(..) => None,
        }
    }

    fn plating(self) -> Plating {
        match self {
            Scope::Pool(_, plating) => plating,
            Scope::Pair(_) => Plating::Unknown,
        }
    }
}

/// 单对象记录：键取自 key_obj（tier 下的键），old / new 为两侧对象。
fn draft(
    scope: Scope,
    kind: RecordKind,
    tier: Tier,
    key_obj: &MatchObject,
    plating: Option<Plating>,
    old: Option<&MatchObject>,
    new: Option<&MatchObject>,
) -> RecordDraft {
    RecordDraft {
        scope_rank: scope.rank(),
        kind,
        pair: scope.pair(),
        pool: None,
        tier,
        key: RecordKey::of(tier, key_obj, plating),
        key_bytes: key_bytes(tier, key_obj),
        center: key_obj.center,
        old_ref: old.map(|o| o.r.clone()),
        new_ref: new.map(|n| n.r.clone()),
        old_refs: Vec::new(),
        new_refs: Vec::new(),
        old_at: old.map(|o| o.center),
        new_at: new.map(|n| n.center),
        // 两侧中心都在 ±JSON_SAFE_COORD_MAX 内，差不溢出
        delta_nm: old.zip(new).and_then(|(o, n)| sub(n.center, o.center)),
        changes: RecordChanges::default(),
    }
}

/// 歧义组记录：代表对象为 olds[0]（为空时 news[0]），key 为组的 key_bytes（DD-24）。
fn ambiguous(
    scope: Scope,
    tier: Tier,
    key: &[u8],
    olds: &[&MatchObject],
    news: &[&MatchObject],
    plating: Option<Plating>,
) -> RecordDraft {
    let rep = olds.first().or(news.first()).copied();
    let mut d = match rep {
        Some(rep) => draft(
            scope,
            RecordKind::AmbiguousGroup,
            tier,
            rep,
            plating,
            None,
            None,
        ),
        None => unreachable!("an ambiguous group has objects"),
    };
    d.key_bytes = key.to_vec();
    d.old_refs = olds.iter().map(|o| o.r.clone()).collect();
    d.new_refs = news.iter().map(|n| n.r.clone()).collect();
    if let Scope::Pool(_, plating) = scope {
        d.pool = Some(plating);
    }
    d
}
