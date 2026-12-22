//! L0 ingest 集成测试：路径规则、zip 安全、文件名编码、预算、去重、排序与确定性。所有者：TASK-008
//!
//! zip 用 zip::ZipWriter 在内存中构造。不安全名称、加密标志与非 UTF-8 名称先用等长占位名写出，
//! 再在字节中替换（本地文件头与中央目录两处名称，并同步修改两处的通用位标志）。

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipWriter};

use copperlens_engine::ingest::{
    ingest_paths, IngestError, IngestLimits, Ingested, DEFAULT_LIMITS,
};
use copperlens_model::error::ErrorCode;
use copperlens_model::source::{FormatKind, NameEncoding};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// 所有用例的结果都经过这里：path、archive_chain、诊断 span / 消息与错误消息不得是绝对路径，
/// 也不得含临时目录（tempfile 的 .tmp* 目录名）或仓库路径。
fn assert_no_host_path(text: &str) {
    assert!(!text.starts_with(['/', '\\']), "{text}");
    assert!(!text.contains(".tmp"), "{text}");
    assert!(!text.contains(env!("CARGO_MANIFEST_DIR")), "{text}");
}

fn ingest_with(inputs: &[PathBuf], limits: &IngestLimits) -> Ingested {
    let ingested = ingest_paths(inputs, limits).expect("ingest");
    for file in &ingested.files {
        assert_no_host_path(&file.path);
        file.archive_chain
            .iter()
            .for_each(|outer| assert_no_host_path(outer));
    }
    for diag in &ingested.diagnostics {
        assert_no_host_path(&diag.message);
        diag.spans
            .iter()
            .for_each(|span| assert_no_host_path(&span.path));
    }
    ingested
}

fn ingest(inputs: &[PathBuf]) -> Ingested {
    ingest_with(inputs, &DEFAULT_LIMITS)
}

fn ingest_err(inputs: &[PathBuf], limits: &IngestLimits) -> IngestError {
    match ingest_paths(inputs, limits) {
        Ok(ingested) => panic!("expected an IngestError, got {:?}", paths(&ingested)),
        Err(e) => {
            assert_no_host_path(&e.message);
            e
        }
    }
}

fn paths(ingested: &Ingested) -> Vec<&str> {
    ingested.files.iter().map(|f| f.path.as_str()).collect()
}

fn codes(ingested: &Ingested) -> Vec<&'static str> {
    ingested
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

/// 内容互不相同的最小 Gerber。
fn gerber(tag: &str) -> Vec<u8> {
    format!("G04 {tag}*\n%FSLAX46Y46*%\n%MOMM*%\nM02*\n").into_bytes()
}

fn options(method: CompressionMethod) -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(method)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644)
        .system(System::Unix)
}

fn zip_of(entries: &[(&str, &[u8])], method: CompressionMethod) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zip.start_file(*name, options(method))
            .expect("start zip entry");
        zip.write_all(bytes).expect("write zip entry");
    }
    zip.finish().expect("finish zip").into_inner()
}

fn write_file(dir: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(&path, bytes).expect("write file");
    path
}

/// 把 zip 中等长的占位名替换为 replacement（本地文件头与中央目录各一处），并把两处通用位标志
/// （本地头偏移 6、中央目录头偏移 8）置位 set、清除 clear。
fn patch_entry(zip: &mut [u8], placeholder: &[u8], replacement: &[u8], set: u16, clear: u16) {
    assert_eq!(
        placeholder.len(),
        replacement.len(),
        "names must keep their length"
    );
    let positions: Vec<usize> = (0..=zip.len() - placeholder.len())
        .filter(|&i| zip[i..].starts_with(placeholder))
        .collect();
    assert_eq!(
        positions.len(),
        2,
        "placeholder must name one local and one central header"
    );
    for pos in positions {
        let flags_at = if pos >= 30 && zip[pos - 30..].starts_with(b"PK\x03\x04") {
            pos - 30 + 6
        } else if pos >= 46 && zip[pos - 46..].starts_with(b"PK\x01\x02") {
            pos - 46 + 8
        } else {
            panic!("placeholder at byte {pos} is not a header file name");
        };
        zip[pos..pos + replacement.len()].copy_from_slice(replacement);
        let flags = u16::from_le_bytes([zip[flags_at], zip[flags_at + 1]]);
        zip[flags_at..flags_at + 2].copy_from_slice(&((flags | set) & !clear).to_le_bytes());
    }
}

