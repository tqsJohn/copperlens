//! X2 属性：TF / TA / TO / TD、AD / AB 时快照、字段解码与 FilePolarity。所有者：TASK-010
//!
//! - 属性命令 `T<F|A|O|D><名称>[,<字段>...]`，名称按 GS §3.4.5（可带前导 `.`），字段按逗号切分后
//!   逐个解码（GS §3.4.3 / §3.4.4）：`\uXXXX`（4 位十六进制）与 `\UXXXXXXXX`（8 位）为 Unicode
//!   转义，`\` 只能用于转义；非法转义或字段不是 UTF-8 时保留原文（非 UTF-8 字节按替换字符保存）
//!   并报 gerber_attribute_invalid；
//! - 维护当前 TA 与 TO 字典：AD / AB 创建 aperture 时 intern TA 字典，flash / draw 取 TO 字典，
//!   region 取 TA ∪ TO（GS §5.3.1）；不带名称的 TD 清空 TA 与 TO，不影响 TF；带名称的 TD 只删除
//!   该属性；
//! - 字段解码失败（保留原文）的 TA / TO 属性名随字典记录，驻留属性集时标为
//!   `Attribute::undecodable`（UD-09：该属性比较结果为 uncertain）。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_model::attrs::{AttrSetId, AttrTable};
use copperlens_model::graphics::FilePolarity;

/// 属性命令的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttrKind {
    File,
    Aperture,
    Object,
    Delete,
}

/// 一条解析后的属性命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttrCmd {
    pub kind: AttrKind,
    /// 属性名（保留前导 `.`）；不带名称的 TD 为空串。
    pub name: String,
    /// 解码后的字段；解码失败的字段保留原文。
    pub fields: Vec<String>,
    /// 字段不合法的原因（报 gerber_attribute_invalid，命令照常生效）。
    pub invalid: Option<String>,
}

/// 文本以 TF / TA / TO / TD 开头时解析为属性命令；名称不合法时返回原因（命令被忽略）。
/// 不是属性命令时返回 None。
pub(crate) fn parse(text: &[u8]) -> Option<Result<AttrCmd, String>> {
    let kind = match text.get(..2)? {
        b"TF" => AttrKind::File,
        b"TA" => AttrKind::Aperture,
        b"TO" => AttrKind::Object,
        b"TD" => AttrKind::Delete,
        _ => return None,
    };
    let body = &text[2..];
    let (name, value) = match body.iter().position(|&b| b == b',') {
        Some(comma) => (&body[..comma], Some(&body[comma + 1..])),
        None => (body, None),
    };
    Some(build(kind, name, value))
}

