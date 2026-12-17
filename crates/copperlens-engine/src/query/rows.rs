//! 行的生成：Gerber 展开图元与 Excellon 钻孔 / 槽孔，按层序与层内顺序过滤、计数，只物化当前页。

use copperlens_geom::expand::{Item, Shape, WorkMeter};
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::diag::{DiagId, Diagnostic};
use copperlens_model::drill::DrillDoc;
use copperlens_model::graphics::{BBox, Polarity};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use serde::Serialize;

use super::{Filter, SkippedLayer};
use crate::load::{expand_one, hole_bbox, slot_bbox, tool_label, BBoxJson};

/// 一行（字段顺序即 JSON 顺序）。Gerber 行的 tool / diameter_nm / at 为 null，钻孔行的 polarity /
/// aperture 为 null；at 只在 hole 行给出孔心，slot 行为 null；钻孔行的 object 是在 hits（或
/// slots）中的下标，instance 为 0。
#[derive(Debug, Serialize)]
pub(super) struct QueryRow {
    layer: String,
    shape: &'static str,
    polarity: Option<Polarity>,
    aperture: Option<String>,
    tool: Option<String>,
    diameter_nm: Option<Nm>,
    at: Option<Point>,
    bbox_nm: BBoxJson,
    object: u64,
    instance: u32,
    span: Span,
}

/// 过滤后的一页。
#[derive(Debug, Default)]
pub(super) struct Page {
    pub total: u64,
    pub rows: Vec<QueryRow>,
    pub skipped: Vec<SkippedLayer>,
}

impl Page {
    /// 计入一行；落在 [offset, offset + limit) 内时才物化。
    fn push(&mut self, window: (u64, u64), make: impl FnOnce() -> QueryRow) {
        let (offset, limit) = window;
        if self.total >= offset && self.total - offset < limit {
            self.rows.push(make());
        }
        self.total += 1;
    }

    fn skip(&mut self, layer: &BoardLayer, blocked_by: Vec<DiagId>) {
        self.skipped.push(SkippedLayer {
            path: layer.path.clone(),
            blocked_by,
        });
    }
}

