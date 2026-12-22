//! 层配对（UD-02）：按层身份配对两侧的层，处理 --pair 显式配对，给出层字段与 gbrjob 板级声明的变化。
//! 所有者：TASK-007
//!
//! 配对键（[`pair_key`]）只取识别结果：铜层 (role, copper_index)；钻孔 (Drill, 镀铜, span)；
//! 其他 (Other, 函数规范文本)，元件层为 `Component,L<n>,Top|Bot`；其余按 role。span 与函数只经
//! `LayerIdentity::file_function()` 取得（格式声明与 user_override 来源），不在这里重新解析声明原文。
//! 文件 path 不参与配对（同名不等于同层），也不按最近距离或最优分配消解一对多。
//!
//! [`pair_layers`] 的规则（顺序固定）：
//!
//! 1. `--pair`：path 必须是该侧某层的 path，同一 path 不能出现在两条 --pair 中；成对依据 UserPair、
//!    confidence High；
//! 2. 其余层按配对键分组：两侧各恰 1 个 → Identity；两侧都有但不是一对一 → 整组 Blocked，发一条
//!    diff_layer_pairing_ambiguous（候选为组内每个 (old, new) 组合，resolve_with 为对应的 --pair，
//!    不填 chosen：文件名不能决定配对）；
//! 3. 仍未配对、role 已知的层按 role 分组，两侧各恰 1 个 → Role、confidence Low；
//! 4. 成对的 confidence 取两侧识别 confidence 中较差者，任一侧 conflicted 再降一级；
//! 5. role 被阻断的层：对侧仍有未配对层时与它们合成一组按 2 发歧义诊断，否则 Removed / Added；
//! 6. 其余 Removed / Added。
//!
//! 输出顺序：Paired 与 Added 按新侧叠层位置，然后 Removed 按旧侧叠层位置，最后 Blocked（先旧侧
//! 后新侧，各按叠层位置）；叠层顺序被阻断的一侧按 board.layers 下标。Blocked 层对的 blocked_by
//! 留空，诊断不分配 id：由输出接线（TASK-012）统一分配 id 后填写。

use std::collections::{BTreeMap, BTreeSet};

use copperlens_model::board::{BoardLayer, BoardModel, JobFacts, LayerContent};
use copperlens_model::diag::{
    Candidate, Confidence, DiagId, Diagnostic, DiffCode, ResolveArg, DIAG_OUTPUTS_LISTED_MAX,
};
use copperlens_model::drill::Plating;
use copperlens_model::graphics::FilePolarity;
use copperlens_model::layer::{FileFunction, LayerRole, LayerSide};
use copperlens_model::nm::Nm;
use copperlens_model::result::ResultValue;
use copperlens_model::source::Span;
use copperlens_spec::envelope::CommandError;
use serde::Serialize;
use serde_json::Value;

use super::side::SideBoard;

/// --pair 的参数名（resolve_with）。
const PAIR_ARG: &str = "pair";

/// 配对键；JSON 中为 `{"role", "copper_index", "plating", "span": [from, to], "function"}`。
///
/// 不适用的分量为 None；role 被阻断的层没有配对键（[`pair_key`] 为 None），其层对的 key 各分量都是
/// None。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct PairKey {
    pub role: Option<LayerRole>,
    pub copper_index: Option<u32>,
    pub plating: Option<Plating>,
    pub span: Option<(u32, u32)>,
    pub function: Option<String>,
}

/// 层的配对键（见模块文档）；role 被阻断时为 None。
pub fn pair_key(layer: &BoardLayer) -> Option<PairKey> {
    let identity = &layer.identity;
    let role = *identity.role.known()?;
    let mut key = PairKey {
        role: Some(role),
        ..PairKey::default()
    };
    if role.is_copper() {
        key.copper_index = identity.copper_index;
    } else if role == LayerRole::Drill {
        key.plating = identity.plating;
        key.span = match identity.file_function() {
            Some(FileFunction::Plated { from, to } | FileFunction::NonPlated { from, to }) => {
                Some((from, to))
            }
            _ => None,
        };
    } else if role == LayerRole::Other {
        key.function = identity.file_function().and_then(function_text);
    }
    Some(key)
}

