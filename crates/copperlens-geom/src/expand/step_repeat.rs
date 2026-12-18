//! SR 展开（GS §4.10）：先沿 Y 再沿 X 复制，副本偏移 = round(n × 精确步长)（D1）。
//!
//! body 先按普通对象展开一次作为副本 (0, 0)；规范规定每个副本中的图形对象相同，所以其余副本是
//! body 图元的复制 + 整数平移，诊断只出一次。复制前先用 checked 乘法核对总图元数，超过预算时
//! 不分配。

use copperlens_model::decimal::LengthUnit;
use copperlens_model::graphics::StepRepeat;

use super::aperture::GeomFail;
use super::block::Ctx;
use super::budget::item_weight;
use super::item::{Item, ItemOrigin};

/// [`expand_step_repeat`] 的失败。
pub(super) enum RepeatError {
    /// 总图元数超过 max_items（或副本号超出 u32）。
    Budget,
    /// 偏移或平移后的坐标溢出。
    Fail(GeomFail),
}

/// 复制 SR body（items[start..]）其余副本所需的展开权重：body 权重 × (nx·ny − 1)，溢出时为 None。
/// nx 或 ny 为 0、或 body 为空时为 0（不复制）。在 [`expand_step_repeat`] 分配之前计费。
pub(super) fn repeat_extra_weight(items: &[Item], start: usize, sr: &StepRepeat) -> Option<u64> {
    let body = items.get(start..).unwrap_or_default();
    if sr.nx == 0 || sr.ny == 0 || body.is_empty() {
        return Some(0);
    }
    let body_weight = body.iter().map(item_weight).fold(0, u64::saturating_add);
    body_weight.checked_mul(u64::from(sr.nx) * u64::from(sr.ny) - 1)
}

/// items[start..] 是 SR body 展开得到的副本 (0, 0)：按 for x { for y { … } }（先 Y 后 X）的顺序
/// 在其后追加其余副本，instance = x·ny + y。nx 或 ny 为 0 时删除 body。
pub(super) fn expand_step_repeat(
    items: &mut Vec<Item>,
    start: usize,
    sr: &StepRepeat,
    ctx: &Ctx,
    unit: LengthUnit,
    max_items: u64,
) -> Result<(), RepeatError> {
    if sr.nx == 0 || sr.ny == 0 {
        items.truncate(start);
        return Ok(());
    }
    let body = items.len().saturating_sub(start);
    if body == 0 {
        return Ok(());
    }
    let copies = u64::from(sr.nx) * u64::from(sr.ny);
    let total = u64::try_from(body)
        .ok()
        .and_then(|b| b.checked_mul(copies))
        .zip(u64::try_from(start).ok())
        .and_then(|(t, s)| t.checked_add(s))
        .ok_or(RepeatError::Budget)?;
    if total > max_items {
        return Err(RepeatError::Budget);
    }
    let extra = usize::try_from(total).map_err(|_| RepeatError::Budget)? - items.len();
    items.reserve_exact(extra);
    for x in 0..sr.nx {
        for y in 0..sr.ny {
            if x == 0 && y == 0 {
                continue;
            }
            let instance = u32::try_from(u64::from(x) * u64::from(sr.ny) + u64::from(y))
                .map_err(|_| RepeatError::Budget)?;
            let offset = ctx.step_offset(sr, x, y, unit).map_err(RepeatError::Fail)?;
            for i in start..start + body {
                let copy = {
                    let item = &items[i];
                    Item {
                        polarity: item.polarity,
                        shape: item
                            .shape
                            .translated(offset)
                            .ok_or(RepeatError::Fail(GeomFail::Overflow))?,
                        origin: ItemOrigin {
                            instance,
                            ..item.origin
                        },
                    }
                };
                items.push(copy);
            }
        }
    }
    Ok(())
}
