//! render（PNG / PDF）。所有者：TASK-015
//!
//! 叠层图：[`load_board`] → 选层 → 图元（Gerber 用 [`expand_one`](crate::load::expand_one) 展开，
//! Excellon 的钻孔 / 槽孔转为圆与圆头描边）→ 画布 → PNG（tiny-skia 不抗锯齿掩膜 + 整数 alpha
//! 合成）或 PDF（krilla 矢量 + 亮度蒙版）→ 写 req.out。只用展开结果，不做布尔与多边形化（不经
//! TASK-013 的 compose，region 一律按 nonzero 填充）。
//!
//! - 预算（都在分配 / 栅格化 / 写内容流之前计费）：
//!   - 包级：所选层需要同时保留图元，各层（按绘制顺序，再加决定画布的 Profile 层）共用调用方传入的
//!     一条命令唯一的包级 WorkMeter（[`run`] 新建一个容量 PACKAGE_WEIGHT_MAX 的 meter；annotate 传入
//!     audit 用剩的同一个 meter，并把 audit 已展开的层通过 [`ExpandedLayers`] 交给 render 复用，不
//!     重复计费、不重复出展开诊断）：Gerber 层的展开权重（超出时 geom_package_budget_exceeded，由 geom
//!     展开产生）与钻孔层的 hits + 槽孔段数（超出时 render_drill_budget_exceeded）都计入，超出的层
//!     不绘制；
//!   - PDF 矢量：先由近及远确定哪些层改为栅格嵌入（蒙版嵌套过深，或展平路径点数超出
//!     [`RENDER_PDF_VECTOR_POINTS_MAX`]，见 pdf 模块文档）；
//!   - 栅格：要栅格化的层（PNG 的全部层、PDF 中改为栅格的层）由近及远逐层把全部图元的像素工作量
//!     估计（`raster::raster_cost`）一次性计入 `WorkMeter::new(RENDER_RASTER_PX_MAX)`，超出的层不
//!     绘制（render_work_budget_exceeded）。由近及远计费使配额优先留给视角面的层；
//!   - 预算诊断的 id 经 `load::push_blocking` 取得（与最终的 assign_ids 一致），不手工拼接。
//!
//! - 选层：req.layer 为空时取 side 对应叠层（铜层、视角面的阻焊 / 钢网 / 丝印、钻孔、板框）；非空时
//!   每个值按层 path 或角色名精确匹配，任一值没有匹配的层 → invalid_args。绘制顺序由远及近：
//!   叠层（内层铜按 copper_index）→ 钻孔 → 板框 → 其他、未识别与角色未定的层；
//! - 画布：req.bbox；缺省为 Profile 层 Dark 图元中心线包围盒的并集（与 inspect 的板框相同）；没有可用
//!   的 Profile 层时为全部绘制图元的包围盒；
//! - 被阻断的层（图像极性、几何、展开结果或孔位未知，或文件未能解析）不绘制：layers[] 中 skipped 为
//!   true、blocked_by 为阻断它的诊断，并出 render_layer_skipped；其他层照常绘制；
//! - 负片（.FilePolarity,Negative 或 image_polarity 为 negative）按原样绘制，出
//!   render_negative_layer_as_drawn（S1 不反相）；
//! - 画布超出像素上限（PNG 与 PDF 相同）：不渲染、不写文件，sha256 为 null，出
//!   render_canvas_too_large；
//! - 写文件（PC-023）：先在内存中生成完整字节；force 为 false 时 create_new，文件已存在 →
//!   invalid_args 且原文件不变；force 为 true（只有 CLI 的 --force）时 create + truncate；其他写入
//!   错误 → render_output_write_failed，sha256 为 null；
//! - 输出只取决于输入（不读时钟、不用随机数、不并行）；envelope 的 flatten_tolerance_nm 回显
//!   25_400_000 / (4 · dpi)。
//!
//! 结构：[`run`] = load → [`prepare`]（选层、取图元、画布范围）→ [`compose`]（画布、PDF 回退规划、
//! 像素预算、合成、写文件）→ 诊断排序并分配 id。annotate 复用 prepare / compose，并把标记作为
//! [`overlay::Overlay`] 追加在最上层（见 overlay 模块）。

