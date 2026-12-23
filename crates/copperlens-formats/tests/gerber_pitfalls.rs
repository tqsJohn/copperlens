//! Gerber 解析器：PITFALLS §1 G1–G22 / SUMMARY §7 每条陷阱一个测试。所有者：TASK-010
//!
//! 样例来自 fixtures/handwritten/gerber/、fixtures/handwritten/negative/ 与 fixtures/generated/gerber/，
//! 其余用内存中的 SourceFile。

use std::fs;
use std::path::PathBuf;

use copperlens_formats::gerber::parse;
use copperlens_model::aperture::{ApertureDef, MacroExpr, MacroStatement};
use copperlens_model::attrs::{AttrSetId, Attribute};
use copperlens_model::decimal::{Decimal, LengthUnit};
use copperlens_model::diag::{DiagId, Diagnostic, Severity};
use copperlens_model::graphics::{
    ArcDir, CoordFormat, DCode, FilePolarity, GerberDoc, GerberHeader, GraphicsObject,
    GraphicsStream, ImagePolarity, Notation, ObjectKind, RegionValidity, SrcPos, ZeroOmission,
};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{
    FileOverride, FormatKind, NameEncoding, Source, SourceFile, SourceFileId,
};

/// 内存样本的公共文件头：LAX46Y46、mm、D10 圆形 aperture。
const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.5*%\n";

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

fn fixture(rel: &str) -> SourceFile {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    source(rel, &bytes)
}

fn run_with(file: &SourceFile, overrides: &[(&str, &str)]) -> (GerberDoc, Vec<Diagnostic>) {
    let overrides: Vec<FileOverride> = overrides
        .iter()
        .map(|(arg, value)| FileOverride {
            file: file.path.clone(),
            arg: (*arg).to_owned(),
            value: (*value).to_owned(),
        })
        .collect();
    let (doc, diags) = parse(file, &overrides);
    (doc.expect("parse always returns a document"), diags)
}

fn run(file: &SourceFile) -> (GerberDoc, Vec<Diagnostic>) {
    run_with(file, &[])
}

fn mem(text: &str) -> (GerberDoc, Vec<Diagnostic>) {
    run(&source("mem.gbr", text.as_bytes()))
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

fn resolve_args(d: &Diagnostic) -> Vec<&str> {
    d.resolve_with.iter().map(|r| r.arg.as_str()).collect()
}

fn interpretations<'a>(d: &'a Diagnostic, key: &str) -> Vec<&'a str> {
    d.candidates
        .iter()
        .map(|c| c.interpretation[key].as_str())
        .collect()
}

fn blocked<T: std::fmt::Debug>(value: &ResultValue<T>) -> &[DiagId] {
    match value {
        ResultValue::Blocked(ids) => ids,
        ResultValue::Known(v) => panic!("expected Blocked, got Known({v:?})"),
    }
}

fn geometry(doc: &GerberDoc) -> &GraphicsStream {
    match &doc.geometry {
        ResultValue::Known(stream) => stream,
        ResultValue::Blocked(ids) => panic!("geometry is blocked by {ids:?}"),
    }
}

/// SrcPos 覆盖的原文。
fn text_at(file: &SourceFile, pos: SrcPos) -> &str {
    let range = usize::try_from(pos.byte_start).expect("start")
        ..usize::try_from(pos.byte_end).expect("end");
    std::str::from_utf8(&file.bytes[range]).expect("ASCII span")
}

/// 诊断首个 span 覆盖的原文。
fn diag_text<'a>(file: &'a SourceFile, d: &Diagnostic) -> &'a str {
    let span = &d.spans[0];
    let range = usize::try_from(span.byte_start).expect("start")
        ..usize::try_from(span.byte_end).expect("end");
    std::str::from_utf8(&file.bytes[range]).expect("ASCII span")
}

fn p(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

fn dec(mantissa: i128, scale: u32) -> Decimal {
    Decimal { mantissa, scale }
}

fn flash_at(object: &GraphicsObject) -> Point {
    match object.kind {
        ObjectKind::Flash { at, .. } => at,
        ref other => panic!("expected a flash, got {other:?}"),
    }
}

fn attrs_of(doc: &GerberDoc, id: AttrSetId) -> Vec<Attribute> {
    doc.attrs.get(id).to_vec()
}

fn attr(name: &str, fields: &[&str]) -> Attribute {
    Attribute {
        name: name.to_owned(),
        fields: fields.iter().map(|f| (*f).to_owned()).collect(),
        undecodable: false,
    }
}

// ---- G15：FS / MO ----

#[test]
fn missing_fs_is_error_and_blocks_geometry() {
    let (doc, diags) = run(&fixture("handwritten/negative/gerber-missing-fs.gbr"));
    let d = only(&diags, "gerber_fs_missing");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.chosen, None);
    assert!(!d.candidates.is_empty());
    assert!(resolve_args(d).contains(&"gerber_format"));
    // 最长坐标 8 位：只列出整数位 + 小数位 ≥ 8 的常见格式
    assert_eq!(
        interpretations(d, "format"),
        ["LAX46Y46", "LAX44Y44", "LAX35Y35"]
    );
    // 单位已知（mm），按候选格式预览 bbox：X 1–25 mm、Y 1–15 mm
    let lax46 = &d.candidates[0].consequence;
    assert_eq!(format!("{:?}", lax46["bbox_width_nm"]), "Int(24000000)");
    assert_eq!(format!("{:?}", lax46["bbox_height_nm"]), "Int(14000000)");
    assert_eq!(blocked(&doc.format), std::slice::from_ref(&d.id));
    assert!(blocked(&doc.geometry).contains(&d.id));
    assert_eq!(doc.units, ResultValue::Known(LengthUnit::Mm));
    // 仍完成全文件扫描：文件属性与计数
    assert!(doc.file_attrs.iter().any(|a| a.name == ".FileFunction"));
    assert_eq!((doc.stats.flashes, doc.stats.lines), (1, 1));
}

