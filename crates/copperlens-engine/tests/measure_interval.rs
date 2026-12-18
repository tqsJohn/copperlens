//! measure 区间与阻断正确性回归：布尔路径双侧放宽（COR-001）、图元对路径按精确直线边判定接触
//! （COR-002）、tool 直径 Blocked 与被拒绝铜层阻断 annular_ring（COR-003）、输出三态 Known /
//! NotApplicable / Blocked（ARCH-008）。辅助函数与 tests/measure.rs 同名同实现。所有者：TASK-004

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::measure::run;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{MeasureKind, MeasureRequest};
use serde_json::{json, Value};
use tempfile::TempDir;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

/// measure 的紧凑 JSON 文本（CLI --json 的 stdout）。
fn measure_text(inputs: &[PathBuf], overrides: &[FileOverride], only: &[MeasureKind]) -> String {
    let out = run(&MeasureRequest {
        inputs: inputs.to_vec(),
        overrides: overrides.to_vec(),
        only: if only.is_empty() {
            MeasureKind::ALL.to_vec()
        } else {
            only.to_vec()
        },
        layer: Vec::new(),
    })
    .expect("measure succeeds");
    success_json("measure", out).expect("envelope serializes")
}

fn measure(inputs: &[PathBuf]) -> Value {
    serde_json::from_str(&measure_text(inputs, &[], &[])).expect("envelope is JSON")
}

fn layer(out: &Value) -> &Value {
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 1, "{out}");
    &layers[0]
}

fn diags<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

fn interval(v: &Value) -> (i64, i64, i64) {
    let n = |k: &str| {
        v[k].as_i64()
            .unwrap_or_else(|| panic!("{k} is an integer: {v}"))
    };
    (n("lower"), n("value"), n("upper"))
}

/// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
fn copper(body: &str) -> String {
    format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n")
}

/// 闭合矩形 region（nm）。
fn region(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
    format!(
        "G36*\nX{x0}Y{y0}D02*\nX{x1}Y{y0}D01*\nX{x1}Y{y1}D01*\nX{x0}Y{y1}D01*\nX{x0}Y{y0}D01*\nG37*\n"
    )
}

/// KiCad 风格的 Excellon（metric、带小数点坐标）；attr 为 TF.FileFunction 注释的取值。
fn drill(attr: Option<&str>, tools: &[(u32, &str)], hits: &[(u32, &str)]) -> String {
    let mut text = String::from("M48\n;FORMAT={-:-/ absolute / metric / decimal}\n");
    if let Some(attr) = attr {
        text.push_str(&format!("; #@! TF.FileFunction,{attr}\n"));
    }
    text.push_str("FMAT,2\nMETRIC\n");
    for (t, d) in tools {
        text.push_str(&format!("T{t:02}C{d}\n"));
    }
    text.push_str("%\nG90\nG05\n");
    for (t, at) in hits {
        text.push_str(&format!("T{t:02}\n{at}\n"));
    }
    text.push_str("M30\n");
    text
}

// ---------------------------------------------------------------------------
// 输入（不变量测试复用全部输入）

/// region：x0..x1 × 0..1 mm，顶边换成逆时针半圆弧（x1 → x0）。
fn arc_top_region(x0: i64, x1: i64) -> String {
    let r = (x1 - x0) / 2;
    format!(
        "G36*\nX{x0}Y0D02*\nG01*\nX{x1}Y0D01*\nX{x1}Y1000000D01*\nG03*\nX{x0}Y1000000I-{r}J0D01*\nG01*\nX{x0}Y0D01*\nG37*\n"
    )
}

/// 只由两段逆时针半圆弧组成的整圆 region（圆心 (cx, 0)，半径 r，nm）。
fn arc_circle_region(cx: i64, r: i64) -> String {
    let (right, left) = (cx + r, cx - r);
    format!("G36*\nX{right}Y0D02*\nG03*\nX{left}Y0I-{r}J0D01*\nX{right}Y0I{r}J0D01*\nG01*\nG37*\n")
}

/// COR-001：Dark C1.0X0.658（带孔圆）与同心 C0.168，真实间隙 329000 − 84000 = 245000 nm。
fn dark_group_with_hole(dir: &Path) -> Vec<PathBuf> {
    let body = "%ADD10C,1.0X0.658*%\n%ADD11C,0.168*%\nD10*\nX0Y0D03*\nD11*\nX0Y0D03*\n";
    vec![write(dir, "dark-hole.gbr", &copper(body))]
}

