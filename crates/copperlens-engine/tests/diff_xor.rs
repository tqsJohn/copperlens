//! diff 层铜 XOR 集成测试：区间含真值（对抗用例、共边贴壁、共点、固定种子随机探针）、相同图元
//! 序列精确为 0、拒绝与 compose 诊断改写、分配前预算、确定性。真值一律在测试内用整数求出（π 用
//! [3_141_592, 3_141_593]·10⁻⁶ 的整数括号）。所有者：TASK-008

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use copperlens_engine::diff;
use copperlens_engine::diff::side::{load_side, Side, SideBoard};
use copperlens_engine::diff::xor::{
    layer_xor, layer_xor_with_limits, xor_meter, LayerXor, XorSide, XorValue,
};
use copperlens_engine::load::expand_one_labeled;
use copperlens_engine::measure::budget::Limits;
use copperlens_geom::expand::Item;
use copperlens_model::diag::Diagnostic;
use copperlens_model::interval::BoundKind;
use copperlens_model::json::JSON_SAFE_INT_MAX;
use copperlens_model::nm::{Nm, Point};
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::DiffRequest;
use serde_json::Value;

const SPANS_ZERO: &str = "interval_spans_zero";
/// 新侧层 path 为 `new:top.gbr` 时层对的 xor 输出键。
const XOR_OUTPUT: &str = "layer:new:top.gbr/xor";
const ORIGIN: Point = Point { x: Nm(0), y: Nm(0) };
/// π 的整数括号：π ∈ [PI_LO, PI_HI] / 10^6。
const PI_LO: i128 = 3_141_592;
const PI_HI: i128 = 3_141_593;

/// 铜层 Gerber：顶层铜的 X2 角色 + header + 4.6 格式（坐标即 nm）+ body。
fn gerber(header: &str, body: &str) -> String {
    format!(
        "%TF.FileFunction,Copper,L1,Top*%\n{header}%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n{body}M02*\n"
    )
}

fn copper(body: &str) -> String {
    gerber("", body)
}

/// 闭合矩形 region（nm）。
fn region(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
    format!(
        "G36*\nX{x0}Y{y0}D02*\nX{x1}Y{y0}D01*\nX{x1}Y{y1}D01*\nX{x0}Y{y1}D01*\nX{x0}Y{y0}D01*\nG37*\n"
    )
}

/// 圆光圈定义，直径以 µm 给出。
fn circle_aperture(code: u32, diameter_um: i64) -> String {
    format!(
        "%ADD{code}C,{}.{:03}*%\n",
        diameter_um / 1000,
        diameter_um % 1000
    )
}

fn flash(x: i64, y: i64) -> String {
    format!("X{x}Y{y}D03*\n")
}

fn stroke(x0: i64, y0: i64, x1: i64, y1: i64) -> String {
    format!("X{x0}Y{y0}D02*\nX{x1}Y{y1}D01*\n")
}

fn at(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

/// 一侧：单文件 top.gbr 加载、以带侧前缀的 path 展开。
struct Rev {
    board: SideBoard,
    label: String,
    items: Option<Vec<Item>>,
}

impl Rev {
    fn load(side: Side, text: &str) -> Rev {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir");
        let path = dir.path().join("top.gbr");
        fs::write(&path, text).expect("write test file");
        let mut board = load_side(side, &[path], &[]).expect("load_side succeeds");
        let SideBoard {
            board: model,
            meter,
            ..
        } = &mut board;
        let layer = &model.layers[0];
        let label = side.label(&layer.path);
        let items = expand_one_labeled(layer, &label, meter).and_then(|e| e.items.known().cloned());
        Rev {
            board,
            label,
            items,
        }
    }

    fn old(body: &str) -> Rev {
        Rev::load(Side::Old, &copper(body))
    }

    fn new(body: &str) -> Rev {
        Rev::load(Side::New, &copper(body))
    }

    fn side(&self) -> XorSide<'_> {
        XorSide {
            path: &self.label,
            layer: &self.board.board.layers[0],
            items: self.items.as_deref(),
            blocked_by: Vec::new(),
            fill: None,
        }
    }
}

