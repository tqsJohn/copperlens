//! 输出：diff 记录的全序、游标指纹与 data JSON。所有者：TASK-012
//!
//! - [`diff_fingerprint`]：游标指纹 = SHA-256（前缀 `copperlens-diff-fingerprint-v1`、旧 / 新版本的
//!   files（path, sha256）、旧 / 新覆盖参数（排序）、--pair（排序）、align）的前 8 字节十六进制；不含
//!   limit 与游标。编码与哈希辅助函数复用 `query::cursor`；
//! - [`sort_records`]：记录全序 (scope_rank, kind_rank, key_bytes, center.x, center.y, old_ref,
//!   new_ref, old_refs, new_refs)，其后 id = `chg-NNNNNN`（从 1 起，6 位补零）；key_digest =
//!   SHA-256(key_bytes) 前 8 字节小写十六进制。排序与 key_digest 都用原始（未脱敏）值；
//! - [`RecordDraft::into_json`]：属性值与键中的位号 / 焊盘号经 PII 脱敏后输出（每个带前缀的层一个
//!   [`Redactor`]）；键的点超出 JSON 安全整数范围时该键的 points_nm 为 null（由调用方补诊断）；
//! - data 结构的字段顺序即 JSON 顺序（plan interface_contract.diff_data）。

use std::collections::BTreeMap;

use copperlens_model::board::BoardModel;
use copperlens_model::diag::{Confidence, DiagId};
use copperlens_model::drill::{DrillFunction, Plating};
use copperlens_model::graphics::Polarity;
use copperlens_model::json::checked_json_int;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::Span;
use copperlens_spec::request::DiffRequest;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::fields::GeometryChange;
use super::matcher::Tier;
use super::objects::{AttrChange, GeoClass, MatchObject, ObjRef, X2Key};
use super::pairing::{Change, PairBasis, PairKey, PairStatus};
use super::xor::XorValue;
use crate::inspect::pii::Redactor;
use crate::query::cursor::{put_len, put_str};

/// diff 游标指纹（16 位小写十六进制，见模块文档）。
pub fn diff_fingerprint(old: &BoardModel, new: &BoardModel, req: &DiffRequest) -> String {
    let mut hasher = Sha256::new();
    put_str(&mut hasher, "copperlens-diff-fingerprint-v1");
    for board in [old, new] {
        put_len(&mut hasher, board.files.len());
        for file in &board.files {
            put_str(&mut hasher, &file.path);
            put_str(&mut hasher, &file.sha256_hex);
        }
    }
    for overrides in [&req.old_overrides, &req.new_overrides] {
        let mut sorted: Vec<(&str, &str, &str)> = overrides
            .iter()
            .map(|o| (o.file.as_str(), o.arg.as_str(), o.value.as_str()))
            .collect();
        sorted.sort_unstable();
        put_len(&mut hasher, sorted.len());
        for (file, arg, value) in sorted {
            put_str(&mut hasher, file);
            put_str(&mut hasher, arg);
            put_str(&mut hasher, value);
        }
    }
    let mut pairs: Vec<(&str, &str)> = req
        .pairs
        .iter()
        .map(|(o, n)| (o.as_str(), n.as_str()))
        .collect();
    pairs.sort_unstable();
    put_len(&mut hasher, pairs.len());
    for (o, n) in pairs {
        put_str(&mut hasher, o);
        put_str(&mut hasher, n);
    }
    match req.align {
        None => hasher.update([0u8]),
        Some((dx, dy)) => {
            hasher.update([1u8]);
            hasher.update(dx.0.to_le_bytes());
            hasher.update(dy.0.to_le_bytes());
        }
    }
    hex8(&hasher.finalize())
}

