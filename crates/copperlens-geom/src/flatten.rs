//! 圆弧内接离散（ε，D5-2）。所有者：TASK-012（TASK-013 追加）
//!
//! 全局圆弧角度网格：方向 k·360°/1024（k = 0..1024），1024 等于布尔引擎圆弧选项的最小步长
//! MIN_STEP（1/1024 圈，不是其默认值 45°）。一段圆弧用 N = 2^k 等分整圆的网格方向离散
//! （N ≤ 1024），N 由半径与容差反推（[`grid_order`]），扫过的方向由精确整数叉积判定
//! （[`arc_grid_steps`]），不用反三角。容差 ε 的数值不在这里决定，由调用方传入。

use std::cmp::Ordering;
use std::sync::OnceLock;

use copperlens_model::graphics::{Arc, ArcDir};
use copperlens_model::nm::Point;
use copperlens_model::num::div_ceil;

use crate::trig::{cordic_q62, cos_sin_deg, PI_Q62, TRIG_FRAC_BITS};

/// 网格方向数的上限 N_MAX = 1024（= MIN_STEP，1/1024 圈）。
pub const GRID_N_MAX: u32 = 1024;

/// 方向 k·360°/1024 的 Q62 单位向量 (cos, sin)，k 按 1024 取模。
///
/// 首次调用时用 [`cos_sin_deg`] 生成整张表并缓存在 OnceLock 中；0°、90°、180°、270° 为精确值，
/// 表按八分圆精确对称。
pub fn grid_dir(k: u32) -> (i64, i64) {
    static GRID: OnceLock<[(i64, i64); GRID_N_MAX as usize]> = OnceLock::new();
    GRID.get_or_init(build_grid)[(k % GRID_N_MAX) as usize]
}

fn build_grid() -> [(i64, i64); GRID_N_MAX as usize] {
    let mut grid = [(0, 0); GRID_N_MAX as usize];
    for (k, slot) in (0i128..).zip(grid.iter_mut()) {
        let (c, s) = cos_sin_deg(k * 360, i128::from(GRID_N_MAX))
            .expect("k·360 与 1024 都很小，cos_sin_deg 不会溢出");
        *slot = (q62_to_i64(c), q62_to_i64(s));
    }
    grid
}

fn q62_to_i64(v: i128) -> i64 {
    i64::try_from(v).expect("Q62 单位向量分量的绝对值不超过 2^62")
}

/// SAGITTA_FACTOR_Q62[k] = (1 − cos(180°/2^k))·2^62：半径为 r 的圆用 N = 2^k 个等分方向内接时，
/// 弦高 = r·SAGITTA_FACTOR_Q62[k] / 2^62。k = 3..=10（N = 8..=1024）有效。
pub const SAGITTA_FACTOR_Q62: [i128; 11] = sagitta_factors();

const fn sagitta_factors() -> [i128; 11] {
    let one = 1i128 << TRIG_FRAC_BITS;
    let mut factors = [0i128; 11];
    // cos 180° = −1、cos 90° = 0
    factors[0] = 2 * one;
    factors[1] = one;
    let mut k = 2;
    while k < 11 {
        // 180°/2^k ≤ 45°：弧度 π/2^k 直接进 CORDIC
        factors[k] = one - cordic_q62(PI_Q62 >> k).0;
        k += 1;
    }
    factors
}

/// [`grid_order`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridOrder {
    /// 整圆的网格方向数 N = 2^k（8..=1024）。
    pub n: u32,
    /// 用 N 等分时的弦高上界 ceil(r·SAGITTA_FACTOR_Q62[k] / 2^62)（nm）。
    pub sagitta_nm_ceil: i64,
    /// N = GRID_N_MAX 仍超过容差。
    pub capped: bool,
}

/// 取弦高上界 ≤ tol_nm 的最小 N = 2^k（k = 3..=10）；到 1024 仍不满足时 n = 1024、capped = true，
/// sagitta_nm_ceil 为 N = 1024 时的实际弦高上界。radius_nm 取绝对值。
pub fn grid_order(radius_nm: i64, tol_nm: i64) -> GridOrder {
    let r = i128::from(radius_nm).abs();
    let sagitta = |k: usize| {
        r.checked_mul(SAGITTA_FACTOR_Q62[k])
            .and_then(|v| div_ceil(v, 1 << TRIG_FRAC_BITS))
            .and_then(|s| i64::try_from(s).ok())
            .unwrap_or(i64::MAX)
    };
    for k in 3..=10 {
        let s = sagitta(k);
        if s <= tol_nm {
            return GridOrder {
                n: 1 << k,
                sagitta_nm_ceil: s,
                capped: false,
            };
        }
    }
    GridOrder {
        n: GRID_N_MAX,
        sagitta_nm_ceil: sagitta(10),
        capped: true,
    }
}

