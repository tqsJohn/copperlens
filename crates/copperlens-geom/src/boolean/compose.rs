//! 按极性 run 合成一层（G11）。所有者：TASK-013
//!
//! 文件对象顺序决定结果：连续同极性的图元组成一个 run，Dark run → Union（subject = 累积结果，
//! clip = 本 run 的多边形，NonZero），Clear run → Difference（累积为空时跳过），所以 clear 只作用于
//! 排在它之前的对象。
//!
//! - 同一 run 内首尾相接、同宽且同向共线的 stroke 先合并成一段（整数叉积为 0、点积为正，不引入
//!   取整，并集不变）再多边形化：E6 的性能前提（docs/spikes/S-A.md Concerns）；
//! - Group 按 GroupKey 在局部坐标合成一次并缓存，之后整数平移到 at；
//! - region 先单独做 NonZero 与 EvenOdd 两次 Subject overlay：面积不同（填充规则歧义）或 L2 标记
//!   为无效（退化 / 未闭合）时需要 region_fill。未给出 → 输出诊断（候选 nonzero / evenodd / skip，
//!   后果为该 region 各自的面积 µm²）并阻断 shapes；skip → 丢弃该 region；nonzero / evenodd → 按该
//!   规则填充（未闭合轮廓由布尔引擎按直线隐式闭合）；
//! - 每个图元的多边形在送入布尔引擎前先预检（S-C），越界的图元给出 geom_precheck_out_of_range
//!   并阻断，之后不再调用布尔引擎。
//!
//! 误差区间（D5-2）：每个深色部件的多边形 D' ⊆ D、清除部件 C' ⊆ C，合成只有 Union 与 Difference，
//! 按归纳 真实结果 ∖ 计算结果 ⊆ ∪(D ∖ D')、计算结果 ∖ 真实结果 ⊆ ∪(C ∖ C')，所以真实面积
//! ∈ [A − sliver_minus, A + sliver_plus]（A 为 shapes 的面积，布尔引擎的取整另计）。

use std::collections::{BTreeMap, HashMap};

use copperlens_model::diag::{
    assign_ids, sort_diagnostics, Candidate, CommonCode, Confidence, ConsequenceValue, DiagCode,
    DiagId, Diagnostic, GeomCode, ResolveArg,
};
use copperlens_model::graphics::{Polarity, RegionValidity, SrcPos};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::div_round_half_even;
use copperlens_model::result::ResultValue;

use super::{overlay_contours, shape_contours, BoolOp, Fill};
use crate::area::{area2_checked, contour_area2};
use crate::expand::{Exposure, GroupKey, Item, Shape};
use crate::flatten::{FLATTEN_TOLERANCE_NM, GRID_N_MAX};
use crate::polygon::{
    compose_local, scale_point, shape_piece, stroke_piece, GeomError, Piece, ScaledPoint,
    ScaledShape, Tally, SCALE_S,
};
use crate::precheck;

/// JSON 安全整数界 2^53 − 1。
const JSON_INT_MAX: i128 = (1 << 53) - 1;

/// 无效或填充规则有歧义的 region 的处理方式（region_fill 参数，按文件生效）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegionFill {
    NonZero,
    EvenOdd,
    /// 丢弃该 region。
    Skip,
}

impl RegionFill {
    /// region_fill 参数的取值文本。
    pub const fn as_str(self) -> &'static str {
        match self {
            RegionFill::NonZero => "nonzero",
            RegionFill::EvenOdd => "evenodd",
            RegionFill::Skip => "skip",
        }
    }
}

/// [`compose_layer`] 的选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeOptions {
    /// 层的 path：诊断的 span、affected_outputs 与 resolve_with 都用它。
    pub layer_path: String,
    /// 用户为该文件给出的 region_fill；None 时有问题的 region 阻断 shapes。
    pub region_fill: Option<RegionFill>,
}

