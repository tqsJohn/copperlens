//! 展开权重预算：权重取值、计数器原子性、分配前计费（SR × 大 region、块扇出 × region、
//! 宏 × SR）、宏原语上限、包级计数器跨层，以及合法语料在默认预算内。

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use common::{arc, circle, codes, expand, known, macro_ap, pt, rect, Layer, PATH};
use copperlens_geom::expand::{
    expand_layer, expand_layer_metered, item_weight, shape_weight, BudgetExhausted, ExpandBudget,
    Expanded, Exposure, GroupKey, Item, ItemKind, ItemOrigin, Shape, WorkMeter,
    MACRO_PRIMITIVES_MAX, PACKAGE_WEIGHT_MAX,
};
use copperlens_model::attrs::AttrSetId;
use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::{
    ApertureTransform, ArcDir, Contour, DCode, GraphicsStream, Polarity, RegionValidity, Segment,
    SrcPos,
};
use copperlens_model::nm::{Nm, Point};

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

/// 堆计数是进程全局的：本文件的测试串行执行，避免并行测试的分配混入峰值。
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// 运行 f，返回结果与期间的峰值堆增长（字节）。
fn peak_growth<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let baseline = CURRENT.load(Ordering::SeqCst);
    PEAK.store(baseline, Ordering::SeqCst);
    let out = f();
    let growth = PEAK.load(Ordering::SeqCst).saturating_sub(baseline);
    (out, growth)
}

fn pos() -> SrcPos {
    SrcPos {
        byte_start: 0,
        byte_end: 1,
        line: 1,
        col: 1,
    }
}

fn square() -> Vec<Point> {
    vec![pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10)]
}

fn contour(segments: usize) -> Contour {
    Contour {
        start: pt(0, 0),
        segments: (1..=segments)
            .map(|i| Segment::Line {
                to: pt(i64::try_from(i).unwrap(), 0),
            })
            .collect(),
        pos: pos(),
    }
}

/// n 段锯齿折线围成的 region 顶点（n 个顶点 → n 条线段，含回到起点的一段）。
fn zigzag(n: usize) -> Vec<Point> {
    let mut points: Vec<Point> = (0..n - 1)
        .map(|i| {
            let i = i64::try_from(i).unwrap();
            pt(i * 1_000, (i % 2) * 1_000)
        })
        .collect();
    points.push(pt(0, -1_000_000));
    points
}

/// n 个圆原语的宏体：`1,1,0.01,<i>.001,0`。
fn circles_macro(n: usize) -> String {
    (0..n)
        .map(|i| format!("1,1,0.01,{i}.001,0*"))
        .collect::<String>()
}

fn assert_budget_blocked(expanded: &Expanded, code: &str) {
    assert!(expanded.items.is_blocked(), "{:#?}", expanded.diagnostics);
    assert_eq!(codes(expanded), [code]);
    assert_eq!(
        expanded.diagnostics[0].affected_outputs,
        ["layer:test.gbr/items"]
    );
}

#[test]
fn item_weight_values() {
    let _g = serial();
    let circle = Shape::Circle {
        center: pt(0, 0),
        diameter: Nm(10),
    };
    let polygon = Shape::Polygon { vertices: square() };
    assert_eq!(shape_weight(&circle), 1);
    let stroke = Shape::Stroke {
        from: pt(0, 0),
        to: pt(1, 0),
        width: Nm(1),
    };
    assert_eq!(shape_weight(&stroke), 1);
    let arc_stroke = Shape::ArcStroke {
        arc: arc(pt(1, 0), pt(0, 1), pt(0, 0), ArcDir::Ccw),
        width: Nm(1),
    };
    assert_eq!(shape_weight(&arc_stroke), 1);
    assert_eq!(shape_weight(&polygon), 5);
    let region = Shape::Region {
        contours: vec![contour(3), contour(4)],
        validity: RegionValidity::Valid,
    };
    assert_eq!(shape_weight(&region), 10);
    let group = Shape::Group {
        key: GroupKey {
            aperture: DCode(10),
            transform: ApertureTransform::IDENTITY,
        },
        at: pt(0, 0),
        parts: vec![(Exposure::On, circle), (Exposure::Off, polygon)].into(),
    };
    assert_eq!(shape_weight(&group), 7);
    let item = Item {
        polarity: Polarity::Dark,
        shape: group,
        origin: ItemOrigin {
            object: 0,
            instance: 0,
            pos: pos(),
            aperture: Some(DCode(10)),
            kind: ItemKind::Flash,
            attrs: AttrSetId::EMPTY,
            block: None,
        },
    };
    assert_eq!(item_weight(&item), 7);
}

