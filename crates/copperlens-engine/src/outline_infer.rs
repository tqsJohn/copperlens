//! 板框推断：唯一的 Altium GM<n>（n ≥ 2）闭合并包住全部铜时，或唯一的 DesignSpark Board Outline 文件
//! 闭合并包住全部可测的铜层时，推断为板框。
//!
//! 前置条件（`infer`，由 `load_board` 在各层解析之后调用），任一不满足就不展开几何：
//!
//! - 至少两个层文件；没有 Profile 层；没有角色被阻断的层，也没有角色未知的层（都可能是铜），文件名不是
//!   铜或板框的钻孔内容层、Board Outline 候选除外；
//! - 每个 gbrjob 都导入无诊断，都没有声明 Size 的 X 或 Y，声明为铜或板框的文件都在包内，声明的
//!   LayerNumber 与识别出的铜层数相同；
//! - 没有成为层的输入文件从文件名看都不是铜、板框、GM<n>（n ≥ 1）或 gbrjob。无法识别格式的文件与
//!   跳过的符号链接没有读到内容；内容重复而被丢弃的文件看保留的那份：铜的保留的是铜层、GM<n> 的保留
//!   的是候选层时已检查过，不阻止推断（同一套文件在两个目录里各放一份很常见）；
//! - 候选是 Board Outline 时，也没有其他可能是铜层的文件：DesignSpark 的铜层文件名不在上述规则内，按
//!   `load.rs` 的 `unseen_copper_files` 判断，叠层闭合检查的例外不适用于这里；
//! - 候选层与铜层都有结束标记（没有 gerber_end_missing）：缺少时内容可能被截断；
//! - 候选恰好一层：角色为 Other、只有文件名声明的 GM<n>（n ≥ 1）与 Board Outline 文件合计，且 GM<n> 的
//!   n ≥ 2。只按文件名计数，几何不参与挑选；用 layer_role 等声明过的层不计。GM1 另有不看几何的回退（见
//!   [`crate::identify`]）；
//! - Board Outline 文件指命中 `copperlens_naming::board_outline`、角色未知且没有任何声明的层；不合法的
//!   .FileFunction 也算声明。
//!
//! 两种候选的几何判据相同，只是对不可测的铜层处理不同。GM<n> 只有文件名线索，有一个铜层几何未知或被
//! 截断就拒绝（[`encloses_copper`]）。Board Outline 已由文件名写明用途，几何只用来排除混在一起的尺寸线
//! 与图框，所以跳过不可测的铜层，至少一层通过即可（[`encloses_known_copper`]），诊断列出没有检查的层。
//!
//! 几何判据：证明不了（含整数溢出、求值次数超限）一律返回 [`Rejection`]。
//! 全程为精确整数，没有吸附容差：
//!
//! 1. 候选层为正片，展开后全部图元是 Dark 的直线或圆弧描边，且非空；
//! 2. 闭合：每个端点坐标上的端点数恰为 2（整圆的起点与终点相同，计 2），差 1 nm 即开口；共用顶点的
//!    两个环、往返重画的线都不满足，所以每个连通分量是一个环；
//! 3. 按共享端点分连通分量，恰好一个分量的中心线包围盒等于全层的，取其为主分量；
//! 4. 每个铜层为正片 Gerber、几何已知、region 全部有效，合计至少一个铜图元（Clear 图元忽略，只会
//!    更保守）；
//! 5. 每个铜图元都不可能接触任何分量的中心线（计入圆弧离散偏差与铜的线宽，不计板框线宽），且核心的
//!    全部顶点在主分量之内、在其他每个分量之外（各分量分别按水平射线的奇偶判断）。
//!
//! 铜不接触中心线，所以铜的每个连通部分整体在各分量的同一侧，检查顶点即可；圆弧的内接折线与真实
//! 圆弧之差已计入接触判断，对真实圆弧同样成立。不用包围盒判断包含：圆板的角、L 形板的凹口与 cutout
//! 都在包围盒内。不用全部线段的总奇偶：板框外再套两层图框时，铜外有三个环，总奇偶仍为奇数。
//!
//! 已知限制：层上只有一个包住全部铜的图框、拼板外框、布线边界，或小于板框的装配框、禁布框时，几何上
//! 与板框无法区分，会被接受。板框顶点上另有零长度线段时，该坐标的端点数为 4，会被拒绝。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_geom::distance::orient;
use copperlens_geom::expand::{Item, Shape, WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_geom::index::{inflate, ItemIndex};
use copperlens_geom::spacing::{
    build_prims, core_distance, ovf, pair_terms, possible_contact, seg_box, Overflow, Prim, Seg,
    UnionFind, P,
};
use copperlens_model::board::{BoardLayer, LayerContent};
use copperlens_model::diag::Diagnostic;
use copperlens_model::graphics::{BBox, FilePolarity, ImagePolarity, Polarity, RegionValidity};
use copperlens_model::layer::{LayerRole, RoleClaim};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{Source, SourceFileId};
use copperlens_naming::{board_outline, classify, mechanical_layer};

use crate::identify::{infer_board_outline, infer_mechanical_outline, naming_claim};
use crate::load::expand_one;
use crate::measure::config::SPACING_PAIR_EVAL_MAX;

/// 可能是板框的层。
enum Candidate {
    /// GM<n>。
    Mechanical(u32),
    /// DesignSpark 的 Board Outline 文件，附提升时采用的声明。
    BoardOutline(RoleClaim),
}

fn candidate(layer: &BoardLayer) -> Option<Candidate> {
    undeclared_mechanical(layer)
        .map(Candidate::Mechanical)
        .or_else(|| undeclared_board_outline(layer).map(Candidate::BoardOutline))
}

/// 满足模块文档的全部条件时，把唯一的候选层提升为推断的 Profile，返回对应的诊断。
/// inputs_settled：关于 gbrjob 与没有成为层的文件的前置条件都满足（由 `load_board` 判断）；
/// unseen_copper：有没成为层、可能是铜层的文件，只用于 Board Outline 候选；
/// truncated：没有结束标记的 Gerber 层。
pub(crate) fn infer(
    layers: &mut [BoardLayer],
    inputs_settled: bool,
    unseen_copper: bool,
    truncated: &BTreeSet<SourceFileId>,
) -> Option<Diagnostic> {
    if !inputs_settled || layers.len() < 2 {
        return None;
    }
    let mut candidates = layers
        .iter()
        .enumerate()
        .filter_map(|(i, layer)| Some((i, candidate(layer)?)));
    let (Some((index, candidate)), None) = (candidates.next(), candidates.next()) else {
        return None;
    };
    let is_board_outline = matches!(candidate, Candidate::BoardOutline(_));
    if is_board_outline && unseen_copper {
        return None;
    }
    let settled = |(i, layer)| role_is_settled(layer) || is_board_outline && i == index;
    let is_truncated = |layer: &BoardLayer| truncated.contains(&layer.file);
    if !layers.iter().enumerate().all(settled) || is_truncated(&layers[index]) {
        return None;
    }
    let copper: Vec<&BoardLayer> = layers
        .iter()
        .filter(|l| l.identity.role.known().is_some_and(|r| r.is_copper()))
        .collect();
    match candidate {
        Candidate::Mechanical(n) => {
            if n < 2 || copper.iter().any(|l| is_truncated(l)) {
                return None;
            }
            encloses_copper(&layers[index], &copper).ok()?;
            let layer = &mut layers[index];
            Some(infer_mechanical_outline(&layer.path, &mut layer.identity))
        }
        Candidate::BoardOutline(claim) => {
            let total = copper.len();
            let (mut unchecked, whole): (Vec<&BoardLayer>, Vec<&BoardLayer>) =
                copper.into_iter().partition(|l| is_truncated(l));
            let skipped = encloses_known_copper(&layers[index], &whole).ok()?;
            unchecked.extend(skipped.iter().map(|&i| whole[i]));
            let mut unchecked: Vec<String> = unchecked.iter().map(|l| l.path.clone()).collect();
            unchecked.sort_unstable();
            let unchecked: Vec<&str> = unchecked.iter().map(String::as_str).collect();
            let layer = &mut layers[index];
            Some(infer_board_outline(
                &layer.path,
                &mut layer.identity,
                claim,
                total,
                &unchecked,
            ))
        }
    }
}

/// 角色已知，不是 Profile，也不会是没认出的铜层。
fn role_is_settled(layer: &BoardLayer) -> bool {
    match layer.identity.role.known() {
        None | Some(LayerRole::Profile) => false,
        Some(LayerRole::Unknown) => {
            matches!(layer.content, LayerContent::Drill(_))
                && !names_copper(&layer.path)
                && !names_outline(&layer.path)
        }
        Some(_) => true,
    }
}

/// 文件名规则把 path 当作铜层。
pub(crate) fn names_copper(path: &str) -> bool {
    classify(path).iter().any(|m| m.role.is_copper())
}

/// 文件名规则把 path 当作板框。
pub(crate) fn names_outline(path: &str) -> bool {
    classify(path).iter().any(|m| m.role == LayerRole::Profile)
}

/// 只由文件名识别为 Other 的 GM<n> 层的编号 n。
pub(crate) fn undeclared_mechanical(layer: &BoardLayer) -> Option<u32> {
    let identity = &layer.identity;
    let by_name_only = identity
        .claims
        .iter()
        .all(|c| c.source == Source::NamingRule);
    if identity.role != ResultValue::Known(LayerRole::Other) || !by_name_only {
        return None;
    }
    mechanical_layer(&layer.path)
}

/// 没有任何声明的 DesignSpark Board Outline 文件作为板框的声明。
fn undeclared_board_outline(layer: &BoardLayer) -> Option<RoleClaim> {
    let LayerContent::Gerber(doc) = &layer.content else {
        return None;
    };
    // 不合法的 .FileFunction 不产生 claim，但文件确有声明
    if layer.identity.role != ResultValue::Known(LayerRole::Unknown)
        || !layer.identity.claims.is_empty()
        || doc.file_attrs.iter().any(|a| a.name == ".FileFunction")
    {
        return None;
    }
    let (found, pos) = board_outline(&layer.path, &doc.header)?;
    Some(RoleClaim {
        span: Some(pos.to_span(&layer.path)),
        ..naming_claim(found)
    })
}

/// 不能证明候选层是板框的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// 候选层不是正片、几何未知、没有图元，或含 Dark 直线 / 圆弧描边以外的图元。
    NotDrawn,
    /// 有端点数不为 2 的坐标：没有闭合、有分叉或重复描边。
    Open,
    /// 包围盒等于全层包围盒的连通分量不是恰好一个。
    NoOuterLoop,
    /// 没有铜，或铜层不是正片、几何未知、含无效 region（[`encloses_known_copper`] 只在没有可测的铜时）。
    CopperUnknown,
    /// 有铜可能接触描边中心线。
    CopperTouches,
    /// 有铜不在主分量内，或在其他分量内。
    CopperOutside,
    /// 整数溢出或求值次数超限，没有结论。
    Undecided,
}

