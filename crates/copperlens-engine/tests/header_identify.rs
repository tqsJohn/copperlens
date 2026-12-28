//! 由文件头识别层的端到端测试：X2 层属性末尾的空格，Allegro 识别记录，PADS 文件头加文件名，DipTrace 的
//! G<n> 与 Eagle 的 ly<n> 内层编号，叠层闭合检查与铜层序号核对，DesignSpark 的 Board Outline 推断，以及文件头
//! 原文不进入输出。输入全部为合成文本，写入临时目录；Allegro 底片的文件名与层无关，只能由文件头识别。

use std::fs;
use std::path::{Path, PathBuf};

use copperlens_engine::load::load_board;
use copperlens_engine::{audit, diff, inspect, measure, query, render};
use copperlens_model::source::FileOverride;
use copperlens_spec::envelope::success_json;
use copperlens_spec::request::{
    AuditCheck, AuditParams, AuditRequest, DiffRequest, EdgeType, InspectRequest, MeasureKind,
    MeasureRequest, ProfileId, QueryRequest, RenderFormat, RenderRequest, Side,
};
use serde_json::{json, Value};

/// 一个包：(包内文件名, 文本)。
type Files = Vec<(String, String)>;

/// 单位 mm、4.6 格式（坐标即 nm）；D10 画线，D11 为焊盘。
const SETUP: &str = "%FSLAX46Y46*%\n%MOMM*%\nG75*\n%ADD10C,0.1*%\n%ADD11C,1.0*%\n%LPD*%\nG01*\n";

/// 文件头 head 之后为 [`SETUP`] 与 body。
fn gerber(head: &str, body: &str) -> String {
    format!("{head}{SETUP}{body}M02*\n")
}

/// (x, y) mm 处的一个焊盘。
fn pad(x: u32, y: u32) -> String {
    format!("D11*\nX{x}000000Y{y}000000D03*\n")
}

/// 从 (x0, y0) 到 (x1, y1) mm 的闭合矩形描边。
fn rect(x0: u32, y0: u32, x1: u32, y1: u32) -> String {
    let point = |x: u32, y: u32, op: &str| format!("X{x}000000Y{y}000000{op}*\n");
    [
        "D10*\n".to_owned(),
        point(x0, y0, "D02"),
        point(x1, y0, "D01"),
        point(x1, y1, "D01"),
        point(x0, y1, "D01"),
        point(x0, y0, "D01"),
    ]
    .concat()
}

const BEGIN: &str = "G04 ================== begin FILE IDENTIFICATION RECORD ==================*\n";
const END: &str = "G04 ================== end FILE IDENTIFICATION RECORD ====================*\n";
const MODE: &str = "G04 Mode:             Positive*\n";
const ORIGIN: &str = "G04 File Origin:  Cadence Allegro 17.4-S000*\n";

/// Allegro 底片的文件头，layers 为各 Layer 行的内容。
fn allegro_head(layers: &[&str]) -> String {
    let layers: String = layers
        .iter()
        .map(|l| format!("G04 Layer:  {l}*\n"))
        .collect();
    format!(
        "{BEGIN}G04 Layout Name:  D:\\proj\\leak-marker\\x.brd*\nG04 Film Name:    leak-film*\n\
         {ORIGIN}G04 *\n{layers}G04 *\nG04 Mirror:           No*\n{MODE}{END}"
    )
}

/// 导体名为 sub 的 Allegro 铜层，另带板框与图框内容；焊盘在 (x, 5) mm。
fn etch(sub: &str, x: u32) -> String {
    let [etch, pin, via] = ["ETCH", "PIN", "VIA CLASS"].map(|class| format!("{class}/{sub}"));
    let layers = [
        "DRAWING FORMAT/TITLE_BLOCK",
        "BOARD GEOMETRY/OUTLINE",
        &via,
        &pin,
        &etch,
    ];
    gerber(&allegro_head(&layers), &pad(x, 5))
}

/// Allegro 两层板：a.art 为顶层，b.art 为底层。
fn allegro_board() -> Files {
    files([("a.art", etch("TOP", 1)), ("b.art", etch("BOTTOM", 2))])
}

/// 内层导体名为 inner 的 Allegro 板：a.art 为顶层，z.art 为底层，内层依次为 m0.art、m1.art……
fn allegro_stack(inner: &[&str]) -> Files {
    let mut all = files([("a.art", etch("TOP", 1)), ("z.art", etch("BOTTOM", 2))]);
    for (i, sub) in (3..).zip(inner) {
        all.push((format!("m{}.art", i - 3), etch(sub, i)));
    }
    all
}

/// PADS 的文件，焊盘在 (x, 5) mm。
fn pads(x: u32) -> String {
    gerber(
        "*\n*\nG04 PADS 9.5 Build Number: 000000 generated Gerber (RS-274-X) file*\nG04 PC Version=2.1*\n*\n",
        &pad(x, 5),
    )
}

/// PADS 两层板的两个铜层。
fn pads_board() -> Files {
    files([("01_top.pho", pads(1)), ("bottom.pho", pads(2))])
}

const DIPTRACE: &str = "G04 DipTrace 2.4.0.2*\n";

/// DipTrace 的文件，生成器注释之后为 attributes，焊盘在 (x, 5) mm。
fn diptrace(attributes: &str, x: u32) -> String {
    gerber(&format!("{DIPTRACE}{attributes}"), &pad(x, 5))
}

/// X2 的 .FileFunction 属性行。
fn file_function(function: &str) -> String {
    format!("%TF.FileFunction,{function}*%\n")
}

/// 没有生成器注释的文件，X2 的层功能为 function，焊盘在 (x, 5) mm。
fn x2(function: &str, x: u32) -> String {
    gerber(&file_function(function), &pad(x, 5))
}

/// 没有任何说明的文件，焊盘在 (x, 5) mm。
fn plain(x: u32) -> String {
    gerber("", &pad(x, 5))
}

/// 另加 40 mm × 30 mm 的板框 o.gko：没有其他问题时 status 为 ok。
fn outlined(files: Files) -> Files {
    with(files, [("o.gko", gerber("", &rect(0, 0, 40, 30)))])
}

/// 没有 X2 的 Protel 两层板。
fn plain_board() -> Files {
    files([("b.GTL", plain(1)), ("b.GBL", plain(2))])
}

/// 没有 X2 的 KiCad 两层板。
fn kicad_board() -> Files {
    files([("p-F_Cu.gbr", plain(1)), ("p-B_Cu.gbr", plain(2))])
}

/// DipTrace 板：b.gtl 为顶层，b.gbl 为底层，内层依次为 in0.g<n>、in1.g<n>……，n 取自 numbers。焊盘位置各不
/// 相同，否则内容相同的文件在读入时去重。
fn diptrace_stack(numbers: &[u32]) -> Files {
    let mut all = files([("b.gtl", diptrace("", 1)), ("b.gbl", diptrace("", 2))]);
    for (i, n) in (0..).zip(numbers) {
        all.push((format!("in{i}.g{n}"), diptrace("", i + 3)));
    }
    all
}

const DESIGNSPARK: &str =
    "G04 DesignSpark PCB Gerber Version 0.0 Build 0000*\nG04 #@! TF.Part,Single*\n";

/// DesignSpark 的文件；function 为空时没有 FileFunction。
fn designspark(function: &str, body: &str) -> String {
    let attribute = match function {
        "" => String::new(),
        _ => format!("G04 #@! TF.FileFunction,{function} *\n"),
    };
    gerber(&format!("{DESIGNSPARK}{attribute}"), body)
}

const TOP: &str = "x - Top Copper.gbr";
const BOTTOM: &str = "x - Bottom Copper.gbr";
const EDGE: &str = "x - Board Outline.gbr";

/// DesignSpark 两层板，板框 40 mm × 30 mm；top / edge 为两个文件的绘图正文。
fn designspark_with(top: &str, edge: &str) -> Files {
    files([
        (TOP, designspark("Copper,L1,Top", top)),
        (BOTTOM, designspark("Copper,L2,Bot", &pad(20, 20))),
        (EDGE, designspark("", edge)),
    ])
}

fn designspark_board() -> Files {
    designspark_with(&pad(10, 10), &rect(0, 0, 40, 30))
}

/// 文件 name 的文本换成 edit 的结果。
fn edited(mut files: Files, name: &str, edit: impl Fn(&str) -> String) -> Files {
    let (_, text) = files.iter_mut().find(|(n, _)| n == name).expect("file");
    let new = edit(text);
    assert_ne!(*text, new, "the edit changes {name}");
    *text = new;
    files
}

fn files<const N: usize>(list: [(&str, String); N]) -> Files {
    list.map(|(name, text)| (name.to_owned(), text)).to_vec()
}

fn with<const N: usize>(mut base: Files, extra: [(&str, String); N]) -> Files {
    base.extend(files(extra));
    base
}

fn layer_role(file: &str, value: &str) -> FileOverride {
    FileOverride {
        file: format!("pkg/{file}"),
        arg: "layer_role".to_owned(),
        value: value.to_owned(),
    }
}

/// 写入 dir/pkg，返回包目录。
fn write_pkg(dir: &Path, files: &Files) -> PathBuf {
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).expect("mkdir");
    for (name, text) in files {
        let path = pkg.join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write test file");
    }
    pkg
}

fn inspect_pkg(pkg: PathBuf, overrides: &[FileOverride]) -> Value {
    let out = inspect::run(&InspectRequest {
        inputs: vec![pkg],
        overrides: overrides.to_vec(),
    })
    .expect("inspect succeeds");
    serde_json::from_str(&success_json("inspect", out).expect("serializes")).expect("JSON")
}

fn inspect_with(files: &Files, overrides: &[FileOverride]) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    inspect_pkg(write_pkg(dir.path(), files), overrides)
}

fn inspect(files: &Files) -> Value {
    inspect_with(files, &[])
}

fn layer<'a>(out: &'a Value, name: &str) -> &'a Value {
    let path = format!("pkg/{name}");
    out["data"]["layers"]
        .as_array()
        .expect("layers")
        .iter()
        .find(|l| l["path"] == path)
        .unwrap_or_else(|| panic!("no layer {path}"))
}

fn diags<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    out["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

/// (role, copper_index, role_source, role_detail, confidence)
fn identity(out: &Value, name: &str) -> Value {
    let l = layer(out, name);
    json!([
        l["role"],
        l["copper_index"],
        l["role_source"],
        l["role_detail"],
        l["confidence"]
    ])
}

/// name 的第一条声明所指的原文。
fn claim_text(files: &Files, name: &str) -> String {
    let dir = tempfile::tempdir().expect("temp dir");
    let loaded = load_board(&[write_pkg(dir.path(), files)], &[]).expect("loads");
    let path = format!("pkg/{name}");
    let layer = loaded.board.layers.iter().find(|l| l.path == path);
    let span = layer.expect("layer").identity.claims[0].span.clone();
    let span = span.expect("the claim has a position");
    let (_, text) = files.iter().find(|(n, _)| n == name).expect("file");
    let at = |offset: u64| usize::try_from(offset).expect("offset");
    text[at(span.byte_start)..at(span.byte_end)].to_owned()
}

fn copper_count(out: &Value) -> &Value {
    &out["data"]["board"]["copper_layer_count"]
}

/// 没有任何来源时 layer_role_unknown 的消息。
const NO_SOURCE: &str = "no X2 attribute, gbrjob entry or file name rule identifies the layer role";

/// name 的 layer_role_unknown。
fn unknown_diag<'a>(out: &'a Value, name: &str) -> &'a Value {
    let path = format!("pkg/{name}");
    diags(out, "layer_role_unknown")
        .into_iter()
        .find(|d| d["spans"][0]["path"] == path)
        .unwrap_or_else(|| panic!("no layer_role_unknown for {path}"))
}

/// name 命中了某个生成器的规则但角色不能确定：没有声明，诊断给出原因并指向文件头注释。
fn assert_undecided(out: &Value, name: &str, row: &str) {
    assert_eq!(layer(out, name)["role"], "unknown", "{row}");
    assert_eq!(layer(out, name)["claims"], json!([]), "{row}");
    let diag = unknown_diag(out, name);
    let message = diag["message"].as_str().expect("message");
    assert_ne!(message, NO_SOURCE, "{row}");
    assert!(!message.contains(NAME_CONTRADICTED), "{row}: {message}");
    assert!(
        message.ends_with("; declare the layer with layer_role"),
        "{row}: {message}"
    );
    assert_ne!(diag["spans"][0]["byte_end"], 0, "{row}");
}

/// 层数与叠层为 null，由唯一的 layer_stackup_order_unknown 登记，位置恰为 names。
fn assert_stack_open(out: &Value, names: &[&str], row: &str) {
    assert_eq!(copper_count(out), &Value::Null, "{row}");
    assert_eq!(out["data"]["board"]["stackup"], Value::Null, "{row}");
    let found = diags(out, "layer_stackup_order_unknown");
    assert_eq!(found.len(), 1, "{row}");
    assert_eq!(
        found[0]["affected_outputs"],
        json!(["board:board/stackup", "board:board/copper_layer_count"]),
        "{row}"
    );
    let paths: Vec<String> = names.iter().map(|n| format!("pkg/{n}")).collect();
    let spans = found[0]["spans"].as_array().expect("spans");
    let spans: Vec<&str> = spans.iter().filter_map(|s| s["path"].as_str()).collect();
    assert_eq!(spans, paths, "{row}");
    let message = found[0]["message"].as_str().expect("message");
    for path in &paths {
        assert!(message.contains(path.as_str()), "{row}: {message}");
    }
}

/// 注释形式的层属性，每条结尾的 `*` 之前都有一个空格（DesignSpark 的写法）。
#[test]
fn x2_trailing_space_board() {
    let head = |function: &str, polarity: &str| {
        format!("G04 #@! TF.FileFunction,{function} *\nG04 #@! TF.FilePolarity,{polarity} *\n")
    };
    let files = vec![
        (
            "a.gbr".to_owned(),
            gerber(&head("Copper,L1,Top", "Positive"), &pad(1, 1)),
        ),
        (
            "b.gbr".to_owned(),
            gerber(&head("Copper,L2,Bot", "Positive"), &pad(2, 2)),
        ),
        (
            "c.gbr".to_owned(),
            gerber(&head("Soldermask,Top", "Negative"), &pad(3, 3)),
        ),
    ];
    let out = inspect(&files);
    assert_eq!(out["data"]["board"]["copper_layer_count"], 2, "{out}");
    assert!(
        diags(&out, "layer_file_function_invalid").is_empty(),
        "{out}"
    );

    let bottom = layer(&out, "b.gbr");
    assert_eq!(bottom["role"], "copper_bottom");
    assert_eq!(bottom["copper_index"], 2);
    assert_eq!(bottom["role_source"], "x2_comment");
    assert_eq!(bottom["role_detail"], "Copper,L2,Bot");
    let mask = layer(&out, "c.gbr");
    assert_eq!(mask["role"], "soldermask_top");
    assert_eq!(mask["file_polarity"], "negative");
    // 属性原文保留空格
    let raw: Vec<&Value> = mask["attributes"]
        .as_array()
        .expect("attributes")
        .iter()
        .map(|a| &a["fields"])
        .collect();
    assert_eq!(raw, [&json!(["Soldermask", "Top "]), &json!(["Negative "])]);
}

#[test]
fn allegro_four_layer_board() {
    let files = allegro_stack(&["L3_PWR1", "L2_GND1"]);
    let out = inspect(&files);
    assert_eq!(copper_count(&out), 4);
    let expected = [
        ("a.art", "copper_top", json!(1), "allegro:ETCH/TOP"),
        ("m1.art", "copper_inner", json!(2), "allegro:ETCH/<n>"),
        ("m0.art", "copper_inner", json!(3), "allegro:ETCH/<n>"),
        ("z.art", "copper_bottom", Value::Null, "allegro:ETCH/BOTTOM"),
    ];
    let stackup = out["data"]["board"]["stackup"].as_array().expect("stackup");
    for ((name, role, index, detail), entry) in expected.iter().zip(stackup) {
        assert_eq!(
            identity(&out, name),
            json!([role, index, "g04_metadata", detail, "medium"])
        );
        assert_eq!(layer(&out, name)["inferred"], false);
        assert_eq!(entry["path"], format!("pkg/{name}"));
    }
    assert_eq!(claim_text(&files, "a.art"), "G04 Layer:  ETCH/TOP*");
    for code in ["layer_role_unknown", "layer_stackup_order_unknown"] {
        assert_eq!(diags(&out, code).len(), 0, "{code}");
    }
}

