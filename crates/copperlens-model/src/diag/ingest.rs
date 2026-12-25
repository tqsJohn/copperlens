//! 所有者：TASK-008
//!
//! ingest（输入收集）诊断码：code 以 "ingest_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum IngestCode {
        /// `__MACOSX/` 下或 basename 以 `._` 开头的资源分叉文件，已跳过。
        ResourceForkSkipped => ("ingest_resource_fork_skipped", Info, []),
        /// zip 符号链接成员或目录内的符号链接，不跟随，已跳过。
        SymlinkSkipped => ("ingest_symlink_skipped", Warning, []),
        /// 文件名不是声明过的 UTF-8，解码方式是猜测的（message 含原始字节十六进制）。
        NameEncodingGuessed => ("ingest_name_encoding_guessed", Warning, []),
        /// 内容（SHA-256）与排序更靠前的文件相同，已丢弃（message 含保留者 path）。
        DuplicateContent => ("ingest_duplicate_content", Info, []),
        /// 按内容无法识别格式，文件保留但 format 为 null。
        UnrecognizedFile => ("ingest_unrecognized_file", Info, []),
        /// 可能漏读的钻孔文件：格式无法识别而像钻孔、跳过的符号链接或 Gerber 格式的钻孔层，其中的孔没有计入
        /// 孔数（message 含判定依据）。
        SuspectedDrill => ("ingest_suspected_drill", Warning, []),
    }
}
