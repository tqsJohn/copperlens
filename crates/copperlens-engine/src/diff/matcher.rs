//! 对象匹配：按 X2 键或精确几何匹配两侧对象，无法一对一的对象成为歧义组。所有者：TASK-009

use copperlens_model::diag::Diagnostic;
use copperlens_model::graphics::GerberDoc;
use copperlens_model::nm::Point;

use super::objects::MatchObject;

/// 匹配层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    X2,
    Geometry,
}

/// 坐标的最小可表示步长：unit_nm / 10^dec_digits；Exact 为 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lsb {
    Known { unit_nm: i64, dec_digits: u8 },
    Exact,
}

/// 匹配容差（nm）。
pub fn match_tolerance_nm(old: Lsb, new: Lsb) -> Option<i64> {
    let _ = (old, new);
    todo!()
}

/// Gerber 层的 LSB。
pub fn gerber_lsb(doc: &GerberDoc) -> Option<Lsb> {
    let _ = doc;
    todo!()
}

/// 两个 LSB 中较大者。
pub fn lsb_max(a: Lsb, b: Lsb) -> Option<Lsb> {
    let _ = (a, b);
    todo!()
}

/// 一个层对的匹配输入。
#[derive(Debug, Clone, Copy)]
pub struct MatchInput<'a> {
    pub old: &'a [MatchObject],
    pub new: &'a [MatchObject],
    pub tol_nm: i64,
    pub align: Point,
    pub old_path: &'a str,
    pub new_path: &'a str,
}

/// 一对匹配上的对象（下标分别指向 MatchInput.old / new）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matched {
    pub old: usize,
    pub new: usize,
    pub tier: Tier,
}

/// 一个歧义组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousGroup {
    pub tier: Tier,
    pub key: Vec<u8>,
    pub old: Vec<usize>,
    pub new: Vec<usize>,
}

/// 一个层对的匹配结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchOutcome {
    pub tier: Tier,
    pub matched: Vec<Matched>,
    pub removed: Vec<(usize, Tier)>,
    pub added: Vec<(usize, Tier)>,
    pub ambiguous: Vec<AmbiguousGroup>,
    pub diagnostics: Vec<Diagnostic>,
}

/// 匹配一个层对。
pub fn match_objects(input: &MatchInput) -> Result<MatchOutcome, Diagnostic> {
    let _ = input;
    todo!()
}
