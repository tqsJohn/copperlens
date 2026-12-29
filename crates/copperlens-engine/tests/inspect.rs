//! inspect 集成测试：板级事实（AC1）、识别来源、aperture 与孔径统计、阻断字段（AC4）、覆盖参数、
//! PII 脱敏与板框诊断。输出经 success_json 序列化后按 JSON 检查（与 CLI --json 相同）。所有者：TASK-014

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use std::collections::BTreeSet;

use copperlens_engine::inspect::run;
use copperlens_engine::query;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{InspectRequest, QueryRequest};
use serde_json::{json, Value};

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

/// 板框与全部层都不是推断的。
fn assert_nothing_inferred(out: &Value) {
    assert_eq!(out["data"]["board"]["outline"]["inferred"], false, "{out}");
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert!(layers.iter().all(|l| l["inferred"] == false), "{out}");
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
    assert_nothing_inferred(&out);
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
fn inspect_headless_allegro_drill_recognized() {
    let input = fixture("handwritten/excellon/allegro-headless.drl");
    let out = inspect(std::slice::from_ref(&input));
    let text = inspect_text(&[input], &[]);
    assert!(diags(&out, "ingest_suspected_drill").is_empty());
    assert!(diags(&out, "ingest_unrecognized_file").is_empty());
    assert_eq!(out["data"]["files"][0]["format"], "excellon");
    let tools = layer(&out, "allegro-headless.drl")["drill"]["tools"]
        .as_array()
        .expect("tools");
    assert_eq!(
        tools.iter().map(|t| t["tool"].clone()).collect::<Vec<_>>(),
        [json!("T01"), json!("T02"), json!("T03")]
    );
    assert_eq!(
        tools.iter().map(|t| t["hits"].clone()).collect::<Vec<_>>(),
        [json!(3), json!(2), json!(1)]
    );
    // 按 M00 分段推断的刀具：镀铜来源是非声明来源，与文件声明可区分（ARCH-002）
    assert_eq!(
        tools
            .iter()
            .map(|t| t["plating_source"].clone())
            .collect::<Vec<_>>(),
        [
            json!("geometry_evidence"),
            json!("geometry_evidence"),
            json!("geometry_evidence")
        ]
    );
    assert_eq!(out["data"]["board"]["holes"]["total_hits"], 6);
    assert_eq!(out["data"]["board"]["holes"]["counts_trusted"], true);
    let undeclared = diags(&out, "excellon_format_undeclared");
    assert_eq!(undeclared.len(), 1);
    assert!(undeclared[0]["chosen"].is_null());
    assert!(undeclared[0]["candidates"]
        .as_array()
        .expect("candidates")
        .iter()
        .all(|c| c["recommended"] != true));
    assert_eq!(
        diags(&out, "excellon_tools_inferred_from_sections").len(),
        1
    );
    assert!(!text.contains("demo-board") && !text.contains("Tolerance"));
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

/// 可读的 Excellon（Siemens 习惯的 .ncd）：一个孔。
const READABLE_DRILL: &str = "M48\nFMAT,2\nMETRIC\nT01C0.3\n%\nG90\nG05\nT01\nX1.0Y1.0\nM30\n";

/// 3 个没有 X2 属性、文件名也无法识别的 Gerber 层加一个可读钻孔：没有任何铜层。
fn no_copper_package(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = [
        "EtchLayerTop.gdo",
        "EtchLayerBottom.gdo",
        "SoldermaskTop.gdo",
    ]
    .iter()
    .zip(1..)
    .map(|(name, i)| write(dir, name, &gerber(&[], &[(i * 1_000_000, 0)])))
    .collect();
    paths.push(write(dir, "ThruHoles.ncd", READABLE_DRILL));
    paths
}

/// affected_outputs 非空的诊断的 code。
fn blocking_codes(out: &Value) -> Vec<&str> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["affected_outputs"] != json!([]))
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

/// 没有角色已知为铜的层（包括单个层文件、空包与角色冲突）：层数为 null 并登记，不是 0。
#[test]
fn no_copper_layer_count_is_null() {
    type Build = fn(&Path) -> Vec<PathBuf>;
    let cases: [(&str, Build); 6] = [
        ("unknown layers and a readable drill", no_copper_package),
        ("single layer file", |dir| {
            vec![write(dir, "a.gdo", &gerber(&[], &[(1_000_000, 0)]))]
        }),
        ("empty directory", |dir| vec![dir.to_owned()]),
        ("only a README", |dir| {
            vec![write(dir, "README.txt", "fabrication notes\n")]
        }),
        ("role conflict in the only file", |dir| {
            let attrs = [
                "%TF.FileFunction,Copper,L1,Top*%",
                "%TF.FileFunction,Soldermask,Top*%",
            ];
            vec![write(dir, "a.gbr", &gerber(&attrs, &[(1_000_000, 0)]))]
        }),
        ("only a drill file", |dir| {
            vec![write(dir, "ThruHoles.ncd", READABLE_DRILL)]
        }),
    ];
    for (name, build) in cases {
        let dir = tempfile::tempdir().expect("temp dir");
        let out = inspect(&build(dir.path()));
        assert_eq!(
            out["data"]["board"]["copper_layer_count"],
            Value::Null,
            "{name}: {out}"
        );
        assert_eq!(out["status"], "blocked", "{name}: {out}");
        let missing = diags(&out, "layer_copper_missing");
        assert_eq!(missing.len(), 1, "{name}: {out}");
        assert_eq!(
            missing[0]["affected_outputs"],
            json!(["board:board/copper_layer_count"]),
            "{name}"
        );
    }

    let dir = tempfile::tempdir().expect("temp dir");
    let out = inspect(&no_copper_package(dir.path()));
    let holes = &out["data"]["board"]["holes"];
    assert_eq!(holes["total_hits"], 1, "{out}");
    assert_eq!(holes["counts_trusted"], true, "{out}");
}

/// resolve_with 列出每个角色未知的 Gerber 层（不含钻孔），照抄并改正取值即可解除。
#[test]
fn copper_missing_resolve_with_is_usable() {
    let dir = tempfile::tempdir().expect("temp dir");
    let inputs = no_copper_package(dir.path());
    let out = inspect(&inputs);
    let missing = diags(&out, "layer_copper_missing");
    assert_eq!(missing.len(), 1, "{out}");
    let values: BTreeSet<&str> = missing[0]["resolve_with"]
        .as_array()
        .expect("resolve_with")
        .iter()
        .map(|r| {
            assert_eq!(r["arg"], "layer_role");
            r["value"].as_str().expect("value")
        })
        .collect();
    assert_eq!(
        values,
        BTreeSet::from([
            "EtchLayerBottom.gdo=Copper:L1:Top",
            "EtchLayerTop.gdo=Copper:L1:Top",
            "SoldermaskTop.gdo=Copper:L1:Top",
        ])
    );

    let role = |file: &str, value: &str| FileOverride {
        file: file.to_owned(),
        arg: "layer_role".to_owned(),
        value: value.to_owned(),
    };
    let text = inspect_text(
        &inputs,
        &[
            role("EtchLayerTop.gdo", "Copper:L1:Top"),
            role("EtchLayerBottom.gdo", "Copper:L2:Bot"),
        ],
    );
    let out: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(out["data"]["board"]["copper_layer_count"], 2, "{out}");
    assert!(diags(&out, "layer_copper_missing").is_empty(), "{out}");
}

/// 有角色已知为铜的层时不报 layer_copper_missing；其余 Gerber 层未知时可能还有铜层，层数为 null。
#[test]
fn copper_known_has_no_copper_missing() {
    let out = inspect(&[fixture("generated/packages/kicad-style.zip")]);
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["data"]["board"]["copper_layer_count"], 2);
    assert!(diags(&out, "layer_copper_missing").is_empty(), "{out}");

    let dir = tempfile::tempdir().expect("temp dir");
    let mut inputs = no_copper_package(dir.path());
    inputs.push(write(
        dir.path(),
        "top.gbr",
        &gerber(&["%TF.FileFunction,Copper,L1,Top*%"], &[(9_000_000, 0)]),
    ));
    let out = inspect(&inputs);
    let board = &out["data"]["board"];
    assert_eq!(board["copper_layer_count"], Value::Null, "{out}");
    assert!(diags(&out, "layer_copper_missing").is_empty(), "{out}");
    let open = diags(&out, "layer_stackup_order_unknown");
    assert_eq!(open.len(), 1, "{out}");
    let spans = open[0]["spans"].as_array().expect("spans");
    let paths: Vec<&Value> = spans.iter().map(|s| &s["path"]).collect();
    assert_eq!(
        paths,
        [
            "EtchLayerBottom.gdo",
            "EtchLayerTop.gdo",
            "SoldermaskTop.gdo"
        ]
    );
}

