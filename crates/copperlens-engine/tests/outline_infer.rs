//! 板框推断端到端：唯一的 Altium GM<n>（n ≥ 2）闭合并包住全部铜时推断为板框；各前置条件不满足时
//! 保持 Other；layer_role 确认后不再是推断；推断的板框在叠层、钻孔格式证据与 audit 中的作用。
//! 铜层取 altium-gm1 样例，GM2 的内容取该样例的 GM1（40 mm × 30 mm 矩形）；输入都写入临时目录。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::{audit, inspect};
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{
    AuditCheck, AuditParams, AuditRequest, EdgeType, InspectRequest, ProfileId,
};
use serde_json::{json, Value};

/// 一个包：(包内路径, 文本)。
type Files = Vec<(&'static str, String)>;

fn fixture(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/handwritten")
        .join(rel);
    fs::read_to_string(path).expect("read fixture")
}

fn altium(name: &str) -> String {
    fixture(&format!("layer-recognition/altium-gm1/{name}"))
}

/// 闭合矩形板框；width（mm）不同则内容不同（ingest 按内容去重）。
fn outline(width: u32) -> String {
    altium("board.GM1").replace("X40000000", &format!("X{width}000000"))
}

/// 正例：两层铜与闭合的 GM2。
fn board() -> Files {
    vec![
        ("board.GTL", altium("board.GTL")),
        ("board.GBL", altium("board.GBL")),
        ("board.GM2", outline(40)),
    ]
}

/// 正例另加若干文件。
fn board_and(extra: Files) -> Files {
    let mut files = board();
    files.extend(extra);
    files
}

/// 正例中的文件 name 换成 (to, text)。
fn board_with(name: &str, to: &'static str, text: String) -> Files {
    let mut files = board();
    let slot = files.iter_mut().find(|(n, _)| *n == name);
    *slot.expect("a file of the board") = (to, text);
    files
}

/// GeneralSpecs 为 specs 的 gbrjob。
fn job(specs: &str) -> String {
    format!(
        "{{\n  \"Header\": {{\n    \"GenerationSoftware\": {{\"Vendor\": \"Test\"}}\n  }},\n  \"GeneralSpecs\": {specs}\n}}\n"
    )
}

/// FilesAttributes 为 files（Path, FileFunction）的 gbrjob，没有声明 Size。
fn job_listing(files: &[(&str, &str)]) -> String {
    let files: Vec<Value> = files
        .iter()
        .map(|(path, function)| json!({"Path": path, "FileFunction": function}))
        .collect();
    json!({
        "Header": {"GenerationSoftware": {"Vendor": "Test"}},
        "GeneralSpecs": {},
        "FilesAttributes": files,
    })
    .to_string()
}

/// 两层板的铜层声明。
const COPPER: [(&str, &str); 2] = [
    ("board.GTL", "Copper,L1,Top"),
    ("board.GBL", "Copper,L2,Bot"),
];

/// [`COPPER`] 另加一项的 gbrjob。
fn job_with(path: &str, function: &str) -> String {
    let mut files = COPPER.to_vec();
    files.push((path, function));
    job_listing(&files)
}

/// 去掉文件末尾的 M02，内容可能被截断。
fn without_end(text: &str) -> String {
    text.trim_end()
        .strip_suffix("M02*")
        .expect("ends with M02")
        .to_owned()
}

const DRILL: &str = "M48\nMETRIC,TZ\nT1C0.800\n%\nT1\nX5.000Y5.000\nM30\n";

/// 无 BOM 的 UTF-16LE（只用于 ASCII 文本），嗅探不出格式。
fn utf16(text: &str) -> String {
    text.chars().flat_map(|c| [c, '\0']).collect()
}

fn layer_role(file: &str, value: &str) -> FileOverride {
    FileOverride {
        file: format!("pkg/{file}"),
        arg: "layer_role".to_owned(),
        value: value.to_owned(),
    }
}

/// 写入 dir/pkg，返回包目录。
fn write_pkg(dir: &Path, files: &Files) -> PathBuf {
    let pkg = dir.join("pkg");
    for (name, text) in files {
        let path = pkg.join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write test file");
    }
    pkg
}

fn inspect_with(files: &Files, overrides: &[FileOverride]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    inspect_pkg(write_pkg(dir.path(), files), overrides)
}

fn inspect_pkg(pkg: PathBuf, overrides: &[FileOverride]) -> Value {
    let out = inspect::run(&InspectRequest {
        inputs: vec![pkg],
        overrides: overrides.to_vec(),
    })
    .expect("inspect succeeds");
    serde_json::from_str(&success_json("inspect", out).expect("serializes")).expect("JSON")
}

fn inspect(files: &Files) -> Value {
    inspect_with(files, &[])
}

/// audit copper_to_edge（jlcpcb、routed）的输出。
fn audit(files: &Files, overrides: &[FileOverride]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = audit::run(&AuditRequest {
        params: AuditParams {
            inputs: vec![write_pkg(dir.path(), files)],
            overrides: overrides.to_vec(),
            profile: Some(ProfileId::Jlcpcb),
            profile_file: None,
            copper_weight: None,
            mask_color: None,
            edge_type: Some(EdgeType::Routed),
            checks: vec![AuditCheck::CopperToEdge],
            layer: Vec::new(),
        },
    })
    .expect("audit runs");
    serde_json::from_str(&success_json("audit", out).expect("serializes")).expect("JSON")
}

fn layers(out: &Value) -> &Vec<Value> {
    out["data"]["layers"].as_array().expect("layers")
}

fn layer<'a>(out: &'a Value, name: &str) -> &'a Value {
    let path = format!("pkg/{name}");
    layers(out)
        .iter()
        .find(|l| l["path"] == path)
        .unwrap_or_else(|| panic!("no layer {path}"))
}

