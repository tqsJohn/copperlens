//! 圆弧 stroke：两端内接圆 + 环形扇区（外弧内接、内弧外切）。所有者：TASK-013

use copperlens_model::graphics::{Arc, ArcDir};
use copperlens_model::nm::Nm;

use super::{
    circle, proper, rel, scale, scale_point, stroke, GeomError, Piece, ScaledPoint, Tally,
};
use crate::flatten::{
    ceil_sqrt, concave_arc_vertices, convex_arc_vertices, norm2, ArcSpan, ArcVertices,
};

/// 圆光圈画的圆弧，宽 width；width ≤ 0 时计入 zero_width_strokes 并返回空。
///
/// 真实形状 = 环形扇区（半径 r ± w/2，扫角内）∪ 两端点处半径 w/2 的圆盘。多边形 = 两端内接圆 ∪
/// 按 ≤ 90° 切开的环形扇区块：外弧内接于半径 ⌊r_min⌋ + ⌊w/2⌋ 的圆，内弧外切于半径
/// ⌈r_max⌉ − ⌊w/2⌋ 的圆（r_min / r_max 为起止点半径的较小 / 较大者，二者不等时条带按差值放宽），
/// 扇区两端的端边连接端点 ± ⌊w/2⌋ 倍的径向单位向量（朝端点截断，落在端帽圆盘内）。w ≥ 2r 时内弧
/// 退化为圆心点；内、外顶点链不能分开（线宽小于两侧弦高之和）时丢弃扇区，整块计入 sliver。
/// 整圆为圆环：外轮廓逆时针、内轮廓（孔）顺时针。圆心与端点重合时按直线、非整圆且起止点相同时
/// 按端点处的圆处理。
pub(super) fn arc_stroke(arc: &Arc, width: Nm, tally: &mut Tally) -> Result<Piece, GeomError> {
    if width.0 <= 0 {
        tally.zero_width_strokes += 1;
        return Ok(Piece::default());
    }
    let w = scale(width)?;
    let (s, e, c) = (
        scale_point(arc.start)?,
        scale_point(arc.end)?,
        scale_point(arc.center)?,
    );
    if s == c || e == c {
        return stroke::capsule(s, e, w, tally);
    }
    if s == e && !arc.full_circle {
        return circle::circle(s, w, tally);
    }
    let (Some(rho2_s), Some(rho2_e)) = (norm2(rel(c, s)), norm2(rel(c, e))) else {
        return Err(GeomError::Overflow);
    };
    let to_i64 = |v: u128| i64::try_from(v).map_err(|_| GeomError::Overflow);
    let r_lo = to_i64(rho2_s.min(rho2_e).isqrt())?;
    let r_hi = to_i64(ceil_sqrt(rho2_s.max(rho2_e)))?;
    let h = w / 2;
    let band = Band {
        center: c,
        outer_r: r_lo.checked_add(h).ok_or(GeomError::Overflow)?,
        inner_r: r_hi - h,
        // 真实外半径 ≤ outer_r + slack，真实内半径 ≥ inner_r − slack
        slack: r_hi.abs_diff(r_lo) as u128 + u128::from(w % 2 != 0),
        width: w,
    };
    if arc.full_circle {
        band.annulus(tally)
    } else {
        let ends = Ends {
            start: s,
            end: e,
            start_offset: radial(rel(c, s), rho2_s, h).ok_or(GeomError::Overflow)?,
            end_offset: radial(rel(c, e), rho2_e, h).ok_or(GeomError::Overflow)?,
        };
        band.sector(arc, &ends, tally)
    }
}

/// 环形条带的几何参数（缩放坐标）。
struct Band {
    center: ScaledPoint,
    /// 外弧内接半径。
    outer_r: i64,
    /// 内弧外切半径（≤ 0 时内弧退化为圆心点）。
    inner_r: i64,
    /// 真实半径与 outer_r / inner_r 之差的上界。
    slack: u128,
    width: i64,
}

