//! Gerber 的按文件覆盖参数：取值解析与校验。所有者：TASK-010
//!
//! | 参数 | 取值 |
//! |---|---|
//! | gerber_format | FS 原文（`%FS` 与 `*` 之间的部分），如 `LAX46Y46`；不接受增量记法 |
//! | gerber_units | `mm` / `inch` |
//! | image_polarity | `positive` / `negative` |
//! | arc_mode | `single`（G74）/ `multi`（G75） |
//!
//! [`validate`] 供命令层预校验（TASK-014），解析器只应用合法的值。覆盖总是生效：与文件声明不同
//! 或用于消除歧义时，解析器输出 gerber_override_applied。

use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::{CoordFormat, ImagePolarity, Notation};
use copperlens_model::source::FileOverride;

use super::arcs::QuadrantMode;
use super::coord::parse_fs;

/// Gerber 解析器接受的覆盖参数名。
pub const ARGS: [&str; 4] = [
    "gerber_format",
    "gerber_units",
    "image_polarity",
    "arc_mode",
];

/// 校验一个覆盖参数的取值；arg 不是 [`ARGS`] 之一或取值不合法时返回原因。
pub fn validate(arg: &str, value: &str) -> Result<(), String> {
    match arg {
        "gerber_format" => parse_format(value).map(|_| ()),
        "gerber_units" => parse_units(value).map(|_| ()),
        "image_polarity" => parse_image_polarity(value).map(|_| ()),
        "arc_mode" => parse_arc_mode(value).map(|_| ()),
        _ => Err(format!("{arg} is not a Gerber override argument")),
    }
}

/// gerber_format：FS 原文，只接受绝对坐标。
pub(crate) fn parse_format(value: &str) -> Result<CoordFormat, String> {
    let fmt = parse_fs(value).map_err(|e| format!("gerber_format {value:?}: {e}"))?;
    if fmt.notation == Notation::Incremental {
        return Err(format!(
            "gerber_format {value:?}: incremental coordinates are not supported"
        ));
    }
    Ok(fmt)
}

/// gerber_units：mm / inch。
pub(crate) fn parse_units(value: &str) -> Result<LengthUnit, String> {
    match value {
        "mm" => Ok(LengthUnit::Mm),
        "inch" => Ok(LengthUnit::Inch),
        _ => Err(format!("gerber_units {value:?}: expected mm or inch")),
    }
}

/// image_polarity：positive / negative。
pub(crate) fn parse_image_polarity(value: &str) -> Result<ImagePolarity, String> {
    match value {
        "positive" => Ok(ImagePolarity::Positive),
        "negative" => Ok(ImagePolarity::Negative),
        _ => Err(format!(
            "image_polarity {value:?}: expected positive or negative"
        )),
    }
}

/// arc_mode：single / multi。
pub(crate) fn parse_arc_mode(value: &str) -> Result<QuadrantMode, String> {
    match value {
        "single" => Ok(QuadrantMode::Single),
        "multi" => Ok(QuadrantMode::Multi),
        _ => Err(format!("arc_mode {value:?}: expected single or multi")),
    }
}

pub(crate) fn units_str(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Inch => "inch",
    }
}

pub(crate) fn polarity_str(polarity: ImagePolarity) -> &'static str {
    match polarity {
        ImagePolarity::Positive => "positive",
        ImagePolarity::Negative => "negative",
    }
}

/// 对一个文件生效的覆盖值。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Overrides {
    /// 解析后的格式与原文。
    pub format: Option<(CoordFormat, String)>,
    pub units: Option<LengthUnit>,
    pub image_polarity: Option<ImagePolarity>,
    pub arc_mode: Option<QuadrantMode>,
}

/// 取出作用于 path 的 Gerber 覆盖值：只看 file == path 且 arg ∈ [`ARGS`] 的项，同一参数以最后
/// 一项为准；取值不合法的项不应用（命令层已用 [`validate`] 预先拒绝）。
pub(crate) fn collect(path: &str, list: &[FileOverride]) -> Overrides {
    let mut out = Overrides::default();
    for o in list.iter().filter(|o| o.file == path) {
        match o.arg.as_str() {
            "gerber_format" => {
                if let Ok(fmt) = parse_format(&o.value) {
                    out.format = Some((fmt, o.value.clone()));
                }
            }
            "gerber_units" => {
                if let Ok(unit) = parse_units(&o.value) {
                    out.units = Some(unit);
                }
            }
            "image_polarity" => {
                if let Ok(polarity) = parse_image_polarity(&o.value) {
                    out.image_polarity = Some(polarity);
                }
            }
            "arc_mode" => {
                if let Ok(mode) = parse_arc_mode(&o.value) {
                    out.arc_mode = Some(mode);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_accepts_documented_values_only() {
        for (arg, value) in [
            ("gerber_format", "LAX46Y46"),
            ("gerber_format", "TAX25Y25"),
            ("gerber_units", "mm"),
            ("gerber_units", "inch"),
            ("image_polarity", "positive"),
            ("image_polarity", "negative"),
            ("arc_mode", "single"),
            ("arc_mode", "multi"),
        ] {
            assert_eq!(validate(arg, value), Ok(()), "{arg}={value}");
        }
        for (arg, value) in [
            ("gerber_format", "LIX46Y46"),
            ("gerber_format", "LAX46Y36"),
            ("gerber_units", "MM"),
            ("image_polarity", "neg"),
            ("arc_mode", "quadrant"),
            ("layer_role", "copper"),
        ] {
            assert!(validate(arg, value).is_err(), "{arg}={value}");
        }
    }

    #[test]
    fn collect_filters_by_file_and_keeps_the_last_value() {
        let o = |file: &str, arg: &str, value: &str| FileOverride {
            file: file.to_owned(),
            arg: arg.to_owned(),
            value: value.to_owned(),
        };
        let list = [
            o("a.gbr", "gerber_units", "inch"),
            o("a.gbr", "gerber_units", "mm"),
            o("b.gbr", "arc_mode", "single"),
            o("a.gbr", "arc_mode", "sideways"),
        ];
        let got = collect("a.gbr", &list);
        assert_eq!(got.units, Some(LengthUnit::Mm));
        assert_eq!(got.arc_mode, None);
    }
}
