//! L1→L2 加载编排（调用各 Importer）。所有者：TASK-014
//!
//! [`load_board`] 是 inspect / query / measure / render 共用的装载入口：
//!
//! 1. `ingest_paths` 读入全部输入；[`IngestError`] 经 `From` 原样转为 [`CommandError`]；
//! 2. 校验按文件覆盖参数（先于任何解析）：file 逐字节等于某个输入 path，参数适用于该文件的格式，
//!    取值合法，同一 (file, arg) 只出现一次；任一不满足 → invalid_args；
//! 3. 按嗅探格式调用 Gerber / Excellon / gbrjob 的 Importer（只传本文件的覆盖），无法识别的文件
//!    只登记为 BoardFile。Allegro 文件头写明 `Mode: Negative` 的底片，图像极性与 %IPNEG 一样不能确定
//!    （[`block_negative_film`]）。孔没有计入孔数的钻孔文件（[`uncounted_drills`]）各出一条
//!    ingest_suspected_drill：
//!    - 格式未识别，而扩展名为钻孔专用（[`DRILL_EXTENSIONS`]）或内容含坐标行（`sniff::looks_like_drill`）的
//!      文件。只凭扩展名命中的有两种例外：二进制 .DRL，在同一目录（含 zip 内目录）有主干同名、或同名后接
//!      [`ALTIUM_SPLITS`]、至少计入一个孔或槽的 .txt Excellon 文件，是同一批孔的另一种编码（Altium）；内容确定没有孔位的
//!      文件（只有刀具表或只有头尾，`sniff::has_no_holes`），同一目录有至少计入一个孔的 Excellon 文件。
//!      G 代码（如 pcb-gcode 的 .tap，`sniff::is_g_code`）在整包已有 Excellon 文件计入孔时不算。
//!      只有槽的文件（如 Allegro 的 .rou）不说明孔已计入，后一种例外与 G 代码都只看孔。
//!      主干与扩展名都不区分大小写；
//!    - 跳过的符号链接，扩展名为钻孔专用（Altium 的例外同上）；
//!    - Gerber 格式的钻孔层，有孔或槽没有被 Excellon 的孔与槽盖住，也不是板框层给出的开口（[`has_uncounted_holes`]）；
//!    - 角色未知的 Gerber 文件，扩展名为钻孔专用，而没有任何 Excellon 文件计入孔；
//! 4. 多个 job 文件时取 path 字节序第一个，其余各出一条 layer_job_multiple；JSON 语法 job 的
//!    FilesAttributes 经 `match_paths` 匹配包内 Gerber / Excellon 文件后转为 gbrjob 来源的
//!    RoleClaim（Gerber 属性语法的 job 不列文件，不做匹配）；
//! 5. X2 / XNC 属性 + job 声明 + 文件头声明（Allegro、PADS、DipTrace，见 `crate::header_claims`）+ 文件名规则
//!    交给 `identify_layers_with_job`（附 gbrjob 是否声明了 Size，决定是否允许板框回退）；
//! 6. 钻孔镀铜合并：仍为 Unknown 的 tool 采用层识别给出的 plating，此后仍为 Unknown 的 tool
//!    每个文件出一条 excellon_plating_unknown；
//! 7. 同目录 nc_param.txt 的提示与几何印证（唯一 Profile 层的中心线 bbox、铜层 flash 点）只给
//!    格式候选追加证据、调整 confidence，chosen 与 Blocked 字段不变（D4 + C3）；
//! 8. 仍没有 Profile 层时，唯一的 Altium GM<n>（n ≥ 2）经几何证明闭合并包住全部铜后推断为板框
//!    （[`crate::outline_infer`]；晚于步骤 7，推断的板框不作钻孔格式的证据；没有成为层的文件与 job
//!    的声明表明可能有没检查到的铜或板框时不推断）；DesignSpark 的 Board Outline 文件同样推断，此时
//!    去掉它已有的 layer_role_unknown。然后求叠层顺序，还要求没有角色未知的 Gerber 层，没有成为层的文件与
//!    job 的声明也没有表明可能有没检查到的铜（`identify::open_stack_diag`）。铜层都不是取自 Allegro 文件头
//!    或弱文件名规则时有例外：底层声明的序号等于铜层数时不检查，文件名表明不是铜层的文件与
//!    [`not_copper_files`] 不算；但文件名是铜层而文件头与之矛盾的底片总是算。Allegro 底片先看文件头写明的内容
//!    （`allegro::states_copper`）：有 ETCH 的总是算；没有铜的，铜层都不是取自 Allegro 文件头或弱文件名规则时
//!    不算；不能判断时才看文件名。没有遗漏时，在求叠层顺序之前按整包给 DipTrace 与 Eagle 的内层编号
//!    （`identify::number_inner_layers`）；之后去掉由文件名推出而与位置不符的内层序号
//!    （`identify::drop_misnumbered`）；铜层底片的文件头写明还有板框等其他内容时，全包出一条
//!    layer_copper_film_mixed（[`is_mixed_copper_film`]），按最终角色判断；
//! 9. gbrjob 板级声明经 PII 脱敏写入 JobFacts；全部诊断 sort_diagnostics + assign_ids。
//!
//! 除读取输入外没有副作用。本文件另提供 inspect / query / render 共用的几何辅助：逐层带包级
//! 计数器展开（[`expand_one`]、[`summarize_layers`]）、L2→L3 边界的 JSON 整数界检查（G2）、
//! Profile 层选择、Dark 中心线包围盒、钻孔 / 槽孔包围盒与 JSON 包围盒。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use copperlens_formats::excellon::plating::unknown_plating_diagnostic;
use copperlens_formats::excellon::sidecar::hints_from_package;
use copperlens_formats::excellon::{apply_hints, rerank_with_geometry, ExcellonImporter};
use copperlens_formats::gbrjob::paths::match_paths;
use copperlens_formats::gbrjob::{GbrJobDoc, GbrJobImporter, GbrJobSyntax, JobFile};
use copperlens_formats::gerber::GerberImporter;
use copperlens_formats::importer::Importer;
use copperlens_formats::sniff::{has_no_holes, is_g_code, looks_like_drill};
use copperlens_formats::{excellon, gerber};
use copperlens_geom::boolean::compose::{compose_layer, ComposeOptions, RegionFill};
use copperlens_geom::expand::{
    expand_layer_metered, ExpandBudget, Expanded, Item, ItemKind, ItemOrigin, Shape, WorkMeter,
    PACKAGE_WEIGHT_MAX,
};
use copperlens_geom::index::ItemIndex;
use copperlens_model::attrs::{AttrSetId, FileAttribute};
use copperlens_model::board::{BoardFile, BoardLayer, BoardModel, JobFacts, LayerContent};
use copperlens_model::diag::{
    assign_ids, sort_diagnostics, Candidate, Chosen, CommonCode, Confidence, DiagCode, DiagId,
    Diagnostic, ExcellonCode, GerberCode, IngestCode, LayerCode, ResolveArg,
};
use copperlens_model::drill::{
    DrillDoc, FormatHint, Plating, PlatingInfo, SlotPath, Tool, ToolCounts,
};
use copperlens_model::graphics::{
    BBox, Contour, FilePolarity, GerberDoc, GerberHeader, ImagePolarity, ObjectKind, Polarity,
    Segment, SrcPos,
};
use copperlens_model::json::coord_in_json_range as json_coord_ok;
use copperlens_model::layer::{parse_layer_role_override, LayerIdentity, LayerRole, RoleClaim};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, FormatKind, Source, SourceFile, SourceFileId, Span};
use copperlens_naming::allegro::{negative_mode, non_copper_on_etch};
use copperlens_naming::{classify, mechanical_layer, names_dielectric};
use copperlens_spec::envelope::CommandError;
use serde::Serialize;

use crate::header_claims;
use crate::identify::{self, IdentifyInput};
use crate::ingest::{ingest_paths, Duplicate, IngestError, DEFAULT_LIMITS};
use crate::inspect::pii;
use crate::outline_infer::{self, names_copper, names_outline};
use crate::x2::{collect_layer_x2, LayerX2};

/// 层角色覆盖参数（Gerber 与 Excellon 都适用）。
const LAYER_ROLE: &str = "layer_role";
/// region 填充规则覆盖参数（只用于 Gerber，由多边形化使用，解析器不读取）。
const REGION_FILL: &str = "region_fill";
const REGION_FILL_VALUES: [&str; 3] = ["nonzero", "evenodd", "skip"];

/// 只用于钻孔与铣槽文件的扩展名（不区分大小写）。不含 txt：说明与报告也用它。
const DRILL_EXTENSIONS: [&str; 8] = ["drl", "xln", "exc", "ncd", "drd", "tap", "rou", "gbdrl"];

/// L3 几何坐标（nm）的绝对值上限（定义在 `copperlens_model::json`）：超出的层几何在 L2→L3
/// 边界被阻断。
pub use copperlens_model::json::JSON_SAFE_COORD_MAX;

/// 装载结果：L2 模型与装载过程的全部诊断（已排序并分配 id）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedBoard {
    pub board: BoardModel,
    pub diagnostics: Vec<Diagnostic>,
}

impl From<IngestError> for CommandError {
    fn from(e: IngestError) -> CommandError {
        CommandError::new(e.code, e.message)
    }
}

