//! SEC2-010：gbrjob 的 span 由每次解析建一次的行首表二分得到（解析与条目数线性），解析与 Path
//! 匹配的诊断按 (file, code) 只保留前 DIAG_PER_CODE_MAX 条并输出 gbrjob_diagnostics_suppressed。
//! span 的 line / col 与旧算法（只按 `\n` 计行）逐一相同。所有者：TASK-002

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use copperlens_formats::gbrjob::paths::match_paths;
use copperlens_formats::gbrjob::{parse, GbrJobDoc};
use copperlens_model::diag::{Diagnostic, DIAG_PER_CODE_MAX};
use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId, Span};

/// 宽裕的时间上界：平方实现在 debug 下需要数分钟。
const LINEAR_BOUND: Duration = Duration::from_secs(20);

const ENTRIES: usize = 60_000;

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

fn with_code<'a>(diags: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    diags.iter().filter(|d| d.code.as_str() == code).collect()
}

fn timed_parse(file: &SourceFile) -> (GbrJobDoc, Vec<Diagnostic>) {
    let started = Instant::now();
    let (doc, diags) = parse(file);
    let elapsed = started.elapsed();
    assert!(
        elapsed < LINEAR_BOUND,
        "parsing {} took {elapsed:?}",
        file.path
    );
    (doc.expect("document"), diags)
}

/// 首行 `{"FilesAttributes":[`，第 k 个条目（从 0 起）在第 k + 2 行，末行 `]}`。
fn json_entries(n: usize, entry: impl Fn(usize) -> String) -> SourceFile {
    let mut text = String::from("{\"FilesAttributes\":[\n");
    for k in 0..n {
        let sep = if k + 1 < n { "," } else { "" };
        writeln!(text, "{}{sep}", entry(k)).expect("write");
    }
    text.push_str("]}\n");
    source("job.gbrjob", text.as_bytes())
}

/// 旧算法：line = 1 + start 之前的 `\n` 数，col = start − 最后一个 `\n` 之后的位置 + 1。
fn assert_naive(file: &SourceFile, span: &Span) {
    let start = usize::try_from(span.byte_start).expect("byte_start");
    let before = &file.bytes[..start];
    let line_start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let line = 1 + before.iter().filter(|&&b| b == b'\n').count();
    assert_eq!(span.path, file.path);
    assert_eq!(
        (span.line, span.col),
        (
            u32::try_from(line).expect("line"),
            u32::try_from(start - line_start + 1).expect("col")
        ),
        "span at byte {start} of {:?}",
        String::from_utf8_lossy(&file.bytes)
    );
}

#[test]
fn json_job_many_entries_is_linear() {
    let file = json_entries(ENTRIES, |k| {
        format!(
            "{{\"Path\":\"f{k}.gbr\",\"FileFunction\":\"Copper,L1,Top\",\"FilePolarity\":\"Positive\"}}"
        )
    });
    let (doc, diags) = timed_parse(&file);
    assert!(diags.is_empty(), "unexpected diagnostics {diags:?}");
    assert_eq!(doc.files.len(), ENTRIES);
    for k in [0, ENTRIES / 2, ENTRIES - 1] {
        let span = &doc.files[k].span;
        assert_eq!(doc.files[k].path, format!("f{k}.gbr"));
        assert_eq!(span.line, u32::try_from(k + 2).expect("line"), "entry {k}");
        assert_eq!(span.col, 1, "entry {k}");
    }
}

#[test]
fn gerber_syntax_job_many_attributes_is_linear() {
    let mut text = String::from("%TF.FileFunction,JobInfo*%\n");
    for _ in 0..ENTRIES {
        text.push_str("%TJ.B_LayerNum,x*%\n");
    }
    let file = source("job.gbrjob", text.as_bytes());
    let (doc, diags) = timed_parse(&file);
    assert_eq!(doc.attributes.len(), ENTRIES + 1);
    let last = &doc.attributes[ENTRIES].span;
    assert_eq!(
        (last.line, last.col),
        (u32::try_from(ENTRIES + 1).expect("line"), 2)
    );

    let invalid = with_code(&diags, "gbrjob_value_type_invalid");
    assert_eq!(invalid.len(), DIAG_PER_CODE_MAX);
    // 截断保留排序后的前 DIAG_PER_CODE_MAX 条
    for (i, d) in invalid.iter().enumerate() {
        assert_eq!(d.spans[0].line, u32::try_from(i + 2).expect("line"));
    }
    let suppressed = with_code(&diags, "gbrjob_diagnostics_suppressed");
    assert_eq!(suppressed.len(), 1, "{suppressed:?}");
    let more = ENTRIES - DIAG_PER_CODE_MAX;
    assert!(
        suppressed[0]
            .message
            .contains(&format!("{more} more gbrjob_value_type_invalid")),
        "{}",
        suppressed[0].message
    );
    assert_eq!(diags.len(), DIAG_PER_CODE_MAX + 1);
}

