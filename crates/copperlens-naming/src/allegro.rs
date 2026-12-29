//! Allegro 底片的文件头规则：按识别记录（FILE IDENTIFICATION RECORD）中各条 `Layer:` 行的
//! CLASS/SUBCLASS 判定角色。
//!
//! 内层的 SUBCLASS 由用户自定，无关内容（图框、制造说明等）也无法穷举，所以只对 ETCH 与标准的阻焊、
//! 钢网、丝印 SUBCLASS 下结论；板框只在底片没有其他内容时认定。记录不完整、不是正片，或内容互相
//! 矛盾时为 [`HeaderMatch::Undecided`]，此时由 [`allows_name`] 判断文件名给出的角色能否采用。CLASS /
//! SUBCLASS 按 ASCII 大小写不敏感比较，重复的行按一行计。
//!
//! 底片是否写明为负片由 [`negative_mode`] 给出，不要求记录完整；角色不能确定时，是否可能有铜由
//! [`states_copper`] 给出。

use copperlens_model::graphics::{GerberHeader, HeaderComment, SrcPos};
use copperlens_model::layer::LayerRole;

use crate::{lookup, HeaderMatch, NamingMatch, Rule, Strength, Vendor};

const BEGIN: &str = "begin FILE IDENTIFICATION RECORD";
const END: &str = "end FILE IDENTIFICATION RECORD";

/// 内容是导体或焊盘、过孔的 CLASS。
const CONDUCTOR_CLASSES: [&str; 5] = ["ETCH", "ANTI ETCH", "PIN", "VIA CLASS", "CONDUCTOR"];

/// 只含图纸与说明的 CLASS。
const DOCUMENT_CLASSES: [&str; 5] = [
    "BOARD GEOMETRY",
    "PACKAGE GEOMETRY",
    "DRAWING FORMAT",
    "MANUFACTURING",
    "REF DES",
];

/// 决定角色的标准 SUBCLASS，不看 CLASS。
const FUNCTION_SUBCLASSES: [(&str, LayerRole); 8] = [
    ("SOLDERMASK_TOP", LayerRole::SoldermaskTop),
    ("SOLDERMASK_BOTTOM", LayerRole::SoldermaskBottom),
    ("PASTEMASK_TOP", LayerRole::PasteTop),
    ("PASTEMASK_BOTTOM", LayerRole::PasteBottom),
    ("SILKSCREEN_TOP", LayerRole::LegendTop),
    ("SILKSCREEN_BOTTOM", LayerRole::LegendBottom),
    ("AUTOSILK_TOP", LayerRole::LegendTop),
    ("AUTOSILK_BOTTOM", LayerRole::LegendBottom),
];

const ASSEMBLY_SUBCLASSES: [&str; 2] = ["ASSEMBLY_TOP", "ASSEMBLY_BOTTOM"];

/// 板框与其他文档内容（如尺寸）画在一起的底片的规则名（见 [`mixed_outline`]）。
pub const MIXED_OUTLINE_RULE: &str = "OUTLINE+other";

/// 按 SUBCLASS 中的数字给出序号的内层铜（见 [`inner_indices`]）的规则名。
pub const NUMBERED_INNER_RULE: &str = "ETCH/<n>";

/// 紧邻其后的数字是层号的前缀（见 [`is_prefixed`]）。
const LAYER_PREFIXES: [&str; 6] = ["L", "LY", "LYR", "LAY", "LAYER", "ART"];

/// 路由文件的扩展名。只用于 Excellon 内容，扩展名由用户改过时不成立。
const ROUTE: &[Rule] = &[Rule::exact("ROU", LayerRole::Drill).weak()];

const NO_RECORD: &str =
    "the Allegro file header does not contain exactly one complete FILE IDENTIFICATION RECORD";
const TRUNCATED: &str = "the Allegro file header is longer than the limit for reading it";
const NOT_POSITIVE: &str =
    "the Allegro file header does not contain exactly one Mode line with the value Positive";
const NO_CONTENT: &str =
    "the Allegro file header has no Layer line, or one that cannot be read as CLASS/SUBCLASS";
const MIXED_COPPER: &str =
    "the Allegro film combines a copper layer with another copper, mask, paste, legend or assembly layer";
const MIXED_FUNCTIONS: &str =
    "the Allegro film combines several mask, paste, legend or assembly layers";
const NO_ETCH: &str = "the Allegro film contains pads or vias but no ETCH content";
const UNKNOWN_CONTENT: &str =
    "the content of the Allegro film does not determine a fabrication layer";

