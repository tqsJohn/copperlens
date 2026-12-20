//! measure 集成测试：copper_area（含证书分支）、min_width、min_spacing（解析 / 布尔路径）、
//! annular_ring、uncertain 判定与拒绝出数（AC2 / AC4）。输出经 success_json 序列化后按 JSON 检查
//! （与 CLI --json 相同）；面积等 RawValue 数字按原始文本检查，不经浮点。所有者：TASK-016

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::load::load_board;
use copperlens_engine::measure::area::{area_interval, assemble, Composition};
use copperlens_engine::measure::certificate::certify;
use copperlens_engine::measure::config::{AREA_BOUND_KIND, D_EMP_NM};
use copperlens_engine::measure::run;
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
use copperlens_geom::expand::{expand_layer, ExpandBudget, Item};
use copperlens_geom::polygon::ScaledShape;
use copperlens_model::board::LayerContent;
use copperlens_model::interval::BoundKind;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{MeasureKind, MeasureRequest};
use serde_json::Value;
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

fn resolve_args(d: &Value) -> Vec<&str> {
    d["resolve_with"]
        .as_array()
        .expect("resolve_with")
        .iter()
        .map(|r| r["arg"].as_str().expect("arg"))
        .collect()
}

fn interval(v: &Value) -> (i64, i64, i64) {
    let n = |k: &str| {
        v[k].as_i64()
            .unwrap_or_else(|| panic!("{k} is an integer: {v}"))
    };
    (n("lower"), n("value"), n("upper"))
}

/// “没有可测孔”的不适用对象。
fn no_measured_holes() -> Value {
    serde_json::json!({ "not_applicable": "no_measured_holes" })
}

fn reasons(v: &Value) -> Vec<&str> {
    v["uncertain_reasons"]
        .as_array()
        .expect("uncertain_reasons")
        .iter()
        .map(|r| r.as_str().expect("reason"))
        .collect()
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

/// 原始 JSON 文本中第 n 个 `"area_mm2":{...}` 的 value / lower / upper 文本与 bound_kind。
fn area_texts(text: &str) -> Vec<[String; 4]> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("\"area_mm2\":{") {
        rest = &rest[at + "\"area_mm2\":{".len()..];
        let body = &rest[..rest.find('}').expect("object end")];
        let field = |key: &str| {
            let start = body.find(&format!("\"{key}\":")).expect("field") + key.len() + 3;
            let end = body[start..].find(',').map_or(body.len(), |e| start + e);
            body[start..end].trim_matches('"').to_owned()
        };
        out.push([
            field("value"),
            field("lower"),
            field("upper"),
            field("bound_kind"),
        ]);
    }
    out
}

