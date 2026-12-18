//! 确定性整数三角运算（F-TRIG）。所有者：TASK-012
//!
//! 选型（F-TRIG）：Q62 定点整数 CORDIC，全部用 i128 整数运算；π、atan 表与 CORDIC 增益由
//! const fn 在编译期用整数级数生成。不用浮点（D6、PITFALLS N3：浮点三角函数的结果随平台与
//! 数学库而变），所以三平台逐位相同。
//!
//! - 角度来源是任意十进制有理数：宏原语旋转、%LR、P 光圈的顶点角（rotation + i·360/n），
//!   所以必须支持任意有理角度；
//! - S-A 的 TRIG_RECOMMENDATION=q62_table 只作参考、不采用：S-A 没有实测 CORDIC；字面量表只
//!   覆盖 k·360°/1024 这类固定网格角，覆盖不了任意十进制角度；该表可作 1/1024 网格方向的测试基准；
//! - 布尔引擎依赖树中现成的整数旋转只有 Q30 系数、带向内收缩保护，而且 geom 中只有 boolean.rs
//!   可以接触布尔引擎，所以不复用。
//!
//! 精度：与 60 位十进制参考值对照，随机角度的最大误差约 10 个 Q62 单位；tests/trig_props.rs
//! 约束 |cos² + sin² − 2^124| ≤ 2^72，定点值误差 ≤ 2^8。

// F-TRIG: cordic-q62

/// 定点小数位数：Q62 整数 v 表示 v / 2^62。
pub const TRIG_FRAC_BITS: u32 = 62;

/// Q62 中的 1。
const ONE_Q62: i128 = 1 << TRIG_FRAC_BITS;

/// √½ = cos 45° = sin 45°（Q62，向下取整）：isqrt(2^123)。
const SQRT_HALF_Q62: i128 = (1u128 << 123).isqrt() as i128;

/// 级数求和用的中间精度 Q120。
const SERIES_BITS: u32 = 120;

/// π（Q62，四舍五入）。
pub const PI_Q62: i128 = q120_to_q62(machin_pi_q120());

/// ATAN_Q62[i] = atan(2^-i)（Q62 弧度，四舍五入），i = 0..64。
pub const ATAN_Q62: [i128; 64] = atan_table_q62();

/// CORDIC 增益 K = ∏ 1/√(1 + 2^-2i)（Q62）。
pub const CORDIC_GAIN_Q62: i128 = cordic_gain_q62();

/// 非负 Q120 值舍入到 Q62（四舍五入）。
const fn q120_to_q62(v: i128) -> i128 {
    let shift = SERIES_BITS - TRIG_FRAC_BITS;
    (v + (1 << (shift - 1))) >> shift
}

/// atan(1/x)（Q120），x ≥ 2：交错 Taylor 级数 Σ (−1)^k / ((2k+1)·x^(2k+1))，
/// 每项截断误差不超过 1 个 Q120 单位，远小于 Q62 的分辨率。
const fn atan_series_q120(x: i128) -> i128 {
    let x2 = x * x;
    // power = 2^120 / x^(2k+1)
    let mut power = (1i128 << SERIES_BITS) / x;
    let mut sum = 0i128;
    let mut k = 0i128;
    while power != 0 {
        let term = power / (2 * k + 1);
        if k % 2 == 0 {
            sum += term;
        } else {
            sum -= term;
        }
        power /= x2;
        k += 1;
    }
    sum
}

/// π（Q120）：Machin 公式 π = 16·atan(1/5) − 4·atan(1/239)。
const fn machin_pi_q120() -> i128 {
    16 * atan_series_q120(5) - 4 * atan_series_q120(239)
}

/// atan(2^-i) 表（Q62）。i = 0 时级数收敛太慢，直接取 π/4。
const fn atan_table_q62() -> [i128; 64] {
    let mut table = [0i128; 64];
    table[0] = q120_to_q62(machin_pi_q120() >> 2);
    let mut i = 1;
    while i < 64 {
        table[i] = q120_to_q62(atan_series_q120(1i128 << i));
        i += 1;
    }
    table
}

/// K = √(∏ 1/(1 + 2^-2i))：逐项 k2 = k2·2^62 / (2^62 + 2^(62−2i))（四舍五入），i = 0..32；
/// i ≥ 32 的因子与 1 之差小于 Q62 的分辨率。最后 K = isqrt(k2 · 2^62)。
const fn cordic_gain_q62() -> i128 {
    let mut k2 = ONE_Q62;
    let mut i = 0;
    while i < 32 {
        let den = ONE_Q62 + (ONE_Q62 >> (2 * i));
        k2 = (k2 * ONE_Q62 + den / 2) / den;
        i += 1;
    }
    ((k2 as u128) << TRIG_FRAC_BITS).isqrt() as i128
}

/// v · K / 2^62（四舍五入到最近，居中时向上）。
const fn apply_gain(v: i128) -> i128 {
    (v * CORDIC_GAIN_Q62 + (1 << (TRIG_FRAC_BITS - 1))) >> TRIG_FRAC_BITS
}

/// θ ∈ [0, π/4]（Q62 弧度）的 (cos θ, sin θ)（Q62）：x = 2^62、y = 0、z = θ，
/// 迭代 64 次（d = sign(z)），最后乘 CORDIC 增益。
pub(crate) const fn cordic_q62(theta: i128) -> (i128, i128) {
    let mut x = ONE_Q62;
    let mut y = 0i128;
    let mut z = theta;
    let mut i = 0;
    while i < 64 {
        let dx = y >> i;
        let dy = x >> i;
        if z >= 0 {
            x -= dx;
            y += dy;
            z -= ATAN_Q62[i];
        } else {
            x += dx;
            y -= dy;
            z += ATAN_Q62[i];
        }
        i += 1;
    }
    (apply_gain(x), apply_gain(y))
}

/// 角度 num/den 度的 (cos, sin)（Q62）。
///
/// 先在精确有理数上对 360° 取模；0°、90°、180°、270° 返回精确的 (±2^62, 0) / (0, ±2^62)；
/// 45° 的奇数倍返回 (±√½, ±√½)（isqrt，误差不到 1 个 Q62 单位）；其余角度按八分圆对称化到
/// (0°, 45°)，换算成 Q62 弧度后做 CORDIC。结果逐位对称：cos(−a) = cos a、sin(−a) = −sin a，
/// 且 90° − a 与 a 的 cos / sin 恰好互换。
///
/// den ≤ 0 或中间运算溢出（|den| 约超过 2^57）时返回 None。
pub fn cos_sin_deg(num: i128, den: i128) -> Option<(i128, i128)> {
    if den <= 0 {
        return None;
    }
    let full = den.checked_mul(360)?;
    let quarter = den.checked_mul(90)?;
    let r = num.rem_euclid(full);
    let quadrant = r / quarter;
    let rq = r % quarter;
    let (c, s) = if rq == 0 {
        (ONE_Q62, 0)
    } else if rq == quarter - rq {
        (SQRT_HALF_Q62, SQRT_HALF_Q62)
    } else {
        // rq > 45° 时改算 90° − rq，再交换 cos 与 sin
        let swap = rq > quarter - rq;
        let a = if swap { quarter - rq } else { rq };
        let theta = a.checked_mul(PI_Q62)? / den.checked_mul(180)?;
        let (c, s) = cordic_q62(theta);
        if swap {
            (s, c)
        } else {
            (c, s)
        }
    };
    Some(match quadrant {
        0 => (c, s),
        1 => (-s, c),
        2 => (-c, -s),
        _ => (s, -c),
    })
}
