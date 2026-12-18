//! aperture macro 求值（GS §4.5）。
//!
//! 表达式按语句顺序用精确有理数求值（"/" 的结果不取整，未定义变量为 0）；原语全部绕宏原点
//! (0, 0) 旋转，再施加 flash 时的 LM / LR / LS，每个坐标只舍入一次（D6）。结果是 Group 部件：
//! On 并入、Off 挖去前面的部件。

use std::collections::BTreeMap;

use copperlens_model::aperture::{MacroExpr, MacroStatement, MacroTemplate};
use copperlens_model::decimal::{Decimal, LengthUnit};
use copperlens_model::diag::GeomCode;
use copperlens_model::graphics::SrcPos;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::num::div_round_half_even;

use super::aperture::{apply_transform, ccw_polygon, GeomFail, Lin};
use super::budget::{MACRO_PRIMITIVES_MAX, MACRO_ROTATED_POINT_WEIGHT};
use super::item::{Exposure, Shape};
use super::rational::{RatError, RatPoint, Rational};
use super::Issue;

/// 一次宏求值的环境：flash 变换、单位、AD 位置与表达式深度上限。
pub(super) struct MacroEnv<'a> {
    pub(super) lin: &'a Lin,
    pub(super) unit: LengthUnit,
    /// AD 定义的位置：宏诊断的首个 span（第二个 span 是出错的宏语句）。
    pub(super) ad_pos: SrcPos,
    pub(super) max_depth: u32,
}

/// 用 AD 实参 params（$1、$2…）求值宏模板，返回 Group 部件。
///
/// 未定义变量按 0 求值并把 geom_macro_undefined_var 追加到 warnings；溢出、除零、表达式过深、
/// 原语不受支持时返回对应的诊断；原语超过 [`MACRO_PRIMITIVES_MAX`] 条时不求值，返回
/// geom_macro_too_large。
pub(super) fn eval_macro(
    template: &MacroTemplate,
    params: &[Decimal],
    env: &MacroEnv,
    warnings: &mut Vec<Issue>,
) -> Result<Vec<(Exposure, Shape)>, Issue> {
    let n = template
        .statements
        .iter()
        .filter(|s| matches!(s, MacroStatement::Primitive { .. }))
        .count();
    if n > MACRO_PRIMITIVES_MAX {
        return Err(Issue::new(
            GeomCode::MacroTooLarge,
            format!(
                "macro {} has {n} primitives, more than {MACRO_PRIMITIVES_MAX}",
                template.name
            ),
            vec![env.ad_pos, template.pos],
        ));
    }
    let mut eval = Eval {
        env,
        vars: BTreeMap::new(),
        warnings,
        parts: Vec::new(),
    };
    for (n, p) in (1u32..).zip(params) {
        let v = Rational::from_decimal(*p).map_err(|e| eval.rat_issue(e, template.pos))?;
        eval.vars.insert(n, v);
    }
    for statement in &template.statements {
        match statement {
            MacroStatement::Comment { .. } => {}
            MacroStatement::Assign { var, expr, pos } => {
                let v = eval.expr(expr, 1, *pos)?;
                eval.vars.insert(*var, v);
            }
            MacroStatement::Primitive { code, params, pos } => {
                eval.primitive(*code, params, *pos)?
            }
        }
    }
    Ok(eval.parts)
}

