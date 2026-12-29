//! diff 端到端集成测试：自比较为零、zip 与目录等价、引用的诊断 id 都在信封中、分页拼接 == 全量、
//! 游标指纹覆盖两侧输入与 align、记录编号与 key_digest、layer_rows 计数守恒、逐字节确定、输出层
//! PII 脱敏、解码失败的属性变化为 uncertain、走线 / region 只改属性的记录形状（UD-05a）。
//! 所有者：TASK-012

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::diff::run;
use copperlens_model::error::ErrorCode;
use copperlens_model::nm::Nm;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::DiffRequest;
use serde_json::{json, Value};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn kicad_zip() -> PathBuf {
    fixture("generated/packages/kicad-style.zip")
}

fn kicad_dir() -> PathBuf {
    fixture("generated/packages/kicad-style")
}

fn request(old: &[PathBuf], new: &[PathBuf]) -> DiffRequest {
    DiffRequest {
        old: old.to_vec(),
        new: new.to_vec(),
        old_overrides: Vec::new(),
        new_overrides: Vec::new(),
        pairs: Vec::new(),
        align: None,
        limit: 1000,
        cursor: None,
    }
}

fn diff_text(req: &DiffRequest) -> String {
    let out = run(req).expect("diff succeeds");
    success_json("diff", out).expect("envelope serializes")
}

fn diff(req: &DiffRequest) -> Value {
    serde_json::from_str(&diff_text(req)).expect("envelope is JSON")
}

fn records(out: &Value) -> &Vec<Value> {
    out["data"]["records"].as_array().expect("records")
}

fn diag_ids(out: &Value) -> BTreeSet<String> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["id"].as_str().expect("id").to_owned())
        .collect()
}

