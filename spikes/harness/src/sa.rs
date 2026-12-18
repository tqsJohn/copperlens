//! S-A spike: measurement matrix (`sa`), one measurement per child process
//! (`run-once`), decision rules (`sa-decide`).
//!
//! Timed region of one sample: E6 polygonization (fresh cache) + coordinates
//! x S + Union (+ Difference when the layer has clear primitives); for the
//! stroke comparison: coordinates x S + `IntStrokeOffset::stroke`. Corpus
//! generation, hashes and areas are outside the timed region.
//!
//! D_obs of one record is the cumulative bound: over the boolean calls of the
//! sample, the sum over split-loop rounds of the largest displacement of a
//! split point from the line of the segment it splits (engine units, rounded
//! up to 1e-6). The largest single displacement is recorded next to it.

use crate::canon;
use crate::e6::{self, ChordReport, Discretizer};
use crate::engine::{boolean, solver_single};
use crate::runner::{self, Status};
use crate::trig::{self, Trig};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::Precision;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use i_overlay::mesh::int::arc::ArcOptions;
use i_overlay::mesh::int::stroke::offset::IntStrokeOffset;
use i_overlay::mesh::int::style::{IntLineCap, IntLineJoin, IntStrokeStyle};
use serde::{Deserialize, Serialize};
use spike_corpus::sa::{
    self as corpus, Family, Primitive, Resolution, ORIGIN_OFFSET_NM, STROKES_SEED,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// `writeln!` into a `String`, which cannot fail.
macro_rules! out {
    ($w:expr, $($arg:tt)*) => {
        writeln!($w, $($arg)*).expect("writing to a String cannot fail")
    };
}

pub const BUDGET_MS: u64 = 5_000;
pub const SCALES: [usize; 3] = [10_000, 100_000, 1_000_000];
pub const S_VALUES: [i64; 2] = [1, 1024];
pub const EPS_VALUES: [i64; 2] = [100, 50];
pub const STROKES_FAMILY: &str = "PaintedPourStrokes";
/// Scale used by rules 1, 2 and 4 (and the stroke count of rule 3).
pub const LARGE: usize = 1_000_000;
/// Repetitions per count-mode case (counts are deterministic; two runs check it).
pub const COUNT_REPS: usize = 2;
const MATRIX_TRIG: Trig = Trig::Q62Table;
const MAX_COORD: i64 = (1 << 62) - 1;
const BUILD_INSTRUMENTED: bool = cfg!(feature = "instrument");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Main matrix: E6 + Union + Difference, sized and polygonized at eps.
    UnionDifference,
    /// Rule 4: geometry sized at 100 nm, polygonized at 50 nm.
    Samegeom,
    /// 0.1 nm i64 control group: coordinates x 10, S = 1, eps = 100 nm.
    Res0p1,
    /// Rule 3: painted-pour strokes as E6 capsules + Union.
    StrokeE6,
    /// Rule 3: the same strokes through `IntStrokeOffset::stroke`.
    StrokeStroke,
    /// Rule 3 evidence only (not used by the decision): E6 after merging
    /// consecutive collinear strokes of one run into one capsule.
    StrokeE6Merged,
}

impl Op {
    pub const ALL: [Op; 6] = [
        Op::UnionDifference,
        Op::Samegeom,
        Op::Res0p1,
        Op::StrokeE6,
        Op::StrokeStroke,
        Op::StrokeE6Merged,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Op::UnionDifference => "e6_union_difference",
            Op::Samegeom => "e6_union_difference_samegeom",
            Op::Res0p1 => "e6_union_difference_res0p1",
            Op::StrokeE6 => "stroke_compare_e6",
            Op::StrokeStroke => "stroke_compare_stroke",
            Op::StrokeE6Merged => "stroke_compare_e6_merged",
        }
    }

    fn is_stroke(self) -> bool {
        matches!(self, Op::StrokeE6 | Op::StrokeStroke | Op::StrokeE6Merged)
    }

    pub fn from_name(name: &str) -> Option<Op> {
        Self::ALL.into_iter().find(|o| o.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Timing,
    Count,
}

impl Mode {
    fn parse(s: &str) -> Option<Mode> {
        match s {
            "timing" => Some(Mode::Timing),
            "count" => Some(Mode::Count),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Mode::Timing => "timing",
            Mode::Count => "count",
        }
    }

    fn check_build(self) -> Result<(), String> {
        let wanted = self == Mode::Count;
        if wanted == BUILD_INSTRUMENTED {
            return Ok(());
        }
        Err(format!(
            "--mode {} needs a build {} `--features instrument` (this build: instrument={})",
            self.name(),
            if wanted { "with" } else { "without" },
            BUILD_INSTRUMENTED
        ))
    }
}

/// One measurement case, written to a file for `run-once`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Case {
    pub spike: String,
    pub mode: String,
    pub family: String,
    pub scale: usize,
    pub s: i64,
    pub eps_nm: i64,
    pub size_eps_nm: i64,
    pub resolution: String,
    pub op: String,
    pub seed: u64,
    pub trig: String,
}

impl Case {
    pub fn file_name(&self) -> String {
        format!(
            "sa-{}-{}-{}-s{}-e{}-{}.json",
            self.mode, self.family, self.scale, self.s, self.eps_nm, self.op
        )
    }
}

/// Instrumentation summary of one sample.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountSummary {
    /// Largest number of repair rounds (split-loop iterations after the first)
    /// in one boolean call.
    pub repair_rounds: u32,
    pub repair_rounds_total: u32,
    pub repair_rounds_per_call: Vec<u32>,
    pub marks_per_round: Vec<u32>,
    /// Cumulative D_obs bound, engine units x 1e6 (rounded up).
    pub d_obs_units_micro: u64,
    /// Largest single displacement, engine units x 1e6 (rounded up).
    pub d_obs_event_max_units_micro: u64,
    pub rounded_events: u64,
    pub snapped_events: u64,
    pub snap_radius_increments: u32,
    pub max_snap_radius_sq: String,
}

/// Result line of one `run-once` child.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub elapsed_us: u64,
    pub input_edges: usize,
    pub shapes: usize,
    pub holes: usize,
    /// Twice the signed area in engine units squared; `None` on i128 overflow.
    pub area2: Option<String>,
    pub hash_ordered: String,
    pub hash_sorted: String,
    pub chord_max_nm_x1000: i64,
    pub capped_primitives: usize,
    pub skipped: Option<String>,
    pub counters: Option<CountSummary>,
}

/// One result file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub runner: String,
    pub mode: String,
    pub instrument: bool,
    pub rustc: String,
    pub cpu: String,
    pub family: String,
    pub scale: usize,
    pub input_edges: usize,
    pub s: i64,
    pub eps_nm: i64,
    pub op: String,
    pub size_eps_nm: i64,
    pub resolution: String,
    pub trig: String,
    pub seed: u64,
    pub samples_ms: Vec<f64>,
    pub samples_us: Vec<u64>,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p50_us: Option<u64>,
    pub p95_us: Option<u64>,
    pub peak_rss_kb: Option<u64>,
    pub shapes: usize,
    pub holes: usize,
    /// Area in nm^2 = area_nm2_num / area_den (exact rational).
    pub area_nm2_num: Option<String>,
    pub area_den: u64,
    pub hash_ordered: String,
    pub hash_sorted: String,
    pub deterministic: bool,
    pub repair_rounds: Option<u32>,
    pub repair_rounds_total: Option<u32>,
    pub repair_rounds_per_call: Option<Vec<u32>>,
    pub marks_per_round: Option<Vec<u32>>,
    pub d_obs_units: Option<String>,
    pub d_obs_units_micro: Option<u64>,
    pub d_obs_event_max_units_micro: Option<u64>,
    pub rounded_events: Option<u64>,
    pub snapped_events: Option<u64>,
    pub snap_radius_increments: Option<u32>,
    pub max_snap_radius_sq: Option<String>,
    pub chord_max_nm_x1000: i64,
    pub capped_primitives: usize,
    pub skipped: Option<String>,
    pub failures: Vec<String>,
}

impl Record {
    fn usable(&self) -> bool {
        self.failures.is_empty() && self.skipped.is_none() && self.p50_us.is_some()
    }
}

// ------------------------------------------------------------------- args

fn opt<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == key)?;
    args.get(i + 1).map(String::as_str)
}

fn flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

