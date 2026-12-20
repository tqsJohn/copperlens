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
//! - 候选与分组（ISS-20261219-050 / ISS-20261220-001）：每个顶点都按下面的 S-B 测量求区间并判定。S-B 弦
//!   估凹（cross(r_b, r_f) > 0）时区间为 [lo − e, hi + e]（截到 [0°, 180°]）；估凸时真实空气侧角
//!   ≥ 360° − hi − e，hi + e > 180° 或 lo ≤ e（两弦方向相差不超过误差，真实可能是窄缝）时取
//!   [max(0, lo − e), 180°]（估凸候选），否则可证凸（≥ 180°，满足任何 ≤ 180deg 的下限阈值），按
//!   [180°, 180°] 判定且不是候选。标记顶点 = 分类弦凹或（候选且判定非 pass）；
//!   同一轮廓上下标相邻且与组首距离 < L 的标记顶点为一组，组判定取成员最差（fail > uncertain > pass），
//!   代表为最差判定的成员中放宽后 (lower, 下标) 最小者，finding 用代表的区间（judge(代表区间) = 组判定）；
//!   没有标记顶点的轮廓（全部顶点判 pass 或可证凸）按 judge_beyond 计 1 个实体；
//! - 测量（`sb_side`，每个顶点）：前提与推导如下，δ_w 为多边形相对真实边界的位移上界（取值见下面的
//!   δ_w 段），环带 A = {x : L − 2δ_w ≤ |x − v| ≤ L + 2δ_w}。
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
//! - δ_w（`sb_sides`，ISS-20261219-048）：δ_w = max([`ACID_DELTA_NM`], CERT_D_MAX_NM + dev)，dev 为与窗口
//!   包围盒（v 与该侧走到的 p_1…p_t，外扩该图元的 dev + ACID_DELTA_NM + 1）相交的图元偏差的最大值，两侧
//!   取较大者、共用同一 δ_w（v* 的偏移对两侧相同）。dev 只经 spacing 单份原语 `Deviations::of` 取得
//!   （spec 038；region 即 region_deviation，含圆弧起止半径差 r_hi − r_lo；Group 加 scale(D_EMP_NM)），
//!   每层 Dark 与 Clear 图元都计。ArcStroke 另要求外扩盒与圆环 [max(0, r_lo − ⌈w/2⌉), r_hi + ⌈w/2⌉]
//!   相交：真实侧边与端帽上的点到圆心的距离都在 [r_lo − w/2, r_hi + w/2] 内（中心线半径介于两端半径
//!   之间，端帽圆心在两端点），⌈w/2⌉ 与 r_lo / r_hi 的取整只放大圆环；多边形点与真实边界相距 ≤ dev，所以外扩盒与圆环不相交时窗口内
//!   不可能有该图元的多边形点，不计它是健全的（毫米级圆弧走线的包围盒不会放宽远处顶点）。δ_w 最多两轮：
//!   dw0 = ACID_DELTA_NM 走窗求 dw1，dw1 > dw0 时按 dw1 重走（只计超出上一轮终点的步数）求 dw2；
//!   dw2 > dw1 或命中图元的 dev 不可得（溢出 / 两种离散都不可得）时两侧不可定（`window_unresolved`）。
//!   退化圆弧链取 region_deviation 的有限上界 2·r_hi + sag 作 dev（通常 2δ_w ≥ L 而不可定）。常规输入
//!   （没有起止半径差、dev ≤ ACID_DELTA_NM − CERT_D_MAX_NM = 100）δ_w = 104，区间与常数 δ 时逐位相同；
//! - 角度只用整数：dot 与 Q62 CORDIC 的 cos φ（[`cos_sin_deg`]，误差 ≤ 2^8）做 256 位精确比较，二分
//!   得到 angle(r_f, r_b) 的 µdeg 区间 [lo, hi]，按 e_f + e_b 放宽后交给 [`judge`]；走窗中间顶点偏离弦
//!   （跨过拐角或弧）不再强制 uncertain，其影响已计入 h；
//! - 走窗绕回 v 仍未达到 L 的轮廓 excluded：不判角，scope 记 coverage_loss
//!   `acid_trap_contours_excluded`（该层不能 pass）并出 audit_acid_trap_excluded（info）。
//!
//! 检查不另行合成（所用几何已在 prepare 中准入、合成并结算）；工作量为走窗步数（先计数后前进），
//! 每层以 SPACING_PAIR_EVAL_MAX 封顶（每个顶点补走到 L + 2δ_w 时只对超出分类走窗的步数计数，δ_w 第二轮
//! 只对超出第一轮的步数计数），超限该层 blocked（measure_work_budget_exceeded），不输出部分列表。没有
//! 铜层时 board scope 为 not_applicable(no_copper_layer)。

use std::collections::BTreeMap;

