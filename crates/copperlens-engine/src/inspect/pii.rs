//! PII 脱敏（PITFALLS J5）：回显的值疑似含个人信息时整段替换为 `"<redacted>"`。
//!
//! 规则与 fixtures 的 PII 门禁（crates/copperlens/tests/fixture_policy.rs）一致：邮箱模式
//! `[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}` 与固定子串 TJ.B_Owner、`C:/Users/`、
//! `C:\Users\`、`/home/`、`/Users/`、`Layout Name:`。手写字节扫描，不引入 regex。
//! （门禁的 CreationDate 规则针对 fixture 时间戳冻结，不是个人信息，这里不处理。）

use copperlens_model::diag::{Diagnostic, LayerCode};
use copperlens_model::source::Span;

/// 替换值。
pub(crate) const REDACTED: &str = "<redacted>";

/// 疑似个人信息的固定子串。
const LITERALS: [&str; 6] = [
    "TJ.B_Owner",
    "C:/Users/",
    "C:\\Users\\",
    "/home/",
    "/Users/",
    "Layout Name:",
];

/// 值含邮箱模式或任一固定子串时返回 `Some("<redacted>")`，否则 None。
pub(crate) fn redact(value: &str) -> Option<String> {
    contains_pii(value.as_bytes()).then(|| REDACTED.to_owned())
}

fn contains_pii(bytes: &[u8]) -> bool {
    LITERALS
        .iter()
        .any(|literal| contains(bytes, literal.as_bytes()))
        || (0..bytes.len()).any(|at| bytes[at] == b'@' && is_email_at(bytes, at))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// `@` 前紧挨至少一个本地部分字符；`@` 后连续的域名字符中，第 2 个字符起有一个 `.` 且其后
/// 紧跟两个字母。
fn is_email_at(bytes: &[u8], at: usize) -> bool {
    let is_local = |b: u8| b.is_ascii_alphanumeric() || b"._%+-".contains(&b);
    let is_domain = |b: u8| b.is_ascii_alphanumeric() || b == b'.' || b == b'-';
    if !at
        .checked_sub(1)
        .is_some_and(|before| is_local(bytes[before]))
    {
        return false;
    }
    let rest = &bytes[at + 1..];
    let domain = &rest[..rest.iter().take_while(|b| is_domain(**b)).count()];
    (1..domain.len()).any(|dot| {
        domain[dot] == b'.'
            && domain.get(dot + 1).is_some_and(u8::is_ascii_alphabetic)
            && domain.get(dot + 2).is_some_and(u8::is_ascii_alphabetic)
    })
}

/// 一层的脱敏：替换疑似 PII 的值，记录第一个被替换值的位置。
#[derive(Default)]
pub(crate) struct Redactor {
    hit: bool,
    span: Option<Span>,
}

impl Redactor {
    pub(crate) fn text(&mut self, value: &str, span: Option<&Span>) -> String {
        match redact(value) {
            Some(replacement) => {
                if self.span.is_none() {
                    self.span = span.cloned();
                }
                self.hit = true;
                replacement
            }
            None => value.to_owned(),
        }
    }

    /// 有替换时的 layer_pii_redacted（Info）；位置为第一个被替换的属性，没有位置时为文件开头。
    pub(crate) fn diagnostic(self, path: &str) -> Option<Diagnostic> {
        if !self.hit {
            return None;
        }
        let span = self.span.unwrap_or(Span {
            path: path.to_owned(),
            byte_start: 0,
            byte_end: 0,
            line: 1,
            col: 1,
        });
        Some(
            Diagnostic::new(
                LayerCode::PiiRedacted,
                "values of this layer that look like personal information (e-mail address, \
                 user directory, owner) were replaced with <redacted>",
            )
            .with_span(span),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn flags_each_rule_and_spares_lookalikes() {
        for value in [
            "jane@example.org",
            "TJ.B_Owner",
            "C:/Users/x/board",
            "C:\\Users\\x",
            "/home/x/board.kicad_pcb",
            "/Users/x",
            "Layout Name: board",
        ] {
            assert_eq!(redact(value).as_deref(), Some("<redacted>"), "{value}");
        }
        for value in [
            "net@1",
            "a@b.c",
            "@example.org",
            "C:\\Program Files\\x",
            "KiCad",
            "<redacted>",
            "",
        ] {
            assert_eq!(redact(value), None, "{value}");
        }
    }
}