fn run(old: &Rev, new: &Rev, align: Point) -> (XorValue, Vec<Diagnostic>) {
    let mut meter = xor_meter(1);
    let mut diags = Vec::new();
    let value = layer_xor(&old.side(), &new.side(), align, &mut meter, &mut diags);
    (value, diags)
}

fn known(value: &XorValue) -> &LayerXor {
    match value {
        XorValue::Known(xor) => xor,
        other => panic!("xor is not known: {other:?}"),
    }
}

/// (lower, value, upper)，µm²。
fn um2(xor: &LayerXor) -> (i64, i64, i64) {
    let a = &xor.area_mm2;
    (a.lower.um2(), a.value.um2(), a.upper.um2())
}

/// 区间包含真值括号 [lo, hi]（µm²）。
fn contains(xor: &LayerXor, lo: i64, hi: i64) -> bool {
    let (lower, _, upper) = um2(xor);
    lower <= lo && hi <= upper
}

fn assert_contains(xor: &LayerXor, lo: i64, hi: i64) {
    assert!(
        contains(xor, lo, hi),
        "interval {:?} does not contain the truth [{lo}, {hi}] µm²: {xor:?}",
        um2(xor)
    );
}

/// π·s µm² 的整数括号 [⌊PI_LO·s / 10^6⌋, ⌈PI_HI·s / 10^6⌉]。
fn pi_bracket(s: i128) -> (i64, i64) {
    let lo = PI_LO * s / 1_000_000;
    let hi = (PI_HI * s + 999_999) / 1_000_000;
    (
        i64::try_from(lo).expect("fits"),
        i64::try_from(hi).expect("fits"),
    )
}

fn assert_identical(xor: &LayerXor) {
    assert_eq!(xor.method, "identical_items", "{xor:?}");
    assert_eq!(um2(xor), (0, 0, 0));
    assert_eq!(xor.area_mm2.bound_kind, BoundKind::Proven);
    assert!(
        !xor.uncertain && xor.uncertain_reasons.is_empty(),
        "{xor:?}"
    );
    assert_eq!(xor.bbox_nm, None);
}

fn codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

// ① LPC 挖去的 1 mm 方孔：真值 1_000_000 µm²
#[test]
fn xor_clear_cutout_contains_exact_area() {
    let old = Rev::old(&format!(
        "{}%LPC*%\n{}",
        region(0, 0, 2_000_000, 2_000_000),
        region(500_000, 500_000, 1_500_000, 1_500_000)
    ));
    let new = Rev::new(&region(0, 0, 2_000_000, 2_000_000));
    let (value, diags) = run(&old, &new, ORIGIN);
    let xor = known(&value);
    assert_contains(xor, 1_000_000, 1_000_000);
    assert!(um2(xor).0 > 0, "{xor:?}");
    assert!(
        !xor.uncertain && xor.uncertain_reasons.is_empty(),
        "{xor:?}"
    );
    assert_eq!(xor.method, "e6_boolean_xor");
    assert_eq!(xor.area_mm2.bound_kind, BoundKind::Empirical);
    let bbox = xor.bbox_nm.expect("bbox of the change");
    assert_eq!(
        (bbox.x0, bbox.y0, bbox.x1, bbox.y1),
        (Nm(500_000), Nm(500_000), Nm(1_500_000), Nm(1_500_000))
    );
    assert!(diags.is_empty(), "{diags:#?}");
}

// ② 走线加长 Δ = 0.1 mm：真值 w·Δ
#[test]
fn xor_stroke_extension_contains_w_delta() {
    let ap = circle_aperture(11, 250);
    let old = Rev::old(&format!("{ap}D11*\n{}", stroke(0, 0, 10_000_000, 0)));
    let new = Rev::new(&format!("{ap}D11*\n{}", stroke(0, 0, 10_100_000, 0)));
    let (value, _) = run(&old, &new, ORIGIN);
    let xor = known(&value);
    let truth = i64::try_from(250_000i128 * 100_000 / 1_000_000).expect("fits");
    assert_eq!(truth, 25_000);
    assert_contains(xor, truth, truth);
    assert!(um2(xor).0 > 0, "{xor:?}");
}

