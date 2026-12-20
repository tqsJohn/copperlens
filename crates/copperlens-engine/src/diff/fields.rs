//! 字段比较：已匹配对象的分字段比较、原点偏移检测与 .SameCoordinates 一致性提示。所有者：TASK-010
//!
//! [`classify`]（UD-09 / UD-06 / UD-05 B / UD-05a）：
//!
//! - 走线 / 圆弧 / region（两侧 kind 都属于 {Draw, Arc, Region}）只比较属性面。它们没有 X2 键、只在
//!   几何轮匹配，命中即 class / size / polarity / extra 相同、各点在 tol 内、transform 为 None，
//!   故 geometry / aperture / transform / polarity 恒为 None；几何变化只体现为 removed + added 与
//!   层 XOR（逐 net XOR 见 ISS-20261220-016），属性变化（如只改 .N）体现为只含 attributes /
//!   inner_attributes 的 Modified；D 码不同只计 aperture_code_only；
//! - 其余对象（flash，及两侧种类不一致的几何轮配对，例如矩形光圈 flash 与零长度走线都生成
//!   Polygon）逐字段比较：
//!   - geometry：class、size_nm；outline_changed = extra 不同，或点列平移到首点后有一点任一坐标差
//!     超过 2·tol（矩形 / 多边形光圈的轮廓没有 size_nm，只能由相对点列看出；两侧各点的量化误差都
//!     不超过 tol，相对坐标误差不超过 2·tol）；moved 只在 X2 层级判定：(new.center − align) 与 old.center
//!     任一坐标差 > tol（几何层级位置是键的一部分，moved 恒为 false）；
//!   - aperture：两侧都有 D 码且规范几何（class、size_nm、outline）不同 → (D<old>, D<new>)；规范几何
//!     相同而只有 D 码不同不算修改，只计 aperture_code_only；
//!   - transform：只对 Group 比较 geom 已规范化的 GroupKey.transform（DD-23，%LS1.0 与恒等相等），
//!     文本 `mirror=<none|x|y|xy>,rotation=<deg>,scale=<s>`；
//!   - polarity：Dark / Clear 不同；
//! - 属性面：attributes 按 [`attribute_changes`] 比较（X2 层级用 old 的 X2 键，几何层级无键，与
//!   matcher 的 [`super::objects::same_attributes`] 同一判定）；inner_attributes 比较块 flash 内
//!   对象自身的 TO（DD-25，非块对象两侧为空）。
//!
//! 任一字段非空 → Modified（old_at = old.center，new_at = new.center，delta_nm = new_at − old_at，
//! 不减 align、原样报告），否则 Unchanged。
//!
//! 原点偏移（UD-08 / DD-17）：[`detect_origin_offset`] 取 X2 层级、键 1:1 唯一配对的焊盘 / 元件
//! 位移的众数；阈值（实现裁量）为众数 ≠ (0, 0)、support ≥ 2 且 2·support > total。只发
//! diff_origin_offset_suspected 提示 `--align`，不填 chosen、不自动应用（自动应用会吃掉真实的
//! 整体移动）。只检测平移，镜像 / 旋转对齐见 ISS-20261220-018。

use std::collections::BTreeMap;

use copperlens_geom::expand::ItemKind;
use copperlens_model::attrs::FileAttribute;
use copperlens_model::decimal::Decimal;
use copperlens_model::diag::{Candidate, Confidence, ConsequenceValue, Diagnostic, DiffCode};
use copperlens_model::graphics::{ApertureTransform, Mirror, Polarity};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::Span;

use super::matcher::Tier;
use super::objects::{attribute_changes, AttrChange, GeoKey, MatchObject};
use crate::inspect::pii;
use crate::x2::AttrMap;

/// 几何字段的变化：class / size_nm 为 (old, new)；class 文本与 query 行的 shape 相同。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometryChange {
    pub class: Option<(String, String)>,
    pub size_nm: Option<(Vec<i64>, Vec<i64>)>,
    pub outline_changed: bool,
    pub moved: bool,
}

/// 分字段的变化（每个字段为 (old, new)；未变为 None / 空）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChanges {
    pub geometry: Option<GeometryChange>,
    /// ("D10", "D11")。
    pub aperture: Option<(String, String)>,
    pub transform: Option<(String, String)>,
    pub polarity: Option<(Polarity, Polarity)>,
    pub attributes: Vec<AttrChange>,
    pub inner_attributes: Vec<AttrChange>,
}

impl FieldChanges {
    fn is_empty(&self) -> bool {
        self.geometry.is_none()
            && self.aperture.is_none()
            && self.transform.is_none()
            && self.polarity.is_none()
            && self.attributes.is_empty()
            && self.inner_attributes.is_empty()
    }
}

/// 一个匹配对的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classified {
    /// aperture_code_only：两侧都有 D 码且不同（几何与属性都相同）。
    Unchanged { aperture_code_only: bool },
    /// changes 装箱：FieldChanges 远大于 Unchanged（clippy::large_enum_variant）。
    Modified {
        changes: Box<FieldChanges>,
        old_at: Point,
        new_at: Point,
        delta_nm: Point,
    },
}

