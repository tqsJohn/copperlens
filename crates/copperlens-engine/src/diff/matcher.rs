//! 对象匹配：按 X2 键或精确几何匹配两侧对象，无法一对一的对象成为歧义组。所有者：TASK-009
//!
//! 规则（UD-04 / UD-05 / UD-05a / UD-06 / UD-07 / UD-08）：
//!
//! 1. 层级：两侧都至少有一个带对象级 X2 的对象 → X2；只一侧有 → Geometry + diff_x2_asymmetric；
//!    都没有 → Geometry；
//! 2. 新侧几何键的点先减去 align（溢出 → arithmetic_overflow）；
//! 3. X2 轮（层级为 X2 时）：有 X2 键的对象按键分组；组内先消去“几何键、钻孔孔径与属性都相同”的
//!    对，再消去几何键与钻孔孔径相同的对（各按 ObjRef 序配对）；剩 (1, 1) → matched，只剩一侧 →
//!    removed / added，其余 → 歧义组 + diff_match_ambiguous；
//! 4. 几何轮：其余对象（每个对象只参与一次）按几何键完全相同分组，同样两遍消去（钻孔孔径不进
//!    分组键，但两遍都要求孔径相等：同孔心不同孔径的孔不按 ObjRef 序硬配）；剩余对象按结构
//!    （[`structure_bytes`]：class、size 个数、polarity、transform、extra 的结构部分与点数，不含
//!    size 数值与 Group 部件数值）相同、且 [`geo_within`]（直接尺寸 ≤ S·size_tol、Group 部件
//!    ≤ 2·S·size_tol、每个点两坐标差 ≤ 该点的容差上界：直接坐标 tol，圆弧圆心 2·tol，光圈派生点
//!    tol + 2·S·size_tol）建候选二部图，连通分量 (1, 1) → matched，
//!    只有一侧 → removed / added，其余 → 歧义组。几何键的点序规范化（Stroke 端点排序、Polygon
//!    最小顶点旋转）在量化之后进行，tol 内扰动可能改变顺序，故候选边对等价顺序试配：Stroke 两种
//!    端点顺序、Polygon 全部循环旋转；分桶锚点取与顺序无关的 (min x, min y)；
//! 5. 每侧各自：同一 Pad 键的对象 .N 集合不一致、同一 Component 键的对象多于 1 个 →
//!    diff_attr_inconsistent（该组照常匹配）。
//!
//! 属性相同 = [`same_attributes`]（attrs 按组的 X2 键、inner_attrs 无键都没有 AttrChange），与
//! 字段比较同一判定；先配属性相同的对，避免配对顺序造成虚假的属性 modified（UD-05a）。不做最优
//! 分配，也不按距离挑选候选（locked 3）：多对多一律整组歧义。
//!
//! 容差（UD-08）：tol = ½·LSB_old + ½·LSB_new + 两侧 nm 舍入各 ½，向上取整到 nm。圆弧圆心
//! （ArcStroke 的 points[2]、region 圆弧段的 center）是推导量（量化起点 + 量化 I/J），两侧差可达
//! LSB_o + LSB_n + 2，按 tol_center = 2·tol 比较（DD-COR4，推导见 [`super::objects::PointKind`]）。
//!
//! 光圈尺寸容差（DD-MAT3）：size_tolerance_nm = match_tolerance_nm(ap_lsb_o, ap_lsb_n)，ap_lsb 见
//! [`aperture_lsb`]（AD 长度型参数打印小数位与 FS 小数位取细者）。S = ⌈max(1, |LS scale|)⌉（两侧取
//! max，取法见 [`super::objects::SizeClass`]）。直接尺寸（Circle 直径、Stroke / ArcStroke 线宽）按
//! S·size_tol；光圈派生点（flash 的 Polygon 顶点、长圆 flash 的 Stroke 端点、矩形笔扫出的 Polygon
//! 顶点）按 tol + 2·S·size_tol；Group 部件的 size 与局部点按 2·S·size_tol，at 按 tol。
//! size_tolerance_nm 不可得（单位、格式或几何 Blocked）或 S 不可得（实际 scale ≠ 1 而拿不到）时，
//! 这些量精确比较，派生点退化为 tol。精确键（geo_bytes / key_bytes / key_digest）不变。

use std::collections::BTreeMap;

