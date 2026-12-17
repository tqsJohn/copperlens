//! 精确有理数（D6）：macro 求值与光圈 / 块变换的中间结果全程精确，换算为 nm 时只舍入一次。

use copperlens_model::decimal::{nm_per_unit, Decimal, LengthUnit};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::div_round_half_even;

/// 有理数 num / den：den > 0 且已约到最简，全部运算 checked。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rational {
    num: i128,
    den: i128,
}

/// 有理运算错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatError {
    /// 除数为零。
    DivZero,
    /// i128 中间结果溢出。
    Overflow,
}

/// 最大公约数，gcd(0, 0) = 0。
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// gcd(|a|, |b|)，转回 i128。
fn gcd_i128(a: i128, b: i128) -> Result<i128, RatError> {
    i128::try_from(gcd(a.unsigned_abs(), b.unsigned_abs())).map_err(|_| RatError::Overflow)
}

fn mul(a: i128, b: i128) -> Result<i128, RatError> {
    a.checked_mul(b).ok_or(RatError::Overflow)
}

impl Rational {
    pub const ZERO: Rational = Rational { num: 0, den: 1 };

    /// num / den，约到最简并使分母为正；den = 0 返回 DivZero。
    pub fn new(num: i128, den: i128) -> Result<Rational, RatError> {
        if den == 0 {
            return Err(RatError::DivZero);
        }
        let g = gcd_i128(num, den)?;
        let (num, den) = (num / g, den / g);
        if den < 0 {
            Ok(Rational {
                num: num.checked_neg().ok_or(RatError::Overflow)?,
                den: den.checked_neg().ok_or(RatError::Overflow)?,
            })
        } else {
            Ok(Rational { num, den })
        }
    }

    pub const fn from_int(v: i128) -> Rational {
        Rational { num: v, den: 1 }
    }

    /// mantissa / 10^scale。
    pub fn from_decimal(d: Decimal) -> Result<Rational, RatError> {
        let den = 10i128.checked_pow(d.scale).ok_or(RatError::Overflow)?;
        Rational::new(d.mantissa, den)
    }

    pub fn num(self) -> i128 {
        self.num
    }

    pub fn den(self) -> i128 {
        self.den
    }

    pub fn is_zero(self) -> bool {
        self.num == 0
    }

    pub fn is_negative(self) -> bool {
        self.num < 0
    }

    /// 整数值；不是整数时返回 None。
    pub fn integer(self) -> Option<i128> {
        (self.den == 1).then_some(self.num)
    }

    pub fn checked_neg(self) -> Result<Rational, RatError> {
        Ok(Rational {
            num: self.num.checked_neg().ok_or(RatError::Overflow)?,
            den: self.den,
        })
    }

    pub fn checked_add(self, o: Rational) -> Result<Rational, RatError> {
        let g = gcd_i128(self.den, o.den)?;
        let (a, b) = (self.den / g, o.den / g);
        let num = mul(self.num, b)?
            .checked_add(mul(o.num, a)?)
            .ok_or(RatError::Overflow)?;
        Rational::new(num, mul(a, o.den)?)
    }

    pub fn checked_sub(self, o: Rational) -> Result<Rational, RatError> {
        self.checked_add(o.checked_neg()?)
    }

    pub fn checked_mul(self, o: Rational) -> Result<Rational, RatError> {
        // 先交叉约分，减小中间值
        let g1 = gcd_i128(self.num, o.den)?;
        let g2 = gcd_i128(o.num, self.den)?;
        let num = mul(self.num / g1, o.num / g2)?;
        let den = mul(self.den / g2, o.den / g1)?;
        Rational::new(num, den)
    }

    pub fn checked_div(self, o: Rational) -> Result<Rational, RatError> {
        self.checked_mul(Rational::new(o.den, o.num)?)
    }

    /// self · t / 2^62（t 为 Q62 三角值），结果仍是精确有理数。
    pub fn mul_q62(self, t: i128) -> Result<Rational, RatError> {
        self.checked_mul(Rational::new(t, 1 << 62)?)
    }

    /// 换算为 nm：div_round_half_even(num × nm_per_unit(unit), den)，全程只舍入这一次。
    pub fn to_nm(self, unit: LengthUnit) -> Result<Nm, RatError> {
        let num = mul(self.num, nm_per_unit(unit))?;
        let nm = div_round_half_even(num, self.den).ok_or(RatError::Overflow)?;
        i64::try_from(nm).map(Nm).map_err(|_| RatError::Overflow)
    }

    /// nm 整数 v 换算为文件单位：v / nm_per_unit(unit)（精确）。
    pub fn from_nm(v: Nm, unit: LengthUnit) -> Result<Rational, RatError> {
        Rational::new(i128::from(v.0), nm_per_unit(unit))
    }
}

/// 文件单位下的精确有理点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatPoint {
    pub x: Rational,
    pub y: Rational,
}

impl RatPoint {
    pub const ORIGIN: RatPoint = RatPoint {
        x: Rational::ZERO,
        y: Rational::ZERO,
    };

    pub fn from_nm(p: Point, unit: LengthUnit) -> Result<RatPoint, RatError> {
        Ok(RatPoint {
            x: Rational::from_nm(p.x, unit)?,
            y: Rational::from_nm(p.y, unit)?,
        })
    }

    pub fn checked_add(self, o: RatPoint) -> Result<RatPoint, RatError> {
        Ok(RatPoint {
            x: self.x.checked_add(o.x)?,
            y: self.y.checked_add(o.y)?,
        })
    }

    pub fn checked_sub(self, o: RatPoint) -> Result<RatPoint, RatError> {
        Ok(RatPoint {
            x: self.x.checked_sub(o.x)?,
            y: self.y.checked_sub(o.y)?,
        })
    }

    /// 与 self 同方向的整数向量：两个分量乘以同一个正数 lcm(x.den, y.den)。
    pub fn direction(self) -> Result<(i128, i128), RatError> {
        let g = gcd_i128(self.x.den, self.y.den)?;
        let (fx, fy) = (self.y.den / g, self.x.den / g);
        Ok((mul(self.x.num, fx)?, mul(self.y.num, fy)?))
    }

    /// 每个坐标各舍入一次。
    pub fn to_point(self, unit: LengthUnit) -> Result<Point, RatError> {
        Ok(Point {
            x: self.x.to_nm(unit)?,
            y: self.y.to_nm(unit)?,
        })
    }

    /// 恰好是整数 nm 时返回该点，否则（或超出 i64）返回 None。
    pub fn exact_nm(self, unit: LengthUnit) -> Option<Point> {
        let exact = |v: Rational| {
            let nm = v.checked_mul(Rational::from_int(nm_per_unit(unit))).ok()?;
            i64::try_from(nm.integer()?).ok().map(Nm)
        };
        Some(Point {
            x: exact(self.x)?,
            y: exact(self.y)?,
        })
    }
}
