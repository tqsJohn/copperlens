//! measure 工作量的分阶段成本模型与分配前预检（SEC-003、SEC2-R1、SEC2-007、PERF2-001、PERF2-003、
//! PERF2-004、ARCH2-004）。所有者：TASK-007
//!
//! 一层的成本按阶段拆成真实增长项（[`LayerCost`]）：
//!
//! - 合成（i_overlay =9.3.0，无中止回调，只能预检）：输入边 E + 扫描分段 F + 2·交点 X；
//! - 面积证书（[`super::certificate`]）：证书边 E + X_cert（采样、点查询、C4）与环绕访问
//!   W = W_self + W_cross（叶检查 + 行桶访问）；
//! - 线距只依赖合成（PERF2-003），面积需要合成 + 证书。
//!
//! 各项用整数权重折算成 tick（参考机 release 上的预测 ns）与字节。预测只用于单层准入：与 [`Limits`]
//! 的单层 tick / 字节上限比较（[`admit`]）；包级（一条命令的累计 tick）不扣预测，而在层测完后按实际
//! 工作量结算（[`settle`]：合成按估计的 E + F + 2X，证书按证书边与 [`CertStats::work`] 的实际计数，
//! 与权重拟合口径相同），已结算余量 > 0 时后续层照常准入（PERF3-003）。
//! 估计在 compose 分配之前完成，逐级早退：① 解析上界 Σ [`shape_vertex_bound`]（圆弧按扫角计，
//! PERF2-004）；② 每个平移不变的模板（同直径圆、同 (宽, dx, dy) 走线、同相对端点的圆弧走线、
//! 同 GroupKey 的 Group）只多边形化一次，得到与 polygonize 一致的边数（ARCH2-004）、Σ|dx|、凸性与
//! 证书的叶自身访问数与模板行剖面（[`super::certificate::template_winding_visits`]，同一次叶构建，
//! 单一来源）；③ 扫描分段（镜像 GridLayout）；④ ItemIndex 枚举包围盒相交的图元对累计交点与跨叶
//! 环绕访问，每次查询之后检查早退：
//!
//! - 交点：两个凸模板计 4；否则只有两侧的某条边包围盒都接触对方包围盒时才计 2·min(E_i, E_j)，
//!   不接触时计 0（不接触必无交点，例如铺铜 clearance 孔内的走线 / 过孔）；
//! - 跨叶访问：i 的采样点按包围盒面积比例落入 j 的部分 ⌈S_i · A(b_i ∩ b_j) / A(b_i)⌉
//!   （S = 3·E）各访问 2 次 j，每次按 j 的行剖面在 b_i ∩ b_j 的 y 区间上的平均行长 + 1
//!   （[`super::certificate::RowProfile::mean`]，O(1) 前缀和查询）计。
//!
//! 计数口径（PC3-5）：证书的边、组内交点与自身访问按 flash 次数计（Program::new 每次 flash 都重新
//! 多边形化部件）；合成的 Group 组内交点按 GroupKey 只计一次（compose 按 GroupKey 缓存局部合成），
//! 合成的 Group 边数按部件之和计，是对缓存后合成件的保守高估。
//!
//! 证书计数诊断（TASK-007 步骤 2，参考机 release，`examples/measure_cert_stats`；计数确定，证书耗时
//! 为空闲机（load < 3）3 次的中位数）：
//!
//! | 语料 | E | 输出顶点 V | winding_visits/E | leaf_checks/E | seg_hits/E | work/E | 预测 W_self / 实测 (visits + checks) | 证书 ms | ns/E |
//! |---|---|---|---|---|---|---|---|---|---|
//! | zig 12000 3000 | 1,944,000 | 606,720 | 46.14 | 20.35 | 0.833 | 67.32 | 64.4M / 129.3M = 0.50 | 5171 | 2660 |
//! | zig 24000 3000 | 3,504,000 | 829,440 | 48.50 | 21.92 | 0.705 | 71.12 | 117.1M / 246.7M = 0.47 | 8904 | 2541 |
//! | zig 50000 3000 | 6,884,000 | 1,312,000 | 49.94 | 22.88 | 0.627 | 73.45 | 231.3M / 501.3M = 0.46 | 15909 | 2311 |
//! | stripes 10000 | 660,000 | 660,000 | 202.06 | 6.00 | 2.00 | 210.06 | 137.3M / 137.3M = 1.00 | 3888 | 5891 |
//! | stripes 20000 | 1,320,000 | 1,320,000 | 202.06 | 6.00 | 2.00 | 210.06 | 274.6M / 274.6M = 1.00 | 9227 | 6990 |
//! | stripes 60000 | 3,960,000 | 3,960,000 | 202.06 | 6.00 | 2.00 | 210.06 | 823.9M / 823.9M = 1.00 | 32876 | 8302 |
//!
//! 增长项为叶自身行桶访问（W_self）：竖直细长叶的圆帽边集中在首 / 末行桶，stripes 每边访问为锯齿
//! 走线的 4.2 倍（计划预期 ≥ 5 倍；预测与实测在 stripes 上逐个相等）；leaf_checks 与 seg_hits 不是
//! 增长项，probe_hits 不启用。锯齿走线中 W_self 以外的部分为跨叶访问（W_cross）。
//!
//! 证书两项权重（用户裁定，RT-B1 (a′) 续跑）：按模型计价口径 cert_ns = CE·(E + X_cert) + WV·work
//! 拟合（work = 证书实际工作量，上表 work/E 列 × E；证书 ms 取 3 次中位数）。无约束最小二乘得
//! CE ≈ −611、WV ≈ 41.5，不可用；
//! 在 CE ∈ [800, 4000]、WV ∈ [5, 35] 内按相对误差约束拟合得 CE = 800、WV = 26，写入
//! MEASURE_TICKS_PER_CERT_EDGE = 800、MEASURE_TICKS_PER_WINDING_VISIT = 26（登记到 S-D ## Decision）。
//! 相对残差（预测 / 实测 − 1）：zig 12000 −3%、zig 24000 +6%、zig 50000 +19%、stripes 10000 +6%、
//! stripes 20000 −10%、stripes 60000 −25%。早先按计划口径 V = 输出顶点拟合的 3218 / 23 被套到 4–5 倍
//! 大的 E + X_cert 上（锯齿走线 V/E 只有 0.19–0.24），使 z50k 预检被阻断，已弃用。
//!
//! 证书实际工作量闸门的可行性（步骤 2 (h)，UDP-1 按 (a′)，判据 15 用 path=b）：
//!
//! `CERT_FEASIBILITY a4_work=831840000 real_max_work=505622500 ratio=1.65 conv_cap=1442307692 verdict=ok lo=1011245000 hi=1442307692 pick=1200000000 cert_work_max=1200000000 in_range=1`
//!
//! 按 (a′)：A4（stripes 60000）由标定后的合成预检（E + F + 2X 与证书项合计）挡住，证书闸门只作安全网
//! （path=a 时 ratio = 1.65 ≤ 2，可行区间为空）；闸门超限时 copper_area 为 Blocked，不降级。
//!
//! 全部加法与乘法饱和；估计只依赖输入，确定。

use std::collections::{HashMap, HashSet};

use copperlens_geom::distance::isqrt_floor_ceil;
use copperlens_geom::expand::{GroupKey, Item, Shape, WorkMeter};
use copperlens_geom::flatten::{arc_grid_steps, flatten_order};
use copperlens_geom::index::ItemIndex;
use copperlens_geom::polygon::{polygonize, ScaledPoint, SCALE_S};
use copperlens_model::graphics::{Arc, ArcDir, BBox, Polarity, Segment};
use copperlens_model::nm::{Nm, Point};

use super::certificate::{template_winding_visits, CertStats, RowProfile};
use super::config::{
    CERT_WORK_MAX, MEASURE_BYTES_PER_CERT_EDGE, MEASURE_BYTES_PER_OVERLAY_UNIT,
    MEASURE_LAYER_BYTES_MAX, MEASURE_LAYER_TICKS_MAX, MEASURE_PACKAGE_TICKS_MAX,
    MEASURE_PACKAGE_TICKS_PER_LAYER, MEASURE_TICKS_PER_CERT_EDGE, MEASURE_TICKS_PER_OVERLAY_UNIT,
    MEASURE_TICKS_PER_WINDING_VISIT,
};