/// 圆弧扫过的网格方向，按扫掠顺序返回 1024 网格中的下标（步长 1024/n，可直接传给 [`grid_dir`]）。
///
/// - 包含恰好落在起止方向上的网格方向；端点本身不一定落在网格上，由调用方追加精确端点；
/// - 整圆（full_circle）返回 n 个下标，从起点方向起（含起点方向）沿扫掠方向一周；
/// - 起止方向相同但不是整圆时扫角为 0，只在起点方向落在网格上时返回该下标；
/// - 起点或终点与圆心重合、或 n 不是 1..=1024 中的 2 的幂时返回空。
///
/// 方向比较用起止向量与网格方向的精确 i128 叉积，不用反三角。
pub fn arc_grid_steps(arc: &Arc, n: u32) -> Vec<u32> {
    if n == 0 || n > GRID_N_MAX || !n.is_power_of_two() {
        return Vec::new();
    }
    let (Some(s), Some(e)) = (rel(arc.start, arc.center), rel(arc.end, arc.center)) else {
        return Vec::new();
    };
    let stride = GRID_N_MAX / n;
    let dir = |j: u32| {
        let (c, s) = grid_dir(j * stride);
        (i128::from(c), i128::from(s))
    };
    // 角度（[0°, 360°)）小于 / 不大于 v 的网格方向个数
    let lower = |v| partition(n, |j| angle_cmp(dir(j), v) == Ordering::Less);
    let upper = |v| partition(n, |j| angle_cmp(dir(j), v) != Ordering::Greater);

    let mut out = Vec::new();
    let mut push = |range: std::ops::Range<u32>, reverse: bool| {
        if reverse {
            out.extend(range.rev().map(|j| j * stride));
        } else {
            out.extend(range.map(|j| j * stride));
        }
    };
    match arc.dir {
        ArcDir::Ccw => {
            let from = lower(s);
            if arc.full_circle {
                push(from..n, false);
                push(0..from, false);
            } else if angle_cmp(e, s) == Ordering::Less {
                push(from..n, false);
                push(0..upper(e), false);
            } else {
                push(from..upper(e), false);
            }
        }
        ArcDir::Cw => {
            let from = upper(s);
            if arc.full_circle {
                push(0..from, true);
                push(from..n, true);
            } else if angle_cmp(e, s) == Ordering::Greater {
                push(0..from, true);
                push(lower(e)..n, true);
            } else {
                push(lower(e)..from, true);
            }
        }
    }
    out
}

/// p − center（i128）；与圆心重合时返回 None。分量超过 2^62 时整体右移，使叉积不溢出。
fn rel(p: Point, center: Point) -> Option<(i128, i128)> {
    let mut x = i128::from(p.x.0) - i128::from(center.x.0);
    let mut y = i128::from(p.y.0) - i128::from(center.y.0);
    if x == 0 && y == 0 {
        return None;
    }
    let limit = 1i128 << TRIG_FRAC_BITS;
    while x.abs() > limit || y.abs() > limit {
        x >>= 1;
        y >>= 1;
    }
    Some((x, y))
}

/// 方向所在半平面：[0°, 180°) 为 0，[180°, 360°) 为 1。
fn half(v: (i128, i128)) -> u8 {
    if v.1 > 0 || (v.1 == 0 && v.0 > 0) {
        0
    } else {
        1
    }
}

/// 按角度（[0°, 360°)）比较两个非零方向；分量绝对值都不超过 2^62。
fn angle_cmp(a: (i128, i128), b: (i128, i128)) -> Ordering {
    half(a).cmp(&half(b)).then_with(|| {
        let cross = a.0 * b.1 - a.1 * b.0;
        0.cmp(&cross)
    })
}

