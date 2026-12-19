//! annotate 端到端：标记颜色（CIS fail / uncertain）、markers 的整数像素换算与 bottom 镜像、无 finding
//! 时图像与 render 相同、信封与 image 的展平容差、PDF 确定性、标记层参与栅格预算、双跑逐字节一致。
//! Gerber 与 profile 都在测试内生成（tempdir）；铜层构造照抄 tests/audit_copper_spacing.rs。
//! 所有者：TASK-016

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::annotate::run;
use copperlens_engine::render::{self, RENDER_RASTER_PX_MAX};
use copperlens_model::nm::Nm;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{
    AnnotateRequest, AuditCheck, AuditParams, BBoxNm, RenderFormat, RenderRequest, Side,
};
use serde_json::Value;
use tempfile::TempDir;
use tiny_skia::Pixmap;

/// 每英寸 nm 数。
const NM_PER_INCH: i128 = 25_400_000;
/// 标记圆环半径（像素），与 render::overlay::MARKER_RADIUS_PX 相同。
const MARKER_RADIUS_PX: i64 = 12;
/// 标记的像素包围盒半边长：半径 + ⌈线宽 / 2⌉ = 12 + 2。
const MARKER_REACH_PX: i64 = 14;
const FAIL_RGB: [u8; 3] = [229, 53, 44];
const UNCERTAIN_RGB: [u8; 3] = [241, 145, 86];
const MM: i64 = 1_000_000;

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

/// 顶层铜 Gerber（4.6 格式，坐标即 nm）。
fn copper(body: &str) -> String {
    format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n")
}

/// 远处的 Clear 矩形 region（不碰任何铜）：只为让该层走布尔路径。
const FAR_CLEAR: &str = "%LPC*%\nG36*\nX10000000Y10000000D02*\nX10100000Y10000000D01*\n\
    X10100000Y10100000D01*\nX10000000Y10100000D01*\nX10000000Y10000000D01*\nG37*\n";

/// A、B 真实重叠约 40 nm 但内接多边形分开（possible 同岛 → uncertain）；C 与 A 相距 0.6 mm（阈值
/// 1 mm 下 fail）。
fn fail_and_uncertain_body() -> String {
    format!("%ADD10C,2.6*%\nD10*\nX0Y0D03*\nX2599764Y31906D03*\nX-3200000Y0D03*\n{FAR_CLEAR}")
}

/// 两个 C0.5 圆，间隙 gap（nm）。
fn two_circles(gap: i64) -> String {
    format!("%ADD10C,0.5*%\nD10*\nX0Y0D03*\nX{}Y0D03*\n", 500_000 + gap)
}

/// copper_spacing 的单规则 profile。
fn profile(dir: &Path, threshold: &str) -> PathBuf {
    write(
        dir,
        "profile.json",
        &format!(
            r#"{{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{{"check":"copper_spacing","when":{{}},"threshold":"{threshold}"}}]}}"#
        ),
    )
}

fn params(inputs: Vec<PathBuf>, profile_file: PathBuf) -> AuditParams {
    AuditParams {
        inputs,
        overrides: Vec::new(),
        profile: None,
        profile_file: Some(profile_file),
        copper_weight: None,
        mask_color: None,
        edge_type: None,
        checks: vec![AuditCheck::CopperSpacing],
        layer: Vec::new(),
    }
}

fn format_of(out: &Path) -> RenderFormat {
    match out.extension().and_then(|e| e.to_str()) {
        Some("pdf") => RenderFormat::Pdf,
        _ => RenderFormat::Png,
    }
}

fn annotate_request(params: AuditParams, out: PathBuf, side: Side, dpi: u32) -> AnnotateRequest {
    AnnotateRequest {
        params,
        format: format_of(&out),
        out,
        side,
        dpi,
        bbox: None,
        force: false,
    }
}

/// 与 annotate 底图同参数的 render 请求。
fn render_request(req: &AnnotateRequest, out: PathBuf) -> RenderRequest {
    RenderRequest {
        inputs: req.params.inputs.clone(),
        overrides: Vec::new(),
        format: format_of(&out),
        out,
        layer: Vec::new(),
        side: req.side,
        dpi: req.dpi,
        bbox: req.bbox,
        force: false,
    }
}

