//! audit 工作量预算（计费与准入）。所有者：TASK-006
//!
//! 一条 audit 命令只有一个 tick 主计数器，容量 = P(n_cu) + n_aux × package_ticks_per_layer（饱和），
//! P 为 [`Limits::package_ticks_for`]，n_cu 为参与审查的铜层数，n_aux 为需要合成的阻焊 / 丝印层数；
//! 不新增任何预算常量。计费顺序固定：铜层 → 阻焊层 → 丝印层（见 [`super::prepare`]）。
//!
//! 铜层阶段另有一个容量为 P(n_cu) 的子计数器：铜层的准入与结算原样调用 measure 的
//! [`admit`] / [`settle`]（线距口径：只看合成项），所以铜层的准入与 `measure --only min_spacing`
//! 逐层一致；铜层阶段结束（[`AuditBudget::end_copper_stage`]）时把子计数器的实际用量转入主计数器，
//! 之后的合成都对主计数器准入与结算。检查本身不另行计 tick：每个检查的预测准入就是它所用层在
//! prepare 中的合成准入，检查内的工作量由每个 scope 的配对求值计数封顶。
//!
//! 展开权重沿用一条命令唯一的包级 WorkMeter（PACKAGE_WEIGHT_MAX）。annotate 把该 meter 与已展开的
//! 图元交给 render，整条命令仍只有一个包级展开 meter。

