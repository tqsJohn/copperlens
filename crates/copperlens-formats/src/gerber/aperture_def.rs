//! %AD：标准光圈（C / R / O / P）与宏引用，参数保存为精确 Decimal。所有者：TASK-010
//!
//! 文法 `AD D<nn> <模板名> [',' 参数 {'X' 参数}]`（GS §4.3），nn ≥ 10。参数个数：
//! C 1–3、R / O 2–4、P 2–5；比基本参数多 1 个时为圆孔直径，多 2 个时为已弃用的矩形孔
//! （GS §8.2.2，调用方另记 gerber_deprecated_command）。尺寸不得为负；P 的顶点数必须是
//! 3..=12 的整数。宏模板必须在 AD 之前由 %AM 定义。

use std::collections::BTreeMap;

use copperlens_model::aperture::{ApertureDef, ApertureHole, MacroTemplate};
use copperlens_model::decimal::{parse_decimal, Decimal};
use copperlens_model::graphics::DCode;

/// 一条合法的 %AD。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedAd {
    pub code: DCode,
    pub def: ApertureDef,
    /// 是否使用了已弃用的矩形孔。
    pub rect_hole: bool,
}

/// 解析 `AD` 之后的文本（如 `D10C,0.5`）；不合法时返回原因。
pub(crate) fn parse_ad(
    text: &str,
    macros: &BTreeMap<String, MacroTemplate>,
) -> Result<ParsedAd, String> {
    let (code, rest) = parse_dcode(text)?;
    let (name, params) = match rest.split_once(',') {
        Some((name, params)) => (name, Some(params)),
        None => (rest, None),
    };
    let params = match params {
        Some(text) => text
            .split('X')
            .map(|p| {
                parse_decimal(p.trim()).map_err(|e| format!("parameter {p:?} of D{}: {e}", code.0))
            })
            .collect::<Result<Vec<_>, _>>()?,
        None => Vec::new(),
    };
    let name = name.trim();
    let (def, rect_hole) = match name {
        "C" => standard(&params, 1, |p, hole| ApertureDef::Circle {
            diameter: p[0],
            hole,
        })?,
        "R" => standard(&params, 2, |p, hole| ApertureDef::Rect {
            x: p[0],
            y: p[1],
            hole,
        })?,
        "O" => standard(&params, 2, |p, hole| ApertureDef::Obround {
            x: p[0],
            y: p[1],
            hole,
        })?,
        "P" => polygon(&params)?,
        "" => return Err(format!("D{} has no aperture template", code.0)),
        _ if macros.contains_key(name) => (
            ApertureDef::Macro {
                name: name.to_owned(),
                params,
            },
            false,
        ),
        _ => {
            return Err(format!(
                "D{} uses template {name:?}, which is neither a standard aperture nor a macro defined earlier",
                code.0
            ))
        }
    };
    Ok(ParsedAd {
        code,
        def,
        rect_hole,
    })
}

/// 解析 `D<nn>` 前缀（nn ≥ 10，不超过 u32），返回 D 码与其后的文本。
pub(crate) fn parse_dcode(text: &str) -> Result<(DCode, &str), String> {
    let digits = text
        .strip_prefix('D')
        .ok_or_else(|| format!("{text:?} does not start with an aperture number D<nn>"))?;
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    let number: u32 = digits[..len]
        .parse()
        .map_err(|_| format!("{text:?} does not start with an aperture number D<nn>"))?;
    if number < 10 {
        return Err(format!(
            "aperture number D{number} is reserved; apertures start at D10"
        ));
    }
    Ok((DCode(number), &digits[len..]))
}

/// 标准光圈：base 个基本参数，其后可选圆孔（1 个参数）或已弃用的矩形孔（2 个参数）。
fn standard(
    params: &[Decimal],
    base: usize,
    build: impl Fn(&[Decimal], Option<ApertureHole>) -> ApertureDef,
) -> Result<(ApertureDef, bool), String> {
    if params.len() < base || params.len() > base + 2 {
        return Err(format!(
            "expected {base} to {} parameters, found {}",
            base + 2,
            params.len()
        ));
    }
    non_negative(params)?;
    let (hole, rect) = hole(&params[base..]);
    Ok((build(params, hole), rect))
}

