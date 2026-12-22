//! 厂商文件名规则（TASK-009 独占）
//!
//! 按文件名推断层角色：KiCad（`<stem>-<层名>.<ext>`）、Altium（Protel 扩展名）与 Eagle
//! （CAM 扩展名与 Eagle 9 文件名）。只看 path 中最后一个 "/" 之后的 basename，扩展名与层名按
//! ASCII 大小写不敏感比较。文件名只是线索，层识别把结果当作最低优先级的来源，并标注
//! `"<vendor>:<rule>"`。另提供 [`outline_fallback`] 与 [`mechanical_layer`]，给出仅在全板缺少
//! 板框时才采用的线索。

use copperlens_model::drill::Plating;
use copperlens_model::layer::LayerRole;

mod altium;
mod eagle;
mod kicad;

/// 规则所属的 EDA 厂商。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Vendor {
    Kicad,
    Altium,
    Eagle,
}

impl Vendor {
    /// 小写名称，用于 `"<vendor>:<rule>"`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Vendor::Kicad => "kicad",
            Vendor::Altium => "altium",
            Vendor::Eagle => "eagle",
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

/// 一条命中的文件名规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NamingMatch {
    pub vendor: Vendor,
    /// 规则名：固定名称为其规范写法（如 "F_Cu"、"GTL"、"cmp"），带编号的规则为模板
    /// （如 "In<n>_Cu"、"G<n>"、"ly<n>"）。
    pub rule: &'static str,
    pub role: LayerRole,
    pub copper_index: Option<u32>,
    pub plating: Option<Plating>,
    pub strength: Strength,
}

/// 按文件名推断层角色，结果按 KiCad、Altium、Eagle 的顺序排列（每个厂商至多一条）。
pub fn classify(path: &str) -> Vec<NamingMatch> {
    let name = basename(path);
    [
        kicad::classify(name),
        altium::classify(name),
        eagle::classify(name),
    ]
    .into_iter()
    .flatten()
    .collect()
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
