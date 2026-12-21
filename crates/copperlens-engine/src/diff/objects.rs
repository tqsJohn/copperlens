//! 对象表：把层的图元整理为可匹配的对象（几何键、X2 键与属性）。所有者：TASK-009
//!
//! 匹配单位是 L3 展开图元，与 query 行同一投影（UD-03 / F-11）：SR 副本与块内部件逐个成为对象，
//! 行引用 [`ObjRef`] 与 query 行的 (layer, shape, object, instance, span) 相同（path 带侧前缀）。
//! 属性一律取自 [`crate::x2::effective_attrs`]（FD-01），不按 `ItemOrigin.object` 回查顶层对象。
//!
//! - [`GeoKey`]：几何键（规范化见字段文档）；不含 D 码、属性集 id 与文件 path（UD-04）。transform
//!   直接取 geom 规范化后的 `GroupKey.transform`（DD-23），`%LS1.0` 与恒等相等；
//! - [`X2Key`]：只给 flash：.P 的 (refdes, pin) 或 ComponentMain 的 .C；.N、.P 第三字段起、
//!   .AperFunction 不进键；
//! - [`attribute_changes`]：按属性名比较两侧有效属性（UD-09 B，解码失败按 DD-01 置 uncertain）。

use std::collections::BTreeSet;

use copperlens_geom::expand::{Exposure, Item, ItemKind, Shape};
use copperlens_model::board::BoardLayer;
use copperlens_model::graphics::{
    ApertureTransform, Arc, ArcDir, Contour, DCode, GerberDoc, GraphicsStream, Mirror, Polarity,
    RegionValidity, Segment,
};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::Span;

use super::matcher::Tier;
use super::side::Side;
use crate::query::shape_name;
use crate::x2::{aper_function, effective_attrs, has_object_x2, pad_key, AttrMap, EffectiveAttrs};

/// 对象的行引用（与 query 行同一身份；layer 与 span.path 带侧前缀）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjRef {
    pub layer: String,
    /// 与 query 行的 shape 相同（circle / stroke / arc_stroke / polygon / region / group /
    /// hole / slot）。
    pub shape: &'static str,
    pub object: u64,
    pub instance: u32,
    pub span: Span,
}

impl ObjRef {
    /// 对象序：(layer, object, instance, span.byte_start)。
    pub fn order_key(&self) -> (&str, u64, u32, u64) {
        (
            &self.layer,
            self.object,
            self.instance,
            self.span.byte_start,
        )
    }

    /// 诊断中的引用文本 `"<layer>#<object>.<instance>"`。
    pub fn label(&self) -> String {
        format!("{}#{}.{}", self.layer, self.object, self.instance)
    }
}

/// 几何键的类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GeoClass {
    Circle,
    Stroke,
    ArcStroke,
    Polygon,
    Region,
    Group,
    Hole,
    Slot,
}

/// 点的容差类别（容差阶段逐点比较的上界，见 [`point_bound`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointKind {
    /// 文件中直接给出的坐标：两侧差 ≤ match_tolerance_nm。
    Direct,
    /// 圆弧圆心（ArcStroke 的 points[2]、region 圆弧段的 center）：圆心 = 量化起点 + 量化 I/J，
    /// 单侧误差 ≤ LSB + 1 nm，两侧差 ≤ LSB_o + LSB_n + 2 ≤ 2·(⌈½LSB_o + ½LSB_n⌉ + 1)，故上界为
    /// 2·match_tolerance_nm（由 match_tolerance_nm 唯一确定，不另行回显）。
    Center,
}

