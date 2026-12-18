//! 全局圆弧角度网格：grid_order 取值、封顶弦高与圆弧扫过的网格下标。

use copperlens_geom::flatten::{
    arc_grid_steps, grid_dir, grid_order, GridOrder, GRID_N_MAX, SAGITTA_FACTOR_Q62,
};
use copperlens_model::graphics::{Arc, ArcDir};
use copperlens_model::nm::{Nm, Point};

const ONE: i64 = 1 << 62;

fn pt(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

fn arc(start: Point, end: Point, center: Point, dir: ArcDir, full_circle: bool) -> Arc {
    Arc {
        start,
        end,
        center,
        dir,
        full_circle,
    }
}

#[test]
fn grid_order_values() {
    let n = |r| grid_order(r, 100).n;
    assert_eq!(n(50_000), 64);
    assert_eq!(n(100_000), 128);
    assert_eq!(n(1_000_000), 256);
    assert_eq!(n(10_000_000), 1024);
    // 弦高上界 ceil(r·(1 − cos(180°/N)))
    assert_eq!(
        grid_order(50_000, 100),
        GridOrder {
            n: 64,
            sagitta_nm_ceil: 61,
            capped: false
        }
    );
    // 1024 仍不满足：封顶并返回实际弦高上界
    assert_eq!(
        grid_order(22_000_000, 100),
        GridOrder {
            n: 1024,
            sagitta_nm_ceil: 104,
            capped: true
        }
    );
    // 半径取绝对值；零半径取最小 N
    assert_eq!(grid_order(-50_000, 100), grid_order(50_000, 100));
    assert_eq!(grid_order(0, 0).n, 8);
    // 弦高因子随 k 递减
    assert_eq!(SAGITTA_FACTOR_Q62[0], 2 << 62);
    assert_eq!(SAGITTA_FACTOR_Q62[1], 1 << 62);
    assert!(SAGITTA_FACTOR_Q62.windows(2).all(|w| w[0] > w[1]));
}

#[test]
fn grid_dir_exact_axes_and_symmetry() {
    assert_eq!(GRID_N_MAX, 1024);
    assert_eq!(grid_dir(0), (ONE, 0));
    assert_eq!(grid_dir(256), (0, ONE));
    assert_eq!(grid_dir(512), (-ONE, 0));
    assert_eq!(grid_dir(768), (0, -ONE));
    assert_eq!(grid_dir(1024), grid_dir(0));
    for k in 1..256 {
        let (c, s) = grid_dir(k);
        // 90° − a 与 a 的 cos / sin 互换，−a 的 sin 取反
        assert_eq!(grid_dir(256 - k), (s, c), "k = {k}");
        assert_eq!(grid_dir(1024 - k), (c, -s), "k = {k}");
    }
}

#[test]
fn arc_grid_steps_quarter_circle() {
    let r = 1_000_000;
    let origin = pt(0, 0);
    let quarter = arc(pt(r, 0), pt(0, r), origin, ArcDir::Ccw, false);
    let steps = arc_grid_steps(&quarter, 1024);
    assert_eq!(steps, (0..=256).collect::<Vec<u32>>());
    assert_eq!(steps.len(), 257);

    // N = 8：只取 1024/8 = 128 的倍数
    assert_eq!(arc_grid_steps(&quarter, 8), vec![0, 128, 256]);

    // 顺时针从 (0, r) 到 (r, 0)：同一组方向，倒序
    let cw = arc(pt(0, r), pt(r, 0), origin, ArcDir::Cw, false);
    assert_eq!(arc_grid_steps(&cw, 8), vec![256, 128, 0]);

    // 逆时针跨过 0°：从 −90° 到 +90°
    let wrap = arc(pt(0, -r), pt(0, r), origin, ArcDir::Ccw, false);
    assert_eq!(arc_grid_steps(&wrap, 4), vec![768, 0, 256]);

    // 整圆返回 n 个方向，从起点方向起
    let full = arc(pt(0, r), pt(0, r), origin, ArcDir::Ccw, true);
    assert_eq!(arc_grid_steps(&full, 4), vec![256, 512, 768, 0]);
    let full_cw = arc(pt(0, r), pt(0, r), origin, ArcDir::Cw, true);
    assert_eq!(arc_grid_steps(&full_cw, 4), vec![256, 0, 768, 512]);

    // 起点不在网格上：只含扫角内的网格方向
    let off = arc(pt(r, 1), pt(-r, 1), origin, ArcDir::Ccw, false);
    assert_eq!(arc_grid_steps(&off, 4), vec![256]);

    // 扫角为 0 的非整圆：起点方向在网格上时只返回该下标
    let zero = arc(pt(r, 0), pt(2 * r, 0), origin, ArcDir::Ccw, false);
    assert_eq!(arc_grid_steps(&zero, 4), vec![0]);

    // 退化输入
    let degenerate = arc(origin, pt(r, 0), origin, ArcDir::Ccw, false);
    assert!(arc_grid_steps(&degenerate, 4).is_empty());
    assert!(arc_grid_steps(&quarter, 3).is_empty());
    assert!(arc_grid_steps(&quarter, 2048).is_empty());
}
