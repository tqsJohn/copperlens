//! 文件头声明：对每个 Gerber 文件调用 `copperlens_naming::classify_header`，再做需要整包的三步判断，
//! 得到层识别的 [`RoleClaim`]，或生成器已确认但角色不能确定的 [`HeaderIssue`]。
//!
//! - Allegro 内层序号：没有不能确定的文件，恰有一个顶层铜与一个底层铜，且
//!   `copperlens_naming::allegro::inner_indices` 只有一种顺序时，全部内层得到序号；否则全部没有序号，
//!   叠层因此阻断。不给部分层序号；
//! - DipTrace 内层序号：按文件名恰有一个顶层铜与一个底层铜，内层全部是 DipTrace 的 G<n>，且
//!   `copperlens_naming::diptrace::inner_indices` 能确定时才编号；否则全部没有序号，叠层因此阻断；
//! - PADS 同侧唯一：文件名为同一侧铜层的文件有两个及以上时都不采用。
//!
//! 文件头原文不进入结果：detail 与原因都是 naming 给出的固定文本。

use copperlens_model::graphics::GerberHeader;
use copperlens_model::layer::{LayerRole, RoleClaim};
use copperlens_model::source::Source;
use copperlens_naming::allegro::{
    inner_indices, inner_layer_name, mixed_outline, NUMBERED_INNER_RULE,
};
use copperlens_naming::{classify, classify_header, diptrace, HeaderMatch, Vendor};

use crate::identify::{naming_claim, HeaderIssue};

const SHARED_SIDE: &str =
    "the header is from PADS, which does not state the layer, and several file names name the copper layer of this side";

/// 每个文件（path，Gerber 文件的文件头）的结论，与 files 一一对应；没有命中生成器时为 None。
pub(crate) fn from_headers(
    files: &[(&str, Option<&GerberHeader>)],
) -> Vec<Option<Result<RoleClaim, HeaderIssue>>> {
    let mut matches: Vec<Option<HeaderMatch>> = files
        .iter()
        .map(|&(path, header)| classify_header(path, header?))
        .collect();
    number_inner_layers(files, &mut matches);
    number_diptrace_layers(files, &mut matches);
    reject_shared_sides(&mut matches);
    files
        .iter()
        .zip(matches)
        .map(|(&(path, header), found)| found.map(|found| conclusion(path, header, found)))
        .collect()
}

fn conclusion(
    path: &str,
    header: Option<&GerberHeader>,
    found: HeaderMatch,
) -> Result<RoleClaim, HeaderIssue> {
    match found {
        HeaderMatch::Found { found, pos } => Ok(RoleClaim {
            source: match found.vendor {
                Vendor::Allegro => Source::G04Metadata,
                // PADS 与 DipTrace 的文件头只确认生成器，角色取自文件名
                _ => Source::NamingRule,
            },
            span: Some(pos.to_span(path)),
            ..naming_claim(found)
        }),
        HeaderMatch::Undecided { reason, pos } => Err(HeaderIssue {
            reason,
            span: pos.to_span(path),
            mixed_outline: header.is_some_and(mixed_outline),
        }),
    }
}

/// vendor 的文件中角色为 role 的下标。
fn with_role(matches: &[Option<HeaderMatch>], vendor: Vendor, role: LayerRole) -> Vec<usize> {
    let is_match = |m: &Option<HeaderMatch>| {
        matches!(m, Some(HeaderMatch::Found { found, .. })
            if found.vendor == vendor && found.role == role)
    };
    let indexed = matches.iter().enumerate();
    indexed
        .filter(|(_, m)| is_match(m))
        .map(|(i, _)| i)
        .collect()
}

fn number_inner_layers(
    files: &[(&str, Option<&GerberHeader>)],
    matches: &mut [Option<HeaderMatch>],
) {
    let count = |role| with_role(matches, Vendor::Allegro, role).len();
    if count(LayerRole::CopperTop) != 1
        || count(LayerRole::CopperBottom) != 1
        || matches
            .iter()
            .any(|m| matches!(m, Some(HeaderMatch::Undecided { .. })))
    {
        return;
    }
    let inner = with_role(matches, Vendor::Allegro, LayerRole::CopperInner);
    let names: Vec<&str> = inner
        .iter()
        .filter_map(|&i| inner_layer_name(files[i].1?))
        .collect();
    let Some(indices) = inner_indices(&names) else {
        return;
    };
    for (&i, index) in inner.iter().zip(indices) {
        if let Some(HeaderMatch::Found { found, .. }) = &mut matches[i] {
            found.copper_index = Some(index);
            found.rule = NUMBERED_INNER_RULE;
        }
    }
}

/// 按文件名，全部输入中恰有一个顶层铜与一个底层铜，且内层都是 DipTrace 的 G<n> 时才编号。
fn number_diptrace_layers(
    files: &[(&str, Option<&GerberHeader>)],
    matches: &mut [Option<HeaderMatch>],
) {
    let named = |role| -> Vec<usize> {
        let is_role = |path| classify(path).iter().any(|m| m.role == role);
        (0..files.len()).filter(|&i| is_role(files[i].0)).collect()
    };
    let inner = named(LayerRole::CopperInner);
    if named(LayerRole::CopperTop).len() != 1
        || named(LayerRole::CopperBottom).len() != 1
        || inner != with_role(matches, Vendor::DipTrace, LayerRole::CopperInner)
    {
        return;
    }
    let paths: Vec<&str> = inner.iter().map(|&i| files[i].0).collect();
    let Some(indices) = diptrace::inner_indices(&paths) else {
        return;
    };
    for (&i, index) in inner.iter().zip(indices) {
        if let Some(HeaderMatch::Found { found, .. }) = &mut matches[i] {
            found.copper_index = Some(index);
        }
    }
}

fn reject_shared_sides(matches: &mut [Option<HeaderMatch>]) {
    for role in [LayerRole::CopperTop, LayerRole::CopperBottom] {
        let same_side = with_role(matches, Vendor::Pads, role);
        if same_side.len() < 2 {
            continue;
        }
        for i in same_side {
            if let Some(HeaderMatch::Found { pos, .. }) = matches[i] {
                matches[i] = Some(HeaderMatch::Undecided {
                    reason: SHARED_SIDE,
                    pos,
                });
            }
        }
    }
}
