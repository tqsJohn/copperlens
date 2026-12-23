//! 由文件头识别层的端到端测试：X2 层属性末尾的空格。输入全部为合成文本，写入临时目录。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::inspect;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::InspectRequest;
use serde_json::{json, Value};

/// 一个包：(包内文件名, 文本)。
type Files = Vec<(String, String)>;

/// 单位 mm、4.6 格式（坐标即 nm）；D10 画线，D11 为焊盘。
const SETUP: &str = "%FSLAX46Y46*%\n%MOMM*%\nG75*\n%ADD10C,0.1*%\n%ADD11C,1.0*%\n%LPD*%\nG01*\n";

/// 文件头 head 之后为 [`SETUP`] 与 body。
fn gerber(head: &str, body: &str) -> String {
    format!("{head}{SETUP}{body}M02*\n")
}

/// (x, y) mm 处的一个焊盘。
fn pad(x: u32, y: u32) -> String {
    format!("D11*\nX{x}000000Y{y}000000D03*\n")
}

/// 写入 dir/pkg，返回包目录。
fn write_pkg(dir: &Path, files: &Files) -> PathBuf {
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).expect("mkdir");
    for (name, text) in files {
        fs::write(pkg.join(name), text).expect("write test file");
    }
    pkg
}

fn inspect_pkg(pkg: PathBuf, overrides: &[FileOverride]) -> Value {
    let out = inspect::run(&InspectRequest {
        inputs: vec![pkg],
        overrides: overrides.to_vec(),
    })
    .expect("inspect succeeds");
    serde_json::from_str(&success_json("inspect", out).expect("serializes")).expect("JSON")
}

fn inspect(files: &Files) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    inspect_pkg(write_pkg(dir.path(), files), &[])
}

fn layer<'a>(out: &'a Value, name: &str) -> &'a Value {
    let path = format!("pkg/{name}");
    out["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .find(|l| l["path"] == path)
        .unwrap_or_else(|| panic!("no layer {path}"))
}

fn diags<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

/// 注释形式的层属性，每条结尾的 `*` 之前都有一个空格（DesignSpark 的写法）。
#[test]
fn x2_trailing_space_board() {
    let head = |function: &str, polarity: &str| {
        format!("G04 #@! TF.FileFunction,{function} *\nG04 #@! TF.FilePolarity,{polarity} *\n")
    };
    let files = vec![
        (
            "a.gbr".to_owned(),
            gerber(&head("Copper,L1,Top", "Positive"), &pad(1, 1)),
        ),
        (
            "b.gbr".to_owned(),
            gerber(&head("Copper,L2,Bot", "Positive"), &pad(2, 2)),
        ),
        (
            "c.gbr".to_owned(),
            gerber(&head("Soldermask,Top", "Negative"), &pad(3, 3)),
        ),
    ];
    let out = inspect(&files);
    assert_eq!(out["data"]["board"]["copper_layer_count"], 2, "{out}");
    assert!(
        diags(&out, "layer_file_function_invalid").is_empty(),
        "{out}"
    );

    let bottom = layer(&out, "b.gbr");
    assert_eq!(bottom["role"], "copper_bottom");
    assert_eq!(bottom["copper_index"], 2);
    assert_eq!(bottom["role_source"], "x2_comment");
    assert_eq!(bottom["role_detail"], "Copper,L2,Bot");
    let mask = layer(&out, "c.gbr");
    assert_eq!(mask["role"], "soldermask_top");
    assert_eq!(mask["file_polarity"], "negative");
    // 属性原文保留空格
    let raw: Vec<&Value> = mask["attributes"]
        .as_array()
        .expect("attributes")
        .iter()
        .map(|a| &a["fields"])
        .collect();
    assert_eq!(raw, [&json!(["Soldermask", "Top "]), &json!(["Negative "])]);
}