/// 覆盖参数消除钻孔格式的阻断；只有钻孔文件，剩下的唯一阻断来自没有铜层。
#[test]
fn inspect_override_resolves_drill_format() {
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
    assert_eq!(blocking_codes(&out), ["layer_copper_missing"], "{out}");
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

/// query 指定层全部行（单页足够：kicad-style 每层不足 1000 行）的 .N 去重值。
fn query_layer_nets(input: &Path, path: &str) -> BTreeSet<String> {
    let out = query::run(&QueryRequest {
        inputs: vec![input.to_path_buf()],
        overrides: Vec::new(),
        layer: vec![path.to_owned()],
        role: Vec::new(),
        bbox: None,
        aperture: Vec::new(),
        tool: Vec::new(),
        net: Vec::new(),
        component: Vec::new(),
        pin: Vec::new(),
        aper_function: Vec::new(),
        limit: 1000,
        cursor: None,
    })
    .expect("query succeeds");
    let out: Value =
        serde_json::from_str(&success_json("query", out).expect("envelope")).expect("JSON");
    assert!(out["data"]["next_cursor"].is_null(), "{path}: one page");
    out["data"]["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .flat_map(|row| row["attrs"][".N"].as_array().cloned().unwrap_or_default())
        .map(|n| n.as_str().expect(".N field").to_owned())
        .collect()
}

#[test]
fn inspect_layer_x2_counts() {
    let out = inspect(&[fixture("handwritten/x2-snapshot/pads-nets.gbr")]);
    assert_eq!(
        layer(&out, "pads-nets.gbr")["x2"],
        json!({"component_layer": null, "nets": 4, "components": 2, "pads": 3})
    );

    let out = inspect(&[fixture("handwritten/x2-snapshot/component-top.gbr")]);
    let top = layer(&out, "component-top.gbr");
    assert_eq!(top["role"], "other");
    assert_eq!(
        top["x2"],
        json!({"component_layer": {"index": 1, "side": "top"}, "nets": 0, "components": 1, "pads": 0})
    );

    let kicad = fixture("generated/packages/kicad-style.zip");
    let out = inspect(std::slice::from_ref(&kicad));
    let f_cu = "kicad-style.zip!/board-F_Cu.gbr";
    let nets = query_layer_nets(&kicad, f_cu);
    assert!(!nets.is_empty(), "F_Cu carries .N");
    assert_eq!(layer(&out, f_cu)["x2"]["nets"], nets.len(), "{nets:?}");
    assert_eq!(
        layer(&out, "kicad-style.zip!/board-Edge_Cuts.gbr")["x2"],
        json!({"component_layer": null, "nets": 0, "components": 0, "pads": 0})
    );
    // Excellon 层没有对象级属性（与 query 的 x2_unavailable_layers 一致）
    assert!(layer(&out, "kicad-style.zip!/board-PTH.drl")["x2"].is_null());
}

#[test]
fn inspect_layer_x2_null_when_geometry_blocked() {
    let dir = tempfile::tempdir().expect("temp dir");
    // 缺 FS：几何被阻断，x2 为 null
    let path = write(
        dir.path(),
        "nofs.gbr",
        "%MOMM*%\n%TO.N,GND*%\n%ADD10C,0.1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let out = inspect(&[path]);
    let l = &out["data"]["layers"][0];
    assert_eq!(l["format"], "gerber", "{l}");
    assert!(l["object_counts"].is_object(), "{l}");
    assert!(l["x2"].is_null(), "{l}");
}

fn layer_recognition(sub: &str) -> PathBuf {
    fixture(&format!("handwritten/layer-recognition/{sub}"))
}

#[test]
fn inspect_layer_recognition_altium_gm1_outline_fallback() {
    let out = inspect(&[layer_recognition("altium-gm1")]);
    assert_eq!(out["status"], "ok", "{out}");
    let board = &out["data"]["board"];
    assert_eq!(board["copper_layer_count"], 2);
    assert_eq!(board["outline"]["source"], "profile_layer");
    assert_eq!(board["outline"]["source_path"], "altium-gm1/board.GM1");
    assert_eq!(board["outline"]["width_nm"], 40_000_000);
    assert_eq!(board["outline"]["height_nm"], 30_000_000);

    assert_eq!(board["outline"]["inferred"], true);

    let gm1 = layer(&out, "altium-gm1/board.GM1");
    assert_eq!(gm1["inferred"], true);
    assert_eq!(layer(&out, "altium-gm1/board.GTL")["inferred"], false);
    assert_eq!(gm1["role"], "profile");
    assert_eq!(gm1["role_source"], "naming_rule");
    assert_eq!(gm1["role_detail"], "altium:GM1");
    assert_eq!(gm1["confidence"], "low");
    assert_eq!(gm1["conflicted"], true);

    let conflict = diags(&out, "layer_role_conflict");
    assert_eq!(conflict.len(), 1, "{out}");
    assert!(conflict[0]["chosen"].is_null());
    assert_eq!(conflict[0]["severity"], "warning");
    assert_eq!(conflict[0]["candidates"][0]["recommended"], true);
    assert_eq!(
        conflict[0]["resolve_with"][0]["value"],
        "altium-gm1/board.GM1=Profile:NP"
    );
    assert_eq!(
        conflict[0]["resolve_with"][1]["value"],
        "altium-gm1/board.GM1=Other"
    );
    assert!(diags(&out, "layer_outline_missing").is_empty());
}

/// 单独输入一个 GM1 文件（不是整板）：不回退，role 保持 other，唯一的诊断是没有铜层，其 resolve_with
/// 同样列出角色为 other 的层。
#[test]
fn inspect_layer_recognition_single_gm1_stays_other() {
    let out = inspect(&[layer_recognition("altium-gm1").join("board.GM1")]);
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 1, "{out}");
    assert_eq!(layers[0]["role"], "other");
    assert_eq!(layers[0]["role_detail"], "altium:GM<n>");
    assert_eq!(layers[0]["conflicted"], false);
    assert_eq!(
        out["diagnostics"].as_array().expect("diagnostics").len(),
        1,
        "{out}"
    );
    assert_eq!(blocking_codes(&out), ["layer_copper_missing"], "{out}");
    assert_eq!(
        diags(&out, "layer_copper_missing")[0]["resolve_with"],
        json!([{
            "arg": "layer_role",
            "value": "board.GM1=Copper:L1:Top",
            "cli": "--layer-role board.GM1=Copper:L1:Top",
            "mcp": {"layer_role": ["board.GM1=Copper:L1:Top"]},
        }]),
        "{out}"
    );
}

#[test]
fn inspect_layer_recognition_altium_gko_keeps_gm1_other() {
    let out = inspect(&[layer_recognition("altium-gko-gm1")]);
    assert_eq!(out["status"], "ok", "{out}");
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["source_path"], "altium-gko-gm1/board.GKO");
    assert_nothing_inferred(&out);
    assert_eq!(outline["width_nm"], 30_000_000);
    assert_eq!(outline["height_nm"], 20_000_000);

    assert_eq!(layer(&out, "altium-gko-gm1/board.GKO")["role"], "profile");
    let gm1 = layer(&out, "altium-gko-gm1/board.GM1");
    assert_eq!(gm1["role"], "other");
    assert_eq!(gm1["role_detail"], "altium:GM<n>");
    assert!(diags(&out, "layer_outline_multiple").is_empty());
    assert!(diags(&out, "layer_role_conflict").is_empty());
}

#[test]
fn inspect_layer_recognition_eagle9_default_cam() {
    let out = inspect(&[layer_recognition("eagle9-default")]);
    assert_eq!(out["status"], "ok", "{out}");
    let board = &out["data"]["board"];
    assert_eq!(board["copper_layer_count"], 2);
    assert_eq!(
        board["outline"]["source_path"],
        "eagle9-default/profile.gbr"
    );
    assert_eq!(board["outline"]["width_nm"], 40_000_000);
    assert_eq!(board["outline"]["height_nm"], 30_000_000);
    assert_eq!(board["holes"]["total_hits"], 2);

    for (path, role, detail) in [
        (
            "eagle9-default/copper_top.gbr",
            "copper_top",
            "eagle:copper_top",
        ),
        (
            "eagle9-default/copper_bottom.gbr",
            "copper_bottom",
            "eagle:copper_bottom",
        ),
        ("eagle9-default/profile.gbr", "profile", "eagle:profile"),
        (
            "eagle9-default/drill_1_16.xln",
            "drill",
            "eagle:drill_<a>_<b>",
        ),
    ] {
        let l = layer(&out, path);
        assert_eq!(l["role"], role, "{path}");
        assert_eq!(l["role_source"], "naming_rule", "{path}");
        assert_eq!(l["role_detail"], detail, "{path}");
    }
    assert!(diags(&out, "layer_role_unknown").is_empty(), "{out}");
    assert!(diags(&out, "layer_outline_missing").is_empty());
}

#[test]
fn inspect_layer_recognition_eagle9_dotted_names() {
    let out = inspect(&[layer_recognition("eagle9-dotted")]);
    assert_eq!(out["status"], "ok", "{out}");
    let board = &out["data"]["board"];
    assert_eq!(board["copper_layer_count"], 2);
    assert_eq!(
        board["outline"]["source_path"],
        "eagle9-dotted/tdr.boardoutline.ger"
    );
    assert_eq!(board["outline"]["width_nm"], 30_000_000);
    assert_eq!(board["outline"]["height_nm"], 25_000_000);
    assert_eq!(board["holes"]["total_hits"], 2);

    for (path, role, detail) in [
        (
            "eagle9-dotted/tdr.toplayer.ger",
            "copper_top",
            "eagle:toplayer",
        ),
        (
            "eagle9-dotted/tdr.bottomlayer.ger",
            "copper_bottom",
            "eagle:bottomlayer",
        ),
        (
            "eagle9-dotted/tdr.boardoutline.ger",
            "profile",
            "eagle:boardoutline",
        ),
        ("eagle9-dotted/tdr.drills.xln", "drill", "eagle:drills"),
    ] {
        let l = layer(&out, path);
        assert_eq!(l["role"], role, "{path}");
        assert_eq!(l["role_source"], "naming_rule", "{path}");
        assert_eq!(l["role_detail"], detail, "{path}");
    }
    assert!(diags(&out, "layer_role_unknown").is_empty(), "{out}");
}

/// 把 altium-gm1 样例复制到 dir/pkg，并写入 GeneralSpecs 为 general_specs 的 gbrjob。
fn gm1_pkg_with_job(dir: &Path, general_specs: &str) -> PathBuf {
    let pkg = dir.join("pkg");
    fs::create_dir(&pkg).expect("mkdir");
    for name in ["board.GTL", "board.GBL", "board.GM1"] {
        fs::copy(layer_recognition("altium-gm1").join(name), pkg.join(name)).expect("copy fixture");
    }
    write(
        &pkg,
        "board.gbrjob",
        &format!(
            "{{\n  \"Header\": {{\n    \"GenerationSoftware\": {{\"Vendor\": \"Test\", \"Application\": \"Test\", \"Version\": \"1\"}}\n  }},\n  \"GeneralSpecs\": {general_specs}\n}}\n"
        ),
    );
    pkg
}

/// gbrjob 未同时声明 SizeX 与 SizeY 时仍做 GM1 板框回退：outline 来自 GM1。
fn assert_gm1_fallback_with_job(general_specs: &str) {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = inspect(&[gm1_pkg_with_job(dir.path(), general_specs)]);
    assert_eq!(out["status"], "ok", "{general_specs}: {out}");
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["source"], "profile_layer", "{general_specs}: {out}");
    assert_eq!(outline["source_path"], "pkg/board.GM1", "{general_specs}");
    assert_eq!(
        layer(&out, "pkg/board.GM1")["role"],
        "profile",
        "{general_specs}"
    );
    assert!(
        diags(&out, "layer_outline_missing").is_empty(),
        "{general_specs}: {out}"
    );
}

