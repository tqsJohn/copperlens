//! 行切分：接受 LF / CRLF / CR（文件开头的 UTF-8 BOM 跳过），`;` 之后为注释，记录每行代码与注释的 SrcPos。
//!
//! 只切分、不解释：PADS / Fritzing 的首行 `%` 只是代码为 `%` 的一行；Eagle 头部
//! `;GenerationSoftware,…*%` 中的 `*%` 落在注释里，不会被当作命令。

use copperlens_model::graphics::SrcPos;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// 源文件中的一行（不含行尾换行）。
#[derive(Debug, Clone, Copy)]
pub(super) struct Line<'a> {
    /// `;` 之前的代码，去掉首尾 ASCII 空白，可能为空。
    pub code: &'a [u8],
    /// 代码的位置；代码为空时是行首处的零长度区间。
    pub code_pos: SrcPos,
    /// `;` 之后的注释正文（不含 `;`），以及从 `;` 到行尾（去掉尾部空白）的位置。
    pub comment: Option<(&'a [u8], SrcPos)>,
}

/// 把字节切成行；`\r\n` 算一个行尾，单独的 `\r` 或 `\n` 也各算一个。
pub(super) fn lex(bytes: &[u8]) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut number: u32 = 1;
    while start < bytes.len() {
        let end = bytes[start..]
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .map_or(bytes.len(), |offset| start + offset);
        lines.push(split(bytes, start, end, number));
        start = next_line_start(bytes, end);
        number = number.saturating_add(1);
    }
    lines
}

/// 文件末尾处的零长度位置（end_missing 等没有对应行的诊断用）。
pub(super) fn eof_pos(bytes: &[u8]) -> SrcPos {
    let mut line: u32 = 1;
    let mut line_start = 0;
    while let Some(offset) = bytes[line_start..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
    {
        line_start = next_line_start(bytes, line_start + offset);
        line = line.saturating_add(1);
    }
    let end = to_u64(bytes.len());
    SrcPos {
        byte_start: end,
        byte_end: end,
        line,
        col: to_u32(bytes.len() - line_start + 1),
    }
}

/// 行尾 `end` 之后下一行的起点。
fn next_line_start(bytes: &[u8], end: usize) -> usize {
    match bytes.get(end) {
        Some(b'\r') if bytes.get(end + 1) == Some(&b'\n') => end + 2,
        Some(_) => end + 1,
        None => end,
    }
}

/// 拆出一行 [start, end) 的代码与注释。
fn split(bytes: &[u8], start: usize, end: usize, number: u32) -> Line<'_> {
    let raw = &bytes[start..end];
    // 文件开头的 UTF-8 BOM 不属于代码（列号仍按字节从行首计）
    let skip = if start == 0 && raw.starts_with(UTF8_BOM) {
        UTF8_BOM.len()
    } else {
        0
    };
    let semicolon = raw[skip..]
        .iter()
        .position(|&b| b == b';')
        .map(|at| at + skip);
    let (code_from, code_to) = trimmed(raw, skip, semicolon.unwrap_or(raw.len()));
    let comment = semicolon.map(|at| {
        // raw[at] 是 ';'，所以 to ≥ at + 1
        let (_, to) = trimmed(raw, at, raw.len());
        (&raw[at + 1..to], pos(start, at, to, number))
    });
    Line {
        code: &raw[code_from..code_to],
        code_pos: pos(start, code_from, code_to, number),
        comment,
    }
}

/// raw[from..to] 去掉首尾 ASCII 空白后的区间；全是空白时为 (from, from)。
fn trimmed(raw: &[u8], from: usize, to: usize) -> (usize, usize) {
    let part = &raw[from..to];
    match part.iter().position(|b| !b.is_ascii_whitespace()) {
        Some(first) => {
            let last = part
                .iter()
                .rposition(|b| !b.is_ascii_whitespace())
                .unwrap_or(first);
            (from + first, from + last + 1)
        }
        None => (from, from),
    }
}

/// 行内区间 [from, to) 的 SrcPos（col 为字节列，从 1 起）。
fn pos(line_start: usize, from: usize, to: usize, line: u32) -> SrcPos {
    SrcPos {
        byte_start: to_u64(line_start + from),
        byte_end: to_u64(line_start + to),
        line,
        col: to_u32(from + 1),
    }
}

fn to_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes<'a>(lines: &[Line<'a>]) -> Vec<&'a [u8]> {
        lines.iter().map(|l| l.code).collect()
    }

    #[test]
    fn line_endings_lf_crlf_cr() {
        let lines = lex(b"M48\r\nMETRIC\rT1C0.8\n%\r\n");
        assert_eq!(codes(&lines), [&b"M48"[..], b"METRIC", b"T1C0.8", b"%"]);
        assert_eq!(
            lines.iter().map(|l| l.code_pos.line).collect::<Vec<_>>(),
            [1, 2, 3, 4]
        );
        assert_eq!(lines[2].code_pos.byte_start, 12);
        assert_eq!(lines[2].code_pos.byte_end, 18);
        assert_eq!(eof_pos(b"M48\r\nM30\r\n").line, 3);
        assert_eq!(eof_pos(b"M48\nM30").col, 4);
        assert_eq!(eof_pos(b"").byte_start, 0);
        let bom = lex(b"\xEF\xBB\xBFM48\n");
        assert_eq!(bom[0].code, b"M48");
        assert_eq!((bom[0].code_pos.byte_start, bom[0].code_pos.col), (3, 4));
    }

    #[test]
    fn comments_split_after_semicolon() {
        let lines = lex(b"  T01C0.035 ; note  \n;GenerationSoftware,Autodesk,EAGLE,9.6.2*%\n");
        assert_eq!(lines[0].code, b"T01C0.035");
        assert_eq!(lines[0].code_pos.col, 3);
        let (text, pos) = lines[0].comment.expect("comment");
        assert_eq!(text, b" note");
        assert_eq!((pos.byte_start, pos.byte_end), (12, 18));
        // Eagle 头部的 `*%` 留在注释里，代码为空
        assert_eq!(lines[1].code, b"");
        assert_eq!(
            lines[1].comment.map(|(t, _)| t),
            Some(&b"GenerationSoftware,Autodesk,EAGLE,9.6.2*%"[..])
        );
    }
}
