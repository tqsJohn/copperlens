//! 旁路参数文件（Allegro `nc_param.txt`）：只作格式提示（Source::Sidecar），供 TASK-014 在包级调用。
//!
//! 提示只给 excellon_format_undeclared 的候选追加证据、调整 confidence / recommended，并写入
//! DrillDoc.hints；不改 chosen，也不改任何 Blocked 字段（D4 + C3）。

use copperlens_model::decimal::LengthUnit;
use copperlens_model::diag::{Diagnostic, Evidence, ExcellonCode, Stance};
use copperlens_model::drill::{DrillDoc, FormatHint, ZeroMode};
use copperlens_model::source::{Provenance, Source, SourceFile};

use super::format::rescore;
use super::overrides::{spec_from_interpretation, FormatSpec};

/// 包中 basename 为 `nc_param.txt`（不区分大小写）的 Allegro 参数文件给出的提示，
/// 每项为 (参数文件的 path, 提示)。识别 INTEGER-PLACES、DECIMAL-PLACES、SUPPRESS-LEAD-ZEROES、
/// SUPPRESS-TRAIL-ZEROES 与 ENGLISH / METRIC；什么都没识别出的文件不产生提示。
pub fn hints_from_package(files: &[&SourceFile]) -> Vec<(String, FormatHint)> {
    files
        .iter()
        .filter(|file| {
            let name = file.path.rsplit('/').next().unwrap_or(&file.path);
            name.eq_ignore_ascii_case("nc_param.txt")
        })
        .filter_map(|file| Some((file.path.clone(), nc_param(&file.bytes, &file.path)?)))
        .collect()
}

/// 解析 nc_param.txt：每行按空白切分，关键字在行首（可带 `;` 结尾）。
fn nc_param(bytes: &[u8], path: &str) -> Option<FormatHint> {
    let text = String::from_utf8_lossy(bytes);
    let (mut int_digits, mut dec_digits) = (None, None);
    let (mut lead, mut trail) = (None, None);
    let mut unit = None;
    for line in text.lines() {
        let mut words = line
            .split_ascii_whitespace()
            .map(|w| w.trim_end_matches(';'));
        let Some(keyword) = words.next() else {
            continue;
        };
        let value = words.next();
        match keyword.to_ascii_uppercase().as_str() {
            "INTEGER-PLACES" => int_digits = value.and_then(places),
            "DECIMAL-PLACES" => dec_digits = value.and_then(places),
            // 只写关键字表示 YES
            "SUPPRESS-LEAD-ZEROES" => lead = flag(value),
            "SUPPRESS-TRAIL-ZEROES" => trail = flag(value),
            "ENGLISH" => unit = Some(LengthUnit::Inch),
            "METRIC" => unit = Some(LengthUnit::Mm),
            "OUTPUT-UNITS" => match value.map(str::to_ascii_uppercase).as_deref() {
                Some("ENGLISH") => unit = Some(LengthUnit::Inch),
                Some("METRIC") => unit = Some(LengthUnit::Mm),
                _ => {}
            },
            _ => {}
        }
    }
    let zeros = match (lead, trail) {
        // 同时省略前导与尾随零：无法解码，不给提示
        (Some(true), Some(true)) => None,
        (Some(true), _) => Some(ZeroMode::Tz),
        (_, Some(true)) => Some(ZeroMode::Lz),
        // 都不省略：满位数字串按 TZ 解码与 LZ 相同
        (Some(false), Some(false)) => Some(ZeroMode::Tz),
        _ => None,
    };
    let digits = int_digits.zip(dec_digits);
    if unit.is_none() && zeros.is_none() && digits.is_none() {
        return None;
    }
    Some(FormatHint {
        source: Source::Sidecar,
        detail: format!("sidecar:{path}"),
        unit,
        zeros,
        digits,
    })
}

/// 1–9 的位数。
fn places(value: &str) -> Option<u8> {
    value.parse::<u8>().ok().filter(|n| (1..=9).contains(n))
}

/// `YES` / `NO`；缺省为 YES。
fn flag(value: Option<&str>) -> Option<bool> {
    match value.map(str::to_ascii_uppercase).as_deref() {
        None | Some("YES") => Some(true),
        Some("NO") => Some(false),
        _ => None,
    }
}

/// 把提示写入 doc.hints，并给 excellon_format_undeclared 候选追加证据（各分量都一致为支持，任一不同为
/// 反对）、重新评定 confidence / recommended。diags 应为该文件的诊断；不改 chosen，不改 Blocked。
pub fn apply_hints(doc: &mut DrillDoc, diags: &mut [Diagnostic], hints: &[FormatHint]) {
    doc.hints.extend(hints.iter().cloned());
    for diag in diags
        .iter_mut()
        .filter(|d| d.code == ExcellonCode::FormatUndeclared.into())
    {
        for candidate in &mut diag.candidates {
            let Some(spec) = spec_from_interpretation(&candidate.interpretation) else {
                continue;
            };
            for hint in hints {
                if let Some(stance) = compare(spec, hint) {
                    candidate.evidence.push(Evidence {
                        stance,
                        provenance: Provenance {
                            source: hint.source,
                            span: None,
                            detail: Some(hint.detail.clone()),
                        },
                    });
                }
            }
        }
        rescore(&mut diag.candidates);
    }
}

/// 候选与提示共同给出的分量全部一致 → 支持；任一不同 → 反对；没有可比的分量 → 无证据。
fn compare(spec: FormatSpec, hint: &FormatHint) -> Option<Stance> {
    let checks = [
        hint.unit.map(|unit| unit == spec.unit),
        hint.zeros.zip(spec.zeros).map(|(a, b)| a == b),
        hint.digits.zip(spec.digits).map(|(a, b)| a == b),
    ];
    let mut compared = checks.into_iter().flatten().peekable();
    compared.peek()?;
    Some(if compared.all(|same| same) {
        Stance::Supports
    } else {
        Stance::Contradicts
    })
}