fn annotate_text(req: &AnnotateRequest) -> String {
    success_json("annotate", run(req).expect("annotate runs")).expect("envelope serializes")
}

/// annotate 的输出；断言没有 internal / unsupported_command。
fn annotate_json(req: &AnnotateRequest) -> Value {
    let out: Value = serde_json::from_str(&annotate_text(req)).expect("valid JSON");
    assert_eq!(out["ok"], true, "{out:#}");
    assert!(
        out["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["code"] != "internal" && d["code"] != "unsupported_command"),
        "{out:#}"
    );
    out
}

fn render_json(req: &RenderRequest) -> Value {
    let text = success_json("render", render::run(req).expect("render runs"))
        .expect("envelope serializes");
    serde_json::from_str(&text).expect("valid JSON")
}

fn markers(out: &Value) -> &Vec<Value> {
    out["data"]["markers"].as_array().expect("markers")
}

/// verdict 为 v 的唯一标记。
fn marker<'v>(out: &'v Value, verdict: &str) -> &'v Value {
    let found: Vec<&Value> = markers(out)
        .iter()
        .filter(|m| m["verdict"] == verdict)
        .collect();
    assert_eq!(found.len(), 1, "{out:#}");
    found[0]
}

fn px(m: &Value) -> (i64, i64) {
    (
        m["px"]["x"].as_i64().expect("px.x"),
        m["px"]["y"].as_i64().expect("px.y"),
    )
}

fn decode(path: &Path) -> Pixmap {
    Pixmap::decode_png(&fs::read(path).expect("read PNG")).expect("decode PNG")
}

/// (x, y) 处像素的 RGB（图像不透明，预乘与非预乘相同）。
fn rgb_at(image: &Pixmap, (x, y): (i64, i64)) -> [u8; 3] {
    let x = u32::try_from(x).expect("x inside the image");
    let y = u32::try_from(y).expect("y inside the image");
    let p = image.pixel(x, y).expect("pixel inside the image");
    [p.red(), p.green(), p.blue()]
}

/// floor(d · dpi / 25_400_000)。
fn floor_px(d: i128, dpi: u32) -> i64 {
    i64::try_from((d * i128::from(dpi)).div_euclid(NM_PER_INCH)).expect("px fits")
}

/// 按整数公式由 data.image.bbox_nm 计算 nm 点的像素坐标（bottom 视角 x 镜像）。
fn expected_px(out: &Value, nm: &Value) -> (i64, i64) {
    let image = &out["data"]["image"];
    let b = &image["bbox_nm"];
    let get = |v: &Value| i128::from(v.as_i64().expect("integer"));
    let dpi = u32::try_from(image["dpi"].as_u64().expect("dpi")).expect("dpi fits");
    let dx = match image["side"].as_str() {
        Some("bottom") => get(&b["x1"]) - get(&nm["x"]),
        _ => get(&nm["x"]) - get(&b["x0"]),
    };
    let dy = get(&b["y1"]) - get(&nm["y"]);
    (floor_px(dx, dpi), floor_px(dy, dpi))
}

/// fail + uncertain 的单层包与阈值 1 mm 的 profile。
fn fail_and_uncertain_package(dir: &Path) -> AuditParams {
    let layer = write(dir, "l1.gbr", &copper(&fail_and_uncertain_body()));
    params(vec![layer], profile(dir, "1mm"))
}

#[test]
fn annotate_png_marks_fail_and_uncertain_in_cis_colors() {
    let dir = scratch();
    let out_path = dir.path().join("review.png");
    let req = annotate_request(
        fail_and_uncertain_package(dir.path()),
        out_path.clone(),
        Side::Top,
        254,
    );
    let out = annotate_json(&req);
    assert_eq!(markers(&out).len(), 2, "{out:#}");
    let image = decode(&out_path);
    for (verdict, rgb) in [("fail", FAIL_RGB), ("uncertain", UNCERTAIN_RGB)] {
        let m = marker(&out, verdict);
        let (x, y) = px(m);
        // 圆环最右点：中心像素 + (半径, 0)
        assert_eq!(rgb_at(&image, (x + MARKER_RADIUS_PX, y)), rgb, "{m}");
        // finding_id 指向 data.findings 中同 verdict 的 finding
        let finding = out["data"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == m["finding_id"])
            .expect("marker names a finding");
        assert_eq!(finding["verdict"], verdict);
        assert_eq!(finding["location"], m["nm"]);
    }
}