/// 几何键（nm，规范形式）。
///
/// - Circle：size [d]，points [center]；
/// - Stroke：size [w]，points 两端点按 (x, y) 升序；
/// - ArcStroke：size [w]，points [start, end, center] 规范到逆时针（顺时针时交换 start / end），
///   extra 记 full_circle；
/// - Polygon：points 从字典序最小的顶点起旋转；
/// - Region：points 为各轮廓按原顺序的起点、段终点与圆弧段的圆心（圆心也随 align 平移、按容差
///   比较），extra 为有效性、每条轮廓的段数、段类型与圆弧方向 / full_circle 的规范字节；
/// - Group：points [at]，transform = Some(GroupKey.transform)，extra 为 parts 的递归规范字节
///   （不含 D 码）；
/// - Hole / Slot：由钻孔池构造（Hole 的 size 为空，Slot 的 size 为 [d]）。
///
/// size_nm：Circle [d]、Stroke / ArcStroke [w]、Slot [d]、Hole / Polygon / Region / Group 为空。
/// 除 Group 外 transform 为 None。polarity：Gerber 图元为 Some，钻孔为 None。
///
/// points 的规范化（端点排序、最小顶点旋转、顺时针圆弧交换端点）只服务于精确键（[`geo_bytes`] /
/// [`key_bytes`] / key_digest）。容差阶段按 point_kinds 与等价顺序比较（[`points_within`] /
/// [`outline_within`]），因为规范化在量化之后进行，tol 内的扰动可能改变排序结果。
///
/// point_kinds 与 points 等长，记录每个点的容差类别（圆弧圆心为 [`PointKind::Center`]，其余为
/// Direct）；它不进 [`geo_bytes`]，相等判定也不比较它（与 geo_bytes 相等等价）。
#[derive(Debug, Clone)]
pub struct GeoKey {
    pub class: GeoClass,
    pub size_nm: Vec<i64>,
    pub points: Vec<Point>,
    pub point_kinds: Vec<PointKind>,
    pub polarity: Option<Polarity>,
    pub transform: Option<ApertureTransform>,
    pub extra: Vec<u8>,
}

/// 只比较 [`encode_geo`] 编码的字段（不含 point_kinds），与 [`geo_bytes`] 相等等价。
impl PartialEq for GeoKey {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class
            && self.size_nm == other.size_nm
            && self.points == other.points
            && self.polarity == other.polarity
            && self.transform == other.transform
            && self.extra == other.extra
    }
}

impl Eq for GeoKey {}

/// 一个点的容差上界（i128，tol_nm 取 max(0)）：Direct 为 tol，Center 为 2·tol。
pub fn point_bound(kind: PointKind, tol_nm: i64) -> i128 {
    let tol = i128::from(tol_nm.max(0));
    match kind {
        PointKind::Direct => tol,
        PointKind::Center => 2 * tol,
    }
}

/// 第 i 个点的容差类别（point_kinds 缺项按 Direct，即最严的上界）。
fn kind_at(geo: &GeoKey, i: usize) -> PointKind {
    geo.point_kinds.get(i).copied().unwrap_or(PointKind::Direct)
}

/// 坐标差的绝对值（i128，不溢出）。
fn gap(a: Nm, b: Nm) -> i128 {
    (i128::from(a.0) - i128::from(b.0)).abs()
}

/// 等价顺序的个数：Stroke 两端点、Polygon 顶点的循环旋转（Stroke 两点的两种旋转即两种端点
/// 顺序；多边形已由 geom 统一为逆时针，不试反向），其余只有恒等顺序。第 k 种顺序下 old 的
/// 第 i 点对应 new 的第 (i + k) mod n 点。
fn rotations(geo: &GeoKey) -> usize {
    match geo.class {
        GeoClass::Stroke | GeoClass::Polygon => geo.points.len().max(1),
        _ => 1,
    }
}

/// 容差匹配：点数相同，且存在一种 new 的等价顺序，使每个点 i 两坐标差都 ≤
/// point_bound(old 的类别, tol)（new 已减去 align）。
pub fn points_within(old: &GeoKey, new: &GeoKey, tol_nm: i64) -> bool {
    let n = old.points.len();
    n == new.points.len()
        && (0..rotations(old)).any(|k| {
            (0..n).all(|i| {
                let (p, q) = (old.points[i], new.points[(i + k) % n]);
                let bound = point_bound(kind_at(old, i), tol_nm);
                gap(p.x, q.x) <= bound && gap(p.y, q.y) <= bound
            })
        })
}

/// 相对轮廓在容差内：extra 相同、点数相同，且存在一种 new 的等价顺序，使点列平移到各自首点
/// （old 相对 old[0]，new 相对该顺序下的首点）后每个点 i 两坐标差都 ≤ point_bound(点 i) +
/// point_bound(首点)（两点都是直接坐标时即 2·tol）。
pub fn outline_within(old: &GeoKey, new: &GeoKey, tol_nm: i64) -> bool {
    let n = old.points.len();
    let rel = |p: Point, base: Point| {
        (
            i128::from(p.x.0) - i128::from(base.x.0),
            i128::from(p.y.0) - i128::from(base.y.0),
        )
    };
    old.extra == new.extra
        && n == new.points.len()
        && (n == 0
            || (0..rotations(old)).any(|k| {
                let first = point_bound(kind_at(old, 0), tol_nm);
                (0..n).all(|i| {
                    let (px, py) = rel(old.points[i], old.points[0]);
                    let (qx, qy) = rel(new.points[(i + k) % n], new.points[k % n]);
                    let bound = point_bound(kind_at(old, i), tol_nm) + first;
                    (px - qx).abs() <= bound && (py - qy).abs() <= bound
                })
            }))
}

