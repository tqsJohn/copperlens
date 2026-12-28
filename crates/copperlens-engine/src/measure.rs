//! measure。所有者：TASK-016
//!
//! [`run`]：load_board 之后，对每个铜层（LayerRole 为 copper_*，按 --layer 过滤，path 字节序）按
//! --only 计算 copper_area（[`area`]）、min_width（[`width`]）、min_spacing（[`spacing`]），全板计算
//! annular_ring（[`annular`]）。长度类结果统一为 [`Length`]：区间先在 2 倍缩放单位上求出，再一次
//! 定向舍入到 nm——lower 向下、upper 向上，value 用 4 倍单位表示（近似值 X 的 2 倍为
//! 2·⌊X⌋ + [X 非整数]，严格落在 (2⌊X⌋, 2⌊X⌋ + 2) 内，不会跨过 round-half-even 的分界），
//! 所以无理数距离的 value 也精确。uncertain 按 D5-4 判定（[`uncertain`]）；铜层底片混有
//! 板框等其他内容时，三项另加 non_copper_content_on_film，数值不变。
//!
//! 每个字段为三态 [`MeasureValue`]：Known 为结果对象；NotApplicable 为 `{"not_applicable": reason}`
//! （没有圆光圈 draw、不足两个岛、没有已测孔）；Blocked 为 null，且必有一条诊断的 affected_outputs
//! 登记该字段。未请求的字段省略。
//!
//! 拒绝出数（字段为 null，诊断的 affected_outputs 为 `layer:<path>/<字段>`）：
//!
//! 1. image_polarity Blocked → measure_image_polarity_negative（候选与 resolve_with 取自上游
//!    gerber_image_polarity_negative）；
//! 2. FilePolarity = Negative，或 image_polarity 覆盖为 negative → measure_negative_layer_unsupported；
//! 3. geometry 或展开结果 Blocked → measure_layer_geometry_blocked（message 引用上游诊断 id）；
//! 4. compose 阻断（region 无效 / 填充歧义、预检越界等）→ 沿用 compose 的 geom_* 诊断，copper_area
//!    与 min_spacing 都登记在它的 affected_outputs 中；
//! 5. 工作量预算（SEC-003、SEC2-R1、SEC2-007）→ measure_work_budget_exceeded，按阶段计量、两道闸门：
//!    - 预检：compose 之前按 [`budget`] 的分阶段成本模型估计该层（合成 tick = 边 + 扫描分段 +
//!      2·交点，证书 tick = 证书边 + 环绕访问，单位为参考机预测 ns；字节同理）；线距只需合成项、
//!      面积需要合成 + 证书项（PERF2-003），超过单层 tick / 字节上限时不调用 compose（或只放弃
//!      copper_area），被拒的字段为 null；预测只用于单层准入，一条命令的累计 tick 在每层测完后按
//!      实际工作量结算（[`budget::settle`]：合成按估计的 E + F + 2X，证书按证书边与证书实际计数），
//!      已结算的累计 tick 用尽后，后续层的字段按包级拒绝；
//!    - 证书实际工作量闸门：证书的环绕访问 + 叶检查 + 候选命中超过 cert_work_max 时 copper_area 为
//!      null（不按规模降级为 empirical），停止前的实际计数照常结算；
//!    - 线距配对求值次数超过 SPACING_PAIR_EVAL_MAX 时 min_spacing 为 null。
//!
//!    上限（[`budget::Limits`]）由 [`run_with_limits`] 经 Tally 传到各层的准入与证书；[`run`] 使用
//!    config 中的常量。
//!
//! 展开用一条命令共享的 WorkMeter（PACKAGE_WEIGHT_MAX，SEC-006），包级耗尽时按规则 3 阻断。未请求
//! annular_ring 时各层的图元在该层测完后立即释放。
//!
//! 层被拒绝时 annular_ring 中该层的 min 同样为 null（同一条诊断登记 `layer:<path>/annular_ring`）。
//!
//! 没有识别出任何铜层时 layers 为空，由 layer_copper_missing（与 inspect 共用 [`copper_missing`]）登记
//! `board:board/copper_layer_count`，所以无论请求哪些字段 status 都不为 ok；请求了 annular_ring 时它为
//! null 并登记在同一条诊断中。有铜层而 --layer 没有匹配到时不属于这种情况。

