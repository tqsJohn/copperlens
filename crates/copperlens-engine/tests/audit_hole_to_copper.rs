//! audit hole_to_copper 端到端：孔壁到其他铜的区间包含构造真值、owner 岛排除、possible 同岛只给下界、
//! NPTH 铜环 warning、无功能字段的镀铜孔按 {via, pth} 集合比较（不取最严）、镀铜未知与放量区间、槽孔
//! 按胶囊、tool 直径未定时整层 blocked、无孔为 not_applicable、同输入输出逐字节一致。铜层、Excellon 与
//! profile 都在测试内生成（tempdir）；辅助函数照抄 tests/audit_copper_spacing.rs。所有者：TASK-013

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::run;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest};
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

/// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
fn copper(body: &str) -> String {
    format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n")
}

/// 一条 C0.2 水平走线：(-2 mm, y) → (2 mm, y)，y 为 nm。
fn trace(y: i64) -> String {
    format!("%ADD11C,0.2*%\nD11*\nX-2000000Y{y}D02*\nX2000000Y{y}D01*\n")
}

/// Excellon：M48 头、可选 TA.AperFunction 属性行（attr 为空时没有）、METRIC、T1C<diameter>，体为 body。
fn excellon(attr: &str, diameter: &str, body: &str) -> String {
    let attr = if attr.is_empty() {
        String::new()
    } else {
        format!("; #@! TA.AperFunction,{attr}\n")
    };
    format!("M48\n{attr}METRIC\nT1C{diameter}\n%\nT1\n{body}M30\n")
}

const VIA_DRILL: &str = "Plated,PTH,ViaDrill";

/// hole_to_copper 的三类规则：via 0.2 mm、pth 0.3 mm、npth 0.2 mm；allowance 为 Some 时加
/// params.pth_drill_allowance。
fn profile(dir: &Path, allowance: Option<(&str, &str)>) -> PathBuf {
    profile_with(dir, "0.2mm", allowance)
}

fn profile_with(dir: &Path, via: &str, allowance: Option<(&str, &str)>) -> PathBuf {
    let params = allowance.map_or_else(String::new, |(min, max)| {
        format!(r#""params":{{"pth_drill_allowance":{{"min":"{min}","max":"{max}"}}}},"#)
    });
    write(
        dir,
        "profile.json",
        &format!(
            r#"{{"profile_schema":1,"id":"t","name":"t","sources":[],{params}"rules":[
            {{"check":"hole_to_copper","when":{{"hole_class":"via"}},"threshold":"{via}"}},
            {{"check":"hole_to_copper","when":{{"hole_class":"pth"}},"threshold":"0.3mm"}},
            {{"check":"hole_to_copper","when":{{"hole_class":"npth"}},"threshold":"0.2mm"}}]}}"#
        ),
    )
}

/// audit --profile-file <profile> --checks hole_to_copper 的紧凑 JSON 文本。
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
            checks: vec![AuditCheck::HoleToCopper],
            layer: Vec::new(),
        },
    };
    success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes")
}

/// 一个铜层（copper body）+ 一个钻孔文件（holes.drl）的 audit 输出。
fn audit_board(copper_body: &str, drill: &str, allowance: Option<(&str, &str)>) -> Value {
    let dir = scratch();
    let inputs = [
        write(dir.path(), "l1.gbr", &copper(copper_body)),
        write(dir.path(), "holes.drl", drill),
    ];
    parse(&audit_text(&inputs, &profile(dir.path(), allowance)))
}

fn parse(text: &str) -> Value {
    let out: Value = serde_json::from_str(text).expect("valid JSON");
    assert!(
        diagnostics(&out).iter().all(|d| d["code"] != "internal"),
        "{out}"
    );
    out
}

fn diagnostics(out: &Value) -> &Vec<Value> {
    out["diagnostics"].as_array().expect("diagnostics")
}

fn diagnostic<'a>(out: &'a Value, code: &str) -> &'a Value {
    diagnostics(out)
        .iter()
        .find(|d| d["code"] == code)
        .unwrap_or_else(|| panic!("no {code}: {out}"))
}

