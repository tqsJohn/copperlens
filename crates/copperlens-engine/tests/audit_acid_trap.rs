//! audit acid_trap 端到端与 L_min 系数 128 的语料回归复测（R7、concern C2）。所有者：TASK-015
//!
//! 语料全部在测试内用整数生成（坐标为整数 nm，FSLAX46Y46 / MOMM，不用三角函数或开方），写入 tempdir；
//! profile 只写 `{"check":"acid_trap","when":{},"threshold":"<θ>deg"}`（不写 severity，验证缺省 warning）。
//!
//! 被测量为 S-B（L 尺度弦）：顶点 v* 到两侧沿边界第一个与 v* 距离恰为 L（= ACID_L_MIN_NM）的真实点所成
//! 两弦的夹角。每侧误差 max(DIR, ⌈asin((2δ_w + h)/L)⌉)，h 为环带 [L − 2δ_w, L + 2δ_w] 内界点到参考弦的
//! 最大距离；前提不成立的一侧为 window_unresolved（区间 [0°, 180°]，pass / fail 改判 uncertain）。测试内
//! 的 S-B 真值只用整数二分与 angle_bracket_udeg 求区间，断言 lower ≤ 真值下界且 upper ≥ 真值上界。
//!
//! 判定规则（写死）：
//!
//! - C1 短边：G36 region 整体为 L 形，恰含 1 个空气侧 90° 的凹角，各边每 7 µm 一个顶点、交替 0 / 30 nm
//!   的外法向偏移。θ = 170deg 时只有凹角处 1 条 fail，长边上 0 条 fail，凹角区间宽 ≤ 4·912_502 + 4
//!   （两侧环带内锯齿 h ≤ 4 nm）；θ = 60deg 时 0 fail、0 uncertain；
//! - C1b 锯齿 / C1c 台阶（MNT-008）：C1b 为 L 形 region，凹角两侧各 28 µm 沿用 C1 的稀疏顶点，其余
//!   边段每 56 nm 一个顶点、交替 0 / 100 nm 外偏；θ = 170deg 时只有凹角处 1 条 fail，θ = 60deg 时
//!   0 fail、0 uncertain。C1c 为直角三角形 region，斜边由 56 nm × 56 nm 台阶构成；θ = 170deg 时 0 fail，
//!   uncertain 只出现在距两个 45° 角尖约 L 的环带内且都是 window_unresolved（S-B 真值在此不连续）。两者
//!   都另以逐边方向的反向对照证明语料能区分走窗与逐边估计（逐边误报 > 100）；
//! - C2 圆弧弦：0.25 mm 走线以 90° 接入直径 0.6 / 1.0 / 2.0 mm 的圆焊盘，另有 G75 凹圆弧缺口（半径
//!   0.5 mm）的 region。θ = 60deg 时 0 fail、0 uncertain；
//! - C3 45° 拐角：线宽 0.15 / 0.25 / 0.5 mm、段长 ≥ 1 mm 的折线，内角空气侧 135°。θ = 90deg 时 0 fail、
//!   0 uncertain；θ = 179.9deg 时每个拐角恰 1 条 fail 且 |measured.value − α_true| ≤ 1_800_000；
//! - C4 真酸角：两条 0.2 mm、长约 2 mm 的走线自同一起点沿 (1,0) 与 (12,5) / (4,3) / (1,1) / (3,4) 发散。
//!   θ = 60deg 时四个楔角全部 fail，且 |measured.value − α_true| ≤ 1_800_000；
//! - C5 / C6 小半径曲线（COR-006）：C5 为 0.1 mm 走线接 Ø0.3 mm 焊盘（S-B 真值 = 109.4712° + asin(L/300 µm)
//!   ≈ 112.0145°），C6 为 R = 0.15 mm 圆弧接直边（S-B 真值 = 45° + asin(L/300 µm) ≈ 47.5432°）。C5 在
//!   θ = 110deg 时 pass、θ = 117deg 时两个交点各 1 条 fail；C6 在 θ = 52deg 时 1 条 fail、θ = 44deg 时无
//!   finding；区间都含 S-B 真值，宽度 ≤ 4 + 4·1_800_000；
//! - 小曲线：region 上边接 12 µm 走线，两个交点的 L 弦都落在直边上（S-B 真值 90°），θ = 60deg 时 pass、
//!   无 finding；
//! - 弧形走线不放宽远处凹顶点（RV2-COR-005）：notch40 region（空气侧 40° 凹口在 (−1 mm, 0)）加 0.2 mm
//!   线宽、R = 5.5 mm 的 G75 + G03 圆弧走线（圆心 (−2.8, −2.8) mm），凹口在圆弧包围盒内但远离侧边与
//!   端帽。θ = 38deg 时 258 个实体全部 pass、无 finding；θ = 42deg 时凹口恰 1 条 fail，区间
//!   [38_209_421, 41_790_622]，与不加圆弧时相同；
//! - 细弧只在端点附近 uncertain（RV2-COR-005）：同一圆弧改为 0.01 mm 线宽，θ = 38deg 时 0 fail、凹口
//!   无 finding、uncertain 全部列出（listed = counts.uncertain），每条 finding 都在圆弧两端点 50 µm 内；
//! - ArcStroke 侧边（RV2-COR-005）：region 左边 x = 150 µm 与 R = 175 µm、w = 150 µm 右半圆弧走线的外侧
//!   圆交于 (150 µm, ±200 µm)，S-B 真值 = acos(0.6) + asin(L/500 µm) ≈ 54.6557°。θ = 60deg 时恰 2 条
//!   finding，各在一个交点处、fail、区间含 S-B 真值；
//! - 近顶点拐角（047）：距凹口 a ≈ 2 µm、转角 ≈ 7° 的真实拐角，θ = 48deg 时 fail 且区间含 S-B 真值；
//!   a ≈ 1 µm、转角 ≈ 12° 的守护在 θ = 50 / 54deg 下区间含真值；
//! - 折线 1/4 圆（049）：N = 200 / 50 段有理参数化折线，θ = 46deg 时 (0, 0) 处 uncertain 且区间含真值；
//! - 退化圆弧（060）：NOTCH40 上边改为 I0J0 圆弧，θ = 42deg 时凹口区间与 NOTCH40 逐字相同；
//! - 估凸候选（050）：NEAR180 的 (0, 0) 分类弦估凸而 L 弦仍凹（S-B 真值 ≈ 179.4827°），θ = 180deg 时
//!   不 pass，(0, 0) 处恰 1 条 uncertain，lower ≤ 真值、upper = 180°；
//! - 组内成员（001）：GRP001 的 B（S-B 真值 ≈ 173.0269°）与浅凹 A 同组、Q1（≈ 173.8586°）分类弦估凸，
//!   θ = 176deg 时 B、Q1 处各恰 1 条 fail 且区间含真值，检查 fail；
//! - 半径失配（048）：MISM1500 的 region 圆弧起止半径差 ≈ 1_500 nm，δ_w 随 region 偏差增大。θ = 32deg 时
//!   不 pass，起点 S 处恰 1 条 uncertain，区间同时含圆 |S| 与圆 |E| 两种解释的 S-B 真值（测试内整数求）。
//!
//! α_true = angle_bracket_udeg 作用于构造方向向量所得区间的中点。L_min = 128 通过 ⇔ 以上断言全部成立。
//! 复测命令：`cargo test -p copperlens-engine --test audit_acid_trap --locked -- --nocapture`。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::checks::acid_trap::{
    angle_bracket_udeg, ACID_DELTA_NM, ACID_DIR_ERR_UDEG, ACID_L_MIN_NM, ACID_WINDOW_FACTOR,
};
use copperlens_engine::audit::run;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{AuditCheck, AuditParams, AuditRequest, ProfileId};
use serde_json::Value;
use tempfile::TempDir;

/// C3 / C4 的夹角误差判据（µdeg）：每方向 ≤ 0.9°。
const ANGLE_TOL_UDEG: i64 = 1_800_000;

const MM: i64 = 1_000_000;
const UM: i64 = 1_000;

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

/// acid_trap 的单规则 profile（不写 severity）。
fn profile(dir: &Path, threshold: &str) -> PathBuf {
    write(
        dir,
        "profile.json",
        &format!(
            r#"{{"profile_schema":1,"id":"t","name":"t","sources":[],"rules":[{{"check":"acid_trap","when":{{}},"threshold":"{threshold}"}}]}}"#
        ),
    )
}

fn params(inputs: Vec<PathBuf>, profile_file: Option<PathBuf>) -> AuditParams {
    AuditParams {
        inputs,
        overrides: Vec::new(),
        profile: None,
        profile_file,
        copper_weight: None,
        mask_color: None,
        edge_type: None,
        checks: vec![AuditCheck::AcidTrap],
        layer: Vec::new(),
    }
}

/// audit 的紧凑 JSON 文本。
fn audit_text(p: AuditParams) -> String {
    let out = run(&AuditRequest { params: p }).expect("audit runs");
    success_json("audit", out).expect("envelope serializes")
}

