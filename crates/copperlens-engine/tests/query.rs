//! query 集成测试：layer / role / bbox / aperture / tool 过滤、稳定排序、游标分页（拼接 == 全量、
//! 末页 next_cursor 为显式 null、指纹不符 → invalid_args）、阻断层与确定性。所有者：TASK-014
//! X2 过滤（net / component / pin / aper_function）、x2_absent_layers / x2_unavailable_layers 与旧游标
//! 兼容：S3 TASK-003

use std::fs;
use std::path::PathBuf;

use copperlens_engine::query::run;
use copperlens_model::error::ErrorCode;
use copperlens_model::nm::Nm;
use copperlens_spec::envelope::{success_json, CommandError};
use copperlens_spec::request::{BBoxNm, QueryRequest};
use serde_json::Value;

const F_CU: &str = "kicad-style.zip!/board-F_Cu.gbr";

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn kicad() -> PathBuf {
    fixture("generated/packages/kicad-style.zip")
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
        limit: 100,
        cursor: None,
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

fn query_text(req: &QueryRequest) -> String {
    let out = run(req).expect("query succeeds");
    success_json("query", out).expect("envelope serializes")
}

fn query(req: &QueryRequest) -> Value {
    serde_json::from_str(&query_text(req)).expect("envelope is JSON")
}

fn query_err(req: &QueryRequest) -> CommandError {
    run(req).expect_err("query fails")
}

fn rows(out: &Value) -> &Vec<Value> {
    out["data"]["rows"].as_array().expect("rows")
}

fn bbox_of(row: &Value) -> [i64; 4] {
    let b = &row["bbox_nm"];
    ["x0", "y0", "x1", "y1"].map(|k| b[k].as_i64().expect("bbox coordinate"))
}

#[test]
fn query_layer_filter_exact_path() {
    let mut req = request(&[kicad()]);
    req.layer = strings(&[F_CU]);
    let out = query(&req);
    let selected = rows(&out);
    assert!(!selected.is_empty());
    assert!(selected.iter().all(|r| r["layer"] == F_CU), "{selected:?}");
    assert_eq!(out["data"]["total"], selected.len());

    // 只有逐字节相等的 path 才匹配
    req.layer = strings(&["board-F_Cu.gbr", "KICAD-STYLE.ZIP!/board-F_Cu.gbr"]);
    let out = query(&req);
    assert_eq!(out["data"]["total"], 0);
}

#[test]
fn query_role_filter() {
    let mut req = request(&[kicad()]);
    req.role = strings(&["copper_bottom"]);
    let out = query(&req);
    let bottom = rows(&out);
    assert!(!bottom.is_empty());
    assert!(
        bottom
            .iter()
            .all(|r| r["layer"] == "kicad-style.zip!/board-B_Cu.gbr"),
        "{bottom:?}"
    );

    req.role = strings(&["copper_top", "copper_bottom"]);
    let both = query(&req);
    let layers: Vec<&str> = rows(&both)
        .iter()
        .map(|r| r["layer"].as_str().expect("layer"))
        .collect();
    // 叠层顺序：顶层铜在底层铜之前
    let first_bottom = layers
        .iter()
        .position(|l| l.ends_with("B_Cu.gbr"))
        .expect("bottom rows");
    assert!(layers[..first_bottom].iter().all(|l| *l == F_CU));
    assert!(layers[first_bottom..]
        .iter()
        .all(|l| l.ends_with("B_Cu.gbr")));
}

#[test]
fn query_bbox_filter_intersects() {
    let mut req = request(&[kicad()]);
    req.layer = strings(&[F_CU]);
    let full = query(&req);
    let all = rows(&full).clone();
    assert!(all.len() > 2);

    // 以第一行的右边界为左边界的窄框：边界相接的行也包含在内
    let [_, y0, x1, _] = bbox_of(&all[0]);
    let area = [x1, y0, x1 + 1_000, y0 + 1_000];
    req.bbox = Some(BBoxNm {
        x0: Nm(area[0]),
        y0: Nm(area[1]),
        x1: Nm(area[2]),
        y1: Nm(area[3]),
    });
    let out = query(&req);
    let expected: Vec<&Value> = all
        .iter()
        .filter(|r| {
            let [rx0, ry0, rx1, ry1] = bbox_of(r);
            rx0 <= area[2] && area[0] <= rx1 && ry0 <= area[3] && area[1] <= ry1
        })
        .collect();
    let got: Vec<&Value> = rows(&out).iter().collect();
    assert_eq!(got, expected);
    assert!(
        got.contains(&&all[0]),
        "the row touching the box edge is included"
    );
    assert!(got.len() < all.len());
}

#[test]
fn query_aperture_filter_innermost_dcode() {
    let mut req = request(&[fixture("generated/gerber/block-aperture.gbr")]);
    req.aperture = strings(&["D10"]);
    let out = query(&req);
    let flashed = rows(&out);
    // D100 块被 flash 3 次，每次块内有一个 D10 flash
    assert_eq!(flashed.len(), 3, "{flashed:?}");
    for (row, object) in flashed.iter().zip(0..) {
        assert_eq!(row["aperture"], "D10");
        assert_eq!(row["shape"], "circle");
        assert_eq!(row["object"], object);
    }
    // "D010" 按整数归一；块本身的 D100 不出现在展开后的图元上
    req.aperture = strings(&["D010"]);
    assert_eq!(query(&req)["data"]["total"], 3);
    req.aperture = strings(&["D100"]);
    assert_eq!(query(&req)["data"]["total"], 0);
}

#[test]
fn query_tool_filter_drill_rows() {
    let mut req = request(&[kicad()]);
    req.tool = strings(&["T01"]);
    let out = query(&req);
    let drilled = rows(&out);
    assert!(!drilled.is_empty());
    for row in drilled {
        assert!(row["shape"] == "hole" || row["shape"] == "slot", "{row}");
        assert_eq!(row["tool"], "T01");
        assert!(row["polarity"].is_null() && row["aperture"].is_null());
        assert!(row["diameter_nm"].as_i64().expect("diameter") > 0);
        // hole 行的 at 是孔心（也是包围盒中心），slot 行的 at 为 null
        if row["shape"] == "hole" {
            let bbox = &row["bbox_nm"];
            let center = |lo: &str, hi: &str| {
                (bbox[lo].as_i64().expect("bbox") + bbox[hi].as_i64().expect("bbox")) / 2
            };
            assert_eq!(row["at"]["x"].as_i64(), Some(center("x0", "x1")), "{row}");
            assert_eq!(row["at"]["y"].as_i64(), Some(center("y0", "y1")), "{row}");
        } else {
            assert!(row["at"].is_null(), "{row}");
        }
    }
    for alias in ["T1", "T001"] {
        req.tool = strings(&[alias]);
        assert_eq!(rows(&query(&req)), drilled, "{alias}");
    }
}

/// 从第一页起按 next_cursor 翻到末页，返回拼接的行与最后一页。
fn all_pages(req: &QueryRequest, limit: u32) -> (Vec<Value>, Value) {
    let mut req = req.clone();
    req.limit = limit;
    let mut collected = Vec::new();
    loop {
        let page = query(&req);
        let data = &page["data"];
        assert_eq!(data["returned"], rows(&page).len());
        assert!(rows(&page).len() <= limit as usize);
        collected.extend(rows(&page).iter().cloned());
        match data["next_cursor"].as_str() {
            Some(cursor) => {
                assert_eq!(data["truncated"], true);
                req.cursor = Some(cursor.to_owned());
            }
            None => return (collected, page),
        }
    }
}

#[test]
fn query_pagination_concat_equals_full() {
    let mut req = request(&[kicad()]);
    req.layer = strings(&[F_CU]);
    req.limit = 1000;
    let full = query(&req);
    let expected = rows(&full).clone();
    assert!(expected.len() > 7, "enough rows to span several pages");
    assert!(full["data"]["next_cursor"].is_null());
    for limit in [1, 2, 7] {
        let (collected, last) = all_pages(&req, limit);
        assert_eq!(collected, expected, "limit {limit}");
        assert_eq!(last["data"]["total"], expected.len());
    }
}

#[test]
fn query_last_page_next_cursor_null() {
    let mut req = request(&[kicad()]);
    req.layer = strings(&[F_CU]);
    let (_, last) = all_pages(&req, 7);
    let text = serde_json::to_string(&last["data"]).expect("data");
    assert!(text.contains("\"next_cursor\":null"), "{text}");
    assert_eq!(last["data"]["truncated"], false);

    // 引擎输出的原文同样带显式 null
    let mut first = req.clone();
    first.limit = 1000;
    let raw = query_text(&first);
    assert!(
        raw.contains("\"next_cursor\":null,\"truncated\":false"),
        "{raw}"
    );
}

#[test]
fn query_cursor_mismatch_invalid_args() {
    let mut req = request(&[kicad()]);
    req.role = strings(&["copper_top"]);
    req.limit = 2;
    let page = query(&req);
    let cursor = page["data"]["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();

    let mut other = req.clone();
    other.role = strings(&["copper_bottom"]);
    other.cursor = Some(cursor.clone());
    let err = query_err(&other);
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(err.message, "cursor does not match this query");

    // limit 不在指纹中：同一查询换页大小仍可续读
    let mut resized = req.clone();
    resized.limit = 3;
    resized.cursor = Some(cursor);
    assert_eq!(query(&resized)["ok"], true);

    for garbage in ["c1", "c1.zz.zz", "c9.0000000000000001.0000000000000000"] {
        let mut bad = req.clone();
        bad.cursor = Some(garbage.to_owned());
        assert_eq!(query_err(&bad).code, ErrorCode::InvalidArgs, "{garbage}");
    }
}

#[test]
fn query_blocked_layer_listed_in_skipped() {
    let out = query(&request(&[fixture(
        "handwritten/negative/gerber-missing-fs.gbr",
    )]));
    assert!(rows(&out).is_empty());
    assert_eq!(out["data"]["total"], 0);
    let skipped = out["data"]["skipped_layers"].as_array().expect("skipped");
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["path"], "gerber-missing-fs.gbr");
    let blocked_by = skipped[0]["blocked_by"].as_array().expect("blocked_by");
    assert!(!blocked_by.is_empty());
    let ids: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| &d["id"])
        .collect();
    assert!(blocked_by.iter().all(|id| ids.contains(&id)), "{out}");

    let out = query(&request(&[fixture(
        "handwritten/negative/excellon-headless.drl",
    )]));
    let skipped = out["data"]["skipped_layers"].as_array().expect("skipped");
    assert_eq!(skipped[0]["path"], "excellon-headless.drl");
    assert!(!skipped[0]["blocked_by"].as_array().expect("ids").is_empty());
}

