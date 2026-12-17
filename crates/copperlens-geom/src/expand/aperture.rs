//! 标准光圈（C / R / O / P 及其孔）、draw 笔形与 LM / LR / LS 变换。
//!
//! 光圈变换（GS §4.9）：先镜像（LM）、再旋转（LR，逆时针）、再均匀缩放（LS），都以光圈原点
//! （flash 点）为中心；region 不应用。记 Gerber 形式 T = s·R(θ)·M，单轴镜像满足
//! R(θ)·M = M·R(−θ)，所以 T 也可写成先旋转再镜像的 s·M·R(σθ)，σ = det M = ±1。
//! 宏原语自身的旋转 α 在 T 之前：T·R(α) = s·M·R(σθ + α)，σθ + α 合并为一个有理角度后
//! 只取一次三角值；90° 的整数倍直接交换 / 取反坐标，不进入三角函数（D6）。

use std::sync::Arc;

use copperlens_model::aperture::{ApertureDef, ApertureHole};
use copperlens_model::decimal::{Decimal, LengthUnit};
use copperlens_model::graphics::{ApertureTransform, Mirror};
use copperlens_model::nm::{Nm, Point};

use super::item::{Exposure, Shape};
use super::rational::{RatError, RatPoint, Rational};
use crate::trig::cos_sin_deg;

/// 几何计算失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GeomFail {
    /// 有理运算溢出，或坐标超出 i64 nm。
    Overflow,
    /// 除以零（只来自宏表达式）。
    DivZero,
    /// cos_sin_deg 溢出（角度的分母过大）。
    Trig,
}

impl From<RatError> for GeomFail {
    fn from(e: RatError) -> GeomFail {
        match e {
            RatError::DivZero => GeomFail::DivZero,
            RatError::Overflow => GeomFail::Overflow,
        }
    }
}

/// 一次旋转：90° 的整数倍（0..4 个四分之一圈）或 Q62 的 (cos, sin)。
#[derive(Debug, Clone, Copy)]
enum Rot {
    Quarter(i128),
    Q62 { c: i128, s: i128 },
}

fn rotation(angle_deg: Rational) -> Result<Rot, GeomFail> {
    match angle_deg.integer() {
        Some(deg) if deg % 90 == 0 => Ok(Rot::Quarter((deg / 90).rem_euclid(4))),
        _ => cos_sin_deg(angle_deg.num(), angle_deg.den())
            .map(|(c, s)| Rot::Q62 { c, s })
            .ok_or(GeomFail::Trig),
    }
}

fn rotate(rot: Rot, v: RatPoint) -> Result<RatPoint, GeomFail> {
    Ok(match rot {
        Rot::Quarter(0) => v,
        Rot::Quarter(1) => RatPoint {
            x: v.y.checked_neg()?,
            y: v.x,
        },
        Rot::Quarter(2) => RatPoint {
            x: v.x.checked_neg()?,
            y: v.y.checked_neg()?,
        },
        Rot::Quarter(_) => RatPoint {
            x: v.y,
            y: v.x.checked_neg()?,
        },
        Rot::Q62 { c, s } => RatPoint {
            x: v.x.mul_q62(c)?.checked_sub(v.y.mul_q62(s)?)?,
            y: v.x.mul_q62(s)?.checked_add(v.y.mul_q62(c)?)?,
        },
    })
}

/// 光圈变换的线性部分，按先旋转、再镜像、再缩放存放：s·M·R(σθ)。
#[derive(Debug, Clone)]
pub(super) struct Lin {
    mirror_x: bool,
    mirror_y: bool,
    /// σθ（度）。
    angle: Rational,
    scale: Rational,
    /// R(σθ)，预先算好。
    rot0: Rot,
}

impl Lin {
    pub(super) fn identity() -> Lin {
        Lin {
            mirror_x: false,
            mirror_y: false,
            angle: Rational::ZERO,
            scale: Rational::from_int(1),
            rot0: Rot::Quarter(0),
        }
    }

