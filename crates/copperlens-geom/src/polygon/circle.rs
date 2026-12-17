//! 实心圆：内接整圆多边形。所有者：TASK-013

use super::{proper, GeomError, Piece, ScaledPoint, Tally};
use crate::flatten::{convex_arc_vertices, ArcSpan};

/// 直径 diameter（缩放单位）的实心圆 → 逆时针内接多边形（convex_arc_vertices 整圈，半径 ⌊d/2⌋）。
///
/// sliver = (实际弦高上界 + 半径取整余量) × 周长上界，均向上取整；直径 ≤ 0 时为空。
pub(super) fn circle(
    center: ScaledPoint,
    diameter: i64,
    tally: &mut Tally,
) -> Result<Piece, GeomError> {
    if diameter <= 0 {
        return Ok(Piece::default());
    }
    let radius = diameter / 2;
    let slack = u128::from(diameter % 2 != 0);
    let ring =
        convex_arc_vertices(center, radius, ArcSpan::FullCircle).ok_or(GeomError::Overflow)?;
    tally.note(&ring.order);
    let inner = ring.sliver(slack).ok_or(GeomError::Overflow)?;
    Ok(Piece {
        contours: proper(ring.vertices),
        inner,
        outer: 0,
    })
}
