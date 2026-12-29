//! 按内容嗅探 detect(bytes) -> Option<FormatKind>。所有者：TASK-008
//!
//! 只看前 [`SNIFF_WINDOW`] 字节，先去掉 UTF-8 BOM（EF BB BF）与前导 ASCII 空白，再按序判定，
//! 首个命中即返回：
//!
//! 1. 首字节为 `{` 且窗口内含 `"GenerationSoftware"`（带双引号）→ GbrJob（JSON 语法 job）；
//! 2. 含 `%TF.FileFunction,JobInfo` 或 `%TJ.` → GbrJob（Eagle 的 Gerber 语法 job，必须先于 4）；
//! 3. 有一行以 `M48` 开头 → Excellon（先于 4：Fritzing 同时有 `%` 与 M48，Eagle 头部有 `;…*%`）；
//! 4. 含 `%FS`、`%MO`、`%AD`、`%LP`、`%TF.`、`%TA.` 之一，或有一行以 `G04` 开头而不是 G 代码（[`is_g_code`]）
//!    → Gerber；
//! 5. 同时有以 `T` + 1–3 位数字开头的行与以 `X` / `Y` 开头、注释之前整行都是 `<字母><数>` 的行 →
//!    Excellon（无头 Excellon，如 PADS）。位号表、BOM 与 Proteus 布局文件里以位号 X1、Y1 开头的行带有其他文字，不算；
//!
//!    5b. 有一行为 `;` + Allegro Holesize 注释（严格文法，见 excellon::holesize）且有一行整行为
//!    `X<数>Y<数>` → Excellon（无 M48 头的 Allegro 钻孔；EasyEDA `;Holesize 1 = …` 不匹配）；
//!    5c. 有一行整行为 `G00X<数>Y<数>` 且有一行恰为 `M15`（下刀）→ Excellon（Allegro 的 .rou 路由文件，没有 M48
//!    也没有刀径）；
//! 6. 其余 → None。
//!
//! 行分隔符接受 `\n`、`\r\n`、`\r`，按行判定前去掉行首 ASCII 空白；扩展名不参与判定。
//! 纯字节扫描，不分配缓冲区。

use copperlens_model::source::FormatKind;

/// 嗅探只看的前缀字节数。
pub const SNIFF_WINDOW: usize = 65_536;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// 规则 4 的 Gerber 扩展命令标记。
const GERBER_MARKERS: [&[u8]; 6] = [b"%FS", b"%MO", b"%AD", b"%LP", b"%TF.", b"%TA."];

/// 按内容判定格式（规则见模块文档）；无法识别时返回 None。
pub fn detect(bytes: &[u8]) -> Option<FormatKind> {
    let window = &bytes[..bytes.len().min(SNIFF_WINDOW)];
    let body = window
        .strip_prefix(UTF8_BOM)
        .unwrap_or(window)
        .trim_ascii_start();

    if body.first() == Some(&b'{') && contains(body, b"\"GenerationSoftware\"") {
        return Some(FormatKind::GbrJob);
    }
    if contains(body, b"%TF.FileFunction,JobInfo") || contains(body, b"%TJ.") {
        return Some(FormatKind::GbrJob);
    }
    if lines(body).any(|line| line.starts_with(b"M48")) {
        return Some(FormatKind::Excellon);
    }
    if GERBER_MARKERS.iter().any(|marker| contains(body, marker)) {
        return Some(FormatKind::Gerber);
    }
    if lines(body).any(|line| line.starts_with(b"G04")) {
        return (!is_g_code(bytes)).then_some(FormatKind::Gerber);
    }
    if lines(body).any(is_tool_line) && lines(body).any(is_coordinate_line) {
        return Some(FormatKind::Excellon);
    }
    if lines(body).any(is_holesize_line) && lines(body).any(is_coordinate_pair) {
        return Some(FormatKind::Excellon);
    }
    let is_rout_start = |line: &[u8]| line.strip_prefix(b"G00").is_some_and(is_coordinate_pair);
    if lines(body).any(is_rout_start) && lines(body).any(|line| m_code(line) == Some(15)) {
        return Some(FormatKind::Excellon);
    }
    None
}

/// 无法识别格式的内容是否像钻孔文件：前 [`SNIFF_WINDOW`] 字节内没有 NUL，且至少有一行整行为坐标
/// `X<数>Y<数>`，或同时有选刀行与以 `X<数>Y<数>` 开头的行（例如没有文件头的 Gerber 钻孔数据：`T01*`、
/// `X1Y2D03*`）。只作提示，不参与 [`detect`]。
pub fn looks_like_drill(bytes: &[u8]) -> bool {
    let window = &bytes[..bytes.len().min(SNIFF_WINDOW)];
    !window.contains(&0)
        && (lines(window).any(is_coordinate_pair)
            || lines(window).any(is_tool_line) && lines(window).any(starts_with_coordinate_pair))
}

