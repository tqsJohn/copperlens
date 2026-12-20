//! acid_trap 检查。所有者：TASK-015
//!
//! 酸角是铜边界上空气侧楔角过小的凹顶点（蚀刻液滞留）。检查只在 profile 显式给出 deg 阈值时运行
//! （opt-in，severity 固定 warning；编排见 [`crate::audit::evaluate`]），逐铜层（scope = 层，path
//! 字节序）评估合成形状（外轮廓逆时针、孔顺时针，铜在前进方向左侧）的每条轮廓。
//!
//! 被测量（S-B，L 尺度弦）：真值 θ* 是真实边界上顶点 v* 处两条弦的夹角，每条弦的另一端是沿边界向该侧
//! 第一个与 v* 欧氏距离恰为 L（= [`ACID_L_MIN_NM`]）的真实点 q*。弦角对 v* 的位置 Lipschitz，不需要
//! “v 对应真实拐角”或曲率前提。
//!
//! - 分类与分组：布尔输出不带顶点来源，圆弧离散与布尔取整会产生几 nm 的短边，逐边取方向会误报。分类改由
//!   整数走窗：从顶点 v 沿轮廓两侧逐顶点前进到第一个 |p_k − v| ≥ L 的顶点，取弦 u = p_k − v（前向）、
//!   w（后向）；凹（空气侧 < 180°）⇔ cross(w, u) > 0；
//! - 实体为凹顶点组：同一轮廓上下标相邻且与组首距离 < L 的凹顶点为一组，代表取 angle(u, w) 区间下界 lo
//!   最小者（平局取下标小）；没有凹顶点的轮廓按 judge_beyond 计 1 个实体；
//! - 测量（`sb_side`，只对组代表）：前提与推导如下，δ_w 为多边形相对真实边界的位移上界（本实现取常数
//!   [`ACID_DELTA_NM`]），环带 A = {x : L − 2δ_w ≤ |x − v| ≤ L + 2δ_w}。
//!   (G0) 多边形与真实边界双向 Hausdorff ≤ δ_w 且保序；
//!   (G1) 每侧补走到第一个 |p_t − v| ≥ L + 2δ_w 的顶点（新增步数先计数）；绕回 v 时该侧不可定；
//!   (G2″) 界点集合 B = {前缀上 |p − v| ≥ L − 2δ_w 的顶点} ∪ {前缀各段跨越 |x − v| = L − 2δ_w 与最后一段
//!   跨越 L + 2δ_w 处整数二分夹住的两个相邻网格点}，要求每个界点沿参考向量 r 的分量 > 2δ_w（整数式
//!   dot(W, r) > 0 且 dot(W, r)² > 4δ_w²·N′²·|r|²，W = N′·(G − v)）。前缀只在最后一段进入环带且
//!   δ_w < L(3 − √5)/4 ≈ 2_542 nm 时字面的“只进入一次”蕴含 G2″，更大的 δ_w 不蕴含，所以独立检查；
//!   参考向量 r：L 弦端 q 落在首条边 v → p_1 上（|p_1 − v| ≥ L）时 r = p_1 − v（精确，t = 1 时与分类弦
//!   相同）；否则在最后一条跨越 L 的边 a → b 上二分得网格点 q_s = a + s·d/N（N = max(|d.x|, |d.y|)），
//!   r = round(q_s) − v，|r| ∈ [L − 1, L + 2]（有界，送入角度比较不溢出）；
//!   h = max_{G∈B} ⌈|cross(r, W)| / (N′·⌊√|r|²⌋)⌉ ≥ 各界点到直线 (v, r) 的距离（分母下取整与外层上取整
//!   都只高估）。
//!   推导：保序 + Hausdorff ≤ δ_w ⇒ q* 对应的多边形点 p 满足 |p − v| ∈ [L − 2δ_w, L + 2δ_w]，且位于前缀
//!   首次进入 L − 2δ_w 与首次到达 L + 2δ_w 之间，落在 B 的凸包控制范围内（到直线 (v, r) 的有向距离与
//!   沿 r 的分量都是沿线段的线性函数，极值在顶点或跨越点的夹点上）。记 x = q* − v*：
//!   (i) x 垂直于 r 的分量 ≤ dist(p, 直线(v, r)) + |q* − p| + |v* − v| ≤ h + 2δ_w；
//!   (ii) G2″ 给出 p 沿 r 的分量 > 2δ_w，故 x 沿 r 的分量 > 0，x 在前向半平面；
//!   (iii) |x| = L ⇒ ∠(x, r) = asin(|x_⊥| / L) ≤ asin((2δ_w + h) / L)。
//!   (i)–(iii) 对任意过 v 的参考方向成立，r 的舍入只体现在按实际 r 精确计算的 h 中，不另加误差项。
//!   单侧误差 e = max(DIR, ⌈asin((2δ_w + h)/L)⌉)（`asin_ceil_udeg`，CORDIC 二分计入其误差）；
//!   DIR = [`ACID_DIR_ERR_UDEG`] 下限是保守取整（h = 0 时 ⌈asin(2δ/L)⌉ ≈ 895_283 < DIR），使直边顶点的
//!   区间与旧模型逐位相同。2δ_w ≥ L、绕回、G2″ 不成立或 2δ_w + h ≥ L 时该侧不可定：区间 [0°, 180°]，
//!   pass / fail 改判 uncertain（`window_unresolved`）；
//! - 角度只用整数：dot 与 Q62 CORDIC 的 cos φ（[`cos_sin_deg`]，误差 ≤ 2^8）做 256 位精确比较，二分
//!   得到 angle(r_f, r_b) 的 µdeg 区间 [lo, hi]，按 e_f + e_b 放宽后交给 [`judge`]；走窗中间顶点偏离弦
//!   （跨过拐角或弧）不再强制 uncertain，其影响已计入 h；
//! - 走窗绕回 v 仍未达到 L 的轮廓 excluded：不判角，scope 记 coverage_loss
//!   `acid_trap_contours_excluded`（该层不能 pass）并出 audit_acid_trap_excluded（info）。
//!
//! 检查不另行合成（所用几何已在 prepare 中准入、合成并结算）；工作量为走窗步数（先计数后前进），
//! 每层以 SPACING_PAIR_EVAL_MAX 封顶（代表顶点补走到 L + 2δ_w 时只对超出分类走窗的步数计数），超限该层
//! blocked（measure_work_budget_exceeded），不输出部分列表。没有铜层时 board scope 为
//! not_applicable(no_copper_layer)。

use std::collections::BTreeMap;

use copperlens_geom::expand::Item;
use copperlens_geom::flatten::{mul_wide, FLATTEN_TOLERANCE_NM};
use copperlens_geom::polygon::{ScaledPoint, ScaledShape, SCALE_S};
use copperlens_geom::spacing::{ovf, scale, unscale, Overflow};
use copperlens_geom::trig::cos_sin_deg;
use copperlens_model::diag::{AuditCode, Diagnostic, MeasureCode};
use copperlens_model::interval::BoundKind;
use copperlens_spec::request::AuditCheck;

use super::CheckCtx;
use crate::audit::context::layer_position;
use crate::audit::findings::{
    FindingDraft, FindingSink, MeasuredOut, Scope, ScopeReport, ScopeResult, ThresholdOut,
};
use crate::audit::judge::{
    judge, CheckVerdict, Judgement, MeasuredInterval, Rational, ThresholdSet, Unit,
    THRESHOLD_NOT_PROVIDED,
};
use crate::audit::prepare::{layer_output, LayerGeometry, PreparedLayer};
use crate::audit::threshold_spacing::{evidence_at, overflow_diag, radius_nm};
use crate::measure::area::file_start;
use crate::measure::config::{CERT_D_MAX_NM, SPACING_PAIR_EVAL_MAX};

