//! gbrjob：两种语法的字段值、精确数值、absent ≠ false、类型与语法错误、PII 脱敏、Path 匹配。
//! 所有者：TASK-008

use std::fs;
use std::path::PathBuf;

use copperlens_formats::gbrjob::paths::{match_paths, PathMatch};
use copperlens_formats::gbrjob::{parse, GbrJobDoc, GbrJobImporter, GbrJobSyntax, JobFile};
use copperlens_formats::importer::Importer;
use copperlens_model::diag::Diagnostic;
use copperlens_model::nm::Nm;
use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId, Span};

fn source(path: &str, bytes: &[u8]) -> SourceFile {
    SourceFile {
        id: SourceFileId(0),
        path: path.to_owned(),
        raw_name: path.as_bytes().to_vec(),
        name_encoding: NameEncoding::FileSystem,
        archive_chain: Vec::new(),
        sha256: [0; 32],
        bytes: bytes.to_vec(),
        format: Some(FormatKind::GbrJob),
    }
}

fn fixture(rel: &str) -> SourceFile {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    source(rel, &bytes)
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

/// span 覆盖的原文。
fn spanned<'a>(file: &'a SourceFile, span: &Span) -> &'a str {
    let start = usize::try_from(span.byte_start).expect("byte_start");
    let end = usize::try_from(span.byte_end).expect("byte_end");
    std::str::from_utf8(&file.bytes[start..end]).expect("utf-8 span")
}

fn parse_ok(file: &SourceFile) -> GbrJobDoc {
    let (doc, diags) = parse(file);
    assert!(
        diags.is_empty(),
        "{}: unexpected diagnostics {diags:?}",
        file.path
    );
    doc.expect("document")
}

/// 只含 GeneralSpecs 的 JSON job。
fn json_job(general_specs: &str) -> SourceFile {
    let text = format!(
        "{{\n  \"Header\": {{ \"GenerationSoftware\": {{ \"Vendor\": \"t\" }} }},\n  \"GeneralSpecs\": {general_specs}\n}}\n"
    );
    source("job.gbrjob", text.as_bytes())
}

fn job_file(job: &str, path: &str) -> JobFile {
    JobFile {
        path: path.to_owned(),
        file_function: None,
        file_polarity: None,
        span: Span {
            path: job.to_owned(),
            byte_start: 0,
            byte_end: 0,
            line: 1,
            col: 1,
        },
    }
}

#[test]
fn kicad_style_job_fields() {
    let file = fixture("generated/packages/kicad-style/board-job.gbrjob");
    let doc = parse_ok(&file);
    assert_eq!(doc.syntax, GbrJobSyntax::Json);
    assert_eq!(doc.size_x, Some(Nm(100_000_000)));
    assert_eq!(doc.size_y, Some(Nm(80_000_000)));
    assert_eq!(doc.layer_number, Some(2));
    assert_eq!(doc.board_thickness, Some(Nm(1_600_000)));
    assert_eq!(doc.finish, None);
    for flag in [
        doc.impedance_controlled,
        doc.castellated,
        doc.press_fit,
        doc.edge_plating,
        doc.edge_connector,
        doc.edge_connector_bevelled,
    ] {
        assert_eq!(flag, None);
    }
    let software = doc
        .generation_software
        .as_ref()
        .expect("GenerationSoftware");
    assert_eq!(software.vendor.as_deref(), Some("KiCad"));
    assert_eq!(software.application.as_deref(), Some("Pcbnew"));
    assert_eq!(software.version.as_deref(), Some("9.0.0"));

    assert_eq!(doc.files.len(), 6);
    let first = &doc.files[0];
    assert_eq!(first.path, "board-F_Cu.gbr");
    assert_eq!(first.file_function.as_deref(), Some("Copper,L1,Top"));
    assert_eq!(first.file_polarity.as_deref(), Some("Positive"));
    let entry = spanned(&file, &first.span);
    assert!(entry.starts_with('{') && entry.ends_with('}'), "{entry}");
    assert!(entry.contains("\"Path\": \"board-F_Cu.gbr\""), "{entry}");
    assert_eq!(first.span.path, file.path);
    assert_eq!((first.span.line, first.span.col), (19, 5));
    assert_eq!(doc.files[5].path, "board-Edge_Cuts.gbr");
    assert_eq!(doc.files[2].file_polarity.as_deref(), Some("Negative"));

    let stackup = doc.material_stackup.as_ref().expect("MaterialStackup");
    assert_eq!(stackup.len(), 5);
    assert_eq!(stackup[0].layer_type.as_deref(), Some("SolderMask"));
    assert_eq!(stackup[0].thickness, Some(Nm(10_000)));
    assert_eq!(stackup[1].thickness, Some(Nm(35_000)));
    assert_eq!(stackup[2].name.as_deref(), Some("F.Cu/B.Cu"));
    assert_eq!(stackup[2].material.as_deref(), Some("FR4"));
    assert_eq!(stackup[2].thickness, Some(Nm(1_510_000)));
    assert_eq!(stackup[2].color, None);
    assert!(doc.attributes.is_empty());

    // Importer 接入：import 委托 parse，sniff 走 detect
    assert_eq!(GbrJobImporter::KIND, FormatKind::GbrJob);
    assert!(GbrJobImporter::sniff(&file.bytes));
    assert!(!GbrJobImporter::sniff(b"%FSLAX46Y46*%\n"));
    assert_eq!(GbrJobImporter::import(&file, &[]), parse(&file));

    // 开头带 BOM：字段相同，span 整体后移 3 字节
    let mut with_bom = b"\xEF\xBB\xBF".to_vec();
    with_bom.extend_from_slice(&file.bytes);
    let bom_doc = parse_ok(&source(&file.path, &with_bom));
    assert_eq!(bom_doc.files.len(), 6);
    assert_eq!(bom_doc.board_thickness, doc.board_thickness);
    assert_eq!(bom_doc.files[0].span.byte_start, first.span.byte_start + 3);
}