/// 单个铜层（body）在阈值 threshold 下的 audit 输出。
fn audit_layer(body: &str, threshold: &str) -> Value {
    let dir = scratch();
    let layer = write(dir.path(), "l1.gbr", &copper(body));
    let text = audit_text(params(vec![layer], Some(profile(dir.path(), threshold))));
    let out: Value = serde_json::from_str(&text).expect("valid JSON");
    let bad: Vec<&Value> = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| {
            d["code"] == "internal"
                || d["code"] == "audit_check_not_implemented"
                || !d["affected_outputs"].as_array().unwrap().is_empty()
        })
        .collect();
    assert!(bad.is_empty(), "{out}");
    let checks = out["data"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1, "{out}");
    assert_eq!(checks[0]["check"], "acid_trap");
    assert_eq!(checks[0]["scope"], "layer:l1.gbr");
    for f in findings(&out) {
        assert_eq!(f["threshold"]["severity"], "warning", "{f}");
        assert_eq!(f["measured"]["unit"], "udeg", "{f}");
        assert_eq!(f["measured"]["method"], "window_cordic", "{f}");
        assert_eq!(f["measured"]["bound_kind"], "empirical", "{f}");
        assert_eq!(f["basis"]["window_nm"], ACID_L_MIN_NM.to_string(), "{f}");
    }
    out
}

fn findings(out: &Value) -> &Vec<Value> {
    out["data"]["findings"].as_array().expect("findings")
}

fn with_verdict<'a>(out: &'a Value, verdict: &str) -> Vec<&'a Value> {
    findings(out)
        .iter()
        .filter(|f| f["verdict"] == verdict)
        .collect()
}

fn location(f: &Value) -> (i64, i64) {
    (
        f["location"]["x"].as_i64().unwrap(),
        f["location"]["y"].as_i64().unwrap(),
    )
}

fn value(f: &Value) -> i64 {
    f["measured"]["value"].as_i64().unwrap()
}

/// |p − q|²。
fn dist2(p: (i64, i64), q: (i64, i64)) -> i128 {
    let dx = i128::from(p.0 - q.0);
    let dy = i128::from(p.1 - q.1);
    dx * dx + dy * dy
}

/// 构造方向 u、w 的夹角真值：angle_bracket_udeg 区间的中点。
fn alpha_true(u: (i64, i64), w: (i64, i64)) -> i64 {
    let (lo, hi) = angle_bracket_udeg(
        (i128::from(u.0), i128::from(u.1)),
        (i128::from(w.0), i128::from(w.1)),
    )
    .expect("non-zero directions");
    lo + (hi - lo) / 2
}

fn pt(x: i64, y: i64) -> String {
    format!("X{x}Y{y}")
}

// ---------------------------------------------------------------------------
// 语料

/// C1 的凹角（nm）。
const C1_CORNER: (i64, i64) = (1_008 * UM, 1_008 * UM);

/// C1：L 形 region（外框 2016 µm、缺口 1008 µm，边长都是 14 µm 的倍数），逆时针；每条边每 7 µm 一个
/// 顶点，奇数号顶点向外法向偏移 30 nm（拐角不偏移）。唯一的凹角在 C1_CORNER，空气侧 90°。
fn c1_short_edges() -> String {
    let corners = [
        (0, 0),
        (2_016 * UM, 0),
        (2_016 * UM, 1_008 * UM),
        C1_CORNER,
        (1_008 * UM, 2_016 * UM),
        (0, 2_016 * UM),
    ];
    let mut pts = Vec::new();
    for (i, &a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        let len = (b.0 - a.0).abs() + (b.1 - a.1).abs();
        let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        // 逆时针轮廓的外法向在前进方向右侧
        let out = (d.1, -d.0);
        let n = len / (7 * UM);
        for k in 0..n {
            let off = if k % 2 == 1 { 30 } else { 0 };
            pts.push((
                a.0 + d.0 * 7 * UM * k + out.0 * off,
                a.1 + d.1 * 7 * UM * k + out.1 * off,
            ));
        }
    }
    let mut s = String::from("G36*\n");
    s.push_str(&format!("{}D02*\n", pt(pts[0].0, pts[0].1)));
    for &(x, y) in pts.iter().skip(1).chain(&pts[..1]) {
        s.push_str(&format!("{}D01*\n", pt(x, y)));
    }
    s.push_str("G37*\n");
    s
}

/// C2：0.25 mm 走线自圆心沿 +y 接入 D0.6 / D1.0 / D2.0 圆焊盘（x = 10 / 15 / 20 mm），另有一个
/// 3 × 2 mm 矩形 region，上边中部有半径 0.5 mm 的凹圆弧缺口（G75 + G02）。
fn c2_arc_chords() -> String {
    let mut s = String::from("%ADD10C,0.6*%\n%ADD11C,1.0*%\n%ADD12C,2.0*%\n%ADD13C,0.25*%\n");
    for (d, x) in [(10, 10 * MM), (11, 15 * MM), (12, 20 * MM)] {
        s.push_str(&format!("D{d}*\n{}D03*\n", pt(x, 0)));
        s.push_str(&format!("D13*\n{}D02*\n{}D01*\n", pt(x, 0), pt(x, 3 * MM)));
    }
    let x0 = 25 * MM;
    s.push_str("G75*\nG36*\n");
    s.push_str(&format!("{}D02*\n", pt(x0, 0)));
    s.push_str(&format!("{}D01*\n", pt(x0 + 3 * MM, 0)));
    s.push_str(&format!("{}D01*\n", pt(x0 + 3 * MM, 2 * MM)));
    s.push_str(&format!("{}D01*\n", pt(x0 + 2 * MM, 2 * MM)));
    s.push_str(&format!(
        "G02*\n{}I{}J0D01*\nG01*\n",
        pt(x0 + MM, 2 * MM),
        -MM / 2
    ));
    s.push_str(&format!("{}D01*\n", pt(x0, 2 * MM)));
    s.push_str(&format!("{}D01*\n", pt(x0, 0)));
    s.push_str("G37*\n");
    s
}

/// C3 的一个拐角：位置与构造方向（沿前一段反向、沿后一段正向）。
struct Corner {
    name: String,
    at: (i64, i64),
    u: (i64, i64),
    w: (i64, i64),
    width: i64,
}

/// C3：三条折线（线宽 0.15 / 0.25 / 0.5 mm）P0 → P1 = P0 + (2, 0) → P2 = P1 + (1, 1) → P3 = P2 + (2, 0)
/// （mm），P1 左转 45°、P2 右转 45°，两处内角空气侧均为 135°。
fn c3_45deg_corners() -> (String, Vec<Corner>) {
    let mut s = String::new();
    let mut corners = Vec::new();
    for (i, (code, width)) in [("0.15", 150 * UM), ("0.25", 250 * UM), ("0.5", 500 * UM)]
        .into_iter()
        .enumerate()
    {
        let d = 20 + i;
        let p0 = (40 * MM, 5 * MM * i as i64);
        let p1 = (p0.0 + 2 * MM, p0.1);
        let p2 = (p1.0 + MM, p1.1 + MM);
        let p3 = (p2.0 + 2 * MM, p2.1);
        s.push_str(&format!("%ADD{d}C,{code}*%\nD{d}*\n"));
        s.push_str(&format!("{}D02*\n", pt(p0.0, p0.1)));
        for p in [p1, p2, p3] {
            s.push_str(&format!("{}D01*\n", pt(p.0, p.1)));
        }
        corners.push(Corner {
            name: format!("C3 w={code}mm P1"),
            at: p1,
            u: (-1, 0),
            w: (1, 1),
            width,
        });
        corners.push(Corner {
            name: format!("C3 w={code}mm P2"),
            at: p2,
            u: (-1, -1),
            w: (1, 0),
            width,
        });
    }
    (s, corners)
}

/// C4 的一个楔角。
struct Wedge {
    name: String,
    origin: (i64, i64),
    dir: (i64, i64),
}

/// C4：自 O 沿 (1, 0) 长 2 mm 与沿 dir 长约 2 mm（终点 k·dir，k = 2 mm / |dir|，|dir| 为整数）的两条
/// 0.2 mm 走线，O 的 x = 70 / 75 / 80 / 85 mm。
fn c4_true_acid_traps() -> (String, Vec<Wedge>) {
    let mut s = String::from("%ADD30C,0.2*%\nD30*\n");
    let mut wedges = Vec::new();
    // (方向, 2 mm / |方向| 取整)
    let dirs = [
        ((12, 5), 153_846),
        ((4, 3), 400_000),
        ((1, 1), 1_414_214),
        ((3, 4), 400_000),
    ];
    for (i, (dir, k)) in dirs.into_iter().enumerate() {
        let o = (70 * MM + 5 * MM * i as i64, 0);
        s.push_str(&format!(
            "{}D02*\n{}D01*\n",
            pt(o.0, o.1),
            pt(o.0 + 2 * MM, o.1)
        ));
        s.push_str(&format!(
            "{}D02*\n{}D01*\n",
            pt(o.0, o.1),
            pt(o.0 + k * dir.0, o.1 + k * dir.1)
        ));
        wedges.push(Wedge {
            name: format!("C4 (1,0)/({},{})", dir.0, dir.1),
            origin: o,
            dir,
        });
    }
    (s, wedges)
}

