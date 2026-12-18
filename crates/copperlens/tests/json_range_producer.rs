//! ARCH-001 端到端回归（CLI / MCP 子进程）：几何坐标或光圈尺寸超出 JSON 安全整数（G2）时，生产方在
//! L2→L3 边界阻断对应输出并出 json_integer_out_of_range，inspect / query / render 照常返回 ok:true，
//! 而不是在序列化时变成 internal 错误。所有者：TASK-007

mod support;

use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

const COPPER_TOP: &str = "%TF.FileFunction,Copper,L1,Top*%\n";

/// (a) SR 步长使副本坐标约 2.5e16 nm。
const SR: &str = "%FSLAX66Y66*%%MOIN*%%ADD10C,0.01*%%SRX1000Y1I999999.0J0*%D10*X0Y0D03*%SR*%M02*\n";
/// (b) 光圈直径 99999999999 mm。
const APERTURE: &str = "%FSLAX46Y46*%%MOMM*%%ADD10C,99999999999*%D10*X0Y0D03*M02*\n";
/// (c) 宏圆心 x = 99999999999 mm。
const MACRO: &str = "%FSLAX46Y46*%%MOMM*%%AMFAR*1,1,1,99999999999,0*%%ADD10FAR*%D10*X0Y0D03*M02*\n";
/// (d) 孔心 x = 99999999999 mm。
const DRILL: &str = "M48\nMETRIC\nT1C0.5\n%\nT1\nX99999999999.0Y0\nM30\n";

fn write_gerber(dir: &Path, name: &str, body: &str) -> String {
    write(dir, name, &format!("{COPPER_TOP}{body}"))
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path.to_str().expect("path is UTF-8").to_owned()
}

/// 运行 CLI（追加 --json），断言退出码 0 与 ok:true，返回 envelope。
fn cli_ok(args: &[&str]) -> Value {
    let mut argv = args.to_vec();
    argv.push("--json");
    let (stdout, code) = run_cli(&argv);
    let envelope: Value = serde_json::from_str(&stdout).expect("envelope is JSON");
    assert_eq!(code, 0, "{envelope:#}");
    assert_eq!(envelope["ok"], true, "{envelope:#}");
    envelope
}

fn out_of_range(envelope: &Value) -> Vec<&Value> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "json_integer_out_of_range")
        .collect()
}

#[test]
fn inspect_sr_beyond_json_range_blocks_layer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let sr = write_gerber(dir.path(), "sr.gbr", SR);
    let out = cli_ok(&["inspect", &sr]);

    let layer = &out["data"]["layers"][0];
    assert!(layer["bbox_nm"].is_null(), "{out:#}");
    let path = layer["path"].as_str().expect("layer path");
    let diags = out_of_range(&out);
    assert_eq!(diags.len(), 1, "{out:#}");
    assert_eq!(
        diags[0]["affected_outputs"],
        json!([format!("layer:{path}/items")])
    );
}

#[test]
fn inspect_huge_aperture_size_is_null_with_diagnostic() {
    let dir = tempfile::tempdir().expect("temp dir");
    let ap = write_gerber(dir.path(), "ap.gbr", APERTURE);
    let out = cli_ok(&["inspect", &ap]);

    let layer = &out["data"]["layers"][0];
    let path = layer["path"].as_str().expect("layer path");
    let d10 = &layer["apertures"][0];
    assert_eq!(d10["dcode"], "D10");
    assert!(d10["size_nm"].is_null(), "{out:#}");
    assert!(layer["bbox_nm"].is_null(), "{out:#}");
    let affected: Vec<&Value> = out_of_range(&out)
        .iter()
        .map(|d| &d["affected_outputs"][0])
        .collect();
    assert!(affected.len() >= 2, "{out:#}");
    assert!(affected.contains(&&json!(format!("layer:{path}/apertures/D10"))));
    assert!(affected.contains(&&json!(format!("layer:{path}/items"))));
}