/// 把 kicad-style 目录复制到临时目录，按 edits（文件名 → (原文, 替换)）改写后返回目录。
fn kicad_copy(edits: &[(&str, &str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("kicad-style");
    fs::create_dir(&root).expect("create package dir");
    for entry in fs::read_dir(kicad_dir()).expect("read fixture dir") {
        let entry = entry.expect("dir entry");
        let mut text = fs::read_to_string(entry.path()).expect("read fixture file");
        let name = entry.file_name().to_string_lossy().into_owned();
        for (file, from, to) in edits {
            if *file == name {
                assert!(text.contains(from), "{file} contains {from:?}");
                text = text.replacen(from, to, 1);
            }
        }
        fs::write(root.join(&name), text).expect("write copy");
    }
    dir
}

/// 改动版 kicad：F_Cu 中 SIG3 改名 SIG9、一个 SMD 焊盘右移 0.1 mm；PTH 的 T02 孔径 1.0 → 1.1。
fn kicad_modified() -> tempfile::TempDir {
    kicad_copy(&[
        ("board-F_Cu.gbr", "%TO.N,SIG3*%", "%TO.N,SIG9*%"),
        (
            "board-F_Cu.gbr",
            "D12*\nX139100000Y-80000000D03*",
            "D12*\nX139200000Y-80000000D03*",
        ),
        ("board-PTH.drl", "T02C1.000", "T02C1.100"),
    ])
}

fn package(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("kicad-style")
}

/// 单层顶层铜 Gerber 文件头。
const HEAD: &str = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
%ADD10C,0.5*%\n%ADD11C,0.25*%\n";

/// 在临时目录写一个单层 Gerber（文件名 top.gbr），返回其 path。
fn gerber(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("top.gbr");
    fs::write(&path, format!("{HEAD}{body}M02*\n")).expect("write gerber");
    path
}

/// 两侧各一个单层 Gerber 的 diff。
fn diff_gerbers(old: &str, new: &str) -> Value {
    let (a, b) = (
        tempfile::tempdir().expect("tempdir"),
        tempfile::tempdir().expect("tempdir"),
    );
    let req = request(&[gerber(a.path(), old)], &[gerber(b.path(), new)]);
    diff(&req)
}

/// 记录中引用的全部 Ref（old_ref / new_ref / old_refs / new_refs）的 layer。
fn ref_layers(record: &Value) -> Vec<String> {
    let mut layers = Vec::new();
    for field in ["old_ref", "new_ref"] {
        if let Some(layer) = record[field]["layer"].as_str() {
            layers.push(layer.to_owned());
        }
    }
    for field in ["old_refs", "new_refs"] {
        for r in record[field].as_array().expect("refs array") {
            layers.push(r["layer"].as_str().expect("ref layer").to_owned());
        }
    }
    layers
}

/// 数据中全部 blocked_by 引用的 id。
fn referenced_ids(out: &Value) -> BTreeSet<String> {
    let data = &out["data"];
    let mut ids = BTreeSet::new();
    for list in ["layer_pairs", "drill_pools", "skipped_layers"] {
        for item in data[list].as_array().expect("list") {
            for id in item["blocked_by"].as_array().expect("blocked_by") {
                ids.insert(id.as_str().expect("id").to_owned());
            }
        }
    }
    ids
}

/// 含被 skip 的层（无格式声明的 Excellon）与歧义配对（新侧两个顶层铜）的输入。
fn blocked_inputs() -> (tempfile::TempDir, DiffRequest) {
    let dir = kicad_copy(&[]);
    let root = package(&dir);
    // 内容不同（否则按重复内容丢弃），层身份相同：与旧侧的 F_Cu 无法一对一配对
    let f_cu = fs::read_to_string(root.join("board-F_Cu.gbr")).expect("read F_Cu");
    fs::write(
        root.join("extra-F_Cu.gbr"),
        f_cu.replacen("M02*", "G04 extra copy*\nM02*", 1),
    )
    .expect("write extra F_Cu");
    fs::copy(
        fixture("handwritten/negative/excellon-headless.drl"),
        root.join("headless.drl"),
    )
    .expect("copy headless drill");
    let req = request(&[kicad_zip()], &[root]);
    (dir, req)
}

/// ① 自比较：零记录、铜层 XOR 走 identical_items、两侧同一诊断各带侧前缀。
#[test]
fn self_diff_is_clean() {
    let out = diff(&request(&[kicad_zip()], &[kicad_zip()]));
    assert_eq!(out["ok"], true);
    let data = &out["data"];
    assert_eq!(data["total"], 0, "{data}");
    assert_eq!(records(&out).len(), 0);
    let pairs = data["layer_pairs"].as_array().expect("layer_pairs");
    assert!(!pairs.is_empty());
    let mut copper = 0;
    for pair in pairs {
        assert_eq!(pair["status"], "paired", "{pair}");
        if pair["xor"].get("method").is_some() {
            copper += 1;
            assert_eq!(pair["xor"]["method"], "identical_items", "{pair}");
            assert_eq!(pair["attribution"], "none", "{pair}");
        }
    }
    assert_eq!(copper, 2, "F_Cu and B_Cu");
    let ids: Vec<&str> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["id"].as_str().expect("id"))
        .collect();
    let unique: BTreeSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
    for id in &ids {
        let twin = if id.contains("@old:") {
            id.replacen("@old:", "@new:", 1)
        } else if id.contains("@new:") {
            id.replacen("@new:", "@old:", 1)
        } else {
            continue;
        };
        assert!(unique.contains(twin.as_str()), "{id} has no twin {twin}");
    }
}

/// ② zip 与目录：path 不同但层身份相同，零记录。
#[test]
fn zip_vs_dir_is_clean() {
    let out = diff(&request(&[kicad_zip()], &[kicad_dir()]));
    assert_eq!(out["data"]["total"], 0, "{}", out["data"]);
    for pair in out["data"]["layer_pairs"].as_array().expect("layer_pairs") {
        assert_eq!(pair["status"], "paired", "{pair}");
    }
}

/// ③ data 中引用的每个诊断 id 都在信封 diagnostics 中。
#[test]
fn every_referenced_id_exists() {
    let (_dir, req) = blocked_inputs();
    let out = diff(&req);
    let data = &out["data"];
    let statuses: BTreeSet<&str> = data["layer_pairs"]
        .as_array()
        .expect("layer_pairs")
        .iter()
        .map(|p| p["status"].as_str().expect("status"))
        .collect();
    assert!(statuses.contains("blocked"), "{statuses:?}");
    assert!(
        !data["skipped_layers"]
            .as_array()
            .expect("skipped")
            .is_empty(),
        "{data}"
    );
    let referenced = referenced_ids(&out);
    assert!(!referenced.is_empty());
    let known = diag_ids(&out);
    let dangling: Vec<&String> = referenced.difference(&known).collect();
    assert!(dangling.is_empty(), "dangling ids {dangling:?}");
    // 改动版输入同样成立
    let dir = kicad_modified();
    let out = diff(&request(&[kicad_zip()], &[package(&dir)]));
    let dangling: Vec<String> = referenced_ids(&out)
        .difference(&diag_ids(&out))
        .cloned()
        .collect();
    assert!(dangling.is_empty(), "dangling ids {dangling:?}");
}

/// ④ limit 1 / 2 / 7 逐页拼接的记录与一页全量相同，末页 next_cursor 为 null。
#[test]
fn pages_concat_equal_full() {
    let dir = kicad_modified();
    let mut req = request(&[kicad_zip()], &[package(&dir)]);
    let full = diff(&req);
    let all = records(&full).clone();
    assert!(all.len() >= 7, "{} records", all.len());
    assert_eq!(full["data"]["total"], all.len());
    assert_eq!(full["data"]["next_cursor"], Value::Null);
    assert_eq!(full["data"]["truncated"], false);
    for limit in [1, 2, 7] {
        req.limit = limit;
        req.cursor = None;
        let mut pages = Vec::new();
        loop {
            let out = diff(&req);
            let data = &out["data"];
            pages.extend(records(&out).iter().cloned());
            assert_eq!(data["returned"], records(&out).len());
            assert_eq!(data["total"], all.len());
            // 记录与分页字段之外，每页都完整输出
            for field in ["layer_pairs", "drill_pools", "layer_rows", "skipped_layers"] {
                assert_eq!(data[field], full["data"][field], "{field}");
            }
            match data["next_cursor"].as_str() {
                Some(cursor) => {
                    assert_eq!(data["truncated"], true);
                    req.cursor = Some(cursor.to_owned());
                }
                None => {
                    assert_eq!(data["truncated"], false);
                    break;
                }
            }
        }
        assert_eq!(pages, all, "limit {limit}");
    }
}

/// ⑤ 游标指纹覆盖两侧输入与 align。
#[test]
fn cursor_fingerprint_covers_both_sides_and_align() {
    let dir = kicad_modified();
    let mut req = request(&[kicad_zip()], &[package(&dir)]);
    req.limit = 1;
    let first = diff(&req);
    let cursor = first["data"]["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();
    assert!(cursor.starts_with("c1."), "{cursor}");

    let mut aligned = req.clone();
    aligned.cursor = Some(cursor.clone());
    aligned.align = Some((Nm(1), Nm(0)));
    let err = run(&aligned).expect_err("align changes the fingerprint");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(err.message, "cursor does not match this query");

    let mut other = request(&[kicad_zip()], &[kicad_zip()]);
    other.limit = 1;
    other.cursor = Some(cursor.clone());
    let err = run(&other).expect_err("new input changes the fingerprint");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(err.message, "cursor does not match this query");

    let mut swapped = request(&[package(&dir)], &[kicad_zip()]);
    swapped.limit = 1;
    swapped.cursor = Some(cursor.clone());
    let err = run(&swapped).expect_err("swapping sides changes the fingerprint");
    assert_eq!(err.code, ErrorCode::InvalidArgs);

    // 原请求续读成功
    req.cursor = Some(cursor);
    let second = diff(&req);
    assert_eq!(records(&second).len(), 1);
}

/// ⑥ 记录按全序编号 chg-NNNNNN（含 offset），key_digest 为 16 位小写十六进制。
#[test]
fn ids_are_sequential_and_sorted() {
    let dir = kicad_modified();
    let mut req = request(&[kicad_zip()], &[package(&dir)]);
    req.limit = 3;
    let mut offset = 0;
    loop {
        let out = diff(&req);
        for (i, record) in records(&out).iter().enumerate() {
            assert_eq!(
                record["id"],
                format!("chg-{:06}", offset + i + 1),
                "{record}"
            );
            let digest = record["key_digest"].as_str().expect("key_digest");
            assert_eq!(digest.len(), 16, "{digest}");
            assert!(
                digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{digest}"
            );
        }
        offset += records(&out).len();
        match out["data"]["next_cursor"].as_str() {
            Some(cursor) => req.cursor = Some(cursor.to_owned()),
            None => break,
        }
    }
    assert!(offset >= 7);
}

/// ⑦ 每个 layer_rows 项：total == unchanged + blocked + 记录中引用该层的 Ref 数。
#[test]
fn layer_rows_account_for_every_row() {
    let dir = kicad_modified();
    let (_blocked_dir, blocked) = blocked_inputs();
    for req in [request(&[kicad_zip()], &[package(&dir)]), blocked] {
        let out = diff(&req);
        let mut refs: BTreeMap<String, u64> = BTreeMap::new();
        for record in records(&out) {
            for layer in ref_layers(record) {
                *refs.entry(layer).or_default() += 1;
            }
        }
        let rows = out["data"]["layer_rows"].as_array().expect("layer_rows");
        assert!(!rows.is_empty());
        let listed: BTreeSet<&str> = rows
            .iter()
            .map(|r| r["path"].as_str().expect("path"))
            .collect();
        for layer in refs.keys() {
            assert!(listed.contains(layer.as_str()), "{layer} not in layer_rows");
        }
        for row in rows {
            let path = row["path"].as_str().expect("path");
            let total = row["total"].as_u64().expect("total");
            let unchanged = row["unchanged"].as_u64().expect("unchanged");
            let blocked = row["blocked"].as_u64().expect("blocked");
            let referenced = refs.get(path).copied().unwrap_or(0);
            assert_eq!(
                total,
                unchanged + blocked + referenced,
                "{row} referenced {referenced}"
            );
        }
    }
}

/// ⑧ 同一请求两次输出逐字节相同。
#[test]
fn run_is_byte_deterministic() {
    let dir = kicad_modified();
    let req = request(&[kicad_zip()], &[package(&dir)]);
    assert_eq!(diff_text(&req), diff_text(&req));
    let (_blocked_dir, blocked) = blocked_inputs();
    assert_eq!(diff_text(&blocked), diff_text(&blocked));
}

/// ⑨ 属性值与键文本在输出中脱敏，key_digest 用原始值；每层至多一条 layer_pii_redacted，span 带侧前缀。
#[test]
fn pii_is_redacted_with_prefixed_span() {
    let old = "%TO.P,R1,1*%\nD10*\nX0Y0D03*\n%TD*%\n";
    let new = "%TO.P,R1,1*%\n%TO.CMfr,/home/x/lib*%\nD10*\nX0Y0D03*\n%TD*%\n\
%TO.P,/home/x/R9,1*%\nX5000000Y0D03*\n%TD*%\n%TO.P,/home/y/R9,1*%\nX10000000Y0D03*\n%TD*%\n";
    let out = diff_gerbers(old, new);
    let records = records(&out);
    let modified: Vec<&Value> = records.iter().filter(|r| r["kind"] == "modified").collect();
    assert_eq!(modified.len(), 1, "{records:?}");
    assert_eq!(modified[0]["key"], json!({"refdes": "R1", "pin": "1"}));
    let cmfr: Vec<&Value> = modified[0]["changes"]["attributes"]
        .as_array()
        .expect("attributes")
        .iter()
        .filter(|a| a["name"] == ".CMfr")
        .collect();
    assert_eq!(cmfr.len(), 1);
    assert_eq!(cmfr[0]["new"], json!(["<redacted>"]));
    assert_eq!(cmfr[0]["old"], Value::Null);

    let added: Vec<&Value> = records.iter().filter(|r| r["kind"] == "added").collect();
    assert_eq!(added.len(), 2, "{records:?}");
    for record in &added {
        assert_eq!(record["key"]["refdes"], "<redacted>", "{record}");
        assert_eq!(record["tier"], "x2");
    }
    assert_ne!(added[0]["key_digest"], added[1]["key_digest"]);

    let pii: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "layer_pii_redacted")
        .collect();
    assert_eq!(pii.len(), 1, "{pii:?}");
    let path = pii[0]["spans"][0]["path"].as_str().expect("span path");
    assert!(path.starts_with("new:"), "{path}");
}

/// ⑩ 解码失败的属性变化在输出中为 uncertain（UD-09）。
#[test]
fn undecodable_change_is_uncertain_in_output() {
    let old = "%TO.P,R1,1*%%TO.N,GND*%\nD10*\nX0Y0D03*\n%TD*%\n";
    let new = "%TO.P,R1,1*%%TO.N,G\\qND*%\nD10*\nX0Y0D03*\n%TD*%\n";
    let out = diff_gerbers(old, new);
    let records = records(&out);
    assert_eq!(records.len(), 1, "{records:?}");
    let record = &records[0];
    assert_eq!(record["kind"], "modified");
    let attributes = serde_json::to_string(&record["changes"]["attributes"]).expect("json");
    assert_eq!(
        attributes,
        r#"[{"name":".N","old":["GND"],"new":["G\\qND"],"uncertain":true}]"#
    );
}

/// ⑪ UD-05a：几何层级命中的走线 / region 只改 .N → 只含属性面的 modified 记录。
#[test]
fn geometry_tier_attr_change_record_shape() {
    let body = |track: &str, region: &str| {
        format!(
            "%TO.P,R1,1*%\nD10*\nX0Y0D03*\n%TD*%\n\
%TO.N,{track}*%\nD11*\nX0Y2000000D02*\nX5000000Y2000000D01*\n%TD*%\n\
%TO.N,{region}*%\nG36*\nX0Y4000000D02*\nX1000000Y4000000D01*\nX1000000Y5000000D01*\n\
X0Y5000000D01*\nX0Y4000000D01*\nG37*\n%TD*%\n"
        )
    };
    let out = diff_gerbers(&body("SIG", "A"), &body("GND", "B"));
    let data = &out["data"];
    let records = records(&out);
    assert_eq!(records.len(), 2, "{records:?}");
    let mut seen = Vec::new();
    for record in records {
        assert_eq!(record["kind"], "modified", "{record}");
        assert_eq!(record["tier"], "geometry", "{record}");
        let keys: Vec<&str> = record["key"]
            .as_object()
            .expect("key object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["shape", "size_nm", "points_nm", "polarity"]);
        let (old, new) = match record["old_ref"]["shape"].as_str() {
            Some("stroke") => ("SIG", "GND"),
            Some("region") => ("A", "B"),
            other => panic!("unexpected shape {other:?}"),
        };
        seen.push(
            record["old_ref"]["shape"]
                .as_str()
                .expect("shape")
                .to_owned(),
        );
        let expected = format!(
            r#"{{"geometry":null,"aperture":null,"transform":null,"polarity":null,"attributes":[{{"name":".N","old":["{old}"],"new":["{new}"],"uncertain":false}}],"inner_attributes":[],"plating":null,"diameter_nm":null,"function":null}}"#
        );
        assert_eq!(
            serde_json::to_string(&record["changes"]).expect("json"),
            expected
        );
    }
    seen.sort();
    assert_eq!(seen, ["region", "stroke"]);

    let pairs = data["layer_pairs"].as_array().expect("layer_pairs");
    assert_eq!(pairs.len(), 1);
    let pair = &pairs[0];
    assert_eq!(pair["tier"], "x2");
    assert_eq!(pair["unchanged"], 1);
    assert_eq!(pair["aperture_code_only"], 0);
    assert_eq!(pair["xor"]["method"], "identical_items");
    assert_eq!(pair["attribution"], "representation_only");

    let rows = data["layer_rows"].as_array().expect("layer_rows");
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["total"], 3, "{row}");
        assert_eq!(row["unchanged"], 1, "{row}");
        assert_eq!(row["blocked"], 0, "{row}");
    }
}