/// X2 键：只给 flash。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum X2Key {
    /// .P 的字段 0 与字段 1（缺字段 1 时 pin 为 ""）。
    Pad { refdes: String, pin: String },
    /// .AperFunction 为 ComponentMain 的 flash 的 .C 字段 0。
    Component { refdes: String },
}

/// 一个可匹配的对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchObject {
    pub r: ObjRef,
    /// Gerber 为 `item.origin.kind`；Excellon 孔 / 槽为 None。
    pub kind: Option<ItemKind>,
    pub geo: GeoKey,
    pub x2: Option<X2Key>,
    /// attrs 或 inner_attrs 带对象级 X2（`x2::has_object_x2`，与 query x2_absent_layers 同一口径）。
    pub has_object_x2: bool,
    /// 有效属性（原始值，未脱敏）。
    pub attrs: AttrMap,
    pub undecodable: BTreeSet<String>,
    pub inner_attrs: Option<AttrMap>,
    pub inner_undecodable: BTreeSet<String>,
    pub aperture: Option<DCode>,
    /// 钻孔孔径：Excellon 孔 / 槽为 tool 孔径（Known 时），Gerber 钻孔层的孔为圆直径、槽为线宽；
    /// 其余为 None。不进匹配键，只参与多重集消去的“完全相同”判定（review locked 3）。
    pub drill_diameter: Option<Nm>,
    /// Circle 圆心、Stroke 中点（向下取整），其余为 `Item::bbox` 的中心（向下取整）。
    pub center: Point,
}

/// 一个 Gerber 层的匹配对象，顺序 = 展开顺序。geometry 为 Blocked 时为空。
pub fn gerber_objects(
    side: Side,
    layer: &BoardLayer,
    doc: &GerberDoc,
    items: &[Item],
) -> Vec<MatchObject> {
    let Some(stream) = doc.geometry.known() else {
        return Vec::new();
    };
    let path = side.label(&layer.path);
    items
        .iter()
        .map(|item| gerber_object(&path, doc, stream, item))
        .collect()
}

fn gerber_object(path: &str, doc: &GerberDoc, stream: &GraphicsStream, item: &Item) -> MatchObject {
    let origin = &item.origin;
    let EffectiveAttrs {
        attrs,
        inner_attrs,
        undecodable,
        inner_undecodable,
    } = effective_attrs(&doc.attrs, stream, origin);
    MatchObject {
        r: ObjRef {
            layer: path.to_owned(),
            shape: shape_name(&item.shape),
            object: u64::from(origin.object),
            instance: origin.instance,
            span: origin.pos.to_span(path),
        },
        kind: Some(origin.kind),
        geo: shape_key(&item.shape, Some(item.polarity)),
        x2: x2_key(origin.kind, &attrs),
        has_object_x2: has_object_x2(&attrs) || inner_attrs.as_ref().is_some_and(has_object_x2),
        attrs,
        undecodable,
        inner_attrs,
        inner_undecodable,
        aperture: origin.aperture,
        drill_diameter: None,
        center: center(item),
    }
}

/// flash 的 X2 键：.P 优先，其次 ComponentMain 的 .C。
fn x2_key(kind: ItemKind, attrs: &AttrMap) -> Option<X2Key> {
    if kind != ItemKind::Flash {
        return None;
    }
    if let Some((refdes, pin)) = pad_key(attrs) {
        return Some(X2Key::Pad {
            refdes: refdes.to_owned(),
            pin: pin.to_owned(),
        });
    }
    if aper_function(attrs) != Some("ComponentMain") {
        return None;
    }
    let refdes = attrs.get(".C")?.first()?;
    Some(X2Key::Component {
        refdes: refdes.clone(),
    })
}