/// 内层名中写明的层号：字母后的两位编号，或 L 等前缀之后的数字。
#[test]
fn allegro_inner_layer_numbers() {
    let two_digits = [
        "GND02", "SIG03", "SIG04", "GND05", "PWR06", "PWR07", "GND08", "SIG09", "SIG10", "GND11",
    ];
    let prefixed = [
        "L10_SIG3", "L2_GND1", "L3_SIG1", "L4_GND2", "L5_SIG2", "L6_GND3", "L7_PWR1", "L8_PWR2",
        "L9_GND4",
    ];
    // 前缀写法中的两位电压 12、10 不是层号
    let with_voltages = [
        "GND_L2",
        "SIG_L3",
        "GND_L4",
        "SIG_L5",
        "PWR_L6",
        "GND_L7",
        "GND_L8",
        "SIG_L9",
        "VDD12_L10",
        "GND_L11",
        "VDD10_L12",
        "GND_L13",
    ];
    let rows: [(&[&str], &[u32]); 4] = [
        (&two_digits[..4], &[2, 3, 4, 5]),
        (&two_digits, &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
        (&prefixed, &[10, 2, 3, 4, 5, 6, 7, 8, 9]),
        (&with_voltages, &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
    ];
    for (names, expected) in rows {
        let out = inspect(&allegro_stack(names));
        assert_eq!(copper_count(&out), names.len() + 2, "{names:?}");
        for (i, index) in expected.iter().enumerate() {
            let inner = layer(&out, &format!("m{i}.art"));
            assert_eq!(inner["copper_index"], *index, "{names:?} {i}");
            assert_eq!(inner["role_detail"], "allegro:ETCH/<n>", "{names:?} {i}");
        }
    }
}

#[test]
fn allegro_outline_film() {
    let film = gerber(
        &allegro_head(&["BOARD GEOMETRY/OUTLINE"]),
        &rect(0, 0, 40, 30),
    );
    let out = inspect(&with(allegro_board(), [("c.art", film)]));
    assert_eq!(copper_count(&out), 2);
    assert_eq!(
        identity(&out, "c.art"),
        json!(["profile", null, "g04_metadata", "allegro:OUTLINE", "medium"])
    );
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["width_nm"], 40_000_000);
    assert_eq!(outline["height_nm"], 30_000_000);
    assert_eq!(outline["source"], "profile_layer");
    assert_eq!(outline["inferred"], false);
}

/// 板框与尺寸画在同一张底片上：不是板框，也没有板框尺寸。
#[test]
fn allegro_mixed_outline_film() {
    let film = gerber(
        &allegro_head(&["BOARD GEOMETRY/DIMENSION", "BOARD GEOMETRY/OUTLINE"]),
        &rect(0, 0, 40, 30),
    );
    let out = inspect(&with(allegro_board(), [("c.art", film)]));
    assert_eq!(copper_count(&out), 2);
    assert_eq!(
        identity(&out, "c.art"),
        json!([
            "other",
            null,
            "g04_metadata",
            "allegro:OUTLINE+other",
            "medium"
        ])
    );
    assert_eq!(out["data"]["board"]["outline"], Value::Null);
    let missing = diags(&out, "layer_outline_missing");
    assert_eq!(missing.len(), 1);
    assert_eq!(
        missing[0]["affected_outputs"],
        json!(["board:board/outline"])
    );
}

/// layer_outline_missing 的消息（没有混合底片时）。
const NO_OUTLINE: &str =
    "no layer is identified as Profile and no gbrjob declares the board size: \
                          the board outline is unknown";

fn resolve_values(diag: &Value) -> Vec<&str> {
    let args = diag["resolve_with"].as_array().expect("resolve_with");
    args.iter().filter_map(|a| a["value"].as_str()).collect()
}

/// 混合底片不能声明为板框：从建议中排除并说明原因，其他候选不变。
#[test]
fn mixed_outline_film_is_explained() {
    let film = gerber(
        &allegro_head(&["BOARD GEOMETRY/DIMENSION", "BOARD GEOMETRY/OUTLINE"]),
        &rect(0, 0, 40, 30),
    );
    let assembly = gerber(&allegro_head(&["REF DES/ASSEMBLY_TOP"]), &pad(6, 6));
    let board = with(
        allegro_board(),
        [("d.art", assembly), ("e.gbr", gerber("", &pad(7, 7)))],
    );

    let out = inspect(&board);
    let missing = diags(&out, "layer_outline_missing");
    assert_eq!(missing[0]["message"], NO_OUTLINE);
    let offered = ["pkg/d.art=Profile:NP", "pkg/e.gbr=Profile:NP"];
    assert_eq!(resolve_values(missing[0]), offered);

    let out = inspect(&with(board, [("c.art", film)]));
    let missing = diags(&out, "layer_outline_missing");
    assert_eq!(missing.len(), 1);
    assert_eq!(resolve_values(missing[0]), offered);
    let message = missing[0]["message"].as_str().expect("message");
    let note = message.strip_prefix(NO_OUTLINE).expect("same start");
    assert!(note.contains("pkg/c.art"), "{note}");
    assert!(note.contains("extent is not the board size"), "{note}");
    assert_eq!(out["data"]["board"]["outline"], Value::Null);
}

/// 板框与尺寸线画在一起的底片内容。
const MIXED_OUTLINE: [&str; 2] = ["BOARD GEOMETRY/DIMENSION", "BOARD GEOMETRY/OUTLINE"];

/// 混合底片还有未列出的内容、记录不完整或不是正片，因而角色不能确定时，同样不建议声明为板框。
#[test]
fn undecided_mixed_outline_film_is_explained() {
    let head = allegro_head(&MIXED_OUTLINE);
    let filler = "G04 filler*\n".repeat(257);
    let [dimension, outline] = MIXED_OUTLINE;
    let rows = ["ROUTE KEEPOUT/ALL", "COMPONENT VALUE/SILKSCREEN", "PIN/TOP"]
        .map(|extra| (extra, allegro_head(&[dimension, outline, extra])))
        .into_iter()
        .chain([
            ("negative", head.replace("Positive", "Negative")),
            ("no mode", head.replace(MODE, "")),
            (
                "too many comments",
                head.replace(MODE, &format!("{filler}{MODE}")),
            ),
        ]);
    for (row, head) in rows {
        let film = gerber(&head, &(rect(0, 0, 40, 30) + &rect(1, 1, 55, 55)));
        let out = inspect(&with(allegro_board(), [("c.art", film)]));
        assert_undecided(&out, "c.art", row);
        let roles = resolve_values(diags(&out, "layer_role_unknown")[0]);
        assert!(!roles.contains(&"pkg/c.art=Profile:NP"), "{row}: {roles:?}");
        assert!(roles.contains(&"pkg/c.art=Other"), "{row}: {roles:?}");
        assert_eq!(out["data"]["board"]["outline"], Value::Null, "{row}");
        let missing = diags(&out, "layer_outline_missing");
        assert_eq!(missing.len(), 1, "{row}");
        assert_eq!(resolve_values(missing[0]), [""; 0], "{row}");
        let message = missing[0]["message"].as_str().expect("message");
        let note = message.strip_prefix(NO_OUTLINE).expect("same start");
        assert!(note.contains("pkg/c.art"), "{row}: {note}");
    }
}

/// 按 Protel 扩展名命名的 Allegro 两层板。
fn protel_board() -> Files {
    files([("b.GTL", etch("TOP", 1)), ("b.GBL", etch("BOTTOM", 2))])
}

/// GM<n> 只说明是机械层，与文件头认定的板框不矛盾。
#[test]
fn allegro_outline_film_named_as_mechanical_layer() {
    let film = gerber(
        &allegro_head(&["BOARD GEOMETRY/OUTLINE"]),
        &rect(0, 0, 40, 30),
    );
    for name in ["b.GM1", "b.GM2"] {
        let out = inspect(&with(protel_board(), [(name, film.clone())]));
        assert_eq!(out["status"], "ok", "{name}");
        assert_eq!(copper_count(&out), 2, "{name}");
        assert_eq!(
            identity(&out, name),
            json!(["profile", null, "g04_metadata", "allegro:OUTLINE", "medium"]),
            "{name}"
        );
        assert_eq!(layer(&out, name)["conflicted"], false, "{name}");
        let outline = &out["data"]["board"]["outline"];
        assert_eq!(outline["width_nm"], 40_000_000, "{name}");
        assert_eq!(outline["height_nm"], 30_000_000, "{name}");
        assert_eq!(outline["inferred"], false, "{name}");
    }

    // 其余都是真正的矛盾：铜层或钻孔图的扩展名与板框内容，机械层的扩展名与铜层内容
    let bottom = || files([("b.GBL", etch("BOTTOM", 2))]);
    for (name, text, base) in [
        ("b.GTL", film.clone(), bottom()),
        ("b.GD1", film, protel_board()),
        ("b.GM1", etch("L2", 3), protel_board()),
    ] {
        let out = inspect(&with(base, [(name, text)]));
        assert_eq!(layer(&out, name)["role"], Value::Null, "{name}");
        assert_eq!(diags(&out, "layer_role_ambiguous").len(), 1, "{name}");
        assert_eq!(copper_count(&out), &Value::Null, "{name}");
    }
}

/// 混合底片不是板框：无论文件名怎么说，都没有诊断建议把它声明为板框。
#[test]
fn mixed_outline_film_is_never_offered_as_profile() {
    let film = gerber(
        &allegro_head(&["BOARD GEOMETRY/DIMENSION", "BOARD GEOMETRY/OUTLINE"]),
        &(rect(0, 0, 40, 30) + &rect(1, 1, 55, 55)),
    );
    for (name, role, code) in [
        ("b.GKO", json!("other"), "layer_role_conflict"),
        ("b.GM1", json!("other"), ""),
        ("b.GM2", json!("other"), ""),
        ("b-Edge_Cuts.gbr", Value::Null, "layer_role_ambiguous"),
        ("b.dim", Value::Null, "layer_role_ambiguous"),
    ] {
        let out = inspect(&with(protel_board(), [(name, film.clone())]));
        assert_eq!(layer(&out, name)["role"], role, "{name}");
        assert_eq!(out["data"]["board"]["outline"], Value::Null, "{name}");
        assert_eq!(diags(&out, "layer_outline_missing").len(), 1, "{name}");
        let text = out["diagnostics"].to_string();
        assert!(!text.contains("Profile:NP"), "{name}: {text}");
        if code.is_empty() {
            assert_eq!(copper_count(&out), 2, "{name}");
            continue;
        }
        // 可以确认它不是板框
        let found = diags(&out, code);
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(
            resolve_values(found[0]),
            [format!("pkg/{name}=Other")],
            "{name}"
        );
    }
}

#[test]
fn designspark_outline_is_inferred() {
    let out = inspect(&designspark_board());
    assert_eq!(copper_count(&out), 2);
    assert_eq!(
        identity(&out, EDGE),
        json!([
            "profile",
            null,
            "naming_rule",
            "designspark:Board Outline",
            "low"
        ])
    );
    let edge = layer(&out, EDGE);
    assert_eq!(edge["inferred"], true);
    let claims = edge["claims"].as_array().expect("claims");
    let claims: Vec<_> = claims
        .iter()
        .map(|c| (&c["source"], &c["detail"]))
        .collect();
    assert_eq!(
        claims,
        [
            (&json!("naming_rule"), &json!("designspark:Board Outline")),
            (
                &json!("geometry_evidence"),
                &json!("closed_outline_encloses_known_copper")
            ),
        ]
    );
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["width_nm"], 40_000_000);
    assert_eq!(outline["height_nm"], 30_000_000);
    assert_eq!(outline["source"], "profile_layer");
    assert_eq!(outline["inferred"], true);

    let conflict = diags(&out, "layer_role_conflict");
    assert_eq!(conflict.len(), 1);
    assert_eq!(conflict[0]["chosen"], Value::Null);
    assert_eq!(
        resolve_values(conflict[0]),
        [
            format!("pkg/{EDGE}=Profile:NP"),
            format!("pkg/{EDGE}=Other")
        ]
    );
    let message = conflict[0]["message"].as_str().expect("message");
    assert!(
        message.contains("(2 of 2 copper layers checked)"),
        "{message}"
    );
    assert!(!message.contains("not checked"), "{message}");
    for code in ["layer_role_unknown", "layer_outline_missing"] {
        assert_eq!(diags(&out, code).len(), 0, "{code}");
    }
}

/// 一层铜不可测、其余可测：仍推断，诊断写明没有检查的层。
#[test]
fn designspark_outline_skips_unknown_copper() {
    type Edit = fn(&str) -> String;
    let rows: [(&str, Edit); 4] = [
        ("no units", |t| t.replace("%MOMM*%\n", "")),
        ("negative", |t| {
            t.replace(
                SETUP,
                &format!("G04 #@! TF.FilePolarity,Negative *\n{SETUP}"),
            )
        }),
        ("invalid region", |t| {
            t.replace(
                "M02*",
                "G36*\nX12000000Y12000000D02*\nX13000000D01*\nX12000000D01*\nG37*\nM02*",
            )
        }),
        ("no end", |t| t.replace("M02*\n", "")),
    ];
    for (row, edit) in rows {
        let out = inspect(&edited(designspark_board(), BOTTOM, edit));
        assert_eq!(layer(&out, EDGE)["inferred"], true, "{row}");
        assert_eq!(out["data"]["board"]["outline"]["inferred"], true, "{row}");
        let conflict = diags(&out, "layer_role_conflict");
        assert_eq!(conflict.len(), 1, "{row}");
        let message = conflict[0]["message"].as_str().expect("message");
        assert!(
            message.contains("(1 of 2 copper layers checked)"),
            "{row}: {message}"
        );
        let (_, unchecked) = message.split_once("; ").expect("a second part");
        assert!(unchecked.starts_with("1 "), "{row}: {unchecked}");
        assert!(unchecked.contains("not checked"), "{row}: {unchecked}");
        assert!(unchecked.contains(BOTTOM), "{row}: {unchecked}");
        assert!(!unchecked.contains(TOP), "{row}: {unchecked}");
    }
}

#[test]
fn designspark_outline_confirmed() {
    let role = layer_role(EDGE, "Profile:NP");
    let out = inspect_with(&designspark_board(), &[role]);
    assert_eq!(layer(&out, EDGE)["inferred"], false);
    assert_eq!(layer(&out, EDGE)["role_source"], "user_override");
    let outline = &out["data"]["board"]["outline"];
    assert_eq!(outline["width_nm"], 40_000_000);
    assert_eq!(outline["height_nm"], 30_000_000);
    assert_eq!(outline["inferred"], false);
    assert_eq!(diags(&out, "layer_role_conflict").len(), 0);
}