/// 一个 Gerber / Excellon 文件的解析结果；diags 是本文件的诊断（钻孔的诊断在包级处理后才并入）。
struct Parsed<'a> {
    file: &'a SourceFile,
    format: FormatKind,
    content: LayerContent,
    diags: Vec<Diagnostic>,
}

/// 读入输入并组装 BoardModel（步骤见模块文档）。
pub fn load_board(
    inputs: &[PathBuf],
    overrides: &[FileOverride],
) -> Result<LoadedBoard, CommandError> {
    let ingested = ingest_paths(inputs, &DEFAULT_LIMITS)?;
    let files = ingested.files;
    let duplicates = ingested.duplicates;
    validate_overrides(&files, overrides)?;
    let mut diagnostics = ingested.diagnostics;
    let skipped_links: Vec<String> = diagnostics
        .iter()
        .filter(|d| d.code == IngestCode::SymlinkSkipped.into())
        .flat_map(|d| &d.spans)
        .map(|span| span.path.clone())
        .collect();

    let mut parsed: Vec<Parsed> = Vec::new();
    let mut jobs: Vec<(&SourceFile, Option<GbrJobDoc>)> = Vec::new();
    // 每个 job 都导入无诊断且没有声明 Size（包括步骤 4 忽略的 job）
    let mut jobs_without_size = true;
    for file in &files {
        let own: Vec<FileOverride> = overrides
            .iter()
            .filter(|o| o.file == file.path)
            .cloned()
            .collect();
        match file.format {
            Some(FormatKind::Gerber) => {
                let (mut doc, mut diags) = GerberImporter::import(file, &own);
                if let Some(doc) = &mut doc {
                    block_negative_film(&file.path, &own, doc, &mut diags);
                }
                parsed.push(Parsed {
                    file,
                    format: FormatKind::Gerber,
                    content: doc.map_or(LayerContent::Unparsed, LayerContent::Gerber),
                    diags,
                });
            }
            Some(FormatKind::Excellon) => {
                let (doc, diags) = ExcellonImporter::import(file, &own);
                parsed.push(Parsed {
                    file,
                    format: FormatKind::Excellon,
                    content: doc.map_or(LayerContent::Unparsed, LayerContent::Drill),
                    diags,
                });
            }
            Some(FormatKind::GbrJob) => {
                let (doc, diags) = GbrJobImporter::import(file, &own);
                jobs_without_size &= diags.is_empty()
                    && doc
                        .as_ref()
                        .is_some_and(|d| d.size_x.is_none() && d.size_y.is_none());
                diagnostics.extend(diags);
                jobs.push((file, doc));
            }
            None => {}
        }
    }

    // job：files 已按 path 排序，第一个即字节序最前者
    diagnostics.extend(ignored_job_diags(&jobs));
    let layer_paths: Vec<&str> = parsed.iter().map(|p| p.file.path.as_str()).collect();
    let mut job_claims: BTreeMap<String, Vec<RoleClaim>> = BTreeMap::new();
    let mut job = None;
    if let Some((file, Some(doc))) = jobs.first() {
        let (claims, claim_diags, paths_redacted) = claims_from_job(&file.path, doc, &layer_paths);
        job_claims = claims;
        diagnostics.extend(claim_diags);
        let (mut facts, facts_redacted) = job_facts(&file.path, doc);
        if paths_redacted || facts_redacted {
            diagnostics.push(job_pii_diag(&file.path));
        }
        diagnostics.extend(guard_job_json_range(&file.path, &mut facts));
        job = Some(facts);
    }

    // 层识别
    let headers: Vec<(&str, Option<&GerberHeader>)> = parsed
        .iter()
        .map(|p| (p.file.path.as_str(), header(&p.content)))
        .collect();
    let mut identify_inputs = Vec::with_capacity(parsed.len());
    for (p, found) in parsed.iter().zip(header_claims::from_headers(&headers)) {
        let (mut claims, diags) =
            identify::claims_from_file_attrs(&p.file.path, file_attrs(&p.content));
        diagnostics.extend(diags);
        claims.extend(job_claims.remove(&p.file.path).unwrap_or_default());
        let header_issue = match found {
            Some(Ok(claim)) => {
                claims.push(claim);
                None
            }
            Some(Err(issue)) => Some(issue),
            None => None,
        };
        identify_inputs.push(IdentifyInput {
            path: p.file.path.clone(),
            format: p.format,
            claims,
            header_issue,
        });
    }
    let job_has_size = job
        .as_ref()
        .is_some_and(|j: &JobFacts| j.size_x.is_some() && j.size_y.is_some());
    let (identities, identify_diags) =
        identify::identify_layers_with_job(&identify_inputs, overrides, job_has_size);
    diagnostics.extend(identify_diags);

    let mut layers = Vec::with_capacity(parsed.len());
    let mut layer_files = Vec::with_capacity(parsed.len());
    let mut layer_diags = Vec::with_capacity(parsed.len());
    for (p, identity) in parsed.into_iter().zip(identities) {
        layers.push(BoardLayer {
            file: p.file.id,
            path: p.file.path.clone(),
            identity,
            content: p.content,
        });
        layer_files.push(p.file);
        layer_diags.push(p.diags);
    }

    merge_plating(&mut layers, &mut layer_diags);
    apply_drill_evidence(
        &files,
        &mut layers,
        &layer_files,
        &mut layer_diags,
        overrides,
    );
    guard_drill_json_range(&mut layers, &mut layer_diags);

    // 板框推断与叠层闭合检查共用：可能还有没检查到的铜
    let unseen_copper = unseen_copper_files(&files, &duplicates, &skipped_links, &layers);
    let unmatched_jobs = jobs_with_unseen_copper(&jobs, &duplicates, &layers);
    let inputs_settled = jobs_without_size
        && unmatched_jobs.is_empty()
        && no_unseen_layer(&files, &duplicates, &skipped_links, &jobs, &layers);
    let truncated: BTreeSet<SourceFileId> = layers
        .iter()
        .zip(&layer_diags)
        .filter(|(_, diags)| {
            diags
                .iter()
                .any(|d| d.code == GerberCode::EndMissing.into())
        })
        .map(|(layer, _)| layer.file)
        .collect();
    let inferred = outline_infer::infer(
        &mut layers,
        inputs_settled,
        !unseen_copper.is_empty(),
        &truncated,
    );
    if let Some(diag) = inferred {
        // 角色已由推断给出，识别时报的“角色未知”不再成立
        let same_file = |d: &Diagnostic| {
            let path = |d: &Diagnostic| d.spans.first().map(|span| span.path.clone());
            path(d) == path(&diag)
        };
        diagnostics.retain(|d| d.code != LayerCode::RoleUnknown.into() || !same_file(d));
        diagnostics.push(diag);
    }
    // 结束标记之后还有数据的文件不是空的，只是没有读取
    let mut unread = truncated.clone();
    unread.extend(
        layers
            .iter()
            .zip(&layer_diags)
            .filter(|(_, diags)| {
                diags
                    .iter()
                    .any(|d| d.code == GerberCode::DataAfterEnd.into())
            })
            .map(|(layer, _)| layer.file),
    );
    let not_copper = not_copper_files(&files, &duplicates, &layers, &layer_files, &unread);
    let open_stack =
        identify::open_stack_diag(&layers, &unseen_copper, &not_copper, &unmatched_jobs);
    if open_stack.is_none() {
        identify::number_inner_layers(&mut layers);
    }
    let identities: Vec<LayerIdentity> = layers.iter().map(|l| l.identity.clone()).collect();
    diagnostics.extend(mixed_film_diag(&layers));
    let job_layer_number = job.as_ref().and_then(|j: &JobFacts| j.layer_number);
    let (mut stack_order, mut stack_diags) =
        identify::stack_order(&identities, &layer_paths, job_layer_number);
    // 在核对之后：诊断要写出原来的序号
    identify::drop_misnumbered(&mut layers);
    // 叠层已阻断时不再报；有须按整包编号的声明时例外：没有编号可能正是因为有遗漏的铜层，要指出是哪些文件
    let reported = stack_order.is_blocked() && !identify::has_package_numbered_inner(&layers);
    if let Some(diag) = open_stack.filter(|_| !reported) {
        let mut ids = push_blocking(&mut stack_diags, diag);
        if let ResultValue::Blocked(missing) = stack_order {
            ids.extend(missing);
        }
        stack_order = ResultValue::Blocked(ids);
    }
    diagnostics.extend(stack_diags);

    diagnostics.extend(layer_diags.into_iter().flatten());
    let uncounted = uncounted_drills(&files, &duplicates, &skipped_links, &layers, &layer_files);
    diagnostics.extend(uncounted.iter().map(|(path, reason)| {
        Diagnostic::new(
            IngestCode::SuspectedDrill,
            format!("{reason}: its holes are not included in the hole counts"),
        )
        .with_span(file_start(path))
    }));
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    Ok(LoadedBoard {
        board: BoardModel {
            files: files.iter().map(board_file).collect(),
            layers,
            stack_order,
            job,
            uncounted_drills: uncounted.into_iter().map(|(path, _)| path).collect(),
        },
        diagnostics,
    })
}

