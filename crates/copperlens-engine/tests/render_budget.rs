//! render 预算按真实工作量计（SEC2-002 / SEC2-003 / SEC2-004 / PERF2-008）：全部栅格化图元按像素
//! 窗口计入栅格预算、Group 按部件计、PDF 矢量预算按展平路径点数计且由近及远计费；合法 fixture 包
//! 不触发预算。输入都在测试内生成，写入 CARGO_TARGET_TMPDIR 下的临时目录。所有者：TASK-005

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::render::{
    self, flatten_tolerance_nm, RENDER_PDF_FIGURE_COST, RENDER_PDF_VECTOR_POINTS_MAX,
    RENDER_RASTER_PX_MAX,
};
use copperlens_geom::flatten::grid_order;
use copperlens_model::nm::Nm;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{BBoxNm, RenderFormat, RenderRequest, Side};
use serde_json::Value;
use tempfile::TempDir;

/// 每 mm 的 nm 数，也是 %FSLAX46Y46*% + %MOMM*% 下每 mm 的坐标单位数。
const MM: i64 = 1_000_000;

fn temp_dir() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// 单层 Gerber：可选的宏定义 + 光圈 aperture（如 "C,100"）按 SR nx × ny（步长 step mm）flash 一次。
fn flash_layer(
    function: &str,
    defs: &str,
    aperture: &str,
    (nx, ny): (u64, u64),
    step: &str,
) -> String {
    format!(
        "%TF.FileFunction,{function}*%\n%FSLAX46Y46*%\n%MOMM*%\n{defs}%ADD10{aperture}*%\n\
         %SRX{nx}Y{ny}I{step}J{step}*%\nD10*\nX0Y0D03*\n%SR*%\nM02*\n"
    )
}

/// 能放下 count 次 flash 的 SR 行列数 (nx, ny)。
fn sr_grid(count: u64) -> (u64, u64) {
    let nx = count.isqrt() + 1;
    (nx, count.div_ceil(nx))
}

fn request(inputs: Vec<PathBuf>, out: PathBuf, format: RenderFormat, dpi: u32) -> RenderRequest {
    RenderRequest {
        inputs,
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

/// 10 mm × 10 mm 的 req.bbox（左下角在原点）。
fn bbox_10mm() -> Option<BBoxNm> {
    Some(BBoxNm {
        x0: Nm(0),
        y0: Nm(0),
        x1: Nm(10 * MM),
        y1: Nm(10 * MM),
    })
}

fn render_json(req: &RenderRequest) -> Value {
    let out = render::run(req).expect("render");
    let text = success_json("render", out).expect("envelope serializes");
    serde_json::from_str(&text).expect("envelope is JSON")
}

fn codes(envelope: &Value) -> Vec<&str> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

fn count_code(envelope: &Value, code: &str) -> usize {
    codes(envelope).iter().filter(|c| **c == code).count()
}

fn layer_with_role<'v>(envelope: &'v Value, role: &str) -> &'v Value {
    envelope["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .find(|l| l["role"] == role)
        .unwrap_or_else(|| panic!("layer {role} in {envelope:#}"))
}

/// 直径 diameter_nm 的圆在 dpi 下的展平点数 + 每个图形的固定成本。
fn circle_vector_cost(diameter_nm: i64, dpi: u32) -> u64 {
    u64::from(grid_order((diameter_nm + 1) / 2, flatten_tolerance_nm(dpi)).n)
        + RENDER_PDF_FIGURE_COST
}

#[test]
fn large_circles_exceed_raster_budget() {
    // SEC2-002：C100 @ 254 dpi 每个圆的像素窗口约 1000²，权重却只有 1
    let n = (RENDER_RASTER_PX_MAX / 1_000_000).isqrt() + 2;
    let dir = temp_dir();
    let input = write(
        dir.path(),
        "copper.gbr",
        &flash_layer("Copper,L1,Top", "", "C,100", (n, n), "0.1"),
    );
    let out_path = dir.path().join("a.png");
    let out = render_json(&request(
        vec![input],
        out_path.clone(),
        RenderFormat::Png,
        254,
    ));

    assert_eq!(out["ok"], true, "{out:#}");
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers[0]["skipped"], true, "{out:#}");
    assert_eq!(
        count_code(&out, "render_work_budget_exceeded"),
        1,
        "{out:#}"
    );
    assert!(!out["data"]["sha256"].is_null(), "{out:#}");
    assert!(out_path.is_file());
}

#[test]
fn group_parts_are_charged_per_part() {
    // SEC2-003：宏含 4000 个直径 100 mm 的圆，SR 8 × 8；按窗口计只有 64 × 约 1e6，按部件计每次
    // flash 约 4000 × 1e6
    let mut defs = String::from("%AMBIG*\n");
    for _ in 0..4000 {
        defs.push_str("1,1,100,0,0*\n");
    }
    defs.push_str("%\n");
    let dir = temp_dir();
    let input = write(
        dir.path(),
        "copper.gbr",
        &flash_layer("Copper,L1,Top", &defs, "BIG", (8, 8), "0.1"),
    );
    let out_path = dir.path().join("a.png");
    let out = render_json(&request(
        vec![input],
        out_path.clone(),
        RenderFormat::Png,
        254,
    ));

    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers[0]["skipped"], true, "{out:#}");
    assert_eq!(
        count_code(&out, "render_work_budget_exceeded"),
        1,
        "{out:#}"
    );
    assert!(out_path.is_file());
}

