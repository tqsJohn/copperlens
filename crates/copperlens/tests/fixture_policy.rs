//! fixture 许可清单与 PII 门禁（D8 / D13，PITFALLS J5 / L1 / L5）：随 cargo test 在三平台运行。
//!
//! - set 目录为 fixtures/<类别>/<名称>/，类别 ∈ generated、handwritten、kicad-frozen、vendored；
//!   fixtures/README.md 与 fixtures/external/ 不在检查范围内
//! - 每个 set 一个 MANIFEST.tsv：表头固定，每行 6 列（TAB 分隔、只用 LF），origin 必须等于类别，
//!   license ∈ 白名单，sha256 为 64 位小写十六进制；set 下每个文件（根目录的 MANIFEST.tsv 与 NOTICE 除外）
//!   恰好登记一次，登记的文件必须存在且 sha256 一致；CC-BY-* 条目要求同 set 的 NOTICE 含该路径
//! - PII 扫描（字节级，覆盖 set 内全部文件，含 MANIFEST.tsv 与 NOTICE）：邮箱、TJ.B_Owner、C:/Users/、
//!   C:\Users\、/home/、/Users/、Layout Name:；CreationDate 之后的值只允许冻结值 2000-01-01T00:00:00
//! - COPPERLENS_FIXTURE_SETS=<set>[,<set>…]（相对 fixtures/，如 handwritten/negative）：只检查列出的 set，
//!   列出的 set 不存在即失败；未设置时检查全部 set，并要求 fixtures/ 下没有 set 之外的文件

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const CATEGORIES: [&str; 4] = ["generated", "handwritten", "kicad-frozen", "vendored"];
const LICENSES: [&str; 6] = [
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "CC0-1.0",
    "CC-BY-3.0",
    "CC-BY-4.0",
];
const MANIFEST: &str = "MANIFEST.tsv";
const NOTICE: &str = "NOTICE";
const MANIFEST_HEADER: &str = "path\torigin\tlicense\tsha256\tgenerator\tnotes";
/// 禁止出现的字面量（PITFALLS J5 / L5）
const PII_LITERALS: [&str; 6] = [
    "TJ.B_Owner",
    "C:/Users/",
    "C:\\Users\\",
    "/home/",
    "/Users/",
    "Layout Name:",
];
const CREATION_DATE: &[u8] = b"CreationDate";
const FROZEN_DATE: &[u8] = b"2000-01-01T00:00:00";

#[test]
fn fixtures_are_registered_licensed_and_pii_free() {
    let filter = std::env::var("COPPERLENS_FIXTURE_SETS").unwrap_or_default();
    let (sets, problems) = check_fixtures(&fixtures_dir(), &filter);
    eprintln!(
        "fixture_policy checked {} set(s): {}",
        sets.len(),
        sets.join(", ")
    );
    assert!(
        problems.is_empty(),
        "{} fixture policy problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn pii_scanner_flags_each_rule_and_spares_lookalikes() {
    let rules = |bytes: &[u8]| -> Vec<&'static str> {
        scan_pii(bytes).into_iter().map(|hit| hit.rule).collect()
    };
    assert_eq!(rules(b"contact: someone@example.org"), ["email"]);
    assert_eq!(rules(b"%TJ.B_Owner,someone*%"), ["TJ.B_Owner"]);
    assert_eq!(rules(b"C:\\Users\\x"), ["C:\\Users\\"]);
    assert_eq!(rules(b"C:/Users/x"), ["C:/Users/", "/Users/"]);
    assert_eq!(rules(b"/Users/x"), ["/Users/"]);
    assert_eq!(rules(b"/home/x"), ["/home/"]);
    assert_eq!(rules(b"Layout Name: board"), ["Layout Name:"]);
    assert_eq!(
        rules(b"%TF.CreationDate,2026-12-16T10:00:00+08:00*%"),
        ["CreationDate"]
    );
    assert_eq!(rules(b"trailing CreationDate"), ["CreationDate"]);

    for clean in [
        &b"net@1"[..],
        b"a@b.c",
        b"@example.org",
        b"G04 #@! TF.FileFunction,Copper,L1,Top*",
        b"; #@! TF.CreationDate,2000-01-01T00:00:00+00:00",
        b"%TF.CreationDate,2000-01-01T00:00:00+00:00*%",
        b"\"CreationDate\": \"2000-01-01T00:00:00+00:00\"",
        b"C:\\Program Files\\x",
    ] {
        assert_eq!(
            rules(clean),
            Vec::<&str>::new(),
            "{}",
            String::from_utf8_lossy(clean)
        );
    }
    assert_eq!(
        scan_pii(b"x\nmail: a.b@c-d.io"),
        [PiiHit {
            offset: 11,
            rule: "email"
        }]
    );
}

