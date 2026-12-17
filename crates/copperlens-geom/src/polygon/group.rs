//! Group（宏、带孔光圈）：部件在局部坐标逐个多边形化并按顺序合成。所有者：TASK-013

use super::{shape_piece, GeomError, Piece, Tally};
use crate::boolean::{overlay_contours, shape_contours, BoolOp, Fill};
use crate::expand::{Exposure, Shape};

/// 部件逐个多边形化（局部坐标，相对 at），按部件顺序合成：连续同一 exposure 的部件为一个 run，
/// On run → Union(累积, run)，Off run → Difference(累积, run)（累积为空时跳过），都用 NonZero。
///
/// 误差按 exposure 记号（极性由使用方再乘）：On 部件的 inner / outer 原样计入；Off 部件挖去的是
/// ⊆ 真实部件的多边形，挖得少 → 结果偏大，所以 Off 部件的 inner 计入 outer、outer 计入 inner。
pub(crate) fn compose_local(
    parts: &[(Exposure, Shape)],
    tally: &mut Tally,
) -> Result<Piece, GeomError> {
    let mut acc = Vec::new();
    let (mut inner, mut outer) = (0u128, 0u128);
    for run in parts.chunk_by(|a, b| a.0 == b.0) {
        let exposure = run[0].0;
        let mut clip = Vec::new();
        for (_, shape) in run {
            let piece = shape_piece(shape, tally)?;
            let (i, o) = match exposure {
                Exposure::On => (piece.inner, piece.outer),
                Exposure::Off => (piece.outer, piece.inner),
            };
            inner = inner.saturating_add(i);
            outer = outer.saturating_add(o);
            clip.extend(piece.contours);
        }
        let op = match exposure {
            Exposure::On => BoolOp::Union,
            Exposure::Off if acc.is_empty() => continue,
            Exposure::Off => BoolOp::Difference,
        };
        acc = shape_contours(overlay_contours(acc, clip, op, Fill::NonZero, tally)?);
    }
    Ok(Piece {
        contours: acc,
        inner,
        outer,
    })
}
