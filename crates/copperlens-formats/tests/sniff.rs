//! 按内容嗅探：fixture 表与判定顺序、BOM、窗口边界。所有者：TASK-008

use std::fs;
use std::path::PathBuf;

use copperlens_formats::sniff::{detect, SNIFF_WINDOW};
use copperlens_model::source::FormatKind::{self, Excellon, GbrJob, Gerber};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn read_fixture(rel: &str) -> Vec<u8> {
    let path = fixtures().join(rel);
    fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// 断言表列出了 dir 下的每个文件（MANIFEST.tsv 除外），且每个文件的嗅探结果与表一致。
fn assert_dir(dir: &str, table: &[(&str, Option<FormatKind>)]) {
    let mut on_disk: Vec<String> = fs::read_dir(fixtures().join(dir))
        .unwrap_or_else(|e| panic!("list {dir}: {e}"))
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .into_string()
                .expect("utf-8 name")
        })
        .filter(|name| name != "MANIFEST.tsv")
        .collect();
    on_disk.sort();
    let mut listed: Vec<&str> = table.iter().map(|(name, _)| *name).collect();
    listed.sort();
    assert_eq!(
        on_disk, listed,
        "{dir}: the table must list every fixture file"
    );
    for (name, expected) in table {
        let rel = format!("{dir}/{name}");
        assert_eq!(detect(&read_fixture(&rel)), *expected, "{rel}");
    }
}

#[test]
fn fixture_packages_sniff_as_expected() {
    assert_dir(
        "generated/packages/kicad-style",
        &[
            ("board-B_Cu.gbr", Some(Gerber)),
            ("board-B_Mask.gbr", Some(Gerber)),
            ("board-Edge_Cuts.gbr", Some(Gerber)),
            ("board-F_Cu.gbr", Some(Gerber)),
            ("board-F_Mask.gbr", Some(Gerber)),
            ("board-F_Silkscreen.gbr", Some(Gerber)),
            ("board-PTH.drl", Some(Excellon)),
            ("board-NPTH.drl", Some(Excellon)),
            ("board-job.gbrjob", Some(GbrJob)),
        ],
    );
    assert_dir(
        "generated/packages/altium-style",
        &[
            ("board.GTL", Some(Gerber)),
            ("board.GBL", Some(Gerber)),
            ("board.GTS", Some(Gerber)),
            ("board.GBS", Some(Gerber)),
            ("board.GTO", Some(Gerber)),
            ("board.GKO", Some(Gerber)),
            ("board.TXT", Some(Excellon)),
            ("board.REP", None),
        ],
    );
    assert_dir(
        "generated/packages/eagle-style",
        &[
            ("board.cmp", Some(Gerber)),
            ("board.sol", Some(Gerber)),
            ("board.stc", Some(Gerber)),
            ("board.sts", Some(Gerber)),
            ("board.drd", Some(Excellon)),
            ("board.gbrjob", Some(GbrJob)),
        ],
    );
}

#[test]
fn negative_fixtures_sniff_as_expected() {
    assert_dir(
        "handwritten/negative",
        &[
            ("excellon-headless.drl", Some(Excellon)),
            ("gerber-invalid-region.gbr", Some(Gerber)),
            ("gerber-ipneg.gbr", Some(Gerber)),
            ("gerber-missing-fs.gbr", Some(Gerber)),
            ("gerber-missing-mo.gbr", Some(Gerber)),
        ],
    );
    // 无头 Excellon 首行是 %，没有 M48：只能由规则 5 识别
    let headless = read_fixture("handwritten/negative/excellon-headless.drl");
    assert!(headless.starts_with(b"%"));
    assert!(!headless.windows(3).any(|w| w == b"M48"));
}

#[test]
fn bom_prefixed_gerber() {
    let bytes = read_fixture("handwritten/gerber-encoding/bom-prefixed.gbr");
    assert!(
        bytes.starts_with(b"\xEF\xBB\xBF"),
        "fixture must start with a BOM"
    );
    assert_eq!(detect(&bytes), Some(Gerber));

    // 其他编码样例（CRLF 混用、Latin-1 注释、0x1A 填充）同样是 Gerber
    for name in ["crlf-mixed.gbr", "latin1-comment.gbr", "trailing-sub.gbr"] {
        let rel = format!("handwritten/gerber-encoding/{name}");
        assert_eq!(detect(&read_fixture(&rel)), Some(Gerber), "{rel}");
    }

    // BOM 与前导空白之后的首字节才参与规则 1
    assert_eq!(
        detect(b"\xEF\xBB\xBF\r\n  {\"Header\":{\"GenerationSoftware\":{\"Vendor\":\"x\"}}}"),
        Some(GbrJob)
    );
    assert_eq!(detect(b"\xEF\xBB\xBFM48\nMETRIC\n"), Some(Excellon));
}

