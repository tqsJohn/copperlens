//! diff 的 CLI 与 MCP 对拍、同输入双跑逐字节一致、ECO 包对（handwritten/diff-eco）的端到端断言，
//! 以及 query↔diff 不变式。所有者：TASK-013
//!
//! - 对拍：同一请求分别经 `copperlens diff … --json` 与 `copperlens mcp` 的 pcb_diff 执行，CLI
//!   stdout 去掉末尾换行后与 MCP content[0].text 逐字节相同，CLI 退出码非 0 ⇔ isError；
//! - 不变式（UD-11 / DD-02）：对每个 layer_rows 项 L（去掉侧前缀得到 path p、侧 s），在 s 侧输入
//!   上逐页 query `--layer p` 取全部行：query total == L.total == L.unchanged + L.blocked + 记录中
//!   layer == L.path 的 Ref 数；每个 Ref 的 (shape, object, instance, span.byte_start) 都能在该层
//!   query 行中找到；Excellon 层 hits 与 slots 各自从 0 编号、先 hits 后 slots；diff
//!   skipped_layers 按侧去前缀后 == 该侧 query 的 skipped_layers；
//! - UD-05a 交叉核对：两侧 query 行 kind 都 ∈ {draw, arc, region} 的 modified 记录为几何层级、
//!   只含属性面，且每个确定的属性变化与两侧 query 行的 attrs / inner_attrs 相同（.N 按去重排序后的
//!   集合比较）——diff 属性面与 query 行投影同源（x2::effective_attrs）。

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

fn fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
        .to_str()
        .expect("fixture path is UTF-8")
        .to_owned()
}

fn eco(rev: &str) -> String {
    fixture(&format!("handwritten/diff-eco/{rev}"))
}

fn envelope(text: &str) -> Value {
    serde_json::from_str(text).expect("envelope is JSON")
}

/// 对拍一个用例（cli 不含 `--json`），返回 CLI 的 JSON 文本（不含末尾换行）。
fn assert_parity(cli: &[&str], tool: &str, arguments: Value) -> String {
    let mut args = cli.to_vec();
    args.push("--json");
    let (stdout, code) = run_cli(&args);
    let label = cli.join(" ");
    let cli_text = stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("{label}: stdout ends with a newline: {stdout:?}"));
    let (mcp_text, is_error) = run_mcp_tool(tool, arguments);
    assert_eq!(cli_text, mcp_text, "{label}: CLI --json != MCP TextContent");
    assert_eq!(code != 0, is_error, "{label}: exit code {code} vs isError");
    cli_text.to_owned()
}

/// 一组 diff 参数：old / new 输入、可选 align 与 limit。
struct DiffArgs {
    old: String,
    new: String,
    align: Option<&'static str>,
    limit: Option<u32>,
}

impl DiffArgs {
    fn new(old: String, new: String) -> DiffArgs {
        DiffArgs {
            old,
            new,
            align: None,
            limit: None,
        }
    }

    fn cli(&self, cursor: Option<&str>) -> Vec<String> {
        let mut cli = vec![
            "diff".to_owned(),
            "--old".to_owned(),
            self.old.clone(),
            "--new".to_owned(),
            self.new.clone(),
        ];
        if let Some(align) = self.align {
            cli.extend(["--align".to_owned(), align.to_owned()]);
        }
        if let Some(limit) = self.limit {
            cli.extend(["--limit".to_owned(), limit.to_string()]);
        }
        if let Some(cursor) = cursor {
            cli.extend(["--cursor".to_owned(), cursor.to_owned()]);
        }
        cli
    }

    fn mcp(&self, cursor: Option<&str>) -> Value {
        let mut arguments = json!({"old": [self.old], "new": [self.new]});
        if let Some(align) = self.align {
            arguments["align"] = json!(align);
        }
        if let Some(limit) = self.limit {
            arguments["limit"] = json!(limit);
        }
        if let Some(cursor) = cursor {
            arguments["cursor"] = json!(cursor);
        }
        arguments
    }

    /// 经对拍跑一次（可带游标），返回 CLI 的 JSON 文本。
    fn parity(&self, cursor: Option<&str>) -> String {
        let cli = self.cli(cursor);
        let cli: Vec<&str> = cli.iter().map(String::as_str).collect();
        assert_parity(&cli, "pcb_diff", self.mcp(cursor))
    }

