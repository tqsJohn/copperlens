//! excellon_format / drill_plating 覆盖参数：值文法、校验，以及与候选 interpretation 共用的格式化函数。
//!
//! - excellon_format：`<metric|inch>[,<lz|tz>[,<int>:<dec>]]`（与 CommandSpec 的说明一致），int、dec 为
//!   1–9 的单个数字，只能跟在零省略之后；覆盖相应分量（Source::UserOverride）；
//! - drill_plating：`plated` | `non_plated`，作用于文件中的全部 tool。
//!
//! 候选的 interpretation 与 resolve_with 的值都由 [`interpretation`] / [`format_value`] 生成，
//! 二者都是 [`parse_excellon_format`] 的逆，resolve_with 中的值可以原样作为覆盖值回传。

use std::collections::BTreeMap;

use copperlens_model::decimal::LengthUnit;
use copperlens_model::drill::{ExcellonFormat, NumberFormat, Plating, ZeroMode};
use copperlens_model::source::FileOverride;

/// 本格式接受的按文件覆盖参数。
pub const ARGS: [&str; 2] = ["excellon_format", "drill_plating"];

/// excellon_format 的取值：单位必选，零省略与位数可选（位数只在零省略之后出现）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FormatSpec {
    pub unit: LengthUnit,
    pub zeros: Option<ZeroMode>,
    /// (整数位, 小数位)，只在 zeros 为 Some 时有意义。
    pub digits: Option<(u8, u8)>,
}

impl FormatSpec {
    /// 对应的 Excellon 格式：零省略与位数都给出时为定长格式，否则为十进制（坐标自带小数点）。
    pub fn format(self) -> ExcellonFormat {
        let number = match (self.zeros, self.digits) {
            (Some(zeros), Some((int_digits, dec_digits))) => NumberFormat::Fixed {
                zeros,
                int_digits,
                dec_digits,
            },
            _ => NumberFormat::Decimal,
        };
        ExcellonFormat {
            unit: self.unit,
            number,
        }
    }
}

/// 校验覆盖参数的值：arg 必须是 [`ARGS`] 之一，值符合对应文法。错误消息为英文一句。
pub fn validate(arg: &str, value: &str) -> Result<(), String> {
    match arg {
        "excellon_format" => parse_excellon_format(value).map(|_| ()),
        "drill_plating" => parse_drill_plating(value).map(|_| ()),
        _ => Err(format!(
            "argument '{arg}' does not apply to Excellon files (expected one of: {})",
            ARGS.join(", ")
        )),
    }
}

/// 解析 excellon_format 的值 `<metric|inch>[,<lz|tz>[,<int>:<dec>]]`（区分大小写，不允许空白）。
pub fn parse_excellon_format(value: &str) -> Result<FormatSpec, String> {
    let invalid = || {
        format!(
            "excellon_format must look like <metric|inch>[,<lz|tz>[,<int>:<dec>]] with int and dec \
             single digits 1-9, got '{value}'"
        )
    };
    let mut parts = value.split(',');
    let unit = match parts.next() {
        Some("metric") => LengthUnit::Mm,
        Some("inch") => LengthUnit::Inch,
        _ => return Err(invalid()),
    };
    let zeros = match parts.next() {
        None => None,
        Some("lz") => Some(ZeroMode::Lz),
        Some("tz") => Some(ZeroMode::Tz),
        Some(_) => return Err(invalid()),
    };
    let digits = match parts.next() {
        None => None,
        Some(text) => Some(parse_digits(text).ok_or_else(invalid)?),
    };
    if parts.next().is_some() {
        return Err(invalid());
    }
    Ok(FormatSpec {
        unit,
        zeros,
        digits,
    })
}

/// 解析 drill_plating 的值。
pub fn parse_drill_plating(value: &str) -> Result<Plating, String> {
    match value {
        "plated" => Ok(Plating::Plated),
        "non_plated" => Ok(Plating::NonPlated),
        _ => Err(format!(
            "drill_plating must be plated or non_plated, got '{value}'"
        )),
    }
}

/// `<i>:<d>`，i、d 为 1–9 的单个数字（与 `;FILE_FORMAT=` 的位数文法相同）。
pub(super) fn parse_digits(text: &str) -> Option<(u8, u8)> {
    match text.as_bytes() {
        [i @ b'1'..=b'9', b':', d @ b'1'..=b'9'] => Some((i - b'0', d - b'0')),
        _ => None,
    }
}

