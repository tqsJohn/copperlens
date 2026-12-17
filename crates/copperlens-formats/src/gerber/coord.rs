//! %FS 文法与坐标解码。所有者：TASK-010
//!
//! - [`parse_fs`] 同时用于文件中的 %FS 与覆盖参数 gerber_format（值为 FS 原文，如 `LAX46Y46`）；
//! - 坐标先按 FS 构造为精确 [`Decimal`]（mantissa 为数字串、scale 为小数位数），再只经
//!   [`decimal_to_nm`] 换算为整数 nm，本模块不含任何单位换算常量。

use copperlens_model::decimal::{decimal_to_nm, Decimal, DecimalError, LengthUnit};
use copperlens_model::graphics::{CoordFormat, Notation, ZeroOmission};
use copperlens_model::nm::Nm;

/// 解析 FS 参数，文法 `(L|T)(A|I)X<i><d>Y<i><d>`：X 与 Y 必须相同，整数位 i 为 1–6，
/// 小数位 d 不超过 6（GS §4.2.2；d < 6 是弃用的低分辨率，GS §8.2.1.3，由调用方报告）。
///
/// 增量记法（I）可以解析，是否支持由调用方决定；不合法时返回原因。
pub(crate) fn parse_fs(text: &str) -> Result<CoordFormat, String> {
    let b = text.as_bytes();
    let zeros = match b.first() {
        Some(b'L') => ZeroOmission::Leading,
        Some(b'T') => ZeroOmission::Trailing,
        _ => return Err("zero omission must be L or T".to_owned()),
    };
    let notation = match b.get(1) {
        Some(b'A') => Notation::Absolute,
        Some(b'I') => Notation::Incremental,
        _ => return Err("coordinate notation must be A or I".to_owned()),
    };
    let [b'X', xi, xd, b'Y', yi, yd] = b[2..] else {
        return Err("expected X<int><dec>Y<int><dec> after the notation".to_owned());
    };
    if ![xi, xd, yi, yd].iter().all(u8::is_ascii_digit) {
        return Err("digit counts must be single digits".to_owned());
    }
    if (xi, xd) != (yi, yd) {
        return Err("X and Y digit counts differ".to_owned());
    }
    let (int_digits, dec_digits) = (xi - b'0', xd - b'0');
    if !(1..=6).contains(&int_digits) {
        return Err(format!(
            "integer digit count {int_digits} is not between 1 and 6"
        ));
    }
    if dec_digits > 6 {
        return Err(format!("decimal digit count {dec_digits} is more than 6"));
    }
    Ok(CoordFormat {
        zeros,
        notation,
        int_digits,
        dec_digits,
    })
}

/// FS 的原文写法（覆盖参数与候选使用的形式），例如 `LAX46Y46`。
pub(crate) fn fs_text(fmt: CoordFormat) -> String {
    let zeros = match fmt.zeros {
        ZeroOmission::Leading => 'L',
        ZeroOmission::Trailing => 'T',
    };
    let notation = match fmt.notation {
        Notation::Absolute => 'A',
        Notation::Incremental => 'I',
    };
    let (i, d) = (fmt.int_digits, fmt.dec_digits);
    format!("{zeros}{notation}X{i}{d}Y{i}{d}")
}

/// 坐标值的符号与数字串；不是 `[+-]?[0-9]+` 时返回 None。
pub(crate) fn split_sign(text: &str) -> Option<(bool, &str)> {
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some((negative, digits))
}

/// 数字串（不含符号）累加为整数；超出 i128 时返回 None。
pub(crate) fn digits_value(digits: &str) -> Option<i128> {
    digits.bytes().try_fold(0i128, |acc, b| {
        acc.checked_mul(10)?.checked_add(i128::from(b - b'0'))
    })
}

/// 坐标解码失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoordError {
    /// 不是 `[+-]?[0-9]+`。
    Syntax,
    /// 数字位数超过 FS 的整数位 + 小数位。
    TooManyDigits,
    /// Decimal 构造失败。
    Decimal(DecimalError),
}

