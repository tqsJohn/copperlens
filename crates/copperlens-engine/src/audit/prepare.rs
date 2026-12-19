//! audit prepared package：按检查需要选层、合成与计费。所有者：TASK-006
//!
//! 选层：铜层为已识别角色 copper_*，阻焊层为 soldermask_top / soldermask_bottom，丝印层为
//! legend_top / legend_bottom；--layer 非空时三类都按 path 过滤，每类按 path 字节序。板框层（角色
//! profile 的 Gerber 层，不展开）与全部 Excellon 不受 --layer 过滤。
//!
//! 一层需要合成 ⇔ 本次请求的检查中有依赖它的输出（[`layer_output`]）：铜层对应 copper_spacing /
//! hole_to_copper / copper_to_edge / acid_trap；阻焊层对应本层的 mask_bridge 与同面各丝印层的
//! silk_over_pad；丝印层对应本层的 silk_over_pad。不需要的层为 [`LayerGeometry::Skipped`]，不计入
//! [`AuditBudget`] 的层数。
//!
//! 计费顺序固定：[`AuditBudget::new`] → 逐铜层（与 `measure --only min_spacing` 的线距分支逐步一致：
//! reject → 展开 → layer_cost(线距口径) → 准入 → compose → 结算）→ 结束铜层阶段 → 逐阻焊层（先极性
//! 闸门，再同样展开 / 准入 / 合成 / 结算）→ 逐丝印层。任何一步失败该层为 [`LayerGeometry::Blocked`]，
//! 且恰有诊断以依赖该层的全部 audit 输出为 affected_outputs：reject 与闸门诊断、
//! audit_layer_geometry_blocked（没有 Gerber 几何或展开被阻断）、measure_work_budget_exceeded
//! （[`budget_exceeded`]）、compose 的阻断诊断（affected_outputs 替换为该层的 audit 输出）。

use std::collections::BTreeSet;

use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, RegionFill};
use copperlens_geom::expand::{self, ExpandBudget, Item};
use copperlens_geom::polygon::ScaledShape;
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::diag::{AuditCode, Diagnostic};
use copperlens_model::drill::DrillDoc;
use copperlens_model::graphics::{GerberDoc, GraphicsStream};
use copperlens_model::layer::{LayerRole, LayerSide};
use copperlens_model::result::ResultValue;
use copperlens_spec::request::{AuditCheck, AuditParams};

use super::budget::{budget_exceeded, AuditBudget};
use crate::load::LoadedBoard;
use crate::measure::area::file_start;
use crate::measure::budget::{layer_cost, Limits};
use crate::measure::{id_list, region_fill, reject};

/// 依赖铜层几何的检查。
const COPPER_CHECKS: [AuditCheck; 4] = [
    AuditCheck::CopperSpacing,
    AuditCheck::HoleToCopper,
    AuditCheck::CopperToEdge,
    AuditCheck::AcidTrap,
];

/// 检查运行所需的全部层与几何。
#[derive(Debug)]
pub struct PreparedPackage<'b> {
    pub board: &'b BoardModel,
    /// load_board 的诊断（检查引用上游诊断 id 时用）。
    pub upstream: &'b [Diagnostic],
    pub checks: Vec<AuditCheck>,
    pub copper: Vec<PreparedLayer<'b>>,
    pub masks: Vec<PreparedLayer<'b>>,
    pub legends: Vec<PreparedLayer<'b>>,
    /// 角色 profile 的 Gerber 层（不展开、不合成），path 字节序。
    pub profiles: Vec<&'b BoardLayer>,
    /// 全部 Excellon 层，path 字节序。
    pub drills: Vec<(&'b str, &'b DrillDoc)>,
}

/// 一个已选的层。
#[derive(Debug)]
pub struct PreparedLayer<'b> {
    pub layer: &'b BoardLayer,
    pub path: &'b str,
    pub role: LayerRole,
    pub side: Option<LayerSide>,
    pub region_fill: Option<RegionFill>,
    pub geometry: LayerGeometry<'b>,
    /// 本层结算的合成 tick（未合成为 0）。
    pub compose_ticks: u64,
    /// 已展开但几何不是 Ready（展开被阻断、准入拒绝或合成被阻断）时保留的展开结果；只在本模块内
    /// 写入。
    pub spare: Option<ResultValue<Vec<Item>>>,
}