/// 摘要前 8 字节的小写十六进制。
fn hex8(digest: &[u8]) -> String {
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// data（字段顺序即 JSON 顺序；每页都给出 records 以外的全部字段）。
#[derive(Debug, Serialize)]
pub struct DiffData {
    pub align_nm: Option<Point>,
    pub board_changes: Vec<Change>,
    pub layer_pairs: Vec<LayerPairJson>,
    pub drill_pools: Vec<DrillPoolJson>,
    pub layer_rows: Vec<LayerRowsJson>,
    pub skipped_layers: Vec<SkippedLayer>,
    pub total: u64,
    pub returned: u64,
    pub next_cursor: Option<String>,
    pub truncated: bool,
    pub records: Vec<RecordJson>,
}

/// 一个层对。
#[derive(Debug, Serialize)]
pub struct LayerPairJson {
    pub index: u32,
    pub status: PairStatus,
    pub old: Option<String>,
    pub new: Option<String>,
    pub key: PairKey,
    pub basis: Option<PairBasis>,
    pub confidence: Option<Confidence>,
    pub changes: Vec<Change>,
    pub tier: Option<&'static str>,
    pub match_tolerance_nm: Option<i64>,
    pub size_tolerance_nm: Option<i64>,
    pub unchanged: Option<u64>,
    pub aperture_code_only: Option<u64>,
    pub xor: XorValue,
    pub attribution: Option<&'static str>,
    pub blocked_by: Vec<DiagId>,
}

/// 一个钻孔池。
#[derive(Debug, Serialize)]
pub struct DrillPoolJson {
    pub plating: Plating,
    pub old_layers: Vec<String>,
    pub new_layers: Vec<String>,
    pub tier: Option<&'static str>,
    pub match_tolerance_nm: Option<i64>,
    pub unchanged: Option<u64>,
    pub blocked_by: Vec<DiagId>,
}

/// 一个非 skipped 层的行计数：total == unchanged + blocked + 记录中引用该层的 Ref 数。
#[derive(Debug, Serialize)]
pub struct LayerRowsJson {
    pub path: String,
    pub total: u64,
    pub unchanged: u64,
    pub blocked: u64,
}

/// 无法产生行的层（与 query 同规则）及阻断它的诊断。
#[derive(Debug, Serialize)]
pub struct SkippedLayer {
    pub path: String,
    pub blocked_by: Vec<DiagId>,
}

/// 行引用（与 query 行同一身份，path 带侧前缀）。
#[derive(Debug, Serialize)]
pub struct RefJson {
    pub layer: String,
    pub shape: &'static str,
    pub object: u64,
    pub instance: u32,
    pub span: Span,
}

impl From<&ObjRef> for RefJson {
    fn from(r: &ObjRef) -> RefJson {
        RefJson {
            layer: r.layer.clone(),
            shape: r.shape,
            object: r.object,
            instance: r.instance,
            span: r.span.clone(),
        }
    }
}

/// `{"old", "new"}`。
#[derive(Debug, Serialize)]
pub struct OldNew<T> {
    pub old: T,
    pub new: T,
}

impl<T> OldNew<T> {
    fn of((old, new): (T, T)) -> OldNew<T> {
        OldNew { old, new }
    }
}

#[derive(Debug, Serialize)]
pub struct GeometryJson {
    pub class: Option<OldNew<String>>,
    pub size_nm: Option<OldNew<Vec<i64>>>,
    pub outline_changed: bool,
    pub moved: bool,
}

#[derive(Debug, Serialize)]
pub struct AttrJson {
    pub name: String,
    pub old: Option<Vec<String>>,
    pub new: Option<Vec<String>>,
    pub uncertain: bool,
}

#[derive(Debug, Serialize)]
pub struct PlatingJson {
    pub old: Plating,
    pub new: Plating,
    pub uncertain: bool,
}

/// 记录的分字段变化；不适用的字段为 null / []。
#[derive(Debug, Serialize)]
pub struct ChangesJson {
    pub geometry: Option<GeometryJson>,
    pub aperture: Option<OldNew<String>>,
    pub transform: Option<OldNew<String>>,
    pub polarity: Option<OldNew<Polarity>>,
    pub attributes: Vec<AttrJson>,
    pub inner_attributes: Vec<AttrJson>,
    pub plating: Option<PlatingJson>,
    pub diameter_nm: Option<OldNew<Nm>>,
    pub function: Option<OldNew<Option<&'static str>>>,
}

/// 记录的键：X2 焊盘 / 元件、Gerber 几何、钻孔孔 / 槽。
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum KeyJson {
    Pad {
        refdes: String,
        pin: String,
    },
    Component {
        component: String,
    },
    Geometry {
        shape: &'static str,
        size_nm: Vec<i64>,
        points_nm: Option<Vec<Point>>,
        polarity: Option<Polarity>,
    },
    Hole {
        plating: Plating,
        center: Option<Point>,
    },
    Slot {
        plating: Plating,
        points_nm: Option<Vec<Point>>,
        diameter_nm: Option<i64>,
    },
}

/// 一条变更记录。
#[derive(Debug, Serialize)]
pub struct RecordJson {
    pub id: String,
    pub kind: &'static str,
    pub pair: Option<u32>,
    pub pool: Option<Plating>,
    pub tier: &'static str,
    pub key: KeyJson,
    pub key_digest: String,
    pub old_ref: Option<RefJson>,
    pub new_ref: Option<RefJson>,
    pub old_refs: Vec<RefJson>,
    pub new_refs: Vec<RefJson>,
    pub old_at: Option<Point>,
    pub new_at: Option<Point>,
    pub delta_nm: Option<Point>,
    pub changes: ChangesJson,
}

/// 记录种类，声明顺序即全序中的种类序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RecordKind {
    Modified,
    Resized,
    Removed,
    Added,
    AmbiguousGroup,
}

