//! spike 结论与代码一致：docs/spikes/S-A.md、S-C.md 的 `## Decision` 段（KEY=VALUE）与
//! SCALE_S / FLATTEN_TOLERANCE_NM / PRECHECK_BOUND 常量、源码中的 `// spike: KEY=VALUE` 记录行。

use std::collections::BTreeMap;

use copperlens_geom::flatten::FLATTEN_TOLERANCE_NM;
use copperlens_geom::polygon::SCALE_S;
use copperlens_geom::precheck::PRECHECK_BOUND;

const S_A: &str = include_str!("../../../docs/spikes/S-A.md");
const S_C: &str = include_str!("../../../docs/spikes/S-C.md");

/// 记录行所在的源文件与其中的 key。
const RECORDS: [(&str, &str, &[&str]); 4] = [
    (
        "polygon.rs",
        include_str!("../src/polygon.rs"),
        &["SCALE_S"],
    ),
    (
        "flatten.rs",
        include_str!("../src/flatten.rs"),
        &["EPSILON_NM"],
    ),
    (
        "precheck.rs",
        include_str!("../src/precheck.rs"),
        &[
            "PRECHECK_BOUND",
            "ABSOLUTE",
            "OVERFLOW_CHECKS_SECOND_LINE",
            "HANG_ISOLATION",
        ],
    ),
    (
        "boolean.rs",
        include_str!("../src/boolean.rs"),
        &["E6", "D3_ENGINE"],
    ),
];

/// `## Decision` 标题之后（到下一个 `## ` 标题或文件末尾）的 KEY=VALUE 行。
fn decision(report: &'static str) -> BTreeMap<&'static str, &'static str> {
    report
        .lines()
        .skip_while(|line| !line.starts_with("## Decision"))
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|line| line.trim().split_once('='))
        .collect()
}

/// 求值 `2^(N-2)-1` 形式的整数表达式：十进制整数、变量 N、`+ - * ^`、一元负号与括号；
/// `^` 右结合且优先级最高。
fn eval(expr: &str, n: i128) -> i128 {
    let tokens: Vec<char> = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let mut at = 0;
    let value = sum(&tokens, &mut at, n);
    assert_eq!(at, tokens.len(), "trailing input in {expr:?}");
    value
}

fn sum(tokens: &[char], at: &mut usize, n: i128) -> i128 {
    let mut value = product(tokens, at, n);
    while let Some(op @ ('+' | '-')) = tokens.get(*at).copied() {
        *at += 1;
        let rhs = product(tokens, at, n);
        value = if op == '+' { value + rhs } else { value - rhs };
    }
    value
}

fn product(tokens: &[char], at: &mut usize, n: i128) -> i128 {
    let mut value = power(tokens, at, n);
    while tokens.get(*at) == Some(&'*') {
        *at += 1;
        value *= power(tokens, at, n);
    }
    value
}

fn power(tokens: &[char], at: &mut usize, n: i128) -> i128 {
    let base = atom(tokens, at, n);
    if tokens.get(*at) == Some(&'^') {
        *at += 1;
        let exp = power(tokens, at, n);
        base.pow(u32::try_from(exp).expect("exponent fits u32"))
    } else {
        base
    }
}

fn atom(tokens: &[char], at: &mut usize, n: i128) -> i128 {
    match tokens.get(*at).copied() {
        Some('(') => {
            *at += 1;
            let value = sum(tokens, at, n);
            assert_eq!(tokens.get(*at), Some(&')'), "missing ')'");
            *at += 1;
            value
        }
        Some('-') => {
            *at += 1;
            -atom(tokens, at, n)
        }
        Some('N') => {
            *at += 1;
            n
        }
        Some(c) if c.is_ascii_digit() => {
            let start = *at;
            while tokens.get(*at).is_some_and(char::is_ascii_digit) {
                *at += 1;
            }
            let digits: String = tokens[start..*at].iter().collect();
            digits.parse().expect("integer literal")
        }
        other => panic!("unexpected token {other:?}"),
    }
}

#[test]
fn spike_constants_match_reports() {
    let sa = decision(S_A);
    let sc = decision(S_C);
    assert_eq!(sa.get("E6"), Some(&"adopted"), "E6 gate");
    assert_eq!(sa.get("D3_ENGINE"), Some(&"i64"), "D3_ENGINE gate");
    assert_eq!(sa["SCALE_S"].parse::<i64>(), Ok(SCALE_S));
    assert_eq!(sa["EPSILON_NM"].parse::<i64>(), Ok(FLATTEN_TOLERANCE_NM));
    assert_eq!(eval(sc["PRECHECK_BOUND"], 64), i128::from(PRECHECK_BOUND));
    assert_eq!(PRECHECK_BOUND, 4_611_686_018_427_387_903);

    for (file, source, keys) in RECORDS {
        for key in keys {
            let value = sa
                .get(key)
                .or_else(|| sc.get(key))
                .unwrap_or_else(|| panic!("{key} missing from the Decision sections"));
            let line = format!("// spike: {key}={value}");
            assert_eq!(
                source.lines().filter(|l| l.trim() == line).count(),
                1,
                "{file} must contain exactly one `{line}`"
            );
        }
    }
}

#[test]
fn expression_evaluator() {
    assert_eq!(eval("2^(N-2)-1", 64), (1 << 62) - 1);
    assert_eq!(eval("2^3^2", 0), 512);
    assert_eq!(eval("-(N - 1) * 2 + 1", 8), -13);
}