use copperlens_geom::distance::isqrt_floor_ceil;
use copperlens_geom::expand::{Item, Shape};
use copperlens_geom::flatten::{mul_wide, FLATTEN_TOLERANCE_NM};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{ScaledPoint, ScaledShape, SCALE_S};
use copperlens_geom::spacing::{ovf, scale, unscale, Deviations, Overflow};
use copperlens_geom::trig::cos_sin_deg;
use copperlens_model::diag::{AuditCode, Diagnostic, MeasureCode};
use copperlens_model::graphics::{Arc, BBox};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::Point;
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
use crate::measure::config::{CERT_D_MAX_NM, D_EMP_NM, SPACING_PAIR_EVAL_MAX};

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

/// 候选顶点组：从第一个未标记顶点开始按下标循环，相邻的标记顶点（flagged）且与组首距离 < L 的归为一组。
fn groups(pts: &[ScaledPoint], flagged: &[bool], l2: u128) -> Result<Vec<Vec<usize>>, Overflow> {
    let n = flagged.len();
    let start = flagged.iter().position(|&f| !f).unwrap_or(0);
    let mut out = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for t in 0..n {
        let j = (start + t) % n;
        if !flagged[j] {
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
// δ_w（模块文档的 δ_w 段）

/// ArcStroke 的圆环：真实边界（侧边与端帽）上的点到 center 的距离 ∈ [rho_lo, rho_hi]（nm）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ring {
    center: Point,
    rho_lo: i64,
    rho_hi: i64,
}

impl Ring {
    /// 包围盒 b（nm）与圆环相交：b 到 center 的最近距离 ≤ rho_hi 且最远距离 ≥ rho_lo（平方比较，i128
    /// checked，溢出返回 Err(Overflow)）。盒连通且距离函数连续，故盒与圆环相交 ⇔ [dmin, dmax] 与
    /// [rho_lo, rho_hi] 相交。
    fn meets(&self, b: BBox) -> Result<bool, Overflow> {
        // 每轴：(最近距离分量, 最远距离分量)
        let axis = |lo: i64, hi: i64, c: i64| -> (i128, i128) {
            let (lo, hi, c) = (i128::from(lo), i128::from(hi), i128::from(c));
            let near = if c < lo {
                lo - c
            } else if c > hi {
                c - hi
            } else {
                0
            };
            (near, (lo - c).abs().max((hi - c).abs()))
        };
        let (nx, fx) = axis(b.min.x.0, b.max.x.0, self.center.x.0);
        let (ny, fy) = axis(b.min.y.0, b.max.y.0, self.center.y.0);
        let sum_sq = |x: i128, y: i128| x.checked_mul(x)?.checked_add(y.checked_mul(y)?);
        let sq = |r: i64| i128::from(r).checked_mul(i128::from(r));
        let (dmin2, dmax2) = (ovf(sum_sq(nx, ny))?, ovf(sum_sq(fx, fy))?);
        let (lo2, hi2) = (ovf(sq(self.rho_lo))?, ovf(sq(self.rho_hi))?);
        Ok(dmin2 <= hi2 && dmax2 >= lo2)
    }
}

/// 圆弧两端半径的 (⌊较小者⌋, ⌈较大者⌉)（nm）。
fn arc_radii(arc: &Arc) -> Result<(i64, i64), Overflow> {
    let r = |p: Point| -> Result<(u128, u128), Overflow> {
        let d = (
            i128::from(p.x.0) - i128::from(arc.center.x.0),
            i128::from(p.y.0) - i128::from(arc.center.y.0),
        );
        Ok(isqrt_floor_ceil(ovf(norm2(d))?))
    };
    let (a, b) = (r(arc.start)?, r(arc.end)?);
    let lo = i64::try_from(a.0.min(b.0)).map_err(|_| Overflow)?;
    let hi = i64::try_from(a.1.max(b.1)).map_err(|_| Overflow)?;
    Ok((lo, hi))
}

/// 一个图元的偏差特征：墨迹包围盒（nm）、dev（`Deviations::of` 的缩放单位值换算为 nm 向上取整；
/// None = 不可得）与 ArcStroke 的圆环 [max(0, r_lo − ⌈w/2⌉), r_hi + ⌈w/2⌉]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DevFeature {
    bbox: BBox,
    dev: Option<i64>,
    ring: Option<Ring>,
}

impl DevFeature {
    /// 窗口包围盒的外扩量 dev + ACID_DELTA_NM + 1（nm；dev 不可得时按 0 外扩）。
    fn reach(&self) -> Result<i64, Overflow> {
        ovf(self
            .dev
            .unwrap_or(0)
            .checked_add(ACID_DELTA_NM)
            .and_then(|r| r.checked_add(1)))
    }
}

/// 本层的偏差特征；index 按各特征包围盒外扩 reach 后检索（窗口盒外扩 reach 与特征盒相交 ⇔ 窗口盒与
/// 特征盒外扩 reach 相交）。
struct DevFeatures {
    feats: Vec<DevFeature>,
    index: ItemIndex,
}

impl DevFeatures {
    fn new(feats: Vec<DevFeature>) -> Result<DevFeatures, Overflow> {
        let boxes = feats
            .iter()
            .map(|f| Ok(inflate(f.bbox, f.reach()?)))
            .collect::<Result<Vec<BBox>, Overflow>>()?;
        Ok(DevFeatures {
            index: ItemIndex::new(&boxes),
            feats,
        })
    }
}

/// 本层全部图元（Dark 与 Clear 都计）的偏差特征。dev 只经 spacing 原语 `Deviations::of`（region 即
/// region_deviation，含起止半径差；Group 加 scale(D_EMP_NM)，与 spacing 调用点同口径）取得。
fn dev_features(items: &[Item]) -> Result<DevFeatures, Overflow> {
    let mut deviations = Deviations::new(ovf(scale(D_EMP_NM))?);
    let mut feats = Vec::with_capacity(items.len());
    for item in items {
        let dev = match deviations.of(&item.shape) {
            Some(d) => Some(ovf(d.checked_add(SCALE_S - 1))? / SCALE_S),
            None => None,
        };
        let ring = match &item.shape {
            Shape::ArcStroke { arc, width } => {
                let (r_lo, r_hi) = arc_radii(arc)?;
                let half_hi = ovf(width.0.checked_add(1))? / 2;
                Some(Ring {
                    center: arc.center,
                    rho_lo: (r_lo - half_hi).max(0),
                    rho_hi: ovf(r_hi.checked_add(half_hi))?,
                })
            }
            _ => None,
        };
        feats.push(DevFeature {
            bbox: item.bbox(),
            dev,
            ring,
        });
    }
    DevFeatures::new(feats)
}

/// 与窗口包围盒 b（nm，外扩各特征的 reach）相交的特征的 max dev（没有命中时为 0）；ArcStroke 另要求外扩盒
/// 与其圆环相交。命中特征 dev 不可得 → Ok(None)。
fn window_dev(devs: &DevFeatures, b: BBox) -> Result<Option<i64>, Overflow> {
    let mut out = 0i64;
    for k in devs.index.intersecting(b) {
        let f = &devs.feats[k as usize];
        if let Some(ring) = f.ring {
            // 外扩盒与圆环不相交时盒附近不可能有该图元的多边形点，不计
            if !ring.meets(inflate(b, f.reach()?))? {
                continue;
            }
        }
        let Some(dev) = f.dev else {
            return Ok(None);
        };
        out = out.max(dev);
    }
    Ok(Some(out))
}

/// δ_w = max(ACID_DELTA_NM, CERT_D_MAX_NM + dev)（nm）。
fn delta_w(dev: i64) -> Result<i64, Overflow> {
    Ok(ovf(CERT_D_MAX_NM.checked_add(dev))?.max(ACID_DELTA_NM))
}

/// 顶点 pts[i] 一侧走到 t 步的窗口包围盒（v、p_1…p_t，nm）。纯函数、不计步数：只重读已计费的 t 步。
fn side_box(pts: &[ScaledPoint], i: usize, forward: bool, t: usize) -> Result<BBox, Overflow> {
    let n = pts.len();
    let at = |s: usize| ovf(unscale(pts[walk_at(n, i, forward, s)])).map(BBox::from_point);
    let mut b = at(0)?;
    for s in 1..=t {
        b = b.union(at(s)?);
    }
    Ok(b)
}

/// 顶点两侧的 S-B 窗口与共用的 δ_w（None = 不可定：dev 不可得或第二轮仍增长）。
#[derive(Debug, PartialEq, Eq)]
struct Sides {
    fwd: Option<SbSide>,
    bwd: Option<SbSide>,
    dw: Option<i64>,
}

/// 顶点 pts[i]（两侧分类走窗为 vert）的 S-B 窗口，δ_w 最多两轮：dw0 = ACID_DELTA_NM 走两侧窗口，按两窗
/// 包围盒的 window_dev 求 dw1；dw1 > dw0 时按 dw1 重走（charged_t 取上一轮终点，只计超出部分）求 dw2，
/// dw2 > dw1 时 δ_w 不可定。任一侧没有参考向量（绕回）时不再迭代：该顶点已不可定。
fn sb_sides(
    walker: &mut Walker,
    devs: &DevFeatures,
    pts: &[ScaledPoint],
    i: usize,
    vert: &Vertex,
) -> Result<Sides, Stop> {
    let (mut dw, mut charged, mut last) = (ACID_DELTA_NM, (vert.tu, vert.tw), false);
    loop {
        let fwd = sb_side(walker, pts, i, true, charged.0, dw)?;
        let bwd = sb_side(walker, pts, i, false, charged.1, dw)?;
        let (Some(f), Some(b)) = (&fwd, &bwd) else {
            return Ok(Sides {
                fwd,
                bwd,
                dw: Some(dw),
            });
        };
        let dev_f = window_dev(devs, side_box(pts, i, true, f.t)?)?;
        let dev_b = window_dev(devs, side_box(pts, i, false, b.t)?)?;
        let next = match (dev_f, dev_b) {
            (Some(d_f), Some(d_b)) => delta_w(d_f.max(d_b))?,
            _ => return Ok(Sides { fwd, bwd, dw: None }),
        };
        if next <= dw {
            return Ok(Sides {
                fwd,
                bwd,
                dw: Some(dw),
            });
        }
        if last {
            return Ok(Sides { fwd, bwd, dw: None });
        }
        charged = (charged.0.max(f.t), charged.1.max(b.t));
        dw = next;
        last = true;
    }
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
    let devs = dev_features(items)?;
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
            let mut measured = Vec::with_capacity(verts.len());
            for (j, vert) in verts.iter().enumerate() {
                measured.push(measure(set, &mut walker, &devs, pts, j, vert)?);
            }
            let flagged: Vec<bool> = verts
                .iter()
                .zip(&measured)
                .map(|(v, m)| {
                    v.concave || (m.candidate && m.judgement.verdict != CheckVerdict::Pass)
                })
                .collect();
            let groups = groups(pts, &flagged, walker.l2)?;
            if groups.is_empty() {
                // 前提（judge_beyond）：全部顶点的 S-B 区间判 pass 或可证凸（空气侧角 ≥ 180°）
                sink.count_beyond(1, set, false);
                continue;
            }
            let at = Site {
                path,
                items,
                pts,
                key: [s as u64, c as u64],
            };
            for group in groups {
                judge_group(&mut sink, set, &at, &measured, &group)?;
            }
        }
    }
    if excluded > 0 {
        sink.coverage_loss(CONTOURS_EXCLUDED);
    }
    Ok((sink, excluded))
}

