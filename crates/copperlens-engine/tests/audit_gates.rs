//! 阻焊 / 丝印极性闸门接入 audit::prepare：KiCad 等 Negative（或未声明）阻焊层与 Positive（或未声明）
//! 丝印层被合成；Positive 阻焊、Negative 丝印、IPNEG 未确认的层被闸门阻断，诊断由 prepare 补上依赖
//! 该层的 audit 输出；闸门不复用铜层的 reject()。所有者：TASK-010

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::prepare::{
    layer_output, prepare, LayerGeometry, PreparedLayer, PreparedPackage,
};
use copperlens_engine::load::{load_board, LoadedBoard};
use copperlens_engine::measure::budget::Limits;
use copperlens_model::diag::{AuditCode, DiagCode, Diagnostic, MeasureCode};
use copperlens_spec::request::{AuditCheck, AuditParams, ProfileId};
use tempfile::TempDir;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

/// 最小 Gerber：文件功能、额外的头部行（%TF.FilePolarity / %IPNEG，可为空）与两个 0.6 mm 焊盘。
fn gerber(function: &str, header: &str) -> String {
    format!(
        "%TF.FileFunction,{function}*%\n{header}%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.6*%\nD10*\nX1000000Y1000000D03*\nX3000000Y1000000D03*\nM02*\n"
    )
}

/// 一层顶面铜（使角色完整）加上给定的 (文件名, Gerber 文本)，写到 dir 下的 pkg 目录。
fn package(dir: &Path, layers: &[(&str, String)]) -> Vec<PathBuf> {
    let pkg = dir.join("pkg");
    fs::create_dir(&pkg).expect("create package dir");
    let copper = gerber("Copper,L1,Top", "%TF.FilePolarity,Positive*%\n");
    for (name, text) in std::iter::once(&("top_cu.gbr", copper)).chain(layers) {
        fs::write(pkg.join(name), text).expect("write test file");
    }
    vec![pkg]
}

fn load(inputs: &[PathBuf]) -> LoadedBoard {
    load_board(inputs, &[]).expect("loads")
}

fn prepared<'b>(
    loaded: &'b LoadedBoard,
    inputs: &[PathBuf],
    checks: &[AuditCheck],
) -> (PreparedPackage<'b>, Vec<Diagnostic>) {
    let params = AuditParams {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        profile: Some(ProfileId::Jlcpcb),
        profile_file: None,
        copper_weight: None,
        mask_color: None,
        edge_type: None,
        checks: checks.to_vec(),
        layer: Vec::new(),
    };
    let mut diags = Vec::new();
    let (pkg, _budget) = prepare(loaded, &params, &Limits::DEFAULT, &mut diags);
    (pkg, diags)
}

fn is_ready(l: &PreparedLayer<'_>) -> bool {
    matches!(l.geometry, LayerGeometry::Ready { .. })
}

fn is_blocked(l: &PreparedLayer<'_>) -> bool {
    matches!(l.geometry, LayerGeometry::Blocked)
}

fn with_code(diags: &[Diagnostic], code: impl Into<DiagCode>) -> Vec<&Diagnostic> {
    let code = code.into();
    diags.iter().filter(|d| d.code == code).collect()
}

/// 闸门诊断与上游 IPNEG 诊断都不应出现、且全部阻焊 / 丝印层已合成。
fn assert_composed(pkg: &PreparedPackage<'_>, layers: &[&PreparedLayer<'_>], diags: &[Diagnostic]) {
    assert!(!layers.is_empty());
    for layer in layers {
        assert!(is_ready(layer), "{}: {diags:?}", layer.path);
        assert!(layer.compose_ticks > 0, "{}", layer.path);
    }
    for code in [
        AuditCode::MaskPolarityUnsupported,
        AuditCode::LegendPolarityUnsupported,
        AuditCode::CheckNotImplemented,
    ] {
        assert!(with_code(diags, code).is_empty(), "{code:?}: {diags:?}");
    }
    assert!(pkg.copper.iter().all(|c| !is_blocked(c)));
}

#[test]
fn kicad_negative_mask_is_composed() {
    let inputs = vec![fixture("generated/packages/kicad-style")];
    let loaded = load(&inputs);
    let (pkg, diags) = prepared(&loaded, &inputs, &[AuditCheck::MaskBridge]);
    let masks: Vec<&str> = pkg.masks.iter().map(|m| m.path).collect();
    assert_eq!(
        masks,
        [
            "kicad-style/board-B_Mask.gbr",
            "kicad-style/board-F_Mask.gbr"
        ]
    );
    let layers: Vec<&PreparedLayer<'_>> = pkg.masks.iter().collect();
    assert_composed(&pkg, &layers, &diags);
}

#[test]
fn mask_without_file_polarity_is_composed() {
    let dir = scratch();
    let inputs = package(
        dir.path(),
        &[("top_mask.gbr", gerber("Soldermask,Top", ""))],
    );
    let loaded = load(&inputs);
    let (pkg, diags) = prepared(&loaded, &inputs, &[AuditCheck::MaskBridge]);
    assert_eq!(pkg.masks.len(), 1);
    let layers: Vec<&PreparedLayer<'_>> = pkg.masks.iter().collect();
    assert_composed(&pkg, &layers, &diags);
}

