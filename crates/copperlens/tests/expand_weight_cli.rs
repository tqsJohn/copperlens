//! 展开权重预算的端到端回归（CLI 子进程）：几十 KB 的对抗输入（SR × 大 region、块扇出 × region、
//! 宏 × SR）在分配之前被阻断，CLI 与 MCP 都正常返回并输出 geom_expand_budget_exceeded。

mod support;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use support::{run_cli, run_mcp_tool};

const HEADER: &str = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n";

/// 2000 段的 region：从原点出发经 1999 个锯齿顶点，再回到起点。
fn region_2000() -> String {
    let mut s = String::from("G36*\nX0Y0D02*\n");
    for i in 1..2000i64 {
        let y = 1_000_000 + (i % 2) * 1_000;
        writeln!(s, "X{}Y{y}D01*", i * 1_000).unwrap();
    }
    s.push_str("X0Y0D01*\nG37*\n");
    s
}

fn write(dir: &Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, format!("{HEADER}{body}M02*\n")).expect("write gerber");
    path.to_str().expect("path is UTF-8").to_owned()
}

/// 1 个 2000 段 region × %SRX3000Y3000%（约 32 KB）。
fn sr_region(dir: &Path) -> String {
    let body = format!("%SRX3000Y3000I1.0J1.0*%\n{}%SR*%\n", region_2000());
    write(dir, "sr-region.gbr", &body)
}

/// 块 D100 为 2000 段 region，D101…D105 每级在块内 flash 下一级 10 次（1e5 份 region）。
fn block_fanout(dir: &Path) -> String {
    let mut body = format!("%ADD10C,0.1*%\n%ABD100*%\n{}%AB*%\n", region_2000());
    for d in 101..=105 {
        writeln!(body, "%ABD{d}*%\nD{}*", d - 1).unwrap();
        for k in 0..10 {
            writeln!(body, "X{k}000000Y0D03*").unwrap();
        }
        body.push_str("%AB*%\n");
    }
    body.push_str("D105*\nX0Y0D03*\n");
    write(dir, "block-fanout.gbr", &body)
}

/// 2000 个圆原语的宏 × %SRX1000Y1000%（1e6 次 flash，约 36 KB）。
fn macro_sr(dir: &Path) -> String {
    let mut body = String::from("%AMBIG*\n");
    for i in 0..2000 {
        writeln!(body, "1,1,0.01,{i}.001,0*").unwrap();
    }
    body.push_str("%\n%ADD10BIG*%\n%SRX1000Y1000I1.0J1.0*%\nD10*\nX0Y0D03*\n%SR*%\n");
    write(dir, "macro-sr.gbr", &body)
}

fn envelope(stdout: &str) -> Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("stdout is JSON ({e}): {stdout}"))
}

fn has_code(v: &Value, code: &str) -> bool {
    v["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .any(|d| d["code"] == code)
}

fn assert_inspect_blocked(input: &str) {
    let (stdout, code) = run_cli(&["inspect", input, "--json"]);
    assert_eq!(code, 0, "{stdout}");
    let v = envelope(&stdout);
    assert!(has_code(&v, "geom_expand_budget_exceeded"), "{stdout}");
    assert!(v["data"]["layers"][0]["bbox_nm"].is_null(), "{stdout}");
}

#[test]
fn inspect_sr_large_region_is_blocked() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert_inspect_blocked(&sr_region(dir.path()));
}

#[test]
fn mcp_inspect_sr_large_region_is_blocked() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = sr_region(dir.path());
    let (text, is_error) = run_mcp_tool("pcb_inspect", json!({"inputs": [input]}));
    assert!(!is_error, "{text}");
    let v = envelope(&text);
    assert!(has_code(&v, "geom_expand_budget_exceeded"), "{text}");
    assert!(v["data"]["layers"][0]["bbox_nm"].is_null(), "{text}");
}

#[test]
fn inspect_block_fanout_region_is_blocked() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert_inspect_blocked(&block_fanout(dir.path()));
}

#[test]
fn render_macro_sr_is_blocked_quickly() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = macro_sr(dir.path());
    let out_path = dir.path().join("m.png");
    let out = out_path.to_str().expect("out path is UTF-8");

    let started = Instant::now();
    let (stdout, code) = run_cli(&["render", &input, "--out", out, "--dpi", "72", "--json"]);
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(60), "render took {elapsed:?}");
    assert_eq!(code, 0, "{stdout}");
    let v = envelope(&stdout);
    assert_eq!(v["data"]["layers"][0]["skipped"], true, "{stdout}");
    assert!(has_code(&v, "geom_expand_budget_exceeded"), "{stdout}");
}
