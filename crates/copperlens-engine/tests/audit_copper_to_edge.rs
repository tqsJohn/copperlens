//! audit copper_to_edge 端到端（locked D11）：量到 Profile 中心线（不减描边半宽）、routed / vcut 双阈值、
//! 未声明 edge_type 时集合比较、铜跨板框为 0、圆角圆弧区间含解析真值、Profile 层缺失 / 多个、Profile
//! 非描边图元与推断板框的 coverage_loss、同输入输出逐字节一致。Gerber 与 profile 都在测试内生成（tempdir）；
//! 辅助函数照抄 tests/audit_copper_spacing.rs。所有者：TASK-014

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::run;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest, EdgeType};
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

/// 顶层铜：D11 C0.5 flash，圆心 (x, y)（nm）。
fn copper(x: i64, y: i64) -> String {
    format!(
        "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
         %ADD11C,0.5*%\nD11*\nX{x}Y{y}D03*\nM02*\n"
    )
}

/// Profile 层：C0.1 描边 body（4.6 格式，坐标即 nm）。
fn profile_layer(body: &str) -> String {
    format!(
        "%TF.FileFunction,Profile,NP*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
         %ADD10C,0.1*%\nD10*\n{body}M02*\n"
    )
}

/// 10 mm × 10 mm 矩形板框（中心线 x, y ∈ {0, 10 mm}）。
const SQUARE: &str =
    "X0Y0D02*\nX10000000Y0D01*\nX10000000Y10000000D01*\nX0Y10000000D01*\nX0Y0D01*\n";

/// 右上角为 G75 圆角（圆心 (8, 8) mm、半径 2 mm，逆时针 (10, 8) → (8, 10)）的板框。
const ROUNDED: &str = "G75*\nX0Y0D02*\nX10000000Y0D01*\nX10000000Y8000000D01*\n\
    G03X8000000Y10000000I-2000000J0D01*\nG01*\nX0Y10000000D01*\nX0Y0D01*\n";

/// 焊盘边到左边中心线（x = 0）的距离为 gap（nm）的焊盘圆心；离其余三边都 > 4 mm。
fn near_left(gap: i64) -> (i64, i64) {
    (gap + 250_000, 5_000_000)
}

/// copper_to_edge 的 profile：{routed} 0.2 mm、{vcut} 0.4 mm（min_inclusive、error）。
fn profile(dir: &Path) -> PathBuf {
    write(
        dir,
        "profile.json",
        r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[
            {"check":"copper_to_edge","when":{"edge_type":"routed"},"threshold":"0.2mm"},
            {"check":"copper_to_edge","when":{"edge_type":"vcut"},"threshold":"0.4mm"}]}"#,
    )
}

/// audit --profile-file <profile> --checks copper_to_edge [--edge-type] 的紧凑 JSON 文本。
fn audit_text(inputs: &[PathBuf], profile_file: &Path, edge_type: Option<EdgeType>) -> String {
    audit_text_with(inputs, &[], profile_file, edge_type)
}

/// 同 [`audit_text`]，附按文件覆盖参数。
fn audit_text_with(
    inputs: &[PathBuf],
    overrides: &[FileOverride],
    profile_file: &Path,
    edge_type: Option<EdgeType>,
) -> String {
    let req = AuditRequest {
        params: AuditParams {
            inputs: inputs.to_vec(),
            overrides: overrides.to_vec(),
            profile: None,
            profile_file: Some(profile_file.to_path_buf()),
            copper_weight: None,
            mask_color: None,
            edge_type,
            checks: vec![AuditCheck::CopperToEdge],
            layer: Vec::new(),
        },
    };
    success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes")
}

/// 一个铜层 + 给定的 Profile 层（各为 (文件名, 文本)）的 audit 输出。
fn audit(layers: &[(&str, String)], edge_type: Option<EdgeType>) -> Value {
    audit_with(layers, profile, edge_type)
}

