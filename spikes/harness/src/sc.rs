//! S-C spike (TASK-003): behaviour of the S-A engine configuration (i64,
//! explicit Solver, Precision::HIGH) on coordinates at and beyond the
//! documented range and on degenerate Gerber-like input, convergence of
//! Precision::ABSOLUTE on adversarial input, overflow-checks as a second line
//! of defence, and whether hangs need isolation.
//!
//! - `sc --out <dir> [--jobs N] [--timeout-s 10] [--probes a,b] [--builds ..]`
//!   builds three variants with `--features instrument` (debug, release,
//!   release-oc) and runs every probe x entry (union, difference, simplify) x
//!   strategy (auto, tree, frag) x build x variant (subprocess, catch_unwind)
//!   under Precision::HIGH, each in a fresh child process (`sc --child
//!   <case.json>`; no result within 10 s = hang; the child is only killed at
//!   the 120 s cap, so that the repair rounds of slow runs are still
//!   recorded), plus a release-only scan of larger ABSOLUTE-probe sizes under
//!   HIGH and ABSOLUTE (Union, Strategy::Auto). Writes cases.jsonl,
//!   absolute.jsonl (one line per Precision::ABSOLUTE run of the adversarial
//!   probes and of S-D obl-0312), sd-evidence.jsonl (obl-0312 under HIGH),
//!   references.jsonl (the 2^20 references) and env.json. When an in-range
//!   probe is not correct, BoundMax / BoundMin are rerun at |x| <= 2^e for
//!   e = 61, 60, ... until they are.
//! - `sc --timing-only --out <dir> [--runs 30] [--runs-1e6 10]` times the S-A
//!   corpora (7 families x 1e4 / 1e5 / 1e6 edges, e6_union_difference, S-A
//!   SCALE_S and EPSILON_NM) with this binary's build through `run-once` and
//!   writes `<dir>/sc-timing-<build>-<family>-<scale>.json`.
//! - `sc-decide --results <dir> [--sa-report <S-A.md>] [--measurements |
//!   --precheck-list]` prints the four Decision lines (or the report tables /
//!   the mandatory precheck list). Classification comes from cases.jsonl,
//!   absolute.jsonl and sd-evidence.jsonl, timing only from `<dir>/ci/`.
//!
//! All commands first read the S-A `## Decision` section (PC-010).
//!
//! Oracles: range probes carry their exact results (hash_sorted must match);
//! degenerate probes are exact geometry, so the output x 2^20 must equal the
//! output of the input x 2^20 (release build) and the doubled area must equal
//! the analytic one; inexact input (ABSOLUTE probes, obl-0312) uses the S-D
//! error model |dA| <= sum ceil(|e|) * D_e against the 2^20 reference, and
//! the shape / hole counts must match unless the narrowest designed feature
//! is at most UNCERTAIN_D_FACTOR * max(D_e, 1).

use crate::canon;
use crate::engine;
use crate::runner::{self, Status};
use crate::sa::{Case as SaCase, Sample};
use crate::sb::{self, Builder, SaDecision};
use crate::sd;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{IntOverlayOptions, Overlay};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::{Precision, Solver, Strategy};
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use serde::{Deserialize, Serialize};
use spike_corpus::sa::Family;
use spike_corpus::sc::{self as corpus, Probe, ProbeFamily, ProbeInput, LEGAL_EXP};
use spike_corpus::sd as sd_corpus;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// `writeln!` into a `String`, which cannot fail.
macro_rules! out {
    ($w:expr, $($arg:tt)*) => {
        writeln!($w, $($arg)*).expect("writing to a String cannot fail")
    };
}

/// No result within this many seconds = hang.
pub const TIMEOUT_S: u64 = 10;
/// Children are killed after this many seconds (K of slower runs is kept).
pub const CAP_S: u64 = 120;
pub const BUILDS: [&str; 3] = ["debug", "release", "release-oc"];
pub const ENTRIES: [&str; 3] = ["union", "difference", "simplify"];
pub const STRATEGIES: [&str; 3] = ["auto", "tree", "frag"];
pub const VARIANTS: [&str; 2] = ["subprocess", "catch_unwind"];
pub const OUTCOMES: [&str; 5] = [
    "correct",
    "silent_error",
    "debug_panic",
    "release_panic",
    "hang",
];
/// Rule 4: Precision::ABSOLUTE is disabled above this many repair rounds.
pub const K_LIMIT: i64 = 64;
/// S-D `## Decision` UNCERTAIN_D_FACTOR: features no wider than this many
/// D_e may change topology (D5-4 uncertain rule).
const UNCERTAIN_D_FACTOR: i64 = 2;
/// Detail note of a topology difference the uncertain rule accepts.
const WAIVED: &str = " (waived: narrow feature)";
const REF_SCALE: i64 = 1 << sd::REF_SHIFT;
/// Smallest bound exponent tried when tightening (the corner templates need
/// 2^e >= 2 * 2^40).
pub const MIN_BOUND_EXP: u32 = 42;
/// S-D group whose Union and Difference needed K = 2 under HIGH (S-D Concerns 8).
const SD_GROUP: usize = 312;
pub const SD_PROBE: &str = "sd:obl-0312";
pub const TIMING_SCALES: [usize; 3] = [10_000, 100_000, 1_000_000];
const TIMING_RUNS: usize = 30;
const TIMING_RUNS_1E6: usize = 10;
const TIMING_TIMEOUT_S: u64 = 900;
const TIMING_OP: &str = "e6_union_difference";
/// The rules, verbatim from the task (findings.json#spike_scope.S-C and
/// perspectives.json#spike_scope.S-C).
const RULES: [&str; 5] = [
    "预检判为合法却得到非正确结果 → 收紧预检边界",
    "静默错误或 panic 用例进入强制预检清单",
    "出现挂起 → 单独立项做挂起隔离",
    "ABSOLUTE 出现挂起或 K > 64 → 禁用 ABSOLUTE",
    "overflow-checks 在合法语料零误报且开销在预算内 → 作为第二道防线",
];
const USAGE_RUN: &str = "usage: spike-harness sc --out <dir> [--jobs N] [--timeout-s 10] \
[--cap-s 120] [--probes a,b] [--builds debug,release,release-oc] [--sa-report <S-A.md>]\n       \
spike-harness sc --timing-only --out <dir> [--runs 30] [--runs-1e6 10] [--families a,b] \
[--scales 10000,100000,1000000]";
const USAGE_DECIDE: &str = "usage: spike-harness sc-decide --results <dir> \
[--sa-report <S-A.md>] [--measurements | --precheck-list]";

// ------------------------------------------------------------- child side

/// One child run, written to a file for `sc --child`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildCase {
    /// `Probe::name()` or SD_PROBE.
    pub probe: String,
    pub entry: String,
    pub strategy: String,
    /// "high" or "absolute".
    pub precision: String,
    pub variant: String,
    /// Bound exponent of the range probes (LEGAL_EXP otherwise).
    pub bound_exp: u32,
    /// Size of the ABSOLUTE probes (0 otherwise).
    pub size: usize,
    /// Coordinate factor: SCALE_S, or SCALE_S * 2^20 for a reference.
    pub scale: i64,
}

/// Repair-round counters of one run (instrumented builds).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rounds {
    /// Largest number of split-loop iterations after the first in one call
    /// (same definition as S-A / S-D).
    pub repair_rounds: u32,
    pub rounds_per_call: Vec<u32>,
    pub marks_per_round: Vec<u32>,
    /// Cumulative D_obs (sum of the per-round maxima), units x 1e6, ceil.
    pub d_micro: u64,
    pub rounded: u64,
    pub snapped: u64,
}

/// `RESULT` line of one child.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildResult {
    pub build: String,
    pub overflow_checks: bool,
    pub elapsed_us: u64,
    /// catch_unwind variant: message of the caught panic.
    pub panic: Option<String>,
    pub shapes: usize,
    pub holes: usize,
    pub vertices: usize,
    /// Twice the signed area (i128 as a string); None on i128 overflow.
    pub area2: Option<String>,
    pub hash_sorted: String,
    /// hash_sorted of the output with every coordinate x 2^20 (None when
    /// that overflows i64).
    pub hash_x2p20: Option<String>,
    /// Sum over output edges of ceil(|e|) (u128 as a string).
    pub edge_ceil_sum: Option<String>,
    pub rounds: Option<Rounds>,
}

struct Geometry {
    subject: Vec<IntContour<i64>>,
    clip: Vec<IntContour<i64>>,
}

pub fn probe_input(p: Probe, bound_exp: u32, size: usize, scale: i64) -> ProbeInput {
    match p.family() {
        ProbeFamily::Range => corpus::build_range(p, bound_exp),
        ProbeFamily::Degenerate => corpus::build(p, scale),
        ProbeFamily::Absolute => corpus::build_sized(p, scale, size),
    }
}

fn scaled(cs: &[IntContour<i64>], k: i64) -> Result<Vec<IntContour<i64>>, String> {
    cs.iter()
        .map(|c| {
            c.iter()
                .map(|p| match (p.x.checked_mul(k), p.y.checked_mul(k)) {
                    (Some(x), Some(y)) => Ok(IntPoint::new(x, y)),
                    _ => Err(format!("coordinate x {k} overflows i64")),
                })
                .collect()
        })
        .collect()
}

fn sd_geometry(scale: i64) -> Result<Geometry, String> {
    let (seed, gap, strip) = sd_corpus::group_params(SD_GROUP);
    let all = sd_corpus::random_oblique(seed, gap, strip);
    let (s, c) = all.split_at(sd_corpus::SUBJECT_CONTOURS);
    Ok(Geometry {
        subject: scaled(s, scale)?,
        clip: scaled(c, scale)?,
    })
}

/// Designed narrowest feature of obl-0312 (S-D: min(t, g) for g > 0, else t).
fn sd_min_feature(scale: i64) -> i64 {
    let (_, gap, strip) = sd_corpus::group_params(SD_GROUP);
    (if gap > 0 { strip.min(gap) } else { strip }) * scale
}

fn geometry(case: &ChildCase) -> Result<Geometry, String> {
    if case.probe == SD_PROBE {
        return sd_geometry(case.scale);
    }
    let p = Probe::from_name(&case.probe).ok_or(format!("unknown probe {}", case.probe))?;
    let q = probe_input(p, case.bound_exp, case.size, case.scale);
    Ok(Geometry {
        subject: q.subject,
        clip: q.clip,
    })
}

fn solver(strategy: &str, precision: &str) -> Result<Solver, String> {
    let strategy = match strategy {
        "auto" => Strategy::Auto,
        "list" => Strategy::List,
        "tree" => Strategy::Tree,
        "frag" => Strategy::Frag,
        s => return Err(format!("unknown strategy {s}")),
    };
    let precision = match precision {
        "high" => Precision::HIGH,
        "absolute" => Precision::ABSOLUTE,
        p => return Err(format!("unknown precision {p}")),
    };
    Ok(Solver {
        strategy,
        precision,
        multithreading: None,
    })
}

/// The three entries: overlay Union / Difference (NonZero) and the explicit
/// Solver simplify path of the subject.
fn run_entry(entry: &str, g: &Geometry, solver: Solver) -> IntShapes<i64> {
    match entry {
        "union" => engine::boolean(&g.subject, &g.clip, OverlayRule::Union, solver),
        "difference" => engine::boolean(&g.subject, &g.clip, OverlayRule::Difference, solver),
        _ => {
            let capacity = g.subject.iter().map(Vec::len).sum();
            Overlay::<i64>::new_custom(capacity, IntOverlayOptions::default(), solver)
                .simplify_source(g.subject.as_slice(), FillRule::NonZero)
        }
    }
}

