//! audit copper_spacing 端到端：阈值模式线距的判定、区间包含构造真值、半径外岛对按 judge_beyond 计数、
//! possible 同岛对为 uncertain、每 scope 最多列出 100 条、无铜层 / 单岛为 not_applicable、同输入输出
//! 逐字节一致。Gerber 与 profile 都在测试内生成（tempdir）；辅助函数照抄 tests/measure_interval.rs 与
//! tests/audit_run.rs。所有者：TASK-009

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

/// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
fn copper(body: &str) -> String {
    format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n")
}

/// 远处的 Clear 矩形 region（不碰任何铜，偏差为 0）：只为让该层走布尔路径。
const FAR_CLEAR: &str = "%LPC*%\nG36*\nX10000000Y10000000D02*\nX10100000Y10000000D01*\n\
    X10100000Y10100000D01*\nX10000000Y10100000D01*\nX10000000Y10000000D01*\nG37*\n";

/// 两个 C0.5 圆，圆心距 500000 + gap（nm）。
fn two_circles(gap: i64) -> String {
    format!("%ADD10C,0.5*%\nD10*\nX0Y0D03*\nX{}Y0D03*\n", 500_000 + gap)
}

/// copper_spacing 的单规则 profile（min_inclusive、error）。
fn profile(dir: &Path, threshold: &str) -> PathBuf {
    write(
        dir,
        "profile.json",
        &format!(
            r#"{{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{{"check":"copper_spacing","when":{{}},"threshold":"{threshold}"}}]}}"#
        ),
    )
}

/// audit --profile-file <profile> --checks copper_spacing 的紧凑 JSON 文本。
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
            checks: vec![AuditCheck::CopperSpacing],
            layer: Vec::new(),
        },
    };
    success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes")
}

/// 单个铜层（body）在阈值 threshold 下的 audit 输出。
fn audit_layer(body: &str, threshold: &str) -> Value {
    audit_layer_with(body, |dir| profile(dir, threshold))
}