/// 可能漏读钻孔的文件列入 skipped_layers：没有读入的 .drl 与有一行读不出的钻孔（已读到的孔照常列出）；条件不会
/// 选中钻孔行时不列。Gerber 钻孔层的图元已按行列出，不算漏读。
#[test]
fn query_lists_files_whose_holes_may_be_missing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).expect("write");
        path
    };
    let partial = write(
        "a.drl",
        "M48\nMETRIC\nT1C0.300\n%\nT1\nX1.0Y1.0\nX5.0Y1.0A0.5\nM30\n",
    );
    let lost = write("b.drl", "not a drill file");
    let gerber = write(
        "c.gbr",
        "%TF.FileFunction,Plated,1,2,PTH,Drill*%\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n\
         %ADD10C,0.3*%\nD10*\nX5000000Y0D03*\nM02*\n",
    );
    type Edit = fn(&mut QueryRequest);
    let cases: [(Edit, u64, &[&str]); 6] = [
        (|_| {}, 2, &["a.drl", "b.drl"]),
        (|r| r.role = vec!["drill".into()], 2, &["a.drl", "b.drl"]),
        (|r| r.tool = vec!["T1".into()], 1, &["a.drl", "b.drl"]),
        (|r| r.layer = vec!["b.drl".into()], 0, &["b.drl"]),
        (|r| r.role = vec!["copper_top".into()], 0, &[]),
        (|r| r.aperture = vec!["D10".into()], 1, &[]),
    ];
    for (edit, total, listed) in cases {
        let mut req = request(&[partial.clone(), lost.clone(), gerber.clone()]);
        edit(&mut req);
        let out = query(&req);
        assert_eq!(out["data"]["total"], total, "{out}");
        let skipped = out["data"]["skipped_layers"].as_array().expect("skipped");
        let mut paths: Vec<&str> = skipped
            .iter()
            .map(|s| s["path"].as_str().expect("path"))
            .collect();
        paths.sort_unstable();
        assert_eq!(paths, listed, "{out}");
        for s in skipped {
            assert_eq!(s["blocked_by"].as_array().expect("ids").len(), 1, "{out}");
        }
    }

    // 识别出的 .rou 没有声明格式，槽的位置不可用
    let rou = write(
        "e.rou",
        "%\nG90\nT01\nG00X010000Y010000\nM15\nG01X020000\nM16\nM30\n",
    );
    let mut req = request(&[rou]);
    req.role = vec!["drill".into()];
    let out = query(&req);
    assert_eq!(out["data"]["skipped_layers"][0]["path"], "e.rou", "{out}");

    // 孔位被阻断的文件孔数也不可信，只列一次
    let blocked = write("d.drl", "M48\nMETRIC\nT1C0.300\n%\nT1\nX1.0Y1.0\nM02\n");
    let out = query(&request(&[blocked]));
    let skipped = out["data"]["skipped_layers"].as_array().expect("skipped");
    assert_eq!(skipped.len(), 1, "{out}");
}

