//! pub fn handle。所有者：TASK-006 建 stub，TASK-014 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::InspectRequest;

/// `copperlens inspect` / `pcb_inspect` 的执行入口。TASK-014 接入引擎前返回 not_implemented。
pub fn handle(_req: &InspectRequest) -> Result<CommandOutput, CommandError> {
    Err(CommandError::not_implemented("inspect"))
}
