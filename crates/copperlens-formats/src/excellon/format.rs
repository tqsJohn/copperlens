//! 格式判定（D4 + C3）：合并格式声明，检测同一分量的冲突，生成候选并评定 confidence。
//!
//! - 声明来源：M48 头（StandardHeader）、`;FILE_FORMAT=` / `;FORMAT={…}`（GeneratorComment）与用户覆盖
//!   （UserOverride）；chosen 只来自这些来源；
//! - 坐标中有不含 `.` 且不全为 0 的数字串时 zeros 与 digits 为必需，否则只有 unit 必需；
//! - 必需分量不齐 → excellon_format_undeclared（Ambiguous）；同一分量有两个不一致的声明 →
//!   excellon_format_conflict（Error）。各声明来源之间没有优先级（PITFALLS E8：M48 位数后缀与
//!   `;FILE_FORMAT=` 一致时都记入 provenance，不一致即冲突）；格式因此不能确定时 chosen 为 null，
//!   format / hits / slots / tools 为 Blocked。覆盖消除歧义时诊断仍输出，chosen 指向覆盖对应的候选，
//!   affected_outputs 为空；
//! - 候选取自 [`CANDIDATE_TABLE`]（已声明的分量固定，按表序）；证据只来自位数分布（GeometryEvidence）、
//!   旁路文件（Sidecar，见 sidecar.rs）与几何印证（rerank.rs），只影响 confidence / recommended；
//! - 不用厂商隐式约定（例如裸 INCH 视为 2.4）填 chosen。

use std::collections::BTreeMap;

use copperlens_model::decimal::LengthUnit;
use copperlens_model::diag::{
    Candidate, Confidence, ConsequenceValue, Diagnostic, Evidence, ExcellonCode, ResolveArg, Stance,
};
use copperlens_model::drill::{ExcellonFormat, NumberFormat, ZeroMode};
use copperlens_model::graphics::SrcPos;
use copperlens_model::nm::Nm;
use copperlens_model::source::{Provenance, Source, Span};

use super::body;
use super::coord::{self, zero_mode_rule, Shape};
use super::header::Scan;
use super::overrides::{self, digits_text, format_value, unit_text, zeros_text, FormatSpec};
use super::rerank;

/// 候选表（action (5)，按表序）：(单位, 零省略, 整数位, 小数位)。末尾两行 metric 2:5 是语料实测读法
/// （D-4），追加在最后以保持原有行的表序。
const CANDIDATE_TABLE: [(LengthUnit, ZeroMode, u8, u8); 11] = [
    (LengthUnit::Inch, ZeroMode::Tz, 2, 4),
    (LengthUnit::Inch, ZeroMode::Tz, 2, 5),
    (LengthUnit::Inch, ZeroMode::Tz, 2, 6),
    (LengthUnit::Inch, ZeroMode::Lz, 2, 4),
    (LengthUnit::Mm, ZeroMode::Tz, 3, 2),
    (LengthUnit::Mm, ZeroMode::Tz, 3, 3),
    (LengthUnit::Mm, ZeroMode::Tz, 4, 4),
    (LengthUnit::Mm, ZeroMode::Lz, 3, 3),
    (LengthUnit::Mm, ZeroMode::Lz, 4, 4),
    (LengthUnit::Mm, ZeroMode::Tz, 2, 5),
    (LengthUnit::Mm, ZeroMode::Lz, 2, 5),
];

/// 格式不能确定时阻断的输出字段。
const BLOCKED_FIELDS: [&str; 4] = ["format", "hits", "slots", "tools"];

/// 一条声明给出的格式分量。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Comp {
    Unit(LengthUnit),
    Zeros(ZeroMode),
    /// (整数位, 小数位)。
    Digits(u8, u8),
    /// `;FORMAT={… / decimal}`：坐标带小数点（不是零省略的取值）。
    Decimal,
}

/// 一条格式声明。
#[derive(Debug, Clone, Copy)]
pub(super) struct Decl {
    pub comp: Comp,
    pub source: Source,
    pub pos: SrcPos,
}

/// 不含 `.` 且不全为 0 的坐标数字串（需要零省略与位数才能解码）的位数分布。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct DigitStats {
    /// 数字串个数。
    pub count: usize,
    /// 第一个数字串所在的行。
    pub first: Option<SrcPos>,
    /// 最短位数。
    pub min_len: usize,
    /// 最长位数及其第一次出现的行。
    pub longest: Option<(usize, SrcPos)>,
    /// 以 0 开头的数字串中最短的位数及其行。
    pub lead_zero: Option<(usize, SrcPos)>,
    /// 以 0 结尾的数字串中最短的位数及其行。
    pub trail_zero: Option<(usize, SrcPos)>,
    /// 第一处无法解析的坐标数字串或坐标行（D-1：有它时不按满位豁免零省略）。
    pub undecodable: Option<SrcPos>,
}

