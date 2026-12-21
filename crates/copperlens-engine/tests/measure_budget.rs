//! measure 工作量预算与线距性能回归：分阶段成本预检阻断对抗输入（SEC-003、SEC2-R1、SEC2-007）、
//! 面积与线距分开准入（PERF2-003）、limits 一路传入（PC3-4），以及线距在索引剪枝后的结果
//! （PERF-004 / PERF-005）、语料生成器与脚本逐字节对拍（MAINT2-017）及标定后断言。辅助函数与
//! tests/measure.rs 同名同实现。所有者：TASK-008、TASK-007、TASK-009

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::measure::budget::Limits;
use copperlens_engine::measure::config::{
    CERT_WORK_MAX, MEASURE_BYTES_PER_CERT_EDGE, MEASURE_BYTES_PER_OVERLAY_UNIT,
    MEASURE_LAYER_BYTES_MAX, MEASURE_LAYER_TICKS_MAX, MEASURE_PACKAGE_TICKS_MAX,
    MEASURE_PACKAGE_TICKS_PER_LAYER, MEASURE_TICKS_PER_CERT_EDGE, MEASURE_TICKS_PER_OVERLAY_UNIT,
    MEASURE_TICKS_PER_WINDING_VISIT,
};
use copperlens_engine::measure::{estimate_layers, run, run_with_limits};
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{MeasureKind, MeasureRequest};
use serde_json::Value;
use tempfile::TempDir;

fn scratch() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir")
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write test file");
    path
}

fn request(inputs: &[PathBuf], overrides: &[FileOverride], only: &[MeasureKind]) -> MeasureRequest {
    MeasureRequest {
        inputs: inputs.to_vec(),
        overrides: overrides.to_vec(),
        only: if only.is_empty() {
            MeasureKind::ALL.to_vec()
        } else {
            only.to_vec()
        },
        layer: Vec::new(),
    }
}

/// measure 的紧凑 JSON 文本（CLI --json 的 stdout）。
fn measure_text(inputs: &[PathBuf], overrides: &[FileOverride], only: &[MeasureKind]) -> String {
    let out = run(&request(inputs, overrides, only)).expect("measure succeeds");
    success_json("measure", out).expect("envelope serializes")
}

/// run_with_limits 的 measure 结果。
fn measure_limited(inputs: &[PathBuf], limits: &Limits) -> Value {
    measure_limited_only(inputs, &[], limits)
}

/// run_with_limits 的 measure 结果，只请求 only（为空时全部）。
fn measure_limited_only(inputs: &[PathBuf], only: &[MeasureKind], limits: &Limits) -> Value {
    let out = run_with_limits(&request(inputs, &[], only), limits).expect("measure succeeds");
    serde_json::from_str(&success_json("measure", out).expect("envelope serializes"))
        .expect("envelope is JSON")
}

fn measure(inputs: &[PathBuf]) -> Value {
    serde_json::from_str(&measure_text(inputs, &[], &[])).expect("envelope is JSON")
}

fn layer(out: &Value) -> &Value {
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 1, "{out}");
    &layers[0]
}

fn diags<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

fn interval(v: &Value) -> (i64, i64, i64) {
    let n = |k: &str| {
        v[k].as_i64()
            .unwrap_or_else(|| panic!("{k} is an integer: {v}"))
    };
    (n("lower"), n("value"), n("upper"))
}

/// 铜层 Gerber：顶层铜的 X2 角色 + 4.6 格式（坐标即 nm）+ body。
fn copper(body: &str) -> String {
    format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n")
}

/// 在 SR nx × ny（步长 0.5 mm）内 flash 一次直径 d 的圆光圈。
fn sr_flash(d: &str, nx: u32, ny: u32) -> String {
    copper(&format!(
        "%ADD10C,{d}*%\n%SRX{nx}Y{ny}I0.5J0.5*%\nD10*\nX0Y0D03*\n%SR*%\n"
    ))
}