fn diags<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

/// 只有 name 层被推断为板框，outline 取自该层。
fn assert_inferred(out: &Value, name: &str) {
    let path = format!("pkg/{name}");
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["source_path"], path, "{out}");
    assert_eq!(outline["inferred"], true, "{out}");
    for l in layers(out) {
        assert_eq!(l["inferred"], l["path"] == path, "{l}");
    }
}

#[test]
fn gm2_closed_outline_is_inferred() {
    let out = inspect(&board());
    assert_eq!(out["status"], "ok", "{out}");
    assert_inferred(&out, "board.GM2");
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["source"], "profile_layer");
    assert_eq!(outline["width_nm"], 40_000_000);
    assert_eq!(outline["height_nm"], 30_000_000);

    let gm2 = layer(&out, "board.GM2");
    assert_eq!(gm2["role"], "profile");
    assert_eq!(gm2["role_source"], "geometry_evidence");
    assert_eq!(gm2["role_detail"], "closed_outline_encloses_copper");
    assert_eq!(gm2["confidence"], "low");
    assert_eq!(gm2["conflicted"], true);

    let conflict = diags(&out, "layer_role_conflict");
    assert_eq!(conflict.len(), 1, "{out}");
    let conflict = conflict[0];
    assert_eq!(conflict["id"], "layer_role_conflict@pkg/board.GM2:0");
    assert_eq!(conflict["severity"], "warning");
    assert!(conflict["chosen"].is_null(), "{conflict}");
    assert_eq!(
        conflict["message"],
        "no layer is identified as Profile and no gbrjob declares the board size: adopted the only Altium mechanical layer (GM<n>) as an inferred board outline because it is closed and encloses all copper"
    );
    let resolve: Vec<&Value> = conflict["resolve_with"]
        .as_array()
        .expect("resolve_with")
        .iter()
        .map(|r| &r["value"])
        .collect();
    assert_eq!(resolve, ["pkg/board.GM2=Profile:NP", "pkg/board.GM2=Other"]);
    assert!(diags(&out, "layer_outline_missing").is_empty(), "{out}");

    // 没有声明 Size 的 gbrjob 不妨碍推断
    let out = inspect(&board_and(vec![("board.gbrjob", job("{}"))]));
    assert_eq!(out["data"]["board"]["job"]["path"], "pkg/board.gbrjob");
    assert_inferred(&out, "board.GM2");
}

