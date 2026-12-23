//! Gerber RS-274X / X2 解析器。所有者：TASK-010
//! spec-baseline: Gerber Layer Format 2026.05
//!
//! 以 Ucamco《The Gerber Layer Format Specification》Revision 2026.05 原文核对
//! .workflow/research/PITFALLS.md §1 的 G1–G22（研究证据基于 2024.05，所引章节号在 2026.05 中未变）：
//!
//! G1: §8.1.1 弃用命令表（AS §8.1.2、IN §8.1.3、IP §8.1.4、IR §8.1.5、LN §8.1.6、MI §8.1.7、OF §8.1.8、SF §8.1.9）：取默认值时跳过并记 info，非默认值报错且不做变换
//! G2: §8.1.4 IPNEG 的处理方式不明确：报 ambiguous，image_polarity 置 null
//! G3: §8.1.1 G54 / G55 无效果（剥离），G70 / G71 等同 MO，G90 / G91 由 FS 取代；增量记法见 §8.2.1.2，不支持
//! G4: §8.1.10 G74 的 I / J 无符号、4 个候选圆心取 ≤ 90° 者，0° 弧与 G75 整圆的区别；§4.7.2 圆弧之前须有 G75
//! G5: §4.7.2.2 起止半径差构成的“模糊环”与 nonsensical 圆心；§4.14.2 端点距离 < 1 µm 的弧可能翻转
//! G6: §4.10.3 有效轮廓（cut-in、零长段等）；§4.10.1 region 内 D03 不允许，D02 结束当前轮廓
//! G7: §4.10.1 region 不使用 aperture（也就不要求当前 aperture 已定义）
//! G8: §4.5.4.2 宏表达式：`/` 结果为 decimal、未定义变量为 0、变量不可重定义；乘号为小写 x
//! G9: §4.5.3 原语绕宏原点旋转；§4.4.5 多边形参数为外接圆直径；§4.4.6 孔不清除下层图像
//! G10: §8.2.2–§8.2.6 弃用的矩形孔、矩形 aperture 画线、原语 2 / 22 / 6
//! G11: §2.3.2 与 §4.9.2 图像是有序对象流，clear 只作用于之前的对象
//! G12: §4.9.1 aperture 绕 flash 点镜像 / 旋转 / 缩放，镜像先于旋转；对 region 无效
//! G13: §4.12 SR 的 I / J 为 MO 单位的 decimal、SR 之后当前点未定义；§8.3.4 弃用的 SR 写法
//! G14: §4.11.1 LPC 下 flash block 时块内全部对象极性翻转并逐层传递，block 原点为文件 (0,0)；§4.11.2 AB 可以嵌套但不能含 SR，AB 之后当前点未定义
//! G15: §4.2.2 FS 只允许 LA、6 位小数、X 与 Y 相同；§4.2.1 MO；§8.2.1 弃用的 T / I / 低分辨率
//! G16: §8.3.2 无操作码的坐标只在 D01 之后有定义，在 D02 / D03 / Dnn 之后无效
//! G17: §8.3.3 G1 / G001 等写法已撤销；§8.3.1 合并的 G01…D01；§7.1 `%ICAS*%` 等错误
//! G18: §4.13 文件以 M02 结束；§7.1 一个文件只能有一幅图像
//! G19: §5.3 AD / AB 创建 aperture 时附加当时的 TA；§5.3.1 TA 也附加到 region；§5.5 TD；§3.4.3 转义
//! G20: §5.1.1 注释形式的属性（`G04 #@! ...`）与扩展命令等价；§4.1 `#@!` 保留给标准注释
//! G21: 无对应章节（Gerber Layer Format 只定义 .FileFunction 本身（§5.6.3），不涉及它与 gbrjob、文件名之间的冲突裁决）
//! G22: §2.1 Gerber 文件自包含；2026.05 不再定义 %IF，按 §2.12 作为不支持的命令处理，永不读取
//!
//! 2026.05 相对 2024.05 的修订说明只有错字修正与文字改进，没有新增弃用项。
//!
//! 结构：`lexer` 字节级切分 → `interp` 图形状态机（`coord` 坐标、`arcs` 圆弧、
//! `aperture_def` %AD、`macro_parse` %AM、`attributes` 属性）→ [`parse`] 排序诊断、分配 id
//! 并填写 Blocked。坐标只经 `decimal_to_nm` 换算为整数 nm；aperture、SR 步长、LR / LS 与宏
//! 参数保留精确 Decimal；缺 FS / MO、IPNEG、缺象限模式等无法唯一解释的输入给出带候选与消歧参数
//! 的诊断并阻断受影响字段，不使用默认值；覆盖参数见 [`overrides`]。解析器不做任何 I/O。

