//! min_width：圆光圈 D01 直线 / 圆弧 draw 的光圈直径最小值。所有者：TASK-016
//!
//! 只统计 Dark 极性、圆光圈画的直线与圆弧（展开后的 Stroke / ArcStroke，来源对象是 draw），
//! width = 光圈直径（整数 nm），区间 [d, d]、proven、method = "aperture_size"，location = draw 起点，
//! evidence = 对象 span；没有可计入的 draw 时为 NotApplicable(no_round_draws)。width = 0 的 draw 不计入（无面积，与 geom_zero_width_stroke 一致）；flash、
//! region 不计入；矩形等非圆光圈的 draw 计入 excluded 并输出 measure_width_excluded_draws（info）；
//! 层内有 Clear 极性对象时输出 measure_width_clear_polarity（warning：清除部分可能使实际线宽更小）。

use std::collections::HashSet;

use copperlens_geom::expand::{Item, Shape};
use copperlens_model::diag::{Diagnostic, MeasureCode};
use copperlens_model::graphics::{GraphicsObject, GraphicsStream, ObjectKind, Polarity, SrcPos};
use copperlens_model::interval::{BoundKind, Interval};
use copperlens_model::nm::{Nm, Point};

use copperlens_model::aperture::ApertureDef;

use super::{Length, MeasureValue, NotApplicable};

/// 一层的线宽结果与被排除的非圆光圈 draw 数。
pub struct WidthOutcome {
    pub min_width: MeasureValue<Length>,
    pub excluded_draws: u64,
}

/// 一层的 min_width；层级诊断追加到 diags。
pub fn min_width(
    layer_path: &str,
    stream: &GraphicsStream,
    items: &[Item],
    diags: &mut Vec<Diagnostic>,
) -> WidthOutcome {
    let draws = draw_positions(stream);
    let mut best: Option<(i64, usize)> = None;
    let mut excluded = 0u64;
    let mut first_excluded: Option<SrcPos> = None;
    for (i, item) in items.iter().enumerate() {
        if item.polarity != Polarity::Dark || !draws.contains(&item.origin.pos) {
            continue;
        }
        match item.shape {
            Shape::Stroke { width, .. } | Shape::ArcStroke { width, .. } => {
                if width.0 > 0 && best.is_none_or(|(w, _)| width.0 < w) {
                    best = Some((width.0, i));
                }
            }
            _ => {
                excluded += 1;
                first_excluded.get_or_insert(item.origin.pos);
            }
        }
    }
    if let Some(pos) = first_excluded {
        diags.push(
            Diagnostic::new(
                MeasureCode::WidthExcludedDraws,
                format!(
                    "{excluded} draw(s) with a non-circular aperture are not counted in min_width (their width depends on the direction)"
                ),
            )
            .with_span(pos.to_span(layer_path)),
        );
    }
    if let Some(clear) = items.iter().find(|i| i.polarity == Polarity::Clear) {
        diags.push(
            Diagnostic::new(
                MeasureCode::WidthClearPolarity,
                "the layer has clear-polarity objects: min_width is the aperture size of dark draws and does not account for copper removed by clear objects",
            )
            .with_span(clear.origin.pos.to_span(layer_path)),
        );
    }
    let min_width = match best {
        None => MeasureValue::NotApplicable(NotApplicable::NoRoundDraws),
        Some((w, i)) => {
            let item = &items[i];
            let start = match &item.shape {
                Shape::Stroke { from, .. } => *from,
                Shape::ArcStroke { arc, .. } => arc.start,
                _ => Point::default(),
            };
            // 宽度 ≥ 0，区间 [w, w] 总是有效；None 分支不可达，不另出诊断
            match Interval::new(Nm(w), Nm(w), Nm(w), BoundKind::Proven) {
                Some(interval) => MeasureValue::Known(Length::new(
                    interval,
                    0,
                    "aperture_size",
                    start,
                    vec![item.origin.pos.to_span(layer_path)],
                )),
                None => MeasureValue::Blocked,
            }
        }
    };
    WidthOutcome {
        min_width,
        excluded_draws: excluded,
    }
}

/// 全部 D01 直线 / 圆弧对象（含 SR 与块 aperture 内的对象）的源位置。
pub(super) fn draw_positions(stream: &GraphicsStream) -> HashSet<SrcPos> {
    let mut out = HashSet::new();
    collect(&stream.objects, &mut out);
    for entry in stream.apertures.values() {
        if let ApertureDef::Block { objects } = &entry.def {
            collect(objects, &mut out);
        }
    }
    out
}

fn collect(objects: &[GraphicsObject], out: &mut HashSet<SrcPos>) {
    for obj in objects {
        match &obj.kind {
            ObjectKind::Line { .. } | ObjectKind::ArcDraw { .. } => {
                out.insert(obj.pos);
            }
            ObjectKind::StepRepeat(sr) => collect(&sr.objects, out),
            ObjectKind::Flash { .. } | ObjectKind::Region { .. } => {}
        }
    }
}
