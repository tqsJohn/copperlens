//! copperlens-corpus 外部语料 L0 / L1 / L2 验证：只在 `--features corpus-validation` 下构建（Cargo.toml 的
//! required-features），由 CI 的 corpus 作业阻断运行。
//!
//! 语料按 fixtures/external/copperlens-corpus/pin.tsv（唯一 pin 来源）由 scripts/fixtures/fetch-corpus.sh
//! 浅取到 fixtures/external/.cache/_copperlens-corpus/<commit>/（gitignored，板文件永不入库）。
//!
//! - L0：缓存 .git/HEAD 等于 pin 且工作树干净（git status --porcelain --untracked-files=all 无输出，
//!   含未跟踪文件）；manifest.toml 的 [facts] 与本文件的 FACTS 映射表双向一致且 unit 相同
//!   （未映射即硬失败）；truth.toml 按 schema 2 严格解析（serde deny_unknown_fields）；board.zip 的
//!   SHA-256 等于 meta.toml 的 board_zip_sha256；known-defects.tsv 合法且不陈旧。L0 失败不可豁免。
//! - L1：每块板 inspect / measure / audit / render 各运行 3 次（RAYON_NUM_THREADS 1 / 4 / 16），要求退出码
//!   0、stdout 为 `ok: true` 的 JSON 且逐字节一致；render 的 PNG 3 次一致且等于 data.sha256；inspect 的
//!   status 为 ok、files 非空且无未识别文件、copper_layer_count ≥ 1。measure / audit / render 的 status
//!   与耗时只作度量。
//! - L2：truth 事实按 FACTS 取自 inspect / measure 第 1 次输出（取不到值即该事实失败，不当 0）；无容差时
//!   整数精确相等，有容差时 `|actual - expect| <= max(abs_tol, rel_tol * |expect|)`。measure 的 uncertain
//!   只在 CORPUS-FACT 行标出，不影响判定。
//! - known-defects：只能登记 `fact:<name>` 与 WAIVABLE_L1。登记的 L1 检查失败、登记的事实取不到值为
//!   xfail（不失败）；事实取到值但与真值不符时，登记与否都失败；登记项通过为 xpass（失败，须删除该行），
//!   登记的板或事实已不在语料中时失败。
//!
//! 运行：`cargo test --release -p copperlens --features corpus-validation --test corpus_validation --locked -- --nocapture`

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");
/// 每条命令的运行次数；RAYON_NUM_THREADS 依次轮换（与 golden.rs 一致）
const REPEAT: usize = 3;
const RAYON_THREADS: [&str; REPEAT] = ["1", "4", "16"];
/// 单次调用超时，只用来抓挂死（wall time 只作度量，不作判据）
const TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(50);
const CACHE_DIR: &str = "fixtures/external/.cache/_copperlens-corpus";
const REGISTRY_DIR: &str = "fixtures/external/copperlens-corpus";
const FETCH_HINT: &str = "run bash scripts/fixtures/fetch-corpus.sh first";

const PIN_HEADER: &str = "url\tcommit";
const DEFECTS_HEADER: &str = "board\tcheck\tissue\treason";
/// 可以登记到 known-defects.tsv 的 L1 检查；其余 L1 失败（超时、panic、退出码非 0、JSON 非法、ok 不为
/// true、多次输出不一致、缺 PNG）一律不可豁免
const WAIVABLE_L1: [&str; 5] = [
    "l1:inspect:blocked",
    "l1:inspect:unrecognized_file",
    "l1:inspect:no_copper",
    "l1:inspect:no_files",
    "l1:render:image_sha_mismatch",
];

/// L1 运行的 copperlens 子命令
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cmd {
    Inspect,
    Measure,
    Audit,
    Render,
}

impl Cmd {
    const ALL: [Cmd; 4] = [Cmd::Inspect, Cmd::Measure, Cmd::Audit, Cmd::Render];

    /// 子命令参数；zip 为绝对路径，render 的 --out 相对子进程工作目录（临时目录）
    fn argv(self, zip: &Path) -> Vec<OsString> {
        let tail: &[&str] = match self {
            Cmd::Inspect | Cmd::Measure => &["--json"],
            Cmd::Audit => &["--profile", "jlcpcb", "--json"],
            Cmd::Render => &["--out", "render.png", "--dpi", "600", "--json"],
        };
        let mut argv = vec![OsString::from(self.name()), zip.as_os_str().to_owned()];
        argv.extend(tail.iter().map(OsString::from));
        argv
    }

    fn name(self) -> &'static str {
        match self {
            Cmd::Inspect => "inspect",
            Cmd::Measure => "measure",
            Cmd::Audit => "audit",
            Cmd::Render => "render",
        }
    }
}

/// manifest [facts] 的 unit
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Count,
    Nm,
    Um2,
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Unit::Count => "count",
            Unit::Nm => "nm",
            Unit::Um2 => "um2",
        }
    }
}

fn parse_unit(s: &str) -> Option<Unit> {
    match s {
        "count" => Some(Unit::Count),
        "nm" => Some(Unit::Nm),
        "um2" => Some(Unit::Um2),
        _ => None,
    }
}

/// 从命令 JSON 中取事实值的方式
enum Extract {
    /// docs[0] 中指针处的值本身
    Pointer(&'static str),
    /// docs[0] 中指针处数组的长度
    Len(&'static str),
    /// 一个铜层的测量值：先在 inspect 中定层，再按 path 取 measure 的同一层
    Copper { layer: CopperLayer, metric: Metric },
    /// 全板最小环宽：plated 与 unknown_plating（未声明镀铜按镀铜计）中较小的一个
    AnnularRing,
}

/// 铜层；Inner(n) 为自顶向下第 n 个内层（叠层第 n + 1 层铜）
#[derive(Debug, Clone, Copy)]
enum CopperLayer {
    Top,
    Bottom,
    Inner(u64),
}

/// measure 的一项铜层测量
#[derive(Debug, Clone, Copy)]
enum Metric {
    Area,
    Spacing,
    Width,
}

/// 取值前必须满足的前置条件（查 docs[0]）；不满足时事实判失败，不比较数值
enum Guard {
    None,
    Bool(&'static str, bool),
    Str(&'static str, &'static str),
}

/// 一个 corpus 事实名到 copperlens 命令输出的映射；docs 为取值要用的命令输出的标签
struct FactDef {
    name: &'static str,
    docs: &'static [&'static str],
    unit: Unit,
    extract: Extract,
    guard: Guard,
}

/// 标签 → 命令第 1 次输出；有不可豁免 L1 失败的命令不在其中
type Docs = BTreeMap<&'static str, Value>;

const fn copper(name: &'static str, layer: CopperLayer, metric: Metric) -> FactDef {
    FactDef {
        name,
        docs: &["inspect", "measure"],
        unit: match metric {
            Metric::Area => Unit::Um2,
            Metric::Spacing | Metric::Width => Unit::Nm,
        },
        extract: Extract::Copper { layer, metric },
        guard: Guard::None,
    }
}

/// corpus manifest [facts] 的全部事实名（双向一致，未映射即 L0 硬失败）
const FACTS: [FactDef; 26] = [
    FactDef {
        name: "copper_layer_count",
        docs: &["inspect"],
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/copper_layer_count"),
        guard: Guard::None,
    },
    FactDef {
        name: "file_count",
        docs: &["inspect"],
        unit: Unit::Count,
        extract: Extract::Len("/data/files"),
        guard: Guard::None,
    },
    FactDef {
        name: "total_hits",
        docs: &["inspect"],
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/holes/total_hits"),
        guard: Guard::Bool("/data/board/holes/counts_trusted", true),
    },
    FactDef {
        name: "total_slots",
        docs: &["inspect"],
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/holes/total_slots"),
        guard: Guard::Bool("/data/board/holes/counts_trusted", true),
    },
    FactDef {
        name: "job_layer_number",
        docs: &["inspect"],
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/job/layer_number"),
        guard: Guard::None,
    },
    FactDef {
        name: "outline_width",
        docs: &["inspect"],
        unit: Unit::Nm,
        extract: Extract::Pointer("/data/board/outline/width_nm"),
        guard: Guard::Str("/data/board/outline/source", "profile_layer"),
    },
    FactDef {
        name: "outline_height",
        docs: &["inspect"],
        unit: Unit::Nm,
        extract: Extract::Pointer("/data/board/outline/height_nm"),
        guard: Guard::Str("/data/board/outline/source", "profile_layer"),
    },
    copper("copper_area_top", CopperLayer::Top, Metric::Area),
    copper("copper_area_bottom", CopperLayer::Bottom, Metric::Area),
    copper("copper_area_inner1", CopperLayer::Inner(1), Metric::Area),
    copper("copper_area_inner2", CopperLayer::Inner(2), Metric::Area),
    copper("copper_area_inner3", CopperLayer::Inner(3), Metric::Area),
    copper("copper_area_inner4", CopperLayer::Inner(4), Metric::Area),
    copper("min_spacing_top", CopperLayer::Top, Metric::Spacing),
    copper("min_spacing_bottom", CopperLayer::Bottom, Metric::Spacing),
    copper("min_spacing_inner1", CopperLayer::Inner(1), Metric::Spacing),
    copper("min_spacing_inner2", CopperLayer::Inner(2), Metric::Spacing),
    copper("min_spacing_inner3", CopperLayer::Inner(3), Metric::Spacing),
    copper("min_spacing_inner4", CopperLayer::Inner(4), Metric::Spacing),
    copper("min_line_width_top", CopperLayer::Top, Metric::Width),
    copper("min_line_width_bottom", CopperLayer::Bottom, Metric::Width),
    copper(
        "min_line_width_inner1",
        CopperLayer::Inner(1),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner2",
        CopperLayer::Inner(2),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner3",
        CopperLayer::Inner(3),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner4",
        CopperLayer::Inner(4),
        Metric::Width,
    ),
    FactDef {
        name: "min_annular_ring",
        docs: &["measure"],
        unit: Unit::Nm,
        extract: Extract::AnnularRing,
        guard: Guard::None,
    },
];

/// pin.tsv 的唯一数据行
#[derive(Debug)]
struct Pin {
    url: String,
    commit: String,
}

/// manifest.toml 中本测试用到的部分（不 deny_unknown_fields：[policy] 等由 corpus 自己校验）
#[derive(Deserialize)]
struct Manifest {
    facts: BTreeMap<String, ManifestFact>,
    boards: Vec<ManifestBoard>,
}

#[derive(Deserialize)]
struct ManifestFact {
    unit: String,
}

#[derive(Deserialize)]
struct ManifestBoard {
    id: String,
    path: String,
}

/// meta.toml 中本测试用到的字段
#[derive(Deserialize)]
struct Meta {
    board_zip_sha256: String,
}

/// truth.toml（schema 2）
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TruthFile {
    schema_version: i64,
    board: String,
    facts: Vec<TruthFact>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TruthFact {
    name: String,
    expect: toml::Value,
    source: String,
    abs_tol: Option<toml::Value>,
    rel_tol: Option<toml::Value>,
}

/// 校验后的 expect：TOML Integer 才算整数（Float 4.0 不算）
#[derive(Debug, Clone, Copy, PartialEq)]
enum Number {
    Int(i64),
    Float(f64),
}

impl Number {
    fn as_f64(self) -> f64 {
        match self {
            Number::Int(i) => i as f64,
            Number::Float(f) => f,
        }
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Number::Int(i) => write!(f, "{i}"),
            Number::Float(x) => write!(f, "{x}"),
        }
    }
}

/// 容差；缺省的一项按 0 计
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tol {
    abs: f64,
    rel: f64,
}

/// 校验后的一条 truth 事实
#[derive(Debug, Clone, PartialEq)]
struct Fact {
    name: String,
    expect: Number,
    tol: Option<Tol>,
}

/// known-defects.tsv 的一行；line 为文件物理行号（表头为第 1 行）
#[derive(Debug)]
struct Defect {
    line: usize,
    board: String,
    check: String,
    issue: String,
    reason: String,
}

/// 从命令 JSON 取事实值失败的原因
#[derive(Debug)]
enum FactError {
    Missing(String),
    Blocked(String),
    NotApplicable(String),
    Type(String),
    Guard(String),
}

/// 取到的事实值；uncertain 为 measure 对该值的标记
#[derive(Debug, PartialEq)]
struct Known {
    value: Value,
    uncertain: bool,
}

impl fmt::Display for FactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FactError::Missing(pointer) => write!(f, "missing {pointer}"),
            FactError::Blocked(pointer) => write!(f, "blocked (null) {pointer}"),
            FactError::NotApplicable(detail) => write!(f, "not_applicable {detail}"),
            FactError::Type(detail) => write!(f, "type {detail}"),
            FactError::Guard(detail) => write!(f, "guard {detail}"),
        }
    }
}

