//! PTH / NPTH 三值（PITFALLS E10）：按 tool 合并 XNC 属性与生成器注释给出的镀铜线索。
//!
//! - `TF.FileFunction` 的 Plated / NonPlated → 全部 tool，`TA.AperFunction` → 随后定义的 tool
//!   （Source::XncAttribute）；Altium `;TYPE=PLATED|NON_PLATED` 段 → 段内定义的 tool（GeneratorComment，
//!   detail "altium:TYPE"）；Allegro `;T<n> Holesize … PLATED|NON_PLATED|OPTIONAL …` → 该 tool
//!   （GeneratorComment，OPTIONAL 为 Unknown）；不带 T 前缀的 Holesize → 按 M00 分段顺序归属的 tool
//!   （推断，不是声明：GeometryEvidence，detail "allegro:Holesize+M00"，见 sections.rs）；
//! - 同一 tool 的线索不一致 → excellon_plating_conflict（Warning），取 XncAttribute 的值，candidates
//!   列出全部来源；
//! - drill_plating 覆盖作用于全部 tool（UserOverride），与文件线索不同时出 excellon_override_applied
//!   （被替换的线索全是推断时消息写 inferred，不称为声明）；
//! - 没有任何线索 → Plating::Unknown，source 为 None。解析器本身不出 excellon_plating_unknown：TASK-014
//!   合并文件名规则后对仍为 Unknown 的 tool 调用 [`unknown_plating_diagnostic`]。

use std::collections::BTreeMap;

use copperlens_model::diag::{
    assign_ids, Candidate, Confidence, Diagnostic, Evidence, ExcellonCode, ResolveArg, Stance,
    DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::drill::{Plating, PlatingInfo};
use copperlens_model::graphics::SrcPos;
use copperlens_model::source::{Provenance, Source, Span};

/// 一条镀铜线索。
#[derive(Debug, Clone, Copy)]
pub(super) struct PlatingClaim {
    /// None 表示整个文件（TF.FileFunction）。
    pub tool: Option<u32>,
    pub value: Plating,
    pub source: Source,
    pub detail: &'static str,
    /// 线索所在的注释行。
    pub pos: SrcPos,
}

/// 每个 tool 的镀铜状态，以及冲突 / 覆盖诊断。
pub(super) fn resolve(
    claims: &[PlatingClaim],
    tools: &[(u32, SrcPos)],
    ovr: Option<Plating>,
    path: &str,
) -> (BTreeMap<u32, PlatingInfo>, Vec<Diagnostic>) {
    let mut infos = BTreeMap::new();
    let mut diags = Vec::new();
    // 与覆盖值不同的第一条文件线索；这些线索中是否有声明（全是推断时消息不称为声明）
    let mut replaced: Option<SrcPos> = None;
    let mut replaced_declared = false;
    // 线索在 claims 中的下标：文件级（tool 为 None）与按 tool，一次建成
    let mut file_wide: Vec<usize> = Vec::new();
    let mut by_tool: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, claim) in claims.iter().enumerate() {
        match claim.tool {
            None => file_wide.push(i),
            Some(t) => by_tool.entry(t).or_default().push(i),
        }
    }
    for &(number, pos) in tools {
        // 两个有序下标列表归并：与按 claims 顺序过滤 `tool.is_none_or(|t| t == number)` 逐一相同
        let mut indices: Vec<usize> = file_wide.clone();
        indices.extend(by_tool.get(&number).into_iter().flatten().copied());
        indices.sort_unstable();
        let own: Vec<&PlatingClaim> = indices.iter().map(|&i| &claims[i]).collect();
        let definite: Vec<&PlatingClaim> = own
            .iter()
            .copied()
            .filter(|c| c.value != Plating::Unknown)
            .collect();
        let conflict = definite.iter().any(|c| c.value != definite[0].value);
        let adopted: Option<(Plating, Source, String)> = match ovr {
            Some(value) => {
                for claim in definite.iter().filter(|c| c.value != value) {
                    if replaced.is_none_or(|p| claim.pos.byte_start < p.byte_start) {
                        replaced = Some(claim.pos);
                    }
                    replaced_declared |= claim.source.is_format_declaration();
                }
                Some((
                    value,
                    Source::UserOverride,
                    format!("drill_plating={}", value.as_str()),
                ))
            }
            None => {
                let xnc: Vec<&&PlatingClaim> = definite
                    .iter()
                    .filter(|c| c.source == Source::XncAttribute)
                    .collect();
                let decisive = if !conflict {
                    // 一致：优先 XncAttribute，同级取文件中靠前的
                    xnc.first().copied().or(definite.first())
                } else if xnc.iter().all(|c| c.value == xnc[0].value) {
                    // 不一致：取 XncAttribute 的值（XNC 线索之间也不一致时不采用任何值）
                    xnc.first().copied()
                } else {
                    None
                };
                decisive.map(|c| (c.value, c.source, c.detail.to_owned()))
            }
        };
        if conflict {
            let chosen = adopted.as_ref().map(|(value, source, _)| (*value, *source));
            diags.push(conflict_diag(number, pos, &definite, chosen, path));
        }
        let info = match (adopted, own.first()) {
            (Some((value, source, detail)), _) => PlatingInfo {
                value,
                source: Some(source),
                detail: Some(detail),
            },
            // 只有 OPTIONAL：仍为 Unknown，但记录来源
            (None, Some(claim)) if !conflict => PlatingInfo {
                value: Plating::Unknown,
                source: Some(claim.source),
                detail: Some(claim.detail.to_owned()),
            },
            (None, _) => PlatingInfo {
                value: Plating::Unknown,
                source: None,
                detail: None,
            },
        };
        infos.insert(number, info);
    }
    if let (Some(value), Some(pos)) = (ovr, replaced) {
        let origin = if replaced_declared {
            "declared in"
        } else {
            "inferred from"
        };
        let message = format!(
            "drill_plating override {} replaces the plating {origin} the file",
            value.as_str()
        );
        diags.push(
            Diagnostic::new(ExcellonCode::OverrideApplied, message).with_span(pos.to_span(path)),
        );
    }
    (infos, diags)
}

