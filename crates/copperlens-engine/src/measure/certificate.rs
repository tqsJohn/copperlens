//! copper_area 的事后证书（AREA_BOUND_KIND=certified，S-D 选定的 C4）。所有者：TASK-016
//!
//! 证书只用 compose 的输入多边形与输出形状，判定布尔引擎的取整位移不超过 d（nm）：
//!
//! - 精确结果：输入多边形按文件顺序组成的“程序”——点 p 属于铜，当且仅当覆盖 p 的图元中下标最大者
//!   为 Dark（Dark run 并入、Clear run 挖去，所以只有最后一个覆盖它的 run 起作用）；图元覆盖 =
//!   其多边形的 NonZero 环绕数非零（region 按所用填充规则），Group 为最后一个覆盖 p 的部件是 On。
//!   点取输入顶点 / 边中点沿边方向与法向的符号扰动（ε、ε²），环绕数精确判定（S-D 的 C3 采样法）；
//! - C3：每条输出边的两端都在 d 内贴近同一条共线输入段（凸性保证整条边都在 d 内）；精确边界上的
//!   每个采样点（输入顶点、边中点，所在边两侧填充不同）都在某条输出边的 d 内；
//! - C4：C3，且每个输出顶点在 d 内贴近一个角点候选：精确边界上的输入顶点，或两条真正相交的输入边
//!   （精确布尔结果的每个角点只能是二者之一）。
//!
//! [`certify`] 直接求出满足以上全部条件的最小 d（逐项取所需距离的最大值，坐标加倍后中点为整数，
//! 距离比较为精确整数运算）；超过 [`CERT_D_MAX_NM`]、坐标超出 2^60 或输入无法还原时返回 None，
//! 调用方把该层降级为 empirical。
//!
//! 以下三项只删去不可能成为最小值的候选，或把超过 CAP2 的距离统一饱和，结论与 d 不变：
//!
//! - 线段索引（`SegIndex`）把长斜线段切成包围盒较短边 ≤ SEG_CHUNK2 的块，每块用保守整数包围盒
//!   外扩 CAP2 登记：距线段 ≤ CAP2 的点必在某一块的外扩盒内，所以不漏检；长斜线的包围盒不再覆盖
//!   大片无关区域；
//! - 距离饱和（`dist_cap`）：ceil 距离与 CAP2 + 1 取小。d > CERT_D_MAX_NM ⇔ 所需距离 > CAP2，
//!   饱和与 min / max 归约可交换，所以通过与否及 d 不变；包围盒外 CAP2 以远的点不做开方；
//! - C4 只保留距离 ≤ CAP2 且小于当前最优的候选线段，按 (距离, 编号) 排序后两两检测：一对的值为
//!   二者距离的较大者，排序后为内层距离，≥ 当前最优即可 break；所需距离一旦超过 CAP2 立即返回 None。

use std::borrow::Cow;
use std::cmp::Ordering;

use copperlens_geom::boolean::compose::RegionFill;
use copperlens_geom::distance::{point_point_dist2, point_seg_dist2, DistBound};
use copperlens_geom::expand::{Exposure, Item, Shape};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{polygonize, ScaledPoint, ScaledShape, SCALE_S};
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::{div_ceil, div_floor};

use super::spacing::region_needs_fill;

pub use super::config::CERT_D_MAX_NM;

/// 加倍坐标的绝对值上限：差值与叉积都留在 i128 内。
const COORD_LIMIT: i64 = 1 << 61;

/// 加倍后的搜索半径。
const CAP2: i64 = 2 * CERT_D_MAX_NM * SCALE_S;

/// 饱和距离：所需距离 > CAP2 时统一记为它（`dist_cap`）。
const SATURATED: u128 = CAP2 as u128 + 1;

/// 线段索引的分块长度（加倍坐标单位，按 min(|dx|, |dy|) 计；SCALE_S = 1 时约 32.8 µm）。
const SEG_CHUNK2: i64 = 1 << 16;

/// 一个线段索引因分块多出的条目数上限：坐标极大的长线段（对抗输入）按 SEG_CHUNK2 切块会无界
/// 增长，超出时把块长加倍（块长不影响结论，只影响误命中数）。
const CHUNKS_EXTRA_MAX: u64 = 1 << 20;

type Pt = (i64, i64);
type Seg = (Pt, Pt);

/// 输入多边形的一个叶子：一个图元（或 Group 的一个部件）的全部边。
struct Leaf {
    item: u32,
    /// Group 部件的序号与曝光；普通图元为 None。
    part: Option<(u32, Exposure)>,
    even_odd: bool,
    edges: Vec<Seg>,
    bbox: BBox,
    /// 边数较多时按 y 分桶。
    rows: Option<Buckets>,
}

/// 证书的输入：叶子与各图元的极性。
struct Program {
    leaves: Vec<Leaf>,
    dark: Vec<bool>,
    index: ItemIndex,
}

/// 证书的确定性计数器（性能回归断言与工作量闸门用，不依赖计时）。只在调用粒度累加，不进入逐边
/// 内层循环。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CertStats {
    /// C4 检查过的输出顶点数。
    pub output_vertices: u64,
    /// C4 中各输出顶点的候选输入线段数（按线段去重）之和。
    pub seg_hits: u64,
    /// C4 中 crosses 的调用次数。
    pub cross_tests: u64,
    /// C3 精确边界判定（on_boundary）的调用次数。
    pub samples: u64,
    /// 环绕访问：每次 Leaf::winding 所遍历的边数（行桶或全部边）之和。
    pub winding_visits: u64,
    /// 叶检查：每次 fill 所检查的候选叶数之和。
    pub leaf_checks: u64,
}

impl CertStats {
    /// 证书实际访问型工作量：环绕访问 + 叶检查 + C4 候选命中（工作量闸门的计数单位）。
    pub fn work(&self) -> u64 {
        self.winding_visits
            .saturating_add(self.leaf_checks)
            .saturating_add(self.seg_hits)
    }
}

