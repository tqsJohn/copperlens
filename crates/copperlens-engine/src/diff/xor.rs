//! 铜层 XOR（UD-01 真值层）：一对铜层两侧铜几何的对称差面积区间与变化区域包围盒；XOR 阶段另计
//! 预算，在分配前计费。所有者：TASK-008
//!
//! [`layer_xor`] 的顺序（每一步失败都使 xor 为 Blocked（null），诊断的 affected_outputs 为
//! `layer:<new path>/xor`，path 带侧前缀）：
//!
//! 1. 拒绝：任一侧（先 old 后 new）image_polarity Blocked 或 Negative、TF.FilePolarity 为 Negative、
//!    geometry Blocked、图元未展开 → diff_xor_layer_blocked（span 为该侧文件开头，message 引用该侧
//!    已映射的 Blocked id）；
//! 2. 相同图元：两侧 region_fill 相同、条数相同，且逐项极性相等、新图元形状按 −align 平移后与旧
//!    图元形状几何相同（平移溢出视为不同；只比较几何字段，不比较 region 轮廓的源位置与 Group 的
//!    GroupKey，见 [`same_shape`]）→ 两侧真实图像相同，XOR 精确为 0：[0, 0, 0]、bound_kind proven、
//!    method "identical_items"、bbox_nm null；
//! 3. 准入（分配前）：两侧各按 measure 的合成成本模型（`budget::layer_cost`，不含证书）做单层准入
//!    （`budget::admit` 的线距口径：只看合成项，计数器耗尽时按包级拒绝）；新侧图元按 −align 平移
//!    （溢出 → arithmetic_overflow）；差分阶段预测 diff_ticks = 2 × 合并图元（旧 ++ 平移后的新）的
//!    合成 tick（保守：两次 Difference 的输入都不多于合并图元的合成输入），超过单层 tick 上限或估计
//!    早退 → measure_work_budget_exceeded；
//! 4. 合成：两侧各 `compose_layer`（layer_path 带侧前缀，新侧用平移后的图元）；compose 的阻断诊断
//!    改登记到 xor 输出；两侧各按实际结算一次（`budget::settle`）；任一侧 shapes Blocked → Blocked；
//! 5. 差分计费：计数器已耗尽 → measure_work_budget_exceeded（包级）；否则先计入 diff_ticks（计到
//!    剩余为止）再调用布尔引擎；
//! 6. D1 = A′ ∖ B′、D2 = B′ ∖ A′（预检后 NonZero Difference）；预检或布尔引擎失败 →
//!    diff_xor_layer_blocked；
//! 7. 区间（见下）；溢出 → geom_area_overflow；uncertain 由 [`judge_xor`] 判定（区间跨 0）。变化
//!    包围盒任一坐标超出 ±JSON_SAFE_INT_MAX（`checked_json_int`）时只把 bbox_nm 置 null 并发
//!    json_integer_out_of_range（span 为新侧文件开头，affected_outputs 为 `layer:<new path>/xor/bbox_nm`），
//!    xor 仍为 Known，面积区间与 uncertain 不受影响（见下 bbox_nm 段）。
//!
//! 误差界（单位 (1/S nm)²，d = D_EMP_NM；差分不跑证书，bound_kind = empirical）：
//!
//! - A、B 为两侧真实铜图像，A′、B′ 为 compose 结果。compose 的 D5-2 论证给出
//!   真实 ∖ 计算 ⊆ ∪(D ∖ D′)、计算 ∖ 真实 ⊆ ∪(C ∖ C′)，sliver 分别为两者的面积上界；合成阶段的
//!   布尔取整把每条结果边移动不超过 d，扫过的面积不超过 P(A′)·d（measure::area 的取整位移界）。
//!   所以 μ(A Δ A′) ≤ sliver_plus_A + sliver_minus_A + P(A′)·d，B 同理；
//! - D′ᵢ 为布尔引擎算出的 Dᵢ（A′ ∖ B′ 或 B′ ∖ A′ 的精确结果），同理 μ(Dᵢ Δ D′ᵢ) ≤ P(D′ᵢ)·d；
//! - A′ Δ B′ = (A′ ∖ B′) ⊔ (B′ ∖ A′)，μ(A′ Δ B′) = μ(D₁) + μ(D₂)；对称差是测度上的度量，由三角不等式
//!   |μ(A Δ B) − μ(A′ Δ B′)| ≤ μ(A Δ A′) + μ(B Δ B′)，再加上 |μ(Dᵢ) − μ(D′ᵢ)| ≤ μ(Dᵢ Δ D′ᵢ)：
//!   |μ(A Δ B) − (μ(D′₁) + μ(D′₂))| ≤ Σ sliver + d·(P(A′) + P(B′) + P(D′₁) + P(D′₂))；
//! - 两倍面积：X2 = area2(D′₁) + area2(D′₂)，E2 = 2·Σ sliver + 2·S·d·ΣP（P 为 perimeter_ceil），
//!   lower2 = max(0, X2 − E2)、upper2 = X2 + E2；量化分母 Q = 2·S²·10^6：lower 向下、value
//!   round-half-even、upper 向上，各只舍入一次，经 AreaMm2 输出；
//! - 两侧 region_fill 相同、图元序列（平移 −align 后）逐项相同时，两侧真实图像是同一个集合，XOR
//!   精确为 0（proven），不经布尔引擎。
//!
//! bbox_nm 为 D′₁ ∪ D′₂ 全部顶点的包围盒（min 向下、max 向上除以 S）；两者都为空时为 null。新侧
//! 坐标减去 align 后包围盒可达 ±(2^53 + 板尺寸)，任一坐标超出 JSON 安全整数界时 bbox_nm 为 null
//! 并发 json_integer_out_of_range（阻断 `<xor 输出>/bbox_nm`，层对 blocked_by 引用它）；平移不改变
//! 面积，面积区间照常输出。align 的参数上界不改（DD-COR6：parse_align 仍接受 |v| ≤ 2^53 − 1，
//! CommandSpec 不变），越界在输出前以明确诊断处理，不落入 internal。
//!
//! 预算（UD-12，见 [`crate::diff`] 模块文档）：XOR 用独立的 tick 计数器 [`xor_meter`]，与两侧的包级
//! 展开计数器分开；预算常量不改，超限不降级。
//!
//! 本模块使用的可见性（TASK-008 提升，使用方为本模块）：`copperlens_geom::expand::Shape::translated`
//! （pub，新侧按 −align 平移）、`copperlens_geom::boolean::shape_contours`（pub，合成结果展平为布尔
//! 输入）、`crate::measure::uncertain`（pub(crate)，INTERVAL_SPANS_ZERO）、`crate::load::BBoxJson`
//! （pub，[`LayerXor::bbox_nm`] 的类型）。

