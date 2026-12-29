//! 全文扫描：区分 M48 头与程序体，提取格式声明、XNC 属性与镀铜线索，统计坐标位数分布，
//! 并按文件顺序收集交给 body 执行的语句。
//!
//! - 头（M48 … `%` / M95）：`METRIC` / `INCH` 及 `,LZ` / `,TZ` / 位数后缀（`000.000` → 3:3，按小数点
//!   前后 0 的个数计）与 M71 / M72 → Source::StandardHeader；`ICI,ON` / `ICI,OFF`、G90 / G91、
//!   `FMAT,1|2`、`VER,1|2`；`T<n>C<d>` 只定义 tool；缺少 `%` 时第一条体语句结束头；
//! - 体：`T<n>C<d>` 定义并选用 tool（无头文件与内联定义）；`%` / M95 为空操作（PADS、Fritzing 的
//!   首行 `%`）；M48 重新进入头；M30 之后的内容不再扫描；
//! - 只有整行注释参与结构化提取，`;` 与关键字之间允许空白（KiCad 写 `; FORMAT={`），关键字与取值
//!   的文法严格：`#@! TF.*`（FileAttribute）/ `#@! TA.*` / `#@! TD`（Source::XncAttribute；TA 字典原值
//!   快照到随后定义的 tool）/ `#@! TO.*`（不支持，发 excellon_object_attribute_ignored）、
//!   `FILE_FORMAT=<i>:<d>` 与 `FORMAT={…}`（Source::GeneratorComment）、`TYPE=PLATED|NON_PLATED`、
//!   Allegro `Holesize` 注释（holesize.rs 的严格文法，T 前缀可选；只声明该 tool 的孔径与镀铜）；其他注释（含 Eagle 头部 `;…*%`）只是说明文字，不参与格式，也不产生诊断。

use std::collections::BTreeMap;

use copperlens_model::attrs::{Attribute, FileAttribute};
use copperlens_model::decimal::LengthUnit;
use copperlens_model::diag::{Candidate, Diagnostic, ExcellonCode, DIAG_PER_CODE_MAX};
use copperlens_model::drill::{DrillFunction, Plating, ZeroMode};
use copperlens_model::graphics::SrcPos;
use copperlens_model::source::Source;

use super::body::{self, Stmt, StmtKind, UNPARSED_HOLE};
use super::format::{Comp, Decl, DigitStats};
use super::holesize::{self, Holesize};
use super::lexer::Line;
use super::overrides::parse_digits;
use super::plating::PlatingClaim;
use super::sections::{self, Assignment};

use crate::gerber::attributes::valid_name;

/// 扫描结果。
#[derive(Debug)]
pub(super) struct Scan<'a> {
    /// 按文件顺序的可执行语句（含头中的 tool 定义、G90 / G91 与 ICI）。
    pub stmts: Vec<Stmt<'a>>,
    /// 格式声明。
    pub decls: Vec<Decl>,
    /// 镀铜线索。
    pub claims: Vec<PlatingClaim>,
    /// `; #@! TF.*` 文件属性。
    pub file_attrs: Vec<FileAttribute>,
    /// `TA.AperFunction` 第三字段给出的钻孔功能（ViaDrill / ComponentDrill），按 tool 号。
    pub functions: BTreeMap<u32, DrillFunction>,
    /// tool 定义时 `TA.*` 字典的原值（按名称排序），按 tool 号；字典为空的 tool 不在表中。
    pub tool_attrs: BTreeMap<u32, Vec<Attribute>>,
    /// 不含 `.` 且不全为 0 的坐标数字串的位数分布。
    pub digits: DigitStats,
    /// 第一条依赖格式的语句（tool 定义或坐标）。
    pub first_dependent: Option<SrcPos>,
    /// 符合严格文法的 Allegro Holesize 注释（按文件顺序）及其行。
    pub holesizes: Vec<(Holesize, SrcPos)>,
    /// 没有选刀时按 M00 分段归属的 tool（第 i 段属于 sections[i]，D-3）；不归属时为空。
    pub sections: Vec<u32>,
    /// 分段归属的守卫不成立时按顺序归属的候选（只附在 excellon_tool_change_missing 上）。
    pub section_candidate: Option<Candidate>,
    /// 有 M30；没有时文件可能被截断，孔数不可信。
    pub ended: bool,
    /// 扫描阶段的诊断：incremental_mode、unknown_command、end_missing、object_attribute_ignored。
    pub diags: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Body,
    /// M30 之后。
    Ended,
}