#[test]
fn manifest_errors_missing_column_license_and_sha256() {
    let file: &[u8] = b"G04 sample*\nM02*\n";
    let sha = sha256_hex(file);
    let check = |manifest: String| {
        check_set_contents(
            "handwritten/sample",
            &contents(&manifest, &[("a.gbr", file)], None),
        )
    };

    assert_eq!(
        check(manifest_text(&[format!(
            "a.gbr\thandwritten\tMIT\t{sha}\t-\tok"
        )])),
        Vec::<String>::new()
    );
    assert_has(
        &check(manifest_text(&[format!(
            "a.gbr\thandwritten\tMIT\t{sha}\t-"
        )])),
        "line 2: expected 6 tab-separated columns, found 5",
    );
    assert_has(
        &check(manifest_text(&[format!(
            "a.gbr\thandwritten\tGPL-3.0-only\t{sha}\t-\tcopyleft"
        )])),
        "line 2: license \"GPL-3.0-only\" is not in the whitelist",
    );
    let other = sha256_hex(b"other");
    assert_has(
        &check(manifest_text(&[format!(
            "a.gbr\thandwritten\tMIT\t{other}\t-\tstale"
        )])),
        "a.gbr: sha256 does not match",
    );
    assert_has(
        &check(format!(
            "{MANIFEST_HEADER}\r\na.gbr\thandwritten\tMIT\t{sha}\t-\tcrlf\r\n"
        )),
        "LF line endings only",
    );
    assert_has(
        &check(format!(
            "path\torigin\tlicense\na.gbr\thandwritten\tMIT\t{sha}\t-\tx\n"
        )),
        "line 1 must be the header",
    );
}

#[test]
fn files_and_manifest_rows_must_match_one_to_one() {
    let file: &[u8] = b"G04 sample*\nM02*\n";
    let sha = sha256_hex(file);
    let row = |path: &str, origin: &str| format!("{path}\t{origin}\tMIT\t{sha}\t-\tx");
    let check = |rows: &[String], files: &[(&str, &[u8])]| {
        check_set_contents(
            "handwritten/sample",
            &contents(&manifest_text(rows), files, None),
        )
    };

    assert_has(
        &check(
            &[row("a.gbr", "handwritten")],
            &[("a.gbr", file), ("sub/b.gbr", file)],
        ),
        "fixtures/handwritten/sample/sub/b.gbr: not registered in MANIFEST.tsv",
    );
    assert_has(
        &check(
            &[row("a.gbr", "handwritten"), row("gone.gbr", "handwritten")],
            &[("a.gbr", file)],
        ),
        "gone.gbr: listed in MANIFEST.tsv but missing",
    );
    assert_has(
        &check(
            &[row("a.gbr", "handwritten"), row("a.gbr", "handwritten")],
            &[("a.gbr", file)],
        ),
        "line 3: duplicate path a.gbr",
    );
    assert_has(
        &check(&[row("a.gbr", "generated")], &[("a.gbr", file)]),
        "origin generated does not match the set category handwritten",
    );
    let bad_paths = check(
        &[
            row("../a.gbr", "handwritten"),
            row("sub\\a.gbr", "handwritten"),
        ],
        &[],
    );
    assert_has(&bad_paths, "line 2: path \"../a.gbr\"");
    assert_has(&bad_paths, "line 3: path \"sub\\\\a.gbr\"");

    let no_manifest = check_set_contents("handwritten/sample", &SetContents::default());
    assert_has(
        &no_manifest,
        "fixtures/handwritten/sample: missing MANIFEST.tsv",
    );

    let leaked: &[u8] = b"G04 by someone@example.org*\n";
    let pii = check(
        &[format!(
            "a.gbr\thandwritten\tMIT\t{}\t-\tx",
            sha256_hex(leaked)
        )],
        &[("a.gbr", leaked)],
    );
    assert_eq!(
        pii,
        ["fixtures/handwritten/sample/a.gbr: PII rule email matched at byte 14"]
    );
}