#[test]
fn missing_mo_is_error_and_blocks_geometry() {
    let (doc, diags) = run(&fixture("handwritten/negative/gerber-missing-mo.gbr"));
    let d = only(&diags, "gerber_mo_missing");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.chosen, None);
    assert_eq!(interpretations(d, "units"), ["mm", "inch"]);
    assert!(resolve_args(d).contains(&"gerber_units"));
    // 格式已知，按候选单位预览 bbox 宽度（24 个单位）
    assert_eq!(
        format!("{:?}", d.candidates[0].consequence["bbox_width_nm"]),
        "Int(24000000)"
    );
    assert_eq!(
        format!("{:?}", d.candidates[1].consequence["bbox_width_nm"]),
        "Int(609600000)"
    );
    assert_eq!(blocked(&doc.units), std::slice::from_ref(&d.id));
    assert!(blocked(&doc.geometry).contains(&d.id));
    assert!(doc.format.known().is_some());
    assert_eq!(codes(&diags), ["gerber_mo_missing"]);
}

#[test]
fn fs_and_units_override_unblock() {
    let fs_file = fixture("handwritten/negative/gerber-missing-fs.gbr");
    let (doc, diags) = run_with(&fs_file, &[("gerber_format", "LAX46Y46")]);
    let stream = geometry(&doc);
    assert_eq!(flash_at(&stream.objects[1]), p(25_000_000, 15_000_000));
    let d = only(&diags, "gerber_fs_missing");
    let chosen = d.chosen.clone().expect("chosen by the override");
    assert_eq!(chosen.source, Source::UserOverride);
    assert_eq!(
        d.candidates[chosen.index].interpretation["format"],
        "LAX46Y46"
    );
    assert!(d.affected_outputs.is_empty());
    only(&diags, "gerber_override_applied");
    assert!(matches!(
        doc.format,
        ResultValue::Known(CoordFormat {
            int_digits: 4,
            dec_digits: 6,
            ..
        })
    ));

    let mo_file = fixture("handwritten/negative/gerber-missing-mo.gbr");
    let (doc, diags) = run_with(&mo_file, &[("gerber_units", "mm")]);
    assert_eq!(geometry(&doc).unit, LengthUnit::Mm);
    assert_eq!(doc.units, ResultValue::Known(LengthUnit::Mm));
    let d = only(&diags, "gerber_mo_missing");
    let chosen = d.chosen.clone().expect("chosen by the override");
    assert_eq!(chosen.source, Source::UserOverride);
    assert_eq!(d.candidates[chosen.index].interpretation["units"], "mm");
    assert!(d.affected_outputs.is_empty());
    only(&diags, "gerber_override_applied");

    // 只有 file 与 SourceFile.path 相同的覆盖才生效
    let other = [FileOverride {
        file: "other.gbr".to_owned(),
        arg: "gerber_units".to_owned(),
        value: "mm".to_owned(),
    }];
    let (doc, _) = parse(&mo_file, &other);
    assert!(doc.expect("doc").geometry.is_blocked());
}

#[test]
fn fs_xy_mismatch_and_conflict_are_errors() {
    let (doc, diags) = run(&fixture("handwritten/gerber/fs-xy-mismatch.gbr"));
    let d = only(&diags, "gerber_fs_invalid");
    assert_eq!(d.severity, Severity::Error);
    assert!(resolve_args(d).contains(&"gerber_format"));
    assert_eq!(blocked(&doc.format), std::slice::from_ref(&d.id));
    assert!(blocked(&doc.geometry).contains(&d.id));

    let file = fixture("handwritten/gerber/fs-conflict.gbr");
    let (doc, diags) = run(&file);
    let d = only(&diags, "gerber_fs_conflict");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(interpretations(d, "format"), ["LAX46Y46", "LAX36Y36"]);
    let spans: Vec<&str> = d
        .spans
        .iter()
        .map(|s| {
            let range = usize::try_from(s.byte_start).expect("start")
                ..usize::try_from(s.byte_end).expect("end");
            std::str::from_utf8(&file.bytes[range]).expect("ASCII")
        })
        .collect();
    assert_eq!(spans, ["FSLAX46Y46*", "FSLAX36Y36*"]);
    assert_eq!(d.chosen, None);
    assert!(blocked(&doc.format).contains(&d.id));
    assert!(blocked(&doc.geometry).contains(&d.id));

    // 整数位 1–6、小数位不超过 6（GS §4.2.2）
    for fs in ["LAX76Y76", "LAX47Y47", "LAX06Y06"] {
        let (doc, diags) = mem(&format!(
            "%FS{fs}*%\n%MOMM*%\n%ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n"
        ));
        let d = only(&diags, "gerber_fs_invalid");
        assert!(blocked(&doc.geometry).contains(&d.id), "{fs}");
    }
}

