//! 诊断形状：序列化字段顺序、各枚举的字符串、DiagCode 唯一性、chosen 来源规则、
//! ResultValue / Interval、DiagId 分配与排序、derive 契约。

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;

use copperlens_model::decimal::{Decimal, LengthUnit};
use copperlens_model::diag::{
    assign_ids, sort_diagnostics, Candidate, Chosen, ChosenError, CommonCode, Confidence,
    ConsequenceValue, DiagCode, DiagId, Diagnostic, Evidence, ResolveArg, Severity, Stance,
};
use copperlens_model::error::ErrorCode;
use copperlens_model::interval::{nm_interval_from_scaled, BoundKind, Interval};
use copperlens_model::json::AreaMm2;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FormatKind, NameEncoding, Provenance, Source, SourceFileId, Span};

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

fn span(path: &str, byte_start: u64) -> Span {
    Span {
        path: path.to_owned(),
        byte_start,
        byte_end: byte_start + 1,
        line: 1,
        col: 1,
    }
}

fn candidate(units: &str) -> Candidate {
    Candidate {
        interpretation: BTreeMap::from([("units".to_owned(), units.to_owned())]),
        evidence: Vec::new(),
        consequence: BTreeMap::new(),
        confidence: Confidence::Medium,
        recommended: false,
    }
}

fn ids(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.id.0.as_str()).collect()
}

const SOURCES: [Source; 11] = [
    Source::X2Attribute,
    Source::X2Comment,
    Source::Gbrjob,
    Source::StandardHeader,
    Source::XncAttribute,
    Source::GeneratorComment,
    Source::G04Metadata,
    Source::Sidecar,
    Source::NamingRule,
    Source::UserOverride,
    Source::GeometryEvidence,
];

/// 期望的序列化字符串；穷举 match 保证新增变体时这里必须更新。
fn source_str(source: Source) -> &'static str {
    match source {
        Source::X2Attribute => "x2_attribute",
        Source::X2Comment => "x2_comment",
        Source::Gbrjob => "gbrjob",
        Source::StandardHeader => "standard_header",
        Source::XncAttribute => "xnc_attribute",
        Source::GeneratorComment => "generator_comment",
        Source::G04Metadata => "g04_metadata",
        Source::Sidecar => "sidecar",
        Source::NamingRule => "naming_rule",
        Source::UserOverride => "user_override",
        Source::GeometryEvidence => "geometry_evidence",
    }
}

#[test]
fn diagnostic_serialization_shape() {
    let candidate = Candidate {
        interpretation: BTreeMap::from([
            ("units".to_owned(), "mm".to_owned()),
            ("zeros".to_owned(), "tz".to_owned()),
        ]),
        evidence: vec![Evidence {
            stance: Stance::Supports,
            provenance: Provenance {
                source: Source::StandardHeader,
                span: Some(span("drill.drl", 0)),
                detail: Some("METRIC,TZ".to_owned()),
            },
        }],
        consequence: BTreeMap::from([
            ("bbox_width_nm".to_owned(), ConsequenceValue::Int(100_000)),
            ("inside_outline".to_owned(), ConsequenceValue::Bool(true)),
            ("note".to_owned(), ConsequenceValue::Text("ok".to_owned())),
        ]),
        confidence: Confidence::High,
        recommended: true,
    };
    let mut diags = vec![Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "example")
        .with_span(span("drill.drl", 120))
        .with_candidates([candidate])
        .with_chosen(0, Source::StandardHeader)
        .unwrap()
        .blocking(["file:drill.drl/units"])
        .with_resolve(ResolveArg::file_override(
            "excellon_format",
            "drill.drl",
            "metric,tz,3:3",
        ))];
    assign_ids(&mut diags);
    let text = json(&diags[0]);

    let object: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text).unwrap();
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "id",
            "code",
            "severity",
            "message",
            "spans",
            "candidates",
            "chosen",
            "affected_outputs",
            "resolve_with"
        ]
    );
    assert_eq!(
        text,
        concat!(
            r#"{"id":"decimal_syntax_invalid@drill.drl:120","code":"decimal_syntax_invalid","#,
            r#""severity":"error","message":"example","#,
            r#""spans":[{"path":"drill.drl","byte_start":120,"byte_end":121,"line":1,"col":1}],"#,
            r#""candidates":[{"interpretation":{"units":"mm","zeros":"tz"},"#,
            r#""evidence":[{"stance":"supports","source":"standard_header","#,
            r#""span":{"path":"drill.drl","byte_start":0,"byte_end":1,"line":1,"col":1},"detail":"METRIC,TZ"}],"#,
            r#""consequence":{"bbox_width_nm":100000,"inside_outline":true,"note":"ok"},"#,
            r#""confidence":"high","recommended":true}],"#,
            r#""chosen":{"index":0,"source":"standard_header"},"#,
            r#""affected_outputs":["file:drill.drl/units"],"#,
            r#""resolve_with":[{"arg":"excellon_format","value":"drill.drl=metric,tz,3:3","#,
            r#""cli":"--excellon-format drill.drl=metric,tz,3:3","#,
            r#""mcp":{"excellon_format":["drill.drl=metric,tz,3:3"]}}]}"#
        )
    );
}