/// 形状的几何键（规范化见 [`GeoKey`]）。
fn shape_key(shape: &Shape, polarity: Option<Polarity>) -> GeoKey {
    let key = |class, size_nm, points: Vec<Point>| GeoKey {
        class,
        size_nm,
        point_kinds: vec![PointKind::Direct; points.len()],
        points,
        polarity,
        transform: None,
        extra: Vec::new(),
    };
    match shape {
        Shape::Circle { center, diameter } => {
            key(GeoClass::Circle, vec![diameter.0], vec![*center])
        }
        Shape::Stroke { from, to, width } => key(
            GeoClass::Stroke,
            vec![width.0],
            vec![*from.min(to), *from.max(to)],
        ),
        Shape::ArcStroke { arc, width } => {
            let (start, end) = match arc.dir {
                ArcDir::Ccw => (arc.start, arc.end),
                ArcDir::Cw => (arc.end, arc.start),
            };
            GeoKey {
                point_kinds: vec![PointKind::Direct, PointKind::Direct, PointKind::Center],
                extra: vec![u8::from(arc.full_circle)],
                ..key(
                    GeoClass::ArcStroke,
                    vec![width.0],
                    vec![start, end, arc.center],
                )
            }
        }
        Shape::Polygon { vertices } => {
            key(GeoClass::Polygon, Vec::new(), rotated_from_min(vertices))
        }
        Shape::Region { contours, validity } => {
            let (points, point_kinds, extra) = region_key(contours, *validity);
            GeoKey {
                point_kinds,
                extra,
                ..key(GeoClass::Region, Vec::new(), points)
            }
        }
        Shape::Group {
            key: group,
            at,
            parts,
        } => {
            let mut extra = Vec::new();
            put_len(&mut extra, parts.len());
            for (exposure, part) in parts.iter() {
                extra.push(match exposure {
                    Exposure::On => 0,
                    Exposure::Off => 1,
                });
                encode_geo(&shape_key(part, None), &mut extra);
            }
            GeoKey {
                transform: Some(group.transform),
                extra,
                ..key(GeoClass::Group, Vec::new(), vec![*at])
            }
        }
    }
}

/// 从字典序最小的顶点起旋转（最小顶点重复时取字典序最小的旋转）。
fn rotated_from_min(vertices: &[Point]) -> Vec<Point> {
    let Some(min) = vertices.iter().min() else {
        return Vec::new();
    };
    let rotation = |i: usize| -> Vec<Point> {
        vertices[i..]
            .iter()
            .chain(&vertices[..i])
            .copied()
            .collect()
    };
    (0..vertices.len())
        .filter(|&i| vertices[i] == *min)
        .map(rotation)
        .min()
        .unwrap_or_else(|| vertices.to_vec())
}

/// region 的 points（各轮廓起点、段终点、圆弧段圆心，按原顺序）、point_kinds（圆心为 Center，
/// 其余为 Direct）与 extra（有效性、每条轮廓的段数、段类型、圆弧方向与 full_circle）。
fn region_key(
    contours: &[Contour],
    validity: RegionValidity,
) -> (Vec<Point>, Vec<PointKind>, Vec<u8>) {
    let mut points = Vec::new();
    let mut kinds = Vec::new();
    let mut extra = vec![match validity {
        RegionValidity::Valid => 0,
        RegionValidity::Unclosed => 1,
        RegionValidity::Degenerate => 2,
    }];
    put_len(&mut extra, contours.len());
    for contour in contours {
        points.push(contour.start);
        kinds.push(PointKind::Direct);
        put_len(&mut extra, contour.segments.len());
        for segment in &contour.segments {
            match segment {
                Segment::Line { to } => {
                    points.push(*to);
                    kinds.push(PointKind::Direct);
                    extra.push(0);
                }
                Segment::Arc(arc) => {
                    points.extend([arc.end, arc.center]);
                    kinds.extend([PointKind::Direct, PointKind::Center]);
                    extra.extend([1, arc_dir_tag(arc), u8::from(arc.full_circle)]);
                }
            }
        }
    }
    (points, kinds, extra)
}

fn arc_dir_tag(arc: &Arc) -> u8 {
    match arc.dir {
        ArcDir::Cw => 0,
        ArcDir::Ccw => 1,
    }
}

/// Circle 圆心、Stroke 中点，其余为包围盒中心（均向下取整）。
fn center(item: &Item) -> Point {
    match &item.shape {
        Shape::Circle { center, .. } => *center,
        Shape::Stroke { from, to, .. } => midpoint(*from, *to),
        _ => {
            let bbox = item.bbox();
            midpoint(bbox.min, bbox.max)
        }
    }
}

fn midpoint(a: Point, b: Point) -> Point {
    Point {
        x: Nm(floor_mid(a.x.0, b.x.0)),
        y: Nm(floor_mid(a.y.0, b.y.0)),
    }
}

/// ⌊(a + b) / 2⌋，不溢出。
fn floor_mid(a: i64, b: i64) -> i64 {
    a.div_euclid(2) + b.div_euclid(2) + (a.rem_euclid(2) + b.rem_euclid(2)).div_euclid(2)
}