use copperlens_geom::area::{area2_checked, perimeter_ceil};
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, Composed, RegionFill};
use copperlens_geom::boolean::{overlay_checked, shape_contours, BoolOp, Fill};
use copperlens_geom::expand::{Item, Shape, WorkMeter};
use copperlens_geom::polygon::{ScaledPoint, ScaledShape, SCALE_S};
use copperlens_geom::precheck::CheckedEngineInput;
use copperlens_model::board::{BoardLayer, LayerContent};
use copperlens_model::diag::{
    CommonCode, DiagCode, DiagId, Diagnostic, DiffCode, GeomCode, MeasureCode,
};
use copperlens_model::graphics::{Arc, Contour, FilePolarity, ImagePolarity, Segment};
use copperlens_model::interval::{BoundKind, Interval};
use copperlens_model::json::{checked_json_int, AreaMm2, JSON_SAFE_INT_MAX};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::{div_ceil, div_floor, div_round_half_even};
use copperlens_model::result::ResultValue;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use crate::load::BBoxJson;
use crate::measure::area::file_start;
use crate::measure::budget::{admit, layer_cost, settle, LayerCost, Limits, Refusal, Verdict};
use crate::measure::config::D_EMP_NM;
use crate::measure::id_list;
use crate::measure::uncertain::INTERVAL_SPANS_ZERO;