#[test]
fn cc_by_requires_notice_entry() {
    let file: &[u8] = b"G04 sample*\nM02*\n";
    let manifest = manifest_text(&[format!(
        "a.gbr\tvendored\tCC-BY-4.0\t{}\t-\tattributed sample",
        sha256_hex(file)
    )]);
    let check = |notice: Option<&[u8]>| {
        check_set_contents(
            "vendored/sample",
            &contents(&manifest, &[("a.gbr", file)], notice),
        )
    };
    assert_eq!(
        check(None),
        ["fixtures/vendored/sample/a.gbr: CC-BY-4.0 requires an attribution entry for this path in fixtures/vendored/sample/NOTICE"]
    );
    assert_has(
        &check(Some(b"b.gbr: other author\n".as_slice())),
        "requires an attribution entry",
    );
    assert_eq!(
        check(Some(b"a.gbr: sample author, CC-BY-4.0\n".as_slice())),
        Vec::<String>::new()
    );
}

#[test]
fn set_filter_checks_only_listed_sets_and_rejects_missing_ones() {
    assert_eq!(selected_sets(""), None);
    assert_eq!(selected_sets(" , "), None);
    assert_eq!(
        selected_sets(" handwritten/negative , generated/gerber/ ,"),
        Some(vec![
            "handwritten/negative".to_owned(),
            "generated/gerber".to_owned()
        ])
    );

    let tmp = tempfile::tempdir().expect("create temp dir");
    let root = tmp.path();
    let file: &[u8] = b"G04 sample*\nM02*\n";
    let good_manifest = manifest_text(&[format!(
        "a.gbr\thandwritten\tMIT\t{}\t-\tregistered",
        sha256_hex(file)
    )]);
    write_file(root, "handwritten/good/MANIFEST.tsv", &good_manifest);
    write_file(root, "handwritten/good/a.gbr", file);
    write_file(root, "handwritten/bad/MANIFEST.tsv", manifest_text(&[]));
    write_file(root, "handwritten/bad/stray.gbr", file);
    write_file(root, "README.md", b"conventions\n");
    write_file(root, "external/sources.tsv", b"ignored\n");

    let (sets, problems) = check_fixtures(root, "handwritten/good");
    assert_eq!(sets, ["handwritten/good"]);
    assert_eq!(problems, Vec::<String>::new());

    let (_, problems) = check_fixtures(root, "handwritten/bad");
    assert_has(
        &problems,
        "fixtures/handwritten/bad/stray.gbr: not registered",
    );

    let (sets, problems) = check_fixtures(root, "handwritten/good,handwritten/does-not-exist");
    assert_eq!(sets, ["handwritten/good"]);
    assert_has(
        &problems,
        "fixtures/handwritten/does-not-exist does not exist",
    );

    let (sets, problems) = check_fixtures(root, "external,other/x,handwritten/../good");
    assert!(sets.is_empty());
    assert_eq!(problems.len(), 3, "{problems:?}");

    let (sets, problems) = check_fixtures(root, "");
    assert_eq!(sets, ["handwritten/bad", "handwritten/good"]);
    assert_eq!(problems.len(), 1, "{problems:?}");

    write_file(root, "stray.txt", b"x\n");
    write_file(root, "handwritten/loose.gbr", file);
    let (_, problems) = check_fixtures(root, "");
    assert_has(&problems, "fixtures/stray.txt: unexpected entry");
    assert_has(
        &problems,
        "fixtures/handwritten/loose.gbr: only set directories",
    );
    let (_, problems) = check_fixtures(root, "handwritten/good");
    assert_eq!(
        problems,
        Vec::<String>::new(),
        "global checks are skipped when filtering"
    );
}

/// 一个 set 的内容
#[derive(Default)]
struct SetContents {
    manifest: Option<Vec<u8>>,
    notice: Option<Vec<u8>>,
    /// 相对 set 目录的路径（/ 分隔）→ 内容；不含根目录的 MANIFEST.tsv 与 NOTICE
    files: BTreeMap<String, Vec<u8>>,
}

/// MANIFEST.tsv 的一行（generator 与 notes 只做格式检查）
struct Row {
    path: String,
    origin: String,
    license: String,
    sha256: String,
}

