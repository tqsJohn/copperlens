//! X2 对象属性的有效值：query 与 diff 共用的纯函数与取值访问器。所有者：S3 TASK-001
//!
//! 行的有效属性（FD-01）只由 [`ItemOrigin`] 自带的属性集合成，不按 `ItemOrigin.object` 回查顶层对象
//! （SR 包装对象的属性集恒为空）：
//!
//! | origin | attrs | inner_attrs |
//! |---|---|---|
//! | `block = Some(b)` | 块 aperture `b.aperture` 的 TA，被 `origin.attrs`（最外层块 flash 的 TO）同名覆盖 | 最内层对象自身的属性集 |
//! | `kind = Region` | `origin.attrs`（解析时已是 TA ∪ TO，同名取 TO） | None |
//! | `kind ∈ {Flash, Draw, Arc}` | `origin.aperture` 的 TA（D 码未定义为空），被 `origin.attrs` 同名覆盖 | None |
//!
//! 属性值是单文件内的原始值（已按 GS 解码、未脱敏）；AttrSetId 与 D 码只在单个文件内有效，跨文件
//! 只比较 [`AttrMap`] 内容。解码失败的字段保留原文，其属性名记入 [`EffectiveAttrs::undecodable`]
//! （UD-09：比较结果为 uncertain）。输出前用 [`redacted`] 脱敏；过滤与计数用原始值。
//!
//! Excellon 钻孔行的属性是 tool 定义时 XNC `TA.*` 的原值（[`drill_attrs`]，不做转义解码）；XNC
//! `.AperFunction` 的字段为 `Plated|NonPlated,<类型>,<功能>`，功能与镀铜分别用 [`xnc_aper_function`]
//! 与 [`xnc_plating`] 取，与 Gerber 的 [`aper_function`]（字段 0）不同。
//!
//! 按层派生的 X2 实体（[`collect_layer_x2`]，S3 TASK-005）：网络、元件、焊盘 → 网络的 net 表与
//! ComponentMain 计数，只从行有效属性（原始值）计算，不看 inner_attrs（与 query 过滤一致），不改
//! BoardModel。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::expand::{Item, ItemKind, ItemOrigin};
use copperlens_model::attrs::{AttrSetId, AttrTable};
use copperlens_model::drill::Tool;
use copperlens_model::graphics::{DCode, GraphicsStream};
use copperlens_model::source::Span;

use crate::inspect::pii::Redactor;

/// 属性名（含前导 "."，用户属性可无点）→ 逗号切分、已解码的字段（原始值，未脱敏）。
pub type AttrMap = BTreeMap<String, Vec<String>>;

/// 一个图元的有效属性。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectiveAttrs {
    /// 行有效属性。
    pub attrs: AttrMap,
    /// 块 flash 内图元：最内层对象自身的属性；否则 None。
    pub inner_attrs: Option<AttrMap>,
    /// attrs 中值来自解码失败字段的属性名（同名覆盖时标记随胜出的值；不含 inner_attrs 的名称）。
    pub undecodable: BTreeSet<String>,
    /// inner_attrs 中解码失败的属性名；不在块 flash 内为空。
    pub inner_undecodable: BTreeSet<String>,
}

/// 属性集的内容。
pub fn attr_map(table: &AttrTable, id: AttrSetId) -> AttrMap {
    table
        .get(id)
        .iter()
        .map(|a| (a.name.clone(), a.fields.clone()))
        .collect()
}

/// 属性集中解码失败的属性名。
pub fn undecodable_names(table: &AttrTable, id: AttrSetId) -> BTreeSet<String> {
    table
        .get(id)
        .iter()
        .filter(|a| a.undecodable)
        .map(|a| a.name.clone())
        .collect()
}

