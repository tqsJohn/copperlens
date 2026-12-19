//! audit 的预算与 prepared package：铜层阶段与 `measure --only min_spacing` 逐层同一准入、阻焊 /
//! 丝印层的独立配额、包级耗尽与闸门阻断的诊断指向 audit 输出、展开权重共用一个包级 WorkMeter。
//! 极性闸门用测试内定义的函数（不依赖 Gates::DEFAULT 的桩）。所有者：TASK-006

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::budget::AuditBudget;
use copperlens_engine::audit::prepare::{
    layer_output, prepare_with_gates, Gates, LayerGeometry, PreparedLayer, PreparedPackage,
};
use copperlens_engine::load::{load_board, LoadedBoard};
use copperlens_engine::measure::budget::Limits;
use copperlens_engine::measure::{estimate_layers, run_with_limits};
use copperlens_geom::expand::{self, ExpandBudget, WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_model::board::LayerContent;
use copperlens_model::diag::{AuditCode, DiagCode, Diagnostic, MeasureCode};
use copperlens_model::graphics::GerberDoc;
use copperlens_model::layer::LayerSide;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, MeasureKind, MeasureRequest, ProfileId};
use serde_json::Value;
use tempfile::TempDir;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

/// 最小 Gerber：文件功能（使角色可识别）、文件极性与 0.6 mm 圆光圈的 body。
fn gerber(function: &str, polarity: &str, body: &str) -> String {
    format!(
        "%TF.FileFunction,{function}*%\n%TF.FilePolarity,{polarity}*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.6*%\nD10*\n{body}M02*\n"
    )
}

/// 两面各有铜层、阻焊层、丝印层的包（写到 dir）。
fn two_sided(dir: &Path) -> Vec<PathBuf> {
    let pads = "X1000000Y1000000D03*\nX3000000Y1000000D03*\n";
    vec![
        write(
            dir,
            "bot_cu.gbr",
            &gerber("Copper,L2,Bot", "Positive", pads),
        ),
        write(
            dir,
            "top_cu.gbr",
            &gerber("Copper,L1,Top", "Positive", pads),
        ),
        write(
            dir,
            "bot_mask.gbr",
            &gerber("Soldermask,Bot", "Negative", pads),
        ),
        write(
            dir,
            "top_mask.gbr",
            &gerber("Soldermask,Top", "Negative", pads),
        ),
        write(dir, "bot_silk.gbr", &gerber("Legend,Bot", "Positive", pads)),
        write(dir, "top_silk.gbr", &gerber("Legend,Top", "Positive", pads)),
    ]
}

fn kicad() -> Vec<PathBuf> {
    vec![fixture("generated/packages/kicad-style")]
}

fn params(inputs: &[PathBuf], checks: &[AuditCheck]) -> AuditParams {
    AuditParams {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        profile: Some(ProfileId::Jlcpcb),
        profile_file: None,
        copper_weight: None,
        mask_color: None,
        edge_type: None,
        checks: checks.to_vec(),
        layer: Vec::new(),
    }
}

fn load(inputs: &[PathBuf]) -> LoadedBoard {
    load_board(inputs, &[]).expect("loads")
}

fn open_gate(_: &str, _: &GerberDoc, _: &[Diagnostic]) -> Option<Diagnostic> {
    None
}

/// 放行全部阻焊 / 丝印层的闸门。
const OPEN: Gates = Gates {
    mask: open_gate,
    legend: open_gate,
};

fn polarity_gate(path: &str, _: &GerberDoc, _: &[Diagnostic]) -> Option<Diagnostic> {
    Some(Diagnostic::new(
        AuditCode::MaskPolarityUnsupported,
        format!("layer {path}: polarity not supported (test gate)"),
    ))
}

/// 阻断全部阻焊 / 丝印层的闸门。
const BLOCKING: Gates = Gates {
    mask: polarity_gate,
    legend: polarity_gate,
};