/// 一次求值模板 template 的工作量上界（权重单位）：每条语句 1，加上全部表达式（赋值右侧与原语参数）
/// 的节点数，再加上原语经变换放置的点：
///
/// - flash 的 LR（quarter_lr）与原语自身的旋转参数都是 90° 的整数倍时（含无旋转），只计 outline
///   （原语 4）的顶点数（参数个数 / 2），其余原语的点不另计；
/// - 否则每个放置的点计 [`MACRO_ROTATED_POINT_WEIGHT`]：非 90° 旋转走 Q62 有理乘法（原语旋转非
///   90° 时每点还要算一次 CORDIC），实测每点耗时约为 90° 旋转下一个顶点的 8 倍（见该常量）。
///
/// 每个原语放置的点数取上界：圆 1、矢量线 2、矩形 4、outline 参数个数 / 2、正多边形 13（圆心 +
/// 至多 12 个顶点，顶点角度 rot + i·360/n 一律按非 90° 计）、thermal 9（圆心 + 两条缝各 4 个角）。
/// 原语旋转参数只有是 90° 整数倍的数字字面量（或缺省）时才按 90° 计。只依赖模板与 quarter_lr，与
/// 参数无关；显式栈遍历表达式树，不递归（表达式可嵌套到解析器允许的任意深度）。
pub(super) fn eval_cost(template: &MacroTemplate, quarter_lr: bool) -> u64 {
    let mut cost = 0u64;
    let mut stack: Vec<&MacroExpr> = Vec::new();
    for statement in &template.statements {
        cost = cost.saturating_add(1);
        match statement {
            MacroStatement::Comment { .. } => {}
            MacroStatement::Assign { expr, .. } => stack.push(expr),
            MacroStatement::Primitive { code, params, .. } => {
                let points = placed_points(*code, params);
                let w = if quarter_lr && rotation_is_quarter(*code, params) {
                    if *code == 4 {
                        points
                    } else {
                        0
                    }
                } else {
                    points.saturating_mul(MACRO_ROTATED_POINT_WEIGHT)
                };
                cost = cost.saturating_add(w);
                stack.extend(params);
            }
        }
        while let Some(e) = stack.pop() {
            cost = cost.saturating_add(1);
            match e {
                MacroExpr::Num(_) | MacroExpr::Var(_) => {}
                MacroExpr::Neg(a) => stack.push(a),
                MacroExpr::Add(a, b)
                | MacroExpr::Sub(a, b)
                | MacroExpr::Mul(a, b)
                | MacroExpr::Div(a, b) => {
                    stack.push(a);
                    stack.push(b);
                }
            }
        }
    }
    cost
}

/// 原语经变换放置的点数上界（见 [`eval_cost`]）。
fn placed_points(code: u32, params: &[MacroExpr]) -> u64 {
    match code {
        1 => 1,
        2 | 20 => 2,
        21 | 22 => 4,
        4 => u64::try_from(params.len() / 2).unwrap_or(u64::MAX),
        5 => 13,
        7 => 9,
        _ => 0,
    }
}

/// 原语的旋转参数是否为 90° 整数倍的数字字面量（缺省按 0）；正多边形按非 90° 计。
fn rotation_is_quarter(code: u32, params: &[MacroExpr]) -> bool {
    let index = match code {
        1 => 4,
        2 | 20 => 6,
        21 | 22 | 7 => 5,
        4 => params.len().saturating_sub(1),
        _ => return false,
    };
    match params.get(index) {
        None => true,
        Some(MacroExpr::Num(d)) => is_quarter_turn(*d),
        Some(_) => false,
    }
}

/// 角度 d（度）是否为 90° 的整数倍（这时旋转不进入三角函数）。
pub(super) fn is_quarter_turn(d: Decimal) -> bool {
    10i128
        .checked_pow(d.scale)
        .is_some_and(|p| d.mantissa % p == 0 && (d.mantissa / p) % 90 == 0)
}

struct Eval<'a, 'w> {
    env: &'a MacroEnv<'a>,
    vars: BTreeMap<u32, Rational>,
    warnings: &'w mut Vec<Issue>,
    parts: Vec<(Exposure, Shape)>,
}

/// 原语的参数个数：(编号, 允许的个数)。轮廓（4）的个数取决于顶点数，单独检查。
const ARITY: [(u32, &[usize]); 7] = [
    (1, &[4, 5]),
    (2, &[7]),
    (20, &[7]),
    (21, &[6]),
    (22, &[6]),
    (5, &[6]),
    (7, &[6]),
];

impl Eval<'_, '_> {
    fn spans(&self, pos: SrcPos) -> Vec<SrcPos> {
        vec![self.env.ad_pos, pos]
    }

    fn rat_issue(&self, e: RatError, pos: SrcPos) -> Issue {
        self.fail_issue(e.into(), pos)
    }

    fn fail_issue(&self, f: GeomFail, pos: SrcPos) -> Issue {
        match f {
            GeomFail::DivZero => Issue::new(
                GeomCode::MacroDivZero,
                "macro expression divides by zero",
                self.spans(pos),
            ),
            GeomFail::Overflow => Issue::new(
                GeomCode::MacroOverflow,
                "macro arithmetic overflows i128 or the i64 nm range",
                self.spans(pos),
            ),
            GeomFail::Trig => Issue::new(
                GeomCode::TrigOverflow,
                "macro rotation angle denominator is too large for integer trigonometry",
                self.spans(pos),
            ),
        }
    }

