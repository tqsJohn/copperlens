//! 层识别：优先级（user_override > X2 > gbrjob > 文件名）、冲突 / 歧义 / 未知 / 重复诊断与
//! 叠层顺序。RoleClaim 手工构造，不依赖解析器。

use copperlens_engine::identify::{
    claim_from_job, claims_from_file_attrs, identify_layers, identify_layers_with_job, stack_order,
    HeaderIssue, IdentifyInput,
};
use copperlens_model::attrs::FileAttribute;
use copperlens_model::diag::{Candidate, Chosen, Confidence, DiagId, Diagnostic, Severity};
use copperlens_model::drill::Plating;
use copperlens_model::graphics::SrcPos;
use copperlens_model::layer::{FileFunction, LayerIdentity, LayerRole, LayerSide, RoleClaim};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, FormatKind, Source, Span};
use serde_json::{json, Value};

const STACKUP: &str = "board:board/stackup";
const COPPER_COUNT: &str = "board:board/copper_layer_count";

fn span(path: &str, byte_start: u64) -> Span {
    Span {
        path: path.to_owned(),
        byte_start,
        byte_end: byte_start + 32,
        line: 4,
        col: 1,
    }
}

fn claim(
    source: Source,
    role: LayerRole,
    copper_index: Option<u32>,
    plating: Option<Plating>,
    detail: &str,
    span: Option<Span>,
) -> RoleClaim {
    RoleClaim {
        source,
        role,
        copper_index,
        plating,
        detail: detail.to_owned(),
        span,
        weak: false,
    }
}

/// identify 由文件名规则生成的声明。
fn naming(
    role: LayerRole,
    copper_index: Option<u32>,
    plating: Option<Plating>,
    detail: &str,
    weak: bool,
) -> RoleClaim {
    RoleClaim {
        weak,
        ..claim(
            Source::NamingRule,
            role,
            copper_index,
            plating,
            detail,
            None,
        )
    }
}

fn input(path: &str, format: FormatKind, claims: Vec<RoleClaim>) -> IdentifyInput {
    IdentifyInput {
        path: path.to_owned(),
        format,
        claims,
        header_issue: None,
    }
}

fn gerber(path: &str, claims: Vec<RoleClaim>) -> IdentifyInput {
    input(path, FormatKind::Gerber, claims)
}

fn excellon(path: &str, claims: Vec<RoleClaim>) -> IdentifyInput {
    input(path, FormatKind::Excellon, claims)
}

fn layer_role(file: &str, value: &str) -> FileOverride {
    FileOverride {
        file: file.to_owned(),
        arg: "layer_role".to_owned(),
        value: value.to_owned(),
    }
}

/// stack_order 只看 role 与 copper_index。
fn layer(role: LayerRole, copper_index: Option<u32>) -> LayerIdentity {
    LayerIdentity {
        role: ResultValue::Known(role),
        copper_index,
        plating: None,
        source: None,
        detail: None,
        confidence: Confidence::High,
        conflicted: false,
        inferred: false,
        claims: Vec::new(),
    }
}

fn id(text: &str) -> DiagId {
    DiagId(text.to_owned())
}

fn codes(diags: &[Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn interp(candidate: &Candidate) -> Vec<(&str, &str)> {
    candidate
        .interpretation
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect()
}

fn evidence_sources(candidate: &Candidate) -> Vec<Source> {
    candidate
        .evidence
        .iter()
        .map(|e| e.provenance.source)
        .collect()
}

fn resolve_values(diag: &Diagnostic) -> Vec<&str> {
    diag.resolve_with.iter().map(|r| r.value.as_str()).collect()
}

fn span_paths(diag: &Diagnostic) -> Vec<&str> {
    diag.spans.iter().map(|s| s.path.as_str()).collect()
}

#[test]
fn x2_beats_gbrjob_and_naming_with_conflict() {
    let path = "board-B_Cu.gbr";
    let x2 = claim(
        Source::X2Attribute,
        LayerRole::CopperTop,
        Some(1),
        None,
        "Copper,L1,Top",
        Some(span(path, 120)),
    );
    let job = claim(
        Source::Gbrjob,
        LayerRole::CopperBottom,
        Some(2),
        None,
        "Copper,L2,Bot",
        Some(span("board-job.gbrjob", 610)),
    );
    // 传入顺序与优先级相反：identify 按 tier 排序
    let (layers, diags) = identify_layers(&[gerber(path, vec![job.clone(), x2.clone()])], &[]);

    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layer.copper_index, Some(1));
    assert_eq!(layer.source, Some(Source::X2Attribute));
    assert_eq!(layer.detail.as_deref(), Some("Copper,L1,Top"));
    assert_eq!(layer.confidence, Confidence::High);
    assert!(layer.conflicted);
    let name_rule = naming(LayerRole::CopperBottom, None, None, "kicad:B_Cu", false);
    assert_eq!(layer.claims, [x2, job, name_rule]);

    let json = serde_json::to_value(layer).unwrap();
    assert_eq!(json["role"], "copper_top");
    assert_eq!(json["source"], "x2_attribute");
    assert_eq!(json["confidence"], "high");
    assert_eq!(json["claims"][2]["source"], "naming_rule");

    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_role_conflict@board-B_Cu.gbr:0"));
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(span_paths(diag), [path]);
    assert!(diag.affected_outputs.is_empty());
    assert_eq!(diag.candidates.len(), 3);
    assert_eq!(
        diag.chosen,
        Some(Chosen {
            index: 0,
            source: Source::X2Attribute
        })
    );
    assert_eq!(
        serde_json::to_value(&diag.chosen).unwrap(),
        json!({"index": 0, "source": "x2_attribute"})
    );

    let [adopted, from_job, from_name] = &diag.candidates[..] else {
        panic!("three candidates expected");
    };
    assert!(adopted.recommended && !from_job.recommended && !from_name.recommended);
    assert_eq!(
        interp(adopted),
        [
            ("copper_index", "1"),
            ("layer_role", "Copper:L1:Top"),
            ("role", "copper_top")
        ]
    );
    assert_eq!(
        interp(from_job),
        [
            ("copper_index", "2"),
            ("layer_role", "Copper:L2:Bot"),
            ("role", "copper_bottom")
        ]
    );
    // 文件名规则不知道底层铜的序号，写不出 layer_role 值
    assert_eq!(interp(from_name), [("role", "copper_bottom")]);
    assert_eq!(evidence_sources(adopted), [Source::X2Attribute]);
    assert_eq!(evidence_sources(from_job), [Source::Gbrjob]);
    assert_eq!(evidence_sources(from_name), [Source::NamingRule]);
    assert_eq!(
        (
            adopted.confidence,
            from_job.confidence,
            from_name.confidence
        ),
        (Confidence::High, Confidence::High, Confidence::Medium)
    );
    assert_eq!(
        from_job.evidence[0].provenance.span,
        Some(span("board-job.gbrjob", 610))
    );

    assert_eq!(
        resolve_values(diag),
        [
            "board-B_Cu.gbr=Copper:L1:Top",
            "board-B_Cu.gbr=Copper:L2:Bot"
        ]
    );
    assert!(diag.resolve_with.iter().all(|r| r.arg == "layer_role"));
    assert_eq!(
        diag.resolve_with[0].cli,
        "--layer-role board-B_Cu.gbr=Copper:L1:Top"
    );
}

#[test]
fn gbrjob_beats_naming() {
    let path = "board-B_Mask.gbr";
    let job = claim(
        Source::Gbrjob,
        LayerRole::SoldermaskTop,
        None,
        None,
        "Soldermask,Top",
        Some(span("board-job.gbrjob", 700)),
    );
    let (layers, diags) = identify_layers(&[gerber(path, vec![job])], &[]);

    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::SoldermaskTop));
    assert_eq!(layer.source, Some(Source::Gbrjob));
    assert_eq!(layer.detail.as_deref(), Some("Soldermask,Top"));
    assert_eq!(layer.confidence, Confidence::High);
    assert!(layer.conflicted);

    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    let diag = &diags[0];
    // D-EXEC-1：gbrjob 不是格式声明，chosen 为 null；采用值是 recommended 的第 0 个候选
    assert_eq!(diag.chosen, None);
    assert_eq!(diag.candidates.len(), 2);
    assert!(diag.candidates[0].recommended && !diag.candidates[1].recommended);
    assert_eq!(
        interp(&diag.candidates[0]),
        [("layer_role", "Soldermask:Top"), ("role", "soldermask_top")]
    );
    assert_eq!(
        interp(&diag.candidates[1]),
        [
            ("layer_role", "Soldermask:Bot"),
            ("role", "soldermask_bottom")
        ]
    );
    assert_eq!(
        resolve_values(diag),
        [
            "board-B_Mask.gbr=Soldermask:Top",
            "board-B_Mask.gbr=Soldermask:Bot"
        ]
    );
}

