//! S-D spike (TASK-002): area error bound |dA| <= sum L_e * D_e against a
//! reference computed on input coordinates x 2^20, topology-change threshold,
//! and post-hoc certificates (G13).
//!
//! - `sd --out <dir>` evaluates the S-D corpus (1000 random oblique groups x
//!   {Union, Difference} plus the concentric-arc cases) with the S-A engine
//!   configuration and writes cases.jsonl, counterexamples.jsonl,
//!   certificates.json, topology.json and crosscheck-s1024.jsonl.
//! - `sd-decide --results <dir>` recomputes AREA_BOUND_KIND and
//!   UNCERTAIN_D_FACTOR from cases.jsonl and counterexamples.jsonl, checks
//!   certificates.json / topology.json against the recomputation and prints
//!   the two Decision lines (`--measurements`: the report tables instead).
//!
//! Both commands first gate on the `## Decision` section of the S-A report
//! (PC-010): SCALE_S, EPSILON_NM, E6 and D3_ENGINE must be present, and
//! E6=flipped / D3_ENGINE=reevaluate stop with exit 2.
//!
//! Units: "units" are test-engine grid units (input x SCALE_S). Areas are
//! rationals a_*_num / a_den in input units^2 with a_den = 2^41 S^2, because
//! the shoelace sum is twice the area: A_test = area2_test / (2 S^2) and
//! A_ref = area2_ref / (2 * 2^40). Decisions use integer fields only.

mod certificate;
mod inject;

use crate::trig::{self, Trig};
use crate::{canon, e6, engine};
use certificate::Seg;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::Precision;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use serde_json::{json, Value};
use spike_corpus::sd::{self as corpus, ArcShape};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

/// Reference scale: input coordinates x 2^20 (|x|, |y| <= 2^40 -> <= 2^60).
pub const REF_SHIFT: u32 = 20;
const REF_SCALE: i64 = 1 << REF_SHIFT;
/// Search radius (test units) of the measured narrowest feature.
const NEAR_MISS_CAP: i64 = 64;
/// Mutations tried per injection class and clean case until one is a real
/// defect (fails the reference oracle).
const INJECT_ATTEMPTS: u64 = 8;
const INJECT_SEED_BASE: u64 = 0x5DE0_0000_0000;
const ARC_SEED_BASE: u64 = 0x5DA0_0000;
pub const MIN_CASES: usize = 1000;
pub const MIN_PER_CLASS: usize = 100;
const CERTS: [&str; 4] = ["C1", "C2", "C3", "C4"];
const CLASSES: [&str; 3] = ["shift_vertex", "drop_thin_strip", "merge_holes"];
const DEFAULT_SA_REPORT: &str = "docs/spikes/S-A.md";
const USAGE_RUN: &str =
    "usage: spike-harness sd --out <dir> [--sa-report <S-A.md>] [--jobs N] [--groups N]";
const USAGE_DECIDE: &str =
    "usage: spike-harness sd-decide --results <dir> [--sa-report <S-A.md>] [--measurements]";

// ------------------------------------------------------------------- args

fn opt<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == key)?;
    args.get(i + 1).map(String::as_str)
}

fn flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

// ---------------------------------------------------------------- S-A gate

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaParams {
    pub scale_s: i64,
    pub epsilon_nm: i64,
    pub trig: Trig,
}

/// KEY=VALUE lines of the `## Decision` section (up to the next `## `).
fn decision_pairs(text: &str) -> BTreeMap<String, String> {
    let mut on = false;
    let mut out = BTreeMap::new();
    for line in text.lines() {
        if line.starts_with("## ") {
            on = line.trim_end() == "## Decision";
            continue;
        }
        if on {
            if let Some((k, v)) = line.trim().split_once('=') {
                out.insert(k.to_string(), v.to_string());
            }
        }
    }
    out
}

/// PC-010 gate on the S-A report text; every error means exit 2.
pub fn sa_gate(text: &str) -> Result<SaParams, String> {
    let d = decision_pairs(text);
    let missing: Vec<&str> = ["D3_ENGINE", "SCALE_S", "EPSILON_NM", "E6"]
        .into_iter()
        .filter(|k| !d.contains_key(*k))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "S-A Decision lacks {} (upstream blocked)",
            missing.join(", ")
        ));
    }
    match d["E6"].as_str() {
        "adopted" => {}
        "flipped" => return Err("S-A E6=flipped: plan --revise required".to_string()),
        v => return Err(format!("S-A E6={v}: expected adopted")),
    }
    match d["D3_ENGINE"].as_str() {
        "i64" => {}
        "reevaluate" => return Err("S-A D3_ENGINE=reevaluate: plan --revise required".to_string()),
        v => return Err(format!("S-A D3_ENGINE={v}: expected i64")),
    }
    let scale_s: i64 = d["SCALE_S"]
        .parse()
        .map_err(|_| format!("S-A SCALE_S={}: not an integer", d["SCALE_S"]))?;
    if scale_s <= 0 || REF_SCALE % scale_s != 0 || scale_s & (scale_s - 1) != 0 {
        return Err(format!(
            "S-A SCALE_S={scale_s}: S-D needs a power of two dividing the 2^20 reference"
        ));
    }
    let epsilon_nm: i64 = d["EPSILON_NM"]
        .parse()
        .ok()
        .filter(|&e| e > 0)
        .ok_or_else(|| format!("S-A EPSILON_NM={}: not a positive integer", d["EPSILON_NM"]))?;
    let trig = match d.get("TRIG_RECOMMENDATION").map(String::as_str) {
        Some("q62_table") => Trig::Q62Table,
        Some("i_float_rotation") => Trig::IFloatRotation,
        other => {
            return Err(format!(
                "S-A TRIG_RECOMMENDATION={other:?}: the arcs need q62_table or i_float_rotation"
            ))
        }
    };
    Ok(SaParams {
        scale_s,
        epsilon_nm,
        trig,
    })
}

fn gate(args: &[String], cmd: &str) -> Result<SaParams, ExitCode> {
    let path = opt(args, "--sa-report").unwrap_or(DEFAULT_SA_REPORT);
    let text = std::fs::read_to_string(path).map_err(|e| {
        eprintln!("{cmd}: cannot read {path}: {e} (upstream blocked)");
        ExitCode::from(2)
    })?;
    sa_gate(&text).map_err(|e| {
        eprintln!("{e}");
        ExitCode::from(2)
    })
}

// ------------------------------------------------------------------ corpus

struct Spec {
    case_id: String,
    seed: u64,
    kind: &'static str,
    rule: OverlayRule,
    desc: String,
    gap: Option<i64>,
    strip: Option<i64>,
    subject: Vec<IntContour<i64>>,
    clip: Vec<IntContour<i64>>,
}

fn rule_name(rule: OverlayRule) -> &'static str {
    match rule {
        OverlayRule::Union => "union",
        OverlayRule::Difference => "difference",
        _ => "other",
    }
}

fn oblique_specs(groups: usize) -> Vec<Spec> {
    let mut v = Vec::new();
    for g in 0..groups {
        let (seed, gap, strip) = corpus::group_params(g);
        let contours = corpus::random_oblique(seed, gap, strip);
        let (subject, clip) = contours.split_at(corpus::SUBJECT_CONTOURS);
        for rule in [OverlayRule::Union, OverlayRule::Difference] {
            v.push(Spec {
                case_id: format!("obl-{g:04}-{}", rule_name(rule)),
                seed,
                kind: "oblique",
                rule,
                desc: format!("group {g} gap={gap} strip={strip}"),
                gap: Some(gap),
                strip: Some(strip),
                subject: subject.to_vec(),
                clip: clip.to_vec(),
            });
        }
    }
    v
}

/// E6 grid of the harness: S-A step solver and the recommended trigonometry.
struct Grid(Trig);

impl corpus::ArcGrid for Grid {
    fn step(&self, r: i64, eps: i64) -> u32 {
        e6::step_for(r, eps, self.0).0
    }

