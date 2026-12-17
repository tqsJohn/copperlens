//! 坐标解码：LZ / TZ 常量映射（PITFALLS E2）、小数点优先（E7）、全 0 特例，增量坐标在文件网格上累加（D1），
//! 换算只经 `copperlens_model::decimal::decimal_to_nm`（D2）。

use copperlens_model::decimal::{decimal_to_nm, parse_decimal, Decimal, DecimalError, LengthUnit};
use copperlens_model::drill::{NumberFormat, ZeroMode};
use copperlens_model::nm::Nm;

/// Excellon 零省略模式的常量映射（PITFALLS E2）。
///
/// 含义与 Gerber FS 相反，不能按字母对应：Gerber 的 `L`（省略前导零）相当于 Excellon 的 `TZ`。
/// gerbv、gerbonara 都把 `,LZ` 映射为省略尾随零。
const ZERO_MODE_TABLE: [(ZeroMode, &str); 2] = [
    // LZ：保留前导零、省略尾随零 → 数字串按整数位左对齐（右侧补零到 整数位 + 小数位），值只取决于整数位数
    (
        ZeroMode::Lz,
        "LZ: keep leading zeros, trailing omitted, left-aligned on integer digits",
    ),
    // TZ：保留尾随零、省略前导零 → 数字串按小数位右对齐，值 = 数字串 / 10^小数位
    (
        ZeroMode::Tz,
        "TZ: keep trailing zeros, leading omitted, right-aligned on decimal digits",
    ),
];

/// 零省略模式的对齐规则（取自 [`ZERO_MODE_TABLE`]）。
pub(super) fn zero_mode_rule(mode: ZeroMode) -> &'static str {
    ZERO_MODE_TABLE
        .iter()
        .find(|(m, _)| *m == mode)
        .map_or("", |(_, rule)| rule)
}

/// 文件网格上的 0。
const ZERO: Decimal = Decimal {
    mantissa: 0,
    scale: 0,
};

/// 坐标数字串的形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape<'a> {
    /// 含小数点：按十进制直接解析，与 LZ / TZ / 位数无关（E7）。
    Decimal,
    /// 数字全为 0（例如 Target3001 的 `00`）：值为 0，不需要格式。
    Zero,
    /// 无小数点、不全为 0：需要零省略与位数。
    Fixed { negative: bool, digits: &'a [u8] },
    /// 不是合法数字（空串、只有符号、含其他字符）。
    Invalid,
}

/// 判断数字串的形态（文本为 `[+-]?[0-9.]*`）。
pub(super) fn shape(text: &[u8]) -> Shape<'_> {
    if text.contains(&b'.') {
        return Shape::Decimal;
    }
    let (negative, digits) = match text.split_first() {
        Some((b'-', rest)) => (true, rest),
        Some((b'+', rest)) => (false, rest),
        _ => (false, text),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Shape::Invalid;
    }
    if digits.iter().all(|&b| b == b'0') {
        return Shape::Zero;
    }
    Shape::Fixed { negative, digits }
}

/// 坐标解码失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CoordError {
    /// 十进制解析或换算失败。
    Decimal(DecimalError),
    /// 无小数点坐标的位数超过整数位 + 小数位。
    TooManyDigits { len: usize, int: u8, dec: u8 },
    /// 需要定长格式，但格式是十进制（调用方应先确认零省略与位数已确定）。
    NoFixedFormat,
}

/// 把坐标数字串解码为文件单位下的精确 Decimal（文件网格上的值）。
pub(super) fn decode(text: &[u8], number: NumberFormat) -> Result<Decimal, CoordError> {
    match shape(text) {
        Shape::Decimal => std::str::from_utf8(text)
            .map_err(|_| DecimalError::Syntax)
            .and_then(parse_decimal)
            .map_err(CoordError::Decimal),
        Shape::Zero => Ok(ZERO),
        Shape::Invalid => Err(CoordError::Decimal(DecimalError::Syntax)),
        Shape::Fixed { negative, digits } => {
            let NumberFormat::Fixed {
                zeros,
                int_digits,
                dec_digits,
            } = number
            else {
                return Err(CoordError::NoFixedFormat);
            };
            let width = usize::from(int_digits) + usize::from(dec_digits);
            if digits.len() > width {
                return Err(CoordError::TooManyDigits {
                    len: digits.len(),
                    int: int_digits,
                    dec: dec_digits,
                });
            }
            // 至多 18 位数字，i128 不会溢出
            let mut mantissa = digits
                .iter()
                .fold(0i128, |acc, &b| acc * 10 + i128::from(b - b'0'));
            if zeros == ZeroMode::Lz {
                // 左对齐：右侧补零到 width 位
                for _ in digits.len()..width {
                    mantissa *= 10;
                }
            }
            if negative {
                mantissa = -mantissa;
            }
            Decimal::from_scaled_int(mantissa, u32::from(dec_digits)).map_err(CoordError::Decimal)
        }
    }
}