/// 一项检查的判定结果（检查是否失败 × 是否登记在 known-defects.tsv）
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Pass,
    Fail,
    XFail,
    XPass,
}

impl Outcome {
    fn name(&self) -> &'static str {
        match self {
            Outcome::Pass => "pass",
            Outcome::Fail => "fail",
            Outcome::XFail => "xfail",
            Outcome::XPass => "xpass",
        }
    }
}

/// 通过 L0 的语料
struct Corpus {
    commit: String,
    boards: Vec<Board>,
    defects: Vec<Defect>,
}

/// 一块板：board.zip 的绝对路径与校验后的 truth 事实
struct Board {
    id: String,
    zip: PathBuf,
    facts: Vec<Fact>,
}

/// 一次运行的结果
struct Rep {
    /// None：超时被杀或被信号终止
    code: Option<i32>,
    timed_out: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// render 写出的 render.png（其他命令为 None）
    png: Option<Vec<u8>>,
    wall: Duration,
}

/// 一项 L1 失败；check 形如 l1:<cmd>:<code>
#[derive(Debug)]
struct Failure {
    check: String,
    detail: String,
    waivable: bool,
}

/// 一块板的判定汇总
#[derive(Default)]
struct Tally {
    facts_pass: usize,
    xfail: usize,
    xpass: usize,
    failures: usize,
    l1_failed: bool,
}

#[test]
fn corpus_validation() {
    let corpus = load_corpus(&repo_root()).unwrap_or_else(|problems| {
        panic!("{} L0 problem(s):\n{}", problems.len(), problems.join("\n"))
    });
    let facts_total: usize = corpus.boards.iter().map(|board| board.facts.len()).sum();
    println!(
        "CORPUS-PIN commit={} boards={} facts={facts_total} known_defects={}",
        corpus.commit,
        corpus.boards.len(),
        corpus.defects.len()
    );
    let registry: BTreeMap<(&str, &str), &Defect> = corpus
        .defects
        .iter()
        .map(|defect| ((defect.board.as_str(), defect.check.as_str()), defect))
        .collect();

    let mut total = Tally::default();
    let mut blocking = Vec::new();
    for board in &corpus.boards {
        let tally = check_board(board, &registry, &mut blocking);
        println!(
            "CORPUS-BOARD {} l1={} facts={} pass={} xfail={} xpass={} failures={}",
            board.id,
            if tally.l1_failed { "fail" } else { "pass" },
            board.facts.len(),
            tally.facts_pass,
            tally.xfail,
            tally.xpass,
            tally.failures
        );
        total.facts_pass += tally.facts_pass;
        total.xfail += tally.xfail;
        total.xpass += tally.xpass;
        total.failures += tally.failures;
    }
    println!(
        "CORPUS-SUMMARY boards={} facts={facts_total} pass={} xfail={} xpass={} failures={}",
        corpus.boards.len(),
        total.facts_pass,
        total.xfail,
        total.xpass,
        total.failures
    );
    assert!(
        total.failures == 0 && total.xpass == 0,
        "copperlens-corpus: {} failure(s), {} xpass:\n{}",
        total.failures,
        total.xpass,
        blocking.join("\n")
    );
}

#[test]
fn timeout_kills_a_child_that_does_not_exit() {
    // mcp 在 stdin 未关闭时一直等待请求
    let mut child = Command::new(BIN)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {BIN} mcp: {e}"));
    let stdin = child.stdin.take();
    assert_eq!(
        wait_with_timeout(&mut child, Duration::from_millis(300)),
        None
    );
    assert!(child.try_wait().expect("poll child").is_some());
    drop(stdin);
}

