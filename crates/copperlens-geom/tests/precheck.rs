//! 布尔引擎调用前的范围预检：越界拒绝且不调用布尔引擎；docs/spikes/S-C.md 强制预检清单逐条一个
//! 用例（precheck_item_<n>，n 为清单编号）。

use copperlens_geom::area::area2_checked;
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions};
use copperlens_geom::expand::{Item, ItemKind, ItemOrigin, Shape};
use copperlens_geom::polygon::{ScaledPoint, SCALE_S};
use copperlens_geom::precheck::{
    CheckedEngineInput, PrecheckError, PrecheckItem, PRECHECK_BOUND, PRECHECK_ITEMS,
};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::diag::Severity;
use copperlens_model::graphics::{Polarity, SrcPos};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;

const PATH: &str = "test.gbr";
const B: i64 = PRECHECK_BOUND;

fn polygon(vertices: &[(i64, i64)]) -> Item {
    Item {
        polarity: Polarity::Dark,
        shape: Shape::Polygon {
            vertices: vertices
                .iter()
                .map(|&(x, y)| Point { x: Nm(x), y: Nm(y) })
                .collect(),
        },
        origin: ItemOrigin {
            object: 0,
            instance: 0,
            pos: SrcPos {
                byte_start: 40,
                byte_end: 52,
                line: 4,
                col: 1,
            },
            aperture: None,
            kind: ItemKind::Flash,
            attrs: AttrSetId::EMPTY,
            block: None,
        },
    }
}

fn options() -> ComposeOptions {
    ComposeOptions {
        layer_path: PATH.to_owned(),
        region_fill: None,
    }
}

/// 缩放坐标的单条轮廓。
fn contour(points: &[(i64, i64)]) -> Vec<Vec<ScaledPoint>> {
    vec![points.iter().map(|&(x, y)| ScaledPoint { x, y }).collect()]
}

#[test]
fn precheck_rejects_out_of_range_without_calling_overlay() {
    assert_eq!(SCALE_S, 1, "用例按 S = 1 写坐标");
    // 一个顶点 x = PRECHECK_BOUND + 1
    let items = [
        polygon(&[(0, 0), (1_000, 0), (1_000, 1_000)]),
        polygon(&[(B - 9, 0), (B + 1, 0), (B + 1, 10)]),
    ];
    let composed = compose_layer(&items, &options());
    let [d] = composed.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {:#?}", composed.diagnostics);
    };
    assert_eq!(d.code.as_str(), "geom_precheck_out_of_range");
    assert_eq!(d.severity, Severity::Degraded);
    assert_eq!(d.affected_outputs, ["layer:test.gbr/copper_area"]);
    assert_eq!(
        (d.spans[0].path.as_str(), d.spans[0].byte_start),
        (PATH, 40)
    );
    assert!(d.message.contains(&(B + 1).to_string()), "{}", d.message);
    assert_eq!(composed.shapes, ResultValue::Blocked(vec![d.id.clone()]));
    assert_eq!(composed.stats.overlay_calls, 0);

    // 恰好在 ±PRECHECK_BOUND 上的方形照常合成，面积精确
    let edge = [polygon(&[(-B, -B), (B, -B), (B, B), (-B, B)])];
    let composed = compose_layer(&edge, &options());
    assert!(
        composed.diagnostics.is_empty(),
        "{:#?}",
        composed.diagnostics
    );
    assert_eq!(composed.stats.overlay_calls, 1);
    let b = i128::from(B);
    let shapes = composed.shapes.known().expect("known");
    assert_eq!(area2_checked(shapes), Some(8 * b * b));
}

#[test]
fn precheck_item_1() {
    // 坐标界：|x|, |y| ≤ B
    let item = PRECHECK_ITEMS[0];
    assert_eq!(item, PrecheckItem::CoordinateBound);
    assert_eq!(item.check(&contour(&[(-B, B), (B, -B)])), Ok(()));
    for (x, y) in [(B + 1, 0), (0, -B - 1), (i64::MIN, 0), (0, i64::MAX)] {
        let err = item.check(&contour(&[(0, 0), (x, y)]));
        let value = if x == 0 { y } else { x };
        assert_eq!(err, Err(PrecheckError::OutOfRange { bound: B, value }));
    }
    // 报告绝对值最大的越界坐标
    assert_eq!(
        item.check(&contour(&[(B + 1, 0), (-B - 5, B + 2)])),
        Err(PrecheckError::OutOfRange {
            bound: B,
            value: -B - 5
        })
    );
    assert!(CheckedEngineInput::new(contour(&[(B + 1, 0)])).is_err());
    assert!(CheckedEngineInput::new(contour(&[(B, -B)])).is_ok());
}

#[test]
fn precheck_item_2() {
    // JustOutside：坐标恰好越出引擎文档区间 [−2^62, 2^62 − 1] 一个单位
    let item = PRECHECK_ITEMS[1];
    assert_eq!(item, PrecheckItem::EngineRange);
    let (lo, hi) = (-(1i64 << 62), (1i64 << 62) - 1);
    assert_eq!(item.check(&contour(&[(lo, hi), (hi, lo)])), Ok(()));
    for value in [lo - 1, hi + 1] {
        assert_eq!(
            item.check(&contour(&[(0, value)])),
            Err(PrecheckError::OutsideEngineRange { value })
        );
        assert!(CheckedEngineInput::new(contour(&[(value, 0)])).is_err());
    }
    // −2^62 在文档区间内，但第 1 条取对称界，仍被拒绝
    assert!(CheckedEngineInput::new(contour(&[(lo, 0)])).is_err());
}

#[test]
fn precheck_item_3() {
    // Span2N1：同一操作内某一轴的跨度 ≥ 2^63
    let item = PRECHECK_ITEMS[2];
    assert_eq!(item, PrecheckItem::Span);
    let (lo, hi) = (-(1i64 << 62), (1i64 << 62) - 1);
    // 跨度 2^63 − 1：通过
    assert_eq!(item.check(&contour(&[(lo, 0), (hi, 0)])), Ok(()));
    // 跨度 2^63（x 与 y 各一例）：拒绝并报告两端
    assert_eq!(
        item.check(&contour(&[(lo - 1, 0), (hi, 0)])),
        Err(PrecheckError::SpanTooLarge {
            min: lo - 1,
            max: hi
        })
    );
    assert_eq!(
        item.check(&contour(&[(0, lo), (0, hi + 1)])),
        Err(PrecheckError::SpanTooLarge {
            min: lo,
            max: hi + 1
        })
    );
    assert!(CheckedEngineInput::new(contour(&[(i64::MIN, 0), (i64::MAX, 0)])).is_err());
}
