//! S-B spike (TASK-003): are i_overlay results byte-identical across runs,
//! thread counts, builds and platforms once `allow_multithreading` is on?
//! Only decides whether D10 may be opened in the future; the product keeps
//! the feature off (TASK-004 gates it in CI).
//!
//! - `sb --out <dir> [--runs 20] [--configs a,b] [--builds debug,release]
//!   [--corpora parallel_path,tie,control] [--jobs N]` builds the variant
//!   binaries it needs (feature on / off x debug / release) with cargo into
//!   `spikes/target/sbsc-variants`, runs every configuration `runs` times,
//!   each run in a fresh child process (`sb --child <case.json>`), and writes
//!   `<dir>/sb-<build>-<config>-<corpus>.json` plus `cargo-tree-features.txt`.
//! - `sb-decide --results <dir> [--sa-report <S-A.md>] [--measurements]`
//!   prints `D10_FUTURE=closed|eligible` (or the report tables).
//!
//! Both commands first read the S-A `## Decision` section (PC-010): a missing
//! key, E6 != adopted or D3_ENGINE != i64 stops with exit 2.
//!
//! One run = E6 polygonization of the layer (S-A step solver, Q62 table,
//! EPSILON_NM, coordinates x SCALE_S) + Union of the dark primitives
//! (+ Difference with the clear ones); the timed region is the same as S-A.

use crate::canon;
use crate::e6::Discretizer;
use crate::engine;
use crate::runner::{self, Status};
use crate::trig::Trig;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::{Precision, Solver};
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use serde::{Deserialize, Serialize};
use spike_corpus::sa::{
    self as sa_corpus, Family, LayerCorpus, Primitive, Resolution, ORIGIN_OFFSET_NM,
};
use spike_corpus::sb as corpus;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `writeln!` into a `String`, which cannot fail.
macro_rules! out {
    ($w:expr, $($arg:tt)*) => {
        writeln!($w, $($arg)*).expect("writing to a String cannot fail")
    };
}

pub(crate) const DEFAULT_SA_REPORT: &str = "docs/spikes/S-A.md";
/// E6 trigonometry of the S-A matrix.
pub(crate) const TRIG: Trig = Trig::Q62Table;
/// Input edges of the S-A corpora used for the speedup ratio.
pub const SPEEDUP_EDGES: usize = 1_000_000;
pub const DEFAULT_RUNS: usize = 20;
/// Rule 2 threshold: speedup of 4 threads over 1 thread.
pub const SPEEDUP_MIN_X1000: u64 = 1_500;
pub const THREADS: [usize; 7] = [1, 2, 3, 4, 7, 8, 16];
pub const FRAG_THREADS: [usize; 2] = [1, 4];
pub const CORPORA: [&str; 3] = ["parallel_path", "tie", "control"];
pub const PLATFORMS: [&str; 3] = [
    "github-ubuntu-latest",
    "github-macos-latest",
    "github-windows-latest",
];
pub const REFERENCE_RUNNER: &str = "github-ubuntu-latest";
const RULES: [&str; 2] = [
    "任一哈希不一致 → 永久关闭并加 CI feature 门禁",
    "全部一致 → 只有 S-A 显示单线程超预算且 4 线程加速 ≥1.5× 才考虑开启",
];
const USAGE_RUN: &str = "usage: spike-harness sb --out <dir> [--runs 20] [--configs a,b] \
[--builds debug,release] [--corpora parallel_path,tie,control] [--jobs N] [--timeout-s N] \
[--sa-report <S-A.md>]";
const USAGE_DECIDE: &str =
    "usage: spike-harness sb-decide --results <dir> [--sa-report <S-A.md>] [--measurements]";

// ------------------------------------------------------------------- args

pub(crate) fn opt<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == key)?;
    args.get(i + 1).map(String::as_str)
}

pub(crate) fn flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

pub(crate) fn list(args: &[String], key: &str, default: Vec<String>) -> Vec<String> {
    match opt(args, key) {
        Some(s) => s.split(',').map(|x| x.trim().to_string()).collect(),
        None => default,
    }
}

pub(crate) fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

pub(crate) fn number(args: &[String], key: &str, default: usize) -> Result<usize, String> {
    opt(args, key)
        .map(|s| s.parse().map_err(|_| format!("bad {key} {s:?}")))
        .transpose()
        .map(|v| v.unwrap_or(default))
}

// ---------------------------------------------------------------- S-A gate

/// The S-A Decision keys S-B and S-C read (spike_inputs of TASK-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SaDecision {
    pub budget_ms: u64,
    pub i64_1e6_p50_ms: u64,
    pub scale_s: i64,
    pub epsilon_nm: i64,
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
pub(crate) fn sa_gate_text(text: &str) -> Result<SaDecision, String> {
    let d = decision_pairs(text);
    let keys = [
        "BUDGET_MS",
        "I64_1E6_P50_MS",
        "D3_ENGINE",
        "SCALE_S",
        "E6",
        "EPSILON_NM",
    ];
    let missing: Vec<&str> = keys.into_iter().filter(|k| !d.contains_key(*k)).collect();
    if !missing.is_empty() {
        return Err(format!(
            "S-A Decision lacks {} (upstream blocked)",
            missing.join(", ")
        ));
    }
    if d["E6"] != "adopted" {
        return Err(format!("S-A E6={}: plan --revise required", d["E6"]));
    }
    if d["D3_ENGINE"] != "i64" {
        return Err(format!(
            "S-A D3_ENGINE={}: plan --revise required",
            d["D3_ENGINE"]
        ));
    }
    let int = |k: &str| -> Result<i64, String> {
        d[k].parse::<i64>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| format!("S-A {k}={}: not a positive integer", d[k]))
    };
    Ok(SaDecision {
        budget_ms: int("BUDGET_MS")? as u64,
        i64_1e6_p50_ms: int("I64_1E6_P50_MS")? as u64,
        scale_s: int("SCALE_S")?,
        epsilon_nm: int("EPSILON_NM")?,
    })
}

/// Reads `--sa-report` (default docs/spikes/S-A.md) and applies the gate.
pub(crate) fn sa_gate(args: &[String], cmd: &str) -> Result<SaDecision, ExitCode> {
    let path = opt(args, "--sa-report").unwrap_or(DEFAULT_SA_REPORT);
    let text = std::fs::read_to_string(path).map_err(|e| {
        eprintln!("{cmd}: cannot read {path}: {e} (upstream blocked)");
        ExitCode::from(2)
    })?;
    sa_gate_text(&text).map_err(|e| {
        eprintln!("{cmd}: {e}");
        ExitCode::from(2)
    })
}

