//! Eagle CAM 文件名规则：旧式扩展名（最后一个 "." 之后），以及 Eagle 9 的文件名（stem 最后一个
//! "." 分段整段匹配，扩展名限定 gbr / ger / xln）。ly<n> 的 n 是 Eagle 的层号，需要整包才能换算成叠层序号
//! （[`inner_indices`]）。

use copperlens_model::layer::LayerRole;

use crate::{basename, lookup, numbered, NamingMatch, Rule, Strength, Vendor};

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

/// 由全部内层的扩展名 ly<n> 推出各层的 X2 序号，与 paths 一一对应；不是两端对称的编号时为 None。
///
/// n 是 Eagle 的层号：顶层为 1，底层固定为 16，内层从两端向中间使用（4 层板为 2、15，6 层板为 2、3、14、15）。
/// 对称是换算的必要条件，不能证明没有缺层：6 层板缺 3 与 14 时，剩下的 2、15 同样对称。调用方须另行确认没有可能
/// 遗漏的铜层。连续编号（2、3）时 n 本来就是序号，不需要换算。
pub fn inner_indices(paths: &[&str]) -> Option<Vec<u32>> {
    let numbers: Vec<u32> = paths
        .iter()
        .map(|path| inner_layer(basename(path).rsplit_once('.')?.1)?.copper_index)
        .collect::<Option<_>>()?;
    let mut sorted = numbers.clone();
    sorted.sort_unstable();
    // 两端各 half 层
    let half = u32::try_from(numbers.len() / 2).ok()?;
    let symmetric = (2..=15).filter(|&n: &u32| (n - 1).min(16 - n) <= half);
    if !sorted.iter().copied().eq(symmetric) {
        return None;
    }
    // 底层 16 是第 2·half + 2 层
    let index = |&n: &u32| if n <= half + 1 { n } else { n + 2 * half - 14 };
    Some(numbers.iter().map(index).collect())
}

/// ly<n>（n = 2..=15）：内层铜。n 是 Eagle 的层号，这里先当作序号给出；从底层一侧编号的内层（如 4 层板的 15）
/// 须按整包换算（[`inner_indices`]）。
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