/// 唯一的检查级结果。
fn entry(out: &Value) -> &Value {
    let checks = out["data"]["checks"].as_array().expect("checks");
    assert_eq!(checks.len(), 1, "{out}");
    assert_eq!(checks[0]["check"], "hole_to_copper");
    &checks[0]
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

/// 唯一的 finding。
fn finding(out: &Value) -> &Value {
    let f = findings(out);
    assert_eq!(f.len(), 1, "{out}");
    &f[0]
}

fn bounds(measured: &Value) -> (i64, Option<i64>) {
    (
        measured["lower"].as_i64().unwrap(),
        measured["upper"].as_i64(),
    )
}

/// 0.3 mm via 在 (0, 0)，C0.5 焊盘（与走线不相接），走线边到孔壁 gap（nm）。
fn via_near_trace(gap: i64) -> String {
    format!(
        "%ADD10C,0.5*%\nD10*\nX0Y0D03*\n{}",
        trace(150_000 + gap + 100_000)
    )
}

#[test]
fn via_near_trace_fails() {
    let out = audit_board(
        &via_near_trace(150_000),
        &excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n"),
        None,
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    let f = finding(&out);
    assert_eq!(f["verdict"], "fail");
    assert_eq!(f["basis"]["hole_class"], "via");
    assert_eq!(f["basis"]["function"], "via_drill");
    assert_eq!(f["basis"]["plating"], "plated");
    assert_eq!(f["basis"]["diameter_basis"], "tool_diameter");
    let (lower, upper) = bounds(&f["measured"]);
    let upper = upper.expect("bounded");
    assert!(lower <= 150_000 && 150_000 <= upper, "{f}");
    // 证据：孔的源位置 + 走线
    let evidence = f["evidence"].as_array().unwrap();
    assert_eq!(evidence[0]["path"], "holes.drl", "{f}");
    assert!(
        diagnostics(&out)
            .iter()
            .all(|d| d["code"] != "audit_drill_function_unknown"),
        "{out}"
    );
}

#[test]
fn own_pad_is_excluded() {
    let out = audit_board(
        "%ADD10C,1.0*%\nD10*\nX0Y0D03*\n",
        &excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n"),
        None,
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"]["pass"], 1, "{out}");
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn possible_owner_gives_lower_bound_only() {
    // A、B 两个 C2.6 圆真实重叠约 40 nm，内接多边形分开（possible 同岛）；孔在 A 内靠近 B 处，
    // 孔壁到 B 约 0.15 mm
    let body = "%ADD10C,2.6*%\nD10*\nX0Y0D03*\nX2599764Y31906D03*\n";
    let out = audit_board(body, &excellon(VIA_DRILL, "0.300", "X1.0Y0.0\n"), None);
    let f = finding(&out);
    assert_eq!(f["verdict"], "uncertain", "{f}");
    assert!(f["measured"]["upper"].is_null(), "{f}");
    let reasons = f["measured"]["uncertain_reasons"].as_array().unwrap();
    assert!(
        reasons.iter().any(|r| r == "island_contact_undecided"),
        "{f}"
    );
    assert!(f["measured"]["lower"].as_i64().unwrap() <= 150_100, "{f}");
}

#[test]
fn npth_copper_ring_warns() {
    let out = audit_board(
        "%ADD10C,2.0*%\nD10*\nX0Y0D03*\n",
        &excellon("NonPlated,NPTH,ComponentDrill", "1.000", "X0.0Y0.0\n"),
        None,
    );
    let f = finding(&out);
    assert_eq!(f["verdict"], "fail", "{f}");
    assert_eq!(f["threshold"]["severity"], "warning", "{f}");
    assert_eq!(f["threshold"]["candidates"][0]["rule"], "npth_copper_ring");
    assert_eq!(f["threshold"]["comparator"], "min_exclusive");
    assert_eq!(f["measured"]["lower"], 0);
    assert_eq!(f["measured"]["upper"], 0);
    assert_eq!(f["measured"]["bound_kind"], "proven");
    assert_eq!(f["measured"]["method"], "containment");
    assert_eq!(f["basis"]["hole_class"], "npth");
    assert_eq!(f["location"]["x"], 0);
    assert_eq!(f["location"]["y"], 0);
}

#[test]
fn plated_without_function_uses_both_classes() {
    // 孔壁到走线 0.25 mm：介于 via 0.2 mm 与 pth 0.3 mm 之间
    let out = audit_board(
        &via_near_trace(250_000),
        &excellon("Plated,PTH", "0.300", "X0.0Y0.0\n"),
        None,
    );
    let f = finding(&out);
    assert_eq!(
        f["threshold"]["candidates"].as_array().unwrap().len(),
        2,
        "{f}"
    );
    assert_eq!(f["verdict"], "uncertain", "{f}");
    let reasons = f["reasons"].as_array().unwrap();
    assert!(reasons.iter().any(|r| r == "hole_class_undeclared"), "{f}");
    assert_eq!(f["basis"]["hole_class"], "via|pth");
    assert_eq!(f["basis"]["function"], "unknown");
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 250_000 && 250_000 <= upper.unwrap(), "{f}");
    diagnostic(&out, "audit_drill_function_unknown");
}

#[test]
fn plating_unknown_uses_zero_to_max_allowance() {
    let board = via_near_trace(150_000);
    let drill = excellon("", "0.300", "X0.0Y0.0\n");
    let plain = audit_board(&board, &drill, None);
    let widened = audit_board(&board, &drill, Some(("0.05mm", "0.10mm")));
    let d = diagnostic(&widened, "audit_drill_plating_unknown");
    let resolve: Vec<&Value> = d["resolve_with"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["arg"] == "drill_plating")
        .collect();
    assert_eq!(resolve.len(), 2, "{d}");
    let (f0, f1) = (finding(&plain), finding(&widened));
    assert_eq!(f1["basis"]["plating"], "unknown");
    assert_eq!(f1["basis"]["hole_class"], "via|pth|npth");
    let (l0, u0) = bounds(&f0["measured"]);
    let (l1, u1) = bounds(&f1["measured"]);
    assert_eq!(l0 - l1, 50_000, "{f0}\n{f1}");
    assert_eq!(u0, u1, "{f0}\n{f1}");
}

#[test]
fn allowance_shifts_wall() {
    let board = via_near_trace(150_000);
    let drill = excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n");
    let plain = audit_board(&board, &drill, None);
    let widened = audit_board(&board, &drill, Some(("0.05mm", "0.10mm")));
    let (f0, f1) = (finding(&plain), finding(&widened));
    assert_eq!(f0["basis"]["diameter_basis"], "tool_diameter");
    assert_eq!(
        f1["basis"]["diameter_basis"],
        "tool_diameter_plus_allowance"
    );
    let (l0, u0) = bounds(&f0["measured"]);
    let (l1, u1) = bounds(&f1["measured"]);
    assert_eq!(l0 - l1, 50_000, "{f0}\n{f1}");
    assert_eq!(u0.unwrap() - u1.unwrap(), 25_000, "{f0}\n{f1}");
}

#[test]
fn slot_is_capsule() {
    // G85 槽孔 (-1, 0) → (1, 0)、宽 0.3 mm；短走线 (-0.2, 0.35) → (0.2, 0.35)、C0.2：槽段中部到走线边
    // 0.1 mm，两端圆到走线远大于 0.2 mm
    let body = "%ADD11C,0.2*%\nD11*\nX-200000Y350000D02*\nX200000Y350000D01*\n";
    let out = audit_board(
        body,
        &excellon(VIA_DRILL, "0.300", "X-1.0Y0.0G85X1.0Y0.0\n"),
        None,
    );
    let f = finding(&out);
    assert_eq!(f["verdict"], "fail", "{f}");
    let (lower, upper) = bounds(&f["measured"]);
    assert!(lower <= 100_000 && 100_000 <= upper.unwrap(), "{f}");
    let (x, y) = (
        f["location"]["x"].as_i64().unwrap(),
        f["location"]["y"].as_i64().unwrap(),
    );
    assert!((-200_000..=200_000).contains(&x), "{f}");
    assert!((150_000..=250_000).contains(&y), "{f}");
}

#[test]
fn tool_diameter_blocked_blocks_layers() {
    // measure-neg-headless-drill 的输入：没有 M48 头与格式声明的 Excellon
    let headless = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/handwritten/negative/excellon-headless.drl");
    let dir = scratch();
    let bottom =
        copper("%ADD10C,0.5*%\nD10*\nX0Y0D03*\n").replace("Copper,L1,Top", "Copper,L2,Bot");
    let inputs = [
        write(
            dir.path(),
            "l1.gbr",
            &copper("%ADD10C,0.5*%\nD10*\nX0Y0D03*\n"),
        ),
        write(dir.path(), "l2.gbr", &bottom),
        write(
            dir.path(),
            "excellon-headless.drl",
            &fs::read_to_string(headless).expect("fixture"),
        ),
    ];
    let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
    let checks = out["data"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2, "{out}");
    assert!(checks.iter().all(|c| c["verdict"] == "blocked"), "{out}");
    let d = diagnostic(&out, "audit_hole_tool_diameter_blocked");
    let affected: Vec<&str> = d["affected_outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        affected,
        vec![
            "layer:l1.gbr/audit/hole_to_copper",
            "layer:l2.gbr/audit/hole_to_copper"
        ],
        "{d}"
    );
    assert!(
        d["resolve_with"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["arg"] == "excellon_format"),
        "{d}"
    );
    assert_eq!(out["status"], "blocked", "{out}");
}

#[test]
fn no_holes_is_not_applicable() {
    let dir = scratch();
    let inputs = [write(
        dir.path(),
        "l1.gbr",
        &copper("%ADD10C,0.5*%\nD10*\nX0Y0D03*\n"),
    )];
    let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
    let e = entry(&out);
    assert_eq!(e["scope"], "board", "{out}");
    assert_eq!(e["verdict"], "not_applicable");
    assert_eq!(e["reasons"], serde_json::json!(["no_measured_holes"]));
}

#[test]
fn audit_hole_to_copper_is_deterministic() {
    let dir = scratch();
    let body = format!(
        "{}%ADD12C,2.0*%\nD12*\nX3000000Y0D03*\n",
        via_near_trace(150_000)
    );
    let inputs = [
        write(dir.path(), "l1.gbr", &copper(&body)),
        write(
            dir.path(),
            "holes.drl",
            &excellon(
                "Plated,PTH",
                "0.300",
                "X0.0Y0.0\nX3.0Y0.0\nX-1.0Y-1.0G85X1.0Y-1.0\n",
            ),
        ),
    ];
    let profile_file = profile_with(dir.path(), "0.25mm", Some(("0.05mm", "0.10mm")));
    let first = audit_text(&inputs, &profile_file);
    let second = audit_text(&inputs, &profile_file);
    assert_eq!(first, second);
    let out = parse(&first);
    assert!(!findings(&out).is_empty(), "{out}");
}