/// 同 [`audit`]，profile 文件由 make_profile 在临时目录中写出。
fn audit_with(
    layers: &[(&str, String)],
    make_profile: impl Fn(&Path) -> PathBuf,
    edge_type: Option<EdgeType>,
) -> Value {
    let dir = scratch();
    let inputs: Vec<PathBuf> = layers
        .iter()
        .map(|(name, text)| write(dir.path(), name, text))
        .collect();
    let out: Value =
        serde_json::from_str(&audit_text(&inputs, &make_profile(dir.path()), edge_type)).unwrap();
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

/// 焊盘到 SQUARE 左边中心线 gap 时的 audit 输出。
fn audit_gap(gap: i64, edge_type: Option<EdgeType>) -> Value {
    let (x, y) = near_left(gap);
    audit(
        &[
            ("l1.gbr", copper(x, y)),
            ("edge.gbr", profile_layer(SQUARE)),
        ],
        edge_type,
    )
}

/// 唯一的检查级结果。
fn entry(out: &Value) -> &Value {
    let checks = out["data"]["checks"].as_array().expect("checks");
    assert_eq!(checks.len(), 1, "{out}");
    assert_eq!(checks[0]["check"], "copper_to_edge");
    &checks[0]
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

fn only_finding(out: &Value) -> &Value {
    let f = findings(out);
    assert_eq!(f.len(), 1, "{out}");
    &f[0]
}

fn bounds(measured: &Value) -> (i64, i64) {
    (
        measured["lower"].as_i64().unwrap(),
        measured["upper"].as_i64().expect("bounded"),
    )
}

fn texts(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect()
}

#[test]
fn copper_near_routed_edge_fails() {
    let out = audit_gap(150_000, Some(EdgeType::Routed));
    let e = entry(&out);
    assert!(e["scope"].as_str().unwrap().ends_with("l1.gbr"), "{e}");
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 1, "uncertain": 0}));
    assert_eq!(e["coverage_loss"], json!([]), "{out}");
    let f = only_finding(&out);
    assert_eq!(f["verdict"], "fail");
    assert_eq!(f["basis"]["edge_basis"], "profile_centerline");
    assert!(f["basis"].get("edge_source").is_none(), "{f}");
    assert_eq!(f["basis"]["edge_type"], "routed");
    let layers = texts(&f["layers"]);
    assert_eq!(layers.len(), 2);
    assert!(layers[0].ends_with("l1.gbr") && layers[1].ends_with("edge.gbr"));
    assert_eq!(f["measured"]["method"], "boolean_e6");
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 150_000 && 150_000 <= upper, "{f}");
    // 量到中心线：没有减去 0.05 mm 的描边半宽
    assert!(lower > 100_000, "{f}");
    let candidates = f["threshold"]["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 1, "{f}");
    assert_eq!(candidates[0]["lower"], 200_000);
    // 证据：中心线图元 + 铜图元
    let evidence = f["evidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 2, "{f}");
    assert!(evidence[0]["path"].as_str().unwrap().ends_with("edge.gbr"));
    assert!(evidence[1]["path"].as_str().unwrap().ends_with("l1.gbr"));
}

#[test]
fn undeclared_edge_type_is_set_compared() {
    // 0.3 mm：routed 0.2 mm 下 pass、vcut 0.4 mm 下 fail → uncertain
    let out = audit_gap(300_000, None);
    assert_eq!(out["data"]["context"]["edge_type"]["value"], Value::Null);
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    let f = only_finding(&out);
    assert_eq!(f["verdict"], "uncertain");
    assert!(
        texts(&f["reasons"]).contains(&"edge_type_undeclared"),
        "{f}"
    );
    assert_eq!(f["basis"]["edge_type"], "undeclared");
    assert_eq!(f["threshold"]["candidates"].as_array().unwrap().len(), 2);

    // 0.5 mm：两个阈值下都 pass
    let out = audit_gap(500_000, None);
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty());

    // 0.1 mm：两个阈值下都 fail
    let out = audit_gap(100_000, None);
    assert_eq!(entry(&out)["verdict"], "fail", "{out}");
    assert_eq!(only_finding(&out)["verdict"], "fail");
}