#[test]
fn l1_failures_classify_exit_json_ok_and_determinism() {
    let stderr = b"line one\nthread 'main' panicked at boom\n";
    let ok = br#"{"ok":true,"status":"ok","data":{}}"#;
    let rep = |code: Option<i32>, stdout: &[u8]| Rep {
        code,
        timed_out: false,
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
        png: None,
        wall: Duration::from_millis(5),
    };
    let checks = |cmd: Cmd, reps: &[Rep]| -> Vec<String> {
        l1_failures(cmd, reps)
            .0
            .into_iter()
            .map(|failure| failure.check)
            .collect()
    };

    assert_eq!(
        checks(
            Cmd::Measure,
            &[rep(Some(0), ok), rep(Some(0), ok), rep(Some(0), ok)]
        ),
        Vec::<String>::new()
    );
    for (code, expected) in [
        (Some(101), "l1:measure:panic"),
        (Some(2), "l1:measure:exit_nonzero"),
        (None, "l1:measure:exit_nonzero"),
    ] {
        let (failures, _) = l1_failures(Cmd::Measure, &[rep(code, ok)]);
        let failure = failures
            .iter()
            .find(|failure| failure.check == expected)
            .unwrap_or_else(|| panic!("{code:?}: expected {expected}, got {failures:?}"));
        assert!(
            failure
                .detail
                .contains("stderr: thread 'main' panicked at boom"),
            "{failure:?}"
        );
    }
    let mut hung = rep(None, b"");
    hung.timed_out = true;
    let (failures, doc) = l1_failures(Cmd::Audit, &[hung]);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].check, "l1:audit:timeout");
    assert!(failures[0]
        .detail
        .contains("stderr: thread 'main' panicked at boom"));
    assert!(doc.is_none());
    assert_eq!(stderr_tail(&[b'x'; 300]).len(), 200);
    assert_eq!(stderr_tail(b""), "-");
    assert_eq!(stderr_tail(b"  a \t b  \n\n"), "a b");

    assert_eq!(
        checks(Cmd::Measure, &[rep(Some(0), b"[]")]),
        ["l1:measure:json_invalid"]
    );
    assert_eq!(
        checks(Cmd::Measure, &[rep(Some(0), br#"{"ok":false}"#)]),
        ["l1:measure:not_ok"]
    );
    assert_eq!(
        checks(
            Cmd::Measure,
            &[rep(Some(0), ok), rep(Some(0), br#"{"ok":true}"#)]
        ),
        ["l1:measure:nondeterministic_stdout"]
    );

    let png = b"png".to_vec();
    let sha = format!("{:x}", Sha256::digest(&png));
    let render_ok = format!(r#"{{"ok":true,"status":"ok","data":{{"sha256":"{sha}"}}}}"#);
    let render = |stdout: &str, png: Option<&[u8]>| Rep {
        png: png.map(<[u8]>::to_vec),
        ..rep(Some(0), stdout.as_bytes())
    };
    let good = || render(&render_ok, Some(&png));
    assert_eq!(
        checks(Cmd::Render, &[good(), good(), good()]),
        Vec::<String>::new()
    );
    assert_eq!(
        checks(Cmd::Render, &[good(), render(&render_ok, None)]),
        ["l1:render:no_image"]
    );
    assert_eq!(
        checks(Cmd::Render, &[good(), render(&render_ok, Some(b"other"))]),
        ["l1:render:nondeterministic_image"]
    );
    for stdout in [
        r#"{"ok":true,"status":"ok","data":{"sha256":"00"}}"#,
        r#"{"ok":true,"status":"ok","data":{"sha256":null}}"#,
    ] {
        let (failures, _) = l1_failures(Cmd::Render, &[render(stdout, Some(&png))]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert_eq!(failures[0].check, "l1:render:image_sha_mismatch");
        assert!(failures[0].waivable);
    }

    let (failures, _) = l1_failures(
        Cmd::Inspect,
        &[
            rep(Some(0), br#"{"ok":true,"status":"blocked","data":{}}"#),
            rep(Some(2), b"[]"),
        ],
    );
    let waivable: Vec<(&str, bool)> = failures
        .iter()
        .map(|failure| (failure.check.as_str(), failure.waivable))
        .collect();
    assert_eq!(
        waivable,
        [
            ("l1:inspect:exit_nonzero", false),
            ("l1:inspect:json_invalid", false),
            ("l1:inspect:nondeterministic_stdout", false),
            ("l1:inspect:blocked", true),
            ("l1:inspect:no_files", true),
            ("l1:inspect:no_copper", true),
        ]
    );
}

#[test]
fn inspect_structure_flags_waivable_codes() {
    let doc = || {
        serde_json::json!({
            "ok": true,
            "status": "ok",
            "data": {
                "files": [{"path": "board.zip!/a.gbr", "format": "gerber"}],
                "board": {"copper_layer_count": 2}
            }
        })
    };
    let checks = |doc: &Value| -> Vec<String> {
        inspect_structure(doc)
            .into_iter()
            .map(|failure| {
                assert!(failure.waivable, "{failure:?}");
                failure.check
            })
            .collect()
    };
    assert_eq!(checks(&doc()), Vec::<String>::new());

    let mut blocked = doc();
    blocked["status"] = Value::from("blocked");
    assert_eq!(checks(&blocked), ["l1:inspect:blocked"]);
    let mut no_files = doc();
    no_files["data"]["files"] = serde_json::json!([]);
    assert_eq!(checks(&no_files), ["l1:inspect:no_files"]);
    let mut unrecognized = doc();
    unrecognized["data"]["files"] = (0..25)
        .map(|i| serde_json::json!({"path": format!("board.zip!/f{i}.txt"), "format": null}))
        .collect();
    let failures = inspect_structure(&unrecognized);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].check, "l1:inspect:unrecognized_file");
    assert!(failures[0].detail.contains("board.zip!/f19.txt"));
    assert!(!failures[0].detail.contains("board.zip!/f20.txt"));
    assert!(failures[0].detail.contains("5 more"));
    for count in [Value::Null, Value::from(0)] {
        let mut no_copper = doc();
        no_copper["data"]["board"]["copper_layer_count"] = count;
        assert_eq!(checks(&no_copper), ["l1:inspect:no_copper"]);
    }
}

#[test]
fn pin_parser_accepts_one_https_row_and_rejects_malformed_ones() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let pin = parse_pin(&format!(
        "{PIN_HEADER}\nhttps://example.org/corpus.git\t{sha}\n"
    ))
    .expect("valid pin");
    assert_eq!(pin.url, "https://example.org/corpus.git");
    assert_eq!(pin.commit, sha);

    let row = |url: &str, commit: &str| format!("{PIN_HEADER}\n{url}\t{commit}\n");
    let url = "https://example.org/corpus.git";
    for (text, error) in [
        (format!("{PIN_HEADER}\r\n{url}\t{sha}\r\n"), "LF"),
        (format!("url commit\n{url}\t{sha}\n"), "header"),
        (format!("{PIN_HEADER}\n"), "no pin row"),
        (
            format!("{PIN_HEADER}\n{url}\t{sha}\n{url}\t{sha}\n"),
            "exactly one",
        ),
        (
            format!("{PIN_HEADER}\n{url}\t{sha}\textra\n"),
            "2 tab-separated fields",
        ),
        (row("", sha), "empty field"),
        (row("http://example.org/corpus.git", sha), "https://"),
        (row(url, "0123456"), "40 lowercase hex"),
        (row(url, &sha.to_uppercase()), "40 lowercase hex"),
    ] {
        let result = parse_pin(&text);
        assert!(
            result.as_ref().is_err_and(|e| e.contains(error)),
            "{text:?}: expected an error containing {error:?}, got {result:?}"
        );
    }
}

#[test]
fn facts_table_and_manifest_vocabulary_must_match_both_ways() {
    let manifest = |facts: &[(&str, &str)]| {
        let mut text = String::from("[[boards]]\nid = \"b\"\npath = \"boards/b\"\n");
        for (name, unit) in facts {
            text.push_str(&format!("[facts.{name}]\nunit = \"{unit}\"\n"));
        }
        parse_manifest(&text).expect("valid manifest")
    };
    let all = [
        ("copper_layer_count", "count"),
        ("file_count", "count"),
        ("total_hits", "count"),
        ("total_slots", "count"),
        ("job_layer_number", "count"),
        ("outline_width", "nm"),
        ("outline_height", "nm"),
        ("copper_area_top", "um2"),
        ("copper_area_bottom", "um2"),
        ("copper_area_inner1", "um2"),
        ("copper_area_inner2", "um2"),
        ("copper_area_inner3", "um2"),
        ("copper_area_inner4", "um2"),
        ("min_spacing_top", "nm"),
        ("min_spacing_bottom", "nm"),
        ("min_spacing_inner1", "nm"),
        ("min_spacing_inner2", "nm"),
        ("min_spacing_inner3", "nm"),
        ("min_spacing_inner4", "nm"),
        ("min_line_width_top", "nm"),
        ("min_line_width_bottom", "nm"),
        ("min_line_width_inner1", "nm"),
        ("min_line_width_inner2", "nm"),
        ("min_line_width_inner3", "nm"),
        ("min_line_width_inner4", "nm"),
        ("min_annular_ring", "nm"),
    ];
    assert_eq!(check_mapping(&manifest(&all).facts), Vec::<String>::new());

    let stale = check_mapping(&manifest(&all[..25]).facts);
    assert!(
        stale.len() == 1 && stale[0].contains("min_annular_ring") && stale[0].contains("(stale)"),
        "{stale:?}"
    );

    let mut extra = all.to_vec();
    extra.push(("board_thickness", "nm"));
    let unmapped = check_mapping(&manifest(&extra).facts);
    assert!(
        unmapped.len() == 1
            && unmapped[0].contains("board_thickness")
            && unmapped[0].contains("(unmapped)"),
        "{unmapped:?}"
    );

    let mut wrong_unit = all.to_vec();
    wrong_unit[1] = ("file_count", "nm");
    let unit = check_mapping(&manifest(&wrong_unit).facts);
    assert!(
        unit.len() == 1 && unit[0].contains("file_count") && unit[0].contains("unit"),
        "{unit:?}"
    );

    assert_eq!(FACTS.len(), 26);
    let mut names: Vec<&str> = FACTS.iter().map(|def| def.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), FACTS.len(), "FACTS names must be unique");
    let labels = Cmd::ALL.map(Cmd::name);
    assert!(FACTS
        .iter()
        .all(|def| !def.docs.is_empty() && def.docs.iter().all(|doc| labels.contains(doc))));
    assert_eq!(
        [Cmd::Inspect, Cmd::Measure, Cmd::Audit, Cmd::Render].map(Cmd::name),
        ["inspect", "measure", "audit", "render"]
    );
    assert_eq!(
        fact_def("file_count").map(|def| def.unit),
        Some(Unit::Count)
    );
    assert!(fact_def("nope").is_none());
}

#[test]
fn manifest_parser_reads_boards_and_rejects_bad_paths() {
    let facts = "[facts.file_count]\nunit = \"count\"\ndescription = \"members\"\n";
    let board = |id: &str, path: &str| {
        format!(
            "[[boards]]\nid = \"{id}\"\neda = \"kicad\"\ncategory = \"kicad\"\npath = \"{path}\"\n"
        )
    };
    let valid = format!(
        "schema_version = 1\n[policy]\nmin_boards_total = 2\n{facts}{}{}",
        board("kicad-a", "boards/kicad-a"),
        board("eagle-b", "boards/eagle-b")
    );
    let manifest = parse_manifest(&valid).expect("valid manifest");
    let ids: Vec<&str> = manifest.boards.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["kicad-a", "eagle-b"]);
    assert_eq!(manifest.facts["file_count"].unit, "count");

    for (text, error) in [
        (
            format!(
                "{facts}{}{}",
                board("a", "boards/a"),
                board("a", "boards/a")
            ),
            "duplicate",
        ),
        (format!("{facts}{}", board("a", "boards/other")), "path"),
        (format!("{facts}{}", board("..", "boards/..")), "id"),
        (
            format!("{facts}{}", board("Kicad-a", "boards/Kicad-a")),
            "id",
        ),
        (format!("boards = []\n{facts}"), "[[boards]]"),
        (board("a", "boards/a"), "facts"),
    ] {
        let result = parse_manifest(&text).map(|_| ());
        assert!(
            result
                .as_ref()
                .is_err_and(|e| e.iter().any(|p| p.contains(error))),
            "{text:?}: expected an error containing {error:?}, got {result:?}"
        );
    }
}

#[test]
fn truth_parser_accepts_schema_2_and_rejects_invalid_facts() {
    let vocab = test_vocab();
    let truth = |facts: &str| format!("schema_version = 2\nboard = \"b\"\n{facts}");
    let fact = |body: &str| format!("[[facts]]\n{body}\nsource = \"s\"\n");
    let valid = truth(&format!(
        "{}{}{}",
        fact("name = \"copper_layer_count\"\nexpect = 4"),
        fact("name = \"outline_width\"\nexpect = 40000000\nabs_tol = 500000"),
        fact("name = \"outline_height\"\nexpect = 30250000.5\nrel_tol = 0.01")
    ));
    assert_eq!(
        parse_truth(&valid, "b", &vocab),
        Ok(vec![
            Fact {
                name: "copper_layer_count".to_owned(),
                expect: Number::Int(4),
                tol: None,
            },
            Fact {
                name: "outline_width".to_owned(),
                expect: Number::Int(40_000_000),
                tol: Some(Tol {
                    abs: 500_000.0,
                    rel: 0.0,
                }),
            },
            Fact {
                name: "outline_height".to_owned(),
                expect: Number::Float(30_250_000.5),
                tol: Some(Tol {
                    abs: 0.0,
                    rel: 0.01,
                }),
            },
        ])
    );

    let count = |expect: &str| fact(&format!("name = \"file_count\"\nexpect = {expect}"));
    for (text, error) in [
        (
            truth(&fact("name = \"file_count\"\nexpect = 4\nunit = \"count\"")),
            "unknown field",
        ),
        (
            format!("extra = 1\n{}", truth(&count("4"))),
            "unknown field",
        ),
        (
            format!("schema_version = 1\nboard = \"b\"\n{}", count("4")),
            "schema_version",
        ),
        (
            format!("schema_version = 2\nboard = \"other\"\n{}", count("4")),
            "board",
        ),
        (truth("facts = []\n"), "at least one fact"),
        (truth(&format!("{}{}", count("4"), count("5"))), "duplicate"),
        (
            truth(&fact("name = \"board_thickness\"\nexpect = 1")),
            "not in manifest",
        ),
        (
            truth(&fact("name = \"File_count\"\nexpect = 1")),
            "name must match",
        ),
        (truth(&count("nan")), "finite number"),
        (truth(&count("inf")), "finite number"),
        (truth(&count("-inf")), "finite number"),
        (truth(&count("true")), "finite number"),
        (truth(&count("\"4\"")), "finite number"),
        (truth(&count("4.0\nabs_tol = 1")), "integer"),
        (
            truth(&fact("name = \"outline_width\"\nexpect = 1.5")),
            "integer",
        ),
        (truth(&count("4\nabs_tol = -1")), "abs_tol"),
        (truth(&count("4\nrel_tol = nan")), "rel_tol"),
        (truth(&count("4\nabs_tol = \"1\"")), "abs_tol"),
        (
            truth("[[facts]]\nname = \"file_count\"\nexpect = 4\n"),
            "source",
        ),
        (
            truth("[[facts]]\nname = \"file_count\"\nexpect = 4\nsource = \"  \"\n"),
            "source is required",
        ),
    ] {
        let result = parse_truth(&text, "b", &vocab);
        assert!(
            result
                .as_ref()
                .is_err_and(|e| e.iter().any(|p| p.contains(error))),
            "{text:?}: expected an error containing {error:?}, got {result:?}"
        );
    }
}

#[test]
fn meta_parser_reads_board_zip_sha256() {
    let sha = "0123456789abcdef".repeat(4);
    assert_eq!(
        parse_meta_sha(&format!(
            "title = \"t\"\nlicense = \"MIT\"\nboard_zip_sha256 = \"{sha}\"\n"
        )),
        Ok(sha.clone())
    );
    for text in [
        format!("board_zip_sha256 = \"{}\"\n", sha.to_uppercase()),
        format!("board_zip_sha256 = \"{}\"\n", &sha[1..]),
        "title = \"t\"\n".to_owned(),
    ] {
        let result = parse_meta_sha(&text);
        assert!(
            result
                .as_ref()
                .is_err_and(|e| e.contains("board_zip_sha256")),
            "{text:?}: expected a board_zip_sha256 error, got {result:?}"
        );
    }
}

/// 6 层板的 inspect / measure 输出：每个 FACTS 事实都能取到值（单元测试用）
fn six_layer_docs() -> Docs {
    let copper = [
        ("top.gbr", "copper_top", 1),
        ("in1.gbr", "copper_inner", 2),
        ("in2.gbr", "copper_inner", 3),
        ("in3.gbr", "copper_inner", 4),
        ("in4.gbr", "copper_inner", 5),
        ("bottom.gbr", "copper_bottom", 6),
    ];
    let inspected: Vec<Value> = copper
        .iter()
        .map(|(path, role, index)| {
            serde_json::json!({"path": path, "role": role, "copper_index": index})
        })
        .collect();
    let measured: Vec<Value> = copper
        .iter()
        .map(|(path, role, index)| {
            serde_json::json!({
                "path": path,
                "role": role,
                "copper_area": {"area_mm2": {"value": f64::from(*index)}, "uncertain": false},
                "min_spacing": {"value": 1000 * index, "uncertain": false},
                "min_width": {"value": 100 * index, "uncertain": false}
            })
        })
        .collect();
    let inspect = serde_json::json!({
        "ok": true,
        "data": {
            "files": [{"path": "a.gbr"}, {"path": "b.gbr"}, {"path": "c.drl"}],
            "layers": inspected,
            "board": {
                "copper_layer_count": 6,
                "outline": {"source": "profile_layer", "width_nm": 1000, "height_nm": 2000},
                "job": {"layer_number": 6},
                "holes": {"total_hits": 10, "total_slots": 1, "counts_trusted": true}
            }
        }
    });
    let measure = serde_json::json!({
        "ok": true,
        "data": {
            "layers": measured,
            "annular_ring": {
                "plated": {"value": 150_000, "uncertain": false},
                "unknown_plating": {"not_applicable": "no_measured_holes"}
            }
        }
    });
    Docs::from([("inspect", inspect), ("measure", measure)])
}

fn extract_fact(name: &str, docs: &Docs) -> Result<Known, FactError> {
    extract(fact_def(name).expect("mapped fact"), docs)
}

#[test]
fn fact_extraction_reports_missing_blocked_type_and_guard() {
    let value = |name: &str, docs: &Docs| extract_fact(name, docs).map(|known| known.value).ok();
    let good = six_layer_docs();
    for def in &FACTS {
        assert!(extract(def, &good).is_ok(), "{}", def.name);
    }
    assert_eq!(value("file_count", &good), Some(Value::from(3)));
    assert_eq!(value("outline_height", &good), Some(Value::from(2000)));
    assert_eq!(
        value("copper_area_inner4", &good),
        Some(Value::from(5_000_000))
    );
    assert_eq!(value("min_spacing_bottom", &good), Some(Value::from(6000)));
    assert_eq!(
        value("min_line_width_inner1", &good),
        Some(Value::from(200))
    );
    assert_eq!(value("min_annular_ring", &good), Some(Value::from(150_000)));

    let edit = |label: &'static str, pointer: &str, value: Value| {
        let mut docs = six_layer_docs();
        *docs
            .get_mut(label)
            .and_then(|doc| doc.pointer_mut(pointer))
            .expect("existing pointer") = value;
        docs
    };
    let not_applicable = serde_json::json!({"not_applicable": "no_measured_holes"});
    let no_field = serde_json::json!({});
    for (name, docs, expected) in [
        (
            "copper_layer_count",
            edit("inspect", "/data/board/copper_layer_count", Value::Null),
            "blocked (null) /data/board/copper_layer_count",
        ),
        (
            "job_layer_number",
            edit("inspect", "/data/board/job", Value::Null),
            "missing /data/board/job/layer_number",
        ),
        (
            "file_count",
            edit("inspect", "/data/files", no_field.clone()),
            "type /data/files is {}, expected an array",
        ),
        (
            "outline_width",
            edit(
                "inspect",
                "/data/board/outline/source",
                Value::from("gbrjob"),
            ),
            "guard /data/board/outline/source is \"gbrjob\", expected \"profile_layer\"",
        ),
        (
            "outline_width",
            edit("inspect", "/data/board/outline", Value::Null),
            "guard /data/board/outline/source missing",
        ),
        (
            "total_hits",
            edit(
                "inspect",
                "/data/board/holes/counts_trusted",
                Value::from(false),
            ),
            "guard /data/board/holes/counts_trusted is false, expected true",
        ),
        (
            "total_slots",
            edit(
                "inspect",
                "/data/board/holes/counts_trusted",
                Value::from(false),
            ),
            "guard /data/board/holes/counts_trusted is false, expected true",
        ),
        (
            "copper_area_top",
            edit("measure", "/data/layers/0/copper_area", Value::Null),
            "blocked (null) measure layer \"top.gbr\" /copper_area",
        ),
        (
            "min_spacing_top",
            edit(
                "measure",
                "/data/layers/0/min_spacing",
                not_applicable.clone(),
            ),
            "not_applicable no_measured_holes measure layer \"top.gbr\" /min_spacing",
        ),
        (
            "min_line_width_top",
            edit("measure", "/data/layers/0/min_width", no_field),
            "missing measure layer \"top.gbr\" /min_width/value",
        ),
        (
            "min_annular_ring",
            edit("measure", "/data/annular_ring", Value::Null),
            "blocked (null) /data/annular_ring",
        ),
        (
            "min_annular_ring",
            edit("measure", "/data/annular_ring/plated", not_applicable),
            "not_applicable no_measured_holes /data/annular_ring/plated",
        ),
    ] {
        let error = extract_fact(name, &docs).expect_err("extraction must fail");
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn copper_facts_pick_the_layer_by_role_and_copper_index() {
    let value = |name: &str, docs: &Docs| extract_fact(name, docs).map(|known| known.value).ok();
    // measure 按 path 排序：in10 排在 in9 之前，与叠层顺序相反
    let docs = |inspect_layers: Value| {
        Docs::from([
            (
                "inspect",
                serde_json::json!({"data": {"layers": inspect_layers}}),
            ),
            (
                "measure",
                serde_json::json!({"data": {"layers": [
                    {"path": "bottom.gbr", "role": "copper_bottom", "min_width": {"value": 4}},
                    {"path": "in10.gbr", "role": "copper_inner", "min_width": {"value": 3}},
                    {"path": "in9.gbr", "role": "copper_inner", "min_width": {"value": 2}},
                    {"path": "top.gbr", "role": "copper_top", "min_width": {"value": 1}}
                ]}}),
            ),
        ])
    };
    let layer = |path: &str, role: &str, index: Value| serde_json::json!({"path": path, "role": role, "copper_index": index});
    let good = docs(Value::from(vec![
        layer("top.gbr", "copper_top", Value::from(1)),
        layer("in9.gbr", "copper_inner", Value::from(2)),
        layer("in10.gbr", "copper_inner", Value::from(3)),
        layer("bottom.gbr", "copper_bottom", Value::Null),
    ]));
    for (name, expected) in [
        ("min_line_width_top", 1),
        ("min_line_width_inner1", 2),
        ("min_line_width_inner2", 3),
        ("min_line_width_bottom", 4),
    ] {
        assert_eq!(value(name, &good), Some(Value::from(expected)), "{name}");
    }

    let error = |name: &str, docs: &Docs| {
        extract_fact(name, docs)
            .expect_err("extraction must fail")
            .to_string()
    };
    assert_eq!(
        error("min_line_width_inner3", &good),
        "guard expected exactly one inspect layer with role copper_inner and copper_index 4, found 0"
    );
    let duplicate = docs(Value::from(vec![
        layer("top.gbr", "copper_top", Value::from(1)),
        layer("in9.gbr", "copper_top", Value::from(1)),
        layer("gone.gbr", "copper_bottom", Value::from(2)),
    ]));
    assert_eq!(
        error("min_line_width_top", &duplicate),
        "guard expected exactly one inspect layer with role copper_top, found 2"
    );
    assert_eq!(
        error("min_line_width_bottom", &duplicate),
        "guard expected exactly one measure layer with path \"gone.gbr\", found 0"
    );
}

#[test]
fn annular_ring_takes_the_smaller_plating_class() {
    let ring = |plated: Value, unknown: Value| {
        annular_ring(&serde_json::json!({
            "data": {"annular_ring": {"plated": plated, "unknown_plating": unknown}}
        }))
        .map(|known| known.value)
        .map_err(|e| e.to_string())
    };
    let nm = |value: i64| serde_json::json!({"value": value});
    let none = || serde_json::json!({"not_applicable": "no_measured_holes"});
    assert_eq!(ring(nm(200), nm(150)), Ok(Value::from(150)));
    assert_eq!(ring(nm(150), nm(200)), Ok(Value::from(150)));
    assert_eq!(ring(nm(200), none()), Ok(Value::from(200)));
    assert_eq!(ring(none(), nm(150)), Ok(Value::from(150)));
    for (plated, unknown, error) in [
        (
            nm(200),
            Value::Null,
            "blocked (null) /data/annular_ring/unknown_plating",
        ),
        (
            Value::Null,
            nm(150),
            "blocked (null) /data/annular_ring/plated",
        ),
        (
            none(),
            Value::Null,
            "blocked (null) /data/annular_ring/unknown_plating",
        ),
        (
            none(),
            none(),
            "not_applicable no_measured_holes /data/annular_ring/plated",
        ),
        (
            serde_json::json!({"value": 1.5}),
            none(),
            "type 1.5 is not an integer",
        ),
    ] {
        assert_eq!(ring(plated, unknown), Err(error.to_owned()));
    }
}

#[test]
fn mm2_converts_to_um2_only_on_whole_quanta() {
    let um2 = |mm2: Value| mm2_to_um2(&mm2).map_err(|e| e.to_string());
    assert_eq!(
        um2(Value::from(1323.790181)),
        Ok(Value::from(1_323_790_181))
    );
    assert_eq!(um2(Value::from(0.000001)), Ok(Value::from(1)));
    assert_eq!(um2(Value::from(0)), Ok(Value::from(0)));
    for mm2 in [Value::from(1.0000005), Value::from("1.5"), Value::Null] {
        assert!(
            um2(mm2.clone()).is_err_and(|e| e.starts_with("type ")),
            "{mm2}"
        );
    }
}

#[test]
fn uncertain_values_are_compared_and_flagged() {
    let mut docs = six_layer_docs();
    let measure = docs.get_mut("measure").expect("measure doc");
    measure["data"]["layers"][0]["min_spacing"]["uncertain"] = Value::Bool(true);
    let fact = |expect: i64| Fact {
        name: "min_spacing_top".to_owned(),
        expect: Number::Int(expect),
        tol: None,
    };
    let known = extract_fact("min_spacing_top", &docs).expect("known value");
    assert_eq!(compare(&fact(1000), &known.value), Ok(()));
    assert!(compare(&fact(1001), &known.value).is_err());
    assert_eq!(
        fact_line("unit-a", &fact(1000), Some(&known), &Outcome::Pass),
        "CORPUS-FACT unit-a min_spacing_top expect=1000 actual=1000 uncertain=true result=pass"
    );
    let certain = extract_fact("min_spacing_bottom", &docs).expect("known value");
    assert_eq!(
        fact_line("unit-a", &fact(1000), Some(&certain), &Outcome::Fail),
        "CORPUS-FACT unit-a min_spacing_top expect=1000 actual=6000 result=fail"
    );
    assert_eq!(
        fact_line("unit-a", &fact(1000), None, &Outcome::XFail),
        "CORPUS-FACT unit-a min_spacing_top expect=1000 actual=- result=xfail"
    );
}

#[test]
fn tolerance_comparison_follows_the_corpus_contract() {
    let fact = |expect: Number, tol: Option<Tol>| Fact {
        name: "f".to_owned(),
        expect,
        tol,
    };
    let exact = fact(Number::Int(4), None);
    assert_eq!(compare(&exact, &Value::from(4)), Ok(()));
    assert!(compare(&exact, &Value::from(5)).is_err_and(|e| e.contains("expected 4, got 5")));
    assert!(compare(&exact, &Value::from(4.0)).is_err_and(|e| e.starts_with("type")));
    assert!(compare(&exact, &Value::from("4")).is_err());

    let abs = fact(
        Number::Int(40_000_000),
        Some(Tol {
            abs: 500_000.0,
            rel: 0.0,
        }),
    );
    assert_eq!(compare(&abs, &Value::from(40_500_000)), Ok(()));
    assert!(compare(&abs, &Value::from(40_500_001)).is_err());
    assert_eq!(compare(&abs, &Value::from(39_500_000)), Ok(()));
    assert!(compare(&abs, &Value::Null).is_err_and(|e| e.starts_with("type")));

    let rel = fact(
        Number::Int(1000),
        Some(Tol {
            abs: 0.0,
            rel: 0.01,
        }),
    );
    assert_eq!(compare(&rel, &Value::from(1010)), Ok(()));
    assert!(compare(&rel, &Value::from(1011)).is_err());

    let both = fact(
        Number::Int(1000),
        Some(Tol {
            abs: 5.0,
            rel: 0.01,
        }),
    );
    assert_eq!(compare(&both, &Value::from(1010)), Ok(()));

    let negative = fact(
        Number::Int(-1000),
        Some(Tol {
            abs: 0.0,
            rel: 0.01,
        }),
    );
    assert_eq!(compare(&negative, &Value::from(-1010)), Ok(()));

    // um2：rel_tol 0.0005
    let area = fact(
        Number::Int(1_323_790_181),
        Some(Tol {
            abs: 0.0,
            rel: 0.0005,
        }),
    );
    assert_eq!(compare(&area, &Value::from(1_324_452_076)), Ok(()));
    assert!(compare(&area, &Value::from(1_324_452_077)).is_err());

    let float = fact(Number::Float(1.5), Some(Tol { abs: 0.5, rel: 0.0 }));
    assert_eq!(compare(&float, &Value::from(2)), Ok(()));
}

#[test]
fn known_defects_parser_rejects_malformed_rows_and_unwaivable_checks() {
    let rows = |rows: &[&str]| {
        let mut text = format!("{DEFECTS_HEADER}\n");
        for row in rows {
            text.push_str(row);
            text.push('\n');
        }
        text
    };
    assert_eq!(parse_known_defects(&rows(&[])).map(|d| d.len()), Ok(0));
    let valid = parse_known_defects(&rows(&[
        "kicad-a\tfact:outline_width\tISS-20261221-026\toutline is null",
        "kicad-a\tl1:inspect:blocked\tISS-20261221-027\tinspect blocked",
    ]))
    .expect("valid known-defects");
    assert_eq!(valid.len(), 2);
    let first = &valid[0];
    assert_eq!(first.line, 2);
    assert_eq!(first.board, "kicad-a");
    assert_eq!(first.check, "fact:outline_width");
    assert_eq!(first.issue, "ISS-20261221-026");
    assert_eq!(first.reason, "outline is null");
    assert_eq!(valid[1].line, 3);

    let row = |check: &str| format!("kicad-a\t{check}\tISS-20261221-026\tr");
    let mut cases: Vec<(String, &str)> = vec![
        (
            format!("{DEFECTS_HEADER}\r\n"),
            "known-defects.tsv:1: carriage return",
        ),
        (
            "board\tcheck\tissue\n".to_owned(),
            "known-defects.tsv:1: header",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-20261221-026"]),
            "known-defects.tsv:2: expected 4 tab-separated fields",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-20261221-026\t"]),
            "known-defects.tsv:2: empty field",
        ),
        (
            rows(&["Kicad-a\tfact:file_count\tISS-20261221-026\tr"]),
            "known-defects.tsv:2: board",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-1\tr"]),
            "known-defects.tsv:2: issue",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tiss-20261221-001\tr"]),
            "known-defects.tsv:2: issue",
        ),
        (
            rows(&[&row("fact:file_count"), &row("fact:file_count")]),
            "known-defects.tsv:3: duplicate",
        ),
    ];
    for check in [
        "l1:inspect:timeout",
        "l1:measure:panic",
        "l1:render:no_image",
        "l1:inspect:not_ok",
        "fact:",
        "fact:Bad",
    ] {
        cases.push((rows(&[&row(check)]), "known-defects.tsv:2: check"));
    }
    for (text, error) in cases {
        let result = parse_known_defects(&text).map(|d| d.len());
        assert!(
            result.as_ref().is_err_and(|e| e.starts_with(error)),
            "{text:?}: expected an error starting with {error:?}, got {result:?}"
        );
    }
    let unwaivable = parse_known_defects(&rows(&[&row("l1:inspect:timeout")]));
    assert!(
        unwaivable
            .as_ref()
            .is_err_and(|e| e.contains("check \"l1:inspect:timeout\" is not waivable")),
        "{:?}",
        unwaivable.map(|d| d.len())
    );
}

#[test]
fn known_defects_stale_rows_and_outcome_classification() {
    let defects = parse_known_defects(&format!(
        "{DEFECTS_HEADER}\n\
         board-b\tfact:file_count\tISS-20261221-001\tr\n\
         board-a\tfact:total_hits\tISS-20261221-002\tr\n\
         board-a\tfact:file_count\tISS-20261221-003\tr\n\
         board-a\tl1:inspect:blocked\tISS-20261221-004\tr\n"
    ))
    .expect("valid known-defects");
    let truths = BTreeMap::from([(
        "board-a".to_owned(),
        vec![Fact {
            name: "file_count".to_owned(),
            expect: Number::Int(3),
            tol: None,
        }],
    )]);
    assert_eq!(
        stale_defects(&defects, &truths),
        [
            "known-defects.tsv:2: board \"board-b\" is not in manifest",
            "known-defects.tsv:3: fact \"total_hits\" is not in board-a/truth.toml",
        ]
    );

    assert_eq!(classify(false, false), Outcome::Pass);
    assert_eq!(classify(true, false), Outcome::Fail);
    assert_eq!(classify(true, true), Outcome::XFail);
    assert_eq!(classify(false, true), Outcome::XPass);
}

#[test]
fn registered_facts_only_waive_missing_values() {
    let defects = parse_known_defects(&format!(
        "{DEFECTS_HEADER}\nunit-a\tfact:file_count\tISS-20261221-026\tr\n"
    ))
    .expect("valid known-defects");
    let registered: BTreeMap<(&str, &str), &Defect> = defects
        .iter()
        .map(|defect| ((defect.board.as_str(), defect.check.as_str()), defect))
        .collect();
    let unregistered = BTreeMap::new();
    let fact = Fact {
        name: "file_count".to_owned(),
        expect: Number::Int(3),
        tol: None,
    };
    let missing = || Err(FactError::Missing("/data/files".to_owned()));
    let known = |n: i64| {
        Ok(Known {
            value: Value::from(n),
            uncertain: false,
        })
    };

    // (登记, 取值结果, 判定, xfail, xpass, failures, 阻断行的开头)
    let mismatch = "CORPUS-FAIL unit-a fact:file_count expected 3, got 4";
    for (is_registered, actual, outcome, counts, blocked) in [
        (true, missing(), Outcome::XFail, (1, 0, 0), None),
        (true, known(4), Outcome::Fail, (0, 0, 1), Some(mismatch)),
        (
            true,
            known(3),
            Outcome::XPass,
            (0, 1, 0),
            Some("CORPUS-XPASS unit-a fact:file_count ISS-20261221-026"),
        ),
        (
            false,
            missing(),
            Outcome::Fail,
            (0, 0, 1),
            Some("CORPUS-FAIL unit-a fact:file_count missing /data/files"),
        ),
        (false, known(4), Outcome::Fail, (0, 0, 1), Some(mismatch)),
        (false, known(3), Outcome::Pass, (0, 0, 0), None),
    ] {
        let case = format!("registered={is_registered} {actual:?}");
        let mut blocking = Vec::new();
        let mut judge = Judge {
            board: "unit-a",
            registry: if is_registered {
                &registered
            } else {
                &unregistered
            },
            evaluated: BTreeSet::new(),
            blocking: &mut blocking,
            tally: Tally::default(),
        };
        let waiver = is_registered && outcome == Outcome::Fail;
        assert_eq!(judge.fact(&fact, &actual), outcome, "{case}");
        assert!(judge.evaluated.contains("fact:file_count"), "{case}");
        let tally = &judge.tally;
        assert_eq!((tally.xfail, tally.xpass, tally.failures), counts, "{case}");
        assert_eq!(blocking.len(), usize::from(blocked.is_some()), "{case}");
        if let (Some(line), Some(prefix)) = (blocking.first(), blocked) {
            assert!(line.starts_with(prefix), "{case}: {line}");
            assert_eq!(
                line.contains("registered as ISS-20261221-026"),
                waiver,
                "{case}: {line}"
            );
        }
    }
}

#[test]
fn worktree_changes_lists_untracked_and_changed_paths() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let dir = tmp.path();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}: {status}");
    };
    // 不提交，免去 user.name / user.email
    git(&["-c", "init.defaultBranch=main", "init", "-q"]);
    assert_eq!(worktree_changes(dir), Ok(Vec::new()));

    fs::create_dir(dir.join("boards")).expect("create boards");
    fs::write(dir.join("boards/truth.toml"), "schema_version = 2\n").expect("write truth");
    // 默认 --untracked-files=normal 只会报 `?? boards/`
    assert_eq!(
        worktree_changes(dir),
        Ok(vec!["?? boards/truth.toml".to_owned()])
    );

    git(&["add", "boards/truth.toml"]);
    fs::write(dir.join("boards/truth.toml"), "schema_version = 3\n").expect("rewrite truth");
    assert_eq!(
        worktree_changes(dir),
        Ok(vec!["AM boards/truth.toml".to_owned()])
    );

    let missing = dir.join("missing");
    let err = worktree_changes(&missing).expect_err("missing dir");
    assert!(err.contains("git status"), "{err}");
}

