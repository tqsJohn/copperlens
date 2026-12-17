//! 叠层 PDF（krilla）。所有者：TASK-015
//!
//! - 文档：`Document::new_with(SerializeSettings::default())`，元数据只写 creator（不写任何日期）；
//!   krilla 的文档 id 由内容的稳定哈希生成，输出只取决于输入；
//! - 一页，尺寸为画布 bbox 的 Q8 pt 值；坐标与 PNG 走同一套整数换算（72 dpi，即 1/256 pt）；
//! - 每层画在一个固定 opacity 的透明组里；层内按极性 run：先为每个 Clear run 按逆序 push 一个亮度
//!   蒙版（白底、Clear 区域黑），再按顺序画 Dark run，越过对应的 Clear run 时 pop——Clear 只遮住它
//!   之前的 Dark（G11）；排在所有 Dark 之前的 Clear run 不清除任何东西，直接略过；
//! - Group 的局部图形每个 GroupKey 只展平一次，用 push_transform 平移复用；Off 部件用局部蒙版，只在
//!   光圈内开洞（G9）；
//! - 蒙版嵌套深度（Clear run 数 + Group 内 Off run 数的最大值）超过 [`RENDER_PDF_MAX_MASK_DEPTH`] 的
//!   层改为嵌入该层的栅格：raster 掩膜着色后 `Image::from_rgba8`，按像素网格对齐页面左上角；
//! - 矢量预算：每份文档按绘制顺序累计矢量层可见图元的展开权重（`item_weight`，Group 按全部部件计），
//!   超过 [`RENDER_PDF_VECTOR_WEIGHT_MAX`] 的层同样改为嵌入栅格（不计入预算），矢量部分的内存因此
//!   有上界。

use std::collections::HashMap;
use std::slice;

use copperlens_geom::expand::{item_weight, Exposure, GroupKey, Item, Shape, WorkMeter};
use copperlens_model::graphics::Polarity;
use copperlens_model::num::div_round_half_even;
use krilla::color::{luma, rgb};
use krilla::geom::{Path, PathBuilder, Size, Transform};
use krilla::image::Image;
use krilla::mask::{Mask, MaskType};
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin, Paint, Stroke};
use krilla::surface::Surface;
use krilla::{Document, SerializeSettings};

use super::raster::rasterize_layer;
use super::transform::{CanvasTransform, Figure, Q8Point, PT_PER_INCH};
use super::DrawLayer;

/// 一层允许的蒙版嵌套深度；超过时该层以栅格嵌入。
pub const RENDER_PDF_MAX_MASK_DEPTH: usize = 64;

/// 一份 PDF 中以矢量绘制的图元展开权重之和的上限；超出的层以栅格嵌入。
pub const RENDER_PDF_VECTOR_WEIGHT_MAX: u64 = 1_000_000;

/// 局部蒙版白底在 On 部件包围盒外多留的边（Q8，1 pt）。
const LOCAL_MASK_MARGIN_Q8: i32 = 256;

/// 一层改为栅格嵌入的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fallback {
    /// 蒙版嵌套深度超过 [`RENDER_PDF_MAX_MASK_DEPTH`]。
    MaskDepth(usize),
    /// 该层矢量权重 weight 超过矢量预算的剩余量 remaining（[`RENDER_PDF_VECTOR_WEIGHT_MAX`]）。
    VectorBudget { weight: u64, remaining: u64 },
}

/// [`compose_pdf`] 的结果。
pub(crate) struct PdfOutput {
    pub bytes: Vec<u8>,
    /// 与输入层一一对应：改为栅格嵌入的层为 Some(原因)。
    pub fallback: Vec<Option<Fallback>>,
}