/// 展开每个 Gerber 层（[`expand_one`]，各层共用一个 `WorkMeter::new(PACKAGE_WEIGHT_MAX)`，按
/// `board.layers` 下标顺序计费），结果与 `board.layers` 下标对齐；非 Gerber 层与 geometry 为
/// Blocked 的层为 None。同时保留全部层的图元：engine 内部的命令改用逐层释放的 [`expand_one`] /
/// [`summarize_layers`]。
pub fn expand_layers(board: &BoardModel) -> Vec<Option<Expanded>> {
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    board
        .layers
        .iter()
        .map(|layer| expand_one(layer, &mut meter))
        .collect()
}

/// 展开一个 Gerber 层（预算 [`ExpandBudget::DEFAULT`]，权重同时计入 meter），并在 L2→L3 边界做
/// JSON 整数界检查（[`json_range_guard`]）：越界时追加 json_integer_out_of_range，items 为
/// Blocked。非 Gerber 层与 geometry 为 Blocked 的层为 None。
pub fn expand_one(layer: &BoardLayer, meter: &mut WorkMeter) -> Option<Expanded> {
    expand_one_labeled(layer, &layer.path, meter)
}

/// 与 [`expand_one`] 相同，只是展开与 JSON 整数界检查产生的诊断以 path（而不是 `layer.path`）
/// 标注：diff 用它给图元来源与诊断加侧前缀。
pub fn expand_one_labeled(
    layer: &BoardLayer,
    path: &str,
    meter: &mut WorkMeter,
) -> Option<Expanded> {
    let LayerContent::Gerber(doc) = &layer.content else {
        return None;
    };
    let stream = doc.geometry.known()?;
    let mut expanded = expand_layer_metered(path, stream, &ExpandBudget::DEFAULT, meter);
    let guard = match &expanded.items {
        ResultValue::Known(items) => json_range_guard(path, items),
        ResultValue::Blocked(_) => None,
    };
    if let Some(diag) = guard {
        expanded.items = ResultValue::Blocked(push_blocking(&mut expanded.diagnostics, diag));
    }
    Some(expanded)
}

/// 一条命令内其他阶段已展开、已计费的图元（键为 layer path），供后续阶段复用而不重复展开。
pub type ExpandedLayers = BTreeMap<String, ResultValue<Vec<Item>>>;

/// 复用已展开的图元：Known 时补做 [`json_range_guard`]（与 [`expand_one`] 相同），越界时 items 为
/// Blocked 并带一条 json_integer_out_of_range；Blocked 原样返回、diagnostics 为空（原展开诊断已由
/// 产生它的阶段输出）。
pub(crate) fn reused(path: &str, items: ResultValue<Vec<Item>>) -> Expanded {
    let mut diagnostics = Vec::new();
    let items = match items {
        ResultValue::Known(items) => match json_range_guard(path, &items) {
            Some(diag) => ResultValue::Blocked(push_blocking(&mut diagnostics, diag)),
            None => ResultValue::Known(items),
        },
        blocked @ ResultValue::Blocked(_) => blocked,
    };
    Expanded { items, diagnostics }
}

/// reuse 中有该层时取出复用（[`reused`]，不再计费），否则 [`expand_one`]。非 Gerber 层与 geometry
/// 为 Blocked 的层为 None。
pub(crate) fn reuse_or_expand(
    layer: &BoardLayer,
    meter: &mut WorkMeter,
    reuse: &mut ExpandedLayers,
) -> Option<Expanded> {
    let LayerContent::Gerber(doc) = &layer.content else {
        return None;
    };
    doc.geometry.known()?;
    match reuse.remove(&layer.path) {
        Some(items) => Some(reused(&layer.path, items)),
        None => expand_one(layer, meter),
    }
}

/// 把 diag 并入同一生产者的诊断，sort_diagnostics + assign_ids（本地分配 = 全局重算，见
/// `diag::assign_ids`），返回它分到的 id（Blocked 的 id 列表）。
pub(crate) fn push_blocking(diags: &mut Vec<Diagnostic>, diag: Diagnostic) -> Vec<DiagId> {
    let key = (diag.code, diag.spans.clone(), diag.message.clone());
    diags.push(diag);
    sort_diagnostics(diags);
    assign_ids(diags);
    diags
        .iter()
        .find(|d| (d.code, &d.spans, &d.message) == (key.0, &key.1, &key.2))
        .map(|d| d.id.clone())
        .into_iter()
        .collect()
}

/// 第一个（展开顺序）包围盒坐标超出 ±[`JSON_SAFE_COORD_MAX`] 的图元的 json_integer_out_of_range
/// （阻断 `layer:<path>/items`）；都在范围内时为 None。
pub(crate) fn json_range_guard(path: &str, items: &[Item]) -> Option<Diagnostic> {
    let item = items.iter().find(|item| !bbox_in_json_range(item.bbox()))?;
    Some(
        Diagnostic::new(
            CommonCode::JsonIntegerOutOfRange,
            format!(
                "layer '{path}' has geometry beyond ±{JSON_SAFE_COORD_MAX} nm, which cannot be \
                 reported as JSON integers (G2); its items are blocked"
            ),
        )
        .with_span(item.origin.pos.to_span(path))
        .blocking([format!("layer:{path}/items")]),
    )
}

fn coord_in_json_range(v: Nm) -> bool {
    json_coord_ok(v.0)
}

fn point_in_json_range(p: Point) -> bool {
    coord_in_json_range(p.x) && coord_in_json_range(p.y)
}

fn bbox_in_json_range(b: BBox) -> bool {
    point_in_json_range(b.min) && point_in_json_range(b.max)
}

/// 一层几何的汇总（inspect 用）：图元包围盒并集、Dark 中心线包围盒、X2 实体与展开诊断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerGeometry {
    /// 全部图元包围盒的并集（没有图元时为 Known(None)）；展开被阻断时为 Blocked。
    pub bbox: ResultValue<Option<BBox>>,
    /// Dark 图元中心线包围盒的并集（[`dark_centerline_bbox`]）；被阻断或没有 Dark 图元时为 None。
    pub centerline: Option<BBox>,
    /// 行有效属性派生的 X2 实体（[`collect_layer_x2`]）；展开被阻断时为 None。
    pub x2: Option<LayerX2>,
    pub diagnostics: Vec<Diagnostic>,
}

/// 按 `board.layers` 下标顺序逐层 [`expand_one`] 并立即汇总为 [`LayerGeometry`]、释放图元，峰值
/// 只有一层的图元。结果与 `board.layers` 下标对齐；非 Gerber 层与 geometry 为 Blocked 的层为 None。
pub fn summarize_layers(board: &BoardModel, meter: &mut WorkMeter) -> Vec<Option<LayerGeometry>> {
    board
        .layers
        .iter()
        .map(|layer| {
            // 与 expand_one 的前置条件相同：非 Gerber 层与 geometry 为 Blocked 的层不展开、不计费
            let LayerContent::Gerber(doc) = &layer.content else {
                return None;
            };
            let stream = doc.geometry.known()?;
            let expanded = expand_one(layer, meter)?;
            let (bbox, centerline, x2) = match &expanded.items {
                ResultValue::Known(items) => (
                    ResultValue::Known(items.iter().map(Item::bbox).reduce(BBox::union)),
                    dark_centerline_bbox(items),
                    Some(collect_layer_x2(&doc.attrs, stream, items)),
                ),
                ResultValue::Blocked(ids) => (ResultValue::Blocked(ids.clone()), None, None),
            };
            Some(LayerGeometry {
                bbox,
                centerline,
                x2,
                diagnostics: expanded.diagnostics,
            })
        })
        .collect()
}

/// 铜层底片的文件头写明还画有板框、图框等内容：这些线条与铜分不开，可能把不相连的铜连成一块。
pub(crate) fn is_mixed_copper_film(layer: &BoardLayer) -> bool {
    layer.identity.role.known().is_some_and(|r| r.is_copper())
        && header(&layer.content)
            .and_then(non_copper_on_etch)
            .is_some()
}

/// 文件头写明还画有板框、图框等内容的铜层底片：不阻断，说明哪些结果会把它们当作铜。全包一条，没有 span：排在
/// 最前，不会因不阻断的诊断过多而被省略。
fn mixed_film_diag(layers: &[BoardLayer]) -> Option<Diagnostic> {
    let paths: Vec<&str> = layers
        .iter()
        .filter(|l| is_mixed_copper_film(l))
        .map(|l| l.path.as_str())
        .collect();
    (!paths.is_empty()).then(|| {
        Diagnostic::new(
            LayerCode::CopperFilmMixed,
            format!(
                "the Allegro film headers state content other than copper (for example the board \
                 outline) on {} copper film(s): it cannot be told apart from copper and is included \
                 in copper_area, min_width, min_spacing and the copper checks of audit: {}",
                paths.len(),
                identify::listed(&paths)
            ),
        )
    })
}