/// 按 FS 把坐标文本解码为文件单位下的精确 Decimal：前导零省略（L）右对齐，尾随零省略（T）
/// 按整数位左对齐、右侧补零；scale 恒为小数位数。
pub(crate) fn decode(text: &str, fmt: CoordFormat) -> Result<Decimal, CoordError> {
    let (negative, digits) = split_sign(text).ok_or(CoordError::Syntax)?;
    let width = usize::from(fmt.int_digits) + usize::from(fmt.dec_digits);
    if digits.len() > width {
        return Err(CoordError::TooManyDigits);
    }
    let value = digits_value(digits).ok_or(CoordError::TooManyDigits)?;
    let value = match fmt.zeros {
        ZeroOmission::Leading => Some(value),
        ZeroOmission::Trailing => u32::try_from(width - digits.len())
            .ok()
            .and_then(|pad| 10i128.checked_pow(pad))
            .and_then(|p| value.checked_mul(p)),
    }
    .ok_or(CoordError::TooManyDigits)?;
    let mantissa = if negative { -value } else { value };
    Decimal::from_scaled_int(mantissa, u32::from(fmt.dec_digits)).map_err(CoordError::Decimal)
}

/// 文件坐标的分辨率（最后一位小数的一个单位）对应的 nm，只经 decimal_to_nm 换算。
pub(crate) fn resolution_nm(fmt: CoordFormat, unit: LengthUnit) -> Option<Nm> {
    let quantum = Decimal::from_scaled_int(1, u32::from(fmt.dec_digits)).ok()?;
    decimal_to_nm(quantum, unit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(text: &str) -> CoordFormat {
        parse_fs(text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    #[test]
    fn fs_grammar() {
        let lax46 = fs("LAX46Y46");
        assert_eq!(
            (
                lax46.zeros,
                lax46.notation,
                lax46.int_digits,
                lax46.dec_digits
            ),
            (ZeroOmission::Leading, Notation::Absolute, 4, 6)
        );
        assert_eq!(fs("TAX46Y46").zeros, ZeroOmission::Trailing);
        assert_eq!(fs("LAX25Y25").dec_digits, 5);
        assert_eq!(fs("LAX10Y10").dec_digits, 0);
        assert_eq!(fs("LAX66Y66").int_digits, 6);
        // 增量记法可以解析，由调用方报 gerber_incremental_unsupported
        assert_eq!(fs("LIX46Y46").notation, Notation::Incremental);
        for bad in [
            "LAX46Y36",
            "AX46Y46",
            "DAX46Y46",
            "LAN2X26Y26",
            "LAX4Y4",
            "LAX00Y00",
            "LAX06Y06",
            "LAX76Y76",
            "LAX47Y47",
            "LAX99Y99",
            "",
        ] {
            assert!(parse_fs(bad).is_err(), "{bad} should be rejected");
        }
        assert_eq!(fs_text(fs("TIX35Y35")), "TIX35Y35");
    }

    #[test]
    fn leading_and_trailing_omission() {
        let lax25 = fs("LAX25Y25");
        assert_eq!(
            decode("-6789", lax25),
            Ok(Decimal {
                mantissa: -6789,
                scale: 5
            })
        );
        // T：数字串按整数位左对齐，右侧补零到 i + d 位
        let tax46 = fs("TAX46Y46");
        assert_eq!(
            decode("0015", tax46),
            Ok(Decimal {
                mantissa: 15 * 10i128.pow(6),
                scale: 6
            })
        );
        assert_eq!(decode("12345678", lax25), Err(CoordError::TooManyDigits));
        assert_eq!(decode("1.5", lax25), Err(CoordError::Syntax));
        assert_eq!(decode("-", lax25), Err(CoordError::Syntax));
    }

    #[test]
    fn resolution_uses_decimal_to_nm() {
        assert_eq!(resolution_nm(fs("LAX46Y46"), LengthUnit::Mm), Some(Nm(1)));
        assert_eq!(
            resolution_nm(fs("LAX25Y25"), LengthUnit::Inch),
            Some(Nm(254))
        );
        assert_eq!(resolution_nm(fs("LAX44Y44"), LengthUnit::Mm), Some(Nm(100)));
    }
}