/// 合成统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ComposeStats {
    /// 布尔引擎调用次数（含 region 填充检查与 Group 本地合成）。
    pub overlay_calls: u64,
    /// Group 本地合成的缓存命中次数。
    pub group_cache_hits: u64,
    /// 宽度为 0、不参与布尔的 stroke / 圆弧 stroke 数。
    pub zero_width_strokes: u64,
    /// N = 1024 仍超过弦高容差的圆弧离散次数。
    pub flatten_capped: u64,
}

/// 一层的合成结果。
///
/// shapes 的外轮廓逆时针、孔顺时针（缩放坐标）；任何阻断诊断（affected_outputs 为
/// `"layer:<path>/copper_area"`）都使 shapes 为 Blocked。真实面积 ∈ [A − sliver_minus,
/// A + sliver_plus]，单位 (1/S nm)²。diagnostics 已排序并分配 id。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composed {
    pub shapes: ResultValue<Vec<ScaledShape>>,
    pub sliver_plus: u128,
    pub sliver_minus: u128,
    pub stats: ComposeStats,
    pub diagnostics: Vec<Diagnostic>,
}

/// 按文件对象顺序合成一层已展开的图元（[`crate::expand::expand_layer`] 的输出）。
pub fn compose_layer(items: &[Item], opts: &ComposeOptions) -> Composed {
    let mut composer = Composer {
        opts,
        acc: Vec::new(),
        sliver_plus: 0,
        sliver_minus: 0,
        tally: Tally::default(),
        groups: HashMap::new(),
        group_cache_hits: 0,
        diagnostics: Vec::new(),
        state: State::Composing,
        zero_width_at: None,
        capped_at: None,
    };
    for run in items.chunk_by(|a, b| a.polarity == b.polarity) {
        if composer.state == State::Failed {
            break;
        }
        composer.run(run);
    }
    composer.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Composing,
    /// 有 region 需要 region_fill：shapes 已注定 Blocked，只继续检查其余 region 以便一次列出。
    NeedsRegionFill,
    /// 预检、溢出或布尔引擎失败：停止。
    Failed,
}

struct Composer<'a> {
    opts: &'a ComposeOptions,
    acc: Vec<ScaledShape>,
    sliver_plus: u128,
    sliver_minus: u128,
    tally: Tally,
    groups: HashMap<GroupKey, Piece>,
    group_cache_hits: u64,
    diagnostics: Vec<Diagnostic>,
    state: State,
    /// 第一个零宽 stroke / 弦高封顶的图元位置（info 诊断的 span）。
    zero_width_at: Option<SrcPos>,
    capped_at: Option<SrcPos>,
}