impl DigitStats {
    /// 统计一个坐标数字串（含小数点或全为 0 的不计）；不是合法数字、或带小数点却无法解析的数字串记入
    /// undecodable。
    pub(super) fn add(&mut self, text: &[u8], pos: SrcPos) {
        let digits = match coord::shape(text) {
            Shape::Fixed { digits, .. } => digits,
            Shape::Invalid => {
                self.undecodable.get_or_insert(pos);
                return;
            }
            Shape::Decimal => {
                if coord::decode(text, NumberFormat::Decimal).is_err() {
                    self.undecodable.get_or_insert(pos);
                }
                return;
            }
            Shape::Zero => return,
        };
        let len = digits.len();
        self.min_len = if self.count == 0 {
            len
        } else {
            self.min_len.min(len)
        };
        self.count += 1;
        self.first.get_or_insert(pos);
        if self.longest.is_none_or(|(longest, _)| len > longest) {
            self.longest = Some((len, pos));
        }
        if digits.first() == Some(&b'0')
            && self.lead_zero.is_none_or(|(shortest, _)| len < shortest)
        {
            self.lead_zero = Some((len, pos));
        }
        if digits.last() == Some(&b'0')
            && self.trail_zero.is_none_or(|(shortest, _)| len < shortest)
        {
            self.trail_zero = Some((len, pos));
        }
    }

    fn max_len(&self) -> usize {
        self.longest.map_or(0, |(len, _)| len)
    }

    /// 全部数字串都恰好是 width 位：此时 LZ 与 TZ 的解码结果相同。
    fn all_full_width(&self, width: usize) -> bool {
        self.count > 0 && self.min_len == width && self.max_len() == width
    }
}

/// 一个分量的各个声明值（按首次出现的顺序）及给出该值的声明。
type Values<'d, T> = Vec<(T, Vec<&'d Decl>)>;

/// 按分量归并的声明。
struct Sets<'d> {
    unit: Values<'d, LengthUnit>,
    zeros: Values<'d, ZeroMode>,
    digits: Values<'d, (u8, u8)>,
    decimal: Vec<&'d Decl>,
}

impl<'d> Sets<'d> {
    fn new(decls: &'d [Decl]) -> Sets<'d> {
        let mut sets = Sets {
            unit: Vec::new(),
            zeros: Vec::new(),
            digits: Vec::new(),
            decimal: Vec::new(),
        };
        for decl in decls {
            match decl.comp {
                Comp::Unit(unit) => insert(&mut sets.unit, unit, decl),
                Comp::Zeros(zeros) => insert(&mut sets.zeros, zeros, decl),
                Comp::Digits(int_digits, dec_digits) => {
                    insert(&mut sets.digits, (int_digits, dec_digits), decl)
                }
                Comp::Decimal => sets.decimal.push(decl),
            }
        }
        sets
    }

    /// 是否有分量出现两个不一致的声明。
    fn conflict(&self) -> bool {
        self.unit.len() > 1 || self.zeros.len() > 1 || self.digits.len() > 1
    }

    /// 各分量的取值：覆盖给出的分量优先，否则取唯一的声明值；零省略最后才取满位豁免（D-1）。
    fn resolve(&self, ovr: Option<FormatSpec>, exempt: Option<ZeroMode>) -> Resolved {
        Resolved {
            unit: ovr.map(|o| o.unit).or_else(|| single(&self.unit)),
            zeros: ovr
                .and_then(|o| o.zeros)
                .or_else(|| single(&self.zeros))
                .or(exempt),
            digits: ovr.and_then(|o| o.digits).or_else(|| single(&self.digits)),
        }
    }

    /// 全部声明，按文件位置排序。
    fn all(&self) -> Vec<&'d Decl> {
        let mut all: Vec<&'d Decl> = self
            .unit
            .iter()
            .flat_map(|(_, decls)| decls.iter().copied())
            .chain(
                self.zeros
                    .iter()
                    .flat_map(|(_, decls)| decls.iter().copied()),
            )
            .chain(
                self.digits
                    .iter()
                    .flat_map(|(_, decls)| decls.iter().copied()),
            )
            .chain(self.decimal.iter().copied())
            .collect();
        all.sort_by_key(|decl| decl.pos.byte_start);
        all
    }
}

