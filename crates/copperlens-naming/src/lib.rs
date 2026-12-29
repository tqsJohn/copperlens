//! 厂商文件名规则（TASK-009 独占）
//!
//! 按文件名推断层角色：KiCad（`<stem>-<层名>.<ext>`）、Altium（Protel 扩展名）与 Eagle
//! （CAM 扩展名与 Eagle 9 文件名）。只看 path 中最后一个 "/" 之后的 basename，扩展名与层名按
//! ASCII 大小写不敏感比较。文件名只是线索，层识别把结果当作最低优先级的来源，并标注
//! `"<vendor>:<rule>"`。另提供 [`outline_fallback`] 与 [`mechanical_layer`]，给出仅在全板缺少
//! 板框时才采用的线索。
//!
//! Allegro、PADS 与 DipTrace 的文件名没有约定，由 [`classify_header`] 先凭文件头注释确认生成器，再按各自的规则
//! 判断。每条规则只看一个文件，需要整包才能下的结论（内层序号、同侧唯一）由层识别给出。DesignSpark
//! 的板框文件（[`board_outline`]）与 [`outline_fallback`] 一样只是候选。[`names_non_copper`] 与
//! [`names_dielectric`] 只用于判断叠层是否可能不全。

use copperlens_model::drill::Plating;
use copperlens_model::graphics::{GerberHeader, SrcPos};
use copperlens_model::layer::LayerRole;

pub mod allegro;
mod altium;
mod designspark;
pub mod diptrace;
pub mod eagle;
mod kicad;
mod pads;

/// 规则所属的 EDA 厂商。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Vendor {
    Kicad,
    Altium,
    Eagle,
    Allegro,
    Pads,
    DesignSpark,
    DipTrace,
}

impl Vendor {
    /// 小写名称，用于 `"<vendor>:<rule>"`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Vendor::Kicad => "kicad",
            Vendor::Altium => "altium",
            Vendor::Eagle => "eagle",
            Vendor::Allegro => "allegro",
            Vendor::Pads => "pads",
            Vendor::DesignSpark => "designspark",
            Vendor::DipTrace => "diptrace",
        }
    }
}

/// 规则强度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Strength {
    /// 厂商默认命名下含义唯一。
    Exact,
    /// 同一名称在不同用户的设置中含义不同（如 Altium 的 GKO、TXT）。
    Weak,
}

/// 一条命中的规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NamingMatch {
    pub vendor: Vendor,
    /// 规则名：固定名称为其规范写法（如 "F_Cu"、"GTL"、"cmp"），带编号的规则为模板
    /// （如 "In<n>_Cu"、"G<n>"、"ly<n>"）。始终是固定文本，不含文件中的内容。
    pub rule: &'static str,
    pub role: LayerRole,
    pub copper_index: Option<u32>,
    pub plating: Option<Plating>,
    pub strength: Strength,
}

/// 文件头规则对一个文件的结论。
///
/// 只带固定文本与注释的位置：文件头可能含本机路径与自定的层名，原文不得进入输出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderMatch {
    /// 命中一条规则，pos 为决定它的注释。
    Found { found: NamingMatch, pos: SrcPos },
    /// 生成器已确认，但不能确定角色：reason 为英文的原因，pos 为相关的注释。
    Undecided { reason: &'static str, pos: SrcPos },
}

/// 按文件头注释（PADS、DipTrace 与 DesignSpark 另看文件名）推断层角色；没有命中任何生成器时为 None。
pub fn classify_header(path: &str, header: &GerberHeader) -> Option<HeaderMatch> {
    let name = basename(path);
    allegro::classify(header)
        .or_else(|| pads::classify(name, header))
        .or_else(|| diptrace::classify(name, header))
        .or_else(|| designspark::classify(name, header))
}

/// DesignSpark 的板框文件与其生成器注释的位置：文件没有声明层角色时可能是板框，由层识别用几何证明。
pub fn board_outline(path: &str, header: &GerberHeader) -> Option<(NamingMatch, SrcPos)> {
    designspark::board_outline(basename(path), header)
}

