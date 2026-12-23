//! Excellon：generated / packages / negative fixture 的端到端解析、Importer 接入与确定性。
//! 所有者：TASK-011

use std::fs;
use std::path::PathBuf;

use copperlens_formats::excellon::{parse, ExcellonImporter};
use copperlens_formats::importer::Importer;
use copperlens_model::diag::{Diagnostic, Severity};
use copperlens_model::drill::{DrillDoc, Plating};
use copperlens_model::source::{FormatKind, NameEncoding, Source, SourceFile, SourceFileId};

const HEADLESS: &str = "handwritten/negative/excellon-headless.drl";

const PACKAGE_DRILLS: [&str; 4] = [
    "generated/packages/kicad-style/board-PTH.drl",
    "generated/packages/kicad-style/board-NPTH.drl",
    "generated/packages/altium-style/board.TXT",
    "generated/packages/eagle-style/board.drd",
];

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(rel: &str) -> SourceFile {
    let path = fixture_dir().join(rel);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    SourceFile {
        id: SourceFileId(0),
        path: rel.to_owned(),
        raw_name: rel.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes,
        format: Some(FormatKind::Excellon),
    }
}

/// 某个 fixture 目录下指定扩展名的文件（相对 fixtures/，按名称排序）。
fn listed(dir: &str, extension: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(fixture_dir().join(dir))
        .unwrap_or_else(|e| panic!("read_dir {dir}: {e}"))
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with(extension))
        .map(|name| format!("{dir}/{name}"))
        .collect();
    names.sort();
    names
}

fn run(file: &SourceFile) -> (DrillDoc, Vec<Diagnostic>) {
    let (doc, diags) = parse(file, &[]);
    (doc.expect("parse always returns a DrillDoc"), diags)
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

#[test]
fn generated_excellon_fixtures_parse_clean() {
    let rels = listed("generated/excellon", ".drl");
    assert_eq!(rels.len(), 4, "{rels:?}");
    for rel in &rels {
        let (doc, diags) = run(&fixture(rel));
        assert!(
            doc.format.known().is_some(),
            "{rel}: format {:?}",
            doc.format
        );
        assert!(
            diags
                .iter()
                .all(|d| !matches!(d.severity, Severity::Error | Severity::Ambiguous)),
            "{rel}: {:?}",
            codes(&diags)
        );
        assert!(doc.hits.known().is_some(), "{rel}");
        let hits: u64 = doc.counts.values().map(|c| c.hits).sum();
        assert!(hits > 0, "{rel}");
    }
}

#[test]
fn package_drills_parse() {
    let mut total = 0;
    for rel in PACKAGE_DRILLS {
        let (doc, diags) = run(&fixture(rel));
        assert!(
            doc.format.known().is_some(),
            "{rel}: format {:?}",
            doc.format
        );
        assert!(
            diags
                .iter()
                .all(|d| !matches!(d.severity, Severity::Error | Severity::Ambiguous)),
            "{rel}: {:?}",
            codes(&diags)
        );
        let hits: u64 = doc.counts.values().map(|c| c.hits).sum();
        assert!(hits > 0, "{rel}");
        assert_eq!(
            doc.hits
                .known()
                .map(|h| u64::try_from(h.len()).expect("len")),
            Some(hits),
            "{rel}"
        );
        total += hits;
    }
    assert!(total > 0);

    // 镀铜来源：KiCad 的 XNC 文件属性、Altium 的 ;TYPE= 段
    let (pth, _) = run(&fixture(PACKAGE_DRILLS[0]));
    assert!(pth
        .tools
        .values()
        .all(|t| t.plating.value == Plating::Plated
            && t.plating.source == Some(Source::XncAttribute)));
    let (npth, _) = run(&fixture(PACKAGE_DRILLS[1]));
    assert!(npth
        .tools
        .values()
        .all(|t| t.plating.value == Plating::NonPlated));
    let (altium, _) = run(&fixture(PACKAGE_DRILLS[2]));
    assert_eq!(altium.tools[&3].plating.value, Plating::NonPlated);
    assert_eq!(altium.tools[&1].plating.value, Plating::Plated);
}

#[test]
fn negative_headless_fixture_blocked() {
    let (doc, diags) = run(&fixture(HEADLESS));
    assert_eq!(codes(&diags), ["excellon_format_undeclared"]);
    let ambiguous: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| d.severity == Severity::Ambiguous)
        .collect();
    assert_eq!(ambiguous.len(), 1);
    assert!(ambiguous[0].chosen.is_none());
    assert!(doc.format.is_blocked());
    assert!(doc.hits.is_blocked());
    assert!(doc.slots.is_blocked());
}

#[test]
fn importer_kind_and_sniff() {
    assert_eq!(ExcellonImporter::KIND, FormatKind::Excellon);
    for rel in [
        "generated/excellon/metric-tz-header.drl",
        "generated/excellon/kicad-style-x2comment.drl",
        HEADLESS,
        "handwritten/excellon/allegro-headless.drl",
    ] {
        assert!(ExcellonImporter::sniff(&fixture(rel).bytes), "{rel}");
    }
    for rel in [
        "generated/packages/kicad-style/board-F_Cu.gbr",
        "handwritten/negative/gerber-missing-fs.gbr",
    ] {
        assert!(!ExcellonImporter::sniff(&fixture(rel).bytes), "{rel}");
    }
    // import 委托 parse
    let file = fixture("generated/excellon/metric-tz-header.drl");
    assert_eq!(ExcellonImporter::import(&file, &[]), parse(&file, &[]));
}

#[test]
fn parse_is_deterministic() {
    let mut rels = listed("handwritten/excellon", ".drl");
    rels.extend(listed("generated/excellon", ".drl"));
    rels.extend(PACKAGE_DRILLS.iter().map(|rel| (*rel).to_owned()));
    rels.push(HEADLESS.to_owned());
    assert!(rels.len() >= 33, "{rels:?}");
    for rel in &rels {
        let file = fixture(rel);
        let first = format!("{:?}", parse(&file, &[]));
        let second = format!("{:?}", parse(&file, &[]));
        assert_eq!(first, second, "{rel}");
    }
}
