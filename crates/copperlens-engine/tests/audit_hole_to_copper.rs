//! audit hole_to_copper 端到端：孔壁到其他铜的区间包含构造真值、owner 岛排除、possible 同岛只给下界、
//! NPTH 铜环 warning、无功能字段的镀铜孔按 {via, pth} 集合比较（不取最严）、镀铜未知与放量区间、槽孔
//! 按胶囊、tool 直径未定时整层 blocked、无孔为 not_applicable、同输入输出逐字节一致。铜层、Excellon 与
//! profile 都在测试内生成（tempdir）；辅助函数照抄 tests/audit_copper_spacing.rs。所有者：TASK-013

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::run;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest, ProfileId};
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
    audit_text_with(inputs, profile_file, &[])
}

fn audit_text_with(inputs: &[PathBuf], profile_file: &Path, overrides: &[FileOverride]) -> String {
    let req = AuditRequest {
        params: AuditParams {
            inputs: inputs.to_vec(),
            overrides: overrides.to_vec(),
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
fn hole_at_threshold_straddles() {
    // 走线边到孔壁恰为 via 阈值 0.2 mm：区间跨阈值，只能 uncertain
    let t = 200_000;
    let out = audit_board(
        &via_near_trace(t),
        &excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n"),
        None,
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 0, "fail": 0, "uncertain": 1}),
        "{out}"
    );
    let f = finding(&out);
    assert_eq!(f["verdict"], "uncertain", "{f}");
    let reasons = f["reasons"].as_array().unwrap();
    assert!(
        reasons.iter().any(|r| r == "interval_straddles_threshold"),
        "{f}"
    );
    let (lower, upper) = bounds(&f["measured"]);
    let upper = upper.expect("bounded");
    assert!(lower < t && t <= upper, "{f}");
}

#[test]
fn hole_beyond_widen_passes() {
    let out = audit_board(
        &via_near_trace(205_000),
        &excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n"),
        None,
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 1, "fail": 0, "uncertain": 0}),
        "{out}"
    );
    assert!(findings(&out).is_empty(), "{out}");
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

/// 没有刀径的槽旁有直径已知的孔：只跳过这些槽，已知孔的 fail 保留，pass 改为 uncertain。Allegro 的 .rou 不给格式
/// 也一样：给出格式后仍没有刀径。孔位未知而有刀径的文件仍阻断。
#[test]
fn holes_without_diameter_are_skipped_beside_sized_holes() {
    let near = excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n");
    let slot = "G90\nT01\nG00X3.0Y3.0\nM15\nG01X4.0Y3.0\nM16\nM30\n";
    let declared = format!("M48\nMETRIC\n%\n{slot}");
    let rou = slot.replace(".0", "0000");
    let undeclared = "%\nT02C0.3\nX010000Y010000\nM30\n";
    let (fails, passes) = (via_near_trace(150_000), trace(5_000_000));
    for (body, name, text, verdict) in [
        (&fails, "slots.rou", declared.as_str(), "fail"),
        (&passes, "slots.rou", declared.as_str(), "uncertain"),
        (&fails, "slots.rou", rou.as_str(), "fail"),
        (&passes, "slots.rou", rou.as_str(), "uncertain"),
        (&fails, "more.drl", undeclared, "blocked"),
    ] {
        let dir = scratch();
        let inputs = [
            write(dir.path(), "l1.gbr", &copper(body)),
            write(dir.path(), "holes.drl", &near),
            write(dir.path(), name, text),
        ];
        let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
        let e = entry(&out);
        assert_eq!(e["verdict"], verdict, "{out}");
        let d = diagnostic(&out, "audit_hole_tool_diameter_blocked");
        assert_eq!(d["spans"][0]["path"], name, "{d}");
        let skipped = verdict != "blocked";
        assert_eq!(
            d["affected_outputs"] == serde_json::json!([]),
            skipped,
            "{d}"
        );
        if skipped {
            assert_eq!(e["coverage_loss"][0], "holes_may_be_missing", "{out}");
            let message = d["message"].as_str().expect("message");
            assert!(
                message.contains("excellon_tool_undefined@slots.rou:"),
                "{d}"
            );
        }
    }

    // 整包没有直径已知的孔时不跳过
    let dir = scratch();
    let inputs = [
        write(dir.path(), "l1.gbr", &copper(&passes)),
        write(dir.path(), "slots.rou", &declared),
    ];
    let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
    assert_eq!(entry(&out)["verdict"], "blocked", "{out}");
}

