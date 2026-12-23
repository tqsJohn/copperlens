//! 板框：唯一 Profile 层的中心线包围盒、gbrjob Size 回退，缺失 / 多个 / 开口诊断。
//!
//! - 唯一 Profile 层（Gerber）：全部 Dark 图元中心线包围盒（`Item::centerline_bbox`）的并集；该层几何或展开被
//!   阻断时为 null（原因已在阻断诊断中）；顶层 Dark Line / ArcDraw 的端点按精确整数坐标计度数，
//!   存在奇数度端点 → layer_outline_open（Warning）；
//! - 没有 Profile 层（或 Profile 层没有 Dark 图元）：job 声明了 SizeX / SizeY 时取 job（只有尺寸，
//!   bbox_nm 为 null）；都没有 → null + layer_outline_missing（阻断 board:board/outline）。输入只有
//!   一个层文件时不是整板，缺少板框不出诊断。板框与尺寸等内容画在同一张 Allegro 底片上时，该底片的
//!   范围不是板框，不列入声明建议，消息说明如何重新导出；
//! - 多个 Profile 层 → null + layer_outline_multiple（候选为各层，resolve_with 用 layer_role 把多余的层
//!   改为 Other）。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_model::board::{BoardModel, LayerContent};
use copperlens_model::diag::{
    Candidate, ConsequenceValue, Diagnostic, Evidence, LayerCode, ResolveArg, Stance,
};
use copperlens_model::graphics::{GraphicsStream, ObjectKind, Polarity};
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::Point;
use copperlens_model::source::{Provenance, Span};
use copperlens_naming::allegro::mixed_outline;

use super::data::OutlineSummary;
use crate::identify::listed;
use crate::load::{profile_layers, LayerGeometry};

/// 板框缺失 / 歧义时阻断的输出。
const OUTLINE_OUTPUT: &str = "board:board/outline";
const LAYER_ROLE: &str = "layer_role";

/// 板框与相关诊断。
pub(super) fn outline_of(
    board: &BoardModel,
    geometry: &[Option<LayerGeometry>],
) -> (Option<OutlineSummary>, Vec<Diagnostic>) {
    let profiles = profile_layers(&board.layers);
    match profiles.as_slice() {
        [] => fallback(board),
        &[index] => single(board, index, geometry),
        several => (None, vec![multiple_diag(board, several, geometry)]),
    }
}

/// 唯一 Profile 层。
fn single(
    board: &BoardModel,
    index: usize,
    geometry: &[Option<LayerGeometry>],
) -> (Option<OutlineSummary>, Vec<Diagnostic>) {
    let layer = &board.layers[index];
    let Some(geometry) = geometry[index]
        .as_ref()
        .filter(|g| g.bbox.known().is_some())
    else {
        return (None, Vec::new());
    };
    let mut diags: Vec<Diagnostic> = match &layer.content {
        LayerContent::Gerber(doc) => doc
            .geometry
            .known()
            .and_then(|stream| outline_open(&layer.path, stream))
            .into_iter()
            .collect(),
        LayerContent::Drill(_) | LayerContent::Unparsed => Vec::new(),
    };
    match geometry.centerline {
        Some(bbox) => (
            Some(OutlineSummary::from_profile(
                &layer.path,
                bbox,
                layer.identity.inferred,
            )),
            diags,
        ),
        None => {
            let (outline, missing) = fallback(board);
            diags.extend(missing);
            (outline, diags)
        }
    }
}

/// 没有可用的 Profile 层：job Size，否则缺失。
fn fallback(board: &BoardModel) -> (Option<OutlineSummary>, Vec<Diagnostic>) {
    if let Some(job) = &board.job {
        if let (Some(width), Some(height)) = (job.size_x, job.size_y) {
            let outline = OutlineSummary {
                source: "gbrjob",
                source_path: job.path.clone(),
                bbox_nm: None,
                width_nm: Some(width),
                height_nm: Some(height),
                inferred: false,
            };
            return (Some(outline), Vec::new());
        }
    }
    if board.layers.len() < 2 {
        return (None, Vec::new());
    }
    (None, vec![missing_diag(board)])
}

