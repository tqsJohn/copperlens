//! audit findings：每个 scope 的发现收集（[`FindingSink`]）、截断、检查级 verdict 聚合、finding id 与
//! 确定性排序，以及 audit 的 data（[`AuditData`]）。所有者：TASK-007
//!
//! - 检查对每个 scope（板 / 层）建一个 [`FindingSink`]，逐个实体推入 [`FindingDraft`]：pass 只计数；
//!   fail / uncertain 计数并保留“最差”的前 [`FINDINGS_PER_SCOPE_MAX`] 条，
//!   其余不列出；suppressed 只计截断（超出 FINDINGS_PER_SCOPE_MAX 而未列出的 fail / uncertain 发现）。
//!   最差优先的键为 (verdict 秩 fail < uncertain, severity 秩 error < warning, rank_key, location.x,
//!   location.y, tie_key, 推入序号)；
//! - [`assemble`] 把各检查的 [`ScopeReport`] 按 (AuditCheck 声明顺序, scope：board 先于 layer、layer
//!   按 path 字节序) 排序，逐 scope 聚合 verdict，并按同一顺序列出 findings、分配内容键 id
//!   `"<check>@<scope 名>:<x>,<y>"`（scope 名为 layer path 或 "board"；重复的 id 依次加 "#2"、"#3"…）；
//! - findings 不影响退出码：status 只由诊断的 affected_outputs 决定。

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Serialize, Serializer};

use copperlens_model::interval::BoundKind;
use copperlens_model::json::checked_json_int;
use copperlens_model::nm::Point;
use copperlens_model::source::Span;
use copperlens_spec::envelope::CommandError;
use copperlens_spec::request::AuditCheck;

use super::context::{Basis, SelectorContext, SelectorValue};
use super::judge::{
    judge_beyond, CheckVerdict, Comparator, DecidedOn, Judgement, RuleSeverity, Threshold,
    ThresholdSet, Unit,
};
use super::profile::Profile;
use crate::measure::Length;

/// 每个 (检查, scope) 最多列出的 finding 条数；suppressed 只计截断，即超出本上限而未列出的条数。
pub const FINDINGS_PER_SCOPE_MAX: usize = 100;

/// scope 没有任何被测实体（检查级 verdict 为 not_applicable）。
const NOTHING_MEASURED: &str = "nothing_measured";

/// 检查结果的范围：整板，或一个层（path）。JSON 为 `"board"` / `"layer:<path>"`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Board,
    Layer(String),
}

impl Scope {
    /// finding id 中的 scope 名：layer path 或 "board"。
    fn name(&self) -> &str {
        match self {
            Scope::Board => "board",
            Scope::Layer(path) => path,
        }
    }

    /// board 先于 layer，layer 按 path 字节序。
    fn cmp_key(&self, other: &Scope) -> Ordering {
        match (self, other) {
            (Scope::Board, Scope::Board) => Ordering::Equal,
            (Scope::Board, Scope::Layer(_)) => Ordering::Less,
            (Scope::Layer(_), Scope::Board) => Ordering::Greater,
            (Scope::Layer(a), Scope::Layer(b)) => a.as_bytes().cmp(b.as_bytes()),
        }
    }
}

impl Serialize for Scope {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Scope::Board => s.serialize_str("board"),
            Scope::Layer(path) => s.serialize_str(&format!("layer:{path}")),
        }
    }
}

/// finding 的测量值（与 measure 的 [`Length`] 同形，另有 unit；upper 为 null 表示无上界）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MeasuredOut {
    pub value: i64,
    pub lower: i64,
    pub upper: Option<i64>,
    pub unit: Unit,
    pub bound_kind: BoundKind,
    pub uncertain: bool,
    pub uncertain_reasons: Vec<&'static str>,
    pub method: &'static str,
}

impl MeasuredOut {
    /// measure 的长度结果（nm）。
    pub fn from_length(l: &Length) -> MeasuredOut {
        MeasuredOut {
            value: l.value.0,
            lower: l.lower.0,
            upper: Some(l.upper.0),
            unit: Unit::Nm,
            bound_kind: l.bound_kind,
            uncertain: l.uncertain,
            uncertain_reasons: l.uncertain_reasons.clone(),
            method: l.method,
        }
    }
}

/// finding 的阈值：全部候选（选择器未知时有多个）。comparator 取第一个候选的比较方式，severity 取
/// 候选中最严重者；没有候选时两者为 null。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThresholdOut {
    comparator: Option<Comparator>,
    severity: Option<RuleSeverity>,
    candidates: Vec<ThresholdCandidateOut>,
}

/// 一个候选阈值：lower = ⌊lo⌋、upper = ⌈hi⌉（nm / µdeg 整数），exact 表示阈值恰为该整数。profile 未提供
/// 阈值的候选 text / lower / upper / unit / exact 为 null；超出 JSON 安全整数范围的端点为 null（text
/// 仍给出原文）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ThresholdCandidateOut {
    text: Option<String>,
    lower: Option<i64>,
    upper: Option<i64>,
    unit: Option<Unit>,
    exact: Option<bool>,
    rule: Option<String>,
    source: Option<String>,
}

