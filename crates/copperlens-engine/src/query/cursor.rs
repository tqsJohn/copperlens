//! 不透明游标 `"c1.<offset：16 位十六进制>.<查询指纹：16 位十六进制>"`。
//!
//! 指纹 = SHA-256(规范化查询) 的前 8 字节：输入文件（path 与 sha256，按 path 排序）、覆盖参数
//! （排序）、layer、role、bbox、aperture、tool（均为去重排序后的规范值），不含 limit 与游标本身；
//! X2 过滤（net / component / pin / aper_function）任一非空时才在其后追加 "x2" 与四组值，全空时不写入
//! 任何字节，所以改动前发出的游标继续有效。输入文件或过滤条件变化后旧游标被拒绝，而不是续读出不一致
//! 的结果。编码、解码与哈希辅助函数供 diff 分页复用（diff 用自己的指纹前缀串）。

use copperlens_model::board::BoardModel;
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::CommandError;
use sha2::{Digest, Sha256};

use super::Filter;

const VERSION: &str = "c1";

/// 解码后的游标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub offset: u64,
    pub fingerprint: String,
}

pub(crate) fn encode(offset: u64, fingerprint: &str) -> String {
    format!("{VERSION}.{offset:016x}.{fingerprint}")
}

/// 解码失败 → invalid_args（与指纹不符同一条消息）。
pub(crate) fn decode(text: &str) -> Result<Cursor, CommandError> {
    let mut parts = text.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(VERSION), Some(offset), Some(fingerprint), None)
            if is_hex16(offset) && is_hex16(fingerprint) =>
        {
            let offset = u64::from_str_radix(offset, 16).map_err(|_| mismatch())?;
            Ok(Cursor {
                offset,
                fingerprint: fingerprint.to_owned(),
            })
        }
        _ => Err(mismatch()),
    }
}

pub(crate) fn mismatch() -> CommandError {
    CommandError::invalid_args("cursor does not match this query")
}

fn is_hex16(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 查询指纹（16 位小写十六进制）。
pub(super) fn query_fingerprint(
    board: &BoardModel,
    overrides: &[FileOverride],
    filter: &Filter,
) -> String {
    let mut hasher = Sha256::new();
    put_str(&mut hasher, "copperlens-query-fingerprint-v1");

    put_len(&mut hasher, board.files.len());
    for file in &board.files {
        put_str(&mut hasher, &file.path);
        put_str(&mut hasher, &file.sha256_hex);
    }

    let mut overrides: Vec<(&str, &str, &str)> = overrides
        .iter()
        .map(|o| (o.file.as_str(), o.arg.as_str(), o.value.as_str()))
        .collect();
    overrides.sort_unstable();
    put_len(&mut hasher, overrides.len());
    for (file, arg, value) in overrides {
        put_str(&mut hasher, file);
        put_str(&mut hasher, arg);
        put_str(&mut hasher, value);
    }

    put_len(&mut hasher, filter.layer.len());
    for layer in &filter.layer {
        put_str(&mut hasher, layer);
    }
    put_len(&mut hasher, filter.role.len());
    for role in &filter.role {
        put_str(&mut hasher, role.as_str());
    }
    match filter.bbox {
        None => hasher.update([0u8]),
        Some(bbox) => {
            hasher.update([1u8]);
            for v in [bbox.min.x, bbox.min.y, bbox.max.x, bbox.max.y] {
                hasher.update(v.0.to_le_bytes());
            }
        }
    }
    for codes in [&filter.aperture, &filter.tool] {
        put_len(&mut hasher, codes.len());
        for code in codes {
            hasher.update(code.to_le_bytes());
        }
    }
    // 全空时不写入任何字节：指纹与改动前相同
    if filter.filters_x2() {
        put_str(&mut hasher, "x2");
        for set in [
            &filter.net,
            &filter.component,
            &filter.pin,
            &filter.aper_function,
        ] {
            put_len(&mut hasher, set.len());
            for v in set {
                put_str(&mut hasher, v);
            }
        }
    }

    hasher.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 长度前缀（u64 小端），使拼接无歧义。
pub(crate) fn put_len(hasher: &mut Sha256, len: usize) {
    hasher.update((len as u64).to_le_bytes());
}

pub(crate) fn put_str(hasher: &mut Sha256, text: &str) {
    put_len(hasher, text.len());
    hasher.update(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn encode_decode_round_trip_and_rejects_malformed() {
        let text = encode(7, "0123456789abcdef");
        assert_eq!(text, "c1.0000000000000007.0123456789abcdef");
        let cursor = decode(&text).unwrap();
        assert_eq!(cursor.offset, 7);
        assert_eq!(cursor.fingerprint, "0123456789abcdef");
        for bad in [
            "",
            "c1",
            "c2.0000000000000007.0123456789abcdef",
            "c1.7.0123456789abcdef",
            "c1.0000000000000007.0123456789ABCDEF",
            "c1.0000000000000007.0123456789abcdef.x",
            "c1.000000000000000g.0123456789abcdef",
        ] {
            let err = decode(bad).unwrap_err();
            assert_eq!(err.message, "cursor does not match this query", "{bad}");
        }
    }
}