/// 图元的有效属性（规则见模块文档）。纯函数：不分配 AttrSetId、不读流中的对象列表。
// 签名保持单行，与计划中的契约文本逐字一致（rustfmt 会把超过 100 列的签名折行）
#[rustfmt::skip]
pub fn effective_attrs(table: &AttrTable, stream: &GraphicsStream, origin: &ItemOrigin) -> EffectiveAttrs {
    let aperture = match (origin.block, origin.kind) {
        (Some(block), _) => Some(block.aperture),
        (None, ItemKind::Region) => None,
        (None, ItemKind::Flash | ItemKind::Draw | ItemKind::Arc) => origin.aperture,
    };
    let ta = aperture.map_or(AttrSetId::EMPTY, |code| aperture_attrs(stream, code));
    let mut attrs = AttrMap::new();
    let mut undecodable = BTreeSet::new();
    // 先 TA 后行属性对象：同名时后者覆盖值，解码失败标记随胜出的值
    for a in table.get(ta).iter().chain(table.get(origin.attrs)) {
        attrs.insert(a.name.clone(), a.fields.clone());
        if a.undecodable {
            undecodable.insert(a.name.clone());
        } else {
            undecodable.remove(&a.name);
        }
    }
    EffectiveAttrs {
        attrs,
        inner_attrs: origin.block.map(|b| attr_map(table, b.inner_attrs)),
        undecodable,
        inner_undecodable: origin
            .block
            .map_or_else(BTreeSet::new, |b| undecodable_names(table, b.inner_attrs)),
    }
}

/// D 码的 TA 属性集；未定义的 D 码为空集。
fn aperture_attrs(stream: &GraphicsStream, code: DCode) -> AttrSetId {
    stream
        .apertures
        .get(&code)
        .map_or(AttrSetId::EMPTY, |entry| entry.attrs)
}

/// 是否带对象级 X2 身份属性：存在 ".N"、".P" 或以 ".C" 开头的键。
pub fn has_object_x2(attrs: &AttrMap) -> bool {
    attrs
        .keys()
        .any(|name| name == ".N" || name == ".P" || name.starts_with(".C"))
}

/// .N 的全部字段；缺 .N 时为空切片。"" 与 "N/C" 原样返回。
pub fn net_values(attrs: &AttrMap) -> &[String] {
    attrs.get(".N").map_or(&[], Vec::as_slice)
}

/// .P 的 (refdes, pin)：字段 0 与字段 1，缺字段 1 时 pin 为 ""；.P 无字段时 None。
pub fn pad_key(attrs: &AttrMap) -> Option<(&str, &str)> {
    let fields = attrs.get(".P")?;
    let refdes = fields.first()?;
    Some((refdes, fields.get(1).map_or("", String::as_str)))
}

/// 元件位号：.C 字段 0 与 .P 字段 0，去重、按字节序排序。
pub fn component_refs(attrs: &AttrMap) -> Vec<&str> {
    let refs: BTreeSet<&str> = [".C", ".P"]
        .into_iter()
        .filter_map(|name| attrs.get(name)?.first().map(String::as_str))
        .collect();
    refs.into_iter().collect()
}

/// Gerber 的 .AperFunction（字段 0）。
pub fn aper_function(attrs: &AttrMap) -> Option<&str> {
    attrs.get(".AperFunction")?.first().map(String::as_str)
}

/// Excellon 钻孔行的属性：tool 定义时 XNC `TA.*` 的原值；tool 未定义时为空。
pub fn drill_attrs(tool: Option<&Tool>) -> AttrMap {
    tool.map_or_else(AttrMap::new, |tool| {
        tool.attrs
            .iter()
            .map(|a| (a.name.clone(), a.fields.clone()))
            .collect()
    })
}

/// Excellon 的 .AperFunction 功能字段（字段 2，XNC `Plated|NonPlated,<类型>,<功能>`，如 ViaDrill）。
pub fn xnc_aper_function(attrs: &AttrMap) -> Option<&str> {
    attrs.get(".AperFunction")?.get(2).map(String::as_str)
}

/// Excellon 的 .AperFunction 镀铜字段（字段 0：Plated | NonPlated，原值）。
pub fn xnc_plating(attrs: &AttrMap) -> Option<&str> {
    attrs.get(".AperFunction")?.first().map(String::as_str)
}

