//! 按内容嗅探 detect(bytes) -> Option<FormatKind>。所有者：TASK-008
//!
//! 只看前 [`SNIFF_WINDOW`] 字节，先去掉 UTF-8 BOM（EF BB BF）与前导 ASCII 空白，再按序判定，
//! 首个命中即返回：
//!
//! 1. 首字节为 `{` 且窗口内含 `"GenerationSoftware"`（带双引号）→ GbrJob（JSON 语法 job）；
//! 2. 含 `%TF.FileFunction,JobInfo` 或 `%TJ.` → GbrJob（Eagle 的 Gerber 语法 job，必须先于 4）；
//! 3. 有一行以 `M48` 开头 → Excellon（先于 4：Fritzing 同时有 `%` 与 M48，Eagle 头部有 `;…*%`）；
//! 4. 含 `%FS`、`%MO`、`%AD`、`%LP`、`%TF.`、`%TA.` 之一，或有一行以 `G04` 开头 → Gerber；
//! 5. 同时有以 `T` + 1–3 位数字开头的行与以 `X` / `Y` + 可选符号 + 数字开头的行 → Excellon
//!    （无头 Excellon，如 PADS）；
//!
//!    5b. 有一行为 `;` + Allegro Holesize 注释（严格文法，见 excellon::holesize）且有一行整行为
//!    `X<数>Y<数>` → Excellon（无 M48 头的 Allegro 钻孔；EasyEDA `;Holesize 1 = …` 不匹配）；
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
    if GERBER_MARKERS.iter().any(|marker| contains(body, marker))
        || lines(body).any(|line| line.starts_with(b"G04"))
    {
        return Some(FormatKind::Gerber);
    }
    if lines(body).any(is_tool_line) && lines(body).any(is_coordinate_line) {
        return Some(FormatKind::Excellon);
    }
    if lines(body).any(is_holesize_line) && lines(body).any(is_coordinate_pair) {
        return Some(FormatKind::Excellon);
    }
    None
}

/// 无法识别格式的内容是否像钻孔文件：前 [`SNIFF_WINDOW`] 字节内没有 NUL，且至少有一行整行为坐标
/// `X<数>Y<数>`。只作提示，不参与 [`detect`]。
pub fn looks_like_drill(bytes: &[u8]) -> bool {
    let window = &bytes[..bytes.len().min(SNIFF_WINDOW)];
    !window.contains(&0) && lines(window).any(is_coordinate_pair)
}

/// 内容确定没有孔位，下列之一：
///
/// - 每个非空行都是刀具表的一行，例如 Eagle 的 drill rack、拼板工具的 toollist；
/// - 以 `M30` 结尾（没有被截断），其余非空行是刀具表的一行，或 `;` 注释、`%`、下刀（`M15`）以外不带坐标的单个命令，
///   例如 Allegro 在板子没有路由时仍输出的 .rou。
pub fn has_no_holes(bytes: &[u8]) -> bool {
    let mut tool_table = true;
    let mut last: &[u8] = b"";
    for row in lines(bytes).filter(|row| !row.is_empty()) {
        if !is_tool_size_row(row) {
            tool_table = false;
            if !is_holeless_command(row) {
                return false;
            }
        }
        last = row;
    }
    !last.is_empty() && (tool_table || last.trim_ascii_end() == b"M30")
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
    match row.trim_ascii_end() {
        b"M15" => false,
        b"%" | [b';', ..] => true,
        [b'G' | b'M' | b'F' | b'S' | b'T', number @ ..] => is_digits(number),
        _ => false,
    }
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

/// 以 `X` 或 `Y` + 可选符号 + 数字开头。
fn is_coordinate_line(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"X").or_else(|| line.strip_prefix(b"Y")) else {
        return false;
    };
    let rest = rest
        .strip_prefix(b"+")
        .or_else(|| rest.strip_prefix(b"-"))
        .unwrap_or(rest);
    rest.first().is_some_and(u8::is_ascii_digit)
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
        ] {
            assert!(looks_like_drill(text.as_bytes()), "{text:?}");
        }
        for text in [
            "", "X1", "Y1", "XY", "X1Y", "X.Y1", "X1 Y2", "X1Y2D03*", "X1Y2 a", "XaY1", "X1.2.3Y1",
            "X1Y2Y3", "X1Y2\n\0",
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
            "M30\nT01 0.0200in\n",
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