/// 没有选刀的 .rou：槽不属于任何 tool，给不给 excellon_format 都没有刀径，与刀径未知的槽一样跳过。同一文件中有孔
/// 在给出格式后可能有直径时仍阻断。
#[test]
fn slots_without_tool_select_are_skipped_beside_sized_holes() {
    let near = excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n");
    let route = "G00X030000Y030000\nM15\nG01X040000Y030000\nM16\n";
    let rou = format!("%\nG90\n{route}M30\n");
    let with_tool = |tool: &str| format!("%\nG90\n{route}{tool}{route}M30\n");
    let two_tools = "%\nT01\nX010000Y010000\nT02C0.3\nX020000Y010000\nM30\n";
    let format = |file: &str| FileOverride {
        file: file.to_owned(),
        arg: "excellon_format".to_owned(),
        value: "metric,tz,3:3".to_owned(),
    };
    let (fails, passes) = (via_near_trace(150_000), trace(5_000_000));
    // 每行：文件、不给格式的判定、给出格式的判定（铜层本身为 fail）
    for (name, text, before, after) in [
        ("slots.rou", rou.as_str(), "fail", "fail"),
        ("slots.rou", &with_tool("T01\n"), "fail", "fail"),
        // 给出格式后 T02 有直径
        ("slots.rou", &with_tool("T02C0.3\n"), "blocked", "blocked"),
        ("more.drl", two_tools, "blocked", "fail"),
    ] {
        for (overrides, verdict) in [(vec![], before), (vec![format(name)], after)] {
            for body in [&fails, &passes] {
                let dir = scratch();
                let inputs = [
                    write(dir.path(), "l1.gbr", &copper(body)),
                    write(dir.path(), "holes.drl", &near),
                    write(dir.path(), name, text),
                ];
                let profile = profile(dir.path(), None);
                let out = parse(&audit_text_with(&inputs, &profile, &overrides));
                let expected = if verdict == "fail" && std::ptr::eq(body, &passes) {
                    "uncertain"
                } else {
                    verdict
                };
                let e = entry(&out);
                assert_eq!(e["verdict"], expected, "{text}: {out}");
                assert_eq!(e["counts"]["pass"].as_u64().unwrap_or(0), 0, "{out}");
                let d = diagnostic(&out, "audit_hole_tool_diameter_blocked");
                assert_eq!(d["spans"][0]["path"], name, "{d}");
                if text == rou {
                    let message = d["message"].as_str().expect("message");
                    assert!(
                        message.starts_with("the hole(s) in slots.rou have no determined"),
                        "{d}"
                    );
                    assert!(
                        message.contains("excellon_tool_change_missing@slots.rou:"),
                        "{d}"
                    );
                }
            }
        }
    }

    // 有刀径的刀只有读不出的孔：旁边有没有选刀的文件时也不跳过
    let dir = scratch();
    let unread = "M48\nMETRIC\nT1C0.300\n%\nT1\nX1.0Y1.0,\nM30\n";
    let inputs = [
        write(dir.path(), "l1.gbr", &copper(&fails)),
        write(dir.path(), "holes.drl", &near),
        write(dir.path(), "slots.rou", &rou),
        write(dir.path(), "unread.drl", unread),
    ];
    let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
    assert_eq!(entry(&out)["verdict"], "blocked", "{out}");
}

/// 可能漏读钻孔（同目录有无法识别的 .drl，或钻孔文件没有 M30）：不给 pass，已读到的孔的 fail 保留；一个孔也没有
/// 读到时阻断，不给 no_measured_holes。
#[test]
fn missing_holes_never_pass() {
    let near = excellon(VIA_DRILL, "0.300", "X0.0Y0.0\n");
    let cut = near.replace("M30\n", "");
    let empty = "M48\nMETRIC\nT1C0.300\n%\nM30\n";
    // 铜到孔壁 0.15 mm（via 阈值 0.2 mm）与远处的铜
    let (fails, passes) = (via_near_trace(150_000), trace(5_000_000));
    for (body, drill, lost, status, verdict) in [
        (&fails, near.as_str(), true, "ok", "fail"),
        (&fails, cut.as_str(), false, "ok", "fail"),
        (&passes, near.as_str(), false, "ok", "pass"),
        (&passes, near.as_str(), true, "ok", "uncertain"),
        (&passes, cut.as_str(), false, "ok", "uncertain"),
        (&passes, empty, true, "blocked", "blocked"),
        (&passes, empty, false, "ok", "not_applicable"),
    ] {
        let dir = scratch();
        let mut inputs = vec![
            write(dir.path(), "l1.gbr", &copper(body)),
            write(dir.path(), "holes.drl", drill),
        ];
        if lost {
            inputs.push(write(dir.path(), "more.drl", "not a drill file"));
        }
        let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
        assert_eq!(out["status"], status, "{out}");
        let e = entry(&out);
        assert_eq!(e["verdict"], verdict, "{out}");
        let missed = e["coverage_loss"]
            .as_array()
            .is_some_and(|l| l.iter().any(|r| r == "holes_may_be_missing"));
        // 缺口也作用到逐个实体的计数
        let passed = e["counts"]["pass"].as_u64().unwrap_or(0);
        assert_eq!(passed > 0, verdict == "pass", "{out}");
        assert_eq!(missed, status == "ok" && (lost || drill == cut), "{out}");
        assert_eq!(
            findings(&out).len(),
            usize::from(verdict == "fail"),
            "{out}"
        );
        if verdict == "blocked" {
            let d = diagnostic(&out, "audit_hole_tool_diameter_blocked");
            let message = d["message"].as_str().expect("message");
            assert!(
                message.contains("ingest_suspected_drill@more.drl:0"),
                "{message}"
            );
        }
    }

    // 没有孔而格式未声明的钻孔文件不遮住真正漏读的文件
    let dir = scratch();
    let inputs = [
        write(dir.path(), "l1.gbr", &copper(&passes)),
        write(dir.path(), "empty.drl", "M48\nT1C0.300\n%\nM30\n"),
        write(dir.path(), "more.drl", "not a drill file"),
    ];
    let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
    assert_eq!(entry(&out)["verdict"], "blocked", "{out}");
    let named = out["diagnostics"].as_array().expect("diagnostics");
    assert!(
        named.iter().any(|d| {
            d["code"] == "audit_hole_tool_diameter_blocked" && d["spans"][0]["path"] == "more.drl"
        }),
        "{out}"
    );
}