#[test]
fn naming_only_medium_confidence() {
    let (layers, diags) = identify_layers(
        &[
            gerber("board-F_Cu.gbr", vec![]),
            gerber("board.GKO", vec![]),
        ],
        &[],
    );
    assert!(diags.is_empty(), "{diags:?}");

    let top = &layers[0];
    assert_eq!(top.role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(top.copper_index, Some(1));
    assert_eq!(top.source, Some(Source::NamingRule));
    assert_eq!(top.detail.as_deref(), Some("kicad:F_Cu"));
    assert_eq!(top.confidence, Confidence::Medium);
    assert!(!top.conflicted);
    assert_eq!(
        top.claims,
        [naming(
            LayerRole::CopperTop,
            Some(1),
            None,
            "kicad:F_Cu",
            false
        )]
    );

    // 弱规则只给 low
    let profile = &layers[1];
    assert_eq!(profile.role, ResultValue::Known(LayerRole::Profile));
    assert_eq!(profile.detail.as_deref(), Some("altium:GKO"));
    assert_eq!(profile.confidence, Confidence::Low);
    assert_eq!(
        profile.claims,
        [naming(LayerRole::Profile, None, None, "altium:GKO", true)]
    );
}

#[test]
fn user_override_wins() {
    let overrides = [
        layer_role("board.GKO", "Profile:NP"),
        // 其他文件、其他参数的覆盖不影响本层
        layer_role("other.GKO", "Copper:L1:Top"),
        FileOverride {
            file: "board.GKO".to_owned(),
            arg: "excellon_format".to_owned(),
            value: "metric,tz,3:3".to_owned(),
        },
    ];
    let (layers, diags) = identify_layers(&[gerber("board.GKO", vec![])], &overrides);
    assert!(diags.is_empty(), "{diags:?}");
    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::Profile));
    assert_eq!(layer.source, Some(Source::UserOverride));
    assert_eq!(layer.detail.as_deref(), Some("Profile:NP"));
    assert_eq!(layer.confidence, Confidence::High);
    assert!(!layer.conflicted);
    assert_eq!(
        layer.claims,
        [
            claim(
                Source::UserOverride,
                LayerRole::Profile,
                None,
                None,
                "Profile:NP",
                None
            ),
            naming(LayerRole::Profile, None, None, "altium:GKO", true),
        ]
    );

    // 覆盖与 X2 不一致：采用覆盖并报冲突，chosen 指向 user_override
    let path = "top.gbr";
    let x2 = claim(
        Source::X2Attribute,
        LayerRole::CopperTop,
        Some(1),
        None,
        "Copper,L1,Top",
        Some(span(path, 40)),
    );
    let (layers, diags) = identify_layers(
        &[gerber(path, vec![x2])],
        &[layer_role(path, "Copper:L4:Bot")],
    );
    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::CopperBottom));
    assert_eq!(layer.copper_index, Some(4));
    assert_eq!(layer.source, Some(Source::UserOverride));
    assert_eq!(layer.detail.as_deref(), Some("Copper:L4:Bot"));
    assert_eq!(layer.confidence, Confidence::High);
    assert!(layer.conflicted);
    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    let diag = &diags[0];
    assert_eq!(
        diag.chosen,
        Some(Chosen {
            index: 0,
            source: Source::UserOverride
        })
    );
    assert_eq!(
        interp(&diag.candidates[0]),
        [
            ("copper_index", "4"),
            ("layer_role", "Copper:L4:Bot"),
            ("role", "copper_bottom")
        ]
    );
    assert_eq!(
        resolve_values(diag),
        ["top.gbr=Copper:L4:Bot", "top.gbr=Copper:L1:Top"]
    );
}

