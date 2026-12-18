//! 路径规范化与文件名编码。所有者：TASK-008（ingest 子模块）

use copperlens_model::source::NameEncoding;

/// zip 成员名的解码：返回 (名称, 编码, 是否需要 ingest_name_encoding_guessed)。
///
/// - utf8_flag（通用位标志 bit 11）置位且是合法 UTF-8 → Utf8Flagged，无诊断；
/// - 未置位、全 ASCII → Utf8Unflagged，无诊断；
/// - 未置位、非 ASCII 但是合法 UTF-8 → Utf8Unflagged + 诊断；
/// - 不是合法 UTF-8（无论 flag）→ cp437_fallback（`ZipFile::name()` 的 CP437 解码）、Cp437 + 诊断。
pub(super) fn decode_entry_name(
    raw: &[u8],
    utf8_flag: bool,
    cp437_fallback: &str,
) -> (String, NameEncoding, bool) {
    match std::str::from_utf8(raw) {
        Ok(name) if utf8_flag => (name.to_owned(), NameEncoding::Utf8Flagged, false),
        Ok(name) => (
            name.to_owned(),
            NameEncoding::Utf8Unflagged,
            !name.is_ascii(),
        ),
        Err(_) => (cp437_fallback.to_owned(), NameEncoding::Cp437, true),
    }
}

/// 规范化 zip 成员名：`\` → `/`，去掉 `.` 与空段；拒绝 `..` 段、绝对路径（以 `/` 或 `\` 开头）、
/// 盘符（`X:` 开头）与 NUL。Err 为拒绝原因。
pub(super) fn normalize_member(name: &str) -> Result<String, String> {
    if name.contains('\0') {
        return Err("contains a NUL character".to_owned());
    }
    if name.starts_with(['/', '\\']) {
        return Err("is an absolute path".to_owned());
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err("starts with a drive letter".to_owned());
    }
    let unified = name.replace('\\', "/");
    let mut segments = Vec::new();
    for segment in unified.split('/') {
        match segment {
            "" | "." => {}
            ".." => return Err("contains a \"..\" segment".to_owned()),
            _ => segments.push(segment),
        }
    }
    if segments.is_empty() {
        return Err("is empty".to_owned());
    }
    Ok(segments.join("/"))
}

/// `prefix/rel`；prefix 为空时返回 rel（例如输入 "." 的目录标签为空）。
pub(super) fn join(prefix: &str, rel: &str) -> String {
    if prefix.is_empty() {
        rel.to_owned()
    } else {
        format!("{prefix}/{rel}")
    }
}

/// 原始字节版的 [`join`]（文件系统名称的原始字节以 `/` 连接）。
pub(super) fn join_raw(prefix: &[u8], name: &[u8]) -> Vec<u8> {
    if prefix.is_empty() {
        return name.to_vec();
    }
    let mut joined = Vec::with_capacity(prefix.len() + 1 + name.len());
    joined.extend_from_slice(prefix);
    joined.push(b'/');
    joined.extend_from_slice(name);
    joined
}

/// macOS 资源分叉：某一段为 `__MACOSX`，或 basename 以 `._` 开头。
pub(super) fn is_resource_fork(path: &str) -> bool {
    path.split('/').any(|segment| segment == "__MACOSX")
        || path
            .rsplit('/')
            .next()
            .is_some_and(|base| base.starts_with("._"))
}

/// 原始字节的小写十六进制（诊断 message 用）。
pub(super) fn hex(raw: &[u8]) -> String {
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_entry_name_cases() {
        let flagged = "中文.gbr";
        assert_eq!(
            decode_entry_name(flagged.as_bytes(), true, "unused"),
            (flagged.to_owned(), NameEncoding::Utf8Flagged, false)
        );
        assert_eq!(
            decode_entry_name(b"board.gbr", false, "unused"),
            ("board.gbr".to_owned(), NameEncoding::Utf8Unflagged, false)
        );
        assert_eq!(
            decode_entry_name(flagged.as_bytes(), false, "unused"),
            (flagged.to_owned(), NameEncoding::Utf8Unflagged, true)
        );
        // GBK 的“中文”不是合法 UTF-8：取 CP437 解码文本（无论 flag）
        let gbk = [0xD6, 0xD0, 0xCE, 0xC4];
        for flag in [false, true] {
            assert_eq!(
                decode_entry_name(&gbk, flag, "╓╨╬─"),
                ("╓╨╬─".to_owned(), NameEncoding::Cp437, true)
            );
        }
    }

    #[test]
    fn normalize_member_rejects_unsafe_names() {
        for name in [
            "..",
            "../x.gbr",
            "a/../b.gbr",
            "a\\..\\b.gbr",
            "/abs",
            "\\abs",
            "C:x",
            "c:/x.gbr",
            "a\0b",
            ".",
            "./",
        ] {
            assert!(normalize_member(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn normalize_member_cleans_separators() {
        assert_eq!(
            normalize_member("a//./b\\c.gbr").as_deref(),
            Ok("a/b/c.gbr")
        );
        assert_eq!(normalize_member("./board.gbr").as_deref(), Ok("board.gbr"));
        assert_eq!(normalize_member("x/...gbr").as_deref(), Ok("x/...gbr"));
        assert_eq!(normalize_member("1:2.gbr").as_deref(), Ok("1:2.gbr"));
    }

    #[test]
    fn joins_and_resource_forks() {
        assert_eq!(join("", "a.gbr"), "a.gbr");
        assert_eq!(join("pkg.zip!", "a.gbr"), "pkg.zip!/a.gbr");
        assert_eq!(join_raw(b"", b"a"), b"a");
        assert_eq!(join_raw(b"d", b"a"), b"d/a");
        assert!(is_resource_fork("pkg.zip!/__MACOSX/board.gbr"));
        assert!(is_resource_fork("dir/._board.gbr"));
        assert!(is_resource_fork("._board.gbr"));
        assert!(!is_resource_fork("dir/board._gbr"));
        assert!(!is_resource_fork("__MACOSX.gbr"));
        assert_eq!(hex(&[0xD6, 0x0A]), "d60a");
    }
}