/// 层对的 xor 字段（序列化与 measure::MeasureValue 相同）：Known 输出 [`LayerXor`]；
/// NotApplicable 输出 `{"not_applicable": reason}`；Blocked 输出 null，且必有一条诊断的
/// affected_outputs 登记 `layer:<new path>/xor`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XorValue {
    Known(LayerXor),
    NotApplicable(&'static str),
    Blocked,
}

impl Serialize for XorValue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            XorValue::Known(v) => v.serialize(s),
            XorValue::NotApplicable(reason) => {
                let mut map = s.serialize_map(Some(1))?;
                map.serialize_entry("not_applicable", reason)?;
                map.end()
            }
            XorValue::Blocked => s.serialize_none(),
        }
    }
}

/// 一对铜层的 XOR：面积区间（制造真值）、uncertain 判定、方法与变化区域包围盒。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayerXor {
    pub area_mm2: Interval<AreaMm2>,
    pub uncertain: bool,
    pub uncertain_reasons: Vec<&'static str>,
    pub method: &'static str,
    pub bbox_nm: Option<BBoxJson>,
}

/// XOR 的一侧。
#[derive(Debug, Clone)]
pub struct XorSide<'a> {
    /// 带侧前缀的层 path（`old:<p>` / `new:<p>`）。
    pub path: &'a str,
    pub layer: &'a BoardLayer,
    /// 展开后的图元；None 表示展开被阻断。
    pub items: Option<&'a [Item]>,
    /// 该侧阻断原因的诊断 id（已映射为合并后的 id），写入拒绝诊断的 message。
    pub blocked_by: Vec<DiagId>,
    /// 该侧文件的 region_fill 覆盖。
    pub fill: Option<RegionFill>,
}

/// XOR 阶段的 tick 计数器：参与 XOR 的铜层对数 × 2 个层的包级上限。
pub fn xor_meter(copper_pairs: usize) -> WorkMeter {
    WorkMeter::new(Limits::DEFAULT.package_ticks_for(copper_pairs.saturating_mul(2)))
}

/// 一对铜层的 XOR（见模块文档），上限为 config 中的常量。
pub fn layer_xor(
    old: &XorSide,
    new: &XorSide,
    align: Point,
    meter: &mut WorkMeter,
    diags: &mut Vec<Diagnostic>,
) -> XorValue {
    layer_xor_with_limits(old, new, align, meter, &Limits::DEFAULT, diags)
}

/// [`layer_xor`]，上限为 limits。新侧坐标先减去 align 再比较。
pub fn layer_xor_with_limits(
    old: &XorSide,
    new: &XorSide,
    align: Point,
    meter: &mut WorkMeter,
    limits: &Limits,
    diags: &mut Vec<Diagnostic>,
) -> XorValue {
    let mut pair = Pair {
        old: old.path,
        new: new.path,
        output: format!("layer:{}/xor", new.path),
        diags,
    };
    match pair.compute(old, new, align, meter, limits) {
        Some(xor) => XorValue::Known(xor),
        None => XorValue::Blocked,
    }
}

/// 面积区间的 uncertain 原因：lower 为 0 且 upper > 0（区间跨 0）。
pub fn judge_xor(area: &Interval<AreaMm2>) -> Vec<&'static str> {
    if area.lower.um2() == 0 && area.upper.um2() > 0 {
        vec![INTERVAL_SPANS_ZERO]
    } else {
        Vec::new()
    }
}

/// 一个层对的 XOR 求值：两侧 path、xor 输出键与诊断去处。方法返回 None 时已推入阻断诊断。
struct Pair<'a> {
    old: &'a str,
    new: &'a str,
    output: String,
    diags: &'a mut Vec<Diagnostic>,
}