/// i_overlay =9.3.0 `Solver::MIN_FRAGMENT_COUNT`：段数超过它时按 x 分列（fragment solver）。
const OVERLAY_FRAGMENT_MIN_SEGMENTS: u64 = 32_000;

/// 一层的分阶段成本（见模块文档）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayerCost {
    /// 证书与合成的输入边（按 flash 计；Group 为部件之和）。
    pub edges: u64,
    /// 合成的扫描分段。
    pub fragments: u64,
    /// 合成交点：图元间 + 每个 GroupKey 只计一次的组内交点。
    pub crossings: u64,
    /// 证书看到的交点：图元间 + 每次 flash 都计的组内交点。
    pub cert_crossings: u64,
    /// 证书叶自身的行桶访问与叶检查（按 flash 计）。
    pub winding_self: u64,
    /// 证书跨叶环绕访问。
    pub winding_cross: u64,
    /// 合成各项已算完（false：超限早退，各项为早退时的部分值）。
    pub compose_complete: bool,
    /// 证书各项已算完（未请求证书或超限早退时为 false）。
    pub certificate_complete: bool,
}

impl LayerCost {
    /// overlay 单位：E + F + 2·X。
    pub fn overlay_units(&self) -> u64 {
        self.edges
            .saturating_add(self.fragments)
            .saturating_add(self.crossings.saturating_mul(2))
    }

    /// 合成的预测 tick。
    pub fn compose_ticks(&self) -> u64 {
        MEASURE_TICKS_PER_OVERLAY_UNIT.saturating_mul(self.overlay_units())
    }

    /// 证书的预测 tick：每条证书边（E + X_cert）与每次环绕访问（W_self + W_cross）。
    pub fn certificate_ticks(&self) -> u64 {
        MEASURE_TICKS_PER_CERT_EDGE
            .saturating_mul(self.cert_edges())
            .saturating_add(
                MEASURE_TICKS_PER_WINDING_VISIT
                    .saturating_mul(self.winding_self.saturating_add(self.winding_cross)),
            )
    }

    /// 合成的预测峰值增量字节。
    pub fn compose_bytes(&self) -> u64 {
        MEASURE_BYTES_PER_OVERLAY_UNIT.saturating_mul(self.overlay_units())
    }

    /// 证书的预测峰值增量字节。
    pub fn certificate_bytes(&self) -> u64 {
        MEASURE_BYTES_PER_CERT_EDGE.saturating_mul(self.cert_edges())
    }

    fn cert_edges(&self) -> u64 {
        self.edges.saturating_add(self.cert_crossings)
    }

    /// 环绕访问 W_self + W_cross。
    pub fn winding(&self) -> u64 {
        self.winding_self.saturating_add(self.winding_cross)
    }

    fn compose_over(&self, limits: &Limits) -> bool {
        self.compose_ticks() > limits.layer_ticks || self.compose_bytes() > limits.layer_bytes
    }

    fn area_over(&self, limits: &Limits) -> bool {
        self.compose_ticks()
            .saturating_add(self.certificate_ticks())
            > limits.layer_ticks
            || self
                .compose_bytes()
                .saturating_add(self.certificate_bytes())
                > limits.layer_bytes
    }
}

/// measure 工作量上限：单层 tick / 字节、一条命令的累计 tick（下限 + 每层配额，见
/// [`Limits::package_ticks_for`]）、证书实际工作量（闸门）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub layer_ticks: u64,
    pub layer_bytes: u64,
    pub package_ticks: u64,
    pub package_ticks_per_layer: u64,
    pub cert_work_max: u64,
}

impl Limits {
    /// config 中的常量（`measure::run` 使用）。
    pub const DEFAULT: Limits = Limits {
        layer_ticks: MEASURE_LAYER_TICKS_MAX,
        layer_bytes: MEASURE_LAYER_BYTES_MAX,
        package_ticks: MEASURE_PACKAGE_TICKS_MAX,
        package_ticks_per_layer: MEASURE_PACKAGE_TICKS_PER_LAYER,
        cert_work_max: CERT_WORK_MAX,
    };

    /// 不设上限（估计 / 标定用：layer_cost 不早退）。
    pub const UNBOUNDED: Limits = Limits {
        layer_ticks: u64::MAX,
        layer_bytes: u64::MAX,
        package_ticks: u64::MAX,
        package_ticks_per_layer: u64::MAX,
        cert_work_max: u64::MAX,
    };

    /// 测量 `layers` 个铜层的命令的包级 tick 上限 P(n) = max(package_ticks, n × package_ticks_per_layer)
    /// （ISS-20261218-017）。
    pub fn package_ticks_for(&self, layers: usize) -> u64 {
        let n = u64::try_from(layers).unwrap_or(u64::MAX);
        n.saturating_mul(self.package_ticks_per_layer)
            .max(self.package_ticks)
    }
}

/// 一个形状多边形化后顶点数的解析上界（不分配）。n(r) = [`flatten_order`]`(r).n`：
///
/// - Circle：直径 ≤ 0 时为 0，否则 n(⌈d/2⌉)；
/// - Stroke：宽 ≤ 0 时为 0，否则 n(⌈w/2⌉) + 2；
/// - ArcStroke：宽 ≤ 0 时为 0；否则 A = 扫过的网格方向数（arc_grid_steps，n 取 r_hi + ⌈w/2⌉，整圆为
///   n），外弧 A + 2、内弧 A + 3、按 ≤ 90° 切块重复的切点 8、两端帽 2·n(⌈w/2⌉)；
/// - Polygon：顶点数；Region：Σ 轮廓 (1 + Σ 段（Line 计 1，Arc 计 arc_grid_steps(n(r_hi)) + 2）)；
/// - Group：Σ 部件。
pub fn shape_vertex_bound(shape: &Shape) -> u64 {
    match shape {
        Shape::Circle { diameter, .. } => {
            if diameter.0 <= 0 {
                0
            } else {
                order(half_up(diameter.0))
            }
        }
        Shape::Stroke { width, .. } => {
            if width.0 <= 0 {
                0
            } else {
                order(half_up(width.0)).saturating_add(2)
            }
        }
        Shape::ArcStroke { arc, width } => {
            if width.0 <= 0 {
                return 0;
            }
            let h = half_up(width.0);
            let sweep = arc_steps(arc, arc_r_hi(arc).saturating_add(h));
            sweep
                .saturating_mul(2)
                .saturating_add(5 + 8)
                .saturating_add(order(h).saturating_mul(2))
        }
        Shape::Polygon { vertices } => count(vertices.len()),
        Shape::Region { contours, .. } => contours
            .iter()
            .map(|contour| {
                contour
                    .segments
                    .iter()
                    .map(|segment| match segment {
                        Segment::Line { .. } => 1,
                        Segment::Arc(arc) => arc_steps(arc, arc_r_hi(arc)).saturating_add(2),
                    })
                    .fold(1, u64::saturating_add)
            })
            .fold(0, u64::saturating_add),
        Shape::Group { parts, .. } => parts
            .iter()
            .map(|(_, part)| shape_vertex_bound(part))
            .fold(0, u64::saturating_add),
    }
}

/// 一层的分阶段成本（见模块文档）；with_certificate 为 false 时不估计证书项。超过 limits 时早退
/// （compose_complete / certificate_complete 为 false）。
pub fn layer_cost(items: &[Item], with_certificate: bool, limits: &Limits) -> LayerCost {
    layer_cost_counted(items, with_certificate, limits).0
}

/// 平移不变的模板键：坐标相对圆心 / 起点 / at。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TemplateKey {
    Circle(i64),
    Stroke {
        w: i64,
        dx: i64,
        dy: i64,
    },
    ArcStroke {
        w: i64,
        s: (i64, i64),
        e: (i64, i64),
        dir: ArcDir,
        full: bool,
    },
    Group(GroupKey),
    Unique(u32),
}

