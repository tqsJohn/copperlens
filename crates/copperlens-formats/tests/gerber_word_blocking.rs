//! COR-004：被拒绝的 Gerber word 含坐标、D 码或 G 码时当前点置为不可知并阻断几何；
//! 不含这些字母的 word 与单独的未知 G 码仍是不阻断的 gerber_unknown_command。

use copperlens_formats::gerber::parse;
use copperlens_model::diag::{Diagnostic, Severity};
use copperlens_model::graphics::GerberDoc;
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId};

/// LAX46Y46、mm、D10 = 0.2 mm 圆形 aperture，并选用 D10。
const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\nD10*\n";

/// 两条走线：(0,0)→(1,0) 与 (5,0)→(6,0)；第三个 word 是第二条走线的起点。
const WORDS: [&str; 4] = ["X0Y0D02", "X1000000Y0D01", "X5000000Y0D02", "X6000000Y0D01"];

fn source(path: &str, bytes: &[u8]) -> SourceFile {
    SourceFile {
        id: SourceFileId(0),
        path: path.to_owned(),
        raw_name: path.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes: bytes.to_vec(),
        format: Some(FormatKind::Gerber),
    }
}

fn mem(text: &str) -> (GerberDoc, Vec<Diagnostic>) {
    let (doc, diags) = parse(&source("mem.gbr", text.as_bytes()), &[]);
    (doc.expect("parse always returns a document"), diags)
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn with_code<'a>(diags: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    diags.iter().filter(|d| d.code.as_str() == code).collect()
}

/// 恰好一条 code 的诊断。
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

/// HEAD + G01 + 各 word（每行一个）+ M02。
fn file(words: &[&str]) -> String {
    let mut text = format!("{HEAD}G01*\n");
    for word in words {
        text.push_str(word);
        text.push_str("*\n");
    }
    text.push_str("M02*\n");
    text
}

/// 把第三个 word 换成 replacement。
fn with_third(replacement: &str) -> String {
    let mut words = WORDS;
    words[2] = replacement;
    file(&words)
}

fn assert_blocked_by_malformed(text: &str) {
    let (doc, diags) = mem(text);
    let d = only(&diags, "gerber_operation_malformed");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.affected_outputs, ["layer:mem.gbr/geometry"]);
    match &doc.geometry {
        ResultValue::Blocked(ids) => assert!(ids.contains(&d.id), "{ids:?} lacks {:?}", d.id),
        ResultValue::Known(_) => panic!("geometry is known for {text:?}"),
    }
}

fn object_count(doc: &GerberDoc) -> usize {
    match &doc.geometry {
        ResultValue::Known(stream) => stream.objects.len(),
        ResultValue::Blocked(ids) => panic!("geometry is blocked by {ids:?}"),
    }
}

#[test]
fn n_suffix_word_blocks_geometry() {
    let text = with_third("X5000000Y0D02N1");
    assert_blocked_by_malformed(&text);
    let (doc, diags) = mem(&text);
    assert!(doc.geometry.is_blocked());
    assert!(
        with_code(&diags, "gerber_unknown_command").is_empty(),
        "{:?}",
        codes(&diags)
    );
}

#[test]
fn malformed_variants_block_geometry() {
    for replacement in [
        "G99X5000000Y0D02",
        "X5000000Y0D04",
        "x5000000y0D02",
        "D02X5000000Y0",
        "N1X5000000Y0D02",
    ] {
        assert_blocked_by_malformed(&with_third(replacement));
    }
    // 单独一行的 N10G01
    let mut words = WORDS.to_vec();
    words.insert(2, "N10G01");
    assert_blocked_by_malformed(&file(&words));
}

#[test]
fn malformed_words_are_tallied_once() {
    let text = file(&[
        "X0Y0D02",
        "X1000000Y0D01N1",
        "X2000000Y0D01N2",
        "X3000000Y0D01N3",
    ]);
    let (doc, diags) = mem(&text);
    let d = only(&diags, "gerber_operation_malformed");
    assert!(
        d.message.starts_with("3 malformed word(s)"),
        "{}",
        d.message
    );
    let first = u64::try_from(text.find("X1000000Y0D01N1").expect("word")).expect("offset");
    assert_eq!(d.spans[0].byte_start, first);
    assert!(doc.geometry.is_blocked());
}

#[test]
fn non_operation_unknown_word_stays_warning() {
    let (doc, diags) = mem(&file(&WORDS));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let baseline = object_count(&doc);
    for inserted in ["Q", "N10", "G99"] {
        let mut words = WORDS.to_vec();
        words.insert(2, inserted);
        let (doc, diags) = mem(&file(&words));
        let d = only(&diags, "gerber_unknown_command");
        assert_eq!(d.severity, Severity::Warning);
        assert!(d.affected_outputs.is_empty());
        assert!(with_code(&diags, "gerber_operation_malformed").is_empty());
        assert_eq!(object_count(&doc), baseline, "{inserted}");
    }
}

#[test]
fn malformed_word_inside_region_blocks_geometry() {
    let text = file(&[
        "G36",
        "X0Y0D02",
        "X1000000Y0D01N5",
        "X1000000Y1000000D01",
        "X0Y1000000D01",
        "X0Y0D01",
        "G37",
    ]);
    assert_blocked_by_malformed(&text);
}