/// `-?[0-9]+\.[0-9]{6}`。
fn six_decimals(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    match digits.split_once('.') {
        Some((int, frac)) => {
            !int.is_empty()
                && int.bytes().all(|b| b.is_ascii_digit())
                && frac.len() == 6
                && frac.bytes().all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

/// 6 位小数文本 → µm² 整数。
fn um2(text: &str) -> i64 {
    assert!(six_decimals(text), "{text}");
    text.replace('.', "").parse().expect("integer")
}

fn kind_name(kind: BoundKind) -> &'static str {
    match kind {
        BoundKind::Proven => "proven",
        BoundKind::Empirical => "empirical",
        BoundKind::Certified => "certified",
    }
}

#[test]
fn copper_area_dark_clear_dark_value_and_bounds() {
    let dir = scratch();
    let body = format!(
        "{}%LPC*%\n{}%LPD*%\n{}",
        region(0, 0, 10_000_000, 10_000_000),
        region(3_000_000, 3_000_000, 7_000_000, 7_000_000),
        region(4_000_000, 4_000_000, 6_000_000, 6_000_000)
    );
    let path = write(dir.path(), "dcd.gbr", &copper(&body));
    let text = measure_text(&[path], &[], &[MeasureKind::CopperArea]);
    let areas = area_texts(&text);
    assert_eq!(areas.len(), 1, "{text}");
    let [value, lower, upper, kind] = &areas[0];
    assert_eq!(value, "88.000000");
    assert!(
        um2(lower) <= 88_000_000 && 88_000_000 <= um2(upper),
        "{text}"
    );
    assert!(um2(upper) - um2(lower) <= 200, "{text}");
    assert_eq!(kind, kind_name(AREA_BOUND_KIND));
}

#[test]
fn circle_area_interval_contains_pi_r2() {
    let dir = scratch();
    let path = write(
        dir.path(),
        "circle.gbr",
        &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n"),
    );
    let text = measure_text(&[path], &[], &[MeasureKind::CopperArea]);
    let areas = area_texts(&text);
    assert_eq!(areas.len(), 1, "{text}");
    let [_, lower, upper, _] = &areas[0];
    // π·0.5² = 0.785398163… mm²
    assert!(um2(lower) <= 785_398, "{text}");
    assert!(um2(upper) >= 785_399, "{text}");
}

#[test]
fn area_mm2_is_fixed_6_decimals_raw_number() {
    let text = measure_text(
        &[fixture("generated/packages/kicad-style")],
        &[],
        &[MeasureKind::CopperArea],
    );
    let areas = area_texts(&text);
    assert_eq!(areas.len(), 2, "{text}");
    for [value, lower, upper, _] in &areas {
        for number in [value, lower, upper] {
            assert!(six_decimals(number), "{number} in {text}");
        }
    }
}

#[test]
fn min_width_aperture_size_proven() {
    let dir = scratch();
    let body = "%ADD10C,0.15*%\nD10*\nX0Y0D02*\nX1000000Y0D01*\n";
    let out = measure(&[write(dir.path(), "w.gbr", &copper(body))]);
    let width = &layer(&out)["min_width"];
    assert_eq!(interval(width), (150_000, 150_000, 150_000));
    assert_eq!(width["bound_kind"], "proven");
    assert_eq!(width["method"], "aperture_size");
    assert_eq!(width["location"]["x"], 0);
    assert!(diags(&out, "measure_width_clear_polarity").is_empty());
}

#[test]
fn min_width_clear_polarity_warning() {
    let dir = scratch();
    let body = format!(
        "%ADD10C,0.15*%\nD10*\nX0Y0D02*\nX1000000Y0D01*\n%LPC*%\n{}",
        region(200_000, -10_000, 300_000, 10_000)
    );
    let out = measure(&[write(dir.path(), "wc.gbr", &copper(&body))]);
    let warnings = diags(&out, "measure_width_clear_polarity");
    assert_eq!(warnings.len(), 1, "{out}");
    assert_eq!(warnings[0]["severity"], "warning");
    assert_eq!(layer(&out)["min_width"]["value"], 150_000);
}

#[test]
fn spacing_analytic_two_circles_irrational() {
    let dir = scratch();
    let body = "%ADD10C,1*%\n%ADD11C,0.6*%\nD10*\nX0Y0D03*\nD11*\nX1000000Y1000000D03*\n";
    let out = measure(&[write(dir.path(), "s.gbr", &copper(body))]);
    let spacing = &layer(&out)["min_spacing"];
    // √2 mm − 0.8 mm = 614213.56… nm
    assert_eq!(interval(spacing), (614_213, 614_214, 614_214));
    assert_eq!(spacing["bound_kind"], "proven");
    assert_eq!(spacing["method"], "analytic");
    assert_eq!(spacing["evidence"].as_array().map(Vec::len), Some(2));
}

#[test]
fn spacing_odd_diameters_exact_in_2x_units() {
    let dir = scratch();
    let body = "%ADD10C,0.000101*%\n%ADD11C,0.000201*%\nD10*\nX0Y0D03*\nD11*\nX1000Y0D03*\n";
    let out = measure(&[write(dir.path(), "odd.gbr", &copper(body))]);
    let spacing = &layer(&out)["min_spacing"];
    // 1000 − 50.5 − 100.5 = 849
    assert_eq!(interval(spacing), (849, 849, 849));
    assert_eq!(spacing["bound_kind"], "proven");
    assert_eq!(spacing["method"], "analytic");
    // 间隙中点：50.5 + 849 / 2 = 475
    assert_eq!(spacing["location"]["x"], 475);
}

#[test]
fn spacing_with_clear_polarity_uses_boolean_empirical() {
    let dir = scratch();
    let body = format!(
        "{}{}%LPC*%\n{}",
        region(0, 0, 1_000_000, 1_000_000),
        region(1_500_000, 0, 2_500_000, 1_000_000),
        region(2_000_000, 400_000, 2_100_000, 600_000)
    );
    let out = measure(&[write(dir.path(), "bool.gbr", &copper(&body))]);
    let spacing = &layer(&out)["min_spacing"];
    assert_eq!(spacing["method"], "boolean_e6", "{out}");
    assert_eq!(spacing["bound_kind"], "empirical");
    let (lower, value, upper) = interval(spacing);
    assert_eq!(value, 500_000);
    assert!(lower <= 500_000 - 2 * D_EMP_NM && upper >= 500_000 + 2 * D_EMP_NM);
}

#[test]
fn annular_ring_circle_pad_offset_drill() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "pth.drl",
        &drill(
            Some("Plated,1,2,PTH"),
            &[(1, "0.400")],
            &[(1, "X0.03Y0.04")],
        ),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    // (1.0 − 0.4 − 2·0.05) / 2 mm
    assert_eq!(
        interval(&ring["plated"]),
        (250_000, 250_000, 250_000),
        "{out}"
    );
    assert_eq!(ring["plated"]["bound_kind"], "proven");
    assert_eq!(ring["plated"]["method"], "analytic");
    assert_eq!(ring["plated"]["location"]["x"], 30_000);
    assert_eq!(ring["unknown_plating"], no_measured_holes());
    let per_layer = ring["per_layer"].as_array().expect("per_layer");
    assert_eq!(per_layer.len(), 1);
    assert_eq!(per_layer[0]["hole_count"], 1);
    assert_eq!(per_layer[0]["min"]["value"], 250_000);
}

#[test]
fn annular_ring_unknown_plating_separate() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "holes.drl",
        &drill(None, &[(1, "0.400")], &[(1, "X0.0Y0.0")]),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    assert_eq!(ring["plated"], no_measured_holes(), "{out}");
    assert_eq!(
        interval(&ring["unknown_plating"]),
        (300_000, 300_000, 300_000)
    );
    assert_eq!(ring["per_layer"][0]["hole_count"], 0);
    let info = diags(&out, "measure_annular_plating_unknown");
    assert_eq!(info.len(), 1, "{out}");
    assert_eq!(resolve_args(info[0]), ["drill_plating", "drill_plating"]);
}