// ------------------------------------------------------- shared run helpers

/// `runner` field: SPIKE_RUNNER, "local" when unset (never the host name).
pub(crate) fn runner_name() -> String {
    std::env::var("SPIKE_RUNNER").unwrap_or_else(|_| "local".into())
}

pub(crate) fn rustc_version() -> String {
    Command::new("rustc")
        .arg("-V")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into())
}

pub(crate) fn nproc() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// True when `+` on integers panics on overflow in this build.
pub(crate) fn overflow_checks_enabled() -> bool {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let x = std::hint::black_box(i64::MAX);
    let panicked =
        std::panic::catch_unwind(|| std::hint::black_box(x + std::hint::black_box(1))).is_err();
    std::panic::set_hook(hook);
    panicked
}

/// Cargo profile of this binary: "dev", "release" or "release-oc".
pub(crate) fn this_profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else if overflow_checks_enabled() {
        "release-oc"
    } else {
        "release"
    }
}

/// Name used in result files: "debug" for the dev profile.
pub(crate) fn build_name(profile: &str) -> &str {
    if profile == "dev" {
        "debug"
    } else {
        profile
    }
}

fn this_features() -> BTreeSet<&'static str> {
    let mut f = BTreeSet::new();
    if cfg!(feature = "mt") {
        f.insert("mt");
    }
    if cfg!(feature = "instrument") {
        f.insert("instrument");
    }
    f
}

/// Builds spike-harness variants (profile x features) with cargo into
/// `spikes/target/sbsc-variants` and copies each binary into `bin_dir`, so
/// that later builds never overwrite a binary that is still in use. The
/// running binary is reused when it already is the requested variant.
pub(crate) struct Builder {
    bin_dir: PathBuf,
}

impl Builder {
    pub(crate) fn new(bin_dir: &Path) -> Result<Builder, String> {
        std::fs::create_dir_all(bin_dir).map_err(|e| format!("{}: {e}", bin_dir.display()))?;
        Ok(Builder {
            bin_dir: bin_dir.to_path_buf(),
        })
    }

    fn spikes_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn cargo() -> OsString {
        std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
    }

    pub(crate) fn exe(&self, profile: &str, features: &[&str]) -> Result<PathBuf, String> {
        let wanted: BTreeSet<&str> = features.iter().copied().collect();
        if profile == this_profile() && wanted == this_features() {
            return std::env::current_exe().map_err(|e| format!("current_exe: {e}"));
        }
        let target = Self::spikes_dir().join("target").join("sbsc-variants");
        let manifest = Self::spikes_dir().join("Cargo.toml");
        let mut cmd = Command::new(Self::cargo());
        cmd.args([
            "build",
            "--locked",
            "-p",
            "spike-harness",
            "--profile",
            profile,
        ])
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target-dir")
        .arg(&target);
        if !features.is_empty() {
            cmd.arg("--features").arg(features.join(","));
        }
        eprintln!("build: {cmd:?}");
        let status = cmd.status().map_err(|e| format!("cargo build: {e}"))?;
        if !status.success() {
            return Err(format!(
                "cargo build {profile} {features:?} failed: {status}"
            ));
        }
        let dir = if profile == "dev" { "debug" } else { profile };
        let exe = format!("spike-harness{}", std::env::consts::EXE_SUFFIX);
        let built = target.join(dir).join(&exe);
        let tag = if features.is_empty() {
            "none".to_string()
        } else {
            features.join("+")
        };
        let copy = self.bin_dir.join(format!(
            "spike-harness-{profile}-{tag}{}",
            std::env::consts::EXE_SUFFIX
        ));
        std::fs::copy(&built, &copy)
            .map_err(|e| format!("copy {} -> {}: {e}", built.display(), copy.display()))?;
        Ok(copy)
    }
}

/// Runs `f` over `items` on `jobs` threads; results keep the item order.
pub(crate) fn par_runs<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1).min(items.len().max(1)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                *slots[i].lock().expect("result slot") = Some(r);
            });
        }
    });
    slots
        .into_iter()
        .map(|m| {
            m.into_inner()
                .expect("result slot")
                .expect("every item ran")
        })
        .collect()
}

/// nearest-rank percentile of sorted values.
pub(crate) fn nearest_rank(sorted: &[u64], p: usize) -> Option<u64> {
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

pub(crate) fn tmp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("spike-{tag}-{}", std::process::id()))
}

// ------------------------------------------------------------- configs

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Feature off; explicit single-thread Solver (the S-A / product setting).
    Baseline,
    /// Feature on; `multithreading: None`.
    NoMt,
    /// Feature on; `Solver::AUTO`; global pool sized by RAYON_NUM_THREADS.
    Auto,
    /// Feature on; `Solver::FRAG` (fragment solver even for small layers).
    Frag,
    /// Feature on; `Solver::AUTO` inside
    /// `ThreadPoolBuilder::new().num_threads(n).build()?.install(..)`.
    Pool,
    /// Release only; S-A 1e6 corpora; `Solver::AUTO`; RAYON_NUM_THREADS=n.
    Speedup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Config {
    name: String,
    mode: Mode,
    threads: usize,
}

impl Config {
    fn parse(name: &str, nproc: usize) -> Result<Config, String> {
        let bad = || format!("unknown config {name:?}");
        let (mode, threads) = match name {
            "baseline" => (Mode::Baseline, 1),
            "none" => (Mode::NoMt, 1),
            _ => {
                let (kind, n) = name.split_once('-').ok_or_else(bad)?;
                let n = match n {
                    "nproc" => nproc,
                    n => n.parse::<usize>().ok().filter(|v| *v > 0).ok_or_else(bad)?,
                };
                let mode = match kind {
                    "auto" => Mode::Auto,
                    "frag" => Mode::Frag,
                    "pool" => Mode::Pool,
                    "speedup" => Mode::Speedup,
                    _ => return Err(bad()),
                };
                (mode, n)
            }
        };
        Ok(Config {
            name: name.to_string(),
            mode,
            threads,
        })
    }

    fn feature_mt(&self) -> bool {
        self.mode != Mode::Baseline
    }