/// i128 → JSON 安全整数。
fn json_int(v: i128) -> Option<i64> {
    i64::try_from(v).ok().and_then(checked_json_int)
}

impl ThresholdCandidateOut {
    fn new(threshold: Option<&Threshold>, rule: Option<String>, source: Option<String>) -> Self {
        let Some(t) = threshold else {
            return ThresholdCandidateOut {
                text: None,
                lower: None,
                upper: None,
                unit: None,
                exact: None,
                rule,
                source,
            };
        };
        ThresholdCandidateOut {
            text: Some(t.text.clone()),
            lower: json_int(t.lo.floor()),
            upper: json_int(t.hi.ceil()),
            unit: Some(t.unit),
            exact: Some(t.lo == t.hi && t.lo.den() == 1),
            rule,
            source,
        }
    }
}

impl ThresholdOut {
    pub fn from_set(set: &ThresholdSet) -> ThresholdOut {
        let candidates = set
            .candidates
            .iter()
            .map(|c| {
                ThresholdCandidateOut::new(c.threshold.as_ref(), c.rule.clone(), c.source.clone())
            })
            .collect();
        ThresholdOut {
            comparator: set.candidates.first().map(|c| c.comparator),
            severity: set
                .candidates
                .iter()
                .map(|c| c.severity)
                .min_by_key(|s| severity_rank(Some(*s))),
            candidates,
        }
    }
}

/// 检查推入 sink 的一条发现（每个被评估的实体一条）。
///
/// rank_key 越小越差：2·measured.lower（平局时依次比较 location 与 tie_key）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingDraft {
    pub layers: Vec<String>,
    pub location: Point,
    pub measured: MeasuredOut,
    pub threshold: ThresholdOut,
    pub judgement: Judgement,
    pub rank_key: i128,
    pub tie_key: [u64; 6],
    pub basis: BTreeMap<&'static str, String>,
    pub evidence: Vec<Span>,
}

/// verdict 秩：fail 先于 uncertain。
fn verdict_rank(v: CheckVerdict) -> u8 {
    match v {
        CheckVerdict::Fail => 0,
        _ => 1,
    }
}

/// severity 秩：error 先于 warning，未知最后。
fn severity_rank(s: Option<RuleSeverity>) -> u8 {
    match s {
        Some(RuleSeverity::Error) => 0,
        Some(RuleSeverity::Warning) => 1,
        None => 2,
    }
}

/// 最差优先的比较（不含推入序号）。
fn worse_first(a: &FindingDraft, b: &FindingDraft) -> Ordering {
    let key = |d: &FindingDraft| {
        (
            verdict_rank(d.judgement.verdict),
            severity_rank(d.threshold.severity),
            d.rank_key,
            d.location.x,
            d.location.y,
            d.tie_key,
        )
    };
    key(a).cmp(&key(b))
}

/// scope 级原因的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Note {
    /// 覆盖缺失（[`FindingSink::coverage_loss`]），输出到 coverage_loss。
    CoverageLoss,
    /// 半径外实体非 pass 时的判定原因（[`FindingSink::count_beyond`]），输出到 scope reasons。
    Beyond,
}

/// 一个 (检查, scope) 的发现收集器。
#[derive(Debug)]
pub struct FindingSink {
    check: AuditCheck,
    scope: Scope,
    pass: u64,
    fail: u64,
    uncertain: u64,
    /// scope 级原因 (种类, 原因)：去重，同一种类内按字典序输出。两类合为一个集合，使 FindingSink（经
    /// [`ScopeResult::Evaluated`] 作为 Err 返回）不超过 clippy result_large_err 的上限。
    notes: BTreeSet<(Note, &'static str)>,
    /// (推入序号, draft)；超过 2 × FINDINGS_PER_SCOPE_MAX 时截到最差的 FINDINGS_PER_SCOPE_MAX 条。
    kept: Vec<(u64, FindingDraft)>,
    pushed: u64,
}

impl FindingSink {
    pub fn new(check: AuditCheck, scope: Scope) -> FindingSink {
        FindingSink {
            check,
            scope,
            pass: 0,
            fail: 0,
            uncertain: 0,
            notes: BTreeSet::new(),
            kept: Vec::new(),
            pushed: 0,
        }
    }