/// 一个模板（一次孤立的 flash）的多边形统计（由模板表下标引用，不复制）。
#[derive(Debug)]
struct Template {
    /// polygonize 全部轮廓的顶点数之和（Group 为部件之和）。
    edges: u64,
    /// Σ|dx|（扫描分段用）。
    dx_sum: u128,
    /// 单个凸多边形（Circle、宽 > 0 的 Stroke、凸 Polygon）。
    convex: bool,
    /// 证书叶自身的行桶访问与叶检查。
    self_visits: u64,
    /// Group 部件两两的交点。
    intra_crossings: u64,
    /// 相对锚点的包围盒；没有轮廓时为 None。
    bbox: Option<BBox>,
    /// 证书的模板行剖面（相对锚点；跨叶访问的每次行长）。
    profile: RowProfile,
}

/// 非凸模板每条多边形边的包围盒（nm，与 Template.bbox 同一坐标系）；边数 > 32 时建索引。
/// 放在与模板表同下标的平行表中（ItemIndex 没有 Debug / Clone）。
struct EdgeBoxes {
    boxes: Vec<BBox>,
    index: Option<ItemIndex>,
}

impl EdgeBoxes {
    fn new(boxes: Vec<BBox>) -> EdgeBoxes {
        let index = (boxes.len() > 32).then(|| ItemIndex::new(&boxes));
        EdgeBoxes { boxes, index }
    }

    /// 某条边的包围盒与 b 相交（含边界接触）。
    fn touches(&self, b: BBox) -> bool {
        match &self.index {
            Some(index) => !index.intersecting(b).is_empty(),
            None => self.boxes.iter().any(|e| e.intersects(b)),
        }
    }
}

/// 锚点为 anchor 的模板（边包围盒 e）可能与绝对包围盒 other 内的边相交：没有任何边包围盒接触
/// other 时必无交点。e 为 None（凸模板或没有边）时保守地按接触处理。
fn may_cross(e: Option<&EdgeBoxes>, anchor: Point, other: BBox) -> bool {
    e.is_none_or(|e| e.touches(shift(other, neg(anchor))))
}

/// [`layer_cost`]，另返回已处理的图元对数（测试早退的上界）。
fn layer_cost_counted(items: &[Item], with_certificate: bool, limits: &Limits) -> (LayerCost, u64) {
    // ① 解析上界：合成已超时不分配
    let bound = items
        .iter()
        .map(|item| shape_vertex_bound(&item.shape))
        .fold(0, u64::saturating_add);
    let mut cost = LayerCost {
        edges: bound,
        ..LayerCost::default()
    };
    if cost.compose_over(limits) {
        return (cost, 0);
    }

    // ② 模板：每个模板只多边形化一次，按 flash 累加
    cost.edges = 0;
    let mut keys: HashMap<TemplateKey, u32> = HashMap::new();
    let mut templates: Vec<Template> = Vec::new();
    // 与 templates 同下标
    let mut edge_boxes: Vec<Option<EdgeBoxes>> = Vec::new();
    let mut groups: HashSet<GroupKey> = HashSet::new();
    // 有边的图元：(模板下标, 绝对包围盒, 锚点)
    let mut placed: Vec<(u32, BBox, Point)> = Vec::new();
    for (i, item) in (0u32..).zip(items) {
        let (key, anchor) = template_key(i, &item.shape);
        // 模板数不超过图元数（≤ u32::MAX，见 zip）
        let k = *keys.entry(key).or_insert_with(|| {
            let (t, e) = template(item, anchor);
            templates.push(t);
            edge_boxes.push(e);
            u32::try_from(templates.len() - 1).unwrap_or(u32::MAX)
        });
        let t = &templates[k as usize];
        let Some(rel) = t.bbox else {
            continue;
        };
        cost.edges = cost.edges.saturating_add(t.edges);
        cost.winding_self = cost.winding_self.saturating_add(t.self_visits);
        cost.cert_crossings = cost.cert_crossings.saturating_add(t.intra_crossings);
        if let Shape::Group { key, .. } = &item.shape {
            if groups.insert(*key) {
                cost.crossings = cost.crossings.saturating_add(t.intra_crossings);
            }
        }
        placed.push((k, shift(rel, anchor), anchor));
    }

    // ③ 扫描分段
    let boxes: Vec<BBox> = placed.iter().map(|p| p.1).collect();
    cost.fragments = fragments(
        cost.edges,
        &boxes,
        placed.iter().map(|p| templates[p.0 as usize].dx_sum),
    );
    if cost.compose_over(limits) {
        return (cost, 0);
    }
    let mut area_open = with_certificate && !cost.area_over(limits);

    // ④ 包围盒相交的图元对
    let index = ItemIndex::new(&boxes);
    let mut pairs = 0u64;
    for (i, &(ki, bi, ai)) in placed.iter().enumerate() {
        let ti = &templates[ki as usize];
        for j in index.intersecting(bi) {
            let j = j as usize;
            if j <= i {
                continue;
            }
            pairs += 1;
            let (kj, bj, aj) = placed[j];
            let tj = &templates[kj as usize];
            let kappa = if ti.convex && tj.convex {
                4
            } else if may_cross(edge_boxes[ki as usize].as_ref(), ai, bj)
                && may_cross(edge_boxes[kj as usize].as_ref(), aj, bi)
            {
                ti.edges.min(tj.edges).saturating_mul(2)
            } else {
                0
            };
            cost.crossings = cost.crossings.saturating_add(kappa);
            cost.cert_crossings = cost.cert_crossings.saturating_add(kappa);
            if area_open {
                let w = cross_visits(ti, bi, tj, bj, aj)
                    .saturating_add(cross_visits(tj, bj, ti, bi, ai));
                cost.winding_cross = cost.winding_cross.saturating_add(w);
            }
        }
        if cost.compose_over(limits) {
            return (cost, pairs);
        }
        if area_open && cost.area_over(limits) {
            area_open = false;
            cost.certificate_complete = false;
        }
    }
    cost.compose_complete = true;
    cost.certificate_complete = area_open;
    (cost, pairs)
}

/// 模板键与锚点（模板包围盒相对锚点登记）。
fn template_key(index: u32, shape: &Shape) -> (TemplateKey, Point) {
    let rel = |p: Point, o: Point| (p.x.0.wrapping_sub(o.x.0), p.y.0.wrapping_sub(o.y.0));
    match shape {
        Shape::Circle { center, diameter } => (TemplateKey::Circle(diameter.0), *center),
        Shape::Stroke { from, to, width } => {
            let (dx, dy) = rel(*to, *from);
            (TemplateKey::Stroke { w: width.0, dx, dy }, *from)
        }
        Shape::ArcStroke { arc, width } => (
            TemplateKey::ArcStroke {
                w: width.0,
                s: rel(arc.start, arc.center),
                e: rel(arc.end, arc.center),
                dir: arc.dir,
                full: arc.full_circle,
            },
            arc.center,
        ),
        Shape::Group { key, at, .. } => (TemplateKey::Group(*key), *at),
        Shape::Polygon { .. } | Shape::Region { .. } => {
            (TemplateKey::Unique(index), Point { x: Nm(0), y: Nm(0) })
        }
    }
}