/// 0..n 中第一个使 pred 为 false 的下标（pred 在 0..n 上先真后假）。
fn partition(n: u32, pred: impl Fn(u32) -> bool) -> u32 {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if pred(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

use crate::polygon::{ScaledPoint, SCALE_S};

// spike: EPSILON_NM=100
/// 圆弧离散的弦高容差 ε（nm，D5-2），取自 docs/spikes/S-A.md 的 EPSILON_NM。
pub const FLATTEN_TOLERANCE_NM: i64 = 100;

const ONE_Q62: i128 = 1 << TRIG_FRAC_BITS;

/// 外切顶点半径的初始余量（缩放单位）；精确校验不通过时按 16 倍加大，最多到 2^40。
const CIRCUMSCRIBED_MARGIN: i128 = 2;
const CIRCUMSCRIBED_MARGIN_MAX: i128 = 1 << 40;

/// 半径 r_scaled（缩放坐标）的离散阶数：grid_order(⌈r_scaled / S⌉, FLATTEN_TOLERANCE_NM)。
pub fn flatten_order(r_scaled: i64) -> GridOrder {
    let r_nm = div_ceil(i128::from(r_scaled).abs(), i128::from(SCALE_S))
        .and_then(|r| i64::try_from(r).ok())
        .unwrap_or(i64::MAX);
    grid_order(r_nm, FLATTEN_TOLERANCE_NM)
}

/// 圆弧离散的扫掠范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcSpan<'a> {
    /// 整圆：N 个网格方向上的顶点，从 0° 起逆时针，没有端点。
    FullCircle,
    /// 沿 arc 扫过的网格方向（[`arc_grid_steps`]）离散，顶点链以 from 开头、以 to 结尾，二者原样
    /// 保留。arc 只用来确定扫过的方向、转向与是否整圈；方向只取决于相对圆心的向量，与缩放无关。
    Arc {
        arc: &'a Arc,
        from: ScaledPoint,
        to: ScaledPoint,
    },
}

/// [`convex_arc_vertices`] / [`concave_arc_vertices`] 的结果（缩放坐标）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcVertices {
    /// 按扫掠顺序的顶点；`ArcSpan::Arc` 时首尾为 from / to。
    pub vertices: Vec<ScaledPoint>,
    /// 顶点链与半径 r_scaled 的圆之间的径向间隙上界：内接为 r_scaled 减去圆心到各边（线段）距离
    /// 的下界（含顶点取整），外切为顶点最大半径的上界减去 r_scaled。
    pub sagitta_upper: u128,
    /// 条带长度上界：扫角上界 × 半径（内接取 r_scaled，外切取顶点最大半径），π 取 355/113。
    pub arc_len_upper: u128,
    /// 网格顶点所在的方向（1024 网格下标，与 vertices 中去掉 from / to 后的顶点一一对应）。
    pub steps: Vec<u32>,
    /// 所用的网格阶数（capped 时 sagitta_nm_ceil 是 N = 1024 的理论弦高）。
    pub order: GridOrder,
}

impl ArcVertices {
    /// 真实半径与 r_scaled 相差至多 slack（缩放单位）时，顶点链与真实圆弧之间条带面积的上界：
    /// (sagitta_upper + slack) × (arc_len_upper + 7·slack)（扫角 ≤ 2π < 7）。溢出时返回 None。
    pub fn sliver(&self, slack: u128) -> Option<u128> {
        let gap = self.sagitta_upper.checked_add(slack)?;
        let len = self.arc_len_upper.checked_add(slack.checked_mul(7)?)?;
        gap.checked_mul(len)
    }
}

/// 内接（凸）离散：N 由 [`flatten_order`] 决定，网格方向上的顶点 = center + 朝圆心截断的
/// r_scaled·dir / 2^62，再用 i128 精确校验 |v − c|² ≤ r_scaled²（CORDIC 方向向量的模可能略大于 1，
/// 超出时把偏移按 r_scaled / ⌈|v − c|⌉ 收缩并再次朝圆心截断）。整个顶点链（含两端点）中各边（线段）
/// 到圆心的距离下界决定 sagitta_upper。坐标溢出 i64 时返回 None。
pub fn convex_arc_vertices(
    center: ScaledPoint,
    r_scaled: i64,
    span: ArcSpan<'_>,
) -> Option<ArcVertices> {
    let r = r_scaled.max(0);
    let order = flatten_order(r);
    let steps = span_steps(&span, order.n);
    let mut vertices = Vec::with_capacity(steps.len() + 2);
    if let ArcSpan::Arc { from, .. } = span {
        vertices.push(from);
    }
    for &k in &steps {
        let (dx, dy) = inscribed_offset(r, k)?;
        vertices.push(offset(center, dx, dy)?);
    }
    if let ArcSpan::Arc { to, .. } = span {
        vertices.push(to);
    }
    let closed = matches!(span, ArcSpan::FullCircle);
    let radius = r.unsigned_abs().into();
    let d_min = min_segment_distance(center, &vertices, closed);
    Some(ArcVertices {
        sagitta_upper: u128::saturating_sub(radius, d_min),
        arc_len_upper: arc_len(sweep_steps(&span, steps.len(), order.n), order.n, radius)?,
        vertices,
        steps,
        order,
    })
}

