//! 证书计数诊断工具（开发 / 标定用，不进入 CLI / MCP）：对每个文件的每个铜层按 copper_area 的路径
//! load_board → expand_layer → compose_layer → certify_stats，打印证书内部计数、预检的行桶访问预测
//! 与证书耗时。所有者：TASK-007
//!
//! 用法：measure_cert_stats <file>...，每层一行
//! `CERTSTATS file=<f> layer=<path> edges=<E> output_vertices=… samples=… winding_visits=…
//! leaf_checks=… seg_hits=… cross_tests=… work=… predicted_winding_self=… predicted_winding_cross=…
//! cert_ms=…`。

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use copperlens_engine::load::load_board;
use copperlens_engine::measure::budget::{layer_cost, Limits};
use copperlens_engine::measure::certificate::certify_stats;
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
use copperlens_geom::expand::{expand_layer, ExpandBudget};
use copperlens_model::board::LayerContent;

fn main() -> ExitCode {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("usage: measure_cert_stats <file>...");
        return ExitCode::from(2);
    }
    for file in &files {
        let loaded = match load_board(std::slice::from_ref(file), &[]) {
            Ok(loaded) => loaded,
            Err(e) => {
                eprintln!("{}: {e:?}", file.display());
                return ExitCode::FAILURE;
            }
        };
        for layer in &loaded.board.layers {
            if !layer.identity.role.known().is_some_and(|r| r.is_copper()) {
                continue;
            }
            let LayerContent::Gerber(doc) = &layer.content else {
                continue;
            };
            let Some(stream) = doc.geometry.known() else {
                eprintln!("{}: geometry blocked", layer.path);
                continue;
            };
            let expanded = expand_layer(&layer.path, stream, &ExpandBudget::DEFAULT);
            let Some(items) = expanded.items.known() else {
                eprintln!("{}: expansion blocked", layer.path);
                continue;
            };
            let cost = layer_cost(items, true, &Limits::UNBOUNDED);
            let (edges, predicted_self, predicted_cross) =
                (cost.edges, cost.winding_self, cost.winding_cross);
            let composed = compose_layer(
                items,
                &ComposeOptions {
                    layer_path: layer.path.clone(),
                    region_fill: None,
                },
            );
            let Some(shapes) = composed.shapes.known() else {
                eprintln!("{}: compose blocked", layer.path);
                continue;
            };
            let start = Instant::now();
            let (_, s) = certify_stats(items, None, shapes);
            let cert_ms = start.elapsed().as_millis();
            println!(
                "CERTSTATS file={} layer={} edges={edges} output_vertices={} samples={} winding_visits={} leaf_checks={} seg_hits={} cross_tests={} work={} predicted_winding_self={predicted_self} predicted_winding_cross={predicted_cross} cert_ms={cert_ms}",
                file.display(),
                layer.path,
                s.output_vertices,
                s.samples,
                s.winding_visits,
                s.leaf_checks,
                s.seg_hits,
                s.cross_tests,
                s.work(),
            );
        }
    }
    ExitCode::SUCCESS
}