/// 与 scripts/perf/gen-measure-cost.sh 逐字节相同的语料（kind 与参数同脚本：circles <side>、grid <n>、
/// stripes / hstripes <n> [<k>]、zig <segs> <pads> [<k>]、rrm <n> [<k>]、arcreg <n> <segs> [<k>]、
/// pour <rows> <segs> [<k>]、diag45 <tracks> <segs> [<k>]）。
fn gen_cost(kind: &str, args: &[i64]) -> String {
    let (n, m, k) = match (kind, args) {
        ("circles" | "grid", &[n]) => (n, 0, 1),
        ("stripes" | "hstripes" | "rrm", &[n]) => (n, 0, 1),
        ("stripes" | "hstripes" | "rrm", &[n, k]) => (n, 0, k),
        ("zig" | "arcreg" | "pour" | "diag45", &[n, m]) => (n, m, 1),
        ("zig" | "arcreg" | "pour" | "diag45", &[n, m, k]) => (n, m, k),
        _ => panic!("unknown corpus {kind} {args:?}"),
    };
    let side = match k {
        1 => "Top",
        3 => "Bot",
        _ => "Inr",
    };
    let mut t =
        format!("%TF.FileFunction,Copper,L{k},{side}*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n");
    let cols = |count: i64| (0..).find(|c| c * c >= count).expect("finite");
    let span = n * 100_000;
    match kind {
        "circles" => t.push_str(&format!(
            "%ADD10C,50*%\nD10*\n%SRX{n}Y{n}I0.01J0.01*%\nX0Y0D03*\n%SR*%\n"
        )),
        "grid" => t.push_str(&format!(
            "%ADD10C,0.05*%\nD10*\n%SRX1Y{n}I0J0.1*%\nX0Y0D02*\nX{span}Y0D01*\n%SR*%\n%SRX{n}Y1I0.1J0*%\nX0Y0D02*\nX0Y{span}D01*\n%SR*%\n"
        )),
        "stripes" => t.push_str(&format!(
            "%ADD10C,0.05*%\nD10*\n%SRX{n}Y1I0.1J0*%\nX0Y0D02*\nX0Y100000000D01*\n%SR*%\n"
        )),
        "hstripes" => t.push_str(&format!(
            "%ADD10C,0.05*%\nD10*\n%SRX1Y{n}I0J0.1*%\nX0Y0D02*\nX100000000Y0D01*\n%SR*%\n"
        )),
        "rrm" => {
            t.push_str("%AMRoundRect*0 Rectangle with rounded corners*4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*1,1,$1+$1,$2,$3*1,1,$1+$1,$4,$5*1,1,$1+$1,$6,$7*1,1,$1+$1,$8,$9*20,1,$1+$1,$2,$3,$4,$5,0*20,1,$1+$1,$4,$5,$6,$7,0*20,1,$1+$1,$6,$7,$8,$9,0*20,1,$1+$1,$8,$9,$2,$3,0*%\n");
            t.push_str("%ADD12RoundRect,0.094000X-0.156000X-0.156000X0.156000X-0.156000X0.156000X0.156000X-0.156000X0.156000*%\nD12*\n");
            let c = cols(n);
            for p in 0..n {
                t.push_str(&format!(
                    "X{}Y{}D03*\n",
                    (p % c) * 1_000_000,
                    (p / c) * 1_000_000
                ));
            }
        }
        "arcreg" => {
            let r = 2_000_000;
            let q = m / 4;
            let quarter: Vec<(i64, i64)> = (0..=q)
                .map(|j| {
                    let d = q * q + j * j;
                    (
                        (2 * r * (q * q - j * j) + d) / (2 * d),
                        (2 * r * 2 * q * j + d) / (2 * d),
                    )
                })
                .collect();
            let c = cols(n);
            t.push_str("G75*\nG03*\n");
            for p in 0..n {
                let (cx, cy) = ((p % c) * 5_000_000, (p / c) * 5_000_000);
                let (mut px, mut py) = (cx + r, cy);
                t.push_str(&format!("G36*\nX{px}Y{py}D02*\n"));
                for s in 1..=m {
                    let quad = (s - 1) / q;
                    let (mut x, mut y) = quarter[usize::try_from(s - quad * q).expect("index")];
                    for _ in 0..quad {
                        (x, y) = (-y, x);
                    }
                    t.push_str(&format!(
                        "X{}Y{}I{}J{}D01*\n",
                        cx + x,
                        cy + y,
                        cx - px,
                        cy - py
                    ));
                    (px, py) = (cx + x, cy + y);
                }
                t.push_str("G37*\n");
            }
        }
        "pour" => {
            // round(r · cos(jπ/16))，j = 0..8；sin(jπ/16) 取 C[8 − j]
            const C400: [i64; 9] = [
                400_000, 392_314, 369_552, 332_588, 282_843, 222_228, 153_073, 78_036, 0,
            ];
            const C550: [i64; 9] = [
                550_000, 539_432, 508_134, 457_308, 388_909, 305_564, 210_476, 107_300, 0,
            ];
            let cos550 = |j: usize| match j % 32 {
                j @ 0..=8 => C550[j],
                j @ 9..=16 => -C550[16 - j],
                j @ 17..=24 => -C550[j - 16],
                j => C550[32 - j],
            };
            let (w, h, step) = (100_000_000, n * 4_800_000 + 2_000_000, 20_000_000 / m);
            let row_y = |r: i64| 3_400_000 + r * 4_800_000;
            let bus_x = |b: i64| 1_000_000 + b * 24_500_000;
            let via_x = |b: i64, vi: i64| bus_x(b) + 20_000_000 + 875_000 + vi * 550_000;
            t.push_str("%ADD10C,0.2*%\n%ADD11C,0.6*%\nD11*\n");
            for r in 0..n {
                for b in 0..4 {
                    for vi in 0..6 {
                        t.push_str(&format!("X{}Y{}D03*\n", via_x(b, vi), row_y(r)));
                    }
                }
            }
            t.push_str("D10*\n");
            let mut last = None;
            for r in 0..n {
                for b in 0..4 {
                    for tr in 0..8 {
                        let y = row_y(r) - 1_400_000 + tr * 400_000;
                        for s in 0..m {
                            let (a, c) = (bus_x(b) + s * step, bus_x(b) + (s + 1) * step);
                            if last != Some((a, y)) {
                                t.push_str(&format!("X{a}Y{y}D02*\n"));
                            }
                            t.push_str(&format!("X{c}Y{y}D01*\n"));
                            last = Some((c, y));
                        }
                    }
                }
            }
            let out = |t: &mut String, (x, y): (i64, i64)| t.push_str(&format!("X{x}Y{y}D01*\n"));
            t.push_str("G36*\nX0Y0D02*\n");
            for p in [(w, 0), (w, h), (0, h)] {
                out(&mut t, p);
            }
            let (hh, rr) = (1_800_000, 400_000);
            for r in (0..n).rev() {
                let cy = row_y(r);
                let (top, bot) = (cy + hh - rr, cy - hh + rr);
                // 本行的孔按最左 x 升序：每条总线的圆角矩形孔（38 点，最右点下标 19），接着其右侧 6 个过孔
                // 圆孔（32 点，最右点下标 16）；点序都从最左点起顺时针
                let mut holes: Vec<(Vec<(i64, i64)>, usize)> = Vec::new();
                for b in 0..4 {
                    let (hx0, hx1) = (bus_x(b) - 400_000, bus_x(b) + 20_000_000 + 400_000);
                    let mut p = vec![(hx0, cy), (hx0, top)];
                    p.extend((1..8).map(|j| (hx0 + rr - C400[j], top + C400[8 - j])));
                    p.extend([(hx0 + rr, cy + hh), (hx1 - rr, cy + hh)]);
                    p.extend((1..8).map(|j| (hx1 - rr + C400[8 - j], top + C400[j])));
                    p.extend([(hx1, top), (hx1, cy), (hx1, bot)]);
                    p.extend((1..8).map(|j| (hx1 - rr + C400[j], bot - C400[8 - j])));
                    p.extend([(hx1 - rr, cy - hh), (hx0 + rr, cy - hh)]);
                    p.extend((1..8).map(|j| (hx0 + rr - C400[8 - j], bot - C400[j])));
                    p.push((hx0, bot));
                    holes.push((p, 19));
                    for vi in 0..6 {
                        let vx = via_x(b, vi);
                        let p = (0..32).map(|j| (vx - cos550(j), cy + cos550(j + 24)));
                        holes.push((p.collect(), 16));
                    }
                }
                out(&mut t, (0, cy));
                for (p, ri) in &holes {
                    for &q in &p[..=*ri] {
                        out(&mut t, q);
                    }
                }
                for (p, ri) in holes.iter().rev() {
                    for &q in p[*ri..].iter().chain(&p[..1]) {
                        out(&mut t, q);
                    }
                }
                out(&mut t, (0, cy));
            }
            out(&mut t, (0, 0));
            t.push_str("G37*\n");
        }
        "diag45" => {
            // 2 mm 段长的 45° 偏移 d 与 0.4 mm 垂直节距的偏移 p（nm，取整）
            let (d, p) = (1_414_214, 282_843);
            t.push_str("%ADD10C,0.2*%\nD10*\n");
            for i in 0..n {
                let (bus, tr) = (i / 16, i % 16);
                let x0 = (bus % 20) * (m * 2_000_000 + 8_000_000) - tr * p;
                let y0 = (bus / 20) * 14_100_000 + tr * p;
                t.push_str(&format!("X{x0}Y{y0}D02*\n"));
                for j in 1..=m {
                    t.push_str(&format!("X{}Y{}D01*\n", x0 + j * d, y0 + j * d));
                }
            }
        }
        _ => {
            t.push_str("%ADD10C,0.6*%\n%ADD11C,0.2*%\nD10*\n");
            let c = cols(m);
            for p in 0..m {
                t.push_str(&format!(
                    "X{}Y{}D03*\n",
                    (p % c) * 1_000_000,
                    -5_000_000 - (p / c) * 1_000_000
                ));
            }
            t.push_str("D11*\n");
            let (mut x, mut y, mut up) = (0, 0, false);
            for s in 0..n {
                if s % 200 == 0 {
                    y = (s / 200) * 600_000;
                    x = 0;
                    up = false;
                    t.push_str(&format!("X0Y{y}D02*\n"));
                }
                if s % 2 == 0 {
                    x += 1_000_000;
                } else {
                    x += 200_000;
                    up = !up;
                }
                t.push_str(&format!("X{x}Y{}D01*\n", y + if up { 200_000 } else { 0 }));
            }
        }
    }
    t.push_str("M02*\n");
    t
}

