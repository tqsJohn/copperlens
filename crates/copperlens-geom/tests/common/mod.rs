//! 测试用 GraphicsStream 构造器：手写 flash / line / arc / region / SR / 块 / 宏，不依赖 Gerber
//! 解析器。坐标一律是 nm 整数；光圈参数、SR 步长与变换是文件单位下的十进制文本。

use std::collections::BTreeMap;

use copperlens_geom::expand::{expand_layer, ExpandBudget, Expanded, Item};
use copperlens_model::aperture::{
    ApertureDef, ApertureEntry, ApertureHole, MacroExpr, MacroStatement, MacroTemplate,
};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::decimal::{parse_decimal, Decimal, LengthUnit};
use copperlens_model::graphics::{
    ApertureTransform, Arc, ArcDir, Contour, DCode, GraphicsObject, GraphicsStream, Mirror,
    ObjectKind, Polarity, RegionValidity, Segment, SrcPos, StepRepeat,
};
use copperlens_model::nm::{Nm, Point};

/// 诊断 span 用的层 path。
pub const PATH: &str = "test.gbr";

pub fn dec(text: &str) -> Decimal {
    parse_decimal(text).unwrap_or_else(|e| panic!("bad decimal {text:?}: {e}"))
}

pub fn pt(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

pub fn circle(diameter: &str, hole: Option<&str>) -> ApertureDef {
    ApertureDef::Circle {
        diameter: dec(diameter),
        hole: hole.map(|d| ApertureHole::Round { diameter: dec(d) }),
    }
}

pub fn rect(x: &str, y: &str, hole: Option<(&str, &str)>) -> ApertureDef {
    ApertureDef::Rect {
        x: dec(x),
        y: dec(y),
        hole: hole.map(|(hx, hy)| ApertureHole::Rect {
            x: dec(hx),
            y: dec(hy),
        }),
    }
}

/// 宏 aperture：模板名与实参。
pub fn macro_ap(name: &str, params: &[&str]) -> ApertureDef {
    ApertureDef::Macro {
        name: name.to_owned(),
        params: params.iter().map(|p| dec(p)).collect(),
    }
}

/// 正在构造的对象列表：顶层、块定义或 SR 体。
enum Open {
    Top,
    Block(u32),
    Repeat(u32, u32, Decimal, Decimal),
}

/// 按 Gerber 的语句顺序构造一个层：LP / LM / LR / LS 是模态状态，AB / SR 用 begin / end 包围。
pub struct Layer {
    unit: LengthUnit,
    apertures: BTreeMap<DCode, ApertureEntry>,
    macros: BTreeMap<String, MacroTemplate>,
    open: Vec<(Open, Vec<GraphicsObject>)>,
    polarity: Polarity,
    transform: ApertureTransform,
    next_pos: u64,
}

impl Layer {
    pub fn new(unit: LengthUnit) -> Layer {
        Layer {
            unit,
            apertures: BTreeMap::new(),
            macros: BTreeMap::new(),
            open: vec![(Open::Top, Vec::new())],
            polarity: Polarity::Dark,
            transform: ApertureTransform::IDENTITY,
            next_pos: 0,
        }
    }

    /// 每个对象 / 定义一个不同的源位置（byte_start 递增）。
    fn pos(&mut self) -> SrcPos {
        self.next_pos += 10;
        SrcPos {
            byte_start: self.next_pos,
            byte_end: self.next_pos + 5,
            line: u32::try_from(self.next_pos / 10).unwrap(),
            col: 1,
        }
    }

    /// %ADDnn…*%
    pub fn ad(&mut self, d: u32, def: ApertureDef) {
        let pos = self.pos();
        let entry = ApertureEntry {
            def,
            attrs: AttrSetId::EMPTY,
            pos,
        };
        self.apertures.insert(DCode(d), entry);
    }

    /// %AM<name>*<body>%，body 为以 `*` 分隔的语句（不含末尾的 `%`）。
    pub fn am(&mut self, name: &str, body: &str) {
        let pos = self.pos();
        let statements = body
            .split('*')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let pos = self.pos();
                parse_statement(s, pos)
            })
            .collect();
        let template = MacroTemplate {
            name: name.to_owned(),
            statements,
            pos,
        };
        self.macros.insert(name.to_owned(), template);
    }

    pub fn lp(&mut self, polarity: Polarity) {
        self.polarity = polarity;
    }

    /// %LM / %LR / %LS（mirror、旋转角度、缩放）。
    pub fn transform(&mut self, mirror: Mirror, rotation_deg: &str, scale: &str) {
        self.transform = ApertureTransform {
            mirror,
            rotation_deg: dec(rotation_deg),
            scale: dec(scale),
        };
    }

    fn object(&mut self, kind: ObjectKind) {
        let pos = self.pos();
        let object = GraphicsObject {
            kind,
            polarity: self.polarity,
            transform: self.transform,
            attrs: AttrSetId::EMPTY,
            pos,
        };
        self.open.last_mut().unwrap().1.push(object);
    }

    pub fn flash(&mut self, d: u32, x: i64, y: i64) {
        self.object(ObjectKind::Flash {
            aperture: DCode(d),
            at: pt(x, y),
        });
    }

    pub fn line(&mut self, d: u32, from: Point, to: Point) {
        self.object(ObjectKind::Line {
            aperture: DCode(d),
            from,
            to,
        });
    }

    pub fn arc(&mut self, d: u32, arc: Arc) {
        self.object(ObjectKind::ArcDraw {
            aperture: DCode(d),
            arc,
        });
    }

    /// 由直线段组成的闭合 region。
    pub fn region(&mut self, points: &[Point]) {
        let pos = self.pos();
        let contour = Contour {
            start: points[0],
            segments: points[1..]
                .iter()
                .chain(&points[..1])
                .map(|p| Segment::Line { to: *p })
                .collect(),
            pos,
        };
        self.object(ObjectKind::Region {
            contours: vec![contour],
            validity: RegionValidity::Valid,
        });
    }

    /// %ABDnn*% … %AB*%
    pub fn begin_block(&mut self, d: u32) {
        self.open.push((Open::Block(d), Vec::new()));
    }

    /// %SRXnxYnyIiJj*% … %SR*%
    pub fn begin_sr(&mut self, nx: u32, ny: u32, i: &str, j: &str) {
        self.open
            .push((Open::Repeat(nx, ny, dec(i), dec(j)), Vec::new()));
    }

    /// 结束最近的 begin_block / begin_sr。
    pub fn end(&mut self) {
        let (open, objects) = self.open.pop().unwrap();
        match open {
            Open::Top => panic!("end without begin"),
            Open::Block(d) => self.ad(d, ApertureDef::Block { objects }),
            Open::Repeat(nx, ny, step_x, step_y) => {
                self.object(ObjectKind::StepRepeat(StepRepeat {
                    nx,
                    ny,
                    step_x,
                    step_y,
                    objects,
                }))
            }
        }
    }

    pub fn build(mut self) -> GraphicsStream {
        assert_eq!(self.open.len(), 1, "unclosed block or SR");
        let (_, objects) = self.open.pop().unwrap();
        GraphicsStream {
            unit: self.unit,
            apertures: self.apertures,
            macros: self.macros,
            objects,
        }
    }
}