#[test]
fn low_resolution_fs_is_info() {
    let (doc, diags) = run(&fixture("generated/gerber/x1-copper-inch.gbr"));
    assert_eq!(codes(&diags), ["gerber_fs_low_resolution"]);
    assert_eq!(diags[0].severity, Severity::Info);
    assert_eq!(geometry(&doc).unit, LengthUnit::Inch);
    assert!(doc.format.known().is_some_and(|f| f.dec_digits == 5));
}

#[test]
fn trailing_zero_omission_exact_nm() {
    let file = fixture("handwritten/gerber/fs-trailing-zero.gbr");
    let (doc, diags) = run(&file);
    let stream = geometry(&doc);
    assert_eq!(flash_at(&stream.objects[0]), p(15_000_000, 25_000_000));
    let d = only(&diags, "gerber_deprecated_command");
    assert_eq!(diag_text(&file, d), "FSTAX46Y46*");
    assert!(matches!(
        doc.format,
        ResultValue::Known(CoordFormat {
            zeros: ZeroOmission::Trailing,
            notation: Notation::Absolute,
            ..
        })
    ));
}

// ---- G1 / G2 / G3：弃用命令 ----

#[test]
fn ipneg_is_ambiguous_and_blocks_image_polarity() {
    let (doc, diags) = run(&fixture("handwritten/negative/gerber-ipneg.gbr"));
    let d = only(&diags, "gerber_image_polarity_negative");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(
        interpretations(d, "image_polarity"),
        ["positive", "negative"]
    );
    assert_eq!(d.chosen, None);
    assert!(resolve_args(d).contains(&"image_polarity"));
    assert_eq!(blocked(&doc.image_polarity), std::slice::from_ref(&d.id));
    assert_eq!(geometry(&doc).objects.len(), 2);
}

#[test]
fn ipneg_override_positive_resolves() {
    let file = fixture("handwritten/negative/gerber-ipneg.gbr");
    let (doc, diags) = run_with(&file, &[("image_polarity", "positive")]);
    assert_eq!(
        doc.image_polarity,
        ResultValue::Known(ImagePolarity::Positive)
    );
    let d = only(&diags, "gerber_image_polarity_negative");
    let chosen = d.chosen.clone().expect("chosen by the override");
    assert_eq!((chosen.index, chosen.source), (0, Source::UserOverride));
    assert!(d.affected_outputs.is_empty());
    only(&diags, "gerber_override_applied");
}

#[test]
fn deprecated_defaults_info_nondefault_error() {
    let file = fixture("handwritten/gerber/deprecated-defaults.gbr");
    let (doc, diags) = run(&file);
    let deprecated = with_code(&diags, "gerber_deprecated_command");
    for command in ["IR0*", "IPPOS*", "OFA0B0*", "MIA0B0*", "SFA1B1*"] {
        let hits = deprecated
            .iter()
            .filter(|d| diag_text(&file, d) == command)
            .count();
        assert_eq!(hits, 1, "{command}");
    }
    assert!(deprecated.iter().all(|d| d.severity == Severity::Info));
    assert!(geometry(&doc).objects.len() == 1);

    let (doc, diags) = run(&fixture("handwritten/gerber/deprecated-nondefault.gbr"));
    let d = only(&diags, "gerber_deprecated_nondefault");
    assert_eq!(d.severity, Severity::Error);
    assert!(blocked(&doc.geometry).contains(&d.id));
}

#[test]
fn g54_stripped_g70_g71_synonyms_and_conflict() {
    let file = fixture("handwritten/gerber/deprecated-defaults.gbr");
    let (doc, diags) = run(&file);
    // %FSLAX25Y25*MOIN*% 与 G70 都是 inch，不冲突
    assert_eq!(doc.units, ResultValue::Known(LengthUnit::Inch));
    let stream = geometry(&doc);
    assert_eq!(
        stream.objects[0].kind,
        ObjectKind::Line {
            aperture: DCode(10),
            from: p(2_540_000, 2_540_000),
            to: p(12_700_000, 2_540_000),
        }
    );
    let texts: Vec<&str> = with_code(&diags, "gerber_deprecated_command")
        .iter()
        .map(|d| diag_text(&file, d))
        .collect();
    assert!(
        texts.contains(&"G54D10*") && texts.contains(&"G70*"),
        "{texts:?}"
    );

    let (doc, diags) = run(&fixture("handwritten/gerber/g71-mo-conflict.gbr"));
    let d = only(&diags, "gerber_units_conflict");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(interpretations(d, "units"), ["inch", "mm"]);
    assert_eq!(blocked(&doc.units), std::slice::from_ref(&d.id));
    assert!(blocked(&doc.geometry).contains(&d.id));
}