    fn strategy(&self) -> &'static str {
        if self.mode == Mode::Frag {
            "frag"
        } else {
            "auto"
        }
    }

    fn multithreading(&self) -> bool {
        !matches!(self.mode, Mode::Baseline | Mode::NoMt)
    }

    fn rayon_env(&self) -> Vec<(String, String)> {
        match self.mode {
            Mode::Auto | Mode::Frag | Mode::Speedup => {
                vec![("RAYON_NUM_THREADS".into(), self.threads.to_string())]
            }
            _ => Vec::new(),
        }
    }

    fn corpora(&self, corpora: &[String]) -> Vec<String> {
        if self.mode == Mode::Speedup {
            Family::ALL
                .iter()
                .map(|f| format!("sa:{}", f.name()))
                .collect()
        } else {
            corpora.to_vec()
        }
    }
}

fn default_configs() -> Vec<String> {
    let mut v = vec!["baseline".to_string(), "none".to_string()];
    for kind in ["auto", "pool"] {
        v.extend(THREADS.iter().map(|n| format!("{kind}-{n}")));
        v.push(format!("{kind}-nproc"));
    }
    v.extend(FRAG_THREADS.iter().map(|n| format!("frag-{n}")));
    v.push("frag-nproc".into());
    v.extend(["speedup-1".to_string(), "speedup-4".to_string()]);
    v
}

// ------------------------------------------------------------ child side

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChildCase {
    corpus: String,
    strategy: String,
    multithreading: bool,
    pool_threads: Option<usize>,
    eps_nm: i64,
    scale_s: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ChildResult {
    elapsed_us: u64,
    input_edges: usize,
    union_input_segments: usize,
    union_output_vertices: usize,
    output_vertices: usize,
    shapes: usize,
    holes: usize,
    area2: Option<String>,
    hash_ordered: String,
    hash_sorted: String,
    rayon_threads: Option<usize>,
    feature_mt: bool,
    build: String,
}

/// The S-B layers and, for the speedup ratio, the S-A families at 1e6 edges.
pub fn layer(name: &str, eps: i64) -> Result<LayerCorpus, String> {
    match name {
        "parallel_path" => Ok(corpus::parallel_path_corpus(corpus::SEED_PARALLEL)),
        "tie" => Ok(corpus::tie_corpus(corpus::SEED_TIE)),
        "control" => Ok(corpus::control_corpus(corpus::SEED_CONTROL)),
        _ => {
            let f = name
                .strip_prefix("sa:")
                .and_then(Family::from_name)
                .ok_or_else(|| format!("unknown corpus {name}"))?;
            let d = Discretizer::new(eps, TRIG);
            Ok(sa_corpus::generate(
                f,
                SPEEDUP_EDGES,
                ORIGIN_OFFSET_NM,
                Resolution::Nm1,
                f.seed(),
                &d,
            ))
        }
    }
}

pub(crate) fn polygonize(d: &Discretizer, prims: &[Primitive], s: i64) -> Vec<IntContour<i64>> {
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

pub(crate) fn vertices(s: &IntShapes<i64>) -> usize {
    s.iter().flatten().map(Vec::len).sum()
}

/// Distinct non-degenerate undirected edges: the segment count i_overlay
/// sees after its sort and merge, before collinear points are dropped.
pub fn distinct_segments(contours: &[IntContour<i64>]) -> usize {
    let mut keys: Vec<((i64, i64), (i64, i64))> = Vec::new();
    for c in contours {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            if a == b {
                continue;
            }
            let (a, b) = ((a.x, a.y), (b.x, b.y));
            keys.push(if a < b { (a, b) } else { (b, a) });
        }
    }
    keys.sort_unstable();
    keys.dedup();
    keys.len()
}

struct LayerOut {
    out: IntShapes<i64>,
    elapsed: Duration,
    input_edges: usize,
    union_input: Vec<IntContour<i64>>,
    union_output_vertices: usize,
}

/// Timed region: E6 + x S + Union (+ Difference), with `solver`.
fn run_layer(c: &LayerCorpus, eps: i64, s: i64, solver: Solver) -> LayerOut {
    let t0 = Instant::now();
    let d = Discretizer::new(eps, TRIG);
    let pos = polygonize(&d, &c.positive, s);
    let clr = polygonize(&d, &c.clear, s);
    let united = engine::boolean(&pos, &[], OverlayRule::Union, solver);
    let union_output_vertices = vertices(&united);
    let out = if clr.is_empty() {
        united
    } else {
        let subj: Vec<IntContour<i64>> = united.into_iter().flatten().collect();
        engine::boolean(&subj, &clr, OverlayRule::Difference, solver)
    };
    let elapsed = t0.elapsed();
    let input_edges = pos.iter().chain(&clr).map(Vec::len).sum();
    LayerOut {
        out,
        elapsed,
        input_edges,
        union_input: pos,
        union_output_vertices,
    }
}

fn solver_for(case: &ChildCase) -> Solver {
    match (case.multithreading, case.strategy.as_str()) {
        (false, _) => engine::solver_single(Precision::HIGH),
        (true, "frag") => Solver::FRAG,
        (true, _) => Solver::AUTO,
    }
}

/// Runs `f` in a fresh pool of `n` threads (`None`: the global pool) and
/// returns `rayon::current_num_threads()` as seen inside (`None` without mt).
#[cfg(feature = "mt")]
fn in_pool<R: Send>(
    n: Option<usize>,
    f: impl FnOnce() -> R + Send,
) -> Result<(Option<usize>, R), String> {
    let observed = || (Some(rayon::current_num_threads()), f());
    match n {
        Some(n) => Ok(rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .map_err(|e| format!("thread pool: {e}"))?
            .install(observed)),
        None => Ok(observed()),
    }
}

#[cfg(not(feature = "mt"))]
fn in_pool<R: Send>(
    n: Option<usize>,
    f: impl FnOnce() -> R + Send,
) -> Result<(Option<usize>, R), String> {
    match n {
        Some(_) => Err("pool configurations need `--features mt`".into()),
        None => Ok((None, f())),
    }
}

fn child_compute(case: &ChildCase) -> Result<ChildResult, String> {
    if case.multithreading && !cfg!(feature = "mt") {
        return Err("multithreading configurations need `--features mt`".into());
    }
    let layer = layer(&case.corpus, case.eps_nm)?;
    let solver = solver_for(case);
    let (eps, s) = (case.eps_nm, case.scale_s);
    let (threads, r) = in_pool(case.pool_threads, || run_layer(&layer, eps, s, solver))?;
    let (shapes, holes) = canon::counts(&r.out);
    let segs = distinct_segments(&r.union_input);
    eprintln!(
        "sb child: corpus={} rayon_threads={threads:?} input_edges={} union_input_segments={segs} \
         union_output_vertices={} output_vertices={}",
        case.corpus,
        r.input_edges,
        r.union_output_vertices,
        vertices(&r.out)
    );
    Ok(ChildResult {
        elapsed_us: u64::try_from(r.elapsed.as_micros()).unwrap_or(u64::MAX),
        input_edges: r.input_edges,
        union_input_segments: segs,
        union_output_vertices: r.union_output_vertices,
        output_vertices: vertices(&r.out),
        shapes,
        holes,
        area2: canon::area_i128(&r.out).map(|a| a.to_string()),
        hash_ordered: canon::hex(&canon::hash_ordered(&r.out)),
        hash_sorted: canon::hex(&canon::hash_sorted(&r.out)),
        rayon_threads: threads,
        feature_mt: cfg!(feature = "mt"),
        build: build_name(this_profile()).to_string(),
    })
}

fn child(path: &str) -> ExitCode {
    let case: ChildCase = match std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sb --child {path}: {e}");
            return ExitCode::from(2);
        }
    };
    match child_compute(&case) {
        Ok(r) => {
            println!(
                "RESULT {}",
                serde_json::to_string(&r).expect("serialize result")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sb --child: {e}");
            ExitCode::from(1)
        }
    }
}

