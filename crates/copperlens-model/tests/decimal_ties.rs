//! decimal→nm 平局、文法与 SR / ICI 规则（D1 / D2）。

use copperlens_model::decimal::{
    decimal_to_nm, nm_per_unit, parse_decimal, parse_json_decimal, Decimal, DecimalError,
    LengthUnit,
};
use copperlens_model::nm::Nm;

fn to_nm(text: &str, unit: LengthUnit) -> Result<Nm, DecimalError> {
    decimal_to_nm(parse_decimal(text)?, unit)
}

fn dec(mantissa: i128, scale: u32) -> Decimal {
    Decimal { mantissa, scale }
}

#[test]
fn ties_mm_round_half_even() {
    let cases = [
        ("0.0000005", 0),
        ("0.0000015", 2),
        ("0.0000025", 2),
        ("-0.0000015", -2),
        ("-0.0000025", -2),
    ];
    for (text, want) in cases {
        assert_eq!(to_nm(text, LengthUnit::Mm), Ok(Nm(want)), "mm {text}");
    }
}

#[test]
fn ties_inch_round_half_even() {
    // 63.5 → 64、190.5 → 190（取偶）；25.4 → 25、76.2 → 76
    let cases = [
        ("0.0000025", 64),
        ("0.0000075", 190),
        ("0.000001", 25),
        ("0.000003", 76),
    ];
    for (text, want) in cases {
        assert_eq!(to_nm(text, LengthUnit::Inch), Ok(Nm(want)), "inch {text}");
    }
}

#[test]
fn nm_per_unit_values() {
    assert_eq!(nm_per_unit(LengthUnit::Mm), 1_000_000);
    assert_eq!(nm_per_unit(LengthUnit::Inch), 25_400_000);
}

#[test]
fn exact_unit_conversions() {
    assert_eq!(to_nm("1", LengthUnit::Inch), Ok(Nm(25_400_000)));
    assert_eq!(to_nm("25.4", LengthUnit::Mm), Ok(Nm(25_400_000)));
    assert_eq!(to_nm("-1.5", LengthUnit::Mm), Ok(Nm(-1_500_000)));
    assert_eq!(to_nm("0.0001", LengthUnit::Inch), Ok(Nm(2_540)));
    assert_eq!(to_nm("0", LengthUnit::Inch), Ok(Nm(0)));
}

#[test]
fn grammar_accepts() {
    assert_eq!(parse_decimal("1."), Ok(dec(1, 0)));
    assert_eq!(parse_decimal(".5"), Ok(dec(5, 1)));
    assert_eq!(parse_decimal("+1"), Ok(dec(1, 0)));
    assert_eq!(parse_decimal("-.25"), Ok(dec(-25, 2)));
    assert_eq!(parse_decimal("007.50"), Ok(dec(750, 2)));
    assert_eq!(parse_decimal("-0"), Ok(dec(0, 0)));
    assert_eq!(parse_decimal("123"), Ok(dec(123, 0)));
}

#[test]
fn grammar_rejects() {
    for text in [
        "", ".", "1.2.3", "--1", "+-1", "+", "-", "1e3", " 1", "1 ", "1,5", "0x10", "1_000", "١",
    ] {
        assert_eq!(parse_decimal(text), Err(DecimalError::Syntax), "{text:?}");
    }
}

#[test]
fn json_grammar() {
    assert_eq!(parse_json_decimal("1e3"), Ok(dec(1000, 0)));
    assert_eq!(parse_json_decimal("1E+3"), Ok(dec(1000, 0)));
    assert_eq!(parse_json_decimal("2.5e1"), Ok(dec(25, 0)));
    assert_eq!(parse_json_decimal("-0.5e-2"), Ok(dec(-5, 3)));
    assert_eq!(parse_json_decimal("1.6"), Ok(dec(16, 1)));
    assert_eq!(parse_json_decimal("0"), Ok(dec(0, 0)));
    assert_eq!(parse_json_decimal("-0"), Ok(dec(0, 0)));
    assert_eq!(parse_json_decimal("0e5"), Ok(dec(0, 0)));
    assert_eq!(parse_json_decimal("1e-30"), Ok(dec(1, 30)));
    for text in [
        "", "01", "+1", ".5", "1.", "-", "1e", "1e+", "--1", "1.5e3.2", "1 ", "NaN", "Infinity",
        "0x1",
    ] {
        assert_eq!(
            parse_json_decimal(text),
            Err(DecimalError::Syntax),
            "{text:?}"
        );
    }
    // 与普通文法一致的值
    assert_eq!(parse_json_decimal("0.035"), parse_decimal("0.035"));
}

#[test]
fn json_exponent_limits() {
    assert_eq!(
        parse_json_decimal("1e-31"),
        Err(DecimalError::TooManyDigits)
    );
    assert_eq!(
        parse_json_decimal("1e-99999999999999999999"),
        Err(DecimalError::TooManyDigits)
    );
    assert_eq!(parse_json_decimal("1e29"), Ok(dec(10_i128.pow(29), 0)));
    assert_eq!(parse_json_decimal("1e30"), Err(DecimalError::OutOfRange));
    assert_eq!(
        parse_json_decimal("-1e99999999999999999999"),
        Err(DecimalError::OutOfRange)
    );
    assert_eq!(parse_json_decimal("0e99999999999999999999"), Ok(dec(0, 0)));
}