fn insert<'d, T: PartialEq>(values: &mut Values<'d, T>, value: T, decl: &'d Decl) {
    match values.iter_mut().find(|(v, _)| *v == value) {
        Some((_, decls)) => decls.push(decl),
        None => values.push((value, vec![decl])),
    }
}

fn single<T: Copy>(values: &Values<'_, T>) -> Option<T> {
    match values.as_slice() {
        [(value, _)] => Some(*value),
        _ => None,
    }
}

/// 已经确定的分量。
#[derive(Debug, Clone, Copy)]
struct Resolved {
    unit: Option<LengthUnit>,
    zeros: Option<ZeroMode>,
    digits: Option<(u8, u8)>,
}

impl Resolved {
    /// 必需分量齐全时的格式。decimal 声明只在不需要定长格式时决定 NumberFormat::Decimal。
    fn format(self, needs_fixed: bool, decimal_declared: bool) -> Option<ExcellonFormat> {
        let unit = self.unit?;
        let number = match (self.zeros, self.digits) {
            (Some(zeros), Some((int_digits, dec_digits))) if needs_fixed || !decimal_declared => {
                NumberFormat::Fixed {
                    zeros,
                    int_digits,
                    dec_digits,
                }
            }
            _ if needs_fixed => return None,
            _ => NumberFormat::Decimal,
        };
        Some(ExcellonFormat { unit, number })
    }

    fn spec(self) -> Option<FormatSpec> {
        Some(FormatSpec {
            unit: self.unit?,
            zeros: self.zeros,
            digits: self.digits,
        })
    }
}

/// 格式判定的结果。
#[derive(Debug)]
pub(super) struct Decision {
    /// 必需分量全部由声明或覆盖确定时的格式。
    pub format: Option<ExcellonFormat>,
    /// 格式确定时每个分量的来源。
    pub provenance: Vec<Provenance>,
    pub diags: Vec<Diagnostic>,
}

/// D-1 满位豁免：单位与位数各自只有一个文件声明值、任何分量都没有冲突、零省略未声明（也没有 decimal
/// 声明：KiCad 在零省略位置写 decimal 与定宽坐标矛盾），且全部需要格式才能解码的数字串（孔坐标、R 增量、
/// G00–G03 的 X / Y 与 A / I / J、G85 两端）都恰为 整数位 + 小数位 位、没有无法解析的坐标数字串或坐标行
/// 时，LZ 与 TZ 的取值逐一相同，零省略按 TZ。只看文件声明，用户覆盖给出的单位或位数不触发豁免。
fn full_width_zeros(scan: &Scan<'_>, sets: &Sets<'_>) -> Option<ZeroMode> {
    let (int_digits, dec_digits) = single(&sets.digits)?;
    let exempt = !sets.conflict()
        && sets.zeros.is_empty()
        && sets.decimal.is_empty()
        && single(&sets.unit).is_some()
        && scan.digits.undecodable.is_none()
        && scan
            .digits
            .all_full_width(usize::from(int_digits) + usize::from(dec_digits));
    exempt.then_some(ZeroMode::Tz)
}

/// 按声明与覆盖判定格式。
pub(super) fn decide(scan: &Scan<'_>, ovr: Option<FormatSpec>, path: &str) -> Decision {
    let sets = Sets::new(&scan.decls);
    let needs_fixed = scan.digits.count > 0;
    let decimal_declared = !sets.decimal.is_empty();
    let exempt = full_width_zeros(scan, &sets);
    let declared = sets
        .resolve(None, exempt)
        .format(needs_fixed, decimal_declared);
    let effective = sets.resolve(ovr, exempt);
    let format = effective.format(needs_fixed, decimal_declared);
    let mut diags = Vec::new();
    if sets.conflict() || declared.is_none() {
        // 只有覆盖才使格式确定时，诊断仍输出，chosen 指向覆盖
        let chosen = if declared.is_none() {
            format.and(effective.spec())
        } else {
            None
        };
        diags.push(ambiguity(scan, &sets, path, format.is_none(), chosen));
    }
    if let Some(spec) = ovr {
        diags.extend(override_applied(&sets, spec, path));
    }
    let provenance = format
        .map(|f| provenance(&sets, ovr, f, exempt.is_some(), path))
        .unwrap_or_default();
    Decision {
        format,
        provenance,
        diags,
    }
}