/// 只请求 only（为空时全部）的单层结果。
fn measure_cost(kind: &str, args: &[i64], only: &[MeasureKind]) -> Value {
    let dir = scratch();
    let path = write(dir.path(), "cost.gbr", &gen_cost(kind, args));
    serde_json::from_str(&measure_text(&[path], &[], only)).expect("envelope is JSON")
}

fn codes(out: &Value) -> Vec<&str> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

fn affected(d: &Value) -> Vec<&str> {
    d["affected_outputs"]
        .as_array()
        .expect("affected_outputs")
        .iter()
        .map(|o| o.as_str().expect("output path"))
        .collect()
}

/// 与 scripts/perf/gen-spacing.sh 相同的语料（kind 为 saw / sawc / pour / pourR）。
fn gen_spacing(kind: &str, n: i64) -> String {
    let mut t = String::from(
        "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.8*%\n%ADD11C,0.4*%\n%ADD12C,0.1*%\nG01*\n",
    );
    let line = |t: &mut String, x: i64, y: i64, d: &str| t.push_str(&format!("X{x}Y{y}{d}*\n"));
    if kind == "saw" || kind == "sawc" {
        let w = 2 * n * 50_000;
        for (base, edge, odd, even) in [
            (0, 1_000_000, 100_000, 0),
            (3_000_000, 1_250_000, 0, 100_000),
        ] {
            t.push_str("G36*\n");
            line(&mut t, 0, base, "D02");
            line(&mut t, w, base, "D01");
            for k in (0..=2 * n).rev() {
                let y = edge + if k % 2 == 1 { odd } else { even };
                line(&mut t, k * 50_000, y, "D01");
            }
            line(&mut t, 0, base, "D01");
            t.push_str("G37*\n");
        }
        if kind == "sawc" {
            t.push_str("%LPC*%\nD12*\n");
            line(&mut t, w + 50_000_000, 0, "D03");
        }
    } else {
        let side = 2 * n * 1_000_000;
        t.push_str("G36*\n");
        line(&mut t, 0, 0, "D02");
        line(&mut t, side, 0, "D01");
        line(&mut t, side, side, "D01");
        line(&mut t, 0, side, "D01");
        line(&mut t, 0, 0, "D01");
        t.push_str("G37*\n");
        for header in ["%LPC*%\nD10*\n", "%LPD*%\nD11*\n"] {
            t.push_str(header);
            for j in 0..n {
                for i in 0..n {
                    line(
                        &mut t,
                        (2 * i + 1) * 1_000_000,
                        (2 * j + 1) * 1_000_000,
                        "D03",
                    );
                }
            }
        }
        if kind == "pourR" {
            line(&mut t, side + 5_000_000, 0, "D03");
            line(&mut t, side + 5_500_000, 0, "D03");
        }
    }
    t.push_str("M02*\n");
    t
}

