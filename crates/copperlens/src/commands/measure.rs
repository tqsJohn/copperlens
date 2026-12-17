//! pub fn handle。所有者：TASK-006 建 stub，TASK-016 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::MeasureRequest;

/// `copperlens measure` / `pcb_measure` 的执行入口。
pub fn handle(req: &MeasureRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::measure::run(req)
}