/// 含一个成员（占位名替换为 name）的 zip，写到 dir/file_name。
fn zip_with_patched_name(dir: &Path, file_name: &str, name: &[u8], set: u16) -> PathBuf {
    let placeholder = vec![b'Q'; name.len()];
    let placeholder = String::from_utf8(placeholder).expect("ascii placeholder");
    let content = gerber("member");
    let mut zip = zip_of(
        &[(placeholder.as_str(), &content)],
        CompressionMethod::Stored,
    );
    patch_entry(&mut zip, placeholder.as_bytes(), name, set, 0);
    write_file(dir, file_name, &zip)
}

#[test]
fn kicad_style_zip_paths_and_formats() {
    let ingested = ingest(&[fixtures().join("generated/packages/kicad-style.zip")]);
    assert_eq!(
        paths(&ingested),
        [
            "kicad-style.zip!/board-B_Cu.gbr",
            "kicad-style.zip!/board-B_Mask.gbr",
            "kicad-style.zip!/board-Edge_Cuts.gbr",
            "kicad-style.zip!/board-F_Cu.gbr",
            "kicad-style.zip!/board-F_Mask.gbr",
            "kicad-style.zip!/board-F_Silkscreen.gbr",
            "kicad-style.zip!/board-NPTH.drl",
            "kicad-style.zip!/board-PTH.drl",
            "kicad-style.zip!/board-job.gbrjob",
        ]
    );
    assert!(
        ingested.diagnostics.is_empty(),
        "{:?}",
        ingested.diagnostics
    );
    let count = |kind| {
        ingested
            .files
            .iter()
            .filter(|f| f.format == Some(kind))
            .count()
    };
    assert_eq!(
        (
            count(FormatKind::Gerber),
            count(FormatKind::Excellon),
            count(FormatKind::GbrJob)
        ),
        (6, 2, 1)
    );
    for (i, file) in ingested.files.iter().enumerate() {
        assert_eq!(file.id.0, u32::try_from(i).expect("id"));
        assert_eq!(file.archive_chain, ["kicad-style.zip"]);
        assert_eq!(file.name_encoding, NameEncoding::Utf8Unflagged);
        let member = file
            .path
            .strip_prefix("kicad-style.zip!/")
            .expect("zip prefix");
        assert_eq!(file.raw_name, member.as_bytes());
        // 与目录中的同名文件逐字节相同
        let on_disk = fs::read(
            fixtures()
                .join("generated/packages/kicad-style")
                .join(member),
        )
        .expect("read fixture");
        assert_eq!(file.bytes, on_disk, "{}", file.path);
    }
}

