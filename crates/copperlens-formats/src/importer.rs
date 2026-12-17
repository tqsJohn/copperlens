//! Importer trait（sniff + import）。所有者：TASK-008
//!
//! L1 各格式解析器的统一接入点（ARCHITECTURE F2：sniff() + import() → FormatDoc + Diagnostics）。
//! import 直接返回 `(Option<FormatDoc>, Vec<Diagnostic>)` 元组，不另设包装结构；接入一种格式只需
//! `impl Importer for <Format>Importer`，import 委托该格式的 parse。

use copperlens_model::diag::Diagnostic;
use copperlens_model::source::{FileOverride, FormatKind, SourceFile};

/// 一种输入格式的解析器。
///
/// - [`Importer::sniff`] 按内容（不看扩展名）判断字节是否属于本格式，默认委托
///   [`crate::sniff::detect`]，实现方一般不覆盖；
/// - [`Importer::import`] 解析单个文件：`overrides` 由调用方按
///   `FileOverride.file == SourceFile.path` 过滤后传入；返回 `None` 表示整个文件无法解释，
///   原因在诊断中；
/// - 新增格式（IPC-2581 / ODB++）实现本 trait，并在 [`FormatKind`] 增加变体。
pub trait Importer {
    /// 本格式的解析结果。
    type FormatDoc;

    /// 本格式对应的嗅探结果。
    const KIND: FormatKind;

    /// 字节是否属于本格式（按内容判断）。
    fn sniff(bytes: &[u8]) -> bool {
        crate::sniff::detect(bytes) == Some(Self::KIND)
    }

    /// 解析单个文件，返回文档（整个文件无法解释时为 None）与诊断。
    // 签名保持单行，与计划中的契约文本逐字一致（rustfmt 会把超过 100 列的签名折行）
    #[rustfmt::skip]
    fn import(file: &SourceFile, overrides: &[FileOverride]) -> (Option<Self::FormatDoc>, Vec<Diagnostic>);
}