/// "1e4" / "1e6" / "25000".
fn parse_count(s: &str) -> Result<usize, String> {
    let bad = || format!("bad count {s:?}");
    match s.split_once(['e', 'E']) {
        Some((m, e)) => {
            let m: usize = m.parse().map_err(|_| bad())?;
            let e: u32 = e.parse().map_err(|_| bad())?;
            10usize
                .checked_pow(e)
                .and_then(|p| p.checked_mul(m))
                .ok_or_else(bad)
        }
        None => s.parse().map_err(|_| bad()),
    }
}

fn parse_list<T>(s: &str, f: impl Fn(&str) -> Result<T, String>) -> Result<Vec<T>, String> {
    s.split(',').map(|x| f(x.trim())).collect()
}

// -------------------------------------------------------------------- run

const RUN_USAGE: &str = "usage: sa --mode timing|count --out <dir> [--scales 1e4,1e5,1e6] \
[--stroke-scales <n,..> (default: --scales)] [--ops <op,..>] [--families <name,..>] [--s 1,1024] \
[--eps 100,50] [--reps <n>] [--timeout-s <n>]";

struct RunOptions {
    mode: Mode,
    out: PathBuf,
    scales: Vec<usize>,
    /// Stroke counts of the rule 3 comparison.
    stroke_scales: Vec<usize>,
    ops: Vec<Op>,
    families: Vec<Family>,
    /// Filters on the case fields `s` and `eps_nm`.
    s_values: Vec<i64>,
    eps_values: Vec<i64>,
    reps: Option<usize>,
    timeout: Duration,
}

fn run_options(args: &[String]) -> Result<RunOptions, String> {
    let mode = opt(args, "--mode")
        .and_then(Mode::parse)
        .ok_or("missing or bad --mode")?;
    let out = PathBuf::from(opt(args, "--out").ok_or("missing --out")?);
    let scales = match opt(args, "--scales") {
        Some(s) => parse_list(s, parse_count)?,
        None => SCALES.to_vec(),
    };
    let stroke_scales = match opt(args, "--stroke-scales") {
        Some(s) => parse_list(s, parse_count)?,
        None => scales.clone(),
    };
    let ints = |key: &str, all: &[i64]| -> Result<Vec<i64>, String> {
        match opt(args, key) {
            Some(s) => parse_list(s, |x| parse_count(x).map(|v| v as i64)),
            None => Ok(all.to_vec()),
        }
    };
    let s_values = ints("--s", &S_VALUES)?;
    let eps_values = ints("--eps", &EPS_VALUES)?;
    let ops = match opt(args, "--ops") {
        Some(s) => parse_list(s, |x| Op::from_name(x).ok_or(format!("unknown op {x}")))?,
        None => Op::ALL.to_vec(),
    };
    let families = match opt(args, "--families") {
        Some(s) => parse_list(s, |x| {
            Family::from_name(x).ok_or(format!("unknown family {x}"))
        })?,
        None => Family::ALL.to_vec(),
    };
    let reps = opt(args, "--reps").map(parse_count).transpose()?;
    let timeout_s = opt(args, "--timeout-s")
        .map(parse_count)
        .transpose()?
        .unwrap_or(3_600);
    Ok(RunOptions {
        mode,
        out,
        scales,
        stroke_scales,
        ops,
        families,
        s_values,
        eps_values,
        reps,
        timeout: Duration::from_secs(timeout_s as u64),
    })
}

fn matrix(o: &RunOptions) -> Vec<Case> {
    let mode = o.mode.name();
    let case = |family: &str,
                seed: u64,
                scale: usize,
                s: i64,
                eps: i64,
                size_eps: i64,
                res: Resolution,
                op: Op| Case {
        spike: "sa".into(),
        mode: mode.into(),
        family: family.into(),
        scale,
        s,
        eps_nm: eps,
        size_eps_nm: size_eps,
        resolution: res.name().into(),
        op: op.name().into(),
        seed,
        trig: MATRIX_TRIG.name().into(),
    };
    let mut v = Vec::new();
    for &scale in &o.scales {
        for &op in &o.ops {
            match op {
                Op::UnionDifference => {
                    for f in &o.families {
                        for s in S_VALUES {
                            for eps in EPS_VALUES {
                                v.push(case(
                                    f.name(),
                                    f.seed(),
                                    scale,
                                    s,
                                    eps,
                                    eps,
                                    Resolution::Nm1,
                                    op,
                                ));
                            }
                        }
                    }
                }
                Op::Samegeom => {
                    for f in &o.families {
                        for s in S_VALUES {
                            v.push(case(
                                f.name(),
                                f.seed(),
                                scale,
                                s,
                                50,
                                100,
                                Resolution::Nm1,
                                op,
                            ));
                        }
                    }
                }
                Op::Res0p1 => {
                    for f in &o.families {
                        v.push(case(
                            f.name(),
                            f.seed(),
                            scale,
                            1,
                            100,
                            100,
                            Resolution::Nm0_1,
                            op,
                        ));
                    }
                }
                Op::StrokeE6 | Op::StrokeStroke | Op::StrokeE6Merged => {}
            }
        }
    }
    for &n in &o.stroke_scales {
        for &op in o.ops.iter().filter(|op| op.is_stroke()) {
            for s in S_VALUES {
                for eps in EPS_VALUES {
                    v.push(case(
                        STROKES_FAMILY,
                        STROKES_SEED,
                        n,
                        s,
                        eps,
                        eps,
                        Resolution::Nm1,
                        op,
                    ));
                }
            }
        }
    }
    v.retain(|c| o.s_values.contains(&c.s) && o.eps_values.contains(&c.eps_nm));
    v
}

struct Env {
    runner: String,
    rustc: String,
    cpu: String,
}

