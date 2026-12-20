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

use copperlens_geom::expand::{Item, ItemKind};
use copperlens_model::board::BoardLayer;
use copperlens_model::graphics::{ApertureTransform, DCode, GerberDoc, Polarity};
use copperlens_model::nm::Point;
use copperlens_model::source::Span;

use super::matcher::Tier;
use super::side::Side;
use crate::x2::AttrMap;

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
        todo!()
    }

    /// 诊断中的引用文本 `"<layer>#<object>.<instance>"`。
    pub fn label(&self) -> String {
        todo!()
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeoKey {
    pub class: GeoClass,
    pub size_nm: Vec<i64>,
    pub points: Vec<Point>,
    pub polarity: Option<Polarity>,
    pub transform: Option<ApertureTransform>,
    pub extra: Vec<u8>,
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
    /// Circle 圆心、Stroke 中点（向下取整），其余为 `Item::bbox` 的中心（向下取整）。
    pub center: Point,
}

/// 一个 Gerber 层的匹配对象，顺序 = 展开顺序。geometry 为 Blocked 时为空。
pub fn gerber_objects(side: Side, layer: &BoardLayer, doc: &GerberDoc, items: &[Item]) -> Vec<MatchObject> {
    let _ = (side, layer, doc, items);
    todo!()
}

/// 键的规范字节（排序与 key_digest 用）：X2 层级且对象有 X2 键时为 `"x2"` + 键字段，否则为
/// [`geo_bytes`]。
pub fn key_bytes(tier: Tier, obj: &MatchObject) -> Vec<u8> {
    let _ = (tier, obj);
    todo!()
}

/// 几何键的规范字节：`"geo"` + 定长小端编码（变长部分带长度前缀）。
pub fn geo_bytes(geo: &GeoKey) -> Vec<u8> {
    let _ = geo;
    todo!()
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
pub fn attribute_changes(old: &AttrMap, old_undecodable: &BTreeSet<String>, new: &AttrMap, new_undecodable: &BTreeSet<String>, key: Option<&X2Key>) -> Vec<AttrChange> {
    let _ = (old, old_undecodable, new, new_undecodable, key);
    todo!()
}

/// 两个对象的属性面是否相同：attrs（按 key 规则）与 inner_attrs（key 为 None）的
/// [`attribute_changes`] 都为空。匹配消去与字段比较共用这一判定。
pub fn same_attributes(old: &MatchObject, new: &MatchObject, key: Option<&X2Key>) -> bool {
    let _ = (old, new, key);
    todo!()
}
