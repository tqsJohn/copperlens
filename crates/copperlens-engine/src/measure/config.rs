//! measure 的 spike 常量与阈值。所有者：TASK-016
//!
//! 记录行 `// spike: <键>=<值>` 与 docs/spikes/S-D.md 的 ## Decision 段、docs/spikes/S-A.md 的
//! ## Measurements 段逐字对应，由 tests/measure_spike_constants.rs 校验。

use copperlens_model::decimal::Decimal;
use copperlens_model::interval::BoundKind;

// spike: AREA_BOUND_KIND=certified
/// copper_area 的界类型：certified = 逐层用 S-D 选定的事后证书（C4）确认布尔取整误差，证书不成立
/// 的层降级为 empirical（见 [`super::certificate`]）。
pub const AREA_BOUND_KIND: BoundKind = BoundKind::Certified;

// spike: UNCERTAIN_D_FACTOR=2
/// D5-4 的系数：value ≤ UNCERTAIN_D_FACTOR · D 时 uncertain（十进制原文精确保存，比较用有理数）。
pub const UNCERTAIN_D_FACTOR: Decimal = Decimal {
    mantissa: 2,
    scale: 0,
};

// spike: D_OBS_PER_S_NM_CEIL=1
/// empirical 区间使用的布尔取整位移界 D（nm）= max(1, D_OBS_PER_S_NM_CEIL)，取自 S-A 的
/// ## Measurements 段（SCALE_S 下 ⌈max D_obs / S⌉ nm）。
pub const D_EMP_NM: i64 = 1;

/// D5-4：长度区间下界小于 1 µm 时 uncertain。
pub const UNCERTAIN_LOWER_NM: i64 = 1_000;

// spike: CERT_D_MAX_NM=4
/// 面积证书（C4，[`super::certificate`]）接受的最大取整位移 d（nm）：证书求出的 d_cert >
/// CERT_D_MAX_NM 时该层降级为 empirical（d = D_EMP_NM），并输出 measure_area_certificate_failed。
/// d_cert ∈ (D_EMP_NM, CERT_D_MAX_NM] 时 certified 区间比 empirical 宽（bound_kind 表示证据强度，
/// 不表示区间宽度），依据见 docs/spikes/S-D.md。
pub const CERT_D_MAX_NM: i64 = 4;

// spike: ANALYTIC_COORD_BOUND_NM=536870912
/// 线距“图元对”路径的坐标范围：层外包框边长超过它时改走布尔路径。= 2^29 nm（≈ 536.9 mm），
/// 推导见 docs/spikes/S-D.md。
pub const ANALYTIC_COORD_BOUND_NM: i64 = 1 << 29;