// ③ 两个分离的 1 mm 圆：真值 2·π·250_000 µm²
#[test]
fn xor_disjoint_circles_contains_pi_bracket() {
    let ap = circle_aperture(10, 1_000);
    let old = Rev::old(&format!("{ap}D10*\n{}", flash(0, 0)));
    let new = Rev::new(&format!("{ap}D10*\n{}", flash(5_000_000, 0)));
    let (value, _) = run(&old, &new, ORIGIN);
    let xor = known(&value);
    let (lo, hi) = pi_bracket(2 * 500 * 500);
    assert_eq!((lo, hi), (1_570_796, 1_570_797));
    assert_contains(xor, lo, hi);
    assert!(!xor.uncertain, "{xor:?}");
}

// ④ 1 nm 的变化：真值 1 µm²，区间跨 0
#[test]
fn xor_one_nm_change_spans_zero() {
    let old = Rev::old(&region(0, 0, 1_000_000, 1_000_000));
    let new = Rev::new(&region(0, 0, 1_000_000, 1_000_001));
    let (value, _) = run(&old, &new, ORIGIN);
    let xor = known(&value);
    assert_contains(xor, 1, 1);
    assert_eq!(um2(xor).0, 0);
    assert!(xor.uncertain, "{xor:?}");
    assert_eq!(xor.uncertain_reasons, [SPANS_ZERO]);
}

// ⑤ D 码重排：图元序列相同 → identical_items
#[test]
fn xor_renumbered_dcode_is_identical() {
    let body = |pad: u32, track: u32| {
        format!(
            "{}{}D{pad}*\n{}D{track}*\n{}",
            circle_aperture(10, if pad == 10 { 800 } else { 250 }),
            circle_aperture(11, if pad == 11 { 800 } else { 250 }),
            flash(1_000_000, 1_000_000),
            stroke(0, 0, 5_000_000, 0)
        )
    };
    let old = Rev::old(&body(10, 11));
    let new = Rev::new(&body(11, 10));
    let (value, diags) = run(&old, &new, ORIGIN);
    assert_identical(known(&value));
    assert!(diags.is_empty(), "{diags:#?}");
}

// ⑥ 新版本整体平移 (1 mm, 2 mm)，align 抵消 → identical_items
#[test]
fn xor_aligned_translation_is_identical() {
    let body = |dx: i64, dy: i64| {
        format!(
            "{}{}D10*\n{}D11*\n{}",
            circle_aperture(10, 800),
            circle_aperture(11, 250),
            flash(1_000_000 + dx, 1_000_000 + dy),
            stroke(dx, dy, 5_000_000 + dx, dy)
        )
    };
    let old = Rev::old(&body(0, 0));
    let new = Rev::new(&body(1_000_000, 2_000_000));
    let (value, _) = run(&old, &new, at(1_000_000, 2_000_000));
    assert_identical(known(&value));
    // 不对齐时不是相同图元
    let (value, _) = run(&old, &new, ORIGIN);
    assert_eq!(known(&value).method, "e6_boolean_xor");
}

/// 焊盘 + 走线 + 矩形 region（region 坐标随 (dx, dy) 平移）。
fn pad_track_region(dx: i64, dy: i64) -> String {
    format!(
        "{}{}D10*\n{}D11*\n{}{}",
        circle_aperture(10, 800),
        circle_aperture(11, 250),
        flash(1_000_000 + dx, 1_000_000 + dy),
        stroke(dx, dy, 5_000_000 + dx, dy),
        region(
            4_000_000 + dx,
            -1_000_000 + dy,
            6_000_000 + dx,
            1_000_000 + dy
        )
    )
}

// ⑤b CP-ECO-MISMATCH 回归：几何不变、只有源字节偏移不同（新侧文件头多一行 G04，region 轮廓的
// SrcPos 随之后移）→ identical_items；region 顶点差 1 nm 时仍不是相同图元
#[test]
fn xor_region_byte_offset_only_is_identical() {
    let old = Rev::old(&pad_track_region(0, 0));
    let new = Rev::load(
        Side::New,
        &format!("G04 offset only*\n{}", copper(&pad_track_region(0, 0))),
    );
    let (value, diags) = run(&old, &new, ORIGIN);
    assert_identical(known(&value));
    assert!(diags.is_empty(), "{diags:#?}");

    let moved = pad_track_region(0, 0).replacen("X6000000Y1000000D01*", "X6000001Y1000000D01*", 1);
    let new = Rev::load(Side::New, &format!("G04 offset only*\n{}", copper(&moved)));
    let (value, _) = run(&old, &new, ORIGIN);
    assert_eq!(known(&value).method, "e6_boolean_xor");
}