/// FACTS 的事实名与 unit 组成的词表（单元测试用）
fn test_vocab() -> BTreeMap<String, ManifestFact> {
    FACTS
        .iter()
        .map(|def| {
            (
                def.name.to_owned(),
                ManifestFact {
                    unit: def.unit.name().to_owned(),
                },
            )
        })
        .collect()
}

/// 解析 pin.tsv（与 fetch-corpus.sh 同规则）：只用 LF；表头 url<TAB>commit；恰 1 行数据、2 个非空字段；
/// url 以 https:// 开头；commit 为 40 位小写十六进制
fn parse_pin(text: &str) -> Result<Pin, String> {
    if text.contains('\r') {
        return Err("pin.tsv: carriage return found; use LF line endings".to_owned());
    }
    let mut lines = text.lines();
    if lines.next() != Some(PIN_HEADER) {
        return Err(format!("pin.tsv:1: header must be {PIN_HEADER:?}"));
    }
    let rows: Vec<&str> = lines.collect();
    let row = match rows.as_slice() {
        [] => return Err("pin.tsv: no pin row".to_owned()),
        [row] => *row,
        _ => return Err("pin.tsv:3: exactly one pin row is allowed".to_owned()),
    };
    let fields: Vec<&str> = row.split('\t').collect();
    let &[url, commit] = fields.as_slice() else {
        return Err(format!(
            "pin.tsv:2: expected 2 tab-separated fields, found {}",
            fields.len()
        ));
    };
    if url.is_empty() || commit.is_empty() {
        return Err("pin.tsv:2: empty field".to_owned());
    }
    if !url.starts_with("https://") {
        return Err(format!(
            "pin.tsv:2: only https:// URLs are allowed, got {url:?}"
        ));
    }
    if !is_lower_hex(commit, 40) {
        return Err(format!(
            "pin.tsv:2: commit {commit:?} must be 40 lowercase hex digits"
        ));
    }
    Ok(Pin {
        url: url.to_owned(),
        commit: commit.to_owned(),
    })
}

