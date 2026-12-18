//! %AM：宏模板解析为 AST（不求值）。所有者：TASK-010
//!
//! - 扩展块的第一个 word 为 `AM<名称>`，其后每个 word 是一条语句（GS §4.5）；
//! - `0` 开头（其后不是数字）为注释原语，内容不保存；`$n=<表达式>` 为赋值；其余为原语
//!   `<code>,<表达式>,...`，code 只接受 1、2、4、5、6、7、20、21、22（2 / 22 / 6 已弃用，
//!   GS §8.2，由调用方另记 gerber_deprecated_command）；
//! - 表达式按 GS §4.5.4.2 递归下降：`+ - x /`、一元正负号与括号；表达式级的一元符号作用于整个
//!   项（`-$1x2` = −($1 × 2)），因子级也接受一元符号；大写 `X` 归一为乘法（Eagle，PITFALLS G8），
//!   每条使用了大写 X 的语句记一次，由调用方报 gerber_syntax_variant；
//! - 不允许空白（GS §3.1）；括号与一元符号的嵌套深度上限为 [`MAX_DEPTH`]；
//! - 运算符链按树高度计费，上限 [`MAX_EXPR_HEIGHT`]，与求值器一致：超限时在构造节点前拒绝，
//!   因此 `1+1+…` 这类超长链不会生成超深的左深树（SEC-001）。

use copperlens_model::aperture::{MacroExpr, MacroStatement, MacroTemplate};
use copperlens_model::decimal::parse_decimal;
use copperlens_model::graphics::SrcPos;

use super::lexer::Word;

/// 表达式嵌套深度上限。
const MAX_DEPTH: u32 = 64;

/// 表达式树高度上限（根节点高度为 1），与 copperlens_geom::expand::ExpandBudget::DEFAULT
/// .max_macro_expr_depth 相同；formats 不依赖 geom，所以这里写字面量。
const MAX_EXPR_HEIGHT: u32 = 64;

/// 合法的原语码。
const PRIMITIVES: [&str; 9] = ["1", "2", "4", "5", "6", "7", "20", "21", "22"];

/// 已弃用的原语码（GS §8.2）。
const DEPRECATED_PRIMITIVES: [u32; 3] = [2, 22, 6];

/// 标准 aperture 模板名，宏不能使用（GS §4.5.1）。
const STANDARD_TEMPLATES: [&str; 4] = ["C", "R", "O", "P"];

/// 一条合法的 %AM。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedAm {
    pub template: MacroTemplate,
    /// 用大写 X 表示乘法的语句位置（每条语句一处）。
    pub uppercase_x: Vec<SrcPos>,
    /// 使用已弃用原语的语句：原语码与位置。
    pub deprecated: Vec<(u32, SrcPos)>,
}

/// 解析一个 %AM 扩展块：`words[0]` 为 `AM<名称>`，pos 为整个扩展块的位置。
/// 不合法时返回原因与出错的位置。
pub(crate) fn parse_am(words: &[Word<'_>], pos: SrcPos) -> Result<ParsedAm, (String, SrcPos)> {
    let (head, body) = words
        .split_first()
        .ok_or_else(|| ("empty macro definition".to_owned(), pos))?;
    let name = head
        .text
        .strip_prefix(b"AM")
        .and_then(|n| std::str::from_utf8(n).ok())
        .filter(|n| valid_name(n))
        .ok_or_else(|| {
            (
                "macro name is missing or not a valid name".to_owned(),
                head.pos,
            )
        })?;
    if STANDARD_TEMPLATES.contains(&name) {
        return Err((
            format!("macro name {name:?} is reserved for a standard aperture"),
            head.pos,
        ));
    }
    if body.is_empty() {
        return Err((format!("macro {name:?} has no statements"), pos));
    }
    let mut parsed = ParsedAm {
        template: MacroTemplate {
            name: name.to_owned(),
            statements: Vec::with_capacity(body.len()),
            pos,
        },
        uppercase_x: Vec::new(),
        deprecated: Vec::new(),
    };
    for word in body {
        let statement = statement(&word.text, word.pos, &mut parsed)
            .map_err(|e| (format!("macro {name:?}: {e}"), word.pos))?;
        parsed.template.statements.push(statement);
    }
    Ok(parsed)
}

/// 宏名：至少一个字符，不含逗号与空白（标准名称的检查由 [`STANDARD_TEMPLATES`] 完成）。
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b',' && b != b'%' && b != b'*')
}