#[test]
fn positive_mask_is_blocked() {
    let dir = scratch();
    let inputs = package(
        dir.path(),
        &[
            (
                "top_mask.gbr",
                gerber("Soldermask,Top", "%TF.FilePolarity,Positive*%\n"),
            ),
            (
                "top_silk.gbr",
                gerber("Legend,Top", "%TF.FilePolarity,Positive*%\n"),
            ),
        ],
    );
    let loaded = load(&inputs);
    let checks = [AuditCheck::MaskBridge, AuditCheck::SilkOverPad];
    let (pkg, diags) = prepared(&loaded, &inputs, &checks);
    let (mask, legend) = (&pkg.masks[0], &pkg.legends[0]);
    assert!(is_blocked(mask), "{diags:?}");
    assert_eq!(mask.compose_ticks, 0);
    let gate = with_code(&diags, AuditCode::MaskPolarityUnsupported);
    assert_eq!(gate.len(), 1, "{diags:?}");
    assert!(
        gate[0].message.contains("TF.FilePolarity,Positive"),
        "{:?}",
        gate[0]
    );
    assert_eq!(
        gate[0].affected_outputs,
        vec![
            layer_output(mask.path, AuditCheck::MaskBridge),
            layer_output(legend.path, AuditCheck::SilkOverPad),
        ]
    );
}

#[test]
fn ipneg_mask_cites_upstream() {
    let dir = scratch();
    let inputs = package(
        dir.path(),
        &[(
            "top_mask.gbr",
            gerber("Soldermask,Top", "%TF.FilePolarity,Negative*%\n%IPNEG*%\n"),
        )],
    );
    let loaded = load(&inputs);
    let (pkg, diags) = prepared(&loaded, &inputs, &[AuditCheck::MaskBridge]);
    let mask = &pkg.masks[0];
    assert!(is_blocked(mask), "{diags:?}");
    let upstream: Vec<&Diagnostic> = loaded
        .diagnostics
        .iter()
        .filter(|d| d.code.as_str() == "gerber_image_polarity_negative")
        .collect();
    assert_eq!(upstream.len(), 1, "{:?}", loaded.diagnostics);
    let gate = with_code(&diags, AuditCode::MaskPolarityUnsupported);
    assert_eq!(gate.len(), 1, "{diags:?}");
    assert!(gate[0].message.contains(&upstream[0].id.0), "{:?}", gate[0]);
    assert_eq!(gate[0].spans, upstream[0].spans);
    assert_eq!(gate[0].resolve_with, upstream[0].resolve_with);
    assert_eq!(
        gate[0].affected_outputs,
        vec![layer_output(mask.path, AuditCheck::MaskBridge)]
    );
}

#[test]
fn positive_legend_is_composed() {
    let dir = scratch();
    let inputs = package(
        dir.path(),
        &[(
            "top_silk.gbr",
            gerber("Legend,Top", "%TF.FilePolarity,Positive*%\n"),
        )],
    );
    let loaded = load(&inputs);
    let (pkg, diags) = prepared(&loaded, &inputs, &[AuditCheck::SilkOverPad]);
    assert_eq!(pkg.legends.len(), 1);
    let layers: Vec<&PreparedLayer<'_>> = pkg.legends.iter().collect();
    assert_composed(&pkg, &layers, &diags);
}

#[test]
fn legend_without_file_polarity_is_composed() {
    let dir = scratch();
    let inputs = package(dir.path(), &[("top_silk.gbr", gerber("Legend,Top", ""))]);
    let loaded = load(&inputs);
    let (pkg, diags) = prepared(&loaded, &inputs, &[AuditCheck::SilkOverPad]);
    assert_eq!(pkg.legends.len(), 1);
    let layers: Vec<&PreparedLayer<'_>> = pkg.legends.iter().collect();
    assert_composed(&pkg, &layers, &diags);
}

#[test]
fn negative_legend_is_blocked() {
    let dir = scratch();
    let inputs = package(
        dir.path(),
        &[
            (
                "top_mask.gbr",
                gerber("Soldermask,Top", "%TF.FilePolarity,Negative*%\n"),
            ),
            (
                "top_silk.gbr",
                gerber("Legend,Top", "%TF.FilePolarity,Negative*%\n"),
            ),
        ],
    );
    let loaded = load(&inputs);
    let (pkg, diags) = prepared(&loaded, &inputs, &[AuditCheck::SilkOverPad]);
    let (mask, legend) = (&pkg.masks[0], &pkg.legends[0]);
    assert!(is_ready(mask), "{diags:?}");
    assert!(is_blocked(legend), "{diags:?}");
    assert!(with_code(&diags, AuditCode::MaskPolarityUnsupported).is_empty());
    let gate = with_code(&diags, AuditCode::LegendPolarityUnsupported);
    assert_eq!(gate.len(), 1, "{diags:?}");
    assert!(
        gate[0].message.contains("TF.FilePolarity,Negative"),
        "{:?}",
        gate[0]
    );
    assert_eq!(
        gate[0].affected_outputs,
        vec![layer_output(legend.path, AuditCheck::SilkOverPad)]
    );
}

#[test]
fn gates_do_not_reuse_copper_reject() {
    let dir = scratch();
    let inputs = package(
        dir.path(),
        &[(
            "top_mask.gbr",
            gerber("Soldermask,Top", "%TF.FilePolarity,Negative*%\n"),
        )],
    );
    let loaded = load(&inputs);
    let checks = [AuditCheck::MaskBridge, AuditCheck::SilkOverPad];
    let (pkg, diags) = prepared(&loaded, &inputs, &checks);
    assert!(is_ready(&pkg.masks[0]), "{diags:?}");
    assert!(
        with_code(&diags, MeasureCode::NegativeLayerUnsupported).is_empty(),
        "{diags:?}"
    );
    assert!(with_code(&diags, AuditCode::MaskPolarityUnsupported).is_empty());
}
