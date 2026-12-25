//! audit 选择器上下文（铜厚、阻焊颜色、板边类型等的取值与来源）。所有者：TASK-004
//!
//! 取值来源按优先级：命令行显式值（basis = cli）→ gbrjob 的精确声明（basis = gbrjob）→ 未知
//! （basis = unknown）。层数来自层识别（basis = identify）。
//!
//! - 铜厚：gbrjob MaterialStackup 的全部铜层恰为 35 µm → 1oz、恰为 70 µm → 2oz；其他组合按未知处理
//!   并出 audit_selector_unrecognized；
//! - 阻焊颜色：全部阻焊层的 Color 去重（大小写不敏感）后恰 1 个，且大小写不敏感地等于 7 个颜色名之一；
//!   否则按未知处理并出 audit_selector_unrecognized；
//! - 命令行与 gbrjob 都有值且不同：采用命令行取值，出 audit_selector_conflict；
//! - 板边类型只来自命令行。
//!
//! 选择器未知时由 profile 给出全部可能取值的候选阈值，交 judge 做集合比较。

use serde::Serialize;

use copperlens_model::board::{BoardModel, JobFacts};
use copperlens_model::diag::{AuditCode, Diagnostic, DIAG_OUTPUTS_LISTED_MAX};
use copperlens_model::layer::LayerRole;
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use copperlens_spec::request::{AuditParams, CopperWeight, EdgeType, MaskColor};

use crate::inspect::data::copper_layer_count;

/// 1oz 铜厚（35 µm）。
const OZ1_NM: i64 = 35_000;
/// 2oz 铜厚（70 µm）。
const OZ2_NM: i64 = 70_000;

/// 铜层位置：顶层 / 底层为外层，其余铜层为内层。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerPosition {
    Outer,
    Inner,
}

/// 孔类别。
///
/// 类别只来自 Excellon `TA.AperFunction` 的功能字段（ViaDrill / ComponentDrill）与镀铜属性
/// （Plated / NonPlated），由调用方映射，不按孔的尺寸推测：
///
/// - ViaDrill → Via；
/// - ComponentDrill + Plated → Pth（格式声明映射）；
/// - NonPlated → Npth。
///
/// `selectors(.., None)` 表示 {Via, Pth, Npth} 全集。部分已知的孔（例如 Plated 但无功能字段 →
/// {Via, Pth}；ComponentDrill 镀铜未知 → {Pth, Npth}）由调用方对子集中每一类分别调用
/// `selectors(.., Some(c))` 取 ThresholdSet，合并候选并在 ambiguity 中加 `hole_class_undeclared`，
/// 交 judge 按“各候选判定一致取之，否则 uncertain”处理；禁止取最严。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HoleClass {
    Via,
    Pth,
    Npth,
}

/// 选择器取值的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    Cli,
    Gbrjob,
    Identify,
    Unknown,
}

/// 一个选择器的取值（None = 未知）与来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectorValue<T> {
    pub value: Option<T>,
    pub basis: Basis,
}

impl<T> SelectorValue<T> {
    fn known(value: T, basis: Basis) -> SelectorValue<T> {
        SelectorValue {
            value: Some(value),
            basis,
        }
    }

    fn unknown() -> SelectorValue<T> {
        SelectorValue {
            value: None,
            basis: Basis::Unknown,
        }
    }
}

/// 整板的选择器上下文。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectorContext {
    pub copper_weight: SelectorValue<CopperWeight>,
    pub mask_color: SelectorValue<MaskColor>,
    pub edge_type: SelectorValue<EdgeType>,
    pub layer_count: SelectorValue<u32>,
}

/// 一次阈值查询的选择器取值；None 表示未知（profile 给出全部可能取值的候选）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selectors {
    pub copper_weight: Option<CopperWeight>,
    pub layer_count: Option<u32>,
    pub layer_position: Option<LayerPosition>,
    pub mask_color: Option<MaskColor>,
    pub edge_type: Option<EdgeType>,
    pub hole_class: Option<HoleClass>,
}