pub(crate) mod overlay;
mod palette;
mod pdf;
mod png;
mod raster;
mod transform;

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use copperlens_geom::expand::{Item, ItemOrigin, Shape, WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::diag::{assign_ids, sort_diagnostics, DiagId, Diagnostic, RenderCode};
use copperlens_model::drill::{DrillDoc, SlotPath};
use copperlens_model::graphics::{
    BBox, FilePolarity, GerberDoc, ImagePolarity, Polarity, Segment, SrcPos,
};
use copperlens_model::layer::{LayerRole, LayerSide};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::{RenderFormat, RenderRequest, Side};
use serde::Serialize;
use sha2::{Digest, Sha256};

use self::overlay::Overlay;
use self::palette::{layer_style, Style};
use self::pdf::Fallback;
use self::raster::raster_cost;
use self::transform::{CanvasTooLarge, CanvasTransform};
use crate::load::{
    dark_centerline_bbox, load_board, profile_layers, push_blocking, reuse_or_expand,
    synthetic_kind, BBoxJson, ExpandedLayers, LoadedBoard,
};

pub use self::pdf::{
    RENDER_PDF_FIGURE_COST, RENDER_PDF_MAX_MASK_DEPTH, RENDER_PDF_VECTOR_POINTS_MAX,
};
pub use self::transform::{flatten_tolerance_nm, RENDER_MAX_DIM_PX, RENDER_MAX_PIXELS};

/// 一条 render 命令要栅格化的全部图元的像素工作量上限（PNG 的全部层、PDF 中改为栅格的层；估计
/// 见 raster 模块文档），超出的层不绘制。
///
/// 推导（目标：本地栅格化 ≤ 10 s / 命令）：用 d015d74 的 release 二进制渲染 `%ADD10C,50*%` 按
/// `%SRX{N}Y{N}I0.1J0.1*%` 一次 flash 的输入 @ 254 dpi（每个圆的像素窗口 502² = 252_004），3 次
/// 墙钟中位数 N = 10 / 20 / 40 / 80 / 160 为 21 / 41 / 107 / 392 / 1526 ms；对 N² · 252_004 做
/// 最小二乘，斜率 ns_per_px ≈ 0.234（截距约 15 ms，为装载与 PNG 编码；N ≤ 40 时耗时被截距主导，
/// 故补测 80 / 160）。10 s / 0.234 ns ≈ 4.3e10，向下取 1-2-5 序列为 2e10（本地约 4.7 s；
/// ubuntu-latest 约慢 1.5–2 倍）。核对：改动后 C50 × SR274×274（估计 1.89e10，在预算内）实测
/// 4.28 s，SR285×285（估计 2.05e10）在栅格化之前被阻断，0.03 s。描边估计的标定见 raster 模块的
/// STROKE_ROW_COST。测量机器：Intel Core Ultra 9 185H（WSL2）。
///
/// 这是对抗输入的安全上限，合法板在其内：SEC2-002 的 C100 × SR300×300（约 5e11）与 SEC2-003 的
/// 4000 部件宏 × 64 次 flash（约 1.4e12）在栅格化之前被阻断；三个 fixture 包在 1200 dpi
/// （`fixture_packages_stay_within_render_budgets`）与 4 层 × 350_000 条走线的铺铜包都不触发。
pub const RENDER_RASTER_PX_MAX: u64 = 20_000_000_000;

/// 画布超出上限或写文件失败时被置为 null 的输出。
const SHA256_OUTPUT: &str = "board:board/sha256";

/// 叠加层（annotate 标记）被像素预算阻断时登记的输出。
const MARKERS_OUTPUT: &str = "board:board/markers";

/// render 的 data（字段顺序即 JSON 顺序）。
#[derive(Debug, Serialize)]
pub(crate) struct RenderData {
    out: String,
    format: RenderFormat,
    dpi: u32,
    side: Side,
    bbox_nm: BBoxJson,
    width_px: u64,
    height_px: u64,
    layers: Vec<LayerEntry>,
    /// 写出字节的 SHA-256（十六进制）；没有写出文件时为 null。
    sha256: Option<String>,
}

/// 参与渲染的一层，按绘制顺序排列。
#[derive(Debug, Serialize)]
struct LayerEntry {
    path: String,
    role: Option<LayerRole>,
    rgb: [u8; 3],
    alpha: u8,
    /// PDF 中该层以栅格嵌入（蒙版嵌套过深或超出矢量预算）。
    raster_fallback: bool,
    /// 被阻断而未绘制。
    skipped: bool,
    /// 阻断该层的诊断（文件未能解析时为空）。
    blocked_by: Vec<DiagId>,
}

/// 交给 png / pdf 的一层：与画布可见范围相交的图元（展开顺序）与样式。
pub(crate) struct DrawLayer<'a> {
    pub items: Vec<&'a Item>,
    pub style: Style,
}

/// 各层的图元（按层下标）：Ok 为可绘制的图元，Err 为阻断它的诊断。
type Sources = BTreeMap<usize, Result<Vec<Item>, Vec<DiagId>>>;

/// `copperlens render` / `pcb_render`：load → [`prepare`] → [`compose`]（无叠加层）→ 诊断排序并分配
/// id，回显展平容差。
pub fn run(req: &RenderRequest) -> Result<CommandOutput, CommandError> {
    let loaded = load_board(&req.inputs, &req.overrides)?;
    let Rendered {
        data,
        mut diagnostics,
        tol_nm,
        ..
    } = compose(
        req,
        prepare(
            req,
            loaded,
            &mut WorkMeter::new(PACKAGE_WEIGHT_MAX),
            &mut ExpandedLayers::new(),
        )?,
        &[],
    )?;
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(tol_nm))
}

