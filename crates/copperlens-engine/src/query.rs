//! 基础 query。所有者：TASK-014
//!
//! 按层、角色、区域、D 码或刀具列出图元，稳定排序并以不透明游标分页：
//!
//! - 行来源：Gerber 层为 [`crate::load::expand_one`] 展开后的图元（不做布尔），Excellon 层为钻孔（hole）与
//!   槽孔（slot）；几何或孔位 Blocked 的层不产生行，列入 skipped_layers；可能产生钻孔行时，可能漏读钻孔
//!   的文件（`BoardModel::unread_drills`）也列入。按叠层顺序逐层展开（各层
//!   共用一个包级计数器），本层出行后立即释放图元；未被过滤选中的 Gerber 层也展开，诊断照常并入；
//! - 过滤：同一条件内任一值匹配即可，空表示不过滤，不同条件之间为 AND。layer 与 path 逐字节相等；
//!   role 为 LayerRole 的 snake 名（未知名 → invalid_args）；bbox 与行包围盒相交（共享边也算）；
//!   aperture 只匹配 Gerber 行（"D10" 与 "D010" 按整数归一），tool 只匹配钻孔行（"T1" / "T01" 归一）；
//! - X2 过滤（net / component / pin / aper_function）按原始（未脱敏）属性值精确、区分大小写匹配，只看
//!   行 attrs、不看 inner_attrs，没有该属性的行不命中：net 为 .N 任一字段；component 为 .C 或 .P 的
//!   位号；pin 为 .P 的位号（该元件全部焊盘）或 "位号:焊盘号" 拼接串；aper_function 对 Gerber 行比较
//!   .AperFunction 字段 0，对钻孔行比较 tool 的 XNC TA.AperFunction 功能字段（字段 2）或镀铜字段
//!   （字段 0：Plated / NonPlated）。钻孔没有对象属性，net / component / pin 过滤下恒不命中；
//! - x2_absent_layers / x2_unavailable_layers：只在 net / component / pin 任一非空时填充（否则为 []），
//!   按层序。前者为选中的、图元已知的 Gerber 层中没有任何图元（attrs 或 inner_attrs）带对象级 X2
//!   （.N / .P / .C*）的层 path；后者为选中的 Excellon 层，原因 excellon_no_object_attributes（XNC TO
//!   不支持，ISS-20261220-019）。过滤结果为空时由这两个列表说明原因，而不是静默为空
//!   （ISS-20261220-017）；
//! - 排序：层按叠层顺序（Blocked 时按 path），层内按展开顺序（Excellon 先 hits 后 slots）；
//! - 分页：limit 1–1000；游标 `"c1.<offset>.<查询指纹>"`，指纹覆盖输入文件、覆盖参数与全部过滤条件
//!   （不含 limit 与游标），对不上 → invalid_args "cursor does not match this query"；最后一页
//!   next_cursor 为 null、truncated 为 false；
//! - 行的 X2 字段：kind 为 Gerber 对象种类（flash / draw / arc / region，块 flash 内取最内层对象）或
//!   钻孔的 hole / slot；attrs 为有效属性（[`crate::x2::effective_attrs`]：flash / draw / arc 为
//!   aperture TA ∪ 对象 TO、同名取 TO，region 为自身属性集，块 flash 内图元为最外层块 aperture 的 TA
//!   ∪ 最外层块 flash 的 TO），钻孔行为 tool 定义时的 XNC TA 原值（[`crate::x2::drill_attrs`]）；
//!   inner_attrs 只对块 flash 内图元给出最内层对象自身的属性集，其余为 null。属性键名与值按 inspect 同一套规则经同一 Redactor PII 脱敏为 `"<redacted>"`，
//!   有替换时每层一条 layer_pii_redacted；脱敏只针对本页物化的行，翻页时该诊断可能不同。

pub(crate) mod cursor;
mod rows;

pub use rows::shape_name;

use std::collections::BTreeSet;

use copperlens_geom::expand::{WorkMeter, PACKAGE_WEIGHT_MAX};
use copperlens_model::diag::{assign_ids, sort_diagnostics, DiagId};
use copperlens_model::graphics::BBox;
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::Point;
use copperlens_spec::envelope::{CommandError, CommandOutput};
use copperlens_spec::request::QueryRequest;
use serde::Serialize;

use crate::load::{load_board, LoadedBoard};

/// 每页行数上限的取值范围。
const LIMIT_MIN: u32 = 1;
const LIMIT_MAX: u32 = 1000;

#[derive(Debug, Serialize)]
struct QueryData {
    total: u64,
    returned: u64,
    next_cursor: Option<String>,
    truncated: bool,
    rows: Vec<rows::QueryRow>,
    skipped_layers: Vec<SkippedLayer>,
    x2_absent_layers: Vec<String>,
    x2_unavailable_layers: Vec<X2Unavailable>,
}

/// 无法产生行的层及阻断它的诊断；或可能漏读钻孔的文件（可能没有成为层，也可能只读到一部分孔）及说明它的诊断。
#[derive(Debug, Serialize)]
struct SkippedLayer {
    path: String,
    blocked_by: Vec<DiagId>,
}