/// 有一行是 G 代码的暂停（`G04 P<秒>`），而前 [`SNIFF_WINDOW`] 字节内没有 `*`：Gerber 的每条命令都以 `*` 结尾。
/// 例如 pcb-gcode 的 .tap。截断在 G04 注释中的 Gerber 同样没有 `*`，但不是暂停，仍识别为 Gerber。
pub fn is_g_code(bytes: &[u8]) -> bool {
    let window = &bytes[..bytes.len().min(SNIFF_WINDOW)];
    !window.contains(&b'*') && lines(window).any(is_dwell)
}

/// `G04 P<数>`，其后只能有 `(` 或 `;` 注释。
fn is_dwell(line: &[u8]) -> bool {
    before_comment(line)
        .strip_prefix(b"G04")
        .and_then(|rest| rest.trim_ascii_start().strip_prefix(b"P"))
        .is_some_and(is_number)
}

/// 内容确定没有孔位，下列之一：
///
/// - 每个非空行都是刀具表的一行，例如 Eagle 的 drill rack、拼板工具的 toollist；
/// - 有 `M30`（没有被截断），其余非空行是刀具表的一行，或 `;` 注释、`%`、下刀（`M15`）以外不带坐标的单个命令，
///   例如 Allegro 在板子没有路由时仍输出的 .rou。`M30` 之后可以还有注释或 `%`。
pub fn has_no_holes(bytes: &[u8]) -> bool {
    let (mut tool_table, mut any, mut ended) = (true, false, false);
    for row in lines(bytes).filter(|row| !row.is_empty()) {
        if !is_tool_size_row(row) {
            tool_table = false;
            if !is_holeless_command(row) {
                return false;
            }
        }
        any = true;
        ended |= m_code(row) == Some(30);
    }
    any && (tool_table || ended)
}

/// 刀具表的一行：`T<编号> <直径>in` 或 `mm`。
fn is_tool_size_row(row: &[u8]) -> bool {
    let mut words = row
        .split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty());
    let (Some([b'T', number @ ..]), Some(size), None) = (words.next(), words.next(), words.next())
    else {
        return false;
    };
    let size = size
        .strip_suffix(b"in")
        .or_else(|| size.strip_suffix(b"mm"));
    is_digits(number) && size.is_some_and(is_number)
}

/// `;` 注释、`%`，或下刀（`M15`）以外不带坐标的单个命令（`G90`、`T01`）。
fn is_holeless_command(row: &[u8]) -> bool {
    if m_code(row) == Some(15) {
        return false;
    }
    match row.trim_ascii_end() {
        b"%" | [b';', ..] => true,
        [b'G' | b'M' | b'F' | b'S' | b'T', number @ ..] => is_digits(number),
        _ => false,
    }
}

/// 整行（去掉行尾空白）是一个 M 码时，它的编号；前导零不影响（`M030` 是 30）。
fn m_code(row: &[u8]) -> Option<u32> {
    let number = row.trim_ascii_end().strip_prefix(b"M")?;
    let text = std::str::from_utf8(number)
        .ok()
        .filter(|_| is_digits(number))?;
    text.parse().ok()
}

fn is_digits(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(u8::is_ascii_digit)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// 按 `\n`、`\r\n`、`\r` 切行（`\r\n` 之间多出的空行不影响判定），并去掉行首 ASCII 空白。
fn lines(body: &[u8]) -> impl Iterator<Item = &[u8]> {
    body.split(|&b| b == b'\n' || b == b'\r')
        .map(<[u8]>::trim_ascii_start)
}

/// `;` + 符合严格文法的 Allegro Holesize 注释。
fn is_holesize_line(line: &[u8]) -> bool {
    line.strip_prefix(b";")
        .is_some_and(|text| crate::excellon::holesize::parse(text).is_some())
}

/// 以 `T` + 1–3 位数字开头（第 4 个字符不是数字）。
fn is_tool_line(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"T") else {
        return false;
    };
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    (1..=3).contains(&digits)
}

/// `(` 或 `;` 注释之前的部分，去掉行尾空白。
fn before_comment(line: &[u8]) -> &[u8] {
    let code = line.split(|b| b"(;".contains(b)).next();
    code.unwrap_or_default().trim_ascii_end()
}