pub fn arc(start: Point, end: Point, center: Point, dir: ArcDir) -> Arc {
    Arc {
        start,
        end,
        center,
        dir,
        full_circle: start == end,
    }
}

/// 用默认预算展开。
pub fn expand(stream: &GraphicsStream) -> Expanded {
    expand_layer(PATH, stream, &ExpandBudget::DEFAULT)
}

/// 未被阻断的图元；被阻断时 panic 并打印诊断。
pub fn known(expanded: &Expanded) -> &[Item] {
    match expanded.items.known() {
        Some(items) => items,
        None => panic!("items blocked: {:#?}", expanded.diagnostics),
    }
}

/// 全部诊断的 code。
pub fn codes(expanded: &Expanded) -> Vec<&'static str> {
    expanded
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

/// 宏语句：`0 …` 注释、`$n=expr` 赋值或 `code,expr,…` 原语。
fn parse_statement(text: &str, pos: SrcPos) -> MacroStatement {
    if text == "0" || text.starts_with("0 ") {
        return MacroStatement::Comment { pos };
    }
    if let Some(assign) = text.strip_prefix('$') {
        let (var, expr) = assign.split_once('=').expect("assignment");
        return MacroStatement::Assign {
            var: var.parse().expect("variable number"),
            expr: parse_expr(expr),
            pos,
        };
    }
    let mut fields = text.split(',');
    let code = fields
        .next()
        .unwrap()
        .trim()
        .parse()
        .expect("primitive code");
    MacroStatement::Primitive {
        code,
        params: fields.map(parse_expr).collect(),
        pos,
    }
}

