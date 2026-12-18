//! measure 工作量预算与线距性能回归：分阶段成本预检阻断对抗输入（SEC-003、SEC2-R1、SEC2-007）、
//! 面积与线距分开准入（PERF2-003）、limits 一路传入（PC3-4），以及线距在索引剪枝后的结果
//! （PERF-004 / PERF-005）。辅助函数与 tests/measure.rs 同名同实现。所有者：TASK-008、TASK-007

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::measure::budget::Limits;
use copperlens_engine::measure::{run, run_with_limits};
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{MeasureKind, MeasureRequest};
use serde_json::Value;
use tempfile::TempDir;

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

fn request(inputs: &[PathBuf], overrides: &[FileOverride], only: &[MeasureKind]) -> MeasureRequest {
    MeasureRequest {
        inputs: inputs.to_vec(),
        overrides: overrides.to_vec(),
        only: if only.is_empty() {
            MeasureKind::ALL.to_vec()
        } else {
            only.to_vec()
        },
        layer: Vec::new(),
    }
}

/// measure 的紧凑 JSON 文本（CLI --json 的 stdout）。
fn measure_text(inputs: &[PathBuf], overrides: &[FileOverride], only: &[MeasureKind]) -> String {
    let out = run(&request(inputs, overrides, only)).expect("measure succeeds");
    success_json("measure", out).expect("envelope serializes")
}