#[test]
fn inspect_layer_recognition_gm1_job_without_size_falls_back() {
    assert_gm1_fallback_with_job("{}");
}

#[test]
fn inspect_layer_recognition_gm1_job_size_x_only_falls_back() {
    assert_gm1_fallback_with_job("{\"Size\": {\"X\": 50.0}}");
}

#[test]
fn inspect_layer_recognition_gm1_job_size_keeps_gbrjob_outline() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pkg = gm1_pkg_with_job(dir.path(), "{\"Size\": {\"X\": 50.0, \"Y\": 40.0}}");

    let out = inspect(&[pkg]);
    assert_eq!(out["status"], "ok", "{out}");
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["source"], "gbrjob");
    assert_nothing_inferred(&out);
    assert_eq!(outline["width_nm"], 50_000_000);
    assert_eq!(outline["height_nm"], 40_000_000);
    assert_eq!(layer(&out, "pkg/board.GM1")["role"], "other");
    assert!(diags(&out, "layer_role_conflict").is_empty(), "{out}");
}

/// kicad-style.zip（层数 2、孔数 10、status ok）加上给定的文件。
fn with_kicad(files: &[PathBuf]) -> Value {
    let mut inputs = vec![fixture("generated/packages/kicad-style.zip")];
    inputs.extend(files.iter().cloned());
    inspect(&inputs)
}

/// kicad-style.zip 自身的孔数、层数与 status 都不变，只有可信度可能不同。
fn assert_kicad_counts(out: &Value, trusted: bool, case: &str) {
    assert_eq!(out["status"], "ok", "{case}: {out}");
    let board = &out["data"]["board"];
    assert_eq!(board["copper_layer_count"], 2, "{case}");
    assert_eq!(board["holes"]["total_hits"], 10, "{case}");
    assert_eq!(board["holes"]["counts_trusted"], trusted, "{case}: {out}");
}