/// 一条 `Layer: CLASS/SUBCLASS`。
struct Content<'a> {
    class: &'a str,
    subclass: &'a str,
    pos: SrcPos,
}

impl Content<'_> {
    fn has_class(&self, classes: &[&str]) -> bool {
        contains(classes, self.class)
    }

    fn function(&self) -> Option<(&'static str, LayerRole)> {
        FUNCTION_SUBCLASSES
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(self.subclass))
    }

    fn is_conductor(&self) -> bool {
        self.has_class(&CONDUCTOR_CLASSES) && self.function().is_none()
    }

    fn is_assembly(&self) -> bool {
        contains(&ASSEMBLY_SUBCLASSES, self.subclass)
    }

    fn is_board_geometry(&self, subclasses: &[&str]) -> bool {
        self.has_class(&["BOARD GEOMETRY"]) && contains(subclasses, self.subclass)
    }
}

fn contains(names: &[&str], text: &str) -> bool {
    names.iter().any(|name| name.eq_ignore_ascii_case(text))
}

/// 文件名规则：路由文件 `.rou`。
pub(crate) fn classify_name(name: &str) -> Option<NamingMatch> {
    let (_, ext) = name.rsplit_once('.')?;
    lookup(ROUTE, Vendor::Allegro, ext)
}

/// 没有 Allegro 的 `File Origin` 时为 None。
pub(crate) fn classify(header: &GerberHeader) -> Option<HeaderMatch> {
    Some(match contents(header)? {
        Ok(contents) => decide(&contents),
        Err(undecided) => undecided,
    })
}

/// 文件头是 Allegro 的，但 [`crate::classify_header`] 不能确定角色时，文件名给出的角色 role 能否采用：
/// None 为不是 Allegro；Some(false) 为读出的内容与 role 矛盾，或铜与其他内容混在一起。没有 ETCH 而写明阻焊、
/// 钢网、丝印或装配的底片不是铜层，与铜的 role 矛盾。
///
/// 只看能读出的 `Layer` 行，记录不完整或不是正片时同样判断。
pub fn allows_name(header: &GerberHeader, role: LayerRole) -> Option<bool> {
    let contents = readable(header)?;
    if contents.is_empty() {
        return Some(true);
    }
    let agrees = match decide(&contents) {
        HeaderMatch::Found { found, .. } => {
            found.role == role || (found.role, role) == (LayerRole::Profile, LayerRole::Other)
        }
        HeaderMatch::Undecided { .. } => {
            let other_function = |c: &Content<'_>| c.function().is_some() || c.is_assembly();
            etch(&contents).is_none() && !(role.is_copper() && contents.iter().any(other_function))
        }
    };
    let drawing = matches!(role, LayerRole::Profile | LayerRole::Other);
    Some(agrees && !(drawing && mixed_outline(header)))
}

/// 底片含板框，还有尺寸线等其他内容，且没有判定为铜、阻焊、钢网或丝印：它的范围不是板框尺寸。
/// 角色不能确定的底片也算；只看能读出的 `Layer` 行，记录不完整或不是正片时同样判断。
pub fn mixed_outline(header: &GerberHeader) -> bool {
    readable(header).is_some_and(|contents| {
        matches!(outline_and_other(&contents), (Some(_), Some(_)))
            && !matches!(decide(&contents), HeaderMatch::Found { found, .. }
                if found.role != LayerRole::Other)
    })
}

/// 能读出的全部 `Layer` 行，不要求记录完整；没有 Allegro 的 `File Origin` 时为 None。
fn readable(header: &GerberHeader) -> Option<Vec<Content<'_>>> {
    origin(header)?;
    let lines = header.comments.iter().filter_map(|c| {
        let (_, value) = field(c).filter(|(key, _)| *key == "Layer")?;
        content(value, c.pos)
    });
    Some(lines.collect())
}

/// 底片是内层铜时的 SUBCLASS（自定的层名），只供 [`inner_indices`] 使用，不得输出。
pub fn inner_layer_name(header: &GerberHeader) -> Option<&str> {
    let contents = contents(header)?.ok()?;
    match decide(&contents) {
        HeaderMatch::Found { found, .. } if found.role == LayerRole::CopperInner => {
            etch(&contents).map(|c| c.subclass)
        }
        _ => None,
    }
}

