//! 展开后的图元：Item / ItemOrigin / Shape / Exposure / GroupKey 与整数包围盒。

use copperlens_model::attrs::AttrSetId;
use copperlens_model::graphics::{
    ApertureTransform, Arc, BBox, Contour, DCode, Polarity, RegionValidity, Segment, SrcPos,
};
use copperlens_model::nm::{Nm, Point};

use crate::flatten::arc_grid_steps;

/// 展开后的一个图元：按文件对象顺序排列，带极性（G11）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub polarity: Polarity,
    pub shape: Shape,
    pub origin: ItemOrigin,
}

/// 图元来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemOrigin {
    /// 顶层对象在 GraphicsStream.objects 中的下标（SR / 块 flash 内的图元取其所在的顶层对象）。
    pub object: u32,
    /// SR 副本号 x·ny + y（先 Y 后 X）；不在 SR 中为 0。
    pub instance: u32,
    /// 最内层对象的源位置（不含 path）。
    pub pos: SrcPos,
    /// 最内层对象（实际绘制该图元的 flash / draw）所用的 D 码；region 为 None。
    pub aperture: Option<DCode>,
    /// 最内层对象的种类。
    pub kind: ItemKind,
    /// 行属性对象的属性集：不在块 flash 内时为最内层对象自身的 GraphicsObject.attrs（SR 内即 body
    /// 中的对象，不是 SR 包装）；在块 flash 内时为最外层块 flash 对象的 attrs。AttrSetId 只在单个
    /// 文件的 AttrTable 内有效，不能跨文件比较。
    pub attrs: AttrSetId,
    /// 块 flash 内的图元为 Some（最外层块 flash 的 D 码与最内层对象自身的属性集），否则 None。
    pub block: Option<BlockOrigin>,
}

/// 图元的对象种类：Draw = ObjectKind::Line，Arc = ObjectKind::ArcDraw。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Flash,
    Draw,
    Arc,
    Region,
}

impl ItemKind {
    /// "flash" / "draw" / "arc" / "region"。
    pub const fn as_str(self) -> &'static str {
        match self {
            ItemKind::Flash => "flash",
            ItemKind::Draw => "draw",
            ItemKind::Arc => "arc",
            ItemKind::Region => "region",
        }
    }
}

/// 块 flash 内图元的块信息。AttrSetId 只在单个文件的 AttrTable 内有效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockOrigin {
    /// 最外层块 flash 所用的块 aperture D 码（其 TA 为行的 aperture 属性）。
    pub aperture: DCode,
    /// 实际绘制该图元的最内层对象自身的 GraphicsObject.attrs（块定义时快照）。
    pub inner_attrs: AttrSetId,
}

/// Group 部件的曝光：On 并入、Off 挖去（只作用于同一 Group 中排在前面的部件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exposure {
    On,
    Off,
}

/// 共享 Group 部件的键：aperture 与累积变换（块变换 ∘ 对象变换）。
///
/// transform 为规范形式：mirror ∈ {None, X}（Y / XY 镜像与负缩放折算为旋转 180°），
/// rotation_deg ∈ [0, 360)，Decimal 去掉尾随零；几何相同的变换规范化后相等。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GroupKey {
    pub aperture: DCode,
    pub transform: ApertureTransform,
}

/// 图元形状（nm）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// 实心圆。
    Circle { center: Point, diameter: Nm },
    /// 圆光圈画的直线（圆头），width 可为 0。
    Stroke { from: Point, to: Point, width: Nm },
    /// 圆光圈画的圆弧（圆头），width 可为 0。
    ArcStroke { arc: Arc, width: Nm },
    /// 多边形，顶点逆时针（有向面积 ≥ 0），首尾不重复。
    Polygon { vertices: Vec<Point> },
    /// region（不应用 LM / LR / LS；有效性原样取自 L2）。
    Region {
        contours: Vec<Contour>,
        validity: RegionValidity,
    },
    /// 按部件顺序合成的局部图形（宏、带孔光圈）：parts 是相对 at 的局部坐标，
    /// 同一 GroupKey 共享同一份 parts。
    Group {
        key: GroupKey,
        at: Point,
        parts: std::sync::Arc<[(Exposure, Shape)]>,
    },
}

fn add(p: Point, d: Point) -> Option<Point> {
    Some(Point {
        x: p.x.checked_add(d.x)?,
        y: p.y.checked_add(d.y)?,
    })
}

fn translate_arc(arc: &Arc, d: Point) -> Option<Arc> {
    Some(Arc {
        start: add(arc.start, d)?,
        end: add(arc.end, d)?,
        center: add(arc.center, d)?,
        ..*arc
    })
}