/// [`certify_budgeted`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertOutcome {
    /// C4 在 d（nm）内成立。
    Holds(i64),
    /// 证书不成立（d 超过 CERT_D_MAX_NM、坐标超限或输入无法还原）。
    Fails,
    /// 实际工作量超过 work_max，证书在中途停止（不是证书失败）。
    WorkExceeded,
}

/// 证书计数器与工作量上限。
struct Meter {
    stats: CertStats,
    work_max: u64,
    exceeded: bool,
}

impl Meter {
    /// 工作量已超过上限（记下，供调用方区分“超限”与“证书失败”）。
    fn over(&mut self) -> bool {
        self.exceeded = self.stats.work() > self.work_max;
        self.exceeded
    }
}

/// 求 C4 成立的最小 d（nm）。items 为 compose 的输入（按文件顺序），region_fill 为该层的
/// region_fill 覆盖，shapes 为 compose 的输出。
pub fn certify(
    items: &[Item],
    region_fill: Option<RegionFill>,
    shapes: &[ScaledShape],
) -> Option<i64> {
    certify_stats(items, region_fill, shapes).0
}

/// 与 [`certify`] 相同，另返回 C4 段的计数器。
pub fn certify_stats(
    items: &[Item],
    region_fill: Option<RegionFill>,
    shapes: &[ScaledShape],
) -> (Option<i64>, CertStats) {
    let (outcome, stats) = certify_budgeted(items, region_fill, shapes, u64::MAX);
    match outcome {
        CertOutcome::Holds(d) => (Some(d), stats),
        CertOutcome::Fails | CertOutcome::WorkExceeded => (None, stats),
    }
}

/// 与 [`certify_stats`] 相同，但实际工作量（[`CertStats::work`]）超过 work_max 时立即停止并返回
/// [`CertOutcome::WorkExceeded`]（每次 on_boundary 之后与 C4 每个输出顶点之后检查）。
pub fn certify_budgeted(
    items: &[Item],
    region_fill: Option<RegionFill>,
    shapes: &[ScaledShape],
    work_max: u64,
) -> (CertOutcome, CertStats) {
    let mut meter = Meter {
        stats: CertStats::default(),
        work_max,
        exceeded: false,
    };
    let d = certify_counted(items, region_fill, shapes, &mut meter);
    let outcome = match d {
        _ if meter.exceeded => CertOutcome::WorkExceeded,
        Some(d) => CertOutcome::Holds(d),
        None => CertOutcome::Fails,
    };
    (outcome, meter.stats)
}

fn certify_counted(
    items: &[Item],
    region_fill: Option<RegionFill>,
    shapes: &[ScaledShape],
    meter: &mut Meter,
) -> Option<i64> {
    let program = Program::new(items, region_fill)?;
    let output = output_segments(shapes)?;
    let input: Vec<Seg> = program
        .leaves
        .iter()
        .flat_map(|l| l.edges.iter().copied())
        .collect();

    let out_index = SegIndex::new(output.clone())?;
    let mut need: u128 = 0;
    let mut corners: Vec<Pt> = Vec::new();

    // C3 第二部分：精确边界上的采样点贴近输出；同时收集角点候选（精确边界上的输入顶点）
    for leaf in &program.leaves {
        let near = program.index.intersecting(leaf.bbox);
        for &(a, b) in &leaf.edges {
            let e = (b.0 - a.0, b.1 - a.1);
            let back = (-e.0, -e.1);
            let mid = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
            for (q, v, vertex) in [(a, e, true), (b, back, true), (mid, e, false)] {
                let edge = program.on_boundary(&near, q, v, &mut meter.stats)?;
                if meter.over() {
                    return None;
                }
                if !edge {
                    continue;
                }
                if vertex {
                    corners.push(q);
                }
                // nearest 只返回 ≤ CAP2 的距离
                need = need.max(out_index.nearest(q)?);
            }
        }
    }

    // C3 第一部分：输出边贴近同一条共线输入段
    let runs = SegIndex::new(collinear_runs(&input))?;
    for &(a, b) in &output {
        let mut best: Option<u128> = None;
        for i in runs.near(a) {
            let s = runs.segs[i];
            let d = dist_cap(a, s)?.max(dist_cap(b, s)?);
            best = Some(best.map_or(d, |x| x.min(d)));
        }
        need = need.max(best?);
        if need > CAP2 as u128 {
            return None;
        }
    }

    // C4：输出顶点贴近角点候选或两条真正相交的输入边
    corners.sort_unstable();
    corners.dedup();
    let corner_index = SegIndex::new(corners.iter().map(|&c| (c, c)).collect())?;
    let seg_index = SegIndex::new(input)?;
    let mut near: Vec<(u128, usize)> = Vec::new();
    for &(v, _) in &output {
        let stats = &mut meter.stats;
        stats.output_vertices += 1;
        let mut best: Option<u128> = None;
        for i in corner_index.near(v) {
            let d = dist_cap(v, corner_index.segs[i])?;
            best = Some(best.map_or(d, |x| x.min(d)));
        }
        // 只有距离 ≤ CAP2 且小于当前最优的线段可能改进 best
        near.clear();
        for i in seg_index.near(v) {
            stats.seg_hits += 1;
            let d = dist_cap(v, seg_index.segs[i])?;
            if d <= CAP2 as u128 && best.is_none_or(|b| d < b) {
                near.push((d, i));
            }
        }
        near.sort_unstable();
        // 一对的值为 max(de, df) = df（升序）；≥ best 的对不会改进
        for (k, &(de, i)) in near.iter().enumerate() {
            if best.is_some_and(|b| de >= b) {
                break;
            }
            for &(df, j) in &near[k + 1..] {
                if best.is_some_and(|b| df >= b) {
                    break;
                }
                stats.cross_tests += 1;
                if crosses(seg_index.segs[i], seg_index.segs[j]) {
                    best = Some(df);
                    break;
                }
            }
        }
        if meter.over() {
            return None;
        }
        need = need.max(best?);
        if need > CAP2 as u128 {
            return None;
        }
    }

    // 加倍坐标下的距离 ≤ 2d ⇔ d ≥ ⌈need / 2⌉
    let d = i64::try_from(need.div_ceil(2)).ok()?;
    let d_nm = d.div_euclid(SCALE_S) + i64::from(d.rem_euclid(SCALE_S) != 0);
    (d_nm <= CERT_D_MAX_NM).then_some(d_nm)
}

