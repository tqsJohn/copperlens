//! query 行的 X2 属性：SR 副本带 body 对象的 TO、块 flash 内图元的外层 / 内层属性分离、region 的
//! TA ∪ TO、解码失败标记、PII 脱敏与确定性。所有者：S3 TASK-001

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::query::run;
use copperlens_engine::x2::{effective_attrs, EffectiveAttrs};
use copperlens_formats::gerber::parse;
use copperlens_geom::expand::{expand_layer, ExpandBudget};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId};
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::QueryRequest;
use serde_json::{json, Value};

/// 公共文件头：LAX46Y46、mm、顶层铜。
const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n";

/// (a) SR 2×2，body 是一个带 TO.N 的 flash。
const SR: &str = "%ADD10C,0.5*%\n%SRX2Y2I5J5*%\n%TO.N,NET_SR*%\nD10*\nX0Y0D03*\n%SR*%\nM02*\n";

/// (b) 块 D100（TA.AperFunction = ComponentPad）内一个带 TO.N,INNER 的 flash；外层 flash 带
/// TO.N,OUTER 与 TO.P,U1,1。
const BLOCK: &str = "%TA.AperFunction,ComponentPad*%\n%ABD100*%\n%ADD11C,0.3*%\n%TO.N,INNER*%\n\
D11*\nX0Y0D03*\n%AB*%\n%TD*%\n%TO.N,OUTER*%\n%TO.P,U1,1*%\nD100*\nX1000000Y1000000D03*\nM02*\n";

/// (c) 带 TA.AperFunction 与 TO.N 的闭合矩形 region。
const REGION: &str = "%TA.AperFunction,Conductor*%\n%TO.N,NET_R*%\nG36*\nX0Y0D02*\nG01*\n\
X1000000Y0D01*\nX1000000Y1000000D01*\nX0Y1000000D01*\nX0Y0D01*\nG37*\nM02*\n";

/// (d) 非法转义 `\q` 的 TO.N（保留原文）、合法 TO.N、TD.N 之后各一个 flash。
const UNDECODABLE: &str = "%ADD10C,0.5*%\n%TO.N,G\\qND*%\nD10*\nX0Y0D03*\n%TO.N,GND*%\n\
X1000000Y0D03*\n%TD.N*%\nX2000000Y0D03*\nM02*\n";

/// (d') 块内对象的 TO.N 非法转义，外层 flash 只带合法的 TO.P。
const BLOCK_UNDECODABLE: &str = "%ABD100*%\n%ADD11C,0.3*%\n%TO.N,I\\qN*%\nD11*\nX0Y0D03*\n%AB*%\n\
%TD*%\n%TO.P,U1,1*%\nD100*\nX1000000Y1000000D03*\nM02*\n";

fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("{HEAD}{body}")).expect("write test file");
    path
}

fn request(inputs: &[PathBuf]) -> QueryRequest {
    QueryRequest {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        layer: Vec::new(),
        role: Vec::new(),
        bbox: None,
        aperture: Vec::new(),
        tool: Vec::new(),
        net: Vec::new(),
        component: Vec::new(),
        pin: Vec::new(),
        aper_function: Vec::new(),
        limit: 1000,
        cursor: None,
    }
}

fn query_text(req: &QueryRequest) -> String {
    let out = run(req).expect("query succeeds");
    success_json("query", out).expect("envelope serializes")
}

fn query(req: &QueryRequest) -> Value {
    serde_json::from_str(&query_text(req)).expect("envelope is JSON")
}

fn rows(out: &Value) -> Vec<Value> {
    out["data"]["rows"].as_array().expect("rows").clone()
}

fn source(path: &str, text: &str) -> SourceFile {
    SourceFile {
        id: SourceFileId(0),
        path: path.to_owned(),
        raw_name: path.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes: format!("{HEAD}{text}").into_bytes(),
        format: Some(FormatKind::Gerber),
    }
}

#[test]
fn sr_copies_carry_body_object_attrs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = query(&request(&[write(dir.path(), "sr.gbr", SR)]));
    assert_eq!(out["status"], "ok", "{out}");
    let rows = rows(&out);
    assert_eq!(rows.len(), 4, "{out}");
    for row in &rows {
        assert_eq!(row["kind"], "flash", "{row}");
        assert_eq!(row["attrs"][".N"], json!(["NET_SR"]), "{row}");
        assert_eq!(row["inner_attrs"], Value::Null, "{row}");
    }

    // F-02 根因对照：按顶层下标回查得到的是 SR 包装对象，其属性集恒为空
    let (doc, _) = parse(&source("sr.gbr", SR), &[]);
    let doc = doc.expect("gerber doc");
    let stream = doc.geometry.known().expect("geometry");
    for row in &rows {
        let object = usize::try_from(row["object"].as_u64().expect("object")).expect("index");
        assert_eq!(stream.objects[object].attrs, AttrSetId::EMPTY);
    }
}

#[test]
fn block_flash_separates_outer_and_inner_attrs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = query(&request(&[write(dir.path(), "block.gbr", BLOCK)]));
    assert_eq!(out["status"], "ok", "{out}");
    let rows = rows(&out);
    assert_eq!(rows.len(), 1, "{out}");
    let row = &rows[0];
    assert_eq!(row["kind"], "flash", "{row}");
    assert_eq!(
        row["attrs"],
        json!({
            ".AperFunction": ["ComponentPad"],
            ".N": ["OUTER"],
            ".P": ["U1", "1"],
        }),
        "{row}"
    );
    assert_eq!(row["inner_attrs"], json!({".N": ["INNER"]}), "{row}");
}