// ⑥b 含 region 的整体平移 (1 mm, 2 mm)：坐标文本变长使 region 的字节偏移不同，align 抵消后仍是
// identical_items
#[test]
fn xor_aligned_translated_region_is_identical() {
    let old = Rev::old(&pad_track_region(0, 0));
    let new = Rev::new(&pad_track_region(1_000_000, 2_000_000));
    let (value, diags) = run(&old, &new, at(1_000_000, 2_000_000));
    assert_identical(known(&value));
    assert!(diags.is_empty(), "{diags:#?}");
}

/// 两圆部件的宏光圈，用 D{code} flash 在 (x, y)；diameter 为第一个圆的直径文本（mm）。
fn macro_flash(code: u32, diameter: &str, x: i64, y: i64) -> String {
    format!(
        "%AMPAD2*1,1,{diameter},0,0*1,1,0.4,1,0*%\n%ADD{code}PAD2*%\nD{code}*\n{}",
        flash(x, y)
    )
}

// ⑤c 宏光圈 D 码换号（Group 的 GroupKey.aperture 不同、部件与位置相同）→ identical_items；
// 位置或部件不同仍不是相同图元
#[test]
fn xor_renumbered_macro_dcode_is_identical() {
    let old = Rev::old(&macro_flash(10, "0.8", 1_000_000, 1_000_000));
    let new = Rev::new(&macro_flash(20, "0.8", 1_000_000, 1_000_000));
    let (value, diags) = run(&old, &new, ORIGIN);
    assert_identical(known(&value));
    assert!(diags.is_empty(), "{diags:#?}");

    let new = Rev::new(&macro_flash(20, "0.8", 1_000_001, 1_000_000));
    let (value, _) = run(&old, &new, ORIGIN);
    assert_eq!(known(&value).method, "e6_boolean_xor");
    let new = Rev::new(&macro_flash(20, "0.9", 1_000_000, 1_000_000));
    let (value, _) = run(&old, &new, ORIGIN);
    assert_eq!(known(&value).method, "e6_boolean_xor");
}

// ⑦ 负片层：Blocked + diff_xor_layer_blocked
#[test]
fn xor_negative_layer_blocked() {
    let body = region(0, 0, 1_000_000, 1_000_000);
    let old = Rev::old(&body);
    let new = Rev::load(Side::New, &gerber("%TF.FilePolarity,Negative*%\n", &body));
    let (value, diags) = run(&old, &new, ORIGIN);
    assert_eq!(value, XorValue::Blocked);
    let d = diags
        .iter()
        .find(|d| d.code.as_str() == "diff_xor_layer_blocked")
        .unwrap_or_else(|| panic!("no diff_xor_layer_blocked: {diags:#?}"));
    assert_eq!(d.affected_outputs, [XOR_OUTPUT]);
    assert_eq!(d.spans[0].path, "new:top.gbr");
    assert!(
        d.message.starts_with(
            "the copper XOR of old:top.gbr and new:top.gbr is not computed: new:top.gbr "
        ),
        "{}",
        d.message
    );
}

// ⑧ 自交 region 且无 region_fill：compose 诊断改写到 xor 输出，resolve_with 带侧前缀
#[test]
fn xor_ambiguous_region_blocked_with_prefixed_resolve() {
    let old = Rev::old(&region(0, 0, 2_000_000, 2_000_000));
    // 五角星：中心五边形环绕数 2，nonzero 与 evenodd 面积不同
    let star = "G36*\nX1000000Y2000000D02*\nX412000Y191000D01*\nX1951000Y1309000D01*\nX49000Y1309000D01*\nX1588000Y191000D01*\nX1000000Y2000000D01*\nG37*\n";
    let new = Rev::new(star);
    let (value, diags) = run(&old, &new, ORIGIN);
    assert_eq!(value, XorValue::Blocked);
    let d = diags
        .iter()
        .find(|d| !d.resolve_with.is_empty())
        .unwrap_or_else(|| panic!("no region_fill diagnostic: {diags:#?}"));
    assert!(d.code.as_str().starts_with("geom_region_"), "{d:#?}");
    assert_eq!(d.affected_outputs, [XOR_OUTPUT]);
    for r in &d.resolve_with {
        assert!(r.cli.starts_with("--region-fill new:"), "{}", r.cli);
    }
    for d in &diags {
        assert!(d.affected_outputs.iter().all(|o| o == XOR_OUTPUT), "{d:#?}");
    }
}