pub mod area;
pub mod certificate;
pub mod config;

pub mod budget;

mod annular;
pub(crate) mod spacing;
pub(crate) mod uncertain;
mod width;

use std::collections::BTreeSet;

use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, RegionFill};
use copperlens_geom::expand::{self, ExpandBudget, Item, WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_geom::flatten::FLATTEN_TOLERANCE_NM;
use copperlens_geom::polygon::SCALE_S;
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::diag::{assign_ids, sort_diagnostics, DiagId, Diagnostic, MeasureCode};
use copperlens_model::graphics::{FilePolarity, GerberDoc, GraphicsStream, ImagePolarity};
use copperlens_model::interval::{nm_interval_from_scaled, BoundKind, Interval};
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, Span};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::{MeasureKind, MeasureRequest};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use crate::inspect::data::copper_missing;
use crate::load::{is_mixed_copper_film, load_board, LoadedBoard};

use self::annular::{AnnularRing, CopperLayer};
use self::area::{copper_area_with, file_start, Composition, CopperArea};
use self::budget::{admit, layer_cost, LayerCost, Limits, Refusal, Verdict};
use self::config::D_EMP_NM;
use self::spacing::{min_spacing, SpacingInput};
use self::uncertain::{judge_length, NON_COPPER_CONTENT_ON_FILM};
use self::width::min_width;

/// measure 字段的三态（ARCH-008）：Known(v) 序列化为 v；NotApplicable(reason) 序列化为
/// `{"not_applicable": reason}`；Blocked 序列化为 null。Blocked 不携带 DiagId（measure 的诊断 id 在
/// run 末尾才分配），与诊断的关联由诊断 affected_outputs 中登记的字段路径表达。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasureValue<T> {
    Known(T),
    NotApplicable(NotApplicable),
    Blocked,
}

/// 字段不适用的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotApplicable {
    /// 该层没有可测线宽的圆光圈 draw。
    NoRoundDraws,
    /// 铜岛少于 2 个。
    FewerThanTwoIslands,
    /// 没有可测的孔 / 焊盘对。
    NoMeasuredHoles,
}

impl<T: Serialize> Serialize for MeasureValue<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            MeasureValue::Known(v) => v.serialize(s),
            MeasureValue::NotApplicable(reason) => {
                let mut map = s.serialize_map(Some(1))?;
                map.serialize_entry("not_applicable", reason)?;
                map.end()
            }
            MeasureValue::Blocked => s.serialize_none(),
        }
    }
}

/// 长度类测量结果（nm）：区间、uncertain 判定、方法、位置与证据 span。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Length {
    pub value: Nm,
    pub lower: Nm,
    pub upper: Nm,
    pub bound_kind: BoundKind,
    pub uncertain: bool,
    pub uncertain_reasons: Vec<&'static str>,
    pub method: &'static str,
    pub location: Point,
    pub evidence: Vec<Span>,
}

impl Length {
    /// d_nm 为该结果所用的 D（proven 为 0，empirical 为 D_EMP_NM），用于 value_le_factor_d。
    pub fn new(
        interval: Interval<Nm>,
        d_nm: i64,
        method: &'static str,
        location: Point,
        evidence: Vec<Span>,
    ) -> Length {
        let uncertain_reasons = judge_length(&interval, d_nm);
        Length {
            value: interval.value,
            lower: interval.lower,
            upper: interval.upper,
            bound_kind: interval.bound_kind,
            uncertain: !uncertain_reasons.is_empty(),
            uncertain_reasons,
            method,
            location,
            evidence,
        }
    }
}

/// 一个候选量（2 倍缩放单位）：近似值 X 满足 ⌊X⌋ = floor2（exact 时 X = floor2），真实值 ∈
/// [lower2, upper2]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) floor2: i128,
    pub(crate) exact: bool,
    pub(crate) lower2: i128,
    pub(crate) upper2: i128,
    pub(crate) kind: BoundKind,
    pub(crate) method: &'static str,
    /// 平局键（value 相同时取较小者）。
    pub(crate) key: [u64; 6],
    /// 调用方用来找回位置与证据的下标。
    pub(crate) pair: (usize, usize),
}