impl Pair<'_> {
    fn compute<'s>(
        &mut self,
        old: &XorSide<'s>,
        new: &XorSide<'s>,
        align: Point,
        meter: &mut WorkMeter,
        limits: &Limits,
    ) -> Option<LayerXor> {
        // ① 拒绝
        let old_items = self.usable(old)?;
        let new_items = self.usable(new)?;
        // ② 相同图元
        let shift = negate(align);
        if old.fill == new.fill && identical(old_items, new_items, shift) {
            return self.known((0, 0), BoundKind::Proven, None, "identical_items");
        }
        // ③ 准入（分配前）
        let cost_old = self.admit_side(old.path, old_items, meter, limits)?;
        let cost_new = self.admit_side(new.path, new_items, meter, limits)?;
        let Some(aligned) = shift.and_then(|d| translate(new_items, d)) else {
            let message = format!(
                "shifting layer {} by -({}, {}) nm (align) overflows i64; the copper XOR of {} and {} is not computed",
                self.new, align.x.0, align.y.0, self.old, self.new
            );
            return self.refuse(CommonCode::ArithmeticOverflow, message, self.new);
        };
        let merged: Vec<Item> = old_items.iter().chain(&aligned).cloned().collect();
        let cost_x = layer_cost(&merged, false, limits);
        drop(merged);
        let diff_ticks = cost_x.compose_ticks().saturating_mul(2);
        if diff_ticks > limits.layer_ticks || !cost_x.compose_complete {
            let message = format!(
                "the boolean differences of the copper XOR of {} and {} need about {diff_ticks} work ticks (edges {}, sweep fragments {}, crossings {} of both layers together), over the XOR work budget ({} work ticks per layer); xor not computed",
                self.old, self.new, cost_x.edges, cost_x.fragments, cost_x.crossings, limits.layer_ticks
            );
            return self.refuse(MeasureCode::WorkBudgetExceeded, message, self.new);
        }
        // ④ 合成两侧，按实际结算
        let a = self.compose(old, old_items);
        let b = self.compose(new, &aligned);
        settle(&cost_old, true, None, meter);
        settle(&cost_new, true, None, meter);
        let slivers = [a.sliver_plus, a.sliver_minus, b.sliver_plus, b.sliver_minus];
        let (ResultValue::Known(a), ResultValue::Known(b)) = (a.shapes, b.shapes) else {
            return None;
        };
        // ⑤ 差分在调用布尔引擎前计费
        if meter.remaining() == 0 {
            let message = format!(
                "the XOR work budget of this diff ({} work ticks) is used up; the copper XOR of {} and {} is not computed",
                meter.limit(),
                self.old,
                self.new
            );
            return self.refuse(MeasureCode::WorkBudgetExceeded, message, self.new);
        }
        let charged = meter.charge(diff_ticks.min(meter.remaining()));
        debug_assert!(charged.is_ok());
        // ⑥ D1 = A′ ∖ B′、D2 = B′ ∖ A′
        let perimeters = [perimeter_ceil(&a), perimeter_ceil(&b)];
        let (a, b) = (shape_contours(a), shape_contours(b));
        let d1 = match difference(a.clone(), b.clone()) {
            Ok(d) => d,
            Err(e) => return self.boolean_failed(&e),
        };
        let d2 = match difference(b, a) {
            Ok(d) => d,
            Err(e) => return self.boolean_failed(&e),
        };
        // ⑦ 区间
        let Some(terms) = doubled_terms(&d1, &d2, slivers, perimeters) else {
            return self.area_overflow();
        };
        let bbox = change_bbox(d1.iter().chain(&d2));
        let bbox = self.json_bbox(bbox, align);
        self.known(terms, BoundKind::Empirical, bbox, "e6_boolean_xor")
    }

    /// 拒绝规则（见模块文档 1）：可比较时返回该侧图元。
    fn usable<'s>(&mut self, side: &XorSide<'s>) -> Option<&'s [Item]> {
        match rejection(side) {
            Ok(items) => Some(items),
            Err(why) => {
                let see = if side.blocked_by.is_empty() {
                    String::new()
                } else {
                    format!(" (see {})", id_list(&side.blocked_by))
                };
                let message = format!(
                    "the copper XOR of {} and {} is not computed: {} {why}{see}",
                    self.old, self.new, side.path
                );
                self.refuse(DiffCode::XorLayerBlocked, message, side.path)
            }
        }
    }

    /// 单层准入（measure 线距口径：只看合成项）；拒绝时推入 measure_work_budget_exceeded。
    fn admit_side(
        &mut self,
        path: &str,
        items: &[Item],
        meter: &WorkMeter,
        limits: &Limits,
    ) -> Option<LayerCost> {
        let cost = layer_cost(items, false, limits);
        let Verdict::Refused(refusal) = admit(&cost, false, true, meter, limits).spacing else {
            return Some(cost);
        };
        let (needed, unit, budget) = match refusal {
            Refusal::LayerTicks { needed } => (
                needed,
                "work ticks",
                format!("{} work ticks per layer", limits.layer_ticks),
            ),
            Refusal::LayerBytes { needed } => (
                needed,
                "bytes",
                format!("{} bytes per layer", limits.layer_bytes),
            ),
            Refusal::Package { needed, remaining } => (
                needed,
                "work ticks",
                format!("{remaining} left in this diff"),
            ),
        };
        let message = format!(
            "composing layer {path} for the copper XOR of {} and {} needs about {needed} {unit} (edges {}, sweep fragments {}, crossings {}), over the XOR work budget ({budget}); xor not computed",
            self.old, self.new, cost.edges, cost.fragments, cost.crossings
        );
        self.refuse(MeasureCode::WorkBudgetExceeded, message, path)
    }

    /// compose 一侧；阻断诊断改登记到 xor 输出后并入。
    fn compose(&mut self, side: &XorSide, items: &[Item]) -> Composed {
        let mut composed = compose_layer(
            items,
            &ComposeOptions {
                layer_path: side.path.to_owned(),
                region_fill: side.fill,
            },
        );
        for mut d in std::mem::take(&mut composed.diagnostics) {
            if !d.affected_outputs.is_empty() {
                d.affected_outputs = vec![self.output.clone()];
            }
            self.diags.push(d);
        }
        composed
    }

    fn boolean_failed<T>(&mut self, error: &str) -> Option<T> {
        let message = format!(
            "the copper XOR of {} and {} is not computed: the boolean difference failed: {error}",
            self.old, self.new
        );
        self.refuse(DiffCode::XorLayerBlocked, message, self.new)
    }

    fn area_overflow<T>(&mut self) -> Option<T> {
        let message = format!(
            "the copper XOR area of {} and {} overflows i128 or the area_mm2 range; xor not computed",
            self.old, self.new
        );
        self.refuse(GeomCode::AreaOverflow, message, self.new)
    }

    /// 由两倍面积 X2 与误差 E2 组装结果；溢出时 geom_area_overflow。
    fn known(
        &mut self,
        (x2, e2): (i128, i128),
        kind: BoundKind,
        bbox_nm: Option<BBoxJson>,
        method: &'static str,
    ) -> Option<LayerXor> {
        let Some(area_mm2) = area_interval(x2, e2, kind) else {
            return self.area_overflow();
        };
        let uncertain_reasons = judge_xor(&area_mm2);
        Some(LayerXor {
            area_mm2,
            uncertain: !uncertain_reasons.is_empty(),
            uncertain_reasons,
            method,
            bbox_nm,
        })
    }

    /// 变化包围盒的四个坐标都是 JSON 安全整数时原样返回；否则推入 json_integer_out_of_range
    /// （阻断 `<xor 输出>/bbox_nm`）并返回 None（见模块文档 7）。
    fn json_bbox(&mut self, bbox: Option<BBoxJson>, align: Point) -> Option<BBoxJson> {
        let b = bbox?;
        if [b.x0, b.y0, b.x1, b.y1]
            .iter()
            .all(|v| checked_json_int(v.0).is_some())
        {
            return Some(b);
        }
        let message = format!(
            "the change bounding box of the copper XOR of {} and {} has coordinates beyond ±{JSON_SAFE_INT_MAX} nm after applying align ({}, {}), which cannot be reported as JSON integers; bbox_nm is null",
            self.old, self.new, align.x.0, align.y.0
        );
        self.diags.push(
            Diagnostic::new(CommonCode::JsonIntegerOutOfRange, message)
                .with_span(file_start(self.new))
                .blocking([format!("{}/bbox_nm", self.output)]),
        );
        None
    }

    /// 推入阻断 xor 输出的诊断（span 为 path 的文件开头）。
    fn refuse<T>(&mut self, code: impl Into<DiagCode>, message: String, path: &str) -> Option<T> {
        self.diags.push(
            Diagnostic::new(code, message)
                .with_span(file_start(path))
                .blocking([self.output.clone()]),
        );
        None
    }
}