#[test]
fn same_tier_disagreement_blocks_role() {
    let path = "top.gbr";
    let attribute = claim(
        Source::X2Attribute,
        LayerRole::CopperTop,
        Some(1),
        None,
        "Copper,L1,Top",
        Some(span(path, 40)),
    );
    let comment = claim(
        Source::X2Comment,
        LayerRole::CopperBottom,
        Some(2),
        None,
        "Copper,L2,Bot",
        Some(span(path, 90)),
    );
    let (layers, diags) = identify_layers(&[gerber(path, vec![attribute, comment])], &[]);

    assert_eq!(codes(&diags), ["layer_role_ambiguous"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_role_ambiguous@top.gbr:0"));
    assert_eq!(diag.severity, Severity::Ambiguous);
    assert_eq!(diag.affected_outputs, ["layer:top.gbr/role", COPPER_COUNT]);
    assert_eq!(diag.chosen, None);
    assert_eq!(diag.candidates.len(), 2);
    assert!(diag.candidates.iter().all(|c| !c.recommended));
    assert_eq!(
        interp(&diag.candidates[0]),
        [
            ("copper_index", "1"),
            ("layer_role", "Copper:L1:Top"),
            ("role", "copper_top")
        ]
    );
    assert_eq!(
        interp(&diag.candidates[1]),
        [
            ("copper_index", "2"),
            ("layer_role", "Copper:L2:Bot"),
            ("role", "copper_bottom")
        ]
    );
    assert_eq!(
        resolve_values(diag),
        ["top.gbr=Copper:L1:Top", "top.gbr=Copper:L2:Bot"]
    );

    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Blocked(vec![diag.id.clone()]));
    assert_eq!(layer.source, None);
    assert_eq!(layer.detail, None);
    assert_eq!(layer.confidence, Confidence::Low);
    assert!(layer.conflicted);
    assert_eq!(layer.claims.len(), 2);
    let json = serde_json::to_value(layer).unwrap();
    assert_eq!(json["role"], Value::Null);
    assert_eq!(json["confidence"], "low");
}

#[test]
fn unknown_role_warning() {
    let gerber_path = "pkg.zip!/mystery.gbr";
    let drill_path = "mystery.xln";
    let (layers, diags) = identify_layers(
        &[gerber(gerber_path, vec![]), excellon(drill_path, vec![])],
        &[],
    );
    for layer in &layers {
        assert_eq!(layer.role, ResultValue::Known(LayerRole::Unknown));
        assert_eq!((layer.source, layer.detail.as_deref()), (None, None));
        assert_eq!(layer.confidence, Confidence::Low);
        assert!(!layer.conflicted);
        assert!(layer.claims.is_empty());
    }
    assert_eq!(serde_json::to_value(&layers[0].role).unwrap(), "unknown");

    // 诊断按 path 字节序排列
    assert_eq!(codes(&diags), ["layer_role_unknown", "layer_role_unknown"]);
    let (drill, gbr) = (&diags[0], &diags[1]);
    assert_eq!(drill.id, id("layer_role_unknown@mystery.xln:0"));
    assert_eq!(gbr.id, id("layer_role_unknown@pkg.zip!/mystery.gbr:0"));
    for diag in &diags {
        assert_eq!(diag.severity, Severity::Warning);
        assert!(diag.affected_outputs.is_empty());
        assert!(diag.candidates.is_empty() && diag.chosen.is_none());
        assert!(!diag.resolve_with.is_empty());
        assert!(diag.resolve_with.iter().all(|r| r.arg == "layer_role"));
    }
    assert_eq!(
        resolve_values(drill),
        [
            "mystery.xln=Plated:1:2:PTH",
            "mystery.xln=NonPlated:1:2:NPTH"
        ]
    );
    assert_eq!(gbr.resolve_with.len(), 9);
    let first = &gbr.resolve_with[0];
    assert_eq!(first.value, "pkg.zip!/mystery.gbr=Copper:L1:Top");
    // "!" 不在安全字符内，CLI 形式加引号
    assert_eq!(
        first.cli,
        "--layer-role 'pkg.zip!/mystery.gbr=Copper:L1:Top'"
    );
    assert_eq!(
        serde_json::to_value(&first.mcp).unwrap(),
        json!({"layer_role": ["pkg.zip!/mystery.gbr=Copper:L1:Top"]})
    );
}

#[test]
fn naming_drill_rule_ignored_on_gerber() {
    // 按内容嗅探为 Gerber 的 board.TXT：Altium 的 TXT 钻孔规则不适用
    let (layers, diags) = identify_layers(&[gerber("board.TXT", vec![])], &[]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Unknown));
    assert!(layers[0].claims.is_empty());
    assert_eq!(codes(&diags), ["layer_role_unknown"]);

    // KiCad 的 PTH 规则同样只用于 Excellon
    let (layers, diags) = identify_layers(&[gerber("board-PTH.drl", vec![])], &[]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Unknown));
    assert_eq!(codes(&diags), ["layer_role_unknown"]);

    // 同名文件嗅探为 Excellon 时采用（弱规则，confidence low）
    let (layers, diags) = identify_layers(&[excellon("board.TXT", vec![])], &[]);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Drill));
    assert_eq!(layers[0].source, Some(Source::NamingRule));
    assert_eq!(layers[0].detail.as_deref(), Some("altium:TXT"));
    assert_eq!(layers[0].confidence, Confidence::Low);

    // 反过来，Excellon 不用非钻孔规则
    let (layers, diags) = identify_layers(&[excellon("board.GTL", vec![])], &[]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Unknown));
    assert_eq!(codes(&diags), ["layer_role_unknown"]);
}

#[test]
fn stack_order_copper_by_index() {
    let layers = [
        layer(LayerRole::CopperTop, Some(1)),
        layer(LayerRole::CopperInner, Some(3)),
        layer(LayerRole::CopperInner, Some(2)),
        layer(LayerRole::CopperBottom, Some(4)),
    ];
    let paths = ["l1.gbr", "l3.gbr", "l2.gbr", "l4.gbr"];
    let (order, diags) = stack_order(&layers, &paths, Some(4));
    assert!(diags.is_empty(), "{diags:?}");
    let order = order.known().expect("stack order is known");
    assert_eq!(order, &[0, 2, 1, 3]);
    let indices: Vec<Option<u32>> = order.iter().map(|&i| layers[i].copper_index).collect();
    assert_eq!(indices, [Some(1), Some(2), Some(3), Some(4)]);

    // 全部位置：从顶到底，然后 profile、drill、other、unknown（role 被阻断的层同 unknown），
    // 同一位置按 path 字节序
    let blocked = LayerIdentity {
        role: ResultValue::Blocked(vec![id("layer_role_ambiguous@blocked.gbr:0")]),
        ..layer(LayerRole::Unknown, None)
    };
    let (identities, paths): (Vec<LayerIdentity>, Vec<&str>) = [
        (layer(LayerRole::Drill, None), "drill-b.drl"),
        (layer(LayerRole::Drill, None), "drill-a.drl"),
        (layer(LayerRole::LegendBottom, None), "legend-bot.gbr"),
        (layer(LayerRole::Unknown, None), "mystery.gbr"),
        (blocked, "blocked.gbr"),
        (layer(LayerRole::Profile, None), "profile.gbr"),
        (layer(LayerRole::PasteTop, None), "paste-top.gbr"),
        (layer(LayerRole::Other, None), "other.gbr"),
        (layer(LayerRole::SoldermaskTop, None), "mask-top.gbr"),
        (layer(LayerRole::LegendTop, None), "legend-top.gbr"),
        (layer(LayerRole::CopperBottom, Some(2)), "bot.gbr"),
        (layer(LayerRole::CopperTop, Some(1)), "top.gbr"),
        (layer(LayerRole::SoldermaskBottom, None), "mask-bot.gbr"),
        (layer(LayerRole::PasteBottom, None), "paste-bot.gbr"),
    ]
    .into_iter()
    .unzip();
    let (order, diags) = stack_order(&identities, &paths, Some(2));
    assert!(diags.is_empty(), "{diags:?}");
    let ordered: Vec<&str> = order
        .known()
        .expect("stack order is known")
        .iter()
        .map(|&i| paths[i])
        .collect();
    assert_eq!(
        ordered,
        [
            "legend-top.gbr",
            "paste-top.gbr",
            "mask-top.gbr",
            "top.gbr",
            "bot.gbr",
            "mask-bot.gbr",
            "paste-bot.gbr",
            "legend-bot.gbr",
            "profile.gbr",
            "drill-a.drl",
            "drill-b.drl",
            "other.gbr",
            "blocked.gbr",
            "mystery.gbr",
        ]
    );
}