#[derive(Debug, PartialEq, Eq)]
struct PiiHit {
    offset: usize,
    rule: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Dir,
    /// 符号链接等非普通文件
    Other,
}

/// 检查 fixtures/；返回 (检查过的 set, 问题列表)
fn check_fixtures(root: &Path, filter: &str) -> (Vec<String>, Vec<String>) {
    let mut problems = Vec::new();
    let sets = match selected_sets(filter) {
        Some(listed) => {
            let mut sets = Vec::new();
            for set in listed {
                match listed_set_problem(root, &set) {
                    Some(problem) => problems.push(problem),
                    None => sets.push(set),
                }
            }
            sets
        }
        None => discover_sets(root, &mut problems),
    };
    for set in &sets {
        let contents = read_set(root, set, &mut problems);
        problems.extend(check_set_contents(set, &contents));
    }
    (sets, problems)
}

/// COPPERLENS_FIXTURE_SETS：逗号分隔，去掉空白、空项与末尾的 /；没有任何项时为 None（检查全部 set）
fn selected_sets(filter: &str) -> Option<Vec<String>> {
    let sets: Vec<String> = filter
        .split(',')
        .map(|item| item.trim().trim_end_matches('/'))
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect();
    (!sets.is_empty()).then_some(sets)
}

fn listed_set_problem(root: &Path, set: &str) -> Option<String> {
    let well_formed = set.split_once('/').is_some_and(|(category, name)| {
        CATEGORIES.contains(&category) && is_relative_path(name) && !name.contains('/')
    });
    if !well_formed {
        Some(format!(
            "COPPERLENS_FIXTURE_SETS: {set:?} is not <category>/<name> with a category in {CATEGORIES:?}"
        ))
    } else if !root.join(set).is_dir() {
        Some(format!(
            "COPPERLENS_FIXTURE_SETS: fixtures/{set} does not exist"
        ))
    } else {
        None
    }
}

/// 遍历 fixtures/：顶层只允许 README.md、external/ 与类别目录，类别目录下只允许 set 目录
fn discover_sets(root: &Path, problems: &mut Vec<String>) -> Vec<String> {
    let mut sets = Vec::new();
    for (name, kind, path) in dir_entries(root) {
        match (name.as_str(), kind) {
            ("README.md", Kind::File) | ("external", Kind::Dir) => {}
            (category, Kind::Dir) if CATEGORIES.contains(&category) => {
                for (set, kind, _) in dir_entries(&path) {
                    if kind == Kind::Dir {
                        sets.push(format!("{category}/{set}"));
                    } else {
                        problems.push(format!(
                            "fixtures/{category}/{set}: only set directories may sit in a category directory"
                        ));
                    }
                }
            }
            _ => problems.push(format!(
                "fixtures/{name}: unexpected entry (allowed: README.md, external/ and {CATEGORIES:?})"
            )),
        }
    }
    if sets.is_empty() {
        problems.push("fixtures/: no fixture set found".to_owned());
    }
    sets
}

