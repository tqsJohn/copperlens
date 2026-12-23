//! 字节级 lexer：把 Gerber 文件切分为 word 命令、扩展块与 G04 注释。所有者：TASK-010
//!
//! - 开头的 UTF-8 BOM 与结尾的 0x1A（SUB）填充不参与切分；
//! - CR / LF 在任何位置都被忽略（从命令文本中删除），命令之间的空白被跳过；
//! - `%` 只在 G04 注释之外才是扩展块分界：G04 注释读到下一个 `*` 为止，允许任意字节（如 Latin-1），
//!   token 只借用其原始内容；
//! - 以 `#@!` 开头的 G04 注释是注释形式的属性命令（GS §5.1.1），去掉其后可选的一个 `%`
//!   （Eagle 9 的 `G04 #@! %TF.Part,Single*`）；
//! - 一个扩展块内可以有多条以 `*` 结尾的命令（Allegro 的 `%FSLAX25Y25*MOIN*%`）。
//!
//! 每个 token 带 [`SrcPos`]：字节区间含结尾的 `*`（扩展块含两侧的 `%`），行号按 LF 与单独的
//! CR 计，列为行内字节列，均从 1 起。

use std::borrow::Cow;

use copperlens_model::graphics::SrcPos;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// 文件结尾的填充字节（SUB）。
const SUB: u8 = 0x1A;

/// 注释形式属性的前缀（GS §4.1：`#@!` 保留给标准注释）。
const X2_COMMENT_PREFIX: &[u8] = b"#@!";

/// 一条以 `*` 结尾的命令（word）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word<'a> {
    /// 去掉结尾 `*` 与其中 CR / LF 之后的文本。
    pub text: Cow<'a, [u8]>,
    /// 从命令首字节到结尾的 `*`（含）；没有 `*` 时到文本末尾。
    pub pos: SrcPos,
    /// 是否以 `*` 结尾。
    pub terminated: bool,
}

/// lexer 输出的一个单元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    /// `%` 之外的 word 命令。
    Word(Word<'a>),
    /// `%…%` 扩展块；closed 为 false 表示直到文件结束都没有关闭的 `%`。
    Extended {
        words: Vec<Word<'a>>,
        pos: SrcPos,
        closed: bool,
    },
    /// G04 注释，text 是代码之后到 `*`（没有时为内容末尾）之前的原始字节；canonical 为 false 表示
    /// 代码写作 G4 / G004 等变体。
    Comment {
        text: &'a [u8],
        pos: SrcPos,
        canonical: bool,
    },
    /// `G04 #@! …` 注释形式的属性命令，text 是 `#@!` 之后的命令文本（如 `TF.Part,Single`）。
    X2Comment {
        text: Cow<'a, [u8]>,
        pos: SrcPos,
        canonical: bool,
    },
}

impl Token<'_> {
    /// token 的位置。
    pub(crate) fn pos(&self) -> SrcPos {
        match self {
            Token::Word(word) => word.pos,
            Token::Extended { pos, .. }
            | Token::Comment { pos, .. }
            | Token::X2Comment { pos, .. } => *pos,
        }
    }
}

/// 字节偏移 → 行列。行首为文件开头、每个 LF 之后、以及每个不跟 LF 的 CR 之后。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub(crate) fn new(bytes: &[u8]) -> LineIndex {
        let mut starts = vec![0];
        for (i, &b) in bytes.iter().enumerate() {
            let lone_cr = b == b'\r' && bytes.get(i + 1) != Some(&b'\n');
            if b == b'\n' || lone_cr {
                starts.push(i + 1);
            }
        }
        LineIndex { starts }
    }

    /// `[start, end)` 的位置。
    pub(crate) fn pos(&self, start: usize, end: usize) -> SrcPos {
        // starts[0] == 0 ≤ start，所以 line ≥ 1
        let line = self.starts.partition_point(|&s| s <= start);
        let line_start = self.starts.get(line.wrapping_sub(1)).copied().unwrap_or(0);
        SrcPos {
            byte_start: to_u64(start),
            byte_end: to_u64(end),
            line: to_u32(line),
            col: to_u32(start - line_start + 1),
        }
    }
}