// ⑨ 单层 tick 上限 1：compose 之前拒绝，计数器不计费
#[test]
fn xor_budget_refuses_before_compose() {
    let ap = circle_aperture(10, 1_000);
    let old = Rev::old(&format!("{ap}D10*\n{}", flash(0, 0)));
    let new = Rev::new(&format!("{ap}D10*\n{}", flash(5_000_000, 0)));
    let limits = Limits {
        layer_ticks: 1,
        ..Limits::DEFAULT
    };
    let mut meter = xor_meter(1);
    let mut diags = Vec::new();
    let value = layer_xor_with_limits(
        &old.side(),
        &new.side(),
        ORIGIN,
        &mut meter,
        &limits,
        &mut diags,
    );
    assert_eq!(value, XorValue::Blocked);
    assert_eq!(meter.used(), 0);
    assert_eq!(
        codes(&diags),
        ["measure_work_budget_exceeded"],
        "{diags:#?}"
    );
    assert_eq!(diags[0].affected_outputs, [XOR_OUTPUT]);
}

// ⑩ 同输入两次结果逐字节相同
#[test]
fn xor_is_deterministic() {
    let text = |value: &XorValue, diags: &[Diagnostic]| {
        serde_json::to_string(&(value, diags)).expect("serializes")
    };
    let ap = circle_aperture(10, 1_000);
    let first = {
        let old = Rev::old(&format!(
            "{ap}D10*\n{}{}",
            flash(0, 0),
            region(0, 0, 1_000_000, 3_000_000)
        ));
        let new = Rev::new(&format!("{ap}D10*\n{}", flash(300_000, 0)));
        let (value, diags) = run(&old, &new, ORIGIN);
        text(&value, &diags)
    };
    let second = {
        let old = Rev::old(&format!(
            "{ap}D10*\n{}{}",
            flash(0, 0),
            region(0, 0, 1_000_000, 3_000_000)
        ));
        let new = Rev::new(&format!("{ap}D10*\n{}", flash(300_000, 0)));
        let (value, diags) = run(&old, &new, ORIGIN);
        text(&value, &diags)
    };
    assert_eq!(first, second);
    assert!(first.contains("\"e6_boolean_xor\""), "{first}");
}

// ⑪ 一个矩形拆成两个共边贴壁的矩形：真值 0
#[test]
fn xor_shared_edge_split_contains_zero() {
    let old = Rev::old(&region(0, 0, 2_000_000, 1_000_000));
    let new = Rev::new(&format!(
        "{}{}",
        region(0, 0, 1_000_000, 1_000_000),
        region(1_000_000, 0, 2_000_000, 1_000_000)
    ));
    let (value, _) = run(&old, &new, ORIGIN);
    let xor = known(&value);
    assert_eq!(xor.method, "e6_boolean_xor");
    assert_contains(xor, 0, 0);
    assert_eq!(um2(xor).0, 0);
    if um2(xor).2 > 0 {
        assert!(xor.uncertain, "{xor:?}");
        assert_eq!(xor.uncertain_reasons, [SPANS_ZERO]);
    }
}

// ⑫ 两个只在一点相接的方形：顺序不同真值 0，只剩一个时真值 1 mm²
#[test]
fn xor_corner_touching_regions() {
    let a = region(0, 0, 1_000_000, 1_000_000);
    let b = region(1_000_000, 1_000_000, 2_000_000, 2_000_000);
    let old = Rev::old(&format!("{a}{b}"));
    let new_a = Rev::new(&format!("{b}{a}"));
    let (value, _) = run(&old, &new_a, ORIGIN);
    let xor = known(&value);
    assert_eq!(xor.method, "e6_boolean_xor");
    assert_contains(xor, 0, 0);
    let new_b = Rev::new(&a);
    let (value, _) = run(&old, &new_b, ORIGIN);
    let xor = known(&value);
    assert_contains(xor, 1_000_000, 1_000_000);
    assert!(um2(xor).0 > 0, "{xor:?}");
}

