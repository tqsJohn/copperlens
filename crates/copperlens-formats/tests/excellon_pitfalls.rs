//! Excellon：SUMMARY §7 / PITFALLS §2 的 Excellon 行（去头、LZ 映射、二次缩放与 000.000 冲突、槽孔、
//! PTH / NPTH 三值）与 D4 + C3 的格式判定规则（chosen 只来自声明与用户覆盖）。所有者：TASK-011

use std::fs;
use std::path::PathBuf;

use copperlens_formats::excellon::plating::unknown_plating_diagnostic;
use copperlens_formats::excellon::sidecar::hints_from_package;
use copperlens_formats::excellon::{apply_hints, parse, rerank_with_geometry};
use copperlens_model::attrs::{Attribute, FileAttribute};
use copperlens_model::decimal::{Decimal, LengthUnit};
use copperlens_model::diag::{
    Candidate, Confidence, ConsequenceValue, Diagnostic, Severity, Stance,
};
use copperlens_model::drill::{
    DrillDoc, DrillFunction, DrillSlot, ExcellonFormat, FormatHint, NumberFormat, Plating,
    SlotPath, ToolCounts, ZeroMode,
};
use copperlens_model::graphics::{ArcDir, BBox, Segment};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{
    FileOverride, FormatKind, NameEncoding, Source, SourceFile, SourceFileId,
};

const HEADLESS: &str = "handwritten/negative/excellon-headless.drl";

fn source(path: &str, bytes: &[u8]) -> SourceFile {
    SourceFile {
        id: SourceFileId(0),
        path: path.to_owned(),
        raw_name: path.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes: bytes.to_vec(),
        format: Some(FormatKind::Excellon),
    }
}

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(rel: &str) -> SourceFile {
    let path = fixture_dir().join(rel);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    source(rel, &bytes)
}

fn excellon(name: &str) -> SourceFile {
    fixture(&format!("handwritten/excellon/{name}"))
}

fn run(file: &SourceFile, overrides: &[FileOverride]) -> (DrillDoc, Vec<Diagnostic>) {
    let (doc, diags) = parse(file, overrides);
    (doc.expect("parse always returns a DrillDoc"), diags)
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

/// 恰好一条 code 诊断。
fn only<'a>(diags: &'a [Diagnostic], code: &str) -> &'a Diagnostic {
    let found: Vec<&Diagnostic> = diags.iter().filter(|d| d.code.as_str() == code).collect();
    assert_eq!(found.len(), 1, "expected one {code} in {:?}", codes(diags));
    found[0]
}

fn known<T>(value: &ResultValue<T>) -> &T {
    value.known().expect("value is Known")
}

fn pt(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

fn points(doc: &DrillDoc) -> Vec<Point> {
    known(&doc.hits).iter().map(|h| h.at).collect()
}

fn file_override(arg: &str, file: &str, value: &str) -> FileOverride {
    FileOverride {
        file: file.to_owned(),
        arg: arg.to_owned(),
        value: value.to_owned(),
    }
}

/// 候选 interpretation 的覆盖值写法 `<unit>,<zeros>,<digits>`。
fn reading(candidate: &Candidate) -> String {
    ["unit", "zeros", "digits"]
        .iter()
        .filter_map(|key| candidate.interpretation.get(*key).map(String::as_str))
        .collect::<Vec<_>>()
        .join(",")
}

fn candidate<'a>(diag: &'a Diagnostic, value: &str) -> &'a Candidate {
    diag.candidates
        .iter()
        .find(|c| reading(c) == value)
        .unwrap_or_else(|| panic!("no candidate {value} in {:?}", diag.candidates))
}

fn usize_of(n: u64) -> usize {
    usize::try_from(n).expect("offset fits usize")
}

#[test]
fn headless_outputs_diagnostic_not_numbers() {
    let file = fixture(HEADLESS);
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert_eq!(diag.severity, Severity::Ambiguous);
    assert!(diag.chosen.is_none());
    assert!(diag.candidates.len() >= 2, "{:?}", diag.candidates);
    for c in &diag.candidates {
        for key in ["unit", "zeros", "digits"] {
            assert!(c.interpretation.contains_key(key), "{c:?}");
        }
    }
    assert!(diag.resolve_with.iter().any(|r| r.arg == "excellon_format"));
    assert_eq!(
        diag.resolve_with.len(),
        diag.candidates.len(),
        "one resolve_with per candidate"
    );

    assert_eq!(doc.format, ResultValue::Blocked(vec![diag.id.clone()]));
    assert_eq!(doc.hits, ResultValue::Blocked(vec![diag.id.clone()]));
    assert_eq!(doc.slots, ResultValue::Blocked(vec![diag.id.clone()]));
    assert!(doc.tools.values().all(|t| t.diameter.is_blocked()));
    // DrillHit 不实现 Serialize：用孔位序列化同一个 ResultValue，Blocked 输出 null
    let hits: ResultValue<Vec<Point>> = match &doc.hits {
        ResultValue::Known(hits) => ResultValue::Known(hits.iter().map(|h| h.at).collect()),
        ResultValue::Blocked(ids) => ResultValue::Blocked(ids.clone()),
    };
    assert_eq!(serde_json::to_string(&hits).expect("serialize"), "null");
    assert!(doc.counts[&1].hits > 0 && doc.counts[&2].hits > 0);
    assert_eq!(doc.counts[&1].hits, 3);
    assert_eq!(doc.counts[&2].hits, 2);

    // 候选的后果预览按该候选重新解码：T01C0.035
    assert_eq!(
        candidate(diag, "inch,tz,2:4").consequence["min_tool_diameter_nm"],
        ConsequenceValue::Int(889_000)
    );
    assert_eq!(
        candidate(diag, "metric,tz,3:3").consequence["min_tool_diameter_nm"],
        ConsequenceValue::Int(35_000)
    );
    // 没有几何印证时不推荐任何候选
    assert!(diag.candidates.iter().all(|c| !c.recommended));
    // 候选表覆盖 metric 2:5 的两种读法（D-4）
    assert_eq!(candidate(diag, "metric,tz,2:5").confidence, Confidence::Low);
    assert_eq!(candidate(diag, "metric,lz,2:5").confidence, Confidence::Low);
    assert_eq!(diag.candidates.len(), 8);
}

#[test]
fn headless_override_resolves() {
    let file = fixture(HEADLESS);
    let overrides = [file_override("excellon_format", HEADLESS, "inch,tz,2:4")];
    let (doc, diags) = run(&file, &overrides);
    assert_eq!(
        points(&doc)[..2],
        [pt(31_750_000, 44_450_000), pt(38_100_000, 44_450_000)]
    );
    assert_eq!(doc.tools[&1].diameter, ResultValue::Known(Nm(889_000)));
    let diag = only(&diags, "excellon_format_undeclared");
    let chosen = diag.chosen.as_ref().expect("chosen");
    assert_eq!(chosen.source, Source::UserOverride);
    assert_eq!(reading(&diag.candidates[chosen.index]), "inch,tz,2:4");
    assert!(diag.affected_outputs.is_empty());
    // resolve_with 中的值可以原样回传
    assert!(diag
        .resolve_with
        .iter()
        .any(|r| r.value == format!("{HEADLESS}=inch,tz,2:4")));
    assert!(doc
        .format_provenance
        .iter()
        .all(|p| p.source == Source::UserOverride));
}