/// 解析 manifest.toml：[[boards]] 非空，id 匹配 [a-z0-9][a-z0-9-]* 且唯一，path == boards/<id>；[facts] 非空
fn parse_manifest(text: &str) -> Result<Manifest, Vec<String>> {
    let manifest: Manifest =
        toml::from_str(text).map_err(|e| vec![format!("manifest.toml: {e}")])?;
    let mut problems = Vec::new();
    if manifest.facts.is_empty() {
        problems.push("manifest.toml: [facts] is empty".to_owned());
    }
    if manifest.boards.is_empty() {
        problems.push("manifest.toml: no [[boards]] entry".to_owned());
    }
    let mut seen = BTreeMap::new();
    for (index, board) in manifest.boards.iter().enumerate() {
        let id = &board.id;
        if !is_slug(id) {
            problems.push(format!(
                "manifest.toml: boards[{index}]: id {id:?} must match [a-z0-9][a-z0-9-]*"
            ));
        }
        if let Some(first) = seen.insert(id.as_str(), index) {
            problems.push(format!(
                "manifest.toml: boards[{index}]: duplicate id {id:?} (first at boards[{first}])"
            ));
        }
        let expected = format!("boards/{id}");
        if board.path != expected {
            problems.push(format!(
                "manifest.toml: boards[{index}]: path {:?} != {expected:?}",
                board.path
            ));
        }
    }
    if problems.is_empty() {
        Ok(manifest)
    } else {
        Err(problems)
    }
}

/// manifest [facts] 与 FACTS 双向一致、unit 相同；返回全部不一致
fn check_mapping(vocab: &BTreeMap<String, ManifestFact>) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, fact) in vocab {
        let Some(def) = fact_def(name) else {
            problems.push(format!(
                "fact {name:?} is in manifest [facts] but not in FACTS (unmapped)"
            ));
            continue;
        };
        if parse_unit(&fact.unit) != Some(def.unit) {
            problems.push(format!(
                "fact {name:?}: manifest unit {:?} != FACTS unit {:?}",
                fact.unit,
                def.unit.name()
            ));
        }
    }
    for def in &FACTS {
        if !vocab.contains_key(def.name) {
            problems.push(format!(
                "fact {:?} is in FACTS but not in manifest [facts] (stale)",
                def.name
            ));
        }
    }
    problems
}