/// ingest_suspected_drill 所指的 path，按诊断顺序。
fn suspected_paths(out: &Value) -> Vec<&str> {
    diags(out, "ingest_suspected_drill")
        .iter()
        .map(|d| d["spans"][0]["path"].as_str().expect("path"))
        .collect()
}

/// 没有 M48 与 T 行的 Allegro 风格钻孔：`;` 注释、坐标行、M00 换刀、R 重复。
const TOOLLESS_DRILL: &str = "; plated\n%\nG90\nX001000Y002000\nM00\nR3X01Y00\nM30\n";

const BY_EXTENSION: &str = "its extension is used only for drill files";
const BY_CONTENT: &str = "it has lines of X/Y coordinates";

/// 格式未识别但扩展名或内容像钻孔的文件：孔数不可信，诊断指向该文件并说明原因。
#[test]
fn suspected_drill_makes_counts_untrusted() {
    let cases: [(&str, &str, &[&str]); 13] = [
        ("a.drl", TOOLLESS_DRILL, &[BY_EXTENSION, BY_CONTENT]),
        ("B.DRL", "\u{1}\0\u{2}\0binary", &[BY_EXTENSION]),
        ("zero.drl", "", &[BY_EXTENSION]),
        ("junk.xln", "plain text 1\n", &[BY_EXTENSION]),
        ("junk.exc", "plain text 2\n", &[BY_EXTENSION]),
        ("junk.ncd", "plain text 3\n", &[BY_EXTENSION]),
        ("junk.DRD", "plain text 4\n", &[BY_EXTENSION]),
        ("junk.tap", "plain text 5\n", &[BY_EXTENSION]),
        ("junk.ROU", "plain text 6\n", &[BY_EXTENSION]),
        ("junk.gbdrl", "plain text 7\n", &[BY_EXTENSION]),
        ("holes", "X1.5Y-2.5\nM30\n", &[BY_CONTENT]),
        ("prog.nc", "%\rG90\rX10Y20\rM30\r", &[BY_CONTENT]),
        // 没有文件头的 Gerber 钻孔数据
        (
            "holes.txt",
            "G01*\nT01*\nX00860Y00510D03*\nM02*\n",
            &[BY_CONTENT],
        ),
    ];
    for (name, text, reasons) in cases {
        let dir = tempfile::tempdir().expect("temp dir");
        let out = with_kicad(&[write(dir.path(), name, text)]);
        assert_kicad_counts(&out, false, name);
        assert_eq!(suspected_paths(&out), [name], "{out}");
        let diag = diags(&out, "ingest_suspected_drill")[0];
        assert_eq!(diag["affected_outputs"], json!([]), "{name}");
        let message = diag["message"].as_str().expect("message");
        assert!(
            message.contains("not included in the hole counts"),
            "{message}"
        );
        for reason in [BY_EXTENSION, BY_CONTENT] {
            assert_eq!(
                message.contains(reason),
                reasons.contains(&reason),
                "{name}: {message}"
            );
        }
        let unrecognized = diags(&out, "ingest_unrecognized_file");
        assert!(
            unrecognized.iter().any(|d| d["spans"][0]["path"] == name),
            "{name}: {out}"
        );
    }
}

/// pcb-gcode 输出的 G 代码：`G04` 是暂停，不是 Gerber 注释。
const G_CODE: &str = "( note )\nG20\nT01 M06\nG04 P0\nG00 X1.0 Y1.0\nX2.0Y2.0\nM30\n";

/// 反例：说明文字、BOM、钻孔报告、IPC-D-356、光绘等未识别的文件不算疑似钻孔。
#[test]
fn suspected_drill_ignores_other_files() {
    let cases = [
        ("README", "X1 crystal\nX1\nX1Y2 marker\n"),
        ("bom.csv", "X1,Crystal\nY1,Crystal\n"),
        ("report.txt", "Tool  Size  Count\nT1    0.3mm   120\n"),
        ("drill.txt", "Drill all holes from the top side.\n"),
        ("nc_param.txt", "FORMAT 2.4\nCOORDINATES ABSOLUTE\n"),
        ("notes.txt", ""),
        (
            "net.ipc",
            "P  UNITS CUST 0\n317GND  VIA  D0118PA00X+012500Y+009500X0236Y0000R000S0\n999\n",
        ),
        ("old.pho", "D10*\nX0100Y0100D03*\nM02*\n"),
        // 位号 T1、X1 不是选刀行与坐标行
        ("parts.txt", "T1   BSS138   10.0\nX1   32.768kHz   20.0\n"),
        ("cpl.csv", "T1,119.75,18.00,Top\nY1,123.10,18.70,Top\n"),
        // 已有 Excellon 孔时，pcb-gcode 的 .tap 是同一批孔的另一份
        ("etch.tap", G_CODE),
    ];
    assert_kicad_counts(&with_kicad(&[]), true, "kicad-style");
    for (name, text) in cases {
        let dir = tempfile::tempdir().expect("temp dir");
        let out = with_kicad(&[write(dir.path(), name, text)]);
        assert_kicad_counts(&out, true, name);
        assert!(suspected_paths(&out).is_empty(), "{name}: {out}");
        assert_eq!(diags(&out, "ingest_unrecognized_file").len(), 1, "{name}");
    }
}

/// 内容重复的文件只保留一份：扩展名要看全部拷贝，否则 0 字节的 z.drl 会随 README.txt 被忽略。
#[test]
fn suspected_drill_seen_through_duplicates() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = with_kicad(&[
        write(dir.path(), "README.txt", ""),
        write(dir.path(), "z.drl", ""),
    ]);
    assert_kicad_counts(&out, false, "README.txt + z.drl");
    assert_eq!(suspected_paths(&out), ["z.drl"], "{out}");

    let out = with_kicad(&[
        write(dir.path(), "a.drl", TOOLLESS_DRILL),
        write(dir.path(), "b.drl", TOOLLESS_DRILL),
    ]);
    assert_kicad_counts(&out, false, "two copies");
    assert_eq!(suspected_paths(&out), ["a.drl"], "{out}");
}

#[test]
fn suspected_drill_without_copper() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = inspect(&[write(dir.path(), "a.drl", TOOLLESS_DRILL)]);
    let holes = &out["data"]["board"]["holes"];
    assert_eq!(holes["total_hits"], 0, "{out}");
    assert_eq!(holes["counts_trusted"], false, "{out}");
    assert_eq!(suspected_paths(&out), ["a.drl"], "{out}");
    assert_eq!(diags(&out, "layer_copper_missing").len(), 1, "{out}");
}

/// 没有任何 Excellon 孔时，G 代码的 .tap 仍为疑似。
#[test]
fn suspected_drill_g_code_without_excellon() {
    let out = inspect_pkg(&[("drill.tap", G_CODE)]);
    assert_eq!(
        out["data"]["board"]["holes"]["counts_trusted"], false,
        "{out}"
    );
    assert_eq!(suspected_paths(&out), ["pkg/drill.tap"], "{out}");
}

/// 没有文件头、扩展名也不说明用途的钻孔文件，坐标带圆括号注释时仍识别为 Excellon，不会漏掉而没有提示。
#[test]
fn headless_drill_with_commented_coordinates_is_read() {
    for line in ["X5.0 (a)", "Y1.0X5.0 (a)", "X050000 Y010000 (a)"] {
        let text = format!("T01\n{line}\nM30\n");
        let out = inspect_pkg(&[("b.xln", READABLE_DRILL), ("holes.txt", &text)]);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], false, "{line}: {out}");
        assert_eq!(layer(&out, "pkg/holes.txt")["format"], "excellon", "{out}");
        assert_eq!(diags(&out, "excellon_format_undeclared").len(), 1, "{out}");
    }
}

