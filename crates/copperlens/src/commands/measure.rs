//! pub fn handle。所有者：TASK-006 建 stub，TASK-016 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::MeasureRequest;

/// `copperlens measure` / `pcb_measure` 的执行入口。TASK-016 接入引擎前返回 not_implemented。
pub fn handle(_req: &MeasureRequest) -> Result<CommandOutput, CommandError> {
    Err(CommandError::not_implemented("measure"))
}