#[test]
fn work_meter_charge_is_atomic() {
    let _g = serial();
    let mut meter = WorkMeter::new(10);
    assert_eq!(meter.charge(4), Ok(()));
    assert_eq!(
        meter.charge(7),
        Err(BudgetExhausted {
            limit: 10,
            used: 4,
            requested: 7
        })
    );
    assert_eq!(meter.used(), 4);
    assert_eq!(meter.remaining(), 6);
    assert_eq!(meter.charge(6), Ok(()));
    assert_eq!(meter.remaining(), 0);
    assert_eq!(meter.limit(), 10);
    assert!(meter.charge(u64::MAX).is_err());
    assert_eq!(meter.used(), 10);
}

#[test]
fn sr_large_region_blocked_by_weight_without_alloc() {
    let _g = serial();
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.begin_sr(3000, 3000, "1.0", "1.0");
    layer.region(&zigzag(2000));
    layer.end();
    let stream = layer.build();

    let (expanded, growth) = peak_growth(|| expand(&stream));
    assert_budget_blocked(&expanded, "geom_expand_budget_exceeded");
    // 9e6 个副本 × 2000 段 × 56 B ≈ 1 TB；实际只分配了 body 与诊断
    assert!(growth < 1 << 20, "peak heap growth {growth} bytes");
}

#[test]
fn block_fanout_region_blocked_by_weight() {
    let _g = serial();
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.begin_block(100);
    layer.region(&zigzag(2000));
    layer.end();
    for d in 101..=105 {
        layer.begin_block(d);
        for k in 0..10 {
            layer.flash(d - 1, k * 1_000_000, 0);
        }
        layer.end();
    }
    layer.flash(105, 0, 0);
    let stream = layer.build();
    let budget = ExpandBudget {
        max_weight: 200_000,
        ..ExpandBudget::DEFAULT
    };

    let (expanded, growth) = peak_growth(|| expand_layer(PATH, &stream, &budget));
    assert_budget_blocked(&expanded, "geom_expand_budget_exceeded");
    // 1e5 份 region 副本需要约 11 GB；权重上限把存储限制在 max_weight × 192 B 以内
    assert!(
        growth < 200_000 * 192 + (1 << 20),
        "peak heap growth {growth} bytes"
    );
}

#[test]
fn macro_sr_counts_parts_per_flash() {
    let _g = serial();
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am("BIG", &circles_macro(2000));
    layer.ad(10, macro_ap("BIG", &[]));
    layer.begin_sr(1000, 1000, "1.0", "1.0");
    layer.flash(10, 0, 0);
    layer.end();
    let stream = layer.build();

    let (expanded, growth) = peak_growth(|| expand(&stream));
    // 部件经 Arc 共享，但每次 flash 计 1 + 2000：1e6 次 flash 远超 max_weight
    assert_budget_blocked(&expanded, "geom_expand_budget_exceeded");
    assert!(growth < 4 << 20, "peak heap growth {growth} bytes");
}

#[test]
fn macro_primitive_cap_blocks_layer() {
    let _g = serial();
    let flash_macro = |n: usize| {
        let mut layer = Layer::new(LengthUnit::Mm);
        layer.am("BIG", &circles_macro(n));
        layer.ad(10, macro_ap("BIG", &[]));
        layer.flash(10, 0, 0);
        expand(&layer.build())
    };

    let over = flash_macro(MACRO_PRIMITIVES_MAX + 1);
    assert!(over.items.is_blocked());
    assert!(codes(&over).contains(&"geom_macro_too_large"));

    let at_cap = flash_macro(MACRO_PRIMITIVES_MAX);
    let items = known(&at_cap);
    assert_eq!(items.len(), 1);
    assert_eq!(item_weight(&items[0]), 4097);
}

#[test]
fn package_meter_spans_layers() {
    let _g = serial();
    let layer = || {
        let mut layer = Layer::new(LengthUnit::Mm);
        layer.ad(10, circle("0.1", None));
        layer.begin_sr(25, 24, "1.0", "1.0");
        layer.flash(10, 0, 0);
        layer.end();
        layer.build()
    };
    let (first, second) = (layer(), layer());
    let mut meter = WorkMeter::new(1_000);

    let a = expand_layer_metered(PATH, &first, &ExpandBudget::DEFAULT, &mut meter);
    assert_eq!(known(&a).len(), 600);
    assert_eq!(meter.used(), 600);

    let b = expand_layer_metered(PATH, &second, &ExpandBudget::DEFAULT, &mut meter);
    assert_budget_blocked(&b, "geom_package_budget_exceeded");
    assert!(meter.used() <= 1_000);
}