/// 读取 set 目录：根目录的 MANIFEST.tsv 与 NOTICE 单独存放，其余文件递归收集；非普通文件记为问题
fn read_set(root: &Path, set: &str, problems: &mut Vec<String>) -> SetContents {
    let mut contents = SetContents::default();
    let mut pending = vec![(root.join(set), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for (name, kind, path) in dir_entries(&dir) {
            let rel = format!("{prefix}{name}");
            match kind {
                Kind::Dir => pending.push((path, format!("{rel}/"))),
                Kind::File => {
                    let bytes =
                        fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
                    match rel.as_str() {
                        MANIFEST => contents.manifest = Some(bytes),
                        NOTICE => contents.notice = Some(bytes),
                        _ => {
                            contents.files.insert(rel, bytes);
                        }
                    }
                }
                Kind::Other => problems.push(format!(
                    "fixtures/{set}/{rel}: not a regular file (symlinks are not allowed)"
                )),
            }
        }
    }
    contents
}

/// 目录项按名称排序；类型不跟随符号链接
fn dir_entries(dir: &Path) -> Vec<(String, Kind, PathBuf)> {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    let mut out: Vec<(String, Kind, PathBuf)> = entries
        .map(|entry| {
            let entry = entry.unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
            let file_type = entry
                .file_type()
                .unwrap_or_else(|e| panic!("stat {}: {e}", entry.path().display()));
            let kind = if file_type.is_dir() {
                Kind::Dir
            } else if file_type.is_file() {
                Kind::File
            } else {
                Kind::Other
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, kind, entry.path())
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// 检查一个 set 的内容（纯函数；单元测试直接构造内存样本）
fn check_set_contents(set: &str, contents: &SetContents) -> Vec<String> {
    let mut problems = Vec::new();
    let category = set.split_once('/').map_or(set, |(category, _)| category);
    let rows = match &contents.manifest {
        Some(bytes) => {
            let (rows, errors) = parse_manifest(bytes);
            problems.extend(
                errors
                    .into_iter()
                    .map(|error| format!("fixtures/{set}/{MANIFEST}: {error}")),
            );
            rows
        }
        None => {
            problems.push(format!("fixtures/{set}: missing {MANIFEST}"));
            Vec::new()
        }
    };

    for row in &rows {
        let location = format!("fixtures/{set}/{}", row.path);
        if row.origin != category {
            problems.push(format!(
                "{location}: origin {} does not match the set category {category}",
                row.origin
            ));
        }
        let attributed = contents
            .notice
            .as_deref()
            .is_some_and(|notice| !find_all(notice, row.path.as_bytes()).is_empty());
        if row.license.starts_with("CC-BY-") && !attributed {
            problems.push(format!(
                "{location}: {} requires an attribution entry for this path in fixtures/{set}/{NOTICE}",
                row.license
            ));
        }
        match contents.files.get(&row.path) {
            None => problems.push(format!("{location}: listed in {MANIFEST} but missing")),
            Some(bytes) => {
                let actual = sha256_hex(bytes);
                if actual != row.sha256 {
                    problems.push(format!(
                        "{location}: sha256 does not match {MANIFEST} (file {actual}, listed {})",
                        row.sha256
                    ));
                }
            }
        }
    }
    let listed: BTreeSet<&str> = rows.iter().map(|row| row.path.as_str()).collect();
    for path in contents.files.keys() {
        if !listed.contains(path.as_str()) {
            problems.push(format!(
                "fixtures/{set}/{path}: not registered in {MANIFEST}"
            ));
        }
    }

    let scanned = contents
        .files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .chain(contents.manifest.as_deref().map(|bytes| (MANIFEST, bytes)))
        .chain(contents.notice.as_deref().map(|bytes| (NOTICE, bytes)));
    for (path, bytes) in scanned {
        for hit in scan_pii(bytes) {
            problems.push(format!(
                "fixtures/{set}/{path}: PII rule {} matched at byte {}",
                hit.rule, hit.offset
            ));
        }
    }
    problems
}

/// 解析 MANIFEST.tsv：返回可用于登记核对的行（路径合法且不重复）与错误说明（表头为第 1 行）
fn parse_manifest(bytes: &[u8]) -> (Vec<Row>, Vec<String>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (Vec::new(), vec!["not valid UTF-8".to_owned()]);
    };
    let mut errors = Vec::new();
    if text.contains('\r') {
        errors.push("must use LF line endings only".to_owned());
    }
    if !text.ends_with('\n') {
        errors.push("must end with a newline".to_owned());
    }
    let mut lines = text.lines();
    let header = lines.next();
    if header != Some(MANIFEST_HEADER) {
        errors.push(format!(
            "line 1 must be the header {MANIFEST_HEADER:?}, found {header:?}"
        ));
    }

    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, line) in lines.enumerate() {
        let n = index + 2;
        let fields: Vec<&str> = line.split('\t').collect();
        let &[path, origin, license, sha256, generator, _notes] = fields.as_slice() else {
            errors.push(format!(
                "line {n}: expected 6 tab-separated columns, found {}",
                fields.len()
            ));
            continue;
        };
        if !CATEGORIES.contains(&origin) {
            errors.push(format!(
                "line {n}: origin {origin:?} is not one of {CATEGORIES:?}"
            ));
        }
        if !LICENSES.contains(&license) {
            errors.push(format!(
                "line {n}: license {license:?} is not in the whitelist {LICENSES:?}"
            ));
        }
        if !is_sha256_hex(sha256) {
            errors.push(format!(
                "line {n}: sha256 {sha256:?} is not 64 lowercase hex digits"
            ));
        }
        if generator.is_empty() {
            errors.push(format!("line {n}: generator is empty"));
        }
        if !is_relative_path(path) || path == MANIFEST || path == NOTICE {
            errors.push(format!(
                "line {n}: path {path:?} must be a relative /-separated file path without . or .. segments, \
                 other than {MANIFEST} and {NOTICE}"
            ));
        } else if !seen.insert(path) {
            errors.push(format!("line {n}: duplicate path {path}"));
        } else {
            rows.push(Row {
                path: path.to_owned(),
                origin: origin.to_owned(),
                license: license.to_owned(),
                sha256: sha256.to_owned(),
            });
        }
    }
    (rows, errors)
}

/// 以 / 分隔的相对路径：非空，不以 / 开头，不含 \、空段、. 或 ..
fn is_relative_path(path: &str) -> bool {
    !path.contains('\\')
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 字节级 PII 扫描，结果按偏移排序
fn scan_pii(bytes: &[u8]) -> Vec<PiiHit> {
    let mut hits: Vec<PiiHit> = (0..bytes.len())
        .filter(|&at| bytes[at] == b'@' && is_email_at(bytes, at))
        .map(|offset| PiiHit {
            offset,
            rule: "email",
        })
        .collect();
    for rule in PII_LITERALS {
        hits.extend(
            find_all(bytes, rule.as_bytes())
                .into_iter()
                .map(|offset| PiiHit { offset, rule }),
        );
    }
    for offset in find_all(bytes, CREATION_DATE) {
        let rest = &bytes[offset + CREATION_DATE.len()..];
        let value = rest
            .iter()
            .position(|b| !matches!(b, b'"' | b':' | b',' | b'=' | b' ' | b'\t'))
            .map_or(&rest[rest.len()..], |start| &rest[start..]);
        if !value.starts_with(FROZEN_DATE) {
            hits.push(PiiHit {
                offset,
                rule: "CreationDate",
            });
        }
    }
    hits.sort_by_key(|hit| hit.offset);
    hits
}

/// 邮箱模式 [A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}（手写，不引入 regex）：@ 前紧挨至少一个
/// 本地部分字符；@ 后连续的域名字符中，第 2 个字符起有一个 . 且其后紧跟两个字母
fn is_email_at(bytes: &[u8], at: usize) -> bool {
    let is_local = |b: u8| b.is_ascii_alphanumeric() || b"._%+-".contains(&b);
    let is_domain = |b: u8| b.is_ascii_alphanumeric() || b == b'.' || b == b'-';
    if !at
        .checked_sub(1)
        .is_some_and(|before| is_local(bytes[before]))
    {
        return false;
    }
    let rest = &bytes[at + 1..];
    let domain = &rest[..rest.iter().take_while(|b| is_domain(**b)).count()];
    (1..domain.len()).any(|dot| {
        domain[dot] == b'.'
            && domain.get(dot + 1).is_some_and(u8::is_ascii_alphabetic)
            && domain.get(dot + 2).is_some_and(u8::is_ascii_alphabetic)
    })
}

fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    haystack
        .windows(needle.len())
        .enumerate()
        .filter(|(_, window)| *window == needle)
        .map(|(offset, _)| offset)
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// 仓库 fixtures/ 的绝对路径（CARGO_MANIFEST_DIR 为 <仓库>/crates/copperlens）
fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root")
        .join("fixtures")
}

// ---- 测试辅助

/// 表头 + 给定行的 MANIFEST.tsv 文本
fn manifest_text(rows: &[String]) -> String {
    let mut text = format!("{MANIFEST_HEADER}\n");
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    text
}

fn contents(manifest: &str, files: &[(&str, &[u8])], notice: Option<&[u8]>) -> SetContents {
    SetContents {
        manifest: Some(manifest.as_bytes().to_vec()),
        notice: notice.map(<[u8]>::to_vec),
        files: files
            .iter()
            .map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec()))
            .collect(),
    }
}

fn write_file(root: &Path, rel: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(rel);
    let parent = path.parent().expect("parent dir");
    fs::create_dir_all(parent).unwrap_or_else(|e| panic!("create {}: {e}", parent.display()));
    fs::write(&path, bytes).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

/// 断言问题列表中有一条包含 needle
fn assert_has(problems: &[String], needle: &str) {
    assert!(
        problems.iter().any(|problem| problem.contains(needle)),
        "expected a problem containing {needle:?}, got:\n{}",
        problems.join("\n")
    );
}