/// 扫描全部行；eof 是文件末尾的位置（end_missing 用）。
pub(super) fn scan<'a>(lines: &[Line<'a>], path: &str, eof: SrcPos) -> Scan<'a> {
    let mut scanner = Scanner {
        path,
        section: Section::Body,
        out: Scan {
            stmts: Vec::new(),
            decls: Vec::new(),
            claims: Vec::new(),
            file_attrs: Vec::new(),
            functions: BTreeMap::new(),
            tool_attrs: BTreeMap::new(),
            digits: DigitStats::default(),
            first_dependent: None,
            holesizes: Vec::new(),
            sections: Vec::new(),
            section_candidate: None,
            ended: false,
            diags: Vec::new(),
        },
        aper_plating: None,
        aper_function: None,
        aper_attrs: BTreeMap::new(),
        type_section: None,
        incremental: None,
        unknown: BTreeMap::new(),
        unknown_overflow: None,
    };
    for line in lines {
        if scanner.section == Section::Ended {
            break;
        }
        if !line.code.is_empty() {
            // 行尾注释只是说明文字
            scanner.code(line.code, line.code_pos);
        } else if let Some((text, pos)) = line.comment {
            scanner.comment(text, pos);
        }
    }
    let mut out = scanner.finish(eof);
    if !out.holesizes.is_empty() {
        assign_sections(&mut out, path);
    }
    out
}

/// D-3：在同一扫描结果上做一次只计数的执行，按全组守卫决定 M00 分段是否归属 Holesize 的 tool。归属时
/// 不带 T 前缀的记录给出该 tool 的镀铜：来源标为推断（Source::GeometryEvidence，不是声明；detail
/// "allegro:Holesize+M00"），并出 Info 诊断标明是推断。
fn assign_sections(out: &mut Scan<'_>, path: &str) {
    let pre = body::execute(out, None, path);
    match sections::assign(out, &pre, path) {
        Assignment::NotApplicable => {}
        Assignment::Rejected(candidate) => out.section_candidate = Some(candidate),
        Assignment::Tools(tools) => {
            for (&(h, pos), &tool) in out.holesizes.iter().zip(&tools) {
                if h.tool.is_none() {
                    out.claims.push(PlatingClaim {
                        tool: Some(tool),
                        value: h.plating,
                        source: Source::GeometryEvidence,
                        detail: "allegro:Holesize+M00",
                        pos,
                    });
                }
            }
            let k = tools.len();
            out.sections = tools;
            let message = format!(
                "no tool is selected; the {k} M00 sections are assigned to the Holesize tools in \
                 order because every section's hole count equals its Quantity (inferred, not \
                 declared)"
            );
            let mut diag = Diagnostic::new(ExcellonCode::ToolsInferredFromSections, message);
            if let Some(&(_, first)) = out.holesizes.first() {
                diag = diag.with_span(first.to_span(path));
            }
            if let Some(pause) = out.stmts.iter().find(|s| matches!(s.kind, StmtKind::Pause)) {
                diag = diag.with_span(pause.pos.to_span(path));
            }
            out.diags.push(diag);
        }
    }
}

struct Scanner<'a, 'p> {
    path: &'p str,
    section: Section,
    out: Scan<'a>,
    /// `TA.AperFunction` 给出的镀铜状态，作用于随后定义的 tool。
    aper_plating: Option<(Plating, SrcPos)>,
    /// `TA.AperFunction` 第三字段给出的钻孔功能，作用于随后定义的 tool。
    aper_function: Option<DrillFunction>,
    /// 当前 `TA.*` 字典：名称（带前导 "."）→ 原值字段，作用于随后定义的 tool。
    aper_attrs: BTreeMap<String, Vec<String>>,
    /// Altium `;TYPE=` 段。
    type_section: Option<(Plating, SrcPos)>,
    /// 第一次进入增量模式的位置与次数。
    incremental: Option<(SrcPos, u32)>,
    /// 未知命令：归并键 → (第一次出现的位置, 次数)。
    unknown: BTreeMap<String, (SrcPos, u32)>,
    /// 归并键已满 DIAG_PER_CODE_MAX 个之后其他种类的未知命令：第一次出现的位置与次数。
    unknown_overflow: Option<(SrcPos, u32)>,
}