// ----------------------------------------------------------- parent side

/// One result file: one configuration x build x corpus, `runs` child runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub runner: String,
    pub config: String,
    pub build: String,
    pub threads: usize,
    pub runs: usize,
    pub corpus: String,
    pub strategy: String,
    pub multithreading: bool,
    pub pool: bool,
    pub feature_mt: bool,
    pub rayon_threads: Vec<Option<usize>>,
    pub hash_ordered: Vec<String>,
    pub hash_sorted: Vec<String>,
    pub area_i128: Vec<Option<String>>,
    pub samples_ms: Vec<f64>,
    pub p50_ms: Option<f64>,
    pub input_edges: usize,
    pub union_input_segments: usize,
    pub union_output_vertices: usize,
    pub output_vertices: usize,
    pub shapes: usize,
    pub holes: usize,
    pub rustc: String,
    pub os: String,
    pub arch: String,
    pub cpus: usize,
    pub failures: Vec<String>,
}

impl Record {
    pub fn file_name(&self) -> String {
        format!(
            "sb-{}-{}-{}.json",
            self.build,
            self.config,
            self.corpus.replace(':', "-")
        )
    }
}

struct Job {
    exe: PathBuf,
    case_path: PathBuf,
    env: Vec<(String, String)>,
}

struct Planned {
    build: String,
    config: Config,
    corpus: String,
    job: Job,
}

fn run_job(job: &Job, timeout: Duration) -> Result<ChildResult, String> {
    let args = [
        job.exe.display().to_string(),
        "sb".to_string(),
        "--child".to_string(),
        job.case_path.display().to_string(),
    ];
    let o = runner::run_subprocess(&args, &job.env, timeout);
    let parsed = o
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("RESULT "))
        .and_then(|j| serde_json::from_str::<ChildResult>(j).ok());
    match (o.status, parsed) {
        (Status::Exited(0), Some(r)) => Ok(r),
        (status, _) => Err(format!("{status:?} after {} ms", o.wall_ms)),
    }
}

fn record(p: &Planned, runs: &[Result<ChildResult, String>], env: &(String, String)) -> Record {
    let ok: Vec<&ChildResult> = runs.iter().filter_map(|r| r.as_ref().ok()).collect();
    let failures: Vec<String> = runs
        .iter()
        .filter_map(|r| r.as_ref().err().cloned())
        .collect();
    let first = ok.first().cloned().cloned().unwrap_or_default();
    let mut us: Vec<u64> = ok.iter().map(|r| r.elapsed_us).collect();
    let samples_ms = us.iter().map(|&u| u as f64 / 1000.0).collect();
    us.sort_unstable();
    Record {
        runner: env.0.clone(),
        config: p.config.name.clone(),
        build: p.build.clone(),
        threads: p.config.threads,
        runs: ok.len(),
        corpus: p.corpus.clone(),
        strategy: p.config.strategy().into(),
        multithreading: p.config.multithreading(),
        pool: p.config.mode == Mode::Pool,
        feature_mt: first.feature_mt,
        rayon_threads: ok.iter().map(|r| r.rayon_threads).collect(),
        hash_ordered: ok.iter().map(|r| r.hash_ordered.clone()).collect(),
        hash_sorted: ok.iter().map(|r| r.hash_sorted.clone()).collect(),
        area_i128: ok.iter().map(|r| r.area2.clone()).collect(),
        samples_ms,
        p50_ms: nearest_rank(&us, 50).map(|u| u as f64 / 1000.0),
        input_edges: first.input_edges,
        union_input_segments: first.union_input_segments,
        union_output_vertices: first.union_output_vertices,
        output_vertices: first.output_vertices,
        shapes: first.shapes,
        holes: first.holes,
        rustc: env.1.clone(),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        cpus: nproc(),
        failures,
    }
}

fn write_cargo_tree(out: &Path) -> Result<(), String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.toml");
    let o = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args([
            "tree",
            "--locked",
            "-p",
            "spike-harness",
            "--features",
            "mt",
        ])
        .args(["-e", "features", "-i", "i_overlay", "--manifest-path"])
        .arg(&manifest)
        .output()
        .map_err(|e| format!("cargo tree: {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "cargo tree failed: {}",
            String::from_utf8_lossy(&o.stderr)
        ));
    }
    // checkout paths become `spikes/...` (no host-specific directories in results)
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let text = match Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
    {
        Ok(dir) => {
            let dir = dir.display().to_string();
            text.replace(dir.strip_prefix(r"\\?\").unwrap_or(&dir), "spikes")
        }
        Err(_) => text,
    };
    std::fs::write(out.join("cargo-tree-features.txt"), text).map_err(|e| e.to_string())
}

pub fn run(args: &[String]) -> ExitCode {
    if let Some(path) = opt(args, "--child") {
        return child(path);
    }
    let sa = match sa_gate(args, "sb") {
        Ok(d) => d,
        Err(code) => return code,
    };
    match run_matrix(args, &sa) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(n) => {
            eprintln!("sb: {n} record(s) with failed runs");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("sb: {e}\n{USAGE_RUN}");
            ExitCode::from(2)
        }
    }
}