// CP-ECO-MISMATCH 守护：几何与属性都不变、只有源字节偏移（新侧多一行 G04）与宏光圈 D 码换号时，
// 匹配、分字段比较与层 XOR 都不受影响：零记录、全部 unchanged、宏 flash 只计 aperture_code_only、
// XOR 为 identical_items
#[test]
fn byte_offset_and_macro_renumber_are_unchanged() {
    let body = |code: u32| {
        format!(
            "%AMPAD2*1,1,0.8,0,0*1,1,0.4,1,0*%\n%ADD{code}PAD2*%\n\
%TO.P,U1,1*%\nD{code}*\nX0Y0D03*\n%TD*%\n\
%TO.N,A*%\nD11*\nX0Y2000000D02*\nX5000000Y2000000D01*\n%TD*%\n\
%TO.N,A*%\nG36*\nX0Y4000000D02*\nX1000000Y4000000D01*\nX1000000Y5000000D01*\n\
X0Y5000000D01*\nX0Y4000000D01*\nG37*\n%TD*%\n"
        )
    };
    let out = diff_gerbers(&body(20), &format!("G04 offset only*\n{}", body(30)));
    let data = &out["data"];
    assert_eq!(data["total"], 0, "{data}");
    let pairs = data["layer_pairs"].as_array().expect("layer_pairs");
    assert_eq!(pairs.len(), 1);
    let pair = &pairs[0];
    assert_eq!(pair["unchanged"], 3, "{pair}");
    assert_eq!(pair["aperture_code_only"], 1, "{pair}");
    assert_eq!(pair["xor"]["method"], "identical_items", "{pair}");
    assert_eq!(pair["xor"]["uncertain"], false, "{pair}");
}

