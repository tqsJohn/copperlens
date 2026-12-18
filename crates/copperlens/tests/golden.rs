//! golden 确定性 harness：每个用例在 3 个新建的独立临时目录中各运行一次（RAYON_NUM_THREADS 依次为
//! 1、4、16），断言 stdout、退出码与 {tmp} 下输出文件逐字节一致，再与 tests/golden/expected/ 中已提交的
//! 期望比较。
//!
//! - 用例：tests/golden/cases/<id>.args，每行一个 argv 元素；{fixtures} 替换为仓库 fixtures/ 的绝对路径，
//!   {tmp} 替换为本次运行的临时目录（同时作为子进程的工作目录）
//! - 期望：expected/<id>.stdout（临时目录路径回写为 {tmp}）、expected/<id>.code，
//!   可选 expected/<id>.files（每行 "<相对路径> <sha256>"）
//! - COPPERLENS_GOLDEN_FILTER：逗号分隔的 id 前缀，以 ! 开头的项表示排除；过滤后没有用例即失败
//! - COPPERLENS_GOLDEN_SELF_ONLY：逗号分隔的 id 前缀；匹配的用例只断言 3 次运行一致，并向 stderr 输出
//!   GOLDEN-XPLAT 行（与 expected 的比较结果，供跨平台观察）
//! - COPPERLENS_BLESS=1：只重写被选中用例的 expected 文件
//!
//! 这些开关只由 harness 读取；子进程环境中的 COPPERLENS_* 一律清除。

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_copperlens");
const RAYON_THREADS: [&str; 3] = ["1", "4", "16"];

/// 一次运行中参与比较的结果
#[derive(Debug, PartialEq, Eq)]
struct RunOutput {
    /// 临时目录路径已回写为 {tmp}
    stdout: Vec<u8>,
    code: i32,
    /// {tmp} 下的输出文件：相对路径（/ 分隔）→ SHA-256
    files: BTreeMap<String, String>,
}

/// 与 expected 的比较结果；缺少 .stdout / .code 按不同处理
struct Comparison {
    stdout: bool,
    code: bool,
    /// None：没有 expected/<id>.files，不比较输出文件
    files: Option<bool>,
}

#[test]
fn golden() {
    // 先读取 harness 自身的开关；子进程启动时再清除全部 COPPERLENS_*
    let filter = env_or_empty("COPPERLENS_GOLDEN_FILTER");
    let self_only_env = env_or_empty("COPPERLENS_GOLDEN_SELF_ONLY");
    let bless = env_or_empty("COPPERLENS_BLESS") == "1";

    let golden_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let ids = case_ids(&golden_dir.join("cases"));
    assert!(!ids.is_empty(), "no *.args case under tests/golden/cases");
    let selected = select(&ids, &filter);
    assert!(
        !selected.is_empty(),
        "COPPERLENS_GOLDEN_FILTER={filter:?} selects no case"
    );

    let self_only = prefixes(&self_only_env);
    let failures: Vec<String> = selected
        .into_iter()
        .filter_map(|id| check_case(&golden_dir, id, matches_any(id, &self_only), bless).err())
        .collect();
    assert!(
        failures.is_empty(),
        "{} golden case(s) failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn case_args_take_one_argv_per_line_and_fill_placeholders() {
    let case =
        "render\n{fixtures}/generated/packages/kicad-style\n--out\n{tmp}/board.png\n\n--json\n";
    assert_eq!(
        case_args(case, "/repo/fixtures", "/tmp/.tmpA"),
        [
            "render",
            "/repo/fixtures/generated/packages/kicad-style",
            "--out",
            "/tmp/.tmpA/board.png",
            "",
            "--json",
        ]
    );
}

#[test]
fn tmp_paths_in_stdout_are_written_back_as_placeholder() {
    // Windows：原样路径、\\?\ 规范化路径及其 JSON 转义形式
    let spellings = with_json_forms(vec![r"C:\T\.tmpA".to_owned(), r"\\?\C:\T\.tmpA".to_owned()]);
    let stdout = br#"{"out":"C:\\T\\.tmpA/a.png","dir":"\\\\?\\C:\\T\\.tmpA"} C:\T\.tmpA"#;
    assert_eq!(
        normalize_tmp(stdout, &spellings),
        br#"{"out":"{tmp}/a.png","dir":"{tmp}"} {tmp}"#
    );

    // macOS：规范化路径带 /private 前缀，包含原样路径，必须先替换
    let spellings = with_json_forms(vec![
        "/var/x/.tmpA".to_owned(),
        "/private/var/x/.tmpA".to_owned(),
    ]);
    assert_eq!(
        normalize_tmp(b"/private/var/x/.tmpA/o.png /var/x/.tmpA", &spellings),
        b"{tmp}/o.png {tmp}"
    );
}

fn env_or_empty(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// 逗号分隔的前缀列表，忽略空项
fn prefixes(list: &str) -> Vec<&str> {
    list.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect()
}

fn matches_any(id: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| id.starts_with(*p))
}

/// COPPERLENS_GOLDEN_FILTER：没有包含项时选中全部，否则只选匹配任一包含项的用例；
/// 匹配任一排除项（! 开头）的用例一律不选
fn select<'a>(ids: &'a [String], filter: &str) -> Vec<&'a str> {
    let items = prefixes(filter);
    let includes: Vec<&str> = items
        .iter()
        .copied()
        .filter(|p| !p.starts_with('!'))
        .collect();
    let excludes: Vec<&str> = items.iter().filter_map(|p| p.strip_prefix('!')).collect();
    ids.iter()
        .map(String::as_str)
        .filter(|id| includes.is_empty() || matches_any(id, &includes))
        .filter(|id| !matches_any(id, &excludes))
        .collect()
}