/// 证明不了，或文件不是唯一的候选：角色保持 unknown，没有板框。
#[test]
fn designspark_outline_not_inferred() {
    let board = rect(0, 0, 40, 30);
    let line = |y: u32| format!("D10*\nX0Y{y}000000D02*\nX40000000D01*\n");
    let with_edge = |edge: &str| designspark_with(&pad(10, 10), edge);
    let with_top = |top: &str| designspark_with(top, &board);
    let no_units = |t: &str| t.replace("%MOMM*%\n", "");
    let size = json!({
        "Header": {"GenerationSoftware": {"Vendor": "Test"}},
        "GeneralSpecs": {"Size": {"X": 40, "Y": 30}},
    });
    let rows = [
        ("open", with_edge(&(line(0) + &line(30)))),
        ("dimension line", with_edge(&(board.clone() + &line(35)))),
        (
            "frame around the board",
            with_edge(&(board.clone() + &rect(1, 1, 39, 29) + &rect(2, 2, 60, 60))),
        ),
        (
            "nested frame",
            with_edge(&(board.clone() + &rect(50, 50, 60, 60))),
        ),
        ("copper outside", with_top(&pad(50, 10))),
        ("copper on the outline", with_top(&pad(40, 10))),
        (
            "no copper layer",
            files([
                (
                    "x - Top Mask.gbr",
                    designspark("Soldermask,Top", &pad(5, 5)),
                ),
                (EDGE, designspark("", &board)),
            ]),
        ),
        (
            "no measurable copper",
            edited(edited(designspark_board(), TOP, no_units), BOTTOM, no_units),
        ),
        (
            "other generator",
            edited(designspark_board(), EDGE, |t| {
                t.replace("DesignSpark", "Other")
            }),
        ),
        (
            "invalid declaration",
            edited(designspark_board(), EDGE, |t| {
                t.replace(
                    "TF.Part,Single*",
                    "TF.Part,Single*\nG04 #@! TF.FileFunction,Outline*",
                )
            }),
        ),
        (
            "another unknown layer",
            with(
                designspark_board(),
                [("y.gbr", designspark("", &pad(5, 5)))],
            ),
        ),
        (
            "GM2",
            with(designspark_board(), [("x.GM2", gerber("", &board))]),
        ),
        (
            "two outlines",
            with(
                designspark_board(),
                [(
                    "y - Board Outline.gbr",
                    designspark("", &rect(0, 0, 41, 30)),
                )],
            ),
        ),
        (
            "outline without end",
            edited(designspark_board(), EDGE, |t| t.replace("M02*\n", "")),
        ),
        (
            "empty copper file",
            edited(designspark_board(), BOTTOM, |_| String::new()),
        ),
        (
            "copper file with other content",
            edited(designspark_board(), BOTTOM, |_| {
                "<html></html>\n".to_owned()
            }),
        ),
        (
            "copper file dropped as a duplicate",
            with(
                designspark_board(),
                [
                    ("a.GTS", designspark("", &pad(50, 10))),
                    ("x - Inner.gbr", designspark("", &pad(50, 10))),
                ],
            ),
        ),
        (
            "second outline not recognized",
            with(
                designspark_board(),
                [("y - Board Outline.gbr", String::new())],
            ),
        ),
        (
            "gbrjob size",
            with(designspark_board(), [("x.gbrjob", size.to_string())]),
        ),
    ];
    for (row, files) in rows {
        let out = inspect(&files);
        assert_eq!(layer(&out, EDGE)["role"], "unknown", "{row}");
        assert_eq!(layer(&out, EDGE)["inferred"], false, "{row}");
        assert_eq!(unknown_diag(&out, EDGE)["message"], NO_SOURCE, "{row}");
        let outline = &out["data"]["board"]["outline"];
        if row == "gbrjob size" {
            assert_eq!(outline["source"], "gbrjob");
            assert_eq!(outline["inferred"], false);
            continue;
        }
        assert_eq!(outline, &Value::Null, "{row}");
        let missing = diags(&out, "layer_outline_missing");
        assert_eq!(missing.len(), 1, "{row}");
        assert_eq!(missing[0]["message"], NO_OUTLINE, "{row}");
        assert_eq!(
            missing[0]["affected_outputs"],
            json!(["board:board/outline"]),
            "{row}"
        );
    }
}

/// 丢弃的重复文件不是铜层，或就是已检查的那一层：不影响推断。
#[test]
fn designspark_outline_with_settled_duplicates() {
    let mask = || designspark("Soldermask,Top", &pad(5, 5));
    let board = with(
        designspark_board(),
        [
            ("copy.gbr", designspark("Copper,L1,Top", &pad(10, 10))),
            ("a.gbr", mask()),
            ("b.gbr", mask()),
            ("a.txt", "notes\n".to_owned()),
            ("b.txt", "notes\n".to_owned()),
        ],
    );
    let out = inspect(&board);
    assert_eq!(diags(&out, "ingest_duplicate_content").len(), 3);
    assert_eq!(layer(&out, EDGE)["inferred"], true);
    assert_eq!(copper_count(&out), 2);
}

/// 因文件头与文件名矛盾或混有其他内容而不采用文件名时，layer_role_unknown 的说明。
const NAME_CONTRADICTED: &str = "the file name is not used because the content stated in the file \
     header contradicts it or is mixed with other content";

/// 文件头与文件名矛盾：name 的角色未知，layer_role_unknown 的消息含 reason 与矛盾的说明，并指向文件头注释。
fn assert_name_rejected(out: &Value, name: &str, reason: &str, row: &str) {
    assert_eq!(out["status"], "blocked", "{row}");
    assert_eq!(layer(out, name)["role"], "unknown", "{row}");
    let diag = unknown_diag(out, name);
    let message = diag["message"].as_str().expect("message");
    assert!(message.contains(reason), "{row}: {message}");
    assert!(message.contains(NAME_CONTRADICTED), "{row}: {message}");
    assert_ne!(diag["spans"][0]["byte_end"], 0, "{row}");
}

/// 底片写明的内容与铜层文件名矛盾：不采用文件名，这张底片可能是任何铜层，叠层与层数为 null。
#[test]
fn allegro_film_contradicting_its_file_name() {
    let both_sides = allegro_head(&["ETCH/TOP", "ETCH/BOTTOM"]);
    let with_mask = allegro_head(&["ETCH/TOP", "PIN/SOLDERMASK_TOP"]);
    let negative_top = allegro_head(&["ETCH/TOP"]).replace("Positive", "Negative");
    for (row, name, head, reason) in [
        (
            "both sides",
            "b.GTL",
            &both_sides,
            "combines a copper layer",
        ),
        ("with mask", "b.GTL", &with_mask, "combines a copper layer"),
        ("other side", "b.GBL", &negative_top, "Mode line"),
    ] {
        let film = gerber(head, &pad(3, 5));
        let out = inspect(&outlined(edited(protel_board(), name, |_| film.clone())));
        assert_name_rejected(&out, name, reason, row);
        assert_stack_open(&out, &[name], row);
    }

    // 没有别的铜层：层数未知，与没有铜层的包相同
    let film = gerber(&both_sides, &pad(3, 5));
    let out = inspect(&outlined(files([("b.GTL", film)])));
    assert_name_rejected(&out, "b.GTL", "combines a copper layer", "no other copper");
    assert_eq!(copper_count(&out), &Value::Null);
    assert_eq!(diags(&out, "layer_copper_missing").len(), 1);
}

/// 底片没有 ETCH，写明的是多种阻焊、钢网、丝印或装配，而文件名是铜层：同样矛盾。
#[test]
fn allegro_film_without_etch_named_as_copper() {
    let masks = allegro_head(&["PIN/SOLDERMASK_TOP", "PIN/SOLDERMASK_BOTTOM"]);
    let paste_and_legend = allegro_head(&[
        "PIN/TOP",
        "PIN/PASTEMASK_BOTTOM",
        "REF DES/SILKSCREEN_BOTTOM",
    ]);
    let assembly = allegro_head(&["PIN/TOP", "PACKAGE GEOMETRY/ASSEMBLY_TOP"]);
    for (row, name, head, reason) in [
        ("both masks", "b.GTL", &masks, "combines several mask"),
        (
            "paste and legend",
            "b.GBL",
            &paste_and_legend,
            "combines several mask",
        ),
        ("assembly", "b.GTL", &assembly, "contains pads"),
    ] {
        let film = gerber(head, &pad(3, 5));
        let out = inspect(&outlined(edited(protel_board(), name, |_| film.clone())));
        assert_name_rejected(&out, name, reason, row);
        assert_stack_open(&out, &[name], row);
    }
}

/// X2 声明的铜层已经齐全，而文件名为铜层的底片与文件头矛盾：不能当作无关的文件，叠层仍为 null。
#[test]
fn closed_stack_stays_open_for_contradicting_copper_film() {
    let head = allegro_head(&["ETCH/TOP", "ETCH/BOTTOM"]);
    let out = inspect(&outlined(files([
        ("a.GTL", x2("Copper,L1,Top", 1)),
        ("x.gbr", x2("Copper,L2,Bot", 2)),
        ("a.GBL", gerber(&head, &pad(3, 5))),
    ])));
    assert_name_rejected(&out, "a.GBL", "combines a copper layer", "a.GBL");
    assert_stack_open(&out, &["a.GBL"], "a.GBL");
}

/// 混合底片的角色不能确定时，也不按 .GKO / .GM<n> 当作板框。
#[test]
fn mixed_outline_film_is_not_the_outline() {
    let [dimension, outline] = MIXED_OUTLINE;
    let undecided = allegro_head(&[dimension, outline, "ROUTE KEEPOUT/ALL"]);
    let negative = allegro_head(&MIXED_OUTLINE).replace("Positive", "Negative");
    for (name, head, reason) in [
        ("b.GKO", &undecided, "does not determine"),
        ("b.GM1", &undecided, "does not determine"),
        ("b.GM2", &undecided, "does not determine"),
        ("b.GKO", &negative, "Mode line"),
    ] {
        let film = gerber(head, &(rect(0, 0, 40, 30) + &rect(1, 1, 55, 55)));
        let out = inspect(&with(protel_board(), [(name, film)]));
        assert_name_rejected(&out, name, reason, name);
        assert_eq!(out["data"]["board"]["outline"], Value::Null, "{name}");
        assert_eq!(diags(&out, "layer_outline_missing").len(), 1, "{name}");
        let text = out["diagnostics"].to_string();
        assert!(!text.contains("Profile:NP"), "{name}: {text}");
    }
}

/// 文件头不能确定角色而与文件名不矛盾：采用文件名，另报一条不阻断的 layer_role_conflict 说明原因。
#[test]
fn undecided_film_keeps_a_compatible_file_name() {
    let negative = |layers: &[&str]| allegro_head(layers).replace("Positive", "Negative");
    let mask_and_paste = [
        "PIN/SOLDERMASK_TOP",
        "PIN/PASTEMASK_TOP",
        "BOARD GEOMETRY/OUTLINE",
    ];
    let film = |head: &str| gerber(head, &pad(3, 5));
    let outline = gerber(&negative(&["BOARD GEOMETRY/OUTLINE"]), &rect(0, 0, 40, 30));
    // 负片另有图像极性不能确定的阻断
    for (name, text, role, index, status) in [
        (
            "b.G1",
            film(&negative(&["PIN/L2", "ETCH/L2"])),
            "copper_inner",
            Some(2),
            "blocked",
        ),
        (
            "b.GTS",
            film(&allegro_head(&mask_and_paste[..2])),
            "soldermask_top",
            None,
            "ok",
        ),
        (
            "b.GTS",
            film(&allegro_head(&mask_and_paste)),
            "soldermask_top",
            None,
            "ok",
        ),
        (
            "b.GTS",
            film(&negative(&["PIN/SOLDERMASK_TOP"])),
            "soldermask_top",
            None,
            "blocked",
        ),
        ("b.GKO", outline, "profile", None, "blocked"),
    ] {
        let board = with(protel_board(), [(name, text)]);
        let board = if name == "b.GKO" {
            board
        } else {
            outlined(board)
        };
        let out = inspect(&board);
        assert_eq!(out["status"], status, "{name}");
        let polarity = diags(&out, "gerber_image_polarity_negative");
        let blocked: Vec<&Value> = polarity.iter().map(|d| &d["affected_outputs"]).collect();
        let expected = json!([format!("file:pkg/{name}/image_polarity")]);
        let expected = if status == "ok" {
            vec![]
        } else {
            vec![&expected]
        };
        assert_eq!(blocked, expected, "{name}");
        assert_eq!(layer(&out, name)["role"], role, "{name}");
        assert_eq!(layer(&out, name)["copper_index"], json!(index), "{name}");
        assert_eq!(copper_count(&out), if index.is_some() { 3 } else { 2 });
        let size = &out["data"]["board"]["outline"];
        assert_eq!(size["width_nm"], 40_000_000, "{name}");
        assert_eq!(size["height_nm"], 30_000_000, "{name}");
        let found = diags(&out, "layer_role_conflict");
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(found[0]["affected_outputs"], json!([]), "{name}");
        assert_eq!(found[0]["chosen"], Value::Null, "{name}");
        // 先是文件，后是文件头注释
        let spans = found[0]["spans"].as_array().expect("spans");
        let path = format!("pkg/{name}");
        assert!(spans.iter().all(|s| s["path"] == path), "{name}");
        let ends: Vec<bool> = spans.iter().map(|s| s["byte_end"] == 0).collect();
        assert_eq!(ends, [true, false], "{name}");
    }

    // 反例：文件头能确定角色，有 X2 声明，或文件头不写明内容（PADS）
    let decided = with(
        protel_board(),
        [
            ("b.GTS", film(&allegro_head(&["PIN/SOLDERMASK_TOP"]))),
            (
                "b.GKO",
                gerber(
                    &allegro_head(&["BOARD GEOMETRY/OUTLINE"]),
                    &rect(0, 0, 40, 30),
                ),
            ),
        ],
    );
    let both_sides = allegro_head(&["ETCH/TOP", "ETCH/BOTTOM"]);
    let declared = files([
        (
            "b.GTL",
            film(&(both_sides + &file_function("Copper,L1,Top"))),
        ),
        ("b.GBL", x2("Copper,L2,Bot", 2)),
    ]);
    let without_content = files([("b.GTL", pads(1)), ("b.GBL", pads(2))]);
    for (row, files) in [
        ("decided", decided),
        ("X2", outlined(declared)),
        ("PADS", outlined(without_content)),
    ] {
        let out = inspect(&files);
        assert_eq!(out["status"], "ok", "{row}");
        assert_eq!(layer(&out, "b.GTL")["role"], "copper_top", "{row}");
        assert_eq!(copper_count(&out), 2, "{row}");
        for code in ["layer_role_conflict", "layer_role_unknown"] {
            assert_eq!(diags(&out, code).len(), 0, "{row}: {code}");
        }
    }
}

/// 每行为一块好的两层板加一张不能确定角色的底片。
#[test]
fn allegro_undecided_films() {
    let head = |layers: &[&str]| allegro_head(layers);
    let good = head(&["ETCH/L2"]);
    let etch_and = |other: &str| head(&["ETCH/TOP", "PIN/TOP", other]);
    let filler = "G04 filler*\n".repeat(257);
    let long = format!("ETCH/{}", "L".repeat(100_000));
    let rows = [
        ("no end", good.replace(END, "")),
        ("no begin", good.replace(BEGIN, "")),
        (
            "end before begin",
            format!("{END}{}", good.replace(END, "")),
        ),
        ("two records", format!("{good}{}", head(&["ETCH/L3"]))),
        (
            "nested begin",
            good.replace(MODE, &format!("{MODE}{BEGIN}")),
        ),
        ("negative", good.replace("Positive", "Negative")),
        ("no mode", good.replace(MODE, "")),
        ("two modes", good.replace(MODE, &format!("{MODE}{MODE}"))),
        ("no layer", head(&[])),
        ("no class", head(&["ETCH/L2", "TOP"])),
        ("empty subclass", head(&["ETCH/L2", "PIN/"])),
        (
            "too many comments",
            good.replace(MODE, &format!("{filler}{MODE}")),
        ),
        ("long subclass", head(&["ETCH/L2", &long])),
        ("top and bottom", etch_and("ETCH/BOTTOM")),
        ("two inner", head(&["ETCH/L2", "ETCH/L3"])),
        ("pins of the other side", etch_and("PIN/BOTTOM")),
        ("copper and mask", etch_and("PIN/SOLDERMASK_TOP")),
        (
            "copper and assembly",
            etch_and("PACKAGE GEOMETRY/ASSEMBLY_TOP"),
        ),
        ("pins only", head(&["PIN/TOP", "VIA CLASS/TOP"])),
        (
            "legend and mask",
            head(&["REF DES/SILKSCREEN_TOP", "PIN/SOLDERMASK_TOP"]),
        ),
        ("unlisted class", head(&["ROUTE KEEPOUT/ALL"])),
    ];
    for (row, head) in rows {
        let bad = gerber(&head, &pad(3, 5));
        let out = inspect(&with(allegro_board(), [("c.art", bad)]));
        assert_undecided(&out, "c.art", row);
        assert_stack_open(&out, &["c.art"], row);
        assert_eq!(layer(&out, "a.art")["role"], "copper_top", "{row}");
    }
}