/// P：外接圆直径、顶点数，其后可选旋转角与孔。
fn polygon(params: &[Decimal]) -> Result<(ApertureDef, bool), String> {
    if params.len() < 2 || params.len() > 5 {
        return Err(format!(
            "expected 2 to 5 polygon parameters, found {}",
            params.len()
        ));
    }
    let vertices = integral(params[1])
        .filter(|n| (3..=12).contains(n))
        .ok_or_else(|| "polygon vertex count must be an integer in 3..=12".to_owned())?;
    non_negative(&params[..1])?;
    non_negative(params.get(3..).unwrap_or_default())?;
    let (hole, rect) = hole(params.get(3..).unwrap_or_default());
    Ok((
        ApertureDef::Polygon {
            outer_diameter: params[0],
            vertices,
            rotation_deg: params.get(2).copied().unwrap_or(Decimal {
                mantissa: 0,
                scale: 0,
            }),
            hole,
        },
        rect,
    ))
}

/// 孔参数：1 个为圆孔，2 个为矩形孔，0 个为实心。
fn hole(params: &[Decimal]) -> (Option<ApertureHole>, bool) {
    match *params {
        [diameter] => (Some(ApertureHole::Round { diameter }), false),
        [x, y] => (Some(ApertureHole::Rect { x, y }), true),
        _ => (None, false),
    }
}

fn non_negative(params: &[Decimal]) -> Result<(), String> {
    if params.iter().any(|p| p.mantissa < 0) {
        return Err("aperture sizes must not be negative".to_owned());
    }
    Ok(())
}

/// 值为整数时返回它（如 `6` 或 `6.0`）。
fn integral(d: Decimal) -> Option<u32> {
    let unit = 10i128.checked_pow(d.scale)?;
    if d.mantissa % unit != 0 {
        return None;
    }
    u32::try_from(d.mantissa / unit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(mantissa: i128, scale: u32) -> Decimal {
        Decimal { mantissa, scale }
    }

    fn ad(text: &str) -> Result<ParsedAd, String> {
        let macros = BTreeMap::from([(
            "OC8".to_owned(),
            MacroTemplate {
                name: "OC8".to_owned(),
                statements: Vec::new(),
                pos: copperlens_model::graphics::SrcPos {
                    byte_start: 0,
                    byte_end: 0,
                    line: 1,
                    col: 1,
                },
            },
        )]);
        parse_ad(text, &macros)
    }

    #[test]
    fn standard_templates_keep_exact_decimals() {
        let c = ad("D10C,0.5X0.25").expect("circle");
        assert_eq!(c.code, DCode(10));
        assert_eq!(
            c.def,
            ApertureDef::Circle {
                diameter: dec(5, 1),
                hole: Some(ApertureHole::Round {
                    diameter: dec(25, 2)
                })
            }
        );
        let r = ad("D22R,0.050X0.050X0.01X0.02").expect("rect with rect hole");
        assert!(r.rect_hole);
        let p = ad("D30P,.016X6").expect("polygon");
        assert!(
            matches!(p.def, ApertureDef::Polygon { vertices: 6, outer_diameter, .. } if outer_diameter == dec(16, 3))
        );
        let m = ad("D11OC8,1.6").expect("macro");
        assert_eq!(
            m.def,
            ApertureDef::Macro {
                name: "OC8".to_owned(),
                params: vec![dec(16, 1)]
            }
        );
    }

    #[test]
    fn invalid_definitions_are_rejected() {
        for bad in [
            "D10P,1X2",
            "D10P,1X13",
            "D10P,1X6.5",
            "D9C,1",
            "D10C",
            "D10C,1X2X3X4",
            "D10R,1",
            "D10C,-1",
            "D10ROUND,1",
            "D10C,abc",
            "10C,1",
        ] {
            assert!(ad(bad).is_err(), "{bad} should be rejected");
        }
    }
}
