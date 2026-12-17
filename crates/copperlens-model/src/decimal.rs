//! Decimal 与唯一的 decimal→nm 函数。所有者：TASK-005
//!
//! 仓库中所有十进制文本（坐标、光圈参数、SR 步长、gbrjob 数值）都先解析为 [`Decimal`]，
//! 再由 [`decimal_to_nm`] 一次换算为整数纳米（D1 / D2）：
//!
//! - 换算只在这里做：i128 checked 运算，round-half-even；
//! - 每单位纳米数只来自 [`nm_per_unit`]，别处不另写换算常量；
//! - Excellon ICI / G91 增量在文件整数网格上用 [`Decimal::checked_add`] 累加，每个绝对位置只换算一次；
//! - SR 偏移 = `decimal_to_nm(step.checked_mul_int(n)?, unit)`，即 round(n × 精确步长)，
//!   不是 n × round(步长)。

use serde::Serialize;

use crate::nm::Nm;
use crate::num::div_round_half_even;

/// 有效数字（去掉前导零后）与 scale 的上限。
const MAX_DIGITS: u32 = 30;

/// 10^30：|mantissa| 必须小于它（不超过 30 位有效数字）。
const MANTISSA_LIMIT: u128 = 10u128.pow(MAX_DIGITS);

/// 长度单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Mm,
    Inch,
}

/// 每单位纳米数（1 mm = 1_000_000 nm，1 inch = 25_400_000 nm，均为精确值）。
///
/// 仓库中每单位纳米数的唯一来源：其他模块的单位换算都调用它，不另写这两个常量。
pub const fn nm_per_unit(unit: LengthUnit) -> i128 {
    match unit {
        LengthUnit::Mm => 1_000_000,
        LengthUnit::Inch => 25_400_000,
    }
}

/// 十进制数，值 = mantissa / 10^scale。
///
/// 按表示 (mantissa, scale) 逐字段比较与哈希，不做数值归一（"1.0" 与 "1" 不相等），
/// 可直接作缓存键。由解析函数或 [`Decimal::from_scaled_int`] 构造的值满足
/// scale ≤ 30、有效数字 ≤ 30。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Decimal {
    pub mantissa: i128,
    pub scale: u32,
}

/// 十进制解析与换算错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum DecimalError {
    /// 文本不符合文法。
    #[error("invalid decimal syntax")]
    Syntax,
    /// 有效数字（去掉前导零后）超过 30 位，或小数位数（scale）超过 30。
    #[error("decimal has more than 30 significant or fractional digits")]
    TooManyDigits,
    /// i128 中间运算溢出。
    #[error("decimal arithmetic overflow")]
    Overflow,
    /// 数值超出可表示范围（例如换算结果超出 i64 nm）。
    #[error("decimal value out of range")]
    OutOfRange,
}

impl Decimal {
    /// 由整数网格值构造，值 = mantissa / 10^scale（例如 Excellon 3:3 的无小数点坐标）。
    ///
    /// scale > 30 或 |mantissa| 超过 30 位有效数字时返回 TooManyDigits。
    pub fn from_scaled_int(mantissa: i128, scale: u32) -> Result<Decimal, DecimalError> {
        if scale > MAX_DIGITS || mantissa.unsigned_abs() >= MANTISSA_LIMIT {
            return Err(DecimalError::TooManyDigits);
        }
        Ok(Decimal { mantissa, scale })
    }

    /// 精确相加：先把两者的 scale 对齐到较大者（只升不降），再相加；溢出返回 None。
    pub fn checked_add(self, other: Decimal) -> Option<Decimal> {
        let scale = self.scale.max(other.scale);
        let a = self.mantissa.checked_mul(pow10(scale - self.scale)?)?;
        let b = other.mantissa.checked_mul(pow10(scale - other.scale)?)?;
        Some(Decimal {
            mantissa: a.checked_add(b)?,
            scale,
        })
    }

    /// 精确乘以整数 n（scale 不变）；溢出返回 None。
    pub fn checked_mul_int(self, n: i64) -> Option<Decimal> {
        Some(Decimal {
            mantissa: self.mantissa.checked_mul(i128::from(n))?,
            scale: self.scale,
        })
    }
}

/// 10^exp；超出 i128 时返回 None。
fn pow10(exp: u32) -> Option<i128> {
    10i128.checked_pow(exp)
}

/// 把十进制数字串（整数部分 + 小数部分，均只含 ASCII 数字）累加为 mantissa。
/// 前导零不计入有效数字；有效数字超过 30 位返回 TooManyDigits。
fn digits_to_mantissa(int_digits: &[u8], frac_digits: &[u8]) -> Result<i128, DecimalError> {
    let mut mantissa: i128 = 0;
    let mut significant = 0u32;
    for &b in int_digits.iter().chain(frac_digits) {
        if mantissa == 0 && b == b'0' {
            continue;
        }
        significant += 1;
        if significant > MAX_DIGITS {
            return Err(DecimalError::TooManyDigits);
        }
        // 至多 30 位数字，不会超出 i128
        mantissa = mantissa * 10 + i128::from(b - b'0');
    }
    Ok(mantissa)
}

/// 小数位数转为 scale；超过 30 返回 TooManyDigits。
fn checked_scale(frac_len: usize) -> Result<u32, DecimalError> {
    u32::try_from(frac_len)
        .ok()
        .filter(|&s| s <= MAX_DIGITS)
        .ok_or(DecimalError::TooManyDigits)
}