    fn point(&self, r: i64, j: u32) -> (i64, i64) {
        let (c, s) = trig::table(self.0)[j as usize];
        trig::scale_in(r, c, s)
    }
}

fn shape_desc(s: &ArcShape) -> String {
    match *s {
        ArcShape::Circle { r } => format!("circle r={r}"),
        ArcShape::Sector {
            r_in,
            r_out,
            a0,
            a1,
        } => format!("sector r={r_in}..{r_out} a={a0}..{a1}"),
    }
}

/// Concentric-arc cases: circle x sector (radius in [r_in, r_out]; Union and
/// both differences), sector pairs of one ring with different ranges, sectors
/// sharing a radius, and nested circles.
fn arc_specs(eps: i64, trig: Trig) -> Vec<Spec> {
    let shapes = corpus::arc_shapes(&corpus::ARC_RADII_NM);
    let contours = corpus::concentric_arcs(&corpus::ARC_RADII_NM, eps, &Grid(trig));
    let mut v: Vec<Spec> = Vec::new();
    let mut push = |kind: &'static str, rule: OverlayRule, a: usize, b: usize| {
        let n = v.len();
        let op = if rule == OverlayRule::Union { "+" } else { "-" };
        v.push(Spec {
            case_id: format!("arc-{n:03}-{}", rule_name(rule)),
            seed: ARC_SEED_BASE + n as u64,
            kind,
            rule,
            desc: format!("{} {op} {}", shape_desc(&shapes[a]), shape_desc(&shapes[b])),
            gap: None,
            strip: None,
            subject: vec![contours[a].clone()],
            clip: vec![contours[b].clone()],
        });
    };
    use OverlayRule::{Difference, Union};
    for (si, s) in shapes.iter().enumerate() {
        let ArcShape::Sector { r_in, r_out, .. } = *s else {
            continue;
        };
        for (ci, c) in shapes.iter().enumerate() {
            if let ArcShape::Circle { r } = *c {
                if r_in <= r && r <= r_out {
                    push("arc_circle_sector", Union, ci, si);
                    push("arc_circle_sector", Difference, ci, si);
                    push("arc_circle_sector", Difference, si, ci);
                }
            }
        }
    }
    for (a, sa) in shapes.iter().enumerate() {
        for (b, sb) in shapes.iter().enumerate().skip(a + 1) {
            if let (
                ArcShape::Sector {
                    r_in: i1,
                    r_out: o1,
                    a0,
                    a1,
                },
                ArcShape::Sector {
                    r_in: i2,
                    r_out: o2,
                    a0: b0,
                    a1: b1,
                },
            ) = (*sa, *sb)
            {
                if (i1, o1) == (i2, o2) {
                    push("arc_sector_sector", Union, a, b);
                    push("arc_sector_sector", Difference, a, b);
                }
                if o1 == i2 && (a0, a1) == (b0, b1) {
                    push("arc_shared_radius", Union, a, b);
                    push("arc_shared_radius", Difference, b, a);
                }
            }
        }
    }
    for (a, sa) in shapes.iter().enumerate() {
        for (b, sb) in shapes.iter().enumerate().skip(a + 1) {
            if let (ArcShape::Circle { .. }, ArcShape::Circle { .. }) = (sa, sb) {
                push("arc_circle_circle", Union, b, a);
                push("arc_circle_circle", Difference, b, a);
            }
        }
    }
    v
}

// ------------------------------------------------------------- engine runs

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Obs {
    /// Cumulative D_obs (sum over split rounds of the round maximum), units x 1e6, ceil.
    d_micro: u64,
    /// Largest single displacement, units x 1e6, ceil.
    d_event_micro: u64,
    repair_rounds: u32,
    rounded: u64,
    snapped: u64,
}

impl Obs {
    /// D_e: D_obs rounded up to whole grid units.
    fn d_units(&self) -> i64 {
        self.d_micro.div_ceil(1_000_000) as i64
    }
}

#[cfg(feature = "instrument")]
fn obs_reset() {
    i_overlay::spike_counters::reset();
}

#[cfg(not(feature = "instrument"))]
fn obs_reset() {}

#[cfg(feature = "instrument")]
fn obs_take() -> Option<Obs> {
    let c = i_overlay::spike_counters::take();
    Some(Obs {
        d_micro: c
            .round_d_obs_sq
            .iter()
            .map(|&(n, d)| ceil_micro(n, d))
            .fold(0, u64::saturating_add),
        d_event_micro: ceil_micro(c.d_obs_sq_num, c.d_obs_sq_den),
        repair_rounds: c
            .rounds_per_call
            .iter()
            .map(|n| n.saturating_sub(1))
            .max()
            .unwrap_or(0),
        rounded: c.rounded_events,
        snapped: c.snapped_events,
    })
}

#[cfg(not(feature = "instrument"))]
fn obs_take() -> Option<Obs> {
    None
}

