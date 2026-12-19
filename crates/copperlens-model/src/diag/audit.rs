//! 所有者：TASK-003（audit，S2 一次性预声明）
//!
//! audit 诊断码：code 以 "audit_" 开头；预算超限复用 measure_work_budget_exceeded。
//! 可能同岛的岛对不单设诊断码，由各检查以 uncertain finding（uncertain_reasons 含
//! island_contact_undecided）表达。

crate::diag_codes! {
    pub enum AuditCode {
        /// 检查尚未实现（过渡桩，全部检查落地后由 TASK-016 删除）：该检查的输出为 null。
        CheckNotImplemented => ("audit_check_not_implemented", Degraded, []),
        /// 选择器（铜厚 / 阻焊颜色）的命令行取值与 gbrjob 不一致：采用命令行取值。
        SelectorConflict => ("audit_selector_conflict", Warning, ["copper_weight", "mask_color"]),
        /// gbrjob 中的铜厚 / 阻焊颜色无法映射到选择器取值：按未提供处理。
        SelectorUnrecognized => ("audit_selector_unrecognized", Info, ["copper_weight", "mask_color"]),
        /// 层几何或展开被阻断：依赖该层的检查输出为 null。
        LayerGeometryBlocked => ("audit_layer_geometry_blocked", Degraded, []),
        /// 阻焊层极性不受支持：依赖该层的检查输出为 null。
        MaskPolarityUnsupported => ("audit_mask_polarity_unsupported", Degraded, []),
        /// 丝印层极性不受支持：依赖该层的检查输出为 null。
        LegendPolarityUnsupported => ("audit_legend_polarity_unsupported", Degraded, []),
        /// 孔功能未声明：按可能的孔类别做阈值集合比较，不一致时判 uncertain。
        DrillFunctionUnknown => ("audit_drill_function_unknown", Info, []),
        /// 孔镀铜未知：孔径放量按 0 到最大放量的区间计。
        DrillPlatingUnknown => ("audit_drill_plating_unknown", Info, ["drill_plating"]),
        /// 孔所用 tool 直径未定：依赖孔径的检查输出为 null。
        HoleToolDiameterBlocked => ("audit_hole_tool_diameter_blocked", Degraded, ["excellon_format"]),
        /// 板框（Profile）层不唯一：依赖板框的检查输出为 null。
        ProfileLayerAmbiguous => ("audit_profile_layer_ambiguous", Degraded, ["layer_role"]),
        /// 过短的轮廓不参与酸角检查（记入 coverage_loss）。
        AcidTrapExcluded => ("audit_acid_trap_excluded", Info, []),
    }
}
