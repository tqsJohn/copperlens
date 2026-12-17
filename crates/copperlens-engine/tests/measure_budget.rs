//! measure 工作量预算与线距性能回归：展平顶点预算阻断对抗输入（SEC-003）、单层上限逐层生效，
//! 以及线距在索引剪枝后的结果（PERF-004 / PERF-005）。辅助函数与 tests/measure.rs 同名同实现。
//! 所有者：TASK-008

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::measure::run;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{MeasureKind, MeasureRequest};
use serde_json::{json, Value};
use tempfile::TempDir;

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

/// 在 SR nx × ny（步长 0.5 mm）内 flash 一次直径 d 的圆光圈。
fn sr_flash(d: &str, nx: u32, ny: u32) -> String {
    copper(&format!(
        "%ADD10C,{d}*%\n%SRX{nx}Y{ny}I0.5J0.5*%\nD10*\nX0Y0D03*\n%SR*%\n"
    ))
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
    let dir = scratch();
    let path = write(dir.path(), "pads.gbr", &sr_flash("0.3", 300, 300));
    let out = measure(&[path]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    assert_eq!(
        l["min_width"],
        json!({ "not_applicable": "no_round_draws" })
    );
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert_eq!(
        affected(found[0]),
        ["layer:pads.gbr/copper_area", "layer:pads.gbr/min_spacing"]
    );
    // compose 没有被调用：没有任何 geom_* 诊断
    let codes: Vec<&str> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect();
    assert!(codes.iter().all(|c| !c.starts_with("geom_")), "{codes:?}");
}

#[test]
fn measure_work_budget_layer_limit_blocks_each_dense_layer() {
    let dir = scratch();
    let inputs: Vec<PathBuf> = [("L1,Top", "top"), ("L2,Inr", "in2"), ("L3,Bot", "bot")]
        .into_iter()
        .map(|(function, name)| {
            let text = sr_flash("1.0", 150, 150).replace("L1,Top", function);
            write(dir.path(), &format!("{name}.gbr"), &text)
        })
        .collect();
    let out = measure(&inputs);
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 3, "{out}");
    for l in layers {
        assert!(l["copper_area"].is_null(), "{l}");
        assert!(l["min_spacing"].is_null(), "{l}");
        let path = l["path"].as_str().expect("path");
        let own: Vec<_> = diags(&out, "measure_work_budget_exceeded")
            .into_iter()
            .filter(|d| affected(d).contains(&format!("layer:{path}/copper_area").as_str()))
            .collect();
        assert_eq!(own.len(), 1, "{path}: {out}");
    }
    assert_eq!(diags(&out, "measure_work_budget_exceeded").len(), 3);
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
