//! audit mask_bridge 端到端：开窗岛间阻焊桥的判定、区间包含构造真值、重叠开窗没有桥、未声明文件
//! 极性与 Negative 同样检查、Positive 阻焊层明确 blocked、无阻焊层为 not_applicable、同输入输出逐字节
//! 一致。Gerber 与 profile 都在测试内生成（tempdir）；辅助函数照抄 tests/audit_copper_spacing.rs。
//! 所有者：TASK-011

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

const NEGATIVE: &str = "%TF.FilePolarity,Negative*%\n";
const POSITIVE: &str = "%TF.FilePolarity,Positive*%\n";

/// 顶层阻焊 Gerber：X2 角色 + polarity 行（可为空）+ 4.6 格式（坐标即 nm）+ body。
fn mask(polarity: &str, body: &str) -> String {
    format!(
        "%TF.FileFunction,Soldermask,Top*%\n{polarity}%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n"
    )
}

/// 两个 R1.6X1.6 开窗 flash，边距 gap（nm；负值为重叠）。
fn two_openings(gap: i64) -> String {
    format!(
        "%ADD10R,1.6X1.6*%\nD10*\nX0Y0D03*\nX{}Y0D03*\n",
        1_600_000 + gap
    )
}

/// 两个 C1.6 圆形开窗 flash，边距 gap（nm）。单独出现时走图元对路径（route = "pairs"），
/// 圆-圆距离解析精确（analytic / proven）。
fn two_round_openings(gap: i64) -> String {
    format!(
        "%ADD10C,1.6*%\nD10*\nX0Y0D03*\nX{}Y0D03*\n",
        1_600_000 + gap
    )
}

/// 远处的 Clear 矩形 region（不碰任何开窗）：只为让该层走布尔路径（route = "boolean"）。
const FAR_CLEAR: &str = "%LPC*%\nG36*\nX10000000Y10000000D02*\nX10100000Y10000000D01*\nX10100000Y10100000D01*\nX10000000Y10100000D01*\nX10000000Y10000000D01*\nG37*\n";

/// mask_bridge 的单规则 profile（min_inclusive、error）。
fn profile(dir: &Path) -> PathBuf {
    write(
        dir,
        "profile.json",
        r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"mask_bridge","when":{},"threshold":"0.10mm"}]}"#,
    )
}

/// audit --profile-file <profile> --checks mask_bridge 的紧凑 JSON 文本。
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
            checks: vec![AuditCheck::MaskBridge],
            layer: Vec::new(),
        },
    };
    success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes")
}

/// 单个阻焊层文件（text）的 audit 输出；断言没有 internal。
fn audit_file(name: &str, text: &str) -> Value {
    let dir = scratch();
    let layer = write(dir.path(), name, text);
    let out: Value =
        serde_json::from_str(&audit_text(&[layer], &profile(dir.path()))).expect("valid JSON");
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

/// 唯一的检查级结果。
fn entry(out: &Value) -> &Value {
    let checks = out["data"]["checks"].as_array().expect("checks");
    assert_eq!(checks.len(), 1, "{out}");
    assert_eq!(checks[0]["check"], "mask_bridge");
    &checks[0]
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

#[test]
fn narrow_bridge_fails() {
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &two_openings(80_000)));
    let e = entry(&out);
    assert_eq!(e["scope"], "layer:mask.gbr", "{out}");
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["counts"]["fail"], 1);
    let f = findings(&out);
    assert_eq!(f.len(), 1, "{out}");
    assert_eq!(f[0]["verdict"], "fail");
    assert_eq!(f[0]["basis"]["net_basis"], "geometric_island");
    assert_eq!(f[0]["basis"]["opening_operand"], "compose");
    assert_eq!(f[0]["basis"]["mask_polarity"], "negative");
    let lower = f[0]["measured"]["lower"].as_i64().unwrap();
    let upper = f[0]["measured"]["upper"].as_i64().expect("bounded");
    assert!(lower <= 80_000 && 80_000 <= upper, "{}", f[0]);
}

