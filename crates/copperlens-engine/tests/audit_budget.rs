//! audit 阻焊 / 丝印层（aux 层）的语料与预算复测：语料生成器与脚本逐字节对拍、代表性 aux 层经真实
//! 极性闸门准备后的合成 tick（只打印，14e9 配额由人工判读）、带 aux 层的 audit 包输出确定。
//! 所有者：TASK-008

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::prepare::{layer_output, prepare, LayerGeometry, PreparedLayer};
use copperlens_engine::audit::run;
use copperlens_engine::load::load_board;
use copperlens_engine::measure::budget::Limits;
use copperlens_model::diag::{DiagCode, GeomCode, MeasureCode};
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest, ProfileId};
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

fn params(inputs: &[PathBuf], checks: &[AuditCheck]) -> AuditParams {
    AuditParams {
        inputs: inputs.to_vec(),
        overrides: Vec::new(),
        profile: Some(ProfileId::Jlcpcb),
        profile_file: None,
        copper_weight: None,
        mask_color: None,
        edge_type: None,
        checks: checks.to_vec(),
        layer: Vec::new(),
    }
}

/// 与 scripts/perf/gen-audit-aux.sh 逐字节相同的语料：maskpads <rows> <cols> <pitch_um> 与
/// legendtext <rows> <chars>，side 为 "top" 或 "bottom"。
fn gen_aux(kind: &str, args: &[i64], side: &str) -> String {
    let side = match side {
        "top" => "Top",
        "bottom" => "Bot",
        _ => panic!("unknown side {side}"),
    };
    let mut t = String::from("%TF.GenerationSoftware,copperlens-gen,audit-aux,1*%\n");
    match (kind, args) {
        ("maskpads", &[rows, cols, pitch_um]) => {
            t.push_str(&format!(
                "%TF.FileFunction,Soldermask,{side}*%\n%TF.FilePolarity,Negative*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n%ADD10R,1.600000X1.600000*%\n%ADD11C,1.000000*%\n"
            ));
            let pitch = pitch_um * 1000;
            let mut cur = -1;
            for r in 0..rows {
                for q in 0..cols {
                    let d = 10 + (r + q) % 2;
                    if d != cur {
                        t.push_str(&format!("D{d}*\n"));
                        cur = d;
                    }
                    t.push_str(&format!("X{}Y{}D03*\n", q * pitch, r * pitch));
                }
            }
        }
        ("legendtext", &[rows, chars]) => {
            // 字形 "2" 的 6 个点（µm，相对字原点）
            const GLYPH: [(i64, i64); 6] = [
                (0, 1000),
                (600, 1000),
                (600, 500),
                (0, 500),
                (0, 0),
                (600, 0),
            ];
            t.push_str(&format!(
                "%TF.FileFunction,Legend,{side}*%\n%TF.FilePolarity,Positive*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n%ADD10C,0.150000*%\nD10*\n"
            ));
            for r in 0..rows {
                for q in 0..chars {
                    let (x0, y0) = (q * 800_000, r * 1_200_000);
                    for (j, (gx, gy)) in GLYPH.iter().enumerate() {
                        let op = if j == 0 { "D02" } else { "D01" };
                        t.push_str(&format!("X{}Y{}{op}*\n", x0 + gx * 1000, y0 + gy * 1000));
                    }
                }
            }
        }
        _ => panic!("unknown corpus {kind} {args:?}"),
    }
    t.push_str("M02*\n");
    t
}