impl Env {
    fn detect() -> Env {
        let runner = std::env::var("SPIKE_RUNNER").unwrap_or_else(|_| "local".into());
        let rustc = std::process::Command::new("rustc")
            .arg("-V")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".into());
        let cpu = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("model name"))
                    .and_then(|l| l.split_once(':'))
                    .map(|(_, v)| v.trim().to_string())
            })
            .unwrap_or_else(|| "unknown".into());
        Env { runner, rustc, cpu }
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let o = match run_options(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("sa: {e}\n{RUN_USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = o.mode.check_build() {
        eprintln!("sa: {e}");
        return ExitCode::from(2);
    }
    let exe = std::env::current_exe().expect("current executable path");
    let tmp = std::env::temp_dir().join(format!("spike-sa-{}", std::process::id()));
    std::fs::create_dir_all(&o.out).expect("create --out directory");
    std::fs::create_dir_all(&tmp).expect("create temporary directory");
    let env = Env::detect();
    let cases = matrix(&o);
    let mut failed = 0;
    for (i, case) in cases.iter().enumerate() {
        let reps = o.reps.unwrap_or(match (o.mode, case.scale >= LARGE) {
            (Mode::Count, _) => COUNT_REPS,
            (Mode::Timing, true) => 10,
            (Mode::Timing, false) => 30,
        });
        let rec = run_case(&exe, &tmp, case, reps, o.timeout, &env);
        if !rec.failures.is_empty() {
            failed += 1;
        }
        let path = o.out.join(case.file_name());
        let text = serde_json::to_string_pretty(&rec).expect("serialize record") + "\n";
        std::fs::write(&path, text).expect("write record");
        eprintln!(
            "[{}/{}] {} p50={} ms rss={} kB edges={}{}",
            i + 1,
            cases.len(),
            case.file_name(),
            rec.p50_ms.map_or("-".into(), |v| format!("{v:.3}")),
            rec.peak_rss_kb.map_or("-".into(), |v| v.to_string()),
            rec.input_edges,
            if rec.failures.is_empty() {
                String::new()
            } else {
                format!(" FAILED {:?}", rec.failures)
            }
        );
    }
    if let Err(e) = std::fs::remove_dir_all(&tmp) {
        eprintln!("sa: cannot remove {}: {e}", tmp.display());
    }
    if failed > 0 {
        eprintln!("sa: {failed} case(s) failed");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn run_case(
    exe: &Path,
    tmp: &Path,
    case: &Case,
    reps: usize,
    timeout: Duration,
    env: &Env,
) -> Record {
    let case_path = tmp.join("case.json");
    std::fs::write(
        &case_path,
        serde_json::to_string(case).expect("serialize case"),
    )
    .expect("write case file");
    let args = [
        exe.display().to_string(),
        "run-once".to_string(),
        case_path.display().to_string(),
    ];
    let mut samples = Vec::new();
    let mut failures = Vec::new();
    let mut peak_rss_kb: Option<u64> = None;
    for _ in 0..reps {
        let out = runner::run_subprocess(&args, &[], timeout);
        let sample = out
            .stdout
            .lines()
            .find_map(|l| l.strip_prefix("RESULT "))
            .and_then(|j| serde_json::from_str::<Sample>(j).ok());
        match (out.status, sample) {
            (Status::Exited(0), Some(s)) => {
                peak_rss_kb = peak_rss_kb.max(out.peak_rss_kb);
                let skipped = s.skipped.is_some();
                samples.push(s);
                if skipped {
                    break;
                }
            }
            (status, _) => {
                failures.push(format!("{status:?} after {} ms", out.wall_ms));
                break;
            }
        }
    }
    record(case, env, &samples, failures, peak_rss_kb)
}

fn nearest_rank(sorted: &[u64], p: usize) -> Option<u64> {
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

fn units_per_nm(resolution: &str) -> i64 {
    if resolution == Resolution::Nm0_1.name() {
        Resolution::Nm0_1.units_per_nm()
    } else {
        Resolution::Nm1.units_per_nm()
    }
}

fn micro_str(m: u64) -> String {
    format!("{}.{:06}", m / 1_000_000, m % 1_000_000)
}

fn record(
    case: &Case,
    env: &Env,
    samples: &[Sample],
    failures: Vec<String>,
    peak_rss_kb: Option<u64>,
) -> Record {
    let first = samples.first().cloned().unwrap_or_default();
    let us: Vec<u64> = if first.skipped.is_some() {
        Vec::new()
    } else {
        samples.iter().map(|s| s.elapsed_us).collect()
    };
    let mut sorted = us.clone();
    sorted.sort_unstable();
    let ms = |u: u64| u as f64 / 1000.0;
    let (p50, p95) = (nearest_rank(&sorted, 50), nearest_rank(&sorted, 95));
    let deterministic = samples.iter().all(|s| {
        s.hash_ordered == first.hash_ordered
            && s.counters == first.counters
            && s.input_edges == first.input_edges
    });
    let unit = (case.s * units_per_nm(&case.resolution)) as u64;
    let c = first.counters.clone();
    Record {
        runner: env.runner.clone(),
        mode: case.mode.clone(),
        instrument: BUILD_INSTRUMENTED,
        rustc: env.rustc.clone(),
        cpu: env.cpu.clone(),
        family: case.family.clone(),
        scale: case.scale,
        input_edges: first.input_edges,
        s: case.s,
        eps_nm: case.eps_nm,
        op: case.op.clone(),
        size_eps_nm: case.size_eps_nm,
        resolution: case.resolution.clone(),
        trig: case.trig.clone(),
        seed: case.seed,
        samples_ms: us.iter().map(|&u| ms(u)).collect(),
        samples_us: us,
        p50_ms: p50.map(ms),
        p95_ms: p95.map(ms),
        p50_us: p50,
        p95_us: p95,
        peak_rss_kb,
        shapes: first.shapes,
        holes: first.holes,
        area_nm2_num: first.area2.clone(),
        area_den: 2 * unit * unit,
        hash_ordered: first.hash_ordered.clone(),
        hash_sorted: first.hash_sorted.clone(),
        deterministic,
        repair_rounds: c.as_ref().map(|c| c.repair_rounds),
        repair_rounds_total: c.as_ref().map(|c| c.repair_rounds_total),
        repair_rounds_per_call: c.as_ref().map(|c| c.repair_rounds_per_call.clone()),
        marks_per_round: c.as_ref().map(|c| c.marks_per_round.clone()),
        d_obs_units: c.as_ref().map(|c| micro_str(c.d_obs_units_micro)),
        d_obs_units_micro: c.as_ref().map(|c| c.d_obs_units_micro),
        d_obs_event_max_units_micro: c.as_ref().map(|c| c.d_obs_event_max_units_micro),
        rounded_events: c.as_ref().map(|c| c.rounded_events),
        snapped_events: c.as_ref().map(|c| c.snapped_events),
        snap_radius_increments: c.as_ref().map(|c| c.snap_radius_increments),
        max_snap_radius_sq: c.as_ref().map(|c| c.max_snap_radius_sq.clone()),
        chord_max_nm_x1000: first.chord_max_nm_x1000,
        capped_primitives: first.capped_primitives,
        skipped: first.skipped,
        failures,
    }
}

// --------------------------------------------------------------- run-once

/// Child side: measures one case and prints `RESULT <json>` and `VmHWM:`.
pub fn run_once(case: Case) -> ExitCode {
    let mode = match Mode::parse(&case.mode) {
        Some(m) => m,
        None => {
            eprintln!("run-once: bad mode {:?}", case.mode);
            return ExitCode::from(2);
        }
    };
    if let Err(e) = mode.check_build() {
        eprintln!("run-once: {e}");
        return ExitCode::from(2);
    }
    match measure(&case) {
        Ok(sample) => {
            println!(
                "RESULT {}",
                serde_json::to_string(&sample).expect("serialize sample")
            );
            runner::print_vmhwm();
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("run-once: {e}");
            ExitCode::from(1)
        }
    }
}

fn trig_from_name(name: &str) -> Result<Trig, String> {
    Trig::ALL
        .into_iter()
        .find(|t| t.name() == name)
        .ok_or(format!("unknown trig {name}"))
}

/// Largest |coordinate| + radius over the primitives.
fn max_extent(prims: &[Primitive]) -> i64 {
    let ext = |p: &IntPoint<i64>, r: i64| p.x.abs().max(p.y.abs()).saturating_add(r);
    prims
        .iter()
        .map(|p| match p {
            Primitive::Track { a, b, r } => ext(a, *r).max(ext(b, *r)),
            Primitive::Circle { c, r } => ext(c, *r),
            Primitive::Annulus { c, r_out, .. } => ext(c, *r_out),
            Primitive::Region { pts } => pts.iter().map(|q| ext(q, 0)).max().unwrap_or(0),
        })
        .max()
        .unwrap_or(0)
}

type Measured = (IntShapes<i64>, Duration, usize, (ChordReport, usize));

fn measure(case: &Case) -> Result<Sample, String> {
    let op = Op::from_name(&case.op).ok_or(format!("unknown op {}", case.op))?;
    let trig = trig_from_name(&case.trig)?;
    let res = match case.resolution.as_str() {
        "nm1" => Resolution::Nm1,
        "nm0_1" => Resolution::Nm0_1,
        other => return Err(format!("unknown resolution {other}")),
    };
    let upn = res.units_per_nm();
    let (positive, clear) = match op {
        _ if op.is_stroke() => (
            corpus::painted_pour_strokes(case.scale, case.seed),
            Vec::new(),
        ),
        _ => {
            let family =
                Family::from_name(&case.family).ok_or(format!("unknown family {}", case.family))?;
            let sizing = Discretizer::new(case.size_eps_nm * upn, trig);
            let c = corpus::generate(
                family,
                case.scale,
                ORIGIN_OFFSET_NM,
                res,
                case.seed,
                &sizing,
            );
            (c.positive, c.clear)
        }
    };
    let bound = max_extent(&positive).max(max_extent(&clear));
    if bound.checked_mul(case.s).is_none_or(|v| v > MAX_COORD) {
        return Ok(Sample {
            skipped: Some(format!(
                "coordinate bound {bound} x S={} exceeds 2^62-1",
                case.s
            )),
            ..Sample::default()
        });
    }
    counters_reset();
    let (out, elapsed, input_edges, (chord, capped)) = match op {
        Op::StrokeStroke => stroke_path(&positive, case.s)?,
        Op::StrokeE6Merged => {
            let t0 = Instant::now();
            let merged = merge_collinear(&positive);
            let merge_time = t0.elapsed();
            let (out, elapsed, edges, chord) =
                e6_path(&merged, &clear, case.eps_nm * upn, trig, case.s);
            (out, merge_time + elapsed, edges, chord)
        }
        _ => e6_path(&positive, &clear, case.eps_nm * upn, trig, case.s),
    };
    let counters = counters_take();
    let (shapes, holes) = canon::counts(&out);
    Ok(Sample {
        elapsed_us: u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX),
        input_edges,
        shapes,
        holes,
        area2: canon::area_i128(&out).map(|a| a.to_string()),
        hash_ordered: canon::hex(&canon::hash_ordered(&out)),
        hash_sorted: canon::hex(&canon::hash_sorted(&out)),
        chord_max_nm_x1000: chord.actual_chord_nm_x1000,
        capped_primitives: capped,
        skipped: None,
        counters,
    })
}

/// Merges a track into the previous one when it continues it with the same
/// aperture in exactly the same direction (integer cross product 0, dot > 0).
fn merge_collinear(prims: &[Primitive]) -> Vec<Primitive> {
    let mut out: Vec<Primitive> = Vec::with_capacity(prims.len());
    for p in prims {
        if let (
            Some(Primitive::Track {
                a: a0,
                b: b0,
                r: r0,
            }),
            Primitive::Track { a, b, r },
        ) = (out.last_mut(), p)
        {
            let (u, v) = ((b0.x - a0.x, b0.y - a0.y), (b.x - a.x, b.y - a.y));
            let cross = u.0 as i128 * v.1 as i128 - u.1 as i128 * v.0 as i128;
            let dot = u.0 as i128 * v.0 as i128 + u.1 as i128 * v.1 as i128;
            if *r0 == *r && *b0 == *a && cross == 0 && dot > 0 {
                *b0 = *b;
                continue;
            }
        }
        out.push(p.clone());
    }
    out
}

fn polygonize(d: &Discretizer, prims: &[Primitive], s: i64) -> Vec<IntContour<i64>> {
    let mut out = Vec::with_capacity(prims.len());
    for p in prims {
        d.contours(p, &mut out);
    }
    if s != 1 {
        for p in out.iter_mut().flatten() {
            p.x *= s;
            p.y *= s;
        }
    }
    out
}

fn e6_path(positive: &[Primitive], clear: &[Primitive], eps: i64, trig: Trig, s: i64) -> Measured {
    let t0 = Instant::now();
    let d = Discretizer::new(eps, trig);
    let pos = polygonize(&d, positive, s);
    let clr = polygonize(&d, clear, s);
    let solver = solver_single(Precision::HIGH);
    let united = boolean(&pos, &[], OverlayRule::Union, solver);
    let out = if clr.is_empty() {
        united
    } else {
        let subj: Vec<IntContour<i64>> = united.into_iter().flatten().collect();
        boolean(&subj, &clr, OverlayRule::Difference, solver)
    };
    let elapsed = t0.elapsed();
    let edges = pos.iter().chain(&clr).map(Vec::len).sum();
    let chord = positive
        .iter()
        .chain(clear)
        .fold((ChordReport::EXACT, 0), |(m, n), p| {
            let r = d.report(p);
            (m.max(r), n + usize::from(r.capped_by_min_step))
        });
    (out, elapsed, edges, chord)
}

fn stroke_path(prims: &[Primitive], s: i64) -> Result<Measured, String> {
    let runs = corpus::track_polylines(prims);
    let r = runs.first().map(|(_, r)| *r).ok_or("empty stroke corpus")?;
    if runs.iter().any(|(_, ri)| *ri != r) {
        return Err("stroke corpus must use a single aperture".into());
    }
    let arc = ArcOptions {
        max_step: ArcOptions::MIN_STEP,
        ..ArcOptions::default()
    };
    let t0 = Instant::now();
    let paths: Vec<IntContour<i64>> = runs
        .iter()
        .map(|(p, _)| p.iter().map(|q| IntPoint::new(q.x * s, q.y * s)).collect())
        .collect();
    let style = IntStrokeStyle::new(2 * r * s)
        .start_cap(IntLineCap::Round(arc))
        .end_cap(IntLineCap::Round(arc))
        .line_join(IntLineJoin::Round(arc));
    let out = paths
        .stroke(&style, false)
        .map_err(|e| format!("stroke failed: {e:?}"))?;
    let elapsed = t0.elapsed();
    let edges = paths.iter().map(|p| p.len() - 1).sum();
    Ok((out, elapsed, edges, (ChordReport::EXACT, 0)))
}

#[cfg(feature = "instrument")]
fn counters_reset() {
    i_overlay::spike_counters::reset();
}

#[cfg(not(feature = "instrument"))]
fn counters_reset() {}

#[cfg(feature = "instrument")]
fn counters_take() -> Option<CountSummary> {
    let c = i_overlay::spike_counters::take();
    let per_call: Vec<u32> = c
        .rounds_per_call
        .iter()
        .map(|n| n.saturating_sub(1))
        .collect();
    let cumulative = c
        .round_d_obs_sq
        .iter()
        .map(|&(n, d)| ceil_micro(n, d))
        .fold(0u64, u64::saturating_add);
    Some(CountSummary {
        repair_rounds: per_call.iter().copied().max().unwrap_or(0),
        repair_rounds_total: c.repair_rounds,
        repair_rounds_per_call: per_call,
        marks_per_round: c.marks_per_round,
        d_obs_units_micro: cumulative,
        d_obs_event_max_units_micro: ceil_micro(c.d_obs_sq_num, c.d_obs_sq_den),
        rounded_events: c.rounded_events,
        snapped_events: c.snapped_events,
        snap_radius_increments: c.snap_radius_increments,
        max_snap_radius_sq: c.max_snap_radius_sq.to_string(),
    })
}

#[cfg(not(feature = "instrument"))]
fn counters_take() -> Option<CountSummary> {
    None
}

/// ceil(sqrt(num / den) * 1e6): the smallest m with m^2 * den >= num * 1e12;
/// 0 when `den == 0` (no event).
#[cfg(any(test, feature = "instrument"))]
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

// ------------------------------------------------------------ corpus-hash

/// Prints the SHA-256 of every generated family at one scale.
pub fn corpus_hash(args: &[String]) -> ExitCode {
    let parsed = (|| -> Result<(usize, i64), String> {
        let scale = opt(args, "--scale")
            .map(parse_count)
            .transpose()?
            .unwrap_or(10_000);
        let eps = opt(args, "--eps")
            .map(parse_count)
            .transpose()?
            .unwrap_or(100) as i64;
        Ok((scale, eps))
    })();
    let (scale, eps) = match parsed {
        Ok(v) => v,
        Err(e) => {
            eprintln!("corpus-hash: {e}\nusage: corpus-hash [--scale 1e4] [--eps 100]");
            return ExitCode::from(2);
        }
    };
    let model = Discretizer::new(eps, MATRIX_TRIG);
    for f in Family::ALL {
        let c = corpus::generate(
            f,
            scale,
            ORIGIN_OFFSET_NM,
            Resolution::Nm1,
            f.seed(),
            &model,
        );
        let edges: usize = c
            .positive
            .iter()
            .chain(&c.clear)
            .map(|p| model.edges(p))
            .sum();
        println!(
            "{} {} {} edges={} positive={} clear={}",
            f.name(),
            scale,
            canon::hex(&canon::hash_corpus(&c)),
            edges,
            c.positive.len(),
            c.clear.len()
        );
    }
    let strokes = corpus::LayerCorpus {
        positive: corpus::painted_pour_strokes(scale, STROKES_SEED),
        clear: Vec::new(),
    };
    println!(
        "{} {} {} strokes={} runs={}",
        STROKES_FAMILY,
        scale,
        canon::hex(&canon::hash_corpus(&strokes)),
        strokes.positive.len(),
        corpus::track_polylines(&strokes.positive).len()
    );
    ExitCode::SUCCESS
}

// ----------------------------------------------------------------- decide

const DECIDE_USAGE: &str = "usage: sa-decide --results <dir> (--e6-opt-days <n> | --print-d-obs | \
--measurements [--e6-opt-days <n>] [--criterion <target/criterion>])";

pub fn decide(args: &[String]) -> ExitCode {
    let Some(dir) = opt(args, "--results") else {
        eprintln!("sa-decide: missing --results\n{DECIDE_USAGE}");
        return ExitCode::from(2);
    };
    let days = match opt(args, "--e6-opt-days")
        .map(str::parse::<f64>)
        .transpose()
    {
        Ok(d) => d,
        Err(e) => {
            eprintln!("sa-decide: bad --e6-opt-days: {e}");
            return ExitCode::from(2);
        }
    };
    let result = Results::load(Path::new(dir)).and_then(|r| {
        let runners: std::collections::BTreeSet<&str> = r.recs.iter().map(|x| x.runner.as_str()).collect();
        if runners.iter().any(|x| *x != "github-ubuntu-latest") {
            eprintln!("sa-decide: warning: records from runner(s) {runners:?}; the Decision must use github-ubuntu-latest data");
        }
        if flag(args, "--print-d-obs") {
            print_d_obs(&r)
        } else if flag(args, "--measurements") {
            measurements(&r, days, opt(args, "--criterion").map(Path::new))
        } else {
            match days {
                Some(d) => decision(&r, d).map(|x| x.lines()),
                None => Err(format!("missing --e6-opt-days\n{DECIDE_USAGE}")),
            }
        }
    });
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sa-decide: {e}");
            ExitCode::from(1)
        }
    }
}

