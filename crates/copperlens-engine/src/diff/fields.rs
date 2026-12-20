//! 字段比较：已匹配对象的分字段比较与原点偏移检测。所有者：TASK-010
//!
//! 红灯阶段的接口桩。

use copperlens_model::attrs::FileAttribute;
use copperlens_model::diag::{Diagnostic, DiffCode};
use copperlens_model::graphics::Polarity;
use copperlens_model::nm::Point;
use copperlens_model::source::Span;

use super::matcher::Tier;
use super::objects::{AttrChange, MatchObject};

/// 几何字段的变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometryChange {
    pub class: Option<(String, String)>,
    pub size_nm: Option<(Vec<i64>, Vec<i64>)>,
    pub outline_changed: bool,
    pub moved: bool,
}

/// 分字段的变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChanges {
    pub geometry: Option<GeometryChange>,
    pub aperture: Option<(String, String)>,
    pub transform: Option<(String, String)>,
    pub polarity: Option<(Polarity, Polarity)>,
    pub attributes: Vec<AttrChange>,
    pub inner_attributes: Vec<AttrChange>,
}

/// 一个匹配对的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classified {
    Unchanged {
        aperture_code_only: bool,
    },
    Modified {
        changes: FieldChanges,
        old_at: Point,
        new_at: Point,
        delta_nm: Point,
    },
}

/// 比较一个匹配对。
pub fn classify(
    _old: &MatchObject,
    _new: &MatchObject,
    _tier: Tier,
    _tol_nm: i64,
    _align: Point,
) -> Classified {
    Classified::Unchanged {
        aperture_code_only: false,
    }
}

/// 原点偏移的众数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetSuspicion {
    pub dx: i64,
    pub dy: i64,
    pub support: u64,
    pub total: u64,
}

/// 原点偏移检测。
pub fn detect_origin_offset(_deltas: &[Point]) -> Option<OffsetSuspicion> {
    None
}

/// diff_origin_offset_suspected。
pub fn offset_diagnostic(_s: &OffsetSuspicion, _span: Span) -> Diagnostic {
    Diagnostic::new(DiffCode::OriginOffsetSuspected, "")
}

/// diff_same_coordinates_mismatch。
pub fn same_coordinates_check(
    _old_path: &str,
    _old_attrs: &[FileAttribute],
    _new_path: &str,
    _new_attrs: &[FileAttribute],
) -> Option<Diagnostic> {
    None
}
