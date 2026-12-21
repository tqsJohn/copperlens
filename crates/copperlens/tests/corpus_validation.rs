//! copperlens-corpus 外部语料 L0 / L1 / L2 验证：只在 `--features corpus-validation` 下构建（Cargo.toml 的
//! required-features），由 CI 的 corpus 作业阻断运行。
//!
//! 语料按 fixtures/external/copperlens-corpus/pin.tsv（唯一 pin 来源）由 scripts/fixtures/fetch-corpus.sh
//! 浅取到 fixtures/external/.cache/_copperlens-corpus/<commit>/（gitignored，板文件永不入库）。
//!
//! - L0：缓存 .git/HEAD 等于 pin；manifest.toml 的 [facts] 与本文件的 FACTS 映射表双向一致且 unit 相同
//!   （未映射即硬失败）；truth.toml 按 schema 2 严格解析（serde deny_unknown_fields）；board.zip 的
//!   SHA-256 等于 meta.toml 的 board_zip_sha256；known-defects.tsv 合法且不陈旧。L0 失败不可豁免。
//! - L1：每块板 inspect / measure / audit / render 各运行 3 次（RAYON_NUM_THREADS 1 / 4 / 16），要求退出码
//!   0、stdout 为 `ok: true` 的 JSON 且逐字节一致；render 的 PNG 3 次一致且等于 data.sha256；inspect 的
//!   status 为 ok、files 非空且无未识别文件、copper_layer_count ≥ 1。measure / audit / render 的 status
//!   与耗时只作度量。
//! - L2：truth 事实取自 inspect 第 1 次输出；无容差时整数精确相等，有容差时
//!   `|actual - expect| <= max(abs_tol, rel_tol * |expect|)`。
//! - known-defects：只能登记 `fact:<name>` 与 WAIVABLE_L1；登记项失败为 xfail（不失败），登记项通过为
//!   xpass（失败，须删除该行），登记的板或事实已不在语料中时失败。
//!
//! 运行：`cargo test --release -p copperlens --features corpus-validation --test corpus_validation --locked -- --nocapture`

use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cmd {
    Inspect,
    Measure,
    Audit,
    Render,
}

impl Cmd {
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
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Unit::Count => "count",
            Unit::Nm => "nm",
        }
    }
}

fn parse_unit(s: &str) -> Option<Unit> {
    match s {
        "count" => Some(Unit::Count),
        "nm" => Some(Unit::Nm),
        _ => None,
    }
}

