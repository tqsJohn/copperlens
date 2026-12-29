//! 层识别编排（X2 > gbrjob > 文件名）。所有者：TASK-009
//!
//! 纯函数，无 I/O：把各来源对层角色的声明（[`RoleClaim`]）合并为每层的 [`LayerIdentity`]，
//! 并给出叠层顺序。gbrjob 的路径匹配由调用方完成，匹配结果经 [`claim_from_job`] 转成
//! RoleClaim 后传入，本模块不依赖任何格式解析器。
//!
//! 优先级层级（tier，越小越优先）与 confidence：
//!
//! | tier | 来源 | confidence |
//! |---|---|---|
//! | 0 | user_override（layer_role 覆盖） | high |
//! | 1 | x2_attribute / x2_comment / xnc_attribute | high |
//! | 2 | gbrjob | high |
//! | 3 | g04_metadata（Allegro 文件头）、naming_rule（Exact） | medium |
//! | 4 | naming_rule（Weak，含 PADS 与 DipTrace 的文件名） | low |
//!
//! Allegro、PADS 与 DipTrace 的声明由调用方从文件头得到（`crate::header_claims`），与 X2 / gbrjob 的声明
//! 一起传入；生成器已确认但角色不能确定的文件传入 [`HeaderIssue`]，在 layer_role_unknown 中说明原因。只有
//! 文件名给出角色时，Allegro 文件头写明的内容与它矛盾则不采用，不矛盾则采用并报 layer_role_conflict。有
//! DipTrace 的声明时不用文件名规则给出的内层铜（[`naming_claims`]）；文件名表明其他用途时仍按下述优先级处理。
//! DipTrace 的 G<n> 与 Eagle 的 ly<n> 都要看整包，在全部层识别之后才编号（[`number_inner_layers`]）。
//!
//! 不论铜层来自哪个来源，都由 [`open_stack_diag`] 检查输入是否都已识别，以及 gbrjob 声明的铜层是否都在；
//! Allegro 文件头与弱文件名规则给出的铜层没有例外。
//!
//! 最高层级（决定层）内的声明互不相容时阻断 role（layer_role_ambiguous）；决定层相容而
//! 低层级不相容时采用决定层并报 layer_role_conflict，不做静默覆盖（PITFALLS G21）。
//! 两条声明相容 = role 相同，且 copper_index、plating 相同或至少一方未给出（None）：
//! 文件名规则不知道底层铜的序号，"B_Cu" 不应与 X2 的 `Copper,L2,Bot` 冲突。例外：文件头已认定板框时，
//! 文件名 GM<n> 的 Other 只说明是机械层，不与之矛盾。
//!
//! 板框回退（[`identify_layers_with_job`]，job_has_size = false）：输入至少两个层文件（与
//! inspect 板框的单文件豁免一致）、全板没有 Profile 层、恰好一个 Gerber 层命中
//! `copperlens_naming::outline_fallback`（Altium GM1）且该层只有文件名声明时，把该层提升为
//! Profile（weak，confidence low），并报 layer_role_conflict（chosen 为 null，resolve_with
//! 另给拒绝推断的 Other）。此时 source / detail / confidence 取自追加在 claims 末尾的回退
//! 声明，是“来自最高优先级来源”的例外；`LayerIdentity::inferred` 为 true，与声明的 Profile 区分。
//!
//! 唯一的 GM<n>（n ≥ 2）只有在几何上闭合并包住全部铜时才被推断为 Profile，由 `load_board` 在
//! 各层解析之后调用（条件见 [`crate::outline_infer`]）；提升方式与 GM1 相同，追加的声明来源为
//! geometry_evidence。没有任何声明的 DesignSpark Board Outline 文件也由该模块推断，采用的是文件名
//! 声明，另追加一条 geometry_evidence 佐证。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_model::attrs::FileAttribute;
use copperlens_model::board::{BoardLayer, LayerContent};
use copperlens_model::diag::{
    assign_ids, sort_diagnostics, Candidate, Confidence, DiagId, Diagnostic, Evidence, LayerCode,
    ResolveArg, Stance, DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::drill::Plating;
use copperlens_model::graphics::GerberHeader;
use copperlens_model::layer::{
    parse_file_function, parse_layer_role_override, FileFunction, FileFunctionError, LayerIdentity,
    LayerRole, RoleClaim,
};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, FormatKind, Provenance, Source, Span};
use copperlens_naming::allegro::{states_copper, MIXED_OUTLINE_RULE};
use copperlens_naming::{
    classify, diptrace, eagle, gerber_drill, mechanical_layer, names_non_copper, outline_fallback,
    NamingMatch, Strength,
};

/// 消歧参数名。
const LAYER_ROLE: &str = "layer_role";

/// layer_stackup_order_unknown 阻断的输出。
const STACKUP_OUTPUT: &str = "board:board/stackup";
pub(crate) const COPPER_COUNT_OUTPUT: &str = "board:board/copper_layer_count";

/// 没有任何声明时给出的 layer_role 示例值（常见的层功能，均可直接使用）。
const GERBER_EXAMPLES: [&str; 9] = [
    "Copper:L1:Top",
    "Copper:L2:Bot",
    "Soldermask:Top",
    "Soldermask:Bot",
    "Legend:Top",
    "Legend:Bot",
    "Paste:Top",
    "Paste:Bot",
    "Profile:NP",
];
const EXCELLON_EXAMPLES: [&str; 2] = ["Plated:1:2:PTH", "NonPlated:1:2:NPTH"];

/// 文件头表明了生成器，但不能确定层角色。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderIssue {
    /// 英文的原因，不含文件头原文。
    pub reason: &'static str,
    /// 相关的文件头注释。
    pub span: Span,
    /// 文件名给出的角色能否采用（见 `copperlens_naming::allegro::allows_name`）；None 为文件头不是
    /// Allegro 的，或没有命中文件名规则。
    pub allows_name: Option<bool>,
    /// 底片混有板框与其他内容，不得建议声明为 Profile（见 `copperlens_naming::allegro::mixed_outline`）。
    pub mixed_outline: bool,
}

/// 一个待识别的层：文件 path、嗅探格式与调用方收集的声明（X2 / XNC 属性、gbrjob 与文件头）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifyInput {
    pub path: String,
    pub format: FormatKind,
    pub claims: Vec<RoleClaim>,
    /// 没有任何声明，或只有文件名声明时，用它说明角色未知或只取自文件名的原因。
    pub header_issue: Option<HeaderIssue>,
}