impl RecordKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            RecordKind::Modified => "modified",
            RecordKind::Resized => "resized",
            RecordKind::Removed => "removed",
            RecordKind::Added => "added",
            RecordKind::AmbiguousGroup => "ambiguous_group",
        }
    }
}

/// 记录的键（原始值，未脱敏）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordKey {
    Pad {
        refdes: String,
        pin: String,
    },
    Component {
        refdes: String,
    },
    Geometry {
        shape: &'static str,
        size_nm: Vec<i64>,
        points: Vec<Point>,
        polarity: Option<Polarity>,
    },
    Hole {
        plating: Plating,
        center: Point,
    },
    Slot {
        plating: Plating,
        points: Vec<Point>,
        diameter_nm: Option<i64>,
    },
}

impl RecordKey {
    /// 对象在 tier 下的键：X2 层级且有 X2 键时为焊盘 / 元件键；钻孔孔 / 槽为 (plating, 孔心) /
    /// (plating, 端点, 孔径)；其余为几何键。与 [`super::objects::key_bytes`] 同一取法。
    pub fn of(tier: Tier, obj: &MatchObject, plating: Option<Plating>) -> RecordKey {
        if let (Tier::X2, Some(key)) = (tier, &obj.x2) {
            return match key {
                X2Key::Pad { refdes, pin } => RecordKey::Pad {
                    refdes: refdes.clone(),
                    pin: pin.clone(),
                },
                X2Key::Component { refdes } => RecordKey::Component {
                    refdes: refdes.clone(),
                },
            };
        }
        let geo = &obj.geo;
        let plating = plating.unwrap_or(Plating::Unknown);
        match geo.class {
            GeoClass::Hole => RecordKey::Hole {
                plating,
                center: geo.points.first().copied().unwrap_or(obj.center),
            },
            GeoClass::Slot => RecordKey::Slot {
                plating,
                points: geo.points.clone(),
                diameter_nm: geo.size_nm.first().copied(),
            },
            class => RecordKey::Geometry {
                shape: class_name(class),
                size_nm: geo.size_nm.clone(),
                points: geo.points.clone(),
                polarity: geo.polarity,
            },
        }
    }

    /// 键中的点都在 JSON 安全整数范围内。
    pub fn in_json_range(&self) -> bool {
        match self {
            RecordKey::Pad { .. } | RecordKey::Component { .. } => true,
            RecordKey::Hole { center, .. } => points_in_range(std::slice::from_ref(center)),
            RecordKey::Geometry { points, .. } | RecordKey::Slot { points, .. } => {
                points_in_range(points)
            }
        }
    }
}

/// 几何类别名（与 query 行的 shape 相同）。
fn class_name(class: GeoClass) -> &'static str {
    match class {
        GeoClass::Circle => "circle",
        GeoClass::Stroke => "stroke",
        GeoClass::ArcStroke => "arc_stroke",
        GeoClass::Polygon => "polygon",
        GeoClass::Region => "region",
        GeoClass::Group => "group",
        GeoClass::Hole => "hole",
        GeoClass::Slot => "slot",
    }
}

fn points_in_range(points: &[Point]) -> bool {
    points
        .iter()
        .all(|p| checked_json_int(p.x.0).is_some() && checked_json_int(p.y.0).is_some())
}

/// 记录的分字段变化（原始值）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordChanges {
    pub geometry: Option<GeometryChange>,
    pub aperture: Option<(String, String)>,
    pub transform: Option<(String, String)>,
    pub polarity: Option<(Polarity, Polarity)>,
    pub attributes: Vec<AttrChange>,
    pub inner_attributes: Vec<AttrChange>,
    /// (old, new, uncertain)。
    pub plating: Option<(Plating, Plating, bool)>,
    pub diameter_nm: Option<(Nm, Nm)>,
    pub function: Option<(Option<DrillFunction>, Option<DrillFunction>)>,
}