#[test]
fn directory_input_paths() {
    let ingested = ingest(&[fixtures().join("generated/packages/altium-style")]);
    assert_eq!(
        paths(&ingested),
        [
            "altium-style/board.GBL",
            "altium-style/board.GBS",
            "altium-style/board.GKO",
            "altium-style/board.GTL",
            "altium-style/board.GTO",
            "altium-style/board.GTS",
            "altium-style/board.REP",
            "altium-style/board.TXT",
        ]
    );
    let rep = &ingested.files[6];
    assert_eq!(rep.format, None);
    assert_eq!(ingested.files[7].format, Some(FormatKind::Excellon));
    assert_eq!(codes(&ingested), ["ingest_unrecognized_file"]);
    let diag = &ingested.diagnostics[0];
    assert_eq!(diag.spans[0].path, "altium-style/board.REP");
    assert_eq!(
        (
            diag.spans[0].byte_start,
            diag.spans[0].line,
            diag.spans[0].col
        ),
        (0, 1, 1)
    );
    assert_eq!(
        diag.id.0,
        "ingest_unrecognized_file@altium-style/board.REP:0"
    );
    assert!(diag.affected_outputs.is_empty());
    for file in &ingested.files {
        assert_eq!(file.name_encoding, NameEncoding::FileSystem);
        assert!(file.archive_chain.is_empty());
        assert_eq!(file.raw_name, file.path.as_bytes());
    }

    // 子目录与 zip：zip 在目录里同样展开；basename 不存在的输入（以 ".." 结尾）直接用相对路径
    let tmp = TempDir::new().expect("tempdir");
    let pkg = tmp.path().join("pkg");
    write_file(&pkg, "sub/a.gbr", &gerber("a"));
    write_file(&pkg, "b.gbr", &gerber("b"));
    write_file(
        &pkg,
        "inner.zip",
        &zip_of(&[("c.gbr", &gerber("c"))], CompressionMethod::Deflated),
    );
    let ingested = ingest(std::slice::from_ref(&pkg));
    assert_eq!(
        paths(&ingested),
        ["pkg/b.gbr", "pkg/inner.zip!/c.gbr", "pkg/sub/a.gbr"]
    );
    assert_eq!(ingested.files[1].archive_chain, ["pkg/inner.zip"]);
    let unnamed = ingest(&[pkg.join("sub").join("..")]);
    assert_eq!(paths(&unnamed), ["b.gbr", "inner.zip!/c.gbr", "sub/a.gbr"]);
}

#[test]
fn paths_have_no_input_parent() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path().join("deep").join("parent");
    let file = write_file(&root, "top.gbr", &gerber("top"));
    let dir = root.join("dir");
    write_file(
        &dir,
        "nested/x.drl",
        b"M48\nMETRIC\nT1C0.3\n%\nT1\nX1Y1\nM30\n",
    );
    let zip = write_file(
        &root,
        "pkg.zip",
        &zip_of(&[("z/y.gbr", &gerber("y"))], CompressionMethod::Deflated),
    );
    let ingested = ingest(&[file, dir, zip]);
    assert_eq!(
        paths(&ingested),
        ["dir/nested/x.drl", "pkg.zip!/z/y.gbr", "top.gbr"]
    );
    let tmp_text = tmp.path().to_string_lossy().into_owned();
    for file in &ingested.files {
        for text in std::iter::once(&file.path).chain(&file.archive_chain) {
            assert!(!text.starts_with('/'), "{text}");
            assert!(!text.contains('\\'), "{text}");
            assert!(!text.contains(&tmp_text), "{text}");
            assert!(!text.contains("parent"), "{text}");
        }
    }

    // 仓库内 fixture 也一样：path 不含仓库路径
    let manifest = env!("CARGO_MANIFEST_DIR");
    let ingested = ingest(&[
        fixtures().join("generated/packages/eagle-style.zip"),
        fixtures().join("handwritten/gbrjob"),
    ]);
    assert!(ingested
        .files
        .iter()
        .all(|f| !f.path.contains(manifest) && !f.path.contains("fixtures")));
    assert!(ingested
        .diagnostics
        .iter()
        .all(|d| !d.message.contains(manifest)));

    // 错误消息同样不带输入的父目录
    let missing = ingest_err(&[root.join("missing.gbr")], &DEFAULT_LIMITS);
    assert_eq!(missing.code, ErrorCode::InputNotFound);
    assert!(
        missing.message.contains("missing.gbr"),
        "{}",
        missing.message
    );
    assert!(!missing.message.contains(&tmp_text), "{}", missing.message);
}

