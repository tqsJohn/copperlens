//! Diagnostic / DiagCode / Severity / Candidate / ResolveArg（域子模块在 diag/ 下）。所有者：TASK-005
//!
//! 诊断码按域拆分：每个域一个文件 `diag/<域>.rs`，用 [`diag_codes!`](crate::diag_codes) 定义该域
//! 的 typed 枚举，变体只由该域的所有者任务追加；本文件只在新增域时修改。除 common 外，
//! 各域的 code 字符串以 `<域>_` 开头（ingest_、gbrjob_、gerber_、excellon_、layer_、geom_、
//! measure_、render_），全局唯一。
//!
//! 诊断的 JSON 形状（字段顺序固定）：
//!
//! ```text
//! {"id":"<code>@<path>:<byte_start>","code":"..","severity":"..","message":"..",
//!  "spans":[..],"candidates":[..],"chosen":null|{"index":..,"source":".."},
//!  "affected_outputs":[".."],"resolve_with":[..]}
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Serialize, Serializer};

use crate::json::serialize_json_int;
use crate::source::{Provenance, Source, Span};

mod common;
mod excellon;
mod gbrjob;
mod geom;
mod gerber;
mod ingest;
mod layer;
mod measure;
mod render;

pub use common::CommonCode;
pub use excellon::ExcellonCode;
pub use gbrjob::GbrJobCode;
pub use geom::GeomCode;
pub use gerber::GerberCode;
pub use ingest::IngestCode;
pub use layer::LayerCode;
pub use measure::MeasureCode;
pub use render::RenderCode;

/// 定义一个诊断域的 typed 枚举。
///
/// 每个变体写作 `Variant => ("<code>", <Severity 变体>, [<resolve 参数名>, ..])`，生成：
/// `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]` 枚举、`ALL`（全部
/// 变体）、`as_str()`（code 字符串）、`severity()` 与 `resolve_args()`（可用于消歧的参数名，
/// 必须是 CommandSpec 已登记的参数）。允许零变体。写法：
///
/// ```text
/// crate::diag_codes! {
///     pub enum ExcellonCode {
///         FormatUndeclared => ("excellon_format_undeclared", Ambiguous, ["excellon_format"]),
///     }
/// }
/// ```
#[macro_export]
macro_rules! diag_codes {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$vmeta:meta])*
                $variant:ident => ($code:literal, $severity:ident, [$($arg:literal),* $(,)?])
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $name {
            $(
                $(#[$vmeta])*
                $variant,
            )*
        }

        impl $name {
            /// 本域全部诊断码，按声明顺序。
            pub const ALL: &'static [$name] = &[$($name::$variant),*];

            /// 稳定的 code 字符串。
            pub const fn as_str(&self) -> &'static str {
                match *self {
                    $($name::$variant => $code,)*
                }
            }

            /// 该 code 的严重程度。
            pub const fn severity(&self) -> $crate::diag::Severity {
                match *self {
                    $($name::$variant => $crate::diag::Severity::$severity,)*
                }
            }

            /// 可用于消除该诊断的参数名。
            pub const fn resolve_args(&self) -> &'static [&'static str] {
                match *self {
                    $($name::$variant => &[$($arg),*],)*
                }
            }
        }
    };
}

/// 诊断的严重程度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// 输入违反规范或无法处理。
    Error,
    /// 输入有多个合法解释，需要声明或用户覆盖才能确定。
    Ambiguous,
    /// 超出预算或前提缺失，输出降级。
    Degraded,
    /// 可疑，但不影响输出。
    Warning,
    /// 提示信息。
    Info,
}

/// 由域列表生成 [`DiagCode`]、From 转换与按域分派的方法，域列表只写一次。
macro_rules! diag_domains {
    ($($domain:ident($code_ty:ident)),* $(,)?) => {
        /// 全部诊断码：按域分组的 typed 枚举，JSON 中序列化为 code 字符串。
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum DiagCode {
            $($domain($code_ty),)*
        }

        $(
            impl From<$code_ty> for DiagCode {
                fn from(code: $code_ty) -> Self {
                    DiagCode::$domain(code)
                }
            }
        )*

        impl DiagCode {
            /// 稳定的 code 字符串。
            pub const fn as_str(&self) -> &'static str {
                match self {
                    $(DiagCode::$domain(code) => code.as_str(),)*
                }
            }

            /// 该 code 的严重程度。
            pub const fn severity(&self) -> Severity {
                match self {
                    $(DiagCode::$domain(code) => code.severity(),)*
                }
            }

            /// 可用于消除该诊断的参数名。
            pub const fn resolve_args(&self) -> &'static [&'static str] {
                match self {
                    $(DiagCode::$domain(code) => code.resolve_args(),)*
                }
            }

            /// 全部诊断码：按域、域内按声明顺序。
            pub fn all() -> Vec<DiagCode> {
                let mut all = Vec::new();
                $(all.extend($code_ty::ALL.iter().copied().map(DiagCode::$domain));)*
                all
            }
        }
    };
}