impl<'a> Scanner<'a, '_> {
    fn code(&mut self, code: &'a [u8], pos: SrcPos) {
        match self.section {
            Section::Header => self.header(code, pos),
            Section::Body => self.body(code, pos),
            Section::Ended => {}
        }
    }

    fn header(&mut self, code: &'a [u8], pos: SrcPos) {
        match code {
            b"%" | b"M95" => self.section = Section::Body,
            // 重复的 M48；FMAT / VER 选择命令集版本，不影响坐标
            b"M48" | b"FMAT,1" | b"FMAT,2" | b"VER,1" | b"VER,2" => {}
            b"M71" => self.declare(Comp::Unit(LengthUnit::Mm), Source::StandardHeader, pos),
            b"M72" => self.declare(Comp::Unit(LengthUnit::Inch), Source::StandardHeader, pos),
            b"ICI" | b"ICI,ON" => self.push(StmtKind::Incremental, pos),
            b"ICI,OFF" => self.push(StmtKind::Absolute, pos),
            _ => match unit_line(code) {
                Some(Some(comps)) => {
                    for comp in comps {
                        self.declare(comp, Source::StandardHeader, pos);
                    }
                }
                // 参数不合法：整行不作声明
                Some(None) => self.unknown(code, pos),
                None => match body::parse_stmt(code) {
                    StmtKind::ToolDef {
                        number, diameter, ..
                    } => self.tool_def(number, diameter, false, pos),
                    kind @ (StmtKind::Absolute
                    | StmtKind::Incremental
                    | StmtKind::NoOp
                    | StmtKind::Pause) => self.push(kind, pos),
                    StmtKind::Unknown => self.unknown(code, pos),
                    // 头中的 R（含体中再次进入的头）同样结束头，但不展开，X / Y 也不计入位数
                    StmtKind::Repeat { .. } => {
                        self.section = Section::Body;
                        self.push(StmtKind::RepeatInHeader, pos);
                    }
                    // 缺少 `%` 的头：第一条体语句结束头
                    _ => {
                        self.section = Section::Body;
                        self.body(code, pos);
                    }
                },
            },
        }
    }

    fn body(&mut self, code: &'a [u8], pos: SrcPos) {
        match code {
            // 文件开头的 `%`（PADS、Fritzing）与体中的倒带停止点
            b"%" | b"M95" => {}
            b"M48" => self.section = Section::Header,
            _ => match body::parse_stmt(code) {
                StmtKind::ToolDef {
                    number, diameter, ..
                } => self.tool_def(number, diameter, true, pos),
                StmtKind::Unknown => self.unknown(code, pos),
                kind => {
                    if matches!(kind, StmtKind::Untrusted("R")) {
                        self.out.digits.undecodable.get_or_insert(pos);
                    }
                    if let StmtKind::Coord(coord) = &kind {
                        for text in coord.numbers() {
                            self.out.digits.add(text, pos);
                        }
                        self.out.first_dependent.get_or_insert(pos);
                    }
                    if let StmtKind::Repeat { x, y, .. } = &kind {
                        for text in [*x, *y].into_iter().flatten() {
                            self.out.digits.add(text, pos);
                        }
                        self.out.first_dependent.get_or_insert(pos);
                    }
                    if matches!(kind, StmtKind::End) {
                        self.section = Section::Ended;
                    }
                    self.push(kind, pos);
                }
            },
        }
    }

    fn push(&mut self, kind: StmtKind<'a>, pos: SrcPos) {
        if matches!(kind, StmtKind::Incremental) {
            self.incremental.get_or_insert((pos, 0)).1 += 1;
        }
        self.out.stmts.push(Stmt { pos, kind });
    }

    fn declare(&mut self, comp: Comp, source: Source, pos: SrcPos) {
        self.out.decls.push(Decl { comp, source, pos });
    }

    /// tool 定义：记录 TA.AperFunction 与 `;TYPE=` 段给出的镀铜线索与钻孔功能，快照当前 TA 字典。
    fn tool_def(&mut self, number: u32, diameter: &'a [u8], select: bool, pos: SrcPos) {
        self.out.first_dependent.get_or_insert(pos);
        if let Some(function) = self.aper_function {
            self.out.functions.insert(number, function);
        }
        if !self.aper_attrs.is_empty() {
            // XNC 不做转义解码，undecodable 恒 false
            let attrs = self
                .aper_attrs
                .iter()
                .map(|(name, fields)| Attribute {
                    name: name.clone(),
                    fields: fields.clone(),
                    undecodable: false,
                })
                .collect();
            self.out.tool_attrs.insert(number, attrs);
        }
        for (current, source, detail) in [
            (
                self.aper_plating,
                Source::XncAttribute,
                "xnc:TA.AperFunction",
            ),
            (self.type_section, Source::GeneratorComment, "altium:TYPE"),
        ] {
            if let Some((value, at)) = current {
                self.out.claims.push(PlatingClaim {
                    tool: Some(number),
                    value,
                    source,
                    detail,
                    pos: at,
                });
            }
        }
        self.push(
            StmtKind::ToolDef {
                number,
                diameter,
                select,
            },
            pos,
        );
    }

    fn unknown(&mut self, code: &[u8], pos: SrcPos) {
        if coordinate_like(code) {
            self.out.digits.undecodable.get_or_insert(pos);
            // 它可能移动了当前位置：执行时其后的 R 不展开
            self.push(StmtKind::Unknown, pos);
            if !free_text(code) {
                self.push(StmtKind::Untrusted(UNPARSED_HOLE), pos);
            }
        }
        let key = command_key(code);
        if self.unknown.len() >= DIAG_PER_CODE_MAX && !self.unknown.contains_key(&key) {
            self.unknown_overflow.get_or_insert((pos, 0)).1 += 1;
            return;
        }
        self.unknown.entry(key).or_insert((pos, 0)).1 += 1;
    }

    /// 整行注释的结构化提取。
    fn comment(&mut self, text: &[u8], pos: SrcPos) {
        let text = text.trim_ascii();
        if let Some(attribute) = text.strip_prefix(b"#@!") {
            self.attribute(attribute.trim_ascii(), pos);
        } else if let Some(digits) = text.strip_prefix(b"FILE_FORMAT=") {
            // Altium：`;FILE_FORMAT=<i>:<d>`，i、d 为 1–9 的单个数字
            if let Some((int_digits, dec_digits)) =
                std::str::from_utf8(digits).ok().and_then(parse_digits)
            {
                self.declare(
                    Comp::Digits(int_digits, dec_digits),
                    Source::GeneratorComment,
                    pos,
                );
            }
        } else if let Some(fields) = text
            .strip_prefix(b"FORMAT={")
            .and_then(|rest| rest.strip_suffix(b"}"))
        {
            if let Some(format) = kicad_format(fields) {
                self.kicad(format, pos);
            }
        } else if text == b"TYPE=PLATED" {
            self.type_section = Some((Plating::Plated, pos));
        } else if text == b"TYPE=NON_PLATED" {
            self.type_section = Some((Plating::NonPlated, pos));
        } else if let Some(h) = holesize::parse(text) {
            if let Some(tool) = h.tool {
                self.out.claims.push(PlatingClaim {
                    tool: Some(tool),
                    value: h.plating,
                    source: Source::GeneratorComment,
                    detail: "allegro:Holesize",
                    pos,
                });
            }
            self.out.holesizes.push((h, pos));
        }
    }

    /// `; #@! TF.<name>,<fields>` → FileAttribute；`TA.<name>,<fields>` 记入当前 TA 字典（原值），其中
    /// `TA.AperFunction,Plated|NonPlated,<类型>,ViaDrill|ComponentDrill` 的镀铜与功能作用于随后定义的
    /// tool；`TD` 清空字典与镀铜 / 功能，`TD.<name>` 只删除该项（`TD.AperFunction` 同时清除镀铜与功能）；
    /// `TO.<name>` 不支持，只发 excellon_object_attribute_ignored（ISS-20261220-019）。TA / TO 的名称
    /// （含前导 `.`）按 Gerber 名称文法校验，不合法时整条注释被忽略，发 excellon_attribute_name_invalid，
    /// message 不回显名称（QX2-002）。
    fn attribute(&mut self, text: &[u8], pos: SrcPos) {
        let Ok(text) = std::str::from_utf8(text) else {
            return;
        };
        let mut parts = text.split(',');
        let name = parts.next().unwrap_or_default();
        let fields: Vec<String> = parts.map(str::to_owned).collect();
        let plating = match fields.first().map(String::as_str) {
            Some("Plated") => Some(Plating::Plated),
            Some("NonPlated") => Some(Plating::NonPlated),
            _ => None,
        };
        if let Some(attribute) = name.strip_prefix("TF.").filter(|a| !a.is_empty()) {
            if attribute == "FileFunction" {
                if let Some(value) = plating {
                    self.out.claims.push(PlatingClaim {
                        tool: None,
                        value,
                        source: Source::XncAttribute,
                        detail: "xnc:TF.FileFunction",
                        pos,
                    });
                }
            }
            self.out.file_attrs.push(FileAttribute {
                name: format!(".{attribute}"),
                fields,
                source: Source::XncAttribute,
                pos,
            });
        } else if let Some(attribute) = name.strip_prefix("TA.").filter(|a| !a.is_empty()) {
            if !valid_name(&name.as_bytes()["TA".len()..]) {
                self.name_invalid("TA", pos);
                return;
            }
            if attribute == "AperFunction" {
                self.aper_plating = plating.map(|value| (value, pos));
                self.aper_function = match fields.get(2).map(String::as_str) {
                    Some("ViaDrill") => Some(DrillFunction::Via),
                    Some("ComponentDrill") => Some(DrillFunction::Component),
                    _ => None,
                };
            }
            self.aper_attrs.insert(format!(".{attribute}"), fields);
        } else if name == "TD" {
            self.aper_plating = None;
            self.aper_function = None;
            self.aper_attrs.clear();
        } else if let Some(attribute) = name.strip_prefix("TD.").filter(|a| !a.is_empty()) {
            if attribute == "AperFunction" {
                self.aper_plating = None;
                self.aper_function = None;
            }
            self.aper_attrs.remove(&format!(".{attribute}"));
        } else if let Some(attribute) = name.strip_prefix("TO.").filter(|a| !a.is_empty()) {
            if !valid_name(&name.as_bytes()["TO".len()..]) {
                self.name_invalid("TO", pos);
                return;
            }
            let message = format!(
                "XNC object attribute TO.{attribute} is not supported and is ignored; drill holes \
                 carry no net, component or pin attributes"
            );
            self.out.diags.push(
                Diagnostic::new(ExcellonCode::ObjectAttributeIgnored, message)
                    .with_span(pos.to_span(self.path)),
            );
        }
    }

    /// TA / TO 名称不合法：message 只写命令种类与原因，不回显名称（名称可能含个人信息）。
    fn name_invalid(&mut self, command: &str, pos: SrcPos) {
        let message = format!(
            "XNC {command} attribute name does not follow the Gerber name syntax \
             ([_a-zA-Z$][_a-zA-Z0-9]*); the comment is ignored"
        );
        self.out.diags.push(
            Diagnostic::new(ExcellonCode::AttributeNameInvalid, message)
                .with_span(pos.to_span(self.path)),
        );
    }

    /// KiCad 的 FORMAT 注释：单位、零省略或 decimal、位数作为声明，incremental 进入增量模式。
    fn kicad(&mut self, format: KicadFormat, pos: SrcPos) {
        self.declare(Comp::Unit(format.unit), Source::GeneratorComment, pos);
        self.declare(format.number, Source::GeneratorComment, pos);
        if let Some((int_digits, dec_digits)) = format.digits {
            self.declare(
                Comp::Digits(int_digits, dec_digits),
                Source::GeneratorComment,
                pos,
            );
        }
        if format.incremental {
            self.push(StmtKind::Incremental, pos);
        }
    }

    fn finish(mut self, eof: SrcPos) -> Scan<'a> {
        let path = self.path;
        if let Some((pos, count)) = self.incremental {
            let message = format!(
                "incremental coordinates (ICI / G91){}: positions are accumulated exactly on the \
                 file grid and each absolute position is converted once",
                occurrences(count)
            );
            self.out.diags.push(
                Diagnostic::new(ExcellonCode::IncrementalMode, message)
                    .with_span(pos.to_span(path)),
            );
        }
        for (key, (pos, count)) in std::mem::take(&mut self.unknown) {
            let message = format!("unknown command {key} is ignored{}", occurrences(count));
            self.out.diags.push(
                Diagnostic::new(ExcellonCode::UnknownCommand, message).with_span(pos.to_span(path)),
            );
        }
        if let Some((pos, count)) = self.unknown_overflow {
            let message = format!(
                "{count} more unknown command(s) of other kinds are ignored and not listed; only \
                 the first {DIAG_PER_CODE_MAX} kinds are listed"
            );
            self.out.diags.push(
                Diagnostic::new(ExcellonCode::DiagnosticsSuppressed, message)
                    .with_span(pos.to_span(path)),
            );
        }
        self.out.ended = self.section == Section::Ended;
        if !self.out.ended {
            self.out.diags.push(
                Diagnostic::new(
                    ExcellonCode::EndMissing,
                    "file ends without M30; it may be truncated and holes may be missing from the hole counts",
                )
                .with_span(eof.to_span(path)),
            );
        }
        self.out
    }
}

