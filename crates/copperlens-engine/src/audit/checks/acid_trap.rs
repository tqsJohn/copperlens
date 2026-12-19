//! acid_trap 检查。所有者：TASK-015
//!
//! 酸角是铜边界上空气侧楔角过小的凹顶点（蚀刻液滞留）。检查只在 profile 显式给出 deg 阈值时运行
//! （opt-in，severity 固定 warning；编排见 [`crate::audit::evaluate`]），逐铜层（scope = 层，path
//! 字节序）评估合成形状（外轮廓逆时针、孔顺时针，铜在前进方向左侧）的每条轮廓：
//!
//! - 布尔输出不带顶点来源，圆弧离散与布尔取整会产生几 nm 的短边，逐边取方向会误报。方向改由整数
//!   走窗估计：从顶点 v 沿轮廓两侧逐顶点前进到第一个 |p_k − v| ≥ L（L = [`ACID_L_MIN_NM`]）的顶点，
//!   取弦 u = p_k − v。每个端点相对真实边界位移 ≤ δ = [`ACID_DELTA_NM`]，DIR = [`ACID_DIR_ERR_UDEG`]
//!   ≥ asin(2δ / L)；
//! - 走窗跨过真实拐角或弧（中间顶点偏离弦超过 2δ）时该顶点为 spans_corner：pass / fail 一律改判
//!   uncertain（`window_spans_corner`）；
//! - 曲率误差（DD-G13 前缀截断）：本层每个图元（Dark 与 Clear）登记曲线特征（包围盒 + 半径下界：
//!   圆、圆头端帽、圆弧走线侧边、region 圆弧；Group 部件递归，嵌套 Group 半径不可定）。圆弧走线的
//!   侧边登记为圆环特征（圆心 c、径向范围 [ρ_lo, ρ_hi] = [r_lo − ⌈w/2⌉, r_hi + ⌈w/2⌉]）：包围盒粗筛后
//!   按查询盒到圆心的距离区间 [dmin, dmax] 与 [ρ_lo, ρ_hi] 是否相交精确判定；真实侧边点到圆心的距离
//!   必在 [ρ_lo, ρ_hi] 内，过滤只排除不可能含侧边的盒，(1)–(3) 的推导不变。每侧取两个
//!   包围盒：整窗 v、p_1…p_k，前缀 v、p_1…p_{k−1} 与 q 取整盒（q 为最后一条窗口边上距 v 恰为 L 的
//!   唯一点，整数二分求取，舍入只扩大包围盒）；外扩 δ + 1 后查与之相交的曲线特征。设 v*、q*、p_k*
//!   为对应的真实边界点（各自位移 ≤ δ），T 为 v* 处真实切线，ℓ 为直线 (v, p_k)：
//!   (1) 整窗不与任何曲线特征相交：v*..p_k* 之间是直线（真实拐角由 spans 处理），T ∥ u*，误差
//!   = angle(u, u*) ≤ asin(2δ/|u|) ≤ asin(2δ/L) ≤ DIR，该侧附加误差 e = 0，即原模型；
//!   (2) 否则单侧误差 ≤ angle(u, q − v) + angle(q − v, q* − v*) + angle(q* − v*, T)。第一项：
//!   spans = false 使 p_1…p_{k−1} 落在 ℓ 的 2δ 带内，q 是 p_{k−1}、p_k 的凸组合也在带内；q→p_k 段在
//!   带内且距 v ≥ L，而 2δ < L 使『带 ∩ {|x − v| ≥ L}』分成互不连通的前后两支，q 与 p_k 同在前向支，
//!   所以 angle(u, q − v) = asin(dist(q, ℓ)/L) ≤ asin(2δ/L) ≤ DIR。第二项 ≤ asin(2δ/|q − v|)
//!   = asin(2δ/L) ≤ DIR。第三项：v*..q* 的真实边界距前缀折线 ≤ δ，其中弯曲部分只来自包围盒与
//!   『前缀包围盒（含 q 取整盒）外扩 δ + 1』相交的曲线特征，曲率 ≤ 1/R_prefix（R_prefix 为这些特征
//!   半径下界的最小值）；前缀没有曲线特征 → 该段为直线，第三项 = 0，e = DIR；否则真实弦长
//!   c* = |q* − v*| ≤ L + 2δ，且 R_prefix > (L + 2δ)/2 时，真实曲线落在 ℓ 的 3δ 带内，切向偏离 ℓ
//!   ≤ acos(1 − 6δ/R) + asin(6δ/(L − 2δ)) < 45°，所以它是 T 所在直线上的函数图 y = f(x)（x 递增）；
//!   由 d(sin θ)/dx = θ' ≤ 1/R 得 sin θ ≤ x/R，x < R 时 |f(x)| ≤ R − √(R² − x²)，即
//!   2R·|f| ≤ x² + f² = c*²，x ≥ R 时该式自动成立；故 sin angle(q* − v*, T) = |f|/c* ≤ c*/2R，第三项
//!   ≤ asin((L + 2δ)/2R_prefix)，e = DIR + ⌈asin((L + 2δ)/2R_prefix)⌉（CORDIC 二分，计入其误差）。
//!   每侧误差 ≤ DIR + e，夹角放宽总量 = 2·DIR + e_fwd + e_bwd；
//!   (3) R_prefix 不可定或 L + 2δ ≥ 2R_prefix → 该顶点 window_on_curve：区间 [0°, 180°]，pass / fail
//!   改判 uncertain；
//! - 凹（空气侧 < 180°）⇔ cross(w, u) > 0（u 为前向弦、w 为后向弦），空气侧角即 u 与 w 的夹角；
//! - 角度只用整数：dot 与 Q62 CORDIC 的 cos φ（[`cos_sin_deg`]，误差 ≤ 2^8）做 256 位精确比较，二分
//!   得到夹角的 µdeg 区间 [lo, hi]，再按 2·DIR + e_fwd + e_bwd 放宽后交给 [`judge`]；
//! - 实体为凹顶点组：同一轮廓上下标相邻且与组首距离 < L 的凹顶点为一组，只取 lo 最小者（平局取下标
//!   小）；没有凹顶点的轮廓按 judge_beyond 计 1 个实体；
//! - 走窗绕回 v 仍未达到 L 的轮廓 excluded：不判角，scope 记 coverage_loss
//!   `acid_trap_contours_excluded`（该层不能 pass）并出 audit_acid_trap_excluded（info）。
//!
//! 检查不另行合成（所用几何已在 prepare 中准入、合成并结算）；工作量为走窗步数（先计数后前进），
//! 每层以 SPACING_PAIR_EVAL_MAX 封顶（曲率项只对每组代表顶点重走其已计费的步数，不另计），超限该层 blocked（measure_work_budget_exceeded），不输出部分
//! 列表。没有铜层时 board scope 为 not_applicable(no_copper_layer)。