/// COR-001 镜像：Dark 4 mm 见方 region，LPC flash C1.0X0.658 位于中心；真实间隙 500000 − 329000 =
/// 171000 nm。
fn clear_group_with_hole(dir: &Path) -> Vec<PathBuf> {
    let body = format!(
        "{}%LPC*%\n%ADD10C,1.0X0.658*%\nD10*\nX2000000Y2000000D03*\n",
        region(0, 0, 4_000_000, 4_000_000)
    );
    vec![write(dir, "clear-hole.gbr", &copper(&body))]
}

/// COR-002：A / B 共用 x = 1 mm 的直线边、顶边都是半圆弧；C 在 5..6 mm。真实线距 3 mm。
fn abutting_arc_regions(dir: &Path) -> Vec<PathBuf> {
    let body = format!(
        "G75*\n{}{}{}",
        arc_top_region(0, 1_000_000),
        arc_top_region(1_000_000, 2_000_000),
        region(5_000_000, 0, 6_000_000, 1_000_000)
    );
    vec![write(dir, "abut.gbr", &copper(&body))]
}

/// 两个纯圆弧整圆 region 相切于 (1 mm, 0)。
fn tangent_arc_regions(dir: &Path) -> Vec<PathBuf> {
    let body = format!(
        "G75*\n{}{}",
        arc_circle_region(0, 1_000_000),
        arc_circle_region(2_000_000, 1_000_000)
    );
    vec![write(dir, "tangent.gbr", &copper(&body))]
}

/// 相切的两圆加远处正方形（x = 6..7 mm、y = −0.5..0.5 mm）：真实最小线距 3 mm。
fn tangent_arc_regions_and_square(dir: &Path) -> Vec<PathBuf> {
    let body = format!(
        "G75*\n{}{}{}",
        arc_circle_region(0, 1_000_000),
        arc_circle_region(2_000_000, 1_000_000),
        region(6_000_000, -500_000, 7_000_000, 500_000)
    );
    vec![write(dir, "tangent-square.gbr", &copper(&body))]
}

/// 焊盘 C1.0 在 (0,0)、C0.5 在 (5 mm, 0)；T01C0.300 打在 (0,0)，未定义的 T02 打在 (5 mm, 0)。
fn undefined_tool(dir: &Path, attr: &str) -> Vec<PathBuf> {
    let pad = write(
        dir,
        "pad.gbr",
        &copper("%ADD10C,1*%\n%ADD11C,0.5*%\nD10*\nX0Y0D03*\nD11*\nX5000000Y0D03*\n"),
    );
    let holes = write(
        dir,
        "holes.drl",
        &drill(
            Some(attr),
            &[(1, "0.300")],
            &[(1, "X0.0Y0.0"), (2, "X5.0Y0.0")],
        ),
    );
    vec![pad, holes]
}

fn undefined_tool_plated(dir: &Path) -> Vec<PathBuf> {
    undefined_tool(dir, "Plated,1,2,PTH")
}

fn undefined_tool_nonplated(dir: &Path) -> Vec<PathBuf> {
    undefined_tool(dir, "NonPlated,1,2,NPTH")
}

/// 一个 %IPNEG 铜层（L2 Bot）、一个正常铜层（L1 Top），加镀铜钻孔。
fn rejected_layer_with_plated_holes(dir: &Path) -> Vec<PathBuf> {
    let top = write(dir, "top.gbr", &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n"));
    let bottom_text = copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n")
        .replacen("Copper,L1,Top", "Copper,L2,Bot", 1)
        .replacen("%MOMM*%", "%MOMM*%\n%IPNEG*%", 1);
    let bottom = write(dir, "bottom.gbr", &bottom_text);
    let holes = write(
        dir,
        "pth.drl",
        &drill(Some("Plated,1,2,PTH"), &[(1, "0.400")], &[(1, "X0.0Y0.0")]),
    );
    vec![top, bottom, holes]
}

/// 只有 flash 的铜层。
fn flash_only(dir: &Path) -> Vec<PathBuf> {
    vec![write(
        dir,
        "flash.gbr",
        &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\nX3000000Y0D03*\n"),
    )]
}

/// 单个 region。
fn single_island(dir: &Path) -> Vec<PathBuf> {
    vec![write(
        dir,
        "single.gbr",
        &copper(&region(0, 0, 1_000_000, 1_000_000)),
    )]
}

type Case = fn(&Path) -> Vec<PathBuf>;

/// 本文件的全部输入。
const CASES: &[Case] = &[
    dark_group_with_hole,
    clear_group_with_hole,
    abutting_arc_regions,
    tangent_arc_regions,
    tangent_arc_regions_and_square,
    undefined_tool_plated,
    undefined_tool_nonplated,
    rejected_layer_with_plated_holes,
    flash_only,
    single_island,
];

/// 6 个 measure-* golden 的输入。
const GOLDEN_INPUTS: &[&str] = &[
    "generated/packages/kicad-style",
    "generated/packages/altium-style",
    "handwritten/negative/gerber-ipneg.gbr",
    "handwritten/negative/gerber-invalid-region.gbr",
    "handwritten/negative/gerber-missing-fs.gbr",
    "handwritten/negative/excellon-headless.drl",
];

fn run_case(case: Case) -> Value {
    let dir = scratch();
    measure(&case(dir.path()))
}

/// 被某条诊断的 affected_outputs 登记的路径。
fn blocked_outputs(out: &Value) -> Vec<&str> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .flat_map(|d| d["affected_outputs"].as_array().expect("affected_outputs"))
        .map(|o| o.as_str().expect("output path"))
        .collect()
}