/// 多个候选的最小值：lower / upper 分别取最小；value 取近似值最小的候选（平局按 key）。
#[derive(Debug, Default)]
pub(crate) struct MinTracker {
    best: Option<Candidate>,
    lower2: Option<i128>,
    upper2: Option<i128>,
    /// 各 bound_kind（按强弱排序）候选的最小 lower2。
    kinds: [Option<i128>; 3],
}

/// 由强到弱：proven、certified、empirical。
fn kind_rank(kind: BoundKind) -> usize {
    match kind {
        BoundKind::Proven => 0,
        BoundKind::Certified => 1,
        BoundKind::Empirical => 2,
    }
}

const KINDS_BY_RANK: [BoundKind; 3] = [
    BoundKind::Proven,
    BoundKind::Certified,
    BoundKind::Empirical,
];

impl MinTracker {
    pub(crate) fn push(&mut self, c: Candidate) {
        let min = |slot: Option<i128>, v: i128| Some(slot.map_or(v, |s| s.min(v)));
        self.lower2 = min(self.lower2, c.lower2);
        self.upper2 = min(self.upper2, c.upper2);
        let rank = kind_rank(c.kind);
        self.kinds[rank] = min(self.kinds[rank], c.lower2);
        let order = |c: &Candidate| (c.floor2, !c.exact, c.key);
        if self.best.as_ref().is_none_or(|b| order(&c) < order(b)) {
            self.best = Some(c);
        }
    }

    pub(crate) fn upper2(&self) -> Option<i128> {
        self.upper2
    }

    pub(crate) fn best(&self) -> Option<&Candidate> {
        self.best.as_ref()
    }

    /// 下界放到 0（各 bound_kind 的最小 lower2 同样放到 0）：未测到的对的间隙可能任意小。
    fn clamp_lower_to_zero(&mut self) {
        self.lower2 = self.lower2.map(|_| 0);
        for k in self.kinds.iter_mut() {
            *k = k.map(|_| 0);
        }
    }

    /// 组装 nm 区间；bound_kind 取可能成为最小值的候选（lower2 ≤ 最终 upper2）中最弱者。
    pub(crate) fn finish(self, location: Point, evidence: Vec<Span>) -> Option<Length> {
        let best = self.best?;
        let (lower2, upper2) = (self.lower2?, self.upper2?);
        let rank = (0..3)
            .rev()
            .find(|&r| self.kinds[r].is_some_and(|l| l <= upper2))
            .unwrap_or(kind_rank(best.kind));
        let kind = KINDS_BY_RANK[rank];
        let value4 = best
            .floor2
            .checked_mul(2)?
            .checked_add(i128::from(!best.exact))?;
        let s4 = i128::from(SCALE_S).checked_mul(4)?;
        let interval = nm_interval_from_scaled(
            lower2.checked_mul(2)?,
            value4,
            upper2.checked_mul(2)?,
            s4,
            kind,
        )?;
        let d_nm = if kind == BoundKind::Empirical {
            D_EMP_NM
        } else {
            0
        };
        Some(Length::new(interval, d_nm, best.method, location, evidence))
    }

    /// 最小 lower2（audit 阈值模式用；upper2 为 UNBOUNDED2 时 finish 不可用）。
    pub(crate) fn lower2(&self) -> Option<i128> {
        self.lower2
    }
}

/// measure 的 data。
#[derive(Debug, Serialize)]
struct MeasureData {
    layers: Vec<LayerMeasure>,
    /// 未请求时省略；Blocked 为 null（钻孔格式 / 孔位 / 镀铜孔的 tool 直径 Blocked）。
    #[serde(skip_serializing_if = "Option::is_none")]
    annular_ring: Option<MeasureValue<AnnularRing>>,
    excluded: Excluded,
}

/// 一个铜层的测量结果：未请求的字段省略；被拒绝的字段为 null（Blocked）；不适用的字段为
/// `{"not_applicable": reason}`。
#[derive(Debug, Serialize)]
struct LayerMeasure {
    path: String,
    role: LayerRole,
    #[serde(skip_serializing_if = "Option::is_none")]
    copper_area: Option<MeasureValue<CopperArea>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_width: Option<MeasureValue<Length>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_spacing: Option<MeasureValue<Length>>,
}

