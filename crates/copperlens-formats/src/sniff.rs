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
    None
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// 按 `\n`、`\r\n`、`\r` 切行（`\r\n` 之间多出的空行不影响判定），并去掉行首 ASCII 空白。
fn lines(body: &[u8]) -> impl Iterator<Item = &[u8]> {
    body.split(|&b| b == b'\n' || b == b'\r')
        .map(<[u8]>::trim_ascii_start)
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn empty_and_plain_text_are_none() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"\xEF\xBB\xBF  \r\n"), None);
        assert_eq!(detect(b"This is not a manufacturing file.\n"), None);
    }
}