#[test]
fn annular_ring_npth_excluded() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "npth.drl",
        &drill(
            Some("NonPlated,1,2,NPTH"),
            &[(1, "0.400")],
            &[(1, "X0.0Y0.0")],
        ),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    assert_eq!(ring["plated"], no_measured_holes(), "{out}");
    assert_eq!(ring["unknown_plating"], no_measured_holes());
    assert_eq!(ring["per_layer"][0]["hole_count"], 0);
    assert_eq!(out["data"]["excluded"]["nonplated_holes"], 1);
    assert!(diags(&out, "measure_hole_without_pad").is_empty());
}

/// 带孔焊盘（外径 1.6 mm、孔 0.8 mm）配 0.8 mm 镀铜孔：自家焊环填实后环宽约 0.4 mm（ISS-20261219-020）。
fn assert_hole_pad_measured(pad_body: &str, method: &str) {
    let dir = scratch();
    let pad = write(dir.path(), "pad.gbr", &copper(pad_body));
    let holes = write(
        dir.path(),
        "pth.drl",
        &drill(Some("Plated,1,2,PTH"), &[(1, "0.800")], &[(1, "X0.0Y0.0")]),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    let (lower, _, upper) = interval(&ring["plated"]);
    assert!(
        (399_000..=400_000).contains(&lower) && (400_000..=401_000).contains(&upper),
        "[{lower}, {upper}] {out}"
    );
    assert_eq!(ring["plated"]["bound_kind"], "empirical", "{out}");
    assert_eq!(ring["plated"]["method"], method, "{out}");
    assert_eq!(
        ring["plated"]["location"],
        serde_json::json!({ "x": 0, "y": 0 }),
        "{out}"
    );
    assert_eq!(ring["per_layer"][0]["hole_count"], 1, "{out}");
    assert!(diags(&out, "measure_hole_without_pad").is_empty(), "{out}");
}

#[test]
fn annular_ring_aperture_hole_pad_is_measured() {
    assert_hole_pad_measured("%ADD10C,1.6X0.8*%\nD10*\nX0Y0D03*\n", "polygon_e6");
}

#[test]
fn annular_ring_clear_hole_pad_is_measured() {
    assert_hole_pad_measured(
        "%ADD11C,1.6*%\n%ADD12C,0.8*%\nD11*\nX0Y0D03*\n%LPC*%\nD12*\nX0Y0D03*\n",
        "boolean_e6",
    );
}

#[test]
fn annular_ring_gap_ring_stays_without_pad() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD10C,1.6X1.0*%\nD10*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "pth.drl",
        &drill(Some("Plated,1,2,PTH"), &[(1, "0.800")], &[(1, "X0.0Y0.0")]),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    assert_eq!(ring["plated"], no_measured_holes(), "{out}");
    assert_eq!(ring["per_layer"][0]["hole_count"], 0, "{out}");
    assert_eq!(diags(&out, "measure_hole_without_pad").len(), 1, "{out}");
}