#[test]
fn minimal_diagnostic_shape() {
    let mut diags = vec![Diagnostic::new(CommonCode::ArithmeticOverflow, "x")];
    assign_ids(&mut diags);
    assert_eq!(
        json(&diags[0]),
        r#"{"id":"arithmetic_overflow@-","code":"arithmetic_overflow","severity":"error","message":"x","spans":[],"candidates":[],"chosen":null,"affected_outputs":[],"resolve_with":[]}"#
    );
}

#[test]
fn severity_and_enum_strings() {
    let severities = [
        (Severity::Error, "error"),
        (Severity::Ambiguous, "ambiguous"),
        (Severity::Degraded, "degraded"),
        (Severity::Warning, "warning"),
        (Severity::Info, "info"),
    ];
    for (severity, text) in severities {
        assert_eq!(json(&severity), format!("\"{text}\""));
    }
    let bound_kinds = [
        (BoundKind::Proven, "proven"),
        (BoundKind::Empirical, "empirical"),
        (BoundKind::Certified, "certified"),
    ];
    for (kind, text) in bound_kinds {
        assert_eq!(json(&kind), format!("\"{text}\""));
    }
    assert_eq!(json(&Stance::Supports), r#""supports""#);
    assert_eq!(json(&Stance::Contradicts), r#""contradicts""#);
    assert_eq!(json(&Confidence::High), r#""high""#);
    assert_eq!(json(&Confidence::Medium), r#""medium""#);
    assert_eq!(json(&Confidence::Low), r#""low""#);
    assert_eq!(json(&FormatKind::Gerber), r#""gerber""#);
    assert_eq!(json(&FormatKind::Excellon), r#""excellon""#);
    assert_eq!(json(&FormatKind::GbrJob), r#""gbrjob""#);
    assert_eq!(json(&NameEncoding::Utf8Flagged), r#""utf8_flagged""#);
    assert_eq!(json(&NameEncoding::Utf8Unflagged), r#""utf8_unflagged""#);
    assert_eq!(json(&NameEncoding::Cp437), r#""cp437""#);
    assert_eq!(json(&NameEncoding::FileSystem), r#""file_system""#);
    assert_eq!(json(&LengthUnit::Mm), r#""mm""#);
    assert_eq!(json(&LengthUnit::Inch), r#""inch""#);
    assert_eq!(json(&SourceFileId(3)), "3");
}

#[test]
fn source_strings_and_format_declarations() {
    let mut strings = BTreeSet::new();
    for source in SOURCES {
        assert_eq!(json(&source), format!("\"{}\"", source_str(source)));
        assert!(strings.insert(source_str(source)));
    }
    let declared: BTreeSet<&str> = SOURCES
        .into_iter()
        .filter(|s| s.is_format_declaration())
        .map(source_str)
        .collect();
    assert_eq!(
        declared,
        BTreeSet::from([
            "standard_header",
            "x2_attribute",
            "x2_comment",
            "xnc_attribute",
            "generator_comment",
            "user_override",
        ])
    );
}

/// 域枚举的 code 前缀（common 不带前缀）。
fn domain_prefix(code: &DiagCode) -> Option<&'static str> {
    match code {
        DiagCode::Common(_) => None,
        DiagCode::Ingest(_) => Some("ingest_"),
        DiagCode::GbrJob(_) => Some("gbrjob_"),
        DiagCode::Gerber(_) => Some("gerber_"),
        DiagCode::Excellon(_) => Some("excellon_"),
        DiagCode::Layer(_) => Some("layer_"),
        DiagCode::Geom(_) => Some("geom_"),
        DiagCode::Measure(_) => Some("measure_"),
        DiagCode::Render(_) => Some("render_"),
        DiagCode::Audit(_) => Some("audit_"),
        DiagCode::Diff(_) => Some("diff_"),
    }
}

const DOMAIN_PREFIXES: [&str; 10] = [
    "ingest_",
    "gbrjob_",
    "gerber_",
    "excellon_",
    "layer_",
    "geom_",
    "measure_",
    "render_",
    "audit_",
    "diff_",
];

#[test]
fn diag_code_strings_unique_and_prefixed() {
    let all = DiagCode::all();
    let mut seen = BTreeSet::new();
    for code in &all {
        let text = code.as_str();
        assert!(seen.insert(text), "duplicate code {text}");
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "code {text} is not snake_case"
        );
        assert_eq!(json(code), format!("\"{text}\""));
        match domain_prefix(code) {
            Some(prefix) => assert!(text.starts_with(prefix), "{text} lacks {prefix}"),
            None => assert!(
                DOMAIN_PREFIXES.iter().all(|p| !text.starts_with(p)),
                "common code {text} uses a domain prefix"
            ),
        }
    }
    assert_eq!(seen.len(), all.len());
}

#[test]
fn common_codes() {
    let expected = [
        (
            CommonCode::JsonIntegerOutOfRange,
            "json_integer_out_of_range",
            Severity::Degraded,
        ),
        (
            CommonCode::DecimalOutOfRange,
            "decimal_out_of_range",
            Severity::Error,
        ),
        (
            CommonCode::DecimalSyntaxInvalid,
            "decimal_syntax_invalid",
            Severity::Error,
        ),
        (
            CommonCode::ArithmeticOverflow,
            "arithmetic_overflow",
            Severity::Error,
        ),
        (
            CommonCode::DiagnosticsTruncated,
            "diagnostics_truncated",
            Severity::Info,
        ),
    ];
    assert_eq!(CommonCode::ALL.len(), expected.len());
    for ((code, text, severity), listed) in expected.into_iter().zip(CommonCode::ALL) {
        assert_eq!(code, *listed);
        let wrapped = DiagCode::from(code);
        assert_eq!(wrapped, DiagCode::Common(code));
        assert_eq!(wrapped.as_str(), text);
        assert_eq!(wrapped.severity(), severity);
        assert!(wrapped.resolve_args().is_empty());
        assert!(DiagCode::all().contains(&wrapped));
        // severity 只由 code 决定
        assert_eq!(Diagnostic::new(code, "m").severity, severity);
    }
}

copperlens_model::diag_codes! {
    /// 宏写法探针：文档属性、多个 resolve 参数与尾逗号。
    enum ProbeCode {
        /// 变体文档
        First => ("probe_first", Ambiguous, ["excellon_format", "drill_plating",]),
        Second => ("probe_second", Info, []),
    }
}

copperlens_model::diag_codes! {
    enum EmptyProbeCode {}
}

#[test]
fn diag_codes_macro_generates_tables() {
    let rows: Vec<_> = ProbeCode::ALL
        .iter()
        .map(|c| (c.as_str(), c.severity(), c.resolve_args()))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "probe_first",
                Severity::Ambiguous,
                &["excellon_format", "drill_plating"][..]
            ),
            ("probe_second", Severity::Info, &[][..]),
        ]
    );
    let empty: Vec<_> = EmptyProbeCode::ALL
        .iter()
        .map(|c| (c.as_str(), c.severity(), c.resolve_args()))
        .collect();
    assert!(empty.is_empty());
}

#[test]
fn with_chosen_only_accepts_declarations() {
    let base = || {
        Diagnostic::new(CommonCode::DecimalOutOfRange, "x")
            .with_candidates([candidate("mm"), candidate("inch")])
    };
    for source in SOURCES {
        let result = base().with_chosen(1, source);
        if source.is_format_declaration() {
            assert_eq!(result.unwrap().chosen, Some(Chosen { index: 1, source }));
        } else {
            assert_eq!(result.unwrap_err(), ChosenError::NotDeclaration(source));
        }
    }
    assert_eq!(
        base().with_chosen(0, Source::Sidecar).unwrap_err(),
        ChosenError::NotDeclaration(Source::Sidecar)
    );
    assert_eq!(
        base().with_chosen(0, Source::GeometryEvidence).unwrap_err(),
        ChosenError::NotDeclaration(Source::GeometryEvidence)
    );
    assert_eq!(
        base().with_chosen(2, Source::UserOverride).unwrap_err(),
        ChosenError::IndexOutOfRange { index: 2, len: 2 }
    );
}

#[test]
fn resolve_arg_cli_and_mcp_forms() {
    let r = ResolveArg::file_override("excellon_format", "drill.drl", "metric,tz,3:3");
    assert_eq!(r.arg, "excellon_format");
    assert_eq!(r.value, "drill.drl=metric,tz,3:3");
    assert_eq!(r.cli, "--excellon-format drill.drl=metric,tz,3:3");
    assert_eq!(
        r.mcp,
        BTreeMap::from([(
            "excellon_format".to_owned(),
            vec!["drill.drl=metric,tz,3:3".to_owned()]
        )])
    );
    assert_eq!(
        json(&r.mcp),
        r#"{"excellon_format":["drill.drl=metric,tz,3:3"]}"#
    );

    // 安全字符集 [A-Za-z0-9._/:=,+-] 之外的字符：CLI 值用 POSIX 单引号包裹
    let r = ResolveArg::file_override(
        "layer_role",
        "kicad-style.zip!/board-F_Cu.gbr",
        "Copper:L1:Top",
    );
    assert_eq!(
        r.cli,
        "--layer-role 'kicad-style.zip!/board-F_Cu.gbr=Copper:L1:Top'"
    );
    assert_eq!(
        r.mcp["layer_role"],
        ["kicad-style.zip!/board-F_Cu.gbr=Copper:L1:Top"]
    );
    let r = ResolveArg::file_override("drill_plating", "my board's.drl", "plated");
    assert_eq!(r.cli, r#"--drill-plating 'my board'\''s.drl=plated'"#);
    assert_eq!(r.value, "my board's.drl=plated");
    let r = ResolveArg::file_override("gerber_units", "a/b-c_d+e.1,2:3.gbr", "mm");
    assert_eq!(r.cli, "--gerber-units a/b-c_d+e.1,2:3.gbr=mm");
}

#[test]
fn consequence_value_is_untagged() {
    assert_eq!(json(&ConsequenceValue::Int(-5)), "-5");
    assert_eq!(json(&ConsequenceValue::Text("x".to_owned())), r#""x""#);
    assert_eq!(json(&ConsequenceValue::Bool(false)), "false");
    assert_eq!(
        json(&ConsequenceValue::Int(9_007_199_254_740_991)),
        "9007199254740991"
    );
    let err = serde_json::to_string(&ConsequenceValue::Int(9_007_199_254_740_992)).unwrap_err();
    assert!(
        err.to_string().contains("json_integer_out_of_range"),
        "{err}"
    );
}

#[test]
fn consequence_int_constructor_is_checked() {
    assert_eq!(
        ConsequenceValue::int(9_007_199_254_740_991),
        Some(ConsequenceValue::Int(9_007_199_254_740_991))
    );
    assert_eq!(
        ConsequenceValue::int(-9_007_199_254_740_991),
        Some(ConsequenceValue::Int(-9_007_199_254_740_991))
    );
    assert_eq!(ConsequenceValue::int(9_007_199_254_740_992), None);
    assert_eq!(ConsequenceValue::int(i64::MIN), None);
}

#[test]
fn candidate_omits_out_of_range_consequence_int() {
    let mut c = candidate("mm");
    c.consequence = BTreeMap::from([
        ("a".to_owned(), ConsequenceValue::Int(1)),
        ("b".to_owned(), ConsequenceValue::Int(9_007_199_254_740_992)),
        ("c".to_owned(), ConsequenceValue::Text("x".to_owned())),
    ]);
    let text = json(&c);
    assert!(text.contains(r#""consequence":{"a":1,"c":"x"}"#), "{text}");
    assert!(!text.contains(r#""b""#), "{text}");
}

#[test]
fn result_value_serialization() {
    assert_eq!(json(&ResultValue::<Nm>::Blocked(vec![])), "null");
    let blocked: ResultValue<Nm> = ResultValue::Blocked(vec![DiagId("x@-".to_owned())]);
    assert_eq!(json(&blocked), "null");
    assert!(blocked.is_blocked());
    assert_eq!(blocked.known(), None);
    let known = ResultValue::Known(Nm(42));
    assert_eq!(json(&known), "42");
    assert!(!known.is_blocked());
    assert_eq!(known.known(), Some(&Nm(42)));
    let point = ResultValue::Known(Point { x: Nm(1), y: Nm(2) });
    assert_eq!(json(&point), r#"{"x":1,"y":2}"#);
}

#[test]
fn interval_invariants() {
    assert_eq!(Interval::new(Nm(2), Nm(1), Nm(3), BoundKind::Proven), None);
    assert_eq!(Interval::new(Nm(1), Nm(3), Nm(2), BoundKind::Proven), None);
    let point = Interval::new(Nm(1), Nm(1), Nm(1), BoundKind::Proven).unwrap();
    assert_eq!(
        (point.lower, point.value, point.upper),
        (Nm(1), Nm(1), Nm(1))
    );

    let iv = nm_interval_from_scaled(-1, 1536, 2049, 1024, BoundKind::Empirical).unwrap();
    assert_eq!((iv.lower, iv.value, iv.upper), (Nm(-1), Nm(2), Nm(3)));
    assert_eq!(
        json(&iv),
        r#"{"value":2,"lower":-1,"upper":3,"bound_kind":"empirical"}"#
    );
    // 2.5：lower 向下、value 取偶、upper 向上
    let half = nm_interval_from_scaled(5, 5, 5, 2, BoundKind::Certified).unwrap();
    assert_eq!((half.lower, half.value, half.upper), (Nm(2), Nm(2), Nm(3)));
    // s ≤ 0、超出 i64、违反顺序 → None
    assert_eq!(nm_interval_from_scaled(0, 1, 2, 0, BoundKind::Proven), None);
    assert_eq!(
        nm_interval_from_scaled(0, 1, 2, -1, BoundKind::Proven),
        None
    );
    assert_eq!(
        nm_interval_from_scaled(0, 1, i128::MAX, 1, BoundKind::Proven),
        None
    );
    assert_eq!(nm_interval_from_scaled(9, 1, 9, 1, BoundKind::Proven), None);
}

#[test]
fn diag_id_format_and_dedup() {
    let code = CommonCode::DecimalOutOfRange;
    let mut diags = vec![
        Diagnostic::new(code, "a").with_span(span("top.gbr", 42)),
        Diagnostic::new(code, "b").with_span(span("top.gbr", 42)),
        Diagnostic::new(code, "c").with_span(span("top.gbr", 42)),
        Diagnostic::new(CommonCode::ArithmeticOverflow, "d"),
        Diagnostic::new(CommonCode::ArithmeticOverflow, "e"),
        Diagnostic::new(code, "f").with_span(span("top.gbr", 43)),
        // 只有首个 span 参与 id
        Diagnostic::new(code, "g")
            .with_span(span("bottom.gbr", 7))
            .with_span(span("top.gbr", 42)),
    ];
    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);
    assert_eq!(
        ids(&diags),
        [
            "arithmetic_overflow@-",
            "arithmetic_overflow@-#2",
            "decimal_out_of_range@bottom.gbr:7",
            "decimal_out_of_range@top.gbr:42",
            "decimal_out_of_range@top.gbr:42#2",
            "decimal_out_of_range@top.gbr:42#3",
            "decimal_out_of_range@top.gbr:43",
        ]
    );
}

#[test]
fn sort_key_order_is_stable() {
    let key = |d: &Diagnostic| {
        let (path, byte) = d
            .spans
            .first()
            .map_or((String::new(), 0), |s| (s.path.clone(), s.byte_start));
        (path, byte, d.code.as_str(), d.message.clone())
    };
    let mut diags = vec![
        Diagnostic::new(CommonCode::DecimalSyntaxInvalid, "m").with_span(span("b.gbr", 0)),
        Diagnostic::new(CommonCode::DecimalOutOfRange, "m").with_span(span("a.gbr", 10)),
        Diagnostic::new(CommonCode::DecimalOutOfRange, "m").with_span(span("a.gbr", 9)),
        Diagnostic::new(CommonCode::ArithmeticOverflow, "z").with_span(span("a.gbr", 9)),
        Diagnostic::new(CommonCode::ArithmeticOverflow, "y").with_span(span("a.gbr", 9)),
        Diagnostic::new(CommonCode::JsonIntegerOutOfRange, "n"),
        Diagnostic::new(CommonCode::DecimalOutOfRange, "m").with_span(span("B.gbr", 0)),
        Diagnostic::new(CommonCode::DecimalOutOfRange, "m").with_span(span("é.gbr", 0)),
        Diagnostic::new(CommonCode::DecimalOutOfRange, "m").with_span(span("z.gbr", 0)),
    ];
    sort_diagnostics(&mut diags);
    let order: Vec<_> = diags.iter().map(key).collect();
    let expected = [
        ("", 0, "json_integer_out_of_range", "n"),
        ("B.gbr", 0, "decimal_out_of_range", "m"),
        ("a.gbr", 9, "arithmetic_overflow", "y"),
        ("a.gbr", 9, "arithmetic_overflow", "z"),
        ("a.gbr", 9, "decimal_out_of_range", "m"),
        ("a.gbr", 10, "decimal_out_of_range", "m"),
        ("b.gbr", 0, "decimal_syntax_invalid", "m"),
        ("z.gbr", 0, "decimal_out_of_range", "m"),
        ("é.gbr", 0, "decimal_out_of_range", "m"),
    ]
    .map(|(p, b, c, m)| (p.to_owned(), b, c, m.to_owned()));
    assert_eq!(order, expected);

    // 键完全相同的诊断保持输入顺序（稳定排序）
    let same_key = |col: u32| {
        let mut s = span("a.gbr", 5);
        s.col = col;
        Diagnostic::new(CommonCode::DecimalOutOfRange, "same").with_span(s)
    };
    for input in [[1, 2, 3], [3, 1, 2], [2, 3, 1]] {
        let mut diags: Vec<_> = input.iter().map(|&c| same_key(c)).collect();
        sort_diagnostics(&mut diags);
        let cols: Vec<u32> = diags.iter().map(|d| d.spans[0].col).collect();
        assert_eq!(cols, input);
    }
}

/// 一批诊断：A 生产者只处理 top.gbr。
fn producer_a() -> Vec<Diagnostic> {
    vec![
        tagged(CommonCode::DecimalOutOfRange, "x", "top.gbr", 40, 1),
        tagged(CommonCode::DecimalOutOfRange, "x", "top.gbr", 40, 2),
        tagged(CommonCode::DecimalSyntaxInvalid, "y", "top.gbr", 7, 3),
        tagged(CommonCode::DecimalOutOfRange, "a", "top.gbr", 40, 4),
    ]
}

/// 另一批诊断：B 生产者只处理 drill.drl。
fn producer_b() -> Vec<Diagnostic> {
    vec![
        tagged(CommonCode::DecimalOutOfRange, "x", "drill.drl", 40, 5),
        tagged(CommonCode::ArithmeticOverflow, "z", "drill.drl", 0, 6),
        tagged(CommonCode::ArithmeticOverflow, "z", "drill.drl", 0, 7),
    ]
}

/// span.line 作为不参与排序与 id 的身份标记。
fn tagged(code: CommonCode, message: &str, path: &str, byte_start: u64, tag: u32) -> Diagnostic {
    let mut s = span(path, byte_start);
    s.line = tag;
    Diagnostic::new(code, message).with_span(s)
}

fn ids_by_tag(diags: &[Diagnostic]) -> BTreeMap<u32, DiagId> {
    diags
        .iter()
        .map(|d| (d.spans[0].line, d.id.clone()))
        .collect()
}

#[test]
fn assign_ids_idempotent() {
    let mut diags = producer_a();
    diags.extend(producer_b());
    diags.push(Diagnostic::new(
        CommonCode::JsonIntegerOutOfRange,
        "no span",
    ));
    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);
    let once: Vec<DiagId> = diags.iter().map(|d| d.id.clone()).collect();
    assert!(once.iter().any(|id| id.0.ends_with("#2")));

    assign_ids(&mut diags);
    let twice: Vec<DiagId> = diags.iter().map(|d| d.id.clone()).collect();
    assert_eq!(once, twice);

    // 已有 id 被忽略：写入任意旧值后从头重算，结果不变
    for d in &mut diags {
        d.id = DiagId("stale#9".to_owned());
    }
    assign_ids(&mut diags);
    let recomputed: Vec<DiagId> = diags.iter().map(|d| d.id.clone()).collect();
    assert_eq!(once, recomputed);
}

#[test]
fn assign_ids_local_equals_global() {
    let mut a = producer_a();
    sort_diagnostics(&mut a);
    assign_ids(&mut a);
    let mut b = producer_b();
    sort_diagnostics(&mut b);
    assign_ids(&mut b);

    let mut local = ids_by_tag(&a);
    local.extend(ids_by_tag(&b));
    let expected: BTreeMap<u32, DiagId> = [
        (1, "decimal_out_of_range@top.gbr:40#2"),
        (2, "decimal_out_of_range@top.gbr:40#3"),
        (3, "decimal_syntax_invalid@top.gbr:7"),
        (4, "decimal_out_of_range@top.gbr:40"),
        (5, "decimal_out_of_range@drill.drl:40"),
        (6, "arithmetic_overflow@drill.drl:0"),
        (7, "arithmetic_overflow@drill.drl:0#2"),
    ]
    .into_iter()
    .map(|(tag, id)| (tag, DiagId(id.to_owned())))
    .collect();
    assert_eq!(local, expected);

    // 按各生产者的本地顺序合并（两种合并顺序），旧 id 无效，全局重算后 id 不变
    for mut global in [
        a.iter().chain(&b).cloned().collect::<Vec<_>>(),
        b.iter().chain(&a).cloned().collect::<Vec<_>>(),
    ] {
        for d in &mut global {
            d.id = DiagId(String::new());
        }
        sort_diagnostics(&mut global);
        assign_ids(&mut global);
        assert_eq!(ids_by_tag(&global), local);
    }
}

#[test]
fn error_code_contract() {
    let expected = [
        (ErrorCode::InvalidArgs, "invalid_args", 2),
        (ErrorCode::InputNotFound, "input_not_found", 1),
        (ErrorCode::InputUnreadable, "input_unreadable", 1),
        (ErrorCode::ResourceLimit, "resource_limit", 1),
        (ErrorCode::UnsupportedCommand, "unsupported_command", 1),
        (ErrorCode::NotImplemented, "not_implemented", 1),
        (ErrorCode::Internal, "internal", 1),
    ];
    assert_eq!(ErrorCode::ALL.len(), expected.len());
    for ((code, text, exit), listed) in expected.into_iter().zip(ErrorCode::ALL) {
        assert_eq!(code, listed);
        assert_eq!(code.as_str(), text);
        assert_eq!(json(&code), format!("\"{text}\""));
        assert_eq!(code.exit_code(), exit);
        let hint = code.hint();
        assert!(
            hint.contains("`copperlens schema`") || hint.contains("`copperlens doctor`"),
            "{hint}"
        );
        assert!(hint.is_ascii() && hint.ends_with('.'), "{hint}");
    }
}

fn copy_eq_hash<T: Copy + Eq + Hash>() {}
fn copy_ord_hash<T: Copy + Ord + Hash>() {}
fn ord_hash<T: Ord + Hash>() {}
fn clone_eq<T: Clone + Eq>() {}

/// 编译期 trait 断言：编译通过即成立（下游任务依赖这些 derive）。
#[test]
fn derive_contracts() {
    copy_eq_hash::<Decimal>();
    copy_ord_hash::<LengthUnit>();
    ord_hash::<DiagId>();
    copy_ord_hash::<Severity>();
    copy_ord_hash::<Confidence>();
    copy_ord_hash::<BoundKind>();
    copy_ord_hash::<Stance>();
    clone_eq::<Diagnostic>();
    clone_eq::<Candidate>();
    clone_eq::<Evidence>();
    clone_eq::<Chosen>();
    clone_eq::<ResolveArg>();
    clone_eq::<ConsequenceValue>();
    clone_eq::<ResultValue<Nm>>();
    clone_eq::<Interval<Nm>>();
    // 其他跨任务依赖的 derive
    copy_ord_hash::<Nm>();
    copy_ord_hash::<Point>();
    copy_ord_hash::<DiagCode>();
    copy_ord_hash::<CommonCode>();
    copy_ord_hash::<Source>();
    copy_ord_hash::<FormatKind>();
    copy_ord_hash::<NameEncoding>();
    copy_ord_hash::<SourceFileId>();
    copy_ord_hash::<AreaMm2>();
    clone_eq::<Interval<AreaMm2>>();
    clone_eq::<Span>();
    clone_eq::<Provenance>();
}