/// 圆弧 stroke 的两端点与端边的半宽偏移。
struct Ends {
    start: ScaledPoint,
    end: ScaledPoint,
    start_offset: (i64, i64),
    end_offset: (i64, i64),
}

impl Band {
    /// 整圆：圆环（inner_r ≤ 0 时为圆盘）。
    fn annulus(&self, tally: &mut Tally) -> Result<Piece, GeomError> {
        let outer = convex_arc_vertices(self.center, self.outer_r, ArcSpan::FullCircle)
            .ok_or(GeomError::Overflow)?;
        tally.note(&outer.order);
        let outer_sliver = outer.sliver(self.slack).ok_or(GeomError::Overflow)?;
        if self.inner_r <= 0 {
            return Ok(Piece {
                contours: proper(outer.vertices),
                inner: outer_sliver,
                outer: 0,
            });
        }
        let mut hole = concave_arc_vertices(self.center, self.inner_r, ArcSpan::FullCircle)
            .ok_or(GeomError::Overflow)?;
        tally.note(&hole.order);
        if !self.separated(&outer, &hole) {
            return Ok(Piece {
                contours: Vec::new(),
                inner: self.dropped(&outer).ok_or(GeomError::Overflow)?,
                outer: 0,
            });
        }
        let inner = hole
            .sliver(self.slack)
            .and_then(|s| s.checked_add(outer_sliver))
            .ok_or(GeomError::Overflow)?;
        hole.vertices.reverse();
        Ok(Piece {
            contours: vec![outer.vertices, hole.vertices],
            inner,
            outer: 0,
        })
    }

    /// 非整圆：两端内接圆 + 按 ≤ 90° 切开的环形扇区块（均为逆时针）。
    fn sector(&self, arc: &Arc, ends: &Ends, tally: &mut Tally) -> Result<Piece, GeomError> {
        let overflow = || GeomError::Overflow;
        let cap_start = circle::circle(ends.start, self.width, tally)?;
        let cap_end = circle::circle(ends.end, self.width, tally)?;
        let outer_span = ArcSpan::Arc {
            arc,
            from: shift(ends.start, ends.start_offset, 1).ok_or_else(overflow)?,
            to: shift(ends.end, ends.end_offset, 1).ok_or_else(overflow)?,
        };
        let outer =
            convex_arc_vertices(self.center, self.outer_r, outer_span).ok_or_else(overflow)?;
        tally.note(&outer.order);
        let mut inner = cap_start
            .inner
            .checked_add(cap_end.inner)
            .ok_or_else(overflow)?;
        let mut contours = Vec::new();
        let chain = if self.inner_r > 0 {
            let inner_span = ArcSpan::Arc {
                arc,
                from: shift(ends.start, ends.start_offset, -1).ok_or_else(overflow)?,
                to: shift(ends.end, ends.end_offset, -1).ok_or_else(overflow)?,
            };
            let chain =
                concave_arc_vertices(self.center, self.inner_r, inner_span).ok_or_else(overflow)?;
            tally.note(&chain.order);
            Some(chain)
        } else {
            None
        };
        match &chain {
            Some(chain) if !self.separated(&outer, chain) => {
                inner = self
                    .dropped(&outer)
                    .and_then(|d| d.checked_add(inner))
                    .ok_or_else(overflow)?;
            }
            _ => {
                // 端边与真实径向线的横向偏差 < √2（朝端点截断），每端条带 ≤ 2 × 端边长度上界
                let end_len = match chain {
                    Some(_) => u128::try_from(self.width).ok(),
                    None => u128::try_from(self.outer_r)
                        .ok()
                        .and_then(|r| r.checked_add(self.slack)),
                };
                let band = outer
                    .sliver(self.slack)
                    .zip(chain.as_ref().map_or(Some(0), |c| c.sliver(self.slack)))
                    .and_then(|(o, i)| o.checked_add(i))
                    .zip(end_len.and_then(|l| l.checked_add(2)?.checked_mul(4)))
                    .and_then(|(b, e)| b.checked_add(e))
                    .ok_or_else(overflow)?;
                inner = inner.checked_add(band).ok_or_else(overflow)?;
                let cw = arc.dir == ArcDir::Cw;
                for mut piece in pieces(&outer, chain.as_ref(), self.center) {
                    if cw {
                        piece.reverse();
                    }
                    contours.extend(proper(piece));
                }
            }
        }
        contours.extend(cap_start.contours);
        contours.extend(cap_end.contours);
        Ok(Piece {
            contours,
            inner,
            outer: 0,
        })
    }

