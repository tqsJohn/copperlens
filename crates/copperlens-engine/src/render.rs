//! render（PNG / PDF）。所有者：TASK-015
//!
//! 叠层图：[`load_board`] → 选层 → 图元（Gerber 用 [`expand_layer`] 展开，Excellon 的钻孔 / 槽孔转为
//! 圆与圆头描边）→ 画布 → PNG（tiny-skia 不抗锯齿掩膜 + 整数 alpha 合成）或 PDF（krilla 矢量 +
//! 亮度蒙版）→ 写 req.out。只用展开结果，不做布尔与多边形化（不经 TASK-013 的 compose，region 一律按
//! nonzero 填充）。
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

mod palette;
mod pdf;
mod png;
mod raster;
mod transform;

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use copperlens_geom::expand::{expand_layer, ExpandBudget, Item, ItemOrigin, Shape};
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

use self::palette::{layer_style, Style};
use self::transform::{CanvasTooLarge, CanvasTransform};
use crate::load::{dark_centerline_bbox, load_board, profile_layers, BBoxJson, LoadedBoard};

pub use self::pdf::RENDER_PDF_MAX_MASK_DEPTH;
pub use self::transform::{flatten_tolerance_nm, RENDER_MAX_DIM_PX, RENDER_MAX_PIXELS};

/// 画布超出上限或写文件失败时被置为 null 的输出。
const SHA256_OUTPUT: &str = "board:board/sha256";

/// render 的 data（字段顺序即 JSON 顺序）。
#[derive(Debug, Serialize)]
struct RenderData {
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
    /// PDF 中该层以栅格嵌入（蒙版嵌套过深）。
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

/// `copperlens render` / `pcb_render`。
pub fn run(req: &RenderRequest) -> Result<CommandOutput, CommandError> {
    let tol_nm = flatten_tolerance_nm(req.dpi);
    let LoadedBoard {
        board,
        mut diagnostics,
    } = load_board(&req.inputs, &req.overrides)?;
    let selected = select_layers(&board, req)?;

    // 每层只取一次图元：选中的层，以及（没有 req.bbox 时）决定画布的 Profile 层
    let profiles = if req.bbox.is_none() {
        profile_layers(&board.layers)
    } else {
        Vec::new()
    };
    let mut sources = Sources::new();
    for &index in selected.iter().chain(&profiles) {
        sources
            .entry(index)
            .or_insert_with(|| layer_items(&board.layers[index], &mut diagnostics));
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
    let canvas = match CanvasTransform::new(bbox, req.dpi, req.side) {
        Ok(canvas) => canvas,
        Err(too_large) => {
            diagnostics.push(canvas_diag(&too_large, req.dpi));
            let size = (too_large.width_px, too_large.height_px);
            return finish(req, bbox, size, entries, None, diagnostics, tol_nm);
        }
    };

    let visible = canvas.visible_nm();
    let layers: Vec<DrawLayer<'_>> = selected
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
    let bytes = match req.format {
        RenderFormat::Png => {
            png::compose_png(&layers, &canvas, tol_nm).map_err(CommandError::internal)?
        }
        RenderFormat::Pdf => {
            let page = CanvasTransform::points(bbox, req.side);
            let output = pdf::compose_pdf(&layers, &canvas, &page, tol_nm)
                .map_err(CommandError::internal)?;
            for (entry, depth) in entries.iter_mut().zip(&output.fallback_depth) {
                if let Some(depth) = depth {
                    entry.raster_fallback = true;
                    diagnostics.push(fallback_diag(&entry.path, *depth, &canvas));
                }
            }
            output.bytes
        }
    };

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
    finish(req, bbox, size, entries, sha256, diagnostics, tol_nm)
}

/// 组装 data，诊断排序并分配 id，回显展平容差。
fn finish(
    req: &RenderRequest,
    bbox: BBox,
    (width_px, height_px): (u64, u64),
    layers: Vec<LayerEntry>,
    sha256: Option<String>,
    mut diagnostics: Vec<Diagnostic>,
    tol_nm: i64,
) -> Result<CommandOutput, CommandError> {
    let data = RenderData {
        out: req.out.to_string_lossy().into_owned(),
        format: req.format,
        dpi: req.dpi,
        side: req.side,
        bbox_nm: bbox.into(),
        width_px,
        height_px,
        layers,
        sha256,
    };
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    Ok(CommandOutput::new(&data, diagnostics)?.with_flatten_tolerance_nm(tol_nm))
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

/// 一层的图元：Gerber 为展开结果（展开诊断并入 diagnostics），Excellon 为钻孔与槽孔；被阻断时为阻断
/// 它的诊断（文件未能解析时为空）。
fn layer_items(
    layer: &BoardLayer,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<Item>, Vec<DiagId>> {
    match &layer.content {
        LayerContent::Gerber(doc) => match (&doc.image_polarity, &doc.geometry) {
            (ResultValue::Known(_), ResultValue::Known(stream)) => {
                let expanded = expand_layer(&layer.path, stream, &ExpandBudget::DEFAULT);
                diagnostics.extend(expanded.diagnostics);
                match expanded.items {
                    ResultValue::Known(items) => Ok(items),
                    ResultValue::Blocked(ids) => Err(ids),
                }
            }
            (polarity, geometry) => Err(merged_ids(blocked_ids(polarity), blocked_ids(geometry))),
        },
        LayerContent::Drill(doc) => drill_items(doc),
        LayerContent::Unparsed => Err(Vec::new()),
    }
}

/// Excellon 层的 Dark 图元：钻孔为实心圆，槽孔为圆头描边（宽 = 孔径），先 hits 后 slots。孔径未知的
/// 刀具（未定义）画不出来，跳过。
fn drill_items(doc: &DrillDoc) -> Result<Vec<Item>, Vec<DiagId>> {
    let (Some(hits), Some(slots)) = (doc.hits.known(), doc.slots.known()) else {
        return Err(merged_ids(blocked_ids(&doc.hits), blocked_ids(&doc.slots)));
    };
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
        shape,
        origin: ItemOrigin {
            object: u32::try_from(index).unwrap_or(u32::MAX),
            instance: 0,
            pos,
            aperture: None,
        },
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