/// 铜层角色的位置；非铜层为 None。
pub fn layer_position(role: LayerRole) -> Option<LayerPosition> {
    match role {
        LayerRole::CopperTop | LayerRole::CopperBottom => Some(LayerPosition::Outer),
        LayerRole::CopperInner => Some(LayerPosition::Inner),
        _ => None,
    }
}

impl SelectorContext {
    /// 整板选择器加上本次查询的层位置与孔类别。
    pub fn selectors(
        &self,
        layer_position: Option<LayerPosition>,
        hole_class: Option<HoleClass>,
    ) -> Selectors {
        Selectors {
            copper_weight: self.copper_weight.value,
            layer_count: self.layer_count.value,
            layer_position,
            mask_color: self.mask_color.value,
            edge_type: self.edge_type.value,
            hole_class,
        }
    }
}

/// 由命令行参数与 gbrjob 声明得出选择器上下文；冲突与无法识别的 gbrjob 声明推入 diags。
pub fn selector_context(
    board: &BoardModel,
    params: &AuditParams,
    diags: &mut Vec<Diagnostic>,
) -> SelectorContext {
    let job = board.job.as_ref();
    let copper_weight = resolve(
        params.copper_weight,
        job.and_then(job_copper_weight),
        "--copper-weight",
        CopperWeight::as_str,
        job,
        diags,
    );
    let mask_color = resolve(
        params.mask_color,
        job.and_then(job_mask_color),
        "--mask-color",
        MaskColor::as_str,
        job,
        diags,
    );
    let edge_type = params.edge_type.map_or_else(SelectorValue::unknown, |v| {
        SelectorValue::known(v, Basis::Cli)
    });
    let layer_count = match copper_layer_count(board) {
        ResultValue::Known(n) => u32::try_from(n).map_or_else(
            |_| SelectorValue::unknown(),
            |n| SelectorValue::known(n, Basis::Identify),
        ),
        ResultValue::Blocked(_) => SelectorValue::unknown(),
    };
    SelectorContext {
        copper_weight,
        mask_color,
        edge_type,
        layer_count,
    }
}

/// gbrjob 对一个选择器的声明：Ok = 可映射的取值，Err = 无法映射（文字为声明的原值）。
type JobDeclaration<T> = Result<T, String>;

/// 命令行优先；否则采用 gbrjob 可映射的声明。
fn resolve<T: Copy + PartialEq>(
    cli: Option<T>,
    declared: Option<JobDeclaration<T>>,
    flag: &str,
    name: fn(T) -> &'static str,
    job: Option<&JobFacts>,
    diags: &mut Vec<Diagnostic>,
) -> SelectorValue<T> {
    let job_path = job.map_or("", |j| j.path.as_str());
    match (cli, declared) {
        (Some(value), Some(Ok(declared))) if value != declared => {
            diags.push(
                Diagnostic::new(
                    AuditCode::SelectorConflict,
                    format!(
                        "{flag} {} conflicts with job file '{job_path}', which declares {}; the \
                         command-line value is used",
                        name(value),
                        name(declared)
                    ),
                )
                .with_span(file_start(job_path)),
            );
            SelectorValue::known(value, Basis::Cli)
        }
        (Some(value), _) => SelectorValue::known(value, Basis::Cli),
        (None, Some(Ok(declared))) => SelectorValue::known(declared, Basis::Gbrjob),
        (None, Some(Err(text))) => {
            diags.push(
                Diagnostic::new(
                    AuditCode::SelectorUnrecognized,
                    format!(
                        "job file '{job_path}' declares {text}, which does not map to a {flag} \
                         value; it is treated as not provided"
                    ),
                )
                .with_span(file_start(job_path)),
            );
            SelectorValue::unknown()
        }
        (None, None) => SelectorValue::unknown(),
    }
}

