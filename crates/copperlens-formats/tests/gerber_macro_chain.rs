//! %AM 运算符链的树高度预算（SEC-001）。所有者：TASK-001
//!
//! `1+1+…` / `1x1x…` 这类超长链折叠成左深树，构造 / 释放时递归爆栈会使进程中止（catch_unwind
//! 无法拦截）。解析器按子树高度计费，高度超过 64（与求值器 max_macro_expr_depth 一致）即报
//! gerber_macro_invalid 并阻断几何，不构造超深树。

use copperlens_formats::gerber::parse;
use copperlens_model::diag::Diagnostic;
use copperlens_model::graphics::GerberDoc;
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId};

const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n";

/// 宏 CHAIN 的圆原语直径为 `1` 后接 `op` 重复 n 次；flash 为真时定义 D10 并在原点闪光。
fn chain_gerber(op: &str, n: usize, flash: bool) -> String {
    let mut text = String::with_capacity(HEAD.len() + op.len() * n + 64);
    text.push_str(HEAD);
    text.push_str("%AMCHAIN*1,1,1");
    text.push_str(&op.repeat(n));
    text.push_str(",0,0*%\n");
    if flash {
        text.push_str("%ADD10CHAIN*%\nD10*\nX0Y0D03*\n");
    }
    text.push_str("M02*\n");
    text
}

fn run(text: &str) -> (GerberDoc, Vec<Diagnostic>) {
    let file = SourceFile {
        id: SourceFileId(0),
        path: "chain.gbr".to_owned(),
        raw_name: b"chain.gbr".to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes: text.as_bytes().to_vec(),
        format: Some(FormatKind::Gerber),
    };
    let (doc, diags) = parse(&file, &[]);
    (doc.expect("parse always returns a document"), diags)
}

fn macro_invalid(diags: &[Diagnostic]) -> Vec<&Diagnostic> {
    diags
        .iter()
        .filter(|d| d.code.as_str() == "gerber_macro_invalid")
        .collect()
}

/// 恰有一条 gerber_macro_invalid（原因为高度超限），且几何被它阻断。
fn assert_rejected(op: &str, n: usize) {
    let (doc, diags) = run(&chain_gerber(op, n, true));
    let invalid = macro_invalid(&diags);
    assert_eq!(invalid.len(), 1, "{diags:?}");
    assert!(
        invalid[0].message.contains("deeper than 64"),
        "{}",
        invalid[0].message
    );
    match &doc.geometry {
        ResultValue::Blocked(ids) => assert!(ids.contains(&invalid[0].id), "{ids:?}"),
        ResultValue::Known(_) => panic!("geometry should be blocked by gerber_macro_invalid"),
    }
}

#[test]
fn long_add_chain_is_rejected_without_overflow() {
    assert_rejected("+1", 1_000_000);
}

#[test]
fn long_mul_chain_is_rejected_without_overflow() {
    assert_rejected("x1", 1_000_000);
}

#[test]
fn uppercase_x_chain_is_rejected_without_overflow() {
    assert_rejected("X1", 1_000_000);
}

#[test]
fn unreferenced_chain_macro_is_rejected() {
    let (doc, diags) = run(&chain_gerber("+1", 500_000, false));
    let invalid = macro_invalid(&diags);
    assert_eq!(invalid.len(), 1, "{diags:?}");
    assert!(doc.geometry.is_blocked());
}

#[test]
fn chain_at_height_limit_is_accepted() {
    // `1` 后接 63 个 `+1`：63 个 Add 节点叠在叶子上，高度 64
    let (doc, diags) = run(&chain_gerber("+1", 63, true));
    assert!(macro_invalid(&diags).is_empty(), "{diags:?}");
    assert!(matches!(doc.geometry, ResultValue::Known(_)), "{diags:?}");
}

#[test]
fn chain_one_over_height_limit_is_rejected() {
    assert_rejected("+1", 64);
}