/// 解析并校验 boards/<board>/truth.toml（schema 2）；收集全部问题后一次返回
fn parse_truth(
    text: &str,
    board: &str,
    vocab: &BTreeMap<String, ManifestFact>,
) -> Result<Vec<Fact>, Vec<String>> {
    let truth: TruthFile = toml::from_str(text).map_err(|e| vec![e.to_string()])?;
    let mut problems = Vec::new();
    if truth.schema_version != 2 {
        problems.push(format!(
            "schema_version is {}, expected 2",
            truth.schema_version
        ));
    }
    if truth.board != board {
        problems.push(format!("board {:?} != directory id {board:?}", truth.board));
    }
    if truth.facts.is_empty() {
        problems.push("facts: at least one fact is required".to_owned());
    }
    let mut facts = Vec::new();
    let mut seen = BTreeMap::new();
    for (index, fact) in truth.facts.iter().enumerate() {
        let at = format!("facts[{index}] ({})", fact.name);
        let before = problems.len();
        if !is_fact_name(&fact.name) {
            problems.push(format!("{at}: name must match [a-z0-9_]+"));
        } else if !vocab.contains_key(&fact.name) {
            problems.push(format!("{at}: name is not in manifest [facts]"));
        }
        if let Some(first) = seen.insert(fact.name.as_str(), index) {
            problems.push(format!("{at}: duplicate name (first at facts[{first}])"));
        }
        if fact.source.trim().is_empty() {
            problems.push(format!("{at}: source is required"));
        }
        let expect = match fact.expect {
            toml::Value::Integer(i) => Some(Number::Int(i)),
            toml::Value::Float(f) if f.is_finite() => Some(Number::Float(f)),
            ref other => {
                problems.push(format!("{at}: expect {other:?} is not a finite number"));
                None
            }
        };
        let abs = tolerance(&at, "abs_tol", fact.abs_tol.as_ref(), &mut problems);
        let rel = tolerance(&at, "rel_tol", fact.rel_tol.as_ref(), &mut problems);
        let tol = (fact.abs_tol.is_some() || fact.rel_tol.is_some()).then(|| Tol {
            abs: abs.unwrap_or(0.0),
            rel: rel.unwrap_or(0.0),
        });
        let is_count = vocab
            .get(&fact.name)
            .is_some_and(|v| parse_unit(&v.unit) == Some(Unit::Count));
        if let Some(Number::Float(_)) = expect {
            if tol.is_none() {
                problems.push(format!(
                    "{at}: expect must be an integer when no tolerance is given"
                ));
            } else if is_count {
                problems.push(format!("{at}: expect of a count fact must be an integer"));
            }
        }
        if let (Some(expect), true) = (expect, problems.len() == before) {
            facts.push(Fact {
                name: fact.name.clone(),
                expect,
                tol,
            });
        }
    }
    if problems.is_empty() {
        Ok(facts)
    } else {
        Err(problems)
    }
}

/// 校验 abs_tol / rel_tol：TOML Integer 或有限 Float，且 ≥ 0
fn tolerance(
    at: &str,
    key: &str,
    value: Option<&toml::Value>,
    problems: &mut Vec<String>,
) -> Option<f64> {
    let tol = match value? {
        toml::Value::Integer(i) => *i as f64,
        toml::Value::Float(f) => *f,
        other => {
            problems.push(format!("{at}: {key} {other:?} is not a number"));
            return None;
        }
    };
    if tol.is_finite() && tol >= 0.0 {
        Some(tol)
    } else {
        problems.push(format!(
            "{at}: {key} {value:?} must be finite and non-negative"
        ));
        None
    }
}

/// 读 meta.toml 的 board_zip_sha256（64 位小写十六进制）
fn parse_meta_sha(text: &str) -> Result<String, String> {
    let meta: Meta = toml::from_str(text).map_err(|e| format!("meta.toml: {e}"))?;
    if is_lower_hex(&meta.board_zip_sha256, 64) {
        Ok(meta.board_zip_sha256)
    } else {
        Err(format!(
            "meta.toml: board_zip_sha256 {:?} is not 64 lowercase hex digits",
            meta.board_zip_sha256
        ))
    }
}

fn fact_def(name: &str) -> Option<&'static FactDef> {
    const TABLE: &[FactDef] = &FACTS;
    TABLE.iter().find(|def| def.name == name)
}

/// 按 FactDef 从命令输出中取事实值：先查前置守卫，再取值。调用前须确认 def.docs 都在 docs 中
fn extract(def: &FactDef, docs: &Docs) -> Result<Known, FactError> {
    let doc = &docs[def.docs[0]];
    check_guard(&def.guard, doc)?;
    let exact = |value: Value| Known {
        value,
        uncertain: false,
    };
    match def.extract {
        Extract::Pointer(pointer) => Ok(exact(present(doc, "", pointer)?.clone())),
        Extract::Len(pointer) => Ok(exact(Value::from(array(doc, pointer)?.len()))),
        Extract::Copper { layer, metric } => copper_metric(docs, layer, metric),
        Extract::AnnularRing => annular_ring(&docs["measure"]),
    }
}

fn check_guard(guard: &Guard, doc: &Value) -> Result<(), FactError> {
    let (pointer, want) = match *guard {
        Guard::None => return Ok(()),
        Guard::Bool(pointer, want) => (pointer, Value::from(want)),
        Guard::Str(pointer, want) => (pointer, Value::from(want)),
    };
    match doc.pointer(pointer) {
        None => Err(FactError::Guard(format!("{pointer} missing"))),
        Some(actual) if *actual == want => Ok(()),
        Some(actual) => Err(FactError::Guard(format!(
            "{pointer} is {actual}, expected {want}"
        ))),
    }
}

/// 指针处的非 null 值；at 是消息中指针前的位置说明
fn present<'a>(doc: &'a Value, at: &str, pointer: &str) -> Result<&'a Value, FactError> {
    match doc.pointer(pointer) {
        None => Err(FactError::Missing(format!("{at}{pointer}"))),
        Some(Value::Null) => Err(FactError::Blocked(format!("{at}{pointer}"))),
        Some(value) => Ok(value),
    }
}

fn array<'a>(doc: &'a Value, pointer: &str) -> Result<&'a Vec<Value>, FactError> {
    match present(doc, "", pointer)? {
        Value::Array(items) => Ok(items),
        other => Err(FactError::Type(format!(
            "{pointer} is {other}, expected an array"
        ))),
    }
}

/// 恰好一项时返回该项；what 说明找的是什么
fn only<'a>(
    items: &'a [Value],
    what: &str,
    want: impl Fn(&Value) -> bool,
) -> Result<&'a Value, FactError> {
    let found: Vec<&Value> = items.iter().filter(|item| want(item)).collect();
    match found.as_slice() {
        [item] => Ok(*item),
        _ => Err(FactError::Guard(format!(
            "expected exactly one {what}, found {}",
            found.len()
        ))),
    }
}

/// 测量对象（object 指针处）中 value 指针处的值；对象为 null 或 {"not_applicable": <原因>} 时无值
fn measured(doc: &Value, at: &str, object: &str, value: &str) -> Result<Known, FactError> {
    let measurement = present(doc, at, object)?;
    if let Some(reason) = measurement.get("not_applicable") {
        let reason = reason
            .as_str()
            .map_or_else(|| reason.to_string(), str::to_owned);
        return Err(FactError::NotApplicable(format!("{reason} {at}{object}")));
    }
    Ok(Known {
        value: present(measurement, &format!("{at}{object}"), value)?.clone(),
        uncertain: measurement.get("uncertain") == Some(&Value::Bool(true)),
    })
}

/// 面积测量对象的 area_mm2.value，换算为 um2
fn measured_area(doc: &Value, at: &str, object: &str) -> Result<Known, FactError> {
    let area = measured(doc, at, object, "/area_mm2/value")?;
    Ok(Known {
        value: mm2_to_um2(&area.value)?,
        ..area
    })
}

/// mm² → 整数 um²。copperlens 的面积是 1 um² 的整数倍（6 位小数），残差超过 1e-3 um² 即不是这种输出
fn mm2_to_um2(mm2: &Value) -> Result<Value, FactError> {
    let um2 = mm2.as_f64().map(|v| v * 1e6);
    match um2 {
        Some(um2) if (um2 - um2.round()).abs() <= 1e-3 => Ok(Value::from(um2.round() as i64)),
        _ => Err(FactError::Type(format!(
            "{mm2} mm2 is not a whole number of um2"
        ))),
    }
}

/// 一个铜层的测量值。measure 的层按 path 排序且没有 copper_index，所以先在 inspect 的 layers 中定层。
/// Top / Bottom 只看 role（2 层板 copper_bottom 的 copper_index 可以为 null）
fn copper_metric(docs: &Docs, layer: CopperLayer, metric: Metric) -> Result<Known, FactError> {
    let (role, index) = match layer {
        CopperLayer::Top => ("copper_top", None),
        CopperLayer::Bottom => ("copper_bottom", None),
        CopperLayer::Inner(n) => ("copper_inner", Some(n + 1)),
    };
    let what = index.map_or_else(
        || format!("inspect layer with role {role}"),
        |index| format!("inspect layer with role {role} and copper_index {index}"),
    );
    let inspected = only(array(&docs["inspect"], "/data/layers")?, &what, |layer| {
        layer["role"] == role && index.is_none_or(|index| layer["copper_index"] == index)
    })?;
    let path = present(inspected, "inspect layer ", "/path")?;
    let what = format!("measure layer with path {path}");
    let layers = array(&docs["measure"], "/data/layers")?;
    let measured_layer = only(layers, &what, |layer| layer["path"] == *path)?;
    let at = format!("measure layer {path} ");
    match metric {
        Metric::Area => measured_area(measured_layer, &at, "/copper_area"),
        Metric::Spacing => measured(measured_layer, &at, "/min_spacing", "/value"),
        Metric::Width => measured(measured_layer, &at, "/min_width", "/value"),
    }
}

/// plated 与 unknown_plating 的较小值；任一类为 null 即无值，不能用另一类代替
fn annular_ring(doc: &Value) -> Result<Known, FactError> {
    let ring = present(doc, "", "/data/annular_ring")?;
    let class = |pointer: &str| {
        let known = match measured(ring, "/data/annular_ring", pointer, "/value") {
            Err(e @ FactError::NotApplicable(_)) => return Ok(Err(e)),
            other => other?,
        };
        match known.value.as_i64() {
            Some(nm) => Ok(Ok((nm, known))),
            None => Err(FactError::Type(format!(
                "{} is not an integer",
                known.value
            ))),
        }
    };
    match (class("/plated")?, class("/unknown_plating")?) {
        (Ok(plated), Ok(unknown)) => Ok(if unknown.0 < plated.0 {
            unknown.1
        } else {
            plated.1
        }),
        (Ok((_, known)), Err(_)) | (Err(_), Ok((_, known))) => Ok(known),
        (Err(e), Err(_)) => Err(e),
    }
}

/// 按 corpus README 的容差语义比较：无容差时整数精确相等；有容差时
/// |actual - expect| <= max(abs_tol, rel_tol * |expect|)
fn compare(fact: &Fact, actual: &Value) -> Result<(), String> {
    let Some(tol) = fact.tol else {
        let Some(a) = actual.as_i64() else {
            return Err(format!("type: {actual} is not an integer"));
        };
        return match fact.expect {
            Number::Int(e) if e == a => Ok(()),
            expect => Err(format!("expected {expect}, got {a}")),
        };
    };
    let Some(a) = actual.as_f64() else {
        return Err(format!("type: {actual} is not a number"));
    };
    let e = fact.expect.as_f64();
    let bound = tol.abs.max(tol.rel * e.abs());
    if (a - e).abs() <= bound {
        Ok(())
    } else {
        Err(format!("expected {} ± {bound}, got {actual}", fact.expect))
    }
}