/// 一组候选顶点所在的轮廓。
struct Site<'a> {
    path: &'a str,
    items: &'a [Item],
    pts: &'a [ScaledPoint],
    /// (形状下标, 轮廓下标：0 为外轮廓，孔从 1 起)。
    key: [u64; 2],
}

/// 一个顶点的 S-B 判定（模块文档的“候选与分组”段）。
#[derive(Debug)]
struct Measured {
    /// 放宽后的空气侧角区间 [lower, upper]（µdeg）。
    lower: i64,
    upper: i64,
    /// measured.value（测量弦夹角区间的中点；可证凸时 180°）。
    value: i64,
    /// 任一侧不可定（区间 [0°, 180°]，window_unresolved）。
    unresolved: bool,
    /// 可能低于 180°（S-B 估凹、估凸但区间触及 180°，或不可定）；可证凸的顶点为 false。
    candidate: bool,
    judgement: Judgement,
}

/// 测量弦夹角 [lo, hi] 按两侧误差和 err 放宽后的空气侧角区间（µdeg）。S-B 估凹（concave，即
/// cross(r_b, r_f) > 0）时为 [lo − err, hi + err] 截到 [0°, 180°]。估凸时只有真实弦越过共线才可能变凹：
/// 越过 180°（hi + err > 180°，真实空气侧角 ≥ 360° − hi − err ≥ lo − err）或越过 0°（lo ≤ err，两弦方向
/// 相差不超过误差，真实可能是空气侧角 ≤ err − lo 的窄缝）时取 [max(0, lo − err), 180°]；否则 None（空气
/// 侧角 ≥ 180°，满足任何 ≤ 180deg 的下限阈值）。
fn widen(concave: bool, lo: i64, hi: i64, err: i64) -> Result<Option<(i64, i64)>, Overflow> {
    let lower = ovf(lo.checked_sub(err))?.max(0);
    let upper = ovf(hi.checked_add(err))?;
    if concave {
        return Ok(Some((lower, upper.min(ANGLE_MAX_UDEG))));
    }
    Ok((upper > ANGLE_MAX_UDEG || lo <= err).then_some((lower, ANGLE_MAX_UDEG)))
}