fn prepared<'b>(
    loaded: &'b LoadedBoard,
    inputs: &[PathBuf],
    checks: &[AuditCheck],
    limits: &Limits,
    gates: &Gates,
) -> (PreparedPackage<'b>, AuditBudget, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let (pkg, budget) =
        prepare_with_gates(loaded, &params(inputs, checks), limits, gates, &mut diags);
    (pkg, budget, diags)
}

fn is_ready(l: &PreparedLayer<'_>) -> bool {
    matches!(l.geometry, LayerGeometry::Ready { .. })
}

fn is_blocked(l: &PreparedLayer<'_>) -> bool {
    matches!(l.geometry, LayerGeometry::Blocked)
}

fn is_skipped(l: &PreparedLayer<'_>) -> bool {
    matches!(l.geometry, LayerGeometry::Skipped)
}

fn with_code(diags: &[Diagnostic], code: impl Into<DiagCode>) -> Vec<&Diagnostic> {
    let code = code.into();
    diags.iter().filter(|d| d.code == code).collect()
}

fn budget_code() -> DiagCode {
    DiagCode::from(MeasureCode::WorkBudgetExceeded)
}

/// 恰有一条 code 诊断阻断 output，返回它的 affected_outputs。
fn blocker_outputs(diags: &[Diagnostic], code: DiagCode, output: &str) -> Vec<String> {
    let hits: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| d.code == code && d.affected_outputs.iter().any(|o| o == output))
        .collect();
    assert_eq!(hits.len(), 1, "{output}: {diags:#?}");
    hits[0].affected_outputs.clone()
}

fn min_spacing_request(inputs: &[PathBuf]) -> MeasureRequest {
    MeasureRequest {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        only: vec![MeasureKind::MinSpacing],
        layer: Vec::new(),
    }
}

/// `measure --only min_spacing` 中 min_spacing 为 null 的层与其中被 measure_work_budget_exceeded
/// 阻断的层。
fn measure_blocked(inputs: &[PathBuf], limits: &Limits) -> (Vec<String>, Vec<String>) {
    let out = run_with_limits(&min_spacing_request(inputs), limits).expect("measure succeeds");
    let out: Value = serde_json::from_str(&success_json("measure", out).expect("serializes"))
        .expect("envelope is JSON");
    let blocked: Vec<String> = out["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .filter(|l| l["min_spacing"].is_null())
        .map(|l| l["path"].as_str().expect("path").to_owned())
        .collect();
    let refused = blocked
        .iter()
        .filter(|path| {
            let output = format!("layer:{path}/min_spacing");
            out["diagnostics"]
                .as_array()
                .expect("diagnostics")
                .iter()
                .any(|d| {
                    d["code"] == "measure_work_budget_exceeded"
                        && d["affected_outputs"]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|o| o == output.as_str()))
                })
        })
        .cloned()
        .collect();
    (blocked, refused)
}

/// audit 的铜层中 Blocked 的层与其中被 measure_work_budget_exceeded 阻断的层。
fn audit_blocked(inputs: &[PathBuf], limits: &Limits) -> (Vec<String>, Vec<String>) {
    let loaded = load(inputs);
    let (pkg, _, diags) = prepared(&loaded, inputs, &[AuditCheck::CopperSpacing], limits, &OPEN);
    let blocked: Vec<String> = pkg
        .copper
        .iter()
        .filter(|l| is_blocked(l))
        .map(|l| l.path.to_owned())
        .collect();
    let refused = blocked
        .iter()
        .filter(|path| {
            let output = layer_output(path, AuditCheck::CopperSpacing);
            with_code(&diags, MeasureCode::WorkBudgetExceeded)
                .iter()
                .any(|d| d.affected_outputs.contains(&output))
        })
        .cloned()
        .collect();
    (blocked, refused)
}