/// ceil(sqrt(num / den) * 1e6); 0 when `den == 0` (no event). Same as the
/// S-A helper (private there).
#[cfg(feature = "instrument")]
fn ceil_micro(num: u128, den: u128) -> u64 {
    if den == 0 {
        return 0;
    }
    let q = num / den;
    if q >= 1 << 80 {
        return u64::MAX;
    }
    let target = trig::mul_wide(num, 1_000_000_000_000);
    let (mut lo, mut hi) = (0u128, (q.isqrt() + 1) * 1_000_000);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if trig::mul_wide(mid * mid, den) >= target {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo as u64
}

fn scaled(cs: &[IntContour<i64>], k: i64) -> Vec<IntContour<i64>> {
    cs.iter()
        .map(|c| c.iter().map(|p| IntPoint::new(p.x * k, p.y * k)).collect())
        .collect()
}

/// Explicit single-thread Solver (Strategy::Auto, Precision::HIGH); the
/// counters are thread-local, so parallel cases do not mix.
fn boolean(
    subject: &[IntContour<i64>],
    clip: &[IntContour<i64>],
    rule: OverlayRule,
) -> (IntShapes<i64>, Obs) {
    obs_reset();
    let out = engine::boolean(subject, clip, rule, engine::solver_single(Precision::HIGH));
    (out, obs_take().unwrap_or_default())
}

// ------------------------------------------------------------ exact areas

/// (a_test_num, a_ref_num, a_den): both areas in input units^2.
pub fn area_rationals(area2_test: i128, area2_ref: i128, s: i64) -> (i128, i128, i128) {
    let s2 = s as i128 * s as i128;
    let r2 = 1i128 << (2 * REF_SHIFT);
    (area2_test * r2, area2_ref * s2, 2 * r2 * s2)
}

/// |dA| > bound: |delta_num| / a_den > bound_units / S^2, i.e.
/// |delta_num| > bound_units * 2^41.
pub fn exceeds_bound(delta_num: i128, bound_units: u128) -> bool {
    delta_num.unsigned_abs() > bound_units << (2 * REF_SHIFT + 1)
}

/// floor(|dA| / bound * 1e6); None when the bound is 0 and dA is not.
pub fn ratio_micro(delta_num: i128, bound_units: u128) -> Option<u64> {
    let d = delta_num.unsigned_abs();
    if bound_units == 0 {
        return (d == 0).then_some(0);
    }
    Some((d * 1_000_000 / (bound_units << (2 * REF_SHIFT + 1))) as u64)
}

fn ceil_len(s: Seg) -> u128 {
    let (dx, dy) = ((s.1 .0 - s.0 .0) as i128, (s.1 .1 - s.0 .1) as i128);
    let l2 = (dx * dx + dy * dy) as u128;
    let r = l2.isqrt();
    if r * r == l2 {
        r
    } else {
        r + 1
    }
}

/// sum over output edges of ceil(|e|) * D.
fn bound_units(out: &IntShapes<i64>, d: i64) -> u128 {
    certificate::output_segments(out)
        .into_iter()
        .map(ceil_len)
        .sum::<u128>()
        * d as u128
}

fn scaled_segments(out: &IntShapes<i64>, k: i64) -> Vec<Seg> {
    certificate::output_segments(out)
        .into_iter()
        .map(|(a, b)| ((a.0 * k, a.1 * k), (b.0 * k, b.1 * k)))
        .collect()
}

fn vertices(out: &IntShapes<i64>) -> usize {
    out.iter().flatten().map(Vec::len).sum()
}

fn micro_units(m: u64) -> f64 {
    m as f64 / 1e6
}

// -------------------------------------------------------------- evaluation

struct Evaluated {
    case: Value,
    counterexamples: Vec<Value>,
    crosscheck: Value,
}

fn evaluate(index: usize, spec: &Spec, s: i64) -> Evaluated {
    let rule = spec.rule;
    let (subj_t, clip_t) = (scaled(&spec.subject, s), scaled(&spec.clip, s));
    let (out, obs) = boolean(&subj_t, &clip_t, rule);
    let (refo, robs) = boolean(
        &scaled(&spec.subject, REF_SCALE),
        &scaled(&spec.clip, REF_SCALE),
        rule,
    );
    let area2_ref = canon::area_i128(&refo).expect("reference area overflows i128");
    let area = |o: &IntShapes<i64>, s: i64| {
        let a2 = canon::area_i128(o).expect("test area overflows i128");
        area_rationals(a2, area2_ref, s)
    };
    let (d, d_ref) = (obs.d_units(), robs.d_units());
    let (a_test, a_ref, a_den) = area(&out, s);
    let delta = a_test - a_ref;
    let bound = bound_units(&out, d);
    let natural = exceeds_bound(delta, bound);
    let margin = bound_units(&refo, d_ref) * 2 * (s as u128 * s as u128);
    let beyond = delta.unsigned_abs() > (bound << (2 * REF_SHIFT + 1)) + margin;
    let (ct, cr) = (canon::counts(&out), canon::counts(&refo));

    let input_t: Vec<IntContour<i64>> = subj_t.iter().chain(&clip_t).cloned().collect();
    let designed = spec.strip.map(|t| match spec.gap {
        Some(g) if g > 0 => t.min(g) * s,
        _ => t * s,
    });
    let near = certificate::near_miss_micro(&input_t, NEAR_MISS_CAP);
    let min_feature = [designed.map(|w| w as u64 * 1_000_000), near]
        .into_iter()
        .flatten()
        .min();

    // Oracle: two-sided distance to the reference in reference units.
    let k = REF_SCALE / s;
    let tol = d * k + d_ref;
    let ref_segs = certificate::output_segments(&refo);
    let oracle =
        |o: &IntShapes<i64>| certificate::two_sided_within(&scaled_segments(o, k), &ref_segs, tol);
    let certs = |o: &IntShapes<i64>| {
        [
            certificate::c1_one_sided(&input_t, o, d),
            certificate::c2_two_sided(&input_t, o, d),
            certificate::c3_boundary(&subj_t, &clip_t, rule, o, d),
            certificate::c4_corners(&subj_t, &clip_t, rule, o, d),
        ]
    };
    let oracle_ok = oracle(&out);
    let ref_distance_micro = ref_distance(&scaled_segments(&out, k), &ref_segs)
        .map(|t| (t as u128 * 1_000_000).div_ceil(k as u128) as u64);
    let base = certs(&out);
    let topology_equal = ct == cr;

    let case = json!({
        "case_id": spec.case_id,
        "seed": spec.seed,
        "kind": spec.kind,
        "rule": rule_name(rule),
        "desc": spec.desc,
        "gap_units": spec.gap,
        "strip_units": spec.strip,
        "input_vertices": input_t.iter().map(Vec::len).sum::<usize>(),
        "output_vertices": vertices(&out),
        "ref_vertices": vertices(&refo),
    });
    let rest = json!({
        "a_test_num": a_test.to_string(),
        "a_ref_num": a_ref.to_string(),
        "a_den": a_den.to_string(),
        "delta_num": delta.to_string(),
        "bound_units": u64::try_from(bound).expect("bound fits u64"),
        "ratio_micro": ratio_micro(delta, bound),
        "natural": natural,
        "natural_beyond_ref_margin": beyond,
        "ref_margin_num": margin.to_string(),
        "d_obs_units": d,
        "d_obs_micro": obs.d_micro,
        "d_obs_event_max_micro": obs.d_event_micro,
    });
    let more = json!({
        "repair_rounds": obs.repair_rounds,
        "rounded_events": obs.rounded,
        "snapped_events": obs.snapped,
        "d_ref_units": d_ref,
        "d_ref_micro": robs.d_micro,
        "ref_snapped_events": robs.snapped,
        "topology_equal": topology_equal,
        "shapes_test": ct.0,
        "holes_test": ct.1,
        "shapes_ref": cr.0,
        "holes_ref": cr.1,
        "min_feature_units": min_feature.map(micro_units),
        "min_feature_micro": min_feature,
        "designed_min_feature_units": designed,
        "near_miss_micro": near,
        "oracle_ok": oracle_ok,
        "ref_distance_micro": ref_distance_micro,
        "C1": base[0],
        "C2": base[1],
        "C3": base[2],
        "C4": base[3],
    });
    let case = merged([case, rest, more]);

    let mut counterexamples = Vec::new();
    if natural {
        counterexamples.push(json!({
            "source": "natural",
            "class": "natural",
            "case_id": spec.case_id,
            "kind": spec.kind,
            "rule": rule_name(rule),
            "seed": spec.seed,
            "attempt": 0,
            "detail": "|dA| > bound",
            "d_obs_units": d,
            "oracle_ok": oracle_ok,
            "area_exceeds_bound": true,
            "topology_equal": topology_equal,
            "C1": base[0],
            "C2": base[1],
            "C3": base[2],
            "C4": base[3],
        }));
    } else if topology_equal && oracle_ok {
        for (ci, class) in CLASSES.iter().enumerate() {
            for attempt in 0..INJECT_ATTEMPTS {
                let seed = INJECT_SEED_BASE
                    + ((index as u64 * CLASSES.len() as u64 + ci as u64) << 4)
                    + attempt;
                let mutated = match ci {
                    0 => inject::shift_vertex(&out, d, seed),
                    1 => inject::drop_thin_strip(&out, seed),
                    _ => inject::merge_holes(&out, seed),
                };
                let Some((m, detail)) = mutated else { break };
                if oracle(&m) {
                    continue;
                }
                let (a_m, a_r, _) = area(&m, s);
                let r = certs(&m);
                counterexamples.push(json!({
                    "source": "inject",
                    "class": class,
                    "case_id": spec.case_id,
                    "kind": spec.kind,
                    "rule": rule_name(rule),
                    "seed": seed,
                    "attempt": attempt,
                    "detail": detail,
                    "d_obs_units": d,
                    "oracle_ok": false,
                    "area_exceeds_bound": exceeds_bound(a_m - a_r, bound_units(&m, d)),
                    "topology_equal": canon::counts(&m) == cr,
                    "C1": r[0],
                    "C2": r[1],
                    "C3": r[2],
                    "C4": r[3],
                }));
                break;
            }
        }
    }

    // Cross-check at the other scale (risk: missed displacements would show
    // up as counterexamples at one scale only).
    let s2 = if s == 1 { 1024 } else { 1 };
    let (out2, obs2) = boolean(&scaled(&spec.subject, s2), &scaled(&spec.clip, s2), rule);
    let (a2, ar2, den2) = area(&out2, s2);
    let bound2 = bound_units(&out2, obs2.d_units());
    let c2 = canon::counts(&out2);
    let crosscheck = json!({
        "case_id": spec.case_id,
        "s": s2,
        "a_test_num": a2.to_string(),
        "a_ref_num": ar2.to_string(),
        "a_den": den2.to_string(),
        "bound_units": u64::try_from(bound2).expect("bound fits u64"),
        "ratio_micro": ratio_micro(a2 - ar2, bound2),
        "natural": exceeds_bound(a2 - ar2, bound2),
        "d_obs_units": obs2.d_units(),
        "d_obs_micro": obs2.d_micro,
        "snapped_events": obs2.snapped,
        "topology_equal": c2 == cr,
        "shapes_test": c2.0,
        "holes_test": c2.1,
    });
    Evaluated {
        case,
        counterexamples,
        crosscheck,
    }
}

/// Smallest t (reference units) with `two_sided_within(test, refs, t)`: the
/// sampled two-sided distance between the outputs; None above 2^40.
fn ref_distance(test: &[Seg], refs: &[Seg]) -> Option<i64> {
    let ok = |t: i64| certificate::two_sided_within(test, refs, t);
    if ok(0) {
        return Some(0);
    }
    let mut hi = 1i64;
    while !ok(hi) {
        if hi >= 1 << 40 {
            return None;
        }
        hi *= 2;
    }
    let mut lo = hi / 2;
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if ok(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// One JSON object with the fields of all `parts` (json! has a recursion
/// limit, so long records are built in pieces).
fn merged<const N: usize>(parts: [Value; N]) -> Value {
    let mut out = serde_json::Map::new();
    for p in parts {
        if let Value::Object(m) = p {
            out.extend(m);
        }
    }
    Value::Object(out)
}

/// Order-preserving parallel map over `jobs` scoped threads.
fn par_map<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    f: impl Fn(usize, &T) -> R + Sync,
) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(i, item);
                *slots[i].lock().expect("result slot") = Some(r);
            });
        }
    });
    slots
        .into_iter()
        .map(|m| m.into_inner().expect("result slot").expect("evaluated"))
        .collect()
}