/// Gerber 钻孔层的槽里有一个已读到的圆孔：槽可能漏读，不给 pass；Excellon 有同一条槽时照常。
#[test]
fn slot_over_read_hole_never_passes() {
    let milling = "%TF.FileFunction,Plated,1,2,PTH,Route*%\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n\
                   %ADD10C,0.3*%\nD10*\nX-300000Y0D02*\nX300000Y0D01*\nM02*\n";
    for (body, verdict) in [
        ("X0.0Y0.0\n", "uncertain"),
        ("X0.0Y0.0\nX-0.3Y0.0G85X0.3Y0.0\n", "pass"),
    ] {
        let dir = scratch();
        let inputs = [
            write(dir.path(), "l1.gbr", &copper(&trace(5_000_000))),
            write(dir.path(), "holes.drl", &excellon(VIA_DRILL, "0.300", body)),
            write(dir.path(), "milling.gbr", milling),
        ];
        let out = parse(&audit_text(&inputs, &profile(dir.path(), None)));
        assert_eq!(entry(&out)["verdict"], verdict, "{out}");
        let named = diagnostics(&out).iter().any(|d| {
            d["code"] == "ingest_suspected_drill" && d["spans"][0]["path"] == "milling.gbr"
        });
        assert_eq!(named, verdict == "uncertain", "{out}");
    }
}