#[test]
fn gerber_syntax_job_precedes_gerber() {
    // 手写样例同时含 G04 行与 %TF. 标记（规则 4），但 %TF.FileFunction,JobInfo / %TJ. 先命中
    let bytes = read_fixture("handwritten/gbrjob/gerber-syntax-job.gbrjob");
    assert!(bytes.starts_with(b"G04"));
    assert!(bytes.windows(4).any(|w| w == b"%TF."));
    assert_eq!(detect(&bytes), Some(GbrJob));
    assert_eq!(
        detect(&read_fixture("generated/packages/eagle-style/board.gbrjob")),
        Some(GbrJob)
    );

    assert_eq!(
        detect(b"G04 job*\n%FSLAX46Y46*%\n%TJ.B_LayerNum,4*%\nM02*\n"),
        Some(GbrJob)
    );
    assert_eq!(detect(b"%TF.FileFunction,JobInfo*%\nM02*\n"), Some(GbrJob));
    // 普通 X2 层文件的 FileFunction 不是 JobInfo
    assert_eq!(
        detect(b"%TF.FileFunction,Copper,L1,Top*%\nM02*\n"),
        Some(Gerber)
    );
}

#[test]
fn m48_precedes_gerber_markers() {
    // Eagle 钻孔头部混有 ;…*%
    assert_eq!(
        detect(&read_fixture("generated/packages/eagle-style/board.drd")),
        Some(Excellon)
    );
    // Fritzing 一类：同时有 %、G04 行与 Gerber 扩展标记，M48 行带前导空白
    let mixed = b"G04 not really gerber*\n%TF.Part,Single*%\n%FSLAX24Y24*%\n  M48\nMETRIC\nT1C0.300\n%\nT1\nX1000Y1000\nM30\n";
    assert_eq!(detect(mixed), Some(Excellon));
    // 同样内容去掉 M48 行就落到规则 4
    let without_m48 = b"G04 not really gerber*\n%TF.Part,Single*%\n%FSLAX24Y24*%\nMETRIC\nT1C0.300\n%\nT1\nX1000Y1000\nM30\n";
    assert_eq!(detect(without_m48), Some(Gerber));
}

#[test]
fn json_without_generation_software_is_none() {
    assert_eq!(
        detect(b"{\"Header\":{\"CreationDate\":\"2000-01-01T00:00:00+00:00\"}}"),
        None
    );
    assert_eq!(detect(b"{\"GeneralSpecs\":{\"LayerNumber\":2}}"), None);
    // 必须带双引号
    assert_eq!(detect(b"{GenerationSoftware: 1}"), None);
    // 首字节不是 { 时规则 1 不适用
    assert_eq!(detect(b"[{\"GenerationSoftware\":{}}]"), None);
    assert_eq!(
        detect(b"{\"Header\":{\"GenerationSoftware\":{\"Vendor\":\"KiCad\"}}}"),
        Some(GbrJob)
    );
}

#[test]
fn markers_beyond_window_ignored() {
    let with_tail = |filler_len: usize, tail: &[u8]| {
        let mut bytes = vec![b'a'; filler_len];
        bytes.extend_from_slice(tail);
        bytes
    };
    // %FS 恰好在窗口末尾：命中；只差一个字节越出窗口：不命中
    assert_eq!(
        detect(&with_tail(SNIFF_WINDOW - 3, b"%FSLAX46Y46*%")),
        Some(Gerber)
    );
    assert_eq!(detect(&with_tail(SNIFF_WINDOW - 2, b"%FSLAX46Y46*%")), None);
    assert_eq!(detect(&with_tail(SNIFF_WINDOW, b"%FSLAX46Y46*%")), None);
    assert_eq!(detect(&with_tail(SNIFF_WINDOW, b"\nM48\n")), None);
    assert_eq!(detect(&with_tail(SNIFF_WINDOW, b"\nG04 late*\n")), None);

    // JSON job 的 "GenerationSoftware" 在窗口外
    let mut json = b"{\"Pad\":\"".to_vec();
    json.resize(SNIFF_WINDOW, b'a');
    json.extend_from_slice(b"\",\"Header\":{\"GenerationSoftware\":{}}}");
    assert_eq!(detect(&json), None);
}