fn run_matrix(args: &[String], sa: &SaDecision) -> Result<usize, String> {
    let out = PathBuf::from(opt(args, "--out").ok_or("missing --out")?);
    let runs = number(args, "--runs", DEFAULT_RUNS)?;
    let jobs = number(args, "--jobs", 1)?;
    let timeout = Duration::from_secs(number(args, "--timeout-s", 600)? as u64);
    let n = nproc();
    let configs = list(args, "--configs", default_configs())
        .iter()
        .map(|c| Config::parse(c, n))
        .collect::<Result<Vec<_>, _>>()?;
    let builds = list(args, "--builds", strings(&["debug", "release"]));
    if let Some(b) = builds
        .iter()
        .find(|b| !["debug", "release"].contains(&b.as_str()))
    {
        return Err(format!("unknown build {b}"));
    }
    let corpora = list(args, "--corpora", strings(&CORPORA));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let tmp = tmp_dir("sb");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let builder = Builder::new(&tmp.join("bin"))?;
    let mut exes: BTreeMap<(String, bool), PathBuf> = BTreeMap::new();
    let mut planned: Vec<Planned> = Vec::new();
    for build in &builds {
        for config in &configs {
            if config.mode == Mode::Speedup && build != "release" {
                continue;
            }
            let key = (build.clone(), config.feature_mt());
            if !exes.contains_key(&key) {
                let profile = if build == "debug" { "dev" } else { "release" };
                let features: &[&str] = if config.feature_mt() { &["mt"] } else { &[] };
                exes.insert(key.clone(), builder.exe(profile, features)?);
            }
            for name in config.corpora(&corpora) {
                let case = ChildCase {
                    corpus: name.clone(),
                    strategy: config.strategy().into(),
                    multithreading: config.multithreading(),
                    pool_threads: (config.mode == Mode::Pool).then_some(config.threads),
                    eps_nm: sa.epsilon_nm,
                    scale_s: sa.scale_s,
                };
                let case_path = tmp.join(format!("case-{}.json", planned.len()));
                std::fs::write(
                    &case_path,
                    serde_json::to_string(&case).expect("serialize case"),
                )
                .map_err(|e| e.to_string())?;
                planned.push(Planned {
                    build: build.clone(),
                    config: config.clone(),
                    corpus: name,
                    job: Job {
                        exe: exes[&key].clone(),
                        case_path,
                        env: config.rayon_env(),
                    },
                });
            }
        }
    }
    if let Err(e) = write_cargo_tree(&out) {
        eprintln!("sb: warning: {e}");
    }
    let env = (runner_name(), rustc_version());
    let mut failed = 0;
    // Determinism runs may share the machine (--jobs); speedup runs never do.
    let (timed, shared): (Vec<&Planned>, Vec<&Planned>) =
        planned.iter().partition(|p| p.config.mode == Mode::Speedup);
    for (group, j) in [(shared, jobs), (timed, 1)] {
        let tasks: Vec<(usize, usize)> = (0..group.len())
            .flat_map(|i| (0..runs).map(move |r| (i, r)))
            .collect();
        let done = AtomicUsize::new(0);
        let results = par_runs(&tasks, j, |&(i, _)| {
            let r = run_job(&group[i].job, timeout);
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            if d.is_multiple_of(runs.max(1)) || r.is_err() {
                eprintln!(
                    "[{d}/{}] {} {} {}{}",
                    tasks.len(),
                    group[i].build,
                    group[i].config.name,
                    group[i].corpus,
                    r.as_ref()
                        .err()
                        .map_or(String::new(), |e| format!(" FAILED {e}"))
                );
            }
            r
        });
        for (i, p) in group.iter().enumerate() {
            let rec = record(p, &results[i * runs..(i + 1) * runs], &env);
            if !rec.failures.is_empty() {
                failed += 1;
            }
            let text = serde_json::to_string_pretty(&rec).expect("serialize record") + "\n";
            std::fs::write(out.join(rec.file_name()), text).map_err(|e| e.to_string())?;
        }
    }
    if let Err(e) = std::fs::remove_dir_all(&tmp) {
        eprintln!("sb: cannot remove {}: {e}", tmp.display());
    }
    Ok(failed)
}

// ----------------------------------------------------------------- decide

/// Every `sb-*.json` below `dir` (recursively, sorted by path).
pub fn load_records(dir: &Path) -> Result<Vec<(PathBuf, Record)>, String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                walk(&path, out)?;
            } else if path.extension().is_some_and(|e| e == "json")
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("sb-"))
            {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut paths = Vec::new();
    walk(dir, &mut paths)?;
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let r: Record =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok((p, r))
        })
        .collect()
}

/// Inputs and outcome of the two rules.
#[derive(Debug, Clone)]
pub struct Verdict {
    /// Corpus -> distinct (hash_ordered, hash_sorted, area) triples.
    pub values: BTreeMap<String, BTreeSet<(String, String, String)>>,
    /// Corpus -> the triple seen in most runs.
    pub reference: BTreeMap<String, (String, String, String)>,
    pub failures: Vec<String>,
    pub consistent: bool,
    /// Runner -> number of records with at least `DEFAULT_RUNS` runs.
    pub platforms: BTreeMap<String, usize>,
    pub platforms_complete: bool,
    /// (family, p50 1 thread ms, p50 4 threads ms, ratio x1000) on the reference runner.
    pub speedups: Vec<(String, f64, f64, u64)>,
    /// Speedup of the family with the largest single-thread p50.
    pub speedup_x1000: Option<u64>,
    pub over_budget: bool,
    pub value: &'static str,
}

