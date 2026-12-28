//! 所有者：TASK-010（Gerber 解析器）
//!
//! Gerber 解析诊断码：code 以 "gerber_" 开头，变体只由所有者任务追加。
//! 使几何不可确定的诊断由解析器登记阻断 `layer:<path>/geometry`；FS / MO 类另登记
//! `file:<path>/format` 或 `file:<path>/units`，IPNEG 或 Allegro 文件头写明 Mode: Negative 时登记
//! `file:<path>/image_polarity`。
//! 数值换算错误复用 CommonCode（decimal_out_of_range 等），不另建码。

crate::diag_codes! {
    pub enum GerberCode {
        /// 文件没有 %FS，不使用默认格式（GS §4.2.2）。
        FsMissing => ("gerber_fs_missing", Error, ["gerber_format"]),
        /// 文件没有 %MO（也没有 G70 / G71），不使用默认单位（GS §4.2.1）。
        MoMissing => ("gerber_mo_missing", Error, ["gerber_units"]),
        /// %FS 不符合文法（缺 L / T、X 与 Y 位数不同、含 D / N 等）。
        FsInvalid => ("gerber_fs_invalid", Error, ["gerber_format"]),
        /// 同一文件出现两条不同的 %FS。
        FsConflict => ("gerber_fs_conflict", Error, ["gerber_format"]),
        /// %MO、G70、G71 给出的单位互相矛盾。
        UnitsConflict => ("gerber_units_conflict", Error, ["gerber_units"]),
        /// %FS 的小数位少于 6（GS §8.2.1.3）。
        FsLowResolution => ("gerber_fs_low_resolution", Info, []),
        /// 增量坐标（%FS 的 I 或 G91）不受支持（GS §8.2.1.2）。
        IncrementalUnsupported => ("gerber_incremental_unsupported", Error, []),
        /// %IPNEG：负片图像的处理方式不明确（GS §8.1.4）；或 Allegro 文件头写明 Mode: Negative 而没有 %IPNEG。
        ImagePolarityNegative => ("gerber_image_polarity_negative", Ambiguous, ["image_polarity"]),
        /// 已弃用的命令取默认值或没有效果，已跳过（GS §8.1）。
        DeprecatedCommand => ("gerber_deprecated_command", Info, []),
        /// 已弃用的图像命令（MI / SF / OF / IR / AS）取非默认值，不做变换。
        DeprecatedNondefault => ("gerber_deprecated_nondefault", Error, []),
        /// 第一段圆弧之前既没有 G74 也没有 G75。
        QuadrantModeMissing => ("gerber_quadrant_mode_missing", Ambiguous, ["arc_mode"]),
        /// G74 的 4 个候选圆心都不满足方向与 ≤ 90° 的要求，或圆弧 D01 缺 I / J（没有默认偏移）。
        ArcCenterUnresolved => ("gerber_arc_center_unresolved", Error, []),
        /// 圆弧起点半径与终点半径之差超过阈值。
        ArcRadiusMismatch => ("gerber_arc_radius_mismatch", Warning, []),
        /// G75 圆弧端点相距不足 1 µm，可能在极小弧与近整圆之间翻转（GS §4.14.2）。
        ArcTinyChord => ("gerber_arc_tiny_chord", Ambiguous, []),
        /// 无 D 码的坐标紧跟在 D01 之后，按 D01 处理（GS §8.3.2）。
        ModalD01 => ("gerber_modal_d01", Info, []),
        /// 无 D 码的坐标出现在 D02 / D03 / Dnn 之后，或带 I / J 的 D01 出现在任何 G01 / G02 / G03 之前，操作未定义。
        OperationMissing => ("gerber_operation_missing", Ambiguous, []),
        /// 当前点的某个坐标轴尚未定义，命令却省略了该轴。
        FirstCoordinateAxisMissing => ("gerber_first_coordinate_axis_missing", Ambiguous, []),
        /// 已撤销的语法变体（G1、G001、D3、合并的 G01…D01、D02M02 等）。
        SyntaxVariant => ("gerber_syntax_variant", Info, []),
        /// 未知命令：告警后跳过（GS §2.12）。
        UnknownCommand => ("gerber_unknown_command", Warning, []),
        /// 坐标数据不合法（位数超过 FS 或含非数字字符）。
        CoordinateInvalid => ("gerber_coordinate_invalid", Error, []),
        /// %AD 不合法（D 码、模板或参数）。
        ApertureInvalid => ("gerber_aperture_invalid", Error, []),
        /// 同一 D 码被重复定义。
        ApertureRedefined => ("gerber_aperture_redefined", Error, []),
        /// region 之外的 flash / draw 使用了未定义的 aperture。
        ApertureUndefined => ("gerber_aperture_undefined", Error, []),
        /// %AM 不合法（原语码、表达式或重复的宏名）。
        MacroInvalid => ("gerber_macro_invalid", Error, []),
        /// region 轮廓未闭合或顶点不足（不阻断，有效性由几何层统一判定）。
        RegionInvalid => ("gerber_region_invalid", Warning, []),
        /// region 内出现 D03。
        RegionFlashInvalid => ("gerber_region_flash_invalid", Error, []),
        /// region 内出现属性命令，已忽略该命令。
        RegionAttributeInvalid => ("gerber_region_attribute_invalid", Warning, []),
        /// 同一属性名同时出现在当前 aperture 字典（TA）与对象字典（TO）中（GS §5.1 要求跨域唯一）；保持现行为：region 与有效属性同名取 TO。
        AttributeDomainConflict => ("gerber_attribute_domain_conflict", Warning, []),
        /// 文件结束时 SR 未关闭，已隐式关闭。
        StepRepeatUnclosed => ("gerber_step_repeat_unclosed", Warning, []),
        /// AB 内出现 SR、region 内出现 SR / AB、AB 未关闭或开关不成对。
        BlockInvalid => ("gerber_block_invalid", Error, []),
        /// %IF 引用外部文件：永不读取。
        IncludeUnsupported => ("gerber_include_unsupported", Error, []),
        /// 属性字段含非法转义或不是 UTF-8，保留原文。
        AttributeInvalid => ("gerber_attribute_invalid", Warning, []),
        /// M02 之后仍有数据，已忽略。
        DataAfterEnd => ("gerber_data_after_end", Warning, []),
        /// 文件没有 M02，可能被截断。
        EndMissing => ("gerber_end_missing", Warning, []),
        /// 用户覆盖参数已生效（与文件声明不同，或消除了歧义）。
        OverrideApplied => ("gerber_override_applied", Info, []),
        /// 被跳过的 word 含坐标、D 码或 G 码：当前点与该层几何无法确定。
        OperationMalformed => ("gerber_operation_malformed", Error, []),
        /// 同一文件同一 code 的诊断超过上限，其余只计数不列出。
        DiagnosticsSuppressed => ("gerber_diagnostics_suppressed", Info, []),
    }
}