/// role 为 Other 的层的函数规范文本：元件层 `Component,L<n>,Top|Bot`，其余规范函数为函数名。
fn function_text(function: FileFunction) -> Option<String> {
    match function {
        FileFunction::Component { index, side } => {
            let side = match side {
                LayerSide::Top => "Top",
                LayerSide::Bottom => "Bot",
            };
            Some(format!("Component,L{index},{side}"))
        }
        FileFunction::Other { name } => Some(name),
        _ => None,
    }
}

/// 层对的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairStatus {
    Paired,
    Added,
    Removed,
    Blocked,
}

/// 成对的依据。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairBasis {
    Identity,
    Role,
    UserPair,
}

/// 一项变化：`{"field", "old", "new"}`，缺失的值为 null。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub field: String,
    pub old: Value,
    pub new: Value,
}

/// 一个层对。old / new 为各侧 board.layers 的下标。
///
/// key：Identity 与 Blocked（按键分组）为该组的配对键；Role 为只含 role 的键；UserPair 为新侧层的
/// 配对键；Added / Removed 与 role 被阻断的层为该层自己的配对键（没有时各分量为 None）。
/// basis / confidence 只有 Paired 才有；changes 只有 Paired 才可能非空。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerPair {
    pub status: PairStatus,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub key: PairKey,
    pub basis: Option<PairBasis>,
    pub confidence: Option<Confidence>,
    pub changes: Vec<Change>,
    pub blocked_by: Vec<DiagId>,
}

/// 配对结果：层对（按输出顺序）、板级声明变化与 diff_layer_pairing_ambiguous 诊断（path 已带侧前缀，
/// id 未分配）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub pairs: Vec<LayerPair>,
    pub board_changes: Vec<Change>,
    pub diagnostics: Vec<Diagnostic>,
}

/// 两侧各一组层下标（[旧侧, 新侧]）。
type Members = [Vec<usize>; 2];