/// 解析 known-defects.tsv：只用 LF；表头固定；每行 4 个非空 TAB 字段；check 为 fact:<name> 或
/// WAIVABLE_L1 之一；issue 为 ISS-YYYYMMDD-NNN；(board, check) 不重复。消息以
/// `known-defects.tsv:<物理行号>:` 开头
fn parse_known_defects(text: &str) -> Result<Vec<Defect>, String> {
    if let Some(at) = text.find('\r') {
        let line = text[..at].matches('\n').count() + 1;
        return Err(format!(
            "known-defects.tsv:{line}: carriage return found; use LF line endings"
        ));
    }
    let mut lines = text.lines();
    if lines.next() != Some(DEFECTS_HEADER) {
        return Err(format!(
            "known-defects.tsv:1: header must be {DEFECTS_HEADER:?}"
        ));
    }
    let mut defects: Vec<Defect> = Vec::new();
    let mut seen = BTreeMap::new();
    for (index, row) in lines.enumerate() {
        let line = index + 2;
        let at = format!("known-defects.tsv:{line}");
        let fields: Vec<&str> = row.split('\t').collect();
        let &[board, check, issue, reason] = fields.as_slice() else {
            return Err(format!(
                "{at}: expected 4 tab-separated fields, found {}",
                fields.len()
            ));
        };
        if fields.iter().any(|field| field.is_empty()) {
            return Err(format!("{at}: empty field"));
        }
        if !is_slug(board) {
            return Err(format!(
                "{at}: board {board:?} must match [a-z0-9][a-z0-9-]*"
            ));
        }
        let waivable = match check.strip_prefix("fact:") {
            Some(name) => is_fact_name(name),
            None => WAIVABLE_L1.contains(&check),
        };
        if !waivable {
            return Err(format!("{at}: check {check:?} is not waivable"));
        }
        if !is_issue_id(issue) {
            return Err(format!("{at}: issue {issue:?} must match ISS-YYYYMMDD-NNN"));
        }
        if let Some(first) = seen.insert((board, check), line) {
            return Err(format!(
                "{at}: duplicate row for ({board}, {check}) (first at line {first})"
            ));
        }
        defects.push(Defect {
            line,
            board: board.to_owned(),
            check: check.to_owned(),
            issue: issue.to_owned(),
            reason: reason.to_owned(),
        });
    }
    Ok(defects)
}

/// 登记的板或事实已不在语料中的行
fn stale_defects(defects: &[Defect], truths: &BTreeMap<String, Vec<Fact>>) -> Vec<String> {
    let mut problems = Vec::new();
    for defect in defects {
        let at = format!("known-defects.tsv:{}", defect.line);
        let Some(facts) = truths.get(&defect.board) else {
            problems.push(format!("{at}: board {:?} is not in manifest", defect.board));
            continue;
        };
        if let Some(name) = defect.check.strip_prefix("fact:") {
            if !facts.iter().any(|fact| fact.name == name) {
                problems.push(format!(
                    "{at}: fact {name:?} is not in {}/truth.toml",
                    defect.board
                ));
            }
        }
    }
    problems
}

