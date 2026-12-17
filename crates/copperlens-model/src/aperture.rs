//! aperture 定义与 macro 求值结果。所有者：TASK-009
//!
//! L2 只保存 aperture 定义与宏模板的 AST：参数为文件单位下的精确 Decimal，宏表达式不求值
//! （Eagle 宏中的大写 X 已由解析器归一为 [`MacroExpr::Mul`]），求值与展开属于 L3。

use crate::attrs::AttrSetId;
use crate::decimal::Decimal;
use crate::graphics::{GraphicsObject, SrcPos};

/// 标准光圈中的孔。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApertureHole {
    Round {
        diameter: Decimal,
    },
    /// 矩形孔（规范已弃用）。
    Rect {
        x: Decimal,
        y: Decimal,
    },
}

/// aperture 定义（%AD 与 %AB）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApertureDef {
    Circle {
        diameter: Decimal,
        hole: Option<ApertureHole>,
    },
    Rect {
        x: Decimal,
        y: Decimal,
        hole: Option<ApertureHole>,
    },
    Obround {
        x: Decimal,
        y: Decimal,
        hole: Option<ApertureHole>,
    },
    Polygon {
        outer_diameter: Decimal,
        vertices: u32,
        rotation_deg: Decimal,
        hole: Option<ApertureHole>,
    },
    /// 宏 aperture：模板名与实参（$1、$2…）。
    Macro { name: String, params: Vec<Decimal> },
    /// 块 aperture（%AB）：块内对象嵌套保存。
    Block { objects: Vec<GraphicsObject> },
}

/// aperture 字典中的一项：定义、AD / AB 执行时快照的属性集与定义位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApertureEntry {
    pub def: ApertureDef,
    pub attrs: AttrSetId,
    pub pos: SrcPos,
}

/// 宏表达式 AST。
///
/// Drop 为迭代实现，任意深度都不会因释放而爆栈。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroExpr {
    Num(Decimal),
    /// 变量 $n。
    Var(u32),
    Neg(Box<MacroExpr>),
    Add(Box<MacroExpr>, Box<MacroExpr>),
    Sub(Box<MacroExpr>, Box<MacroExpr>),
    Mul(Box<MacroExpr>, Box<MacroExpr>),
    Div(Box<MacroExpr>, Box<MacroExpr>),
}

impl Drop for MacroExpr {
    fn drop(&mut self) {
        let mut stack = Vec::new();
        take_children(self, &mut stack);
        while let Some(mut e) = stack.pop() {
            take_children(&mut e, &mut stack);
        }
    }
}

/// 把 e 的非叶子子节点换成叶子后移入 out；叶子不含 Box，原地释放不会递归。
fn take_children(e: &mut MacroExpr, out: &mut Vec<MacroExpr>) {
    let mut take = |child: &mut Box<MacroExpr>| {
        if !matches!(**child, MacroExpr::Num(_) | MacroExpr::Var(_)) {
            out.push(std::mem::replace(&mut **child, MacroExpr::Var(0)));
        }
    };
    match e {
        MacroExpr::Num(_) | MacroExpr::Var(_) => {}
        MacroExpr::Neg(a) => take(a),
        MacroExpr::Add(a, b)
        | MacroExpr::Sub(a, b)
        | MacroExpr::Mul(a, b)
        | MacroExpr::Div(a, b) => {
            take(a);
            take(b);
        }
    }
}

/// 宏模板中的一条语句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroStatement {
    /// 0 号注释原语。
    Comment { pos: SrcPos },
    /// $n = 表达式。
    Assign {
        var: u32,
        expr: MacroExpr,
        pos: SrcPos,
    },
    /// 原语：编号与参数表达式。
    Primitive {
        code: u32,
        params: Vec<MacroExpr>,
        pos: SrcPos,
    },
}

/// 宏模板（%AM）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroTemplate {
    pub name: String,
    pub statements: Vec<MacroStatement>,
    pub pos: SrcPos,
}