impl Composer<'_> {
    fn run(&mut self, run: &[Item]) {
        let dark = run[0].polarity == Polarity::Dark;
        let mut clip = Vec::new();
        for unit in merge_collinear(run) {
            self.unit(&unit, dark, &mut clip);
            if self.state == State::Failed {
                return;
            }
        }
        if self.state != State::Composing || clip.is_empty() || (!dark && self.acc.is_empty()) {
            return;
        }
        let subject = shape_contours(std::mem::take(&mut self.acc));
        let op = if dark {
            BoolOp::Union
        } else {
            BoolOp::Difference
        };
        match overlay_contours(subject, clip, op, Fill::NonZero, &mut self.tally) {
            Ok(shapes) => self.acc = shapes,
            Err(e) => self.fail(run[0].origin.pos, e),
        }
    }

    /// 多边形化一个单元，预检后把轮廓加入本 run 的 clip，sliver 按极性记号累加。
    fn unit(&mut self, unit: &Unit<'_>, dark: bool, clip: &mut Vec<Vec<ScaledPoint>>) {
        let item = unit.item();
        let is_region = matches!(item.shape, Shape::Region { .. });
        if self.state == State::NeedsRegionFill && !is_region {
            return;
        }
        let before = self.tally;
        let piece = match *unit {
            Unit::Stroke {
                from, to, width, ..
            } => stroke_piece(from, to, width, &mut self.tally).map(Some),
            Unit::Item(item) => match &item.shape {
                Shape::Region { validity, .. } => self.region(item, *validity),
                Shape::Group { key, at, parts } => self.group(*key, *at, parts).map(Some),
                shape => shape_piece(shape, &mut self.tally).map(Some),
            },
        };
        let pos = item.origin.pos;
        if self.tally.zero_width_strokes > before.zero_width_strokes {
            self.zero_width_at.get_or_insert(pos);
        }
        if self.tally.flatten_capped > before.flatten_capped {
            self.capped_at.get_or_insert(pos);
        }
        let piece = match piece {
            Ok(Some(piece)) => piece,
            Ok(None) => return,
            Err(e) => return self.fail(pos, e),
        };
        if let Err(e) = precheck::check(&piece.contours) {
            return self.fail(pos, e.into());
        }
        let polygons = piece.signed(dark);
        self.sliver_plus = self.sliver_plus.saturating_add(polygons.sliver_plus);
        self.sliver_minus = self.sliver_minus.saturating_add(polygons.sliver_minus);
        clip.extend(polygons.contours);
    }

    /// region：NonZero 与 EvenOdd 各做一次 Subject overlay，按有效性、面积与 region_fill 决定用哪个
    /// 结果；返回 None 表示丢弃（skip）或需要 region_fill（已输出诊断）。
    ///
    /// 单轮廓 region 的圆弧条带只计入一侧，前提是多边形的填充侧处处与轮廓走向一致；此时 |有向面积|
    /// 等于填充后的面积。不相等（自交、弦越过对边）时条带两侧都计入。
    fn region(
        &mut self,
        item: &Item,
        validity: RegionValidity,
    ) -> Result<Option<Piece>, GeomError> {
        let raw = shape_piece(&item.shape, &mut self.tally)?;
        let signed_area = match raw.contours.as_slice() {
            [contour] => contour_area2(contour).map(i128::unsigned_abs),
            _ => None,
        };
        let nonzero = overlay_contours(
            raw.contours.clone(),
            Vec::new(),
            BoolOp::Subject,
            Fill::NonZero,
            &mut self.tally,
        )?;
        let evenodd = overlay_contours(
            raw.contours,
            Vec::new(),
            BoolOp::Subject,
            Fill::EvenOdd,
            &mut self.tally,
        )?;
        let (Some(area_nonzero), Some(area_evenodd)) =
            (area2_checked(&nonzero), area2_checked(&evenodd))
        else {
            let message = "region area overflows i128; the copper area cannot be computed";
            let d = self.blocking(GeomCode::AreaOverflow, message.to_owned(), item.origin.pos);
            self.diagnostics.push(d);
            self.state = State::Failed;
            return Ok(None);
        };
        let fill = if validity == RegionValidity::Valid && area_nonzero == area_evenodd {
            RegionFill::NonZero
        } else if let Some(fill) = self.opts.region_fill {
            fill
        } else {
            self.region_issue(item.origin.pos, validity, area_nonzero, area_evenodd);
            return Ok(None);
        };
        let (shapes, area) = match fill {
            RegionFill::NonZero => (nonzero, area_nonzero),
            RegionFill::EvenOdd => (evenodd, area_evenodd),
            RegionFill::Skip => return Ok(None),
        };
        let outer = if signed_area == Some(area.unsigned_abs()) {
            raw.outer
        } else {
            raw.outer.max(raw.inner)
        };
        Ok(Some(Piece {
            contours: shape_contours(shapes),
            inner: raw.inner,
            outer,
        }))
    }

    /// Group：同一 GroupKey 的部件只在局部坐标合成一次，之后整数平移到 at。
    fn group(
        &mut self,
        key: GroupKey,
        at: Point,
        parts: &[(Exposure, Shape)],
    ) -> Result<Piece, GeomError> {
        let at = scale_point(at)?;
        if let Some(local) = self.groups.get(&key) {
            self.group_cache_hits += 1;
            return local.translated(at);
        }
        let local = compose_local(parts, &mut self.tally)?;
        let placed = local.translated(at);
        self.groups.insert(key, local);
        placed
    }

    fn fail(&mut self, pos: SrcPos, err: GeomError) {
        let code: DiagCode = match err {
            GeomError::Overflow => CommonCode::ArithmeticOverflow.into(),
            GeomError::Precheck(_) => GeomCode::PrecheckOutOfRange.into(),
            GeomError::Boolean(_) => GeomCode::BooleanPanicked.into(),
        };
        let d = self.blocking(code, err.to_string(), pos);
        self.diagnostics.push(d);
        self.state = State::Failed;
    }

    /// 需要 region_fill 的 region：候选 nonzero / evenodd / skip，后果为该 region 的面积 µm²。
    fn region_issue(
        &mut self,
        pos: SrcPos,
        validity: RegionValidity,
        nonzero: i128,
        evenodd: i128,
    ) {
        let (code, what) = match validity {
            RegionValidity::Valid => (
                GeomCode::RegionFillAmbiguous,
                "region area depends on the fill rule",
            ),
            RegionValidity::Unclosed => (GeomCode::RegionInvalid, "region contour is not closed"),
            RegionValidity::Degenerate => (
                GeomCode::RegionInvalid,
                "region contour has fewer than 3 distinct vertices",
            ),
        };
        let message = format!(
            "{what}: nonzero area {} µm², evenodd area {} µm²; choose nonzero, evenodd or skip with region_fill",
            um2_text(nonzero),
            um2_text(evenodd)
        );
        let options = [
            (RegionFill::NonZero, nonzero),
            (RegionFill::EvenOdd, evenodd),
            (RegionFill::Skip, 0),
        ];
        let mut d = self
            .blocking(code, message, pos)
            .with_candidates(options.map(|(fill, area2)| candidate(fill, area2)));
        for (fill, _) in options {
            d = d.with_resolve(ResolveArg::file_override(
                "region_fill",
                &self.opts.layer_path,
                fill.as_str(),
            ));
        }
        self.diagnostics.push(d);
        if self.state == State::Composing {
            self.state = State::NeedsRegionFill;
        }
    }

    /// 阻断 copper_area 的诊断。
    fn blocking(&self, code: impl Into<DiagCode>, message: String, pos: SrcPos) -> Diagnostic {
        let path = &self.opts.layer_path;
        Diagnostic::new(code, message)
            .with_span(pos.to_span(path))
            .blocking([format!("layer:{path}/copper_area")])
    }

    fn finish(mut self) -> Composed {
        let path = self.opts.layer_path.clone();
        if let Some(pos) = self.zero_width_at {
            let message = format!(
                "{} zero-width stroke(s) have no area and are excluded from the copper geometry",
                self.tally.zero_width_strokes
            );
            self.diagnostics.push(
                Diagnostic::new(GeomCode::ZeroWidthStroke, message).with_span(pos.to_span(&path)),
            );
        }
        if let Some(pos) = self.capped_at {
            let message = format!(
                "{} arc discretization(s) need more than {GRID_N_MAX} grid directions for the {FLATTEN_TOLERANCE_NM} nm tolerance; actual chord height up to {} nm, counted in the area interval",
                self.tally.flatten_capped, self.tally.capped_sagitta_nm
            );
            self.diagnostics.push(
                Diagnostic::new(GeomCode::FlattenCapped, message).with_span(pos.to_span(&path)),
            );
        }
        sort_diagnostics(&mut self.diagnostics);
        assign_ids(&mut self.diagnostics);
        let blocked: Vec<DiagId> = self
            .diagnostics
            .iter()
            .filter(|d| !d.affected_outputs.is_empty())
            .map(|d| d.id.clone())
            .collect();
        let shapes = if blocked.is_empty() {
            ResultValue::Known(self.acc)
        } else {
            ResultValue::Blocked(blocked)
        };
        Composed {
            shapes,
            sliver_plus: self.sliver_plus,
            sliver_minus: self.sliver_minus,
            stats: ComposeStats {
                overlay_calls: self.tally.overlay_calls,
                group_cache_hits: self.group_cache_hits,
                zero_width_strokes: self.tally.zero_width_strokes,
                flatten_capped: self.tally.flatten_capped,
            },
            diagnostics: self.diagnostics,
        }
    }
}