pub fn verdict(recs: &[Record], sa: &SaDecision) -> Verdict {
    let mut values: BTreeMap<String, BTreeSet<(String, String, String)>> = BTreeMap::new();
    let mut counts: BTreeMap<(String, (String, String, String)), usize> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut platforms: BTreeMap<String, usize> = BTreeMap::new();
    for r in recs {
        if !r.failures.is_empty() || r.runs == 0 {
            failures.push(format!(
                "{} {} {} {}: runs={} failures={:?}",
                r.runner, r.build, r.config, r.corpus, r.runs, r.failures
            ));
        }
        for i in 0..r.runs {
            let area = r
                .area_i128
                .get(i)
                .cloned()
                .flatten()
                .unwrap_or_else(|| "overflow".into());
            let t = (
                r.hash_ordered.get(i).cloned().unwrap_or_default(),
                r.hash_sorted.get(i).cloned().unwrap_or_default(),
                area,
            );
            values
                .entry(r.corpus.clone())
                .or_default()
                .insert(t.clone());
            *counts.entry((r.corpus.clone(), t)).or_default() += 1;
        }
        if r.runs >= DEFAULT_RUNS {
            *platforms.entry(r.runner.clone()).or_default() += 1;
        }
    }
    let mut reference: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let mut best: BTreeMap<String, usize> = BTreeMap::new();
    for ((corpus, t), n) in counts {
        if best.get(&corpus).is_none_or(|b| n > *b) {
            best.insert(corpus.clone(), n);
            reference.insert(corpus, t);
        }
    }
    let consistent = failures.is_empty() && values.values().all(|v| v.len() == 1);
    let platforms_complete = PLATFORMS.iter().all(|p| platforms.contains_key(*p));
    let p50 = |config: &str, corpus: &str| {
        recs.iter()
            .find(|r| r.runner == REFERENCE_RUNNER && r.config == config && r.corpus == corpus)
            .and_then(|r| r.p50_ms)
    };
    let mut speedups: Vec<(String, f64, f64, u64)> = Family::ALL
        .iter()
        .filter_map(|f| {
            let c = format!("sa:{}", f.name());
            let (a, b) = (p50("speedup-1", &c)?, p50("speedup-4", &c)?);
            Some((f.name().to_string(), a, b, (a * 1000.0 / b).round() as u64))
        })
        .collect();
    speedups.sort_by(|a, b| a.0.cmp(&b.0));
    let speedup_x1000 = speedups
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|s| s.3);
    let over_budget = sa.i64_1e6_p50_ms > sa.budget_ms;
    let eligible = consistent
        && platforms_complete
        && over_budget
        && speedup_x1000.is_some_and(|s| s >= SPEEDUP_MIN_X1000);
    Verdict {
        values,
        reference,
        failures,
        consistent,
        platforms,
        platforms_complete,
        speedups,
        speedup_x1000,
        over_budget,
        value: if eligible { "eligible" } else { "closed" },
    }
}

pub fn decide(args: &[String]) -> ExitCode {
    let sa = match sa_gate(args, "sb-decide") {
        Ok(d) => d,
        Err(code) => return code,
    };
    let Some(dir) = opt(args, "--results") else {
        eprintln!("{USAGE_DECIDE}");
        return ExitCode::from(2);
    };
    let recs = match load_records(Path::new(dir)) {
        Ok(r) if !r.is_empty() => r,
        Ok(_) => {
            eprintln!("sb-decide: no sb-*.json below {dir}");
            return ExitCode::from(1);
        }
        Err(e) => {
            eprintln!("sb-decide: {e}");
            return ExitCode::from(1);
        }
    };
    let plain: Vec<Record> = recs.iter().map(|(_, r)| r.clone()).collect();
    let v = verdict(&plain, &sa);
    if !v.platforms_complete {
        eprintln!(
            "sb-decide: warning: platforms with >= {DEFAULT_RUNS} runs: {:?} (need {PLATFORMS:?})",
            v.platforms.keys().collect::<Vec<_>>()
        );
    }
    if flag(args, "--measurements") {
        print!("{}", measurements(&recs, &v, &sa, Path::new(dir)));
    } else {
        println!("D10_FUTURE={}", v.value);
    }
    ExitCode::SUCCESS
}

// ------------------------------------------------------------ measurements

/// Every run of `r` has the reference triple of its corpus.
fn matches_reference(r: &Record, v: &Verdict) -> bool {
    let Some((ho, hs, a)) = v.reference.get(&r.corpus) else {
        return false;
    };
    (0..r.runs).all(|i| {
        r.hash_ordered.get(i) == Some(ho)
            && r.hash_sorted.get(i) == Some(hs)
            && r.area_i128.get(i).cloned().flatten().as_ref() == Some(a)
    })
}

fn short(h: &str) -> &str {
    &h[..h.len().min(16)]
}