    pub(super) fn from_transform(tr: &ApertureTransform) -> Result<Lin, GeomFail> {
        let (mirror_x, mirror_y) = mirror_flags(tr.mirror);
        let theta = Rational::from_decimal(tr.rotation_deg)?;
        let angle = if mirror_x != mirror_y {
            theta.checked_neg()?
        } else {
            theta
        };
        Ok(Lin {
            mirror_x,
            mirror_y,
            angle,
            scale: Rational::from_decimal(tr.scale)?,
            rot0: rotation(angle)?,
        })
    }

    /// 单轴镜像（行列式为负）：圆弧方向反转。
    pub(super) fn reflects(&self) -> bool {
        self.mirror_x != self.mirror_y
    }

    /// 均匀缩放系数（规范化的变换中 ≥ 0）。
    pub(super) fn scale(&self) -> Rational {
        self.scale
    }
}

/// 先把 v 绕原点旋转 alpha 度（宏原语或 P 光圈顶点的旋转），再施加光圈变换：
/// s·R(θ)·M·R(α)·v = s·M·R(σθ + α)·v，结果仍是精确有理点。
pub(super) fn apply_transform(
    lin: &Lin,
    alpha: Rational,
    v: RatPoint,
) -> Result<RatPoint, GeomFail> {
    let rot = if alpha.is_zero() {
        lin.rot0
    } else {
        rotation(lin.angle.checked_add(alpha)?)?
    };
    let r = rotate(rot, v)?;
    let x = if lin.mirror_x {
        r.x.checked_neg()?
    } else {
        r.x
    };
    let y = if lin.mirror_y {
        r.y.checked_neg()?
    } else {
        r.y
    };
    Ok(RatPoint {
        x: x.checked_mul(lin.scale)?,
        y: y.checked_mul(lin.scale)?,
    })
}

fn mirror_flags(m: Mirror) -> (bool, bool) {
    match m {
        Mirror::None => (false, false),
        Mirror::X => (true, false),
        Mirror::Y => (false, true),
        Mirror::XY => (true, true),
    }
}

/// 外层变换之后再施加内层变换（块 flash 内的对象）的复合变换，已规范化：
/// (s1·R(θ1)·M1)·(s2·R(θ2)·M2) = s1·s2·R(θ1 + σ1·θ2)·(M1·M2)。Decimal 运算溢出时返回 None。
pub(super) fn compose_transform(
    outer: &ApertureTransform,
    inner: &ApertureTransform,
) -> Option<ApertureTransform> {
    let (ox, oy) = mirror_flags(outer.mirror);
    let (ix, iy) = mirror_flags(inner.mirror);
    let inner_rotation = if ox != oy {
        neg(inner.rotation_deg)?
    } else {
        inner.rotation_deg
    };
    let scale = Decimal {
        mantissa: outer.scale.mantissa.checked_mul(inner.scale.mantissa)?,
        scale: outer.scale.scale.checked_add(inner.scale.scale)?,
    };
    canonical(
        ox != ix,
        oy != iy,
        outer.rotation_deg.checked_add(inner_rotation)?,
        scale,
    )
}

/// 规范形式：负缩放与 Y / XY 镜像折算为旋转 180°（−I = R(180°)，M_Y = R(180°)·M_X），
/// mirror ∈ {None, X}，旋转角取模到 [0, 360)，Decimal 去掉尾随零。缩放为正时，
/// 几何相同的变换规范化后相等（GroupKey 依赖这一点共享 parts）。
fn canonical(
    mirror_x: bool,
    mirror_y: bool,
    rotation: Decimal,
    scale: Decimal,
) -> Option<ApertureTransform> {
    let (mut mirror_x, mut rotation, mut scale) = (mirror_x, rotation, scale);
    if scale.mantissa < 0 {
        scale = neg(scale)?;
        rotation = add_degrees(rotation, 180)?;
    }
    if mirror_y {
        mirror_x = !mirror_x;
        rotation = add_degrees(rotation, 180)?;
    }
    let turn = 10i128.checked_pow(rotation.scale)?.checked_mul(360)?;
    Some(ApertureTransform {
        mirror: if mirror_x { Mirror::X } else { Mirror::None },
        rotation_deg: trim(Decimal {
            mantissa: rotation.mantissa.rem_euclid(turn),
            scale: rotation.scale,
        }),
        scale: trim(scale),
    })
}