// ---- 钻孔池单侧 unknown 池 / 跨池阻断 / 同孔心多孔径（TASK-001：COR-001 / COR-003 / COR-002）----

/// 镀铜孔的 XNC tool 属性行。
const PTH_ATTR: &str = "; #@! TA.AperFunction,Plated,PTH,ComponentDrill\n";

/// M48 + METRIC 头（tools 为 tool 定义及其前面的 XNC 属性行）、G90 / G05、体、M30。
fn drl_text(tools: &str, body: &str) -> String {
    format!("M48\nMETRIC\n{tools}%\nG90\nG05\n{body}M30\n")
}

/// 来源 run-3af3ca6db70a/work/repro/drx/c1/old：T1 无镀铜属性，两孔。
fn c1_old() -> String {
    drl_text("T1C0.400\n", "T1\nX1.0Y1.0\nX5.0Y1.0\n")
}

/// 来源 run-3af3ca6db70a/work/repro/drx/c1/new：同 c1/old，T1 带 PTH 属性。
fn c1_new() -> String {
    drl_text(&format!("{PTH_ATTR}T1C0.400\n"), "T1\nX1.0Y1.0\nX5.0Y1.0\n")
}

/// 来源 run-3af3ca6db70a/work/repro/drx/c4/old：T1 无镀铜属性、孔 (1, 1)；T2 未定义、孔 (5, 1)。
fn c4_old() -> String {
    drl_text("T1C0.400\n", "T1\nX1.0Y1.0\nT2\nX5.0Y1.0\n")
}

