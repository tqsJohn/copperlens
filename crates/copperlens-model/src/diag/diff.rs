//! 所有者：TASK-006（S3 一次性预声明）
//!
//! diff 诊断码：code 以 "diff_" 开头；预算超限复用 measure_work_budget_exceeded，坐标溢出复用
//! arithmetic_overflow。各变体由 diff 的后续任务发射，本文件只在 TASK-006 登记一次。

crate::diag_codes! {
    pub enum DiffCode {
        /// 两侧的层无法按身份唯一配对：该层对不比较，需用 pair 显式配对。
        LayerPairingAmbiguous => ("diff_layer_pairing_ambiguous", Ambiguous, ["pair"]),
        /// 对象匹配有多个同样好的候选：这些对象作为一个歧义组输出。
        MatchAmbiguous => ("diff_match_ambiguous", Ambiguous, []),
        /// 同一对象的 X2 属性在两侧不一致（键命中但属性冲突）。
        AttrInconsistent => ("diff_attr_inconsistent", Warning, []),
        /// 只有一侧带 X2 对象属性：该层退回按精确几何匹配。
        X2Asymmetric => ("diff_x2_asymmetric", Warning, []),
        /// 两侧整体疑似存在原点偏移：可用 align 平移新版本后重新比较。
        OriginOffsetSuspected => ("diff_origin_offset_suspected", Warning, ["align"]),
        /// 同一坐标上的对象几何或属性不同（同位替换）。
        SameCoordinatesMismatch => ("diff_same_coordinates_mismatch", Info, []),
        /// 层对的铜 XOR 被阻断：该层对的 xor 为 null。
        XorLayerBlocked => ("diff_xor_layer_blocked", Degraded, []),
        /// 层的几何或展开被阻断：该层对的对象比较输出为 null。
        LayerGeometryBlocked => ("diff_layer_geometry_blocked", Degraded, []),
        /// 钻孔池中有文件的孔位被阻断（如格式未定）：该钻孔池的比较输出为 null。
        DrillPoolBlocked => ("diff_drill_pool_blocked", Degraded, ["excellon_format"]),
        /// diff 诊断条数超过保留上限，超出部分只计数。
        DiagnosticsSuppressed => ("diff_diagnostics_suppressed", Info, []),
    }
}