#[test]
fn json_numbers_exact_without_f64() {
    // 经二进制浮点：0.0000025 mm 会得到 3 nm，9007199254.740993 mm 无法表示
    let cases: [(&str, i64); 8] = [
        ("0.0000025", 2),
        ("9007199254.740993", 9_007_199_254_740_993),
        ("16E-1", 1_600_000),
        ("1.60000000000000001", 1_600_000),
        ("0.0000035", 4),
        ("-0.0000025", -2),
        ("1.6e+0", 1_600_000),
        ("0", 0),
    ];
    for (raw, nm) in cases {
        let file = json_job(&format!("{{ \"BoardThickness\": {raw} }}"));
        let doc = parse_ok(&file);
        assert_eq!(doc.board_thickness, Some(Nm(nm)), "{raw}");
    }

    // 越界与位数超限：字段为 None，复用 common 的 decimal 诊断码
    for raw in ["1e400", "1e-31", "9223372036854.775808"] {
        let file = json_job(&format!("{{ \"BoardThickness\": {raw} }}"));
        let (doc, diags) = parse(&file);
        assert_eq!(doc.expect("document").board_thickness, None, "{raw}");
        assert_eq!(codes(&diags), ["decimal_out_of_range"], "{raw}");
        assert_eq!(spanned(&file, &diags[0].spans[0]), raw);
    }
}

#[test]
fn absent_vs_false() {
    let doc = parse_ok(&fixture("handwritten/gbrjob/json-absent-vs-false.gbrjob"));
    assert_eq!(doc.finish, None);
    assert_eq!(doc.impedance_controlled, None);
    assert_eq!(doc.castellated, Some(false));
    assert_eq!(doc.size_x, None);
    assert_eq!(doc.material_stackup, None);
    assert_eq!(doc.layer_number, Some(2));

    // null 与缺失一样是“未声明”；显式 true / false 原样保留
    let doc = parse_ok(&json_job(
        "{ \"Castellated\": null, \"EdgePlating\": true, \"Press-fit\": false, \"Finish\": null }",
    ));
    assert_eq!(doc.castellated, None);
    assert_eq!(doc.edge_plating, Some(true));
    assert_eq!(doc.press_fit, Some(false));
    assert_eq!(doc.finish, None);
    assert_eq!(doc.edge_connector, None);
    assert_eq!(doc.material_stackup, None);

    // 空数组是“声明为空”，不同于缺失
    let file = source(
        "job.gbrjob",
        b"{\"Header\":{\"GenerationSoftware\":{}},\"MaterialStackup\":[]}",
    );
    assert_eq!(parse_ok(&file).material_stackup, Some(Vec::new()));
}