// --------------------------------------------------------------- summaries

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a Value, String> {
    v.get(k)
        .ok_or_else(|| format!("missing field {k:?} in {v}"))
}

fn get_bool(v: &Value, k: &str) -> Result<bool, String> {
    field(v, k)?
        .as_bool()
        .ok_or_else(|| format!("{k:?} is not a bool"))
}

fn get_u64(v: &Value, k: &str) -> Result<u64, String> {
    field(v, k)?
        .as_u64()
        .ok_or_else(|| format!("{k:?} is not an unsigned integer"))
}

fn get_opt_u64(v: &Value, k: &str) -> Result<Option<u64>, String> {
    let x = field(v, k)?;
    if x.is_null() {
        Ok(None)
    } else {
        x.as_u64()
            .map(Some)
            .ok_or_else(|| format!("{k:?} is not an unsigned integer or null"))
    }
}

fn get_str<'a>(v: &'a Value, k: &str) -> Result<&'a str, String> {
    field(v, k)?
        .as_str()
        .ok_or_else(|| format!("{k:?} is not a string"))
}

fn get_i128(v: &Value, k: &str) -> Result<i128, String> {
    get_str(v, k)?
        .parse()
        .map_err(|_| format!("{k:?} is not an integer string"))
}

/// n / d truncated to 6 decimals (integer arithmetic; such numbers survive a
/// JSON round trip exactly). Display only: decisions use the counts.
fn rate(n: usize, d: usize) -> Value {
    if d == 0 {
        Value::Null
    } else {
        json!(micro_units((n as u128 * 1_000_000 / d as u128) as u64))
    }
}

/// Rule 3 (findings.json S-D): a candidate that captures the whole
/// counterexample set allows `certified`; among several, the lowest false
/// positive count wins (ties: first in C1..C4 order).
pub fn area_bound_kind(stats: &[(&str, usize, usize, usize)]) -> (&'static str, Option<String>) {
    let best = stats
        .iter()
        .filter(|(_, captured, total, _)| *total > 0 && captured == total)
        .min_by_key(|(_, _, _, fp)| *fp);
    match best {
        Some((name, ..)) => ("certified", Some(name.to_string())),
        None => ("empirical", None),
    }
}

/// Rule 2: max(2, max over topology changes of ceil(w / D_e)).
pub fn uncertain_factor(changes: &[(u64, i64)]) -> u64 {
    changes
        .iter()
        .map(|&(w_micro, d)| w_micro.div_ceil(d as u64 * 1_000_000))
        .fold(2, u64::max)
}

struct Summary {
    certificates: Value,
    topology: Value,
    kind: &'static str,
    factor: u64,
}

fn meta(sa: &SaParams) -> Value {
    json!({
        "scale_s": sa.scale_s,
        "epsilon_nm": sa.epsilon_nm,
        "trig": sa.trig.name(),
        "reference": "input x 2^20, same engine configuration",
        "d_units": "D_e = ceil(cumulative D_obs) of the test run (spike_counters)",
        "counterexample_set": "natural (|dA| > sum L_e D_e) + injected (fail the reference oracle)",
        "clean_set": "base cases that are not natural counterexamples",
        "verified_clean_set": "clean cases whose output passes the reference oracle",
        "captured": "certificate returns false on a counterexample",
        "false_positive": "certificate returns false on a clean case",
    })
}