/// xorshift64（固定种子，不引入随机数依赖）。
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// [lo, hi] 中的整数。
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        let span = u64::try_from(hi - lo + 1).expect("hi >= lo");
        lo + i64::try_from(self.next() % span).expect("fits")
    }
}

const SEED: u64 = 0x5EED_C0FF_EE00_0001;
/// 坐标范围 0..=5 mm，以 µm 计。
const MAX_UM: i64 = 5_000;

type Rect = [i64; 4];

fn random_rect(rng: &mut XorShift, x_max: i64) -> Rect {
    let x0 = rng.range(0, x_max - 1);
    let x1 = rng.range(x0 + 1, x_max);
    let y0 = rng.range(0, MAX_UM - 1);
    let y1 = rng.range(y0 + 1, MAX_UM);
    [x0, y0, x1, y1]
}

/// 第 i 对矩形：独立 / 包含 / 贴边 / 一条边微移。
fn rect_pair(rng: &mut XorShift, i: usize) -> (Rect, Rect) {
    match i % 4 {
        0 => (random_rect(rng, MAX_UM), random_rect(rng, MAX_UM)),
        1 => {
            let a = random_rect(rng, MAX_UM);
            let x0 = rng.range(a[0], a[2] - 1);
            let x1 = rng.range(x0 + 1, a[2]);
            let y0 = rng.range(a[1], a[3] - 1);
            let y1 = rng.range(y0 + 1, a[3]);
            (a, [x0, y0, x1, y1])
        }
        2 => {
            let a = random_rect(rng, MAX_UM - 1);
            let x1 = rng.range(a[2] + 1, MAX_UM);
            let y0 = rng.range(0, MAX_UM - 1);
            let y1 = rng.range(y0 + 1, MAX_UM);
            (a, [a[2], y0, x1, y1])
        }
        _ => {
            let a = random_rect(rng, MAX_UM);
            let mut b = a;
            let k = usize::try_from(rng.range(0, 3)).expect("fits");
            let lo = if k == 2 {
                a[0] + 1
            } else if k == 3 {
                a[1] + 1
            } else {
                0
            };
            let hi = match k {
                0 => a[2] - 1,
                1 => a[3] - 1,
                _ => MAX_UM,
            };
            b[k] = rng.range(lo, hi);
            (a, b)
        }
    }
}

fn rect_area(r: &Rect) -> i64 {
    (r[2] - r[0]) * (r[3] - r[1])
}

fn rect_body(r: &Rect) -> String {
    region(r[0] * 1000, r[1] * 1000, r[2] * 1000, r[3] * 1000)
}

/// 两个圆（圆心与半径，µm）：分离（圆心距 ≥ 半径和）或同心。
fn circle_pair(rng: &mut XorShift, i: usize) -> ([i64; 3], [i64; 3], i128) {
    let r1 = rng.range(1, 1_000);
    let r2 = rng.range(1, 1_000);
    let (sq1, sq2) = (i128::from(r1 * r1), i128::from(r2 * r2));
    if i.is_multiple_of(2) {
        let c = [rng.range(0, MAX_UM), rng.range(0, MAX_UM)];
        ([c[0], c[1], r1], [c[0], c[1], r2], (sq1 - sq2).abs())
    } else {
        loop {
            let a = [rng.range(0, MAX_UM), rng.range(0, MAX_UM)];
            let b = [rng.range(0, MAX_UM), rng.range(0, MAX_UM)];
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            if dx * dx + dy * dy >= (r1 + r2) * (r1 + r2) {
                return ([a[0], a[1], r1], [b[0], b[1], r2], sq1 + sq2);
            }
        }
    }
}

fn circle_body(c: &[i64; 3]) -> String {
    format!(
        "{}D10*\n{}",
        circle_aperture(10, 2 * c[2]),
        flash(c[0] * 1000, c[1] * 1000)
    )
}