/// 拒绝原因（不含 Blocked id）；可比较时返回该侧图元。
fn rejection<'s>(side: &XorSide<'s>) -> Result<&'s [Item], &'static str> {
    let LayerContent::Gerber(doc) = &side.layer.content else {
        return Err("has no parsed Gerber geometry");
    };
    if doc.image_polarity.is_blocked() {
        return Err("declares a negative image polarity (%IPNEG*%) that is not confirmed");
    }
    if doc.image_polarity.known() == Some(&ImagePolarity::Negative) {
        return Err("is a negative copper layer (image polarity negative)");
    }
    if doc.file_polarity == Some(FilePolarity::Negative) {
        return Err("is a negative copper layer (TF.FilePolarity,Negative)");
    }
    if doc.geometry.is_blocked() {
        return Err("has blocked geometry");
    }
    side.items.ok_or("could not be expanded")
}

/// −align；分量为 i64::MIN 时为 None。
fn negate(align: Point) -> Option<Point> {
    Some(Point {
        x: Nm(align.x.0.checked_neg()?),
        y: Nm(align.y.0.checked_neg()?),
    })
}

/// 条数相同，且逐项极性相等、新形状平移 shift 后与旧形状几何相同（[`same_shape`]；平移溢出视为
/// 不同）。
fn identical(old: &[Item], new: &[Item], shift: Option<Point>) -> bool {
    let Some(shift) = shift else {
        return false;
    };
    old.len() == new.len()
        && old.iter().zip(new).all(|(o, n)| {
            o.polarity == n.polarity
                && n.shape
                    .translated(shift)
                    .is_some_and(|s| same_shape(&s, &o.shape))
        })
}

