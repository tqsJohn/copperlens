//! DesignSpark PCB 的板框文件：没有 FileFunction，只能凭生成器注释与文件名辨认。
//!
//! 文件名形如 `<项目> - <设计> - Board Outline.gbr`。名字不能保证文件里只有板框，所以只作为候选，由
//! 层识别用几何证明后采用。

use copperlens_model::graphics::{GerberHeader, SrcPos};
use copperlens_model::layer::LayerRole;

use crate::{NamingMatch, Strength, Vendor};

const RULE: &str = "Board Outline";

/// 第一条文件头注释是 DesignSpark PCB 的生成器行，且文件名最后一个 " - " 之后的部分（没有时为整个
/// stem）是 Board Outline（ASCII 大小写不敏感）时命中，位置为生成器行。name 为文件的 basename。
pub(crate) fn board_outline(name: &str, header: &GerberHeader) -> Option<(NamingMatch, SrcPos)> {
    let generator = header.comments.first()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let layer = stem.rsplit_once(" - ").map_or(stem, |(_, layer)| layer);
    if !generator.text.starts_with("DesignSpark PCB") || !layer.eq_ignore_ascii_case(RULE) {
        return None;
    }
    let found = NamingMatch {
        vendor: Vendor::DesignSpark,
        rule: RULE,
        role: LayerRole::Profile,
        copper_index: None,
        plating: None,
        strength: Strength::Weak,
    };
    Some((found, generator.pos))
}
