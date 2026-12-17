//! 展开的成本模型：图元权重、包级计数器 [`WorkMeter`] 与常量。
//!
//! 权重单位 ≈ 一个 Item 头或一个顶点 / 线段：
//!
//! - Circle / Stroke / ArcStroke：1；
//! - Polygon：1 + 顶点数；
//! - Region：1 + Σ 轮廓 (1 + 线段数)；
//! - Group（宏、带孔光圈）：1 + Σ 部件权重。部件经 Arc 按 GroupKey 共享、只存一份，但 render /
//!   measure 对每次 flash 都处理全部部件，所以每次 flash 都按全部部件计费（flash × parts）。
//!
//! 内存推导：`size_of::<Item>()` 按字段推算为 176 B（Shape 最大变体 Group = GroupKey 96 B + at
//! 16 B + Arc<[_]> 16 B = 128 B；ItemOrigin 40 B；Polarity 1 B；16 字节对齐），review 实测约
//! 172 B / item；Segment 56 B、Contour 头 64 B、Point 16 B、Group 部件 (Exposure, Shape) 144 B。
//! 因此展开结果的存储字节 ≤ 192 B × 权重（192 为 Item 的保守上界）。
//!
//! - `ExpandBudget::max_weight` = 8_000_000（单层）：最坏 8e6 × 192 B ≈ 1.54 GB（全是权重 1 的
//!   圆，对抗输入），线段为主的层约 8e6 × 56 B ≈ 0.45 GB；不高于此前按图元数接受的单层上限
//!   （1e7 items × ~172 B ≈ 1.7 GB）。
//! - [`PACKAGE_WEIGHT_MAX`] = 16_000_000 = 2 × max_weight（一条命令）：累计展开不超过两层满额；
//!   逐层释放时 inspect / query 的峰值为一层；render 需要同时保留所选层，最坏约
//!   16e6 × 192 B ≈ 3.1 GB（对抗输入）。
//! - 合法规模远在预算内：KiCad RoundRect 宏 flash 权重约 30，单层可容纳约 26 万个这样的焊盘；
//!   单层 10,000 个圆焊盘 + 134 条走线的语料权重 10,134；1e6 边的 region 语料约 1e6。
//! - [`MACRO_PRIMITIVES_MAX`] = 4096：常见宏（KiCad RoundRect 9 条、Eagle OC8 1 条）远低于此；
//!   上限保证一次宏求值的分配 ≤ 约 4096 × 4 部件 × 144 B ≈ 2.4 MB。

use super::item::{Item, Shape};

/// 一条命令内跨层累计的展开权重上限（[`WorkMeter`] 的包级上限）。
pub const PACKAGE_WEIGHT_MAX: u64 = 16_000_000;

/// 一个宏模板的原语条数上限；超出时不求值，输出 geom_macro_too_large。
pub const MACRO_PRIMITIVES_MAX: usize = 4096;

/// [`WorkMeter::charge`] 的失败：计费 requested 会使 used 超过 limit。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetExhausted {
    pub limit: u64,
    pub used: u64,
    pub requested: u64,
}

/// 包级展开权重计数器：同一条命令的各层共用一个，计费单调、不退还。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkMeter {
    limit: u64,
    used: u64,
}

impl WorkMeter {
    pub fn new(limit: u64) -> Self {
        WorkMeter { limit, used: 0 }
    }

    /// 原子计费：used + w 超过 limit（或溢出）时返回 Err，used 不变。
    pub fn charge(&mut self, w: u64) -> Result<(), BudgetExhausted> {
        match self.used.checked_add(w) {
            Some(n) if n <= self.limit => {
                self.used = n;
                Ok(())
            }
            _ => Err(BudgetExhausted {
                limit: self.limit,
                used: self.used,
                requested: w,
            }),
        }
    }

    pub fn remaining(&self) -> u64 {
        self.limit - self.used
    }

    pub fn limit(&self) -> u64 {
        self.limit
    }

    pub fn used(&self) -> u64 {
        self.used
    }
}

/// 形状的展开权重（见模块文档），饱和加法。
pub fn shape_weight(shape: &Shape) -> u64 {
    match shape {
        Shape::Circle { .. } | Shape::Stroke { .. } | Shape::ArcStroke { .. } => 1,
        Shape::Polygon { vertices } => 1u64.saturating_add(len(vertices.len())),
        Shape::Region { contours, .. } => contours
            .iter()
            .map(|c| 1u64.saturating_add(len(c.segments.len())))
            .fold(1, u64::saturating_add),
        Shape::Group { parts, .. } => parts
            .iter()
            .map(|(_, part)| shape_weight(part))
            .fold(1, u64::saturating_add),
    }
}

/// 图元的展开权重：[`shape_weight`]。
pub fn item_weight(item: &Item) -> u64 {
    shape_weight(&item.shape)
}

fn len(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}