fn statement(text: &[u8], pos: SrcPos, parsed: &mut ParsedAm) -> Result<MacroStatement, String> {
    // 注释原语：`0` 之后不是数字（通常是空格与说明文字，内容可以是任意字节）
    if text.first() == Some(&b'0') && !text.get(1).is_some_and(u8::is_ascii_digit) {
        return Ok(MacroStatement::Comment { pos });
    }
    let text = std::str::from_utf8(text).map_err(|_| "statement is not ASCII".to_owned())?;
    let mut uppercase_x = false;
    let statement = if let Some(assign) = text.strip_prefix('$') {
        let (var, expr) = assign
            .split_once('=')
            .ok_or_else(|| format!("{text:?} is neither a primitive nor $n=expression"))?;
        MacroStatement::Assign {
            var: variable(var)?,
            expr: expression(expr, &mut uppercase_x)?,
            pos,
        }
    } else {
        let mut parts = text.split(',');
        let code_text = parts.next().unwrap_or_default();
        if !PRIMITIVES.contains(&code_text) {
            return Err(format!("unknown primitive code {code_text:?}"));
        }
        let code: u32 = code_text
            .parse()
            .map_err(|_| format!("unknown primitive code {code_text:?}"))?;
        let params = parts
            .map(|p| expression(p, &mut uppercase_x))
            .collect::<Result<Vec<_>, _>>()?;
        if params.is_empty() {
            return Err(format!("primitive {code} has no parameters"));
        }
        if DEPRECATED_PRIMITIVES.contains(&code) {
            parsed.deprecated.push((code, pos));
        }
        MacroStatement::Primitive { code, params, pos }
    };
    if uppercase_x {
        parsed.uppercase_x.push(pos);
    }
    Ok(statement)
}

/// `$n` 中 n 的部分：正整数。
fn variable(digits: &str) -> Result<u32, String> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid macro variable ${digits}"));
    }
    match digits.parse::<u32>() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err(format!("invalid macro variable ${digits}")),
    }
}

/// 解析一个完整的参数 / 赋值表达式。
fn expression(text: &str, uppercase_x: &mut bool) -> Result<MacroExpr, String> {
    let mut parser = Parser {
        text: text.as_bytes(),
        at: 0,
        uppercase_x: false,
    };
    let (expr, _) = parser.expr(0)?;
    if parser.at != parser.text.len() {
        return Err(format!("unexpected character in expression {text:?}"));
    }
    *uppercase_x |= parser.uppercase_x;
    Ok(expr)
}

/// 递归下降解析器：expr = ['+'|'-'] term {('+'|'-') term}；term = factor {('x'|'X'|'/') factor}；
/// factor = '(' expr ')' | '$' n | 无符号十进制数 | ('+'|'-') factor。
/// expr / term / factor 返回 (子树, 子树高度)：Num / Var 为 1，Neg 与二元节点为最高子树 + 1，括号不计高度。
struct Parser<'t> {
    text: &'t [u8],
    at: usize,
    uppercase_x: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn expr(&mut self, depth: u32) -> Result<(MacroExpr, u32), String> {
        let depth = deeper(depth)?;
        let (mut acc, mut height) = match self.peek() {
            Some(b'-') => {
                self.at += 1;
                let (t, h) = self.term(depth)?;
                (MacroExpr::Neg(Box::new(t)), grow(h)?)
            }
            Some(b'+') => {
                self.at += 1;
                self.term(depth)?
            }
            _ => self.term(depth)?,
        };
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.at += 1;
            let (rhs, rhs_height) = self.term(depth)?;
            height = grow(height.max(rhs_height))?;
            let (lhs, rhs) = (Box::new(acc), Box::new(rhs));
            acc = if op == b'+' {
                MacroExpr::Add(lhs, rhs)
            } else {
                MacroExpr::Sub(lhs, rhs)
            };
        }
        Ok((acc, height))
    }

    fn term(&mut self, depth: u32) -> Result<(MacroExpr, u32), String> {
        let (mut acc, mut height) = self.factor(depth)?;
        while let Some(op @ (b'x' | b'X' | b'/')) = self.peek() {
            self.at += 1;
            self.uppercase_x |= op == b'X';
            let (rhs, rhs_height) = self.factor(depth)?;
            height = grow(height.max(rhs_height))?;
            let (lhs, rhs) = (Box::new(acc), Box::new(rhs));
            acc = if op == b'/' {
                MacroExpr::Div(lhs, rhs)
            } else {
                MacroExpr::Mul(lhs, rhs)
            };
        }
        Ok((acc, height))
    }

    fn factor(&mut self, depth: u32) -> Result<(MacroExpr, u32), String> {
        match self.peek() {
            Some(b'(') => {
                self.at += 1;
                let inner = self.expr(depth)?;
                if self.peek() != Some(b')') {
                    return Err("unbalanced parenthesis in expression".to_owned());
                }
                self.at += 1;
                Ok(inner)
            }
            Some(b'$') => {
                self.at += 1;
                let digits = self.run(|b| b.is_ascii_digit());
                Ok((MacroExpr::Var(variable(digits)?), 1))
            }
            Some(b'-') => {
                self.at += 1;
                let (f, h) = self.factor(deeper(depth)?)?;
                Ok((MacroExpr::Neg(Box::new(f)), grow(h)?))
            }
            Some(b'+') => {
                self.at += 1;
                self.factor(deeper(depth)?)
            }
            Some(b) if b.is_ascii_digit() || b == b'.' => {
                let number = self.run(|b| b.is_ascii_digit() || b == b'.');
                parse_decimal(number)
                    .map(|d| (MacroExpr::Num(d), 1))
                    .map_err(|_| format!("invalid number {number:?} in expression"))
            }
            Some(b) => Err(format!(
                "unexpected character {:?} in expression",
                char::from(b)
            )),
            None => Err("expression ends early".to_owned()),
        }
    }

    /// 读取满足条件的最长前缀（只含 ASCII）。
    fn run(&mut self, pred: impl Fn(u8) -> bool) -> &str {
        let start = self.at;
        while self.peek().is_some_and(&pred) {
            self.at += 1;
        }
        // 只前进过 ASCII 字节，切片位于字符边界
        std::str::from_utf8(&self.text[start..self.at]).unwrap_or_default()
    }
}