struct Results {
    recs: Vec<Record>,
}

impl Results {
    fn load(dir: &Path) -> Result<Results, String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut names: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.starts_with("sa-") && name.ends_with(".json")
            })
            .collect();
        names.sort();
        let mut recs = Vec::new();
        for p in names {
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            recs.push(serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?);
        }
        if recs.is_empty() {
            return Err(format!("no sa-*.json records in {}", dir.display()));
        }
        Ok(Results { recs })
    }

    fn timing(&self, op: Op, family: &str, scale: usize, s: i64, eps: i64) -> Option<&Record> {
        self.recs.iter().find(|r| {
            !r.instrument
                && r.mode == "timing"
                && r.op == op.name()
                && r.family == family
                && r.scale == scale
                && r.s == s
                && r.eps_nm == eps
                && r.usable()
        })
    }

    fn p50(&self, op: Op, family: &str, scale: usize, s: i64, eps: i64) -> Result<u64, String> {
        let r = self.timing(op, family, scale, s, eps).ok_or(format!(
            "missing timing record {} {family} {scale} s{s} e{eps}",
            op.name()
        ))?;
        Ok(r.p50_us.unwrap_or(0))
    }

    fn counts(&self) -> impl Iterator<Item = &Record> + '_ {
        self.recs.iter().filter(|r| {
            r.instrument && r.mode == "count" && r.failures.is_empty() && r.skipped.is_none()
        })
    }

    /// Largest cumulative D_obs (micro units) over the main-matrix count records at `s`.
    fn d_obs_micro(&self, s: i64) -> Result<u64, String> {
        let mut best: Option<u64> = None;
        for r in self
            .counts()
            .filter(|r| r.op == Op::UnionDifference.name() && r.s == s)
        {
            let d = r
                .d_obs_units_micro
                .ok_or(format!("{} {} lacks d_obs", r.family, r.scale))?;
            best = Some(best.map_or(d, |b| b.max(d)));
        }
        best.ok_or(format!(
            "no count records for {} at S={s}",
            Op::UnionDifference.name()
        ))
    }
}

