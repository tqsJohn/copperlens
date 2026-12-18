//! ErrorCode（命令级失败与退出码）。所有者：TASK-005
//!
//! 命令没有产生结果时的错误分类（G8 映射的 model 一端）。输入中的问题用诊断表达，
//! 结果被诊断阻断（Blocked）不属于错误，CLI 退出码为 0。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidArgs,
    InputNotFound,
    InputUnreadable,
    ResourceLimit,
    UnsupportedCommand,
    NotImplemented,
    Internal,
}

impl ErrorCode {
    /// 全部错误码（schema 输出 error_codes[] 用）。
    pub const ALL: [ErrorCode; 7] = [
        ErrorCode::InvalidArgs,
        ErrorCode::InputNotFound,
        ErrorCode::InputUnreadable,
        ErrorCode::ResourceLimit,
        ErrorCode::UnsupportedCommand,
        ErrorCode::NotImplemented,
        ErrorCode::Internal,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgs => "invalid_args",
            ErrorCode::InputNotFound => "input_not_found",
            ErrorCode::InputUnreadable => "input_unreadable",
            ErrorCode::ResourceLimit => "resource_limit",
            ErrorCode::UnsupportedCommand => "unsupported_command",
            ErrorCode::NotImplemented => "not_implemented",
            ErrorCode::Internal => "internal",
        }
    }

    /// CLI 退出码：invalid_args 为 2，其余为 1。
    pub const fn exit_code(self) -> u8 {
        match self {
            ErrorCode::InvalidArgs => 2,
            ErrorCode::InputNotFound
            | ErrorCode::InputUnreadable
            | ErrorCode::ResourceLimit
            | ErrorCode::UnsupportedCommand
            | ErrorCode::NotImplemented
            | ErrorCode::Internal => 1,
        }
    }

    /// 给用户的一句英文提示。
    pub const fn hint(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgs => "Check the arguments against `copperlens schema`.",
            ErrorCode::InputNotFound => {
                "Check that every input path exists, or run `copperlens doctor`."
            }
            ErrorCode::InputUnreadable => {
                "Make sure each input is a readable file, directory or zip archive, or run `copperlens doctor`."
            }
            ErrorCode::ResourceLimit => {
                "Reduce the input or narrow the request, or run `copperlens doctor`."
            }
            ErrorCode::UnsupportedCommand => {
                "This command is not supported; run `copperlens schema` to list the available commands."
            }
            ErrorCode::NotImplemented => {
                "This feature is not implemented yet; run `copperlens schema` to see what is available."
            }
            ErrorCode::Internal => {
                "This is a copperlens bug; please report it together with the output of `copperlens doctor`."
            }
        }
    }
}