/// [`prepare`] 的结果：选中的层、各层图元、层条目与样式、画布范围（未分配画布）。
pub(crate) struct Prepared {
    diagnostics: Vec<Diagnostic>,
    selected: Vec<usize>,
    sources: Sources,
    entries: Vec<LayerEntry>,
    styles: Vec<Style>,
    bbox: BBox,
    tol_nm: i64,
}

/// [`compose`] 的结果：data、未排序未分配 id 的诊断、展平容差与画布范围（nm）。
pub(crate) struct Rendered {
    pub data: RenderData,
    pub diagnostics: Vec<Diagnostic>,
    pub tol_nm: i64,
    pub bbox: BBox,
}

/// 选层、取各层图元（对 meter 包级计费；reuse 中已有的层直接复用，不再计费）、层条目与画布范围
/// （见模块文档）。loaded.diagnostics 原样并入。
pub(crate) fn prepare(
    req: &RenderRequest,
    loaded: LoadedBoard,
    meter: &mut WorkMeter,
    reuse: &mut ExpandedLayers,
) -> Result<Prepared, CommandError> {
    let tol_nm = flatten_tolerance_nm(req.dpi);
    let LoadedBoard {
        board,
        mut diagnostics,
    } = loaded;
    let selected = select_layers(&board, req)?;

    // 每层只取一次图元：选中的层，以及（没有 req.bbox 时）决定画布的 Profile 层；这也是包级
    // 计数器的计费顺序
    let profiles = if req.bbox.is_none() {
        profile_layers(&board.layers)
    } else {
        Vec::new()
    };
    let mut sources = Sources::new();
    for &index in selected.iter().chain(&profiles) {
        sources
            .entry(index)
            .or_insert_with(|| layer_items(&board.layers[index], meter, reuse, &mut diagnostics));
    }

    let mut entries = Vec::with_capacity(selected.len());
    let mut styles = Vec::with_capacity(selected.len());
    for &index in &selected {
        let layer = &board.layers[index];
        let role = layer.identity.role.known().copied();
        let style = layer_style(role, req.side);
        let blocked_by = match &sources[&index] {
            Ok(_) => {
                if let LayerContent::Gerber(doc) = &layer.content {
                    diagnostics.extend(negative_diag(&layer.path, doc));
                }
                None
            }
            Err(ids) => {
                diagnostics.push(skipped_diag(&layer.path, ids));
                Some(ids.clone())
            }
        };
        entries.push(LayerEntry {
            path: layer.path.clone(),
            role,
            rgb: style.rgb_array(),
            alpha: style.alpha,
            raster_fallback: false,
            skipped: blocked_by.is_some(),
            blocked_by: blocked_by.unwrap_or_default(),
        });
        styles.push(style);
    }

    let bbox = canvas_bbox(req, &profiles, &selected, &sources);
    Ok(Prepared {
        diagnostics,
        selected,
        sources,
        entries,
        styles,
        bbox,
        tol_nm,
    })
}

/// 画布、PDF 回退规划、像素预算、合成与写文件。overlays 依次追加在全部层之上（与普通层一样参与
/// PDF 回退规划与像素预算；被像素预算阻断时登记 `board:board/markers`），不出现在 data.layers 中。
pub(crate) fn compose(
    req: &RenderRequest,
    prepared: Prepared,
    overlays: &[Overlay],
) -> Result<Rendered, CommandError> {
    let Prepared {
        mut diagnostics,
        selected,
        sources,
        mut entries,
        styles,
        bbox,
        tol_nm,
    } = prepared;
    let canvas = match CanvasTransform::new(bbox, req.dpi, req.side) {
        Ok(canvas) => canvas,
        Err(too_large) => {
            diagnostics.push(canvas_diag(&too_large, req.dpi));
            let size = (too_large.width_px, too_large.height_px);
            let data = render_data(req, bbox, size, entries, None);
            return Ok(Rendered {
                data,
                diagnostics,
                tol_nm,
                bbox,
            });
        }
    };

    let visible = canvas.visible_nm();
    let mut layers: Vec<DrawLayer<'_>> = selected
        .iter()
        .zip(&styles)
        .map(|(index, style)| DrawLayer {
            items: match &sources[index] {
                Ok(items) => items
                    .iter()
                    .filter(|item| item.bbox().intersects(visible))
                    .collect(),
                Err(_) => Vec::new(),
            },
            style: *style,
        })
        .collect();
    let mut outputs: Vec<String> = entries
        .iter()
        .map(|entry| format!("layer:{}/image", entry.path))
        .collect();
    for overlay in overlays {
        layers.push(DrawLayer {
            items: overlay
                .items
                .iter()
                .filter(|item| item.bbox().intersects(visible))
                .collect(),
            style: overlay.style,
        });
        entries.push(LayerEntry {
            path: overlay.name.to_owned(),
            role: None,
            rgb: overlay.style.rgb_array(),
            alpha: overlay.style.alpha,
            raster_fallback: false,
            skipped: false,
            blocked_by: Vec::new(),
        });
        outputs.push(MARKERS_OUTPUT.to_owned());
    }
    // 先确定 PDF 中哪些层改为栅格，再只对要栅格化的层计像素
    let fallback = match req.format {
        RenderFormat::Png => vec![None; layers.len()],
        RenderFormat::Pdf => pdf::plan_fallback(&layers, tol_nm, RENDER_PDF_VECTOR_POINTS_MAX),
    };
    let rasterized: Vec<bool> = match req.format {
        RenderFormat::Png => vec![true; layers.len()],
        RenderFormat::Pdf => fallback.iter().map(Option::is_some).collect(),
    };
    charge_raster_pixels(
        &mut layers,
        &mut entries,
        &outputs,
        &rasterized,
        &canvas,
        &mut diagnostics,
    );
    let bytes = match req.format {
        RenderFormat::Png => {
            png::compose_png(&layers, &canvas, tol_nm).map_err(CommandError::internal)?
        }
        RenderFormat::Pdf => {
            for (entry, fallback) in entries.iter_mut().zip(&fallback) {
                let Some(fallback) = fallback else {
                    continue;
                };
                if entry.skipped {
                    continue;
                }
                entry.raster_fallback = true;
                diagnostics.push(match *fallback {
                    Fallback::MaskDepth(depth) => fallback_diag(&entry.path, depth, &canvas),
                    Fallback::VectorBudget { cost, remaining } => {
                        vector_fallback_diag(&entry.path, cost, remaining, &canvas)
                    }
                });
            }
            let page = CanvasTransform::points(bbox, req.side);
            pdf::compose_pdf(&layers, &canvas, &page, tol_nm, &fallback)
                .map_err(CommandError::internal)?
        }
    };
    // 叠加层不出现在 data.layers 中
    entries.truncate(selected.len());

    let sha256 = match write_output(&req.out, &bytes, req.force) {
        Ok(()) => Some(
            Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        ),
        Err(WriteError::Exists) => return Err(exists_error(&req.out)),
        Err(WriteError::Io(why)) => {
            diagnostics.push(write_failed_diag(&req.out, &why));
            None
        }
    };
    let size = (u64::from(canvas.width_px()), u64::from(canvas.height_px()));
    let data = render_data(req, bbox, size, entries, sha256);
    Ok(Rendered {
        data,
        diagnostics,
        tol_nm,
        bbox,
    })
}