impl LayerMeasure {
    /// 给已得出的数值加一条 uncertain 原因，数值不变。
    fn mark_uncertain(&mut self, reason: &'static str) {
        if let Some(MeasureValue::Known(area)) = &mut self.copper_area {
            area.uncertain = true;
            area.uncertain_reasons.push(reason);
        }
        for length in [&mut self.min_width, &mut self.min_spacing] {
            if let Some(MeasureValue::Known(length)) = length {
                length.uncertain = true;
                length.uncertain_reasons.push(reason);
            }
        }
    }
}

/// 不参与测量的对象计数。
#[derive(Debug, Default, Serialize)]
struct Excluded {
    /// 非圆光圈的 draw（min_width）。
    non_round_draws: u64,
    /// 槽孔（annular_ring）。
    slots: u64,
    /// 非镀铜孔（annular_ring）。
    nonplated_holes: u64,
}

/// 请求的测量项。
#[derive(Debug, Clone, Copy)]
struct Wants {
    area: bool,
    width: bool,
    spacing: bool,
    annular: bool,
}

impl Wants {
    fn new(only: &[MeasureKind]) -> Wants {
        let has = |k| only.is_empty() || only.contains(&k);
        Wants {
            area: has(MeasureKind::CopperArea),
            width: has(MeasureKind::MinWidth),
            spacing: has(MeasureKind::MinSpacing),
            annular: has(MeasureKind::AnnularRing),
        }
    }

    /// 层被拒绝出数时受影响的输出路径。
    fn layer_outputs(self, path: &str) -> Vec<String> {
        [
            (self.area, "copper_area"),
            (self.width, "min_width"),
            (self.spacing, "min_spacing"),
            (self.annular, "annular_ring"),
        ]
        .into_iter()
        .filter(|(wanted, _)| *wanted)
        .map(|(_, field)| format!("layer:{path}/{field}"))
        .collect()
    }
}

/// 一条命令内跨层累计的状态：measure 产生的诊断、不参与测量的计数、两个包级计数器与工作量上限。
struct Tally {
    produced: Vec<Diagnostic>,
    excluded: Excluded,
    /// 展开权重（单位：expand::shape_weight，上限 PACKAGE_WEIGHT_MAX，SEC-006）。
    expand_weight: WorkMeter,
    /// 合成 + 面积证书按实际结算的工作量（单位：tick，参考机预测 ns；上限
    /// limits.package_ticks_for(铜层数)）。
    work_ticks: WorkMeter,
    limits: Limits,
}

impl Tally {
    /// `layers`：本命令参与测量的铜层数（[`selected_layers`] 的个数）。
    fn new(limits: &Limits, layers: usize) -> Tally {
        let expand_weight = WorkMeter::new(PACKAGE_WEIGHT_MAX);
        let work_ticks = WorkMeter::new(limits.package_ticks_for(layers));
        Tally {
            produced: Vec::new(),
            excluded: Excluded::default(),
            expand_weight,
            work_ticks,
            limits: *limits,
        }
    }
}

/// measure 命令的结果。
type Measured = Result<CommandOutput, CommandError>;

/// `copperlens measure` / `pcb_measure`。
pub fn run(req: &MeasureRequest) -> Measured {
    run_with_limits(req, &Limits::DEFAULT)
}