#[test]
fn vcut_threshold_applies() {
    let out = audit_gap(300_000, Some(EdgeType::Vcut));
    assert_eq!(entry(&out)["verdict"], "fail", "{out}");
    let f = only_finding(&out);
    assert_eq!(f["basis"]["edge_type"], "vcut");
    assert_eq!(f["threshold"]["candidates"][0]["lower"], 400_000);
    // 同一焊盘按 routed 为 pass
    let out = audit_gap(300_000, Some(EdgeType::Routed));
    assert_eq!(entry(&out)["verdict"], "pass", "{out}");
}

#[test]
fn edge_at_threshold_straddles() {
    // C0.5 焊盘边到中心线恰为 routed 阈值 0.2 mm：区间跨阈值，只能 uncertain
    let t = 200_000;
    let out = audit_gap(t, Some(EdgeType::Routed));
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
    let f = only_finding(&out);
    assert_eq!(f["verdict"], "uncertain", "{f}");
    assert!(
        texts(&f["reasons"]).contains(&"interval_straddles_threshold"),
        "{f}"
    );
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower < t && t <= upper, "{f}");
}

#[test]
fn edge_beyond_widen_passes() {
    let out = audit_gap(205_000, Some(EdgeType::Routed));
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn copper_crossing_edge_fails_at_zero() {
    // 焊盘圆心在左边中心线上
    let out = audit(
        &[
            ("l1.gbr", copper(0, 5_000_000)),
            ("edge.gbr", profile_layer(SQUARE)),
        ],
        Some(EdgeType::Routed),
    );
    assert_eq!(entry(&out)["verdict"], "fail", "{out}");
    let f = only_finding(&out);
    assert_eq!(f["measured"]["lower"], 0, "{f}");
}

#[test]
fn rounded_corner_arc_contains_truth() {
    // 焊盘圆心 = 圆角圆心 + (3, 4)·320 µm，到圆心 1.6 mm：焊盘边到圆弧的真值 2 − 1.6 − 0.25 = 0.15 mm；
    // 到两条相邻直边的距离都 > 0.9 mm
    let out = audit(
        &[
            ("l1.gbr", copper(8_960_000, 9_280_000)),
            ("edge.gbr", profile_layer(ROUNDED)),
        ],
        Some(EdgeType::Routed),
    );
    assert_eq!(entry(&out)["verdict"], "fail", "{out}");
    let f = only_finding(&out);
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 150_000 && 150_000 <= upper, "{f}");
    assert!(lower > 100_000, "{f}");
}

#[test]
fn no_profile_layer_is_not_applicable() {
    let (x, y) = near_left(150_000);
    let out = audit(&[("l1.gbr", copper(x, y))], Some(EdgeType::Routed));
    let e = entry(&out);
    assert_eq!(e["scope"], "board", "{out}");
    assert_eq!(e["verdict"], "not_applicable");
    assert_eq!(e["reasons"], json!(["no_profile_layer"]));
}

#[test]
fn two_profile_layers_block() {
    let (x, y) = near_left(150_000);
    let out = audit(
        &[
            ("l1.gbr", copper(x, y)),
            ("edge-a.gbr", profile_layer(SQUARE)),
            ("edge-b.gbr", profile_layer(ROUNDED)),
        ],
        Some(EdgeType::Routed),
    );
    let e = entry(&out);
    assert_eq!(e["scope"], "board", "{out}");
    assert_eq!(e["verdict"], "blocked");
    let ambiguous: Vec<&Value> = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "audit_profile_layer_ambiguous")
        .collect();
    assert_eq!(ambiguous.len(), 1, "{out}");
    let d = ambiguous[0];
    assert_eq!(
        d["affected_outputs"],
        json!(["board:board/audit/copper_to_edge"])
    );
    let resolve = d["resolve_with"].as_array().unwrap();
    assert_eq!(resolve.len(), 2, "{d}");
    assert!(resolve.iter().all(|r| r["arg"] == "layer_role"), "{d}");
    assert!(resolve[0]["value"]
        .as_str()
        .unwrap()
        .contains("edge-a.gbr="));
    assert!(resolve[1]["value"]
        .as_str()
        .unwrap()
        .contains("edge-b.gbr="));
}

