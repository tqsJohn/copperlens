//! measure 的 spike 常量与 docs/spikes 的结论逐字对照（PC-002 / PC-013）。所有者：TASK-016
//!
//! - S-D.md 的 ## Decision 段：AREA_BOUND_KIND、UNCERTAIN_D_FACTOR、CERT_D_MAX_NM、
//!   ANALYTIC_COORD_BOUND_NM（后两个由 S1 gap-fix 计划登记，见 S-D.md）；
//!   MEASURE_TICKS_PER_CERT_EDGE、MEASURE_TICKS_PER_WINDING_VISIT、CERT_WORK_MAX（第三轮 gap-fix 的
//!   用户裁定，见 S-D.md 的 measure 工作量计量（plan 登记））；
//! - S-A.md 的 ## Measurements 段：D_OBS_PER_S_NM_CEIL，D_EMP_NM = max(1, D_OBS_PER_S_NM_CEIL)。

use copperlens_engine::measure::config::{
    ANALYTIC_COORD_BOUND_NM, AREA_BOUND_KIND, CERT_D_MAX_NM, CERT_WORK_MAX, D_EMP_NM,
    MEASURE_TICKS_PER_CERT_EDGE, MEASURE_TICKS_PER_WINDING_VISIT, UNCERTAIN_D_FACTOR,
};
use copperlens_model::decimal::parse_decimal;
use copperlens_model::interval::BoundKind;

const S_D: &str = include_str!("../../../docs/spikes/S-D.md");
const S_A: &str = include_str!("../../../docs/spikes/S-A.md");

/// `## <title>` 标题之后的行；stop_at_next 为 true 时到下一个 `## ` 标题为止，否则到文件末尾
/// （与 convergence 中的 awk 写法一致）。
fn section<'a>(doc: &'a str, title: &str, stop_at_next: bool) -> Vec<&'a str> {
    let heading = format!("## {title}");
    let mut lines = doc.lines().skip_while(|l| !l.starts_with(&heading));
    assert!(lines.next().is_some(), "section {heading} is missing");
    lines
        .take_while(|l| !(stop_at_next && l.starts_with("## ")))
        .collect()
}

/// 段内唯一一行 `<key>=<value>` 的 value。
fn value_of<'a>(lines: &[&'a str], key: &str) -> &'a str {
    let prefix = format!("{key}=");
    let values: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix(prefix.as_str()))
        .collect();
    assert_eq!(
        values.len(),
        1,
        "{key}= must appear exactly once: {values:?}"
    );
    values[0]
}

#[test]
fn area_bound_kind_matches_s_d_decision() {
    let decision = section(S_D, "Decision", false);
    let expected = match value_of(&decision, "AREA_BOUND_KIND") {
        "certified" => BoundKind::Certified,
        "empirical" => BoundKind::Empirical,
        other => panic!("unexpected AREA_BOUND_KIND={other}"),
    };
    assert_eq!(AREA_BOUND_KIND, expected);
}

#[test]
fn uncertain_d_factor_matches_s_d_decision() {
    let decision = section(S_D, "Decision", false);
    let text = value_of(&decision, "UNCERTAIN_D_FACTOR");
    let parsed = parse_decimal(text).expect("UNCERTAIN_D_FACTOR is a decimal");
    assert_eq!(
        UNCERTAIN_D_FACTOR, parsed,
        "decimal text {text} kept exactly"
    );
}

#[test]
fn cert_d_max_nm_matches_s_d_decision() {
    let decision = section(S_D, "Decision", false);
    let value: i64 = value_of(&decision, "CERT_D_MAX_NM")
        .parse()
        .expect("CERT_D_MAX_NM is an integer");
    assert_eq!(CERT_D_MAX_NM, value);
}

#[test]
fn analytic_coord_bound_nm_matches_s_d_decision() {
    let decision = section(S_D, "Decision", false);
    let value: i64 = value_of(&decision, "ANALYTIC_COORD_BOUND_NM")
        .parse()
        .expect("ANALYTIC_COORD_BOUND_NM is an integer");
    assert_eq!(ANALYTIC_COORD_BOUND_NM, value);
    assert_eq!(value, 1i64 << 29);
}

#[test]
fn measure_work_weights_match_s_d_decision() {
    let decision = section(S_D, "Decision", false);
    let u64_of = |key: &str| -> u64 {
        value_of(&decision, key)
            .parse()
            .unwrap_or_else(|_| panic!("{key} is an unsigned integer"))
    };
    assert_eq!(
        MEASURE_TICKS_PER_CERT_EDGE,
        u64_of("MEASURE_TICKS_PER_CERT_EDGE")
    );
    assert_eq!(
        MEASURE_TICKS_PER_WINDING_VISIT,
        u64_of("MEASURE_TICKS_PER_WINDING_VISIT")
    );
    assert_eq!(CERT_WORK_MAX, u64_of("CERT_WORK_MAX"));
}

#[test]
fn d_emp_nm_is_max_of_one_and_s_a_d_obs() {
    let measurements = section(S_A, "Measurements", true);
    let d_obs: i64 = value_of(&measurements, "D_OBS_PER_S_NM_CEIL")
        .parse()
        .expect("D_OBS_PER_S_NM_CEIL is an integer");
    assert_eq!(D_EMP_NM, d_obs.max(1));
}