/// 一层的 X2 实体集合。全部为原始（未脱敏）值，只看行 attrs、不看 inner_attrs（与 query 过滤一致）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LayerX2 {
    /// 是否有行带对象级 X2 身份属性（[`has_object_x2`]）。
    pub has_object_x2: bool,
    /// 各行 .N 的全部字段（含 "" 与 "N/C"）。
    pub nets: BTreeSet<String>,
    /// 各行 [`component_refs`] 的并集。
    pub components: BTreeSet<String>,
    /// net 表：焊盘 [`pad_key`] → 该焊盘各行 .N 字段的并集。
    pub pins: BTreeMap<(String, String), BTreeSet<String>>,
    /// .AperFunction 字段 0 为 "ComponentMain" 的行按 .C 字段 0 计数（> 1 即同一位号重复）。
    pub component_main: BTreeMap<String, u32>,
}

/// 单次遍历 items，逐个 [`effective_attrs`] 汇总为 [`LayerX2`]；BTree 保证确定性。
pub fn collect_layer_x2(table: &AttrTable, stream: &GraphicsStream, items: &[Item]) -> LayerX2 {
    let mut x2 = LayerX2::default();
    for item in items {
        let attrs = effective_attrs(table, stream, &item.origin).attrs;
        x2.has_object_x2 |= has_object_x2(&attrs);
        let nets = net_values(&attrs);
        x2.nets.extend(nets.iter().cloned());
        x2.components
            .extend(component_refs(&attrs).into_iter().map(str::to_owned));
        if let Some((refdes, pin)) = pad_key(&attrs) {
            x2.pins
                .entry((refdes.to_owned(), pin.to_owned()))
                .or_default()
                .extend(nets.iter().cloned());
        }
        if aper_function(&attrs) == Some("ComponentMain") {
            if let Some(refdes) = attrs.get(".C").and_then(|c| c.first()) {
                *x2.component_main.entry(refdes.clone()).or_default() += 1;
            }
        }
    }
    x2
}