#[test]
fn g91_incremental_unsupported() {
    let (doc, diags) = run(&fixture("handwritten/gerber/g91-incremental.gbr"));
    let d = only(&diags, "gerber_incremental_unsupported");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

// ---- G4 / G5：圆弧 ----

#[test]
fn g74_single_quadrant_center_selection() {
    let (doc, diags) = run(&fixture("handwritten/gerber/g74-single-quadrant.gbr"));
    assert_eq!(codes(&diags), ["gerber_deprecated_command"]);
    let stream = geometry(&doc);
    let arcs: Vec<_> = stream
        .objects
        .iter()
        .filter_map(|o| match o.kind {
            ObjectKind::ArcDraw { arc, .. } => Some(arc),
            _ => None,
        })
        .collect();
    // CCW：(10, 0) → (0, 10)，I10 J0 无符号 → 圆心 (0, 0)
    assert_eq!((arcs[0].dir, arcs[0].center), (ArcDir::Ccw, p(0, 0)));
    assert_eq!(
        (arcs[0].start, arcs[0].end),
        (p(10_000_000, 0), p(0, 10_000_000))
    );
    // CW：(0, 10) → (10, 20)，I10 J0 → 圆心 (10, 10)
    assert_eq!(
        (arcs[1].dir, arcs[1].center),
        (ArcDir::Cw, p(10_000_000, 10_000_000))
    );
    assert!(!arcs[0].full_circle && !arcs[1].full_circle);
}

#[test]
fn g74_zero_arc_and_g75_full_circle() {
    let (doc, _) = run(&fixture("handwritten/gerber/g74-single-quadrant.gbr"));
    let zero = p(10_000_000, 20_000_000);
    assert_eq!(
        geometry(&doc).objects[2].kind,
        ObjectKind::Line {
            aperture: DCode(10),
            from: zero,
            to: zero,
        }
    );

    let (doc, diags) = run(&fixture("handwritten/gerber/g75-full-circle.gbr"));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let ObjectKind::ArcDraw { arc, .. } = geometry(&doc).objects[0].kind else {
        panic!("expected an arc");
    };
    assert!(arc.full_circle);
    assert_eq!(
        (arc.start, arc.end, arc.center),
        (p(5_000_000, 0), p(5_000_000, 0), p(0, 0))
    );

    // 没有默认偏移（GS §4.8.2）：缺 J 的圆弧无法确定圆心，不按 0 处理
    let (doc, diags) = mem(&format!(
        "{HEAD}G75*\nG01*\nD10*\nX1000000Y0D02*\nG03*\nX0Y1000000I-1000000D01*\nM02*\n"
    ));
    let d = only(&diags, "gerber_arc_center_unresolved");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

#[test]
fn arc_without_quadrant_mode_is_ambiguous() {
    let file = fixture("handwritten/gerber/arc-no-quadrant-mode.gbr");
    let (doc, diags) = run(&file);
    let d = only(&diags, "gerber_quadrant_mode_missing");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(interpretations(d, "arc_mode"), ["single", "multi"]);
    assert_eq!(d.chosen, None);
    assert!(resolve_args(d).contains(&"arc_mode"));
    // 负的 I 只作为 multi 的几何印证
    let multi = &d.candidates[1];
    assert_eq!(
        multi.evidence[0].provenance.source,
        Source::GeometryEvidence
    );
    assert!(d.candidates[0].evidence.is_empty());
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));

    let (doc, diags) = run_with(&file, &[("arc_mode", "multi")]);
    let ObjectKind::ArcDraw { arc, .. } = geometry(&doc).objects[0].kind else {
        panic!("expected an arc");
    };
    assert_eq!(arc.center, p(0, 0));
    let d = only(&diags, "gerber_quadrant_mode_missing");
    assert_eq!(
        d.chosen.as_ref().map(|c| (c.index, c.source)),
        Some((1, Source::UserOverride))
    );
}