/// run_with_limits 的 measure 结果。
fn measure_limited(inputs: &[PathBuf], limits: &Limits) -> Value {
    let out = run_with_limits(&request(inputs, &[], &[]), limits).expect("measure succeeds");
    serde_json::from_str(&success_json("measure", out).expect("envelope serializes"))
        .expect("envelope is JSON")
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

/// 在 SR nx × ny（步长 0.5 mm）内 flash 一次直径 d 的圆光圈。
fn sr_flash(d: &str, nx: u32, ny: u32) -> String {
    copper(&format!(
        "%ADD10C,{d}*%\n%SRX{nx}Y{ny}I0.5J0.5*%\nD10*\nX0Y0D03*\n%SR*%\n"
    ))
}

/// 与 scripts/perf/gen-measure-cost.sh 相同的语料（kind 为 circles / grid / stripes / hstripes）。
fn gen_cost(kind: &str, n: u32) -> String {
    let mut t =
        String::from("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n");
    let span = u64::from(n) * 100_000;
    match kind {
        "circles" => t.push_str(&format!(
            "%ADD10C,50*%\nD10*\n%SRX{n}Y{n}I0.01J0.01*%\nX0Y0D03*\n%SR*%\n"
        )),
        "grid" => t.push_str(&format!(
            "%ADD10C,0.05*%\nD10*\n%SRX1Y{n}I0J0.1*%\nX0Y0D02*\nX{span}Y0D01*\n%SR*%\n%SRX{n}Y1I0.1J0*%\nX0Y0D02*\nX0Y{span}D01*\n%SR*%\n"
        )),
        "stripes" => t.push_str(&format!(
            "%ADD10C,0.05*%\nD10*\n%SRX{n}Y1I0.1J0*%\nX0Y0D02*\nX0Y100000000D01*\n%SR*%\n"
        )),
        "hstripes" => t.push_str(&format!(
            "%ADD10C,0.05*%\nD10*\n%SRX1Y{n}I0J0.1*%\nX0Y0D02*\nX100000000Y0D01*\n%SR*%\n"
        )),
        _ => panic!("unknown corpus {kind}"),
    }
    t.push_str("M02*\n");
    t
}

/// 只请求 only（为空时全部）的单层结果。
fn measure_cost(kind: &str, n: u32, only: &[MeasureKind]) -> Value {
    let dir = scratch();
    let path = write(dir.path(), "cost.gbr", &gen_cost(kind, n));
    serde_json::from_str(&measure_text(&[path], &[], only)).expect("envelope is JSON")
}

fn codes(out: &Value) -> Vec<&str> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

fn affected(d: &Value) -> Vec<&str> {
    d["affected_outputs"]
        .as_array()
        .expect("affected_outputs")
        .iter()
        .map(|o| o.as_str().expect("output path"))
        .collect()
}

/// 与 scripts/perf/gen-spacing.sh 相同的语料（kind 为 saw / sawc / pour / pourR）。
fn gen_spacing(kind: &str, n: i64) -> String {
    let mut t = String::from(
        "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.8*%\n%ADD11C,0.4*%\n%ADD12C,0.1*%\nG01*\n",
    );
    let line = |t: &mut String, x: i64, y: i64, d: &str| t.push_str(&format!("X{x}Y{y}{d}*\n"));
    if kind == "saw" || kind == "sawc" {
        let w = 2 * n * 50_000;
        for (base, edge, odd, even) in [
            (0, 1_000_000, 100_000, 0),
            (3_000_000, 1_250_000, 0, 100_000),
        ] {
            t.push_str("G36*\n");
            line(&mut t, 0, base, "D02");
            line(&mut t, w, base, "D01");
            for k in (0..=2 * n).rev() {
                let y = edge + if k % 2 == 1 { odd } else { even };
                line(&mut t, k * 50_000, y, "D01");
            }
            line(&mut t, 0, base, "D01");
            t.push_str("G37*\n");
        }
        if kind == "sawc" {
            t.push_str("%LPC*%\nD12*\n");
            line(&mut t, w + 50_000_000, 0, "D03");
        }
    } else {
        let side = 2 * n * 1_000_000;
        t.push_str("G36*\n");
        line(&mut t, 0, 0, "D02");
        line(&mut t, side, 0, "D01");
        line(&mut t, side, side, "D01");
        line(&mut t, 0, side, "D01");
        line(&mut t, 0, 0, "D01");
        t.push_str("G37*\n");
        for header in ["%LPC*%\nD10*\n", "%LPD*%\nD11*\n"] {
            t.push_str(header);
            for j in 0..n {
                for i in 0..n {
                    line(
                        &mut t,
                        (2 * i + 1) * 1_000_000,
                        (2 * j + 1) * 1_000_000,
                        "D03",
                    );
                }
            }
        }
        if kind == "pourR" {
            line(&mut t, side + 5_000_000, 0, "D03");
            line(&mut t, side + 5_500_000, 0, "D03");
        }
    }
    t.push_str("M02*\n");
    t
}

fn min_spacing_of(kind: &str, n: i64) -> Value {
    let dir = scratch();
    let path = write(dir.path(), "spacing.gbr", &gen_spacing(kind, n));
    let text = measure_text(&[path], &[], &[MeasureKind::MinSpacing]);
    let out: Value = serde_json::from_str(&text).expect("envelope is JSON");
    layer(&out)["min_spacing"].clone()
}

#[test]
fn measure_work_budget_blocks_sr_of_small_pads() {
    // 前提：即使取各权重区间下端（证书每边 800 tick），证书 tick 也超过单层上限区间上端（30e9）
    let pad = copperlens_geom::expand::Item {
        polarity: copperlens_model::graphics::Polarity::Dark,
        shape: copperlens_geom::expand::Shape::Circle {
            center: copperlens_model::nm::Point {
                x: copperlens_model::nm::Nm(0),
                y: copperlens_model::nm::Nm(0),
            },
            diameter: copperlens_model::nm::Nm(300_000),
        },
        origin: copperlens_geom::expand::ItemOrigin {
            object: 0,
            instance: 0,
            pos: copperlens_model::graphics::SrcPos {
                byte_start: 0,
                byte_end: 0,
                line: 1,
                col: 1,
            },
            aperture: None,
        },
    };
    let e: u64 = copperlens_geom::polygon::polygonize(&pad)
        .expect("polygonize")
        .contours
        .iter()
        .map(|c| c.len() as u64)
        .sum();
    let mut side = 600u64;
    while side * side * e * 800 <= 30_000_000_000 {
        side += 1;
    }
    assert!(side * side * e * 800 > 30_000_000_000);
    let side = u32::try_from(side).expect("small");

    let dir = scratch();
    let path = write(dir.path(), "pads.gbr", &sr_flash("0.3", side, side));
    let out: Value = serde_json::from_str(&measure_text(&[path], &[], &[MeasureKind::CopperArea]))
        .expect("envelope is JSON");
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert_eq!(affected(found[0]), ["layer:pads.gbr/copper_area"]);
    // compose 没有被调用：没有任何 geom_* 诊断
    let codes = codes(&out);
    assert!(codes.iter().all(|c| !c.starts_with("geom_")), "{codes:?}");
}

#[test]
fn cost_blocks_overlapping_circle_flashes() {
    let out = measure_cost("circles", 60, &[]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    let outputs = affected(found[0]);
    assert!(
        outputs.contains(&"layer:cost.gbr/copper_area"),
        "{outputs:?}"
    );
    assert!(
        outputs.contains(&"layer:cost.gbr/min_spacing"),
        "{outputs:?}"
    );
    let codes = codes(&out);
    assert!(codes.iter().all(|c| !c.starts_with("geom_")), "{codes:?}");
}

#[test]
fn certificate_cost_blocks_area_of_400_circles() {
    let out = measure_cost("circles", 20, &[MeasureKind::CopperArea]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert_eq!(affected(found[0]), ["layer:cost.gbr/copper_area"]);
}

#[test]
fn crossing_cost_blocks_stroke_grid() {
    let out = measure_cost("grid", 2000, &[]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    assert!(
        !diags(&out, "measure_work_budget_exceeded").is_empty(),
        "{out}"
    );
}

#[test]
fn sweep_fragments_block_horizontal_stripes() {
    let out = measure_cost("hstripes", 60_000, &[]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert!(!found.is_empty(), "{out}");
    assert!(
        found.iter().any(|d| d["message"]
            .as_str()
            .is_some_and(|m| m.contains("sweep fragments"))),
        "{out}"
    );
}

/// 两个不相交的 C0.6 flash。
fn two_pads(dir: &Path) -> PathBuf {
    write(
        dir,
        "two.gbr",
        &copper("%ADD10C,0.6*%\nD10*\nX0Y0D03*\nX2000000Y0D03*\n"),
    )
}

#[test]
fn limits_propagate_to_layer_admission() {
    let dir = scratch();
    let path = two_pads(dir.path());
    let limited = measure_limited(
        std::slice::from_ref(&path),
        &Limits {
            layer_ticks: 1,
            ..Limits::DEFAULT
        },
    );
    let l = layer(&limited);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    assert!(!diags(&limited, "measure_work_budget_exceeded").is_empty());

    let normal = measure(&[path]);
    assert!(!layer(&normal)["copper_area"].is_null(), "{normal}");
}

#[test]
fn limits_propagate_to_certificate_net() {
    let dir = scratch();
    let path = two_pads(dir.path());
    let out = measure_limited(
        &[path],
        &Limits {
            cert_work_max: 1,
            ..Limits::DEFAULT
        },
    );
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(!l["min_spacing"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert!(
        found[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("area certificate")),
        "{out}"
    );
}

#[test]
fn spacing_sawtooth_pours_tip_gap() {
    for (kind, method) in [("saw", "polygon_e6"), ("sawc", "boolean_e6")] {
        let v = min_spacing_of(kind, 200);
        assert_eq!(v["value"], 150_000, "{kind}: {v}");
        assert_eq!(v["method"], method, "{kind}: {v}");
        let (lower, value, upper) = interval(&v);
        assert!(lower <= value && value <= upper, "{kind}: {v}");
    }
}

#[test]
fn spacing_pad_in_pour_islands_min_is_pair() {
    let v = min_spacing_of("pourR", 4);
    assert_eq!(v["value"], 100_000, "{v}");
    assert_eq!(v["method"], "boolean_e6", "{v}");
}