/// 文件单位下的 Decimal → nm：本模块唯一的换算入口。
pub(super) fn to_nm(d: Decimal, unit: LengthUnit) -> Result<Nm, DecimalError> {
    decimal_to_nm(d, unit)
}

/// 一个坐标轴的位置 = base（单位切换前已换算的 nm）+ offset（当前单位下文件网格上的精确值）。
///
/// 绝对坐标直接替换 offset；增量坐标（ICI / G91）用 Decimal::checked_add 在文件网格上累加，
/// 每个绝对位置只换算一次（D1）。只有体中的 M71 / M72 切换单位时才把 offset 并入 base。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Axis {
    base: Nm,
    offset: Decimal,
}

impl Axis {
    /// 原点。
    pub(super) const ORIGIN: Axis = Axis {
        base: Nm::ZERO,
        offset: ZERO,
    };

    /// 绝对坐标。
    pub(super) fn set(&mut self, value: Decimal) {
        self.base = Nm::ZERO;
        self.offset = value;
    }

    /// 增量坐标：在文件网格上精确累加；溢出返回 Err。
    pub(super) fn add(&mut self, delta: Decimal) -> Result<(), DecimalError> {
        self.offset = self
            .offset
            .checked_add(delta)
            .ok_or(DecimalError::Overflow)?;
        Ok(())
    }

    /// 当前位置（nm）。
    pub(super) fn nm(&self, unit: LengthUnit) -> Result<Nm, DecimalError> {
        self.plus(ZERO, unit)
    }

    /// 当前位置加上文件网格上的偏移（如 I / J 圆心偏移）后的 nm，偏移与位置一起只换算一次。
    pub(super) fn plus(&self, delta: Decimal, unit: LengthUnit) -> Result<Nm, DecimalError> {
        let offset = self
            .offset
            .checked_add(delta)
            .ok_or(DecimalError::Overflow)?;
        self.base
            .checked_add(to_nm(offset, unit)?)
            .ok_or(DecimalError::OutOfRange)
    }

    /// 单位切换：把当前位置并入 base，offset 归零（此后的增量按新单位累加）。
    pub(super) fn rebase(&mut self, unit: LengthUnit) -> Result<(), DecimalError> {
        self.base = self.nm(unit)?;
        self.offset = ZERO;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(zeros: ZeroMode, int_digits: u8, dec_digits: u8) -> NumberFormat {
        NumberFormat::Fixed {
            zeros,
            int_digits,
            dec_digits,
        }
    }

    fn mm(text: &[u8], number: NumberFormat) -> i64 {
        to_nm(decode(text, number).expect("decode"), LengthUnit::Mm)
            .expect("nm")
            .0
    }

    #[test]
    fn lz_left_aligns_tz_right_aligns() {
        let lz44 = fixed(ZeroMode::Lz, 4, 4);
        assert_eq!(mm(b"0185225", lz44), 185_225_000);
        assert_eq!(mm(b"003", lz44), 30_000_000);
        let tz33 = fixed(ZeroMode::Tz, 3, 3);
        assert_eq!(mm(b"12500", tz33), 12_500_000);
        assert_eq!(mm(b"-5000", tz33), -5_000_000);
        assert_eq!(
            decode(b"1234567", tz33),
            Err(CoordError::TooManyDigits {
                len: 7,
                int: 3,
                dec: 3
            })
        );
        assert!(zero_mode_rule(ZeroMode::Lz).starts_with("LZ:"));
        assert!(zero_mode_rule(ZeroMode::Tz).starts_with("TZ:"));
    }

    #[test]
    fn decimal_point_and_zero_need_no_format() {
        assert_eq!(mm(b"1.5", NumberFormat::Decimal), 1_500_000);
        assert_eq!(mm(b"-.25", fixed(ZeroMode::Tz, 3, 3)), -250_000);
        assert_eq!(mm(b"00", NumberFormat::Decimal), 0);
        assert_eq!(
            decode(b"12", NumberFormat::Decimal),
            Err(CoordError::NoFixedFormat)
        );
        assert_eq!(shape(b"-"), Shape::Invalid);
        assert_eq!(
            decode(b"1.2.3", NumberFormat::Decimal),
            Err(CoordError::Decimal(DecimalError::Syntax))
        );
    }

    #[test]
    fn incremental_axis_accumulates_on_grid() {
        let tz26 = fixed(ZeroMode::Tz, 2, 6);
        let mut axis = Axis::ORIGIN;
        let mut seen = Vec::new();
        for _ in 0..5 {
            axis.add(decode(b"1", tz26).expect("decode")).expect("add");
            seen.push(axis.nm(LengthUnit::Inch).expect("nm").0);
        }
        assert_eq!(seen, [25, 51, 76, 102, 127]);
    }
}