    /// 推入一条发现：Pass 只计数；Fail / Uncertain 计数并参与“最差前 100 条”的保留。NotApplicable /
    /// Blocked 的判定不应推入；若推入，按 uncertain 计数（判定改为 uncertain，reasons 加
    /// `judgement_<verdict>`）并记 coverage_loss `judgement_<verdict>`。
    pub fn push(&mut self, mut d: FindingDraft) {
        let demoted = match d.judgement.verdict {
            CheckVerdict::Pass => {
                self.pass = self.pass.saturating_add(1);
                return;
            }
            CheckVerdict::Fail => {
                self.fail = self.fail.saturating_add(1);
                None
            }
            CheckVerdict::Uncertain => {
                self.uncertain = self.uncertain.saturating_add(1);
                None
            }
            CheckVerdict::NotApplicable => Some("judgement_not_applicable"),
            CheckVerdict::Blocked => Some("judgement_blocked"),
        };
        if let Some(reason) = demoted {
            self.uncertain = self.uncertain.saturating_add(1);
            self.coverage_loss(reason);
            d.judgement.verdict = CheckVerdict::Uncertain;
            d.judgement.decided_on = None;
            d.judgement.reasons.push(reason);
            d.judgement.reasons.sort_unstable();
            d.judgement.reasons.dedup();
        }
        self.kept.push((self.pushed, d));
        self.pushed = self.pushed.saturating_add(1);
        if self.kept.len() >= 2 * FINDINGS_PER_SCOPE_MAX {
            self.truncate();
        }
    }

    /// 记录一项覆盖缺失（去重、按字典序输出）：该 scope 不能判 pass。
    pub fn coverage_loss(&mut self, reason: &'static str) {
        self.notes.insert((Note::CoverageLoss, reason));
    }

    /// 批量累加 pass 计数（只用于已由 judge 判定为 pass 的实体，如 acid_trap 的已判定轮廓）；
    /// 半径外未逐个评估的实体用 [`FindingSink::count_beyond`]。不产生 finding。
    pub fn count_pass(&mut self, n: u64) {
        self.pass = self.pass.saturating_add(n);
    }

    /// 阈值模式中半径外、未逐个评估的 n 个实体：按 [`judge_beyond`] 判定后批量计数，不产生 finding。
    /// 非 pass 时计入 uncertain，判定原因记入 scope reasons。n = 0 时不做任何事。
    /// 这些实体计入 counts，不产生 finding，不计入 suppressed。
    pub fn count_beyond(&mut self, n: u64, set: &ThresholdSet, coverage_loss: bool) {
        if n == 0 {
            return;
        }
        let j = judge_beyond(set, coverage_loss);
        if j.verdict == CheckVerdict::Pass {
            self.pass = self.pass.saturating_add(n);
        } else {
            self.uncertain = self.uncertain.saturating_add(n);
            self.notes
                .extend(j.reasons.into_iter().map(|r| (Note::Beyond, r)));
        }
    }

    /// 半径外、未逐个评估、且另有原因必须判 uncertain 的 n 个实体（如 copper_to_edge 的板外铜岛）：先按
    /// [`judge_beyond`] 取候选集合规则的原因，再加 reason，全部计入 uncertain、原因记入 scope reasons；
    /// 不产生 finding，不计入 suppressed。n = 0 时不做任何事。
    pub fn count_beyond_uncertain(
        &mut self,
        n: u64,
        set: &ThresholdSet,
        coverage_loss: bool,
        reason: &'static str,
    ) {
        if n == 0 {
            return;
        }
        let j = judge_beyond(set, coverage_loss);
        self.uncertain = self.uncertain.saturating_add(n);
        self.notes.extend(
            j.reasons
                .into_iter()
                .chain([reason])
                .map(|r| (Note::Beyond, r)),
        );
    }

    /// 排序并只留最差的 FINDINGS_PER_SCOPE_MAX 条。
    fn truncate(&mut self) {
        self.kept
            .sort_by(|(sa, a), (sb, b)| worse_first(a, b).then(sa.cmp(sb)));
        self.kept.truncate(FINDINGS_PER_SCOPE_MAX);
    }