/// 取文件属性中的 `.FileFunction`，每条转为一个 RoleClaim；来源沿用属性的 source
/// （x2_attribute / x2_comment / xnc_attribute），span 指向属性所在位置。
///
/// 最后一个字段末尾的空格不计：DesignSpark 在结尾的 `*` 之前加空格，而合法值都不以空格结尾，去掉后
/// 没有第二种读法。detail 为去掉空格后的值，属性原文不变。
/// 不合法的值不产生 claim，改出 layer_file_function_invalid（消息中为属性原文）。
pub fn claims_from_file_attrs(
    path: &str,
    attrs: &[FileAttribute],
) -> (Vec<RoleClaim>, Vec<Diagnostic>) {
    let mut claims = Vec::new();
    let mut diags = Vec::new();
    for attr in attrs.iter().filter(|a| a.name == ".FileFunction") {
        let mut fields: Vec<&str> = attr.fields.iter().map(String::as_str).collect();
        if let Some(last) = fields.last_mut() {
            *last = last.trim_end_matches(' ');
        }
        let span = attr.pos.to_span(path);
        match parse_file_function(&fields) {
            Ok(function) => claims.push(declared_claim(
                attr.source,
                &function,
                fields.join(","),
                Some(span),
            )),
            Err(err) => {
                let err = FileFunctionError {
                    value: attr.fields.join(","),
                    ..err
                };
                diags.push(
                    Diagnostic::new(
                        LayerCode::FileFunctionInvalid,
                        format!(".FileFunction attribute ignored: {err}"),
                    )
                    .with_span(span),
                );
            }
        }
    }
    finish(&mut diags);
    (claims, diags)
}

/// 把 gbrjob 中某个文件的 FileFunction 声明转为 RoleClaim（source = gbrjob，span 指向作业
/// 文件中的声明）。不合法时返回 layer_file_function_invalid。
///
/// 诊断装箱返回：Diagnostic 超过 clippy::result_large_err 的 Err 大小上限，调用方用
/// `*diag` 取出。
pub fn claim_from_job(file_function: &str, span: Span) -> Result<RoleClaim, Box<Diagnostic>> {
    let fields: Vec<&str> = file_function.split(',').collect();
    match parse_file_function(&fields) {
        Ok(function) => Ok(declared_claim(
            Source::Gbrjob,
            &function,
            file_function.to_owned(),
            Some(span),
        )),
        Err(err) => {
            let mut diags = [Diagnostic::new(
                LayerCode::FileFunctionInvalid,
                format!("gbrjob FileFunction ignored: {err}"),
            )
            .with_span(span)];
            finish(&mut diags);
            let [diag] = diags;
            Err(Box::new(diag))
        }
    }
}

/// 识别每个输入层的角色，结果与 inputs 一一对应。
///
/// 对每层：layer_role 覆盖（arg == "layer_role" 且 file == path）作为 tier 0；文件名规则按
/// 格式过滤（Drill 规则只用于 Excellon，其余只用于 Gerber）后作为 tier 3 / 4；与传入的声明
/// 一起按 tier 排序后判定。全部层判定后检查功能重复（PITFALLS Z3）：同一层位置有两个及以上
/// 文件时每组报一条 layer_role_duplicate，各层 role 不变。
///
/// 等价于 `identify_layers_with_job(inputs, overrides, true)`：不做板框回退（保持原有语义）。
pub fn identify_layers(
    inputs: &[IdentifyInput],
    overrides: &[FileOverride],
) -> (Vec<LayerIdentity>, Vec<Diagnostic>) {
    identify_layers_with_job(inputs, overrides, true)
}

/// 同 [`identify_layers`]，另按 job_has_size 决定是否做板框回退。
///
/// job_has_size：gbrjob 同时声明了 SizeX 与 SizeY，且经 JSON 整数界检查后仍为 Some（此时
/// 板框可由作业文件给出）。为 false 时，若同时满足：⓪ 输入至少两个层文件（只有一个层文件时
/// 不是整板，与 inspect 板框缺失的单文件豁免一致）；① 全板没有 role 为 Profile 的层；
/// ② 恰好一个 Gerber 输入命中 `copperlens_naming::outline_fallback`；③ 该层 role 为
/// Other；④ 该层的声明全部来自文件名规则——则把回退声明追加到该层 claims 末尾（保持按
/// 优先级排列），并把该层提升为 Profile（confidence low、conflicted），另出一条
/// layer_role_conflict（chosen 为 null）。提升后 source / detail / confidence 取自这条
/// 回退声明，而不是 claims 中优先级最高者。
pub fn identify_layers_with_job(
    inputs: &[IdentifyInput],
    overrides: &[FileOverride],
    job_has_size: bool,
) -> (Vec<LayerIdentity>, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let mut identities: Vec<LayerIdentity> = inputs
        .iter()
        .map(|input| identify_one(input, overrides, &mut diags))
        .collect();
    if !job_has_size {
        promote_outline_fallback(inputs, &mut identities, &mut diags);
    }
    diags.extend(duplicate_diags(inputs, &identities));
    finish(&mut diags);
    for (input, identity) in inputs.iter().zip(&mut identities) {
        if identity.role.is_blocked() {
            identity.role = ResultValue::Blocked(blocking_ids(&diags, &role_output(&input.path)));
        }
    }
    (identities, diags)
}

