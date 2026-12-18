//! copper_area 证书的性能回归（PERF-006）：长斜线不再让 C4 的候选数随走线数增长，剪枝与分块
//! 不改变证书结论与 d。计数器（[`certify_stats`]）是确定的，代替计时做回归断言。所有者：TASK-006

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::load::load_board;
use copperlens_engine::measure::certificate::{certify, certify_stats};
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
use copperlens_geom::expand::{expand_layer, ExpandBudget, Item};
use copperlens_geom::polygon::ScaledShape;
use copperlens_model::board::LayerContent;
use tempfile::TempDir;

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

/// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
fn copper(body: &str) -> String {
    format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n")
}

/// 闭合矩形 region（nm）。
fn region(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
    format!(
        "G36*\nX{x0}Y{y0}D02*\nX{x1}Y{y0}D01*\nX{x1}Y{y1}D01*\nX{x0}Y{y1}D01*\nX{x0}Y{y0}D01*\nG37*\n"
    )
}

/// 测试内 Gerber 的展开图元与 compose 结果。
fn composed(text: &str) -> (Vec<Item>, Vec<ScaledShape>, u128, u128) {
    let dir = scratch();
    let path = write(dir.path(), "cert.gbr", text);
    let loaded = load_board(&[path], &[]).expect("load");
    let LayerContent::Gerber(doc) = &loaded.board.layers[0].content else {
        panic!("not a Gerber layer");
    };
    let stream = doc.geometry.known().expect("geometry");
    let items = expand_layer("cert.gbr", stream, &ExpandBudget::DEFAULT)
        .items
        .known()
        .expect("items")
        .clone();
    let out = compose_layer(
        &items,
        &ComposeOptions {
            layer_path: "cert.gbr".to_owned(),
            region_fill: None,
        },
    );
    let shapes = out.shapes.known().expect("shapes").clone();
    (items, shapes, out.sliver_plus, out.sliver_minus)
}

const MM: i64 = 1_000_000;

/// 20×20 个 C0.6 flash（1 mm 间距，0..19 mm）之后切到 C0.25，再接 traces。
fn pad_grid(traces: &str) -> String {
    let mut body = String::from("%ADD10C,0.600000*%\n%ADD11C,0.250000*%\nD10*\n");
    for j in 0..20 {
        for i in 0..20 {
            body.push_str(&format!("X{}Y{}D03*\n", i * MM, j * MM));
        }
    }
    body.push_str("D11*\n");
    body.push_str(traces);
    copper(&body)
}

fn trace(from: (i64, i64), to: (i64, i64)) -> String {
    format!("X{}Y{}D02*\nX{}Y{}D01*\n", from.0, from.1, to.0, to.1)
}

/// 焊盘阵列 + 4 条 45° 走线：第 k 条从 (0, 3k mm) 到 (19 − 3k mm, 19 mm)。
fn diag_layer() -> String {
    let traces: String = (0..4)
        .map(|k| trace((0, 3 * k * MM), ((19 - 3 * k) * MM, 19 * MM)))
        .collect();
    pad_grid(&traces)
}

/// 焊盘阵列 + 20 条水平、7 条竖直走线（与 GAP-1 语料同构）。
fn axis_layer() -> String {
    let rows = (0..20).map(|j| trace((0, j * MM), (19 * MM, j * MM)));
    let cols = (0..7).map(|i| trace((3 * i * MM, 0), (3 * i * MM, 19 * MM)));
    pad_grid(&rows.chain(cols).collect::<String>())
}

/// 10 mm Dark → 4 mm Clear → 2 mm Dark 的同心正方形 region。
fn dark_clear_dark() -> String {
    copper(&format!(
        "{}%LPC*%\n{}%LPD*%\n{}",
        region(0, 0, 10 * MM, 10 * MM),
        region(3 * MM, 3 * MM, 7 * MM, 7 * MM),
        region(4 * MM, 4 * MM, 6 * MM, 6 * MM),
    ))
}

/// AM 7 号原语（热焊盘）flash 3 次，前两个相互重叠。
fn thermal_layer() -> String {
    copper(&format!(
        "%AMTHERMAL*7,0,0,2.0,1.0,0.2,0*%\n%ADD11THERMAL*%\nD11*\n{}",
        [(0, 0), (1_500_000, 0), (5 * MM, 0)]
            .iter()
            .map(|(x, y)| format!("X{x}Y{y}D03*\n"))
            .collect::<String>()
    ))
}

fn certify_text(text: &str) -> Option<i64> {
    let (items, shapes, _, _) = composed(text);
    certify(&items, None, &shapes)
}

#[test]
fn certificate_diagonal_seg_hits_bounded() {
    let (items, shapes, _, _) = composed(&diag_layer());
    let (d, stats) = certify_stats(&items, None, &shapes);
    assert!(d.is_some(), "the certificate holds: {stats:?}");
    assert!(stats.output_vertices > 0, "{stats:?}");
    // 改动前：斜线包围盒覆盖全场，平均每个输出顶点命中约 2 + 2·走线数条线段
    assert!(
        stats.seg_hits <= 3 * stats.output_vertices,
        "seg_hits grows with the diagonal count: {stats:?}"
    );
    assert!(
        stats.cross_tests <= stats.output_vertices,
        "cross tests are not pruned: {stats:?}"
    );
}

#[test]
fn certificate_c4_pruning_keeps_result() {
    for text in [diag_layer(), axis_layer()] {
        let (items, shapes, _, _) = composed(&text);
        assert_eq!(
            certify_stats(&items, None, &shapes).0,
            certify(&items, None, &shapes)
        );
    }
}

/// 期望值为 TASK-006 改动前（BASE 8f21741）的 certify 在同一输入上的结果。
#[test]
fn certificate_d_unchanged_on_reference_layers() {
    assert_eq!(certify_text(&diag_layer()), Some(1), "diag_layer");
    assert_eq!(certify_text(&axis_layer()), Some(1), "axis_layer");
    assert_eq!(certify_text(&dark_clear_dark()), Some(0), "dark_clear_dark");
    assert_eq!(certify_text(&thermal_layer()), Some(1), "thermal_layer");
}
