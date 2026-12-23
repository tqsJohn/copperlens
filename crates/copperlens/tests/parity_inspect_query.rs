//! inspect / query 的 CLI 与 MCP 对拍。所有者：TASK-014
//!
//! 同一请求分别经 `copperlens <verb> … --json` 与 `copperlens mcp` 的 pcb_inspect / pcb_query 执行：
//! CLI stdout 去掉末尾换行后与 MCP content[0].text 逐字节相同，CLI 退出码非 0 ⇔ isError。

mod support;

use std::collections::BTreeSet;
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

/// 对拍一个用例，返回 CLI 的 JSON 文本（不含末尾换行）。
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

fn envelope(text: &str) -> Value {
    serde_json::from_str(text).expect("envelope is JSON")
}

#[test]
fn inspect_cli_json_equals_mcp_text() {
    let kicad = fixture("generated/packages/kicad-style.zip");
    let altium = fixture("generated/packages/altium-style");
    let headless = fixture("handwritten/negative/excellon-headless.drl");

    let text = assert_parity(
        &["inspect", &kicad],
        "pcb_inspect",
        json!({"inputs": [kicad]}),
    );
    assert_eq!(envelope(&text)["status"], "ok");

    assert_parity(
        &["inspect", &altium],
        "pcb_inspect",
        json!({"inputs": [altium]}),
    );

    let text = assert_parity(
        &["inspect", &headless],
        "pcb_inspect",
        json!({"inputs": [headless]}),
    );
    assert_eq!(envelope(&text)["status"], "blocked");

    let text = assert_parity(
        &[
            "inspect",
            &headless,
            "--excellon-format",
            "excellon-headless.drl=inch,tz,2:4",
        ],
        "pcb_inspect",
        json!({"inputs": [headless], "excellon_format": ["excellon-headless.drl=inch,tz,2:4"]}),
    );
    // 钻孔格式的阻断已消除；只有钻孔文件，剩下的唯一阻断来自没有铜层
    let out = envelope(&text);
    let blocking: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["affected_outputs"] != json!([]))
        .map(|d| &d["code"])
        .collect();
    assert_eq!(blocking, ["layer_copper_missing"], "{out}");

    // 覆盖参数指向不存在的 path：两侧都是 invalid_args
    let text = assert_parity(
        &["inspect", &headless, "--excellon-format", "nope.drl=inch"],
        "pcb_inspect",
        json!({"inputs": [headless], "excellon_format": ["nope.drl=inch"]}),
    );
    assert_eq!(envelope(&text)["error_code"], "invalid_args");
}