/// Altium 的二进制 .DRL（合成内容）：格式未识别，内容判据不命中。
const BINARY_DRILL: &str = "\u{1}\0\u{2}\0EIA binary";

/// 只有文件头的 Excellon：识别得出格式，但没有孔也没有槽。
const HEADER_ONLY_DRILL: &str = "M48\nMETRIC\nT01C0.3\n%\nM30\n";

/// 只有一个槽、没有孔的 Excellon。
const SLOT_ONLY_DRILL: &str =
    "M48\nFMAT,2\nMETRIC\nT01C0.3\n%\nG90\nG05\nT01\nX1.0Y1.0G85X3.0Y1.0\nM30\n";

/// 按相对路径写出一个目录包，返回其 inspect 输出（path 以 `pkg/` 开头）。
fn inspect_pkg(files: &[(&str, &str)]) -> Value {
    inspect_pkg_with(files, &[])
}

/// 同 [`inspect_pkg`]，另给出覆盖参数（file, arg, value）。
fn inspect_pkg_with(files: &[(&str, &str)], overrides: &[(&str, &str, &str)]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("pkg");
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("create directory");
        fs::write(&path, text).expect("write test file");
    }
    let overrides: Vec<FileOverride> = overrides
        .iter()
        .map(|&(file, arg, value)| FileOverride {
            file: file.to_owned(),
            arg: arg.to_owned(),
            value: value.to_owned(),
        })
        .collect();
    serde_json::from_str(&inspect_text(&[root], &overrides)).expect("envelope is JSON")
}

/// 同一目录内主干同名的 .TXT 已给出同一批孔（Altium）：只凭扩展名命中的 .DRL 是它的副本，不算疑似。
#[test]
fn suspected_drill_skips_companion_copy() {
    let cases: [&[(&str, &str)]; 4] = [
        &[("Board.TXT", READABLE_DRILL), ("Board.DRL", BINARY_DRILL)],
        &[("board.txt", READABLE_DRILL), ("BOARD.drl", BINARY_DRILL)],
        &[
            ("nc/Board.TXT", READABLE_DRILL),
            ("nc/Board.DRL", BINARY_DRILL),
        ],
        // Board.TXT 与 A.TXT 内容相同而被丢弃：它的孔仍由 A.TXT 计入
        &[
            ("A.TXT", READABLE_DRILL),
            ("Board.TXT", READABLE_DRILL),
            ("Board.DRL", BINARY_DRILL),
        ],
    ];
    for files in cases {
        let out = inspect_pkg(files);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["total_hits"], 1, "{files:?}: {out}");
        assert_eq!(holes["counts_trusted"], true, "{files:?}: {out}");
        assert!(suspected_paths(&out).is_empty(), "{files:?}: {out}");
    }

    // 同一 zip 内的目录
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("board.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).expect("create zip"));
    for (name, text) in [
        ("nc/Board.TXT", READABLE_DRILL),
        ("nc/Board.DRL", BINARY_DRILL),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("start member");
        zip.write_all(text.as_bytes()).expect("write member");
    }
    zip.finish().expect("finish zip");
    let out = inspect(&[path]);
    let holes = &out["data"]["board"]["holes"];
    assert_eq!(holes["total_hits"], 1, "{out}");
    assert_eq!(holes["counts_trusted"], true, "{out}");
    assert!(suspected_paths(&out).is_empty(), "{out}");
}

/// 同名 Excellon 只有槽时同样已给出那批槽，.DRL 仍是副本。
#[test]
fn suspected_drill_skips_companion_with_only_slots() {
    let out = inspect_pkg(&[("B.TXT", SLOT_ONLY_DRILL), ("B.DRL", BINARY_DRILL)]);
    let holes = &out["data"]["board"]["holes"];
    assert_eq!(holes["total_hits"], 0, "{out}");
    assert_eq!(holes["total_slots"], 1, "{out}");
    assert_eq!(holes["counts_trusted"], true, "{out}");
    assert!(suspected_paths(&out).is_empty(), "{out}");
}

/// 同名 Excellon 没有孔也没有槽（包括它是另一份文件的重复拷贝）：.DRL 的孔没有计入，仍为疑似。
#[test]
fn suspected_drill_companion_without_holes_does_not_exempt() {
    let cases: [&[(&str, &str)]; 2] = [
        &[("B.TXT", HEADER_ONLY_DRILL), ("B.DRL", BINARY_DRILL)],
        &[
            ("A.TXT", HEADER_ONLY_DRILL),
            ("B.TXT", HEADER_ONLY_DRILL),
            ("B.DRL", BINARY_DRILL),
        ],
    ];
    for files in cases {
        let out = inspect_pkg(files);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["total_hits"], 0, "{files:?}: {out}");
        assert_eq!(holes["counts_trusted"], false, "{files:?}: {out}");
        assert_eq!(suspected_paths(&out), ["pkg/B.DRL"], "{files:?}: {out}");
    }
}

/// 主干或目录不同、同名文件不是 Excellon、内容判据命中、扩展名不是 .TXT 配 .DRL：仍为疑似。
#[test]
fn suspected_drill_companion_rule_is_narrow() {
    let copper = gerber(&["%TF.FileFunction,Copper,L1,Top*%"], &[(1_000_000, 0)]);
    let cases: [(&[(&str, &str)], &str); 8] = [
        (
            &[("Board.TXT", READABLE_DRILL), ("Other.DRL", BINARY_DRILL)],
            "pkg/Other.DRL",
        ),
        (
            &[
                ("a/Board.TXT", READABLE_DRILL),
                ("b/Board.DRL", BINARY_DRILL),
            ],
            "pkg/b/Board.DRL",
        ),
        (
            &[("Board.gbr", &copper), ("Board.DRL", BINARY_DRILL)],
            "pkg/Board.DRL",
        ),
        (
            &[("Board.TXT", "drill notes\n"), ("Board.DRL", BINARY_DRILL)],
            "pkg/Board.DRL",
        ),
        (
            &[("Board.TXT", READABLE_DRILL), ("Board.DRL", TOOLLESS_DRILL)],
            "pkg/Board.DRL",
        ),
        (
            &[("B.drl", READABLE_DRILL), ("B.rou", BINARY_DRILL)],
            "pkg/B.rou",
        ),
        (
            &[("B.xln", READABLE_DRILL), ("B.drl", BINARY_DRILL)],
            "pkg/B.drl",
        ),
        (
            &[("B.TXT", READABLE_DRILL), ("B.rou", BINARY_DRILL)],
            "pkg/B.rou",
        ),
    ];
    for (files, path) in cases {
        let out = inspect_pkg(files);
        assert_eq!(
            out["data"]["board"]["holes"]["counts_trusted"], false,
            "{files:?}: {out}"
        );
        assert_eq!(suspected_paths(&out), [path], "{files:?}: {out}");
    }
}