/// 生成 PDF：raster 为栅格回退用的像素画布，page 为页面坐标（pt）。
pub(crate) fn compose_pdf(
    layers: &[DrawLayer<'_>],
    raster: &CanvasTransform,
    page: &CanvasTransform,
    tol_nm: i64,
) -> Result<PdfOutput, String> {
    let mut document = Document::new_with(SerializeSettings::default());
    document.set_metadata(Metadata::new().creator("copperlens".to_owned()));
    let (width, height) = page.extent_q8();
    let settings = PageSettings::from_wh(
        CanvasTransform::to_f32(width),
        CanvasTransform::to_f32(height),
    )
    .ok_or_else(|| format!("invalid PDF page size {width}x{height} (1/256 pt)"))?;
    let mut fallback = Vec::with_capacity(layers.len());
    let mut vector_meter = WorkMeter::new(RENDER_PDF_VECTOR_WEIGHT_MAX);
    {
        let mut pdf_page = document.start_page_with(settings);
        let mut surface = pdf_page.surface();
        for layer in layers {
            if layer.items.is_empty() {
                fallback.push(None);
                continue;
            }
            let reason = fallback_reason(&layer.items, &mut vector_meter);
            match reason {
                Some(_) => draw_raster(&mut surface, layer, raster, tol_nm)?,
                None => draw_vector(&mut surface, layer, page, tol_nm),
            }
            fallback.push(reason);
        }
        surface.finish();
        pdf_page.finish();
    }
    let bytes = document
        .finish()
        .map_err(|e| format!("PDF serialization failed: {e:?}"))?;
    Ok(PdfOutput { bytes, fallback })
}

/// 一层是否改为栅格嵌入：先看蒙版嵌套深度，再向矢量预算计费（只有以矢量绘制的层计费）。
fn fallback_reason(items: &[&Item], vector_meter: &mut WorkMeter) -> Option<Fallback> {
    let depth = mask_depth(items);
    if depth > RENDER_PDF_MAX_MASK_DEPTH {
        return Some(Fallback::MaskDepth(depth));
    }
    let weight = items
        .iter()
        .map(|item| item_weight(item))
        .fold(0, u64::saturating_add);
    vector_meter
        .charge(weight)
        .err()
        .map(|e| Fallback::VectorBudget {
            weight,
            remaining: e.limit - e.used,
        })
}

/// 按极性切成 run（保持顺序），去掉排在所有 Dark 之前的 Clear run。
fn polarity_runs<'a, 'b>(items: &'b [&'a Item]) -> Vec<(Polarity, &'b [&'a Item])> {
    items
        .chunk_by(|a, b| a.polarity == b.polarity)
        .skip_while(|run| run[0].polarity == Polarity::Clear)
        .map(|run| (run[0].polarity, run))
        .collect()
}

/// 按曝光切成 run（保持顺序），去掉排在所有 On 之前的 Off run。
fn exposure_runs<T>(parts: &[(Exposure, T)]) -> Vec<(Exposure, &[(Exposure, T)])> {
    parts
        .chunk_by(|a, b| a.0 == b.0)
        .skip_while(|run| run[0].0 == Exposure::Off)
        .map(|run| (run[0].0, run))
        .collect()
}

