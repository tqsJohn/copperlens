//! 永久返回 unsupported_command。所有者：TASK-006

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::AuditRequest;

/// `copperlens audit` / `pcb_audit` 的执行入口。S1 只登记参数（AC5），永久返回 unsupported_command。
pub fn handle(_req: &AuditRequest) -> Result<CommandOutput, CommandError> {
    Err(CommandError::unsupported("audit"))
}
