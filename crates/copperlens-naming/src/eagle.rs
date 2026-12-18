//! Eagle CAM 文件名规则：扩展名（最后一个 "." 之后）。

use copperlens_model::layer::LayerRole;

use crate::{lookup, numbered, NamingMatch, Rule, Strength, Vendor};

/// 固定扩展名。
const EXTENSIONS: &[Rule] = &[
    Rule::exact("cmp", LayerRole::CopperTop).index(1),
    Rule::exact("sol", LayerRole::CopperBottom),
    Rule::exact("stc", LayerRole::SoldermaskTop),
    Rule::exact("sts", LayerRole::SoldermaskBottom),
    Rule::exact("plc", LayerRole::LegendTop),
    Rule::exact("pls", LayerRole::LegendBottom),
    Rule::exact("crc", LayerRole::PasteTop),
    Rule::exact("crs", LayerRole::PasteBottom),
    Rule::exact("dim", LayerRole::Profile),
    Rule::exact("drd", LayerRole::Drill),
];

pub(crate) fn classify(name: &str) -> Option<NamingMatch> {
    let (_, ext) = name.rsplit_once('.')?;
    lookup(EXTENSIONS, Vendor::Eagle, ext).or_else(|| inner_layer(ext))
}

/// ly<n>（n = 2..=15）：内层铜，X2 序号即 n。
fn inner_layer(ext: &str) -> Option<NamingMatch> {
    numbered(ext, "ly", "")
        .filter(|n| (2..=15).contains(n))
        .map(|n| NamingMatch {
            vendor: Vendor::Eagle,
            rule: "ly<n>",
            role: LayerRole::CopperInner,
            copper_index: Some(n),
            plating: None,
            strength: Strength::Exact,
        })
}
