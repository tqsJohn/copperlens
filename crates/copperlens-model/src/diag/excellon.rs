//! 所有者：TASK-011（Excellon 解析器）
//!
//! Excellon 解析诊断码：code 以 "excellon_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum ExcellonCode {
        /// 单位 / 零省略 / 位数缺少声明而坐标需要它：格式、孔位、槽孔与孔径被阻断，附排序候选（D4 + C3）。
        FormatUndeclared => ("excellon_format_undeclared", Ambiguous, ["excellon_format"]),
        /// 同一格式分量有两个不一致的声明（例如位数后缀 000.000 与 ;FILE_FORMAT=4:4）。
        FormatConflict => ("excellon_format_conflict", Error, ["excellon_format"]),
        /// 坐标无法解码（无小数点坐标的位数超过整数位 + 小数位）：孔位与槽孔被阻断。
        CoordinateInvalid => ("excellon_coordinate_invalid", Error, []),
        /// 选用了从未定义的 tool，该 tool 的孔径被阻断。
        ToolUndefined => ("excellon_tool_undefined", Degraded, []),
        /// 同一 tool 被重复定义，以最后一次定义为准。
        ToolRedefined => ("excellon_tool_redefined", Warning, []),
        /// 孔径小于 0.05 mm 或大于 10 mm：可能是单位或格式错误，不自动换算（PITFALLS E6）。
        ToolDiameterSuspicious => ("excellon_tool_diameter_suspicious", Warning, ["excellon_format"]),
        /// 有坐标却没有选刀（例如用 M00 分段、不换刀的写法）：孔位被阻断。
        ToolChangeMissing => ("excellon_tool_change_missing", Ambiguous, []),
        /// tool 没有任何镀铜信息（由包级合并在文件名规则之后输出）。
        PlatingUnknown => ("excellon_plating_unknown", Info, ["drill_plating"]),
        /// 同一 tool 的镀铜来源不一致。
        PlatingConflict => ("excellon_plating_conflict", Warning, ["drill_plating"]),
        /// 不支持的槽孔 / 路由写法：计数不可信。
        SlotUnsupported => ("excellon_slot_unsupported", Degraded, []),
        /// 未实现的命令（镜像、交换轴、非零 G93、钻孔固定循环）：孔位与槽孔被阻断。
        UnsupportedCommand => ("excellon_unsupported_command", Degraded, []),
        /// 图案或文字命令，不展开的 R 重复码（R0、无 X / Y、尚无孔、槽孔或路由之后、M48 头中、格式不对），或带坐标 / R 而
        /// 无法解析的行：孔数不可信，孔位被阻断。
        HitCountUntrusted => ("excellon_hit_count_untrusted", Degraded, []),
        /// ICI / G91 增量坐标：在文件整数网格上累加后再换算。
        IncrementalMode => ("excellon_incremental_mode", Info, []),
        /// 体中的 M71 / M72 切换单位，此后的坐标按新单位解码。
        UnitSwitch => ("excellon_unit_switch", Warning, []),
        /// XNC 对象属性（; #@! TO.*）不受支持，已忽略：钻孔不带网络 / 元件 / 焊盘属性。
        ObjectAttributeIgnored => ("excellon_object_attribute_ignored", Warning, []),
        /// XNC TA / TO 属性名不符合 Gerber 名称文法：整条注释被忽略，message 不回显名称（QX2-002）。
        AttributeNameInvalid => ("excellon_attribute_name_invalid", Warning, []),
        /// 文件没有 M30 结束命令。
        EndMissing => ("excellon_end_missing", Warning, []),
        /// 无法识别的命令，已忽略。
        UnknownCommand => ("excellon_unknown_command", Warning, []),
        /// 用户覆盖与文件声明不同，以覆盖为准。
        OverrideApplied => ("excellon_override_applied", Info, []),
        /// 同一文件同一 code 的诊断（或未知命令的种类）超过上限，其余只计数不列出。
        DiagnosticsSuppressed => ("excellon_diagnostics_suppressed", Info, []),
        /// 孔数（含 R 展开）超过每文件上限：超出后不再保存孔位，孔位被阻断，孔数仍精确。
        HitBudgetExceeded => ("excellon_hit_budget_exceeded", Degraded, []),
        /// 同一 tool 的 C 孔径与 Allegro Holesize 注释（或两条 Holesize）换算为 nm 后不同：该 tool 孔径被阻断，不取任何一方。
        ToolDiameterConflict => ("excellon_tool_diameter_conflict", Error, []),
        /// 没有选刀的 Allegro 钻孔：M00 分段的孔数与 Holesize Quantity 逐段相等，按顺序推断刀具（推断，非声明）。
        ToolsInferredFromSections => ("excellon_tools_inferred_from_sections", Info, []),
    }
}