fn min_spacing_of(kind: &str, n: i64) -> Value {
    let dir = scratch();
    let path = write(dir.path(), "spacing.gbr", &gen_spacing(kind, n));
    let text = measure_text(&[path], &[], &[MeasureKind::MinSpacing]);
    let out: Value = serde_json::from_str(&text).expect("envelope is JSON");
    layer(&out)["min_spacing"].clone()
}

#[test]
fn measure_work_budget_blocks_sr_of_small_pads() {
    // 前提：即使取各权重区间下端（证书每边 800 tick），证书 tick 也超过单层上限区间上端（30e9）
    let pad = copperlens_geom::expand::Item {
        polarity: copperlens_model::graphics::Polarity::Dark,
        shape: copperlens_geom::expand::Shape::Circle {
            center: copperlens_model::nm::Point {
                x: copperlens_model::nm::Nm(0),
                y: copperlens_model::nm::Nm(0),
            },
            diameter: copperlens_model::nm::Nm(300_000),
        },
        origin: copperlens_geom::expand::ItemOrigin {
            object: 0,
            instance: 0,
            pos: copperlens_model::graphics::SrcPos {
                byte_start: 0,
                byte_end: 0,
                line: 1,
                col: 1,
            },
            aperture: None,
            kind: copperlens_geom::expand::ItemKind::Flash,
            attrs: copperlens_model::attrs::AttrSetId::EMPTY,
            block: None,
        },
    };
    let e: u64 = copperlens_geom::polygon::polygonize(&pad)
        .expect("polygonize")
        .contours
        .iter()
        .map(|c| c.len() as u64)
        .sum();
    let mut side = 600u64;
    while side * side * e * 800 <= 30_000_000_000 {
        side += 1;
    }
    assert!(side * side * e * 800 > 30_000_000_000);
    let side = u32::try_from(side).expect("small");

    let dir = scratch();
    let path = write(dir.path(), "pads.gbr", &sr_flash("0.3", side, side));
    let out: Value = serde_json::from_str(&measure_text(&[path], &[], &[MeasureKind::CopperArea]))
        .expect("envelope is JSON");
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert_eq!(affected(found[0]), ["layer:pads.gbr/copper_area"]);
    // compose 没有被调用：没有任何 geom_* 诊断
    let codes = codes(&out);
    assert!(codes.iter().all(|c| !c.starts_with("geom_")), "{codes:?}");
}

