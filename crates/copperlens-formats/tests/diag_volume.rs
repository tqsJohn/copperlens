//! SEC-005：诊断按 (file, code) 截断。Gerber 解释器与 Excellon 解析器每个 (file, code) 只保留前
//! DIAG_PER_CODE_MAX 条并输出一条 *_diagnostics_suppressed；阻断诊断只在其输出已被保留者覆盖时截断。

use std::fmt::Write as _;

use copperlens_formats::{excellon, gerber};
use copperlens_model::diag::{Diagnostic, DIAG_PER_CODE_MAX};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId};

const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\nD10*\n";

/// 选用未定义 tool 的数量：T2..=T151 各打一个孔。
const UNDEFINED_TOOLS: u32 = 150;

fn source(path: &str, bytes: &[u8], format: FormatKind) -> SourceFile {
    SourceFile {
        id: SourceFileId(0),
        path: path.to_owned(),
        raw_name: path.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes: bytes.to_vec(),
        format: Some(format),
    }
}

fn gerber_mem(text: &str) -> (copperlens_model::graphics::GerberDoc, Vec<Diagnostic>) {
    let (doc, diags) = gerber::parse(&source("mem.gbr", text.as_bytes(), FormatKind::Gerber), &[]);
    (doc.expect("parse always returns a document"), diags)
}

fn drill_mem(text: &str) -> (copperlens_model::drill::DrillDoc, Vec<Diagnostic>) {
    let file = source("mem.drl", text.as_bytes(), FormatKind::Excellon);
    let (doc, diags) = excellon::parse(&file, &[]);
    (doc.expect("parse always returns a document"), diags)
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn with_code<'a>(diags: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    diags.iter().filter(|d| d.code.as_str() == code).collect()
}

fn only<'a>(diags: &'a [Diagnostic], code: &str) -> &'a Diagnostic {
    match with_code(diags, code).as_slice() {
        [d] => d,
        other => panic!(
            "expected exactly one {code}, got {}: {:?}",
            other.len(),
            codes(diags)
        ),
    }
}

/// HEAD + n 行 line + M02。
fn repeated(line: &str, n: usize) -> String {
    let mut text = HEAD.to_owned();
    for _ in 0..n {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("M02*\n");
    text
}

/// 每个 Blocked 中的 id 都能在 diags 中找到。
fn assert_ids_resolve<T>(value: &ResultValue<T>, diags: &[Diagnostic]) {
    if let ResultValue::Blocked(ids) = value {
        assert!(!ids.is_empty());
        for id in ids {
            assert!(diags.iter().any(|d| &d.id == id), "{id:?} is not listed");
        }
    }
}

#[test]
fn gerber_unknown_flood_is_capped() {
    let (doc, diags) = gerber_mem(&repeated("Q*", 250));
    assert_eq!(
        with_code(&diags, "gerber_unknown_command").len(),
        DIAG_PER_CODE_MAX
    );
    let d = only(&diags, "gerber_diagnostics_suppressed");
    assert!(
        d.message.contains("150 more gerber_unknown_command"),
        "{}",
        d.message
    );
    assert!(d.affected_outputs.is_empty());
    assert!(!doc.geometry.is_blocked());
}

#[test]
fn gerber_variant_flood_is_capped() {
    let (doc, diags) = gerber_mem(&repeated("X0Y0D3*", 150));
    assert_eq!(
        with_code(&diags, "gerber_syntax_variant").len(),
        DIAG_PER_CODE_MAX
    );
    let d = only(&diags, "gerber_diagnostics_suppressed");
    assert!(
        d.message.contains("50 more gerber_syntax_variant"),
        "{}",
        d.message
    );
    assert!(!doc.geometry.is_blocked());
}

#[test]
fn gerber_blocking_flood_is_capped_and_still_blocks() {
    let (doc, diags) = gerber_mem(&repeated("G91*", 150));
    let kept = with_code(&diags, "gerber_incremental_unsupported");
    assert!(!kept.is_empty() && kept.len() <= DIAG_PER_CODE_MAX);
    assert!(doc.geometry.is_blocked());
    assert_ids_resolve(&doc.geometry, &diags);
    let d = only(&diags, "gerber_diagnostics_suppressed");
    assert!(
        d.message.contains("50 more gerber_incremental_unsupported"),
        "{}",
        d.message
    );
}

#[test]
fn excellon_unknown_kinds_are_capped() {
    let mut text = "M48\nMETRIC\nT1C0.5\n%\n".to_owned();
    for n in 1..=150 {
        writeln!(text, "Q{n}").expect("write to String");
    }
    text.push_str("T1\nX1.0Y1.0\nM30\n");
    let (_, diags) = drill_mem(&text);
    assert_eq!(
        with_code(&diags, "excellon_unknown_command").len(),
        DIAG_PER_CODE_MAX
    );
    let d = only(&diags, "excellon_diagnostics_suppressed");
    assert!(d.message.contains("50 more"), "{}", d.message);
}

#[test]
fn excellon_distinct_blocking_outputs_are_kept() {
    let mut text = "M48\nMETRIC\nT1C0.5\n%\n".to_owned();
    for n in 2..=UNDEFINED_TOOLS + 1 {
        writeln!(text, "T{n}\nX1.0Y1.0").expect("write to String");
    }
    text.push_str("M30\n");
    let (doc, diags) = drill_mem(&text);
    // 每条 excellon_tool_undefined 阻断不同的 tool 孔径，一条都不截断（修改前同一输入也是 150 条）
    let undefined = with_code(&diags, "excellon_tool_undefined");
    assert_eq!(
        undefined.len(),
        usize::try_from(UNDEFINED_TOOLS).expect("count")
    );
    assert!(with_code(&diags, "excellon_diagnostics_suppressed").is_empty());
    for n in 2..=UNDEFINED_TOOLS + 1 {
        let tool = doc.tools.get(&n).unwrap_or_else(|| panic!("T{n} missing"));
        assert!(tool.diameter.is_blocked(), "T{n}");
        assert_ids_resolve(&tool.diameter, &diags);
    }
}