const CHECK: AuditCheck = AuditCheck::AcidTrap;

/// 走窗长度系数（R7 起点，TASK-015 语料复测确认）。算法常量，非预算常量。
pub const ACID_WINDOW_FACTOR: i64 = 128;

/// 端点相对真实边界的位移上界 δ = ε + D_cert（nm）。
pub const ACID_DELTA_NM: i64 = FLATTEN_TOLERANCE_NM + CERT_D_MAX_NM;

/// 走窗长度 L_min（nm）。
pub const ACID_L_MIN_NM: i64 = ACID_WINDOW_FACTOR * ACID_DELTA_NM;

/// 单方向误差上界（µdeg）：≥ asin(2δ / L_min) = asin(1/64) ≈ 895_246.6 µdeg（单测
/// `dir_err_bounds_asin` 用整数证明）。
pub const ACID_DIR_ERR_UDEG: i64 = 895_300;

// 夹角误差 2 × ACID_DIR_ERR_UDEG ≤ 1.8°（C3 / C4 判据）
const _: () = assert!(2 * ACID_DIR_ERR_UDEG <= 1_800_000);

/// asin 二分的右端 90°（µdeg）。
const RIGHT_ANGLE_UDEG: i64 = 90_000_000;

/// trig.rs 的 Q62 定点值误差上界（tests/trig_props.rs 守护）。
const TRIG_SLACK_Q62: i128 = 1 << 8;

/// Q62 中的 1。
const ONE_Q62: i128 = 1 << 62;

/// 夹角上限 180°（µdeg）。
const ANGLE_MAX_UDEG: i64 = 180_000_000;

/// 1° 的 µdeg 数。
const UDEG_PER_DEG: i128 = 1_000_000;

/// 一侧 S-B 窗口不可定（2δ_w ≥ L、绕回、G2″ 不成立或 2δ_w + h ≥ L）：区间 [0°, 180°]，pass / fail
/// 改判 uncertain。
const WINDOW_UNRESOLVED: &str = "window_unresolved";

/// 有轮廓短于走窗时 scope 的 coverage_loss。
const CONTOURS_EXCLUDED: &str = "acid_trap_contours_excluded";

/// measured.method。
const METHOD: &str = "window_cordic";

/// 整数向量 (x, y)。
type V = (i128, i128);

// ---------------------------------------------------------------------------
// 角度工具

/// (u·w, |u|²·|w|²)；零向量或溢出时 None。
fn dot_norms(u: V, w: V) -> Option<(i128, u128)> {
    let dot = u.0.checked_mul(w.0)?.checked_add(u.1.checked_mul(w.1)?)?;
    let (nu, nw) = (norm2(u)?, norm2(w)?);
    if nu == 0 || nw == 0 {
        return None;
    }
    Some((dot, nu.checked_mul(nw)?))
}

/// x ≤ k·√n（n > 0）的精确判定：按符号分情况后两边平方，256 位比较。
fn le_k_sqrt(x: i128, k: i128, n: u128) -> Option<bool> {
    let x2 = mul_wide(x.unsigned_abs(), x.unsigned_abs());
    let k2 = k.unsigned_abs().checked_mul(k.unsigned_abs())?;
    let kn = mul_wide(k2, n);
    Some(if k >= 0 {
        // 右边 ≥ 0：x ≤ 0 恒成立，否则比较平方
        x <= 0 || x2 <= kn
    } else {
        // 右边 < 0：x ≥ 0 恒不成立，否则 |x| ≥ |k|·√n
        x < 0 && x2 >= kn
    })
}

/// cos φ（Q62），φ 以 µdeg 计。
fn cos_q62(phi_udeg: i64) -> Option<i128> {
    cos_sin_deg(i128::from(phi_udeg), UDEG_PER_DEG).map(|(c, _)| c)
}

/// 已知 (dot, n) 时的“夹角 ≥ φ”：dot·2^62 ≤ (cos φ − 2^8)·√n。
fn at_least(dot: i128, n: u128, phi_udeg: i64) -> Option<bool> {
    let x = dot.checked_mul(ONE_Q62)?;
    le_k_sqrt(x, cos_q62(phi_udeg)?.checked_sub(TRIG_SLACK_Q62)?, n)
}

/// 已知 (dot, n) 时的“夹角 ≤ φ”：dot·2^62 ≥ (cos φ + 2^8)·√n，即 −dot·2^62 ≤ −(cos φ + 2^8)·√n。
fn at_most(dot: i128, n: u128, phi_udeg: i64) -> Option<bool> {
    let x = dot.checked_mul(ONE_Q62)?.checked_neg()?;
    let k = cos_q62(phi_udeg)?
        .checked_add(TRIG_SLACK_Q62)?
        .checked_neg()?;
    le_k_sqrt(x, k, n)
}

/// u 与 w 的夹角 ≥ phi_udeg 得到证明时为 Some(true)（计入 CORDIC 误差）；零向量或溢出时 None。
pub fn angle_at_least(u: (i128, i128), w: (i128, i128), phi_udeg: i64) -> Option<bool> {
    let (dot, n) = dot_norms(u, w)?;
    at_least(dot, n, phi_udeg)
}

/// u 与 w 的夹角 ≤ phi_udeg 得到证明时为 Some(true)（计入 CORDIC 误差）；零向量或溢出时 None。
pub fn angle_at_most(u: (i128, i128), w: (i128, i128), phi_udeg: i64) -> Option<bool> {
    let (dot, n) = dot_norms(u, w)?;
    at_most(dot, n, phi_udeg)
}

