//! audit silk_over_pad 端到端：丝印离同面阻焊开窗过近 / 穿过开窗 / 被开窗包住 / 包住开窗时为 fail
//! （包含判为距离 0），severity 缺省 warning；远离开窗为 pass；同面无阻焊、无丝印为
//! not_applicable；Positive 阻焊、Negative 丝印被闸门阻断时 legend scope 为 blocked；同输入输出逐字节
//! 一致。Gerber 与 profile 都在测试内生成（tempdir）；辅助函数照抄 tests/audit_copper_spacing.rs。
//! 所有者：TASK-012

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::run;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest};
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

/// 顶面丝印层 Gerber（文件极性 polarity）：4.6 格式（坐标即 nm）+ body。
fn legend(polarity: &str, body: &str) -> String {
    format!(
        "%TF.FileFunction,Legend,Top*%\n%TF.FilePolarity,{polarity}*%\n%FSLAX46Y46*%\n%MOMM*%\n\
         %LPD*%\nG01*\n{body}M02*\n"
    )
}

/// D10 C0.15 描边：从 (x0, y0) 到 (x1, y1)（nm）。
fn stroke(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
    format!("%ADD10C,0.15*%\nD10*\nX{x0}Y{y0}D02*\nX{x1}Y{y1}D01*\n")
}

/// side 面（Top / Bot）阻焊层 Gerber（文件极性 polarity）：原点处一个 R{size}X{size} 开窗。
fn mask(side: &str, polarity: &str, size: &str) -> String {
    format!(
        "%TF.FileFunction,Soldermask,{side}*%\n%TF.FilePolarity,{polarity}*%\n%FSLAX46Y46*%\n\
         %MOMM*%\n%LPD*%\n%ADD10R,{size}X{size}*%\nD10*\nX0Y0D03*\nM02*\n"
    )
}

/// 顶面 Negative 阻焊、原点处 R1.6X1.6 开窗（边界 x, y ∈ [−0.8, 0.8] mm）。
fn top_mask() -> String {
    mask("Top", "Negative", "1.6")
}

/// silk_over_pad 的单规则 profile（不写 severity，缺省为 warning）。
fn profile(dir: &Path) -> PathBuf {
    write(
        dir,
        "profile.json",
        r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"silk_over_pad","when":{},"threshold":"0.15mm"}]}"#,
    )
}

/// audit --profile-file <profile> --checks silk_over_pad 的紧凑 JSON 文本。
fn audit_text(inputs: &[PathBuf], profile_file: &Path) -> String {
    let req = AuditRequest {
        params: AuditParams {
            inputs: inputs.to_vec(),
            overrides: Vec::new(),
            profile: None,
            profile_file: Some(profile_file.to_path_buf()),
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: vec![AuditCheck::SilkOverPad],
            layer: Vec::new(),
        },
    };
    success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes")
}

