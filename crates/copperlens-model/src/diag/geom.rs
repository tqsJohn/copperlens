//! 所有者：TASK-012（L3 展开；TASK-013 追加几何变体）
//!
//! L3 展开与几何诊断码：code 以 "geom_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum GeomCode {
        /// 展开后的图元数或访问的对象数超过 ExpandBudget::max_items：立即停止，该层图元被阻断。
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
    }
}