/// 由全部内层的 SUBCLASS 推出各层的 X2 序号，与 names 一一对应。
///
/// 层号有两种写法（[`is_prefixed`]、[`is_two_digits`]），各自独立求顺序，不在一列中混用：
/// `VDD12_L10` 的 12 是电压，不影响前缀写法。前缀写法没有顺序时，只有每个名字都没有别的数字才采用两位
/// 写法：`PWR03_IN2` 的层号可能是 2。所有顺序（[`column_orders`]）都相同时采用；没有顺序，或有不同的
/// 顺序时为 None。
pub fn inner_indices(names: &[&str]) -> Option<Vec<u32>> {
    let prefixed = column_orders(names, is_prefixed);
    if prefixed.is_empty() && names.iter().any(|name| number_count(name) > 1) {
        return None;
    }
    let mut orders = prefixed
        .into_iter()
        .chain(column_orders(names, is_two_digits));
    let first = orders.next()?;
    orders.all(|order| order == first).then_some(first)
}

fn number_count(name: &str) -> usize {
    name.split(|c: char| !c.is_ascii_digit())
        .filter(|digits| !digits.is_empty())
        .count()
}

/// 一种写法给出的顺序：每个名字从左取层号，某一列上每个名字都有层号，且数值恰为 2..=k+1 的一个
/// 排列（k 为内层数）时，该列给出一种顺序。
fn column_orders(names: &[&str], notation: Notation) -> Vec<Vec<u32>> {
    let numbers: Vec<Vec<Option<u32>>> = names
        .iter()
        .map(|name| layer_numbers(name, notation))
        .collect();
    let columns = numbers.iter().map(Vec::len).min().unwrap_or(0);
    let orders = (0..columns).filter_map(|j| {
        let column: Vec<u32> = numbers.iter().map(|runs| runs[j]).collect::<Option<_>>()?;
        let mut sorted = column.clone();
        sorted.sort_unstable();
        sorted
            .iter()
            .zip(2..)
            .all(|(&n, expected)| n == expected)
            .then_some(column)
    });
    orders.collect()
}

/// 名字中按 notation 写明的层号，从左到右；数值溢出时为 None。
///
/// 名字按非字母数字切分，每个分段至多一个，是其中的第一串数字。
fn layer_numbers(name: &str, notation: Notation) -> Vec<Option<u32>> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter_map(|segment| {
            let (head, rest) = segment.split_at(segment.find(|c: char| c.is_ascii_digit())?);
            let end = rest.find(|c: char| !c.is_ascii_digit());
            let (digits, tail) = rest.split_at(end.unwrap_or(rest.len()));
            notation(head, digits, tail).then(|| digits.parse().ok())
        })
        .collect()
}

/// 层号的写法：分段中第一串数字之前的文本、该串数字、其后的文本 → 数字是否是层号。
///
/// `ART03`、`L02` 同时属于两种写法。两种都不是的数字可能是电压（`PWR_3V3`、`VDD_1V03`）或同类层的
/// 编号（`GND2`）。
type Notation = fn(&str, &str, &str) -> bool;

/// 前缀写法：数字之前恰为 [`LAYER_PREFIXES`] 之一（`LAY4`），其后为 V 或 P 加数字的除外（`L3V3`）。
fn is_prefixed(head: &str, _digits: &str, tail: &str) -> bool {
    let voltage = tail
        .strip_prefix(['V', 'v', 'P', 'p'])
        .is_some_and(|decimals| decimals.starts_with(|c: char| c.is_ascii_digit()));
    contains(&LAYER_PREFIXES, head) && !voltage
}

/// 两位写法：分段恰为字母串加两位数字（`GND02`、`SIG10`）。两位的电压（`VCC33`）不会单独构成顺序：
/// [`column_orders`] 要求有 2，两位的写法只能是 02。
fn is_two_digits(head: &str, digits: &str, tail: &str) -> bool {
    !head.is_empty() && digits.len() == 2 && tail.is_empty()
}

/// 注释 `<键>: <值>`。
fn field(comment: &HeaderComment) -> Option<(&str, &str)> {
    let (key, value) = comment.text.split_once(':')?;
    Some((key.trim(), value.trim()))
}

/// 识别记录中的全部内容（至少一条）；记录不可用时为 Err。没有 Allegro 的 `File Origin` 时为 None。
fn contents(header: &GerberHeader) -> Option<Result<Vec<Content<'_>>, HeaderMatch>> {
    Some(record_contents(header, origin(header)?))
}