#[test]
fn inch_only_header_is_ambiguous_no_implicit_2_4() {
    let (doc, diags) = run(&excellon("inch-only-header.drl"), &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(diag.chosen.is_none());
    assert!(!diag.candidates.is_empty());
    assert!(
        diag.candidates
            .iter()
            .all(|c| c.interpretation["unit"] == "inch"),
        "{:?}",
        diag.candidates
    );
    assert!(doc.format.is_blocked());
    assert!(doc.hits.is_blocked());
    assert!(doc.tools[&1].diameter.is_blocked());
}

#[test]
fn generator_comment_file_format_fills_format() {
    let (doc, diags) = run(&excellon("altium-lz-file-format.drl"), &[]);
    assert!(
        diags
            .iter()
            .all(|d| !d.code.as_str().starts_with("excellon_format")),
        "{:?}",
        codes(&diags)
    );
    assert_eq!(
        *known(&doc.format),
        ExcellonFormat {
            unit: LengthUnit::Mm,
            number: NumberFormat::Fixed {
                zeros: ZeroMode::Lz,
                int_digits: 4,
                dec_digits: 4,
            },
        }
    );
    let sources: Vec<Source> = doc.format_provenance.iter().map(|p| p.source).collect();
    assert!(sources.contains(&Source::GeneratorComment), "{sources:?}");
    assert!(sources.contains(&Source::StandardHeader), "{sources:?}");
    assert!(
        doc.format_provenance
            .iter()
            .any(|p| p.source == Source::GeneratorComment
                && p.detail.as_deref() == Some("digits=4:4"))
    );
}

#[test]
fn lz_mapping_altium_exact() {
    let (doc, _) = run(&excellon("altium-lz-file-format.drl"), &[]);
    assert_eq!(
        points(&doc),
        [pt(185_225_000, 100_000_000), pt(200_000_000, 100_000_000)]
    );
}

#[test]
fn tz_suffix_000_000_eagle() {
    let (doc, diags) = run(&excellon("eagle-tz-suffix.drl"), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(
        known(&doc.format).number,
        NumberFormat::Fixed {
            zeros: ZeroMode::Tz,
            int_digits: 3,
            dec_digits: 3,
        }
    );
    assert_eq!(
        points(&doc),
        [pt(185_225_000, 12_500_000), pt(200_000_000, 12_500_000)]
    );
}

#[test]
fn suffix_conflicts_with_file_format_is_error() {
    let file = excellon("suffix-file-format-conflict.drl");
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_conflict");
    assert_eq!(diag.severity, Severity::Error);
    assert!(diag.chosen.is_none());
    assert!(doc.hits.is_blocked());
    assert!(doc.format.is_blocked());
    // 两条声明（;FILE_FORMAT=4:4 与 000.000 后缀）都在 span 中
    assert_eq!(
        diag.spans.iter().map(|s| s.line).collect::<Vec<_>>(),
        [2, 3]
    );
    assert_eq!(
        diag.candidates.iter().map(reading).collect::<Vec<_>>(),
        ["metric,tz,3:3", "metric,tz,4:4"]
    );

    // 覆盖消除冲突：诊断仍输出，chosen 为 user_override，并提示覆盖了文件声明
    let overrides = [file_override(
        "excellon_format",
        &file.path,
        "metric,tz,3:3",
    )];
    let (doc, diags) = run(&file, &overrides);
    let diag = only(&diags, "excellon_format_conflict");
    assert_eq!(
        diag.chosen.as_ref().map(|c| c.source),
        Some(Source::UserOverride)
    );
    assert!(diag.affected_outputs.is_empty());
    assert_eq!(
        only(&diags, "excellon_override_applied").severity,
        Severity::Info
    );
    assert_eq!(points(&doc), [pt(185_225_000, 12_500_000)]);
}

/// 没有以 excellon_format 开头的诊断。
fn no_format_diagnostic(diags: &[Diagnostic]) {
    assert!(
        diags
            .iter()
            .all(|d| !d.code.as_str().starts_with("excellon_format")),
        "{:?}",
        codes(diags)
    );
}

fn mm_tz(int_digits: u8, dec_digits: u8) -> ExcellonFormat {
    ExcellonFormat {
        unit: LengthUnit::Mm,
        number: NumberFormat::Fixed {
            zeros: ZeroMode::Tz,
            int_digits,
            dec_digits,
        },
    }
}

/// 满位豁免写进 provenance，而不是 LZ / TZ 声明。
fn full_width_provenance(doc: &DrillDoc, prefix: &str) {
    let details: Vec<&str> = doc
        .format_provenance
        .iter()
        .filter_map(|p| p.detail.as_deref())
        .collect();
    assert!(details.iter().any(|d| d.starts_with(prefix)), "{details:?}");
    assert!(
        details
            .iter()
            .all(|d| *d != "zeros=tz" && !d.starts_with("zeros=tz;") && !d.starts_with("zeros=lz")),
        "{details:?}"
    );
}

#[test]
fn full_width_declared_digits_determine_format() {
    let (doc, diags) = run(&excellon("altium-full-width.drl"), &[]);
    no_format_diagnostic(&diags);
    assert!(!codes(&diags).contains(&"excellon_slot_unsupported"));
    assert_eq!(*known(&doc.format), mm_tz(4, 4));
    assert_eq!(
        points(&doc),
        [pt(12_500_000, 25_000_000), pt(13_500_000, 25_000_000)]
    );
    assert_eq!(doc.counts[&2].slots, 1);
    let prefix = "zeros=not declared; full width: every coordinate without a decimal point has all 8 digits of 4:4";
    assert!(
        doc.format_provenance
            .iter()
            .any(|p| p.source == Source::GeneratorComment
                && p.span.as_ref().is_some_and(|s| s.line == 3)
                && p.detail.as_deref().is_some_and(|d| d.starts_with(prefix))),
        "{:?}",
        doc.format_provenance
    );
    assert!(doc
        .format_provenance
        .iter()
        .any(|p| p.detail.as_deref() == Some("digits=4:4")));
    full_width_provenance(&doc, prefix);
}

#[test]
fn full_width_suffix_digits_determine_format() {
    let (doc, diags) = run(&excellon("diptrace-full-width.drl"), &[]);
    no_format_diagnostic(&diags);
    assert_eq!(*known(&doc.format), mm_tz(4, 2));
    assert_eq!(
        points(&doc),
        [
            pt(25_400_000, 50_800_000),
            pt(50_800_000, 50_800_000),
            pt(101_600_000, 25_400_000)
        ]
    );
    let zeros: Vec<_> = doc
        .format_provenance
        .iter()
        .filter(|p| p.detail.as_deref().is_some_and(|d| d.starts_with("zeros=")))
        .collect();
    assert_eq!(zeros.len(), 1, "{:?}", doc.format_provenance);
    assert_eq!(zeros[0].source, Source::StandardHeader);
    assert_eq!(zeros[0].span.as_ref().map(|s| s.line), Some(2));
    full_width_provenance(&doc, "zeros=not declared; full width");
}

#[test]
fn full_width_zeros_override_is_attributed_to_user() {
    // 满位文件上用户覆盖零省略：零省略的来源是用户覆盖，不能仍写成满位豁免
    let file = excellon("altium-full-width.drl");
    let ovr = file_override("excellon_format", &file.path, "metric,lz");
    let (doc, _) = run(&file, &[ovr]);
    assert_eq!(
        *known(&doc.format),
        ExcellonFormat {
            unit: LengthUnit::Mm,
            number: NumberFormat::Fixed {
                zeros: ZeroMode::Lz,
                int_digits: 4,
                dec_digits: 4,
            },
        }
    );
    let zeros: Vec<_> = doc
        .format_provenance
        .iter()
        .filter(|p| p.detail.as_deref().is_some_and(|d| d.starts_with("zeros=")))
        .collect();
    assert_eq!(zeros.len(), 1, "{:?}", doc.format_provenance);
    assert_eq!(zeros[0].source, Source::UserOverride);
    assert!(
        zeros[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.starts_with("zeros=lz;")),
        "{:?}",
        zeros[0]
    );
}

#[test]
fn not_full_width_stays_blocked() {
    let (doc, diags) = run(&excellon("altium-not-full-width.drl"), &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(
        diag.message.contains("missing zero suppression"),
        "{}",
        diag.message
    );
    assert_eq!(
        diag.candidates.iter().map(reading).collect::<Vec<_>>(),
        ["metric,tz,4:4", "metric,lz,4:4"]
    );
    assert!(diag
        .candidates
        .iter()
        .all(|c| c.confidence == Confidence::Low && !c.recommended));
    assert!(diag.chosen.is_none());
    assert!(doc.hits.is_blocked());
}

/// 未声明零省略的原因只是零省略（单位已声明）：格式被阻断，provenance 为空。
fn zeros_undeclared(text: &str) {
    let file = source("fw.drl", text.as_bytes());
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(
        diag.message.contains("missing zero suppression"),
        "{text}: {}",
        diag.message
    );
    assert!(!diag.message.contains("missing unit"), "{text}");
    assert!(doc.format.is_blocked(), "{text}");
    assert!(doc.format_provenance.is_empty(), "{text}");
}

#[test]
fn full_width_exemption_negatives() {
    let lines = [
        "M48",
        ";FILE_FORMAT=4:4",
        "METRIC",
        "T1C0.8000",
        "%",
        "T1",
        "X00125000Y00250000",
        "R02X00010000",
        "X00300000Y00250000G85X00310000Y00250000",
        "M30",
    ];
    let text = |lines: &[&str]| lines.iter().map(|l| format!("{l}\n")).collect::<String>();
    // 第 n 行（从 1 起）换成 line
    let replaced = |n: usize, line: &'static str| {
        let mut out = lines.to_vec();
        out[n - 1] = line;
        text(&out)
    };
    // 在第 n 行之后插入 line
    let inserted = |n: usize, line: &'static str| {
        let mut out = lines.to_vec();
        out.insert(n, line);
        text(&out)
    };

    // 正对照：孔坐标、R 增量与 G85 两端都是 8 位
    let file = source("fw.drl", text(&lines).as_bytes());
    let (doc, diags) = run(&file, &[]);
    no_format_diagnostic(&diags);
    assert_eq!(*known(&doc.format), mm_tz(4, 4));
    assert_eq!(
        points(&doc),
        [
            pt(12_500_000, 25_000_000),
            pt(13_500_000, 25_000_000),
            pt(14_500_000, 25_000_000)
        ]
    );
    assert_eq!(doc.counts[&1].hits, 3);
    assert_eq!(doc.counts[&1].slots, 1);
    full_width_provenance(
        &doc,
        "zeros=not declared; full width: every coordinate without a decimal point has all 8 digits of 4:4",
    );

    // (a) 孔坐标不满位；(b) R 增量不满位；(c) G85 终点不满位；(d) 无法解析的坐标行
    zeros_undeclared(&replaced(7, "X0125000Y00250000"));
    zeros_undeclared(&replaced(8, "R02X0010000"));
    zeros_undeclared(&replaced(9, "X00300000Y00250000G85X0310000Y00250000"));
    zeros_undeclared(&inserted(7, "X00125000Y"));
    // (d') 格式不对的 R（TEST-005 #11）与带坐标数字的无法解析行（COR-004）
    zeros_undeclared(&inserted(7, "R02X"));
    zeros_undeclared(&inserted(7, "R2X1X2"));
    zeros_undeclared(&inserted(7, "G81X00125000Y00250000"));
    zeros_undeclared(&inserted(7, "G05X00125000"));
    // (d'') 只带 Y 的、小写的、字母与数值之间有空白的、以小写 r 加数字开头的无法解析坐标行（RV2-COR-001）
    zeros_undeclared(&inserted(7, "G81Y00250000"));
    zeros_undeclared(&inserted(7, "x00125000y00250000"));
    zeros_undeclared(&inserted(7, "G81 X 0125 Y 0250"));
    zeros_undeclared(&inserted(7, "r02"));
    // (e) 没有位数声明
    let mut missing = lines.to_vec();
    missing.remove(1);
    let file = source("fw.drl", text(&missing).as_bytes());
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(
        diag.message.contains("missing zero suppression, digits"),
        "{}",
        diag.message
    );
    assert!(!diag.message.contains("missing unit"));
    assert!(doc.format.is_blocked());
    assert!(doc.format_provenance.is_empty());
    // (f) 单位冲突
    let file = source("fw.drl", inserted(3, "INCH").as_bytes());
    let (doc, diags) = run(&file, &[]);
    only(&diags, "excellon_format_conflict");
    assert!(doc.format.is_blocked());
    // (g) 位数冲突
    let (doc, diags) = run(&excellon("suffix-file-format-conflict.drl"), &[]);
    only(&diags, "excellon_format_conflict");
    assert!(doc.format.is_blocked());
    // (h) 单位只来自用户覆盖：不触发豁免（TEST-001）
    let mut no_unit = lines.to_vec();
    no_unit.remove(2);
    let file = source("fw.drl", text(&no_unit).as_bytes());
    let ovr = file_override("excellon_format", &file.path, "metric");
    let (doc, diags) = run(&file, &[ovr]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(
        diag.message.contains("missing unit, zero suppression"),
        "{}",
        diag.message
    );
    assert!(diag.chosen.is_none());
    assert!(doc.format.is_blocked());
    assert!(doc.hits.is_blocked());
    assert!(doc.format_provenance.is_empty());
}

#[test]
fn decimal_declaration_breaks_full_width_exemption() {
    // KiCad 的零省略字段写 decimal：与定宽坐标矛盾，不在 D-1 前提内，维持未声明（COR-001）
    zeros_undeclared(
        "M48\n; FORMAT={3:3/ absolute / metric / decimal}\nMETRIC\nT1C0.800\n%\nT1\nX001000Y002000\nX003000Y004000\nM30\n",
    );
}

#[test]
fn decimal_garbage_breaks_full_width_exemption() {
    zeros_undeclared(
        "M48\n;FILE_FORMAT=4:4\nMETRIC\nT1C0.8000\n%\nT1\nX00125000Y00250000\nX1.2.3Y00250000\nM30\n",
    );
}

#[test]
fn designspark_c_width_never_fills_chosen() {
    // D-6：刀具 C 值的字段宽度不是位数声明
    let file = source(
        "ds.drl",
        b"M48\nINCH\nT1C000.02500\n%\nT1\nX012500Y012500\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(diag.chosen.is_none());
    assert!(doc.format.is_blocked());
}

#[test]
fn short_strings_never_support_a_candidate() {
    let file = source(
        "short.drl",
        b"M48\nINCH,TZ\nT01C.012\n%\nT01\nX125000Y35000\nX12500Y3500\nX125Y35\nM30\n",
    );
    let (_, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert_eq!(
        diag.candidates.iter().map(reading).collect::<Vec<_>>(),
        ["inch,tz,2:4", "inch,tz,2:5", "inch,tz,2:6"]
    );
    assert!(diag
        .candidates
        .iter()
        .all(|c| c.evidence.iter().all(|e| e.stance != Stance::Supports)));
    assert!(diag.candidates.iter().all(|c| !c.recommended));
}

#[test]
fn seven_digit_no_unit_candidates() {
    let file = source(
        "seven.drl",
        b"M48\nT01C.010\n%\nT01\nX1125000Y2250000\nX1500000Y2250000\nM30\n",
    );
    let (_, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert_eq!(
        diag.candidates.iter().map(reading).collect::<Vec<_>>(),
        [
            "inch,tz,2:5",
            "inch,tz,2:6",
            "metric,tz,4:4",
            "metric,lz,4:4",
            "metric,tz,2:5"
        ]
    );
    assert_eq!(
        diag.candidates
            .iter()
            .map(|c| c.confidence)
            .collect::<Vec<_>>(),
        [
            Confidence::Medium,
            Confidence::Low,
            Confidence::Low,
            Confidence::Low,
            Confidence::Medium
        ]
    );
    assert!(diag.candidates.iter().all(|c| !c.recommended));
}

#[test]
fn bare_inch_seven_digits_keeps_recommendation() {
    let (_, diags) = run(&excellon("allegro-repeat-fixed.drl"), &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    let recommended: Vec<&Candidate> = diag.candidates.iter().filter(|c| c.recommended).collect();
    assert_eq!(recommended.len(), 1, "{:?}", diag.candidates);
    assert_eq!(reading(recommended[0]), "inch,tz,2:5");
    assert_eq!(recommended[0].confidence, Confidence::Medium);
}

#[test]
fn kicad_format_comment_decimal() {
    let (doc, diags) = run(
        &fixture("generated/excellon/kicad-style-x2comment.drl"),
        &[],
    );
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let format = known(&doc.format);
    assert_eq!(format.number, NumberFormat::Decimal);
    assert_eq!(format.unit, LengthUnit::Mm);
    assert!(!doc.format_provenance.is_empty());
    assert!(doc
        .format_provenance
        .iter()
        .all(|p| p.source == Source::GeneratorComment));
    assert_eq!(points(&doc)[0], pt(12_500_000, -20_000_000));
}

#[test]
fn decimal_point_overrides_zero_mode() {
    let (doc, diags) = run(&excellon("kicad4-tz-decimal.drl"), &[]);
    // INCH,TZ 与 FORMAT 注释的 decimal 不冲突
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(
        points(&doc),
        [pt(38_100_000, 6_350_000), pt(50_800_000, 6_350_000)]
    );
}

#[test]
fn target3001_double_zero() {
    let (doc, diags) = run(&excellon("target3001-zeros.drl"), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(
        *known(&doc.format),
        ExcellonFormat {
            unit: LengthUnit::Mm,
            number: NumberFormat::Decimal,
        }
    );
    assert_eq!(points(&doc), [pt(0, 0), pt(2_540_000, 0), pt(0, 2_540_000)]);
}

#[test]
fn ici_incremental_accumulates_on_file_grid() {
    let (doc, diags) = run(&excellon("ici-incremental.drl"), &[]);
    let xs: Vec<i64> = points(&doc).iter().map(|p| p.x.0).collect();
    assert_eq!(xs, [25, 51, 76, 102, 127]);
    // 逐步换算再累加会得到 25、50、75、100、125
    assert_ne!(xs, [25, 50, 75, 100, 125]);
    assert_eq!(
        only(&diags, "excellon_incremental_mode").severity,
        Severity::Info
    );
}

#[test]
fn g85_slot_counted_per_tool() {
    let (doc, diags) = run(&fixture("generated/excellon/slots-g85.drl"), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let slots = known(&doc.slots);
    assert_eq!(
        slots.iter().map(|s| (s.tool, &s.path)).collect::<Vec<_>>(),
        [
            (
                2,
                &SlotPath::Line {
                    from: pt(15_000_000, 5_000_000),
                    to: pt(20_000_000, 5_000_000),
                }
            ),
            (
                2,
                &SlotPath::Line {
                    from: pt(15_000_000, 10_000_000),
                    to: pt(15_000_000, 15_000_000),
                }
            ),
        ]
    );
    assert_eq!(
        doc.counts[&1],
        ToolCounts {
            hits: 2,
            slots: 0,
            routed_slots: 0
        }
    );
    assert_eq!(
        doc.counts[&2],
        ToolCounts {
            hits: 1,
            slots: 2,
            routed_slots: 0
        }
    );
    assert!(doc.counts_trusted);
}

#[test]
fn route_m15_m16_slot_with_arc_radius() {
    let (doc, diags) = run(&excellon("route-slot.drl"), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let routes: Vec<&DrillSlot> = known(&doc.slots)
        .iter()
        .filter(|s| matches!(s.path, SlotPath::Route { .. }))
        .collect();
    assert_eq!(routes.len(), 1);
    let SlotPath::Route { start, segments } = &routes[0].path else {
        unreachable!("filtered on Route");
    };
    assert_eq!(*start, pt(10_000_000, 10_000_000));
    assert_eq!(segments.len(), 2);
    assert_eq!(
        segments[0],
        Segment::Line {
            to: pt(12_000_000, 10_000_000)
        }
    );
    let Segment::Arc(arc) = segments[1] else {
        panic!("second segment is an arc: {segments:?}");
    };
    assert_eq!(arc.dir, ArcDir::Cw);
    assert_eq!(arc.start, pt(12_000_000, 10_000_000));
    assert_eq!(arc.end, pt(14_000_000, 12_000_000));
    assert_eq!(arc.center, pt(14_000_000, 10_000_000));
    assert!(!arc.full_circle);
    // 半径 2 mm，顺时针扫角 ≤ 180°：(start − center) × (end − center) ≤ 0
    let rel = |p: Point| {
        (
            i128::from(p.x.0 - arc.center.x.0),
            i128::from(p.y.0 - arc.center.y.0),
        )
    };
    let ((sx, sy), (ex, ey)) = (rel(arc.start), rel(arc.end));
    assert_eq!(sx * sx + sy * sy, 2_000_000i128 * 2_000_000);
    assert_eq!(ex * ex + ey * ey, 2_000_000i128 * 2_000_000);
    assert!(sx * ey - sy * ex <= 0);
    // G85 槽与路由槽都按 tool 计入 slots
    assert_eq!(
        doc.counts[&1],
        ToolCounts {
            hits: 0,
            slots: 2,
            routed_slots: 1
        }
    );
}

#[test]
fn route_bare_coordinates_continue_motion_siemens() {
    let text = "M48\nMETRIC,LZ\n;FILE_FORMAT=3:3\nT01C1.000\n%\nT01\nG00X0.000Y0.000\nM15\n\
                G01X1.000Y0.000\nX2.000Y0.000\nX2.000Y1.000\nM16\nM30\n";
    let (doc, diags) = run(&source("siemens.drl", text.as_bytes()), &[]);
    assert!(
        !codes(&diags).contains(&"excellon_slot_unsupported"),
        "{:?}",
        codes(&diags)
    );
    assert!(doc.counts_trusted);
    let slots = known(&doc.slots);
    assert_eq!(slots.len(), 1);
    let SlotPath::Route { start, segments } = &slots[0].path else {
        panic!("route expected: {:?}", slots[0].path);
    };
    assert_eq!(*start, pt(0, 0));
    assert_eq!(
        segments,
        &[
            Segment::Line {
                to: pt(1_000_000, 0)
            },
            Segment::Line {
                to: pt(2_000_000, 0)
            },
            Segment::Line {
                to: pt(2_000_000, 1_000_000)
            },
        ]
    );
    assert_eq!(
        doc.counts[&1],
        ToolCounts {
            hits: 0,
            slots: 1,
            routed_slots: 1
        }
    );
}

#[test]
fn plating_from_xnc_attribute() {
    let (doc, diags) = run(&excellon("xnc-npth.drl"), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(doc.tools.len(), 2);
    for tool in doc.tools.values() {
        assert_eq!(tool.plating.value, Plating::NonPlated);
        assert_eq!(tool.plating.source, Some(Source::XncAttribute));
    }
    assert!(doc.file_attrs.iter().any(|a| a.name == ".FileFunction"
        && a.fields == ["NonPlated", "1", "2", "NPTH"]
        && a.source == Source::XncAttribute));
}

#[test]
fn plating_type_sections_altium() {
    let (doc, diags) = run(&excellon("altium-type-sections.drl"), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let expected = [
        (1, Plating::Plated),
        (2, Plating::Plated),
        (3, Plating::NonPlated),
    ];
    for (number, value) in expected {
        let plating = &doc.tools[&number].plating;
        assert_eq!(plating.value, value, "T{number}");
        assert_eq!(plating.source, Some(Source::GeneratorComment));
        assert_eq!(plating.detail.as_deref(), Some("altium:TYPE"));
    }
    // INCH,LZ + ;FILE_FORMAT=2:4：X0125 → 1.25 inch
    assert_eq!(points(&doc)[0], pt(31_750_000, 44_450_000));
}

#[test]
fn plating_conflict_warning() {
    let (doc, diags) = run(&excellon("plating-conflict.drl"), &[]);
    let diag = only(&diags, "excellon_plating_conflict");
    assert_eq!(diag.severity, Severity::Warning);
    let tool = &doc.tools[&2];
    assert_eq!(tool.plating.value, Plating::Plated);
    assert_eq!(tool.plating.source, Some(Source::XncAttribute));
    let chosen = diag.chosen.as_ref().expect("chosen");
    assert_eq!(chosen.source, Source::XncAttribute);
    assert_eq!(
        diag.candidates[chosen.index].interpretation["drill_plating"],
        "plated"
    );
    // candidates 列出全部来源
    for c in &diag.candidates {
        let sources: Vec<Source> = c.evidence.iter().map(|e| e.provenance.source).collect();
        assert!(sources.contains(&Source::XncAttribute), "{sources:?}");
        assert!(sources.contains(&Source::GeneratorComment), "{sources:?}");
    }
    // T1 只有 XNC 线索，没有冲突
    assert_eq!(doc.tools[&1].plating.value, Plating::Plated);
}

#[test]
fn plating_override() {
    let file = excellon("plating-conflict.drl");
    let overrides = [file_override("drill_plating", &file.path, "non_plated")];
    let (doc, diags) = run(&file, &overrides);
    assert!(!doc.tools.is_empty());
    for tool in doc.tools.values() {
        assert_eq!(tool.plating.value, Plating::NonPlated);
        assert_eq!(tool.plating.source, Some(Source::UserOverride));
    }
    let applied = only(&diags, "excellon_override_applied");
    assert_eq!(applied.severity, Severity::Info);
    // 被替换的是声明：措辞不变（RV2-MAINT-003）
    assert_eq!(
        applied.message,
        "drill_plating override non_plated replaces the plating declared in the file"
    );
    let conflict = only(&diags, "excellon_plating_conflict");
    assert_eq!(
        conflict.chosen.as_ref().map(|c| c.source),
        Some(Source::UserOverride)
    );
}

#[test]
fn holesize_diameter_is_not_reported_as_c_value() {
    // Holesize 派生的孔径不是 C 定义：诊断不写虚构的 C 值，diameter_text（文件单位的 C 原文）为 None；
    // 有 C 定义的 tool 不变（MAINT-001）
    let file = source(
        "hs-msg.drl",
        b"M48\nINCH,TZ,00.0000\n;T01 Holesize 1. = 1.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\nT02C.0100\n%\nT01\nX001000Y001000\nT02\nX002000Y001000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_tool_diameter_suspicious");
    assert_eq!(
        diag.message,
        "T1 diameter 25400 nm from Holesize 1. is outside 0.05–10 mm; check the Holesize comment \
         (the value is not converted automatically)"
    );
    assert_eq!(diag.spans[0].line, 3);
    assert_eq!(doc.tools[&1].diameter, ResultValue::Known(Nm(25_400)));
    assert_eq!(doc.tools[&1].diameter_text, None);
    assert_eq!(doc.tools[&2].diameter, ResultValue::Known(Nm(254_000)));
    assert_eq!(
        doc.tools[&2].diameter_text,
        Some(Decimal {
            mantissa: 100,
            scale: 4
        })
    );
}

#[test]
fn holesize_defines_selected_tool_without_c() {
    let file = source(
        "hs-noc.drl",
        b"M48\nINCH,TZ,00.0000\n;T01 Holesize 1. = 31.500000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    assert!(
        !codes(&diags).contains(&"excellon_tool_undefined"),
        "{:?}",
        codes(&diags)
    );
    assert_eq!(doc.tools[&1].diameter, ResultValue::Known(Nm(800_100)));
    let plating = &doc.tools[&1].plating;
    assert_eq!(
        (plating.value, plating.source, plating.detail.as_deref()),
        (
            Plating::Plated,
            Some(Source::GeneratorComment),
            Some("allegro:Holesize")
        )
    );
}

#[test]
fn unprefixed_holesize_defines_no_tool_without_sections() {
    // 不带 T 前缀的 Holesize 只在按 M00 分段归属时才对应 tool；文件自己选刀时序号不能当刀号
    let file = source(
        "hs-unprefixed.drl",
        b"M48\nINCH,TZ,00.0000\n;   Holesize 1. = 31.500000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_tool_undefined");
    assert_eq!(
        doc.tools[&1].diameter,
        ResultValue::Blocked(vec![diag.id.clone()])
    );
    assert!(!codes(&diags).contains(&"excellon_tools_inferred_from_sections"));
}

#[test]
fn holesize_conflicts_with_c_value() {
    let file = source(
        "hs-conflict.drl",
        b"M48\nMETRIC,TZ,000.000\n;T01 Holesize 1. = 0.900000 Tolerance = +0.050000/-0.050000 PLATED MM Quantity = 1\nT01C0.800\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_tool_diameter_conflict");
    assert_eq!(diag.severity, Severity::Error);
    assert_eq!(
        diag.affected_outputs,
        [format!("file:{}/tools/T1/diameter", file.path)]
    );
    let mut lines: Vec<u32> = diag.spans.iter().map(|s| s.line).collect();
    lines.sort_unstable();
    assert_eq!(lines, [3, 4]);
    // message 只有刀号与 nm 数值，不回显注释文本
    assert!(diag.message.contains("800000"), "{}", diag.message);
    assert!(diag.message.contains("900000"), "{}", diag.message);
    assert!(!diag.message.contains("Tolerance") && !diag.message.contains("Holesize 1."));
    assert!(doc.tools[&1].diameter.is_blocked());
}

#[test]
fn holesize_duplicate_records_conflict() {
    let file = source(
        "hs-dup.drl",
        b"M48\nMETRIC,TZ,000.000\n;T01 Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1\n;T01 Holesize 1. = 0.900000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_tool_diameter_conflict");
    let mut lines: Vec<u32> = diag.spans.iter().map(|s| s.line).collect();
    lines.sort_unstable();
    assert_eq!(lines, [3, 4]);
    assert!(!codes(&diags).contains(&"excellon_tool_undefined"));
    assert!(doc.tools[&1].diameter.is_blocked());
}

#[test]
fn holesize_duplicates_not_compared_while_format_undetermined() {
    // 同一 tool 的两条 Holesize 也只在格式已确定、可以解码时比较：格式未定时不报孔径冲突
    let file = source(
        "hs-dup-undetermined.drl",
        b"M48\nMETRIC\n;T01 Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1\n;T01 Holesize 1. = 0.900000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let found = codes(&diags);
    assert!(
        !found.contains(&"excellon_tool_diameter_conflict"),
        "{found:?}"
    );
    only(&diags, "excellon_format_undeclared");
    assert!(doc.format.is_blocked());
    assert!(doc.tools[&1].diameter.is_blocked());
}

#[test]
fn holesize_not_compared_with_c_while_format_undetermined() {
    // D-2 的孔径比较只在格式已确定、可以解码时进行：体内 M71 让 C 定义带上单位也不例外（TEST-005 #21）
    let file = source(
        "hs-m71.drl",
        b"M48\n;T1 Holesize 1. = 31.500000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n%\nM71\nT1C0.800\nX1000Y1000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let found = codes(&diags);
    assert!(
        !found.contains(&"excellon_tool_diameter_conflict"),
        "{found:?}"
    );
    only(&diags, "excellon_format_undeclared");
    assert!(doc.format.is_blocked());
    assert!(doc.tools[&1].diameter.is_blocked());
}

#[test]
fn holesize_mils_equal_to_inch_c_no_conflict() {
    let file = source(
        "hs-equal.drl",
        b"M48\nINCH,TZ,00.0000\n;T01 Holesize 1. = 21.650000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\nT01C.02165\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(doc.tools[&1].diameter, ResultValue::Known(Nm(549_910)));
}

#[test]
fn holesize_is_not_a_format_declaration() {
    let file = source(
        "hs-unit.drl",
        b"M48\n;T01 Holesize 1. = 0.800000 Tolerance = +0.050000/-0.050000 PLATED MM Quantity = 1\nT01C0.800\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(diag.message.contains("missing unit"), "{}", diag.message);
    let units: Vec<&str> = diag
        .candidates
        .iter()
        .map(|c| c.interpretation["unit"].as_str())
        .collect();
    assert!(
        units.contains(&"inch") && units.contains(&"metric"),
        "{units:?}"
    );
    assert!(doc.format_provenance.is_empty());
}

#[test]
fn holesize_loose_line_is_ignored() {
    let file = source(
        "hs-loose.drl",
        b"M48\nMETRIC,TZ,000.000\n;T01 Holesize 1. = 0.800000 NON_PLATED MM\nT01C0.800\n%\nT01\nX010000Y010000\nM30\n",
    );
    let (doc, _) = run(&file, &[]);
    assert_eq!(doc.tools[&1].plating.source, None);
    assert_eq!(doc.tools[&1].plating.value, Plating::Unknown);
}

#[test]
fn unknown_plating_diagnostic_helper() {
    let diag = unknown_plating_diagnostic("a.drl", &[1, 2]);
    assert_eq!(diag.code.as_str(), "excellon_plating_unknown");
    assert_eq!(diag.severity, Severity::Info);
    let values: Vec<&str> = diag
        .resolve_with
        .iter()
        .filter(|r| r.arg == "drill_plating")
        .map(|r| r.value.as_str())
        .collect();
    assert_eq!(values, ["a.drl=plated", "a.drl=non_plated"]);
    assert!(diag.message.contains("T1, T2"), "{}", diag.message);
    assert_eq!(diag.id.0, "excellon_plating_unknown@a.drl:0");
    assert!(diag.affected_outputs.is_empty());
}

#[test]
fn tool_number_normalization_and_redefinition() {
    let (doc, diags) = run(&excellon("tool-numbering.drl"), &[]);
    assert_eq!(doc.tools.keys().copied().collect::<Vec<_>>(), [1, 4, 7]);
    // T001 与 T01 都是 tool 1
    assert_eq!(doc.counts[&1].hits, 2);
    assert_eq!(known(&doc.hits).iter().filter(|h| h.tool == 1).count(), 2);
    assert_eq!(
        only(&diags, "excellon_tool_redefined").severity,
        Severity::Warning
    );
    // 以最后一次定义为准
    assert_eq!(doc.tools[&1].diameter, ResultValue::Known(Nm(900_000)));
}

#[test]
fn tool_undefined_is_degraded() {
    let file = excellon("tool-numbering.drl");
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_tool_undefined");
    assert_eq!(diag.severity, Severity::Degraded);
    assert_eq!(
        diag.affected_outputs,
        [format!("file:{}/tools/T7/diameter", file.path)]
    );
    assert_eq!(
        doc.tools[&7].diameter,
        ResultValue::Blocked(vec![diag.id.clone()])
    );
    // 孔仍然计数，其他 tool 的孔径不受影响
    assert_eq!(doc.counts[&7].hits, 1);
    assert!(doc.hits.known().is_some());
}

#[test]
fn tool_diameter_suspicious_no_autoconvert() {
    let (doc, diags) = run(&excellon("tool-numbering.drl"), &[]);
    let diag = only(&diags, "excellon_tool_diameter_suspicious");
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(diag.spans[0].line, 5);
    assert_eq!(doc.tools[&4].diameter, ResultValue::Known(Nm(139_700_000)));
}

#[test]
fn repeat_code_expands_holes() {
    let file = excellon("repeat-code.drl");
    let (doc, diags) = run(&file, &[]);
    assert!(
        !codes(&diags).contains(&"excellon_hit_count_untrusted"),
        "{:?}",
        codes(&diags)
    );
    assert!(doc.counts_trusted);
    assert_eq!(doc.counts[&1].hits, 4);
    assert_eq!(
        points(&doc),
        [
            pt(1_000_000, 1_000_000),
            pt(2_000_000, 1_000_000),
            pt(3_000_000, 1_000_000),
            pt(4_000_000, 1_000_000)
        ]
    );
    let hits = known(&doc.hits);
    assert_eq!(hits[0].pos.line, 6);
    // 展开的孔共用 R 行的位置
    assert!(hits[1..].iter().all(|h| h.pos.line == 7));
}

/// tool 的孔位（按文件顺序）。
fn tool_points(doc: &DrillDoc, tool: u32) -> Vec<Point> {
    known(&doc.hits)
        .iter()
        .filter(|h| h.tool == tool)
        .map(|h| h.at)
        .collect()
}

#[test]
fn repeat_fixed_width_with_override() {
    let file = excellon("allegro-repeat-fixed.drl");
    let ovr = file_override("excellon_format", &file.path, "inch,tz,2:5");
    let (doc, diags) = run(&file, &[ovr]);
    assert!(!codes(&diags).contains(&"excellon_hit_count_untrusted"));
    // R 只沿 X 或只沿 Y 增量；换刀不重置位置
    assert_eq!(
        tool_points(&doc, 1),
        [
            pt(25_400_000, 50_800_000),
            pt(27_940_000, 50_800_000),
            pt(30_480_000, 50_800_000),
            pt(33_020_000, 50_800_000)
        ]
    );
    assert_eq!(
        tool_points(&doc, 2),
        [
            pt(33_020_000, 54_610_000),
            pt(33_020_000, 58_420_000),
            pt(101_600_000, 58_420_000)
        ]
    );
    let counts: Vec<(u32, u64)> = doc.counts.iter().map(|(&t, c)| (t, c.hits)).collect();
    assert_eq!(counts, [(1, 4), (2, 3)]);
}

#[test]
fn repeat_counts_trusted_while_format_undetermined() {
    // D-7：R 展开后的孔数与坐标格式无关
    let file = excellon("allegro-repeat-fixed.drl");
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(doc.hits.is_blocked());
    assert_eq!(doc.counts[&1].hits, 4);
    assert_eq!(doc.counts[&2].hits, 3);
    assert!(doc.counts_trusted);
    assert!(!codes(&diags).contains(&"excellon_hit_count_untrusted"));
    let recommended: Vec<&Candidate> = diag.candidates.iter().filter(|c| c.recommended).collect();
    assert_eq!(recommended.len(), 1, "{:?}", diag.candidates);
    assert_eq!(reading(recommended[0]), "inch,tz,2:5");
    assert!(diag.chosen.is_none());
}

#[test]
fn repeat_tz_increments() {
    let file = excellon("allegro-repeat-tz.drl");
    let ovr = file_override("excellon_format", &file.path, "inch,tz,2:4");
    let (doc, _) = run(&file, &[ovr]);
    assert_eq!(
        points(&doc),
        [
            pt(12_700_000, 25_400_000),
            pt(13_335_000, 25_400_000),
            pt(13_970_000, 25_400_000),
            pt(14_605_000, 25_400_000),
            pt(14_605_000, 24_130_000),
            pt(14_605_000, 22_860_000)
        ]
    );
    assert_eq!(doc.counts[&1].hits, 6);
}

#[test]
fn repeat_conservative_cases_stay_untrusted() {
    let (doc, diags) = run(&excellon("repeat-edge-cases.drl"), &[]);
    let untrusted: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| d.code.as_str() == "excellon_hit_count_untrusted")
        .collect();
    assert_eq!(untrusted.len(), 4, "{:?}", codes(&diags));
    let mut starts = Vec::new();
    for prefix in [
        "R before any hole",
        "R0 repeats no hole",
        "R without an X or Y increment",
        "R after a G85 slot or a route",
    ] {
        let found: Vec<&&Diagnostic> = untrusted
            .iter()
            .filter(|d| d.message.starts_with(prefix))
            .collect();
        assert_eq!(found.len(), 1, "{prefix}: {untrusted:?}");
        starts.push(found[0]);
    }
    assert!(
        starts[3].message.contains("(2 occurrences"),
        "{}",
        starts[3].message
    );
    assert_eq!(doc.counts[&1].hits, 1);
    assert_eq!(doc.counts[&1].slots, 2);
    assert!(!doc.counts_trusted);
    assert!(doc.hits.is_blocked());
}

#[test]
fn repeat_after_undrilled_line_stays_untrusted() {
    // 钻孔模式下带 A / I / J 的行按不支持的槽处理、不钻孔却移动了位置，无法解析的坐标行可能移动了位置：
    // 其后的 R 都不展开，孔数不可信、孔位被阻断（COR-003）
    // 轴字母不区分大小写，字母与数值之间可有空白，只带 Y 也算（RV2-COR-001、RV2-TEST-001）
    for line in [
        "X2.0Y1.0A0.5",
        "X2.0Y1.0I0.5J0",
        "X2.0Y1.0X3.0",
        "G81X2.0Y1.0",
        "G81Y1.0",
        "x2.0y1.0",
        "G81 X 2.0 Y 1.0",
        "g81 y 1.0",
        "r2",
    ] {
        let text = format!("M48\nMETRIC\nT1C0.800\n%\nT1\nX1.0Y1.0\n{line}\nR2X1.0\nM30\n");
        let (doc, diags) = run(&source("r-undrilled.drl", text.as_bytes()), &[]);
        let diag = diags
            .iter()
            .find(|d| d.message.starts_with("R after a line that is not drilled"))
            .unwrap_or_else(|| panic!("{line}: {:?}", codes(&diags)));
        assert_eq!(diag.code.as_str(), "excellon_hit_count_untrusted", "{line}");
        assert_eq!(diag.spans[0].line, 8, "{line}");
        assert_eq!(doc.counts[&1].hits, 1, "{line}");
        assert!(!doc.counts_trusted, "{line}");
        assert!(doc.hits.is_blocked(), "{line}");
    }
}

#[test]
fn unparsed_hole_line_is_untrusted() {
    // 可能是孔而无法解析的行：孔数不可信、孔位被阻断，仍各有一条 excellon_unknown_command
    for line in [
        "X1.0Y",
        "X2.0Y1.0Y2.0",
        "X2.0Y1.0D03*",
        "X2.0Y1.0T1",
        "G81X2.0Y1.0",
        "G05X2.0Y1.0",
        "R3.5X1.0",
        "g05 x 2.0",
    ] {
        let text = format!("M48\nMETRIC\nT1C0.800\n%\nT1\nX1.0Y1.0\n{line}\nM30\n");
        let (doc, diags) = run(&source("unparsed.drl", text.as_bytes()), &[]);
        let diag = only(&diags, "excellon_hit_count_untrusted");
        assert_eq!(diag.spans[0].line, 7, "{line}");
        assert_eq!(doc.counts[&1].hits, 1, "{line}");
        assert!(!doc.counts_trusted, "{line}");
        assert!(doc.hits.is_blocked(), "{line}");
        only(&diags, "excellon_unknown_command");
    }
}

#[test]
fn unknown_line_without_a_hole_keeps_counts() {
    // 不带坐标的未知命令与含说明文字的行不是漏掉的孔
    for line in [
        "G92",
        "DETECT,ON",
        "R,T",
        "TCST,OFF",
        "ATC,ON",
        "M71,TZ",
        "T01C0,4",
        "M47 File: TUTOR.th",
        "C1,81.45,13.90,Top,270.0",
        "R12 10k SMD0603 X12.5 Y3.0",
        "J1 NC X12.5 Y3.0",
        "G04 pad X1.0Y1.0*",
        "/",
        "M99",
    ] {
        let text = format!("M48\nMETRIC\nT1C0.800\n%\nT1\nX1.0Y1.0\n{line}\nM30\n");
        let (doc, diags) = run(&source("unknown.drl", text.as_bytes()), &[]);
        assert!(doc.counts_trusted, "{line}: {:?}", codes(&diags));
        assert_eq!(known(&doc.hits).len(), 1, "{line}");
    }
}

#[test]
fn reset_commands_are_not_coordinate_lines() {
    // R,T / R,C / R,H 等复位命令不是 R 重复码：不阻止满位豁免，任何孔之前的 R 仍按“R before any hole”
    // 报告（RV2-MAINT-002）
    for line in ["R,T", "R,C", "R,H"] {
        let text = format!(
            "M48\n;FILE_FORMAT=4:4\nMETRIC\n{line}\nT1C0.8000\n%\nT1\nX00125000Y00250000\nM30\n"
        );
        let (doc, diags) = run(&source("rt.drl", text.as_bytes()), &[]);
        no_format_diagnostic(&diags);
        assert_eq!(*known(&doc.format), mm_tz(4, 4), "{line}");
        assert_eq!(points(&doc), [pt(12_500_000, 25_000_000)], "{line}");

        let text = format!("M48\nMETRIC\n{line}\nT1C0.800\n%\nT1\nR2X1.0\nX1.0Y1.0\nM30\n");
        let (doc, diags) = run(&source("rt.drl", text.as_bytes()), &[]);
        let diag = only(&diags, "excellon_hit_count_untrusted");
        assert!(
            diag.message.starts_with("R before any hole"),
            "{line}: {}",
            diag.message
        );
        assert_eq!(diag.spans[0].line, 7, "{line}");
        assert_eq!(doc.counts[&1].hits, 1, "{line}");
        assert!(!doc.counts_trusted, "{line}");
    }
}

#[test]
fn repeat_in_header_is_not_expanded() {
    // 第一个头中的 R
    let file = source(
        "r-header.drl",
        b"M48\nMETRIC\nR2X1.0\nT1C0.800\n%\nT1\nX1.0Y1.0\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_hit_count_untrusted");
    assert!(
        diag.message.starts_with("R inside the M48 header"),
        "{}",
        diag.message
    );
    assert_eq!(diag.spans[0].line, 3);
    assert_eq!(doc.counts[&1].hits, 1);
    assert!(!doc.counts_trusted);

    // 钻过孔之后再次进入的头中的 R：已有孔与 tool 也不展开
    let file = source(
        "r-reenter.drl",
        b"M48\nMETRIC\nT1C0.800\n%\nT1\nX1.0Y1.0\nM48\nR2X1.0\n%\nX2.0Y1.0\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_hit_count_untrusted");
    assert!(
        diag.message.starts_with("R inside the M48 header"),
        "{}",
        diag.message
    );
    assert_eq!(diag.spans[0].line, 8);
    assert_eq!(doc.counts[&1].hits, 2);
    assert!(!doc.counts_trusted);
    assert!(doc.hits.is_blocked());
}

#[test]
fn repeat_without_stored_hits_moves_to_last_hole() {
    // 不保存孔位（无刀）时 R 一次跳到最后一个孔：之后的 M15 路由起点就是该位置（TEST-005 #20）
    let file = source(
        "r-jump.drl",
        b"M48\nMETRIC\nT1C0.800\n%\nX1.0Y1.0\nR2X1.0\nT1\nM15\nG01X0Y0\nM16\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    assert!(codes(&diags).contains(&"excellon_tool_change_missing"));
    assert!(doc.hits.is_blocked());
    let slots = known(&doc.slots);
    assert_eq!(slots.len(), 1);
    assert_eq!(
        slots[0].path,
        SlotPath::Route {
            start: pt(3_000_000, 1_000_000),
            segments: vec![Segment::Line { to: pt(0, 0) }]
        }
    );
}

#[test]
fn repeat_without_tool_reports_tool_change_missing() {
    let file = source("r-notool.drl", b"M48\nMETRIC\n%\nX1.0Y1.0\nR2X1.0\nM30\n");
    let (doc, diags) = run(&file, &[]);
    let found = codes(&diags);
    assert!(found.contains(&"excellon_tool_change_missing"), "{found:?}");
    assert!(
        !found.contains(&"excellon_hit_count_untrusted"),
        "{found:?}"
    );
    assert!(doc.counts.is_empty());
    assert!(!doc.counts_trusted);
}

#[test]
fn repeat_budget_blocks_hits_keeps_counts() {
    let file = source(
        "r-budget.drl",
        b"M48\nMETRIC\nT1C0.100\n%\nT1\nX0Y0\nR999999999X0.001\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    assert_eq!(doc.counts[&1].hits, 1_000_000_000);
    let budget = only(&diags, "excellon_hit_budget_exceeded");
    assert_eq!(budget.severity, Severity::Degraded);
    assert_eq!(
        budget.affected_outputs,
        [format!("file:{}/hits", file.path)]
    );
    assert!(doc.counts_trusted);
    // 没有格式诊断：孔位只被孔数上限阻断
    assert_eq!(doc.hits, ResultValue::Blocked(vec![budget.id.clone()]));
    assert!(doc.slots.known().is_some());
}

#[test]
fn repeat_increment_digits_feed_format_evidence() {
    let file = source(
        "r-digits.drl",
        b"M48\nINCH,TZ\nT01C.010\n%\nT01\nX125000Y125000\nR02X0250\nM30\n",
    );
    let (_, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_format_undeclared");
    let c = candidate(diag, "inch,tz,2:4");
    assert!(
        c.evidence.iter().any(|e| e.stance == Stance::Contradicts
            && e.provenance.span.as_ref().is_some_and(|s| s.line == 7)
            && e.provenance
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("leading zero has only 4 of 6 digits"))),
        "{:?}",
        c.evidence
    );
    assert!(diag.candidates.iter().all(|c| !c.recommended));
}

#[test]
fn m71_m72_unit_switch() {
    let (doc, diags) = run(&excellon("unit-switch.drl"), &[]);
    let switches: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| d.code.as_str() == "excellon_unit_switch")
        .collect();
    assert_eq!(switches.len(), 2);
    assert!(switches.iter().all(|d| d.severity == Severity::Warning));
    // M72 之后按 inch、M71 之后按 mm 解码
    assert_eq!(
        points(&doc),
        [
            pt(1_000_000, 1_000_000),
            pt(25_400_000, 25_400_000),
            pt(2_000_000, 2_000_000)
        ]
    );
}

#[test]
fn allegro_m00_prefixed_holesize_assigns_tools() {
    let (doc, diags) = run(&excellon("allegro-m00-no-toolchange.drl"), &[]);
    let found = codes(&diags);
    assert!(
        !found.contains(&"excellon_tool_change_missing"),
        "{found:?}"
    );
    assert!(
        found.contains(&"excellon_tools_inferred_from_sections"),
        "{found:?}"
    );
    assert!(
        !found.contains(&"excellon_tool_diameter_conflict"),
        "{found:?}"
    );
    assert_eq!(hit_counts(&doc), [(1, 2), (2, 1)]);
    assert!(doc.counts_trusted);
    assert_eq!(
        points(&doc),
        [
            pt(5_000_000, 5_000_000),
            pt(10_000_000, 5_000_000),
            pt(15_000_000, 5_000_000)
        ]
    );
    assert_eq!(known(&doc.hits)[2].tool, 2);
    // 格式本身已由 M48 头声明
    assert!(doc.format.known().is_some());
    // 带 T 前缀的 Holesize 是该 tool 的声明：镀铜来源仍为 GeneratorComment（ARCH-002 不改变声明来源）
    let plating: Vec<(Plating, Option<Source>, Option<&str>)> = doc
        .tools
        .values()
        .map(|t| {
            (
                t.plating.value,
                t.plating.source,
                t.plating.detail.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        plating,
        [
            (
                Plating::Plated,
                Some(Source::GeneratorComment),
                Some("allegro:Holesize")
            ),
            (
                Plating::NonPlated,
                Some(Source::GeneratorComment),
                Some("allegro:Holesize")
            )
        ]
    );
}

/// 每把 tool 的孔数（按 tool 号）。
fn hit_counts(doc: &DrillDoc) -> Vec<(u32, u64)> {
    doc.counts.iter().map(|(&t, c)| (t, c.hits)).collect()
}

/// tool_change_missing 上唯一的候选：按 Holesize 顺序归属，Low、不推荐。
fn section_candidate(diags: &[Diagnostic]) -> &Candidate {
    let diag = only(diags, "excellon_tool_change_missing");
    assert_eq!(diag.severity, Severity::Ambiguous);
    assert!(diag.chosen.is_none());
    assert_eq!(diag.candidates.len(), 1, "{:?}", diag.candidates);
    let c = &diag.candidates[0];
    assert_eq!(
        c.interpretation,
        [(
            "tool_assignment".to_owned(),
            "m00_sections_in_holesize_order".to_owned()
        )]
        .into_iter()
        .collect()
    );
    assert_eq!(c.confidence, Confidence::Low);
    assert!(!c.recommended);
    assert!(c.evidence.iter().all(
        |e| e.stance == Stance::Contradicts && e.provenance.source == Source::GeometryEvidence
    ));
    c
}

fn evidence_details(c: &Candidate) -> Vec<&str> {
    c.evidence
        .iter()
        .filter_map(|e| e.provenance.detail.as_deref())
        .collect()
}

#[test]
fn m00_sections_assign_holesize_tools() {
    let file = excellon("allegro-m00-holesize.drl");
    let ovr = file_override("excellon_format", &file.path, "inch,tz,2:4");
    let (doc, diags) = run(&file, &[ovr]);
    let info = only(&diags, "excellon_tools_inferred_from_sections");
    assert_eq!(info.severity, Severity::Info);
    let mut lines: Vec<u32> = info.spans.iter().map(|s| s.line).collect();
    lines.sort_unstable();
    assert_eq!(lines, [7, 16]);
    assert!(!codes(&diags).contains(&"excellon_tool_change_missing"));
    assert_eq!(hit_counts(&doc), [(1, 3), (2, 3), (3, 1)]);
    assert!(doc.counts_trusted);
    assert_eq!(
        tool_points(&doc, 1),
        [
            pt(2_540_000, 2_540_000),
            pt(5_080_000, 2_540_000),
            pt(7_620_000, 2_540_000)
        ]
    );
    assert_eq!(
        tool_points(&doc, 2),
        [
            pt(7_620_000, 1_270_000),
            pt(7_620_000, 0),
            pt(10_160_000, 10_160_000)
        ]
    );
    assert_eq!(tool_points(&doc, 3), [pt(12_700_000, 12_700_000)]);
    let diameters: Vec<ResultValue<Nm>> = doc.tools.values().map(|t| t.diameter.clone()).collect();
    assert_eq!(
        diameters,
        [
            ResultValue::Known(Nm(304_800)),
            ResultValue::Known(Nm(508_000)),
            ResultValue::Known(Nm(3_175_000))
        ]
    );
    // 按 M00 分段推断的镀铜来源不是声明（ARCH-002）；孔径也不是 C 定义（MAINT-001）
    let inferred = Some(Source::GeometryEvidence);
    let plating: Vec<(Plating, Option<Source>, Option<&str>)> = doc
        .tools
        .values()
        .map(|t| {
            (
                t.plating.value,
                t.plating.source,
                t.plating.detail.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        plating,
        [
            (Plating::Plated, inferred, Some("allegro:Holesize+M00")),
            (Plating::Plated, inferred, Some("allegro:Holesize+M00")),
            (Plating::NonPlated, inferred, Some("allegro:Holesize+M00"))
        ]
    );
    assert!(doc.tools.values().all(|t| t.diameter_text.is_none()));
}

#[test]
fn m00_sections_counts_trusted_without_format() {
    let (doc, diags) = run(&excellon("allegro-m00-holesize.drl"), &[]);
    assert_eq!(hit_counts(&doc), [(1, 3), (2, 3), (3, 1)]);
    assert!(doc.counts_trusted);
    only(&diags, "excellon_format_undeclared");
    assert!(doc.hits.is_blocked());
    only(&diags, "excellon_tools_inferred_from_sections");
}

#[test]
fn plating_override_of_inferred_plating_is_not_called_declared() {
    // 被替换的镀铜只来自 M00 分段推断（非声明来源）时，消息不把它称为声明（RV2-MAINT-003）
    let hs = |index: u32, plating: &str| {
        format!(
            "   Holesize {index}. = 12.000000 Tolerance = +0.000000/-0.000000 {plating} MILS Quantity = 1"
        )
    };
    let file = m00_source(
        &[&hs(1, "PLATED"), &hs(2, "NON_PLATED")],
        "",
        "X1000Y1000\nM00\nX2000Y1000\n",
    );
    let (doc, _) = run(&file, &[]);
    assert_eq!(doc.tools[&1].plating.source, Some(Source::GeometryEvidence));
    let ovr = file_override("drill_plating", &file.path, "non_plated");
    let (doc, diags) = run(&file, &[ovr]);
    assert!(doc
        .tools
        .values()
        .all(|t| t.plating.value == Plating::NonPlated));
    let applied = only(&diags, "excellon_override_applied");
    assert_eq!(
        applied.message,
        "drill_plating override non_plated replaces the plating inferred from the file"
    );
    assert_eq!(applied.spans[0].line, 2);
}

#[test]
fn holesize_diameter_not_judged_without_format() {
    // 格式未定时不解码 Holesize 孔径，也不判断它是否可疑；格式确定后才判断（RV2-TEST-002）
    let file = source(
        "hs.drl",
        b"M48\n;T01 Holesize 1. = 1.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n\
          %\nT01\nX001000Y001000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    assert_eq!(codes(&diags), ["excellon_format_undeclared"]);
    assert!(doc.tools[&1].diameter.is_blocked());

    let ovr = file_override("excellon_format", &file.path, "inch,tz,2:4");
    let (doc, diags) = run(&file, &[ovr]);
    only(&diags, "excellon_tool_diameter_suspicious");
    assert_eq!(doc.tools[&1].diameter, ResultValue::Known(Nm(25_400)));
}

#[test]
fn m00_quantity_mismatch_keeps_tool_change_missing() {
    let (doc, diags) = run(&excellon("allegro-m00-quantity-mismatch.drl"), &[]);
    let c = section_candidate(&diags);
    assert_eq!(
        evidence_details(c),
        [
            "m00_sections: section 1 has 2 holes but Holesize 1 declares Quantity = 3",
            "m00_sections: section 2 has 3 holes but Holesize 2 declares Quantity = 2"
        ]
    );
    assert!(!codes(&diags).contains(&"excellon_tools_inferred_from_sections"));
    assert!(!doc.counts_trusted);
}

/// 一条 INCH,TZ 的 Allegro 风格测试源：Holesize 注释、头中额外的行与程序体。
fn m00_source(holesizes: &[&str], header: &str, body: &str) -> SourceFile {
    let mut text = String::from("M48\n");
    for h in holesizes {
        text.push_str(&format!(";{h}\n"));
    }
    text.push_str("INCH,TZ\n");
    text.push_str(header);
    text.push_str("%\n");
    text.push_str(body);
    text.push_str("M30\n");
    source("m00.drl", text.as_bytes())
}

#[test]
fn m00_guard_failures_attach_reason() {
    let hs = |prefix: &str, index: u32, quantity: u32| {
        format!(
            "{prefix} Holesize {index}. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = {quantity}"
        )
    };
    let two_sections = "X1000Y1000\nM00\nX2000Y1000\n";
    let cases: [(Vec<String>, &str, &str, &str); 6] = [
        (
            vec![hs("  ", 2, 1), hs("  ", 1, 1)],
            "",
            two_sections,
            "Holesize indexes are not 1..k in file order",
        ),
        (
            vec![hs("T01", 1, 1), hs("  ", 2, 1)],
            "",
            two_sections,
            "Holesize T prefixes are mixed or repeated",
        ),
        (
            vec![hs("T01", 1, 1), hs("T01", 2, 1)],
            "",
            two_sections,
            "Holesize T prefixes are mixed or repeated",
        ),
        (
            vec![hs("  ", 1, 1), hs("  ", 2, 1)],
            "T01C.012\n",
            two_sections,
            "tools are defined (T<n>C…) but the Holesize lines carry no T prefix",
        ),
        (
            vec![hs("  ", 1, 1), hs("  ", 2, 1)],
            "",
            "X1000Y1000\nX2000Y1000\n",
            "1 M00 sections contain holes but 2 Holesize lines are given",
        ),
        (
            vec![hs("  ", 1, 1)],
            "",
            "X500Y500\nX1000Y1000G85X2000Y1000\n",
            "the file has G85 slots or M15 routes",
        ),
    ];
    for (holesizes, header, body, expected) in cases {
        let refs: Vec<&str> = holesizes.iter().map(String::as_str).collect();
        let file = m00_source(&refs, header, body);
        let (_, diags) = run(&file, &[]);
        let c = section_candidate(&diags);
        assert!(
            evidence_details(c).iter().any(|d| d.contains(expected)),
            "{expected}: {:?}",
            evidence_details(c)
        );
        assert!(
            !codes(&diags).contains(&"excellon_tools_inferred_from_sections"),
            "{expected}"
        );
    }
}

#[test]
fn m00_guard_rejects_untrusted_pre_count() {
    // 预计数中有孔数不可信的语句（不展开的 R、M97、M25、钻孔模式的 A / I / J 行）时，“每段孔数等于
    // Quantity”无法成立：不归属，tool_change_missing 附原因（COR-002）
    let hs = |index: u32, quantity: u32| {
        format!(
            "   Holesize {index}. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = {quantity}"
        )
    };
    let untrusted = "excellon_hit_count_untrusted";
    let cases: [(u32, &str, &str); 5] = [
        (
            1,
            "R3X0100\nX001000Y001000\nM00\nX002000Y002000\n",
            untrusted,
        ),
        (
            1,
            "X001000Y001000\nR0X0100\nM00\nX002000Y002000\n",
            untrusted,
        ),
        (
            1,
            "X001000Y001000\nM97,ABC\nM00\nX002000Y002000\n",
            untrusted,
        ),
        (1, "X001000Y001000\nM25\nM00\nX002000Y002000\n", untrusted),
        (
            2,
            "X001000Y001000\nX002000Y001000\nX002500Y001000A001000\nM00\nX003000Y001000\n",
            "excellon_slot_unsupported",
        ),
    ];
    for (first_quantity, body, code) in cases {
        let holesizes = [hs(1, first_quantity), hs(2, 1)];
        let refs: Vec<&str> = holesizes.iter().map(String::as_str).collect();
        let file = m00_source(&refs, "", body);
        let (doc, diags) = run(&file, &[]);
        assert!(
            !codes(&diags).contains(&"excellon_tools_inferred_from_sections"),
            "{body}"
        );
        let c = section_candidate(&diags);
        let expected = format!("m00_sections: {code} ");
        assert!(
            evidence_details(c).iter().any(|d| d.starts_with(&expected)),
            "{body}: {:?}",
            evidence_details(c)
        );
        assert!(!doc.counts_trusted, "{body}");
        assert!(doc.hits.is_blocked(), "{body}");
    }
}

#[test]
fn m00_guard_tool_selection_attaches_reason() {
    let file = source(
        "m00-select.drl",
        b"M48\n;T01 Holesize 1. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 2\nINCH,TZ\nT01C.012\n%\nX1000Y1000\nT01\nX2000Y1000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let c = section_candidate(&diags);
    assert_eq!(
        evidence_details(c),
        ["m00_sections: the file selects tools (T<n>), so holes are not assigned by M00 sections"]
    );
    assert_eq!(
        c.evidence[0].provenance.span.as_ref().map(|s| s.line),
        Some(7)
    );
    assert!(!codes(&diags).contains(&"excellon_tools_inferred_from_sections"));
    assert_eq!(hit_counts(&doc), [(1, 1)]);
    assert!(!doc.counts_trusted);
}

#[test]
fn m00_guard_inline_tool_definition_counts_as_selection() {
    // 体中的内联定义 T<n>C… 同时选刀：与 T<n> 一样不按 M00 分段归属（有 T 前缀时 G4 不兜底）
    let file = source(
        "m00-inline.drl",
        b"M48\n;T01 Holesize 1. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\n;T02 Holesize 2. = 20.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1\nINCH,TZ\n%\nX1000Y1000\nM00\nT02C.020\nX2000Y1000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let c = section_candidate(&diags);
    assert_eq!(
        evidence_details(c),
        ["m00_sections: the file selects tools (T<n>), so holes are not assigned by M00 sections"]
    );
    assert_eq!(
        c.evidence[0].provenance.span.as_ref().map(|s| s.line),
        Some(8)
    );
    assert!(!codes(&diags).contains(&"excellon_tools_inferred_from_sections"));
    assert_eq!(hit_counts(&doc), [(2, 1)]);
    assert!(!doc.counts_trusted);
}

#[test]
fn m00_single_section_without_pause() {
    let file = source(
        "m00-single.drl",
        b"M48\n;   Holesize 1. = 12.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 2\nINCH,TZ\n%\nX1000Y1000\nX2000Y1000\nM30\n",
    );
    let (doc, diags) = run(&file, &[]);
    let info = only(&diags, "excellon_tools_inferred_from_sections");
    assert_eq!(info.severity, Severity::Info);
    assert_eq!(info.spans.iter().map(|s| s.line).collect::<Vec<_>>(), [2]);
    assert!(!codes(&diags).contains(&"excellon_tool_change_missing"));
    assert_eq!(hit_counts(&doc), [(1, 2)]);
    assert!(doc.counts_trusted);
}

#[test]
fn tool_change_missing_without_holesize_has_no_candidate() {
    let file = source(
        "m00-plain.drl",
        b"M48\nMETRIC\n%\nX1.0Y1.0\nM00\nX2.0Y1.0\nM30\n",
    );
    let (_, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_tool_change_missing");
    assert!(diag.candidates.is_empty());
    assert!(!codes(&diags).contains(&"excellon_tools_inferred_from_sections"));
}

#[test]
fn allegro_headless_parses_with_sections() {
    let file = excellon("allegro-headless.drl");
    let (doc, diags) = run(&file, &[]);
    assert_eq!(hit_counts(&doc), [(1, 3), (2, 2), (3, 1)]);
    assert!(doc.counts_trusted);
    let diag = only(&diags, "excellon_format_undeclared");
    assert_eq!(
        diag.candidates.iter().map(reading).collect::<Vec<_>>(),
        [
            "inch,tz,2:5",
            "inch,tz,2:6",
            "metric,tz,4:4",
            "metric,lz,4:4",
            "metric,tz,2:5"
        ]
    );
    assert_eq!(
        candidate(diag, "inch,tz,2:5").confidence,
        Confidence::Medium
    );
    assert_eq!(
        candidate(diag, "metric,tz,2:5").confidence,
        Confidence::Medium
    );
    assert!(diag.candidates.iter().all(|c| !c.recommended));

    let ovr = file_override("excellon_format", &file.path, "metric,tz,2:5");
    let (doc, _) = run(&file, &[ovr]);
    let diameters: Vec<ResultValue<Nm>> = doc.tools.values().map(|t| t.diameter.clone()).collect();
    assert_eq!(
        diameters,
        [
            ResultValue::Known(Nm(300_000)),
            ResultValue::Known(Nm(800_000)),
            ResultValue::Known(Nm(3_000_000))
        ]
    );
    assert_eq!(
        points(&doc)[..3],
        [
            pt(11_250_000, 22_500_000),
            pt(11_750_000, 22_500_000),
            pt(12_250_000, 22_500_000)
        ]
    );
}

#[test]
fn allegro_comment_values_not_echoed() {
    for (name, value) in [
        ("allegro-headless.drl", "metric,tz,2:5"),
        ("allegro-m00-holesize.drl", "inch,tz,2:4"),
        ("allegro-repeat-fixed.drl", "inch,tz,2:5"),
        ("allegro-m00-quantity-mismatch.drl", "inch,tz,2:4"),
    ] {
        let file = excellon(name);
        let ovr = file_override("excellon_format", &file.path, value);
        for overrides in [&[][..], &[ovr][..]] {
            let (doc, diags) = run(&file, overrides);
            let text = format!("{doc:?}{diags:?}");
            assert!(!text.contains("demo-board"), "{name}");
            assert!(!text.contains("Tolerance"), "{name}");
        }
    }
}

#[test]
fn sidecar_hint_is_evidence_only() {
    let nc_param = source(
        "pkg/nc_param.txt",
        b"INTEGER-PLACES 2\nDECIMAL-PLACES 4\nSUPPRESS-LEAD-ZEROES\nENGLISH\n",
    );
    let drill = fixture(HEADLESS);
    let found = hints_from_package(&[&nc_param, &drill]);
    let hints: Vec<FormatHint> = found.iter().map(|(_, hint)| hint.clone()).collect();
    assert_eq!(
        found
            .iter()
            .map(|(path, _)| path.as_str())
            .collect::<Vec<_>>(),
        ["pkg/nc_param.txt"]
    );
    assert_eq!(
        hints,
        [FormatHint {
            source: Source::Sidecar,
            detail: "sidecar:pkg/nc_param.txt".to_owned(),
            unit: Some(LengthUnit::Inch),
            zeros: Some(ZeroMode::Tz),
            digits: Some((2, 4)),
        }]
    );

    let (mut doc, mut diags) = run(&drill, &[]);
    apply_hints(&mut doc, &mut diags, &hints);
    assert_eq!(doc.hints, hints);
    let diag = only(&diags, "excellon_format_undeclared");
    assert!(diag.chosen.is_none());
    assert!(!diag.affected_outputs.is_empty());
    assert!(doc.hits.is_blocked());
    assert!(doc.format.is_blocked());
    let supported = candidate(diag, "inch,tz,2:4");
    assert!(supported
        .evidence
        .iter()
        .any(|e| e.provenance.source == Source::Sidecar && e.stance == Stance::Supports));
    let contradicted = candidate(diag, "metric,tz,3:3");
    assert!(contradicted
        .evidence
        .iter()
        .any(|e| e.provenance.source == Source::Sidecar && e.stance == Stance::Contradicts));
    assert!(supported.confidence < contradicted.confidence);
}

#[test]
fn geometry_rerank_changes_confidence_only() {
    let file = fixture(HEADLESS);
    let (doc, mut diags) = run(&file, &[]);
    // inch,tz,2:4 解码出的 5 个孔位
    let pads = [
        pt(31_750_000, 44_450_000),
        pt(38_100_000, 44_450_000),
        pt(44_450_000, 44_450_000),
        pt(50_800_000, 25_400_000),
        pt(50_800_000, 31_750_000),
    ];
    let outline = BBox {
        min: pt(0, 0),
        max: pt(60_000_000, 50_000_000),
    };
    let before = diags.clone();
    rerank_with_geometry(&file, &[], &mut diags, None, &pads);
    assert_eq!(diags, before, "no outline, no change");
    rerank_with_geometry(&file, &[], &mut diags, Some(outline), &pads);

    let diag = only(&diags, "excellon_format_undeclared");
    assert!(diag.chosen.is_none());
    assert_eq!(diag.affected_outputs, before[0].affected_outputs);
    let best = candidate(diag, "inch,tz,2:4");
    assert_eq!(best.confidence, Confidence::High);
    assert!(best.recommended);
    assert_eq!(diag.candidates.iter().filter(|c| c.recommended).count(), 1);
    assert!(best.evidence.iter().any(|e| {
        e.provenance.source == Source::GeometryEvidence
            && e.provenance.detail.as_deref() == Some("inside_outline=1000‰ on_pad=1000‰")
    }));
    // 只改候选：interpretation、consequence、DrillDoc 都不变
    assert_eq!(
        diag.candidates
            .iter()
            .map(|c| (&c.interpretation, &c.consequence))
            .collect::<Vec<_>>(),
        before[0]
            .candidates
            .iter()
            .map(|c| (&c.interpretation, &c.consequence))
            .collect::<Vec<_>>()
    );
    assert!(doc.hits.is_blocked());
}

#[test]
fn chosen_never_from_hint_or_geometry() {
    let dir = fixture_dir().join("handwritten/excellon");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("fixture dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with(".drl"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 24);
    let mut files: Vec<SourceFile> = names.iter().map(|name| excellon(name)).collect();
    files.push(fixture(HEADLESS));
    let nc_param = source(
        "nc_param.txt",
        b"INTEGER-PLACES 2\nDECIMAL-PLACES 4\nSUPPRESS-LEAD-ZEROES\nENGLISH\n",
    );
    let hints: Vec<FormatHint> = hints_from_package(&[&nc_param])
        .into_iter()
        .map(|(_, hint)| hint)
        .collect();
    let outline = BBox {
        min: pt(-1_000_000_000, -1_000_000_000),
        max: pt(1_000_000_000, 1_000_000_000),
    };
    let declared = [
        Source::StandardHeader,
        Source::XncAttribute,
        Source::GeneratorComment,
        Source::UserOverride,
    ];
    let mut checked = 0;
    for file in &files {
        let (mut doc, mut diags) = run(file, &[]);
        // 旁路提示与几何印证都不能填 chosen
        apply_hints(&mut doc, &mut diags, &hints);
        rerank_with_geometry(file, &[], &mut diags, Some(outline), &[]);
        for diag in &diags {
            if let Some(chosen) = &diag.chosen {
                assert!(
                    declared.contains(&chosen.source),
                    "{}: {} chosen from {:?}",
                    file.path,
                    diag.code.as_str(),
                    chosen.source
                );
            }
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn comment_structured_extraction() {
    let text = "M48\n\
                ; #@! TF.FileFunction,MixedPlating,1,2\n\
                ;FILE_FORMAT=3:3\n\
                ;Layer_Color=9474304\n\
                ;T01 Holesize 1. = 0.800000 Tolerance = +0.050000/-0.050000 NON_PLATED MM Quantity = 1\n\
                METRIC,TZ\n\
                T01C0.800\n\
                ;TYPE=PLATED\n\
                T02C1.000\n\
                ;free text with Gerber-like tail *%\n\
                %\n\
                T01\n\
                X10000Y10000\n\
                T02\n\
                X20000Y10000\n\
                M30\n";
    let file = source("mixed.drl", text.as_bytes());
    let (doc, diags) = run(&file, &[]);
    // 其他 `;` 注释不产生诊断
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(
        doc.file_attrs,
        [FileAttribute {
            name: ".FileFunction".to_owned(),
            fields: vec!["MixedPlating".to_owned(), "1".to_owned(), "2".to_owned()],
            source: Source::XncAttribute,
            pos: doc.file_attrs[0].pos,
        }]
    );
    assert_eq!(doc.file_attrs[0].pos.line, 2);
    assert!(doc.format_provenance.iter().any(|p| {
        p.source == Source::GeneratorComment
            && p.detail.as_deref() == Some("digits=3:3")
            && p.span.as_ref().map(|s| s.line) == Some(3)
    }));
    let t1 = &doc.tools[&1].plating;
    assert_eq!(
        (t1.value, t1.source, t1.detail.as_deref()),
        (
            Plating::NonPlated,
            Some(Source::GeneratorComment),
            Some("allegro:Holesize")
        )
    );
    let t2 = &doc.tools[&2].plating;
    assert_eq!(
        (t2.value, t2.source, t2.detail.as_deref()),
        (
            Plating::Plated,
            Some(Source::GeneratorComment),
            Some("altium:TYPE")
        )
    );
    assert_eq!(
        points(&doc),
        [pt(10_000_000, 10_000_000), pt(20_000_000, 10_000_000)]
    );
}

#[test]
fn coordinates_and_spans_exact() {
    let mut files: Vec<SourceFile> = [
        "altium-lz-file-format.drl",
        "eagle-tz-suffix.drl",
        "kicad4-tz-decimal.drl",
        "unit-switch.drl",
    ]
    .iter()
    .map(|name| excellon(name))
    .collect();
    files.push(source(
        "crlf.drl",
        b"M48\r\nMETRIC\r\nT1C0.800\r\n%\r\nT1\r\n  X1.0Y2.0  \r\nX3.0Y4.0 ; note\r\nM30\r\n",
    ));
    for file in &files {
        let (doc, _) = run(file, &[]);
        let text = std::str::from_utf8(&file.bytes).expect("utf-8 fixture");
        let lines: Vec<&str> = text.lines().collect();
        let hits = known(&doc.hits);
        assert!(!hits.is_empty(), "{}", file.path);
        for hit in hits {
            let slice = &text[usize_of(hit.pos.byte_start)..usize_of(hit.pos.byte_end)];
            let line = lines[usize::try_from(hit.pos.line).expect("line") - 1];
            // 坐标行本身：不含行尾换行、首尾空白与行尾注释
            assert_eq!(slice, line.split(';').next().unwrap_or_default().trim());
            assert!(!slice.contains(['\n', '\r']));
            assert_eq!(
                usize::try_from(hit.pos.col).expect("col"),
                line.find(slice).expect("slice in line") + 1
            );
        }
    }
}

#[test]
fn end_missing_warning() {
    let file = source("no-m30.drl", b"M48\nMETRIC\nT1C0.800\n%\nT1\nX1.0Y1.0\n");
    let (doc, diags) = run(&file, &[]);
    let diag = only(&diags, "excellon_end_missing");
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(usize_of(diag.spans[0].byte_start), file.bytes.len());
    // 已读到的孔位照常给出，只是孔数不可信；没有孔、没有刀具的文件也一样
    assert_eq!(points(&doc), [pt(1_000_000, 1_000_000)]);
    assert!(!doc.counts_trusted);
    for (text, trusted) in [
        ("M48\nMETRIC\nT1C0.800\n%\n", false),
        ("M48\nMETRIC\n%\n", false),
        ("M48\nMETRIC\nT1C0.800\n%\nM30\n", true),
        (
            "M48\nMETRIC\nT1C0.800\n%\nT1\nX1.0Y1.0\nM30\n; note\n",
            true,
        ),
    ] {
        let (doc, _) = run(&source("end.drl", text.as_bytes()), &[]);
        assert_eq!(doc.counts_trusted, trusted, "{text:?}");
    }
}

#[test]
fn format_comment_with_space_after_semicolon() {
    // KiCad 源码写 `; FORMAT={`（分号后有空格），fixture 写 `;FORMAT=`，两种都识别
    let text = "M48\n; FORMAT={3:3/ absolute / metric / suppress leading zeros}\nT1C0.800\n%\nT1\n\
                X12500Y5000\nM30\n";
    let (doc, diags) = run(&source("kicad-space.drl", text.as_bytes()), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(
        *known(&doc.format),
        ExcellonFormat {
            unit: LengthUnit::Mm,
            number: NumberFormat::Fixed {
                zeros: ZeroMode::Tz,
                int_digits: 3,
                dec_digits: 3,
            },
        }
    );
    assert!(doc
        .format_provenance
        .iter()
        .all(|p| p.source == Source::GeneratorComment));
    assert_eq!(points(&doc), [pt(12_500_000, 5_000_000)]);
}

fn attribute(name: &str, fields: &[&str]) -> Attribute {
    Attribute {
        name: name.to_owned(),
        fields: fields.iter().map(|f| (*f).to_owned()).collect(),
        undecodable: false,
    }
}

#[test]
fn xnc_tool_attributes_keep_raw_values() {
    // TA.DrillTolerance 原值保留（不进 measure / audit）；TD.<name> 只删除该项
    let text = "M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\n\
                ; #@! TA.DrillTolerance,0.05,0.05\nT1C0.300\n; #@! TD.DrillTolerance\nT2C0.400\n%\n\
                T1\nX1.0Y1.0\nT2\nX2.0Y2.0\nM30\n";
    let (doc, diags) = run(&source("xnc-ta.drl", text.as_bytes()), &[]);
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(
        doc.tools[&1].attrs,
        [
            attribute(".AperFunction", &["Plated", "PTH", "ViaDrill"]),
            attribute(".DrillTolerance", &["0.05", "0.05"]),
        ]
    );
    assert_eq!(doc.tools[&1].function, Some(DrillFunction::Via));
    assert_eq!(
        doc.tools[&2].attrs,
        [attribute(".AperFunction", &["Plated", "PTH", "ViaDrill"])]
    );
    assert_eq!(doc.tools[&2].function, Some(DrillFunction::Via));
}

#[test]
fn xnc_object_attribute_is_ignored_with_warning() {
    let plain = "M48\nMETRIC\nT1C0.300\n%\nT1\nX1.0Y1.0\nX2.0Y2.0\nM30\n";
    let with_to = "M48\nMETRIC\nT1C0.300\n%\nT1\n; #@! TO.N,GND\nX1.0Y1.0\nX2.0Y2.0\nM30\n";
    let (base, base_diags) = run(&source("plain.drl", plain.as_bytes()), &[]);
    assert!(base_diags.is_empty(), "{:?}", codes(&base_diags));
    let (doc, diags) = run(&source("xnc-to.drl", with_to.as_bytes()), &[]);
    assert_eq!(codes(&diags), ["excellon_object_attribute_ignored"]);
    let diag = only(&diags, "excellon_object_attribute_ignored");
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(diag.spans[0].line, 6);
    // 孔位与 tool 不受影响（源码位置随插入的注释行后移）
    assert_eq!(points(&doc), points(&base));
    assert_eq!(doc.counts, base.counts);
    assert_eq!(doc.tools.len(), 1);
    assert_eq!(doc.tools[&1].diameter, base.tools[&1].diameter);
    assert!(doc.tools[&1].attrs.is_empty());
}

/// QX2-002：被测 XNC 注释放在 M48 头中、tool 定义之前。
fn xnc_comment_source(comments: &[&str]) -> SourceFile {
    let mut text = String::from("M48\nMETRIC,TZ\n");
    for comment in comments {
        text.push_str(&format!("; #@! {comment}\n"));
    }
    text.push_str("T1C0.300\n%\nT1\nX1.0Y1.0\nM30\n");
    source("xnc-name.drl", text.as_bytes())
}

#[test]
fn xnc_invalid_ta_name_is_ignored_with_warning() {
    let (doc, diags) = run(
        &xnc_comment_source(&["TA.Owner someone@example.invalid,x"]),
        &[],
    );
    let diag = only(&diags, "excellon_attribute_name_invalid");
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(diag.spans[0].line, 3);
    assert!(
        !diag.message.contains("someone@example.invalid"),
        "{}",
        diag.message
    );
    assert!(!diag.message.contains("Owner someone"), "{}", diag.message);
    assert!(
        !doc.tools[&1]
            .attrs
            .iter()
            .any(|a| a.name.starts_with(".Owner")),
        "{:?}",
        doc.tools[&1].attrs
    );
}

#[test]
fn xnc_invalid_to_name_message_has_no_raw_name() {
    let (_, diags) = run(&xnc_comment_source(&["TO.C:\\Users\\placeholder,1"]), &[]);
    let diag = only(&diags, "excellon_attribute_name_invalid");
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(diag.spans[0].line, 3);
    assert!(
        !codes(&diags).contains(&"excellon_object_attribute_ignored"),
        "{:?}",
        codes(&diags)
    );
    for d in &diags {
        assert!(!d.message.contains("placeholder"), "{}", d.message);
        assert!(!d.message.contains("Users"), "{}", d.message);
    }
}

#[test]
fn xnc_valid_names_are_unchanged() {
    let (doc, diags) = run(
        &xnc_comment_source(&["TA.AperFunction,Plated,PTH,ViaDrill", "TO.N,GND"]),
        &[],
    );
    assert!(
        !codes(&diags).contains(&"excellon_attribute_name_invalid"),
        "{:?}",
        codes(&diags)
    );
    let diag = only(&diags, "excellon_object_attribute_ignored");
    assert_eq!(
        diag.message,
        "XNC object attribute TO.N is not supported and is ignored; drill holes carry no net, \
         component or pin attributes"
    );
    assert_eq!(doc.tools[&1].plating.value, Plating::Plated);
}