/// 覆盖值是否使该文件的格式确定。
pub(super) fn resolved_by(scan: &Scan<'_>, ovr: FormatSpec) -> bool {
    let sets = Sets::new(&scan.decls);
    sets.resolve(Some(ovr), full_width_zeros(scan, &sets))
        .format(scan.digits.count > 0, !sets.decimal.is_empty())
        .is_some()
}

/// excellon_format_undeclared / excellon_format_conflict。
fn ambiguity(
    scan: &Scan<'_>,
    sets: &Sets<'_>,
    path: &str,
    blocked: bool,
    chosen: Option<FormatSpec>,
) -> Diagnostic {
    let needs_fixed = scan.digits.count > 0;
    // 需要定长格式，或零省略 / 位数本身有冲突时，候选给出完整的 unit / zeros / digits
    let full = needs_fixed || sets.zeros.len() > 1 || sets.digits.len() > 1;
    let mut specs = candidate_specs(sets, &scan.digits, full);
    let chosen_index = chosen.map(|spec| {
        let spec = if full {
            spec
        } else {
            FormatSpec {
                zeros: None,
                digits: None,
                ..spec
            }
        };
        specs.iter().position(|s| *s == spec).unwrap_or_else(|| {
            // 覆盖值不在候选表中：追加为候选
            specs.push(spec);
            specs.len() - 1
        })
    });
    let mut candidates: Vec<Candidate> = specs
        .iter()
        .map(|&spec| candidate(scan, sets, spec, path))
        .collect();
    rescore(&mut candidates);
    let (code, message, spans) = if sets.conflict() {
        (
            ExcellonCode::FormatConflict,
            conflict_message(sets),
            conflict_spans(sets, path),
        )
    } else {
        (
            ExcellonCode::FormatUndeclared,
            undeclared_message(sets, needs_fixed),
            undeclared_spans(scan, sets, path),
        )
    };
    let diag = spans
        .into_iter()
        .fold(Diagnostic::new(code, message), Diagnostic::with_span);
    let mut diag = specs
        .iter()
        .fold(diag.with_candidates(candidates), |diag, &spec| {
            diag.with_resolve(ResolveArg::file_override(
                "excellon_format",
                path,
                &format_value(spec),
            ))
        });
    if blocked {
        diag = diag.blocking(BLOCKED_FIELDS.iter().map(|f| format!("file:{path}/{f}")));
    }
    match chosen_index {
        Some(index) => diag
            .with_chosen(index, Source::UserOverride)
            .expect("UserOverride is a format declaration and the index comes from the candidates"),
        None => diag,
    }
}

/// 候选：已声明的分量固定，按表序；只给 unit 时为 [inch, metric]。
fn candidate_specs(sets: &Sets<'_>, stats: &DigitStats, full: bool) -> Vec<FormatSpec> {
    if !full {
        return [LengthUnit::Inch, LengthUnit::Mm]
            .into_iter()
            .filter(|&unit| allows(&sets.unit, unit))
            .map(|unit| FormatSpec {
                unit,
                zeros: None,
                digits: None,
            })
            .collect();
    }
    let mut rows: Vec<FormatSpec> = CANDIDATE_TABLE
        .iter()
        .filter(|&&(unit, zeros, int_digits, dec_digits)| {
            allows(&sets.unit, unit)
                && allows(&sets.zeros, zeros)
                && allows(&sets.digits, (int_digits, dec_digits))
        })
        .map(|&row| table_spec(row))
        .collect();
    if rows.is_empty() {
        // 声明值不在表中：用声明值替换表中对应的分量
        for (unit, zeros, int_digits, dec_digits) in CANDIDATE_TABLE {
            for unit in choices(&sets.unit, unit) {
                for zeros in choices(&sets.zeros, zeros) {
                    for digits in choices(&sets.digits, (int_digits, dec_digits)) {
                        let spec = FormatSpec {
                            unit,
                            zeros: Some(zeros),
                            digits: Some(digits),
                        };
                        if !rows.contains(&spec) {
                            rows.push(spec);
                        }
                    }
                }
            }
        }
    }
    if sets.digits.is_empty() {
        // 只保留 整数位 + 小数位 ≥ 已观察最大位数的候选，再合并取值完全相同的候选
        rows.retain(|&spec| width(spec) >= stats.max_len());
        rows = merge_equivalent(rows);
    }
    let mut out: Vec<FormatSpec> = Vec::new();
    for spec in rows {
        // 全部数字串都是满位时 LZ 与 TZ 解码相同：只保留表中靠前的一个
        let twin = sets.zeros.is_empty()
            && stats.all_full_width(width(spec))
            && out
                .iter()
                .any(|kept| kept.unit == spec.unit && kept.digits == spec.digits);
        if !twin {
            out.push(spec);
        }
    }
    out
}