impl From<Overflow> for Rejection {
    fn from(_: Overflow) -> Rejection {
        Rejection::Undecided
    }
}

/// outline 层的描边是否闭合并包住 copper 各层的全部铜（判据见模块文档）。
pub fn encloses_copper(outline: &BoardLayer, copper: &[&BoardLayer]) -> Result<(), Rejection> {
    check(outline, copper, SPACING_PAIR_EVAL_MAX)
}

/// 同 [`encloses_copper`]，但跳过几何未知、非正片或含无效 region 的铜层，返回它们在 copper 中的下标；
/// 至少有一个铜图元通过检查，否则为 [`Rejection::CopperUnknown`]。
pub fn encloses_known_copper(
    outline: &BoardLayer,
    copper: &[&BoardLayer],
) -> Result<Vec<usize>, Rejection> {
    check_known(outline, copper, SPACING_PAIR_EVAL_MAX)
}

/// [`encloses_copper`]，核心距离与射线命中的求值次数合计上限为 eval_max。
fn check(outline: &BoardLayer, copper: &[&BoardLayer], eval_max: u64) -> Result<(), Rejection> {
    if check_known(outline, copper, eval_max)?.is_empty() {
        Ok(())
    } else {
        Err(Rejection::CopperUnknown)
    }
}