use copperlens_model::aperture::{ApertureDef, ApertureHole};
use copperlens_model::decimal::nm_per_unit;
use copperlens_model::decimal::Decimal;
use copperlens_model::diag::{
    Candidate, CommonCode, Confidence, Diagnostic, DiffCode, DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::graphics::GerberDoc;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::Span;

use super::objects::{
    geo_bytes, geo_within, key_bytes, pair_scale, point_bound, same_attributes, structure_bytes,
    GeoKey, MatchObject, PointKind, X2Key,
};
use super::side::Side;
use crate::x2::net_values;

/// 匹配层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    X2,
    Geometry,
}

impl Tier {
    /// "x2" / "geometry"。
    pub const fn as_str(self) -> &'static str {
        match self {
            Tier::X2 => "x2",
            Tier::Geometry => "geometry",
        }
    }
}

/// 坐标的最小可表示步长：unit_nm / 10^dec_digits（nm）；Exact 为 0（坐标无量化误差）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lsb {
    Known { unit_nm: i64, dec_digits: u8 },
    Exact,
}

impl Lsb {
    /// (u, d)：LSB = u / 10^d；Exact 为 (0, 0)。
    fn parts(self) -> (i128, u32) {
        match self {
            Lsb::Known {
                unit_nm,
                dec_digits,
            } => (i128::from(unit_nm), u32::from(dec_digits)),
            Lsb::Exact => (0, 0),
        }
    }
}

/// 匹配容差（nm）：⌈(u_o·10^{d_n} + u_n·10^{d_o}) / (2·10^{d_o+d_n})⌉ + 1（Exact 项为 0；+1 为两侧
/// nm 舍入各 ½）。i128 运算溢出时为 None。
pub fn match_tolerance_nm(old: Lsb, new: Lsb) -> Option<i64> {
    let ((uo, d_o), (un, d_n)) = (old.parts(), new.parts());
    let (po, pn) = (10i128.checked_pow(d_o)?, 10i128.checked_pow(d_n)?);
    let num = uo.checked_mul(pn)?.checked_add(un.checked_mul(po)?)?;
    let den = po.checked_mul(pn)?.checked_mul(2)?;
    let ceil = num.div_euclid(den) + i128::from(num.rem_euclid(den) != 0);
    i64::try_from(ceil.checked_add(1)?).ok()
}

/// Gerber 层的 LSB：Known{单位 nm，坐标格式小数位}；format 或 units 为 Blocked 时 None。
pub fn gerber_lsb(doc: &GerberDoc) -> Option<Lsb> {
    let format = doc.format.known()?;
    let unit = doc.units.known()?;
    Some(Lsb::Known {
        unit_nm: i64::try_from(nm_per_unit(*unit)).ok()?,
        dec_digits: format.dec_digits,
    })
}

/// 光圈尺寸的 LSB（DD-MAT3）：Known{单位 nm，D_ap}，D_ap = max(该层所有 AD 长度型参数打印
/// 小数位的最大值, FS 小数位)。长度型参数：C / R / O 的尺寸、P 的外径、标准光圈的孔、宏调用的
/// 全部实参（P 的顶点数与旋转、%AM 宏体内的常量不计）；块光圈没有长度参数。没有长度型参数时
/// D_ap = FS 小数位（FS 下限防止导出器省略尾随零时 LSB 过粗而漏报）。format、units 或 geometry
/// 为 Blocked 时 None。
pub fn aperture_lsb(doc: &GerberDoc) -> Option<Lsb> {
    let format = doc.format.known()?;
    let unit = doc.units.known()?;
    let stream = doc.geometry.known()?;
    let hole = |h: &Option<ApertureHole>| -> Vec<Decimal> {
        match h {
            None => Vec::new(),
            Some(ApertureHole::Round { diameter }) => vec![*diameter],
            Some(ApertureHole::Rect { x, y }) => vec![*x, *y],
        }
    };
    let digits = stream
        .apertures
        .values()
        .flat_map(|entry| match &entry.def {
            ApertureDef::Circle { diameter, hole: h } => [vec![*diameter], hole(h)].concat(),
            ApertureDef::Rect { x, y, hole: h } | ApertureDef::Obround { x, y, hole: h } => {
                [vec![*x, *y], hole(h)].concat()
            }
            ApertureDef::Polygon {
                outer_diameter,
                hole: h,
                ..
            } => [vec![*outer_diameter], hole(h)].concat(),
            ApertureDef::Macro { params, .. } => params.clone(),
            ApertureDef::Block { .. } => Vec::new(),
        })
        .map(|d| d.scale)
        .fold(u32::from(format.dec_digits), u32::max);
    Some(Lsb::Known {
        unit_nm: i64::try_from(nm_per_unit(*unit)).ok()?,
        dec_digits: u8::try_from(digits).ok()?,
    })
}