#[test]
fn duplicate_input_label_rejected() {
    let tmp = TempDir::new().expect("tempdir");
    let a = write_file(tmp.path(), "a/board.gbr", &gerber("a"));
    let b = write_file(tmp.path(), "b/board.gbr", &gerber("b"));
    let err = ingest_err(&[a.clone(), b], &DEFAULT_LIMITS);
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert!(err.message.contains("board.gbr"), "{}", err.message);
    // 同一路径给两次也是重复标签
    assert_eq!(
        ingest_err(&[a.clone(), a], &DEFAULT_LIMITS).code,
        ErrorCode::InvalidArgs
    );

    // 两个没有 basename 的输入（以 ".." 结尾）标签都为空，同样算重复
    let dir = tmp.path().join("c");
    write_file(&dir, "x.gbr", &gerber("dir"));
    fs::create_dir(dir.join("sub")).expect("create sub");
    let unnamed = dir.join("sub").join("..");
    let err = ingest_err(&[unnamed.clone(), unnamed.clone()], &DEFAULT_LIMITS);
    assert_eq!(err.code, ErrorCode::InvalidArgs);

    // 标签不同，但无标签目录展开后的 path 与文件输入相同 → input_unreadable
    let file = write_file(tmp.path(), "d/x.gbr", &gerber("file"));
    let err = ingest_err(&[unnamed, file], &DEFAULT_LIMITS);
    assert_eq!(err.code, ErrorCode::InputUnreadable);
    assert!(err.message.contains("\"x.gbr\""), "{}", err.message);
}

#[test]
fn zip_slip_parent_dir_is_fatal() {
    let tmp = TempDir::new().expect("tempdir");
    for name in [
        "../evil.gbr",
        "a/../../evil.gbr",
        "a/../b.gbr",
        "a\\..\\b.gbr",
    ] {
        let zip = zip_with_patched_name(tmp.path(), "slip.zip", name.as_bytes(), 0);
        let err = ingest_err(&[zip], &DEFAULT_LIMITS);
        assert_eq!(err.code, ErrorCode::InputUnreadable, "{name}");
        assert!(
            err.message.contains("unsafe zip member name"),
            "{}",
            err.message
        );
        assert!(err.message.contains("\"..\""), "{}", err.message);
    }
}

#[test]
fn zip_absolute_path_is_fatal() {
    let tmp = TempDir::new().expect("tempdir");
    for name in [
        "/abs.gbr",
        "\\abs.gbr",
        "C:/abs.gbr",
        "C:abs.gbr",
        "a\0b.gbr",
    ] {
        let zip = zip_with_patched_name(tmp.path(), "abs.zip", name.as_bytes(), 0);
        let err = ingest_err(&[zip], &DEFAULT_LIMITS);
        assert_eq!(err.code, ErrorCode::InputUnreadable, "{name:?}");
        assert!(
            err.message.contains("unsafe zip member name"),
            "{}",
            err.message
        );
    }
    // 对照：同样构造的安全名称可以读入
    let zip = zip_with_patched_name(tmp.path(), "ok.zip", b"ok/abs.gbr", 0);
    assert_eq!(paths(&ingest(&[zip])), ["ok.zip!/ok/abs.gbr"]);
}

#[test]
fn encrypted_entry_is_fatal() {
    let tmp = TempDir::new().expect("tempdir");
    // 通用位标志 bit 0：加密
    let zip = zip_with_patched_name(tmp.path(), "locked.zip", b"secret.gbr", 0x0001);
    let err = ingest_err(&[zip], &DEFAULT_LIMITS);
    assert_eq!(err.code, ErrorCode::InputUnreadable);
    assert!(err.message.contains("encrypted"), "{}", err.message);
    assert!(
        err.message.contains("locked.zip!/secret.gbr"),
        "{}",
        err.message
    );
}

#[test]
fn symlink_entry_skipped() {
    let tmp = TempDir::new().expect("tempdir");
    let board = gerber("board");
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("board.gbr", options(CompressionMethod::Deflated))
        .expect("start");
    zip.write_all(&board).expect("write");
    zip.add_symlink("link.gbr", "board.gbr", options(CompressionMethod::Stored))
        .expect("symlink");
    let bytes = zip.finish().expect("finish").into_inner();
    let path = write_file(tmp.path(), "links.zip", &bytes);

    let ingested = ingest(&[path]);
    assert_eq!(paths(&ingested), ["links.zip!/board.gbr"]);
    assert_eq!(codes(&ingested), ["ingest_symlink_skipped"]);
    assert_eq!(ingested.diagnostics[0].spans[0].path, "links.zip!/link.gbr");
    assert_eq!(
        ingested.diagnostics[0].severity,
        copperlens_model::diag::Severity::Warning
    );
}