#[test]
fn query_macro_beyond_json_range_skips_layer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mac = write_gerber(dir.path(), "mac.gbr", MACRO);
    let out = cli_ok(&["query", &mac]);

    assert_eq!(out["data"]["total"], 0);
    let skipped = &out["data"]["skipped_layers"];
    assert_eq!(skipped.as_array().map(Vec::len), Some(1), "{out:#}");
    let id = skipped[0]["blocked_by"][0].as_str().expect("blocked_by id");
    assert!(id.starts_with("json_integer_out_of_range@"), "{id}");
    assert_eq!(out_of_range(&out).len(), 1, "{out:#}");
}

#[test]
fn render_beyond_json_range_skips_layer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let inputs = [
        write_gerber(dir.path(), "sr.gbr", SR),
        write_gerber(dir.path(), "ap.gbr", APERTURE),
        write_gerber(dir.path(), "mac.gbr", MACRO),
    ];
    for (k, input) in inputs.iter().enumerate() {
        let png = dir.path().join(format!("out-{k}.png"));
        let out = cli_ok(&["render", input, "--out", png.to_str().expect("UTF-8")]);
        let layers = out["data"]["layers"].as_array().expect("layers");
        assert_eq!(layers.len(), 1, "{out:#}");
        assert_eq!(layers[0]["skipped"], true, "{out:#}");
        let id = layers[0]["blocked_by"][0].as_str().expect("blocked_by id");
        assert!(id.starts_with("json_integer_out_of_range@"), "{id}");
    }
}

#[test]
fn drill_beyond_json_range_does_not_fail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drl = write(dir.path(), "far.drl", DRILL);
    let out = cli_ok(&["inspect", &drl]);

    assert!(out["error_code"].is_null(), "{out:#}");
    if !out_of_range(&out).is_empty() {
        assert!(out["data"]["layers"][0]["bbox_nm"].is_null(), "{out:#}");
    }
    let query = cli_ok(&["query", &drl]);
    assert!(query["error_code"].is_null(), "{query:#}");
}

#[test]
fn mcp_inspect_beyond_json_range_is_not_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let sr = write_gerber(dir.path(), "sr.gbr", SR);
    let (text, is_error) = run_mcp_tool("pcb_inspect", json!({ "inputs": [sr] }));

    assert!(!is_error, "{text}");
    let envelope: Value = serde_json::from_str(&text).expect("text is the JSON envelope");
    assert_eq!(envelope["ok"], true, "{envelope:#}");
    assert_eq!(out_of_range(&envelope).len(), 1, "{envelope:#}");
}

// ---- COR2-002 / COR2-003 / ARCH2-R1（TASK-003）：生产方检查 gbrjob 板级数值、钻孔 tool 直径与
// 槽孔墨迹 bbox、诊断 consequence 的整数 ----

const JOB_TOP: &str = "%FSLAX46Y46*%%MOMM*%%ADD10C,0.1*%D10*X0Y0D03*M02*";
/// 选刀前有游离坐标（hits 被 excellon_tool_change_missing 阻断），T01 直径 9999999999 mm。
const DRILL_FAR_TOOL: &str =
    "M48\nMETRIC,TZ\nT01C9999999999.0\n%\nG90\nG05\nX1.0Y1.0\nT01\nX2.0Y2.0\nM30\n";
/// 端点与圆心都在 ±JSON_SAFE_COORD_MAX 内、但半径使墨迹 bbox 越界的 G02 槽孔。
const DRILL_LARGE_ARC: &str = "M48\nMETRIC,TZ\nT01C1.0\n%\nG90\nT01\nG00X4500000000.0Y4500000000.0\nM15\nG02X-4500000000.0Y4500000000.0I-4500000000.0J-9000000000.0\nM16\nM30\n";
/// 无格式声明、T01 直径 99999999999（格式候选的 consequence 含越界孔径）。
const DRILL_UNDECLARED_FAR: &str = "M48\nT01C99999999999.0\n%\nT01\nX100Y100\nM30\n";
/// 无 %FS、16 位坐标（fs 候选的 consequence 含越界 bbox 宽度）。
const GERBER_NO_FS_FAR: &str =
    "%TF.FileFunction,Copper,L1,Top*%\n%MOMM*%\n%ADD10C,0.1*%\nD10*\nX0Y0D03*\nX9999999999999999Y0D03*\nM02*\n";

