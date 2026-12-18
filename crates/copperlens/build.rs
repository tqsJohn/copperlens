//! 构建时从工作区 Cargo.lock 派生 i_overlay 版本，供 doctor 报告。所有者：TASK-006
//!
//! 输出 `COPPERLENS_I_OVERLAY_VERSION`；Cargo.lock 缺失、不含 i_overlay 或含多个版本时构建失败，
//! 不回退到手写字符串。

use std::path::Path;

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let lock_path = Path::new(&manifest_dir).join("../../Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock_path.display());
    println!("cargo:rerun-if-changed=build.rs");
    let lock = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", lock_path.display()));
    let versions = package_versions(&lock, "i_overlay");
    let [version] = versions.as_slice() else {
        panic!(
            "expected exactly one i_overlay package in {}, found versions {versions:?}",
            lock_path.display()
        );
    };
    println!("cargo:rustc-env=COPPERLENS_I_OVERLAY_VERSION={version}");
}

/// Cargo.lock 中所有名为 `name` 的 `[[package]]` 的版本。
fn package_versions<'a>(lock: &'a str, name: &str) -> Vec<&'a str> {
    let name_line = format!("name = \"{name}\"");
    lock.split("[[package]]")
        .skip(1)
        .filter(|block| block.lines().any(|line| line.trim() == name_line))
        .filter_map(|block| {
            block.lines().find_map(|line| {
                line.trim()
                    .strip_prefix("version = \"")
                    .and_then(|rest| rest.strip_suffix('"'))
            })
        })
        .collect()
}
