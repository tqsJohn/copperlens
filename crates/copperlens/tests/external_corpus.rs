//! opt-in 外部语料测试（D8，PITFALLS L1）：只在 `--features external-corpus` 下构建（Cargo.toml 的
//! required-features），默认 CI 不运行。
//!
//! 读取 fixtures/external/sources.tsv 的登记条目与 scripts/fixtures/fetch-external.sh 下载到
//! fixtures/external/.cache/ 的文件：逐个校验 SHA-256 与 <name>.LICENSE，再以封闭环境运行
//! `copperlens inspect <file> --json`，要求退出码 ∈ {0, 1}（101 = panic 视为失败）且 stdout 是合法 JSON。
//! 登记为空或缓存缺文件时失败，并提示先运行下载脚本。

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SOURCES_HEADER: &str = "name\turl\tsha256\tspdx\tlicense_url";
const FETCH_HINT: &str = "run scripts/fixtures/fetch-external.sh first";

/// sources.tsv 中本测试用到的字段
#[derive(Debug, PartialEq, Eq)]
struct Source {
    name: String,
    sha256: String,
}

#[test]
fn external_corpus_inspects_without_panicking() {
    let external = repo_root().join("fixtures/external");
    let registry = external.join("sources.tsv");
    let text = fs::read_to_string(&registry)
        .unwrap_or_else(|e| panic!("read {}: {e}", registry.display()));
    let sources = parse_sources(&text).unwrap_or_else(|e| panic!("{}: {e}", registry.display()));
    assert!(
        !sources.is_empty(),
        "{} registers no external corpus; register sources there, then {FETCH_HINT}",
        registry.display()
    );

    let cache = external.join(".cache");
    let workdir = tempfile::tempdir().expect("create temp dir");
    let mut problems = Vec::new();
    for source in &sources {
        let file = cache.join(&source.name);
        let Ok(bytes) = fs::read(&file) else {
            problems.push(format!("{}: not downloaded; {FETCH_HINT}", file.display()));
            continue;
        };
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if actual != source.sha256 {
            problems.push(format!(
                "{}: sha256 {actual} does not match the registered {}; {FETCH_HINT}",
                file.display(),
                source.sha256
            ));
            continue;
        }
        let license = cache.join(format!("{}.LICENSE", source.name));
        if !license.is_file() {
            problems.push(format!("{}: missing; {FETCH_HINT}", license.display()));
        }
        problems.extend(inspect_problem(&file, workdir.path()));
    }
    assert!(
        problems.is_empty(),
        "{} external corpus problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn sources_parser_reads_rows_and_rejects_malformed_ones() {
    let sha = "0123456789abcdef".repeat(4);
    let row = |name: &str, sha256: &str| {
        format!("{name}\thttps://example.org/{name}\t{sha256}\tGPL-3.0-or-later\thttps://example.org/LICENSE")
    };
    assert_eq!(
        parse_sources(&format!("{SOURCES_HEADER}\n")),
        Ok(Vec::new())
    );
    assert_eq!(
        parse_sources(&format!("{SOURCES_HEADER}\n{}\n", row("board.zip", &sha))),
        Ok(vec![Source {
            name: "board.zip".to_owned(),
            sha256: sha.clone(),
        }])
    );

    for (text, error) in [
        (String::new(), "line 1 must be the header"),
        (
            format!("{SOURCES_HEADER}\r\n"),
            "must use LF line endings only",
        ),
        (
            format!("{SOURCES_HEADER}\nboard.zip\thttps://example.org/b\t{sha}\n"),
            "line 2: expected 5 tab-separated fields, found 3",
        ),
        (
            format!(
                "{SOURCES_HEADER}\n{}\n",
                row("board.zip", &sha.to_uppercase())
            ),
            "line 2: sha256",
        ),
        (
            format!("{SOURCES_HEADER}\n{}\n", row("../board.zip", &sha)),
            "line 2: name \"../board.zip\"",
        ),
        (
            format!("{SOURCES_HEADER}\n{}\n", row("", &sha)),
            "line 2: empty field",
        ),
    ] {
        let result = parse_sources(&text);
        assert!(
            result.as_ref().is_err_and(|e| e.contains(error)),
            "{text:?}: expected an error containing {error:?}, got {result:?}"
        );
    }
}

/// 解析 sources.tsv：表头固定、只用 LF；每行 5 个非空的 TAB 分隔字段，name 只含 [A-Za-z0-9._-] 且以
/// 字母或数字开头（与 fetch-external.sh 一致），sha256 为 64 位小写十六进制
fn parse_sources(text: &str) -> Result<Vec<Source>, String> {
    if text.contains('\r') {
        return Err("must use LF line endings only".to_owned());
    }
    let mut lines = text.lines();
    if lines.next() != Some(SOURCES_HEADER) {
        return Err(format!("line 1 must be the header {SOURCES_HEADER:?}"));
    }
    lines
        .enumerate()
        .map(|(index, line)| {
            let n = index + 2;
            let fields: Vec<&str> = line.split('\t').collect();
            let &[name, _url, sha256, _spdx, _license_url] = fields.as_slice() else {
                return Err(format!(
                    "line {n}: expected 5 tab-separated fields, found {}",
                    fields.len()
                ));
            };
            if fields.iter().any(|field| field.is_empty()) {
                return Err(format!("line {n}: empty field"));
            }
            let name_ok = name.starts_with(|c: char| c.is_ascii_alphanumeric())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
            if !name_ok {
                return Err(format!(
                    "line {n}: name {name:?} must match [A-Za-z0-9][A-Za-z0-9._-]*"
                ));
            }
            let sha_ok = sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if !sha_ok {
                return Err(format!(
                    "line {n}: sha256 {sha256:?} is not 64 lowercase hex digits"
                ));
            }
            Ok(Source {
                name: name.to_owned(),
                sha256: sha256.to_owned(),
            })
        })
        .collect()
}

/// 以封闭环境运行 `copperlens inspect <file> --json`（清除 COPPERLENS_* 变量、stdin 置空、工作目录为
/// 临时目录）；退出码 ∈ {0, 1} 且 stdout 为合法 JSON 时返回 None
fn inspect_problem(file: &Path, workdir: &Path) -> Option<String> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_copperlens"));
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(&key);
        }
    }
    let output = cmd
        .arg("inspect")
        .arg(file)
        .arg("--json")
        .current_dir(workdir)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("spawn copperlens: {e}"));
    let label = format!("copperlens inspect {} --json", file.display());
    if !matches!(output.status.code(), Some(0 | 1)) {
        return Some(format!(
            "{label}: exit status {:?}, expected 0 or 1 (101 = panic)\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .err()
        .map(|e| format!("{label}: stdout is not valid JSON ({e})"))
}

/// 仓库根目录（CARGO_MANIFEST_DIR 为 <仓库>/crates/copperlens）
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root")
        .to_path_buf()
}