/// 多边形化一个模板（Group 按部件逐个多边形化，与证书 Program::new 相同，不做局部合成）；非凸
/// 且有边的模板另返回其边包围盒。
fn template(item: &Item, anchor: Point) -> (Template, Option<EdgeBoxes>) {
    let contours = |item: &Item| polygonize(item).map(|p| p.contours).unwrap_or_default();
    let (parts, local): (Vec<Vec<Vec<ScaledPoint>>>, bool) = match &item.shape {
        Shape::Group { parts, .. } => (
            parts
                .iter()
                .map(|(_, part)| {
                    contours(&Item {
                        polarity: Polarity::Dark,
                        shape: part.clone(),
                        origin: item.origin,
                    })
                })
                .collect(),
            true,
        ),
        _ => (vec![contours(item)], false),
    };
    let points = || parts.iter().flatten().flatten();
    let edges = count(parts.iter().flatten().map(Vec::len).sum());
    let bbox = points()
        .map(|p| BBox::from_point(unscaled(*p)))
        .reduce(BBox::union)
        .map(|b| if local { b } else { shift(b, neg(anchor)) });
    let dx_sum = parts
        .iter()
        .flatten()
        .map(|c| {
            (0..c.len())
                .map(|k| u128::from(c[k].x.abs_diff(c[(k + 1) % c.len()].x)))
                .sum::<u128>()
        })
        .sum();
    let convex = parts.len() == 1
        && parts[0].len() == 1
        && match &item.shape {
            Shape::Circle { .. } | Shape::Stroke { .. } => true,
            Shape::Polygon { .. } => is_convex(&parts[0][0]),
            _ => false,
        };
    let mut intra_crossings = 0u64;
    if let Shape::Group { parts: shapes, .. } = &item.shape {
        let info: Vec<(u64, bool, Option<BBox>)> = parts
            .iter()
            .zip(shapes.iter())
            .map(|(c, (_, s))| {
                let b = c
                    .iter()
                    .flatten()
                    .map(|p| BBox::from_point(unscaled(*p)))
                    .reduce(BBox::union);
                let convex = c.len() == 1
                    && match s {
                        Shape::Circle { .. } | Shape::Stroke { .. } => true,
                        Shape::Polygon { .. } => is_convex(&c[0]),
                        _ => false,
                    };
                (count(c.iter().map(Vec::len).sum()), convex, b)
            })
            .collect();
        for (a, &(ea, ca, ba)) in info.iter().enumerate() {
            for &(eb, cb, bb) in &info[a + 1..] {
                let (Some(ba), Some(bb)) = (ba, bb) else {
                    continue;
                };
                if ba.intersects(bb) {
                    let kappa = if ca && cb {
                        4
                    } else {
                        ea.min(eb).saturating_mul(2)
                    };
                    intra_crossings = intra_crossings.saturating_add(kappa);
                }
            }
        }
    }
    // 坐标超限（None）时与旧口径相同：自身访问 0、per 退回 1（既有的低估路径，合成阶段另有诊断）
    let origin = if local {
        (0, 0)
    } else {
        (
            anchor.x.0.saturating_mul(SCALE_S),
            anchor.y.0.saturating_mul(SCALE_S),
        )
    };
    let (self_visits, profile) =
        template_winding_visits(&parts, origin).unwrap_or((0, RowProfile::Flat(0)));
    let edge_boxes = (!convex)
        .then(|| {
            parts
                .iter()
                .flatten()
                .flat_map(|c| {
                    (0..c.len()).map(move |k| {
                        BBox::from_point(unscaled(c[k]))
                            .union(BBox::from_point(unscaled(c[(k + 1) % c.len()])))
                    })
                })
                .map(|b| if local { b } else { shift(b, neg(anchor)) })
                .collect::<Vec<BBox>>()
        })
        .filter(|boxes| !boxes.is_empty())
        .map(EdgeBoxes::new);
    let t = Template {
        edges,
        dx_sum,
        convex,
        self_visits,
        intra_crossings,
        bbox,
        profile,
    };
    (t, edge_boxes)
}

/// 扫描分段（镜像 i_overlay =9.3.0 `GridLayout::new` / `with_min_max`）：E > 32_000 时
/// col_w = 2^max(1, ⌊log2 x 跨度⌋ − ⌊⌊log2 E⌋ / 2⌋)，F = Σ_图元 ⌈Σ|dx| / col_w⌉；否则 0。
/// boxes 为各图元的绝对包围盒，dx_sums 为各图元的 Σ|dx|。
fn fragments(edges: u64, boxes: &[BBox], dx_sums: impl Iterator<Item = u128>) -> u64 {
    if edges <= OVERLAY_FRAGMENT_MIN_SEGMENTS {
        return 0;
    }
    let Some(span) = boxes
        .iter()
        .copied()
        .reduce(BBox::union)
        .map(|b| (i128::from(b.max.x.0) - i128::from(b.min.x.0)).max(1) as u128)
    else {
        return 0;
    };
    fragments_for(edges, span, dx_sums)
}

fn fragments_for(edges: u64, span: u128, dx_sums: impl Iterator<Item = u128>) -> u64 {
    let max_power = edges.ilog2() / 2;
    let power = span.max(1).ilog2().saturating_sub(max_power).max(1);
    let col_w = 1u128 << power.min(126);
    let f = dx_sums.fold(0u128, |f, dx| f.saturating_add(dx.div_ceil(col_w)));
    u64::try_from(f).unwrap_or(u64::MAX)
}

/// 图元 i 的采样点落在图元 j 包围盒内时的环绕访问：
/// ⌈S_i · A(bbox_i ∩ bbox_j) / A(bbox_i)⌉ · 2 · (R_j + 1)，S = 3·edges；R_j 为 j 的行剖面在
/// bbox_i ∩ bbox_j 的 y 区间上的平均行长（向上取整，[`RowProfile::mean`]，aj 为 j 的锚点），+1 为
/// 叶检查。
fn cross_visits(ti: &Template, bi: BBox, tj: &Template, bj: BBox, aj: Point) -> u64 {
    let s_i = u128::from(ti.edges) * 3;
    let a_i = box_area(bi);
    let ov = intersection(bi, bj);
    let inside = if a_i == 0 {
        s_i
    } else {
        (s_i * box_area(ov)).div_ceil(a_i)
    };
    let per = u128::from(tj.profile.mean(
        ov.min.y.0.saturating_sub(aj.y.0),
        ov.max.y.0.saturating_sub(aj.y.0),
    )) + 1;
    u64::try_from(inside.saturating_mul(2).saturating_mul(per)).unwrap_or(u64::MAX)
}

fn box_area(b: BBox) -> u128 {
    let w = (i128::from(b.max.x.0) - i128::from(b.min.x.0)).max(0) as u128;
    let h = (i128::from(b.max.y.0) - i128::from(b.min.y.0)).max(0) as u128;
    w.saturating_mul(h)
}

fn intersection(a: BBox, b: BBox) -> BBox {
    BBox {
        min: Point {
            x: Nm(a.min.x.0.max(b.min.x.0)),
            y: Nm(a.min.y.0.max(b.min.y.0)),
        },
        max: Point {
            x: Nm(a.max.x.0.min(b.max.x.0)),
            y: Nm(a.max.y.0.min(b.max.y.0)),
        },
    }
}

fn shift(b: BBox, d: Point) -> BBox {
    let add = |p: Point| Point {
        x: Nm(p.x.0.saturating_add(d.x.0)),
        y: Nm(p.y.0.saturating_add(d.y.0)),
    };
    BBox {
        min: add(b.min),
        max: add(b.max),
    }
}

fn neg(p: Point) -> Point {
    Point {
        x: Nm(p.x.0.saturating_neg()),
        y: Nm(p.y.0.saturating_neg()),
    }
}

/// 缩放坐标 → nm（向下取整；SCALE_S = 1 时不变）。
fn unscaled(p: ScaledPoint) -> Point {
    Point {
        x: Nm(p.x.div_euclid(SCALE_S)),
        y: Nm(p.y.div_euclid(SCALE_S)),
    }
}

/// 逆时针轮廓的各转角都不向右转。
fn is_convex(c: &[ScaledPoint]) -> bool {
    let n = c.len();
    (0..n).all(|k| {
        let (a, b, d) = (c[k], c[(k + 1) % n], c[(k + 2) % n]);
        let (ux, uy) = (i128::from(b.x - a.x), i128::from(b.y - a.y));
        let (vx, vy) = (i128::from(d.x - b.x), i128::from(d.y - b.y));
        ux * vy - uy * vx >= 0
    })
}

/// 准入结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    NotWanted,
    Run,
    Refused(Refusal),
}

