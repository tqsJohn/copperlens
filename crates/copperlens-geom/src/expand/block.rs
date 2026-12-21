//! AB 块 flash（GS §4.11）：块内对象的放置上下文。
//!
//! 块原点 = 文件原点 (0, 0)，flash 时块原点放到 flash 点；flash 时的 LM / LR / LS 作用于整个块
//! （包括块内 region 与 draw 路径），并与块内对象自身的变换复合；LPC 下 flash 时块内全部对象
//! 极性翻转，逐层传递到嵌套的块。块的嵌套由调用方的显式栈展开，这里只检查深度。

use copperlens_model::attrs::AttrSetId;
use copperlens_model::decimal::{decimal_to_nm, LengthUnit};
use copperlens_model::diag::{CommonCode, GeomCode};
use copperlens_model::graphics::{
    ApertureTransform, Arc, ArcDir, DCode, GraphicsObject, Polarity, StepRepeat,
};
use copperlens_model::nm::Point;

use super::aperture::{apply_transform, compose_transform, GeomFail, Lin};
use super::rational::{RatPoint, Rational};
use super::{fail_issue, Issue};

/// 对象的放置上下文：块内坐标（nm）→ 文件坐标（nm）的仿射映射与极性翻转。
#[derive(Debug, Clone)]
pub(super) struct Ctx {
    /// 累积的光圈变换（规范形式），也是块内坐标映射的线性部分。
    pub(super) tr: ApertureTransform,
    lin: Lin,
    /// 块原点在文件坐标中的位置（文件单位，精确有理数）。
    shift: RatPoint,
    /// 线性部分为恒等且 shift 恰为整数 nm 时的整数平移（快路径）。
    offset: Option<Point>,
    /// 块在 LPC 下 flash 的层数为奇数：块内对象极性翻转。
    flip: bool,
    /// 块嵌套深度，顶层为 0。
    depth: u32,
    /// 最外层块 flash 的 (块 aperture D 码, 该 flash 对象的属性集)；不在块内为 None。
    pub(super) block: Option<(DCode, AttrSetId)>,
}

impl Ctx {
    pub(super) fn root() -> Ctx {
        Ctx {
            tr: ApertureTransform::IDENTITY,
            lin: Lin::identity(),
            shift: RatPoint::ORIGIN,
            offset: Some(Point::default()),
            flip: false,
            depth: 0,
            block: None,
        }
    }

    /// 对象极性叠加块的极性翻转。
    pub(super) fn polarity(&self, p: Polarity) -> Polarity {
        match (p, self.flip) {
            (p, false) => p,
            (Polarity::Dark, true) => Polarity::Clear,
            (Polarity::Clear, true) => Polarity::Dark,
        }
    }

    /// 块内坐标映射到文件坐标，每个坐标只舍入一次。
    pub(super) fn map_point(&self, p: Point, unit: LengthUnit) -> Result<Point, GeomFail> {
        if let Some(o) = self.offset {
            return Ok(Point {
                x: p.x.checked_add(o.x).ok_or(GeomFail::Overflow)?,
                y: p.y.checked_add(o.y).ok_or(GeomFail::Overflow)?,
            });
        }
        let v = apply_transform(&self.lin, Rational::ZERO, RatPoint::from_nm(p, unit)?)?;
        Ok(v.checked_add(self.shift)?.to_point(unit)?)
    }

    /// 圆弧的起点、终点与圆心分别映射；单轴镜像时方向反转。
    pub(super) fn map_arc(&self, arc: &Arc, unit: LengthUnit) -> Result<Arc, GeomFail> {
        let dir = match (arc.dir, self.lin.reflects()) {
            (dir, false) => dir,
            (ArcDir::Cw, true) => ArcDir::Ccw,
            (ArcDir::Ccw, true) => ArcDir::Cw,
        };
        Ok(Arc {
            start: self.map_point(arc.start, unit)?,
            end: self.map_point(arc.end, unit)?,
            center: self.map_point(arc.center, unit)?,
            dir,
            full_circle: arc.full_circle,
        })
    }

    /// SR 副本 (x, y) 的偏移：线性部分为恒等时 = decimal_to_nm(step.checked_mul_int(n), unit)，
    /// 即 round(n × 精确步长)（D1）；否则（块内的 SR，非法输入）先在有理数上施加线性部分再舍入一次。
    pub(super) fn step_offset(
        &self,
        sr: &StepRepeat,
        x: u32,
        y: u32,
        unit: LengthUnit,
    ) -> Result<Point, GeomFail> {
        let dx = sr
            .step_x
            .checked_mul_int(x.into())
            .ok_or(GeomFail::Overflow)?;
        let dy = sr
            .step_y
            .checked_mul_int(y.into())
            .ok_or(GeomFail::Overflow)?;
        if self.tr == ApertureTransform::IDENTITY {
            let nm = |d| decimal_to_nm(d, unit).map_err(|_| GeomFail::Overflow);
            return Ok(Point {
                x: nm(dx)?,
                y: nm(dy)?,
            });
        }
        let v = RatPoint {
            x: Rational::from_decimal(dx)?,
            y: Rational::from_decimal(dy)?,
        };
        Ok(apply_transform(&self.lin, Rational::ZERO, v)?.to_point(unit)?)
    }
}

/// 在上下文 parent 中于 at 处 flash 块 aperture（D 码 aperture，对象 obj）：返回块内对象的上下文。
/// 嵌套深度超过 max_depth 时返回 geom_block_depth_exceeded。
pub(super) fn expand_block_flash(
    parent: &Ctx,
    obj: &GraphicsObject,
    aperture: DCode,
    at: Point,
    unit: LengthUnit,
    max_depth: u32,
) -> Result<Ctx, Issue> {
    let depth = parent.depth + 1;
    if depth > max_depth {
        return Err(Issue::new(
            GeomCode::BlockDepthExceeded,
            format!("block aperture nesting exceeds {max_depth} levels"),
            vec![obj.pos],
        ));
    }
    let tr = compose_transform(&parent.tr, &obj.transform).ok_or_else(|| {
        Issue::new(
            CommonCode::ArithmeticOverflow,
            "block aperture transform overflows",
            vec![obj.pos],
        )
    })?;
    let placed = || -> Result<(Lin, RatPoint), GeomFail> {
        let lin = Lin::from_transform(&tr)?;
        let at = apply_transform(&parent.lin, Rational::ZERO, RatPoint::from_nm(at, unit)?)?;
        Ok((lin, at.checked_add(parent.shift)?))
    };
    let (lin, shift) = placed().map_err(|f| fail_issue(f, vec![obj.pos]))?;
    let offset = if tr == ApertureTransform::IDENTITY {
        shift.exact_nm(unit)
    } else {
        None
    };
    Ok(Ctx {
        tr,
        lin,
        shift,
        offset,
        flip: parent.flip != (obj.polarity == Polarity::Clear),
        depth,
        // 只记录最外层块 flash，嵌套块不覆盖
        block: parent.block.or(Some((aperture, obj.attrs))),
    })
}