/// 两个形状的几何相同：只比较 compose 消费的几何字段，逐字段显式比较，不用 Shape / Contour /
/// Arc 的派生 PartialEq。Region 不比较 Contour.pos（源位置）；Group 不比较 GroupKey（D 码与
/// 变换只是 compose 内同一层的缓存键，变换已作用在 parts 上），只比较 at 与逐个部件。
fn same_shape(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (
            Shape::Circle { center, diameter },
            Shape::Circle {
                center: c,
                diameter: d,
            },
        ) => center == c && diameter == d,
        (
            Shape::Stroke { from, to, width },
            Shape::Stroke {
                from: f,
                to: t,
                width: w,
            },
        ) => from == f && to == t && width == w,
        (Shape::ArcStroke { arc, width }, Shape::ArcStroke { arc: r, width: w }) => {
            same_arc(arc, r) && width == w
        }
        (Shape::Polygon { vertices }, Shape::Polygon { vertices: v }) => vertices == v,
        (
            Shape::Region { contours, validity },
            Shape::Region {
                contours: c,
                validity: v,
            },
        ) => {
            validity == v
                && contours.len() == c.len()
                && contours.iter().zip(c).all(|(x, y)| same_contour(x, y))
        }
        (
            Shape::Group { at, parts, .. },
            Shape::Group {
                at: t, parts: p, ..
            },
        ) => {
            at == t
                && parts.len() == p.len()
                && parts
                    .iter()
                    .zip(p.iter())
                    .all(|((ea, sa), (eb, sb))| ea == eb && same_shape(sa, sb))
        }
        _ => false,
    }
}