impl PreparedLayer<'_> {
    /// 本层已展开（已计入包级展开 meter）的图元：Ready 时为其 items，否则为 spare；未展开为 None。
    pub fn into_expanded(self) -> Option<ResultValue<Vec<Item>>> {
        match self.geometry {
            LayerGeometry::Ready { items, .. } => Some(ResultValue::Known(items)),
            LayerGeometry::Blocked | LayerGeometry::Skipped => self.spare,
        }
    }
}

/// 层几何。
#[derive(Debug)]
pub enum LayerGeometry<'b> {
    /// 展开后的图元与合成后的形状。
    Ready {
        stream: &'b GraphicsStream,
        items: Vec<Item>,
        shapes: Vec<ScaledShape>,
    },
    /// 已有诊断阻断依赖该层的全部输出；检查对该 scope 直接给 Blocked，不再出诊断。
    Blocked,
    /// 本次请求的检查不需要该层。
    Skipped,
}

/// 阻焊 / 丝印层的极性闸门：返回 Some 时该层不合成、不计费，诊断由 prepare 补上 affected_outputs。
#[derive(Debug, Clone, Copy)]
pub struct Gates {
    pub mask: fn(&str, &GerberDoc, &[Diagnostic]) -> Option<Diagnostic>,
    pub legend: fn(&str, &GerberDoc, &[Diagnostic]) -> Option<Diagnostic>,
}

impl Gates {
    pub const DEFAULT: Gates = Gates {
        mask: super::mask_gate::mask_gate,
        legend: super::legend_gate::legend_gate,
    };
}

impl<'b> PreparedPackage<'b> {
    /// side 面上的阻焊层（path 字节序）。
    pub fn masks_on(&self, side: LayerSide) -> Vec<&PreparedLayer<'b>> {
        on_side(&self.masks, side)
    }

    /// side 面上的丝印层（path 字节序）。
    pub fn legends_on(&self, side: LayerSide) -> Vec<&PreparedLayer<'b>> {
        on_side(&self.legends, side)
    }
}

fn on_side<'a, 'b>(layers: &'a [PreparedLayer<'b>], side: LayerSide) -> Vec<&'a PreparedLayer<'b>> {
    layers.iter().filter(|l| l.side == Some(side)).collect()
}

/// 层级 audit 输出 id：`layer:<path>/audit/<check>`。
pub fn layer_output(path: &str, check: AuditCheck) -> String {
    format!("layer:{path}/audit/{}", check.as_str())
}

/// 板级 audit 输出 id：`board:board/audit/<check>`。
pub fn board_output(check: AuditCheck) -> String {
    format!("board:board/audit/{}", check.as_str())
}

/// 用 [`Gates::DEFAULT`] 的 [`prepare_with_gates`]。
pub fn prepare<'b>(
    loaded: &'b LoadedBoard,
    params: &AuditParams,
    limits: &Limits,
    diags: &mut Vec<Diagnostic>,
) -> (PreparedPackage<'b>, AuditBudget) {
    prepare_with_gates(loaded, params, limits, &Gates::DEFAULT, diags)
}

