//! 所有者：TASK-008
//!
//! gbrjob 作业文件诊断码：code 以 "gbrjob_" 开头，变体只由所有者任务追加。
//! 数值换算错误复用 CommonCode 的 decimal_syntax_invalid / decimal_out_of_range，不另建码。

crate::diag_codes! {
    pub enum GbrJobCode {
        /// JSON 语法的 job 不是合法 UTF-8 或不是合法 JSON，整个文件无法解释。
        JsonInvalid => ("gbrjob_json_invalid", Error, []),
        /// 键存在但值的类型不符，该字段按未声明处理。
        ValueTypeInvalid => ("gbrjob_value_type_invalid", Warning, []),
        /// job 中的 Path 只在忽略 ASCII 大小写时才与包内文件匹配。
        PathCaseMismatch => ("gbrjob_path_case_mismatch", Warning, []),
        /// job 中的 Path 没有对应的包内文件（或忽略大小写时对应多个）。
        PathMissing => ("gbrjob_path_missing", Warning, []),
        /// 包内的 Gerber / Excellon 文件没有被 job 列出。
        FileUnlisted => ("gbrjob_file_unlisted", Info, []),
        /// 含个人信息的属性（TJ.B_Owner）已替换为 "<redacted>"。
        PiiRedacted => ("gbrjob_pii_redacted", Info, []),
        /// 同一文件同一 code 的诊断超过上限，其余只计数不列出。
        DiagnosticsSuppressed => ("gbrjob_diagnostics_suppressed", Info, []),
    }
}