diag_domains! {
    Common(CommonCode),
    Ingest(IngestCode),
    GbrJob(GbrJobCode),
    Gerber(GerberCode),
    Excellon(ExcellonCode),
    Layer(LayerCode),
    Geom(GeomCode),
    Measure(MeasureCode),
    Render(RenderCode),
}

impl Serialize for DiagCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// 诊断 id：`"<code>@<path>:<byte_start>"`，没有 span 时为 `"<code>@-"`，同一批诊断中
/// 重复时追加 `"#<n>"`。由 [`assign_ids`] 分配。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct DiagId(pub String);

/// 一条诊断。
///
/// - severity 只由 `code.severity()` 决定（[`Diagnostic::new`] 设置），不单独指定；
/// - candidates 是排好序的候选解释，chosen 指向被采用的候选，只能来自
///   [`Source::is_format_declaration`] 为 true 的来源；
/// - affected_outputs 记录因本诊断被置为 null（Blocked）的输出字段，格式
///   `"<scope>:<id>/<field.path>"`，scope ∈ file | layer | board（例如 `"file:drill.drl/units"`），
///   非空即表示阻断；
/// - resolve_with 给出可直接复制的消歧参数（CLI 与 MCP 两种形式）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub id: DiagId,
    pub code: DiagCode,
    pub severity: Severity,
    pub message: String,
    pub spans: Vec<Span>,
    pub candidates: Vec<Candidate>,
    pub chosen: Option<Chosen>,
    pub affected_outputs: Vec<String>,
    pub resolve_with: Vec<ResolveArg>,
}

/// 一个候选解释。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// 解释的各个分量，例如 `{"units":"mm","zeros":"tz","digits":"3:3"}`。
    pub interpretation: BTreeMap<String, String>,
    /// 支持或反对它的证据。
    pub evidence: Vec<Evidence>,
    /// 采用它之后的关键后果预览（例如钻孔 bbox）。
    pub consequence: BTreeMap<String, ConsequenceValue>,
    pub confidence: Confidence,
    pub recommended: bool,
}

/// 一条证据，序列化时与来源字段平铺：`{"stance":..,"source":..,"span":..,"detail":..}`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub stance: Stance,
    #[serde(flatten)]
    pub provenance: Provenance,
}

/// 证据对候选的立场。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    Supports,
    Contradicts,
}

/// 候选的可信程度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// 被采用的候选及其决定来源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chosen {
    pub index: usize,
    pub source: Source,
}

/// 后果预览中的值，JSON 中不带标签（整数 / 字符串 / 布尔）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsequenceValue {
    /// 序列化前检查 |v| ≤ 2^53−1，越界返回错误 json_integer_out_of_range。
    Int(i64),
    Text(String),
    Bool(bool),
}

impl Serialize for ConsequenceValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ConsequenceValue::Int(v) => serialize_json_int(*v, serializer),
            ConsequenceValue::Text(text) => serializer.serialize_str(text),
            ConsequenceValue::Bool(b) => serializer.serialize_bool(*b),
        }
    }
}

/// 一个可直接复制的消歧参数。
///
/// value 是参数的原始取值（按文件生效的参数为 `"<file>=<value>"`）；cli 是命令行形式，
/// mcp 是 MCP 工具参数形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolveArg {
    pub arg: String,
    pub value: String,
    pub cli: String,
    pub mcp: BTreeMap<String, Vec<String>>,
}

