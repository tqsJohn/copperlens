//! inspect 的输出结构（字段顺序即 JSON 顺序）与组装。
//!
//! 长度一律为整数 nm；无法确定的值为 null（Blocked 的原因在诊断中）。回显文件内容的文本值
//! （属性字段、识别来源说明、格式来源说明）经 PII 脱敏，每层最多出一条 layer_pii_redacted。光圈尺寸
//! 超出 2^53−1 nm 时为 null，每层前 DIAG_PER_CODE_MAX（100）个越界 D 码各出一条
//! json_integer_out_of_range（G2），其余汇总为一条（BlockFolder）。
//!
//! 每层的 x2（S3 TASK-005）：Gerber 层且展开 Known 时为对象，nets / components / pads 为
//! [`crate::x2::LayerX2`] 中网络、元件与焊盘集合的大小（行有效属性的原始值去重，不脱敏、不看
//! inner_attrs，与 query 的 X2 过滤同源）；component_layer 只对 `.FileFunction` 为
//! `Component,L<n>,Top|Bot` 的层给出 {index, side}（角色仍为 other）。Excellon 层（对象级属性不可用，
//! 与 query 的 x2_unavailable_layers 一致）、Unparsed 层与展开被阻断的层为 null。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_formats::excellon::overrides::{format_value, FormatSpec};
use copperlens_model::aperture::{ApertureDef, ApertureHole};
use copperlens_model::attrs::FileAttribute;
use copperlens_model::board::{BoardLayer, BoardModel, JobFacts, LayerContent};
use copperlens_model::decimal::{decimal_to_nm, Decimal, LengthUnit};
use copperlens_model::diag::{
    assign_ids, BlockFolder, CommonCode, Confidence, DiagId, Diagnostic, LayerCode, ResolveArg,
    DIAG_PER_CODE_MAX,
};
use copperlens_model::drill::{DrillDoc, ExcellonFormat, NumberFormat, Plating};
use copperlens_model::graphics::{
    BBox, CoordFormat, FilePolarity, GerberDoc, ImagePolarity, Notation, ZeroOmission,
};
use copperlens_model::json::checked_json_int;
use copperlens_model::layer::{FileFunction, LayerIdentity, LayerRole, LayerSide};
use copperlens_model::nm::Nm;
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FormatKind, Provenance, Source};
use serde::Serialize;

use super::pii::Redactor;
use crate::identify::COPPER_COUNT_OUTPUT;
use crate::load::{hole_bbox, slot_bbox, tool_label, BBoxJson, LayerGeometry};
use crate::x2::LayerX2;

#[derive(Debug, Serialize)]
pub(super) struct InspectData {
    pub files: Vec<FileSummary>,
    pub board: BoardSummary,
    pub layers: Vec<LayerSummary>,
}

