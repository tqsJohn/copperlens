//! SR / AB / macro 展开。所有者：TASK-012
//!
//! 把 L2 [`GraphicsStream`] 展开成带极性的有序图元流 `Vec<Item>`（不含布尔），供多边形化与布尔、
//! query、render 与解析测量共用。输出顺序 = 文件对象顺序：SR 与块 aperture 原位内联，极性序列与
//! 文件一致（G11）。
//!
//! - LM / LR / LS：先镜像、再旋转、再均匀缩放，绕 flash 点，作用于 flash 与 draw 的光圈；region
//!   不应用（GS §4.9）；
//! - AB：块原点 = 文件原点；flash 时的变换作用于整个块，LPC 下 flash 时块内对象极性逐层翻转
//!   （GS §4.11），见 `block`；
//! - SR：先沿 Y 再沿 X 复制，偏移 = round(n × 精确步长)（D1），见 `step_repeat`；
//! - macro：精确有理数求值，绕宏原点旋转，见 `macro_eval`；
//! - 数值（D2 / D6）：坐标先在精确有理数上完成全部变换，再调用一次 div_round_half_even 换算为 nm；
//!   90° 的整数倍旋转不进入三角函数，其余角度用 F-TRIG 整数 CORDIC；全程不用浮点。
//!
//! 预算：图元数与访问的对象数都以 [`ExpandBudget::max_items`] 为上限（SR 复制前先用 checked 乘法
//! 核对），超出时输出 geom_expand_budget_exceeded 并立即停止，items 为 Blocked，不会耗尽内存。
//! 块嵌套用显式栈展开，深度上限为 [`ExpandBudget::max_block_depth`]。

mod aperture;
mod block;
mod item;
mod macro_eval;
mod rational;
mod step_repeat;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use copperlens_model::aperture::{ApertureDef, ApertureEntry};
use copperlens_model::decimal::Decimal;
use copperlens_model::diag::{
    assign_ids, sort_diagnostics, CommonCode, DiagCode, DiagId, Diagnostic, GeomCode, Severity,
};
use copperlens_model::graphics::{
    Arc, Contour, DCode, GraphicsObject, GraphicsStream, ObjectKind, RegionValidity, Segment,
    SrcPos, StepRepeat,
};
use copperlens_model::nm::Point;
use copperlens_model::result::ResultValue;

use aperture::{
    compose_transform, draw_shape, rect_sweep, standard_flash, GeomFail, Lin, Local, Pen,
};
use block::{expand_block_flash, Ctx};
use macro_eval::{eval_macro, MacroEnv};
use step_repeat::{expand_step_repeat, RepeatError};

pub use item::{Exposure, GroupKey, Item, ItemOrigin, Shape};

/// 展开预算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExpandBudget {
    /// 图元数上限，同时是访问对象数（含块 flash 与 SR 本身）的上限。
    pub max_items: u64,
    /// 块 aperture 嵌套深度上限（顶层对象的深度为 0）。
    pub max_block_depth: u32,
    /// 宏表达式嵌套深度上限（根节点为 1）。
    pub max_macro_expr_depth: u32,
}

impl ExpandBudget {
    pub const DEFAULT: ExpandBudget = ExpandBudget {
        max_items: 10_000_000,
        max_block_depth: 32,
        max_macro_expr_depth: 64,
    };
}

/// [`expand_layer`] 的结果。
///
/// 任何 severity 为 error / degraded 的诊断都使 items 为 Blocked（affected_outputs 为
/// `"layer:<path>/items"`）；warning / info 不影响 items。diagnostics 已排序并分配 id。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expanded {
    pub items: ResultValue<Vec<Item>>,
    pub diagnostics: Vec<Diagnostic>,
}

/// 把一个 Gerber 层（path 只用于诊断的 span 与 affected_outputs）的 L2 图形展开为有序图元流。
///
/// geometry 为 Blocked 的层由调用方跳过，不调用本函数。
pub fn expand_layer(path: &str, stream: &GraphicsStream, budget: &ExpandBudget) -> Expanded {
    let mut expander = Expander {
        path,
        stream,
        budget,
        items: Vec::new(),
        issues: Vec::new(),
        seen: HashSet::new(),
        visits: 0,
        flashes: HashMap::new(),
        pens: HashMap::new(),
        stopped: false,
    };
    expander.run();
    expander.finish()
}