/// 配对两侧的层（见模块文档）。--pair 引用的 path 不是该侧的层，或同一 path 被多条 --pair 使用时
/// 返回 invalid_args。
pub fn pair_layers(
    old: &SideBoard,
    new: &SideBoard,
    user_pairs: &[(String, String)],
) -> Result<Pairing, CommandError> {
    let boards = [old, new];
    let mut open: [BTreeSet<usize>; 2] =
        boards.map(|b| (0..b.board.layers.len()).collect::<BTreeSet<usize>>());
    let mut pairs = Vec::new();
    let mut groups: Vec<Members> = Vec::new();

    // ① 显式配对
    for (o, n) in user_pair_indices(old, new, user_pairs)? {
        open[0].remove(&o);
        open[1].remove(&n);
        let key = pair_key(&new.board.layers[n]).unwrap_or_default();
        pairs.push(paired(
            old,
            o,
            new,
            n,
            key,
            PairBasis::UserPair,
            Confidence::High,
        ));
    }

    // ② 按配对键
    let mut by_key: BTreeMap<PairKey, Members> = BTreeMap::new();
    for (s, board) in boards.iter().enumerate() {
        for &i in &open[s] {
            if let Some(key) = pair_key(&board.board.layers[i]) {
                by_key.entry(key).or_default()[s].push(i);
            }
        }
    }
    for (key, members) in by_key {
        match (members[0].as_slice(), members[1].as_slice()) {
            ([o], [n]) => {
                let confidence = pair_confidence(old, *o, new, *n);
                pairs.push(paired(
                    old,
                    *o,
                    new,
                    *n,
                    key,
                    PairBasis::Identity,
                    confidence,
                ));
            }
            ([_, ..], [_, ..]) => {}
            _ => continue,
        }
        for (s, side_open) in open.iter_mut().enumerate() {
            for i in &members[s] {
                side_open.remove(i);
            }
        }
        if members[0].len() > 1 || members[1].len() > 1 {
            groups.push(members);
        }
    }

    // ③ role 兜底
    let mut by_role: BTreeMap<LayerRole, Members> = BTreeMap::new();
    for (s, board) in boards.iter().enumerate() {
        for &i in &open[s] {
            if let Some(&role) = board.board.layers[i].identity.role.known() {
                by_role.entry(role).or_default()[s].push(i);
            }
        }
    }
    for (role, [os, ns]) in by_role {
        if let ([o], [n]) = (os.as_slice(), ns.as_slice()) {
            open[0].remove(o);
            open[1].remove(n);
            let key = PairKey {
                role: Some(role),
                ..PairKey::default()
            };
            pairs.push(paired(
                old,
                *o,
                new,
                *n,
                key,
                PairBasis::Role,
                Confidence::Low,
            ));
        }
    }

    // ⑤ role 被阻断的层与对侧未配对层合成一组
    let role_blocked: [Vec<usize>; 2] = [0, 1].map(|s| {
        open[s]
            .iter()
            .copied()
            .filter(|&i| boards[s].board.layers[i].identity.role.is_blocked())
            .collect()
    });
    let mut group: [BTreeSet<usize>; 2] = Default::default();
    for (s, t) in [(0, 1), (1, 0)] {
        if !role_blocked[s].is_empty() && !open[t].is_empty() {
            group[s].extend(&role_blocked[s]);
            group[t].extend(&open[t]);
        }
    }
    if !group[0].is_empty() {
        for (s, side_open) in open.iter_mut().enumerate() {
            for i in &group[s] {
                side_open.remove(i);
            }
        }
        groups.push(group.map(|g| g.into_iter().collect()));
    }

    // ⑥ 其余
    for &o in &open[0] {
        pairs.push(unpaired(
            PairStatus::Removed,
            Some(o),
            None,
            &old.board.layers[o],
        ));
    }
    for &n in &open[1] {
        pairs.push(unpaired(
            PairStatus::Added,
            None,
            Some(n),
            &new.board.layers[n],
        ));
    }

    let mut diagnostics = Vec::new();
    for mut members in groups {
        for (s, side_members) in members.iter_mut().enumerate() {
            let layers = &boards[s].board.layers;
            side_members.sort_by(|a, b| layers[*a].path.cmp(&layers[*b].path));
        }
        diagnostics.push(ambiguous_diag(old, new, &members));
        for &o in &members[0] {
            pairs.push(unpaired(
                PairStatus::Blocked,
                Some(o),
                None,
                &old.board.layers[o],
            ));
        }
        for &n in &members[1] {
            pairs.push(unpaired(
                PairStatus::Blocked,
                None,
                Some(n),
                &new.board.layers[n],
            ));
        }
    }

    pairs.sort_by_cached_key(|p| output_rank(old, new, p));
    Ok(Pairing {
        pairs,
        board_changes: board_changes(old.board.job.as_ref(), new.board.job.as_ref()),
        diagnostics,
    })
}

/// 校验 --pair 并换成 (旧下标, 新下标)，保持给出顺序。
fn user_pair_indices(
    old: &SideBoard,
    new: &SideBoard,
    user_pairs: &[(String, String)],
) -> Result<Vec<(usize, usize)>, CommandError> {
    let mut used: [BTreeSet<usize>; 2] = Default::default();
    user_pairs
        .iter()
        .map(|(o, n)| {
            let o = pair_target(old, o, &mut used[0])?;
            let n = pair_target(new, n, &mut used[1])?;
            Ok((o, n))
        })
        .collect()
}

/// --pair 中一侧 path 对应的层下标；不是该侧的层或已被前面的 --pair 使用时为 invalid_args。
fn pair_target(
    board: &SideBoard,
    path: &str,
    used: &mut BTreeSet<usize>,
) -> Result<usize, CommandError> {
    let label = board.side.label(path);
    let side = board.side.name();
    let index = board
        .board
        .layers
        .iter()
        .position(|layer| layer.path == path)
        .ok_or_else(|| {
            CommandError::invalid_args(format!(
                "pair path '{label}' is not a layer of the {side} revision"
            ))
        })?;
    if !used.insert(index) {
        return Err(CommandError::invalid_args(format!(
            "pair path '{label}' is used by more than one --pair"
        )));
    }
    Ok(index)
}