/// 写明 ETCH 的底片总是可能的铜层，不看文件名像什么、是不是负片、是否还有丝印或装配内容，顶层与底层都由 X2
/// 写明时也是。
#[test]
fn film_stating_etch_may_be_copper() {
    let negative = allegro_head(&["ETCH/GND"]).replace("Positive", "Negative");
    let no_mode = allegro_head(&["ETCH/GND"]).replace(MODE, "");
    let silk = allegro_head(&["ETCH/TOP", "REF DES/SILKSCREEN_TOP"]);
    let assembly = allegro_head(&["ETCH/TOP", "PACKAGE GEOMETRY/ASSEMBLY_TOP"]);
    let complete = files([
        ("t.gbr", x2("Copper,L1,Top", 1)),
        ("u.gbr", x2("Copper,L2,Bot", 2)),
    ]);
    for (row, board, name, head) in [
        ("negative GTS", plain_board(), "b.GTS", &negative),
        ("negative GM2", plain_board(), "b.GM2", &negative),
        ("negative GML", plain_board(), "b.GML", &negative),
        ("no mode", plain_board(), "b.GM2", &no_mode),
        ("with silkscreen", plain_board(), "b.GTO", &silk),
        ("with assembly", plain_board(), "b.GM2", &assembly),
        ("X2 complete", complete, "b.GM2", &negative),
    ] {
        assert_eq!(copper_count(&inspect(&outlined(board.clone()))), 2, "{row}");
        let film = gerber(head, &pad(3, 5));
        let out = inspect(&outlined(with(board, [(name, film)])));
        assert_eq!(out["status"], "blocked", "{row}");
        assert_eq!(layer(&out, name)["role"], "unknown", "{row}");
        assert_stack_open(&out, &[name], row);
    }
}

/// 记录完整且写明没有铜的底片，在铜层角色都已确认时不影响层数；铜层取自 Allegro 文件头时仍阻断。
#[test]
fn film_stating_no_copper_keeps_a_confirmed_stack() {
    let mask_and_paste = allegro_head(&["PIN/SOLDERMASK_TOP", "PIN/PASTEMASK_TOP"]);
    let negative = allegro_head(&["PIN/SOLDERMASK_TOP"]).replace("Positive", "Negative");
    let film = |head: &str| gerber(head, &pad(3, 5));
    let polarity = "gerber_image_polarity_negative";
    for (row, head, status, blocking) in [
        ("mask and paste", &mask_and_paste, "ok", vec![]),
        ("negative mask", &negative, "blocked", vec![polarity]),
    ] {
        let board = with(plain_board(), [("b.gbr", film(head))]);
        let out = inspect(&outlined(board));
        assert_eq!(layer(&out, "b.gbr")["role"], "unknown", "{row}");
        assert_eq!(copper_count(&out), 2, "{row}");
        assert_ne!(out["data"]["board"]["stackup"], Value::Null, "{row}");
        assert_eq!(out["status"], status, "{row}");
        let found = out["diagnostics"].as_array().expect("diagnostics");
        let found: Vec<&Value> = found
            .iter()
            .filter(|d| d["affected_outputs"] != json!([]))
            .map(|d| &d["code"])
            .collect();
        assert_eq!(found, blocking, "{row}");
    }

    // 反例：铜层只由文件头认出，或底片还有未写明 ETCH 的导体内容、记录不完整
    let board = with(allegro_board(), [("c.art", film(&mask_and_paste))]);
    assert_stack_open(&inspect(&outlined(board)), &["c.art"], "unconfirmed");
    let layers = ["PIN/SOLDERMASK_TOP", "PIN/PASTEMASK_TOP", "CONDUCTOR/GND"];
    for (row, head) in [
        ("conductor", allegro_head(&layers)),
        ("no end", mask_and_paste.replace(END, "")),
    ] {
        let board = with(plain_board(), [("b.gbr", film(&head))]);
        assert_stack_open(&inspect(&outlined(board)), &["b.gbr"], row);
    }
}

/// 没有 Allegro 的 File Origin：规则不适用，诊断与没有任何来源时逐字相同。
#[test]
fn allegro_without_file_origin() {
    for origin in ["", "G04 File Origin:  Other CAM 1.0*\n"] {
        let top = etch("TOP", 1).replace(ORIGIN, origin);
        let out = inspect(&files([("a.art", top)]));
        assert_eq!(layer(&out, "a.art")["role"], "unknown");
        let diag = unknown_diag(&out, "a.art");
        assert_eq!(diag["message"], NO_SOURCE);
        assert_eq!(diag["id"], "layer_role_unknown@pkg/a.art:0");
    }
}

#[test]
fn allegro_inner_names_without_unique_order() {
    let undecided = gerber(&allegro_head(&["PIN/TOP"]), &pad(9, 9));
    let two_tops = etch("TOP", 9);
    let rows = [
        ("no digits", allegro_stack(&["GND", "PWR"])),
        ("numbered from 1", allegro_stack(&["GND1", "PWR2"])),
        ("two orders", allegro_stack(&["L2_GND03", "L3_SIG02"])),
        ("two notations", allegro_stack(&["L2_GND", "PWR03"])),
        ("other numbers", allegro_stack(&["PWR03_IN2", "GND02_IN3"])),
        ("voltages", allegro_stack(&["PWR_3V3", "PWR_2V5"])),
        ("voltage and number", allegro_stack(&["VCC3V3", "GND2"])),
        ("voltage decimals", allegro_stack(&["PWR_5V2", "PWR_4V3"])),
        ("split voltages", allegro_stack(&["VCC_3_3", "VCC_2_5"])),
        ("voltages before V", allegro_stack(&["P3_3V", "P2_5V"])),
        ("rail numbers", allegro_stack(&["VDD_3", "VDD_2"])),
        ("voltages after L", allegro_stack(&["L3V3", "L2V5"])),
        ("gap", allegro_stack(&["L2", "L4"])),
        (
            "undecided film",
            with(allegro_stack(&["L2", "L3"]), [("x.art", undecided)]),
        ),
        (
            "two top layers",
            with(allegro_stack(&["L2", "L3"]), [("x.art", two_tops)]),
        ),
        (
            "no bottom layer",
            files([
                ("a.art", etch("TOP", 1)),
                ("m0.art", etch("L2", 3)),
                ("m1.art", etch("L3", 4)),
            ]),
        ),
    ];
    for (row, files) in rows {
        let out = inspect(&files);
        for name in ["m0.art", "m1.art"] {
            assert_eq!(
                identity(&out, name),
                json!([
                    "copper_inner",
                    null,
                    "g04_metadata",
                    "allegro:ETCH/<name>",
                    "medium"
                ]),
                "{row}"
            );
        }
        assert_eq!(copper_count(&out), &Value::Null, "{row}");
        assert_eq!(out["data"]["board"]["stackup"], Value::Null, "{row}");
        let open = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 1, "{row}");
    }
}

/// 文件头与其他来源矛盾：X2 与 gbrjob 优先，弱文件名规则让位，同级的文件名规则阻断角色。
#[test]
fn header_conflicts() {
    let conflict = |out: &Value| {
        let found = diags(out, "layer_role_conflict");
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].clone()
    };

    let x2 = etch("TOP", 1).replace(SETUP, &format!("%TF.FileFunction,Copper,L2,Bot*%\n{SETUP}"));
    let out = inspect(&files([("a.art", x2)]));
    assert_eq!(
        identity(&out, "a.art"),
        json!(["copper_bottom", 2, "x2_attribute", "Copper,L2,Bot", "high"])
    );
    assert_ne!(conflict(&out)["chosen"], Value::Null);

    let job = json!({
        "Header": {"GenerationSoftware": {"Vendor": "Test"}},
        "GeneralSpecs": {},
        "FilesAttributes": [{"Path": "a.art", "FileFunction": "Copper,L2,Bot"}],
    });
    let out = inspect(&files([
        ("a.art", etch("TOP", 1)),
        ("x.gbrjob", job.to_string()),
    ]));
    assert_eq!(
        identity(&out, "a.art"),
        json!(["copper_bottom", 2, "gbrjob", "Copper,L2,Bot", "high"])
    );
    assert_eq!(conflict(&out)["chosen"], Value::Null);

    let out = inspect(&files([("a.GKO", etch("TOP", 1))]));
    assert_eq!(
        identity(&out, "a.GKO"),
        json!([
            "copper_top",
            1,
            "g04_metadata",
            "allegro:ETCH/TOP",
            "medium"
        ])
    );
    assert_eq!(conflict(&out)["chosen"], Value::Null);

    let out = inspect(&files([("a.GBL", etch("TOP", 1))]));
    assert_eq!(layer(&out, "a.GBL")["role"], Value::Null);
    let ambiguous = diags(&out, "layer_role_ambiguous");
    assert_eq!(ambiguous.len(), 1);
    assert_eq!(
        ambiguous[0]["affected_outputs"],
        json!(["layer:pkg/a.GBL/role", "board:board/copper_layer_count"])
    );

    // 相容的来源不冲突
    let out = inspect(&files([("a.GTL", etch("TOP", 1))]));
    assert_eq!(layer(&out, "a.GTL")["role_source"], "g04_metadata");
    assert_eq!(layer(&out, "a.GTL")["conflicted"], false);
}

#[test]
fn pads_two_layer_board() {
    let out = inspect(&with(
        pads_board(),
        [
            ("Top_soldermask.pho", pads(3)),
            ("Bottom_soldermask.pho", pads(4)),
            ("Top_pastemask.pho", pads(5)),
            ("Bottom_pastemask.pho", pads(6)),
            ("Top_silkscreen.pho", pads(7)),
            ("Bottom_silkscreen.pho", pads(8)),
        ],
    ));
    assert_eq!(copper_count(&out), 2);
    for (name, role, index, rule) in [
        ("01_top.pho", "copper_top", json!(1), "top"),
        ("bottom.pho", "copper_bottom", Value::Null, "bottom"),
        (
            "Top_soldermask.pho",
            "soldermask_top",
            Value::Null,
            "top_soldermask",
        ),
        (
            "Bottom_soldermask.pho",
            "soldermask_bottom",
            Value::Null,
            "bottom_soldermask",
        ),
        (
            "Top_pastemask.pho",
            "paste_top",
            Value::Null,
            "top_pastemask",
        ),
        (
            "Bottom_pastemask.pho",
            "paste_bottom",
            Value::Null,
            "bottom_pastemask",
        ),
        (
            "Top_silkscreen.pho",
            "legend_top",
            Value::Null,
            "top_silkscreen",
        ),
        (
            "Bottom_silkscreen.pho",
            "legend_bottom",
            Value::Null,
            "bottom_silkscreen",
        ),
    ] {
        assert_eq!(
            identity(&out, name),
            json!([role, index, "naming_rule", format!("pads:{rule}"), "low"])
        );
    }
    assert_eq!(
        claim_text(&pads_board(), "bottom.pho"),
        "G04 PADS 9.5 Build Number: 000000 generated Gerber (RS-274-X) file*"
    );
}

#[test]
fn pads_unclear_names() {
    for name in ["bot.pho", "top_copper.pho", "inner1.pho", "02_gnd.pho"] {
        let out = inspect(&with(pads_board(), [(name, pads(3))]));
        assert_undecided(&out, name, name);
        assert_stack_open(&out, &[name], name);
    }

    // 同一侧有两个：都不认
    let out = inspect(&with(pads_board(), [("02_top.pho", pads(3))]));
    assert_undecided(&out, "01_top.pho", "first");
    assert_undecided(&out, "02_top.pho", "second");
    assert_eq!(layer(&out, "bottom.pho")["role"], "copper_bottom");
    assert_stack_open(&out, &["01_top.pho", "02_top.pho"], "two top files");

    // 没有 PADS 文件头：规则不适用
    let out = inspect(&files([("top.pho", gerber("G04 other*\n", &pad(1, 1)))]));
    assert_eq!(layer(&out, "top.pho")["role"], "unknown");
    let diag = unknown_diag(&out, "top.pho");
    assert_eq!(diag["message"], NO_SOURCE);
    assert_eq!(diag["id"], "layer_role_unknown@pkg/top.pho:0");
}

/// DipTrace 内层的 [`identity`]。
fn diptrace_inner(index: Option<u32>) -> Value {
    json!(["copper_inner", index, "naming_rule", "diptrace:G<n>", "low"])
}

/// 内层从 2 起编号的四层板：n 就是叠层序号，不是 Altium 的 n + 1。
#[test]
fn diptrace_four_layer_board() {
    let files = diptrace_stack(&[2, 3]);
    let out = inspect(&files);
    assert_eq!(identity(&out, "in0.g2"), diptrace_inner(Some(2)));
    assert_eq!(identity(&out, "in1.g3"), diptrace_inner(Some(3)));
    assert_eq!(copper_count(&out), 4);
    let stackup = out["data"]["board"]["stackup"].as_array().expect("stackup");
    let paths: Vec<&Value> = stackup.iter().map(|l| &l["path"]).collect();
    assert_eq!(
        paths,
        ["pkg/b.gtl", "pkg/in0.g2", "pkg/in1.g3", "pkg/b.gbl"]
    );
    assert_eq!(claim_text(&files, "in0.g2"), "G04 DipTrace 2.4.0.2*");
    assert_eq!(
        layer(&out, "in0.g2")["claims"],
        json!([{
            "source": "naming_rule",
            "role": "copper_inner",
            "copper_index": 2,
            "detail": "diptrace:G<n>"
        }])
    );
    for code in [
        "layer_role_conflict",
        "layer_role_ambiguous",
        "layer_role_unknown",
        "layer_stackup_order_unknown",
    ] {
        assert_eq!(diags(&out, code).len(), 0, "{code}");
    }
}

/// 从 1 起是第几个内层，从 2 起是叠层序号。
#[test]
fn diptrace_inner_numbers() {
    let rows: [(&[u32], &[u32]); 5] = [
        (&[1], &[2]),
        (&[1, 2], &[2, 3]),
        (&[1, 2, 3, 4], &[2, 3, 4, 5]),
        (&[3, 2], &[3, 2]),
        (&[2, 3, 4, 5], &[2, 3, 4, 5]),
    ];
    for (numbers, expected) in rows {
        let out = inspect(&diptrace_stack(numbers));
        for (i, (n, index)) in numbers.iter().zip(expected).enumerate() {
            let inner = layer(&out, &format!("in{i}.g{n}"));
            assert_eq!(inner["copper_index"], *index, "{numbers:?} {i}");
            assert_eq!(inner["role_detail"], "diptrace:G<n>", "{numbers:?} {i}");
        }
        assert_eq!(copper_count(&out), numbers.len() + 2, "{numbers:?}");
    }
}

/// 主干写成 KiCad 的 In<n>_Cu 时也只按整包编号，不采用主干中的序号。
#[test]
fn diptrace_inner_named_as_kicad() {
    for [first, second] in [
        ["p-In3_Cu.g2", "p-In4_Cu.g3"],
        ["p-In2_Cu.g2", "p-In3_Cu.g3"],
    ] {
        let out = inspect(&with(
            diptrace_stack(&[]),
            [(first, diptrace("", 3)), (second, diptrace("", 4))],
        ));
        assert_eq!(identity(&out, first), diptrace_inner(Some(2)));
        assert_eq!(identity(&out, second), diptrace_inner(Some(3)));
        assert_eq!(copper_count(&out), 4, "{first}");
    }
}

