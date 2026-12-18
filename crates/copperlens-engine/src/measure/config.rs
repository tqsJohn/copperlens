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

/// 单层线距的核心距离求值次数上限（图元对路径的岛阶段与半径循环、布尔路径的半径循环）：按 2e5 个
/// 基元 × 平均 8 个包围盒邻居 × (1 次合并 + ≤ 4 轮半径加倍) ≈ 8e6 的 2 倍取值。超出时该层
/// min_spacing 为 Blocked（measure_work_budget_exceeded）。
pub const SPACING_PAIR_EVAL_MAX: u64 = 16_000_000;

// 以下为 measure 工作量计量（TASK-007，[`super::budget`]）的计划决策常量，不是 sd-decide 的 spike 结论：
// 其中证书两项权重与 CERT_WORK_MAX 为用户裁定值，按 spike 消费规则登记到 docs/spikes/S-D.md 的
// ## Decision 段（带 spike 记录行）；其余为 TASK-009 的标定值（权重只用真实语料拟合、对抗语料只验证
// 阻断）。标定结果见 S-D.md 的 measure 工作量计量（plan 登记）。tick 为参考机（本机 release，
// lto = fat，热点包 opt-level 3）上的预测 ns。

/// 合成（i_overlay）每个 overlay 单位（边 + 扫描分段 + 2·交点）的预测 ns；初值区间 300–1500。标定结果
/// 410：真实语料 min_spacing 运行满足“预测 ≥ 0.8 × 实测”的最小值（GAP-1 需 406）向上取 2 位有效数字。
pub const MEASURE_TICKS_PER_OVERLAY_UNIT: u64 = 410;

// spike: MEASURE_TICKS_PER_CERT_EDGE=800
/// 面积证书每条证书边（E + X_cert：采样、点查询、C4，不含行桶访问）的预测 ns；初值区间 800–4000。
/// 800 为用户裁定（RT-B1 (a′) 续跑）：按模型计价口径 cert_ns = CE·(E + X_cert) + WV·证书实际工作量，
/// 6 个 zig / stripes 语料在 CE ∈ [800, 4000]、WV ∈ [5, 35] 内按相对误差约束拟合（无约束最小二乘得
/// CE < 0，不可用），拟合数据与来源见 docs/spikes/S-D.md 的 measure 工作量计量（plan 登记）。
pub const MEASURE_TICKS_PER_CERT_EDGE: u64 = 800;

// spike: MEASURE_TICKS_PER_WINDING_VISIT=26
/// 面积证书每次环绕访问 / 叶检查 / C4 候选命中的预测 ns；初值区间 5–40。26 为同一约束拟合（用户裁定）。
pub const MEASURE_TICKS_PER_WINDING_VISIT: u64 = 26;

/// 合成每个 overlay 单位的预测峰值增量字节；初值区间 100–250。标定结果 130：真实语料 min_spacing 的
/// RSS 要求 ≥ 116，另须 > 122 使 A3（grid 2000，实测 4.63 GB）的合成字节超过单层上限而在预检被挡。
pub const MEASURE_BYTES_PER_OVERLAY_UNIT: u64 = 130;

/// 面积证书每条证书边的预测峰值增量字节；初值区间 300–700。标定结果 300：真实语料 copper_area 的 RSS
/// 要求 ≥ 263（GAP-1），取初值区间下端。
pub const MEASURE_BYTES_PER_CERT_EDGE: u64 = 300;

/// 单层时长目标（tick）：25 s（用户裁定保持）；初值区间 15–30 s。超出时该层 copper_area / min_spacing
/// （按阶段）为 Blocked（measure_work_budget_exceeded），不调用布尔引擎。标定结果：真实语料最大预测为
/// z50k 的 0.845 × 上限（余量判据 ≤ 0.95），A4（stripes 60000）预测 1.05 × 上限，在预检被挡。
pub const MEASURE_LAYER_TICKS_MAX: u64 = 25_000_000_000;

/// 单层峰值内存目标（字节）：4 GiB（UDP-2）；初值区间 2–4 GiB。标定结果：真实语料最大预测为 z50k 的
/// 0.81 × 上限。
pub const MEASURE_LAYER_BYTES_MAX: u64 = 4_294_967_296;

/// 一条 measure 命令累计时长目标（tick）的下限：69 s；初值区间 45–90 s。包级上限为
/// P(n) = max(MEASURE_PACKAGE_TICKS_MAX, n × [`MEASURE_PACKAGE_TICKS_PER_LAYER`])，n 为本命令参与测量的
/// 铜层数（ISS-20261218-017）；n ≤ 4 时 P(n) 即本值。只约束 CPU：各层图元测完即释放，内存由单层字节
/// 上限约束。标定结果：按实际结算（TASK-003，[`super::budget::settle`]），pkg6（6 × zig 28000 3000）
/// 单层结算 S = 合成 2,097,051,600 + 800 × 4,190,880 + 26 × 288,660,920 = 12,954,939,520，前 5 层 5S，
/// P_min = ⌈5S / 0.95⌉ = 68,183,892,211 向上取 2 位有效数字 = 69e9，P = max(60e9, P_min)（EC-2）；
/// pkgp（6 × pour 18 5）单层结算 4,408,104,616，R8（3 层 zig 28000）同 pkg6 单层，均放行。
pub const MEASURE_PACKAGE_TICKS_MAX: u64 = 69_000_000_000;

/// 包级上限的每层配额（tick）：14 s；登记区间 10–25 s（不超过单层时长目标）。取值 ⌈S / 0.95⌉ =
/// 13,636,778,442 向上取 2 位有效数字 = 14e9（S 同上）：同密度 n 层包前 n − 1 层结算 (n − 1)·S <
/// n × 14e9 恒成立，第 n 层仍有余量准入，任意层数都放行（pkg8 = 8 × zig 28000 3000 由
/// scripts/ci/measure-package.sh 守护）。总时长上限随层数线性增长（参考机约 14 s / 层）。
pub const MEASURE_PACKAGE_TICKS_PER_LAYER: u64 = 14_000_000_000;

// spike: CERT_WORK_MAX=1200000000
/// 面积证书实际访问型工作量上限（单位：一次环绕访问 / 叶检查 / C4 候选命中，即 CertStats::work）：
/// 超出时 copper_area 为 Blocked（measure_work_budget_exceeded，不降级为 empirical）。RT-B1 按 (a′)：
/// stripes 类对抗输入由预检阻断，本闸门只作安全网；取可行区间
/// [2 × 真实语料最大证书工作量, ⌊1.5 × MEASURE_LAYER_TICKS_MAX / MEASURE_TICKS_PER_WINDING_VISIT⌋)
/// 内的几何中点按 2 位有效数字取整（实测值见 budget.rs 模块文档的 CERT_FEASIBILITY 行）；初值区间
/// 2e8–2.4e9。换算规则 CERT_WORK_MAX × MEASURE_TICKS_PER_WINDING_VISIT ≤ 1.5 × MEASURE_LAYER_TICKS_MAX；
/// “真实语料 ≤ 0.5 × CERT_WORK_MAX”由 TASK-009 保证。
pub const CERT_WORK_MAX: u64 = 1_200_000_000;
