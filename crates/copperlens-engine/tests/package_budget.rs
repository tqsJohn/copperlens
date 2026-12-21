//! 包级预算（SEC-006 / SEC-004）：inspect / query / render 共用一个 `WorkMeter::new(PACKAGE_WEIGHT_MAX)`
//! 跨层计费；inspect / query 逐层展开并释放图元（峰值堆只有一层）；render 的栅格像素预算、PDF 矢量
//! 预算回退、钻孔层预算的 render 域码与 blocked_by id 的可解析性。Gerber 层写入 CARGO_TARGET_TMPDIR 下的临时目录，输入传目录（层 path 为
//! `<目录名>/<文件名>`）。
//! 峰值堆用计数分配器统计，全部用例经 Mutex 串行，避免并行分配混入峰值。所有者：TASK-007

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use copperlens_engine::render::{
    flatten_tolerance_nm, RENDER_PDF_FIGURE_COST, RENDER_PDF_VECTOR_POINTS_MAX,
    RENDER_RASTER_PX_MAX,
};
use copperlens_engine::{inspect, query, render};
use copperlens_geom::flatten::grid_order;
use copperlens_model::nm::Nm;
use copperlens_spec::envelope::{success_json, CommandOutput};
use copperlens_spec::request::{
    BBoxNm, InspectRequest, QueryRequest, RenderFormat, RenderRequest, Side,
};
use serde_json::Value;
use tempfile::TempDir;

/// 统计当前与峰值堆内存的分配器（委托给 System）。
struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: 只在 System 的分配 / 释放前后更新计数，指针与 Layout 原样传给 System。
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: 调用方保证 layout 合法，与 System::alloc 的要求相同。
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = CURRENT.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
            PEAK.fetch_max(now, Ordering::SeqCst);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr 由本分配器（即 System）以同一 layout 分配。
        unsafe { System.dealloc(ptr, layout) };
        CURRENT.fetch_sub(layout.size(), Ordering::SeqCst);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// 运行 f，返回结果与运行期间相对起点的峰值堆增长（字节）。
fn peak_growth<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let baseline = CURRENT.load(Ordering::SeqCst);
    PEAK.store(baseline, Ordering::SeqCst);
    let out = f();
    let growth = PEAK.load(Ordering::SeqCst).saturating_sub(baseline);
    (out, growth)
}

const MIB: usize = 1024 * 1024;
/// %FSLAX46Y46*% + %MOMM*% 下每 mm 的坐标单位数（= nm）。
const MM: i64 = 1_000_000;

fn temp_dir() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

/// 输入为目录 dir 时文件 name 的层 path。
fn rel(dir: &TempDir, name: &str) -> String {
    let base = dir.path().file_name().expect("dir name").to_string_lossy();
    format!("{base}/{name}")
}

fn write(dir: &Path, name: &str, text: &str) {
    fs::write(dir.join(name), text).expect("write test file");
}

/// 4000 条圆原语的宏 H（每次 flash 权重 1 + 4000 = 4001）。
fn heavy_macro() -> String {
    let mut text = String::from("%AMH*\n");
    for _ in 0..4000 {
        text.push_str("1,1,0.01,0,0*\n");
    }
    text.push_str("%\n%ADD10H*%\n");
    text
}

/// 重宏层：宏 H 按 SR nx × ny（步长 step mm）flash；`G04 layer k*` 使各层内容不同（避免 SHA-256 去重）。
fn heavy_layer(k: u32, function: Option<&str>, nx: u32, ny: u32, step: &str) -> String {
    let mut text = String::new();
    if let Some(function) = function {
        writeln!(text, "%TF.FileFunction,{function}*%").expect("write");
    }
    write!(
        text,
        "%FSLAX46Y46*%\n%MOMM*%\nG04 layer {k}*\n{}%SRX{nx}Y{ny}I{step}J{step}*%\nD10*\nX0Y0D03*\n\
         %SR*%\nM02*\n",
        heavy_macro()
    )
    .expect("write");
    text
}

/// heavy-1..3.gbr：每层 44 × 44 次 flash × 4001 = 7_745_936 权重（≤ 单层 8e6），前两层之和
/// 15_491_872 ≤ 16e6，第三层超出包级上限。
fn heavy_dir(functions: [Option<&str>; 3]) -> TempDir {
    let dir = temp_dir();
    for (k, function) in (1..=3).zip(functions) {
        write(
            dir.path(),
            &format!("heavy-{k}.gbr"),
            &heavy_layer(k, function, 44, 44, "0.1"),
        );
    }
    dir
}