#[test]
fn stack_order_inner_without_index_blocked() {
    // Altium 平面层 GP<n> 没有叠层序号
    let paths = ["board.GTL", "board.GP1", "board.GBL"];
    let inputs: Vec<IdentifyInput> = paths.iter().map(|p| gerber(p, vec![])).collect();
    let (layers, diags) = identify_layers(&inputs, &[]);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(layers[1].role, ResultValue::Known(LayerRole::CopperInner));
    assert_eq!(layers[1].copper_index, None);

    let (order, diags) = stack_order(&layers, &paths, None);
    assert_eq!(codes(&diags), ["layer_stackup_order_unknown"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_stackup_order_unknown@board.GP1:0"));
    assert_eq!(order, ResultValue::Blocked(vec![diag.id.clone()]));
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(span_paths(diag), ["board.GP1"]);
    assert_eq!(diag.affected_outputs, [STACKUP, COPPER_COUNT]);
    assert_eq!(
        diag.message,
        "copper stack order is unknown: inner copper layer without index: board.GP1"
    );
}

/// 两个及以上铜层的序号必须依次为 1..=n；底层没有序号时不核对，只有一个铜层时没有可核对的。
#[test]
fn stack_order_numbers_must_match_positions() {
    let top = || layer(LayerRole::CopperTop, Some(1));
    let inner = |index| layer(LayerRole::CopperInner, Some(index));
    let bottom = |index| layer(LayerRole::CopperBottom, index);

    let paths = ["t.gbr", "i.gbr", "b.gbr"];
    let (order, diags) = stack_order(&[top(), inner(3), bottom(None)], &paths, None);
    assert_eq!(codes(&diags), ["layer_stackup_order_unknown"]);
    let diag = &diags[0];
    assert_eq!(order, ResultValue::Blocked(vec![diag.id.clone()]));
    assert_eq!(span_paths(diag), ["i.gbr"]);
    assert_eq!(diag.affected_outputs, [STACKUP, COPPER_COUNT]);
    assert_eq!(
        diag.message,
        "copper stack order is unknown: the layer numbers do not match the 3 identified copper \
         layers: i.gbr is numbered L3, expected L2; add the missing layers or declare every copper \
         layer with layer_role"
    );

    // 逐层列举以 DIAG_OUTPUTS_LISTED_MAX 为上限
    let layers: Vec<_> = [top()]
        .into_iter()
        .chain((3..104).map(inner))
        .chain([bottom(None)])
        .collect();
    let names: Vec<String> = (0..layers.len()).map(|i| format!("l{i}.gbr")).collect();
    let paths: Vec<&str> = names.iter().map(String::as_str).collect();
    let (_, diags) = stack_order(&layers, &paths, None);
    let message = &diags[0].message;
    let last = "l100.gbr is numbered L102, expected L101; and 1 more; add the missing layers";
    assert!(message.contains(last), "{message}");

    let paths = ["t.gbr", "i.gbr", "b.gbr"];
    for layers in [
        vec![top(), bottom(Some(2))],
        vec![top(), inner(2), bottom(None)],
        vec![inner(2)],
        vec![bottom(Some(4))],
    ] {
        let (order, diags) = stack_order(&layers, &paths[..layers.len()], None);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(order, ResultValue::Known((0..layers.len()).collect()));
    }
}

#[test]
fn job_layer_count_mismatch_warning() {
    let layers = [
        layer(LayerRole::CopperTop, Some(1)),
        layer(LayerRole::SoldermaskTop, None),
        layer(LayerRole::CopperBottom, Some(2)),
    ];
    let paths = ["top.gbr", "mask.gbr", "bot.gbr"];
    let (order, diags) = stack_order(&layers, &paths, Some(4));
    // 不阻断叠层顺序
    assert_eq!(order, ResultValue::Known(vec![1, 0, 2]));
    assert_eq!(codes(&diags), ["layer_job_layer_count_mismatch"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_job_layer_count_mismatch@-"));
    assert_eq!(diag.severity, Severity::Warning);
    assert!(diag.spans.is_empty());
    assert!(diag.affected_outputs.is_empty());
    assert_eq!(
        diag.message,
        "gbrjob declares 4 copper layers but 2 were identified"
    );

    let (_, diags) = stack_order(&layers, &paths, Some(2));
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn fixture_package_names_identify() {
    const G: FormatKind = FormatKind::Gerber;
    const E: FormatKind = FormatKind::Excellon;
    const MEDIUM: Confidence = Confidence::Medium;
    const LOW: Confidence = Confidence::Low;
    // 包内文件名、嗅探格式与期望的 role / copper_index / plating / detail / confidence
    type Row = (
        &'static str,
        FormatKind,
        LayerRole,
        Option<u32>,
        Option<Plating>,
        &'static str,
        Confidence,
    );
    let packages: [(&str, Vec<Row>, Vec<usize>); 3] = [
        (
            "kicad-style.zip",
            vec![
                (
                    "board-F_Cu.gbr",
                    G,
                    LayerRole::CopperTop,
                    Some(1),
                    None,
                    "kicad:F_Cu",
                    MEDIUM,
                ),
                (
                    "board-B_Cu.gbr",
                    G,
                    LayerRole::CopperBottom,
                    None,
                    None,
                    "kicad:B_Cu",
                    MEDIUM,
                ),
                (
                    "board-F_Mask.gbr",
                    G,
                    LayerRole::SoldermaskTop,
                    None,
                    None,
                    "kicad:F_Mask",
                    MEDIUM,
                ),
                (
                    "board-B_Mask.gbr",
                    G,
                    LayerRole::SoldermaskBottom,
                    None,
                    None,
                    "kicad:B_Mask",
                    MEDIUM,
                ),
                (
                    "board-F_Silkscreen.gbr",
                    G,
                    LayerRole::LegendTop,
                    None,
                    None,
                    "kicad:F_Silkscreen",
                    MEDIUM,
                ),
                (
                    "board-Edge_Cuts.gbr",
                    G,
                    LayerRole::Profile,
                    None,
                    None,
                    "kicad:Edge_Cuts",
                    MEDIUM,
                ),
                (
                    "board-PTH.drl",
                    E,
                    LayerRole::Drill,
                    None,
                    Some(Plating::Plated),
                    "kicad:PTH",
                    MEDIUM,
                ),
                (
                    "board-NPTH.drl",
                    E,
                    LayerRole::Drill,
                    None,
                    Some(Plating::NonPlated),
                    "kicad:NPTH",
                    MEDIUM,
                ),
            ],
            vec![4, 2, 0, 1, 3, 5, 7, 6],
        ),
        (
            "altium-style.zip",
            vec![
                (
                    "board.GTL",
                    G,
                    LayerRole::CopperTop,
                    Some(1),
                    None,
                    "altium:GTL",
                    MEDIUM,
                ),
                (
                    "board.GBL",
                    G,
                    LayerRole::CopperBottom,
                    None,
                    None,
                    "altium:GBL",
                    MEDIUM,
                ),
                (
                    "board.GTS",
                    G,
                    LayerRole::SoldermaskTop,
                    None,
                    None,
                    "altium:GTS",
                    MEDIUM,
                ),
                (
                    "board.GBS",
                    G,
                    LayerRole::SoldermaskBottom,
                    None,
                    None,
                    "altium:GBS",
                    MEDIUM,
                ),
                (
                    "board.GTO",
                    G,
                    LayerRole::LegendTop,
                    None,
                    None,
                    "altium:GTO",
                    MEDIUM,
                ),
                (
                    "board.GKO",
                    G,
                    LayerRole::Profile,
                    None,
                    None,
                    "altium:GKO",
                    LOW,
                ),
                (
                    "board.TXT",
                    E,
                    LayerRole::Drill,
                    None,
                    None,
                    "altium:TXT",
                    LOW,
                ),
            ],
            vec![4, 2, 0, 1, 3, 5, 6],
        ),
        (
            "eagle-style.zip",
            vec![
                (
                    "board.cmp",
                    G,
                    LayerRole::CopperTop,
                    Some(1),
                    None,
                    "eagle:cmp",
                    MEDIUM,
                ),
                (
                    "board.sol",
                    G,
                    LayerRole::CopperBottom,
                    None,
                    None,
                    "eagle:sol",
                    MEDIUM,
                ),
                (
                    "board.stc",
                    G,
                    LayerRole::SoldermaskTop,
                    None,
                    None,
                    "eagle:stc",
                    MEDIUM,
                ),
                (
                    "board.sts",
                    G,
                    LayerRole::SoldermaskBottom,
                    None,
                    None,
                    "eagle:sts",
                    MEDIUM,
                ),
                (
                    "board.drd",
                    E,
                    LayerRole::Drill,
                    None,
                    None,
                    "eagle:drd",
                    MEDIUM,
                ),
            ],
            vec![2, 0, 1, 3, 4],
        ),
    ];

    for (package, rows, want_order) in packages {
        // ingest 的包内 path 形如 "<zip>!/<member>"
        let paths: Vec<String> = rows
            .iter()
            .map(|row| format!("{package}!/{}", row.0))
            .collect();
        let inputs: Vec<IdentifyInput> = rows
            .iter()
            .zip(&paths)
            .map(|(row, path)| input(path, row.1, Vec::new()))
            .collect();
        let (layers, diags) = identify_layers(&inputs, &[]);
        assert!(diags.is_empty(), "{package}: {diags:?}");
        for ((name, _, role, copper_index, plating, detail, confidence), layer) in
            rows.iter().zip(&layers)
        {
            assert_eq!(layer.role, ResultValue::Known(*role), "{package}!/{name}");
            assert_eq!(layer.source, Some(Source::NamingRule), "{name}");
            assert_eq!(layer.detail.as_deref(), Some(*detail), "{name}");
            assert_eq!(layer.copper_index, *copper_index, "{name}");
            assert_eq!(layer.plating, *plating, "{name}");
            assert_eq!(layer.confidence, *confidence, "{name}");
            assert!(!layer.conflicted, "{name}");
        }

        let path_refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let (order, diags) = stack_order(&layers, &path_refs, None);
        assert!(diags.is_empty(), "{package}: {diags:?}");
        assert_eq!(order, ResultValue::Known(want_order), "{package}");
    }
}

#[test]
fn duplicate_role_warns_drill_split_allowed() {
    let top = |path: &str| {
        claim(
            Source::X2Attribute,
            LayerRole::CopperTop,
            Some(1),
            None,
            "Copper,L1,Top",
            Some(span(path, 40)),
        )
    };
    let inputs = [
        gerber("b-F_Cu.gbr", vec![top("b-F_Cu.gbr")]),
        gerber("a-F_Cu.gbr", vec![top("a-F_Cu.gbr")]),
        excellon(
            "board-PTH.drl",
            vec![claim(
                Source::X2Comment,
                LayerRole::Drill,
                None,
                Some(Plating::Plated),
                "Plated,1,2,PTH",
                Some(span("board-PTH.drl", 30)),
            )],
        ),
        excellon(
            "board-NPTH.drl",
            vec![claim(
                Source::X2Comment,
                LayerRole::Drill,
                None,
                Some(Plating::NonPlated),
                "NonPlated,1,2,NPTH",
                Some(span("board-NPTH.drl", 30)),
            )],
        ),
    ];
    let (layers, diags) = identify_layers(&inputs, &[]);
    for layer in &layers[..2] {
        assert_eq!(layer.role, ResultValue::Known(LayerRole::CopperTop));
        assert_eq!(layer.source, Some(Source::X2Attribute));
        assert!(!layer.conflicted);
    }
    assert_eq!(layers[2].role, ResultValue::Known(LayerRole::Drill));
    assert_eq!(layers[2].plating, Some(Plating::Plated));
    assert_eq!(layers[3].role, ResultValue::Known(LayerRole::Drill));
    assert_eq!(layers[3].plating, Some(Plating::NonPlated));

    // 钻孔按 PTH / NPTH 拆成两个文件是正常的，不报重复
    assert_eq!(codes(&diags), ["layer_role_duplicate"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_role_duplicate@a-F_Cu.gbr:0"));
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(diag.spans[0].path, "a-F_Cu.gbr");
    assert_eq!(diag.chosen, None);
    assert!(diag.affected_outputs.is_empty());
    assert!(diag.resolve_with.is_empty());
    let candidates: Vec<Vec<(&str, &str)>> = diag.candidates.iter().map(interp).collect();
    assert_eq!(
        candidates,
        [[("path", "a-F_Cu.gbr")], [("path", "b-F_Cu.gbr")]]
    );
    assert_eq!(evidence_sources(&diag.candidates[0]), [Source::X2Attribute]);
    assert_eq!(
        diag.message,
        "2 files have the same layer function copper_top"
    );
}

#[test]
fn stack_order_duplicate_copper_top_blocked() {
    let paths = ["a-F_Cu.gbr", "b-F_Cu.gbr", "c-B_Cu.gbr"];
    let inputs: Vec<IdentifyInput> = paths.iter().map(|p| gerber(p, vec![])).collect();
    let (layers, identify_diags) = identify_layers(&inputs, &[]);
    assert_eq!(codes(&identify_diags), ["layer_role_duplicate"]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layers[1].role, ResultValue::Known(LayerRole::CopperTop));

    let (order, diags) = stack_order(&layers, &paths, None);
    assert_eq!(codes(&diags), ["layer_stackup_order_unknown"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_stackup_order_unknown@a-F_Cu.gbr:0"));
    assert_eq!(order, ResultValue::Blocked(vec![diag.id.clone()]));
    assert_eq!(serde_json::to_value(&order).unwrap(), Value::Null);
    assert_eq!(diag.affected_outputs, [STACKUP, COPPER_COUNT]);
    assert_eq!(span_paths(diag), ["a-F_Cu.gbr", "b-F_Cu.gbr"]);
    assert_eq!(
        diag.message,
        "copper stack order is unknown: copper layers at the same position: a-F_Cu.gbr, b-F_Cu.gbr"
    );
}

#[test]
fn naming_index_absent_agrees_with_x2() {
    // KiCad 包的 B_Cu：X2 与 gbrjob 都是 Copper,L2,Bot，文件名规则不给序号，三者相容
    let path = "kicad-style.zip!/board-B_Cu.gbr";
    let x2 = claim(
        Source::X2Attribute,
        LayerRole::CopperBottom,
        Some(2),
        None,
        "Copper,L2,Bot",
        Some(span(path, 120)),
    );
    let job = claim(
        Source::Gbrjob,
        LayerRole::CopperBottom,
        Some(2),
        None,
        "Copper,L2,Bot",
        Some(span("kicad-style.zip!/board-job.gbrjob", 610)),
    );
    let (layers, diags) = identify_layers(&[gerber(path, vec![x2, job])], &[]);
    assert!(diags.is_empty(), "{diags:?}");
    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::CopperBottom));
    assert_eq!(layer.copper_index, Some(2));
    assert_eq!(layer.source, Some(Source::X2Attribute));
    assert_eq!(layer.confidence, Confidence::High);
    assert!(!layer.conflicted);
    assert_eq!(layer.claims.len(), 3);
}

#[test]
fn plating_disagreement_conflicts() {
    let path = "board-PTH.drl";
    let comment = claim(
        Source::X2Comment,
        LayerRole::Drill,
        None,
        Some(Plating::NonPlated),
        "NonPlated,1,2,NPTH",
        Some(span(path, 30)),
    );
    let (layers, diags) = identify_layers(&[excellon(path, vec![comment])], &[]);
    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::Drill));
    assert_eq!(layer.plating, Some(Plating::NonPlated));
    assert_eq!(layer.source, Some(Source::X2Comment));
    assert!(layer.conflicted);

    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    let diag = &diags[0];
    assert_eq!(
        diag.chosen,
        Some(Chosen {
            index: 0,
            source: Source::X2Comment
        })
    );
    let [adopted, opposing] = &diag.candidates[..] else {
        panic!("two candidates expected");
    };
    assert_eq!(
        interp(adopted),
        [
            ("layer_role", "NonPlated:1:2:NPTH"),
            ("plating", "non_plated"),
            ("role", "drill")
        ]
    );
    // Altium 的 DRL 规则不给镀铜状态，与采用值相容
    assert_eq!(
        evidence_sources(adopted),
        [Source::X2Comment, Source::NamingRule]
    );
    assert_eq!(interp(opposing), [("plating", "plated"), ("role", "drill")]);
    assert_eq!(
        opposing.evidence[0].provenance.detail.as_deref(),
        Some("kicad:PTH")
    );
    assert_eq!(resolve_values(diag), ["board-PTH.drl=NonPlated:1:2:NPTH"]);
}

#[test]
fn naming_decided_conflict_has_no_chosen() {
    // KiCad 层名（Exact）与 Altium 扩展名（Weak）不一致：由文件名规则决定，chosen 为 null
    let path = "board-F_Mask.GKO";
    let (layers, diags) = identify_layers(&[gerber(path, vec![])], &[]);
    let layer = &layers[0];
    assert_eq!(layer.role, ResultValue::Known(LayerRole::SoldermaskTop));
    assert_eq!(layer.source, Some(Source::NamingRule));
    assert_eq!(layer.detail.as_deref(), Some("kicad:F_Mask"));
    assert_eq!(layer.confidence, Confidence::Medium);
    assert!(layer.conflicted);

    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    let diag = &diags[0];
    assert_eq!(diag.chosen, None);
    assert!(diag.candidates[0].recommended);
    assert_eq!(
        interp(&diag.candidates[0]),
        [("layer_role", "Soldermask:Top"), ("role", "soldermask_top")]
    );
    assert_eq!(
        interp(&diag.candidates[1]),
        [("layer_role", "Profile:NP"), ("role", "profile")]
    );
    assert_eq!(diag.candidates[1].confidence, Confidence::Low);
}

/// 文件头声明与 Exact 文件名规则同级，低于 X2 与 gbrjob；chosen 不来自文件头。
#[test]
fn header_claims_rank_with_exact_names() {
    let path = "a.art";
    let etch = |path: &str| {
        claim(
            Source::G04Metadata,
            LayerRole::CopperTop,
            Some(1),
            None,
            "allegro:ETCH/TOP",
            Some(span(path, 64)),
        )
    };
    let bottom = |source| {
        claim(
            source,
            LayerRole::CopperBottom,
            Some(2),
            None,
            "Copper,L2,Bot",
            None,
        )
    };

    let (layers, diags) = identify_layers(&[gerber(path, vec![etch(path)])], &[]);
    assert_eq!(codes(&diags), [""; 0]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layers[0].source, Some(Source::G04Metadata));
    assert_eq!(layers[0].confidence, Confidence::Medium);

    for source in [Source::X2Attribute, Source::Gbrjob] {
        let input = gerber(path, vec![etch(path), bottom(source)]);
        let (layers, diags) = identify_layers(&[input], &[]);
        assert_eq!(layers[0].source, Some(source));
        assert_eq!(codes(&diags), ["layer_role_conflict"]);
        assert_eq!(diags[0].chosen.is_some(), source == Source::X2Attribute);
        assert_eq!(
            evidence_sources(&diags[0].candidates[1]),
            [Source::G04Metadata]
        );
        assert_eq!(resolve_values(&diags[0])[1], "a.art=Copper:L1:Top");
    }

    // 同级矛盾阻断；弱规则让位
    let (layers, diags) = identify_layers(&[gerber("a.GBL", vec![etch("a.GBL")])], &[]);
    assert!(layers[0].role.is_blocked());
    assert_eq!(codes(&diags), ["layer_role_ambiguous"]);
    let (layers, diags) = identify_layers(&[gerber("a.GKO", vec![etch("a.GKO")])], &[]);
    assert_eq!(layers[0].source, Some(Source::G04Metadata));
    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    assert_eq!(diags[0].chosen, None);
}

#[test]
fn header_issue_explains_unknown_role() {
    let at = span("a.art", 64);
    let input = |path: &str| IdentifyInput {
        header_issue: Some(HeaderIssue {
            reason: "some reason",
            span: at.clone(),
            allows_name: None,
            mixed_outline: false,
        }),
        ..gerber(path, vec![])
    };
    let (_, plain) = identify_layers(&[gerber("a.art", vec![])], &[]);
    let (layers, diags) = identify_layers(&[input("a.art")], &[]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Unknown));
    assert_eq!(codes(&diags), ["layer_role_unknown"]);
    assert_eq!(
        diags[0].message,
        "some reason; declare the layer with layer_role"
    );
    assert_eq!(diags[0].spans, std::slice::from_ref(&at));
    assert_eq!(diags[0].resolve_with, plain[0].resolve_with);

    // 有其他来源时不出诊断
    let (_, diags) = identify_layers(&[input("board-F_Cu.gbr")], &[]);
    assert_eq!(codes(&diags), [""; 0]);
}

#[test]
fn invalid_declarations_reported() {
    // 不合法的 layer_role 覆盖：不产生 claim，回落到文件名规则
    let (layers, diags) = identify_layers(
        &[gerber("board-F_Cu.gbr", vec![])],
        &[layer_role("board-F_Cu.gbr", "copper_top")],
    );
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layers[0].source, Some(Source::NamingRule));
    assert_eq!(codes(&diags), ["layer_file_function_invalid"]);
    assert_eq!(diags[0].id, id("layer_file_function_invalid@-"));
    assert!(diags[0].spans.is_empty());
    assert!(diags[0]
        .message
        .starts_with("layer_role override for board-F_Cu.gbr ignored: "));

    // 文件属性：只取 .FileFunction，不合法的值出诊断
    let path = "board-B_Cu.gbr";
    let pos = |byte_start: u64, line: u32| SrcPos {
        byte_start,
        byte_end: byte_start + 26,
        line,
        col: 1,
    };
    let attribute = |name: &str, fields: &[&str], source: Source, pos: SrcPos| FileAttribute {
        name: name.to_owned(),
        fields: fields.iter().map(|f| (*f).to_owned()).collect(),
        source,
        pos,
    };
    let attrs = [
        attribute(
            ".GenerationSoftware",
            &["KiCad", "Pcbnew", "9.0.0"],
            Source::X2Attribute,
            pos(0, 1),
        ),
        attribute(
            ".FileFunction",
            &["Copper", "L2", "Bot"],
            Source::X2Attribute,
            pos(96, 4),
        ),
        attribute(
            ".FileFunction",
            &["Copper", "L0", "Top"],
            Source::X2Comment,
            pos(200, 7),
        ),
    ];
    let (claims, diags) = claims_from_file_attrs(path, &attrs);
    assert_eq!(
        claims,
        [claim(
            Source::X2Attribute,
            LayerRole::CopperBottom,
            Some(2),
            None,
            "Copper,L2,Bot",
            Some(pos(96, 4).to_span(path)),
        )]
    );
    assert_eq!(codes(&diags), ["layer_file_function_invalid"]);
    assert_eq!(
        diags[0].id,
        id("layer_file_function_invalid@board-B_Cu.gbr:200")
    );
    assert_eq!(diags[0].spans, [pos(200, 7).to_span(path)]);
    assert!(diags[0]
        .message
        .starts_with(".FileFunction attribute ignored: "));

    // gbrjob 声明
    let job_span = span("board-job.gbrjob", 610);
    assert_eq!(
        claim_from_job("Copper,L2,Bot", job_span.clone()).unwrap(),
        claim(
            Source::Gbrjob,
            LayerRole::CopperBottom,
            Some(2),
            None,
            "Copper,L2,Bot",
            Some(job_span),
        )
    );
    let err = claim_from_job("Copper,L0,Top", span("board-job.gbrjob", 700)).unwrap_err();
    assert_eq!(err.code.as_str(), "layer_file_function_invalid");
    assert_eq!(
        err.id,
        id("layer_file_function_invalid@board-job.gbrjob:700")
    );
    assert!(err.message.starts_with("gbrjob FileFunction ignored: "));
}

#[test]
fn trailing_spaces_in_last_file_function_field() {
    let path = "bottom.gbr";
    let pos = SrcPos {
        byte_start: 0,
        byte_end: 44,
        line: 1,
        col: 1,
    };
    let run = |fields: &[&str]| {
        let attrs = [FileAttribute {
            name: ".FileFunction".to_owned(),
            fields: fields.iter().map(|f| (*f).to_owned()).collect(),
            source: Source::X2Comment,
            pos,
        }];
        claims_from_file_attrs(path, &attrs)
    };
    for bottom in ["Bot", "Bot ", "Bot  "] {
        let (claims, diags) = run(&["Copper", "L2", bottom]);
        assert_eq!(codes(&diags), [""; 0], "{bottom:?}");
        assert_eq!(
            claims,
            [claim(
                Source::X2Comment,
                LayerRole::CopperBottom,
                Some(2),
                None,
                "Copper,L2,Bot",
                Some(pos.to_span(path)),
            )]
        );
    }

    // 其他位置的空格、其他空白与本来就不合法的值仍被拒绝，消息中为属性原文
    for (fields, raw) in [
        (["Copper ", "L2", "Bot"], "Copper ,L2,Bot"),
        (["Copper", "L2", "Bot\t"], "Copper,L2,Bot\\t"),
        (["Copper", "L2", " Bot"], "Copper,L2, Bot"),
        (["Copper", "L0", "Top "], "Copper,L0,Top "),
    ] {
        let (claims, diags) = run(&fields);
        assert_eq!(claims, [], "{raw}");
        assert_eq!(codes(&diags), ["layer_file_function_invalid"], "{raw}");
        let start = format!(".FileFunction attribute ignored: invalid file function \"{raw}\": ");
        assert!(diags[0].message.starts_with(&start), "{}", diags[0].message);
    }

    // 覆盖值与 gbrjob 不放宽
    let (layers, diags) = identify_layers(
        &[gerber("x.gbr", vec![])],
        &[layer_role("x.gbr", "Copper:L2:Bot ")],
    );
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Unknown));
    assert_eq!(
        codes(&diags),
        ["layer_file_function_invalid", "layer_role_unknown"]
    );
    assert!(claim_from_job("Copper,L2,Bot ", span("board-job.gbrjob", 0)).is_err());
}

#[test]
fn component_layer_file_function_from_declaration() {
    // X2 元件层：角色仍为 other，file_function() 保留层号与面
    let path = "assembly-top.gbr";
    let attrs = [FileAttribute {
        name: ".FileFunction".to_owned(),
        fields: ["Component", "L1", "Top"].map(str::to_owned).to_vec(),
        source: Source::X2Attribute,
        pos: SrcPos {
            byte_start: 0,
            byte_end: 32,
            line: 1,
            col: 1,
        },
    }];
    let (claims, diags) = claims_from_file_attrs(path, &attrs);
    assert!(diags.is_empty(), "{diags:?}");
    let (layers, diags) = identify_layers(&[gerber(path, claims)], &[]);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Other));
    assert_eq!(layers[0].source, Some(Source::X2Attribute));
    assert_eq!(
        layers[0].file_function(),
        Some(FileFunction::Component {
            index: 1,
            side: LayerSide::Top
        })
    );
    assert_eq!(serde_json::to_value(&layers[0]).unwrap()["role"], "other");

    // gbrjob 声明同样可取回
    let job = claim_from_job("Component,L1,Bot", span("board-job.gbrjob", 610)).unwrap();
    let (layers, _) = identify_layers(&[gerber("assembly-bot.gbr", vec![job])], &[]);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Other));
    assert_eq!(
        layers[0].file_function(),
        Some(FileFunction::Component {
            index: 1,
            side: LayerSide::Bottom
        })
    );

    // user_override 用冒号原文
    let path = "fab.gbr";
    let (layers, diags) = identify_layers(
        &[gerber(path, vec![])],
        &[layer_role(path, "Component:L2:Bot")],
    );
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Other));
    assert_eq!(layers[0].source, Some(Source::UserOverride));
    assert_eq!(
        layers[0].file_function(),
        Some(FileFunction::Component {
            index: 2,
            side: LayerSide::Bottom
        })
    );

    // 文件名规则识别的层没有 .FileFunction
    let (layers, _) = identify_layers(&[gerber("board-F_Cu.gbr", vec![])], &[]);
    assert_eq!(layers[0].source, Some(Source::NamingRule));
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layers[0].file_function(), None);
}