/// 待输出的诊断：首个 span 决定排序位置与 id。
#[derive(Debug, Clone)]
struct Issue {
    code: DiagCode,
    message: String,
    spans: Vec<SrcPos>,
}

impl Issue {
    fn new(code: impl Into<DiagCode>, message: impl Into<String>, spans: Vec<SrcPos>) -> Issue {
        Issue {
            code: code.into(),
            message: message.into(),
            spans,
        }
    }
}

/// 非宏几何的计算失败：溢出 → arithmetic_overflow，三角溢出 → geom_trig_overflow。
fn fail_issue(fail: GeomFail, spans: Vec<SrcPos>) -> Issue {
    match fail {
        GeomFail::Trig => Issue::new(
            GeomCode::TrigOverflow,
            "rotation angle denominator is too large for integer trigonometry",
            spans,
        ),
        GeomFail::Overflow | GeomFail::DivZero => Issue::new(
            CommonCode::ArithmeticOverflow,
            "geometry arithmetic overflows i128 or the i64 nm range",
            spans,
        ),
    }
}

/// draw 的路径。
enum DrawPath {
    Line(Point, Point),
    Arc(Arc),
}

/// 显式栈的一帧。
enum Frame<'a> {
    /// 按顺序展开 objects[next..]；top 为所在的顶层对象下标（顶层帧为 None）。
    Objects {
        objects: &'a [GraphicsObject],
        next: usize,
        ctx: Rc<Ctx>,
        top: Option<u32>,
    },
    /// SR body 已展开为 items[start..]，复制其余副本。
    Repeat {
        sr: &'a StepRepeat,
        pos: SrcPos,
        start: usize,
        ctx: Rc<Ctx>,
    },
}

struct Expander<'a> {
    path: &'a str,
    stream: &'a GraphicsStream,
    budget: &'a ExpandBudget,
    items: Vec<Item>,
    issues: Vec<Issue>,
    /// 已输出诊断的 (code, 首个 span, message)，用于去重。
    seen: HashSet<(DiagCode, Option<SrcPos>, String)>,
    visits: u64,
    /// flash 的局部几何，None 表示计算失败（诊断已输出）。只查找、不迭代。
    flashes: HashMap<GroupKey, Option<Local>>,
    /// draw 的笔形，None 表示计算失败。
    pens: HashMap<GroupKey, Option<Pen>>,
    /// 超出预算：立即停止。
    stopped: bool,
}

impl<'a> Expander<'a> {
    fn run(&mut self) {
        let stream = self.stream;
        let mut stack = vec![Frame::Objects {
            objects: &stream.objects,
            next: 0,
            ctx: Rc::new(Ctx::root()),
            top: None,
        }];
        while let Some(frame) = stack.pop() {
            if self.stopped {
                break;
            }
            match frame {
                Frame::Repeat {
                    sr,
                    pos,
                    start,
                    ctx,
                } => self.repeat(sr, pos, start, &ctx),
                Frame::Objects {
                    objects,
                    next,
                    ctx,
                    top,
                } => {
                    let Some(obj) = objects.get(next) else {
                        continue;
                    };
                    stack.push(Frame::Objects {
                        objects,
                        next: next + 1,
                        ctx: Rc::clone(&ctx),
                        top,
                    });
                    match top.or_else(|| u32::try_from(next).ok()) {
                        Some(top) => self.visit(obj, &ctx, top, &mut stack),
                        None => self.exceeded(obj.pos),
                    }
                }
            }
        }
    }

    fn report(&mut self, issue: Issue) {
        let key = (
            issue.code,
            issue.spans.first().copied(),
            issue.message.clone(),
        );
        if self.seen.insert(key) {
            self.issues.push(issue);
        }
    }

    fn exceeded(&mut self, pos: SrcPos) {
        self.report(Issue::new(
            GeomCode::ExpandBudgetExceeded,
            format!(
                "expansion exceeds the budget of {} items or visited objects",
                self.budget.max_items
            ),
            vec![pos],
        ));
        self.stopped = true;
    }

