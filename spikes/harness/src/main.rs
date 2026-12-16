//! spike-harness: shared measurement binary for the S-A / S-B / S-C / S-D spikes.

mod canon;
mod e6;
mod engine;
mod runner;
mod sa;
mod sb;
mod sc;
mod sd;
mod trig;

use std::process::ExitCode;

const USAGE: &str = "usage: spike-harness <sa|sa-decide|sb|sb-decide|sc|sc-decide|sd|sd-decide|run-once <case.json>|corpus-hash> [args]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match cmd.as_str() {
        "sa" => sa::run(rest),
        "sa-decide" => sa::decide(rest),
        "sb" => sb::run(rest),
        "sb-decide" => sb::decide(rest),
        "sc" => sc::run(rest),
        "sc-decide" => sc::decide(rest),
        "sd" => sd::run(rest),
        "sd-decide" => sd::decide(rest),
        "run-once" => run_once(rest),
        "corpus-hash" => sa::corpus_hash(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Child process entry: the case file names its spike in the `spike` field.
fn run_once(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: spike-harness run-once <case.json>");
        return ExitCode::from(2);
    };
    let value: serde_json::Value = match std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("run-once: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    match value.get("spike").and_then(|v| v.as_str()) {
        Some("sa") => match serde_json::from_value::<sa::Case>(value) {
            Ok(case) => sa::run_once(case),
            Err(e) => {
                eprintln!("run-once: {path}: {e}");
                ExitCode::from(2)
            }
        },
        other => {
            eprintln!("run-once: unsupported spike {other:?}");
            ExitCode::from(2)
        }
    }
}