#[cfg(feature = "instrument")]
fn counters_reset() {
    i_overlay::spike_counters::reset();
}

#[cfg(not(feature = "instrument"))]
fn counters_reset() {}

#[cfg(feature = "instrument")]
fn counters_take() -> Option<Rounds> {
    let c = i_overlay::spike_counters::take();
    Some(Rounds {
        repair_rounds: c
            .rounds_per_call
            .iter()
            .map(|n| n.saturating_sub(1))
            .max()
            .unwrap_or(0),
        d_micro: c
            .round_d_obs_sq
            .iter()
            .map(|&(n, d)| ceil_micro(n, d))
            .fold(0, u64::saturating_add),
        rounds_per_call: c.rounds_per_call,
        marks_per_round: c.marks_per_round,
        rounded: c.rounded_events,
        snapped: c.snapped_events,
    })
}

#[cfg(not(feature = "instrument"))]
fn counters_take() -> Option<Rounds> {
    None
}

/// ceil(sqrt(num / den) * 1e6); 0 when `den == 0` (no event). Same as the
/// S-A / S-D helper (private there).
#[cfg(any(test, feature = "instrument"))]
fn ceil_micro(num: u128, den: u128) -> u64 {
    if den == 0 {
        return 0;
    }
    let q = num / den;
    if q >= 1 << 80 {
        return u64::MAX;
    }
    let target = crate::trig::mul_wide(num, 1_000_000_000_000);
    let (mut lo, mut hi) = (0u128, (q.isqrt() + 1) * 1_000_000);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if crate::trig::mul_wide(mid * mid, den) >= target {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo as u64
}

/// hash_sorted of `out` with every coordinate x k; None on i64 overflow.
fn scaled_hash(out: &IntShapes<i64>, k: i64) -> Option<String> {
    let mut s: IntShapes<i64> = Vec::with_capacity(out.len());
    for shape in out {
        let mut sh = Vec::with_capacity(shape.len());
        for c in shape {
            let mut cc = Vec::with_capacity(c.len());
            for p in c {
                cc.push(IntPoint::new(p.x.checked_mul(k)?, p.y.checked_mul(k)?));
            }
            sh.push(cc);
        }
        s.push(sh);
    }
    Some(canon::hex(&canon::hash_sorted(&s)))
}

/// Sum over output edges (closing edges included) of ceil(|e|); None on
/// u128 overflow.
pub fn edge_ceil_sum(out: &IntShapes<i64>) -> Option<u128> {
    let mut total: u128 = 0;
    for c in out.iter().flatten() {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let dx = (b.x as i128 - a.x as i128).unsigned_abs();
            let dy = (b.y as i128 - a.y as i128).unsigned_abs();
            let l2 = dx.checked_mul(dx)?.checked_add(dy.checked_mul(dy)?)?;
            let r = l2.isqrt();
            total = total.checked_add(if r * r == l2 { r } else { r + 1 })?;
        }
    }
    Some(total)
}

fn payload_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".into())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))
        .and_then(|t| serde_json::from_str(&t).map_err(|e| format!("{}: {e}", path.display())))
}

fn child(path: &str) -> ExitCode {
    let prepared = read_json::<ChildCase>(Path::new(path)).and_then(|case| {
        if !ENTRIES.contains(&case.entry.as_str()) {
            return Err(format!("unknown entry {}", case.entry));
        }
        if !VARIANTS.contains(&case.variant.as_str()) {
            return Err(format!("unknown variant {}", case.variant));
        }
        let s = solver(&case.strategy, &case.precision)?;
        let g = geometry(&case)?;
        Ok((case, s, g))
    });
    let (case, solver, g) = match prepared {
        Ok(v) => v,
        Err(e) => {
            eprintln!("sc --child {path}: {e}");
            return ExitCode::from(2);
        }
    };
    // The first stdout line of a panic: where and what (the parent records it).
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        println!("PANIC {at}: {}", payload_text(info.payload()));
    }));
    counters_reset();
    let t0 = Instant::now();
    let out = if case.variant == "catch_unwind" {
        std::panic::catch_unwind(AssertUnwindSafe(|| run_entry(&case.entry, &g, solver)))
            .map_err(|p| payload_text(p.as_ref()))
    } else {
        Ok(run_entry(&case.entry, &g, solver))
    };
    let elapsed_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
    let rounds = counters_take();
    let mut r = ChildResult {
        build: sb::build_name(sb::this_profile()).to_string(),
        overflow_checks: sb::overflow_checks_enabled(),
        elapsed_us,
        rounds,
        ..ChildResult::default()
    };
    match out {
        Ok(o) => {
            (r.shapes, r.holes) = canon::counts(&o);
            r.vertices = o.iter().flatten().map(Vec::len).sum();
            r.area2 = canon::area_i128(&o).map(|a| a.to_string());
            r.hash_sorted = canon::hex(&canon::hash_sorted(&o));
            r.hash_x2p20 = scaled_hash(&o, REF_SCALE);
            r.edge_ceil_sum = edge_ceil_sum(&o).map(|v| v.to_string());
        }
        Err(msg) => r.panic = Some(msg),
    }
    println!(
        "RESULT {}",
        serde_json::to_string(&r).expect("serialize result")
    );
    ExitCode::SUCCESS
}

// ------------------------------------------------------------ parent side

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Correct,
    SilentError,
    DebugPanic,
    ReleasePanic,
    Hang,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        OUTCOMES[self as usize]
    }

    fn panic_in(build: &str) -> Outcome {
        if build == "debug" {
            Outcome::DebugPanic
        } else {
            Outcome::ReleasePanic
        }
    }
}

/// One line of cases.jsonl / absolute.jsonl / sd-evidence.jsonl.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub probe: String,
    /// range | degenerate | absolute | sd
    pub family: String,
    pub entry: String,
    pub strategy: String,
    pub precision: String,
    pub build: String,
    pub variant: String,
    /// matrix | sweep | scan | sd | tighten
    pub stage: String,
    pub outcome: String,
    /// Largest repair-round count of one split call; -1 when unknown (killed
    /// at the cap, or a panic that ended the child before the counters were
    /// read).
    pub repair_rounds: i64,
    /// Engine time reported by the child; wall time when it reported none.
    pub elapsed_ms: f64,
    pub wall_ms: u64,
    pub size: usize,
    pub bound_exp: u32,
    /// All coordinates inside the precheck bound of `bound_exp`.
    pub in_bound: bool,
    pub coord_min: Option<i64>,
    pub coord_max: Option<i64>,
    /// exact | x2p20+area | area | bound | none
    pub oracle: String,
    /// exited:<code> | signaled | timed_out
    pub status: String,
    /// catch_unwind variant: the panic was caught in-process.
    pub caught: bool,
    pub detail: String,
    pub shapes: Option<usize>,
    pub holes: Option<usize>,
    pub hash_sorted: Option<String>,
    pub d_micro: Option<u64>,
    pub rounds_per_call: Vec<u32>,
    pub marks_per_round: Vec<u32>,
    pub runner: String,
}

/// One line of references.jsonl: input x 2^20, release build, HIGH, auto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefRow {
    pub probe: String,
    pub entry: String,
    pub size: usize,
    pub scale: i64,
    pub status: String,
    pub shapes: Option<usize>,
    pub holes: Option<usize>,
    pub area2: Option<String>,
    pub hash_sorted: Option<String>,
    pub repair_rounds: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Case,
    Absolute,
    Sd,
    Reference,
}

#[derive(Debug, Clone)]
struct Job {
    kind: Kind,
    stage: &'static str,
    build: String,
    case: ChildCase,
}

#[derive(Debug, Clone)]
struct Run {
    status: Status,
    wall_ms: u128,
    result: Option<ChildResult>,
    panic_line: Option<String>,
}

fn status_text(s: Status) -> String {
    match s {
        Status::Exited(c) => format!("exited:{c}"),
        Status::Signaled => "signaled".into(),
        Status::TimedOut => "timed_out".into(),
    }
}

fn run_case(exe: &Path, case: &ChildCase, path: &Path, timeout: Duration) -> Result<Run, String> {
    let text = serde_json::to_string(case).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    let args = [
        exe.display().to_string(),
        "sc".to_string(),
        "--child".to_string(),
        path.display().to_string(),
    ];
    let o = runner::run_subprocess(&args, &[], timeout);
    let line = |tag: &str| {
        o.stdout
            .lines()
            .find_map(|l| l.strip_prefix(tag))
            .map(str::to_string)
    };
    let result = line("RESULT ").and_then(|j| serde_json::from_str::<ChildResult>(&j).ok());
    Ok(Run {
        status: o.status,
        wall_ms: o.wall_ms,
        result,
        panic_line: line("PANIC "),
    })
}

/// Runs `jobs` on `n` threads (results keep the job order); `tag` names the
/// case files of this batch.
fn execute(
    jobs: &[Job],
    exes: &BTreeMap<String, PathBuf>,
    dir: &Path,
    tag: &str,
    n: usize,
    cap: Duration,
) -> Vec<Result<Run, String>> {
    let indexed: Vec<(usize, &Job)> = jobs.iter().enumerate().collect();
    let done = std::sync::atomic::AtomicUsize::new(0);
    sb::par_runs(&indexed, n, |(i, job)| {
        let exe = exes
            .get(&job.build)
            .ok_or(format!("no binary for build {}", job.build))?;
        let r = run_case(exe, &job.case, &dir.join(format!("{tag}-{i:05}.json")), cap);
        let k = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if k.is_multiple_of(200) || k == jobs.len() {
            eprintln!("sc: {tag} {k}/{}", jobs.len());
        }
        r
    })
}

