//! annotate 命令入口，实现在 copperlens_engine::annotate。所有者：TASK-016

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::AnnotateRequest;

/// `copperlens annotate` / `pcb_annotate` 的执行入口。
pub fn handle(req: &AnnotateRequest) -> Result<CommandOutput, CommandError> {
    copperlens_engine::annotate::run(req)
}
