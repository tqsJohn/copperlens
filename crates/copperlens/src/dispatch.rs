//! CLI / MCP 共享分发入口。所有者：TASK-006（替换 TASK-004 的 --version stub）
//!
//! CLI 与 MCP 都经 typed Request 调用同一个 [`execute`]：
//!
//! - CLI：clap 解析（`--help` / `--version` 交给 clap，输出 `copperlens <版本>`）→
//!   `Cli::into_request` → execute → 成功时 `--json` 打印紧凑信封，否则打印缩进信封，退出码 0
//!   （Blocked 也是 0）；失败时 stderr 打印 `error [<code>]: <message>` 与 `hint: <hint>`，`--json`
//!   时 stdout 另打印失败信封，退出码 = `ErrorCode::exit_code()`；clap 的参数错误按 invalid_args
//!   处理（退出码 2）。
//! - MCP：[`DefaultHandler`] = `Request::from_mcp` + execute。

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::Parser;
use copperlens_model::error::ErrorCode;
use copperlens_spec::envelope::{error_json, pretty, success_json, CommandError, CommandOutput};
use copperlens_spec::request::Request;
use copperlens_spec::schema::cli_schema;
use serde_json::{Map, Value};

use crate::cli::{Cli, CliCommand};
use crate::{commands, doctor, mcp};

pub fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let json_requested = args.iter().skip(1).any(|arg| arg == "--json");
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(e) => match e.kind() {
            ErrorKind::DisplayHelp
            | ErrorKind::DisplayVersion
            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => e.exit(),
            _ => {
                return fail(
                    &CommandError::invalid_args(clap_message(&e)),
                    json_requested,
                )
            }
        },
    };
    if matches!(cli.command, CliCommand::Mcp) {
        return mcp::run_stdio();
    }
    let (request, json) = match cli.into_request() {
        Ok(parsed) => parsed,
        Err(e) => return fail(&e, json_requested),
    };
    match execute(&request).and_then(|out| success_json(request.command_name(), out)) {
        Ok(compact) => {
            let text = if json { compact } else { pretty(&compact) };
            if print_line(&text) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(ErrorCode::Internal.exit_code())
            }
        }
        Err(e) => fail(&e, json),
    }
}

/// 按 Request 变体调用命令 handler（CLI 与 MCP 共用）。
pub fn execute(req: &Request) -> Result<CommandOutput, CommandError> {
    match req {
        Request::Inspect(r) => commands::inspect::handle(r),
        Request::Query(r) => commands::query::handle(r),
        Request::Measure(r) => commands::measure::handle(r),
        Request::Render(r) => commands::render::handle(r),
        Request::Audit(r) => commands::audit::handle(r),
        Request::Diff(r) => commands::diff::handle(r),
        Request::Annotate(r) => commands::annotate::handle(r),
        Request::Doctor => doctor::run(),
        Request::Schema => CommandOutput::new(&cli_schema(), Vec::new()),
    }
}

/// MCP tools/call 的默认 handler：`Request::from_mcp` + [`execute`]。
pub struct DefaultHandler;

impl mcp::ToolHandler for DefaultHandler {
    fn call(&self, tool: &str, args: &Map<String, Value>) -> Result<CommandOutput, CommandError> {
        execute(&Request::from_mcp(tool, args)?)
    }
}

/// 报告失败并返回退出码：stderr 两行，`--json` 时 stdout 另打印失败信封。
fn fail(e: &CommandError, json: bool) -> ExitCode {
    eprintln!("error [{}]: {}", e.code.as_str(), e.message);
    eprintln!("hint: {}", e.code.hint());
    if json {
        print_line(&error_json(e));
    }
    ExitCode::from(e.code.exit_code())
}

/// 向 stdout 写一行并 flush；失败（如管道已关闭）时报告到 stderr 并返回 false。
fn print_line(text: &str) -> bool {
    let mut stdout = io::stdout().lock();
    match writeln!(stdout, "{text}").and_then(|()| stdout.flush()) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("error [internal]: cannot write to stdout: {e}");
            false
        }
    }
}

/// clap 错误的第一段（去掉 "error: " 前缀，多行合并为一行），用作 invalid_args 的 message。
fn clap_message(e: &clap::Error) -> String {
    let rendered = e.render().to_string();
    let first = rendered.split("\n\n").next().unwrap_or_default();
    let first = first.strip_prefix("error: ").unwrap_or(first);
    first
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clap_error(argv: &[&str]) -> clap::Error {
        Cli::try_parse_from(argv).unwrap_err()
    }

    #[test]
    fn clap_message_is_one_line_without_usage() {
        let message = clap_message(&clap_error(&["copperlens", "inspect", "--json"]));
        assert_eq!(
            message,
            "the following required arguments were not provided: <INPUTS>..."
        );
        let message = clap_message(&clap_error(&["copperlens", "inspect", "a", "--bogus"]));
        assert_eq!(message, "unexpected argument '--bogus' found");
        let message = clap_message(&clap_error(&[
            "copperlens",
            "render",
            "a",
            "--out",
            "o.png",
            "--side",
            "left",
        ]));
        assert!(
            message.starts_with("invalid value 'left' for '--side <SIDE>'"),
            "{message}"
        );
    }

    #[test]
    fn execute_dispatches_meta_commands() {
        let schema = execute(&Request::Schema).unwrap();
        let text = success_json("schema", schema).unwrap();
        assert!(
            text.starts_with(r#"{"ok":true,"status":"ok","command":"schema""#),
            "{text}"
        );
        let doctor = execute(&Request::Doctor).unwrap();
        assert!(doctor.data.get().contains(r#""i_overlay":"9.3.0""#));
    }
}