/// 每种使孔数不可信的原因都写入 blocked_by：角色未知的 Excellon 不被 role 条件选中，只由漏读列表列出。
#[test]
fn query_unread_drill_always_names_its_cause() {
    for (body, code) in [
        (
            "T1\nX1.0Y1.0\nR0X1.0\nM30\n",
            "excellon_hit_count_untrusted",
        ),
        ("X1.0Y1.0\nM30\n", "excellon_tool_change_missing"),
        ("T1\nX1.0Y1.0A0.5\nM30\n", "excellon_slot_unsupported"),
        ("T1\nX1.0Y1.0\n", "excellon_end_missing"),
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("holes.nc");
        std::fs::write(&path, format!("M48\nMETRIC\nT1C0.300\n%\n{body}")).expect("write");
        let mut req = request(&[path]);
        req.role = vec!["drill".into()];
        let out = query(&req);
        assert!(rows(&out).is_empty(), "{out}");
        let skipped = out["data"]["skipped_layers"].as_array().expect("skipped");
        assert_eq!(skipped.len(), 1, "{out}");
        let ids = skipped[0]["blocked_by"].as_array().expect("ids");
        assert_eq!(ids.len(), 1, "{code}: {out}");
        assert!(
            ids[0]
                .as_str()
                .is_some_and(|id| id.starts_with(&format!("{code}@holes.nc:"))),
            "{code}: {out}"
        );
    }
}