// ⑬ 固定种子随机探针：240 对（160 对矩形、80 对圆）全部含真值
#[test]
fn xor_seeded_probe_contains_truth() {
    let mut rng = XorShift(SEED);
    let mut failures = Vec::new();
    let mut check = |i: usize, old_body: String, new_body: String, lo: i64, hi: i64| {
        let old = Rev::old(&old_body);
        let new = Rev::new(&new_body);
        let (value, diags) = run(&old, &new, ORIGIN);
        match &value {
            XorValue::Known(xor) if contains(xor, lo, hi) => {}
            _ => failures.push(format!(
                "seed {SEED:#x} case {i}: truth [{lo}, {hi}] µm², xor {value:?}, diagnostics {:?}\n  old: {old_body:?}\n  new: {new_body:?}",
                codes(&diags)
            )),
        }
    };
    for i in 0..160 {
        let (a, b) = rect_pair(&mut rng, i);
        let ix = [
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ];
        let inter = if ix[0] < ix[2] && ix[1] < ix[3] {
            rect_area(&ix)
        } else {
            0
        };
        let truth = rect_area(&a) + rect_area(&b) - 2 * inter;
        check(i, rect_body(&a), rect_body(&b), truth, truth);
    }
    for i in 0..80 {
        let (a, b, s) = circle_pair(&mut rng, i);
        let (lo, hi) = pi_bracket(s);
        check(160 + i, circle_body(&a), circle_body(&b), lo, hi);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 单条走线（0.25 mm 圆光圈）；extra 追加在走线之后。
fn track_and(extra: &str) -> String {
    format!(
        "{}D11*\n{}{extra}",
        circle_aperture(11, 250),
        stroke(0, 0, 1_000_000, 0)
    )
}

// ⑭ COR-006（来源 run-3af3ca6db70a/work/repro/out/sweep.sh 与 review-findings COR-006）：新侧按
// −align = +(2^53 − 1) 平移后变化包围盒的 x1 超出 JSON 安全整数界 → bbox_nm 为 null 并发
// json_integer_out_of_range 阻断 xor/bbox_nm；面积区间照常给出（平移不改变面积）
#[test]
fn xor_bbox_beyond_json_range_is_blocked_not_internal() {
    let old = Rev::old(&track_and(""));
    let new = Rev::new(&track_and(&format!(
        "{}D10*\n{}",
        circle_aperture(10, 800),
        flash(500_000, 2_000_000)
    )));
    let (value, diags) = run(&old, &new, at(-JSON_SAFE_INT_MAX, 0));
    let xor = known(&value);
    assert_eq!(xor.method, "e6_boolean_xor", "{xor:?}");
    assert!(um2(xor).0 > 0, "{xor:?}");
    assert!(!xor.uncertain, "{xor:?}");
    assert_eq!(xor.bbox_nm, None, "{xor:?}");
    let out_of_range: Vec<_> = diags
        .iter()
        .filter(|d| d.code.as_str() == "json_integer_out_of_range")
        .collect();
    assert_eq!(out_of_range.len(), 1, "{diags:#?}");
    let d = out_of_range[0];
    assert_eq!(d.affected_outputs, ["layer:new:top.gbr/xor/bbox_nm"]);
    assert_eq!(d.spans[0].path, "new:top.gbr");
    // 整个 XOR 值可以序列化为 JSON
    serde_json::to_string(&value).expect("xor serializes");
}

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

/// diff::run + 信封；任何 Err（含 internal）都 panic 并给出输入与 align。
fn diff_envelope(old: &str, new: &str, align: (i64, i64)) -> Value {
    let req = DiffRequest {
        old: vec![fixture(old)],
        new: vec![fixture(new)],
        old_overrides: Vec::new(),
        new_overrides: Vec::new(),
        pairs: Vec::new(),
        align: Some((Nm(align.0), Nm(align.1))),
        limit: 1000,
        cursor: None,
    };
    let out = diff::run(&req).unwrap_or_else(|e| {
        panic!(
            "diff {old} {new} --align={},{} failed: {e:?}",
            align.0, align.1
        )
    });
    let text = success_json("diff", out).expect("envelope serializes");
    serde_json::from_str(&text).expect("envelope is JSON")
}

/// data 中所有 blocked_by / blocked_via 引用的 id 都在 diagnostics 中（CP-ID-DANGLING）。
fn assert_ids_resolve(out: &Value, what: &str) {
    let ids: BTreeSet<&str> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["id"].as_str().expect("id"))
        .collect();
    fn walk<'v>(v: &'v Value, refs: &mut Vec<&'v str>) {
        match v {
            Value::Object(map) => {
                for (k, child) in map {
                    if k == "blocked_by" || k == "blocked_via" {
                        refs.extend(
                            child
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str),
                        );
                    }
                    walk(child, refs);
                }
            }
            Value::Array(items) => items.iter().for_each(|c| walk(c, refs)),
            _ => {}
        }
    }
    let mut refs = Vec::new();
    walk(&out["data"], &mut refs);
    for r in refs {
        assert!(ids.contains(r), "{what}: dangling diagnostic id {r}");
    }
}