/// 从命令 JSON 中取事实值的方式（JSON Pointer）
enum Extract {
    /// 指针处的值本身
    Pointer(&'static str),
    /// 指针处数组的长度
    Len(&'static str),
}

/// 取值前必须满足的前置条件；不满足时事实判失败，不比较数值
enum Guard {
    None,
    Bool(&'static str, bool),
    Str(&'static str, &'static str),
}

/// 一个 corpus 事实名到 copperlens 命令输出的映射
struct FactDef {
    name: &'static str,
    command: Cmd,
    unit: Unit,
    extract: Extract,
    guard: Guard,
}

/// corpus manifest [facts] 的全部事实名（双向一致，未映射即 L0 硬失败）
const FACTS: [FactDef; 7] = [
    FactDef {
        name: "copper_layer_count",
        command: Cmd::Inspect,
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/copper_layer_count"),
        guard: Guard::None,
    },
    FactDef {
        name: "file_count",
        command: Cmd::Inspect,
        unit: Unit::Count,
        extract: Extract::Len("/data/files"),
        guard: Guard::None,
    },
    FactDef {
        name: "total_hits",
        command: Cmd::Inspect,
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/holes/total_hits"),
        guard: Guard::Bool("/data/board/holes/counts_trusted", true),
    },
    FactDef {
        name: "total_slots",
        command: Cmd::Inspect,
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/holes/total_slots"),
        guard: Guard::Bool("/data/board/holes/counts_trusted", true),
    },
    FactDef {
        name: "job_layer_number",
        command: Cmd::Inspect,
        unit: Unit::Count,
        extract: Extract::Pointer("/data/board/job/layer_number"),
        guard: Guard::None,
    },
    FactDef {
        name: "outline_width",
        command: Cmd::Inspect,
        unit: Unit::Nm,
        extract: Extract::Pointer("/data/board/outline/width_nm"),
        guard: Guard::Str("/data/board/outline/source", "profile_layer"),
    },
    FactDef {
        name: "outline_height",
        command: Cmd::Inspect,
        unit: Unit::Nm,
        extract: Extract::Pointer("/data/board/outline/height_nm"),
        guard: Guard::Str("/data/board/outline/source", "profile_layer"),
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
    Type(String),
    Guard(String),
}

impl fmt::Display for FactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FactError::Missing(pointer) => write!(f, "missing {pointer}"),
            FactError::Blocked(pointer) => write!(f, "blocked (null) {pointer}"),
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
    ];
    assert_eq!(check_mapping(&manifest(&all).facts), Vec::<String>::new());

    let stale = check_mapping(&manifest(&all[..6]).facts);
    assert!(
        stale.len() == 1 && stale[0].contains("outline_height") && stale[0].contains("(stale)"),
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

    assert_eq!(FACTS.len(), 7);
    let mut names: Vec<&str> = FACTS.iter().map(|def| def.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), FACTS.len(), "FACTS names must be unique");
    assert!(FACTS.iter().all(|def| def.command == Cmd::Inspect));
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

#[test]
fn fact_extraction_reports_missing_blocked_type_and_guard() {
    let doc = || {
        serde_json::json!({
            "ok": true,
            "data": {
                "files": [{"path": "a.gbr"}, {"path": "b.gbr"}, {"path": "c.drl"}],
                "board": {
                    "copper_layer_count": 2,
                    "outline": {"source": "profile_layer", "width_nm": 1000, "height_nm": 2000},
                    "job": {"layer_number": 2},
                    "holes": {"total_hits": 10, "total_slots": 1, "counts_trusted": true}
                }
            }
        })
    };
    let get = |name: &str, doc: &Value| extract(fact_def(name).expect("mapped fact"), doc);
    let good = doc();
    for def in &FACTS {
        assert!(extract(def, &good).is_ok(), "{}", def.name);
    }
    assert_eq!(get("file_count", &good).ok(), Some(Value::from(3)));
    assert_eq!(get("outline_height", &good).ok(), Some(Value::from(2000)));

    let mut blocked = doc();
    blocked["data"]["board"]["copper_layer_count"] = Value::Null;
    let mut missing = doc();
    missing["data"]["board"]
        .as_object_mut()
        .expect("board object")
        .remove("job");
    let mut not_array = doc();
    not_array["data"]["files"] = serde_json::json!({"path": "a.gbr"});
    let mut gbrjob = doc();
    gbrjob["data"]["board"]["outline"]["source"] = Value::from("gbrjob");
    let mut untrusted = doc();
    untrusted["data"]["board"]["holes"]["counts_trusted"] = Value::Bool(false);

    let error = |name: &str, doc: &Value| get(name, doc).expect_err("extraction must fail");
    assert!(matches!(
        error("copper_layer_count", &blocked),
        FactError::Blocked(_)
    ));
    assert!(matches!(
        error("job_layer_number", &missing),
        FactError::Missing(_)
    ));
    assert!(matches!(
        error("file_count", &not_array),
        FactError::Type(_)
    ));
    assert!(matches!(
        error("outline_width", &gbrjob),
        FactError::Guard(_)
    ));
    assert!(matches!(
        error("total_hits", &untrusted),
        FactError::Guard(_)
    ));
    assert!(matches!(
        error("total_slots", &untrusted),
        FactError::Guard(_)
    ));

    for (err, prefix) in [
        (error("job_layer_number", &missing), "missing "),
        (error("copper_layer_count", &blocked), "blocked (null) "),
        (error("file_count", &not_array), "type "),
        (error("outline_width", &gbrjob), "guard "),
    ] {
        let text = err.to_string();
        assert!(
            text.starts_with(prefix),
            "{text:?} must start with {prefix:?}"
        );
    }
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
        "kicad-a\tfact:outline_width\tISS-20261221-026\toutline off by 1 mm",
        "kicad-a\tl1:inspect:blocked\tISS-20261221-027\tinspect blocked",
    ]))
    .expect("valid known-defects");
    assert_eq!(valid.len(), 2);
    let first = &valid[0];
    assert_eq!(first.line, 2);
    assert_eq!(first.board, "kicad-a");
    assert_eq!(first.check, "fact:outline_width");
    assert_eq!(first.issue, "ISS-20261221-026");
    assert_eq!(first.reason, "outline off by 1 mm");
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

/// 7 个事实名与 unit 的词表（单元测试用）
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

/// 按 FactDef 从命令 JSON 中取事实值：先查前置守卫，再取指针处的值（或数组长度）
fn extract(def: &FactDef, doc: &Value) -> Result<Value, FactError> {
    match def.guard {
        Guard::None => {}
        Guard::Bool(pointer, want) => match doc.pointer(pointer) {
            None => return Err(FactError::Guard(format!("{pointer} missing"))),
            Some(Value::Bool(b)) if *b == want => {}
            Some(other) => {
                return Err(FactError::Guard(format!(
                    "{pointer} is {other}, expected {want}"
                )))
            }
        },
        Guard::Str(pointer, want) => match doc.pointer(pointer) {
            None => return Err(FactError::Guard(format!("{pointer} missing"))),
            Some(Value::String(s)) if s == want => {}
            Some(other) => {
                return Err(FactError::Guard(format!(
                    "{pointer} is {other}, expected {want:?}"
                )))
            }
        },
    }
    let (Extract::Pointer(pointer) | Extract::Len(pointer)) = def.extract;
    let value = match doc.pointer(pointer) {
        None => return Err(FactError::Missing(pointer.to_owned())),
        Some(Value::Null) => return Err(FactError::Blocked(pointer.to_owned())),
        Some(value) => value,
    };
    match (&def.extract, value) {
        (Extract::Pointer(_), value) => Ok(value.clone()),
        (Extract::Len(_), Value::Array(items)) => Ok(Value::from(items.len())),
        (Extract::Len(_), other) => Err(FactError::Type(format!(
            "{pointer} is {other}, expected an array"
        ))),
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