#[test]
fn value_type_invalid_string_number() {
    let file = json_job("{ \"BoardThickness\": \"1.6\", \"LayerNumber\": 2 }");
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    assert_eq!(doc.board_thickness, None);
    assert_eq!(doc.layer_number, Some(2));
    assert_eq!(codes(&diags), ["gbrjob_value_type_invalid"]);
    let span = &diags[0].spans[0];
    assert_eq!(spanned(&file, span), "\"1.6\"");
    assert_eq!((span.line, span.col), (3, 39));
    assert!(diags[0].message.contains("GeneralSpecs.BoardThickness"));
    assert!(diags[0].affected_outputs.is_empty());

    // 其他类型不符：各自一条诊断，字段为 None，其余字段照常读取
    let file = json_job(
        "{ \"LayerNumber\": 2.0, \"Castellated\": \"false\", \"Finish\": 1, \"Size\": [100, 80], \"BoardThickness\": 1.6 }",
    );
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    assert_eq!(doc.layer_number, None);
    assert_eq!(doc.castellated, None);
    assert_eq!(doc.finish, None);
    assert_eq!((doc.size_x, doc.size_y), (None, None));
    assert_eq!(doc.board_thickness, Some(Nm(1_600_000)));
    assert_eq!(codes(&diags), ["gbrjob_value_type_invalid"; 4]);

    // FilesAttributes 中缺 Path 或不是对象的条目被跳过
    let file = source(
        "job.gbrjob",
        b"{\"FilesAttributes\":[{\"FileFunction\":\"Copper,L1,Top\"},7,{\"Path\":\"a.gbr\",\"FilePolarity\":3}]}",
    );
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    assert_eq!(doc.files.len(), 1);
    assert_eq!(doc.files[0].path, "a.gbr");
    assert_eq!(doc.files[0].file_polarity, None);
    assert_eq!(codes(&diags), ["gbrjob_value_type_invalid"; 3]);
}

#[test]
fn json_invalid_reports_span() {
    let file = source("job.gbrjob", b"{\"Header\":");
    let (doc, diags) = parse(&file);
    assert!(doc.is_none());
    assert_eq!(codes(&diags), ["gbrjob_json_invalid"]);
    assert_eq!(diags[0].severity, copperlens_model::diag::Severity::Error);
    assert_eq!(diags[0].spans[0].line, 1);
    assert_eq!(diags[0].spans[0].path, "job.gbrjob");

    // 第 3 行的语法错误：出错字节是 "tru" 之后的换行（serde_json 报 line 4 column 0）
    let file = source(
        "job.gbrjob",
        b"{\n  \"Header\": {\n    \"X\": tru\n  }\n}\n",
    );
    let (doc, diags) = parse(&file);
    assert!(doc.is_none());
    assert_eq!(codes(&diags), ["gbrjob_json_invalid"]);
    let span = &diags[0].spans[0];
    assert_eq!((span.line, span.col, span.byte_start), (3, 13, 28));
    assert_eq!(file.bytes[28], b'\n');

    // 行中间的错误：出错字节本身
    let file = source("job.gbrjob", b"{\"Header\": x}");
    let (_, diags) = parse(&file);
    assert_eq!(diags[0].spans[0].byte_start, 11);
    assert_eq!(file.bytes[11], b'x');

    // 不是合法 UTF-8：span 指向第一个非法字节
    let file = source("job.gbrjob", b"{\"Header\":\"\xff\"}");
    let (doc, diags) = parse(&file);
    assert!(doc.is_none());
    assert_eq!(codes(&diags), ["gbrjob_json_invalid"]);
    assert_eq!(diags[0].spans[0].byte_start, 11);
}