/// 外切（凹）离散：N 由 [`flatten_order`] 决定，网格顶点半径
/// R_v = ⌈r_scaled·2^62 / cos(180°/N)_Q62⌉ + 2，坐标背离圆心取整；与端点相邻的网格顶点（端点到它的
/// 扫角可达一整步）改用 ⌈r_scaled·2^62 / cos(360°/N)_Q62⌉ + 2，扫角内没有网格方向时在两端点向量之和
/// 的方向上插入一个顶点。每条弦用 256 位乘积精确校验：到圆心的距离 ≥ r_scaled，或离圆心最近的点
/// 就是端点本身（端点由调用方保证不在真实圆内）；不满足时加大余量重算。坐标溢出时返回 None。
pub fn concave_arc_vertices(
    center: ScaledPoint,
    r_scaled: i64,
    span: ArcSpan<'_>,
) -> Option<ArcVertices> {
    let r = i128::from(r_scaled.max(0));
    let order = flatten_order(r_scaled.max(0));
    let k = order.n.trailing_zeros() as usize;
    let cos_half = ONE_Q62 - SAGITTA_FACTOR_Q62[k];
    let cos_full = ONE_Q62 - SAGITTA_FACTOR_Q62[k - 1];
    let steps = span_steps(&span, order.n);
    let closed = matches!(span, ArcSpan::FullCircle);
    let radius = r.unsigned_abs();
    let mut margin = CIRCUMSCRIBED_MARGIN;
    while margin <= CIRCUMSCRIBED_MARGIN_MAX {
        let r_mid = div_ceil(r.checked_mul(ONE_Q62)?, cos_half)?.checked_add(margin)?;
        let r_end = div_ceil(r.checked_mul(ONE_Q62)?, cos_full)?.checked_add(margin)?;
        let vertices = circumscribed_chain(center, &span, &steps, r_mid, r_end)?;
        if chain_outside(center, &vertices, closed, radius) {
            let rho_max = vertices
                .iter()
                .map(|&v| scaled_rel(center, v).and_then(norm2).map(ceil_sqrt))
                .try_fold(0u128, |m, v| Some(m.max(v?)))?;
            return Some(ArcVertices {
                sagitta_upper: rho_max.saturating_sub(radius),
                arc_len_upper: arc_len(sweep_steps(&span, steps.len(), order.n), order.n, rho_max)?,
                vertices,
                steps,
                order,
            });
        }
        margin *= 16;
    }
    None
}

/// 外切顶点链：端点、网格顶点（与端点相邻的用 r_end，其余用 r_mid）；扫角内没有网格方向时插入
/// 两端点向量之和方向上、半径 ≥ r_mid 的一个顶点。
fn circumscribed_chain(
    center: ScaledPoint,
    span: &ArcSpan<'_>,
    steps: &[u32],
    r_mid: i128,
    r_end: i128,
) -> Option<Vec<ScaledPoint>> {
    let mut vertices = Vec::with_capacity(steps.len() + 3);
    if let ArcSpan::Arc { from, to, .. } = *span {
        vertices.push(from);
        if steps.is_empty() {
            let (u, w) = (scaled_rel(center, from)?, scaled_rel(center, to)?);
            let sum = (u.0.checked_add(w.0)?, u.1.checked_add(w.1)?);
            let len = norm2(sum)?.isqrt();
            if len == 0 {
                return None;
            }
            let len = i128::try_from(len).ok()?;
            let dx = div_away(sum.0.checked_mul(r_mid)?, len);
            let dy = div_away(sum.1.checked_mul(r_mid)?, len);
            vertices.push(offset(
                center,
                i64::try_from(dx).ok()?,
                i64::try_from(dy).ok()?,
            )?);
        }
    }
    let last = steps.len().saturating_sub(1);
    for (i, &k) in steps.iter().enumerate() {
        let near_end = matches!(span, ArcSpan::Arc { .. }) && (i == 0 || i == last);
        let (dx, dy) = circumscribed_offset(if near_end { r_end } else { r_mid }, k)?;
        vertices.push(offset(center, dx, dy)?);
    }
    if let ArcSpan::Arc { to, .. } = *span {
        vertices.push(to);
    }
    Some(vertices)
}