/// 按层序遍历全部行。每个 Gerber 层（无论是否被过滤选中）在遍历到时用 [`expand_one`] 展开（权重计入
/// meter），展开诊断并入 diagnostics，本层出行后图元即释放，峰值只有一层。
pub(super) fn collect_rows(
    board: &BoardModel,
    meter: &mut WorkMeter,
    diagnostics: &mut Vec<Diagnostic>,
    filter: &Filter,
    offset: u64,
    limit: u64,
) -> Page {
    let order: Vec<usize> = match &board.stack_order {
        ResultValue::Known(order) => order.clone(),
        ResultValue::Blocked(_) => (0..board.layers.len()).collect(),
    };
    let window = (offset, limit);
    let mut page = Page::default();
    for i in order {
        let layer = &board.layers[i];
        let mut expanded = expand_one(layer, meter);
        if let Some(e) = &mut expanded {
            diagnostics.append(&mut e.diagnostics);
        }
        if !selects_layer(filter, layer) {
            continue;
        }
        match &layer.content {
            // tool 只匹配钻孔行
            LayerContent::Gerber(_) if !filter.tool.is_empty() => {}
            LayerContent::Gerber(doc) => match expanded.as_ref().map(|e| &e.items) {
                Some(ResultValue::Known(items)) => {
                    for item in items {
                        gerber_row(&mut page, window, filter, layer, item);
                    }
                }
                Some(ResultValue::Blocked(ids)) => page.skip(layer, ids.clone()),
                None => page.skip(layer, blocked_ids(&doc.geometry)),
            },
            // aperture 只匹配 Gerber 行
            LayerContent::Drill(_) if !filter.aperture.is_empty() => {}
            LayerContent::Drill(doc) => match (&doc.hits, &doc.slots) {
                (ResultValue::Known(_), ResultValue::Known(_)) => {
                    drill_rows(&mut page, window, filter, layer, doc);
                }
                (hits, slots) => {
                    let mut ids = blocked_ids(hits);
                    for id in blocked_ids(slots) {
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                    page.skip(layer, ids);
                }
            },
            LayerContent::Unparsed => page.skip(layer, Vec::new()),
        }
    }
    page
}

fn selects_layer(filter: &Filter, layer: &BoardLayer) -> bool {
    (filter.layer.is_empty() || filter.layer.contains(&layer.path))
        && (filter.role.is_empty()
            || layer
                .identity
                .role
                .known()
                .is_some_and(|role| filter.role.contains(role)))
}

fn blocked_ids<T>(value: &ResultValue<T>) -> Vec<DiagId> {
    match value {
        ResultValue::Known(_) => Vec::new(),
        ResultValue::Blocked(ids) => ids.clone(),
    }
}

fn in_bbox(filter: &Filter, bbox: BBox) -> bool {
    filter.bbox.is_none_or(|area| area.intersects(bbox))
}

fn gerber_row(
    page: &mut Page,
    window: (u64, u64),
    filter: &Filter,
    layer: &BoardLayer,
    item: &Item,
) {
    let origin = &item.origin;
    if !filter.aperture.is_empty()
        && !origin
            .aperture
            .is_some_and(|code| filter.aperture.contains(&code.0))
    {
        return;
    }
    let bbox = item.bbox();
    if !in_bbox(filter, bbox) {
        return;
    }
    page.push(window, || QueryRow {
        layer: layer.path.clone(),
        shape: shape_name(&item.shape),
        polarity: Some(item.polarity),
        aperture: origin.aperture.map(|code| format!("D{}", code.0)),
        tool: None,
        diameter_nm: None,
        at: None,
        bbox_nm: bbox.into(),
        object: u64::from(origin.object),
        instance: origin.instance,
        span: origin.pos.to_span(&layer.path),
    });
}

/// 钻孔行：先 hits 后 slots，均按文件顺序。调用方已确认 hits 与 slots 为 Known。
fn drill_rows(
    page: &mut Page,
    window: (u64, u64),
    filter: &Filter,
    layer: &BoardLayer,
    doc: &DrillDoc,
) {
    let (Some(hits), Some(slots)) = (doc.hits.known(), doc.slots.known()) else {
        return;
    };
    let diameter = |tool: u32| {
        doc.tools
            .get(&tool)
            .and_then(|t| t.diameter.known().copied())
    };
    let selected = |tool: u32| filter.tool.is_empty() || filter.tool.contains(&tool);
    let hit_rows = hits.iter().map(|h| {
        (
            "hole",
            h.tool,
            Some(h.at),
            hole_bbox(h.at, diameter(h.tool), h.pos),
            h.pos,
        )
    });
    let slot_rows = slots.iter().map(|s| {
        (
            "slot",
            s.tool,
            None,
            slot_bbox(&s.path, diameter(s.tool), s.pos),
            s.pos,
        )
    });
    let indexed = hit_rows.enumerate().chain(slot_rows.enumerate());
    for (index, (shape, tool, at, bbox, pos)) in indexed {
        if !selected(tool) || !in_bbox(filter, bbox) {
            continue;
        }
        page.push(window, || QueryRow {
            layer: layer.path.clone(),
            shape,
            polarity: None,
            aperture: None,
            tool: Some(tool_label(tool)),
            diameter_nm: diameter(tool),
            at,
            bbox_nm: bbox.into(),
            object: index as u64,
            instance: 0,
            span: pos.to_span(&layer.path),
        });
    }
}

fn shape_name(shape: &Shape) -> &'static str {
    match shape {
        Shape::Circle { .. } => "circle",
        Shape::Stroke { .. } => "stroke",
        Shape::ArcStroke { .. } => "arc_stroke",
        Shape::Polygon { .. } => "polygon",
        Shape::Region { .. } => "region",
        Shape::Group { .. } => "group",
    }
}
