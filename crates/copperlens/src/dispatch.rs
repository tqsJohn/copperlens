//! CLI / MCP 共享分发入口（stub：只支持 --version / -V）。所有者：TASK-006（替换）

use std::ffi::OsString;
use std::process::ExitCode;

pub fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("copperlens {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("error [not_implemented]: CLI not wired yet");
            ExitCode::from(1)
        }
    }
}