impl Program {
    fn new(items: &[Item], region_fill: Option<RegionFill>) -> Option<Program> {
        let mut leaves = Vec::new();
        for (i, item) in (0u32..).zip(items) {
            match &item.shape {
                Shape::Group { at, parts, .. } => {
                    let at = (at.x.0.checked_mul(SCALE_S)?, at.y.0.checked_mul(SCALE_S)?);
                    for ((exposure, part), p) in parts.iter().zip(0u32..) {
                        let local = Item {
                            polarity: Polarity::Dark,
                            shape: part.clone(),
                            origin: item.origin,
                        };
                        let contours = polygonize(&local).ok()?.contours;
                        leaves.extend(Leaf::new(i, Some((p, *exposure)), false, &contours, at)?);
                    }
                }
                Shape::Region { validity, .. } => {
                    // 与 compose 相同：只有需要 region_fill 的 region 才按覆盖填充或丢弃
                    let fill = match region_fill {
                        Some(fill) if region_needs_fill(item, *validity)? => fill,
                        _ => RegionFill::NonZero,
                    };
                    let even_odd = match fill {
                        RegionFill::NonZero => false,
                        RegionFill::EvenOdd => true,
                        RegionFill::Skip => continue,
                    };
                    let contours = polygonize(item).ok()?.contours;
                    leaves.extend(Leaf::new(i, None, even_odd, &contours, (0, 0))?);
                }
                _ => {
                    let contours = polygonize(item).ok()?.contours;
                    leaves.extend(Leaf::new(i, None, false, &contours, (0, 0))?);
                }
            }
        }
        let boxes: Vec<BBox> = leaves.iter().map(|l| l.bbox).collect();
        Some(Program {
            dark: items.iter().map(|i| i.polarity == Polarity::Dark).collect(),
            index: ItemIndex::new(&boxes),
            leaves,
        })
    }

    /// 精确结果在 q + εu + ε²w（ε → 0+）处是否为铜。near 为包围盒可能含 q 的叶子。
    fn fill(&self, near: &[u32], q: Pt, u: Pt, w: Pt, stats: &mut CertStats) -> Option<bool> {
        stats.leaf_checks += near.len() as u64;
        let mut covering: Vec<(u32, Option<(u32, Exposure)>)> = Vec::new();
        for &li in near {
            let leaf = &self.leaves[li as usize];
            if !contains(leaf.bbox, q) {
                continue;
            }
            let wn = leaf.winding(q, u, w, &mut stats.winding_visits)?;
            let inside = if leaf.even_odd { wn % 2 != 0 } else { wn != 0 };
            if inside {
                covering.push((leaf.item, leaf.part));
            }
        }
        // 下标大的图元在后；同一 Group 内部件序号大的在后
        covering
            .sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.map(|p| p.0).cmp(&a.1.map(|p| p.0))));
        let mut last_item = None;
        for (item, part) in covering {
            if last_item == Some(item) {
                continue;
            }
            last_item = Some(item);
            match part {
                None | Some((_, Exposure::On)) => return Some(self.dark[item as usize]),
                Some((_, Exposure::Off)) => {}
            }
        }
        Some(false)
    }

    /// q 在方向 v 的边上，且该边两侧紧邻 q 处的填充不同。near 为包围盒与 q 所在叶子相交的叶子
    /// （较多时改为按点查询，结果相同：fill 只看包围盒含 q 的叶子）。
    fn on_boundary(&self, near: &[u32], q: Pt, v: Pt, stats: &mut CertStats) -> Option<bool> {
        stats.samples += 1;
        let n = (-v.1, v.0);
        let near = sample_near(&self.index, near, q);
        Some(self.fill(&near, q, v, n, stats)? != self.fill(&near, q, v, (-n.0, -n.1), stats)?)
    }
}

/// on_boundary 的候选叶：near（与 q 所在叶包围盒相交的叶）较多（> 64）时改为按点查询，结果相同
/// （fill 只看包围盒含 q 的叶子）。
fn sample_near<'a>(index: &ItemIndex, near: &'a [u32], q: Pt) -> Cow<'a, [u32]> {
    if near.len() > 64 {
        Cow::Owned(index.intersecting(point_box(q)))
    } else {
        Cow::Borrowed(near)
    }
}

/// 模板的行剖面：纵坐标 y 处证书 winding 在该模板各叶上要遍历的边数（[`Leaf::visits`]）沿 y 的
/// 分布，供成本预检估计跨叶环绕访问（[`RowProfile::mean`]）。坐标为模板相对（减去锚点）、加倍后的
/// 缩放坐标。
#[derive(Debug, Clone)]
pub(super) enum RowProfile {
    /// 每一行都是同一个值：只有 1 个不分桶（≤ 32 边）的叶时为其边数；没有边时为 0。
    Flat(u64),
    /// 均匀分箱：第 k 箱为 [lo + k·width, lo + (k + 1)·width)，箱值取箱中心处各叶 visits 之和；
    /// prefix[k] 为前 k 箱之和（饱和），prefix.len() = 箱数 + 1。
    Binned {
        lo: i64,
        width: i64,
        prefix: Vec<u64>,
    },
}

impl RowProfile {
    /// 模板相对 y ∈ [y0_nm, y1_nm]（nm，越出剖面时夹到首 / 末箱）上的平均行长，向上取整。
    pub(super) fn mean(&self, y0_nm: i64, y1_nm: i64) -> u64 {
        match self {
            RowProfile::Flat(e) => *e,
            RowProfile::Binned { lo, width, prefix } => {
                let n = prefix.len().saturating_sub(1).max(1);
                let bin = |y: i64| {
                    let v = y.saturating_mul(SCALE_S).saturating_mul(2);
                    let k = (i128::from(v) - i128::from(*lo)).div_euclid(i128::from(*width));
                    usize::try_from(k.max(0)).map_or(n - 1, |k| k.min(n - 1))
                };
                let (k0, k1) = (bin(y0_nm), bin(y1_nm));
                let (k0, k1) = (k0.min(k1), k0.max(k1));
                let sum = prefix[k1 + 1].saturating_sub(prefix[k0]);
                sum.div_ceil(count(k1 - k0 + 1))
            }
        }
    }
}