#[derive(Debug, Serialize)]
pub(super) struct FileSummary {
    pub path: String,
    pub format: Option<FormatKind>,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub(super) struct BoardSummary {
    pub copper_layer_count: ResultValue<usize>,
    pub stackup: Option<Vec<StackupEntry>>,
    pub outline: Option<OutlineSummary>,
    pub job: Option<JobSummary>,
    pub holes: HoleSummary,
}

#[derive(Debug, Serialize)]
pub(super) struct StackupEntry {
    /// 从顶到底，从 1 起。
    pub position: usize,
    pub path: String,
    pub role: ResultValue<LayerRole>,
}

#[derive(Debug, Serialize)]
pub(super) struct OutlineSummary {
    /// "profile_layer" 或 "gbrjob"。
    pub source: &'static str,
    pub source_path: String,
    /// gbrjob 只声明尺寸、不声明位置，此时为 null。
    pub bbox_nm: Option<BBoxJson>,
    pub width_nm: Option<Nm>,
    pub height_nm: Option<Nm>,
    /// Profile 层是推断的（见 `LayerIdentity::inferred`）；gbrjob 尺寸为 false。
    pub inferred: bool,
}

impl OutlineSummary {
    pub(super) fn from_profile(path: &str, bbox: BBox, inferred: bool) -> OutlineSummary {
        OutlineSummary {
            source: "profile_layer",
            source_path: path.to_owned(),
            bbox_nm: Some(bbox.into()),
            width_nm: bbox.width(),
            height_nm: bbox.height(),
            inferred,
        }
    }
}

/// gbrjob 的板级声明（JobFacts 原样透出）。
#[derive(Debug, Serialize)]
pub(super) struct JobSummary {
    pub path: String,
    pub generation_software: Option<String>,
    pub size_x: Option<Nm>,
    pub size_y: Option<Nm>,
    pub layer_number: Option<u32>,
    pub board_thickness: Option<Nm>,
    pub finish: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct HoleSummary {
    pub total_hits: u64,
    pub total_slots: u64,
    /// total_slots 中的 G85 直线槽与路由槽（M15 … M16）。
    pub g85_slots: u64,
    pub routed_slots: u64,
    pub counts_trusted: bool,
    pub by_diameter: Vec<HoleBucket>,
}

/// 同一孔径与镀铜状态的孔数；孔径 Blocked 的 tool 计入 diameter_nm 为 null 的行。
#[derive(Debug, Serialize)]
pub(super) struct HoleBucket {
    pub diameter_nm: Option<Nm>,
    pub plating: Plating,
    pub hits: u64,
    pub slots: u64,
}

#[derive(Debug, Serialize)]
pub(super) struct LayerSummary {
    pub path: String,
    pub format: Option<FormatKind>,
    pub role: ResultValue<LayerRole>,
    pub copper_index: Option<u32>,
    pub role_source: Option<Source>,
    pub role_detail: Option<String>,
    pub confidence: Confidence,
    pub conflicted: bool,
    pub inferred: bool,
    pub claims: Vec<ClaimSummary>,
    pub file_polarity: Option<FilePolarity>,
    pub image_polarity: Option<ImagePolarity>,
    pub units: Option<LengthUnit>,
    pub coord_format: Option<String>,
    pub attributes: Vec<AttributeSummary>,
    pub bbox_nm: Option<BBoxJson>,
    pub object_counts: Option<ObjectCounts>,
    pub apertures: Option<Vec<ApertureSummary>>,
    pub drill: Option<DrillSummary>,
    pub x2: Option<X2Summary>,
}

/// 一层的 X2 实体计数（原始值去重）。
#[derive(Debug, Serialize)]
pub(super) struct X2Summary {
    pub component_layer: Option<ComponentLayerSummary>,
    pub nets: u64,
    pub components: u64,
    pub pads: u64,
}

/// 元件层的层号与板面（side 为 "top" / "bottom"）。
#[derive(Debug, Serialize)]
pub(super) struct ComponentLayerSummary {
    pub index: u32,
    pub side: &'static str,
}

#[derive(Debug, Serialize)]
pub(super) struct ClaimSummary {
    pub source: Source,
    pub role: LayerRole,
    pub copper_index: Option<u32>,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub(super) struct AttributeSummary {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct ObjectCounts {
    pub flashes: u64,
    pub lines: u64,
    pub arcs: u64,
    pub regions: u64,
    pub step_repeats: u64,
}

/// 一个 D 码。size_nm：circle → `[直径]`，rect / obround → `[x, y]`，polygon → `[外接直径, 顶点数]`；
/// macro 给出宏名与参数个数，block 给出块内对象数；定义不可用（几何被阻断或 D 码未定义）时
/// shape 与尺寸为 null，使用次数照常给出。
#[derive(Debug, Serialize)]
pub(super) struct ApertureSummary {
    pub dcode: String,
    pub shape: Option<&'static str>,
    pub size_nm: Option<Vec<Nm>>,
    pub hole_nm: Option<Vec<Nm>>,
    pub macro_name: Option<String>,
    pub macro_params: Option<usize>,
    pub block_objects: Option<usize>,
    pub flashes: u64,
    pub draws: u64,
}

#[derive(Debug, Serialize)]
pub(super) struct DrillSummary {
    /// 可原样作为 excellon_format 覆盖值。
    pub format: Option<String>,
    pub format_sources: Vec<Provenance>,
    pub counts_trusted: bool,
    pub tools: Vec<ToolSummary>,
}

#[derive(Debug, Serialize)]
pub(super) struct ToolSummary {
    pub tool: String,
    pub diameter_nm: Option<Nm>,
    pub plating: Plating,
    pub plating_source: Option<Source>,
    pub hits: u64,
    pub slots: u64,
    pub g85_slots: u64,
    pub routed_slots: u64,
}

/// 组装 inspect 的 data；返回值第二项为 layer_pii_redacted（每层最多一条）、光圈尺寸的
/// json_integer_out_of_range（每层前 100 个越界 D 码各一条，其余汇总为一条）与
/// layer_copper_missing（[`copper_missing`]）诊断。
/// geometry 与 board.layers 下标对齐。
pub(super) fn inspect_data(
    board: &BoardModel,
    geometry: &[Option<LayerGeometry>],
    outline: Option<OutlineSummary>,
) -> (InspectData, Vec<Diagnostic>) {
    let order: Vec<usize> = match &board.stack_order {
        ResultValue::Known(order) => order.clone(),
        ResultValue::Blocked(_) => (0..board.layers.len()).collect(),
    };
    let mut diags = Vec::new();
    let layers = order
        .iter()
        .map(|&i| {
            let mut redactor = Redactor::default();
            let summary = layer_summary(
                board,
                &board.layers[i],
                geometry[i].as_ref(),
                &mut redactor,
                &mut diags,
            );
            diags.extend(redactor.diagnostic(&board.layers[i].path));
            summary
        })
        .collect();
    let data = InspectData {
        files: board
            .files
            .iter()
            .map(|f| FileSummary {
                path: f.path.clone(),
                format: f.format,
                sha256: f.sha256_hex.clone(),
                bytes: f.byte_len,
            })
            .collect(),
        board: BoardSummary {
            copper_layer_count: copper_layer_count(board),
            stackup: stackup(board),
            outline,
            job: board.job.as_ref().map(job_summary),
            holes: holes(board),
        },
        layers,
    };
    diags.extend(copper_missing(board));
    (data, diags)
}

/// 没有角色已知为铜的层时的 layer_copper_missing：没有识别出铜层不等于铜层数为 0，单个层文件与
/// 空包也不例外。resolve_with 建议把角色未知或为 other 的 Gerber 层声明为铜。
///
/// 只由 inspect 与 measure 输出：放进 load_board 会改变 audit / render / query / diff 的 status。
pub(crate) fn copper_missing(board: &BoardModel) -> Option<Diagnostic> {
    let role = |l: &BoardLayer| l.identity.role.known().copied();
    if board
        .layers
        .iter()
        .any(|l| role(l).is_some_and(|r| r.is_copper()))
    {
        return None;
    }
    let missing = Diagnostic::new(
        LayerCode::CopperMissing,
        "no layer is identified as copper: the copper layer count is unknown; declare every \
         copper layer with layer_role",
    )
    .blocking([COPPER_COUNT_OUTPUT]);
    Some(
        board
            .layers
            .iter()
            .filter(|l| {
                matches!(l.content, LayerContent::Gerber(_))
                    && matches!(role(l), Some(LayerRole::Unknown | LayerRole::Other))
            })
            .fold(missing, |diag, l| {
                diag.with_resolve(ResolveArg::file_override(
                    "layer_role",
                    &l.path,
                    "Copper:L1:Top",
                ))
            }),
    )
}

/// 铜层角色已知的层数；任一层 role 为 Blocked、叠层顺序为 Blocked 或没有角色已知为铜的层
/// （[`copper_missing`]）时为 Blocked。
pub(crate) fn copper_layer_count(board: &BoardModel) -> ResultValue<usize> {
    let mut blocked: Vec<DiagId> = Vec::new();
    let mut any_blocked = false;
    for layer in &board.layers {
        if let ResultValue::Blocked(ids) = &layer.identity.role {
            any_blocked = true;
            blocked.extend(ids.iter().cloned());
        }
    }
    if let ResultValue::Blocked(ids) = &board.stack_order {
        any_blocked = true;
        blocked.extend(ids.iter().cloned());
    }
    if let Some(mut missing) = copper_missing(board) {
        assign_ids(std::slice::from_mut(&mut missing));
        any_blocked = true;
        blocked.push(missing.id);
    }
    if any_blocked {
        return ResultValue::Blocked(blocked);
    }
    ResultValue::Known(
        board
            .layers
            .iter()
            .filter(|l| l.identity.role.known().is_some_and(|r| r.is_copper()))
            .count(),
    )
}

fn stackup(board: &BoardModel) -> Option<Vec<StackupEntry>> {
    let order = board.stack_order.known()?;
    Some(
        order
            .iter()
            .zip(1..)
            .map(|(&i, position)| StackupEntry {
                position,
                path: board.layers[i].path.clone(),
                role: board.layers[i].identity.role.clone(),
            })
            .collect(),
    )
}

fn job_summary(job: &JobFacts) -> JobSummary {
    JobSummary {
        path: job.path.clone(),
        generation_software: job.generation_software.clone(),
        size_x: job.size_x,
        size_y: job.size_y,
        layer_number: job.layer_number,
        board_thickness: job.board_thickness,
        finish: job.finish.clone(),
    }
}

/// 全部钻孔层的孔数与孔径分布：按 (孔径, 镀铜) 分组，孔径升序、null 在最后；没有孔的 tool 不计。
/// 有疑似钻孔而格式未识别的文件时孔数不可信：其中的孔没有计入。
fn holes(board: &BoardModel) -> HoleSummary {
    let mut summary = HoleSummary {
        total_hits: 0,
        total_slots: 0,
        g85_slots: 0,
        routed_slots: 0,
        counts_trusted: !board.files.iter().any(|f| f.suspected_drill),
        by_diameter: Vec::new(),
    };
    let mut buckets: BTreeMap<(bool, Option<Nm>, Plating), (u64, u64)> = BTreeMap::new();
    for layer in &board.layers {
        let LayerContent::Drill(doc) = &layer.content else {
            continue;
        };
        summary.counts_trusted &= doc.counts_trusted;
        for (number, counts) in &doc.counts {
            summary.total_hits += counts.hits;
            summary.total_slots += counts.slots;
            summary.g85_slots += counts.slots - counts.routed_slots;
            summary.routed_slots += counts.routed_slots;
            if counts.hits == 0 && counts.slots == 0 {
                continue;
            }
            let tool = doc.tools.get(number);
            let diameter = tool.and_then(|t| t.diameter.known().copied());
            let plating = tool.map_or(Plating::Unknown, |t| t.plating.value);
            let bucket = buckets
                .entry((diameter.is_none(), diameter, plating))
                .or_default();
            bucket.0 += counts.hits;
            bucket.1 += counts.slots;
        }
    }
    summary.by_diameter = buckets
        .into_iter()
        .map(|((_, diameter_nm, plating), (hits, slots))| HoleBucket {
            diameter_nm,
            plating,
            hits,
            slots,
        })
        .collect();
    summary
}

fn layer_summary(
    board: &BoardModel,
    layer: &BoardLayer,
    geometry: Option<&LayerGeometry>,
    redactor: &mut Redactor,
    diags: &mut Vec<Diagnostic>,
) -> LayerSummary {
    let identity = &layer.identity;
    let mut summary = LayerSummary {
        path: layer.path.clone(),
        format: board
            .files
            .iter()
            .find(|f| f.id == layer.file)
            .and_then(|f| f.format),
        role: identity.role.clone(),
        copper_index: identity.copper_index,
        role_source: identity.source,
        role_detail: identity.detail.as_deref().map(|d| redactor.text(d, None)),
        confidence: identity.confidence,
        conflicted: identity.conflicted,
        inferred: identity.inferred,
        claims: identity
            .claims
            .iter()
            .map(|c| ClaimSummary {
                source: c.source,
                role: c.role,
                copper_index: c.copper_index,
                detail: redactor.text(&c.detail, None),
            })
            .collect(),
        file_polarity: None,
        image_polarity: None,
        units: None,
        coord_format: None,
        attributes: Vec::new(),
        bbox_nm: None,
        object_counts: None,
        apertures: None,
        drill: None,
        x2: None,
    };
    match &layer.content {
        LayerContent::Gerber(doc) => {
            summary.file_polarity = doc.file_polarity;
            summary.image_polarity = doc.image_polarity.known().copied();
            summary.units = doc.units.known().copied();
            summary.coord_format = doc.format.known().map(coord_format);
            summary.attributes = attributes(&doc.file_attrs, &layer.path, redactor);
            summary.bbox_nm = geometry
                .and_then(|g| g.bbox.known().copied().flatten())
                .map(BBoxJson::from);
            summary.object_counts = Some(ObjectCounts {
                flashes: doc.stats.flashes,
                lines: doc.stats.lines,
                arcs: doc.stats.arcs,
                regions: doc.stats.regions,
                step_repeats: doc.stats.step_repeats,
            });
            summary.apertures = Some(apertures(doc, &layer.path, diags));
            summary.x2 = geometry
                .and_then(|g| g.x2.as_ref())
                .map(|x2| x2_summary(identity, x2));
        }
        LayerContent::Drill(doc) => {
            summary.units = doc.format.known().map(|f| f.unit);
            summary.attributes = attributes(&doc.file_attrs, &layer.path, redactor);
            summary.bbox_nm = drill_bbox(doc).map(BBoxJson::from);
            summary.drill = Some(drill_summary(doc, redactor));
        }
        LayerContent::Unparsed => {}
    }
    summary
}

fn x2_summary(identity: &LayerIdentity, x2: &LayerX2) -> X2Summary {
    let component_layer = match identity.file_function() {
        Some(FileFunction::Component { index, side }) => Some(ComponentLayerSummary {
            index,
            side: match side {
                LayerSide::Top => "top",
                LayerSide::Bottom => "bottom",
            },
        }),
        _ => None,
    };
    X2Summary {
        component_layer,
        nets: x2.nets.len() as u64,
        components: x2.components.len() as u64,
        pads: x2.pins.len() as u64,
    }
}

/// Gerber FS 的文本形式，例如 "LAX46Y46"。
fn coord_format(f: &CoordFormat) -> String {
    let zeros = match f.zeros {
        ZeroOmission::Leading => 'L',
        ZeroOmission::Trailing => 'T',
    };
    let notation = match f.notation {
        Notation::Absolute => 'A',
        Notation::Incremental => 'I',
    };
    let (i, d) = (f.int_digits, f.dec_digits);
    format!("{zeros}{notation}X{i}{d}Y{i}{d}")
}

fn attributes(
    attrs: &[FileAttribute],
    path: &str,
    redactor: &mut Redactor,
) -> Vec<AttributeSummary> {
    attrs
        .iter()
        .map(|attr| {
            let span = attr.pos.to_span(path);
            AttributeSummary {
                name: attr.name.clone(),
                fields: attr
                    .fields
                    .iter()
                    .map(|field| redactor.text(field, Some(&span)))
                    .collect(),
            }
        })
        .collect()
}

/// 全部 D 码：aperture 字典与使用统计的并集，按 D 码升序。尺寸超出 JSON 安全整数的 D 码各有一条
/// json_integer_out_of_range，经 [`BlockFolder`] 流式折叠：本层前 DIAG_PER_CODE_MAX 条追加到 diags，
/// 其余在层末汇总为一条。
fn apertures(doc: &GerberDoc, path: &str, diags: &mut Vec<Diagnostic>) -> Vec<ApertureSummary> {
    let mut folder = BlockFolder::new(DIAG_PER_CODE_MAX);
    let stream = doc.geometry.known();
    let codes: BTreeSet<_> = stream
        .into_iter()
        .flat_map(|s| s.apertures.keys().copied())
        .chain(doc.stats.aperture_use.keys().copied())
        .collect();
    let summaries = codes
        .into_iter()
        .map(|code| {
            let usage = doc
                .stats
                .aperture_use
                .get(&code)
                .copied()
                .unwrap_or_default();
            let mut summary = ApertureSummary {
                dcode: format!("D{}", code.0),
                shape: None,
                size_nm: None,
                hole_nm: None,
                macro_name: None,
                macro_params: None,
                block_objects: None,
                flashes: usage.flashes,
                draws: usage.draws,
            };
            if let Some((entry, unit)) =
                stream.and_then(|s| s.apertures.get(&code).map(|entry| (entry, s.unit)))
            {
                if describe(&entry.def, unit, &mut summary) {
                    let diag = folder.push(
                        Diagnostic::new(
                            CommonCode::JsonIntegerOutOfRange,
                            format!(
                                "aperture D{} of layer '{path}' has a size beyond 2^53−1 nm; its \
                                 size is reported as null",
                                code.0
                            ),
                        )
                        .with_span(entry.pos.to_span(path))
                        .blocking([format!("layer:{path}/apertures/D{}", code.0)]),
                    );
                    diags.extend(diag);
                }
            }
            summary
        })
        .collect();
    diags.extend(folder.finish());
    summaries
}

/// 填写 out 的形状与尺寸；返回是否有尺寸因超出 JSON 安全整数而为 null。
fn describe(def: &ApertureDef, unit: LengthUnit, out: &mut ApertureSummary) -> bool {
    let mut far = false;
    let (shape, size, hole) = match def {
        ApertureDef::Circle { diameter, hole } => {
            ("circle", nms(&[*diameter], unit, &mut far), hole)
        }
        ApertureDef::Rect { x, y, hole } => ("rect", nms(&[*x, *y], unit, &mut far), hole),
        ApertureDef::Obround { x, y, hole } => ("obround", nms(&[*x, *y], unit, &mut far), hole),
        ApertureDef::Polygon {
            outer_diameter,
            vertices,
            hole,
            ..
        } => (
            "polygon",
            // 第二项是顶点数（同样写成 JSON 整数）
            nms(&[*outer_diameter], unit, &mut far).map(|mut size| {
                size.push(Nm(i64::from(*vertices)));
                size
            }),
            hole,
        ),
        ApertureDef::Macro { name, params } => {
            out.shape = Some("macro");
            out.macro_name = Some(name.clone());
            out.macro_params = Some(params.len());
            return false;
        }
        ApertureDef::Block { objects } => {
            out.shape = Some("block");
            out.block_objects = Some(objects.len());
            return false;
        }
    };
    out.shape = Some(shape);
    out.size_nm = size;
    out.hole_nm = hole.as_ref().and_then(|hole| match hole {
        ApertureHole::Round { diameter } => nms(&[*diameter], unit, &mut far),
        ApertureHole::Rect { x, y } => nms(&[*x, *y], unit, &mut far),
    });
    far
}

/// 逐个经 decimal_to_nm 换算；任一失败时为 None。换算成功但超出 JSON 安全整数（2^53−1）时同样为
/// None，并置 far 为 true。
fn nms(values: &[Decimal], unit: LengthUnit, far: &mut bool) -> Option<Vec<Nm>> {
    values
        .iter()
        .map(|d| {
            let nm = decimal_to_nm(*d, unit).ok()?;
            if checked_json_int(nm.0).is_none() {
                *far = true;
                return None;
            }
            Some(nm)
        })
        .collect()
}

/// 全部孔与槽孔的墨迹包围盒并集；孔位 Blocked 或没有孔时为 None。
fn drill_bbox(doc: &DrillDoc) -> Option<BBox> {
    let (hits, slots) = (doc.hits.known()?, doc.slots.known()?);
    let diameter = |tool: u32| {
        doc.tools
            .get(&tool)
            .and_then(|t| t.diameter.known().copied())
    };
    hits.iter()
        .map(|h| hole_bbox(h.at, diameter(h.tool), h.pos))
        .chain(
            slots
                .iter()
                .map(|s| slot_bbox(&s.path, diameter(s.tool), s.pos)),
        )
        .reduce(BBox::union)
}

fn drill_summary(doc: &DrillDoc, redactor: &mut Redactor) -> DrillSummary {
    DrillSummary {
        format: doc.format.known().map(excellon_format_text),
        format_sources: doc
            .format_provenance
            .iter()
            .map(|p| Provenance {
                source: p.source,
                span: p.span.clone(),
                detail: p
                    .detail
                    .as_deref()
                    .map(|d| redactor.text(d, p.span.as_ref())),
            })
            .collect(),
        counts_trusted: doc.counts_trusted,
        tools: doc
            .tools
            .values()
            .map(|tool| {
                let counts = doc.counts.get(&tool.number).copied().unwrap_or_default();
                ToolSummary {
                    tool: tool_label(tool.number),
                    diameter_nm: tool.diameter.known().copied(),
                    plating: tool.plating.value,
                    plating_source: tool.plating.source,
                    hits: counts.hits,
                    slots: counts.slots,
                    g85_slots: counts.slots - counts.routed_slots,
                    routed_slots: counts.routed_slots,
                }
            })
            .collect(),
    }
}

/// excellon_format 覆盖值的写法：`"<metric|inch>,<lz|tz>,<i>:<d>"`，带小数点的格式只写单位。
fn excellon_format_text(format: &ExcellonFormat) -> String {
    let (zeros, digits) = match format.number {
        NumberFormat::Decimal => (None, None),
        NumberFormat::Fixed {
            zeros,
            int_digits,
            dec_digits,
        } => (Some(zeros), Some((int_digits, dec_digits))),
    };
    format_value(FormatSpec {
        unit: format.unit,
        zeros,
        digits,
    })
}
