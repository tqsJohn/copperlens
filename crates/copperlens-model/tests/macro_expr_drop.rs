//! MacroExpr 的迭代式释放（SEC-001 纵深防御）。所有者：TASK-001
//!
//! 构造是迭代的，只有释放可能递归；在 256 KiB 栈的线程中释放 1e6 层链，递归释放必然爆栈。

use std::thread;

use copperlens_model::aperture::MacroExpr;
use copperlens_model::decimal::Decimal;

const LEVELS: usize = 1_000_000;

fn drop_on_small_stack(build: fn() -> MacroExpr) {
    let worker = thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || drop(build()))
        .expect("spawn worker thread");
    assert!(
        worker.join().is_ok(),
        "dropping the chain must not overflow"
    );
}

fn one() -> MacroExpr {
    MacroExpr::Num(Decimal {
        mantissa: 1,
        scale: 0,
    })
}

#[test]
fn macro_expr_drop_is_iterative_for_deep_chain() {
    drop_on_small_stack(|| {
        let mut e = one();
        for _ in 0..LEVELS {
            e = MacroExpr::Add(Box::new(e), Box::new(MacroExpr::Var(1)));
        }
        e
    });
}

#[test]
fn macro_expr_drop_is_iterative_for_deep_neg_chain() {
    drop_on_small_stack(|| {
        let mut e = one();
        for _ in 0..LEVELS {
            e = MacroExpr::Neg(Box::new(e));
        }
        e
    });
}