fn neg(d: Decimal) -> Option<Decimal> {
    Some(Decimal {
        mantissa: d.mantissa.checked_neg()?,
        scale: d.scale,
    })
}

fn add_degrees(d: Decimal, degrees: i128) -> Option<Decimal> {
    d.checked_add(Decimal {
        mantissa: degrees,
        scale: 0,
    })
}

/// 去掉尾随零（0 规范为 0，scale 0）。
fn trim(mut d: Decimal) -> Decimal {
    if d.mantissa == 0 {
        d.scale = 0;
    }
    while d.scale > 0 && d.mantissa % 10 == 0 {
        d.mantissa /= 10;
        d.scale -= 1;
    }
    d
}

/// flash 的局部几何（相对 flash 点）。
#[derive(Debug, Clone)]
pub(super) enum Local {
    /// 尺寸为零：不产生图元。
    Empty,
    /// 单个形状，flash 时整体平移到 flash 点。
    Shape(Shape),
    /// 按部件顺序合成的 Group；同一 GroupKey 的 flash 共享 parts。
    Group(Arc<[(Exposure, Shape)]>),
}

/// 标准光圈 flash 的局部几何，rect_hole 表示用了已弃用的矩形孔。
pub(super) struct StandardFlash {
    pub(super) local: Local,
    pub(super) rect_hole: bool,
}

/// 文件单位下的长度 d 经缩放后换算为 nm（只舍入一次）。
fn scaled(d: Rational, lin: &Lin, unit: LengthUnit) -> Result<Nm, GeomFail> {
    Ok(d.checked_mul(lin.scale)?.to_nm(unit)?)
}

fn rat(d: Decimal) -> Result<Rational, GeomFail> {
    Ok(Rational::from_decimal(d)?)
}

fn half(v: Rational) -> Result<Rational, GeomFail> {
    Ok(v.checked_div(Rational::from_int(2))?)
}

/// 以原点为中心、w × h 的矩形的 4 个角（逆时针），经 map 变换后各坐标舍入一次。
fn centered_rect(
    w: Rational,
    h: Rational,
    map: impl Fn(RatPoint) -> Result<RatPoint, GeomFail>,
    unit: LengthUnit,
) -> Result<[Point; 4], GeomFail> {
    let (x1, y1) = (half(w)?, half(h)?);
    let (x0, y0) = (x1.checked_neg()?, y1.checked_neg()?);
    let corner = |x, y| -> Result<Point, GeomFail> { Ok(map(RatPoint { x, y })?.to_point(unit)?) };
    Ok([
        corner(x0, y0)?,
        corner(x1, y0)?,
        corner(x1, y1)?,
        corner(x0, y1)?,
    ])
}

/// 标准光圈 C / R / O / P 在变换 lin 下的局部几何。
///
/// 尺寸 ≤ 0（或缩放为 0、P 少于 3 个顶点）时为 Local::Empty。圆孔 → Group{On 外形, Off 孔}，
/// 不清除下层；矩形孔（已弃用）不随光圈旋转与镜像，只缩放。Macro 与 Block 不是标准光圈，
/// 由调用方分别交给 macro_eval 与块展开，不会传进来，这里按 Empty 处理。
pub(super) fn standard_flash(
    def: &ApertureDef,
    lin: &Lin,
    unit: LengthUnit,
) -> Result<StandardFlash, GeomFail> {
    let positive = |d: &Decimal| d.mantissa > 0;
    let scale_ok = !lin.scale.is_zero();
    let empty = StandardFlash {
        local: Local::Empty,
        rect_hole: false,
    };
    let (outer, hole) = match def {
        ApertureDef::Circle { diameter, hole } if positive(diameter) && scale_ok => (
            Shape::Circle {
                center: Point::default(),
                diameter: scaled(rat(*diameter)?, lin, unit)?,
            },
            hole,
        ),
        ApertureDef::Rect { x, y, hole } if positive(x) && positive(y) && scale_ok => {
            let corners = centered_rect(
                rat(*x)?,
                rat(*y)?,
                |c| apply_transform(lin, Rational::ZERO, c),
                unit,
            )?;
            (ccw_polygon(corners.to_vec())?, hole)
        }
        ApertureDef::Obround { x, y, hole } if positive(x) && positive(y) && scale_ok => {
            (oblong(rat(*x)?, rat(*y)?, lin, unit)?, hole)
        }
        ApertureDef::Polygon {
            outer_diameter,
            vertices,
            rotation_deg,
            hole,
        } if positive(outer_diameter) && *vertices >= 3 && scale_ok => {
            let r = half(rat(*outer_diameter)?)?;
            let rotation = rat(*rotation_deg)?;
            let step = Rational::new(360, i128::from(*vertices))?;
            let mut points = Vec::new();
            for i in 0..*vertices {
                let angle =
                    rotation.checked_add(step.checked_mul(Rational::from_int(i.into()))?)?;
                let v = RatPoint {
                    x: r,
                    y: Rational::ZERO,
                };
                points.push(apply_transform(lin, angle, v)?.to_point(unit)?);
            }
            (ccw_polygon(points)?, hole)
        }
        _ => return Ok(empty),
    };
    with_hole(outer, hole, lin, unit)
}