/// 主干写明其他用途的 .g<n> 按主干判定角色，不计为内层，并报 layer_role_conflict。
#[test]
fn diptrace_extension_on_other_layers() {
    let board = || diptrace_stack(&[2, 3]);
    let outline = || gerber(DIPTRACE, &rect(0, 0, 40, 30));
    let mut inner_only = board();
    inner_only.retain(|(name, _)| name.starts_with("in"));
    let sides = [
        ("p-F_Cu.g1", diptrace("", 1)),
        ("p-B_Cu.g4", diptrace("", 2)),
    ];
    let rows = [
        (
            with(board(), [("p-F_Mask.g1", diptrace("", 9))]),
            &[("p-F_Mask.g1", "soldermask_top", "kicad:F_Mask")][..],
        ),
        (
            with(board(), [("p-Edge_Cuts.g1", outline())]),
            &[("p-Edge_Cuts.g1", "profile", "kicad:Edge_Cuts")],
        ),
        (
            with(board(), [("p-Edge_Cuts.g4", outline())]),
            &[("p-Edge_Cuts.g4", "profile", "kicad:Edge_Cuts")],
        ),
        (
            with(inner_only, sides),
            &[
                ("p-F_Cu.g1", "copper_top", "kicad:F_Cu"),
                ("p-B_Cu.g4", "copper_bottom", "kicad:B_Cu"),
            ],
        ),
    ];
    for (files, others) in rows {
        let out = inspect(&files);
        for (name, role, rule) in others {
            assert_eq!(layer(&out, name)["role"], *role, "{name}");
            assert_eq!(layer(&out, name)["role_detail"], *rule, "{name}");
        }
        let row = others[0].0;
        assert_eq!(identity(&out, "in0.g2"), diptrace_inner(Some(2)), "{row}");
        assert_eq!(identity(&out, "in1.g3"), diptrace_inner(Some(3)), "{row}");
        assert_eq!(copper_count(&out), 4, "{row}");
        let conflicts = diags(&out, "layer_role_conflict");
        assert_eq!(conflicts.len(), others.len(), "{row}");
        let open = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 0, "{row}");
    }
}

/// 两条层功能互相矛盾的钻孔文件。
const UNDECIDED_DRILL: &str =
    "M48\n;#@! TF.FileFunction,Plated,1,4,PTH\n;#@! TF.FileFunction,NonPlated,1,4,NPTH\n\
     METRIC,TZ\nT1C0.3\n%\nT1\nX5000Y5000\nM30\n";

/// 角色不能确定的钻孔文件不会是铜层，不影响编号。
#[test]
fn diptrace_numbers_with_undecided_drill() {
    let out = inspect(&with(
        diptrace_stack(&[2, 3]),
        [("d.drl", UNDECIDED_DRILL.to_owned())],
    ));
    assert_eq!(layer(&out, "d.drl")["role"], Value::Null);
    assert_eq!(identity(&out, "in0.g2"), diptrace_inner(Some(2)));
    assert_eq!(identity(&out, "in1.g3"), diptrace_inner(Some(3)));
}

/// 整包的编号不能唯一确定序号：DipTrace 内层都没有序号，叠层与铜层数为 null。
#[test]
fn diptrace_undecided_numbers() {
    let board = || diptrace_stack(&[2, 3]);
    let without = |name: &str| {
        let mut files = board();
        files.retain(|(n, _)| n != name);
        files
    };
    let two_boards = files([
        ("p1/b.gtl", diptrace("", 1)),
        ("p1/b.gbl", diptrace("", 2)),
        ("p1/in0.g2", diptrace("", 3)),
        ("p1/in1.g3", diptrace("", 4)),
        ("p2/b.gtl", diptrace("", 5)),
        ("p2/b.gbl", diptrace("", 6)),
        ("p2/in0.g2", diptrace("", 7)),
        ("p2/in1.g3", diptrace("", 8)),
    ]);
    let pair: &[&str] = &["in0.g2", "in1.g3"];
    let rows = [
        ("one layer", diptrace_stack(&[2]), &["in0.g2"][..]),
        (
            "odd layer count",
            diptrace_stack(&[2, 3, 4]),
            &["in0.g2", "in1.g3", "in2.g4"],
        ),
        ("from 3", diptrace_stack(&[3, 4]), &["in0.g3", "in1.g4"]),
        (
            "from 3, named as KiCad",
            with(
                diptrace_stack(&[]),
                [
                    ("p-In2_Cu.g3", diptrace("", 3)),
                    ("p-In3_Cu.g4", diptrace("", 4)),
                ],
            ),
            &["p-In2_Cu.g3", "p-In3_Cu.g4"],
        ),
        (
            "gap after 2",
            diptrace_stack(&[2, 4]),
            &["in0.g2", "in1.g4"],
        ),
        (
            "gap after 1",
            diptrace_stack(&[1, 3]),
            &["in0.g1", "in1.g3"],
        ),
        (
            "same number",
            diptrace_stack(&[2, 2]),
            &["in0.g2", "in1.g2"],
        ),
        ("no top layer", without("b.gtl"), pair),
        ("no bottom layer", without("b.gbl"), pair),
        (
            "two top layers",
            with(board(), [("c.gtl", diptrace("", 9))]),
            pair,
        ),
        (
            "two bottom layers",
            with(board(), [("c.gbl", diptrace("", 9))]),
            pair,
        ),
        (
            "plane layer",
            with(board(), [("p.gp1", diptrace("", 9))]),
            pair,
        ),
        (
            "inner layer of another generator",
            with(board(), [("in2.g4", gerber("", &pad(9, 5)))]),
            pair,
        ),
        // 没有文件头的 .g2 按 Altium 为 3，与从 1 起的编号相符，但它的读法没有依据
        (
            "one of two inner layers without the header",
            with(diptrace_stack(&[1]), [("x.g2", gerber("", &pad(9, 5)))]),
            &["in0.g1"],
        ),
        (
            "inner layer named otherwise",
            with(
                board(),
                [("i.gbr", diptrace(&file_function("Copper,L4,Inr"), 9))],
            ),
            pair,
        ),
        // 可能是铜：若是内层，编号就从 1 起
        (
            "layer without a decided role",
            with(
                board(),
                [(
                    "x.g1",
                    diptrace(
                        &format!(
                            "G04 #@! TF.FileFunction,Copper,L2,Inr*\n{}",
                            file_function("Other,Drawing")
                        ),
                        9,
                    ),
                )],
            ),
            pair,
        ),
        (
            "two boards",
            two_boards,
            &["p1/in0.g2", "p1/in1.g3", "p2/in0.g2", "p2/in1.g3"],
        ),
        (
            "single file",
            files([("in0.g2", diptrace("", 3))]),
            &["in0.g2"],
        ),
    ];
    for (row, files, inner) in rows {
        let out = inspect(&files);
        for name in inner {
            assert_eq!(identity(&out, name), diptrace_inner(None), "{row} {name}");
        }
        assert_eq!(copper_count(&out), &Value::Null, "{row}");
        assert_eq!(out["data"]["board"]["stackup"], Value::Null, "{row}");
        let open = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 1, "{row}");
        assert_eq!(
            open[0]["affected_outputs"],
            json!(["board:board/stackup", "board:board/copper_layer_count"]),
            "{row}"
        );
    }
}

/// 只声明各文件 FileFunction 的 gbrjob。
fn job_declaring(declared: &[(&str, &str)]) -> String {
    let attributes: Vec<Value> = declared
        .iter()
        .map(|(path, function)| json!({"Path": path, "FileFunction": function}))
        .collect();
    json!({
        "Header": {"GenerationSoftware": {"Vendor": "Test"}},
        "GeneralSpecs": {},
        "FilesAttributes": attributes,
    })
    .to_string()
}

/// files 与 layer_role 覆盖，其中每个 (文件, FileFunction) 由来源 source 声明；X2 写在生成器注释之后。
fn declared_by(
    source: &str,
    mut files: Files,
    declared: &[(&str, &str)],
) -> (Files, Vec<FileOverride>) {
    let mut overrides = Vec::new();
    match source {
        "user_override" => overrides.extend(
            declared
                .iter()
                .map(|(name, function)| layer_role(name, &function.replace(',', ":"))),
        ),
        "gbrjob" => files.push(("x.gbrjob".to_owned(), job_declaring(declared))),
        _ => {
            for (name, function) in declared {
                let head = format!("{DIPTRACE}{}", file_function(function));
                files = edited(files, name, |text| text.replace(DIPTRACE, &head));
            }
        }
    }
    (files, overrides)
}

/// X2 与 gbrjob 仍优先于文件名：与编号一致时其余内层照常编号；矛盾时只取声明的序号，其余内层没有序号，
/// 层数为 null。
#[test]
fn diptrace_declared_layers() {
    let declared = |source: &str, function: &str| {
        let (files, _) = declared_by(source, diptrace_stack(&[2, 3]), &[("in0.g2", function)]);
        files
    };
    for source in ["x2_attribute", "gbrjob"] {
        let agreed = inspect(&declared(source, "Copper,L2,Inr"));
        assert_eq!(
            identity(&agreed, "in0.g2"),
            json!(["copper_inner", 2, source, "Copper,L2,Inr", "high"])
        );
        assert_eq!(identity(&agreed, "in1.g3"), diptrace_inner(Some(3)));
        assert_eq!(copper_count(&agreed), 4, "{source}");
        let conflict = diags(&agreed, "layer_role_conflict");
        assert_eq!(conflict.len(), 0, "{source}");

        let contrary = inspect(&declared(source, "Copper,L3,Inr"));
        assert_eq!(
            identity(&contrary, "in0.g2"),
            json!(["copper_inner", 3, source, "Copper,L3,Inr", "high"])
        );
        assert_eq!(identity(&contrary, "in1.g3"), diptrace_inner(None));
        assert_eq!(copper_count(&contrary), &Value::Null, "{source}");
        let open = diags(&contrary, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 1, "{source}");
        assert_eq!(open[0]["spans"][0]["path"], "pkg/in1.g3", "{source}");

        // 声明为 L4 时按文件名从 2 起编号的 .g3 会与它矛盾
        let (files, _) = declared_by(
            source,
            diptrace_stack(&[2, 3]),
            &[("in1.g3", "Copper,L4,Inr")],
        );
        let out = inspect(&files);
        assert_eq!(layer(&out, "in1.g3")["copper_index"], 4, "{source}");
        assert_eq!(identity(&out, "in0.g2"), diptrace_inner(None), "{source}");
        assert_eq!(copper_count(&out), &Value::Null, "{source}");
    }
}

/// 编号以最终角色为准：声明为其他用途的 .g<n> 不算内层，顶、底层也可以由声明给出。三种声明来源结果相同。
#[test]
fn diptrace_numbers_follow_final_roles() {
    let check = |files: Files, declared: &[(&str, &str)], inner: &[(&str, Option<u32>)]| {
        for source in ["user_override", "x2_attribute", "gbrjob"] {
            let (files, overrides) = declared_by(source, files.clone(), declared);
            let out = inspect_with(&files, &overrides);
            let row = format!("{source} {declared:?}");
            for (name, index) in inner {
                assert_eq!(identity(&out, name), diptrace_inner(*index), "{row} {name}");
            }
            let known = inner.iter().all(|(_, index)| index.is_some());
            let count = known.then_some(inner.len() + 2);
            assert_eq!(copper_count(&out), &json!(count), "{row}");
            let open = diags(&out, "layer_stackup_order_unknown");
            assert_eq!(open.len(), usize::from(!known), "{row}");
        }
    };

    let other = [("in0.g1", "Other,Drawing")];
    check(
        diptrace_stack(&[1, 2, 3]),
        &other,
        &[("in1.g2", Some(2)), ("in2.g3", Some(3))],
    );
    check(diptrace_stack(&[1, 2]), &other, &[("in1.g2", None)]);
    check(
        diptrace_stack(&[1, 2, 3, 4]),
        &[
            ("in0.g1", "Copper,L1,Top"),
            ("in3.g4", "Copper,L4,Bot"),
            ("b.gtl", "Other,Drawing"),
            ("b.gbl", "Other,Drawing"),
        ],
        &[("in1.g2", Some(2)), ("in2.g3", Some(3))],
    );
    check(
        files([
            ("t.gbr", diptrace("", 1)),
            ("u.gbr", diptrace("", 2)),
            ("in0.g2", diptrace("", 3)),
            ("in1.g3", diptrace("", 4)),
        ]),
        &[("t.gbr", "Copper,L1,Top"), ("u.gbr", "Copper,L4,Bot")],
        &[("in0.g2", Some(2)), ("in1.g3", Some(3))],
    );
}

/// 不能确定的序号用 layer_role 逐层给出，全部给出后叠层可知。
#[test]
fn diptrace_layer_role_overrides() {
    let files = diptrace_stack(&[3, 4]);
    let first = layer_role("in0.g3", "Copper:L2:Inr");
    let second = layer_role("in1.g4", "Copper:L3:Inr");

    let out = inspect_with(&files, std::slice::from_ref(&first));
    assert_eq!(
        identity(&out, "in0.g3"),
        json!(["copper_inner", 2, "user_override", "Copper:L2:Inr", "high"])
    );
    assert_eq!(identity(&out, "in1.g4"), diptrace_inner(None));
    assert_eq!(copper_count(&out), &Value::Null);

    let out = inspect_with(&files, &[first, second]);
    assert_eq!(copper_count(&out), 4);
    for code in ["layer_role_conflict", "layer_stackup_order_unknown"] {
        assert_eq!(diags(&out, code).len(), 0, "{code}");
    }
}

/// 还有没见到的层时编号可能不全：内层都没有序号，诊断除了列出它们，还指出可能是铜层的文件或对不上的
/// gbrjob。
#[test]
fn diptrace_stack_open_for_unseen_layers() {
    let six_layers = json!({
        "Header": {"GenerationSoftware": {"Vendor": "Test"}},
        "GeneralSpecs": {"LayerNumber": 6},
        "FilesAttributes": [],
    });
    for (name, text) in [
        ("zz.gbr", diptrace("", 9)),
        ("x.g4", String::new()),
        ("x.g1", String::new()),
        // 与 in0.g2 内容相同，被去重丢弃
        ("x.g1", diptrace("", 3)),
        ("x.gbrjob", six_layers.to_string()),
    ] {
        let out = inspect(&with(diptrace_stack(&[2, 3]), [(name, text)]));
        for inner in ["in0.g2", "in1.g3"] {
            assert_eq!(identity(&out, inner), diptrace_inner(None), "{name}");
        }
        assert_eq!(copper_count(&out), &Value::Null, "{name}");
        assert_eq!(out["data"]["board"]["stackup"], Value::Null, "{name}");
        let found = diags(&out, "layer_stackup_order_unknown");
        let paths = |diag: &Value| -> Vec<Value> {
            let spans = diag["spans"].as_array().expect("spans");
            spans.iter().map(|s| s["path"].clone()).collect()
        };
        let all: Vec<Vec<Value>> = found.iter().map(|d| paths(d)).collect();
        let unseen = format!("pkg/{name}");
        assert_eq!(all.len(), 2, "{name}");
        assert!(all.contains(&vec![json!("pkg/in0.g2"), json!("pkg/in1.g3")]));
        assert!(all.contains(&vec![json!(unseen)]), "{name}: {all:?}");
        for diag in found {
            assert_eq!(
                diag["affected_outputs"],
                json!(["board:board/stackup", "board:board/copper_layer_count"]),
                "{name}"
            );
            let message = diag["message"].as_str().expect("message");
            for path in paths(diag) {
                let path = path.as_str().expect("path");
                assert!(message.contains(path), "{name}: {message}");
            }
        }
    }
}