#[test]
fn gerber_syntax_job_fields() {
    let file = fixture("handwritten/gbrjob/gerber-syntax-job.gbrjob");
    let doc = parse_ok(&file);
    assert_eq!(doc.syntax, GbrJobSyntax::GerberAttributes);
    assert_eq!(doc.layer_number, Some(2));
    let software = doc
        .generation_software
        .as_ref()
        .expect("TF.GenerationSoftware");
    assert_eq!(software.vendor.as_deref(), Some("Autodesk"));
    assert_eq!(software.application.as_deref(), Some("EAGLE"));
    assert_eq!(software.version.as_deref(), Some("9.6.2"));
    assert!(doc.files.is_empty());
    assert_eq!(doc.material_stackup, None);
    assert_eq!(
        (doc.size_x, doc.board_thickness, doc.finish.as_deref()),
        (None, None, None)
    );
    let names: Vec<&str> = doc.attributes.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "TF.GenerationSoftware",
            "TF.CreationDate",
            "TF.FileFunction",
            "TF.Part",
            "TJ.B_LayerNum"
        ]
    );
    let layer_num = &doc.attributes[4];
    assert_eq!(layer_num.fields, ["2"]);
    assert_eq!(spanned(&file, &layer_num.span), "TJ.B_LayerNum,2");
    assert_eq!((layer_num.span.line, layer_num.span.col), (6, 2));
    // G04 注释不保存
    assert!(!format!("{doc:?}").contains("job sample"));

    // eagle-style 包内的同类 job
    let eagle = parse_ok(&fixture("generated/packages/eagle-style/board.gbrjob"));
    assert_eq!(eagle.syntax, GbrJobSyntax::GerberAttributes);
    assert_eq!(eagle.layer_number, Some(2));

    // 层数不是整数：字段为 None 并给出类型诊断；G04 注释中的 % 不是块分界
    let file = source(
        "job.gbrjob",
        b"G04 #@! %TF.Part,Single*\n%TF.FileFunction,JobInfo*%\n%TJ.B_LayerNum,two*%\nM02*\n",
    );
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    assert_eq!(doc.layer_number, None);
    assert_eq!(codes(&diags), ["gbrjob_value_type_invalid"]);
    let names: Vec<&str> = doc.attributes.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["TF.FileFunction", "TJ.B_LayerNum"]);
}

#[test]
fn b_owner_redacted() {
    let file = source(
        "job.gbrjob",
        b"G04 owner jane@example.org*\n%TF.FileFunction,JobInfo*%\n%TJ.B_Owner,Jane Doe <jane@example.org>*%\n%TJ.B_LayerNum,2*%\nM02*\n",
    );
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    let owner = doc
        .attributes
        .iter()
        .find(|a| a.name == "TJ.B_Owner")
        .expect("TJ.B_Owner attribute");
    assert_eq!(owner.fields, ["<redacted>"]);
    assert_eq!(codes(&diags), ["gbrjob_pii_redacted"]);
    assert_eq!(diags[0].spans[0], owner.span);
    assert_eq!(doc.layer_number, Some(2));

    let debug = format!("{doc:?}");
    let json = serde_json::to_string(&doc).expect("serialize doc");
    let diag_text = format!("{diags:?}");
    for text in [&debug, &json, &diag_text] {
        assert!(!text.contains("example.org"), "{text}");
        assert!(!text.contains("Jane"), "{text}");
    }
}

#[test]
fn path_exact_then_case_insensitive() {
    let job = "pkg.zip!/json-path-case.gbrjob";
    let mut file = fixture("handwritten/gbrjob/json-path-case.gbrjob");
    file.path = job.to_owned();
    let doc = parse_ok(&file);
    let package = [
        "pkg.zip!/gerber/board-B_Cu.gbr",
        "pkg.zip!/gerber/board-F_Cu.gbr",
    ];
    let (matches, diags) = match_paths(job, &doc.files, &package);
    assert_eq!(
        matches,
        [
            PathMatch {
                job_path: "gerber\\Board-F_Cu.GBR".to_owned(),
                resolved: Some("pkg.zip!/gerber/board-F_Cu.gbr".to_owned()),
                case_insensitive: true,
            },
            PathMatch {
                job_path: "gerber\\board-B_Cu.gbr".to_owned(),
                resolved: Some("pkg.zip!/gerber/board-B_Cu.gbr".to_owned()),
                case_insensitive: false,
            },
        ]
    );
    assert_eq!(codes(&diags), ["gbrjob_path_case_mismatch"]);
    assert_eq!(diags[0].spans[0], doc.files[0].span);
    assert_eq!(diags[0].severity, copperlens_model::diag::Severity::Warning);

    // 忽略大小写时有多个候选：不猜，报 missing
    let files = [job_file("j.gbrjob", "x\\a.gbr")];
    let (matches, diags) = match_paths("j.gbrjob", &files, &["x/A.gbr", "x/a.GBR"]);
    assert_eq!(matches[0].resolved, None);
    assert!(!matches[0].case_insensitive);
    assert_eq!(
        codes(&diags),
        [
            "gbrjob_path_missing",
            "gbrjob_file_unlisted",
            "gbrjob_file_unlisted"
        ]
    );
}

