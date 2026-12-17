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

/// 单层 compose / 面积证书 / 线距之前的展平顶点估计上限（[`super::budget`]）：C2 的 1e6 输入边
/// × 4；GAP-1 语料（10,000 个 C0.6 flash + 134 条 C0.25 走线）约 1.3M，余量约 3 倍。超出时该层
/// copper_area / min_spacing 为 Blocked（measure_work_budget_exceeded），不调用布尔引擎。
pub const MEASURE_LAYER_VERTEX_MAX: u64 = 4_000_000;

/// 一次 measure 命令全部层累计的展平顶点估计上限：约 8 个满额层或 24 个 GAP-1 规模的层。
pub const MEASURE_PACKAGE_VERTEX_MAX: u64 = 32_000_000;

/// 单层线距的核心距离求值次数上限（图元对路径的岛阶段与半径循环、布尔路径的半径循环）：按 2e5 个
/// 基元 × 平均 8 个包围盒邻居 × (1 次合并 + ≤ 4 轮半径加倍) ≈ 8e6 的 2 倍取值。超出时该层
/// min_spacing 为 Blocked（measure_work_budget_exceeded）。
pub const SPACING_PAIR_EVAL_MAX: u64 = 16_000_000;