#[test]
fn query_rows_have_span_and_bbox() {
    let mut req = request(&[
        kicad(),
        fixture("generated/packages/altium-style"),
        fixture("generated/gerber/block-aperture.gbr"),
    ]);
    req.limit = 1000;
    let out = query(&req);
    let all = rows(&out);
    assert!(all.len() > 50);
    for row in all {
        let span = &row["span"];
        assert_eq!(span["path"], row["layer"]);
        assert!(
            span["byte_end"].as_u64().expect("byte_end")
                > span["byte_start"].as_u64().expect("byte_start"),
            "{row}"
        );
        let [x0, y0, x1, y1] = bbox_of(row);
        assert!(x0 <= x1 && y0 <= y1, "{row}");
    }
}

#[test]
fn query_deterministic() {
    let mut req = request(&[kicad(), fixture("generated/packages/altium-style")]);
    req.limit = 1000;
    let first = query_text(&req);
    let second = query_text(&req);
    assert_eq!(first, second);
}

#[test]
fn query_invalid_filters_invalid_args() {
    let base = request(&[kicad()]);
    let cases: Vec<(QueryRequest, &str)> = vec![
        (
            QueryRequest {
                role: strings(&["copper"]),
                ..base.clone()
            },
            "argument 'role' must be one of",
        ),
        (
            QueryRequest {
                aperture: strings(&["10"]),
                ..base.clone()
            },
            "argument 'aperture' must look like D<number>",
        ),
        (
            QueryRequest {
                tool: strings(&["T"]),
                ..base.clone()
            },
            "argument 'tool' must look like T<number>",
        ),
        (
            QueryRequest {
                limit: 0,
                ..base.clone()
            },
            "argument 'limit' must be between 1 and 1000, got 0",
        ),
        (
            QueryRequest {
                limit: 1001,
                ..base.clone()
            },
            "argument 'limit' must be between 1 and 1000, got 1001",
        ),
    ];
    for (req, expected) in cases {
        let err = query_err(&req);
        assert_eq!(err.code, ErrorCode::InvalidArgs);
        assert!(err.message.starts_with(expected), "{}", err.message);
    }
}