/// 以 `X` 或 `Y` 开头，注释之前整行都是 `<字母><数>`（[`is_number`]），之间可有空白。
fn is_coordinate_line(line: &[u8]) -> bool {
    let mut rest = before_comment(line);
    if !matches!(rest.first(), Some(b'X' | b'Y')) {
        return false;
    }
    while let [letter, tail @ ..] = rest {
        let digits = tail
            .iter()
            .take_while(|b| b.is_ascii_digit() || b"+-.".contains(b))
            .count();
        if !letter.is_ascii_uppercase() || !is_number(&tail[..digits]) {
            return false;
        }
        rest = tail[digits..].trim_ascii_start();
    }
    true
}

/// 可选符号 + 数字，至多一个小数点。
fn is_number(text: &[u8]) -> bool {
    let text = text
        .strip_prefix(b"+")
        .or_else(|| text.strip_prefix(b"-"))
        .unwrap_or(text);
    text.iter().any(u8::is_ascii_digit)
        && text.iter().all(|b| b.is_ascii_digit() || *b == b'.')
        && text.iter().filter(|b| **b == b'.').count() <= 1
}

/// 整行（去掉行尾空白）恰为 `X<数>Y<数>`（[`is_number`]）。
fn is_coordinate_pair(line: &[u8]) -> bool {
    let Some(rest) = line.trim_ascii_end().strip_prefix(b"X") else {
        return false;
    };
    let mut parts = rest.splitn(2, |b| *b == b'Y');
    matches!((parts.next(), parts.next()), (Some(x), Some(y)) if is_number(x) && is_number(y))
}