/// 无 X2 的 Altium 包：只有 GM1，没有 GKO。
fn gm1_board() -> Vec<IdentifyInput> {
    vec![
        gerber("board.GTL", vec![]),
        gerber("board.GBL", vec![]),
        gerber("board.GM1", vec![]),
    ]
}

#[test]
fn gm1_outline_fallback_promotes_without_profile() {
    let (layers, diags) = identify_layers_with_job(&gm1_board(), &[], false);

    let gm1 = &layers[2];
    assert_eq!(gm1.role, ResultValue::Known(LayerRole::Profile));
    assert_eq!(gm1.copper_index, None);
    assert_eq!(gm1.source, Some(Source::NamingRule));
    assert_eq!(gm1.detail.as_deref(), Some("altium:GM1"));
    assert_eq!(gm1.confidence, Confidence::Low);
    assert!(gm1.conflicted);
    assert!(gm1.inferred);
    assert!(!layers[0].inferred && !layers[1].inferred);
    // 按优先级排列：tier 3 的 GM<n> 在前，tier 4 的回退声明在后
    assert_eq!(
        gm1.claims,
        [
            naming(LayerRole::Other, None, None, "altium:GM<n>", false),
            naming(LayerRole::Profile, None, None, "altium:GM1", true),
        ]
    );
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layers[1].role, ResultValue::Known(LayerRole::CopperBottom));

    assert_eq!(codes(&diags), ["layer_role_conflict"]);
    let diag = &diags[0];
    assert_eq!(diag.id, id("layer_role_conflict@board.GM1:0"));
    assert_eq!(diag.severity, Severity::Warning);
    assert!(diag.affected_outputs.is_empty());
    assert_eq!(diag.chosen, None);
    assert_eq!(
        diag.message,
        "no layer is identified as Profile and no gbrjob declares the board size: adopted profile (altium:GM1) as an inferred board outline"
    );
    assert_eq!(diag.candidates.len(), 2);
    assert!(diag.candidates[0].recommended);
    assert!(!diag.candidates[1].recommended);
    assert_eq!(
        interp(&diag.candidates[0]),
        [("layer_role", "Profile:NP"), ("role", "profile")]
    );
    assert_eq!(diag.candidates[0].confidence, Confidence::Low);
    assert_eq!(interp(&diag.candidates[1]), [("role", "other")]);
    assert_eq!(diag.candidates[1].confidence, Confidence::Medium);
    assert_eq!(
        resolve_values(diag),
        ["board.GM1=Profile:NP", "board.GM1=Other"]
    );
}

