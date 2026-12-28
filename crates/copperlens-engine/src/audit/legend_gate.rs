//! 丝印层极性闸门（[`super::prepare`] 在合成丝印层之前调用）。所有者：TASK-010
//!
//! 油墨 = compose(L) 仅当文件极性为 Positive 或未声明（dark = 油墨）且 image polarity 已知为
//! Positive；其余情形该层不审计，返回 audit_legend_polarity_unsupported：IPNEG 或 Allegro 文件头写明的
//! Mode: Negative 未确认（引用上游诊断）、image polarity Negative、TF.FilePolarity,Negative（dark = 无
//! 油墨）。不复用铜层的拒绝规则 `measure::reject`。
//!
//! 返回 Some 时该层不合成、不计费；诊断不带 affected_outputs，由 prepare 补上依赖该层的 audit 输出。
//! 几何是否可用也由 prepare 判定（audit_layer_geometry_blocked）。

use copperlens_model::diag::{AuditCode, Diagnostic};
use copperlens_model::graphics::{FilePolarity, GerberDoc, ImagePolarity};
use copperlens_model::result::ResultValue;

use super::mask_gate::cite_upstream;
use crate::measure::area::file_start;
use crate::measure::id_list;

/// 丝印层 path 能否按油墨极性合成；不能时返回阻断该层的诊断（不含 affected_outputs）。
pub fn legend_gate(path: &str, doc: &GerberDoc, upstream: &[Diagnostic]) -> Option<Diagnostic> {
    let message = match &doc.image_polarity {
        ResultValue::Blocked(ids) => {
            let d = Diagnostic::new(
                AuditCode::LegendPolarityUnsupported,
                format!(
                    "legend layer {path} declares a negative image polarity (see {}); its ink cannot be derived until image_polarity is confirmed; the layer is not audited",
                    id_list(ids)
                ),
            );
            return Some(cite_upstream(d, path, ids, upstream));
        }
        ResultValue::Known(ImagePolarity::Negative) => format!(
            "legend layer {path} has a negative image polarity; only positive images are supported for legend ink; the layer is not audited"
        ),
        ResultValue::Known(ImagePolarity::Positive) => match doc.file_polarity {
            Some(FilePolarity::Negative) => format!(
                "legend layer {path} declares TF.FilePolarity,Negative (dark = no ink); negative legend layers are not supported; the layer is not audited"
            ),
            Some(FilePolarity::Positive) | None => return None,
        },
    };
    Some(Diagnostic::new(AuditCode::LegendPolarityUnsupported, message).with_span(file_start(path)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use copperlens_model::board::LayerContent;
    use copperlens_model::diag::{AuditCode, DiagCode, Diagnostic};
    use copperlens_model::source::FileOverride;

    use super::legend_gate;
    use crate::measure::area::file_start;

    /// 单个丝印层文件（header 为额外的 %TF.FilePolarity / %IP 行）经 load_board 后的闸门结果与上游诊断。
    fn gate(header: &str, overrides: &[FileOverride]) -> (Option<Diagnostic>, Vec<Diagnostic>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("silk.gbr");
        let text = format!(
            "%TF.FileFunction,Legend,Top*%\n{header}%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.15*%\nD10*\nX0Y0D02*\nX1000000Y0D01*\nM02*\n"
        );
        fs::write(&path, text).expect("write test file");
        let loaded = crate::load::load_board(&[path], overrides).expect("loads");
        let layer = &loaded.board.layers[0];
        let LayerContent::Gerber(doc) = &layer.content else {
            panic!("not a Gerber layer: {layer:?}");
        };
        (
            legend_gate(&layer.path, doc, &loaded.diagnostics),
            loaded.diagnostics.clone(),
        )
    }

    fn unsupported() -> DiagCode {
        DiagCode::from(AuditCode::LegendPolarityUnsupported)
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
            .starts_with("legend layer silk.gbr declares a negative image polarity"));
        assert!(d.message.contains("its ink cannot be derived"), "{d:?}");
        assert_eq!(d.spans, source.spans);
        assert_eq!(d.candidates, source.candidates);
        assert_eq!(d.resolve_with, source.resolve_with);
        assert!(d.affected_outputs.is_empty());
    }

    #[test]
    fn negative_image_is_unsupported() {
        let ov = FileOverride {
            file: "silk.gbr".to_owned(),
            arg: "image_polarity".to_owned(),
            value: "negative".to_owned(),
        };
        let (d, _) = gate("%IPNEG*%\n", &[ov]);
        let d = d.expect("blocked");
        assert_eq!(d.code, unsupported());
        assert_eq!(
            d.message,
            "legend layer silk.gbr has a negative image polarity; only positive images are supported for legend ink; the layer is not audited"
        );
        assert_eq!(d.spans, vec![file_start("silk.gbr")]);
        assert!(d.affected_outputs.is_empty());
    }

    #[test]
    fn negative_file_polarity_is_unsupported() {
        let (d, _) = gate("%TF.FilePolarity,Negative*%\n", &[]);
        let d = d.expect("blocked");
        assert_eq!(d.code, unsupported());
        assert_eq!(
            d.message,
            "legend layer silk.gbr declares TF.FilePolarity,Negative (dark = no ink); negative legend layers are not supported; the layer is not audited"
        );
        assert_eq!(d.spans, vec![file_start("silk.gbr")]);
        assert!(d.affected_outputs.is_empty());
    }

    #[test]
    fn positive_file_polarity_passes() {
        assert_eq!(gate("%TF.FilePolarity,Positive*%\n", &[]).0, None);
    }

    #[test]
    fn undeclared_file_polarity_passes() {
        assert_eq!(gate("", &[]).0, None);
    }
}