/// 蒙版嵌套深度：Clear run 数 + Group 内 Off run 数的最大值。
fn mask_depth(items: &[&Item]) -> usize {
    let clear_runs = polarity_runs(items)
        .iter()
        .filter(|(polarity, _)| *polarity == Polarity::Clear)
        .count();
    let group_depth = items
        .iter()
        .filter_map(|item| match &item.shape {
            Shape::Group { parts, .. } => Some(
                exposure_runs(parts)
                    .iter()
                    .filter(|(exposure, _)| *exposure == Exposure::Off)
                    .count(),
            ),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    clear_runs + group_depth
}

/// Group 的局部图形（相对 at，Q8）与 On 部件的包围盒（外扩 [`LOCAL_MASK_MARGIN_Q8`]）。
struct LocalGroup {
    parts: Vec<(Exposure, Figure)>,
    on_bounds: Option<(i32, i32, i32, i32)>,
}

impl LocalGroup {
    fn new(parts: &[(Exposure, Shape)], page: &CanvasTransform, tol_nm: i64) -> LocalGroup {
        let parts: Vec<(Exposure, Figure)> = parts
            .iter()
            .filter_map(|(exposure, shape)| {
                page.figure(shape, tol_nm, true)
                    .map(|figure| (*exposure, figure))
            })
            .collect();
        let on_bounds = parts
            .iter()
            .filter(|(exposure, _)| *exposure == Exposure::On)
            .filter_map(|(_, figure)| figure.bounds())
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
            .map(|(x0, y0, x1, y1)| {
                (
                    x0.saturating_sub(LOCAL_MASK_MARGIN_Q8),
                    y0.saturating_sub(LOCAL_MASK_MARGIN_Q8),
                    x1.saturating_add(LOCAL_MASK_MARGIN_Q8),
                    y1.saturating_add(LOCAL_MASK_MARGIN_Q8),
                )
            });
        LocalGroup { parts, on_bounds }
    }
}

/// 同一层内按 GroupKey 共享的局部图形（GroupKey 只在一个文件内有意义，每层一份）。
type GroupCache = HashMap<GroupKey, LocalGroup>;

/// 矢量画一层：透明组 + 按 Clear run 嵌套的亮度蒙版。
fn draw_vector(
    surface: &mut Surface<'_>,
    layer: &DrawLayer<'_>,
    page: &CanvasTransform,
    tol_nm: i64,
) {
    let [r, g, b] = layer.style.rgb_array();
    let paint: Paint = rgb::Color::new(r, g, b).into();
    let runs = polarity_runs(&layer.items);
    let mut groups = GroupCache::new();
    surface.push_opacity(opacity(layer.style.alpha));
    for (polarity, items) in runs.iter().rev() {
        if *polarity == Polarity::Clear {
            let mask = clear_mask(surface, items, page, tol_nm, &mut groups);
            surface.push_mask(mask);
        }
    }
    for (polarity, items) in &runs {
        match polarity {
            Polarity::Dark => draw_items(surface, items, &paint, page, tol_nm, &mut groups),
            Polarity::Clear => surface.pop(),
        }
    }
    surface.pop();
}

/// 一个 Clear run 的亮度蒙版：整页白底，run 中的图形画黑。
fn clear_mask(
    surface: &mut Surface<'_>,
    items: &[&Item],
    page: &CanvasTransform,
    tol_nm: i64,
    groups: &mut GroupCache,
) -> Mask {
    let (width, height) = page.extent_q8();
    let mut builder = surface.stream_builder();
    {
        let mut mask_surface = builder.surface();
        draw_figure(
            &mut mask_surface,
            &rect(0, 0, width, height),
            &luma::Color::white().into(),
        );
        draw_items(
            &mut mask_surface,
            items,
            &luma::Color::black().into(),
            page,
            tol_nm,
            groups,
        );
        mask_surface.finish();
    }
    Mask::new(builder.finish(), MaskType::Luminosity)
}

/// 按顺序画图元（Group 经局部图形与平移）。
fn draw_items(
    surface: &mut Surface<'_>,
    items: &[&Item],
    paint: &Paint,
    page: &CanvasTransform,
    tol_nm: i64,
    groups: &mut GroupCache,
) {
    for item in items {
        match &item.shape {
            Shape::Group { key, at, parts } => {
                let group = groups
                    .entry(*key)
                    .or_insert_with(|| LocalGroup::new(parts, page, tol_nm));
                draw_group(surface, group, page.px_q8(*at), paint);
            }
            shape => {
                if let Some(figure) = page.figure(shape, tol_nm, false) {
                    draw_figure(surface, &figure, paint);
                }
            }
        }
    }
}

/// 在 at 处画一个 Group：On 部件按顺序画，Off run 以局部亮度蒙版遮住它之前的 On 部件。
fn draw_group(surface: &mut Surface<'_>, group: &LocalGroup, at: Q8Point, paint: &Paint) {
    let Some((x0, y0, x1, y1)) = group.on_bounds else {
        return;
    };
    let runs = exposure_runs(&group.parts);
    surface.push_transform(&Transform::from_translate(
        CanvasTransform::to_f32(at.0),
        CanvasTransform::to_f32(at.1),
    ));
    for (exposure, parts) in runs.iter().rev() {
        if *exposure == Exposure::Off {
            let mask = off_mask(surface, &rect(x0, y0, x1, y1), parts);
            surface.push_mask(mask);
        }
    }
    for (exposure, parts) in &runs {
        match exposure {
            Exposure::On => {
                for (_, figure) in *parts {
                    draw_figure(surface, figure, paint);
                }
            }
            Exposure::Off => surface.pop(),
        }
    }
    surface.pop();
}

/// Group 内一个 Off run 的局部亮度蒙版：On 部件范围白底，Off 部件画黑。
fn off_mask(surface: &mut Surface<'_>, background: &Figure, parts: &[(Exposure, Figure)]) -> Mask {
    let mut builder = surface.stream_builder();
    {
        let mut mask_surface = builder.surface();
        draw_figure(&mut mask_surface, background, &luma::Color::white().into());
        let black: Paint = luma::Color::black().into();
        for (_, figure) in parts {
            draw_figure(&mut mask_surface, figure, &black);
        }
        mask_surface.finish();
    }
    Mask::new(builder.finish(), MaskType::Luminosity)
}

/// 嵌入一层的栅格：掩膜按颜色与固定 alpha 着色（非预乘 RGBA），图像宽 = width_px · 72 / dpi pt。
fn draw_raster(
    surface: &mut Surface<'_>,
    layer: &DrawLayer<'_>,
    raster: &CanvasTransform,
    tol_nm: i64,
) -> Result<(), String> {
    let mask = rasterize_layer(&layer.items, raster, tol_nm).ok_or_else(|| {
        format!(
            "cannot allocate a {}x{} pixel raster",
            raster.width_px(),
            raster.height_px()
        )
    })?;
    let [r, g, b] = layer.style.rgb_array();
    let alpha = u32::from(layer.style.alpha);
    let mut rgba = Vec::with_capacity(mask.data().len());
    for cover in mask.data().as_chunks::<4>().0 {
        let a = (alpha * u32::from(cover[3]) + 127) / 255;
        rgba.extend_from_slice(&[r, g, b, u8::try_from(a).unwrap_or(u8::MAX)]);
    }
    let image = Image::from_rgba8(rgba, raster.width_px(), raster.height_px());
    let width = pt_q8_of_px(raster.width_px(), raster.dpi());
    let height = pt_q8_of_px(raster.height_px(), raster.dpi());
    let size = Size::from_wh(
        CanvasTransform::to_f32(width),
        CanvasTransform::to_f32(height),
    )
    .ok_or_else(|| format!("invalid raster size {width}x{height} (1/256 pt)"))?;
    surface.draw_image(image, size);
    Ok(())
}

/// px 个像素在 dpi 下的长度（Q8 pt）：div_round_half_even(px · 72 · 256, dpi)。
fn pt_q8_of_px(px: u32, dpi: u32) -> i32 {
    let q8 = div_round_half_even(
        i128::from(px) * i128::from(PT_PER_INCH) * 256,
        i128::from(dpi.max(1)),
    )
    .unwrap_or(0);
    i32::try_from(q8).unwrap_or(i32::MAX)
}

/// 固定 alpha → opacity：先取 Q8 定点 div_round_half_even(alpha · 256, 255)，再转 f32。
fn opacity(alpha: u8) -> NormalizedF32 {
    let q8 = div_round_half_even(i128::from(alpha) * 256, 255).unwrap_or(256);
    let q8 = i32::try_from(q8).unwrap_or(256);
    NormalizedF32::new(CanvasTransform::to_f32(q8)).unwrap_or(NormalizedF32::ONE)
}

/// 轴对齐矩形 (x0, y0)–(x1, y1)（Q8）。
fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Figure {
    Figure::Fill(vec![vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]])
}

/// 用 paint 画一个图形：Fill 按 nonzero 填充，Stroke 为圆头圆角描边。
fn draw_figure(surface: &mut Surface<'_>, figure: &Figure, paint: &Paint) {
    match figure {
        Figure::Fill(contours) => {
            if let Some(path) = build_path(contours, true) {
                surface.set_stroke(None);
                surface.set_fill(Some(Fill {
                    paint: paint.clone(),
                    ..Fill::default()
                }));
                surface.draw_path(&path);
            }
        }
        Figure::Stroke { points, width_q8 } => {
            if let Some(path) = build_path(slice::from_ref(points), false) {
                surface.set_fill(None);
                surface.set_stroke(Some(Stroke {
                    paint: paint.clone(),
                    width: CanvasTransform::to_f32(*width_q8),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                }));
                surface.draw_path(&path);
            }
        }
    }
}

/// Q8 折线 / 轮廓 → krilla 路径；close 为 true 时每条轮廓闭合。没有可画的段时为 None。
fn build_path(contours: &[Vec<Q8Point>], close: bool) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for contour in contours {
        let Some(((x, y), rest)) = contour.split_first() else {
            continue;
        };
        builder.move_to(CanvasTransform::to_f32(*x), CanvasTransform::to_f32(*y));
        for (x, y) in rest {
            builder.line_to(CanvasTransform::to_f32(*x), CanvasTransform::to_f32(*y));
        }
        if close {
            builder.close();
        }
    }
    builder.finish()
}