/// Allegro 的 `File Origin` 的位置。
fn origin(header: &GerberHeader) -> Option<SrcPos> {
    let found = header.comments.iter().find(|c| {
        field(c).is_some_and(|(key, value)| {
            key == "File Origin" && value.starts_with("Cadence Allegro")
        })
    })?;
    Some(found.pos)
}

/// 文件头写明底片是负片（有一条 `Mode` 行的值为 Negative）时，该行的位置；不要求记录完整。
pub fn negative_mode(header: &GerberHeader) -> Option<SrcPos> {
    origin(header)?;
    let mut modes = header.comments.iter().filter(|c| {
        field(c).is_some_and(|(key, value)| key == "Mode" && value.eq_ignore_ascii_case("Negative"))
    });
    modes.next().map(|c| c.pos)
}

/// 写明 ETCH 的底片上第一条不是导体、焊盘或过孔的内容（板框、图框等）的位置。它们画在同一张图形里，
/// 无法与铜区分。
pub fn non_copper_on_etch(header: &GerberHeader) -> Option<SrcPos> {
    let contents = readable(header)?;
    etch(&contents)?;
    contents.iter().find(|c| !c.is_conductor()).map(|c| c.pos)
}

/// 从文件头写明的内容看，底片上是否可能有铜，不看 Mode：Some(true) 为写明 ETCH；Some(false) 为记录完整、没有
/// 任何导体、焊盘或过孔，且写明阻焊、钢网、丝印或装配，或全部内容只是图纸与说明。其余（含不是 Allegro 的
/// 文件头）为 None。
pub fn states_copper(header: &GerberHeader) -> Option<bool> {
    if etch(&readable(header)?).is_some() {
        return Some(true);
    }
    let contents = layer_contents(record(header, origin(header)?).ok()?).ok()?;
    if contents.iter().any(Content::is_conductor) {
        return None;
    }
    let other_function = contents
        .iter()
        .any(|c| c.function().is_some() || c.is_assembly());
    (other_function || contents.iter().all(|c| c.has_class(&DOCUMENT_CLASSES))).then_some(false)
}

/// `Layer` 行的值；不是 CLASS/SUBCLASS 时为 None。有损解码后含 U+FFFD 的名字无法比较：不同的原文可能
/// 解码成相同的文本。
fn content(value: &str, pos: SrcPos) -> Option<Content<'_>> {
    let (class, subclass) = value.split_once('/')?;
    let (class, subclass) = (class.trim(), subclass.trim());
    let readable =
        !class.is_empty() && !subclass.is_empty() && !value.contains(char::REPLACEMENT_CHARACTER);
    readable.then_some(Content {
        class,
        subclass,
        pos,
    })
}

fn record_contents(header: &GerberHeader, origin: SrcPos) -> Result<Vec<Content<'_>>, HeaderMatch> {
    let record = record(header, origin)?;
    let modes: Vec<(&str, SrcPos)> = values(record, "Mode").collect();
    if !matches!(modes.as_slice(), [("Positive", _)]) {
        let pos = modes.last().map_or(record[0].pos, |m| m.1);
        return Err(HeaderMatch::Undecided {
            reason: NOT_POSITIVE,
            pos,
        });
    }
    layer_contents(record)
}

/// 唯一一份完整的识别记录中的注释；不要求 Mode 为 Positive。
fn record(header: &GerberHeader, origin: SrcPos) -> Result<&[HeaderComment], HeaderMatch> {
    let undecided = |reason, pos| Err(HeaderMatch::Undecided { reason, pos });
    if header.truncated {
        return undecided(TRUNCATED, origin);
    }
    let marks = |mark: &str| -> Vec<usize> {
        let is_mark = |c: &HeaderComment| {
            let text = c.text.trim_matches(|c: char| c == '=' || c == ' ');
            text.eq_ignore_ascii_case(mark)
        };
        let comments = header.comments.iter().enumerate();
        comments
            .filter(|(_, c)| is_mark(c))
            .map(|(i, _)| i)
            .collect()
    };
    match (marks(BEGIN).as_slice(), marks(END).as_slice()) {
        (&[begin], &[end]) if begin < end => Ok(&header.comments[begin..end]),
        _ => undecided(NO_RECORD, origin),
    }
}

/// 记录中键为 name 的各行的值与位置。
fn values<'a>(
    record: &'a [HeaderComment],
    name: &'static str,
) -> impl Iterator<Item = (&'a str, SrcPos)> {
    record.iter().filter_map(move |c| {
        field(c)
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| (value, c.pos))
    })
}