/// 目录内写 board.gbrjob（GeneralSpecs 为 specs）与 top.gbr，返回目录路径。
fn write_job_dir(dir: &Path, specs: &str) -> String {
    let job = format!(
        r#"{{"Header":{{"GenerationSoftware":{{"Vendor":"X","Application":"Y","Version":"1"}},"CreationDate":"2024-01-01T00:00:00Z"}},"GeneralSpecs":{specs},"FilesAttributes":[{{"Path":"top.gbr","FileFunction":"Copper,L1,Top","FilePolarity":"Positive"}}]}}"#
    );
    write(dir, "board.gbrjob", &job);
    write(dir, "top.gbr", JOB_TOP);
    dir.to_str().expect("path is UTF-8").to_owned()
}

fn affected(diag: &Value) -> Vec<&str> {
    diag["affected_outputs"]
        .as_array()
        .expect("affected_outputs")
        .iter()
        .map(|v| v.as_str().expect("output is a string"))
        .collect()
}

/// 诊断 consequence 中绝对值超出 2^53−1 的整数个数。
fn far_consequence_ints(envelope: &Value) -> usize {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .flat_map(|d| d["candidates"].as_array().into_iter().flatten())
        .flat_map(|c| c["consequence"].as_object().into_iter().flatten())
        .filter(|(_, v)| {
            v.is_number()
                && v.as_i64()
                    .is_none_or(|n| n.unsigned_abs() > 9_007_199_254_740_991)
        })
        .count()
}

#[test]
fn inspect_job_size_beyond_json_range_is_null() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = write_job_dir(
        dir.path(),
        r#"{"Size":{"X":99999999999.0,"Y":10.0},"LayerNumber":2,"BoardThickness":1.6}"#,
    );
    let out = cli_ok(&["inspect", &input]);

    let job = &out["data"]["board"]["job"];
    assert!(job["size_x"].is_null(), "{out:#}");
    assert_eq!(job["size_y"], 10_000_000, "{out:#}");
    let diags = out_of_range(&out);
    assert_eq!(diags.len(), 1, "{out:#}");
    assert_eq!(
        diags[0]["affected_outputs"],
        json!(["board:board/job/size_x"])
    );
}

#[test]
fn inspect_job_thickness_beyond_json_range_is_null() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = write_job_dir(
        dir.path(),
        r#"{"Size":{"X":10.0,"Y":10.0},"LayerNumber":2,"BoardThickness":99999999999.0}"#,
    );
    let out = cli_ok(&["inspect", &input]);

    let job = &out["data"]["board"]["job"];
    assert!(job["board_thickness"].is_null(), "{out:#}");
    assert_eq!(job["size_x"], 10_000_000, "{out:#}");
    let diags = out_of_range(&out);
    assert_eq!(diags.len(), 1, "{out:#}");
    assert_eq!(
        diags[0]["affected_outputs"],
        json!(["board:board/job/board_thickness"])
    );
}

#[test]
fn mcp_inspect_job_beyond_json_range_is_not_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = write_job_dir(
        dir.path(),
        r#"{"Size":{"X":99999999999.0,"Y":10.0},"LayerNumber":2,"BoardThickness":1.6}"#,
    );
    let (text, is_error) = run_mcp_tool("pcb_inspect", json!({ "inputs": [input] }));

    assert!(!is_error, "{text}");
    let envelope: Value = serde_json::from_str(&text).expect("text is the JSON envelope");
    assert_eq!(envelope["ok"], true, "{envelope:#}");
    assert!(
        envelope["data"]["board"]["job"]["size_x"].is_null(),
        "{envelope:#}"
    );
}

