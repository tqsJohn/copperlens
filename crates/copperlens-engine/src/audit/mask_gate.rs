//! 阻焊层极性闸门（[`super::prepare`] 在合成阻焊层之前调用）。所有者：TASK-010
//!
//! 开窗 = compose(L) 仅当文件极性为 Negative 或未声明（dark = 开窗）且 image polarity 已知为
//! Positive；其余情形该层不审计，返回 audit_mask_polarity_unsupported：IPNEG 或 Allegro 文件头写明的
//! Mode: Negative 未确认（引用上游诊断）、image polarity Negative、TF.FilePolarity,Positive（dark = 阻焊
//! 材料，求开窗需要板框多边形）。不复用铜层的拒绝规则 `measure::reject`：它会拒绝所有 Negative 阻焊层。
//!
//! 返回 Some 时该层不合成、不计费；诊断不带 affected_outputs，由 prepare 补上依赖该层的 audit 输出。
//! 几何是否可用也由 prepare 判定（audit_layer_geometry_blocked）。

use copperlens_model::diag::{AuditCode, DiagId, Diagnostic};
use copperlens_model::graphics::{FilePolarity, GerberDoc, ImagePolarity};
use copperlens_model::result::ResultValue;

use crate::measure::area::file_start;
use crate::measure::id_list;

/// 阻焊层 path 能否按开窗极性合成；不能时返回阻断该层的诊断（不含 affected_outputs）。
pub fn mask_gate(path: &str, doc: &GerberDoc, upstream: &[Diagnostic]) -> Option<Diagnostic> {
    let message = match &doc.image_polarity {
        ResultValue::Blocked(ids) => {
            let d = Diagnostic::new(
                AuditCode::MaskPolarityUnsupported,
                format!(
                    "soldermask layer {path} declares a negative image polarity (see {}); its openings cannot be derived until image_polarity is confirmed; the layer is not audited",
                    id_list(ids)
                ),
            );
            return Some(cite_upstream(d, path, ids, upstream));
        }
        ResultValue::Known(ImagePolarity::Negative) => format!(
            "soldermask layer {path} has a negative image polarity; only positive images are supported for solder mask openings; the layer is not audited"
        ),
        ResultValue::Known(ImagePolarity::Positive) => match doc.file_polarity {
            Some(FilePolarity::Positive) => format!(
                "soldermask layer {path} declares TF.FilePolarity,Positive (dark = solder mask material); deriving the openings needs the board outline polygon, which is not supported; the layer is not audited"
            ),
            Some(FilePolarity::Negative) | None => return None,
        },
    };
    Some(Diagnostic::new(AuditCode::MaskPolarityUnsupported, message).with_span(file_start(path)))
}

/// d 引用上游阻断 image_polarity 的诊断：spans / candidates / resolve_with 复制自 upstream 中 id 属于
/// ids 的第一条；找不到时 span 为文件起点。
pub(super) fn cite_upstream(
    mut d: Diagnostic,
    path: &str,
    ids: &[DiagId],
    upstream: &[Diagnostic],
) -> Diagnostic {
    match upstream.iter().find(|u| ids.contains(&u.id)) {
        Some(source) => {
            d.spans = source.spans.clone();
            d.candidates = source.candidates.clone();
            d.resolve_with = source.resolve_with.clone();
            d
        }
        None => d.with_span(file_start(path)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use copperlens_model::board::LayerContent;
    use copperlens_model::diag::{AuditCode, DiagCode, Diagnostic};
    use copperlens_model::source::FileOverride;

    use super::mask_gate;
    use crate::measure::area::file_start;

    /// 单个阻焊层文件（header 为额外的 %TF.FilePolarity / %IP 行）经 load_board 后的闸门结果与上游诊断。
    fn gate(header: &str, overrides: &[FileOverride]) -> (Option<Diagnostic>, Vec<Diagnostic>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("mask.gbr");
        let text = format!(
            "%TF.FileFunction,Soldermask,Top*%\n{header}%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.6*%\nD10*\nX1000000Y1000000D03*\nM02*\n"
        );
        fs::write(&path, text).expect("write test file");
        let loaded = crate::load::load_board(&[path], overrides).expect("loads");
        let layer = &loaded.board.layers[0];
        let LayerContent::Gerber(doc) = &layer.content else {
            panic!("not a Gerber layer: {layer:?}");
        };
        (
            mask_gate(&layer.path, doc, &loaded.diagnostics),
            loaded.diagnostics.clone(),
        )
    }

    fn unsupported() -> DiagCode {
        DiagCode::from(AuditCode::MaskPolarityUnsupported)
    }

    #[test]
    fn ipneg_cites_upstream() {
        let (d, upstream) = gate("%IPNEG*%\n", &[]);
        let d = d.expect("blocked");
        assert_eq!(d.code, unsupported());
        let source = upstream
            .iter()
            .find(|u| u.code.as_str() == "gerber_image_polarity_negative")
            .expect("upstream IPNEG diagnostic");
        assert!(d.message.contains(&format!("see {}", source.id.0)), "{d:?}");
        assert!(d
            .message
            .starts_with("soldermask layer mask.gbr declares a negative image polarity"));
        assert_eq!(d.spans, source.spans);
        assert_eq!(d.candidates, source.candidates);
        assert_eq!(d.resolve_with, source.resolve_with);
        assert!(d.affected_outputs.is_empty());
    }

    #[test]
    fn negative_image_is_unsupported() {
        let ov = FileOverride {
            file: "mask.gbr".to_owned(),
            arg: "image_polarity".to_owned(),
            value: "negative".to_owned(),
        };
        let (d, _) = gate("%IPNEG*%\n", &[ov]);
        let d = d.expect("blocked");
        assert_eq!(d.code, unsupported());
        assert_eq!(
            d.message,
            "soldermask layer mask.gbr has a negative image polarity; only positive images are supported for solder mask openings; the layer is not audited"
        );
        assert_eq!(d.spans, vec![file_start("mask.gbr")]);
        assert!(d.affected_outputs.is_empty());
    }

    #[test]
    fn positive_file_polarity_is_unsupported() {
        let (d, _) = gate("%TF.FilePolarity,Positive*%\n", &[]);
        let d = d.expect("blocked");
        assert_eq!(d.code, unsupported());
        assert_eq!(
            d.message,
            "soldermask layer mask.gbr declares TF.FilePolarity,Positive (dark = solder mask material); deriving the openings needs the board outline polygon, which is not supported; the layer is not audited"
        );
        assert_eq!(d.spans, vec![file_start("mask.gbr")]);
        assert!(d.affected_outputs.is_empty());
    }

    #[test]
    fn negative_file_polarity_passes() {
        assert_eq!(gate("%TF.FilePolarity,Negative*%\n", &[]).0, None);
    }

    #[test]
    fn undeclared_file_polarity_passes() {
        assert_eq!(gate("", &[]).0, None);
    }
}