    fn unsupported(&self, message: impl Into<String>, pos: SrcPos) -> Issue {
        Issue::new(GeomCode::UnsupportedPrimitive, message, self.spans(pos))
    }

    /// 求值表达式；depth 为当前节点的嵌套深度（根为 1）。
    fn expr(&mut self, e: &MacroExpr, depth: u32, pos: SrcPos) -> Result<Rational, Issue> {
        if depth > self.env.max_depth {
            return Err(Issue::new(
                GeomCode::MacroExprTooDeep,
                format!(
                    "macro expression nesting exceeds {} levels",
                    self.env.max_depth
                ),
                self.spans(pos),
            ));
        }
        let value = match e {
            MacroExpr::Num(d) => Rational::from_decimal(*d),
            MacroExpr::Var(n) => match self.vars.get(n) {
                Some(v) => Ok(*v),
                None => {
                    let issue = Issue::new(
                        GeomCode::MacroUndefinedVar,
                        format!("macro variable ${n} is undefined; evaluated as 0"),
                        self.spans(pos),
                    );
                    self.warnings.push(issue);
                    Ok(Rational::ZERO)
                }
            },
            MacroExpr::Neg(a) => self.expr(a, depth + 1, pos)?.checked_neg(),
            MacroExpr::Add(a, b) => {
                let (a, b) = self.operands(a, b, depth, pos)?;
                a.checked_add(b)
            }
            MacroExpr::Sub(a, b) => {
                let (a, b) = self.operands(a, b, depth, pos)?;
                a.checked_sub(b)
            }
            MacroExpr::Mul(a, b) => {
                let (a, b) = self.operands(a, b, depth, pos)?;
                a.checked_mul(b)
            }
            MacroExpr::Div(a, b) => {
                let (a, b) = self.operands(a, b, depth, pos)?;
                a.checked_div(b)
            }
        };
        value.map_err(|e| self.rat_issue(e, pos))
    }

    fn operands(
        &mut self,
        a: &MacroExpr,
        b: &MacroExpr,
        depth: u32,
        pos: SrcPos,
    ) -> Result<(Rational, Rational), Issue> {
        Ok((self.expr(a, depth + 1, pos)?, self.expr(b, depth + 1, pos)?))
    }

    fn primitive(&mut self, code: u32, params: &[MacroExpr], pos: SrcPos) -> Result<(), Issue> {
        match code {
            // 注释原语
            0 => return Ok(()),
            6 => return Err(self.unsupported("moire primitive (code 6) is not supported", pos)),
            1 | 2 | 4 | 5 | 7 | 20 | 21 | 22 => {}
            _ => return Err(self.unsupported(format!("unknown macro primitive code {code}"), pos)),
        }
        let vals = params
            .iter()
            .map(|p| self.expr(p, 1, pos))
            .collect::<Result<Vec<_>, _>>()?;
        let arity_ok = match ARITY.iter().find(|(c, _)| *c == code) {
            Some((_, counts)) => counts.contains(&vals.len()),
            None => true,
        };
        if !arity_ok {
            return Err(self.unsupported(
                format!("primitive {code} has {} parameters", vals.len()),
                pos,
            ));
        }
        self.build(code, &vals, pos)
    }

    fn exposure(&self, v: Rational, pos: SrcPos) -> Result<Exposure, Issue> {
        match v.integer() {
            Some(0) => Ok(Exposure::Off),
            Some(1) => Ok(Exposure::On),
            _ => Err(self.unsupported("exposure must be 0 or 1", pos)),
        }
    }

    /// 非负尺寸；负值返回 geom_unsupported_primitive。
    fn size(&self, v: Rational, what: &str, code: u32, pos: SrcPos) -> Result<Rational, Issue> {
        if v.is_negative() {
            Err(self.unsupported(format!("primitive {code}: {what} must be >= 0"), pos))
        } else {
            Ok(v)
        }
    }

