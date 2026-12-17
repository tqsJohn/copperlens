//! inspect 集成测试：板级事实（AC1）、识别来源、aperture 与孔径统计、阻断字段（AC4）、覆盖参数、
//! PII 脱敏与板框诊断。输出经 success_json 序列化后按 JSON 检查（与 CLI --json 相同）。所有者：TASK-014

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::inspect::run;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::InspectRequest;
use serde_json::Value;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn inspect_text(inputs: &[PathBuf], overrides: &[FileOverride]) -> String {
    let out = run(&InspectRequest {
        inputs: inputs.to_vec(),
        overrides: overrides.to_vec(),
    })
    .expect("inspect succeeds");
    success_json("inspect", out).expect("envelope serializes")
}

fn inspect(inputs: &[PathBuf]) -> Value {
    serde_json::from_str(&inspect_text(inputs, &[])).expect("envelope is JSON")
}

fn layer<'a>(out: &'a Value, path: &str) -> &'a Value {
    out["data"]["layers"]
        .as_array()
        .expect("layers")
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

/// 最小的 Gerber：给定的 X2 属性行 + 从 (0, 0) 起依次连到各点的一条 D10 折线。
fn gerber(attrs: &[&str], points: &[(i64, i64)]) -> String {
    let mut text: String = attrs.iter().map(|a| format!("{a}\n")).collect();
    text.push_str("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n%ADD10C,0.1*%\nD10*\nX0Y0D02*\n");
    for (x, y) in points {
        text.push_str(&format!("X{x}Y{y}D01*\n"));
    }
    text.push_str("M02*\n");
    text
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

/// 闭合矩形 (0,0)–(w,h)。
fn rectangle(w: i64, h: i64) -> Vec<(i64, i64)> {
    vec![(w, 0), (w, h), (0, h), (0, 0)]
}

#[test]
fn inspect_kicad_style_board_facts() {
    let out = inspect(&[fixture("generated/packages/kicad-style.zip")]);
    assert_eq!(out["status"], "ok", "{out}");
    let board = &out["data"]["board"];
    assert_eq!(board["copper_layer_count"], 2);
    let stackup: Vec<&str> = board["stackup"]
        .as_array()
        .expect("stackup")
        .iter()
        .map(|s| s["role"].as_str().expect("role"))
        .collect();
    let top = stackup
        .iter()
        .position(|r| *r == "copper_top")
        .expect("copper_top");
    let bottom = stackup
        .iter()
        .position(|r| *r == "copper_bottom")
        .expect("copper_bottom");
    assert!(top < bottom, "{stackup:?}");
    assert_eq!(board["outline"]["source"], "profile_layer");
    assert_eq!(
        board["outline"]["source_path"],
        "kicad-style.zip!/board-Edge_Cuts.gbr"
    );
    assert_eq!(board["outline"]["width_nm"], 100_000_000);
    assert_eq!(board["outline"]["height_nm"], 80_000_000);
    assert_eq!(board["job"]["layer_number"], 2);
    assert!(board["holes"]["total_hits"].as_u64().expect("total_hits") > 0);

    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 8);
    assert!(layers.iter().all(|l| !l["role_source"].is_null()));
    let f_cu = layer(&out, "kicad-style.zip!/board-F_Cu.gbr");
    assert_eq!(f_cu["role_source"], "x2_attribute");
    assert_eq!(f_cu["coord_format"], "LAX46Y46");
    assert_eq!(f_cu["units"], "mm");
    assert_eq!(out["data"]["files"].as_array().expect("files").len(), 9);
}