/// 轮廓几何相同：起点与逐段相同，不比较 pos。
fn same_contour(a: &Contour, b: &Contour) -> bool {
    a.start == b.start
        && a.segments.len() == b.segments.len()
        && a.segments.iter().zip(&b.segments).all(|pair| match pair {
            (Segment::Line { to }, Segment::Line { to: t }) => to == t,
            (Segment::Arc(x), Segment::Arc(y)) => same_arc(x, y),
            _ => false,
        })
}

fn same_arc(a: &Arc, b: &Arc) -> bool {
    a.start == b.start
        && a.end == b.end
        && a.center == b.center
        && a.dir == b.dir
        && a.full_circle == b.full_circle
}

/// 图元整体平移 d；任一坐标溢出时为 None。
fn translate(items: &[Item], d: Point) -> Option<Vec<Item>> {
    items
        .iter()
        .map(|item| {
            Some(Item {
                polarity: item.polarity,
                shape: item.shape.translated(d)?,
                origin: item.origin,
            })
        })
        .collect()
}

/// 预检后 subject ∖ clip（NonZero）；失败时为错误文本。
fn difference(
    subject: Vec<Vec<ScaledPoint>>,
    clip: Vec<Vec<ScaledPoint>>,
) -> Result<Vec<ScaledShape>, String> {
    let subject = CheckedEngineInput::new(subject).map_err(|e| e.to_string())?;
    let clip = CheckedEngineInput::new(clip).map_err(|e| e.to_string())?;
    overlay_checked(subject, clip, BoolOp::Difference, Fill::NonZero).map_err(|e| e.to_string())
}

/// (X2, E2)，单位 (1/S nm)² 的两倍面积（见模块文档）；slivers 为 A、B 的 sliver_plus /
/// sliver_minus，perimeters 为 P(A′)、P(B′)。任何溢出为 None。
fn doubled_terms(
    d1: &[ScaledShape],
    d2: &[ScaledShape],
    slivers: [u128; 4],
    perimeters: [Option<u128>; 2],
) -> Option<(i128, i128)> {
    let x2 = area2_checked(d1)?.checked_add(area2_checked(d2)?)?;
    let sliver = slivers
        .into_iter()
        .try_fold(0i128, |sum, v| sum.checked_add(i128::try_from(v).ok()?))?;
    let perimeter = perimeters
        .into_iter()
        .chain([perimeter_ceil(d1), perimeter_ceil(d2)])
        .try_fold(0i128, |sum, p| sum.checked_add(i128::try_from(p?).ok()?))?;
    let rounding = perimeter
        .checked_mul(2)?
        .checked_mul(i128::from(SCALE_S))?
        .checked_mul(i128::from(D_EMP_NM))?;
    let e2 = sliver.checked_mul(2)?.checked_add(rounding)?;
    Some((x2, e2))
}

/// [max(0, X2 − E2), X2 + E2] 按 Q = 2·S²·10^6 定向舍入为 µm²：lower 向下、value round-half-even、
/// upper 向上。
fn area_interval(x2: i128, e2: i128, kind: BoundKind) -> Option<Interval<AreaMm2>> {
    let s = i128::from(SCALE_S);
    let lower2 = x2.checked_sub(e2)?.max(0);
    let upper2 = x2.checked_add(e2)?;
    let q = s.checked_mul(s)?.checked_mul(2_000_000)?;
    let um2 = |v: Option<i128>| {
        v.and_then(|v| i64::try_from(v).ok())
            .and_then(AreaMm2::from_um2)
    };
    Interval::new(
        um2(div_floor(lower2, q))?,
        um2(div_round_half_even(x2, q))?,
        um2(div_ceil(upper2, q))?,
        kind,
    )
}