    /// 宏坐标 v 绕宏原点旋转 rot 度后施加 flash 变换（精确有理）。
    fn place(&self, rot: Rational, v: RatPoint) -> Result<RatPoint, GeomFail> {
        apply_transform(self.env.lin, rot, v)
    }

    fn nm(&self, v: RatPoint) -> Result<Point, GeomFail> {
        Ok(v.to_point(self.env.unit)?)
    }

    /// 宏长度 d 缩放后换算为 nm。
    fn length(&self, d: Rational) -> Result<Nm, GeomFail> {
        Ok(d.checked_mul(self.env.lin.scale())?.to_nm(self.env.unit)?)
    }

    /// 宏坐标中的多边形顶点 → 变换、舍入后统一为逆时针。
    fn polygon(&self, rot: Rational, points: &[RatPoint]) -> Result<Shape, GeomFail> {
        let vertices = points
            .iter()
            .map(|p| self.nm(self.place(rot, *p)?))
            .collect::<Result<Vec<_>, _>>()?;
        ccw_polygon(vertices)
    }

    /// 已通过参数个数检查的原语 → Group 部件。
    fn build(&mut self, code: u32, v: &[Rational], pos: SrcPos) -> Result<(), Issue> {
        if code == 7 {
            return self.thermal(v, pos);
        }
        let (exposure, shape) = match code {
            1 => {
                let d = self.size(v[1], "diameter", code, pos)?;
                let rot = v.get(4).copied().unwrap_or(Rational::ZERO);
                (v[0], self.circle(d, pt(v[2], v[3]), rot))
            }
            2 | 20 => {
                let w = self.size(v[1], "width", code, pos)?;
                (
                    v[0],
                    self.vector_line(w, pt(v[2], v[3]), pt(v[4], v[5]), v[6]),
                )
            }
            21 | 22 => {
                let w = self.size(v[1], "width", code, pos)?;
                let h = self.size(v[2], "height", code, pos)?;
                let anchor = pt(v[3], v[4]);
                let corners = if code == 21 {
                    centered(anchor, w, h)
                } else {
                    lower_left(anchor, w, h)
                };
                (v[0], corners.and_then(|c| self.rect(w, h, &c, v[5])))
            }
            4 => {
                let points = self.outline_points(v, pos)?;
                (v[0], self.polygon(v[v.len() - 1], &points).map(Some))
            }
            _ => {
                // 5：正多边形
                let n = match v[1].integer() {
                    Some(n @ 3..=12) => n,
                    _ => {
                        return Err(self.unsupported(
                            "primitive 5: vertex count must be an integer in 3..=12",
                            pos,
                        ))
                    }
                };
                let d = self.size(v[4], "diameter", code, pos)?;
                (v[0], self.regular_polygon(n, pt(v[2], v[3]), d, v[5]))
            }
        };
        let exposure = self.exposure(exposure, pos)?;
        if let Some(shape) = shape.map_err(|f| self.fail_issue(f, pos))? {
            self.parts.push((exposure, shape));
        }
        Ok(())
    }

    /// 圆（原语 1）：直径为 0 时没有图形。
    fn circle(&self, d: Rational, c: RatPoint, rot: Rational) -> Result<Option<Shape>, GeomFail> {
        if d.is_zero() {
            return Ok(None);
        }
        Ok(Some(Shape::Circle {
            center: self.nm(self.place(rot, c)?)?,
            diameter: self.length(d)?,
        }))
    }

