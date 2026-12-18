//! 标定探针（开发 / 标定用，不进入 CLI / MCP）：打印每层分阶段成本估计，再不设上限地运行 measure
//! 计时。证书实际工作量由 examples/measure_cert_stats 取，RSS 由外层 `/usr/bin/time -f %M` 取。
//! 所有者：TASK-009
//!
//! 用法：measure_cost_probe [--only copper_area|min_spacing] <file>...，每层一行
//! `PROBE layer=<path> E=… F=… X=… Xc=… Wself=… Wcross=… compose_ticks=… cert_ticks=… compose_bytes=…
//! cert_bytes=…`，最后一行 `RUN ms=… status=…`。

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use copperlens_engine::measure::budget::Limits;
use copperlens_engine::measure::{estimate_layers, run_with_limits};
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{MeasureKind, MeasureRequest};

fn usage() -> ExitCode {
    eprintln!("usage: measure_cost_probe [--only copper_area|min_spacing] <file>...");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let mut only = MeasureKind::ALL.to_vec();
    if args.peek().map(String::as_str) == Some("--only") {
        args.next();
        only = match args.next().as_deref() {
            Some("copper_area") => vec![MeasureKind::CopperArea],
            Some("min_spacing") => vec![MeasureKind::MinSpacing],
            _ => return usage(),
        };
    }
    let inputs: Vec<PathBuf> = args.map(PathBuf::from).collect();
    if inputs.is_empty() {
        return usage();
    }
    let req = MeasureRequest {
        inputs,
        overrides: Vec::new(),
        only,
        layer: Vec::new(),
    };
    let layers = match estimate_layers(&req) {
        Ok(layers) => layers,
        Err(e) => {
            eprintln!("estimate failed: {e:?}");
            return ExitCode::FAILURE;
        }
    };
    for (path, c) in &layers {
        println!(
            "PROBE layer={path} E={} F={} X={} Xc={} Wself={} Wcross={} compose_ticks={} cert_ticks={} compose_bytes={} cert_bytes={}",
            c.edges,
            c.fragments,
            c.crossings,
            c.cert_crossings,
            c.winding_self,
            c.winding_cross,
            c.compose_ticks(),
            c.certificate_ticks(),
            c.compose_bytes(),
            c.certificate_bytes(),
        );
    }
    let start = Instant::now();
    let out = run_with_limits(&req, &Limits::UNBOUNDED);
    let ms = start.elapsed().as_millis();
    let status = match out.map(|out| success_json("measure", out)) {
        Ok(Ok(text)) => status_of(&text),
        Ok(Err(e)) | Err(e) => format!("error:{e:?}"),
    };
    println!("RUN ms={ms} status={status}");
    ExitCode::SUCCESS
}

/// 信封顶层 `"status":"<…>"` 的值（信封字段顺序固定，第一个 status 即顶层）。
fn status_of(text: &str) -> String {
    let key = "\"status\":\"";
    text.find(key)
        .and_then(|i| {
            let rest = &text[i + key.len()..];
            rest.find('"').map(|j| rest[..j].to_owned())
        })
        .unwrap_or_else(|| "unknown".to_owned())
}