#[test]
fn profile_flash_items_are_coverage_loss() {
    // 0.5 mm 本应 pass；Profile 层另含一个远处的 flash（不参与距离）
    let (x, y) = near_left(500_000);
    let body = format!("{SQUARE}X5000000Y5000000D03*\n");
    let out = audit(
        &[("l1.gbr", copper(x, y)), ("edge.gbr", profile_layer(&body))],
        Some(EdgeType::Routed),
    );
    let e = entry(&out);
    assert!(
        texts(&e["coverage_loss"]).contains(&"profile_non_draw_items"),
        "{out}"
    );
    assert_ne!(e["verdict"], "pass", "{out}");
}

#[test]
fn audit_copper_to_edge_is_deterministic() {
    let dir = scratch();
    let inputs = [
        write(dir.path(), "a.gbr", &copper(8_960_000, 9_280_000)),
        write(dir.path(), "b.gbr", &copper(100_000, 5_000_000)),
        write(dir.path(), "edge.gbr", &profile_layer(ROUNDED)),
    ];
    let profile = profile(dir.path());
    let first = audit_text(&inputs, &profile, None);
    assert_eq!(first, audit_text(&inputs, &profile, None));
}

#[test]
fn beyond_radius_partial_thresholds_are_uncertain() {
    // profile 只有 routed 阈值、edge_type 未声明：vcut 候选缺阈值；焊盘离板框 ≥ 4.5 mm，在半径外，
    // 与半径内的实体一样按候选集合规则判 uncertain，不判 pass
    let (x, y) = near_left(5_000_000);
    let out = audit_with(
        &[
            ("l1.gbr", copper(x, y)),
            ("edge.gbr", profile_layer(SQUARE)),
        ],
        |dir| {
            write(
                dir,
                "profile.json",
                r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[
                    {"check":"copper_to_edge","when":{"edge_type":"routed"},"threshold":"0.2mm"}]}"#,
            )
        },
        None,
    );
    let e = entry(&out);
    assert!(e["scope"].as_str().unwrap().ends_with("l1.gbr"), "{e}");
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
    assert_eq!(
        e["reasons"],
        json!(["edge_type_undeclared", "threshold_not_provided"])
    );
}

/// 直线段（y = −1001098 nm）与大半径圆弧组成的板框（复现输入 x1098/edge.gbr，逐字节）。
const X1098_EDGE: &str = "%TF.FileFunction,Profile,NP*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n\
    %ADD10C,0.100000*%\nD10*\nG01*\nX500000Y-1001098D02*\nX1000000Y-1001098D01*\nG75*\n\
    X86638Y-1743489D02*\nG03*\nX-1742989Y87504I-4330127J-2500000D01*\nM02*\n";

/// 1 mm × 1 mm 铜 region（复现输入 x1098/top.gbr，逐字节）。
const X1098_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
    G36*\nX0Y0D02*\nX1000000Y0D01*\nX1000000Y1000000D01*\nX0Y1000000D01*\nX0Y0D01*\nG37*\nM02*\n";

#[test]
fn per_pair_limit_drops_overreaching_line_candidate() {
    // 每对的候选上限只用该对中心线基元自身的偏差：routed 1 mm 下，直线对（core 1_001_098）与圆弧对
    // 都超出各自的每对上限，实体在半径外，按 judge_beyond 计数；Profile 层远处的 flash 带来
    // coverage_loss，实体计 uncertain 且不列出区间排除可能真值的 finding
    let edge = X1098_EDGE.replace("M02*\n", "X20000000Y20000000D03*\nM02*\n");
    let out = audit_with(
        &[("top.gbr", X1098_TOP.to_owned()), ("edge.gbr", edge)],
        |dir| {
            write(
                dir,
                "profile.json",
                r#"{"profile_schema":1,"id":"e","name":"e","sources":[],"rules":[{"check":"copper_to_edge","when":{"edge_type":"routed"},"threshold":"1mm"}]}"#,
            )
        },
        Some(EdgeType::Routed),
    );
    assert!(findings(&out).is_empty(), "{out}");
    let e = entry(&out);
    assert_eq!(
        e["counts"],
        json!({"pass": 0, "fail": 0, "uncertain": 1}),
        "{out}"
    );
    assert_eq!(
        e["coverage_loss"],
        json!(["profile_non_draw_items"]),
        "{out}"
    );
}