use copperlens_geom::expand::Item;
use copperlens_geom::expand::{WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_model::diag::{Diagnostic, MeasureCode};
use copperlens_model::result::ResultValue;

use crate::load::ExpandedLayers;
use crate::measure::area::file_start;
use crate::measure::budget::{admit, settle, LayerCost, Limits, Refusal, Verdict};

/// audit 的工作量计数器：tick 主计数器、铜层阶段子计数器与包级展开权重。
#[derive(Debug, Clone)]
pub struct AuditBudget {
    /// 整条命令的 tick（容量 P(n_cu) + n_aux × package_ticks_per_layer）。
    main: WorkMeter,
    /// 铜层阶段的 tick（容量 P(n_cu)）；阶段结束时用量转入 main。
    copper: WorkMeter,
    /// 展开权重（上限 PACKAGE_WEIGHT_MAX）。
    expand: WorkMeter,
    /// 检查中展开、已计入 expand 的层的图元（交给后续阶段复用）。
    kept: ExpandedLayers,
    limits: Limits,
    copper_open: bool,
}

impl AuditBudget {
    /// n_cu = 0 时铜层容量仍为 P(0)（即 package_ticks 下限）。
    pub fn new(limits: &Limits, n_cu: usize, n_aux: usize) -> AuditBudget {
        let copper = limits.package_ticks_for(n_cu);
        let n_aux = u64::try_from(n_aux).unwrap_or(u64::MAX);
        let main = copper.saturating_add(n_aux.saturating_mul(limits.package_ticks_per_layer));
        AuditBudget {
            main: WorkMeter::new(main),
            copper: WorkMeter::new(copper),
            expand: WorkMeter::new(PACKAGE_WEIGHT_MAX),
            kept: ExpandedLayers::new(),
            limits: *limits,
            copper_open: true,
        }
    }

    /// 整条命令的 tick 容量。
    pub fn capacity(&self) -> u64 {
        self.main.limit()
    }

    /// 主计数器的余量（铜层阶段的用量在 [`AuditBudget::end_copper_stage`] 之后才计入）。
    pub fn remaining(&self) -> u64 {
        self.main.remaining()
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// 包级展开权重计数器（一条命令唯一）。
    pub fn expand_meter(&mut self) -> &mut WorkMeter {
        &mut self.expand
    }

    /// 保留一层已展开（已计入展开 meter）的图元供后续阶段复用；同一 path 重复存入时保留第一次。
    pub fn keep_expanded(&mut self, path: &str, items: ResultValue<Vec<Item>>) {
        self.kept.entry(path.to_owned()).or_insert(items);
    }

    /// 交出包级展开 meter 与 [`AuditBudget::keep_expanded`] 保留的图元。
    pub fn into_expansion(self) -> (WorkMeter, ExpandedLayers) {
        (self.expand, self.kept)
    }

    /// 一次合成的准入（纯函数，不计费）：单层 tick / 字节上限，加上当前阶段计数器的已结算余量 > 0。
    pub fn admit_compose(&self, cost: &LayerCost) -> Result<(), Refusal> {
        match admit(cost, false, true, self.meter(), &self.limits).spacing {
            Verdict::Refused(r) => Err(r),
            // spacing 已请求，不会是 NotWanted
            Verdict::Run | Verdict::NotWanted => Ok(()),
        }
    }

    /// 合成之后按实际结算（composed 为 false 时计 0）；返回未截断的结算 tick。
    pub fn settle_compose(&mut self, cost: &LayerCost, composed: bool) -> u64 {
        let meter = if self.copper_open {
            &mut self.copper
        } else {
            &mut self.main
        };
        settle(cost, composed, None, meter)
    }

    /// 结束铜层阶段：子计数器的实际用量转入主计数器，此后的准入与结算都作用在主计数器上。只调用一次。
    pub fn end_copper_stage(&mut self) {
        debug_assert!(self.copper_open, "the copper stage ends only once");
        if self.copper_open {
            // copper 用量 ≤ P(n_cu) ≤ main 容量，且 main 此前未计费
            let charged = self.main.charge(self.copper.used());
            debug_assert!(charged.is_ok());
            self.copper_open = false;
        }
    }

    fn meter(&self) -> &WorkMeter {
        if self.copper_open {
            &self.copper
        } else {
            &self.main
        }
    }
}

/// 预算拒绝的阻断诊断（measure_work_budget_exceeded）：`what` 为被拒绝的工作（如 "composition"），
/// path 为 None 时不带 span；outputs 为被阻断的 audit 输出。
pub fn budget_exceeded(
    path: Option<&str>,
    what: &str,
    refusal: Refusal,
    limits: &Limits,
    outputs: Vec<String>,
) -> Diagnostic {
    let subject = match path {
        Some(path) => format!("{what} of layer {path}"),
        None => what.to_owned(),
    };
    let message = match refusal {
        Refusal::LayerTicks { needed } => format!(
            "{subject} needs an estimated {needed} ticks, above the per-layer limit {}",
            limits.layer_ticks
        ),
        Refusal::LayerBytes { needed } => format!(
            "{subject} needs an estimated {needed} bytes, above the per-layer limit {}",
            limits.layer_bytes
        ),
        Refusal::Package { needed, remaining } => format!(
            "{subject} was refused: the audit package budget is exhausted (estimated {needed} ticks, {remaining} remaining)"
        ),
    };
    let d = Diagnostic::new(MeasureCode::WorkBudgetExceeded, message);
    let d = match path {
        Some(path) => d.with_span(file_start(path)),
        None => d,
    };
    d.blocking(outputs)
}

#[cfg(test)]
mod tests {
    use copperlens_model::diag::{DiagCode, MeasureCode};

    use super::{budget_exceeded, AuditBudget};
    use crate::measure::budget::{LayerCost, Limits, Refusal};

    /// 合成 tick 为 410 × edges 的成本。
    fn cost(edges: u64) -> LayerCost {
        LayerCost {
            edges,
            compose_complete: true,
            ..LayerCost::default()
        }
    }

    #[test]
    fn capacity_is_copper_cap_plus_aux_quota() {
        let d = Limits::DEFAULT;
        assert_eq!(AuditBudget::new(&d, 6, 4).capacity(), 140_000_000_000);
        assert_eq!(AuditBudget::new(&d, 8, 0).capacity(), 112_000_000_000);
        assert_eq!(AuditBudget::new(&d, 0, 2).capacity(), 97_000_000_000);
        let u = Limits::UNBOUNDED;
        assert_eq!(AuditBudget::new(&u, 3, 3).capacity(), u64::MAX);
    }

    #[test]
    fn copper_stage_uses_its_own_cap() {
        let limits = Limits {
            package_ticks: 1_000,
            package_ticks_per_layer: 500,
            ..Limits::DEFAULT
        };
        let mut b = AuditBudget::new(&limits, 1, 2);
        assert_eq!(b.capacity(), 2_000);
        assert_eq!(b.admit_compose(&cost(1)), Ok(()));
        assert_eq!(b.settle_compose(&cost(1), true), 410);
        // 结算超过铜层子上限时只计到子上限为止，之后铜层按包级拒绝
        assert_eq!(b.settle_compose(&cost(3), true), 1_230);
        assert_eq!(
            b.admit_compose(&cost(1)),
            Err(Refusal::Package {
                needed: 410,
                remaining: 0
            })
        );
        assert_eq!(b.remaining(), 2_000);
        b.end_copper_stage();
        assert_eq!(b.remaining(), b.capacity() - 1_000);
        assert_eq!(b.admit_compose(&cost(1)), Ok(()));
        assert_eq!(b.settle_compose(&cost(1), false), 0);
        assert_eq!(b.settle_compose(&cost(2), true), 820);
        assert_eq!(b.remaining(), 180);
    }

    #[test]
    fn end_copper_stage_moves_copper_usage() {
        let mut b = AuditBudget::new(&Limits::DEFAULT, 2, 1);
        b.settle_compose(&cost(1_000), true);
        b.settle_compose(&cost(7), true);
        b.end_copper_stage();
        assert_eq!(b.remaining(), b.capacity() - 410 * 1_007);
    }

    #[test]
    fn per_layer_limits_refuse_before_the_package() {
        let limits = Limits {
            layer_ticks: 409,
            ..Limits::DEFAULT
        };
        let b = AuditBudget::new(&limits, 1, 0);
        assert_eq!(
            b.admit_compose(&cost(1)),
            Err(Refusal::LayerTicks { needed: 410 })
        );
    }

    #[test]
    fn budget_exceeded_blocks_the_given_outputs() {
        let limits = Limits::DEFAULT;
        let outputs = vec!["layer:a.gbr/audit/copper_spacing".to_owned()];
        let d = budget_exceeded(
            Some("a.gbr"),
            "composition",
            Refusal::LayerTicks { needed: 7 },
            &limits,
            outputs.clone(),
        );
        assert_eq!(d.code, DiagCode::from(MeasureCode::WorkBudgetExceeded));
        assert_eq!(d.affected_outputs, outputs);
        assert_eq!(d.spans.len(), 1);
        assert_eq!(
            d.message,
            format!(
                "composition of layer a.gbr needs an estimated 7 ticks, above the per-layer limit {}",
                limits.layer_ticks
            )
        );
        let d = budget_exceeded(
            None,
            "composition",
            Refusal::Package {
                needed: 9,
                remaining: 0,
            },
            &limits,
            Vec::new(),
        );
        assert!(d.spans.is_empty());
        assert_eq!(
            d.message,
            "composition was refused: the audit package budget is exhausted (estimated 9 ticks, 0 remaining)"
        );
    }
}