/// 排序与编号之前的一条记录（原始值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordDraft {
    /// 层对下标；钻孔池为 layer_pairs.len() + {Plated 0, NonPlated 1, Unknown 2}。
    pub scope_rank: usize,
    pub kind: RecordKind,
    pub pair: Option<u32>,
    pub pool: Option<Plating>,
    pub tier: Tier,
    pub key: RecordKey,
    pub key_bytes: Vec<u8>,
    /// 排序用中心：有旧侧对象时为其中心，否则为新侧对象的中心。
    pub center: Point,
    pub old_ref: Option<ObjRef>,
    pub new_ref: Option<ObjRef>,
    pub old_refs: Vec<ObjRef>,
    pub new_refs: Vec<ObjRef>,
    pub old_at: Option<Point>,
    pub new_at: Option<Point>,
    pub delta_nm: Option<Point>,
    pub changes: RecordChanges,
}

/// Option<ObjRef> 的排序键（None 在前）。
fn ref_key(r: &Option<ObjRef>) -> Option<(&str, u64, u32, u64)> {
    r.as_ref().map(ObjRef::order_key)
}

fn refs_key(refs: &[ObjRef]) -> Vec<(&str, u64, u32, u64)> {
    refs.iter().map(ObjRef::order_key).collect()
}

/// 记录全序（见模块文档）。
pub fn sort_records(records: &mut [RecordDraft]) {
    records.sort_by(|a, b| {
        (a.scope_rank, a.kind, &a.key_bytes, a.center.x, a.center.y)
            .cmp(&(b.scope_rank, b.kind, &b.key_bytes, b.center.x, b.center.y))
            .then_with(|| ref_key(&a.old_ref).cmp(&ref_key(&b.old_ref)))
            .then_with(|| ref_key(&a.new_ref).cmp(&ref_key(&b.new_ref)))
            .then_with(|| refs_key(&a.old_refs).cmp(&refs_key(&b.old_refs)))
            .then_with(|| refs_key(&a.new_refs).cmp(&refs_key(&b.new_refs)))
    });
}

/// 全序中第 index 条（从 0 起）的 id。
pub fn record_id(index: usize) -> String {
    format!("chg-{:06}", index + 1)
}

/// SHA-256(key_bytes) 前 8 字节的小写十六进制。
pub fn key_digest(key_bytes: &[u8]) -> String {
    hex8(&Sha256::digest(key_bytes))
}

/// 每个带前缀的层一个脱敏器。
pub(crate) type Redactors = BTreeMap<String, Redactor>;

fn redact_text(redactors: &mut Redactors, r: &ObjRef, value: &str) -> String {
    redactors
        .entry(r.layer.clone())
        .or_default()
        .text(value, Some(&r.span))
}

fn redact_fields(
    redactors: &mut Redactors,
    r: Option<&ObjRef>,
    fields: &Option<Vec<String>>,
) -> Option<Vec<String>> {
    let fields = fields.as_ref()?;
    Some(match r {
        Some(r) => fields
            .iter()
            .map(|f| redact_text(redactors, r, f))
            .collect(),
        None => fields.clone(),
    })
}

fn attrs_json(
    redactors: &mut Redactors,
    old: Option<&ObjRef>,
    new: Option<&ObjRef>,
    changes: &[AttrChange],
) -> Vec<AttrJson> {
    changes
        .iter()
        .map(|c| AttrJson {
            name: match old.or(new) {
                Some(r) => redact_text(redactors, r, &c.name),
                None => c.name.clone(),
            },
            old: redact_fields(redactors, old, &c.old),
            new: redact_fields(redactors, new, &c.new),
            uncertain: c.uncertain,
        })
        .collect()
}

impl RecordDraft {
    /// 键文本所属的行：old_ref、new_ref、old_refs[0]、new_refs[0] 中第一个（脱敏与诊断定位用）。
    pub fn home(&self) -> Option<&ObjRef> {
        self.old_ref
            .as_ref()
            .or(self.new_ref.as_ref())
            .or(self.old_refs.first())
            .or(self.new_refs.first())
    }