#[test]
fn copper_stage_matches_measure_admission() {
    let inputs = kicad();
    let estimates = estimate_layers(&min_spacing_request(&inputs)).expect("estimates");
    assert_eq!(estimates.len(), 2, "{estimates:?}");
    let c1 = estimates[0].1.compose_ticks();
    assert!(c1 > 0);

    // 包级只够第 1 层：第 2 层在两边都按包级拒绝
    let tight = Limits {
        package_ticks: c1,
        package_ticks_per_layer: 1,
        ..Limits::DEFAULT
    };
    let (m_blocked, m_refused) = measure_blocked(&inputs, &tight);
    let (a_blocked, a_refused) = audit_blocked(&inputs, &tight);
    assert_eq!(m_refused, vec![estimates[1].0.clone()]);
    assert_eq!(m_blocked, m_refused);
    assert_eq!(a_blocked, m_blocked);
    assert_eq!(a_refused, m_refused);

    // 默认上限：两边都全部准入，audit 结算的合成 tick 等于 measure 的估计
    let (m_blocked, _) = measure_blocked(&inputs, &Limits::DEFAULT);
    assert!(m_blocked.is_empty(), "{m_blocked:?}");
    let loaded = load(&inputs);
    let (pkg, _, diags) = prepared(
        &loaded,
        &inputs,
        &[AuditCheck::CopperSpacing],
        &Limits::DEFAULT,
        &OPEN,
    );
    assert!(with_code(&diags, MeasureCode::WorkBudgetExceeded).is_empty());
    let got: Vec<(&str, u64)> = pkg
        .copper
        .iter()
        .inspect(|l| assert!(is_ready(l), "{}", l.path))
        .map(|l| (l.path, l.compose_ticks))
        .collect();
    let want: Vec<(&str, u64)> = estimates
        .iter()
        .map(|(path, cost)| (path.as_str(), cost.compose_ticks()))
        .collect();
    assert_eq!(got, want);
}

#[test]
fn aux_layers_get_their_own_quota() {
    let inputs = kicad();
    let estimates = estimate_layers(&min_spacing_request(&inputs)).expect("estimates");
    let c_total: u64 = estimates.iter().map(|(_, c)| c.compose_ticks()).sum();
    let loaded = load(&inputs);
    let checks = [AuditCheck::CopperSpacing, AuditCheck::MaskBridge];
    let quota = |per_layer: u64| Limits {
        package_ticks: c_total,
        package_ticks_per_layer: per_layer,
        ..Limits::DEFAULT
    };

    // 铜层恰好用完 P(n_cu)；每层配额为 0 时两个阻焊层都按包级拒绝
    let (pkg, budget, diags) = prepared(&loaded, &inputs, &checks, &quota(0), &OPEN);
    assert_eq!(budget.capacity(), c_total);
    assert_eq!(budget.remaining(), 0);
    assert!(pkg.copper.iter().all(is_ready));
    assert_eq!(pkg.masks.len(), 2);
    assert!(pkg.masks.iter().all(is_blocked));
    assert!(pkg.legends.iter().all(is_skipped));
    for mask in &pkg.masks {
        let output = layer_output(mask.path, AuditCheck::MaskBridge);
        assert_eq!(
            blocker_outputs(&diags, budget_code(), &output),
            vec![output.clone()]
        );
    }

    // 每层 1 tick：已结算余量 2 > 0 使第 1 个阻焊层准入，第 2 个按包级拒绝
    let (pkg, budget, diags) = prepared(&loaded, &inputs, &checks, &quota(1), &OPEN);
    assert_eq!(budget.capacity(), c_total + 2);
    assert!(pkg.copper.iter().all(is_ready));
    let mask_states: Vec<(&str, bool)> = pkg.masks.iter().map(|m| (m.path, is_ready(m))).collect();
    assert_eq!(
        mask_states,
        vec![
            ("kicad-style/board-B_Mask.gbr", true),
            ("kicad-style/board-F_Mask.gbr", false),
        ]
    );
    let refused = with_code(&diags, MeasureCode::WorkBudgetExceeded);
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert_eq!(
        refused[0].affected_outputs,
        vec!["layer:kicad-style/board-F_Mask.gbr/audit/mask_bridge".to_owned()]
    );

    // 配额足够时阻焊层全部准入，且合成 tick 计入主计数器
    let (pkg, budget, diags) = prepared(&loaded, &inputs, &checks, &quota(u64::MAX / 16), &OPEN);
    assert!(with_code(&diags, MeasureCode::WorkBudgetExceeded).is_empty());
    assert!(pkg.masks.iter().all(is_ready));
    let settled: u64 = pkg
        .copper
        .iter()
        .chain(&pkg.masks)
        .map(|l| l.compose_ticks)
        .sum();
    assert!(pkg.masks.iter().all(|m| m.compose_ticks > 0));
    assert_eq!(budget.capacity() - budget.remaining(), settled);
}

