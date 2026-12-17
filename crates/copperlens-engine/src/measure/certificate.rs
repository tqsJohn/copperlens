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

use std::cmp::Ordering;

use copperlens_geom::boolean::compose::RegionFill;
use copperlens_geom::distance::{point_point_dist2, point_seg_dist2, DistBound};
use copperlens_geom::expand::{Exposure, Item, Shape};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{polygonize, ScaledPoint, ScaledShape, SCALE_S};
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::nm::{Nm, Point};

use super::spacing::region_needs_fill;

/// 证书接受的最大取整位移（nm）。
pub const CERT_D_MAX_NM: i64 = 4;

/// 加倍坐标的绝对值上限：差值与叉积都留在 i128 内。
const COORD_LIMIT: i64 = 1 << 61;

/// 加倍后的搜索半径。
const CAP2: i64 = 2 * CERT_D_MAX_NM * SCALE_S;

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

/// 求 C4 成立的最小 d（nm）。items 为 compose 的输入（按文件顺序），region_fill 为该层的
/// region_fill 覆盖，shapes 为 compose 的输出。
pub fn certify(
    items: &[Item],
    region_fill: Option<RegionFill>,
    shapes: &[ScaledShape],
) -> Option<i64> {
    let program = Program::new(items, region_fill)?;
    let output = output_segments(shapes)?;
    let input: Vec<Seg> = program
        .leaves
        .iter()
        .flat_map(|l| l.edges.iter().copied())
        .collect();

    let out_index = SegIndex::new(output.clone());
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
                if !program.on_boundary(&near, q, v)? {
                    continue;
                }
                if vertex {
                    corners.push(q);
                }
                need = need.max(out_index.nearest(q)?);
            }
        }
    }

    // C3 第一部分：输出边贴近同一条共线输入段
    let runs = SegIndex::new(collinear_runs(&input));
    for &(a, b) in &output {
        let mut best: Option<u128> = None;
        for i in runs.near(a) {
            let s = runs.segs[i];
            let d = dist_ceil(a, s)?.max(dist_ceil(b, s)?);
            best = Some(best.map_or(d, |x| x.min(d)));
        }
        need = need.max(best?);
    }

    // C4：输出顶点贴近角点候选或两条真正相交的输入边
    corners.sort_unstable();
    corners.dedup();
    let corner_index = SegIndex::new(corners.iter().map(|&c| (c, c)).collect());
    let seg_index = SegIndex::new(input);
    for &(v, _) in &output {
        let mut best: Option<u128> = None;
        for i in corner_index.near(v) {
            let d = dist_ceil(v, corner_index.segs[i])?;
            best = Some(best.map_or(d, |x| x.min(d)));
        }
        let near: Vec<(Seg, u128)> = seg_index
            .near(v)
            .map(|i| {
                let s = seg_index.segs[i];
                dist_ceil(v, s).map(|d| (s, d))
            })
            .collect::<Option<_>>()?;
        for (i, &(e, de)) in near.iter().enumerate() {
            for &(f, df) in &near[i + 1..] {
                if crosses(e, f) {
                    let d = de.max(df);
                    best = Some(best.map_or(d, |x| x.min(d)));
                }
            }
        }
        need = need.max(best?);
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
    fn fill(&self, near: &[u32], q: Pt, u: Pt, w: Pt) -> Option<bool> {
        let mut covering: Vec<(u32, Option<(u32, Exposure)>)> = Vec::new();
        for &li in near {
            let leaf = &self.leaves[li as usize];
            if !contains(leaf.bbox, q) {
                continue;
            }
            let wn = leaf.winding(q, u, w)?;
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
    fn on_boundary(&self, near: &[u32], q: Pt, v: Pt) -> Option<bool> {
        let n = (-v.1, v.0);
        let own;
        let near = if near.len() > 64 {
            own = self.index.intersecting(point_box(q));
            &own
        } else {
            near
        };
        Some(self.fill(near, q, v, n)? != self.fill(near, q, v, (-n.0, -n.1))?)
    }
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

    /// q + εu + ε²w 处的环绕数（向右的水平射线，向上穿过记 +1、向下穿过记 −1）。
    fn winding(&self, q: Pt, u: Pt, w: Pt) -> Option<i64> {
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
        match &self.rows {
            Some(rows) => {
                for &i in rows.at(q.1) {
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

/// 按包围盒（扩大 CAP2）索引的线段，查询 CAP2 内的候选。
struct SegIndex {
    segs: Vec<Seg>,
    index: ItemIndex,
}

impl SegIndex {
    fn new(segs: Vec<Seg>) -> SegIndex {
        let boxes: Vec<BBox> = segs.iter().map(|&s| inflate(seg_box(s), CAP2)).collect();
        SegIndex {
            index: ItemIndex::new(&boxes),
            segs,
        }
    }

    fn near(&self, p: Pt) -> impl Iterator<Item = usize> + '_ {
        self.index
            .intersecting(point_box(p))
            .into_iter()
            .map(|i| i as usize)
    }

    /// p 到 CAP2 内最近线段的距离（ceil）；没有时为 None。
    fn nearest(&self, p: Pt) -> Option<u128> {
        let mut best: Option<u128> = None;
        for i in self.near(p) {
            let d = dist_ceil(p, self.segs[i])?;
            best = Some(best.map_or(d, |x| x.min(d)));
        }
        best.filter(|&d| d <= CAP2 as u128)
    }
}

/// 单轴均匀分桶：每一项登记在其区间覆盖的全部桶中（桶数 ≤ 4096）。
struct Buckets {
    lo: i128,
    width: i128,
    lists: Vec<Vec<u32>>,
}

impl Buckets {
    fn new(ranges: &[(i128, i128)]) -> Buckets {
        let lo = ranges.iter().map(|r| r.0).min().unwrap_or(0);
        let hi = ranges.iter().map(|r| r.1).max().unwrap_or(0);
        let n = ranges.len().clamp(1, 4096) as i128;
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
mod tests {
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
}