/// 三态不变量：null 字段有阻断诊断登记其路径；not_applicable 对象只有这一个键，且原因合法。
fn check_three_states(out: &Value) {
    let blocked = blocked_outputs(out);
    let check = |v: &Value, output: String| {
        if v.is_null() {
            assert!(
                blocked.contains(&output.as_str()),
                "{output} is null without a blocking diagnostic: {out}"
            );
        } else if let Some(reason) = v.get("not_applicable") {
            assert_eq!(v.as_object().map(|m| m.len()), Some(1), "{output}: {v}");
            assert!(
                [
                    "no_round_draws",
                    "fewer_than_two_islands",
                    "no_measured_holes"
                ]
                .contains(&reason.as_str().expect("reason")),
                "{output}: {v}"
            );
        } else {
            assert!(v.is_object(), "{output}: {v}");
        }
    };
    let data = &out["data"];
    for l in data["layers"].as_array().expect("layers") {
        let path = l["path"].as_str().expect("path");
        for field in ["copper_area", "min_width", "min_spacing"] {
            if let Some(v) = l.get(field) {
                check(v, format!("layer:{path}/{field}"));
            }
        }
    }
    let Some(ring) = data.get("annular_ring") else {
        return;
    };
    check(ring, "board:board/annular_ring".to_owned());
    if ring.is_null() {
        return;
    }
    check(
        &ring["plated"],
        "board:board/annular_ring/plated".to_owned(),
    );
    check(
        &ring["unknown_plating"],
        "board:board/annular_ring/unknown_plating".to_owned(),
    );
    for p in ring["per_layer"].as_array().expect("per_layer") {
        let path = p["path"].as_str().expect("path");
        check(&p["min"], format!("layer:{path}/annular_ring"));
    }
}

// ---------------------------------------------------------------------------
// COR-001

#[test]
fn spacing_boolean_dark_group_with_hole_contains_truth() {
    let out = run_case(dark_group_with_hole);
    let spacing = &layer(&out)["min_spacing"];
    let (lower, _, upper) = interval(spacing);
    assert!(lower <= 245_000 && 245_000 <= upper, "{out}");
    assert_eq!(spacing["method"], "boolean_e6");
    assert_eq!(spacing["bound_kind"], "empirical");
}

#[test]
fn spacing_boolean_clear_group_with_hole_contains_truth() {
    let out = run_case(clear_group_with_hole);
    let spacing = &layer(&out)["min_spacing"];
    let (lower, _, upper) = interval(spacing);
    assert!(lower <= 171_000 && 171_000 <= upper, "{out}");
    assert_eq!(spacing["method"], "boolean_e6");
}

// ---------------------------------------------------------------------------
// COR-002

#[test]
fn spacing_abutting_arc_regions_merge_by_exact_edge() {
    let out = run_case(abutting_arc_regions);
    let spacing = &layer(&out)["min_spacing"];
    let (lower, value, upper) = interval(spacing);
    assert_eq!(value, 3_000_000, "{out}");
    assert!(lower <= 3_000_000 && 3_000_000 <= upper, "{out}");
    assert_eq!(spacing["bound_kind"], "proven");
    assert_eq!(spacing["method"], "polygon_e6");
    assert_eq!(spacing["uncertain"], false);
}

#[test]
fn spacing_tangent_arc_regions_blocked_contact_undecided() {
    let out = run_case(tangent_arc_regions);
    assert!(layer(&out)["min_spacing"].is_null(), "{out}");
    let d = diags(&out, "measure_spacing_contact_undecided");
    assert_eq!(d.len(), 1, "{out}");
    assert_eq!(d[0]["severity"], "degraded");
    assert_eq!(
        d[0]["affected_outputs"],
        json!(["layer:tangent.gbr/min_spacing"])
    );
}