#[test]
fn inspect_altium_style_naming_sources() {
    let out = inspect(&[fixture("generated/packages/altium-style")]);
    let gtl = layer(&out, "altium-style/board.GTL");
    assert_eq!(gtl["role"], "copper_top");
    assert_eq!(gtl["role_source"], "naming_rule");
    assert_eq!(gtl["role_detail"], "altium:GTL");

    let txt = layer(&out, "altium-style/board.TXT");
    assert_eq!(txt["drill"]["format"], "metric,lz,4:4");
    let sources: Vec<&str> = txt["drill"]["format_sources"]
        .as_array()
        .expect("format_sources")
        .iter()
        .map(|p| p["source"].as_str().expect("source"))
        .collect();
    assert!(sources.contains(&"generator_comment"), "{sources:?}");

    let rep: Vec<&Value> = out["data"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter(|f| f["path"] == "altium-style/board.REP")
        .collect();
    assert_eq!(rep.len(), 1);
    assert!(rep[0]["format"].is_null());
    assert!(out["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .all(|l| l["path"] != "altium-style/board.REP"));
}

#[test]
fn inspect_eagle_style_outline_missing() {
    let out = inspect(&[fixture("generated/packages/eagle-style.zip")]);
    assert_eq!(out["status"], "blocked");
    assert!(out["data"]["board"]["outline"].is_null());
    assert!(out["data"]["board"]["job"]["size_x"].is_null());
    let missing = diags(&out, "layer_outline_missing");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0]["affected_outputs"][0], "board:board/outline");
    assert_eq!(missing[0]["severity"], "degraded");
}

#[test]
fn inspect_aperture_statistics() {
    let out = inspect(&[fixture("generated/gerber/x2-copper-top-mm.gbr")]);
    let l = layer(&out, "x2-copper-top-mm.gbr");
    let apertures = l["apertures"].as_array().expect("apertures");
    let shapes: Vec<&str> = apertures
        .iter()
        .map(|a| a["shape"].as_str().expect("shape"))
        .collect();
    for shape in ["circle", "rect", "obround", "polygon"] {
        assert!(shapes.contains(&shape), "{shapes:?}");
    }
    let by_code = |code: &str| apertures.iter().find(|a| a["dcode"] == code).expect(code);
    assert_eq!(by_code("D10")["size_nm"], serde_json::json!([250_000]));
    assert_eq!(
        by_code("D11")["size_nm"],
        serde_json::json!([1_500_000, 1_000_000])
    );
    assert_eq!(by_code("D13")["size_nm"], serde_json::json!([1_800_000, 6]));

    let used: u64 = apertures
        .iter()
        .map(|a| a["flashes"].as_u64().expect("flashes") + a["draws"].as_u64().expect("draws"))
        .sum();
    let counts = &l["object_counts"];
    let objects = ["flashes", "lines", "arcs"]
        .iter()
        .map(|k| counts[*k].as_u64().expect("count"))
        .sum::<u64>();
    assert_eq!(used, objects, "{counts}");
    assert!(l["drill"].is_null());
}

#[test]
fn inspect_drill_distribution() {
    for package in [
        "generated/packages/kicad-style.zip",
        "generated/packages/altium-style",
    ] {
        let out = inspect(&[fixture(package)]);
        let holes = &out["data"]["board"]["holes"];
        let buckets = holes["by_diameter"].as_array().expect("by_diameter");
        assert!(!buckets.is_empty(), "{package}");
        let diameters: Vec<u64> = buckets
            .iter()
            .map(|b| b["diameter_nm"].as_u64().expect("known diameter"))
            .collect();
        assert!(diameters.windows(2).all(|w| w[0] <= w[1]), "{diameters:?}");
        let hits: u64 = buckets
            .iter()
            .map(|b| b["hits"].as_u64().expect("hits"))
            .sum();
        assert_eq!(
            hits,
            holes["total_hits"].as_u64().expect("total_hits"),
            "{package}"
        );
    }
}

#[test]
fn inspect_headless_drill_blocked() {
    let out = inspect(&[fixture("handwritten/negative/excellon-headless.drl")]);
    assert_eq!(out["status"], "blocked");
    let l = layer(&out, "excellon-headless.drl");
    assert!(l["drill"]["format"].is_null());
    assert!(l["bbox_nm"].is_null());
    let tools = l["drill"]["tools"].as_array().expect("tools");
    assert!(!tools.is_empty());
    for tool in tools {
        assert!(tool["diameter_nm"].is_null(), "{tool}");
        assert!(tool["hits"].as_u64().expect("hits") > 0, "{tool}");
    }
    let undeclared = diags(&out, "excellon_format_undeclared");
    assert_eq!(undeclared.len(), 1);
    assert!(undeclared[0]["chosen"].is_null());
    assert!(
        undeclared[0]["candidates"]
            .as_array()
            .expect("candidates")
            .len()
            >= 2
    );
    assert!(!undeclared[0]["resolve_with"]
        .as_array()
        .expect("resolve_with")
        .is_empty());
}

#[test]
fn inspect_ipneg_blocked_image_polarity() {
    let out = inspect(&[fixture("handwritten/negative/gerber-ipneg.gbr")]);
    assert_eq!(out["status"], "blocked");
    let l = layer(&out, "gerber-ipneg.gbr");
    assert!(l["image_polarity"].is_null());
    assert_eq!(diags(&out, "gerber_image_polarity_negative").len(), 1);
}

#[test]
fn inspect_missing_fs_blocked() {
    let out = inspect(&[fixture("handwritten/negative/gerber-missing-fs.gbr")]);
    assert_eq!(out["status"], "blocked");
    let l = layer(&out, "gerber-missing-fs.gbr");
    assert!(l["coord_format"].is_null());
    assert!(l["bbox_nm"].is_null());
    let attributes = l["attributes"].as_array().expect("attributes");
    assert!(
        attributes.iter().any(|a| a["name"] == ".FileFunction"),
        "{attributes:?}"
    );
    assert_eq!(diags(&out, "gerber_fs_missing").len(), 1);
}

#[test]
fn inspect_override_resolves_status_ok() {
    let item = FileOverride {
        file: "excellon-headless.drl".to_owned(),
        arg: "excellon_format".to_owned(),
        value: "inch,tz,2:4".to_owned(),
    };
    let text = inspect_text(
        &[fixture("handwritten/negative/excellon-headless.drl")],
        &[item],
    );
    let out: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(out["status"], "ok", "{out}");
    let l = layer(&out, "excellon-headless.drl");
    assert_eq!(l["drill"]["format"], "inch,tz,2:4");
    assert!(!l["bbox_nm"].is_null());
    let undeclared = diags(&out, "excellon_format_undeclared");
    assert_eq!(undeclared.len(), 1);
    assert_eq!(undeclared[0]["chosen"]["source"], "user_override");
}

#[test]
fn inspect_pii_redacted() {
    let dir = tempfile::tempdir().expect("temp dir");
    let text = gerber(
        &[
            "%TF.ProjectId,jane@example.org*%",
            "%TF.Part,C:/Users/x/board*%",
            "%TF.FileFunction,Copper,L1,Top*%",
        ],
        &[(10_000_000, 0)],
    );
    let input = write(dir.path(), "pii.gbr", &text);
    let json = inspect_text(&[input], &[]);
    assert!(!json.contains("example.org"), "{json}");
    assert!(!json.contains("C:/Users/"), "{json}");
    assert!(json.contains("<redacted>"), "{json}");
    let out: Value = serde_json::from_str(&json).expect("JSON");
    let redacted = diags(&out, "layer_pii_redacted");
    assert_eq!(redacted.len(), 1, "{json}");
    assert_eq!(redacted[0]["severity"], "info");
    assert_eq!(redacted[0]["spans"][0]["path"], "pii.gbr");
    let attributes = layer(&out, "pii.gbr")["attributes"].clone();
    assert!(attributes
        .as_array()
        .expect("attributes")
        .iter()
        .any(|a| a["name"] == ".FileFunction" && a["fields"][0] == "Copper"));
}

#[test]
fn inspect_outline_open_warning() {
    let dir = tempfile::tempdir().expect("temp dir");
    // 缺少左边：(0, 30) 与 (0, 0) 各只有一条线相连
    let text = gerber(
        &["%TF.FileFunction,Profile,NP*%"],
        &[(50_000_000, 0), (50_000_000, 30_000_000), (0, 30_000_000)],
    );
    let input = write(dir.path(), "outline.gbr", &text);
    let out = inspect(&[input]);
    let open = diags(&out, "layer_outline_open");
    assert_eq!(open.len(), 1, "{out}");
    assert_eq!(open[0]["severity"], "warning");
    assert_eq!(open[0]["spans"][0]["path"], "outline.gbr");
    assert_eq!(out["data"]["board"]["outline"]["source"], "profile_layer");
    assert_eq!(out["data"]["board"]["outline"]["width_nm"], 50_000_000);

    // 闭合的板框没有该诊断
    let closed = write(
        dir.path(),
        "closed.gbr",
        &gerber(
            &["%TF.FileFunction,Profile,NP*%"],
            &rectangle(50_000_000, 30_000_000),
        ),
    );
    let out = inspect(&[closed]);
    assert!(diags(&out, "layer_outline_open").is_empty(), "{out}");
}

#[test]
fn inspect_outline_multiple_ambiguous() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pkg = dir.path().join("pkg");
    fs::create_dir(&pkg).expect("mkdir");
    let profile = ["%TF.FileFunction,Profile,NP*%"];
    write(
        &pkg,
        "a.gbr",
        &gerber(&profile, &rectangle(50_000_000, 30_000_000)),
    );
    write(
        &pkg,
        "b.gbr",
        &gerber(&profile, &rectangle(40_000_000, 20_000_000)),
    );
    let out = inspect(&[pkg]);
    assert_eq!(out["status"], "blocked");
    assert!(out["data"]["board"]["outline"].is_null());
    let multiple = diags(&out, "layer_outline_multiple");
    assert_eq!(multiple.len(), 1, "{out}");
    let diag = multiple[0];
    assert_eq!(diag["severity"], "ambiguous");
    assert_eq!(diag["affected_outputs"][0], "board:board/outline");
    assert_eq!(diag["candidates"].as_array().expect("candidates").len(), 2);
    assert_eq!(diag["candidates"][0]["consequence"]["width_nm"], 50_000_000);
    let resolve = diag["resolve_with"].as_array().expect("resolve_with");
    assert_eq!(resolve.len(), 2);
    assert!(
        resolve.iter().all(|r| r["arg"] == "layer_role"),
        "{resolve:?}"
    );
    assert_eq!(resolve[0]["value"], "pkg/a.gbr=Other");
}