/// Altium 按孔型与镀铜拆分输出：Board.DRL 是全部 .TXT 的副本。后缀不在表中、主干或目录不同、没有计入任何孔的
/// .TXT 不算。
#[test]
fn suspected_drill_skips_altium_split_companions() {
    for (name, text, trusted) in [
        ("Board-RoundHoles.TXT", READABLE_DRILL, true),
        ("BOARD-RoundHoles-NonPlated.txt", READABLE_DRILL, true),
        ("Board-Plated.TXT", READABLE_DRILL, true),
        ("Board-SlotHoles.TXT", SLOT_ONLY_DRILL, true),
        ("Board-RectHoles.TXT", SLOT_ONLY_DRILL, true),
        ("Board-SquareHoles.TXT", READABLE_DRILL, true),
        ("Board-BoardEdgeRout.TXT", SLOT_ONLY_DRILL, true),
        ("Board-NPTH.TXT", READABLE_DRILL, false),
        ("Board2-Plated.TXT", READABLE_DRILL, false),
        ("Boardplated.TXT", READABLE_DRILL, false),
        ("nc/Board-Plated.TXT", READABLE_DRILL, false),
        ("Board-Plated.TXT", HEADER_ONLY_DRILL, false),
        ("Board-Plated.TXT", "drill notes\n", false),
    ] {
        let out = inspect_pkg(&[(name, text), ("Board.DRL", BINARY_DRILL)]);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], trusted, "{name}: {out}");
    }
}

/// 只有刀具表的 .drl（Eagle drill rack）与没有路由的 .rou（Allegro）没有孔：同一目录已有计入孔的 Excellon 时
/// 不算疑似。有路由的 .rou 按 Excellon 计入槽。截断的不可信。
#[test]
fn suspected_drill_skips_holeless_file_beside_drill() {
    let rack = "T01 0.0200in\r\nT02  1.00mm\r\n\r\n";
    let rou = ";HEADER:\r\n%\r\nG90\r\nF1\r\nM16\r\nG40\r\nM30\r\n";
    let noted = format!("{rou}; end\r\n%\r\n");
    let routed = "%\r\nG90\r\nG00X1Y1\r\nM15\r\nG01X2\r\nM16\r\nM30\r\n";
    let with_tool = routed.replace("G00X1Y1", "T01\r\nG00X1Y1");
    let cut_routed = with_tool.replace("M30\r\n", "");
    let plunge = "%\r\nG90\r\nM15\r\nM16\r\nM30\r\n";
    let cut_rou = ";HEADER:\r\n%\r\nG90\r\nF1\r\n";
    let cut_drl = ";T01 Holesize 1. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS \
                   Quantity = 3\r\n%\r\n";
    let late = format!("{}{plunge}", "; note\n".repeat(12_000));
    let cases: [(&[(&str, &str)], bool); 18] = [
        (&[("b-1-4.drl", READABLE_DRILL), ("b.rou", rou)], true),
        (&[("b-1-4.drl", READABLE_DRILL), ("b.rou", &noted)], true),
        (
            &[("b-1-4.drl", READABLE_DRILL), ("b.rou", &with_tool)],
            true,
        ),
        (
            &[("b-1-4.drl", READABLE_DRILL), ("b.rou", &cut_routed)],
            false,
        ),
        // 只有槽的文件不说明孔已计入
        (&[("b.rou", &with_tool), ("toollist.b.drl", rack)], false),
        (&[("a.xln", SLOT_ONLY_DRILL), ("b.rou", rou)], false),
        // 没有选刀
        (&[("b-1-4.drl", READABLE_DRILL), ("b.rou", routed)], false),
        (&[("b-1-4.drl", READABLE_DRILL), ("b.rou", plunge)], false),
        (&[("b-1-4.drl", READABLE_DRILL), ("b.rou", cut_rou)], false),
        (
            &[("b-1-4.drl", READABLE_DRILL), ("b-1-2.drl", cut_drl)],
            false,
        ),
        // 嗅探窗口之后的下刀
        (&[("b-1-4.drl", READABLE_DRILL), ("b.rou", &late)], false),
        (&[("b-1-4.drl", HEADER_ONLY_DRILL), ("b.rou", rou)], false),
        (&[("b.rou", rou)], false),
        (&[("b.drd", READABLE_DRILL), ("b.drl", rack)], true),
        (&[("b.xln", READABLE_DRILL), ("toollist.b.drl", rack)], true),
        (&[("b.drl", rack)], false),
        (&[("a/b.drd", READABLE_DRILL), ("b/b.drl", rack)], false),
        (
            &[("b.drd", READABLE_DRILL), ("b.drl", "T01 0.0200in\nX1\n")],
            false,
        ),
    ];
    for (files, trusted) in cases {
        let out = inspect_pkg(files);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], trusted, "{files:?}: {out}");
    }
}

/// X2 声明为 Plated 的 Gerber 钻孔层。
fn gerber_drill(body: &str) -> String {
    format!(
        "%TF.FileFunction,Plated,1,2,PTH,Drill*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
         %ADD10C,0.3*%\nD10*\n{body}M02*\n"
    )
}

/// 去掉 [`gerber_drill`] 的 X2 声明。
fn without_x2(text: &str) -> String {
    text.replacen("%TF.FileFunction,Plated,1,2,PTH,Drill*%\n", "", 1)
}

/// 与 READABLE_DRILL 同位的一个孔；MORE_HOLES 另有一个只在 Gerber 中的孔。
const SAME_HOLE: &str = "X1000000Y1000000D03*\n";
const MORE_HOLES: &str = "X1000000Y1000000D03*\nX5000000Y1000000D03*\n";

/// Gerber 格式的钻孔层（X2 Plated / NonPlated）：孔都在 Excellon 孔位上时是同一批孔，否则没有计入。
#[test]
fn gerber_drill_layer_holes_not_counted() {
    let same = gerber_drill(SAME_HOLE);
    let more = gerber_drill(MORE_HOLES);
    let slot = gerber_drill("X3000000Y1000000D02*\nX1000000Y1000000D01*\n");
    let empty = gerber_drill("");
    // 同 x 不同 y 的孔；擦除的图元不是孔；没有格式声明时几何不可用
    let above = gerber_drill("X1000000Y5000000D03*\n");
    let erased = gerber_drill("X1000000Y1000000D03*\n%LPC*%\nX5000000Y1000000D03*\n");
    let unreadable = same.replacen("%FSLAX46Y46*%\n", "", 1);
    let routed = "M48\nFMAT,2\nMETRIC\nT01C0.3\n%\nG90\nG05\nT01\nG00X1.0Y1.0\nM15\nG01X3.0Y1.0\n\
                  M16\nG05\nM30\n";
    let map = more.replace("Plated,1,2,PTH,Drill", "Drillmap");
    // 只有长孔的钻孔层，KiCad 6 与 Eagle 9 把末字段写成 Route
    let route = gerber_drill("X3000000Y1000000D02*\nX4000000Y1000000D01*\n")
        .replace("PTH,Drill", "PTH,Route");
    // Excellon 的孔不按坐标排序
    let unsorted = "M48\nMETRIC\nT1C0.3\n%\nT1\nX5.0Y1.0\nX3.0Y1.0\nX1.0Y1.0\nM30\n";
    // 没有 X2 或 X2 互相矛盾：角色未知，只凭扩展名
    let conflicting = format!("%TF.FileFunction,Soldermask,Top*%\n{same}");
    let (plain, plain_more) = (without_x2(&same), without_x2(&more));
    let cases: [(&[(&str, &str)], bool); 19] = [
        (&[("b.drl", &plain)], false),
        // 内容重复而只保留 a.gbr：扩展名要看全部拷贝
        (&[("a.gbr", &plain), ("b.drl", &plain)], false),
        (&[("b.drl", &conflicting)], false),
        (&[("b.gbr", &plain)], true),
        // 有 Excellon 孔时不看，即使有对不上的孔；只有槽时要看
        (&[("b.xln", READABLE_DRILL), ("b.drl", &plain_more)], true),
        (&[("b.xln", SLOT_ONLY_DRILL), ("b.drl", &plain_more)], false),
        (&[("b.drl", READABLE_DRILL), ("b-PTH.gbr", &same)], true),
        (&[("b.drl", READABLE_DRILL), ("b-PTH.gbr", &more)], false),
        (&[("b.drl", unsorted), ("b-PTH.gbr", &more)], true),
        (&[("b.drl", SLOT_ONLY_DRILL), ("b-PTH.gbr", &slot)], true),
        (&[("b.drl", HEADER_ONLY_DRILL), ("b-PTH.gbr", &same)], false),
        (&[("b-PTH.gbr", &same)], false),
        (&[("b-PTH.gbr", &empty)], true),
        (&[("b.drl", routed), ("b-PTH.gbr", &slot)], true),
        (&[("b.drl", READABLE_DRILL), ("b-PTH.gbr", &above)], false),
        (&[("b.drl", READABLE_DRILL), ("b-PTH.gbr", &erased)], true),
        (
            &[("b.drl", READABLE_DRILL), ("b-PTH.gbr", &unreadable)],
            false,
        ),
        (&[("b-map.gbr", &map)], true),
        (&[("b.drl", READABLE_DRILL), ("b-slots.gbr", &route)], false),
    ];
    for (files, trusted) in cases {
        let out = inspect_pkg(files);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], trusted, "{files:?}: {out}");
        assert_eq!(
            suspected_paths(&out).is_empty(),
            trusted,
            "{files:?}: {out}"
        );
    }
}

