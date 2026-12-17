//! CIS 配色（RGB）与固定 alpha。所有者：TASK-015
//!
//! 颜色取自组织 CIS：主色 SINBON Blue 用于板框，MAGIC 色用于铜层、阻焊与未识别层，文字色与辅助色
//! 用于丝印、钢网、钻孔与内层。alpha 固定：当前视角面的铜 220，另一面与内层的铜 96，阻焊 96，
//! 钢网 160，丝印 / 钻孔 / 板框 255，其他与未识别层 160。S1 不输出文字。

use copperlens_model::layer::{LayerRole, LayerSide};
use copperlens_spec::request::Side;

/// 一个 RGB 颜色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rgb(pub u8, pub u8, pub u8);

const COPPER_TOP: Rgb = Rgb(241, 145, 86);
const COPPER_BOTTOM: Rgb = Rgb(0, 137, 206);
const COPPER_INNER: Rgb = Rgb(124, 162, 201);
const SOLDERMASK: Rgb = Rgb(125, 185, 86);
const LEGEND: Rgb = Rgb(51, 51, 51);
const PASTE: Rgb = Rgb(178, 178, 178);
const PROFILE: Rgb = Rgb(0, 85, 140);
const DRILL: Rgb = Rgb(128, 128, 128);
const OTHER: Rgb = Rgb(231, 69, 135);

const VIEWED_COPPER_ALPHA: u8 = 220;
const FAR_COPPER_ALPHA: u8 = 96;
const SOLDERMASK_ALPHA: u8 = 96;
const PASTE_ALPHA: u8 = 160;
const LINE_ALPHA: u8 = 255;
const OTHER_ALPHA: u8 = 160;

/// 一层的颜色与固定 alpha。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Style {
    pub rgb: Rgb,
    pub alpha: u8,
}

impl Style {
    pub(crate) fn rgb_array(&self) -> [u8; 3] {
        [self.rgb.0, self.rgb.1, self.rgb.2]
    }
}

/// 角色（未知时为 None）在 side 视角下的样式。
pub(crate) fn layer_style(role: Option<LayerRole>, side: Side) -> Style {
    let viewed = match side {
        Side::Top => LayerSide::Top,
        Side::Bottom => LayerSide::Bottom,
    };
    let copper_alpha = |role: LayerRole| {
        if role.side() == Some(viewed) {
            VIEWED_COPPER_ALPHA
        } else {
            FAR_COPPER_ALPHA
        }
    };
    let (rgb, alpha) = match role {
        Some(r @ LayerRole::CopperTop) => (COPPER_TOP, copper_alpha(r)),
        Some(r @ LayerRole::CopperBottom) => (COPPER_BOTTOM, copper_alpha(r)),
        Some(LayerRole::CopperInner) => (COPPER_INNER, FAR_COPPER_ALPHA),
        Some(LayerRole::SoldermaskTop | LayerRole::SoldermaskBottom) => {
            (SOLDERMASK, SOLDERMASK_ALPHA)
        }
        Some(LayerRole::LegendTop | LayerRole::LegendBottom) => (LEGEND, LINE_ALPHA),
        Some(LayerRole::PasteTop | LayerRole::PasteBottom) => (PASTE, PASTE_ALPHA),
        Some(LayerRole::Profile) => (PROFILE, LINE_ALPHA),
        Some(LayerRole::Drill) => (DRILL, LINE_ALPHA),
        Some(LayerRole::Other | LayerRole::Unknown) | None => (OTHER, OTHER_ALPHA),
    };
    Style { rgb, alpha }
}