/// 以 `X<数>Y<数>` 开头，其后可以有别的内容。小数点也可以写成逗号；两数之间有空白或逗号时都须带小数点，
/// 位号表的 `X1,Y1` 与 `X1 Y2` 不算。
fn starts_with_coordinate_pair(line: &[u8]) -> bool {
    let number = |text: &[u8]| {
        text.iter()
            .take_while(|b| b.is_ascii_digit() || b"+-.,".contains(b))
            .count()
    };
    let Some(rest) = line.strip_prefix(b"X") else {
        return false;
    };
    let (x, tail) = rest.split_at(number(rest));
    let x_end = x.strip_suffix(b",").unwrap_or(x);
    let Some(y) = tail.trim_ascii_start().strip_prefix(b"Y") else {
        return false;
    };
    let y = &y[..number(y)];
    let separated = x_end.len() < x.len() || tail.first() != Some(&b'Y');
    let has_point = |n: &[u8]| n.iter().any(|b| b".,".contains(b));
    let starts = |n: &[u8]| n.first().is_some_and(|b| *b != b',');
    starts(x_end) && starts(y) && (!separated || has_point(x_end) && has_point(y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_like_drill_needs_a_whole_line_coordinate_pair() {
        for text in [
            "X1Y2",
            "X-1.5Y+2.5",
            "X.5Y1.",
            "%\rG90\rX1Y2\rM30\r",
            "; note\r\n  X001000Y002000 \t\r\nM30\r\n",
            "G01*\nT01*\nX00860Y00510D03*\nM02*\n",
            "T1\nX1.0Y2.0 (note)\n",
            "T1\nX1,0Y2,0\n",
            "T01 M06\nX5.0 Y1.0 (note)\n",
            "T1\nX5.0,Y1.0;\n",
        ] {
            assert!(looks_like_drill(text.as_bytes()), "{text:?}");
        }
        for text in [
            "",
            "X1",
            "Y1",
            "XY",
            "X1Y",
            "X.Y1",
            "X1 Y2",
            "X1Y2D03*",
            "X1Y2 a",
            "XaY1",
            "X1.2.3Y1",
            "X1Y2Y3",
            "X1Y2\n\0",
            "D10*\nX1Y2D03*\n",
            "T1 a\nX1 b\nY1,2.0\n",
            "T1,8th\nX-2MMX2.5MM\n",
            "T1,Q1\nX1,Y1,Y2\n",
            "T1\nXY1\n",
            "T1\nX1 Y2 32.768\n",
        ] {
            assert!(!looks_like_drill(text.as_bytes()), "{text:?}");
        }
    }

    #[test]
    fn has_no_holes_needs_every_line_without_a_hole() {
        for text in [
            "T01 0.0200in\r\nT02  1.00mm\r\n\r\n",
            ";EXTENTS: -2.5 -2.5 25.5 6.5\r\n%\r\nG90\r\nF1\r\nM16\r\nG40\r\nM30\r\n",
            "T01\nM30",
            "T01 0.0200in\nM30",
            "T01\nM30 \t\n",
            "T01\nM030\n",
            "S1\nM30\n",
            "M30\n%\n; note\nT01 0.0200in\n",
            // 末行在识别窗口之外
            &format!("{}M30\n", "; note\n".repeat(12_000)),
        ] {
            assert!(has_no_holes(text.as_bytes()), "{text:?}");
        }
        for text in [
            "",
            "\r\n",
            // 没有以 M30 结尾：可能被截断
            ";T01 Holesize 1. = 12.0 Quantity = 3\r\n%\r\n",
            "%\nG90\nF1\n",
            "T01\nT02\n",
            ";T01 Holesize 1. = 12.0\n",
            "%\nM00\n",
            "%\nM02\n",
            "T01 0.0200in x\n",
            "M30\nX1Y2\n",
            "G90\nM015\nM30\n",
            "G90\nX1Y2\nM30",
            "X1",
            "R5",
            "T1X1",
            "T1 X1in",
            "G90\nM15\nM16",
            "T1 0.02",
            "T10.02in",
            "T 0.02in",
            "PU100,200;",
            "# comment",
            "T1\n\0",
        ] {
            assert!(!has_no_holes(text.as_bytes()), "{text:?}");
        }
    }

    #[test]
    fn looks_like_drill_only_reads_the_window() {
        let mut bytes = vec![b'\n'; SNIFF_WINDOW];
        bytes.extend_from_slice(b"X1Y2\n");
        assert!(!looks_like_drill(&bytes));
        assert!(looks_like_drill(&bytes[5..]));
    }

    #[test]
    fn bom_and_leading_whitespace_are_skipped() {
        assert_eq!(
            detect(b"\xEF\xBB\xBF \r\n\t{\"Header\":{\"GenerationSoftware\":{}}}"),
            Some(FormatKind::GbrJob)
        );
        assert_eq!(
            detect(b"\xEF\xBB\xBF\n  G04 comment*\nM02*\n"),
            Some(FormatKind::Gerber)
        );
        // BOM 只在开头去掉一次：第二个 BOM 之后的 { 不在首字节
        assert_eq!(
            detect(b"\xEF\xBB\xBF\xEF\xBB\xBF{\"GenerationSoftware\":{}}"),
            None
        );
    }

    #[test]
    fn carriage_return_alone_separates_lines() {
        assert_eq!(
            detect(b"%\rT01C0.035\rX012500Y017500\rM30\r"),
            Some(FormatKind::Excellon)
        );
        assert_eq!(
            detect(b";header\r  M48\rMETRIC\r"),
            Some(FormatKind::Excellon)
        );
        assert_eq!(detect(b"*\rG04 x*\r"), Some(FormatKind::Gerber));
    }

    #[test]
    fn headless_excellon_needs_tool_and_coordinate_lines() {
        assert_eq!(detect(b"T1C0.3\nX-1Y2\n"), Some(FormatKind::Excellon));
        assert_eq!(detect(b"T001\nY+5\n"), Some(FormatKind::Excellon));
        // 4 位数字不算换刀行；只有坐标或只有换刀都不够
        assert_eq!(detect(b"T1234\nX1Y1\n"), None);
        assert_eq!(detect(b"T01\nM30\n"), None);
        assert_eq!(detect(b"X1Y1\nM30\n"), None);
        assert_eq!(detect(b"T01\nXa\n"), None);
    }

    #[test]
    fn headless_excellon_ignores_designators() {
        for text in [
            // 位号表、BOM、Proteus 布局、没有文件头的 Gerber 钻孔数据
            "T1   BSS138   10.0\nX1   32.768kHz   20.0\n",
            "T1       BS170\nX1       32.768         CRYS\n",
            "T301     CMC 500uH\nX101     16.368 MHz\n",
            "X2       5-146285-2       pi\nT1   TC1\n",
            "T1,119.75,18.00,Top\nY1,123.10,18.70,Top\n",
            "T8,8th\nX-2MMX2.5MM,SPAD,60th\n\0\0",
            "T01*\nX00860Y00510D03*\nM02*\n",
            // 注释之前已有别的文字
            "T1   BSS138 (SOT23)\nX1   32.768kHz (SMD)\n",
            "T1   10.0   20.0\nX1   32.768 (SMD)\n",
        ] {
            assert_eq!(detect(text.as_bytes()), None, "{text:?}");
        }
        for text in [
            "T01\nX1Y2\nM30\n\0\0",
            "T01\nX1000Y2000G85X3000Y2000\n",
            "T1D30S50\nX119380Y79860T1\n",
            "T01 M06\nX0.5125 Y-0.2125\n",
            "T01\nX1Y2 ; note\n",
            "T01\nX5.0 (note)\n",
            "T01 M06\nY1.0X5.0 ( note )\n",
            "T01\nX050000 Y010000 (note)\n",
            // 去掉注释后与只有一个坐标的行相同，不能断定是位号，宁可算钻孔
            "T1   BSS138\nX1 (32.768kHz)\n",
            "T1   (note)\nX1   (note)\n",
        ] {
            assert_eq!(
                detect(text.as_bytes()),
                Some(FormatKind::Excellon),
                "{text:?}"
            );
        }
    }

    #[test]
    fn g04_dwell_without_a_star_is_g_code() {
        for text in [
            "T01 M06\nG04 P3.0\nG00 X1.0 Y1.0\nX0.2 Y0.2\n",
            "( note )\r\nG04 P0 ( dwell )\r\n",
            "G04P1 ; note\n",
        ] {
            assert!(is_g_code(text.as_bytes()), "{text:?}");
            assert_eq!(detect(text.as_bytes()), None, "{text:?}");
        }
        // 截断在第一条注释中的 Gerber 没有 `*`
        for text in [
            "G04 note*\nM02*\n",
            "G04 P1\nmore*\n",
            "G04 note",
            "G04",
            "G04 P1 note",
            "G04 L1",
        ] {
            assert!(!is_g_code(text.as_bytes()), "{text:?}");
            assert_eq!(
                detect(text.as_bytes()),
                Some(FormatKind::Gerber),
                "{text:?}"
            );
        }
        assert!(!is_g_code(b"G00 X1.0\n"));
    }

    #[test]
    fn allegro_rout_needs_a_rapid_move_and_a_plunge() {
        let rou = ";HEADER:\n%\nG90\nF1\nM16\nT01\nG00X1000Y2000\nG40\nM15\nG01X3000\nM16\nM30\n";
        assert_eq!(detect(rou.as_bytes()), Some(FormatKind::Excellon));
        let crlf = rou.replace('\n', "\r\n");
        assert_eq!(detect(crlf.as_bytes()), Some(FormatKind::Excellon));
        for text in [
            // 没有路由
            ";HEADER:\n%\nG90\nF1\nM16\nG40\nM30\n".to_owned(),
            // 下刀之前截断
            rou.split_once("M15").expect("plunge").0.to_owned(),
            // 铣床的 G 代码
            rou.replace("G00X1000Y2000", "G00 X1.0 Y2.0"),
            rou.replace("M15", "M03"),
            rou.replace("G00X1000Y2000", "G00X1000"),
        ] {
            assert_eq!(detect(text.as_bytes()), None, "{text:?}");
        }
    }

    #[test]
    fn headless_allegro_needs_holesize_and_coordinate_pair() {
        let holesize =
            ";   Holesize 1. = 0.250000 Tolerance = +0.080000/-0.080000 PLATED MM Quantity = 3";
        let allegro = format!(";LEADER: 12\n{holesize}\n%\nG90\nX2839580Y1784500\nM00\nM30\n");
        assert_eq!(detect(allegro.as_bytes()), Some(FormatKind::Excellon));
        let crlf = allegro.replace('\n', "\r\n");
        assert_eq!(detect(crlf.as_bytes()), Some(FormatKind::Excellon));
        for text in [
            // EasyEDA 的 Holesize 注释不符合严格文法
            ";Holesize 1 = 0.8 mm\nX1000Y1000\n".to_owned(),
            format!("{holesize}\nM30\n"),
            format!("{holesize}\nX1000Y1000G85X2000Y1000\n"),
            "; plated\n%\nG90\nX001000Y002000\nM00\nR3X01Y00\nM30\n".to_owned(),
        ] {
            assert_eq!(detect(text.as_bytes()), None, "{text:?}");
        }
        // Gerber 规则在前
        assert_eq!(
            detect(format!("{holesize}\n%FSLAX24Y24*%\nX1000Y1000\n").as_bytes()),
            Some(FormatKind::Gerber)
        );
        assert_eq!(
            detect(format!("{holesize}\nG04 x*\nX1000Y1000\n").as_bytes()),
            Some(FormatKind::Gerber)
        );
    }

    #[test]
    fn empty_and_plain_text_are_none() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"\xEF\xBB\xBF  \r\n"), None);
        assert_eq!(detect(b"This is not a manufacturing file.\n"), None);
    }
}