/// 一个 tool 的 excellon_plating_conflict：每个取值一个候选，证据为全部线索。
fn conflict_diag(
    number: u32,
    pos: SrcPos,
    definite: &[&PlatingClaim],
    chosen: Option<(Plating, Source)>,
    path: &str,
) -> Diagnostic {
    let values: Vec<Plating> = [Plating::Plated, Plating::NonPlated]
        .into_iter()
        .filter(|&value| definite.iter().any(|c| c.value == value))
        .collect();
    let mut candidates: Vec<Candidate> = values
        .iter()
        .map(|&value| {
            let evidence = definite
                .iter()
                .map(|c| Evidence {
                    stance: if c.value == value {
                        Stance::Supports
                    } else {
                        Stance::Contradicts
                    },
                    provenance: Provenance {
                        source: c.source,
                        span: Some(c.pos.to_span(path)),
                        detail: Some(c.detail.to_owned()),
                    },
                })
                .collect();
            let xnc = definite
                .iter()
                .any(|c| c.value == value && c.source == Source::XncAttribute);
            Candidate {
                interpretation: BTreeMap::from([(
                    "drill_plating".to_owned(),
                    value.as_str().to_owned(),
                )]),
                evidence,
                consequence: BTreeMap::new(),
                confidence: if xnc {
                    Confidence::High
                } else {
                    Confidence::Medium
                },
                recommended: false,
            }
        })
        .collect();
    let best = candidates.iter().map(|c| c.confidence).min();
    let ties = candidates
        .iter()
        .filter(|c| Some(c.confidence) == best)
        .count();
    for candidate in &mut candidates {
        candidate.recommended = ties == 1 && Some(candidate.confidence) == best;
    }
    let sources: Vec<String> = definite
        .iter()
        .map(|c| format!("{} {}", c.detail, c.value.as_str()))
        .collect();
    let outcome = match chosen {
        Some((value, _)) => format!("{} is used", value.as_str()),
        None => "plating stays unknown".to_owned(),
    };
    let message = format!(
        "T{number} plating sources disagree ({}); {outcome}",
        sources.join(", ")
    );
    let diag = definite.iter().fold(
        Diagnostic::new(ExcellonCode::PlatingConflict, message).with_span(pos.to_span(path)),
        |diag, c| diag.with_span(c.pos.to_span(path)),
    );
    let diag = values
        .iter()
        .fold(diag.with_candidates(candidates), |diag, value| {
            diag.with_resolve(ResolveArg::file_override(
                "drill_plating",
                path,
                value.as_str(),
            ))
        });
    match chosen
        .and_then(|(value, source)| Some((values.iter().position(|v| *v == value)?, source)))
    {
        // source 只会是 XncAttribute 或 UserOverride（均为格式声明），index 来自 values
        Some((index, source)) => diag
            .with_chosen(index, source)
            .expect("plating chosen comes from a declaration source and an existing candidate"),
        None => diag,
    }
}