/// `num / den` kept exact for the 1.2x and 2x comparisons.
#[derive(Debug, Clone, Copy)]
struct Frac(u64, u64);

impl Frac {
    fn gt(self, o: Frac) -> bool {
        self.0 as u128 * o.1 as u128 > o.0 as u128 * self.1 as u128
    }
    fn at_most(self, n: u64, d: u64) -> bool {
        !self.gt(Frac(n, d))
    }
    fn show(self) -> String {
        if self.1 == 0 {
            return "-".into();
        }
        format!("{:.3}", self.0 as f64 / self.1 as f64)
    }
}

struct Decision {
    scale_s: i64,
    scale_rule_met: bool,
    d_obs_micro: [u64; 2],
    time_ratio_1024: (Frac, String),
    eps: i64,
    eps_ratio: (Frac, String),
    i64_ms: u64,
    i64_worst: String,
    e6_ratio: Frac,
    stroke_scale: usize,
    opt_days: f64,
    e6_flipped: bool,
    k_max: u32,
}

impl Decision {
    fn lines(&self) -> String {
        format!(
            "BUDGET_MS={BUDGET_MS}\nI64_1E6_P50_MS={}\nD3_ENGINE={}\nSCALE_S={}\nE6={}\nEPSILON_NM={}\nREPAIR_ROUNDS_K_MAX={}\n",
            self.i64_ms,
            if self.i64_ms <= BUDGET_MS { "i64" } else { "reevaluate" },
            self.scale_s,
            if self.e6_flipped { "flipped" } else { "adopted" },
            self.eps,
            self.k_max
        )
    }
}

fn max_ratio(
    items: impl Iterator<Item = Result<(Frac, String), String>>,
) -> Result<(Frac, String), String> {
    let mut best: Option<(Frac, String)> = None;
    for it in items {
        let (f, who) = it?;
        if best.as_ref().is_none_or(|(b, _)| f.gt(*b)) {
            best = Some((f, who));
        }
    }
    best.ok_or("no ratios".into())
}

/// Rule 2: smallest S in {1, 1024} with D_obs / S <= 1 nm and p50(S) <= 1.2 x p50(S=1).
fn scale_rule(r: &Results) -> Result<(i64, bool, [u64; 2], (Frac, String)), String> {
    let d = [r.d_obs_micro(1)?, r.d_obs_micro(1024)?];
    let time = max_ratio(Family::ALL.into_iter().flat_map(|f| {
        EPS_VALUES.map(|eps| {
            let base = r.p50(Op::UnionDifference, f.name(), LARGE, 1, eps)?;
            let big = r.p50(Op::UnionDifference, f.name(), LARGE, 1024, eps)?;
            Ok((Frac(big, base), format!("{} e{eps}", f.name())))
        })
    }))?;
    let nm_ok = |micro: u64, s: i64| micro as u128 <= s as u128 * 1_000_000;
    let (s, met) = if nm_ok(d[0], 1) {
        (1, true)
    } else if nm_ok(d[1], 1024) && time.0.at_most(12, 10) {
        (1024, true)
    } else if d[0] as u128 * 1024 <= d[1] as u128 {
        (1, false)
    } else {
        (1024, false)
    };
    Ok((s, met, d, time))
}

/// Rule 4 at S: max over families of p50(eps 50, same geometry) / p50(eps 100).
fn eps_rule(r: &Results, s: i64) -> Result<(i64, (Frac, String)), String> {
    let ratio = max_ratio(Family::ALL.into_iter().map(|f| {
        let fine = r.p50(Op::Samegeom, f.name(), LARGE, s, 50)?;
        let base = r.p50(Op::UnionDifference, f.name(), LARGE, s, 100)?;
        Ok((Frac(fine, base), f.name().to_string()))
    }))?;
    Ok((if ratio.0.at_most(12, 10) { 50 } else { 100 }, ratio))
}

/// Largest stroke count with both stroke-comparison records at (s, eps).
fn stroke_scale(r: &Results, s: i64, eps: i64) -> Result<usize, String> {
    r.recs
        .iter()
        .filter(|x| x.op == Op::StrokeE6.name() && x.s == s && x.eps_nm == eps)
        .map(|x| x.scale)
        .filter(|&n| {
            r.timing(Op::StrokeE6, STROKES_FAMILY, n, s, eps).is_some()
                && r.timing(Op::StrokeStroke, STROKES_FAMILY, n, s, eps)
                    .is_some()
        })
        .max()
        .ok_or(format!("no stroke comparison pair at s{s} e{eps}"))
}