/// Recomputes the certificate and topology summaries from the raw rows.
fn summarize(cases: &[Value], cex: &[Value], sa: &SaParams) -> Result<Summary, String> {
    let den = (1i128 << (2 * REF_SHIFT + 1)) * (sa.scale_s as i128 * sa.scale_s as i128);
    let mut naturals = BTreeMap::new();
    let mut clean = Vec::new();
    let mut changes = Vec::new();
    for c in cases {
        let id = get_str(c, "case_id")?;
        let (t, r) = (get_i128(c, "a_test_num")?, get_i128(c, "a_ref_num")?);
        if get_i128(c, "a_den")? != den || get_i128(c, "delta_num")? != t - r {
            return Err(format!(
                "{id}: a_den / delta_num inconsistent with SCALE_S={}",
                sa.scale_s
            ));
        }
        let natural = exceeds_bound(t - r, get_u64(c, "bound_units")? as u128);
        if natural != get_bool(c, "natural")? {
            return Err(format!("{id}: natural flag disagrees with |dA| > bound"));
        }
        let certs: Vec<bool> = CERTS
            .iter()
            .map(|k| get_bool(c, k))
            .collect::<Result<_, _>>()?;
        if natural {
            naturals.insert(id.to_string(), certs);
        } else {
            clean.push((get_bool(c, "oracle_ok")?, certs));
        }
        if !get_bool(c, "topology_equal")? {
            let d = get_u64(c, "d_obs_units")? as i64;
            let w = get_opt_u64(c, "min_feature_micro")?;
            let Some(w) = w.filter(|_| d > 0) else {
                return Err(format!(
                    "{id}: topology change with D_e={d} and narrowest feature {w:?}; investigate"
                ));
            };
            changes.push((c, w, d));
        }
    }

    // Counterexample set.
    let mut rows: Vec<(&str, Vec<bool>)> = Vec::new();
    let mut seen_natural = 0;
    for x in cex {
        let class = get_str(x, "class")?;
        let certs: Vec<bool> = CERTS
            .iter()
            .map(|k| get_bool(x, k))
            .collect::<Result<_, _>>()?;
        match (get_str(x, "source")?, class) {
            ("natural", "natural") => {
                let id = get_str(x, "case_id")?;
                if naturals.get(id) != Some(&certs) {
                    return Err(format!(
                        "{id}: natural counterexample row disagrees with cases.jsonl"
                    ));
                }
                seen_natural += 1;
            }
            ("inject", c) if CLASSES.contains(&c) => {
                if get_bool(x, "oracle_ok")? {
                    return Err(format!("{c}: injected row passes the oracle"));
                }
            }
            (s, c) => return Err(format!("unknown counterexample source/class {s}/{c}")),
        }
        rows.push((class, certs));
    }
    if seen_natural != naturals.len() {
        return Err(format!(
            "{} natural cases but {seen_natural} natural counterexample rows",
            naturals.len()
        ));
    }

    let mut certificates = serde_json::Map::new();
    certificates.insert("meta".into(), meta(sa));
    let mut counts = serde_json::Map::new();
    for class in std::iter::once("natural").chain(CLASSES) {
        counts.insert(
            class.into(),
            json!(rows.iter().filter(|r| r.0 == class).count()),
        );
    }
    counts.insert("total".into(), json!(rows.len()));
    certificates.insert("counterexamples".into(), Value::Object(counts));
    let verified = clean.iter().filter(|c| c.0).count();
    let mut stats = Vec::new();
    for (i, name) in CERTS.iter().enumerate() {
        let captured = rows.iter().filter(|r| !r.1[i]).count();
        let fp = clean.iter().filter(|c| !c.1[i]).count();
        let fp_verified = clean.iter().filter(|c| c.0 && !c.1[i]).count();
        let mut by_class = serde_json::Map::new();
        for class in std::iter::once("natural").chain(CLASSES) {
            let of: Vec<_> = rows.iter().filter(|r| r.0 == class).collect();
            by_class.insert(
                class.into(),
                json!({"captured": of.iter().filter(|r| !r.1[i]).count(), "total": of.len()}),
            );
        }
        certificates.insert(
            name.to_string(),
            json!({
                "capture_rate": rate(captured, rows.len()),
                "captured": captured,
                "total": rows.len(),
                "false_positive_rate": rate(fp, clean.len()),
                "false_positives": fp,
                "clean_cases": clean.len(),
                "verified_clean_false_positive_rate": rate(fp_verified, verified),
                "verified_clean_false_positives": fp_verified,
                "verified_clean_cases": verified,
                "by_class": by_class,
            }),
        );
        stats.push((*name, captured, rows.len(), fp));
    }
    let (kind, selected) = area_bound_kind(&stats);
    certificates.insert("selected".into(), json!(selected));
    certificates.insert("area_bound_kind".into(), json!(kind));

    let pairs: Vec<(u64, i64)> = changes.iter().map(|&(_, w, d)| (w, d)).collect();
    let factor = uncertain_factor(&pairs);
    let list: Vec<Value> = changes
        .iter()
        .map(|&(c, w, d)| {
            json!({
                "case_id": c["case_id"],
                "kind": c["kind"],
                "rule": c["rule"],
                "desc": c["desc"],
                "shapes_test": c["shapes_test"],
                "holes_test": c["holes_test"],
                "shapes_ref": c["shapes_ref"],
                "holes_ref": c["holes_ref"],
                "d_obs_units": d,
                "designed_min_feature_units": c["designed_min_feature_units"],
                "near_miss_micro": c["near_miss_micro"],
                "min_feature_micro": w,
                "min_feature_units": micro_units(w),
                "ratio_ceil": w.div_ceil(d as u64 * 1_000_000),
                "ref_distance_micro": c["ref_distance_micro"],
            })
        })
        .collect();
    let t_max = changes.iter().map(|&(_, w, _)| w).max();
    let topology = json!({
        "meta": meta(sa),
        "rule": "UNCERTAIN_D_FACTOR = max(2, max over topology changes of ceil(w / D_e)); w = narrowest feature of the case (designed width or measured vertex-segment near miss)",
        "cases": cases.len(),
        "count": changes.len(),
        "t_max_micro": t_max,
        "t_max_units": t_max.map(micro_units),
        "uncertain_d_factor": factor,
        "changes": list,
    });
    Ok(Summary {
        certificates: Value::Object(certificates),
        topology,
        kind,
        factor,
    })
}

// --------------------------------------------------------------------- run