    fn push(&mut self, item: Item) {
        let full = u64::try_from(self.items.len())
            .ok()
            .is_none_or(|n| n >= self.budget.max_items);
        if full {
            self.exceeded(item.origin.pos);
        } else {
            self.items.push(item);
        }
    }

    fn visit(
        &mut self,
        obj: &'a GraphicsObject,
        ctx: &Rc<Ctx>,
        top: u32,
        stack: &mut Vec<Frame<'a>>,
    ) {
        self.visits += 1;
        if self.visits > self.budget.max_items {
            self.exceeded(obj.pos);
            return;
        }
        match &obj.kind {
            ObjectKind::Flash { aperture, at } => self.flash(obj, *aperture, *at, ctx, top, stack),
            ObjectKind::Line { aperture, from, to } => {
                self.draw(obj, *aperture, DrawPath::Line(*from, *to), ctx, top)
            }
            ObjectKind::ArcDraw { aperture, arc } => {
                self.draw(obj, *aperture, DrawPath::Arc(*arc), ctx, top)
            }
            ObjectKind::Region { contours, validity } => {
                self.region(obj, contours, *validity, ctx, top)
            }
            ObjectKind::StepRepeat(sr) => {
                stack.push(Frame::Repeat {
                    sr,
                    pos: obj.pos,
                    start: self.items.len(),
                    ctx: Rc::clone(ctx),
                });
                stack.push(Frame::Objects {
                    objects: &sr.objects,
                    next: 0,
                    ctx: Rc::clone(ctx),
                    top: Some(top),
                });
            }
        }
    }