    /// 经对拍翻页至末页，返回首页信封与全部记录。
    fn all_records(&self) -> (Value, Vec<Value>) {
        let first = envelope(&self.parity(None));
        let mut records = first["data"]["records"]
            .as_array()
            .expect("records")
            .clone();
        let mut cursor = first["data"]["next_cursor"].as_str().map(str::to_owned);
        while let Some(c) = cursor {
            let page = envelope(&self.parity(Some(&c)));
            records.extend(page["data"]["records"].as_array().expect("records").clone());
            cursor = page["data"]["next_cursor"].as_str().map(str::to_owned);
        }
        (first, records)
    }
}

/// 7 组 golden 参数（与 tests/golden/cases 的 diff-eco-* / diff-kicad-* / diff-neg-headless-drill
/// 相同）。
fn golden_cases() -> Vec<(&'static str, DiffArgs)> {
    let kicad_zip = fixture("generated/packages/kicad-style.zip");
    let kicad_dir = fixture("generated/packages/kicad-style");
    let headless = fixture("handwritten/negative/excellon-headless.drl");
    vec![
        ("diff-eco-ab", DiffArgs::new(eco("rev-a"), eco("rev-b"))),
        (
            "diff-eco-page",
            DiffArgs {
                limit: Some(3),
                ..DiffArgs::new(eco("rev-a"), eco("rev-b"))
            },
        ),
        ("diff-eco-shift", DiffArgs::new(eco("rev-a"), eco("shift"))),
        (
            "diff-eco-shift-align",
            DiffArgs {
                align: Some("1000000,2000000"),
                ..DiffArgs::new(eco("rev-a"), eco("shift"))
            },
        ),
        (
            "diff-kicad-self",
            DiffArgs::new(kicad_zip.clone(), kicad_zip.clone()),
        ),
        ("diff-kicad-zip-vs-dir", DiffArgs::new(kicad_zip, kicad_dir)),
        (
            "diff-neg-headless-drill",
            DiffArgs::new(headless.clone(), headless),
        ),
    ]
}

#[test]
fn diff_cli_json_equals_mcp_text_and_is_deterministic() {
    for (name, args) in golden_cases() {
        let text = args.parity(None);
        let out = envelope(&text);
        assert!(out["status"].is_string(), "{name}: {text}");
        let cli = args.cli(None);
        let mut cli: Vec<&str> = cli.iter().map(String::as_str).collect();
        cli.push("--json");
        let (first, a) = run_cli(&cli);
        let (second, b) = run_cli(&cli);
        assert_eq!((a, &first), (b, &second), "{name}: two CLI runs differ");
        assert_eq!(first.strip_suffix('\n'), Some(text.as_str()), "{name}");
    }
}

/// 记录所在层（old_ref 优先）。
fn record_layer(record: &Value) -> &str {
    record["old_ref"]["layer"]
        .as_str()
        .or_else(|| record["new_ref"]["layer"].as_str())
        .unwrap_or("")
}

fn layer_pair<'a>(out: &'a Value, new: &str) -> &'a Value {
    out["data"]["layer_pairs"]
        .as_array()
        .expect("layer_pairs")
        .iter()
        .find(|p| p["new"] == new)
        .unwrap_or_else(|| panic!("layer pair with new {new}: {out}"))
}

fn net_change(old: &str, new: &str) -> Value {
    json!([{"name": ".N", "old": [old], "new": [new], "uncertain": false}])
}