/// layer_outline_missing：没有位置；resolve_with 建议把角色未知或为 other 的 Gerber 层声明为板框，混有
/// 其他内容的板框底片除外（消息说明原因）。
fn missing_diag(board: &BoardModel) -> Diagnostic {
    let mut mixed = Vec::new();
    let mut candidates = Vec::new();
    for layer in &board.layers {
        let LayerContent::Gerber(doc) = &layer.content else {
            continue;
        };
        match layer.identity.role.known() {
            Some(LayerRole::Unknown | LayerRole::Other) if mixed_outline(&doc.header) => {
                mixed.push(layer.path.as_str());
            }
            Some(LayerRole::Unknown | LayerRole::Other) => candidates.push(&layer.path),
            _ => {}
        }
    }
    let mut message = "no layer is identified as Profile and no gbrjob declares the board size: \
                       the board outline is unknown"
        .to_owned();
    if !mixed.is_empty() {
        message.push_str(&format!(
            "; each of these films draws the outline together with other content, so its extent \
             is not the board size: {}; export BOARD GEOMETRY/OUTLINE as a film of its own",
            listed(&mixed)
        ));
    }
    candidates.iter().fold(
        Diagnostic::new(LayerCode::OutlineMissing, message).blocking([OUTLINE_OUTPUT]),
        |diag, path| diag.with_resolve(ResolveArg::file_override(LAYER_ROLE, path, "Profile:NP")),
    )
}

/// layer_outline_multiple：每个 Profile 层一个 span（文件开头）与一个候选。
fn multiple_diag(
    board: &BoardModel,
    indices: &[usize],
    geometry: &[Option<LayerGeometry>],
) -> Diagnostic {
    let paths: Vec<&str> = indices
        .iter()
        .map(|&i| board.layers[i].path.as_str())
        .collect();
    let mut diag = Diagnostic::new(
        LayerCode::OutlineMultiple,
        format!(
            "{} layers are identified as Profile ({}): the board outline is ambiguous",
            paths.len(),
            paths.join(", ")
        ),
    );
    for path in &paths {
        diag = diag.with_span(Span {
            path: (*path).to_owned(),
            byte_start: 0,
            byte_end: 0,
            line: 1,
            col: 1,
        });
    }
    let candidates: Vec<Candidate> = indices
        .iter()
        .map(|&i| candidate(board, i, geometry[i].as_ref()))
        .collect();
    paths
        .iter()
        .fold(diag.with_candidates(candidates), |diag, path| {
            diag.with_resolve(ResolveArg::file_override(LAYER_ROLE, path, "Other"))
        })
        .blocking([OUTLINE_OUTPUT])
}

/// 以某个 Profile 层为板框的候选：证据为该层的识别来源，后果为它给出的板框尺寸。
fn candidate(board: &BoardModel, index: usize, geometry: Option<&LayerGeometry>) -> Candidate {
    let layer = &board.layers[index];
    let mut consequence = BTreeMap::new();
    if let Some(bbox) = geometry.and_then(|g| g.centerline) {
        if let (Some(width), Some(height)) = (bbox.width(), bbox.height()) {
            if let (Some(w), Some(h)) = (
                ConsequenceValue::int(width.0),
                ConsequenceValue::int(height.0),
            ) {
                consequence.insert("width_nm".to_owned(), w);
                consequence.insert("height_nm".to_owned(), h);
            }
        }
    }
    Candidate {
        interpretation: BTreeMap::from([("profile_layer".to_owned(), layer.path.clone())]),
        evidence: layer
            .identity
            .claims
            .iter()
            .filter(|c| c.role == LayerRole::Profile)
            .map(|c| Evidence {
                stance: Stance::Supports,
                provenance: Provenance {
                    source: c.source,
                    span: c.span.clone(),
                    detail: Some(c.detail.clone()),
                },
            })
            .collect(),
        consequence,
        confidence: layer.identity.confidence,
        recommended: false,
    }
}

/// 顶层 Dark Line / ArcDraw 的端点度数（精确整数坐标）；存在奇数度端点时出 layer_outline_open，
/// span 为第一个接触奇数度端点的对象。
fn outline_open(path: &str, stream: &GraphicsStream) -> Option<Diagnostic> {
    let edges: Vec<(Point, Point, Span)> = stream
        .objects
        .iter()
        .filter(|o| o.polarity == Polarity::Dark)
        .filter_map(|o| match &o.kind {
            ObjectKind::Line { from, to, .. } => Some((*from, *to, o.pos.to_span(path))),
            ObjectKind::ArcDraw { arc, .. } => Some((arc.start, arc.end, o.pos.to_span(path))),
            _ => None,
        })
        .collect();
    let mut degree: BTreeMap<Point, u64> = BTreeMap::new();
    for (from, to, _) in &edges {
        *degree.entry(*from).or_default() += 1;
        *degree.entry(*to).or_default() += 1;
    }
    let odd: BTreeSet<Point> = degree
        .into_iter()
        .filter(|(_, d)| d % 2 == 1)
        .map(|(p, _)| p)
        .collect();
    let (_, _, span) = edges
        .into_iter()
        .find(|(from, to, _)| odd.contains(from) || odd.contains(to))?;
    Some(
        Diagnostic::new(
            LayerCode::OutlineOpen,
            format!(
                "the Profile layer is not closed: {} line / arc end point(s) are not shared by \
                 an even number of draws",
                odd.len()
            ),
        )
        .with_span(span),
    )
}
