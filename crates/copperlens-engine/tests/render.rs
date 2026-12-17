//! render 集成测试：PNG / PDF 输出、拒绝覆盖、重复渲染逐字节一致、LPC 与宏 Off 部件、底面镜像、画布
//! 上限与 PDF 蒙版深度回退。最小 Gerber 写入 CARGO_TARGET_TMPDIR 下的临时目录；像素用 tiny-skia 的
//! decode_png 读回（图像不透明，预乘与非预乘相同）。所有者：TASK-015

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::render::run;
use copperlens_model::error::ErrorCode;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{RenderFormat, RenderRequest, Side};
use serde_json::Value;
use tempfile::TempDir;
use tiny_skia::Pixmap;

/// 每 mm 的 nm 数，也是 %FSLAX46Y46*% + %MOMM*% 下每 mm 的坐标单位数。
const MM: i64 = 1_000_000;
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const WHITE: [u8; 3] = [255, 255, 255];
/// 白底上 copper_top (241, 145, 86) 按 alpha 220 合成：(c·220 + 255·35 + 127) / 255。
const COPPER_TOP_ON_WHITE: [u8; 3] = [243, 160, 109];
/// 白底上 copper_bottom (0, 137, 206) 按视角面 alpha 220 合成。
const COPPER_BOTTOM_ON_WHITE: [u8; 3] = [35, 153, 213];
/// 白底上 copper_bottom 按另一面 alpha 96 合成。
const FAR_COPPER_BOTTOM_ON_WHITE: [u8; 3] = [159, 211, 237];

fn temp_dir() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

/// Gerber 文件：X2 文件功能 + mm、6 位小数的坐标格式 + body。
fn gerber(function: &str, body: &str) -> String {
    format!("%TF.FileFunction,{function}*%\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n{body}M02*\n")
}

/// (0, 0)–(w, h) mm 的板框，0.1 mm 线宽。
fn profile(w_mm: i64, h_mm: i64) -> String {
    let (w, h) = (w_mm * MM, h_mm * MM);
    gerber(
        "Profile,NP",
        &format!("%ADD10C,0.1*%\nD10*\nX0Y0D02*\nX{w}Y0D01*\nX{w}Y{h}D01*\nX0Y{h}D01*\nX0Y0D01*\n"),
    )
}

/// 轴对齐矩形 region（坐标为 nm）。
fn region(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
    format!(
        "G36*\nX{x0}Y{y0}D02*\nX{x1}Y{y0}D01*\nX{x1}Y{y1}D01*\nX{x0}Y{y1}D01*\nX{x0}Y{y0}D01*\nG37*\n"
    )
}

/// 10 × 8 mm 板框 + 一个铜层文件。
fn board(dir: &Path, function: &str, body: &str) -> Vec<PathBuf> {
    vec![
        write(dir, "profile.gbr", &profile(10, 8)),
        write(dir, "copper.gbr", &gerber(function, body)),
    ]
}

/// 板中心 (5, 4) mm 的 Dark 4 × 4 mm 方形 region，再 flash 一个 thermal 宏（外径 2、内径 1、
/// 缝宽 0.2 mm）。
fn region_and_thermal() -> String {
    format!(
        "%AMTHERMAL*7,0,0,2.0,1.0,0.2,0*%\n%ADD11THERMAL*%\n%LPD*%\n{}D11*\nX{}Y{}D03*\n",
        region(3 * MM, 2 * MM, 7 * MM, 6 * MM),
        5 * MM,
        4 * MM
    )
}

fn request(inputs: &[PathBuf], out: &Path, side: Side, dpi: u32) -> RenderRequest {
    let format = match out.extension().and_then(|e| e.to_str()) {
        Some("pdf") => RenderFormat::Pdf,
        _ => RenderFormat::Png,
    };
    RenderRequest {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        out: out.to_path_buf(),
        format,
        layer: Vec::new(),
        side,
        dpi,
        bbox: None,
        force: false,
    }
}

/// 渲染并返回 envelope（与 CLI --json 相同的 JSON）。
fn render(req: &RenderRequest) -> Value {
    let out = run(req).expect("render succeeds");
    let text = success_json("render", out).expect("envelope serializes");
    serde_json::from_str(&text).expect("envelope is JSON")
}