/// Allegro 文件头写明 `Mode: Negative` 时，图形画的可能是没有铜的地方，而文件没有用 %IPNEG 声明：图像极性不能
/// 确定，与 %IPNEG 同样处理：没有 image_polarity 覆盖时为 Blocked；有覆盖时值已由解析器取自覆盖，这里只留下记录
/// （诊断填 chosen，另有一条 gerber_override_applied）。
fn block_negative_film(
    path: &str,
    own: &[FileOverride],
    doc: &mut GerberDoc,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(pos) = negative_mode(&doc.header) else {
        return;
    };
    let ipneg = DiagCode::from(GerberCode::ImagePolarityNegative);
    if doc.file_polarity == Some(FilePolarity::Negative) || diags.iter().any(|d| d.code == ipneg) {
        return;
    }
    let values = ["positive", "negative"];
    let mut diag = Diagnostic::new(
        ipneg,
        "the Allegro file header states Mode: Negative but the file has no %IPNEG*%: the graphics may show where material is absent",
    )
    .with_span(pos.to_span(path))
    .with_candidates(values.map(|value| Candidate {
        interpretation: BTreeMap::from([("image_polarity".to_owned(), value.to_owned())]),
        evidence: Vec::new(),
        consequence: BTreeMap::new(),
        confidence: Confidence::Low,
        recommended: false,
    }));
    for value in values {
        diag = diag.with_resolve(ResolveArg::file_override("image_polarity", path, value));
    }
    let Some(chosen) = own.iter().find(|o| o.arg == "image_polarity") else {
        let diag = diag.blocking([format!("file:{path}/image_polarity")]);
        doc.image_polarity = ResultValue::Blocked(push_blocking(diags, diag));
        return;
    };
    diag.chosen = values
        .iter()
        .position(|value| *value == chosen.value)
        .map(|index| Chosen {
            index,
            source: Source::UserOverride,
        });
    // 解析器不看 Mode：覆盖为 negative 时它已说明覆盖与文件的默认极性不同，换成这里的说明
    let applied = format!("override image_polarity={} is applied: ", chosen.value);
    diags.retain(|d| !d.message.starts_with(&applied));
    diags.push(diag);
    diags.push(
        Diagnostic::new(
            GerberCode::OverrideApplied,
            format!("{applied}it resolves Mode: Negative"),
        )
        .with_span(pos.to_span(path)),
    );
}

/// 覆盖参数校验：file 存在、(file, arg) 不重复、参数适用于该文件格式且取值合法。
fn validate_overrides(
    files: &[SourceFile],
    overrides: &[FileOverride],
) -> Result<(), CommandError> {
    let mut seen = BTreeSet::new();
    for item in overrides {
        let Some(file) = files.iter().find(|f| f.path == item.file) else {
            let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
            return Err(CommandError::invalid_args(format!(
                "argument '{}' names '{}', which is not an input path; available paths: {}",
                item.arg,
                item.file,
                paths.join(", ")
            )));
        };
        if !seen.insert((item.file.as_str(), item.arg.as_str())) {
            return Err(CommandError::invalid_args(format!(
                "argument '{}' is given more than once for '{}'",
                item.arg, item.file
            )));
        }
        check_override(item, file.format).map_err(|why| {
            CommandError::invalid_args(format!(
                "argument '{}' value '{}={}' is invalid: {why}",
                item.arg, item.file, item.value
            ))
        })?;
    }
    Ok(())
}

/// 参数适用于文件格式且取值合法；否则返回原因。
fn check_override(item: &FileOverride, format: Option<FormatKind>) -> Result<(), String> {
    let (arg, value) = (item.arg.as_str(), item.value.as_str());
    let gerber_arg = gerber::overrides::ARGS.contains(&arg) || arg == REGION_FILL;
    let excellon_arg = excellon::overrides::ARGS.contains(&arg);
    let (applies, target) = if arg == LAYER_ROLE {
        (
            matches!(format, Some(FormatKind::Gerber | FormatKind::Excellon)),
            "Gerber and Excellon files",
        )
    } else if gerber_arg {
        (format == Some(FormatKind::Gerber), "Gerber files")
    } else if excellon_arg {
        (format == Some(FormatKind::Excellon), "Excellon files")
    } else {
        return Err(format!("{arg} is not a per-file override argument"));
    };
    if !applies {
        return Err(format!(
            "{arg} applies only to {target}, but the file is {}",
            format_name(format)
        ));
    }
    if arg == LAYER_ROLE {
        parse_layer_role_override(value)
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else if arg == REGION_FILL {
        if REGION_FILL_VALUES.contains(&value) {
            Ok(())
        } else {
            Err(format!(
                "region_fill must be one of {}, got '{value}'",
                REGION_FILL_VALUES.join(", ")
            ))
        }
    } else if gerber_arg {
        gerber::overrides::validate(arg, value)
    } else {
        excellon::overrides::validate(arg, value)
    }
}

fn format_name(format: Option<FormatKind>) -> &'static str {
    match format {
        Some(FormatKind::Gerber) => "a Gerber file",
        Some(FormatKind::Excellon) => "an Excellon file",
        Some(FormatKind::GbrJob) => "a gbrjob file",
        None => "not a recognized Gerber, Excellon or gbrjob file",
    }
}

fn file_attrs(content: &LayerContent) -> &[FileAttribute] {
    match content {
        LayerContent::Gerber(doc) => &doc.file_attrs,
        LayerContent::Drill(doc) => &doc.file_attrs,
        LayerContent::Unparsed => &[],
    }
}

fn header(content: &LayerContent) -> Option<&GerberHeader> {
    match content {
        LayerContent::Gerber(doc) => Some(&doc.header),
        LayerContent::Drill(_) | LayerContent::Unparsed => None,
    }
}

/// 文件开头（byte 0）的 span：包级诊断的位置。
fn file_start(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

/// 第一个 job 文件之外的每个 job 文件各一条 layer_job_multiple（span 为该文件开头）。
fn ignored_job_diags(jobs: &[(&SourceFile, Option<GbrJobDoc>)]) -> Vec<Diagnostic> {
    let Some(((used, _), ignored)) = jobs.split_first() else {
        return Vec::new();
    };
    ignored
        .iter()
        .map(|(file, _)| {
            Diagnostic::new(
                LayerCode::JobMultiple,
                format!(
                    "{} job files in the input: only {} (first by path) is used, {} is ignored",
                    jobs.len(),
                    used.path,
                    file.path
                ),
            )
            .with_span(file_start(&file.path))
        })
        .collect()
}

/// JSON 语法 job：FilesAttributes 匹配包内文件后转为按 path 分组的 RoleClaim。返回值第三项表示
/// 是否有诊断消息中的 job Path 因 PII 被替换。
fn claims_from_job(
    job_path: &str,
    doc: &GbrJobDoc,
    layer_paths: &[&str],
) -> (BTreeMap<String, Vec<RoleClaim>>, Vec<Diagnostic>, bool) {
    let mut claims: BTreeMap<String, Vec<RoleClaim>> = BTreeMap::new();
    if doc.syntax != GbrJobSyntax::Json {
        return (claims, Vec::new(), false);
    }
    let (matches, mut diags) = match_paths(job_path, &doc.files, layer_paths);
    let redacted = redact_job_paths(&doc.files, &mut diags);
    for (entry, matched) in doc.files.iter().zip(&matches) {
        let (Some(resolved), Some(function)) = (&matched.resolved, &entry.file_function) else {
            continue;
        };
        match identify::claim_from_job(function, entry.span.clone()) {
            Ok(claim) => claims.entry(resolved.clone()).or_default().push(claim),
            Err(diag) => diags.push(*diag),
        }
    }
    (claims, diags, redacted)
}

/// 输入中没有未检查到的铜、板框、GM<n> 或 gbrjob：没有成为层的文件（无法识别、内容重复、跳过的符号
/// 链接）从文件名看都不是，每个 job（包括步骤 4 忽略的）声明为板框的文件也都在。job 声明的铜层另由
/// [`jobs_with_unseen_copper`] 检查。
fn no_unseen_layer(
    files: &[SourceFile],
    duplicates: &[Duplicate],
    skipped_links: &[String],
    jobs: &[(&SourceFile, Option<GbrJobDoc>)],
    layers: &[BoardLayer],
) -> bool {
    let copper = copper_files(layers);
    let candidates: BTreeSet<SourceFileId> = layers
        .iter()
        .filter(|l| outline_infer::undeclared_mechanical(l).is_some())
        .map(|l| l.file)
        .collect();
    let job_files: BTreeSet<SourceFileId> = jobs.iter().map(|(file, _)| file.id).collect();

    files
        .iter()
        .filter(|f| f.format.is_none())
        .map(|f| &f.path)
        .chain(skipped_links)
        .all(|path| {
            !names_copper(path)
                && !names_outline(path)
                && !names_job(path)
                && mechanical_layer(path).is_none()
        })
        && duplicates.iter().all(|d| {
            !names_outline(&d.path)
                && (!names_copper(&d.path) || copper.contains(&d.kept))
                && (!names_job(&d.path) || job_files.contains(&d.kept))
                && (mechanical_layer(&d.path).is_none() || candidates.contains(&d.kept))
        })
        && jobs
            .iter()
            .filter_map(|(file, doc)| Some((file, doc.as_ref()?)))
            .all(|(file, doc)| {
                declared_files_present("Profile", &file.path, doc, duplicates, layers)
            })
}

/// 角色为铜的层的文件。
fn copper_files(layers: &[BoardLayer]) -> BTreeSet<SourceFileId> {
    layers
        .iter()
        .filter(|l| l.identity.role.known().is_some_and(|r| r.is_copper()))
        .map(|l| l.file)
        .collect()
}

/// 声明的铜层与识别出的对不上的 job（包括步骤 4 忽略的）：层数不同，或声明为铜的文件不在。
fn jobs_with_unseen_copper<'a>(
    jobs: &[(&'a SourceFile, Option<GbrJobDoc>)],
    duplicates: &[Duplicate],
    layers: &[BoardLayer],
) -> Vec<&'a str> {
    let count = copper_files(layers).len();
    let matches = |job_path: &str, doc: &GbrJobDoc| {
        declared_files_present("Copper", job_path, doc, duplicates, layers)
            && doc
                .layer_number
                .is_none_or(|n| usize::try_from(n) == Ok(count))
    };
    jobs.iter()
        .filter(|(file, doc)| doc.as_ref().is_some_and(|doc| !matches(&file.path, doc)))
        .map(|(file, _)| file.path.as_str())
        .collect()
}

/// 没有成为层、可能是铜层的文件：
///
/// - 无法识别的文件（含它们的重复拷贝）与跳过的符号链接，扩展名与某个 Gerber 层相同，或为 .art / .pho / .gbr，
///   或按文件名规则是铜层（[`names_copper`]）；
/// - 内容与某个 Gerber 层相同而被丢弃的文件，不限扩展名：空层的内容可以完全相同，层只写在文件名里。
///   没有遗漏铜层的除外（[`is_settled_copy`]）。
///
/// 已知限制：层名写在规则以外的扩展名里、每层各用一个扩展名时（`x.top`、`x.in1`），无法识别的层文件
/// 不计入。主干与铜层相同不能作为判据：PADS 会随层文件输出同名的报告（`top.rep`）。
fn unseen_copper_files<'a>(
    files: &'a [SourceFile],
    duplicates: &'a [Duplicate],
    skipped_links: &'a [String],
    layers: &[BoardLayer],
) -> Vec<&'a str> {
    let extensions = copper_extensions(layers);
    let unrecognized = files
        .iter()
        .filter(|f| f.format.is_none())
        .flat_map(|f| all_paths(f, duplicates))
        .chain(skipped_links.iter().map(String::as_str))
        .filter(|path| extensions.contains(&extension(path)) || names_copper(path));
    let dropped = duplicates.iter().filter(|d| {
        layers
            .iter()
            .filter(|l| matches!(l.content, LayerContent::Gerber(_)))
            .find(|l| l.file == d.kept)
            .is_some_and(|kept| !is_settled_copy(&d.path, kept))
    });
    unrecognized
        .chain(dropped.map(|d| d.path.as_str()))
        .collect()
}