#[test]
fn query_cli_json_equals_mcp_text() {
    let kicad = fixture("generated/packages/kicad-style.zip");
    let altium = fixture("generated/packages/altium-style");

    let first = assert_parity(
        &["query", &kicad, "--role", "copper_top", "--limit", "5"],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_top"], "limit": 5}),
    );
    let cursor = envelope(&first)["data"]["next_cursor"]
        .as_str()
        .expect("the first page of copper_top has a next cursor")
        .to_owned();

    assert_parity(
        &["query", &kicad, "--tool", "T01", "--limit", "5"],
        "pcb_query",
        json!({"inputs": [kicad], "tool": ["T01"], "limit": 5}),
    );
    assert_parity(
        &["query", &altium, "--bbox", "0,0,10000000,10000000"],
        "pcb_query",
        json!({"inputs": [altium], "bbox": "0,0,10000000,10000000"}),
    );

    let second = assert_parity(
        &[
            "query",
            &kicad,
            "--role",
            "copper_top",
            "--limit",
            "5",
            "--cursor",
            &cursor,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_top"], "limit": 5, "cursor": cursor}),
    );
    assert_eq!(envelope(&second)["ok"], true);

    // 游标与查询不符：两侧都是 invalid_args
    let mismatch = assert_parity(
        &[
            "query",
            &kicad,
            "--role",
            "copper_bottom",
            "--cursor",
            &cursor,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_bottom"], "cursor": cursor}),
    );
    assert_eq!(envelope(&mismatch)["error_code"], "invalid_args");
}

#[test]
fn query_x2_filters_cli_mcp() {
    let kicad = fixture("generated/packages/kicad-style.zip");
    let text = assert_parity(
        &["query", &kicad, "--net", "GND"],
        "pcb_query",
        json!({"inputs": [kicad], "net": ["GND"]}),
    );
    let out = envelope(&text);
    let data = &out["data"];
    assert!(data["total"].as_u64().expect("total") >= 1, "{text}");
    for row in data["rows"].as_array().expect("rows") {
        let nets = row["attrs"][".N"].as_array().expect(".N");
        assert!(nets.contains(&json!("GND")), "{row}");
    }
    let unavailable = data["x2_unavailable_layers"]
        .as_array()
        .expect("x2_unavailable_layers");
    assert!(
        unavailable.contains(&json!({
            "path": "kicad-style.zip!/board-PTH.drl",
            "reason": "excellon_no_object_attributes"
        })),
        "{text}"
    );

    assert_parity(
        &["query", &kicad, "--pin", "U1:1"],
        "pcb_query",
        json!({"inputs": [kicad], "pin": ["U1:1"]}),
    );
    assert_parity(
        &["query", &kicad, "--component", "U1"],
        "pcb_query",
        json!({"inputs": [kicad], "component": ["U1"]}),
    );
    assert_parity(
        &["query", &kicad, "--aper-function", "ViaDrill"],
        "pcb_query",
        json!({"inputs": [kicad], "aper_function": ["ViaDrill"]}),
    );

    // 带 X2 过滤的分页与续页
    let first = assert_parity(
        &["query", &kicad, "--net", "GND", "--limit", "2"],
        "pcb_query",
        json!({"inputs": [kicad], "net": ["GND"], "limit": 2}),
    );
    let cursor = envelope(&first)["data"]["next_cursor"]
        .as_str()
        .expect("GND spans more than one page of 2")
        .to_owned();
    let second = assert_parity(
        &[
            "query", &kicad, "--net", "GND", "--limit", "2", "--cursor", &cursor,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "net": ["GND"], "limit": 2, "cursor": cursor}),
    );
    assert_eq!(envelope(&second)["ok"], true);

    // 改动前发出的游标（基线 golden query-kicad-style-copper-top）仍有效
    let old = "c1.0000000000000005.658dc808fec561bd";
    let text = assert_parity(
        &[
            "query",
            &kicad,
            "--role",
            "copper_top",
            "--limit",
            "5",
            "--cursor",
            old,
        ],
        "pcb_query",
        json!({"inputs": [kicad], "role": ["copper_top"], "limit": 5, "cursor": old}),
    );
    assert_eq!(envelope(&text)["data"]["returned"], 5);
}

/// 经对拍跑 `query <input> --layer <path> [extra…] --limit 1000`，翻页至末页，返回 total 与全部行。
fn query_layer_rows(input: &str, path: &str, extra: (&str, &str)) -> (u64, Vec<Value>) {
    let (flag, value) = extra;
    let key = flag.trim_start_matches("--").replace('-', "_");
    let mut rows = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut cli = vec!["query", input, "--layer", path, "--limit", "1000"];
        let mut arguments = json!({"inputs": [input], "layer": [path], "limit": 1000});
        if !flag.is_empty() {
            cli.extend([flag, value]);
            arguments[key.as_str()] = json!([value]);
        }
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

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .map(|v| v.as_str().expect("text").to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// 行 attrs 的去重实体：网络（.N 全部字段）、元件（.C / .P 字段 0）、焊盘（.P 的 (位号, 焊盘号)）。
type Entities = (
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<(String, String)>,
);

fn entities(rows: &[Value]) -> Entities {
    let (mut nets, mut components, mut pads) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for row in rows {
        let attrs = &row["attrs"];
        nets.extend(texts(&attrs[".N"]));
        for name in [".C", ".P"] {
            components.extend(texts(&attrs[name]).into_iter().take(1));
        }
        let p = texts(&attrs[".P"]);
        if let Some(refdes) = p.first() {
            pads.insert((refdes.clone(), p.get(1).cloned().unwrap_or_default()));
        }
    }
    (nets, components, pads)
}

#[test]
fn inspect_x2_counts_equal_query_totals() {
    let pads_nets = fixture("handwritten/x2-snapshot/pads-nets.gbr");
    let component_top = fixture("handwritten/x2-snapshot/component-top.gbr");
    let kicad = fixture("generated/packages/kicad-style.zip");

    let mut checked_pads = 0;
    for input in [&pads_nets, &component_top, &kicad] {
        let out = envelope(&assert_parity(
            &["inspect", input],
            "pcb_inspect",
            json!({"inputs": [input]}),
        ));
        let layers = out["data"]["layers"].as_array().expect("layers");
        if input == &pads_nets {
            assert_eq!(
                layers[0]["x2"],
                json!({"component_layer": null, "nets": 4, "components": 2, "pads": 3}),
                "{out}"
            );
        }
        if input == &component_top {
            assert_eq!(layers[0]["role"], "other", "{out}");
            assert_eq!(
                layers[0]["x2"]["component_layer"],
                json!({"index": 1, "side": "top"}),
                "{out}"
            );
        }
        for layer in layers {
            let path = layer["path"].as_str().expect("path");
            if layer["format"] != "gerber" {
                assert_eq!(layer["x2"], Value::Null, "{path}: non-Gerber x2 is null");
                continue;
            }
            let x2 = &layer["x2"];
            assert!(
                x2.is_object(),
                "{path}: Gerber layer with known items has x2: {layer}"
            );
            let (_, rows) = query_layer_rows(input, path, ("", ""));
            let (nets, components, pads) = entities(&rows);
            assert_eq!(x2["nets"], nets.len(), "{path}: nets {nets:?}");
            assert_eq!(x2["components"], components.len(), "{path}: {components:?}");
            assert_eq!(x2["pads"], pads.len(), "{path}: pads {pads:?}");

            for net in &nets {
                let (total, _) = query_layer_rows(input, path, ("--net", net));
                assert!(total >= 1, "{path}: --net {net:?} total {total}");
            }
            for component in &components {
                let (total, _) = query_layer_rows(input, path, ("--component", component));
                assert!(total >= 1, "{path}: --component {component} total {total}");
            }
            let mut pad_total = 0;
            for (refdes, pin) in &pads {
                let key = format!("{refdes}:{pin}");
                let (total, _) = query_layer_rows(input, path, ("--pin", &key));
                assert!(total >= 1, "{path}: --pin {key} total {total}");
                pad_total += total;
            }
            let with_p = rows.iter().filter(|r| r["attrs"][".P"].is_array()).count();
            assert_eq!(
                pad_total, with_p as u64,
                "{path}: pad totals vs rows with .P"
            );
            if input == &pads_nets {
                checked_pads = pad_total;
            }
        }
    }
    assert_eq!(checked_pads, 4, "pads-nets: rows with .P");
}