/// [`run`]，工作量上限由调用方给出（测试与标定探针用；CLI / MCP 只走 [`run`]）。
pub fn run_with_limits(req: &MeasureRequest, limits: &budget::Limits) -> Measured {
    let LoadedBoard {
        board,
        mut diagnostics,
    } = load_board(&req.inputs, &req.overrides)?;
    let wants = Wants::new(&req.only);
    let selected = selected_layers(&board, req);
    let mut tally = Tally::new(limits, selected.len());
    let (layers, expanded) = measure_layers(selected, req, wants, &diagnostics, &mut tally);
    debug_assert!(wants.annular || retained_geometry_layers(&expanded) == 0);
    let Tally {
        mut produced,
        mut excluded,
        ..
    } = tally;

    let missing = copper_missing(&board);
    let annular_ring = wants.annular.then(|| {
        let copper: Vec<CopperLayer<'_>> = expanded
            .iter()
            .map(|(path, geometry)| CopperLayer {
                path,
                geometry: geometry
                    .as_ref()
                    .map(|(stream, items)| (*stream, items.as_slice())),
            })
            .collect();
        let outcome = annular::annular_ring(&board, &diagnostics, &copper, &mut produced);
        excluded.slots = outcome.slots;
        excluded.nonplated_holes = outcome.nonplated_holes;
        outcome
            .ring
            .filter(|_| missing.is_none())
            .map_or(MeasureValue::Blocked, MeasureValue::Known)
    });

    diagnostics.extend(produced);
    diagnostics.extend(missing.map(|d| {
        if wants.annular {
            d.blocking([annular::OUTPUT])
        } else {
            d
        }
    }));
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    let data = MeasureData {
        layers,
        annular_ring,
        excluded,
    };
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(FLATTEN_TOLERANCE_NM))
}

/// 各请求层（与 [`run`] 相同的 load / 展开路径与同一展开权重计数器）的分阶段成本估计，不早退、
/// 不合成。开发 / 标定用，不在 CLI / MCP 暴露。
pub fn estimate_layers(req: &MeasureRequest) -> Result<Vec<(String, LayerCost)>, CommandError> {
    let LoadedBoard { board, diagnostics } = load_board(&req.inputs, &req.overrides)?;
    let wants = Wants::new(&req.only);
    let mut expand_weight = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let mut out = Vec::new();
    for (layer, _) in selected_layers(&board, req) {
        let LayerContent::Gerber(doc) = &layer.content else {
            continue;
        };
        if reject(&layer.path, doc, &diagnostics).is_some() {
            continue;
        }
        let Some(stream) = doc.geometry.known() else {
            continue;
        };
        let expanded = expand::expand_layer_metered(
            &layer.path,
            stream,
            &ExpandBudget::DEFAULT,
            &mut expand_weight,
        );
        if let ResultValue::Known(items) = expanded.items {
            let cost = layer_cost(&items, wants.area, &Limits::UNBOUNDED);
            out.push((layer.path.clone(), cost));
        }
    }
    Ok(out)
}

/// 所选铜层：LayerRole 为 copper_*，按 --layer 过滤，path 字节序。
fn selected_layers<'b>(
    board: &'b BoardModel,
    req: &MeasureRequest,
) -> Vec<(&'b BoardLayer, LayerRole)> {
    let filter: BTreeSet<&str> = req.layer.iter().map(String::as_str).collect();
    let mut selected: Vec<(&BoardLayer, LayerRole)> = board
        .layers
        .iter()
        .filter_map(|layer| {
            let role = *layer.identity.role.known()?;
            let picked =
                role.is_copper() && (filter.is_empty() || filter.contains(layer.path.as_str()));
            picked.then_some((layer, role))
        })
        .collect();
    selected.sort_by(|a, b| a.0.path.as_bytes().cmp(b.0.path.as_bytes()));
    selected
}

/// 逐个测量所选铜层（[`selected_layers`]）；只在请求了 annular_ring 时保留各层的几何（否则该层的
/// 图元在测完后立即释放，SEC-006）。
fn measure_layers<'b>(
    selected: Vec<(&'b BoardLayer, LayerRole)>,
    req: &MeasureRequest,
    wants: Wants,
    upstream: &[Diagnostic],
    tally: &mut Tally,
) -> (Vec<LayerMeasure>, Vec<(&'b str, Geometry<'b>)>) {
    let mut layers = Vec::with_capacity(selected.len());
    let mut expanded = Vec::with_capacity(selected.len());
    for (layer, role) in selected {
        let fill = region_fill(&req.overrides, &layer.path);
        let (measure, geometry) = measure_layer(layer, role, fill, wants, upstream, tally);
        layers.push(measure);
        expanded.push((
            layer.path.as_str(),
            if wants.annular { geometry } else { None },
        ));
    }
    (layers, expanded)
}