fn paired(
    old: &SideBoard,
    o: usize,
    new: &SideBoard,
    n: usize,
    key: PairKey,
    basis: PairBasis,
    confidence: Confidence,
) -> LayerPair {
    LayerPair {
        status: PairStatus::Paired,
        old: Some(o),
        new: Some(n),
        key,
        basis: Some(basis),
        confidence: Some(confidence),
        changes: changes(layer_fields(&old.board, o), layer_fields(&new.board, n)),
        blocked_by: Vec::new(),
    }
}

fn unpaired(
    status: PairStatus,
    old: Option<usize>,
    new: Option<usize>,
    layer: &BoardLayer,
) -> LayerPair {
    LayerPair {
        status,
        old,
        new,
        key: pair_key(layer).unwrap_or_default(),
        basis: None,
        confidence: None,
        changes: Vec::new(),
        blocked_by: Vec::new(),
    }
}

/// 两侧识别 confidence 中较差者，任一侧 conflicted 再降一级。
fn pair_confidence(old: &SideBoard, o: usize, new: &SideBoard, n: usize) -> Confidence {
    let a = &old.board.layers[o].identity;
    let b = &new.board.layers[n].identity;
    let worse = a.confidence.max(b.confidence);
    if a.conflicted || b.conflicted {
        match worse {
            Confidence::High => Confidence::Medium,
            Confidence::Medium | Confidence::Low => Confidence::Low,
        }
    } else {
        worse
    }
}

/// 一组层的 diff_layer_pairing_ambiguous；members 各侧已按 path 字节序排列，两侧都非空。
fn ambiguous_diag(old: &SideBoard, new: &SideBoard, members: &Members) -> Diagnostic {
    let sides = [old, new];
    let labels: [Vec<String>; 2] = [0, 1].map(|s| {
        let board = sides[s];
        members[s]
            .iter()
            .map(|&i| board.side.label(&board.board.layers[i].path))
            .collect()
    });

    let described: Vec<String> = (0..2)
        .flat_map(|s| {
            members[s]
                .iter()
                .zip(&labels[s])
                .map(move |(&i, l)| (s, i, l))
        })
        .map(|(s, i, label)| {
            let text = key_text(pair_key(&sides[s].board.layers[i]).as_ref());
            format!("{label} ({text})")
        })
        .collect();
    let mut listed = described
        .iter()
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if described.len() > DIAG_OUTPUTS_LISTED_MAX {
        listed.push_str(&format!(
            " and {} more",
            described.len() - DIAG_OUTPUTS_LISTED_MAX
        ));
    }

    // 候选：组内每个 (old, new) 组合（各侧在 members 中的位置），按 (旧 path, 新 path) 字节序
    let combos: Vec<(usize, usize)> = (0..members[0].len())
        .flat_map(|a| (0..members[1].len()).map(move |b| (a, b)))
        .take(DIAG_OUTPUTS_LISTED_MAX)
        .collect();
    let candidates: Vec<Candidate> = combos
        .iter()
        .map(|&(a, b)| Candidate {
            interpretation: BTreeMap::from([
                ("old".to_owned(), labels[0][a].clone()),
                ("new".to_owned(), labels[1][b].clone()),
            ]),
            evidence: Vec::new(),
            consequence: BTreeMap::new(),
            confidence: pair_confidence(old, members[0][a], new, members[1][b]),
            recommended: false,
        })
        .collect();

    let outputs = (0..2).flat_map(|s| {
        let side = sides[s].side.name();
        members[s].iter().map(move |&i| {
            let path = &sides[s].board.layers[i].path;
            format!("layer:{side}:{path}/pair")
        })
    });
    let diag = Diagnostic::new(
        DiffCode::LayerPairingAmbiguous,
        format!(
            "layers cannot be paired one-to-one by identity: {listed}; pair them explicitly with --pair"
        ),
    )
    .with_span(file_start(&labels[1][0]))
    .blocking(outputs);
    combos
        .iter()
        .fold(diag.with_candidates(candidates), |diag, &(a, b)| {
            diag.with_resolve(ResolveArg::file_override(
                PAIR_ARG,
                &labels[0][a],
                &labels[1][b],
            ))
        })
}