/// 从文件名看可能是铜层，但结合内容或其他层看不是的文件：
///
/// - Altium 的介质层（`copperlens_naming::names_dielectric`），含内容相同而被丢弃的拷贝：对应的层是正片，没有
///   图元，没有缺少结束标记，结束标记之后也没有数据（有的在 unread 中）；
/// - 无法识别的文件，只因文件名是顶层或底层铜而列入 [`unseen_copper_files`]，而该侧铜层已经识别到：KiCad 的
///   .cmp 是元件对应表，按 Eagle 规则是顶层铜。
///
/// layer_files 与 layers 下标对齐。
fn not_copper_files<'a>(
    files: &'a [SourceFile],
    duplicates: &'a [Duplicate],
    layers: &[BoardLayer],
    layer_files: &[&'a SourceFile],
    unread: &BTreeSet<SourceFileId>,
) -> BTreeSet<&'a str> {
    let is_empty = |layer: &BoardLayer| match &layer.content {
        LayerContent::Gerber(doc) => {
            let geometry = doc.geometry.known();
            geometry.is_some_and(|stream| stream.objects.is_empty())
                && doc.image_polarity.known() == Some(&ImagePolarity::Positive)
                && doc.file_polarity != Some(FilePolarity::Negative)
                && !unread.contains(&layer.file)
        }
        LayerContent::Drill(_) | LayerContent::Unparsed => false,
    };
    let dielectrics = layers
        .iter()
        .zip(layer_files)
        .filter(|(layer, _)| is_empty(layer))
        .flat_map(|(_, file)| all_paths(file, duplicates))
        .filter(|path| names_dielectric(path));

    let identified = |role| {
        role != LayerRole::CopperInner
            && layers
                .iter()
                .any(|l| l.identity.role == ResultValue::Known(role))
    };
    let extensions = copper_extensions(layers);
    let known_sides = files
        .iter()
        .filter(|f| f.format.is_none())
        .flat_map(|f| all_paths(f, duplicates))
        .filter(|path| {
            let mut named = classify(path).into_iter().filter(|m| m.role.is_copper());
            !extensions.contains(&extension(path)) && named.all(|m| identified(m.role))
        });
    dielectrics.chain(known_sides).collect()
}

/// 无法识别的文件可能是铜层的扩展名（小写）：各 Gerber 层的扩展名与 .art / .pho / .gbr。
fn copper_extensions(layers: &[BoardLayer]) -> BTreeSet<String> {
    layers
        .iter()
        .filter(|l| matches!(l.content, LayerContent::Gerber(_)))
        .map(|l| extension(&l.path))
        .chain(["art", "pho", "gbr"].map(str::to_owned))
        .collect()
}

/// path 的扩展名（小写），没有时为空。
fn extension(path: &str) -> String {
    split_path(path).2.to_ascii_lowercase()
}

/// 内容与 kept 层相同而被丢弃的文件没有遗漏铜层：文件名相同（同一套文件放了两份）；或用它自己的文件名
/// 做层识别，结果不是铜，或与 kept 是同一个铜层（角色由内容给出，或文件名给出同一位置）。
fn is_settled_copy(path: &str, kept: &BoardLayer) -> bool {
    let (_, stem, ext) = split_path(path);
    let (_, kept_stem, kept_ext) = split_path(&kept.path);
    if (stem, ext) == (kept_stem, kept_ext) {
        return true;
    }
    let (mut claims, _) = identify::claims_from_file_attrs(path, file_attrs(&kept.content));
    let found = header_claims::from_headers(&[(path, header(&kept.content))]);
    claims.extend(found.into_iter().flatten().flatten());
    let input = IdentifyInput {
        path: path.to_owned(),
        format: FormatKind::Gerber,
        claims,
        header_issue: None,
    };
    let (identities, _) = identify::identify_layers(&[input], &[]);
    let copy = &identities[0];
    match copy.role.known() {
        None | Some(LayerRole::Unknown) => false,
        Some(role) if !role.is_copper() => true,
        Some(&role) => {
            let same_position = role != LayerRole::CopperInner
                || copy.copper_index.is_some() && copy.copper_index == kept.identity.copper_index;
            copy.role == kept.identity.role
                && (copy.source != Some(Source::NamingRule) || same_position)
        }
    }
}

fn has_extension(path: &str, extension: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case(extension))
}

fn names_job(path: &str) -> bool {
    has_extension(path, "gbrjob")
}

fn names_drill(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        DRILL_EXTENSIONS
            .iter()
            .any(|drill| ext.eq_ignore_ascii_case(drill))
    })
}

/// 该文件的 path 与因内容重复被丢弃的各份拷贝的 path。
fn all_paths<'a>(
    file: &'a SourceFile,
    duplicates: &'a [Duplicate],
) -> impl Iterator<Item = &'a str> {
    std::iter::once(file.path.as_str()).chain(
        duplicates
            .iter()
            .filter(|d| d.kept == file.id)
            .map(|d| d.path.as_str()),
    )
}

/// 至少有一个 tool 的计数满足 counted 的 Excellon 文件的全部 path，含被丢弃的拷贝（它们的孔由保留的那份计入）。
/// layer_files 与 layers 下标对齐。
fn counted_drill_paths<'a>(
    layers: &[BoardLayer],
    layer_files: &[&'a SourceFile],
    duplicates: &'a [Duplicate],
    counted: fn(&ToolCounts) -> bool,
) -> Vec<&'a str> {
    layers
        .iter()
        .zip(layer_files)
        .filter(|(layer, _)| match &layer.content {
            LayerContent::Drill(doc) => doc.counts.values().any(counted),
            LayerContent::Gerber(_) | LayerContent::Unparsed => false,
        })
        .flat_map(|(_, file)| all_paths(file, duplicates))
        .collect()
}

/// path 拆为（目录，去掉扩展名的文件名，扩展名）。
fn split_path(path: &str) -> (&str, &str, &str) {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    (dir, stem, ext)
}

/// Altium 按孔型、镀铜拆分钻孔输出时 .TXT 主干的后缀，以 '-' 接在板名后，可以连用
/// （`Board-RoundHoles-NonPlated.TXT`）。
const ALTIUM_SPLITS: [&str; 7] = [
    "roundholes",
    "slotholes",
    "rectholes",
    "squareholes",
    "boardedgerout",
    "plated",
    "nonplated",
];

/// path 是 Altium 的二进制 .DRL，同一目录内主干同名、或同名后接 [`ALTIUM_SPLITS`] 的 .TXT 已计入孔或槽
/// （counted 见 [`uncounted_drills`]）。
fn is_altium_drl_copy(path: &str, counted: &[&str]) -> bool {
    let (dir, stem, ext) = split_path(path);
    ext.eq_ignore_ascii_case("drl")
        && counted.iter().any(|other| {
            let (other_dir, other_stem, other_ext) = split_path(other);
            other_ext.eq_ignore_ascii_case("txt")
                && other_dir == dir
                && other_stem
                    .to_ascii_lowercase()
                    .strip_prefix(&stem.to_ascii_lowercase())
                    .is_some_and(|rest| {
                        let mut parts = rest.split('-');
                        parts.next() == Some("") && parts.all(|p| ALTIUM_SPLITS.contains(&p))
                    })
        })
}

