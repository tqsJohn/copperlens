//! diff 跨单位与光圈尺寸容差端到端测试（MAT-003 / DD-MAT3）：同一设计 mm 与 inch 导出无差异记录、
//! layer_pairs 回显 size_tolerance_nm、尺寸超差报 removed + added、%LS 缩放按 ⌈S⌉ 放宽、SR 内缩放
//! 退回精确比较、省略尾随零的 AD 不放宽容差（FS 下限）。所有者：TASK-005
//!
//! 来源：run-3af3ca6db70a/work/repro/mat/size、mat/arc、mat/stroke 的合并扩展（8 类对象）。

use std::fs;
use std::path::PathBuf;

use copperlens_engine::diff::run;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::DiffRequest;
use serde_json::Value;

/// mm FS 4.6：圆弧走线、近竖直走线、C0.25 走线、圆 / 矩形 / 长圆 / 宏 flash、带圆弧的 region。
const OLD_MM: &str = "%FSLAX46Y46*%%MOMM*%\n\
%TF.FileFunction,Copper,L1,Top*%\n\
%AMBOX*21,1,$1,$2,0,0,0*%\n\
%ADD10C,0.254000*%%ADD11C,0.250000*%%ADD12C,1.000000*%%ADD13R,1.000000X0.500000*%%ADD15O,0.600000X1.200000*%%ADD14BOX,1.000000X0.500000*%\n\
G75*D10*X1200Y0D02*G02*X1018400Y1017200I1017200J0D01*\n\
G01*X15002440Y0D02*X15001240Y5080000D01*\n\
D11*X0Y20320000D02*X25400000Y20320000D01*\n\
D12*X25400000Y2540000D03*\n\
D13*X5080000Y5080000D03*\n\
D15*X7620000Y5080000D03*\n\
D14*X10160000Y5080000D03*\n\
G36*X30481200Y30480000D02*G02*X31498400Y31497200I1017200J0D01*G01*X30481200Y30480000D01*G37*\n\
M02*\n";

/// 同一设计的 inch FS 2.4 导出（AD 6 位小数）。
const NEW_INCH: &str = "%FSLAX24Y24*%%MOIN*%\n\
%TF.FileFunction,Copper,L1,Top*%\n\
%AMBOX*21,1,$1,$2,0,0,0*%\n\
%ADD10C,0.010000*%%ADD11C,0.009843*%%ADD12C,0.039370*%%ADD13R,0.039370X0.019685*%%ADD15O,0.023622X0.047244*%%ADD14BOX,0.039370X0.019685*%\n\
G75*D10*X0Y0D02*G02*X401Y400I400J0D01*\n\
G01*X5906Y0D02*X5906Y2000D01*\n\
D11*X0Y8000D02*X10000Y8000D01*\n\
D12*X10000Y1000D03*\n\
D13*X2000Y2000D03*\n\
D15*X3000Y2000D03*\n\
D14*X4000Y2000D03*\n\
G36*X12000Y12000D02*G02*X12401Y12400I400J0D01*G01*X12000Y12000D01*G37*\n\
M02*\n";

/// 两版各写入一个临时目录的 top.gbr。
struct Pair {
    _dirs: [tempfile::TempDir; 2],
    old: PathBuf,
    new: PathBuf,
}

fn pair(old: &str, new: &str) -> Pair {
    let write = |text: &str| {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("top.gbr");
        fs::write(&path, text).expect("write gerber");
        (dir, path)
    };
    let ((od, old), (nd, new)) = (write(old), write(new));
    Pair {
        _dirs: [od, nd],
        old,
        new,
    }
}

fn request(p: &Pair) -> DiffRequest {
    DiffRequest {
        old: vec![p.old.clone()],
        new: vec![p.new.clone()],
        old_overrides: Vec::new(),
        new_overrides: Vec::new(),
        pairs: Vec::new(),
        align: None,
        limit: 1000,
        cursor: None,
    }
}

fn diff_text(old: &str, new: &str) -> String {
    let p = pair(old, new);
    let out = run(&request(&p)).expect("diff succeeds");
    success_json("diff", out).expect("envelope serializes")
}

fn diff(old: &str, new: &str) -> Value {
    serde_json::from_str(&diff_text(old, new)).expect("envelope is JSON")
}

fn records(out: &Value) -> &Vec<Value> {
    out["data"]["records"].as_array().expect("records")
}

fn kinds(out: &Value) -> Vec<&str> {
    records(out)
        .iter()
        .map(|r| r["kind"].as_str().expect("kind"))
        .collect()
}