/// 组装 data。
fn render_data(
    req: &RenderRequest,
    bbox: BBox,
    (width_px, height_px): (u64, u64),
    layers: Vec<LayerEntry>,
    sha256: Option<String>,
) -> RenderData {
    RenderData {
        out: req.out.to_string_lossy().into_owned(),
        format: req.format,
        dpi: req.dpi,
        side: req.side,
        bbox_nm: bbox.into(),
        width_px,
        height_px,
        layers,
        sha256,
    }
}

/// 选层并按绘制顺序排列（见模块文档）。
fn select_layers(board: &BoardModel, req: &RenderRequest) -> Result<Vec<usize>, CommandError> {
    let role_of = |layer: &BoardLayer| layer.identity.role.known().copied();
    let selects = |layer: &BoardLayer, selector: &str| {
        layer.path == selector || role_of(layer).is_some_and(|role| role.as_str() == selector)
    };
    if let Some(unmatched) = req
        .layer
        .iter()
        .find(|selector| !board.layers.iter().any(|layer| selects(layer, selector)))
    {
        let available: Vec<String> = board
            .layers
            .iter()
            .map(|layer| {
                let role = role_of(layer).map_or("undetermined", LayerRole::as_str);
                format!("{} ({role})", layer.path)
            })
            .collect();
        return Err(CommandError::invalid_args(format!(
            "argument 'layer' value '{unmatched}' matches no layer path or role; layers: {}",
            available.join(", ")
        )));
    }
    let mut selected: Vec<usize> = (0..board.layers.len())
        .filter(|&index| {
            let layer = &board.layers[index];
            if req.layer.is_empty() {
                role_of(layer).is_some_and(|role| in_side_stack(role, req.side))
            } else {
                req.layer.iter().any(|selector| selects(layer, selector))
            }
        })
        .collect();
    selected.sort_by_key(|&index| (draw_rank(&board.layers[index], req.side), index));
    Ok(selected)
}

/// req.layer 为空时 side 视角下绘制的角色：全部铜层、视角面的阻焊 / 钢网 / 丝印、钻孔与板框。
fn in_side_stack(role: LayerRole, side: Side) -> bool {
    role.is_copper()
        || role.side() == Some(viewed_side(side))
        || matches!(role, LayerRole::Drill | LayerRole::Profile)
}

fn viewed_side(side: Side) -> LayerSide {
    match side {
        Side::Top => LayerSide::Top,
        Side::Bottom => LayerSide::Bottom,
    }
}