/// 来源 run-3af3ca6db70a/work/repro/drx/c2/old：PTH T1 0.3、PTH T2 0.5，两孔都在 (1, 1)。
fn c2_old() -> String {
    drl_text(
        &format!("{PTH_ATTR}T1C0.300\n{PTH_ATTR}T2C0.500\n"),
        "T1\nX1.0Y1.0\nT2\nX1.0Y1.0\n",
    )
}

/// 来源 run-3af3ca6db70a/work/repro/drx/c2/new：只把两个 tool 的孔径对调。
fn c2_new() -> String {
    drl_text(
        &format!("{PTH_ATTR}T1C0.500\n{PTH_ATTR}T2C0.300\n"),
        "T1\nX1.0Y1.0\nT2\nX1.0Y1.0\n",
    )
}

/// 临时目录下 old/a.drl 与 new/a.drl 的 diff 请求（层 path 为 old:old/a.drl 与 new:new/a.drl）。
fn drill_request(old: &str, new: &str) -> (tempfile::TempDir, DiffRequest) {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut roots = Vec::new();
    for (name, text) in [("old", old), ("new", new)] {
        let root = dir.path().join(name);
        fs::create_dir(&root).expect("create side dir");
        fs::write(root.join("a.drl"), text).expect("write a.drl");
        roots.push(root);
    }
    let req = request(&roots[..1], &roots[1..]);
    (dir, req)
}