/// layer_role 确认 GM1 是板框后为用户声明，不再是推断。
#[test]
fn gm1_confirmed_by_layer_role_is_not_inferred() {
    let overrides = [layer_role("board.GM1", "Profile:NP")];
    let (layers, _) = identify_layers_with_job(&gm1_board(), &overrides, false);
    assert_eq!(layers[2].role, ResultValue::Known(LayerRole::Profile));
    assert_eq!(layers[2].source, Some(Source::UserOverride));
    assert!(layers.iter().all(|l| !l.inferred));
}

/// 只输入一个 GM1 文件时不是整板（同 inspect 板框的单文件豁免）：不回退，保持 Other、无诊断。
#[test]
fn gm1_outline_fallback_skipped_for_single_file() {
    let inputs = [gerber("board.GM1", vec![])];
    let (layers, diags) = identify_layers_with_job(&inputs, &[], false);
    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::Other));
    assert_eq!(layers[0].detail.as_deref(), Some("altium:GM<n>"));
    assert_eq!(layers[0].confidence, Confidence::Medium);
    assert!(!layers[0].conflicted);
    assert!(!layers[0].inferred);
    assert!(layers[0].claims.iter().all(|c| c.detail != "altium:GM1"));
    assert!(diags.is_empty(), "{diags:?}");
}