/// 可能漏读钻孔（含直径未知而跳过的孔），而已读到的孔（NPTH）都没有阈值：漏读的孔可能属于有阈值的类别，blocked 并
/// 点名文件。没有漏读线索，或 profile 对该层的任何孔都没有阈值时仍为 not_applicable。
#[test]
fn missing_holes_block_when_read_holes_have_no_threshold() {
    let npth = excellon("NonPlated,NPTH,ComponentDrill", "0.300", "X0.0Y0.0\n");
    let cut = npth.replace("M30\n", "");
    let mixed = npth
        .replace(
            "%\n",
            "; #@! TA.AperFunction,Plated,PTH,ViaDrill\nT2C0.300\n%\n",
        )
        .replace("M30\n", "T2\nX1.0Y0.0\nM30\n");
    let rou = "%\nG90\nT01\nG00X030000Y030000\nM15\nG01X040000Y030000\nM16\nM30\n";
    let bare = rou.replace("T01\n", "");
    let plated = Some(r#"{"hole_class":["via","pth"]}"#);
    let inner = Some(r#"{"layer_position":"inner","hole_class":["via","pth"]}"#);
    let any_npth = Some(r#"{"hole_class":"npth"}"#);
    let lost = Some(("more.drl", "not a drill file"));
    let (rou, bare) = (Some(("s.rou", rou)), Some(("s.rou", bare.as_str())));
    let (na, block) = ("not_applicable", "blocked");
    // 每行：hole_to_copper 规则的条件、已读到的钻孔、另一个文件、外层与内层的判定、点名的上游诊断
    for (when, drill, other, outer, inr, cause) in [
        (plated, &npth, None, na, na, ""),
        (
            plated,
            &npth,
            lost,
            block,
            block,
            "ingest_suspected_drill@more.drl",
        ),
        (
            plated,
            &cut,
            None,
            block,
            block,
            "excellon_end_missing@holes.drl",
        ),
        (
            plated,
            &npth,
            rou,
            block,
            block,
            "excellon_tool_undefined@s.rou",
        ),
        (
            plated,
            &npth,
            bare,
            block,
            block,
            "excellon_tool_change_missing@s.rou",
        ),
        (
            inner,
            &npth,
            lost,
            na,
            block,
            "ingest_suspected_drill@more.drl",
        ),
        (None, &npth, lost, na, na, ""),
        // 有一个孔有阈值就照常比较
        (plated, &mixed, lost, "uncertain", "uncertain", ""),
        (any_npth, &npth, lost, "uncertain", "uncertain", ""),
    ] {
        let dir = scratch();
        let l1 = copper(&trace(5_000_000));
        let l2 = l1.replace("Copper,L1,Top", "Copper,L2,Inr");
        let l3 = l1.replace("Copper,L1,Top", "Copper,L3,Bot");
        let mut inputs = vec![
            write(dir.path(), "l1.gbr", &l1),
            write(dir.path(), "l2.gbr", &l2),
            write(dir.path(), "l3.gbr", &l3),
            write(dir.path(), "holes.drl", drill),
        ];
        inputs.extend(other.map(|(name, text)| write(dir.path(), name, text)));
        let rule = when.map_or_else(
            || r#"{"check":"copper_spacing","threshold":"0.1mm"}"#.to_owned(),
            |w| format!(r#"{{"check":"hole_to_copper","when":{w},"threshold":"0.2mm"}}"#),
        );
        let profile = write(
            dir.path(),
            "profile.json",
            &format!(r#"{{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{rule}]}}"#),
        );
        let out = parse(&audit_text(&inputs, &profile));
        let checks = out["data"]["checks"].as_array().expect("checks");
        let verdicts: Vec<&Value> = checks.iter().map(|c| &c["verdict"]).collect();
        // profile 没有 hole_to_copper 规则时只有一个板级结果
        let expected = when.map_or(vec![na], |_| vec![outer, inr, outer]);
        assert_eq!(verdicts, expected, "{when:?} {other:?}: {out}");
        let blocked = [("l1.gbr", outer), ("l2.gbr", inr), ("l3.gbr", outer)]
            .into_iter()
            .filter(|(_, v)| *v == "blocked")
            .map(|(path, _)| format!("layer:{path}/audit/hole_to_copper"))
            .collect::<Vec<_>>();
        assert_eq!(out["status"] == "blocked", !blocked.is_empty(), "{out}");
        for c in checks.iter().filter(|c| c["verdict"] == na) {
            assert_eq!(c["reasons"], serde_json::json!(["threshold_not_provided"]));
        }
        let named: Vec<&Value> = diagnostics(&out)
            .iter()
            .filter(|d| {
                d["code"] == "audit_hole_tool_diameter_blocked"
                    && d["affected_outputs"] != serde_json::json!([])
            })
            .collect();
        assert_eq!(named.len(), usize::from(!cause.is_empty()), "{out}");
        if let Some((_, path)) = cause.split_once('@') {
            assert_eq!(named[0]["spans"][0]["path"], path, "{out}");
            assert_eq!(
                named[0]["affected_outputs"],
                serde_json::json!(blocked),
                "{out}"
            );
            let message = named[0]["message"].as_str().expect("message");
            assert!(message.contains(&format!("{cause}:")), "{message}");
            assert!(
                message.starts_with("the profile has no threshold for the holes that were read"),
                "{message}"
            );
        }
    }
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

// ---------------------------------------------------------------------------
// 带孔焊盘的 owner 三分（COR-003）：输入逐字复制自 rv-s2 复现用例（corr/ph、dd2/{aph,small,ctl,nring}）

/// rv-s2 用例共用的板框（Profile 层）。
const RV_EDGE: &str = "%TF.FileFunction,Profile,NP*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD10C,0.1*%
D10*
X-2000000Y-2000000D02*
X10000000Y-2000000D01*
X10000000Y10000000D01*
X-2000000Y10000000D01*
X-2000000Y-2000000D01*
M02*
";

/// rv-s2 用例共用的 PTH 钻孔：ComponentDrill T1C0.8，(0, 0) 与 (5, 0) 各一孔。
const RV_PTH_DRILL: &str = "M48
; #@! TF.FileFunction,Plated,1,2,PTH
METRIC
; #@! TA.AperFunction,Plated,PTH,ComponentDrill
T1C0.8
%
G05
T1
X0Y0
X5.0Y0
M30
";

/// corr/ph：C1.5 焊盘 + %LPC% C0.8（钻孔位 clear），与钻孔同心。
const RV_PH_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD11C,1.5*%
%ADD12C,0.8*%
D11*
X0Y0D03*
X5000000Y0D03*
%LPC*%
D12*
X0Y0D03*
X5000000Y0D03*
M02*
";

/// dd2/aph：光圈自带孔（%ADD10C,1.5X0.8*% 与 %ADD11R,1.5X1.5X0.8*%）。
const RV_APH_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD10C,1.5X0.8*%
%ADD11R,1.5X1.5X0.8*%
D10*
X0Y0D03*
D11*
X5000000Y0D03*
M02*
";

/// dd2/small：C1.5 焊盘 + %LPC% C0.3（孔轮廓小于钻孔）。
const RV_SMALL_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD11C,1.5*%
%ADD12C,0.3*%
D11*
X0Y0D03*
X5000000Y0D03*
%LPC*%
D12*
X0Y0D03*
X5000000Y0D03*
M02*
";

/// dd2/ctl：实心 C1.5 焊盘（对照）。
const RV_CTL_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD11C,1.5*%
%ADD12C,0.8*%
D11*
X0Y0D03*
X5000000Y0D03*
M02*
";

/// dd2/nring：%ADD10C,3.0X1.0*% 铜环，孔轮廓（半径 0.5 mm）与 NPTH 孔壁之间留 0.1 mm 间隙。
const RV_NRING_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD10C,3.0X1.0*%
D10*
X0Y0D03*
M02*
";

/// dd2/nring 的 NPTH 钻孔：ComponentDrill T1C0.8，(0, 0) 一孔。
const RV_NRING_DRILL: &str = "M48
; #@! TF.FileFunction,NonPlated,1,2,NPTH
METRIC
; #@! TA.AperFunction,NonPlated,NPTH,ComponentDrill
T1C0.8
%
G05
T1
X0Y0
M30
";

/// top.gbr、edge.gbr 与钻孔文件写入 tempdir 后 audit --checks hole_to_copper；profile_json 为 None 时用
/// 内置 jlcpcb，否则用该 profile 文件。
fn audit_case(top: &str, drill: (&str, &str), profile_json: Option<&str>) -> Value {
    let dir = scratch();
    let inputs = vec![
        write(dir.path(), "top.gbr", top),
        write(dir.path(), "edge.gbr", RV_EDGE),
        write(dir.path(), drill.0, drill.1),
    ];
    let profile_file = profile_json.map(|text| write(dir.path(), "profile.json", text));
    let req = AuditRequest {
        params: AuditParams {
            inputs,
            overrides: Vec::new(),
            profile: profile_file.is_none().then_some(ProfileId::Jlcpcb),
            profile_file,
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: vec![AuditCheck::HoleToCopper],
            layer: Vec::new(),
        },
    };
    parse(&success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes"))
}

/// 铜层结果为 pass、counts.fail 为 0。
fn assert_layer_passes(out: &Value) {
    let e = entry(out);
    assert_eq!(e["scope"], "layer:top.gbr", "{out}");
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(e["counts"]["fail"], 0, "{out}");
}

/// 自家焊环不当作外来铜：2 个孔都不 fail、没有 finding。clear 图元 / 带孔光圈使该层带 coverage_loss
/// boolean_hidden_merge_possible，按既有 scope 汇总规则（coverage_loss 非空 → uncertain）该层为 uncertain。
fn assert_owner_ring_not_foreign(out: &Value) {
    let e = entry(out);
    assert_eq!(e["scope"], "layer:top.gbr", "{out}");
    assert_ne!(e["verdict"], "fail", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 0, "fail": 0, "uncertain": 2}),
        "{out}"
    );
    assert!(findings(out).is_empty(), "{out}");
    assert_eq!(
        e["coverage_loss"],
        serde_json::json!(["boolean_hidden_merge_possible"]),
        "{out}"
    );
    assert_eq!(e["reasons"], serde_json::json!(["coverage_loss"]), "{out}");
}

#[test]
fn pad_clear_hole_is_owner() {
    let out = audit_case(RV_PH_TOP, ("board-PTH.drl", RV_PTH_DRILL), None);
    assert_owner_ring_not_foreign(&out);
}

#[test]
fn aperture_hole_pad_is_owner() {
    let out = audit_case(RV_APH_TOP, ("board-PTH.drl", RV_PTH_DRILL), None);
    assert_owner_ring_not_foreign(&out);
}

#[test]
fn small_clear_hole_is_owner() {
    let out = audit_case(RV_SMALL_TOP, ("board-PTH.drl", RV_PTH_DRILL), None);
    assert_owner_ring_not_foreign(&out);
}

#[test]
fn pad_hole_between_bounds_is_possible() {
    // 孔轮廓半径 0.45 mm 介于孔半径区间 [0.4, 0.5] mm（放量 [0, 0.2] mm）之间：焊环可能被钻掉一部分，
    // 只给下界
    let top = RV_PH_TOP.replace("%ADD12C,0.8*%", "%ADD12C,0.9*%");
    let profile = r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"params":{"pth_drill_allowance":{"min":"0mm","max":"0.2mm"}},"rules":[{"check":"hole_to_copper","when":{},"threshold":"0.1mm"}]}"#;
    let out = audit_case(&top, ("board-PTH.drl", RV_PTH_DRILL), Some(profile));
    let f = findings(&out);
    assert_eq!(f.len(), 2, "{out}");
    let mut xs: Vec<i64> = Vec::new();
    for f in f {
        assert_eq!(f["verdict"], "uncertain", "{f}");
        assert!(f["measured"]["upper"].is_null(), "{f}");
        assert_eq!(
            f["measured"]["uncertain_reasons"],
            serde_json::json!(["island_contact_undecided"]),
            "{f}"
        );
        // 每个孔恰一条：evidence[0] 为孔的源位置
        assert_eq!(f["evidence"][0]["path"], "board-PTH.drl", "{f}");
        xs.push(f["location"]["x"].as_i64().unwrap());
    }
    xs.sort_unstable();
    assert!(xs[0] < 2_500_000 && xs[1] > 2_500_000, "{out}");
}

#[test]
fn npth_pad_hole_uses_pad_hole_method() {
    let drill = RV_PTH_DRILL
        .replace(
            "; #@! TF.FileFunction,Plated,1,2,PTH",
            "; #@! TF.FileFunction,NonPlated,1,2,NPTH",
        )
        .replace(
            "TA.AperFunction,Plated,PTH,ComponentDrill",
            "TA.AperFunction,NonPlated,NPTH,ComponentDrill",
        );
    let out = audit_case(RV_PH_TOP, ("board-NPTH.drl", &drill), None);
    let ring: Vec<&Value> = findings(&out)
        .iter()
        .filter(|f| f["threshold"]["candidates"][0]["rule"] == "npth_copper_ring")
        .collect();
    assert_eq!(ring.len(), 2, "{out}");
    let mut xs: Vec<i64> = Vec::new();
    for f in ring {
        assert_eq!(f["measured"]["method"], "pad_hole", "{f}");
        assert_eq!(f["measured"]["lower"], 0, "{f}");
        assert!(f["measured"]["upper"].as_i64().unwrap() >= 1, "{f}");
        assert_eq!(f["measured"]["bound_kind"], "empirical", "{f}");
        assert_eq!(f["basis"]["hole_class"], "npth", "{f}");
        xs.push(f["location"]["x"].as_i64().unwrap());
    }
    xs.sort_unstable();
    assert_eq!(xs, vec![0, 5_000_000], "{out}");
}

#[test]
fn npth_gap_ring_still_fails() {
    // NPTH 外留 0.1 mm 间隙的铜环是外来铜（不按外轮廓包含判 owner）
    let out = audit_case(RV_NRING_TOP, ("board-NPTH.drl", RV_NRING_DRILL), None);
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    let fails: Vec<&Value> = findings(&out)
        .iter()
        .filter(|f| f["verdict"] == "fail")
        .collect();
    assert_eq!(fails.len(), 1, "{out}");
    let f = fails[0];
    let (lower, upper) = bounds(&f["measured"]);
    assert!(
        lower <= 100_000 && 100_000 <= upper.expect("bounded"),
        "{f}"
    );
    assert_eq!(f["basis"]["hole_class"], "npth", "{f}");
}

#[test]
fn solid_pad_control_passes() {
    let out = audit_case(RV_CTL_TOP, ("board-PTH.drl", RV_PTH_DRILL), None);
    assert_layer_passes(&out);
    assert_eq!(entry(&out)["counts"]["pass"], 2, "{out}");
}

// ---------------------------------------------------------------------------
// NPTH 带孔焊盘（RV2-COR-001）：NPTH 没有自家焊环，孔轮廓 owner 的铜按外来铜参与 NPTH 间距比较；输入逐字
// 复制自 rv2-s2 复现用例（corr-b/{noct,nph,nphc}，钻孔与板框同 RV_NRING_DRILL / RV_EDGE）

/// corr-b/noct：1.5 mm 方形 region 内挖内接 r = 0.4 mm 八边形孔，与 NPTH T1C0.8 同心。
const RV_NOCT_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
G01*
G36*
X-750000Y-750000D02*
X750000Y-750000D01*
X750000Y750000D01*
X-750000Y750000D01*
X-750000Y-750000D01*
X-282843Y-282843D01*
X-400000Y0D01*
X-282843Y282843D01*
X0Y400000D01*
X282843Y282843D01*
X400000Y0D01*
X282843Y-282843D01*
X0Y-400000D01*
X-282843Y-282843D01*
X-750000Y-750000D01*
G37*
M02*
";

/// corr-b/nph：光圈自带孔 %ADD11C,1.5X0.8*% 在 (0, 0) flash。
const RV_NPH_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD11C,1.5X0.8*%
D11*
X0Y0D03*
M02*
";

/// corr-b/nphc：C1.5 焊盘 + %LPC% C0.8（钻孔位 clear）。
const RV_NPHC_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD11C,1.5*%
%ADD12C,0.8*%
D11*
X0Y0D03*
%LPC*%
D12*
X0Y0D03*
M02*
";

/// NPTH 带孔焊盘按外来铜比较：该层 fail(error)、counts {0, 1, 1}；唯一的 fail finding 为 boolean_e6 区间
/// [0, fail_upper]（npth 类别），另有 npth_copper_ring 的 pad_hole 附加实体 [0, ring_upper]（uncertain）。
fn assert_npth_pad_fails(out: &Value, fail_upper: i64, ring_upper: i64) {
    let e = entry(out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["severity"], "error", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 0, "fail": 1, "uncertain": 1}),
        "{out}"
    );
    let fails: Vec<&Value> = findings(out)
        .iter()
        .filter(|f| f["verdict"] == "fail")
        .collect();
    assert_eq!(fails.len(), 1, "{out}");
    let f = fails[0];
    assert_eq!(f["measured"]["method"], "boolean_e6", "{f}");
    assert_eq!(f["measured"]["lower"], 0, "{f}");
    assert_eq!(f["measured"]["upper"], fail_upper, "{f}");
    assert_eq!(f["basis"]["hole_class"], "npth", "{f}");
    assert_ne!(
        f["threshold"]["candidates"][0]["rule"], "npth_copper_ring",
        "{f}"
    );
    let ring: Vec<&Value> = findings(out)
        .iter()
        .filter(|f| f["threshold"]["candidates"][0]["rule"] == "npth_copper_ring")
        .collect();
    assert_eq!(ring.len(), 1, "{out}");
    let r = ring[0];
    assert_eq!(r["verdict"], "uncertain", "{r}");
    assert_eq!(r["measured"]["method"], "pad_hole", "{r}");
    assert_eq!(r["measured"]["lower"], 0, "{r}");
    assert_eq!(r["measured"]["upper"], ring_upper, "{r}");
    assert_eq!(r["measured"]["bound_kind"], "empirical", "{r}");
}

#[test]
fn npth_octagon_hole_region_fails() {
    let out = audit_case(RV_NOCT_TOP, ("board-NPTH.drl", RV_NRING_DRILL), None);
    assert_npth_pad_fails(&out, 1, 2);
}

#[test]
fn npth_aperture_hole_pad_fails() {
    let out = audit_case(RV_NPH_TOP, ("board-NPTH.drl", RV_NRING_DRILL), None);
    assert_npth_pad_fails(&out, 60, 60);
}

#[test]
fn npth_clear_hole_pad_fails() {
    let out = audit_case(RV_NPHC_TOP, ("board-NPTH.drl", RV_NRING_DRILL), None);
    assert_npth_pad_fails(&out, 59, 59);
}

#[test]
fn unknown_plating_pad_hole_is_possible() {
    // 镀铜未知（候选 via|pth|npth）：若是 PTH 为自家焊环、若是 NPTH 为外来铜，孔轮廓 owner 降为 possible
    // owner，只给下界
    let profile = r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"hole_to_copper","when":{"hole_class":"via"},"threshold":"0.2mm"},{"check":"hole_to_copper","when":{"hole_class":"pth"},"threshold":"0.3mm"},{"check":"hole_to_copper","when":{"hole_class":"npth"},"threshold":"0.2mm"}]}"#;
    let drill = excellon("", "0.800", "X0.0Y0.0\nX5.0Y0.0\n");
    let out = audit_case(RV_PH_TOP, ("holes.drl", &drill), Some(profile));
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(e["counts"]["fail"], 0, "{out}");
    let f = findings(&out);
    assert_eq!(f.len(), 2, "{out}");
    let mut xs: Vec<i64> = Vec::new();
    for f in f {
        assert_eq!(f["verdict"], "uncertain", "{f}");
        assert!(f["measured"]["upper"].is_null(), "{f}");
        let reasons = f["measured"]["uncertain_reasons"]
            .as_array()
            .expect("uncertain_reasons");
        assert!(
            reasons.iter().any(|r| r == "island_contact_undecided"),
            "{f}"
        );
        assert_eq!(f["basis"]["hole_class"], "via|pth|npth", "{f}");
        assert_eq!(f["basis"]["plating"], "unknown", "{f}");
        assert_ne!(
            f["threshold"]["candidates"][0]["rule"], "npth_copper_ring",
            "{f}"
        );
        xs.push(f["location"]["x"].as_i64().unwrap());
    }
    xs.sort_unstable();
    assert!(xs[0] < 2_500_000 && xs[1] > 2_500_000, "{out}");
}

