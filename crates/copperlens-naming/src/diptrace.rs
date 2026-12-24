//! DipTrace 规则：文件头只写明生成器，文件名由用户填写。扩展名 G<n> 是内层铜，但 n 可能是叠层序号，也可能是
//! 第几个内层，只看一个文件不能确定：这里不给序号，由层识别按整包判断（[`inner_indices`]）。

use copperlens_model::graphics::GerberHeader;
use copperlens_model::layer::LayerRole;

use crate::{altium, basename, HeaderMatch, NamingMatch, Strength, Vendor};

/// 没有 DipTrace 的生成器注释，或扩展名不是 G<n> 时为 None。name 为文件的 basename。
pub(crate) fn classify(name: &str, header: &GerberHeader) -> Option<HeaderMatch> {
    let generator = header
        .comments
        .iter()
        .find(|c| c.text.starts_with("DipTrace "))?;
    altium::inner_layer(name)?;
    Some(HeaderMatch::Found {
        found: NamingMatch {
            vendor: Vendor::DipTrace,
            rule: "G<n>",
            role: LayerRole::CopperInner,
            copper_index: None,
            plating: None,
            strength: Strength::Weak,
        },
        pos: generator.pos,
    })
}

/// 由全部内层的扩展名 G<n> 推出各层的 X2 序号，与 paths 一一对应；不能确定时为 None。
///
/// n 恰为 1..=k 时是第几个内层，序号为 n + 1；恰为 2..=k+1 时就是序号。后者在 k 为奇数时不采用：铜层数会是
/// 奇数，更可能是从 1 编号而缺了 G1。
pub fn inner_indices(paths: &[&str]) -> Option<Vec<u32>> {
    let numbers: Vec<u32> = paths
        .iter()
        .map(|path| altium::inner_layer(basename(path)))
        .collect::<Option<_>>()?;
    let mut sorted = numbers.clone();
    sorted.sort_unstable();
    let counts_from = |first: u32| {
        sorted
            .iter()
            .zip(first..)
            .all(|(&n, expected)| n == expected)
    };
    let offset = if counts_from(1) {
        1
    } else if counts_from(2) && numbers.len().is_multiple_of(2) {
        0
    } else {
        return None;
    };
    Some(numbers.iter().map(|n| n + offset).collect())
}
