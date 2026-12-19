//! audit 命令入口，实现在 copperlens_engine::audit。所有者：TASK-007

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::AuditRequest;

/// `copperlens audit` / `pcb_audit` 的执行入口。
pub fn handle(req: &AuditRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::audit::run(req)
}