/// [`encloses_known_copper`]，求值次数上限为 eval_max。
fn check_known(
    outline: &BoardLayer,
    copper: &[&BoardLayer],
    eval_max: u64,
) -> Result<Vec<usize>, Rejection> {
    // 自用的计数器：不占用命令的包级预算；展开诊断由命令自己展开时给出
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let items = positive_items(outline, &mut meter).ok_or(Rejection::NotDrawn)?;
    let outline = Outline::new(&items)?;
    let mut evals = Evals { left: eval_max };
    let mut has_copper = false;
    let mut unknown = Vec::new();
    for (i, layer) in copper.iter().enumerate() {
        let items =
            positive_items(layer, &mut meter).filter(|items| !items.iter().any(is_invalid_region));
        let Some(items) = items else {
            unknown.push(i);
            continue;
        };
        for prim in build_prims(&items, None)? {
            has_copper = true;
            outline.check_contact(&prim, &mut evals)?;
            outline.check_inside(&prim, &mut evals)?;
        }
    }
    if has_copper {
        Ok(unknown)
    } else {
        Err(Rejection::CopperUnknown)
    }
}

/// 正片 Gerber 层展开后的图元；负片、极性未知、非 Gerber 或几何未知时为 None。
fn positive_items(layer: &BoardLayer, meter: &mut WorkMeter) -> Option<Vec<Item>> {
    let LayerContent::Gerber(doc) = &layer.content else {
        return None;
    };
    if doc.file_polarity == Some(FilePolarity::Negative)
        || doc.image_polarity.known() != Some(&ImagePolarity::Positive)
    {
        return None;
    }
    match expand_one(layer, meter)?.items {
        ResultValue::Known(items) => Some(items),
        ResultValue::Blocked(_) => None,
    }
}