/// path 所在目录内有已计入孔的 Excellon 文件（with_hits 见 [`uncounted_drills`]）。
fn beside_counted_drill(path: &str, with_hits: &[&str]) -> bool {
    let dir = split_path(path).0;
    with_hits.iter().any(|other| split_path(other).0 == dir)
}

/// 孔没有计入孔数的钻孔文件与像钻孔的文件：（path，原因），判据见模块文档步骤 3。layer_files 与 layers 下标对齐。
fn uncounted_drills(
    files: &[SourceFile],
    duplicates: &[Duplicate],
    skipped_links: &[String],
    layers: &[BoardLayer],
    layer_files: &[&SourceFile],
) -> Vec<(String, String)> {
    let paths = |counted| counted_drill_paths(layers, layer_files, duplicates, counted);
    let counted = paths(|c| c.hits > 0 || c.slots > 0);
    // 只有槽的文件（例如 Allegro 的 .rou）不说明孔已计入
    let with_hits = paths(|c| c.hits > 0);
    let mut found: Vec<(String, String)> = files
        .iter()
        .filter_map(|file| suspected_drill(file, duplicates, &counted, &with_hits))
        .collect();
    let links = skipped_links
        .iter()
        .filter(|path| names_drill(path) && !is_altium_drl_copy(path, &counted));
    found.extend(links.map(|path| {
        let reason = "the skipped symbolic link looks like a drill file (its extension is used \
                      only for drill files)";
        (path.clone(), reason.to_owned())
    }));
    let drilled = drilled_holes(layers);
    for (layer, file) in layers.iter().zip(layer_files) {
        if matches!(layer.content, LayerContent::Drill(_)) {
            continue;
        }
        let reason = match layer.identity.role.known() {
            Some(LayerRole::Drill) => {
                "the drill layer is not an Excellon file and may have holes that no Excellon file has"
            }
            // 有 Excellon 孔时不看：这种文件也可能是钻孔图，坐标不必与孔位一致
            None | Some(LayerRole::Unknown)
                if with_hits.is_empty() && all_paths(file, duplicates).any(names_drill) =>
            {
                "the Gerber file looks like a drill file (its extension is used only for drill \
                 files) and no Excellon file has holes"
            }
            _ => continue,
        };
        if has_uncounted_holes(layer, layers, &drilled) {
            found.push((layer.path.clone(), reason.to_owned()));
        }
    }
    found
}

/// 说明 path 可能漏读钻孔（`BoardModel::drill_gaps`）的上游诊断：像钻孔而没有读入，以及 Excellon 解析器使孔数不可信
/// （`DrillDoc::counts_trusted`）的全部原因。其中 excellon_hit_count_untrusted 与 excellon_tool_change_missing
/// 同时阻断孔位。
pub(crate) fn gap_ids(upstream: &[Diagnostic], path: &str) -> Vec<DiagId> {
    upstream
        .iter()
        .filter(|d| {
            matches!(
                d.code,
                DiagCode::Ingest(IngestCode::SuspectedDrill)
                    | DiagCode::Excellon(
                        ExcellonCode::HitCountUntrusted
                            | ExcellonCode::ToolChangeMissing
                            | ExcellonCode::SlotUnsupported
                            | ExcellonCode::EndMissing
                    )
            ) && d.spans.iter().any(|s| s.path == path)
        })
        .map(|d| d.id.clone())
        .collect()
}

/// 同一个孔或槽在 Gerber 与 Excellon 中的边界每侧允许差多少。按真实包定：同一个孔的边界最多差 6 µm（坐标舍入，
/// 孔径差不到 2 µm），用重叠圆孔钻成的槽，孔与孔之间的边上最多剩 67 µm；槽里只有一个居中的同宽圆孔时，两端
/// 各剩 75 µm 以上，只有长宽相差不到 0.1 mm 的少数短槽小于此，认不出来。
const COVER_SLACK: Nm = Nm(70_000);

/// 一个 Excellon 孔（没有段的路径）或槽。
struct Drilled {
    path: SlotPath,
    diameter: Option<Nm>,
    bbox: BBox,
}

/// 全部 Excellon 孔与槽；孔位被阻断的文件没有。
fn drilled_holes(layers: &[BoardLayer]) -> Vec<Drilled> {
    let mut drilled = Vec::new();
    for layer in layers {
        let LayerContent::Drill(doc) = &layer.content else {
            continue;
        };
        let hits = doc.hits.known().into_iter().flatten().map(|h| {
            let path = SlotPath::Route {
                start: h.at,
                segments: Vec::new(),
            };
            (h.tool, path, h.pos)
        });
        let slots = doc.slots.known().into_iter().flatten();
        let slots = slots.map(|s| (s.tool, s.path.clone(), s.pos));
        drilled.extend(hits.chain(slots).map(|(tool, path, pos)| {
            let diameter = doc.tools.get(&tool);
            let diameter = diameter.and_then(|t| t.diameter.known().copied());
            Drilled {
                bbox: slot_bbox(&path, diameter, pos),
                path,
                diameter,
            }
        }));
    }
    drilled
}

/// Gerber 钻孔层有孔或槽没有计入，或几何不可用：擦去全部 Excellon 孔与槽（每侧加宽 [`COVER_SLACK`]）后，还有 Dark
/// 图元剩下一部分。只落在图元内的圆孔（先钻后铣的定位孔）因此不算。孔径未知的孔与槽按图元较窄一边的宽度
/// 看待，即只比较位置：它们已计入孔数，未知的孔径由别处阻断。
///
/// 非镀铜层中与板框层的某个 region 相同的 region 是板内开口（Altium 把它写进两个文件），由板框给出，不看。
fn has_uncounted_holes(layer: &BoardLayer, layers: &[BoardLayer], drilled: &[Drilled]) -> bool {
    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let mut expand = |layer: &BoardLayer| expand_one(layer, &mut meter)?.items.known().cloned();
    let Some(items) = expand(layer) else {
        return true;
    };
    let outline: Vec<Item> = if layer.identity.plating == Some(Plating::NonPlated) {
        let profiles = profile_layers(layers).into_iter();
        let items = profiles.filter_map(|i| expand(&layers[i]));
        items.flatten().collect()
    } else {
        Vec::new()
    };
    let boxes: Vec<BBox> = drilled.iter().map(|d| d.bbox).collect();
    let index = ItemIndex::new(&boxes);
    items
        .iter()
        .filter(|item| item.polarity == Polarity::Dark)
        .filter(|item| !outline.iter().any(|o| same_region(&item.shape, &o.shape)))
        .any(|item| {
            let near = index.intersecting(item.bbox());
            let near = near.into_iter().map(|i| &drilled[i as usize]);
            !is_covered(&layer.path, item, near)
        })
}

/// near 的孔与槽盖住整个图元，见 [`has_uncounted_holes`]。
fn is_covered<'a>(path: &str, item: &Item, near: impl Iterator<Item = &'a Drilled>) -> bool {
    let bbox = item.bbox();
    let narrow = bbox.width().min(bbox.height()).unwrap_or(Nm::ZERO);
    let mut parts = vec![item.clone()];
    for hole in near {
        let width = hole.diameter.unwrap_or(narrow).0;
        let width = Nm(width.saturating_add(2 * COVER_SLACK.0));
        let shapes = slot_shapes(&hole.path, width).into_iter();
        parts.extend(shapes.map(|shape| Item {
            polarity: Polarity::Clear,
            ..synthetic_item(shape, item.origin.pos)
        }));
    }
    if parts.len() == 1 {
        return false;
    }
    let options = ComposeOptions {
        layer_path: path.to_owned(),
        region_fill: Some(RegionFill::NonZero),
    };
    let rest = compose_layer(&parts, &options).shapes;
    rest.known().is_some_and(Vec::is_empty)
}

/// 两个 region 的轮廓逐点相同（不看源位置）。
fn same_region(a: &Shape, b: &Shape) -> bool {
    let (Shape::Region { contours: a, .. }, Shape::Region { contours: b, .. }) = (a, b) else {
        return false;
    };
    let points = |c: &Contour| (c.start, c.segments.clone());
    a.iter().map(points).eq(b.iter().map(points))
}

/// 格式未识别而像钻孔的文件：（path，原因）。扩展名看该文件的全部拷贝：只看保留的那份会漏掉与别的文件同为
/// 0 字节的 .drl。
fn suspected_drill(
    file: &SourceFile,
    duplicates: &[Duplicate],
    counted: &[&str],
    with_hits: &[&str],
) -> Option<(String, String)> {
    if file.format.is_some() {
        return None;
    }
    if !with_hits.is_empty() && is_g_code(&file.bytes) {
        return None;
    }
    let by_content = looks_like_drill(&file.bytes);
    let no_holes = has_no_holes(&file.bytes);
    let named = all_paths(file, duplicates).find(|path| {
        names_drill(path)
            && !is_altium_drl_copy(path, counted)
            && !(no_holes && beside_counted_drill(path, with_hits))
    });
    let reason = match (named, by_content) {
        (Some(_), false) => "its extension is used only for drill files",
        (None, true) => "it has lines of X/Y coordinates",
        (Some(_), true) => {
            "its extension is used only for drill files and it has lines of X/Y coordinates"
        }
        (None, false) => return None,
    };
    Some((
        named.unwrap_or(&file.path).to_owned(),
        format!("the file looks like a drill file ({reason}) but its format is not recognized"),
    ))
}