#[test]
fn eco_ab_records_match_the_change_list() {
    let args = DiffArgs::new(eco("rev-a"), eco("rev-b"));
    let (out, records) = args.all_records();

    // 顶层铜：R1.1 改网络、U1.1 移动、R2 改号 R5（removed + added）；D10 / D11 互换只计 aperture_code_only
    let mut f_cu: Vec<Value> = records
        .iter()
        .filter(|r| record_layer(r).ends_with("board-F_Cu.gbr"))
        .map(|r| {
            json!([
                r["kind"],
                r["tier"],
                r["key"]["refdes"].as_str().unwrap_or("-"),
                r["key"]["pin"].as_str().unwrap_or("-")
            ])
        })
        .collect();
    f_cu.sort_by_key(Value::to_string);
    assert_eq!(
        Value::Array(f_cu),
        json!([
            ["added", "x2", "R5", "1"],
            ["added", "x2", "R5", "2"],
            ["modified", "x2", "R1", "1"],
            ["modified", "x2", "U1", "1"],
            ["removed", "x2", "R2", "1"],
            ["removed", "x2", "R2", "2"]
        ])
    );
    let pair = layer_pair(&out, "new:rev-b/board-F_Cu.gbr");
    assert_eq!(
        json!([
            pair["tier"],
            pair["unchanged"],
            pair["aperture_code_only"],
            pair["attribution"],
            pair["xor"]["uncertain"]
        ]),
        json!(["x2", 2, 2, "attributed", false]),
        "{pair}"
    );
    assert!(
        pair["xor"]["area_mm2"]["lower"].as_f64().expect("lower") > 0.0,
        "{pair}"
    );

    // 底层铜：网络 A 改名 B（几何、D 码、对象顺序不变）：焊盘为 X2 层级 modified，走线与 region
    // 为几何层级、只含属性面的 modified（UD-05a）；层 XOR 精确为 0 → representation_only
    let pair = layer_pair(&out, "new:rev-b/board-B_Cu.gbr");
    assert_eq!(
        json!([
            pair["tier"],
            pair["xor"]["method"],
            pair["attribution"],
            pair["unchanged"]
        ]),
        json!(["x2", "identical_items", "representation_only", 0]),
        "{pair}"
    );
    let mut b_cu: Vec<Value> = records
        .iter()
        .filter(|r| record_layer(r).ends_with("board-B_Cu.gbr"))
        .map(|r| {
            let c = &r["changes"];
            let geometric = ["geometry", "aperture", "transform", "polarity"]
                .iter()
                .filter(|f| !c[**f].is_null())
                .count();
            json!([
                r["kind"],
                r["tier"],
                r["old_ref"]["shape"],
                r["new_ref"]["shape"],
                geometric,
                c["attributes"],
                c["inner_attributes"]
            ])
        })
        .collect();
    b_cu.sort_by_key(Value::to_string);
    let n = net_change("A", "B");
    assert_eq!(
        Value::Array(b_cu),
        json!([
            ["modified", "geometry", "region", "region", 0, n, []],
            ["modified", "geometry", "stroke", "stroke", 0, n, []],
            ["modified", "x2", "circle", "circle", 0, n, []]
        ])
    );

    // 钻孔：(12,10) 孔径 0.4 → 0.5 为 resized；U1 孔移动为 removed + added；tool 重排与 PTH / NPTH
    // 合并不产生记录，只体现为层级变化
    let pools: Vec<Value> = records
        .iter()
        .filter(|r| !r["pool"].is_null())
        .map(|r| json!([r["kind"], r["pool"], r["changes"]["diameter_nm"]]))
        .collect();
    assert_eq!(
        Value::Array(pools),
        json!([
            ["resized", "plated", {"old": 400000, "new": 500000}],
            ["removed", "plated", null],
            ["added", "plated", null]
        ])
    );
    let mut drills: Vec<Value> = out["data"]["layer_pairs"]
        .as_array()
        .expect("layer_pairs")
        .iter()
        .filter_map(|p| {
            let path = p["old"].as_str().or_else(|| p["new"].as_str())?;
            path.ends_with("drl").then(|| json!([p["status"], path]))
        })
        .collect();
    drills.sort_by_key(Value::to_string);
    assert_eq!(
        Value::Array(drills),
        json!([
            ["added", "new:rev-b/board.drl"],
            ["removed", "old:rev-a/board-NPTH.drl"],
            ["removed", "old:rev-a/board-PTH.drl"]
        ])
    );

    // 分页：--limit 3 截断并给出 diff 指纹游标
    let page = envelope(
        &DiffArgs {
            limit: Some(3),
            ..DiffArgs::new(eco("rev-a"), eco("rev-b"))
        }
        .parity(None),
    );
    let data = &page["data"];
    assert_eq!(data["returned"], 3);
    assert_eq!(data["truncated"], true);
    let cursor = data["next_cursor"].as_str().expect("next_cursor");
    let (head, rest) = cursor.split_at(3);
    assert_eq!(head, "c1.", "{cursor}");
    let parts: Vec<&str> = rest.split('.').collect();
    assert!(
        parts.len() == 2
            && parts.iter().all(|p| p.len() == 16
                && p.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())),
        "{cursor}"
    );
}