fn is_invalid_region(item: &Item) -> bool {
    matches!(&item.shape, Shape::Region { validity, .. } if *validity != RegionValidity::Valid)
}

/// 剩余的求值次数。
struct Evals {
    left: u64,
}

impl Evals {
    fn spend(&mut self, n: usize) -> Result<(), Rejection> {
        self.left = u64::try_from(n)
            .ok()
            .and_then(|n| self.left.checked_sub(n))
            .ok_or(Rejection::Undecided)?;
        Ok(())
    }
}

/// 闭合的描边中心线。
struct Outline {
    /// 中心线基元（直径 0）及其索引。
    prims: Vec<Prim>,
    prim_index: ItemIndex,
    /// 基元偏差的最大值（缩放单位）。
    dev_max: i64,
    /// 全部基元的核心线段与所属分量，及其索引。
    segs: Vec<(Seg, usize)>,
    seg_index: ItemIndex,
    /// 核心线段的最大 x（缩放单位）。
    max_x: i64,
    /// 主分量：包围盒等于全层的包围盒。
    main: usize,
}

impl Outline {
    fn new(items: &[Item]) -> Result<Outline, Rejection> {
        let mut draws = items.to_vec();
        let mut ends = Vec::with_capacity(draws.len());
        for item in &mut draws {
            if item.polarity != Polarity::Dark {
                return Err(Rejection::NotDrawn);
            }
            // build_prims 丢弃零宽描边，所以统一取 1 nm；接触判断用中心线，下方再把直径置 0
            match &mut item.shape {
                Shape::Stroke { from, to, width } => {
                    ends.push([*from, *to]);
                    *width = Nm(1);
                }
                Shape::ArcStroke { arc, width } => {
                    ends.push([arc.start, arc.end]);
                    *width = Nm(1);
                }
                _ => return Err(Rejection::NotDrawn),
            }
        }
        if !is_closed(&ends) {
            return Err(Rejection::Open);
        }
        let components = components(&ends);
        let main = outer_component(&draws, &components)?;

        let mut prims = build_prims(&draws, None)?;
        if prims.len() != draws.len() {
            return Err(Rejection::Undecided);
        }
        for prim in &mut prims {
            prim.diameter = 0;
        }
        let segs: Vec<(Seg, usize)> = prims
            .iter()
            .zip(&components)
            .flat_map(|(prim, &c)| prim.core.segments().iter().map(move |&seg| (seg, c)))
            .collect();
        let prim_boxes: Vec<BBox> = prims.iter().map(|p| p.bbox).collect();
        let seg_boxes: Vec<BBox> = segs.iter().map(|&(seg, _)| seg_box(seg)).collect();
        Ok(Outline {
            prim_index: ItemIndex::new(&prim_boxes),
            dev_max: prims.iter().map(|p| p.dev).max().unwrap_or(0),
            seg_index: ItemIndex::new(&seg_boxes),
            max_x: seg_boxes.iter().map(|b| b.max.x.0).max().unwrap_or(0),
            prims,
            segs,
            main,
        })
    }

    /// 铜基元不可能接触任何中心线基元。
    fn check_contact(&self, copper: &Prim, evals: &mut Evals) -> Result<(), Rejection> {
        let reach = ovf(self.dev_max.checked_add(1))?;
        let near = self.prim_index.intersecting(inflate(copper.bbox, reach));
        evals.spend(near.len())?;
        for i in near {
            let edge = &self.prims[i as usize];
            let limit = ovf(pair_terms(copper, edge)?.0.checked_add(1))?;
            // 核心距离超过 limit 时为 None：不可能接触
            if let Some(dist) = core_distance(&copper.core, &edge.core, limit, 0)? {
                if possible_contact(copper, edge, &dist)? {
                    return Err(Rejection::CopperTouches);
                }
            }
        }
        Ok(())
    }