    fn entry(&mut self, obj: &GraphicsObject, aperture: DCode) -> Option<&'a ApertureEntry> {
        let stream = self.stream;
        let entry = stream.apertures.get(&aperture);
        if entry.is_none() {
            self.report(Issue::new(
                GeomCode::ApertureUndefined,
                format!("aperture D{} is not defined", aperture.0),
                vec![obj.pos],
            ));
        }
        entry
    }

    /// 对象所用光圈的 GroupKey：累积变换 = 块变换 ∘ 对象变换（规范形式）。
    fn key(&mut self, obj: &GraphicsObject, aperture: DCode, ctx: &Ctx) -> Option<GroupKey> {
        match compose_transform(&ctx.tr, &obj.transform) {
            Some(transform) => Some(GroupKey {
                aperture,
                transform,
            }),
            None => {
                self.report(Issue::new(
                    CommonCode::ArithmeticOverflow,
                    "aperture transform arithmetic overflows",
                    vec![obj.pos],
                ));
                None
            }
        }
    }

    fn origin(obj: &GraphicsObject, top: u32, aperture: Option<DCode>) -> ItemOrigin {
        ItemOrigin {
            object: top,
            instance: 0,
            pos: obj.pos,
            aperture,
        }
    }

    fn flash(
        &mut self,
        obj: &'a GraphicsObject,
        aperture: DCode,
        at: Point,
        ctx: &Rc<Ctx>,
        top: u32,
        stack: &mut Vec<Frame<'a>>,
    ) {
        let Some(entry) = self.entry(obj, aperture) else {
            return;
        };
        let unit = self.stream.unit;
        if let ApertureDef::Block { objects } = &entry.def {
            let max_depth = self.budget.max_block_depth;
            match expand_block_flash(ctx, obj, at, unit, max_depth) {
                Ok(child) => stack.push(Frame::Objects {
                    objects,
                    next: 0,
                    ctx: Rc::new(child),
                    top: Some(top),
                }),
                Err(issue) => self.report(issue),
            }
            return;
        }
        let Some(key) = self.key(obj, aperture, ctx) else {
            return;
        };
        if !self.flashes.contains_key(&key) {
            let local = self.flash_local(&key, entry, obj.pos);
            self.flashes.insert(key, local);
        }
        let at = match ctx.map_point(at, unit) {
            Ok(at) => at,
            Err(f) => return self.report(fail_issue(f, vec![obj.pos])),
        };
        let shape = match self.flashes.get(&key) {
            Some(Some(Local::Shape(local))) => local.translated(at),
            Some(Some(Local::Group(parts))) => Some(Shape::Group {
                key,
                at,
                parts: parts.clone(),
            }),
            // 零尺寸（已输出 info）或计算失败（已输出诊断）
            _ => return,
        };
        match shape {
            Some(shape) => self.push(Item {
                polarity: ctx.polarity(obj.polarity),
                shape,
                origin: Self::origin(obj, top, Some(aperture)),
            }),
            None => self.report(fail_issue(GeomFail::Overflow, vec![obj.pos])),
        }
    }

    /// 非块光圈在 key.transform 下的局部几何；诊断的 span 为 [AD 位置, 首个用到它的对象]。
    fn flash_local(&mut self, key: &GroupKey, entry: &ApertureEntry, pos: SrcPos) -> Option<Local> {
        let unit = self.stream.unit;
        let spans = vec![entry.pos, pos];
        let d = key.aperture.0;
        let lin = match Lin::from_transform(&key.transform) {
            Ok(lin) => lin,
            Err(f) => {
                self.report(fail_issue(f, spans));
                return None;
            }
        };
        let local = match &entry.def {
            ApertureDef::Macro { name, params } => {
                self.macro_local(name, params, &lin, entry.pos, pos)?
            }
            def => match standard_flash(def, &lin, unit) {
                Ok(flash) => {
                    if flash.rect_hole {
                        self.report(Issue::new(
                            GeomCode::DeprecatedRectHole,
                            format!(
                                "aperture D{d} uses a deprecated rectangular hole, which does not rotate with the aperture"
                            ),
                            spans.clone(),
                        ));
                    }
                    flash.local
                }
                Err(f) => {
                    self.report(fail_issue(f, spans));
                    return None;
                }
            },
        };
        if matches!(local, Local::Empty) {
            self.report(Issue::new(
                GeomCode::ZeroSizeAperture,
                format!("aperture D{d} has zero size; its flashes produce no image"),
                spans,
            ));
        }
        Some(local)
    }

    fn macro_local(
        &mut self,
        name: &str,
        params: &[Decimal],
        lin: &Lin,
        ad_pos: SrcPos,
        pos: SrcPos,
    ) -> Option<Local> {
        let stream = self.stream;
        let Some(template) = stream.macros.get(name) else {
            self.report(Issue::new(
                GeomCode::ApertureUndefined,
                format!("aperture macro {name} is not defined"),
                vec![ad_pos, pos],
            ));
            return None;
        };
        let env = MacroEnv {
            lin,
            unit: stream.unit,
            ad_pos,
            max_depth: self.budget.max_macro_expr_depth,
        };
        let mut warnings = Vec::new();
        let parts = eval_macro(template, params, &env, &mut warnings);
        for warning in warnings {
            self.report(warning);
        }
        match parts {
            Ok(parts) if parts.is_empty() => Some(Local::Empty),
            Ok(parts) => Some(Local::Group(parts.into())),
            Err(issue) => {
                self.report(issue);
                None
            }
        }
    }

    fn draw(&mut self, obj: &GraphicsObject, aperture: DCode, path: DrawPath, ctx: &Ctx, top: u32) {
        let Some(entry) = self.entry(obj, aperture) else {
            return;
        };
        let Some(key) = self.key(obj, aperture, ctx) else {
            return;
        };
        let unit = self.stream.unit;
        let spans = vec![entry.pos, obj.pos];
        if !self.pens.contains_key(&key) {
            let pen = Lin::from_transform(&key.transform)
                .and_then(|lin| draw_shape(&entry.def, &lin, unit));
            let pen = match pen {
                Ok(pen) => Some(pen),
                Err(f) => {
                    self.report(fail_issue(f, spans.clone()));
                    None
                }
            };
            self.pens.insert(key, pen);
        }
        let Some(Some(pen)) = self.pens.get(&key).cloned() else {
            return;
        };
        let d = aperture.0;
        let shape = match (pen, path) {
            (Pen::Round(width), DrawPath::Line(from, to)) => {
                ctx.map_point(from, unit).and_then(|from| {
                    Ok(Shape::Stroke {
                        from,
                        to: ctx.map_point(to, unit)?,
                        width,
                    })
                })
            }
            (Pen::Round(width), DrawPath::Arc(arc)) => ctx
                .map_arc(&arc, unit)
                .map(|arc| Shape::ArcStroke { arc, width }),
            (Pen::Rect(corners), DrawPath::Line(from, to)) => ctx
                .map_point(from, unit)
                .and_then(|from| rect_sweep(&corners, from, ctx.map_point(to, unit)?)),
            (Pen::Rect(_), DrawPath::Arc(_)) => {
                return self.report(Issue::new(
                    GeomCode::DrawApertureUnsupported,
                    format!("arc draw with rectangular aperture D{d} is not supported"),
                    spans,
                ));
            }
            (Pen::Unsupported, _) => {
                return self.report(Issue::new(
                    GeomCode::DrawApertureUnsupported,
                    format!(
                        "aperture D{d} cannot draw: only solid circles (and solid rectangles for straight lines) can"
                    ),
                    spans,
                ));
            }
        };
        match shape {
            Ok(shape) => self.push(Item {
                polarity: ctx.polarity(obj.polarity),
                shape,
                origin: Self::origin(obj, top, Some(aperture)),
            }),
            Err(f) => self.report(fail_issue(f, vec![obj.pos])),
        }
    }

    /// region 不应用自身的 LM / LR / LS，只随所在块放置；有效性原样保留。
    fn region(
        &mut self,
        obj: &GraphicsObject,
        contours: &[Contour],
        validity: RegionValidity,
        ctx: &Ctx,
        top: u32,
    ) {
        let unit = self.stream.unit;
        let map_contour = |c: &Contour| -> Result<Contour, GeomFail> {
            let segments = c
                .segments
                .iter()
                .map(|seg| {
                    Ok(match seg {
                        Segment::Line { to } => Segment::Line {
                            to: ctx.map_point(*to, unit)?,
                        },
                        Segment::Arc(arc) => Segment::Arc(ctx.map_arc(arc, unit)?),
                    })
                })
                .collect::<Result<_, GeomFail>>()?;
            Ok(Contour {
                start: ctx.map_point(c.start, unit)?,
                segments,
                pos: c.pos,
            })
        };
        match contours.iter().map(map_contour).collect() {
            Ok(contours) => self.push(Item {
                polarity: ctx.polarity(obj.polarity),
                shape: Shape::Region { contours, validity },
                origin: Self::origin(obj, top, None),
            }),
            Err(f) => self.report(fail_issue(f, vec![obj.pos])),
        }
    }

    fn repeat(&mut self, sr: &StepRepeat, pos: SrcPos, start: usize, ctx: &Ctx) {
        let unit = self.stream.unit;
        let max_items = self.budget.max_items;
        match expand_step_repeat(&mut self.items, start, sr, ctx, unit, max_items) {
            Ok(()) => {}
            Err(RepeatError::Budget) => self.exceeded(pos),
            Err(RepeatError::Fail(f)) => self.report(fail_issue(f, vec![pos])),
        }
    }

    fn finish(self) -> Expanded {
        let path = self.path;
        let mut diagnostics: Vec<Diagnostic> = self
            .issues
            .into_iter()
            .map(|issue| {
                let blocking =
                    matches!(issue.code.severity(), Severity::Error | Severity::Degraded);
                let mut d = Diagnostic::new(issue.code, issue.message);
                for pos in issue.spans {
                    d = d.with_span(pos.to_span(path));
                }
                if blocking {
                    d = d.blocking([format!("layer:{path}/items")]);
                }
                d
            })
            .collect();
        sort_diagnostics(&mut diagnostics);
        assign_ids(&mut diagnostics);
        let blocked: Vec<DiagId> = diagnostics
            .iter()
            .filter(|d| !d.affected_outputs.is_empty())
            .map(|d| d.id.clone())
            .collect();
        let items = if blocked.is_empty() {
            ResultValue::Known(self.items)
        } else {
            ResultValue::Blocked(blocked)
        };
        Expanded { items, diagnostics }
    }
}