/// 顶点 pts[j]（两侧分类走窗为 vert）的 S-B 区间与判定：两侧补走 S-B 窗口（δ_w 按窗口附近图元偏差
/// 取值，见 [`sb_sides`]），区间见 [`widen`]；不可定时 [0°, 180°]，pass / fail 改判 uncertain。可证凸的
/// 顶点按 [180°, 180°] 判定（候选集合规则仍经 [`judge`]）。
fn measure(
    set: &ThresholdSet,
    walker: &mut Walker,
    devs: &DevFeatures,
    pts: &[ScaledPoint],
    j: usize,
    vert: &Vertex,
) -> Result<Measured, Stop> {
    let Sides { fwd, bwd, dw } = sb_sides(walker, devs, pts, j, vert)?;
    // 测量弦：两侧参考向量 r_f、r_b（分类走窗已达到 L，两侧都有 r；缺失时沿用分类弦，区间按不可定处理）
    let (r_f, r_b) = match (&fwd, &bwd) {
        (Some(f), Some(b)) => (f.r, b.r),
        _ => (vert.u, vert.w),
    };
    let (lo, hi) = ovf(angle_bracket_udeg(r_f, r_b))?;
    let err = match (dw, fwd.and_then(|f| f.err), bwd.and_then(|b| b.err)) {
        (Some(_), Some(e_f), Some(e_b)) => Some(ovf(e_f.checked_add(e_b))?),
        _ => None,
    };
    let value = lo + (hi - lo) / 2;
    let (lower, upper, value, candidate) = match err {
        None => (0, ANGLE_MAX_UDEG, value, true),
        Some(err) => match widen(ovf(concave(r_b, r_f))?, lo, hi, err)? {
            Some((lower, upper)) => (lower, upper, value, true),
            None => (ANGLE_MAX_UDEG, ANGLE_MAX_UDEG, ANGLE_MAX_UDEG, false),
        },
    };
    let unresolved = err.is_none();
    let interval = MeasuredInterval {
        lower: Rational::from_int(lower),
        upper: Some(Rational::from_int(upper)),
        unit: Unit::Udeg,
    };
    let mut judgement = judge(&interval, set, false);
    let decided = matches!(judgement.verdict, CheckVerdict::Pass | CheckVerdict::Fail);
    if unresolved && decided {
        judgement = Judgement {
            verdict: CheckVerdict::Uncertain,
            decided_on: None,
            reasons: vec![WINDOW_UNRESOLVED],
        };
    }
    Ok(Measured {
        lower,
        upper,
        value,
        unresolved,
        candidate,
        judgement,
    })
}