/// net / component / pin 过滤下无法提供对象属性的层及原因。
#[derive(Debug, Serialize)]
struct X2Unavailable {
    path: String,
    reason: &'static str,
}

/// 规范化后的过滤条件（去重、排序；D 码与刀具号为整数；X2 过滤值原样，不校验）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Filter {
    layer: BTreeSet<String>,
    role: BTreeSet<LayerRole>,
    bbox: Option<BBox>,
    aperture: BTreeSet<u32>,
    tool: BTreeSet<u32>,
    net: BTreeSet<String>,
    component: BTreeSet<String>,
    pin: BTreeSet<String>,
    aper_function: BTreeSet<String>,
}

impl Filter {
    fn new(req: &QueryRequest) -> Result<Filter, CommandError> {
        let role = req
            .role
            .iter()
            .map(|name| {
                LayerRole::ALL
                    .into_iter()
                    .find(|role| role.as_str() == name)
                    .ok_or_else(|| {
                        let names: Vec<&str> = LayerRole::ALL.iter().map(|r| r.as_str()).collect();
                        CommandError::invalid_args(format!(
                            "argument 'role' must be one of {}, got '{name}'",
                            names.join(", ")
                        ))
                    })
            })
            .collect::<Result<_, _>>()?;
        Ok(Filter {
            layer: req.layer.iter().cloned().collect(),
            role,
            bbox: req.bbox.map(|b| BBox {
                min: Point { x: b.x0, y: b.y0 },
                max: Point { x: b.x1, y: b.y1 },
            }),
            aperture: codes("aperture", 'D', "D10", &req.aperture)?,
            tool: codes("tool", 'T', "T01", &req.tool)?,
            net: req.net.iter().cloned().collect(),
            component: req.component.iter().cloned().collect(),
            pin: req.pin.iter().cloned().collect(),
            aper_function: req.aper_function.iter().cloned().collect(),
        })
    }

    /// net / component / pin 任一非空：需要对象级 X2 属性。
    fn needs_object_x2(&self) -> bool {
        !(self.net.is_empty() && self.component.is_empty() && self.pin.is_empty())
    }

    /// 任一 X2 过滤非空。
    fn filters_x2(&self) -> bool {
        self.needs_object_x2() || !self.aper_function.is_empty()
    }
}

/// "D10" / "D010" / "T1" 之类的值归一为整数（前缀不区分大小写）。
fn codes(
    arg: &str,
    prefix: char,
    example: &str,
    values: &[String],
) -> Result<BTreeSet<u32>, CommandError> {
    values
        .iter()
        .map(|value| {
            value
                .strip_prefix(prefix)
                .or_else(|| value.strip_prefix(prefix.to_ascii_lowercase()))
                .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|digits| digits.parse::<u32>().ok())
                .ok_or_else(|| {
                    CommandError::invalid_args(format!(
                        "argument '{arg}' must look like {prefix}<number> (for example {example}), \
                         got '{value}'"
                    ))
                })
        })
        .collect()
}

/// `copperlens query` / `pcb_query`。
pub fn run(req: &QueryRequest) -> Result<CommandOutput, CommandError> {
    let filter = Filter::new(req)?;
    if !(LIMIT_MIN..=LIMIT_MAX).contains(&req.limit) {
        return Err(CommandError::invalid_args(format!(
            "argument 'limit' must be between {LIMIT_MIN} and {LIMIT_MAX}, got {}",
            req.limit
        )));
    }
    let resume = req.cursor.as_deref().map(cursor::decode).transpose()?;

    let LoadedBoard {
        board,
        mut diagnostics,
    } = load_board(&req.inputs, &req.overrides)?;
    let fingerprint = cursor::query_fingerprint(&board, &req.overrides, &filter);
    let offset = match resume {
        None => 0,
        Some(c) if c.fingerprint == fingerprint => c.offset,
        Some(_) => return Err(cursor::mismatch()),
    };

    let mut meter = WorkMeter::new(PACKAGE_WEIGHT_MAX);
    let mut page = rows::collect_rows(
        &board,
        &mut meter,
        &mut diagnostics,
        &filter,
        offset,
        u64::from(req.limit),
    );
    rows::list_unread_drills(&mut page, &board, &diagnostics, &filter);
    if offset > page.total {
        return Err(cursor::mismatch());
    }
    let returned = page.rows.len() as u64;
    let next = offset + returned;
    let next_cursor = (next < page.total).then(|| cursor::encode(next, &fingerprint));
    let data = QueryData {
        total: page.total,
        returned,
        truncated: next_cursor.is_some(),
        next_cursor,
        rows: page.rows,
        skipped_layers: page.skipped,
        x2_absent_layers: page.x2_absent,
        x2_unavailable_layers: page.x2_unavailable,
    };
    sort_diagnostics(&mut diagnostics);
    assign_ids(&mut diagnostics);
    CommandOutput::new(&data, diagnostics)
}