/// 取值完全相同的候选只保留表序靠前的一个（D-4）：宽度都已不小于最长位数时，TZ 按小数位右对齐，
/// 小数位相同的 TZ 读法逐一同值；LZ 按整数位左对齐，整数位相同的 LZ 读法逐一同值。
fn merge_equivalent(rows: Vec<FormatSpec>) -> Vec<FormatSpec> {
    let mut out: Vec<FormatSpec> = Vec::new();
    for spec in rows {
        let same = out.iter().any(|kept| {
            kept.unit == spec.unit
                && kept.zeros == spec.zeros
                && match (spec.zeros, kept.digits, spec.digits) {
                    (Some(ZeroMode::Tz), Some((_, a)), Some((_, b))) => a == b,
                    (Some(ZeroMode::Lz), Some((a, _)), Some((b, _))) => a == b,
                    _ => false,
                }
        });
        if !same {
            out.push(spec);
        }
    }
    out
}

fn table_spec((unit, zeros, int_digits, dec_digits): (LengthUnit, ZeroMode, u8, u8)) -> FormatSpec {
    FormatSpec {
        unit,
        zeros: Some(zeros),
        digits: Some((int_digits, dec_digits)),
    }
}

/// 分量未声明，或 value 是声明值之一。
fn allows<T: PartialEq>(values: &Values<'_, T>, value: T) -> bool {
    values.is_empty() || values.iter().any(|(v, _)| *v == value)
}

/// 分量的可选值：已声明时为全部声明值，否则为表中的值。
fn choices<T: Copy>(values: &Values<'_, T>, table: T) -> Vec<T> {
    if values.is_empty() {
        vec![table]
    } else {
        values.iter().map(|(v, _)| *v).collect()
    }
}

/// 整数位 + 小数位（没有位数时为 0）。
fn width(spec: FormatSpec) -> usize {
    spec.digits.map_or(0, |(int_digits, dec_digits)| {
        usize::from(int_digits) + usize::from(dec_digits)
    })
}

/// 一个候选：interpretation、证据与用该候选重新解码得到的后果预览。
fn candidate(scan: &Scan<'_>, sets: &Sets<'_>, spec: FormatSpec, path: &str) -> Candidate {
    let mut evidence = digit_evidence(&scan.digits, spec, path);
    evidence.extend(declaration_evidence(sets, spec, path));
    Candidate {
        interpretation: overrides::interpretation(spec),
        evidence,
        consequence: consequence(scan, spec, path),
        confidence: Confidence::Low,
        recommended: false,
    }
}

/// 位数分布证据（Source::GeometryEvidence）：只有全部数字串都恰为 整数位 + 小数位 位时才支持（有不满位的
/// 数字串时最长位数说明不了位数，记为中性，只保留候选宽度 ≥ 最长位数的过滤，D-4）；TZ 省略前导零、
/// LZ 省略尾随零，出现不满位却带前导 / 尾随零的数字串时反对。
fn digit_evidence(stats: &DigitStats, spec: FormatSpec, path: &str) -> Vec<Evidence> {
    let (Some(zeros), Some((int_digits, dec_digits))) = (spec.zeros, spec.digits) else {
        return Vec::new();
    };
    let width = width(spec);
    let mut out = Vec::new();
    if let Some((len, pos)) = stats.longest.filter(|_| stats.all_full_width(width)) {
        out.push(digit_note(
            Stance::Supports,
            pos,
            path,
            format!(
                "digits: the longest coordinate without a decimal point has {len} digits, \
                 matching {int_digits}:{dec_digits}; every such coordinate has all digits, so lz \
                 and tz read the same"
            ),
        ));
    }
    let (omitted, which) = match zeros {
        ZeroMode::Tz => (stats.lead_zero, "leading"),
        ZeroMode::Lz => (stats.trail_zero, "trailing"),
    };
    if let Some((len, pos)) = omitted.filter(|&(len, _)| len < width) {
        out.push(digit_note(
            Stance::Contradicts,
            pos,
            path,
            format!(
                "digits: a coordinate with a {which} zero has only {len} of {width} digits, \
                 but {} omits {which} zeros",
                zeros_text(zeros)
            ),
        ));
    }
    out
}