/// 没有 DipTrace 文件头时仍是 Altium 的 G<n>，序号为 n + 1。
#[test]
fn diptrace_rule_needs_diptrace_header() {
    let other = |numbers: &[u32]| -> Files {
        let files = diptrace_stack(numbers).into_iter();
        files
            .map(|(name, text)| (name, text.replace(DIPTRACE, "G04 other*\n")))
            .collect()
    };
    let altium = |role: &str, index: Option<u32>, rule: &str| {
        json!([
            role,
            index,
            "naming_rule",
            format!("altium:{rule}"),
            "medium"
        ])
    };
    let easyeda = files([
        ("Gerber_TopLayer.GTL", gerber("", &pad(1, 5))),
        ("Gerber_BottomLayer.GBL", gerber("", &pad(2, 5))),
        ("Gerber_InnerLayer1.G1", gerber("", &pad(3, 5))),
        ("Gerber_InnerLayer2.G2", gerber("", &pad(4, 5))),
    ]);
    for (files, inner) in [
        (other(&[1, 2]), [("in0.g1", 2), ("in1.g2", 3)]),
        (
            easyeda,
            [("Gerber_InnerLayer1.G1", 2), ("Gerber_InnerLayer2.G2", 3)],
        ),
    ] {
        let out = inspect(&files);
        for (name, index) in inner {
            let expected = altium("copper_inner", Some(index), "G<n>");
            assert_eq!(identity(&out, name), expected, "{name}");
        }
        assert_eq!(copper_count(&out), 4, "{inner:?}");
    }

    // 声明仍按 n + 1 为 3 与 4，而 4 层板的内层只能是 2 与 3：序号不采用
    let out = inspect(&other(&[2, 3]));
    for (name, claimed) in [("in0.g2", 3), ("in1.g3", 4)] {
        let expected = altium("copper_inner", None, "G<n>");
        assert_eq!(identity(&out, name), expected, "{name}");
        let claim = &layer(&out, name)["claims"][0];
        assert_eq!(claim["copper_index"], claimed, "{name}");
    }
    assert_stack_open(&out, &["in0.g2", "in1.g3"], "G2 and G3 without G1");

    // PADS 的声明同样来自文件名，但只有顶、底层：不影响按扩展名识别。顶层不叫 top，否则同侧有两个，都不采用
    let out = inspect(&files([
        ("a.gtl", pads(1)),
        ("bottom.gbl", pads(2)),
        ("top.g1", pads(3)),
    ]));
    for (name, role, index, rule) in [
        ("a.gtl", "copper_top", Some(1), "GTL"),
        ("bottom.gbl", "copper_bottom", None, "GBL"),
        ("top.g1", "copper_inner", Some(2), "G<n>"),
    ] {
        assert_eq!(identity(&out, name), altium(role, index, rule), "{name}");
    }
}

/// 两侧各为 old 与 new 的 diff 输出。
fn diff_sides(old: &Files, new: &Files) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = diff::run(&DiffRequest {
        old: vec![write_pkg(&dir.path().join("old"), old)],
        new: vec![write_pkg(&dir.path().join("new"), new)],
        old_overrides: Vec::new(),
        new_overrides: Vec::new(),
        pairs: Vec::new(),
        align: None,
        limit: 1000,
        cursor: None,
    })
    .expect("diff succeeds");
    serde_json::from_str(&success_json("diff", out).expect("serializes")).expect("JSON")
}

/// 两种编号的内层按叠层序号配对；序号不能确定时不配对。
#[test]
fn diptrace_diff_pairs_by_index() {
    let inner = |out: &Value| -> Vec<Value> {
        let pairs = out["data"]["layer_pairs"].as_array().expect("layer_pairs");
        let inner = pairs.iter().filter(|p| p["key"]["role"] == "copper_inner");
        inner
            .map(|p| {
                let index = &p["key"]["copper_index"];
                json!([
                    p["status"],
                    p["old"],
                    p["new"],
                    index,
                    p["basis"],
                    p["confidence"]
                ])
            })
            .collect()
    };

    let out = diff_sides(&diptrace_stack(&[2, 3]), &diptrace_stack(&[1, 2]));
    assert_eq!(
        inner(&out),
        [
            json!([
                "paired",
                "old:pkg/in0.g2",
                "new:pkg/in0.g1",
                2,
                "identity",
                "low"
            ]),
            json!([
                "paired",
                "old:pkg/in1.g3",
                "new:pkg/in1.g2",
                3,
                "identity",
                "low"
            ]),
        ]
    );

    let documented = with(
        diptrace_stack(&[2, 3]),
        [("doc.g1", diptrace(&file_function("Other,Drawing"), 9))],
    );
    let out = diff_sides(&diptrace_stack(&[2, 3]), &documented);
    let same_name = |name: &str, index: u32| {
        let (old, new) = (format!("old:pkg/{name}"), format!("new:pkg/{name}"));
        json!(["paired", old, new, index, "identity", "low"])
    };
    assert_eq!(
        inner(&out),
        [same_name("in0.g2", 2), same_name("in1.g3", 3)]
    );

    let undecided = diptrace_stack(&[3, 4]);
    let out = diff_sides(&undecided, &undecided);
    let statuses: Vec<Value> = inner(&out).iter().map(|p| p[0].clone()).collect();
    assert_eq!(statuses, ["blocked"; 4]);
    assert_eq!(diags(&out, "diff_layer_pairing_ambiguous").len(), 1);
}

/// 用 layer_role 声明未识别的层之后，叠层重新可知。
#[test]
fn overrides_reopen_the_stack() {
    let files = with(
        pads_board(),
        [("02_gnd.pho", pads(3)), ("03_pwr.pho", pads(4))],
    );
    assert_stack_open(
        &inspect(&files),
        &["02_gnd.pho", "03_pwr.pho"],
        "undeclared",
    );
    let gnd = layer_role("02_gnd.pho", "Copper:L2:Inr");
    let pwr = layer_role("03_pwr.pho", "Copper:L3:Inr");
    let out = inspect_with(&files, std::slice::from_ref(&gnd));
    assert_stack_open(&out, &["03_pwr.pho"], "one declared");
    let out = inspect_with(&files, &[gnd, pwr]);
    assert_eq!(copper_count(&out), 4);
    assert_eq!(diags(&out, "layer_stackup_order_unknown").len(), 0);
}

/// 没有成为层的 .art / .pho / .gbr 可能是铜层（.gbr 见 [`stack_open_beside_declared_copper`]）。
#[test]
fn stack_open_for_unseen_inputs() {
    let out = inspect(&with(pads_board(), [("03_pwr.pho", String::new())]));
    assert_stack_open(&out, &["03_pwr.pho"], "empty .pho");
    let out = inspect(&with(
        allegro_board(),
        [("L2.ART", "not a film\n".to_owned())],
    ));
    assert_stack_open(&out, &["L2.ART"], "unrecognized .art");

    // 与 01_top.pho 内容相同的 bottom.pho 被去重丢弃
    let out = inspect(&files([("01_top.pho", pads(1)), ("bottom.pho", pads(1))]));
    assert_stack_open(&out, &["bottom.pho"], "copper duplicate");
    let out = inspect(&with(pads_board(), [("gnd.pho", pads(2))]));
    assert_stack_open(&out, &["gnd.pho"], "unclear duplicate");
    // 保留的是另一个无法识别的文件
    let out = inspect(&with(
        allegro_board(),
        [("a.log", String::new()), ("m.art", String::new())],
    ));
    assert_stack_open(&out, &["m.art"], "duplicate of an unrecognized file");

    let out = inspect(&with(pads_board(), [("readme.txt", "notes\n".to_owned())]));
    assert_eq!(copper_count(&out), 2);

    // 消息只逐个列出前 100 个
    let mut many = pads_board();
    many.extend((0..101).map(|i| (format!("n{i:03}.pho"), format!("notes {i}\n"))));
    let out = inspect(&many);
    let found = diags(&out, "layer_stackup_order_unknown");
    let message = found[0]["message"].as_str().expect("message");
    assert!(message.contains("pkg/n099.pho and 1 more; "), "{message}");
}

/// 不限 .art / .pho：扩展名与某个 Gerber 层相同的文件、按另一层命名的重复文件同样可能是铜层。
#[test]
fn stack_open_for_unseen_gerber_extension() {
    let gbr = || files([("a.gbr", etch("TOP", 1)), ("b.gbr", etch("BOTTOM", 2))]);
    let out = inspect(&with(
        gbr(),
        [
            ("l2.gbr", String::new()),
            ("l3.GBR", "<html>\n".to_owned()),
            ("readme.txt", "notes\n".to_owned()),
        ],
    ));
    assert_stack_open(&out, &["l2.gbr", "l3.GBR"], "unrecognized .gbr");

    let empty = || pads(1).replace(&pad(1, 5), "");
    let board = || files([("01_top.gbr", pads(1)), ("04_bottom.gbr", pads(4))]);
    let paste = || with(board(), [("Bottom_pastemask.gbr", empty())]);
    let out = inspect(&with(paste(), [("gnd.gbr", empty())]));
    assert_stack_open(&out, &["gnd.gbr"], "unclear duplicate");
    // 主干相同、扩展名不同的是另一层
    let out = inspect(&with(board(), [("b.GBP", empty()), ("b.GP1", empty())]));
    assert_stack_open(&out, &["b.GP1"], "duplicate with the same stem");
    let out = inspect(&with(board(), [("b.G1", empty()), ("b.G2", empty())]));
    assert_stack_open(&out, &["b.G2"], "another inner layer");

    // 已知不是铜层，或就是保留的那一层
    let settled = [
        with(paste(), [("Bottom_silkscreen.gbr", empty())]),
        with(paste(), [("old/Bottom_pastemask.gbr", empty())]),
        with(board(), [("bottom.gbr", pads(4))]),
        with(gbr(), [("copy.gbr", etch("BOTTOM", 2))]),
    ];
    for files in settled {
        let out = inspect(&files);
        assert_eq!(diags(&out, "ingest_duplicate_content").len(), 1);
        assert_eq!(copper_count(&out), 2, "{}", files[files.len() - 1].0);
    }
}

/// 每层各用一个扩展名时，按文件名规则是铜层的文件即使无法识别也可能是铜层；其他文件不是，包括与铜层
/// 主干相同的报告。
#[test]
fn stack_open_for_unseen_copper_name() {
    let html = || "<html>\n".to_owned();
    let empty = String::new;
    let out = inspect(&with(
        protel_board(),
        [("b.G1", empty()), ("b.G2", empty())],
    ));
    assert_stack_open(&out, &["b.G1", "b.G2"], "empty Protel layers");
    for name in ["b.G1", "b.GP1", "b.ly2", "b-In1_Cu.txt"] {
        let out = inspect(&with(pads_board(), [(name, html())]));
        assert_stack_open(&out, &[name], name);
    }

    let pads_pair = files([("top.pho", pads(1)), ("bottom.pho", pads(2))]);
    for (board, name, text) in [
        (pads_pair, "top.rep", "report\n".to_owned()),
        (pads_board(), "bottom.rep", empty()),
        (protel_board(), "b.GTS", empty()),
        (protel_board(), "b.html", html()),
    ] {
        let out = inspect(&with(board, [(name, text)]));
        assert_eq!(diags(&out, "ingest_unrecognized_file").len(), 1, "{name}");
        assert_eq!(copper_count(&out), 2, "{name}");
    }
}

/// gbrjob 声明的铜层与识别出的对不上：还有没见到的铜层。
#[test]
fn stack_open_for_gbrjob_mismatch() {
    let job = |specs: Value, paths: &[&str]| {
        let attributes: Vec<Value> = paths
            .iter()
            .map(|path| json!({"Path": path, "FileFunction": "Copper,L2,Bot"}))
            .collect();
        let job = json!({
            "Header": {"GenerationSoftware": {"Vendor": "Test"}},
            "GeneralSpecs": specs,
            "FilesAttributes": attributes,
        });
        // copy.art 与 b.art 内容相同，被丢弃
        let copy = [
            ("copy.art", etch("BOTTOM", 2)),
            ("x.gbrjob", job.to_string()),
        ];
        inspect(&with(allegro_board(), copy))
    };
    for (row, specs, paths) in [
        ("layer number", json!({"LayerNumber": 4}), vec!["copy.art"]),
        ("missing copper file", json!({}), vec!["l2.art"]),
    ] {
        assert_stack_open(&job(specs, &paths), &["x.gbrjob"], row);
    }
    let out = job(json!({"LayerNumber": 2}), &["copy.art"]);
    assert_eq!(copper_count(&out), 2);
    assert_eq!(diags(&out, "layer_stackup_order_unknown").len(), 0);
}

/// 不跟随的符号链接没有读到内容（Windows 创建符号链接需要特权，只在 unix 上测）。
#[cfg(unix)]
fn with_symlink(files: &Files, target: &str, link: &str) -> Value {
    let dir = tempfile::tempdir().expect("temp dir");
    let pkg = write_pkg(dir.path(), files);
    std::os::unix::fs::symlink(pkg.join(target), pkg.join(link)).expect("symlink");
    inspect_pkg(pkg, &[])
}

#[cfg(unix)]
#[test]
fn stack_open_for_skipped_symlink() {
    for (link, open) in [("L2.art", true), ("b.G1", true), ("latest.txt", false)] {
        let out = with_symlink(&allegro_board(), "a.art", link);
        if open {
            assert_stack_open(&out, &[link], link);
        } else {
            assert_eq!(copper_count(&out), 2, "{link}");
        }
    }
    let gbr = files([("a.gbr", etch("TOP", 1)), ("b.gbr", etch("BOTTOM", 2))]);
    let out = with_symlink(&gbr, "a.gbr", "l2.gbr");
    assert_stack_open(&out, &["l2.gbr"], "l2.gbr");
}

#[cfg(unix)]
#[test]
fn designspark_outline_not_inferred_for_skipped_symlink() {
    for (link, inferred) in [("x - Inner.gbr", false), ("latest.txt", true)] {
        let out = with_symlink(&designspark_board(), TOP, link);
        assert_eq!(layer(&out, EDGE)["inferred"], inferred, "{link}");
        assert_eq!(out["data"]["board"]["outline"].is_null(), !inferred);
    }
}

/// 空的钢网与丝印内容相同，只留一份：文件名表明丢弃的不是铜层。
#[test]
fn empty_duplicate_non_copper_pho_is_ignored() {
    let empty = pads(1).replace(&pad(1, 5), "");
    let out = inspect(&with(
        pads_board(),
        [
            ("Bottom_pastemask.pho", empty.clone()),
            ("Bottom_silkscreen.pho", empty),
        ],
    ));
    assert_eq!(diags(&out, "ingest_duplicate_content").len(), 1);
    assert_eq!(copper_count(&out), 2);
}

/// 只声明铜层数的 gbrjob。
fn job_with_layers(count: u32) -> String {
    json!({
        "Header": {"GenerationSoftware": {"Vendor": "Test"}},
        "GeneralSpecs": {"LayerNumber": count},
        "FilesAttributes": [],
    })
    .to_string()
}

/// 底层声明的序号等于铜层数时没有遗漏：其他文件不影响，层数照常给出；与 gbrjob 不一致时只报层数不符。
#[test]
fn stack_stays_known_for_declared_copper() {
    let copper = || {
        files([
            ("a.gbr", x2("Copper,L1,Top", 1)),
            ("b.gbr", x2("Copper,L2,Bot", 2)),
        ])
    };
    for (name, text) in [
        ("c.gbr", gerber("", &pad(3, 5))),
        ("c.gbr", String::new()),
        ("c.art", String::new()),
        ("bottom.pho", x2("Copper,L1,Top", 1)),
        ("x.gbrjob", job_with_layers(4)),
    ] {
        let mismatched = usize::from(name == "x.gbrjob");
        let out = inspect(&with(copper(), [(name, text)]));
        assert_eq!(copper_count(&out), 2, "{name}");
        assert_eq!(
            diags(&out, "layer_stackup_order_unknown").len(),
            0,
            "{name}"
        );
        let found = diags(&out, "layer_job_layer_count_mismatch");
        assert_eq!(found.len(), mismatched, "{name}");
    }
}