fn decision(r: &Results, opt_days: f64) -> Result<Decision, String> {
    let (scale_s, scale_rule_met, d_obs_micro, time_ratio_1024) = scale_rule(r)?;
    let (eps, eps_ratio) = eps_rule(r, scale_s)?;
    let (worst_us, i64_worst) = Family::ALL
        .into_iter()
        .map(|f| {
            Ok((
                r.p50(Op::UnionDifference, f.name(), LARGE, scale_s, eps)?,
                f.name().to_string(),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?
        .into_iter()
        .max_by_key(|(us, _)| *us)
        .ok_or("no families")?;
    let n = stroke_scale(r, scale_s, eps)?;
    let e6_ratio = Frac(
        r.p50(Op::StrokeE6, STROKES_FAMILY, n, scale_s, eps)?,
        r.p50(Op::StrokeStroke, STROKES_FAMILY, n, scale_s, eps)?,
    );
    let k_max = r
        .counts()
        .filter_map(|x| x.repair_rounds)
        .max()
        .ok_or("no count records with repair_rounds")?;
    Ok(Decision {
        scale_s,
        scale_rule_met,
        d_obs_micro,
        time_ratio_1024,
        eps,
        eps_ratio,
        i64_ms: worst_us.div_ceil(1000),
        i64_worst,
        e6_ratio,
        stroke_scale: n,
        opt_days,
        e6_flipped: e6_ratio.gt(Frac(2, 1)) && opt_days > 2.0,
        k_max,
    })
}

fn print_d_obs(r: &Results) -> Result<String, String> {
    let (s, ..) = scale_rule(r)?;
    let micro = r.d_obs_micro(s)?;
    Ok(format!(
        "D_OBS_PER_S_NM_CEIL={}\n",
        (micro as u128).div_ceil(s as u128 * 1_000_000)
    ))
}

// ----------------------------------------------------------- measurements

fn mb(kb: Option<u64>) -> String {
    kb.map_or("-".into(), |k| format!("{:.0}", k as f64 / 1024.0))
}

fn ms3(us: Option<u64>) -> String {
    us.map_or("-".into(), |u| format!("{:.1}", u as f64 / 1000.0))
}

fn nm_from_micro(micro: u64, unit_per_nm: i64) -> String {
    format!("{:.6}", micro as f64 / 1e6 / unit_per_nm as f64)
}

/// Markdown body for the report's Measurements section.
fn measurements(
    r: &Results,
    opt_days: Option<f64>,
    criterion: Option<&Path>,
) -> Result<String, String> {
    let mut o = String::new();
    let w = &mut o;
    let timing: Vec<&Record> = r
        .recs
        .iter()
        .filter(|x| !x.instrument && x.mode == "timing")
        .collect();
    let counts: Vec<&Record> = r.counts().collect();
    let runners: std::collections::BTreeSet<&str> =
        r.recs.iter().map(|x| x.runner.as_str()).collect();
    let rustcs: std::collections::BTreeSet<&str> =
        r.recs.iter().map(|x| x.rustc.as_str()).collect();
    let cpus: std::collections::BTreeSet<&str> = r.recs.iter().map(|x| x.cpu.as_str()).collect();
    let failed: Vec<String> = r
        .recs
        .iter()
        .filter(|x| !x.failures.is_empty() || x.skipped.is_some())
        .map(|x| {
            format!(
                "{}/{}/{}/s{}/e{}/{}",
                x.mode, x.family, x.scale, x.s, x.eps_nm, x.op
            )
        })
        .collect();
    out!(
        w,
        "记录：timing {} 个，count {} 个；runner {:?}；rustc {:?}；CPU {:?}。",
        timing.len(),
        counts.len(),
        runners,
        rustcs,
        cpus
    );
    out!(
        w,
        "失败或跳过的记录：{}。\n",
        if failed.is_empty() {
            "无".to_string()
        } else {
            failed.join(", ")
        }
    );

    // Main matrix.
    out!(
        w,
        "### 主矩阵 e6_union_difference（timing，p50 / p95 为 nearest-rank）\n"
    );
    out!(
        w,
        "| 族 | 规模 | S | ε nm | 输入边 | p50 ms | p95 ms | 峰值 RSS MB | 形状 | 洞 |"
    );
    out!(w, "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for scale in SCALES {
        for f in Family::ALL {
            for s in S_VALUES {
                for eps in EPS_VALUES {
                    if let Some(x) = r.timing(Op::UnionDifference, f.name(), scale, s, eps) {
                        out!(
                            w,
                            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                            f.name(),
                            scale,
                            s,
                            eps,
                            x.input_edges,
                            ms3(x.p50_us),
                            ms3(x.p95_us),
                            mb(x.peak_rss_kb),
                            x.shapes,
                            x.holes
                        );
                    }
                }
            }
        }
    }

    // Rule 2.
    out!(w, "\n### 规则 ② 数据（S）\n");
    match scale_rule(r) {
        Ok((s, met, d, time)) => {
            out!(
                w,
                "| S | max D_obs 累积界（单位） | D_obs/S nm | max 单次位移（单位） |"
            );
            out!(w, "|---:|---:|---:|---:|");
            for (i, sv) in S_VALUES.into_iter().enumerate() {
                let ev = counts
                    .iter()
                    .filter(|x| x.op == Op::UnionDifference.name() && x.s == sv)
                    .filter_map(|x| x.d_obs_event_max_units_micro)
                    .max()
                    .unwrap_or(0);
                out!(
                    w,
                    "| {sv} | {} | {} | {} |",
                    micro_str(d[i]),
                    nm_from_micro(d[i], sv),
                    micro_str(ev)
                );
            }
            out!(
                w,
                "\n1e6 规模 p50(S=1024)/p50(S=1) 最大值 {}（{}）；规则成立：{}；SCALE_S={s}。\n",
                time.0.show(),
                time.1,
                met
            );
            out!(w, "| 族 | ε nm | p50 S=1 ms | p50 S=1024 ms | 比值 |");
            out!(w, "|---|---:|---:|---:|---:|");
            for f in Family::ALL {
                for eps in EPS_VALUES {
                    let a = r
                        .timing(Op::UnionDifference, f.name(), LARGE, 1, eps)
                        .and_then(|x| x.p50_us);
                    let b = r
                        .timing(Op::UnionDifference, f.name(), LARGE, 1024, eps)
                        .and_then(|x| x.p50_us);
                    let ratio = a.zip(b).map_or("-".into(), |(a, b)| Frac(b, a).show());
                    out!(
                        w,
                        "| {} | {eps} | {} | {} | {ratio} |",
                        f.name(),
                        ms3(a),
                        ms3(b)
                    );
                }
            }
        }
        Err(e) => {
            out!(w, "（缺数据：{e}）");
        }
    }
    let chosen = scale_rule(r).ok().map(|x| x.0);

    // Rule 4.
    if let Some(s) = chosen {
        out!(w, "\n### 规则 ④ 数据（ε，S={s}，同一几何）\n");
        out!(
            w,
            "| 族 | 规模 | 输入边 ε=100 | p50 ε=100 ms | 输入边 ε=50 | p50 ε=50 ms | 比值 |"
        );
        out!(w, "|---|---:|---:|---:|---:|---:|---:|");
        for scale in SCALES {
            for f in Family::ALL {
                let a = r.timing(Op::UnionDifference, f.name(), scale, s, 100);
                let b = r.timing(Op::Samegeom, f.name(), scale, s, 50);
                if let (Some(a), Some(b)) = (a, b) {
                    let ratio = Frac(b.p50_us.unwrap_or(0), a.p50_us.unwrap_or(0)).show();
                    out!(
                        w,
                        "| {} | {scale} | {} | {} | {} | {} | {ratio} |",
                        f.name(),
                        a.input_edges,
                        ms3(a.p50_us),
                        b.input_edges,
                        ms3(b.p50_us)
                    );
                }
            }
        }
        if let Ok((eps, ratio)) = eps_rule(r, s) {
            out!(
                w,
                "\n1e6 最大比值 {}（{}）→ EPSILON_NM={eps}。",
                ratio.0.show(),
                ratio.1
            );
        }
    }

    // Rule 3.
    out!(
        w,
        "\n### 规则 ③ 数据（PaintedPourStrokes：E6 胶囊 + Union 对 IntStrokeOffset::stroke）\n"
    );
    out!(w, "| stroke 条数 | S | ε nm | E6 输入边 | E6 p50 ms | E6 RSS MB | stroke p50 ms | stroke RSS MB | 比值 E6/stroke | 合并原型输入边 | 合并原型 p50 ms | 比值 合并/stroke |");
    out!(
        w,
        "|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    );
    let mut stroke_scales: Vec<usize> = timing
        .iter()
        .filter(|x| x.family == STROKES_FAMILY)
        .map(|x| x.scale)
        .collect();
    stroke_scales.sort_unstable();
    stroke_scales.dedup();
    for n in stroke_scales {
        for s in S_VALUES {
            for eps in EPS_VALUES {
                let a = r.timing(Op::StrokeE6, STROKES_FAMILY, n, s, eps);
                let b = r.timing(Op::StrokeStroke, STROKES_FAMILY, n, s, eps);
                if let (Some(a), Some(b)) = (a, b) {
                    let ratio = Frac(a.p50_us.unwrap_or(0), b.p50_us.unwrap_or(0)).show();
                    let m = r.timing(Op::StrokeE6Merged, STROKES_FAMILY, n, s, eps);
                    let (m_edges, m_p50, m_ratio) =
                        m.map_or(("-".into(), "-".into(), "-".into()), |m| {
                            (
                                m.input_edges.to_string(),
                                ms3(m.p50_us),
                                Frac(m.p50_us.unwrap_or(0), b.p50_us.unwrap_or(0)).show(),
                            )
                        });
                    out!(w, "| {n} | {s} | {eps} | {} | {} | {} | {} | {} | {ratio} | {m_edges} | {m_p50} | {m_ratio} |", a.input_edges, ms3(a.p50_us), mb(a.peak_rss_kb), ms3(b.p50_us), mb(b.peak_rss_kb));
                }
            }
        }
    }
    if let Some(days) = opt_days {
        match decision(r, days) {
            Ok(d) => {
                out!(w, "\n### 判定输入汇总\n");
                out!(
                    w,
                    "- 规则 ①：S={}、ε={} nm、1e6 下各族 p50 最大 {} ms（{}）。",
                    d.scale_s,
                    d.eps,
                    d.i64_ms,
                    d.i64_worst
                );
                out!(w, "- 规则 ②：D_obs 累积界 S=1 为 {} 单位、S=1024 为 {} 单位；p50 比 S=1024/S=1 最大 {}（{}）；规则成立：{}。", micro_str(d.d_obs_micro[0]), micro_str(d.d_obs_micro[1]), d.time_ratio_1024.0.show(), d.time_ratio_1024.1, d.scale_rule_met);
                out!(w, "- 规则 ③：{} 条 stroke、S={}、ε={} nm 下 E6/stroke = {}；偏移轮廓优化估算 {} 人日。", d.stroke_scale, d.scale_s, d.eps, d.e6_ratio.show(), d.opt_days);
                out!(
                    w,
                    "- 规则 ④：ε=50 / ε=100 最大比值 {}（{}）。",
                    d.eps_ratio.0.show(),
                    d.eps_ratio.1
                );
            }
            Err(e) => {
                out!(w, "\n（判定输入不全：{e}）");
            }
        }
    }

    // 0.1 nm control group.
    out!(w, "\n### 0.1 nm i64 对照组（坐标 ×10，S=1，ε=100 nm）\n");
    out!(w, "| 族 | 规模 | p50 1 nm ms | p50 0.1 nm ms | 比值 |");
    out!(w, "|---|---:|---:|---:|---:|");
    for scale in SCALES {
        for f in Family::ALL {
            let a = r.timing(Op::UnionDifference, f.name(), scale, 1, 100);
            let b = r.timing(Op::Res0p1, f.name(), scale, 1, 100);
            if let (Some(a), Some(b)) = (a, b) {
                out!(
                    w,
                    "| {} | {scale} | {} | {} | {} |",
                    f.name(),
                    ms3(a.p50_us),
                    ms3(b.p50_us),
                    Frac(b.p50_us.unwrap_or(0), a.p50_us.unwrap_or(0)).show()
                );
            }
        }
    }

    // K distribution.
    out!(w, "\n### 修复轮数 K 与 mark 数（count 记录）\n");
    let mut k_rec: BTreeMap<u32, usize> = BTreeMap::new();
    let mut k_call: BTreeMap<u32, usize> = BTreeMap::new();
    for x in &counts {
        if let Some(k) = x.repair_rounds {
            *k_rec.entry(k).or_default() += 1;
        }
        for &k in x.repair_rounds_per_call.iter().flatten() {
            *k_call.entry(k).or_default() += 1;
        }
    }
    let hist = |m: &BTreeMap<u32, usize>| {
        m.iter()
            .map(|(k, n)| format!("K={k}: {n}"))
            .collect::<Vec<_>>()
            .join("，")
    };
    out!(
        w,
        "- 每条记录（取该样本各次布尔调用的最大 K）：{}",
        hist(&k_rec)
    );
    out!(w, "- 每次布尔调用：{}", hist(&k_call));
    out!(w, "\n| op | 族 | 规模 | S | ε nm | K（各次调用） | 每轮 mark 数 | 取整事件 | 吸附事件 | D_obs 累积界（单位） |");
    out!(w, "|---|---|---:|---:|---:|---|---|---:|---:|---:|");
    for x in &counts {
        if x.scale != LARGE {
            continue;
        }
        out!(
            w,
            "| {} | {} | {} | {} | {} | {:?} | {:?} | {} | {} | {} |",
            x.op,
            x.family,
            x.scale,
            x.s,
            x.eps_nm,
            x.repair_rounds_per_call.clone().unwrap_or_default(),
            x.marks_per_round.clone().unwrap_or_default(),
            x.rounded_events.unwrap_or(0),
            x.snapped_events.unwrap_or(0),
            x.d_obs_units.clone().unwrap_or_default()
        );
    }

    // Equivalence.
    out!(w, "\n### 输出等价性\n");
    let (mut same, mut diff, mut missing) = (0, 0, 0);
    for t in &timing {
        match counts.iter().find(|c| {
            c.family == t.family
                && c.scale == t.scale
                && c.s == t.s
                && c.eps_nm == t.eps_nm
                && c.op == t.op
        }) {
            Some(c) if c.hash_sorted == t.hash_sorted => same += 1,
            Some(_) => diff += 1,
            None => missing += 1,
        }
    }
    let nondet: Vec<String> = r
        .recs
        .iter()
        .filter(|x| !x.deterministic)
        .map(|x| {
            format!(
                "{}/{}/{}/s{}/e{}/{}",
                x.mode, x.family, x.scale, x.s, x.eps_nm, x.op
            )
        })
        .collect();
    out!(
        w,
        "- timing 与 count 构建的 hash_sorted：相同 {same}，不同 {diff}，无对应记录 {missing}。"
    );
    out!(
        w,
        "- 同一用例多个子进程的 hash_ordered 与计数逐字节一致：{}。",
        if nondet.is_empty() {
            "全部一致".to_string()
        } else {
            format!("不一致 {:?}", nondet)
        }
    );
    out!(
        w,
        "\n| 族 | ε nm | 形状/洞 S=1 | 形状/洞 S=1024 | 面积相对差（S² 还原后，ppb） |"
    );
    out!(w, "|---|---:|---|---|---:|");
    for f in Family::ALL {
        for eps in EPS_VALUES {
            let a = r.timing(Op::UnionDifference, f.name(), LARGE, 1, eps);
            let b = r.timing(Op::UnionDifference, f.name(), LARGE, 1024, eps);
            if let (Some(a), Some(b)) = (a, b) {
                let ppb = area_ppb(a, b).unwrap_or_else(|| "-".into());
                out!(
                    w,
                    "| {} | {eps} | {}/{} | {}/{} | {ppb} |",
                    f.name(),
                    a.shapes,
                    a.holes,
                    b.shapes,
                    b.holes
                );
            }
        }
    }

    // Trig candidates and E6 chord heights.
    out!(w, "\n### 三角候选（1/1024 圈网格，Q62）\n");
    out!(
        w,
        "| 候选 | max\\|c²+s²−1\\|（Q62 单位） | 约为 2^x | 内接违例数（{} 个半径 × 1024 角） |",
        trig::TEST_RADII.len()
    );
    out!(w, "|---|---:|---:|---:|");
    for t in Trig::ALL {
        let u = trig::unit_error(t);
        let log2 = if u.max_abs_c2s2_minus_1_q62 == 0 {
            "0".to_string()
        } else {
            format!(
                "2^{}",
                128 - u.max_abs_c2s2_minus_1_q62.leading_zeros() as i32 - 1 - 62
            )
        };
        out!(
            w,
            "| {} | {} | {log2} | {} |",
            t.name(),
            u.max_abs_c2s2_minus_1_q62,
            u.inscribed_violations
        );
    }
    out!(
        w,
        "\nQ62 字面量表与 i128 级数重算结果一致：{}。",
        trig::q62_series_table() == trig::table(Trig::Q62Table)
    );
    out!(
        w,
        "\n| 光圈 | ε nm | 边数 | 步长（1/1024 圈） | 实际弦高 nm | MIN_STEP 封顶 |"
    );
    out!(w, "|---|---:|---:|---:|---:|---|");
    let origin = IntPoint::new(0, 0);
    for eps in EPS_VALUES {
        for rad in [
            50_000i64, 100_000, 200_000, 1_000_000, 5_000_000, 21_000_000, 30_000_000,
        ] {
            let (c, rep) = e6::circle_flash(origin, rad, eps, MATRIX_TRIG);
            out!(
                w,
                "| 圆 r={} µm | {eps} | {} | {} | {:.3} | {} |",
                rad / 1000,
                c.len(),
                rep.step_bits >> 22,
                rep.actual_chord_nm_x1000 as f64 / 1000.0,
                rep.capped_by_min_step
            );
        }
        let (c, rep) = e6::capsule(origin, IntPoint::new(250_000, 0), 100_000, eps, MATRIX_TRIG);
        out!(
            w,
            "| 胶囊 r=100 µm 长 250 µm | {eps} | {} | {} | {:.3} | {} |",
            c.len(),
            rep.step_bits >> 22,
            rep.actual_chord_nm_x1000 as f64 / 1000.0,
            rep.capped_by_min_step
        );
        let (sh, rep) = e6::annulus(origin, 300_000, 150_000, eps, MATRIX_TRIG);
        out!(
            w,
            "| 环 300/150 µm | {eps} | {} | {} | {:.3} | {} |",
            sh.iter().map(Vec::len).sum::<usize>(),
            rep.step_bits >> 22,
            rep.actual_chord_nm_x1000 as f64 / 1000.0,
            rep.capped_by_min_step
        );
    }
    let capped: usize = r.recs.iter().map(|x| x.capped_primitives).sum();
    let chord_max = r
        .recs
        .iter()
        .filter(|x| x.resolution == Resolution::Nm1.name())
        .map(|x| x.chord_max_nm_x1000)
        .max()
        .unwrap_or(0);
    out!(
        w,
        "\n全部记录中 MIN_STEP 封顶的图元 {capped} 个；1 nm 分辨率记录的最大实际弦高 {:.3} nm。",
        chord_max as f64 / 1000.0
    );

    if let Some(dir) = criterion {
        out!(
            w,
            "\n### criterion 基准（本机，p50 / p95 为每次迭代时间的 nearest-rank）\n"
        );
        out!(w, "| 基准 | 样本数 | p50 ms | p95 ms |");
        out!(w, "|---|---:|---:|---:|");
        for (name, n, p50, p95) in criterion_summary(dir)? {
            out!(w, "| {name} | {n} | {p50:.3} | {p95:.3} |");
        }
    }
    Ok(o)
}

/// |A(1024) / 2^20 - A(1)| / A(1) in parts per billion.
fn area_ppb(a: &Record, b: &Record) -> Option<String> {
    let a1: i128 = a.area_nm2_num.as_ref()?.parse().ok()?;
    let a2: i128 = b.area_nm2_num.as_ref()?.parse().ok()?;
    let k = (b.area_den / a.area_den) as i128;
    let base = a1.checked_mul(k)?;
    let diff = (a2 - base).abs();
    Some(format!("{:.3}", diff as f64 * 1e9 / base as f64))
}

#[derive(Deserialize)]
struct CriterionSample {
    iters: Vec<f64>,
    times: Vec<f64>,
}

/// (benchmark, samples, p50 ms, p95 ms) from `<dir>/**/new/sample.json`.
fn criterion_summary(dir: &Path) -> Result<Vec<(String, usize, f64, f64)>, String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)
            .map_err(|e| format!("{}: {e}", d.display()))?
            .flatten()
        {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.ends_with("new/sample.json") {
                found.push(p);
            }
        }
    }
    found.sort();
    let mut out = Vec::new();
    for p in found {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let s: CriterionSample =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut per_iter: Vec<f64> = s
            .times
            .iter()
            .zip(&s.iters)
            .map(|(t, i)| t / i / 1e6)
            .collect();
        per_iter.sort_by(f64::total_cmp);
        let pick = |q: usize| per_iter[(q * per_iter.len()).div_ceil(100).max(1) - 1];
        let name = p
            .strip_prefix(dir)
            .unwrap_or(&p)
            .parent()
            .and_then(Path::parent)
            .map(|x| x.display().to_string())
            .unwrap_or_default();
        if !per_iter.is_empty() {
            out.push((name, per_iter.len(), pick(50), pick(95)));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_matches_the_protocol_indices() {
        let ten: Vec<u64> = (1..=10).collect();
        assert_eq!(
            (nearest_rank(&ten, 50), nearest_rank(&ten, 95)),
            (Some(5), Some(10))
        );
        let thirty: Vec<u64> = (1..=30).collect();
        assert_eq!(
            (nearest_rank(&thirty, 50), nearest_rank(&thirty, 95)),
            (Some(15), Some(29))
        );
        assert_eq!(nearest_rank(&[], 50), None);
    }

    #[test]
    fn ceil_micro_is_exact() {
        assert_eq!(ceil_micro(9, 25), 600_000);
        assert_eq!(ceil_micro(1, 2), 707_107);
        assert_eq!(ceil_micro(4, 1), 2_000_000);
        assert_eq!(ceil_micro(0, 7), 0);
        assert_eq!(ceil_micro(5, 0), 0);
        assert_eq!(micro_str(1_234_567), "1.234567");
    }

    #[test]
    fn file_names_follow_the_record_fields() {
        let o = RunOptions {
            mode: Mode::Timing,
            out: PathBuf::new(),
            scales: vec![LARGE],
            stroke_scales: vec![LARGE],
            ops: Op::ALL.to_vec(),
            families: Family::ALL.to_vec(),
            s_values: S_VALUES.to_vec(),
            eps_values: EPS_VALUES.to_vec(),
            reps: None,
            timeout: Duration::from_secs(1),
        };
        let cases = matrix(&o);
        // 7 x 4 main + 7 x 2 samegeom + 7 res0p1 + 3 x 4 strokes.
        assert_eq!(cases.len(), 28 + 14 + 7 + 12);
        let names: std::collections::BTreeSet<String> = cases.iter().map(Case::file_name).collect();
        assert_eq!(names.len(), cases.len());
        assert!(names
            .contains("sa-timing-PaintedPourStrokes-1000000-s1024-e50-stroke_compare_stroke.json"));
        assert!(names.contains("sa-timing-PlaneAntipads-1000000-s1-e100-e6_union_difference.json"));
        assert_eq!(parse_count("1e6"), Ok(1_000_000));
        assert_eq!(parse_count("25000"), Ok(25_000));
    }

    #[test]
    fn merge_keeps_turns_reversals_and_aperture_changes() {
        let t = |ax, ay, bx, by, r| Primitive::Track {
            a: IntPoint::new(ax, ay),
            b: IntPoint::new(bx, by),
            r,
        };
        let prims = [
            t(0, 0, 10, 0, 5),
            t(10, 0, 25, 0, 5),
            t(25, 0, 20, 0, 5),
            t(20, 0, 20, 9, 5),
            t(20, 9, 20, 12, 6),
            t(30, 0, 40, 0, 5),
        ];
        let merged = merge_collinear(&prims);
        assert_eq!(
            merged,
            vec![
                t(0, 0, 25, 0, 5),
                t(25, 0, 20, 0, 5),
                t(20, 0, 20, 9, 5),
                t(20, 9, 20, 12, 6),
                t(30, 0, 40, 0, 5)
            ]
        );
        let strokes = corpus::painted_pour_strokes(2_000, STROKES_SEED);
        assert_eq!(
            merge_collinear(&strokes).len(),
            corpus::track_polylines(&strokes).len()
        );
    }

    #[test]
    fn mode_must_match_the_build() {
        assert_eq!(Mode::Count.check_build().is_ok(), BUILD_INSTRUMENTED);
        assert_eq!(Mode::Timing.check_build().is_ok(), !BUILD_INSTRUMENTED);
    }

    #[test]
    fn small_case_is_deterministic_and_counts_shapes() {
        let case = Case {
            spike: "sa".into(),
            mode: if BUILD_INSTRUMENTED {
                "count"
            } else {
                "timing"
            }
            .into(),
            family: "PourMinusClearance".into(),
            scale: 10_000,
            s: 1024,
            eps_nm: 100,
            size_eps_nm: 100,
            resolution: "nm1".into(),
            op: Op::UnionDifference.name().into(),
            seed: Family::PourMinusClearance.seed(),
            trig: MATRIX_TRIG.name().into(),
        };
        let a = measure(&case).unwrap();
        let b = measure(&case).unwrap();
        assert_eq!(a.hash_ordered, b.hash_ordered);
        assert!(
            a.input_edges * 100 >= 10_000 * 95 && a.input_edges * 100 <= 10_000 * 105,
            "{}",
            a.input_edges
        );
        assert!(a.shapes >= 1);
        assert!(a.holes > 0);
        assert_eq!(a.counters.is_some(), BUILD_INSTRUMENTED);
        if let Some(c) = &a.counters {
            assert!(!c.marks_per_round.is_empty());
        }
        let stroke = Case {
            family: STROKES_FAMILY.into(),
            scale: 500,
            op: Op::StrokeStroke.name().into(),
            seed: STROKES_SEED,
            ..case
        };
        let s = measure(&stroke).unwrap();
        assert_eq!(s.input_edges, 500);
        assert!(s.shapes > 0);
    }
}