/// job 声明为 function（"Copper" 或 "Profile"）的文件都在：已成为层，或（铜）是某个铜层的重复拷贝。只看
/// FileFunction 的首个字段，其余字段不合法时同样算声明。
fn declared_files_present(
    function: &str,
    job_path: &str,
    doc: &GbrJobDoc,
    duplicates: &[Duplicate],
    layers: &[BoardLayer],
) -> bool {
    let copper = copper_files(layers);
    let layer_paths: Vec<&str> = layers.iter().map(|l| l.path.as_str()).collect();
    let mut present = layer_paths.clone();
    // 铜层的重复拷贝：内容已由保留的那份检查
    let copies = duplicates.iter().filter(|d| copper.contains(&d.kept));
    present.extend(copies.map(|d| d.path.as_str()));
    let (matches, _) = match_paths(job_path, &doc.files, &present);
    doc.files.iter().zip(&matches).all(|(entry, matched)| {
        let declared = entry.file_function.as_deref().unwrap_or_default();
        declared.split(',').next() != Some(function)
            || matched
                .resolved
                .as_deref()
                .is_some_and(|path| function == "Copper" || layer_paths.contains(&path))
    })
}

/// job 条目的 Path 原文可能含用户目录（PITFALLS J5）：在以该条目为位置的诊断消息中替换为
/// `"<redacted>"`。返回是否替换过。
fn redact_job_paths(entries: &[JobFile], diags: &mut [Diagnostic]) -> bool {
    let mut redacted = false;
    for entry in entries.iter().filter(|e| pii::redact(&e.path).is_some()) {
        let quoted = format!("{:?}", entry.path);
        let replacement = format!("{:?}", pii::REDACTED);
        for diag in diags
            .iter_mut()
            .filter(|d| d.spans.first() == Some(&entry.span))
        {
            if diag.message.contains(&quoted) {
                diag.message = diag.message.replace(&quoted, &replacement);
                redacted = true;
            }
        }
    }
    redacted
}

/// gbrjob 的板级声明；generation_software 为 Vendor / Application / Version 中已声明者以空格连接。
/// 文本值经 PII 脱敏，第二项表示是否替换过。
fn job_facts(path: &str, doc: &GbrJobDoc) -> (JobFacts, bool) {
    let software = doc.generation_software.as_ref().and_then(|s| {
        let parts: Vec<&str> = [&s.vendor, &s.application, &s.version]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    });
    let mut redacted = false;
    let mut clean = |value: Option<String>| {
        value.map(|text| match pii::redact(&text) {
            Some(replacement) => {
                redacted = true;
                replacement
            }
            None => text,
        })
    };
    let stackup = doc.material_stackup.as_deref().unwrap_or_default();
    let of_type = |name: &'static str| {
        stackup.iter().filter(move |l| {
            l.layer_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(name))
        })
    };
    // 任一铜层缺 Thickness 时整体为空：只有全部铜层都声明了厚度才能用于选择器
    let copper_thicknesses = of_type("copper")
        .map(|l| l.thickness)
        .collect::<Option<Vec<Nm>>>()
        .unwrap_or_default();
    let soldermask_colors = of_type("soldermask")
        .filter_map(|l| clean(l.color.clone()))
        .collect();
    let facts = JobFacts {
        path: path.to_owned(),
        generation_software: clean(software),
        size_x: doc.size_x,
        size_y: doc.size_y,
        layer_number: doc.layer_number,
        board_thickness: doc.board_thickness,
        finish: clean(doc.finish.clone()),
        copper_thicknesses,
        soldermask_colors,
    };
    (facts, redacted)
}

/// gbrjob 板级长度的 JSON 整数界检查（G2）：size_x / size_y / board_thickness 超出
/// ±[`JSON_SAFE_COORD_MAX`] 者置为 None，并出一条阻断 `board:board/job/<field>` 的
/// json_integer_out_of_range；都在范围内时为 None。
fn guard_job_json_range(path: &str, facts: &mut JobFacts) -> Option<Diagnostic> {
    let mut fields = Vec::new();
    for (field, value) in [
        ("size_x", &mut facts.size_x),
        ("size_y", &mut facts.size_y),
        ("board_thickness", &mut facts.board_thickness),
    ] {
        if value.is_some_and(|v| !coord_in_json_range(v)) {
            *value = None;
            fields.push(field);
        }
    }
    if fields.is_empty() {
        return None;
    }
    let outputs: Vec<String> = fields
        .iter()
        .map(|field| format!("board:board/job/{field}"))
        .collect();
    Some(
        Diagnostic::new(
            CommonCode::JsonIntegerOutOfRange,
            format!(
                "job file '{path}' declares {} beyond ±{JSON_SAFE_COORD_MAX} nm, which cannot be \
                 reported as JSON integers (G2); they are reported as null",
                fields.join(", ")
            ),
        )
        .with_span(file_start(path))
        .blocking(outputs),
    )
}

fn job_pii_diag(path: &str) -> Diagnostic {
    Diagnostic::new(
        LayerCode::PiiRedacted,
        "values of the job file that look like personal information (e-mail address, user \
         directory, owner) were replaced with <redacted>",
    )
    .with_span(file_start(path))
}

/// 步骤 6：Unknown 的 tool 采用层识别给出的 plating；仍为 Unknown 的 tool 每个文件出一条诊断。
fn merge_plating(layers: &mut [BoardLayer], layer_diags: &mut [Vec<Diagnostic>]) {
    for (layer, diags) in layers.iter_mut().zip(layer_diags) {
        let BoardLayer {
            path,
            identity,
            content,
            ..
        } = layer;
        let LayerContent::Drill(doc) = content else {
            continue;
        };
        if let Some(value) = identity.plating.filter(|p| *p != Plating::Unknown) {
            for tool in doc.tools.values_mut() {
                if tool.plating.value == Plating::Unknown {
                    tool.plating = PlatingInfo {
                        value,
                        source: identity.source,
                        detail: identity.detail.clone(),
                    };
                }
            }
        }
        let unknown: Vec<u32> = doc
            .tools
            .values()
            .filter(|t| t.plating.value == Plating::Unknown)
            .map(|t| t.number)
            .collect();
        if !unknown.is_empty() {
            diags.push(unknown_plating_diagnostic(path, &unknown));
        }
    }
}

/// 步骤 7：同目录 nc_param.txt 的提示，以及格式未定的钻孔文件的几何印证。
fn apply_drill_evidence(
    files: &[SourceFile],
    layers: &mut [BoardLayer],
    layer_files: &[&SourceFile],
    layer_diags: &mut [Vec<Diagnostic>],
    overrides: &[FileOverride],
) {
    let all: Vec<&SourceFile> = files.iter().collect();
    let hints = hints_from_package(&all);
    let rerank = layers
        .iter()
        .any(|l| matches!(&l.content, LayerContent::Drill(doc) if doc.format.is_blocked()));
    let (outline, pads) = if rerank {
        (profile_outline(layers), copper_pads(layers))
    } else {
        (None, Vec::new())
    };
    for ((layer, file), diags) in layers.iter_mut().zip(layer_files).zip(layer_diags) {
        let LayerContent::Drill(doc) = &mut layer.content else {
            continue;
        };
        let own: Vec<FormatHint> = hints
            .iter()
            .filter(|(sidecar, _)| dir_of(sidecar) == dir_of(&layer.path))
            .map(|(_, hint)| hint.clone())
            .collect();
        if !own.is_empty() {
            apply_hints(doc, diags, &own);
        }
        if doc.format.is_blocked() {
            rerank_with_geometry(file, overrides, diags, outline, &pads);
        }
    }
}

/// path 中最后一个 `/` 之前的部分（没有 `/` 时为空）。
fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// 唯一 Profile 层的中心线 bbox（几何印证用）；没有或有多个 Profile 层、几何被阻断或没有
/// Dark 图元时为 None。
fn profile_outline(layers: &[BoardLayer]) -> Option<BBox> {
    let profiles = profile_layers(layers);
    let &[index] = profiles.as_slice() else {
        return None;
    };
    let expanded = expand_one(
        &layers[index],
        &mut WorkMeter::new(ExpandBudget::DEFAULT.max_weight),
    )?;
    dark_centerline_bbox(expanded.items.known()?)
}

