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
//! - 矢量预算（[`plan_fallback`]，在任何绘制之前）：每份文档由近及远（绘制顺序的逆序）逐层累计
//!   矢量成本 = Σ 图元 (展平路径点数 + [`RENDER_PDF_FIGURE_COST`])；点数由
//!   `transform::figure_point_count` 按 figure() 的同一展平规则不分配地计算，Group 每次 flash 都按
//!   全部部件计（GroupCache 只复用展平结果，每次 flash 都把部件路径重新写进内容流），每个 Off run
//!   另计 4 点（局部蒙版的矩形）+ [`RENDER_PDF_FIGURE_COST`]。超过 [`RENDER_PDF_VECTOR_POINTS_MAX`]
//!   的层改为嵌入栅格（不计入矢量预算，改由 render 的栅格预算计费），krilla 内容流的内存因此有
//!   上界；由近及远计费使配额优先留给视角面的丝印 / 阻焊 / 铜层。

use std::collections::HashMap;
use std::slice;

use copperlens_geom::expand::{Exposure, GroupKey, Item, Shape, WorkMeter};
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
use super::transform::{figure_point_count, CanvasTransform, Figure, Q8Point, PT_PER_INCH};
use super::DrawLayer;

/// 一层允许的蒙版嵌套深度；超过时该层以栅格嵌入。
pub const RENDER_PDF_MAX_MASK_DEPTH: usize = 64;

/// 一份 PDF 中以矢量绘制的内容的成本上限（单位：展平路径点；每个图形另计
/// [`RENDER_PDF_FIGURE_COST`]）；超出的层以栅格嵌入。
///
/// 推导（目标：矢量内容在 krilla 中的内存 ≤ 512 MiB / 文档）：用 d015d74 的 release 二进制
/// （矢量上限按权重 1e6，以下语料都在其内、全部以矢量绘制）测 `render --out x.pdf` 的峰值 RSS，
/// 减去同一输入把 bbox 移到远处（图元已展开、不绘制）的对照，得到矢量内容的增量：
///
/// - A：200_000 条 C0.1 短走线（每条 2 点）@ 300 dpi：127_520 − 86_090 = 41_430 KB；
/// - B：20_000 个 C10 圆（每个 grid_order(5_000_000, 2645).n = 128 点）@ 2400 dpi：
///   116_230 − 9_100 = 107_130 KB；
/// - 核对：C = 200_000 个 C0.1 圆（8 点）@ 300 dpi 为 84_630 KB（按下式预测 92_600 KB），
///   B2 = 40_000 个 C10 圆为 216_000 KB（B 的 2.02 倍，线性）。
///
/// 由 A、B 解 200_000 · (2 · B_p + B_f) 与 20_000 · (128 · B_p + B_f)：bytes_per_point
/// B_p ≈ 41.9 B，bytes_per_figure B_f ≈ 128 B（krilla 在压缩前持有整个内容流；SEC2-004 的
/// 5.1e8 点外推约 21 GB，与 review 的外推一致）。上限 = 512 MiB / 41.9 B ≈ 1.28e7，向下取 1-2-5
/// 序列为 1e7（最坏约 420 MB）。合法规模：fixture 包与 4 层 × 350_000 条走线的铺铜包
/// （约 7e6）全部以矢量绘制。测量机器：Intel Core Ultra 9 185H（WSL2）。
pub const RENDER_PDF_VECTOR_POINTS_MAX: u64 = 10_000_000;

/// 每个矢量图形（一次 draw_path，含 fill / stroke 状态与路径头）的固定成本，以路径点计：
/// round(bytes_per_figure / bytes_per_point) = round(128 / 41.9) = 3（推导见
/// [`RENDER_PDF_VECTOR_POINTS_MAX`]）。
pub const RENDER_PDF_FIGURE_COST: u64 = 3;

/// 局部蒙版白底在 On 部件包围盒外多留的边（Q8，1 pt）。
const LOCAL_MASK_MARGIN_Q8: i32 = 256;

/// 一层改为栅格嵌入的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fallback {
    /// 蒙版嵌套深度超过 [`RENDER_PDF_MAX_MASK_DEPTH`]。
    MaskDepth(usize),
    /// 该层矢量成本 cost 超过矢量预算的剩余量 remaining（[`RENDER_PDF_VECTOR_POINTS_MAX`]）。
    VectorBudget { cost: u64, remaining: u64 },
}

