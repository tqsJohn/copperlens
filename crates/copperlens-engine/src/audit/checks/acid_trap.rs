//! acid_trap 检查。所有者：TASK-015
//!
//! 酸角是铜边界上空气侧楔角过小的凹顶点（蚀刻液滞留）。检查只在 profile 显式给出 deg 阈值时运行
//! （opt-in，severity 固定 warning；编排见 [`crate::audit::evaluate`]），逐铜层（scope = 层，path
//! 字节序）评估合成形状（外轮廓逆时针、孔顺时针，铜在前进方向左侧）的每条轮廓：
//!
//! - 布尔输出不带顶点来源，圆弧离散与布尔取整会产生几 nm 的短边，逐边取方向会误报。方向改由整数
//!   走窗估计：从顶点 v 沿轮廓两侧逐顶点前进到第一个 |p_k − v| ≥ L（L = [`ACID_L_MIN_NM`]）的顶点，
//!   取弦 p_k − v。每个端点相对真实边界位移 ≤ δ = [`ACID_DELTA_NM`]，单方向误差 ≤ asin(2δ / L)
//!   ≤ [`ACID_DIR_ERR_UDEG`]，夹角误差 ≤ 2 × 该值；
//! - 走窗跨过真实拐角或弧（中间顶点偏离弦超过 2δ）时该顶点为 spans_corner：pass / fail 一律改判
//!   uncertain（`window_spans_corner`）；
//! - 凹（空气侧 < 180°）⇔ cross(w, u) > 0（u 为前向弦、w 为后向弦），空气侧角即 u 与 w 的夹角；
//! - 角度只用整数：dot 与 Q62 CORDIC 的 cos φ（[`cos_sin_deg`]，误差 ≤ 2^8）做 256 位精确比较，二分
//!   得到夹角的 µdeg 区间 [lo, hi]，再按 2·ACID_DIR_ERR_UDEG 放宽后交给 [`judge`]；
//! - 实体为凹顶点组：同一轮廓上下标相邻且与组首距离 < L 的凹顶点为一组，只取 lo 最小者（平局取下标
//!   小）；没有凹顶点的轮廓按 judge_beyond 计 1 个实体；
//! - 走窗绕回 v 仍未达到 L 的轮廓 excluded：不判角，scope 记 coverage_loss
//!   `acid_trap_contours_excluded`（该层不能 pass）并出 audit_acid_trap_excluded（info）。
//!
//! 检查不另行合成（所用几何已在 prepare 中准入、合成并结算）；工作量为走窗步数（先计数后前进），
//! 每层以 SPACING_PAIR_EVAL_MAX 封顶，超限该层 blocked（measure_work_budget_exceeded），不输出部分
//! 列表。没有铜层时 board scope 为 not_applicable(no_copper_layer)。

use std::collections::BTreeMap;

use copperlens_geom::expand::Item;
use copperlens_geom::flatten::{mul_wide, FLATTEN_TOLERANCE_NM};
use copperlens_geom::polygon::{ScaledPoint, ScaledShape};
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
    /// 弦 p_k − v 与是否跨拐角（中间顶点偏离弦超过 2δ）。
    Chord { chord: V, spans: bool },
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
    spans: bool,
    concave: bool,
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
        let at = |t: usize| {
            if forward {
                (i + t) % n
            } else {
                (i + n - t % n) % n
            }
        };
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
        Ok(Window::Chord { chord, spans })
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
                },
                Window::Chord {
                    chord: w,
                    spans: sw,
                },
            ) = (forward, backward)
            else {
                return Ok(None);
            };
            out.push(Vertex {
                u,
                w,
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
    /// (形状下标, 轮廓下标：0 为外轮廓，孔从 1 起)。
    key: [u64; 2],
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
    let err = 2 * ACID_DIR_ERR_UDEG;
    let lower = (lo - err).max(0);
    let upper = (hi + err).min(ANGLE_MAX_UDEG);
    let interval = MeasuredInterval {
        lower: Rational::from_int(lower),
        upper: Some(Rational::from_int(upper)),
        unit: Unit::Udeg,
    };
    let mut judgement = judge(&interval, set, false);
    let decided = matches!(judgement.verdict, CheckVerdict::Pass | CheckVerdict::Fail);
    if spans && decided {
        judgement = Judgement {
            verdict: CheckVerdict::Uncertain,
            decided_on: None,
            reasons: vec![WINDOW_SPANS_CORNER],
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
            uncertain: spans,
            uncertain_reasons: if spans {
                vec![WINDOW_SPANS_CORNER]
            } else {
                Vec::new()
            },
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
                spans: false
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
