//! pub fn handle。所有者：TASK-006 建 stub，TASK-014 接入

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::QueryRequest;

/// `copperlens query` / `pcb_query` 的执行入口，委托 `copperlens_engine::query::run`。
pub fn handle(req: &QueryRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::query::run(req)
}
