//! load_board 集成测试：覆盖参数校验、ingest 错误映射、gbrjob 声明进入层识别、钻孔镀铜合并、
//! 诊断 id 与 Blocked 引用、sidecar 与几何印证。所有者：TASK-014

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::load::{load_board, LoadedBoard};
use copperlens_model::board::{BoardLayer, LayerContent};
use copperlens_model::diag::{DiagId, Diagnostic};
use copperlens_model::drill::{DrillDoc, Plating};
use copperlens_model::error::ErrorCode;
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, Source};
use copperlens_spec::envelope::CommandError;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn kicad() -> PathBuf {
    fixture("generated/packages/kicad-style.zip")
}

fn headless() -> PathBuf {
    fixture("handwritten/negative/excellon-headless.drl")
}

fn ovr(arg: &str, file: &str, value: &str) -> FileOverride {
    FileOverride {
        file: file.to_owned(),
        arg: arg.to_owned(),
        value: value.to_owned(),
    }
}

fn load(inputs: &[PathBuf], overrides: &[FileOverride]) -> LoadedBoard {
    load_board(inputs, overrides).expect("load_board succeeds")
}

fn load_err(inputs: &[PathBuf], overrides: &[FileOverride]) -> CommandError {
    load_board(inputs, overrides).expect_err("load_board fails")
}

fn layer<'a>(loaded: &'a LoadedBoard, path: &str) -> &'a BoardLayer {
    loaded
        .board
        .layers
        .iter()
        .find(|l| l.path == path)
        .unwrap_or_else(|| panic!("no layer {path}"))
}

fn drill<'a>(loaded: &'a LoadedBoard, path: &str) -> &'a DrillDoc {
    match &layer(loaded, path).content {
        LayerContent::Drill(doc) => doc,
        other => panic!("{path} is not a drill layer: {other:?}"),
    }
}

fn count(diags: &[Diagnostic], code: &str) -> usize {
    diags.iter().filter(|d| d.code.as_str() == code).count()
}

/// 把 fixture 复制为 dir/name。
fn copy_fixture(rel: &str, dir: &Path, name: &str) -> PathBuf {
    let to = dir.join(name);
    fs::copy(fixture(rel), &to).expect("copy fixture");
    to
}

#[test]
fn override_unknown_file_invalid_args() {
    let err = load_err(&[headless()], &[ovr("excellon_format", "nope.drl", "inch")]);
    assert_eq!(err.code, ErrorCode::InvalidArgs, "{}", err.message);
    assert!(err.message.contains("nope.drl"), "{}", err.message);
    assert!(
        err.message
            .contains("available paths: excellon-headless.drl"),
        "{}",
        err.message
    );
}

#[test]
fn override_wrong_format_invalid_args() {
    let gerber = fixture("generated/gerber/x2-copper-top-mm.gbr");
    let cases = [
        (
            vec![gerber.clone()],
            ovr("excellon_format", "x2-copper-top-mm.gbr", "inch"),
        ),
        (
            vec![headless()],
            ovr("gerber_units", "excellon-headless.drl", "mm"),
        ),
        (
            vec![headless()],
            ovr("region_fill", "excellon-headless.drl", "evenodd"),
        ),
        (
            vec![kicad()],
            ovr("layer_role", "kicad-style.zip!/board-job.gbrjob", "Other"),
        ),
    ];
    for (inputs, item) in cases {
        let err = load_err(&inputs, std::slice::from_ref(&item));
        assert_eq!(
            err.code,
            ErrorCode::InvalidArgs,
            "{item:?}: {}",
            err.message
        );
        assert!(err.message.contains("applies only to"), "{}", err.message);
    }
}

#[test]
fn override_bad_value_invalid_args() {
    let dir = tempfile::tempdir().expect("temp dir");
    let drl = copy_fixture(
        "handwritten/negative/excellon-headless.drl",
        dir.path(),
        "x.drl",
    );
    let gbr = copy_fixture("generated/gerber/x2-copper-top-mm.gbr", dir.path(), "x.gbr");
    let inputs = [drl, gbr];
    for item in [
        ovr("excellon_format", "x.drl", "feet"),
        ovr("layer_role", "x.gbr", "copper_top"),
        ovr("region_fill", "x.gbr", "odd"),
        ovr("drill_plating", "x.drl", "maybe"),
        ovr("gerber_units", "x.gbr", "furlong"),
    ] {
        let err = load_err(&inputs, std::slice::from_ref(&item));
        assert_eq!(
            err.code,
            ErrorCode::InvalidArgs,
            "{item:?}: {}",
            err.message
        );
        let shown = format!("'{}={}'", item.file, item.value);
        assert!(err.message.contains(&shown), "{}", err.message);
    }
    // 合法值通过校验
    load(
        &inputs,
        &[
            ovr("excellon_format", "x.drl", "inch,tz,2:4"),
            ovr("layer_role", "x.gbr", "Copper:L1:Top"),
            ovr("region_fill", "x.gbr", "evenodd"),
        ],
    );
}