    /// (计数, coverage_loss, 半径外实体的判定原因, 按最差优先排好的列出项, 截断数)。
    fn finish(
        mut self,
    ) -> (
        Counts,
        Vec<&'static str>,
        Vec<&'static str>,
        Vec<FindingDraft>,
        u64,
    ) {
        self.truncate();
        let truncated = self
            .pushed
            .saturating_sub(u64::try_from(self.kept.len()).unwrap_or(u64::MAX));
        let counts = Counts {
            pass: self.pass,
            fail: self.fail,
            uncertain: self.uncertain,
        };
        let notes = |kind: Note| {
            self.notes
                .iter()
                .filter(|&&(k, _)| k == kind)
                .map(|&(_, r)| r)
                .collect()
        };
        (
            counts,
            notes(Note::CoverageLoss),
            notes(Note::Beyond),
            self.kept.into_iter().map(|(_, d)| d).collect(),
            truncated,
        )
    }
}

/// 一个 scope 的检查结果。
#[derive(Debug)]
pub enum ScopeResult {
    Evaluated(FindingSink),
    /// 已有阻断诊断登记该 scope 的输出（`layer:<path>/audit/<check>` 或 `board:board/audit/<check>`）。
    Blocked,
    NotApplicable(&'static str),
}

#[derive(Debug)]
pub struct ScopeReport {
    pub scope: Scope,
    pub result: ScopeResult,
}

/// audit 的 data。
#[derive(Debug, Serialize)]
pub struct AuditData {
    profile: ProfileOut,
    context: ContextOut,
    checks: Vec<CheckEntry>,
    findings: Vec<Finding>,
}

impl AuditData {
    /// 全部列出的 findings（全局排序，id 已分配）。
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

#[derive(Debug, Serialize)]
struct ProfileOut {
    base: Option<&'static str>,
    overlay: Option<OverlayOut>,
    profile_schema: u32,
    sources: Vec<SourceOut>,
}

#[derive(Debug, Serialize)]
struct OverlayOut {
    file: String,
    id: String,
}

#[derive(Debug, Serialize)]
struct SourceOut {
    r#ref: String,
    url: String,
    fetched: String,
}

#[derive(Debug, Serialize)]
struct ContextOut {
    copper_weight: SelectorOut<&'static str>,
    mask_color: SelectorOut<&'static str>,
    edge_type: SelectorOut<&'static str>,
    layer_count: SelectorOut<u32>,
}

#[derive(Debug, Serialize)]
struct SelectorOut<T> {
    value: Option<T>,
    basis: Basis,
}

impl<T> SelectorOut<T> {
    fn new<U: Copy>(v: &SelectorValue<U>, f: impl Fn(U) -> T) -> SelectorOut<T> {
        SelectorOut {
            value: v.value.map(f),
            basis: v.basis,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Counts {
    pass: u64,
    fail: u64,
    uncertain: u64,
}

/// 一个 (检查, scope) 的检查级结果。Blocked / NotApplicable 的 counts、listed、suppressed 为 null。
///
/// - suppressed 只计截断：推入的 fail / uncertain 发现中超出 FINDINGS_PER_SCOPE_MAX 而未列出的条数；
/// - 半径外未逐个评估的实体（count_beyond）计入 counts，不列出，不计入 suppressed，原因见 scope reasons；
/// - 不变式：counts.fail + counts.uncertain = listed + suppressed + 半径外非 pass 实体数。
#[derive(Debug, Serialize)]
struct CheckEntry {
    check: &'static str,
    scope: Scope,
    verdict: CheckVerdict,
    severity: Option<RuleSeverity>,
    counts: Option<Counts>,
    listed: Option<usize>,
    suppressed: Option<u64>,
    coverage_loss: Vec<&'static str>,
    reasons: Vec<&'static str>,
    worst: Option<String>,
}

/// 一条列出的发现（verdict 为 fail 或 uncertain）。
#[derive(Debug, Serialize)]
pub struct Finding {
    pub id: String,
    check: &'static str,
    pub layers: Vec<String>,
    pub location: Point,
    measured: MeasuredOut,
    threshold: ThresholdOut,
    pub verdict: CheckVerdict,
    decided_on: Option<DecidedOn>,
    reasons: Vec<&'static str>,
    basis: BTreeMap<&'static str, String>,
    evidence: Vec<Span>,
}

/// 组装 data：各检查的 scope 结果按 (检查, scope) 排序、聚合 verdict、列出 findings 并分配 id。
///
/// 不变量破坏（sink 的检查 / scope 与所属报告不一致、同一 (检查, scope) 出现两次）为 internal。
pub fn assemble(
    profile: &Profile,
    context: &SelectorContext,
    reports: Vec<(AuditCheck, Vec<ScopeReport>)>,
) -> Result<AuditData, CommandError> {
    let mut rows: Vec<(AuditCheck, ScopeReport)> = reports
        .into_iter()
        .flat_map(|(check, scopes)| scopes.into_iter().map(move |r| (check, r)))
        .collect();
    rows.sort_by(|(ca, a), (cb, b)| ca.cmp(cb).then_with(|| a.scope.cmp_key(&b.scope)));
    if let Some(w) = rows
        .windows(2)
        .find(|w| w[0].0 == w[1].0 && w[0].1.scope == w[1].1.scope)
    {
        return Err(CommandError::internal(format!(
            "audit check {} reported scope {} twice",
            w[0].0.as_str(),
            w[0].1.scope.name()
        )));
    }

    let mut ids: BTreeMap<String, u32> = BTreeMap::new();
    let mut checks = Vec::with_capacity(rows.len());
    let mut findings = Vec::new();
    for (check, report) in rows {
        let entry = match report.result {
            ScopeResult::Blocked => {
                CheckEntry::unevaluated(check, report.scope, CheckVerdict::Blocked, Vec::new())
            }
            ScopeResult::NotApplicable(reason) => CheckEntry::unevaluated(
                check,
                report.scope,
                CheckVerdict::NotApplicable,
                vec![reason],
            ),
            ScopeResult::Evaluated(sink) => {
                if sink.check != check || sink.scope != report.scope {
                    return Err(CommandError::internal(format!(
                        "audit check {} returned a sink for {} / {} under scope {}",
                        check.as_str(),
                        sink.check.as_str(),
                        sink.scope.name(),
                        report.scope.name()
                    )));
                }
                let (counts, coverage_loss, beyond_reasons, listed, truncated) = sink.finish();
                let first = findings.len();
                findings.extend(
                    listed
                        .into_iter()
                        .map(|d| Finding::new(check, &report.scope, d, &mut ids)),
                );
                CheckEntry::evaluated(
                    check,
                    report.scope,
                    counts,
                    coverage_loss,
                    beyond_reasons,
                    truncated,
                    &findings[first..],
                )
            }
        };
        checks.push(entry);
    }

    Ok(AuditData {
        profile: ProfileOut {
            base: profile.base.map(|b| b.as_str()),
            overlay: profile.overlay.as_ref().map(|o| OverlayOut {
                file: o.file.clone(),
                id: o.id.clone(),
            }),
            // profile_schema 只有 1（profile 解析器只接受 1）
            profile_schema: 1,
            sources: profile
                .sources
                .iter()
                .map(|s| SourceOut {
                    r#ref: s.r#ref.clone(),
                    url: s.url.clone(),
                    fetched: s.fetched.clone(),
                })
                .collect(),
        },
        context: ContextOut {
            copper_weight: SelectorOut::new(&context.copper_weight, |v| v.as_str()),
            mask_color: SelectorOut::new(&context.mask_color, |v| v.as_str()),
            edge_type: SelectorOut::new(&context.edge_type, |v| v.as_str()),
            layer_count: SelectorOut::new(&context.layer_count, |v| v),
        },
        checks,
        findings,
    })
}

impl Finding {
    /// id = `"<check>@<scope 名>:<x>,<y>"`；ids 记录已分配的基础 id，重复时加 "#n"。
    fn new(
        check: AuditCheck,
        scope: &Scope,
        d: FindingDraft,
        ids: &mut BTreeMap<String, u32>,
    ) -> Finding {
        let base = format!(
            "{}@{}:{},{}",
            check.as_str(),
            scope.name(),
            d.location.x.0,
            d.location.y.0
        );
        let count = ids.entry(base.clone()).or_insert(0);
        *count += 1;
        let id = if *count == 1 {
            base
        } else {
            format!("{base}#{count}")
        };
        Finding {
            id,
            check: check.as_str(),
            layers: d.layers,
            location: d.location,
            measured: d.measured,
            threshold: d.threshold,
            verdict: d.judgement.verdict,
            decided_on: d.judgement.decided_on,
            reasons: d.judgement.reasons,
            basis: d.basis,
            evidence: d.evidence,
        }
    }

    fn severity(&self) -> Option<RuleSeverity> {
        self.threshold.severity
    }
}

impl CheckEntry {
    fn unevaluated(
        check: AuditCheck,
        scope: Scope,
        verdict: CheckVerdict,
        reasons: Vec<&'static str>,
    ) -> CheckEntry {
        CheckEntry {
            check: check.as_str(),
            scope,
            verdict,
            severity: None,
            counts: None,
            listed: None,
            suppressed: None,
            coverage_loss: Vec::new(),
            reasons,
            worst: None,
        }
    }

    /// listed：该 scope 列出的 findings（最差优先）；beyond_reasons：半径外实体的判定原因，fail /
    /// uncertain 时作为 scope reasons；truncated：截断数（[`FindingSink::finish`]），即 suppressed。
    fn evaluated(
        check: AuditCheck,
        scope: Scope,
        counts: Counts,
        coverage_loss: Vec<&'static str>,
        beyond_reasons: Vec<&'static str>,
        truncated: u64,
        listed: &[Finding],
    ) -> CheckEntry {
        let (verdict, reasons) = if counts.fail > 0 {
            (CheckVerdict::Fail, beyond_reasons)
        } else if counts.uncertain > 0 || !coverage_loss.is_empty() {
            (CheckVerdict::Uncertain, beyond_reasons)
        } else if counts.pass > 0 {
            (CheckVerdict::Pass, Vec::new())
        } else {
            (CheckVerdict::NotApplicable, vec![NOTHING_MEASURED])
        };
        let has_fail = listed.iter().any(|f| f.verdict == CheckVerdict::Fail);
        let severity = listed
            .iter()
            .filter(|f| !has_fail || f.verdict == CheckVerdict::Fail)
            .filter_map(Finding::severity)
            .min_by_key(|s| severity_rank(Some(*s)));
        CheckEntry {
            check: check.as_str(),
            scope,
            verdict,
            severity,
            counts: Some(counts),
            listed: Some(listed.len()),
            suppressed: Some(truncated),
            coverage_loss,
            reasons,
            worst: listed.first().map(|f| f.id.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::context::SelectorValue;
    use crate::audit::judge::{parse_threshold, ThresholdCandidate};
    use crate::audit::profile::builtin;
    use copperlens_model::nm::Nm;
    use copperlens_spec::request::ProfileId;

    fn context() -> SelectorContext {
        SelectorContext {
            copper_weight: SelectorValue {
                value: None,
                basis: Basis::Unknown,
            },
            mask_color: SelectorValue {
                value: None,
                basis: Basis::Unknown,
            },
            edge_type: SelectorValue {
                value: None,
                basis: Basis::Unknown,
            },
            layer_count: SelectorValue {
                value: Some(2),
                basis: Basis::Identify,
            },
        }
    }

    fn threshold() -> ThresholdOut {
        ThresholdOut::from_set(&ThresholdSet {
            candidates: vec![ThresholdCandidate {
                threshold: Some(parse_threshold("0.1mm").unwrap()),
                comparator: Comparator::MinInclusive,
                severity: RuleSeverity::Error,
                rule: Some("jlcpcb/rules/0".to_owned()),
                source: Some("J1".to_owned()),
            }],
            ambiguity: Vec::new(),
        })
    }

    /// 一条 copper_spacing 发现：rank_key = 2·lower，位置 (x, y)。
    fn draft(verdict: CheckVerdict, lower: i64, x: i64, y: i64) -> FindingDraft {
        FindingDraft {
            layers: vec!["F_Cu.gbr".to_owned()],
            location: Point { x: Nm(x), y: Nm(y) },
            measured: MeasuredOut {
                value: lower,
                lower,
                upper: Some(lower + 1),
                unit: Unit::Nm,
                bound_kind: BoundKind::Proven,
                uncertain: false,
                uncertain_reasons: Vec::new(),
                method: "test",
            },
            threshold: threshold(),
            judgement: Judgement {
                verdict,
                decided_on: (verdict == CheckVerdict::Fail).then_some(DecidedOn::Upper),
                reasons: Vec::new(),
            },
            rank_key: 2 * i128::from(lower),
            tie_key: [0; 6],
            basis: BTreeMap::from([("net_basis", "geometric_island".to_owned())]),
            evidence: Vec::new(),
        }
    }

    fn layer() -> Scope {
        Scope::Layer("F_Cu.gbr".to_owned())
    }

    fn sink_with(drafts: impl IntoIterator<Item = FindingDraft>) -> FindingSink {
        let mut sink = FindingSink::new(AuditCheck::CopperSpacing, layer());
        for d in drafts {
            sink.push(d);
        }
        sink
    }

    fn assemble_one(sink: FindingSink) -> AuditData {
        let report = ScopeReport {
            scope: layer(),
            result: ScopeResult::Evaluated(sink),
        };
        assemble(
            &builtin(ProfileId::Jlcpcb),
            &context(),
            vec![(AuditCheck::CopperSpacing, vec![report])],
        )
        .unwrap()
    }

    #[test]
    fn sink_keeps_the_worst_hundred_and_counts_the_rest_as_suppressed() {
        // rank_key 0..150 以乱序推入（37 与 150 互素）
        let data = assemble_one(sink_with(
            (0..150).map(|i| draft(CheckVerdict::Fail, (i * 37) % 150, i, 0)),
        ));
        let entry = &data.checks[0];
        assert_eq!(entry.listed, Some(FINDINGS_PER_SCOPE_MAX));
        assert_eq!(entry.suppressed, Some(50));
        assert_eq!(data.findings.len(), FINDINGS_PER_SCOPE_MAX);
        let worst = data
            .findings
            .iter()
            .find(|f| Some(&f.id) == entry.worst.as_ref())
            .unwrap();
        assert_eq!(worst.measured.lower, 0);
        assert_eq!(data.findings[0].id, *entry.worst.as_ref().unwrap());
        let lowers: Vec<i64> = data.findings.iter().map(|f| f.measured.lower).collect();
        assert_eq!(lowers, (0..100).collect::<Vec<i64>>());
    }

    #[test]
    fn duplicate_locations_get_numbered_ids() {
        let data = assemble_one(sink_with([
            draft(CheckVerdict::Fail, 10, 1, 2),
            draft(CheckVerdict::Fail, 20, 1, 2),
        ]));
        let ids: Vec<&str> = data.findings().iter().map(|f| f.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "copper_spacing@F_Cu.gbr:1,2",
                "copper_spacing@F_Cu.gbr:1,2#2"
            ]
        );
        assert_eq!(data.findings()[0].layers, ["F_Cu.gbr"]);
        assert_eq!(data.findings()[0].verdict, CheckVerdict::Fail);
    }

    #[test]
    fn scope_verdict_aggregates_counts_and_coverage_loss() {
        let verdict = |sink: FindingSink| {
            let data = assemble_one(sink);
            (data.checks[0].verdict, data.checks[0].reasons.clone())
        };
        let pass_only = sink_with([draft(CheckVerdict::Pass, 200_000, 0, 0)]);
        assert_eq!(verdict(pass_only), (CheckVerdict::Pass, vec![]));

        let mut lossy = sink_with([draft(CheckVerdict::Pass, 200_000, 0, 0)]);
        lossy.coverage_loss("non_round_draws");
        assert_eq!(verdict(lossy), (CheckVerdict::Uncertain, vec![]));

        let mixed = sink_with([
            draft(CheckVerdict::Pass, 200_000, 0, 0),
            draft(CheckVerdict::Uncertain, 100_000, 0, 0),
            draft(CheckVerdict::Fail, 50_000, 0, 0),
        ]);
        assert_eq!(verdict(mixed), (CheckVerdict::Fail, vec![]));

        let empty = sink_with([]);
        assert_eq!(
            verdict(empty),
            (CheckVerdict::NotApplicable, vec![NOTHING_MEASURED])
        );
    }

    #[test]
    fn push_order_does_not_change_the_output() {
        let drafts: Vec<FindingDraft> = (0..250)
            .map(|i| {
                let verdict = if i % 3 == 0 {
                    CheckVerdict::Uncertain
                } else if i % 3 == 1 {
                    CheckVerdict::Fail
                } else {
                    CheckVerdict::Pass
                };
                draft(verdict, (i * 7) % 40, i % 5, i % 11)
            })
            .collect();
        let forward = assemble_one(sink_with(drafts.clone()));
        let backward = assemble_one(sink_with(drafts.into_iter().rev()));
        assert_eq!(
            serde_json::to_string(&forward).unwrap(),
            serde_json::to_string(&backward).unwrap()
        );
        assert_eq!(forward.checks[0].suppressed, Some(167 - 100));
    }

    #[test]
    fn count_pass_makes_scope_pass() {
        let mut sink = FindingSink::new(AuditCheck::CopperSpacing, layer());
        sink.count_pass(3);
        let data = assemble_one(sink);
        assert_eq!(data.checks[0].verdict, CheckVerdict::Pass);
        assert_eq!(
            data.checks[0].counts,
            Some(Counts {
                pass: 3,
                fail: 0,
                uncertain: 0
            })
        );
    }

    #[test]
    fn count_beyond_reports_scope_reasons() {
        // 缺阈值的候选集合：半径外实体不能计为通过
        let partial = ThresholdSet {
            candidates: [Some("0.2mm"), None]
                .into_iter()
                .map(|t| ThresholdCandidate {
                    threshold: t.map(|t| parse_threshold(t).unwrap()),
                    comparator: Comparator::MinInclusive,
                    severity: RuleSeverity::Error,
                    rule: None,
                    source: None,
                })
                .collect(),
            ambiguity: vec!["edge_type_undeclared"],
        };
        let mut sink = FindingSink::new(AuditCheck::CopperSpacing, layer());
        sink.count_beyond(0, &partial, false);
        assert_eq!((sink.pass, sink.fail, sink.uncertain), (0, 0, 0));
        assert!(sink.notes.is_empty());
        sink.count_beyond(3, &partial, false);
        let data = assemble_one(sink);
        let entry = &data.checks[0];
        assert_eq!(entry.verdict, CheckVerdict::Uncertain);
        assert_eq!(
            entry.counts,
            Some(Counts {
                pass: 0,
                fail: 0,
                uncertain: 3
            })
        );
        assert_eq!(
            entry.reasons,
            ["edge_type_undeclared", "threshold_not_provided"]
        );
        assert!(data.findings.is_empty());
        assert_eq!(entry.listed, Some(0));
        assert_eq!(entry.suppressed, Some(0));
        assert!(entry.worst.is_none());
    }

    #[test]
    fn count_beyond_uncertain_adds_reason() {
        let set = |thresholds: [Option<&str>; 2]| ThresholdSet {
            candidates: thresholds
                .into_iter()
                .map(|t| ThresholdCandidate {
                    threshold: t.map(|t| parse_threshold(t).unwrap()),
                    comparator: Comparator::MinInclusive,
                    severity: RuleSeverity::Error,
                    rule: None,
                    source: None,
                })
                .collect(),
            ambiguity: vec!["edge_type_undeclared"],
        };
        let full = set([Some("0.2mm"), Some("0.4mm")]);
        let outside = "copper_outside_outline";

        // n = 0：不做任何事
        let mut sink = FindingSink::new(AuditCheck::CopperSpacing, layer());
        sink.count_beyond_uncertain(0, &full, false, outside);
        assert_eq!((sink.pass, sink.fail, sink.uncertain), (0, 0, 0));
        assert!(sink.notes.is_empty());

        // judge_beyond 为 pass 时也提升为 uncertain，只多 reason
        sink.count_beyond_uncertain(2, &full, false, outside);
        let data = assemble_one(sink);
        let entry = &data.checks[0];
        assert_eq!(entry.verdict, CheckVerdict::Uncertain);
        assert_eq!(
            entry.counts,
            Some(Counts {
                pass: 0,
                fail: 0,
                uncertain: 2
            })
        );
        assert_eq!(entry.reasons, [outside]);
        assert!(data.findings.is_empty());
        assert_eq!(entry.suppressed, Some(0));

        // coverage_loss：保留 judge_beyond 的原因
        let mut sink = FindingSink::new(AuditCheck::CopperSpacing, layer());
        sink.count_beyond_uncertain(2, &full, true, outside);
        assert_eq!(
            assemble_one(sink).checks[0].reasons,
            [outside, "coverage_loss"]
        );

        // 部分候选缺阈值：集合规则的原因同样保留
        let mut sink = FindingSink::new(AuditCheck::CopperSpacing, layer());
        sink.count_beyond_uncertain(1, &set([Some("0.2mm"), None]), false, outside);
        assert_eq!(
            assemble_one(sink).checks[0].reasons,
            [outside, "edge_type_undeclared", "threshold_not_provided"]
        );
    }

    #[test]
    fn beyond_entities_are_not_suppressed() {
        // 150 条 fail 发现（列出 100、截断 50）+ 3 个半径外未定实体：suppressed 只计截断
        let partial = ThresholdSet {
            candidates: [Some("0.2mm"), None]
                .into_iter()
                .map(|t| ThresholdCandidate {
                    threshold: t.map(|t| parse_threshold(t).unwrap()),
                    comparator: Comparator::MinInclusive,
                    severity: RuleSeverity::Error,
                    rule: None,
                    source: None,
                })
                .collect(),
            ambiguity: vec!["edge_type_undeclared"],
        };
        let mut sink = sink_with((0..150).map(|i| draft(CheckVerdict::Fail, i, i, 0)));
        sink.count_beyond(3, &partial, false);
        let data = assemble_one(sink);
        let entry = &data.checks[0];
        assert_eq!(
            entry.counts,
            Some(Counts {
                pass: 0,
                fail: 150,
                uncertain: 3
            })
        );
        assert_eq!(entry.listed, Some(100));
        assert_eq!(entry.suppressed, Some(50));
        assert_eq!(entry.verdict, CheckVerdict::Fail);
        assert_eq!(
            entry.reasons,
            ["edge_type_undeclared", "threshold_not_provided"]
        );
    }

    #[test]
    fn non_decisive_judgements_count_as_uncertain_with_coverage_loss() {
        let data = assemble_one(sink_with([draft(CheckVerdict::Blocked, 10, 0, 0)]));
        let entry = &data.checks[0];
        assert_eq!(entry.verdict, CheckVerdict::Uncertain);
        assert_eq!(entry.coverage_loss, ["judgement_blocked"]);
        assert_eq!(data.findings[0].verdict, CheckVerdict::Uncertain);
        assert_eq!(data.findings[0].reasons, ["judgement_blocked"]);
    }

    #[test]
    fn checks_are_ordered_by_check_then_scope_and_unevaluated_scopes_have_null_counts() {
        let reports = vec![
            (
                AuditCheck::MaskBridge,
                vec![ScopeReport {
                    scope: Scope::Board,
                    result: ScopeResult::Blocked,
                }],
            ),
            (
                AuditCheck::CopperSpacing,
                vec![
                    ScopeReport {
                        scope: Scope::Layer("b.gbr".to_owned()),
                        result: ScopeResult::NotApplicable("fewer_than_two_islands"),
                    },
                    ScopeReport {
                        scope: Scope::Layer("a.gbr".to_owned()),
                        result: ScopeResult::Blocked,
                    },
                ],
            ),
        ];
        let data = assemble(&builtin(ProfileId::Jlcpcb), &context(), reports).unwrap();
        let json = serde_json::to_value(&data.checks).unwrap();
        let rows: Vec<(String, String, String)> = json
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["check"].as_str().unwrap().to_owned(),
                    c["scope"].as_str().unwrap().to_owned(),
                    c["verdict"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("copper_spacing", "layer:a.gbr", "blocked"),
                ("copper_spacing", "layer:b.gbr", "not_applicable"),
                ("mask_bridge", "board", "blocked"),
            ]
            .map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()))
        );
        assert!(json[0]["counts"].is_null() && json[0]["listed"].is_null());
        assert_eq!(
            json[1]["reasons"],
            serde_json::json!(["fewer_than_two_islands"])
        );
    }

    #[test]
    fn threshold_out_rounds_outward_and_marks_missing_candidates() {
        let out = ThresholdOut::from_set(&ThresholdSet {
            candidates: vec![
                ThresholdCandidate {
                    threshold: None,
                    comparator: Comparator::MinInclusive,
                    severity: RuleSeverity::Warning,
                    rule: None,
                    source: None,
                },
                ThresholdCandidate {
                    threshold: Some(parse_threshold("0.0001mil").unwrap()),
                    comparator: Comparator::MinInclusive,
                    severity: RuleSeverity::Error,
                    rule: Some("p/rules/1".to_owned()),
                    source: None,
                },
            ],
            ambiguity: Vec::new(),
        });
        let json = serde_json::to_value(&out).unwrap();
        assert_eq!(json["severity"], "error");
        assert_eq!(json["comparator"], "min_inclusive");
        assert!(json["candidates"][0]["text"].is_null());
        // 0.0001 mil = 2.54 nm
        assert_eq!(json["candidates"][1]["lower"], 2);
        assert_eq!(json["candidates"][1]["upper"], 3);
        assert_eq!(json["candidates"][1]["exact"], false);
    }
}