/// 改动前发出的游标（基线 golden query-kicad-style-copper-top 的 next_cursor）继续有效：新过滤全空时
/// 指纹字节与基线相同（回归锚点）。
#[test]
fn query_old_cursor_still_valid() {
    let mut req = request(&[kicad()]);
    req.role = strings(&["copper_top"]);
    req.limit = 5;
    req.cursor = Some("c1.0000000000000005.658dc808fec561bd".to_owned());
    let out = query(&req);
    assert_eq!(out["ok"], true);
    assert_eq!(out["data"]["returned"], 5);
}

const PTH: &str = "kicad-style.zip!/board-PTH.drl";
const NPTH: &str = "kicad-style.zip!/board-NPTH.drl";

fn texts(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_str().expect("string"))
        .collect()
}

fn unavailable(out: &Value) -> Vec<(&str, &str)> {
    out["data"]["x2_unavailable_layers"]
        .as_array()
        .expect("x2_unavailable_layers")
        .iter()
        .map(|u| {
            (
                u["path"].as_str().expect("path"),
                u["reason"].as_str().expect("reason"),
            )
        })
        .collect()
}

#[test]
fn query_net_filter_lists_absent_and_unavailable_layers() {
    let mut req = request(&[kicad()]);
    req.net = strings(&["GND"]);
    req.limit = 1000;
    let out = query(&req);
    let selected = rows(&out);
    assert!(!selected.is_empty());
    for row in selected {
        assert!(texts(&row["attrs"][".N"]).contains(&"GND"), "{row}");
    }
    let absent = texts(&out["data"]["x2_absent_layers"]);
    for path in [
        "kicad-style.zip!/board-F_Mask.gbr",
        "kicad-style.zip!/board-Edge_Cuts.gbr",
    ] {
        assert!(absent.contains(&path), "{absent:?}");
    }
    assert!(!absent.contains(&F_CU), "{absent:?}");
    assert_eq!(
        unavailable(&out),
        [
            (NPTH, "excellon_no_object_attributes"),
            (PTH, "excellon_no_object_attributes"),
        ]
    );
    // 区分大小写
    req.net = strings(&["gnd"]);
    assert_eq!(query(&req)["data"]["total"], 0);
}