/// L2→L3 边界的钻孔 JSON 整数界检查（G2）：Known 孔径（与 hits / slots 是否被阻断无关）或孔 /
/// 槽孔的墨迹包围盒（[`hole_bbox`] / [`slot_bbox`]）超出 ±[`JSON_SAFE_COORD_MAX`] 时出
/// json_integer_out_of_range，并把原为 Known 的 hits、slots 与越界 tool 的 diameter 置为 Blocked
/// （原为 Blocked 的 hits / slots 保持原 id）。
fn guard_drill_json_range(layers: &mut [BoardLayer], layer_diags: &mut [Vec<Diagnostic>]) {
    for (layer, diags) in layers.iter_mut().zip(layer_diags) {
        let LayerContent::Drill(doc) = &mut layer.content else {
            continue;
        };
        let Some(diag) = drill_json_range_diag(&layer.path, doc) else {
            continue;
        };
        let ids = push_blocking(diags, diag);
        if doc.hits.known().is_some() {
            doc.hits = ResultValue::Blocked(ids.clone());
        }
        if doc.slots.known().is_some() {
            doc.slots = ResultValue::Blocked(ids.clone());
        }
        for tool in doc.tools.values_mut() {
            if diameter_beyond_json_range(tool) {
                tool.diameter = ResultValue::Blocked(ids.clone());
            }
        }
    }
}

/// tool 的孔径为 Known 且超出 ±[`JSON_SAFE_COORD_MAX`]。
fn diameter_beyond_json_range(tool: &Tool) -> bool {
    tool.diameter
        .known()
        .is_some_and(|d| !coord_in_json_range(*d))
}

/// 钻孔层的越界诊断（见 [`guard_drill_json_range`]）；span 为第一个越界对象（先 tools，再 hits、
/// slots），都在范围内时为 None。
fn drill_json_range_diag(path: &str, doc: &DrillDoc) -> Option<Diagnostic> {
    let diameter = |tool: u32| {
        doc.tools
            .get(&tool)
            .and_then(|t| t.diameter.known().copied())
    };
    let far_tools: Vec<&Tool> = doc
        .tools
        .values()
        .filter(|t| diameter_beyond_json_range(t))
        .collect();
    let hits = doc.hits.known();
    let slots = doc.slots.known();
    let far_hit = hits.and_then(|hits| {
        hits.iter()
            .find(|h| !bbox_in_json_range(hole_bbox(h.at, diameter(h.tool), h.pos)))
    });
    let far_slot = slots.and_then(|slots| {
        slots
            .iter()
            .find(|s| !bbox_in_json_range(slot_bbox(&s.path, diameter(s.tool), s.pos)))
    });
    let first = far_tools
        .first()
        .map(|t| t.pos)
        .or(far_hit.map(|h| h.pos))
        .or(far_slot.map(|s| s.pos))?;
    let mut outputs = Vec::with_capacity(far_tools.len() + 2);
    if hits.is_some() {
        outputs.push(format!("file:{path}/hits"));
    }
    if slots.is_some() {
        outputs.push(format!("file:{path}/slots"));
    }
    outputs.extend(
        far_tools
            .iter()
            .map(|t| format!("file:{path}/tools/T{}/diameter", t.number)),
    );
    Some(
        Diagnostic::new(
            CommonCode::JsonIntegerOutOfRange,
            format!(
                "drill file '{path}' has a hole, slot or diameter beyond ±{JSON_SAFE_COORD_MAX} \
                 nm, which cannot be reported as JSON integers (G2); the affected outputs are \
                 blocked"
            ),
        )
        .with_span(first.to_span(path))
        .blocking(outputs),
    )
}

/// 铜层（角色已知）顶层 flash 对象的位置（L2，不展开）。
fn copper_pads(layers: &[BoardLayer]) -> Vec<Point> {
    layers
        .iter()
        .filter(|l| l.identity.role.known().is_some_and(|r| r.is_copper()))
        .filter_map(|l| match &l.content {
            LayerContent::Gerber(doc) => doc.geometry.known(),
            LayerContent::Drill(_) | LayerContent::Unparsed => None,
        })
        .flat_map(|stream| {
            stream.objects.iter().filter_map(|o| match &o.kind {
                ObjectKind::Flash { at, .. } => Some(*at),
                _ => None,
            })
        })
        .collect()
}

fn board_file(file: &SourceFile) -> BoardFile {
    BoardFile {
        id: file.id,
        path: file.path.clone(),
        format: file.format,
        sha256_hex: file.sha256.iter().map(|b| format!("{b:02x}")).collect(),
        byte_len: file.bytes.len() as u64,
    }
}

/// 角色为 profile 的 Gerber 层下标（按 layers 顺序）。
pub(crate) fn profile_layers(layers: &[BoardLayer]) -> Vec<usize> {
    layers
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            l.identity.role.known() == Some(&LayerRole::Profile)
                && matches!(l.content, LayerContent::Gerber(_))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Dark 图元中心线包围盒（[`Item::centerline_bbox`]）的并集；没有 Dark 图元时为 None。
pub(crate) fn dark_centerline_bbox(items: &[Item]) -> Option<BBox> {
    items
        .iter()
        .filter(|item| item.polarity == Polarity::Dark)
        .map(Item::centerline_bbox)
        .reduce(BBox::union)
}

/// 孔的墨迹包围盒；孔径未知时退化为孔心。
pub(crate) fn hole_bbox(at: Point, diameter: Option<Nm>, pos: SrcPos) -> BBox {
    match diameter {
        Some(diameter) => ink_bbox(
            Shape::Circle {
                center: at,
                diameter,
            },
            pos,
        ),
        None => BBox::from_point(at),
    }
}

/// 槽孔的墨迹包围盒（宽度 = 孔径）；孔径未知时为中心线包围盒。
pub(crate) fn slot_bbox(path: &SlotPath, diameter: Option<Nm>, pos: SrcPos) -> BBox {
    let width = diameter.unwrap_or(Nm::ZERO);
    match path {
        SlotPath::Line { from, to } => ink_bbox(
            Shape::Stroke {
                from: *from,
                to: *to,
                width,
            },
            pos,
        ),
        SlotPath::Route { start, segments } => {
            let mut at = *start;
            let mut bbox = ink_bbox(
                Shape::Circle {
                    center: at,
                    diameter: width,
                },
                pos,
            );
            for segment in segments {
                let (shape, end) = match segment {
                    Segment::Line { to } => (
                        Shape::Stroke {
                            from: at,
                            to: *to,
                            width,
                        },
                        *to,
                    ),
                    Segment::Arc(arc) => (Shape::ArcStroke { arc: *arc, width }, arc.end),
                };
                bbox = bbox.union(ink_bbox(shape, pos));
                at = end;
            }
            bbox
        }
    }
}

/// 槽孔的形状（与 render 的 slot_shapes 相同）：直线槽一段描边，路由每段一条描边，没有段时为起点的圆。
pub(crate) fn slot_shapes(path: &SlotPath, width: Nm) -> Vec<Shape> {
    match path {
        SlotPath::Line { from, to } => vec![Shape::Stroke {
            from: *from,
            to: *to,
            width,
        }],
        SlotPath::Route { start, segments } => {
            let mut at = *start;
            let mut shapes = Vec::with_capacity(segments.len());
            for segment in segments {
                let (shape, end) = match segment {
                    Segment::Line { to } => (
                        Shape::Stroke {
                            from: at,
                            to: *to,
                            width,
                        },
                        *to,
                    ),
                    Segment::Arc(arc) => (Shape::ArcStroke { arc: *arc, width }, arc.end),
                };
                shapes.push(shape);
                at = end;
            }
            if shapes.is_empty() {
                shapes.push(Shape::Circle {
                    center: *start,
                    diameter: width,
                });
            }
            shapes
        }
    }
}

/// 用展开图元的包围盒规则（半宽向上取整、圆弧含轴向极值点）计算单个形状的包围盒。
fn ink_bbox(shape: Shape, pos: SrcPos) -> BBox {
    synthetic_item(shape, pos).bbox()
}

/// 不来自 Gerber 展开的 Dark 图元。
fn synthetic_item(shape: Shape, pos: SrcPos) -> Item {
    Item {
        polarity: Polarity::Dark,
        origin: ItemOrigin {
            object: 0,
            instance: 0,
            pos,
            aperture: None,
            kind: synthetic_kind(&shape),
            attrs: AttrSetId::EMPTY,
            block: None,
        },
        shape,
    }
}

/// 不来自 Gerber 展开的合成图元（钻孔、标记、测试样例）的对象种类：按形状取 Stroke → draw、
/// ArcStroke → arc、Region → region，其余 → flash。展开图元的种类以 ItemOrigin.kind 为准。
pub(crate) fn synthetic_kind(shape: &Shape) -> ItemKind {
    match shape {
        Shape::Stroke { .. } => ItemKind::Draw,
        Shape::ArcStroke { .. } => ItemKind::Arc,
        Shape::Region { .. } => ItemKind::Region,
        Shape::Circle { .. } | Shape::Polygon { .. } | Shape::Group { .. } => ItemKind::Flash,
    }
}

/// tool 的显示名："T01"（至少两位）。
pub(crate) fn tool_label(number: u32) -> String {
    format!("T{number:02}")
}

/// JSON 中的包围盒 `{"x0":..,"y0":..,"x1":..,"y1":..}`（nm，闭区间）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BBoxJson {
    pub x0: Nm,
    pub y0: Nm,
    pub x1: Nm,
    pub y1: Nm,
}

impl From<BBox> for BBoxJson {
    fn from(b: BBox) -> BBoxJson {
        BBoxJson {
            x0: b.min.x,
            y0: b.min.y,
            x1: b.max.x,
            y1: b.max.y,
        }
    }
}
