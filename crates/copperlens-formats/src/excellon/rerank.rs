//! 几何印证（供 TASK-014 调用）：对格式未定的文件，用板框与焊盘位置为每个候选打分。
//!
//! 每个候选重新解码孔位，统计落在板框内与距焊盘中心 ≤ 50_000 nm 的千分比，追加一条
//! Source::GeometryEvidence 证据（detail `inside_outline=<n>‰ on_pad=<m>‰`）并重新评定 confidence /
//! recommended；不改 chosen，也不改任何 Blocked 字段（缺少几何印证只能降低 confidence，几何印证本身
//! 也不能填 chosen）。

use copperlens_model::diag::{Confidence, Diagnostic, Evidence, ExcellonCode, Stance};
use copperlens_model::graphics::BBox;
use copperlens_model::nm::Point;
use copperlens_model::source::{FileOverride, Provenance, Source, SourceFile};

use super::format::{self, rescore};
use super::overrides::{spec_from_interpretation, FileOverrides};
use super::{body, header, lexer};

/// 孔位与焊盘中心的最大距离（nm）。
const PAD_RADIUS: i128 = 50_000;

/// 用板框（Profile 中心线的 bbox）与焊盘中心点为 file 的格式歧义诊断重排候选。
///
/// outline 为 None 时不做任何事；覆盖参数已确定格式的文件不重排。只处理首个 span 属于该文件的
/// excellon_format_undeclared / excellon_format_conflict；解码不出孔位的候选不追加证据。
pub fn rerank_with_geometry(
    file: &SourceFile,
    overrides: &[FileOverride],
    diags: &mut [Diagnostic],
    outline: Option<BBox>,
    pads: &[Point],
) {
    let Some(outline) = outline else {
        return;
    };
    let path = file.path.as_str();
    let lines = lexer::lex(&file.bytes);
    let scan = header::scan(&lines, path, lexer::eof_pos(&file.bytes));
    if FileOverrides::collect(overrides, path)
        .format
        .is_some_and(|spec| format::resolved_by(&scan, spec))
    {
        return;
    }
    let mut pads = pads.to_vec();
    pads.sort_unstable();
    for diag in diags.iter_mut().filter(|d| {
        (d.code == ExcellonCode::FormatUndeclared.into()
            || d.code == ExcellonCode::FormatConflict.into())
            && d.spans.first().is_some_and(|span| span.path == path)
    }) {
        for candidate in &mut diag.candidates {
            let Some(spec) = spec_from_interpretation(&candidate.interpretation) else {
                continue;
            };
            let exec = body::execute(&scan.stmts, Some(spec.format()), path);
            let total = exec.hits.len();
            if total == 0 {
                continue;
            }
            let inside = exec.hits.iter().filter(|h| outline.contains(h.at)).count();
            let on_pad = exec.hits.iter().filter(|h| near_pad(&pads, h.at)).count();
            let (inside, on_pad) = (permille(inside, total), permille(on_pad, total));
            let stance = if level(inside, on_pad) == Confidence::Low {
                Stance::Contradicts
            } else {
                Stance::Supports
            };
            candidate.evidence.push(Evidence {
                stance,
                provenance: Provenance {
                    source: Source::GeometryEvidence,
                    span: None,
                    detail: Some(format!("inside_outline={inside}‰ on_pad={on_pad}‰")),
                },
            });
        }
        rescore(&mut diag.candidates);
    }
}

/// 几何印证的等级：High：板框内 ≥ 990‰ 且焊盘上 ≥ 900‰；Medium：板框内 ≥ 900‰；否则 Low。
fn level(inside: u32, on_pad: u32) -> Confidence {
    if inside >= 990 && on_pad >= 900 {
        Confidence::High
    } else if inside >= 900 {
        Confidence::Medium
    } else {
        Confidence::Low
    }
}

/// rerank 追加的证据（detail `inside_outline=<n>‰ on_pad=<m>‰`）对应的等级；其他证据为 None。
pub(super) fn level_of(evidence: &Evidence) -> Option<Confidence> {
    if evidence.provenance.source != Source::GeometryEvidence {
        return None;
    }
    let detail = evidence.provenance.detail.as_deref()?;
    let (inside, on_pad) = detail
        .strip_prefix("inside_outline=")?
        .strip_suffix('‰')?
        .split_once("‰ on_pad=")?;
    Some(level(inside.parse().ok()?, on_pad.parse().ok()?))
}

/// part / total 的千分比（向下取整）。
fn permille(part: usize, total: usize) -> u32 {
    u32::try_from(part.saturating_mul(1000) / total.max(1)).unwrap_or(u32::MAX)
}

/// at 与某个焊盘中心的距离 ≤ [`PAD_RADIUS`]；pads 已按 (x, y) 排序。
fn near_pad(pads: &[Point], at: Point) -> bool {
    let (x, y) = (i128::from(at.x.0), i128::from(at.y.0));
    let start = pads.partition_point(|p| i128::from(p.x.0) < x - PAD_RADIUS);
    pads[start..]
        .iter()
        .take_while(|p| i128::from(p.x.0) <= x + PAD_RADIUS)
        .any(|p| {
            let (dx, dy) = (i128::from(p.x.0) - x, i128::from(p.y.0) - y);
            dx * dx + dy * dy <= PAD_RADIUS * PAD_RADIUS
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use copperlens_model::nm::Nm;

    #[test]
    fn levels_and_detail_round_trip() {
        assert_eq!(level(1000, 900), Confidence::High);
        assert_eq!(level(990, 899), Confidence::Medium);
        assert_eq!(level(899, 1000), Confidence::Low);
        let evidence = Evidence {
            stance: Stance::Supports,
            provenance: Provenance {
                source: Source::GeometryEvidence,
                span: None,
                detail: Some("inside_outline=995‰ on_pad=900‰".to_owned()),
            },
        };
        assert_eq!(level_of(&evidence), Some(Confidence::High));
        assert_eq!(permille(2, 3), 666);
        let pads = [Point {
            x: Nm(100_000),
            y: Nm(0),
        }];
        assert!(near_pad(
            &pads,
            Point {
                x: Nm(130_000),
                y: Nm(40_000)
            }
        ));
        assert!(!near_pad(
            &pads,
            Point {
                x: Nm(140_000),
                y: Nm(40_000)
            }
        ));
    }
}