/// 叠层顺序：返回 layers 的下标，从顶到底依次为 legend_top、paste_top、soldermask_top、
/// copper_top、copper_inner（按 copper_index 升序）、copper_bottom、soldermask_bottom、
/// paste_bottom、legend_bottom，然后是 profile、drill、other、unknown（role 被阻断的层同
/// unknown），同一位置按 path 字节序。paths 与 layers 一一对应。
///
/// 内层铜缺 copper_index，或两个及以上铜层占据同一位置（顶层 / 底层各只有一个，内层按
/// 序号，PITFALLS Z3）时为 Blocked，并出 layer_stackup_order_unknown。有两个及以上铜层时，缺少顶层或
/// 底层、序号与从顶到底的位置不符也是如此；没有序号的底层不核对，只有一个铜层时不检查。job_layer_number
/// 与识别出的铜层数不一致时出 layer_job_layer_count_mismatch（不阻断）。
pub fn stack_order(
    layers: &[LayerIdentity],
    paths: &[&str],
    job_layer_number: Option<u32>,
) -> (ResultValue<Vec<usize>>, Vec<Diagnostic>) {
    assert_eq!(
        layers.len(),
        paths.len(),
        "stack_order needs one path per layer"
    );
    let mut diags = Vec::new();

    let mut missing_index = Vec::new();
    let mut positions: BTreeMap<(LayerRole, Option<u32>), Vec<&str>> = BTreeMap::new();
    for (layer, &path) in layers.iter().zip(paths) {
        match layer.role.known() {
            Some(&role) if role.is_copper() => match position_key(role, layer.copper_index) {
                Some(key) => positions.entry(key).or_default().push(path),
                None => missing_index.push(path),
            },
            _ => {}
        }
    }
    let duplicated: Vec<&str> = positions
        .values()
        .filter(|group| group.len() >= 2)
        .flatten()
        .copied()
        .collect();
    let copper_count = layers
        .iter()
        .filter(|layer| layer.role.known().is_some_and(|role| role.is_copper()))
        .count();
    let mut blocked = !missing_index.is_empty() || !duplicated.is_empty();
    if blocked {
        diags.push(stackup_diag(&missing_index, &duplicated));
    } else if copper_count >= 2 {
        let missing_sides: Vec<&str> = [
            (LayerRole::CopperTop, "the top copper layer"),
            (LayerRole::CopperBottom, "the bottom copper layer"),
        ]
        .into_iter()
        .filter(|&(role, _)| !positions.contains_key(&(role, None)))
        .map(|(_, name)| name)
        .collect();
        let misnumbered = misnumbered(layers);
        blocked = !missing_sides.is_empty() || !misnumbered.is_empty();
        if blocked {
            diags.push(incomplete_diag(
                paths,
                copper_count,
                &misnumbered,
                &missing_sides,
            ));
        }
    }

    if let Some(declared) = job_layer_number {
        if usize::try_from(declared).ok() != Some(copper_count) {
            diags.push(Diagnostic::new(
                LayerCode::JobLayerCountMismatch,
                format!(
                    "gbrjob declares {declared} copper layers but {copper_count} were identified"
                ),
            ));
        }
    }

    finish(&mut diags);
    let order = if blocked {
        ResultValue::Blocked(blocking_ids(&diags, STACKUP_OUTPUT))
    } else {
        let mut order: Vec<usize> = (0..layers.len()).collect();
        order.sort_by_key(|&i| {
            let role = layers[i].role.known().copied();
            let inner_index = match role {
                Some(LayerRole::CopperInner) => layers[i].copper_index,
                _ => None,
            };
            (stack_rank(role), inner_index, paths[i])
        });
        ResultValue::Known(order)
    };
    (order, diags)
}

/// 序号与位置不符的铜层：(layers 的下标, 序号, 应有的序号)，从顶到底。两个及以上铜层从顶到底必须依次为 1..=n，
/// 没有顶层时从 2 起；同一位置有多个时只看第一个。没有序号的底层（文件名规则）不核对。只有一个铜层（单层板或
/// 单个文件）时没有可核对的，内层缺序号另行阻断，都为空。
fn misnumbered<'a>(layers: impl IntoIterator<Item = &'a LayerIdentity>) -> Vec<(usize, u32, u32)> {
    // 键的次序就是从顶到底的次序
    let mut copper = BTreeMap::new();
    for (i, layer) in layers.into_iter().enumerate() {
        let Some(&role) = layer.role.known().filter(|r| r.is_copper()) else {
            continue;
        };
        let key = position_key(role, layer.copper_index);
        if key.is_none() {
            return Vec::new();
        }
        copper.entry(key).or_insert((i, layer.copper_index));
    }
    if copper.len() < 2 {
        return Vec::new();
    }
    let has_top = copper.contains_key(&Some((LayerRole::CopperTop, None)));
    let first = if has_top { 1 } else { 2 };
    copper
        .into_values()
        .zip(first..)
        .filter_map(|((i, index), expected)| Some((i, index?, expected)))
        .filter(|&(_, index, expected)| index != expected)
        .collect()
}

/// 序号与位置不符时，由文件名推出的内层序号不可信（`G<n>` 从 1 还是从 2 起编号因工具而异），改为没有序号；
/// X2、gbrjob 等声明的序号保留原值。
pub(crate) fn drop_misnumbered(layers: &mut [BoardLayer]) {
    if misnumbered(layers.iter().map(|l| &l.identity)).is_empty() {
        return;
    }
    for layer in layers {
        let identity = &mut layer.identity;
        if identity.role == ResultValue::Known(LayerRole::CopperInner)
            && identity.source == Some(Source::NamingRule)
        {
            identity.copper_index = None;
        }
    }
}

/// 判定一层。需要阻断时 role 先填空的 Blocked，由调用方在分配诊断 id 后补上。
fn identify_one(
    input: &IdentifyInput,
    overrides: &[FileOverride],
    diags: &mut Vec<Diagnostic>,
) -> LayerIdentity {
    let path = input.path.as_str();
    let mut claims = override_claims(path, overrides, diags);
    claims.extend(input.claims.iter().cloned());
    claims.extend(naming_claims(input));
    claims.sort_by_key(tier);

    // 只有文件名给出角色时，还要看文件头写明的内容是否允许
    let issue = input.header_issue.as_ref();
    let by_name = claims
        .first()
        .is_some_and(|c| c.source == Source::NamingRule);
    let allowed = issue.and_then(|i| i.allows_name).filter(|_| by_name);
    let contradicted = allowed == Some(false);
    let Some(first) = claims.first().filter(|_| !contradicted) else {
        diags.push(unknown_diag(path, input.format, issue, contradicted));
        return LayerIdentity {
            role: ResultValue::Known(LayerRole::Unknown),
            copper_index: None,
            plating: None,
            source: None,
            detail: None,
            confidence: Confidence::Low,
            conflicted: false,
            inferred: false,
            claims,
        };
    };

    let decisive_tier = tier(first);
    let mut adopted = RoleValue::of(first);
    let mut ambiguous = false;
    let mut conflicted = false;
    // 文件头已认定板框时，GM<n> 的 Other 只说明是机械层，不与之矛盾
    let mechanical_outline = first.source == Source::G04Metadata
        && first.role == LayerRole::Profile
        && mechanical_layer(path).is_some();
    for claim in &claims {
        let value = RoleValue::of(claim);
        if adopted.compatible(value) || mechanical_outline && claim.role == LayerRole::Other {
            adopted.absorb(value);
        } else if tier(claim) == decisive_tier {
            ambiguous = true;
        } else {
            conflicted = true;
        }
    }

    if ambiguous {
        diags.push(ambiguous_diag(path, &claims, decisive_tier));
        return LayerIdentity {
            role: ResultValue::Blocked(Vec::new()),
            copper_index: None,
            plating: None,
            source: None,
            detail: None,
            confidence: Confidence::Low,
            conflicted: true,
            inferred: false,
            claims,
        };
    }
    if conflicted {
        diags.push(conflict_diag(path, &claims, adopted));
    }
    if let (Some(true), Some(issue)) = (allowed, issue) {
        diags.push(name_only_diag(path, &claims, adopted, issue));
    }
    LayerIdentity {
        role: ResultValue::Known(adopted.role),
        copper_index: adopted.copper_index,
        plating: adopted.plating,
        source: Some(first.source),
        detail: Some(first.detail.clone()),
        confidence: tier_confidence(decisive_tier),
        conflicted,
        inferred: false,
        claims,
    }
}

