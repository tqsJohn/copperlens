//! SR 展开：精确步长偏移、先 Y 后 X 的副本顺序、预算超限时不分配。

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{circle, codes, expand, known, Layer};
use copperlens_geom::expand::Shape;
use copperlens_model::decimal::LengthUnit;

/// 统计当前与峰值堆内存的分配器（委托给 System）。
struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: 只在 System 的分配 / 释放前后更新计数，指针与 Layout 原样传给 System。
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: 调用方保证 layout 合法，与 System::alloc 的要求相同。
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = CURRENT.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
            PEAK.fetch_max(now, Ordering::SeqCst);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr 由本分配器（即 System）以同一 layout 分配。
        unsafe { System.dealloc(ptr, layout) };
        CURRENT.fetch_sub(layout.size(), Ordering::SeqCst);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn circle_centers(items: &[copperlens_geom::expand::Item]) -> Vec<(i64, i64)> {
    items
        .iter()
        .map(|item| match &item.shape {
            Shape::Circle { center, .. } => (center.x.0, center.y.0),
            other => panic!("circle expected, got {other:?}"),
        })
        .collect()
}

#[test]
fn sr_offset_round_n_times_exact_step() {
    // %MOMM*% %SRX3Y1I1.0000005J0*%：偏移 = round(n × 1.0000005 mm)
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    layer.begin_sr(3, 1, "1.0000005", "0");
    layer.flash(10, 0, 0);
    layer.end();
    let expanded = expand(&layer.build());
    let xs: Vec<i64> = circle_centers(known(&expanded))
        .into_iter()
        .map(|(x, _)| x)
        .collect();
    // n × round(步长) 会得到 2_000_000
    assert_eq!(xs, [0, 1_000_000, 2_000_001]);
}

#[test]
fn sr_order_y_then_x() {
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    layer.flash(10, -1_000_000, 0);
    layer.begin_sr(2, 2, "5.0", "4.0");
    layer.flash(10, 0, 0);
    layer.end();
    layer.flash(10, 99_000_000, 0);
    let expanded = expand(&layer.build());
    let items = known(&expanded);
    // 副本 (x, y) 的顺序：(0,0)、(0,1)、(1,0)、(1,1)，原位内联在前后对象之间
    assert_eq!(
        circle_centers(items),
        [
            (-1_000_000, 0),
            (0, 0),
            (0, 4_000_000),
            (5_000_000, 0),
            (5_000_000, 4_000_000),
            (99_000_000, 0),
        ]
    );
    let origins: Vec<(u32, u32)> = items
        .iter()
        .map(|item| (item.origin.object, item.origin.instance))
        .collect();
    assert_eq!(origins, [(0, 0), (1, 0), (1, 1), (1, 2), (1, 3), (2, 0)]);
    // 副本保留最内层对象的位置与 D 码
    assert!(items[1..5]
        .iter()
        .all(|item| item.origin.pos == items[1].origin.pos));
    assert!(items
        .iter()
        .all(|item| item.origin.aperture.is_some_and(|d| d.0 == 10)));
}

#[test]
fn sr_budget_exceeded_blocked_without_alloc() {
    let mut layer = Layer::new(LengthUnit::Inch);
    layer.ad(10, circle("0.01", None));
    layer.begin_sr(10_000, 10_000, "0.1", "0.1");
    layer.flash(10, 0, 0);
    layer.end();
    let stream = layer.build();

    let baseline = CURRENT.load(Ordering::SeqCst);
    PEAK.store(baseline, Ordering::SeqCst);
    let expanded = expand(&stream);
    let growth = PEAK.load(Ordering::SeqCst).saturating_sub(baseline);

    assert!(expanded.items.is_blocked());
    assert_eq!(codes(&expanded), ["geom_expand_budget_exceeded"]);
    let diag = &expanded.diagnostics[0];
    assert_eq!(diag.affected_outputs, ["layer:test.gbr/items"]);
    // 1e8 个副本 × 每个图元上百字节会远超这个界限；实际只分配了 body 与诊断
    assert!(growth < 1 << 20, "peak heap growth {growth} bytes");
}
