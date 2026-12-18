//! JSON 互操作规则（G2 / REC-05）：2^53 整数界、area_mm2 固定 6 位小数文本。

use copperlens_model::interval::{area_interval_from_nm2, BoundKind, Interval};
use copperlens_model::json::{
    checked_json_int, coord_in_json_range, format_mm2_fixed6, AreaMm2, AreaQuantum, Rounding,
    AREA_QUANTUM_MM2_TEXT, AREA_UM2_MAX, JSON_SAFE_COORD_MAX, JSON_SAFE_INT_MAX,
};
use copperlens_model::nm::{Nm, Point};
use serde::Serialize;

fn area(um2: i64) -> AreaMm2 {
    AreaMm2::from_um2(um2).unwrap()
}

#[test]
fn format_mm2_fixed6_vectors() {
    assert_eq!(format_mm2_fixed6(1), "0.000001");
    assert_eq!(format_mm2_fixed6(-2), "-0.000002");
    assert_eq!(format_mm2_fixed6(0), "0.000000");
    assert_eq!(format_mm2_fixed6(999_999), "0.999999");
    assert_eq!(format_mm2_fixed6(1_000_000), "1.000000");
    assert_eq!(format_mm2_fixed6(1_500_000), "1.500000");
    assert_eq!(format_mm2_fixed6(-1_500_000), "-1.500000");
    assert_eq!(format_mm2_fixed6(AREA_UM2_MAX), "999999999.999999");
    assert_eq!(format_mm2_fixed6(i64::MAX), "9223372036854.775807");
    assert_eq!(format_mm2_fixed6(i64::MIN), "-9223372036854.775808");
}

#[test]
fn area_serializes_as_fixed6_number() {
    assert_eq!(
        serde_json::to_string(&AreaMm2::from_um2(1_500_000).unwrap()).unwrap(),
        "1.500000"
    );
    assert_eq!(serde_json::to_string(&area(1)).unwrap(), "0.000001");
    assert_eq!(serde_json::to_string(&area(-2)).unwrap(), "-0.000002");
    assert_eq!(serde_json::to_string(&area(0)).unwrap(), "0.000000");
    assert_eq!(
        serde_json::to_string(&area(AREA_UM2_MAX)).unwrap(),
        "999999999.999999"
    );
    assert_eq!(
        serde_json::to_string(&[area(1), area(2)]).unwrap(),
        "[0.000001,0.000002]"
    );
}

#[test]
fn area_range() {
    assert_eq!(AREA_UM2_MAX, 999_999_999_999_999);
    assert_eq!(
        AreaMm2::from_um2(AREA_UM2_MAX).map(AreaMm2::um2),
        Some(AREA_UM2_MAX)
    );
    assert_eq!(
        AreaMm2::from_um2(-AREA_UM2_MAX).map(AreaMm2::um2),
        Some(-AREA_UM2_MAX)
    );
    assert_eq!(AreaMm2::from_um2(AREA_UM2_MAX + 1), None);
    assert_eq!(AreaMm2::from_um2(-AREA_UM2_MAX - 1), None);
    assert_eq!(AreaMm2::from_um2(i64::MIN), None);
}

#[test]
fn area_from_nm2_rounding() {
    assert_eq!(
        AreaMm2::from_nm2(1_500_000, Rounding::HalfEven),
        Some(area(2))
    );
    assert_eq!(
        AreaMm2::from_nm2(2_500_000, Rounding::HalfEven),
        Some(area(2))
    );
    assert_eq!(AreaMm2::from_nm2(1_000_001, Rounding::Ceil), Some(area(2)));
    assert_eq!(AreaMm2::from_nm2(1_999_999, Rounding::Floor), Some(area(1)));
    assert_eq!(
        AreaMm2::from_nm2(-1_500_000, Rounding::HalfEven),
        Some(area(-2))
    );
    assert_eq!(
        AreaMm2::from_nm2(-1_000_001, Rounding::Floor),
        Some(area(-2))
    );
    assert_eq!(
        AreaMm2::from_nm2(-1_999_999, Rounding::Ceil),
        Some(area(-1))
    );
    assert_eq!(AreaMm2::from_nm2(2_000_000, Rounding::Ceil), Some(area(2)));
    // 越界：µm² 超过 AREA_UM2_MAX，或超出 i64
    let max_nm2 = i128::from(AREA_UM2_MAX) * 1_000_000;
    assert_eq!(
        AreaMm2::from_nm2(max_nm2, Rounding::Floor),
        Some(area(AREA_UM2_MAX))
    );
    assert_eq!(AreaMm2::from_nm2(max_nm2 + 1, Rounding::Ceil), None);
    assert_eq!(AreaMm2::from_nm2(i128::MAX, Rounding::HalfEven), None);
}

#[test]
fn area_quantum_is_raw_number() {
    assert_eq!(serde_json::to_string(&AreaQuantum).unwrap(), "0.000001");
    assert_eq!(AREA_QUANTUM_MM2_TEXT, "0.000001");
    assert_eq!(AREA_QUANTUM_MM2_TEXT, format_mm2_fixed6(1));
}