/// 只有一把刀 T1 的 Excellon；tool 为刀具定义，body 为 mm 坐标。
fn excellon(tool: &str, body: &str) -> String {
    format!("M48\nMETRIC\n{tool}\n%\nG90\nG05\nT1\n{body}M30\n")
}

/// 圆孔只占铣槽的一部分时槽没有计入；Excellon 的槽、路由或重叠的孔盖住图元时已计入。
#[test]
fn gerber_drill_slot_needs_covering_holes() {
    const PILOT: &str = "X1.3Y1.0\n";
    const G85: &str = "X1.0Y1.0G85X1.6Y1.0\n";
    const ROUTE: &str = "G00X1.0Y1.0\nM15\nG01X1.6Y1.0\nM16\nG05\n";
    // 宽 0.7 mm 的槽：直线、同形的 region、长槽、斜槽；圆孔
    let slot = "%ADD11C,0.7*%\nD11*\nX1000000Y1000000D02*\nX1600000Y1000000D01*\n";
    let lap = "G01*\nX1600000Y650000D01*\nG03X1600000Y1350000I0J350000D01*\n\
               G01X1000000Y1350000D01*\nG03X1000000Y650000I0J-350000D01*\n";
    let closed = |laps: &str| format!("G75*\nG36*\nX1000000Y650000D02*\n{laps}G01*\nG37*\n");
    // 同一圈画两遍时两种填充规则的结果不同
    let (region, twice) = (&closed(lap), &closed(&lap.repeat(2)));
    let long = "%ADD11C,0.7*%\nD11*\nX1000000Y1000000D02*\nX4000000Y1000000D01*\n";
    let slanted = "%ADD11C,0.7*%\nD11*\nX1000000Y1000000D02*\nX2000000Y2000000D01*\n";
    // 只比圆孔长 0.15 mm 的短槽
    let short = "%ADD11C,0.7*%\nD11*\nX1225000Y1000000D02*\nX1375000Y1000000D01*\n";
    let thin = "%ADD11C,0*%\nD11*\nX5000000Y1000000D02*\nX6000000Y1000000D01*\n";
    let circle = |d: &str| format!("%ADD11C,{d}*%\nD11*\nX1300000Y1000000D03*\n");
    let circles = ["0.7", "0.82", "0.6", "0.85"].map(circle);
    let [same, larger, smaller, too_large] = circles.each_ref().map(String::as_str);
    let chain = |pitch: usize| -> String {
        (1000..=1600)
            .step_by(pitch)
            .map(|x| format!("X{}.{:03}Y1.0\n", x / 1000, x % 1000))
            .collect()
    };
    let (dense, sparse) = (chain(300), chain(600));
    let cases: [(&str, &str, &str, bool); 26] = [
        (slot, "T1C0.7", PILOT, false),
        (region, "T1C0.7", PILOT, false),
        (twice, "T1C0.7", PILOT, false),
        // 两端都有圆孔，中间没有
        (long, "T1C0.7", "X1.0Y1.0\nX4.0Y1.0\n", false),
        (slanted, "T1C0.7", "X1.5Y1.5\n", false),
        (short, "T1C0.7", PILOT, false),
        (slot, "T1C0.7", G85, true),
        (region, "T1C0.7", G85, true),
        (twice, "T1C0.7", G85, true),
        (slot, "T1C0.7", &format!("{PILOT}{G85}"), true),
        (slot, "T1C0.7", ROUTE, true),
        (region, "T1C0.7", ROUTE, true),
        (slanted, "T1C0.7", "X2.0Y2.0G85X1.0Y1.0\n", true),
        // 细的刀走同一条路，槽宽没有铣出来
        (slot, "T1C0.4", ROUTE, false),
        // 重叠的孔：孔距 0.3 mm 时边上最多剩 0.03 mm，0.6 mm 时 0.11 mm
        (slot, "T1C0.7", &dense, true),
        (slot, "T1C0.7", &sparse, false),
        // 孔径与孔心略有差别
        (same, "T1C0.7", "X1.305Y1.0\n", true),
        (larger, "T1C0.7", "X1.305Y1.0\n", true),
        (smaller, "T1C0.7", "X1.305Y1.0\n", true),
        (too_large, "T1C0.7", PILOT, false),
        // 线宽为 0 的槽没有面积，附近也没有 Excellon 孔
        (thin, "T1C0.7", PILOT, false),
        // 刀径未知：按图元的宽度看待，只比较位置
        (same, "T2C0.7", PILOT, true),
        (slot, "T2C0.7", ROUTE, true),
        (slot, "T2C0.7", PILOT, false),
        (region, "T2C0.7", G85, true),
        (region, "T2C0.7", PILOT, false),
    ];
    for (gerber, tool, body, trusted) in cases {
        let milling = gerber_drill(gerber).replace("PTH,Drill", "PTH,Route");
        let drill = excellon(tool, body);
        let out = inspect_pkg(&[("b.drl", &drill), ("milling.gbr", &milling)]);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(
            holes["counts_trusted"], trusted,
            "{gerber} {tool} {body}: {out}"
        );
        let named: &[&str] = if trusted { &[] } else { &["pkg/milling.gbr"] };
        assert_eq!(suspected_paths(&out), named, "{gerber} {tool} {body}");
    }
}