fn occurrences(count: u32) -> String {
    if count > 1 {
        format!(" ({count} occurrences, the first is shown)")
    } else {
        String::new()
    }
}

/// `METRIC` / `INCH` 行：`<单位>[,LZ|,TZ][,<0…0>.<0…0>]`，参数顺序不限、每种至多一次。
/// 不是单位行时返回 None；是单位行但参数不合法时返回 Some(None)。
fn unit_line(code: &[u8]) -> Option<Option<Vec<Comp>>> {
    let mut parts = code.split(|&b| b == b',');
    let unit = match parts.next()? {
        b"METRIC" => LengthUnit::Mm,
        b"INCH" => LengthUnit::Inch,
        _ => return None,
    };
    let mut comps = vec![Comp::Unit(unit)];
    let (mut zeros, mut digits) = (false, false);
    for part in parts {
        match part {
            b"LZ" | b"TZ" if !zeros => {
                zeros = true;
                comps.push(Comp::Zeros(if part == b"LZ" {
                    ZeroMode::Lz
                } else {
                    ZeroMode::Tz
                }));
            }
            _ if !digits => {
                let Some((int_digits, dec_digits)) = suffix_digits(part) else {
                    return Some(None);
                };
                digits = true;
                comps.push(Comp::Digits(int_digits, dec_digits));
            }
            _ => return Some(None),
        }
    }
    Some(Some(comps))
}