/// 全部顶点的包围盒（nm，min 向下、max 向上除以 S）；没有顶点时为 None。
fn change_bbox<'s>(shapes: impl Iterator<Item = &'s ScaledShape>) -> Option<BBoxJson> {
    let mut points = shapes
        .flat_map(|shape| std::iter::once(&shape.outer).chain(&shape.holes))
        .flatten();
    let first = *points.next()?;
    let (lo, hi) = points.fold((first, first), |(lo, hi), p| {
        (
            ScaledPoint {
                x: lo.x.min(p.x),
                y: lo.y.min(p.y),
            },
            ScaledPoint {
                x: hi.x.max(p.x),
                y: hi.y.max(p.y),
            },
        )
    });
    Some(BBoxJson {
        x0: Nm(floor_s(lo.x)),
        y0: Nm(floor_s(lo.y)),
        x1: Nm(ceil_s(hi.x)),
        y1: Nm(ceil_s(hi.y)),
    })
}

/// ⌊v / S⌋（S ≥ 1，不溢出）。
fn floor_s(v: i64) -> i64 {
    v.div_euclid(SCALE_S)
}

/// ⌈v / S⌉（S = 1 时余数恒为 0；S ≥ 2 时商 ≤ i64::MAX / 2，加 1 不溢出）。
fn ceil_s(v: i64) -> i64 {
    v.div_euclid(SCALE_S) + i64::from(v.rem_euclid(SCALE_S) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(lower: i64, upper: i64) -> Interval<AreaMm2> {
        let a = |v| AreaMm2::from_um2(v).unwrap();
        Interval::new(a(lower), a(lower), a(upper), BoundKind::Empirical).unwrap()
    }

    #[test]
    fn judge_xor_flags_only_intervals_spanning_zero() {
        assert!(judge_xor(&area(0, 0)).is_empty());
        assert_eq!(judge_xor(&area(0, 1)), vec![INTERVAL_SPANS_ZERO]);
        assert!(judge_xor(&area(1, 1)).is_empty());
        assert!(judge_xor(&area(1, 5)).is_empty());
    }

    #[test]
    fn interval_rounds_outward_and_clamps_lower() {
        // X2 = 3 µm²（两倍单位 6e6），E2 = 1e6 + 1：lower 2.5 → 2、upper 3.5 → 4
        let i = area_interval(6_000_000, 1_000_001, BoundKind::Empirical).unwrap();
        assert_eq!((i.lower.um2(), i.value.um2(), i.upper.um2()), (2, 3, 4));
        // 误差大于 X2 时 lower 夹到 0
        let i = area_interval(2_000_000, 5_000_000, BoundKind::Empirical).unwrap();
        assert_eq!((i.lower.um2(), i.value.um2(), i.upper.um2()), (0, 1, 4));
    }

    #[test]
    fn xor_value_serializes_three_states() {
        let known = XorValue::Known(LayerXor {
            area_mm2: area(0, 0),
            uncertain: false,
            uncertain_reasons: Vec::new(),
            method: "identical_items",
            bbox_nm: None,
        });
        assert_eq!(
            serde_json::to_string(&known).unwrap(),
            r#"{"area_mm2":{"value":0.000000,"lower":0.000000,"upper":0.000000,"bound_kind":"empirical"},"uncertain":false,"uncertain_reasons":[],"method":"identical_items","bbox_nm":null}"#
        );
        assert_eq!(
            serde_json::to_string(&XorValue::NotApplicable("layer_unpaired")).unwrap(),
            r#"{"not_applicable":"layer_unpaired"}"#
        );
        assert_eq!(serde_json::to_string(&XorValue::Blocked).unwrap(), "null");
    }
}