/// 目录内的符号链接不跟随；顶层输入本身可以是符号链接（Windows 创建符号链接需要特权，只在 unix 上测）。
#[cfg(unix)]
#[test]
fn directory_symlink_skipped() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().expect("tempdir");
    let pkg = tmp.path().join("pkg");
    write_file(&pkg, "a.gbr", &gerber("a"));
    let outside = tmp.path().join("outside");
    write_file(&outside, "secret.gbr", &gerber("secret"));
    symlink(pkg.join("a.gbr"), pkg.join("link.gbr")).expect("file symlink");
    symlink(&outside, pkg.join("linked-dir")).expect("dir symlink");

    let ingested = ingest(std::slice::from_ref(&pkg));
    assert_eq!(paths(&ingested), ["pkg/a.gbr"]);
    assert_eq!(
        codes(&ingested),
        ["ingest_symlink_skipped", "ingest_symlink_skipped"]
    );
    let skipped: Vec<&str> = ingested
        .diagnostics
        .iter()
        .map(|d| d.spans[0].path.as_str())
        .collect();
    assert_eq!(skipped, ["pkg/link.gbr", "pkg/linked-dir"]);

    // 顶层输入是符号链接：跟随，标签取链接自己的名字
    let alias = tmp.path().join("alias");
    symlink(&pkg, &alias).expect("top-level symlink");
    let ingested = ingest(&[alias]);
    assert_eq!(paths(&ingested), ["alias/a.gbr"]);
}

#[test]
fn macosx_resource_fork_skipped() {
    let tmp = TempDir::new().expect("tempdir");
    let zip = write_file(
        tmp.path(),
        "mac.zip",
        &zip_of(
            &[
                ("__MACOSX/._board.gbr", b"\x00\x05\x16\x07fork".as_slice()),
                ("._other.gbr", b"\x00\x05\x16\x07fork2".as_slice()),
                ("board.gbr", &gerber("board")),
            ],
            CompressionMethod::Deflated,
        ),
    );
    let dir = tmp.path().join("dir");
    write_file(&dir, "._x.gbr", b"\x00\x05\x16\x07fork3");
    write_file(&dir, "x.gbr", &gerber("x"));

    let ingested = ingest(&[zip, dir]);
    assert_eq!(paths(&ingested), ["dir/x.gbr", "mac.zip!/board.gbr"]);
    assert_eq!(codes(&ingested), ["ingest_resource_fork_skipped"; 3]);
    let skipped: Vec<&str> = ingested
        .diagnostics
        .iter()
        .map(|d| d.spans[0].path.as_str())
        .collect();
    assert_eq!(
        skipped,
        [
            "dir/._x.gbr",
            "mac.zip!/._other.gbr",
            "mac.zip!/__MACOSX/._board.gbr"
        ]
    );
}