// ---------------------------------------------------------------------------
// 板框外铜（ISS-20261219-012 方案 B）：包围盒外且不接触中心线的铜岛判 uncertain(copper_outside_outline)；
// 包围盒内的板外铜仍按距离判（ISS-20261219-007）

/// 10 mm × 10 mm 去掉右上 5 mm × 5 mm 的 L 形板框。
const L_SHAPE: &str = "X0Y0D02*\nX10000000Y0D01*\nX10000000Y5000000D01*\nX5000000Y5000000D01*\n\
    X5000000Y10000000D01*\nX0Y10000000D01*\nX0Y0D01*\n";

/// 顶层铜：D11 C0.5 在 a、b（nm）各 flash 一次。
fn two_pads(a: (i64, i64), b: (i64, i64)) -> String {
    format!(
        "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
         %ADD11C,0.5*%\nD11*\nX{}Y{}D03*\nX{}Y{}D03*\nM02*\n",
        a.0, a.1, b.0, b.1
    )
}

#[test]
fn copper_outside_outline_box_is_uncertain() {
    // 焊盘在板框右边外 5 mm：在中心线包围盒外，不能判 pass
    for edge_type in [Some(EdgeType::Routed), None] {
        let out = audit(
            &[
                ("l1.gbr", copper(15_000_000, 5_000_000)),
                ("edge.gbr", profile_layer(SQUARE)),
            ],
            edge_type,
        );
        let e = entry(&out);
        assert_eq!(e["verdict"], "uncertain", "{out}");
        assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
        assert_eq!(e["reasons"], json!(["copper_outside_outline"]), "{out}");
        assert_eq!(e["coverage_loss"], json!([]), "{out}");
        assert!(findings(&out).is_empty(), "{out}");
    }
}

#[test]
fn outside_and_inside_islands_are_counted_separately() {
    let out = audit(
        &[
            (
                "l1.gbr",
                two_pads((5_000_000, 5_000_000), (15_000_000, 5_000_000)),
            ),
            ("edge.gbr", profile_layer(SQUARE)),
        ],
        Some(EdgeType::Routed),
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 1}));
    assert_eq!(e["reasons"], json!(["copper_outside_outline"]), "{out}");
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn outside_island_within_radius_lists_outside_reason() {
    // 焊盘边在左边中心线外 0.3 mm
    let layers = [
        ("l1.gbr", copper(-550_000, 5_000_000)),
        ("edge.gbr", profile_layer(SQUARE)),
    ];
    // 未声明：在 vcut 0.4 mm 的半径内，列出 finding
    let out = audit(&layers, None);
    let e = entry(&out);
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
    let f = only_finding(&out);
    assert_eq!(f["verdict"], "uncertain", "{f}");
    assert_eq!(
        f["reasons"],
        json!(["copper_outside_outline", "edge_type_undeclared"]),
        "{f}"
    );
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 300_000 && 300_000 <= upper, "{f}");

    // routed：在 0.2 mm 半径外，只计数并记 scope reason
    let out = audit(&layers, Some(EdgeType::Routed));
    let e = entry(&out);
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
    assert_eq!(e["reasons"], json!(["copper_outside_outline"]), "{out}");
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn outside_island_closer_than_threshold_stays_fail() {
    // 焊盘边在左边中心线外 0.1 mm：距离判定 fail，不因板外降级
    let out = audit(
        &[
            ("l1.gbr", copper(-350_000, 5_000_000)),
            ("edge.gbr", profile_layer(SQUARE)),
        ],
        Some(EdgeType::Routed),
    );
    assert_eq!(entry(&out)["verdict"], "fail", "{out}");
    let f = only_finding(&out);
    assert_eq!(f["verdict"], "fail", "{f}");
    assert!(
        !texts(&f["reasons"]).contains(&"copper_outside_outline"),
        "{f}"
    );
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 100_000 && 100_000 <= upper, "{f}");
}