/// 给定 (文件名, Gerber 文本) 各层的 audit 输出；断言没有 internal。
fn audit_layers(layers: &[(&str, String)]) -> Value {
    let dir = scratch();
    let inputs: Vec<PathBuf> = layers
        .iter()
        .map(|(name, text)| write(dir.path(), name, text))
        .collect();
    let out: Value =
        serde_json::from_str(&audit_text(&inputs, &profile(dir.path()))).expect("valid JSON");
    assert!(
        out["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["code"] != "internal"),
        "{out}"
    );
    out
}

/// 顶面丝印（body）+ 顶面阻焊（mask_text）的 audit 输出。
fn audit_silk(body: &str, mask_text: String) -> Value {
    audit_layers(&[
        ("silk.gbr", legend("Positive", body)),
        ("mask.gbr", mask_text),
    ])
}

/// 唯一的检查级结果。
fn entry(out: &Value) -> &Value {
    let checks = out["data"]["checks"].as_array().expect("checks");
    assert_eq!(checks.len(), 1, "{out}");
    assert_eq!(checks[0]["check"], "silk_over_pad");
    &checks[0]
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

/// 唯一的 finding：verdict fail、severity warning、basis 与 layers 符合契约。
fn single_fail(out: &Value) -> &Value {
    let e = entry(out);
    assert_eq!(e["scope"], "layer:silk.gbr", "{out}");
    assert_eq!(e["verdict"], "fail", "{out}");
    let f = findings(out);
    assert_eq!(f.len(), 1, "{out}");
    assert_eq!(f[0]["verdict"], "fail", "{}", f[0]);
    assert_eq!(f[0]["threshold"]["severity"], "warning", "{}", f[0]);
    assert_eq!(f[0]["basis"]["operand"], "mask_opening");
    assert_eq!(f[0]["basis"]["containment"], "winding");
    assert_eq!(f[0]["layers"], json!(["silk.gbr", "mask.gbr"]));
    assert_eq!(f[0]["measured"]["bound_kind"], "empirical");
    &f[0]
}

fn bounds(measured: &Value) -> (i64, i64) {
    (
        measured["lower"].as_i64().unwrap(),
        measured["upper"].as_i64().expect("bounded"),
    )
}

#[test]
fn silk_near_opening_fails() {
    // 竖直描边中心 x = 0.975 mm，边缘 0.9 mm，离开窗边 0.8 mm 恰 0.10 mm
    let body = stroke(975_000, -500_000, 975_000, 500_000);
    let out = audit_silk(&body, top_mask());
    let f = single_fail(&out);
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 100_000 && 100_000 <= upper, "{f}");
    assert!(!f["evidence"].as_array().unwrap().is_empty(), "{f}");
    assert_eq!(entry(&out)["severity"], "warning");

    // 同输入双跑逐字节一致
    let dir = scratch();
    let inputs = [
        write(dir.path(), "silk.gbr", &legend("Positive", &body)),
        write(dir.path(), "mask.gbr", &top_mask()),
    ];
    let profile = profile(dir.path());
    let first = audit_text(&inputs, &profile);
    assert_eq!(first, audit_text(&inputs, &profile));
}

#[test]
fn silk_crossing_opening_fails_at_zero() {
    // 水平描边从开窗中心穿出开窗边
    let out = audit_silk(&stroke(0, 0, 2_000_000, 0), top_mask());
    let f = single_fail(&out);
    assert_eq!(f["measured"]["lower"], 0, "{f}");
}

#[test]
fn silk_inside_opening_fails_by_containment() {
    // R5X5 开窗（边界 ±2.5 mm）内部的短描边：边距离约 2 mm，没有边相交，靠 winding 包含判 0
    let out = audit_silk(
        &stroke(-500_000, 0, 500_000, 0),
        mask("Top", "Negative", "5"),
    );
    let f = single_fail(&out);
    assert_eq!(f["measured"]["lower"], 0, "{f}");
    assert_eq!(f["measured"]["value"], 0, "{f}");
}

#[test]
fn opening_inside_silk_ring_fails_by_containment() {
    // C1.0 描出的 4 mm 方环（每边油墨带宽 1 mm）；R0.4X0.4 开窗整体落在右侧油墨带内
    let body = "%ADD11C,1.0*%\nD11*\nX-2000000Y-2000000D02*\nX2000000Y-2000000D01*\n\
                X2000000Y2000000D01*\nX-2000000Y2000000D01*\nX-2000000Y-2000000D01*\n";
    let opening = "%TF.FileFunction,Soldermask,Top*%\n%TF.FilePolarity,Negative*%\n\
                   %FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n%ADD10R,0.4X0.4*%\nD10*\nX2000000Y0D03*\nM02*\n";
    let out = audit_silk(body, opening.to_owned());
    let f = single_fail(&out);
    assert_eq!(f["measured"]["lower"], 0, "{f}");
    assert_eq!(f["measured"]["value"], 0, "{f}");
}

#[test]
fn silk_far_passes() {
    // 描边边缘离开窗边 1 mm
    let out = audit_silk(&stroke(1_875_000, -500_000, 1_875_000, 500_000), top_mask());
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn silk_at_threshold_straddles() {
    // C0.15 圆头左端最左点 x = 0.8 mm + gap，开窗右边 x = 0.8 mm：间隙恰为阈值 0.15 mm
    let t = 150_000;
    let out = audit_silk(&stroke(875_000 + t, 0, 2_000_000, 0), top_mask());
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
    let f = findings(&out);
    assert_eq!(f.len(), 1, "{out}");
    assert_eq!(f[0]["verdict"], "uncertain", "{}", f[0]);
    assert!(
        f[0]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("interval_straddles_threshold")),
        "{}",
        f[0]
    );
    let (lower, upper) = bounds(&f[0]["measured"]);
    assert!(lower < t && t <= upper, "{}", f[0]);
}

#[test]
fn silk_beyond_widen_passes() {
    let out = audit_silk(&stroke(875_000 + 155_000, 0, 2_000_000, 0), top_mask());
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn no_mask_on_side_is_not_applicable() {
    let out = audit_silk(&stroke(0, 0, 2_000_000, 0), mask("Bot", "Negative", "1.6"));
    let e = entry(&out);
    assert_eq!(e["scope"], "layer:silk.gbr", "{out}");
    assert_eq!(e["verdict"], "not_applicable", "{out}");
    assert_eq!(e["reasons"], json!(["no_mask_layer"]));
}

#[test]
fn no_legend_layer_is_not_applicable() {
    let out = audit_layers(&[("mask.gbr", top_mask())]);
    let e = entry(&out);
    assert_eq!(e["scope"], "board", "{out}");
    assert_eq!(e["verdict"], "not_applicable", "{out}");
    assert_eq!(e["reasons"], json!(["no_legend_layer"]));
}

/// code 的唯一诊断。
fn diagnostic<'a>(out: &'a Value, code: &str) -> &'a Value {
    let found: Vec<&Value> = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == code)
        .collect();
    assert_eq!(found.len(), 1, "{out}");
    found[0]
}

#[test]
fn positive_mask_blocks_silk_scope() {
    let out = audit_silk(&stroke(0, 0, 2_000_000, 0), mask("Top", "Positive", "1.6"));
    let e = entry(&out);
    assert_eq!(e["scope"], "layer:silk.gbr", "{out}");
    assert_eq!(e["verdict"], "blocked", "{out}");
    assert!(findings(&out).is_empty(), "{out}");
    let d = diagnostic(&out, "audit_mask_polarity_unsupported");
    assert!(
        d["affected_outputs"]
            .as_array()
            .unwrap()
            .contains(&json!("layer:silk.gbr/audit/silk_over_pad")),
        "{d}"
    );
}

#[test]
fn negative_legend_is_blocked() {
    let out = audit_layers(&[
        ("silk.gbr", legend("Negative", &stroke(0, 0, 2_000_000, 0))),
        ("mask.gbr", top_mask()),
    ]);
    let e = entry(&out);
    assert_eq!(e["scope"], "layer:silk.gbr", "{out}");
    assert_eq!(e["verdict"], "blocked", "{out}");
    assert!(findings(&out).is_empty(), "{out}");
    let d = diagnostic(&out, "audit_legend_polarity_unsupported");
    assert_eq!(
        d["affected_outputs"],
        json!(["layer:silk.gbr/audit/silk_over_pad"]),
        "{d}"
    );
}