#[test]
fn cp437_name_preserved_raw() {
    let tmp = TempDir::new().expect("tempdir");
    // GBK 编码的“中文”+ .gbr，未置 UTF-8 标志
    let raw: &[u8] = b"\xD6\xD0\xCE\xC4.gbr";
    let zip = zip_with_patched_name(tmp.path(), "gbk.zip", raw, 0);
    let ingested = ingest(&[zip]);
    assert_eq!(ingested.files.len(), 1);
    let file = &ingested.files[0];
    assert_eq!(file.raw_name, raw);
    assert_eq!(file.name_encoding, NameEncoding::Cp437);
    assert_eq!(file.path, "gbk.zip!/╓╨╬─.gbr");
    assert_eq!(file.format, Some(FormatKind::Gerber));
    assert_eq!(codes(&ingested), ["ingest_name_encoding_guessed"]);
    let diag = &ingested.diagnostics[0];
    assert_eq!(diag.spans[0].path, file.path);
    assert!(diag.message.contains("d6d0cec4"), "{}", diag.message);
    assert!(diag.message.contains("CP437"), "{}", diag.message);

    // 合法 UTF-8 但未置 bit 11：按 UTF-8 解码并给出猜测诊断
    let name = "中文.gbr";
    let placeholder = "Q".repeat(name.len());
    let mut bytes = zip_of(
        &[(placeholder.as_str(), &gerber("utf8"))],
        CompressionMethod::Stored,
    );
    patch_entry(
        &mut bytes,
        placeholder.as_bytes(),
        name.as_bytes(),
        0,
        0x0800,
    );
    let ingested = ingest(&[write_file(tmp.path(), "unflagged.zip", &bytes)]);
    assert_eq!(paths(&ingested), ["unflagged.zip!/中文.gbr"]);
    assert_eq!(ingested.files[0].name_encoding, NameEncoding::Utf8Unflagged);
    assert_eq!(codes(&ingested), ["ingest_name_encoding_guessed"]);

    // ZipWriter 写非 ASCII 名称时自动置 bit 11：Utf8Flagged、无诊断
    let flagged = zip_of(&[(name, &gerber("flagged"))], CompressionMethod::Deflated);
    let ingested = ingest(&[write_file(tmp.path(), "flagged.zip", &flagged)]);
    assert_eq!(ingested.files[0].name_encoding, NameEncoding::Utf8Flagged);
    assert!(ingested.diagnostics.is_empty());
}

#[test]
fn nested_zip_depth_limit() {
    let tmp = TempDir::new().expect("tempdir");
    let inner = zip_of(&[("a.gbr", &gerber("a"))], CompressionMethod::Deflated);
    let middle = zip_of(&[("inner.zip", &inner)], CompressionMethod::Deflated);
    let outer = zip_of(&[("middle.zip", &middle)], CompressionMethod::Deflated);
    let middle_path = write_file(tmp.path(), "middle.zip", &middle);
    let outer_path = write_file(tmp.path(), "outer.zip", &outer);

    // 深度 2（顶层 zip 为 1）在默认预算内
    let ingested = ingest(std::slice::from_ref(&middle_path));
    assert_eq!(paths(&ingested), ["middle.zip!/inner.zip!/a.gbr"]);
    assert_eq!(
        ingested.files[0].archive_chain,
        ["middle.zip", "middle.zip!/inner.zip"]
    );
    assert_eq!(ingested.files[0].raw_name, b"a.gbr");

    // 深度 3 超限
    let err = ingest_err(&[outer_path], &DEFAULT_LIMITS);
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(
        err.message.contains("outer.zip!/middle.zip!/inner.zip"),
        "{}",
        err.message
    );
    assert!(err.message.contains("nesting depth 3"), "{}", err.message);

    let shallow = |max_zip_depth| IngestLimits {
        max_zip_depth,
        ..DEFAULT_LIMITS
    };
    assert_eq!(
        ingest_err(std::slice::from_ref(&middle_path), &shallow(1)).code,
        ErrorCode::ResourceLimit
    );
    assert_eq!(
        ingest_err(&[middle_path], &shallow(0)).code,
        ErrorCode::ResourceLimit
    );
}

#[test]
fn ratio_limit() {
    let tmp = TempDir::new().expect("tempdir");
    let zeros = vec![0u8; 1024 * 1024];
    let bomb = write_file(
        tmp.path(),
        "bomb.zip",
        &zip_of(&[("zeros.gbr", &zeros)], CompressionMethod::Deflated),
    );
    let err = ingest_err(&[bomb], &DEFAULT_LIMITS);
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(
        err.message.contains("bomb.zip!/zeros.gbr"),
        "{}",
        err.message
    );
    assert!(err.message.contains("ratio"), "{}", err.message);

    // Stored 成员不按压缩比检查
    let stored = write_file(
        tmp.path(),
        "stored.zip",
        &zip_of(&[("zeros.bin", &zeros)], CompressionMethod::Stored),
    );
    let ingested = ingest(&[stored]);
    assert_eq!(paths(&ingested), ["stored.zip!/zeros.bin"]);
    assert_eq!(ingested.files[0].bytes.len(), zeros.len());
    assert_eq!(codes(&ingested), ["ingest_unrecognized_file"]);
}