// ⑮ COR-006 端到端：rev-a 对 rev-b、--align=-(2^53 − 1),0 不再返回 internal
#[test]
fn diff_huge_negative_align_is_not_internal() {
    let out = diff_envelope(
        "handwritten/diff-eco/rev-a",
        "handwritten/diff-eco/rev-b",
        (-JSON_SAFE_INT_MAX, 0),
    );
    assert_ids_resolve(&out, "rev-a rev-b");
    let pairs = out["data"]["layer_pairs"].as_array().expect("layer_pairs");
    for pair in pairs {
        let bbox = &pair["xor"]["bbox_nm"];
        if pair["xor"].is_object() && !bbox.is_null() {
            for k in ["x0", "y0", "x1", "y1"] {
                let v = bbox[k].as_i64().expect("bbox coordinate");
                assert!(v.abs() <= JSON_SAFE_INT_MAX, "{pair}");
            }
        }
    }
    let out_of_range: Vec<&Value> = out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == "json_integer_out_of_range")
        .collect();
    assert!(!out_of_range.is_empty(), "{out}");
    for d in out_of_range {
        let outputs = d["affected_outputs"].as_array().expect("affected_outputs");
        assert_eq!(outputs.len(), 1, "{d}");
        let output = outputs[0].as_str().expect("output");
        let new_path = output
            .strip_prefix("layer:")
            .and_then(|o| o.strip_suffix("/xor/bbox_nm"))
            .unwrap_or_else(|| panic!("unexpected affected output {output}"));
        let pair = pairs
            .iter()
            .find(|p| p["new"] == new_path)
            .unwrap_or_else(|| panic!("no layer pair for {new_path}"));
        assert!(pair["xor"]["bbox_nm"].is_null(), "{pair}");
        let blocked: Vec<&Value> = pair["blocked_by"]
            .as_array()
            .expect("blocked_by")
            .iter()
            .collect();
        assert!(
            blocked.contains(&&d["id"]),
            "{pair} does not cite {}",
            d["id"]
        );
    }
}

// ⑯ COR-006 sweep：dx、dy 各取 {0, ±(2^53 − 1), ±2^52}（25 组）× 三个输入对，diff::run 都返回 Ok，
// 引用的诊断 id 都在信封中
#[test]
fn diff_align_extremes_sweep_never_internal() {
    const VALUES: [i64; 5] = [
        0,
        JSON_SAFE_INT_MAX,
        -JSON_SAFE_INT_MAX,
        4_503_599_627_370_496,
        -4_503_599_627_370_496,
    ];
    let inputs = [
        ("handwritten/diff-eco/rev-a", "handwritten/diff-eco/rev-b"),
        ("handwritten/diff-eco/rev-a", "handwritten/diff-eco/shift"),
        (
            "generated/packages/kicad-style.zip",
            "generated/packages/kicad-style.zip",
        ),
    ];
    for dx in VALUES {
        for dy in VALUES {
            for (old, new) in inputs {
                let out = diff_envelope(old, new, (dx, dy));
                assert_eq!(out["ok"], true, "{old} {new} {dx},{dy}");
                assert_ids_resolve(&out, &format!("{old} {new} --align={dx},{dy}"));
            }
        }
    }
}