/// 不满足前置条件时的板框。
enum Expected {
    /// 声明的 Profile 层。
    Layer(&'static str),
    Gbrjob,
    /// outline 为 null。
    Missing,
}

#[test]
fn gm2_is_not_inferred_when_a_precondition_fails() {
    use Expected::{Gbrjob, Layer, Missing};
    let no_fs = outline(41).replace("%FSLAX46Y46*%\n", "");
    let truncated = job("{}").trim_end().trim_end_matches('}').to_owned();
    let open = outline(40).replace("X0Y0D01*\n", "X0Y1D01*\n");
    // (行名, 包, 板框, 该行应出现的诊断)
    let rows: Vec<(&str, Files, Expected, Option<&str>)> = vec![
        (
            "NEG-01 declared GKO",
            board_and(vec![("board.GKO", outline(41))]),
            Layer("board.GKO"),
            None,
        ),
        (
            "NEG-02 blocked GKO",
            board_and(vec![("board.GKO", no_fs)]),
            Missing,
            None,
        ),
        (
            "NEG-03 job size",
            board_and(vec![(
                "board.gbrjob",
                job("{\"Size\": {\"X\": 50.0, \"Y\": 40.0}}"),
            )]),
            Gbrjob,
            None,
        ),
        (
            "NEG-04 job size X only",
            board_and(vec![("board.gbrjob", job("{\"Size\": {\"X\": 50.0}}"))]),
            Missing,
            None,
        ),
        (
            "NEG-05 truncated job",
            board_and(vec![("board.gbrjob", truncated)]),
            Missing,
            Some("gbrjob_json_invalid"),
        ),
        (
            "NEG-06 job size is a string",
            board_and(vec![("board.gbrjob", job("{\"Size\": {\"X\": \"abc\"}}"))]),
            Missing,
            Some("gbrjob_value_type_invalid"),
        ),
        (
            "NEG-07 ignored job has size",
            board_and(vec![
                ("a.gbrjob", job("{}")),
                ("z.gbrjob", job("{\"Size\": {\"X\": 50.0, \"Y\": 40.0}}")),
            ]),
            Missing,
            Some("layer_job_multiple"),
        ),
        (
            "NEG-08 GM2 and GM3",
            board_and(vec![("board.GM3", outline(41))]),
            Missing,
            None,
        ),
        (
            "NEG-09 two GM1 and GM2",
            board_and(vec![
                ("a/board.GM1", outline(41)),
                ("b/board.GM1", outline(42)),
            ]),
            Missing,
            None,
        ),
        (
            "GM01 is mechanical layer 1",
            board_with("board.GM2", "board.GM01", outline(40)),
            Missing,
            Some("layer_outline_missing"),
        ),
        (
            "NEG-10 blocked GM3",
            board_and(vec![(
                "board.GM3",
                outline(41).replace("\nD10*\n", "\nD99*\n"),
            )]),
            Missing,
            None,
        ),
        (
            "NEG-11 unknown Gerber layer",
            board_and(vec![("mystery.gbr", outline(41))]),
            Missing,
            Some("layer_role_unknown"),
        ),
        (
            "NEG-12 blocked role",
            board_with("board.GBL", "x-F_Cu.GBL", altium("board.GBL")),
            Missing,
            Some("layer_role_ambiguous"),
        ),
        (
            "NEG-13 negative copper",
            board_with(
                "board.GBL",
                "board.GBL",
                format!("%TF.FilePolarity,Negative*%\n{}", altium("board.GBL")),
            ),
            Missing,
            None,
        ),
        (
            "NEG-14 no copper",
            vec![
                ("board.GTS", altium("board.GTL")),
                ("board.GM2", outline(40)),
            ],
            Missing,
            None,
        ),
        (
            "NEG-15 open GM2",
            board_with("board.GM2", "board.GM2", open),
            Missing,
            Some("layer_outline_missing"),
        ),
        (
            "NEG-15 blocked copper",
            board_with(
                "board.GBL",
                "board.GBL",
                altium("board.GBL").replace("%MOMM*%\n", ""),
            ),
            Missing,
            Some("layer_outline_missing"),
        ),
        (
            "unrecognized copper",
            board_with("board.GTL", "board.GTL", utf16(&altium("board.GTL"))),
            Missing,
            Some("ingest_unrecognized_file"),
        ),
        (
            "empty inner copper",
            board_and(vec![("board.G1", String::new())]),
            Missing,
            Some("ingest_unrecognized_file"),
        ),
        (
            "unrecognized GKO",
            board_and(vec![("board.GKO", utf16(&outline(41)))]),
            Missing,
            Some("ingest_unrecognized_file"),
        ),
        (
            "unrecognized job",
            board_and(vec![("board.gbrjob", "not a job".to_owned())]),
            Missing,
            Some("ingest_unrecognized_file"),
        ),
        (
            "copper dropped as a copy of a mask",
            board_and(vec![
                ("a/board.GBS", outline(39)),
                ("board.G1", outline(39)),
            ]),
            Missing,
            Some("ingest_duplicate_content"),
        ),
        (
            "copper dropped as a copy of an unrecognized file",
            board_and(vec![
                ("a.dat", "not a gerber".to_owned()),
                ("board.G1", "not a gerber".to_owned()),
            ]),
            Missing,
            Some("ingest_duplicate_content"),
        ),
        (
            "GKO dropped as a copy of GM2",
            board_and(vec![("z.GKO", outline(40))]),
            Missing,
            Some("ingest_duplicate_content"),
        ),
        (
            "GKO dropped as a copy of copper",
            board_and(vec![("z.GKO", altium("board.GTL"))]),
            Missing,
            Some("ingest_duplicate_content"),
        ),
        (
            "job dropped as a copy of an unrecognized file",
            board_and(vec![
                ("a.dat", "not a job".to_owned()),
                ("board.gbrjob", "not a job".to_owned()),
            ]),
            Missing,
            Some("ingest_duplicate_content"),
        ),
        (
            "job lists missing copper",
            board_and(vec![(
                "board.gbrjob",
                job_with("board.G1", "Copper,L3,Inr"),
            )]),
            Missing,
            Some("gbrjob_path_missing"),
        ),
        (
            "job lists missing copper with an invalid function",
            board_and(vec![("board.gbrjob", job_with("inner.gbr", "Copper,Inr"))]),
            Missing,
            Some("gbrjob_path_missing"),
        ),
        (
            "job lists a missing profile",
            board_and(vec![("board.gbrjob", job_with("edge.gbr", "Profile,NP"))]),
            Missing,
            Some("gbrjob_path_missing"),
        ),
        (
            "job lists a profile dropped as a copy of copper",
            board_and(vec![
                ("board.gbrjob", job_with("edge.gbr", "Profile,NP")),
                ("edge.gbr", altium("board.GTL")),
            ]),
            Missing,
            Some("gbrjob_path_missing"),
        ),
        (
            "ignored job lists missing copper",
            board_and(vec![
                ("a.gbrjob", job_listing(&COPPER)),
                ("z.gbrjob", job_with("board.G1", "Copper,L3,Inr")),
            ]),
            Missing,
            Some("layer_job_multiple"),
        ),
        (
            "unrecognized GM1",
            board_and(vec![("board.GM1", utf16(&outline(41)))]),
            Missing,
            Some("ingest_unrecognized_file"),
        ),
        (
            "unrecognized GM3",
            board_and(vec![("board.GM3", String::new())]),
            Missing,
            Some("ingest_unrecognized_file"),
        ),
        (
            "GM3 dropped as a copy of a mask",
            board_and(vec![
                ("a/board.GBS", outline(39)),
                ("board.GM3", outline(39)),
            ]),
            Missing,
            Some("ingest_duplicate_content"),
        ),
        (
            "drill content named as copper",
            board_and(vec![("board.G1", DRILL.to_owned())]),
            Missing,
            Some("layer_role_unknown"),
        ),
        (
            "drill content named as GKO",
            board_and(vec![("board.GKO", DRILL.to_owned())]),
            Missing,
            Some("layer_role_unknown"),
        ),
        (
            "truncated copper",
            board_with("board.GTL", "board.GTL", without_end(&altium("board.GTL"))),
            Missing,
            Some("gerber_end_missing"),
        ),
        (
            "truncated GM2",
            board_with("board.GM2", "board.GM2", without_end(&outline(40))),
            Missing,
            Some("gerber_end_missing"),
        ),
        (
            "job declares four copper layers",
            board_and(vec![("board.gbrjob", job("{\"LayerNumber\": 4}"))]),
            Missing,
            Some("layer_job_layer_count_mismatch"),
        ),
        (
            "ignored job declares four copper layers",
            board_and(vec![
                ("a.gbrjob", job("{\"LayerNumber\": 2}")),
                ("z.gbrjob", job("{\"LayerNumber\": 4}")),
            ]),
            Missing,
            Some("layer_job_multiple"),
        ),
    ];
    for (row, files, expected, code) in rows {
        let out = inspect(&files);
        for l in layers(&out) {
            assert_eq!(l["inferred"], false, "{row}: {l}");
            let mechanical = l["path"].as_str().is_some_and(|p| p.contains(".GM"));
            assert!(!mechanical || l["role"] == "other", "{row}: {l}");
        }
        assert!(
            diags(&out, "layer_role_conflict").is_empty(),
            "{row}: {out}"
        );
        if let Some(code) = code {
            assert!(!diags(&out, code).is_empty(), "{row}: {out}");
        }
        let outline = &out["data"]["board"]["outline"];
        match expected {
            Layer(name) => {
                assert_eq!(outline["source_path"], format!("pkg/{name}"), "{row}");
                assert_eq!(outline["inferred"], false, "{row}");
            }
            Gbrjob => {
                assert_eq!(outline["source"], "gbrjob", "{row}");
                assert_eq!(outline["inferred"], false, "{row}");
            }
            Missing => assert!(outline.is_null(), "{row}: {outline}"),
        }
        if row.starts_with("NEG-02") {
            assert_eq!(layer(&out, "board.GKO")["role"], "profile", "{row}");
        }
    }
}

/// 没有成为层的文件不可能是没检查到的铜或板框，且各前置条件都满足时，仍然推断。
#[test]
fn gm2_is_inferred_when_no_layer_is_unseen() {
    // 同一套文件（含 gbrjob）在两个目录里各放一份：保留 a/，z/ 全部丢弃
    let listing = job_listing(&COPPER);
    let twice: Files = vec![
        ("a/board.GTL", altium("board.GTL")),
        ("a/board.GBL", altium("board.GBL")),
        ("a/board.GM2", outline(40)),
        ("a/board.gbrjob", listing.clone()),
        ("z/board.GTL", altium("board.GTL")),
        ("z/board.GBL", altium("board.GBL")),
        ("z/board.GM2", outline(40)),
        ("z/board.gbrjob", listing.clone()),
    ];
    // gbrjob 只在 z/，它声明的铜层都是 a/ 中铜层的拷贝
    let job_beside_copies: Files = twice
        .iter()
        .filter(|(name, _)| *name != "a/board.gbrjob")
        .cloned()
        .collect();
    // (行名, 包, 板框, 该行应出现的诊断)
    let rows: Vec<(&str, Files, &str, &str)> = vec![
        (
            "unrecognized files that are not copper",
            board_and(vec![
                ("board.GTO", utf16(&altium("board.GTL"))),
                ("README.txt", "Fabrication notes".to_owned()),
            ]),
            "board.GM2",
            "ingest_unrecognized_file",
        ),
        (
            "same files in two directories",
            twice,
            "a/board.GM2",
            "ingest_duplicate_content",
        ),
        (
            "job beside dropped copies",
            job_beside_copies,
            "a/board.GM2",
            "gbrjob_path_missing",
        ),
        (
            "identical copper layers",
            board_with("board.GBL", "board.GBL", altium("board.GTL")),
            "board.GM2",
            "ingest_duplicate_content",
        ),
        (
            "job lists a missing mask",
            board_and(vec![(
                "board.gbrjob",
                job_with("board.GTS", "Soldermask,Top"),
            )]),
            "board.GM2",
            "gbrjob_path_missing",
        ),
        (
            "ignored job lists present copper",
            board_and(vec![
                ("a.gbrjob", job_listing(&COPPER[..1])),
                ("z.gbrjob", listing),
            ]),
            "board.GM2",
            "layer_job_multiple",
        ),
        (
            "GM3 dropped as a copy of the candidate",
            board_and(vec![("board.GM3", outline(40))]),
            "board.GM2",
            "ingest_duplicate_content",
        ),
        (
            "unknown drill layer",
            board_and(vec![("holes.dat", DRILL.to_owned())]),
            "board.GM2",
            "layer_role_unknown",
        ),
        (
            "truncated mask",
            board_and(vec![("board.GTS", without_end(&outline(39)))]),
            "board.GM2",
            "gerber_end_missing",
        ),
        (
            "every job declares two copper layers",
            board_and(vec![
                ("a.gbrjob", job("{\"LayerNumber\": 2}")),
                (
                    "z.gbrjob",
                    job("{\"LayerNumber\": 2, \"Castellated\": false}"),
                ),
            ]),
            "board.GM2",
            "layer_job_multiple",
        ),
    ];
    for (row, files, name, code) in rows {
        let out = inspect(&files);
        assert!(!diags(&out, code).is_empty(), "{row}: {out}");
        assert_inferred(&out, name);
    }
}

/// 不跟随的符号链接没有读到内容：文件名是铜层或 GM<n> 时不推断（Windows 创建符号链接需要特权，只在
/// unix 上测）。
#[cfg(unix)]
#[test]
fn skipped_symlink_named_as_layer_blocks_inference() {
    for (link, inferred) in [
        ("board.G1", false),
        ("board.GM3", false),
        ("latest.txt", true),
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        let pkg = write_pkg(dir.path(), &board());
        std::os::unix::fs::symlink(pkg.join("board.GTL"), pkg.join(link)).expect("symlink");
        let out = inspect_pkg(pkg, &[]);
        assert_eq!(diags(&out, "ingest_symlink_skipped").len(), 1, "{out}");
        assert_eq!(layer(&out, "board.GM2")["inferred"], inferred, "{link}");
    }
}

/// 单独输入一个 GM2 文件（不是整板）：保持 other，唯一的诊断是没有铜层。
#[test]
fn single_gm2_file_stays_other() {
    let out = inspect(&vec![("board.GM2", outline(40))]);
    assert_eq!(layers(&out).len(), 1, "{out}");
    assert_eq!(layer(&out, "board.GM2")["role"], "other");
    assert_eq!(layer(&out, "board.GM2")["inferred"], false);
    let diagnostics = out["diagnostics"].as_array().expect("diagnostics");
    assert_eq!(diagnostics.len(), 1, "{out}");
    assert_eq!(diagnostics[0]["code"], "layer_copper_missing", "{out}");
}

#[test]
fn gm1_declared_other_lets_gm2_be_inferred() {
    let files = board_and(vec![("board.GM1", outline(41))]);
    // 没有覆盖时采用 GM1 的回退
    assert_inferred(&inspect(&files), "board.GM1");
    let out = inspect_with(&files, &[layer_role("board.GM1", "Other")]);
    assert_inferred(&out, "board.GM2");
}

#[test]
fn gm2_confirmed_by_layer_role_is_not_inferred() {
    let confirmed = [layer_role("board.GM2", "Profile:NP")];
    let out = inspect_with(&board(), &confirmed);
    let gm2 = layer(&out, "board.GM2");
    assert_eq!(gm2["role"], "profile");
    assert_eq!(gm2["role_source"], "user_override");
    assert_eq!(gm2["inferred"], false);
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["source_path"], "pkg/board.GM2");
    assert_eq!(outline["inferred"], false);