#[test]
fn total_bytes_limit() {
    let limits = IngestLimits {
        max_total_bytes: 1_000,
        ..DEFAULT_LIMITS
    };
    let tmp = TempDir::new().expect("tempdir");
    let one = write_file(tmp.path(), "one/a.gbr", &[b'a'; 600]);
    assert_eq!(paths(&ingest_with(&[one], &limits)), ["a.gbr"]);

    let dir = tmp.path().join("two");
    write_file(&dir, "a.gbr", &[b'a'; 600]);
    write_file(&dir, "b.gbr", &[b'b'; 600]);
    let err = ingest_err(&[dir], &limits);
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(err.message.contains("two/b.gbr"), "{}", err.message);
    assert!(err.message.contains("total limit"), "{}", err.message);

    // zip 容器本身也计入累计字节
    let content = [b'c'; 600];
    let zip = zip_of(&[("c.gbr", &content)], CompressionMethod::Stored);
    assert!(zip.len() < 1_000 && zip.len() + content.len() > 1_000);
    let err = ingest_err(&[write_file(tmp.path(), "c.zip", &zip)], &limits);
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(err.message.contains("c.zip!/c.gbr"), "{}", err.message);

    // 单文件上限
    let small_files = IngestLimits {
        max_file_bytes: 500,
        ..DEFAULT_LIMITS
    };
    let err = ingest_err(&[tmp.path().join("one")], &small_files);
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(err.message.contains("per-file limit"), "{}", err.message);
}

#[test]
fn entry_count_limit() {
    let limits = IngestLimits {
        max_entries: 3,
        ..DEFAULT_LIMITS
    };
    let tmp = TempDir::new().expect("tempdir");
    let (a, b, c, d) = (gerber("a"), gerber("b"), gerber("c"), gerber("d"));

    // zip 文件本身计 1，成员计 archive.len()：1 + 2 = 3 在预算内，1 + 4 超限
    let two = zip_of(&[("a.gbr", &a), ("b.gbr", &b)], CompressionMethod::Deflated);
    let two = write_file(tmp.path(), "two.zip", &two);
    assert_eq!(ingest_with(&[two], &limits).files.len(), 2);

    let four = zip_of(
        &[("a.gbr", &a), ("b.gbr", &b), ("c.gbr", &c), ("d.gbr", &d)],
        CompressionMethod::Deflated,
    );
    let err = ingest_err(&[write_file(tmp.path(), "four.zip", &four)], &limits);
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(err.message.contains("four.zip"), "{}", err.message);
    assert!(
        err.message.contains("more than 3 entries"),
        "{}",
        err.message
    );

    let dir = tmp.path().join("dir");
    for (name, bytes) in [("a.gbr", &a), ("b.gbr", &b), ("c.gbr", &c), ("d.gbr", &d)] {
        write_file(&dir, name, bytes);
    }
    assert_eq!(ingest_err(&[dir], &limits).code, ErrorCode::ResourceLimit);
}

#[test]
fn duplicate_content_deduped() {
    let tmp = TempDir::new().expect("tempdir");
    let same = gerber("same");
    let pkg = tmp.path().join("pkg");
    write_file(&pkg, "b.gbr", &same);
    write_file(&pkg, "a.gbr", &same);
    write_file(&pkg, "c.gbr", &gerber("other"));
    let zip = write_file(
        tmp.path(),
        "pkg2.zip",
        &zip_of(&[("c.gbr", &same)], CompressionMethod::Deflated),
    );

    let ingested = ingest(&[zip, pkg]);
    assert_eq!(paths(&ingested), ["pkg/a.gbr", "pkg/c.gbr"]);
    let ids: Vec<u32> = ingested.files.iter().map(|f| f.id.0).collect();
    assert_eq!(ids, [0, 1]);
    assert_eq!(codes(&ingested), ["ingest_duplicate_content"; 2]);
    let dropped: Vec<&str> = ingested
        .diagnostics
        .iter()
        .map(|d| d.spans[0].path.as_str())
        .collect();
    assert_eq!(dropped, ["pkg/b.gbr", "pkg2.zip!/c.gbr"]);
    let duplicates: Vec<(&str, u32)> = ingested
        .duplicates
        .iter()
        .map(|d| (d.path.as_str(), d.kept.0))
        .collect();
    assert_eq!(duplicates, [("pkg/b.gbr", 0), ("pkg2.zip!/c.gbr", 0)]);
    for diag in &ingested.diagnostics {
        assert!(diag.message.contains("pkg/a.gbr"), "{}", diag.message);
        assert_eq!(diag.severity, copperlens_model::diag::Severity::Info);
    }
}