/// 为 annular_ring 保留了几何（图元）的层数。
fn retained_geometry_layers(expanded: &[(&str, Geometry<'_>)]) -> usize {
    expanded.iter().filter(|(_, g)| g.is_some()).count()
}

/// 准入拒绝的字段推入 measure_work_budget_exceeded：两个字段因同一类原因被拒时合成一条（needed 取
/// 较大者），否则各一条。
fn push_refusals(
    path: &str,
    cost: &LayerCost,
    admission: budget::Admission,
    limits: &Limits,
    diags: &mut Vec<Diagnostic>,
) {
    let refused = |v: Verdict, field: &'static str| match v {
        Verdict::Refused(r) => Some((r, field)),
        Verdict::NotWanted | Verdict::Run => None,
    };
    let mut groups: Vec<(Refusal, Vec<&'static str>)> = Vec::new();
    for (r, field) in [
        refused(admission.area, "copper_area"),
        refused(admission.spacing, "min_spacing"),
    ]
    .into_iter()
    .flatten()
    {
        match groups
            .iter_mut()
            .find(|(g, _)| std::mem::discriminant(g) == std::mem::discriminant(&r))
        {
            Some((g, fields)) => {
                if needed(r) > needed(*g) {
                    *g = r;
                }
                fields.push(field);
            }
            None => groups.push((r, vec![field])),
        }
    }
    for (r, fields) in groups {
        let names = fields.join(" / ");
        let (needed, budget) = match r {
            Refusal::LayerTicks { needed } => (
                needed,
                format!("{} work ticks per layer", limits.layer_ticks),
            ),
            Refusal::LayerBytes { needed } => {
                (needed, format!("{} bytes per layer", limits.layer_bytes))
            }
            Refusal::Package { needed, remaining } => {
                (needed, format!("{remaining} left in this command"))
            }
        };
        let unit = match r {
            Refusal::LayerBytes { .. } => "bytes",
            Refusal::LayerTicks { .. } | Refusal::Package { .. } => "work ticks",
        };
        diags.push(
            Diagnostic::new(
                MeasureCode::WorkBudgetExceeded,
                format!(
                    "layer {path} needs about {needed} {unit} for {names} (edges {}, sweep fragments {}, crossings {}, certificate visits {}), over the measure work budget ({budget}); {names} not computed",
                    cost.edges,
                    cost.fragments,
                    cost.crossings,
                    cost.winding(),
                ),
            )
            .with_span(file_start(path))
            .blocking(fields.iter().map(|f| format!("layer:{path}/{f}"))),
        );
    }
}

fn needed(r: Refusal) -> u64 {
    match r {
        Refusal::LayerTicks { needed }
        | Refusal::LayerBytes { needed }
        | Refusal::Package { needed, .. } => needed,
    }
}

/// 该文件的 region_fill 覆盖（load_board 已校验取值）。
pub(crate) fn region_fill(overrides: &[FileOverride], path: &str) -> Option<RegionFill> {
    let value = overrides
        .iter()
        .find(|o| o.file == path && o.arg == "region_fill")?
        .value
        .as_str();
    [RegionFill::NonZero, RegionFill::EvenOdd, RegionFill::Skip]
        .into_iter()
        .find(|fill| fill.as_str() == value)
}

/// 可测量的层几何：图形流与展开后的图元（annular 找焊盘用）。
type Geometry<'a> = Option<(&'a GraphicsStream, Vec<Item>)>;

/// 一个铜层：先按拒绝规则判定，再展开、按请求计算各项。
fn measure_layer<'a>(
    layer: &'a BoardLayer,
    role: LayerRole,
    fill: Option<RegionFill>,
    wants: Wants,
    upstream: &[Diagnostic],
    tally: &mut Tally,
) -> (LayerMeasure, Geometry<'a>) {
    let Tally {
        produced: diags,
        excluded,
        expand_weight,
        work_ticks,
        limits,
    } = tally;
    let path = layer.path.as_str();
    let mut out = LayerMeasure {
        path: layer.path.clone(),
        role,
        copper_area: wants.area.then_some(MeasureValue::Blocked),
        min_width: wants.width.then_some(MeasureValue::Blocked),
        min_spacing: wants.spacing.then_some(MeasureValue::Blocked),
    };
    let outputs = wants.layer_outputs(path);
    let stream = match &layer.content {
        LayerContent::Gerber(doc) => {
            if let Some(d) = reject(path, doc, upstream) {
                diags.push(d.blocking(outputs));
                return (out, None);
            }
            match doc.geometry.known() {
                Some(stream) => stream,
                None => return (out, None),
            }
        }
        LayerContent::Drill(_) | LayerContent::Unparsed => {
            let d = Diagnostic::new(
                MeasureCode::LayerGeometryBlocked,
                format!("layer {path} has a copper role but no parsed Gerber geometry; it is not measured"),
            )
            .with_span(file_start(path));
            diags.push(d.blocking(outputs));
            return (out, None);
        }
    };
    let expanded =
        expand::expand_layer_metered(path, stream, &ExpandBudget::DEFAULT, expand_weight);
    diags.extend(expanded.diagnostics);
    let items = match expanded.items {
        ResultValue::Known(items) => items,
        ResultValue::Blocked(ids) => {
            let d = Diagnostic::new(
                MeasureCode::LayerGeometryBlocked,
                format!(
                    "the objects of layer {path} could not be expanded (see {}); it is not measured",
                    id_list(&ids)
                ),
            )
            .with_span(file_start(path));
            diags.push(d.blocking(outputs));
            return (out, None);
        }
    };

    if wants.width {
        let outcome = min_width(path, stream, &items, diags);
        excluded.non_round_draws += outcome.excluded_draws;
        out.min_width = Some(outcome.min_width);
    }
    let cost = (wants.area || wants.spacing).then(|| layer_cost(&items, wants.area, limits));
    let admission = match &cost {
        Some(cost) => {
            let admission = admit(cost, wants.area, wants.spacing, work_ticks, limits);
            push_refusals(path, cost, admission, limits, diags);
            admission
        }
        None => budget::Admission {
            area: Verdict::NotWanted,
            spacing: Verdict::NotWanted,
        },
    };
    let area_run = admission.area == Verdict::Run;
    let spacing_run = admission.spacing == Verdict::Run;
    let mut cert_stats = None;
    if area_run || spacing_run {
        let composed = compose_layer(
            &items,
            &ComposeOptions {
                layer_path: layer.path.clone(),
                region_fill: fill,
            },
        );
        let area_output = format!("layer:{path}/copper_area");
        let spacing_output = format!("layer:{path}/min_spacing");
        for mut d in composed.diagnostics {
            if !d.affected_outputs.is_empty() {
                if !area_run {
                    d.affected_outputs.retain(|o| *o != area_output);
                }
                if spacing_run {
                    d.affected_outputs.push(spacing_output.clone());
                }
            }
            diags.push(d);
        }
        if let ResultValue::Known(shapes) = &composed.shapes {
            let composition = Composition {
                shapes,
                sliver_plus: composed.sliver_plus,
                sliver_minus: composed.sliver_minus,
            };
            if area_run {
                // None 时 geom_area_overflow 或 measure_work_budget_exceeded 已阻断 copper_area
                let (area, _, stats) =
                    copper_area_with(path, &items, fill, composition, diags, limits.cert_work_max);
                cert_stats = stats;
                out.copper_area = Some(area.map_or(MeasureValue::Blocked, MeasureValue::Known));
            }
            if spacing_run {
                let input = SpacingInput {
                    layer_path: path,
                    items: &items,
                    region_fill: fill,
                    shapes,
                };
                out.min_spacing = Some(min_spacing(&input, diags));
            }
        }
    }
    if let Some(cost) = &cost {
        // 包级按实际结算：compose 的 shapes 为 Blocked 时仍计合成、不计证书
        budget::settle(
            cost,
            area_run || spacing_run,
            cert_stats.as_ref(),
            work_ticks,
        );
    }
    if is_mixed_copper_film(layer) {
        out.mark_uncertain(NON_COPPER_CONTENT_ON_FILM);
    }
    (out, Some((stream, items)))
}