/// 拒绝原因（needed 为预测 tick / 字节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    LayerTicks { needed: u64 },
    LayerBytes { needed: u64 },
    Package { needed: u64, remaining: u64 },
}

/// 一层的面积 / 线距准入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admission {
    pub area: Verdict,
    pub spacing: Verdict,
}

/// 按阶段准入（纯函数，不计费）：线距只看合成项；面积看合成 + 证书项，合成不可行时面积按同一原因
/// 拒绝。预测只用于单层准入；包级只看已结算的实际工作量（[`settle`]）：meter 仍有余量（> 0）即准入，
/// 耗尽时可行的字段按包级拒绝（needed 为预测 tick：面积为合成 + 证书，线距为合成；remaining 为 0）。
pub fn admit(
    cost: &LayerCost,
    area: bool,
    spacing: bool,
    meter: &WorkMeter,
    limits: &Limits,
) -> Admission {
    let compose_ticks = cost.compose_ticks();
    let compose_refusal = refusal(
        compose_ticks,
        cost.compose_bytes(),
        cost.compose_complete,
        limits,
    );
    let area_ticks = compose_ticks.saturating_add(cost.certificate_ticks());
    let area_refusal = compose_refusal.or(refusal(
        area_ticks,
        cost.compose_bytes()
            .saturating_add(cost.certificate_bytes()),
        cost.certificate_complete,
        limits,
    ));

    let verdict = |wanted: bool, refusal: Option<Refusal>| match (wanted, refusal) {
        (false, _) => Verdict::NotWanted,
        (true, Some(r)) => Verdict::Refused(r),
        (true, None) => Verdict::Run,
    };
    let mut out = Admission {
        area: verdict(area, area_refusal),
        spacing: verdict(spacing, compose_refusal),
    };
    if meter.remaining() == 0 {
        let package = |needed: u64| {
            Verdict::Refused(Refusal::Package {
                needed,
                remaining: 0,
            })
        };
        if out.area == Verdict::Run {
            out.area = package(area_ticks);
        }
        if out.spacing == Verdict::Run {
            out.spacing = package(compose_ticks);
        }
    }
    out
}

/// 层测完后按实际工作量结算包级 tick，口径与权重拟合一致：合成按估计的 E + F + 2X（composed 时；
/// i_overlay 不暴露交点数，[`MEASURE_TICKS_PER_OVERLAY_UNIT`] 按估计量拟合），证书按
/// [`MEASURE_TICKS_PER_CERT_EDGE`]·(E + X_cert) + [`MEASURE_TICKS_PER_WINDING_VISIT`]·
/// [`CertStats::work`]（cert 为证书运行时的实际计数，含闸门触发时停止前的计数）。meter 只计到剩余
/// 为止（耗尽后的层按包级拒绝）；返回未截断的结算 tick。
pub fn settle(
    cost: &LayerCost,
    composed: bool,
    cert: Option<&CertStats>,
    meter: &mut WorkMeter,
) -> u64 {
    let compose = if composed { cost.compose_ticks() } else { 0 };
    let certificate = cert.map_or(0, |s| {
        MEASURE_TICKS_PER_CERT_EDGE
            .saturating_mul(cost.cert_edges())
            .saturating_add(MEASURE_TICKS_PER_WINDING_VISIT.saturating_mul(s.work()))
    });
    let ticks = compose.saturating_add(certificate);
    let charged = meter.charge(ticks.min(meter.remaining()));
    debug_assert!(charged.is_ok());
    ticks
}

/// 单层上限：tick 先于字节判定；估计不完整（早退）时部分值必已越线，按 tick 记。
fn refusal(ticks: u64, bytes: u64, complete: bool, limits: &Limits) -> Option<Refusal> {
    if ticks > limits.layer_ticks {
        Some(Refusal::LayerTicks { needed: ticks })
    } else if bytes > limits.layer_bytes {
        Some(Refusal::LayerBytes { needed: bytes })
    } else if !complete {
        Some(Refusal::LayerTicks { needed: ticks })
    } else {
        None
    }
}

/// 半径 r（nm）的整圆离散阶数 N。
fn order(r_nm: i64) -> u64 {
    u64::from(flatten_order(r_nm.saturating_mul(SCALE_S)).n)
}

/// 圆弧在半径 r 的离散阶数下扫过的网格方向数（整圆为 N）。
fn arc_steps(arc: &Arc, r_nm: i64) -> u64 {
    let n = flatten_order(r_nm.saturating_mul(SCALE_S)).n;
    if arc.full_circle {
        return u64::from(n);
    }
    count(arc_grid_steps(arc, n).len())
}

/// ⌈v / 2⌉（v 取绝对值）。
fn half_up(v: i64) -> i64 {
    let v = v.saturating_abs();
    v / 2 + v % 2
}

/// 圆弧起止半径的较大者，向上取整（nm）。
fn arc_r_hi(arc: &Arc) -> i64 {
    let r2 = dist2(arc.start, arc.center).max(dist2(arc.end, arc.center));
    i64::try_from(isqrt_floor_ceil(r2).1).unwrap_or(i64::MAX)
}

