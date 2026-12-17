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