#[test]
fn markers_px_match_integer_formula() {
    let dir = scratch();
    // 300 dpi：每 nm 的像素数不是整数比，检验向下取整
    let req = annotate_request(
        fail_and_uncertain_package(dir.path()),
        dir.path().join("review.png"),
        Side::Top,
        300,
    );
    let out = annotate_json(&req);
    let findings = out["data"]["findings"].as_array().unwrap();
    let ids: Vec<&Value> = findings.iter().map(|f| &f["id"]).collect();
    let marker_ids: Vec<&Value> = markers(&out).iter().map(|m| &m["finding_id"]).collect();
    // 按 findings 顺序，每个 fail / uncertain finding 一个标记
    assert_eq!(marker_ids, ids, "{out:#}");
    for m in markers(&out) {
        let (x, y) = expected_px(&out, &m["nm"]);
        assert_eq!(px(m), (x, y), "{m}");
        let b = &m["bbox_px"];
        assert_eq!(b["x0"], x - MARKER_REACH_PX, "{m}");
        assert_eq!(b["y0"], y - MARKER_REACH_PX, "{m}");
        assert_eq!(b["x1"], x + MARKER_REACH_PX, "{m}");
        assert_eq!(b["y1"], y + MARKER_REACH_PX, "{m}");
    }
}

#[test]
fn bottom_side_mirrors_markers() {
    let dir = scratch();
    let layer = write(dir.path(), "l1.gbr", &copper(&two_circles(400_000)));
    let top_path = dir.path().join("top.png");
    let bottom_path = dir.path().join("bottom.png");
    // 非对称的画布（req.bbox），使镜像改变 x
    let mk = |out: PathBuf, side| AnnotateRequest {
        bbox: Some(BBoxNm {
            x0: Nm(-3 * MM),
            y0: Nm(-4 * MM),
            x1: Nm(7 * MM),
            y1: Nm(4 * MM),
        }),
        ..annotate_request(
            params(vec![layer.clone()], profile(dir.path(), "0.5mm")),
            out,
            side,
            254,
        )
    };
    let top = annotate_json(&mk(top_path, Side::Top));
    let bottom = annotate_json(&mk(bottom_path.clone(), Side::Bottom));
    let (t, b) = (marker(&top, "fail"), marker(&bottom, "fail"));
    assert_eq!(t["nm"], b["nm"]);
    // bottom：px.x = floor((x1 − x) · dpi / 25.4e6)；y 不变
    assert_eq!(px(b), expected_px(&bottom, &b["nm"]), "{b}");
    assert_eq!(px(b).1, px(t).1);
    let bbox = &bottom["data"]["image"]["bbox_nm"];
    let width = i128::from(bbox["x1"].as_i64().unwrap() - bbox["x0"].as_i64().unwrap());
    let full = floor_px(width, 254);
    let sum = px(t).0 + px(b).0;
    assert!(sum == full || sum == full - 1, "{sum} vs {full}");
    // 镜像后的 PNG 在标记圆环上为 fail 颜色
    let image = decode(&bottom_path);
    let (x, y) = px(b);
    assert_eq!(rgb_at(&image, (x + MARKER_RADIUS_PX, y)), FAIL_RGB);
    assert_eq!(rgb_at(&image, (x - MARKER_RADIUS_PX, y)), FAIL_RGB);
}

#[test]
fn no_findings_image_equals_render() {
    let dir = scratch();
    let layer = write(dir.path(), "l1.gbr", &copper(&two_circles(400_000)));
    let req = annotate_request(
        params(vec![layer], profile(dir.path(), "0.001mm")),
        dir.path().join("review.png"),
        Side::Top,
        254,
    );
    let out = annotate_json(&req);
    assert!(markers(&out).is_empty(), "{out:#}");
    assert!(out["data"]["findings"].as_array().unwrap().is_empty());
    let rendered = render_json(&render_request(&req, dir.path().join("board.png")));
    let sha = &out["data"]["image"]["sha256"];
    assert!(sha.is_string(), "{out:#}");
    assert_eq!(sha, &rendered["data"]["sha256"]);
    assert_eq!(out["data"]["image"]["layers"], rendered["data"]["layers"]);
    assert_eq!(out["data"]["image"]["bbox_nm"], rendered["data"]["bbox_nm"]);
}