/// 一条声明给出的角色值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RoleValue {
    role: LayerRole,
    copper_index: Option<u32>,
    plating: Option<Plating>,
}

impl RoleValue {
    fn of(claim: &RoleClaim) -> RoleValue {
        RoleValue {
            role: claim.role,
            copper_index: claim.copper_index,
            plating: claim.plating,
        }
    }

    fn of_function(function: &FileFunction) -> RoleValue {
        RoleValue {
            role: function.role(),
            copper_index: function.copper_index(),
            plating: function.plating(),
        }
    }

    /// role 相同，copper_index 与 plating 相同或至少一方未给出。
    fn compatible(self, other: RoleValue) -> bool {
        self.role == other.role
            && agrees(self.copper_index, other.copper_index)
            && agrees(self.plating, other.plating)
    }

    /// 用相容声明补全未给出的字段（按 tier 顺序，先到者为准）。
    fn absorb(&mut self, other: RoleValue) {
        self.copper_index = self.copper_index.or(other.copper_index);
        self.plating = self.plating.or(other.plating);
    }
}

fn agrees<T: PartialEq>(a: Option<T>, b: Option<T>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// 来源的优先级层级。
fn tier(claim: &RoleClaim) -> u8 {
    match claim.source {
        Source::UserOverride => 0,
        Source::X2Attribute | Source::X2Comment | Source::XncAttribute => 1,
        Source::Gbrjob => 2,
        // 文件名规则与 Allegro 文件头；其他来源在层识别中只是启发式线索，与之同级
        Source::NamingRule
        | Source::StandardHeader
        | Source::GeneratorComment
        | Source::G04Metadata
        | Source::Sidecar
        | Source::GeometryEvidence => {
            if claim.weak {
                4
            } else {
                3
            }
        }
    }
}

fn tier_confidence(tier: u8) -> Confidence {
    match tier {
        0..=2 => Confidence::High,
        3 => Confidence::Medium,
        _ => Confidence::Low,
    }
}

fn declared_claim(
    source: Source,
    function: &FileFunction,
    detail: String,
    span: Option<Span>,
) -> RoleClaim {
    RoleClaim {
        source,
        role: function.role(),
        copper_index: function.copper_index(),
        plating: function.plating(),
        detail,
        span,
        weak: false,
    }
}

/// 本文件的 layer_role 覆盖（tier 0）。解析失败的值不产生 claim，改出 layer_file_function_invalid。
fn override_claims(
    path: &str,
    overrides: &[FileOverride],
    diags: &mut Vec<Diagnostic>,
) -> Vec<RoleClaim> {
    let mut claims = Vec::new();
    for item in overrides
        .iter()
        .filter(|o| o.arg == LAYER_ROLE && o.file == path)
    {
        match parse_layer_role_override(&item.value) {
            Ok(function) => claims.push(declared_claim(
                Source::UserOverride,
                &function,
                item.value.clone(),
                None,
            )),
            // 不带 span：本函数是无 span 的 layer_file_function_invalid 的唯一生产者，
            // 避免与属性位置上的同码诊断撞 id
            Err(err) => diags.push(Diagnostic::new(
                LayerCode::FileFunctionInvalid,
                format!("layer_role override for {path} ignored: {err}"),
            )),
        }
    }
    claims
}

/// 文件名规则：Drill 规则只用于 Excellon，其余规则与 [`gerber_drill`] 只用于 Gerber。
/// 文件头已说明是 DipTrace 的 G<n> 时不用其中的内层铜声明：扩展名与主干都由用户填写，内层序号只由整包判断
/// （[`number_inner_layers`]）。文件名表明其他用途时仍按优先级处理。
fn naming_claims(input: &IdentifyInput) -> Vec<RoleClaim> {
    let by_diptrace = input.claims.iter().any(|c| is_by_rule(c, DIPTRACE_INNER));
    let gerber_drill = gerber_drill(&input.path).filter(|_| input.format == FormatKind::Gerber);
    classify(&input.path)
        .into_iter()
        .filter(|found| !(by_diptrace && found.role == LayerRole::CopperInner))
        .filter(|found| match input.format {
            FormatKind::Excellon => found.role == LayerRole::Drill,
            FormatKind::Gerber => found.role != LayerRole::Drill,
            FormatKind::GbrJob => false,
        })
        .chain(gerber_drill)
        .map(naming_claim)
        .collect()
}

pub(crate) fn naming_claim(found: NamingMatch) -> RoleClaim {
    RoleClaim {
        source: Source::NamingRule,
        role: found.role,
        copper_index: found.copper_index,
        plating: found.plating,
        detail: format!("{}:{}", found.vendor.as_str(), found.rule),
        span: None,
        weak: found.strength == Strength::Weak,
    }
}

/// 板框回退：条件见 [`identify_layers_with_job`]。
fn promote_outline_fallback(
    inputs: &[IdentifyInput],
    identities: &mut [LayerIdentity],
    diags: &mut Vec<Diagnostic>,
) {
    // 只有一个层文件时不是整板（同 inspect/outline.rs 的 layer_outline_missing 豁免），不回退
    if inputs.len() < 2
        || identities
            .iter()
            .any(|i| i.role == ResultValue::Known(LayerRole::Profile))
    {
        return;
    }
    let mut hits = inputs
        .iter()
        .enumerate()
        .filter(|(_, input)| input.format == FormatKind::Gerber)
        .filter_map(|(i, input)| outline_fallback(&input.path).map(|found| (i, found)));
    let (Some((index, found)), None) = (hits.next(), hits.next()) else {
        return;
    };
    let identity = &mut identities[index];
    if identity.role != ResultValue::Known(LayerRole::Other)
        || !identity
            .claims
            .iter()
            .all(|c| c.source == Source::NamingRule)
    {
        return;
    }
    let claim = naming_claim(found);
    let message = format!(
        "no layer is identified as Profile and no gbrjob declares the board size: adopted {} ({}) as an inferred board outline",
        claim.role.as_str(),
        claim.detail
    );
    diags.push(adopt_outline(
        &inputs[index].path,
        identity,
        claim,
        None,
        message,
    ));
}

/// 把已由几何证明闭合并包住全部铜的唯一 GM<n>（n ≥ 2）层提升为推断的 Profile，返回对应的诊断。
/// 条件由 [`crate::outline_infer`] 判断。
pub(crate) fn infer_mechanical_outline(path: &str, identity: &mut LayerIdentity) -> Diagnostic {
    adopt_outline(
        path,
        identity,
        geometry_claim("closed_outline_encloses_copper"),
        None,
        "no layer is identified as Profile and no gbrjob declares the board size: adopted the only Altium mechanical layer (GM<n>) as an inferred board outline because it is closed and encloses all copper".to_owned(),
    )
}

/// 把已由几何证明闭合并包住全部可测铜层的 DesignSpark Board Outline 文件提升为推断的 Profile，返回
/// 对应的诊断。claim 为文件名声明；copper 为铜层总数，unchecked 为其中没有检查的层。条件由
/// [`crate::outline_infer`] 判断。
pub(crate) fn infer_board_outline(
    path: &str,
    identity: &mut LayerIdentity,
    claim: RoleClaim,
    copper: usize,
    unchecked: &[&str],
) -> Diagnostic {
    let mut message = format!(
        "no layer is identified as Profile and no gbrjob declares the board size: adopted the \
         DesignSpark Board Outline file as an inferred board outline because it is closed and \
         encloses the copper of every checked layer ({} of {copper} copper layers checked)",
        copper - unchecked.len()
    );
    if !unchecked.is_empty() {
        message.push_str(&format!(
            "; {} copper layers were not checked because their geometry is unknown, negative, \
             invalid or truncated: {}",
            unchecked.len(),
            listed(unchecked)
        ));
    }
    let support = geometry_claim("closed_outline_encloses_known_copper");
    adopt_outline(path, identity, claim, Some(support), message)
}

/// 几何证明给出的 Profile 声明。
fn geometry_claim(detail: &str) -> RoleClaim {
    RoleClaim {
        source: Source::GeometryEvidence,
        role: LayerRole::Profile,
        copper_index: None,
        plating: None,
        detail: detail.to_owned(),
        span: None,
        weak: true,
    }
}

/// 按推断声明 claim（weak，role 为 Profile）提升一层，返回以 message 说明的 layer_role_conflict。
///
/// claim 追加到末尾：它是 tier 4，排在 tier 3 的 altium:GM<n> 之后，claims 仍按优先级排列；support
/// 为同级的佐证，排在 claim 之后。诊断采用 claim；它不是声明类来源，chosen 为 null。resolve_with 在
/// 确认推断（Profile:NP）之外另给一条拒绝推断的 Other（只在此处追加，不改 synthesized_value，以免影响
/// 其他冲突诊断）。
fn adopt_outline(
    path: &str,
    identity: &mut LayerIdentity,
    claim: RoleClaim,
    support: Option<RoleClaim>,
    message: String,
) -> Diagnostic {
    let adopted = RoleValue::of(&claim);
    identity.role = ResultValue::Known(claim.role);
    identity.copper_index = None;
    identity.plating = None;
    identity.source = Some(claim.source);
    identity.detail = Some(claim.detail.clone());
    identity.confidence = Confidence::Low;
    identity.conflicted = true;
    identity.inferred = true;
    identity.claims.push(claim);
    identity.claims.extend(support);
    let mut diag = conflict_diag(path, &identity.claims, adopted)
        .with_resolve(ResolveArg::file_override(LAYER_ROLE, path, "Other"));
    diag.message = message;
    diag
}

/// 层级诊断的位置：文件开头。
fn file_span(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

fn role_output(path: &str) -> String {
    format!("layer:{path}/role")
}

/// 先排序再分配 id（每个生产者在本地这样做，全局重算得到相同的 id）。
fn finish(diags: &mut [Diagnostic]) {
    sort_diagnostics(diags);
    assign_ids(diags);
}

/// affected_outputs 登记了 output 的诊断 id。
fn blocking_ids(diags: &[Diagnostic], output: &str) -> Vec<DiagId> {
    diags
        .iter()
        .filter(|d| d.affected_outputs.iter().any(|o| o == output))
        .map(|d| d.id.clone())
        .collect()
}

/// contradicted：因文件头写明的内容与文件名矛盾而没有采用文件名。
fn unknown_diag(
    path: &str,
    format: FormatKind,
    issue: Option<&HeaderIssue>,
    contradicted: bool,
) -> Diagnostic {
    let examples: &[&str] = match format {
        FormatKind::Gerber => &GERBER_EXAMPLES,
        FormatKind::Excellon => &EXCELLON_EXAMPLES,
        FormatKind::GbrJob => &[],
    };
    let (message, span) = match issue {
        Some(issue) => {
            let mut reason = issue.reason.to_owned();
            if contradicted {
                reason.push_str(
                    "; the file name is not used because the content stated in the file header \
                     contradicts it or is mixed with other content",
                );
            }
            (
                format!("{reason}; declare the layer with layer_role"),
                issue.span.clone(),
            )
        }
        None => (
            "no X2 attribute, gbrjob entry or file name rule identifies the layer role".to_owned(),
            file_span(path),
        ),
    };
    let mixed_outline = issue.is_some_and(|issue| issue.mixed_outline);
    let examples = examples.iter().map(|&value| match value {
        "Profile:NP" if mixed_outline => "Other",
        _ => value,
    });
    examples.fold(
        Diagnostic::new(LayerCode::RoleUnknown, message).with_span(span),
        |diag, value| diag.with_resolve(ResolveArg::file_override(LAYER_ROLE, path, value)),
    )
}

fn ambiguous_diag(path: &str, claims: &[RoleClaim], decisive_tier: u8) -> Diagnostic {
    let disagreeing: Vec<&str> = claims
        .iter()
        .filter(|c| tier(c) == decisive_tier)
        .map(|c| c.detail.as_str())
        .collect();
    let candidates: Vec<Candidate> = group_exact(claims)
        .into_iter()
        .map(|(value, members)| candidate(value, &members, false))
        .collect();
    with_resolves(
        Diagnostic::new(
            LayerCode::RoleAmbiguous,
            format!(
                "sources of the same priority disagree on the layer role: {}",
                disagreeing.join(" vs ")
            ),
        )
        .with_span(file_span(path))
        .blocking([role_output(path), COPPER_COUNT_OUTPUT.to_owned()]),
        path,
        claims,
        candidates,
    )
}

/// 采用值为第 0 个候选（recommended），其余候选是与之不相容的声明（按值去重）。
fn conflict_diag(path: &str, claims: &[RoleClaim], adopted: RoleValue) -> Diagnostic {
    let (supporting, opposing): (Vec<&RoleClaim>, Vec<&RoleClaim>) = claims
        .iter()
        .partition(|c| adopted.compatible(RoleValue::of(c)));
    let mut candidates = vec![candidate(adopted, &supporting, true)];
    candidates.extend(
        group_exact(opposing)
            .into_iter()
            .map(|(value, members)| candidate(value, &members, false)),
    );
    let decisive = supporting[0];
    let diag = with_resolves(
        Diagnostic::new(
            LayerCode::RoleConflict,
            format!(
                "layer role sources disagree: adopted {} ({}) over lower-priority sources",
                adopted.role.as_str(),
                decisive.detail
            ),
        )
        .with_span(file_span(path)),
        path,
        claims,
        candidates,
    );
    // D-EXEC-1：chosen 只能来自声明类来源（X2 / XNC / user_override）；决定层是 gbrjob 或
    // 文件名规则时 chosen 为 null，采用值由 candidates[0].recommended 表示
    if decisive.source.is_format_declaration() {
        diag.with_chosen(0, decisive.source)
            .expect("candidate 0 is the adopted value")
    } else {
        diag
    }
}

/// Allegro 文件头不能确定角色、又不与文件名矛盾：采用文件名，说明原因（不阻断）。
fn name_only_diag(
    path: &str,
    claims: &[RoleClaim],
    adopted: RoleValue,
    issue: &HeaderIssue,
) -> Diagnostic {
    let supporting: Vec<&RoleClaim> = claims.iter().collect();
    with_resolves(
        Diagnostic::new(
            LayerCode::RoleConflict,
            format!(
                "the layer role {} ({}) is taken from the file name only: {}",
                adopted.role.as_str(),
                supporting[0].detail,
                issue.reason
            ),
        )
        .with_span(file_span(path))
        .with_span(issue.span.clone()),
        path,
        claims,
        vec![candidate(adopted, &supporting, true)],
    )
}

/// 写入候选，并为每个能写成 layer_role 值的候选追加一条 resolve_with（值去重）。
///
/// claims 中有混合板框底片时，它的范围不是板框尺寸：不建议声明为 Profile，另建议确认为 Other。
fn with_resolves(
    diag: Diagnostic,
    path: &str,
    claims: &[RoleClaim],
    mut candidates: Vec<Candidate>,
) -> Diagnostic {
    let mut values: Vec<String> = Vec::new();
    if claims.iter().any(is_mixed_outline) {
        let profile = LayerRole::Profile.as_str();
        for candidate in &mut candidates {
            if candidate.interpretation["role"] == profile {
                candidate.interpretation.remove(LAYER_ROLE);
            }
        }
        values.push("Other".to_owned());
    }
    for value in candidates
        .iter()
        .filter_map(|c| c.interpretation.get(LAYER_ROLE))
    {
        if !values.contains(value) {
            values.push(value.clone());
        }
    }
    values
        .iter()
        .fold(diag.with_candidates(candidates), |diag, value| {
            diag.with_resolve(ResolveArg::file_override(LAYER_ROLE, path, value))
        })
}

/// Allegro 文件头表明板框与其他内容画在同一张底片上。
fn is_mixed_outline(claim: &RoleClaim) -> bool {
    claim.source == Source::G04Metadata && claim.detail.ends_with(MIXED_OUTLINE_RULE)
}

/// 按值完全相同分组，组的顺序为首次出现的顺序。
fn group_exact<'a>(
    claims: impl IntoIterator<Item = &'a RoleClaim>,
) -> Vec<(RoleValue, Vec<&'a RoleClaim>)> {
    let mut groups: Vec<(RoleValue, Vec<&RoleClaim>)> = Vec::new();
    for claim in claims {
        let value = RoleValue::of(claim);
        match groups.iter_mut().find(|(v, _)| *v == value) {
            Some((_, members)) => members.push(claim),
            None => groups.push((value, vec![claim])),
        }
    }
    groups
}

fn candidate(value: RoleValue, members: &[&RoleClaim], recommended: bool) -> Candidate {
    let mut interpretation = BTreeMap::from([("role".to_owned(), value.role.as_str().to_owned())]);
    if let Some(n) = value.copper_index {
        interpretation.insert("copper_index".to_owned(), n.to_string());
    }
    if let Some(plating) = value.plating {
        interpretation.insert("plating".to_owned(), plating.as_str().to_owned());
    }
    if let Some(text) = layer_role_value(value, members) {
        interpretation.insert(LAYER_ROLE.to_owned(), text);
    }
    let best_tier = members.iter().map(|c| tier(c)).min().unwrap_or(4);
    Candidate {
        interpretation,
        evidence: members
            .iter()
            .map(|c| Evidence {
                stance: Stance::Supports,
                provenance: Provenance {
                    source: c.source,
                    span: c.span.clone(),
                    detail: Some(c.detail.clone()),
                },
            })
            .collect(),
        consequence: BTreeMap::new(),
        confidence: tier_confidence(best_tier),
        recommended,
    }
}

/// 候选对应的 layer_role 覆盖值：优先用声明原文（X2 / XNC / gbrjob 的 `.FileFunction`
/// 改为 ":" 分隔，覆盖值原样），否则由角色合成；写不出时为 None。
fn layer_role_value(value: RoleValue, members: &[&RoleClaim]) -> Option<String> {
    members
        .iter()
        .filter_map(|c| declared_value(c))
        .find(|text| {
            parse_layer_role_override(text)
                .is_ok_and(|function| RoleValue::of_function(&function) == value)
        })
        .or_else(|| synthesized_value(value))
}

fn declared_value(claim: &RoleClaim) -> Option<String> {
    match claim.source {
        Source::UserOverride => Some(claim.detail.clone()),
        Source::X2Attribute | Source::X2Comment | Source::XncAttribute | Source::Gbrjob => {
            Some(claim.detail.replace(',', ":"))
        }
        _ => None,
    }
}

/// 由角色写出 layer_role 值；缺少必要信息（底层 / 内层序号、钻孔跨层）时为 None。
fn synthesized_value(value: RoleValue) -> Option<String> {
    let text = match (value.role, value.copper_index) {
        (LayerRole::CopperTop, index) => format!("Copper:L{}:Top", index.unwrap_or(1)),
        (LayerRole::CopperInner, Some(n)) => format!("Copper:L{n}:Inr"),
        (LayerRole::CopperBottom, Some(n)) => format!("Copper:L{n}:Bot"),
        (LayerRole::SoldermaskTop, _) => "Soldermask:Top".to_owned(),
        (LayerRole::SoldermaskBottom, _) => "Soldermask:Bot".to_owned(),
        (LayerRole::LegendTop, _) => "Legend:Top".to_owned(),
        (LayerRole::LegendBottom, _) => "Legend:Bot".to_owned(),
        (LayerRole::PasteTop, _) => "Paste:Top".to_owned(),
        (LayerRole::PasteBottom, _) => "Paste:Bot".to_owned(),
        (LayerRole::Profile, _) => "Profile:NP".to_owned(),
        _ => return None,
    };
    Some(text)
}

/// 一块板上只能有一个的层位置：单侧层（含顶层 / 底层铜）按角色，内层铜按序号；
/// 钻孔、板框、其他、未知与缺序号的内层没有位置。
fn position_key(role: LayerRole, copper_index: Option<u32>) -> Option<(LayerRole, Option<u32>)> {
    match role {
        LayerRole::CopperInner => copper_index.map(|n| (role, Some(n))),
        LayerRole::Profile | LayerRole::Drill | LayerRole::Other | LayerRole::Unknown => None,
        _ => Some((role, None)),
    }
}

/// 功能重复（Z3）：role 已知的层按位置分组，组内文件数 ≥ 2 时每组一条诊断。
fn duplicate_diags(inputs: &[IdentifyInput], identities: &[LayerIdentity]) -> Vec<Diagnostic> {
    let mut groups: BTreeMap<(LayerRole, Option<u32>), Vec<usize>> = BTreeMap::new();
    for (i, identity) in identities.iter().enumerate() {
        let key = identity
            .role
            .known()
            .and_then(|&role| position_key(role, identity.copper_index));
        if let Some(key) = key {
            groups.entry(key).or_default().push(i);
        }
    }
    groups
        .into_iter()
        .filter(|(_, members)| members.len() >= 2)
        .map(|((role, index), mut members)| {
            members.sort_by(|&a, &b| inputs[a].path.cmp(&inputs[b].path));
            let label = match index {
                Some(n) => format!("{} L{n}", role.as_str()),
                None => role.as_str().to_owned(),
            };
            let candidates = members.iter().map(|&i| {
                let identity = &identities[i];
                Candidate {
                    interpretation: BTreeMap::from([("path".to_owned(), inputs[i].path.clone())]),
                    evidence: identity
                        .claims
                        .first()
                        .map(|c| Evidence {
                            stance: Stance::Supports,
                            provenance: Provenance {
                                source: c.source,
                                span: c.span.clone(),
                                detail: Some(c.detail.clone()),
                            },
                        })
                        .into_iter()
                        .collect(),
                    consequence: BTreeMap::new(),
                    confidence: identity.confidence,
                    recommended: false,
                }
            });
            Diagnostic::new(
                LayerCode::RoleDuplicate,
                format!(
                    "{} files have the same layer function {label}",
                    members.len()
                ),
            )
            .with_span(file_span(&inputs[members[0]].path))
            .with_candidates(candidates)
        })
        .collect()
}

fn stackup_diag(missing_index: &[&str], duplicated: &[&str]) -> Diagnostic {
    let mut reasons = Vec::new();
    if !missing_index.is_empty() {
        reasons.push(format!(
            "inner copper layer without index: {}",
            missing_index.join(", ")
        ));
    }
    if !duplicated.is_empty() {
        reasons.push(format!(
            "copper layers at the same position: {}",
            duplicated.join(", ")
        ));
    }
    let mut offending: Vec<&str> = missing_index.iter().chain(duplicated).copied().collect();
    offending.sort_unstable();
    offending.dedup();
    offending
        .iter()
        .fold(
            Diagnostic::new(
                LayerCode::StackupOrderUnknown,
                format!("copper stack order is unknown: {}", reasons.join("; ")),
            ),
            |diag, path| diag.with_span(file_span(path)),
        )
        .blocking([STACKUP_OUTPUT, COPPER_COUNT_OUTPUT])
}

/// 序号与位置不符（misnumbered），或缺少顶层铜、底层铜（missing_sides）。
fn incomplete_diag(
    paths: &[&str],
    copper_count: usize,
    misnumbered: &[(usize, u32, u32)],
    missing_sides: &[&str],
) -> Diagnostic {
    let mut reasons = Vec::new();
    if !misnumbered.is_empty() {
        let mut listed: Vec<String> = misnumbered
            .iter()
            .take(DIAG_OUTPUTS_LISTED_MAX)
            .map(|&(i, index, expected)| {
                format!("{} is numbered L{index}, expected L{expected}", paths[i])
            })
            .collect();
        if misnumbered.len() > listed.len() {
            listed.push(format!("and {} more", misnumbered.len() - listed.len()));
        }
        reasons.push(format!(
            "the layer numbers do not match the {copper_count} identified copper layers: {}",
            listed.join("; ")
        ));
    }
    if !missing_sides.is_empty() {
        reasons.push(format!(
            "no file is identified as {}",
            missing_sides.join(" or ")
        ));
    }
    let message = format!(
        "copper stack order is unknown: {}; add the missing layers or declare every copper layer \
         with layer_role",
        reasons.join("; ")
    );
    misnumbered
        .iter()
        .fold(
            Diagnostic::new(LayerCode::StackupOrderUnknown, message),
            |diag, &(i, ..)| diag.with_span(file_span(paths[i])),
        )
        .blocking([STACKUP_OUTPUT, COPPER_COUNT_OUTPUT])
}

/// 叠层闭合检查：输入中还有角色未知的 Gerber 层，没有成为层、可能是铜的文件 unseen，或声明的铜层与识别出的
/// 对不上的 gbrjob jobs 时，识别出的铜层可能不全：返回阻断叠层与铜层数的 layer_stackup_order_unknown。
///
/// 铜层都由 X2、gbrjob 或确定的文件名规则等给出时：底层声明的序号等于铜层数且各层齐全的不检查，文件名表明不是
/// 铜层的文件，与 not_copper（文件名不能排除，但结合内容或其他层看不是铜层）中的文件不算。有铜层取自 Allegro
/// 文件头或弱文件名规则时没有这些例外。文件名是铜层而文件头与之矛盾的底片，任何情况下都算。
///
/// 层中的 Allegro 底片先按文件头写明的内容判断（[`states_copper`]）：写明 ETCH 的任何情况下都算；写明没有铜的，
/// 只在有铜层取自 Allegro 文件头或弱文件名规则时算；不能判断时按上述文件名规则。
///
/// 内层须按整包编号的，只在这里返回 None 时才编号（[`number_inner_layers`]）。
pub(crate) fn open_stack_diag(
    layers: &[BoardLayer],
    unseen: &[&str],
    not_copper: &BTreeSet<&str>,
    jobs: &[&str],
) -> Option<Diagnostic> {
    let copper: Vec<&LayerIdentity> = layers
        .iter()
        .map(|l| &l.identity)
        .filter(|i| i.role.known().is_some_and(|r| r.is_copper()))
        .collect();
    let unconfirmed = copper.iter().any(|i| match i.source {
        Some(Source::G04Metadata) => true,
        Some(Source::NamingRule) => i.confidence == Confidence::Low,
        _ => false,
    });
    if copper.is_empty() {
        return None;
    }
    // 底层声明的序号就是铜层总数：与识别出的层数相同时没有遗漏（各层序号由 stack_order 核对）
    let complete = !unconfirmed
        && copper.iter().any(|i| {
            i.role == ResultValue::Known(LayerRole::CopperBottom)
                && i.copper_index
                    .is_some_and(|n| usize::try_from(n) == Ok(copper.len()))
        });
    // 齐全时 gbrjob 与它不一致只报 layer_job_layer_count_mismatch
    let jobs = if complete { &[] } else { jobs };
    // 没有遗漏，或已知不是铜层；文件名是铜层而文件头与之矛盾的底片总是可能的铜层
    let settled = |path: &str| {
        complete || !unconfirmed && (names_non_copper(path) || not_copper.contains(path))
    };
    // Allegro 底片按文件头写明的内容判断，不能判断时才看文件名；写明 ETCH 的总是可能的铜层
    let possible = |path: &str, header: &GerberHeader| match states_copper(header) {
        Some(true) => true,
        Some(false) => unconfirmed,
        None => !settled(path),
    };
    let unknown = layers.iter().filter(|l| {
        let LayerContent::Gerber(doc) = &l.content else {
            return false;
        };
        l.identity.role == ResultValue::Known(LayerRole::Unknown)
            && (possible(&l.path, &doc.header)
                || l.identity.claims.iter().any(|c| c.role.is_copper()))
    });
    let paths: BTreeSet<&str> = unknown
        .map(|l| l.path.as_str())
        .chain(unseen.iter().copied().filter(|path| !settled(path)))
        .collect();
    let paths: Vec<&str> = paths.into_iter().collect();
    let mut reasons = Vec::new();
    if !paths.is_empty() {
        reasons.push(format!(
            "these files may be further copper layers: {}; declare each layer with layer_role, \
             and export again or remove every file that is not recognized",
            listed(&paths)
        ));
    }
    if !jobs.is_empty() {
        reasons.push(format!(
            "these gbrjob files declare copper layers that do not match the identified ones: {}; \
             add the missing layers or remove the gbrjob files",
            listed(jobs)
        ));
    }
    if reasons.is_empty() {
        return None;
    }
    let message = format!(
        "copper stack order is unknown: some copper layers may not be identified: {}",
        reasons.join("; ")
    );
    Some(
        paths
            .iter()
            .chain(jobs)
            .fold(
                Diagnostic::new(LayerCode::StackupOrderUnknown, message),
                |diag, path| diag.with_span(file_span(path)),
            )
            .blocking([STACKUP_OUTPUT, COPPER_COUNT_OUTPUT]),
    )
}

/// 内层序号须按整包推出的文件名规则：声明的 detail，与由全部内层的 path 推出序号的函数。
type InnerRule = (&'static str, fn(&[&str]) -> Option<Vec<u32>>);

const DIPTRACE_INNER: &str = "diptrace:G<n>";

/// DipTrace 的声明没有序号，只看一个文件不能确定；Eagle 的声明带层号，须换算。
const INNER_RULES: [InnerRule; 2] = [
    (DIPTRACE_INNER, diptrace::inner_indices),
    ("eagle:ly<n>", eagle::inner_indices),
];

fn is_by_rule(claim: &RoleClaim, rule: &str) -> bool {
    claim.source == Source::NamingRule && claim.detail == rule
}

/// 有 [`INNER_RULES`] 的声明的层。
pub(crate) fn has_package_numbered_inner(layers: &[BoardLayer]) -> bool {
    let mut claims = layers.iter().flat_map(|l| &l.identity.claims);
    claims.any(|c| INNER_RULES.iter().any(|(rule, _)| is_by_rule(c, rule)))
}

/// 按最终角色给 [`INNER_RULES`] 的内层编号，序号同时写入各层中该规则的声明。调用方须先确认没有遗漏的铜层
/// （[`open_stack_diag`] 为 None）。以下任一条不成立时都不编号，不给部分序号，由 [`stack_order`]
/// 按已有的序号核对：
///
/// - 恰有一个顶层铜与一个底层铜，没有角色被阻断的 Gerber 层（它可能是铜）；
/// - 内层都有同一条规则的声明，且该规则能推出序号；
/// - 声明没有序号的（DipTrace），其他来源已给出的内层序号与推出的一致；声明带层号的（Eagle），角色都取自该
///   规则。
pub(crate) fn number_inner_layers(layers: &mut [BoardLayer]) {
    let has_role = |l: &BoardLayer, role| l.identity.role == ResultValue::Known(role);
    let count = |role| layers.iter().filter(|l| has_role(l, role)).count();
    let undecided = |l: &BoardLayer| {
        matches!(l.content, LayerContent::Gerber(_)) && l.identity.role.is_blocked()
    };
    if count(LayerRole::CopperTop) != 1
        || count(LayerRole::CopperBottom) != 1
        || layers.iter().any(undecided)
    {
        return;
    }
    let mut inner: Vec<&mut BoardLayer> = layers
        .iter_mut()
        .filter(|l| has_role(l, LayerRole::CopperInner))
        .collect();
    let paths: Vec<&str> = inner.iter().map(|l| l.path.as_str()).collect();
    let numbered = INNER_RULES.iter().find_map(|&(rule, inner_indices)| {
        let indices = inner_indices(&paths)?;
        let fits = |identity: &LayerIdentity, index| {
            let claim = identity.claims.iter().find(|c| is_by_rule(c, rule));
            claim.is_some_and(|claim| match claim.copper_index {
                None => agrees(identity.copper_index, Some(index)),
                Some(_) => identity.detail.as_deref() == Some(rule),
            })
        };
        let mut all = inner.iter().zip(&indices);
        all.all(|(l, &index)| fits(&l.identity, index))
            .then_some((rule, indices))
    });
    let Some((rule, indices)) = numbered else {
        return;
    };
    for (layer, index) in inner.iter_mut().zip(indices) {
        let identity = &mut layer.identity;
        identity.copper_index = Some(index);
        for claim in identity.claims.iter_mut().filter(|c| is_by_rule(c, rule)) {
            claim.copper_index = Some(index);
        }
    }
}

/// 前 [`DIAG_OUTPUTS_LISTED_MAX`] 个 path 以 ", " 连接，超出时追加 " and N more"。
pub(crate) fn listed(paths: &[&str]) -> String {
    let shown = &paths[..paths.len().min(DIAG_OUTPUTS_LISTED_MAX)];
    let mut text = shown.join(", ");
    if paths.len() > shown.len() {
        text.push_str(&format!(" and {} more", paths.len() - shown.len()));
    }
    text
}

/// 叠层位置排名；role 被阻断的层与 unknown 同列最后。
fn stack_rank(role: Option<LayerRole>) -> u8 {
    match role {
        Some(LayerRole::LegendTop) => 0,
        Some(LayerRole::PasteTop) => 1,
        Some(LayerRole::SoldermaskTop) => 2,
        Some(LayerRole::CopperTop) => 3,
        Some(LayerRole::CopperInner) => 4,
        Some(LayerRole::CopperBottom) => 5,
        Some(LayerRole::SoldermaskBottom) => 6,
        Some(LayerRole::PasteBottom) => 7,
        Some(LayerRole::LegendBottom) => 8,
        Some(LayerRole::Profile) => 9,
        Some(LayerRole::Drill) => 10,
        Some(LayerRole::Other) => 11,
        Some(LayerRole::Unknown) | None => 12,
    }
}