fn classify(failed: bool, registered: bool) -> Outcome {
    match (failed, registered) {
        (false, false) => Outcome::Pass,
        (true, false) => Outcome::Fail,
        (true, true) => Outcome::XFail,
        (false, true) => Outcome::XPass,
    }
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// [a-z0-9][a-z0-9-]*
fn is_slug(s: &str) -> bool {
    s.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// [a-z0-9_]+
fn is_fact_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// ISS-YYYYMMDD-NNN
fn is_issue_id(s: &str) -> bool {
    let digits =
        |part: &str, len: usize| part.len() == len && part.bytes().all(|b| b.is_ascii_digit());
    match s.strip_prefix("ISS-").and_then(|rest| rest.split_once('-')) {
        Some((date, seq)) => digits(date, 8) && digits(seq, 3),
        None => false,
    }
}

/// 一块板的 L1（4 条命令各 REPEAT 次）与 L2；输出 CORPUS-METRIC / FACT / FAIL / XFAIL / XPASS 行，
/// 阻断的行同时记入 blocking
fn check_board(
    board: &Board,
    registry: &BTreeMap<(&str, &str), &Defect>,
    blocking: &mut Vec<String>,
) -> Tally {
    let id = board.id.as_str();
    let mut judge = Judge {
        board: id,
        registry,
        evaluated: BTreeSet::new(),
        blocking,
        tally: Tally::default(),
    };

    let mut docs = Docs::new();
    for cmd in Cmd::ALL {
        let mut reps = Vec::with_capacity(REPEAT);
        for threads in RAYON_THREADS {
            let rep = run_rep(cmd, &board.zip, threads);
            let timed_out = rep.timed_out;
            reps.push(rep);
            if timed_out {
                break;
            }
        }
        let (failures, doc) = l1_failures(cmd, &reps);
        let status = doc
            .as_ref()
            .and_then(|doc| doc.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("-");
        let wall = median_ms(&reps).map_or_else(|| "timeout".to_owned(), |ms| ms.to_string());
        println!(
            "CORPUS-METRIC {id} {} status={status} wall_ms={wall}",
            cmd.name()
        );
        for failure in &failures {
            judge.l1(&failure.check, true, &failure.detail);
        }
        // 只有命令本身没有不可豁免的失败时，未失败的可登记检查才算通过（可能是 xpass），输出才供 L2 使用
        let clean = failures.iter().all(|failure| failure.waivable);
        if clean {
            let prefix = format!("l1:{}:", cmd.name());
            for check in WAIVABLE_L1
                .iter()
                .filter(|check| check.starts_with(&prefix))
            {
                if !failures.iter().any(|failure| failure.check == *check) {
                    judge.l1(check, false, "");
                }
            }
        }
        if let (true, Some(doc)) = (clean, doc) {
            docs.insert(cmd.name(), doc);
        }
    }

    for fact in &board.facts {
        let def = fact_def(&fact.name).expect("L0 checked the FACTS mapping");
        let check = format!("fact:{}", fact.name);
        if let Some(label) = def.docs.iter().find(|label| !docs.contains_key(*label)) {
            // 命令输出因不可豁免的 L1 失败不可用：即使登记也不算 xfail
            println!("{}", fact_line(id, fact, None, &Outcome::Fail));
            judge.evaluated.insert(check.clone());
            judge.fail(&check, &format!("{label}_unavailable"));
            continue;
        }
        let actual = extract(def, &docs);
        let outcome = judge.fact(fact, &actual);
        println!("{}", fact_line(id, fact, actual.as_ref().ok(), &outcome));
        if outcome == Outcome::Pass {
            judge.tally.facts_pass += 1;
        }
    }

    // 登记了却未判定（命令输出不可用）的行
    let unevaluated: Vec<(&str, usize)> = registry
        .iter()
        .filter(|((board_id, check), _)| *board_id == id && !judge.evaluated.contains(*check))
        .map(|((_, check), defect)| (*check, defect.line))
        .collect();
    for (check, line) in unevaluated {
        judge.fail(
            check,
            &format!("unevaluated: known-defects.tsv:{line} could not be checked"),
        );
        if check.starts_with("l1:") {
            judge.tally.l1_failed = true;
        }
    }
    judge.tally
}

/// CORPUS-FACT 行；known 为 None 即没有取到值
fn fact_line(id: &str, fact: &Fact, known: Option<&Known>, outcome: &Outcome) -> String {
    let actual = known.map_or_else(|| "-".to_owned(), |known| known.value.to_string());
    let uncertain = if known.is_some_and(|known| known.uncertain) {
        " uncertain=true"
    } else {
        ""
    };
    format!(
        "CORPUS-FACT {id} {} expect={} actual={actual}{uncertain} result={}",
        fact.name,
        fact.expect,
        outcome.name()
    )
}

/// 一块板上各检查的分类、输出与计数
struct Judge<'a> {
    board: &'a str,
    registry: &'a BTreeMap<(&'a str, &'a str), &'a Defect>,
    evaluated: BTreeSet<String>,
    blocking: &'a mut Vec<String>,
    tally: Tally,
}

impl Judge<'_> {
    /// L1 检查；Fail / XPass 时该板 l1=fail
    fn l1(&mut self, check: &str, failed: bool, detail: &str) {
        let outcome = self.report(check, failed, detail);
        if matches!(outcome, Outcome::Fail | Outcome::XPass) {
            self.tally.l1_failed = true;
        }
    }

    /// 一条事实：known-defects 只豁免取不到值（FactError）；取到值但与真值不符时，登记与否都失败
    fn fact(&mut self, fact: &Fact, actual: &Result<Known, FactError>) -> Outcome {
        let check = format!("fact:{}", fact.name);
        let value = match actual {
            Ok(known) => &known.value,
            Err(e) => return self.report(&check, true, &e.to_string()),
        };
        let Err(mut detail) = compare(fact, value) else {
            return self.report(&check, false, "");
        };
        if let Some(defect) = self.registry.get(&(self.board, check.as_str())) {
            detail.push_str(&format!(
                "; registered as {}, but known-defects only waives missing values",
                defect.issue
            ));
        }
        self.fail(&check, &detail);
        self.evaluated.insert(check);
        Outcome::Fail
    }

    /// 按 known-defects 分类一项已判定的检查并输出 FAIL / XFAIL / XPASS 行
    fn report(&mut self, check: &str, failed: bool, detail: &str) -> Outcome {
        self.evaluated.insert(check.to_owned());
        let defect = self.registry.get(&(self.board, check)).copied();
        let outcome = classify(failed, defect.is_some());
        match (&outcome, defect) {
            (Outcome::Fail, _) => self.fail(check, detail),
            (Outcome::XFail, Some(defect)) => {
                println!(
                    "CORPUS-XFAIL {} {check} {} {} | actual: {}",
                    self.board,
                    defect.issue,
                    defect.reason,
                    one_line(detail)
                );
                self.tally.xfail += 1;
            }
            (Outcome::XPass, Some(defect)) => {
                self.block(format!(
                    "CORPUS-XPASS {} {check} {} remove this row from known-defects.tsv",
                    self.board, defect.issue
                ));
                self.tally.xpass += 1;
            }
            _ => {}
        }
        outcome
    }

    fn fail(&mut self, check: &str, detail: &str) {
        self.block(format!(
            "CORPUS-FAIL {} {check} {}",
            self.board,
            one_line(detail)
        ));
        self.tally.failures += 1;
    }

    fn block(&mut self, line: String) {
        println!("{line}");
        self.blocking.push(line);
    }
}

/// L0：pin、缓存 .git/HEAD 与工作树干净、manifest 与 FACTS 双向映射、truth、board.zip sha256、known-defects。
/// 所有消息以 `L0 ` 开头、只含相对路径
fn load_corpus(root: &Path) -> Result<Corpus, Vec<String>> {
    let registry = root.join(REGISTRY_DIR);
    let read = |path: &Path, label: &str| {
        fs::read_to_string(path).map_err(|e| vec![format!("L0 {label}: {e}")])
    };
    let pin = parse_pin(&read(&registry.join("pin.tsv"), "pin.tsv")?)
        .map_err(|e| vec![format!("L0 {e}")])?;
    let commit = pin.commit;
    let cache = root.join(CACHE_DIR).join(&commit);
    if !cache.is_dir() {
        return Err(vec![format!(
            "L0 cache: {CACHE_DIR}/{commit} not found; {FETCH_HINT}"
        )]);
    }
    let head = read(&cache.join(".git/HEAD"), "cache: .git/HEAD")?;
    if head.trim() != commit {
        return Err(vec![format!(
            "L0 cache: .git/HEAD {} != pin {commit}; {FETCH_HINT}",
            head.trim()
        )]);
    }
    let changes =
        worktree_changes(&cache).map_err(|e| vec![format!("L0 cache: {e}; {FETCH_HINT}")])?;
    if let Some(first) = changes.first() {
        return Err(vec![format!(
            "L0 cache: worktree not clean ({} path(s), first: {}); {FETCH_HINT}",
            changes.len(),
            first.trim()
        )]);
    }
    let manifest = parse_manifest(&read(&cache.join("manifest.toml"), "manifest.toml")?)
        .map_err(|problems| prefixed("L0 ", problems))?;
    let mut problems = prefixed("L0 manifest.toml: ", check_mapping(&manifest.facts));

    let mut boards = Vec::new();
    let mut truths = BTreeMap::new();
    for entry in &manifest.boards {
        let id = &entry.id;
        let dir = cache.join(&entry.path);
        let truth = read(&dir.join("truth.toml"), &format!("{id}/truth.toml")).and_then(|text| {
            parse_truth(&text, id, &manifest.facts)
                .map_err(|errors| prefixed(&format!("L0 {id}/truth.toml: "), errors))
        });
        let facts = truth.unwrap_or_else(|errors| {
            problems.extend(errors);
            Vec::new()
        });
        let zip = dir.join("board.zip");
        let expected = read(&dir.join("meta.toml"), &format!("{id}/meta.toml"))
            .and_then(|text| parse_meta_sha(&text).map_err(|e| vec![format!("L0 {id}/{e}")]));
        match (expected, fs::read(&zip)) {
            (Err(errors), _) => problems.extend(errors),
            (Ok(_), Err(e)) => problems.push(format!("L0 {id}/board.zip: {e}")),
            (Ok(expected), Ok(bytes)) => {
                let actual = format!("{:x}", Sha256::digest(&bytes));
                if actual != expected {
                    problems.push(format!(
                        "L0 {id}/board.zip: sha256 {actual} != meta.toml board_zip_sha256 {expected}"
                    ));
                }
            }
        }
        truths.insert(id.clone(), facts.clone());
        boards.push(Board {
            id: id.clone(),
            zip,
            facts,
        });
    }

    let defects = read(&registry.join("known-defects.tsv"), "known-defects.tsv")
        .and_then(|text| parse_known_defects(&text).map_err(|e| vec![format!("L0 {e}")]));
    let defects = defects.unwrap_or_else(|errors| {
        problems.extend(errors);
        Vec::new()
    });
    problems.extend(prefixed("L0 ", stale_defects(&defects, &truths)));
    if boards.iter().all(|board| board.facts.is_empty()) {
        problems.push("L0 manifest.toml: no board with truth facts".to_owned());
    }
    if problems.is_empty() {
        Ok(Corpus {
            commit,
            boards,
            defects,
        })
    } else {
        Err(problems)
    }
}

/// 工作树相对 HEAD 的改动与未跟踪文件：`git status --porcelain --untracked-files=all` 的输出行（与
/// fetch-corpus.sh 的 is_clean 同判据）。dir 必须自带 .git，否则 git 会向上找到外层仓库；git 的
/// stderr 不进消息（可能含绝对路径）
fn worktree_changes(dir: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["status", "--porcelain", "--untracked-files=all"])
        .output()
        .map_err(|e| format!("git status: {e}"))?;
    if !output.status.success() {
        return Err(format!("git status exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

fn prefixed(prefix: &str, problems: Vec<String>) -> Vec<String> {
    problems
        .into_iter()
        .map(|problem| format!("{prefix}{problem}"))
        .collect()
}

/// 在新建的临时目录中运行一次（该目录同时作为工作目录）：stdin 置空，stdout / stderr 重定向到该目录下
/// 的文件，清除全部 COPPERLENS_*，RAYON_NUM_THREADS = threads；超过 TIMEOUT 即杀掉
fn run_rep(cmd: Cmd, zip: &Path, threads: &str) -> Rep {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let stdout_path = tmp.path().join("copperlens.stdout");
    let stderr_path = tmp.path().join("copperlens.stderr");
    let create = |path: &Path| {
        File::create(path).unwrap_or_else(|e| panic!("create {}: {e}", path.display()))
    };
    let mut command = Command::new(BIN);
    command
        .args(cmd.argv(zip))
        .current_dir(tmp.path())
        .stdin(Stdio::null())
        .stdout(Stdio::from(create(&stdout_path)))
        .stderr(Stdio::from(create(&stderr_path)))
        .env("RAYON_NUM_THREADS", threads);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            command.env_remove(&key);
        }
    }
    let start = Instant::now();
    let mut child = command
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {BIN}: {e}"));
    let status = wait_with_timeout(&mut child, TIMEOUT);
    let wall = start.elapsed();
    let read =
        |path: &Path| fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let png = if cmd == Cmd::Render {
        fs::read(tmp.path().join("render.png")).ok()
    } else {
        None
    };
    Rep {
        code: status.and_then(|status| status.code()),
        timed_out: status.is_none(),
        stdout: read(&stdout_path),
        stderr: read(&stderr_path),
        png,
        wall,
    }
}

/// 轮询等待子进程；超过 limit 时杀掉并回收，返回 None
fn wait_with_timeout(child: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("poll child") {
            return Some(status);
        }
        if start.elapsed() >= limit {
            child.kill().expect("kill child");
            child.wait().expect("reap child");
            return None;
        }
        thread::sleep(POLL);
    }
}

/// L1 判定（纯函数）：返回失败（同一 check 只记一次）与第 1 次 stdout 解析出的 JSON 对象
fn l1_failures(cmd: Cmd, reps: &[Rep]) -> (Vec<Failure>, Option<Value>) {
    let mut failures = Vec::new();
    let mut fail = |code: &str, detail: String| {
        let check = format!("l1:{}:{code}", cmd.name());
        if !failures
            .iter()
            .any(|failure: &Failure| failure.check == check)
        {
            failures.push(Failure {
                waivable: WAIVABLE_L1.contains(&check.as_str()),
                check,
                detail,
            });
        }
    };
    let mut docs = Vec::new();
    for (index, rep) in reps.iter().enumerate() {
        let run = index + 1;
        let tail = stderr_tail(&rep.stderr);
        if rep.timed_out {
            fail(
                "timeout",
                format!("run {run} did not exit within {TIMEOUT:?} stderr: {tail}"),
            );
            continue;
        }
        match rep.code {
            Some(0) => {}
            Some(101) => fail("panic", format!("run {run}: exit 101 stderr: {tail}")),
            code => fail(
                "exit_nonzero",
                format!("run {run}: exit {code:?} stderr: {tail}"),
            ),
        }
        match serde_json::from_slice::<Value>(&rep.stdout) {
            Ok(doc) if doc.is_object() => {
                if doc.get("ok") != Some(&Value::Bool(true)) {
                    fail("not_ok", format!("run {run}: ok is not true"));
                }
                docs.push((index, doc));
            }
            _ => fail(
                "json_invalid",
                format!("run {run}: stdout is not a JSON object"),
            ),
        }
        if rep.stdout != reps[0].stdout {
            fail(
                "nondeterministic_stdout",
                format!("run {run} stdout differs from run 1"),
            );
        }
    }
    let first = docs
        .into_iter()
        .find(|(index, _)| *index == 0)
        .map(|(_, doc)| doc);
    let first_ok = first
        .as_ref()
        .is_some_and(|doc| doc.get("ok") == Some(&Value::Bool(true)));
    if cmd == Cmd::Render && first_ok {
        let pngs: Option<Vec<&Vec<u8>>> = reps.iter().map(|rep| rep.png.as_ref()).collect();
        match pngs {
            None => fail("no_image", "render.png was not written".to_owned()),
            Some(pngs) => {
                let shas: Vec<String> = pngs
                    .iter()
                    .map(|png| format!("{:x}", Sha256::digest(png)))
                    .collect();
                if shas.iter().any(|sha| *sha != shas[0]) {
                    fail(
                        "nondeterministic_image",
                        format!("render.png sha256 differs between runs: {}", shas.join(" ")),
                    );
                }
                let declared = first
                    .as_ref()
                    .and_then(|doc| doc.pointer("/data/sha256"))
                    .and_then(Value::as_str);
                if declared != Some(shas[0].as_str()) {
                    fail(
                        "image_sha_mismatch",
                        format!(
                            "render.png sha256 {} != data.sha256 {}",
                            shas[0],
                            declared.unwrap_or("null")
                        ),
                    );
                }
            }
        }
    }
    if cmd == Cmd::Inspect && first_ok {
        if let Some(doc) = &first {
            for failure in inspect_structure(doc) {
                fail(
                    failure.check.rsplit(':').next().expect("check code"),
                    failure.detail,
                );
            }
        }
    }
    (failures, first)
}

/// inspect 结构检查（均可登记豁免）：status 为 ok；data.files 为非空数组且无 format 为 null 的文件；
/// data.board.copper_layer_count 为 ≥ 1 的整数
fn inspect_structure(doc: &Value) -> Vec<Failure> {
    let mut failures = Vec::new();
    let mut fail = |code: &str, detail: String| {
        let check = format!("l1:inspect:{code}");
        failures.push(Failure {
            waivable: WAIVABLE_L1.contains(&check.as_str()),
            check,
            detail,
        });
    };
    let status = doc.get("status");
    if status.and_then(Value::as_str) != Some("ok") {
        fail(
            "blocked",
            format!("status is {}", status.unwrap_or(&Value::Null)),
        );
    }
    match doc.pointer("/data/files").and_then(Value::as_array) {
        Some(files) if !files.is_empty() => {
            let unrecognized: Vec<&str> = files
                .iter()
                .filter(|file| file.get("format").is_some_and(Value::is_null))
                .map(|file| file.get("path").and_then(Value::as_str).unwrap_or("?"))
                .collect();
            if !unrecognized.is_empty() {
                let mut detail = unrecognized
                    .iter()
                    .take(20)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ");
                if unrecognized.len() > 20 {
                    detail.push_str(&format!(" (and {} more)", unrecognized.len() - 20));
                }
                fail("unrecognized_file", format!("format is null: {detail}"));
            }
        }
        _ => fail("no_files", "data.files is not a non-empty array".to_owned()),
    }
    let copper = doc.pointer("/data/board/copper_layer_count");
    if !copper.and_then(Value::as_u64).is_some_and(|n| n >= 1) {
        fail(
            "no_copper",
            format!("copper_layer_count is {}", copper.unwrap_or(&Value::Null)),
        );
    }
    failures
}

/// stderr 的最后一个非空行：连续空白压成单个空格，至多 200 字节（落在字符边界）；为空时为 `-`
fn stderr_tail(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let mut tail = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if tail.is_empty() {
        return "-".to_owned();
    }
    let mut end = tail.len().min(200);
    while !tail.is_char_boundary(end) {
        end -= 1;
    }
    tail.truncate(end);
    tail
}

/// 所有次数都未超时时 wall time 的中位数（毫秒），只作度量
fn median_ms(reps: &[Rep]) -> Option<u128> {
    if reps.is_empty() || reps.iter().any(|rep| rep.timed_out) {
        return None;
    }
    let mut walls: Vec<u128> = reps.iter().map(|rep| rep.wall.as_millis()).collect();
    walls.sort_unstable();
    Some(walls[walls.len() / 2])
}

/// 压成单行，供 CORPUS-FAIL / XFAIL 输出
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 仓库根目录（CARGO_MANIFEST_DIR 为 <仓库>/crates/copperlens）
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root")
        .to_path_buf()
}