/// 8 个层，各为 500 × 500 次圆 flash（每层 250_000 个 Item，约 44 MB）。
fn wide_dir() -> TempDir {
    let dir = temp_dir();
    for k in 1..=8 {
        write(
            dir.path(),
            &format!("wide-{k}.gbr"),
            &format!(
                "%FSLAX46Y46*%\n%MOMM*%\nG04 layer {k}*\n%ADD10C,0.1*%\n%SRX500Y500I0.1J0.1*%\n\
                 D10*\nX0Y0D03*\n%SR*%\nM02*\n"
            ),
        );
    }
    dir
}

fn envelope(command: &str, out: CommandOutput) -> Value {
    let text = success_json(command, out).expect("envelope serializes");
    serde_json::from_str(&text).expect("envelope is JSON")
}

fn inspect_req(dir: &Path) -> InspectRequest {
    InspectRequest {
        inputs: vec![dir.to_path_buf()],
        overrides: Vec::new(),
    }
}

fn query_req(dir: &Path) -> QueryRequest {
    QueryRequest {
        inputs: vec![dir.to_path_buf()],
        overrides: Vec::new(),
        layer: Vec::new(),
        role: Vec::new(),
        bbox: None,
        aperture: Vec::new(),
        tool: Vec::new(),
        net: Vec::new(),
        component: Vec::new(),
        pin: Vec::new(),
        aper_function: Vec::new(),
        limit: 1,
        cursor: None,
    }
}

fn render_req(dir: &Path, out: PathBuf, format: RenderFormat, dpi: u32) -> RenderRequest {
    RenderRequest {
        inputs: vec![dir.to_path_buf()],
        overrides: Vec::new(),
        out,
        format,
        layer: Vec::new(),
        side: Side::Top,
        dpi,
        bbox: None,
        force: false,
    }
}

fn diags_with_code<'v>(envelope: &'v Value, code: &str) -> Vec<&'v Value> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

fn layer<'v>(envelope: &'v Value, path: &str) -> &'v Value {
    envelope["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .find(|l| l["path"] == path)
        .unwrap_or_else(|| panic!("layer {path} in {envelope:#}"))
}

#[test]
fn inspect_package_budget_blocks_third_layer() {
    let _serial = serial();
    let dir = heavy_dir([None, None, None]);
    let out = envelope(
        "inspect",
        inspect::run(&inspect_req(dir.path())).expect("inspect"),
    );

    assert_eq!(out["ok"], true);
    let heavy = |k: u32| rel(&dir, &format!("heavy-{k}.gbr"));
    assert!(!layer(&out, &heavy(1))["bbox_nm"].is_null(), "{out:#}");
    assert!(!layer(&out, &heavy(2))["bbox_nm"].is_null(), "{out:#}");
    assert!(layer(&out, &heavy(3))["bbox_nm"].is_null(), "{out:#}");
    let budget = diags_with_code(&out, "geom_package_budget_exceeded");
    assert_eq!(budget.len(), 1, "{out:#}");
    assert_eq!(budget[0]["spans"][0]["path"], heavy(3).as_str());
}

#[test]
fn query_package_budget_skips_third_layer() {
    let _serial = serial();
    let dir = heavy_dir([None, None, None]);
    let out = envelope("query", query::run(&query_req(dir.path())).expect("query"));

    let skipped = out["data"]["skipped_layers"]
        .as_array()
        .expect("skipped_layers");
    assert_eq!(skipped.len(), 1, "{out:#}");
    let third = rel(&dir, "heavy-3.gbr");
    assert_eq!(skipped[0]["path"], third.as_str());
    let blocked_by = skipped[0]["blocked_by"].as_array().expect("blocked_by");
    assert_eq!(blocked_by.len(), 1, "{out:#}");
    let id = blocked_by[0].as_str().expect("id");
    assert!(
        id.starts_with(&format!("geom_package_budget_exceeded@{third}:")),
        "{id}"
    );
    assert_eq!(
        diags_with_code(&out, "geom_package_budget_exceeded").len(),
        1
    );
    assert_eq!(out["data"]["total"], 2 * 44 * 44);
}

#[test]
fn render_package_budget_skips_last_charged_layer() {
    let _serial = serial();
    // 绘制顺序（top 视角由远及近）：L3 Bot → L2 Inr → L1 Top，heavy-1（CopperTop）最后计费
    let dir = heavy_dir([
        Some("Copper,L1,Top"),
        Some("Copper,L2,Inr"),
        Some("Copper,L3,Bot"),
    ]);
    let out_dir = temp_dir();
    let far = Nm(1_000_000_000_000);
    let req = RenderRequest {
        bbox: Some(BBoxNm {
            x0: far,
            y0: far,
            x1: Nm(far.0 + MM),
            y1: Nm(far.0 + MM),
        }),
        ..render_req(
            dir.path(),
            out_dir.path().join("a.png"),
            RenderFormat::Png,
            72,
        )
    };
    let out = envelope("render", render::run(&req).expect("render"));

    let layers = out["data"]["layers"].as_array().expect("layers");
    let skipped: Vec<&Value> = layers.iter().filter(|l| l["skipped"] == true).collect();
    assert_eq!(skipped.len(), 1, "{out:#}");
    let top = rel(&dir, "heavy-1.gbr");
    assert_eq!(skipped[0]["path"], top.as_str());
    assert_eq!(skipped[0]["role"], "copper_top");
    assert_eq!(layers.last().expect("layer")["path"], top.as_str());
    let id = skipped[0]["blocked_by"][0].as_str().expect("blocked_by id");
    assert!(
        id.starts_with(&format!("geom_package_budget_exceeded@{top}:")),
        "{id}"
    );
}