/// 一个层对的容差：point_nm 为 match_tolerance_nm，size_nm 为 size_tolerance_nm（None → 直接
/// 尺寸、光圈派生点的尺寸分量与 Group 部件精确比较）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tolerance {
    pub point_nm: i64,
    pub size_nm: Option<i64>,
}

/// 两个 LSB 中较大者：Exact 最小；Known 之间比较 u_a·10^{d_b} 与 u_b·10^{d_a}（相等取 a）。
/// i128 运算溢出时为 None。
pub fn lsb_max(a: Lsb, b: Lsb) -> Option<Lsb> {
    match (a, b) {
        (Lsb::Exact, _) => Some(b),
        (_, Lsb::Exact) => Some(a),
        _ => {
            let ((ua, da), (ub, db)) = (a.parts(), b.parts());
            let lhs = ua.checked_mul(10i128.checked_pow(db)?)?;
            let rhs = ub.checked_mul(10i128.checked_pow(da)?)?;
            Some(if rhs > lhs { b } else { a })
        }
    }
}

/// 一个层对的匹配输入。tol_nm ≥ 0；size_tol_nm 为光圈尺寸容差（钻孔池为 None）；old_path /
/// new_path 为带侧前缀的层 path（诊断 span 用）。
#[derive(Debug, Clone, Copy)]
pub struct MatchInput<'a> {
    pub old: &'a [MatchObject],
    pub new: &'a [MatchObject],
    pub tol_nm: i64,
    pub size_tol_nm: Option<i64>,
    pub align: Point,
    pub old_path: &'a str,
    pub new_path: &'a str,
}

/// 一对匹配上的对象（下标分别指向 MatchInput.old / new）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matched {
    pub old: usize,
    pub new: usize,
    pub tier: Tier,
}

/// 一个歧义组。key 为代表对象的 [`key_bytes`]：代表对象 = 组内 old 对象中按 ObjRef 序最小者
/// （old 为空时取 new 中最小者）；old / new 按 ObjRef 序排列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousGroup {
    pub tier: Tier,
    pub key: Vec<u8>,
    pub old: Vec<usize>,
    pub new: Vec<usize>,
}

/// 一个层对的匹配结果：tier 为层对层级；matched 按 (old, new)、removed / added 按下标排列，
/// ambiguous 按产生顺序（X2 轮按键序，几何轮按几何键序与分量序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchOutcome {
    pub tier: Tier,
    pub matched: Vec<Matched>,
    pub removed: Vec<(usize, Tier)>,
    pub added: Vec<(usize, Tier)>,
    pub ambiguous: Vec<AmbiguousGroup>,
    pub diagnostics: Vec<Diagnostic>,
}

