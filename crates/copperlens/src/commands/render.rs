//! pub fn handle。所有者：TASK-006 建 stub，TASK-015 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::RenderRequest;

/// `copperlens render` / `pcb_render` 的执行入口。TASK-015 接入引擎前返回 not_implemented。
pub fn handle(_req: &RenderRequest) -> Result<CommandOutput, CommandError> {
    Err(CommandError::not_implemented("render"))
}
