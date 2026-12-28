//! 所有者：TASK-016（measure）
//!
//! measure 诊断码：code 以 "measure_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum MeasureCode {
        /// %IPNEG 或 Allegro 文件头写明 Mode: Negative，且没有 image_polarity 覆盖：该层的测量值为 null。
        ImagePolarityNegative => ("measure_image_polarity_negative", Ambiguous, ["image_polarity"]),
        /// 负片层（FilePolarity Negative 或 image_polarity 覆盖为 negative）：S1 不测量。
        NegativeLayerUnsupported => ("measure_negative_layer_unsupported", Degraded, []),
        /// 层几何或展开被阻断：该层的测量值为 null。
        LayerGeometryBlocked => ("measure_layer_geometry_blocked", Degraded, []),
        /// 钻孔格式未定：annular_ring 为 null。
        AnnularDrillFormatBlocked => ("measure_annular_drill_format_blocked", Degraded, ["excellon_format"]),
        /// 镀铜未知的孔单列在 annular_ring.unknown_plating。
        AnnularPlatingUnknown => ("measure_annular_plating_unknown", Info, ["drill_plating"]),
        /// plated 孔在某铜层上没有包含孔心的焊盘。
        HoleWithoutPad => ("measure_hole_without_pad", Warning, []),
        /// 层内有 Clear 极性对象：线宽按光圈直径计，可能被清除部分覆盖。
        WidthClearPolarity => ("measure_width_clear_polarity", Warning, []),
        /// 非圆光圈的 draw 不计入 min_width。
        WidthExcludedDraws => ("measure_width_excluded_draws", Info, []),
        /// 线距改走布尔路径（坐标超出解析范围等）。
        AnalyticRangeFallback => ("measure_analytic_range_fallback", Info, []),
        /// 不足两个互不相连的铜岛，min_spacing 不适用。
        SpacingNotApplicable => ("measure_spacing_not_applicable", Info, []),
        /// 面积证书不成立：该层 copper_area 降级为 empirical。
        AreaCertificateFailed => ("measure_area_certificate_failed", Info, []),
        /// 镀铜或镀铜未知的孔所用 tool 直径未定：annular_ring 为 null。
        AnnularToolDiameterBlocked => ("measure_annular_tool_diameter_blocked", Degraded, []),
        /// 图元对路径无法判定相接（只经圆弧弦接触）且没有确定分开的对：min_spacing 为 null。
        SpacingContactUndecided => ("measure_spacing_contact_undecided", Degraded, []),
        /// measure 工作量预算（合成 / 面积证书预检 / 证书实际工作量 / 线距配对）超出：受影响字段为 null。
        WorkBudgetExceeded => ("measure_work_budget_exceeded", Degraded, []),
    }
}