fn diag_codes(envelope: &Value) -> Vec<&str> {
    envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

fn decode(path: &Path) -> Pixmap {
    Pixmap::decode_png(&fs::read(path).expect("read PNG")).expect("decode PNG")
}

fn rgb(image: &Pixmap, x: u32, y: u32) -> [u8; 3] {
    let c = image.pixel(x, y).expect("pixel inside the image");
    assert_eq!(c.alpha(), u8::MAX, "pixel ({x}, {y}) is opaque");
    [c.red(), c.green(), c.blue()]
}

#[test]
fn render_refuses_existing_out() {
    let dir = temp_dir();
    let inputs = board(
        dir.path(),
        "Copper,L1,Top",
        &region(3 * MM, 2 * MM, 7 * MM, 6 * MM),
    );
    let out = write(dir.path(), "board.png", "keep");

    let err = run(&request(&inputs, &out, Side::Top, 254)).expect_err("existing out is refused");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert!(err.message.contains("--force"), "{}", err.message);
    assert_eq!(fs::read(&out).expect("read out"), b"keep");

    let forced = RenderRequest {
        force: true,
        ..request(&inputs, &out, Side::Top, 254)
    };
    let envelope = render(&forced);
    let bytes = fs::read(&out).expect("read out");
    assert!(bytes.starts_with(&PNG_MAGIC));
    assert_eq!(envelope["data"]["sha256"].as_str().map(str::len), Some(64));
}

#[test]
fn png_magic_and_dimensions() {
    let dir = temp_dir();
    let inputs = board(
        dir.path(),
        "Copper,L1,Top",
        &region(3 * MM, 2 * MM, 7 * MM, 6 * MM),
    );
    let out = dir.path().join("board.png");
    let envelope = render(&request(&inputs, &out, Side::Top, 254));
    assert_eq!(envelope["status"], "ok", "{envelope}");
    assert_eq!(envelope["flatten_tolerance_nm"], 25_000);
    let data = &envelope["data"];
    assert_eq!(
        (data["width_px"].as_u64(), data["height_px"].as_u64()),
        (Some(100), Some(80))
    );
    assert_eq!(data["bbox_nm"]["x1"], 10 * MM);
    assert_eq!(data["bbox_nm"]["y1"], 8 * MM);

    let bytes = fs::read(&out).expect("read PNG");
    assert_eq!(bytes[..8], PNG_MAGIC);
    // IHDR：长度 (4) + 类型 (4) 之后是大端宽、高
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(bytes[16..20], 100u32.to_be_bytes());
    assert_eq!(bytes[20..24], 80u32.to_be_bytes());
}

#[test]
fn pdf_magic_and_no_dates() {
    let dir = temp_dir();
    let inputs = board(dir.path(), "Copper,L1,Top", &region_and_thermal());
    let out = dir.path().join("board.pdf");
    let envelope = render(&request(&inputs, &out, Side::Top, 254));
    assert_eq!(envelope["status"], "ok", "{envelope}");
    assert_eq!(envelope["data"]["format"], "pdf");

    let bytes = fs::read(&out).expect("read PDF");
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    for key in [
        "/CreationDate",
        "/ModDate",
        "xmp:CreateDate",
        "xmp:ModifyDate",
        "xmp:MetadataDate",
    ] {
        assert!(!text.contains(key), "PDF contains {key}");
    }
}

#[test]
fn render_repeat_byte_identical() {
    let dir = temp_dir();
    let body = format!(
        "{}%LPC*%\n{}",
        region_and_thermal(),
        region(4 * MM, 3 * MM, 6 * MM, 5 * MM)
    );
    let inputs = board(dir.path(), "Copper,L1,Top", &body);
    for ext in ["png", "pdf"] {
        let first = dir.path().join(format!("first.{ext}"));
        let second = dir.path().join(format!("second.{ext}"));
        let a = render(&request(&inputs, &first, Side::Top, 300));
        let b = render(&request(&inputs, &second, Side::Top, 300));
        assert_eq!(a["data"]["sha256"], b["data"]["sha256"], "{ext}");
        assert_eq!(
            fs::read(&first).unwrap(),
            fs::read(&second).unwrap(),
            "{ext}"
        );
    }
}

#[test]
fn clear_polarity_pixels_cleared() {
    let dir = temp_dir();
    let body = format!(
        "%LPD*%\n{}%LPC*%\n{}",
        region(3 * MM, 2 * MM, 7 * MM, 6 * MM),
        region(4 * MM, 3 * MM, 6 * MM, 5 * MM)
    );
    let inputs = board(dir.path(), "Copper,L1,Top", &body);
    let out = dir.path().join("board.png");
    render(&request(&inputs, &out, Side::Top, 254));

    let image = decode(&out);
    // 254 dpi：1 px = 0.1 mm；像素 (x, y) 的中心是 ((x + 0.5) / 10, 8 − (y + 0.5) / 10) mm
    assert_eq!(rgb(&image, 50, 40), WHITE, "the centre is cleared");
    // 距中心 1.5 mm：在 Dark 方形内、Clear 方形外
    for (x, y) in [(65, 40), (34, 40), (50, 25), (50, 54)] {
        assert_eq!(
            rgb(&image, x, y),
            COPPER_TOP_ON_WHITE,
            "ring pixel ({x}, {y})"
        );
    }
    assert_eq!(rgb(&image, 20, 40), WHITE, "outside the copper");
}

#[test]
fn macro_off_part_does_not_clear_underlying() {
    let dir = temp_dir();
    let inputs = board(dir.path(), "Copper,L1,Top", &region_and_thermal());
    let out = dir.path().join("board.png");
    render(&request(&inputs, &out, Side::Top, 254));
    let image = decode(&out);
    // thermal 内圆（Off）与十字缝（Off）下面的 region 仍是铜
    for (x, y) in [(50, 40), (57, 40), (50, 33)] {
        assert_eq!(rgb(&image, x, y), COPPER_TOP_ON_WHITE, "pixel ({x}, {y})");
    }

    // 对照：没有 region 时 Off 部件确实在光圈内开洞，外环仍是铜
    let alone = temp_dir();
    let body = format!(
        "%AMTHERMAL*7,0,0,2.0,1.0,0.2,0*%\n%ADD11THERMAL*%\n%LPD*%\nD11*\nX{}Y{}D03*\n",
        5 * MM,
        4 * MM
    );
    let inputs = board(alone.path(), "Copper,L1,Top", &body);
    let out = alone.path().join("thermal.png");
    render(&request(&inputs, &out, Side::Top, 254));
    let image = decode(&out);
    assert_eq!(rgb(&image, 50, 40), WHITE, "inner circle is open");
    assert_eq!(rgb(&image, 57, 40), WHITE, "gap is open");
    assert_eq!(rgb(&image, 55, 34), COPPER_TOP_ON_WHITE, "ring is copper");
}

#[test]
fn bottom_side_mirrors_x() {
    let dir = temp_dir();
    // 左下角 (1, 1) mm 的 1 mm 圆 flash，在底层铜上
    let body = format!("%ADD10C,1.0*%\n%LPD*%\nD10*\nX{MM}Y{MM}D03*\n");
    let inputs = board(dir.path(), "Copper,L2,Bot", &body);

    let top = dir.path().join("top.png");
    render(&request(&inputs, &top, Side::Top, 254));
    let image = decode(&top);
    assert_eq!(rgb(&image, 10, 70), FAR_COPPER_BOTTOM_ON_WHITE);
    assert_eq!(rgb(&image, 89, 70), WHITE);

    let bottom = dir.path().join("bottom.png");
    let envelope = render(&request(&inputs, &bottom, Side::Bottom, 254));
    assert_eq!(envelope["data"]["side"], "bottom");
    let image = decode(&bottom);
    assert_eq!(
        rgb(&image, 89, 70),
        COPPER_BOTTOM_ON_WHITE,
        "flash moves to the right"
    );
    assert_eq!(rgb(&image, 10, 70), WHITE);
}

#[test]
fn canvas_too_large_blocked() {
    let dir = temp_dir();
    let inputs = vec![write(dir.path(), "profile.gbr", &profile(1000, 1000))];
    let out = dir.path().join("huge.png");
    let envelope = render(&request(&inputs, &out, Side::Top, 2400));
    assert_eq!(envelope["status"], "blocked", "{envelope}");
    assert!(!out.exists(), "no file is written");
    let data = &envelope["data"];
    assert!(data["sha256"].is_null());
    assert_eq!(data["width_px"], 94_489);
    let diag = envelope["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .find(|d| d["code"] == "render_canvas_too_large")
        .expect("render_canvas_too_large");
    assert_eq!(diag["severity"], "degraded");
    assert_eq!(diag["affected_outputs"][0], "board:board/sha256");
    assert!(
        diag["message"]
            .as_str()
            .expect("message")
            .contains("at most 254 dpi"),
        "{diag}"
    );
}

#[test]
fn pdf_mask_depth_raster_fallback() {
    let dir = temp_dir();
    // 65 对交替的 LPD / LPC flash：65 个 Clear run，超过 RENDER_PDF_MAX_MASK_DEPTH = 64
    let mut body = String::from("%ADD10C,0.5*%\n%ADD11C,0.2*%\n");
    for i in 0..65 {
        let (x, y) = (
            MM / 2 + (i % 13) * 7 * MM / 10,
            MM / 2 + (i / 13) * 7 * MM / 10,
        );
        body.push_str(&format!(
            "%LPD*%\nD10*\nX{x}Y{y}D03*\n%LPC*%\nD11*\nX{x}Y{y}D03*\n"
        ));
    }
    let inputs = board(dir.path(), "Copper,L1,Top", &body);
    let out = dir.path().join("board.pdf");
    let envelope = render(&request(&inputs, &out, Side::Top, 254));
    assert!(
        diag_codes(&envelope).contains(&"render_pdf_raster_fallback"),
        "{envelope}"
    );
    assert_eq!(envelope["status"], "ok", "info only");
    let layers = envelope["data"]["layers"].as_array().expect("layers");
    let fallback: Vec<(&str, bool)> = layers
        .iter()
        .map(|l| {
            (
                l["path"].as_str().expect("path"),
                l["raster_fallback"].as_bool().expect("raster_fallback"),
            )
        })
        .collect();
    assert_eq!(fallback, [("copper.gbr", true), ("profile.gbr", false)]);
    let bytes = fs::read(&out).expect("read PDF");
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(envelope["data"]["sha256"].as_str().map(str::len), Some(64));
}