/// 同为 tier 3 的 KiCad F_Cu 与 Altium GM<n> 互不相容 → 阻断；阻断层不是 Other，不回退。
#[test]
fn gm1_outline_fallback_skipped_when_role_blocked() {
    let inputs = [
        gerber("board.GTL", vec![]),
        gerber("board-F_Cu.GM1", vec![]),
    ];
    let (layers, diags) = identify_layers_with_job(&inputs, &[], false);
    let gm1 = &layers[1];
    assert!(gm1.role.is_blocked(), "{:?}", gm1.role);
    assert!(layers.iter().all(|l| !l.inferred));
    assert!(gm1.claims.iter().all(|c| c.detail != "altium:GM1"));
    assert_eq!(codes(&diags), ["layer_role_ambiguous"]);
}

#[test]
fn gm1_outline_fallback_skipped_when_job_has_size() {
    let (layers, diags) = identify_layers_with_job(&gm1_board(), &[], true);
    assert_eq!(layers[2].role, ResultValue::Known(LayerRole::Other));
    assert_eq!(layers[2].detail.as_deref(), Some("altium:GM<n>"));
    assert_eq!(layers[2].confidence, Confidence::Medium);
    assert!(!layers[2].conflicted);
    assert!(layers.iter().all(|l| !l.inferred));
    assert!(diags.is_empty());
    // 旧入口 = job_has_size true，不回退
    assert_eq!(
        identify_layers(&gm1_board(), &[]),
        identify_layers_with_job(&gm1_board(), &[], true)
    );
}

