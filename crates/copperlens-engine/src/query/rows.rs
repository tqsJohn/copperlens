//! 行的生成：Gerber 展开图元与 Excellon 钻孔 / 槽孔，按层序与层内顺序过滤、计数，只物化当前页。

use std::collections::BTreeMap;

use copperlens_geom::expand::{Item, Shape, WorkMeter};
use copperlens_model::board::{BoardLayer, BoardModel, LayerContent};
use copperlens_model::diag::{DiagId, Diagnostic};
use copperlens_model::drill::DrillDoc;
use copperlens_model::graphics::{BBox, GerberDoc, GraphicsStream, Polarity};
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use serde::Serialize;

use super::{Filter, SkippedLayer, X2Unavailable};
use crate::inspect::pii::Redactor;
use crate::load::{expand_one, gap_ids, hole_bbox, slot_bbox, tool_label, BBoxJson};
use crate::x2::{
    aper_function, component_refs, drill_attrs, effective_attrs, has_object_x2, net_values,
    pad_key, redacted, xnc_aper_function, xnc_plating, AttrMap, EffectiveAttrs,
};

/// 一行（字段顺序即 JSON 顺序）。Gerber 行的 tool / diameter_nm / at 为 null，钻孔行的 polarity /
/// aperture 为 null；at 只在 hole 行给出孔心，slot 行为 null；钻孔行的 object 是在 hits（或
/// slots）中的下标，instance 为 0。kind 为 Gerber 对象种类（flash / draw / arc / region）或
/// hole / slot；attrs / inner_attrs 为脱敏后的有效属性（见 [`crate::x2`]），钻孔行 attrs 为 tool
/// 定义时的 XNC TA 原值（脱敏后）。
#[derive(Debug, Serialize)]
pub(super) struct QueryRow {
    layer: String,
    kind: &'static str,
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
    attrs: AttrMap,
    inner_attrs: Option<AttrMap>,
}

/// 一个 Gerber 层的行来源：层、文档（属性表）与已知的图形流（aperture 字典）。
struct GerberLayer<'a> {
    layer: &'a BoardLayer,
    doc: &'a GerberDoc,
    stream: &'a GraphicsStream,
}

/// 过滤后的一页。
#[derive(Debug, Default)]
pub(super) struct Page {
    pub total: u64,
    pub rows: Vec<QueryRow>,
    pub skipped: Vec<SkippedLayer>,
    /// net / component / pin 过滤下没有任何对象级 X2 的 Gerber 层。
    pub x2_absent: Vec<String>,
    /// net / component / pin 过滤下的 Excellon 层。
    pub x2_unavailable: Vec<X2Unavailable>,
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
/// meter），展开诊断并入 diagnostics，本层出行后图元即释放，峰值只有一层。物化的行属性值有脱敏时，
/// 每层追加一条 layer_pii_redacted。net / component / pin 过滤下记录 x2_absent / x2_unavailable。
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
            LayerContent::Gerber(doc) => {
                let items = expanded.as_ref().map(|e| &e.items);
                match (items, doc.geometry.known()) {
                    (Some(ResultValue::Known(items)), Some(stream)) => {
                        let source = GerberLayer { layer, doc, stream };
                        let mut redactor = Redactor::default();
                        let mut object_x2 = false;
                        for item in items {
                            // 任一 X2 过滤非空时按原始值判定，同时记录本层是否带对象级 X2
                            let effective = filter
                                .filters_x2()
                                .then(|| effective_attrs(&doc.attrs, stream, &item.origin));
                            if let Some(e) = &effective {
                                object_x2 = object_x2
                                    || has_object_x2(&e.attrs)
                                    || e.inner_attrs.as_ref().is_some_and(has_object_x2);
                            }
                            gerber_row(
                                &mut page,
                                window,
                                filter,
                                &source,
                                item,
                                effective,
                                &mut redactor,
                            );
                        }
                        if filter.needs_object_x2() && !object_x2 {
                            page.x2_absent.push(layer.path.clone());
                        }
                        diagnostics.extend(redactor.diagnostic(&layer.path));
                    }
                    (Some(ResultValue::Blocked(ids)), _) => page.skip(layer, ids.clone()),
                    _ => page.skip(layer, blocked_ids(&doc.geometry)),
                }
            }
            // aperture 只匹配 Gerber 行
            LayerContent::Drill(_) if !filter.aperture.is_empty() => {}
            LayerContent::Drill(doc) => {
                if filter.needs_object_x2() {
                    page.x2_unavailable.push(X2Unavailable {
                        path: layer.path.clone(),
                        reason: "excellon_no_object_attributes",
                    });
                }
                match (&doc.hits, &doc.slots) {
                    (ResultValue::Known(_), ResultValue::Known(_)) => {
                        let mut redactor = Redactor::default();
                        drill_rows(&mut page, window, filter, layer, doc, &mut redactor);
                        diagnostics.extend(redactor.diagnostic(&layer.path));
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
                }
            }
            LayerContent::Unparsed => page.skip(layer, Vec::new()),
        }
    }
    page
}