/// 位数后缀 `000.000` → (3, 3)：小数点前后 0 的个数，各为 1–9。
fn suffix_digits(part: &[u8]) -> Option<(u8, u8)> {
    let dot = part.iter().position(|&b| b == b'.')?;
    let count = |zeros: &[u8]| {
        let all_zero = !zeros.is_empty() && zeros.iter().all(|&b| b == b'0');
        u8::try_from(zeros.len())
            .ok()
            .filter(|&n| all_zero && n <= 9)
    };
    Some((count(&part[..dot])?, count(&part[dot + 1..])?))
}

/// KiCad 的 `FORMAT={<i>:<d>|-:-/ absolute|incremental / metric|inch / <零省略>}`。
#[derive(Debug, Clone, Copy)]
struct KicadFormat {
    digits: Option<(u8, u8)>,
    incremental: bool,
    unit: LengthUnit,
    /// Comp::Zeros 或 Comp::Decimal。
    number: Comp,
}

/// 解析 FORMAT 注释花括号内的部分；不合文法时返回 None（整条注释忽略）。
fn kicad_format(fields: &[u8]) -> Option<KicadFormat> {
    let text = std::str::from_utf8(fields).ok()?;
    let parts: Vec<&str> = text.split('/').map(str::trim).collect();
    let [precision, mode, unit, zeros] = parts.as_slice() else {
        return None;
    };
    let digits = match *precision {
        "-:-" => None,
        precision => Some(parse_digits(precision)?),
    };
    let incremental = match *mode {
        "absolute" => false,
        "incremental" => true,
        _ => return None,
    };
    let unit = match *unit {
        "metric" => LengthUnit::Mm,
        "inch" => LengthUnit::Inch,
        _ => return None,
    };
    let number = match *zeros {
        "decimal" => Comp::Decimal,
        // 省略前导零 = Excellon TZ；省略尾随零 = LZ；保留全部零按 TZ 解码（满位时二者相同）
        "suppress leading zeros" | "keep zeros" => Comp::Zeros(ZeroMode::Tz),
        "suppress trailing zeros" => Comp::Zeros(ZeroMode::Lz),
        _ => return None,
    };
    Some(KicadFormat {
        digits,
        incremental,
        unit,
        number,
    })
}

