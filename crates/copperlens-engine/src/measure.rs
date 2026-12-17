//! measure。所有者：TASK-016
//!
//! [`run`]：load_board 之后，对每个铜层（LayerRole 为 copper_*，按 --layer 过滤，path 字节序）按
//! --only 计算 copper_area（[`area`]）、min_width（[`width`]）、min_spacing（[`spacing`]），全板计算
//! annular_ring（[`annular`]）。长度类结果统一为 [`Length`]：区间先在 2 倍缩放单位上求出，再一次
//! 定向舍入到 nm——lower 向下、upper 向上，value 用 4 倍单位表示（近似值 X 的 2 倍为
//! 2·⌊X⌋ + [X 非整数]，严格落在 (2⌊X⌋, 2⌊X⌋ + 2) 内，不会跨过 round-half-even 的分界），
//! 所以无理数距离的 value 也精确。uncertain 按 D5-4 判定（[`uncertain`]）。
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
//!    与 min_spacing 都登记在它的 affected_outputs 中。
//!
//! 层被拒绝时 annular_ring 中该层的 min 同样为 null（同一条诊断登记 `layer:<path>/annular_ring`）。

pub mod area;
pub mod certificate;
pub mod config;

mod annular;
mod spacing;
mod uncertain;
mod width;

use std::collections::BTreeSet;

use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, RegionFill};
use copperlens_geom::expand::{expand_layer, ExpandBudget, Item};
use copperlens_geom::flatten::FLATTEN_TOLERANCE_NM;
use copperlens_geom::polygon::SCALE_S;
use copperlens_model::board::{BoardLayer, LayerContent};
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

use crate::load::{load_board, LoadedBoard};

use self::annular::{AnnularRing, CopperLayer};
use self::area::{copper_area, file_start, Composition, CopperArea};
use self::config::D_EMP_NM;
use self::spacing::{min_spacing, SpacingInput};
use self::uncertain::judge_length;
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
struct Candidate {
    floor2: i128,
    exact: bool,
    lower2: i128,
    upper2: i128,
    kind: BoundKind,
    method: &'static str,
    /// 平局键（value 相同时取较小者）。
    key: [u64; 6],
    /// 调用方用来找回位置与证据的下标。
    pair: (usize, usize),
}

/// 多个候选的最小值：lower / upper 分别取最小；value 取近似值最小的候选（平局按 key）。
#[derive(Debug, Default)]
struct MinTracker {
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
    fn push(&mut self, c: Candidate) {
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

    fn upper2(&self) -> Option<i128> {
        self.upper2
    }

    fn best(&self) -> Option<&Candidate> {
        self.best.as_ref()
    }

    /// 组装 nm 区间；bound_kind 取可能成为最小值的候选（lower2 ≤ 最终 upper2）中最弱者。
    fn finish(self, location: Point, evidence: Vec<Span>) -> Option<Length> {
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

/// `copperlens measure` / `pcb_measure`。
pub fn run(req: &MeasureRequest) -> Result<CommandOutput, CommandError> {
    let LoadedBoard {
        board,
        mut diagnostics,
    } = load_board(&req.inputs, &req.overrides)?;
    let wants = Wants::new(&req.only);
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

    let mut produced = Vec::new();
    let mut excluded = Excluded::default();
    let mut layers = Vec::with_capacity(selected.len());
    let mut expanded = Vec::with_capacity(selected.len());
    for (layer, role) in selected {
        let fill = region_fill(&req.overrides, &layer.path);
        let (measure, geometry) = measure_layer(
            layer,
            role,
            fill,
            wants,
            &diagnostics,
            &mut produced,
            &mut excluded,
        );
        layers.push(measure);
        expanded.push((layer.path.as_str(), geometry));
    }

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
            .map_or(MeasureValue::Blocked, MeasureValue::Known)
    });

    diagnostics.extend(produced);
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    let data = MeasureData {
        layers,
        annular_ring,
        excluded,
    };
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(FLATTEN_TOLERANCE_NM))
}

/// 该文件的 region_fill 覆盖（load_board 已校验取值）。
fn region_fill(overrides: &[FileOverride], path: &str) -> Option<RegionFill> {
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
    diags: &mut Vec<Diagnostic>,
    excluded: &mut Excluded,
) -> (LayerMeasure, Geometry<'a>) {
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
    let expanded = expand_layer(path, stream, &ExpandBudget::DEFAULT);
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
    if wants.area || wants.spacing {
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
                if !wants.area {
                    d.affected_outputs.retain(|o| *o != area_output);
                }
                if wants.spacing {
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
            if wants.area {
                // None 时 geom_area_overflow 已阻断 copper_area
                let area = copper_area(path, &items, fill, composition, diags);
                out.copper_area = Some(area.map_or(MeasureValue::Blocked, MeasureValue::Known));
            }
            if wants.spacing {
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
    (out, Some((stream, items)))
}

/// 拒绝规则 1–3 中适用于 GerberDoc 本身的部分（展开阻断另行判定）；返回尚未登记 affected_outputs
/// 的诊断。
fn reject(path: &str, doc: &GerberDoc, upstream: &[Diagnostic]) -> Option<Diagnostic> {
    if let ResultValue::Blocked(ids) = &doc.image_polarity {
        let mut d = Diagnostic::new(
            MeasureCode::ImagePolarityNegative,
            format!(
                "layer {path} declares a negative image polarity (%IPNEG*%, see {}); copper measurements need image_polarity to be confirmed",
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

fn id_list(ids: &[DiagId]) -> String {
    let names: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::{MeasureValue, NotApplicable};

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