#[test]
fn eco_shift_suggests_align_and_align_cancels_it() {
    // 不对齐：提示 --align，不自动应用
    let out = envelope(&DiffArgs::new(eco("rev-a"), eco("shift")).parity(None));
    let offsets: Vec<Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "diff_origin_offset_suspected")
        .map(|d| json!([d["chosen"], d["candidates"][0]["interpretation"]["align"]]))
        .collect();
    assert_eq!(Value::Array(offsets), json!([[null, "1000000,2000000"]]));

    // 加 --align 后零记录，铜层对 XOR 都是 identical_items，不再提示偏移
    let out = envelope(
        &DiffArgs {
            align: Some("1000000,2000000"),
            ..DiffArgs::new(eco("rev-a"), eco("shift"))
        }
        .parity(None),
    );
    let methods: BTreeSet<&str> = out["data"]["layer_pairs"]
        .as_array()
        .expect("layer_pairs")
        .iter()
        .filter_map(|p| p["xor"]["method"].as_str())
        .collect();
    let offsets = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "diff_origin_offset_suspected")
        .count();
    assert_eq!(
        (&out["data"]["total"], methods, offsets),
        (&json!(0), BTreeSet::from(["identical_items"]), 0),
        "{out}"
    );
}

/// 经对拍跑 `query <input> --layer <path> --limit 1000`，翻页至末页，返回 total 与全部行。
fn query_layer_rows(input: &str, path: &str) -> (u64, Vec<Value>) {
    let mut rows = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut cli = vec!["query", input, "--layer", path, "--limit", "1000"];
        let mut arguments = json!({"inputs": [input], "layer": [path], "limit": 1000});
        if let Some(c) = &cursor {
            cli.extend(["--cursor", c.as_str()]);
            arguments["cursor"] = json!(c);
        }
        let out = envelope(&assert_parity(&cli, "pcb_query", arguments));
        let data = &out["data"];
        rows.extend(data["rows"].as_array().expect("rows").iter().cloned());
        let total = data["total"].as_u64().expect("total");
        match data["next_cursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => return (total, rows),
        }
    }
}

/// query 的 skipped_layers path 集合（不带过滤，limit 1）。
fn query_skipped(input: &str) -> BTreeSet<String> {
    let out = envelope(&assert_parity(
        &["query", input, "--limit", "1"],
        "pcb_query",
        json!({"inputs": [input], "limit": 1}),
    ));
    paths(&out["data"]["skipped_layers"])
}

fn paths(layers: &Value) -> BTreeSet<String> {
    layers
        .as_array()
        .expect("skipped_layers")
        .iter()
        .map(|l| l["path"].as_str().expect("path").to_owned())
        .collect()
}

/// 去掉 `old:` / `new:` 侧前缀，返回 (侧, path)。
fn unprefix(path: &str) -> (&str, &str) {
    path.split_once(':')
        .filter(|(side, _)| matches!(*side, "old" | "new"))
        .unwrap_or_else(|| panic!("path without side prefix: {path}"))
}

/// 记录中引用的全部 Ref（old_ref / new_ref / old_refs / new_refs）。
fn refs(record: &Value) -> Vec<&Value> {
    let mut out: Vec<&Value> = ["old_ref", "new_ref"]
        .iter()
        .map(|k| &record[*k])
        .filter(|r| r.is_object())
        .collect();
    for k in ["old_refs", "new_refs"] {
        out.extend(record[k].as_array().expect("refs array"));
    }
    out
}

/// 行身份 (shape, object, instance, span.byte_start, span.path 去前缀)。
type RowId = (String, u64, u64, u64, String);

