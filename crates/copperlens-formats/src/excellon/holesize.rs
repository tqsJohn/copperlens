//! Allegro 钻孔文件的 Holesize 注释（`;` 之后的部分）的严格文法，header 与 sniff 共用：
//!
//! `[T<m>] Holesize <n>. = <孔径> Tolerance = +<上偏差>/-<下偏差> PLATED|NON_PLATED|OPTIONAL MILS|MM Quantity = <孔数>`
//!
//! 记号之间是任意 ASCII 空白，首尾允许空白，不允许多余记号。T 前缀可选（1–9 位数字，不为 0）；
//! 序号 1–9 位数字且不为 0；孔径与偏差是不带符号、以数字开头的十进制数，孔径大于 0；孔数 1–18 位数字。
//! 只声明该刀具的孔径（MILS 精确等于 0.001 inch，MM 为 mm）与镀铜属性，从不给出坐标的单位、零省略或位数。
//! 解析不分配内存。

use copperlens_model::decimal::{parse_decimal, Decimal, LengthUnit};
use copperlens_model::drill::Plating;

/// Holesize 注释中孔径的单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoleUnit {
    /// 0.001 inch。
    Mils,
    Mm,
}

/// 一条符合严格文法的 Holesize 注释。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holesize {
    /// `T<m>` 前缀给出的刀号；没有前缀时为 None。
    pub tool: Option<u32>,
    /// Holesize 序号（`<n>.`，非 0）。
    pub index: u32,
    /// 孔径原值（单位见 unit）。
    pub diameter: Decimal,
    pub unit: HoleUnit,
    /// PLATED → Plated，NON_PLATED → NonPlated，OPTIONAL → Unknown。
    pub plating: Plating,
    /// Quantity（该孔径的孔数）。
    pub quantity: u64,
}

impl Holesize {
    /// 孔径换成 Excellon 的长度单位：MM 原样为 mm；MILS 把 scale 加 3 得到 inch（精确，不舍入）。
    pub(crate) fn length(&self) -> (Decimal, LengthUnit) {
        match self.unit {
            HoleUnit::Mm => (self.diameter, LengthUnit::Mm),
            // parse 已用 Decimal::from_scaled_int 确认 scale + 3 合法，mantissa 不变
            HoleUnit::Mils => (
                Decimal {
                    mantissa: self.diameter.mantissa,
                    scale: self.diameter.scale + 3,
                },
                LengthUnit::Inch,
            ),
        }
    }
}

/// 按严格文法解析一条注释；不符合时返回 None。
pub(crate) fn parse(text: &[u8]) -> Option<Holesize> {
    let text = std::str::from_utf8(text).ok()?;
    let mut tokens = text.split_ascii_whitespace().peekable();
    let tool = match tokens.peek() {
        Some(token) if token.starts_with('T') => {
            let digits = &token[1..];
            tokens.next();
            Some(nonzero(digits, 9)?)
        }
        _ => None,
    };
    let mut next = || tokens.next();
    (next()? == "Holesize").then_some(())?;
    let index = nonzero(next()?.strip_suffix('.')?, 9)?;
    (next()? == "=").then_some(())?;
    let diameter = decimal(next()?).filter(|d| d.mantissa > 0)?;
    (next()? == "Tolerance").then_some(())?;
    (next()? == "=").then_some(())?;
    let (upper, lower) = next()?.strip_prefix('+')?.split_once("/-")?;
    decimal(upper)?;
    decimal(lower)?;
    let plating = match next()? {
        "PLATED" => Plating::Plated,
        "NON_PLATED" => Plating::NonPlated,
        "OPTIONAL" => Plating::Unknown,
        _ => return None,
    };
    let unit = match next()? {
        "MILS" if Decimal::from_scaled_int(diameter.mantissa, diameter.scale + 3).is_ok() => {
            HoleUnit::Mils
        }
        "MM" => HoleUnit::Mm,
        _ => return None,
    };
    (next()? == "Quantity").then_some(())?;
    (next()? == "=").then_some(())?;
    // 至多 18 位数字，u64 放得下
    let quantity = next().filter(|t| uint(t, 18))?.parse::<u64>().ok()?;
    if next().is_some() {
        return None;
    }
    Some(Holesize {
        tool,
        index,
        diameter,
        unit,
        plating,
        quantity,
    })
}

/// 1..=max_len 位 ASCII 数字。
fn uint(token: &str, max_len: usize) -> bool {
    (1..=max_len).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_digit())
}