/// 带孔焊盘的孔内另有一个带孔焊盘：内层整个在被填实的孔内，不是边界，环宽仍约 0.4 mm（CORR-OWN-001，ISS-20261220-006）。
#[test]
fn annular_ring_shape_inside_filled_hole_is_ignored() {
    assert_hole_pad_measured(
        "%ADD10C,1.6X0.8*%\n%ADD12C,0.6X0.4*%\nD10*\nX0Y0D03*\nD12*\nX0Y0D03*\n",
        "boolean_e6",
    );
}

/// 三层嵌套带孔焊盘：被填实孔内的形状自身带孔、孔内还有带孔形状，全部丢弃（CORR-OWN-001）。
#[test]
fn annular_ring_nested_hole_pads_inside_filled_hole_are_ignored() {
    assert_hole_pad_measured(
        "%ADD10C,1.6X0.8*%\n%ADD12C,0.6X0.4*%\n%ADD13C,0.3X0.24*%\nD10*\nX0Y0D03*\nD12*\nX0Y0D03*\nD13*\nX0Y0D03*\n",
        "boolean_e6",
    );
}

/// 被填实孔内不含孔心的偏心实心小盘（包围盒含孔心、整个在孔内）同样丢弃（CORR-OWN-001）。
#[test]
fn annular_ring_offset_disk_inside_filled_hole_is_ignored() {
    assert_hole_pad_measured(
        "%ADD10C,1.6X0.8*%\n%ADD14C,0.2*%\nD10*\nX0Y0D03*\nD14*\nX85000Y85000D03*\n",
        "boolean_e6",
    );
}

