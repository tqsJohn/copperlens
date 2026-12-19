//! TASK-007 接线前返回 unsupported_command。所有者：TASK-006

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::AuditRequest;

/// `copperlens audit` / `pcb_audit` 的执行入口。TASK-007 接线前返回 unsupported_command（参数校验已在
/// `Request::build` 生效）。
pub fn handle(_req: &AuditRequest) -> Result<CommandOutput, CommandError> {
    Err(CommandError::unsupported("audit"))
}