#[test]
fn spans_match_naive_line_count() {
    // BOM、CRLF、单独 CR、空行；含类型不符与长度换算错误的诊断
    let json = "\u{feff}{\r\n\"GeneralSpecs\": {\r\"Size\": {\"X\": \"a\",\r\n\n \"Y\": 1e999},\n\
                \"LayerNumber\": -1, \"Castellated\": 1},\r\r\n\"FilesAttributes\": [\n\
                {\"Path\": 7},\r\n\n  {\"Path\": \"a.gbr\", \"FileFunction\": 3},\r\
                {\"FileFunction\": \"x\"},\n\t{\"Path\": \"b.gbr\"}]\r\n}\n";
    let file = source("j.gbrjob", json.as_bytes());
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    assert_eq!(doc.files.len(), 2);
    assert!(diags.len() >= 6, "{diags:?}");
    for span in doc
        .files
        .iter()
        .map(|f| &f.span)
        .chain(diags.iter().flat_map(|d| &d.spans))
    {
        assert_naive(&file, span);
    }

    // JSON 语法错误与非法 UTF-8 的零长度 span
    for bad in [
        &b"\xEF\xBB\xBF{\r\n\"Header\":\r\r\n\n  {,}\n}"[..],
        &b"{\r\n\"Header\":\r\n\n \"\xFF\"}"[..],
    ] {
        let file = source("bad.gbrjob", bad);
        let (doc, diags) = parse(&file);
        assert!(doc.is_none());
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].code.as_str(), "gbrjob_json_invalid");
        assert_naive(&file, &diags[0].spans[0]);
    }

    // Gerber 属性语法：属性跨 CR / LF，单独 CR 不算换行
    let gerber = b"\xEF\xBB\xBF%TF.FileFunction,JobInfo*%\r\n\r%TJ.B_Owner,me*%\n\n\
                   %TJ.B_LayerNum,\r\nx*\r  TJ.B_LayerNum,4*%\rG04 c*\n%TF.GenerationSoftware,a,b,c*%\n";
    let file = source("g.gbrjob", gerber);
    let (doc, diags) = parse(&file);
    let doc = doc.expect("document");
    assert_eq!(doc.attributes.len(), 5);
    assert_eq!(diags.len(), 2, "{diags:?}");
    for span in doc
        .attributes
        .iter()
        .map(|a| &a.span)
        .chain(diags.iter().flat_map(|d| &d.spans))
    {
        assert_naive(&file, span);
    }
}

#[test]
fn json_type_invalid_flood_is_capped() {
    let n = 150;
    let file = json_entries(n, |k| {
        format!("{{\"Path\":\"f{k}.gbr\",\"FileFunction\":{k}}}")
    });
    let (doc, diags) = parse(&file);
    assert_eq!(doc.expect("document").files.len(), n);
    let invalid = with_code(&diags, "gbrjob_value_type_invalid");
    assert_eq!(invalid.len(), DIAG_PER_CODE_MAX);
    let suppressed = with_code(&diags, "gbrjob_diagnostics_suppressed");
    assert_eq!(suppressed.len(), 1, "{suppressed:?}");
    let more = n - DIAG_PER_CODE_MAX;
    assert!(
        suppressed[0]
            .message
            .contains(&format!("{more} more gbrjob_value_type_invalid")),
        "{}",
        suppressed[0].message
    );
    // 汇总诊断定位到第一条被截断者（第 DIAG_PER_CODE_MAX 个条目的 FileFunction 值）
    assert_eq!(
        suppressed[0].spans[0].line,
        u32::try_from(DIAG_PER_CODE_MAX + 2).expect("line")
    );
    assert_eq!(diags.len(), DIAG_PER_CODE_MAX + 1);
}

#[test]
fn match_paths_missing_flood_is_capped() {
    let n = 150;
    let file = json_entries(n, |k| format!("{{\"Path\":\"missing{k}.gbr\"}}"));
    let (doc, diags) = parse(&file);
    assert!(diags.is_empty(), "{diags:?}");
    let doc = doc.expect("document");

    let (matches, diags) = match_paths("job.gbrjob", &doc.files, &["top.gbr"]);
    assert_eq!(matches.len(), n);
    assert!(matches.iter().all(|m| m.resolved.is_none()));
    let missing = with_code(&diags, "gbrjob_path_missing");
    assert_eq!(missing.len(), DIAG_PER_CODE_MAX);
    let suppressed = with_code(&diags, "gbrjob_diagnostics_suppressed");
    assert_eq!(suppressed.len(), 1, "{suppressed:?}");
    let more = n - DIAG_PER_CODE_MAX;
    assert!(
        suppressed[0]
            .message
            .contains(&format!("{more} more gbrjob_path_missing")),
        "{}",
        suppressed[0].message
    );
    // 包内未列出的文件不同组，不受截断
    assert_eq!(with_code(&diags, "gbrjob_file_unlisted").len(), 1);
    assert_eq!(diags.len(), DIAG_PER_CODE_MAX + 2);
}
