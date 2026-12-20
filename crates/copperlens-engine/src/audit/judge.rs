//! audit 判定：测量区间与阈值的有理精确比较。所有者：TASK-004
//!
//! - 测量值是区间 [lower, upper]（nm 或 µdeg），upper 可能无界（None）；
//! - 阈值是有理区间 [lo, hi]（精确阈值 lo = hi；B 的角度阈值由 CORDIC 给出 lo < hi）；
//! - 比较全部是 [`Rational`] 的精确比较（256 位交叉乘），不经浮点，不加容差带；
//! - pass 必须被证明（区间整体满足阈值），fail 必须被证明（区间整体违反阈值），其余为 uncertain；
//! - 选择器未知时 [`ThresholdSet`] 含多个候选：各候选判定一致才取之，否则 uncertain，不取最严。
//!
//! reasons 按字典序去重输出（确定性）。

use std::cmp::Ordering;

use copperlens_geom::flatten::mul_wide;
use copperlens_geom::polygon::SCALE_S;
use copperlens_geom::spacing::UNBOUNDED2;
use copperlens_model::decimal::parse_decimal;
use serde::Serialize;

use crate::measure::Length;

/// 区间跨越阈值：既不能证明 pass，也不能证明 fail。
pub const INTERVAL_STRADDLES_THRESHOLD: &str = "interval_straddles_threshold";
/// 区间满足阈值，但该检查有覆盖缺失（未测到的部分可能违规），不能判 pass。
pub const COVERAGE_LOSS: &str = "coverage_loss";
/// 至少一个候选没有阈值（profile 未提供）。
pub const THRESHOLD_NOT_PROVIDED: &str = "threshold_not_provided";
/// 多个候选判定不一致，且调用方没有给出歧义来源。
pub const RULE_OVERLAP: &str = "rule_overlap";
/// 测量单位与阈值单位不一致（防御，正常路径不出现）。
pub const UNIT_MISMATCH: &str = "unit_mismatch";

/// 有理数 num / den：den > 0，约分后存储。`Ord` 为精确的数值比较。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    num: i128,
    den: i128,
}

impl Rational {
    /// num / den 约分并把符号放到分子上；den == 0 或结果超出 i128 时返回 None。
    pub fn new(num: i128, den: i128) -> Option<Rational> {
        if den == 0 {
            return None;
        }
        let g = gcd(num.unsigned_abs(), den.unsigned_abs());
        let negative = (num < 0) != (den < 0);
        let magnitude = num.unsigned_abs() / g;
        let num = if negative {
            0i128.checked_sub_unsigned(magnitude)?
        } else {
            i128::try_from(magnitude).ok()?
        };
        let den = i128::try_from(den.unsigned_abs() / g).ok()?;
        Some(Rational { num, den })
    }

    /// 整数 v（den = 1）。
    pub fn from_int(v: i64) -> Rational {
        Rational {
            num: i128::from(v),
            den: 1,
        }
    }

    pub fn num(&self) -> i128 {
        self.num
    }

    pub fn den(&self) -> i128 {
        self.den
    }

    /// ⌊num / den⌋。
    pub fn floor(&self) -> i128 {
        // den > 0：欧几里得除法即向下取整
        self.num.div_euclid(self.den)
    }

    /// ⌈num / den⌉。
    pub fn ceil(&self) -> i128 {
        let q = self.num.div_euclid(self.den);
        // 有余数时 den ≥ 2，q ≤ i128::MAX / 2，加 1 不会溢出
        if self.num.rem_euclid(self.den) == 0 {
            q
        } else {
            q + 1
        }
    }
}

impl Ord for Rational {
    /// a/b 与 c/d（b、d > 0）的比较等价于 a·d 与 c·b 的比较：先比符号，同号时比较绝对值的
    /// 256 位乘积，负数时结果取反。
    fn cmp(&self, other: &Rational) -> Ordering {
        let sign = self.num.signum().cmp(&other.num.signum());
        if sign != Ordering::Equal || self.num == 0 {
            return sign;
        }
        let lhs = mul_wide(self.num.unsigned_abs(), other.den.unsigned_abs());
        let rhs = mul_wide(other.num.unsigned_abs(), self.den.unsigned_abs());
        if self.num > 0 {
            lhs.cmp(&rhs)
        } else {
            rhs.cmp(&lhs)
        }
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Rational) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 最大公约数；b > 0 时结果 ≥ 1。
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// 测量与阈值的单位：长度为 nm，角度为 µdeg。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Nm,
    Udeg,
}