/// C5 via：Ø0.3 mm 焊盘在原点 flash，0.1 mm 走线自 (0, 0) 画到 (1 mm, 0)（铜层逐字取自 rv-s2 的
/// dd2/acid/via）。走线边与焊盘圆的交点 (√(150² − 50²) µm, ±50 µm)，空气侧真值
/// 90° + asin(1/3) ≈ 109.471220°。
fn c5_via() -> String {
    String::from("%ADD10C,0.3*%\n%ADD11C,0.1*%\nD10*\nX0Y0D03*\nD11*\nX0Y0D02*\nX1000000Y0D01*\n")
}

/// C5 的两个交点（nm，取整）。
const C5_JOINTS: [(i64, i64); 2] = [(141_421, 50_000), (141_421, -50_000)];

/// C5 真值 109.4712206…°（µdeg）的整数下界与上界。
const C5_TRUE_UDEG: (i64, i64) = (109_471_220, 109_471_221);

/// C6 a150：region 自 (0, 0) 沿圆心 (0.15 mm, 0) 的 R = 0.15 mm 顺时针圆弧（G75 + G02）到
/// (0.15 mm, 0.15 mm)，再接直边（铜层逐字取自 rv-s2 的 dd2/acid/a150）。(0, 0) 处圆弧切线 (0, 1)
/// 与直边 (−1, 1) 之间的空气侧真值 45°。
fn c6_a150() -> String {
    String::from(
        "G75*\nG36*\nX0Y0D02*\nG02*\nX150000Y150000I150000J0D01*\nG01*\nX2000000Y150000D01*\nX2000000Y-2000000D01*\nX-2000000Y-2000000D01*\nX-2000000Y1000000D01*\nX-1000000Y1000000D01*\nX0Y0D01*\nG37*\n",
    )
}

/// 距 at ≤ 2 µm 的 findings。
fn near(out: &Value, at: (i64, i64)) -> Vec<&Value> {
    findings(out)
        .iter()
        .filter(|f| dist2(location(f), at) <= i128::from(2 * UM) * i128::from(2 * UM))
        .collect()
}

/// finding 的 (measured.lower, measured.upper)。
fn bounds(f: &Value) -> (i64, i64) {
    let m = &f["measured"];
    (m["lower"].as_i64().unwrap(), m["upper"].as_i64().unwrap())
}