mod aperture_def;
mod arcs;
pub(crate) mod attributes;
mod coord;
mod interp;
mod lexer;
mod macro_parse;
pub mod overrides;

use copperlens_model::diag::{assign_ids, sort_diagnostics, DiagId, Diagnostic};
use copperlens_model::graphics::{GerberDoc, GerberHeader, HeaderComment};
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, FormatKind, SourceFile};

use crate::importer::Importer;

use self::lexer::Token;

/// 文件头注释的条数上限与每条的字节数上限：超出即 [`GerberHeader::truncated`]。
const HEADER_COMMENTS_MAX: usize = 256;
const HEADER_COMMENT_BYTES_MAX: usize = 256;

/// 解析一个 Gerber 文件。
///
/// overrides 中只有 `file == file.path` 的 gerber_format / gerber_units / image_polarity /
/// arc_mode 生效。文档总是返回（Some）：无法确定的字段为 Blocked，file_attrs 与 stats 仍按全文件
/// 扫描填写；诊断已按 `sort_diagnostics` 排序并分配 id，Blocked 中的 DiagId 与之对应。
pub fn parse(
    file: &SourceFile,
    overrides: &[FileOverride],
) -> (Option<GerberDoc>, Vec<Diagnostic>) {
    let (tokens, lines) = lexer::tokenize(&file.bytes);
    let ov = overrides::collect(&file.path, overrides);
    let out = interp::run(&file.path, &tokens, &lines, file.bytes.len(), &ov);
    let mut diags = out.diags;
    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);
    let keys = interp::Keys::new(&file.path);
    let doc = GerberDoc {
        format: resolve(out.format, &keys.format, &diags),
        units: resolve(out.units, &keys.units, &diags),
        image_polarity: resolve(out.image_polarity, &keys.image_polarity, &diags),
        file_polarity: out.file_polarity,
        file_attrs: out.file_attrs,
        header: header(&tokens),
        attrs: out.attrs,
        geometry: resolve(out.stream, &keys.geometry, &diags),
        stats: out.stats,
    };
    (Some(doc), diags)
}

/// 第一条非空命令或扩展块之前的普通 G04 注释。空命令（`*`）、空注释与 `#@!` 属性注释既不收入也不
/// 结束文件头；文本删除 CR / LF 后按 UTF-8 有损解码，并去掉两端的 ASCII 空白。
fn header(tokens: &[Token<'_>]) -> GerberHeader {
    let mut header = GerberHeader::default();
    for token in tokens {
        let (text, pos) = match token {
            Token::Comment { text, pos, .. } => (*text, *pos),
            Token::X2Comment { .. } => continue,
            Token::Word(word) if word.text.is_empty() => continue,
            Token::Word(_) | Token::Extended { .. } => break,
        };
        let joined: Vec<u8> = text
            .iter()
            .copied()
            .filter(|b| !matches!(b, b'\r' | b'\n'))
            .collect();
        let decoded = String::from_utf8_lossy(&joined);
        let text = decoded.trim_matches(|c: char| c.is_ascii_whitespace());
        if text.is_empty() {
            continue;
        }
        if header.comments.len() == HEADER_COMMENTS_MAX {
            header.truncated = true;
            break;
        }
        if text.len() > HEADER_COMMENT_BYTES_MAX {
            header.truncated = true;
            continue;
        }
        header.comments.push(HeaderComment {
            text: text.to_owned(),
            pos,
        });
    }
    header
}

/// 有诊断阻断 key 时为 Blocked（这些诊断的 id，按诊断顺序），否则为 Known(value)。
fn resolve<T>(value: Option<T>, key: &str, diags: &[Diagnostic]) -> ResultValue<T> {
    let ids: Vec<DiagId> = diags
        .iter()
        .filter(|d| d.affected_outputs.iter().any(|k| k == key))
        .map(|d| d.id.clone())
        .collect();
    match value {
        Some(value) if ids.is_empty() => ResultValue::Known(value),
        _ => ResultValue::Blocked(ids),
    }
}

/// Gerber 的 Importer：KIND = Gerber，sniff 沿用 trait 默认实现，import 委托 [`parse`]。
pub struct GerberImporter;

impl Importer for GerberImporter {
    type FormatDoc = GerberDoc;
    const KIND: FormatKind = FormatKind::Gerber;

    fn import(
        file: &SourceFile,
        overrides: &[FileOverride],
    ) -> (Option<GerberDoc>, Vec<Diagnostic>) {
        parse(file, overrides)
    }
}