// ---------------------------------------------------------------------------
// 槽孔 / 路由的孔中心线 owner（ISS-20261219-051）：RV_SLOT_* 逐字复制自 rv2-s2 复现用例 corr-b/slot，L 形
// 路由用例在测试内整数生成

/// corr-b/slot：%ADD11O,2.0X1.2*% 焊盘 + %LPC% %ADD12O,1.4X0.6*%（钻孔位 clear），均在 (0, 0) flash。
const RV_SLOT_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
%ADD11O,2.0X1.2*%
%ADD12O,1.4X0.6*%
D11*
X0Y0D03*
%LPC*%
D12*
X0Y0D03*
M02*
";

/// corr-b/slot 的 PTH 钻孔：ComponentDrill T1C0.6，G85 槽孔 (-0.4, 0) → (0.4, 0)。
const RV_SLOT_DRILL: &str = "M48
; #@! TF.FileFunction,Plated,1,2,PTH
METRIC
; #@! TA.AperFunction,Plated,PTH,ComponentDrill
T1C0.6
%
G05
T1
X-0.4Y0G85X0.4Y0
M30
";

/// RV_SLOT_DRILL 的 G85 槽孔换成路由 (-0.8, 0) → (0, 0) → (0, 0.8) mm。
const RV_LROUTE_DRILL: &str = "M48
; #@! TF.FileFunction,Plated,1,2,PTH
METRIC
; #@! TA.AperFunction,Plated,PTH,ComponentDrill
T1C0.6
%
G05
T1
G00X-0.8Y0
M15
G01X0Y0
X0Y0.8
M16
G05
M30
";