/// 阈值的比较方式：min_inclusive 要求测量值不小于阈值，min_exclusive 要求大于阈值（距离 / 角度
/// 下限类检查只有这两种）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparator {
    MinInclusive,
    MinExclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckVerdict {
    Pass,
    Fail,
    Uncertain,
    Blocked,
    NotApplicable,
}

/// pass / fail 由区间的哪一端决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecidedOn {
    Lower,
    Upper,
}

/// 阈值：有理区间 [lo, hi]（精确时 lo = hi），text 为 profile 中的原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Threshold {
    pub lo: Rational,
    pub hi: Rational,
    pub unit: Unit,
    pub text: String,
}

/// 解析阈值文本 `<decimal>(mm|mil|um|deg)`：长度换算到 nm，角度换算到 µdeg，结果为精确有理数
/// （lo = hi）。负数或非法文本返回 Err（`invalid threshold '<text>': <原因>`）。
pub fn parse_threshold(text: &str) -> Result<Threshold, String> {
    let invalid = |reason: &str| format!("invalid threshold '{text}': {reason}");
    // (后缀, 每单位的 nm / µdeg 数, 单位)；1 mil = 25.4 µm
    const UNITS: [(&str, i128, Unit); 4] = [
        ("mm", 1_000_000, Unit::Nm),
        ("mil", 25_400, Unit::Nm),
        ("um", 1_000, Unit::Nm),
        ("deg", 1_000_000, Unit::Udeg),
    ];
    let (number, per_unit, unit) = UNITS
        .iter()
        .find_map(|&(suffix, per_unit, unit)| {
            text.strip_suffix(suffix)
                .map(|number| (number, per_unit, unit))
        })
        .ok_or_else(|| invalid("expected a decimal number followed by mm, mil, um or deg"))?;
    let decimal = parse_decimal(number).map_err(|e| invalid(&e.to_string()))?;
    if decimal.mantissa < 0 {
        return Err(invalid("negative values are not allowed"));
    }
    let value = 10i128
        .checked_pow(decimal.scale)
        .and_then(|den| Rational::new(decimal.mantissa.checked_mul(per_unit)?, den))
        .ok_or_else(|| invalid("value out of range"))?;
    Ok(Threshold {
        lo: value,
        hi: value,
        unit,
        text: text.to_owned(),
    })
}

/// 一个候选阈值；threshold 为 None 表示 profile 对该选择器组合没有提供阈值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThresholdCandidate {
    pub threshold: Option<Threshold>,
    pub comparator: Comparator,
    pub severity: RuleSeverity,
    pub rule: Option<String>,
    pub source: Option<String>,
}

/// 一次判定的全部候选阈值；ambiguity 为产生多个候选的原因（如 `copper_weight_undeclared`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThresholdSet {
    pub candidates: Vec<ThresholdCandidate>,
    pub ambiguity: Vec<&'static str>,
}

/// 测量区间 [lower, upper]；upper 为 None 表示无上界。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasuredInterval {
    pub lower: Rational,
    pub upper: Option<Rational>,
    pub unit: Unit,
}

impl MeasuredInterval {
    /// measure 的长度结果（整数 nm 区间）。
    pub fn from_length(l: &Length) -> MeasuredInterval {
        MeasuredInterval {
            lower: Rational::from_int(l.lower.0),
            upper: Some(Rational::from_int(l.upper.0)),
            unit: Unit::Nm,
        }
    }

    /// 2 倍缩放单位的区间 [lower2, upper2] → nm 有理区间（x / (2·SCALE_S)）；
    /// upper2 ≥ [`UNBOUNDED2`] 表示无上界。lower2 > upper2 或溢出时返回 None。
    pub fn from_scaled2(lower2: i128, upper2: i128) -> Option<MeasuredInterval> {
        if lower2 > upper2 {
            return None;
        }
        let den = i128::from(SCALE_S).checked_mul(2)?;
        let upper = if upper2 >= UNBOUNDED2 {
            None
        } else {
            Some(Rational::new(upper2, den)?)
        };
        Some(MeasuredInterval {
            lower: Rational::new(lower2, den)?,
            upper,
            unit: Unit::Nm,
        })
    }
}