/// region_fill 候选：interpretation `{"region_fill": <值>}`，consequence `{"area_um2": <面积>}`。
fn candidate(fill: RegionFill, area2: i128) -> Candidate {
    Candidate {
        interpretation: BTreeMap::from([("region_fill".to_owned(), fill.as_str().to_owned())]),
        evidence: Vec::new(),
        consequence: BTreeMap::from([("area_um2".to_owned(), um2(area2))]),
        confidence: Confidence::Low,
        recommended: false,
    }
}

/// 两倍面积（(1/S nm)²）→ µm²，half-even；超出 JSON 安全整数界时为十进制文本。
fn um2(area2: i128) -> ConsequenceValue {
    let den = 2_000_000 * i128::from(SCALE_S) * i128::from(SCALE_S);
    // den > 0 且商的绝对值远小于 i128::MAX，舍入不会失败
    let v = div_round_half_even(area2, den).unwrap_or(area2 / den);
    match i64::try_from(v) {
        Ok(v) if i128::from(v).abs() <= JSON_INT_MAX => ConsequenceValue::Int(v),
        _ => ConsequenceValue::Text(v.to_string()),
    }
}

fn um2_text(area2: i128) -> String {
    match um2(area2) {
        ConsequenceValue::Int(v) => v.to_string(),
        ConsequenceValue::Text(text) => text,
        ConsequenceValue::Bool(b) => b.to_string(),
    }
}

