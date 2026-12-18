//! tiny-skia 覆盖掩膜（PNG 与 PDF 栅格回退共用）。所有者：TASK-015
//!
//! 每层一张画布大小的 Pixmap，被覆盖的像素为不透明白色、其余全透明。所有绘制都不抗锯齿，掩膜只有
//! 0 / 255 两种 alpha，像素结果只取决于 Q8 整数坐标：
//!
//! - Dark 图元用 BlendMode::SourceOver，Clear 图元用 BlendMode::Clear，按展开顺序（G11）；
//! - Group（宏 / 带孔光圈）先在临时 Pixmap 上画 On 部件（SourceOver）与 Off 部件（Clear），再以
//!   SourceOver（Dark flash）或 DestinationOut（Clear flash）按整数像素偏移合到层掩膜：Off 部件只在
//!   光圈内开洞，不清除下层（G9）。部件图形与 flash 位置无关（相对 at 的局部 Q8 坐标），每层按
//!   GroupKey 只展平一次（与 PDF 的 GroupCache 相同），每次 flash 只平移，像素与逐次展平逐位相同；
//! - Stroke / ArcStroke 用 stroke_path（LineCap::Round、LineJoin::Round），其余用
//!   fill_path（FillRule::Winding）。
//!
//! 栅格工作量估计（[`raster_cost`]，单位：像素；render 在栅格化之前按层计入
//! `RENDER_RASTER_PX_MAX`）：
//!
//! - Circle / Polygon / Region：裁剪到画布的像素窗口（[`CanvasTransform::pixel_window`]，与 Group
//!   的临时 Pixmap 同一窗口）面积，None 为 0；
//! - Stroke / ArcStroke：min(窗口面积, (L + w + 2) · (w + 2) + STROKE_ROW_COST · 窗口高度)，
//!   w = 线宽像素数，L = 中心线长度的像素上界（Stroke 为 |dx| + |dy|，ArcStroke 为中心线包围盒
//!   2 · (宽 + 高)）；按窗口面积计会把长对角走线高估几个数量级，按覆盖计又低估了 tiny-skia 描边
//!   逐行扫描的开销（见 [`STROKE_ROW_COST`]）；
//! - Group：窗口面积（临时 Pixmap 的分配与合成）+ 每个部件按自身尺寸的估计（部件墨迹包围盒的
//!   像素宽高各加 3 后的乘积，描边部件同上式、以尺寸代替窗口）；部件估计与平移无关，每个 GroupKey
//!   只算一次，但每次 flash 都计费（每次 flash 都要把全部部件填进窗口）。
//!
//! 全部用 u64 饱和运算。

use std::collections::HashMap;
use std::slice;

use copperlens_geom::expand::{Exposure, GroupKey, Item, ItemOrigin, Shape};
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::nm::Point;
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Shader, Stroke, Transform,
};

use super::transform::{CanvasTransform, Figure, Q8Point};

/// 一层内按 GroupKey 共享的部件图形（局部 Q8 坐标；画不出的部件为 None）。GroupKey 只在一个文件内
/// 有意义，每层一份。
type GroupFigures = HashMap<GroupKey, Vec<(Exposure, Option<Figure>)>>;

/// 描边每扫描一行的额外成本（像素当量）：tiny-skia 先把圆头描边转成轮廓再逐行填充，斜向细线每行
/// 只覆盖约 w 个像素，行开销占主导。
///
/// 标定（d015d74 release 二进制，@ 1200 dpi，4734 × 5207 画布）：10_000 条走线与“每条画两遍”的
/// 副本（PNG 逐字节相同）的墙钟中位数之差即这些走线的栅格耗时，按 ns_per_px = 0.234 折算为像素
/// 当量后与估计对比（实测 / 估计）：
///
/// | 语料（10_000 条）            | 实测      | 行开销 1（窗口高度） | 行开销 64 |
/// |------------------------------|-----------|----------------------|-----------|
/// | 对角 100 mm，C0.2（w = 10）  | 1031 ms   | 3.72                 | 1.06      |
/// | 对角 100 mm，C0.01（w = 1）  | 667 ms    | 8.6                  | 0.86      |
/// | 对角 100 mm，C0 发丝线       | 237 ms    | 4.3                  | 0.31      |
/// | 对角 10 mm，C0.2             | 86 ms     | 3.07                 | 0.88      |
/// | 水平 100 mm，C0.2            | 90 ms     | 0.68                 | 0.67      |
///
/// 斜向细线每行约 70–90 像素当量（C0.2 解出 69、10 mm 解出 53）；行开销取 1 时细线低估到 8.6 倍
/// （超出 0.25–4 的判据），取 64 时全部在判据内。
const STROKE_ROW_COST: u64 = 64;