    // 顶层铜离板框 0.1 mm：有 finding 可核对 basis
    let files = board_with("board.GTL", "board.GTL", copper_near_edge());
    let out = audit(&files, &confirmed);
    for check in checks(&out) {
        assert_eq!(check["coverage_loss"], json!([]), "{out}");
    }
    let findings = findings(&out);
    assert_eq!(findings.len(), 1, "{out}");
    assert!(findings[0]["basis"].get("edge_source").is_none(), "{out}");
}

#[test]
fn inferred_gm2_precedes_drill_in_stackup() {
    let out = inspect(&board_and(vec![(
        "drill_1_16.xln",
        fixture("layer-recognition/eagle9-default/drill_1_16.xln"),
    )]));
    assert_inferred(&out, "board.GM2");
    let roles: Vec<&Value> = out["data"]["board"]["stackup"]
        .as_array()
        .expect("stackup")
        .iter()
        .map(|s| &s["role"])
        .collect();
    assert_eq!(roles, ["copper_top", "copper_bottom", "profile", "drill"]);
}

/// 钻孔格式候选的几何印证（detail `inside_outline=…`）只用 GM1，不用推断的 GM2。
#[test]
fn drill_evidence_uses_gm1_but_not_inferred_gm2() {
    for (name, used) in [("board.GM1", true), ("board.GM2", false)] {
        let mut files = board_with("board.GM2", name, outline(40));
        files.push(("board.TXT", fixture("negative/excellon-headless.drl")));
        let out = inspect(&files);
        assert_inferred(&out, name);
        let undeclared = diags(&out, "excellon_format_undeclared");
        assert_eq!(undeclared.len(), 1, "{name}: {out}");
        let by_outline = undeclared[0]["candidates"]
            .as_array()
            .expect("candidates")
            .iter()
            .flat_map(|c| c["evidence"].as_array().expect("evidence"))
            .any(|e| {
                e["detail"]
                    .as_str()
                    .is_some_and(|d| d.starts_with("inside_outline="))
            });
        assert_eq!(by_outline, used, "{name}: {out}");
    }
}

/// 顶层铜：0.8 mm 焊盘，边缘离板框左边 0.1 mm。
fn copper_near_edge() -> String {
    altium("board.GTL").replace("X5000000Y5000000D03*", "X500000Y5000000D03*")
}

fn checks(out: &Value) -> &Vec<Value> {
    out["data"]["checks"].as_array().expect("checks")
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

#[test]
fn inferred_gm2_audit_is_marked() {
    let out = audit(&board(), &[]);
    assert_eq!(checks(&out).len(), 2, "{out}");
    for check in checks(&out) {
        assert_eq!(check["verdict"], "uncertain", "{check}");
        assert_eq!(check["coverage_loss"], json!(["profile_inferred"]));
        assert_eq!(check["counts"]["pass"], 0, "{check}");
    }

    let files = board_with("board.GTL", "board.GTL", copper_near_edge());
    let findings = audit(&files, &[])["data"]["findings"].clone();
    assert_eq!(findings.as_array().map(Vec::len), Some(1), "{findings}");
    assert_eq!(findings[0]["verdict"], "fail");
    assert_eq!(findings[0]["basis"]["edge_source"], "inferred");
}