fn to_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// 把文件切分为 token；返回的位置都相对文件原始字节（含 BOM）。
pub(crate) fn tokenize(bytes: &[u8]) -> (Vec<Token<'_>>, LineIndex) {
    let lines = LineIndex::new(bytes);
    let mut tokens = Vec::new();
    let mut i = if bytes.starts_with(UTF8_BOM) {
        UTF8_BOM.len()
    } else {
        0
    };
    let end = content_end(bytes, i);
    while i < end {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'%' {
            let close = find(bytes, i + 1, end, |c| c == b'%');
            let closed = close < end;
            let stop = if closed { close + 1 } else { end };
            tokens.push(Token::Extended {
                words: split_words(bytes, i + 1, close, &lines),
                pos: lines.pos(i, stop),
                closed,
            });
            i = stop;
        } else if let Some(code_end) = comment_code_end(bytes, i, end) {
            // G04 注释读到下一个 `*` 为止，其中的 `%` 不是扩展块分界
            let star = find(bytes, code_end, end, |c| c == b'*');
            let stop = if star < end { star + 1 } else { end };
            let pos = lines.pos(i, stop);
            let canonical = &bytes[i..code_end] == b"G04";
            tokens.push(match x2_payload(bytes, code_end, star) {
                Some(start) => Token::X2Comment {
                    text: strip_line_breaks(&bytes[start..star]),
                    pos,
                    canonical,
                },
                None => Token::Comment {
                    text: &bytes[code_end..star],
                    pos,
                    canonical,
                },
            });
            i = stop;
        } else {
            let k = find(bytes, i, end, |c| c == b'*' || c == b'%');
            let terminated = k < end && bytes[k] == b'*';
            let stop = if terminated { k + 1 } else { k };
            tokens.push(Token::Word(Word {
                text: strip_line_breaks(&bytes[i..k]),
                pos: lines.pos(i, stop),
                terminated,
            }));
            i = stop;
        }
    }
    (tokens, lines)
}

/// 去掉结尾的 SUB 填充与空白之后的内容终点。
fn content_end(bytes: &[u8], start: usize) -> usize {
    let mut end = bytes.len();
    while end > start && (bytes[end - 1] == SUB || bytes[end - 1].is_ascii_whitespace()) {
        end -= 1;
    }
    end
}

/// `[from, to)` 中第一个满足条件的字节位置；没有时为 to。
fn find(bytes: &[u8], from: usize, to: usize, pred: impl Fn(u8) -> bool) -> usize {
    bytes[from..to]
        .iter()
        .position(|&b| pred(b))
        .map_or(to, |p| from + p)
}

/// i 处是否为 G04 注释（`G` + 数值为 4 的数字串，如 G04、G4、G004）；是则返回代码之后的位置。
fn comment_code_end(bytes: &[u8], i: usize, end: usize) -> Option<usize> {
    if bytes[i] != b'G' {
        return None;
    }
    let digits_end = find(bytes, i + 1, end, |c| !c.is_ascii_digit());
    let digits = &bytes[i + 1..digits_end];
    let significant = &digits[digits.iter().take_while(|&&d| d == b'0').count()..];
    (significant == b"4").then_some(digits_end)
}

/// 注释 `[from, to)` 是否以 `#@!` 开头；是则返回属性命令文本的起点（已跳过空白与一个可选的 `%`）。
fn x2_payload(bytes: &[u8], from: usize, to: usize) -> Option<usize> {
    let skip_blank = |mut k: usize| {
        while k < to && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        k
    };
    let start = skip_blank(from);
    if !bytes[start..to].starts_with(X2_COMMENT_PREFIX) {
        return None;
    }
    let start = skip_blank(start + X2_COMMENT_PREFIX.len());
    Some(if start < to && bytes[start] == b'%' {
        start + 1
    } else {
        start
    })
}

