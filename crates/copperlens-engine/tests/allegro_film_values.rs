//! Allegro 底片文件头写明的内容怎样影响 measure / audit / render / diff 的数值：`Mode: Negative` 的底片图像极性
//! 不能确定，不给数值，也不参与比较与绘制；铜层底片混有板框等内容时保留数值并标 uncertain，线距与孔到铜不给
//! pass。输入全部为手写的最小底片，写入临时目录。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::{audit, diff, inspect, measure, render};
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{
    AuditCheck, AuditParams, AuditRequest, DiffRequest, InspectRequest, MeasureKind,
    MeasureRequest, ProfileId, RenderFormat, RenderRequest, Side,
};
use serde_json::{json, Value};

/// 一个包：(包内文件名, 文本)。
type Files = Vec<(&'static str, String)>;

const BEGIN: &str = "G04 ================== begin FILE IDENTIFICATION RECORD ==================*\n";
const END: &str = "G04 ================== end FILE IDENTIFICATION RECORD ====================*\n";

/// Allegro 底片的文件头：layers 为各 Layer 行的内容，modes 为各 Mode 行的值。
fn allegro_head(layers: &[&str], modes: &[&str]) -> String {
    let lines = |key: &str, values: &[&str]| -> String {
        let line = |v: &&str| format!("G04 {key}:  {v}*\n");
        values.iter().map(line).collect()
    };
    let layers = lines("Layer", layers);
    let modes = lines("Mode", modes);
    format!("{BEGIN}G04 File Origin:  Cadence Allegro 17.4-S000*\n{layers}{modes}{END}")
}

/// 单位 mm、4.6 格式（坐标即 nm）；光圈 D10 为 1.0 mm，D11 为 0.2 mm，D12 为 0.1 mm，D13 为 0.4 mm。
fn gerber(head: &str, body: &str) -> String {
    format!(
        "{head}%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,1.0*%\n%ADD11C,0.2*%\n%ADD12C,0.1*%\n\
         %ADD13C,0.4*%\n%LPD*%\nG01*\n{body}M02*\n"
    )
}

/// X2 的 .FileFunction 属性行。
fn file_function(function: &str) -> String {
    format!("%TF.FileFunction,{function}*%\n")
}

/// 光圈 aperture 在各点（µm）的焊盘。
fn pads(aperture: &str, points: &[(i64, i64)]) -> String {
    let flash = |(x, y): &(i64, i64)| format!("X{}Y{}D03*\n", x * 1000, y * 1000);
    let flashes: String = points.iter().map(flash).collect();
    format!("{aperture}*\n{flashes}")
}

/// 光圈 aperture 依次经过各点（µm）的折线。
fn line(aperture: &str, points: &[(i64, i64)]) -> String {
    let mut text = format!("{aperture}*\n");
    for (i, (x, y)) in points.iter().enumerate() {
        let op = if i == 0 { "D02" } else { "D01" };
        text += &format!("X{}Y{}{op}*\n", x * 1000, y * 1000);
    }
    text
}

/// 两个 1.0 mm 焊盘，其中一个引出一段 0.2 mm 宽、长 length（µm）的线。
fn copper(length: i64) -> String {
    pads("D10", &[(5000, 5000), (8000, 5000)])
        + &line("D11", &[(5000, 5000), (5000, 5000 + length)])
}

/// 12 mm 见方的板框线，线宽 0.1 mm。
fn outline() -> String {
    let corners = [(0, 0), (12_000, 0), (12_000, 12_000), (0, 12_000), (0, 0)];
    line("D12", &corners)
}

/// 没有文件头的两层板与板框；底层的线较长，与顶层内容不同（内容相同的文件只留一份）。
fn plain_board() -> Files {
    vec![
        ("b.GTL", gerber("", &copper(3000))),
        ("b.GBL", gerber("", &copper(4000))),
        ("b.GKO", gerber("", &outline())),
    ]
}

fn with(mut base: Files, name: &'static str, text: String) -> Files {
    base.push((name, text));
    base
}

fn file_override(file: &str, arg: &str, value: &str) -> FileOverride {
    FileOverride {
        file: format!("pkg/{file}"),
        arg: arg.to_owned(),
        value: value.to_owned(),
    }
}

/// 写入 dir/pkg，返回包目录。
fn write_pkg(dir: &Path, files: &Files) -> PathBuf {
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).expect("mkdir");
    for (name, text) in files {
        fs::write(pkg.join(name), text).expect("write test file");
    }
    pkg
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("valid JSON")
}

