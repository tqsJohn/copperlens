//! pub fn handle。所有者：TASK-006 建 stub，TASK-014 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::InspectRequest;

/// `copperlens inspect` / `pcb_inspect` 的执行入口，委托 `copperlens_engine::inspect::run`。
pub fn handle(req: &InspectRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::inspect::run(req)
}