/// 匹配一个层对（规则见模块文档）。新侧 align 平移溢出时返回 arithmetic_overflow 诊断（装箱：
/// Diagnostic 超过 clippy::result_large_err 的 Err 大小上限，同 `identify::claim_from_job`）。
pub fn match_objects(input: &MatchInput) -> Result<MatchOutcome, Box<Diagnostic>> {
    let has_x2 = |objects: &[MatchObject]| objects.iter().any(|o| o.has_object_x2);
    let (old_x2, new_x2) = (has_x2(input.old), has_x2(input.new));
    let tier = if old_x2 && new_x2 {
        Tier::X2
    } else {
        Tier::Geometry
    };
    let mut m = Matcher {
        input,
        new_geo: aligned(input.new, input.align)?,
        outcome: MatchOutcome {
            tier,
            matched: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
            ambiguous: Vec::new(),
            diagnostics: Vec::new(),
        },
    };
    if old_x2 != new_x2 {
        m.outcome.diagnostics.push(asymmetric(input, old_x2));
    }
    for (side, objects) in [(Side::Old, input.old), (Side::New, input.new)] {
        m.outcome.diagnostics.extend(inconsistent(side, objects));
    }

    let mut keyed: BTreeMap<&X2Key, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
    let mut rest: (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    for (i, o) in input.old.iter().enumerate() {
        match (tier, &o.x2) {
            (Tier::X2, Some(key)) => keyed.entry(key).or_default().0.push(i),
            _ => rest.0.push(i),
        }
    }
    for (i, o) in input.new.iter().enumerate() {
        match (tier, &o.x2) {
            (Tier::X2, Some(key)) => keyed.entry(key).or_default().1.push(i),
            _ => rest.1.push(i),
        }
    }
    for (key, (olds, news)) in keyed {
        let (olds, news) = m.cancel(Tier::X2, Some(key), olds, news);
        m.settle(Tier::X2, olds, news);
    }
    m.geometry_round(rest.0, rest.1);

    let mut outcome = m.outcome;
    outcome.matched.sort_by_key(|p| (p.old, p.new));
    outcome.removed.sort_unstable();
    outcome.added.sort_unstable();
    Ok(outcome)
}

/// 新侧几何键减去 align。
fn aligned(objects: &[MatchObject], align: Point) -> Result<Vec<GeoKey>, Box<Diagnostic>> {
    objects
        .iter()
        .map(|o| {
            let mut geo = o.geo.clone();
            for p in &mut geo.points {
                let shifted =
                    p.x.0
                        .checked_sub(align.x.0)
                        .zip(p.y.0.checked_sub(align.y.0));
                let Some((x, y)) = shifted else {
                    return Err(Box::new(
                        Diagnostic::new(
                            CommonCode::ArithmeticOverflow,
                            format!(
                                "applying align to {} overflows the coordinate range",
                                o.r.label()
                            ),
                        )
                        .with_span(o.r.span.clone()),
                    ));
                };
                *p = Point { x: Nm(x), y: Nm(y) };
            }
            Ok(geo)
        })
        .collect()
}

/// 文件开头的 span。
fn file_span(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

/// diff_x2_asymmetric：span 为无对象级 X2 一侧的文件开头。
fn asymmetric(input: &MatchInput, old_has_x2: bool) -> Diagnostic {
    let (with, without) = if old_has_x2 {
        (("old", input.old_path), input.new_path)
    } else {
        (("new", input.new_path), input.old_path)
    };
    Diagnostic::new(
        DiffCode::X2Asymmetric,
        format!(
            "only the {} revision ({}) has object-level X2 attributes (.N / .P / .C); {} has none, \
             so this layer pair is matched by exact geometry",
            with.0, with.1, without
        ),
    )
    .with_span(file_span(without))
}

/// 前 DIAG_OUTPUTS_LISTED_MAX 项以 ", " 连接，超出时追加 " and N more"。
fn capped_list(items: impl ExactSizeIterator<Item = String>) -> String {
    let total = items.len();
    let mut text = items
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .collect::<Vec<_>>()
        .join(", ");
    if total > DIAG_OUTPUTS_LISTED_MAX {
        text.push_str(&format!(" and {} more", total - DIAG_OUTPUTS_LISTED_MAX));
    }
    text
}

/// 一侧的 diff_attr_inconsistent：同一 Pad 键的 .N 集合不一致；同一 Component 键多于 1 个对象。
fn inconsistent(side: Side, objects: &[MatchObject]) -> Vec<Diagnostic> {
    let mut groups: BTreeMap<&X2Key, Vec<&MatchObject>> = BTreeMap::new();
    for o in objects {
        if let Some(key) = &o.x2 {
            groups.entry(key).or_default().push(o);
        }
    }
    groups
        .into_iter()
        .filter_map(|(key, mut members)| {
            let reason = match key {
                X2Key::Pad { .. } => {
                    let mut nets: Vec<Vec<&str>> = members
                        .iter()
                        .map(|o| {
                            let mut net: Vec<&str> =
                                net_values(&o.attrs).iter().map(String::as_str).collect();
                            net.sort_unstable();
                            net.dedup();
                            net
                        })
                        .collect();
                    nets.sort_unstable();
                    nets.dedup();
                    (nets.len() > 1)
                        .then_some("share one pad key (.P) but have different nets (.N)")
                }
                X2Key::Component { .. } => (members.len() > 1)
                    .then_some("are ComponentMain flashes with the same component reference (.C)"),
            }?;
            members.sort_by(|a, b| a.r.order_key().cmp(&b.r.order_key()));
            let list = capped_list(members.iter().map(|o| o.r.label()));
            Some(
                Diagnostic::new(
                    DiffCode::AttrInconsistent,
                    format!(
                        "in the {} revision, {} objects {reason}: {list}",
                        side.name(),
                        members.len()
                    ),
                )
                .with_span(members[0].r.span.clone()),
            )
        })
        .collect()
}

struct Matcher<'a> {
    input: &'a MatchInput<'a>,
    /// 新侧减去 align 后的几何键（与 input.new 下标对齐）。
    new_geo: Vec<GeoKey>,
    outcome: MatchOutcome,
}

impl Matcher<'_> {
    fn old_obj(&self, i: usize) -> &MatchObject {
        &self.input.old[i]
    }

    fn new_obj(&self, j: usize) -> &MatchObject {
        &self.input.new[j]
    }

    fn by_ref_order(&self, side: Side, ids: &mut [usize]) {
        let objects = match side {
            Side::Old => self.input.old,
            Side::New => self.input.new,
        };
        ids.sort_by(|&a, &b| objects[a].r.order_key().cmp(&objects[b].r.order_key()));
    }

    /// 两遍消去：先配几何键、钻孔孔径与属性都相同的对，再配几何键与钻孔孔径相同的对；返回剩余
    /// 对象（按 ObjRef 序）。
    fn cancel(
        &mut self,
        tier: Tier,
        key: Option<&X2Key>,
        mut olds: Vec<usize>,
        mut news: Vec<usize>,
    ) -> (Vec<usize>, Vec<usize>) {
        self.by_ref_order(Side::Old, &mut olds);
        self.by_ref_order(Side::New, &mut news);
        let (olds, news) = self.cancel_pass(tier, olds, news, |m, i, j| {
            m.old_obj(i).geo == m.new_geo[j]
                && m.old_obj(i).drill_diameter == m.new_obj(j).drill_diameter
                && same_attributes(m.old_obj(i), m.new_obj(j), key)
        });
        self.cancel_pass(tier, olds, news, |m, i, j| {
            m.old_obj(i).geo == m.new_geo[j]
                && m.old_obj(i).drill_diameter == m.new_obj(j).drill_diameter
        })
    }

    /// 按 ObjRef 序：每个 old 与第一个尚未配对且满足 same 的 new 配对。
    fn cancel_pass(
        &mut self,
        tier: Tier,
        olds: Vec<usize>,
        news: Vec<usize>,
        same: impl Fn(&Self, usize, usize) -> bool,
    ) -> (Vec<usize>, Vec<usize>) {
        let mut free: Vec<Option<usize>> = news.into_iter().map(Some).collect();
        let mut left = Vec::new();
        for i in olds {
            let slot = free
                .iter_mut()
                .find(|slot| slot.is_some_and(|j| same(self, i, j)));
            match slot.and_then(Option::take) {
                Some(j) => self.outcome.matched.push(Matched {
                    old: i,
                    new: j,
                    tier,
                }),
                None => left.push(i),
            }
        }
        (left, free.into_iter().flatten().collect())
    }

    /// 一组剩余对象的结论：(1, 1) → matched，只有一侧 → removed / added，其余 → 歧义组。
    fn settle(&mut self, tier: Tier, mut olds: Vec<usize>, mut news: Vec<usize>) {
        match (olds.as_slice(), news.as_slice()) {
            ([], _) => self.outcome.added.extend(news.iter().map(|&j| (j, tier))),
            (_, []) => self.outcome.removed.extend(olds.iter().map(|&i| (i, tier))),
            ([i], [j]) => self.outcome.matched.push(Matched {
                old: *i,
                new: *j,
                tier,
            }),
            _ => {
                self.by_ref_order(Side::Old, &mut olds);
                self.by_ref_order(Side::New, &mut news);
                self.ambiguous(tier, olds, news);
            }
        }
    }

    /// 歧义组与 diff_match_ambiguous（old 非空：代表对象为 olds[0]）。
    fn ambiguous(&mut self, tier: Tier, olds: Vec<usize>, news: Vec<usize>) {
        let rep = self.old_obj(olds[0]);
        let key = key_bytes(tier, rep);
        let total = olds.len().saturating_mul(news.len());
        let candidates = olds
            .iter()
            .flat_map(|&i| news.iter().map(move |&j| (i, j)))
            .take(DIAG_OUTPUTS_LISTED_MAX)
            .map(|(i, j)| Candidate {
                interpretation: BTreeMap::from([
                    ("old".to_owned(), self.old_obj(i).r.label()),
                    ("new".to_owned(), self.new_obj(j).r.label()),
                ]),
                evidence: Vec::new(),
                consequence: BTreeMap::new(),
                confidence: Confidence::Low,
                recommended: false,
            })
            .collect::<Vec<_>>();
        let more = if total > DIAG_OUTPUTS_LISTED_MAX {
            format!(
                " (first {DIAG_OUTPUTS_LISTED_MAX} listed and {} more)",
                total - DIAG_OUTPUTS_LISTED_MAX
            )
        } else {
            String::new()
        };
        let diag = Diagnostic::new(
            DiffCode::MatchAmbiguous,
            format!(
                "{} old and {} new objects on {} match by {} key but not one-to-one; they are \
                 reported as one ambiguous group with {total} candidate pairs{more}",
                olds.len(),
                news.len(),
                rep.r.layer,
                tier.as_str()
            ),
        )
        .with_span(rep.r.span.clone())
        .with_candidates(candidates);
        self.outcome.diagnostics.push(diag);
        self.outcome.ambiguous.push(AmbiguousGroup {
            tier,
            key,
            old: olds,
            new: news,
        });
    }

    /// 几何轮：几何键完全相同的分组两遍消去，剩余对象进容差候选图。
    fn geometry_round(&mut self, olds: Vec<usize>, news: Vec<usize>) {
        let mut exact: BTreeMap<Vec<u8>, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
        for i in olds {
            exact
                .entry(geo_bytes(&self.old_obj(i).geo))
                .or_default()
                .0
                .push(i);
        }
        for j in news {
            exact
                .entry(geo_bytes(&self.new_geo[j]))
                .or_default()
                .1
                .push(j);
        }
        let (mut left_old, mut left_new) = (Vec::new(), Vec::new());
        for (olds, news) in exact.into_values() {
            let (olds, news) = self.cancel(Tier::Geometry, None, olds, news);
            left_old.extend(olds);
            left_new.extend(news);
        }
        for (olds, news) in self.components(&left_old, &left_new) {
            self.settle(Tier::Geometry, olds, news);
        }
    }

    /// 容差候选二部图的连通分量（成员按输入顺序）。边：兼容类相同且 [`geo_within`]（按点的
    /// 容差类别、试等价顺序）；以与点顺序无关的锚点 (min x, min y) 所在网格分桶，边长 = 这些
    /// 对象用到的最大点容差（含光圈派生点上界，按各自的 S；一对的 S 取两侧 max，不超过两者
    /// 中较大的上界）+ 1，只比较相邻 3 × 3 个桶（点集一一对应且各点差 ≤ 最大点容差时，两侧
    /// min x / min y 之差也 ≤ 最大点容差）。
    fn components(&self, olds: &[usize], news: &[usize]) -> Vec<(Vec<usize>, Vec<usize>)> {
        let t = Tolerance {
            point_nm: self.input.tol_nm,
            size_nm: self.input.size_tol_nm,
        };
        let geos = || {
            let old = olds.iter().map(|&i| &self.old_obj(i).geo);
            old.chain(news.iter().map(|&j| &self.new_geo[j]))
        };
        let cell = geos()
            .flat_map(|geo| {
                let s = pair_scale(geo, geo);
                geo.point_kinds
                    .iter()
                    .map(move |&kind| point_bound(kind, &t, s))
            })
            .fold(point_bound(PointKind::Direct, &t, None), i128::max)
            + 1;
        let anchor = |geo: &GeoKey| {
            let min = |axis: fn(&Point) -> i64| geo.points.iter().map(axis).min().unwrap_or(0);
            (
                i128::from(min(|p| p.x.0)).div_euclid(cell),
                i128::from(min(|p| p.y.0)).div_euclid(cell),
            )
        };
        let mut buckets: BTreeMap<(Vec<u8>, i128, i128), Vec<usize>> = BTreeMap::new();
        for (a, &i) in olds.iter().enumerate() {
            let geo = &self.old_obj(i).geo;
            let (cx, cy) = anchor(geo);
            buckets
                .entry((compat_bytes(geo), cx, cy))
                .or_default()
                .push(a);
        }
        // 结点：old 为 0..olds.len()，new 为 olds.len() + b
        let mut dsu = Dsu::new(olds.len() + news.len());
        for (b, &j) in news.iter().enumerate() {
            let geo = &self.new_geo[j];
            let class = compat_bytes(geo);
            let (cx, cy) = anchor(geo);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(bucket) = buckets.get(&(class.clone(), cx + dx, cy + dy)) else {
                        continue;
                    };
                    for &a in bucket {
                        if geo_within(&self.old_obj(olds[a]).geo, geo, &t) {
                            dsu.union(a, olds.len() + b);
                        }
                    }
                }
            }
        }
        let mut order: BTreeMap<usize, usize> = BTreeMap::new();
        let mut parts: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
        for node in 0..olds.len() + news.len() {
            let root = dsu.find(node);
            let k = *order.entry(root).or_insert_with(|| {
                parts.push((Vec::new(), Vec::new()));
                parts.len() - 1
            });
            match node.checked_sub(olds.len()) {
                None => parts[k].0.push(olds[node]),
                Some(b) => parts[k].1.push(news[b]),
            }
        }
        parts
    }
}