/// 记录中各条 `Layer` 行的内容（至少一条）；有不能读出的行时为 Err。
fn layer_contents(record: &[HeaderComment]) -> Result<Vec<Content<'_>>, HeaderMatch> {
    let undecided = |reason, pos| Err(HeaderMatch::Undecided { reason, pos });
    let mut contents = Vec::new();
    for (value, pos) in values(record, "Layer") {
        let Some(content) = content(value, pos) else {
            return undecided(NO_CONTENT, pos);
        };
        contents.push(content);
    }
    if contents.is_empty() {
        return undecided(NO_CONTENT, record[0].pos);
    }
    Ok(contents)
}

fn etch<'c, 'a>(contents: &'c [Content<'a>]) -> Option<&'c Content<'a>> {
    contents.iter().find(|c| c.has_class(&["ETCH"]))
}

/// 底片中的板框，以及板框（含开孔）以外的内容，各取第一条。
fn outline_and_other<'c, 'a>(
    contents: &'c [Content<'a>],
) -> (Option<&'c Content<'a>>, Option<&'c Content<'a>>) {
    let outline = contents
        .iter()
        .find(|c| c.is_board_geometry(&["OUTLINE", "DESIGN_OUTLINE"]));
    let other = contents
        .iter()
        .find(|c| !c.is_board_geometry(&["OUTLINE", "DESIGN_OUTLINE", "CUTOUT"]));
    (outline, other)
}

/// 底片内容 → 角色。contents 不为空。
fn decide(contents: &[Content<'_>]) -> HeaderMatch {
    let undecided = |reason, at: &Content<'_>| HeaderMatch::Undecided {
        reason,
        pos: at.pos,
    };

    // 铜：全部导体内容都属于同一个导体名，且没有其他功能层
    if let Some(etch) = etch(contents) {
        let foreign = contents.iter().find(|c| {
            c.function().is_some()
                || c.is_assembly()
                || c.is_conductor() && !c.subclass.eq_ignore_ascii_case(etch.subclass)
        });
        return match foreign {
            Some(foreign) => undecided(MIXED_COPPER, foreign),
            None => copper(etch),
        };
    }
    // 阻焊、钢网、丝印：焊盘轮廓、板框、图框等都是附带内容
    if let Some((at, (rule, role))) = contents.iter().find_map(|c| Some((c, c.function()?))) {
        let foreign = contents
            .iter()
            .find(|c| c.is_assembly() || c.function().is_some_and(|f| f.1 != role));
        return match foreign {
            Some(foreign) => undecided(MIXED_FUNCTIONS, foreign),
            None => matched(rule, role, None, at.pos),
        };
    }
    if let Some(conductor) = contents.iter().find(|c| c.is_conductor()) {
        return undecided(NO_ETCH, conductor);
    }

    if let Some(unlisted) = contents.iter().find(|c| !c.has_class(&DOCUMENT_CLASSES)) {
        return undecided(UNKNOWN_CONTENT, unlisted);
    }
    match outline_and_other(contents) {
        (Some(outline), None) => matched("OUTLINE", LayerRole::Profile, None, outline.pos),
        // 尺寸线等内容会撑大范围：不是板框
        (Some(_), Some(other)) => matched(MIXED_OUTLINE_RULE, LayerRole::Other, None, other.pos),
        (None, _) => matched(
            "no_fabrication_layer",
            LayerRole::Other,
            None,
            contents[0].pos,
        ),
    }
}

/// 铜层：TOP 与 BOTTOM 是固定的导体名，其余为用户自定的内层名。
fn copper(etch: &Content<'_>) -> HeaderMatch {
    if etch.subclass.eq_ignore_ascii_case("TOP") {
        matched("ETCH/TOP", LayerRole::CopperTop, Some(1), etch.pos)
    } else if etch.subclass.eq_ignore_ascii_case("BOTTOM") {
        matched("ETCH/BOTTOM", LayerRole::CopperBottom, None, etch.pos)
    } else {
        matched("ETCH/<name>", LayerRole::CopperInner, None, etch.pos)
    }
}

fn matched(
    rule: &'static str,
    role: LayerRole,
    copper_index: Option<u32>,
    pos: SrcPos,
) -> HeaderMatch {
    HeaderMatch::Found {
        found: NamingMatch {
            vendor: Vendor::Allegro,
            rule,
            role,
            copper_index,
            plating: None,
            strength: Strength::Exact,
        },
        pos,
    }
}