/// ⌊√n⌋（整数二分；不变式 lo² ≤ n < hi²，hi = 2^64 时 hi² 超出 u128，对任意 n 成立）。
fn isqrt_floor(n: u128) -> u128 {
    let (mut lo, mut hi) = (0u128, 1u128 << 64);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if mid.checked_mul(mid).is_some_and(|m| m <= n) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// asin(num / den) 的 µdeg 区间（0 ≤ num < den）：x = √(den² − num²)，asin = 向量 (x, num) 与 (1, 0)
/// 的夹角；x 取上整得下界、取下整得上界，各自再取 angle_bracket_udeg 的外侧端点。
fn asin_bracket(num: i64, den: i64) -> (i64, i64) {
    let x2 = u128::try_from(i128::from(den) * i128::from(den) - i128::from(num) * i128::from(num))
        .expect("num < den");
    let x_floor = isqrt_floor(x2);
    let x_ceil = x_floor + u128::from(x_floor * x_floor != x2);
    let n = i128::from(num);
    let lo = angle_bracket_udeg((i128::try_from(x_ceil).unwrap(), n), (1, 0))
        .expect("non-zero")
        .0;
    let hi = angle_bracket_udeg((i128::try_from(x_floor).unwrap(), n), (1, 0))
        .expect("non-zero")
        .1;
    (lo, hi)
}

/// 两个区间端点逐项相加。
fn add_bracket(a: (i64, i64), b: (i64, i64)) -> (i64, i64) {
    (a.0 + b.0, a.1 + b.1)
}

/// 折线 v = path[0] → path[1] → … 上沿边界第一个距 v 恰为 L 的点 q 的两个网格夹点（相对 v、放大 N 倍）：
/// 找到第一个 |path[k] − v| ≥ L 的顶点，在边 a = path[k−1] → b = path[k] 上按网格
/// W(s) = N·(a − v) + s·(b − a)（N = max(|d.x|, |d.y|)）二分最小的 s 使 |W(s)|² ≥ N²L²；q 在 W(s − 1)/N 与
/// W(s)/N 之间，从 v 看去方向单调。返回 ([W(s − 1), W(s)], N)。
fn chord_ends(path: &[(i64, i64)]) -> ([(i128, i128); 2], i128) {
    let v = path[0];
    let l2 = i128::from(ACID_L_MIN_NM) * i128::from(ACID_L_MIN_NM);
    let k = (1..path.len())
        .find(|&k| dist2(path[k], v) >= l2)
        .expect("path reaches L");
    let (a, b) = (path[k - 1], path[k]);
    let d = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
    let n = d.0.abs().max(d.1.abs());
    let e = (i128::from(a.0 - v.0), i128::from(a.1 - v.1));
    let w = |s: i128| (n * e.0 + s * d.0, n * e.1 + s * d.1);
    let reached = |s: i128| {
        let (x, y) = w(s);
        x * x + y * y >= n * n * l2
    };
    // 不变式：reached(bad) 为假（|a − v| < L），reached(ok) 为真（|b − v| ≥ L）
    let (mut bad, mut ok) = (0i128, n);
    while ok - bad > 1 {
        let mid = bad + (ok - bad) / 2;
        if reached(mid) {
            ok = mid;
        } else {
            bad = mid;
        }
    }
    ([w(ok - 1), w(ok)], n)
}

/// 折线 path 上的 S-B 弦端 q（[`chord_ends`]）与方向 other 的夹角（S-B 真值）的 µdeg 区间：取两个夹点
/// angle_bracket_udeg 的并。
fn chord_truth(path: &[(i64, i64)], other: (i64, i64)) -> (i64, i64) {
    let o = (i128::from(other.0), i128::from(other.1));
    let [x, y] = chord_ends(path)
        .0
        .map(|q| angle_bracket_udeg(q, o).expect("non-zero"));
    (x.0.min(y.0), x.1.max(y.1))
}

/// 弦端 q − v 所在的整数盒的 4 个角点：两个夹点 W/N 每轴取 floor / ceil 后的包围盒（未放大，避免两侧都
/// 放大 N 倍后 angle_bracket_udeg 溢出）。q 在两夹点连线上，所以在盒内；盒远离 v（|q − v| = L）。
fn chord_box(path: &[(i64, i64)]) -> [(i128, i128); 4] {
    let (ends, n) = chord_ends(path);
    let (mut x, mut y) = ((i128::MAX, i128::MIN), (i128::MAX, i128::MIN));
    for (wx, wy) in ends {
        x = (x.0.min(wx.div_euclid(n)), x.1.max(-(-wx).div_euclid(n)));
        y = (y.0.min(wy.div_euclid(n)), y.1.max(-(-wy).div_euclid(n)));
    }
    [(x.0, y.0), (x.0, y.1), (x.1, y.0), (x.1, y.1)]
}

/// 两侧弦端都落在折线上（fwd、bwd 都自 v 起沿边界向该侧）时的 S-B 真值区间：每侧弦端在 [`chord_box`]
/// 的盒内，盒内方向的范围由角点张成，取 16 个角点组合 angle_bracket_udeg 的并。
fn chords_truth(fwd: &[(i64, i64)], bwd: &[(i64, i64)]) -> (i64, i64) {
    let mut out = (i64::MAX, i64::MIN);
    for f in chord_box(fwd) {
        for b in chord_box(bwd) {
            let (lo, hi) = angle_bracket_udeg(f, b).expect("non-zero");
            out = (out.0.min(lo), out.1.max(hi));
        }
    }
    out
}

/// S-B 下曲线类 finding 的区间宽度上界：每侧 ≤ ⌈asin((2·187 + 30)/L)⌉ = 1_739_112 < 1_800_000（δ_w 取到
/// TASK-002 的 187 nm、h ≤ 30 nm 仍成立），两侧合计放宽 2·(e_f + e_b) ≤ 4·1_800_000，再加端点取整 4。
const CURVE_SB_WIDTH_MAX: i64 = 4 + 4 * 1_800_000;

/// 小曲线语料：1 mm × 1 mm 逆时针 region（上边 y = 1 mm）加 12 µm 走线自 region 内 3 µm 处
/// (0.5 mm, 0.997 mm) 沿 +y 画到 (0.5 mm, 2 mm)。走线边与 region 上边的两个交点都是 90° 凹角；
/// S-B 下两侧 L 弦都落在直边上（region 上边与走线侧边），真值 90°。
fn small_curve() -> String {
    let mut s = region_body(&[(0, 0), (MM, 0), (MM, MM), (0, MM)]);
    s.push_str("%ADD40C,0.012*%\nD40*\nX500000Y997000D02*\nX500000Y2000000D01*\n");
    s
}

/// 逆时针顶点序列的 G36 region（nm 坐标，首点 D02，回到首点闭合）。
fn region_body(pts: &[(i64, i64)]) -> String {
    let mut s = String::from("G36*\n");
    s.push_str(&format!("{}D02*\n", pt(pts[0].0, pts[0].1)));
    for &(x, y) in pts.iter().skip(1).chain(&pts[..1]) {
        s.push_str(&format!("{}D01*\n", pt(x, y)));
    }
    s.push_str("G37*\n");
    s
}

/// 一段轴向直边的顶点：自 a（含）到 b（不含），每 step 一个，自段起点计的序号 k 为奇数时向外法向
/// （逆时针轮廓的前进方向右侧）偏移 off。
fn edge_piece(a: (i64, i64), b: (i64, i64), step: i64, off: i64, out: &mut Vec<(i64, i64)>) {
    let len = (b.0 - a.0).abs() + (b.1 - a.1).abs();
    assert_eq!(len % step, 0, "piece length must be a multiple of the step");
    let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let normal = (d.1, -d.0);
    for k in 0..len / step {
        let o = if k % 2 == 1 { off } else { 0 };
        out.push((
            a.0 + d.0 * step * k + normal.0 * o,
            a.1 + d.1 * step * k + normal.1 * o,
        ));
    }
}

/// C1b 的凹角（nm）。
const C1B_CORNER: (i64, i64) = (112 * UM, 112 * UM);

/// C1b 锯齿：L 形 region（外框 224 µm、缺口 112 µm），逆时针角点 (0,0) → (224,0) → (224,112) →
/// C1B_CORNER → (112,224) → (0,224)（µm），唯一凹角在 C1B_CORNER，空气侧 90°。凹角两侧各 28 µm 为
/// 稀疏段（每 7 µm 一个顶点，距凹角 7 µm 序号为奇数时外偏 30 nm，同 C1）；其余边段为密集段（每 56 nm
/// 一个顶点，自段起点计的序号为奇数时外偏 100 nm < δ），凸角与 28 µm 过渡点不偏移。
fn c1b_sawtooth() -> Vec<(i64, i64)> {
    let (dense, sparse) = ((56, 100), (7 * UM, 30));
    let pieces = [
        ((0, 0), (224 * UM, 0), dense),
        ((224 * UM, 0), (224 * UM, 112 * UM), dense),
        ((224 * UM, 112 * UM), (140 * UM, 112 * UM), dense),
        // 序号 k 自 28 µm 过渡点起算，k 与距凹角的 7 µm 序号 4 − k 同奇偶
        ((140 * UM, 112 * UM), C1B_CORNER, sparse),
        (C1B_CORNER, (112 * UM, 140 * UM), sparse),
        ((112 * UM, 140 * UM), (112 * UM, 224 * UM), dense),
        ((112 * UM, 224 * UM), (0, 224 * UM), dense),
        ((0, 224 * UM), (0, 0), dense),
    ];
    let mut pts = Vec::new();
    for (a, b, (step, off)) in pieces {
        edge_piece(a, b, step, off, &mut pts);
    }
    pts
}

/// C1c 台阶：直角三角形 region（直角边 112 µm），逆时针 (0,0) → (112 µm, 0) → 斜边 → (0, 112 µm)；
/// 斜边由 56 nm × 56 nm 台阶构成（先 +y 后 −x），台阶外角偏离真实斜边 56/√2 ≈ 39.6 nm。
fn c1c_staircase() -> Vec<(i64, i64)> {
    let mut pts = vec![(0, 0)];
    let (mut x, mut y) = (112 * UM, 0);
    while x > 0 {
        pts.push((x, y));
        pts.push((x, y + 56));
        x -= 56;
        y += 56;
    }
    pts.push((0, 112 * UM));
    pts
}

/// 逐边估计的反向对照：相邻两条边 u = p_{i+1} − p_i、w = p_{i−1} − p_i，统计 cross(w, u) > 0（凹）
/// 且夹角上界 < 170° 的顶点数。
fn naive_false_fails(pts: &[(i64, i64)]) -> usize {
    let n = pts.len();
    (0..n)
        .filter(|&i| {
            let p = pts[i];
            let (a, b) = (pts[(i + 1) % n], pts[(i + n - 1) % n]);
            let u = (i128::from(a.0 - p.0), i128::from(a.1 - p.1));
            let w = (i128::from(b.0 - p.0), i128::from(b.1 - p.1));
            let concave = w.0 * u.1 - w.1 * u.0 > 0;
            concave && angle_bracket_udeg(u, w).expect("non-zero edges").1 < 170_000_000
        })
        .count()
}

/// 单凹角语料的断言（逻辑同 c1_check，凹角作参数）：170deg 下恰 1 条 fail 且在凹角处；60deg 下 0 fail、
/// 0 uncertain。
fn notch_check(label: &str, corner: (i64, i64), at170: &Value, at60: &Value) -> Result<(), String> {
    let fails = with_verdict(at170, "fail");
    let at_corner = fails
        .iter()
        .filter(|f| dist2(location(f), corner) <= i128::from(UM) * i128::from(UM))
        .count();
    if fails.len() != 1 || at_corner != 1 {
        return Err(format!(
            "{label} θ=170deg: expected exactly 1 fail at the notch corner, got {} fail(s), {at_corner} at the corner",
            fails.len()
        ));
    }
    let (f60, u60) = (
        with_verdict(at60, "fail").len(),
        with_verdict(at60, "uncertain").len(),
    );
    if f60 != 0 || u60 != 0 {
        return Err(format!(
            "{label} θ=60deg: expected 0 fail / 0 uncertain, got {f60} / {u60}"
        ));
    }
    Ok(())
}

/// 带 measured.uncertain_reasons 的报告行。
fn curve_row(case: &str, f: Option<&Value>) -> String {
    let reasons = f.map_or(Value::Null, |f| f["measured"]["uncertain_reasons"].clone());
    format!("{} uncertain_reasons={reasons}", row(case, None, f))
}

// ---------------------------------------------------------------------------
// 报告

/// 一行报告：case、α_true、measured.value / lower / upper、verdict。
fn row(case: &str, alpha: Option<i64>, f: Option<&Value>) -> String {
    let alpha_text = alpha.map_or("-".to_owned(), |a| a.to_string());
    match f {
        Some(f) => {
            let v = value(f);
            let delta = alpha.map_or("-".to_owned(), |a| (v - a).abs().to_string());
            format!(
                "{case:<28} alpha_true={alpha_text:<11} value={v:<11} lo={:<11} hi={:<11} |value-alpha_true|={delta:<9} verdict={} reasons={} at={:?}",
                f["measured"]["lower"],
                f["measured"]["upper"],
                f["verdict"].as_str().unwrap(),
                f["reasons"],
                location(f),
            )
        }
        None => format!("{case:<28} alpha_true={alpha_text:<11} (no finding) verdict=pass"),
    }
}

/// 检查级汇总行。
fn summary(case: &str, out: &Value) -> String {
    let e = &out["data"]["checks"][0];
    format!(
        "{case:<28} scope_verdict={} counts={} coverage_loss={}",
        e["verdict"], e["counts"], e["coverage_loss"]
    )
}

/// C1 的结果：(θ = 170 的输出, θ = 60 的输出)。
fn c1_runs() -> (Value, Value) {
    let body = c1_short_edges();
    (audit_layer(&body, "170deg"), audit_layer(&body, "60deg"))
}

/// C1 断言（见模块文档）。
fn c1_check(at170: &Value, at60: &Value) -> Result<(), String> {
    let fails = with_verdict(at170, "fail");
    let at_corner: Vec<&&Value> = fails
        .iter()
        .filter(|f| dist2(location(f), C1_CORNER) <= i128::from(UM) * i128::from(UM))
        .collect();
    if fails.len() != 1 || at_corner.len() != 1 {
        return Err(format!(
            "C1 θ=170deg: expected exactly 1 fail at the notch corner, got {} fail(s), {} at the corner",
            fails.len(),
            at_corner.len()
        ));
    }
    let (f60, u60) = (
        with_verdict(at60, "fail").len(),
        with_verdict(at60, "uncertain").len(),
    );
    if f60 != 0 || u60 != 0 {
        return Err(format!(
            "C1 θ=60deg: expected 0 fail / 0 uncertain, got {f60} / {u60}"
        ));
    }
    Ok(())
}

fn c3_runs() -> (Vec<Corner>, Value, Value) {
    let (body, corners) = c3_45deg_corners();
    (
        corners,
        audit_layer(&body, "90deg"),
        audit_layer(&body, "179.9deg"),
    )
}

/// C3 的 θ = 179.9 下各拐角附近（距离 ≤ 线宽）的 fail。
fn corner_fails<'a>(out: &'a Value, c: &Corner) -> Vec<&'a Value> {
    with_verdict(out, "fail")
        .into_iter()
        .filter(|f| dist2(location(f), c.at) <= i128::from(c.width) * i128::from(c.width))
        .collect()
}

fn c3_check(corners: &[Corner], at90: &Value, at179: &Value) -> Result<(), String> {
    let (f90, u90) = (
        with_verdict(at90, "fail").len(),
        with_verdict(at90, "uncertain").len(),
    );
    if f90 != 0 || u90 != 0 {
        return Err(format!(
            "C3 θ=90deg: expected 0 fail / 0 uncertain, got {f90} / {u90}"
        ));
    }
    for c in corners {
        let fails = corner_fails(at179, c);
        if fails.len() != 1 {
            return Err(format!(
                "{}: expected 1 fail at θ=179.9deg, got {}",
                c.name,
                fails.len()
            ));
        }
        let alpha = alpha_true(c.u, c.w);
        let delta = (value(fails[0]) - alpha).abs();
        if delta > ANGLE_TOL_UDEG {
            return Err(format!(
                "{}: |value − α_true| = {delta} > {ANGLE_TOL_UDEG}",
                c.name
            ));
        }
    }
    Ok(())
}