/// 铜层由文件名给出，或只有顶层由 X2 声明时，可能是铜层而没有识别出的文件同样阻断叠层。
#[test]
fn stack_open_beside_declared_copper() {
    let top = || files([("Top Copper.gbr", x2("Copper,L1,Top", 1))]);
    let rows: [(&str, Files, &[&str]); 10] = [
        (
            "top from an Allegro header",
            files([
                ("a.art", etch("TOP", 1)),
                ("b.gbr", x2("Copper,L2,Bot", 2)),
                ("u.gbr", plain(3)),
            ]),
            &["u.gbr"],
        ),
        (
            "empty Bottom Copper.gbr",
            with(top(), [("Bottom Copper.gbr", String::new())]),
            &["Bottom Copper.gbr"],
        ),
        (
            "unknown Bottom Copper.gbr",
            with(top(), [("Bottom Copper.gbr", plain(2))]),
            &["Bottom Copper.gbr"],
        ),
        (
            "unknown .gbr",
            with(plain_board(), [("inner1.gbr", plain(3))]),
            &["inner1.gbr"],
        ),
        (
            "unknown extensions",
            with(plain_board(), [("b.gl2", plain(3)), ("b.gl3", plain(4))]),
            &["b.gl2", "b.gl3"],
        ),
        (
            "empty .G1",
            with(plain_board(), [("b.G1", String::new())]),
            &["b.G1"],
        ),
        (
            "empty .gbr beside other extensions",
            with(plain_board(), [("l2.gbr", String::new())]),
            &["l2.gbr"],
        ),
        (
            "KiCad inner layer with its own name",
            with(kicad_board(), [("p-GND.gbr", plain(3))]),
            &["p-GND.gbr"],
        ),
        (
            "same content as another inner layer",
            with(
                kicad_board(),
                [("p-In1_Cu.gbr", plain(3)), ("p-In2_Cu.gbr", plain(3))],
            ),
            &["p-In2_Cu.gbr"],
        ),
        (
            "gbrjob layer number",
            with(plain_board(), [("x.gbrjob", job_with_layers(4))]),
            &["x.gbrjob"],
        ),
    ];
    for (row, files, open) in rows {
        let out = inspect(&outlined(files));
        assert_eq!(out["status"], "blocked", "{row}");
        assert_stack_open(&out, open, row);
    }
}

/// 反例：阻焊、丝印、钢网、机械层、钻孔图等说明层，与不是 Gerber 的文件都不是铜层。
#[test]
fn stack_stays_known_beside_documentation() {
    let extensions = [
        "GTS", "GBS", "GTO", "GBO", "GTP", "GBP", "GD1", "GG1", "GM2", "GPT", "GPB", "GTA", "GBA",
        "GME", "GML", "GDL", "GDD", "GCL", "GTSL", "GBSL", "GM",
    ];
    let mut documents: Files = (10..)
        .zip(extensions)
        .map(|(x, extension)| (format!("b.{extension}"), plain(x)))
        .collect();
    documents.extend(files([
        ("asm.gbr", x2("AssemblyDrawing,Top", 40)),
        ("dm.gbr", x2("Drillmap", 41)),
        ("readme.txt", "notes\n".to_owned()),
        ("b.REP", "report\n".to_owned()),
        ("note.pdf", "%PDF-1.4\n".to_owned()),
        ("x.gbrjob", "{".to_owned()),
    ]));
    let assert_known = |board: Files, row: &str| {
        let out = inspect(&outlined(board));
        assert_eq!(out["status"], "ok", "{row}");
        assert_eq!(copper_count(&out), 2, "{row}");
        let open = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 0, "{row}");
    };
    for document in &documents {
        let mut board = plain_board();
        board.push(document.clone());
        assert_known(board, &document.0);
    }
    let mut board = plain_board();
    board.extend(documents);
    assert_known(board, "all together");
    let paste = [("p-B_Paste.gbr", String::new())];
    assert_known(with(kicad_board(), paste), "empty KiCad paste layer");
}

/// 没有 X2 的 Altium 四层板。
fn altium_board() -> Files {
    with(plain_board(), [("b.G1", plain(3)), ("b.G2", plain(4))])
}

/// 没有图元的 Gerber。
fn no_objects() -> String {
    gerber("", "")
}

/// Altium 的光圈宏库 .APR_LIB，与没有图元的介质层 .1、.2、.3（内容相同时只留一份）都不是铜层。
#[test]
fn altium_stack_known_beside_library_and_dielectrics() {
    let library = "G04:AMPARAMS|DCode=10|Shape=RoundedRectangle|*\n\
                   %AMROUNDEDRECTD10*\n21,1,1.0,0.5,0,0,0.0*\n%\n"
        .to_owned();
    let out = inspect(&outlined(with(
        altium_board(),
        [("b-macro.APR_LIB", library)],
    )));
    assert_eq!(layer(&out, "b-macro.APR_LIB")["role"], "unknown");
    assert_eq!(copper_count(&out), 4, "library");
    assert_ne!(out["data"]["board"]["stackup"], Value::Null, "library");
    let open = diags(&out, "layer_stackup_order_unknown");
    assert_eq!(open.len(), 0, "library");

    for names in [&["b.1"][..], &["b.1", "b.2", "b.3"], &["a.GTP", "b.1"]] {
        let mut board = altium_board();
        board.extend(names.iter().map(|n| (n.to_string(), no_objects())));
        let out = inspect(&outlined(board));
        assert_eq!(out["status"], "ok", "{names:?}");
        assert_eq!(copper_count(&out), 4, "{names:?}");
        let copies = diags(&out, "ingest_duplicate_content");
        assert_eq!(copies.len(), names.len() - 1, "{names:?}");
    }
}

/// 反例：.2 / .3 有图元、几何不能确定、可能被截断或为负片（没有图元的负片是整面铜），或扩展名不是纯数字时，仍可能是铜层；
/// 丢弃的拷贝按保留的那一层判断。
#[test]
fn stack_open_for_numbered_layers_with_copper() {
    let truncated = no_objects().replace("M02*\n", "");
    let negative = no_objects().replace("%LPD*%", "%IPNEG*%\n%LPD*%");
    let negative_x2 = gerber("%TF.FilePolarity,Negative*%\n", "");
    let unknown_geometry = plain(3).replace("%FSLAX46Y46*%\n", "");
    let states_etch = allegro_head(&["ETCH/GND"]);
    let after_end = no_objects() + &pad(3, 5) + "M02*\n";
    let rows: [(&str, Files, &[&str]); 10] = [
        (
            "geometry blocked",
            files([("b.2", unknown_geometry)]),
            &["b.2"],
        ),
        (
            "with objects",
            files([("b.2", plain(3)), ("b.3", plain(4))]),
            &["b.2", "b.3"],
        ),
        (
            "same objects",
            files([("b.2", plain(3)), ("b.3", plain(3))]),
            &["b.2", "b.3"],
        ),
        ("truncated", files([("b.2", truncated)]), &["b.2"]),
        ("negative", files([("b.2", negative.clone())]), &["b.2"]),
        ("X2 negative", files([("b.2", negative_x2)]), &["b.2"]),
        (
            "other names",
            files([("b.2", no_objects()), ("b.2a", no_objects())]),
            &["b.2a"],
        ),
        // 文件头写明 ETCH（没有 Mode 行，或为负片），或结束标记之后还有没读取的数据
        (
            "states ETCH",
            files([("b.2", gerber(&states_etch.replace(MODE, ""), ""))]),
            &["b.2"],
        ),
        ("data after end", files([("b.2", after_end)]), &["b.2"]),
        (
            "negative ETCH",
            files([(
                "b.2",
                gerber(&states_etch.replace("Positive", "Negative"), ""),
            )]),
            &["b.2"],
        ),
    ];
    for (row, extra, open) in rows {
        let mut board = plain_board();
        board.extend(extra);
        let out = inspect(&outlined(board));
        assert_eq!(out["status"], "blocked", "{row}");
        assert_stack_open(&out, open, row);
    }
    let declared = FileOverride {
        file: "pkg/b.2".to_owned(),
        arg: "image_polarity".to_owned(),
        value: "negative".to_owned(),
    };
    let board = with(plain_board(), [("b.2", negative)]);
    let out = inspect_with(&board, &[declared]);
    assert_stack_open(&out, &["b.2"], "declared negative");
}

/// 旧版 KiCad 的说明层、板框与钻孔图，KiCad 6 起改名的说明层没有识别规则，但不是铜层；层名中的 "." 与 "_" 相同。
#[test]
fn kicad_stack_known_beside_documentation() {
    for name in [
        "p-Drawings.gbr",
        "p-Comments.gbr",
        "p-Eco1.gbr",
        "p-Eco2.gbr",
        "p-PCB_Edges.gbr",
        "p-drl_map.pho",
        "p-NPTH-drl_map.pho",
        "p-drl.pho",
        "p-F_Adhesive.gbr",
        "p-B_Adhesive.gbr",
        "p-F_Courtyard.gbr",
        "p-B_Courtyard.gbr",
        "p-User_Drawings.gbr",
        "p-User_Comments.gbr",
        "p-User_Eco1.gbr",
        "p-User_Eco2.gbr",
        "p-Dwgs.User.gbr",
        "p-Edge.Cuts.gbr",
    ] {
        let out = inspect(&outlined(with(kicad_board(), [(name, plain(3))])));
        assert_eq!(out["status"], "ok", "{name}");
        assert_eq!(copper_count(&out), 2, "{name}");
    }
    for name in [
        "p-GND.gbr",
        "p-Inner1_Cu.gbr",
        "p-Inner1.Cu.gbr",
        "p-In1.Cu.gbr",
        "p-F.Cu.gbr",
        "p-Drawings2.gbr",
    ] {
        let out = inspect(&outlined(with(kicad_board(), [(name, plain(3))])));
        assert_eq!(out["status"], "blocked", "{name}");
        assert_stack_open(&out, &[name], name);
    }
    // 铜层取自 Allegro 文件头时没有例外
    let name = "p-Drawings.gbr";
    let out = inspect(&with(allegro_board(), [(name, plain(3))]));
    assert_stack_open(&out, &[name], "Allegro");
}

/// 无法识别的文件只因文件名是顶层铜或底层铜而可疑时，该侧铜层已经识别到就不算：KiCad 的 .cmp 是元件对应表。
#[test]
fn unrecognized_side_file_beside_identified_copper() {
    let text = || "Cmp-Mod V01 Created by CvPcb\n".to_owned();
    for name in ["p.cmp", "p.sol", "p.GTL"] {
        let out = inspect(&outlined(with(kicad_board(), [(name, text())])));
        assert_eq!(out["status"], "ok", "{name}");
        assert_eq!(copper_count(&out), 2, "{name}");
    }

    let bottom = || files([("p-B_Cu.gbr", plain(2))]);
    let eagle = || files([("a.cmp", plain(1)), ("a.sol", plain(2))]);
    let rows: [(&str, Files, &str); 5] = [
        ("no top", with(bottom(), [("p.cmp", text())]), "p.cmp"),
        (
            "two sides in the name",
            with(bottom(), [("p-B_Cu.cmp", text())]),
            "p-B_Cu.cmp",
        ),
        ("inner", with(kicad_board(), [("p.ly2", text())]), "p.ly2"),
        (
            "extension of a layer",
            with(eagle(), [("b.cmp", text())]),
            "b.cmp",
        ),
        (
            ".gbr",
            with(kicad_board(), [("q-F_Cu.gbr", text())]),
            "q-F_Cu.gbr",
        ),
    ];
    for (row, files, open) in rows {
        let out = inspect(&outlined(files));
        assert_eq!(out["status"], "blocked", "{row}");
        assert_stack_open(&out, &[open], row);
    }
    // 铜层取自 Allegro 文件头或弱文件名规则时没有例外
    for (row, board) in [("Allegro", allegro_board()), ("PADS", pads_board())] {
        for name in ["p.cmp", "p.GTL"] {
            let out = inspect(&with(board.clone(), [(name, text())]));
            assert_stack_open(&out, &[name], &format!("{row} {name}"));
        }
    }
}

/// 跳过的符号链接没有读过内容，文件名是已识别到的一侧铜层时仍可能是铜层。
#[cfg(unix)]
#[test]
fn stack_open_for_skipped_symlink_named_as_side_copper() {
    for link in ["x.cmp", "x.GTL"] {
        let out = with_symlink(&kicad_board(), "p-F_Cu.gbr", link);
        assert_stack_open(&out, &[link], link);
    }
}