#[test]
fn path_backslash_and_dotdot() {
    let job = "pkg.zip!/board-job.gbrjob";
    let files = [
        job_file(job, "sub\\a.gbr"),
        job_file(job, "../x.gbr"),
        job_file(job, "./sub//b.gbr"),
        job_file(job, "sub/../c.gbr"),
        job_file(job, "."),
    ];
    let package = [
        "pkg.zip!/c.gbr",
        "pkg.zip!/sub/a.gbr",
        "pkg.zip!/sub/b.gbr",
        "x.gbr",
    ];
    let (matches, diags) = match_paths(job, &files, &package);
    let resolved: Vec<Option<&str>> = matches.iter().map(|m| m.resolved.as_deref()).collect();
    assert_eq!(
        resolved,
        [
            Some("pkg.zip!/sub/a.gbr"),
            None,
            Some("pkg.zip!/sub/b.gbr"),
            Some("pkg.zip!/c.gbr"),
            None,
        ]
    );
    assert!(matches.iter().all(|m| !m.case_insensitive));
    assert_eq!(matches[1].job_path, "../x.gbr");
    // "../x.gbr" 越过基准目录 "pkg.zip!"，不会解析成包外的 x.gbr
    assert_eq!(
        codes(&diags),
        [
            "gbrjob_path_missing",
            "gbrjob_path_missing",
            "gbrjob_file_unlisted"
        ]
    );
    assert_eq!(diags[2].spans[0].path, "x.gbr");

    // 没有 "/" 的 job path：基准目录为空
    let (matches, diags) =
        match_paths("job.gbrjob", &[job_file("job.gbrjob", "a.gbr")], &["a.gbr"]);
    assert_eq!(matches[0].resolved.as_deref(), Some("a.gbr"));
    assert!(diags.is_empty());
}

#[test]
fn unlisted_files_reported() {
    let job = "kicad-style.zip!/board-job.gbrjob";
    let mut file = fixture("generated/packages/kicad-style/board-job.gbrjob");
    file.path = job.to_owned();
    let doc = parse_ok(&file);
    let names = [
        "board-B_Cu.gbr",
        "board-B_Mask.gbr",
        "board-Edge_Cuts.gbr",
        "board-F_Cu.gbr",
        "board-F_Mask.gbr",
        "board-F_Silkscreen.gbr",
        "board-NPTH.drl",
        "board-PTH.drl",
    ];
    let package: Vec<String> = names
        .iter()
        .map(|n| format!("kicad-style.zip!/{n}"))
        .collect();
    let package: Vec<&str> = package.iter().map(String::as_str).collect();
    let (matches, diags) = match_paths(job, &doc.files, &package);
    assert_eq!(matches.len(), 6);
    assert!(matches
        .iter()
        .all(|m| m.resolved.is_some() && !m.case_insensitive));
    assert_eq!(codes(&diags), ["gbrjob_file_unlisted"; 2]);
    let spans: Vec<(&str, u64, u64, u32, u32)> = diags
        .iter()
        .map(|d| {
            let s = &d.spans[0];
            (s.path.as_str(), s.byte_start, s.byte_end, s.line, s.col)
        })
        .collect();
    assert_eq!(
        spans,
        [
            ("kicad-style.zip!/board-NPTH.drl", 0, 0, 1, 1),
            ("kicad-style.zip!/board-PTH.drl", 0, 0, 1, 1),
        ]
    );
    assert_eq!(
        diags[0].id.0,
        "gbrjob_file_unlisted@kicad-style.zip!/board-NPTH.drl:0"
    );
    assert!(diags
        .iter()
        .all(|d| d.severity == copperlens_model::diag::Severity::Info));
}
