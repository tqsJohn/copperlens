//! PADS 规则：文件头只写明生成器，没有层信息，角色取自文件名中明确的词，结果都是 Weak。
//!
//! 文件名去掉扩展名后按非字母数字切分，丢弃开头的编号分段（`01_top`），其余分段须恰为一侧（top /
//! bottom）加上可选的 soldermask / pastemask / silkscreen，顺序不限，可再拆分（`top_solder_mask`）。
//! 只有一侧时为铜层；同一侧有几个这样的文件由层识别按整包判断。

use copperlens_model::graphics::GerberHeader;
use copperlens_model::layer::LayerRole;

use crate::{HeaderMatch, NamingMatch, Strength, Vendor};

/// (侧, 其余分段连接后的内容, 规则名, 角色)。
const RULES: [(&str, &str, &str, LayerRole); 8] = [
    ("top", "", "top", LayerRole::CopperTop),
    ("bottom", "", "bottom", LayerRole::CopperBottom),
    (
        "top",
        "soldermask",
        "top_soldermask",
        LayerRole::SoldermaskTop,
    ),
    (
        "bottom",
        "soldermask",
        "bottom_soldermask",
        LayerRole::SoldermaskBottom,
    ),
    ("top", "pastemask", "top_pastemask", LayerRole::PasteTop),
    (
        "bottom",
        "pastemask",
        "bottom_pastemask",
        LayerRole::PasteBottom,
    ),
    ("top", "silkscreen", "top_silkscreen", LayerRole::LegendTop),
    (
        "bottom",
        "silkscreen",
        "bottom_silkscreen",
        LayerRole::LegendBottom,
    ),
];

const UNCLEAR_NAME: &str =
    "the header is from PADS, which does not state the layer, and the file name is not a known PADS layer name";

/// 没有 PADS 的生成器注释时为 None。name 为文件的 basename。
pub(crate) fn classify(name: &str, header: &GerberHeader) -> Option<HeaderMatch> {
    let generator = header
        .comments
        .iter()
        .find(|c| c.text.starts_with("PADS ") && c.text.contains("generated Gerber"))?;
    let pos = generator.pos;
    Some(match named_layer(name) {
        Some((rule, role)) => HeaderMatch::Found {
            found: NamingMatch {
                vendor: Vendor::Pads,
                rule,
                role,
                copper_index: (role == LayerRole::CopperTop).then_some(1),
                plating: None,
                strength: Strength::Weak,
            },
            pos,
        },
        None => HeaderMatch::Undecided {
            reason: UNCLEAR_NAME,
            pos,
        },
    })
}

fn named_layer(name: &str) -> Option<(&'static str, LayerRole)> {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let stem = stem.to_lowercase();
    let mut segments: Vec<&str> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if segments.len() > 1 && segments[0].bytes().all(|b| b.is_ascii_digit()) {
        segments.remove(0);
    }
    let (sides, content): (Vec<&str>, Vec<&str>) = segments
        .into_iter()
        .partition(|s| matches!(*s, "top" | "bottom"));
    let [side] = sides[..] else {
        return None;
    };
    let content = content.concat();
    RULES
        .iter()
        .find(|rule| rule.0 == side && rule.1 == content)
        .map(|rule| (rule.2, rule.3))
}
