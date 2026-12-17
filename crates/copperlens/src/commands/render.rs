//! pub fn handle。所有者：TASK-006 建 stub，TASK-015 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::RenderRequest;

/// `copperlens render` / `pcb_render` 的执行入口，委托 `copperlens_engine::render::run`。
pub fn handle(req: &RenderRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::render::run(req)
}