/// 一个图元的栅格工作量估计（像素，见模块文档）；parts 缓存 Group 部件的估计（每层一份）。
pub(crate) fn raster_cost(
    item: &Item,
    canvas: &CanvasTransform,
    parts: &mut HashMap<GroupKey, u64>,
) -> u64 {
    let Some((x0, y0, x1, y1)) = canvas.pixel_window(item.bbox()) else {
        return 0;
    };
    let (width, height) = (u64::from(x1 - x0), u64::from(y1 - y0));
    let window = width.saturating_mul(height);
    match &item.shape {
        Shape::Circle { .. } | Shape::Polygon { .. } | Shape::Region { .. } => window,
        Shape::Stroke { .. } | Shape::ArcStroke { .. } => {
            stroke_cost(item, canvas, height).min(window)
        }
        Shape::Group {
            key, parts: shapes, ..
        } => {
            let per_flash = *parts.entry(*key).or_insert_with(|| {
                shapes
                    .iter()
                    .map(|(_, shape)| part_cost(item.origin, shape, canvas))
                    .fold(0, u64::saturating_add)
            });
            window.saturating_add(per_flash)
        }
    }
}

/// 一个 Group 部件的估计（与平移无关）：墨迹包围盒像素宽高各加 3 后的乘积；描边部件取
/// min(该乘积, 描边覆盖估计)。
fn part_cost(origin: ItemOrigin, shape: &Shape, canvas: &CanvasTransform) -> u64 {
    // 部件按局部坐标包成 Item 以复用 Item::bbox（每个 GroupKey 只做一次）
    let part = Item {
        polarity: Polarity::Dark,
        shape: shape.clone(),
        origin,
    };
    let (width, height) = bbox_px(part.bbox(), canvas);
    let (width, height) = (width.saturating_add(3), height.saturating_add(3));
    let area = width.saturating_mul(height);
    match shape {
        Shape::Stroke { .. } | Shape::ArcStroke { .. } => {
            stroke_cost(&part, canvas, height).min(area)
        }
        _ => area,
    }
}

/// 描边覆盖估计 (L + w + 2) · (w + 2) + STROKE_ROW_COST · rows（非描边为 0）。
fn stroke_cost(item: &Item, canvas: &CanvasTransform, rows: u64) -> u64 {
    let (length, width) = match &item.shape {
        Shape::Stroke { from, to, width } => {
            let dx = (i128::from(to.x.0) - i128::from(from.x.0)).abs();
            let dy = (i128::from(to.y.0) - i128::from(from.y.0)).abs();
            (canvas.len_px(dx + dy), *width)
        }
        Shape::ArcStroke { width, .. } => {
            let (w, h) = bbox_nm(item.centerline_bbox());
            (canvas.len_px(2 * (w + h)), *width)
        }
        _ => return 0,
    };
    let w = canvas.len_px(i128::from(width.0));
    length
        .saturating_add(w)
        .saturating_add(2)
        .saturating_mul(w.saturating_add(2))
        .saturating_add(STROKE_ROW_COST.saturating_mul(rows))
}

/// 包围盒的宽高（nm，i128）。
fn bbox_nm(b: BBox) -> (i128, i128) {
    (
        i128::from(b.max.x.0) - i128::from(b.min.x.0),
        i128::from(b.max.y.0) - i128::from(b.min.y.0),
    )
}

/// 包围盒的宽高（整像素，向上取整）。
fn bbox_px(b: BBox, canvas: &CanvasTransform) -> (u64, u64) {
    let (w, h) = bbox_nm(b);
    (canvas.len_px(w), canvas.len_px(h))
}

