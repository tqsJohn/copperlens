//! BoardModel。所有者：TASK-009
//!
//! 一个制造文件包的 L2 汇总：输入文件、各层的识别结果与解析结果、叠层顺序与 gbrjob 声明。

use crate::drill::DrillDoc;
use crate::graphics::GerberDoc;
use crate::layer::LayerIdentity;
use crate::nm::Nm;
use crate::result::ResultValue;
use crate::source::{FormatKind, SourceFileId};

/// 一个输入文件的摘要（不含文件内容）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardFile {
    pub id: SourceFileId,
    pub path: String,
    /// 嗅探结果；None 表示无法识别。
    pub format: Option<FormatKind>,
    pub sha256_hex: String,
    pub byte_len: u64,
    /// 格式无法识别，但扩展名或内容像钻孔文件：其中的孔没有计入任何孔数。
    pub suspected_drill: bool,
}

/// 一层的解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerContent {
    Gerber(GerberDoc),
    Drill(DrillDoc),
    /// 解析器没有产出文档。
    Unparsed,
}

/// 一层：来源文件、识别结果与解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardLayer {
    pub file: SourceFileId,
    pub path: String,
    pub identity: LayerIdentity,
    pub content: LayerContent,
}

/// gbrjob 中与板级事实相关的声明（只读透出，不做推断）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobFacts {
    pub path: String,
    pub generation_software: Option<String>,
    pub size_x: Option<Nm>,
    pub size_y: Option<Nm>,
    pub layer_number: Option<u32>,
    pub board_thickness: Option<Nm>,
    pub finish: Option<String>,
    /// MaterialStackup 中 Type 为 Copper（大小写不敏感）各层的 Thickness，按出现顺序；
    /// 未声明 MaterialStackup，或任一铜层缺 Thickness 时为空（不能断言“全部铜层”的厚度）。
    pub copper_thicknesses: Vec<Nm>,
    /// MaterialStackup 中 Type 为 SolderMask（大小写不敏感）各层声明的 Color，按出现顺序，经 PII 脱敏。
    pub soldermask_colors: Vec<String>,
}

/// 一个制造文件包的 L2 模型。
///
/// stack_order 是 layers 的下标按叠层从顶到底的顺序，无法确定时为 Blocked。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardModel {
    pub files: Vec<BoardFile>,
    pub layers: Vec<BoardLayer>,
    pub stack_order: ResultValue<Vec<usize>>,
    pub job: Option<JobFacts>,
}
