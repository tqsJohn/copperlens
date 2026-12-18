//! 所有者：TASK-012（L3 展开；TASK-013 追加几何变体）
//!
//! L3 展开与几何诊断码：code 以 "geom_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum GeomCode {
        /// 图元数、访问对象数或展开权重超过 ExpandBudget（max_items / max_weight）：立即停止，
        /// 该层图元被阻断。
        ExpandBudgetExceeded => ("geom_expand_budget_exceeded", Degraded, []),
        /// 块 aperture 嵌套深度超过 ExpandBudget::max_block_depth。
        BlockDepthExceeded => ("geom_block_depth_exceeded", Degraded, []),
        /// 宏表达式或宏原语几何的 i128 运算溢出。
        MacroOverflow => ("geom_macro_overflow", Error, []),
        /// 宏表达式除以零。
        MacroDivZero => ("geom_macro_div_zero", Error, []),
        /// 宏表达式引用了未定义的变量，按 0 求值（GS §4.5.4.2）。
        MacroUndefinedVar => ("geom_macro_undefined_var", Warning, []),
        /// 宏表达式嵌套深度超过 ExpandBudget::max_macro_expr_depth。
        MacroExprTooDeep => ("geom_macro_expr_too_deep", Degraded, []),
        /// 宏原语无法展开：moiré、未知编号、参数个数或取值不合法。
        UnsupportedPrimitive => ("geom_unsupported_primitive", Error, []),
        /// draw 使用的 aperture 不能描绘：只支持实心圆光圈的直线与圆弧、实心矩形光圈的直线。
        DrawApertureUnsupported => ("geom_draw_aperture_unsupported", Error, []),
        /// flash 的 aperture 尺寸为零，不产生图元。
        ZeroSizeAperture => ("geom_zero_size_aperture", Info, []),
        /// 标准光圈使用了已弃用的矩形孔（孔不随光圈旋转）。
        DeprecatedRectHole => ("geom_deprecated_rect_hole", Info, []),
        /// 整数三角运算溢出（角度的分母过大）。
        TrigOverflow => ("geom_trig_overflow", Error, []),
        /// 对象引用了未定义的 D 码，或宏 aperture 引用了未定义的宏模板。
        ApertureUndefined => ("geom_aperture_undefined", Error, []),
        /// 多边形坐标超出布尔引擎的安全范围（S-C 预检）：不调用布尔引擎，该层铜面积被阻断。
        PrecheckOutOfRange => ("geom_precheck_out_of_range", Degraded, []),
        /// region 的面积随填充规则（nonzero / evenodd）不同，需要 region_fill。
        RegionFillAmbiguous => ("geom_region_fill_ambiguous", Ambiguous, ["region_fill"]),
        /// region 轮廓无效（退化或未闭合），需要 region_fill。
        RegionInvalid => ("geom_region_invalid", Error, ["region_fill"]),
        /// 宽度为零的描绘没有面积，不参与铜面积合成。
        ZeroWidthStroke => ("geom_zero_width_stroke", Info, []),
        /// 圆弧离散到网格上限仍超过弦高容差，实际弦高计入面积区间。
        FlattenCapped => ("geom_flatten_capped", Info, []),
        /// 面积的 i128 运算溢出，该层铜面积被阻断。
        AreaOverflow => ("geom_area_overflow", Degraded, []),
        /// 布尔引擎内部 panic（已隔离），该层铜面积被阻断。
        BooleanPanicked => ("geom_boolean_panicked", Degraded, []),
        /// 本命令的包级展开权重计数器 WorkMeter 耗尽：立即停止，该层及之后被计费的层的图元被阻断。
        PackageBudgetExceeded => ("geom_package_budget_exceeded", Degraded, []),
        /// 宏模板的原语数超过 MACRO_PRIMITIVES_MAX：不求值，用到它的层的图元被阻断。
        MacroTooLarge => ("geom_macro_too_large", Degraded, []),
    }
}