#[test]
fn arc_tiny_chord_is_ambiguous() {
    let (doc, diags) = run(&fixture("handwritten/gerber/arc-tiny-chord.gbr"));
    let d = only(&diags, "gerber_arc_tiny_chord");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

#[test]
fn arc_radius_deviation_recorded() {
    let (doc, diags) = run(&fixture("handwritten/gerber/arc-radius-deviation.gbr"));
    let d = only(&diags, "gerber_arc_radius_mismatch");
    assert_eq!(d.severity, Severity::Warning);
    assert!(doc.stats.max_arc_deviation_nm >= 5_000);
    assert_eq!(doc.stats.max_arc_deviation_nm, 5_000);
    assert_eq!(geometry(&doc).objects.len(), 1);
}

// ---- G16 / G17：操作码与语法变体 ----

#[test]
fn modal_d01_info_and_operation_missing_ambiguous() {
    let (doc, diags) = run(&fixture("handwritten/gerber/modal-d01.gbr"));
    let d = only(&diags, "gerber_modal_d01");
    assert_eq!(d.severity, Severity::Info);
    assert_eq!(doc.stats.lines, 3);
    assert_eq!(geometry(&doc).objects.len(), 3);

    let (doc, diags) = run(&fixture("handwritten/gerber/operation-missing.gbr"));
    let d = only(&diags, "gerber_operation_missing");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));

    // plot state 未定义（GS §2.7）：带 I / J 的 D01 可能是直线或圆弧
    let (doc, diags) = mem(&format!(
        "{HEAD}G75*\nD10*\nX0Y0D02*\nX1000000Y1000000I500000J0D01*\nM02*\n"
    ));
    let d = only(&diags, "gerber_operation_missing");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));

    // 不带 I / J 的 D01 只符合直线语法：按直线处理，整个文件只记 1 条 syntax_variant
    let (doc, diags) = mem(&format!(
        "{HEAD}D10*\nX0Y0D02*\nX1000000Y0D01*\nX1000000Y1000000D01*\nM02*\n"
    ));
    assert_eq!(codes(&diags), ["gerber_syntax_variant"]);
    assert_eq!(geometry(&doc).objects.len(), 2);
}

