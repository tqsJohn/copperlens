//! Altium 文件名规则：Protel 扩展名（最后一个 "." 之后）。
//!
//! GKO 在一些用户的设置中是 keep-out 而不是板框，TXT / DRL 也可能不是钻孔，GP<n> 的平面层
//! 没有可靠的叠层序号，这些规则都是 Weak。钻孔文件名含 "-Plated" / "-NonPlated" 时附加镀铜状态。
//! Gerber X2 输出按层名命名，这里只认钻孔层 `<项目>_PTH_Drill.gbr` 与 `<项目>_NPTH_Drill.gbr`：经其他工具
//! 转存后会丢掉 X2 属性。

use copperlens_model::drill::Plating;
use copperlens_model::layer::LayerRole;

use crate::{lookup, numbered, NamingMatch, Rule, Strength, Vendor};

/// 固定扩展名。
const EXTENSIONS: &[Rule] = &[
    Rule::exact("GTL", LayerRole::CopperTop).index(1),
    Rule::exact("GBL", LayerRole::CopperBottom),
    Rule::exact("GTS", LayerRole::SoldermaskTop),
    Rule::exact("GBS", LayerRole::SoldermaskBottom),
    Rule::exact("GTO", LayerRole::LegendTop),
    Rule::exact("GBO", LayerRole::LegendBottom),
    Rule::exact("GTP", LayerRole::PasteTop),
    Rule::exact("GBP", LayerRole::PasteBottom),
    Rule::exact("GKO", LayerRole::Profile).weak(),
    Rule::exact("GPT", LayerRole::Other),
    Rule::exact("GPB", LayerRole::Other),
    Rule::exact("TXT", LayerRole::Drill).weak(),
    Rule::exact("DRL", LayerRole::Drill).weak(),
];

/// Gerber X2 输出的钻孔层名。
const X2_DRILLS: &[Rule] = &[
    Rule::exact("PTH_Drill", LayerRole::Drill).plating(Plating::Plated),
    Rule::exact("NPTH_Drill", LayerRole::Drill).plating(Plating::NonPlated),
];

/// 不是铜层，但没有识别规则的扩展名：EasyEDA 的装配（GTA / GBA）、机械（GME / GML）、文档（GDL）、钻孔图
/// （GDD）、自定义（GCL）与补强（GTSL / GBSL）层，Altium 不带编号的机械层（GM）与光圈宏库（APR_LIB）。
const NON_COPPER: [&str; 11] = [
    "GTA", "GBA", "GME", "GML", "GDL", "GDD", "GCL", "GTSL", "GBSL", "GM", "APR_LIB",
];

/// 映射到 Other 的带编号扩展名：机械层 GM<n>、钻孔图 GD<n>、钻孔引导 GG<n>（n ≥ 1）。
const NUMBERED_OTHER: [(&str, &str); 3] = [("GM", "GM<n>"), ("GD", "GD<n>"), ("GG", "GG<n>")];

pub(crate) fn classify(name: &str) -> Option<NamingMatch> {
    let (_, ext) = name.rsplit_once('.')?;
    let found = lookup(EXTENSIONS, Vendor::Altium, ext).or_else(|| numbered_extension(ext))?;
    Some(with_plating(found, name))
}

/// Gerber X2 输出的钻孔层：扩展名 gbr，主干是 [`X2_DRILLS`] 之一或以 "_" 加它结尾（ASCII 大小写不敏感）。
pub(crate) fn gerber_drill(name: &str) -> Option<NamingMatch> {
    let (stem, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("gbr") {
        return None;
    }
    let layer = match stem.rmatch_indices('_').nth(1) {
        Some((i, _)) => stem.get(i + 1..)?,
        None => stem,
    };
    lookup(X2_DRILLS, Vendor::Altium, layer)
}

/// 板框回退线索：扩展名 GM1（机械层 1，ASCII 大小写不敏感）。classify 仍把它当作 GM<n>
/// Other，只有层识别在全板没有 Profile 层时才使用。
pub(crate) fn outline_fallback(name: &str) -> Option<NamingMatch> {
    let (_, ext) = name.rsplit_once('.')?;
    ext.eq_ignore_ascii_case("GM1").then_some(NamingMatch {
        vendor: Vendor::Altium,
        rule: "GM1",
        role: LayerRole::Profile,
        copper_index: None,
        plating: None,
        strength: Strength::Weak,
    })
}

/// 机械层扩展名 GM<n>（n ≥ 1，ASCII 大小写不敏感）的编号；写成 GM01 的编号也是 1。
pub(crate) fn mechanical_layer(name: &str) -> Option<u32> {
    let (_, ext) = name.rsplit_once('.')?;
    numbered(ext, "GM", "").filter(|&n| n >= 1)
}

/// 扩展名在 [`NON_COPPER`] 中（ASCII 大小写不敏感）。
pub(crate) fn is_non_copper(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        NON_COPPER
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ext))
    })
}

/// 扩展名只含数字：Altium 把叠层中的介质层输出为 .1、.2……
pub(crate) fn is_dielectric(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_digit()))
}

/// 内层扩展名 G<n>（n = 1..=30，ASCII 大小写不敏感）的编号。
pub(crate) fn inner_layer(name: &str) -> Option<u32> {
    let (_, ext) = name.rsplit_once('.')?;
    inner_number(ext)
}

fn inner_number(ext: &str) -> Option<u32> {
    numbered(ext, "G", "").filter(|n| (1..=30).contains(n))
}

/// G<n>（n = 1..=30，X2 序号 n + 1）、GP<n>（平面层，无序号，Weak）与 [`NUMBERED_OTHER`]。文件头为 DipTrace 时
/// G<n> 不按此编号，见 [`crate::diptrace`]。
fn numbered_extension(ext: &str) -> Option<NamingMatch> {
    let matched = |rule, role, copper_index, strength| NamingMatch {
        vendor: Vendor::Altium,
        rule,
        role,
        copper_index,
        plating: None,
        strength,
    };
    if let Some(n) = inner_number(ext) {
        return Some(matched(
            "G<n>",
            LayerRole::CopperInner,
            Some(n + 1),
            Strength::Exact,
        ));
    }
    let positive = |prefix| numbered(ext, prefix, "").is_some_and(|n| n >= 1);
    if positive("GP") {
        return Some(matched(
            "GP<n>",
            LayerRole::CopperInner,
            None,
            Strength::Weak,
        ));
    }
    NUMBERED_OTHER
        .iter()
        .find(|&&(prefix, _)| positive(prefix))
        .map(|&(_, rule)| matched(rule, LayerRole::Other, None, Strength::Exact))
}

/// 钻孔规则：文件名含 "-NonPlated" → NonPlated，含 "-Plated" → Plated（ASCII 大小写不敏感）。
fn with_plating(found: NamingMatch, name: &str) -> NamingMatch {
    if found.role != LayerRole::Drill {
        return found;
    }
    let lower = name.to_ascii_lowercase();
    let plating = if lower.contains("-nonplated") {
        Some(Plating::NonPlated)
    } else if lower.contains("-plated") {
        Some(Plating::Plated)
    } else {
        None
    };
    NamingMatch { plating, ..found }
}