/// 按文件名推断层角色，结果按 KiCad、Altium、Eagle 的顺序排列（每个厂商至多一条）。
pub fn classify(path: &str) -> Vec<NamingMatch> {
    let name = basename(path);
    [
        kicad::classify(name),
        altium::classify(name),
        eagle::classify(name),
        allegro::classify_name(name),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Gerber 钻孔层的文件名（目前只有 Altium X2 输出）：[`classify`] 的 Drill 规则说的是 Excellon，不包括它。
pub fn gerber_drill(path: &str) -> Option<NamingMatch> {
    altium::gerber_drill(basename(path))
}

/// 板框回退线索（目前只有 Altium GM1）：classify 不返回它，只有层识别在全板没有 Profile
/// 层时才使用。
pub fn outline_fallback(path: &str) -> Option<NamingMatch> {
    altium::outline_fallback(basename(path))
}

/// Altium 机械层文件（扩展名 GM<n>，n ≥ 1）的编号 n：层识别据此找出可能是板框的机械层。
pub fn mechanical_layer(path: &str) -> Option<u32> {
    altium::mechanical_layer(basename(path))
}

/// 从文件名看不是铜层：Exact 规则都给出其他角色，或扩展名、KiCad 的层名是没有识别规则的说明层。只用于
/// 判断叠层是否可能不全，不给出角色。
pub fn names_non_copper(path: &str) -> bool {
    let name = basename(path);
    let found = classify(path);
    if found.is_empty() {
        return altium::is_non_copper(name) || kicad::is_non_copper(name);
    }
    found
        .iter()
        .all(|m| m.strength == Strength::Exact && !m.role.is_copper())
}

/// 文件名可能是 Altium 的介质层（扩展名只含数字）。只看文件名不能确定：有图元时可能是铜层。
pub fn names_dielectric(path: &str) -> bool {
    altium::is_dielectric(basename(path))
}

/// path 中最后一个 "/" 之后的部分。
fn basename(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// 规则表的一行：规范名称（按 ASCII 大小写不敏感匹配）与命中后的结果。
struct Rule {
    name: &'static str,
    role: LayerRole,
    copper_index: Option<u32>,
    plating: Option<Plating>,
    strength: Strength,
}

impl Rule {
    const fn exact(name: &'static str, role: LayerRole) -> Rule {
        Rule {
            name,
            role,
            copper_index: None,
            plating: None,
            strength: Strength::Exact,
        }
    }

    const fn index(self, n: u32) -> Rule {
        Rule {
            copper_index: Some(n),
            ..self
        }
    }

    const fn plating(self, plating: Plating) -> Rule {
        Rule {
            plating: Some(plating),
            ..self
        }
    }

    const fn weak(self) -> Rule {
        Rule {
            strength: Strength::Weak,
            ..self
        }
    }

    fn to_match(&self, vendor: Vendor) -> NamingMatch {
        NamingMatch {
            vendor,
            rule: self.name,
            role: self.role,
            copper_index: self.copper_index,
            plating: self.plating,
            strength: self.strength,
        }
    }
}

/// 在规则表中按 ASCII 大小写不敏感查找 text。
fn lookup(rules: &[Rule], vendor: Vendor, text: &str) -> Option<NamingMatch> {
    rules
        .iter()
        .find(|rule| rule.name.eq_ignore_ascii_case(text))
        .map(|rule| rule.to_match(vendor))
}

/// text 形如 `<prefix><n><suffix>`（prefix / suffix 按 ASCII 大小写不敏感匹配，n 只含 ASCII
/// 数字）时返回 n。
fn numbered(text: &str, prefix: &str, suffix: &str) -> Option<u32> {
    let head = text.get(..prefix.len())?;
    let tail_start = text.len().checked_sub(suffix.len())?;
    let tail = text.get(tail_start..)?;
    let digits = text.get(prefix.len()..tail_start)?;
    if !head.eq_ignore_ascii_case(prefix)
        || !tail.eq_ignore_ascii_case(suffix)
        || digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits.parse().ok()
}