#[test]
fn inspect_duplicate_copper_blocks_count_and_stackup() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pkg = dir.path().join("pkg");
    fs::create_dir(&pkg).expect("mkdir");
    let top = ["%TF.FileFunction,Copper,L1,Top*%"];
    write(&pkg, "a-F_Cu.gbr", &gerber(&top, &[(10_000_000, 0)]));
    write(&pkg, "b-F_Cu.gbr", &gerber(&top, &[(20_000_000, 0)]));
    write(
        &pkg,
        "c-B_Cu.gbr",
        &gerber(&["%TF.FileFunction,Copper,L2,Bot*%"], &[(30_000_000, 0)]),
    );
    let out = inspect(&[pkg]);
    assert_eq!(out["status"], "blocked");
    let board = &out["data"]["board"];
    assert!(board["copper_layer_count"].is_null(), "{board}");
    assert!(board["stackup"].is_null(), "{board}");
    assert_eq!(diags(&out, "layer_role_duplicate").len(), 1);
    assert_eq!(diags(&out, "layer_stackup_order_unknown").len(), 1);
    // 叠层未知时层按 path 排列
    let paths: Vec<&str> = out["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .map(|l| l["path"].as_str().expect("path"))
        .collect();
    assert_eq!(
        paths,
        ["pkg/a-F_Cu.gbr", "pkg/b-F_Cu.gbr", "pkg/c-B_Cu.gbr"]
    );
}

