//! L1→L2 加载编排（调用各 Importer）。所有者：TASK-014
//!
//! [`load_board`] 是 inspect / query / measure / render 共用的装载入口：
//!
//! 1. `ingest_paths` 读入全部输入；[`IngestError`] 经 `From` 原样转为 [`CommandError`]；
//! 2. 校验按文件覆盖参数（先于任何解析）：file 逐字节等于某个输入 path，参数适用于该文件的格式，
//!    取值合法，同一 (file, arg) 只出现一次；任一不满足 → invalid_args；
//! 3. 按嗅探格式调用 Gerber / Excellon / gbrjob 的 Importer（只传本文件的覆盖），无法识别的文件
//!    只登记为 BoardFile；
//! 4. 多个 job 文件时取 path 字节序第一个，其余各出一条 layer_job_multiple；JSON 语法 job 的
//!    FilesAttributes 经 `match_paths` 匹配包内 Gerber / Excellon 文件后转为 gbrjob 来源的
//!    RoleClaim（Gerber 属性语法的 job 不列文件，不做匹配）；
//! 5. X2 / XNC 属性 + job 声明 + 文件名规则交给 `identify_layers`，再求叠层顺序；
//! 6. 钻孔镀铜合并：仍为 Unknown 的 tool 采用层识别给出的 plating，此后仍为 Unknown 的 tool
//!    每个文件出一条 excellon_plating_unknown；
//! 7. 同目录 nc_param.txt 的提示与几何印证（唯一 Profile 层的中心线 bbox、铜层 flash 点）只给
//!    格式候选追加证据、调整 confidence，chosen 与 Blocked 字段不变（D4 + C3）；
//! 8. gbrjob 板级声明经 PII 脱敏写入 JobFacts；全部诊断 sort_diagnostics + assign_ids。
//!
//! 除读取输入外没有副作用。本文件另提供 inspect / query 共用的几何辅助：Profile 层选择、
//! Dark 中心线包围盒、钻孔 / 槽孔包围盒与 JSON 包围盒。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use copperlens_formats::excellon::plating::unknown_plating_diagnostic;
use copperlens_formats::excellon::sidecar::hints_from_package;
use copperlens_formats::excellon::{apply_hints, rerank_with_geometry, ExcellonImporter};
use copperlens_formats::gbrjob::paths::match_paths;
use copperlens_formats::gbrjob::{GbrJobDoc, GbrJobImporter, GbrJobSyntax, JobFile};
use copperlens_formats::gerber::GerberImporter;
use copperlens_formats::importer::Importer;
use copperlens_formats::{excellon, gerber};
use copperlens_geom::expand::{expand_layer, ExpandBudget, Expanded, Item, ItemOrigin, Shape};
use copperlens_model::attrs::FileAttribute;
use copperlens_model::board::{BoardFile, BoardLayer, BoardModel, JobFacts, LayerContent};
use copperlens_model::diag::{assign_ids, sort_diagnostics, Diagnostic, LayerCode};
use copperlens_model::drill::{FormatHint, Plating, PlatingInfo, SlotPath};
use copperlens_model::graphics::{BBox, ObjectKind, Polarity, Segment, SrcPos};
use copperlens_model::layer::{parse_layer_role_override, LayerRole, RoleClaim};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::{FileOverride, FormatKind, SourceFile, Span};
use copperlens_spec::envelope::CommandError;
use serde::Serialize;

use crate::identify::{self, IdentifyInput};
use crate::ingest::{ingest_paths, IngestError, DEFAULT_LIMITS};
use crate::inspect::pii;