/// 拒绝规则 1–3 中适用于 GerberDoc 本身的部分（展开阻断另行判定）；返回尚未登记 affected_outputs
/// 的诊断。
pub(crate) fn reject(path: &str, doc: &GerberDoc, upstream: &[Diagnostic]) -> Option<Diagnostic> {
    if let ResultValue::Blocked(ids) = &doc.image_polarity {
        let mut d = Diagnostic::new(
            MeasureCode::ImagePolarityNegative,
            format!(
                "layer {path} declares a negative image polarity (see {}); copper measurements need image_polarity to be confirmed",
                id_list(ids)
            ),
        );
        match upstream.iter().find(|u| ids.contains(&u.id)) {
            Some(source) => {
                d.spans = source.spans.clone();
                d.candidates = source.candidates.clone();
                d.resolve_with = source.resolve_with.clone();
            }
            None => d = d.with_span(file_start(path)),
        }
        return Some(d);
    }
    let negative_image = doc.image_polarity.known() == Some(&ImagePolarity::Negative);
    if negative_image || doc.file_polarity == Some(FilePolarity::Negative) {
        let why = if negative_image {
            "image polarity negative"
        } else {
            "TF.FilePolarity,Negative"
        };
        return Some(
            Diagnostic::new(
                MeasureCode::NegativeLayerUnsupported,
                format!("layer {path} is a negative copper layer ({why}); measuring negative copper layers is not supported"),
            )
            .with_span(file_start(path)),
        );
    }
    if let ResultValue::Blocked(ids) = &doc.geometry {
        return Some(
            Diagnostic::new(
                MeasureCode::LayerGeometryBlocked,
                format!(
                    "the geometry of layer {path} is blocked (see {}); it is not measured",
                    id_list(ids)
                ),
            )
            .with_span(file_start(path)),
        );
    }
    None
}