fn measurements(recs: &[(PathBuf, Record)], v: &Verdict, sa: &SaDecision, root: &Path) -> String {
    let mut s = String::new();
    let runners: BTreeSet<&str> = recs.iter().map(|(_, r)| r.runner.as_str()).collect();
    out!(s, "### 覆盖范围\n");
    out!(s, "| runner | 目录 | os / arch | CPU 数 | rustc | 构建 | 配置 × 语料记录数 | 每个记录的 runs（最小 / 最大） |");
    out!(s, "|---|---|---|---:|---|---|---:|---|");
    let mut groups: BTreeMap<(String, String, String), Vec<&Record>> = BTreeMap::new();
    for (p, r) in recs {
        let dir = p
            .parent()
            .and_then(|d| d.strip_prefix(root).ok())
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        groups
            .entry((r.runner.clone(), dir, r.build.clone()))
            .or_default()
            .push(r);
    }
    for ((runner, dir, build), rs) in &groups {
        let min = rs.iter().map(|r| r.runs).min().unwrap_or(0);
        let max = rs.iter().map(|r| r.runs).max().unwrap_or(0);
        let r0 = rs[0];
        out!(
            s,
            "| {runner} | `{dir}` | {} / {} | {} | {} | {build} | {} | {min} / {max} |",
            r0.os,
            r0.arch,
            r0.cpus,
            r0.rustc,
            rs.len()
        );
    }
    out!(
        s,
        "\n### 哈希一致性（每个语料在全部 runner、构建、配置、运行中的不同取值数）\n"
    );
    out!(s, "| 语料 | 记录数 | 运行总数 | 不同 (hash_ordered, hash_sorted, 面积) | hash_ordered | hash_sorted | 2×面积（i128） |");
    out!(s, "|---|---:|---:|---:|---|---|---|");
    for (corpus, vals) in &v.values {
        let n_rec = recs.iter().filter(|(_, r)| &r.corpus == corpus).count();
        let n_run: usize = recs
            .iter()
            .filter(|(_, r)| &r.corpus == corpus)
            .map(|(_, r)| r.runs)
            .sum();
        let (ho, hs, a) = v.reference.get(corpus).cloned().unwrap_or_default();
        out!(
            s,
            "| {corpus} | {n_rec} | {n_run} | {} | `{}…` | `{}…` | {a} |",
            vals.len(),
            short(&ho),
            short(&hs)
        );
    }
    out!(s, "\n### 每个 runner / 构建的配置一致性（✓ = 该配置在各语料上的每次运行都得到该语料出现最多的三元组；×n 为最少运行次数）\n");
    let configs: BTreeSet<&str> = recs
        .iter()
        .filter(|(_, r)| !r.corpus.starts_with("sa:"))
        .map(|(_, r)| r.config.as_str())
        .collect();
    let cols: Vec<(String, String)> = groups
        .keys()
        .map(|(runner, _, build)| (runner.clone(), build.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    out!(
        s,
        "| 配置 | {} |",
        cols.iter()
            .map(|(r, b)| format!("{} {b}", r.trim_start_matches("github-")))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    out!(s, "|---|{}", "---|".repeat(cols.len()));
    for c in &configs {
        let cells: Vec<String> = cols
            .iter()
            .map(|(runner, build)| {
                let rs: Vec<&Record> = recs
                    .iter()
                    .map(|(_, r)| r)
                    .filter(|r| {
                        &r.runner == runner
                            && &r.build == build
                            && r.config == *c
                            && !r.corpus.starts_with("sa:")
                    })
                    .collect();
                if rs.is_empty() {
                    return "—".into();
                }
                let ok = rs
                    .iter()
                    .all(|r| r.failures.is_empty() && matches_reference(r, v));
                let runs = rs.iter().map(|r| r.runs).min().unwrap_or(0);
                format!("{} ×{runs}", if ok { "✓" } else { "✗" })
            })
            .collect();
        out!(s, "| {c} | {} |", cells.join(" | "));
    }
    out!(s, "\n### 并行路径佐证（release，Solver::AUTO；E6 输入边、Union 输入段（去重、非零长）、结果顶点数下界即 End 排序长度下界）\n");
    out!(s, "| 语料 | E6 输入边 | Union 输入段 | > 32,000 | Union 结果顶点 | ≥ 65,536 | 最终结果顶点 | ≥ 65,536 | 形状 / 洞 |");
    out!(s, "|---|---:|---:|---|---:|---|---:|---|---|");
    let mut seen = BTreeSet::new();
    for (_, r) in recs {
        if r.config.starts_with("auto-") && r.build == "release" && seen.insert(r.corpus.clone()) {
            out!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} / {} |",
                r.corpus,
                r.input_edges,
                r.union_input_segments,
                r.union_input_segments > 32_000,
                r.union_output_vertices,
                r.union_output_vertices >= 65_536,
                r.output_vertices,
                r.output_vertices >= 65_536,
                r.shapes,
                r.holes
            );
        }
    }
    out!(
        s,
        "\n### 子进程中 rayon::current_num_threads() 的取值（release，各 runner）\n"
    );
    out!(s, "| runner | 配置 | 设定线程数 | 观测值 |");
    out!(s, "|---|---|---:|---|");
    let mut seen = BTreeSet::new();
    for (_, r) in recs {
        if r.build == "release" && seen.insert((r.runner.clone(), r.config.clone())) {
            let obs: BTreeSet<String> = r
                .rayon_threads
                .iter()
                .map(|t| t.map_or("—（feature 关闭）".into(), |n| n.to_string()))
                .collect();
            out!(
                s,
                "| {} | {} | {} | {} |",
                r.runner,
                r.config,
                r.threads,
                obs.into_iter().collect::<Vec<_>>().join(", ")
            );
        }
    }
    out!(s, "\n### 加速比（{REFERENCE_RUNNER}，release，S-A 语料 1e6 输入边，S={}、ε={} nm，Solver::AUTO；p50 为 nearest-rank）\n", sa.scale_s, sa.epsilon_nm);
    if v.speedups.is_empty() {
        out!(s, "（没有 {REFERENCE_RUNNER} 的 speedup 记录）");
    } else {
        out!(s, "| 族 | p50 1 线程 ms | p50 4 线程 ms | 加速比 |");
        out!(s, "|---|---:|---:|---:|");
        for (f, a, b, x) in &v.speedups {
            out!(
                s,
                "| {f} | {a:.1} | {b:.1} | {}.{:03} |",
                x / 1000,
                x % 1000
            );
        }
    }
    let other: Vec<&str> = runners
        .iter()
        .copied()
        .filter(|r| *r != REFERENCE_RUNNER)
        .collect();
    for runner in other {
        let mut rows = Vec::new();
        for f in Family::ALL {
            let c = format!("sa:{}", f.name());
            let get = |cfg: &str| {
                recs.iter()
                    .find(|(_, r)| r.runner == runner && r.config == cfg && r.corpus == c)
                    .and_then(|(_, r)| r.p50_ms)
            };
            if let (Some(a), Some(b)) = (get("speedup-1"), get("speedup-4")) {
                rows.push(format!("| {} | {a:.1} | {b:.1} | {:.3} |", f.name(), a / b));
            }
        }
        if !rows.is_empty() {
            out!(s, "\n{runner}（只作对照，不进入判定）：\n");
            out!(s, "| 族 | p50 1 线程 ms | p50 4 线程 ms | 加速比 |");
            out!(s, "|---|---:|---:|---:|");
            for row in rows {
                out!(s, "{row}");
            }
        }
    }
    out!(s, "\n### 判定输入\n");
    out!(
        s,
        "- 规则 ①「{}」：全部一致 = {}（不一致或失败的记录 {} 个）。",
        RULES[0],
        v.consistent,
        v.failures.len()
    );
    for f in &v.failures {
        out!(s, "  - {f}");
    }
    out!(
        s,
        "- 三平台齐全（{}，每个 runner 至少一个 runs ≥ {DEFAULT_RUNS} 的记录）= {}。",
        PLATFORMS.join("、"),
        v.platforms_complete
    );
    out!(
        s,
        "- 规则 ②「{}」：S-A I64_1E6_P50_MS = {} ms，BUDGET_MS = {} ms，单线程超预算 = {}；4 线程加速比（单线程 p50 最大的族）= {}，≥ 1.5 = {}。",
        RULES[1],
        sa.i64_1e6_p50_ms,
        sa.budget_ms,
        v.over_budget,
        v.speedup_x1000.map_or("无数据".into(), |x| format!("{}.{:03}", x / 1000, x % 1000)),
        v.speedup_x1000.is_some_and(|x| x >= SPEEDUP_MIN_X1000)
    );
    out!(s, "- D10_FUTURE={}", v.value);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sa() -> SaDecision {
        SaDecision {
            budget_ms: 5000,
            i64_1e6_p50_ms: 1070,
            scale_s: 1,
            epsilon_nm: 100,
        }
    }

    #[test]
    fn gate_reads_the_decision_section_and_stops_on_flips() {
        const OK: &str = "# S-A\n\n## Concerns\n\nE6=flipped\n\n## Decision\n\nBUDGET_MS=5000\n\
I64_1E6_P50_MS=1070\nD3_ENGINE=i64\nSCALE_S=1\nE6=adopted\nEPSILON_NM=100\n";
        assert_eq!(sa_gate_text(OK), Ok(sa()));
        assert!(sa_gate_text(&OK.replace("E6=adopted", "E6=flipped"))
            .unwrap_err()
            .contains("plan --revise"));
        assert!(
            sa_gate_text(&OK.replace("D3_ENGINE=i64", "D3_ENGINE=reevaluate"))
                .unwrap_err()
                .contains("plan --revise")
        );
        assert!(sa_gate_text(&OK.replace("EPSILON_NM=100\n", ""))
            .unwrap_err()
            .contains("EPSILON_NM"));
        let real = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/spikes/S-A.md"
        ))
        .expect("docs/spikes/S-A.md");
        assert_eq!(sa_gate_text(&real), Ok(sa()));
    }

    #[test]
    fn configs_parse_and_default_list_is_complete() {
        let c = Config::parse("auto-nproc", 22).unwrap();
        assert_eq!((c.mode, c.threads), (Mode::Auto, 22));
        assert_eq!(
            c.rayon_env(),
            vec![("RAYON_NUM_THREADS".into(), "22".into())]
        );
        let p = Config::parse("pool-3", 22).unwrap();
        assert!(p.rayon_env().is_empty());
        assert!(!Config::parse("baseline", 4).unwrap().feature_mt());
        assert!(!Config::parse("none", 4).unwrap().multithreading());
        assert!(Config::parse("auto-0", 4).is_err());
        assert!(Config::parse("bogus-1", 4).is_err());
        let d = default_configs();
        assert_eq!(d.len(), 2 + 2 * 8 + 3 + 2);
        for c in d {
            assert!(Config::parse(&c, 4).is_ok(), "{c}");
        }
    }

    /// E6 segment counts of the S-B layers against the i_overlay thresholds.
    #[test]
    fn layers_reach_the_parallel_thresholds_and_control_stays_small() {
        let d = Discretizer::new(100, TRIG);
        let count = |name: &str| {
            let l = layer(name, 100).unwrap();
            distinct_segments(&polygonize(&d, &l.positive, 1))
        };
        let parallel = count("parallel_path");
        let tie = count("tie");
        let control = count("control");
        assert!(parallel > 32_000, "parallel_path: {parallel}");
        assert!(tie > 32_000, "tie: {tie}");
        assert!(control < 2_000, "control: {control}");
    }

    #[test]
    fn distinct_segments_ignores_direction_duplicates_and_zero_length() {
        use i_overlay::i_float::int::point::IntPoint;
        let sq = |o: i64| -> IntContour<i64> {
            vec![
                IntPoint::new(o, 0),
                IntPoint::new(o + 10, 0),
                IntPoint::new(o + 10, 10),
                IntPoint::new(o + 10, 10),
                IntPoint::new(o, 10),
            ]
        };
        let mut rev = sq(0);
        rev.reverse();
        assert_eq!(distinct_segments(&[sq(0), rev, sq(10)]), 4 + 3);
    }

    fn rec(runner: &str, config: &str, corpus: &str, h: &str, p50: f64) -> Record {
        Record {
            runner: runner.into(),
            config: config.into(),
            build: "release".into(),
            threads: 1,
            runs: DEFAULT_RUNS,
            corpus: corpus.into(),
            strategy: "auto".into(),
            multithreading: true,
            pool: false,
            feature_mt: true,
            rayon_threads: vec![Some(1); DEFAULT_RUNS],
            hash_ordered: vec![h.into(); DEFAULT_RUNS],
            hash_sorted: vec!["s".into(); DEFAULT_RUNS],
            area_i128: vec![Some("2".into()); DEFAULT_RUNS],
            samples_ms: vec![p50; DEFAULT_RUNS],
            p50_ms: Some(p50),
            input_edges: 0,
            union_input_segments: 0,
            union_output_vertices: 0,
            output_vertices: 0,
            shapes: 0,
            holes: 0,
            rustc: String::new(),
            os: String::new(),
            arch: String::new(),
            cpus: 4,
            failures: Vec::new(),
        }
    }

    #[test]
    fn verdict_follows_the_two_rules() {
        let mut recs: Vec<Record> = PLATFORMS
            .iter()
            .map(|p| rec(p, "auto-4", "tie", "h", 1.0))
            .collect();
        for f in Family::ALL {
            let c = format!("sa:{}", f.name());
            recs.push(rec(REFERENCE_RUNNER, "speedup-1", &c, "x", 6000.0));
            recs.push(rec(REFERENCE_RUNNER, "speedup-4", &c, "x", 3000.0));
        }
        let within = verdict(&recs, &sa());
        assert!(within.consistent && within.platforms_complete);
        assert_eq!(within.speedup_x1000, Some(2000));
        assert_eq!(within.value, "closed", "single thread within budget");
        let over = SaDecision {
            i64_1e6_p50_ms: 6000,
            ..sa()
        };
        assert_eq!(verdict(&recs, &over).value, "eligible");
        let mut odd = recs.clone();
        odd[1].hash_ordered[7] = "other".into();
        assert_eq!(verdict(&odd, &over).value, "closed", "one hash differs");
        let mut slow = recs.clone();
        for r in slow.iter_mut().filter(|r| r.config == "speedup-4") {
            r.p50_ms = Some(4500.0);
        }
        assert_eq!(verdict(&slow, &over).value, "closed", "speedup < 1.5");
        let no_mac: Vec<Record> = recs
            .iter()
            .filter(|r| r.runner != "github-macos-latest")
            .cloned()
            .collect();
        assert_eq!(
            verdict(&no_mac, &over).value,
            "closed",
            "a platform is missing"
        );
    }
}
