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

use std::collections::HashMap;
use std::slice;

use copperlens_geom::expand::{Exposure, GroupKey, Item, Shape};
use copperlens_model::graphics::Polarity;
use copperlens_model::nm::Point;
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Shader, Stroke, Transform,
};

use super::transform::{CanvasTransform, Figure, Q8Point};

/// 一层内按 GroupKey 共享的部件图形（局部 Q8 坐标；画不出的部件为 None）。GroupKey 只在一个文件内
/// 有意义，每层一份。
type GroupFigures = HashMap<GroupKey, Vec<(Exposure, Option<Figure>)>>;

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
