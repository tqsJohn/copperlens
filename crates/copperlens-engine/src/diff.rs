//! diff：比较一个制造包的两个版本。所有者：TASK-006（骨架与两侧加载），各子模块见其所有者
//!
//! 管线（各阶段在对应子模块中实现）：
//!
//! 1. 两侧加载（[`side`]）：旧版本与新版本各自 `load_board`，诊断与 Blocked id 保持原样；输出前
//!    把诊断中的 path（span、证据 span、affected_outputs、resolve_with）加侧前缀 `old:` / `new:`，
//!    合并排序后重新分配 id，并给出 (侧, 原 id) → 最终 id 的映射；
//! 2. 层配对（[`pairing`]）：按层身份（角色、铜层序号、钻孔镀铜与跨度）配对，`--pair` 显式配对；
//! 3. 逐层对象匹配与铜 XOR（[`objects`]、[`matcher`]、[`fields`]、[`xor`]）：按 X2 键或精确几何
//!    匹配对象并比较字段，铜层 XOR 面积以区间给出；
//! 4. 钻孔池（[`drill`]）：按镀铜分池比较钻孔与槽孔；
//! 5. 记录全序与分页（[`output`]）：全部记录按确定的全序排列，以不透明游标分页。
//!
//! 预算（UD-12）：diff 两侧各用一个包级 WorkMeter（每侧 PACKAGE_WEIGHT_MAX），XOR 阶段另计且在
//! 分配前计费。这是‘每条命令一个包级 WorkMeter’约束的显式例外，只适用于 diff，不是通用规则：
//! 其他命令（含未来的组合命令）仍只用一个包级 WorkMeter。预算超限复用
//! measure_work_budget_exceeded，坐标溢出复用 arithmetic_overflow。
//!
//! 过渡态：输出接线（TASK-012）之前，[`run`] 完成参数校验与两侧加载后返回 not_implemented，不发布
//! 未完成的比较结果。

pub mod drill;
pub mod fields;
pub mod matcher;
pub mod objects;
pub mod output;
pub mod pairing;
pub mod side;
pub mod xor;

use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::DiffRequest;

use self::side::{load_side, Side};

/// 每页记录数的取值范围（与 query 相同）。
const LIMIT_MIN: u32 = 1;
const LIMIT_MAX: u32 = 1000;

/// `copperlens diff` / `pcb_diff`。
pub fn run(req: &DiffRequest) -> Result<CommandOutput, CommandError> {
    if !(LIMIT_MIN..=LIMIT_MAX).contains(&req.limit) {
        return Err(CommandError::invalid_args(format!(
            "argument 'limit' must be between {LIMIT_MIN} and {LIMIT_MAX}, got {}",
            req.limit
        )));
    }
    let _old = load_side(Side::Old, &req.old, &req.old_overrides)?;
    let _new = load_side(Side::New, &req.new, &req.new_overrides)?;
    Err(CommandError::not_implemented("diff"))
}
