//! F-TRIG 整数 CORDIC 的常量对照与属性测试。

use copperlens_geom::trig::{cos_sin_deg, ATAN_Q62, CORDIC_GAIN_Q62, PI_Q62, TRIG_FRAC_BITS};

const ONE: i128 = 1 << 62;

/// 定点值允许的误差（Q62 单位）。
const FIXED_POINT_TOL: i128 = 1 << 8;

fn assert_near(actual: i128, expected: i128, tol: i128, what: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{what}: {actual} vs {expected} (tol {tol})"
    );
}

#[test]
fn trig_constants_match_offline_literals() {
    // 字面量由 50 位十进制离线计算后四舍五入
    assert_eq!(TRIG_FRAC_BITS, 62);
    assert_near(PI_Q62, 14_488_038_916_154_245_685, 4, "PI_Q62");
    assert_near(
        CORDIC_GAIN_Q62,
        2_800_459_870_029_452_954,
        64,
        "CORDIC_GAIN_Q62",
    );
    assert_near(ATAN_Q62[1], 2_138_197_195_906_305_897, 4, "ATAN_Q62[1]");
    // atan(1) = π/4
    assert_near(ATAN_Q62[0], 3_622_009_729_038_561_421, 4, "ATAN_Q62[0]");
    // atan(2^-i) 单调递减，i 很大时 ≈ 2^(62−i)
    assert!(ATAN_Q62.windows(2).all(|w| w[0] >= w[1]));
    assert_near(ATAN_Q62[40], 1 << 22, 1, "ATAN_Q62[40]");
}

#[test]
fn cos_sin_exact_quadrants() {
    let cases: [(i128, (i128, i128)); 7] = [
        (0, (ONE, 0)),
        (90, (0, ONE)),
        (180, (-ONE, 0)),
        (270, (0, -ONE)),
        (-90, (0, -ONE)),
        (450, (0, ONE)),
        (720, (ONE, 0)),
    ];
    for (deg, expected) in cases {
        assert_eq!(cos_sin_deg(deg, 1), Some(expected), "{deg}°");
    }
    // 分母不为 1 的精确象限角：180/2 = 90°
    assert_eq!(cos_sin_deg(180, 2), Some((0, ONE)));
    // 非法分母
    assert_eq!(cos_sin_deg(30, 0), None);
    assert_eq!(cos_sin_deg(30, -1), None);
}

#[test]
fn cos_sin_fixed_points() {
    let half = 2_305_843_009_213_693_952; // 0.5 · 2^62
    let cos30 = 3_993_837_246_235_628_775;
    let cos45 = 3_260_954_456_333_195_553;
    let cos22_5 = 4_260_642_322_793_532_497;
    let sin22_5 = 1_764_815_834_521_887_442;

    let (c60, s60) = cos_sin_deg(60, 1).unwrap();
    assert_near(c60, half, FIXED_POINT_TOL, "cos 60°");
    assert_near(s60, cos30, FIXED_POINT_TOL, "sin 60°");
    let (c30, s30) = cos_sin_deg(30, 1).unwrap();
    assert_near(s30, half, FIXED_POINT_TOL, "sin 30°");
    assert_near(c30, cos30, FIXED_POINT_TOL, "cos 30°");
    let (c45, s45) = cos_sin_deg(45, 1).unwrap();
    assert_near(c45, cos45, FIXED_POINT_TOL, "cos 45°");
    assert_near(s45, cos45, FIXED_POINT_TOL, "sin 45°");
    assert_eq!(c45, s45, "cos 45° == sin 45°");
    assert_eq!(cos_sin_deg(135, 1), Some((-c45, s45)));
    let (c, s) = cos_sin_deg(45, 2).unwrap();
    assert_near(c, cos22_5, FIXED_POINT_TOL, "cos 22.5°");
    assert_near(s, sin22_5, FIXED_POINT_TOL, "sin 22.5°");

    // 对称性逐位成立
    assert_eq!(cos_sin_deg(-30, 1), Some((c30, -s30)));
    assert_eq!(cos_sin_deg(60, 1), Some((s30, c30)));
    assert_eq!(cos_sin_deg(150, 1), Some((-c30, s30)));
    assert_eq!(cos_sin_deg(30 + 360, 1), Some((c30, s30)));
    // 同一角度的不同分数表示结果相同
    assert_eq!(cos_sin_deg(45, 2), cos_sin_deg(225, 10));
}

/// xorshift64（13, 7, 17）。
struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

#[test]
fn cos_sin_unit_norm_property() {
    let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);
    let bound = 1i128 << 72;
    for _ in 0..100_000 {
        // 角度 = (r % 360_000_000) / 1_000_000 度
        let num = i128::from(rng.next() % 360_000_000);
        let (c, s) = cos_sin_deg(num, 1_000_000).unwrap();
        let err = c * c + s * s - (1i128 << 124);
        assert!(err.abs() <= bound, "{num}/1e6 deg: c² + s² − 2^124 = {err}");
    }
}