/// 叶子集合的行剖面（[`RowProfile`]）：箱数 n = clamp(Σ 叶边数, 1, BUCKETS_MAX)，lo / hi 为全部叶
/// 包围盒的 y 最小 / 最大，width 与 [`Buckets::new`] 同一公式；第 k 箱的值为箱中心 c 落在其包围盒
/// y 范围内的各叶的 visits(c) 之和。存储的 lo 平移 −2·origin_y（模板相对）。
fn row_profile(leaves: &[Leaf], origin_y: i64) -> RowProfile {
    match leaves {
        [] => return RowProfile::Flat(0),
        [leaf] if leaf.rows.is_none() => return RowProfile::Flat(count(leaf.edges.len())),
        _ => {}
    }
    let edges: usize = leaves.iter().map(|l| l.edges.len()).sum();
    let n = edges.clamp(1, BUCKETS_MAX);
    let lo = leaves.iter().map(|l| l.bbox.min.y.0).min().unwrap_or(0);
    let hi = leaves.iter().map(|l| l.bbox.max.y.0).max().unwrap_or(0);
    let (lo128, n128) = (i128::from(lo), n as i128);
    let width = (i128::from(hi) - lo128 + n128).div_euclid(n128).max(1);
    // 第 k 箱中心 = lo + k·width + width / 2；叶覆盖的箱为中心落在 [min.y, max.y] 内的连续一段
    let first = |y: i64| (i128::from(y) - lo128 - width / 2 + width - 1).div_euclid(width);
    let last = |y: i64| (i128::from(y) - lo128 - width / 2).div_euclid(width);
    let mut bins = vec![0u64; n];
    for leaf in leaves {
        let k0 = first(leaf.bbox.min.y.0).max(0);
        let k1 = last(leaf.bbox.max.y.0).min(n128 - 1);
        for k in k0..=k1 {
            let c = lo128 + k * width + width / 2;
            // c ∈ [min.y, max.y] ⊂ i64
            let v = leaf.visits(i64::try_from(c).unwrap_or(i64::MAX));
            bins[k as usize] = bins[k as usize].saturating_add(v);
        }
    }
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0u64);
    let mut sum = 0u64;
    for v in bins {
        sum = sum.saturating_add(v);
        prefix.push(sum);
    }
    RowProfile::Binned {
        lo: lo.saturating_sub(origin_y.saturating_mul(2)),
        width: i64::try_from(width).unwrap_or(i64::MAX),
        prefix,
    }
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// 把一个模板（单个图元的轮廓，或一个 Group 全部部件各自的轮廓）当作孤立的一次 flash，模拟证书
/// C3 对其每个采样点（每条边的 a、b、中点，坐标加倍）调用 on_boundary 时两次 fill 的工作量：
/// 叶检查数（候选叶数）+ 环绕访问数（包围盒含采样点的各叶在该点行桶中的边数），返回二者之和 × 2，
/// 以及在同一组叶上建的模板行剖面（[`RowProfile`]，origin 为模板锚点的缩放坐标，剖面坐标减去它）。
/// 与证书共用 Leaf::new、Buckets 与候选叶规则（单一来源）；成本预检按 flash 次数累加。坐标超限时
/// None；没有非零长度边时为 Some((0, Flat(0)))。
pub(super) fn template_winding_visits(
    parts: &[Vec<Vec<ScaledPoint>>],
    origin: (i64, i64),
) -> Option<(u64, RowProfile)> {
    let mut leaves = Vec::new();
    for contours in parts {
        leaves.extend(Leaf::new(0, None, false, contours, (0, 0))?);
    }
    let profile = row_profile(&leaves, origin.1);
    let boxes: Vec<BBox> = leaves.iter().map(|l| l.bbox).collect();
    let index = ItemIndex::new(&boxes);
    let mut work = 0u64;
    for leaf in &leaves {
        let near = index.intersecting(leaf.bbox);
        for &(a, b) in &leaf.edges {
            let mid = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
            for q in [a, b, mid] {
                let near = sample_near(&index, &near, q);
                work = work.saturating_add(near.len() as u64);
                for &li in near.iter() {
                    let other = &leaves[li as usize];
                    if contains(other.bbox, q) {
                        work = work.saturating_add(other.visits(q.1));
                    }
                }
            }
        }
    }
    Some((work.saturating_mul(2), profile))
}

impl Leaf {
    /// 叶子的边（平移 at、坐标加倍）；没有非零长度边时为 None 项（返回 Some(None)），坐标超限时 None。
    fn new(
        item: u32,
        part: Option<(u32, Exposure)>,
        even_odd: bool,
        contours: &[Vec<ScaledPoint>],
        at: Pt,
    ) -> Option<Option<Leaf>> {
        let mut edges = Vec::new();
        for contour in contours {
            let pts = contour
                .iter()
                .map(|p| double((p.x.checked_add(at.0)?, p.y.checked_add(at.1)?)))
                .collect::<Option<Vec<Pt>>>()?;
            let n = pts.len();
            for k in 0..n {
                let (a, b) = (pts[k], pts[(k + 1) % n]);
                if a != b {
                    edges.push((a, b));
                }
            }
        }
        if edges.is_empty() {
            return Some(None);
        }
        let bbox = edges
            .iter()
            .map(|&(a, b)| seg_box((a, b)))
            .reduce(BBox::union)?;
        let rows = (edges.len() > 32).then(|| {
            let ranges: Vec<(i128, i128)> = edges
                .iter()
                .map(|&(a, b)| (i128::from(a.1.min(b.1)), i128::from(a.1.max(b.1))))
                .collect();
            Buckets::new(&ranges)
        });
        Some(Some(Leaf {
            item,
            part,
            even_odd,
            edges,
            bbox,
            rows,
        }))
    }