/// 1..=max_len 位、值不为 0 的十进制整数（max_len ≤ 9，不会溢出 u32）。
fn nonzero(token: &str, max_len: usize) -> Option<u32> {
    if !uint(token, max_len) {
        return None;
    }
    let value = token
        .bytes()
        .fold(0u32, |acc, b| acc * 10 + u32::from(b - b'0'));
    (value != 0).then_some(value)
}

/// 以数字开头（不带符号）的十进制数。
fn decimal(token: &str) -> Option<Decimal> {
    if !token.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    parse_decimal(token).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::excellon::coord;
    use copperlens_model::nm::Nm;

    fn dec(mantissa: i128, scale: u32) -> Decimal {
        Decimal { mantissa, scale }
    }

    #[test]
    fn parses_corpus_shapes() {
        let h = parse(
            b"T01 Holesize 1. = 8.000000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 2230",
        )
        .expect("prefixed");
        assert_eq!((h.index, h.quantity), (1, 2230));
        assert_eq!(h.tool, Some(1));
        assert_eq!(h.diameter, dec(8_000_000, 6));
        assert_eq!(h.unit, HoleUnit::Mils);
        assert_eq!(h.plating, Plating::Plated);

        let h = parse(
            b"   Holesize 4. = 35.433000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 10  ",
        )
        .expect("no prefix");
        assert_eq!((h.index, h.quantity), (4, 10));
        assert_eq!(h.tool, None);
        assert_eq!(h.diameter, dec(35_433_000, 6));

        let h = parse(
            b"   Holesize 1. = 0.250000 Tolerance = +0.080000/-0.080000 PLATED MM Quantity = 333",
        )
        .expect("mm");
        assert_eq!((h.index, h.quantity), (1, 333));
        assert_eq!(h.unit, HoleUnit::Mm);

        let h = parse(
            b"T03 Holesize 3. = 40.000000 Tolerance = +0.100000/-0.000000 OPTIONAL MILS Quantity = 4",
        )
        .expect("optional");
        assert_eq!(h.plating, Plating::Unknown);

        let h = parse(
            b"Holesize 999999999. = 1.0 Tolerance = +0.0/-0.0 PLATED MM Quantity = 999999999999999999",
        )
        .expect("widest index and quantity");
        assert_eq!(
            (h.index, h.quantity),
            (999_999_999, 999_999_999_999_999_999)
        );
    }

    #[test]
    fn rejects_non_strict_lines() {
        let valid = "Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1";
        assert!(parse(valid.as_bytes()).is_some());
        for line in [
            "Holesize 1 = 0.8 mm",
            "Holesize 1. = 0.8 Tolerance = +0/-0 PLATED mm Quantity = 1",
            "Holesize 1. = 0.800000 PLATED MM Quantity = 1",
            "Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM",
            "Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1 extra",
            "T0 Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1",
            "T1234567890 Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1",
            "Holesize 0. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1",
            "Holesize 1. = -0.8 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1",
            "Holesize 1. = 0.800000 Tolerance = +0.000000/-0.000000 PLATED NON_PLATED MM Quantity = 1",
            "Holesize 1. = 0.000000 Tolerance = +0.000000/-0.000000 PLATED MM Quantity = 1",
            // 偏差不是十进制数（TEST-005 #27）
            "Holesize 1. = 0.8 Tolerance = +abc/-0 PLATED MM Quantity = 1",
            "Holesize 1. = 0.8 Tolerance = +0/-abc PLATED MM Quantity = 1",
        ] {
            assert_eq!(parse(line.as_bytes()), None, "{line}");
        }
        assert_eq!(
            parse(b"Holesize 1. = 0.8\xff Tolerance = +0/-0 PLATED MM Quantity = 1"),
            None
        );
    }

    #[test]
    fn mils_convert_exactly() {
        let h = parse(
            b"T01 Holesize 1. = 31.500000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1",
        )
        .expect("mils");
        let (d, unit) = h.length();
        assert_eq!((d, unit), (dec(31_500_000, 9), LengthUnit::Inch));
        assert_eq!(coord::to_nm(d, unit), Ok(Nm(800_100)));
        let h = parse(
            b"T02 Holesize 2. = 21.650000 Tolerance = +0.000000/-0.000000 PLATED MILS Quantity = 1",
        )
        .expect("mils");
        let (d, unit) = h.length();
        assert_eq!(coord::to_nm(d, unit), Ok(Nm(549_910)));
    }
}