#[test]
fn same_design_mm_and_inch_has_no_records() {
    let out = diff(OLD_MM, NEW_INCH);
    assert_eq!(out["ok"], true, "{out:#}");
    assert_eq!(records(&out), &Vec::<Value>::new(), "{out:#}");
    let pair = &out["data"]["layer_pairs"][0];
    assert_eq!(pair["match_tolerance_nm"], 1272, "{pair:#}");
    assert_eq!(pair["size_tolerance_nm"], 15, "{pair:#}");
    assert_eq!(pair["unchanged"], 8, "{pair:#}");
}

#[test]
fn size_tolerance_is_echoed_after_match_tolerance() {
    let text = diff_text(OLD_MM, NEW_INCH);
    assert!(
        text.contains("\"match_tolerance_nm\":1272,\"size_tolerance_nm\":15"),
        "{text}"
    );
    let out: Value = serde_json::from_str(&text).expect("envelope is JSON");
    for pool in out["data"]["drill_pools"].as_array().expect("drill_pools") {
        assert!(pool.get("size_tolerance_nm").is_none(), "{pool:#}");
    }
}

#[test]
fn size_beyond_tolerance_is_removed_and_added() {
    let old = "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
               %ADD10C,0.250000*%\nD10*G01*X0Y0D02*X25400000Y0D01*\nM02*\n";
    let new = "%FSLAX46Y46*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n\
               %ADD10C,0.010000*%\nD10*G01*X0Y0D02*X1000000Y0D01*\nM02*\n";
    let out = diff(old, new);
    assert_eq!(kinds(&out), ["removed", "added"], "{out:#}");
    assert_eq!(out["data"]["layer_pairs"][0]["unchanged"], 0, "{out:#}");
}

/// 两侧 mm FS 4.6，`%LS1.5*%` 后的 D10 flash；new 的直径为 d。
fn ls_flash(d: &str) -> String {
    format!(
        "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
         %ADD10C,{d}*%\n%LS1.5*%\nD10*X0Y0D03*\nM02*\n"
    )
}

#[test]
fn ls_scaled_flash_uses_ceil_scale() {
    let old = ls_flash("1.000000");
    // 缩放后直径差 3 nm；size_tol = 2，S = ⌈1.5⌉ = 2，上界 4
    let out = diff(&old, &ls_flash("1.000002"));
    assert_eq!(records(&out), &Vec::<Value>::new(), "{out:#}");
    assert_eq!(out["data"]["layer_pairs"][0]["unchanged"], 1, "{out:#}");
    // 差 6 nm > 4
    let out = diff(&old, &ls_flash("1.000004"));
    assert_eq!(out["data"]["layer_pairs"][0]["unchanged"], 0, "{out:#}");
    assert!(!records(&out).is_empty(), "{out:#}");
}

#[test]
fn ls_inside_step_repeat_falls_back_to_exact() {
    let text = |d: &str| {
        format!(
            "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
             %ADD10C,{d}*%\n%LS1.5*%%SRX2Y1I5.000000J0*%\nD10*X0Y0D03*\n%SR*%\nM02*\n"
        )
    };
    let out = diff(&text("1.000000"), &text("1.000002"));
    assert_eq!(out["data"]["layer_pairs"][0]["unchanged"], 0, "{out:#}");
    assert!(!records(&out).is_empty(), "{out:#}");
}

/// 守护 FS 下限（来源：kicad-style fixture 的 R,1.7X1.7 写法）：AD 省略尾随零时不按打印位数放宽。
#[test]
fn trailing_zero_ad_size_change_is_reported() {
    let text = |ad: &str, to: &str| {
        format!(
            "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
             %ADD10{ad}*%\n{to}D10*X5000000Y5000000D03*\nM02*\n"
        )
    };
    // (a) 无 X2：几何层级，removed + added
    let out = diff(&text("R,1.7X1.7", ""), &text("R,1.75X1.75", ""));
    let pair = &out["data"]["layer_pairs"][0];
    assert_eq!(pair["size_tolerance_nm"], 2, "{pair:#}");
    assert_eq!(pair["unchanged"], 0, "{pair:#}");
    assert_eq!(kinds(&out), ["removed", "added"], "{out:#}");
    // (b) 两侧同一 .P：X2 层级，一条 modified
    let to = "%TO.P,R1,1*%\n";
    let out = diff(&text("R,1.7X1.7", to), &text("R,1.75X1.75", to));
    assert_eq!(out["data"]["layer_pairs"][0]["unchanged"], 0, "{out:#}");
    assert_eq!(kinds(&out), ["modified"], "{out:#}");
}
