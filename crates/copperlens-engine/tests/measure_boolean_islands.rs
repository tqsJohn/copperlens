//! 布尔线距路径的分岛（ISS-20261219-001）：compose 输出的形状不等于真实铜岛时，min_spacing 区间仍须
//! 包含真实最小线距。两种形态：真实同岛被内接离散拆成两个形状；真实异岛被 Clear 的内接离散合成一个
//! 形状。辅助函数照抄 tests/measure_interval.rs。所有者：TASK-002
//!
//! 圆的离散：C2.6 的半径 r = 1.3 mm，容差 100 nm 时 N = 256（弦高 r·(1 − cos 0.703125°) ≈ 97.9 nm），
//! 顶点方向为 k·1.40625°，边中点方向（k + ½）·1.40625° 上内接多边形到圆心 ≈ 1299902.1 nm。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::measure::run;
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

/// measure 的紧凑 JSON 文本（CLI --json 的 stdout）。
fn measure_text(inputs: &[PathBuf]) -> String {
    let out = run(&MeasureRequest {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        only: MeasureKind::ALL.to_vec(),
        layer: Vec::new(),
    })
    .expect("measure succeeds");
    success_json("measure", out).expect("envelope serializes")
}

fn measure(inputs: &[PathBuf]) -> Value {
    serde_json::from_str(&measure_text(inputs)).expect("envelope is JSON")
}

fn layer(out: &Value) -> &Value {
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 1, "{out}");
    &layers[0]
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

/// 层的 min_spacing 区间；不是 Known 时 panic（打印整个输出）。
fn spacing_of(out: &Value) -> (&Value, i64, i64, i64) {
    let spacing = &layer(out)["min_spacing"];
    let (lower, value, upper) = interval(spacing);
    (spacing, lower, value, upper)
}

/// A、B 两个 C2.6 焊盘圆心距 √(2599764² + 31906²) ≈ 2599959.8 nm < 2r = 2600000 nm：真实重叠约
/// 40.2 nm，是同一个岛。AB 方向 ≈ 0.703136°，正好是边中点方向（0.703125°），两个内接多边形在这个
/// 方向上各缩进约 97.9 nm，间隙约 2599959.8 − 2·1299902.1 ≈ 155.6 nm，compose 输出两个形状。
/// C 在 x 轴上（顶点方向 0°），与 A 的真实间隙恰为 3200000 − 2·1300000 = 600000 nm，即真实最小线距。
/// 远处的 Clear 矩形不碰任何铜，只为让该层走布尔路径（矩形偏差为 0）。
#[test]
fn boolean_same_island_split_by_inscription_contains_truth() {
    let dir = scratch();
    let body = format!(
        "%ADD10C,2.6*%\nD10*\nX0Y0D03*\nX2599764Y31906D03*\nX-3200000Y0D03*\n%LPC*%\n{}",
        region(10_000_000, 10_000_000, 10_100_000, 10_100_000)
    );
    let out = measure(&[write(dir.path(), "split.gbr", &copper(&body))]);
    let (spacing, lower, value, upper) = spacing_of(&out);
    assert_eq!(spacing["method"], "boolean_e6", "{out}");
    assert!(
        lower <= 600_000 && 600_000 <= upper,
        "truth 600000 not in [lower, upper]: lower={lower} value={value} upper={upper} method={} out={out}",
        spacing["method"]
    );
}

/// 条带：长 6 mm 的矩形 region，长轴方向 0.703125°（边中点方向），两条长边到原点的距离
/// ≈ 1299960.4 nm。Clear 的 C2.6 圆（圆心原点，r = 1300000）真实地超出上下长边约 39.6 nm，把条带
/// 切成左右两个真实岛，真实间隙为圆在长边上的弦长 2·√(r² − 1299960.4²) ≈ 20297.7 nm。Clear 圆的
/// 内接多边形在长边法向（90.703125°，边中点方向）上只到 ≈ 1299902.1 nm，比长边近约 58 nm，留下
/// 两条颈，合成后条带仍是一个形状。D11 圆（C1.0，圆心 (0, 4 mm)）是另一个岛，到条带约 2.2 mm。
#[test]
fn boolean_separate_islands_merged_by_clear_inscription_contains_truth() {
    let dir = scratch();
    let body = "%ADD10C,2.6*%\n%ADD11C,1.0*%\n\
        G36*\nX-2983822Y-1336677D02*\nX3015727Y-1263048D01*\nX2983822Y1336677D01*\n\
        X-3015727Y1263048D01*\nX-2983822Y-1336677D01*\nG37*\n\
        D11*\nX0Y4000000D03*\n%LPC*%\nD10*\nX0Y0D03*\n";
    let out = measure(&[write(dir.path(), "merge.gbr", &copper(body))]);
    let (spacing, lower, value, upper) = spacing_of(&out);
    assert!(
        lower <= 20_000 && 20_600 <= upper,
        "truth ≈ 20298 (∈ [20000, 20600]) not in [lower, upper]: lower={lower} value={value} upper={upper} method={} out={out}",
        spacing["method"]
    );
}