impl ResolveArg {
    /// 按文件生效的覆盖参数，例如 `file_override("excellon_format", "drill.drl", "metric,tz,3:3")`
    /// → cli `--excellon-format drill.drl=metric,tz,3:3`，mcp `{"excellon_format": ["drill.drl=metric,tz,3:3"]}`。
    ///
    /// `<file>=<value>` 含 `[A-Za-z0-9._/:=,+-]` 以外的字符时，CLI 中用 POSIX 单引号包裹。
    pub fn file_override(arg: &str, file: &str, value: &str) -> ResolveArg {
        let raw = format!("{file}={value}");
        let cli = format!("--{} {}", arg.replace('_', "-"), shell_quote(&raw));
        let mcp = BTreeMap::from([(arg.to_owned(), vec![raw.clone()])]);
        ResolveArg {
            arg: arg.to_owned(),
            value: raw,
            cli,
            mcp,
        }
    }
}

/// 只含安全字符时原样返回，否则用 POSIX 单引号包裹（内部的 `'` 写作 `'\''`）。
fn shell_quote(text: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "._/:=,+-".contains(c);
    if !text.is_empty() && text.chars().all(safe) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// [`Diagnostic::with_chosen`] 拒绝的情形。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChosenError {
    /// 来源不是格式声明，不能填 chosen（D4 + C3）。
    #[error("source {0:?} is not a format declaration and cannot fill chosen")]
    NotDeclaration(Source),
    /// index 超出候选数量。
    #[error("chosen index {index} is out of range for {len} candidates")]
    IndexOutOfRange { index: usize, len: usize },
}

impl Diagnostic {
    /// 新建诊断：severity 取自 `code.severity()`；id 为空，由 [`assign_ids`] 分配。
    pub fn new(code: impl Into<DiagCode>, message: impl Into<String>) -> Diagnostic {
        let code = code.into();
        Diagnostic {
            id: DiagId(String::new()),
            code,
            severity: code.severity(),
            message: message.into(),
            spans: Vec::new(),
            candidates: Vec::new(),
            chosen: None,
            affected_outputs: Vec::new(),
            resolve_with: Vec::new(),
        }
    }

    /// 追加一个 span；第一个 span 决定排序位置与 id。
    pub fn with_span(mut self, span: Span) -> Diagnostic {
        self.spans.push(span);
        self
    }

    /// 追加候选（保持给定顺序）。
    pub fn with_candidates(
        mut self,
        candidates: impl IntoIterator<Item = Candidate>,
    ) -> Diagnostic {
        self.candidates.extend(candidates);
        self
    }

    /// 记录被采用的候选。source 不是格式声明（[`Source::is_format_declaration`]）或 index
    /// 超出候选数量时返回错误。
    pub fn with_chosen(mut self, index: usize, source: Source) -> Result<Diagnostic, ChosenError> {
        if !source.is_format_declaration() {
            return Err(ChosenError::NotDeclaration(source));
        }
        if index >= self.candidates.len() {
            return Err(ChosenError::IndexOutOfRange {
                index,
                len: self.candidates.len(),
            });
        }
        self.chosen = Some(Chosen { index, source });
        Ok(self)
    }

    /// 登记因本诊断被置为 null 的输出字段（`"<scope>:<id>/<field.path>"`），使诊断成为阻断诊断。
    pub fn blocking<I, S>(mut self, outputs: I) -> Diagnostic
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.affected_outputs
            .extend(outputs.into_iter().map(Into::into));
        self
    }

    /// 追加一个消歧参数。
    pub fn with_resolve(mut self, arg: ResolveArg) -> Diagnostic {
        self.resolve_with.push(arg);
        self
    }
}

/// 排序键：首个 span 的 path（字节序）、byte_start、code、message；没有 span 视为空 path、0。
fn sort_key(d: &Diagnostic) -> (&str, u64, &'static str, &str) {
    let (path, byte_start) = match d.spans.first() {
        Some(span) => (span.path.as_str(), span.byte_start),
        None => ("", 0),
    };
    (path, byte_start, d.code.as_str(), d.message.as_str())
}

/// 稳定排序，键为首个 span 的 path（字节序）、byte_start、code、message（没有 span 视为空 path、0）；
/// 键相同的诊断保持原有相对顺序。接受切片，`&mut Vec<Diagnostic>` 可直接传入。
pub fn sort_diagnostics(diags: &mut [Diagnostic]) {
    diags.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
}

