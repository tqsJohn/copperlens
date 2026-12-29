//! BoardModel。所有者：TASK-009
//!
//! 一个制造文件包的 L2 汇总：输入文件、各层的识别结果与解析结果、叠层顺序与 gbrjob 声明。

use crate::drill::DrillDoc;
use crate::graphics::GerberDoc;
use crate::layer::{LayerIdentity, LayerRole};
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
    /// 孔没有计入孔数的钻孔文件与像钻孔的文件（path，各有一条 ingest_suspected_drill）。
    pub uncounted_drills: Vec<String>,
}

impl BoardModel {
    /// 可能漏读钻孔的文件：[`BoardModel::uncounted_drills`]，以及孔数不可信的 Excellon 层。为空时没有发现漏读的
    /// 线索；不为空时孔数不可信，由全部孔得出的最小环宽不能给出。
    pub fn drill_gaps(&self) -> Vec<&str> {
        let untrusted = self.layers.iter().filter(|l| match &l.content {
            LayerContent::Drill(doc) => !doc.counts_trusted,
            LayerContent::Gerber(_) | LayerContent::Unparsed => false,
        });
        self.uncounted_drills
            .iter()
            .map(String::as_str)
            .chain(untrusted.map(|l| l.path.as_str()))
            .collect()
    }

    /// diff 与 query 可能漏读钻孔的文件：[`BoardModel::drill_gaps`] 中除去 Gerber 钻孔层，它们的图元在这两处按孔读取。
    pub fn unread_drills(&self) -> Vec<&str> {
        let is_read = |path: &str| {
            self.layers.iter().any(|l| {
                l.path == path
                    && matches!(l.content, LayerContent::Gerber(_))
                    && l.identity.role.known() == Some(&LayerRole::Drill)
            })
        };
        let mut gaps = self.drill_gaps();
        gaps.retain(|path| !is_read(path));
        gaps
    }
}