#[test]
fn significant_digit_limit() {
    let thirty = "123456789012345678901234567890";
    let thirty_one = "1234567890123456789012345678901";
    assert_eq!(
        parse_decimal(thirty),
        Ok(dec(123_456_789_012_345_678_901_234_567_890, 0))
    );
    assert_eq!(parse_decimal(thirty_one), Err(DecimalError::TooManyDigits));
    assert_eq!(
        parse_json_decimal(thirty_one),
        Err(DecimalError::TooManyDigits)
    );
    // 前导零不计入有效数字
    let padded = format!("{}{thirty}", "0".repeat(40));
    assert_eq!(parse_decimal(&padded).map(|d| d.scale), Ok(0));
    // 小数位数（scale）同样不超过 30
    let frac30 = format!("0.{}1", "0".repeat(29));
    let frac31 = format!("0.{}1", "0".repeat(30));
    assert_eq!(parse_decimal(&frac30), Ok(dec(1, 30)));
    assert_eq!(parse_decimal(&frac31), Err(DecimalError::TooManyDigits));
    assert_eq!(
        parse_json_decimal(&frac31),
        Err(DecimalError::TooManyDigits)
    );
}

#[test]
fn nm_out_of_range() {
    // i64::MAX nm = 9223372036854.775807 mm
    assert_eq!(
        to_nm("9223372036854.775807", LengthUnit::Mm),
        Ok(Nm(i64::MAX))
    );
    assert_eq!(
        to_nm("-9223372036854.775808", LengthUnit::Mm),
        Ok(Nm(i64::MIN))
    );
    assert_eq!(
        to_nm("9223372036854.775808", LengthUnit::Mm),
        Err(DecimalError::OutOfRange)
    );
    // 1e12 inch = 2.54e19 nm > i64::MAX
    assert_eq!(
        to_nm("1000000000000", LengthUnit::Inch),
        Err(DecimalError::OutOfRange)
    );
    // 未经构造函数校验的超大 mantissa：i128 中间结果溢出
    assert_eq!(
        decimal_to_nm(dec(i128::MAX, 0), LengthUnit::Mm),
        Err(DecimalError::Overflow)
    );
}

#[test]
fn step_repeat_rounds_once() {
    // SR：round(n × 精确步长) = round(2 × 63.5) = 127，而 n × round(步长) = 2 × 64 = 128
    let step = parse_decimal("0.0000025").unwrap();
    let offset = step.checked_mul_int(2).unwrap();
    assert_eq!(decimal_to_nm(offset, LengthUnit::Inch), Ok(Nm(127)));
    let per_step = decimal_to_nm(step, LengthUnit::Inch).unwrap();
    assert_eq!(Nm(2 * per_step.0), Nm(128));
}

#[test]
fn incremental_accumulates_on_file_grid() {
    // ICI / G91：先在十进制网格上累加，再换算一次
    let step = parse_decimal("0.0000025").unwrap();
    let mut pos = parse_decimal("0").unwrap();
    for _ in 0..3 {
        pos = pos.checked_add(step).unwrap();
    }
    assert_eq!(pos, dec(75, 7));
    assert_eq!(decimal_to_nm(pos, LengthUnit::Inch), Ok(Nm(190)));
    assert_ne!(
        Nm(3 * decimal_to_nm(step, LengthUnit::Inch).unwrap().0),
        Nm(190)
    );
    // scale 只升不降
    assert_eq!(dec(5, 1).checked_add(dec(25, 2)), Some(dec(75, 2)));
    assert_eq!(dec(100, 2).checked_add(dec(1, 0)), Some(dec(200, 2)));
}

#[test]
fn checked_arithmetic_overflow() {
    assert_eq!(dec(i128::MAX, 0).checked_add(dec(1, 0)), None);
    assert_eq!(dec(i128::MAX / 5, 0).checked_add(dec(1, 1)), None);
    assert_eq!(dec(i128::MAX, 0).checked_mul_int(2), None);
    assert_eq!(dec(3, 2).checked_mul_int(-4), Some(dec(-12, 2)));
}

#[test]
fn from_scaled_int_limits() {
    assert_eq!(Decimal::from_scaled_int(123, 3), Ok(dec(123, 3)));
    assert_eq!(Decimal::from_scaled_int(-123, 30), Ok(dec(-123, 30)));
    assert_eq!(
        Decimal::from_scaled_int(1, 31),
        Err(DecimalError::TooManyDigits)
    );
    let limit = 10_i128.pow(30);
    assert_eq!(
        Decimal::from_scaled_int(limit - 1, 0),
        Ok(dec(limit - 1, 0))
    );
    assert_eq!(
        Decimal::from_scaled_int(limit, 0),
        Err(DecimalError::TooManyDigits)
    );
    assert_eq!(
        Decimal::from_scaled_int(-limit, 0),
        Err(DecimalError::TooManyDigits)
    );
}

#[test]
fn equality_is_by_representation() {
    assert_ne!(parse_decimal("1.0"), parse_decimal("1"));
    assert_eq!(parse_decimal("1.0"), parse_decimal("+1.0"));
}
