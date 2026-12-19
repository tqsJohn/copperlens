//! annotate：audit 的 findings 标注在 render 叠层图上。所有者：TASK-016
//!
//! - 流程：解析 profile → 加载 → [`audit::evaluate`]（与 audit 命令相同）→ audit 诊断并入加载诊断
//!   （在 render prepare 之前并入，使 render 内预分配的诊断 id 与最终 assign_ids 一致）→ render
//!   [`prepare`]（复用 audit 的展开结果与同一个包级 meter）→ [`compose`]，标记作为叠加层画在最上层
//!   （见 render 的 overlay 模块）；
//! - 底图固定为 render 缺省的 side 叠层（params.layer 只过滤 audit）；每个列出的 finding 都画标记：
//!   fail 红 (229, 53, 44)、uncertain 橙 (241, 145, 86)，不画文字；
//! - data = audit 的 data 字段（平铺）+ image（render 的 data 字段 + 渲染展平容差
//!   flatten_tolerance_nm = 25_400_000 / (4 · dpi)）+ markers（按 findings 顺序：finding_id、verdict、
//!   nm、px、bbox_px；px 为整数换算，bottom 视角 x 镜像）；
//! - 信封的 flatten_tolerance_nm 回显 [`FLATTEN_TOLERANCE_NM`]（findings 几何的来源，与 audit 一致）；
//! - 标记层与普通层一样参与像素预算与 PDF 矢量 / 栅格回退，被像素预算阻断时诊断阻断
//!   `board:board/markers`（markers 坐标仍输出）。

use copperlens_geom::flatten::FLATTEN_TOLERANCE_NM;
use copperlens_model::diag::{assign_ids, sort_diagnostics};
use copperlens_model::nm::Point;
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::{AnnotateRequest, RenderRequest};
use serde::Serialize;

use crate::audit::findings::AuditData;
use crate::audit::judge::CheckVerdict;
use crate::audit::{self, profile};
use crate::load::load_board;
use crate::measure::budget::Limits;
use crate::render::overlay::{
    marker_overlays, to_px, Marker, MarkerKind, MARKER_RADIUS_PX, MARKER_STROKE_PX,
};
use crate::render::{compose, prepare, RenderData, Rendered};

/// annotate 的 data（字段顺序即 JSON 顺序）。
#[derive(Debug, Serialize)]
struct AnnotateData {
    #[serde(flatten)]
    audit: AuditData,
    image: AnnotateImage,
    markers: Vec<MarkerOut>,
}

/// 叠层图：render 的 data 字段 + 渲染所用的展平容差。
#[derive(Debug, Serialize)]
struct AnnotateImage {
    #[serde(flatten)]
    render: RenderData,
    flatten_tolerance_nm: i64,
}

/// 一个标记：对应的 finding、位置（nm）、画布像素坐标与标记的像素包围盒。
#[derive(Debug, Serialize)]
struct MarkerOut {
    finding_id: String,
    verdict: CheckVerdict,
    nm: Point,
    px: PxPoint,
    bbox_px: PxBox,
}

#[derive(Debug, Serialize)]
struct PxPoint {
    x: i64,
    y: i64,
}

#[derive(Debug, Serialize)]
struct PxBox {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

/// `copperlens annotate` / `pcb_annotate`。
pub fn run(req: &AnnotateRequest) -> Result<CommandOutput, CommandError> {
    run_with_limits(req, &Limits::DEFAULT)
}

/// [`run`]，audit 的工作量上限由调用方给出（测试用；CLI / MCP 只走 [`run`]）。
pub fn run_with_limits(
    req: &AnnotateRequest,
    limits: &Limits,
) -> Result<CommandOutput, CommandError> {
    let profile = profile::resolve(&req.params)?;
    let mut loaded = load_board(&req.params.inputs, &req.params.overrides)?;
    let mut eval = audit::evaluate(&loaded, &req.params, &profile, limits)?;
    loaded
        .diagnostics
        .extend(std::mem::take(&mut eval.diagnostics));

    let marked: Vec<(&str, CheckVerdict, Marker)> = eval
        .data
        .findings()
        .iter()
        .filter_map(|finding| {
            let kind = match finding.verdict {
                CheckVerdict::Fail => MarkerKind::Fail,
                CheckVerdict::Uncertain => MarkerKind::Uncertain,
                CheckVerdict::Pass | CheckVerdict::Blocked | CheckVerdict::NotApplicable => {
                    return None
                }
            };
            let marker = Marker {
                at: finding.location,
                kind,
            };
            Some((finding.id.as_str(), finding.verdict, marker))
        })
        .collect();
    let markers: Vec<Marker> = marked.iter().map(|(_, _, marker)| *marker).collect();

    let view = RenderRequest {
        inputs: req.params.inputs.clone(),
        overrides: req.params.overrides.clone(),
        out: req.out.clone(),
        format: req.format,
        layer: Vec::new(),
        side: req.side,
        dpi: req.dpi,
        bbox: req.bbox,
        force: req.force,
    };
    let Rendered {
        data: render,
        mut diagnostics,
        tol_nm,
        bbox,
    } = compose(
        &view,
        prepare(&view, loaded, &mut eval.expand_meter, &mut eval.expanded)?,
        &marker_overlays(&markers, req.dpi),
    )?;

    let reach = i64::from(MARKER_RADIUS_PX + MARKER_STROKE_PX.div_ceil(2));
    let markers = marked
        .into_iter()
        .map(|(id, verdict, marker)| {
            let (x, y) = to_px(bbox, req.side, req.dpi, marker.at);
            MarkerOut {
                finding_id: id.to_owned(),
                verdict,
                nm: marker.at,
                px: PxPoint { x, y },
                bbox_px: PxBox {
                    x0: x.saturating_sub(reach),
                    y0: y.saturating_sub(reach),
                    x1: x.saturating_add(reach),
                    y1: y.saturating_add(reach),
                },
            }
        })
        .collect();
    let data = AnnotateData {
        audit: eval.data,
        image: AnnotateImage {
            render,
            flatten_tolerance_nm: tol_nm,
        },
        markers,
    };
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(FLATTEN_TOLERANCE_NM))
}