    /// 铜基元核心的全部顶点只在主分量内。
    fn check_inside(&self, copper: &Prim, evals: &mut Evals) -> Result<(), Rejection> {
        let mut vertices: Vec<P> = copper
            .core
            .segments()
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .collect();
        vertices.dedup();
        for v in vertices {
            let ray = seg_box((
                v,
                P {
                    x: self.max_x.max(v.x),
                    y: v.y,
                },
            ));
            let hits = self.seg_index.intersecting(ray);
            evals.spend(hits.len())?;
            // 射线穿过奇数次的分量，即 v 在其内的分量
            let mut around = BTreeSet::new();
            for i in hits {
                let (seg, component) = self.segs[i as usize];
                if crosses_right_of(seg, v)? && !around.insert(component) {
                    around.remove(&component);
                }
            }
            if around != BTreeSet::from([self.main]) {
                return Err(Rejection::CopperOutside);
            }
        }
        Ok(())
    }
}

/// 每个坐标上的端点数都是 2。
fn is_closed(ends: &[[Point; 2]]) -> bool {
    let mut degree: BTreeMap<Point, u32> = BTreeMap::new();
    for p in ends.iter().flatten() {
        *degree.entry(*p).or_default() += 1;
    }
    degree.values().all(|&d| d == 2)
}

/// 按共享端点合并，返回每个图元所属分量的编号。
fn components(ends: &[[Point; 2]]) -> Vec<usize> {
    let mut union = UnionFind::new(ends.len());
    let mut first: BTreeMap<Point, usize> = BTreeMap::new();
    for (i, pair) in ends.iter().enumerate() {
        for p in pair {
            union.union(i, *first.entry(*p).or_insert(i));
        }
    }
    (0..ends.len()).map(|i| union.find(i)).collect()
}

/// 中心线包围盒等于全层包围盒的唯一分量；没有图元时为 NotDrawn，没有或不止一个这样的分量时为
/// NoOuterLoop。
fn outer_component(draws: &[Item], components: &[usize]) -> Result<usize, Rejection> {
    let mut boxes: BTreeMap<usize, BBox> = BTreeMap::new();
    for (item, &component) in draws.iter().zip(components) {
        let bbox = item.centerline_bbox();
        boxes
            .entry(component)
            .and_modify(|b| *b = b.union(bbox))
            .or_insert(bbox);
    }
    let all = boxes
        .values()
        .copied()
        .reduce(BBox::union)
        .ok_or(Rejection::NotDrawn)?;
    let mut outer = boxes.iter().filter(|(_, b)| **b == all);
    match (outer.next(), outer.next()) {
        (Some((&component, _)), None) => Ok(component),
        _ => Err(Rejection::NoOuterLoop),
    }
}