#[test]
fn region_attrs_are_ta_union_to() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = query(&request(&[write(dir.path(), "region.gbr", REGION)]));
    assert_eq!(out["status"], "ok", "{out}");
    let rows = rows(&out);
    assert_eq!(rows.len(), 1, "{out}");
    let row = &rows[0];
    assert_eq!(row["kind"], "region", "{row}");
    assert_eq!(
        row["attrs"],
        json!({".AperFunction": ["Conductor"], ".N": ["NET_R"]}),
        "{row}"
    );
    assert_eq!(row["inner_attrs"], Value::Null, "{row}");
}

/// 解析并展开内存样本，返回每个图元的有效属性。
fn effective(path: &str, text: &str) -> Vec<EffectiveAttrs> {
    let (doc, _) = parse(&source(path, text), &[]);
    let doc = doc.expect("gerber doc");
    let stream = doc.geometry.known().expect("geometry");
    let expanded = expand_layer(path, stream, &ExpandBudget::DEFAULT);
    let items = expanded.items.known().expect("items");
    items
        .iter()
        .map(|item| effective_attrs(&doc.attrs, stream, &item.origin))
        .collect()
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn undecodable_field_is_marked() {
    let rows = effective("undecodable.gbr", UNDECODABLE);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].undecodable, names(&[".N"]));
    assert_eq!(rows[0].attrs[".N"], ["G\\qND"]);
    assert_eq!(rows[1].attrs[".N"], ["GND"]);
    assert!(rows[1].undecodable.is_empty(), "{:?}", rows[1]);
    assert!(!rows[2].attrs.contains_key(".N"));
    assert!(rows[2].undecodable.is_empty(), "{:?}", rows[2]);
    assert!(rows.iter().all(|r| r.inner_undecodable.is_empty()));

    let rows = effective("block.gbr", BLOCK_UNDECODABLE);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].inner_attrs,
        Some(BTreeMap::from([(
            ".N".to_owned(),
            vec!["I\\qN".to_owned()]
        )]))
    );
    assert_eq!(rows[0].inner_undecodable, names(&[".N"]));
    assert!(rows[0].undecodable.is_empty(), "{:?}", rows[0]);
}

#[test]
fn attribute_values_are_redacted() {
    let dir = tempfile::tempdir().expect("temp dir");
    let body = "%ADD10C,0.5*%\n%TO.CMfr,/home/x/lib*%\n%TO.N,GND*%\nD10*\nX0Y0D03*\nM02*\n";
    let text = query_text(&request(&[write(dir.path(), "pii.gbr", body)]));
    assert!(!text.contains("/home/x"), "{text}");
    let out: Value = serde_json::from_str(&text).expect("JSON");
    let rows = rows(&out);
    assert_eq!(rows.len(), 1, "{out}");
    assert_eq!(
        rows[0]["attrs"],
        json!({".CMfr": ["<redacted>"], ".N": ["GND"]}),
        "{out}"
    );
    let redacted: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "layer_pii_redacted")
        .collect();
    assert_eq!(redacted.len(), 1, "{out}");
    assert_eq!(redacted[0]["severity"], "info");
    assert_eq!(redacted[0]["spans"][0]["path"], "pii.gbr");
}

#[test]
fn rows_are_deterministic() {
    let dir = tempfile::tempdir().expect("temp dir");
    let inputs = [
        write(dir.path(), "sr.gbr", SR),
        write(dir.path(), "block.gbr", BLOCK),
        write(dir.path(), "region.gbr", REGION),
    ];
    let req = request(&inputs);
    assert_eq!(query_text(&req), query_text(&req));
}

/// 钻孔行 attrs 为 tool 定义时的 XNC TA 原值（S3 TASK-003 起；TASK-001 中暂为 {}）。
#[test]
fn drill_rows_have_kind_and_tool_attrs() {
    let kicad = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/generated/packages/kicad-style.zip");
    let out = query(&request(&[kicad]));
    let drills: Vec<Value> = rows(&out)
        .into_iter()
        .filter(|r| r["tool"].is_string())
        .collect();
    assert!(!drills.is_empty(), "{out}");
    for row in &drills {
        assert!(row["kind"] == "hole" || row["kind"] == "slot", "{row}");
        assert_eq!(row["kind"], row["shape"], "{row}");
        let function = match (row["layer"].as_str(), row["tool"].as_str()) {
            (Some("kicad-style.zip!/board-PTH.drl"), Some("T01")) => ["Plated", "PTH", "ViaDrill"],
            (Some("kicad-style.zip!/board-PTH.drl"), Some("T02")) => {
                ["Plated", "PTH", "ComponentDrill"]
            }
            (Some("kicad-style.zip!/board-NPTH.drl"), Some("T01")) => {
                ["NonPlated", "NPTH", "ComponentDrill"]
            }
            _ => panic!("unexpected drill row {row}"),
        };
        assert_eq!(row["attrs"], json!({".AperFunction": function}), "{row}");
        assert_eq!(row["inner_attrs"], Value::Null, "{row}");
    }
}