    /// 第 index 条（全序中，从 0 起）的输出形式：属性值与键文本经脱敏。
    pub(crate) fn into_json(self, index: usize, redactors: &mut Redactors) -> RecordJson {
        let home = self.home().cloned();
        let mut text = |value: &str| match &home {
            Some(r) => redact_text(redactors, r, value),
            None => value.to_owned(),
        };
        let in_range = self.key.in_json_range();
        let key = match &self.key {
            RecordKey::Pad { refdes, pin } => KeyJson::Pad {
                refdes: text(refdes),
                pin: text(pin),
            },
            RecordKey::Component { refdes } => KeyJson::Component {
                component: text(refdes),
            },
            RecordKey::Geometry {
                shape,
                size_nm,
                points,
                polarity,
            } => KeyJson::Geometry {
                shape,
                size_nm: size_nm.clone(),
                points_nm: in_range.then(|| points.clone()),
                polarity: *polarity,
            },
            RecordKey::Hole { plating, center } => KeyJson::Hole {
                plating: *plating,
                center: in_range.then_some(*center),
            },
            RecordKey::Slot {
                plating,
                points,
                diameter_nm,
            } => KeyJson::Slot {
                plating: *plating,
                points_nm: in_range.then(|| points.clone()),
                diameter_nm: *diameter_nm,
            },
        };
        let c = &self.changes;
        let (old, new) = (self.old_ref.as_ref(), self.new_ref.as_ref());
        let changes = ChangesJson {
            geometry: c.geometry.as_ref().map(|g| GeometryJson {
                class: g.class.clone().map(OldNew::of),
                size_nm: g.size_nm.clone().map(OldNew::of),
                outline_changed: g.outline_changed,
                moved: g.moved,
            }),
            aperture: c.aperture.clone().map(OldNew::of),
            transform: c.transform.clone().map(OldNew::of),
            polarity: c.polarity.map(OldNew::of),
            attributes: attrs_json(redactors, old, new, &c.attributes),
            inner_attributes: attrs_json(redactors, old, new, &c.inner_attributes),
            plating: c.plating.map(|(old, new, uncertain)| PlatingJson {
                old,
                new,
                uncertain,
            }),
            diameter_nm: c.diameter_nm.map(OldNew::of),
            function: c.function.map(|(o, n)| OldNew {
                old: o.map(DrillFunction::as_str),
                new: n.map(DrillFunction::as_str),
            }),
        };
        RecordJson {
            id: record_id(index),
            kind: self.kind.as_str(),
            pair: self.pair,
            pool: self.pool,
            tier: self.tier.as_str(),
            key,
            key_digest: key_digest(&self.key_bytes),
            old_ref: old.map(RefJson::from),
            new_ref: new.map(RefJson::from),
            old_refs: self.old_refs.iter().map(RefJson::from).collect(),
            new_refs: self.new_refs.iter().map(RefJson::from).collect(),
            old_at: self.old_at,
            new_at: self.new_at,
            delta_nm: self.delta_nm,
            changes,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use copperlens_model::board::BoardFile;
    use copperlens_model::source::SourceFileId;

    use super::*;

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    fn obj_ref(layer: &str, object: u64) -> ObjRef {
        ObjRef {
            layer: layer.to_owned(),
            shape: "circle",
            object,
            instance: 0,
            span: Span {
                path: layer.to_owned(),
                byte_start: object,
                byte_end: object,
                line: 1,
                col: 1,
            },
        }
    }

    fn draft(scope_rank: usize, kind: RecordKind, key: &[u8], center: Point) -> RecordDraft {
        RecordDraft {
            scope_rank,
            kind,
            pair: None,
            pool: None,
            tier: Tier::Geometry,
            key: RecordKey::Component {
                refdes: "U1".to_owned(),
            },
            key_bytes: key.to_vec(),
            center,
            old_ref: None,
            new_ref: None,
            old_refs: Vec::new(),
            new_refs: Vec::new(),
            old_at: None,
            new_at: None,
            delta_nm: None,
            changes: RecordChanges::default(),
        }
    }

    #[test]
    fn sort_records_is_a_total_order() {
        let mut with_old = draft(0, RecordKind::Removed, b"a", pt(0, 0));
        with_old.old_ref = Some(obj_ref("old:a.gbr", 2));
        let mut with_old_first = with_old.clone();
        with_old_first.old_ref = Some(obj_ref("old:a.gbr", 1));
        let expected = vec![
            draft(0, RecordKind::Modified, b"z", pt(9, 9)),
            draft(0, RecordKind::Resized, b"a", pt(0, 0)),
            with_old_first.clone(),
            with_old.clone(),
            draft(0, RecordKind::Removed, b"a", pt(0, 1)),
            draft(0, RecordKind::Removed, b"a", pt(1, 0)),
            draft(0, RecordKind::Removed, b"b", pt(0, 0)),
            draft(0, RecordKind::Added, b"a", pt(0, 0)),
            draft(0, RecordKind::AmbiguousGroup, b"a", pt(0, 0)),
            draft(1, RecordKind::Modified, b"a", pt(0, 0)),
        ];
        // 无论输入顺序如何都得到同一顺序
        for rotation in 0..expected.len() {
            let mut records = expected.clone();
            records.rotate_left(rotation);
            records.reverse();
            sort_records(&mut records);
            assert_eq!(records, expected, "rotation {rotation}");
        }
        assert_eq!(record_id(0), "chg-000001");
        assert_eq!(record_id(999_999), "chg-1000000");
    }

    #[test]
    fn key_digest_is_16_lower_hex() {
        let digest = key_digest(b"geo");
        assert_eq!(digest.len(), 16);
        assert!(digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert_ne!(digest, key_digest(b"geo\0"));
        assert_eq!(digest, key_digest(b"geo"));
    }

    fn board(path: &str) -> BoardModel {
        BoardModel {
            files: vec![BoardFile {
                id: SourceFileId(0),
                path: path.to_owned(),
                format: None,
                sha256_hex: "00".repeat(32),
                byte_len: 0,
            }],
            layers: Vec::new(),
            stack_order: copperlens_model::result::ResultValue::Known(Vec::new()),
            job: None,
            uncounted_drills: Vec::new(),
        }
    }

    fn request() -> DiffRequest {
        DiffRequest {
            old: vec![PathBuf::from("a")],
            new: vec![PathBuf::from("b")],
            old_overrides: Vec::new(),
            new_overrides: Vec::new(),
            pairs: Vec::new(),
            align: None,
            limit: 100,
            cursor: None,
        }
    }

    #[test]
    fn fingerprint_covers_align_sides_and_pairs() {
        let (a, b) = (board("a.gbr"), board("b.gbr"));
        let mut req = request();
        let base = diff_fingerprint(&a, &b, &req);
        assert_eq!(base.len(), 16);
        assert_eq!(base, diff_fingerprint(&a, &b, &req));
        // 两侧交换
        assert_ne!(base, diff_fingerprint(&b, &a, &req));
        // align 0 与 None 不同
        req.align = Some((Nm(0), Nm(0)));
        let zero = diff_fingerprint(&a, &b, &req);
        assert_ne!(base, zero);
        req.align = Some((Nm(1), Nm(0)));
        assert_ne!(zero, diff_fingerprint(&a, &b, &req));
        // limit 与游标不参与
        let mut paged = request();
        paged.limit = 1;
        paged.cursor = Some("c1.0000000000000001.0000000000000000".to_owned());
        assert_eq!(base, diff_fingerprint(&a, &b, &paged));
        // --pair 参与，顺序无关
        let mut paired = request();
        paired.pairs = vec![("x".into(), "y".into()), ("p".into(), "q".into())];
        let one = diff_fingerprint(&a, &b, &paired);
        assert_ne!(base, one);
        paired.pairs.reverse();
        assert_eq!(one, diff_fingerprint(&a, &b, &paired));
    }

    #[test]
    fn attribute_change_names_are_redacted() {
        let change = |name: &str| AttrChange {
            name: name.to_owned(),
            old: Some(vec!["1".to_owned()]),
            new: None,
            uncertain: false,
        };
        let old = obj_ref("a.drl", 1);
        let mut redactors = Redactors::new();
        let json = attrs_json(
            &mut redactors,
            Some(&old),
            None,
            &[change("C:\\Users\\placeholder")],
        );
        assert_eq!(json[0].name, "<redacted>");
        let redactor = redactors.remove("a.drl").expect("a.drl 的脱敏器");
        assert!(redactor.diagnostic("a.drl").is_some());
        // 合法名称原样
        let mut redactors = Redactors::new();
        let json = attrs_json(&mut redactors, Some(&old), None, &[change(".N")]);
        assert_eq!(json[0].name, ".N");
        let redactor = redactors.remove("a.drl").expect("a.drl 的脱敏器");
        assert!(redactor.diagnostic("a.drl").is_none());
    }
}