pub(crate) fn id_list(ids: &[DiagId]) -> String {
    let names: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use copperlens_spec::request::{MeasureKind, MeasureRequest};

    use super::budget::Limits;
    use super::{
        measure_layers, retained_geometry_layers, selected_layers, MeasureValue, NotApplicable,
        Tally, Wants,
    };
    use crate::load::load_board;

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, text).expect("write test file");
        path
    }

    fn copper(layer: &str, side: &str, body: &str) -> String {
        format!("%TF.FileFunction,Copper,{layer},{side}*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.6*%\nD10*\n{body}M02*\n")
    }

    /// 2 个铜层 + 1 个 Excellon 的包上，run() 为 annular_ring 保留几何的层数。
    fn retained_layers(only: &[MeasureKind]) -> usize {
        let dir = tempfile::tempdir().expect("temp dir");
        let drill = "M48\n;FORMAT={-:-/ absolute / metric / decimal}\n; #@! TF.FileFunction,Plated,1,2,PTH\nFMAT,2\nMETRIC\nT01C0.3\n%\nG90\nG05\nT01\nX1.0Y1.0\nM30\n";
        let inputs = vec![
            write(
                dir.path(),
                "top.gbr",
                &copper("L1", "Top", "X1000000Y1000000D03*\n"),
            ),
            write(
                dir.path(),
                "bot.gbr",
                &copper("L2", "Bot", "X1000000Y1000000D03*\n"),
            ),
            write(dir.path(), "pth.drl", drill),
        ];
        let req = MeasureRequest {
            inputs,
            overrides: Vec::new(),
            only: only.to_vec(),
            layer: Vec::new(),
        };
        let loaded = load_board(&req.inputs, &req.overrides).expect("loads");
        let selected = selected_layers(&loaded.board, &req);
        let mut tally = Tally::new(&Limits::UNBOUNDED, selected.len());
        let wants = Wants::new(&req.only);
        let (layers, expanded) =
            measure_layers(selected, &req, wants, &loaded.diagnostics, &mut tally);
        assert_eq!(layers.len(), 2);
        retained_geometry_layers(&expanded)
    }

    #[test]
    fn unrequested_annular_retains_no_layer_items() {
        assert_eq!(retained_layers(&[MeasureKind::CopperArea]), 0);
        assert_eq!(retained_layers(&MeasureKind::ALL), 2);
    }

    #[test]
    fn measure_value_serializes_three_states() {
        let text = |v: &MeasureValue<u8>| serde_json::to_string(v).expect("serializes");
        assert_eq!(text(&MeasureValue::Known(1)), "1");
        assert_eq!(
            text(&MeasureValue::NotApplicable(
                NotApplicable::FewerThanTwoIslands
            )),
            r#"{"not_applicable":"fewer_than_two_islands"}"#
        );
        assert_eq!(text(&MeasureValue::Blocked), "null");
    }
}