#[test]
fn gm1_outline_fallback_skipped_with_gko_profile() {
    let inputs = [
        gerber("board.GTL", vec![]),
        gerber("board.GBL", vec![]),
        gerber("board.GKO", vec![]),
        gerber("board.GM1", vec![]),
    ];
    let (layers, diags) = identify_layers_with_job(&inputs, &[], false);
    assert_eq!(layers[2].role, ResultValue::Known(LayerRole::Profile));
    assert_eq!(layers[2].detail.as_deref(), Some("altium:GKO"));
    assert_eq!(layers[3].role, ResultValue::Known(LayerRole::Other));
    assert!(!layers[3].conflicted);
    assert!(layers.iter().all(|l| !l.inferred));
    assert!(diags.is_empty());
}

#[test]
fn gm1_outline_fallback_skipped_with_two_gm1() {
    let inputs = [
        gerber("board.GTL", vec![]),
        gerber("a/board.GM1", vec![]),
        gerber("b/board.GM1", vec![]),
    ];
    let (layers, diags) = identify_layers_with_job(&inputs, &[], false);
    assert_eq!(layers[1].role, ResultValue::Known(LayerRole::Other));
    assert_eq!(layers[2].role, ResultValue::Known(LayerRole::Other));
    assert!(layers.iter().all(|l| !l.inferred));
    assert!(diags.is_empty());
}

#[test]
fn gm1_outline_fallback_skipped_with_declared_claims() {
    let declared = |source: Source, at: &str| {
        vec![
            gerber("board.GTL", vec![]),
            gerber("board.GBL", vec![]),
            gerber(
                "board.GM1",
                vec![claim(
                    source,
                    LayerRole::Other,
                    None,
                    None,
                    "Other,Mechanical1",
                    Some(span(at, 0)),
                )],
            ),
        ]
    };
    let x2 = declared(Source::X2Attribute, "board.GM1");
    let job = declared(Source::Gbrjob, "board.gbrjob");
    let plain = gm1_board();
    let overrides = [layer_role("board.GM1", "Other")];
    let cases: [(&str, &[IdentifyInput], &[FileOverride]); 3] = [
        ("x2", &x2, &[]),
        ("gbrjob", &job, &[]),
        ("override", &plain, &overrides),
    ];
    for (name, inputs, overrides) in cases {
        let (layers, diags) = identify_layers_with_job(inputs, overrides, false);
        let gm1 = &layers[2];
        assert_eq!(gm1.role, ResultValue::Known(LayerRole::Other), "{name}");
        assert!(layers.iter().all(|l| !l.inferred), "{name}");
        assert!(
            gm1.claims.iter().all(|c| c.detail != "altium:GM1"),
            "{name}"
        );
        assert!(
            !codes(&diags).contains(&"layer_role_conflict"),
            "{name}: {diags:?}"
        );
    }
}

#[test]
fn eagle9_names_agree_with_x2_without_conflict() {
    let inputs = [
        gerber(
            "copper_top.gbr",
            vec![claim(
                Source::X2Comment,
                LayerRole::CopperTop,
                Some(1),
                None,
                "Copper,L1,Top,Mixed",
                Some(span("copper_top.gbr", 0)),
            )],
        ),
        gerber(
            "copper_bottom.gbr",
            vec![claim(
                Source::X2Comment,
                LayerRole::CopperBottom,
                Some(2),
                None,
                "Copper,L2,Bot,Mixed",
                Some(span("copper_bottom.gbr", 0)),
            )],
        ),
        gerber(
            "profile.gbr",
            vec![claim(
                Source::X2Comment,
                LayerRole::Profile,
                None,
                None,
                "Profile,NP",
                Some(span("profile.gbr", 0)),
            )],
        ),
        excellon("drills.xln", vec![]),
    ];
    let (layers, diags) = identify_layers(&inputs, &[]);
    assert!(diags.is_empty(), "{diags:?}");

    assert_eq!(layers[0].role, ResultValue::Known(LayerRole::CopperTop));
    assert_eq!(layers[0].copper_index, Some(1));
    assert_eq!(layers[0].source, Some(Source::X2Comment));
    assert!(!layers[0].conflicted);
    assert!(layers[0]
        .claims
        .iter()
        .any(|c| c.detail == "eagle:copper_top"));

    assert_eq!(layers[1].role, ResultValue::Known(LayerRole::CopperBottom));
    assert_eq!(layers[1].copper_index, Some(2));
    assert!(!layers[1].conflicted);

    assert_eq!(layers[2].role, ResultValue::Known(LayerRole::Profile));
    assert!(!layers[2].conflicted);
    assert!(layers[2].claims.iter().any(|c| c.detail == "eagle:profile"));

    assert_eq!(layers[3].role, ResultValue::Known(LayerRole::Drill));
    assert_eq!(layers[3].detail.as_deref(), Some("eagle:drills"));
    assert_eq!(layers[3].confidence, Confidence::Low);
}