#[test]
fn inspect_peak_heap_is_one_layer() {
    let _serial = serial();
    let dir = wide_dir();
    let req = inspect_req(dir.path());
    let (out, growth) = peak_growth(|| inspect::run(&req).expect("inspect"));
    let out = envelope("inspect", out);

    // 全部保留时约 8 × 44 MB = 352 MB
    assert!(growth < 128 * MIB, "peak heap growth {growth} bytes");
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 8);
    for layer in layers {
        assert!(!layer["bbox_nm"].is_null(), "{layer:#}");
    }
}

#[test]
fn query_peak_heap_is_one_layer() {
    let _serial = serial();
    let dir = wide_dir();
    let req = query_req(dir.path());
    let (out, growth) = peak_growth(|| query::run(&req).expect("query"));
    let out = envelope("query", out);

    assert!(growth < 128 * MIB, "peak heap growth {growth} bytes");
    assert_eq!(out["data"]["total"], 2_000_000);
    assert_eq!(out["data"]["returned"], 1);
}

/// 10 mm × 10 mm 的 req.bbox（左下角在原点）。
fn bbox_10mm() -> Option<BBoxNm> {
    Some(BBoxNm {
        x0: Nm(0),
        y0: Nm(0),
        x1: Nm(10 * MM),
        y1: Nm(10 * MM),
    })
}

/// 远处 1 mm × 1 mm 的 req.bbox：Gerber 层的图元都不可见。
fn bbox_far() -> Option<BBoxNm> {
    let far = Nm(1_000_000_000_000);
    Some(BBoxNm {
        x0: far,
        y0: far,
        x1: Nm(far.0 + MM),
        y1: Nm(far.0 + MM),
    })
}

/// 能放下 count 次 flash 的 SR 行列数 (nx, ny)。
fn sr_grid(count: u64) -> (u64, u64) {
    let nx = count.isqrt() + 1;
    (nx, count.div_ceil(nx))
}

/// 单层 Gerber：光圈定义 aperture（如 "C,10X5"）按 SR nx × ny（步长 step mm）flash 一次。
fn flash_layer(function: &str, aperture: &str, (nx, ny): (u64, u64), step: &str) -> String {
    format!(
        "%TF.FileFunction,{function}*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10{aperture}*%\n\
         %SRX{nx}Y{ny}I{step}J{step}*%\nD10*\nX0Y0D03*\n%SR*%\nM02*\n"
    )
}

/// 一条诊断的 id（按 code 与首个 span 的 path 查找，恰好一条）。
fn diag_id(envelope: &Value, code: &str, path: &str) -> String {
    let found: Vec<&Value> = diags_with_code(envelope, code)
        .into_iter()
        .filter(|d| d["spans"][0]["path"] == path)
        .collect();
    assert_eq!(found.len(), 1, "{code} for {path} in {envelope:#}");
    found[0]["id"].as_str().expect("id").to_owned()
}

#[test]
fn render_raster_pixel_budget_skips_group_layer() {
    let _serial = serial();
    let dir = temp_dir();
    // 带孔圆光圈（Group）C10X5 @ 2540 dpi：每次 flash 的估计 = 窗口（约 1002²）+ 部件（外圆约
    // 1003²、孔约 503²）；按偏小的 1000² + 1000² + 500² 推出 flash 数，使总量必然超出
    let per_flash = 1000 * 1000 + 1000 * 1000 + 500 * 500;
    let grid = sr_grid(RENDER_RASTER_PX_MAX / per_flash + 1);
    write(
        dir.path(),
        "copper.gbr",
        &flash_layer("Copper,L1,Top", "C,10X5", grid, "0.01"),
    );
    let out_dir = temp_dir();
    let req = render_req(
        dir.path(),
        out_dir.path().join("a.png"),
        RenderFormat::Png,
        2540,
    );
    let out = envelope("render", render::run(&req).expect("render"));

    let path = rel(&dir, "copper.gbr");
    let entry = layer(&out, &path);
    assert_eq!(entry["skipped"], true, "{out:#}");
    let id = diag_id(&out, "render_work_budget_exceeded", &path);
    assert_eq!(entry["blocked_by"], serde_json::json!([id]));
    assert!(!out["data"]["sha256"].is_null(), "{out:#}");
    assert!(out_dir.path().join("a.png").is_file());
}