/// 画出一层的覆盖掩膜（canvas 大小）；Pixmap 无法分配时为 None。
pub(crate) fn rasterize_layer(
    items: &[&Item],
    canvas: &CanvasTransform,
    tol_nm: i64,
) -> Option<Pixmap> {
    let mut mask = Pixmap::new(canvas.width_px(), canvas.height_px())?;
    let mut groups = GroupFigures::new();
    for item in items {
        match (&item.shape, item.polarity) {
            (Shape::Group { key, at, parts }, polarity) => {
                let figures = groups.entry(*key).or_insert_with(|| {
                    // L3 保证 Group 的部件不再是 Group
                    parts
                        .iter()
                        .map(|(exposure, shape)| (*exposure, canvas.figure(shape, tol_nm, true)))
                        .collect()
                });
                draw_group(&mut mask, canvas, item, *at, figures, polarity)?;
            }
            (shape, polarity) => {
                if let Some(figure) = canvas.figure(shape, tol_nm, false) {
                    let mode = match polarity {
                        Polarity::Dark => BlendMode::SourceOver,
                        Polarity::Clear => BlendMode::Clear,
                    };
                    draw_figure(&mut mask, &figure, mode);
                }
            }
        }
    }
    Some(mask)
}

/// Group：在覆盖其包围盒的临时 Pixmap 上按部件顺序画 On / Off（figures 为缓存的局部部件图形），
/// 再合到层掩膜。
fn draw_group(
    mask: &mut Pixmap,
    canvas: &CanvasTransform,
    item: &Item,
    at: Point,
    figures: &[(Exposure, Option<Figure>)],
    polarity: Polarity,
) -> Option<()> {
    let Some((x0, y0, x1, y1)) = canvas.pixel_window(item.bbox()) else {
        return Some(());
    };
    let mut local = Pixmap::new(x1 - x0, y1 - y0)?;
    // 部件坐标 = at 的画布坐标 + 局部坐标 − 窗口原点（都是 Q8 整数）
    let (ax, ay) = canvas.px_q8(at);
    let (ox, oy) = (q8_of_px(x0), q8_of_px(y0));
    for (exposure, figure) in figures {
        let Some(figure) = figure else {
            continue;
        };
        let mode = match exposure {
            Exposure::On => BlendMode::SourceOver,
            Exposure::Off => BlendMode::Clear,
        };
        let placed = figure.translated(ax.saturating_sub(ox), ay.saturating_sub(oy));
        draw_figure(&mut local, &placed, mode);
    }
    let blend_mode = match polarity {
        Polarity::Dark => BlendMode::SourceOver,
        Polarity::Clear => BlendMode::DestinationOut,
    };
    mask.draw_pixmap(
        i32::try_from(x0).ok()?,
        i32::try_from(y0).ok()?,
        local.as_ref(),
        &PixmapPaint {
            blend_mode,
            ..PixmapPaint::default()
        },
        Transform::identity(),
        None,
    );
    Some(())
}

/// 整数像素 → Q8（画布不超过 RENDER_MAX_DIM_PX，不会溢出；溢出时饱和）。
fn q8_of_px(px: u32) -> i32 {
    i32::try_from(i64::from(px) * 256).unwrap_or(i32::MAX)
}

/// 用不透明白色、不抗锯齿地画一个图形。
fn draw_figure(pixmap: &mut Pixmap, figure: &Figure, blend_mode: BlendMode) {
    let paint = Paint {
        shader: Shader::SolidColor(Color::WHITE),
        blend_mode,
        anti_alias: false,
        ..Paint::default()
    };
    match figure {
        Figure::Fill(contours) => {
            if let Some(path) = build_path(contours, true) {
                pixmap.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        Figure::Stroke { points, width_q8 } => {
            if let Some(path) = build_path(slice::from_ref(points), false) {
                let stroke = Stroke {
                    width: CanvasTransform::to_f32(*width_q8),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        }
    }
}

/// Q8 折线 / 轮廓 → tiny-skia 路径；close 为 true 时每条轮廓闭合。没有可画的段时为 None。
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