use std::collections::BTreeMap;

use copperlens_geom::distance::isqrt_floor_ceil;
use copperlens_geom::expand::{Item, Shape};
use copperlens_geom::flatten::{mul_wide, FLATTEN_TOLERANCE_NM};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::polygon::{ScaledPoint, ScaledShape};
use copperlens_geom::spacing::{ovf, scale, unscale, Overflow};
use copperlens_geom::trig::cos_sin_deg;
use copperlens_model::diag::{AuditCode, Diagnostic, MeasureCode};
use copperlens_model::graphics::{Arc, BBox, Segment};
use copperlens_model::interval::BoundKind;
use copperlens_model::nm::{Nm, Point};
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

/// 曲率项的前缀真实弦长上界 c = L + 2δ（nm）：|q* − v*| ≤ |q − v| + 2δ = L + 2δ。
const ACID_CURVE_CHORD_NM: i64 = ACID_L_MIN_NM + 2 * ACID_DELTA_NM;

/// 曲率项二分的右端 90°（µdeg）。
const RIGHT_ANGLE_UDEG: i64 = 90_000_000;

/// trig.rs 的 Q62 定点值误差上界（tests/trig_props.rs 守护）。
const TRIG_SLACK_Q62: i128 = 1 << 8;

/// Q62 中的 1。
const ONE_Q62: i128 = 1 << 62;

/// 夹角上限 180°（µdeg）。
const ANGLE_MAX_UDEG: i64 = 180_000_000;

/// 1° 的 µdeg 数。
const UDEG_PER_DEG: i128 = 1_000_000;

/// 走窗跨过真实拐角：pass / fail 改判 uncertain 的原因。
const WINDOW_SPANS_CORNER: &str = "window_spans_corner";

/// 前缀内曲线半径不可定或过小（L + 2δ ≥ 2R_prefix）：区间 [0°, 180°]，pass / fail 改判 uncertain。
const WINDOW_ON_CURVE: &str = "window_on_curve";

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
    /// 弦 p_k − v、是否跨拐角（中间顶点偏离弦超过 2δ）与走到 p_k 的步数 t。
    Chord { chord: V, spans: bool, t: usize },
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
    spans: bool,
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

/// 走窗器：L²、(2δ)²（缩放单位）与本层累计步数。
struct Walker {
    l2: u128,
    band2: u128,
    steps: u64,
    step_max: u64,
}

impl Walker {
    fn new(step_max: u64) -> Result<Walker, Overflow> {
        let l = u128::try_from(ovf(scale(ACID_L_MIN_NM))?).map_err(|_| Overflow)?;
        let band = u128::try_from(ovf(scale(2 * ACID_DELTA_NM))?).map_err(|_| Overflow)?;
        Ok(Walker {
            l2: ovf(l.checked_mul(l))?,
            band2: ovf(band.checked_mul(band))?,
            steps: 0,
            step_max,
        })
    }

    /// 从 pts[i] 沿 forward（真）或反向逐顶点前进，直到 |p_k − v|² ≥ L²。每前进一步先计数，累计超过
    /// step_max 时 Err(Budget)。
    fn window(&mut self, pts: &[ScaledPoint], i: usize, forward: bool) -> Result<Window, Stop> {
        let n = pts.len();
        let at = |s: usize| walk_at(n, i, forward, s);
        let v = pts[i];
        let mut t = 0usize;
        let chord = loop {
            self.steps += 1;
            if self.steps > self.step_max {
                return Err(Stop::Budget);
            }
            t += 1;
            let k = at(t);
            if k == i {
                return Ok(Window::Wrapped);
            }
            let d = diff(pts[k], v);
            if ovf(norm2(d))? >= self.l2 {
                break d;
            }
        };
        // 中间顶点 q 偏离弦超过 2δ：cross(chord, q − v)² > (2δ)²·|chord|²
        let limit = mul_wide(self.band2, ovf(norm2(chord))?);
        let mut spans = false;
        for s in 1..t {
            let c = ovf(cross(chord, diff(pts[at(s)], v)))?;
            if mul_wide(c.unsigned_abs(), c.unsigned_abs()) > limit {
                spans = true;
                break;
            }
        }
        Ok(Window::Chord { chord, spans, t })
    }