/// 各层是否改为栅格嵌入（与 layers 一一对应，Some 为原因）：由近及远逐层，先看蒙版嵌套深度，
/// 再向 `WorkMeter::new(budget)` 计矢量成本（只有以矢量绘制的层计费）。不绘制。
pub(crate) fn plan_fallback(
    layers: &[DrawLayer<'_>],
    tol_nm: i64,
    budget: u64,
) -> Vec<Option<Fallback>> {
    let mut meter = WorkMeter::new(budget);
    let mut fallback = vec![None; layers.len()];
    for (layer, slot) in layers.iter().zip(&mut fallback).rev() {
        if layer.items.is_empty() {
            continue;
        }
        let depth = mask_depth(&layer.items);
        if depth > RENDER_PDF_MAX_MASK_DEPTH {
            *slot = Some(Fallback::MaskDepth(depth));
            continue;
        }
        let cost = vector_cost(&layer.items, tol_nm);
        if let Err(e) = meter.charge(cost) {
            *slot = Some(Fallback::VectorBudget {
                cost,
                remaining: e.limit - e.used,
            });
        }
    }
    fallback
}

/// 一层的矢量成本（见模块文档），饱和加法。
fn vector_cost(items: &[&Item], tol_nm: i64) -> u64 {
    let figure =
        |shape: &Shape| figure_point_count(shape, tol_nm).saturating_add(RENDER_PDF_FIGURE_COST);
    items
        .iter()
        .map(|item| match &item.shape {
            Shape::Group { parts, .. } => {
                let off_runs = exposure_runs(parts)
                    .iter()
                    .filter(|(exposure, _)| *exposure == Exposure::Off)
                    .count();
                parts
                    .iter()
                    .map(|(_, shape)| figure(shape))
                    .fold(0, u64::saturating_add)
                    .saturating_add(
                        u64::try_from(off_runs)
                            .unwrap_or(u64::MAX)
                            .saturating_mul(4 + RENDER_PDF_FIGURE_COST),
                    )
            }
            shape => figure(shape),
        })
        .fold(0, u64::saturating_add)
}

/// 生成 PDF：raster 为栅格回退用的像素画布，page 为页面坐标（pt）；fallback 为 [`plan_fallback`]
/// 的结果（与 layers 一一对应），Some 的层以栅格嵌入。
pub(crate) fn compose_pdf(
    layers: &[DrawLayer<'_>],
    raster: &CanvasTransform,
    page: &CanvasTransform,
    tol_nm: i64,
    fallback: &[Option<Fallback>],
) -> Result<Vec<u8>, String> {
    let mut document = Document::new_with(SerializeSettings::default());
    document.set_metadata(Metadata::new().creator("copperlens".to_owned()));
    let (width, height) = page.extent_q8();
    let settings = PageSettings::from_wh(
        CanvasTransform::to_f32(width),
        CanvasTransform::to_f32(height),
    )
    .ok_or_else(|| format!("invalid PDF page size {width}x{height} (1/256 pt)"))?;
    {
        let mut pdf_page = document.start_page_with(settings);
        let mut surface = pdf_page.surface();
        for (layer, fallback) in layers.iter().zip(fallback) {
            if layer.items.is_empty() {
                continue;
            }
            match fallback {
                Some(_) => draw_raster(&mut surface, layer, raster, tol_nm)?,
                None => draw_vector(&mut surface, layer, page, tol_nm),
            }
        }
        surface.finish();
        pdf_page.finish();
    }
    document
        .finish()
        .map_err(|e| format!("PDF serialization failed: {e:?}"))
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use copperlens_geom::expand::ItemOrigin;
    use copperlens_geom::flatten::grid_order;
    use copperlens_model::attrs::AttrSetId;
    use copperlens_model::graphics::{ApertureTransform, DCode, SrcPos};
    use copperlens_model::nm::{Nm, Point};

    use super::*;
    use crate::load::synthetic_kind;
    use crate::render::palette::{Rgb, Style};
    use crate::render::transform::flatten_tolerance_nm;

    const MM: i64 = 1_000_000;
    const STYLE: Style = Style {
        rgb: Rgb(241, 145, 86),
        alpha: 220,
    };

    fn item(polarity: Polarity, shape: Shape) -> Item {
        Item {
            polarity,
            origin: ItemOrigin {
                object: 0,
                instance: 0,
                pos: SrcPos {
                    byte_start: 0,
                    byte_end: 0,
                    line: 1,
                    col: 1,
                },
                aperture: None,
                kind: synthetic_kind(&shape),
                attrs: AttrSetId::EMPTY,
                block: None,
            },
            shape,
        }
    }

    fn circle(diameter: i64) -> Shape {
        Shape::Circle {
            center: Point::default(),
            diameter: Nm(diameter),
        }
    }

    fn stroke() -> Shape {
        Shape::Stroke {
            from: Point::default(),
            to: Point {
                x: Nm(MM),
                y: Nm(MM),
            },
            width: Nm(MM / 10),
        }
    }

    fn layer<'a>(items: &[&'a Item]) -> DrawLayer<'a> {
        DrawLayer {
            items: items.to_vec(),
            style: STYLE,
        }
    }

    fn circle_points(diameter: i64, tol: i64) -> u64 {
        u64::from(grid_order((diameter + 1) / 2, tol).n)
    }

    #[test]
    fn vector_cost_counts_flattened_points() {
        let tol = flatten_tolerance_nm(2400);
        let n = circle_points(100 * MM, tol);
        assert_eq!(n, 512);
        let big = item(Polarity::Dark, circle(100 * MM));
        let line = item(Polarity::Dark, stroke());
        assert_eq!(vector_cost(&[&big], tol), n + RENDER_PDF_FIGURE_COST);
        assert_eq!(vector_cost(&[&line], tol), 2 + RENDER_PDF_FIGURE_COST);

        // 带孔光圈：On 圆 + Off 圆，每次 flash 计全部部件 + 一个 Off run 的局部蒙版矩形
        let parts: Arc<[(Exposure, Shape)]> = Arc::from(vec![
            (Exposure::On, circle(10 * MM)),
            (Exposure::Off, circle(5 * MM)),
        ]);
        let group = |x: i64| {
            item(
                Polarity::Dark,
                Shape::Group {
                    key: GroupKey {
                        aperture: DCode(10),
                        transform: ApertureTransform::IDENTITY,
                    },
                    at: Point { x: Nm(x), y: Nm(0) },
                    parts: parts.clone(),
                },
            )
        };
        let (a, b) = (group(0), group(20 * MM));
        let per_flash = circle_points(10 * MM, tol)
            + circle_points(5 * MM, tol)
            + 2 * RENDER_PDF_FIGURE_COST
            + (4 + RENDER_PDF_FIGURE_COST);
        assert_eq!(vector_cost(&[&a], tol), per_flash);
        assert_eq!(
            vector_cost(&[&a, &b, &big], tol),
            2 * per_flash + n + RENDER_PDF_FIGURE_COST
        );
    }

    #[test]
    fn plan_fallback_charges_near_layers_first() {
        let tol = flatten_tolerance_nm(2400);
        let big = item(Polarity::Dark, circle(100 * MM));
        let cost = vector_cost(&[&big], tol);
        // 绘制顺序由远及近：far 在前、near 在后；预算只够一层
        let layers = [layer(&[&big]), layer(&[&big])];
        let fallback = plan_fallback(&layers, tol, cost + 1);
        assert_eq!(fallback[1], None);
        assert_eq!(
            fallback[0],
            Some(Fallback::VectorBudget { cost, remaining: 1 })
        );
        // 预算足够时都以矢量绘制
        assert_eq!(plan_fallback(&layers, tol, 2 * cost), vec![None, None]);
    }

    #[test]
    fn plan_fallback_over_budget_layer_falls_back() {
        let tol = flatten_tolerance_nm(72);
        let big = item(Polarity::Dark, circle(10_000 * MM));
        let cost = vector_cost(&[&big], tol);
        assert_eq!(cost, 1024 + RENDER_PDF_FIGURE_COST);
        // 蒙版嵌套过深的层不计矢量费用：Dark / Clear 交替 RENDER_PDF_MAX_MASK_DEPTH + 1 次
        let dark = item(Polarity::Dark, stroke());
        let clear = item(Polarity::Clear, stroke());
        let mut deep: Vec<&Item> = Vec::new();
        for _ in 0..=RENDER_PDF_MAX_MASK_DEPTH {
            deep.push(&dark);
            deep.push(&clear);
        }
        let layers = [
            layer(&[&big]),
            layer(&deep),
            layer(&[]),
            layer(&[&big, &big]),
        ];
        let fallback = plan_fallback(&layers, tol, cost);
        assert_eq!(
            fallback,
            vec![
                None,
                Some(Fallback::MaskDepth(RENDER_PDF_MAX_MASK_DEPTH + 1)),
                None,
                Some(Fallback::VectorBudget {
                    cost: 2 * cost,
                    remaining: cost
                }),
            ]
        );
    }
}