#[test]
fn spacing_undecided_pair_excluded_from_upper_bound() {
    let out = run_case(tangent_arc_regions_and_square);
    let spacing = &layer(&out)["min_spacing"];
    let (lower, _, upper) = interval(spacing);
    assert_eq!(lower, 0, "{out}");
    assert!((3_000_000..=3_001_000).contains(&upper), "{out}");
    assert_eq!(spacing["bound_kind"], "proven");
    assert!(diags(&out, "measure_spacing_contact_undecided").is_empty());
}

// ---------------------------------------------------------------------------
// COR-003

#[test]
fn annular_tool_diameter_blocked_blocks_annular_ring() {
    let out = run_case(undefined_tool_plated);
    assert!(out["data"]["annular_ring"].is_null(), "{out}");
    let d = diags(&out, "measure_annular_tool_diameter_blocked");
    assert_eq!(d.len(), 1, "{out}");
    assert_eq!(
        d[0]["affected_outputs"],
        json!(["board:board/annular_ring"])
    );
    let upstream = diags(&out, "excellon_tool_undefined");
    assert_eq!(upstream.len(), 1, "{out}");
    let id = upstream[0]["id"].as_str().expect("id");
    let message = d[0]["message"].as_str().expect("message");
    assert!(message.contains(id), "{message} does not cite {id}");
}

#[test]
fn annular_nonplated_tool_diameter_blocked_counts_excluded() {
    let out = run_case(undefined_tool_nonplated);
    assert!(!out["data"]["annular_ring"].is_null(), "{out}");
    assert_eq!(out["data"]["excluded"]["nonplated_holes"], 2, "{out}");
    assert!(diags(&out, "measure_annular_tool_diameter_blocked").is_empty());
}

#[test]
fn annular_rejected_copper_layer_blocks_board_minimum() {
    let out = run_case(rejected_layer_with_plated_holes);
    let ring = &out["data"]["annular_ring"];
    assert!(ring["plated"].is_null(), "{out}");
    let d = diags(&out, "measure_image_polarity_negative");
    assert_eq!(d.len(), 1, "{out}");
    let affected = d[0]["affected_outputs"].as_array().expect("affected");
    assert!(
        affected.contains(&Value::from("board:board/annular_ring/plated")),
        "{out}"
    );
    assert!(affected.contains(&Value::from("layer:bottom.gbr/annular_ring")));
    // 正常层仍出数
    let top = ring["per_layer"]
        .as_array()
        .expect("per_layer")
        .iter()
        .find(|p| p["path"] == "top.gbr")
        .expect("top layer");
    assert_eq!(top["min"]["value"], 300_000, "{out}");
}

// ---------------------------------------------------------------------------
// ARCH-008

#[test]
fn not_applicable_min_width_flash_only_layer() {
    let out = run_case(flash_only);
    let l = layer(&out);
    assert_eq!(
        l["min_width"],
        json!({"not_applicable": "no_round_draws"}),
        "{out}"
    );
    assert_eq!(
        out["data"]["annular_ring"]["per_layer"][0]["min"],
        json!({"not_applicable": "no_measured_holes"})
    );
    assert!(
        !blocked_outputs(&out).contains(&"layer:flash.gbr/min_width"),
        "{out}"
    );
}

#[test]
fn not_applicable_min_spacing_single_island() {
    let out = run_case(single_island);
    assert_eq!(
        layer(&out)["min_spacing"],
        json!({"not_applicable": "fewer_than_two_islands"}),
        "{out}"
    );
    let info = diags(&out, "measure_spacing_not_applicable");
    assert_eq!(info.len(), 1, "{out}");
    assert_eq!(info[0]["severity"], "info");
}

#[test]
fn unrequested_fields_are_omitted_not_null() {
    let dir = scratch();
    let text = measure_text(&flash_only(dir.path()), &[], &[MeasureKind::CopperArea]);
    let out: Value = serde_json::from_str(&text).expect("envelope is JSON");
    let l = layer(&out).as_object().expect("layer object");
    assert!(l.contains_key("copper_area"), "{out}");
    assert!(!l.contains_key("min_width"), "{out}");
    assert!(!l.contains_key("min_spacing"), "{out}");
    let data = out["data"].as_object().expect("data object");
    assert!(!data.contains_key("annular_ring"), "{out}");
}

#[test]
fn every_null_measure_field_has_blocking_diagnostic() {
    for rel in GOLDEN_INPUTS {
        check_three_states(&measure(&[fixture(rel)]));
    }
    for &case in CASES {
        check_three_states(&run_case(case));
    }
}