fn build(kind: AttrKind, name: &[u8], value: Option<&[u8]>) -> Result<AttrCmd, String> {
    let name_ok = valid_name(name);
    let name = String::from_utf8_lossy(name).into_owned();
    match (kind, name_ok, value) {
        (AttrKind::Delete, _, Some(_)) => {
            return Err(format!("TD{name} takes no value"));
        }
        (AttrKind::Delete, _, None) if name.is_empty() => {}
        (_, false, _) => return Err(format!("attribute name {name:?} is not a valid name")),
        _ => {}
    }
    let mut invalid = None;
    let fields = value
        .map(|value| {
            value
                .split(|&b| b == b',')
                .map(|raw| {
                    decode_field(raw).unwrap_or_else(|reason| {
                        invalid.get_or_insert(reason);
                        String::from_utf8_lossy(raw).into_owned()
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(AttrCmd {
        kind,
        name,
        fields,
        invalid,
    })
}

/// 名称：可选的前导 `.`，之后 `[_a-zA-Z$][_a-zA-Z0-9]*`（GS §3.4.5）。
pub(crate) fn valid_name(name: &[u8]) -> bool {
    let body = name.strip_prefix(b".").unwrap_or(name);
    match body.split_first() {
        Some((&first, rest)) => {
            (first == b'_' || first == b'$' || first.is_ascii_alphabetic())
                && rest.iter().all(|&b| b == b'_' || b.is_ascii_alphanumeric())
        }
        None => false,
    }
}

/// 字段解码：必须是 UTF-8；`\uXXXX` / `\UXXXXXXXX` 解为对应字符，其他 `\` 用法不合法。
fn decode_field(raw: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(raw).map_err(|_| "field is not valid UTF-8".to_owned())?;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(k) = rest.find('\\') {
        out.push_str(&rest[..k]);
        let width = match rest.as_bytes().get(k + 1) {
            Some(b'u') => 4,
            Some(b'U') => 8,
            _ => return Err("backslash must start a \\u or \\U escape".to_owned()),
        };
        let invalid = || format!("invalid escape {:?}", &rest[k..]);
        let hex = rest.get(k + 2..k + 2 + width).ok_or_else(invalid)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let c = u32::from_str_radix(hex, 16)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(invalid)?;
        out.push(c);
        rest = &rest[k + 2 + width..];
    }
    out.push_str(rest);
    Ok(out)
}

/// `.FilePolarity` 的值；其他属性或取值返回 None。唯一字段末尾的空格不计（DesignSpark 在结尾的 `*`
/// 之前加空格）。
pub(crate) fn file_polarity(cmd: &AttrCmd) -> Option<FilePolarity> {
    if cmd.kind != AttrKind::File || cmd.name != ".FilePolarity" {
        return None;
    }
    let value = match cmd.fields.as_slice() {
        [] => return None,
        [only] => only.trim_end_matches(' '),
        [first, ..] => first,
    };
    match value {
        "Positive" => Some(FilePolarity::Positive),
        "Negative" => Some(FilePolarity::Negative),
        _ => None,
    }
}

/// 当前的 aperture 属性（TA）与对象属性（TO）字典，以及其中字段解码失败的属性名。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AttrState {
    aperture: BTreeMap<String, Vec<String>>,
    object: BTreeMap<String, Vec<String>>,
    aperture_undecodable: BTreeSet<String>,
    object_undecodable: BTreeSet<String>,
}

/// 按命令是否解码失败插入或移除标记。
fn mark(set: &mut BTreeSet<String>, cmd: &AttrCmd) {
    if cmd.invalid.is_some() {
        set.insert(cmd.name.clone());
    } else {
        set.remove(&cmd.name);
    }
}

impl AttrState {
    /// 执行 TA / TO / TD（TF 不进入字典）。
    pub(crate) fn apply(&mut self, cmd: &AttrCmd) {
        match cmd.kind {
            AttrKind::File => {}
            AttrKind::Aperture => {
                self.aperture.insert(cmd.name.clone(), cmd.fields.clone());
                mark(&mut self.aperture_undecodable, cmd);
            }
            AttrKind::Object => {
                self.object.insert(cmd.name.clone(), cmd.fields.clone());
                mark(&mut self.object_undecodable, cmd);
            }
            AttrKind::Delete if cmd.name.is_empty() => {
                self.aperture.clear();
                self.object.clear();
                self.aperture_undecodable.clear();
                self.object_undecodable.clear();
            }
            AttrKind::Delete => {
                self.aperture.remove(&cmd.name);
                self.object.remove(&cmd.name);
                self.aperture_undecodable.remove(&cmd.name);
                self.object_undecodable.remove(&cmd.name);
            }
        }
    }

    /// 执行 cmd 后同一属性名是否同时在 TA 与 TO 字典中（GS §5.1 要求属性名跨域唯一）：
    /// TA 命令的名称已在 TO 字典中，或 TO 命令的名称已在 TA 字典中。
    pub(crate) fn domain_conflict(&self, cmd: &AttrCmd) -> bool {
        match cmd.kind {
            AttrKind::Aperture => self.object.contains_key(&cmd.name),
            AttrKind::Object => self.aperture.contains_key(&cmd.name),
            AttrKind::File | AttrKind::Delete => false,
        }
    }

    /// AD / AB 创建 aperture 时的属性集（TA 字典）。
    pub(crate) fn aperture_set(&self, table: &mut AttrTable) -> AttrSetId {
        table.intern_marked(&self.aperture, &self.aperture_undecodable)
    }

    /// flash / draw 的属性集（TO 字典）。
    pub(crate) fn object_set(&self, table: &mut AttrTable) -> AttrSetId {
        table.intern_marked(&self.object, &self.object_undecodable)
    }

    /// region 的属性集（TA ∪ TO，同名时取 TO；解码失败标记随胜出的值）。
    pub(crate) fn region_set(&self, table: &mut AttrTable) -> AttrSetId {
        let mut both = self.aperture.clone();
        both.extend(self.object.iter().map(|(k, v)| (k.clone(), v.clone())));
        let undecodable = self
            .aperture_undecodable
            .iter()
            .filter(|name| !self.object.contains_key(*name))
            .chain(&self.object_undecodable)
            .cloned()
            .collect();
        table.intern_marked(&both, &undecodable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(text: &[u8]) -> AttrCmd {
        parse(text)
            .expect("attribute command")
            .expect("valid attribute")
    }

    #[test]
    fn fields_are_split_and_unescaped() {
        let tf = cmd(b"TF.FileFunction,Copper,L1,Top");
        assert_eq!(
            (tf.kind, tf.name.as_str()),
            (AttrKind::File, ".FileFunction")
        );
        assert_eq!(tf.fields, ["Copper", "L1", "Top"]);
        let escaped = cmd(b"TF.ProjectId,\\u0041bc,x\\u002Cy,\\U0001F600");
        assert_eq!(escaped.fields, ["Abc", "x,y", "\u{1F600}"]);
        assert_eq!(escaped.invalid, None);
        let td = cmd(b"TD");
        assert_eq!((td.kind, td.name.as_str()), (AttrKind::Delete, ""));
        assert_eq!(parse(b"LPD"), None);
    }

    #[test]
    fn invalid_escapes_keep_the_raw_text() {
        for (raw, field) in [
            (&b"TF.ProjectId,\\u00G1"[..], "\\u00G1"),
            (b"TF.ProjectId,C:\\temp", "C:\\temp"),
            (b"TF.ProjectId,\\uD800", "\\uD800"),
            (b"TF.ProjectId,\\u00", "\\u00"),
        ] {
            let c = cmd(raw);
            assert_eq!(c.fields, [field]);
            assert!(c.invalid.is_some());
        }
        let latin1 = cmd(b"TF.ProjectId,caf\xE9");
        assert!(latin1.invalid.is_some());
        assert_eq!(latin1.fields, ["caf\u{FFFD}"]);
        assert!(matches!(parse(b"TA9bad,x"), Some(Err(_))));
        assert!(matches!(parse(b"TF,x"), Some(Err(_))));
    }

    #[test]
    fn dictionaries_snapshot_and_delete() {
        let mut table = AttrTable::new();
        let mut state = AttrState::default();
        state.apply(&cmd(b"TA.AperFunction,SMDPad,CuDef"));
        let first = state.aperture_set(&mut table);
        state.apply(&cmd(b"TA.AperFunction,ViaPad"));
        state.apply(&cmd(b"TO.N,GND"));
        let second = state.aperture_set(&mut table);
        assert_ne!(first, second);
        assert_eq!(table.get(first)[0].fields, ["SMDPad", "CuDef"]);
        let region = state.region_set(&mut table);
        assert_eq!(table.get(region).len(), 2);
        state.apply(&cmd(b"TD.N"));
        assert_eq!(state.object_set(&mut table), AttrSetId::EMPTY);
        state.apply(&cmd(b"TD"));
        assert_eq!(state.aperture_set(&mut table), AttrSetId::EMPTY);
    }

    #[test]
    fn undecodable_marks_follow_the_dictionaries() {
        let mut table = AttrTable::new();
        let mut state = AttrState::default();
        state.apply(&cmd(b"TO.N,G\\qND"));
        let bad = state.object_set(&mut table);
        assert_eq!(table.get(bad)[0].fields, ["G\\qND"]);
        assert!(table.get(bad)[0].undecodable);
        // 合法转义解码出相同文本：字段相同、标记不同，是不同的属性集
        state.apply(&cmd(b"TO.N,G\\u005CqND"));
        let escaped = state.object_set(&mut table);
        assert_ne!(escaped, bad);
        assert_eq!(table.get(escaped)[0].fields, ["G\\qND"]);
        assert!(!table.get(escaped)[0].undecodable);
        // TD.N 清除标记；同名合法值不带标记
        state.apply(&cmd(b"TO.N,G\\qND"));
        state.apply(&cmd(b"TD.N"));
        assert_eq!(state.object_set(&mut table), AttrSetId::EMPTY);
        state.apply(&cmd(b"TO.N,GND"));
        let good = state.object_set(&mut table);
        assert!(!table.get(good)[0].undecodable);
        // region：TA 解码失败、TO 同名合法 → 标记随 TO
        state.apply(&cmd(b"TA.N,\\x"));
        let region = state.region_set(&mut table);
        assert_eq!(table.get(region), table.get(good));
        state.apply(&cmd(b"TD.N"));
        state.apply(&cmd(b"TA.N,\\x"));
        let region = state.region_set(&mut table);
        assert!(table.get(region)[0].undecodable);
        // TA 快照同样带标记；TD 清空
        let aperture = state.aperture_set(&mut table);
        assert!(table.get(aperture)[0].undecodable);
        state.apply(&cmd(b"TD"));
        assert_eq!(state.region_set(&mut table), AttrSetId::EMPTY);
    }

    #[test]
    fn domain_conflict_needs_the_same_name_in_both_dictionaries() {
        let mut state = AttrState::default();
        state.apply(&cmd(b"TA.X,a"));
        assert!(state.domain_conflict(&cmd(b"TO.X,b")));
        assert!(!state.domain_conflict(&cmd(b"TO.Y,b")));
        assert!(!state.domain_conflict(&cmd(b"TA.X,c")));
        assert!(!state.domain_conflict(&cmd(b"TF.X,c")));

        // TD.X 删除后不再冲突
        let mut state = AttrState::default();
        state.apply(&cmd(b"TO.X,a"));
        assert!(state.domain_conflict(&cmd(b"TA.X,b")));
        state.apply(&cmd(b"TD.X"));
        assert!(!state.domain_conflict(&cmd(b"TA.X,b")));

        // 判定不改变字典：region 仍取 TO
        let mut table = AttrTable::new();
        let mut state = AttrState::default();
        state.apply(&cmd(b"TA.X,ta"));
        state.apply(&cmd(b"TO.X,to"));
        let region = state.region_set(&mut table);
        assert_eq!(table.get(region)[0].fields, ["to"]);
    }

    #[test]
    fn file_polarity_values() {
        assert_eq!(
            file_polarity(&cmd(b"TF.FilePolarity,Negative")),
            Some(FilePolarity::Negative)
        );
        assert_eq!(file_polarity(&cmd(b"TF.FilePolarity,Other")), None);
        assert_eq!(file_polarity(&cmd(b"TA.FilePolarity,Positive")), None);
    }
}