/// 比较一个匹配对（规则见模块文档）。tier 为该对的匹配层级（`Matched.tier`），tol_nm 与 align
/// 与匹配时相同。
pub fn classify(
    old: &MatchObject,
    new: &MatchObject,
    tier: Tier,
    tol_nm: i64,
    align: Point,
) -> Classified {
    let key = match tier {
        Tier::X2 => old.x2.as_ref(),
        Tier::Geometry => None,
    };
    let empty = AttrMap::new();
    let mut changes = FieldChanges {
        geometry: None,
        aperture: None,
        transform: None,
        polarity: None,
        attributes: attribute_changes(
            &old.attrs,
            &old.undecodable,
            &new.attrs,
            &new.undecodable,
            key,
        ),
        inner_attributes: attribute_changes(
            old.inner_attrs.as_ref().unwrap_or(&empty),
            &old.inner_undecodable,
            new.inner_attrs.as_ref().unwrap_or(&empty),
            &new.inner_undecodable,
            None,
        ),
    };
    if !(is_track_like(old.kind) && is_track_like(new.kind)) {
        compare_geometry(&mut changes, old, new, tier, tol_nm, align);
    }
    if changes.is_empty() {
        let aperture_code_only =
            matches!((old.aperture, new.aperture), (Some(o), Some(n)) if o != n);
        return Classified::Unchanged { aperture_code_only };
    }
    // 饱和只在坐标超过 ±2^62 nm 时发生，此时输出阶段的 JSON 安全整数检查已先阻断
    Classified::Modified {
        changes: Box::new(changes),
        old_at: old.center,
        new_at: new.center,
        delta_nm: Point {
            x: Nm(new.center.x.0.saturating_sub(old.center.x.0)),
            y: Nm(new.center.y.0.saturating_sub(old.center.y.0)),
        },
    }
}

/// 走线 / 圆弧 / region（UD-05 B + UD-05a：几何命中后只比较属性面）。
fn is_track_like(kind: Option<ItemKind>) -> bool {
    matches!(
        kind,
        Some(ItemKind::Draw | ItemKind::Arc | ItemKind::Region)
    )
}

/// 填写 geometry / aperture / transform / polarity。
fn compare_geometry(
    changes: &mut FieldChanges,
    old: &MatchObject,
    new: &MatchObject,
    tier: Tier,
    tol_nm: i64,
    align: Point,
) {
    let (o, n) = (&old.geo, &new.geo);
    let class = (o.class != n.class).then(|| (old.r.shape.to_owned(), new.r.shape.to_owned()));
    let size_nm = (o.size_nm != n.size_nm).then(|| (o.size_nm.clone(), n.size_nm.clone()));
    let outline_changed = !same_outline(o, n, tol_nm);
    let moved = tier == Tier::X2 && moved(old.center, new.center, align, tol_nm);
    let reshaped = class.is_some() || size_nm.is_some() || outline_changed;
    if reshaped || moved {
        changes.geometry = Some(GeometryChange {
            class,
            size_nm,
            outline_changed,
            moved,
        });
    }
    if let (true, Some(a), Some(b)) = (reshaped, old.aperture, new.aperture) {
        changes.aperture = Some((format!("D{}", a.0), format!("D{}", b.0)));
    }
    if let (Some(a), Some(b)) = (o.transform, n.transform) {
        if a != b {
            changes.transform = Some((transform_text(&a), transform_text(&b)));
        }
    }
    if let (Some(a), Some(b)) = (o.polarity, n.polarity) {
        if a != b {
            changes.polarity = Some((a, b));
        }
    }
}

/// extra 相同，且点列平移到各自首点后逐点两坐标差都 ≤ 2·tol（i128，不溢出）。
fn same_outline(a: &GeoKey, b: &GeoKey, tol_nm: i64) -> bool {
    let bound = 2 * i128::from(tol_nm.max(0));
    let relative = |key: &GeoKey, p: &Point| {
        let first = key.points.first().copied().unwrap_or_default();
        (
            i128::from(p.x.0) - i128::from(first.x.0),
            i128::from(p.y.0) - i128::from(first.y.0),
        )
    };
    a.extra == b.extra
        && a.points.len() == b.points.len()
        && a.points.iter().zip(&b.points).all(|(p, q)| {
            let ((px, py), (qx, qy)) = (relative(a, p), relative(b, q));
            (px - qx).abs() <= bound && (py - qy).abs() <= bound
        })
}

/// (new − align) 与 old 任一坐标差 > tol（i128，不溢出）。
fn moved(old: Point, new: Point, align: Point, tol_nm: i64) -> bool {
    let off = |o: Nm, n: Nm, a: Nm| (i128::from(n.0) - i128::from(a.0) - i128::from(o.0)).abs();
    let tol = i128::from(tol_nm.max(0));
    off(old.x, new.x, align.x) > tol || off(old.y, new.y, align.y) > tol
}