/// 线段是否在 v 右侧穿过过 v 的水平线（端点按“在线上或线下 / 线上方”半开划分）。
fn crosses_right_of((a, b): Seg, v: P) -> Result<bool, Overflow> {
    if (a.y <= v.y) == (b.y <= v.y) {
        return Ok(false);
    }
    let side = ovf(orient(a, b, v))?;
    Ok(if b.y > a.y { side > 0 } else { side < 0 })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::load::load_board;

    const MM: i64 = 1_000_000;

    /// 单位 mm、4.6 格式（坐标即 nm）；D10 / D13 画线，D11 为焊盘，D12 为方形光圈。
    const HEADER: &str = "%FSLAX46Y46*%\n%MOMM*%\nG75*\n%ADD10C,0.1*%\n%ADD11C,1.0*%\n\
                          %ADD12R,0.5X0.5*%\n%ADD13C,0*%\n%LPD*%\n";

    /// 依次连接各点（nm）的开口折线。
    fn path_nm(points: &[(i64, i64)]) -> String {
        let mut text = "G01*\n".to_owned();
        for (i, (x, y)) in points.iter().enumerate() {
            let op = if i == 0 { "D02" } else { "D01" };
            text.push_str(&format!("X{x}Y{y}{op}*\n"));
        }
        text
    }

    /// 同 [`path_nm`]，坐标单位 mm。
    fn path(points: &[(i64, i64)]) -> String {
        let nm: Vec<(i64, i64)> = points.iter().map(|(x, y)| (x * MM, y * MM)).collect();
        path_nm(&nm)
    }

    fn closed(points: &[(i64, i64)]) -> String {
        path(&[points, &points[..1]].concat())
    }

    fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
        closed(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    /// 一条逆时针整圆描边。
    fn circ(x: i64, y: i64, r: i64) -> String {
        let (x, y, r) = (x * MM, y * MM, r * MM);
        format!("X{0}Y{y}D02*\nG03*\nX{0}Y{y}I{1}J0D01*\nG01*\n", x + r, -r)
    }

    /// 两条半圆描边组成的圆。
    fn half(x: i64, y: i64, r: i64) -> String {
        let (x, y, r) = (x * MM, y * MM, r * MM);
        format!(
            "X{0}Y{y}D02*\nG03*\nX{1}Y{y}I{2}J0D01*\nX{0}Y{y}I{r}J0D01*\nG01*\n",
            x + r,
            x - r,
            -r
        )
    }

    /// 1 mm 圆焊盘（圆心单位 mm）。
    fn pads(at: &[(i64, i64)]) -> String {
        let flashes: String = at
            .iter()
            .map(|(x, y)| format!("X{}Y{}D03*\n", x * MM, y * MM))
            .collect();
        format!("D11*\n{flashes}")
    }

    /// 一个 1 mm 圆焊盘（圆心单位 nm）。
    fn pad_nm(x: i64, y: i64) -> String {
        format!("D11*\nX{x}Y{y}D03*\n")
    }

    fn standard_pads() -> String {
        pads(&[(5, 5), (15, 5), (15, 15), (5, 15), (10, 10)])
    }

    fn d10(body: &str) -> String {
        format!("D10*\n{body}")
    }

    fn d13(body: &str) -> String {
        format!("D13*\n{body}")
    }

    fn gerber(body: &str) -> String {
        format!("{HEADER}{body}M02*\n")
    }

    /// 装载一个包，返回扩展名为 ext 的层。
    fn pick<'a>(layers: &'a [BoardLayer], ext: &str) -> &'a BoardLayer {
        layers
            .iter()
            .find(|l| l.path.ends_with(ext))
            .unwrap_or_else(|| panic!("no {ext} layer"))
    }

    /// 对顶层铜 b.GTL 与候选层 b.GM2 的全文运行判据。
    fn run_files(copper: &str, outline: &str, eval_max: u64) -> Result<(), Rejection> {
        let dir = tempfile::tempdir().unwrap();
        let mut inputs = Vec::new();
        // 注释使两个文件的内容总是不同（ingest 按内容去重）
        for (name, text) in [("b.GTL", copper), ("b.GM2", outline)] {
            let path = dir.path().join(name);
            fs::write(&path, format!("G04 {name}*\n{text}")).unwrap();
            inputs.push(path);
        }
        let layers = load_board(&inputs, &[]).unwrap().board.layers;
        check(pick(&layers, ".GM2"), &[pick(&layers, ".GTL")], eval_max)
    }

    /// 对两层的绘图正文运行判据。
    fn run(copper: &str, outline: &str) -> Result<(), Rejection> {
        run_files(&gerber(copper), &gerber(outline), SPACING_PAIR_EVAL_MAX)
    }

    #[test]
    fn accepts_outlines_enclosing_all_copper() {
        let board = rect(0, 0, 20, 20);
        let rows = [
            ("rect", standard_pads(), d10(&board)),
            (
                "full_circle",
                pads(&[(10, 1), (10, 19), (1, 10), (19, 10)]),
                d10(&circ(10, 10, 10)),
            ),
            (
                "half_arcs_center_pad",
                pads(&[(10, 10)]),
                d10(&half(10, 10, 10)),
            ),
            (
                "cutout_copper_outside",
                pads(&[(5, 5), (15, 15)]),
                d10(&(board.clone() + &circ(10, 10, 2))),
            ),
            ("all_zero_width", standard_pads(), d13(&board)),
            // 焊盘在 cutout 圆外，边缘离圆弧约 194 nm，超过离散偏差（约 47 nm）
            (
                "copper_clear_of_cutout_arc",
                pad_nm(60_500_145, 50_032_214),
                d10(&(rect(0, 0, 100, 100) + &circ(50, 50, 10))),
            ),
        ];
        for (row, copper, outline) in rows {
            assert_eq!(run(&copper, &outline), Ok(()), "{row}");
        }
    }

    #[test]
    fn rejects_unproven_outlines() {
        use Rejection::{CopperOutside, CopperTouches, NoOuterLoop, NotDrawn, Open};
        let std = standard_pads;
        let board = rect(0, 0, 20, 20);
        let with = |extra: &str| d10(&format!("{board}{extra}"));
        let rows = [
            (
                "copper_in_cutout",
                std(),
                with(&circ(10, 10, 2)),
                CopperOutside,
            ),
            (
                "corner_holes",
                std(),
                d10(&[(0, 0), (20, 0), (20, 20), (0, 20)]
                    .map(|(x, y)| circ(x, y, 1))
                    .concat()),
                NoOuterLoop,
            ),
            (
                "circle_bbox_corner_copper",
                pads(&[(10, 10), (2, 2)]),
                d10(&circ(10, 10, 10)),
                CopperOutside,
            ),
            (
                "l_notch_copper",
                pads(&[(5, 5), (15, 15)]),
                d10(&closed(&[
                    (0, 0),
                    (20, 0),
                    (20, 10),
                    (10, 10),
                    (10, 20),
                    (0, 20),
                ])),
                CopperOutside,
            ),
            (
                "trace_crosses_notch",
                d10(&path(&[(2, 18), (18, 18)])),
                d10(&closed(&[
                    (0, 0),
                    (20, 0),
                    (20, 20),
                    (12, 20),
                    (12, 10),
                    (8, 10),
                    (8, 20),
                    (0, 20),
                ])),
                CopperTouches,
            ),
            (
                "nested_frame",
                std(),
                with(&rect(-5, -5, 25, 25)),
                CopperOutside,
            ),
            (
                "triple_nested_frame",
                std(),
                with(&(rect(-5, -5, 25, 25) + &rect(-6, -6, 26, 26))),
                CopperOutside,
            ),
            (
                "side_detail",
                std(),
                with(&rect(30, 0, 40, 20)),
                NoOuterLoop,
            ),
            (
                "two_boards",
                std() + &pads(&[(35, 10)]),
                with(&rect(30, 0, 40, 20)),
                NoOuterLoop,
            ),
            ("drawn_twice", std(), with(&board), Open),
            (
                "open_path_twice",
                std(),
                d10(&path(&[(0, 0), (20, 0), (20, 20)]).repeat(2)),
                Open,
            ),
            (
                "corner_sharing_rects",
                std(),
                with(&rect(20, 20, 60, 40)),
                Open,
            ),
            ("panel_shared_edge", std(), with(&rect(20, 0, 40, 20)), Open),
            (
                "rails_shared_edge",
                std(),
                with(&(rect(0, 20, 20, 25) + &rect(0, -5, 20, 0))),
                Open,
            ),
            (
                "spur_drawn_twice",
                std(),
                with(&path(&[(20, 20), (80, 20), (20, 20)])),
                Open,
            ),
            (
                "two_same_bbox",
                pads(&[(1, 1)]),
                with(&circ(10, 10, 10)),
                NoOuterLoop,
            ),
            (
                "two_same_bbox_reversed",
                pads(&[(1, 1)]),
                d10(&(circ(10, 10, 10) + &board)),
                NoOuterLoop,
            ),
            (
                "open_by_1nm",
                std(),
                d10(&path_nm(&[
                    (0, 0),
                    (20 * MM, 0),
                    (20 * MM, 20 * MM),
                    (0, 20 * MM),
                    (0, 1),
                ])),
                Open,
            ),
            (
                "cross_mark",
                std(),
                with(&(path(&[(9, 8), (11, 8)]) + &path(&[(10, 7), (10, 9)]))),
                Open,
            ),
            ("flash", std(), with(&pads(&[(10, 13)])), NotDrawn),
            (
                "assembly_box",
                std(),
                with(&rect(4, 4, 6, 6)),
                CopperOutside,
            ),
            (
                "copper_touches_edge",
                "D11*\nX400000Y10000000D03*\nX10000000Y10000000D03*\n".to_owned(),
                with(""),
                CopperTouches,
            ),
            // 焊盘在 cutout 圆外，边缘落在圆弧与它的弦之间：离弦约 27 nm，但已越过圆弧
            (
                "copper_between_cutout_arc_and_chord",
                pad_nm(60_499_931, 50_032_213),
                d10(&(rect(0, 0, 100, 100) + &circ(50, 50, 10))),
                CopperTouches,
            ),
            (
                "region_second_contour_in_cutout",
                format!("G36*\n{}{}G37*\n", rect(2, 2, 4, 4), rect(9, 9, 11, 11)),
                with(&circ(10, 10, 3)),
                CopperOutside,
            ),
            (
                "zero_width_side",
                pads(&[(-5, 10), (10, 10)]),
                d10(&path(&[(20, 0), (0, 0), (0, 20), (20, 20)]))
                    + &d13(&path(&[(20, 20), (20, 0)])),
                CopperOutside,
            ),
        ];
        for (row, copper, outline, expected) in rows {
            assert_eq!(run(&copper, &outline), Err(expected), "{row}");
        }
    }

    /// 已知限制：只有一个包住全部铜的图框时与板框无法区分。
    #[test]
    fn frame_only_is_accepted_known_limitation() {
        let outline = d10(&rect(-50, -50, 150, 100));
        assert_eq!(run(&standard_pads(), &outline), Ok(()), "frame_only");
    }

    #[test]
    fn outline_must_be_dark_strokes() {
        let board = rect(0, 0, 20, 20);
        let rows = [
            ("clear_stroke", gerber(&format!("%LPC*%\nD10*\n{board}"))),
            (
                "negative_file",
                format!("%TF.FilePolarity,Negative*%\n{}", gerber(&d10(&board))),
            ),
            ("square_aperture", gerber(&format!("D12*\n{board}"))),
            ("region", gerber(&format!("G36*\n{board}G37*\n"))),
            ("no_items", gerber("")),
        ];
        for (row, outline) in rows {
            let got = run_files(&gerber(&standard_pads()), &outline, SPACING_PAIR_EVAL_MAX);
            assert_eq!(got, Err(Rejection::NotDrawn), "{row}");
        }
    }

    #[test]
    fn unknown_copper_is_rejected() {
        let copper = gerber(&standard_pads());
        let outline = gerber(&d10(&rect(0, 0, 20, 20)));
        let rows = [
            (
                "negative_file",
                format!("%TF.FilePolarity,Negative*%\n{copper}"),
            ),
            ("missing_mo", copper.replace("%MOMM*%\n", "")),
            ("no_items", gerber("")),
            (
                "invalid_region",
                gerber(&format!(
                    "{}G36*\n{}G37*\n",
                    standard_pads(),
                    closed(&[(12, 12), (13, 12)])
                )),
            ),
        ];
        for (row, copper) in rows {
            let got = run_files(&copper, &outline, SPACING_PAIR_EVAL_MAX);
            assert_eq!(got, Err(Rejection::CopperUnknown), "{row}");
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.GM2");
        fs::write(&path, &outline).unwrap();
        let layers = load_board(&[path], &[]).unwrap().board.layers;
        assert_eq!(
            encloses_copper(&layers[0], &[]),
            Err(Rejection::CopperUnknown),
            "no_copper_layers"
        );
    }

    /// 不可测的铜层只在 encloses_known_copper 中跳过；可测的铜层两种判据都要通过。
    #[test]
    fn known_copper_skips_only_unmeasurable_layers() {
        let good = gerber(&standard_pads());
        let unknown = good.replace("%MOMM*%\n", "");
        let negative = format!("%TF.FilePolarity,Negative*%\n{good}");
        let outside = gerber(&pads(&[(30, 5)]));
        let rows = [
            (vec![&good], Ok(()), Ok(vec![])),
            (
                vec![&unknown, &good, &negative],
                Err(Rejection::CopperUnknown),
                Ok(vec![0, 2]),
            ),
            (
                vec![&unknown, &negative],
                Err(Rejection::CopperUnknown),
                Err(Rejection::CopperUnknown),
            ),
            (
                vec![],
                Err(Rejection::CopperUnknown),
                Err(Rejection::CopperUnknown),
            ),
            (
                vec![&unknown, &good, &outside],
                Err(Rejection::CopperOutside),
                Err(Rejection::CopperOutside),
            ),
        ];
        for (copper, all, known) in rows {
            let dir = tempfile::tempdir().unwrap();
            // 文件按名称排序，铜层依次为 c0.gbr、c1.gbr……，板框层在最后
            let outline = gerber(&d10(&rect(0, 0, 20, 20)));
            let names = (0..copper.len()).map(|i| format!("c{i}.gbr"));
            for (name, text) in names.zip(&copper).chain([("z.gbr".to_owned(), &&outline)]) {
                fs::write(dir.path().join(&name), format!("G04 {name}*\n{text}")).unwrap();
            }
            let layers = load_board(&[dir.path().to_owned()], &[]).unwrap();
            let layers: Vec<&BoardLayer> = layers.board.layers.iter().collect();
            let (outline, copper) = layers.split_last().unwrap();
            assert_eq!(encloses_copper(outline, copper), all);
            assert_eq!(encloses_known_copper(outline, copper), known);
        }
    }

    #[test]
    fn eval_limit_is_undecided() {
        let copper = gerber(&standard_pads());
        let outline = gerber(&d10(&rect(0, 0, 20, 20)));
        assert_eq!(run_files(&copper, &outline, 0), Err(Rejection::Undecided));
    }
}