/// 同 [`audit_layer`]，profile 文件由 make_profile 在临时目录中写出。
fn audit_layer_with(body: &str, make_profile: impl Fn(&Path) -> PathBuf) -> Value {
    let dir = scratch();
    let layer = write(dir.path(), "l1.gbr", &copper(body));
    let out: Value =
        serde_json::from_str(&audit_text(&[layer], &make_profile(dir.path()))).expect("valid JSON");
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
    assert_eq!(checks[0]["check"], "copper_spacing");
    &checks[0]
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

fn bounds(measured: &Value) -> (i64, Option<i64>) {
    (
        measured["lower"].as_i64().unwrap(),
        measured["upper"].as_i64(),
    )
}

#[test]
fn spacing_fail_interval_contains_truth() {
    let out = audit_layer(&two_circles(400_000), "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["counts"]["fail"], 1);
    let f = findings(&out);
    assert_eq!(f.len(), 1, "{out}");
    assert_eq!(f[0]["verdict"], "fail");
    assert_eq!(f[0]["decided_on"], "upper");
    assert_eq!(f[0]["basis"]["net_basis"], "geometric_island");
    assert_eq!(f[0]["basis"]["route"], "pairs");
    let (lower, upper) = bounds(&f[0]["measured"]);
    let upper = upper.expect("bounded");
    assert!(lower <= 400_000 && 400_000 <= upper, "{}", f[0]);
    assert_eq!(f[0]["evidence"].as_array().unwrap().len(), 2);
}

#[test]
fn spacing_pass_has_no_findings() {
    let out = audit_layer(&two_circles(600_000), "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert!(e["counts"]["pass"].as_u64().unwrap() >= 1, "{out}");
    assert_eq!(e["counts"]["fail"], 0);
    assert_eq!(e["counts"]["uncertain"], 0);
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn spacing_equal_threshold_passes() {
    // 解析路径（圆 / 圆）的间隙精确等于 0.5 mm：min_inclusive 判 pass
    let out = audit_layer(&two_circles(500_000), "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn spacing_far_islands_pass_not_not_applicable() {
    let out = audit_layer(&two_circles(5_000_000), "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
}

#[test]
fn single_island_is_not_applicable() {
    // 两个重叠的圆是同一个岛
    let out = audit_layer(&two_circles(-200_000), "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "not_applicable", "{out}");
    assert_eq!(e["reasons"], json!(["fewer_than_two_islands"]));
    assert!(e["counts"].is_null());
}

#[test]
fn boolean_route_contains_truth() {
    let out = audit_layer(&format!("{}{FAR_CLEAR}", two_circles(400_000)), "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert!(e["coverage_loss"].as_array().unwrap().is_empty(), "{out}");
    let f = findings(&out);
    assert_eq!(f.len(), 1, "{out}");
    assert_eq!(f[0]["measured"]["method"], "boolean_e6");
    assert_eq!(f[0]["measured"]["bound_kind"], "empirical");
    assert_eq!(f[0]["basis"]["route"], "boolean");
    let (lower, upper) = bounds(&f[0]["measured"]);
    let upper = upper.expect("bounded");
    assert!(lower <= 400_000 && 400_000 <= upper, "{}", f[0]);
    assert!(!f[0]["evidence"].as_array().unwrap().is_empty());
}

#[test]
fn possible_contact_is_uncertain() {
    // TASK-002 用例 1：A、B 真实重叠约 40 nm 但内接多边形分开（possible 同岛）；C 与 A 相距 0.6 mm
    let body =
        format!("%ADD10C,2.6*%\nD10*\nX0Y0D03*\nX2599764Y31906D03*\nX-3200000Y0D03*\n{FAR_CLEAR}");
    let out = audit_layer(&body, "1mm");
    let undecided: Vec<&Value> = findings(&out)
        .iter()
        .filter(|f| f["measured"]["upper"].is_null())
        .collect();
    assert_eq!(undecided.len(), 1, "{out}");
    let f = undecided[0];
    assert_eq!(f["verdict"], "uncertain", "{f}");
    assert_eq!(f["measured"]["uncertain"], true);
    assert!(
        f["measured"]["uncertain_reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("island_contact_undecided")),
        "{f}"
    );
    // possible 不同岛的 A–C（0.6 mm < 1 mm）为 fail，区间含真值
    let apart: Vec<&Value> = findings(&out)
        .iter()
        .filter(|f| !f["measured"]["upper"].is_null())
        .collect();
    assert_eq!(apart.len(), 1, "{out}");
    assert_eq!(apart[0]["verdict"], "fail");
    let (lower, upper) = bounds(&apart[0]["measured"]);
    assert!(
        lower <= 600_000 && 600_000 <= upper.unwrap(),
        "{}",
        apart[0]
    );
    let e = entry(&out);
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 1, "uncertain": 1}));
}

#[test]
fn listing_caps_at_100() {
    // 150 对相距 0.1 mm 的 C0.5 圆，排成 15 × 10 的格子，对与对之间相距 ≥ 2.5 mm
    let mut body = String::from("%ADD10C,0.5*%\nD10*\n");
    for k in 0..150i64 {
        let (x, y) = ((k % 15) * 3_000_000, (k / 15) * 3_000_000);
        body.push_str(&format!("X{x}Y{y}D03*\nX{}Y{y}D03*\n", x + 600_000));
    }
    let out = audit_layer(&body, "0.5mm");
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{e}");
    assert_eq!(e["listed"], 100, "{e}");
    assert_eq!(e["suppressed"], 50, "{e}");
    assert_eq!(e["counts"]["fail"], 150, "{e}");
    assert_eq!(e["counts"]["uncertain"], 0, "{e}");
    // 300 个岛：其余 300·299/2 − 150 个岛对在半径外，按 judge_beyond 计数（全部候选有阈值 → pass）
    assert_eq!(e["counts"]["pass"], 300 * 299 / 2 - 150, "{e}");
    assert_eq!(findings(&out).len(), 100);
}

#[test]
fn beyond_radius_partial_thresholds_are_uncertain() {
    // profile 只有 1oz 阈值、copper_weight 未声明（无 --copper-weight、无 gbrjob）：其余铜厚候选缺阈值；
    // 两圆相距 5 mm，在半径外，与半径内的岛对一样按候选集合规则判 uncertain，不判 pass
    let out = audit_layer_with(&two_circles(5_000_000), |dir| {
        write(
            dir,
            "profile.json",
            r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[
                {"check":"copper_spacing","when":{"copper_weight":"1oz"},"threshold":"0.1mm"}]}"#,
        )
    });
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(e["counts"]["uncertain"], 1, "{e}");
    assert_eq!(
        e["reasons"],
        json!(["copper_weight_undeclared", "threshold_not_provided"])
    );
}

#[test]
fn beyond_radius_uncertain_is_not_suppressed() {
    // 20 个 C1.5 圆（5 × 4 格、间距 2 mm），190 个岛对全在半径外、按候选集合判 uncertain：
    // 计入 counts，不列出，不计入 suppressed（suppressed 只计 100 条上限的截断）
    let mut body = String::from("%ADD10C,1.5*%\nD10*\n");
    for i in 0..5i64 {
        for j in 0..4i64 {
            body.push_str(&format!("X{}Y{}D03*\n", 2_000_000 * i, 2_000_000 * j));
        }
    }
    let out = audit_layer_with(&body, |dir| {
        write(
            dir,
            "profile.json",
            r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[
                {"check":"copper_spacing","when":{"copper_weight":"1oz"},"threshold":"0.1mm"}]}"#,
        )
    });
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(
        e["counts"],
        json!({"pass": 0, "fail": 0, "uncertain": 190}),
        "{e}"
    );
    assert_eq!(e["listed"], 0, "{e}");
    assert_eq!(e["suppressed"], 0, "{e}");
    assert!(e["worst"].is_null(), "{e}");
    assert_eq!(
        e["reasons"],
        json!(["copper_weight_undeclared", "threshold_not_provided"])
    );
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn no_copper_layer_is_not_applicable() {
    let dir = scratch();
    let drill = write(
        dir.path(),
        "board-PTH.drl",
        "M48\n;FORMAT={-:-/ absolute / metric / decimal}\n; #@! TF.FileFunction,Plated,1,2,PTH\n\
         FMAT,2\nMETRIC\nT01C0.300\n%\nG90\nG05\nT01\nX1.0Y1.0\nM30\n",
    );
    let text = audit_text(&[drill], &profile(dir.path(), "0.5mm"));
    let out: Value = serde_json::from_str(&text).unwrap();
    let e = entry(&out);
    assert_eq!(e["scope"], "board", "{out}");
    assert_eq!(e["verdict"], "not_applicable");
    assert_eq!(e["reasons"], json!(["no_copper_layer"]));
}

#[test]
fn audit_copper_spacing_is_deterministic() {
    let dir = scratch();
    let body =
        format!("%ADD10C,2.6*%\nD10*\nX0Y0D03*\nX2599764Y31906D03*\nX-3200000Y0D03*\n{FAR_CLEAR}");
    let inputs = [
        write(dir.path(), "a.gbr", &copper(&body)),
        write(dir.path(), "b.gbr", &copper(&two_circles(400_000))),
    ];
    let profile = profile(dir.path(), "1mm");
    let first = audit_text(&inputs, &profile);
    assert_eq!(first, audit_text(&inputs, &profile));
}