/// 键名与逐字段值经同一 Redactor 做 PII 脱敏（先名后值）；被替换时 redactor 记录 span。
/// 脱敏后键名冲突（多个键都变成 `<redacted>`）时按 BTreeMap 后写覆盖，与 `<redacted>` 值的
/// 合并语义一致。
pub(crate) fn redacted(attrs: &AttrMap, redactor: &mut Redactor, span: &Span) -> AttrMap {
    attrs
        .iter()
        .map(|(name, fields)| {
            let name = redactor.text(name, Some(span));
            let fields = fields
                .iter()
                .map(|field| redactor.text(field, Some(span)))
                .collect();
            (name, fields)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use copperlens_geom::expand::{BlockOrigin, ItemKind, ItemOrigin};
    use copperlens_model::aperture::{ApertureDef, ApertureEntry};
    use copperlens_model::attrs::{AttrSetId, AttrTable};
    use copperlens_model::decimal::{parse_decimal, LengthUnit};
    use copperlens_model::graphics::{DCode, GraphicsStream, SrcPos};

    use super::*;

    const POS: SrcPos = SrcPos {
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    };

    fn map(entries: &[(&str, &[&str])]) -> AttrMap {
        entries
            .iter()
            .map(|(name, fields)| {
                let fields = fields.iter().map(|f| (*f).to_owned()).collect();
                ((*name).to_owned(), fields)
            })
            .collect()
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    /// D10 的 TA 为 ta（含解码失败名 ta_bad）的流。
    fn stream(table: &mut AttrTable, ta: &AttrMap, ta_bad: &[&str]) -> GraphicsStream {
        let attrs = table.intern_marked(ta, &names(ta_bad));
        let def = ApertureDef::Circle {
            diameter: parse_decimal("0.5").expect("decimal"),
            hole: None,
        };
        GraphicsStream {
            unit: LengthUnit::Mm,
            apertures: BTreeMap::from([(
                DCode(10),
                ApertureEntry {
                    def,
                    attrs,
                    pos: POS,
                },
            )]),
            macros: BTreeMap::new(),
            objects: Vec::new(),
        }
    }

    fn origin(kind: ItemKind, aperture: Option<u32>, attrs: AttrSetId) -> ItemOrigin {
        ItemOrigin {
            object: 0,
            instance: 0,
            pos: POS,
            aperture: aperture.map(DCode),
            kind,
            attrs,
            block: None,
        }
    }

    #[test]
    fn object_attrs_override_aperture_attrs() {
        let mut table = AttrTable::new();
        let ta = map(&[(".AperFunction", &["SMDPad", "CuDef"]), (".N", &["TA"])]);
        let stream = stream(&mut table, &ta, &[]);
        let to = table.intern(&map(&[(".AperFunction", &["X"]), (".P", &["U1", "1"])]));
        let e = effective_attrs(&table, &stream, &origin(ItemKind::Flash, Some(10), to));
        assert_eq!(
            e.attrs,
            map(&[
                (".AperFunction", &["X"]),
                (".N", &["TA"]),
                (".P", &["U1", "1"]),
            ])
        );
        assert_eq!(e.inner_attrs, None);
        // draw / arc 同 flash；未定义的 D 码没有 TA
        let e = effective_attrs(&table, &stream, &origin(ItemKind::Arc, Some(10), to));
        assert_eq!(e.attrs[".N"], ["TA"]);
        let e = effective_attrs(&table, &stream, &origin(ItemKind::Draw, Some(99), to));
        assert_eq!(
            e.attrs,
            map(&[(".AperFunction", &["X"]), (".P", &["U1", "1"])])
        );
    }

    #[test]
    fn region_uses_only_its_own_set() {
        let mut table = AttrTable::new();
        let stream = stream(&mut table, &map(&[(".N", &["TA"])]), &[]);
        let own = table.intern(&map(&[(".AperFunction", &["Conductor"])]));
        // region 的 aperture 为 None；即使带 D 码也不并入 aperture TA
        for aperture in [None, Some(10)] {
            let e = effective_attrs(&table, &stream, &origin(ItemKind::Region, aperture, own));
            assert_eq!(e.attrs, map(&[(".AperFunction", &["Conductor"])]));
        }
    }

    #[test]
    fn block_flash_uses_block_aperture_and_keeps_inner() {
        let mut table = AttrTable::new();
        let stream = stream(
            &mut table,
            &map(&[(".AperFunction", &["ComponentPad"])]),
            &[],
        );
        let outer = table.intern(&map(&[(".N", &["OUTER"])]));
        let inner = table.intern_marked(&map(&[(".N", &["I\\qN"])]), &names(&[".N"]));
        let mut o = origin(ItemKind::Region, None, outer);
        o.block = Some(BlockOrigin {
            aperture: DCode(10),
            inner_attrs: inner,
        });
        let e = effective_attrs(&table, &stream, &o);
        assert_eq!(
            e.attrs,
            map(&[(".AperFunction", &["ComponentPad"]), (".N", &["OUTER"])])
        );
        assert_eq!(e.inner_attrs, Some(map(&[(".N", &["I\\qN"])])));
        assert!(e.undecodable.is_empty());
        assert_eq!(e.inner_undecodable, names(&[".N"]));
    }

    #[test]
    fn undecodable_follows_the_winning_value() {
        let mut table = AttrTable::new();
        let stream = stream(
            &mut table,
            &map(&[(".N", &["\\x"]), (".C", &["\\y"])]),
            &[".N", ".C"],
        );
        let good = table.intern(&map(&[(".N", &["GND"])]));
        let e = effective_attrs(&table, &stream, &origin(ItemKind::Flash, Some(10), good));
        assert_eq!(e.undecodable, names(&[".C"]));
        let bad = table.intern_marked(&map(&[(".N", &["G\\qND"])]), &names(&[".N"]));
        let e = effective_attrs(&table, &stream, &origin(ItemKind::Flash, Some(99), bad));
        assert_eq!(e.undecodable, names(&[".N"]));
        assert!(e.inner_undecodable.is_empty());
        assert_eq!(undecodable_names(&table, bad), names(&[".N"]));
        assert!(undecodable_names(&table, good).is_empty());
    }

    #[test]
    fn accessors() {
        assert!(!has_object_x2(&map(&[(".AperFunction", &["SMDPad"])])));
        assert!(has_object_x2(&map(&[(".CRot", &["90"])])));
        assert!(has_object_x2(&map(&[(".N", &[""])])));
        assert!(has_object_x2(&map(&[(".P", &["U1"])])));

        assert_eq!(pad_key(&map(&[(".P", &["U1"])])), Some(("U1", "")));
        assert_eq!(
            pad_key(&map(&[(".P", &["U1", "2", "GND"])])),
            Some(("U1", "2"))
        );
        assert_eq!(pad_key(&map(&[(".P", &[])])), None);
        assert_eq!(pad_key(&AttrMap::new()), None);

        assert_eq!(net_values(&map(&[(".N", &[""])])), [""]);
        assert_eq!(net_values(&map(&[(".N", &["A", "N/C"])])), ["A", "N/C"]);
        assert!(net_values(&AttrMap::new()).is_empty());

        let refs = map(&[(".C", &["U2"]), (".P", &["U10", "1"])]);
        assert_eq!(component_refs(&refs), ["U10", "U2"]);
        assert_eq!(
            component_refs(&map(&[(".C", &["U1"]), (".P", &["U1", "3"])])),
            ["U1"]
        );
        assert!(component_refs(&map(&[(".C", &[])])).is_empty());

        assert_eq!(
            aper_function(&map(&[(".AperFunction", &["ViaPad"])])),
            Some("ViaPad")
        );
        assert_eq!(aper_function(&AttrMap::new()), None);

        let xnc = map(&[(".AperFunction", &["NonPlated", "NPTH", "ComponentDrill"])]);
        assert_eq!(xnc_aper_function(&xnc), Some("ComponentDrill"));
        assert_eq!(xnc_plating(&xnc), Some("NonPlated"));
        let short = map(&[(".AperFunction", &["Plated", "PTH"])]);
        assert_eq!(xnc_aper_function(&short), None);
        assert_eq!(xnc_plating(&short), Some("Plated"));
        assert_eq!(xnc_plating(&AttrMap::new()), None);
        assert!(drill_attrs(None).is_empty());
    }

    /// 解析内联 Gerber 并展开（默认预算），返回该层的 [`LayerX2`]。
    fn layer_x2(text: &str) -> LayerX2 {
        use copperlens_formats::gerber;
        use copperlens_geom::expand::{expand_layer, ExpandBudget};
        use copperlens_model::source::{FormatKind, NameEncoding, SourceFile, SourceFileId};

        let file = SourceFile {
            id: SourceFileId(0),
            path: "mem.gbr".to_owned(),
            raw_name: b"mem.gbr".to_vec(),
            name_encoding: NameEncoding::FileSystem,
            archive_chain: Vec::new(),
            sha256: [0; 32],
            bytes: text.as_bytes().to_vec(),
            format: Some(FormatKind::Gerber),
        };
        let (doc, _) = gerber::parse(&file, &[]);
        let doc = doc.expect("gerber doc");
        let stream = doc.geometry.known().expect("geometry");
        let expanded = expand_layer("mem.gbr", stream, &ExpandBudget::DEFAULT);
        let items = expanded.items.known().expect("items");
        collect_layer_x2(&doc.attrs, stream, items)
    }

    fn set(values: &[&str]) -> BTreeSet<String> {
        names(values)
    }

    fn pin(refdes: &str, pin: &str) -> (String, String) {
        (refdes.to_owned(), pin.to_owned())
    }

    #[test]
    fn collect_layer_x2_empty_items() {
        let table = AttrTable::new();
        let stream = stream(&mut AttrTable::new(), &AttrMap::new(), &[]);
        assert_eq!(collect_layer_x2(&table, &stream, &[]), LayerX2::default());
    }

    #[test]
    fn collect_layer_x2_pads_nets() {
        // 与 fixtures/handwritten/x2-snapshot/pads-nets.gbr 同构
        let x2 = layer_x2(
            "%FSLAX46Y46*%\n%MOMM*%\n%TA.AperFunction,SMDPad,CuDef*%\n%ADD10C,0.5*%\n\
             %TO.C,U1*%%TO.P,U1,1*%%TO.N,A,B*%\nD10*\nX1000000Y1000000D03*\nX1200000Y1000000D03*\n\
             %TO.P,U1,2*%%TO.N,*%\nX3000000Y1000000D03*\n\
             %TO.C,U2*%%TO.P,U2,1*%%TO.N,N/C*%\nX5000000Y1000000D03*\n%TD*%\n\
             %ADD12C,0.1*%\nD12*\nG01*\nX0Y0D02*\nX6000000Y0D01*\nM02*\n",
        );
        assert!(x2.has_object_x2);
        assert_eq!(x2.nets, set(&["", "A", "B", "N/C"]));
        assert_eq!(x2.components, set(&["U1", "U2"]));
        assert_eq!(
            x2.pins,
            BTreeMap::from([
                (pin("U1", "1"), set(&["A", "B"])),
                (pin("U1", "2"), set(&[""])),
                (pin("U2", "1"), set(&["N/C"])),
            ])
        );
        assert!(x2.component_main.is_empty());
    }

    #[test]
    fn collect_layer_x2_component_main() {
        // 与 fixtures/handwritten/x2-snapshot/component-top.gbr 同构：ComponentMain 一次，轮廓不计
        let x2 = layer_x2(
            "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Component,L1,Top*%\n\
             %TA.AperFunction,ComponentMain*%\n%ADD10C,0.3*%\n%TO.C,U1*%%TO.CRot,90*%\nD10*\n\
             X5000000Y5000000D03*\n%TD*%\n%TA.AperFunction,ComponentOutline,Body*%\n\
             %ADD11C,0.1*%\n%TO.C,U1*%\nD11*\nG01*\nX4000000Y4000000D02*\n\
             X6000000Y4000000D01*\nX6000000Y6000000D01*\nM02*\n",
        );
        assert!(x2.has_object_x2);
        assert_eq!(x2.components, set(&["U1"]));
        assert!(x2.nets.is_empty() && x2.pins.is_empty());
        assert_eq!(x2.component_main, BTreeMap::from([("U1".to_owned(), 1)]));
    }

    #[test]
    fn collect_layer_x2_block_flash_ignores_inner_attrs() {
        // 块内对象自身的 .N（INNER）只在 inner_attrs 中，不计入网络
        let x2 = layer_x2(
            "%FSLAX46Y46*%\n%MOMM*%\n%TA.AperFunction,ComponentPad*%\n%ABD100*%\n\
             %ADD11C,0.3*%\n%TO.N,INNER*%\nD11*\nX0Y0D03*\n%AB*%\n%TD*%\n\
             %TO.N,OUTER*%\n%TO.P,U1,1*%\nD100*\nX2000000Y2000000D03*\nM02*\n",
        );
        assert_eq!(x2.nets, set(&["OUTER"]));
        assert_eq!(x2.components, set(&["U1"]));
        assert_eq!(x2.pins, BTreeMap::from([(pin("U1", "1"), set(&["OUTER"]))]));
    }

    #[test]
    fn redacted_replaces_values_not_names() {
        let mut redactor = Redactor::default();
        let span = Span {
            path: "a.gbr".to_owned(),
            byte_start: 1,
            byte_end: 2,
            line: 1,
            col: 2,
        };
        let attrs = map(&[(".CMfr", &["/home/x/lib", "ok"]), (".N", &["GND"])]);
        assert_eq!(
            redacted(&attrs, &mut redactor, &span),
            map(&[(".CMfr", &["<redacted>", "ok"]), (".N", &["GND"])])
        );
        assert!(redactor.diagnostic("a.gbr").is_some());
    }

    #[test]
    fn redacted_redacts_attribute_names_and_records_span() {
        let mut redactor = Redactor::default();
        let span = Span {
            path: "a.gbr".to_owned(),
            byte_start: 1,
            byte_end: 2,
            line: 1,
            col: 2,
        };
        let attrs = map(&[("someone@example.invalid", &["x"]), (".N", &["GND"])]);
        assert_eq!(
            redacted(&attrs, &mut redactor, &span),
            map(&[("<redacted>", &["x"]), (".N", &["GND"])])
        );
        assert!(redactor.diagnostic("a.gbr").is_some());
    }
}