/// 选层并按固定顺序合成、计费（见模块文档）；prepare 产生的诊断推入 diags。
pub fn prepare_with_gates<'b>(
    loaded: &'b LoadedBoard,
    params: &AuditParams,
    limits: &Limits,
    gates: &Gates,
    diags: &mut Vec<Diagnostic>,
) -> (PreparedPackage<'b>, AuditBudget) {
    let board = &loaded.board;
    let upstream = loaded.diagnostics.as_slice();
    let checks = params.checks.clone();
    let wants = |c: AuditCheck| checks.contains(&c);
    let filter: BTreeSet<&str> = params.layer.iter().map(String::as_str).collect();
    let copper = select(board, &filter, LayerRole::is_copper);
    let masks = select(board, &filter, |r| {
        matches!(r, LayerRole::SoldermaskTop | LayerRole::SoldermaskBottom)
    });
    let legends = select(board, &filter, |r| {
        matches!(r, LayerRole::LegendTop | LayerRole::LegendBottom)
    });

    let copper_outputs = |path: &str| -> Vec<String> {
        COPPER_CHECKS
            .into_iter()
            .filter(|c| wants(*c))
            .map(|c| layer_output(path, c))
            .collect()
    };
    let legend_outputs = |path: &str| -> Vec<String> {
        if wants(AuditCheck::SilkOverPad) {
            vec![layer_output(path, AuditCheck::SilkOverPad)]
        } else {
            Vec::new()
        }
    };
    let mask_outputs = |path: &str, side: Option<LayerSide>| -> Vec<String> {
        let mut out = Vec::new();
        if wants(AuditCheck::MaskBridge) {
            out.push(layer_output(path, AuditCheck::MaskBridge));
        }
        for (legend, role) in &legends {
            if side.is_some() && role.side() == side {
                out.extend(legend_outputs(&legend.path));
            }
        }
        out
    };

    let copper: Vec<Pending<'b>> = copper
        .into_iter()
        .map(|(layer, role)| Pending::new(layer, role, copper_outputs(&layer.path), params))
        .collect();
    let masks: Vec<Pending<'b>> = masks
        .into_iter()
        .map(|(layer, role)| {
            let outputs = mask_outputs(&layer.path, role.side());
            Pending::new(layer, role, outputs, params)
        })
        .collect();
    let legends: Vec<Pending<'b>> = legends
        .into_iter()
        .map(|(layer, role)| Pending::new(layer, role, legend_outputs(&layer.path), params))
        .collect();

    let needed = |layers: &[Pending<'_>]| layers.iter().filter(|p| p.needed()).count();
    let n_cu = needed(&copper);
    let n_aux = needed(&masks) + needed(&legends);
    let mut budget = AuditBudget::new(limits, n_cu, n_aux);

    let mut prepare_stage = |layers: Vec<Pending<'b>>, stage: Stage, budget: &mut AuditBudget| {
        layers
            .into_iter()
            .map(|p| p.prepare(stage, upstream, budget, diags))
            .collect::<Vec<_>>()
    };
    let copper = prepare_stage(copper, Stage::Copper, &mut budget);
    budget.end_copper_stage();
    let masks = prepare_stage(masks, Stage::Aux(gates.mask), &mut budget);
    let legends = prepare_stage(legends, Stage::Aux(gates.legend), &mut budget);

    let mut profiles: Vec<&BoardLayer> = board
        .layers
        .iter()
        .filter(|l| {
            l.identity.role.known() == Some(&LayerRole::Profile)
                && matches!(l.content, LayerContent::Gerber(_))
        })
        .collect();
    profiles.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    let mut drills: Vec<(&str, &DrillDoc)> = board
        .layers
        .iter()
        .filter_map(|l| match &l.content {
            LayerContent::Drill(doc) => Some((l.path.as_str(), doc)),
            LayerContent::Gerber(_) | LayerContent::Unparsed => None,
        })
        .collect();
    drills.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));

    let package = PreparedPackage {
        board,
        upstream,
        checks,
        copper,
        masks,
        legends,
        profiles,
        drills,
    };
    (package, budget)
}

/// 已识别角色满足 pick、通过 --layer 过滤的层，path 字节序。
fn select<'b>(
    board: &'b BoardModel,
    filter: &BTreeSet<&str>,
    pick: impl Fn(LayerRole) -> bool,
) -> Vec<(&'b BoardLayer, LayerRole)> {
    let mut selected: Vec<(&BoardLayer, LayerRole)> = board
        .layers
        .iter()
        .filter_map(|layer| {
            let role = *layer.identity.role.known()?;
            let picked = pick(role) && (filter.is_empty() || filter.contains(layer.path.as_str()));
            picked.then_some((layer, role))
        })
        .collect();
    selected.sort_by(|a, b| a.0.path.as_bytes().cmp(b.0.path.as_bytes()));
    selected
}

/// 合成阶段：铜层先按 measure 的拒绝规则判定；阻焊 / 丝印层先过极性闸门。
#[derive(Clone, Copy)]
enum Stage {
    Copper,
    Aux(fn(&str, &GerberDoc, &[Diagnostic]) -> Option<Diagnostic>),
}

/// 已选、尚未合成的层与依赖它的 audit 输出。
struct Pending<'b> {
    layer: &'b BoardLayer,
    role: LayerRole,
    region_fill: Option<RegionFill>,
    outputs: Vec<String>,
}

