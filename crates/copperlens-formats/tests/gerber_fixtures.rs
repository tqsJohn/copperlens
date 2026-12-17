//! Gerber 解析器：TASK-007 的既有样例（generated/gerber、generated/packages、handwritten/negative、
//! handwritten/gerber-encoding）与 Importer 接入。所有者：TASK-010

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_formats::gerber::{parse, GerberImporter};
use copperlens_formats::importer::Importer;
use copperlens_model::diag::{Diagnostic, Severity};
use copperlens_model::graphics::GerberDoc;
use copperlens_model::source::{FormatKind, NameEncoding, Source, SourceFile, SourceFileId};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn source(path: &str, bytes: Vec<u8>) -> SourceFile {
    SourceFile {
        id: SourceFileId(0),
        path: path.to_owned(),
        raw_name: path.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes,
        format: Some(FormatKind::Gerber),
    }
}

fn fixture(rel: &str) -> SourceFile {
    let path = fixtures_dir().join(rel);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    source(rel, bytes)
}

/// set 目录下按名称排序的文件（不含 MANIFEST.tsv），返回相对 fixtures/ 的路径。
fn files_in(set: &str) -> Vec<String> {
    let dir = fixtures_dir().join(set);
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name != "MANIFEST.tsv")
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| format!("{set}/{name}"))
        .collect()
}

fn run(file: &SourceFile) -> (GerberDoc, Vec<Diagnostic>) {
    let (doc, diags) = parse(file, &[]);
    (doc.expect("parse always returns a document"), diags)
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

/// error / ambiguous / degraded 诊断。
fn serious(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags
        .iter()
        .filter(|d| {
            matches!(
                d.severity,
                Severity::Error | Severity::Ambiguous | Severity::Degraded
            )
        })
        .map(|d| d.code.as_str())
        .collect()
}

#[test]
fn generated_gerber_fixtures_parse_clean() {
    let files = files_in("generated/gerber");
    assert_eq!(files.len(), 7, "{files:?}");
    for rel in files {
        let (doc, diags) = run(&fixture(&rel));
        assert!(serious(&diags).is_empty(), "{rel}: {:?}", codes(&diags));
        let stream = doc
            .geometry
            .known()
            .unwrap_or_else(|| panic!("{rel}: geometry is blocked"));
        assert!(!stream.objects.is_empty(), "{rel}");
        assert!(
            doc.format.known().is_some() && doc.units.known().is_some(),
            "{rel}"
        );
    }
}

#[test]
fn package_gerbers_parse_with_x2_source() {
    let mut gerbers = 0;
    for set in [
        "generated/packages/kicad-style",
        "generated/packages/altium-style",
        "generated/packages/eagle-style",
    ] {
        for rel in files_in(set) {
            let file = fixture(&rel);
            if GerberImporter::sniff(&file.bytes) {
                gerbers += 1;
                let (doc, diags) = run(&file);
                assert!(serious(&diags).is_empty(), "{rel}: {:?}", codes(&diags));
                assert!(doc.geometry.known().is_some(), "{rel}: geometry is blocked");
            }
        }
    }
    assert_eq!(gerbers, 16);

    let (doc, _) = run(&fixture("generated/packages/kicad-style/board-F_Cu.gbr"));
    let function = doc
        .file_attrs
        .iter()
        .find(|a| a.name == ".FileFunction")
        .expect(".FileFunction");
    assert_eq!(function.fields, ["Copper", "L1", "Top"]);
    assert_eq!(function.source, Source::X2Attribute);

    let (doc, _) = run(&fixture("generated/packages/eagle-style/board.cmp"));
    let part = doc
        .file_attrs
        .iter()
        .find(|a| a.name == ".Part")
        .expect(".Part");
    assert_eq!(part.source, Source::X2Comment);
}

#[test]
fn negative_fixtures_expected_codes() {
    for (name, code) in [
        ("gerber-missing-fs.gbr", "gerber_fs_missing"),
        ("gerber-missing-mo.gbr", "gerber_mo_missing"),
        ("gerber-ipneg.gbr", "gerber_image_polarity_negative"),
        ("gerber-invalid-region.gbr", "gerber_region_invalid"),
    ] {
        let rel = format!("handwritten/negative/{name}");
        let (_, diags) = run(&fixture(&rel));
        assert_eq!(codes(&diags), [code], "{rel}");
    }
}

#[test]
fn encoding_fixtures_parse() {
    let files = files_in("handwritten/gerber-encoding");
    assert_eq!(files.len(), 4, "{files:?}");
    for rel in files {
        let (doc, diags) = run(&fixture(&rel));
        assert!(
            diags.iter().all(|d| d.severity != Severity::Error),
            "{rel}: {:?}",
            codes(&diags)
        );
        let stream = doc
            .geometry
            .known()
            .unwrap_or_else(|| panic!("{rel}: geometry is blocked"));
        assert!(!stream.objects.is_empty(), "{rel}");
    }
}

#[test]
fn importer_kind_and_sniff() {
    assert_eq!(GerberImporter::KIND, FormatKind::Gerber);
    let gerber = fixture("generated/gerber/x2-copper-top-mm.gbr");
    assert!(GerberImporter::sniff(&gerber.bytes));
    let drill = fs::read(fixtures_dir().join(Path::new("generated/excellon/metric-tz-header.drl")))
        .expect("read drill fixture");
    assert!(!GerberImporter::sniff(&drill));
    // import 委托 parse
    let (doc, diags) = GerberImporter::import(&gerber, &[]);
    assert_eq!((doc, diags), parse(&gerber, &[]));
}

#[test]
fn parse_is_deterministic() {
    for rel in [
        "generated/packages/kicad-style/board-F_Cu.gbr",
        "handwritten/gerber/attr-snapshot.gbr",
        "handwritten/negative/gerber-missing-fs.gbr",
    ] {
        let file = fixture(rel);
        let first = format!("{:?}", parse(&file, &[]));
        let second = format!("{:?}", parse(&file, &[]));
        assert_eq!(first, second, "{rel}");
    }
}