/// 合成单元：原图元，或同一 run 内首尾相接、同宽且同向共线的 stroke 合并成的一段。
enum Unit<'a> {
    Item(&'a Item),
    Stroke {
        item: &'a Item,
        from: Point,
        to: Point,
        width: Nm,
    },
}

impl Unit<'_> {
    fn item(&self) -> &Item {
        match *self {
            Unit::Item(item) | Unit::Stroke { item, .. } => item,
        }
    }
}

/// 把 run 中相邻、宽度相同（> 0）、前一段终点是后一段起点、方向相同的共线 stroke 合并成一段：
/// 两段胶囊的并集就是合并后的胶囊，面积不变；零宽 stroke 不合并（单独计数）。
fn merge_collinear(run: &[Item]) -> Vec<Unit<'_>> {
    let mut units: Vec<Unit<'_>> = Vec::with_capacity(run.len());
    for item in run {
        let Shape::Stroke { from, to, width } = item.shape else {
            units.push(Unit::Item(item));
            continue;
        };
        if let Some(Unit::Stroke {
            from: first,
            to: last,
            width: w,
            ..
        }) = units.last_mut()
        {
            if width.0 > 0 && *w == width && *last == from && continues(*first, *last, to) {
                *last = to;
                continue;
            }
        }
        units.push(Unit::Stroke {
            item,
            from,
            to,
            width,
        });
    }
    units
}

/// a→b 与 b→c 同向共线：i128 叉积为 0 且点积为正（任一段长度为 0 时不合并）。
fn continues(a: Point, b: Point, c: Point) -> bool {
    let d = |p: Point, q: Point| {
        (
            i128::from(q.x.0) - i128::from(p.x.0),
            i128::from(q.y.0) - i128::from(p.y.0),
        )
    };
    let (u, v) = (d(a, b), d(b, c));
    let cross = u.0.checked_mul(v.1).zip(u.1.checked_mul(v.0));
    let dot = u.0.checked_mul(v.0).zip(u.1.checked_mul(v.1));
    match (cross, dot) {
        (Some((c1, c2)), Some((d1, d2))) => c1 == c2 && d1.checked_add(d2).is_some_and(|s| s > 0),
        _ => false,
    }
}
