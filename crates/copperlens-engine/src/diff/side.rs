//! diff 两侧加载与侧前缀。所有者：TASK-006
//!
//! - [`load_side`]：一侧的 `load_board`（只传该侧去掉前缀的覆盖参数），board 与诊断保持原样（path
//!   不带前缀），并为该侧建一个容量为 `PACKAGE_WEIGHT_MAX` 的包级 `WorkMeter`（UD-12：diff 两侧各一个，
//!   见 `crate::diff` 模块文档；本文件是 diff 中唯一创建包级计数器的地方）；加载错误保留
//!   error_code，message 前加 `"old revision: "` / `"new revision: "`；
//! - [`relabel`]：把一条诊断的结构化 path 加侧前缀：spans 与候选证据的 span、候选 interpretation
//!   的 `"path"`、affected_outputs（`<scope>:<rest>` → `<scope>:<side>:<rest>`）、按文件覆盖参数的
//!   resolve_with（`<side>:<file>=<value>`）；message 原文不改写（已知限制 ISS-20261220-021）；
//! - [`merge_side_diagnostics`]：两侧诊断 relabel 后合并（先 old 后 new），按
//!   `diag::sort_key` 稳定排序、assign_ids，并给出 (侧, 原 id) → 最终 id 的 [`IdMap`]，供后续阶段
//!   改写 board 中 Blocked 引用的 id。
//!
//! 这些 id 在 diff 后续阶段追加诊断、信封统一 sort_diagnostics + assign_ids 之后保持不变：id 只取决于
//! (code, 首个 span 的 path, byte_start) 与同一基 id 的诊断在稳定排序后的相对次序。diff 后续阶段的
//! 诊断 code 与 load 阶段不相交（diff_*、measure_work_budget_exceeded、展开阶段的 geom_* 与
//! json_integer_out_of_range 只落在 Gerber 层 path 上，而 load 阶段的 json_integer_out_of_range
//! 只落在钻孔与 job 文件上），所以与这些 load 诊断同基 id 的诊断只有它们自己；稳定排序不改变排序键
//! 相同者的相对次序，重算得到同一组 id。

use std::collections::BTreeMap;
use std::path::PathBuf;

use copperlens_geom::expand::{WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_model::board::BoardModel;
use copperlens_model::diag::{assign_ids, sort_key, DiagId, Diagnostic, ResolveArg};
use copperlens_model::source::FileOverride;
use copperlens_spec::command_spec::FILE_OVERRIDE_ARGS;
use copperlens_spec::envelope::CommandError;

use crate::load::{load_board, LoadedBoard};

/// 版本的一侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Old,
    New,
}

impl Side {
    /// 侧名（affected_outputs 中 scope 之后的一段）：`"old"` / `"new"`。
    pub const fn name(self) -> &'static str {
        match self {
            Side::Old => "old",
            Side::New => "new",
        }
    }

    /// path 的侧前缀：`"old:"` / `"new:"`。
    pub const fn prefix(self) -> &'static str {
        match self {
            Side::Old => "old:",
            Side::New => "new:",
        }
    }

    /// 带侧前缀的 path。
    pub fn label(self, path: &str) -> String {
        format!("{}{path}", self.prefix())
    }
}

/// 一侧的加载结果。board 与 diagnostics 与 `load_board` 的结果相同（path 不带前缀）；meter 是该侧
/// 的包级展开计数器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBoard {
    pub side: Side,
    pub board: BoardModel,
    pub overrides: Vec<FileOverride>,
    pub diagnostics: Vec<Diagnostic>,
    pub meter: WorkMeter,
}

/// 加载一侧（见模块文档）。
pub fn load_side(
    side: Side,
    inputs: &[PathBuf],
    overrides: &[FileOverride],
) -> Result<SideBoard, CommandError> {
    let LoadedBoard { board, diagnostics } = load_board(inputs, overrides).map_err(|e| {
        CommandError::new(e.code, format!("{} revision: {}", side.name(), e.message))
    })?;
    Ok(SideBoard {
        side,
        board,
        overrides: overrides.to_vec(),
        diagnostics,
        meter: WorkMeter::new(PACKAGE_WEIGHT_MAX),
    })
}

/// 把诊断中的结构化 path 加侧前缀（见模块文档）；id 与 message 不变。
pub fn relabel(side: Side, d: &mut Diagnostic) {
    for span in &mut d.spans {
        span.path = side.label(&span.path);
    }
    for candidate in &mut d.candidates {
        for evidence in &mut candidate.evidence {
            if let Some(span) = &mut evidence.provenance.span {
                span.path = side.label(&span.path);
            }
        }
        if let Some(path) = candidate.interpretation.get_mut("path") {
            *path = side.label(path);
        }
    }
    for output in &mut d.affected_outputs {
        if let Some((scope, rest)) = output.split_once(':') {
            *output = format!("{scope}:{}:{rest}", side.name());
        }
    }
    for resolve in &mut d.resolve_with {
        if !FILE_OVERRIDE_ARGS.iter().any(|a| a.name == resolve.arg) {
            continue;
        }
        if let Some((file, value)) = resolve.value.split_once('=') {
            *resolve = ResolveArg::file_override(&resolve.arg, &side.label(file), value);
        }
    }
}

/// (侧, load 阶段的原 id) → 合并后的 id。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdMap {
    ids: BTreeMap<(Side, DiagId), DiagId>,
}

impl IdMap {
    /// 一侧原 id 对应的最终 id；不是该侧 load 阶段的 id 时为 None。
    pub fn get(&self, side: Side, original: &DiagId) -> Option<&DiagId> {
        self.ids.get(&(side, original.clone()))
    }

    /// 逐个映射一侧的 Blocked id 列表（保持顺序），跳过不认识的 id。
    pub fn map(&self, side: Side, ids: &[DiagId]) -> Vec<DiagId> {
        ids.iter()
            .filter_map(|id| self.get(side, id))
            .cloned()
            .collect()
    }
}

/// 两侧诊断 relabel 后合并、稳定排序并重新分配 id，返回合并后的诊断与 id 映射（见模块文档）。
pub fn merge_side_diagnostics(old: &SideBoard, new: &SideBoard) -> (Vec<Diagnostic>, IdMap) {
    let mut tagged: Vec<(Side, DiagId, Diagnostic)> = [old, new]
        .into_iter()
        .flat_map(|board| {
            board.diagnostics.iter().map(|d| {
                let mut d = d.clone();
                relabel(board.side, &mut d);
                (board.side, d.id.clone(), d)
            })
        })
        .collect();
    tagged.sort_by(|a, b| sort_key(&a.2).cmp(&sort_key(&b.2)));
    let (origins, mut diagnostics): (Vec<(Side, DiagId)>, Vec<Diagnostic>) = tagged
        .into_iter()
        .map(|(side, id, d)| ((side, id), d))
        .unzip();
    assign_ids(&mut diagnostics);
    let ids = origins
        .into_iter()
        .zip(&diagnostics)
        .map(|(origin, d)| (origin, d.id.clone()))
        .collect();
    (diagnostics, IdMap { ids })
}