/// 过滤条件可能选中钻孔行时，把可能漏读钻孔的文件列入 skipped。
pub(super) fn list_unread_drills(
    page: &mut Page,
    board: &BoardModel,
    diagnostics: &[Diagnostic],
    filter: &Filter,
) {
    let no_drill_rows = !filter.aperture.is_empty()
        || filter.needs_object_x2()
        || !(filter.role.is_empty() || filter.role.contains(&LayerRole::Drill));
    if no_drill_rows {
        return;
    }
    for path in board.unread_drills() {
        let selected = filter.layer.is_empty() || filter.layer.contains(path);
        if selected && page.skipped.iter().all(|s| s.path != path) {
            page.skipped.push(SkippedLayer {
                path: path.to_owned(),
                blocked_by: gap_ids(diagnostics, path),
            });
        }
    }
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

/// X2 过滤（原始值；条件内 OR、条件间 AND；空条件不过滤）。钻孔行没有对象属性，net / component /
/// pin 恒不命中；aper_function 对钻孔行比较 XNC 功能字段或镀铜字段，对 Gerber 行比较字段 0。
fn x2_selected(filter: &Filter, attrs: &AttrMap, drill: bool) -> bool {
    let net = filter.net.is_empty()
        || (!drill && net_values(attrs).iter().any(|n| filter.net.contains(n)));
    let component = filter.component.is_empty()
        || (!drill
            && component_refs(attrs)
                .into_iter()
                .any(|r| filter.component.contains(r)));
    let pin = filter.pin.is_empty()
        || (!drill
            && pad_key(attrs).is_some_and(|(r, p)| {
                filter.pin.contains(r) || filter.pin.contains(&format!("{r}:{p}"))
            }));
    let function = filter.aper_function.is_empty()
        || if drill {
            [xnc_aper_function(attrs), xnc_plating(attrs)]
                .into_iter()
                .flatten()
                .any(|f| filter.aper_function.contains(f))
        } else {
            aper_function(attrs).is_some_and(|f| filter.aper_function.contains(f))
        };
    net && component && pin && function
}

/// effective 为任一 X2 过滤非空时已算好的原始有效属性；否则为 None，只在物化时计算。
fn gerber_row(
    page: &mut Page,
    window: (u64, u64),
    filter: &Filter,
    source: &GerberLayer,
    item: &Item,
    effective: Option<EffectiveAttrs>,
    redactor: &mut Redactor,
) {
    let layer = source.layer;
    let origin = &item.origin;
    if !filter.aperture.is_empty()
        && !origin
            .aperture
            .is_some_and(|code| filter.aperture.contains(&code.0))
    {
        return;
    }
    if effective
        .as_ref()
        .is_some_and(|e| !x2_selected(filter, &e.attrs, false))
    {
        return;
    }
    let bbox = item.bbox();
    if !in_bbox(filter, bbox) {
        return;
    }
    page.push(window, || {
        let span = origin.pos.to_span(&layer.path);
        let effective =
            effective.unwrap_or_else(|| effective_attrs(&source.doc.attrs, source.stream, origin));
        QueryRow {
            layer: layer.path.clone(),
            kind: origin.kind.as_str(),
            shape: shape_name(&item.shape),
            polarity: Some(item.polarity),
            aperture: origin.aperture.map(|code| format!("D{}", code.0)),
            tool: None,
            diameter_nm: None,
            at: None,
            bbox_nm: bbox.into(),
            object: u64::from(origin.object),
            instance: origin.instance,
            attrs: redacted(&effective.attrs, redactor, &span),
            inner_attrs: effective
                .inner_attrs
                .map(|inner| redacted(&inner, redactor, &span)),
            span,
        }
    });
}

/// 钻孔行：先 hits 后 slots，均按文件顺序。调用方已确认 hits 与 slots 为 Known。行属性为 tool 定义时
/// 的 XNC TA 原值（未定义的 tool 为空），按原始值过滤、脱敏后输出。
fn drill_rows(
    page: &mut Page,
    window: (u64, u64),
    filter: &Filter,
    layer: &BoardLayer,
    doc: &DrillDoc,
    redactor: &mut Redactor,
) {
    let (Some(hits), Some(slots)) = (doc.hits.known(), doc.slots.known()) else {
        return;
    };
    let diameter = |tool: u32| {
        doc.tools
            .get(&tool)
            .and_then(|t| t.diameter.known().copied())
    };
    let tool_attrs: BTreeMap<u32, AttrMap> = doc
        .tools
        .iter()
        .map(|(&number, tool)| (number, drill_attrs(Some(tool))))
        .collect();
    let empty = AttrMap::new();
    let attrs_of = |tool: u32| tool_attrs.get(&tool).unwrap_or(&empty);
    let selected = |tool: u32| {
        (filter.tool.is_empty() || filter.tool.contains(&tool))
            && (!filter.filters_x2() || x2_selected(filter, attrs_of(tool), true))
    };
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
        page.push(window, || {
            let span = pos.to_span(&layer.path);
            QueryRow {
                layer: layer.path.clone(),
                kind: shape,
                shape,
                polarity: None,
                aperture: None,
                tool: Some(tool_label(tool)),
                diameter_nm: diameter(tool),
                at,
                bbox_nm: bbox.into(),
                object: index as u64,
                instance: 0,
                attrs: redacted(attrs_of(tool), redactor, &span),
                inner_attrs: None,
                span,
            }
        });
    }
}

/// 行的 shape 名（circle / stroke / arc_stroke / polygon / region / group），diff 的行引用复用。
pub fn shape_name(shape: &Shape) -> &'static str {
    match shape {
        Shape::Circle { .. } => "circle",
        Shape::Stroke { .. } => "stroke",
        Shape::ArcStroke { .. } => "arc_stroke",
        Shape::Polygon { .. } => "polygon",
        Shape::Region { .. } => "region",
        Shape::Group { .. } => "group",
    }
}
