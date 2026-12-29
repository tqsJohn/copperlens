//! DesignSpark PCB 的板框与钻孔数据文件：没有 FileFunction，只能凭生成器注释与文件名辨认。
//!
//! 板框文件名形如 `<项目> - <设计> - Board Outline.gbr`。名字不能保证文件里只有板框，所以只作为候选，由
//! 层识别用几何证明后采用。钻孔数据形如 `<设计> - Gerber Drill Data - [Through Hole].gbr`，每个 flash 是一个孔；
//! `Drill Ident Drawing` 是钻孔图，不算。

use copperlens_model::graphics::{GerberHeader, SrcPos};
use copperlens_model::layer::LayerRole;

use crate::{HeaderMatch, NamingMatch, Strength, Vendor};

const RULE: &str = "Board Outline";
const DRILL_RULE: &str = "Gerber Drill Data";

/// 第一条文件头注释是 DesignSpark PCB 的生成器行，且文件名最后一个 " - " 之后的部分（没有时为整个
/// stem）是 Board Outline（ASCII 大小写不敏感）时命中，位置为生成器行。name 为文件的 basename。
pub(crate) fn board_outline(name: &str, header: &GerberHeader) -> Option<(NamingMatch, SrcPos)> {
    let pos = generator(header)?;
    let layer = stem(name).rsplit(" - ").next()?;
    if !layer.eq_ignore_ascii_case(RULE) {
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
    Some((found, pos))
}

/// 钻孔数据：生成器行同上，文件名倒数第二个 " - " 分段是 Gerber Drill Data（最后一段是层对）。
pub(crate) fn classify(name: &str, header: &GerberHeader) -> Option<HeaderMatch> {
    let pos = generator(header)?;
    let layer = stem(name).rsplit(" - ").nth(1)?;
    let found = NamingMatch {
        vendor: Vendor::DesignSpark,
        rule: DRILL_RULE,
        role: LayerRole::Drill,
        copper_index: None,
        plating: None,
        strength: Strength::Weak,
    };
    layer
        .eq_ignore_ascii_case(DRILL_RULE)
        .then_some(HeaderMatch::Found { found, pos })
}

/// 第一条文件头注释是 DesignSpark PCB 的生成器行时，它的位置。
fn generator(header: &GerberHeader) -> Option<SrcPos> {
    let first = header.comments.first()?;
    first
        .text
        .starts_with("DesignSpark PCB")
        .then_some(first.pos)
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