#[test]
fn wide_bridge_passes() {
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &two_openings(120_000)));
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn merged_openings_have_no_bridge() {
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &two_openings(-100_000)));
    let e = entry(&out);
    assert_eq!(e["verdict"], "not_applicable", "{out}");
    assert_eq!(e["reasons"], json!(["fewer_than_two_islands"]));
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn mask_without_file_polarity_is_checked() {
    for gap in [80_000, 120_000] {
        let negative = audit_file("mask.gbr", &mask(NEGATIVE, &two_openings(gap)));
        let unspecified = audit_file("mask.gbr", &mask("", &two_openings(gap)));
        let (e_neg, e_un) = (entry(&negative), entry(&unspecified));
        assert_eq!(e_neg, e_un, "{negative}\n{unspecified}");
        let (f_neg, f_un) = (findings(&negative), findings(&unspecified));
        assert_eq!(f_neg.len(), f_un.len());
        for (n, u) in f_neg.iter().zip(f_un) {
            assert_eq!(n["verdict"], u["verdict"]);
            assert_eq!(n["measured"], u["measured"]);
            assert_eq!(u["basis"]["mask_polarity"], "unspecified");
        }
    }
}

#[test]
fn positive_mask_is_blocked() {
    let out = audit_file("mask.gbr", &mask(POSITIVE, &two_openings(80_000)));
    let e = entry(&out);
    assert_eq!(e["scope"], "layer:mask.gbr", "{out}");
    assert_eq!(e["verdict"], "blocked", "{out}");
    let d = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "audit_mask_polarity_unsupported")
        .unwrap_or_else(|| panic!("no audit_mask_polarity_unsupported: {out}"));
    assert!(
        d["affected_outputs"]
            .as_array()
            .unwrap()
            .contains(&json!("layer:mask.gbr/audit/mask_bridge")),
        "{d}"
    );
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn no_mask_layer_is_not_applicable() {
    let copper = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
        %ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n";
    let out = audit_file("l1.gbr", copper);
    let e = entry(&out);
    assert_eq!(e["scope"], "board", "{out}");
    assert_eq!(e["verdict"], "not_applicable");
    assert_eq!(e["reasons"], json!(["no_mask_layer"]));
}

#[test]
fn audit_mask_bridge_is_deterministic() {
    let dir = scratch();
    let inputs = [
        write(dir.path(), "a.gbr", &mask(NEGATIVE, &two_openings(80_000))),
        write(
            dir.path(),
            "b.gbr",
            &mask("", &format!("{}X0Y3000000D03*\n", two_openings(50_000))),
        ),
    ];
    let profile = profile(dir.path());
    let first = audit_text(&inputs, &profile);
    assert_eq!(first, audit_text(&inputs, &profile));
}

/// 唯一 finding 的 measured（lower, upper, method, bound_kind）与 basis.route。
fn measured(f: &Value) -> (i64, i64, &str, &str, &str) {
    let m = &f["measured"];
    (
        m["lower"].as_i64().unwrap(),
        m["upper"].as_i64().expect("bounded"),
        m["method"].as_str().unwrap(),
        m["bound_kind"].as_str().unwrap(),
        f["basis"]["route"].as_str().unwrap(),
    )
}

#[test]
fn bridge_round_openings_at_threshold_is_proven_pass() {
    // 图元对路径下圆-圆间隙解析精确：gap = t 区间退化为 [t, t]（proven），min_inclusive 判 pass
    let t = 100_000;
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &two_round_openings(t)));
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");

    // 同几何 gap = t − 1：同一路径给出精确的 [t − 1, t − 1] 并判 fail，证明 gap = t 的 pass 来自精确区间
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &two_round_openings(t - 1)));
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 1, "uncertain": 0}));
    let f = findings(&out);
    assert_eq!(f.len(), 1, "{out}");
    assert_eq!(f[0]["verdict"], "fail", "{}", f[0]);
    assert_eq!(
        measured(&f[0]),
        (t - 1, t - 1, "analytic", "proven", "pairs"),
        "{}",
        f[0]
    );
}

#[test]
fn bridge_at_threshold_straddles() {
    // 同样的两个圆形开窗（间隙恰为阈值 0.10 mm），远处加一个 Clear region 迫使走布尔路径：
    // 区间带 slack 跨阈值，只能 uncertain
    let t = 100_000;
    let body = format!("{}{FAR_CLEAR}", two_round_openings(t));
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &body));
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
    let (lower, upper, method, bound_kind, route) = measured(&f[0]);
    assert_eq!(
        (method, bound_kind, route),
        ("boolean_e6", "empirical", "boolean"),
        "{}",
        f[0]
    );
    assert!(lower < t && t <= upper, "{}", f[0]);
}

#[test]
fn bridge_beyond_widen_passes() {
    // 与 bridge_at_threshold_straddles 同为布尔路径，间隙 t + 5 µm 远超 2·widen：回到确定 pass
    let body = format!("{}{FAR_CLEAR}", two_round_openings(105_000));
    let out = audit_file("mask.gbr", &mask(NEGATIVE, &body));
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");
}