#[test]
fn first_coordinate_missing_axis_is_ambiguous() {
    let file = fixture("handwritten/gerber/first-axis-missing.gbr");
    let (doc, diags) = run(&file);
    let d = only(&diags, "gerber_first_coordinate_axis_missing");
    assert_eq!(d.severity, Severity::Ambiguous);
    assert_eq!(diag_text(&file, d), "X1000000D03*");
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

#[test]
fn syntax_variants_recorded() {
    let file = fixture("handwritten/gerber/syntax-variants.gbr");
    let (doc, diags) = run(&file);
    let texts: Vec<&str> = with_code(&diags, "gerber_syntax_variant")
        .iter()
        .map(|d| diag_text(&file, d))
        .collect();
    assert_eq!(
        texts,
        [
            "G1*",
            "G001*",
            "X2000000Y0D3*",
            "G01X3000000Y0D01*",
            "D02M02*"
        ]
    );
    assert_eq!(diags.len(), 5, "{:?}", codes(&diags));
    assert_eq!(geometry(&doc).objects.len(), 3);
}

// ---- G19 / G20：属性 ----

#[test]
fn comment_x2_attributes_source_x2_comment() {
    let (doc, _) = run(&fixture("handwritten/gerber/comment-x2.gbr"));
    let function = doc
        .file_attrs
        .iter()
        .find(|a| a.name == ".FileFunction")
        .expect(".FileFunction");
    assert_eq!(function.fields, ["Copper", "L2", "Inr"]);
    assert_eq!(function.source, Source::X2Comment);
    let part = doc
        .file_attrs
        .iter()
        .find(|a| a.name == ".Part")
        .expect(".Part");
    assert_eq!(
        (part.fields.as_slice(), part.source),
        (&["Single".to_owned()][..], Source::X2Comment)
    );
}

#[test]
fn eagle_unpaired_percent_in_comment() {
    let (doc, diags) = run(&fixture("handwritten/gerber/comment-x2.gbr"));
    assert!(with_code(&diags, "gerber_unknown_command").is_empty());
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(doc.units, ResultValue::Known(LengthUnit::Mm));
    let stream = geometry(&doc);
    assert!(stream.apertures.contains_key(&DCode(10)));
    assert_eq!(flash_at(&stream.objects[0]), p(1_000_000, 1_000_000));
}

#[test]
fn ta_snapshot_at_ad_and_td_keeps_tf() {
    let (doc, diags) = run(&fixture("handwritten/gerber/attr-snapshot.gbr"));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let stream = geometry(&doc);
    assert_eq!(
        attrs_of(&doc, stream.apertures[&DCode(10)].attrs),
        [attr(".AperFunction", &["SMDPad", "CuDef"])]
    );
    assert_eq!(
        attrs_of(&doc, stream.apertures[&DCode(11)].attrs),
        [attr(".AperFunction", &["ViaPad"])]
    );
    assert_eq!(
        attrs_of(&doc, stream.objects[0].attrs),
        [attr(".N", &["Net1"])]
    );
    // TD 清空对象属性，但不影响文件属性
    assert_eq!(stream.objects[1].attrs, AttrSetId::EMPTY);
    assert_eq!(doc.file_attrs.len(), 1);
    assert_eq!(doc.file_attrs[0].fields, ["Copper", "L1", "Top"]);
}

// ---- G7：aperture ----

#[test]
fn region_does_not_require_defined_aperture() {
    let (doc, diags) = run(&fixture("handwritten/gerber/region-undefined-aperture.gbr"));
    assert!(with_code(&diags, "gerber_aperture_undefined").is_empty());
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let stream = geometry(&doc);
    assert_eq!(stream.objects.len(), 1);
    assert!(matches!(
        stream.objects[0].kind,
        ObjectKind::Region {
            validity: RegionValidity::Valid,
            ..
        }
    ));
}

#[test]
fn undefined_aperture_outside_region_is_error() {
    let (doc, diags) = run(&fixture("handwritten/gerber/aperture-undefined.gbr"));
    let d = only(&diags, "gerber_aperture_undefined");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

// ---- G8：宏 ----

#[test]
fn macro_uppercase_x_and_zero_primitive_ast() {
    let (doc, diags) = run(&fixture("handwritten/gerber/macro-eagle-oc8.gbr"));
    only(&diags, "gerber_syntax_variant");
    let stream = geometry(&doc);
    let MacroStatement::Primitive { code, params, .. } = &stream.macros["OC8"].statements[0] else {
        panic!("expected a primitive");
    };
    assert_eq!(*code, 5);
    assert_eq!(
        params[4],
        MacroExpr::Mul(
            Box::new(MacroExpr::Num(dec(108_239, 5))),
            Box::new(MacroExpr::Var(1))
        )
    );

    let (doc, diags) = run(&fixture("handwritten/gerber/macro-kicad-roundrect.gbr"));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let stream = geometry(&doc);
    let statements = &stream.macros["RoundedBox"].statements;
    assert!(matches!(statements[0], MacroStatement::Comment { .. }));
    let half = MacroExpr::Div(
        Box::new(MacroExpr::Var(1)),
        Box::new(MacroExpr::Num(dec(2, 0))),
    );
    assert!(statements
        .iter()
        .any(|s| matches!(s, MacroStatement::Assign { var: 10, expr, .. } if *expr == half)));
    let double = MacroExpr::Add(Box::new(MacroExpr::Var(1)), Box::new(MacroExpr::Var(1)));
    assert!(statements.iter().any(
        |s| matches!(s, MacroStatement::Primitive { code: 1, params, .. } if params[1] == double)
    ));
    assert!(matches!(
        &stream.apertures[&DCode(10)].def,
        ApertureDef::Macro { name, params } if name == "RoundedBox" && params.len() == 9
    ));
}

// ---- G6：region ----

#[test]
fn invalid_region_marked_and_warned() {
    let (doc, diags) = run(&fixture("handwritten/negative/gerber-invalid-region.gbr"));
    let d = only(&diags, "gerber_region_invalid");
    assert_eq!(d.severity, Severity::Warning);
    assert!(d.affected_outputs.is_empty());
    let region = geometry(&doc)
        .objects
        .iter()
        .find_map(|o| match &o.kind {
            ObjectKind::Region { validity, .. } => Some(*validity),
            _ => None,
        })
        .expect("region");
    assert_eq!(region, RegionValidity::Degenerate);
}

#[test]
fn region_flash_is_error() {
    let (doc, diags) = mem(&format!(
        "{HEAD}D10*\nG01*\nG36*\nX0Y0D02*\nX1000000Y0D01*\nX1000000Y1000000D03*\nX0Y0D01*\nG37*\nM02*\n"
    ));
    let d = only(&diags, "gerber_region_flash_invalid");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

// ---- G13 / G14：SR 与 AB ----

#[test]
fn sr_and_ab_kept_unexpanded() {
    let (doc, diags) = run(&fixture("generated/gerber/step-repeat-3x2.gbr"));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let stream = geometry(&doc);
    assert_eq!(stream.objects.len(), 1);
    let ObjectKind::StepRepeat(sr) = &stream.objects[0].kind else {
        panic!("expected a step and repeat");
    };
    assert_eq!((sr.nx, sr.ny), (3, 2));
    assert_eq!((sr.step_x, sr.step_y), (dec(55, 1), dec(425, 2)));
    assert_eq!(sr.objects.len(), 2);
    assert_eq!(doc.stats.step_repeats, 1);

    let (doc, diags) = run(&fixture("generated/gerber/block-aperture.gbr"));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    let stream = geometry(&doc);
    let ApertureDef::Block { objects } = &stream.apertures[&DCode(100)].def else {
        panic!("expected a block aperture");
    };
    assert_eq!(objects.len(), 2);
    assert_eq!(stream.objects.len(), 3);
    assert!(stream.objects.iter().all(|o| matches!(
        o.kind,
        ObjectKind::Flash {
            aperture: DCode(100),
            ..
        }
    )));
}

#[test]
fn sr_unclosed_at_eof_closed_with_warning() {
    let (doc, diags) = mem(&format!(
        "{HEAD}D10*\n%SRX2Y1I3J0*%\nX0Y0D03*\nX1000000Y0D03*\nM02*\n"
    ));
    let d = only(&diags, "gerber_step_repeat_unclosed");
    assert_eq!(d.severity, Severity::Warning);
    let stream = geometry(&doc);
    assert_eq!(stream.objects.len(), 1);
    let ObjectKind::StepRepeat(sr) = &stream.objects[0].kind else {
        panic!("expected a step and repeat");
    };
    assert_eq!(sr.objects.len(), 2);

    // %SRX1Y1I0J0*% 作为关闭命令
    let text =
        format!("{HEAD}D10*\n%SRX2Y1I3J0*%\nX0Y0D03*\n%SRX1Y1I0J0*%\nX5000000Y0D03*\nM02*\n");
    let file = source("mem.gbr", text.as_bytes());
    let (doc, diags) = run(&file);
    let d = only(&diags, "gerber_syntax_variant");
    assert_eq!(diag_text(&file, d), "SRX1Y1I0J0*");
    let stream = geometry(&doc);
    assert_eq!(stream.objects.len(), 2);
    assert!(matches!(&stream.objects[0].kind, ObjectKind::StepRepeat(sr) if sr.objects.len() == 1));
    assert_eq!(flash_at(&stream.objects[1]), p(5_000_000, 0));
}

#[test]
fn sr_inside_block_is_error() {
    let (doc, diags) = mem(&format!(
        "{HEAD}%ABD100*%\n%SRX2Y2I1J1*%\nD10*\nX0Y0D03*\n%SR*%\n%AB*%\nD100*\nX0Y0D03*\nM02*\n"
    ));
    let errors = with_code(&diags, "gerber_block_invalid");
    assert!(!errors.is_empty());
    assert!(errors.iter().all(|d| d.severity == Severity::Error));
    assert!(blocked(&doc.geometry).contains(&errors[0].id));

    // region 内只允许 D01 / D02 / G01 / G02 / G03（GS §4.10.1）：SR 与 AB 报错并忽略
    for inner in ["%SRX2Y2I1J1*%\n", "%ABD100*%\n"] {
        let (doc, diags) = mem(&format!(
            "{HEAD}G36*\n{inner}X0Y0D02*\nG01*\nX1000000Y0D01*\nX1000000Y1000000D01*\nX0Y0D01*\nG37*\nM02*\n"
        ));
        let d = only(&diags, "gerber_block_invalid");
        assert!(d.message.contains("region"), "{}", d.message);
        assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
    }

    // SR 步长为 ≥ 0 的 decimal（GS §4.12）
    let (doc, diags) = mem(&format!(
        "{HEAD}%SRX2Y1I-1J0*%\nD10*\nX0Y0D03*\n%SR*%\nM02*\n"
    ));
    assert!(blocked(&doc.geometry).iter().any(|id| diags
        .iter()
        .any(|d| &d.id == id && d.message.contains("negative"))));
}

// ---- G22 / G18 / G17：include、结束与未知命令 ----

#[test]
fn include_never_executed() {
    let (doc, diags) = mem(&format!("{HEAD}%IFother.gbr*%\nD10*\nX0Y0D03*\nM02*\n"));
    let d = only(&diags, "gerber_include_unsupported");
    assert_eq!(d.severity, Severity::Error);
    assert!(!d.message.contains("not found") && !d.message.contains("exists"));
    assert_eq!(blocked(&doc.geometry), std::slice::from_ref(&d.id));
}

#[test]
fn data_after_m02_and_missing_m02() {
    let (doc, diags) = mem(&format!(
        "{HEAD}D10*\nX0Y0D03*\nM02*\nG04 trailing comment*\nX1000000Y0D03*\n"
    ));
    let d = only(&diags, "gerber_data_after_end");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(doc.stats.flashes, 1);
    assert_eq!(geometry(&doc).objects.len(), 1);

    let (doc, diags) = mem(&format!("{HEAD}D10*\nX0Y0D03*\n"));
    let d = only(&diags, "gerber_end_missing");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(geometry(&doc).objects.len(), 1);
}

#[test]
fn unknown_extended_command_warning() {
    let (doc, diags) = mem(&format!("{HEAD}%QQ1*%\nD10*\nX0Y0D03*\nM02*\n"));
    let d = only(&diags, "gerber_unknown_command");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(geometry(&doc).objects.len(), 1);
}

#[test]
fn attribute_unicode_escape() {
    let (doc, diags) = mem(&format!("%TF.ProjectId,\\u0041bc*%\n{HEAD}M02*\n"));
    assert!(diags.is_empty(), "{:?}", codes(&diags));
    assert_eq!(doc.file_attrs[0].fields[0], "Abc");

    let (doc, diags) = mem(&format!("%TF.ProjectId,\\u00G1*%\n{HEAD}M02*\n"));
    let d = only(&diags, "gerber_attribute_invalid");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(doc.file_attrs[0].fields[0], "\\u00G1");
}

#[test]
fn attribute_domain_conflict_is_reported() {
    // GS §5.1：属性名跨域唯一；TA 与 TO 同名时告警，region 属性仍取 TO
    let file = source(
        "mem.gbr",
        b"%FSLAX46Y46*%\n%MOMM*%\n%TACustom,ta*%\n%TOCustom,to*%\nG01*\nG36*\nX0Y0D02*\n\
          X1000000Y0D01*\nX1000000Y1000000D01*\nX0Y0D01*\nG37*\nM02*\n",
    );
    let (doc, diags) = run(&file);
    let d = only(&diags, "gerber_attribute_domain_conflict");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(diag_text(&file, d), "TOCustom,to*");
    let stream = geometry(&doc);
    assert_eq!(stream.objects.len(), 1);
    let custom: Vec<Attribute> = attrs_of(&doc, stream.objects[0].attrs)
        .into_iter()
        .filter(|a| a.name == "Custom")
        .collect();
    assert_eq!(custom, [attr("Custom", &["to"])]);
}

// ---- D1 / D2：坐标与 span ----

#[test]
fn coordinates_and_spans_exact() {
    let text = "%FSLAX25Y25*%\n%MOIN*%\n%ADD10C,0.01*%\nD10*\nX12345Y-6789D03*\nM02*\n";
    let file = source("inch.gbr", text.as_bytes());
    let (doc, diags) = run(&file);
    assert!(with_code(&diags, "gerber_fs_low_resolution").len() == 1 && diags.len() == 1);
    let object = &geometry(&doc).objects[0];
    assert_eq!(flash_at(object), p(3_135_630, -1_724_406));
    assert_eq!(text_at(&file, object.pos), "X12345Y-6789D03*");
    assert_eq!((object.pos.line, object.pos.col), (5, 1));

    let (doc, _) = mem(&format!("{HEAD}D10*\nX1500000Y-250000D03*\nM02*\n"));
    assert_eq!(flash_at(&geometry(&doc).objects[0]), p(1_500_000, -250_000));

    let (doc, _) = run(&fixture("handwritten/gerber/fs-trailing-zero.gbr"));
    assert_eq!(
        flash_at(&geometry(&doc).objects[0]),
        p(15_000_000, 25_000_000)
    );
}

#[test]
fn file_polarity_tolerates_trailing_spaces() {
    let polarity = |fields: &str| {
        let (doc, _) = mem(&format!("G04 #@! TF.FilePolarity,{fields}*\n{HEAD}M02*\n"));
        let raw = doc.file_attrs[0].fields.join(",");
        assert_eq!(raw, fields, "the attribute keeps its text");
        doc.file_polarity
    };
    assert_eq!(polarity("Negative"), Some(FilePolarity::Negative));
    assert_eq!(polarity("Negative "), Some(FilePolarity::Negative));
    assert_eq!(polarity("Negative  "), Some(FilePolarity::Negative));
    assert_eq!(polarity("Positive "), Some(FilePolarity::Positive));
    // 只容忍末尾的空格
    for other in [
        "Negative\t",
        " Negative",
        "Nega tive ",
        "negative ",
        "Negative ,x",
        " ",
    ] {
        assert_eq!(polarity(other), None, "{other:?}");
    }
    // 多个字段时照旧看第一个
    assert_eq!(polarity("Negative,x"), Some(FilePolarity::Negative));
}

fn header_texts(doc: &GerberDoc) -> Vec<&str> {
    let comments = &doc.header.comments;
    comments.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn header_comments_before_first_command() {
    let src = "*\nG04 PADS x*\n*\nG04 #@! TF.Part,Single*\nG04 second*\n%MOMM*%\nG04 body*\nM02*\n";
    let (doc, _) = mem(src);
    assert_eq!(header_texts(&doc), ["PADS x", "second"]);
    assert!(!doc.header.truncated);
    let pos = doc.header.comments[0].pos;
    let range = usize::try_from(pos.byte_start).unwrap()..usize::try_from(pos.byte_end).unwrap();
    assert_eq!(&src[range], "G04 PADS x*");
    assert_eq!((pos.line, pos.col), (2, 1));

    // 第一条非空的 word 命令同样结束文件头
    let (doc, _) = mem("G04 a*\nG75*\nG04 b*\nM02*\n");
    assert_eq!(header_texts(&doc), ["a"]);
    let (doc, _) = mem("%MOMM*%\nM02*\n");
    assert_eq!(doc.header, GerberHeader::default());
}

#[test]
fn header_text_is_normalized() {
    let bytes =
        b"\xEF\xBB\xBFG04 first\r\n line *G4 caf\xE9*\r\nG04*G04   *G04\ttab\t*\n%MOMM*%\nM02*\n";
    let (doc, _) = run(&source("mem.gbr", bytes));
    assert_eq!(header_texts(&doc), ["first line", "caf\u{FFFD}", "tab"]);
    assert!(!doc.header.truncated);
}

#[test]
fn header_limits() {
    let header = |src: String| {
        let (doc, _) = mem(&format!("{src}%MOMM*%\nM02*\n"));
        (doc.header.comments.len(), doc.header.truncated)
    };
    // 空注释不计条数
    let comments = |n: usize| "G04*\nG04 x*\n".repeat(n);
    assert_eq!(header(comments(256)), (256, false));
    assert_eq!(header(comments(257)), (256, true));
    // 过长的一条不收，其余照收
    let long = |n: usize| format!("G04 {}*\nG04 next*\n", "x".repeat(n));
    assert_eq!(header(long(256)), (2, false));
    assert_eq!(header(long(257)), (1, true));
    // 没有结尾 `*` 的注释读到文件末尾
    let (doc, _) = mem(&format!("G04 a*\nG04 {}", "y".repeat(100_000)));
    assert_eq!(header_texts(&doc), ["a"]);
    assert!(doc.header.truncated);
}