/// 判定结果；decided_on 只在 pass / fail 时给出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    pub verdict: CheckVerdict,
    pub decided_on: Option<DecidedOn>,
    pub reasons: Vec<&'static str>,
}

impl Judgement {
    fn new(
        verdict: CheckVerdict,
        decided_on: Option<DecidedOn>,
        reasons: Vec<&'static str>,
    ) -> Judgement {
        Judgement {
            verdict,
            decided_on,
            reasons: sorted(reasons),
        }
    }
}

/// 字典序去重。
fn sorted(mut reasons: Vec<&'static str>) -> Vec<&'static str> {
    reasons.sort_unstable();
    reasons.dedup();
    reasons
}

/// 单个阈值的判定：
///
/// - min_inclusive：fail ⇔ upper < t.lo；pass ⇔ lower ≥ t.hi；
/// - min_exclusive：fail ⇔ upper ≤ t.lo；pass ⇔ lower > t.hi；
///
/// 无上界时 upper 相关的条件都不成立。pass 且 coverage_loss → uncertain(`coverage_loss`)；
/// 其余 → uncertain(`interval_straddles_threshold`)。fail 不受 coverage_loss 影响。
pub fn judge_one(
    m: &MeasuredInterval,
    t: &Threshold,
    cmp: Comparator,
    coverage_loss: bool,
) -> Judgement {
    if m.unit != t.unit {
        return Judgement::new(CheckVerdict::Blocked, None, vec![UNIT_MISMATCH]);
    }
    let upper_is = |test: fn(&Rational, &Rational) -> bool, bound: &Rational| {
        m.upper.as_ref().is_some_and(|u| test(u, bound))
    };
    let (fail, pass) = match cmp {
        Comparator::MinInclusive => (
            upper_is(Rational::lt, &t.lo).then_some(DecidedOn::Upper),
            (m.lower >= t.hi).then_some(DecidedOn::Lower),
        ),
        Comparator::MinExclusive => (
            upper_is(Rational::le, &t.lo).then_some(DecidedOn::Upper),
            (m.lower > t.hi).then_some(DecidedOn::Lower),
        ),
    };
    match (fail, pass) {
        (Some(on), _) => Judgement::new(CheckVerdict::Fail, Some(on), Vec::new()),
        (None, Some(_)) if coverage_loss => {
            Judgement::new(CheckVerdict::Uncertain, None, vec![COVERAGE_LOSS])
        }
        (None, Some(on)) => Judgement::new(CheckVerdict::Pass, Some(on), Vec::new()),
        (None, None) => Judgement::new(
            CheckVerdict::Uncertain,
            None,
            vec![INTERVAL_STRADDLES_THRESHOLD],
        ),
    }
}

/// 候选集合的判定：
///
/// - 没有候选或全部候选没有阈值 → not_applicable(`threshold_not_provided`)；
/// - 部分候选没有阈值 → uncertain（ambiguity + `threshold_not_provided`），不判 pass / fail；
/// - 各候选判定一致 → 取之（reasons 合并，decided_on 取第一个候选的）；
/// - 不一致 → uncertain（ambiguity；为空时 `rule_overlap`），不取最严。
pub fn judge(m: &MeasuredInterval, set: &ThresholdSet, coverage_loss: bool) -> Judgement {
    judge_set(set, |t, cmp| judge_one(m, t, cmp, coverage_loss))
}

/// 未逐个评估的实体：前提是调用方保证这些实体的真值满足全部下限类阈值。调用方有三类：
///
/// - threshold_spacing 搜索半径外的实体：真值 > radius_nm ≥ 每个候选的 hi（radius_nm 为
///   `threshold_spacing::radius_nm` 的结果）；
/// - acid_trap 没有标记顶点的轮廓：全部顶点的 S-B 区间判 pass 或可证凸（空气侧角 ≥ 180°，acid_trap
///   阈值 ≤ 180deg）；
/// - `FindingSink::count_beyond_uncertain`（copper_to_edge 半径外的板外铜岛）：先取本函数按候选集合规则
///   给出的原因，再加 `copper_outside_outline` 强制 uncertain，不会把 fail 降级、不绕过集合语义。
///
/// 每个有阈值的候选都是下限类比较，必然满足（pass；coverage_loss 时 uncertain(`coverage_loss`)）；
/// 候选集合规则与 [`judge`] 相同（部分缺阈值 → uncertain，全部缺 → not_applicable）。
pub fn judge_beyond(set: &ThresholdSet, coverage_loss: bool) -> Judgement {
    judge_set(set, |_, _| {
        if coverage_loss {
            Judgement::new(CheckVerdict::Uncertain, None, vec![COVERAGE_LOSS])
        } else {
            Judgement::new(CheckVerdict::Pass, Some(DecidedOn::Lower), Vec::new())
        }
    })
}

/// 候选集合规则（[`judge`] 与 [`judge_beyond`] 共用）；one 给出单个有阈值候选的判定。
fn judge_set(set: &ThresholdSet, one: impl Fn(&Threshold, Comparator) -> Judgement) -> Judgement {
    let provided: Vec<&Threshold> = set
        .candidates
        .iter()
        .filter_map(|c| c.threshold.as_ref())
        .collect();
    if provided.is_empty() {
        return Judgement::new(
            CheckVerdict::NotApplicable,
            None,
            vec![THRESHOLD_NOT_PROVIDED],
        );
    }
    if provided.len() < set.candidates.len() {
        let mut reasons = set.ambiguity.clone();
        reasons.push(THRESHOLD_NOT_PROVIDED);
        return Judgement::new(CheckVerdict::Uncertain, None, reasons);
    }
    let judgements: Vec<Judgement> = set
        .candidates
        .iter()
        .zip(&provided)
        .map(|(c, t)| one(t, c.comparator))
        .collect();
    let first = &judgements[0];
    if judgements.iter().all(|j| j.verdict == first.verdict) {
        let reasons = judgements
            .iter()
            .flat_map(|j| j.reasons.iter().copied())
            .collect();
        return Judgement::new(first.verdict, first.decided_on, reasons);
    }
    let reasons = if set.ambiguity.is_empty() {
        vec![RULE_OVERLAP]
    } else {
        set.ambiguity.clone()
    };
    Judgement::new(CheckVerdict::Uncertain, None, reasons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(num: i128, den: i128) -> Rational {
        Rational::new(num, den).unwrap()
    }

    fn nm(lower: i64, upper: i64) -> MeasuredInterval {
        MeasuredInterval {
            lower: Rational::from_int(lower),
            upper: Some(Rational::from_int(upper)),
            unit: Unit::Nm,
        }
    }

    fn verdict(m: &MeasuredInterval, text: &str, cmp: Comparator) -> Judgement {
        judge_one(m, &parse_threshold(text).unwrap(), cmp, false)
    }

    fn candidate(text: Option<&str>) -> ThresholdCandidate {
        ThresholdCandidate {
            threshold: text.map(|t| parse_threshold(t).unwrap()),
            comparator: Comparator::MinInclusive,
            severity: RuleSeverity::Error,
            rule: None,
            source: None,
        }
    }

    fn set(texts: &[Option<&str>], ambiguity: Vec<&'static str>) -> ThresholdSet {
        ThresholdSet {
            candidates: texts.iter().map(|&t| candidate(t)).collect(),
            ambiguity,
        }
    }

    #[test]
    fn threshold_units_convert_exactly() {
        let exact = |text: &str| {
            let t = parse_threshold(text).unwrap();
            assert_eq!(t.lo, t.hi, "{text}");
            assert_eq!(t.text, text);
            (t.lo.num(), t.lo.den(), t.unit)
        };
        assert_eq!(exact("0.10mm"), (100_000, 1, Unit::Nm));
        assert_eq!(exact("3.5mil"), (88_900, 1, Unit::Nm));
        assert_eq!(exact("0.1524mm"), (152_400, 1, Unit::Nm));
        assert_eq!(exact("0.0001um"), (1, 10, Unit::Nm));
        assert_eq!(exact("45deg"), (45_000_000, 1, Unit::Udeg));
        assert_eq!(exact("0mm"), (0, 1, Unit::Nm));
    }

    #[test]
    fn threshold_rejects_invalid_text() {
        for text in ["-1mm", "1in", "abc", "mm", "1e3mm", " 1mm", "1 mm", ""] {
            let err = parse_threshold(text).unwrap_err();
            assert!(
                err.starts_with(&format!("invalid threshold '{text}': ")),
                "{err}"
            );
        }
    }

    #[test]
    fn min_inclusive_boundaries() {
        let cmp = Comparator::MinInclusive;
        let j = verdict(&nm(99_999, 99_999), "0.1mm", cmp);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Fail, Some(DecidedOn::Upper))
        );
        let j = verdict(&nm(100_000, 100_000), "0.1mm", cmp);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Pass, Some(DecidedOn::Lower))
        );
        let j = verdict(&nm(99_999, 100_001), "0.1mm", cmp);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.decided_on, None);
        assert_eq!(j.reasons, vec![INTERVAL_STRADDLES_THRESHOLD]);
    }

    #[test]
    fn min_exclusive_boundaries() {
        let cmp = Comparator::MinExclusive;
        let j = verdict(&nm(100_000, 100_000), "0.1mm", cmp);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Fail, Some(DecidedOn::Upper))
        );
        let j = verdict(&nm(100_001, 100_002), "0.1mm", cmp);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Pass, Some(DecidedOn::Lower))
        );
    }

    #[test]
    fn unbounded_upper_never_fails_min() {
        let unbounded = MeasuredInterval::from_scaled2(0, UNBOUNDED2).unwrap();
        assert_eq!(unbounded.upper, None);
        // 无上界时 min 型不能判 fail
        let j = verdict(&unbounded, "0.1mm", Comparator::MinInclusive);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.reasons, vec![INTERVAL_STRADDLES_THRESHOLD]);
    }

    #[test]
    fn fractional_threshold_compares_exactly() {
        // 阈值 0.0001um = 1/10 nm：区间 [0, 0] fail，[1, 1] pass
        let cmp = Comparator::MinInclusive;
        assert_eq!(
            verdict(&nm(0, 0), "0.0001um", cmp).verdict,
            CheckVerdict::Fail
        );
        assert_eq!(
            verdict(&nm(1, 1), "0.0001um", cmp).verdict,
            CheckVerdict::Pass
        );
        // 2 倍缩放单位：[199_999, 200_000] / 2 = [99_999.5, 100_000]
        let m = MeasuredInterval::from_scaled2(199_999, 200_000).unwrap();
        assert_eq!(m.lower, r(199_999, 2));
        assert_eq!(verdict(&m, "0.1mm", cmp).verdict, CheckVerdict::Uncertain);
        assert_eq!(MeasuredInterval::from_scaled2(3, 2), None);
    }

    #[test]
    fn coverage_loss_blocks_pass_but_not_fail() {
        let t = parse_threshold("0.1mm").unwrap();
        let cmp = Comparator::MinInclusive;
        let j = judge_one(&nm(100_000, 100_000), &t, cmp, true);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.decided_on, None);
        assert_eq!(j.reasons, vec![COVERAGE_LOSS]);
        let j = judge_one(&nm(99_999, 99_999), &t, cmp, true);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Fail, Some(DecidedOn::Upper))
        );
        assert!(j.reasons.is_empty());
    }

    #[test]
    fn unit_mismatch_is_blocked() {
        let j = verdict(&nm(0, 1), "45deg", Comparator::MinInclusive);
        assert_eq!(j.verdict, CheckVerdict::Blocked);
        assert_eq!(j.reasons, vec![UNIT_MISMATCH]);
    }

    #[test]
    fn set_disagreement_is_uncertain_not_strictest() {
        let ambiguity = vec!["hole_class_undeclared", "copper_weight_undeclared"];
        let two = set(&[Some("0.10mm"), Some("0.09mm")], ambiguity.clone());
        let j = judge(&nm(95_000, 95_000), &two, false);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.decided_on, None);
        assert_eq!(
            j.reasons,
            vec!["copper_weight_undeclared", "hole_class_undeclared"]
        );
        let j = judge(&nm(80_000, 80_000), &two, false);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Fail, Some(DecidedOn::Upper))
        );
        let j = judge(&nm(100_000, 100_000), &two, false);
        assert_eq!(j.verdict, CheckVerdict::Pass);
        // ambiguity 为空时为 rule_overlap
        let overlap = set(&[Some("0.10mm"), Some("0.09mm")], Vec::new());
        assert_eq!(
            judge(&nm(95_000, 95_000), &overlap, false).reasons,
            vec![RULE_OVERLAP]
        );
    }

    #[test]
    fn set_missing_thresholds() {
        let none = set(&[None, None], vec!["mask_color_undeclared"]);
        let j = judge(&nm(0, 0), &none, false);
        assert_eq!(j.verdict, CheckVerdict::NotApplicable);
        assert_eq!(j.reasons, vec![THRESHOLD_NOT_PROVIDED]);
        let empty = set(&[], Vec::new());
        assert_eq!(
            judge(&nm(0, 0), &empty, false).verdict,
            CheckVerdict::NotApplicable
        );
        // 部分缺失：即使已知候选判 fail，也只能 uncertain
        let partial = set(&[Some("0.10mm"), None], vec!["mask_color_undeclared"]);
        let j = judge(&nm(0, 0), &partial, false);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(
            j.reasons,
            vec!["mask_color_undeclared", THRESHOLD_NOT_PROVIDED]
        );
    }

    #[test]
    fn set_agreement_merges_reasons() {
        let two = set(
            &[Some("0.10mm"), Some("0.09mm")],
            vec!["edge_type_undeclared"],
        );
        let j = judge(&nm(85_000, 110_000), &two, false);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.reasons, vec![INTERVAL_STRADDLES_THRESHOLD]);
        let j = judge(&nm(200_000, 200_000), &two, true);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.reasons, vec![COVERAGE_LOSS]);
    }

    #[test]
    fn judge_beyond_follows_set_semantics() {
        // 全部候选有阈值 → pass
        let one = set(&[Some("0.2mm")], Vec::new());
        let j = judge_beyond(&one, false);
        assert_eq!(
            (j.verdict, j.decided_on),
            (CheckVerdict::Pass, Some(DecidedOn::Lower))
        );
        assert!(j.reasons.is_empty());
        // coverage_loss → uncertain(coverage_loss)
        let j = judge_beyond(&one, true);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(j.decided_on, None);
        assert_eq!(j.reasons, vec![COVERAGE_LOSS]);
        // 部分缺阈值 → uncertain（ambiguity + threshold_not_provided）
        let partial = set(&[Some("0.2mm"), None], vec!["edge_type_undeclared"]);
        let j = judge_beyond(&partial, false);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert_eq!(
            j.reasons,
            vec!["edge_type_undeclared", THRESHOLD_NOT_PROVIDED]
        );
        // 不同阈值的候选在半径外判定一致 → pass
        let two = set(
            &[Some("0.1mm"), Some("0.2mm")],
            vec!["edge_type_undeclared"],
        );
        assert_eq!(judge_beyond(&two, false).verdict, CheckVerdict::Pass);
    }

    #[test]
    fn rational_normalizes_and_rounds() {
        assert_eq!(r(6, -4), r(-3, 2));
        assert_eq!((r(6, -4).num(), r(6, -4).den()), (-3, 2));
        assert_eq!((r(0, -5).num(), r(0, -5).den()), (0, 1));
        assert_eq!(Rational::new(1, 0), None);
        assert_eq!(Rational::new(i128::MIN, -1), None);
        assert_eq!(r(i128::MIN, 2).num(), i128::MIN / 2);
        assert_eq!(r(i128::MIN, i128::MIN), r(1, 1));
        assert_eq!((r(-3, 2).floor(), r(-3, 2).ceil()), (-2, -1));
        assert_eq!((r(3, 2).floor(), r(3, 2).ceil()), (1, 2));
        assert_eq!((r(4, 2).floor(), r(4, 2).ceil()), (2, 2));
        assert_eq!(Rational::from_int(i64::MIN).num(), i128::from(i64::MIN));
    }

    #[test]
    fn rational_compares_near_i128_extremes() {
        let a = r(i128::MAX / 3, 7);
        let b = r(i128::MAX / 5, 11);
        assert_eq!(a.cmp(&b), Ordering::Greater);
        assert_eq!(b.cmp(&a), Ordering::Less);
        let (na, nb) = (r(-(i128::MAX / 3), 7), r(-(i128::MAX / 5), 11));
        assert_eq!(na.cmp(&nb), Ordering::Less);
        assert_eq!(r(i128::MIN, 3).cmp(&r(i128::MIN + 1, 3)), Ordering::Less);
        assert_eq!(
            r(i128::MAX, i128::MAX - 1).cmp(&r(i128::MAX - 1, i128::MAX - 2)),
            Ordering::Less
        );
        assert_eq!(r(-1, 2).cmp(&r(1, 3)), Ordering::Less);
        assert_eq!(r(0, 1).cmp(&r(-1, i128::MAX)), Ordering::Greater);
        assert_eq!(r(2, 4).cmp(&r(1, 2)), Ordering::Equal);
    }
}