/// 覆盖值文本，例如 `inch,tz,2:4`、`metric`；没有零省略时不写位数。
pub fn format_value(spec: FormatSpec) -> String {
    let mut out = unit_text(spec.unit).to_owned();
    if let Some(zeros) = spec.zeros {
        out.push(',');
        out.push_str(zeros_text(zeros));
        if let Some(digits) = spec.digits {
            out.push(',');
            out.push_str(&digits_text(digits));
        }
    }
    out
}

/// 候选的 interpretation：`unit`，以及给出时的 `zeros` 与 `digits`（取值写法同覆盖值）。
pub fn interpretation(spec: FormatSpec) -> BTreeMap<String, String> {
    let mut map = BTreeMap::from([("unit".to_owned(), unit_text(spec.unit).to_owned())]);
    if let Some(zeros) = spec.zeros {
        map.insert("zeros".to_owned(), zeros_text(zeros).to_owned());
        if let Some(digits) = spec.digits {
            map.insert("digits".to_owned(), digits_text(digits));
        }
    }
    map
}

/// [`interpretation`] 的逆：按覆盖值文法重新解析。
pub(super) fn spec_from_interpretation(map: &BTreeMap<String, String>) -> Option<FormatSpec> {
    let mut value = map.get("unit")?.clone();
    for key in ["zeros", "digits"] {
        match map.get(key) {
            Some(part) => {
                value.push(',');
                value.push_str(part);
            }
            None => break,
        }
    }
    parse_excellon_format(&value).ok()
}

/// 单位的覆盖值写法。
pub(super) const fn unit_text(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "metric",
        LengthUnit::Inch => "inch",
    }
}

/// 零省略的覆盖值写法。
pub(super) const fn zeros_text(zeros: ZeroMode) -> &'static str {
    match zeros {
        ZeroMode::Lz => "lz",
        ZeroMode::Tz => "tz",
    }
}

/// 位数的覆盖值写法 `<i>:<d>`。
pub(super) fn digits_text((int_digits, dec_digits): (u8, u8)) -> String {
    format!("{int_digits}:{dec_digits}")
}

/// 一个文件生效的覆盖：同一参数给出多次时以最后一次为准；值不合法的覆盖被忽略
/// （调用方应先用 [`validate`] 以 invalid_args 拒绝它们）。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct FileOverrides {
    pub format: Option<FormatSpec>,
    pub plating: Option<Plating>,
}

impl FileOverrides {
    /// 只取 `file == path` 的覆盖。
    pub(super) fn collect(overrides: &[FileOverride], path: &str) -> FileOverrides {
        let mut out = FileOverrides::default();
        for o in overrides.iter().filter(|o| o.file == path) {
            match o.arg.as_str() {
                "excellon_format" => {
                    if let Ok(spec) = parse_excellon_format(&o.value) {
                        out.format = Some(spec);
                    }
                }
                "drill_plating" => {
                    if let Ok(plating) = parse_drill_plating(&o.value) {
                        out.plating = Some(plating);
                    }
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_value_round_trips() {
        for value in [
            "metric",
            "inch",
            "metric,lz",
            "inch,tz",
            "inch,tz,2:4",
            "metric,lz,4:4",
        ] {
            let spec = parse_excellon_format(value).expect(value);
            assert_eq!(format_value(spec), value);
            assert_eq!(
                spec_from_interpretation(&interpretation(spec)),
                Some(spec),
                "{value}"
            );
        }
    }

    #[test]
    fn invalid_values_are_rejected() {
        for value in [
            "",
            "feet",
            "METRIC",
            "metric,",
            "metric,xz",
            "metric,tz,3",
            "metric,tz,0:3",
            "metric,tz,10:3",
            "metric,tz,3:3,x",
            "metric,3:3",
            " metric",
        ] {
            assert!(parse_excellon_format(value).is_err(), "{value:?}");
            assert!(validate("excellon_format", value).is_err(), "{value:?}");
        }
        assert!(validate("drill_plating", "plated").is_ok());
        assert!(validate("drill_plating", "non_plated").is_ok());
        assert!(validate("drill_plating", "optional").is_err());
        assert!(validate("gerber_units", "mm").is_err());
    }
}