#[test]
fn json_safe_int_boundary() {
    assert_eq!(JSON_SAFE_INT_MAX, 9007199254740991);
    assert_eq!(JSON_SAFE_INT_MAX, (1_i64 << 53) - 1);
    assert_eq!(checked_json_int(JSON_SAFE_INT_MAX), Some(JSON_SAFE_INT_MAX));
    assert_eq!(
        checked_json_int(-JSON_SAFE_INT_MAX),
        Some(-JSON_SAFE_INT_MAX)
    );
    assert_eq!(checked_json_int(JSON_SAFE_INT_MAX + 1), None);
    assert_eq!(checked_json_int(-JSON_SAFE_INT_MAX - 1), None);
    assert_eq!(checked_json_int(i64::MIN), None);
    assert_eq!(checked_json_int(0), Some(0));
}

#[test]
fn nm_serialization_bounds() {
    assert_eq!(
        serde_json::to_string(&Nm(9_007_199_254_740_991)).unwrap(),
        "9007199254740991"
    );
    assert_eq!(
        serde_json::to_string(&Nm(-9_007_199_254_740_991)).unwrap(),
        "-9007199254740991"
    );
    let err = serde_json::to_string(&Nm(9_007_199_254_740_992)).unwrap_err();
    assert!(
        err.to_string().contains("json_integer_out_of_range"),
        "{err}"
    );
    let err = serde_json::to_string(&Nm(-9_007_199_254_740_992)).unwrap_err();
    assert!(
        err.to_string().contains("json_integer_out_of_range"),
        "{err}"
    );
    assert!(serde_json::to_string(&Nm(i64::MIN)).is_err());
}

#[test]
fn point_serialization() {
    let p = Point {
        x: Nm(1),
        y: Nm(-2),
    };
    assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"x":1,"y":-2}"#);
    let far = Point {
        x: Nm(0),
        y: Nm(i64::MAX),
    };
    assert!(serde_json::to_string(&far).is_err());
}

#[test]
fn nm_checked_arithmetic() {
    assert_eq!(Nm::ZERO, Nm(0));
    assert_eq!(Nm::default(), Nm::ZERO);
    assert_eq!(Nm(2).checked_add(Nm(3)), Some(Nm(5)));
    assert_eq!(Nm(2).checked_sub(Nm(3)), Some(Nm(-1)));
    assert_eq!(Nm(i64::MAX).checked_add(Nm(1)), None);
    assert_eq!(Nm(i64::MIN).checked_sub(Nm(1)), None);
}

#[test]
fn area_interval_serializes_in_field_order() {
    let iv = Interval::new(
        area(1_499_999),
        area(1_500_000),
        area(1_500_001),
        BoundKind::Empirical,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&iv).unwrap(),
        r#"{"value":1.500000,"lower":1.499999,"upper":1.500001,"bound_kind":"empirical"}"#
    );

    // 嵌在输出结构中同样是原始数字文本
    #[derive(Serialize)]
    struct CopperArea {
        layer: &'static str,
        area_mm2: Interval<AreaMm2>,
    }
    let out = CopperArea {
        layer: "top",
        area_mm2: iv,
    };
    assert_eq!(
        serde_json::to_string(&out).unwrap(),
        r#"{"layer":"top","area_mm2":{"value":1.500000,"lower":1.499999,"upper":1.500001,"bound_kind":"empirical"}}"#
    );
}

#[test]
fn area_interval_from_nm2_directed_rounding() {
    // lower 向下、value half-even、upper 向上
    let iv = area_interval_from_nm2(
        1_499_999_000_001,
        1_500_000_400_000,
        1_500_000_000_001,
        BoundKind::Empirical,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&iv).unwrap(),
        r#"{"value":1.500000,"lower":1.499999,"upper":1.500001,"bound_kind":"empirical"}"#
    );
    // lower > value → None
    assert_eq!(
        area_interval_from_nm2(3_000_000, 1_000_000, 4_000_000, BoundKind::Proven),
        None
    );
    // 越界 → None
    let over = i128::from(AREA_UM2_MAX) * 1_000_000 + 1;
    assert_eq!(area_interval_from_nm2(0, 0, over, BoundKind::Proven), None);
}

#[test]
fn json_safe_coord_max_is_half_of_int_max() {
    assert_eq!(JSON_SAFE_COORD_MAX, 4_503_599_627_370_495);
    assert_eq!(JSON_SAFE_COORD_MAX, JSON_SAFE_INT_MAX / 2);
    assert!(coord_in_json_range(JSON_SAFE_COORD_MAX));
    assert!(coord_in_json_range(-JSON_SAFE_COORD_MAX));
    assert!(!coord_in_json_range(JSON_SAFE_COORD_MAX + 1));
    assert!(!coord_in_json_range(-JSON_SAFE_COORD_MAX - 1));
}