#[test]
fn override_duplicate_file_arg_invalid_args() {
    let err = load_err(
        &[headless()],
        &[
            ovr("excellon_format", "excellon-headless.drl", "inch,tz,2:4"),
            ovr("excellon_format", "excellon-headless.drl", "metric"),
        ],
    );
    assert_eq!(err.code, ErrorCode::InvalidArgs, "{}", err.message);
    assert!(err.message.contains("more than once"), "{}", err.message);
}

#[test]
fn ingest_error_maps_to_command_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let missing = dir.path().join("missing-board.zip");
    let err = load_err(&[missing], &[]);
    assert_eq!(err.code, ErrorCode::InputNotFound);
    assert_eq!(err.message, "input \"missing-board.zip\" does not exist");
}

#[test]
fn job_claims_feed_identify() {
    let loaded = load(&[kicad()], &[]);
    let f_cu = layer(&loaded, "kicad-style.zip!/board-F_Cu.gbr");
    let sources: BTreeSet<Source> = f_cu.identity.claims.iter().map(|c| c.source).collect();
    assert!(sources.contains(&Source::X2Attribute), "{sources:?}");
    assert!(sources.contains(&Source::Gbrjob), "{sources:?}");
    // job claim 的 span 指向 job 文件
    let job_claim = f_cu
        .identity
        .claims
        .iter()
        .find(|c| c.source == Source::Gbrjob)
        .expect("gbrjob claim");
    assert_eq!(
        job_claim.span.as_ref().map(|s| s.path.as_str()),
        Some("kicad-style.zip!/board-job.gbrjob")
    );
    let job = loaded.board.job.as_ref().expect("job facts");
    assert_eq!(job.layer_number, Some(2));
    assert_eq!(
        job.generation_software.as_deref(),
        Some("KiCad Pcbnew 9.0.0")
    );
}

#[test]
fn drill_plating_merged_from_identity() {
    let loaded = load(&[kicad()], &[]);
    let pth = drill(&loaded, "kicad-style.zip!/board-PTH.drl");
    assert!(!pth.tools.is_empty());
    for tool in pth.tools.values() {
        assert_eq!(tool.plating.value, Plating::Plated, "T{}", tool.number);
        assert!(tool.plating.source.is_some(), "T{}", tool.number);
    }

    // 文件本身没有镀铜信息：采用 layer_role 覆盖给出的 plating，来源随层识别
    let loaded = load(
        &[headless()],
        &[
            ovr("excellon_format", "excellon-headless.drl", "inch,tz,2:4"),
            ovr("layer_role", "excellon-headless.drl", "Plated:1:2:PTH"),
        ],
    );
    let doc = drill(&loaded, "excellon-headless.drl");
    for tool in doc.tools.values() {
        assert_eq!(tool.plating.value, Plating::Plated, "T{}", tool.number);
        assert_eq!(tool.plating.source, Some(Source::UserOverride));
        assert_eq!(tool.plating.detail.as_deref(), Some("Plated:1:2:PTH"));
    }
    assert_eq!(count(&loaded.diagnostics, "excellon_plating_unknown"), 0);
}

#[test]
fn unknown_plating_diag_after_merge() {
    let loaded = load(&[headless()], &[]);
    assert_eq!(count(&loaded.diagnostics, "excellon_plating_unknown"), 1);
    let diag = loaded
        .diagnostics
        .iter()
        .find(|d| d.code.as_str() == "excellon_plating_unknown")
        .expect("plating diagnostic");
    assert_eq!(diag.spans[0].path, "excellon-headless.drl");
    assert_eq!(diag.resolve_with.len(), 2);

    let loaded = load(&[kicad()], &[]);
    assert_eq!(count(&loaded.diagnostics, "excellon_plating_unknown"), 0);
}

/// board 中全部 Blocked 的 DiagId。
fn blocked_refs(loaded: &LoadedBoard) -> Vec<DiagId> {
    fn ids<T>(value: &ResultValue<T>) -> Vec<DiagId> {
        match value {
            ResultValue::Known(_) => Vec::new(),
            ResultValue::Blocked(ids) => ids.clone(),
        }
    }
    let mut refs = ids(&loaded.board.stack_order);
    for layer in &loaded.board.layers {
        refs.extend(ids(&layer.identity.role));
        match &layer.content {
            LayerContent::Gerber(doc) => {
                refs.extend(ids(&doc.format));
                refs.extend(ids(&doc.units));
                refs.extend(ids(&doc.image_polarity));
                refs.extend(ids(&doc.geometry));
            }
            LayerContent::Drill(doc) => {
                refs.extend(ids(&doc.format));
                refs.extend(ids(&doc.hits));
                refs.extend(ids(&doc.slots));
                for tool in doc.tools.values() {
                    refs.extend(ids(&tool.diameter));
                }
            }
            LayerContent::Unparsed => {}
        }
    }
    refs
}

