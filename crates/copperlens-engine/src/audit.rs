//! audit。骨架所有者：TASK-003；各子模块由其所有者任务填充。
//!
//! 子模块分工：
//!
//! - [`profile`]（TASK-005）：profile JSON 解析、内置 jlcpcb / pcbway / oshpark、按检查与选择器匹配规则；
//! - [`context`]（TASK-004）：选择器上下文（铜厚、阻焊颜色、板边类型、层数等；CLI 显式值优先，其次
//!   gbrjob）；
//! - [`judge`]（TASK-004）：测量区间与阈值的有理精确比较，给出 pass / fail / uncertain 等判定；
//! - [`budget`]（TASK-006）：audit 的工作量预算，预算超限复用 measure_work_budget_exceeded；
//! - [`prepare`]（TASK-006）：prepared package——选出铜层、阻焊层、丝印层、板框与钻孔并完成合成；
//! - [`mask_gate`] / [`legend_gate`]（TASK-006 桩，B 实现）：阻焊 / 丝印层的极性闸门；
//! - findings / checks 由 TASK-007 自行登记。
//!
//! 计费顺序固定：铜层 → 阻焊（mask）层 → 丝印（legend）层 → 按 AuditCheck 声明顺序执行的检查。

pub mod budget;
pub mod context;
pub mod judge;
pub mod legend_gate;
pub mod mask_gate;
pub mod prepare;
pub mod profile;