#[test]
fn drill_far_tool_with_blocked_hits_does_not_fail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drl = write(dir.path(), "far.drl", DRILL_FAR_TOOL);
    let out = cli_ok(&["inspect", &drl]);

    let layer = &out["data"]["layers"][0];
    let path = layer["path"].as_str().expect("layer path");
    let tool = &layer["drill"]["tools"][0];
    assert_eq!(tool["tool"], "T01", "{out:#}");
    assert!(tool["diameter_nm"].is_null(), "{out:#}");
    let diags = out_of_range(&out);
    assert_eq!(diags.len(), 1, "{out:#}");
    let outputs = affected(diags[0]);
    assert!(
        outputs.contains(&format!("file:{path}/tools/T1/diameter").as_str()),
        "{out:#}"
    );
    assert!(
        !outputs.contains(&format!("file:{path}/hits").as_str()),
        "{out:#}"
    );

    cli_ok(&["query", &drl]);
    let png = dir.path().join("far.png");
    cli_ok(&["render", &drl, "--out", png.to_str().expect("UTF-8")]);
}

#[test]
fn drill_large_arc_slot_does_not_fail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drl = write(dir.path(), "arc.drl", DRILL_LARGE_ARC);
    let out = cli_ok(&["inspect", &drl]);

    let path = out["data"]["layers"][0]["path"]
        .as_str()
        .expect("layer path");
    let diags = out_of_range(&out);
    assert_eq!(diags.len(), 1, "{out:#}");
    assert!(
        affected(diags[0]).contains(&format!("file:{path}/slots").as_str()),
        "{out:#}"
    );

    cli_ok(&["query", &drl]);
    let png = dir.path().join("arc.png");
    cli_ok(&["render", &drl, "--out", png.to_str().expect("UTF-8")]);
    let (text, is_error) = run_mcp_tool("pcb_inspect", json!({ "inputs": [drl] }));
    assert!(!is_error, "{text}");
    let envelope: Value = serde_json::from_str(&text).expect("text is the JSON envelope");
    assert_eq!(envelope["ok"], true, "{envelope:#}");
}

#[test]
fn excellon_candidate_far_diameter_does_not_fail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drl = write(dir.path(), "undeclared.drl", DRILL_UNDECLARED_FAR);
    let out = cli_ok(&["inspect", &drl]);

    let undeclared: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "excellon_format_undeclared")
        .collect();
    assert!(!undeclared.is_empty(), "{out:#}");
    for candidate in undeclared[0]["candidates"].as_array().expect("candidates") {
        if let Some(max) = candidate["consequence"].get("max_tool_diameter_nm") {
            assert!(
                max.as_i64().is_some_and(|v| v <= 9_007_199_254_740_991),
                "{out:#}"
            );
        }
    }
    assert_eq!(far_consequence_ints(&out), 0, "{out:#}");

    cli_ok(&["query", &drl]);
    let png = dir.path().join("undeclared.png");
    cli_ok(&["render", &drl, "--out", png.to_str().expect("UTF-8")]);
    cli_ok(&["measure", &drl]);
}

#[test]
fn gerber_fs_candidate_far_bbox_does_not_fail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let gbr = write(dir.path(), "nofs.gbr", GERBER_NO_FS_FAR);
    let out = cli_ok(&["inspect", &gbr]);
    assert_eq!(far_consequence_ints(&out), 0, "{out:#}");

    let query = cli_ok(&["query", &gbr]);
    assert_eq!(far_consequence_ints(&query), 0, "{query:#}");
    let (text, is_error) = run_mcp_tool("pcb_query", json!({ "inputs": [gbr] }));
    assert!(!is_error, "{text}");
    let envelope: Value = serde_json::from_str(&text).expect("text is the JSON envelope");
    assert_eq!(envelope["ok"], true, "{envelope:#}");
}