    /// 内顶点链整个落在外顶点链各边所在直线的内侧：内链最大半径 < 外链各边到圆心距离的下界。
    fn separated(&self, outer: &ArcVertices, inner: &ArcVertices) -> bool {
        let d_min = u128::try_from(self.outer_r)
            .unwrap_or(0)
            .saturating_sub(outer.sagitta_upper);
        let rho_max = u128::try_from(self.inner_r)
            .unwrap_or(0)
            .saturating_add(inner.sagitta_upper);
        rho_max < d_min
    }

    /// 丢弃整个环形条带时的面积上界：真实条带宽 ≤ outer_r − inner_r + 2·slack，外半径处的弧长
    /// ≤ arc_len_upper + 7·slack。
    fn dropped(&self, outer: &ArcVertices) -> Option<u128> {
        let width = u128::try_from(self.outer_r - self.inner_r.max(0))
            .ok()?
            .checked_add(self.slack.checked_mul(2)?)?;
        width.checked_mul(
            outer
                .arc_len_upper
                .checked_add(self.slack.checked_mul(7)?)?,
        )
    }
}

/// 端点 + sign × 偏移。
fn shift(p: ScaledPoint, d: (i64, i64), sign: i64) -> Option<ScaledPoint> {
    Some(ScaledPoint {
        x: p.x.checked_add(d.0.checked_mul(sign)?)?,
        y: p.y.checked_add(d.1.checked_mul(sign)?)?,
    })
}

/// h × (p − c) / ⌈|p − c|⌉ 朝 0 截断：长度 ≤ h，方向与径向线的偏差 < √2。
fn radial(p: (i128, i128), rho2: u128, h: i64) -> Option<(i64, i64)> {
    let len = i128::try_from(ceil_sqrt(rho2)).ok()?;
    if len == 0 {
        return None;
    }
    let h = i128::from(h);
    Some((
        i64::try_from(p.0.checked_mul(h)? / len).ok()?,
        i64::try_from(p.1.checked_mul(h)? / len).ok()?,
    ))
}

/// 环形扇区按 ≤ 90° 切成的块：切点取粗网格（内链；扇形时为外链）上每第 N/4 个网格方向，
/// 外链的网格更细（半径更大），一定也含这些方向。每块 = 外链一段 + 内链对应一段反向（扇形时为
/// 圆心），沿圆弧方向转（逆时针圆弧为逆时针）。
fn pieces(
    outer: &ArcVertices,
    inner: Option<&ArcVertices>,
    center: ScaledPoint,
) -> Vec<Vec<ScaledPoint>> {
    let coarse = inner.unwrap_or(outer);
    let quarter = (coarse.order.n / 4) as usize;
    // 顶点下标 = 网格方向下标 + 1（下标 0 是起点 from）
    let mut cuts = vec![(0, 0)];
    for j in (quarter - 1..coarse.steps.len()).step_by(quarter) {
        let k = coarse.steps[j];
        let Some(o) = outer.steps.iter().position(|&s| s == k) else {
            continue;
        };
        cuts.push((o + 1, if inner.is_some() { j + 1 } else { o + 1 }));
    }
    let last_inner = inner.map_or(0, |v| v.vertices.len() - 1);
    cuts.push((outer.vertices.len() - 1, last_inner));
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let ((o0, i0), (o1, i1)) = (w[0], w[1]);
            let mut piece = outer.vertices[o0..=o1].to_vec();
            match inner {
                Some(chain) => piece.extend(chain.vertices[i0..=i1].iter().rev()),
                None => piece.push(center),
            }
            piece
        })
        .collect()
}
