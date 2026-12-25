//! copperlens-corpus 外部语料 L0 / L1 / L2 验证：只在 `--features corpus-validation` 下构建（Cargo.toml 的
//! required-features），由 CI 的 corpus 作业阻断运行。
//!
//! 语料按 fixtures/external/copperlens-corpus/pin.tsv（唯一 pin 来源）由 scripts/fixtures/fetch-corpus.sh
//! 浅取到 fixtures/external/.cache/_copperlens-corpus/<commit>/（gitignored，板文件永不入库）。
//!
//! - L0：缓存 .git/HEAD 等于 pin 且工作树干净（git status --porcelain --untracked-files=all 无输出，
//!   含未跟踪文件）；manifest.toml 的 [facts] / [pair_facts] 与本文件的 FACTS / PAIR_FACTS 映射表双向一致
//!   且 unit 相同（未映射即硬失败），[[boards]] 与 [[pairs]] 都非空且 id 不相交；truth.toml 严格解析
//!   （serde deny_unknown_fields；单板 schema 2，版本对 schema 1）；board.zip、old.zip、new.zip 的
//!   SHA-256 等于 meta.toml 的登记值；known-defects.tsv 合法且不陈旧。L0 失败不可豁免。
//! - L1：每块板 inspect / measure / audit / render 各运行 3 次（RAYON_NUM_THREADS 1 / 4 / 16），要求退出码
//!   0、stdout 为 `ok: true` 的 JSON 且逐字节一致；render 的 PNG 3 次一致且等于 data.sha256；inspect 的
//!   status 为 ok、files 非空且无未识别文件、copper_layer_count ≥ 1。measure / audit / render 的 status
//!   与耗时只作度量。每组版本对运行 diff 与两版各自的 inspect（同样各 3 次、同样判定），diff 的 status
//!   只作度量；两版 inspect 的同名检查合并判定一次，任一版失败即失败。
//! - L2：truth 事实按 FACTS / PAIR_FACTS 取自上述命令第 1 次输出（取不到值即该事实失败，不当 0）；无容差时
//!   整数精确相等，有容差时 `|actual - expect| <= max(abs_tol, rel_tol * |expect|)`。measure 的 uncertain
//!   只在 CORPUS-FACT 行标出，不影响判定。
//! - known-defects：只能登记 `fact:<name>` 与 WAIVABLE_L1，第 5 列 observed 为失败的指纹：有值不符为
//!   `value=<v>`；无值为原因原文，全部事实的 blocked 都附阻断它的诊断 code；L1 为失败消息。指纹逐字相等为
//!   xfail（不失败），不等即失败；登记项通过为 xpass（失败，须删除该行），登记的板或事实已不在语料中时
//!   失败。
//! - COPPERLENS_CORPUS_SHARD=<k>/<n>：只运行 n 份中的第 k 份（CI 并行用），L0 仍检查整个语料；未设置即全部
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
const SHARD_ENV: &str = "COPPERLENS_CORPUS_SHARD";
const FETCH_HINT: &str = "run bash scripts/fixtures/fetch-corpus.sh first";

const PIN_HEADER: &str = "url\tcommit";
const DEFECTS_HEADER: &str = "board\tcheck\tissue\treason\tobserved";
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
    Diff,
}

impl Cmd {
    /// 单板运行的命令；版本对运行 Diff 与两次 Inspect
    const BOARD: [Cmd; 4] = [Cmd::Inspect, Cmd::Measure, Cmd::Audit, Cmd::Render];

    /// 子命令参数；zips 为绝对路径，Diff 依次为 old、new，其余命令恰 1 个。render 的 --out 相对子进程
    /// 工作目录（临时目录）
    fn argv(self, zips: &[&Path]) -> Vec<OsString> {
        let inputs: &[&str] = match self {
            Cmd::Diff => &["--old", "--new"],
            Cmd::Inspect | Cmd::Measure | Cmd::Audit | Cmd::Render => &[],
        };
        let tail: &[&str] = match self {
            Cmd::Inspect | Cmd::Measure | Cmd::Diff => &["--json"],
            Cmd::Audit => &["--profile", "jlcpcb", "--json"],
            Cmd::Render => &["--out", "render.png", "--dpi", "600", "--json"],
        };
        let mut argv = vec![OsString::from(self.name())];
        for (index, zip) in zips.iter().enumerate() {
            argv.extend(inputs.get(index).map(OsString::from));
            argv.push(zip.as_os_str().to_owned());
        }
        argv.extend(tail.iter().map(OsString::from));
        argv
    }

    fn name(self) -> &'static str {
        match self {
            Cmd::Inspect => "inspect",
            Cmd::Measure => "measure",
            Cmd::Audit => "audit",
            Cmd::Render => "render",
            Cmd::Diff => "diff",
        }
    }
}