/// 全部铜层恰为 35 µm → 1oz、恰为 70 µm → 2oz；未声明 → None。
fn job_copper_weight(job: &JobFacts) -> Option<JobDeclaration<CopperWeight>> {
    let thicknesses = &job.copper_thicknesses;
    if thicknesses.is_empty() {
        return None;
    }
    let all = |nm: i64| thicknesses.iter().all(|t| t.0 == nm);
    if all(OZ1_NM) {
        return Some(Ok(CopperWeight::Oz1));
    }
    if all(OZ2_NM) {
        return Some(Ok(CopperWeight::Oz2));
    }
    let mut distinct: Vec<String> = Vec::new();
    for text in thicknesses.iter().map(|t| format_um(t.0)) {
        if !distinct.contains(&text) {
            distinct.push(text);
        }
    }
    let n = distinct.len();
    let mut text = distinct
        .iter()
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if n > DIAG_OUTPUTS_LISTED_MAX {
        text.push_str(&format!(" and {} more", n - DIAG_OUTPUTS_LISTED_MAX));
    }
    Some(Err(format!("copper thicknesses {text}")))
}

/// 阻焊颜色去重（大小写不敏感）后恰 1 个且等于 7 个颜色名之一 → 该颜色；未声明 → None。
fn job_mask_color(job: &JobFacts) -> Option<JobDeclaration<MaskColor>> {
    let mut distinct: Vec<&str> = Vec::new();
    for color in &job.soldermask_colors {
        if !distinct.iter().any(|c| c.eq_ignore_ascii_case(color)) {
            distinct.push(color);
        }
    }
    let recognized = match distinct.as_slice() {
        [] => return None,
        [color] => MaskColor::ALL
            .into_iter()
            .find(|c| c.as_str().eq_ignore_ascii_case(color)),
        _ => None,
    };
    Some(recognized.ok_or_else(|| {
        let n = distinct.len();
        let mut text = distinct
            .iter()
            .take(DIAG_OUTPUTS_LISTED_MAX)
            .map(|c| format!("{c:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        if n > DIAG_OUTPUTS_LISTED_MAX {
            text.push_str(&format!(" and {} more", n - DIAG_OUTPUTS_LISTED_MAX));
        }
        format!("solder mask colors {text}")
    }))
}

/// nm 值以 µm 文本表示（精确，去掉小数末尾的 0），例如 34800 → "34.8 um"。
fn format_um(nm: i64) -> String {
    let sign = if nm < 0 { "-" } else { "" };
    let abs = nm.unsigned_abs();
    let (int, frac) = (abs / 1000, abs % 1000);
    if frac == 0 {
        return format!("{sign}{int} um");
    }
    let frac = format!("{frac:03}");
    format!("{sign}{int}.{} um", frac.trim_end_matches('0'))
}

/// 文件开头（byte 0）的 span：板级选择器诊断的位置。
fn file_start(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use copperlens_model::diag::DiagCode;
    use copperlens_model::nm::Nm;

    use super::*;
    use crate::load::load_board;

    fn job(copper: &[i64], colors: &[&str]) -> JobFacts {
        JobFacts {
            path: "board-job.gbrjob".to_owned(),
            generation_software: None,
            size_x: None,
            size_y: None,
            layer_number: None,
            board_thickness: None,
            finish: None,
            copper_thicknesses: copper.iter().map(|&t| Nm(t)).collect(),
            soldermask_colors: colors.iter().map(|&c| c.to_owned()).collect(),
        }
    }

    fn board(job: Option<JobFacts>) -> BoardModel {
        BoardModel {
            files: Vec::new(),
            layers: Vec::new(),
            stack_order: ResultValue::Known(Vec::new()),
            job,
            uncounted_drills: Vec::new(),
        }
    }

    fn params(copper_weight: Option<CopperWeight>, mask_color: Option<MaskColor>) -> AuditParams {
        AuditParams {
            inputs: Vec::new(),
            overrides: Vec::new(),
            profile: None,
            profile_file: None,
            copper_weight,
            mask_color,
            edge_type: None,
            checks: Vec::new(),
            layer: Vec::new(),
        }
    }

    fn run(job: Option<JobFacts>, params: &AuditParams) -> (SelectorContext, Vec<Diagnostic>) {
        let mut diags = Vec::new();
        let context = selector_context(&board(job), params, &mut diags);
        (context, diags)
    }

    fn codes(diags: &[Diagnostic]) -> Vec<DiagCode> {
        diags.iter().map(|d| d.code).collect()
    }

    #[test]
    fn cli_copper_weight_wins_over_conflicting_job() {
        let (ctx, diags) = run(
            Some(job(&[70_000, 70_000], &[])),
            &params(Some(CopperWeight::Oz1), None),
        );
        assert_eq!(
            ctx.copper_weight,
            SelectorValue::known(CopperWeight::Oz1, Basis::Cli)
        );
        assert_eq!(
            codes(&diags),
            vec![DiagCode::from(AuditCode::SelectorConflict)]
        );
        assert!(
            diags[0].message.contains("1oz") && diags[0].message.contains("2oz"),
            "{}",
            diags[0].message
        );
        assert_eq!(diags[0].spans, vec![file_start("board-job.gbrjob")]);
        // 一致时不出诊断
        let (ctx, diags) = run(
            Some(job(&[35_000, 35_000], &[])),
            &params(Some(CopperWeight::Oz1), None),
        );
        assert_eq!(ctx.copper_weight.basis, Basis::Cli);
        assert!(diags.is_empty());
    }

    #[test]
    fn job_copper_weight_needs_exact_35_or_70_um() {
        let (ctx, diags) = run(Some(job(&[70_000; 4], &[])), &params(None, None));
        assert_eq!(
            ctx.copper_weight,
            SelectorValue::known(CopperWeight::Oz2, Basis::Gbrjob)
        );
        assert!(diags.is_empty());
        let (ctx, diags) = run(Some(job(&[18_000, 18_000], &[])), &params(None, None));
        assert_eq!(ctx.copper_weight, SelectorValue::unknown());
        assert_eq!(
            codes(&diags),
            vec![DiagCode::from(AuditCode::SelectorUnrecognized)]
        );
        assert!(diags[0].message.contains("18 um"), "{}", diags[0].message);
        // 混合厚度与非整数 µm
        let (ctx, diags) = run(Some(job(&[35_000, 34_800], &[])), &params(None, None));
        assert_eq!(ctx.copper_weight.value, None);
        assert!(
            diags[0].message.contains("35 um, 34.8 um"),
            "{}",
            diags[0].message
        );
        // 未声明
        let (ctx, diags) = run(Some(job(&[], &[])), &params(None, None));
        assert_eq!(ctx.copper_weight, SelectorValue::unknown());
        assert!(diags.is_empty());
        let (ctx, diags) = run(None, &params(None, None));
        assert_eq!(ctx.mask_color, SelectorValue::unknown());
        assert!(diags.is_empty());
    }

    #[test]
    fn selector_lists_are_capped() {
        // 105 个互不相同的铜厚 / 颜色：只列前 100 个，其余以 and 5 more 概括
        let copper: Vec<i64> = (1..=105).map(|i| i * 1000).collect();
        let Some(Err(msg)) = job_copper_weight(&job(&copper, &[])) else {
            panic!("copper thicknesses must be unrecognized");
        };
        assert!(msg.ends_with(" and 5 more"), "{msg}");
        assert!(msg.contains("100 um"), "{msg}");
        assert!(!msg.contains("101 um"), "{msg}");
        let colors: Vec<String> = (1..=105).map(|i| format!("c{i}")).collect();
        let colors: Vec<&str> = colors.iter().map(String::as_str).collect();
        let Some(Err(msg)) = job_mask_color(&job(&[], &colors)) else {
            panic!("solder mask colors must be unrecognized");
        };
        assert!(msg.ends_with(" and 5 more"), "{msg}");
        assert!(msg.contains("\"c100\""), "{msg}");
        assert!(!msg.contains("\"c101\""), "{msg}");
        // 恰到上限（100 个）：全部列出，不含 more
        let Some(Err(msg)) = job_copper_weight(&job(&copper[..100], &[])) else {
            panic!("copper thicknesses must be unrecognized");
        };
        assert!(msg.contains("100 um") && !msg.contains("more"), "{msg}");
        let Some(Err(msg)) = job_mask_color(&job(&[], &colors[..100])) else {
            panic!("solder mask colors must be unrecognized");
        };
        assert!(msg.contains("\"c100\"") && !msg.contains("more"), "{msg}");
    }

    #[test]
    fn job_mask_color_matches_names_case_insensitively() {
        let (ctx, diags) = run(Some(job(&[], &["Green", "green"])), &params(None, None));
        assert_eq!(
            ctx.mask_color,
            SelectorValue::known(MaskColor::Green, Basis::Gbrjob)
        );
        assert!(diags.is_empty());
        let (ctx, diags) = run(Some(job(&[], &["Matte Green"])), &params(None, None));
        assert_eq!(ctx.mask_color, SelectorValue::unknown());
        assert_eq!(
            codes(&diags),
            vec![DiagCode::from(AuditCode::SelectorUnrecognized)]
        );
        assert!(
            diags[0].message.contains("\"Matte Green\""),
            "{}",
            diags[0].message
        );
        // 两面颜色不同：无法归一到一个取值
        let (ctx, diags) = run(Some(job(&[], &["Green", "Black"])), &params(None, None));
        assert_eq!(ctx.mask_color.value, None);
        assert_eq!(diags.len(), 1);
        // 命令行与 gbrjob 冲突
        let (ctx, diags) = run(
            Some(job(&[], &["Red"])),
            &params(None, Some(MaskColor::Black)),
        );
        assert_eq!(
            ctx.mask_color,
            SelectorValue::known(MaskColor::Black, Basis::Cli)
        );
        assert_eq!(
            codes(&diags),
            vec![DiagCode::from(AuditCode::SelectorConflict)]
        );
    }

    #[test]
    fn kicad_style_job_declares_1oz() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/generated/packages/kicad-style");
        let loaded = load_board(&[dir], &[]).unwrap();
        let mut diags = Vec::new();
        let ctx = selector_context(&loaded.board, &params(None, None), &mut diags);
        assert_eq!(
            ctx.copper_weight,
            SelectorValue::known(CopperWeight::Oz1, Basis::Gbrjob)
        );
        assert_eq!(ctx.mask_color, SelectorValue::unknown());
        assert_eq!(ctx.edge_type, SelectorValue::unknown());
        assert_eq!(ctx.layer_count, SelectorValue::known(2, Basis::Identify));
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn selectors_and_layer_positions() {
        let mut p = params(Some(CopperWeight::Oz2), None);
        p.edge_type = Some(EdgeType::Vcut);
        let (ctx, _) = run(None, &p);
        assert_eq!(
            ctx.edge_type,
            SelectorValue::known(EdgeType::Vcut, Basis::Cli)
        );
        // 没有铜层：层数未知，不是 0
        assert_eq!(ctx.layer_count, SelectorValue::unknown());
        let sel = ctx.selectors(layer_position(LayerRole::CopperInner), Some(HoleClass::Pth));
        assert_eq!(
            sel,
            Selectors {
                copper_weight: Some(CopperWeight::Oz2),
                layer_count: None,
                layer_position: Some(LayerPosition::Inner),
                mask_color: None,
                edge_type: Some(EdgeType::Vcut),
                hole_class: Some(HoleClass::Pth),
            }
        );
        assert_eq!(
            layer_position(LayerRole::CopperTop),
            Some(LayerPosition::Outer)
        );
        assert_eq!(
            layer_position(LayerRole::CopperBottom),
            Some(LayerPosition::Outer)
        );
        assert_eq!(layer_position(LayerRole::SoldermaskTop), None);
        // 叠层顺序 Blocked → 层数未知
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/generated/packages/kicad-style");
        let mut blocked = load_board(&[dir], &[]).unwrap().board;
        let ctx = selector_context(&blocked, &params(None, None), &mut Vec::new());
        assert_eq!(ctx.layer_count, SelectorValue::known(2, Basis::Identify));
        blocked.stack_order = ResultValue::Blocked(Vec::new());
        let ctx = selector_context(&blocked, &params(None, None), &mut Vec::new());
        assert_eq!(ctx.layer_count, SelectorValue::unknown());
    }
}