#[test]
fn pdf_vector_budget_falls_back_to_raster() {
    let _serial = serial();
    let dir = temp_dir();
    // 直径 10 m 的圆 @ 72 dpi：每个 n 点 + FIGURE_COST，圆数刚好超出矢量预算；画布只取 10 mm
    let n = u64::from(grid_order(5_000_000_000, flatten_tolerance_nm(72)).n);
    let circles = RENDER_PDF_VECTOR_POINTS_MAX / (n + RENDER_PDF_FIGURE_COST) + 1;
    write(
        dir.path(),
        "copper.gbr",
        &flash_layer("Copper,L1,Top", "C,10000", sr_grid(circles), "0.01"),
    );
    let out_dir = temp_dir();
    let req = RenderRequest {
        bbox: bbox_10mm(),
        ..render_req(
            dir.path(),
            out_dir.path().join("a.pdf"),
            RenderFormat::Pdf,
            72,
        )
    };
    let out = envelope("render", render::run(&req).expect("render"));

    assert_eq!(out["ok"], true, "{out:#}");
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers[0]["raster_fallback"], true, "{out:#}");
    assert_eq!(layers[0]["skipped"], false);
    assert_eq!(
        diags_with_code(&out, "render_pdf_vector_budget_fallback").len(),
        1
    );
    assert!(!out["data"]["sha256"].is_null(), "{out:#}");
}

/// heavy-1（CopperTop）、heavy-2（CopperBot）与 600_000 孔的钻孔文件：两层 Gerber 用掉
/// 15_491_872 权重，钻孔层超出包级预算。
fn drill_budget_dir() -> TempDir {
    let dir = temp_dir();
    for (k, function) in [(1, "Copper,L1,Top"), (2, "Copper,L2,Bot")] {
        write(
            dir.path(),
            &format!("heavy-{k}.gbr"),
            &heavy_layer(k, Some(function), 44, 44, "0.1"),
        );
    }
    let mut drill = String::from(
        "M48\n;FORMAT={-:-/ absolute / metric / decimal}\n; #@! TF.FileFunction,Plated,1,2,PTH\n\
         FMAT,2\nMETRIC\nT01C0.3\n%\nG90\nG05\nT01\n",
    );
    for k in 0..600_000u32 {
        writeln!(drill, "X{}.0Y{}.0", k % 1000, k / 1000).expect("write");
    }
    drill.push_str("M30\n");
    write(dir.path(), "holes.drl", &drill);
    dir
}

fn drill_budget_req(dir: &Path, out: PathBuf, format: RenderFormat) -> RenderRequest {
    RenderRequest {
        bbox: bbox_far(),
        ..render_req(dir, out, format, 72)
    }
}

#[test]
fn render_drill_budget_uses_render_code() {
    let _serial = serial();
    let dir = drill_budget_dir();
    let out_dir = temp_dir();
    let req = drill_budget_req(dir.path(), out_dir.path().join("a.png"), RenderFormat::Png);
    let out = envelope("render", render::run(&req).expect("render"));

    let drill = rel(&dir, "holes.drl");
    let entry = layer(&out, &drill);
    assert_eq!(entry["role"], "drill", "{out:#}");
    assert_eq!(entry["skipped"], true, "{out:#}");
    let id = diag_id(&out, "render_drill_budget_exceeded", &drill);
    assert_eq!(entry["blocked_by"], serde_json::json!([id]));
    let geom_on_drill = diags_with_code(&out, "geom_package_budget_exceeded")
        .into_iter()
        .filter(|d| d["spans"][0]["path"] == drill.as_str())
        .count();
    assert_eq!(geom_on_drill, 0, "{out:#}");
}

#[test]
fn render_blocked_by_ids_resolve() {
    let _serial = serial();
    let dir = drill_budget_dir();
    let out_dir = temp_dir();
    for (name, format) in [("a.png", RenderFormat::Png), ("a.pdf", RenderFormat::Pdf)] {
        let req = drill_budget_req(dir.path(), out_dir.path().join(name), format);
        let out = envelope("render", render::run(&req).expect("render"));

        let ids: Vec<&Value> = out["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .map(|d| &d["id"])
            .collect();
        let mut blocked = 0;
        for entry in out["data"]["layers"].as_array().expect("layers") {
            for id in entry["blocked_by"].as_array().expect("blocked_by") {
                assert!(ids.contains(&id), "{id} of {entry:#} in {out:#}");
                blocked += 1;
            }
        }
        assert!(blocked >= 1, "{out:#}");
    }
}