/// manifest [facts] / [pair_facts] 的 unit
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
    /// 版本对的钻孔数
    DrillHits(DrillHits),
    /// 版本对中该 role 铜层的 XOR 面积
    XorArea(&'static str),
    /// 版本对的板框尺寸差（new − old）；值为 outline 下的字段指针
    OutlineDelta(&'static str),
}

#[derive(Debug, Clone, Copy)]
enum DrillHits {
    Unchanged,
    Removed,
    Added,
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
    Int(&'static str, i64),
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

/// 标签（单板为命令名；版本对为 diff / inspect-old / inspect-new）→ 命令第 1 次输出；有不可豁免 L1 失败的命令不在其中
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
const FACTS: [FactDef; 50] = [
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
        // manifest 的 total_slots 只计 G85 槽
        extract: Extract::Pointer("/data/board/holes/g85_slots"),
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
    copper("copper_area_inner5", CopperLayer::Inner(5), Metric::Area),
    copper("copper_area_inner6", CopperLayer::Inner(6), Metric::Area),
    copper("copper_area_inner7", CopperLayer::Inner(7), Metric::Area),
    copper("copper_area_inner8", CopperLayer::Inner(8), Metric::Area),
    copper("copper_area_inner9", CopperLayer::Inner(9), Metric::Area),
    copper("copper_area_inner10", CopperLayer::Inner(10), Metric::Area),
    copper("copper_area_inner11", CopperLayer::Inner(11), Metric::Area),
    copper("copper_area_inner12", CopperLayer::Inner(12), Metric::Area),
    copper("min_spacing_top", CopperLayer::Top, Metric::Spacing),
    copper("min_spacing_bottom", CopperLayer::Bottom, Metric::Spacing),
    copper("min_spacing_inner1", CopperLayer::Inner(1), Metric::Spacing),
    copper("min_spacing_inner2", CopperLayer::Inner(2), Metric::Spacing),
    copper("min_spacing_inner3", CopperLayer::Inner(3), Metric::Spacing),
    copper("min_spacing_inner4", CopperLayer::Inner(4), Metric::Spacing),
    copper("min_spacing_inner5", CopperLayer::Inner(5), Metric::Spacing),
    copper("min_spacing_inner6", CopperLayer::Inner(6), Metric::Spacing),
    copper("min_spacing_inner7", CopperLayer::Inner(7), Metric::Spacing),
    copper("min_spacing_inner8", CopperLayer::Inner(8), Metric::Spacing),
    copper("min_spacing_inner9", CopperLayer::Inner(9), Metric::Spacing),
    copper(
        "min_spacing_inner10",
        CopperLayer::Inner(10),
        Metric::Spacing,
    ),
    copper(
        "min_spacing_inner11",
        CopperLayer::Inner(11),
        Metric::Spacing,
    ),
    copper(
        "min_spacing_inner12",
        CopperLayer::Inner(12),
        Metric::Spacing,
    ),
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
    copper(
        "min_line_width_inner5",
        CopperLayer::Inner(5),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner6",
        CopperLayer::Inner(6),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner7",
        CopperLayer::Inner(7),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner8",
        CopperLayer::Inner(8),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner9",
        CopperLayer::Inner(9),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner10",
        CopperLayer::Inner(10),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner11",
        CopperLayer::Inner(11),
        Metric::Width,
    ),
    copper(
        "min_line_width_inner12",
        CopperLayer::Inner(12),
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

const fn pair_fact(
    name: &'static str,
    docs: &'static [&'static str],
    unit: Unit,
    extract: Extract,
) -> FactDef {
    FactDef {
        name,
        docs,
        unit,
        extract,
        guard: Guard::None,
    }
}

/// 版本对两版的说明与 inspect 标签
const VERSIONS: [(&str, &str); 2] = [("old", "inspect-old"), ("new", "inspect-new")];
const DRILL_DOCS: &[&str] = &["diff", "inspect-old", "inspect-new"];
const OUTLINE_DOCS: &[&str] = &["inspect-old", "inspect-new"];

/// corpus manifest [pair_facts] 的全部事实名（双向一致，未映射即 L0 硬失败）
const PAIR_FACTS: [FactDef; 7] = [
    pair_fact(
        "drill_hits_unchanged",
        DRILL_DOCS,
        Unit::Count,
        Extract::DrillHits(DrillHits::Unchanged),
    ),
    pair_fact(
        "drill_hits_removed",
        DRILL_DOCS,
        Unit::Count,
        Extract::DrillHits(DrillHits::Removed),
    ),
    pair_fact(
        "drill_hits_added",
        DRILL_DOCS,
        Unit::Count,
        Extract::DrillHits(DrillHits::Added),
    ),
    pair_fact(
        "copper_xor_area_top",
        &["diff"],
        Unit::Um2,
        Extract::XorArea("copper_top"),
    ),
    pair_fact(
        "copper_xor_area_bottom",
        &["diff"],
        Unit::Um2,
        Extract::XorArea("copper_bottom"),
    ),
    pair_fact(
        "outline_width_delta",
        OUTLINE_DOCS,
        Unit::Nm,
        Extract::OutlineDelta("/width_nm"),
    ),
    pair_fact(
        "outline_height_delta",
        OUTLINE_DOCS,
        Unit::Nm,
        Extract::OutlineDelta("/height_nm"),
    ),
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
    pair_facts: BTreeMap<String, ManifestFact>,
    boards: Vec<ManifestEntry>,
    pairs: Vec<ManifestEntry>,
}

#[derive(Deserialize)]
struct ManifestFact {
    unit: String,
}

/// 一条 [[boards]] 或 [[pairs]]
#[derive(Deserialize)]
struct ManifestEntry {
    id: String,
    path: String,
}

/// meta.toml 中本测试用到的字段
#[derive(Deserialize)]
struct Meta {
    board_zip_sha256: String,
}

/// 版本对 meta.toml 中本测试用到的字段
#[derive(Deserialize)]
struct PairMeta {
    old: VersionMeta,
    new: VersionMeta,
}

#[derive(Deserialize)]
struct VersionMeta {
    zip_sha256: String,
}

/// boards/<id>/truth.toml（schema 2）
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TruthFile {
    schema_version: i64,
    board: String,
    facts: Vec<TruthFact>,
}

/// pairs/<id>/truth.toml（schema 1）
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairTruth {
    schema_version: i64,
    pair: String,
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

/// known-defects.tsv 的一行；board 为板 id 或版本对 id（L0 保证两者不重名）；line 为文件物理行号（表头为第 1
/// 行）；observed 为登记时该项失败的指纹
#[derive(Debug)]
struct Defect {
    line: usize,
    board: String,
    check: String,
    issue: String,
    reason: String,
    observed: String,
}

/// 一项失败的检查：detail 给人读；observed 是与 known-defects.tsv 第 5 列逐字比较的指纹
struct Failed {
    detail: String,
    observed: String,
}

impl Failed {
    /// 指纹即失败消息本身（L1 检查与取不到值的事实）
    fn same(text: &str) -> Self {
        let text = one_line(text);
        Failed {
            detail: text.clone(),
            observed: text,
        }
    }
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

/// 一项检查的判定结果（检查是否失败 × 是否登记在 known-defects.tsv 且指纹相等）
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
    pairs: Vec<Pair>,
    defects: Vec<Defect>,
}

impl Corpus {
    /// 只留 n 份中的第 k 份：板与版本对按语料顺序连续编号后轮流分配，n 份合起来恰为全部
    fn keep_shard(&mut self, (k, n): (usize, usize)) {
        let mut index = 0;
        let mut keep = || {
            index += 1;
            (index - 1) % n == k - 1
        };
        self.boards.retain(|_| keep());
        self.pairs.retain(|_| keep());
    }
}

/// `<k>/<n>`，1 ≤ k ≤ n
fn parse_shard(text: &str) -> Option<(usize, usize)> {
    let (k, n) = text.split_once('/')?;
    let (k, n) = (k.parse().ok()?, n.parse().ok()?);
    (1..=n).contains(&k).then_some((k, n))
}

/// 一块板：board.zip 的绝对路径与校验后的 truth 事实
struct Board {
    id: String,
    zip: PathBuf,
    facts: Vec<Fact>,
}

/// 一组版本对：两版 zip 的绝对路径与校验后的 truth 事实
struct Pair {
    id: String,
    old: PathBuf,
    new: PathBuf,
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

/// 一块板或一组版本对的判定汇总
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
    let mut corpus = load_corpus(&repo_root()).unwrap_or_else(|problems| {
        panic!("{} L0 problem(s):\n{}", problems.len(), problems.join("\n"))
    });
    if let Some(value) = std::env::var_os(SHARD_ENV) {
        let shard = value.to_str().and_then(parse_shard);
        corpus.keep_shard(shard.unwrap_or_else(|| panic!("{SHARD_ENV}={value:?} is not <k>/<n>")));
        assert!(
            !corpus.boards.is_empty() || !corpus.pairs.is_empty(),
            "{SHARD_ENV}={value:?} selects no board or pair"
        );
    }
    let facts_total: usize = corpus
        .boards
        .iter()
        .map(|board| board.facts.len())
        .sum::<usize>()
        + corpus
            .pairs
            .iter()
            .map(|pair| pair.facts.len())
            .sum::<usize>();
    println!(
        "CORPUS-PIN commit={} boards={} pairs={} facts={facts_total} known_defects={}",
        corpus.commit,
        corpus.boards.len(),
        corpus.pairs.len(),
        corpus.defects.len()
    );
    let registry: BTreeMap<(&str, &str), &Defect> = corpus
        .defects
        .iter()
        .map(|defect| ((defect.board.as_str(), defect.check.as_str()), defect))
        .collect();

    let mut total = Tally::default();
    let mut blocking = Vec::new();
    let mut finish = |kind: &str, id: &str, facts: usize, tally: &Tally| {
        println!(
            "CORPUS-{kind} {id} l1={} facts={facts} pass={} xfail={} xpass={} failures={}",
            if tally.l1_failed { "fail" } else { "pass" },
            tally.facts_pass,
            tally.xfail,
            tally.xpass,
            tally.failures
        );
        total.facts_pass += tally.facts_pass;
        total.xfail += tally.xfail;
        total.xpass += tally.xpass;
        total.failures += tally.failures;
    };
    for board in &corpus.boards {
        let tally = check_board(board, &registry, &mut blocking);
        finish("BOARD", &board.id, board.facts.len(), &tally);
    }
    for pair in &corpus.pairs {
        let tally = check_pair(pair, &registry, &mut blocking);
        finish("PAIR", &pair.id, pair.facts.len(), &tally);
    }
    println!(
        "CORPUS-SUMMARY boards={} pairs={} facts={facts_total} pass={} xfail={} xpass={} failures={}",
        corpus.boards.len(),
        corpus.pairs.len(),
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
fn shard_parser_accepts_k_of_n_and_rejects_the_rest() {
    assert_eq!(parse_shard("1/1"), Some((1, 1)));
    assert_eq!(parse_shard("4/4"), Some((4, 4)));
    for bad in [
        "", "1", "/", "0/4", "5/4", "1/0", "0/0", "1/", "/4", "a/4", "-1/4", "1/4/4", " 1/4",
    ] {
        assert_eq!(parse_shard(bad), None, "{bad:?}");
    }
}

#[test]
fn shards_cover_every_board_and_pair_exactly_once() {
    let ids = |prefix: &str, count: usize| -> Vec<String> {
        (0..count).map(|i| format!("{prefix}{i}")).collect()
    };
    let corpus = || Corpus {
        commit: String::new(),
        boards: ids("b", 6)
            .into_iter()
            .map(|id| Board {
                id,
                zip: PathBuf::new(),
                facts: Vec::new(),
            })
            .collect(),
        pairs: ids("p", 3)
            .into_iter()
            .map(|id| Pair {
                id,
                old: PathBuf::new(),
                new: PathBuf::new(),
                facts: Vec::new(),
            })
            .collect(),
        defects: Vec::new(),
    };
    for n in 1..=10 {
        let mut seen = Vec::new();
        for k in 1..=n {
            let mut shard = corpus();
            shard.keep_shard((k, n));
            seen.extend(shard.boards.into_iter().map(|board| board.id));
            seen.extend(shard.pairs.into_iter().map(|pair| pair.id));
        }
        seen.sort();
        assert_eq!(seen, [ids("b", 6), ids("p", 3)].concat(), "n = {n}");
    }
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

    // diff 的 status 只作度量，失败都不可豁免
    let blocked = br#"{"ok":true,"status":"blocked","data":{}}"#;
    assert_eq!(
        checks(Cmd::Diff, &[rep(Some(0), blocked), rep(Some(0), blocked)]),
        Vec::<String>::new()
    );
    let (failures, _) = l1_failures(Cmd::Diff, &[rep(Some(0), ok), rep(Some(1), blocked)]);
    let found: Vec<(&str, bool)> = failures
        .iter()
        .map(|failure| (failure.check.as_str(), failure.waivable))
        .collect();
    assert_eq!(
        found,
        [
            ("l1:diff:exit_nonzero", false),
            ("l1:diff:nondeterministic_stdout", false),
        ]
    );
    let (old, new) = (Path::new("/v/old.zip"), Path::new("/v/new.zip"));
    assert_eq!(
        Cmd::Diff.argv(&[old, new]),
        [
            "diff",
            "--old",
            "/v/old.zip",
            "--new",
            "/v/new.zip",
            "--json"
        ]
    );
    assert_eq!(
        Cmd::Inspect.argv(&[old]),
        ["inspect", "/v/old.zip", "--json"]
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
fn inspect_blocked_detail_lists_blocking_codes() {
    let detail = |diagnostics: &[(&str, &str)]| {
        let diagnostics: Vec<Value> = diagnostics
            .iter()
            .map(|(code, severity)| serde_json::json!({"code": code, "severity": severity}))
            .collect();
        let failures = inspect_structure(&serde_json::json!({
            "status": "blocked",
            "data": {
                "files": [{"path": "board.zip!/a.gbr", "format": "gerber"}],
                "board": {"copper_layer_count": 2}
            },
            "diagnostics": diagnostics
        }));
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert_eq!(failures[0].check, "l1:inspect:blocked");
        assert!(failures[0].waivable);
        failures[0].detail.clone()
    };
    let outline = ("layer_outline_missing", "degraded");
    let fs_missing = ("gerber_fs_missing", "error");
    let base = detail(&[
        ("gerber_deprecated_command", "info"),
        outline,
        ("gerber_unknown_command", "warning"),
    ]);
    assert_eq!(base, "status is \"blocked\" [layer_outline_missing]");
    // 新增阻断 code 时消息变化；去重，且与诊断顺序无关
    let changed = "status is \"blocked\" [gerber_fs_missing layer_outline_missing]";
    assert_eq!(detail(&[outline, fs_missing, outline]), changed);
    assert_eq!(detail(&[fs_missing, outline]), changed);
    // 没有阻断诊断或没有 diagnostics 字段时只写 status
    assert_eq!(detail(&[("a", "info")]), "status is \"blocked\"");
    let bare = inspect_structure(&serde_json::json!({"status": "blocked"}));
    assert_eq!(bare[0].detail, "status is \"blocked\"");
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
    let pair_all = [
        ("drill_hits_unchanged", "count"),
        ("drill_hits_removed", "count"),
        ("drill_hits_added", "count"),
        ("copper_xor_area_top", "um2"),
        ("copper_xor_area_bottom", "um2"),
        ("outline_width_delta", "nm"),
        ("outline_height_delta", "nm"),
    ];
    let mapping = |facts: &[(&str, &str)], pair_facts: &[(&str, &str)]| {
        let mut text = String::from(
            "[[boards]]\nid = \"b\"\npath = \"boards/b\"\n\
             [[pairs]]\nid = \"p\"\npath = \"pairs/p\"\n",
        );
        for (section, facts) in [("facts", facts), ("pair_facts", pair_facts)] {
            for (name, unit) in facts {
                text.push_str(&format!("[{section}.{name}]\nunit = \"{unit}\"\n"));
            }
        }
        check_mappings(&parse_manifest(&text).expect("valid manifest"))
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
        ("copper_area_inner5", "um2"),
        ("copper_area_inner6", "um2"),
        ("copper_area_inner7", "um2"),
        ("copper_area_inner8", "um2"),
        ("copper_area_inner9", "um2"),
        ("copper_area_inner10", "um2"),
        ("copper_area_inner11", "um2"),
        ("copper_area_inner12", "um2"),
        ("min_spacing_top", "nm"),
        ("min_spacing_bottom", "nm"),
        ("min_spacing_inner1", "nm"),
        ("min_spacing_inner2", "nm"),
        ("min_spacing_inner3", "nm"),
        ("min_spacing_inner4", "nm"),
        ("min_spacing_inner5", "nm"),
        ("min_spacing_inner6", "nm"),
        ("min_spacing_inner7", "nm"),
        ("min_spacing_inner8", "nm"),
        ("min_spacing_inner9", "nm"),
        ("min_spacing_inner10", "nm"),
        ("min_spacing_inner11", "nm"),
        ("min_spacing_inner12", "nm"),
        ("min_line_width_top", "nm"),
        ("min_line_width_bottom", "nm"),
        ("min_line_width_inner1", "nm"),
        ("min_line_width_inner2", "nm"),
        ("min_line_width_inner3", "nm"),
        ("min_line_width_inner4", "nm"),
        ("min_line_width_inner5", "nm"),
        ("min_line_width_inner6", "nm"),
        ("min_line_width_inner7", "nm"),
        ("min_line_width_inner8", "nm"),
        ("min_line_width_inner9", "nm"),
        ("min_line_width_inner10", "nm"),
        ("min_line_width_inner11", "nm"),
        ("min_line_width_inner12", "nm"),
        ("min_annular_ring", "nm"),
    ];
    assert_eq!(mapping(&all, &pair_all), Vec::<String>::new());

    let stale = mapping(&all[..49], &pair_all);
    assert!(
        stale.len() == 1 && stale[0].contains("min_annular_ring") && stale[0].contains("(stale)"),
        "{stale:?}"
    );

    let mut extra = all.to_vec();
    extra.push(("board_thickness", "nm"));
    let unmapped = mapping(&extra, &pair_all);
    assert!(
        unmapped.len() == 1
            && unmapped[0].contains("board_thickness")
            && unmapped[0].contains("(unmapped)"),
        "{unmapped:?}"
    );

    let mut wrong_unit = all.to_vec();
    wrong_unit[1] = ("file_count", "nm");
    let unit = mapping(&wrong_unit, &pair_all);
    assert!(
        unit.len() == 1 && unit[0].contains("file_count") && unit[0].contains("unit"),
        "{unit:?}"
    );

    // 两张表互不通用；[pair_facts] 的消息写明自己的节与表
    let mut swapped = pair_all[1..].to_vec();
    swapped.push(("file_count", "count"));
    swapped[1].1 = "nm";
    assert_eq!(
        mapping(&all, &swapped),
        [
            "fact \"drill_hits_added\": manifest unit \"nm\" != PAIR_FACTS unit \"count\"",
            "fact \"file_count\" is in manifest [pair_facts] but not in PAIR_FACTS (unmapped)",
            "fact \"drill_hits_unchanged\" is in PAIR_FACTS but not in manifest [pair_facts] (stale)",
        ]
    );

    assert_eq!(PAIR_FACTS.len(), 7);
    assert_eq!(FACTS.len(), 50);
    let mut names: Vec<&str> = FACTS.iter().map(|def| def.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), FACTS.len(), "FACTS names must be unique");
    let known_docs = |defs: &[FactDef], labels: &[&str]| {
        defs.iter()
            .all(|def| !def.docs.is_empty() && def.docs.iter().all(|doc| labels.contains(doc)))
    };
    assert!(known_docs(&FACTS, &Cmd::BOARD.map(Cmd::name)));
    assert!(known_docs(
        &PAIR_FACTS,
        &["diff", "inspect-old", "inspect-new"]
    ));
    assert_eq!(
        [
            Cmd::Inspect,
            Cmd::Measure,
            Cmd::Audit,
            Cmd::Render,
            Cmd::Diff
        ]
        .map(Cmd::name),
        ["inspect", "measure", "audit", "render", "diff"]
    );
    assert_eq!(
        fact_def(&FACTS, "file_count").map(|def| def.unit),
        Some(Unit::Count)
    );
    assert!(fact_def(&FACTS, "nope").is_none());
}

#[test]
fn manifest_parser_reads_boards_and_rejects_bad_paths() {
    let facts = "[facts.file_count]\nunit = \"count\"\ndescription = \"members\"\n";
    let pair_facts = "[pair_facts.drill_hits_added]\nunit = \"count\"\n";
    let vocab = format!("{facts}{pair_facts}");
    let board = |id: &str, path: &str| {
        format!(
            "[[boards]]\nid = \"{id}\"\neda = \"kicad\"\ncategory = \"kicad\"\npath = \"{path}\"\n"
        )
    };
    let pair = |id: &str, path: &str| {
        format!("[[pairs]]\nid = \"{id}\"\neda = \"kicad\"\npath = \"{path}\"\n")
    };
    let a = board("a", "boards/a");
    let p = pair("p", "pairs/p");
    let valid = format!(
        "schema_version = 1\n[policy]\nmin_boards_total = 2\n{vocab}{}{}{p}",
        board("kicad-a", "boards/kicad-a"),
        board("eagle-b", "boards/eagle-b")
    );
    let manifest = parse_manifest(&valid).expect("valid manifest");
    let ids: Vec<&str> = manifest.boards.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["kicad-a", "eagle-b"]);
    assert_eq!(manifest.pairs[0].id, "p");
    assert_eq!(manifest.facts["file_count"].unit, "count");
    assert_eq!(manifest.pair_facts["drill_hits_added"].unit, "count");

    for (text, error) in [
        (format!("{vocab}{a}{a}{p}"), "boards[1]: duplicate"),
        (
            format!("{vocab}{}{p}", board("a", "boards/other")),
            "boards[0]: path",
        ),
        (
            format!("{vocab}{}{p}", board("..", "boards/..")),
            "boards[0]: id",
        ),
        (
            format!("{vocab}{}{p}", board("Kicad-a", "boards/Kicad-a")),
            "boards[0]: id",
        ),
        (format!("boards = []\n{vocab}{p}"), "no [[boards]]"),
        (format!("{pair_facts}{a}{p}"), "missing field `facts`"),
        (format!("{facts}{a}{p}"), "missing field `pair_facts`"),
        (
            format!("pair_facts = {{}}\n{facts}{a}{p}"),
            "[pair_facts] is empty",
        ),
        (format!("{vocab}{a}"), "missing field `pairs`"),
        (format!("pairs = []\n{vocab}{a}"), "no [[pairs]]"),
        (
            format!("{vocab}{a}{}", pair("p", "boards/p")),
            "pairs[0]: path",
        ),
        (
            format!("{vocab}{a}{}", pair("P", "pairs/P")),
            "pairs[0]: id",
        ),
        (format!("{vocab}{a}{p}{p}"), "pairs[1]: duplicate"),
        (
            format!("{vocab}{a}{p}{}", pair("a", "pairs/a")),
            "pairs[1]: id \"a\" is also a board id",
        ),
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
    let vocab = test_vocab(&FACTS);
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
fn pair_truth_parser_accepts_schema_1_and_rejects_mismatches() {
    let vocab = test_vocab(&PAIR_FACTS);
    let fact = |name: &str| {
        format!("[[facts]]\nname = \"{name}\"\nexpect = -5\nrel_tol = 0.5\nsource = \"s\"\n")
    };
    let truth = |schema: i64, pair: &str, facts: &str| {
        format!("schema_version = {schema}\npair = \"{pair}\"\n{facts}")
    };
    let delta = fact("outline_width_delta");
    assert_eq!(
        parse_pair_truth(&truth(1, "unit-pair", &delta), "unit-pair", &vocab),
        Ok(vec![Fact {
            name: "outline_width_delta".to_owned(),
            expect: Number::Int(-5),
            tol: Some(Tol { abs: 0.0, rel: 0.5 }),
        }])
    );
    for (text, error) in [
        (
            truth(2, "unit-pair", &delta),
            "schema_version is 2, expected 1",
        ),
        (
            truth(1, "other", &delta),
            "pair \"other\" != directory id \"unit-pair\"",
        ),
        (
            truth(1, "unit-pair", &format!("board = \"b\"\n{delta}")),
            "unknown field",
        ),
        (
            truth(1, "unit-pair", &fact("outline_width")),
            "name is not in manifest [pair_facts]",
        ),
        (truth(1, "unit-pair", "facts = []\n"), "at least one fact"),
    ] {
        let result = parse_pair_truth(&text, "unit-pair", &vocab);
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

    let new_sha = "fedcba9876543210".repeat(4);
    let pair = |old: &str, new: &str| {
        format!(
            "license = \"MIT\"\n[old]\nzip_sha256 = \"{old}\"\n[[old.files]]\nmember = \"a\"\n\
             [new]\nzip_sha256 = \"{new}\"\n"
        )
    };
    assert_eq!(
        parse_pair_meta_shas(&pair(&sha, &new_sha)),
        Ok([sha.clone(), new_sha.clone()])
    );
    for (text, error) in [
        (pair("00", &new_sha), "[old].zip_sha256"),
        (pair(&sha, "00"), "[new].zip_sha256"),
        (
            format!("[old]\nzip_sha256 = \"{sha}\"\n"),
            "missing field `new`",
        ),
    ] {
        let result = parse_pair_meta_shas(&text);
        assert!(
            result.as_ref().is_err_and(|e| e.contains(error)),
            "{text:?}: expected an error containing {error:?}, got {result:?}"
        );
    }
}

/// 14 层板的 inspect / measure 输出：每个 FACTS 事实都能取到值（单元测试用）
fn fourteen_layer_docs() -> Docs {
    let mut copper = vec![("top.gbr".to_owned(), "copper_top", 1)];
    copper.extend((1..=12).map(|n| (format!("in{n}.gbr"), "copper_inner", n + 1)));
    copper.push(("bottom.gbr".to_owned(), "copper_bottom", 14));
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
                "copper_layer_count": 14,
                "outline": {"source": "profile_layer", "width_nm": 1000, "height_nm": 2000},
                "job": {"layer_number": 14},
                "holes": {"total_hits": 10, "total_slots": 3, "g85_slots": 1, "counts_trusted": true}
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
    let def = fact_def(&FACTS, name).or_else(|| fact_def(&PAIR_FACTS, name));
    extract(def.expect("mapped fact"), docs)
}

#[test]
fn fact_extraction_reports_missing_blocked_type_and_guard() {
    let value = |name: &str, docs: &Docs| extract_fact(name, docs).map(|known| known.value).ok();
    let good = fourteen_layer_docs();
    for def in &FACTS {
        assert!(extract(def, &good).is_ok(), "{}", def.name);
    }
    assert_eq!(value("file_count", &good), Some(Value::from(3)));
    assert_eq!(value("outline_height", &good), Some(Value::from(2000)));
    assert_eq!(
        value("copper_area_inner4", &good),
        Some(Value::from(5_000_000))
    );
    assert_eq!(
        value("min_spacing_bottom", &good),
        Some(Value::from(14_000))
    );
    assert_eq!(
        value("min_line_width_inner1", &good),
        Some(Value::from(200))
    );
    assert_eq!(value("min_annular_ring", &good), Some(Value::from(150_000)));

    let edit = |label: &'static str, pointer: &str, value: Value| {
        let mut docs = fourteen_layer_docs();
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
fn output_matches_treats_star_as_one_segment() {
    for (pattern, output, expected) in [
        ("board:board/outline", "board:board/outline", true),
        (
            "layer:board.zip!/*/min_spacing",
            "layer:board.zip!/top.gbr/min_spacing",
            true,
        ),
        ("board:board/*", "board:board/annular_ring/plated", false),
        (
            "layer:board.zip!/a.gbr/*",
            "layer:board.zip!/b.gbr/copper_area",
            false,
        ),
    ] {
        assert_eq!(
            output_matches(pattern, output),
            expected,
            "{pattern} {output}"
        );
    }
}

#[test]
fn blocked_facts_list_the_codes_behind_their_outputs() {
    let error = |name: &str, docs: &Docs| {
        extract_fact(name, docs)
            .expect_err("extraction must fail")
            .to_string()
    };
    let layer = |path: &str, role: &str| serde_json::json!({"path": path, "role": role});
    let blocked =
        |path: &str| serde_json::json!({"path": path, "copper_area": null, "min_spacing": null});
    let (top, bottom) = ("board.zip!/top.gbr", "board.zip!/bottom.gbr");
    let region = || {
        diag(
            "geom_region_invalid",
            &format!("layer:{bottom}/copper_area"),
            "",
        )
    };
    let docs = Docs::from([
        (
            "inspect",
            serde_json::json!({"data": {"layers": [layer(top, "copper_top"), layer(bottom, "copper_bottom")]}}),
        ),
        (
            "measure",
            serde_json::json!({
                "data": {"layers": [blocked(top), blocked(bottom)]},
                "diagnostics": [
                    diag(
                        "measure_layer_geometry_blocked",
                        &format!("layer:{top}/copper_area"),
                        "not computed (see gerber_arc_tiny_chord@board.zip!/top.gbr:20, gerber_arc_center_unresolved@board.zip!/top.gbr:10)"
                    ),
                    diag("gerber_fs_missing", &format!("layer:{top}/geometry"), ""),
                    diag("measure_work_budget_exceeded", "layer:board.zip!/*/min_spacing", ""),
                    region(),
                    region()
                ]
            }),
        ),
    ]);
    for (name, expected) in [
        (
            "copper_area_top",
            "blocked (null) measure layer \"board.zip!/top.gbr\" /copper_area [gerber_arc_center_unresolved gerber_arc_tiny_chord gerber_fs_missing measure_layer_geometry_blocked]",
        ),
        (
            "min_spacing_top",
            "blocked (null) measure layer \"board.zip!/top.gbr\" /min_spacing [gerber_fs_missing measure_work_budget_exceeded]",
        ),
        (
            "copper_area_bottom",
            "blocked (null) measure layer \"board.zip!/bottom.gbr\" /copper_area [geom_region_invalid]",
        ),
        (
            "min_spacing_bottom",
            "blocked (null) measure layer \"board.zip!/bottom.gbr\" /min_spacing [measure_work_budget_exceeded]",
        ),
    ] {
        assert_eq!(error(name, &docs), expected);
    }

    // 环宽：整项为 null 时附 code；两类都不适用时不附
    let ring = |annular_ring: Value| {
        let measure = serde_json::json!({
            "data": {"annular_ring": annular_ring},
            "diagnostics": [diag(
                "measure_annular_drill_format_blocked",
                "board:board/annular_ring",
                "not computed (see excellon_format_undeclared@board.zip!/a.drl:0)"
            )]
        });
        error("min_annular_ring", &Docs::from([("measure", measure)]))
    };
    assert_eq!(
        ring(Value::Null),
        "blocked (null) /data/annular_ring [excellon_format_undeclared measure_annular_drill_format_blocked]"
    );
    let none = serde_json::json!({"not_applicable": "no_measured_holes"});
    assert_eq!(
        ring(serde_json::json!({"plated": none.clone(), "unknown_plating": none})),
        "not_applicable no_measured_holes /data/annular_ring/plated"
    );
    // 诊断只登记在某一类上，该类为 null
    let ring_class = |plated: Value, unknown_plating: Value, output: &str| {
        let measure = serde_json::json!({
            "data": {"annular_ring": {"plated": plated, "unknown_plating": unknown_plating}},
            "diagnostics": [diag("measure_layer_geometry_blocked", output, "")]
        });
        extract_fact("min_annular_ring", &Docs::from([("measure", measure)]))
            .expect_err("extraction must fail")
            .to_string()
    };
    let known = serde_json::json!({"value": 150_000});
    assert_eq!(
        ring_class(
            Value::Null,
            known.clone(),
            "board:board/annular_ring/plated"
        ),
        "blocked (null) /data/annular_ring/plated [measure_layer_geometry_blocked]"
    );
    assert_eq!(
        ring_class(
            known,
            Value::Null,
            "board:board/annular_ring/unknown_plating"
        ),
        "blocked (null) /data/annular_ring/unknown_plating [measure_layer_geometry_blocked]"
    );

    // 只有 Blocked 附 code；没有 code 时原样返回
    let codes = BTreeSet::from(["a".to_owned()]);
    for (error, codes, expected) in [
        (FactError::Guard("g".to_owned()), codes.clone(), "guard g"),
        (
            FactError::NotApplicable("n".to_owned()),
            codes,
            "not_applicable n",
        ),
        (
            FactError::Blocked("b".to_owned()),
            BTreeSet::new(),
            "blocked (null) b",
        ),
    ] {
        assert_eq!(with_codes(error, codes).to_string(), expected);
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
    let mut docs = fourteen_layer_docs();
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
        "CORPUS-FACT unit-a min_spacing_top expect=1000 actual=14000 result=fail"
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
        "kicad-a\tfact:outline_width\tISS-20261221-026\toutline is null\tguard /data/board/outline/source missing",
        "kicad-a\tl1:inspect:blocked\tISS-20261221-027\tinspect blocked\tstatus is \"blocked\" [layer_outline_missing]",
    ]))
    .expect("valid known-defects");
    assert_eq!(valid.len(), 2);
    let first = &valid[0];
    assert_eq!(first.line, 2);
    assert_eq!(first.board, "kicad-a");
    assert_eq!(first.check, "fact:outline_width");
    assert_eq!(first.issue, "ISS-20261221-026");
    assert_eq!(first.reason, "outline is null");
    assert_eq!(first.observed, "guard /data/board/outline/source missing");
    assert_eq!(valid[1].line, 3);

    let row = |check: &str| format!("kicad-a\t{check}\tISS-20261221-026\tr\to");
    let mut cases: Vec<(String, &str)> = vec![
        (
            format!("{DEFECTS_HEADER}\r\n"),
            "known-defects.tsv:1: carriage return",
        ),
        (
            "board\tcheck\tissue\treason\n".to_owned(),
            "known-defects.tsv:1: header",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-20261221-026\tr"]),
            "known-defects.tsv:2: expected 5 tab-separated fields, found 4",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-20261221-026\tr\t"]),
            "known-defects.tsv:2: empty field",
        ),
        (
            rows(&["Kicad-a\tfact:file_count\tISS-20261221-026\tr\to"]),
            "known-defects.tsv:2: board",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-1\tr\to"]),
            "known-defects.tsv:2: issue",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tiss-20261221-001\tr\to"]),
            "known-defects.tsv:2: issue",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-20261221-026\tr\tvalue=1  x"]),
            "known-defects.tsv:2: observed",
        ),
        (
            rows(&["kicad-a\tfact:file_count\tISS-20261221-026\tr\tvalue=1 "]),
            "known-defects.tsv:2: observed",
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
         board-b\tfact:file_count\tISS-20261221-001\tr\to\n\
         board-a\tfact:total_hits\tISS-20261221-002\tr\to\n\
         board-a\tfact:file_count\tISS-20261221-003\tr\to\n\
         board-a\tl1:inspect:blocked\tISS-20261221-004\tr\to\n\
         unit-pair\tfact:drill_hits_added\tISS-20261221-005\tr\to\n\
         unit-pair\tfact:file_count\tISS-20261221-006\tr\to\n"
    ))
    .expect("valid known-defects");
    let facts = |name: &str| {
        vec![Fact {
            name: name.to_owned(),
            expect: Number::Int(3),
            tol: None,
        }]
    };
    let truths = BTreeMap::from([
        ("board-a".to_owned(), facts("file_count")),
        ("unit-pair".to_owned(), facts("drill_hits_added")),
    ]);
    assert_eq!(
        stale_defects(&defects, &truths),
        [
            "known-defects.tsv:2: board \"board-b\" is not in manifest",
            "known-defects.tsv:3: fact \"total_hits\" is not in board-a/truth.toml",
            "known-defects.tsv:7: fact \"file_count\" is not in unit-pair/truth.toml",
        ]
    );

    for (observed, registered, outcome) in [
        (None, None, Outcome::Pass),
        (Some("a"), None, Outcome::Fail),
        (Some("a"), Some("a"), Outcome::XFail),
        (Some("a"), Some("b"), Outcome::Fail),
        (None, Some("a"), Outcome::XPass),
    ] {
        assert_eq!(
            classify(observed, registered),
            outcome,
            "{observed:?} {registered:?}"
        );
    }
}

#[test]
fn registered_checks_waive_only_the_recorded_fingerprint() {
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

    // (登记的 observed, 取值结果, 判定, (xfail, xpass, failures), 阻断的整行)
    for (observed, actual, outcome, counts, blocked) in [
        (
            Some("missing /data/files"),
            missing(),
            Outcome::XFail,
            (1, 0, 0),
            None,
        ),
        (
            Some("blocked (null) x [a]"),
            Err(FactError::Blocked("x [a b]".to_owned())),
            Outcome::Fail,
            (0, 0, 1),
            Some("CORPUS-FAIL unit-a fact:file_count blocked (null) x [a b]; registered as ISS-20261221-026 with observed blocked (null) x [a] (known-defects.tsv:2) | observed: blocked (null) x [a b]"),
        ),
        (Some("value=4"), known(4), Outcome::XFail, (1, 0, 0), None),
        (
            Some("value=4"),
            known(5),
            Outcome::Fail,
            (0, 0, 1),
            Some("CORPUS-FAIL unit-a fact:file_count expected 3, got 5; registered as ISS-20261221-026 with observed value=4 (known-defects.tsv:2) | observed: value=5"),
        ),
        (
            Some("missing /data/files"),
            known(4),
            Outcome::Fail,
            (0, 0, 1),
            Some("CORPUS-FAIL unit-a fact:file_count expected 3, got 4; registered as ISS-20261221-026 with observed missing /data/files (known-defects.tsv:2) | observed: value=4"),
        ),
        (
            Some("value=4"),
            known(3),
            Outcome::XPass,
            (0, 1, 0),
            Some("CORPUS-XPASS unit-a fact:file_count ISS-20261221-026 remove this row from known-defects.tsv"),
        ),
        (
            None,
            missing(),
            Outcome::Fail,
            (0, 0, 1),
            Some("CORPUS-FAIL unit-a fact:file_count missing /data/files | observed: missing /data/files"),
        ),
        (
            None,
            known(4),
            Outcome::Fail,
            (0, 0, 1),
            Some("CORPUS-FAIL unit-a fact:file_count expected 3, got 4 | observed: value=4"),
        ),
        (None, known(3), Outcome::Pass, (0, 0, 0), None),
    ] {
        let case = format!("registered={observed:?} {actual:?}");
        let rows = observed.map_or_else(String::new, |observed| {
            format!("unit-a\tfact:file_count\tISS-20261221-026\tr\t{observed}\n")
        });
        let defects = parse_known_defects(&format!("{DEFECTS_HEADER}\n{rows}"))
            .expect("valid known-defects");
        let registry: BTreeMap<(&str, &str), &Defect> = defects
            .iter()
            .map(|defect| ((defect.board.as_str(), defect.check.as_str()), defect))
            .collect();
        let mut blocking = Vec::new();
        let mut judge = Judge::new("unit-a", &registry, &mut blocking);
        assert_eq!(judge.fact(&fact, &actual), outcome, "{case}");
        assert!(judge.evaluated.contains("fact:file_count"), "{case}");
        let tally = &judge.tally;
        assert_eq!((tally.xfail, tally.xpass, tally.failures), counts, "{case}");
        assert_eq!(blocking, Vec::from_iter(blocked), "{case}");
    }
}

#[test]
fn pair_inspect_failures_merge_into_one_verdict() {
    let defects = parse_known_defects(&format!(
        "{DEFECTS_HEADER}\nunit-pair\tl1:inspect:blocked\tISS-20261221-026\tr\told: status is \"blocked\"\n"
    ))
    .expect("valid known-defects");
    let registered: BTreeMap<(&str, &str), &Defect> = defects
        .iter()
        .map(|defect| ((defect.board.as_str(), defect.check.as_str()), defect))
        .collect();
    let unregistered = BTreeMap::new();
    let failure = |code: &str, detail: &str| {
        let check = format!("l1:inspect:{code}");
        Failure {
            waivable: WAIVABLE_L1.contains(&check.as_str()),
            check,
            detail: detail.to_owned(),
        }
    };
    let blocked = || vec![failure("blocked", "status is \"blocked\"")];
    let timeout = || vec![failure("timeout", "run 1")];

    let merged = merge_versions(blocked(), blocked());
    assert_eq!(merged.len(), 1, "{merged:?}");
    assert_eq!(
        merged[0].detail,
        "old: status is \"blocked\"; new: status is \"blocked\""
    );
    let merged = merge_versions(Vec::new(), blocked());
    assert_eq!(merged[0].detail, "new: status is \"blocked\"");

    // (登记, old, new, (xfail, xpass, failures), 阻断行的开头)
    let xpass = "CORPUS-XPASS unit-pair l1:inspect:blocked ISS-20261221-026";
    for (is_registered, old, new, counts, blocked_lines) in [
        (true, blocked(), Vec::new(), (1, 0, 0), vec![]),
        // 指纹含版本：登记的是旧版失败，新版失败即不等
        (
            true,
            Vec::new(),
            blocked(),
            (0, 0, 1),
            vec!["CORPUS-FAIL unit-pair l1:inspect:blocked new: status is \"blocked\"; registered as ISS-20261221-026 with observed old: status is \"blocked\" (known-defects.tsv:2) | observed: new: status is \"blocked\""],
        ),
        (
            true,
            blocked(),
            blocked(),
            (0, 0, 1),
            vec!["CORPUS-FAIL unit-pair l1:inspect:blocked old: status is \"blocked\"; new: status is \"blocked\"; registered as ISS-20261221-026 with observed old: status is \"blocked\" (known-defects.tsv:2) | observed: old: status is \"blocked\"; new: status is \"blocked\""],
        ),
        (
            false,
            blocked(),
            Vec::new(),
            (0, 0, 1),
            vec!["CORPUS-FAIL unit-pair l1:inspect:blocked old: status"],
        ),
        (true, Vec::new(), Vec::new(), (0, 1, 0), vec![xpass]),
        (false, Vec::new(), Vec::new(), (0, 0, 0), vec![]),
        // 一版超时：不判 blocked 通过，登记行按未判定失败
        (
            true,
            timeout(),
            Vec::new(),
            (0, 0, 2),
            vec![
                "CORPUS-FAIL unit-pair l1:inspect:timeout old: run 1",
                "CORPUS-FAIL unit-pair l1:inspect:blocked unevaluated",
            ],
        ),
    ] {
        let case = format!("registered={is_registered} old={old:?} new={new:?}");
        let registry = if is_registered {
            &registered
        } else {
            &unregistered
        };
        let mut blocking = Vec::new();
        let mut judge = Judge::new("unit-pair", registry, &mut blocking);
        judge.l1_command(Cmd::Inspect, &merge_versions(old, new));
        let tally = judge.finish();
        assert_eq!((tally.xfail, tally.xpass, tally.failures), counts, "{case}");
        assert_eq!(tally.l1_failed, !blocked_lines.is_empty(), "{case}");
        assert_eq!(blocking.len(), blocked_lines.len(), "{case}: {blocking:?}");
        for (line, prefix) in blocking.iter().zip(blocked_lines) {
            assert!(line.starts_with(prefix), "{case}: {line}");
            // 只有可登记的失败行末带指纹
            let waivable = line.starts_with("CORPUS-FAIL unit-pair l1:inspect:blocked ")
                && !line.contains(" unevaluated: ");
            assert_eq!(line.contains(" | observed: "), waivable, "{case}: {line}");
        }
    }
}

/// 版本对的 diff / inspect-old / inspect-new 输出：旧版 7 孔、新版 8 孔，5 孔不变（单元测试用）
fn pair_docs() -> Docs {
    let inspect = |hits: i64, width: i64| {
        serde_json::json!({"data": {"board": {
            "outline": {"source": "profile_layer", "width_nm": width, "height_nm": 2000},
            "holes": {"total_hits": hits, "total_slots": 0, "counts_trusted": true}
        }}})
    };
    let diff = serde_json::json!({"data": {
        "drill_pools": [
            {"plating": "plated", "old_layers": ["old:p.drl"], "new_layers": ["new:p.drl"], "unchanged": 4},
            {"plating": "non_plated", "old_layers": ["old:n.drl"], "new_layers": ["new:n.drl", "new:p.drl"], "unchanged": 1}
        ],
        "layer_rows": [
            {"path": "old:top.gbr", "total": 100, "unchanged": 0, "blocked": 0},
            {"path": "old:p.drl", "total": 5, "unchanged": 4, "blocked": 0},
            {"path": "new:p.drl", "total": 6, "unchanged": 4, "blocked": 0},
            {"path": "old:n.drl", "total": 2, "unchanged": 1, "blocked": 0},
            {"path": "new:n.drl", "total": 2, "unchanged": 1, "blocked": 0}
        ],
        "layer_pairs": [
            {
                "status": "paired",
                "key": {"role": "copper_top"},
                "new": "new:top.gbr",
                "xor": {"area_mm2": {"value": 11.062842}, "uncertain": false}
            },
            {
                "status": "paired",
                "key": {"role": "copper_bottom"},
                "new": "new:bottom.gbr",
                "xor": {"area_mm2": {"value": 0.0}, "uncertain": true}
            }
        ]
    }});
    Docs::from([
        ("diff", diff),
        ("inspect-old", inspect(7, 1000)),
        ("inspect-new", inspect(8, 400)),
    ])
}

/// pair_docs 中一处改为 value 后，取 name 的值或错误消息
fn pair_value(name: &str, label: &str, pointer: &str, value: Value) -> Result<Known, String> {
    let mut docs = pair_docs();
    *docs
        .get_mut(label)
        .and_then(|doc| doc.pointer_mut(pointer))
        .expect("existing pointer") = value;
    extract_fact(name, &docs).map_err(|e| e.to_string())
}

#[test]
fn drill_hit_facts_require_trusted_consistent_counts() {
    let docs = pair_docs();
    for (name, expected) in [
        ("drill_hits_unchanged", 5),
        ("drill_hits_removed", 2),
        ("drill_hits_added", 3),
    ] {
        let known = extract_fact(name, &docs).expect("known value");
        assert_eq!(known.value, Value::from(expected), "{name}");
    }
    for (label, pointer, value, error) in [
        (
            "inspect-old",
            "/data/board/holes/counts_trusted",
            Value::from(false),
            "guard inspect-old /data/board/holes/counts_trusted is false, expected true",
        ),
        (
            "inspect-new",
            "/data/board/holes/total_slots",
            Value::from(1),
            "guard inspect-new /data/board/holes/total_slots is 1, expected 0",
        ),
        (
            "inspect-new",
            "/data/board/holes/total_hits",
            Value::from(9),
            "guard inspect-new /data/board/holes/total_hits is 9, expected 8",
        ),
        (
            "diff",
            "/data/layer_rows/1/blocked",
            Value::from(1),
            "guard diff layer row \"old:p.drl\" /blocked is 1, expected 0",
        ),
        (
            "diff",
            "/data/layer_rows/3/path",
            Value::from("old:other.drl"),
            "guard expected exactly one diff layer row with path \"old:n.drl\", found 0",
        ),
    ] {
        // 任一版不满足前置条件，三个事实都没有值
        for name in [
            "drill_hits_unchanged",
            "drill_hits_removed",
            "drill_hits_added",
        ] {
            assert_eq!(
                pair_value(name, label, pointer, value.clone()),
                Err(error.to_owned()),
                "{name}"
            );
        }
    }
}

#[test]
fn xor_area_facts_need_one_paired_layer_with_a_value() {
    let docs = pair_docs();
    let known = |um2: i64, uncertain: bool| Known {
        value: Value::from(um2),
        uncertain,
    };
    let top = extract_fact("copper_xor_area_top", &docs).map_err(|e| e.to_string());
    assert_eq!(top, Ok(known(11_062_842, false)));
    let bottom = extract_fact("copper_xor_area_bottom", &docs).map_err(|e| e.to_string());
    assert_eq!(bottom, Ok(known(0, true)));

    let top = "/data/layer_pairs/0";
    for (pointer, value, error) in [
        ("/xor", Value::Null, "blocked (null) copper_top /xor"),
        (
            "/xor",
            serde_json::json!({"not_applicable": "not_copper_pair"}),
            "not_applicable not_copper_pair copper_top /xor",
        ),
        (
            "/status",
            Value::from("removed"),
            "guard expected exactly one paired layer with role copper_top, found 0",
        ),
        (
            "/key/role",
            Value::from("copper_bottom"),
            "guard expected exactly one paired layer with role copper_top, found 0",
        ),
    ] {
        assert_eq!(
            pair_value(
                "copper_xor_area_top",
                "diff",
                &format!("{top}{pointer}"),
                value
            ),
            Err(error.to_owned())
        );
    }
    assert_eq!(
        pair_value(
            "copper_xor_area_bottom",
            "diff",
            &format!("{top}/key/role"),
            Value::from("copper_bottom")
        ),
        Err("guard expected exactly one paired layer with role copper_bottom, found 2".to_owned())
    );
}

#[test]
fn outline_delta_is_signed_and_requires_profile_layers() {
    let mut docs = pair_docs();
    let value = |name: &str, docs: &Docs| {
        extract_fact(name, docs)
            .map(|known| known.value)
            .map_err(|e| e.to_string())
    };
    assert_eq!(value("outline_width_delta", &docs), Ok(Value::from(-600)));
    assert_eq!(value("outline_height_delta", &docs), Ok(Value::from(0)));

    let outline = "/data/board/outline";
    assert_eq!(
        pair_value("outline_width_delta", "inspect-new", outline, Value::Null),
        Err("blocked (null) new: /data/board/outline".to_owned())
    );
    assert_eq!(
        pair_value(
            "outline_width_delta",
            "inspect-old",
            &format!("{outline}/source"),
            Value::from("gbrjob")
        ),
        Err(
            "guard old: /data/board/outline/source is \"gbrjob\", expected \"profile_layer\""
                .to_owned()
        )
    );
    for label in ["inspect-old", "inspect-new"] {
        let doc = docs.get_mut(label).expect("inspect doc");
        doc["data"]["board"]["outline"] = Value::Null;
    }
    assert_eq!(
        value("outline_height_delta", &docs),
        Err("blocked (null) old and new: /data/board/outline".to_owned())
    );
}

/// 一条诊断（单元测试用）
fn diag(code: &str, output: &str, message: &str) -> Value {
    serde_json::json!({"code": code, "affected_outputs": [output], "message": message})
}

#[test]
fn blocked_board_and_pair_facts_list_the_codes_behind_their_outputs() {
    let error = |name: &str, docs: &Docs| {
        extract_fact(name, docs)
            .expect_err("extraction must fail")
            .to_string()
    };

    // 铜层数：诊断登记在铜层数本身，或登记在 role 未定的层上
    let count = |role: Value| {
        let inspect = serde_json::json!({
            "data": {
                "board": {"copper_layer_count": null},
                "layers": [{"path": "in1.gbr", "role": role}]
            },
            "diagnostics": [
                diag("layer_stackup_order_unknown", "board:board/copper_layer_count", ""),
                diag("layer_role_ambiguous", "layer:in1.gbr/role", ""),
                diag("layer_outline_missing", "board:board/outline", "")
            ]
        });
        error("copper_layer_count", &Docs::from([("inspect", inspect)]))
    };
    assert_eq!(
        count(Value::from("copper_inner")),
        "blocked (null) /data/board/copper_layer_count [layer_stackup_order_unknown]"
    );
    assert_eq!(
        count(Value::Null),
        "blocked (null) /data/board/copper_layer_count [layer_role_ambiguous layer_stackup_order_unknown]"
    );

    // 板框差：只查板框为 null 的版本；诊断登记在板框本身，或登记在 Profile 层的几何、图元上
    let inspect = |outline: Value, code: &str, output: &str| {
        serde_json::json!({
            "data": {
                "board": {"outline": outline},
                "layers": [
                    {"path": "edge.gbr", "role": "profile"},
                    {"path": "top.gbr", "role": "copper_top"}
                ]
            },
            "diagnostics": [
                diag(code, output, ""),
                diag("gerber_fs_missing", "layer:top.gbr/geometry", "")
            ]
        })
    };
    for (output, old_outline, expected) in [
        (
            "board:board/outline",
            Value::from("known"),
            "blocked (null) new: /data/board/outline [layer_outline_multiple]",
        ),
        (
            "layer:edge.gbr/items",
            Value::Null,
            "blocked (null) old and new: /data/board/outline [gerber_arc_tiny_chord layer_outline_multiple]",
        ),
    ] {
        let docs = Docs::from([
            ("inspect-old", inspect(old_outline, "gerber_arc_tiny_chord", "layer:edge.gbr/geometry")),
            ("inspect-new", inspect(Value::Null, "layer_outline_multiple", output)),
        ]);
        assert_eq!(error("outline_width_delta", &docs), expected);
    }

    // XOR 与钻孔池：同一份 diff 的诊断按输出名区分
    let mut docs = pair_docs();
    let diff = docs.get_mut("diff").expect("diff doc");
    diff["data"]["layer_pairs"][0]["xor"] = Value::Null;
    diff["data"]["layer_pairs"][1]["xor"] = Value::Null;
    diff["data"]["drill_pools"][0]["unchanged"] = Value::Null;
    diff["diagnostics"] = Value::from(vec![
        diag(
            "diff_xor_layer_blocked",
            "layer:new:top.gbr/xor",
            "not computed (see gerber_arc_tiny_chord@new:top.gbr:20)",
        ),
        diag(
            "measure_work_budget_exceeded",
            "layer:new:bottom.gbr/xor",
            "",
        ),
        diag(
            "diff_drill_pool_blocked",
            "board:board/drill_pools/plated",
            "",
        ),
    ]);
    for (name, expected) in [
        (
            "copper_xor_area_top",
            "blocked (null) copper_top /xor [diff_xor_layer_blocked gerber_arc_tiny_chord]",
        ),
        (
            "copper_xor_area_bottom",
            "blocked (null) copper_bottom /xor [measure_work_budget_exceeded]",
        ),
        (
            "drill_hits_unchanged",
            "blocked (null) drill pool /unchanged [diff_drill_pool_blocked]",
        ),
    ] {
        assert_eq!(error(name, &docs), expected);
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

/// 映射表的事实名与 unit 组成的词表（单元测试用）
fn test_vocab(defs: &[FactDef]) -> BTreeMap<String, ManifestFact> {
    defs.iter()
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

/// 解析 manifest.toml：[[boards]] 与 [[pairs]] 各自非空，id 匹配 [a-z0-9][a-z0-9-]* 且唯一，
/// path == boards/<id> 或 pairs/<id>，两者 id 不相交；[facts] 与 [pair_facts] 非空
fn parse_manifest(text: &str) -> Result<Manifest, Vec<String>> {
    let manifest: Manifest =
        toml::from_str(text).map_err(|e| vec![format!("manifest.toml: {e}")])?;
    let mut problems = Vec::new();
    if manifest.facts.is_empty() {
        problems.push("manifest.toml: [facts] is empty".to_owned());
    }
    if manifest.pair_facts.is_empty() {
        problems.push("manifest.toml: [pair_facts] is empty".to_owned());
    }
    problems.extend(entry_problems("boards", &manifest.boards));
    problems.extend(entry_problems("pairs", &manifest.pairs));
    for (index, pair) in manifest.pairs.iter().enumerate() {
        if manifest.boards.iter().any(|board| board.id == pair.id) {
            problems.push(format!(
                "manifest.toml: pairs[{index}]: id {:?} is also a board id",
                pair.id
            ));
        }
    }
    if problems.is_empty() {
        Ok(manifest)
    } else {
        Err(problems)
    }
}

/// [[<kind>]] 各项自身的问题；目录名与 kind 相同
fn entry_problems(kind: &str, entries: &[ManifestEntry]) -> Vec<String> {
    let mut problems = Vec::new();
    if entries.is_empty() {
        problems.push(format!("manifest.toml: no [[{kind}]] entry"));
    }
    let mut seen = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let id = &entry.id;
        if !is_slug(id) {
            problems.push(format!(
                "manifest.toml: {kind}[{index}]: id {id:?} must match [a-z0-9][a-z0-9-]*"
            ));
        }
        if let Some(first) = seen.insert(id.as_str(), index) {
            problems.push(format!(
                "manifest.toml: {kind}[{index}]: duplicate id {id:?} (first at {kind}[{first}])"
            ));
        }
        let expected = format!("{kind}/{id}");
        if entry.path != expected {
            problems.push(format!(
                "manifest.toml: {kind}[{index}]: path {:?} != {expected:?}",
                entry.path
            ));
        }
    }
    problems
}

/// manifest [facts] 与 FACTS、[pair_facts] 与 PAIR_FACTS 分别双向一致、unit 相同；返回全部不一致
fn check_mappings(manifest: &Manifest) -> Vec<String> {
    let mut problems = check_mapping(&manifest.facts, "[facts]", &FACTS, "FACTS");
    problems.extend(check_mapping(
        &manifest.pair_facts,
        "[pair_facts]",
        &PAIR_FACTS,
        "PAIR_FACTS",
    ));
    problems
}

/// 一节词表（manifest 的 section）与一张映射表（defs，名为 table）的全部不一致
fn check_mapping(
    vocab: &BTreeMap<String, ManifestFact>,
    section: &str,
    defs: &[FactDef],
    table: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, fact) in vocab {
        let Some(def) = fact_def(defs, name) else {
            problems.push(format!(
                "fact {name:?} is in manifest {section} but not in {table} (unmapped)"
            ));
            continue;
        };
        if parse_unit(&fact.unit) != Some(def.unit) {
            problems.push(format!(
                "fact {name:?}: manifest unit {:?} != {table} unit {:?}",
                fact.unit,
                def.unit.name()
            ));
        }
    }
    for def in defs {
        if !vocab.contains_key(def.name) {
            problems.push(format!(
                "fact {:?} is in {table} but not in manifest {section} (stale)",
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
    let facts = truth_facts(&truth.facts, vocab, "[facts]", &mut problems);
    if problems.is_empty() {
        Ok(facts)
    } else {
        Err(problems)
    }
}

/// 解析并校验 pairs/<pair>/truth.toml（schema 1）；收集全部问题后一次返回
fn parse_pair_truth(
    text: &str,
    pair: &str,
    vocab: &BTreeMap<String, ManifestFact>,
) -> Result<Vec<Fact>, Vec<String>> {
    let truth: PairTruth = toml::from_str(text).map_err(|e| vec![e.to_string()])?;
    let mut problems = Vec::new();
    if truth.schema_version != 1 {
        problems.push(format!(
            "schema_version is {}, expected 1",
            truth.schema_version
        ));
    }
    if truth.pair != pair {
        problems.push(format!("pair {:?} != directory id {pair:?}", truth.pair));
    }
    let facts = truth_facts(&truth.facts, vocab, "[pair_facts]", &mut problems);
    if problems.is_empty() {
        Ok(facts)
    } else {
        Err(problems)
    }
}

/// 校验 truth.toml 的 [[facts]]；section 为词表 vocab 在 manifest 中的节，问题追加到 problems
fn truth_facts(
    truth: &[TruthFact],
    vocab: &BTreeMap<String, ManifestFact>,
    section: &str,
    problems: &mut Vec<String>,
) -> Vec<Fact> {
    if truth.is_empty() {
        problems.push("facts: at least one fact is required".to_owned());
    }
    let mut facts = Vec::new();
    let mut seen = BTreeMap::new();
    for (index, fact) in truth.iter().enumerate() {
        let at = format!("facts[{index}] ({})", fact.name);
        let before = problems.len();
        if !is_fact_name(&fact.name) {
            problems.push(format!("{at}: name must match [a-z0-9_]+"));
        } else if !vocab.contains_key(&fact.name) {
            problems.push(format!("{at}: name is not in manifest {section}"));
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
        let abs = tolerance(&at, "abs_tol", fact.abs_tol.as_ref(), problems);
        let rel = tolerance(&at, "rel_tol", fact.rel_tol.as_ref(), problems);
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
    facts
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
    zip_sha("board_zip_sha256", meta.board_zip_sha256)
}

/// 读版本对 meta.toml 的 [old].zip_sha256 与 [new].zip_sha256
fn parse_pair_meta_shas(text: &str) -> Result<[String; 2], String> {
    let meta: PairMeta = toml::from_str(text).map_err(|e| format!("meta.toml: {e}"))?;
    Ok([
        zip_sha("[old].zip_sha256", meta.old.zip_sha256)?,
        zip_sha("[new].zip_sha256", meta.new.zip_sha256)?,
    ])
}

fn zip_sha(key: &str, sha: String) -> Result<String, String> {
    if is_lower_hex(&sha, 64) {
        Ok(sha)
    } else {
        Err(format!(
            "meta.toml: {key} {sha:?} is not 64 lowercase hex digits"
        ))
    }
}

fn fact_def<'a>(defs: &'a [FactDef], name: &str) -> Option<&'a FactDef> {
    defs.iter().find(|def| def.name == name)
}

/// 按 FactDef 从命令输出中取事实值；值为 null（Blocked）时附上阻断它的诊断 code。调用前须确认 def.docs
/// 都在 docs 中
fn extract(def: &FactDef, docs: &Docs) -> Result<Known, FactError> {
    extract_value(def, docs).map_err(|e| with_codes(e, null_codes(def, docs)))
}

/// 先查前置守卫，再取值
fn extract_value(def: &FactDef, docs: &Docs) -> Result<Known, FactError> {
    let doc = &docs[def.docs[0]];
    check_guard(&def.guard, doc, "")?;
    let exact = |value: Value| Known {
        value,
        uncertain: false,
    };
    match def.extract {
        Extract::Pointer(pointer) => Ok(exact(present(doc, "", pointer)?.clone())),
        Extract::Len(pointer) => Ok(exact(Value::from(array(doc, pointer)?.len()))),
        Extract::Copper { layer, metric } => copper_metric(docs, layer, metric),
        Extract::AnnularRing => annular_ring(&docs["measure"]),
        Extract::DrillHits(kind) => Ok(exact(Value::from(drill_hits(docs, kind)?))),
        Extract::XorArea(role) => xor_area(&docs["diff"], role),
        Extract::OutlineDelta(extent) => Ok(exact(Value::from(outline_delta(docs, extent)?))),
    }
}

/// at 是消息中指针前的位置说明
fn check_guard(guard: &Guard, doc: &Value, at: &str) -> Result<(), FactError> {
    let (pointer, want) = match *guard {
        Guard::None => return Ok(()),
        Guard::Bool(pointer, want) => (pointer, Value::from(want)),
        Guard::Int(pointer, want) => (pointer, Value::from(want)),
        Guard::Str(pointer, want) => (pointer, Value::from(want)),
    };
    match doc.pointer(pointer) {
        None => Err(FactError::Guard(format!("{at}{pointer} missing"))),
        Some(actual) if *actual == want => Ok(()),
        Some(actual) => Err(FactError::Guard(format!(
            "{at}{pointer} is {actual}, expected {want}"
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

fn int(doc: &Value, at: &str, pointer: &str) -> Result<i64, FactError> {
    let value = present(doc, at, pointer)?;
    value
        .as_i64()
        .ok_or_else(|| FactError::Type(format!("{at}{pointer} is {value}, expected an integer")))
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

/// 一个铜层在 inspect 的 layers 中的 path。Top / Bottom 只看 role（2 层板 copper_bottom 的 copper_index
/// 可以为 null）
fn copper_path(docs: &Docs, layer: CopperLayer) -> Result<&Value, FactError> {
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
    present(inspected, "inspect layer ", "/path")
}

/// 一个铜层的测量值。measure 的层按 path 排序且没有 copper_index，所以先在 inspect 的 layers 中定层
fn copper_metric(docs: &Docs, layer: CopperLayer, metric: Metric) -> Result<Known, FactError> {
    let path = copper_path(docs, layer)?;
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

/// affected_outputs 的一项是否匹配 output：按 `/` 分段，段数相同，每段相等或该项的段为 `*`
fn output_matches(pattern: &str, output: &str) -> bool {
    pattern.split('/').count() == output.split('/').count()
        && pattern
            .split('/')
            .zip(output.split('/'))
            .all(|(p, o)| p == "*" || p == o)
}

/// 诊断消息以 `see <id>, <id>` 引用的诊断的 code；id 形如 `<code>@<path>:<byte>`
fn referenced_codes(message: &str) -> Vec<String> {
    message
        .match_indices('@')
        .filter_map(|(at, _)| {
            let head = &message[..at];
            let before = head.trim_end_matches(|c: char| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
            });
            let code = &head[before.len()..];
            (!code.is_empty() && (before.ends_with("see ") || before.ends_with(", ")))
                .then(|| code.to_owned())
        })
        .collect()
}

/// 阻断 outputs 中任一输出的诊断的 code，加上这些诊断消息引用的 code。不看 severity：
/// affected_outputs 非空就是产品判 blocked 的规则
fn related_codes(doc: &Value, outputs: &[String]) -> BTreeSet<String> {
    let mut codes = BTreeSet::new();
    for diag in doc["diagnostics"].as_array().into_iter().flatten() {
        let blocks = diag["affected_outputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|pattern| outputs.iter().any(|output| output_matches(pattern, output)));
        if blocks {
            codes.insert(diag["code"].as_str().unwrap_or("?").to_owned());
            codes.extend(referenced_codes(diag["message"].as_str().unwrap_or("")));
        }
    }
    codes
}

/// 只给 Blocked 附 ` [<code> <code>]`（升序）；其他种类与没有 code 时原样返回
fn with_codes(error: FactError, codes: BTreeSet<String>) -> FactError {
    match error {
        FactError::Blocked(detail) if !codes.is_empty() => {
            let codes = codes.into_iter().collect::<Vec<_>>().join(" ");
            FactError::Blocked(format!("{detail} [{codes}]"))
        }
        other => other,
    }
}

/// inspect 中该 role（null 为 role 未定）的各层的输出名 `layer:<path>/<field>`
fn layer_outputs(inspect: &Value, role: Value, fields: &[&str]) -> Vec<String> {
    inspect["data"]["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|layer| layer["role"] == role)
        .filter_map(|layer| layer["path"].as_str())
        .flat_map(|path| {
            fields
                .iter()
                .map(move |field| format!("layer:{path}/{field}"))
        })
        .collect()
}

/// 事实的值为 null 时阻断它的诊断 code：在取值的文档里，按产品登记 affected_outputs 的输出名查找
fn null_codes(def: &FactDef, docs: &Docs) -> BTreeSet<String> {
    let doc = &docs[def.docs[0]];
    match def.extract {
        Extract::Pointer(pointer) => {
            let field = pointer.strip_prefix("/data/board/").unwrap_or(pointer);
            let mut outputs = vec![format!("board:board/{field}")];
            if field == "copper_layer_count" {
                // 有层的 role 未定时铜层数也是 null，诊断只登记在该层的 role 上
                outputs.extend(layer_outputs(doc, Value::Null, &["role"]));
            }
            related_codes(doc, &outputs)
        }
        // /data/files 不会为 null
        Extract::Len(_) => BTreeSet::new(),
        Extract::Copper { layer, metric } => {
            let path = copper_path(docs, layer)
                .ok()
                .and_then(Value::as_str)
                .unwrap_or_default();
            let field = match metric {
                Metric::Area => "copper_area",
                Metric::Spacing => "min_spacing",
                Metric::Width => "min_width",
            };
            let outputs = [field, "geometry"].map(|field| format!("layer:{path}/{field}"));
            related_codes(&docs["measure"], &outputs)
        }
        Extract::AnnularRing => {
            let outputs = ["", "/plated", "/unknown_plating"]
                .map(|class| format!("board:board/annular_ring{class}"));
            related_codes(doc, &outputs)
        }
        Extract::DrillHits(_) => {
            let pools = doc["data"]["drill_pools"].as_array().into_iter().flatten();
            let outputs: Vec<String> = pools
                .filter_map(|pool| pool["plating"].as_str())
                .map(|plating| format!("board:board/drill_pools/{plating}"))
                .collect();
            related_codes(doc, &outputs)
        }
        // pair.new 与 diff 的 affected_outputs 都带 `new:` 前缀
        Extract::XorArea(role) => {
            let pairs = doc["data"]["layer_pairs"].as_array().into_iter().flatten();
            let outputs: Vec<String> = pairs
                .filter(|pair| pair["key"]["role"] == role)
                .filter_map(|pair| pair["new"].as_str())
                .map(|path| format!("layer:{path}/xor"))
                .collect();
            related_codes(doc, &outputs)
        }
        // 唯一 Profile 层的几何或图元被阻断时板框也是 null，诊断只登记在该层自己的输出上
        Extract::OutlineDelta(_) => VERSIONS
            .iter()
            .map(|(_, label)| &docs[label])
            .filter(|doc| doc["data"]["board"]["outline"].is_null())
            .flat_map(|doc| {
                let mut outputs =
                    layer_outputs(doc, Value::from("profile"), &["geometry", "items"]);
                outputs.push("board:board/outline".to_owned());
                related_codes(doc, &outputs)
            })
            .collect(),
    }
}

/// 版本对的钻孔数。unchanged 取各钻孔池之和；removed / added 为旧版 / 新版未配对的孔。三者都要求两版的
/// 计数可信且与 inspect 的圆孔总数一致（见 unmatched_hits）
fn drill_hits(docs: &Docs, kind: DrillHits) -> Result<i64, FactError> {
    let removed = unmatched_hits(docs, "/old_layers", "inspect-old")?;
    let added = unmatched_hits(docs, "/new_layers", "inspect-new")?;
    match kind {
        DrillHits::Unchanged => array(&docs["diff"], "/data/drill_pools")?
            .iter()
            .map(|pool| int(pool, "drill pool ", "/unchanged"))
            .sum(),
        DrillHits::Removed => Ok(removed),
        DrillHits::Added => Ok(added),
    }
}

/// 一版中未配对的孔数：钻孔池列出的该版各层在 layer_rows 中的 Σ(total − unchanged)。前置条件：该版
/// inspect 的计数可信、没有槽孔，各层没有 blocked，且 Σtotal 等于 inspect 的 total_hits
fn unmatched_hits(docs: &Docs, layers: &str, label: &str) -> Result<i64, FactError> {
    let inspect = &docs[label];
    let at = format!("{label} ");
    check_guard(
        &Guard::Bool("/data/board/holes/counts_trusted", true),
        inspect,
        &at,
    )?;
    check_guard(
        &Guard::Int("/data/board/holes/total_slots", 0),
        inspect,
        &at,
    )?;
    let mut paths = Vec::new();
    for pool in array(&docs["diff"], "/data/drill_pools")? {
        for path in array(pool, layers)? {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    let rows = array(&docs["diff"], "/data/layer_rows")?;
    let mut total = 0;
    let mut unmatched = 0;
    for path in paths {
        let row = only(rows, &format!("diff layer row with path {path}"), |row| {
            row["path"] == *path
        })?;
        let at = format!("diff layer row {path} ");
        check_guard(&Guard::Int("/blocked", 0), row, &at)?;
        let hits = int(row, &at, "/total")?;
        total += hits;
        unmatched += hits - int(row, &at, "/unchanged")?;
    }
    check_guard(
        &Guard::Int("/data/board/holes/total_hits", total),
        inspect,
        &at,
    )?;
    Ok(unmatched)
}

/// 该 role 唯一一对已配对铜层的 XOR 面积
fn xor_area(diff: &Value, role: &str) -> Result<Known, FactError> {
    let pairs = array(diff, "/data/layer_pairs")?;
    let pair = only(pairs, &format!("paired layer with role {role}"), |pair| {
        pair["key"]["role"] == role && pair["status"] == "paired"
    })?;
    measured_area(pair, &format!("{role} "), "/xor")
}

/// 板框尺寸差 new − old；两版的板框都必须来自 Profile 层
fn outline_delta(docs: &Docs, extent: &str) -> Result<i64, FactError> {
    let blocked: Vec<&str> = VERSIONS
        .iter()
        .filter(|(_, label)| docs[label].pointer("/data/board/outline") == Some(&Value::Null))
        .map(|(version, _)| *version)
        .collect();
    if !blocked.is_empty() {
        return Err(FactError::Blocked(format!(
            "{}: /data/board/outline",
            blocked.join(" and ")
        )));
    }
    let size = |(version, label): (&str, &str)| {
        let at = format!("{version}: ");
        let doc = &docs[label];
        check_guard(
            &Guard::Str("/data/board/outline/source", "profile_layer"),
            doc,
            &at,
        )?;
        int(doc, &at, &format!("/data/board/outline{extent}"))
    };
    let [old, new] = VERSIONS;
    let old = size(old)?;
    Ok(size(new)? - old)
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

/// 解析 known-defects.tsv：只用 LF；表头固定；每行 5 个非空 TAB 字段；check 为 fact:<name> 或
/// WAIVABLE_L1 之一；issue 为 ISS-YYYYMMDD-NNN；observed 首尾无空白、中间只有单个空格（与 one_line 的
/// 输出一致，否则永远不会相等）；(board, check) 不重复。消息以 `known-defects.tsv:<物理行号>:` 开头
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
        let &[board, check, issue, reason, observed] = fields.as_slice() else {
            return Err(format!(
                "{at}: expected 5 tab-separated fields, found {}",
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
        if one_line(observed) != observed {
            return Err(format!(
                "{at}: observed {observed:?} must be trimmed with single spaces"
            ));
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
            observed: observed.to_owned(),
        });
    }
    Ok(defects)
}

/// 登记的板（或版本对）或事实已不在语料中的行；truths 含 boards 与 pairs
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

/// observed 为本次失败的指纹，registered 为登记的指纹；没有即 None
fn classify(observed: Option<&str>, registered: Option<&str>) -> Outcome {
    match (observed, registered) {
        (None, None) => Outcome::Pass,
        (None, Some(_)) => Outcome::XPass,
        (Some(now), Some(was)) if now == was => Outcome::XFail,
        (Some(_), _) => Outcome::Fail,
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
    let mut judge = Judge::new(&board.id, registry, blocking);
    let mut docs = Docs::new();
    for cmd in Cmd::BOARD {
        let (failures, doc) = run_l1(&board.id, cmd.name(), cmd, &[&board.zip]);
        judge.l1_command(cmd, &failures);
        docs.extend(doc.map(|doc| (cmd.name(), doc)));
    }
    judge.facts(&board.facts, &FACTS, &docs);
    judge.finish()
}

/// 一组版本对的 L1（diff 与两版 inspect 各 REPEAT 次）与 L2；输出同 check_board
fn check_pair(
    pair: &Pair,
    registry: &BTreeMap<(&str, &str), &Defect>,
    blocking: &mut Vec<String>,
) -> Tally {
    let mut judge = Judge::new(&pair.id, registry, blocking);
    let mut docs = Docs::new();
    let (failures, doc) = run_l1(&pair.id, "diff", Cmd::Diff, &[&pair.old, &pair.new]);
    judge.l1_command(Cmd::Diff, &failures);
    docs.extend(doc.map(|doc| ("diff", doc)));
    let (old, doc) = run_l1(&pair.id, "inspect-old", Cmd::Inspect, &[&pair.old]);
    docs.extend(doc.map(|doc| ("inspect-old", doc)));
    let (new, doc) = run_l1(&pair.id, "inspect-new", Cmd::Inspect, &[&pair.new]);
    docs.extend(doc.map(|doc| ("inspect-new", doc)));
    judge.l1_command(Cmd::Inspect, &merge_versions(old, new));
    judge.facts(&pair.facts, &PAIR_FACTS, &docs);
    judge.finish()
}

/// 一条命令运行 REPEAT 次（超时即停）并判 L1；label 为 CORPUS-METRIC 的命令名。只有没有不可豁免的失败时
/// 才返回输出，供 L2 使用
fn run_l1(id: &str, label: &str, cmd: Cmd, zips: &[&Path]) -> (Vec<Failure>, Option<Value>) {
    let mut reps = Vec::with_capacity(REPEAT);
    for threads in RAYON_THREADS {
        let rep = run_rep(cmd, zips, threads);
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
    println!("CORPUS-METRIC {id} {label} status={status} wall_ms={wall}");
    let doc = doc.filter(|_| waivable_only(&failures));
    (failures, doc)
}

fn waivable_only(failures: &[Failure]) -> bool {
    failures.iter().all(|failure| failure.waivable)
}

/// 两版 inspect 的失败按 check 合并，每个 check 只留一项；detail 只列失败的版本
fn merge_versions(old: Vec<Failure>, new: Vec<Failure>) -> Vec<Failure> {
    let mut merged: Vec<Failure> = Vec::new();
    for (version, failures) in [("old", old), ("new", new)] {
        for failure in failures {
            let detail = format!("{version}: {}", failure.detail);
            match merged.iter_mut().find(|seen| seen.check == failure.check) {
                Some(seen) => seen.detail.push_str(&format!("; {detail}")),
                None => merged.push(Failure { detail, ..failure }),
            }
        }
    }
    merged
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

/// 一块板或一组版本对上各检查的分类、输出与计数
struct Judge<'a> {
    board: &'a str,
    registry: &'a BTreeMap<(&'a str, &'a str), &'a Defect>,
    evaluated: BTreeSet<String>,
    blocking: &'a mut Vec<String>,
    tally: Tally,
}

impl<'a> Judge<'a> {
    fn new(
        board: &'a str,
        registry: &'a BTreeMap<(&'a str, &'a str), &'a Defect>,
        blocking: &'a mut Vec<String>,
    ) -> Self {
        Judge {
            board,
            registry,
            evaluated: BTreeSet::new(),
            blocking,
            tally: Tally::default(),
        }
    }

    /// 一条命令的全部 L1 失败。只有没有不可豁免的失败时，未失败的可登记检查才算通过（可能是 xpass）
    fn l1_command(&mut self, cmd: Cmd, failures: &[Failure]) {
        for failure in failures {
            if failure.waivable {
                self.l1(&failure.check, Some(Failed::same(&failure.detail)));
            } else {
                // 不可登记，所以行末不带指纹
                self.fail(&failure.check, &failure.detail);
                self.tally.l1_failed = true;
            }
        }
        if !waivable_only(failures) {
            return;
        }
        let prefix = format!("l1:{}:", cmd.name());
        for check in WAIVABLE_L1
            .iter()
            .filter(|check| check.starts_with(&prefix))
        {
            if !failures.iter().any(|failure| failure.check == *check) {
                self.l1(check, None);
            }
        }
    }

    /// L2：按映射表 defs 逐条取值、判定并输出 CORPUS-FACT 行
    fn facts(&mut self, facts: &[Fact], defs: &[FactDef], docs: &Docs) {
        for fact in facts {
            let def = fact_def(defs, &fact.name).expect("L0 checked the fact mapping");
            if let Some(label) = def.docs.iter().find(|label| !docs.contains_key(*label)) {
                // 命令输出因不可豁免的 L1 失败不可用：即使登记也不算 xfail
                println!("{}", fact_line(self.board, fact, None, &Outcome::Fail));
                let check = format!("fact:{}", fact.name);
                self.fail(&check, &format!("{label}_unavailable"));
                self.evaluated.insert(check);
                continue;
            }
            let actual = extract(def, docs);
            let outcome = self.fact(fact, &actual);
            println!(
                "{}",
                fact_line(self.board, fact, actual.as_ref().ok(), &outcome)
            );
            if outcome == Outcome::Pass {
                self.tally.facts_pass += 1;
            }
        }
    }

    /// 登记了却未判定（命令输出不可用）的行也判失败；返回汇总
    fn finish(mut self) -> Tally {
        let unevaluated: Vec<(&str, usize)> = self
            .registry
            .iter()
            .filter(|((board, check), _)| *board == self.board && !self.evaluated.contains(*check))
            .map(|((_, check), defect)| (*check, defect.line))
            .collect();
        for (check, line) in unevaluated {
            self.fail(
                check,
                &format!("unevaluated: known-defects.tsv:{line} could not be checked"),
            );
            if check.starts_with("l1:") {
                self.tally.l1_failed = true;
            }
        }
        self.tally
    }

    /// L1 检查；Fail / XPass 时该板 l1=fail
    fn l1(&mut self, check: &str, failed: Option<Failed>) {
        let outcome = self.report(check, failed);
        if matches!(outcome, Outcome::Fail | Outcome::XPass) {
            self.tally.l1_failed = true;
        }
    }

    /// 一条事实：取不到值（FactError）或取到值但与真值不符即失败，两者都按指纹判定是否为 xfail
    fn fact(&mut self, fact: &Fact, actual: &Result<Known, FactError>) -> Outcome {
        let failed = match actual {
            Err(e) => Some(Failed::same(&e.to_string())),
            Ok(known) => compare(fact, &known.value).err().map(|detail| Failed {
                detail,
                observed: one_line(&format!("value={}", known.value)),
            }),
        };
        self.report(&format!("fact:{}", fact.name), failed)
    }

    /// 按 known-defects 分类一项已判定的检查并输出 FAIL / XFAIL / XPASS 行；FAIL 行末为本次的指纹
    fn report(&mut self, check: &str, failed: Option<Failed>) -> Outcome {
        self.evaluated.insert(check.to_owned());
        let defect = self.registry.get(&(self.board, check)).copied();
        let outcome = classify(
            failed.as_ref().map(|failed| failed.observed.as_str()),
            defect.map(|defect| defect.observed.as_str()),
        );
        match (&outcome, failed, defect) {
            (Outcome::Fail, Some(Failed { detail, observed }), defect) => {
                let registered = defect.map_or_else(String::new, |defect| {
                    format!(
                        "; registered as {} with observed {} (known-defects.tsv:{})",
                        defect.issue, defect.observed, defect.line
                    )
                });
                self.fail(
                    check,
                    &format!("{detail}{registered} | observed: {observed}"),
                );
            }
            (Outcome::XFail, Some(failed), Some(defect)) => {
                println!(
                    "CORPUS-XFAIL {} {check} {} {} | actual: {}",
                    self.board,
                    defect.issue,
                    defect.reason,
                    one_line(&failed.detail)
                );
                self.tally.xfail += 1;
            }
            (Outcome::XPass, _, Some(defect)) => {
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

/// L0：pin、缓存 .git/HEAD 与工作树干净、manifest 与两张映射表、truth、zip sha256、known-defects。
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
    let mut problems = prefixed("L0 manifest.toml: ", check_mappings(&manifest));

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
        match expected {
            Err(errors) => problems.extend(errors),
            Ok(sha) => problems.extend(zip_problem(
                &zip,
                &format!("{id}/board.zip"),
                "board_zip_sha256",
                &sha,
            )),
        }
        truths.insert(id.clone(), facts.clone());
        boards.push(Board {
            id: id.clone(),
            zip,
            facts,
        });
    }

    let mut pairs = Vec::new();
    for entry in &manifest.pairs {
        let id = &entry.id;
        let dir = cache.join(&entry.path);
        let truth = read(&dir.join("truth.toml"), &format!("{id}/truth.toml")).and_then(|text| {
            parse_pair_truth(&text, id, &manifest.pair_facts)
                .map_err(|errors| prefixed(&format!("L0 {id}/truth.toml: "), errors))
        });
        let facts = truth.unwrap_or_else(|errors| {
            problems.extend(errors);
            Vec::new()
        });
        let (old, new) = (dir.join("old.zip"), dir.join("new.zip"));
        let expected = read(&dir.join("meta.toml"), &format!("{id}/meta.toml"))
            .and_then(|text| parse_pair_meta_shas(&text).map_err(|e| vec![format!("L0 {id}/{e}")]));
        match expected {
            Err(errors) => problems.extend(errors),
            Ok([old_sha, new_sha]) => {
                for (zip, name, key, sha) in [
                    (&old, "old.zip", "[old].zip_sha256", old_sha),
                    (&new, "new.zip", "[new].zip_sha256", new_sha),
                ] {
                    problems.extend(zip_problem(zip, &format!("{id}/{name}"), key, &sha));
                }
            }
        }
        truths.insert(id.clone(), facts.clone());
        pairs.push(Pair {
            id: id.clone(),
            old,
            new,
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
            pairs,
            defects,
        })
    } else {
        Err(problems)
    }
}

/// zip 读不到，或 SHA-256 与 meta.toml 的 key 不符时的 L0 问题
fn zip_problem(zip: &Path, label: &str, key: &str, expected: &str) -> Option<String> {
    let bytes = match fs::read(zip) {
        Ok(bytes) => bytes,
        Err(e) => return Some(format!("L0 {label}: {e}")),
    };
    let actual = format!("{:x}", Sha256::digest(&bytes));
    (actual != expected)
        .then(|| format!("L0 {label}: sha256 {actual} != meta.toml {key} {expected}"))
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
fn run_rep(cmd: Cmd, zips: &[&Path], threads: &str) -> Rep {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let stdout_path = tmp.path().join("copperlens.stdout");
    let stderr_path = tmp.path().join("copperlens.stderr");
    let create = |path: &Path| {
        File::create(path).unwrap_or_else(|e| panic!("create {}: {e}", path.display()))
    };
    let mut command = Command::new(BIN);
    command
        .args(cmd.argv(zips))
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
/// data.board.copper_layer_count 为 ≥ 1 的整数。status 失败的消息附上阻断诊断的 code，使已登记的 blocked
/// 换了原因时指纹随之变化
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
        let mut detail = format!("status is {}", status.unwrap_or(&Value::Null));
        let codes = blocking_codes(doc);
        if !codes.is_empty() {
            let codes = codes.into_iter().collect::<Vec<_>>().join(" ");
            detail.push_str(&format!(" [{codes}]"));
        }
        fail("blocked", detail);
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

/// diagnostics 中 severity 不为 warning / info 的 code，去重升序；只列 code，同一 code 新增的位置不体现
fn blocking_codes(doc: &Value) -> BTreeSet<&str> {
    doc.get("diagnostics")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|diag| !matches!(diag["severity"].as_str(), Some("warning" | "info")))
        .map(|diag| diag["code"].as_str().unwrap_or("?"))
        .collect()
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

/// 压成单行，供 CORPUS-FAIL / XFAIL 输出与 observed 指纹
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
