//! doctor。所有者：TASK-006
//!
//! 报告构建信息：copperlens 版本、构建时从 Cargo.lock 派生的 i_overlay 版本（build.rs）、
//! 支持的 MCP 协议版本、CLI 命令与 MCP 工具名单（均来自 CommandSpec 投影）。
//! 输出不含路径、时间与机器信息，可逐字节复现。

use copperlens_spec::command_spec::all_commands;
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::schema::mcp_tools;
use serde::Serialize;

use crate::mcp::SUPPORTED_PROTOCOL_VERSIONS;

/// 构建时链接的 i_overlay 版本（build.rs 从 Cargo.lock 读取）。
pub const I_OVERLAY_VERSION: &str = env!("COPPERLENS_I_OVERLAY_VERSION");

#[derive(Serialize)]
struct DoctorData {
    version: &'static str,
    i_overlay: &'static str,
    mcp_protocol_versions: &'static [&'static str],
    commands: Vec<&'static str>,
    mcp_tools: Vec<&'static str>,
}

pub fn run() -> Result<CommandOutput, CommandError> {
    let data = DoctorData {
        version: env!("CARGO_PKG_VERSION"),
        i_overlay: I_OVERLAY_VERSION,
        mcp_protocol_versions: &SUPPORTED_PROTOCOL_VERSIONS,
        commands: all_commands().map(|spec| spec.name).collect(),
        mcp_tools: mcp_tools().into_iter().map(|tool| tool.name).collect(),
    };
    CommandOutput::new(&data, Vec::new())
}