/// cases 目录下的 *.args 按文件名排序；用例 id = 文件名去掉 .args
fn case_ids(cases_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(cases_dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", cases_dir.display()))
        .map(|entry| {
            let name = entry.expect("read cases dir entry").file_name();
            name.into_string().expect("case file name is not UTF-8")
        })
        .collect();
    names.sort();
    names
        .iter()
        .filter_map(|name| name.strip_suffix(".args"))
        .map(str::to_owned)
        .collect()
}

/// 运行一个用例 3 次并核对；Err 为失败说明
fn check_case(golden_dir: &Path, id: &str, self_only: bool, bless: bool) -> Result<(), String> {
    let args_path = golden_dir.join("cases").join(format!("{id}.args"));
    let case = fs::read_to_string(&args_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", args_path.display()));
    let runs: Vec<RunOutput> = RAYON_THREADS
        .iter()
        .map(|threads| run_once(id, &case, threads))
        .collect();
    for (threads, run) in RAYON_THREADS.iter().zip(&runs).skip(1) {
        if *run != runs[0] {
            return Err(format!(
                "{id}: run with RAYON_NUM_THREADS={threads} differs from RAYON_NUM_THREADS={}\n\
                 --- first run\n{}--- this run\n{}",
                RAYON_THREADS[0],
                describe(&runs[0]),
                describe(run)
            ));
        }
    }

    let actual = &runs[0];
    let expected_dir = golden_dir.join("expected");
    if bless {
        bless_case(&expected_dir, id, actual);
        return Ok(());
    }
    let cmp = compare(&expected_dir, id, actual);
    if self_only {
        let line = format!(
            "GOLDEN-XPLAT {id} stdout={} code={} files={}\n",
            same(cmp.stdout),
            same(cmp.code),
            cmp.files.map_or("none", same)
        );
        // 整行一次写出，避免与 libtest 的并发输出交错
        eprint!("{line}");
        return Ok(());
    }

    let mut problems = Vec::new();
    if !cmp.stdout {
        problems.push(format!(
            "stdout does not match expected/{id}.stdout; actual stdout:\n{}",
            String::from_utf8_lossy(&actual.stdout)
        ));
    }
    if !cmp.code {
        problems.push(format!(
            "exit code {} does not match expected/{id}.code",
            actual.code
        ));
    }
    if cmp.files == Some(false) {
        problems.push(format!(
            "output files do not match expected/{id}.files; actual:\n{}",
            files_listing(&actual.files)
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{id}: {}\n(review the change, then re-bless with COPPERLENS_BLESS=1)",
            problems.join("\n")
        ))
    }
}

/// 在新建的临时目录中运行一次（该目录同时作为工作目录）；子进程清除全部 COPPERLENS_*
fn run_once(id: &str, case: &str, rayon_threads: &str) -> RunOutput {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let tmp_path = tmp.path().to_str().expect("temp dir path is not UTF-8");
    let mut cmd = Command::new(BIN);
    cmd.args(case_args(case, &fixtures_dir(), tmp_path))
        .current_dir(tmp.path())
        .stdin(Stdio::null())
        .env("RAYON_NUM_THREADS", rayon_threads);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(key);
        }
    }
    let output = cmd
        .output()
        .unwrap_or_else(|e| panic!("{id}: spawn {BIN}: {e}"));
    let code = output.status.code().unwrap_or_else(|| {
        panic!(
            "{id}: {BIN} was terminated by a signal (RAYON_NUM_THREADS={rayon_threads}); stderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    RunOutput {
        stdout: normalize_tmp(&output.stdout, &tmp_spellings(tmp.path())),
        code,
        files: hash_files(tmp.path()),
    }
}

/// 每行一个 argv 元素；{fixtures} 与 {tmp} 替换为绝对路径
fn case_args(case: &str, fixtures: &str, tmp: &str) -> Vec<String> {
    case.lines()
        .map(|line| line.replace("{fixtures}", fixtures).replace("{tmp}", tmp))
        .collect()
}

/// 仓库 fixtures/ 的绝对路径（CARGO_MANIFEST_DIR 为 <仓库>/crates/copperlens）
fn fixtures_dir() -> String {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root");
    let fixtures = repo.join("fixtures");
    fixtures
        .to_str()
        .expect("fixtures path is not UTF-8")
        .to_owned()
}

/// 临时目录在 stdout 中可能出现的写法：原样路径与规范化路径（macOS 带 /private 前缀，
/// Windows 带 \\?\ 前缀），以及去掉 \\?\ 前缀的形式
fn tmp_spellings(tmp: &Path) -> Vec<String> {
    let canonical = fs::canonicalize(tmp).expect("canonicalize temp dir");
    let canonical = canonical.to_str().expect("temp dir path is not UTF-8");
    let mut paths = vec![
        tmp.to_str().expect("temp dir path is not UTF-8").to_owned(),
        canonical.to_owned(),
    ];
    if let Some(plain) = canonical.strip_prefix(r"\\?\") {
        paths.push(plain.to_owned());
    }
    with_json_forms(paths)
}

/// 补上 JSON 转义形式，去重并按长度降序排列：较长的写法可能包含较短的写法，必须先替换
fn with_json_forms(paths: Vec<String>) -> Vec<String> {
    let escaped: Vec<String> = paths
        .iter()
        .map(|path| {
            let quoted = serde_json::to_string(path).expect("serialize path as JSON string");
            quoted[1..quoted.len() - 1].to_owned()
        })
        .collect();
    let mut forms: Vec<String> = paths.into_iter().chain(escaped).collect();
    forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    forms.dedup();
    forms
}

/// 把 stdout 中临时目录的各种写法回写为 {tmp}
fn normalize_tmp(stdout: &[u8], spellings: &[String]) -> Vec<u8> {
    spellings.iter().fold(stdout.to_vec(), |text, spelling| {
        replace_bytes(&text, spelling.as_bytes(), b"{tmp}")
    })
}

fn replace_bytes(haystack: &[u8], needle: &[u8], replacement: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(haystack.len());
    let mut rest = haystack;
    while let Some(pos) = rest.windows(needle.len()).position(|w| w == needle) {
        out.extend_from_slice(&rest[..pos]);
        out.extend_from_slice(replacement);
        rest = &rest[pos + needle.len()..];
    }
    out.extend_from_slice(rest);
    out
}

/// 临时目录下全部文件：相对路径（/ 分隔）→ SHA-256（小写十六进制）
fn hash_files(root: &Path) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = fs::read_dir(&dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
        for entry in entries {
            let path = entry.expect("read temp dir entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let rel: Vec<String> = path
                    .strip_prefix(root)
                    .expect("entry is under the temp dir")
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                let bytes =
                    fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
                files.insert(rel.join("/"), format!("{:x}", Sha256::digest(&bytes)));
            }
        }
    }
    files
}

fn compare(expected_dir: &Path, id: &str, actual: &RunOutput) -> Comparison {
    let read = |ext: &str| read_if_exists(&expected_dir.join(format!("{id}.{ext}")));
    Comparison {
        stdout: read("stdout").is_some_and(|expected| expected == actual.stdout),
        code: read("code").is_some_and(|expected| {
            String::from_utf8_lossy(&expected)
                .trim()
                .parse::<i32>()
                .ok()
                == Some(actual.code)
        }),
        files: read("files")
            .map(|expected| parse_listing(&String::from_utf8_lossy(&expected)) == actual.files),
    }
}

/// 重写一个用例的 expected 文件；没有输出文件时删除旧的 .files
fn bless_case(expected_dir: &Path, id: &str, actual: &RunOutput) {
    fs::create_dir_all(expected_dir)
        .unwrap_or_else(|e| panic!("create {}: {e}", expected_dir.display()));
    let path = |ext: &str| expected_dir.join(format!("{id}.{ext}"));
    let write = |ext: &str, contents: &[u8]| {
        let target = path(ext);
        fs::write(&target, contents).unwrap_or_else(|e| panic!("write {}: {e}", target.display()));
    };
    write("stdout", &actual.stdout);
    write("code", format!("{}\n", actual.code).as_bytes());
    if actual.files.is_empty() {
        let stale = path("files");
        if stale.exists() {
            fs::remove_file(&stale).unwrap_or_else(|e| panic!("remove {}: {e}", stale.display()));
        }
    } else {
        write("files", files_listing(&actual.files).as_bytes());
    }
}

fn read_if_exists(path: &Path) -> Option<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => panic!("read {}: {e}", path.display()),
    }
}

/// expected/<id>.files 的格式：每行 "<相对路径> <sha256>"
fn files_listing(files: &BTreeMap<String, String>) -> String {
    files
        .iter()
        .map(|(path, sha)| format!("{path} {sha}\n"))
        .collect()
}

fn parse_listing(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (path, sha) = line.rsplit_once(' ').unwrap_or((line, ""));
            (path.to_owned(), sha.to_owned())
        })
        .collect()
}

fn describe(run: &RunOutput) -> String {
    format!(
        "exit code {}\nfiles:\n{}stdout:\n{}\n",
        run.code,
        files_listing(&run.files),
        String::from_utf8_lossy(&run.stdout)
    )
}

fn same(equal: bool) -> &'static str {
    if equal {
        "same"
    } else {
        "differ"
    }
}