/// 扫过的网格方向（1024 网格下标）。
fn span_steps(span: &ArcSpan<'_>, n: u32) -> Vec<u32> {
    match span {
        ArcSpan::FullCircle => {
            let stride = GRID_N_MAX / n;
            (0..n).map(|j| j * stride).collect()
        }
        ArcSpan::Arc { arc, .. } => arc_grid_steps(arc, n),
    }
}

/// 扫角上界，以 2π/N 为单位：整圆为 N；否则为网格方向数 + 1（首尾两段各不足一步），不超过 N。
fn sweep_steps(span: &ArcSpan<'_>, steps: usize, n: u32) -> u32 {
    match span {
        ArcSpan::Arc { arc, .. } if !arc.full_circle => {
            u32::try_from(steps).map_or(n, |m| m.saturating_add(1).min(n))
        }
        _ => n,
    }
}

/// ⌈steps · (2π/N) · radius⌉ 的上界（2π ≤ 710/113）。
fn arc_len(steps: u32, n: u32, radius: u128) -> Option<u128> {
    let num = u128::from(steps).checked_mul(710)?.checked_mul(radius)?;
    Some(num.div_ceil(113 * u128::from(n)))
}

/// 内接顶点相对圆心的偏移：r·dir / 2^62 朝 0 截断；|偏移|² > r² 时按 r / ⌈|偏移|⌉ 收缩并再次截断。
fn inscribed_offset(r: i64, k: u32) -> Option<(i64, i64)> {
    let (c, s) = grid_dir(k);
    let r = i128::from(r);
    let mut x = r * i128::from(c) / ONE_Q62;
    let mut y = r * i128::from(s) / ONE_Q62;
    let n2 = norm2((x, y))?;
    if n2 > r.unsigned_abs() * r.unsigned_abs() {
        let m = i128::try_from(ceil_sqrt(n2)).ok()?;
        x = x * r / m;
        y = y * r / m;
    }
    Some((i64::try_from(x).ok()?, i64::try_from(y).ok()?))
}

/// 外切顶点相对圆心的偏移：radius·dir / 2^62 背离 0 取整。
fn circumscribed_offset(radius: i128, k: u32) -> Option<(i64, i64)> {
    let (c, s) = grid_dir(k);
    let x = div_away(radius.checked_mul(i128::from(c))?, ONE_Q62);
    let y = div_away(radius.checked_mul(i128::from(s))?, ONE_Q62);
    Some((i64::try_from(x).ok()?, i64::try_from(y).ok()?))
}

/// a / b 背离 0 取整（b > 0）。
fn div_away(a: i128, b: i128) -> i128 {
    let q = a.unsigned_abs().div_ceil(b.unsigned_abs());
    // q ≤ |a| ≤ 2^127，只有 a = i128::MIN、b = 1 时等于 2^127，此处 b ≥ 1 且 |a| < 2^127
    let q = i128::try_from(q).unwrap_or(i128::MAX);
    if a < 0 {
        -q
    } else {
        q
    }
}

fn offset(center: ScaledPoint, dx: i64, dy: i64) -> Option<ScaledPoint> {
    Some(ScaledPoint {
        x: center.x.checked_add(dx)?,
        y: center.y.checked_add(dy)?,
    })
}

/// p − center（i128）。
fn scaled_rel(center: ScaledPoint, p: ScaledPoint) -> Option<(i128, i128)> {
    Some((
        i128::from(p.x).checked_sub(i128::from(center.x))?,
        i128::from(p.y).checked_sub(i128::from(center.y))?,
    ))
}

/// |v|²（u128）。
pub(crate) fn norm2(v: (i128, i128)) -> Option<u128> {
    let x = v.0.unsigned_abs();
    let y = v.1.unsigned_abs();
    x.checked_mul(x)?.checked_add(y.checked_mul(y)?)
}

/// ⌈√v⌉。
pub(crate) fn ceil_sqrt(v: u128) -> u128 {
    let s = v.isqrt();
    if s * s < v {
        s + 1
    } else {
        s
    }
}