/// 1a 的输入：旧侧 unknown 池、新侧 plated 池。
fn one_sided_unknown() -> (tempfile::TempDir, DiffRequest) {
    drill_request(&c1_old(), &c1_new())
}

/// 1b 的输入：交换 1a 的两侧。
fn one_sided_unknown_reversed() -> (tempfile::TempDir, DiffRequest) {
    drill_request(&c1_new(), &c1_old())
}

/// 1c 的输入：新侧孔整体右移 1 mm，align = (1 mm, 0)。
fn one_sided_unknown_aligned() -> (tempfile::TempDir, DiffRequest) {
    let shifted = drl_text(&format!("{PTH_ATTR}T1C0.400\n"), "T1\nX2.0Y1.0\nX6.0Y1.0\n");
    let (dir, mut req) = drill_request(&c1_old(), &shifted);
    req.align = Some((Nm(1_000_000), Nm(0)));
    (dir, req)
}

/// 1d 的输入（来源 review COR-001 failure_scenario）：rev-a 对 eagle-style.zip。
fn eco_rev_a_vs_eagle() -> DiffRequest {
    request(
        &[fixture("handwritten/diff-eco/rev-a")],
        &[fixture("generated/packages/eagle-style.zip")],
    )
}

/// 1f 的输入：旧侧 unknown 池因未定义的 T2 被阻断，新侧 plated 池有两孔。
fn blocked_unknown_vs_plated() -> (tempfile::TempDir, DiffRequest) {
    drill_request(&c4_old(), &c1_new())
}

/// 1j 的输入：同孔心两孔、只对调 tool 孔径。
fn coincident_tool_swap() -> (tempfile::TempDir, DiffRequest) {
    drill_request(&c2_old(), &c2_new())
}

fn drill_pool<'a>(out: &'a Value, plating: &str) -> &'a Value {
    out["data"]["drill_pools"]
        .as_array()
        .expect("drill_pools")
        .iter()
        .find(|p| p["plating"] == plating)
        .unwrap_or_else(|| panic!("no {plating} pool in {}", out["data"]))
}

fn layer_row<'a>(out: &'a Value, path: &str) -> &'a Value {
    out["data"]["layer_rows"]
        .as_array()
        .expect("layer_rows")
        .iter()
        .find(|r| r["path"] == path)
        .unwrap_or_else(|| panic!("no layer_rows entry {path} in {}", out["data"]))
}

/// (total, unchanged, blocked)。
fn row_counts(row: &Value) -> (u64, u64, u64) {
    let n = |k: &str| row[k].as_u64().unwrap_or_else(|| panic!("{k} in {row}"));
    (n("total"), n("unchanged"), n("blocked"))
}

/// 每个 layer_rows 项 total == unchanged + blocked + 记录中引用该层的 Ref 数（与
/// layer_rows_account_for_every_row 同一口径），且每个被引用的层都在 layer_rows 中。
fn assert_rows_conserved(out: &Value) {
    let mut refs: BTreeMap<String, u64> = BTreeMap::new();
    for record in records(out) {
        for layer in ref_layers(record) {
            *refs.entry(layer).or_default() += 1;
        }
    }
    let rows = out["data"]["layer_rows"].as_array().expect("layer_rows");
    assert!(!rows.is_empty(), "{}", out["data"]);
    for layer in refs.keys() {
        assert!(
            rows.iter().any(|r| r["path"] == layer.as_str()),
            "{layer} not in layer_rows"
        );
    }
    for row in rows {
        let (total, unchanged, blocked) = row_counts(row);
        let path = row["path"].as_str().expect("path");
        let referenced = refs.get(path).copied().unwrap_or(0);
        assert_eq!(
            total,
            unchanged + blocked + referenced,
            "{row} referenced {referenced}"
        );
    }
}

/// data 中引用的每个诊断 id 都在信封 diagnostics 中。
fn assert_no_dangling_ids(out: &Value) {
    let dangling: Vec<String> = referenced_ids(out)
        .difference(&diag_ids(out))
        .cloned()
        .collect();
    assert!(dangling.is_empty(), "dangling ids {dangling:?}");
}