/// 扩展块内容 `[from, to)` 按 `*` 切分为 word；末尾没有 `*` 的非空片段也作为 word（terminated = false）。
fn split_words<'a>(bytes: &'a [u8], from: usize, to: usize, lines: &LineIndex) -> Vec<Word<'a>> {
    let mut words = Vec::new();
    let mut s = from;
    while s < to {
        if bytes[s].is_ascii_whitespace() {
            s += 1;
            continue;
        }
        let star = find(bytes, s, to, |c| c == b'*');
        let terminated = star < to;
        let stop = if terminated { star + 1 } else { to };
        words.push(Word {
            text: strip_line_breaks(&bytes[s..star]),
            pos: lines.pos(s, stop),
            terminated,
        });
        s = stop;
    }
    words
}

/// 删除 CR / LF；没有时借用原切片。
fn strip_line_breaks(bytes: &[u8]) -> Cow<'_, [u8]> {
    if bytes.iter().any(|&b| b == b'\r' || b == b'\n') {
        Cow::Owned(
            bytes
                .iter()
                .copied()
                .filter(|&b| b != b'\r' && b != b'\n')
                .collect(),
        )
    } else {
        Cow::Borrowed(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word_texts(tokens: &[Token<'_>]) -> Vec<String> {
        tokens
            .iter()
            .map(|t| match t {
                Token::Word(w) => format!("W:{}", String::from_utf8_lossy(&w.text)),
                Token::Extended { words, .. } => format!(
                    "E:{}",
                    words
                        .iter()
                        .map(|w| String::from_utf8_lossy(&w.text).into_owned())
                        .collect::<Vec<_>>()
                        .join("|")
                ),
                Token::Comment { .. } => "C".to_owned(),
                Token::X2Comment { text, .. } => format!("X:{}", String::from_utf8_lossy(text)),
            })
            .collect()
    }

    #[test]
    fn percent_inside_g04_is_not_a_block_delimiter() {
        let src = b"G04 100% done*\nG04 #@! %TF.Part,Single*\n%FSLAX46Y46*%\nD10*\n";
        let (tokens, _) = tokenize(src);
        assert_eq!(
            word_texts(&tokens),
            ["C", "X:TF.Part,Single", "E:FSLAX46Y46", "W:D10"]
        );
    }

    #[test]
    fn line_breaks_are_ignored_and_counted() {
        // CRLF、LF 与单独的 CR 混用；扩展块中的命令被换行拆开
        let src = b"%FSLAX46\r\nY46*%\rD10*\nX1Y\r\n2D03*\n";
        let (tokens, _) = tokenize(src);
        assert_eq!(word_texts(&tokens), ["E:FSLAX46Y46", "W:D10", "W:X1Y2D03"]);
        assert_eq!((tokens[1].pos().line, tokens[1].pos().col), (3, 1));
        let Token::Word(flash) = &tokens[2] else {
            panic!("word")
        };
        assert_eq!((flash.pos.line, flash.pos.col), (4, 1));
        // 区间含被拆开的命令与结尾的 `*`
        assert_eq!((flash.pos.byte_start, flash.pos.byte_end), (21, 31));
        assert_eq!(&src[21..31], b"X1Y\r\n2D03*");
    }

    #[test]
    fn bom_and_trailing_sub_are_skipped() {
        let src = b"\xEF\xBB\xBFG04 x*\nM02*\n\x1A\x1A\x1A";
        let (tokens, _) = tokenize(src);
        assert_eq!(word_texts(&tokens), ["C", "W:M02"]);
        assert_eq!(tokens[0].pos().byte_start, 3);
        assert_eq!(tokens[0].pos().col, 4);
    }

    #[test]
    fn comment_code_variants_and_unterminated_pieces() {
        let src = b"G4 short*G004 long*G040*%LPD*LPC%D11";
        let (tokens, _) = tokenize(src);
        assert_eq!(
            word_texts(&tokens),
            ["C", "C", "W:G040", "E:LPD|LPC", "W:D11"]
        );
        assert!(matches!(
            tokens[0],
            Token::Comment {
                canonical: false,
                ..
            }
        ));
        let Token::Extended { words, closed, .. } = &tokens[3] else {
            panic!("extended")
        };
        assert!(closed);
        assert!(words[0].terminated && !words[1].terminated);
        let Token::Word(last) = &tokens[4] else {
            panic!("word")
        };
        assert!(!last.terminated);
    }
}