/// 层角色覆盖参数（Gerber 与 Excellon 都适用）。
const LAYER_ROLE: &str = "layer_role";
/// region 填充规则覆盖参数（只用于 Gerber，由多边形化使用，解析器不读取）。
const REGION_FILL: &str = "region_fill";
const REGION_FILL_VALUES: [&str; 3] = ["nonzero", "evenodd", "skip"];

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
    validate_overrides(&files, overrides)?;
    let mut diagnostics = ingested.diagnostics;

    let mut parsed: Vec<Parsed> = Vec::new();
    let mut jobs: Vec<(&SourceFile, Option<GbrJobDoc>)> = Vec::new();
    for file in &files {
        let own: Vec<FileOverride> = overrides
            .iter()
            .filter(|o| o.file == file.path)
            .cloned()
            .collect();
        match file.format {
            Some(FormatKind::Gerber) => {
                let (doc, diags) = GerberImporter::import(file, &own);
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
        let (facts, facts_redacted) = job_facts(&file.path, doc);
        if paths_redacted || facts_redacted {
            diagnostics.push(job_pii_diag(&file.path));
        }
        job = Some(facts);
    }

    // 层识别与叠层顺序
    let mut identify_inputs = Vec::with_capacity(parsed.len());
    for p in &parsed {
        let (mut claims, diags) =
            identify::claims_from_file_attrs(&p.file.path, file_attrs(&p.content));
        diagnostics.extend(diags);
        claims.extend(job_claims.remove(&p.file.path).unwrap_or_default());
        identify_inputs.push(IdentifyInput {
            path: p.file.path.clone(),
            format: p.format,
            claims,
        });
    }
    let (identities, identify_diags) = identify::identify_layers(&identify_inputs, overrides);
    diagnostics.extend(identify_diags);
    let job_layer_number = job.as_ref().and_then(|j: &JobFacts| j.layer_number);
    let (stack_order, stack_diags) =
        identify::stack_order(&identities, &layer_paths, job_layer_number);
    diagnostics.extend(stack_diags);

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

    diagnostics.extend(layer_diags.into_iter().flatten());
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    Ok(LoadedBoard {
        board: BoardModel {
            files: files.iter().map(board_file).collect(),
            layers,
            stack_order,
            job,
        },
        diagnostics,
    })
}

/// 展开每个 Gerber 层（预算 [`ExpandBudget::DEFAULT`]），结果与 `board.layers` 下标对齐；
/// 非 Gerber 层与 geometry 为 Blocked 的层为 None。
pub fn expand_layers(board: &BoardModel) -> Vec<Option<Expanded>> {
    board
        .layers
        .iter()
        .map(|layer| match &layer.content {
            LayerContent::Gerber(doc) => doc
                .geometry
                .known()
                .map(|stream| expand_layer(&layer.path, stream, &ExpandBudget::DEFAULT)),
            LayerContent::Drill(_) | LayerContent::Unparsed => None,
        })
        .collect()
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
    let facts = JobFacts {
        path: path.to_owned(),
        generation_software: clean(software),
        size_x: doc.size_x,
        size_y: doc.size_y,
        layer_number: doc.layer_number,
        board_thickness: doc.board_thickness,
        finish: clean(doc.finish.clone()),
    };
    (facts, redacted)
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
    let LayerContent::Gerber(doc) = &layers[index].content else {
        return None;
    };
    let expanded = expand_layer(
        &layers[index].path,
        doc.geometry.known()?,
        &ExpandBudget::DEFAULT,
    );
    dark_centerline_bbox(expanded.items.known()?)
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

/// 用展开图元的包围盒规则（半宽向上取整、圆弧含轴向极值点）计算单个形状的包围盒。
fn ink_bbox(shape: Shape, pos: SrcPos) -> BBox {
    Item {
        polarity: Polarity::Dark,
        shape,
        origin: ItemOrigin {
            object: 0,
            instance: 0,
            pos,
            aperture: None,
        },
    }
    .bbox()
}

/// tool 的显示名："T01"（至少两位）。
pub(crate) fn tool_label(number: u32) -> String {
    format!("T{number:02}")
}

/// JSON 中的包围盒 `{"x0":..,"y0":..,"x1":..,"y1":..}`（nm，闭区间）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct BBoxJson {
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