/// excellon_plating_unknown（Info）：TASK-014 合并文件名规则后，对仍为 Unknown 的 tool 输出一条诊断，
/// resolve_with 给出 drill_plating 的 plated 与 non_plated 两个值。
///
/// EC-114：消息只逐个列出前 [`DIAG_OUTPUTS_LISTED_MAX`] 个 tool，更多时其后写
/// `" and <n> more tool(s)"`；不超过该数时消息与列出全部 tool 相同。不阻断，affected_outputs 恒为空。
pub fn unknown_plating_diagnostic(path: &str, tools: &[u32]) -> Diagnostic {
    let listed = &tools[..tools.len().min(DIAG_OUTPUTS_LISTED_MAX)];
    let mut list = listed
        .iter()
        .map(|t| format!("T{t}"))
        .collect::<Vec<_>>()
        .join(", ");
    let omitted = tools.len() - listed.len();
    if omitted > 0 {
        list.push_str(&format!(" and {omitted} more tool(s)"));
    }
    let message = format!(
        "plating of {list} is unknown (no X2 / XNC attribute, generator comment or file name rule); \
         set drill_plating if it matters"
    );
    let span = Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    };
    let mut diags = [[Plating::Plated, Plating::NonPlated].iter().fold(
        Diagnostic::new(ExcellonCode::PlatingUnknown, message).with_span(span),
        |diag, value| {
            diag.with_resolve(ResolveArg::file_override(
                "drill_plating",
                path,
                value.as_str(),
            ))
        },
    )];
    assign_ids(&mut diags);
    let [diag] = diags;
    diag
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: u32) -> SrcPos {
        SrcPos {
            byte_start: u64::from(line) * 100,
            byte_end: u64::from(line) * 100 + 10,
            line,
            col: 1,
        }
    }

    fn claim(tool: u32, source: Source, line: u32) -> PlatingClaim {
        PlatingClaim {
            tool: Some(tool),
            value: Plating::Plated,
            source,
            detail: "test",
            pos: at(line),
        }
    }

    /// 覆盖为 non_plated 时 excellon_override_applied 的消息与位置行。
    fn applied(claims: &[PlatingClaim]) -> (String, u32) {
        let tools = [(1, at(10)), (2, at(11))];
        let (_, diags) = resolve(claims, &tools, Some(Plating::NonPlated), "d.drl");
        let diag = diags
            .iter()
            .find(|d| d.code.as_str() == "excellon_override_applied")
            .expect("override applied");
        (diag.message.clone(), diag.spans[0].line)
    }

    #[test]
    fn override_message_names_inferred_plating() {
        // 被替换的线索全是推断时不称为声明；只要有声明被替换，措辞与位置都不变（RV2-MAINT-003）
        let inferred = Source::GeometryEvidence;
        assert_eq!(
            applied(&[claim(1, inferred, 2), claim(2, inferred, 3)]),
            (
                "drill_plating override non_plated replaces the plating inferred from the file"
                    .to_owned(),
                2
            )
        );
        for declared in [Source::GeneratorComment, Source::XncAttribute] {
            assert_eq!(
                applied(&[claim(1, inferred, 2), claim(2, declared, 3)]),
                (
                    "drill_plating override non_plated replaces the plating declared in the file"
                        .to_owned(),
                    2
                )
            );
        }
    }

    #[test]
    fn override_message_keeps_declared_when_inferred_follows() {
        // 声明线索在前、推断线索在后（跨 tool 与同一 tool）：后到的推断线索不能冲掉已记下的声明
        let inferred = Source::GeometryEvidence;
        for declared in [Source::GeneratorComment, Source::XncAttribute] {
            for claims in [
                [claim(1, declared, 2), claim(2, inferred, 3)],
                [claim(1, declared, 2), claim(1, inferred, 3)],
            ] {
                assert_eq!(
                    applied(&claims),
                    (
                        "drill_plating override non_plated replaces the plating declared in the file"
                            .to_owned(),
                        2
                    )
                );
            }
        }
    }
}