fn inspect(files: &Files, overrides: &[FileOverride]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = inspect::run(&InspectRequest {
        inputs: vec![write_pkg(dir.path(), files)],
        overrides: overrides.to_vec(),
    });
    parse(&success_json("inspect", out.expect("inspect succeeds")).expect("serializes"))
}

fn measure(files: &Files, overrides: &[FileOverride]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = measure::run(&MeasureRequest {
        inputs: vec![write_pkg(dir.path(), files)],
        overrides: overrides.to_vec(),
        only: MeasureKind::ALL.to_vec(),
        layer: Vec::new(),
    });
    parse(&success_json("measure", out.expect("measure succeeds")).expect("serializes"))
}

fn audit(files: &Files, overrides: &[FileOverride], checks: &[AuditCheck]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = audit::run(&AuditRequest {
        params: AuditParams {
            inputs: vec![write_pkg(dir.path(), files)],
            overrides: overrides.to_vec(),
            profile: Some(ProfileId::Jlcpcb),
            profile_file: None,
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: checks.to_vec(),
            layer: Vec::new(),
        },
    });
    parse(&success_json("audit", out.expect("audit succeeds")).expect("serializes"))
}

fn layer<'a>(out: &'a Value, name: &str) -> &'a Value {
    let path = format!("pkg/{name}");
    let layers = out["data"]["layers"].as_array().expect("layers");
    let found = layers.iter().find(|l| l["path"] == path);
    found.unwrap_or_else(|| panic!("no layer {path}"))
}

/// 检查 check 在层 name 上的结果。
fn scope<'a>(out: &'a Value, check: &str, name: &str) -> &'a Value {
    let scope = format!("layer:pkg/{name}");
    let checks = out["data"]["checks"].as_array().expect("checks");
    let found = checks
        .iter()
        .find(|c| c["check"] == check && c["scope"] == scope);
    found.unwrap_or_else(|| panic!("no {check} {scope}"))
}

fn diags<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    let all = out["diagnostics"].as_array().expect("diagnostics");
    all.iter().filter(|d| d["code"] == code).collect()
}

/// 层 name 的 [copper_area, min_width, min_spacing]：每项为 [数值, uncertain, uncertain_reasons]，没有数值时原样。
fn values(out: &Value, name: &str) -> Value {
    let layer = layer(out, name);
    let area = &layer["copper_area"];
    let summary = |field: &Value, value: &Value| match value {
        Value::Null => field.clone(),
        _ => json!([value, field["uncertain"], field["uncertain_reasons"]]),
    };
    json!([
        summary(area, &area["area_mm2"]["value"]),
        summary(&layer["min_width"], &layer["min_width"]["value"]),
        summary(&layer["min_spacing"], &layer["min_spacing"]["value"]),
    ])
}

/// 没有标记的数值：铜面积（mm²）、最小线宽与最小间距（nm）。
fn clean(area: f64, width: u32, spacing: u32) -> Value {
    json!([[area, false, []], [width, false, []], [spacing, false, []]])
}

/// name 恰有一条 gerber_image_polarity_negative：阻断该文件的 image_polarity，有两个候选与两个覆盖值，位置为
/// 写明负片的那一行。
fn assert_polarity_unknown(out: &Value, name: &str, text: &str, row: &str) {
    let found = diags(out, "gerber_image_polarity_negative");
    assert_eq!(found.len(), 1, "{row}");
    let path = format!("pkg/{name}");
    assert_eq!(
        found[0]["affected_outputs"],
        json!([format!("file:{path}/image_polarity")]),
        "{row}"
    );
    let candidates = found[0]["candidates"].as_array().expect("candidates");
    let candidates: Vec<&Value> = candidates
        .iter()
        .map(|c| &c["interpretation"]["image_polarity"])
        .collect();
    assert_eq!(candidates, ["positive", "negative"], "{row}");
    let resolve = found[0]["resolve_with"].as_array().expect("resolve_with");
    let resolve: Vec<&Value> = resolve.iter().map(|r| &r["value"]).collect();
    let expected = ["positive", "negative"].map(|v| format!("{path}={v}"));
    assert_eq!(resolve, expected.each_ref(), "{row}");
    let span = &found[0]["spans"][0];
    assert_eq!(span["path"], path, "{row}");
    let at = |key: &str| usize::try_from(span[key].as_u64().expect("offset")).expect("usize");
    assert_eq!(
        &text[at("byte_start")..at("byte_end")],
        "G04 Mode:  Negative*",
        "{row}"
    );
}