/// 板内开口：Altium 把同一个 region 写进板框层与 NPTH 钻孔层，由板框给出，不是漏读的孔；镀铜的、板框层没有的或
/// 只是落在板框 region 内的仍没有计入。
#[test]
fn gerber_drill_region_given_by_profile() {
    let square = |x0: i64, x1: i64| {
        format!(
            "G36*\nX{x0}Y{x0}D02*\nX{x1}Y{x0}D01*\nX{x1}Y{x1}D01*\nX{x0}Y{x1}D01*\n\
             X{x0}Y{x0}D01*\nG37*\n"
        )
    };
    let (cutout, board) = (square(500_000, 3_000_000), square(500_000, 9_000_000));
    let plated = gerber_drill(&cutout);
    let bare = plated.replace("Plated,1,2,PTH", "NonPlated,1,2,NPTH");
    let profile = |body: &str| {
        plated
            .replace("Plated,1,2,PTH,Drill", "Profile,NP")
            .replace(&cutout, body)
    };
    let (same, whole) = (profile(&cutout), profile(&board));
    for (drill, outline, trusted) in [
        (&bare, &same, true),
        (&plated, &same, false),
        (&bare, &whole, false),
    ] {
        let out = inspect_pkg(&[
            ("b.drl", READABLE_DRILL),
            ("b-drill.gbr", drill),
            ("b-edge.gbr", outline),
        ]);
        assert_eq!(layer(&out, "pkg/b-edge.gbr")["role"], "profile", "{out}");
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], trusted, "{drill} {outline}: {out}");
    }
}

/// 没有 X2 的 Gerber 钻孔层凭厂商的文件名辨认：Altium 的 `_PTH_Drill`，DesignSpark 的 Gerber Drill Data。
#[test]
fn gerber_drill_layer_named_by_vendor() {
    type Files<'a> = &'a [(&'a str, &'a str)];
    let (same, more) = (gerber_drill(SAME_HOLE), gerber_drill(MORE_HOLES));
    let (same, more) = (without_x2(&same), without_x2(&more));
    let spark = format!("G04 DesignSpark PCB Gerber Version 0.0 Build 0000*\n{same}");
    let data = "b - Gerber Drill Data - [Through Hole].gbr";
    let ident = "b - Drill Ident Drawing - [Through Hole].gbr";
    let cases: [(Files, &str, &str, bool); 8] = [
        (
            &[("b_pth_drill.gbr", &same)],
            "b_pth_drill.gbr",
            "drill",
            false,
        ),
        (
            &[("b.xln", READABLE_DRILL), ("b_npth_drill.gbr", &same)],
            "b_npth_drill.gbr",
            "drill",
            true,
        ),
        (
            &[("b.xln", READABLE_DRILL), ("b_pth_drill.gbr", &more)],
            "b_pth_drill.gbr",
            "drill",
            false,
        ),
        (
            &[("b_drillmap_1.gbr", &same)],
            "b_drillmap_1.gbr",
            "unknown",
            true,
        ),
        (&[(data, &spark)], data, "drill", false),
        (&[(data, &same)], data, "unknown", true),
        (&[(ident, &spark)], ident, "unknown", true),
        // 规则只用于 Gerber 内容
        (
            &[("b_pth_drill.gbr", READABLE_DRILL)],
            "b_pth_drill.gbr",
            "unknown",
            true,
        ),
    ];
    for (files, name, role, trusted) in cases {
        let out = inspect_pkg(files);
        assert_eq!(layer(&out, &format!("pkg/{name}"))["role"], role, "{out}");
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], trusted, "{files:?}: {out}");
    }
}

/// layer_role 决定 Gerber 文件是否为钻孔层：指定为 Other 后不看，指定为 Plated 后按孔位判断。
#[test]
fn gerber_drill_role_follows_layer_role() {
    type Files<'a> = &'a [(&'a str, &'a str)];
    let more = gerber_drill(MORE_HOLES);
    let (plain_same, plain_more) = (without_x2(&gerber_drill(SAME_HOLE)), without_x2(&more));
    let cases: [(Files, (&str, &str), bool, bool); 5] = [
        (&[("b-PTH.gbr", &more)], ("b-PTH.gbr", "Other"), false, true),
        (&[("b.drl", &plain_more)], ("b.drl", "Other"), false, true),
        (
            &[("b.gbr", &plain_more)],
            ("b.gbr", "Plated:1:2:PTH"),
            true,
            false,
        ),
        (
            &[("a.drl", READABLE_DRILL), ("b.gbr", &plain_more)],
            ("b.gbr", "Plated:1:2:PTH"),
            true,
            false,
        ),
        (
            &[("a.drl", READABLE_DRILL), ("b.gbr", &plain_same)],
            ("b.gbr", "Plated:1:2:PTH"),
            true,
            true,
        ),
    ];
    for (files, (name, role), before, after) in cases {
        let path = format!("pkg/{name}");
        for (overrides, trusted) in [
            (&[][..], before),
            (&[(path.as_str(), "layer_role", role)][..], after),
        ] {
            let out = inspect_pkg_with(files, overrides);
            let holes = &out["data"]["board"]["holes"];
            assert_eq!(
                holes["counts_trusted"], trusted,
                "{name} {overrides:?}: {out}"
            );
        }
    }
}

/// gbrjob 声明为 Plated 的 Gerber 层与 X2 声明的相同。
#[test]
fn gerber_drill_layer_declared_by_job() {
    let job = r#"{"Header": {"GenerationSoftware": {"Vendor": "V", "Application": "A"}},
        "FilesAttributes": [{"Path": "b.gbr", "FileFunction": "Plated,1,2,PTH"}]}"#;
    for (body, trusted) in [(SAME_HOLE, true), (MORE_HOLES, false)] {
        let plain = without_x2(&gerber_drill(body));
        let out = inspect_pkg(&[
            ("a.drl", READABLE_DRILL),
            ("b.gbr", &plain),
            ("b.gbrjob", job),
        ]);
        let layer = layer(&out, "pkg/b.gbr");
        assert_eq!(layer["role_source"], "gbrjob", "{out}");
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["counts_trusted"], trusted, "{out}");
        assert_eq!(suspected_paths(&out).is_empty(), trusted, "{out}");
    }
}

/// 跳过的符号链接，扩展名为钻孔专用：孔没有计入；.txt 与铜层名的链接不算钻孔。
#[cfg(unix)]
#[test]
fn skipped_symlink_named_as_drill_makes_counts_untrusted() {
    for (link, trusted) in [
        ("b-NPTH.drl", false),
        ("b.XLN", false),
        ("a.DRL", true),
        ("notes.txt", true),
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("pkg");
        fs::create_dir_all(&root).expect("create directory");
        let target = write(&root, "a.txt", READABLE_DRILL);
        std::os::unix::fs::symlink(&target, root.join(link)).expect("symlink");
        let out = inspect(&[root]);
        let holes = &out["data"]["board"]["holes"];
        assert_eq!(holes["total_hits"], 1, "{link}: {out}");
        assert_eq!(holes["counts_trusted"], trusted, "{link}: {out}");
    }
}

/// total_slots = G85 槽 + 路由槽，按 tool 与整板分别给出。
#[test]
fn slots_split_into_g85_and_routed() {
    let text = "M48\nFMAT,2\nMETRIC\nT01C0.5\n%\nG90\nG05\nT01\nX1.0Y1.0G85X3.0Y1.0\n\
                X1.0Y2.0G85X3.0Y2.0\nG00X5.0Y1.0\nM15\nG01X7.0Y1.0\nM16\nG05\nM30\n";
    let out = inspect_pkg(&[("b.drl", text)]);
    let holes = &out["data"]["board"]["holes"];
    let tool = &out["data"]["layers"][0]["drill"]["tools"][0];
    for counts in [holes, tool] {
        assert_eq!(counts["g85_slots"], 2, "{out}");
        assert_eq!(counts["routed_slots"], 1, "{out}");
    }
    assert_eq!(holes["total_slots"], 3, "{out}");
    assert_eq!(tool["slots"], 3, "{out}");
}