    /// 矢量线（原语 2 / 20）：端点先变换，再沿最终方向的 Q62 单位法向外扩半宽，角点各舍入一次。
    /// 宽度为 0 或起止点重合时没有图形。
    fn vector_line(
        &self,
        w: Rational,
        p1: RatPoint,
        p2: RatPoint,
        rot: Rational,
    ) -> Result<Option<Shape>, GeomFail> {
        let (a, b) = (self.place(rot, p1)?, self.place(rot, p2)?);
        if w.is_zero() || a == b {
            return Ok(None);
        }
        let (dx, dy) = b.checked_sub(a)?.direction()?;
        let (ux, uy) = unit_q62(dx, dy).ok_or(GeomFail::Overflow)?;
        let half = w
            .checked_mul(self.env.lin.scale())?
            .checked_div(Rational::from_int(2))?;
        let n = RatPoint {
            x: half.mul_q62(uy)?.checked_neg()?,
            y: half.mul_q62(ux)?,
        };
        let corners = [
            a.checked_sub(n)?,
            b.checked_sub(n)?,
            b.checked_add(n)?,
            a.checked_add(n)?,
        ];
        let vertices = corners
            .iter()
            .map(|c| self.nm(*c))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(ccw_polygon(vertices)?))
    }

    /// 矩形（原语 21 / 22）：宽或高为 0 时没有图形。
    fn rect(
        &self,
        w: Rational,
        h: Rational,
        corners: &[RatPoint; 4],
        rot: Rational,
    ) -> Result<Option<Shape>, GeomFail> {
        if w.is_zero() || h.is_zero() {
            return Ok(None);
        }
        Ok(Some(self.polygon(rot, corners)?))
    }

    /// 轮廓（原语 4）的顶点（宏坐标）：参数为 exposure、n、n + 1 个点、rotation，共 2n + 5 个；
    /// n ≥ 3；末点与起点相同时去掉末点。
    fn outline_points(&self, v: &[Rational], pos: SrcPos) -> Result<Vec<RatPoint>, Issue> {
        let n = v
            .get(1)
            .and_then(|n| n.integer())
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n >= 3);
        let expected = n
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_add(5));
        if expected != Some(v.len()) {
            return Err(self.unsupported(
                format!(
                    "primitive 4: expects an integer vertex count n >= 3 and 2n + 5 parameters, got {}",
                    v.len()
                ),
                pos,
            ));
        }
        let (pairs, _) = v[2..v.len() - 1].as_chunks::<2>();
        let mut points: Vec<RatPoint> = pairs.iter().map(|[x, y]| pt(*x, *y)).collect();
        if points.first() == points.last() {
            points.pop();
        }
        Ok(points)
    }

    /// 正多边形（原语 5）：第 i 个顶点 = R(rot)·c + R(rot + i·360/n)·(d/2, 0)，合并后只舍入一次。
    fn regular_polygon(
        &self,
        n: i128,
        c: RatPoint,
        d: Rational,
        rot: Rational,
    ) -> Result<Option<Shape>, GeomFail> {
        if d.is_zero() {
            return Ok(None);
        }
        let center = self.place(rot, c)?;
        let radius = pt(d.checked_div(Rational::from_int(2))?, Rational::ZERO);
        let step = Rational::new(360, n)?;
        let mut vertices = Vec::new();
        for i in 0..n {
            let angle = rot.checked_add(step.checked_mul(Rational::from_int(i))?)?;
            let v = center.checked_add(self.place(angle, radius)?)?;
            vertices.push(self.nm(v)?);
        }
        Ok(Some(ccw_polygon(vertices)?))
    }

    /// thermal（原语 7，始终 On：cx, cy, 外径, 内径, 缝宽, rotation）=
    /// [On 外圆, Off 内圆, Off 水平缝, Off 竖直缝]（内径或缝宽为 0 的部件省略）。
    ///
    /// thermal 内部的 Off 部件不能挖去宏中排在它前面的图形：前面的部件全是 On 时（并集可交换），
    /// 把 thermal 的部件放到最前面；前面已有 Off 部件时无法用扁平的 Group 表示，返回
    /// geom_unsupported_primitive。
    fn thermal(&mut self, v: &[Rational], pos: SrcPos) -> Result<(), Issue> {
        let (c, outer, inner, gap, rot) = (pt(v[0], v[1]), v[2], v[3], v[4], v[5]);
        let ring = outer
            .checked_sub(inner)
            .is_ok_and(|d| !d.is_negative() && !d.is_zero());
        if !ring || inner.is_negative() || gap.is_negative() {
            return Err(self.unsupported(
                "primitive 7: requires outer diameter > inner diameter >= 0 and gap >= 0",
                pos,
            ));
        }
        if self.parts.iter().any(|(e, _)| *e == Exposure::Off) {
            return Err(self.unsupported(
                "primitive 7 after an exposure-off primitive cannot be represented",
                pos,
            ));
        }
        let thermal = self
            .thermal_parts(c, outer, inner, gap, rot)
            .map_err(|f| self.fail_issue(f, pos))?;
        let before = std::mem::replace(&mut self.parts, thermal);
        self.parts.extend(before);
        Ok(())
    }

    fn thermal_parts(
        &self,
        c: RatPoint,
        outer: Rational,
        inner: Rational,
        gap: Rational,
        rot: Rational,
    ) -> Result<Vec<(Exposure, Shape)>, GeomFail> {
        let center = self.nm(self.place(rot, c)?)?;
        let mut parts = vec![(
            Exposure::On,
            Shape::Circle {
                center,
                diameter: self.length(outer)?,
            },
        )];
        if !inner.is_zero() {
            parts.push((
                Exposure::Off,
                Shape::Circle {
                    center,
                    diameter: self.length(inner)?,
                },
            ));
        }
        if !gap.is_zero() {
            // 缝贯穿整个外圆：长 = 外径，宽 = 缝宽，随原语旋转
            for (w, h) in [(outer, gap), (gap, outer)] {
                parts.push((Exposure::Off, self.polygon(rot, &centered(c, w, h)?)?));
            }
        }
        Ok(parts)
    }
}