/// 外层间隙环（Foreign）套着带孔焊盘：owner 是内层，内层不被丢弃，环宽约 0.4 mm（CORR-OWN-001 守护）。
#[test]
fn annular_ring_gap_ring_around_hole_pad_measures_inner() {
    assert_hole_pad_measured(
        "%ADD15C,2.4X2.0*%\n%ADD10C,1.6X0.8*%\nD15*\nX0Y0D03*\nD10*\nX0Y0D03*\n",
        "boolean_e6",
    );
}

/// 外层间隙环套着整个落在 0.8 mm 钻孔内的带孔小焊盘（外径 0.6 mm）：小焊盘会被钻掉，按孔没有焊盘处理
/// （CORR-OWN-001 / UD-1，ISS-20261220-007 的 own1-gap-inner）。
#[test]
fn annular_ring_pad_hole_inside_drill_stays_without_pad() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD16C,1.6X1.0*%\n%ADD12C,0.6X0.4*%\nD16*\nX0Y0D03*\nD12*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "pth.drl",
        &drill(Some("Plated,1,2,PTH"), &[(1, "0.800")], &[(1, "X0.0Y0.0")]),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    assert_eq!(ring["plated"], no_measured_holes(), "{out}");
    assert_eq!(ring["per_layer"][0]["hole_count"], 0, "{out}");
    assert_eq!(diags(&out, "measure_hole_without_pad").len(), 1, "{out}");
}

/// 带孔小焊盘外径恰为钻孔直径（0.8 mm）：计入偏差后不能证明整个在钻孔内，仍出数且区间含 0（UD-1 保守方向守护）。
#[test]
fn annular_ring_pad_hole_touching_drill_is_measured() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD16C,1.6X1.0*%\n%ADD12C,0.8X0.4*%\nD16*\nX0Y0D03*\nD12*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "pth.drl",
        &drill(Some("Plated,1,2,PTH"), &[(1, "0.800")], &[(1, "X0.0Y0.0")]),
    );
    let out = measure(&[pad, holes]);
    let ring = &out["data"]["annular_ring"];
    let (lower, _, upper) = interval(&ring["plated"]);
    assert!(lower <= 0 && 0 <= upper, "[{lower}, {upper}] {out}");
    assert_eq!(ring["plated"]["bound_kind"], "empirical", "{out}");
    assert_eq!(ring["per_layer"][0]["hole_count"], 1, "{out}");
    assert!(diags(&out, "measure_hole_without_pad").is_empty(), "{out}");
}

#[test]
fn uncertain_lower_below_1um() {
    let dir = scratch();
    let body = "%ADD10C,0.1*%\nD10*\nX0Y0D03*\nX100999Y0D03*\n";
    let out = measure(&[write(dir.path(), "near.gbr", &copper(body))]);
    let spacing = &layer(&out)["min_spacing"];
    assert_eq!(interval(spacing), (999, 999, 999));
    assert_eq!(spacing["uncertain"], true);
    assert_eq!(reasons(spacing), ["lower_below_1um"]);
}

#[test]
fn uncertain_interval_spans_zero() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD10C,0.400003*%\nD10*\nX0Y0D03*\n"),
    );
    let holes = write(
        dir.path(),
        "pth.drl",
        &drill(
            Some("Plated,1,2,PTH"),
            &[(1, "0.400")],
            &[(1, "X0.000001Y0.000001")],
        ),
    );
    let out = measure(&[pad, holes]);
    let plated = &out["data"]["annular_ring"]["plated"];
    // (400003 − 400000 − 2√2) / 2 = 0.0858 nm
    assert_eq!(interval(plated), (0, 0, 1), "{out}");
    assert_eq!(plated["uncertain"], true);
    let r = reasons(plated);
    assert!(
        r.contains(&"lower_below_1um") && r.contains(&"interval_spans_zero"),
        "{r:?}"
    );
}