/// `mirror=<none|x|y|xy>,rotation=<deg>,scale=<s>`（规范形式下 mirror 只为 none / x）。
fn transform_text(t: &ApertureTransform) -> String {
    let mirror = match t.mirror {
        Mirror::None => "none",
        Mirror::X => "x",
        Mirror::Y => "y",
        Mirror::XY => "xy",
    };
    format!(
        "mirror={mirror},rotation={},scale={}",
        decimal_text(t.rotation_deg),
        decimal_text(t.scale)
    )
}

/// Decimal 的十进制文本（按表示输出，不补也不去尾随零）。
fn decimal_text(d: Decimal) -> String {
    let sign = if d.mantissa < 0 { "-" } else { "" };
    let digits = d.mantissa.unsigned_abs().to_string();
    let scale = d.scale as usize;
    if scale == 0 {
        return format!("{sign}{digits}");
    }
    let padded = format!("{digits:0>width$}", width = scale + 1);
    let (int, frac) = padded.split_at(padded.len() - scale);
    format!("{sign}{int}.{frac}")
}

/// 原点偏移的众数：(dx, dy) 被 support 个、共 total 个唯一键对象支持。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetSuspicion {
    pub dx: i64,
    pub dy: i64,
    pub support: u64,
    pub total: u64,
}

/// 原点偏移检测（见模块文档）。deltas 为全部 Gerber 层对中 X2 层级、键 1:1 唯一配对的 Pad /
/// Component 对象的 (new.center − align) − old.center。众数并列时取 (dx, dy) 最小者；返回 Some
/// 要求 2·support > total，此时众数必唯一。
pub fn detect_origin_offset(deltas: &[Point]) -> Option<OffsetSuspicion> {
    let mut counts: BTreeMap<Point, u64> = BTreeMap::new();
    for d in deltas {
        *counts.entry(*d).or_default() += 1;
    }
    // 升序遍历、只在严格更多时替换：并列取最小
    let (mode, support) = counts
        .into_iter()
        .fold(None, |best: Option<(Point, u64)>, (p, n)| match best {
            Some((_, m)) if m >= n => best,
            _ => Some((p, n)),
        })?;
    let total = deltas.len() as u64;
    (mode != Point::default() && support >= 2 && support.saturating_mul(2) > total).then_some(
        OffsetSuspicion {
            dx: mode.x.0,
            dy: mode.y.0,
            support,
            total,
        },
    )
}

/// diff_origin_offset_suspected（warning）：候选 align，不填 chosen、不给 resolve_with
/// （ResolveArg.mcp 只能是数组），不改变任何匹配结果。
pub fn offset_diagnostic(s: &OffsetSuspicion, span: Span) -> Diagnostic {
    let align = format!("{},{}", s.dx, s.dy);
    let consequence = [("support", s.support), ("total", s.total)]
        .into_iter()
        .filter_map(|(name, v)| {
            let v = ConsequenceValue::int(i64::try_from(v).ok()?)?;
            Some((name.to_owned(), v))
        })
        .collect();
    Diagnostic::new(
        DiffCode::OriginOffsetSuspected,
        format!(
            "{} of {} uniquely keyed X2 pads moved by ({}, {}) nm; if the origins differ, rerun \
             with --align {align}",
            s.support, s.total, s.dx, s.dy
        ),
    )
    .with_span(span)
    .with_candidates([Candidate {
        interpretation: BTreeMap::from([("align".to_owned(), align)]),
        evidence: Vec::new(),
        consequence,
        confidence: Confidence::Medium,
        recommended: false,
    }])
}

/// 两侧都有 .SameCoordinates（各取第一个）且字段 0（ident，缺失视为无 ident）不同 →
/// diff_same_coordinates_mismatch（info，span = 新侧文件开头）。path 为带侧前缀的层 path；
/// ident 原文经 pii 脱敏后写入 message。
pub fn same_coordinates_check(
    old_path: &str,
    old_attrs: &[FileAttribute],
    new_path: &str,
    new_attrs: &[FileAttribute],
) -> Option<Diagnostic> {
    let ident = |attrs: &[FileAttribute]| {
        attrs
            .iter()
            .find(|a| a.name == ".SameCoordinates")
            .map(|a| a.fields.first().cloned())
    };
    let (old, new) = (ident(old_attrs)?, ident(new_attrs)?);
    if old == new {
        return None;
    }
    let text = |ident: Option<String>| match ident {
        None => "without an identifier".to_owned(),
        Some(value) => format!("\"{}\"", pii::redact(&value).unwrap_or(value)),
    };
    Some(
        Diagnostic::new(
            DiffCode::SameCoordinatesMismatch,
            format!(
                "{old_path} declares .SameCoordinates {} but {new_path} declares .SameCoordinates \
                 {}; the two revisions may not share one coordinate origin",
                text(old),
                text(new)
            ),
        )
        .with_span(Span {
            path: new_path.to_owned(),
            byte_start: 0,
            byte_end: 0,
            line: 1,
            col: 1,
        }),
    )
}
