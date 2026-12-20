//! pub fn handle。所有者：TASK-006

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::DiffRequest;

/// `copperlens diff` / `pcb_diff` 的执行入口，委托 `copperlens_engine::diff::run`。
pub fn handle(req: &DiffRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::diff::run(req)
}