/// 判定的严重程度：fail > 其余非 pass > pass。
fn severity(v: CheckVerdict) -> u8 {
    match v {
        CheckVerdict::Pass => 0,
        CheckVerdict::Fail => 2,
        _ => 1,
    }
}

/// 一个候选顶点组：组判定取成员最差，代表为最差判定的成员中 (lower, j) 最小者（finding 用代表的区间，
/// judge(代表区间) = 组判定）；组判定 pass 只计数，否则推入 finding。
fn judge_group(
    sink: &mut FindingSink,
    set: &ThresholdSet,
    at: &Site<'_>,
    measured: &[Measured],
    group: &[usize],
) -> Result<(), Stop> {
    let key = |j: usize| {
        let m = &measured[j];
        (std::cmp::Reverse(severity(m.judgement.verdict)), m.lower, j)
    };
    let Some(j) = group.iter().copied().min_by_key(|&j| key(j)) else {
        return Ok(());
    };
    let m = &measured[j];
    if m.judgement.verdict == CheckVerdict::Pass {
        sink.count_pass(1);
        return Ok(());
    }
    let reasons = if m.unresolved {
        vec![WINDOW_UNRESOLVED]
    } else {
        Vec::new()
    };
    let (lower, upper) = (m.lower, m.upper);
    let v = at.pts[j];
    let location = ovf(unscale(v))?;
    let evidence = evidence_at(at.path, at.items, &[v])?;
    sink.push(FindingDraft {
        layers: vec![at.path.to_owned()],
        location,
        measured: MeasuredOut {
            value: m.value,
            lower,
            upper: Some(upper),
            unit: Unit::Udeg,
            bound_kind: BoundKind::Empirical,
            uncertain: !reasons.is_empty(),
            uncertain_reasons: reasons,
            method: METHOD,
        },
        threshold: ThresholdOut::from_set(set),
        judgement: m.judgement.clone(),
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

    use copperlens_geom::expand::ItemOrigin;
    use copperlens_model::attrs::AttrSetId;
    use copperlens_model::diag::{DiagCode, MeasureCode};
    use copperlens_model::graphics::{ArcDir, Contour, Polarity, RegionValidity, Segment, SrcPos};
    use copperlens_model::nm::Nm;
    use copperlens_spec::envelope::success_json;
    use copperlens_spec::request::{AuditParams, AuditRequest};
    use serde_json::Value;

    use super::*;
    use crate::audit::context::selector_context;
    use crate::audit::judge::{parse_threshold, Comparator, RuleSeverity, ThresholdCandidate};
    use crate::audit::prepare::prepare;
    use crate::audit::profile::parse;
    use crate::load::{load_board, synthetic_kind};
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

    fn p(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn bx(x0: i64, y0: i64, x1: i64, y1: i64) -> BBox {
        BBox {
            min: p(x0, y0),
            max: p(x1, y1),
        }
    }

    /// Dark 图元。
    fn item(shape: Shape) -> Item {
        Item {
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
        }
    }

    fn ccw(start: Point, end: Point, center: Point) -> Arc {
        Arc {
            start,
            end,
            center,
            dir: ArcDir::Ccw,
            full_circle: false,
        }
    }

    #[test]
    fn window_dev_cases() {
        let mut reference = Deviations::new(scale(D_EMP_NM).unwrap());
        let one = |shape: &Shape| dev_features(&[item(shape.clone())]).unwrap();
        let at = |devs: &DevFeatures, x: i64, y: i64| window_dev(devs, bx(x, y, x, y)).unwrap();
        // Circle / Stroke：dev 即 spacing 原语的值（SCALE_S = 1）；远处的盒不命中
        let circle = Shape::Circle {
            center: p(0, 0),
            diameter: Nm(300_000),
        };
        let devs = one(&circle);
        let dev = reference.of(&circle).unwrap();
        assert_eq!(devs.feats[0].dev, Some(dev));
        assert_eq!(devs.feats[0].ring, None);
        assert_eq!(at(&devs, 150_000, 0), Some(dev));
        assert_eq!(at(&devs, 5_000_000, 5_000_000), Some(0));
        let stroke = Shape::Stroke {
            from: p(0, 0),
            to: p(1_000_000, 0),
            width: Nm(250_000),
        };
        let devs = one(&stroke);
        let dev = reference.of(&stroke).unwrap();
        assert!((1..=ACID_DELTA_NM - CERT_D_MAX_NM).contains(&dev), "{dev}");
        assert_eq!(at(&devs, 500_000, 125_000), Some(dev));
        // Polygon = 0
        let polygon = Shape::Polygon {
            vertices: vec![p(0, 0), p(100_000, 0), p(100_000, 100_000), p(0, 100_000)],
        };
        let devs = one(&polygon);
        assert_eq!(devs.feats[0].dev, Some(0));
        assert_eq!(at(&devs, 50_000, 0), Some(0));
        // Region：圆心原点、起点半径 ≈ 1_001_500、终点半径 1 mm 的圆弧，dev 含起止半径差
        let s = p(-11_054, 1_001_439);
        let region = Shape::Region {
            contours: vec![Contour {
                start: s,
                segments: vec![
                    Segment::Arc(ccw(s, p(-1_000_000, 0), p(0, 0))),
                    Segment::Line { to: s },
                ],
                pos: SrcPos {
                    byte_start: 0,
                    byte_end: 0,
                    line: 1,
                    col: 1,
                },
            }],
            validity: RegionValidity::Valid,
        };
        let devs = one(&region);
        let dev = reference.of(&region).unwrap();
        assert!(dev >= 1_500, "{dev}");
        assert_eq!(devs.feats[0].dev, Some(dev));
        assert_eq!(at(&devs, -11_054, 1_001_439), Some(dev));
        assert!(delta_w(dev).unwrap() > ACID_DELTA_NM);
        // ArcStroke：圆环 [1 mm − 50 µm, 1 mm + 50 µm]；包围盒内、圆环外的盒不命中，圆环上的盒命中
        let arc_stroke = Shape::ArcStroke {
            arc: ccw(p(1_000_000, 0), p(0, 1_000_000), p(0, 0)),
            width: Nm(100_000),
        };
        let devs = one(&arc_stroke);
        let dev = reference.of(&arc_stroke).unwrap();
        assert_eq!(
            devs.feats[0].ring,
            Some(Ring {
                center: p(0, 0),
                rho_lo: 950_000,
                rho_hi: 1_050_000
            })
        );
        let b = devs.feats[0].bbox;
        assert!(b.min.x.0 <= 100_000 && b.min.y.0 <= 100_000, "{b:?}");
        assert_eq!(at(&devs, 100_000, 100_000), Some(0));
        assert_eq!(at(&devs, 707_107, 707_107), Some(dev));
        // dev 不可得：命中即传播 None，不命中不影响
        let devs = DevFeatures::new(vec![
            DevFeature {
                bbox: bx(0, 0, 10, 10),
                dev: Some(50),
                ring: None,
            },
            DevFeature {
                bbox: bx(0, 0, 10, 10),
                dev: None,
                ring: None,
            },
        ])
        .unwrap();
        assert_eq!(at(&devs, 100, 100), None);
        assert_eq!(at(&devs, 1_000, 1_000), Some(0));
    }

    #[test]
    fn dw_floor_keeps_regular_input() {
        assert_eq!(delta_w(0).unwrap(), ACID_DELTA_NM);
        assert_eq!(
            delta_w(ACID_DELTA_NM - CERT_D_MAX_NM).unwrap(),
            ACID_DELTA_NM
        );
        assert_eq!(
            delta_w(ACID_DELTA_NM - CERT_D_MAX_NM + 1).unwrap(),
            ACID_DELTA_NM + 1
        );
        // L 形多边形（dev 0）加穿过凹角的 0.25 mm 走线（dev ≤ 100）：δ_w = 104，两侧窗口与
        // sb_side(ACID_DELTA_NM) 逐位相同，步数相同
        let um = 100_000;
        let raw = [
            (0, 0),
            (2 * um, 0),
            (2 * um, um),
            (um, um),
            (um, 2 * um),
            (0, 2 * um),
        ];
        let l_shape = pts(&raw);
        let stroke = Shape::Stroke {
            from: p(0, 0),
            to: p(2 * um, 2 * um),
            width: Nm(250_000),
        };
        assert!(
            Deviations::new(scale(D_EMP_NM).unwrap())
                .of(&stroke)
                .unwrap()
                <= ACID_DELTA_NM - CERT_D_MAX_NM
        );
        let polygon = Shape::Polygon {
            vertices: raw.iter().map(|&(x, y)| p(x, y)).collect(),
        };
        let devs = dev_features(&[item(polygon), item(stroke)]).unwrap();
        let mut walker = Walker::new(u64::MAX).unwrap();
        let verts = walker.contour(&l_shape).unwrap().unwrap();
        let mut plain = Walker::new(u64::MAX).unwrap();
        plain.contour(&l_shape).unwrap().unwrap();
        let sides = sb_sides(&mut walker, &devs, &l_shape, 3, &verts[3]).unwrap();
        let expect = Sides {
            fwd: sb_side(&mut plain, &l_shape, 3, true, verts[3].tu, ACID_DELTA_NM).unwrap(),
            bwd: sb_side(&mut plain, &l_shape, 3, false, verts[3].tw, ACID_DELTA_NM).unwrap(),
            dw: Some(ACID_DELTA_NM),
        };
        assert_eq!(sides, expect);
        assert_eq!(walker.steps, plain.steps);
    }

    #[test]
    fn dw_second_round_growth_is_unresolved() {
        // v = (0, 0)；前向沿 x 轴每 100 nm 一个顶点到 30 µm，后向一步到 (0, 30 µm)
        let mut raw: Vec<(i64, i64)> = (0..=300).map(|k| (100 * k, 0)).collect();
        raw.extend([(30_000, 30_000), (0, 30_000)]);
        let poly = pts(&raw);
        // A（dev 300）贴着第一轮前向窗口（走到 (13_600, 0)）：dw1 = 304；B 只与第二轮窗口（走到
        // (14_000, 0)）外扩 dev_B + δ + 1 后相交
        let a = DevFeature {
            bbox: bx(5_000, -300, 6_000, -200),
            dev: Some(300),
            ring: None,
        };
        let b = |dev: i64| DevFeature {
            bbox: bx(14_200, -100, 14_300, 0),
            dev: Some(dev),
            ring: None,
        };
        let run = |feats: Vec<DevFeature>| {
            let devs = DevFeatures::new(feats).unwrap();
            let mut walker = Walker::new(u64::MAX).unwrap();
            let Window::Chord { chord: u, t: tu } = walker.window(&poly, 0, true).unwrap() else {
                panic!("wrapped");
            };
            let Window::Chord { chord: w, t: tw } = walker.window(&poly, 0, false).unwrap() else {
                panic!("wrapped");
            };
            assert_eq!((tu, tw, walker.steps), (134, 1, 135));
            let vert = Vertex {
                u,
                w,
                tu,
                tw,
                concave: false,
            };
            let sides = sb_sides(&mut walker, &devs, &poly, 0, &vert).unwrap();
            (sides, walker.steps)
        };
        // 只有 A：第二轮 dw2 = dw1 = 304，可定；第二轮重走只计超出第一轮终点 136 的 4 步
        let (sides, steps) = run(vec![a]);
        assert_eq!(sides.dw, Some(304));
        let fwd = sides.fwd.unwrap();
        assert_eq!(fwd.t, 140);
        assert!(fwd.err.is_some() && sides.bwd.unwrap().err.is_some());
        assert_eq!(steps, 135 + (136 - 134) + (140 - 136));
        // B 的 dev ≤ 300：dw2 = 304 不增长
        let (sides, _) = run(vec![a, b(200)]);
        assert_eq!(sides.dw, Some(304));
        // B 的 dev = 400：dw2 = 404 > dw1，δ_w 不可定
        let (sides, steps) = run(vec![a, b(400)]);
        assert_eq!(sides.dw, None);
        assert_eq!(steps, 135 + (136 - 134) + (140 - 136));
        // 第一轮就命中 dev 不可得的特征：不可定
        let undecidable = DevFeature {
            bbox: bx(5_000, -50, 6_000, -40),
            dev: None,
            ring: None,
        };
        let (sides, _) = run(vec![undecidable]);
        assert_eq!(sides.dw, None);
    }

    #[test]
    fn convex_candidate_interval_reaches_180() {
        let err = 2 * ACID_DIR_ERR_UDEG;
        // 估凸、hi + e > 180°：[max(0, lo − e), 180°]
        assert_eq!(
            widen(false, 179_000_000, 179_500_000, err).unwrap(),
            Some((177_209_400, 180_000_000))
        );
        // 估凸、hi + e = 180°：真实空气侧角 ≥ 180°，不是候选
        assert_eq!(widen(false, 178_209_400, 178_209_400, err).unwrap(), None);
        assert_eq!(widen(false, 170_000_000, 170_000_001, err).unwrap(), None);
        // 估凸、两弦方向相差 ≤ e（lo ≤ e）：真实可能越过 0° 成为窄缝，[0, 180°]
        assert_eq!(
            widen(false, 1_000_000, 1_000_001, err).unwrap(),
            Some((0, 180_000_000))
        );
        assert_eq!(widen(false, 0, 1, err).unwrap(), Some((0, 180_000_000)));
        assert_eq!(widen(false, err + 1, err + 2, err).unwrap(), None);
        // 估凹：[lo − e, hi + e] 截到 [0°, 180°]
        assert_eq!(
            widen(true, 179_000_000, 179_500_000, err).unwrap(),
            Some((177_209_400, 180_000_000))
        );
        assert_eq!(
            widen(true, 40_000_000, 40_000_001, err).unwrap(),
            Some((38_209_400, 41_790_601))
        );
        assert_eq!(
            widen(true, 1_000_000, 1_000_001, err).unwrap(),
            Some((0, 2_790_601))
        );
    }

    /// 阈值文本 threshold 的单候选集合（下限、含端点）。
    fn set_of(threshold: &str) -> ThresholdSet {
        ThresholdSet {
            candidates: vec![ThresholdCandidate {
                threshold: Some(parse_threshold(threshold).unwrap()),
                comparator: Comparator::MinInclusive,
                severity: RuleSeverity::Warning,
                rule: None,
                source: None,
            }],
            ambiguity: Vec::new(),
        }
    }

    /// 区间 [lower, upper] 已判定的顶点。
    fn decided(set: &ThresholdSet, lower: i64, upper: i64) -> Measured {
        let interval = MeasuredInterval {
            lower: Rational::from_int(lower),
            upper: Some(Rational::from_int(upper)),
            unit: Unit::Udeg,
        };
        Measured {
            lower,
            upper,
            value: lower + (upper - lower) / 2,
            unresolved: false,
            candidate: true,
            judgement: judge(&interval, set, false),
        }
    }

    #[test]
    fn group_worst_member_decides() {
        let set = set_of("176deg");
        // j = 0 pass、j = 1 uncertain（lower 最小）、j = 2 fail
        let measured = vec![
            decided(&set, 177_000_000, 180_000_000),
            decided(&set, 170_000_000, 180_000_000),
            decided(&set, 171_000_000, 175_000_000),
        ];
        let verdicts: Vec<CheckVerdict> = measured.iter().map(|m| m.judgement.verdict).collect();
        assert_eq!(
            verdicts,
            [
                CheckVerdict::Pass,
                CheckVerdict::Uncertain,
                CheckVerdict::Fail
            ]
        );
        let raw = pts(&[(0, 0), (2_000, 0), (4_000, 0)]);
        let at = Site {
            path: "l1.gbr",
            items: &[],
            pts: &raw,
            key: [0, 0],
        };
        let run = |group: &[usize]| {
            let mut sink = FindingSink::new(CHECK, Scope::Layer("l1.gbr".to_owned()));
            judge_group(&mut sink, &set, &at, &measured, group).unwrap();
            format!("{sink:?}")
        };
        // 代表 pass（lower 较大）、另一成员 fail → 组 fail，finding 为 fail 成员的区间
        let text = run(&[0, 2]);
        assert!(text.contains("pass: 0, fail: 1, uncertain: 0"), "{text}");
        assert!(text.contains("lower: 171000000"), "{text}");
        // lower 最小的成员 uncertain、另一成员 fail → 代表取 fail 成员（D-A5）
        let text = run(&[0, 1, 2]);
        assert!(text.contains("pass: 0, fail: 1, uncertain: 0"), "{text}");
        assert!(text.contains("lower: 171000000"), "{text}");
        // 全部 pass → 只计 1 个 pass 实体
        let text = run(&[0]);
        assert!(text.contains("pass: 1, fail: 0, uncertain: 0"), "{text}");
        assert!(text.contains("kept: []"), "{text}");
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
