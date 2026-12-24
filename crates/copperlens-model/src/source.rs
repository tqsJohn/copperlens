//! SourceFile / Span / FormatKind / Source / Provenance / FileOverride。所有者：TASK-005

use serde::Serialize;

/// 输入文件编号（ingest 按 path 排序后依次分配）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct SourceFileId(pub u32);

/// 按内容嗅探出的文件格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatKind {
    Gerber,
    Excellon,
    #[serde(rename = "gbrjob")]
    GbrJob,
}

/// 文件名的解码方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameEncoding {
    /// zip 条目置了 UTF-8 标志（bit 11），名称是合法 UTF-8。
    Utf8Flagged,
    /// zip 条目未置 UTF-8 标志，名称是合法 UTF-8。
    Utf8Unflagged,
    /// 名称不是合法 UTF-8，按 CP437 解码。
    Cp437,
    /// 目录输入中的文件系统名称。
    FileSystem,
}

/// ingest 得到的一个输入文件。不实现 Serialize，避免把文件内容写进输出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub id: SourceFileId,
    /// 包内规范化路径（"/" 分隔；zip 成员为 "<zip 的 path>!/<成员路径>"），诊断与覆盖参数都用它。
    pub path: String,
    /// 原始文件名字节。
    pub raw_name: Vec<u8>,
    pub name_encoding: NameEncoding,
    /// 由外到内依次包含本文件的 zip 的 path。
    pub archive_chain: Vec<String>,
    pub sha256: [u8; 32],
    pub bytes: Vec<u8>,
    /// 嗅探结果；None 表示无法识别。
    pub format: Option<FormatKind>,
}

/// 源文件中的一段字节：[byte_start, byte_end)，line / col 从 1 起。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Span {
    pub path: String,
    pub byte_start: u64,
    pub byte_end: u64,
    pub line: u32,
    pub col: u32,
}

/// 一条信息的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Gerber X2 文件 / 对象属性（%TF / %TA / %TO）。
    X2Attribute,
    /// 注释中携带的 X2 属性（G04 #@! / Excellon ; #@!）。
    X2Comment,
    /// gbrjob 作业文件。
    Gbrjob,
    /// 标准格式声明：Excellon M48 头、Gerber FS / MO。
    StandardHeader,
    /// XNC 属性。
    XncAttribute,
    /// 白名单生成器注释（;FILE_FORMAT= 与 ;FORMAT={…}），文法严格且互不冲突；Allegro 的 `Holesize`
    /// 注释（严格文法）只声明对应 tool 的孔径与镀铜，从不声明坐标格式。
    GeneratorComment,
    /// G04 注释中的元数据。
    G04Metadata,
    /// 旁路文件（如 nc_param.txt），只作 hint。
    Sidecar,
    /// 文件名规则。
    NamingRule,
    /// 用户覆盖参数。
    UserOverride,
    /// 几何印证（含坐标位数分布等文件内容的印证），只影响候选的 confidence；由它推断出的值（如按 M00
    /// 分段孔数归属的 Allegro 刀具镀铜）以它为来源，与声明区分。
    GeometryEvidence,
}

impl Source {
    /// 该来源能否填写诊断的 chosen（D4 + C3）。
    ///
    /// 只有标准声明、X2 属性 / 注释、XNC 属性、白名单生成器注释与用户覆盖返回 true；
    /// sidecar 只作 hint，几何印证只影响 confidence，其他来源也都不能决定 chosen。
    pub fn is_format_declaration(self) -> bool {
        match self {
            Source::StandardHeader
            | Source::X2Attribute
            | Source::X2Comment
            | Source::XncAttribute
            | Source::GeneratorComment
            | Source::UserOverride => true,
            Source::Gbrjob
            | Source::G04Metadata
            | Source::Sidecar
            | Source::NamingRule
            | Source::GeometryEvidence => false,
        }
    }
}

/// 溯源：来源、可选的源文件位置与补充说明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provenance {
    pub source: Source,
    pub span: Option<Span>,
    pub detail: Option<String>,
}

/// 按文件生效的用户覆盖参数：CLI `--<arg> <file>=<value>`，MCP `{"<arg>": ["<file>=<value>"]}`。
/// file 必须逐字节等于某个 [`SourceFile::path`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOverride {
    pub file: String,
    pub arg: String,
    pub value: String,
}