/// What a finished run is compared with.
#[derive(Debug, Clone)]
pub enum Oracle {
    /// Exact expected output (range probes): its hash_sorted.
    Exact(String),
    /// Exact geometry: analytic doubled area and, when the reference ran,
    /// the reference hash that the output x 2^20 must reproduce.
    Scaled {
        area2: i128,
        ref_hash: Option<String>,
    },
    /// Inexact input: S-D error model against the 2^20 reference.
    Bound {
        reference: RefOut,
        min_feature: Option<i64>,
        scale: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefOut {
    pub area2: i128,
    pub shapes: usize,
    pub holes: usize,
    pub hash_sorted: String,
}

/// (outcome, oracle name, detail) of a run that finished normally.
pub fn judge(oracle: &Oracle, r: &ChildResult) -> (Outcome, &'static str, String) {
    let area = r.area2.as_deref().and_then(|a| a.parse::<i128>().ok());
    match oracle {
        Oracle::Exact(h) => {
            if *h == r.hash_sorted {
                (Outcome::Correct, "exact", String::new())
            } else {
                let d = format!(
                    "output differs from the exact result ({} shapes, {} holes, {} vertices)",
                    r.shapes, r.holes, r.vertices
                );
                (Outcome::SilentError, "exact", d)
            }
        }
        Oracle::Scaled { area2, ref_hash } => {
            let name = if ref_hash.is_some() {
                "x2p20+area"
            } else {
                "area"
            };
            let mut why = Vec::new();
            if area != Some(*area2) {
                why.push(format!("area2 {:?} != analytic {area2}", r.area2));
            }
            if let Some(h) = ref_hash {
                if r.hash_x2p20.as_deref() != Some(h.as_str()) {
                    why.push("output x 2^20 != output of the input x 2^20".to_string());
                }
            }
            if why.is_empty() {
                (Outcome::Correct, name, String::new())
            } else {
                (Outcome::SilentError, name, why.join("; "))
            }
        }
        Oracle::Bound {
            reference,
            min_feature,
            scale,
        } => {
            let Some(a2) = area else {
                return (Outcome::SilentError, "bound", "area overflows i128".into());
            };
            let d_e = r
                .rounds
                .as_ref()
                .map_or(0, |k| k.d_micro.div_ceil(1_000_000)) as i64;
            let edges = r
                .edge_ceil_sum
                .as_deref()
                .and_then(|s| s.parse::<u128>().ok())
                .unwrap_or(u128::MAX);
            let (a_t, a_r, _) = sd::area_rationals(a2, reference.area2, *scale);
            let bound = edges.saturating_mul(d_e as u128);
            let area_ok = !sd::exceeds_bound(a_t - a_r, bound);
            let topo_same = (r.shapes, r.holes) == (reference.shapes, reference.holes);
            let waived = min_feature.is_some_and(|w| w <= UNCERTAIN_D_FACTOR * d_e.max(1));
            let mut why = Vec::new();
            if !area_ok {
                why.push(format!("|dA| beyond sum ceil(|e|) * D_e (D_e = {d_e})"));
            }
            if !topo_same {
                why.push(format!(
                    "topology {}/{} vs reference {}/{}{}",
                    r.shapes,
                    r.holes,
                    reference.shapes,
                    reference.holes,
                    if waived { WAIVED } else { "" }
                ));
            }
            let ok = area_ok && (topo_same || waived);
            let outcome = if ok {
                Outcome::Correct
            } else {
                Outcome::SilentError
            };
            (outcome, "bound", why.join("; "))
        }
    }
}

/// Outcome of a run: Ok(Some) from the status alone, Ok(None) when the
/// output has to be judged, Err for a harness failure. A run without a
/// result within `timeout` is a hang, even when it finished before the cap.
fn status_outcome(build: &str, run: &Run, timeout: Duration) -> Result<Option<Outcome>, String> {
    if run.wall_ms > timeout.as_millis() && run.status != Status::Exited(2) {
        return Ok(Some(Outcome::Hang));
    }
    match (run.status, &run.result) {
        (Status::TimedOut, _) => Ok(Some(Outcome::Hang)),
        (Status::Exited(0), Some(r)) if r.panic.is_some() => Ok(Some(Outcome::panic_in(build))),
        (Status::Exited(0), Some(_)) => Ok(None),
        (Status::Exited(101) | Status::Signaled, _) => Ok(Some(Outcome::panic_in(build))),
        (s, _) => Err(format!("child failed: {}", status_text(s))),
    }
}

fn family_name(probe: &str) -> &'static str {
    match Probe::from_name(probe).map(Probe::family) {
        Some(ProbeFamily::Range) => "range",
        Some(ProbeFamily::Degenerate) => "degenerate",
        Some(ProbeFamily::Absolute) => "absolute",
        None => "sd",
    }
}

fn entry_index(entry: &str) -> usize {
    ENTRIES
        .iter()
        .position(|e| *e == entry)
        .expect("known entry")
}

/// Reference outputs by (probe, entry, size).
type Refs = BTreeMap<(String, String, usize), RefOut>;

/// Coordinate range, "inside the precheck bound" and the oracle of a job.
type Judged = (Option<(i64, i64)>, bool, Oracle);

fn oracle_for(job: &Job, refs: &Refs, s: i64) -> Result<Judged, String> {
    let c = &job.case;
    let key = (c.probe.clone(), c.entry.clone(), c.size);
    let reference = || {
        refs.get(&key).cloned().ok_or(format!(
            "no reference for {} {} size {}",
            c.probe, c.entry, c.size
        ))
    };
    if c.probe == SD_PROBE {
        let g = sd_geometry(c.scale)?;
        let range = coord_range(g.subject.iter().chain(&g.clip));
        let oracle = Oracle::Bound {
            reference: reference()?,
            min_feature: Some(sd_min_feature(s)),
            scale: s,
        };
        return Ok((range, true, oracle));
    }
    let p = Probe::from_name(&c.probe).ok_or(format!("unknown probe {}", c.probe))?;
    let q = probe_input(p, c.bound_exp, c.size, c.scale);
    let oracle = match p.family() {
        ProbeFamily::Range => {
            let e = q
                .expected
                .as_ref()
                .expect("range probes carry their results");
            let shapes = [&e.union, &e.difference, &e.simplify][entry_index(&c.entry)];
            Oracle::Exact(canon::hex(&canon::hash_sorted(shapes)))
        }
        ProbeFamily::Degenerate => Oracle::Scaled {
            area2: q.expected_area2.expect("degenerate probes carry areas")[entry_index(&c.entry)],
            ref_hash: refs.get(&key).map(|r| r.hash_sorted.clone()),
        },
        ProbeFamily::Absolute => Oracle::Bound {
            reference: reference()?,
            min_feature: q.min_feature,
            scale: s,
        },
    };
    Ok((q.coord_range(), q.in_bound(c.bound_exp), oracle))
}

fn coord_range<'a>(cs: impl Iterator<Item = &'a IntContour<i64>>) -> Option<(i64, i64)> {
    cs.flatten()
        .map(|p| (p.x.min(p.y), p.x.max(p.y)))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

fn make_row(
    job: &Job,
    run: &Run,
    refs: &Refs,
    s: i64,
    runner: &str,
    timeout: Duration,
) -> Result<Row, String> {
    let (range, in_bound, oracle) = oracle_for(job, refs, s)?;
    let c = &job.case;
    let early = status_outcome(&job.build, run, timeout).map_err(|e| {
        format!(
            "{} {} {} {} {}: {e}",
            c.probe, c.entry, c.strategy, job.build, c.variant
        )
    })?;
    let r = run.result.as_ref();
    let (outcome, oracle_name, detail) = match early {
        Some(o) => {
            let d = match o {
                Outcome::Hang if run.status == Status::TimedOut => {
                    format!("killed at the {} s cap", run.wall_ms / 1000)
                }
                Outcome::Hang => {
                    let then = match r {
                        Some(r) if r.panic.is_some() => {
                            format!("then panicked: {}", r.panic.as_deref().unwrap_or_default())
                        }
                        Some(r) => {
                            let (o, name, why) = judge(&oracle, r);
                            format!(
                                "output {} by the {name} oracle{}",
                                o.name(),
                                if why.is_empty() {
                                    String::new()
                                } else {
                                    format!(" ({why})")
                                }
                            )
                        }
                        None => "no result".into(),
                    };
                    format!(
                        "result after {} ms (> {} s), {then}",
                        run.wall_ms,
                        timeout.as_secs()
                    )
                }
                _ => run
                    .panic_line
                    .clone()
                    .unwrap_or_else(|| format!("abnormal exit ({})", status_text(run.status))),
            };
            (o, "none", d)
        }
        None => judge(&oracle, r.expect("judged runs have a result")),
    };
    let rounds = r.and_then(|r| r.rounds.clone());
    Ok(Row {
        probe: c.probe.clone(),
        family: family_name(&c.probe).into(),
        entry: c.entry.clone(),
        strategy: c.strategy.clone(),
        precision: c.precision.clone(),
        build: job.build.clone(),
        variant: c.variant.clone(),
        stage: job.stage.into(),
        outcome: outcome.name().into(),
        repair_rounds: rounds.as_ref().map_or(-1, |k| i64::from(k.repair_rounds)),
        elapsed_ms: r.map_or(run.wall_ms as f64, |r| r.elapsed_us as f64 / 1000.0),
        wall_ms: run.wall_ms as u64,
        size: c.size,
        bound_exp: c.bound_exp,
        in_bound,
        coord_min: range.map(|r| r.0),
        coord_max: range.map(|r| r.1),
        oracle: oracle_name.into(),
        status: status_text(run.status),
        caught: r.is_some_and(|r| r.panic.is_some()),
        detail,
        shapes: r.filter(|r| r.panic.is_none()).map(|r| r.shapes),
        holes: r.filter(|r| r.panic.is_none()).map(|r| r.holes),
        hash_sorted: r
            .filter(|r| r.panic.is_none())
            .map(|r| r.hash_sorted.clone()),
        d_micro: rounds.as_ref().map(|k| k.d_micro),
        rounds_per_call: rounds
            .as_ref()
            .map(|k| k.rounds_per_call.clone())
            .unwrap_or_default(),
        marks_per_round: rounds.map(|k| k.marks_per_round).unwrap_or_default(),
        runner: runner.into(),
    })
}

fn case(probe: &str, entry: &str, strategy: &str, precision: &str, variant: &str) -> ChildCase {
    ChildCase {
        probe: probe.into(),
        entry: entry.into(),
        strategy: strategy.into(),
        precision: precision.into(),
        variant: variant.into(),
        bound_exp: LEGAL_EXP,
        size: 0,
        scale: 1,
    }
}

struct Plan {
    probes: Vec<Probe>,
    builds: Vec<String>,
    sd: bool,
    s: i64,
}

impl Plan {
    fn job(&self, kind: Kind, stage: &'static str, build: &str, c: ChildCase) -> Job {
        Job {
            kind,
            stage,
            build: build.into(),
            case: ChildCase { scale: self.s, ..c },
        }
    }

    /// Probe x entry x strategy x build x variant under HIGH.
    fn matrix(&self, probes: &[Probe], bound_exp: u32, stage: &'static str) -> Vec<Job> {
        let mut v = Vec::new();
        for &p in probes {
            for entry in ENTRIES {
                for strategy in STRATEGIES {
                    for build in &self.builds {
                        for variant in VARIANTS {
                            let mut c = case(p.name(), entry, strategy, "high", variant);
                            c.bound_exp = bound_exp;
                            c.size = p.default_size();
                            v.push(self.job(Kind::Case, stage, build, c));
                        }
                    }
                }
            }
        }
        v
    }

    /// Precision::ABSOLUTE runs (catch_unwind variant, so that K survives a
    /// panic): the sweep in every build, entry and strategy; the scan in the
    /// release build (Union, auto) with HIGH next to it; obl-0312 under HIGH
    /// and ABSOLUTE.
    fn absolute(&self) -> Vec<Job> {
        let mut v = Vec::new();
        for &p in self
            .probes
            .iter()
            .filter(|p| p.family() == ProbeFamily::Absolute)
        {
            for &size in p.sweep_sizes() {
                for entry in ENTRIES {
                    for strategy in STRATEGIES {
                        for build in &self.builds {
                            let mut c = case(p.name(), entry, strategy, "absolute", "catch_unwind");
                            c.size = size;
                            v.push(self.job(Kind::Absolute, "sweep", build, c));
                        }
                    }
                }
            }
            if self.builds.iter().any(|b| b == "release") {
                for size in p.scan_sizes() {
                    for (kind, precision) in [(Kind::Case, "high"), (Kind::Absolute, "absolute")] {
                        let mut c = case(p.name(), "union", "auto", precision, "catch_unwind");
                        c.size = size;
                        v.push(self.job(kind, "scan", "release", c));
                    }
                }
            }
        }
        if self.sd {
            for entry in ["union", "difference"] {
                for strategy in STRATEGIES {
                    for build in &self.builds {
                        for (kind, precision) in [(Kind::Sd, "high"), (Kind::Absolute, "absolute")]
                        {
                            let c = case(SD_PROBE, entry, strategy, precision, "catch_unwind");
                            v.push(self.job(kind, "sd", build, c));
                        }
                    }
                }
            }
        }
        v
    }

    /// 2^20 references (release, HIGH, auto, subprocess) of the inputs that
    /// are judged against one.
    fn references(&self) -> Vec<Job> {
        let mut v = Vec::new();
        let mut push = |probe: &str, entry: &str, size: usize| {
            let mut c = case(probe, entry, "auto", "high", "subprocess");
            c.size = size;
            let mut job = self.job(Kind::Reference, "reference", "release", c);
            job.case.scale = self.s * REF_SCALE;
            v.push(job);
        };
        for &p in &self.probes {
            match p.family() {
                ProbeFamily::Range => {}
                ProbeFamily::Degenerate => ENTRIES.iter().for_each(|e| push(p.name(), e, 0)),
                ProbeFamily::Absolute => {
                    for &size in p.sweep_sizes() {
                        ENTRIES.iter().for_each(|e| push(p.name(), e, size));
                    }
                    if self.builds.iter().any(|b| b == "release") {
                        p.scan_sizes()
                            .into_iter()
                            .for_each(|size| push(p.name(), "union", size));
                    }
                }
            }
        }
        if self.sd {
            ["union", "difference"]
                .iter()
                .for_each(|e| push(SD_PROBE, e, 0));
        }
        v
    }
}

fn write_jsonl<T: Serialize>(path: &Path, rows: &[T]) -> Result<(), String> {
    let mut text = String::new();
    for r in rows {
        text.push_str(&serde_json::to_string(r).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Vec<T>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", path.display())))
        .collect()
}

pub fn run(args: &[String]) -> ExitCode {
    if let Some(path) = sb::opt(args, "--child") {
        return child(path);
    }
    let sa = match sb::sa_gate(args, "sc") {
        Ok(d) => d,
        Err(code) => return code,
    };
    let r = if sb::flag(args, "--timing-only") {
        run_timing(args, &sa)
    } else {
        run_matrix(args, &sa)
    };
    match r {
        Ok(0) => ExitCode::SUCCESS,
        Ok(n) => {
            eprintln!("sc: {n} failure(s), see above");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("sc: {e}\n{USAGE_RUN}");
            ExitCode::from(2)
        }
    }
}

fn run_matrix(args: &[String], sa: &SaDecision) -> Result<usize, String> {
    let out = PathBuf::from(sb::opt(args, "--out").ok_or("--out is required")?);
    let jobs_n = sb::number(args, "--jobs", (sb::nproc() / 2).max(1))?;
    let timeout = Duration::from_secs(sb::number(args, "--timeout-s", TIMEOUT_S as usize)? as u64);
    let cap = Duration::from_secs(sb::number(args, "--cap-s", CAP_S as usize)? as u64).max(timeout);
    let all: Vec<String> = Probe::ALL
        .iter()
        .map(|p| p.name().to_string())
        .chain([SD_PROBE.to_string()])
        .collect();
    let wanted = sb::list(args, "--probes", all);
    let probes = wanted
        .iter()
        .filter(|w| *w != SD_PROBE)
        .map(|w| Probe::from_name(w).ok_or(format!("unknown probe {w}")))
        .collect::<Result<Vec<_>, _>>()?;
    let builds = sb::list(args, "--builds", sb::strings(&BUILDS));
    if let Some(b) = builds.iter().find(|b| !BUILDS.contains(&b.as_str())) {
        return Err(format!("unknown build {b}"));
    }
    let plan = Plan {
        probes,
        builds,
        sd: wanted.iter().any(|w| w == SD_PROBE),
        s: sa.scale_s,
    };
    let tmp = sb::tmp_dir("sc");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let builder = Builder::new(&tmp.join("bin"))?;
    let mut exes = BTreeMap::new();
    for b in plan.builds.iter().chain(["release".to_string()].iter()) {
        let profile = if b == "debug" { "dev" } else { b.as_str() };
        exes.insert(b.clone(), builder.exe(profile, &["instrument"])?);
    }
    let runner = sb::runner_name();
    let mut failures = Vec::new();

    // references first: the judged runs need them
    let ref_jobs = plan.references();
    let ref_runs = execute(&ref_jobs, &exes, &tmp, "ref", jobs_n, cap);
    let mut refs = BTreeMap::new();
    let mut ref_rows = Vec::new();
    for (job, run) in ref_jobs.iter().zip(ref_runs) {
        let c = &job.case;
        let run = run.unwrap_or_else(|e| {
            failures.push(e.clone());
            Run {
                status: Status::Exited(-1),
                wall_ms: 0,
                result: None,
                panic_line: Some(e),
            }
        });
        let ok = run
            .result
            .as_ref()
            .filter(|r| run.status == Status::Exited(0) && r.panic.is_none());
        if let Some(r) = ok {
            let area2 = r
                .area2
                .as_deref()
                .and_then(|a| a.parse::<i128>().ok())
                .ok_or(format!(
                    "reference {} {}: area overflows i128",
                    c.probe, c.entry
                ))?;
            refs.insert(
                (c.probe.clone(), c.entry.clone(), c.size),
                RefOut {
                    area2,
                    shapes: r.shapes,
                    holes: r.holes,
                    hash_sorted: r.hash_sorted.clone(),
                },
            );
        } else if family_name(&c.probe) != "degenerate" {
            // inexact inputs have no other oracle
            failures.push(format!(
                "reference {} {} size {} failed: {}",
                c.probe,
                c.entry,
                c.size,
                status_text(run.status)
            ));
        }
        ref_rows.push(RefRow {
            probe: c.probe.clone(),
            entry: c.entry.clone(),
            size: c.size,
            scale: c.scale,
            status: status_text(run.status),
            shapes: ok.map(|r| r.shapes),
            holes: ok.map(|r| r.holes),
            area2: ok.and_then(|r| r.area2.clone()),
            hash_sorted: ok.map(|r| r.hash_sorted.clone()),
            repair_rounds: run
                .result
                .as_ref()
                .and_then(|r| r.rounds.as_ref())
                .map_or(-1, |k| i64::from(k.repair_rounds)),
        });
    }

    let mut jobs = plan.matrix(&plan.probes, LEGAL_EXP, "matrix");
    jobs.extend(plan.absolute());
    let mut rows: Vec<(Kind, Row)> = Vec::new();
    let mut collect =
        |jobs: &[Job], runs: Vec<Result<Run, String>>, rows: &mut Vec<(Kind, Row)>| {
            for (job, run) in jobs.iter().zip(runs) {
                match run.and_then(|run| make_row(job, &run, &refs, plan.s, &runner, timeout)) {
                    Ok(row) => rows.push((job.kind, row)),
                    Err(e) => failures.push(e),
                }
            }
        };
    let runs = execute(&jobs, &exes, &tmp, "case", jobs_n, cap);
    collect(&jobs, runs, &mut rows);

    // rule 1: tighten while an in-range range probe is not correct
    let tighten: Vec<Probe> = plan
        .probes
        .iter()
        .copied()
        .filter(|p| matches!(p, Probe::BoundMax | Probe::BoundMin))
        .collect();
    let mut e = LEGAL_EXP;
    while e > MIN_BOUND_EXP && !tighten.is_empty() && !bound_clean(rows.iter().map(|r| &r.1), e) {
        e -= 1;
        eprintln!("sc: in-range probes not correct, retesting at |x| <= 2^{e}");
        let jobs = plan.matrix(&tighten, e, "tighten");
        let runs = execute(&jobs, &exes, &tmp, &format!("bound{e}"), jobs_n, cap);
        collect(&jobs, runs, &mut rows);
    }

    let pick = |k: Kind| -> Vec<&Row> { rows.iter().filter(|r| r.0 == k).map(|r| &r.1).collect() };
    write_jsonl(&out.join("cases.jsonl"), &pick(Kind::Case))?;
    if plan
        .probes
        .iter()
        .any(|p| p.family() == ProbeFamily::Absolute)
        || plan.sd
    {
        write_jsonl(&out.join("absolute.jsonl"), &pick(Kind::Absolute))?;
    }
    if plan.sd {
        write_jsonl(&out.join("sd-evidence.jsonl"), &pick(Kind::Sd))?;
    }
    write_jsonl(&out.join("references.jsonl"), &ref_rows)?;
    let env = serde_json::json!({
        "runner": runner,
        "rustc": sb::rustc_version(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpus": sb::nproc(),
        "jobs": jobs_n,
        "timeout_s": timeout.as_secs(),
        "cap_s": cap.as_secs(),
        "builds": plan.builds,
        "features": ["instrument"],
        "scale_s": sa.scale_s,
        "ref_scale": REF_SCALE,
        "uncertain_d_factor": UNCERTAIN_D_FACTOR,
        "probes": plan.probes.iter().map(|p| p.name()).collect::<Vec<_>>(),
        "sd_probe": plan.sd.then_some(SD_PROBE),
    });
    let env_text = serde_json::to_string_pretty(&env).map_err(|e| e.to_string())? + "\n";
    std::fs::write(out.join("env.json"), env_text).map_err(|e| e.to_string())?;
    for f in &failures {
        eprintln!("sc: {f}");
    }
    eprintln!(
        "sc: {} case rows, {} absolute rows, {} sd rows, {} references -> {}",
        pick(Kind::Case).len(),
        pick(Kind::Absolute).len(),
        pick(Kind::Sd).len(),
        ref_rows.len(),
        out.display()
    );
    if let Err(e) = std::fs::remove_dir_all(&tmp) {
        eprintln!("sc: cannot remove {}: {e}", tmp.display());
    }
    Ok(failures.len())
}

/// No in-bound range row at bound exponent `e`, or all of them correct.
fn bound_clean<'a>(rows: impl Iterator<Item = &'a Row>, e: u32) -> bool {
    rows.filter(|r| r.family == "range" && r.in_bound && r.bound_exp == e)
        .all(|r| r.outcome == "correct")
}

// ----------------------------------------------------------------- timing

/// One `sc-timing-*.json` file: one S-A family x scale with this build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingRecord {
    pub runner: String,
    pub build: String,
    pub overflow_checks: bool,
    pub family: String,
    pub scale: usize,
    pub s: i64,
    pub eps_nm: i64,
    pub op: String,
    pub runs: usize,
    pub samples_ms: Vec<f64>,
    pub p50_ms: Option<f64>,
    pub p50_us: Option<u64>,
    /// Child runs that ended in a panic (exit code 101).
    pub panics: usize,
    pub input_edges: usize,
    pub shapes: usize,
    pub holes: usize,
    pub hash_sorted: String,
    pub rustc: String,
    pub os: String,
    pub arch: String,
    pub cpus: usize,
    pub failures: Vec<String>,
}

fn run_timing(args: &[String], sa: &SaDecision) -> Result<usize, String> {
    if cfg!(feature = "instrument") {
        return Err(
            "--timing-only needs a build without `--features instrument` (S-A timing mode)".into(),
        );
    }
    let out = PathBuf::from(sb::opt(args, "--out").ok_or("--out is required")?);
    let runs = sb::number(args, "--runs", TIMING_RUNS)?;
    let runs_1e6 = sb::number(args, "--runs-1e6", TIMING_RUNS_1E6)?;
    let names = Family::ALL.iter().map(|f| f.name().to_string()).collect();
    let families = sb::list(args, "--families", names)
        .iter()
        .map(|n| {
            Family::ALL
                .into_iter()
                .find(|f| f.name() == n)
                .ok_or(format!("unknown family {n}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let scales = sb::list(
        args,
        "--scales",
        TIMING_SCALES.iter().map(|s| s.to_string()).collect(),
    )
    .iter()
    .map(|s| s.parse::<usize>().map_err(|_| format!("bad scale {s}")))
    .collect::<Result<Vec<_>, _>>()?;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let build = sb::build_name(sb::this_profile()).to_string();
    let tmp = sb::tmp_dir("sc-timing");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let (runner, rustc) = (sb::runner_name(), sb::rustc_version());
    let mut bad = 0;
    for &scale in &scales {
        for f in &families {
            let case = SaCase {
                spike: "sa".into(),
                mode: "timing".into(),
                family: f.name().into(),
                scale,
                s: sa.scale_s,
                eps_nm: sa.epsilon_nm,
                size_eps_nm: sa.epsilon_nm,
                resolution: "nm1".into(),
                op: TIMING_OP.into(),
                seed: f.seed(),
                trig: sb::TRIG.name().into(),
            };
            let path = tmp.join(case.file_name());
            let text = serde_json::to_string(&case).map_err(|e| e.to_string())?;
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            let n = if scale >= 1_000_000 { runs_1e6 } else { runs };
            let args = [
                exe.display().to_string(),
                "run-once".to_string(),
                path.display().to_string(),
            ];
            let (mut samples, mut panics, mut failures) = (Vec::new(), 0, Vec::new());
            for i in 0..n {
                let o = runner::run_subprocess(&args, &[], Duration::from_secs(TIMING_TIMEOUT_S));
                let parsed = o
                    .stdout
                    .lines()
                    .find_map(|l| l.strip_prefix("RESULT "))
                    .and_then(|j| serde_json::from_str::<Sample>(j).ok());
                match (o.status, parsed) {
                    (Status::Exited(0), Some(s)) => samples.push(s),
                    (Status::Exited(101), _) => panics += 1,
                    (st, _) => failures.push(format!("run {i}: {}", status_text(st))),
                }
            }
            let first = samples.first().cloned().unwrap_or_default();
            if samples.iter().any(|s| s.hash_sorted != first.hash_sorted) {
                failures.push("hash_sorted differs between runs".into());
            }
            let mut us: Vec<u64> = samples.iter().map(|s| s.elapsed_us).collect();
            let samples_ms = us.iter().map(|&u| u as f64 / 1000.0).collect();
            us.sort_unstable();
            let p50_us = sb::nearest_rank(&us, 50);
            let rec = TimingRecord {
                runner: runner.clone(),
                build: build.clone(),
                overflow_checks: sb::overflow_checks_enabled(),
                family: f.name().into(),
                scale,
                s: sa.scale_s,
                eps_nm: sa.epsilon_nm,
                op: TIMING_OP.into(),
                runs: samples.len(),
                samples_ms,
                p50_ms: p50_us.map(|u| u as f64 / 1000.0),
                p50_us,
                panics,
                input_edges: first.input_edges,
                shapes: first.shapes,
                holes: first.holes,
                hash_sorted: first.hash_sorted,
                rustc: rustc.clone(),
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                cpus: sb::nproc(),
                failures,
            };
            if rec.panics > 0 || !rec.failures.is_empty() {
                bad += 1;
            }
            eprintln!(
                "sc timing: {build} {} {scale}: p50 {:?} ms, {} runs, {} panics, {} failures",
                rec.family,
                rec.p50_ms,
                rec.runs,
                rec.panics,
                rec.failures.len()
            );
            let file = out.join(format!("sc-timing-{build}-{}-{scale}.json", rec.family));
            let text = serde_json::to_string_pretty(&rec).map_err(|e| e.to_string())? + "\n";
            std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
        }
    }
    if let Err(e) = std::fs::remove_dir_all(&tmp) {
        eprintln!("sc: cannot remove {}: {e}", tmp.display());
    }
    Ok(bad)
}

// ----------------------------------------------------------------- decide

/// Expression of the bound |x|, |y| <= 2^e (2^(N-2)-1 at the documented range).
pub fn bound_expr(e: u32) -> String {
    if e == LEGAL_EXP {
        "2^(N-2)-1".into()
    } else {
        format!("2^(N-{})", corpus::N_BITS - e)
    }
}

/// Largest tested bound exponent at which every in-bound range row is
/// correct, scanning down from the documented range (rule 1).
pub fn precheck_exp(rows: &[Row]) -> Result<u32, String> {
    let tested: BTreeSet<u32> = rows
        .iter()
        .filter(|r| r.family == "range" && r.in_bound)
        .map(|r| r.bound_exp)
        .collect();
    if !tested.contains(&LEGAL_EXP) {
        return Err("no in-range range probe rows at the documented bound".into());
    }
    tested
        .iter()
        .rev()
        .copied()
        .find(|&e| bound_clean(rows.iter(), e))
        .ok_or("no tested bound with all in-range probes correct".into())
}

/// Rule 4 over absolute.jsonl.
pub fn absolute_verdict(rows: &[Row]) -> &'static str {
    let bad = rows
        .iter()
        .any(|r| r.outcome == "hang" || r.repair_rounds > K_LIMIT);
    if bad {
        "disabled"
    } else {
        "allowed"
    }
}

/// Rule 3 over the HIGH rows: a hang in the product configuration
/// (Precision::HIGH, explicit Solver, release build).
pub fn hang_verdict<'a>(rows: impl Iterator<Item = &'a Row>) -> &'static str {
    let mut rows = rows;
    if rows.any(|r| r.precision == "high" && r.build == "release" && r.outcome == "hang") {
        "needed"
    } else {
        "not_needed"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcSummary {
    pub records: usize,
    pub panics: usize,
    pub failures: usize,
    pub max_1e6_p50_ms: u64,
    pub max_1e6_family: String,
}

/// Rule 5 over the CI timing records: release-oc on the reference runner,
/// every S-A family at every scale, no panic, 1e6 p50 (ceil ms) within budget.
pub fn overflow_verdict(
    timing: &[TimingRecord],
    budget_ms: u64,
) -> Result<(&'static str, OcSummary), String> {
    let oc: Vec<&TimingRecord> = timing
        .iter()
        .filter(|t| t.build == "release-oc" && t.runner == sb::REFERENCE_RUNNER)
        .collect();
    let mut missing = Vec::new();
    for f in Family::ALL {
        for scale in TIMING_SCALES {
            if !oc
                .iter()
                .any(|t| t.family == f.name() && t.scale == scale && t.runs > 0)
            {
                missing.push(format!("{} {scale}", f.name()));
            }
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "release-oc timing from {} missing for: {}",
            sb::REFERENCE_RUNNER,
            missing.join(", ")
        ));
    }
    let top = oc
        .iter()
        .filter(|t| t.scale == 1_000_000)
        .max_by_key(|t| t.p50_us.unwrap_or(u64::MAX))
        .expect("1e6 records exist");
    let summary = OcSummary {
        records: oc.len(),
        panics: oc.iter().map(|t| t.panics).sum(),
        failures: oc.iter().map(|t| t.failures.len()).sum(),
        max_1e6_p50_ms: top.p50_us.map_or(u64::MAX, |u| u.div_ceil(1000)),
        max_1e6_family: top.family.clone(),
    };
    let ok = summary.panics == 0 && summary.failures == 0 && summary.max_1e6_p50_ms <= budget_ms;
    Ok((if ok { "adopted" } else { "rejected" }, summary))
}

/// Probe classes with a silent_error or panic row, in probe order.
pub fn failing_probes(rows: &[Row]) -> Vec<String> {
    let bad: BTreeSet<&str> = rows
        .iter()
        .filter(|r| {
            matches!(
                r.outcome.as_str(),
                "silent_error" | "debug_panic" | "release_panic"
            )
        })
        .map(|r| r.probe.as_str())
        .collect();
    let order = |p: &&str| Probe::from_name(p).map_or(usize::MAX, |q| q as usize);
    let mut v: Vec<&str> = bad.into_iter().collect();
    v.sort_by_key(|p| (order(p), p.to_string()));
    v.into_iter().map(str::to_string).collect()
}

/// (input feature, precheck predicate, diagnostic) of a probe class.
fn precheck_text(probe: &str) -> (&'static str, &'static str, &'static str) {
    match probe {
        "BoundMax" => (
            "坐标贴近文档区间两端 ±(2^(N−2)−1)",
            "`max(|x|, |y|) > PRECHECK_BOUND`（与第 1 条同一谓词，按收紧后的界取值）",
            "拒绝该层，报告最远顶点及来源图元",
        ),
        "BoundMin" => (
            "坐标取文档下端 −2^(N−2)，同一操作内跨度达 2^(N−1)−1",
            "`min(x, y) < -PRECHECK_BOUND`（i64 比较）",
            "拒绝该层，报告最小坐标顶点及来源图元",
        ),
        "JustOutside" => (
            "坐标恰好越出文档闭区间 [−2^(N−2), 2^(N−2)−1] 一个单位",
            "`x > 2^(N-2)-1 || x < -2^(N-2)`（y 同）",
            "拒绝该层；报告越界顶点与 SCALE_S、原点偏移，提示检查单位换算",
        ),
        "IMin" => (
            "坐标为 i64::MIN（典型来源：f64→i64 饱和转换、未检查的 i128→i64 截断）",
            "`x == i64::MIN || y == i64::MIN`",
            "在坐标转换处改用 checked / try_from 并拒绝，报告原始数值",
        ),
        "IMax" => (
            "坐标为 i64::MAX（典型来源：f64→i64 饱和转换、未检查的 i128→i64 截断）",
            "`x == i64::MAX || y == i64::MAX`",
            "在坐标转换处改用 checked / try_from 并拒绝，报告原始数值",
        ),
        "Span2N1" => (
            "同一操作内坐标跨度 ≥ 2^(N−1)，差值不能用 i64 表示",
            "`(max_x as i128 - min_x as i128) >= 1 << 63`（y 同）",
            "拒绝该操作，报告两端顶点；必要时分块处理",
        ),
        "ZeroLengthD01" => (
            "零长 D01：起点与终点相同的线段经胶囊构造后含重复顶点与零长边",
            "D01 段满足 `a == b`",
            "改用光圈多边形的平移副本（闪烁）代替胶囊；在日志中记录该段位置",
        ),
        "ZeroWidthCapsule" => (
            "C,0 或宽度 0–2 nm 的胶囊（零面积或 2 单位宽的细条）",
            "光圈直径 `d * S <= 2`（整数比较）",
            "`d == 0` 时丢弃该图元并警告；`0 < d * S <= 2` 时警告并按细条处理",
        ),
        "RegionLt3Points" => (
            "region 轮廓去掉连续重复点后不足 3 个顶点",
            "`distinct_consecutive(contour).len() < 3`",
            "丢弃该轮廓并警告，报告轮廓序号",
        ),
        "ZeroAreaRegion" => (
            "region 轮廓面积为 0（共线点、往返尖刺、扁平矩形）",
            "`area2_i128(contour) == 0`（鞋带公式，i128）",
            "丢弃该轮廓并警告，报告轮廓序号",
        ),
        "Bowtie" => (
            "自交（bowtie）或自接触（8 字）轮廓",
            "存在一对非相邻边相交，或同一顶点被访问两次（整数叉积判定）",
            "按 NonZero 规则拆分后再送入，或拒绝并报告交点",
        ),
        "DuplicatePoints" => (
            "连续重复顶点（含首尾重复）",
            "`exists i: p[i] == p[(i + 1) % n]`",
            "去除连续重复点后再送入",
        ),
        "CoincidentCutIn" => (
            "完全重合的 cut-in：同一轮廓内两条方向相反、端点相同的边",
            "`exists i != j: e[i].a == e[j].b && e[i].b == e[j].a`",
            "在 cut-in 处拆成外轮廓与洞后再送入",
        ),
        "LpcDuplicateContour" => (
            "同一轮廓重复出现（同向或反向），包括 LPC 清除层与暗层的重复",
            "两条轮廓旋转到最小点（必要时反向）后的顶点序列相同",
            "去重后再送入，并在日志中记录重复次数",
        ),
        "SubMicronGap" => (
            "相邻图元间距小于 1 µm",
            "顶点到非邻接线段的最小距离平方 `< (1000 * S)^2`（整数比较）",
            "保留结果并标记 uncertain（D5-4），报告间距位置",
        ),
        "Empty" => (
            "空输入：层内没有任何轮廓",
            "`contours.iter().all(|c| c.is_empty())`",
            "跳过布尔运算，直接返回空结果",
        ),
        "AbsNearConcurrentBundle" => (
            "多条细条近似共点（交点互相间距 < 1 单位）",
            "同一 1 单位邻域内的非整数交点数 > 2",
            "保留结果并标记 uncertain（D5-4）",
        ),
        "AbsHalfIntegerGrid45" => (
            "45° 网格的交点全部落在半整数上",
            "相交两边满足 `(c1 + c2) % 2 != 0`（x − y = c1、x + y = c2）",
            "保留结果并标记 uncertain（D5-4）",
        ),
        "AbsThinStrip" => (
            "宽度 1–3 单位的斜向细条相交",
            "细条宽度 `w * S <= 3`（整数比较）",
            "保留结果并标记 uncertain（D5-4）",
        ),
        _ => ("未分类的探针", "—", "人工复核"),
    }
}

fn outcome_counts(rows: &[Row], probe: &str) -> String {
    let mut n: BTreeMap<&str, usize> = BTreeMap::new();
    for r in rows
        .iter()
        .filter(|r| r.probe == probe && r.outcome != "correct")
    {
        *n.entry(r.outcome.as_str()).or_default() += 1;
    }
    let total = rows.iter().filter(|r| r.probe == probe).count();
    let parts: Vec<String> = OUTCOMES
        .iter()
        .filter_map(|o| n.get(o).map(|c| format!("{o} {c}")))
        .collect();
    format!("{} / {total} 行", parts.join("、"))
}

/// The mandatory precheck list: item 1 is the coordinate bound, then one
/// item per probe class with a silent_error / debug_panic / release_panic row.
pub fn precheck_list(rows: &[Row], bound_exp: u32) -> Vec<String> {
    let b = if bound_exp == LEGAL_EXP {
        corpus::bound_max(LEGAL_EXP)
    } else {
        1i64 << bound_exp
    };
    let mut v = vec![format!(
        "1. **坐标界** —— 输入特征：任一输入顶点超出 |x|, |y| ≤ PRECHECK_BOUND（PRECHECK_BOUND={}，N = 64 时 B = {b}）；\
         预检谓词：`x < -B || x > B || y < -B || y > B`（i64 比较，B = {b}）；\
         诊断：拒绝该层，报告最远顶点及来源图元，提示检查单位换算、SCALE_S 与原点偏移。",
        bound_expr(bound_exp)
    )];
    for (i, p) in failing_probes(rows).iter().enumerate() {
        let (feature, predicate, diagnostic) = precheck_text(p);
        // first observed failure, with the source path cut to the file name
        let first = rows
            .iter()
            .find(|r| {
                r.probe == *p
                    && matches!(
                        r.outcome.as_str(),
                        "silent_error" | "debug_panic" | "release_panic"
                    )
            })
            .map(|r| {
                let d = r.detail.rsplit('/').next().unwrap_or_default();
                format!("；首例：{} {} {} 构建，{}", r.entry, r.strategy, r.build, d)
            })
            .unwrap_or_default();
        v.push(format!(
            "{}. **{p}**（实测：{}{first}）—— 输入特征：{feature}；预检谓词：{predicate}；诊断：{diagnostic}。",
            i + 2,
            outcome_counts(rows, p)
        ));
    }
    v
}

struct Loaded {
    cases: Vec<Row>,
    absolute: Vec<Row>,
    sd: Vec<Row>,
    refs: Vec<RefRow>,
    timing: Vec<(PathBuf, TimingRecord)>,
}

fn timing_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| e.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for p in entries {
        if p.is_dir() {
            timing_files(&p, out)?;
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("sc-timing-") && n.ends_with(".json"))
        {
            out.push(p);
        }
    }
    Ok(())
}

fn load(dir: &Path) -> Result<Loaded, String> {
    let optional = |name: &str| -> Result<Vec<Row>, String> {
        let p = dir.join(name);
        if p.exists() {
            read_jsonl(&p)
        } else {
            Ok(Vec::new())
        }
    };
    let cases: Vec<Row> = read_jsonl(&dir.join("cases.jsonl"))?;
    let absolute: Vec<Row> = read_jsonl(&dir.join("absolute.jsonl"))?;
    let refs = if dir.join("references.jsonl").exists() {
        read_jsonl(&dir.join("references.jsonl"))?
    } else {
        Vec::new()
    };
    let mut files = Vec::new();
    let ci = dir.join("ci");
    if ci.is_dir() {
        timing_files(&ci, &mut files)?;
    }
    let timing = files
        .into_iter()
        .map(|p| read_json::<TimingRecord>(&p).map(|t| (p, t)))
        .collect::<Result<Vec<_>, _>>()?;
    for r in cases.iter().chain(&absolute) {
        if !OUTCOMES.contains(&r.outcome.as_str()) {
            return Err(format!("unknown outcome {:?} for {}", r.outcome, r.probe));
        }
    }
    Ok(Loaded {
        cases,
        absolute,
        sd: optional("sd-evidence.jsonl")?,
        refs,
        timing,
    })
}

struct Decision {
    bound_exp: u32,
    absolute: &'static str,
    overflow: &'static str,
    oc: OcSummary,
    hang: &'static str,
}

impl Decision {
    fn lines(&self) -> String {
        format!(
            "PRECHECK_BOUND={}\nABSOLUTE={}\nOVERFLOW_CHECKS_SECOND_LINE={}\nHANG_ISOLATION={}\n",
            bound_expr(self.bound_exp),
            self.absolute,
            self.overflow,
            self.hang
        )
    }
}

fn decision(l: &Loaded, sa: &SaDecision) -> Result<Decision, String> {
    let timing: Vec<TimingRecord> = l.timing.iter().map(|t| t.1.clone()).collect();
    let (overflow, oc) = overflow_verdict(&timing, sa.budget_ms)?;
    Ok(Decision {
        bound_exp: precheck_exp(&l.cases)?,
        absolute: absolute_verdict(&l.absolute),
        overflow,
        oc,
        hang: hang_verdict(l.cases.iter().chain(&l.sd)),
    })
}

pub fn decide(args: &[String]) -> ExitCode {
    let sa = match sb::sa_gate(args, "sc-decide") {
        Ok(d) => d,
        Err(code) => return code,
    };
    let Some(dir) = sb::opt(args, "--results") else {
        eprintln!("{USAGE_DECIDE}");
        return ExitCode::from(2);
    };
    let root = Path::new(dir);
    match load(root).and_then(|l| decision(&l, &sa).map(|d| (l, d))) {
        Ok((l, d)) => {
            if sb::flag(args, "--measurements") {
                print!("{}", measurements(&l, &d, &sa, root));
            } else if sb::flag(args, "--precheck-list") {
                for line in precheck_list(&l.cases, d.bound_exp) {
                    println!("{line}");
                }
            } else {
                print!("{}", d.lines());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sc-decide: {e}");
            ExitCode::from(1)
        }
    }
}

// ----------------------------------------------------------- measurements

fn tally<'a>(rows: impl Iterator<Item = &'a Row>) -> [usize; 5] {
    let mut n = [0; 5];
    for r in rows {
        if let Some(i) = OUTCOMES.iter().position(|o| *o == r.outcome) {
            n[i] += 1;
        }
    }
    n
}

fn tally_cell(n: [usize; 5]) -> String {
    let total: usize = n.iter().sum();
    if total == 0 {
        return "—".into();
    }
    if n[0] == total {
        return format!("{total}/{total} correct");
    }
    let short = ["correct", "silent", "d_panic", "r_panic", "hang"];
    n.iter()
        .zip(short)
        .filter(|(c, _)| **c > 0)
        .map(|(c, s)| format!("{s} {c}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn k_distribution<'a>(rows: impl Iterator<Item = &'a Row>) -> BTreeMap<i64, usize> {
    let mut m = BTreeMap::new();
    for r in rows {
        *m.entry(r.repair_rounds).or_default() += 1;
    }
    m
}

fn k_text(m: &BTreeMap<i64, usize>) -> String {
    m.iter()
        .map(|(k, n)| {
            if *k < 0 {
                format!("未知: {n}")
            } else {
                format!("K={k}: {n}")
            }
        })
        .collect::<Vec<_>>()
        .join("，")
}

fn ms(v: f64) -> String {
    format!("{v:.1}")
}

fn measurements(l: &Loaded, d: &Decision, sa: &SaDecision, root: &Path) -> String {
    let mut s = String::new();
    let matrix = || l.cases.iter().filter(|r| r.stage == "matrix");
    // coverage
    let builds: BTreeSet<&str> = l.cases.iter().map(|r| r.build.as_str()).collect();
    let probes: BTreeSet<&str> = l.cases.iter().map(|r| r.probe.as_str()).collect();
    let stages = |rows: &[Row]| -> String {
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        rows.iter()
            .for_each(|r| *n.entry(r.stage.as_str()).or_default() += 1);
        n.iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join("，")
    };
    out!(s, "### 覆盖\n");
    out!(
        s,
        "- cases.jsonl：{} 行（Precision::HIGH；{}），{} 个探针类别，构建 {}；runner `{}`。",
        l.cases.len(),
        stages(&l.cases),
        probes.len(),
        builds.into_iter().collect::<Vec<_>>().join(" / "),
        l.cases.first().map_or("?", |r| r.runner.as_str())
    );
    out!(
        s,
        "- absolute.jsonl：{} 行（Precision::ABSOLUTE；{}）；sd-evidence.jsonl：{} 行（obl-0312，HIGH）；references.jsonl：{} 个 2^20 参照。",
        l.absolute.len(),
        stages(&l.absolute),
        l.sd.len(),
        l.refs.len()
    );
    let tot = tally(l.cases.iter());
    out!(
        s,
        "- cases.jsonl 结果分类合计：{}。\n",
        OUTCOMES
            .iter()
            .zip(tot)
            .map(|(o, n)| format!("{o} {n}"))
            .collect::<Vec<_>>()
            .join("，")
    );

    // outcome table
    out!(
        s,
        "### 结果分类（cases.jsonl 的 matrix 段，按探针 × 构建）\n"
    );
    out!(
        s,
        "每格为该探针在该构建下 3 入口（{}）× 3 策略（{}）× 2 变体（{}）共 18 行的统计；silent = silent_error，d_panic / r_panic = debug_panic / release_panic。\n",
        ENTRIES.join(" / "),
        STRATEGIES.join(" / "),
        VARIANTS.join(" / ")
    );
    out!(
        s,
        "| 探针 | 类别 | 坐标在文档区间内 | oracle | debug | release | release-oc |"
    );
    out!(s, "|---|---|---|---|---|---|---|");
    for p in Probe::ALL {
        let rows: Vec<&Row> = matrix().filter(|r| r.probe == p.name()).collect();
        if rows.is_empty() {
            continue;
        }
        let cell = |b: &str| tally_cell(tally(rows.iter().copied().filter(|r| r.build == b)));
        let oracles: BTreeSet<&str> = rows
            .iter()
            .map(|r| r.oracle.as_str())
            .filter(|o| *o != "none")
            .collect();
        out!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} |",
            p.name(),
            rows[0].family,
            if rows[0].in_bound { "是" } else { "否" },
            oracles.into_iter().collect::<Vec<_>>().join(", "),
            cell("debug"),
            cell("release"),
            cell("release-oc")
        );
    }
    out!(s, "");

    // tightening
    let in_range = |e: u32| {
        l.cases
            .iter()
            .filter(move |r| r.family == "range" && r.in_bound && r.bound_exp == e)
    };
    let exps: BTreeSet<u32> = l
        .cases
        .iter()
        .filter(|r| r.family == "range" && r.in_bound)
        .map(|r| r.bound_exp)
        .collect();
    out!(s, "### 预检边界（规则 ①）\n");
    out!(s, "| 界 | 界内 range 探针行 | 非 correct 行 |");
    out!(s, "|---|---|---|");
    for &e in exps.iter().rev() {
        let bad = in_range(e).filter(|r| r.outcome != "correct").count();
        out!(
            s,
            "| \\|x\\|, \\|y\\| ≤ {} | {} | {bad} |",
            bound_expr(e),
            in_range(e).count()
        );
    }
    out!(s, "");

    // details of the non-correct rows
    out!(
        s,
        "### 非 correct 行（cases.jsonl，按探针、构建、策略与说明去重）\n"
    );
    let mut seen: BTreeMap<(usize, String, String, String, String, String), usize> =
        BTreeMap::new();
    for r in l.cases.iter().filter(|r| r.outcome != "correct") {
        let order = Probe::from_name(&r.probe).map_or(usize::MAX, |p| p as usize);
        let detail: String = r.detail.chars().take(160).collect();
        let key = (
            order,
            r.probe.clone(),
            r.build.clone(),
            r.strategy.clone(),
            r.outcome.clone(),
            detail,
        );
        *seen.entry(key).or_default() += 1;
    }
    if seen.is_empty() {
        out!(s, "无。\n");
    } else {
        out!(
            s,
            "| 探针 | 构建 | 策略 | 结果 | 行数 | 说明（panic 位置或与 oracle 的差异） |"
        );
        out!(s, "|---|---|---|---|---|---|");
        for ((_, p, b, st, o, det), n) in &seen {
            out!(
                s,
                "| {p} | {b} | {st} | {o} | {n} | {} |",
                det.replace('|', "\\|")
            );
        }
        out!(s, "");
    }

    // topology differences accepted as uncertain
    out!(
        s,
        "### bound oracle 中按 uncertain 规则接受的拓扑差异\n\n形状数 / 洞数与 2^20 参照不同，但最窄设计特征 ≤ UNCERTAIN_D_FACTOR · max(D_e, 1)（UNCERTAIN_D_FACTOR = {UNCERTAIN_D_FACTOR}），面积在 Σ⌈L_e⌉·D_e 以内，因此记为 correct。\n"
    );
    let mut waived: BTreeMap<(usize, &str, &str, usize, &str), usize> = BTreeMap::new();
    for (i, (file, rows)) in [
        ("cases.jsonl", &l.cases),
        ("absolute.jsonl", &l.absolute),
        ("sd-evidence.jsonl", &l.sd),
    ]
    .into_iter()
    .enumerate()
    {
        for r in rows.iter().filter(|r| r.detail.contains(WAIVED)) {
            let order = Probe::from_name(&r.probe).map_or(usize::MAX, |p| p as usize);
            *waived
                .entry((i, file, r.stage.as_str(), order, r.probe.as_str()))
                .or_default() += 1;
        }
    }
    if waived.is_empty() {
        out!(s, "无。\n");
    } else {
        out!(s, "| 文件 | 段 | 探针 | 行数 |");
        out!(s, "|---|---|---|---:|");
        for ((_, file, stage, _, probe), n) in &waived {
            out!(s, "| {file} | {stage} | {probe} | {n} |");
        }
        out!(s, "");
    }

    // catch_unwind
    let panics: Vec<&Row> = l
        .cases
        .iter()
        .filter(|r| matches!(r.outcome.as_str(), "debug_panic" | "release_panic"))
        .collect();
    let cu: Vec<&&Row> = panics
        .iter()
        .filter(|r| r.variant == "catch_unwind")
        .collect();
    let caught = cu.iter().filter(|r| r.caught).count();
    out!(s, "### catch_unwind 变体\n");
    out!(
        s,
        "- cases.jsonl 的 panic 行共 {} 行：subprocess 变体 {} 行（子进程以 panic 退出），catch_unwind 变体 {} 行，其中进程内接住 {} 行、未接住 {} 行。\n",
        panics.len(),
        panics.len() - cu.len(),
        cu.len(),
        caught,
        cu.len() - caught
    );

    // K under HIGH
    out!(s, "### 修复轮数 K（Precision::HIGH）\n");
    out!(s, "K 为一次 split 调用中首轮之后的迭代数，取各调用最大值（与 S-A、S-D 相同）；−1 表示未知。\n");
    for b in BUILDS {
        let m = k_distribution(matrix().filter(|r| r.build == b));
        out!(s, "- matrix 段 {b} 构建：{}。", k_text(&m));
    }
    let d_max = |rows: Vec<&Row>| -> String {
        rows.into_iter()
            .filter_map(|r| r.d_micro.map(|d| (d, r)))
            .max_by_key(|(d, _)| *d)
            .map_or("无".into(), |(d, r)| {
                let size = if r.size > 0 {
                    format!(" 规模 {}", r.size)
                } else {
                    String::new()
                };
                format!(
                    "{}.{:06}（{}{size}，K = {}）",
                    d / 1_000_000,
                    d % 1_000_000,
                    r.probe,
                    r.repair_rounds
                )
            })
    };
    out!(
        s,
        "- 累积 D_obs 最大值（单位，S=1 时即 nm）：matrix 段 {}；scan 段 {}；obl-0312 {}。",
        d_max(matrix().collect()),
        d_max(l.cases.iter().filter(|r| r.stage == "scan").collect()),
        d_max(l.sd.iter().collect())
    );
    out!(s, "");
    out!(
        s,
        "S-D obl-0312（sd-evidence.jsonl，HIGH，catch_unwind 变体）：\n"
    );
    out!(
        s,
        "| 入口 | 策略 | 构建 | 结果 | K | 每次 split 调用的迭代数 |"
    );
    out!(s, "|---|---|---|---|---|---|");
    for r in &l.sd {
        out!(
            s,
            "| {} | {} | {} | {} | {} | {:?} |",
            r.entry,
            r.strategy,
            r.build,
            r.outcome,
            r.repair_rounds,
            r.rounds_per_call
        );
    }
    out!(s, "");

    // scan: HIGH vs ABSOLUTE
    let scan_high: Vec<&Row> = l.cases.iter().filter(|r| r.stage == "scan").collect();
    if !scan_high.is_empty() {
        out!(
            s,
            "### 规模扫描（release 构建，Union，Strategy::Auto，HIGH 与 ABSOLUTE 并列）\n"
        );
        out!(s, "| 探针 | 规模 | HIGH 结果 | HIGH K | HIGH 耗时 ms | ABSOLUTE 结果 | ABSOLUTE K | ABSOLUTE 耗时 ms | ABSOLUTE 末尾各轮 mark 数 |");
        out!(s, "|---|---|---|---|---|---|---|---|---|");
        for h in &scan_high {
            let a = l
                .absolute
                .iter()
                .find(|a| a.stage == "scan" && a.probe == h.probe && a.size == h.size);
            let tail = a.map_or(String::new(), |a| {
                let m = &a.marks_per_round;
                let from = m.len().saturating_sub(6);
                format!("{:?}（共 {} 轮）", &m[from..], m.len())
            });
            out!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                h.probe,
                h.size,
                h.outcome,
                h.repair_rounds,
                ms(h.elapsed_ms),
                a.map_or("—", |a| a.outcome.as_str()),
                a.map_or(-1, |a| a.repair_rounds),
                a.map_or("—".into(), |a| ms(a.elapsed_ms)),
                tail
            );
        }
        out!(s, "");
    }

    // K under ABSOLUTE
    out!(s, "### Precision::ABSOLUTE 的 K 分布（absolute.jsonl）\n");
    out!(
        s,
        "scan 段每个规模只有 1 行，见上表；此表列 sweep 段（3 构建 × 3 入口 × 3 策略）与 sd 段。\n"
    );
    out!(s, "| 段 | 探针 | 规模 | 行数 | 结果 | K 分布 | K 最大 |");
    out!(s, "|---|---|---|---|---|---|---|");
    let mut groups: BTreeMap<(String, usize, String, usize), Vec<&Row>> = BTreeMap::new();
    for r in l.absolute.iter().filter(|r| r.stage != "scan") {
        let order = Probe::from_name(&r.probe).map_or(usize::MAX, |p| p as usize);
        groups
            .entry((r.stage.clone(), order, r.probe.clone(), r.size))
            .or_default()
            .push(r);
    }
    for ((stage, _, p, size), rows) in &groups {
        let m = k_distribution(rows.iter().copied());
        let kmax = rows.iter().map(|r| r.repair_rounds).max().unwrap_or(-1);
        out!(
            s,
            "| {stage} | {p} | {size} | {} | {} | {} | {kmax} |",
            rows.len(),
            tally_cell(tally(rows.iter().copied())),
            k_text(&m)
        );
    }
    out!(s, "");
    out!(
        s,
        "全部 ABSOLUTE 运行（{} 行）：{}。\n",
        l.absolute.len(),
        k_text(&k_distribution(l.absolute.iter()))
    );
    let k_max = l
        .absolute
        .iter()
        .map(|r| r.repair_rounds)
        .max()
        .unwrap_or(-1);
    out!(s, "ABSOLUTE_K_MAX={k_max}\n");

    // timing
    out!(
        s,
        "### release-oc 开销（spikes/results/S-C/ci，{}）\n",
        sb::REFERENCE_RUNNER
    );
    out!(
        s,
        "S-A 语料，`{TIMING_OP}`，S={}、ε={} nm，单线程，p50 为 nearest-rank 中位数（ms）；release 列来自同一 CI 作业，仅作对照。\n",
        sa.scale_s, sa.epsilon_nm
    );
    out!(
        s,
        "| 族 | 规模 | 输入边 | release-oc p50 | 次数 | panic | release p50 | oc / release |"
    );
    out!(s, "|---|---|---|---|---|---|---|---|");
    let find = |b: &str, f: &str, scale: usize| {
        l.timing.iter().map(|t| &t.1).find(|t| {
            t.build == b && t.runner == sb::REFERENCE_RUNNER && t.family == f && t.scale == scale
        })
    };
    for scale in TIMING_SCALES {
        for f in Family::ALL {
            let Some(oc) = find("release-oc", f.name(), scale) else {
                continue;
            };
            let rel = find("release", f.name(), scale);
            let ratio = match (oc.p50_us, rel.and_then(|r| r.p50_us)) {
                (Some(a), Some(b)) if b > 0 => format!("{:.3}", a as f64 / b as f64),
                _ => "—".into(),
            };
            out!(
                s,
                "| {} | {scale} | {} | {} | {} | {} | {} | {ratio} |",
                f.name(),
                oc.input_edges,
                oc.p50_ms.map_or("—".into(), ms),
                oc.runs,
                oc.panics,
                rel.and_then(|r| r.p50_ms).map_or("—".into(), ms),
            );
        }
    }
    out!(s, "");
    out!(
        s,
        "- release-oc 记录 {} 个，panic 合计 {}，其他异常 {}；1e6 p50 最大 {} ms（{}，向上取整），BUDGET_MS={}。",
        d.oc.records,
        d.oc.panics,
        d.oc.failures,
        d.oc.max_1e6_p50_ms,
        d.oc.max_1e6_family,
        sa.budget_ms
    );
    let sa_ci = root.join("..").join("S-A").join("ci");
    let (mut same, mut compared) = (0, 0);
    for (_, t) in l.timing.iter().filter(|t| t.1.build == "release-oc") {
        let name = format!(
            "sa-timing-{}-{}-s{}-e{}-{TIMING_OP}.json",
            t.family, t.scale, t.s, t.eps_nm
        );
        if let Ok(v) = read_json::<serde_json::Value>(&sa_ci.join(name)) {
            compared += 1;
            if v.get("hash_sorted").and_then(|h| h.as_str()) == Some(t.hash_sorted.as_str()) {
                same += 1;
            }
        }
    }
    out!(
        s,
        "- 输出与 S-A CI 的 release 记录（spikes/results/S-A/ci）对照：{compared} 个可比记录中 hash_sorted 相同 {same} 个。\n"
    );

    // inputs of the decision
    let high_hangs = |release: bool| {
        l.cases
            .iter()
            .chain(&l.sd)
            .filter(|r| {
                r.precision == "high" && r.outcome == "hang" && (r.build == "release") == release
            })
            .count()
    };
    out!(s, "### 判定输入\n");
    out!(s, "- PRECHECK_BOUND：{}。", bound_expr(d.bound_exp));
    out!(
        s,
        "- ABSOLUTE：hang {} 行，K > {K_LIMIT} 的行 {} 行 → {}。",
        l.absolute.iter().filter(|r| r.outcome == "hang").count(),
        l.absolute
            .iter()
            .filter(|r| r.repair_rounds > K_LIMIT)
            .count(),
        d.absolute
    );
    out!(
        s,
        "- HANG_ISOLATION：HIGH + release 的 hang 行 {} 行（cases.jsonl 与 sd-evidence.jsonl；其他构建 {} 行）→ {}。",
        high_hangs(true),
        high_hangs(false),
        d.hang
    );
    out!(s, "- OVERFLOW_CHECKS_SECOND_LINE：{}。", d.overflow);
    let values = [
        format!("PRECHECK_BOUND={}", bound_expr(d.bound_exp)),
        format!(
            "强制预检清单 {} 条",
            precheck_list(&l.cases, d.bound_exp).len()
        ),
        format!("HANG_ISOLATION={}", d.hang),
        format!("ABSOLUTE={}", d.absolute),
        format!("OVERFLOW_CHECKS_SECOND_LINE={}", d.overflow),
    ];
    for (rule, v) in RULES.iter().zip(values) {
        out!(s, "- 「{rule}」→ {v}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(probe: &str, outcome: &str) -> Row {
        Row {
            probe: probe.into(),
            family: family_name(probe).into(),
            entry: "union".into(),
            strategy: "auto".into(),
            precision: "high".into(),
            build: "release".into(),
            variant: "subprocess".into(),
            stage: "matrix".into(),
            outcome: outcome.into(),
            repair_rounds: 0,
            elapsed_ms: 0.0,
            wall_ms: 0,
            size: 0,
            bound_exp: LEGAL_EXP,
            in_bound: true,
            coord_min: None,
            coord_max: None,
            oracle: "exact".into(),
            status: "exited:0".into(),
            caught: false,
            detail: String::new(),
            shapes: None,
            holes: None,
            hash_sorted: None,
            d_micro: None,
            rounds_per_call: Vec::new(),
            marks_per_round: Vec::new(),
            runner: "local".into(),
        }
    }

    #[test]
    fn absolute_is_disabled_by_a_hang_or_k_above_64() {
        let mut rows = vec![
            row("AbsThinStrip", "correct"),
            row("AbsNearConcurrentBundle", "correct"),
        ];
        rows[0].repair_rounds = 64;
        assert_eq!(absolute_verdict(&rows), "allowed");
        rows[1].repair_rounds = 65;
        assert_eq!(absolute_verdict(&rows), "disabled");
        rows[1].repair_rounds = 3;
        rows[0].outcome = "hang".into();
        rows[0].repair_rounds = -1;
        assert_eq!(absolute_verdict(&rows), "disabled");
    }

    #[test]
    fn precheck_list_has_the_bound_then_one_item_per_failing_probe() {
        let rows = vec![
            row("Bowtie", "silent_error"),
            row("Bowtie", "silent_error"),
            row("ZeroAreaRegion", "silent_error"),
            row("IMax", "release_panic"),
            row("Empty", "correct"),
            row("BoundMax", "correct"),
            row("IMin", "hang"),
        ];
        let list = precheck_list(&rows, LEGAL_EXP);
        assert_eq!(list.len(), 4, "{list:#?}");
        for (i, line) in list.iter().enumerate() {
            assert!(line.starts_with(&format!("{}. ", i + 1)), "{line}");
        }
        assert!(list[0].contains("PRECHECK_BOUND=2^(N-2)-1"), "{}", list[0]);
        assert!(list[0].contains(&format!("B = {}", (1i64 << 62) - 1)));
        assert!(list[1].contains("**IMax**") && list[2].contains("**ZeroAreaRegion**"));
        assert!(list[3].contains("**Bowtie**") && list[3].contains("silent_error 2 / 2 行"));
    }

    #[test]
    fn precheck_bound_tightens_until_in_range_probes_are_correct() {
        let mut rows = vec![
            row("BoundMax", "correct"),
            row("BoundMin", "correct"),
            row("IMax", "silent_error"),
        ];
        rows[2].in_bound = false;
        assert_eq!(precheck_exp(&rows), Ok(LEGAL_EXP));
        assert_eq!(bound_expr(LEGAL_EXP), "2^(N-2)-1");
        rows[1].outcome = "debug_panic".into();
        assert!(precheck_exp(&rows).is_err());
        let mut tight = row("BoundMin", "correct");
        tight.bound_exp = 61;
        rows.push(tight);
        assert_eq!(precheck_exp(&rows), Ok(61));
        assert_eq!(bound_expr(61), "2^(N-3)");
        assert_eq!(bound_expr(60), "2^(N-4)");
    }

    #[test]
    fn hang_isolation_needs_a_high_release_hang() {
        let mut rows = [row("IMax", "hang")];
        rows[0].build = "debug".into();
        assert_eq!(hang_verdict(rows.iter()), "not_needed");
        rows[0].build = "release".into();
        assert_eq!(hang_verdict(rows.iter()), "needed");
        rows[0].precision = "absolute".into();
        assert_eq!(hang_verdict(rows.iter()), "not_needed");
    }

    fn timing(family: &str, scale: usize, p50_us: u64, panics: usize) -> TimingRecord {
        TimingRecord {
            runner: sb::REFERENCE_RUNNER.into(),
            build: "release-oc".into(),
            overflow_checks: true,
            family: family.into(),
            scale,
            s: 1,
            eps_nm: 100,
            op: TIMING_OP.into(),
            runs: 10,
            samples_ms: Vec::new(),
            p50_ms: Some(p50_us as f64 / 1000.0),
            p50_us: Some(p50_us),
            panics,
            input_edges: scale,
            shapes: 1,
            holes: 0,
            hash_sorted: String::new(),
            rustc: String::new(),
            os: String::new(),
            arch: String::new(),
            cpus: 4,
            failures: Vec::new(),
        }
    }

    #[test]
    fn overflow_checks_need_every_record_no_panic_and_the_budget() {
        let mut t: Vec<TimingRecord> = Family::ALL
            .iter()
            .flat_map(|f| TIMING_SCALES.map(|s| timing(f.name(), s, 1_200_000, 0)))
            .collect();
        let (v, sum) = overflow_verdict(&t, 5000).unwrap();
        assert_eq!((v, sum.records, sum.max_1e6_p50_ms), ("adopted", 21, 1200));
        t[3].panics = 1;
        assert_eq!(overflow_verdict(&t, 5000).unwrap().0, "rejected");
        t[3].panics = 0;
        let last = t.len() - 1;
        t[last].p50_us = Some(5_000_001);
        assert_eq!(overflow_verdict(&t, 5000).unwrap().0, "rejected");
        t[last].runner = "local".into();
        assert!(
            overflow_verdict(&t, 5000).is_err(),
            "local records do not count"
        );
    }

    fn engine_hash(q: &ProbeInput, entry: &str, strategy: &str) -> String {
        let g = Geometry {
            subject: q.subject.clone(),
            clip: q.clip.clone(),
        };
        let out = run_entry(entry, &g, solver(strategy, "high").unwrap());
        canon::hex(&canon::hash_sorted(&out))
    }

    #[test]
    fn range_templates_match_the_engine_at_small_coordinates() {
        for q in corpus::small_templates(1 << 20) {
            let e = q.expected.as_ref().unwrap();
            for (entry, shapes) in ENTRIES.iter().zip([&e.union, &e.difference, &e.simplify]) {
                let want = canon::hex(&canon::hash_sorted(shapes));
                for strategy in STRATEGIES {
                    assert_eq!(
                        engine_hash(&q, entry, strategy),
                        want,
                        "{} {entry} {strategy}",
                        q.note
                    );
                }
            }
        }
    }

    #[test]
    fn degenerate_probes_reproduce_the_analytic_areas_in_this_build() {
        // a smoke test of the oracle: whatever the engine does, the judged
        // outcome must be one of the five classes and correct rows must match
        // the analytic area
        for p in Probe::ALL
            .into_iter()
            .filter(|p| p.family() == ProbeFamily::Degenerate)
        {
            let q = probe_input(p, LEGAL_EXP, 0, 1);
            for (i, entry) in ENTRIES.iter().enumerate() {
                let g = Geometry {
                    subject: q.subject.clone(),
                    clip: q.clip.clone(),
                };
                let out = run_entry(entry, &g, solver("auto", "high").unwrap());
                let r = ChildResult {
                    area2: canon::area_i128(&out).map(|a| a.to_string()),
                    hash_sorted: canon::hex(&canon::hash_sorted(&out)),
                    hash_x2p20: scaled_hash(&out, REF_SCALE),
                    ..ChildResult::default()
                };
                let want = q.expected_area2.unwrap()[i];
                let (o, _, _) = judge(
                    &Oracle::Scaled {
                        area2: want,
                        ref_hash: None,
                    },
                    &r,
                );
                assert_eq!(
                    o == Outcome::Correct,
                    canon::area_i128(&out) == Some(want),
                    "{} {entry}",
                    p.name()
                );
            }
        }
    }

    #[test]
    fn bound_oracle_follows_the_s_d_error_model() {
        let reference = RefOut {
            area2: 1000 << (2 * sd::REF_SHIFT),
            shapes: 1,
            holes: 0,
            hash_sorted: String::new(),
        };
        let mut r = ChildResult {
            area2: Some("1003".into()),
            edge_ceil_sum: Some("4".into()),
            shapes: 1,
            rounds: Some(Rounds {
                d_micro: 400_000,
                ..Rounds::default()
            }),
            ..ChildResult::default()
        };
        let oracle = Oracle::Bound {
            reference,
            min_feature: Some(3),
            scale: 1,
        };
        // |dA| = 1.5 <= 4 * 1 -> correct
        assert_eq!(judge(&oracle, &r).0, Outcome::Correct);
        r.area2 = Some("1009".into());
        // |dA| = 4.5 > 4 -> silent error
        assert_eq!(judge(&oracle, &r).0, Outcome::SilentError);
        r.area2 = Some("1000".into());
        r.shapes = 2;
        // topology differs, narrowest feature 3 > 2 * max(D_e, 1)
        assert_eq!(judge(&oracle, &r).0, Outcome::SilentError);
        r.rounds.as_mut().unwrap().d_micro = 1_500_000;
        // D_e = 2: 3 <= 4 waives the topology change
        assert_eq!(judge(&oracle, &r).0, Outcome::Correct);
        assert_eq!(ceil_micro(9, 25), 600_000);
    }

    #[test]
    fn edge_sum_rounds_every_edge_up() {
        let tri: IntShapes<i64> = vec![vec![vec![
            IntPoint::new(0, 0),
            IntPoint::new(3, 0),
            IntPoint::new(0, 4),
        ]]];
        // 3 + 5 + 4
        assert_eq!(edge_ceil_sum(&tri), Some(12));
        let sq: IntShapes<i64> = vec![vec![vec![
            IntPoint::new(0, 0),
            IntPoint::new(1, 1),
            IntPoint::new(0, 2),
            IntPoint::new(-1, 1),
        ]]];
        assert_eq!(edge_ceil_sum(&sq), Some(8));
        assert_eq!(scaled_hash(&tri, i64::MAX), None);
    }
}
