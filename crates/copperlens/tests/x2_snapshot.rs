//! X2 属性快照时机与组合规则在 query 输出层的断言（FD-03 (1)–(8)、FD-02、UD-14）。所有者：S3 TASK-004
//!
//! 样例在 fixtures/handwritten/x2-snapshot/（手写、MIT）。每个用例经 `copperlens query … --json` 与
//! `copperlens mcp` 的 pcb_query 对拍（CLI stdout 去掉末尾换行后与 MCP content[0].text 逐字节相同，
//! CLI 退出码非 0 ⇔ isError），再按 UD-13 / FD-01 / FD-03 断言行属性与过滤结果。

mod support;

use std::path::PathBuf;

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/handwritten/x2-snapshot")
        .join(name)
        .to_str()
        .expect("fixture path is UTF-8")
        .to_owned()
}

/// 对拍一个 query 用例，返回解析后的信封。
fn query(cli: &[&str], arguments: Value) -> Value {
    let mut args = vec!["query"];
    args.extend_from_slice(cli);
    args.push("--json");
    let (stdout, code) = run_cli(&args);
    let label = args.join(" ");
    let cli_text = stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("{label}: stdout ends with a newline: {stdout:?}"));
    let (mcp_text, is_error) = run_mcp_tool("pcb_query", arguments);
    assert_eq!(cli_text, mcp_text, "{label}: CLI --json != MCP TextContent");
    assert_eq!(code != 0, is_error, "{label}: exit code {code} vs isError");
    let envelope: Value = serde_json::from_str(cli_text).expect("envelope is JSON");
    assert_eq!(envelope["status"], "ok", "{label}: {cli_text}");
    envelope
}

fn rows(envelope: &Value) -> &Vec<Value> {
    envelope["data"]["rows"].as_array().expect("data.rows")
}

fn total(envelope: &Value) -> u64 {
    envelope["data"]["total"].as_u64().expect("data.total")
}

fn codes(envelope: &Value) -> Vec<&str> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("diagnostic code"))
        .collect()
}

fn count(codes: &[&str], code: &str) -> usize {
    codes.iter().filter(|c| **c == code).count()
}

/// FD-03 (1)：TA 在 AD 时快照，之后修改 TA 不回溯到已定义的 aperture。
#[test]
fn ta_is_snapshotted_at_aperture_definition() {
    let path = fixture("ta-snapshot.gbr");
    let env = query(&[&path], json!({"inputs": [path]}));
    let rows = rows(&env);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["aperture"], "D10");
    assert_eq!(
        rows[0]["attrs"][".AperFunction"],
        json!(["SMDPad", "CuDef"])
    );
    assert_eq!(rows[1]["aperture"], "D11");
    assert_eq!(rows[1]["attrs"][".AperFunction"], json!(["ViaPad"]));
}

/// FD-03 (2) + FD-02：region 取 TA ∪ TO，同名取 TO；flash 同名也取 TO；域冲突恰发 1 条诊断。
#[test]
fn region_takes_ta_and_to_with_to_winning() {
    let path = fixture("region-ta-to.gbr");
    let env = query(&[&path], json!({"inputs": [path]}));
    let rows = rows(&env);
    assert_eq!(rows.len(), 2);
    let region = rows
        .iter()
        .find(|r| r["kind"] == "region")
        .expect("region row");
    assert_eq!(
        region["attrs"],
        json!({".AperFunction": ["Conductor"], ".N": ["NET_R"], "Custom": ["to"]})
    );
    let flash = rows
        .iter()
        .find(|r| r["kind"] == "flash")
        .expect("flash row");
    assert_eq!(flash["attrs"]["Custom"], json!(["to"]));
    assert_eq!(
        count(&codes(&env), "gerber_attribute_domain_conflict"),
        1,
        "{env}"
    );
}

/// FD-03 (3)：TD.<name> 只删一项，TD 清空对象属性但不删 TF（层仍按 copper_top 选中）。
#[test]
fn td_deletes_object_attributes_but_not_file_attributes() {
    let path = fixture("td-delete.gbr");
    let env = query(
        &[&path, "--role", "copper_top"],
        json!({"inputs": [path], "role": ["copper_top"]}),
    );
    let rows = rows(&env);
    assert_eq!(total(&env), 2);
    assert_eq!(rows[0]["attrs"], json!({".C": ["R1"]}));
    assert_eq!(rows[1]["attrs"], json!({}));
}

/// FD-03 (4)：SR 内对象的 TO 随每个副本输出。
#[test]
fn step_repeat_copies_carry_object_attributes() {
    let path = fixture("sr-to.gbr");
    let env = query(&[&path], json!({"inputs": [path]}));
    let rows = rows(&env);
    assert_eq!(rows.len(), 4);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["instance"], i, "{row}");
        assert_eq!(row["attrs"][".N"], json!(["NET_SR"]), "{row}");
    }

    let env = query(
        &[&path, "--net", "NET_SR"],
        json!({"inputs": [path], "net": ["NET_SR"]}),
    );
    assert_eq!(total(&env), 4);
}