#[test]
fn envelope_and_image_tolerances() {
    let dir = scratch();
    for dpi in [254, 300] {
        let req = annotate_request(
            fail_and_uncertain_package(dir.path()),
            dir.path().join(format!("review-{dpi}.png")),
            Side::Top,
            dpi,
        );
        let out = annotate_json(&req);
        assert_eq!(out["flatten_tolerance_nm"], 100, "{out:#}");
        let image_tol = 25_400_000 / (4 * i64::from(dpi));
        assert_eq!(out["data"]["image"]["flatten_tolerance_nm"], image_tol);
        assert_eq!(
            image_tol,
            render::flatten_tolerance_nm(dpi),
            "image tolerance equals render's"
        );
    }
}

#[test]
fn pdf_markers_are_deterministic() {
    let dir = scratch();
    let package = fail_and_uncertain_package(dir.path());
    let a = annotate_request(package.clone(), dir.path().join("a.pdf"), Side::Top, 254);
    let b = annotate_request(package, dir.path().join("b.pdf"), Side::Top, 254);
    let out = annotate_json(&a);
    assert_eq!(out["data"]["image"]["format"], "pdf");
    assert_eq!(markers(&out).len(), 2, "{out:#}");
    annotate_json(&b);
    let bytes_a = fs::read(&a.out).expect("read a.pdf");
    let bytes_b = fs::read(&b.out).expect("read b.pdf");
    assert_eq!(bytes_a, bytes_b);
    // 与无标记的 render PDF 不同
    let board = dir.path().join("board.pdf");
    render_json(&render_request(&a, board.clone()));
    assert_ne!(bytes_a, fs::read(board).expect("read board.pdf"));
}

#[test]
fn markers_charge_raster_budget() {
    // 画布 100 mm 见方 @ 254 dpi = 1000 × 1000 像素（req.bbox）。钢网层（不参与 audit）放
    // RENDER_RASTER_PX_MAX / 画布面积 个覆盖整个画布的圆：每个圆的像素窗口恰为画布面积，单独计费
    // 恰好用满栅格预算。标记层画在最上层、由近及远最先计费，于是钢网层超出剩余预算被阻断；
    // 铜层与标记仍然绘制。
    let dir = scratch();
    let area: u64 = 1000 * 1000;
    assert_eq!(RENDER_RASTER_PX_MAX % area, 0);
    let count = RENDER_RASTER_PX_MAX / area;
    let nx = 200;
    let ny = count / nx;
    assert_eq!(nx * ny, count);
    let paste = write(
        dir.path(),
        "paste.gbr",
        &format!(
            "%TF.FileFunction,Paste,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,300*%\n\
             %SRX{nx}Y{ny}I0.001J0.001*%\nD10*\nX50000000Y50000000D03*\n%SR*%\nM02*\n"
        ),
    );
    let shifted = "%ADD10C,0.5*%\nD10*\nX50000000Y50000000D03*\nX50900000Y50000000D03*\n";
    let layer = write(dir.path(), "l1.gbr", &copper(shifted));
    let out_path = dir.path().join("review.png");
    let mut req = annotate_request(
        params(vec![layer, paste], profile(dir.path(), "0.5mm")),
        out_path.clone(),
        Side::Top,
        254,
    );
    req.bbox = Some(BBoxNm {
        x0: Nm(0),
        y0: Nm(0),
        x1: Nm(100 * MM),
        y1: Nm(100 * MM),
    });
    let out = annotate_json(&req);
    let image = &out["data"]["image"];
    assert_eq!(image["width_px"], 1000, "{out:#}");
    assert_eq!(image["height_px"], 1000, "{out:#}");

    let budget: Vec<&Value> = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "render_work_budget_exceeded")
        .collect();
    assert_eq!(budget.len(), 1, "{out:#}");
    let layers = image["layers"].as_array().unwrap();
    let paste_entry = layers
        .iter()
        .find(|l| l["role"] == "paste_top")
        .expect("paste layer");
    let paste_output = format!("layer:{}/image", paste_entry["path"].as_str().unwrap());
    assert_eq!(
        budget[0]["affected_outputs"],
        serde_json::json!([paste_output])
    );
    assert_eq!(paste_entry["skipped"], true, "{out:#}");
    assert_eq!(
        paste_entry["blocked_by"],
        serde_json::json!([budget[0]["id"]])
    );
    // 叠加层不出现在 layers 中；铜层照常绘制
    assert_eq!(layers.len(), 2, "{out:#}");
    let copper_entry = layers
        .iter()
        .find(|l| l["role"] == "copper_top")
        .expect("copper layer");
    assert_eq!(copper_entry["skipped"], false, "{out:#}");
    // 标记已绘制，坐标照常输出
    let m = marker(&out, "fail");
    let pixmap = decode(&out_path);
    let (x, y) = px(m);
    assert_eq!(rgb_at(&pixmap, (x + MARKER_RADIUS_PX, y)), FAIL_RGB);
}

