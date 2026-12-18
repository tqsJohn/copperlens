//! COR2-R1 / PERF2-002 回归：圆弧端点落在网格方向附近时，内接链的弦高上界不再被径向微小边拉到 r，
//! 同一走线首尾相接的直线与圆弧由精确锚点判为确定相接。输入都在测试内生成（与
//! scripts/perf/gen-arc-tracks.sh 相同的 45° 弧形走线）。所有者：TASK-008

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::measure::run;
use copperlens_geom::trig::cos_sin_deg;
use copperlens_model::num::div_round_half_even;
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

/// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）、D10 = C0.25、D11 = C1.0 + body。
fn copper(body: &str) -> String {
    format!(
        "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.25*%\n%ADD11C,1.0*%\nG75*\nG01*\n{body}M02*\n"
    )
}

/// 单个文件的 min_spacing（只算这一项）与诊断码。
fn min_spacing(name: &str, body: &str) -> (Value, Vec<String>) {
    let dir = scratch();
    let path = write(dir.path(), name, &copper(body));
    let out = run(&MeasureRequest {
        inputs: vec![path],
        overrides: Vec::new(),
        only: vec![MeasureKind::MinSpacing],
        layer: Vec::new(),
    })
    .expect("measure succeeds");
    let text = success_json("measure", out).expect("envelope serializes");
    let out: Value = serde_json::from_str(&text).expect("envelope is JSON");
    let codes = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code").to_owned())
        .collect();
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 1, "{out}");
    (layers[0]["min_spacing"].clone(), codes)
}

/// (lower, value, upper)，并断言 uncertain = false。
fn certain_interval(v: &Value, codes: &[String]) -> (i64, i64, i64) {
    let n = |k: &str| {
        v[k].as_i64()
            .unwrap_or_else(|| panic!("{k} is an integer: {v} {codes:?}"))
    };
    assert_eq!(v["uncertain"], false, "{v}");
    (n("lower"), n("value"), n("upper"))
}

/// n 条 KiCad 风格 C0.25 走线（节距 1 mm）：水平直线 → 45° G03 圆弧（r = 1 mm）→ 沿 45° 再走 5 mm；
/// pad 时在 (0, −5 mm) flash 一个 C1.0。
fn arc_tracks(n: i64, pad: bool) -> String {
    let mut body = String::from("D10*\n");
    for k in 0..n {
        let y0 = k * 1_000_000;
        body.push_str(&format!(
            "X0Y{y0}D02*\nX10000000Y{y0}D01*\nG03*\nX10707107Y{}I0J1000000D01*\nG01*\nX14242641Y{}D01*\n",
            y0 + 292_893,
            y0 + 3_828_427
        ));
    }
    if pad {
        body.push_str("D11*\nX0Y-5000000D03*\n");
    }
    body
}

/// 圆心在原点、r = 5 mm、由 n 段 G03 组成的圆形 region（端点为 k·360°/n 处四舍五入到 nm），
/// 加 (10 mm, 0) 处的 C1.0。真实线距 10 − 5 − 0.5 = 4.5 mm。
fn circular_region(n: i128) -> String {
    let r = 5_000_000i128;
    let at = |k: i128| {
        let (c, s) = cos_sin_deg(k * 360, n).expect("small angle");
        let f = |v: i128| div_round_half_even(r * v, 1 << 62).expect("den > 0");
        (f(c), f(s))
    };
    let (x0, y0) = at(0);
    let mut body = format!("G36*\nX{x0}Y{y0}D02*\nG03*\n");
    for k in 0..n {
        let (xs, ys) = at(k);
        let (xe, ye) = at((k + 1) % n);
        body.push_str(&format!("X{xe}Y{ye}I{}J{}D01*\n", -xs, -ys));
    }
    body.push_str("G01*\nG37*\nD11*\nX10000000Y0D03*\n");
    body
}

#[test]
fn arc_track_with_pad_is_exact() {
    // 改动前：value 0、[0, 4375000]、uncertain（直线与圆弧只能进入 possible 并查集）
    let (v, codes) = min_spacing("arc1.gbr", &arc_tracks(1, true));
    let (lower, value, upper) = certain_interval(&v, &codes);
    assert_eq!(
        (lower, value, upper),
        (4_375_000, 4_375_000, 4_375_000),
        "{v}"
    );
}

#[test]
fn two_arc_tracks_at_1mm_pitch() {
    // 改动前：Blocked（measure_spacing_contact_undecided）。真值 1e6·cos45° − 250000 ≈ 457107
    let (v, codes) = min_spacing("arc2.gbr", &arc_tracks(2, false));
    assert!(codes.is_empty(), "{codes:?}");
    let (lower, value, upper) = certain_interval(&v, &codes);
    assert!((457_100..=457_110).contains(&value), "{v}");
    assert!(lower <= 457_107 && 457_107 <= upper, "{v}");
    assert!(upper - lower <= 2_000, "{v}");
}

fn assert_circle_contains_truth(n: i128) {
    let (v, codes) = min_spacing("circle.gbr", &circular_region(n));
    assert!(codes.is_empty(), "{codes:?}");
    let (lower, _, upper) = certain_interval(&v, &codes);
    assert!(lower <= 4_500_000 && 4_500_000 <= upper, "{v}");
    assert!(upper - lower <= 1_000, "{v}");
}

#[test]
fn circular_region_of_50_arcs() {
    assert_circle_contains_truth(50);
}

#[test]
fn circular_region_of_24_arcs() {
    // 改动前：Blocked（端点落在 45° 等网格方向上，弦高上界 ≈ r）
    assert_circle_contains_truth(24);
}

#[test]
fn right_angle_arc_unchanged() {
    // 90° G02 弧形走线，C1.0 焊盘在圆心：到圆弧、两段直线的真实间隙都是 375000
    let body = "D10*\nX0Y0D02*\nX5000000Y0D01*\nG02*\nX6000000Y-1000000I0J-1000000D01*\nG01*\nX6000000Y-6000000D01*\nD11*\nX5000000Y-1000000D03*\n";
    let (v, codes) = min_spacing("quarter.gbr", body);
    // 改动前（d015d74）的值
    assert_eq!(
        certain_interval(&v, &codes),
        (374_846, 374_924, 375_000),
        "{v}"
    );
    assert_eq!(v["method"], "polygon_e6");
    assert_eq!(v["bound_kind"], "proven");
}