/// 解析普通十进制文本，文法 `[+-]?(\d+(\.\d*)?|\.\d+)`：不接受指数与空白。
///
/// 去掉前导零后的有效数字 ≤ 30，scale（小数位数）≤ 30，否则返回 TooManyDigits。
pub fn parse_decimal(text: &str) -> Result<Decimal, DecimalError> {
    let bytes = text.as_bytes();
    let (negative, body) = match bytes.split_first() {
        Some((b'+', rest)) => (false, rest),
        Some((b'-', rest)) => (true, rest),
        _ => (false, bytes),
    };
    let (int_digits, frac_digits) = match body.iter().position(|&b| b == b'.') {
        Some(dot) => (&body[..dot], &body[dot + 1..]),
        None => (body, &[][..]),
    };
    let is_digits = |s: &[u8]| s.iter().all(u8::is_ascii_digit);
    if !is_digits(int_digits)
        || !is_digits(frac_digits)
        || (int_digits.is_empty() && frac_digits.is_empty())
    {
        return Err(DecimalError::Syntax);
    }
    let mantissa = digits_to_mantissa(int_digits, frac_digits)?;
    let scale = checked_scale(frac_digits.len())?;
    Ok(Decimal {
        mantissa: if negative { -mantissa } else { mantissa },
        scale,
    })
}

/// 指数绝对值的饱和上界：超过它的指数必然越界（或使 scale 超过 30）。
const EXPONENT_CAP: i64 = 1_000;

/// 前缀中连续 ASCII 数字的个数。
fn digit_run(s: &[u8]) -> usize {
    s.iter().take_while(|b| b.is_ascii_digit()).count()
}

/// 解析 JSON number 原文（RFC 8259 文法 `-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?`）。
///
/// 指数折算进 (mantissa, scale)：负指数加到 scale，正指数乘进 mantissa。数字串的有效数字
/// 与折算后的 scale 都不超过 30（否则 TooManyDigits），折算后 |mantissa| 超过 30 位有效
/// 数字时返回 OutOfRange。
pub fn parse_json_decimal(text: &str) -> Result<Decimal, DecimalError> {
    let bytes = text.as_bytes();
    let (negative, rest) = match bytes.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, bytes),
    };

    let int_len = digit_run(rest);
    let int_digits = &rest[..int_len];
    if int_digits.is_empty() || (int_digits.len() > 1 && int_digits[0] == b'0') {
        return Err(DecimalError::Syntax);
    }
    let mut rest = &rest[int_len..];

    let mut frac_digits: &[u8] = &[];
    if let Some((b'.', after_dot)) = rest.split_first() {
        let frac_len = digit_run(after_dot);
        if frac_len == 0 {
            return Err(DecimalError::Syntax);
        }
        frac_digits = &after_dot[..frac_len];
        rest = &after_dot[frac_len..];
    }

    let mut exponent: i64 = 0;
    if let Some((b'e' | b'E', after_e)) = rest.split_first() {
        let (exp_negative, exp_body) = match after_e.split_first() {
            Some((b'+', body)) => (false, body),
            Some((b'-', body)) => (true, body),
            _ => (false, after_e),
        };
        let exp_len = digit_run(exp_body);
        if exp_len == 0 {
            return Err(DecimalError::Syntax);
        }
        for &b in &exp_body[..exp_len] {
            exponent = (exponent * 10 + i64::from(b - b'0')).min(EXPONENT_CAP);
        }
        if exp_negative {
            exponent = -exponent;
        }
        rest = &exp_body[exp_len..];
    }
    if !rest.is_empty() {
        return Err(DecimalError::Syntax);
    }

    let mantissa = digits_to_mantissa(int_digits, frac_digits)?;
    let mantissa = if negative { -mantissa } else { mantissa };
    // 有效 scale = 小数位数 − 指数（指数已饱和，不会溢出）
    let effective_scale =
        i64::try_from(frac_digits.len()).map_err(|_| DecimalError::TooManyDigits)? - exponent;
    match usize::try_from(effective_scale) {
        Ok(scale) => Ok(Decimal {
            mantissa,
            scale: checked_scale(scale)?,
        }),
        Err(_) => Ok(Decimal {
            mantissa: shift_mantissa(mantissa, effective_scale.unsigned_abs())?,
            scale: 0,
        }),
    }
}

/// mantissa × 10^shift；结果超过 30 位有效数字时返回 OutOfRange。
fn shift_mantissa(mantissa: i128, shift: u64) -> Result<i128, DecimalError> {
    if mantissa == 0 {
        return Ok(0);
    }
    u32::try_from(shift)
        .ok()
        .and_then(pow10)
        .and_then(|p| mantissa.checked_mul(p))
        .filter(|m| m.unsigned_abs() < MANTISSA_LIMIT)
        .ok_or(DecimalError::OutOfRange)
}

/// 仓库中唯一的十进制 → nm 换算：
/// `div_round_half_even(mantissa × nm_per_unit(unit), 10^scale)`，全程 checked i128（D2）。
///
/// i128 中间结果溢出返回 Overflow，结果超出 i64 返回 OutOfRange。
pub fn decimal_to_nm(d: Decimal, unit: LengthUnit) -> Result<Nm, DecimalError> {
    let num = d
        .mantissa
        .checked_mul(nm_per_unit(unit))
        .ok_or(DecimalError::Overflow)?;
    let den = pow10(d.scale).ok_or(DecimalError::Overflow)?;
    let nm = div_round_half_even(num, den).ok_or(DecimalError::Overflow)?;
    i64::try_from(nm)
        .map(Nm)
        .map_err(|_| DecimalError::OutOfRange)
}