/// 长圆：w ≠ h 时为沿长边的 Stroke（宽度 = 短边），w = h 时为圆。
fn oblong(w: Rational, h: Rational, lin: &Lin, unit: LengthUnit) -> Result<Shape, GeomFail> {
    let diff = w.checked_sub(h)?;
    if diff.is_zero() {
        return Ok(Shape::Circle {
            center: Point::default(),
            diameter: scaled(w, lin, unit)?,
        });
    }
    let (end, width) = if diff.is_negative() {
        (
            RatPoint {
                x: Rational::ZERO,
                y: half(diff.checked_neg()?)?,
            },
            w,
        )
    } else {
        (
            RatPoint {
                x: half(diff)?,
                y: Rational::ZERO,
            },
            h,
        )
    };
    let start = RatPoint::ORIGIN.checked_sub(end)?;
    Ok(Shape::Stroke {
        from: apply_transform(lin, Rational::ZERO, start)?.to_point(unit)?,
        to: apply_transform(lin, Rational::ZERO, end)?.to_point(unit)?,
        width: scaled(width, lin, unit)?,
    })
}

fn with_hole(
    outer: Shape,
    hole: &Option<ApertureHole>,
    lin: &Lin,
    unit: LengthUnit,
) -> Result<StandardFlash, GeomFail> {
    let (cut, rect_hole) = match hole {
        None => (None, false),
        Some(ApertureHole::Round { diameter }) => {
            let cut = (diameter.mantissa > 0).then_some(Shape::Circle {
                center: Point::default(),
                diameter: scaled(rat(*diameter)?, lin, unit)?,
            });
            (cut, false)
        }
        Some(ApertureHole::Rect { x, y }) => {
            let cut = if x.mantissa > 0 && y.mantissa > 0 {
                // 矩形孔不随光圈旋转（GS §8.2），只缩放；居中矩形的镜像不改变形状
                let scale = lin.scale;
                let corners = centered_rect(
                    rat(*x)?,
                    rat(*y)?,
                    |c| {
                        Ok(RatPoint {
                            x: c.x.checked_mul(scale)?,
                            y: c.y.checked_mul(scale)?,
                        })
                    },
                    unit,
                )?;
                Some(ccw_polygon(corners.to_vec())?)
            } else {
                None
            };
            (cut, true)
        }
    };
    let local = match cut {
        None => Local::Shape(outer),
        Some(cut) => Local::Group(Arc::from([(Exposure::On, outer), (Exposure::Off, cut)])),
    };
    Ok(StandardFlash { local, rect_hole })
}

/// draw 的笔形。
#[derive(Debug, Clone)]
pub(super) enum Pen {
    /// 实心圆：Stroke / ArcStroke 的宽度（可为 0）。
    Round(Nm),
    /// 实心矩形：变换后相对笔尖的 4 个角，只能画直线。
    Rect([Point; 4]),
    /// 不能描绘的光圈（带孔、O / P / macro / block）。
    Unsupported,
}