    /// 一条轮廓各顶点的两侧走窗；任一顶点绕回（轮廓短于走窗）时为 None（excluded）。
    fn contour(&mut self, pts: &[ScaledPoint]) -> Result<Option<Vec<Vertex>>, Stop> {
        let mut out = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let forward = self.window(pts, i, true)?;
            let backward = self.window(pts, i, false)?;
            let (
                Window::Chord {
                    chord: u,
                    spans: su,
                    t: tu,
                },
                Window::Chord {
                    chord: w,
                    spans: sw,
                    t: tw,
                },
            ) = (forward, backward)
            else {
                return Ok(None);
            };
            out.push(Vertex {
                u,
                w,
                tu,
                tw,
                spans: su || sw,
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
// 曲率项（模块文档的 (1)–(3)）

/// ArcStroke 侧边所在的圆环：真实侧边上的点到 center 的距离 ∈ [rho_lo, rho_hi]（nm）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ring {
    center: Point,
    rho_lo: i64,
    rho_hi: i64,
}

/// 曲线特征：包围盒（nm）、曲率半径下界（None = 未知）、ArcStroke 侧边圆环。
type CurveFeature = (BBox, Option<i64>, Option<Ring>);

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

/// 本层的曲线特征：第 i 个特征的半径下界 radius_nm[i]（nm，None 为半径不可定）与侧边圆环 rings[i]，
/// index 按其包围盒（nm）检索。
struct Curves {
    radius_nm: Vec<Option<i64>>,
    rings: Vec<Option<Ring>>,
    index: ItemIndex,
}

impl Curves {
    fn new(features: &[CurveFeature]) -> Curves {
        let boxes: Vec<BBox> = features.iter().map(|&(b, _, _)| b).collect();
        Curves {
            radius_nm: features.iter().map(|&(_, r, _)| r).collect(),
            rings: features.iter().map(|&(_, _, ring)| ring).collect(),
            index: ItemIndex::new(&boxes),
        }
    }
}

/// 本层全部图元（Dark 与 Clear 都计）的曲线特征索引。
fn curve_features(items: &[Item]) -> Result<Curves, Overflow> {
    Ok(Curves::new(&curve_list(items)?))
}

/// 本层全部图元的曲线特征 (包围盒, 半径下界, 侧边圆环)，按图元顺序。
fn curve_list(items: &[Item]) -> Result<Vec<CurveFeature>, Overflow> {
    let mut out = Vec::new();
    for item in items {
        shape_curves(item, &item.shape, Point::default(), &mut out)?;
    }
    Ok(out)
}

/// 形状平移 at 后的曲线特征推入 out：圆（直径 > 0）→ 圆本身；Stroke / ArcStroke（线宽 > 0）→ 两个
/// 圆端帽，ArcStroke 另加侧边（图元包围盒 + 圆环，半径 r_side = r_lo − ⌈w/2⌉，r_lo ≤ ⌈w/2⌉ 时
/// ⌊w/2⌋）；region 的每段圆弧；Polygon 与直线段没有；
/// Group 的部件（On 与 Off 都计）平移 at 后递归，部件本身是 Group 时登记其包围盒、半径不可定。
fn shape_curves(
    item: &Item,
    shape: &Shape,
    at: Point,
    out: &mut Vec<CurveFeature>,
) -> Result<(), Overflow> {
    match shape {
        Shape::Circle { center, diameter } => {
            if diameter.0 > 0 {
                out.push(disc(add_nm(*center, at)?, diameter.0)?);
            }
        }
        Shape::Stroke { from, to, width } => {
            if width.0 > 0 {
                for p in [from, to] {
                    out.push(disc(add_nm(*p, at)?, width.0)?);
                }
            }
        }
        Shape::ArcStroke { arc, width } => {
            if width.0 > 0 {
                for p in [arc.start, arc.end] {
                    out.push(disc(add_nm(p, at)?, width.0)?);
                }
                // 侧边：内侧半径 ≥ r_lo − ⌈w/2⌉，外侧 ≥ r_lo + ⌊w/2⌋；r_lo ≤ ⌈w/2⌉ 时内侧退化，沿用
                // ⌊w/2⌋。真实侧边点到圆心的距离 ∈ [r_lo − ⌈w/2⌉, r_hi + ⌈w/2⌉]（下界向下、上界向上取整）
                let (r_lo, r_hi) = arc_radii(arc)?;
                let (half_lo, half_hi) = (width.0 / 2, ovf(width.0.checked_add(1))? / 2);
                let r_side = if r_lo > half_hi {
                    r_lo - half_hi
                } else {
                    half_lo
                };
                let ring = Ring {
                    center: add_nm(arc.center, at)?,
                    rho_lo: (r_lo - half_hi).max(0),
                    rho_hi: ovf(r_hi.checked_add(half_hi))?,
                };
                out.push((
                    add_box(part_bbox(item, shape), at)?,
                    Some(r_side),
                    Some(ring),
                ));
            }
        }
        Shape::Polygon { .. } => {}
        Shape::Region { contours, .. } => {
            for seg in contours.iter().flat_map(|c| &c.segments) {
                if let Segment::Arc(arc) = seg {
                    let (r_lo, r_hi) = arc_radii(arc)?;
                    out.push((square(add_nm(arc.center, at)?, r_hi)?, Some(r_lo), None));
                }
            }
        }
        Shape::Group {
            at: local, parts, ..
        } => {
            let at = add_nm(*local, at)?;
            for (_, part) in parts.iter() {
                if matches!(part, Shape::Group { .. }) {
                    out.push((add_box(part_bbox(item, part), at)?, None, None));
                } else {
                    shape_curves(item, part, at, out)?;
                }
            }
        }
    }
    Ok(())
}

/// 形状（未平移）的墨迹包围盒，与 [`Item::bbox`] 同法。
fn part_bbox(item: &Item, shape: &Shape) -> BBox {
    Item {
        polarity: item.polarity,
        shape: shape.clone(),
        origin: item.origin,
    }
    .bbox()
}

/// 直径 d 的圆：(center ± ⌈d/2⌉, ⌊d/2⌋)。
fn disc(center: Point, d: i64) -> Result<CurveFeature, Overflow> {
    Ok((
        square(center, ovf(d.checked_add(1))? / 2)?,
        Some(d / 2),
        None,
    ))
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

fn add_nm(p: Point, d: Point) -> Result<Point, Overflow> {
    Ok(Point {
        x: Nm(ovf(p.x.0.checked_add(d.x.0))?),
        y: Nm(ovf(p.y.0.checked_add(d.y.0))?),
    })
}

fn add_box(b: BBox, d: Point) -> Result<BBox, Overflow> {
    Ok(BBox {
        min: add_nm(b.min, d)?,
        max: add_nm(b.max, d)?,
    })
}

/// c ± r 的正方形包围盒。
fn square(c: Point, r: i64) -> Result<BBox, Overflow> {
    let lo = Point {
        x: Nm(ovf(c.x.0.checked_sub(r))?),
        y: Nm(ovf(c.y.0.checked_sub(r))?),
    };
    let hi = Point {
        x: Nm(ovf(c.x.0.checked_add(r))?),
        y: Nm(ovf(c.y.0.checked_add(r))?),
    };
    Ok(BBox { min: lo, max: hi })
}

/// 一侧走窗的两个包围盒（缩放坐标，闭区间 (min, max)）。
#[derive(Debug, PartialEq, Eq)]
struct SideBoxes {
    /// 整窗：v、p_1…p_t。
    window: (ScaledPoint, ScaledPoint),
    /// 前缀：v、p_1…p_{t−1} 与 q 取整盒。
    prefix: (ScaledPoint, ScaledPoint),
}

/// 顶点 pts[i] 一侧（forward 同 [`Walker::window`]，t 为该侧走窗步数）的整窗与前缀包围盒。纯函数、
/// 不计步数：只重走该侧已计费的 t 步。
fn side_boxes(
    pts: &[ScaledPoint],
    i: usize,
    forward: bool,
    t: usize,
    l2: u128,
) -> Result<SideBoxes, Overflow> {
    let n = pts.len();
    let p = |s: usize| pts[walk_at(n, i, forward, s)];
    let v = pts[i];
    let mut prefix = (v, v);
    for s in 1..t {
        prefix = extend(prefix, p(s));
    }
    let window = extend(prefix, p(t));
    let a = if t <= 1 { v } else { p(t - 1) };
    let (q_lo, q_hi) = q_box(v, a, p(t), l2)?;
    Ok(SideBoxes {
        window,
        prefix: extend(extend(prefix, q_lo), q_hi),
    })
}

/// 包围盒 b 并入点 p。
fn extend(b: (ScaledPoint, ScaledPoint), p: ScaledPoint) -> (ScaledPoint, ScaledPoint) {
    (
        ScaledPoint {
            x: b.0.x.min(p.x),
            y: b.0.y.min(p.y),
        },
        ScaledPoint {
            x: b.1.x.max(p.x),
            y: b.1.y.max(p.y),
        },
    )
}

/// 最后一条窗口边 a→b（|a − v| < L ≤ |b − v|）上距 v 恰为 L 的点 q 的取整盒 [⌊q_s⌋ − 1, ⌈q_s⌉ + 1]。
///
/// d = b − a，N = max(|d.x|, |d.y|) ≥ 1；f(s) = |N·(a − v) + s·d|² 是 s 的凸二次函数，f(0) < N²L²
/// ≤ f(N)，在 [0, N] 上只上穿一次，二分最小的 s ∈ [1, N] 使 f(s) ≥ N²L²（256 位比较），q_s = a + s·d/N。
/// 真实交点参数 s* ∈ (s − 1, s]，每轴步长 |d|/N ≤ 1，所以 q 在取整盒内。
fn q_box(
    v: ScaledPoint,
    a: ScaledPoint,
    b: ScaledPoint,
    l2: u128,
) -> Result<(ScaledPoint, ScaledPoint), Overflow> {
    let (e, d) = (diff(a, v), diff(b, a));
    let n_abs = d.0.unsigned_abs().max(d.1.unsigned_abs());
    if n_abs == 0 {
        // 走窗保证 a ≠ b；不变式被破坏时按溢出阻断该层，不做乐观假设
        return Err(Overflow);
    }
    let n = i128::try_from(n_abs).map_err(|_| Overflow)?;
    let rhs = mul_wide(ovf(n_abs.checked_mul(n_abs))?, l2);
    // N·(q_s − v) = N·(a − v) + s·d
    let w = |s: i128| -> Result<V, Overflow> {
        let axis = |e: i128, d: i128| n.checked_mul(e)?.checked_add(s.checked_mul(d)?);
        Ok((ovf(axis(e.0, d.0))?, ovf(axis(e.1, d.1))?))
    };
    let reached = |s: i128| -> Result<bool, Overflow> {
        let (x, y) = w(s)?;
        let sq = |c: i128| mul_wide(c.unsigned_abs(), c.unsigned_abs());
        Ok(ovf(wide_add(sq(x), sq(y)))? >= rhs)
    };
    // 不变式：reached(bad) 为假（bad = 0 时 f(0) < N²L²），reached(ok) 为真（ok = N 时 f(N) ≥ N²L²）
    let (mut bad, mut ok) = (0i128, n);
    while ok - bad > 1 {
        let mid = bad + (ok - bad) / 2;
        if reached(mid)? {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    let (wx, wy) = w(ok)?;
    let axis = |v: i64, w: i128| -> Result<(i64, i64), Overflow> {
        let floor = w.div_euclid(n);
        let ceil = floor + i128::from(w.rem_euclid(n) != 0);
        let lo = ovf(i128::from(v)
            .checked_add(floor)
            .and_then(|x| x.checked_sub(1)))?;
        let hi = ovf(i128::from(v)
            .checked_add(ceil)
            .and_then(|x| x.checked_add(1)))?;
        Ok((
            i64::try_from(lo).map_err(|_| Overflow)?,
            i64::try_from(hi).map_err(|_| Overflow)?,
        ))
    };
    let (x, y) = (axis(v.x, wx)?, axis(v.y, wy)?);
    Ok((
        ScaledPoint { x: x.0, y: y.0 },
        ScaledPoint { x: x.1, y: y.1 },
    ))
}

/// 256 位 (hi, lo) 带进位加法；超出 256 位时 None。
fn wide_add(a: (u128, u128), b: (u128, u128)) -> Option<(u128, u128)> {
    let (lo, carry) = a.1.overflowing_add(b.1);
    let hi = a.0.checked_add(b.0)?.checked_add(u128::from(carry))?;
    Some((hi, lo))
}

/// 一个包围盒附近的曲线半径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideRadius {
    /// 没有曲线特征。
    NoCurve,
    /// 曲线特征半径下界的最小值（nm）。
    Radius(i64),
    /// 有半径不可定的特征。
    Unknown,
}

/// 缩放坐标包围盒 b（unscale 后外扩 δ + 1 nm）相交的曲线特征的半径。
fn side_radius(curves: &Curves, b: (ScaledPoint, ScaledPoint)) -> Result<SideRadius, Overflow> {
    let query = inflate(
        BBox {
            min: ovf(unscale(b.0))?,
            max: ovf(unscale(b.1))?,
        },
        ACID_DELTA_NM + 1,
    );
    let mut out = SideRadius::NoCurve;
    for k in curves.index.intersecting(query) {
        let k = k as usize;
        // 侧边圆环：查询盒与圆环不相交时盒内不可能有真实侧边点，不计该特征
        if let Some(ring) = curves.rings[k] {
            if !ring.meets(query)? {
                continue;
            }
        }
        let Some(r) = curves.radius_nm[k] else {
            return Ok(SideRadius::Unknown);
        };
        out = SideRadius::Radius(match out {
            SideRadius::Radius(m) => m.min(r),
            _ => r,
        });
    }
    Ok(out)
}

/// 曲率项 ⌈asin(c / 2R)⌉（µdeg，c = [`ACID_CURVE_CHORD_NM`]，R = r_min_nm）：在 [0, 90°] 上二分，返回
/// 已证明 sin φ ≥ c / 2R 的最小 φ（判定式 (s(φ) − 2^8)·2R ≥ 2^62·c，计入 CORDIC 误差，256 位比较）。
/// c ≥ 2R 或 90° 处仍不成立时 None（window_on_curve）。
fn curve_err_udeg(r_min_nm: i64) -> Result<Option<i64>, Overflow> {
    let c = ovf(scale(ACID_CURVE_CHORD_NM))?;
    let two_r = ovf(scale(r_min_nm).and_then(|r| r.checked_mul(2)))?;
    if c >= two_r {
        return Ok(None);
    }
    // c > 0 且 two_r > c，两者都非负
    let (c, two_r) = (c.unsigned_abs(), two_r.unsigned_abs());
    let target = mul_wide(ONE_Q62.unsigned_abs(), u128::from(c));
    let proven = |phi: i64| -> Result<bool, Overflow> {
        let (_, sin) = ovf(cos_sin_deg(i128::from(phi), UDEG_PER_DEG))?;
        let s = ovf(sin.checked_sub(TRIG_SLACK_Q62))?;
        Ok(s > 0 && mul_wide(s.unsigned_abs(), u128::from(two_r)) >= target)
    };
    if !proven(RIGHT_ANGLE_UDEG)? {
        return Ok(None);
    }
    // 不变式：proven(ok) 为真；bad = 0 时 sin 0 = 0，判定式为假
    let (mut bad, mut ok) = (0i64, RIGHT_ANGLE_UDEG);
    while ok - bad > 1 {
        let mid = bad + (ok - bad) / 2;
        if proven(mid)? {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    Ok(Some(ok))
}

/// 单侧附加误差 e（µdeg）：整窗无曲线 → 0；前缀无曲线 → DIR；前缀半径 R → DIR + ⌈asin(c / 2R)⌉；
/// 前缀半径不可定或 c ≥ 2R → None（window_on_curve）。
fn side_err_udeg(window: SideRadius, prefix: SideRadius) -> Result<Option<i64>, Overflow> {
    Ok(match (window, prefix) {
        (SideRadius::NoCurve, _) => Some(0),
        (_, SideRadius::NoCurve) => Some(ACID_DIR_ERR_UDEG),
        (_, SideRadius::Unknown) => None,
        (_, SideRadius::Radius(r)) => match curve_err_udeg(r)? {
            Some(a) => Some(ovf(ACID_DIR_ERR_UDEG.checked_add(a))?),
            None => None,
        },
    })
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
    let curves = curve_features(items)?;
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
                    curves: &curves,
                    l2: walker.l2,
                    key: [s as u64, c as u64],
                };
                judge_group(&mut sink, set, &at, &verts, &group)?;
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
    /// 本层的曲线特征。
    curves: &'a Curves,
    /// L²（缩放单位）。
    l2: u128,
    /// (形状下标, 轮廓下标：0 为外轮廓，孔从 1 起)。
    key: [u64; 2],
}

/// 顶点 pts[j] 一侧（走窗步数 t）的附加误差 e；None 为 window_on_curve。
fn side_err(at: &Site<'_>, j: usize, forward: bool, t: usize) -> Result<Option<i64>, Overflow> {
    let boxes = side_boxes(at.pts, j, forward, t, at.l2)?;
    let window = side_radius(at.curves, boxes.window)?;
    let prefix = if window == SideRadius::NoCurve {
        SideRadius::NoCurve
    } else {
        side_radius(at.curves, boxes.prefix)?
    };
    side_err_udeg(window, prefix)
}

/// 一个凹顶点组：取 lo 最小者（平局取下标小）判定，pass 只计数，否则推入 finding。
fn judge_group(
    sink: &mut FindingSink,
    set: &ThresholdSet,
    at: &Site<'_>,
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
    let spans = verts[j].spans;
    let e_f = side_err(at, j, true, verts[j].tu)?;
    let e_b = side_err(at, j, false, verts[j].tw)?;
    let (lower, upper, on_curve) = match (e_f, e_b) {
        (Some(e_f), Some(e_b)) => {
            let err = ovf((2 * ACID_DIR_ERR_UDEG)
                .checked_add(e_f)
                .and_then(|e| e.checked_add(e_b)))?;
            let lower = ovf(lo.checked_sub(err))?.max(0);
            let upper = ovf(hi.checked_add(err))?.min(ANGLE_MAX_UDEG);
            (lower, upper, false)
        }
        _ => (0, ANGLE_MAX_UDEG, true),
    };
    // 排序去重：window_on_curve < window_spans_corner
    let reasons: Vec<&'static str> = [(on_curve, WINDOW_ON_CURVE), (spans, WINDOW_SPANS_CORNER)]
        .into_iter()
        .filter_map(|(hit, reason)| hit.then_some(reason))
        .collect();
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

    use copperlens_geom::expand::{Exposure, GroupKey, ItemOrigin};
    use copperlens_model::diag::{DiagCode, MeasureCode};
    use copperlens_model::graphics::{
        ApertureTransform, ArcDir, Contour, DCode, Polarity, RegionValidity, SrcPos,
    };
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
        assert!(!notch.spans);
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
        // 直边上每 7 µm 一个顶点、交替 0 / 30 nm 偏移：弦跨过 2 个短边，中间顶点偏离 30 nm ≤ 2δ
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
                spans: false,
                t: 2
            }
        );
        // 顶点 3 的前向窗口跨过 (28000, 0) 的拐角
        let Window::Chord { spans, .. } = walker.window(&zig, 3, true).unwrap() else {
            panic!("wrapped");
        };
        assert!(spans);
        assert_eq!(walker.steps, 4);
        // 小轮廓：绕回
        let tiny = pts(&[(0, 0), (5_000, 0), (5_000, 5_000), (0, 5_000)]);
        assert_eq!(walker.window(&tiny, 0, true).unwrap(), Window::Wrapped);
        assert!(walker.contour(&tiny).unwrap().is_none());
    }

    fn nm(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn bb(x0: i64, y0: i64, x1: i64, y1: i64) -> BBox {
        BBox {
            min: nm(x0, y0),
            max: nm(x1, y1),
        }
    }

    fn sp(x: i64, y: i64) -> ScaledPoint {
        ScaledPoint { x, y }
    }

    fn item(polarity: Polarity, shape: Shape) -> Item {
        Item {
            polarity,
            shape,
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
            },
        }
    }

    #[test]
    fn curve_err_bounds_asin() {
        // c / 2R = 13_520 / 40_560 = 1/3：asin(1/3) = 19_471_220.63 µdeg
        let a = curve_err_udeg(20_280).unwrap().unwrap();
        assert!((19_471_221..=19_471_230).contains(&a), "{a}");
        // asin(13_520 / 300_000) = 2_583_004.65 µdeg
        let a = curve_err_udeg(150_000).unwrap().unwrap();
        assert!((2_583_005..=2_583_015).contains(&a), "{a}");
        assert_eq!(ACID_CURVE_CHORD_NM, 13_520);
    }

    #[test]
    fn curve_err_none_at_diameter() {
        // c = 2R
        assert_eq!(curve_err_udeg(6_760).unwrap(), None);
        assert_eq!(curve_err_udeg(0).unwrap(), None);
        let a = curve_err_udeg(6_761).unwrap().unwrap();
        assert!((89_014_544..=89_014_560).contains(&a), "{a}");
        assert!(a < RIGHT_ANGLE_UDEG);
    }

    #[test]
    fn side_radius_three_states() {
        let b = (sp(0, 0), sp(10, 10));
        assert_eq!(
            side_radius(&Curves::new(&[]), b).unwrap(),
            SideRadius::NoCurve
        );
        let two = [
            (bb(0, 0, 5, 5), Some(150_000), None),
            (bb(5, 5, 20, 20), Some(50_000), None),
        ];
        assert_eq!(
            side_radius(&Curves::new(&two), b).unwrap(),
            SideRadius::Radius(50_000)
        );
        // 外扩 δ + 1 = 105 nm：距 105 nm 的特征仍是候选，106 nm 的不是
        let far = [(bb(115, 0, 200, 10), None, None)];
        assert_eq!(
            side_radius(&Curves::new(&far), b).unwrap(),
            SideRadius::Unknown
        );
        let farther = [(bb(116, 0, 200, 10), None, None)];
        assert_eq!(
            side_radius(&Curves::new(&farther), b).unwrap(),
            SideRadius::NoCurve
        );
        let mixed = [two[0], (bb(1, 1, 2, 2), None, None), two[1]];
        assert_eq!(
            side_radius(&Curves::new(&mixed), b).unwrap(),
            SideRadius::Unknown
        );
    }

    #[test]
    fn ring_meets_box_cases() {
        let ring = Ring {
            center: nm(0, 0),
            rho_lo: 100_000,
            rho_hi: 250_000,
        };
        // 跨外圆
        assert!(ring.meets(bb(140_000, 190_000, 160_000, 210_000)).unwrap());
        // 在内孔中
        assert!(!ring.meets(bb(-10, -10, 10, 10)).unwrap());
        // 在外圆外
        assert!(!ring.meets(bb(300_000, 0, 310_000, 10)).unwrap());
        // 跨内圆
        assert!(ring.meets(bb(0, 0, 120_000, 10)).unwrap());
        // 包住整环
        assert!(ring
            .meets(bb(-300_000, -300_000, 300_000, 300_000))
            .unwrap());
        // dmin = rho_hi：闭区间
        assert!(ring.meets(bb(250_000, 0, 260_000, 0)).unwrap());
        assert!(!ring.meets(bb(250_001, 0, 260_000, 0)).unwrap());
        // dmax² = 9_999_808_200 < 10^10
        assert!(!ring.meets(bb(0, 0, 70_710, 70_710)).unwrap());
        // dmax² = 10_000_091_042 ≥ 10^10
        assert!(ring.meets(bb(0, 0, 70_711, 70_711)).unwrap());
    }

    #[test]
    fn arc_side_ring_filters_queries() {
        // 与 curve_features_cover_shapes 同一 1/4 圆弧：r = 1 mm、w = 0.2 mm、圆心原点
        let arc = item(
            Polarity::Dark,
            Shape::ArcStroke {
                arc: Arc {
                    start: nm(1_000_000, 0),
                    end: nm(0, 1_000_000),
                    center: nm(0, 0),
                    dir: ArcDir::Ccw,
                    full_circle: false,
                },
                width: Nm(200_000),
            },
        );
        let curves = curve_features(&[arc]).unwrap();
        // 在圆弧包围盒内、圆环内孔中
        assert_eq!(
            side_radius(&curves, (sp(300_000, 300_000), sp(310_000, 310_000))).unwrap(),
            SideRadius::NoCurve
        );
        // 在圆环上
        assert_eq!(
            side_radius(&curves, (sp(700_000, 700_000), sp(710_000, 710_000))).unwrap(),
            SideRadius::Radius(900_000)
        );
        // 端帽 disc 更小
        assert_eq!(
            side_radius(&curves, (sp(1_000_000, 0), sp(1_000_010, 10))).unwrap(),
            SideRadius::Radius(100_000)
        );
        // asin(13_520 / 200_000) = 3_876_150.71 µdeg（集成测试 ARC_SIDE_WIDTH_MAX 的依据）
        let a = curve_err_udeg(100_000).unwrap().unwrap();
        assert!((3_876_151..=3_876_161).contains(&a), "{a}");
    }

    #[test]
    fn side_err_cases() {
        use SideRadius::{NoCurve, Radius, Unknown};
        assert_eq!(side_err_udeg(NoCurve, Unknown).unwrap(), Some(0));
        assert_eq!(
            side_err_udeg(Radius(100_000), NoCurve).unwrap(),
            Some(ACID_DIR_ERR_UDEG)
        );
        assert_eq!(
            side_err_udeg(Unknown, NoCurve).unwrap(),
            Some(ACID_DIR_ERR_UDEG)
        );
        let e = side_err_udeg(Radius(6_000), Radius(150_000))
            .unwrap()
            .unwrap();
        assert!((3_478_305..=3_478_315).contains(&e), "{e}");
        assert_eq!(side_err_udeg(Radius(150_000), Unknown).unwrap(), None);
        assert_eq!(side_err_udeg(Radius(150_000), Radius(6_760)).unwrap(), None);
        assert!(side_err_udeg(Radius(150_000), Radius(6_761))
            .unwrap()
            .is_some());
    }

    #[test]
    fn side_boxes_truncate_at_l() {
        let walker = Walker::new(u64::MAX).unwrap();
        let l2 = walker.l2;
        let poly = pts(&[
            (0, 0),
            (5_000, 0),
            (1_000_000, 0),
            (1_000_000, 1_000_000),
            (0, 1_000_000),
        ]);
        let fwd = side_boxes(&poly, 0, true, 2, l2).unwrap();
        assert_eq!(fwd.window, (sp(0, 0), sp(1_000_000, 0)));
        assert_eq!(fwd.prefix, (sp(0, -1), sp(13_313, 1)));
        let bwd = side_boxes(&poly, 0, false, 1, l2).unwrap();
        assert_eq!(bwd.window, (sp(0, 0), sp(0, 1_000_000)));
        assert_eq!(bwd.prefix, (sp(-1, 0), sp(1, 13_313)));
        // 斜边：s = 9_414（2·9_413² = 177_209_138 < L² = 177_209_344 ≤ 2·9_414²）
        assert_eq!(l2, 177_209_344);
        let tri = pts(&[(0, 0), (1_000_000, 1_000_000), (0, 2_000_000)]);
        let fwd = side_boxes(&tri, 0, true, 1, l2).unwrap();
        assert_eq!(fwd.prefix, (sp(0, 0), sp(9_415, 9_415)));
        assert_eq!(wide_add((0, u128::MAX), (0, 1)), Some((1, 0)));
        assert_eq!(wide_add((u128::MAX, u128::MAX), (0, 1)), None);
    }

    #[test]
    fn curve_features_cover_shapes() {
        let circle = item(
            Polarity::Dark,
            Shape::Circle {
                center: nm(0, 0),
                diameter: Nm(300_000),
            },
        );
        assert_eq!(
            curve_list(&[circle]).unwrap(),
            vec![(
                bb(-150_000, -150_000, 150_000, 150_000),
                Some(150_000),
                None
            )]
        );
        let stroke = item(
            Polarity::Clear,
            Shape::Stroke {
                from: nm(0, 0),
                to: nm(1_000_000, 0),
                width: Nm(100_000),
            },
        );
        assert_eq!(
            curve_list(&[stroke]).unwrap(),
            vec![
                (bb(-50_000, -50_000, 50_000, 50_000), Some(50_000), None),
                (bb(950_000, -50_000, 1_050_000, 50_000), Some(50_000), None),
            ]
        );
        // 1/4 圆弧 r = 1 mm、w = 0.2 mm：端帽 100_000，侧边 r_lo − ⌈w/2⌉ = 900_000，圆环 [900_000, 1_100_000]
        let arc = item(
            Polarity::Dark,
            Shape::ArcStroke {
                arc: Arc {
                    start: nm(1_000_000, 0),
                    end: nm(0, 1_000_000),
                    center: nm(0, 0),
                    dir: ArcDir::Ccw,
                    full_circle: false,
                },
                width: Nm(200_000),
            },
        );
        let side = arc.bbox();
        assert_eq!(
            curve_list(&[arc]).unwrap(),
            vec![
                (
                    bb(900_000, -100_000, 1_100_000, 100_000),
                    Some(100_000),
                    None
                ),
                (
                    bb(-100_000, 900_000, 100_000, 1_100_000),
                    Some(100_000),
                    None
                ),
                (
                    side,
                    Some(900_000),
                    Some(Ring {
                        center: nm(0, 0),
                        rho_lo: 900_000,
                        rho_hi: 1_100_000,
                    })
                ),
            ]
        );
        let region = item(
            Polarity::Dark,
            Shape::Region {
                contours: vec![Contour {
                    start: nm(0, 0),
                    segments: vec![
                        Segment::Arc(Arc {
                            start: nm(0, 0),
                            end: nm(150_000, 150_000),
                            center: nm(150_000, 0),
                            dir: ArcDir::Cw,
                            full_circle: false,
                        }),
                        Segment::Line { to: nm(0, 150_000) },
                    ],
                    pos: SrcPos {
                        byte_start: 0,
                        byte_end: 0,
                        line: 1,
                        col: 1,
                    },
                }],
                validity: RegionValidity::Valid,
            },
        );
        assert_eq!(
            curve_list(&[region]).unwrap(),
            vec![(bb(0, -150_000, 300_000, 150_000), Some(150_000), None)]
        );
        let polygon = item(
            Polarity::Dark,
            Shape::Polygon {
                vertices: vec![nm(0, 0), nm(10, 0), nm(10, 10)],
            },
        );
        assert_eq!(curve_list(&[polygon]).unwrap(), Vec::new());
        let thin = item(
            Polarity::Dark,
            Shape::Stroke {
                from: nm(0, 0),
                to: nm(10, 0),
                width: Nm(0),
            },
        );
        assert_eq!(curve_list(&[thin]).unwrap(), Vec::new());
        // Group：部件平移 at；Off 的圆也计；嵌套 Group 半径不可定
        let key = GroupKey {
            aperture: DCode(10),
            transform: ApertureTransform::IDENTITY,
        };
        let inner = Shape::Group {
            key,
            at: nm(1_000, 0),
            parts: std::sync::Arc::from(vec![(
                Exposure::On,
                Shape::Circle {
                    center: nm(0, 0),
                    diameter: Nm(2_000),
                },
            )]),
        };
        let group = item(
            Polarity::Dark,
            Shape::Group {
                key,
                at: nm(5_000_000, 1_000_000),
                parts: std::sync::Arc::from(vec![
                    (
                        Exposure::On,
                        Shape::Polygon {
                            vertices: vec![nm(0, 0), nm(10, 0), nm(10, 10)],
                        },
                    ),
                    (
                        Exposure::Off,
                        Shape::Circle {
                            center: nm(100_000, 0),
                            diameter: Nm(800_000),
                        },
                    ),
                    (Exposure::On, inner),
                ]),
            },
        );
        assert_eq!(
            curve_list(&[group]).unwrap(),
            vec![
                (
                    bb(4_700_000, 600_000, 5_500_000, 1_400_000),
                    Some(400_000),
                    None
                ),
                (bb(5_000_000, 999_000, 5_002_000, 1_001_000), None, None),
            ]
        );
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