/// 1a 与 1b 共同的断言：两条 unknown 池的 modified，镀铜 / 功能变化如给定，孔径不变；
/// 两池 unchanged 0、未阻断；两层都是 2 行、全部由记录引用。
fn assert_one_sided_records(out: &Value, plating: Value, function: Value) {
    let records = records(out);
    assert_eq!(records.len(), 2, "{records:#?}");
    for record in records {
        assert_eq!(record["kind"], "modified", "{record}");
        assert_eq!(record["pool"], "unknown", "{record}");
        assert_eq!(record["changes"]["plating"], plating, "{record}");
        assert_eq!(record["changes"]["function"], function, "{record}");
        assert_eq!(record["changes"]["diameter_nm"], Value::Null, "{record}");
    }
    for plating in ["plated", "unknown"] {
        let pool = drill_pool(out, plating);
        assert_eq!(pool["unchanged"], 0, "{pool}");
        assert_eq!(pool["blocked_by"], json!([]), "{pool}");
    }
    for path in ["old:old/a.drl", "new:new/a.drl"] {
        assert_eq!(row_counts(layer_row(out, path)), (2, 0, 0), "{path}");
    }
}

/// 1a（COR-001）：旧侧只有 unknown 池、新侧只有 plated 池时，跨池配对的两孔是两条 modified
/// （镀铜 unknown → plated 且 uncertain），GAP_BASE 上 records 为 []。
#[test]
fn one_sided_unknown_pool_reports_cross_pairs() {
    let (_dir, req) = one_sided_unknown();
    let out = diff(&req);
    assert_one_sided_records(
        &out,
        json!({"old": "unknown", "new": "plated", "uncertain": true}),
        json!({"old": null, "new": "component_drill"}),
    );
}

/// 1b（COR-001）：反向（旧侧 plated、新侧 unknown）。
#[test]
fn one_sided_unknown_pool_reverse_direction() {
    let (_dir, req) = one_sided_unknown_reversed();
    let out = diff(&req);
    assert_one_sided_records(
        &out,
        json!({"old": "plated", "new": "unknown", "uncertain": true}),
        json!({"old": "component_drill", "new": null}),
    );
}

/// 1c（COR-001）：带 align 时跨池配对照常，delta_nm 为 new_at − old_at（不减 align）。
#[test]
fn one_sided_unknown_pool_with_align() {
    let (_dir, req) = one_sided_unknown_aligned();
    let out = diff(&req);
    let records = records(&out);
    assert_eq!(records.len(), 2, "{records:#?}");
    for record in records {
        assert_eq!(record["kind"], "modified", "{record}");
        assert_eq!(record["pool"], "unknown", "{record}");
        assert_eq!(
            record["delta_nm"],
            json!({"x": 1_000_000, "y": 0}),
            "{record}"
        );
    }
}

/// 1d（COR-001，来源 review failure_scenario）：rev-a 的 PTH 孔 (10 mm, 10 mm) 与 eagle 的 unknown
/// 池孔跨池配对为 resized 0.4 → 1.0 mm（按 ISS-20261221-005 的已登记限制不带镀铜变化）。
#[test]
fn eco_rev_a_vs_eagle_reports_cross_pool_hole() {
    let out = diff(&eco_rev_a_vs_eagle());
    let resized: Vec<&Value> = records(&out)
        .iter()
        .filter(|r| r["kind"] == "resized")
        .collect();
    assert_eq!(resized.len(), 1, "{resized:#?}");
    let record = resized[0];
    assert_eq!(record["pool"], "unknown", "{record}");
    assert_eq!(
        record["old_ref"]["layer"], "old:rev-a/board-PTH.drl",
        "{record}"
    );
    assert_eq!(record["old_ref"]["object"], 0, "{record}");
    assert_eq!(
        record["new_ref"]["layer"], "new:eagle-style.zip!/board.drd",
        "{record}"
    );
    assert_eq!(record["new_ref"]["object"], 0, "{record}");
    assert_eq!(
        record["changes"]["diameter_nm"],
        json!({"old": 400_000, "new": 1_000_000}),
        "{record}"
    );
    assert_eq!(out["data"]["total"], 50, "{}", out["data"]);
    assert_eq!(layer_row(&out, "old:rev-a/board-PTH.drl")["total"], 5);
    assert_eq!(
        layer_row(&out, "new:eagle-style.zip!/board.drd")["total"],
        4
    );
    assert_rows_conserved(&out);
}

/// 1f（COR-003）：unknown 池被阻断时，可能与之跨池配对的 plated 池整池阻断并引用 unknown 池的
/// 诊断（GAP_BASE 上 plated 池 blocked_by [] 且有 2 条 added）。
#[test]
fn blocked_unknown_pool_propagates_to_known_pool() {
    let (_dir, req) = blocked_unknown_vs_plated();
    let out = diff(&req);
    assert_eq!(records(&out).len(), 0, "{:#?}", records(&out));
    let unknown = drill_pool(&out, "unknown");
    let plated = drill_pool(&out, "plated");
    assert_eq!(plated["unchanged"], Value::Null, "{plated}");
    let upstream = unknown["blocked_by"][0].clone();
    assert!(upstream.is_string(), "{unknown}");
    assert!(
        plated["blocked_by"]
            .as_array()
            .expect("blocked_by")
            .contains(&upstream),
        "{plated} vs {unknown}"
    );
    assert_eq!(row_counts(layer_row(&out, "new:new/a.drl")), (2, 0, 2));
    assert_eq!(row_counts(layer_row(&out, "old:old/a.drl")), (2, 0, 2));
    assert_no_dangling_ids(&out);
}