fn dist2(p: Point, c: Point) -> u128 {
    let dx = (i128::from(p.x.0) - i128::from(c.x.0)).unsigned_abs();
    let dy = (i128::from(p.y.0) - i128::from(c.y.0)).unsigned_abs();
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc as Shared;

    use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
    use copperlens_geom::expand::{Exposure, GroupKey, Item, ItemOrigin, Shape, WorkMeter};
    use copperlens_geom::flatten::{flatten_order, grid_dir};
    use copperlens_geom::polygon::polygonize;
    use copperlens_model::attrs::AttrSetId;
    use copperlens_model::graphics::{
        ApertureTransform, Arc, ArcDir, Contour, DCode, Polarity, RegionValidity, Segment, SrcPos,
    };
    use copperlens_model::nm::{Nm, Point};

    use super::{
        admit, fragments, fragments_for, layer_cost, layer_cost_counted, settle,
        shape_vertex_bound, template, template_key, LayerCost, Limits, Refusal, Verdict,
    };
    use crate::load::synthetic_kind;
    use crate::measure::certificate::{certify_stats, CertStats};
    use crate::measure::config::{
        CERT_WORK_MAX, MEASURE_BYTES_PER_OVERLAY_UNIT, MEASURE_LAYER_BYTES_MAX,
        MEASURE_LAYER_TICKS_MAX, MEASURE_TICKS_PER_CERT_EDGE, MEASURE_TICKS_PER_WINDING_VISIT,
    };

    const MM: i64 = 1_000_000;

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn pos() -> SrcPos {
        SrcPos {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            col: 1,
        }
    }

    fn item(shape: Shape) -> Item {
        Item {
            polarity: Polarity::Dark,
            origin: ItemOrigin {
                object: 0,
                instance: 0,
                pos: pos(),
                aperture: None,
                kind: synthetic_kind(&shape),
                attrs: AttrSetId::EMPTY,
                block: None,
            },
            shape,
        }
    }

    fn circle(x: i64, y: i64, d: i64) -> Shape {
        Shape::Circle {
            center: pt(x, y),
            diameter: Nm(d),
        }
    }

    fn stroke(from: (i64, i64), to: (i64, i64), w: i64) -> Shape {
        Shape::Stroke {
            from: pt(from.0, from.1),
            to: pt(to.0, to.1),
            width: Nm(w),
        }
    }

    /// 半径 r、1024 网格方向 k 上的点（整数运算）。
    fn on_circle(cx: i64, cy: i64, r: i64, k: u32) -> Point {
        let (c, s) = grid_dir(k);
        let q = |v: i64| i64::try_from((i128::from(r) * i128::from(v)) >> 62).expect("in range");
        pt(cx + q(c), cy + q(s))
    }

    /// 圆心 (0, 0)、半径 r、从网格方向 k0 逆时针扫到 k1（1024 网格）的圆弧 stroke；
    /// k1 − k0 = 1024 时为整圆。
    fn arc_stroke(r: i64, k0: u32, k1: u32, w: i64) -> Shape {
        let full = k1 - k0 >= 1024;
        Shape::ArcStroke {
            arc: Arc {
                start: on_circle(0, 0, r, k0),
                end: on_circle(0, 0, r, if full { k0 } else { k1 }),
                center: pt(0, 0),
                dir: ArcDir::Ccw,
                full_circle: full,
            },
            width: Nm(w),
        }
    }

    fn polygon(points: &[(i64, i64)]) -> Shape {
        Shape::Polygon {
            vertices: points.iter().map(|&(x, y)| pt(x, y)).collect(),
        }
    }

    fn region(start: Point, segments: Vec<Segment>) -> Shape {
        Shape::Region {
            contours: vec![Contour {
                start,
                segments,
                pos: pos(),
            }],
            validity: RegionValidity::Valid,
        }
    }

    /// 圆心 (0, 0)、半径 r、由 k 段 G03 组成的圆形 region（分点取 1024 网格方向 ⌊j·1024 / k⌋）。
    fn arc_region(r: i64, k: u32) -> Shape {
        let at = |j: u32| on_circle(0, 0, r, j * 1024 / k);
        let segments = (0..k)
            .map(|j| {
                Segment::Arc(Arc {
                    start: at(j),
                    end: at((j + 1) % k),
                    center: pt(0, 0),
                    dir: ArcDir::Ccw,
                    full_circle: false,
                })
            })
            .collect();
        region(at(0), segments)
    }

    /// 100 个顶点的星形（凹）region，半径在 r 与 r/2 间交替。
    fn star_region(cx: i64, cy: i64, r: i64) -> Shape {
        let at = |j: u32| {
            let rr = if j.is_multiple_of(2) { r } else { r / 2 };
            on_circle(cx, cy, rr, j * 1024 / 100)
        };
        region(
            at(0),
            (1..=100)
                .map(|j| Segment::Line { to: at(j % 100) })
                .collect(),
        )
    }

    fn group(at: (i64, i64), parts: &Shared<[(Exposure, Shape)]>) -> Shape {
        Shape::Group {
            key: GroupKey {
                aperture: DCode(10),
                transform: ApertureTransform::IDENTITY,
            },
            at: pt(at.0, at.1),
            parts: parts.clone(),
        }
    }

    fn macro_parts() -> Shared<[(Exposure, Shape)]> {
        Shared::from(vec![
            (Exposure::On, circle(0, 0, MM)),
            (Exposure::On, circle(300_000, 0, MM)),
            (Exposure::Off, circle(150_000, 0, 200_000)),
            (
                Exposure::On,
                polygon(&[(0, 0), (800_000, 0), (800_000, 400_000), (0, 400_000)]),
            ),
        ])
    }

    /// 测试用的一组形状（模板边数与解析上界共用）。
    fn shapes() -> Vec<Shape> {
        vec![
            circle(1_000, 2_000, 600_000),
            circle(-5 * MM, 7 * MM, 50 * MM),
            stroke((0, 0), (3 * MM, 0), 250_000),
            stroke((0, 0), (2 * MM, 2 * MM), 200_000),
            stroke((123_456, -7_890), (4_567_891, 2_345_678), 150_000),
            arc_stroke(10 * MM, 0, 128, 200_000),
            arc_stroke(3 * MM, 28, 284, 300_000),
            arc_stroke(5 * MM, 85, 597, 250_000),
            arc_stroke(2 * MM, 0, 1024, 200_000),
            polygon(&[(0, 0), (MM, 0), (MM, MM), (0, MM)]),
            polygon(&[
                (0, 0),
                (2 * MM, 0),
                (2 * MM, 2 * MM),
                (MM, MM / 2),
                (0, 2 * MM),
            ]),
            arc_region(4 * MM, 7),
            region(
                pt(0, 0),
                vec![
                    Segment::Line { to: pt(4 * MM, 0) },
                    Segment::Arc(Arc {
                        start: pt(4 * MM, 0),
                        end: pt(4 * MM, 2 * MM),
                        center: pt(4 * MM, MM),
                        dir: ArcDir::Ccw,
                        full_circle: false,
                    }),
                    Segment::Line { to: pt(0, 2 * MM) },
                    Segment::Line { to: pt(0, 0) },
                ],
            ),
            group((7 * MM, -3 * MM), &macro_parts()),
        ]
    }

    /// polygonize 的全部轮廓顶点数（Group 按部件逐个多边形化）。
    fn polygonize_vertices(whole: &Item) -> u64 {
        let count = |it: &Item| -> u64 {
            polygonize(it)
                .expect("polygonize")
                .contours
                .iter()
                .map(|c| c.len() as u64)
                .sum()
        };
        match &whole.shape {
            Shape::Group { parts, .. } => parts.iter().map(|(_, p)| count(&item(p.clone()))).sum(),
            _ => count(whole),
        }
    }

    fn template_edges(it: &Item) -> u64 {
        let (_, anchor) = template_key(0, &it.shape);
        template(it, anchor).0.edges
    }

    #[test]
    fn template_edges_equal_polygonize() {
        for shape in shapes() {
            let it = item(shape);
            let expected = polygonize_vertices(&it);
            assert!(expected > 0, "{:?}", it.shape);
            assert_eq!(template_edges(&it), expected, "{:?}", it.shape);
        }
    }

    #[test]
    fn vertex_bound_covers_polygonize() {
        for shape in shapes() {
            let it = item(shape);
            let edges = template_edges(&it);
            let bound = shape_vertex_bound(&it.shape);
            assert!(bound >= edges, "{bound} < {edges}: {:?}", it.shape);
        }
    }

    #[test]
    fn arc_bound_counts_sweep_not_full_circle() {
        let quarter = shape_vertex_bound(&arc_stroke(10 * MM, 0, 128, 200_000));
        let full = shape_vertex_bound(&arc_stroke(10 * MM, 0, 1024, 200_000));
        assert!(quarter <= full / 4 + 16, "{quarter} vs {full}");
        let n = u64::from(flatten_order(10 * MM).n);
        let ring = shape_vertex_bound(&arc_region(10 * MM, 100));
        assert!(ring * 10 <= 11 * n + 2000, "{ring} vs n = {n}");
    }

    #[test]
    fn fragments_mirror_grid_layout() {
        let items: Vec<Item> = (0..100)
            .map(|k| item(stroke((0, k * MM), (100 * MM, k * MM), 50_000)))
            .collect();
        let cost = layer_cost(&items, false, &Limits::UNBOUNDED);
        assert!(cost.edges <= 32_000, "{}", cost.edges);
        assert_eq!(cost.fragments, 0);
        assert_eq!(fragments(32_000, &[], std::iter::empty()), 0);
        // E = 2^20、x 跨度 2^26 → col_w = 2^(26 − 10) = 2^16；一条 dx = 2^20 的边 → 16 段
        assert_eq!(
            fragments_for(1 << 20, 1 << 26, [1u128 << 20].into_iter()),
            16
        );
    }

    #[test]
    fn crossings_use_convexity() {
        let two = [item(circle(0, 0, MM)), item(circle(300_000, 0, MM))];
        let cost = layer_cost(&two, true, &Limits::UNBOUNDED);
        assert_eq!((cost.crossings, cost.cert_crossings), (4, 4));

        let mixed = [item(circle(0, 0, MM)), item(star_region(200_000, 0, MM))];
        let e: Vec<u64> = mixed.iter().map(template_edges).collect();
        assert!(e[1] >= 100, "{e:?}");
        let cost = layer_cost(&mixed, true, &Limits::UNBOUNDED);
        assert_eq!(cost.crossings, 2 * e[0].min(e[1]));
        assert_eq!(cost.cert_crossings, cost.crossings);
    }

    #[test]
    fn group_counts_per_flash_and_per_key() {
        let parts = macro_parts();
        let flashes = |n: i64| -> Vec<Item> {
            (0..n)
                .map(|k| item(group((k * 10 * MM, 0), &parts)))
                .collect()
        };
        let one = layer_cost(&flashes(1), true, &Limits::UNBOUNDED);
        let five = layer_cost(&flashes(5), true, &Limits::UNBOUNDED);
        assert!(one.cert_crossings > 0 && one.winding_self > 0, "{one:?}");
        assert_eq!(five.edges, 5 * one.edges);
        assert_eq!(five.winding_self, 5 * one.winding_self);
        assert_eq!(five.cert_crossings, 5 * one.cert_crossings);
        assert_eq!(five.crossings, one.crossings);
        assert_eq!((one.winding_cross, five.winding_cross), (0, 0));
    }

    /// n 条竖直 C0.05 × 100 mm 走线，X 步长 0.1 mm（与 gen-measure-cost.sh stripes 同形）。
    fn stripes(n: i64) -> Vec<Item> {
        (0..n)
            .map(|k| item(stroke((k * 100_000, 0), (k * 100_000, 100 * MM), 50_000)))
            .collect()
    }

    /// 与 gen-measure-cost.sh zig 同形：pads 个 C0.6 焊盘与 segs 段 C0.2 锯齿走线。
    fn zig(segs: i64, pads: i64) -> Vec<Item> {
        let mut cols = 0;
        while cols * cols < pads {
            cols += 1;
        }
        let mut items: Vec<Item> = (0..pads)
            .map(|p| item(circle((p % cols) * MM, -5 * MM - (p / cols) * MM, 600_000)))
            .collect();
        let (mut x, mut y, mut up, mut last) = (0, 0, false, (0, 0));
        for s in 0..segs {
            if s % 200 == 0 {
                y = (s / 200) * 600_000;
                x = 0;
                up = false;
                last = (0, y);
            }
            if s % 2 == 0 {
                x += MM;
            } else {
                x += 200_000;
                up = !up;
            }
            let next = (x, y + if up { 200_000 } else { 0 });
            items.push(item(stroke(last, next, 200_000)));
            last = next;
        }
        items
    }

    /// (预测 W_self + W_cross, 实测 winding_visits + leaf_checks)。
    fn predicted_and_actual(items: &[Item]) -> (u64, u64) {
        let cost = layer_cost(items, true, &Limits::UNBOUNDED);
        let composed = compose_layer(
            items,
            &ComposeOptions {
                layer_path: "t.gbr".to_owned(),
                region_fill: None,
            },
        );
        let shapes = composed.shapes.known().expect("shapes");
        let (_, stats) = certify_stats(items, None, shapes);
        (cost.winding(), stats.winding_visits + stats.leaf_checks)
    }

    #[test]
    fn winding_self_matches_certificate_counter() {
        let (pred, actual) = predicted_and_actual(&stripes(200));
        eprintln!(
            "stripes 200: predicted {pred} actual {actual} ratio {}‰",
            u128::from(pred) * 1000 / u128::from(actual).max(1)
        );
        assert!(4 * pred.abs_diff(actual) <= actual, "{pred} vs {actual}");

        let (pred, actual) = predicted_and_actual(&zig(200, 30));
        eprintln!(
            "zig 200 30: predicted {pred} actual {actual} ratio {}‰",
            u128::from(pred) * 1000 / u128::from(actual).max(1)
        );
        // 用户裁定放宽（S1 第四轮 CP-FIT，ISS-20261218-009）：原判据 5·pred ≥ 4·actual（≥ 0.8）。
        // 局部平均行长口径下 inside 按面积比例低估锯齿端点样本，实测 604‰；放宽到 ≥ 0.5 留余量。
        // 只削弱 DoS 余量、不影响正确性（证书闸门按实际计数兜底）；收紧方向见该 issue。
        assert!(2 * pred as u128 >= actual as u128, "{pred} vs {actual}");
    }

    /// KiCad 式 fractured 铺铜：外框 outer 逆时针，按 holes 的顺序（调用方按中心 y 降序给出，桥接线
    /// 不穿过其他孔）从左边 x = outer.0 沿 y = 孔中心桥接到矩形孔，顺时针绕孔一周后原路返回。
    fn fractured(outer: (i64, i64, i64, i64), holes: &[(i64, i64, i64, i64)]) -> Shape {
        let (x0, y0, x1, y1) = outer;
        let mut to = vec![pt(x1, y0), pt(x1, y1), pt(x0, y1)];
        for &(hx0, hy0, hx1, hy1) in holes {
            let yc = (hy0 + hy1) / 2;
            to.extend([
                pt(x0, yc),
                pt(hx0, yc),
                pt(hx0, hy1),
                pt(hx1, hy1),
                pt(hx1, hy0),
                pt(hx0, hy0),
                pt(hx0, yc),
                pt(x0, yc),
            ]);
        }
        to.push(pt(x0, y0));
        region(
            pt(x0, y0),
            to.into_iter().map(|to| Segment::Line { to }).collect(),
        )
    }

    #[test]
    fn nonconvex_crossings_need_edge_box_contact() {
        let pour = fractured(
            (0, 0, 10 * MM, 10 * MM),
            &[(4 * MM, 4 * MM, 6 * MM, 6 * MM)],
        );
        // 完全落在孔内、不接触任何孔边（含桥接线）包围盒的走线
        let inside = [
            item(pour.clone()),
            item(stroke(
                (4_600_000, 4_600_000),
                (5_400_000, 5_400_000),
                200_000,
            )),
        ];
        let cost = layer_cost(&inside, true, &Limits::UNBOUNDED);
        assert_eq!((cost.crossings, cost.cert_crossings), (0, 0), "{cost:?}");
        // 压住孔的左边
        let pressing = [
            item(pour),
            item(stroke(
                (3_500_000, 4_800_000),
                (4_500_000, 4_800_000),
                200_000,
            )),
        ];
        let e: Vec<u64> = pressing.iter().map(template_edges).collect();
        let cost = layer_cost(&pressing, true, &Limits::UNBOUNDED);
        assert_eq!(cost.crossings, 2 * e[0].min(e[1]), "{e:?} {cost:?}");
        assert_eq!(cost.cert_crossings, cost.crossings);
    }

    #[test]
    fn cross_visits_use_local_row_length() {
        // 20 mm 见方，顶边为 200 个高 0.2 mm 的锯齿：y ∈ [19.8, 20] mm 有约 400 条边，其余只有两条竖边
        let (w, h, d, teeth) = (20 * MM, 20 * MM - 200_000, 200_000, 200);
        let step = w / teeth;
        let mut segments = vec![
            Segment::Line { to: pt(w, 0) },
            Segment::Line { to: pt(w, h) },
        ];
        for j in 0..teeth {
            let x = w - j * step;
            segments.push(Segment::Line {
                to: pt(x - step / 2, h + d),
            });
            segments.push(Segment::Line {
                to: pt(x - step, h),
            });
        }
        segments.push(Segment::Line { to: pt(0, 0) });
        let comb = region(pt(0, 0), segments);
        let cross = |y: i64| {
            let items = [
                item(comb.clone()),
                item(stroke((5 * MM, y), (6 * MM, y), 200_000)),
            ];
            layer_cost(&items, true, &Limits::UNBOUNDED).winding_cross
        };
        let (sparse, dense) = (cross(5 * MM), cross(h + d / 2));
        eprintln!("winding_cross sparse {sparse} dense {dense}");
        assert!(2 * sparse <= dense, "{sparse} vs {dense}");
    }

    #[test]
    fn pour_cross_visits_not_underestimated() {
        // 4 条 C0.2 走线（y = 2/4/6/8 mm）与 2 个 C0.6 过孔，铺铜在它们周围各有一个 clearance 孔
        let tracks = [8 * MM, 6 * MM, 4 * MM, 2 * MM];
        let vias = [(5 * MM, 5 * MM), (5 * MM, 3 * MM)];
        let track_hole = |y: i64| (700_000, y - 300_000, 9_300_000, y + 300_000);
        let via_hole = |(x, y): (i64, i64)| (x - 500_000, y - 500_000, x + 500_000, y + 500_000);
        let holes = [
            track_hole(tracks[0]),
            track_hole(tracks[1]),
            via_hole(vias[0]),
            track_hole(tracks[2]),
            via_hole(vias[1]),
            track_hole(tracks[3]),
        ];
        let mut items = vec![item(fractured((0, 0, 10 * MM, 10 * MM), &holes))];
        items.extend(
            tracks
                .iter()
                .map(|&y| item(stroke((MM, y), (9 * MM, y), 200_000))),
        );
        items.extend(vias.iter().map(|&(x, y)| item(circle(x, y, 600_000))));
        let cost = layer_cost(&items, true, &Limits::UNBOUNDED);
        assert_eq!(cost.crossings, 0, "{cost:?}");
        let (pred, actual) = predicted_and_actual(&items);
        eprintln!(
            "pour: predicted {pred} actual {actual} ratio {}‰",
            u128::from(pred) * 1000 / u128::from(actual).max(1)
        );
        assert!(5 * pred as u128 >= 4 * actual as u128, "{pred} vs {actual}");
    }

    #[test]
    fn stripes_certificate_ticks_per_edge_at_least_twice_zig() {
        let cs = layer_cost(&stripes(200), true, &Limits::UNBOUNDED);
        let cz = layer_cost(&zig(2000, 0), true, &Limits::UNBOUNDED);
        eprintln!(
            "stripes: {} ticks / {} edges {cs:?}; zig: {} ticks / {} edges {cz:?}",
            cs.certificate_ticks(),
            cs.edges,
            cz.certificate_ticks(),
            cz.edges
        );
        assert!(
            cs.certificate_ticks() as u128 * cz.edges as u128
                >= 2 * cz.certificate_ticks() as u128 * cs.edges as u128
        );
    }

    #[test]
    fn gap1_cost_under_half_layer_cap() {
        let mut items: Vec<Item> = Vec::new();
        for j in 0..100 {
            for i in 0..100 {
                items.push(item(circle(i * MM, j * MM, 600_000)));
            }
        }
        for k in 0..134 {
            items.push(item(stroke(
                (0, k * 700_000),
                (99 * MM, k * 700_000),
                250_000,
            )));
        }
        let c = layer_cost(&items, true, &Limits::DEFAULT);
        eprintln!(
            "GAP-1: {c:?} compose {} + certificate {} ticks, {} + {} bytes",
            c.compose_ticks(),
            c.certificate_ticks(),
            c.compose_bytes(),
            c.certificate_bytes()
        );
        assert!(c.compose_complete && c.certificate_complete);
        assert!(c.compose_ticks() + c.certificate_ticks() < MEASURE_LAYER_TICKS_MAX / 2);
        assert!(c.compose_bytes() + c.certificate_bytes() < MEASURE_LAYER_BYTES_MAX / 2);
    }

    /// 合成 tick 为 t、证书 tick 为 0 的完整成本（edges = 1）。
    fn unit_cost() -> LayerCost {
        LayerCost {
            edges: 1,
            compose_complete: true,
            certificate_complete: true,
            ..LayerCost::default()
        }
    }

    #[test]
    fn admit_separates_area_and_spacing() {
        let cost = LayerCost {
            edges: 1_000,
            winding_self: u64::MAX / 4,
            ..unit_cost()
        };
        assert!(cost.compose_ticks() <= MEASURE_LAYER_TICKS_MAX);
        let meter = WorkMeter::new(u64::MAX);
        let both = admit(&cost, true, true, &meter, &Limits::DEFAULT);
        assert!(matches!(
            both.area,
            Verdict::Refused(Refusal::LayerTicks { .. })
        ));
        assert_eq!(both.spacing, Verdict::Run);
        // admit 不计费：包级按实际结算（settle）
        assert_eq!(meter.used(), 0);

        let meter = WorkMeter::new(u64::MAX);
        let area_only = admit(&cost, true, false, &meter, &Limits::DEFAULT);
        assert!(matches!(area_only.area, Verdict::Refused(_)));
        assert_eq!(area_only.spacing, Verdict::NotWanted);
        assert_eq!(meter.used(), 0);
    }

    #[test]
    fn package_ticks_scale_with_copper_layers() {
        // P(n) = max(69e9, n × 14e9)：1–4 层不变，5 层起按层数线性
        let p = |n| Limits::DEFAULT.package_ticks_for(n);
        for n in 0..=4 {
            assert_eq!(p(n), 69_000_000_000, "n={n}");
        }
        assert_eq!(p(5), 70_000_000_000);
        assert_eq!(p(8), 112_000_000_000);
        assert_eq!(Limits::UNBOUNDED.package_ticks_for(8), u64::MAX);
    }

    #[test]
    fn package_admits_while_settled_work_remains() {
        let cost = unit_cost();
        let t = cost.compose_ticks();
        // 与“上限 500 / 1000、每层 400”同比例：单层 5t/4、包级 5t/2、每层结算 t
        let limits = Limits {
            layer_ticks: 5 * t / 4,
            layer_bytes: u64::MAX,
            package_ticks: 5 * t / 2,
            package_ticks_per_layer: 0,
            cert_work_max: u64::MAX,
        };
        let mut meter = WorkMeter::new(limits.package_ticks_for(3));
        for _ in 0..3 {
            assert_eq!(
                admit(&cost, false, true, &meter, &limits).spacing,
                Verdict::Run
            );
            assert_eq!(settle(&cost, true, None, &mut meter), t);
        }
        // 第 3 层的结算被截到剩余的 t/2
        assert_eq!(meter.used(), 5 * t / 2);
        assert_eq!(
            admit(&cost, false, true, &meter, &limits).spacing,
            Verdict::Refused(Refusal::Package {
                needed: t,
                remaining: 0,
            })
        );
        assert_eq!(meter.used(), 5 * t / 2);
    }

    #[test]
    fn settle_charges_actual_certificate_work() {
        // 预测的环绕访问很大，结算只看证书的实际计数
        let cost = LayerCost {
            edges: 1_000,
            cert_crossings: 20,
            winding_self: u64::MAX / 4,
            ..unit_cost()
        };
        let w = 123_456;
        let stats = CertStats {
            winding_visits: w,
            ..CertStats::default()
        };
        let expected = cost.compose_ticks()
            + MEASURE_TICKS_PER_CERT_EDGE * (1_000 + 20)
            + MEASURE_TICKS_PER_WINDING_VISIT * w;

        let mut meter = WorkMeter::new(u64::MAX);
        assert_eq!(settle(&cost, true, Some(&stats), &mut meter), expected);
        assert_eq!(meter.used(), expected);

        // 包级剩余不足：只计到剩余，返回值不截断
        let mut meter = WorkMeter::new(expected / 2);
        assert_eq!(settle(&cost, true, Some(&stats), &mut meter), expected);
        assert_eq!(meter.used(), expected / 2);
        assert_eq!(meter.remaining(), 0);

        // 未合成、未跑证书：不计费；只合成：只计合成
        let mut meter = WorkMeter::new(u64::MAX);
        assert_eq!(settle(&cost, false, None, &mut meter), 0);
        assert_eq!(settle(&cost, true, None, &mut meter), cost.compose_ticks());
        assert_eq!(meter.used(), cost.compose_ticks());
    }

    #[test]
    fn early_exit_bounds_pair_enumeration() {
        let items: Vec<Item> = (0..60)
            .flat_map(|j| (0..60).map(move |i| item(circle(i * 10_000, j * 10_000, 50 * MM))))
            .collect();
        let (cost, pairs) = layer_cost_counted(&items, true, &Limits::DEFAULT);
        assert!(!cost.compose_complete);
        assert!(
            pairs <= MEASURE_LAYER_BYTES_MAX / (8 * MEASURE_BYTES_PER_OVERLAY_UNIT) + 3600,
            "{pairs}"
        );
    }

    #[test]
    fn cert_work_max_within_time_target() {
        assert!(
            CERT_WORK_MAX as u128 * MEASURE_TICKS_PER_WINDING_VISIT as u128
                <= MEASURE_LAYER_TICKS_MAX as u128 * 3 / 2
        );
    }
}
