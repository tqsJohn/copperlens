//! clippy.toml 反向探针：故意调用被禁用的 i_overlay 路径。CI 的 clippy-ban-probe 作业断言
//! `cargo clippy -- -D warnings` 失败，且输出同时包含 disallowed method 与 disallowed type，
//! 以此证明禁用路径可以解析并且生效。

use i_overlay::core::overlay::Overlay;
use i_overlay::mesh::int::style::IntStrokeStyle;

pub fn probe() {
    let _overlay = Overlay::<i64>::new(16);
    let _style = IntStrokeStyle::<i64>::new(2);
}