/// 为每条诊断分配 id：`"<code>@<path>:<byte_start>"`（取首个 span），没有 span 时为
/// `"<code>@-"`；同一切片中重复的 id 按出现顺序追加 `"#2"`、`"#3"`……
///
/// 结果只取决于 (code.as_str(), 首个 span 的 path, byte_start) 与诊断在
/// [`sort_diagnostics`] 之后的相对位置：已有 id 被忽略并从头重算，不含随机数、全局计数器或
/// 其他状态，因此幂等。
///
/// 本地分配 = 全局重算：code 按域前缀划分，同一 (code, path, byte_start) 只来自同一生产者
/// （无 span 的诊断只能由其 code 的唯一生产者发出）；sort_diagnostics 是稳定排序，键只看诊断
/// 自身内容。所以各生产者对本地诊断先 sort_diagnostics 再 assign_ids，写入
/// ResultValue::Blocked 的 DiagId，与把各生产者的诊断按本地顺序合并后全局
/// sort_diagnostics + assign_ids（TASK-006 success_json）得到的 id 相同。
pub fn assign_ids(diags: &mut [Diagnostic]) {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for d in diags.iter_mut() {
        let base = match d.spans.first() {
            Some(span) => format!("{}@{}:{}", d.code.as_str(), span.path, span.byte_start),
            None => format!("{}@-", d.code.as_str()),
        };
        let count = seen.entry(base.clone()).or_insert(0);
        *count += 1;
        d.id = DiagId(if *count == 1 {
            base
        } else {
            format!("{base}#{count}")
        });
    }
}

/// 生产方按 (文件, code) 保留的诊断条数上限，超出部分只计数（见 [`DiagCap`]）。
pub const DIAG_PER_CODE_MAX: usize = 100;

/// 一次响应保留的不阻断诊断条数上限（阻断诊断全部保留）。
pub const DIAG_RESPONSE_NONBLOCKING_MAX: usize = 1000;

/// [`DiagCap`] 截断的一组诊断：code、第一条被截断者的首个 span 与被截断的条数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suppressed {
    pub code: DiagCode,
    pub first: Option<Span>,
    pub count: u64,
}

/// 一个 (path, code) 组的截断状态。
#[derive(Debug)]
struct CapGroup {
    code: DiagCode,
    kept: usize,
    covered: BTreeSet<String>,
    first: Option<Span>,
    count: u64,
}

/// 按 (首个 span 的 path, code) 分组的诊断截断器。
///
/// 每组前 `max` 条保留；之后的诊断只有在不阻断、或其 affected_outputs 已全部被同组保留的
/// 诊断覆盖时才截断（只计数），因此任何 Blocked 字段都不会丢失阻断来源。
#[derive(Debug, Default)]
pub struct DiagCap {
    groups: BTreeMap<(String, &'static str), CapGroup>,
}

impl DiagCap {
    /// 登记一条诊断：返回 true 表示保留，false 表示截断（已计数）。
    pub fn admit(&mut self, d: &Diagnostic, max: usize) -> bool {
        let first_span = d.spans.first();
        let path = first_span.map_or("", |span| span.path.as_str());
        let group = self
            .groups
            .entry((path.to_owned(), d.code.as_str()))
            .or_insert_with(|| CapGroup {
                code: d.code,
                kept: 0,
                covered: BTreeSet::new(),
                first: None,
                count: 0,
            });
        let covered = d
            .affected_outputs
            .iter()
            .all(|output| group.covered.contains(output));
        if group.kept >= max && covered {
            if group.count == 0 {
                group.first = first_span.cloned();
            }
            group.count += 1;
            return false;
        }
        group.kept += 1;
        group.covered.extend(d.affected_outputs.iter().cloned());
        true
    }

    /// 被截断的各组，按组键（path, code）顺序，只含确有截断的组。
    pub fn suppressed(self) -> Vec<Suppressed> {
        self.groups
            .into_values()
            .filter(|group| group.count > 0)
            .map(|group| Suppressed {
                code: group.code,
                first: group.first,
                count: group.count,
            })
            .collect()
    }
}

/// 按输入顺序逐条经 [`DiagCap::admit`] 截断：返回保留的诊断与被截断的各组。
pub fn cap_per_code(diags: Vec<Diagnostic>, max: usize) -> (Vec<Diagnostic>, Vec<Suppressed>) {
    let mut cap = DiagCap::default();
    let kept = diags.into_iter().filter(|d| cap.admit(d, max)).collect();
    (kept, cap.suppressed())
}