/// 绘制顺序键（小者先画）。叠层中的层按离视角面的远近：从顶面往下的深度在 top 视角下取负、
/// bottom 视角下取正；内层铜的深度按 copper_index 细分。之后依次是钻孔、板框、其他层。
fn draw_rank(layer: &BoardLayer, side: Side) -> (u8, i64) {
    let Some(role) = layer.identity.role.known().copied() else {
        return (3, 0);
    };
    let depth = match role {
        LayerRole::LegendTop => 0,
        LayerRole::PasteTop => 1,
        LayerRole::SoldermaskTop => 2,
        LayerRole::CopperTop => 3,
        LayerRole::CopperInner => 4,
        LayerRole::CopperBottom => 5,
        LayerRole::SoldermaskBottom => 6,
        LayerRole::PasteBottom => 7,
        LayerRole::LegendBottom => 8,
        LayerRole::Drill => return (1, 0),
        LayerRole::Profile => return (2, 0),
        LayerRole::Other | LayerRole::Unknown => return (3, 0),
    };
    let inner = match role {
        LayerRole::CopperInner => i64::from(layer.identity.copper_index.unwrap_or(0)),
        _ => 0,
    };
    let depth = (depth << 32) + inner;
    match side {
        Side::Top => (0, -depth),
        Side::Bottom => (0, depth),
    }
}

