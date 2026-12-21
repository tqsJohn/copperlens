//! Eagle CAM 文件名规则：旧式扩展名（最后一个 "." 之后），以及 Eagle 9 的文件名（stem 最后一个
//! "." 分段整段匹配，扩展名限定 gbr / ger / xln）。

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

/// Eagle 9 Gerber 文件名（扩展名 gbr / ger）：默认 CAM 名与第三方 CAM 的点分名。
const EAGLE9_GERBER: &[Rule] = &[
    Rule::exact("copper_top", LayerRole::CopperTop).index(1),
    Rule::exact("copper_bottom", LayerRole::CopperBottom),
    Rule::exact("soldermask_top", LayerRole::SoldermaskTop),
    Rule::exact("soldermask_bottom", LayerRole::SoldermaskBottom),
    Rule::exact("silkscreen_top", LayerRole::LegendTop),
    Rule::exact("silkscreen_bottom", LayerRole::LegendBottom),
    Rule::exact("solderpaste_top", LayerRole::PasteTop),
    Rule::exact("solderpaste_bottom", LayerRole::PasteBottom),
    Rule::exact("profile", LayerRole::Profile),
    Rule::exact("toplayer", LayerRole::CopperTop).index(1),
    Rule::exact("bottomlayer", LayerRole::CopperBottom),
    Rule::exact("topsoldermask", LayerRole::SoldermaskTop),
    Rule::exact("bottomsoldermask", LayerRole::SoldermaskBottom),
    Rule::exact("topsilkscreen", LayerRole::LegendTop),
    Rule::exact("bottomsilkscreen", LayerRole::LegendBottom),
    Rule::exact("tcream", LayerRole::PasteTop),
    Rule::exact("bcream", LayerRole::PasteBottom),
    Rule::exact("boardoutline", LayerRole::Profile),
];

/// Eagle 9 Excellon 文件名（扩展名 xln）。
const EAGLE9_DRILL: &[Rule] = &[Rule::exact("drills", LayerRole::Drill).weak()];

pub(crate) fn classify(name: &str) -> Option<NamingMatch> {
    let (stem, ext) = name.rsplit_once('.')?;
    lookup(EXTENSIONS, Vendor::Eagle, ext)
        .or_else(|| inner_layer(ext))
        .or_else(|| eagle9(stem, ext))
}

/// Eagle 9：stem 最后一个 "." 之后的分段（没有 "." 时为整个 stem）整段匹配名称表，
/// 扩展名决定查哪张表。
fn eagle9(stem: &str, ext: &str) -> Option<NamingMatch> {
    let seg = stem.rsplit_once('.').map_or(stem, |(_, seg)| seg);
    if ext.eq_ignore_ascii_case("gbr") || ext.eq_ignore_ascii_case("ger") {
        lookup(EAGLE9_GERBER, Vendor::Eagle, seg)
    } else if ext.eq_ignore_ascii_case("xln") {
        lookup(EAGLE9_DRILL, Vendor::Eagle, seg).or_else(|| layer_pair_drill(seg))
    } else {
        None
    }
}

/// drill_<a>_<b>（a、b 只含 ASCII 数字）：Eagle 9 按层对输出的钻孔文件。
fn layer_pair_drill(seg: &str) -> Option<NamingMatch> {
    if !seg.get(..6)?.eq_ignore_ascii_case("drill_") {
        return None;
    }
    let (a, b) = seg.get(6..)?.split_once('_')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(a) || !digits(b) {
        return None;
    }
    Some(NamingMatch {
        vendor: Vendor::Eagle,
        rule: "drill_<a>_<b>",
        role: LayerRole::Drill,
        copper_index: None,
        plating: None,
        strength: Strength::Weak,
    })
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
