//! audit acid_trap 端到端与 L_min 系数 128 的语料回归复测（R7、concern C2）。所有者：TASK-015
//!
//! 语料全部在测试内用整数生成（坐标为整数 nm，FSLAX46Y46 / MOMM，不用三角函数或开方），写入 tempdir；
//! profile 只写 `{"check":"acid_trap","when":{},"threshold":"<θ>deg"}`（不写 severity，验证缺省 warning）。
//!
//! 判定规则（写死）：
//!
//! - C1 短边：G36 region 整体为 L 形，恰含 1 个空气侧 90° 的凹角，各边每 7 µm 一个顶点、交替 0 / 30 nm
//!   的外法向偏移。θ = 170deg 时只有凹角处 1 条 fail，长边上 0 条 fail；θ = 60deg 时 0 fail、0 uncertain；
//! - C2 圆弧弦：0.25 mm 走线以 90° 接入直径 0.6 / 1.0 / 2.0 mm 的圆焊盘，另有 G75 凹圆弧缺口（半径
//!   0.5 mm）的 region。θ = 60deg 时 0 fail（uncertain 计数打印、不断言）；
//! - C3 45° 拐角：线宽 0.15 / 0.25 / 0.5 mm、段长 ≥ 1 mm 的折线，内角空气侧 135°。θ = 90deg 时 0 fail、
//!   0 uncertain；θ = 179.9deg 时每个拐角恰 1 条 fail 且 |measured.value − α_true| ≤ 1_800_000；
//! - C4 真酸角：两条 0.2 mm、长约 2 mm 的走线自同一起点沿 (1,0) 与 (12,5) / (4,3) / (1,1) / (3,4) 发散。
//!   θ = 60deg 时四个楔角全部 fail，且 |measured.value − α_true| ≤ 1_800_000。
//!
//! α_true = angle_bracket_udeg 作用于构造方向向量所得区间的中点。L_min = 128 通过 ⇔ 以上断言全部成立。
//! 复测命令：`cargo test -p copperlens-engine --test audit_acid_trap --locked -- --nocapture`。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::audit::checks::acid_trap::{
    angle_bracket_udeg, ACID_DIR_ERR_UDEG, ACID_L_MIN_NM, ACID_WINDOW_FACTOR,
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
    // 凹角 90° 的区间按 2 × ACID_DIR_ERR_UDEG 放宽
    let lower = f["measured"]["lower"].as_i64().unwrap();
    let upper = f["measured"]["upper"].as_i64().unwrap();
    assert!(lower <= 90_000_000 && 90_000_000 <= upper, "{f}");
    assert!(upper - lower <= 4 * ACID_DIR_ERR_UDEG + 4, "{f}");
    assert_eq!(at60["data"]["checks"][0]["verdict"], "pass", "{at60}");
}

#[test]
fn acid_corpus_arc_chords() {
    let out = audit_layer(&c2_arc_chords(), "60deg");
    let fails = with_verdict(&out, "fail");
    assert!(fails.is_empty(), "{out}");
    println!(
        "C2 θ=60deg uncertain = {}",
        with_verdict(&out, "uncertain").len()
    );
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