/// u 与 w 夹角的 µdeg 区间 [lo, hi]：在 [0, 180_000_000] 上二分，lo 为已证明“夹角 ≥ lo”的最大值
/// （0 恒成立），hi 为已证明“夹角 ≤ hi”的最小值（180° 恒成立），所以 lo ≤ 真实夹角 ≤ hi。
/// 零向量或溢出时 None。
pub fn angle_bracket_udeg(u: (i128, i128), w: (i128, i128)) -> Option<(i64, i64)> {
    let (dot, n) = dot_norms(u, w)?;
    // 不变式：at_least(ok) 已证明（或 ok = 0），at_least(bad) 未证明（或 bad 超出 180°）
    let (mut ok, mut bad) = (0i64, ANGLE_MAX_UDEG + 1);
    while bad - ok > 1 {
        let mid = ok + (bad - ok) / 2;
        if at_least(dot, n, mid)? {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    let lo = ok;
    // 不变式：at_most(ok) 已证明（或 ok = 180°），at_most(bad) 未证明（或 bad < 0）
    let (mut bad, mut ok) = (-1i64, ANGLE_MAX_UDEG);
    while ok - bad > 1 {
        let mid = bad + (ok - bad) / 2;
        if at_most(dot, n, mid)? {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    Some((lo, ok))
}

// ---------------------------------------------------------------------------
// 整数向量

fn diff(a: ScaledPoint, b: ScaledPoint) -> V {
    (
        i128::from(a.x) - i128::from(b.x),
        i128::from(a.y) - i128::from(b.y),
    )
}

/// |v|²；超出 u128 时 None。
fn norm2(v: V) -> Option<u128> {
    let (x, y) = (v.0.unsigned_abs(), v.1.unsigned_abs());
    x.checked_mul(x)?.checked_add(y.checked_mul(y)?)
}

/// a × b；超出 i128 时 None。
fn cross(a: V, b: V) -> Option<i128> {
    a.0.checked_mul(b.1)?.checked_sub(a.1.checked_mul(b.0)?)
}

/// 凹顶点（铜侧 > 180°、空气侧 < 180°）⇔ cross(w, u) > 0（w 为后向弦、u 为前向弦）。
fn concave(w: V, u: V) -> Option<bool> {
    Some(cross(w, u)? > 0)
}

// ---------------------------------------------------------------------------
// 走窗

/// 评估中止：走窗步数超限或整数溢出。
#[derive(Debug, PartialEq, Eq)]
enum Stop {
    Budget,
    Overflow,
}

impl From<Overflow> for Stop {
    fn from(_: Overflow) -> Stop {
        Stop::Overflow
    }
}

/// 一侧走窗的结果。
#[derive(Debug, PartialEq, Eq)]
enum Window {
    /// 弦 p_k − v 与走到 p_k 的步数 t。
    Chord { chord: V, t: usize },
    /// 绕回 v 仍未达到 L。
    Wrapped,
}

/// 一个顶点的两侧走窗。
#[derive(Debug)]
struct Vertex {
    /// 前向弦。
    u: V,
    /// 后向弦。
    w: V,
    /// 前向走窗步数。
    tu: usize,
    /// 后向走窗步数。
    tw: usize,
    concave: bool,
}

/// 从 pts[i] 沿 forward（真）或反向走 t 步后的顶点下标（轮廓有 n 个顶点）。
fn walk_at(n: usize, i: usize, forward: bool, t: usize) -> usize {
    if forward {
        (i + t) % n
    } else {
        (i + n - t % n) % n
    }
}

/// 走窗器：L²（缩放单位）与本层累计步数。
struct Walker {
    l2: u128,
    steps: u64,
    step_max: u64,
}

impl Walker {
    fn new(step_max: u64) -> Result<Walker, Overflow> {
        let l = u128::try_from(ovf(scale(ACID_L_MIN_NM))?).map_err(|_| Overflow)?;
        Ok(Walker {
            l2: ovf(l.checked_mul(l))?,
            steps: 0,
            step_max,
        })
    }

    /// 计一步：累计超过 step_max 时 Err(Budget)。
    fn charge(&mut self) -> Result<(), Stop> {
        self.steps += 1;
        if self.steps > self.step_max {
            return Err(Stop::Budget);
        }
        Ok(())
    }

    /// 从 pts[i] 沿 forward（真）或反向逐顶点前进，直到 |p_k − v|² ≥ L²。每前进一步先计数，累计超过
    /// step_max 时 Err(Budget)。
    fn window(&mut self, pts: &[ScaledPoint], i: usize, forward: bool) -> Result<Window, Stop> {
        let n = pts.len();
        let at = |s: usize| walk_at(n, i, forward, s);
        let v = pts[i];
        let mut t = 0usize;
        loop {
            self.charge()?;
            t += 1;
            let k = at(t);
            if k == i {
                return Ok(Window::Wrapped);
            }
            let chord = diff(pts[k], v);
            if ovf(norm2(chord))? >= self.l2 {
                return Ok(Window::Chord { chord, t });
            }
        }
    }

    /// 一条轮廓各顶点的两侧走窗；任一顶点绕回（轮廓短于走窗）时为 None（excluded）。
    fn contour(&mut self, pts: &[ScaledPoint]) -> Result<Option<Vec<Vertex>>, Stop> {
        let mut out = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let forward = self.window(pts, i, true)?;
            let backward = self.window(pts, i, false)?;
            let (Window::Chord { chord: u, t: tu }, Window::Chord { chord: w, t: tw }) =
                (forward, backward)
            else {
                return Ok(None);
            };
            out.push(Vertex {
                u,
                w,
                tu,
                tw,
                concave: ovf(concave(w, u))?,
            });
        }
        Ok(Some(out))
    }
}

/// 凹顶点组：从第一个非凹顶点开始按下标循环，相邻的凹顶点且与组首距离 < L 的归为一组。
fn groups(pts: &[ScaledPoint], verts: &[Vertex], l2: u128) -> Result<Vec<Vec<usize>>, Overflow> {
    let n = verts.len();
    let start = verts.iter().position(|v| !v.concave).unwrap_or(0);
    let mut out = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for t in 0..n {
        let j = (start + t) % n;
        if !verts[j].concave {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if let Some(&head) = cur.first() {
            if ovf(norm2(diff(pts[j], pts[head])))? < l2 {
                cur.push(j);
                continue;
            }
            out.push(std::mem::take(&mut cur));
        }
        cur.push(j);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// S-B 测量（模块文档的 G1 / G2″ / h 与单侧误差）

/// 256 位 (hi, lo) 带进位加法；超出 256 位时 None。
fn wide_add(a: (u128, u128), b: (u128, u128)) -> Option<(u128, u128)> {
    let (lo, carry) = a.1.overflowing_add(b.1);
    let hi = a.0.checked_add(b.0)?.checked_add(u128::from(carry))?;
    Some((hi, lo))
}

/// a·b；超出 i128 时 None。
fn dot(a: V, b: V) -> Option<i128> {
    a.0.checked_mul(b.0)?.checked_add(a.1.checked_mul(b.1)?)
}

/// 已证明 sin φ ≥ num / L（L = [`ACID_L_MIN_NM`]）：判定式 (s(φ) − 2^8)·L ≥ 2^62·num，s 为 Q62 CORDIC
/// sin（计入其误差），256 位比较。
fn asin_proven(num: u128, phi_udeg: i64) -> Result<bool, Overflow> {
    let (_, sin) = ovf(cos_sin_deg(i128::from(phi_udeg), UDEG_PER_DEG))?;
    let s = ovf(sin.checked_sub(TRIG_SLACK_Q62))?;
    let l = u128::try_from(ACID_L_MIN_NM).map_err(|_| Overflow)?;
    let target = mul_wide(ONE_Q62.unsigned_abs(), num);
    Ok(s > 0 && mul_wide(s.unsigned_abs(), l) >= target)
}

/// 已证明 sin φ ≥ num / ACID_L_MIN_NM 的最小 φ（µdeg，向上取整，CORDIC 误差计入）；num ≥ L 或 90° 仍不成立
/// 时 None。
fn asin_ceil_udeg(num: i64) -> Result<Option<i64>, Overflow> {
    if num >= ACID_L_MIN_NM {
        return Ok(None);
    }
    let num = u128::try_from(num).map_err(|_| Overflow)?;
    if !asin_proven(num, RIGHT_ANGLE_UDEG)? {
        return Ok(None);
    }
    // 不变式：asin_proven(ok) 为真；bad = 0 时 sin 0 = 0，判定式为假
    let (mut bad, mut ok) = (0i64, RIGHT_ANGLE_UDEG);
    while ok - bad > 1 {
        let mid = bad + (ok - bad) / 2;
        if asin_proven(num, mid)? {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    Ok(Some(ok))
}

/// 边 a → b（|a − v|² < rr2 ≤ |b − v|²）上 |x − v|² 上穿 rr2 处的两个相邻网格点：返回 (N, W(s − 1), W(s))。
///
/// d = b − a，N = max(|d.x|, |d.y|) ≥ 1，网格点 x_s = a + s·d/N，W(s) = N·(x_s − v) = N·(a − v) + s·d 为整数。
/// f(s) = |W(s)|² 是 s 的凸二次函数，f(0) < N²·rr2 ≤ f(N)，在 [0, N] 上只上穿一次；二分最小的
/// s ∈ [1, N] 使 f(s) ≥ N²·rr2（256 位比较），真实交点在 x_{s−1} 与 x_s 之间（每轴步长 |d|/N ≤ 1）。
/// 下穿（a 在外、b 在内）按 b → a 调用，所得仍是该边上的网格点。
fn up_crossing(
    v: ScaledPoint,
    a: ScaledPoint,
    b: ScaledPoint,
    rr2: u128,
) -> Result<(i128, V, V), Overflow> {
    let (e, d) = (diff(a, v), diff(b, a));
    let n_abs = d.0.unsigned_abs().max(d.1.unsigned_abs());
    if n_abs == 0 {
        // 前提 |a − v|² < rr2 ≤ |b − v|² 保证 a ≠ b；被破坏时按溢出阻断该层，不做乐观假设
        return Err(Overflow);
    }
    let n = i128::try_from(n_abs).map_err(|_| Overflow)?;
    let rhs = mul_wide(ovf(n_abs.checked_mul(n_abs))?, rr2);
    let w = |s: i128| -> Result<V, Overflow> {
        let axis = |e: i128, d: i128| n.checked_mul(e)?.checked_add(s.checked_mul(d)?);
        Ok((ovf(axis(e.0, d.0))?, ovf(axis(e.1, d.1))?))
    };
    let reached = |s: i128| -> Result<bool, Overflow> {
        let (x, y) = w(s)?;
        let sq = |c: i128| mul_wide(c.unsigned_abs(), c.unsigned_abs());
        Ok(ovf(wide_add(sq(x), sq(y)))? >= rhs)
    };
    // 不变式：reached(bad) 为假（bad = 0 时 f(0) < N²·rr2），reached(ok) 为真（ok = N 时 f(N) ≥ N²·rr2）
    let (mut bad, mut ok) = (0i128, n);
    while ok - bad > 1 {
        let mid = bad + (ok - bad) / 2;
        if reached(mid)? {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    Ok((n, w(ok - 1)?, w(ok)?))
}

/// round(W / N)（N ≥ 1）：每轴 ⌊(2W + N) / 2N⌋。
fn round_div(w: V, n: i128) -> Result<V, Overflow> {
    let axis = |c: i128| -> Option<i128> {
        let two_n = n.checked_mul(2)?;
        Some(c.checked_mul(2)?.checked_add(n)?.div_euclid(two_n))
    };
    Ok((ovf(axis(w.0))?, ovf(axis(w.1))?))
}

/// 缩放单位的 x²（x ≥ 0）。
fn square_u(x: i64) -> Result<u128, Overflow> {
    let x = u128::try_from(x).map_err(|_| Overflow)?;
    ovf(x.checked_mul(x))
}

/// 一侧 S-B 窗口：r 为有界整数参考向量（首边时 p₁ − v，否则 round(q_s) − v，|r| ≤ L + 2），h 为环带
/// [L − 2δ_w, L + 2δ_w] 内界点到直线 (v, r) 的最大距离（nm，向上取整；未求出时为 0），err = None 表示该侧
/// 不可定，t 为走到的步数。
#[derive(Debug, PartialEq, Eq)]
struct SbSide {
    r: V,
    h: i64,
    err: Option<i64>,
    t: usize,
}

/// 顶点 pts[i] 一侧（forward 同 [`Walker::window`]）的 S-B 窗口，δ_w = dw（nm）。
///
/// err = max(ACID_DIR_ERR_UDEG, asin_ceil_udeg(2·dw + h))；2·dw ≥ L、绕回 v、2·dw + h ≥ L 或 G2″ 不成立
/// → None。走到第一个 |p_t − v| ≥ L + 2·dw 的顶点（G1；2·dw ≥ L 时只走到 L）。charged_t：已由分类走窗计费
/// 的步数，只对 k > charged_t 的步先计数再前进（超 step_max → Err(Budget)）。走窗绕回 v 仍未达到 L 时
/// Ok(None)（没有参考向量）。
fn sb_side(
    walker: &mut Walker,
    pts: &[ScaledPoint],
    i: usize,
    forward: bool,
    charged_t: usize,
    dw: i64,
) -> Result<Option<SbSide>, Stop> {
    let n = pts.len();
    let p = |s: usize| pts[walk_at(n, i, forward, s)];
    let v = pts[i];
    let l = ovf(scale(ACID_L_MIN_NM))?;
    // 2δ_w（缩放单位）
    let band = ovf(scale(dw).and_then(|d| d.checked_mul(2)))?;
    let resolvable = band < l;
    let r_out2 = square_u(ovf(l.checked_add(band))?)?;
    let stop2 = if resolvable { r_out2 } else { walker.l2 };
    // G1：j 为第一个 |p_j − v| ≥ L 的顶点，t 为第一个 ≥ stop 的顶点
    let (mut j, mut t) = (None, 0usize);
    let wrapped = loop {
        t += 1;
        if t > charged_t {
            walker.charge()?;
        }
        if walk_at(n, i, forward, t) == i {
            break true;
        }
        let d2 = ovf(norm2(diff(p(t), v)))?;
        if j.is_none() && d2 >= walker.l2 {
            j = Some(t);
        }
        if d2 >= stop2 {
            break false;
        }
    };
    let Some(j) = j else {
        return Ok(None);
    };
    // 参考向量 r：L 弦端在首边上时取 p₁ − v，否则 round(q_s) − v
    let r = if j == 1 {
        diff(p(1), v)
    } else {
        let (nq, _, wq) = up_crossing(v, p(j - 1), p(j), walker.l2)?;
        round_div(wq, nq)?
    };
    if wrapped || !resolvable {
        return Ok(Some(SbSide {
            r,
            h: 0,
            err: None,
            t,
        }));
    }
    // 界点集合 B：逐个求到直线 (v, r) 的距离上界 h（缩放单位）并检查 G2″
    let r_in2 = square_u(ovf(l.checked_sub(band))?)?;
    let r2 = ovf(norm2(r))?;
    let r_len = r2.isqrt();
    let band_u = u128::from(band.unsigned_abs());
    let mut h = 0u128;
    let mut ahead = true;
    let mut visit = |nn: i128, w: V| -> Result<(), Overflow> {
        let den = ovf(nn.unsigned_abs().checked_mul(r_len))?;
        h = h.max(ovf(cross(r, w))?.unsigned_abs().div_ceil(den));
        let along = ovf(dot(w, r))?;
        let lim = ovf(band_u.checked_mul(nn.unsigned_abs()))?;
        let rhs = mul_wide(ovf(lim.checked_mul(lim))?, r2);
        if along <= 0 || mul_wide(along.unsigned_abs(), along.unsigned_abs()) <= rhs {
            ahead = false;
        }
        Ok(())
    };
    for s in 1..=t {
        let (a, b) = (p(s - 1), p(s));
        let a_in = ovf(norm2(diff(a, v)))? >= r_in2;
        if s < t {
            let b_in = ovf(norm2(diff(b, v)))? >= r_in2;
            if b_in {
                visit(1, diff(b, v))?;
            }
            let cut = match (a_in, b_in) {
                (false, true) => Some(up_crossing(v, a, b, r_in2)?),
                (true, false) => Some(up_crossing(v, b, a, r_in2)?),
                _ => None,
            };
            if let Some((nn, w0, w1)) = cut {
                visit(nn, w0)?;
                visit(nn, w1)?;
            }
        } else {
            if !a_in {
                let (nn, w0, w1) = up_crossing(v, a, b, r_in2)?;
                visit(nn, w0)?;
                visit(nn, w1)?;
            }
            let (nn, w0, w1) = up_crossing(v, a, b, r_out2)?;
            visit(nn, w0)?;
            visit(nn, w1)?;
        }
    }
    let scale_u = u128::try_from(SCALE_S).map_err(|_| Overflow)?;
    let h = i64::try_from(h.div_ceil(scale_u)).map_err(|_| Overflow)?;
    let err = if ahead {
        let num = ovf(dw.checked_mul(2).and_then(|b| b.checked_add(h)))?;
        asin_ceil_udeg(num)?.map(|e| e.max(ACID_DIR_ERR_UDEG))
    } else {
        None
    };
    Ok(Some(SbSide { r, h, err, t }))
}

// ---------------------------------------------------------------------------
// 检查

/// acid_trap 检查：返回各 scope 的结果，阻断与覆盖缺失的诊断推入 ctx.diags。
pub fn run(ctx: &mut CheckCtx<'_, '_>) -> Vec<ScopeReport> {
    let pkg = ctx.pkg;
    if pkg.copper.is_empty() {
        return vec![ScopeReport {
            scope: Scope::Board,
            result: ScopeResult::NotApplicable("no_copper_layer"),
        }];
    }
    pkg.copper
        .iter()
        .map(|layer| scope(ctx, layer, SPACING_PAIR_EVAL_MAX))
        .collect()
}

/// 一个铜层的结果；step_max 为走窗步数上限（run 传 SPACING_PAIR_EVAL_MAX）。
fn scope(ctx: &mut CheckCtx<'_, '_>, layer: &PreparedLayer<'_>, step_max: u64) -> ScopeReport {
    let path = layer.path;
    let report = |result| ScopeReport {
        scope: Scope::Layer(path.to_owned()),
        result,
    };
    let (items, shapes) = match &layer.geometry {
        LayerGeometry::Ready { items, shapes, .. } => (items, shapes),
        // prepare 已出阻断诊断
        LayerGeometry::Blocked => return report(ScopeResult::Blocked),
        // 按 prepare 契约，请求了 acid_trap 的铜层不会被跳过
        LayerGeometry::Skipped => return report(ScopeResult::NotApplicable("layer_not_prepared")),
    };
    let set = ctx.profile.thresholds(
        CHECK,
        &ctx.context.selectors(layer_position(layer.role), None),
    );
    if radius_nm(&set).is_none() {
        return report(ScopeResult::NotApplicable(THRESHOLD_NOT_PROVIDED));
    }
    match evaluate(path, items, shapes, &set, step_max) {
        Ok((sink, excluded)) => {
            if excluded > 0 {
                ctx.diags.push(excluded_diag(path, excluded));
            }
            report(ScopeResult::Evaluated(sink))
        }
        Err(Stop::Budget) => {
            ctx.diags.push(budget_diag(path, step_max));
            report(ScopeResult::Blocked)
        }
        Err(Stop::Overflow) => {
            ctx.diags.push(overflow_diag(path, CHECK));
            report(ScopeResult::Blocked)
        }
    }
}

/// 逐形状、逐轮廓的判定；返回 (sink, excluded 轮廓数)。中止时丢弃 sink，不出部分列表。
fn evaluate(
    path: &str,
    items: &[Item],
    shapes: &[ScaledShape],
    set: &ThresholdSet,
    step_max: u64,
) -> Result<(FindingSink, u64), Stop> {
    let mut sink = FindingSink::new(CHECK, Scope::Layer(path.to_owned()));
    let mut walker = Walker::new(step_max)?;
    let mut excluded = 0u64;
    for (s, shape) in shapes.iter().enumerate() {
        let contours = std::iter::once(&shape.outer).chain(&shape.holes);
        for (c, pts) in contours.enumerate() {
            if pts.is_empty() {
                continue;
            }
            let Some(verts) = walker.contour(pts)? else {
                excluded += 1;
                continue;
            };
            let groups = groups(pts, &verts, walker.l2)?;
            if groups.is_empty() {
                sink.count_beyond(1, set, false);
                continue;
            }
            for group in groups {
                let at = Site {
                    path,
                    items,
                    pts,
                    key: [s as u64, c as u64],
                };
                judge_group(&mut sink, set, &at, &mut walker, &verts, &group)?;
            }
        }
    }
    if excluded > 0 {
        sink.coverage_loss(CONTOURS_EXCLUDED);
    }
    Ok((sink, excluded))
}

/// 一组凹顶点所在的轮廓。
struct Site<'a> {
    path: &'a str,
    items: &'a [Item],
    pts: &'a [ScaledPoint],
    /// (形状下标, 轮廓下标：0 为外轮廓，孔从 1 起)。
    key: [u64; 2],
}

/// 一个凹顶点组：按分类弦取 lo 最小者（平局取下标小）为代表，代表两侧补走 S-B 窗口（δ_w =
/// [`ACID_DELTA_NM`]）求区间判定，pass 只计数，否则推入 finding。
fn judge_group(
    sink: &mut FindingSink,
    set: &ThresholdSet,
    at: &Site<'_>,
    walker: &mut Walker,
    verts: &[Vertex],
    group: &[usize],
) -> Result<(), Stop> {
    let mut best: Option<(i64, usize, i64)> = None;
    for &j in group {
        let (lo, hi) = ovf(angle_bracket_udeg(verts[j].u, verts[j].w))?;
        if best.is_none_or(|(blo, bj, _)| (lo, j) < (blo, bj)) {
            best = Some((lo, j, hi));
        }
    }
    let Some((lo, j, hi)) = best else {
        return Ok(());
    };
    let fwd = sb_side(walker, at.pts, j, true, verts[j].tu, ACID_DELTA_NM)?;
    let bwd = sb_side(walker, at.pts, j, false, verts[j].tw, ACID_DELTA_NM)?;
    // 测量弦：两侧参考向量 r_f、r_b（分类走窗已达到 L，两侧都有 r；缺失时沿用分类弦，区间按不可定处理）
    let (lo, hi) = match (&fwd, &bwd) {
        (Some(f), Some(b)) => {
            let (r_f, r_b) = (f.r, b.r);
            ovf(angle_bracket_udeg(r_f, r_b))?
        }
        _ => (lo, hi),
    };
    let err = match (fwd.and_then(|f| f.err), bwd.and_then(|b| b.err)) {
        (Some(e_f), Some(e_b)) => Some(ovf(e_f.checked_add(e_b))?),
        _ => None,
    };
    let (lower, upper, reasons) = match err {
        Some(err) => (
            ovf(lo.checked_sub(err))?.max(0),
            ovf(hi.checked_add(err))?.min(ANGLE_MAX_UDEG),
            Vec::new(),
        ),
        None => (0, ANGLE_MAX_UDEG, vec![WINDOW_UNRESOLVED]),
    };
    let interval = MeasuredInterval {
        lower: Rational::from_int(lower),
        upper: Some(Rational::from_int(upper)),
        unit: Unit::Udeg,
    };
    let mut judgement = judge(&interval, set, false);
    let decided = matches!(judgement.verdict, CheckVerdict::Pass | CheckVerdict::Fail);
    if !reasons.is_empty() && decided {
        judgement = Judgement {
            verdict: CheckVerdict::Uncertain,
            decided_on: None,
            reasons: reasons.clone(),
        };
    }
    if judgement.verdict == CheckVerdict::Pass {
        sink.count_pass(1);
        return Ok(());
    }
    let v = at.pts[j];
    let location = ovf(unscale(v))?;
    let evidence = evidence_at(at.path, at.items, &[v])?;
    sink.push(FindingDraft {
        layers: vec![at.path.to_owned()],
        location,
        measured: MeasuredOut {
            value: lo + (hi - lo) / 2,
            lower,
            upper: Some(upper),
            unit: Unit::Udeg,
            bound_kind: BoundKind::Empirical,
            uncertain: !reasons.is_empty(),
            uncertain_reasons: reasons,
            method: METHOD,
        },
        threshold: ThresholdOut::from_set(set),
        judgement,
        rank_key: 2 * i128::from(lower),
        tie_key: [at.key[0], at.key[1], j as u64, 0, 0, 0],
        basis: BTreeMap::from([("window_nm", ACID_L_MIN_NM.to_string())]),
        evidence,
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// 诊断

/// 走窗步数超过上限：measure_work_budget_exceeded，阻断 `layer:<path>/audit/acid_trap`。
fn budget_diag(path: &str, step_max: u64) -> Diagnostic {
    Diagnostic::new(
        MeasureCode::WorkBudgetExceeded,
        format!(
            "acid_trap of layer {path} needs more than {step_max} window steps; it is not audited"
        ),
    )
    .with_span(file_start(path))
    .blocking([layer_output(path, CHECK)])
}

/// 有轮廓短于走窗：audit_acid_trap_excluded（info，不阻断）。
fn excluded_diag(path: &str, excluded: u64) -> Diagnostic {
    Diagnostic::new(
        AuditCode::AcidTrapExcluded,
        format!(
            "{excluded} contour(s) of layer {path} are shorter than the acid-trap window ({ACID_L_MIN_NM} nm) and are not judged"
        ),
    )
    .with_span(file_start(path))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use copperlens_model::diag::{DiagCode, MeasureCode};
    use copperlens_spec::envelope::success_json;
    use copperlens_spec::request::{AuditParams, AuditRequest};
    use serde_json::Value;

    use super::*;
    use crate::audit::context::selector_context;
    use crate::audit::prepare::prepare;
    use crate::audit::profile::parse;
    use crate::load::load_board;
    use crate::measure::budget::Limits;

    /// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
    fn copper(body: &str) -> String {
        format!(
            "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n"
        )
    }

    /// 逆时针多边形 region（nm 坐标）。
    fn region(pts: &[(i64, i64)]) -> String {
        let mut s = String::from("G36*\n");
        for (i, (x, y)) in pts.iter().chain(&pts[..1]).enumerate() {
            let op = if i == 0 { "D02" } else { "D01" };
            s.push_str(&format!("X{x}Y{y}{op}*\n"));
        }
        s.push_str("G37*\n");
        s
    }

    fn profile_text(threshold: &str) -> String {
        format!(
            r#"{{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{{"check":"acid_trap","when":{{}},"threshold":"{threshold}"}}]}}"#
        )
    }

    fn params(inputs: Vec<PathBuf>, profile_file: Option<PathBuf>) -> AuditParams {
        AuditParams {
            inputs,
            overrides: Vec::new(),
            profile: None,
            profile_file,
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: vec![CHECK],
            layer: Vec::new(),
        }
    }

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn pts(raw: &[(i64, i64)]) -> Vec<ScaledPoint> {
        raw.iter().map(|&(x, y)| ScaledPoint { x, y }).collect()
    }

    #[test]
    fn dir_err_bounds_asin() {
        // sin(ACID_DIR_ERR_UDEG) − CORDIC 误差 ≥ 2δ / L_min：单方向误差 asin(2δ / L_min) ≤ ACID_DIR_ERR_UDEG
        let (_, s) = cos_sin_deg(i128::from(ACID_DIR_ERR_UDEG), UDEG_PER_DEG).unwrap();
        let lhs = (s - TRIG_SLACK_Q62) * i128::from(ACID_L_MIN_NM);
        let rhs = ONE_Q62 * i128::from(2 * ACID_DELTA_NM);
        assert!(lhs >= rhs, "{lhs} < {rhs}");
        assert_eq!(ACID_DELTA_NM, 104);
        assert_eq!(ACID_L_MIN_NM, 13_312);
    }

    #[test]
    fn angle_bracket_exact_axes() {
        let (lo, hi) = angle_bracket_udeg((1, 0), (0, 1)).unwrap();
        assert!(lo <= 90_000_000 && 90_000_000 <= hi, "[{lo}, {hi}]");
        assert!(hi - lo <= 2, "[{lo}, {hi}]");
        // 平行与反向
        let (lo, hi) = angle_bracket_udeg((5, 0), (3, 0)).unwrap();
        assert!(lo == 0 && hi <= 2, "[{lo}, {hi}]");
        let (lo, hi) = angle_bracket_udeg((5, 0), (-3, 0)).unwrap();
        assert!(lo >= 179_999_998 && hi == 180_000_000, "[{lo}, {hi}]");
        // 零向量
        assert_eq!(angle_bracket_udeg((0, 0), (1, 0)), None);
        assert_eq!(angle_at_least((1, 0), (0, 0), 1), None);
    }

    #[test]
    fn angle_bracket_brackets_45_and_135() {
        let (lo, hi) = angle_bracket_udeg((1, 0), (1, 1)).unwrap();
        assert!(
            lo <= 45_000_000 && 45_000_000 <= hi && hi - lo <= 2,
            "[{lo}, {hi}]"
        );
        let (lo, hi) = angle_bracket_udeg((-1, 0), (1, 1)).unwrap();
        assert!(
            lo <= 135_000_000 && 135_000_000 <= hi && hi - lo <= 2,
            "[{lo}, {hi}]"
        );
        assert_eq!(angle_at_least((-1, 0), (1, 1), 134_000_000), Some(true));
        assert_eq!(angle_at_least((-1, 0), (1, 1), 136_000_000), Some(false));
        assert_eq!(angle_at_most((-1, 0), (1, 1), 136_000_000), Some(true));
        assert_eq!(angle_at_most((-1, 0), (1, 1), 134_000_000), Some(false));
        // 大坐标：(12, 5)·10^6 与 (1, 0)·10^7，tan α = 5/12 → α ≈ 22.619865°
        let (lo, hi) = angle_bracket_udeg((10_000_000, 0), (12_000_000, 5_000_000)).unwrap();
        assert!(
            lo <= 22_619_865 && 22_619_865 <= hi && hi - lo <= 2,
            "[{lo}, {hi}]"
        );
    }

    #[test]
    fn concave_sign_convention() {
        let um = 100_000;
        // 逆时针 L 形：(2,1)→(1,1)→(1,2) 处为缺口内角（空气侧 90°）
        let l_shape = pts(&[
            (0, 0),
            (2 * um, 0),
            (2 * um, um),
            (um, um),
            (um, 2 * um),
            (0, 2 * um),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let verts = walker.contour(&l_shape).unwrap().unwrap();
        let flags: Vec<bool> = verts.iter().map(|v| v.concave).collect();
        assert_eq!(flags, [false, false, false, true, false, false]);
        let notch = &verts[3];
        let (lo, hi) = angle_bracket_udeg(notch.u, notch.w).unwrap();
        assert!(lo <= 90_000_000 && 90_000_000 <= hi, "[{lo}, {hi}]");
        // 正方形的外角全部为凸；顺时针的孔则全部为凹（铜在左侧）
        let square = pts(&[(0, 0), (um, 0), (um, um), (0, um)]);
        let verts = walker.contour(&square).unwrap().unwrap();
        assert!(verts.iter().all(|v| !v.concave));
        let hole: Vec<ScaledPoint> = square.iter().rev().copied().collect();
        let verts = walker.contour(&hole).unwrap().unwrap();
        assert!(verts.iter().all(|v| v.concave));
        // 共线：既不凹也不凸
        assert_eq!(concave((-1, 0), (1, 0)), Some(false));
    }

    #[test]
    fn window_skips_short_edges_and_flags_corners() {
        // 直边上每 7 µm 一个顶点、交替 0 / 30 nm 偏移：分类弦跨过 2 个短边
        let zig = pts(&[
            (0, 0),
            (7_000, 30),
            (14_000, 0),
            (21_000, 30),
            (28_000, 0),
            (28_000, 100_000),
            (0, 100_000),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        assert_eq!(
            walker.window(&zig, 0, true).unwrap(),
            Window::Chord {
                chord: (14_000, 0),
                t: 2
            }
        );
        // 顶点 3 的前向窗口跨过 (28000, 0) 的拐角：拐角距 v 7 µm，在环带 [L − 2δ, L + 2δ] 外，S-B 窗口
        // 的参考向量沿竖边、不计入 h，该侧可定；补走不超过已计费的 2 步
        let Window::Chord { t, .. } = walker.window(&zig, 3, true).unwrap() else {
            panic!("wrapped");
        };
        assert_eq!((t, walker.steps), (2, 4));
        let side = sb_side(&mut walker, &zig, 3, true, t, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(side.t, 2);
        assert_eq!(walker.steps, 4);
        assert!(side.r.0 == 7_000 && side.err.is_some(), "{side:?}");
        // 小轮廓：绕回
        let tiny = pts(&[(0, 0), (5_000, 0), (5_000, 5_000), (0, 5_000)]);
        assert_eq!(walker.window(&tiny, 0, true).unwrap(), Window::Wrapped);
        assert!(walker.contour(&tiny).unwrap().is_none());
    }

    #[test]
    fn sb_err_table() {
        // asin_ceil_udeg(n) 是判定式成立的最小 φ：φ 处成立、φ − 1 处不成立
        for num in [208i64, 209, 212, 258, 374] {
            let phi = asin_ceil_udeg(num).unwrap().unwrap();
            let n = u128::try_from(num).unwrap();
            assert!(asin_proven(n, phi).unwrap(), "{num}");
            assert!(!asin_proven(n, phi - 1).unwrap(), "{num}");
        }
        let at = |num: i64| asin_ceil_udeg(num).unwrap().unwrap();
        // h = 0：⌈asin(2δ/L)⌉ 不超过 DIR，DIR 下限只是保守取整
        assert!(at(2 * ACID_DELTA_NM) <= ACID_DIR_ERR_UDEG);
        assert!((899_580..=899_600).contains(&at(209)), "{}", at(209));
        // D-A1：C1 凹角两侧 h ≤ 4 nm 时每侧 ≤ 912_502（集成测试 acid_corpus_short_edges 的上界）
        assert!((912_490..=912_510).contains(&at(212)), "{}", at(212));
        assert!((1_110_510..=1_110_530).contains(&at(258)), "{}", at(258));
        assert!((1_609_930..=1_609_945).contains(&at(374)), "{}", at(374));
        assert_eq!(asin_ceil_udeg(ACID_L_MIN_NM).unwrap(), None);
        assert_eq!(
            asin_ceil_udeg(ACID_L_MIN_NM - 1)
                .unwrap()
                .map(|a| a < 90_000_000),
            Some(true)
        );
    }

    /// |p − v|² 与 r²（nm）。
    fn reaches(p: ScaledPoint, v: ScaledPoint, r: i64) -> bool {
        norm2(diff(p, v)).unwrap() >= u128::try_from(r * r).unwrap()
    }

    #[test]
    fn sb_window_reaches_l_plus_2dw() {
        let r_out = ACID_L_MIN_NM + 2 * ACID_DELTA_NM;
        // 直边 t = 1：r = p₁ − v，h = 0，误差取 DIR；不补走、不计步
        let square = pts(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let side = sb_side(&mut walker, &square, 0, true, 1, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(
            side,
            SbSide {
                r: (100_000, 0),
                h: 0,
                err: Some(ACID_DIR_ERR_UDEG),
                t: 1
            }
        );
        assert_eq!(walker.steps, 0);
        // 顶点间距 6.7 µm：分类走窗停在 13.4 µm（≥ L、< L + 2δ），S-B 补走 1 步到 20.1 µm
        let zig = pts(&[
            (0, 0),
            (6_700, 30),
            (13_400, 0),
            (20_100, 30),
            (26_800, 0),
            (26_800, 100_000),
            (0, 100_000),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let Window::Chord { t: charged, .. } = walker.window(&zig, 0, true).unwrap() else {
            panic!("wrapped");
        };
        assert_eq!((charged, walker.steps), (2, 2));
        let side = sb_side(&mut walker, &zig, 0, true, charged, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(side.t, 3);
        assert!(reaches(zig[3], zig[0], r_out));
        assert!(!reaches(zig[2], zig[0], r_out));
        assert_eq!(walker.steps, 2 + (3 - 2));
        assert!(side.err.is_some(), "{side:?}");
        // 未计费时每步都计数；轮廓短于 L：绕回，没有参考向量
        let tiny = pts(&[(0, 0), (5_000, 0), (5_000, 5_000), (0, 5_000)]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        assert_eq!(
            sb_side(&mut walker, &tiny, 0, true, 0, ACID_DELTA_NM).unwrap(),
            None
        );
        assert_eq!(walker.steps, 4);
        // 补走的步数超过 step_max：Budget
        let mut walker = Walker::new(2).unwrap();
        assert_eq!(
            sb_side(&mut walker, &zig, 0, true, 0, ACID_DELTA_NM),
            Err(Stop::Budget)
        );
    }

    #[test]
    fn sb_h_over_annulus_points() {
        // v = (0, 0)；(5 µm, 400 nm) 是环带外的近顶点拐角（距直线约 395 nm，不得计入 h），环带
        // [L − 2δ, L + 2δ] = [13_104, 13_520] 内有 30 nm 锯齿
        let poly = pts(&[
            (0, 0),
            (5_000, 400),
            (13_000, 0),
            (13_200, 30),
            (13_400, 0),
            (13_600, 30),
            (13_600, 100_000),
            (0, 100_000),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let side = sb_side(&mut walker, &poly, 0, true, 0, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(side.t, 5);
        // 测试内逐网格点暴力枚举前缀上落在环带内的点到直线 (v, r) 的 ⌈距离⌉
        let r = side.r;
        let r_len = norm2(r).unwrap().isqrt();
        let (r_in, r_out) = (
            i128::from(ACID_L_MIN_NM - 2 * ACID_DELTA_NM),
            i128::from(ACID_L_MIN_NM + 2 * ACID_DELTA_NM),
        );
        let mut brute = 0u128;
        for s in 1..=side.t {
            let (a, b) = (poly[s - 1], poly[s]);
            let (e, d) = (diff(a, poly[0]), diff(b, a));
            let n = d.0.abs().max(d.1.abs());
            for k in 0..=n {
                let w = (n * e.0 + k * d.0, n * e.1 + k * d.1);
                let w2 = w.0 * w.0 + w.1 * w.1;
                if w2 >= n * n * r_in * r_in && w2 <= n * n * r_out * r_out {
                    let c = cross(r, w).unwrap().unsigned_abs();
                    brute = brute.max(c.div_ceil(n.unsigned_abs() * r_len));
                }
            }
        }
        assert_eq!(u128::try_from(side.h).unwrap(), brute, "{side:?}");
        assert!((1..=30).contains(&side.h), "{side:?}");
        assert!(side.err.is_some(), "{side:?}");
    }

    #[test]
    fn sb_forward_branch_g2() {
        // ① 环带界点 (−13_200, −100) 落在参考向量 r = (0, 13_312) 的后向半平面：不可定
        let back = pts(&[
            (0, 0),
            (-13_200, -100),
            (0, 13_000),
            (0, 20_000),
            (-30_000, 20_000),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let side = sb_side(&mut walker, &back, 0, true, 0, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(side.r, (0, 13_312));
        assert_eq!(side.err, None, "{side:?}");
        // ② δ_w = 1_810：界点 G = (1_200, 9_700) 在环带 [9_692, 16_932] 内，沿 r 的分量 ≈ 2_928 ∈ (0, 2δ_w]，
        // 2δ_w + h < L（只要求 dot > 0 的 G2′ 会放行），G2″ 不成立
        let poly = pts(&[
            (0, 0),
            (1_200, 9_700),
            (17_000, 0),
            (17_000, -50_000),
            (0, -50_000),
        ]);
        let dw = 1_810;
        let mut walker = Walker::new(u64::MAX).unwrap();
        let side = sb_side(&mut walker, &poly, 0, true, 0, dw)
            .unwrap()
            .unwrap();
        assert_eq!(side.t, 2);
        assert_eq!(side.err, None, "{side:?}");
        let g = diff(poly[1], poly[0]);
        let along = dot(g, side.r).unwrap();
        let r_len = i128::try_from(norm2(side.r).unwrap().isqrt()).unwrap();
        assert!(along > 0, "{side:?}");
        assert!(along <= 2 * i128::from(dw) * (r_len + 1), "{side:?}");
        assert!((9_000..=9_700).contains(&side.h), "{side:?}");
        assert!(2 * dw + side.h < ACID_L_MIN_NM, "{side:?}");
        // ③ 同一折线 δ_w = 104：G 不在环带内，界点都在前向且分量 > 2δ_w
        let mut walker = Walker::new(u64::MAX).unwrap();
        let side = sb_side(&mut walker, &poly, 0, true, 0, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert!(side.err.is_some(), "{side:?}");
    }

    #[test]
    fn sb_unresolved_when_2dw_plus_h_ge_l() {
        // 锐角凸角 (232, 13_300) 恰在距 v ≈ L 处（环带内、沿 r 的分量 ≈ 323 > 2δ），到参考弦的距离
        // h ≈ 13_298 ≥ L − 2δ：不可定
        let poly = pts(&[
            (0, 0),
            (232, 13_300),
            (13_400, 0),
            (20_000, 0),
            (20_000, -50_000),
            (0, -50_000),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let side = sb_side(&mut walker, &poly, 0, true, 0, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(side.t, 3);
        assert!(2 * ACID_DELTA_NM + side.h >= ACID_L_MIN_NM, "{side:?}");
        assert_eq!(side.err, None, "{side:?}");
        // 2δ_w ≥ L：直接不可定，只走到 L
        let square = pts(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]);
        let side = sb_side(&mut walker, &square, 0, true, 1, ACID_L_MIN_NM / 2)
            .unwrap()
            .unwrap();
        assert_eq!((side.r, side.err, side.t), ((100_000, 0), None, 1));
    }

    #[test]
    fn sb_side_long_edges_no_overflow() {
        // ① 两侧各一条 2 mm 直边，t = 1：r 即分类弦 p₁ − v，夹角区间与分类弦逐位相同
        let big = pts(&[
            (0, 0),
            (2_000_000, 0),
            (2_000_000, 2_000_000),
            (0, 2_000_000),
        ]);
        let mut walker = Walker::new(u64::MAX).unwrap();
        let f = sb_side(&mut walker, &big, 0, true, 1, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        let b = sb_side(&mut walker, &big, 0, false, 1, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        let (r_f, r_b) = (f.r, b.r);
        assert_eq!((r_f, r_b), ((2_000_000, 0), (0, 2_000_000)));
        assert_eq!(
            angle_bracket_udeg(r_f, r_b),
            angle_bracket_udeg(diff(big[1], big[0]), diff(big[3], big[0]))
        );
        assert!(f.err.is_some() && b.err.is_some());
        // ② 7 µm 短边接 2 mm 长边，t > 1、N ≈ 1.99e6：r 有界，(L − 1)² ≤ |r|² ≤ (L + 2)²
        let long = pts(&[
            (0, 0),
            (7_000, 30),
            (2_000_000, 0),
            (2_000_000, 2_000_000),
            (0, 2_000_000),
        ]);
        let f = sb_side(&mut walker, &long, 0, true, 0, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        assert_eq!(f.t, 2);
        let r2 = norm2(f.r).unwrap();
        let (lo, hi) = (
            u128::try_from(ACID_L_MIN_NM - 1).unwrap(),
            u128::try_from(ACID_L_MIN_NM + 2).unwrap(),
        );
        assert!((lo * lo..=hi * hi).contains(&r2), "{f:?}");
        let b = sb_side(&mut walker, &long, 0, false, 0, ACID_DELTA_NM)
            .unwrap()
            .unwrap();
        let (r_f, r_b) = (f.r, b.r);
        assert!(angle_bracket_udeg(r_f, r_b).is_some());
        // 跨越点二分的 256 位加法
        assert_eq!(wide_add((0, u128::MAX), (0, 1)), Some((1, 0)));
        assert_eq!(wide_add((u128::MAX, u128::MAX), (0, 1)), None);
    }

    #[test]
    fn tiny_contour_is_excluded() {
        let dir = tempfile::tempdir().unwrap();
        let body = region(&[(0, 0), (5_000, 0), (5_000, 5_000), (0, 5_000)]);
        let layer = write(dir.path(), "l1.gbr", &copper(&body));
        let profile = write(dir.path(), "p.json", &profile_text("60deg"));
        let req = AuditRequest {
            params: params(vec![layer], Some(profile)),
        };
        let text = success_json("audit", crate::audit::run(&req).unwrap()).unwrap();
        let out: Value = serde_json::from_str(&text).unwrap();
        let entry = &out["data"]["checks"][0];
        assert_eq!(entry["check"], "acid_trap", "{out}");
        assert_eq!(entry["scope"], "layer:l1.gbr", "{out}");
        assert_eq!(entry["verdict"], "uncertain", "{out}");
        assert_eq!(
            entry["coverage_loss"],
            serde_json::json!([CONTOURS_EXCLUDED]),
            "{out}"
        );
        let excluded: Vec<&Value> = out["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == "audit_acid_trap_excluded")
            .collect();
        assert_eq!(excluded.len(), 1, "{out}");
        assert_eq!(excluded[0]["severity"], "info");
        assert_eq!(
            excluded[0]["affected_outputs"],
            serde_json::json!([]),
            "{out}"
        );
    }

    #[test]
    fn acid_scope_budget_exceeded_blocks_layer() {
        // L 形 region：有一个空气侧 90° 的凹角
        let mm = 1_000_000;
        let dir = tempfile::tempdir().unwrap();
        let body = region(&[
            (0, 0),
            (2 * mm, 0),
            (2 * mm, mm),
            (mm, mm),
            (mm, 2 * mm),
            (0, 2 * mm),
        ]);
        let file = write(dir.path(), "l1.gbr", &copper(&body));
        let loaded = load_board(&[file], &[]).unwrap();
        let profile = parse(&profile_text("120deg"), false).unwrap();
        let params = params(Vec::new(), None);
        let mut upstream = Vec::new();
        let context = selector_context(&loaded.board, &params, &mut upstream);
        let (pkg, mut budget) = prepare(&loaded, &params, &Limits::DEFAULT, &mut upstream);
        let layer = &pkg.copper[0];
        let mut diags = Vec::new();
        let mut ctx = CheckCtx {
            check: CHECK,
            pkg: &pkg,
            profile: &profile,
            context: &context,
            budget: &mut budget,
            diags: &mut diags,
        };
        let report = scope(&mut ctx, layer, 1);
        assert_eq!(report.scope, Scope::Layer(layer.path.to_owned()));
        assert!(matches!(report.result, ScopeResult::Blocked), "{report:?}");
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(
            diags[0].code,
            DiagCode::from(MeasureCode::WorkBudgetExceeded)
        );
        assert_eq!(
            diags[0].affected_outputs,
            vec![format!("layer:{}/audit/acid_trap", layer.path)]
        );

        // 上限足够时该层正常评估，没有诊断
        let mut diags = Vec::new();
        let mut ctx = CheckCtx {
            check: CHECK,
            pkg: &pkg,
            profile: &profile,
            context: &context,
            budget: &mut budget,
            diags: &mut diags,
        };
        let report = scope(&mut ctx, layer, SPACING_PAIR_EVAL_MAX);
        assert!(
            matches!(report.result, ScopeResult::Evaluated(_)),
            "{report:?}"
        );
        assert!(diags.is_empty(), "{diags:?}");
    }
}