/// 以高度为 height 的最高子树构造一个新节点：返回新节点的高度，超过 [`MAX_EXPR_HEIGHT`] 时拒绝。
fn grow(height: u32) -> Result<u32, String> {
    if height >= MAX_EXPR_HEIGHT {
        return Err(format!(
            "expression nested deeper than {MAX_EXPR_HEIGHT} levels"
        ));
    }
    Ok(height + 1)
}

fn deeper(depth: u32) -> Result<u32, String> {
    if depth >= MAX_DEPTH {
        return Err(format!("expression nested deeper than {MAX_DEPTH} levels"));
    }
    Ok(depth + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use copperlens_model::decimal::Decimal;
    use std::borrow::Cow;

    fn pos(byte_start: u64) -> SrcPos {
        SrcPos {
            byte_start,
            byte_end: byte_start + 1,
            line: 1,
            col: 1,
        }
    }

    fn am(statements: &[&str]) -> Result<ParsedAm, (String, SrcPos)> {
        let words: Vec<Word<'_>> = statements
            .iter()
            .enumerate()
            .map(|(i, s)| Word {
                text: Cow::Borrowed(s.as_bytes()),
                pos: pos(i as u64),
                terminated: true,
            })
            .collect();
        parse_am(&words, pos(0))
    }

    fn num(mantissa: i128, scale: u32) -> Box<MacroExpr> {
        Box::new(MacroExpr::Num(Decimal { mantissa, scale }))
    }

    #[test]
    fn eagle_uppercase_x_is_multiplication() {
        let parsed = am(&["AMOC8", "5,1,8,0,0,1.08239X$1,22.5"]).expect("macro");
        let MacroStatement::Primitive { code, params, .. } = &parsed.template.statements[0] else {
            panic!("primitive")
        };
        assert_eq!(*code, 5);
        assert_eq!(
            params[4],
            MacroExpr::Mul(num(108_239, 5), Box::new(MacroExpr::Var(1)))
        );
        assert_eq!(parsed.uppercase_x.len(), 1);
    }

    #[test]
    fn comments_assignments_and_precedence() {
        let parsed = am(&[
            "AMBox",
            "0 box with rounded corners",
            "$4=-$1x2+($2-1)/3",
            "1,1,$1+$1,0,0",
        ])
        .expect("macro");
        let s = &parsed.template.statements;
        assert!(matches!(s[0], MacroStatement::Comment { .. }));
        let MacroStatement::Assign { var: 4, expr, .. } = &s[1] else {
            panic!("assign")
        };
        let neg = MacroExpr::Neg(Box::new(MacroExpr::Mul(
            Box::new(MacroExpr::Var(1)),
            num(2, 0),
        )));
        let div = MacroExpr::Div(
            Box::new(MacroExpr::Sub(Box::new(MacroExpr::Var(2)), num(1, 0))),
            num(3, 0),
        );
        assert_eq!(*expr, MacroExpr::Add(Box::new(neg), Box::new(div)));
        let MacroStatement::Primitive { params, .. } = &s[2] else {
            panic!("primitive")
        };
        assert_eq!(
            params[1],
            MacroExpr::Add(Box::new(MacroExpr::Var(1)), Box::new(MacroExpr::Var(1)))
        );
        assert!(parsed.uppercase_x.is_empty());
    }

    #[test]
    fn invalid_macros_are_rejected() {
        for body in [
            &["AMBad", "3,1,2"][..],
            &["AMBad", "1,1,$0,0,0"],
            &["AMBad", "1,1,(1,0,0"],
            &["AMBad", "1,1, 1,0,0"],
            &["AMBad", "$1"],
            &["AMBad", "1"],
            &["AMBad"],
            &["AMC", "1,1,1,0,0"],
            &["AM", "1,1,1,0,0"],
        ] {
            assert!(am(body).is_err(), "{body:?} should be rejected");
        }
        let deep = format!("1,1,{}1{},0,0", "(".repeat(80), ")".repeat(80));
        assert!(am(&["AMDeep", &deep]).is_err());
        let chain = format!("1,1,1{},0,0", "+1".repeat(64));
        let (reason, _) = am(&["AMChain", &chain]).expect_err("height 65 chain");
        assert!(reason.contains("deeper than 64"), "{reason}");
        let deprecated = am(&["AMOld", "22,1,6.8,1.2,0,0,0"]).expect("macro");
        assert_eq!(deprecated.deprecated, [(22, pos(1))]);
    }
}