/// 两个及以上铜层的序号必须与从顶到底的位置相符，且顶层、底层都在：否则叠层与层数为 null。由文件名推出的
/// 内层序号随之为 null，X2 声明的序号保留。
#[test]
fn stack_numbers_must_match_positions() {
    type Indices = Vec<(&'static str, Option<u32>)>;
    // (说明, 文件, 诊断的位置, 消息中的一段, 各层的 copper_index)
    type Row = (String, Files, Vec<&'static str>, &'static str, Indices);

    let inner = || {
        files([
            ("i2.gbr", x2("Copper,L2,Inr", 2)),
            ("i3.gbr", x2("Copper,L3,Inr", 3)),
        ])
    };
    let four_layers = |bottom: &str| {
        let sides = [
            ("t.gbr", x2("Copper,L1,Top", 1)),
            ("bot.gbr", x2(bottom, 4)),
        ];
        with(inner(), sides)
    };
    let altium = || files([("b.G1", plain(3)), ("b.G2", plain(4))]);
    let mut rows: Vec<Row> = vec![
        (
            "X2 bottom number too large".to_owned(),
            four_layers("Copper,L6,Bot"),
            vec!["bot.gbr"],
            "pkg/bot.gbr is numbered L6, expected L4",
            vec![
                ("i2.gbr", Some(2)),
                ("i3.gbr", Some(3)),
                ("bot.gbr", Some(6)),
            ],
        ),
        (
            "X2 bottom number too small".to_owned(),
            four_layers("Copper,L3,Bot"),
            vec!["bot.gbr"],
            "pkg/bot.gbr is numbered L3, expected L4",
            vec![
                ("i2.gbr", Some(2)),
                ("i3.gbr", Some(3)),
                ("bot.gbr", Some(3)),
            ],
        ),
        (
            "largest number".to_owned(),
            files([
                ("t.gbr", x2("Copper,L1,Top", 1)),
                ("bot.gbr", x2("Copper,L4294967295,Bot", 2)),
            ]),
            vec!["bot.gbr"],
            "pkg/bot.gbr is numbered L4294967295, expected L2",
            vec![("t.gbr", Some(1)), ("bot.gbr", Some(u32::MAX))],
        ),
        (
            "KiCad without In1".to_owned(),
            with(
                kicad_board(),
                [("p-In2_Cu.gbr", plain(3)), ("p-In3_Cu.gbr", plain(4))],
            ),
            vec!["p-In2_Cu.gbr", "p-In3_Cu.gbr"],
            "pkg/p-In2_Cu.gbr is numbered L3, expected L2",
            vec![("p-In2_Cu.gbr", None), ("p-In3_Cu.gbr", None)],
        ),
        (
            "Altium without G1".to_owned(),
            with(plain_board(), [("b.G2", plain(3)), ("b.G3", plain(4))]),
            vec!["b.G2", "b.G3"],
            "pkg/b.G2 is numbered L3, expected L2",
            vec![("b.G2", None), ("b.G3", None)],
        ),
        (
            "no bottom".to_owned(),
            with(altium(), [("b.GTL", plain(1))]),
            vec![],
            "no file is identified as the bottom copper layer",
            vec![("b.G1", Some(2)), ("b.G2", Some(3))],
        ),
        (
            "no top".to_owned(),
            with(altium(), [("b.GBL", plain(1))]),
            vec![],
            "no file is identified as the top copper layer",
            vec![("b.G1", Some(2)), ("b.G2", Some(3))],
        ),
    ];

    // DipTrace 的 G2、G3：没有认出 DipTrace，或同时有其他生成器的注释时，按 n + 1 为 3、4
    let comments = [
        "G04 DipTrace*\n".to_owned(),
        "G04 DipTrace *\n".to_owned(),
        "G04 diptrace 2.4.0.2*\n".to_owned(),
        "G04 DipTrace\t2.4.0.2*\n".to_owned(),
        "G04 DipTrace,2.4.0.2*\n".to_owned(),
        format!("%TF.Part,Single*%\n{DIPTRACE}"),
        format!("G71*\n{DIPTRACE}"),
        "%TF.GenerationSoftware,DipTrace,DipTrace,2.4.0.2*%\n".to_owned(),
        format!("{DIPTRACE}G04 PADS 9.5 Build Number: 000000 generated Gerber (RS-274-X) file*\n"),
        format!("{DIPTRACE}{ORIGIN}"),
    ];
    for head in comments {
        let mut files = diptrace_stack(&[2, 3]);
        for (_, text) in &mut files {
            *text = text.replace(DIPTRACE, &head);
        }
        rows.push((
            head,
            files,
            vec!["in0.g2", "in1.g3"],
            "pkg/in0.g2 is numbered L3, expected L2",
            vec![("in0.g2", None), ("in1.g3", None)],
        ));
    }
    let declare = |function: &str| format!("{DIPTRACE}{}", file_function(function));
    let [l4, l5] = ["Copper,L4,Inr", "Copper,L5,Inr"].map(declare);
    let files = edited(diptrace_stack(&[2, 3]), "in0.g2", |t| {
        t.replace(DIPTRACE, &l4)
    });
    rows.push((
        "DipTrace inner layers declared by X2".to_owned(),
        edited(files, "in1.g3", |t| t.replace(DIPTRACE, &l5)),
        vec!["in0.g2", "in1.g3"],
        "pkg/in0.g2 is numbered L4, expected L2",
        vec![("in0.g2", Some(4)), ("in1.g3", Some(5))],
    ));

    for (row, files, open, text, indices) in rows {
        let out = inspect(&outlined(files));
        assert_eq!(out["status"], "blocked", "{row}");
        assert_stack_open(&out, &open, &row);
        let found = diags(&out, "layer_stackup_order_unknown");
        let message = found[0]["message"].as_str().expect("message");
        assert!(message.contains(text), "{row}: {message}");
        for (name, index) in indices {
            let found = &layer(&out, name)["copper_index"];
            assert_eq!(found, &json!(index), "{row}: {name}");
        }
    }
}

/// 反例：完整的板照常给出层数与序号；只有一个铜层文件时没有可核对的，按单层板给出。
#[test]
fn complete_stacks_stay_known() {
    type Indices<'a> = &'a [(&'a str, Option<u32>)];
    let four_layers = files([
        ("t.gbr", x2("Copper,L1,Top", 1)),
        ("i2.gbr", x2("Copper,L2,Inr", 2)),
        ("i3.gbr", x2("Copper,L3,Inr", 3)),
        ("bot.gbr", x2("Copper,L4,Bot", 4)),
    ]);
    let rows: [(Files, Indices); 3] = [
        (
            with(plain_board(), [("b.G1", plain(3)), ("b.G2", plain(4))]),
            &[
                ("b.GTL", Some(1)),
                ("b.G1", Some(2)),
                ("b.G2", Some(3)),
                ("b.GBL", None),
            ],
        ),
        (
            with(
                kicad_board(),
                [("p-In1_Cu.gbr", plain(3)), ("p-In2_Cu.gbr", plain(4))],
            ),
            &[("p-In1_Cu.gbr", Some(2)), ("p-In2_Cu.gbr", Some(3))],
        ),
        (four_layers, &[("bot.gbr", Some(4))]),
    ];
    for (files, indices) in rows {
        let out = inspect(&outlined(files));
        assert_eq!(out["status"], "ok", "{indices:?}");
        assert_eq!(copper_count(&out), 4, "{indices:?}");
        let open = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 0, "{indices:?}");
        for (name, index) in indices {
            let found = &layer(&out, name)["copper_index"];
            assert_eq!(found, &json!(index), "{name}");
        }
    }

    for (name, text, index) in [
        ("b.GTL", plain(1), Some(1)),
        ("b.GBL", plain(1), None),
        ("b.G3", plain(1), Some(4)),
        ("b.gbr", x2("Copper,L4,Bot", 1), Some(4)),
    ] {
        let out = inspect(&files([(name, text)]));
        assert_eq!(copper_count(&out), 1, "{name}");
        let stackup = out["data"]["board"]["stackup"].as_array();
        assert_eq!(stackup.expect("stackup").len(), 1, "{name}");
        assert_eq!(layer(&out, name)["copper_index"], json!(index), "{name}");
        let open = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(open.len(), 0, "{name}");
    }
}

/// Eagle 的 ly<n> 从两端向中间编号（底层为 16）：对称时换算成叠层序号，声明中的序号同时换算；连续编号时
/// n 就是序号；其余情形不能换算，按序号与位置不符处理。
#[test]
fn eagle_inner_layers_number_from_both_ends() {
    // (说明, 文件, 各内层的 (n, copper_index))
    type Row<'a> = (&'a str, Files, &'a [(u32, u32)]);

    let board = |bottom: String, inner: &[u32]| {
        let mut files = files([
            ("p.cmp", plain(1)),
            ("p.sol", bottom),
            ("p.dim", gerber("", &rect(0, 0, 40, 30))),
        ]);
        files.extend(
            (3..)
                .zip(inner)
                .map(|(x, n)| (format!("p.ly{n}"), plain(x))),
        );
        files
    };
    let declared = with(
        board(x2("Copper,L4,Bot", 2), &[2, 15]),
        [("fab.gbr", plain(9))],
    );
    let rows: [Row; 4] = [
        ("4 layers", board(plain(2), &[2, 15]), &[(2, 2), (15, 3)]),
        (
            "6 layers",
            board(plain(2), &[2, 3, 14, 15]),
            &[(2, 2), (3, 3), (14, 4), (15, 5)],
        ),
        ("consecutive", board(plain(2), &[2, 3]), &[(2, 2), (3, 3)]),
        // 底层声明的序号等于铜层数：未知的文件不影响
        ("declared bottom", declared, &[(2, 2), (15, 3)]),
    ];
    for (row, files, inner) in rows {
        let out = inspect(&files);
        assert_eq!(out["status"], "ok", "{row}");
        assert_eq!(copper_count(&out), inner.len() + 2, "{row}");
        for (n, index) in inner {
            let found = layer(&out, &format!("p.ly{n}"));
            assert_eq!(found["copper_index"], *index, "{row}: {n}");
            assert_eq!(found["claims"][0]["copper_index"], *index, "{row}: {n}");
        }
    }

    let out = inspect(&board(plain(2), &[2, 3, 15]));
    assert_eq!(out["status"], "blocked");
    assert_stack_open(&out, &["p.ly15"], "asymmetric");
    let found = diags(&out, "layer_stackup_order_unknown");
    let message = found[0]["message"].as_str().expect("message");
    let expected = "pkg/p.ly15 is numbered L15, expected L4";
    assert!(message.contains(expected), "{message}");
    for name in ["p.ly2", "p.ly3", "p.ly15"] {
        assert_eq!(layer(&out, name)["copper_index"], Value::Null, "{name}");
    }
}

/// 可能还有铜层，或顶层、底层不是各一个时，{2, 15} 不能说明是四层板：内层都没有序号，叠层为 null，诊断仍列出
/// 可能是铜层的文件。
#[test]
fn eagle_inner_layers_need_a_closed_stack() {
    let board = || {
        files([
            ("p.cmp", plain(1)),
            ("p.sol", plain(2)),
            ("p.ly2", plain(3)),
            ("p.ly15", plain(4)),
        ])
    };
    let without = |name: &str| {
        let mut files = board();
        files.retain(|(n, _)| n != name);
        files
    };
    let two_functions = |x| {
        let head = file_function("Copper,L3,Inr") + &file_function("Copper,L4,Inr");
        gerber(&head, &pad(x, 5))
    };
    let rows: [(&str, Files, &[&str]); 8] = [
        (
            "empty inner layers",
            with(
                board(),
                [("p.ly3", String::new()), ("p.ly14", "\n".to_owned())],
            ),
            &["p.ly14", "p.ly3"],
        ),
        (
            "unknown inner layers",
            with(board(), [("l3.gbr", plain(5)), ("l14.gbr", plain(6))]),
            &["l14.gbr", "l3.gbr"],
        ),
        (
            "role conflicts",
            with(
                board(),
                [("p.ly3", two_functions(5)), ("p.ly14", two_functions(6))],
            ),
            &[],
        ),
        ("no top", without("p.cmp"), &[]),
        ("no bottom", without("p.sol"), &[]),
        (
            "empty top",
            with(without("p.cmp"), [("p.cmp", String::new())]),
            &["p.cmp"],
        ),
        ("two tops", with(board(), [("q.cmp", plain(5))]), &[]),
        (
            "X2 on one inner layer",
            edited(board(), "p.ly15", |_| x2("Copper,L5,Inr", 4)),
            &[],
        ),
    ];
    for (row, files, open) in rows {
        let declared = row == "X2 on one inner layer";
        let out = inspect(&outlined(files));
        assert_eq!(out["status"], "blocked", "{row}");
        assert_eq!(copper_count(&out), &Value::Null, "{row}");
        assert_eq!(out["data"]["board"]["stackup"], Value::Null, "{row}");
        for (name, index) in [("p.ly2", 2), ("p.ly15", 15)] {
            let inner = layer(&out, name);
            let kept = (declared && name == "p.ly15").then_some(5);
            assert_eq!(inner["copper_index"], json!(kept), "{row} {name}");
            let claims = inner["claims"].as_array().expect("claims");
            let claim = claims.last().expect("claim");
            assert_eq!(claim["copper_index"], index, "{row} {name}");
        }
        let found = diags(&out, "layer_stackup_order_unknown");
        assert_eq!(found.len(), 1 + usize::from(!open.is_empty()), "{row}");
        let listed = |diag: &&Value| {
            let spans = diag["spans"].as_array().expect("spans");
            let paths: Vec<&str> = spans.iter().filter_map(|s| s["path"].as_str()).collect();
            let open: Vec<String> = open.iter().map(|n| format!("pkg/{n}")).collect();
            paths == open
        };
        assert!(open.is_empty() || found.iter().any(listed), "{row}");
    }
}

/// 旧版少了两个内层文件时，它的 ly15 不与完整的新版中的 L3 配对。
#[test]
fn eagle_diff_does_not_pair_unnumbered_layers() {
    let complete = files([
        ("p.cmp", plain(1)),
        ("p.sol", plain(2)),
        ("p.ly2", plain(3)),
        ("p.ly3", plain(4)),
        ("p.ly14", plain(5)),
        ("p.ly15", plain(6)),
    ]);
    let partial = edited(complete.clone(), "p.ly3", |_| String::new());
    let partial = edited(partial, "p.ly14", |_| "\n".to_owned());
    let out = diff_sides(&partial, &complete);
    let pairs = out["data"]["layer_pairs"].as_array().expect("layer_pairs");
    let mut inner = pairs.iter().filter(|p| p["key"]["role"] == "copper_inner");
    assert!(inner.all(|p| p["status"] != "paired"), "{pairs:?}");
}

/// 角色冲突的层可能是铜层：layer_role_ambiguous 同时登记为 null 的铜层数，叠层照常列出。
#[test]
fn role_conflict_registers_copper_count() {
    let declared = files([
        ("a.gbr", x2("Copper,L1,Top", 1)),
        ("b.gbr", x2("Copper,L2,Bot", 2)),
    ]);
    let two_functions = file_function("Soldermask,Top") + &file_function("Legend,Top");
    for (board, name, text) in [
        (plain_board(), "b.GD1", etch("L2", 3)),
        (declared, "m.gbr", gerber(&two_functions, &pad(3, 5))),
        (plain_board(), "d.drl", UNDECIDED_DRILL.to_owned()),
    ] {
        let out = inspect(&outlined(with(board, [(name, text)])));
        assert_eq!(out["status"], "blocked", "{name}");
        assert_eq!(copper_count(&out), &Value::Null, "{name}");
        assert_ne!(out["data"]["board"]["stackup"], Value::Null, "{name}");
        let found = diags(&out, "layer_role_ambiguous");
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(
            found[0]["affected_outputs"],
            json!([
                format!("layer:pkg/{name}/role"),
                "board:board/copper_layer_count"
            ]),
            "{name}"
        );
    }
}

/// 六个命令的输出文本。
fn all_outputs(files: &Files) -> Vec<(&'static str, String)> {
    let dir = tempfile::tempdir().expect("temp dir");
    let inputs = vec![write_pkg(dir.path(), files)];
    let query = query::run(&QueryRequest {
        inputs: inputs.clone(),
        overrides: Vec::new(),
        layer: Vec::new(),
        role: Vec::new(),
        bbox: None,
        aperture: Vec::new(),
        tool: Vec::new(),
        net: Vec::new(),
        component: Vec::new(),
        pin: Vec::new(),
        aper_function: Vec::new(),
        limit: 1000,
        cursor: None,
    });
    let audit = audit::run(&AuditRequest {
        params: AuditParams {
            inputs: inputs.clone(),
            overrides: Vec::new(),
            profile: Some(ProfileId::Jlcpcb),
            profile_file: None,
            copper_weight: None,
            mask_color: None,
            edge_type: Some(EdgeType::Routed),
            checks: vec![AuditCheck::CopperToEdge],
            layer: Vec::new(),
        },
    });
    let render = render::run(&RenderRequest {
        inputs: inputs.clone(),
        overrides: Vec::new(),
        out: dir.path().join("out.png"),
        format: RenderFormat::Png,
        layer: Vec::new(),
        side: Side::Top,
        dpi: 200,
        bbox: None,
        force: false,
    });
    let measure = measure::run(&MeasureRequest {
        inputs: inputs.clone(),
        overrides: Vec::new(),
        only: MeasureKind::ALL.to_vec(),
        layer: Vec::new(),
    });
    let diff = diff::run(&DiffRequest {
        old: inputs.clone(),
        new: inputs.clone(),
        old_overrides: Vec::new(),
        new_overrides: Vec::new(),
        pairs: Vec::new(),
        align: None,
        limit: 1000,
        cursor: None,
    });
    let inspect = inspect::run(&InspectRequest {
        inputs,
        overrides: Vec::new(),
    });
    [
        ("inspect", inspect),
        ("query", query),
        ("measure", measure),
        ("audit", audit),
        ("render", render),
        ("diff", diff),
    ]
    .into_iter()
    .map(|(command, out)| {
        let out = out.unwrap_or_else(|e| panic!("{command}: {e:?}"));
        (command, success_json(command, out).expect("serializes"))
    })
    .collect()
}

/// 布局文件路径、底片名、自定义的 SUBCLASS 与不合法的 Layer 行都不进入任何输出，已识别与未识别的
/// 底片都是；DipTrace 文件头的其他注释也是。
#[test]
fn header_text_never_leaks() {
    let bad = gerber(
        &allegro_head(&["ETCH/LEAK_A", "leak-row", "PIN/LEAK_B"]),
        &pad(4, 5),
    );
    let conflict = etch("LEAK_C", 5);
    let outline = gerber(
        &allegro_head(&["BOARD GEOMETRY/OUTLINE", "BOARD GEOMETRY/LEAK_D"]),
        &rect(0, 0, 40, 30),
    );
    let diptrace_leak = |numbers: &[u32]| -> Files {
        let marked = format!("{DIPTRACE}G04 leak-marker*\n");
        let files = diptrace_stack(numbers).into_iter();
        files
            .map(|(name, text)| (name, text.replace(DIPTRACE, &marked)))
            .collect()
    };
    let packages = [
        diptrace_leak(&[2, 3]),
        diptrace_leak(&[3, 4]),
        with(allegro_stack(&["L2_LEAK", "L3_LEAK"]), [("o.art", outline)]),
        with(
            allegro_stack(&["LEAK_X", "LEAK_Y"]),
            [
                ("bad.art", bad),
                ("x.GKO", conflict.clone()),
                ("x.GBL", conflict),
            ],
        ),
        with(
            protel_board(),
            [("b.G1", etch("LEAK_E", 5).replace("Positive", "Negative"))],
        ),
    ];
    for files in packages {
        for (command, text) in all_outputs(&files) {
            assert!(!text.to_lowercase().contains("leak"), "{command}");
        }
    }
}
