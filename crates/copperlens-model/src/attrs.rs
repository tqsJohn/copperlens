//! X2 属性与 AttrSetId。所有者：TASK-009
//!
//! aperture / 对象属性按“属性集”驻留：同一份属性字典只存一次，对象与 aperture 只记
//! [`AttrSetId`]。文件属性（%TF 及注释形式）单独保存为 [`FileAttribute`]，并记录来源。

use std::collections::{BTreeMap, BTreeSet};

use crate::graphics::SrcPos;
use crate::source::Source;

/// 属性集编号：[`AttrTable`] 中的序号，0 号是空集。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AttrSetId(pub u32);

impl AttrSetId {
    /// 空属性集。
    pub const EMPTY: AttrSetId = AttrSetId(0);
}

/// 一条 aperture / 对象属性：名称（保留前导 "."，如 ".AperFunction"）与逗号切分后的字段。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Attribute {
    pub name: String,
    pub fields: Vec<String>,
    /// true 表示该属性至少一个字段解码失败，fields 中该字段为原文（formats gerber/attributes.rs
    /// 的保留原文路径）；XNC 属性不做转义解码，恒为 false。
    pub undecodable: bool,
}

/// 属性集驻留表。
///
/// id 按首次出现的顺序分配；相同的属性字典（名称 → 字段）总是得到同一个 id。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrTable {
    /// 第 n 个元素是 AttrSetId(n) 的属性集，按名称排序。
    sets: Vec<Vec<Attribute>>,
    index: BTreeMap<Vec<Attribute>, AttrSetId>,
}

impl AttrTable {
    /// 只含空集（[`AttrSetId::EMPTY`]）的表。
    pub fn new() -> AttrTable {
        AttrTable {
            sets: vec![Vec::new()],
            index: BTreeMap::from([(Vec::new(), AttrSetId::EMPTY)]),
        }
    }

    /// 返回属性字典对应的 id；第一次出现时分配新 id。等价于 undecodable 为空的
    /// [`AttrTable::intern_marked`]。
    pub fn intern(&mut self, dict: &BTreeMap<String, Vec<String>>) -> AttrSetId {
        self.intern_marked(dict, &BTreeSet::new())
    }

    /// 同 [`AttrTable::intern`]，名称在 undecodable 中的属性标记为解码失败
    /// （[`Attribute::undecodable`]）；标记是驻留键的一部分。
    pub fn intern_marked(
        &mut self,
        dict: &BTreeMap<String, Vec<String>>,
        undecodable: &BTreeSet<String>,
    ) -> AttrSetId {
        let set: Vec<Attribute> = dict
            .iter()
            .map(|(name, fields)| Attribute {
                name: name.clone(),
                fields: fields.clone(),
                undecodable: undecodable.contains(name),
            })
            .collect();
        if let Some(&id) = self.index.get(&set) {
            return id;
        }
        // 每个属性集至少来自一条属性命令，输入受 ingest 预算限制，数量远小于 u32::MAX
        let id = AttrSetId(u32::try_from(self.sets.len()).expect("attribute set count fits u32"));
        self.sets.push(set.clone());
        self.index.insert(set, id);
        id
    }

    /// id 对应的属性（按名称排序）；不属于本表的 id 返回空切片。
    pub fn get(&self, id: AttrSetId) -> &[Attribute] {
        usize::try_from(id.0)
            .ok()
            .and_then(|i| self.sets.get(i))
            .map_or(&[], Vec::as_slice)
    }
}

impl Default for AttrTable {
    fn default() -> Self {
        AttrTable::new()
    }
}

/// 一条文件属性（%TF、G04 #@! TF 或 Excellon 的 ; #@! TF）。
///
/// name 保留前导 "."（如 ".FileFunction"），fields 为逗号切分后的字段；source 是
/// X2Attribute、X2Comment 或 XncAttribute。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAttribute {
    pub name: String,
    pub fields: Vec<String>,
    pub source: Source,
    pub pos: SrcPos,
}