fn row_id(row: &Value, unprefixed: bool) -> RowId {
    let span_path = row["span"]["path"].as_str().expect("span.path");
    let span_path = if unprefixed {
        span_path
    } else {
        unprefix(span_path).1
    };
    (
        row["shape"].as_str().expect("shape").to_owned(),
        row["object"].as_u64().expect("object"),
        row["instance"].as_u64().expect("instance"),
        row["span"]["byte_start"].as_u64().expect("byte_start"),
        span_path.to_owned(),
    )
}

/// 行 attrs / inner_attrs 中名为 name 的值（缺失为 null），按 [`normalized`] 规范化。
fn attr_value(map: &Value, name: &str) -> Value {
    normalized(name, map.get(name).cloned().unwrap_or(Value::Null))
}

/// .N 按去重排序后的集合比较，其余原样比较。
fn normalized(name: &str, value: Value) -> Value {
    if name != ".N" {
        return value;
    }
    match value {
        Value::Array(items) => {
            let set: BTreeSet<String> = items
                .iter()
                .map(|v| v.as_str().expect(".N field").to_owned())
                .collect();
            json!(set)
        }
        other => other,
    }
}

/// 一个 diff 的 query↔diff 不变式与 UD-05a 交叉核对；返回 (核对过的层数, UD-05a 核对过的记录数)。
fn check_invariant(name: &str, args: &DiffArgs) -> (usize, usize) {
    let (out, records) = args.all_records();
    let data = &out["data"];
    let inputs = BTreeMap::from([("old", args.old.as_str()), ("new", args.new.as_str())]);

    // 每层的 query 行：L.path → (行身份 → 行)
    let mut rows_by_layer: BTreeMap<String, BTreeMap<RowId, Value>> = BTreeMap::new();
    let mut ref_counts: BTreeMap<&str, u64> = BTreeMap::new();
    for record in &records {
        for r in refs(record) {
            *ref_counts
                .entry(r["layer"].as_str().expect("ref layer"))
                .or_default() += 1;
        }
    }
    let layer_rows = data["layer_rows"].as_array().expect("layer_rows");
    for l in layer_rows {
        let path = l["path"].as_str().expect("path");
        let (side, p) = unprefix(path);
        let (total, rows) = query_layer_rows(inputs[side], p);
        let counted = ["unchanged", "blocked"]
            .iter()
            .map(|k| l[*k].as_u64().expect("count"))
            .sum::<u64>()
            + ref_counts.get(path).copied().unwrap_or(0);
        assert_eq!(
            total,
            rows.len() as u64,
            "{name} {path}: query total vs rows"
        );
        assert_eq!(
            (total, l["total"].as_u64().expect("total"), counted),
            (total, total, total),
            "{name} {path}: query total / L.total / unchanged + blocked + refs"
        );
        if p.ends_with(".drl") {
            let kinds: Vec<&str> = rows
                .iter()
                .map(|r| r["shape"].as_str().expect("shape"))
                .collect();
            let holes = kinds.iter().take_while(|k| **k == "hole").count();
            assert!(
                kinds[holes..].iter().all(|k| *k == "slot"),
                "{name} {path}: hits before slots: {kinds:?}"
            );
            for part in [&rows[..holes], &rows[holes..]] {
                let objects: Vec<u64> = part
                    .iter()
                    .map(|r| r["object"].as_u64().expect("object"))
                    .collect();
                let expected: Vec<u64> = (0..).take(objects.len()).collect();
                assert_eq!(
                    objects, expected,
                    "{name} {path}: hits / slots numbered from 0"
                );
            }
        }
        let by_id = rows.into_iter().map(|r| (row_id(&r, true), r)).collect();
        rows_by_layer.insert(path.to_owned(), by_id);
    }

    // 每个 Ref 都是该层的一行
    let row_of = |r: &Value| -> &Value {
        let layer = r["layer"].as_str().expect("ref layer");
        rows_by_layer
            .get(layer)
            .and_then(|rows| rows.get(&row_id(r, false)))
            .unwrap_or_else(|| panic!("{name}: ref {r} is not a query row of {layer}"))
    };
    for record in &records {
        for r in refs(record) {
            row_of(r);
        }
    }

    // skipped_layers 按侧对拍
    let skipped = paths(&data["skipped_layers"]);
    for (side, input) in &inputs {
        let diff_side: BTreeSet<String> = skipped
            .iter()
            .filter_map(|p| {
                let (s, rest) = unprefix(p);
                (s == *side).then(|| rest.to_owned())
            })
            .collect();
        assert_eq!(
            diff_side,
            query_skipped(input),
            "{name}: {side} skipped_layers"
        );
    }

    // UD-05a：走线 / 圆弧 / region 的 modified 只含属性面，且与 query 行投影同源
    let mut track_like_checked = 0;
    let track_like = |row: &Value| matches!(row["kind"].as_str(), Some("draw" | "arc" | "region"));
    for record in records.iter().filter(|r| r["kind"] == "modified") {
        let (Some(old), Some(new)) = (
            record["old_ref"]
                .is_object()
                .then(|| row_of(&record["old_ref"])),
            record["new_ref"]
                .is_object()
                .then(|| row_of(&record["new_ref"])),
        ) else {
            continue;
        };
        if !(track_like(old) && track_like(new)) {
            continue;
        }
        track_like_checked += 1;
        let c = &record["changes"];
        assert_eq!(record["tier"], "geometry", "{name}: {record}");
        for field in ["geometry", "aperture", "transform", "polarity"] {
            assert!(c[field].is_null(), "{name}: {field} in {record}");
        }
        let empty = |k: &str| c[k].as_array().expect(k).is_empty();
        assert!(
            !(empty("attributes") && empty("inner_attributes")),
            "{name}: {record}"
        );
        for (list, field) in [("attributes", "attrs"), ("inner_attributes", "inner_attrs")] {
            for change in c[list].as_array().expect(list) {
                if change["uncertain"] != false {
                    continue;
                }
                let attr = change["name"].as_str().expect("name");
                assert_eq!(
                    (attr_value(&old[field], attr), attr_value(&new[field], attr)),
                    (
                        normalized(attr, change["old"].clone()),
                        normalized(attr, change["new"].clone())
                    ),
                    "{name}: {list} {attr} vs query rows {old} / {new}"
                );
            }
        }
    }
    (layer_rows.len(), track_like_checked)
}