#[test]
fn pdf_points_budget_falls_back_for_dense_circles() {
    // SEC2-004：C100 @ 2400 dpi 每个圆 512 点；圆数同时超出矢量预算与（10 mm 画布上的）栅格预算，
    // 该层在写内容流与栅格化之前被处理
    let canvas_px = 945 * 945;
    let circles = (RENDER_PDF_VECTOR_POINTS_MAX / circle_vector_cost(100 * MM, 2400) + 1)
        .max(RENDER_RASTER_PX_MAX / canvas_px + 1);
    let dir = temp_dir();
    let input = write(
        dir.path(),
        "copper.gbr",
        &flash_layer("Copper,L1,Top", "", "C,100", sr_grid(circles), "0.001"),
    );
    let req = RenderRequest {
        bbox: bbox_10mm(),
        ..request(
            vec![input],
            dir.path().join("a.pdf"),
            RenderFormat::Pdf,
            2400,
        )
    };
    let out = render_json(&req);

    assert_eq!(out["ok"], true, "{out:#}");
    assert_eq!(out["data"]["width_px"], 945, "{out:#}");
    let first = &out["data"]["layers"][0];
    assert!(
        first["raster_fallback"] == true || first["skipped"] == true,
        "{out:#}"
    );
    assert!(
        count_code(&out, "render_pdf_vector_budget_fallback")
            + count_code(&out, "render_work_budget_exceeded")
            >= 1,
        "{out:#}"
    );
    assert!(!out["data"]["sha256"].is_null(), "{out:#}");
}

#[test]
fn pdf_near_layer_keeps_vector() {
    // PERF2-008：两层各约 0.6 倍矢量预算；top 视角下 copper_top 最近，先计费、保留矢量
    let per_layer = RENDER_PDF_VECTOR_POINTS_MAX * 3 / 5 / circle_vector_cost(10_000 * MM, 72);
    let dir = temp_dir();
    let mut inputs = Vec::new();
    for (name, function) in [("top.gbr", "Copper,L1,Top"), ("bot.gbr", "Copper,L2,Bot")] {
        inputs.push(write(
            dir.path(),
            name,
            &flash_layer(function, "", "C,10000", sr_grid(per_layer), "0.01"),
        ));
    }
    let req = RenderRequest {
        bbox: bbox_10mm(),
        ..request(inputs, dir.path().join("a.pdf"), RenderFormat::Pdf, 72)
    };
    let out = render_json(&req);

    assert_eq!(out["ok"], true, "{out:#}");
    assert_eq!(
        layer_with_role(&out, "copper_top")["raster_fallback"],
        false,
        "{out:#}"
    );
    assert_eq!(
        layer_with_role(&out, "copper_bottom")["raster_fallback"],
        true,
        "{out:#}"
    );
    assert_eq!(
        count_code(&out, "render_pdf_vector_budget_fallback"),
        1,
        "{out:#}"
    );
}

/// render_canvas_too_large 消息中 "at most <n> dpi fits" 的 n。
fn max_dpi(envelope: &Value) -> Option<u32> {
    let diag = envelope["diagnostics"]
        .as_array()?
        .iter()
        .find(|d| d["code"] == "render_canvas_too_large")?;
    let message = diag["message"].as_str()?;
    let rest = &message[message.find("at most ")? + "at most ".len()..];
    rest.split(' ').next()?.parse().ok()
}

#[test]
fn fixture_packages_stay_within_render_budgets() {
    let out_dir = temp_dir();
    let mut report = String::new();
    for package in ["eagle-style", "kicad-style", "altium-style"] {
        let input = fixtures().join("generated/packages").join(package);
        for (format, ext) in [(RenderFormat::Png, "png"), (RenderFormat::Pdf, "pdf")] {
            let mut dpi = 1200;
            let out = loop {
                let path = out_dir.path().join(format!("{package}-{dpi}.{ext}"));
                let out = render_json(&request(vec![input.clone()], path, format, dpi));
                match max_dpi(&out) {
                    Some(fits) if fits > 0 && fits < dpi => dpi = fits,
                    _ => break out,
                }
            };
            writeln!(report, "{package} {ext} @ {dpi} dpi: {:?}", codes(&out)).expect("write");
            assert_eq!(out["ok"], true, "{out:#}");
            for code in [
                "render_work_budget_exceeded",
                "render_pdf_vector_budget_fallback",
                "render_canvas_too_large",
            ] {
                assert_eq!(
                    count_code(&out, code),
                    0,
                    "{package} {ext} @ {dpi}: {out:#}"
                );
            }
        }
    }
    eprintln!("{report}");
}