#[test]
fn notch_copper_inside_outline_box_is_judged_by_distance() {
    // L 形板凹口内的焊盘在板外、但在中心线包围盒内：只按距离判（已知限制，见 ISS-20261219-007）
    let out = audit(
        &[
            ("l1.gbr", copper(8_000_000, 8_000_000)),
            ("edge.gbr", profile_layer(L_SHAPE)),
        ],
        Some(EdgeType::Routed),
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
}

// ---------------------------------------------------------------------------
// 推断的板框（Altium GM1 回退）：pass 降为 uncertain(profile_inferred)，fail 保留并在 basis 标记

/// 铜层 l1.gbr（X2 声明为顶层铜）与没有 X2 声明的 board.GM1（正文 body）的 audit 输出（routed）；
/// confirmed 为 true 时用 layer_role 确认 GM1 是板框。
fn audit_gm1(copper: String, body: &str, confirmed: bool) -> Value {
    let dir = scratch();
    let gm1 = profile_layer(body).replace("%TF.FileFunction,Profile,NP*%\n", "");
    let inputs = [
        write(dir.path(), "l1.gbr", &copper),
        write(dir.path(), "board.GM1", &gm1),
    ];
    let overrides: Vec<FileOverride> = confirmed
        .then(|| FileOverride {
            file: "board.GM1".to_owned(),
            arg: "layer_role".to_owned(),
            value: "Profile:NP".to_owned(),
        })
        .into_iter()
        .collect();
    let text = audit_text_with(
        &inputs,
        &overrides,
        &profile(dir.path()),
        Some(EdgeType::Routed),
    );
    serde_json::from_str(&text).unwrap()
}

/// 焊盘到 SQUARE 左边中心线 gap 时 [`audit_gm1`] 的输出。
fn audit_gm1_gap(gap: i64, confirmed: bool) -> Value {
    let (x, y) = near_left(gap);
    audit_gm1(copper(x, y), SQUARE, confirmed)
}

#[test]
fn inferred_outline_pass_becomes_uncertain() {
    // 0.5 mm 在搜索半径外，0.205 mm 在搜索半径内：声明板框时都判 pass
    for gap in [500_000, 205_000] {
        let out = audit_gm1_gap(gap, false);
        let e = entry(&out);
        assert_eq!(e["verdict"], "uncertain", "{gap}: {out}");
        assert_eq!(
            e["counts"],
            json!({"pass": 0, "fail": 0, "uncertain": 1}),
            "{gap}"
        );
        assert_eq!(e["coverage_loss"], json!(["profile_inferred"]), "{gap}");
    }
    let out = audit_gm1_gap(500_000, false);
    assert_eq!(entry(&out)["reasons"], json!(["coverage_loss"]), "{out}");
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn inferred_outline_fail_is_kept_and_marked() {
    let out = audit_gm1_gap(150_000, false);
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 1, "uncertain": 0}));
    assert_eq!(e["coverage_loss"], json!(["profile_inferred"]));
    let f = only_finding(&out);
    assert_eq!(f["verdict"], "fail");
    assert_eq!(f["basis"]["edge_source"], "inferred", "{f}");
}

#[test]
fn inferred_and_non_draw_losses_are_sorted() {
    let (x, y) = near_left(500_000);
    let body = format!("{SQUARE}X5000000Y5000000D03*\n");
    let out = audit_gm1(copper(x, y), &body, false);
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(
        e["coverage_loss"],
        json!(["profile_inferred", "profile_non_draw_items"])
    );
}

#[test]
fn inferred_outline_keeps_outside_reason() {
    // 焊盘在板框右边外 5 mm
    let out = audit_gm1(copper(15_000_000, 5_000_000), SQUARE, false);
    let e = entry(&out);
    assert_eq!(e["counts"], json!({"pass": 0, "fail": 0, "uncertain": 1}));
    assert_eq!(
        e["reasons"],
        json!(["copper_outside_outline", "coverage_loss"]),
        "{out}"
    );
}

#[test]
fn confirmed_outline_has_no_profile_inferred() {
    let out = audit_gm1_gap(500_000, true);
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"], json!({"pass": 1, "fail": 0, "uncertain": 0}));
    assert_eq!(e["coverage_loss"], json!([]));

    let out = audit_gm1_gap(150_000, true);
    assert_eq!(entry(&out)["verdict"], "fail", "{out}");
    assert!(
        only_finding(&out)["basis"].get("edge_source").is_none(),
        "{out}"
    );
}