    /// q + εu + ε²w 处的环绕数（向右的水平射线，向上穿过记 +1、向下穿过记 −1）。visits 加上
    /// 本次遍历的边数。
    fn winding(&self, q: Pt, u: Pt, w: Pt, visits: &mut u64) -> Option<i64> {
        let mut wn = 0i64;
        let mut visit = |&(a, b): &Seg| -> Option<()> {
            let (ab, bb) = (below(a.1, q, u, w), below(b.1, q, u, w));
            if ab == bb {
                return Some(());
            }
            match (ab, orient_perturbed(a, b, q, u, w)?) {
                (true, Ordering::Greater) => wn += 1,
                (false, Ordering::Less) => wn -= 1,
                _ => {}
            }
            Some(())
        };
        *visits += self.visits(q.1);
        match self.rows.as_ref().map(|rows| rows.at(q.1)) {
            Some(row) => {
                for &i in row {
                    visit(&self.edges[i as usize])?;
                }
            }
            None => {
                for s in &self.edges {
                    visit(s)?;
                }
            }
        }
        Some(wn)
    }

    /// 纵坐标 y 处 winding 要遍历的边数（所在行桶的长度；不分桶时为全部边）。
    fn visits(&self, y: i64) -> u64 {
        self.rows
            .as_ref()
            .map_or(self.edges.len(), |rows| rows.at(y).len()) as u64
    }
}

fn double(p: Pt) -> Option<Pt> {
    let ok = |v: i64| v.checked_mul(2).filter(|d| d.abs() <= COORD_LIMIT);
    Some((ok(p.0)?, ok(p.1)?))
}

fn output_segments(shapes: &[ScaledShape]) -> Option<Vec<Seg>> {
    let mut out = Vec::new();
    for contour in shapes
        .iter()
        .flat_map(|s| std::iter::once(&s.outer).chain(&s.holes))
    {
        let pts = contour
            .iter()
            .map(|p| double((p.x, p.y)))
            .collect::<Option<Vec<Pt>>>()?;
        let n = pts.len();
        for k in 0..n {
            let (a, b) = (pts[k], pts[(k + 1) % n]);
            if a != b {
                out.push((a, b));
            }
        }
    }
    Some(out)
}

fn to_point(p: Pt) -> Point {
    Point {
        x: Nm(p.0),
        y: Nm(p.1),
    }
}

fn point_box(p: Pt) -> BBox {
    BBox::from_point(to_point(p))
}

fn seg_box((a, b): Seg) -> BBox {
    point_box(a).union(point_box(b))
}

fn contains(b: BBox, q: Pt) -> bool {
    b.min.x.0 <= q.0 && q.0 <= b.max.x.0 && b.min.y.0 <= q.1 && q.1 <= b.max.y.0
}

fn scaled(p: Pt) -> ScaledPoint {
    ScaledPoint { x: p.0, y: p.1 }
}

/// 点到线段距离（加倍坐标）的 ceil。
fn dist_ceil(p: Pt, (a, b): Seg) -> Option<u128> {
    let d2 = if a == b {
        point_point_dist2(scaled(p), scaled(a))?
    } else {
        point_seg_dist2(scaled(p), scaled(a), scaled(b))?
    };
    d2.bound(1).map(|b: DistBound| b.ceil)
}

/// ceil 距离饱和到 CAP2 + 1：p 到 s 包围盒的 Chebyshev 距离 > CAP2 时，距离必然 > CAP2，不做开方。
fn dist_cap(p: Pt, s: Seg) -> Option<u128> {
    let gap = |v: i64, a: i64, b: i64| (a.min(b) - v).max(v - a.max(b)).max(0);
    if gap(p.0, s.0 .0, s.1 .0).max(gap(p.1, s.0 .1, s.1 .1)) > CAP2 {
        return Some(SATURATED);
    }
    Some(dist_ceil(p, s)?.min(SATURATED))
}

/// 线段按块长 len 切成的块数：⌈min(|dx|, |dy|) / len⌉，至少 1。每块包围盒的较短边约为 len（向外
/// 取整再多 1），盒内的点沿该方向到线段的距离不超过它，所以误命中只在线段两侧约 len + CAP2 的带内；
/// 轴向线段的包围盒本来就很薄，不切块。
fn chunk_count((a, b): Seg, len: i64) -> u64 {
    let span = (b.0 - a.0).unsigned_abs().min((b.1 - a.1).unsigned_abs());
    span.div_ceil(len.unsigned_abs()).max(1)
}

/// 块长：SEG_CHUNK2，分块多出的条目超过 CHUNKS_EXTRA_MAX 时逐次加倍（块长 ≥ 2^62 时每条线段只有
/// 一块，循环必然结束）。
fn chunk_len(segs: &[Seg]) -> i64 {
    let extra = |len: i64| {
        segs.iter()
            .fold(0u64, |n, &s| n.saturating_add(chunk_count(s, len) - 1))
    };
    let mut len = SEG_CHUNK2;
    while extra(len) > CHUNKS_EXTRA_MAX {
        len *= 2;
    }
    len
}

/// 按分块包围盒（扩大 CAP2）索引的线段，查询 CAP2 内的候选。owner[k] 为第 k 块所属线段的编号。
struct SegIndex {
    segs: Vec<Seg>,
    owner: Vec<u32>,
    index: ItemIndex,
}

impl SegIndex {
    /// 第 j 块（共 m 块）的端点为 a + (b − a)·j/m 与 a + (b − a)·(j + 1)/m，包围盒向外取整；
    /// 坐标超出 i64 时 None。
    fn new(segs: Vec<Seg>) -> Option<SegIndex> {
        let len = chunk_len(&segs);
        let mut boxes = Vec::with_capacity(segs.len());
        let mut owner = Vec::with_capacity(segs.len());
        for (i, &(a, b)) in (0u32..).zip(&segs) {
            let m = i128::from(chunk_count((a, b), len));
            if m == 1 {
                boxes.push(inflate(seg_box((a, b)), CAP2));
                owner.push(i);
                continue;
            }
            // 第 j 个分点的坐标 × m
            let at =
                |j: i128, a: i64, b: i64| i128::from(a) * m + (i128::from(b) - i128::from(a)) * j;
            let lo = |u: i128, v: i128| i64::try_from(div_floor(u.min(v), m)?).ok();
            let hi = |u: i128, v: i128| i64::try_from(div_ceil(u.max(v), m)?).ok();
            for j in 0..m {
                let (x0, x1) = (at(j, a.0, b.0), at(j + 1, a.0, b.0));
                let (y0, y1) = (at(j, a.1, b.1), at(j + 1, a.1, b.1));
                let chunk = point_box((lo(x0, x1)?, lo(y0, y1)?))
                    .union(point_box((hi(x0, x1)?, hi(y0, y1)?)));
                boxes.push(inflate(chunk, CAP2));
                owner.push(i);
            }
        }
        Some(SegIndex {
            index: ItemIndex::new(&boxes),
            owner,
            segs,
        })
    }