/// 配对键的可读文本，例如 `copper_inner L2`、`drill plated 1-2`、`other Component,L1,Top`；
/// 没有配对键时为 `role blocked`。
fn key_text(key: Option<&PairKey>) -> String {
    let Some(key) = key else {
        return "role blocked".to_owned();
    };
    let mut parts: Vec<String> = Vec::new();
    parts.extend(key.role.map(|r| r.as_str().to_owned()));
    parts.extend(key.copper_index.map(|n| format!("L{n}")));
    parts.extend(key.plating.map(|p| p.as_str().to_owned()));
    parts.extend(key.span.map(|(from, to)| format!("{from}-{to}")));
    parts.extend(key.function.clone());
    parts.join(" ")
}

/// 文件开头的 span（path 已带侧前缀）。
fn file_start(path: &str) -> Span {
    Span {
        path: path.to_owned(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    }
}

/// 层在本侧叠层顺序中的下标；叠层顺序被阻断时为 None。
fn stack_position(board: &BoardModel, index: usize) -> Option<usize> {
    match &board.stack_order {
        ResultValue::Known(order) => order.iter().position(|&i| i == index),
        ResultValue::Blocked(_) => None,
    }
}

/// 输出排序用的叠层位次：叠层顺序已知时为叠层下标（不在其中的层排在其后、按 layers 下标），
/// 被阻断时为 layers 下标。
fn stack_rank(board: &BoardModel, index: usize) -> usize {
    match &board.stack_order {
        ResultValue::Known(order) => stack_position(board, index).unwrap_or(order.len() + index),
        ResultValue::Blocked(_) => index,
    }
}

/// 输出顺序：(类别, 叠层位次)。类别：Paired / Added 0（按新侧）、Removed 1（按旧侧）、旧侧 Blocked 2、
/// 新侧 Blocked 3。
fn output_rank(old: &SideBoard, new: &SideBoard, p: &LayerPair) -> (u8, usize) {
    let (class, board, index) = match p.status {
        PairStatus::Paired | PairStatus::Added => (0, &new.board, p.new),
        PairStatus::Removed => (1, &old.board, p.old),
        PairStatus::Blocked if p.old.is_some() => (2, &old.board, p.old),
        PairStatus::Blocked => (3, &new.board, p.new),
    };
    (class, index.map_or(0, |i| stack_rank(board, i)))
}

/// 层字段（固定顺序）：role、copper_index、stack_position、file_polarity、plating。
fn layer_fields(board: &BoardModel, index: usize) -> [(&'static str, Value); 5] {
    let layer = &board.layers[index];
    let identity = &layer.identity;
    let polarity = match &layer.content {
        LayerContent::Gerber(doc) => doc.file_polarity.map(|p| match p {
            FilePolarity::Positive => "positive",
            FilePolarity::Negative => "negative",
        }),
        LayerContent::Drill(_) | LayerContent::Unparsed => None,
    };
    [
        ("role", identity.role.known().map(|r| r.as_str()).into()),
        ("copper_index", identity.copper_index.into()),
        ("stack_position", stack_position(board, index).into()),
        ("file_polarity", polarity.into()),
        ("plating", identity.plating.map(Plating::as_str).into()),
    ]
}

/// gbrjob 板级声明（固定顺序）；没有 job 时各项为 null。不比较 generation_software。
fn job_fields(job: Option<&JobFacts>) -> [(&'static str, Value); 7] {
    let nm = |get: fn(&JobFacts) -> Option<Nm>| -> Value { job.and_then(get).map(|v| v.0).into() };
    [
        ("job/layer_number", job.and_then(|j| j.layer_number).into()),
        ("job/board_thickness", nm(|j| j.board_thickness)),
        ("job/size_x", nm(|j| j.size_x)),
        ("job/size_y", nm(|j| j.size_y)),
        ("job/finish", job.and_then(|j| j.finish.clone()).into()),
        (
            "job/copper_thicknesses",
            job.map_or(Value::Null, |j| {
                j.copper_thicknesses.iter().map(|t| t.0).collect()
            }),
        ),
        (
            "job/soldermask_colors",
            job.map_or(Value::Null, |j| j.soldermask_colors.clone().into()),
        ),
    ]
}

fn board_changes(old: Option<&JobFacts>, new: Option<&JobFacts>) -> Vec<Change> {
    changes(job_fields(old), job_fields(new))
}

/// 按字段顺序只列出值不同的项。
fn changes<const N: usize>(
    old: [(&'static str, Value); N],
    new: [(&'static str, Value); N],
) -> Vec<Change> {
    old.into_iter()
        .zip(new)
        .filter(|((_, a), (_, b))| a != b)
        .map(|((field, old), (_, new))| Change {
            field: field.to_owned(),
            old,
            new,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use copperlens_model::layer::LayerIdentity;
    use copperlens_model::source::{Source, SourceFileId};

    use super::*;

    fn layer(
        role: Option<LayerRole>,
        copper_index: Option<u32>,
        plating: Option<Plating>,
        source: Source,
        detail: &str,
    ) -> BoardLayer {
        BoardLayer {
            file: SourceFileId(0),
            path: "a.gbr".to_owned(),
            identity: LayerIdentity {
                role: role.map_or(ResultValue::Blocked(Vec::new()), ResultValue::Known),
                copper_index,
                plating,
                source: Some(source),
                detail: Some(detail.to_owned()),
                confidence: Confidence::High,
                conflicted: false,
                inferred: false,
                claims: Vec::new(),
            },
            content: LayerContent::Unparsed,
        }
    }

    #[test]
    fn copper_key_is_role_and_index() {
        let l = layer(
            Some(LayerRole::CopperInner),
            Some(2),
            None,
            Source::X2Attribute,
            "Copper,L2,Inr",
        );
        assert_eq!(
            pair_key(&l),
            Some(PairKey {
                role: Some(LayerRole::CopperInner),
                copper_index: Some(2),
                ..PairKey::default()
            })
        );
    }

    #[test]
    fn drill_key_takes_span_from_declarations_only() {
        let declared = layer(
            Some(LayerRole::Drill),
            None,
            Some(Plating::Plated),
            Source::X2Comment,
            "Plated,1,4,PTH",
        );
        let expected = PairKey {
            role: Some(LayerRole::Drill),
            plating: Some(Plating::Plated),
            span: Some((1, 4)),
            ..PairKey::default()
        };
        assert_eq!(pair_key(&declared), Some(expected.clone()));

        let overridden = layer(
            Some(LayerRole::Drill),
            None,
            Some(Plating::NonPlated),
            Source::UserOverride,
            "NonPlated:2:3:NPTH",
        );
        assert_eq!(pair_key(&overridden).and_then(|k| k.span), Some((2, 3)));

        // 文件名规则识别的钻孔层没有 span
        let named = layer(
            Some(LayerRole::Drill),
            None,
            Some(Plating::Plated),
            Source::NamingRule,
            "kicad:PTH",
        );
        assert_eq!(
            pair_key(&named),
            Some(PairKey {
                span: None,
                ..expected
            })
        );
    }

    #[test]
    fn other_key_carries_function_text() {
        let component = layer(
            Some(LayerRole::Other),
            None,
            None,
            Source::X2Attribute,
            "Component,L2,Bot",
        );
        assert_eq!(
            pair_key(&component).and_then(|k| k.function).as_deref(),
            Some("Component,L2,Bot")
        );
        let drawing = layer(
            Some(LayerRole::Other),
            None,
            None,
            Source::X2Attribute,
            "AssemblyDrawing,Top",
        );
        assert_eq!(
            pair_key(&drawing).and_then(|k| k.function).as_deref(),
            Some("AssemblyDrawing")
        );
        let named = layer(
            Some(LayerRole::Other),
            None,
            None,
            Source::NamingRule,
            "kicad:User",
        );
        assert_eq!(pair_key(&named).and_then(|k| k.function), None);
    }

    #[test]
    fn blocked_role_has_no_key() {
        let l = layer(None, None, None, Source::NamingRule, "kicad:F_Cu");
        assert_eq!(pair_key(&l), None);
    }

    #[test]
    fn plain_roles_key_by_role_only() {
        let l = layer(
            Some(LayerRole::SoldermaskTop),
            None,
            None,
            Source::X2Attribute,
            "Soldermask,Top",
        );
        assert_eq!(
            pair_key(&l),
            Some(PairKey {
                role: Some(LayerRole::SoldermaskTop),
                ..PairKey::default()
            })
        );
    }
}