#[test]
fn query_rows_equal_diff_refs_unchanged_and_blocked() {
    let kicad_zip = fixture("generated/packages/kicad-style.zip");
    let kicad_dir = fixture("generated/packages/kicad-style");
    let eagle = fixture("generated/packages/eagle-style.zip");
    let cases = [
        ("eco-ab", DiffArgs::new(eco("rev-a"), eco("rev-b"))),
        ("eco-shift", DiffArgs::new(eco("rev-a"), eco("shift"))),
        (
            "eco-shift-align",
            DiffArgs {
                align: Some("1000000,2000000"),
                ..DiffArgs::new(eco("rev-a"), eco("shift"))
            },
        ),
        ("eco-ba", DiffArgs::new(eco("rev-b"), eco("rev-a"))),
        (
            "kicad-self",
            DiffArgs::new(kicad_zip.clone(), kicad_zip.clone()),
        ),
        ("kicad-zip-vs-dir", DiffArgs::new(kicad_zip, kicad_dir)),
        // 一侧镀铜已知（rev-a 的 PTH / NPTH）、另一侧镀铜未知（eagle 的 board.drd），双向
        // （review-locked-6、DD-COR1/3）
        ("eco-a-eagle", DiffArgs::new(eco("rev-a"), eagle.clone())),
        ("eagle-eco-a", DiffArgs::new(eagle, eco("rev-a"))),
    ];
    for (name, args) in &cases {
        let (layers, track_like) = check_invariant(name, args);
        assert!(layers > 0, "{name}: no layer_rows");
        // rev-a ↔ eagle 只断言守恒与 Ref 身份，不断言 track_like 计数（后续尺寸容差可能改变几何匹配）
        if matches!(*name, "eco-a-eagle" | "eagle-eco-a") {
            continue;
        }
        // ECO 包对 rev-a ↔ rev-b：底层铜的走线与 region 只改 net 名（UD-05a）
        let expected = if matches!(*name, "eco-ab" | "eco-ba") {
            2
        } else {
            0
        };
        assert_eq!(track_like, expected, "{name}: UD-05a records cross-checked");
    }
}