fn translate_contour(contour: &Contour, d: Point) -> Option<Contour> {
    let segments = contour
        .segments
        .iter()
        .map(|seg| match seg {
            Segment::Line { to } => Some(Segment::Line { to: add(*to, d)? }),
            Segment::Arc(arc) => Some(Segment::Arc(translate_arc(arc, d)?)),
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Contour {
        start: add(contour.start, d)?,
        segments,
        pos: contour.pos,
    })
}

impl Shape {
    /// 整体平移 d（Group 只移动 at，parts 共享）；坐标超出 i64 时返回 None。
    pub(crate) fn translated(&self, d: Point) -> Option<Shape> {
        Some(match self {
            Shape::Circle { center, diameter } => Shape::Circle {
                center: add(*center, d)?,
                diameter: *diameter,
            },
            Shape::Stroke { from, to, width } => Shape::Stroke {
                from: add(*from, d)?,
                to: add(*to, d)?,
                width: *width,
            },
            Shape::ArcStroke { arc, width } => Shape::ArcStroke {
                arc: translate_arc(arc, d)?,
                width: *width,
            },
            Shape::Polygon { vertices } => Shape::Polygon {
                vertices: vertices.iter().map(|p| add(*p, d)).collect::<Option<_>>()?,
            },
            Shape::Region { contours, validity } => Shape::Region {
                contours: contours
                    .iter()
                    .map(|c| translate_contour(c, d))
                    .collect::<Option<_>>()?,
                validity: *validity,
            },
            Shape::Group { key, at, parts } => Shape::Group {
                key: *key,
                at: add(*at, d)?,
                parts: parts.clone(),
            },
        })
    }
}

impl Item {
    /// 包含图元全部墨迹的整数包围盒：Circle / Stroke 精确（半宽向上取整）；ArcStroke 含扫角内的
    /// 轴向极值点；Group 为全部部件（含 Off）的并集。坐标饱和到 i64。
    pub fn bbox(&self) -> BBox {
        shape_bbox(&self.shape, true)
    }

    /// 中心线包围盒：Stroke / ArcStroke 只取中心线（端点与扫角内的轴向极值点），不加线宽；
    /// 其余形状同 [`Item::bbox`]。
    pub fn centerline_bbox(&self) -> BBox {
        shape_bbox(&self.shape, false)
    }
}

fn shape_bbox(shape: &Shape, with_width: bool) -> BBox {
    match shape {
        Shape::Circle { center, diameter } => grow(BBox::from_point(*center), half_up(*diameter)),
        Shape::Stroke { from, to, width } => {
            let line = BBox::from_point(*from).union(BBox::from_point(*to));
            if with_width {
                grow(line, half_up(*width))
            } else {
                line
            }
        }
        Shape::ArcStroke { arc, width } => {
            if with_width {
                grow(arc_bbox(arc), half_up(*width))
            } else {
                arc_bbox(arc)
            }
        }
        Shape::Polygon { vertices } => points_bbox(vertices.iter().copied()),
        Shape::Region { contours, .. } => contours
            .iter()
            .map(contour_bbox)
            .reduce(BBox::union)
            .unwrap_or(BBox::from_point(Point::default())),
        Shape::Group { at, parts, .. } => {
            let local = parts
                .iter()
                .map(|(_, part)| shape_bbox(part, true))
                .reduce(BBox::union)
                .unwrap_or(BBox::from_point(Point::default()));
            BBox {
                min: saturating_add(local.min, *at),
                max: saturating_add(local.max, *at),
            }
        }
    }
}

fn points_bbox(points: impl Iterator<Item = Point>) -> BBox {
    points
        .map(BBox::from_point)
        .reduce(BBox::union)
        .unwrap_or(BBox::from_point(Point::default()))
}

fn contour_bbox(contour: &Contour) -> BBox {
    contour
        .segments
        .iter()
        .map(|seg| match seg {
            Segment::Line { to } => BBox::from_point(*to),
            Segment::Arc(arc) => arc_bbox(arc),
        })
        .fold(BBox::from_point(contour.start), BBox::union)
}

/// ⌈w / 2⌉（w < 0 按 0）。
fn half_up(w: Nm) -> i64 {
    w.0.max(0).saturating_add(1) / 2
}

fn grow(b: BBox, r: i64) -> BBox {
    BBox {
        min: Point {
            x: Nm(b.min.x.0.saturating_sub(r)),
            y: Nm(b.min.y.0.saturating_sub(r)),
        },
        max: Point {
            x: Nm(b.max.x.0.saturating_add(r)),
            y: Nm(b.max.y.0.saturating_add(r)),
        },
    }
}

fn saturating_add(p: Point, d: Point) -> Point {
    Point {
        x: Nm(p.x.0.saturating_add(d.x.0)),
        y: Nm(p.y.0.saturating_add(d.y.0)),
    }
}

/// 圆弧中心线的包围盒：起止点，加上扫角内的轴向极值点（0°、90°、180°、270°，用网格方向的精确
/// 叉积判定）；极值点半径取起止半径的较大者，用 isqrt 向上取整，保证包含。
fn arc_bbox(arc: &Arc) -> BBox {
    let ends = BBox::from_point(arc.start).union(BBox::from_point(arc.end));
    let axes = arc_grid_steps(arc, 4);
    if axes.is_empty() {
        return ends;
    }
    let r = radius_ceil(arc);
    let (cx, cy) = (arc.center.x.0, arc.center.y.0);
    axes.into_iter()
        .map(|k| match k {
            0 => (cx.saturating_add(r), cy),
            256 => (cx, cy.saturating_add(r)),
            512 => (cx.saturating_sub(r), cy),
            _ => (cx, cy.saturating_sub(r)),
        })
        .fold(ends, |b, (x, y)| {
            b.union(BBox::from_point(Point { x: Nm(x), y: Nm(y) }))
        })
}

/// ⌈max(|start − center|, |end − center|)⌉，超出 i64 时饱和。
fn radius_ceil(arc: &Arc) -> i64 {
    let r2 = |p: Point| {
        let dx = (i128::from(p.x.0) - i128::from(arc.center.x.0)).unsigned_abs();
        let dy = (i128::from(p.y.0) - i128::from(arc.center.y.0)).unsigned_abs();
        dx.checked_mul(dx)
            .zip(dy.checked_mul(dy))
            .and_then(|(a, b)| a.checked_add(b))
            .unwrap_or(u128::MAX)
    };
    let r2 = r2(arc.start).max(r2(arc.end));
    let root = r2.isqrt();
    let root = if root * root < r2 { root + 1 } else { root };
    i64::try_from(root).unwrap_or(i64::MAX)
}