    /// 某一块的外扩包围盒含 p 的线段编号（去重、升序：块按线段顺序连续登记）。
    fn near(&self, p: Pt) -> impl Iterator<Item = usize> {
        let mut hits = self.index.intersecting(point_box(p));
        for k in &mut hits {
            *k = self.owner[*k as usize];
        }
        hits.dedup();
        hits.into_iter().map(|i| i as usize)
    }

    /// p 到 CAP2 内最近线段的距离（ceil）；没有时为 None。
    fn nearest(&self, p: Pt) -> Option<u128> {
        let mut best: Option<u128> = None;
        for i in self.near(p) {
            let d = dist_cap(p, self.segs[i])?;
            best = Some(best.map_or(d, |x| x.min(d)));
        }
        best.filter(|&d| d <= CAP2 as u128)
    }
}

/// 叶子边数 > 32 时按 y 均匀分桶，桶数 = clamp(边数, 1, BUCKETS_MAX)。这是上一版计划
/// （run-283fedbb3949）TASK-016 的实现取值，用于限制内存与单桶长度，不是 spike 结论。
const BUCKETS_MAX: usize = 4096;

/// 单轴均匀分桶：每一项登记在其区间覆盖的全部桶中（桶数 ≤ BUCKETS_MAX）。
struct Buckets {
    lo: i128,
    width: i128,
    lists: Vec<Vec<u32>>,
}

impl Buckets {
    fn new(ranges: &[(i128, i128)]) -> Buckets {
        let lo = ranges.iter().map(|r| r.0).min().unwrap_or(0);
        let hi = ranges.iter().map(|r| r.1).max().unwrap_or(0);
        let n = ranges.len().clamp(1, BUCKETS_MAX) as i128;
        let width = (hi - lo + n).div_euclid(n).max(1);
        let mut lists = vec![Vec::new(); n as usize];
        for (i, r) in (0u32..).zip(ranges) {
            for k in (r.0 - lo) / width..=(r.1 - lo) / width {
                lists[k as usize].push(i);
            }
        }
        Buckets { lo, width, lists }
    }

    fn at(&self, v: i64) -> &[u32] {
        let k = (i128::from(v) - self.lo).div_euclid(self.width);
        usize::try_from(k)
            .ok()
            .and_then(|k| self.lists.get(k))
            .map_or(&[], Vec::as_slice)
    }
}

/// y < (q + εu + ε²w).y
fn below(y: i64, q: Pt, u: Pt, w: Pt) -> bool {
    match y.cmp(&q.1) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => u.1 > 0 || (u.1 == 0 && w.1 > 0),
    }
}

fn diff(a: Pt, b: Pt) -> (i128, i128) {
    (
        i128::from(a.0) - i128::from(b.0),
        i128::from(a.1) - i128::from(b.1),
    )
}

/// q + εu + ε²w 相对有向直线 a → b 的一侧。
fn orient_perturbed(a: Pt, b: Pt, q: Pt, u: Pt, w: Pt) -> Option<Ordering> {
    let (ex, ey) = diff(b, a);
    let cross = |(x, y): (i128, i128)| ex.checked_mul(y)?.checked_sub(ey.checked_mul(x)?);
    for t in [
        diff(q, a),
        (i128::from(u.0), i128::from(u.1)),
        (i128::from(w.0), i128::from(w.1)),
    ] {
        match cross(t)?.cmp(&0) {
            Ordering::Equal => continue,
            o => return Some(o),
        }
    }
    Some(Ordering::Equal)
}

fn side(a: Pt, b: Pt, p: Pt) -> i128 {
    let (ex, ey) = diff(b, a);
    let (wx, wy) = diff(p, a);
    (ex * wy - ey * wx).signum()
}