#[test]
fn uncertain_value_le_factor_d() {
    let dir = scratch();
    // 2 nm 间隙的两个 region 放宽后可能同岛（上界 UNBOUNDED）；远处的 Dark region 提供有限上界，
    // 否则全部候选可能同岛、min_spacing 为 Blocked（ISS-20261219-001）
    let body = format!(
        "{}{}{}%LPC*%\n{}",
        region(0, 0, 1_000_000, 1_000_000),
        region(1_000_002, 0, 2_000_000, 1_000_000),
        region(5_000_000, 0, 5_100_000, 1_000_000),
        region(5_000_000, 5_000_000, 5_100_000, 5_100_000)
    );
    let out = measure(&[write(dir.path(), "gap2.gbr", &copper(&body))]);
    let spacing = &layer(&out)["min_spacing"];
    assert_eq!(spacing["method"], "boolean_e6", "{out}");
    assert_eq!(spacing["value"], 2);
    assert!(reasons(spacing).contains(&"value_le_factor_d"), "{spacing}");
}

#[test]
fn measure_ipneg_layer_blocked() {
    let out = measure(&[fixture("handwritten/negative/gerber-ipneg.gbr")]);
    assert_eq!(out["status"], "blocked");
    let l = layer(&out);
    for field in ["copper_area", "min_width", "min_spacing"] {
        assert!(l[field].is_null(), "{field}: {out}");
    }
    let d = diags(&out, "measure_image_polarity_negative");
    assert_eq!(d.len(), 1, "{out}");
    assert_eq!(d[0]["candidates"].as_array().map(Vec::len), Some(2));
    assert!(resolve_args(d[0]).contains(&"image_polarity"));
    let affected = d[0]["affected_outputs"].as_array().expect("affected");
    assert!(affected.contains(&Value::from("layer:gerber-ipneg.gbr/copper_area")));
}

#[test]
fn measure_negative_file_polarity_blocked() {
    let dir = scratch();
    let text = copper("%ADD10C,0.15*%\nD10*\nX0Y0D02*\nX1000000Y0D01*\n").replacen(
        "%FSLAX46Y46*%",
        "%TF.FilePolarity,Negative*%\n%FSLAX46Y46*%",
        1,
    );
    let out = measure(&[write(dir.path(), "neg.gbr", &text)]);
    let l = layer(&out);
    for field in ["copper_area", "min_width", "min_spacing"] {
        assert!(l[field].is_null(), "{field}: {out}");
    }
    let d = diags(&out, "measure_negative_layer_unsupported");
    assert_eq!(d.len(), 1, "{out}");
    assert_eq!(d[0]["severity"], "degraded");
}

#[test]
fn measure_invalid_region_blocked_with_region_fill() {
    let out = measure(&[fixture("handwritten/negative/gerber-invalid-region.gbr")]);
    assert_eq!(out["status"], "blocked");
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{out}");
    assert!(l["min_spacing"].is_null());
    let blocking: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| {
            d["affected_outputs"].as_array().is_some_and(|a| {
                a.contains(&Value::from("layer:gerber-invalid-region.gbr/copper_area"))
            })
        })
        .collect();
    assert_eq!(blocking.len(), 1, "{out}");
    assert!(resolve_args(blocking[0]).contains(&"region_fill"));
}

#[test]
fn measure_missing_fs_layer_blocked() {
    let out = measure(&[fixture("handwritten/negative/gerber-missing-fs.gbr")]);
    assert_eq!(out["status"], "blocked");
    let l = layer(&out);
    for field in ["copper_area", "min_width", "min_spacing"] {
        assert!(l[field].is_null(), "{field}: {out}");
    }
    assert!(out["data"]["annular_ring"]["per_layer"][0]["min"].is_null());
    let d = diags(&out, "measure_layer_geometry_blocked");
    assert_eq!(d.len(), 1, "{out}");
    assert!(d[0]["message"]
        .as_str()
        .is_some_and(|m| m.contains("gerber_fs_missing@gerber-missing-fs.gbr")));
}

