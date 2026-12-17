//! 所有者：TASK-009（L2 / 层识别；TASK-014 追加 inspect 类变体）
//!
//! 层识别与 inspect 诊断码：code 以 "layer_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum LayerCode {}
}