/// e 与 f 的内部恰好交于一点（无公共端点、不共线重叠）。
fn crosses(e: Seg, f: Seg) -> bool {
    side(e.0, e.1, f.0) * side(e.0, e.1, f.1) < 0 && side(f.0, f.1, e.0) * side(f.0, f.1, e.1) < 0
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// 共线且重叠或首尾相接的线段合并成的最长段。
fn collinear_runs(segs: &[Seg]) -> Vec<Seg> {
    type Run = ((i64, i64, i128), i128, Pt, i128, Pt);
    let mut items: Vec<Run> = segs
        .iter()
        .map(|&(a, b)| {
            let (mut dx, mut dy) = (b.0 - a.0, b.1 - a.1);
            let g = gcd(dx.unsigned_abs(), dy.unsigned_abs()) as i64;
            (dx, dy) = (dx / g, dy / g);
            if dx < 0 || (dx == 0 && dy < 0) {
                (dx, dy) = (-dx, -dy);
            }
            let line = i128::from(dx) * i128::from(a.1) - i128::from(dy) * i128::from(a.0);
            let t = |p: Pt| i128::from(dx) * i128::from(p.0) + i128::from(dy) * i128::from(p.1);
            let (ta, tb) = (t(a), t(b));
            if ta <= tb {
                ((dx, dy, line), ta, a, tb, b)
            } else {
                ((dx, dy, line), tb, b, ta, a)
            }
        })
        .collect();
    items.sort_by_key(|x| (x.0, x.1));
    let mut runs: Vec<Run> = Vec::new();
    for it in items {
        if let Some(last) = runs.last_mut() {
            if last.0 == it.0 && it.1 <= last.3 {
                if it.3 > last.3 {
                    (last.3, last.4) = (it.3, it.4);
                }
                continue;
            }
        }
        runs.push(it);
    }
    runs.into_iter().map(|r| (r.2, r.4)).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn crossing_and_runs() {
        assert!(crosses(((0, 0), (10, 0)), ((5, -1), (5, 1))));
        assert!(!crosses(((0, 0), (10, 0)), ((5, 0), (5, 1))));
        assert!(!crosses(((0, 0), (10, 0)), ((2, 0), (12, 0))));
        let runs = collinear_runs(&[
            ((0, 0), (4, 0)),
            ((4, 0), (9, 0)),
            ((12, 0), (10, 0)),
            ((0, 1), (3, 1)),
        ]);
        assert_eq!(
            runs,
            vec![((0, 0), (9, 0)), ((10, 0), (12, 0)), ((0, 1), (3, 1))]
        );
    }

    #[test]
    fn dist_cap_matches_ceil_up_to_cap() {
        let diag: Seg = ((0, 0), (1_000, 1_000));
        let flat: Seg = ((-100, 0), (100, 0));
        let cases: [(Pt, Seg); 10] = [
            // 垂足在内部、距离无理：3/√2
            ((3, 0), diag),
            ((500, 500 + CAP2), diag),
            // 端点距离
            ((-3, -4), diag),
            ((1_006, 1_008), diag),
            // 恰为 CAP2 与 CAP2 + 1
            ((0, CAP2), flat),
            ((0, -(CAP2 + 1)), flat),
            ((100 + CAP2, 0), flat),
            // 包围盒 Chebyshev 距离 ≤ CAP2，欧氏距离 > CAP2
            ((-100 - CAP2 + 1, CAP2 - 1), flat),
            // 远处点与退化线段
            ((1 << 40, -(1 << 40)), diag),
            ((CAP2 / 2, CAP2 / 2), ((0, 0), (0, 0))),
        ];
        for (p, s) in cases {
            let expected = dist_ceil(p, s).map(|d| d.min(CAP2 as u128 + 1));
            assert_eq!(dist_cap(p, s), expected, "{p:?} {s:?}");
        }
        assert_eq!(dist_cap((0, CAP2), flat), Some(CAP2 as u128));
        assert_eq!(dist_cap((0, CAP2 + 1), flat), Some(SATURATED));
    }

    #[test]
    fn chunked_seg_index_no_false_negatives() {
        let n = 10 * SEG_CHUNK2;
        let segs: Vec<Seg> = vec![
            ((0, 0), (n + 3, n + 3)),
            ((-n / 2, -7 * SEG_CHUNK2), (2 * n + 11, -7 * SEG_CHUNK2)),
            ((3 * n, 0), (3 * n + 30, 40)),
        ];
        assert_eq!(chunk_len(&segs), SEG_CHUNK2);
        let index = SegIndex::new(segs.clone()).expect("in range");
        // 只有长斜线切块（⌈(10·SEG_CHUNK2 + 3) / SEG_CHUNK2⌉ = 11 块），水平线段与短线段各 1 块
        assert_eq!(index.index.len(), 11 + 1 + 1);
        let step = SEG_CHUNK2 / 7;
        for (i, &(a, b)) in segs.iter().enumerate() {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.abs().max(dy.abs());
            // 整数近似法向：(−dy, dx) 按较长分量归一
            let normal = |k: i64| (-dy * k / len, dx * k / len);
            for t in (0..=len).step_by(step as usize).chain([len]) {
                let base = (a.0 + dx * t / len, a.1 + dy * t / len);
                for ox in -CAP2..=CAP2 {
                    for oy in -CAP2..=CAP2 {
                        let p = (base.0 + ox, base.1 + oy);
                        if dist_ceil(p, (a, b)).is_some_and(|d| d <= CAP2 as u128) {
                            assert!(index.near(p).any(|j| j == i), "seg {i} missed at {p:?}");
                        }
                    }
                }
                for side in [-1, 1] {
                    let (nx, ny) = normal(side * (2 * SEG_CHUNK2 + 1));
                    let p = (base.0 + nx, base.1 + ny);
                    assert!(
                        dist_ceil(p, (a, b)).is_some_and(|d| d > 2 * SEG_CHUNK2 as u128),
                        "{p:?}"
                    );
                    assert!(
                        !index.near(p).any(|j| j == i),
                        "seg {i} hit far away at {p:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn chunking_is_bounded_for_huge_segments() {
        let far = 1i64 << 60;
        let segs: Vec<Seg> = vec![((-far, -far), (far, far)), ((0, 0), (SEG_CHUNK2, 0))];
        let len = chunk_len(&segs);
        assert!(len > SEG_CHUNK2);
        let extra: u64 = segs.iter().map(|&s| chunk_count(s, len) - 1).sum();
        assert!(extra <= CHUNKS_EXTRA_MAX, "{extra}");
    }

    /// 两个相交的 C1.0 flash 与一条 C0.25 走线：(图元, compose 输出)。
    pub(in crate::measure) fn small_layer() -> (Vec<Item>, Vec<ScaledShape>) {
        use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
        use copperlens_geom::expand::ItemOrigin;
        use copperlens_model::attrs::AttrSetId;
        use copperlens_model::graphics::SrcPos;

        use crate::load::synthetic_kind;

        let item = |shape: Shape| Item {
            polarity: Polarity::Dark,
            origin: ItemOrigin {
                object: 0,
                instance: 0,
                pos: SrcPos {
                    byte_start: 0,
                    byte_end: 0,
                    line: 1,
                    col: 1,
                },
                aperture: None,
                kind: synthetic_kind(&shape),
                attrs: AttrSetId::EMPTY,
                block: None,
            },
            shape,
        };
        let p = |x: i64, y: i64| Point { x: Nm(x), y: Nm(y) };
        let items = vec![
            item(Shape::Circle {
                center: p(0, 0),
                diameter: Nm(1_000_000),
            }),
            item(Shape::Circle {
                center: p(400_000, 0),
                diameter: Nm(1_000_000),
            }),
            item(Shape::Stroke {
                from: p(0, 0),
                to: p(3_000_000, 1_000_000),
                width: Nm(250_000),
            }),
        ];
        let composed = compose_layer(
            &items,
            &ComposeOptions {
                layer_path: "t.gbr".to_owned(),
                region_fill: None,
            },
        );
        let shapes = composed.shapes.known().expect("shapes").clone();
        (items, shapes)
    }

    #[test]
    fn certify_budgeted_reports_work_exceeded() {
        let (items, shapes) = small_layer();
        let (outcome, stats) = certify_budgeted(&items, None, &shapes, 10);
        assert_eq!(outcome, CertOutcome::WorkExceeded);
        assert!(stats.work() > 10);

        let (d, full) = certify_stats(&items, None, &shapes);
        let (outcome, unbounded) = certify_budgeted(&items, None, &shapes, u64::MAX);
        let d = d.expect("certificate holds");
        assert_eq!(outcome, CertOutcome::Holds(d));
        assert_eq!(certify(&items, None, &shapes), Some(d));
        assert_eq!(unbounded, full);
        assert_eq!(unbounded.work(), full.work());
        assert!(full.samples > 0 && full.winding_visits > 0 && full.leaf_checks > 0);
    }

    /// 0..w × 0..h 的矩形，顶边换成 teeth 个高 d 的锯齿（逆时针）。
    fn comb(w: i64, h: i64, d: i64, teeth: i64) -> Vec<ScaledPoint> {
        let step = w / teeth;
        let mut pts = vec![
            ScaledPoint { x: 0, y: 0 },
            ScaledPoint { x: w, y: 0 },
            ScaledPoint { x: w, y: h },
        ];
        for j in 0..teeth {
            let x = w - j * step;
            pts.push(ScaledPoint {
                x: x - step / 2,
                y: h + d,
            });
            pts.push(ScaledPoint { x: x - step, y: h });
        }
        pts
    }

    #[test]
    fn row_profile_mean_equals_bucket_average() {
        // 103 条边、y 跨度 2·10.2 mm：width ≫ 2n（PC2-06）
        let contour = comb(10_000_000, 10_000_000, 200_000, 50);
        let leaf = Leaf::new(0, None, false, std::slice::from_ref(&contour), (0, 0))
            .expect("in range")
            .expect("edges");
        let rows = leaf.rows.as_ref().expect("bucketed");
        let n = rows.lists.len();
        assert!(n > 32, "{n}");
        let (_, profile) = template_winding_visits(&[vec![contour]], (0, 0)).expect("in range");
        let RowProfile::Binned { lo, width, prefix } = &profile else {
            panic!("{profile:?}");
        };
        assert_eq!(prefix.len(), n + 1);
        assert!(*width >= 2 * n as i64, "{width}");
        let visits: u64 = (0..n as i64)
            .map(|k| leaf.visits(lo + k * width + width / 2))
            .sum();
        let lengths: u64 = rows.lists.iter().map(|l| l.len() as u64).sum();
        let (y0, y1) = (leaf.bbox.min.y.0 / 2, leaf.bbox.max.y.0 / 2);
        let mean = profile.mean(y0, y1);
        assert_eq!(mean, visits.div_ceil(n as u64));
        assert_eq!(mean, lengths.div_ceil(n as u64));
        // 区间越出剖面时夹到首 / 末箱；顺序无关
        assert_eq!(profile.mean(i64::MIN, i64::MAX), mean);
        assert_eq!(profile.mean(y1, y0), mean);
        // 锯齿带（顶部）的平均行长远大于下方只有两条竖边的部分
        assert_eq!(profile.mean(1_000_000, 2_000_000), 2);
        assert!(profile.mean(10_050_000, 10_150_000) >= 100);
        // 锚点平移：剖面为模板相对坐标
        let moved = contour_shift(&comb(10_000_000, 10_000_000, 200_000, 50), 3_000_000);
        let (_, shifted) =
            template_winding_visits(&[vec![moved]], (0, 3_000_000)).expect("in range");
        assert_eq!(shifted.mean(1_000_000, 2_000_000), 2);
        assert_eq!(
            shifted.mean(10_050_000, 10_150_000),
            profile.mean(10_050_000, 10_150_000)
        );
    }

    fn contour_shift(c: &[ScaledPoint], dy: i64) -> Vec<ScaledPoint> {
        c.iter()
            .map(|p| ScaledPoint {
                x: p.x,
                y: p.y + dy,
            })
            .collect()
    }

    #[test]
    fn row_profile_flat_for_small_leaf() {
        let square = vec![
            ScaledPoint { x: 0, y: 0 },
            ScaledPoint { x: 1_000, y: 0 },
            ScaledPoint { x: 1_000, y: 1_000 },
            ScaledPoint { x: 0, y: 1_000 },
        ];
        let (_, profile) = template_winding_visits(&[vec![square]], (0, 0)).expect("in range");
        assert!(matches!(profile, RowProfile::Flat(4)), "{profile:?}");
        for (y0, y1) in [
            (0, 1_000),
            (-5_000, 5_000),
            (300, 300),
            (i64::MIN, i64::MAX),
        ] {
            assert_eq!(profile.mean(y0, y1), 4);
        }
    }

    #[test]
    fn row_profile_flat_zero_without_edges() {
        let p = ScaledPoint { x: 7, y: 9 };
        let (work, profile) =
            template_winding_visits(&[vec![vec![p, p, p]], vec![]], (0, 0)).expect("in range");
        assert_eq!(work, 0);
        assert!(matches!(profile, RowProfile::Flat(0)), "{profile:?}");
        assert_eq!(profile.mean(0, 10), 0);
    }

    #[test]
    fn buckets_max_caps_bucket_count() {
        let ranges: Vec<(i128, i128)> = (0..10_000).map(|i| (i, i + 1)).collect();
        assert_eq!(Buckets::new(&ranges).lists.len(), BUCKETS_MAX);
        assert_eq!(Buckets::new(&ranges[..100]).lists.len(), 100);
    }
}