fn digit_note(stance: Stance, pos: SrcPos, path: &str, detail: String) -> Evidence {
    Evidence {
        stance,
        provenance: Provenance {
            source: Source::GeometryEvidence,
            span: Some(pos.to_span(path)),
            detail: Some(detail),
        },
    }
}

/// 冲突分量的声明对候选的立场（只作说明，不计入 confidence）。
fn declaration_evidence(sets: &Sets<'_>, spec: FormatSpec, path: &str) -> Vec<Evidence> {
    let mut out = Vec::new();
    if sets.unit.len() > 1 {
        stances(&mut out, &sets.unit, Some(spec.unit), path, |u| {
            format!("unit={}", unit_text(u))
        });
    }
    if sets.zeros.len() > 1 {
        stances(&mut out, &sets.zeros, spec.zeros, path, |z| {
            format!("zeros={}", zeros_text(z))
        });
    }
    if sets.digits.len() > 1 {
        stances(&mut out, &sets.digits, spec.digits, path, |d| {
            format!("digits={}", digits_text(d))
        });
    }
    out
}

fn stances<T: Copy + PartialEq>(
    out: &mut Vec<Evidence>,
    values: &Values<'_, T>,
    candidate: Option<T>,
    path: &str,
    label: impl Fn(T) -> String,
) {
    for (value, decls) in values {
        let stance = if candidate == Some(*value) {
            Stance::Supports
        } else {
            Stance::Contradicts
        };
        for decl in decls {
            out.push(Evidence {
                stance,
                provenance: declared(decl, path, label(*value)),
            });
        }
    }
}

/// 用候选格式重新执行得到的后果预览：孔位 / 槽孔包围盒与孔径范围（nm）。
fn consequence(
    scan: &Scan<'_>,
    spec: FormatSpec,
    path: &str,
) -> BTreeMap<String, ConsequenceValue> {
    let exec = body::execute(scan, Some(spec.format()), path);
    let bbox = exec.bbox();
    let range = exec.diameter_range();
    let values: [(&str, Option<Nm>); 4] = [
        ("bbox_width_nm", bbox.and_then(|b| b.width())),
        ("bbox_height_nm", bbox.and_then(|b| b.height())),
        ("min_tool_diameter_nm", range.map(|(min, _)| min)),
        ("max_tool_diameter_nm", range.map(|(_, max)| max)),
    ];
    values
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), ConsequenceValue::int(value?.0)?)))
        .collect()
}

/// 按证据评定 confidence 与 recommended，只看 GeometryEvidence 与 Sidecar（声明证据不计分）：
/// - 有 rerank 的几何印证时取最后一次的等级，存在其他反对证据时降一级；
/// - 否则有支持且无反对为 Medium，其余为 Low；
/// - recommended 仅在唯一最高 confidence（且不是 Low）时为 true。
pub(super) fn rescore(candidates: &mut [Candidate]) {
    for candidate in candidates.iter_mut() {
        let scored: Vec<&Evidence> = candidate
            .evidence
            .iter()
            .filter(|e| {
                matches!(
                    e.provenance.source,
                    Source::GeometryEvidence | Source::Sidecar
                )
            })
            .collect();
        let geometry = scored.iter().rev().find_map(|e| rerank::level_of(e));
        let plain = || scored.iter().filter(|e| rerank::level_of(e).is_none());
        let contradicted = plain().any(|e| e.stance == Stance::Contradicts);
        let supported = plain().any(|e| e.stance == Stance::Supports);
        candidate.confidence = match geometry {
            Some(level) if contradicted => lower(level),
            Some(level) => level,
            None if supported && !contradicted => Confidence::Medium,
            None => Confidence::Low,
        };
    }
    // Confidence 的顺序为 High < Medium < Low
    let best = candidates.iter().map(|c| c.confidence).min();
    let ties = candidates
        .iter()
        .filter(|c| Some(c.confidence) == best)
        .count();
    for candidate in candidates.iter_mut() {
        candidate.recommended = ties == 1
            && Some(candidate.confidence) == best
            && candidate.confidence != Confidence::Low;
    }
}

fn lower(level: Confidence) -> Confidence {
    match level {
        Confidence::High => Confidence::Medium,
        Confidence::Medium | Confidence::Low => Confidence::Low,
    }
}