fn write_jsonl(path: &Path, rows: &[Value]) -> Result<(), String> {
    let mut text = String::new();
    for r in rows {
        text.push_str(&serde_json::to_string(r).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_json(path: &Path, v: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())? + "\n";
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_jsonl(path: &Path) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", path.display())))
        .collect()
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn run(args: &[String]) -> ExitCode {
    let sa = match gate(args, "sd") {
        Ok(p) => p,
        Err(code) => return code,
    };
    if !cfg!(feature = "instrument") {
        eprintln!("sd: D_obs comes from spike_counters; build with --features instrument");
        return ExitCode::from(2);
    }
    let Some(out_dir) = opt(args, "--out") else {
        eprintln!("{USAGE_RUN}");
        return ExitCode::from(2);
    };
    let parse = |key: &str, default: usize| -> Result<usize, String> {
        opt(args, key).map_or(Ok(default), |v| {
            v.parse().map_err(|_| format!("{key} {v:?}: not a count"))
        })
    };
    let default_jobs = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (jobs, groups) = match (
        parse("--jobs", default_jobs),
        parse("--groups", corpus::GROUPS),
    ) {
        (Ok(j), Ok(g)) => (j, g),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("sd: {e}\n{USAGE_RUN}");
            return ExitCode::from(2);
        }
    };
    let started = std::time::Instant::now();
    let mut specs = oblique_specs(groups);
    specs.extend(arc_specs(sa.epsilon_nm, sa.trig));
    let results = par_map(&specs, jobs, |i, spec| evaluate(i, spec, sa.scale_s));
    let cases: Vec<Value> = results.iter().map(|r| r.case.clone()).collect();
    let cex: Vec<Value> = results
        .iter()
        .flat_map(|r| r.counterexamples.iter().cloned())
        .collect();
    let cross: Vec<Value> = results.iter().map(|r| r.crosscheck.clone()).collect();
    let dir = Path::new(out_dir);
    let written = (|| -> Result<Summary, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{out_dir}: {e}"))?;
        write_jsonl(&dir.join("cases.jsonl"), &cases)?;
        write_jsonl(&dir.join("counterexamples.jsonl"), &cex)?;
        write_jsonl(&dir.join("crosscheck-s1024.jsonl"), &cross)?;
        let summary = summarize(&cases, &cex, &sa)?;
        write_json(&dir.join("certificates.json"), &summary.certificates)?;
        write_json(&dir.join("topology.json"), &summary.topology)?;
        Ok(summary)
    })();
    match written {
        Ok(summary) => {
            eprintln!(
                "sd: {} cases, {} counterexample rows, {} topology changes in {:.1} s ({} jobs) -> {out_dir}",
                cases.len(),
                cex.len(),
                summary.topology["count"],
                started.elapsed().as_secs_f64(),
                jobs
            );
            println!("AREA_BOUND_KIND={}", summary.kind);
            println!("UNCERTAIN_D_FACTOR={}", summary.factor);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sd: {e}");
            ExitCode::from(1)
        }
    }
}

// ------------------------------------------------------------------ decide

struct Loaded {
    cases: Vec<Value>,
    cex: Vec<Value>,
    cross: Vec<Value>,
    summary: Summary,
}

fn load(dir: &Path, sa: &SaParams) -> Result<Loaded, String> {
    let cases = read_jsonl(&dir.join("cases.jsonl"))?;
    let cex = read_jsonl(&dir.join("counterexamples.jsonl"))?;
    let cross = read_jsonl(&dir.join("crosscheck-s1024.jsonl"))?;
    if cases.len() < MIN_CASES {
        return Err(format!(
            "cases.jsonl has {} rows (< {MIN_CASES})",
            cases.len()
        ));
    }
    let summary = summarize(&cases, &cex, sa)?;
    for class in CLASSES {
        let n = cex
            .iter()
            .filter(|x| x.get("class").and_then(Value::as_str) == Some(class))
            .count();
        if n < MIN_PER_CLASS {
            return Err(format!("{class}: {n} injected rows (< {MIN_PER_CLASS})"));
        }
    }
    for (file, v) in [
        ("certificates.json", &summary.certificates),
        ("topology.json", &summary.topology),
    ] {
        if read_json(&dir.join(file))? != *v {
            return Err(format!(
                "{file} differs from the recomputation (stale results or S-A Decision changed: SCALE_S={}, EPSILON_NM={})",
                sa.scale_s, sa.epsilon_nm
            ));
        }
    }
    Ok(Loaded {
        cases,
        cex,
        cross,
        summary,
    })
}

pub fn decide(args: &[String]) -> ExitCode {
    let sa = match gate(args, "sd-decide") {
        Ok(p) => p,
        Err(code) => return code,
    };
    let Some(dir) = opt(args, "--results") else {
        eprintln!("{USAGE_DECIDE}");
        return ExitCode::from(2);
    };
    match load(Path::new(dir), &sa) {
        Ok(l) if flag(args, "--measurements") => {
            print!("{}", measurements(&l, &sa));
            ExitCode::SUCCESS
        }
        Ok(l) => {
            println!("AREA_BOUND_KIND={}", l.summary.kind);
            println!("UNCERTAIN_D_FACTOR={}", l.summary.factor);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sd-decide: {e}");
            ExitCode::from(1)
        }
    }
}

// ------------------------------------------------------------ measurements

fn nearest_rank(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (pct * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn micro_str(m: u64) -> String {
    format!("{}.{:06}", m / 1_000_000, m % 1_000_000)
}

fn num(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

fn yes(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn kinds(rows: &[Value]) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = rows
        .iter()
        .map(|c| (text(c, "kind").to_string(), text(c, "rule").to_string()))
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

/// Markdown `###` sections of the report, generated from the result files.
fn measurements(l: &Loaded, sa: &SaParams) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let cases = &l.cases;
    let groups = kinds(cases);
    let of = |k: &(String, String)| -> Vec<&Value> {
        cases
            .iter()
            .filter(|c| text(c, "kind") == k.0 && text(c, "rule") == k.1)
            .collect()
    };
    let opt_micro = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_u64)
            .map_or("—".to_string(), micro_str)
    };

    let _ = writeln!(
        o,
        "### 用例与 D_obs（被测 S={}，ε={} nm）\n",
        sa.scale_s, sa.epsilon_nm
    );
    let _ = writeln!(o, "D_obs 为累积界（每次布尔调用各轮最大位移之和，单位 = 被测网格单位），D_e = ⌈D_obs⌉；K 为单次 split 调用的修复轮数。\n");
    let _ = writeln!(o, "| kind | rule | 例数 | 输入顶点 min–max | D_e=0 | D_e=1 | D_e≥2 | max D_obs | max 单次位移 | 有吸附的例数 | max K |");
    let _ = writeln!(o, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for k in &groups {
        let rows = of(k);
        let de = |f: &dyn Fn(u64) -> bool| rows.iter().filter(|c| f(num(c, "d_obs_units"))).count();
        let iv: Vec<u64> = rows.iter().map(|c| num(c, "input_vertices")).collect();
        let _ = writeln!(
            o,
            "| {} | {} | {} | {}–{} | {} | {} | {} | {} | {} | {} | {} |",
            k.0,
            k.1,
            rows.len(),
            iv.iter().min().unwrap_or(&0),
            iv.iter().max().unwrap_or(&0),
            de(&|d| d == 0),
            de(&|d| d == 1),
            de(&|d| d >= 2),
            micro_str(
                rows.iter()
                    .map(|c| num(c, "d_obs_micro"))
                    .max()
                    .unwrap_or(0)
            ),
            micro_str(
                rows.iter()
                    .map(|c| num(c, "d_obs_event_max_micro"))
                    .max()
                    .unwrap_or(0)
            ),
            rows.iter().filter(|c| num(c, "snapped_events") > 0).count(),
            rows.iter()
                .map(|c| num(c, "repair_rounds"))
                .max()
                .unwrap_or(0),
        );
    }

    let _ = writeln!(o, "\n### ΔA 与 bound = Σ⌈L_e⌉·D_e\n");
    let _ = writeln!(o, "|ΔA| / bound 是精确有理数比值，表中为 ×1e6 向下取整后的小数；p50 / p99 为 nearest-rank，只统计 bound > 0 的例。“超出参照余量”指 |ΔA| > bound + 参照自身的 Σ⌈L_ref⌉·D_ref。\n");
    let _ = writeln!(
        o,
        "| kind | rule | 例数 | ΔA=0 | bound=0 | p50 | p99 | max | 自然反例 | 超出参照余量 |"
    );
    let _ = writeln!(o, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    for k in &groups {
        let rows = of(k);
        let mut ratios: Vec<u64> = rows
            .iter()
            .filter(|c| num(c, "bound_units") > 0)
            .filter_map(|c| c.get("ratio_micro").and_then(Value::as_u64))
            .collect();
        ratios.sort_unstable();
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            k.0,
            k.1,
            rows.len(),
            rows.iter().filter(|c| text(c, "delta_num") == "0").count(),
            rows.iter().filter(|c| num(c, "bound_units") == 0).count(),
            micro_str(nearest_rank(&ratios, 50)),
            micro_str(nearest_rank(&ratios, 99)),
            micro_str(ratios.last().copied().unwrap_or(0)),
            rows.iter().filter(|c| yes(c, "natural")).count(),
            rows.iter()
                .filter(|c| yes(c, "natural_beyond_ref_margin"))
                .count(),
        );
    }

    let _ = writeln!(o, "\n### 被测输出与参照的距离\n");
    let _ = writeln!(o, "“与参照距离”是被测输出与 2^20 参照之间的采样双向距离（两边的顶点与边中点到对方线段的最大距离，单位 = 被测网格单位，按参照网格向上取整）；oracle 通过即该距离 ≤ D_e + D_ref·S/2^20。\n");
    let _ = writeln!(
        o,
        "| kind | rule | 例数 | max 与参照距离 | 距离 > D_e 的例 | 其中有吸附 | 其中拓扑变化 |"
    );
    let _ = writeln!(o, "|---|---|---:|---:|---:|---:|---:|");
    for k in &groups {
        let rows = of(k);
        let over: Vec<&&Value> = rows.iter().filter(|c| !yes(c, "oracle_ok")).collect();
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} | {} |",
            k.0,
            k.1,
            rows.len(),
            micro_str(
                rows.iter()
                    .map(|c| num(c, "ref_distance_micro"))
                    .max()
                    .unwrap_or(0)
            ),
            over.len(),
            over.iter().filter(|c| num(c, "snapped_events") > 0).count(),
            over.iter().filter(|c| !yes(c, "topology_equal")).count(),
        );
    }

    let topo = &l.summary.topology;
    let changes = topo["changes"].as_array().cloned().unwrap_or_default();
    let _ = writeln!(o, "\n### 拓扑变化（shapes / holes 与参照不同）\n");
    let _ = writeln!(
        o,
        "{} 例中 {} 例拓扑变化。w = min(设计宽度, 实测近距)：设计宽度为该组细条宽 t 与近重合间距 g（g > 0 时）的较小者，实测近距为输入中“顶点到非邻接线段”的最小正距离（只搜 {} 单位以内）；单位均为被测网格单位。\n",
        topo["cases"], topo["count"], NEAR_MISS_CAP
    );
    if changes.is_empty() {
        let _ = writeln!(o, "无。");
    } else {
        let _ = writeln!(o, "| case_id | 几何 | shapes/holes 被测 | shapes/holes 参照 | D_e | 设计宽度 | 实测近距 | w | ⌈w/D_e⌉ | 与参照距离 |");
        let _ = writeln!(o, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");
        for c in &changes {
            let _ = writeln!(
                o,
                "| {} | {} | {}/{} | {}/{} | {} | {} | {} | {} | {} | {} |",
                text(c, "case_id"),
                text(c, "desc"),
                num(c, "shapes_test"),
                num(c, "holes_test"),
                num(c, "shapes_ref"),
                num(c, "holes_ref"),
                num(c, "d_obs_units"),
                c.get("designed_min_feature_units")
                    .and_then(Value::as_u64)
                    .map_or("—".to_string(), |w| w.to_string()),
                opt_micro(c, "near_miss_micro"),
                micro_str(num(c, "min_feature_micro")),
                num(c, "ratio_ceil"),
                opt_micro(c, "ref_distance_micro"),
            );
        }
    }
    let _ = writeln!(
        o,
        "\nT_max = {} 单位；max ⌈w/D_e⌉ = {}；UNCERTAIN_D_FACTOR = max(2, …) = {}。",
        topo["t_max_micro"]
            .as_u64()
            .map_or("—（无拓扑变化）".to_string(), micro_str),
        changes
            .iter()
            .map(|c| num(c, "ratio_ceil"))
            .max()
            .map_or("—".to_string(), |r| r.to_string()),
        topo["uncertain_d_factor"]
    );
    // Attribution check: where do topology changes occur at all?
    let changed = |rows: &[&Value]| rows.iter().filter(|c| !yes(c, "topology_equal")).count();
    let _ = writeln!(
        o,
        "\n按 w 分档（全部用例；“无”= 没有设计细条且 {NEAR_MISS_CAP} 单位内没有近距）：\n"
    );
    let _ = writeln!(o, "| w | 例数 | 拓扑变化 |");
    let _ = writeln!(o, "|---|---:|---:|");
    let w_bin = |c: &Value| match c.get("min_feature_micro").and_then(Value::as_u64) {
        Some(w) if w < 1_000_000 => 0,
        Some(1_000_000) => 1,
        Some(w) if w < 2_000_000 => 2,
        Some(w) if w < 3_000_000 => 3,
        Some(_) => 4,
        None => 5,
    };
    let labels = ["w < 1", "w = 1", "1 < w < 2", "2 ≤ w < 3", "w ≥ 3", "无"];
    for (bin, label) in labels.iter().enumerate() {
        let rows: Vec<&Value> = cases.iter().filter(|c| w_bin(c) == bin).collect();
        let _ = writeln!(o, "| {label} | {} | {} |", rows.len(), changed(&rows));
    }
    let designed = |c: &Value| c.get("designed_min_feature_units").and_then(Value::as_u64);
    let mut widths: Vec<u64> = cases.iter().filter_map(designed).collect();
    widths.sort_unstable();
    widths.dedup();
    let _ = writeln!(
        o,
        "\n按设计宽度（有设计细条的用例；“是”= 输入中另有比设计宽度更窄的实测近距）：\n"
    );
    let _ = writeln!(o, "| 设计宽度 | 实测近距 < 设计宽度 | 例数 | 拓扑变化 |");
    let _ = writeln!(o, "|---:|---|---:|---:|");
    for w in widths {
        for narrower in [false, true] {
            let rows: Vec<&Value> = cases
                .iter()
                .filter(|c| {
                    designed(c) == Some(w)
                        && c.get("near_miss_micro")
                            .and_then(Value::as_u64)
                            .is_some_and(|m| m < w * 1_000_000)
                            == narrower
                })
                .collect();
            let _ = writeln!(
                o,
                "| {w} | {} | {} | {} |",
                if narrower { "是" } else { "否" },
                rows.len(),
                changed(&rows)
            );
        }
    }

    let cert = &l.summary.certificates;
    let _ = writeln!(o, "\n### 事后证书（反例集 = 自然 ∪ 注入）\n");
    let _ = writeln!(o, "“捕获”= 证书在反例上返回 false；“误报”= 证书在干净例（非自然反例）上返回 false；核验干净集 = 干净且通过参照 oracle 的例。\n");
    let _ = writeln!(o, "| 候选 | 捕获 / 反例 | 捕获率 | natural | shift_vertex | drop_thin_strip | merge_holes | 干净集误报 | 误报率 | 核验干净集误报 | 误报率 |");
    let _ = writeln!(o, "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    let pct = |n: u64, d: u64| {
        if d == 0 {
            "—".to_string()
        } else {
            format!("{:.2}%", n as f64 * 100.0 / d as f64)
        }
    };
    for name in CERTS {
        let s = &cert[name];
        let bc = |class: &str| {
            let b = &s["by_class"][class];
            format!("{}/{}", num(b, "captured"), num(b, "total"))
        };
        let _ = writeln!(
            o,
            "| {name} | {}/{} | {} | {} | {} | {} | {} | {}/{} | {} | {}/{} | {} |",
            num(s, "captured"),
            num(s, "total"),
            pct(num(s, "captured"), num(s, "total")),
            bc("natural"),
            bc("shift_vertex"),
            bc("drop_thin_strip"),
            bc("merge_holes"),
            num(s, "false_positives"),
            num(s, "clean_cases"),
            pct(num(s, "false_positives"), num(s, "clean_cases")),
            num(s, "verified_clean_false_positives"),
            num(s, "verified_clean_cases"),
            pct(
                num(s, "verified_clean_false_positives"),
                num(s, "verified_clean_cases")
            ),
        );
    }
    let full: Vec<&str> = CERTS
        .into_iter()
        .filter(|n| {
            num(&cert[*n], "total") > 0 && num(&cert[*n], "captured") == num(&cert[*n], "total")
        })
        .collect();
    let _ = writeln!(
        o,
        "\n捕获率 = 100% 的候选：{}；所选证书（其中干净集误报最少者）：{}。",
        if full.is_empty() {
            "无".to_string()
        } else {
            full.join("、")
        },
        cert["selected"].as_str().unwrap_or("无")
    );
    let flagged: Vec<String> = cases
        .iter()
        .filter(|c| !yes(c, "natural"))
        .filter(|c| cert["selected"].as_str().is_some_and(|n| !yes(c, n)))
        .map(|c| {
            format!(
                "{}（拓扑{}，oracle {}）",
                text(c, "case_id"),
                if yes(c, "topology_equal") {
                    "相同"
                } else {
                    "变化"
                },
                if yes(c, "oracle_ok") {
                    "通过"
                } else {
                    "未通过"
                }
            )
        })
        .collect();
    if !flagged.is_empty() {
        let _ = writeln!(o, "\n所选证书在干净集上的误报例：{}。", flagged.join("、"));
    }

    let _ = writeln!(o, "\n### 注入反例\n");
    let _ = writeln!(
        o,
        "从 {} 个“非自然反例、拓扑与参照相同、通过 oracle”的干净例中注入；每类每例最多试 {} 个 seed，只保留注入后不再通过 oracle 的变异（真缺陷）。\n",
        cases
            .iter()
            .filter(|c| !yes(c, "natural") && yes(c, "topology_equal") && yes(c, "oracle_ok"))
            .count(),
        INJECT_ATTEMPTS
    );
    let _ = writeln!(
        o,
        "| 类别 | 行数 | oblique | arc | 违反面积界 | 拓扑与参照不同 | 平均尝试次数 |"
    );
    let _ = writeln!(o, "|---|---:|---:|---:|---:|---:|---:|");
    for class in CLASSES {
        let rows: Vec<&Value> = l.cex.iter().filter(|x| text(x, "class") == class).collect();
        let attempts: u64 = rows.iter().map(|x| num(x, "attempt") + 1).sum();
        let _ = writeln!(
            o,
            "| {class} | {} | {} | {} | {} | {} | {} |",
            rows.len(),
            rows.iter().filter(|x| text(x, "kind") == "oblique").count(),
            rows.iter().filter(|x| text(x, "kind") != "oblique").count(),
            rows.iter().filter(|x| yes(x, "area_exceeds_bound")).count(),
            rows.iter().filter(|x| !yes(x, "topology_equal")).count(),
            if rows.is_empty() {
                "—".to_string()
            } else {
                format!("{:.2}", attempts as f64 / rows.len() as f64)
            },
        );
    }

    let s2 = l.cross.first().map_or(0, |c| num(c, "s"));
    let _ = writeln!(o, "\n### S={s2} 交叉核对（同一 2^20 参照）\n");
    let cross_ratio = l
        .cross
        .iter()
        .filter_map(|c| c.get("ratio_micro").and_then(Value::as_u64))
        .max()
        .unwrap_or(0);
    let _ = writeln!(
        o,
        "{} 例：自然反例 {} 个，拓扑变化 {} 个，max |ΔA|/bound = {}，max D_obs = {} 单位（S={s2} 网格单位，折合 S=1 网格 {} 单位），有吸附的例 {} 个，D_e 分布 {}。",
        l.cross.len(),
        l.cross.iter().filter(|c| yes(c, "natural")).count(),
        l.cross.iter().filter(|c| !yes(c, "topology_equal")).count(),
        micro_str(cross_ratio),
        micro_str(l.cross.iter().map(|c| num(c, "d_obs_micro")).max().unwrap_or(0)),
        micro_str(l.cross.iter().map(|c| num(c, "d_obs_micro")).max().unwrap_or(0) / s2.max(1)),
        l.cross.iter().filter(|c| num(c, "snapped_events") > 0).count(),
        {
            let mut d: BTreeMap<u64, usize> = BTreeMap::new();
            for c in &l.cross {
                *d.entry(num(c, "d_obs_units")).or_default() += 1;
            }
            d.iter().map(|(k, v)| format!("D_e={k}: {v}")).collect::<Vec<_>>().join("，")
        }
    );
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: i64, y: i64, d: i64) -> IntContour<i64> {
        vec![
            IntPoint::new(x, y),
            IntPoint::new(x + d, y),
            IntPoint::new(x + d, y + d),
            IntPoint::new(x, y + d),
        ]
    }

    /// Task unit test: the union of integer squares scaled by 2^20 has
    /// exactly 2^40 times the area, and the rationals agree.
    #[test]
    fn reference_scaling_is_exact() {
        let subject = vec![square(0, 0, 10), square(5, 3, 10), square(-7, 12, 4)];
        let (t, _) = boolean(&subject, &[], OverlayRule::Union);
        let (r, _) = boolean(&scaled(&subject, REF_SCALE), &[], OverlayRule::Union);
        let (a2t, a2r) = (canon::area_i128(&t).unwrap(), canon::area_i128(&r).unwrap());
        assert_eq!(a2r, a2t << 40);
        let (nt, nr, den) = area_rationals(a2t, a2r, 1);
        assert_eq!((nt, den), (nr, 1 << 41));
        assert_eq!(canon::counts(&t), canon::counts(&r));
    }

    /// Task unit test: dA is compared as an exact rational against the bound.
    #[test]
    fn delta_area_is_a_rational_comparison() {
        let (t, r, den) = area_rationals(7, (7 << 40) + 1, 1);
        assert_eq!((t - r, den), (-1, 1 << 41));
        assert!(!exceeds_bound(-1, 1));
        assert!(exceeds_bound(-1, 0));
        assert!(!exceeds_bound(0, 0));
        assert!(!exceeds_bound(1 << 41, 1));
        assert!(exceeds_bound((1 << 41) + 1, 1));
        assert!(exceeds_bound(-((1 << 41) + 1), 1));
        assert_eq!(ratio_micro(1 << 40, 1), Some(500_000));
        assert_eq!(ratio_micro(1, 0), None);
        assert_eq!(ratio_micro(0, 0), Some(0));
        // S = 1024: area2 3 at S = 1024 equals area2 3 * 2^20 at 2^20.
        let (t, r, den) = area_rationals(3, 3 << 20, 1024);
        assert_eq!(t, r);
        assert_eq!(den, 1i128 << 61);
    }

    const DECISION: &str = "# S-A\n\n## Concerns\n\nSCALE_S=7\n\n## Decision\n\nBUDGET_MS=5000\nD3_ENGINE=i64\nSCALE_S=1\nE6=adopted\nEPSILON_NM=100\nTRIG_RECOMMENDATION=q62_table\n";

    #[test]
    fn sa_gate_reads_the_decision_section_and_stops_on_flips() {
        let ok = SaParams {
            scale_s: 1,
            epsilon_nm: 100,
            trig: Trig::Q62Table,
        };
        assert_eq!(sa_gate(DECISION), Ok(ok));
        assert_eq!(
            sa_gate(&DECISION.replace("E6=adopted", "E6=flipped")),
            Err("S-A E6=flipped: plan --revise required".to_string())
        );
        assert_eq!(
            sa_gate(&DECISION.replace("D3_ENGINE=i64", "D3_ENGINE=reevaluate")),
            Err("S-A D3_ENGINE=reevaluate: plan --revise required".to_string())
        );
        for key in [
            "SCALE_S=1\n",
            "EPSILON_NM=100\n",
            "E6=adopted\n",
            "D3_ENGINE=i64\n",
        ] {
            let e = sa_gate(&DECISION.replace(key, "")).unwrap_err();
            assert!(
                e.contains("lacks") && e.contains(key.split('=').next().unwrap()),
                "{e}"
            );
        }
        assert!(sa_gate(&DECISION.replace("SCALE_S=1\n", "SCALE_S=3\n")).is_err());
        let real = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/spikes/S-A.md"
        ))
        .expect("docs/spikes/S-A.md");
        assert!(sa_gate(&real).is_ok());
    }

    #[test]
    fn decision_rules() {
        assert_eq!(
            area_bound_kind(&[("C1", 5, 9, 0), ("C2", 9, 9, 40), ("C3", 9, 9, 3)]),
            ("certified", Some("C3".to_string()))
        );
        assert_eq!(
            area_bound_kind(&[("C1", 5, 9, 0), ("C2", 8, 9, 0)]),
            ("empirical", None)
        );
        assert_eq!(area_bound_kind(&[("C1", 0, 0, 0)]), ("empirical", None));
        assert_eq!(uncertain_factor(&[]), 2);
        assert_eq!(uncertain_factor(&[(1_500_000, 1), (2_000_000, 1)]), 2);
        assert_eq!(uncertain_factor(&[(2_000_001, 1)]), 3);
        assert_eq!(uncertain_factor(&[(5_000_000, 2)]), 3);
    }

    #[test]
    fn par_map_keeps_order() {
        let items: Vec<usize> = (0..257).collect();
        let out = par_map(&items, 7, |i, x| i * 1000 + x);
        assert_eq!(out, items.iter().map(|&x| x * 1001).collect::<Vec<_>>());
    }

    #[test]
    fn corpus_sizes_and_arc_circles_match_e6() {
        assert_eq!(oblique_specs(3).len(), 6);
        let arcs = arc_specs(100, Trig::Q62Table);
        assert_eq!(arcs.len(), 192 + 72 + 32 + 12);
        let ids: std::collections::BTreeSet<&str> =
            arcs.iter().map(|s| s.case_id.as_str()).collect();
        assert_eq!(ids.len(), arcs.len());
        let contours = corpus::concentric_arcs(&corpus::ARC_RADII_NM, 100, &Grid(Trig::Q62Table));
        for (i, &r) in corpus::ARC_RADII_NM.iter().enumerate() {
            let e6 = e6::CirclePoly::new(r, 100, Trig::Q62Table);
            let (cx, cy) = corpus::ARC_CENTRE;
            let want: Vec<(i64, i64)> = e6.verts.iter().map(|&(x, y)| (cx + x, cy + y)).collect();
            let got: Vec<(i64, i64)> = contours[i].iter().map(|p| (p.x, p.y)).collect();
            assert_eq!(got, want, "r = {r}");
        }
    }

    #[cfg(feature = "instrument")]
    #[test]
    fn evaluation_is_deterministic() {
        let specs = oblique_specs(2);
        for (i, spec) in specs.iter().enumerate() {
            let (a, b) = (evaluate(i, spec, 1), evaluate(i, spec, 1));
            assert_eq!(a.case, b.case);
            assert_eq!(a.counterexamples, b.counterexamples);
            assert_eq!(a.case["a_den"], json!((1i128 << 41).to_string()));
            let d = a.case["d_obs_units"].as_u64().unwrap();
            assert_eq!(
                d,
                a.case["d_obs_micro"].as_u64().unwrap().div_ceil(1_000_000)
            );
        }
    }
}
