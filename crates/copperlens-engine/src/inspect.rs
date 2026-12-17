//! inspect。所有者：TASK-014
//!
//! 板级事实（AC1）：输入文件、铜层数与叠层、板框、gbrjob 声明、孔数与孔径分布，以及每层的识别
//! 来源（全部 claims）、极性、单位与坐标格式、TF 属性、包围盒、对象统计、aperture 统计与钻孔格式。
//!
//! 流程：[`load_board`] → [`expand_layers`]（只展开，不做布尔与多边形化）→ 板框 → 组装 data。
//! 无法确定的字段为 null，原因、候选与消歧参数在诊断中；回显的文件文本经 PII 脱敏。
//! flatten_tolerance_nm 为 null（inspect 不离散）。

mod data;
mod outline;
pub(crate) mod pii;

use copperlens_model::diag::{assign_ids, sort_diagnostics};
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::InspectRequest;

use crate::load::{expand_layers, load_board, LoadedBoard};

/// `copperlens inspect` / `pcb_inspect`。
pub fn run(req: &InspectRequest) -> Result<CommandOutput, CommandError> {
    let LoadedBoard {
        board,
        mut diagnostics,
    } = load_board(&req.inputs, &req.overrides)?;
    let expanded = expand_layers(&board);
    diagnostics.extend(
        expanded
            .iter()
            .flatten()
            .flat_map(|e| e.diagnostics.iter().cloned()),
    );
    let (outline, outline_diags) = outline::outline_of(&board, &expanded);
    diagnostics.extend(outline_diags);
    let (data, pii_diags) = data::inspect_data(&board, &expanded, outline);
    diagnostics.extend(pii_diags);
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    CommandOutput::new(&data, diagnostics)
}
