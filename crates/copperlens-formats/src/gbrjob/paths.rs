//! job 中 Path 与包内文件的匹配（PITFALLS J3）。所有者：TASK-008
//!
//! Importer::import 只看到单个文件，匹配需要整个包的文件列表，所以做成纯函数，由 TASK-014 的
//! load_board 调用（结果经 TASK-009 的 identify::claim_from_job 转为 RoleClaim）。

use std::collections::BTreeSet;

use copperlens_model::diag::{
    assign_ids, cap_per_code, sort_diagnostics, Diagnostic, GbrJobCode, DIAG_PER_CODE_MAX,
};
use copperlens_model::source::Span;

use super::JobFile;

/// 一个 job 条目的匹配结果（与 `files` 一一对应、同序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathMatch {
    /// 条目的 Path 原文。
    pub job_path: String,
    /// 匹配到的包内 path；没有唯一匹配时为 None。
    pub resolved: Option<String>,
    /// 是否只在忽略 ASCII 大小写时才匹配。
    pub case_insensitive: bool,
}

/// 把 job 条目的 Path 解析到包内文件。纯函数、无 I/O。
///
/// - 基准目录 = job_file_path 最后一个 `/` 之前的部分（`"pkg.zip!/board-job.gbrjob"` → `"pkg.zip!"`；
///   没有 `/` 时为空）；
/// - Path 中的 `\` 换成 `/`，去掉 `.` 与空段，`..` 弹出一段，弹出越过基准目录 → 未解析；
/// - 先按字节精确匹配；否则忽略 ASCII 大小写且唯一 → `case_insensitive = true` 并发
///   gbrjob_path_case_mismatch（Warning，span = JobFile.span）；没有匹配或忽略大小写时有多个
///   匹配 → `resolved = None` 并发 gbrjob_path_missing（Warning）；
/// - package_paths 中未被任何条目匹配的 path 各发一条 gbrjob_file_unlisted（Info，span 为该文件
///   byte 0）。调用方只传入 format 为 Gerber 或 Excellon 的文件 path。
///
/// 每个 (file, code) 只保留排序后的前 DIAG_PER_CODE_MAX 条，其余以 gbrjob_diagnostics_suppressed
/// 计数；诊断已按 `sort_diagnostics` 排序并分配 id。
pub fn match_paths(
    job_file_path: &str,
    files: &[JobFile],
    package_paths: &[&str],
) -> (Vec<PathMatch>, Vec<Diagnostic>) {
    let base = job_file_path.rfind('/').map_or("", |i| &job_file_path[..i]);
    let mut listed: BTreeSet<&str> = BTreeSet::new();
    let mut matches = Vec::with_capacity(files.len());
    let mut diags = Vec::new();

    for file in files {
        let missing = |message: String| {
            Diagnostic::new(GbrJobCode::PathMissing, message).with_span(file.span.clone())
        };
        let mut resolved = None;
        let mut case_insensitive = false;
        match resolve(base, &file.path) {
            None => diags.push(missing(format!(
                "job Path {:?} does not name a file inside the directory of the job file",
                file.path
            ))),
            Some(candidate) => {
                if let Some(&exact) = package_paths.iter().find(|&&p| p == candidate) {
                    resolved = Some(exact);
                } else {
                    let folded: Vec<&str> = package_paths
                        .iter()
                        .copied()
                        .filter(|p| p.eq_ignore_ascii_case(&candidate))
                        .collect();
                    match folded.as_slice() {
                        [only] => {
                            resolved = Some(*only);
                            case_insensitive = true;
                            let message = format!(
                                "job Path {:?} matches {only:?} only when ASCII case is ignored",
                                file.path
                            );
                            diags.push(
                                Diagnostic::new(GbrJobCode::PathCaseMismatch, message)
                                    .with_span(file.span.clone()),
                            );
                        }
                        [] => diags.push(missing(format!(
                            "job Path {:?} does not match any package file",
                            file.path
                        ))),
                        several => diags.push(missing(format!(
                            "job Path {:?} matches {} package files when ASCII case is ignored",
                            file.path,
                            several.len()
                        ))),
                    }
                }
            }
        }
        if let Some(path) = resolved {
            listed.insert(path);
        }
        matches.push(PathMatch {
            job_path: file.path.clone(),
            resolved: resolved.map(str::to_owned),
            case_insensitive,
        });
    }

    for &path in package_paths {
        if !listed.contains(path) {
            let span = Span {
                path: path.to_owned(),
                byte_start: 0,
                byte_end: 0,
                line: 1,
                col: 1,
            };
            let message = format!("{path} is not listed in the job file {job_file_path}");
            diags.push(Diagnostic::new(GbrJobCode::FileUnlisted, message).with_span(span));
        }
    }

    sort_diagnostics(&mut diags);
    // gbrjob 诊断都不阻断任何输出，所以只截断、不折叠
    let (mut diags, suppressed) = cap_per_code(diags, DIAG_PER_CODE_MAX);
    diags.extend(
        suppressed
            .iter()
            .map(|s| s.to_diagnostic(GbrJobCode::DiagnosticsSuppressed)),
    );
    sort_diagnostics(&mut diags);
    assign_ids(&mut diags);
    (matches, diags)
}

/// 基准目录 + 规范化后的 Path；`..` 弹出越过基准目录或结果为空时返回 None。
fn resolve(base: &str, job_path: &str) -> Option<String> {
    let job_path = job_path.replace('\\', "/");
    let mut segments: Vec<&str> = Vec::new();
    for segment in job_path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            _ => segments.push(segment),
        }
    }
    if segments.is_empty() {
        return None;
    }
    let rel = segments.join("/");
    Some(if base.is_empty() {
        rel
    } else {
        format!("{base}/{rel}")
    })
}