/// 宏表达式：+ − x X / 一元正负号、括号、$n 与十进制数。
fn parse_expr(text: &str) -> MacroExpr {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut parser = ExprParser { chars, at: 0 };
    let expr = parser.sum();
    assert_eq!(parser.at, parser.chars.len(), "trailing input in {text:?}");
    expr
}

struct ExprParser {
    chars: Vec<char>,
    at: usize,
}

impl ExprParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn sum(&mut self) -> MacroExpr {
        let mut left = self.product();
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.at += 1;
            let right = Box::new(self.product());
            left = if op == '+' {
                MacroExpr::Add(Box::new(left), right)
            } else {
                MacroExpr::Sub(Box::new(left), right)
            };
        }
        left
    }

    fn product(&mut self) -> MacroExpr {
        let mut left = self.unary();
        while let Some(op @ ('x' | 'X' | '/')) = self.peek() {
            self.at += 1;
            let right = Box::new(self.unary());
            left = if op == '/' {
                MacroExpr::Div(Box::new(left), right)
            } else {
                MacroExpr::Mul(Box::new(left), right)
            };
        }
        left
    }

    fn unary(&mut self) -> MacroExpr {
        match self.peek() {
            Some('+') => {
                self.at += 1;
                self.unary()
            }
            Some('-') => {
                self.at += 1;
                MacroExpr::Neg(Box::new(self.unary()))
            }
            Some('(') => {
                self.at += 1;
                let inner = self.sum();
                assert_eq!(self.peek(), Some(')'));
                self.at += 1;
                inner
            }
            Some('$') => {
                self.at += 1;
                MacroExpr::Var(self.digits().parse().unwrap())
            }
            _ => MacroExpr::Num(dec(&self.digits())),
        }
    }

    fn digits(&mut self) -> String {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }
}

/// 每个测试二进制都会编译本模块：这个测试用到全部辅助函数，使其在任何二进制中都不是死代码。
#[test]
fn builder_helpers_round_trip() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    layer.ad(11, rect("0.2", "0.1", Some(("0.05", "0.05"))));
    layer.am("M", "0 comment*$2=($1+0.5)x-2/4*1,1,-$2X1,0,0*");
    layer.ad(12, macro_ap("M", &["1.5"]));
    layer.lp(Polarity::Clear);
    layer.transform(Mirror::None, "0", "1");
    layer.begin_block(13);
    layer.flash(10, 0, 0);
    layer.end();
    layer.begin_sr(1, 1, "1", "1");
    layer.line(10, pt(0, 0), pt(1, 0));
    layer.arc(10, arc(pt(1, 0), pt(1, 0), pt(0, 0), ArcDir::Ccw));
    layer.region(&[pt(0, 0), pt(1, 0), pt(0, 1)]);
    layer.end();
    layer.flash(12, 0, 0);
    layer.flash(13, 0, 0);
    let stream = layer.build();
    assert_eq!(stream.objects.len(), 3);
    assert_eq!(stream.apertures.len(), 4);
    // $2 = (1.5 + 0.5) × −2 / 4 = −1
    let MacroStatement::Assign { var: 2, .. } = &stream.macros["M"].statements[1] else {
        panic!("assignment expected");
    };
    let expanded = expand(&stream);
    assert_eq!(known(&expanded).len(), 5);
    assert!(codes(&expanded).is_empty());
}