/// 键的规范字节（排序与 key_digest 用）：X2 层级且对象有 X2 键时为 `"x2"` + 键字段，否则为
/// [`geo_bytes`]。
pub fn key_bytes(tier: Tier, obj: &MatchObject) -> Vec<u8> {
    match (tier, &obj.x2) {
        (Tier::X2, Some(key)) => {
            let mut out = b"x2".to_vec();
            match key {
                X2Key::Pad { refdes, pin } => {
                    out.push(b'P');
                    put_str(&mut out, refdes);
                    put_str(&mut out, pin);
                }
                X2Key::Component { refdes } => {
                    out.push(b'C');
                    put_str(&mut out, refdes);
                }
            }
            out
        }
        _ => geo_bytes(&obj.geo),
    }
}

/// 几何键的规范字节：`"geo"` + 定长小端编码（变长部分带长度前缀）。
pub fn geo_bytes(geo: &GeoKey) -> Vec<u8> {
    let mut out = b"geo".to_vec();
    encode_geo(geo, &mut out);
    out
}

/// 几何键的编码：class；size（长度 + i64 LE）；points（长度 + x、y i64 LE）；polarity；transform
/// （0，或 1 + mirror + rotation / scale 的 (mantissa i128 LE, scale u32 LE)）；extra（长度 + 字节）。
fn encode_geo(geo: &GeoKey, out: &mut Vec<u8>) {
    out.push(geo.class as u8);
    put_len(out, geo.size_nm.len());
    for size in &geo.size_nm {
        out.extend(size.to_le_bytes());
    }
    put_len(out, geo.points.len());
    for p in &geo.points {
        out.extend(p.x.0.to_le_bytes());
        out.extend(p.y.0.to_le_bytes());
    }
    out.push(match geo.polarity {
        None => 0,
        Some(Polarity::Dark) => 1,
        Some(Polarity::Clear) => 2,
    });
    match &geo.transform {
        None => out.push(0),
        Some(t) => {
            out.push(1);
            out.push(match t.mirror {
                Mirror::None => 0,
                Mirror::X => 1,
                Mirror::Y => 2,
                Mirror::XY => 3,
            });
            for d in [t.rotation_deg, t.scale] {
                out.extend(d.mantissa.to_le_bytes());
                out.extend(d.scale.to_le_bytes());
            }
        }
    }
    put_len(out, geo.extra.len());
    out.extend(&geo.extra);
}

fn put_len(out: &mut Vec<u8>, len: usize) {
    out.extend((len as u64).to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, text: &str) {
    put_len(out, text.len());
    out.extend(text.as_bytes());
}

/// 一个属性的变化。old / new 为该侧的字段（缺失为 None）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrChange {
    pub name: String,
    pub old: Option<Vec<String>>,
    pub new: Option<Vec<String>>,
    pub uncertain: bool,
}

/// 按属性名比较两侧属性（见模块文档与 DD-01）。
pub fn attribute_changes(
    old: &AttrMap,
    old_undecodable: &BTreeSet<String>,
    new: &AttrMap,
    new_undecodable: &BTreeSet<String>,
    key: Option<&X2Key>,
) -> Vec<AttrChange> {
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    names
        .into_iter()
        .filter(|name| !(matches!(key, Some(X2Key::Component { .. })) && *name == ".C"))
        .filter_map(|name| {
            let (o, n) = (old.get(name), new.get(name));
            let co = o.map(|f| compared(name, key, f));
            let cn = n.map(|f| compared(name, key, f));
            let undecodable = old_undecodable.contains(name) || new_undecodable.contains(name);
            let uncertain = if co == cn {
                // 文本相同：只有解码失败且含 U+FFFD（原字节可能不同）时输出
                let replaced = co.iter().flatten().any(|f| f.contains('\u{FFFD}'));
                if !(undecodable && replaced) {
                    return None;
                }
                true
            } else {
                undecodable
            };
            Some(AttrChange {
                name: name.clone(),
                old: o.cloned(),
                new: n.cloned(),
                uncertain,
            })
        })
        .collect()
}

/// 参与比较的字段：Pad 键时 .P 只取字段 2 起；.N 去重排序（按集合比较）；其余为有序列表。
fn compared<'a>(name: &str, key: Option<&X2Key>, fields: &'a [String]) -> Vec<&'a str> {
    let fields = match key {
        Some(X2Key::Pad { .. }) if name == ".P" => fields.get(2..).unwrap_or(&[]),
        _ => fields,
    };
    let mut values: Vec<&str> = fields.iter().map(String::as_str).collect();
    if name == ".N" {
        values.sort_unstable();
        values.dedup();
    }
    values
}