/// 小规模 zig 形态铜层（C0.6 焊盘 + C0.2 锯齿走线，形态同 gen-measure-cost.sh zig）：pads 个焊盘、
/// segs 段走线，layer 为 FileFunction 的 Copper 字段（如 "L1,Top"）。
fn zig_copper(segs: i64, pads: i64, layer: &str) -> String {
    let mut t = format!(
        "%TF.FileFunction,Copper,{layer}*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n%ADD10C,0.6*%\n%ADD11C,0.2*%\nD10*\n"
    );
    let cols = (0..).find(|c| c * c >= pads).expect("finite");
    for p in 0..pads {
        t.push_str(&format!(
            "X{}Y{}D03*\n",
            (p % cols) * 1_000_000,
            -5_000_000 - (p / cols) * 1_000_000
        ));
    }
    t.push_str("D11*\n");
    let (mut x, mut y, mut up) = (0, 0, false);
    for s in 0..segs {
        if s % 200 == 0 {
            (x, y, up) = (0, (s / 200) * 600_000, false);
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
    t.push_str("M02*\n");
    t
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
fn aux_corpus_matches_script() {
    let cases: [(&str, &[i64], &str); 5] = [
        ("maskpads", &[2, 2, 2540], "top"),
        ("maskpads", &[3, 5, 1000], "bottom"),
        ("maskpads", &[1, 1, 7], "top"),
        ("legendtext", &[2, 3], "top"),
        ("legendtext", &[1, 4], "bottom"),
    ];
    for (kind, args, side) in cases {
        let mut argv = vec![kind.to_owned()];
        argv.extend(args.iter().map(i64::to_string));
        argv.push(side.to_owned());
        let script = script_stdout("scripts/perf/gen-audit-aux.sh", &argv);
        assert!(
            script == gen_aux(kind, args, side),
            "{kind} {args:?} {side}"
        );
    }
}

/// aux 层 geometry 为 Ready，或为 Blocked 且有预算诊断阻断该层的 check 输出。
fn assert_ready_or_budget_blocked(
    layer: &PreparedLayer<'_>,
    check: AuditCheck,
    diags: &[copperlens_model::diag::Diagnostic],
) {
    match layer.geometry {
        LayerGeometry::Ready { .. } => {}
        LayerGeometry::Blocked => {
            let budget = [
                DiagCode::from(MeasureCode::WorkBudgetExceeded),
                DiagCode::from(GeomCode::PackageBudgetExceeded),
            ];
            let output = layer_output(layer.path, check);
            assert!(
                diags
                    .iter()
                    .any(|d| budget.contains(&d.code) && d.affected_outputs.contains(&output)),
                "{} is blocked without a budget diagnostic for {output}: {diags:?}",
                layer.path
            );
        }
        LayerGeometry::Skipped => panic!("{} was not prepared", layer.path),
    }
}

/// 代表性 aux 层（maskpads 60 60 2540 top、legendtext 100 120 top）经真实闸门准备；每层打印一行
/// `AUX-TICKS <path> <compose_ticks>`，与 MEASURE_PACKAGE_TICKS_PER_LAYER（14e9）的比较由人工判读
/// （CP-AUX-QUOTA），这里只断言正确性性质。
#[test]
fn aux_representative_layers_report_ticks() {
    let dir = scratch();
    let inputs = vec![
        write(
            dir.path(),
            "mask_top.gbr",
            &gen_aux("maskpads", &[60, 60, 2540], "top"),
        ),
        write(
            dir.path(),
            "legend_top.gbr",
            &gen_aux("legendtext", &[100, 120], "top"),
        ),
    ];
    let loaded = load_board(&inputs, &[]).expect("loads");
    let mut diags = Vec::new();
    let checks = [AuditCheck::MaskBridge, AuditCheck::SilkOverPad];
    let (pkg, _budget) = prepare(
        &loaded,
        &params(&inputs, &checks),
        &Limits::DEFAULT,
        &mut diags,
    );
    assert_eq!(pkg.masks.len(), 1, "{:?}", loaded.diagnostics);
    assert_eq!(pkg.legends.len(), 1, "{:?}", loaded.diagnostics);
    for mask in &pkg.masks {
        assert_ready_or_budget_blocked(mask, AuditCheck::MaskBridge, &diags);
        println!("AUX-TICKS {} {}", mask.path, mask.compose_ticks);
    }
    for legend in &pkg.legends {
        assert_ready_or_budget_blocked(legend, AuditCheck::SilkOverPad, &diags);
        println!("AUX-TICKS {} {}", legend.path, legend.compose_ticks);
    }
}

/// 2 层小 zig 铜 + 2 阻焊 + 2 丝印的包，全部检查的 audit 两次输出逐字节一致且没有 internal 诊断。
#[test]
fn audit_package_with_aux_layers_is_deterministic() {
    let dir = scratch();
    let d = dir.path();
    let inputs = vec![
        write(d, "top_cu.gbr", &zig_copper(400, 9, "L1,Top")),
        write(d, "bot_cu.gbr", &zig_copper(400, 9, "L2,Bot")),
        write(
            d,
            "top_mask.gbr",
            &gen_aux("maskpads", &[4, 4, 2540], "top"),
        ),
        write(
            d,
            "bot_mask.gbr",
            &gen_aux("maskpads", &[4, 4, 2540], "bottom"),
        ),
        write(d, "top_silk.gbr", &gen_aux("legendtext", &[3, 6], "top")),
        write(d, "bot_silk.gbr", &gen_aux("legendtext", &[3, 6], "bottom")),
    ];
    let req = AuditRequest {
        params: params(&inputs, &AuditCheck::ALL),
    };
    let text =
        || success_json("audit", run(&req).expect("audit runs")).expect("envelope serializes");
    let first = text();
    assert_eq!(first, text());
    let out: Value = serde_json::from_str(&first).expect("valid JSON");
    assert_eq!(out["ok"], true, "{out}");
    let internal = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "internal")
        .count();
    assert_eq!(internal, 0, "{out}");
}