/// FD-03 (5) / DD-09：块 flash 内图元的行属性 = 块 aperture TA + 外层 flash TO，块内对象自身的 TO 只在
/// inner_attrs 中；过滤只看行属性。
#[test]
fn block_flash_keeps_inner_attributes_apart() {
    let path = fixture("block-to.gbr");
    let env = query(&[&path], json!({"inputs": [path]}));
    let rows = rows(&env);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0]["attrs"],
        json!({".AperFunction": ["ComponentPad"], ".N": ["OUTER"], ".P": ["U1", "1"]})
    );
    assert_eq!(rows[0]["inner_attrs"], json!({".N": ["INNER"]}));

    let env = query(
        &[&path, "--net", "INNER"],
        json!({"inputs": [path], "net": ["INNER"]}),
    );
    assert_eq!(total(&env), 0);

    let env = query(
        &[&path, "--pin", "U1:1"],
        json!({"inputs": [path], "pin": ["U1:1"]}),
    );
    assert_eq!(total(&env), 1);
    let rows = self::rows(&env);
    assert_eq!(rows[0]["attrs"][".N"], json!(["OUTER"]));
    assert_eq!(rows[0]["inner_attrs"], json!({".N": ["INNER"]}));
}

/// FD-03 (6)：region 语句内的属性命令被忽略并发诊断。
#[test]
fn attribute_inside_region_is_ignored() {
    let path = fixture("region-attr-ignored.gbr");
    let env = query(&[&path], json!({"inputs": [path]}));
    let rows = rows(&env);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "region");
    assert!(rows[0]["attrs"].get(".N").is_none(), "{env}");
    assert_eq!(
        count(&codes(&env), "gerber_region_attribute_invalid"),
        1,
        "{env}"
    );
}

/// FD-03 (7)：同一焊盘多个 flash、.N 多值、保留网络名 "" 与 N/C、无属性走线。
#[test]
fn pads_and_nets_filter_on_raw_values() {
    let path = fixture("pads-nets.gbr");
    let env = query(&[&path], json!({"inputs": [path]}));
    let draw = rows(&env)
        .iter()
        .find(|r| r["kind"] == "draw")
        .expect("draw row");
    assert_eq!(draw["attrs"], json!({}));

    let cases: [(&str, &str, &str, u64); 5] = [
        ("--pin", "pin", "U1:1", 2),
        ("--net", "net", "B", 2),
        ("--net", "net", "", 1),
        ("--net", "net", "N/C", 1),
        ("--component", "component", "U2", 1),
    ];
    for (flag, param, value, expected) in cases {
        let env = query(
            &[&path, flag, value],
            json!({"inputs": [path], param: [value]}),
        );
        assert_eq!(total(&env), expected, "{flag} {value:?}: {env}");
    }
}

/// FD-03 (8)：元件层（FileFunction Component）的 ComponentMain / .C / .CRot；层角色仍为 other。
#[test]
fn component_layer_attributes() {
    let path = fixture("component-top.gbr");
    let env = query(
        &[&path, "--component", "U1"],
        json!({"inputs": [path], "component": ["U1"]}),
    );
    assert_eq!(total(&env), 5);
    let rows = rows(&env);
    assert_eq!(rows.iter().filter(|r| r["kind"] == "draw").count(), 4);
    let flash = rows
        .iter()
        .find(|r| r["kind"] == "flash")
        .expect("flash row");
    assert_eq!(flash["attrs"][".CRot"], json!(["90"]));
    assert_eq!(flash["attrs"][".AperFunction"], json!(["ComponentMain"]));

    let env = query(
        &[&path, "--role", "other"],
        json!({"inputs": [path], "role": ["other"]}),
    );
    assert_eq!(total(&env), 5);
}

/// UD-14：XNC tool 级 TA（含 .DrillTolerance）原值保留；TO 被忽略并诊断，net 过滤下层列入
/// x2_unavailable_layers。
#[test]
fn xnc_keeps_tool_attributes_and_ignores_object_attributes() {
    let path = fixture("xnc-to.drl");
    let env = query(&[&path], json!({"inputs": [path]}));
    let rows = rows(&env);
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["kind"], "hole");
        assert_eq!(
            row["attrs"],
            json!({
                ".AperFunction": ["Plated", "PTH", "ViaDrill"],
                ".DrillTolerance": ["0.05", "0.05"]
            })
        );
    }
    assert_eq!(
        count(&codes(&env), "excellon_object_attribute_ignored"),
        1,
        "{env}"
    );

    let env = query(
        &[&path, "--net", "GND"],
        json!({"inputs": [path], "net": ["GND"]}),
    );
    assert_eq!(total(&env), 0);
    assert_eq!(
        env["data"]["x2_unavailable_layers"],
        json!([{"path": "xnc-to.drl", "reason": "excellon_no_object_attributes"}])
    );

    let env = query(
        &[&path, "--aper-function", "ViaDrill"],
        json!({"inputs": [path], "aper_function": ["ViaDrill"]}),
    );
    assert_eq!(total(&env), 2);
}