/// 一层的图元：Gerber 为展开结果（[`reuse_or_expand`]：reuse 中已有时复用，否则展开并计入 meter；
/// 展开诊断并入 diagnostics），Excellon 为钻孔与槽孔，权重计入 meter。被阻断时为阻断它的诊断（文件
/// 未能解析时为空）。
fn layer_items(
    layer: &BoardLayer,
    meter: &mut WorkMeter,
    reuse: &mut ExpandedLayers,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Item>, Vec<DiagId>> {
    match &layer.content {
        LayerContent::Gerber(doc) => {
            if doc.image_polarity.known().is_none() {
                return Err(merged_ids(
                    blocked_ids(&doc.image_polarity),
                    blocked_ids(&doc.geometry),
                ));
            }
            let Some(expanded) = reuse_or_expand(layer, meter, reuse) else {
                return Err(blocked_ids(&doc.geometry));
            };
            diagnostics.extend(expanded.diagnostics);
            match expanded.items {
                ResultValue::Known(items) => Ok(items),
                ResultValue::Blocked(ids) => Err(ids),
            }
        }
        LayerContent::Drill(doc) => drill_items(&layer.path, doc, meter, diagnostics),
        LayerContent::Unparsed => Err(Vec::new()),
    }
}

/// Excellon 层的 Dark 图元：钻孔为实心圆，槽孔为圆头描边（宽 = 孔径），先 hits 后 slots。孔径未知的
/// 刀具（未定义）画不出来，跳过。分配前按 hits 数 + 槽孔段数向 meter 计费，超出时不绘制该层。
fn drill_items(
    path: &str,
    doc: &DrillDoc,
    meter: &mut WorkMeter,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Item>, Vec<DiagId>> {
    let (Some(hits), Some(slots)) = (doc.hits.known(), doc.slots.known()) else {
        return Err(merged_ids(blocked_ids(&doc.hits), blocked_ids(&doc.slots)));
    };
    let weight = slots
        .iter()
        .map(|slot| slot_shape_count(&slot.path))
        .fold(count(hits.len()), u64::saturating_add);
    if let Err(e) = meter.charge(weight) {
        let diag = Diagnostic::new(
            RenderCode::DrillBudgetExceeded,
            format!(
                "drill layer '{path}' needs {weight} weight units but only {} of the command \
                 budget of {} remain; it is not drawn",
                e.limit - e.used,
                e.limit
            ),
        )
        .with_span(file_start(path))
        .blocking([format!("layer:{path}/items")]);
        return Err(push_blocking(diagnostics, diag));
    }
    let diameter = |tool: u32| {
        doc.tools
            .get(&tool)
            .and_then(|t| t.diameter.known().copied())
    };
    let mut items = Vec::with_capacity(hits.len() + slots.len());
    for (index, hit) in hits.iter().enumerate() {
        if let Some(diameter) = diameter(hit.tool) {
            let shape = Shape::Circle {
                center: hit.at,
                diameter,
            };
            items.push(drill_item(index, hit.pos, shape));
        }
    }
    for (index, slot) in slots.iter().enumerate() {
        if let Some(width) = diameter(slot.tool) {
            for shape in slot_shapes(&slot.path, width) {
                items.push(drill_item(index, slot.pos, shape));
            }
        }
    }
    Ok(items)
}

/// [`slot_shapes`] 的形状数（不分配）：直线槽 1，路由 max(段数, 1)。
fn slot_shape_count(path: &SlotPath) -> u64 {
    match path {
        SlotPath::Line { .. } => 1,
        SlotPath::Route { segments, .. } => count(segments.len()).max(1),
    }
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// 栅格像素预算：由近及远遍历要栅格化（rasterized 为 true）的非空层，每层把全部图元的
/// [`raster_cost`] 之和一次性向 `WorkMeter::new(RENDER_RASTER_PX_MAX)` 计费；超出的层清空图元、
/// 不绘制（render_work_budget_exceeded 阻断该层的 outputs 项——普通层为 `layer:<path>/image`，
/// 叠加层为 `board:board/markers`——再出 render_layer_skipped）。
fn charge_raster_pixels(
    layers: &mut [DrawLayer<'_>],
    entries: &mut [LayerEntry],
    outputs: &[String],
    rasterized: &[bool],
    canvas: &CanvasTransform,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut meter = WorkMeter::new(RENDER_RASTER_PX_MAX);
    for (((layer, entry), output), _) in layers
        .iter_mut()
        .zip(entries.iter_mut())
        .zip(outputs)
        .zip(rasterized)
        .rev()
        .filter(|(_, rasterized)| **rasterized)
    {
        if layer.items.is_empty() {
            continue;
        }
        // GroupKey 只在一个文件内有意义：部件估计的缓存每层一份
        let mut parts = HashMap::new();
        let px = layer
            .items
            .iter()
            .map(|item| raster_cost(item, canvas, &mut parts))
            .fold(0, u64::saturating_add);
        let Err(e) = meter.charge(px) else {
            continue;
        };
        let path = &entry.path;
        layer.items.clear();
        let diag = Diagnostic::new(
            RenderCode::WorkBudgetExceeded,
            format!(
                "layer '{path}' would rasterize about {px} pixels, over the remaining render \
                 budget of {} (total {RENDER_RASTER_PX_MAX}); it is not drawn",
                e.limit - e.used
            ),
        )
        .with_span(file_start(path))
        .blocking([output.clone()]);
        let ids = push_blocking(diagnostics, diag);
        diagnostics.push(skipped_diag(path, &ids));
        entry.skipped = true;
        entry.blocked_by = ids;
    }
}

/// 槽孔的形状：直线槽一段描边，路由每段一条描边（圆头相接即圆角连接），没有段时为起点的圆。
fn slot_shapes(path: &SlotPath, width: Nm) -> Vec<Shape> {
    match path {
        SlotPath::Line { from, to } => vec![Shape::Stroke {
            from: *from,
            to: *to,
            width,
        }],
        SlotPath::Route { start, segments } => {
            let mut at = *start;
            let mut shapes = Vec::with_capacity(segments.len());
            for segment in segments {
                let (shape, end) = match segment {
                    Segment::Line { to } => (
                        Shape::Stroke {
                            from: at,
                            to: *to,
                            width,
                        },
                        *to,
                    ),
                    Segment::Arc(arc) => (Shape::ArcStroke { arc: *arc, width }, arc.end),
                };
                shapes.push(shape);
                at = end;
            }
            if shapes.is_empty() {
                shapes.push(Shape::Circle {
                    center: *start,
                    diameter: width,
                });
            }
            shapes
        }
    }
}

fn drill_item(index: usize, pos: SrcPos, shape: Shape) -> Item {
    Item {
        polarity: Polarity::Dark,
        origin: ItemOrigin {
            object: u32::try_from(index).unwrap_or(u32::MAX),
            instance: 0,
            pos,
            aperture: None,
            kind: synthetic_kind(&shape),
            attrs: AttrSetId::EMPTY,
            block: None,
        },
        shape,
    }
}

fn blocked_ids<T>(value: &ResultValue<T>) -> Vec<DiagId> {
    match value {
        ResultValue::Known(_) => Vec::new(),
        ResultValue::Blocked(ids) => ids.clone(),
    }
}

/// 两组 id 按顺序合并去重。
fn merged_ids(mut ids: Vec<DiagId>, more: Vec<DiagId>) -> Vec<DiagId> {
    for id in more {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// 画布范围（见模块文档）；什么都没有时为原点（1 × 1 像素）。
fn canvas_bbox(
    req: &RenderRequest,
    profiles: &[usize],
    selected: &[usize],
    sources: &Sources,
) -> BBox {
    if let Some(b) = req.bbox {
        return BBox {
            min: Point { x: b.x0, y: b.y0 },
            max: Point { x: b.x1, y: b.y1 },
        };
    }
    known_items(sources, profiles)
        .filter_map(|items| dark_centerline_bbox(items))
        .reduce(BBox::union)
        .or_else(|| {
            known_items(sources, selected)
                .flatten()
                .map(Item::bbox)
                .reduce(BBox::union)
        })
        .unwrap_or(BBox::from_point(Point {
            x: Nm::ZERO,
            y: Nm::ZERO,
        }))
}

fn known_items<'s>(
    sources: &'s Sources,
    indices: &'s [usize],
) -> impl Iterator<Item = &'s Vec<Item>> + 's {
    indices
        .iter()
        .filter_map(|index| sources.get(index)?.as_ref().ok())
}

/// 文件开头（byte 0）的 span：层级诊断的位置。
fn file_start(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

fn skipped_diag(path: &str, blocked_by: &[DiagId]) -> Diagnostic {
    let why = if blocked_by.is_empty() {
        "the file could not be parsed".to_owned()
    } else {
        let ids: Vec<&str> = blocked_by.iter().map(|id| id.0.as_str()).collect();
        format!("it is blocked by {}", ids.join(", "))
    };
    Diagnostic::new(
        RenderCode::LayerSkipped,
        format!("layer '{path}' is not drawn: {why}"),
    )
    .with_span(file_start(path))
}

/// 负片层按原样绘制的提示；不是负片时为 None。
fn negative_diag(path: &str, doc: &GerberDoc) -> Option<Diagnostic> {
    let file = doc.file_polarity == Some(FilePolarity::Negative);
    let image = doc.image_polarity.known() == Some(&ImagePolarity::Negative);
    let source = match (file, image) {
        (false, false) => return None,
        (true, false) => ".FilePolarity,Negative",
        (false, true) => "image_polarity negative",
        (true, true) => ".FilePolarity,Negative and image_polarity negative",
    };
    Some(
        Diagnostic::new(
            RenderCode::NegativeLayerAsDrawn,
            format!(
                "layer '{path}' is negative ({source}): it is drawn as-is, the image is not \
                 inverted"
            ),
        )
        .with_span(file_start(path)),
    )
}

fn canvas_diag(too_large: &CanvasTooLarge, dpi: u32) -> Diagnostic {
    Diagnostic::new(
        RenderCode::CanvasTooLarge,
        format!(
            "the canvas would be {}x{} pixels at {dpi} dpi, over the limit of {RENDER_MAX_DIM_PX} \
             pixels per side and {RENDER_MAX_PIXELS} pixels in total: nothing is rendered and no \
             file is written; at most {} dpi fits, or pass a smaller bbox",
            too_large.width_px, too_large.height_px, too_large.max_dpi
        ),
    )
    .blocking([SHA256_OUTPUT])
}

fn fallback_diag(path: &str, depth: usize, canvas: &CanvasTransform) -> Diagnostic {
    Diagnostic::new(
        RenderCode::PdfRasterFallback,
        format!(
            "layer '{path}' needs {depth} nested masks in the PDF, more than \
             {RENDER_PDF_MAX_MASK_DEPTH}: it is embedded as a {}x{} pixel raster at {} dpi",
            canvas.width_px(),
            canvas.height_px(),
            canvas.dpi()
        ),
    )
    .with_span(file_start(path))
}

fn vector_fallback_diag(
    path: &str,
    cost: u64,
    remaining: u64,
    canvas: &CanvasTransform,
) -> Diagnostic {
    Diagnostic::new(
        RenderCode::PdfVectorBudgetFallback,
        format!(
            "layer '{path}' needs {cost} vector cost units (path points + \
             {RENDER_PDF_FIGURE_COST} per figure), over the remaining PDF vector budget of \
             {remaining} (total {RENDER_PDF_VECTOR_POINTS_MAX}); it is embedded as a {w}x{h} \
             pixel raster at {dpi} dpi",
            w = canvas.width_px(),
            h = canvas.height_px(),
            dpi = canvas.dpi()
        ),
    )
    .with_span(file_start(path))
}

fn write_failed_diag(out: &Path, why: &str) -> Diagnostic {
    Diagnostic::new(
        RenderCode::OutputWriteFailed,
        format!("cannot write '{}': {why}", out.display()),
    )
    .blocking([SHA256_OUTPUT])
}

fn exists_error(out: &Path) -> CommandError {
    CommandError::invalid_args(format!(
        "argument 'out' names an existing file '{}'; it is not overwritten: choose another path \
         or delete the file first (the CLI also accepts --force)",
        out.display()
    ))
}

/// [`write_output`] 失败的原因。
#[derive(Debug)]
enum WriteError {
    /// 文件已存在且未 force：没有写入，原文件不变。
    Exists,
    /// 其他 I/O 错误（写了一半的文件已尽量删除）。
    Io(String),
}

/// 写出 bytes（action (8)）：force 为 false 时 create_new（存在性检查与创建是同一步），否则
/// create + truncate。
fn write_output(path: &Path, bytes: &[u8], force: bool) -> Result<(), WriteError> {
    let mut options = OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(WriteError::Exists),
        Err(e) => return Err(WriteError::Io(e.to_string())),
    };
    if let Err(e) = file.write_all(bytes) {
        drop(file);
        let cleanup = match fs::remove_file(path) {
            Ok(()) => String::new(),
            Err(r) => format!("; the partly written file could not be removed: {r}"),
        };
        return Err(WriteError::Io(format!("{e}{cleanup}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::JSON_SAFE_COORD_MAX;
    use crate::render::palette::Rgb;
    use copperlens_geom::expand::ItemKind;
    use copperlens_model::diag::{CommonCode, GeomCode};

    const MM: i64 = 1_000_000;

    /// 覆盖整个画布的大圆（像素窗口 = 画布面积）。
    fn covering_circle(index: usize) -> Item {
        Item {
            polarity: Polarity::Dark,
            shape: Shape::Circle {
                center: Point {
                    x: Nm(50 * MM),
                    y: Nm(50 * MM),
                },
                diameter: Nm(300 * MM),
            },
            origin: ItemOrigin {
                object: u32::try_from(index).unwrap_or(u32::MAX),
                instance: 0,
                pos: SrcPos {
                    byte_start: 0,
                    byte_end: 0,
                    line: 1,
                    col: 1,
                },
                aperture: None,
                kind: ItemKind::Flash,
                attrs: AttrSetId::EMPTY,
                block: None,
            },
        }
    }

    fn entry(path: &str) -> LayerEntry {
        LayerEntry {
            path: path.to_owned(),
            role: None,
            rgb: [0, 0, 0],
            alpha: 255,
            raster_fallback: false,
            skipped: false,
            blocked_by: Vec::new(),
        }
    }

    #[test]
    fn blocked_overlay_registers_markers_output() {
        // 100 mm 见方 @ 254 dpi：1000 × 1000 像素；叠加层的估计超出全部栅格预算
        let bbox = BBox {
            min: Point { x: Nm(0), y: Nm(0) },
            max: Point {
                x: Nm(100 * MM),
                y: Nm(100 * MM),
            },
        };
        let canvas = CanvasTransform::new(bbox, 254, Side::Top).expect("canvas fits");
        let area = u64::from(canvas.width_px()) * u64::from(canvas.height_px());
        let count = usize::try_from(RENDER_RASTER_PX_MAX / area + 1).expect("count fits");
        let base_items = [covering_circle(0)];
        let marker_items: Vec<Item> = (0..count).map(covering_circle).collect();
        let style = Style {
            rgb: Rgb(229, 53, 44),
            alpha: 255,
        };
        let mut layers = vec![
            DrawLayer {
                items: base_items.iter().collect(),
                style,
            },
            DrawLayer {
                items: marker_items.iter().collect(),
                style,
            },
        ];
        let mut entries = vec![entry("base.gbr"), entry("annotate_markers_fail")];
        let outputs = ["layer:base.gbr/image".to_owned(), MARKERS_OUTPUT.to_owned()];
        let mut diagnostics = Vec::new();
        charge_raster_pixels(
            &mut layers,
            &mut entries,
            &outputs,
            &[true, true],
            &canvas,
            &mut diagnostics,
        );

        // 叠加层（最近）先计费并被阻断；底层仍在剩余预算内
        assert!(layers[1].items.is_empty());
        assert!(entries[1].skipped);
        assert_eq!(layers[0].items.len(), 1);
        assert!(!entries[0].skipped);
        let budget: Vec<&Diagnostic> = diagnostics
            .iter()
            .filter(|d| d.code == RenderCode::WorkBudgetExceeded.into())
            .collect();
        assert_eq!(budget.len(), 1, "{diagnostics:?}");
        assert_eq!(budget[0].affected_outputs, ["board:board/markers"]);
        assert_eq!(entries[1].blocked_by, [budget[0].id.clone()]);
    }

    fn kicad_style() -> LoadedBoard {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/generated/packages/kicad-style");
        load_board(&[dir], &[]).expect("fixture loads")
    }

    fn render_request() -> RenderRequest {
        RenderRequest {
            inputs: Vec::new(),
            overrides: Vec::new(),
            out: "unused.png".into(),
            format: RenderFormat::Png,
            layer: Vec::new(),
            side: Side::Top,
            dpi: 254,
            bbox: None,
            force: false,
        }
    }

    #[test]
    fn prepare_charges_the_given_meter() {
        let req = render_request();

        let mut starved = WorkMeter::new(1);
        let prepared = prepare(
            &req,
            kicad_style(),
            &mut starved,
            &mut ExpandedLayers::new(),
        )
        .expect("prepare runs");
        let skipped_gerber = prepared.entries.iter().any(|e| {
            e.skipped
                && std::path::Path::new(&e.path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gbr"))
        });
        assert!(skipped_gerber, "no Gerber layer skipped");
        assert!(
            prepared
                .diagnostics
                .iter()
                .any(|d| d.code == GeomCode::PackageBudgetExceeded.into()),
            "{:?}",
            prepared.diagnostics
        );

        let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
        let prepared = prepare(&req, kicad_style(), &mut meter, &mut ExpandedLayers::new())
            .expect("prepare runs");
        assert!(prepared.entries.iter().all(|e| !e.skipped));
        assert!(meter.used() > 0);
    }

    #[test]
    fn reused_items_pass_json_range_guard() {
        let circle = |x: i64| Item {
            shape: Shape::Circle {
                center: Point { x: Nm(x), y: Nm(0) },
                diameter: Nm(2 * MM),
            },
            ..covering_circle(0)
        };

        let beyond = crate::load::reused(
            "x.gbr",
            ResultValue::Known(vec![circle(JSON_SAFE_COORD_MAX)]),
        );
        assert!(matches!(beyond.items, ResultValue::Blocked(_)));
        assert_eq!(beyond.diagnostics.len(), 1, "{:?}", beyond.diagnostics);
        assert_eq!(
            beyond.diagnostics[0].code,
            CommonCode::JsonIntegerOutOfRange.into()
        );

        let within = crate::load::reused("x.gbr", ResultValue::Known(vec![circle(0)]));
        assert!(matches!(within.items, ResultValue::Known(_)));
        assert!(within.diagnostics.is_empty());
    }
}