/// 贴着 L 形路由的 clear 六边形（nm）：每条边的两端点都落在同一段钻孔胶囊内。
const L_HUG: [(i64, i64); 6] = [
    (-1_000_000, -200_000),
    (200_000, -200_000),
    (200_000, 1_000_000),
    (-200_000, 1_000_000),
    (-200_000, 200_000),
    (-1_000_000, 200_000),
];

/// L_HUG 去掉 (-200_000, 200_000)：边 (-200_000, 1_000_000) → (-1_000_000, 200_000) 横穿内拐角缺口。
const L_GAP: [(i64, i64); 5] = [
    (-1_000_000, -200_000),
    (200_000, -200_000),
    (200_000, 1_000_000),
    (-200_000, 1_000_000),
    (-1_000_000, 200_000),
];

/// PTH 钻孔文件改为 NPTH（与 npth_pad_hole_uses_pad_hole_method 相同的两处替换）。
fn slot_npth_drill(drill: &str) -> String {
    drill
        .replace(
            "; #@! TF.FileFunction,Plated,1,2,PTH",
            "; #@! TF.FileFunction,NonPlated,1,2,NPTH",
        )
        .replace(
            "TA.AperFunction,Plated,PTH,ComponentDrill",
            "TA.AperFunction,NonPlated,NPTH,ComponentDrill",
        )
}