/// 形如坐标的行：以 X / Y 开头，以 R 加数字（重复码的计数）开头，以 G0–G3（1–2 位数字，其后不再是数字）
/// 开头，或含带数字的 X / Y 字（`G81X..Y..`、`G05X..` 等）。字母不区分大小写，字母与数值之间可有空白；
/// `R,T` 等复位命令不算。这样的行无法解析时，其中的数字串无法计入位数分布（D-1 不按满位豁免），当前位置
/// 也可能已被它改变（其后的 R 不展开）。
fn coordinate_like(code: &[u8]) -> bool {
    let leading = match code.first().map(u8::to_ascii_uppercase) {
        Some(b'X' | b'Y') => true,
        Some(b'R') => after_letter(code, 0)
            .first()
            .is_some_and(u8::is_ascii_digit),
        Some(b'G') => {
            let rest = after_letter(code, 0);
            let len = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            (1..=2).contains(&len)
                && rest[..len]
                    .iter()
                    .fold(0u32, |acc, &b| acc * 10 + u32::from(b - b'0'))
                    <= 3
        }
        _ => false,
    };
    leading || has_axis_number(code)
}

/// 行中有 X 或 Y（不区分大小写，其后可有空白）跟着一段数值字符（数字、符号、小数点），且这段数值含数字。
fn has_axis_number(code: &[u8]) -> bool {
    code.iter().enumerate().any(|(i, letter)| {
        matches!(letter.to_ascii_uppercase(), b'X' | b'Y')
            && after_letter(code, i)
                .iter()
                .take_while(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.'))
                .any(u8::is_ascii_digit)
    })
}

/// 含连续两个字母：说明文字（报告、位号表的行）。坐标与 R 重复行的每个字母后都是数值。
fn free_text(code: &[u8]) -> bool {
    code.windows(2)
        .any(|pair| pair.iter().all(u8::is_ascii_alphabetic))
}

/// code[i] 处字母之后、跳过 ASCII 空白的其余部分。
fn after_letter(code: &[u8], i: usize) -> &[u8] {
    let rest = &code[i + 1..];
    &rest[rest.iter().take_while(|b| b.is_ascii_whitespace()).count()..]
}

/// 未知命令的归并键：逗号之前的部分；以字母 + 数字开头时只取到数字结束（`G04X1` → `G04`）。
fn command_key(code: &[u8]) -> String {
    let head = code.split(|&b| b == b',').next().unwrap_or_default();
    let len = match head {
        [letter, rest @ ..]
            if letter.is_ascii_uppercase() && rest.first().is_some_and(u8::is_ascii_digit) =>
        {
            1 + rest.iter().take_while(|b| b.is_ascii_digit()).count()
        }
        _ => head.len(),
    };
    String::from_utf8_lossy(&head[..len.min(32)]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::excellon::lexer;

    fn scan_text(text: &[u8]) -> Scan<'_> {
        scan(&lexer::lex(text), "t.drl", lexer::eof_pos(text))
    }

    #[test]
    fn eagle_header_comment_and_fritzing_percent_are_harmless() {
        let eagle = scan_text(
            b"M48\n;GenerationSoftware,Autodesk,EAGLE,9.6.2*%\nFMAT,2\nMETRIC,TZ,000.000\n\
              T1C1.000\n%\nG90\nT1\nX10000Y10000\nM30\n",
        );
        assert!(eagle.diags.is_empty(), "{:?}", eagle.diags);
        assert_eq!(
            eagle.decls.iter().map(|d| d.comp).collect::<Vec<_>>(),
            [
                Comp::Unit(LengthUnit::Mm),
                Comp::Zeros(ZeroMode::Tz),
                Comp::Digits(3, 3)
            ]
        );
        assert!(eagle
            .decls
            .iter()
            .all(|d| d.source == Source::StandardHeader));
        assert_eq!(eagle.digits.count, 2);

        let fritzing = scan_text(b"%\nM48\nINCH\nT1C0.0320\n%\nT1\nX0.5Y0.5\nM30\n");
        assert!(fritzing.diags.is_empty(), "{:?}", fritzing.diags);
        assert_eq!(fritzing.decls.len(), 1);
        assert!(matches!(
            fritzing.stmts[0].kind,
            StmtKind::ToolDef {
                number: 1,
                select: false,
                ..
            }
        ));
        assert_eq!(fritzing.digits.count, 0);
    }

    fn function_of(text: &[u8], tool: u32) -> Option<DrillFunction> {
        scan_text(text).functions.get(&tool).copied()
    }

    #[test]
    fn aper_function_via_drill() {
        let text = b"M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\nT1C0.300\n%\nM30\n";
        assert_eq!(function_of(text, 1), Some(DrillFunction::Via));
    }

    #[test]
    fn aper_function_component_drill() {
        let text =
            b"M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH,ComponentDrill\nT1C1.000\n%\nM30\n";
        assert_eq!(function_of(text, 1), Some(DrillFunction::Component));
    }

    #[test]
    fn aper_function_without_third_field_is_none() {
        let text = b"M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH\nT1C0.300\n%\nM30\n";
        let scan = scan_text(text);
        assert!(scan.functions.is_empty());
        // 镀铜线索照常记录
        assert_eq!(scan.claims.len(), 1);
        assert_eq!(scan.claims[0].value, Plating::Plated);
    }

    #[test]
    fn aper_function_cleared_by_td() {
        let text = b"M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\nT1C0.300\n\
                     ; #@! TD\nT2C0.400\n%\nM30\n";
        assert_eq!(function_of(text, 1), Some(DrillFunction::Via));
        assert_eq!(function_of(text, 2), None);
    }

    #[test]
    fn tool_attrs_snapshot_ta_dictionary() {
        let text = b"M48\nMETRIC\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\n\
                     ; #@! TA.DrillTolerance,0.05,0.05\nT1C0.300\n; #@! TD.DrillTolerance\n\
                     T2C0.400\n; #@! TD\nT3C0.500\n%\nM30\n";
        let scan = scan_text(text);
        let attr = |name: &str, fields: &[&str]| Attribute {
            name: name.to_owned(),
            fields: fields.iter().map(|f| (*f).to_owned()).collect(),
            undecodable: false,
        };
        assert_eq!(
            scan.tool_attrs.get(&1),
            Some(&vec![
                attr(".AperFunction", &["Plated", "PTH", "ViaDrill"]),
                attr(".DrillTolerance", &["0.05", "0.05"]),
            ])
        );
        assert_eq!(
            scan.tool_attrs.get(&2),
            Some(&vec![attr(".AperFunction", &["Plated", "PTH", "ViaDrill"])])
        );
        // TD 清空字典：没有属性的 tool 不在表中
        assert_eq!(scan.tool_attrs.get(&3), None);
        assert_eq!(function_of(text, 2), Some(DrillFunction::Via));
        assert_eq!(function_of(text, 3), None);
    }

    #[test]
    fn object_attribute_is_ignored_with_warning() {
        let scan = scan_text(b"M48\nMETRIC\nT1C0.300\n%\nT1\n; #@! TO.N,GND\nX1.0Y1.0\nM30\n");
        let codes: Vec<&str> = scan.diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["excellon_object_attribute_ignored"]);
        assert!(scan.tool_attrs.is_empty());
    }

    #[test]
    fn unit_line_suffix_and_invalid_parameters() {
        assert_eq!(
            unit_line(b"INCH,LZ,00.0000"),
            Some(Some(vec![
                Comp::Unit(LengthUnit::Inch),
                Comp::Zeros(ZeroMode::Lz),
                Comp::Digits(2, 4)
            ]))
        );
        assert_eq!(
            unit_line(b"METRIC,0000.00"),
            Some(Some(vec![Comp::Unit(LengthUnit::Mm), Comp::Digits(4, 2)]))
        );
        assert_eq!(unit_line(b"METRIC,TZ,TZ"), Some(None));
        assert_eq!(unit_line(b"METRIC,000.0x"), Some(None));
        assert_eq!(unit_line(b"METRICS"), None);
        assert_eq!(command_key(b"G04X1"), "G04");
        assert_eq!(command_key(b"DETECT,ON"), "DETECT");
    }

    #[test]
    fn coordinate_like_ignores_case_and_spacing() {
        // 字母不区分大小写，字母与数值之间可有空白；以 R 开头时其后须是数字（RV2-COR-001 / RV2-MAINT-002）
        for code in [
            &b"X1.0"[..],
            b"x2.0y1.0",
            b"G81Y1.0",
            b"G81 X 2.0 Y 1.0",
            b"g81 y 1.0",
            b"R2",
            b"r 2",
            b"g01",
            b"G 3",
        ] {
            assert!(coordinate_like(code), "{}", String::from_utf8_lossy(code));
        }
        for code in [
            &b"R,T"[..],
            b"r,h",
            b"R",
            b"G81",
            b"g04",
            b"G 04",
            b"M00",
            b"G81 X",
            b"DETECT,ON",
        ] {
            assert!(!coordinate_like(code), "{}", String::from_utf8_lossy(code));
        }
    }

    #[test]
    fn repeat_numbers_count_as_digits() {
        let scan = scan_text(b"M48\nINCH,TZ\nT01C.010\n%\nT01\nX125000Y125000\nR02X0250\nM30\n");
        assert_eq!(scan.digits.count, 3);
        assert_eq!(scan.digits.min_len, 4);
        assert_eq!(
            scan.digits.lead_zero.map(|(len, pos)| (len, pos.line)),
            Some((4, 7))
        );
    }

    #[test]
    fn whitelisted_comments_tolerate_space_after_semicolon() {
        let kicad = scan_text(
            b"M48\n; FORMAT={3:3/ absolute / metric / suppress trailing zeros}\n%\nM30\n",
        );
        assert_eq!(
            kicad.decls.iter().map(|d| d.comp).collect::<Vec<_>>(),
            [
                Comp::Unit(LengthUnit::Mm),
                Comp::Zeros(ZeroMode::Lz),
                Comp::Digits(3, 3)
            ]
        );
        assert!(kicad
            .decls
            .iter()
            .all(|d| d.source == Source::GeneratorComment));
        // 文法不符（多一个字段、位数不是单个数字）的注释被忽略
        let loose = scan_text(
            b"M48\n;FORMAT={-:-/ absolute / metric / decimal / x}\n;FILE_FORMAT=10:3\n%\nM30\n",
        );
        assert!(loose.decls.is_empty());
        assert!(loose.diags.is_empty());
    }
}