#[test]
fn cost_blocks_overlapping_circle_flashes() {
    let out = measure_cost("circles", &[60], &[]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    let outputs = affected(found[0]);
    assert!(
        outputs.contains(&"layer:cost.gbr/copper_area"),
        "{outputs:?}"
    );
    assert!(
        outputs.contains(&"layer:cost.gbr/min_spacing"),
        "{outputs:?}"
    );
    let codes = codes(&out);
    assert!(codes.iter().all(|c| !c.starts_with("geom_")), "{codes:?}");
}

#[test]
fn certificate_cost_blocks_area_of_400_circles() {
    let out = measure_cost("circles", &[20], &[MeasureKind::CopperArea]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert_eq!(affected(found[0]), ["layer:cost.gbr/copper_area"]);
}

#[test]
fn crossing_cost_blocks_stroke_grid() {
    let out = measure_cost("grid", &[2000], &[]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    assert!(
        !diags(&out, "measure_work_budget_exceeded").is_empty(),
        "{out}"
    );
}

#[test]
fn sweep_fragments_block_horizontal_stripes() {
    let out = measure_cost("hstripes", &[60_000], &[]);
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert!(!found.is_empty(), "{out}");
    assert!(
        found.iter().any(|d| d["message"]
            .as_str()
            .is_some_and(|m| m.contains("sweep fragments"))),
        "{out}"
    );
}

/// 两个不相交的 C0.6 flash。
fn two_pads(dir: &Path) -> PathBuf {
    write(
        dir,
        "two.gbr",
        &copper("%ADD10C,0.6*%\nD10*\nX0Y0D03*\nX2000000Y0D03*\n"),
    )
}

#[test]
fn limits_propagate_to_layer_admission() {
    let dir = scratch();
    let path = two_pads(dir.path());
    let limited = measure_limited(
        std::slice::from_ref(&path),
        &Limits {
            layer_ticks: 1,
            ..Limits::DEFAULT
        },
    );
    let l = layer(&limited);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(l["min_spacing"].is_null(), "{l}");
    assert!(!diags(&limited, "measure_work_budget_exceeded").is_empty());

    let normal = measure(&[path]);
    assert!(!layer(&normal)["copper_area"].is_null(), "{normal}");
}

#[test]
fn limits_propagate_to_certificate_net() {
    let dir = scratch();
    let path = two_pads(dir.path());
    let out = measure_limited(
        &[path],
        &Limits {
            cert_work_max: 1,
            ..Limits::DEFAULT
        },
    );
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    assert!(!l["min_spacing"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert_eq!(found.len(), 1, "{out}");
    assert!(
        found[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("area certificate")),
        "{out}"
    );
}

/// 包级准入只看已结算余量（PERF3-003，EC-1 = A）：包级上限 1 tick 远小于单层预测，第一层照常出数
/// （余量 1 > 0），结算后余量截到 0，第二层按包级拒绝——与预测和实际工作量的大小无关。
/// 两个同样的小铜层 l1.gbr / l2.gbr。
fn two_small_layers(dir: &TempDir) -> [PathBuf; 2] {
    let body = "%ADD10C,0.6*%\nD10*\nX0Y0D03*\nX2000000Y0D03*\n";
    let l1 = write(dir.path(), "l1.gbr", &copper(body));
    let l2 = write(
        dir.path(),
        "l2.gbr",
        &copper(body).replace("Copper,L1,Top", "Copper,L2,Bot"),
    );
    [l1, l2]
}

#[test]
fn package_admission_ignores_prediction() {
    let dir = scratch();
    let out = measure_limited(
        &two_small_layers(&dir),
        &Limits {
            package_ticks: 1,
            package_ticks_per_layer: 0,
            ..Limits::DEFAULT
        },
    );
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 2, "{out}");
    assert_eq!(layers[0]["path"], "l1.gbr", "{out}");
    assert_eq!(layers[1]["path"], "l2.gbr", "{out}");
    assert!(!layers[0]["copper_area"].is_null(), "{out}");
    assert!(!layers[0]["min_spacing"].is_null(), "{out}");
    assert!(layers[1]["copper_area"].is_null(), "{out}");
    assert!(layers[1]["min_spacing"].is_null(), "{out}");
    let found = diags(&out, "measure_work_budget_exceeded");
    let package: Vec<&&Value> = found
        .iter()
        .filter(|d| {
            d["message"]
                .as_str()
                .is_some_and(|m| m.contains("(0 left in this command)"))
        })
        .collect();
    assert_eq!(package.len(), 1, "{out}");
    let outputs = affected(package[0]);
    assert!(outputs.contains(&"layer:l2.gbr/copper_area"), "{outputs:?}");
    assert!(outputs.contains(&"layer:l2.gbr/min_spacing"), "{outputs:?}");
    assert!(
        found
            .iter()
            .all(|d| affected(d).iter().all(|o| !o.starts_with("layer:l1.gbr/"))),
        "{out}"
    );
}

/// 包级上限按参与测量的铜层数取 max(下限, n × 每层配额)（ISS-20261218-017）：下限为 1 时，每层配额
/// 让两层都准入。
#[test]
fn package_budget_scales_with_copper_layers() {
    let dir = scratch();
    let out = measure_limited(
        &two_small_layers(&dir),
        &Limits {
            package_ticks: 1,
            package_ticks_per_layer: MEASURE_LAYER_TICKS_MAX,
            ..Limits::DEFAULT
        },
    );
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 2, "{out}");
    for l in layers {
        assert!(!l["copper_area"].is_null(), "{out}");
        assert!(!l["min_spacing"].is_null(), "{out}");
    }
    assert!(
        diags(&out, "measure_work_budget_exceeded").is_empty(),
        "{out}"
    );
}

#[test]
fn spacing_sawtooth_pours_tip_gap() {
    for (kind, method) in [("saw", "polygon_e6"), ("sawc", "boolean_e6")] {
        let v = min_spacing_of(kind, 200);
        assert_eq!(v["value"], 150_000, "{kind}: {v}");
        assert_eq!(v["method"], method, "{kind}: {v}");
        let (lower, value, upper) = interval(&v);
        assert!(lower <= value && value <= upper, "{kind}: {v}");
    }
}

#[test]
fn spacing_pad_in_pour_islands_min_is_pair() {
    let v = min_spacing_of("pourR", 4);
    assert_eq!(v["value"], 100_000, "{v}");
    assert_eq!(v["method"], "boolean_e6", "{v}");
}

/// `bash <script> <args>` 的 stdout（工作区根目录下的脚本）；30 s 内未退出时 kill 并 panic。
#[cfg(unix)]
fn script_stdout(script: &str, args: &[String]) -> String {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("bash")
        .arg(root.join(script))
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn bash");
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        stdout.read_to_string(&mut text).expect("read stdout");
        text
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for bash") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill bash");
            child.wait().expect("reap bash");
            panic!("{script} {args:?} did not exit within 30 s");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{script} {args:?}: {status}");
    reader.join().expect("reader thread")
}

#[cfg(unix)]
#[test]
fn gen_spacing_matches_script() {
    for kind in ["saw", "sawc", "pour", "pourR"] {
        for n in [3, 17] {
            let script = script_stdout(
                "scripts/perf/gen-spacing.sh",
                &[kind.to_owned(), n.to_string()],
            );
            assert!(script == gen_spacing(kind, n), "{kind} {n}");
        }
    }
}

#[cfg(unix)]
#[test]
fn cost_corpus_matches_script() {
    let cases: [(&str, &[i64]); 14] = [
        ("circles", &[3]),
        ("grid", &[4]),
        ("stripes", &[5]),
        ("stripes", &[5, 2]),
        ("hstripes", &[5]),
        ("zig", &[7, 5]),
        ("zig", &[7, 5, 3]),
        ("rrm", &[5]),
        ("arcreg", &[2, 8]),
        ("arcreg", &[1, 12, 3]),
        ("pour", &[1, 5]),
        ("pour", &[2, 10, 4]),
        ("diag45", &[17, 3]),
        ("diag45", &[40, 2, 3]),
    ];
    for (kind, args) in cases {
        let mut argv = vec![kind.to_owned()];
        argv.extend(args.iter().map(i64::to_string));
        let script = script_stdout("scripts/perf/gen-measure-cost.sh", &argv);
        assert!(script == gen_cost(kind, args), "{kind} {args:?}");
    }
}

/// 全部上限按 1/100 等比缩放：竖直 stripes 的各成本项与证书工作量都随条数线性，stripes 600 在 1/100
/// 上限下的判定与 stripes 60000 在全尺寸上限下相同（全尺寸由 release 判据覆盖，PC3-2）。
fn limits_1_100() -> Limits {
    Limits {
        layer_ticks: MEASURE_LAYER_TICKS_MAX / 100,
        layer_bytes: MEASURE_LAYER_BYTES_MAX / 100,
        package_ticks: MEASURE_PACKAGE_TICKS_MAX / 100,
        package_ticks_per_layer: MEASURE_PACKAGE_TICKS_PER_LAYER / 100,
        cert_work_max: CERT_WORK_MAX / 100,
    }
}

#[test]
fn stripes_area_blocked_at_scale_1_100() {
    let dir = scratch();
    let path = write(dir.path(), "cost.gbr", &gen_cost("stripes", &[600]));
    let out = measure_limited_only(&[path], &[MeasureKind::CopperArea], &limits_1_100());
    let l = layer(&out);
    assert!(l["copper_area"].is_null(), "{l}");
    let found = diags(&out, "measure_work_budget_exceeded");
    assert!(
        found
            .iter()
            .any(|d| affected(d).contains(&"layer:cost.gbr/copper_area")),
        "{out}"
    );
}

#[test]
fn three_stripe_layers_area_blocked_at_scale_1_100() {
    let dir = scratch();
    let paths: Vec<PathBuf> = (1..=3)
        .map(|k| {
            write(
                dir.path(),
                &format!("s{k}.gbr"),
                &gen_cost("stripes", &[600, k]),
            )
        })
        .collect();
    let out = measure_limited_only(&paths, &[MeasureKind::CopperArea], &limits_1_100());
    let layers = out["data"]["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), 3, "{out}");
    let found = diags(&out, "measure_work_budget_exceeded");
    for l in layers {
        assert!(l["copper_area"].is_null(), "{l}");
        let wanted = format!("layer:{}/copper_area", l["path"].as_str().expect("path"));
        assert!(
            found.iter().any(|d| affected(d).contains(&wanted.as_str())),
            "{wanted}: {out}"
        );
    }
}

#[test]
fn stripes_spacing_known_at_scale_1_100() {
    let dir = scratch();
    let path = write(dir.path(), "cost.gbr", &gen_cost("stripes", &[600]));
    let out = measure_limited_only(&[path], &[], &limits_1_100());
    let v = &layer(&out)["min_spacing"];
    if v.is_null() {
        let found = diags(&out, "measure_work_budget_exceeded");
        assert!(
            found
                .iter()
                .any(|d| affected(d).contains(&"layer:cost.gbr/min_spacing")),
            "{out}"
        );
    } else {
        assert!(v.get("not_applicable").is_none(), "{v}");
        let (lower, value, upper) = interval(v);
        assert!(lower <= value && value <= upper, "{v}");
    }
}

/// GAP-1 语料（与 scripts/ci/gen-c4-scale.sh 同一布局：100 × 100 个 C0.6 flash + 134 条 C0.25 走线）。
fn gap1() -> String {
    let mut t = String::from(
        "%TF.FileFunction,Copper,L1,Top*%\n%TF.FilePolarity,Positive*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.600000*%\n%ADD11C,0.250000*%\nG75*\nG01*\nD10*\n",
    );
    for j in 0..100 {
        for i in 0..100 {
            t.push_str(&format!("X{}Y{}D03*\n", i * 1_000_000, j * 1_000_000));
        }
    }
    t.push_str("D11*\n");
    for j in 0..100 {
        t.push_str(&format!("X0Y{0}D02*\nX99000000Y{0}D01*\n", j * 1_000_000));
    }
    for i in (0..100).step_by(3) {
        t.push_str(&format!("X{0}Y0D02*\nX{0}Y99000000D01*\n", i * 1_000_000));
    }
    t.push_str("M02*\n");
    t
}

/// 真实形态语料（只估计、不合成）的预测在 0.95 × 上限内（用户裁定：TASK-009 余量判据由 0.85 放宽为
/// 0.95）：z28k、rrm8000、arcreg 40 100、GAP-1 与 z50k（R3，UDP-1 = (a′) 且 UDP-2 = 4 GiB，不在 (b) 分支），
/// 以及第四轮 gap-fix 的整数形态语料 pour 18 10、pour 18 5（KiCad fractured 铺铜）与 diag45 3200 5（45° 走线）。
#[test]
fn realistic_estimates_fit_under_095_cap() {
    let dir = scratch();
    let mut paths = vec![write(dir.path(), "gap1.gbr", &gap1())];
    for (name, kind, args) in [
        ("z28k.gbr", "zig", &[28_000, 3_000][..]),
        ("z50k.gbr", "zig", &[50_000, 3_000][..]),
        ("rrm8000.gbr", "rrm", &[8_000][..]),
        ("arcreg.gbr", "arcreg", &[40, 100][..]),
        ("pour18x10.gbr", "pour", &[18, 10][..]),
        ("pour18x5.gbr", "pour", &[18, 5][..]),
        ("diag45.gbr", "diag45", &[3200, 5][..]),
    ] {
        paths.push(write(dir.path(), name, &gen_cost(kind, args)));
    }
    for path in paths {
        let layers = estimate_layers(&request(std::slice::from_ref(&path), &[], &[]))
            .expect("estimate succeeds");
        assert_eq!(layers.len(), 1, "{}", path.display());
        let (name, c) = &layers[0];
        let ticks = c.compose_ticks() + c.certificate_ticks();
        let bytes = c.compose_bytes() + c.certificate_bytes();
        eprintln!("{name}: {c:?} ticks {ticks} bytes {bytes}");
        assert!(c.compose_complete && c.certificate_complete, "{name}");
        assert!(
            u128::from(ticks) * 100 <= u128::from(MEASURE_LAYER_TICKS_MAX) * 95,
            "{name}: {ticks} ticks"
        );
        assert!(
            u128::from(bytes) * 100 <= u128::from(MEASURE_LAYER_BYTES_MAX) * 95,
            "{name}: {bytes} bytes"
        );
    }
}

/// 9 个常量在 S-D 登记的区间内（区间与 docs/spikes/S-D.md 的 measure 工作量计量（plan 登记）一致）。
#[test]
fn constants_within_registered_ranges() {
    const GIB: u64 = 1 << 30;
    for (name, value, lo, hi) in [
        (
            "MEASURE_TICKS_PER_OVERLAY_UNIT",
            MEASURE_TICKS_PER_OVERLAY_UNIT,
            300,
            1_500,
        ),
        (
            "MEASURE_TICKS_PER_CERT_EDGE",
            MEASURE_TICKS_PER_CERT_EDGE,
            800,
            4_000,
        ),
        (
            "MEASURE_TICKS_PER_WINDING_VISIT",
            MEASURE_TICKS_PER_WINDING_VISIT,
            5,
            40,
        ),
        (
            "MEASURE_BYTES_PER_OVERLAY_UNIT",
            MEASURE_BYTES_PER_OVERLAY_UNIT,
            100,
            250,
        ),
        (
            "MEASURE_BYTES_PER_CERT_EDGE",
            MEASURE_BYTES_PER_CERT_EDGE,
            300,
            700,
        ),
        (
            "MEASURE_LAYER_TICKS_MAX",
            MEASURE_LAYER_TICKS_MAX,
            15_000_000_000,
            30_000_000_000,
        ),
        (
            "MEASURE_LAYER_BYTES_MAX",
            MEASURE_LAYER_BYTES_MAX,
            2 * GIB,
            4 * GIB,
        ),
        (
            "MEASURE_PACKAGE_TICKS_MAX",
            MEASURE_PACKAGE_TICKS_MAX,
            45_000_000_000,
            90_000_000_000,
        ),
        (
            "MEASURE_PACKAGE_TICKS_PER_LAYER",
            MEASURE_PACKAGE_TICKS_PER_LAYER,
            10_000_000_000,
            MEASURE_LAYER_TICKS_MAX,
        ),
        ("CERT_WORK_MAX", CERT_WORK_MAX, 200_000_000, 2_400_000_000),
    ] {
        assert!(
            (lo..=hi).contains(&value),
            "{name}={value} not in [{lo}, {hi}]"
        );
    }
    assert!(
        u128::from(CERT_WORK_MAX) * u128::from(MEASURE_TICKS_PER_WINDING_VISIT)
            <= u128::from(MEASURE_LAYER_TICKS_MAX) * 3 / 2
    );
}