#[test]
fn inspect_job_pii_redacted() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pkg = dir.path().join("pkg");
    fs::create_dir(&pkg).expect("mkdir");
    write(
        &pkg,
        "board-F_Cu.gbr",
        &gerber(&["%TF.FileFunction,Copper,L1,Top*%"], &[(10_000_000, 0)]),
    );
    let job = r#"{
  "Header": {"GenerationSoftware": {"Vendor": "jane@example.org", "Application": "Pcbnew"}},
  "GeneralSpecs": {"LayerNumber": 1},
  "FilesAttributes": [
    {"Path": "C:/Users/jane/board-F_Cu.gbr", "FileFunction": "Copper,L1,Top"},
    {"Path": "board-F_Cu.gbr", "FileFunction": "Copper,L1,Top"}
  ]
}
"#;
    write(&pkg, "board-job.gbrjob", job);
    let json = inspect_text(&[pkg], &[]);
    assert!(!json.contains("example.org"), "{json}");
    assert!(!json.contains("C:/Users/"), "{json}");
    let out: Value = serde_json::from_str(&json).expect("JSON");
    assert_eq!(
        out["data"]["board"]["job"]["generation_software"],
        "<redacted>"
    );
    let missing = diags(&out, "gbrjob_path_missing");
    assert_eq!(missing.len(), 1, "{json}");
    assert!(
        missing[0]["message"]
            .as_str()
            .expect("message")
            .contains("\"<redacted>\""),
        "{json}"
    );
    let redacted = diags(&out, "layer_pii_redacted");
    assert_eq!(redacted.len(), 1, "{json}");
    assert_eq!(redacted[0]["spans"][0]["path"], "pkg/board-job.gbrjob");
    // 未被替换的条目照常进入层识别
    let sources: Vec<&str> = layer(&out, "pkg/board-F_Cu.gbr")["claims"]
        .as_array()
        .expect("claims")
        .iter()
        .map(|c| c["source"].as_str().expect("source"))
        .collect();
    assert!(sources.contains(&"gbrjob"), "{sources:?}");
}