impl<'b> Pending<'b> {
    fn new(
        layer: &'b BoardLayer,
        role: LayerRole,
        outputs: Vec<String>,
        params: &AuditParams,
    ) -> Pending<'b> {
        Pending {
            layer,
            role,
            region_fill: region_fill(&params.overrides, &layer.path),
            outputs,
        }
    }

    fn needed(&self) -> bool {
        !self.outputs.is_empty()
    }

    fn prepare(
        self,
        stage: Stage,
        upstream: &[Diagnostic],
        budget: &mut AuditBudget,
        diags: &mut Vec<Diagnostic>,
    ) -> PreparedLayer<'b> {
        let mut out = PreparedLayer {
            layer: self.layer,
            path: self.layer.path.as_str(),
            role: self.role,
            side: self.role.side(),
            region_fill: self.region_fill,
            geometry: LayerGeometry::Skipped,
            compose_ticks: 0,
            spare: None,
        };
        if self.needed() {
            (out.geometry, out.compose_ticks, out.spare) =
                self.compose(stage, upstream, budget, diags);
        }
        out
    }

    /// 展开、准入、合成、结算；返回几何、本层结算的合成 tick，以及已展开但几何不是 Ready 时的展开
    /// 结果（见 [`PreparedLayer::spare`]）。失败时为 Blocked（阻断诊断已推入）；准入通过但 compose 的
    /// shapes 被阻断时同样结算合成 tick（与 measure 一致）。
    fn compose(
        self,
        stage: Stage,
        upstream: &[Diagnostic],
        budget: &mut AuditBudget,
        diags: &mut Vec<Diagnostic>,
    ) -> (LayerGeometry<'b>, u64, Option<ResultValue<Vec<Item>>>) {
        let layer = self.layer;
        let path = layer.path.as_str();
        let outputs = self.outputs;
        let doc = match &layer.content {
            LayerContent::Gerber(doc) => doc,
            LayerContent::Drill(_) | LayerContent::Unparsed => {
                let d = Diagnostic::new(
                    AuditCode::LayerGeometryBlocked,
                    format!(
                        "layer {path} has a {} role but no parsed Gerber geometry; it is not audited",
                        self.role.as_str()
                    ),
                )
                .with_span(file_start(path));
                diags.push(d.blocking(outputs));
                return (LayerGeometry::Blocked, 0, None);
            }
        };
        let refused = match stage {
            Stage::Copper => reject(path, doc, upstream),
            Stage::Aux(gate) => gate(path, doc, upstream),
        };
        if let Some(d) = refused {
            diags.push(d.blocking(outputs));
            return (LayerGeometry::Blocked, 0, None);
        }
        let stream = match &doc.geometry {
            ResultValue::Known(stream) => stream,
            ResultValue::Blocked(ids) => {
                let d = Diagnostic::new(
                    AuditCode::LayerGeometryBlocked,
                    format!(
                        "the geometry of layer {path} is blocked (see {}); it is not audited",
                        id_list(ids)
                    ),
                )
                .with_span(file_start(path));
                diags.push(d.blocking(outputs));
                return (LayerGeometry::Blocked, 0, None);
            }
        };
        let expanded = expand::expand_layer_metered(
            path,
            stream,
            &ExpandBudget::DEFAULT,
            budget.expand_meter(),
        );
        diags.extend(expanded.diagnostics);
        let items = match expanded.items {
            ResultValue::Known(items) => items,
            ResultValue::Blocked(ids) => {
                let d = Diagnostic::new(
                    AuditCode::LayerGeometryBlocked,
                    format!(
                        "the objects of layer {path} could not be expanded (see {}); it is not audited",
                        id_list(&ids)
                    ),
                )
                .with_span(file_start(path));
                diags.push(d.blocking(outputs));
                return (LayerGeometry::Blocked, 0, Some(ResultValue::Blocked(ids)));
            }
        };
        let cost = layer_cost(&items, false, budget.limits());
        if let Err(r) = budget.admit_compose(&cost) {
            budget.settle_compose(&cost, false);
            let limits = *budget.limits();
            diags.push(budget_exceeded(
                Some(path),
                "composition",
                r,
                &limits,
                outputs,
            ));
            return (LayerGeometry::Blocked, 0, Some(ResultValue::Known(items)));
        }
        let composed = compose_layer(
            &items,
            &ComposeOptions {
                layer_path: layer.path.clone(),
                region_fill: self.region_fill,
            },
        );
        let ticks = budget.settle_compose(&cost, true);
        for mut d in composed.diagnostics {
            if !d.affected_outputs.is_empty() {
                d.affected_outputs.clone_from(&outputs);
            }
            diags.push(d);
        }
        match composed.shapes {
            ResultValue::Known(shapes) => (
                LayerGeometry::Ready {
                    stream,
                    items,
                    shapes,
                },
                ticks,
                None,
            ),
            ResultValue::Blocked(_) => (
                LayerGeometry::Blocked,
                ticks,
                Some(ResultValue::Known(items)),
            ),
        }
    }
}