#[test]
fn query_component_filter_without_x2_is_explained() {
    let mut req = request(&[kicad()]);
    req.component = strings(&["U1"]);
    let out = query(&req);
    assert_eq!(out["data"]["total"], 0);
    let paths: Vec<&str> = unavailable(&out).into_iter().map(|(p, _)| p).collect();
    assert_eq!(paths, [NPTH, PTH]);
}

#[test]
fn query_aper_function_filter_per_row_source() {
    let mut req = request(&[kicad()]);
    req.limit = 1000;

    // 钻孔行比较 XNC 功能字段：Gerber 行的 .AperFunction 是 ViaPad，不命中
    req.aper_function = strings(&["ViaDrill"]);
    let out = query(&req);
    let selected = rows(&out);
    assert!(!selected.is_empty());
    for row in selected {
        assert_eq!(row["layer"], PTH, "{row}");
        assert_eq!(row["kind"], "hole", "{row}");
        assert_eq!(row["attrs"][".AperFunction"][2], "ViaDrill", "{row}");
    }
    assert_eq!(out["data"]["x2_unavailable_layers"], serde_json::json!([]));
    assert_eq!(out["data"]["x2_absent_layers"], serde_json::json!([]));

    // 钻孔行的镀铜字段同样命中
    req.aper_function = strings(&["NonPlated"]);
    let out = query(&req);
    assert_eq!(out["data"]["total"], 4);
    for row in rows(&out) {
        assert_eq!(row["layer"], NPTH, "{row}");
        assert_eq!(row["attrs"][".AperFunction"][0], "NonPlated", "{row}");
    }

    // Gerber 行比较字段 0
    req.aper_function = strings(&["SMDPad"]);
    let out = query(&req);
    assert!(!rows(&out).is_empty());
    for row in rows(&out) {
        assert_eq!(row["layer"], F_CU, "{row}");
        assert_eq!(row["attrs"][".AperFunction"][0], "SMDPad", "{row}");
    }
}

#[test]
fn query_without_x2_filters_has_empty_lists() {
    let out = query(&request(&[kicad()]));
    assert_eq!(out["data"]["x2_absent_layers"], serde_json::json!([]));
    assert_eq!(out["data"]["x2_unavailable_layers"], serde_json::json!([]));
}

#[test]
fn query_x2_filter_cursor_is_bound_to_filter_values() {
    let mut req = request(&[kicad()]);
    req.net = strings(&["GND"]);
    req.limit = 1;
    let first = query(&req);
    let cursor = first["data"]["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();
    let mut other = req.clone();
    other.net = strings(&["SIG1"]);
    other.cursor = Some(cursor.clone());
    let err = query_err(&other);
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(err.message, "cursor does not match this query");
    // 同一过滤续读
    let (collected, _) = all_pages(&req, 1);
    let mut full = req.clone();
    full.limit = 1000;
    assert_eq!(&collected, rows(&query(&full)));
}

#[test]
fn query_x2_filter_matches_raw_value_and_outputs_redacted() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("pii.gbr");
    fs::write(
        &path,
        "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.5*%\n\
         %TO.N,/home/x*%\nD10*\nX0Y0D03*\n%TD*%\nX1000000Y0D03*\nM02*\n",
    )
    .expect("write test file");
    let mut req = request(&[path]);
    req.net = strings(&["/home/x"]);
    let out = query(&req);
    assert_eq!(out["data"]["total"], 1, "{out}");
    assert_eq!(
        rows(&out)[0]["attrs"][".N"],
        serde_json::json!(["<redacted>"])
    );
    let redacted = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "layer_pii_redacted")
        .count();
    assert_eq!(redacted, 1, "{out}");
    // 脱敏后的值不参与匹配
    req.net = strings(&["<redacted>"]);
    assert_eq!(query(&req)["data"]["total"], 0);
}

#[test]
fn query_x2_filters_deterministic() {
    let mut req = request(&[kicad()]);
    req.net = strings(&["GND", "SIG1"]);
    req.aper_function = strings(&["SMDPad", "ViaDrill"]);
    assert_eq!(query_text(&req), query_text(&req));
}