/// 光圈在变换 lin 下用于 draw 的笔形（GS §4.7：只有实心圆可以 draw；实心矩形画直线已弃用但仍支持）。
pub(super) fn draw_shape(def: &ApertureDef, lin: &Lin, unit: LengthUnit) -> Result<Pen, GeomFail> {
    match def {
        ApertureDef::Circle {
            diameter,
            hole: None,
        } if diameter.mantissa >= 0 => Ok(Pen::Round(scaled(rat(*diameter)?, lin, unit)?)),
        ApertureDef::Rect { x, y, hole: None } if x.mantissa >= 0 && y.mantissa >= 0 => {
            let corners = centered_rect(
                rat(*x)?,
                rat(*y)?,
                |c| apply_transform(lin, Rational::ZERO, c),
                unit,
            )?;
            Ok(Pen::Rect(corners))
        }
        _ => Ok(Pen::Unsupported),
    }
}

fn add(p: Point, d: Point) -> Result<Point, GeomFail> {
    Ok(Point {
        x: p.x.checked_add(d.x).ok_or(GeomFail::Overflow)?,
        y: p.y.checked_add(d.y).ok_or(GeomFail::Overflow)?,
    })
}

/// 矩形笔沿直线 from → to 扫过的区域 = 两端矩形角点的凸包（Minkowski 和），逆时针。
pub(super) fn rect_sweep(corners: &[Point; 4], from: Point, to: Point) -> Result<Shape, GeomFail> {
    let mut points = Vec::with_capacity(8);
    for c in corners {
        points.push(add(from, *c)?);
        points.push(add(to, *c)?);
    }
    Ok(Shape::Polygon {
        vertices: convex_hull(points)?,
    })
}

/// (a − o) × (b − o)，i128 checked。
fn cross(o: Point, a: Point, b: Point) -> Result<i128, GeomFail> {
    let d = |p: Point, q: Point| {
        (
            i128::from(p.x.0) - i128::from(q.x.0),
            i128::from(p.y.0) - i128::from(q.y.0),
        )
    };
    let (ax, ay) = d(a, o);
    let (bx, by) = d(b, o);
    ax.checked_mul(by)
        .zip(ay.checked_mul(bx))
        .and_then(|(l, r)| l.checked_sub(r))
        .ok_or(GeomFail::Overflow)
}

/// Andrew 单调链凸包：逆时针，去掉共线点。
fn convex_hull(mut points: Vec<Point>) -> Result<Vec<Point>, GeomFail> {
    points.sort();
    points.dedup();
    if points.len() < 3 {
        return Ok(points);
    }
    let mut hull = Vec::with_capacity(points.len() + 1);
    // 下链：从最左点到最右点
    for &p in &points {
        push_turning(&mut hull, 0, p)?;
    }
    // 上链：从最右点倒回最左点，不弹出下链
    let floor = hull.len() - 1;
    for &p in points.iter().rev().skip(1) {
        push_turning(&mut hull, floor, p)?;
    }
    // 最后一个点是最左点，与下链起点重复
    hull.pop();
    Ok(hull)
}

/// 压入 p 之前弹出与 p 不构成严格左转的点（只弹 floor 之后的点）。
fn push_turning(hull: &mut Vec<Point>, floor: usize, p: Point) -> Result<(), GeomFail> {
    while hull.len() >= floor + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p)? <= 0 {
        hull.pop();
    }
    hull.push(p);
    Ok(())
}

/// 由顶点构造 Polygon，按有向面积统一为逆时针（镜像会使顶点顺序反转）。
pub(super) fn ccw_polygon(mut vertices: Vec<Point>) -> Result<Shape, GeomFail> {
    let mut area2: i128 = 0;
    for (i, p) in vertices.iter().enumerate() {
        let q = vertices[(i + 1) % vertices.len()];
        let term = i128::from(p.x.0)
            .checked_mul(i128::from(q.y.0))
            .zip(i128::from(q.x.0).checked_mul(i128::from(p.y.0)))
            .and_then(|(l, r)| l.checked_sub(r))
            .ok_or(GeomFail::Overflow)?;
        area2 = area2.checked_add(term).ok_or(GeomFail::Overflow)?;
    }
    if area2 < 0 {
        vertices.reverse();
    }
    Ok(Shape::Polygon { vertices })
}