fn c4_run() -> (Vec<Wedge>, Value) {
    let (body, wedges) = c4_true_acid_traps();
    (wedges, audit_layer(&body, "60deg"))
}

/// C4 的一个楔角处（x ∈ [O.x − 1 mm, O.x + 3 mm)）的 findings。
fn wedge_findings<'a>(out: &'a Value, w: &Wedge) -> Vec<&'a Value> {
    findings(out)
        .iter()
        .filter(|f| {
            let (x, _) = location(f);
            w.origin.0 - MM <= x && x < w.origin.0 + 3 * MM
        })
        .collect()
}

fn c4_check(wedges: &[Wedge], out: &Value) -> Result<(), String> {
    for w in wedges {
        let found = wedge_findings(out, w);
        if found.len() != 1 {
            return Err(format!(
                "{}: expected exactly 1 finding, got {}",
                w.name,
                found.len()
            ));
        }
        let f = found[0];
        if f["verdict"] != "fail" {
            return Err(format!(
                "{}: verdict {} (reasons {}), expected fail",
                w.name, f["verdict"], f["reasons"]
            ));
        }
        let delta = (value(f) - alpha_true((1, 0), w.dir)).abs();
        if delta > ANGLE_TOL_UDEG {
            return Err(format!(
                "{}: |value − α_true| = {delta} > {ANGLE_TOL_UDEG}",
                w.name
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 测试

#[test]
fn acid_corpus_short_edges() {
    let (at170, at60) = c1_runs();
    c1_check(&at170, &at60).unwrap_or_else(|e| panic!("{e}\n{at170}\n{at60}"));
    let f = with_verdict(&at170, "fail")[0];
    assert_eq!(f["decided_on"], "upper");
    // 凹角 90° 的区间：两侧环带内锯齿使 h ≤ 4 nm，每侧 e ≤ ⌈asin((2δ + 4)/L)⌉ ≤ 912_502 µdeg（lib 单测
    // sb_err_table 钉住 asin_ceil_udeg(212) ∈ [912_490, 912_510]；D-A1）
    let lower = f["measured"]["lower"].as_i64().unwrap();
    let upper = f["measured"]["upper"].as_i64().unwrap();
    assert!(lower <= 90_000_000 && 90_000_000 <= upper, "{f}");
    assert!(upper - lower <= 4 * 912_502 + 4, "{f}");
    assert_eq!(at60["data"]["checks"][0]["verdict"], "pass", "{at60}");
}

#[test]
fn acid_corpus_arc_chords() {
    let out = audit_layer(&c2_arc_chords(), "60deg");
    let fails = with_verdict(&out, "fail");
    assert!(fails.is_empty(), "{out}");
    assert_eq!(with_verdict(&out, "uncertain").len(), 0, "{out}");
    assert_eq!(out["data"]["checks"][0]["counts"]["uncertain"], 0, "{out}");
}

#[test]
fn acid_corpus_45deg_corners() {
    let (corners, at90, at179) = c3_runs();
    c3_check(&corners, &at90, &at179).unwrap_or_else(|e| panic!("{e}\n{at90}\n{at179}"));
    assert_eq!(at90["data"]["checks"][0]["verdict"], "pass", "{at90}");
}

#[test]
fn acid_corpus_true_acid_traps() {
    let (wedges, out) = c4_run();
    c4_check(&wedges, &out).unwrap_or_else(|e| panic!("{e}\n{out}"));
    // 真酸角不被走窗跨拐角改判
    for f in findings(&out) {
        assert_eq!(f["measured"]["uncertain"], false, "{f}");
    }
}

#[test]
fn acid_sb_small_radius_curves() {
    // θ = 110deg < C5 的 S-B 真值 ≈ 112.01°：判定 pass
    let c5 = audit_layer(&c5_via(), "110deg");
    assert_eq!(c5["data"]["checks"][0]["verdict"], "pass", "{c5}");
    assert!(findings(&c5).is_empty(), "{c5}");
    // θ = 117deg：每个交点恰 1 条 fail，区间含 S-B 真值
    let truth = c5_sb();
    let c5 = audit_layer(&c5_via(), "117deg");
    for at in C5_JOINTS {
        let found = near(&c5, at);
        assert_eq!(found.len(), 1, "{at:?}\n{c5}");
        let f = found[0];
        assert_eq!(f["verdict"], "fail", "{f}");
        assert!(contains(f, truth), "{truth:?}\n{f}");
        assert_eq!(
            f["measured"]["uncertain_reasons"],
            serde_json::json!([]),
            "{f}"
        );
    }
}

#[test]
fn acid_sb_c6_decided_thresholds() {
    let truth = c6_sb();
    let at52 = audit_layer(&c6_a150(), "52deg");
    let found = near(&at52, (0, 0));
    assert_eq!(found.len(), 1, "{at52}");
    assert_eq!(found[0]["verdict"], "fail", "{}", found[0]);
    assert!(contains(found[0], truth), "{truth:?}\n{}", found[0]);
    let at44 = audit_layer(&c6_a150(), "44deg");
    assert!(near(&at44, (0, 0)).is_empty(), "{at44}");
}

#[test]
fn acid_sb_curve_width_bounds() {
    let c5 = audit_layer(&c5_via(), "117deg");
    let c6 = audit_layer(&c6_a150(), "52deg");
    let arc = audit_layer(&arc_side_joint(), "60deg");
    let cases: Vec<(&Value, (i64, i64))> = C5_JOINTS
        .iter()
        .map(|&at| (&c5, at))
        .chain([(&c6, (0, 0))])
        .chain(ARC_SIDE_JOINTS.iter().map(|&at| (&arc, at)))
        .collect();
    for (out, at) in cases {
        let found = near(out, at);
        assert_eq!(found.len(), 1, "{at:?}\n{out}");
        let (lower, upper) = bounds(found[0]);
        let w = upper - lower;
        assert!(
            w <= CURVE_SB_WIDTH_MAX,
            "{w} > {CURVE_SB_WIDTH_MAX}\n{}",
            found[0]
        );
        assert!(w > 2 * ACID_DIR_ERR_UDEG, "{w}\n{}", found[0]);
    }
}

#[test]
fn acid_sb_small_curve_joints_pass() {
    let out = audit_layer(&small_curve(), "60deg");
    let check = &out["data"]["checks"][0];
    assert_eq!(check["verdict"], "pass", "{out}");
    assert_eq!(check["counts"]["uncertain"], 0, "{out}");
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn acid_sb_arcstroke_side_contains_truth() {
    let out = audit_layer(&arc_side_joint(), "60deg");
    let truth = arc_side_sb();
    assert_eq!(findings(&out).len(), 2, "{out}");
    for at in ARC_SIDE_JOINTS {
        let found = near(&out, at);
        assert_eq!(found.len(), 1, "{at:?}\n{out}");
        let f = found[0];
        assert_eq!(f["verdict"], "fail", "{f}");
        assert!(contains(f, truth), "{truth:?}\n{f}");
        assert_eq!(
            f["measured"]["uncertain_reasons"],
            serde_json::json!([]),
            "{f}"
        );
    }
}

#[test]
fn acid_sb_near_vertex_corner_decided() {
    // a ≈ 2 µm、转角 α ≈ 7°：a·sin α ≈ 244 nm > 2δ
    let pts = near_vertex_region((-1_532, -1_286), (-137_931, -147_557));
    let truth = chord_truth(&pts[1..], (-1, 0));
    let out = audit_layer(&region_body(&pts), "48deg");
    let found = near(&out, (0, 0));
    assert_eq!(found.len(), 1, "{out}");
    let f = found[0];
    assert_eq!(f["verdict"], "fail", "{f}");
    assert!(contains(f, truth), "{truth:?}\n{f}");
    assert_eq!(
        f["measured"]["uncertain_reasons"],
        serde_json::json!([]),
        "{f}"
    );
}

#[test]
fn acid_sb_near_vertex_corner_guard() {
    // a ≈ 1 µm、α ≈ 12°（a·sin α ≤ 2δ）：区间含 S-B 真值 ≈ 51.1058479°，pass 只在真值 ≥ θ 时出现
    let pts = near_vertex_region((-766, -643), (-123_898, -158_245));
    let truth = chord_truth(&pts[1..], (-1, 0));
    let body = region_body(&pts);
    let at50 = audit_layer(&body, "50deg");
    let found = near(&at50, (0, 0));
    assert!(found.len() <= 1, "{at50}");
    match found.first() {
        Some(f) => assert!(contains(f, truth), "{truth:?}\n{f}"),
        None => assert!(truth.0 >= 50_000_000, "{truth:?}\n{at50}"),
    }
    let at54 = audit_layer(&body, "54deg");
    let found = near(&at54, (0, 0));
    assert_eq!(found.len(), 1, "{at54}");
    assert!(contains(found[0], truth), "{truth:?}\n{}", found[0]);
}

#[test]
fn acid_sb_polyline_quarter_circle_contains_truth() {
    for n in [200, 50] {
        let pts = poly150(n);
        let path: Vec<(i64, i64)> = pts[..=n as usize].to_vec();
        let truth = chord_truth(&path, (-1, 1));
        let out = audit_layer(&region_body(&pts), "46deg");
        let found = near(&out, (0, 0));
        assert_eq!(found.len(), 1, "N = {n}\n{out}");
        let f = found[0];
        assert_eq!(f["verdict"], "uncertain", "N = {n}\n{f}");
        assert!(contains(f, truth), "N = {n} {truth:?}\n{f}");
        assert!(with_verdict(&out, "fail").is_empty(), "N = {n}\n{out}");
    }
}

#[test]
fn acid_sb_degenerate_arc_matches_notch() {
    let out = audit_layer(DEGEN, "42deg");
    let plain = audit_layer(NOTCH40, "42deg");
    let base = near(&plain, NOTCH);
    assert_eq!(base.len(), 1, "{plain}");
    let found = near(&out, NOTCH);
    assert_eq!(found.len(), 1, "{out}");
    let f = found[0];
    assert_eq!(f["verdict"], "fail", "{f}");
    assert_eq!(bounds(f), bounds(base[0]), "{f}\n{plain}");
    for f in findings(&out) {
        let reasons = f["measured"]["uncertain_reasons"].as_array().unwrap();
        assert!(!reasons.iter().any(|r| r == "window_unresolved"), "{f}");
    }
}

/// notch40 的 G36 region（逐字取自 rv2-s2 的 acid-x/notch40/top.gbr）：空气侧 40° 凹口在 NOTCH。
const NOTCH40: &str = "G36*\nX-2500000Y-1500000D02*\nX-200000Y-1500000D01*\nX-200000Y-205212D01*\nX-436185Y-205212D01*\nX-1000000Y0D01*\nX-436185Y205212D01*\nX-200000Y205212D01*\nX-200000Y1500000D01*\nX-2500000Y1500000D01*\nX-2500000Y-1500000D01*\nG37*\n";

/// NOTCH40 加线宽 width（mm）的 R = 5.5 mm 圆弧走线：G75 + G03 自 (2.7, −2.8) mm 到 (−2.8, 2.7) mm，
/// 圆心 (−2.8, −2.8) mm。copper(notch_arc("0.2")) 与 acid-x/notch40_arctrace/top.gbr 逐字节相同，
/// "0.01" 对应 notch40_thinarc。
fn notch_arc(width: &str) -> String {
    format!(
        "{NOTCH40}%ADD12C,{width}*%\nD12*\nG75*\nX2700000Y-2800000D02*\nG03*\nX-2800000Y2700000I-5500000J0D01*\nG01*\n"
    )
}

/// notch40 的凹口（nm）。
const NOTCH: (i64, i64) = (-1_000_000, 0);

/// notch_arc 圆弧走线的两个端点（nm）。
const ARC_ENDS: [(i64, i64); 2] = [(2_700_000, -2_800_000), (-2_800_000, 2_700_000)];

/// ArcStroke 侧边语料：矩形 region（左边 x = 150 µm）加 0.15 mm 线宽、圆心原点、R = 175 µm 的右半
/// 圆弧走线（G75 + G03 自 (0, −175 µm) 到 (0, 175 µm)）。外侧半径 250 µm、内侧 100 µm；矩形左边与外侧
/// 圆交于 ARC_SIDE_JOINTS，内侧圆不触及矩形，端帽在 x ≤ 75 µm。
fn arc_side_joint() -> String {
    let mut s = region_body(&[(150_000, -MM), (MM, -MM), (MM, MM), (150_000, MM)]);
    s.push_str("%ADD12C,0.15*%\nD12*\nG75*\nX0Y-175000D02*\nG03*\nX0Y175000I0J175000D01*\nG01*\n");
    s
}

/// ArcStroke 侧边语料的两个交点（nm）。
const ARC_SIDE_JOINTS: [(i64, i64); 2] = [(150_000, 200_000), (150_000, -200_000)];

// S-B 真值（L 尺度弦）。恒等式：圆上长 c 的弦与弦端点处切线的夹角 = asin(c / 2R)，弦向圆心一侧偏转。
// 前提是弦的另一端仍在同一段圆弧上（剩余弧长 ≥ L）：C5 的焊盘圆（R = 150 µm）、C6 的圆弧（R = 150 µm、
// 90° 弧长 ≈ 235 µm）与 arc_side 的外侧圆（R = 250 µm）在交点后都远长于 L = 13.312 µm，三例均满足。
// 另一侧沿直边，L 弦与切线重合。弦向圆心（铜内）偏转使空气侧角增大，所以 S-B 真值 = 切线真值 +
// asin(L / 2R)。

/// C5 的 S-B 真值区间：C5_TRUE_UDEG + asin(L / 300 µm) ≈ 112.0144604°。
fn c5_sb() -> (i64, i64) {
    add_bracket(C5_TRUE_UDEG, asin_bracket(ACID_L_MIN_NM, 300_000))
}

/// C6 的 S-B 真值区间：45° + asin(L / 300 µm) ≈ 47.5432398°。
fn c6_sb() -> (i64, i64) {
    add_bracket(
        (45_000_000, 45_000_000),
        asin_bracket(ACID_L_MIN_NM, 300_000),
    )
}

/// arc_side 的 S-B 真值区间：∠((0, 5), (−4, 3)) + asin(L / 500 µm) ≈ 54.6557255°（(0, 1) 为矩形边向上，
/// (−4, 3)/5 为外侧圆在 (150, 200) µm 处的逆时针切线）。
fn arc_side_sb() -> (i64, i64) {
    let tangent = angle_bracket_udeg((0, 5), (-4, 3)).expect("non-zero directions");
    add_bracket(tangent, asin_bracket(ACID_L_MIN_NM, 500_000))
}

/// 区间 [lower, upper] 含真值区间 truth。
fn contains(f: &Value, truth: (i64, i64)) -> bool {
    let (lower, upper) = bounds(f);
    lower <= truth.0 && upper >= truth.1
}

/// 047：v = (0, 0) 的凹口，后向沿 (−1, 0) 的直边，前向在距 v 约 a 处有真实拐角 C，再沿另一方向远去。
fn near_vertex_region(c: (i64, i64), far: (i64, i64)) -> Vec<(i64, i64)> {
    vec![
        (-2 * MM, 0),
        (0, 0),
        c,
        far,
        (2 * MM, MM),
        (2 * MM, 2 * MM),
        (-2 * MM, 2 * MM),
    ]
}

/// 049：圆心 (150 µm, 0)、R = 150 µm 的 1/4 圆按有理参数化 t = k/N 取 N + 1 个整数点（无开方 / 三角），
/// 自 (0, 0) 到 (150 µm, 150 µm)，再接远处的直边闭合；(0, 0) 处后向沿 (−1, 1)。
fn poly150(n: i64) -> Vec<(i64, i64)> {
    let r = 150_000;
    let mut pts: Vec<(i64, i64)> = (0..=n)
        .map(|k| {
            let d = n * n + k * k;
            (
                r - (r * (n * n - k * k) + d / 2) / d,
                (r * 2 * k * n + d / 2) / d,
            )
        })
        .collect();
    pts.extend([
        (2 * MM, 150_000),
        (2 * MM, -2 * MM),
        (-2 * MM, -2 * MM),
        (-2 * MM, MM),
        (-MM, MM),
    ]);
    pts
}

/// 060：NOTCH40 的上边改为 I0J0 的 G03 退化圆弧（逐字取自 analyze Run 的 evidence/inputs/degen/top.gbr）。
const DEGEN: &str = "G36*\nX-2500000Y-1500000D02*\nX-200000Y-1500000D01*\nX-200000Y-205212D01*\nX-436185Y-205212D01*\nX-1000000Y0D01*\nX-436185Y205212D01*\nX-200000Y205212D01*\nX-200000Y1500000D01*\nG75*\nG03*\nX-2500000Y1500000I0J0D01*\nG01*\nX-2500000Y-1500000D01*\nG37*\n";

#[test]
fn acid_arc_trace_keeps_notch_precision() {
    let at38 = audit_layer(&notch_arc("0.2"), "38deg");
    let check = &at38["data"]["checks"][0];
    assert_eq!(check["verdict"], "pass", "{at38}");
    assert_eq!(
        check["counts"],
        serde_json::json!({"pass": 258, "fail": 0, "uncertain": 0}),
        "{at38}"
    );
    assert!(findings(&at38).is_empty(), "{at38}");

    let at42 = audit_layer(&notch_arc("0.2"), "42deg");
    let found = near(&at42, NOTCH);
    assert_eq!(found.len(), 1, "{at42}");
    let f = found[0];
    let m = &f["measured"];
    assert_eq!(f["verdict"], "fail", "{f}");
    assert_eq!(m["lower"], 38_209_421, "{f}");
    assert_eq!(m["upper"], 41_790_622, "{f}");
    assert_eq!(m["uncertain_reasons"], serde_json::json!([]), "{f}");

    let plain = audit_layer(NOTCH40, "42deg");
    let base = near(&plain, NOTCH);
    assert_eq!(base.len(), 1, "{plain}");
    assert_eq!(m["lower"], base[0]["measured"]["lower"], "{f}\n{plain}");
    assert_eq!(m["upper"], base[0]["measured"]["upper"], "{f}\n{plain}");
}

#[test]
fn acid_thin_arc_trace_only_near_endpoints() {
    let out = audit_layer(&notch_arc("0.01"), "38deg");
    let check = &out["data"]["checks"][0];
    assert_eq!(check["counts"]["fail"], 0, "{out}");
    assert!(near(&out, NOTCH).is_empty(), "{out}");
    assert_eq!(check["listed"], check["counts"]["uncertain"], "{out}");
    let r2 = i128::from(50 * UM) * i128::from(50 * UM);
    for f in findings(&out) {
        let at = location(f);
        assert!(ARC_ENDS.iter().any(|&e| dist2(at, e) <= r2), "{f}");
    }
}

/// 048 半径失配：G75 + G03 自 MISM_S 逆时针到 (−1 mm, 0)、圆心原点的 region 圆弧，起点半径
/// |S| ≈ 1_001_500 nm 比终点半径 1 mm 大约 1_500 nm（analyze Run 的 mism46 起点外移）；S 处后侧沿直边到
/// MISM_B0，前侧沿圆弧。
const MISM1500: &str = "G75*\nG36*\nX-11054Y1001439D02*\nG03*\nX-1000000Y0I11054J-1001439D01*\nG01*\nX-1000000Y-1500000D01*\nX1500000Y-1500000D01*\nX1500000Y1883660D01*\nX-1579743Y1883660D01*\nX-11054Y1001439D01*\nG37*\n";

/// MISM1500 的圆弧起点 S（nm）。
const MISM_S: (i64, i64) = (-11_054, 1_001_439);

/// MISM1500 中 S 后侧直边的另一端（nm）。
const MISM_B0: (i64, i64) = (-1_579_743, 1_883_660);

/// MISM1500 的终点半径²（|E|² = (1 mm)²）。
const MISM_E2: i128 = 1_000_000_000_000;

/// 圆心原点、|q|² = rho2 的圆上自 s 逆时针第一个满足 |q − s| = L 的点 q 与后侧直边方向 back − s 的夹角
/// （S-B 真值）的 µdeg 区间。n = |s|²，c2 = n + rho2 − L²（= 2·q·s），q = (c2·s + k·s⊥) / 2n，
/// s⊥ = (−s.y, s.x)，k = √(4·rho2·n − c2²) > 0（逆时针侧）。真实 k ∈ [⌊√⌋, ⌊√⌋ + 1]，q 对 k 线性，
/// 两端点每轴取 floor / ceil 得到含真点 q 的整数盒；盒不含 s（|q − s| = L），盒内方向的夹角范围由
/// 4 个角点张成，取各角点 angle_bracket_udeg 的外侧端点。rho2 = |s|² 为圆 |S| 解释；rho2 = |E|² 为
/// 圆 |E| 解释（起点径向跳变 ≈ 1.5 µm < L 后沿 |E| 圆）。
fn circle_chord_bracket(s: (i64, i64), rho2: i128, back: (i64, i64)) -> (i64, i64) {
    let sv = (i128::from(s.0), i128::from(s.1));
    let n = sv.0 * sv.0 + sv.1 * sv.1;
    let l2 = i128::from(ACID_L_MIN_NM) * i128::from(ACID_L_MIN_NM);
    let c2 = n + rho2 - l2;
    let k2 = u128::try_from(4 * rho2 * n - c2 * c2).expect("circles intersect");
    let k_lo = i128::try_from(isqrt_floor(k2)).unwrap();
    let den = 2 * n;
    // q(k) 每轴的 (floor, ceil)
    let axis = |c: i128, perp: i128, k: i128| {
        let num = c2 * c + k * perp;
        let floor = num.div_euclid(den);
        (floor, floor + i128::from(num.rem_euclid(den) != 0))
    };
    let (mut x_lo, mut x_hi, mut y_lo, mut y_hi) = (i128::MAX, i128::MIN, i128::MAX, i128::MIN);
    for k in [k_lo, k_lo + 1] {
        let (fx, cx) = axis(sv.0, -sv.1, k);
        let (fy, cy) = axis(sv.1, sv.0, k);
        x_lo = x_lo.min(fx);
        x_hi = x_hi.max(cx);
        y_lo = y_lo.min(fy);
        y_hi = y_hi.max(cy);
    }
    let b = (i128::from(back.0) - sv.0, i128::from(back.1) - sv.1);
    let mut out = (i64::MAX, i64::MIN);
    for (x, y) in [(x_lo, y_lo), (x_lo, y_hi), (x_hi, y_lo), (x_hi, y_hi)] {
        let (lo, hi) = angle_bracket_udeg((x - sv.0, y - sv.1), b).expect("non-zero");
        out = (out.0.min(lo), out.1.max(hi));
    }
    out
}

/// MISM1500 在 θ = 32deg 下 S 处的唯一 finding 与两种解释的真值区间 (t_S, t_E)。
fn mism_run() -> (Value, (i64, i64), (i64, i64)) {
    let out = audit_layer(MISM1500, "32deg");
    let s = (i128::from(MISM_S.0), i128::from(MISM_S.1));
    let t_s = circle_chord_bracket(MISM_S, s.0 * s.0 + s.1 * s.1, MISM_B0);
    let t_e = circle_chord_bracket(MISM_S, MISM_E2, MISM_B0);
    (out, t_s, t_e)
}

#[test]
fn acid_sb_radius_mismatch_not_pass() {
    let (out, t_s, _) = mism_run();
    assert_ne!(out["data"]["checks"][0]["verdict"], "pass", "{out}");
    let found = near(&out, MISM_S);
    assert_eq!(found.len(), 1, "{out}");
    let f = found[0];
    assert_eq!(f["verdict"], "uncertain", "{f}");
    assert!(bounds(f).0 <= t_s.0, "t_S = {t_s:?}: {f}");
}

#[test]
fn acid_sb_radius_mismatch_contains_interpretations() {
    let (out, t_s, t_e) = mism_run();
    let found = near(&out, MISM_S);
    assert_eq!(found.len(), 1, "{out}");
    let (lower, upper) = bounds(found[0]);
    eprintln!("mism1500 S: [{lower}, {upper}]; t_S = {t_s:?}, t_E = {t_e:?}");
    assert!(lower <= t_s.0, "t_S = {t_s:?}: {}", found[0]);
    assert!(upper >= t_e.1, "t_E = {t_e:?}: {}", found[0]);
}

/// 050 near180：(0, 0) 处 13 µm 内微凹、13 µm 处急转凸向远端（铜在上方）。分类弦走到 (56_301, 24_700)
/// 而估凸，L 弦端落在 (13_000, −300) → (56_301, 24_700) 上仍为凹，S-B 真值 ≈ 179.4827350°。
const NEAR180: [(i64, i64); 6] = [
    (-2 * MM, 0),
    (0, 0),
    (13_000, -300),
    (56_301, 24_700),
    (56_301, 2 * MM),
    (-2 * MM, 2 * MM),
];

/// 001 / 050 grp001：A = (0, 0)、B = (2_000, −17) 两个浅凹顶点同组，B 的分类弦被远端顶点拉平；
/// Q1 = (13_611, −116) 分类弦估凸。S-B 真值：A ≈ 179.5117125°、B ≈ 173.0268622°、Q1 ≈ 173.8585754°。
const GRP001: [(i64, i64); 9] = [
    (-2 * MM, 0),
    (0, 0),
    (2_000, -17),
    (13_611, -116),
    (15_200, -1_650),
    (215_200, -1_700),
    (2 * MM, -1_700),
    (2 * MM, 2 * MM),
    (-2 * MM, 2 * MM),
];

/// GRP001 中 B 与 Q1 的下标。
const GRP001_B: usize = 2;
const GRP001_Q1: usize = 3;

/// GRP001 第 i 个顶点的 S-B 真值区间：两侧都沿 region 折线（首尾相接）求弦端。
fn grp001_truth(i: usize) -> (i64, i64) {
    let n = GRP001.len();
    let fwd: Vec<(i64, i64)> = (0..n).map(|k| GRP001[(i + k) % n]).collect();
    let bwd: Vec<(i64, i64)> = (0..n).map(|k| GRP001[(i + n - k) % n]).collect();
    chords_truth(&fwd, &bwd)
}

/// GRP001 在 θ = 176deg 下第 i 个顶点处的唯一 finding：fail 且区间含 S-B 真值。
fn grp001_fails_at(out: &Value, i: usize) {
    let truth = grp001_truth(i);
    let found = near(out, GRP001[i]);
    assert_eq!(found.len(), 1, "{out}");
    let f = found[0];
    eprintln!("grp001 {:?}: {:?}; truth = {truth:?}", GRP001[i], bounds(f));
    assert_eq!(f["verdict"], "fail", "{f}");
    assert!(contains(f, truth), "{truth:?}\n{f}");
}

#[test]
fn acid_sb_near_180_concave_not_pass() {
    let truth = chord_truth(&NEAR180[1..], (-1, 0));
    let out = audit_layer(&region_body(&NEAR180), "180deg");
    assert_ne!(out["data"]["checks"][0]["verdict"], "pass", "{out}");
    let found = near(&out, (0, 0));
    assert_eq!(found.len(), 1, "{out}");
    let f = found[0];
    assert_eq!(f["verdict"], "uncertain", "{f}");
    let (lower, upper) = bounds(f);
    eprintln!("near180 (0, 0): [{lower}, {upper}]; truth = {truth:?}");
    assert!(lower <= truth.0, "{truth:?}\n{f}");
    assert_eq!(upper, 180_000_000, "{f}");
}

#[test]
fn acid_sb_group_member_fails() {
    let out = audit_layer(&region_body(&GRP001), "176deg");
    grp001_fails_at(&out, GRP001_B);
    assert_eq!(out["data"]["checks"][0]["verdict"], "fail", "{out}");
}

#[test]
fn acid_sb_hidden_concave_candidate_fails() {
    let out = audit_layer(&region_body(&GRP001), "176deg");
    grp001_fails_at(&out, GRP001_Q1);
}

#[test]
fn acid_corpus_nm_sawtooth() {
    let pts = c1b_sawtooth();
    let naive = naive_false_fails(&pts);
    assert!(naive > 100, "per-edge false fails = {naive}");
    let body = region_body(&pts);
    let (at170, at60) = (audit_layer(&body, "170deg"), audit_layer(&body, "60deg"));
    notch_check("C1b", C1B_CORNER, &at170, &at60)
        .unwrap_or_else(|e| panic!("{e}\n{at170}\n{at60}"));
}

#[test]
fn acid_corpus_nm_staircase() {
    let pts = c1c_staircase();
    let naive = naive_false_fails(&pts);
    assert!(naive > 100, "per-edge false fails = {naive}");
    let out = audit_layer(&region_body(&pts), "170deg");
    assert!(with_verdict(&out, "fail").is_empty(), "{out}");
    // 距 45° 角尖约 L 的台阶顶点，L 弦端可落在角尖两侧，S-B 真值不连续：只允许 window_unresolved 的
    // uncertain，且位于距两个角尖 ∈ [L − 2δ − 1 µm, L + 2δ + 1 µm] 的环带内（D-A2）
    let tips = [(112 * UM, 0), (0, 112 * UM)];
    let (r_in, r_out) = (
        i128::from(ACID_L_MIN_NM - 2 * ACID_DELTA_NM - UM),
        i128::from(ACID_L_MIN_NM + 2 * ACID_DELTA_NM + UM),
    );
    for f in with_verdict(&out, "uncertain") {
        let reasons = f["measured"]["uncertain_reasons"].as_array().unwrap();
        assert!(reasons.iter().any(|r| r == "window_unresolved"), "{f}");
        let at = location(f);
        assert!(
            tips.iter()
                .any(|&tip| (r_in * r_in..=r_out * r_out).contains(&dist2(at, tip))),
            "{f}"
        );
    }
}

#[test]
fn acid_corpus_report() {
    let mut lines = vec![format!(
        "acid_trap L_min corpus: ACID_WINDOW_FACTOR={ACID_WINDOW_FACTOR} ACID_L_MIN_NM={ACID_L_MIN_NM} ACID_DIR_ERR_UDEG={ACID_DIR_ERR_UDEG} tolerance={ANGLE_TOL_UDEG}"
    )];
    let mut verdicts = Vec::new();

    let (at170, at60) = c1_runs();
    let corner = with_verdict(&at170, "fail")
        .into_iter()
        .find(|f| dist2(location(f), C1_CORNER) <= i128::from(UM) * i128::from(UM));
    lines.push(row(
        "C1 notch θ=170deg",
        Some(alpha_true((1, 0), (0, 1))),
        corner,
    ));
    for f in findings(&at170)
        .iter()
        .filter(|f| dist2(location(f), C1_CORNER) > i128::from(UM) * i128::from(UM))
    {
        lines.push(row("C1 edge θ=170deg", None, Some(f)));
    }
    for f in findings(&at60) {
        lines.push(row("C1 θ=60deg", None, Some(f)));
    }
    lines.push(summary("C1 θ=170deg", &at170));
    lines.push(summary("C1 θ=60deg", &at60));
    verdicts.push(("C1", c1_check(&at170, &at60)));

    let c2 = audit_layer(&c2_arc_chords(), "60deg");
    if findings(&c2).is_empty() {
        lines.push(row("C2 θ=60deg", None, None));
    }
    for f in findings(&c2) {
        lines.push(row("C2 θ=60deg", None, Some(f)));
    }
    lines.push(summary("C2 θ=60deg", &c2));
    let c2_fails = with_verdict(&c2, "fail").len();
    verdicts.push((
        "C2",
        if c2_fails == 0 {
            Ok(())
        } else {
            Err(format!("C2 θ=60deg: {c2_fails} fail(s)"))
        },
    ));

    let (corners, at90, at179) = c3_runs();
    for c in &corners {
        let fails = corner_fails(&at179, c);
        lines.push(row(
            &format!("{} θ=179.9deg", c.name),
            Some(alpha_true(c.u, c.w)),
            fails.first().copied(),
        ));
    }
    for f in findings(&at90) {
        lines.push(row("C3 θ=90deg", None, Some(f)));
    }
    lines.push(summary("C3 θ=90deg", &at90));
    lines.push(summary("C3 θ=179.9deg", &at179));
    verdicts.push(("C3", c3_check(&corners, &at90, &at179)));

    let (wedges, c4) = c4_run();
    for w in &wedges {
        let found = wedge_findings(&c4, w);
        lines.push(row(
            &format!("{} θ=60deg", w.name),
            Some(alpha_true((1, 0), w.dir)),
            found.first().copied(),
        ));
    }
    lines.push(summary("C4 θ=60deg", &c4));
    verdicts.push(("C4", c4_check(&wedges, &c4)));

    let c5 = audit_layer(&c5_via(), "110deg");
    for (i, &at) in C5_JOINTS.iter().enumerate() {
        lines.push(curve_row(
            &format!("C5 via joint {i} θ=110deg"),
            near(&c5, at).first().copied(),
        ));
    }
    lines.push(summary("C5 θ=110deg", &c5));
    let c6 = audit_layer(&c6_a150(), "46deg");
    lines.push(curve_row(
        "C6 a150 θ=46deg",
        near(&c6, (0, 0)).first().copied(),
    ));
    lines.push(summary("C6 θ=46deg", &c6));
    let c1b = region_body(&c1b_sawtooth());
    let (c1b170, c1b60) = (audit_layer(&c1b, "170deg"), audit_layer(&c1b, "60deg"));
    for f in findings(&c1b170) {
        lines.push(curve_row("C1b sawtooth θ=170deg", Some(f)));
    }
    lines.push(summary("C1b θ=170deg", &c1b170));
    lines.push(summary("C1b θ=60deg", &c1b60));
    let c1c = audit_layer(&region_body(&c1c_staircase()), "170deg");
    for f in findings(&c1c) {
        lines.push(curve_row("C1c staircase θ=170deg", Some(f)));
    }
    lines.push(summary("C1c θ=170deg", &c1c));
    let small = audit_layer(&small_curve(), "60deg");
    for f in findings(&small) {
        lines.push(curve_row("small curve θ=60deg", Some(f)));
    }
    lines.push(summary("small curve θ=60deg", &small));

    for (case, v) in &verdicts {
        lines.push(match v {
            Ok(()) => format!("{case}: PASS"),
            Err(e) => format!("{case}: FAIL {e}"),
        });
    }
    let all = verdicts.iter().all(|(_, v)| v.is_ok());
    lines.push(format!(
        "L_min factor {ACID_WINDOW_FACTOR}: {}",
        if all { "CONFIRMED" } else { "NOT CONFIRMED" }
    ));
    println!("{}", lines.join("\n"));
    assert!(all, "{}", lines.join("\n"));
}

#[test]
fn acid_without_threshold_is_not_applicable() {
    let dir = scratch();
    let layer = write(dir.path(), "l1.gbr", &copper(&c1_short_edges()));
    let mut p = params(vec![layer], None);
    p.profile = Some(ProfileId::Jlcpcb);
    let out: Value = serde_json::from_str(&audit_text(p)).unwrap();
    let checks = out["data"]["checks"].as_array().unwrap();
    assert!(!checks.is_empty(), "{out}");
    for e in checks {
        assert_eq!(e["check"], "acid_trap");
        assert_eq!(e["verdict"], "not_applicable", "{out}");
        assert_eq!(e["reasons"], serde_json::json!(["threshold_not_provided"]));
    }
    assert!(findings(&out).is_empty(), "{out}");
}

#[test]
fn audit_acid_trap_is_deterministic() {
    let (c3, _) = c3_45deg_corners();
    let (c4, _) = c4_true_acid_traps();
    let body = format!("{}{}{c3}{c4}", c1_short_edges(), c2_arc_chords());
    let dir = scratch();
    let layer = write(dir.path(), "l1.gbr", &copper(&body));
    let profile = profile(dir.path(), "90deg");
    let a = audit_text(params(vec![layer.clone()], Some(profile.clone())));
    let b = audit_text(params(vec![layer], Some(profile)));
    assert_eq!(a, b);
    let out: Value = serde_json::from_str(&a).unwrap();
    // C1 的凹角（90° 在区间内）与 C4 的四个楔角至少给出 finding
    assert!(findings(&out).len() >= 5, "{out}");
}