/// 样例层与是否应为 Known。
fn sample_layers() -> Vec<(GraphicsStream, bool)> {
    let mut layers = Vec::new();

    // SR 原位内联（expand_sr::sr_order_y_then_x）
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.1", None));
    layer.flash(10, -1_000_000, 0);
    layer.begin_sr(2, 2, "5.0", "4.0");
    layer.flash(10, 0, 0);
    layer.end();
    layer.flash(10, 99_000_000, 0);
    layers.push((layer.build(), true));

    // SR 超过预算（expand_sr::sr_budget_exceeded_blocked_without_alloc）
    let mut layer = Layer::new(LengthUnit::Inch);
    layer.ad(10, circle("0.01", None));
    layer.begin_sr(10_000, 10_000, "0.1", "0.1");
    layer.flash(10, 0, 0);
    layer.end();
    layers.push((layer.build(), false));

    // 宏、带孔光圈、矩形笔描绘与块 flash 内的 region
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.am(
        "M",
        "0 comment*$2=($1+0.5)x-2/4*1,1,-$2X1,0,0*21,1,2,1,0,0,30*",
    );
    layer.ad(10, macro_ap("M", &["1.5"]));
    layer.ad(11, rect("0.2", "0.1", Some(("0.05", "0.05"))));
    layer.ad(12, rect("0.2", "0.1", None));
    layer.begin_block(13);
    layer.region(&[pt(0, 0), pt(1_000_000, 0), pt(0, 1_000_000)]);
    layer.flash(10, 0, 0);
    layer.end();
    layer.flash(10, 0, 0);
    layer.flash(11, 2_000_000, 0);
    layer.line(12, pt(0, 0), pt(3_000_000, 1_000_000));
    layer.flash(13, 5_000_000, 0);
    layer.flash(13, 7_000_000, 0);
    layers.push((layer.build(), true));

    layers
}

#[test]
fn expand_layer_equals_metered_with_fresh_meter() {
    let _g = serial();
    let budget = ExpandBudget::DEFAULT;
    for (stream, expect_known) in sample_layers() {
        let plain = expand_layer(PATH, &stream, &budget);
        let mut meter = WorkMeter::new(budget.max_weight);
        let metered = expand_layer_metered(PATH, &stream, &budget, &mut meter);
        assert_eq!(plain, metered);
        if expect_known {
            // 宏求值成本另计（每个不同 GroupKey 一次，见 expand_macro_cost）：宏 M 只在恒等变换下
            // 求值一次，成本 = 4 条语句 + 表达式节点 8 + 7 + 6 + 原语 21 旋转 30° 的 4 个角 × 8 = 57
            let eval_cost = if stream.macros.is_empty() { 0 } else { 57 };
            let total: u64 = known(&metered).iter().map(item_weight).sum();
            assert_eq!(meter.used(), total + eval_cost);
        } else {
            assert_eq!(codes(&metered), ["geom_expand_budget_exceeded"]);
        }
    }
}

#[test]
fn default_budget_admits_gap1_corpus() {
    let _g = serial();
    let mut layer = Layer::new(LengthUnit::Mm);
    layer.ad(10, circle("0.6", None));
    layer.ad(11, circle("0.25", None));
    for x in 0..100 {
        for y in 0..100 {
            layer.flash(10, x * 1_000_000, y * 1_000_000);
        }
    }
    for k in 0..134 {
        layer.line(11, pt(0, k * 500_000), pt(99_000_000, k * 500_000));
    }
    let stream = layer.build();
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let expanded = expand_layer_metered(PATH, &stream, &ExpandBudget::DEFAULT, &mut meter);
    assert_eq!(known(&expanded).len(), 10_134);
    assert!(codes(&expanded).is_empty());
    assert_eq!(meter.used(), 10_134);
}

#[test]
fn item_size_matches_weight_derivation() {
    let _g = serial();
    // S3 TASK-001：ItemOrigin 新增 kind / attrs / block 后为 64 B，Item = 128 + 64 + 1 → 208 B
    // （16 字节对齐）；budget.rs 内存推导中的 192 B 上界待随 issue 更新（预算常量不变）
    assert!(std::mem::size_of::<Item>() <= 208);
    assert!(std::mem::size_of::<copperlens_model::graphics::Segment>() <= 56);
}
