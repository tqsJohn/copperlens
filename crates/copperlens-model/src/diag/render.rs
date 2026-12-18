//! 所有者：TASK-015（render）
//!
//! render 诊断码：code 以 "render_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum RenderCode {
        /// 画布像素尺寸超出上限：不写输出文件。
        CanvasTooLarge => ("render_canvas_too_large", Degraded, []),
        /// PDF 中某层的蒙版嵌套深度超出预算：该层改为嵌入栅格。
        PdfRasterFallback => ("render_pdf_raster_fallback", Info, []),
        /// 层被阻断（几何、图像极性、展开结果或钻孔孔位未知）：不绘制该层。
        LayerSkipped => ("render_layer_skipped", Warning, []),
        /// 极性为 Negative 的层按原样绘制（S1 不做负片反相）。
        NegativeLayerAsDrawn => ("render_negative_layer_as_drawn", Info, []),
        /// 输出文件写入失败。
        OutputWriteFailed => ("render_output_write_failed", Degraded, []),
        /// 图元栅格化的像素工作量超出命令的栅格预算：不绘制该层。
        WorkBudgetExceeded => ("render_work_budget_exceeded", Degraded, []),
        /// PDF 的矢量成本（展平路径点数）超出每份文档的预算：该层改为嵌入栅格。
        PdfVectorBudgetFallback => ("render_pdf_vector_budget_fallback", Info, []),
        /// 钻孔层转为图元的权重超出命令的包级预算：不绘制该层。
        DrillBudgetExceeded => ("render_drill_budget_exceeded", Degraded, []),
    }
}