#[test]
fn package_exhaustion_blocks_with_audit_outputs() {
    let dir = scratch();
    let inputs = two_sided(dir.path());
    let loaded = load(&inputs);
    let checks = [
        AuditCheck::CopperSpacing,
        AuditCheck::HoleToCopper,
        AuditCheck::MaskBridge,
        AuditCheck::SilkOverPad,
    ];
    let limits = Limits {
        package_ticks: 1,
        package_ticks_per_layer: 0,
        ..Limits::DEFAULT
    };
    let (pkg, budget, diags) = prepared(&loaded, &inputs, &checks, &limits, &OPEN);
    assert_eq!(budget.remaining(), 0);
    let path = |l: &PreparedLayer<'_>| l.path.rsplit('/').next().unwrap_or(l.path).to_owned();
    let names = |layers: &[PreparedLayer<'_>]| layers.iter().map(path).collect::<Vec<_>>();
    assert_eq!(names(&pkg.copper), ["bot_cu.gbr", "top_cu.gbr"]);
    assert_eq!(names(&pkg.masks), ["bot_mask.gbr", "top_mask.gbr"]);
    assert_eq!(names(&pkg.legends), ["bot_silk.gbr", "top_silk.gbr"]);

    // 第 1 个铜层用尽包级余量，之后的层都按包级拒绝
    assert!(is_ready(&pkg.copper[0]));
    assert!(pkg.copper[0].compose_ticks > 0);
    let second = &pkg.copper[1];
    assert!(is_blocked(second));
    assert_eq!(second.compose_ticks, 0);
    let expected = vec![
        layer_output(second.path, AuditCheck::CopperSpacing),
        layer_output(second.path, AuditCheck::HoleToCopper),
    ];
    assert_eq!(
        blocker_outputs(&diags, budget_code(), &expected[0]),
        expected
    );

    for side in [LayerSide::Bottom, LayerSide::Top] {
        let masks = pkg.masks_on(side);
        let legends = pkg.legends_on(side);
        assert_eq!((masks.len(), legends.len()), (1, 1));
        let (mask, legend) = (masks[0], legends[0]);
        assert!(is_blocked(mask) && is_blocked(legend));
        let mask_output = layer_output(mask.path, AuditCheck::MaskBridge);
        let legend_output = layer_output(legend.path, AuditCheck::SilkOverPad);
        assert_eq!(
            blocker_outputs(&diags, budget_code(), &mask_output),
            vec![mask_output.clone(), legend_output.clone()]
        );
        // 丝印层自己的拒绝诊断只指向本层的 silk_over_pad
        let own: Vec<&Diagnostic> = with_code(&diags, MeasureCode::WorkBudgetExceeded)
            .into_iter()
            .filter(|d| d.affected_outputs == vec![legend_output.clone()])
            .collect();
        assert_eq!(own.len(), 1);
        assert!(own[0]
            .message
            .contains("the audit package budget is exhausted"));
    }
    assert_eq!(with_code(&diags, MeasureCode::WorkBudgetExceeded).len(), 5);
}

#[test]
fn blocking_gate_blocks_aux_layers() {
    let dir = scratch();
    let inputs = two_sided(dir.path());
    let loaded = load(&inputs);
    let checks = [AuditCheck::MaskBridge, AuditCheck::SilkOverPad];
    let (pkg, budget, diags) = prepared(&loaded, &inputs, &checks, &Limits::DEFAULT, &BLOCKING);
    assert!(pkg.copper.iter().all(is_skipped));
    assert!(pkg.masks.iter().chain(&pkg.legends).all(is_blocked));
    assert!(pkg
        .masks
        .iter()
        .chain(&pkg.legends)
        .all(|l| l.compose_ticks == 0));
    // 闸门挡下的层不合成、不计费
    assert_eq!(budget.remaining(), budget.capacity());
    let gate_code = DiagCode::from(AuditCode::MaskPolarityUnsupported);
    assert_eq!(
        with_code(&diags, AuditCode::MaskPolarityUnsupported).len(),
        4
    );
    for side in [LayerSide::Bottom, LayerSide::Top] {
        let (mask, legend) = (pkg.masks_on(side)[0], pkg.legends_on(side)[0]);
        let mask_output = layer_output(mask.path, AuditCheck::MaskBridge);
        let legend_output = layer_output(legend.path, AuditCheck::SilkOverPad);
        assert_eq!(
            blocker_outputs(&diags, gate_code, &mask_output),
            vec![mask_output.clone(), legend_output.clone()]
        );
    }

    // 只请求铜层检查：阻焊 / 丝印层为 Skipped，闸门不运行
    let (pkg, _, diags) = prepared(
        &loaded,
        &inputs,
        &[AuditCheck::CopperSpacing],
        &Limits::DEFAULT,
        &BLOCKING,
    );
    assert!(pkg.copper.iter().all(is_ready));
    assert!(pkg.masks.iter().chain(&pkg.legends).all(is_skipped));
    assert!(with_code(&diags, AuditCode::MaskPolarityUnsupported).is_empty());
}

/// 按顺序用一个 WorkMeter 展开 paths 各层的展开权重。
fn expand_weight(loaded: &LoadedBoard, paths: &[&str]) -> u64 {
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    for path in paths {
        let layer = loaded
            .board
            .layers
            .iter()
            .find(|l| l.path == *path)
            .expect("layer exists");
        let LayerContent::Gerber(doc) = &layer.content else {
            panic!("{path} is not Gerber");
        };
        let stream = doc.geometry.known().expect("geometry");
        let expanded =
            expand::expand_layer_metered(path, stream, &ExpandBudget::DEFAULT, &mut meter);
        assert!(expanded.items.known().is_some(), "{path}");
    }
    meter.used()
}

#[test]
fn weight_meter_is_shared() {
    let inputs = kicad();
    let loaded = load(&inputs);
    let checks = [
        AuditCheck::CopperSpacing,
        AuditCheck::MaskBridge,
        AuditCheck::SilkOverPad,
    ];
    let (mut pkg_budget, order) = {
        let (pkg, budget, _) = prepared(&loaded, &inputs, &checks, &Limits::DEFAULT, &OPEN);
        assert!(pkg
            .copper
            .iter()
            .chain(&pkg.masks)
            .chain(&pkg.legends)
            .all(is_ready));
        let copper: Vec<&str> = pkg.copper.iter().map(|l| l.path).collect();
        let all: Vec<&str> = pkg
            .copper
            .iter()
            .chain(&pkg.masks)
            .chain(&pkg.legends)
            .map(|l| l.path)
            .collect();
        (budget, (copper, all))
    };
    let (copper, all) = order;
    let used = pkg_budget.expand_meter().used();
    // measure 的铜层阶段只展开铜层；audit 在同一个 meter 上继续累计阻焊 / 丝印层
    let copper_weight = expand_weight(&loaded, &copper);
    assert!(used > copper_weight);
    assert_eq!(used, expand_weight(&loaded, &all));
    assert_eq!(pkg_budget.expand_meter().limit(), PACKAGE_WEIGHT_MAX);
}