#[test]
fn paths_sorted_bytewise() {
    let tmp = TempDir::new().expect("tempdir");
    let names = ["é.gbr", "b.gbr", "B.gbr", "_.gbr", "a/z.gbr", "a.gbr"];
    let contents: Vec<Vec<u8>> = names.iter().map(|n| gerber(n)).collect();
    let entries: Vec<(&str, &[u8])> = names
        .iter()
        .zip(&contents)
        .map(|(n, c)| (*n, c.as_slice()))
        .collect();
    let zip = write_file(
        tmp.path(),
        "s.zip",
        &zip_of(&entries, CompressionMethod::Deflated),
    );
    let ingested = ingest(&[zip]);
    // UTF-8 字节序：'B' < '_' < 'a' < "a." < "a/" < 'b' < 'é'（0xC3）
    assert_eq!(
        paths(&ingested),
        [
            "s.zip!/B.gbr",
            "s.zip!/_.gbr",
            "s.zip!/a.gbr",
            "s.zip!/a/z.gbr",
            "s.zip!/b.gbr",
            "s.zip!/é.gbr",
        ]
    );
    let ids: Vec<u32> = ingested.files.iter().map(|f| f.id.0).collect();
    assert_eq!(ids, [0, 1, 2, 3, 4, 5]);
    assert_eq!(ingested.files[5].name_encoding, NameEncoding::Utf8Flagged);
}

#[test]
fn ingest_is_deterministic() {
    let tmp = TempDir::new().expect("tempdir");
    let dir = tmp.path().join("mixed");
    write_file(&dir, "z.gbr", &gerber("z"));
    write_file(&dir, "dup.gbr", &gerber("z"));
    write_file(&dir, "notes.txt", b"plain text\n");
    write_file(&dir, "._fork", b"fork");
    let inputs = [
        fixtures().join("generated/packages/kicad-style.zip"),
        fixtures().join("generated/packages/altium-style"),
        fixtures().join("generated/packages/eagle-style.zip"),
        dir,
    ];
    let first = ingest(&inputs);
    let second = ingest(&inputs);
    assert_eq!(first, second);

    let summary = |ingested: &Ingested| {
        let files: Vec<(String, [u8; 32], u32)> = ingested
            .files
            .iter()
            .map(|f| (f.path.clone(), f.sha256, f.id.0))
            .collect();
        let diags: Vec<(String, &'static str)> = ingested
            .diagnostics
            .iter()
            .map(|d| (d.id.0.clone(), d.code.as_str()))
            .collect();
        (files, diags)
    };
    assert_eq!(summary(&first), summary(&second));
    assert_eq!(first.files.len(), 9 + 8 + 6 + 2);
    // 诊断按 path 排序；"mixed/dup.gbr" 排在前面而被保留，丢弃的是 "mixed/z.gbr"
    let diags: Vec<(&str, &str)> = first
        .diagnostics
        .iter()
        .map(|d| (d.spans[0].path.as_str(), d.code.as_str()))
        .collect();
    assert_eq!(
        diags,
        [
            ("altium-style/board.REP", "ingest_unrecognized_file"),
            ("mixed/._fork", "ingest_resource_fork_skipped"),
            ("mixed/notes.txt", "ingest_unrecognized_file"),
            ("mixed/z.gbr", "ingest_duplicate_content"),
        ]
    );
    // 输入顺序不影响结果
    let reversed: Vec<PathBuf> = inputs.iter().rev().cloned().collect();
    assert_eq!(ingest(&reversed), first);
}