/// 4 mm 见方的 Dark region，再以 hole 顶点（nm）的 region clear 出孔轮廓。
fn clear_polygon_top(hole: &[(i64, i64)]) -> String {
    let mut s = String::from(
        "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
         G36*\nX-2000000Y-2000000D02*\nX2000000Y-2000000D01*\nX2000000Y2000000D01*\n\
         X-2000000Y2000000D01*\nX-2000000Y-2000000D01*\nG37*\n%LPC*%\nG36*\n",
    );
    let (x0, y0) = hole[0];
    s.push_str(&format!("X{x0}Y{y0}D02*\n"));
    for &(x, y) in hole[1..].iter().chain(std::iter::once(&hole[0])) {
        s.push_str(&format!("X{x}Y{y}D01*\n"));
    }
    s.push_str("G37*\nM02*\n");
    s
}

#[test]
fn slot_clear_obround_pad_is_owner() {
    // 孔轮廓（O1.4X0.6）与 PTH 槽孔（宽 0.6 mm，(-0.4, 0) → (0.4, 0)）同形：自家焊环，不当作外来铜
    let out = audit_case(RV_SLOT_TOP, ("board-PTH.drl", RV_SLOT_DRILL), None);
    let e = entry(&out);
    assert_eq!(e["verdict"], "uncertain", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 0, "fail": 0, "uncertain": 1}),
        "{out}"
    );
    assert!(findings(&out).is_empty(), "{out}");
    assert_eq!(
        e["coverage_loss"],
        serde_json::json!(["boolean_hidden_merge_possible"]),
        "{out}"
    );
    assert_eq!(e["reasons"], serde_json::json!(["coverage_loss"]), "{out}");
}