fn pt(x: Rational, y: Rational) -> RatPoint {
    RatPoint { x, y }
}

/// 以 c 为中心、w × h 的矩形的 4 个角（宏坐标，逆时针）。
fn centered(c: RatPoint, w: Rational, h: Rational) -> Result<[RatPoint; 4], GeomFail> {
    let two = Rational::from_int(2);
    let (hw, hh) = (w.checked_div(two)?, h.checked_div(two)?);
    let ll = RatPoint {
        x: c.x.checked_sub(hw)?,
        y: c.y.checked_sub(hh)?,
    };
    lower_left(ll, w, h)
}

/// 左下角为 ll、w × h 的矩形的 4 个角（宏坐标，逆时针）。
fn lower_left(ll: RatPoint, w: Rational, h: Rational) -> Result<[RatPoint; 4], GeomFail> {
    let x1 = ll.x.checked_add(w)?;
    let y1 = ll.y.checked_add(h)?;
    Ok([pt(ll.x, ll.y), pt(x1, ll.y), pt(x1, y1), pt(ll.x, y1)])
}

/// 非零整数方向 (x, y) 的 Q62 单位向量：先把分量缩放到最大绝对值落在 [2^61, 2^62)，再用 isqrt
/// 求模长；轴向时精确。
fn unit_q62(x: i128, y: i128) -> Option<(i128, i128)> {
    let m = x.unsigned_abs().max(y.unsigned_abs());
    if m == 0 {
        return None;
    }
    let bits = 128 - m.leading_zeros();
    let (x, y) = if bits > 62 {
        (x >> (bits - 62), y >> (bits - 62))
    } else {
        (x << (62 - bits), y << (62 - bits))
    };
    let len = (x * x + y * y).isqrt();
    Some((
        div_round_half_even(x << 62, len)?,
        div_round_half_even(y << 62, len)?,
    ))
}

#[cfg(test)]
mod tests {
    use std::thread;

    use copperlens_model::aperture::{MacroExpr, MacroStatement, MacroTemplate};
    use copperlens_model::decimal::Decimal;
    use copperlens_model::graphics::SrcPos;

    use super::eval_cost;

    const LEVELS: u64 = 100_000;

    #[test]
    fn deep_expression_cost_does_not_recurse() {
        // 在 256 KiB 栈的线程中构造并计算 1e5 层 Neg 链：递归遍历必然爆栈
        let worker = thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let pos = SrcPos {
                    byte_start: 0,
                    byte_end: 1,
                    line: 1,
                    col: 1,
                };
                let mut expr = MacroExpr::Num(Decimal {
                    mantissa: 1,
                    scale: 0,
                });
                for _ in 0..LEVELS {
                    expr = MacroExpr::Neg(Box::new(expr));
                }
                let template = MacroTemplate {
                    name: "DEEP".to_owned(),
                    statements: vec![MacroStatement::Assign { var: 1, expr, pos }],
                    pos,
                };
                eval_cost(&template, true)
            })
            .expect("spawn worker thread");
        let cost = worker
            .join()
            .expect("eval_cost must not overflow the stack");
        // 1 条语句 + 1e5 个 Neg 节点 + 1 个叶子
        assert_eq!(cost, LEVELS + 1 + 1);
    }
}