/// 1j（COR-002）：同孔心两孔只对调 tool 孔径 → 无记录，plated 池 unchanged 2。
#[test]
fn coincident_holes_tool_swap_has_no_records() {
    let (_dir, req) = coincident_tool_swap();
    let out = diff(&req);
    assert_eq!(records(&out).len(), 0, "{:#?}", records(&out));
    assert_eq!(drill_pool(&out, "plated")["unchanged"], 2);
}

/// 1n：1a / 1b / 1c / 1d / 1f / 1j 的输出逐层守恒，且引用的诊断 id 都存在。
#[test]
fn drill_pool_layer_rows_are_conserved() {
    let cases = [
        one_sided_unknown(),
        one_sided_unknown_reversed(),
        one_sided_unknown_aligned(),
        blocked_unknown_vs_plated(),
        coincident_tool_swap(),
    ];
    let eco = eco_rev_a_vs_eagle();
    let requests = cases.iter().map(|(_, req)| req).chain([&eco]);
    for req in requests {
        let out = diff(req);
        assert_rows_conserved(&out);
        assert_no_dangling_ids(&out);
    }
}

/// 可能漏读钻孔（DD-18）：只有一侧或两侧都漏读时，全部钻孔池都不比较，缺失的孔不能报成 removed / added；没有读到
/// 任何孔时也给出 Blocked 的池。两侧完整时照常比较，Gerber 钻孔层的图元已按孔读取，不算漏读。
#[test]
fn drill_pools_blocked_when_holes_may_be_missing() {
    let drill = |body: &str| format!("M48\nMETRIC\nT1C0.300\n%\nT1\n{body}M30\n");
    let (one, two) = (drill("X1.0Y1.0\n"), drill("X1.0Y1.0\nX5.0Y1.0\n"));
    let gerber = "%TF.FileFunction,Plated,1,2,PTH,Drill*%\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n\
                  %ADD10C,0.3*%\nD10*\nX5000000Y0D03*\nM02*\n";
    let lost = ("b.drl", "not a drill file");
    let cut = one.replace("M30\n", "");
    let ids = ["ingest_suspected_drill@", "excellon_end_missing@"];
    type Files<'a> = &'a [(&'a str, &'a str)];
    let undeclared = "%\nT01C0.3\nX010000Y010000\nM30\n";
    let unnamed = gerber.split_once('\n').expect("X2 line").1;
    let cases: [(Files, Files, Option<usize>, u64); 10] = [
        (&[("a.drl", &two)], &[("a.drl", &one)], None, 1),
        (&[("a.drl", &two)], &[("a.drl", &one), lost], Some(1), 0),
        (&[("a.drl", &one), lost], &[("a.drl", &two)], Some(1), 0),
        (
            &[("a.drl", &two), lost],
            &[("a.drl", &one), lost],
            Some(2),
            0,
        ),
        (
            &[("a.drl", &one), lost],
            &[("a.drl", &one), lost],
            Some(2),
            0,
        ),
        (&[("a.drl", &two)], &[("a.drl", &cut)], Some(1), 0),
        (&[lost], &[lost], Some(2), 0),
        (&[("a.gbr", gerber)], &[("a.gbr", gerber)], None, 0),
        // 角色未知的 Gerber 没有当钻孔读入
        (&[("a.drl", unnamed)], &[("a.drl", unnamed)], Some(2), 0),
        // 格式未声明，孔位不可用
        (
            &[("a.drl", undeclared)],
            &[("a.drl", undeclared)],
            Some(0),
            0,
        ),
    ];
    for (old, new, missing, total) in cases {
        let dir = tempfile::tempdir().expect("temp dir");
        let put = |side: &str, files: Files| -> Vec<PathBuf> {
            let root = dir.path().join(side);
            fs::create_dir(&root).expect("create side");
            files
                .iter()
                .map(|(name, text)| {
                    let path = root.join(name);
                    fs::write(&path, text).expect("write");
                    path
                })
                .collect()
        };
        let out = diff(&request(&put("o", old), &put("n", new)));
        assert_eq!(out["data"]["total"], total, "{out}");
        let pools = out["data"]["drill_pools"].as_array().expect("pools");
        assert_eq!(pools.len(), 1, "{out}");
        assert_eq!(pools[0]["unchanged"].is_null(), missing.is_some(), "{out}");
        let Some(missing) = missing else { continue };
        assert_eq!(out["status"], "blocked", "{out}");
        assert_eq!(pools[0]["blocked_by"].as_array().expect("ids").len(), 1);
        let message = out["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .find(|d| d["code"] == "diff_drill_pool_blocked")
            .and_then(|d| d["message"].as_str())
            .expect("message");
        let cited: usize = ids.iter().map(|id| message.matches(id).count()).sum();
        assert_eq!(cited, missing, "{message}");
    }
}
