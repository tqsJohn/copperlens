//! copper_area：compose_layer + area2_checked + perimeter_ceil → 定向舍入的 mm² 区间。所有者：TASK-016
//!
//! A2 为布尔结果的两倍面积（(1/S nm)²）。真实面积 ∈ [A − sliver_minus − P·d, A + sliver_plus + P·d]
//! （P 为结果周长上界，d 为布尔取整位移界），两倍后为 [A2 − 2·sliver_minus − B2,
//! A2 + 2·sliver_plus + B2]，B2 = 2·P·d·S。量化分母 Q = 2·S²·10^6 把两倍面积换成 µm²：value 用
//! round-half-even，lower 向下、upper 向上，各只舍入一次，再经 AreaMm2（固定 6 位小数）输出。
//!
//! d 的来源由 [`AREA_BOUND_KIND`] 决定：certified 时逐层求证书（[`certify`]），成立则 d = d_cert、
//! bound_kind = certified；不成立则该层降级为 empirical、d = D_EMP_NM，并输出
//! measure_area_certificate_failed。

use copperlens_geom::area::{area2_checked, perimeter_ceil};
use copperlens_geom::boolean::compose::RegionFill;
use copperlens_geom::expand::Item;
use copperlens_geom::polygon::{ScaledShape, SCALE_S};
use copperlens_model::diag::{Diagnostic, GeomCode, MeasureCode};
use copperlens_model::interval::{BoundKind, Interval};
use copperlens_model::json::AreaMm2;
use copperlens_model::num::{div_ceil, div_floor, div_round_half_even};
use copperlens_model::source::Span;
use serde::Serialize;

use super::certificate::certify;
use super::config::{AREA_BOUND_KIND, D_EMP_NM};
use super::uncertain::judge_area;

/// 每层的 copper_area 输出。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CopperArea {
    pub area_mm2: Interval<AreaMm2>,
    pub uncertain: bool,
    pub uncertain_reasons: Vec<&'static str>,
    pub method: &'static str,
}

/// compose 的成功结果。
#[derive(Debug, Clone, Copy)]
pub struct Composition<'a> {
    pub shapes: &'a [ScaledShape],
    pub sliver_plus: u128,
    pub sliver_minus: u128,
}

/// 一层的 copper_area：按 AREA_BOUND_KIND 取 d 后组装区间。items 与 region_fill 是 compose 的
/// 输入（证书用）。返回值为 None 时 diags 中有阻断诊断（geom_area_overflow）。
pub fn copper_area(
    layer_path: &str,
    items: &[Item],
    region_fill: Option<RegionFill>,
    composed: Composition<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<CopperArea> {
    let certificate = match AREA_BOUND_KIND {
        BoundKind::Certified => Some(certify(items, region_fill, composed.shapes)),
        BoundKind::Proven | BoundKind::Empirical => None,
    };
    assemble(layer_path, composed, certificate, diags)
}

/// 由证书结果组装：certificate 为 None 表示不做证书（empirical），Some(None) 表示证书不成立
/// （降级为 empirical 并输出 measure_area_certificate_failed），Some(Some(d)) 表示证书成立。
pub fn assemble(
    layer_path: &str,
    composed: Composition<'_>,
    certificate: Option<Option<i64>>,
    diags: &mut Vec<Diagnostic>,
) -> Option<CopperArea> {
    let (d_nm, kind) = match certificate {
        None => (D_EMP_NM, BoundKind::Empirical),
        Some(Some(d)) => (d, BoundKind::Certified),
        Some(None) => {
            diags.push(
                Diagnostic::new(
                    MeasureCode::AreaCertificateFailed,
                    format!(
                        "the post-hoc certificate does not confirm the boolean rounding of this layer; copper_area uses the empirical bound D = {D_EMP_NM} nm"
                    ),
                )
                .with_span(file_start(layer_path)),
            );
            (D_EMP_NM, BoundKind::Empirical)
        }
    };
    let result = area_interval(composed, d_nm, kind);
    if result.is_none() {
        diags.push(
            Diagnostic::new(
                GeomCode::AreaOverflow,
                "copper area arithmetic overflows i128 or the area_mm2 range; the copper area cannot be computed",
            )
            .with_span(file_start(layer_path))
            .blocking([format!("layer:{layer_path}/copper_area")]),
        );
    }
    result
}

/// 区间组装（见模块文档）；任何溢出返回 None。
pub fn area_interval(composed: Composition<'_>, d_nm: i64, kind: BoundKind) -> Option<CopperArea> {
    let s = i128::from(SCALE_S);
    let a2 = area2_checked(composed.shapes)?;
    let perimeter = i128::try_from(perimeter_ceil(composed.shapes)?).ok()?;
    let b2 = perimeter
        .checked_mul(2)?
        .checked_mul(i128::from(d_nm))?
        .checked_mul(s)?;
    let minus = i128::try_from(composed.sliver_minus).ok()?.checked_mul(2)?;
    let plus = i128::try_from(composed.sliver_plus).ok()?.checked_mul(2)?;
    let lower = a2.checked_sub(minus)?.checked_sub(b2)?;
    let upper = a2.checked_add(plus)?.checked_add(b2)?;
    let q = s.checked_mul(s)?.checked_mul(2_000_000)?;
    let um2 = |v: Option<i128>| {
        v.and_then(|v| i64::try_from(v).ok())
            .and_then(AreaMm2::from_um2)
    };
    let interval = Interval::new(
        um2(div_floor(lower, q))?,
        um2(div_round_half_even(a2, q))?,
        um2(div_ceil(upper, q))?,
        kind,
    )?;
    let uncertain_reasons = judge_area(&interval);
    Some(CopperArea {
        uncertain: !uncertain_reasons.is_empty(),
        uncertain_reasons,
        area_mm2: interval,
        method: "e6_boolean",
    })
}

/// 文件开头（byte 0）的 span：层级诊断的位置。
pub(crate) fn file_start(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}
