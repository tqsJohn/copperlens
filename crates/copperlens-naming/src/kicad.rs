//! KiCad 文件名规则：`<stem>-<层名>.<ext>`，层名取最后一个 "." 之前、最后一个 "-" 之后的部分
//! （KiCad 把层名中的 "." 写成 "_"，如 F.Cu → F_Cu）。

use copperlens_model::drill::Plating;
use copperlens_model::layer::LayerRole;

use crate::{lookup, numbered, NamingMatch, Rule, Strength, Vendor};

/// 固定层名。
const LAYERS: &[Rule] = &[
    Rule::exact("F_Cu", LayerRole::CopperTop).index(1),
    Rule::exact("B_Cu", LayerRole::CopperBottom),
    Rule::exact("F_Mask", LayerRole::SoldermaskTop),
    Rule::exact("B_Mask", LayerRole::SoldermaskBottom),
    Rule::exact("F_Paste", LayerRole::PasteTop),
    Rule::exact("B_Paste", LayerRole::PasteBottom),
    Rule::exact("F_Silkscreen", LayerRole::LegendTop),
    Rule::exact("F_SilkS", LayerRole::LegendTop),
    Rule::exact("B_Silkscreen", LayerRole::LegendBottom),
    Rule::exact("B_SilkS", LayerRole::LegendBottom),
    Rule::exact("Edge_Cuts", LayerRole::Profile),
    Rule::exact("PTH", LayerRole::Drill).plating(Plating::Plated),
    Rule::exact("NPTH", LayerRole::Drill).plating(Plating::NonPlated),
    Rule::exact("F_Fab", LayerRole::Other),
    Rule::exact("B_Fab", LayerRole::Other),
    Rule::exact("F_CrtYd", LayerRole::Other),
    Rule::exact("B_CrtYd", LayerRole::Other),
    Rule::exact("F_Adhes", LayerRole::Other),
    Rule::exact("B_Adhes", LayerRole::Other),
    Rule::exact("Dwgs_User", LayerRole::Other),
    Rule::exact("Cmts_User", LayerRole::Other),
    Rule::exact("Eco1_User", LayerRole::Other),
    Rule::exact("Eco2_User", LayerRole::Other),
    Rule::exact("Margin", LayerRole::Other),
];

/// 没有识别规则，但不是铜层：旧版 KiCad 的说明层、板框与钻孔图，KiCad 6 起改名的说明层。
const NON_COPPER: [&str; 15] = [
    "Drawings",
    "Comments",
    "Eco1",
    "Eco2",
    "PCB_Edges",
    "drl_map",
    "drl",
    "F_Adhesive",
    "B_Adhesive",
    "F_Courtyard",
    "B_Courtyard",
    "User_Drawings",
    "User_Comments",
    "User_Eco1",
    "User_Eco2",
];

/// 层名在 [`NON_COPPER`] 中，或是 [`LAYERS`] 中铜以外的层。旧版也把层名写成 `Dwgs.User`，比较前把 "."
/// 换成 "_"。
pub(crate) fn is_non_copper(name: &str) -> bool {
    let layer = name
        .rsplit_once('.')
        .and_then(|(stem, _)| stem.rsplit_once('-'));
    layer.is_some_and(|(_, layer)| {
        let layer = layer.replace('.', "_");
        NON_COPPER
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&layer))
            || lookup(LAYERS, Vendor::Kicad, &layer).is_some_and(|found| !found.role.is_copper())
    })
}

pub(crate) fn classify(name: &str) -> Option<NamingMatch> {
    let (stem, _ext) = name.rsplit_once('.')?;
    let (_, layer) = stem.rsplit_once('-')?;
    lookup(LAYERS, Vendor::Kicad, layer).or_else(|| numbered_layer(layer))
}

/// In<n>_Cu（n = 1..=30，X2 序号 n + 1）与 User_<n>（n ≥ 1）。
fn numbered_layer(layer: &str) -> Option<NamingMatch> {
    let matched = |rule, role, copper_index| NamingMatch {
        vendor: Vendor::Kicad,
        rule,
        role,
        copper_index,
        plating: None,
        strength: Strength::Exact,
    };
    if let Some(n) = numbered(layer, "In", "_Cu").filter(|n| (1..=30).contains(n)) {
        return Some(matched("In<n>_Cu", LayerRole::CopperInner, Some(n + 1)));
    }
    numbered(layer, "User_", "")
        .filter(|&n| n >= 1)
        .map(|_| matched("User_<n>", LayerRole::Other, None))
}