#[test]
fn slot_clear_larger_than_slot_is_foreign() {
    // 孔轮廓 O1.6X0.8 比槽孔大一圈（0.1 mm 间隙）：外来铜，照常比较
    let top = RV_SLOT_TOP.replace("%ADD12O,1.4X0.6*%", "%ADD12O,1.6X0.8*%");
    let out = audit_case(&top, ("board-PTH.drl", RV_SLOT_DRILL), None);
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["severity"], "error", "{out}");
    let f = finding(&out);
    assert_eq!(f["verdict"], "fail", "{f}");
    assert_eq!(f["measured"]["lower"], 99_920, "{f}");
    assert_eq!(f["measured"]["upper"], 100_017, "{f}");
    assert_eq!(f["basis"]["hole_class"], "pth", "{f}");
}

#[test]
fn slot_pad_hole_between_bounds_is_possible() {
    // 孔轮廓 O1.6X0.8（中心线距离 0.4 mm）介于槽孔半径区间 [0.3, 0.4] mm（放量 [0, 0.2] mm）之间：
    // possible owner，只给下界
    let top = RV_SLOT_TOP.replace("%ADD12O,1.4X0.6*%", "%ADD12O,1.6X0.8*%");
    let profile = r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"params":{"pth_drill_allowance":{"min":"0mm","max":"0.2mm"}},"rules":[{"check":"hole_to_copper","when":{},"threshold":"0.1mm"}]}"#;
    let out = audit_case(&top, ("board-PTH.drl", RV_SLOT_DRILL), Some(profile));
    let e = entry(&out);
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 0, "fail": 0, "uncertain": 1}),
        "{out}"
    );
    let f = finding(&out);
    assert_eq!(f["verdict"], "uncertain", "{f}");
    assert_eq!(f["measured"]["lower"], 0, "{f}");
    assert!(f["measured"]["upper"].is_null(), "{f}");
    assert_eq!(
        f["measured"]["uncertain_reasons"],
        serde_json::json!(["island_contact_undecided"]),
        "{f}"
    );
}

#[test]
fn npth_slot_pad_hole_fails_with_ring() {
    // NPTH 没有自家焊环：同形孔轮廓的铜按外来铜比较（fail），另附 npth_copper_ring 的 pad_hole 实体
    let drill = slot_npth_drill(RV_SLOT_DRILL);
    let out = audit_case(RV_SLOT_TOP, ("board-NPTH.drl", &drill), None);
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    assert_eq!(e["severity"], "error", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 0, "fail": 1, "uncertain": 1}),
        "{out}"
    );
    let is_ring = |f: &&Value| f["threshold"]["candidates"][0]["rule"] == "npth_copper_ring";
    let other: Vec<&Value> = findings(&out).iter().filter(|f| !is_ring(f)).collect();
    assert_eq!(other.len(), 1, "{out}");
    let f = other[0];
    assert_eq!(f["verdict"], "fail", "{f}");
    assert_eq!(f["measured"]["method"], "boolean_e6", "{f}");
    assert_eq!(f["measured"]["lower"], 0, "{f}");
    assert_eq!(f["measured"]["upper"], 93, "{f}");
    assert_eq!(f["basis"]["hole_class"], "npth", "{f}");
    let ring: Vec<&Value> = findings(&out).iter().filter(is_ring).collect();
    assert_eq!(ring.len(), 1, "{out}");
    let r = ring[0];
    assert_eq!(r["verdict"], "uncertain", "{r}");
    assert_eq!(r["measured"]["method"], "pad_hole", "{r}");
    assert_eq!(r["measured"]["lower"], 0, "{r}");
    assert!(r["measured"]["upper"].as_i64().unwrap() >= 1, "{r}");
    assert_eq!(r["measured"]["bound_kind"], "empirical", "{r}");
    assert_eq!(
        r["location"],
        serde_json::json!({"x": -400_000, "y": 0}),
        "{r}"
    );
}

#[test]
fn l_route_hugging_clear_is_owner() {
    // 孔轮廓每条边的两端点都落在同一段胶囊内：自家焊环
    let out = audit_case(
        &clear_polygon_top(&L_HUG),
        ("board-PTH.drl", RV_LROUTE_DRILL),
        None,
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "pass", "{out}");
    assert_eq!(
        e["counts"],
        serde_json::json!({"pass": 1, "fail": 0, "uncertain": 0}),
        "{out}"
    );
    assert!(findings(&out).is_empty(), "{out}");
    assert_eq!(e["coverage_loss"], serde_json::json!([]), "{out}");
}

#[test]
fn l_route_across_corner_gap_is_foreign() {
    // 孔轮廓的一条边横穿内拐角缺口（两端点不在同一段胶囊内）：外来铜，照常比较
    let out = audit_case(
        &clear_polygon_top(&L_GAP),
        ("board-PTH.drl", RV_LROUTE_DRILL),
        None,
    );
    let e = entry(&out);
    assert_eq!(e["verdict"], "fail", "{out}");
    let f = finding(&out);
    assert_eq!(f["verdict"], "fail", "{f}");
    assert_eq!(f["measured"]["lower"], 0, "{f}");
    assert_eq!(f["measured"]["upper"], 1, "{f}");
    assert_eq!(
        f["location"],
        serde_json::json!({"x": -1_000_000, "y": 0}),
        "{f}"
    );
}