/// 内层铜的底片，Mode 为 modes；extra 接在文件头之后。
fn inner_film(modes: &[&str], extra: &str) -> String {
    let head = allegro_head(&["ETCH/GND"], modes);
    gerber(&(head + extra), &copper(3000))
}

/// 负片铜层的三种来源：文件名、X2 属性、layer_role 覆盖。该层没有数值，其他层照常给出。
#[test]
fn negative_mode_blocks_copper_values() {
    let role = [file_override("c.art", "layer_role", "Copper:L2:Inr")];
    let x2 = file_function("Copper,L2,Inr");
    let rows: [(&'static str, &str, &[FileOverride]); 3] =
        [("b.G1", "", &[]), ("b.gbr", &x2, &[]), ("c.art", "", &role)];
    let checks = [AuditCheck::CopperSpacing];
    // 共 4 层铜：profile 对奇数层没有线距阈值
    let four_layers = |name, text| {
        let third = gerber("", &copper(2000));
        with(with(plain_board(), "b.G2", third), name, text)
    };
    for (name, extra, overrides) in rows {
        // 对照：同一底片写明正片时有数值，没有阻断
        let board = four_layers(name, inner_film(&["Positive"], extra));
        let out = measure(&board, overrides);
        assert_eq!(out["status"], "ok", "{name}");
        let expected = clean(2.087_012, 200_000, 2_000_000);
        assert_eq!(values(&out, name), expected, "{name}");

        let text = inner_film(&["Negative"], extra);
        let board = four_layers(name, text.clone());
        let out = inspect(&board, overrides);
        assert_eq!(out["status"], "blocked", "{name}");
        assert_eq!(layer(&out, name)["role"], "copper_inner", "{name}");
        assert_eq!(layer(&out, name)["image_polarity"], Value::Null, "{name}");
        assert_eq!(out["data"]["board"]["copper_layer_count"], 4, "{name}");
        assert_polarity_unknown(&out, name, &text, name);

        let out = measure(&board, overrides);
        assert_eq!(values(&out, name), json!([null, null, null]), "{name}");
        assert_eq!(values(&out, "b.GTL"), expected, "{name}");
        let blocked = diags(&out, "measure_image_polarity_negative");
        assert_eq!(blocked.len(), 1, "{name}");
        // 候选与覆盖参数取自上游诊断
        let upstream = diags(&out, "gerber_image_polarity_negative");
        for key in ["spans", "candidates", "resolve_with"] {
            assert_eq!(blocked[0][key], upstream[0][key], "{name}: {key}");
        }

        let out = audit(&board, overrides, &checks);
        let spacing = |layer: &str| &scope(&out, "copper_spacing", layer)["verdict"];
        assert_eq!(spacing(name), "blocked", "{name}");
        for other in ["b.GTL", "b.G2", "b.GBL"] {
            assert_eq!(spacing(other), "pass", "{name} {other}");
        }
    }
}

/// 负片阻焊层的开窗是相反的图形，不能审计阻焊桥；正片时照常审计。
#[test]
fn negative_mode_blocks_mask_bridge() {
    let openings = pads("D10", &[(5000, 5000), (8000, 5000)]);
    for (mode, verdict, reported) in [("Positive", "pass", 0), ("Negative", "blocked", 1)] {
        let head = allegro_head(&["PIN/SOLDERMASK_TOP"], &[mode]);
        let board = with(plain_board(), "b.GTS", gerber(&head, &openings));
        let checks = [AuditCheck::CopperSpacing, AuditCheck::MaskBridge];
        let out = audit(&board, &[], &checks);
        let bridge = scope(&out, "mask_bridge", "b.GTS");
        assert_eq!(bridge["verdict"], verdict, "{mode}");
        let unsupported = diags(&out, "audit_mask_polarity_unsupported");
        assert_eq!(unsupported.len(), reported, "{mode}");
        for name in ["b.GTL", "b.GBL"] {
            let spacing = scope(&out, "copper_spacing", name);
            assert_eq!(spacing["verdict"], "pass", "{mode} {name}");
        }
        let out = measure(&board, &[]);
        let expected = clean(2.087_012, 200_000, 2_000_000);
        assert_eq!(values(&out, "b.GTL"), expected, "{mode}");
    }
}

/// 负片与同一图形的正片不比较，也不绘制。
#[test]
fn negative_mode_is_not_compared_or_drawn() {
    let board = |mode: &str| with(plain_board(), "b.G1", inner_film(&[mode], ""));
    let dir = tempfile::tempdir().expect("temp dir");
    let side = |mode: &str| {
        let side = dir.path().join(mode);
        fs::create_dir_all(&side).expect("mkdir");
        write_pkg(&side, &board(mode))
    };
    let [positive, negative] = ["Positive", "Negative"].map(side);
    // 两侧的内层：正片对正片为相同，正片对负片不比较
    for (new, blocked) in [(&positive, 0), (&negative, 1)] {
        let out = diff::run(&DiffRequest {
            old: vec![positive.clone()],
            new: vec![new.clone()],
            old_overrides: Vec::new(),
            new_overrides: Vec::new(),
            pairs: Vec::new(),
            align: None,
            limit: 1000,
            cursor: None,
        });
        let out = parse(&success_json("diff", out.expect("diff succeeds")).expect("serializes"));
        assert_eq!(diags(&out, "diff_xor_layer_blocked").len(), blocked);
        let pairs = out["data"]["layer_pairs"].as_array().expect("layer_pairs");
        let inner = pairs.iter().find(|p| p["key"]["role"] == "copper_inner");
        let inner = inner.expect("the inner layers are paired");
        assert_eq!(inner["xor"].is_null(), blocked == 1, "{inner}");
    }
    for (pkg, skipped) in [(positive, 0), (negative, 1)] {
        let out = render::run(&RenderRequest {
            inputs: vec![pkg],
            overrides: Vec::new(),
            out: dir.path().join("out.png"),
            format: RenderFormat::Png,
            layer: vec!["pkg/b.G1".to_owned(), "pkg/b.GTL".to_owned()],
            side: Side::Top,
            dpi: 200,
            bbox: None,
            force: true,
        });
        let out =
            parse(&success_json("render", out.expect("render succeeds")).expect("serializes"));
        assert_eq!(diags(&out, "render_layer_skipped").len(), skipped);
    }
}

/// 多条 Mode 行中有一条为负片，或 X2 写明正片而 Mode 为负片时，同样不能确定；与角色是否已知无关。
#[test]
fn other_mode_and_polarity_declarations() {
    let positive_x2 = "%TF.FilePolarity,Positive*%\n";
    let both = ["Positive", "Negative"];
    let rows: [(&str, &'static str, &[&str], &str); 3] = [
        ("two modes", "b.G1", &both, ""),
        ("X2 positive", "b.G1", &["Negative"], positive_x2),
        ("unknown role", "c.art", &["Negative"], ""),
    ];
    for (row, name, modes, extra) in rows {
        let text = inner_film(modes, extra);
        let board = with(plain_board(), name, text.clone());
        let out = inspect(&board, &[]);
        assert_eq!(out["status"], "blocked", "{row}");
        let role = if name == "c.art" {
            "unknown"
        } else {
            "copper_inner"
        };
        assert_eq!(layer(&out, name)["role"], role, "{row}");
        assert_eq!(layer(&out, name)["image_polarity"], Value::Null, "{row}");
        assert_polarity_unknown(&out, name, &text, row);
    }
}

/// image_polarity 覆盖优先于文件头；已由 %IPNEG 或 X2 写明为负片的不再重复；没有 Mode 行时数值不变。
#[test]
fn image_polarity_override_and_controls() {
    let ambiguous = "gerber_image_polarity_negative";
    let unsupported = "measure_negative_layer_unsupported";
    let film = inner_film(&["Negative"], "");
    let run = |text: String, overrides: &[FileOverride]| {
        measure(&with(plain_board(), "b.G1", text), overrides)
    };
    let known = clean(2.087_012, 200_000, 2_000_000);
    let blocked = json!([null, null, null]);

    let positive = [file_override("b.G1", "image_polarity", "positive")];
    let out = run(film.clone(), &positive);
    assert_eq!(out["status"], "ok");
    assert_eq!(values(&out, "b.G1"), known);
    assert_eq!(diags(&out, ambiguous).len(), 1);

    let negative = [file_override("b.G1", "image_polarity", "negative")];
    let out = run(film.clone(), &negative);
    assert_eq!(values(&out, "b.G1"), blocked);
    assert_eq!(diags(&out, ambiguous).len(), 1);
    assert_eq!(diags(&out, unsupported).len(), 1);

    let out = run(
        inner_film(&["Negative"], "%TF.FilePolarity,Negative*%\n"),
        &[],
    );
    assert_eq!(values(&out, "b.G1"), blocked);
    assert_eq!(diags(&out, ambiguous).len(), 0);
    assert_eq!(diags(&out, unsupported).len(), 1);

    let out = run(film.replace("%LPD*%", "%IPNEG*%\n%LPD*%"), &[]);
    assert_eq!(values(&out, "b.G1"), blocked);
    assert_eq!(diags(&out, ambiguous).len(), 1);

    let out = run(inner_film(&[], ""), &[]);
    assert_eq!(out["status"], "ok");
    assert_eq!(values(&out, "b.G1"), known);
}

/// 覆盖 `Mode: Negative` 与覆盖 %IPNEG 留下同样的诊断：保留 gerber_image_polarity_negative 并填 chosen，不阻断；
/// 恰有一条 gerber_override_applied，说明覆盖解决的是哪一处声明。
fn assert_override_recorded_like_ipneg(index: usize, value: &str) {
    let ambiguous = "gerber_image_polarity_negative";
    let applied = "gerber_override_applied";
    let film = inner_film(&["Negative"], "");
    let ipneg = inner_film(&["Negative"], "%IPNEG*%\n");
    let x2 = inner_film(&["Negative"], "%TF.FilePolarity,Negative*%\n");
    let overrides = [file_override("b.G1", "image_polarity", value)];
    let run = |text: &str| {
        let out = inspect(&with(plain_board(), "b.G1", text.to_owned()), &overrides);
        assert_eq!(layer(&out, "b.G1")["image_polarity"], value);
        assert_eq!(out["status"], "ok", "{value}");
        out
    };
    // 除 id、位置与文字外的全部字段
    let records = |out: &Value| -> Vec<Value> {
        let all = out["diagnostics"].as_array().expect("diagnostics");
        let fields = |d: &Value| {
            json!([
                d["code"],
                d["severity"],
                d["candidates"],
                d["chosen"],
                d["affected_outputs"],
                d["resolve_with"]
            ])
        };
        all.iter().map(fields).collect()
    };
    let message = |out: &Value| {
        let found = diags(out, applied);
        assert_eq!(found.len(), 1, "{value}");
        found[0]["message"].as_str().expect("message").to_owned()
    };
    let resolves =
        |what: &str| format!("override image_polarity={value} is applied: it resolves {what}");

    // 对照：同一底片另有 %IPNEG，诊断只针对 %IPNEG，Mode 不再另出
    let control = run(&ipneg);
    assert_eq!(diags(&control, ambiguous).len(), 1, "{value}");
    assert_eq!(message(&control), resolves("%IPNEG*%"));

    let out = run(&film);
    assert_eq!(records(&out), records(&control), "{value}");
    let found = diags(&out, ambiguous);
    assert_eq!(found.len(), 1, "{value}");
    let chosen = json!({"index": index, "source": "user_override"});
    assert_eq!(found[0]["chosen"], chosen, "{value}");
    assert_eq!(found[0]["affected_outputs"], json!([]), "{value}");
    assert_eq!(message(&out), resolves("Mode: Negative"));
    let mode = film.find("G04 Mode:  Negative*");
    for code in [ambiguous, applied] {
        let span = &diags(&out, code)[0]["spans"][0];
        assert_eq!(span["byte_start"], json!(mode), "{value} {code}");
    }

    // X2 写明负片时同样不另出
    let out = run(&x2);
    assert_eq!(diags(&out, ambiguous).len(), 0, "{value}");
}

#[test]
fn positive_override_is_recorded_like_ipneg() {
    assert_override_recorded_like_ipneg(0, "positive");
}

#[test]
fn negative_override_is_recorded_like_ipneg() {
    assert_override_recorded_like_ipneg(1, "negative");
}

/// 数值的标记：铜层底片混有其他内容。
const MIXED: &str = "non_copper_content_on_film";
const FILM_MIXED: &str = "layer_copper_film_mixed";
const OUTLINE: &str = "BOARD GEOMETRY/OUTLINE";

/// 导体名为 side 的铜层底片，文件头另写明 extra 中的内容。
fn etch_film(side: &str, extra: &[&str], body: &str) -> String {
    let own = ["ETCH", "PIN", "VIA CLASS"].map(|class| format!("{class}/{side}"));
    let layers: Vec<&str> = own
        .iter()
        .map(String::as_str)
        .chain(extra.iter().copied())
        .collect();
    gerber(&allegro_head(&layers, &["Positive"]), body)
}

/// 孔径 0.3 mm 的钻孔文件，孔位为 holes（mm）。
fn drill(holes: &[(u32, u32)]) -> String {
    let hits: String = holes
        .iter()
        .map(|(x, y)| format!("X{x}.0Y{y}.0\n"))
        .collect();
    format!("M48\nMETRIC,TZ\nFMAT,2\nT1C0.300\n%\nG05\nT1\n{hits}M30\n")
}

/// Allegro 两层板与只含板框的底片；底层没有混合内容。
fn allegro_board(top: String, holes: &[(u32, u32)]) -> Files {
    vec![
        ("TOP.art", top),
        ("BOTTOM.art", etch_film("BOTTOM", &[], &copper(3000))),
        (
            "OUTLINE.art",
            gerber(&allegro_head(&[OUTLINE], &["Positive"]), &outline()),
        ),
        ("a.drl", drill(holes)),
    ]
}

/// 顶层另有两个相距 0.05 mm 的焊盘；extra 为文件头另写明的内容，lines 为另画的线。
fn gap_board(extra: &[&str], lines: &str) -> Files {
    let body = copper(3000) + &pads("D10", &[(5000, 300), (6050, 300)]) + lines;
    allegro_board(etch_film("TOP", extra, &body), &[(5, 5), (8, 5)])
}

/// 顶层孔的焊盘与近处的焊盘相距 0.03 mm；参数同 [`gap_board`]。
fn hole_board(extra: &[&str], lines: &str) -> Files {
    let body = pads("D13", &[(5000, 5000)]) + &pads("D10", &[(5730, 5000), (8000, 5000)]) + lines;
    allegro_board(etch_film("TOP", extra, &body), &[(5, 5)])
}

/// 把 [`hole_board`] 中孔的焊盘与近处的焊盘连起来的线。
fn link() -> String {
    line(
        "D12",
        &[(5000, 5000), (5000, 6000), (5730, 6000), (5730, 5000)],
    )
}

/// 混有其他内容的底片的数值，三项都有标记。
fn marked(area: f64, width: u32, spacing: u32) -> Value {
    json!([
        [area, true, [MIXED]],
        [width, true, [MIXED]],
        [spacing, true, [MIXED]]
    ])
}

/// 检查 check 在层 name 上的 [verdict, pass, fail, uncertain, coverage_loss]。
fn verdict(out: &Value, check: &str, name: &str) -> Value {
    let scope = scope(out, check, name);
    let counts = &scope["counts"];
    json!([
        scope["verdict"],
        counts["pass"],
        counts["fail"],
        counts["uncertain"],
        scope["coverage_loss"]
    ])
}

const SPACING: &str = "copper_spacing";
const HOLES: &str = "hole_to_copper";

fn spacing_and_holes(files: &Files) -> Value {
    audit(
        files,
        &[],
        &[AuditCheck::CopperSpacing, AuditCheck::HoleToCopper],
    )
}

/// 画在铜层底片上的线仍计入铜，数值不变，三项都标 uncertain；没有混合内容的层没有标记。
#[test]
fn mixed_film_values_keep_and_are_marked() {
    // 焊盘之外另有一条距板框线 0.25 mm 的走线
    let near = pads("D10", &[(5000, 5000), (8000, 5000)])
        + &line("D11", &[(400, 3000), (400, 9000)])
        + &outline();
    let bottom = etch_film("BOTTOM", &[OUTLINE], &(copper(3000) + &outline()));
    let mut both = allegro_board(etch_film("TOP", &[OUTLINE], &near), &[(5, 5), (8, 5)]);
    both[1].1 = bottom;
    let clean_bottom = clean(2.087_012, 200_000, 2_000_000);
    let rows = [
        (
            "outline_on_copper",
            both,
            marked(7.599_879, 100_000, 250_000),
            marked(6.884_853, 100_000, 2_000_000),
        ),
        (
            "gap_outline",
            gap_board(&[OUTLINE], &outline()),
            marked(8.296_159, 100_000, 2_000_000),
            clean_bottom.clone(),
        ),
        (
            "hole_linked",
            hole_board(&[OUTLINE], &link()),
            marked(1.898_468, 100_000, 1_270_000),
            clean_bottom,
        ),
    ];
    for (row, files, top, bottom) in rows {
        let out = measure(&files, &[]);
        assert_eq!(out["status"], "ok", "{row}");
        assert_eq!(values(&out, "TOP.art"), top, "{row}");
        assert_eq!(values(&out, "BOTTOM.art"), bottom, "{row}");
    }
}

/// 画在铜层上的线把间距不足的两块铜连成一块后，线距与孔到铜都看不出问题：不给 pass。
#[test]
fn mixed_film_does_not_pass_spacing_or_hole_checks() {
    // 对照：没有这些线时确有间距不足
    let out = spacing_and_holes(&gap_board(&[], ""));
    assert_eq!(
        verdict(&out, SPACING, "TOP.art"),
        json!(["fail", 5, 1, 0, []])
    );
    let out = spacing_and_holes(&hole_board(&[], ""));
    assert_eq!(
        verdict(&out, SPACING, "TOP.art"),
        json!(["fail", 2, 1, 0, []])
    );
    assert_eq!(
        verdict(&out, HOLES, "TOP.art"),
        json!(["fail", 0, 1, 0, []])
    );

    let out = spacing_and_holes(&gap_board(&[OUTLINE], &outline()));
    assert_eq!(
        verdict(&out, SPACING, "TOP.art"),
        json!(["uncertain", 0, 0, 3, [MIXED]])
    );
    assert_eq!(
        verdict(&out, HOLES, "TOP.art"),
        json!(["uncertain", 0, 0, 2, [MIXED]])
    );
    assert_eq!(
        verdict(&out, SPACING, "BOTTOM.art"),
        json!(["pass", 1, 0, 0, []])
    );
    assert_eq!(
        verdict(&out, HOLES, "BOTTOM.art"),
        json!(["pass", 2, 0, 0, []])
    );

    let out = spacing_and_holes(&hole_board(&[OUTLINE], &link()));
    for check in [SPACING, HOLES] {
        let top = json!(["uncertain", 0, 0, 1, [MIXED]]);
        assert_eq!(verdict(&out, check, "TOP.art"), top, "{check}");
        let bottom = json!(["pass", 1, 0, 0, []]);
        assert_eq!(verdict(&out, check, "BOTTOM.art"), bottom, "{check}");
    }
}

/// 间距恰为阈值的铜在搜索半径内，逐个判定，不计入半径外的批量 pass：没有混合内容时为 pass，文件头写明混有板框
/// 时为 uncertain。间距为测量区间的下端：孔到铜的下端比标称值小 63 nm（圆的多边形近似误差）。
#[test]
fn mixed_film_does_not_pass_entities_at_the_threshold() {
    // 每行：检查、孔的焊盘、近处 1.0 mm 焊盘的圆心 x（nm）、阈值（nm）
    let rows = [
        // 两个焊盘相距 0.16 mm，两层板的最大线距阈值
        (SPACING, "D10", 6_160_000, 160_000),
        // 孔壁与近处的焊盘相距 0.280063 mm，外层孔到铜的最大阈值为 0.28 mm
        (HOLES, "D13", 5_930_063, 280_000),
    ];
    for (check, pad, near, threshold) in rows {
        let body = pads(pad, &[(5000, 5000)]) + &format!("D10*\nX{near}Y5000000D03*\n");
        let run = |extra: &[&str]| {
            let top = etch_film("TOP", extra, &body);
            spacing_and_holes(&allegro_board(top, &[(5, 5)]))
        };
        let clean = json!(["pass", 1, 0, 0, []]);
        assert_eq!(verdict(&run(&[]), check, "TOP.art"), clean, "{check}");
        let out = run(&[OUTLINE]);
        let mixed = json!(["uncertain", 0, 0, 1, [MIXED]]);
        assert_eq!(verdict(&out, check, "TOP.art"), mixed, "{check}");
        // 半径外的铜没有 finding
        let findings = out["data"]["findings"].as_array().expect("findings");
        let lower: Vec<&Value> = findings
            .iter()
            .filter(|f| f["check"] == check && f["layers"][0] == "pkg/TOP.art")
            .map(|f| &f["measured"]["lower"])
            .collect();
        assert_eq!(lower, [&json!(threshold)], "{check}");
    }
}

/// 全包只有一条不阻断的诊断，列出全部混有其他内容的铜层底片；角色不是铜的底片不算。
#[test]
fn mixed_film_is_reported_once() {
    let mut board = gap_board(&[OUTLINE], &outline());
    let title = ["DRAWING FORMAT/TITLE_BLOCK"];
    board[1].1 = etch_film("BOTTOM", &title, &copper(3000));
    let out = inspect(&board, &[]);
    assert_eq!(out["status"], "ok");
    let found = diags(&out, FILM_MIXED);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["severity"], "warning");
    assert_eq!(found[0]["spans"], json!([]));
    assert_eq!(found[0]["affected_outputs"], json!([]));
    let listed = |out: &Value| {
        let message = diags(out, FILM_MIXED)[0]["message"].to_string();
        ["TOP", "BOTTOM", "OUTLINE", "c"].map(|n| message.contains(&format!("pkg/{n}.art")))
    };
    assert_eq!(listed(&out), [true, true, false, false]);

    let legend = etch_film("L2", &["REF DES/SILKSCREEN_TOP"], &copper(2000));
    let board = with(board, "c.art", legend);
    let out = inspect(&board, &[]);
    assert_eq!(layer(&out, "c.art")["role"], "unknown");
    assert_eq!(listed(&out), [true, true, false, false]);
    let role = [file_override("c.art", "layer_role", "Copper:L2:Inr")];
    let out = inspect(&board, &role);
    assert_eq!(listed(&out), [true, true, false, true]);
}

/// 文件头写明混有板框时，间距不足仍为 fail，只有原来的 pass 不再给出。
#[test]
fn mixed_film_keeps_fail() {
    let gap = |extra: &[&str]| gap_board(extra, "");
    let hole = |extra: &[&str]| hole_board(extra, "");
    let out = [gap(&[]), gap(&[OUTLINE]), hole(&[]), hole(&[OUTLINE])]
        .map(|files| spacing_and_holes(&files));
    let [gap_clean, gap_mixed, hole_clean, hole_mixed] = &out;
    for (out, check) in [
        (gap_clean, SPACING),
        (gap_mixed, SPACING),
        (hole_clean, SPACING),
        (hole_mixed, SPACING),
        (hole_clean, HOLES),
        (hole_mixed, HOLES),
    ] {
        let top = verdict(out, check, "TOP.art");
        assert_eq!((&top[0], &top[2]), (&json!("fail"), &json!(1)), "{check}");
    }
    for (out, check, expected) in [
        (gap_mixed, SPACING, json!(["fail", 0, 1, 5, [MIXED]])),
        (gap_mixed, HOLES, json!(["uncertain", 0, 0, 2, [MIXED]])),
        (hole_mixed, SPACING, json!(["fail", 0, 1, 2, [MIXED]])),
        (hole_mixed, HOLES, json!(["fail", 0, 1, 0, [MIXED]])),
    ] {
        assert_eq!(verdict(out, check, "TOP.art"), expected, "{check}");
        assert_eq!(diags(out, FILM_MIXED).len(), 1, "{check}");
    }
}

/// 没有混合内容的铜层底片：没有诊断与标记，仍可给出 pass。
#[test]
fn clean_film_is_unchanged() {
    let top = etch_film("TOP", &["ANTI ETCH/TOP"], &copper(4000));
    let board = allegro_board(top, &[(5, 5), (8, 5)]);
    let out = measure(&board, &[]);
    assert_eq!(out["status"], "ok");
    assert_eq!(diags(&out, FILM_MIXED).len(), 0);
    let expected = clean(2.287_012, 200_000, 2_000_000);
    assert_eq!(values(&out, "TOP.art"), expected);
    let expected = clean(2.087_012, 200_000, 2_000_000);
    assert_eq!(values(&out, "BOTTOM.art"), expected);
    let out = spacing_and_holes(&board);
    assert_eq!(diags(&out, FILM_MIXED).len(), 0);
    for name in ["TOP.art", "BOTTOM.art"] {
        assert_eq!(
            verdict(&out, SPACING, name),
            json!(["pass", 1, 0, 0, []]),
            "{name}"
        );
        assert_eq!(
            verdict(&out, HOLES, name),
            json!(["pass", 2, 0, 0, []]),
            "{name}"
        );
    }
}