fn undeclared_message(sets: &Sets<'_>, needs_fixed: bool) -> String {
    let mut missing = Vec::new();
    if sets.unit.is_empty() {
        missing.push("unit");
    }
    if needs_fixed && sets.zeros.is_empty() {
        missing.push("zero suppression");
    }
    if needs_fixed && sets.digits.is_empty() {
        missing.push("digits");
    }
    let why = if needs_fixed {
        " (coordinates without a decimal point need unit, zero suppression and digits)"
    } else {
        ""
    };
    format!(
        "Excellon number format is not declared: missing {}{why}; hits, slots and tool diameters \
         are withheld until excellon_format is given (no vendor default is assumed)",
        missing.join(", ")
    )
}

fn conflict_message(sets: &Sets<'_>) -> String {
    let mut parts = Vec::new();
    describe(&mut parts, "unit", &sets.unit, |u| unit_text(u).to_owned());
    describe(&mut parts, "zeros", &sets.zeros, |z| {
        zeros_text(z).to_owned()
    });
    describe(&mut parts, "digits", &sets.digits, digits_text);
    format!(
        "conflicting Excellon format declarations: {}",
        parts.join("; ")
    )
}

fn describe<T: Copy>(
    parts: &mut Vec<String>,
    name: &str,
    values: &Values<'_, T>,
    text: impl Fn(T) -> String,
) {
    if values.len() > 1 {
        let list: Vec<String> = values
            .iter()
            .map(|(value, decls)| {
                let line = decls.first().map_or(0, |decl| decl.pos.line);
                format!("{} (line {line})", text(*value))
            })
            .collect();
        parts.push(format!("{name} {}", list.join(" vs ")));
    }
}

/// 冲突诊断的 span：冲突分量的全部声明，按文件位置排序。
fn conflict_spans(sets: &Sets<'_>, path: &str) -> Vec<Span> {
    let mut decls: Vec<&Decl> = Vec::new();
    for (conflicting, list) in [
        (sets.unit.len() > 1, flatten(&sets.unit)),
        (sets.zeros.len() > 1, flatten(&sets.zeros)),
        (sets.digits.len() > 1, flatten(&sets.digits)),
    ] {
        if conflicting {
            decls.extend(list);
        }
    }
    decls.sort_by_key(|decl| decl.pos.byte_start);
    decls.iter().map(|decl| decl.pos.to_span(path)).collect()
}

fn flatten<'d, T>(values: &Values<'d, T>) -> Vec<&'d Decl> {
    values
        .iter()
        .flat_map(|(_, decls)| decls.iter().copied())
        .collect()
}

/// 未声明诊断的 span：第一条需要格式的坐标（没有时为第一条 tool 定义或坐标，再没有时为文件开头），
/// 其后是已有的声明。
fn undeclared_spans(scan: &Scan<'_>, sets: &Sets<'_>, path: &str) -> Vec<Span> {
    let first = scan
        .digits
        .first
        .or(scan.first_dependent)
        .map_or_else(|| file_start(path), |pos| pos.to_span(path));
    std::iter::once(first)
        .chain(sets.all().iter().map(|decl| decl.pos.to_span(path)))
        .collect()
}

