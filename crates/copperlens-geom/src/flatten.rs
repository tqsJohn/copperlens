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