#[test]
fn diag_ids_unique_and_blocked_refs_resolve() {
    let dir = tempfile::tempdir().expect("temp dir");
    let dup = dir.path().join("dup");
    fs::create_dir(&dup).expect("mkdir");
    copy_fixture(
        "handwritten/negative/gerber-missing-fs.gbr",
        &dup,
        "a-F_Cu.gbr",
    );
    copy_fixture("handwritten/negative/gerber-ipneg.gbr", &dup, "b-F_Cu.gbr");
    let inputs: Vec<Vec<PathBuf>> = vec![
        vec![kicad()],
        vec![fixture("generated/packages/altium-style")],
        vec![fixture("generated/packages/eagle-style.zip")],
        vec![headless()],
        vec![
            fixture("handwritten/negative/gerber-missing-fs.gbr"),
            fixture("handwritten/negative/gerber-missing-mo.gbr"),
            fixture("handwritten/negative/gerber-ipneg.gbr"),
            fixture("handwritten/negative/gerber-invalid-region.gbr"),
        ],
        vec![dup],
    ];
    let mut blocked_seen = 0;
    for input in inputs {
        let loaded = load(&input, &[]);
        let ids: Vec<&DiagId> = loaded.diagnostics.iter().map(|d| &d.id).collect();
        let unique: BTreeSet<&DiagId> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len(), "{input:?}: duplicate ids {ids:?}");
        assert!(ids.iter().all(|id| !id.0.is_empty()), "{input:?}");
        let refs = blocked_refs(&loaded);
        blocked_seen += refs.len();
        for id in refs {
            assert!(
                unique.contains(&id),
                "{input:?}: {id:?} is not a diagnostic id"
            );
        }
    }
    assert!(blocked_seen > 0, "the inputs exercise Blocked values");
}

#[test]
fn sidecar_and_rerank_keep_chosen_null() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pkg = dir.path().join("pkg");
    fs::create_dir(&pkg).expect("mkdir");
    copy_fixture(
        "handwritten/negative/excellon-headless.drl",
        &pkg,
        "board.drl",
    );
    copy_fixture("generated/gerber/x2-copper-top-mm.gbr", &pkg, "copper.gbr");
    copy_fixture("generated/gerber/x2-profile-mm.gbr", &pkg, "profile.gbr");
    fs::write(
        pkg.join("nc_param.txt"),
        "INTEGER-PLACES 2\nDECIMAL-PLACES 4\nSUPPRESS-LEAD-ZEROES YES\nOUTPUT-UNITS ENGLISH\n",
    )
    .expect("write nc_param.txt");

    let loaded = load(&[pkg], &[]);
    let doc = drill(&loaded, "pkg/board.drl");
    assert!(
        doc.format.is_blocked(),
        "hints and geometry never decide the format"
    );
    assert_eq!(doc.hints.len(), 1);
    assert_eq!(doc.hints[0].source, Source::Sidecar);

    let undeclared: Vec<&Diagnostic> = loaded
        .diagnostics
        .iter()
        .filter(|d| d.code.as_str() == "excellon_format_undeclared")
        .collect();
    assert_eq!(undeclared.len(), 1);
    let diag = undeclared[0];
    assert!(diag.chosen.is_none(), "{diag:?}");
    let sources: BTreeSet<Source> = diag
        .candidates
        .iter()
        .flat_map(|c| c.evidence.iter().map(|e| e.provenance.source))
        .collect();
    assert!(sources.contains(&Source::Sidecar), "{sources:?}");
    assert!(sources.contains(&Source::GeometryEvidence), "{sources:?}");
}

/// 没有铜层由 inspect 与 measure 各自报告：装载结果由 audit / render / query / diff 共用，在这里输出
/// 会改变它们的 status。
#[test]
fn load_board_does_not_report_missing_copper() {
    let dir = tempfile::tempdir().expect("temp dir");
    let inputs: Vec<PathBuf> = ["EtchLayerTop.gdo", "SoldermaskTop.gdo"]
        .iter()
        .zip(1..)
        .map(|(name, i)| {
            let path = dir.path().join(name);
            let text = format!(
                "%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n%ADD10C,0.1*%\nD10*\nX0Y0D02*\nX{i}000000Y0D01*\nM02*\n"
            );
            fs::write(&path, text).expect("write test file");
            path
        })
        .collect();
    let loaded = load(&inputs, &[]);
    assert_eq!(loaded.board.layers.len(), 2);
    let codes: Vec<&str> = loaded.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(!codes.contains(&"layer_copper_missing"), "{codes:?}");
}