/// 两个对象的属性面是否相同：attrs（按 key 规则）与 inner_attrs（key 为 None）的
/// [`attribute_changes`] 都为空。匹配消去与字段比较共用这一判定。
pub fn same_attributes(old: &MatchObject, new: &MatchObject, key: Option<&X2Key>) -> bool {
    let empty = AttrMap::new();
    let old_inner = old.inner_attrs.as_ref().unwrap_or(&empty);
    let new_inner = new.inner_attrs.as_ref().unwrap_or(&empty);
    attribute_changes(
        &old.attrs,
        &old.undecodable,
        &new.attrs,
        &new.undecodable,
        key,
    )
    .is_empty()
        && attribute_changes(
            old_inner,
            &old.inner_undecodable,
            new_inner,
            &new.inner_undecodable,
            None,
        )
        .is_empty()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc as Shared;

    use copperlens_geom::expand::GroupKey;
    use copperlens_model::graphics::{Arc, ArcDir, Contour, Segment, SrcPos};

    use super::*;

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn key(shape: &Shape) -> GeoKey {
        shape_key(shape, Some(Polarity::Dark))
    }

    #[test]
    fn reversed_stroke_has_the_same_key() {
        let stroke = |from, to| Shape::Stroke {
            from,
            to,
            width: Nm(100),
        };
        let a = key(&stroke(pt(5, 0), pt(0, 7)));
        assert_eq!(a, key(&stroke(pt(0, 7), pt(5, 0))));
        assert_eq!(a.points, [pt(0, 7), pt(5, 0)]);
        assert_eq!(a.size_nm, [100]);
    }

    #[test]
    fn clockwise_arc_is_normalized_to_counterclockwise() {
        let arc = |start, end, dir| Shape::ArcStroke {
            arc: Arc {
                start,
                end,
                center: pt(0, 0),
                dir,
                full_circle: false,
            },
            width: Nm(50),
        };
        let ccw = key(&arc(pt(10, 0), pt(0, 10), ArcDir::Ccw));
        assert_eq!(ccw, key(&arc(pt(0, 10), pt(10, 0), ArcDir::Cw)));
        assert_eq!(ccw.points, [pt(10, 0), pt(0, 10), pt(0, 0)]);
        // 同一端点、相反方向是另一段圆弧
        assert_ne!(ccw, key(&arc(pt(10, 0), pt(0, 10), ArcDir::Cw)));
    }

    #[test]
    fn rotated_polygon_has_the_same_key() {
        let square = [pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10)];
        let a = key(&Shape::Polygon {
            vertices: square.to_vec(),
        });
        let mut rotated = square.to_vec();
        rotated.rotate_left(2);
        assert_eq!(a, key(&Shape::Polygon { vertices: rotated }));
        assert_eq!(a.points[0], pt(0, 0));
        assert!(a.size_nm.is_empty() && a.transform.is_none());
    }

    #[test]
    fn region_and_group_have_no_size() {
        let contour = Contour {
            start: pt(0, 0),
            segments: vec![
                Segment::Line { to: pt(10, 0) },
                Segment::Arc(Arc {
                    start: pt(10, 0),
                    end: pt(0, 0),
                    center: pt(5, 0),
                    dir: ArcDir::Ccw,
                    full_circle: false,
                }),
            ],
            pos: SrcPos {
                byte_start: 0,
                byte_end: 0,
                line: 1,
                col: 1,
            },
        };
        let region = key(&Shape::Region {
            contours: vec![contour],
            validity: RegionValidity::Valid,
        });
        assert_eq!(region.class, GeoClass::Region);
        assert!(region.size_nm.is_empty());
        // 圆弧段的圆心也在 points 中（随 align 平移、按容差比较）
        assert_eq!(region.points, [pt(0, 0), pt(10, 0), pt(0, 0), pt(5, 0)]);

        let group = key(&Shape::Group {
            key: GroupKey {
                aperture: DCode(10),
                transform: ApertureTransform::IDENTITY,
            },
            at: pt(3, 4),
            parts: Shared::from([(
                Exposure::On,
                Shape::Circle {
                    center: pt(0, 0),
                    diameter: Nm(8),
                },
            )]),
        });
        assert!(group.size_nm.is_empty());
        assert_eq!(group.points, [pt(3, 4)]);
        assert_eq!(group.transform, Some(ApertureTransform::IDENTITY));
        // D 码不进键
        let other = key(&Shape::Group {
            key: GroupKey {
                aperture: DCode(11),
                transform: ApertureTransform::IDENTITY,
            },
            at: pt(3, 4),
            parts: Shared::from([(
                Exposure::On,
                Shape::Circle {
                    center: pt(0, 0),
                    diameter: Nm(8),
                },
            )]),
        });
        assert_eq!(group, other);
    }

    fn geo(class: GeoClass, points: &[(i64, i64)], point_kinds: Vec<PointKind>) -> GeoKey {
        GeoKey {
            class,
            size_nm: Vec::new(),
            points: points.iter().map(|&(x, y)| pt(x, y)).collect(),
            point_kinds,
            polarity: Some(Polarity::Dark),
            transform: None,
            extra: Vec::new(),
        }
    }

    fn direct(class: GeoClass, points: &[(i64, i64)]) -> GeoKey {
        geo(class, points, vec![PointKind::Direct; points.len()])
    }

    #[test]
    fn center_bound_is_twice_match_tolerance() {
        use PointKind::{Center, Direct};
        let arc = |start: (i64, i64), center: (i64, i64)| {
            geo(
                GeoClass::ArcStroke,
                &[start, (0, 1_000_000), center],
                vec![Direct, Direct, Center],
            )
        };
        let old = arc((1_000_000, 0), (0, 0));
        assert_eq!(point_bound(Direct, 1272), 1272);
        assert_eq!(point_bound(Center, 1272), 2544);
        assert!(points_within(
            &old,
            &arc((1_000_000, 0), (2544, -2544)),
            1272
        ));
        assert!(!points_within(&old, &arc((1_000_000, 0), (2545, 0)), 1272));
        assert!(!points_within(&old, &arc((1_001_273, 0), (0, 0)), 1272));
    }

    #[test]
    fn stroke_matches_in_either_endpoint_order() {
        let old = direct(GeoClass::Stroke, &[(0, 5_080_000), (1200, 0)]);
        let new = direct(GeoClass::Stroke, &[(0, 0), (0, 5_080_000)]);
        assert!(points_within(&old, &new, 1272));
        let far = direct(GeoClass::Stroke, &[(0, 0), (0, 5_081_300)]);
        assert!(!points_within(&old, &far, 1272));
    }

    const SQUARE: [(i64, i64); 4] = [(0, 0), (10_000, 0), (10_000, 10_000), (5, 10_000)];
    const SQUARE_PERTURBED: [(i64, i64); 4] = [(0, 10_000), (3, 0), (10_000, 0), (10_000, 10_000)];

    #[test]
    fn polygon_matches_under_any_rotation() {
        let old = direct(GeoClass::Polygon, &SQUARE);
        assert!(points_within(
            &old,
            &direct(GeoClass::Polygon, &SQUARE_PERTURBED),
            10
        ));
        let mut far = SQUARE_PERTURBED;
        far[1] = (11, 0);
        assert!(!points_within(&old, &direct(GeoClass::Polygon, &far), 10));
    }

    #[test]
    fn relative_outline_tries_equivalent_orders() {
        let old = direct(GeoClass::Polygon, &SQUARE);
        let new = direct(GeoClass::Polygon, &SQUARE_PERTURBED);
        assert!(outline_within(&old, &new, 10));
        let other = GeoKey {
            extra: vec![1],
            ..new.clone()
        };
        assert!(!outline_within(&old, &other, 10));
    }

    #[test]
    fn geo_key_equality_ignores_point_kinds() {
        let a = direct(GeoClass::ArcStroke, &[(1, 0), (0, 1), (0, 0)]);
        let b = GeoKey {
            point_kinds: vec![PointKind::Direct, PointKind::Direct, PointKind::Center],
            ..a.clone()
        };
        assert_eq!(a, b);
        assert_eq!(geo_bytes(&a), geo_bytes(&b));
        let c = direct(GeoClass::ArcStroke, &[(1, 0), (0, 1), (0, 1)]);
        assert_ne!(a, c);
        assert_ne!(geo_bytes(&a), geo_bytes(&c));
    }

    const SIZE_TOL: Tolerance = Tolerance {
        point_nm: 1272,
        size_nm: Some(15),
    };

    /// flash 的几何键，S = 1（Group 的 S 由 shape_key 按 GroupKey.transform 填写）。
    fn flash(shape: &Shape) -> GeoKey {
        let mut geo = shape_key(shape, Some(Polarity::Dark), ItemKind::Flash);
        if geo.class != GeoClass::Group {
            geo.size_class.scale = Some(1);
        }
        geo
    }

    fn rect(corners: [(i64, i64); 4]) -> Shape {
        Shape::Polygon {
            vertices: corners.iter().map(|&(x, y)| pt(x, y)).collect(),
        }
    }

    const RECT: [(i64, i64); 4] = [(0, 0), (1_000_000, 0), (1_000_000, 500_000), (0, 500_000)];

    #[test]
    fn derived_point_bound_is_tol_plus_twice_s_size() {
        assert_eq!(
            point_bound(PointKind::ApertureDerived, &SIZE_TOL, Some(1)),
            1302
        );
        // 尺寸容差不可得或 S 不可得：派生点退化为 match_tol
        let exact = Tolerance {
            size_nm: None,
            ..SIZE_TOL
        };
        assert_eq!(point_bound(PointKind::ApertureDerived, &exact, Some(1)), 1272);
        assert_eq!(point_bound(PointKind::ApertureDerived, &SIZE_TOL, None), 1272);

        let old = flash(&rect(RECT));
        assert!(old
            .point_kinds
            .iter()
            .all(|&k| k == PointKind::ApertureDerived));
        let shifted = |d: i64| {
            let mut corners = RECT;
            corners[2].0 += d;
            flash(&rect(corners))
        };
        assert!(points_within(&old, &shifted(1302), &SIZE_TOL));
        assert!(!points_within(&old, &shifted(1303), &SIZE_TOL));
        // 走线的矩形笔扫出的 Polygon 也是派生点；圆 flash 的圆心是直接坐标
        let draw = shape_key(&rect(RECT), Some(Polarity::Dark), ItemKind::Draw);
        assert!(draw
            .point_kinds
            .iter()
            .all(|&k| k == PointKind::ApertureDerived));
        let circle = flash(&Shape::Circle {
            center: pt(0, 0),
            diameter: Nm(8),
        });
        assert_eq!(circle.point_kinds, [PointKind::Direct]);
    }

    fn group(corners: [(i64, i64); 4], at: (i64, i64)) -> GeoKey {
        flash(&Shape::Group {
            key: GroupKey {
                aperture: DCode(14),
                transform: ApertureTransform::IDENTITY,
            },
            at: pt(at.0, at.1),
            parts: Shared::from([(Exposure::On, rect(corners))]),
        })
    }

    #[test]
    fn macro_part_bound_is_twice_s_size() {
        let old = group(RECT, (0, 0));
        assert_eq!(old.size_class.scale, Some(1));
        let part = |d: i64| {
            let mut corners = RECT;
            corners[1].1 += d;
            group(corners, (0, 0))
        };
        assert!(parts_within(&old, &part(30), &SIZE_TOL));
        assert!(geo_within(&old, &part(30), &SIZE_TOL));
        assert!(!parts_within(&old, &part(31), &SIZE_TOL));
        assert!(!geo_within(&old, &part(31), &SIZE_TOL));
        // at 是直接坐标：差 ≤ match_tol
        assert!(geo_within(&old, &group(RECT, (1272, 0)), &SIZE_TOL));
        assert!(!geo_within(&old, &group(RECT, (1273, 0)), &SIZE_TOL));
        // 尺寸容差不可得：部件精确比较
        let exact = Tolerance {
            size_nm: None,
            ..SIZE_TOL
        };
        assert!(!parts_within(&old, &part(1), &exact));
        assert!(parts_within(&old, &part(0), &exact));
    }

    #[test]
    fn compat_bytes_ignore_size_values() {
        use crate::diff::matcher::compat_bytes;
        let circle = |d: i64| {
            flash(&Shape::Circle {
                center: pt(0, 0),
                diameter: Nm(d),
            })
        };
        let (a, b) = (circle(1_000_000), circle(1_000_015));
        assert_eq!(compat_bytes(&a), compat_bytes(&b));
        assert_ne!(geo_bytes(&a), geo_bytes(&b));
        let (a, mut corners) = (group(RECT, (0, 0)), RECT);
        corners[1].1 += 7;
        let b = group(corners, (0, 0));
        assert_eq!(compat_bytes(&a), compat_bytes(&b));
        assert_ne!(geo_bytes(&a), geo_bytes(&b));
        assert_ne!(a, b);
    }

    #[test]
    fn floor_mid_rounds_down() {
        assert_eq!(floor_mid(1, 0), 0);
        assert_eq!(floor_mid(-1, 0), -1);
        assert_eq!(floor_mid(i64::MAX, i64::MAX), i64::MAX);
        assert_eq!(floor_mid(i64::MIN, i64::MIN), i64::MIN);
    }
}