/// a·b 的 256 位乘积 (hi, lo)，元组按字典序比较即按数值比较。
pub(crate) fn mul_wide(a: u128, b: u128) -> (u128, u128) {
    const MASK: u128 = u64::MAX as u128;
    let (a1, a0) = (a >> 64, a & MASK);
    let (b1, b0) = (b >> 64, b & MASK);
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 64) + (p01 & MASK) + (p10 & MASK);
    let lo = (p00 & MASK) | (mid << 64);
    let hi = p11 + (p01 >> 64) + (p10 >> 64) + (mid >> 64);
    (hi, lo)
}

/// ⌊a / √l2⌋（l2 > 0），用 256 位乘积精确比较 t²·l2 ≤ a²。
fn floor_div_sqrt(a: u128, l2: u128) -> u128 {
    let root_lo = l2.isqrt();
    let root_hi = ceil_sqrt(l2);
    let a2 = mul_wide(a, a);
    let fits = |t: u128| t.checked_mul(t).is_some_and(|t2| mul_wide(t2, l2) <= a2);
    // a / ⌈√l2⌉ ≤ a / √l2 < a / ⌊√l2⌋ + 1
    let (mut lo, mut hi) = (a / root_hi, a / root_lo + 1);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// 顶点链各边（线段）到圆心距离的下界（精确取 floor）：垂足落在线段外时取较近端点的距离。
/// 零长度边跳过；运算溢出或没有非零边时返回 0。
fn min_segment_distance(center: ScaledPoint, vertices: &[ScaledPoint], closed: bool) -> u128 {
    let n = vertices.len();
    let edges = if closed { n } else { n.saturating_sub(1) };
    let mut best: Option<u128> = None;
    for i in 0..edges {
        let (Some(p), Some(q)) = (
            scaled_rel(center, vertices[i]),
            scaled_rel(center, vertices[(i + 1) % n]),
        ) else {
            return 0;
        };
        let Some(d) = q.0.checked_sub(p.0).zip(q.1.checked_sub(p.1)) else {
            return 0;
        };
        let Some(l2) = norm2(d) else {
            return 0;
        };
        if l2 == 0 {
            continue;
        }
        let Some(dist) = segment_distance(p, q, d, l2) else {
            return 0;
        };
        best = Some(best.map_or(dist, |b| b.min(dist)));
    }
    best.unwrap_or(0)
}

/// 非零线段 pq（相对圆心，d = q − p，l2 = |d|²）到圆心距离的 floor；溢出时返回 None。
fn segment_distance(p: (i128, i128), q: (i128, i128), d: (i128, i128), l2: u128) -> Option<u128> {
    if dot(p, d)? >= 0 {
        return Some(norm2(p)?.isqrt());
    }
    if dot(q, d)? <= 0 {
        return Some(norm2(q)?.isqrt());
    }
    Some(floor_div_sqrt(cross(p, q)?.unsigned_abs(), l2))
}

/// p × q。
fn cross(p: (i128, i128), q: (i128, i128)) -> Option<i128> {
    p.0.checked_mul(q.1)?.checked_sub(p.1.checked_mul(q.0)?)
}

/// p · q。
fn dot(p: (i128, i128), q: (i128, i128)) -> Option<i128> {
    p.0.checked_mul(q.0)?.checked_add(p.1.checked_mul(q.1)?)
}

/// 外切顶点链的每条边都不进入半径 r 的开圆盘；起点出发的第一条边与到达终点的最后一条边（非整圆时）
/// 也可以由“离圆心最近的点是端点本身”满足。
fn chain_outside(center: ScaledPoint, vertices: &[ScaledPoint], closed: bool, r: u128) -> bool {
    let n = vertices.len();
    let edges = if closed { n } else { n.saturating_sub(1) };
    (0..edges).all(|i| {
        let (Some(p), Some(q)) = (
            scaled_rel(center, vertices[i]),
            scaled_rel(center, vertices[(i + 1) % n]),
        ) else {
            return false;
        };
        segment_outside(p, q, r)
            || (!closed && i == 0 && closest_is_first(p, q))
            || (!closed && i + 2 == n && closest_is_first(q, p))
    })
}

/// 线段 pq 上离原点最近的点是 p：p·(q − p) ≥ 0。
fn closest_is_first(p: (i128, i128), q: (i128, i128)) -> bool {
    q.0.checked_sub(p.0)
        .zip(q.1.checked_sub(p.1))
        .and_then(|d| dot(p, d))
        .is_some_and(|v| v >= 0)
}

/// 线段 pq（相对圆心）到圆心的距离 ≥ r（256 位精确比较）；运算溢出时返回 false。
fn segment_outside(p: (i128, i128), q: (i128, i128), r: u128) -> bool {
    let Some(r2) = r.checked_mul(r) else {
        return false;
    };
    let Some(d) = q.0.checked_sub(p.0).zip(q.1.checked_sub(p.1)) else {
        return false;
    };
    let (Some(pd), Some(qd)) = (dot(p, d), dot(q, d)) else {
        return false;
    };
    if pd >= 0 {
        return norm2(p).is_some_and(|v| v >= r2);
    }
    if qd <= 0 {
        return norm2(q).is_some_and(|v| v >= r2);
    }
    let (Some(c), Some(l2)) = (cross(p, q), norm2(d)) else {
        return false;
    };
    mul_wide(c.unsigned_abs(), c.unsigned_abs()) >= mul_wide(r2, l2)
}

#[cfg(test)]
mod tests {
    use copperlens_model::graphics::{Arc, ArcDir};
    use copperlens_model::nm::{Nm, Point};
    use copperlens_model::num::{div_ceil, div_round_half_even};

    use super::{
        convex_arc_vertices, cross, inscribed_offset, norm2, ArcSpan, ScaledPoint, ONE_Q62,
        SAGITTA_FACTOR_Q62,
    };
    use crate::trig::cos_sin_deg;

    const ORIGIN: ScaledPoint = ScaledPoint { x: 0, y: 0 };

    fn sp(x: i64, y: i64) -> ScaledPoint {
        ScaledPoint { x, y }
    }

    /// 圆心在原点的圆弧。只用来确定扫过的方向，方向与缩放无关，所以直接用缩放坐标的数值。
    fn arc(from: ScaledPoint, to: ScaledPoint, dir: ArcDir) -> Arc {
        let pt = |p: ScaledPoint| Point {
            x: Nm(p.x),
            y: Nm(p.y),
        };
        Arc {
            start: pt(from),
            end: pt(to),
            center: pt(ORIGIN),
            dir,
            full_circle: false,
        }
    }

    fn arc_sagitta(r: i64, from: ScaledPoint, to: ScaledPoint, dir: ArcDir) -> u128 {
        let a = arc(from, to, dir);
        let span = ArcSpan::Arc { arc: &a, from, to };
        convex_arc_vertices(ORIGIN, r, span)
            .expect("in range")
            .sagitta_upper
    }

    /// 半径 r 的圆上 num/den 度处的点（四舍五入到整数）。
    fn on_circle(r: i64, num: i128, den: i128) -> ScaledPoint {
        let (c, s) = cos_sin_deg(num, den).expect("small angle");
        let f = |v: i128| {
            let q = div_round_half_even(i128::from(r) * v, ONE_Q62).expect("den > 0");
            i64::try_from(q).expect("fits i64")
        };
        sp(f(c), f(s))
    }

    /// ⌈r·(1 − cos(π/N))⌉：与网格方向精确对齐的内接链的理论弦高。
    fn grid_sagitta(r: i64, n: u32) -> u128 {
        let k = n.trailing_zeros() as usize;
        let s = div_ceil(i128::from(r) * SAGITTA_FACTOR_Q62[k], ONE_Q62).expect("den > 0");
        u128::try_from(s).expect("non-negative")
    }

    #[test]
    fn segment_distance_ignores_radial_micro_edge() {
        let r = 1_000_000 * super::SCALE_S;
        let n = super::flatten_order(r).n;
        let bound = grid_sagitta(r, n) + 4;
        let from = sp(r, 0);
        // 45°（1024 网格下标 128）上的内接顶点；终点恰好落在它上面时链中没有微小边
        let (gx, gy) = inscribed_offset(r, 128).expect("in range");
        let aligned = arc_sagitta(r, from, sp(gx, gy), ArcDir::Ccw);
        assert!(aligned <= bound, "aligned {aligned} > {bound}");
        // 终点与网格方向相差 1 个缩放单位：径向、切向与 KiCad 的四舍五入端点
        for to in [sp(gx + 1, gy + 1), sp(gx, gy + 1), on_circle(r, 45, 1)] {
            for (a, b, dir) in [(from, to, ArcDir::Ccw), (to, from, ArcDir::Cw)] {
                let sag = arc_sagitta(r, a, b, dir);
                assert!(sag <= bound, "to {to:?} {dir:?}: {sag} > {bound}");
                assert!(
                    sag.abs_diff(aligned) <= 4,
                    "to {to:?} {dir:?}: {sag} vs {aligned}"
                );
            }
        }
    }

    /// 射线 u（Q62 方向）与线段 pq（相对圆心）的交点到圆心的距离（向下取整）；不相交时为 None。
    fn ray_hit(u: (i128, i128), p: (i128, i128), q: (i128, i128)) -> Option<i128> {
        let d = (q.0 - p.0, q.1 - p.1);
        // u·t = p + λ·d：t = (p × d) / (u × d)，λ = (p × u) / (u × d)
        let den = cross(u, d)?;
        let (mut lam, mut t) = (cross(p, u)?, cross(p, d)?);
        if den == 0 {
            return None;
        }
        let den = if den < 0 {
            lam = -lam;
            t = -t;
            -den
        } else {
            den
        };
        if lam < 0 || lam > den || t < 0 {
            return None;
        }
        // |u| = 2^62（CORDIC 单位向量的模误差远小于 1 个缩放单位）
        Some(t.checked_mul(ONE_Q62)? / den)
    }

    #[test]
    fn sagitta_bounds_true_radius_along_rays() {
        let radii = [
            50_000, 99_999, 1_000_000, 1_000_001, 3_333_333, 5_000_000, 10_000_000, 50_000_000,
        ];
        let spans = [
            (0, 45),
            (0, 90),
            (45, 135),
            (10, 55),
            (30, 300),
            (350, 20),
            (100, 101),
            (225, 315),
        ];
        let mut rays = 0u32;
        for r in radii {
            let r = r * super::SCALE_S;
            for (a0, a1) in spans {
                for dir in [ArcDir::Ccw, ArcDir::Cw] {
                    let (from, to) = (on_circle(r, a0, 1), on_circle(r, a1, 1));
                    let rel = |p: ScaledPoint| (i128::from(p.x), i128::from(p.y));
                    let r2 = norm2(rel(from)).min(norm2(rel(to))).expect("small");
                    let r_lo = i64::try_from(r2.isqrt()).expect("fits");
                    let a = arc(from, to, dir);
                    let span = ArcSpan::Arc { arc: &a, from, to };
                    let v = convex_arc_vertices(ORIGIN, r_lo, span).expect("in range");
                    let sag = i128::try_from(v.sagitta_upper).expect("fits");
                    for k in 0..1024i128 {
                        // 网格方向之间的中点方向
                        let u = cos_sin_deg((2 * k + 1) * 180, 1024).expect("small angle");
                        let rho = v
                            .vertices
                            .windows(2)
                            .filter_map(|w| ray_hit(u, rel(w[0]), rel(w[1])))
                            .min();
                        let Some(rho) = rho else {
                            continue;
                        };
                        rays += 1;
                        assert!(
                            i128::from(r_lo) - rho <= sag + 1,
                            "r {r_lo} span {a0}..{a1} {dir:?} ray {k}: ρ {rho}, sagitta {sag}"
                        );
                    }
                }
            }
        }
        assert!(rays > 10_000, "{rays} rays hit");
    }

    #[test]
    fn full_circle_sagitta_unchanged() {
        // 改动前（min_line_distance）的值
        const EXPECTED: [(i64, u128, u128, u128); 6] = [
            (50_000, 61, 61, 61),
            (125_000, 39, 39, 39),
            (1_000_000, 77, 77, 77),
            (1_234_567, 95, 95, 95),
            (10_000_000, 49, 49, 49),
            (22_000_000, 105, 105, 105),
        ];
        let mut got = Vec::new();
        for (r, ..) in EXPECTED {
            let full = convex_arc_vertices(ORIGIN, r, ArcSpan::FullCircle)
                .expect("in range")
                .sagitta_upper;
            // 与网格对齐的 90° 弧（0° → 90°）
            let ccw = arc_sagitta(r, sp(r, 0), sp(0, r), ArcDir::Ccw);
            let cw = arc_sagitta(r, sp(0, r), sp(r, 0), ArcDir::Cw);
            got.push((r, full, ccw, cw));
        }
        assert_eq!(got, EXPECTED);
    }
}
