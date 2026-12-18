//! 所有者：TASK-005
//!
//! 跨域共用的诊断码（数值换算与 JSON 互操作），code 不带域前缀。

crate::diag_codes! {
    pub enum CommonCode {
        JsonIntegerOutOfRange => ("json_integer_out_of_range", Degraded, []),
        DecimalOutOfRange => ("decimal_out_of_range", Error, []),
        DecimalSyntaxInvalid => ("decimal_syntax_invalid", Error, []),
        ArithmeticOverflow => ("arithmetic_overflow", Error, []),
        /// 响应中的不阻断诊断超过上限，其余未列出（信封兜底）。
        DiagnosticsTruncated => ("diagnostics_truncated", Info, []),
    }
}