#[test]
fn measure_headless_drill_annular_blocked() {
    let dir = scratch();
    let pad = write(
        dir.path(),
        "pad.gbr",
        &copper("%ADD10C,1*%\nD10*\nX0Y0D03*\n"),
    );
    let out = measure(&[pad, fixture("handwritten/negative/excellon-headless.drl")]);
    assert_eq!(out["status"], "blocked");
    assert!(out["data"]["annular_ring"].is_null(), "{out}");
    assert!(!layer(&out)["copper_area"].is_null());
    let d = diags(&out, "measure_annular_drill_format_blocked");
    assert_eq!(d.len(), 1, "{out}");
    assert!(resolve_args(d[0]).contains(&"excellon_format"));
    assert_eq!(d[0]["affected_outputs"][0], "board:board/annular_ring");
}

/// 测试内 Gerber 的展开图元与 compose 结果。
fn composed(text: &str) -> (Vec<Item>, Vec<ScaledShape>, u128, u128) {
    let dir = scratch();
    let path = write(dir.path(), "cert.gbr", text);
    let loaded = load_board(&[path], &[]).expect("load");
    let LayerContent::Gerber(doc) = &loaded.board.layers[0].content else {
        panic!("not a Gerber layer");
    };
    let stream = doc.geometry.known().expect("geometry");
    let items = expand_layer("cert.gbr", stream, &ExpandBudget::DEFAULT)
        .items
        .known()
        .expect("items")
        .clone();
    let out = compose_layer(
        &items,
        &ComposeOptions {
            layer_path: "cert.gbr".to_owned(),
            region_fill: None,
        },
    );
    let shapes = out.shapes.known().expect("shapes").clone();
    (items, shapes, out.sliver_plus, out.sliver_minus)
}

fn dark_clear_dark() -> String {
    copper(&format!(
        "{}%LPC*%\n{}%LPD*%\n%ADD10C,1*%\nD10*\nX5000000Y5000000D03*\n",
        region(0, 0, 10_000_000, 10_000_000),
        region(3_000_000, 3_000_000, 7_000_000, 7_000_000),
    ))
}

#[test]
fn area_certificate_pass_certified() {
    let (items, shapes, plus, minus) = composed(&dark_clear_dark());
    let composition = Composition {
        shapes: &shapes,
        sliver_plus: plus,
        sliver_minus: minus,
    };
    let d = certify(&items, None, &shapes).expect("the certificate holds for an untouched result");
    let mut produced = Vec::new();
    let area = assemble("cert.gbr", composition, Some(Some(d)), &mut produced).expect("area");
    assert!(produced.is_empty(), "{produced:?}");
    assert_eq!(area.area_mm2.bound_kind, BoundKind::Certified);
    // B2 用 d_cert_nm
    assert_eq!(
        Some(area),
        area_interval(composition, d, BoundKind::Certified)
    );
}

#[test]
fn area_certificate_fail_falls_back_empirical() {
    let (items, mut shapes, plus, minus) = composed(&dark_clear_dark());
    // 把一个输出顶点挪开 1 µm：输出不再贴近精确边界，证书不成立
    shapes[0].outer[0].x += 1_000;
    assert_eq!(certify(&items, None, &shapes), None);
    let composition = Composition {
        shapes: &shapes,
        sliver_plus: plus,
        sliver_minus: minus,
    };
    let mut produced = Vec::new();
    let area = assemble("cert.gbr", composition, Some(None), &mut produced).expect("area");
    assert_eq!(area.area_mm2.bound_kind, BoundKind::Empirical);
    // B2 用 D_EMP_NM
    assert_eq!(
        Some(area),
        area_interval(composition, D_EMP_NM, BoundKind::Empirical)
    );
    assert_eq!(produced.len(), 1);
    assert_eq!(produced[0].code.as_str(), "measure_area_certificate_failed");
    assert!(produced[0].affected_outputs.is_empty());
}