fn file_start(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

/// excellon_override_applied：覆盖值与文件声明不同。
fn override_applied(sets: &Sets<'_>, spec: FormatSpec, path: &str) -> Option<Diagnostic> {
    let mut changes = Vec::new();
    let mut first: Option<SrcPos> = None;
    differ(
        &mut changes,
        &mut first,
        "unit",
        &sets.unit,
        Some(spec.unit),
        |u| unit_text(u).to_owned(),
    );
    differ(
        &mut changes,
        &mut first,
        "zeros",
        &sets.zeros,
        spec.zeros,
        |z| zeros_text(z).to_owned(),
    );
    differ(
        &mut changes,
        &mut first,
        "digits",
        &sets.digits,
        spec.digits,
        digits_text,
    );
    let pos = first?;
    let message = format!(
        "excellon_format override {} replaces the file's declaration ({})",
        format_value(spec),
        changes.join(", ")
    );
    Some(Diagnostic::new(ExcellonCode::OverrideApplied, message).with_span(pos.to_span(path)))
}

fn differ<T: Copy + PartialEq>(
    changes: &mut Vec<String>,
    first: &mut Option<SrcPos>,
    name: &str,
    values: &Values<'_, T>,
    value: Option<T>,
    text: impl Fn(T) -> String,
) {
    let Some(value) = value else {
        return;
    };
    for (declared, decls) in values {
        if *declared == value {
            continue;
        }
        changes.push(format!("{name} {} -> {}", text(*declared), text(value)));
        for decl in decls {
            if first.is_none_or(|pos| decl.pos.byte_start < pos.byte_start) {
                *first = Some(decl.pos);
            }
        }
    }
}

/// 格式确定时每个分量的来源；零省略来自满位豁免（D-1）时，按位数声明记录“未声明；满位”。
fn provenance(
    sets: &Sets<'_>,
    ovr: Option<FormatSpec>,
    format: ExcellonFormat,
    exempt: bool,
    path: &str,
) -> Vec<Provenance> {
    let mut out = Vec::new();
    origin(
        &mut out,
        ovr.map(|o| o.unit),
        &sets.unit,
        path,
        &format!("unit={}", unit_text(format.unit)),
    );
    match format.number {
        NumberFormat::Fixed {
            zeros,
            int_digits,
            dec_digits,
        } => {
            let overridden = ovr.and_then(|o| o.zeros);
            if overridden.is_none() && sets.zeros.is_empty() && exempt {
                let width = u16::from(int_digits) + u16::from(dec_digits);
                let detail = format!(
                    "zeros=not declared; full width: every coordinate without a decimal point has \
                     all {width} digits of {int_digits}:{dec_digits}, so zero suppression does not \
                     affect any value (decoded as tz)"
                );
                if let Some((_, decls)) = sets.digits.first() {
                    out.extend(
                        decls
                            .iter()
                            .map(|decl| declared(decl, path, detail.clone())),
                    );
                }
            } else {
                origin(
                    &mut out,
                    overridden,
                    &sets.zeros,
                    path,
                    &format!("zeros={}; {}", zeros_text(zeros), zero_mode_rule(zeros)),
                );
            }
            origin(
                &mut out,
                ovr.and_then(|o| o.digits),
                &sets.digits,
                path,
                &format!("digits={}", digits_text((int_digits, dec_digits))),
            );
        }
        NumberFormat::Decimal => {
            out.extend(
                sets.decimal
                    .iter()
                    .map(|decl| declared(decl, path, "number=decimal".to_owned())),
            );
        }
    }
    out
}

/// 一个分量的来源：覆盖给出时为 UserOverride，否则为给出该值的全部声明。
fn origin<T>(
    out: &mut Vec<Provenance>,
    overridden: Option<T>,
    values: &Values<'_, T>,
    path: &str,
    detail: &str,
) {
    if overridden.is_some() {
        out.push(Provenance {
            source: Source::UserOverride,
            span: None,
            detail: Some(detail.to_owned()),
        });
    } else if let Some((_, decls)) = values.first() {
        out.extend(
            decls
                .iter()
                .map(|decl| declared(decl, path, detail.to_owned())),
        );
    }
}

fn declared(decl: &Decl, path: &str, detail: String) -> Provenance {
    Provenance {
        source: decl.source,
        span: Some(decl.pos.to_span(path)),
        detail: Some(detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_equivalent_keeps_first_value_reading() {
        let spec =
            |unit, zeros, int_digits, dec_digits| table_spec((unit, zeros, int_digits, dec_digits));
        let (inch, mm) = (LengthUnit::Inch, LengthUnit::Mm);
        let (tz, lz) = (ZeroMode::Tz, ZeroMode::Lz);
        let rows = vec![
            spec(inch, tz, 2, 4),
            spec(inch, tz, 3, 4),
            spec(mm, lz, 3, 3),
            spec(mm, lz, 3, 4),
            spec(mm, tz, 3, 3),
            spec(inch, lz, 2, 4),
        ];
        assert_eq!(
            merge_equivalent(rows),
            [
                spec(inch, tz, 2, 4),
                spec(mm, lz, 3, 3),
                spec(mm, tz, 3, 3),
                spec(inch, lz, 2, 4),
            ]
        );
    }

    #[test]
    fn invalid_digit_string_marks_undecodable() {
        let at = |line: u32| SrcPos {
            byte_start: 0,
            byte_end: 0,
            line,
            col: 1,
        };
        let mut a = DigitStats::default();
        a.add(b"1.2.3", at(1));
        assert_eq!(a.count, 0);
        assert_eq!(a.undecodable, Some(at(1)));
        a.add(b"0125", at(2));
        assert_eq!(a.count, 1);
        assert_eq!(a.undecodable, Some(at(1)));

        let mut b = DigitStats::default();
        b.add(b"1-2", at(3));
        assert_eq!(b.undecodable, Some(at(3)));
        assert_eq!(b.count, 0);

        let mut c = DigitStats::default();
        for text in [&b"1.5"[..], b"1.", b".5", b"0000"] {
            c.add(text, at(4));
        }
        assert_eq!(c.undecodable, None);
        assert_eq!(c.count, 0);
    }
}