#[test]
fn annotate_is_deterministic() {
    let dir = scratch();
    let mut req = annotate_request(
        fail_and_uncertain_package(dir.path()),
        dir.path().join("review.png"),
        Side::Top,
        254,
    );
    let first = annotate_text(&req);
    let first_bytes = fs::read(&req.out).expect("read PNG");
    req.force = true;
    let second = annotate_text(&req);
    let second_bytes = fs::read(&req.out).expect("read PNG");
    assert_eq!(first, second);
    assert_eq!(first_bytes, second_bytes);
}

/// 矩形描边的 Profile 层（4.6 格式，坐标即 nm），extra 追加在描边之后。
fn profile_layer(extra: &str) -> String {
    format!(
        "%TF.FileFunction,Profile,NP*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n%ADD10C,0.1*%\nD10*\n\
         X-2000000Y-2000000D02*\nX10000000Y-2000000D01*\nX10000000Y10000000D01*\n\
         X-2000000Y10000000D01*\nX-2000000Y-2000000D01*\n{extra}M02*\n"
    )
}

/// 零尺寸孔径 D11 flash 的铜层与矩形 Profile 层（与 rv-s2/corr/zsa 同构）。
fn zero_size_package(dir: &Path, profile_extra: &str) -> Vec<PathBuf> {
    vec![
        write(
            dir,
            "top.gbr",
            &copper(
                "%ADD10C,0.5*%\n%ADD11C,0*%\nD10*\nX0Y0D03*\nX800000Y0D03*\nD11*\nX5000000Y5000000D03*\n",
            ),
        ),
        write(dir, "edge.gbr", &profile_layer(profile_extra)),
    ]
}

fn zero_size_diags(out: &Value) -> Vec<&Value> {
    out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "geom_zero_size_aperture")
        .collect()
}

#[test]
fn annotate_expansion_diagnostics_are_not_duplicated() {
    let dir = scratch();
    let inputs = zero_size_package(dir.path(), "");
    let req = annotate_request(
        params(inputs, profile(dir.path(), "0.1mm")),
        dir.path().join("review.png"),
        Side::Top,
        254,
    );
    let out = annotate_json(&req);
    assert_eq!(zero_size_diags(&out).len(), 1, "{out:#}");
    assert!(
        out["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| !d["id"].as_str().unwrap().ends_with("#2")),
        "{out:#}"
    );
}

#[test]
fn annotate_profile_expansion_is_reused() {
    let dir = scratch();
    let inputs = zero_size_package(dir.path(), "%ADD12C,0*%\nD12*\nX0Y5000000D03*\n");
    let profile_file = write(
        dir.path(),
        "edge-profile.json",
        r#"{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{"check":"copper_to_edge","when":{},"threshold":"0.2mm"}]}"#,
    );
    let params = AuditParams {
        checks: vec![AuditCheck::CopperToEdge],
        ..params(inputs, profile_file)
    };
    let req = annotate_request(params, dir.path().join("review.png"), Side::Top, 254);
    let out = annotate_json(&req);
    let on_profile: Vec<&Value> = zero_size_diags(&out)
        .into_iter()
        .filter(|d| {
            d["spans"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["path"].as_str().unwrap().ends_with("edge.gbr"))
        })
        .collect();
    assert_eq!(on_profile.len(), 1, "{out:#}");
}