/// 兼容类的规范字节：几何键的结构字节（[`structure_bytes`]：去掉点坐标、size 数值与 Group 部件
/// 数值，保留 class / polarity / transform / extra 的结构部分与点数）。
pub(crate) fn compat_bytes(geo: &GeoKey) -> Vec<u8> {
    structure_bytes(geo)
}

/// 并查集（确定：合并时较小的根作为新根）。
struct Dsu {
    parent: Vec<usize>,
}

impl Dsu {
    fn new(n: usize) -> Dsu {
        Dsu {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        let (lo, hi) = (ra.min(rb), ra.max(rb));
        self.parent[hi] = lo;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::diff::objects::{GeoClass, ObjRef, PointKind, SizeClass};
    use crate::x2::AttrMap;

    const fn mm(d: u8) -> Lsb {
        Lsb::Known {
            unit_nm: 1_000_000,
            dec_digits: d,
        }
    }

    const fn inch(d: u8) -> Lsb {
        Lsb::Known {
            unit_nm: 25_400_000,
            dec_digits: d,
        }
    }

    fn object(object: u64, class: GeoClass, points: &[(i64, i64)]) -> MatchObject {
        let points: Vec<Point> = points
            .iter()
            .map(|&(x, y)| Point { x: Nm(x), y: Nm(y) })
            .collect();
        MatchObject {
            r: ObjRef {
                layer: "old:top.gbr".to_owned(),
                shape: "placeholder",
                object,
                instance: 0,
                span: file_span("old:top.gbr"),
            },
            kind: None,
            geo: GeoKey {
                class,
                size_nm: Vec::new(),
                point_kinds: vec![PointKind::Direct; points.len()],
                points,
                polarity: None,
                transform: None,
                extra: Vec::new(),
                size_class: SizeClass::default(),
            },
            x2: None,
            has_object_x2: false,
            attrs: AttrMap::new(),
            undecodable: BTreeSet::new(),
            inner_attrs: None,
            inner_undecodable: BTreeSet::new(),
            aperture: None,
            drill_diameter: None,
            center: Point::default(),
        }
    }

    #[test]
    fn bucket_anchor_is_order_independent() {
        let cases = [
            (
                GeoClass::Stroke,
                vec![(0, 5_080_000), (1200, 0)],
                vec![(0, 0), (0, 5_080_000)],
                1272,
            ),
            (
                GeoClass::Polygon,
                vec![(0, 0), (10_000, 0), (10_000, 10_000), (5, 10_000)],
                vec![(0, 10_000), (3, 0), (10_000, 0), (10_000, 10_000)],
                10,
            ),
        ];
        for (class, old, new, tol_nm) in cases {
            let (old, new) = ([object(0, class, &old)], [object(0, class, &new)]);
            let outcome = match_objects(&MatchInput {
                old: &old,
                new: &new,
                tol_nm,
                size_tol_nm: None,
                align: Point::default(),
                old_path: "old:top.gbr",
                new_path: "new:top.gbr",
            })
            .expect("matching succeeds");
            assert_eq!(
                outcome.matched,
                [Matched {
                    old: 0,
                    new: 0,
                    tier: Tier::Geometry
                }],
                "{outcome:#?}"
            );
        }
    }

    #[test]
    fn tolerance() {
        assert_eq!(match_tolerance_nm(inch(4), inch(4)), Some(2541));
        assert_eq!(match_tolerance_nm(mm(6), mm(6)), Some(2));
        assert_eq!(match_tolerance_nm(mm(6), inch(6)), Some(15));
        assert_eq!(match_tolerance_nm(Lsb::Exact, mm(6)), Some(2));
        assert_eq!(match_tolerance_nm(Lsb::Exact, Lsb::Exact), Some(1));
        // mm 3 位对 mm 4 位：⌈(1e6·1e4 + 1e6·1e3) / (2·1e7)⌉ + 1 = 551
        assert_eq!(match_tolerance_nm(mm(3), mm(4)), Some(551));
        assert_eq!(match_tolerance_nm(mm(40), mm(0)), None);
    }

    /// 解析内联 Gerber 文本。
    fn doc(text: &str) -> GerberDoc {
        use copperlens_formats::gerber;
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
        gerber::parse(&file, &[]).0.expect("gerber doc")
    }

    #[test]
    fn aperture_lsb_from_ad_decimals() {
        let mm23 = "%FSLAX23Y23*%%MOMM*%\n";
        // AD 最多 2 位，FS 3 位：取 FS 下限
        let text = format!("{mm23}%ADD10C,0.8*%%ADD11C,0.25*%\nD10*X0Y0D03*\nM02*\n");
        assert_eq!(aperture_lsb(&doc(&text)), Some(mm(3)));
        // P 只计外径（与孔），顶点数与旋转不计
        let text = format!("{mm23}%ADD10P,1.0000X6X15.5*%\nD10*X0Y0D03*\nM02*\n");
        assert_eq!(aperture_lsb(&doc(&text)), Some(mm(4)));
        // 宏调用实参：AD 细于 FS
        let text = "%FSLAX24Y24*%%MOIN*%\n%AMBOX*21,1,$1,$2,0,0,0*%\n\
                    %ADD14BOX,1.000000X0.5*%\nD14*X0Y0D03*\nM02*\n";
        assert_eq!(aperture_lsb(&doc(text)), Some(inch(6)));
        // 没有 AD：FS 小数位
        let text = "%FSLAX25Y25*%%MOMM*%\nM02*\n";
        assert_eq!(aperture_lsb(&doc(text)), Some(mm(5)));
        // 孔径参与
        let text = format!("{mm23}%ADD10C,0.8X0.12345*%\nD10*X0Y0D03*\nM02*\n");
        assert_eq!(aperture_lsb(&doc(&text)), Some(mm(5)));
        // %FS 缺失：format Blocked
        let text = "%MOMM*%\n%ADD10C,0.8*%\nM02*\n";
        assert_eq!(aperture_lsb(&doc(text)), None);
    }

    #[test]
    fn aperture_lsb_floor_is_fs_digits() {
        let text = "%FSLAX46Y46*%%MOMM*%\n%ADD10C,0.1*%%ADD11R,1.7X1.7*%\nD10*X0Y0D03*\nM02*\n";
        assert_eq!(
            aperture_lsb(&doc(text)),
            Some(Lsb::Known {
                unit_nm: 1_000_000,
                dec_digits: 6
            })
        );
    }

    #[test]
    fn size_tolerance_examples() {
        assert_eq!(match_tolerance_nm(mm(6), inch(6)), Some(15));
        assert_eq!(match_tolerance_nm(mm(6), mm(6)), Some(2));
        assert_eq!(match_tolerance_nm(mm(3), mm(3)), Some(1001));
    }

    #[test]
    fn larger_lsb() {
        assert_eq!(lsb_max(mm(3), Lsb::Exact), Some(mm(3)));
        assert_eq!(lsb_max(Lsb::Exact, mm(3)), Some(mm(3)));
        assert_eq!(lsb_max(mm(4), inch(4)), Some(inch(4)));
        assert_eq!(lsb_max(Lsb::Exact, Lsb::Exact), Some(Lsb::Exact));
        assert_eq!(lsb_max(mm(3), mm(4)), Some(mm(3)));
        // 相等取 a
        let a = Lsb::Known {
            unit_nm: 10,
            dec_digits: 1,
        };
        assert_eq!(
            lsb_max(
                a,
                Lsb::Known {
                    unit_nm: 1,
                    dec_digits: 0,
                }
            ),
            Some(a)
        );
        assert_eq!(lsb_max(mm(40), mm(0)), None);
    }
}
