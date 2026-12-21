//! inspect。所有者：TASK-014
//!
//! 板级事实（AC1）：输入文件、铜层数与叠层、板框、gbrjob 声明、孔数与孔径分布，以及每层的识别
//! 来源（全部 claims）、极性、单位与坐标格式、TF 属性、包围盒、对象统计、aperture 统计与钻孔格式。
//!
//! 流程：[`load_board`] → [`summarize_layers`]（逐层展开、汇总后立即释放图元，各层共用一个包级
//! 计数器；只展开，不做布尔与多边形化）→ 板框 → 组装 data。
//! 无法确定的字段为 null，原因、候选与消歧参数在诊断中；回显的文件文本经 PII 脱敏。
//! 每层的 X2 计数（网络 / 元件 / 焊盘）在同一次展开中由行有效属性派生（[`crate::x2::collect_layer_x2`]），
//! 按原始值去重：PII 值在 query 输出中脱敏后可能合并，此时 query 侧按输出值去重会少于 inspect 计数。
//! flatten_tolerance_nm 为 null（inspect 不离散）。

pub(crate) mod data;
mod outline;
pub(crate) mod pii;

use copperlens_geom::expand::{WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_model::diag::{assign_ids, sort_diagnostics};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::InspectRequest;

use crate::load::{load_board, summarize_layers, LoadedBoard};

/// `copperlens inspect` / `pcb_inspect`。
pub fn run(req: &InspectRequest) -> Result<CommandOutput, CommandError> {
    let LoadedBoard {
        board,
        mut diagnostics,
    } = load_board(&req.inputs, &req.overrides)?;
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let geometry = summarize_layers(&board, &mut meter);
    diagnostics.extend(
        geometry
            .iter()
            .flatten()
            .flat_map(|g| g.diagnostics.iter().cloned()),
    );
    let (outline, outline_diags) = outline::outline_of(&board, &geometry);
    diagnostics.extend(outline_diags);
    let (data, data_diags) = data::inspect_data(&board, &geometry, outline);
    diagnostics.extend(data_diags);
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    CommandOutput::new(&data, diagnostics)
}
