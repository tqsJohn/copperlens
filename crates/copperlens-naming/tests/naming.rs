//! 厂商文件名规则：TASK-007 三个样例包的文件名（直接写在测试里，不读 fixtures）、ASCII 大小写、
//! 内层序号与无关名称；Allegro、PADS、DipTrace 与 DesignSpark 的文件头规则（文件头为合成的注释）。

use copperlens_model::drill::Plating;
use copperlens_model::graphics::{GerberHeader, HeaderComment, SrcPos};
use copperlens_model::layer::LayerRole;
use copperlens_naming::allegro::{
    allows_name, inner_indices, inner_layer_name, mixed_outline, negative_mode, non_copper_on_etch,
    states_copper,
};
use copperlens_naming::{
    board_outline, classify, classify_header, diptrace, eagle, gerber_drill, mechanical_layer,
    names_dielectric, names_non_copper, outline_fallback, HeaderMatch, NamingMatch, Strength,
    Vendor,
};

fn found(
    vendor: Vendor,
    rule: &'static str,
    role: LayerRole,
    copper_index: Option<u32>,
    plating: Option<Plating>,
    strength: Strength,
) -> NamingMatch {
    NamingMatch {
        vendor,
        rule,
        role,
        copper_index,
        plating,
        strength,
    }
}

fn kicad(rule: &'static str, role: LayerRole, copper_index: Option<u32>) -> NamingMatch {
    found(
        Vendor::Kicad,
        rule,
        role,
        copper_index,
        None,
        Strength::Exact,
    )
}

fn altium(rule: &'static str, role: LayerRole, copper_index: Option<u32>) -> NamingMatch {
    found(
        Vendor::Altium,
        rule,
        role,
        copper_index,
        None,
        Strength::Exact,
    )
}

fn eagle(rule: &'static str, role: LayerRole, copper_index: Option<u32>) -> NamingMatch {
    found(
        Vendor::Eagle,
        rule,
        role,
        copper_index,
        None,
        Strength::Exact,
    )
}

/// Altium 的 DRL 规则（Weak）。
fn altium_drl(plating: Option<Plating>) -> NamingMatch {
    found(
        Vendor::Altium,
        "DRL",
        LayerRole::Drill,
        None,
        plating,
        Strength::Weak,
    )
}

#[test]
fn kicad_style_names() {
    let cases = [
        (
            "board-F_Cu.gbr",
            vec![kicad("F_Cu", LayerRole::CopperTop, Some(1))],
        ),
        (
            "board-B_Cu.gbr",
            vec![kicad("B_Cu", LayerRole::CopperBottom, None)],
        ),
        (
            "board-F_Mask.gbr",
            vec![kicad("F_Mask", LayerRole::SoldermaskTop, None)],
        ),
        (
            "board-B_Mask.gbr",
            vec![kicad("B_Mask", LayerRole::SoldermaskBottom, None)],
        ),
        (
            "board-F_Silkscreen.gbr",
            vec![kicad("F_Silkscreen", LayerRole::LegendTop, None)],
        ),
        (
            "board-Edge_Cuts.gbr",
            vec![kicad("Edge_Cuts", LayerRole::Profile, None)],
        ),
        (
            "board-PTH.drl",
            vec![
                found(
                    Vendor::Kicad,
                    "PTH",
                    LayerRole::Drill,
                    None,
                    Some(Plating::Plated),
                    Strength::Exact,
                ),
                altium_drl(None),
            ],
        ),
        (
            "board-NPTH.drl",
            vec![
                found(
                    Vendor::Kicad,
                    "NPTH",
                    LayerRole::Drill,
                    None,
                    Some(Plating::NonPlated),
                    Strength::Exact,
                ),
                altium_drl(None),
            ],
        ),
        // 其他 KiCad 层名
        (
            "board-B_Paste.gbr",
            vec![kicad("B_Paste", LayerRole::PasteBottom, None)],
        ),
        (
            "board-B_SilkS.gbr",
            vec![kicad("B_SilkS", LayerRole::LegendBottom, None)],
        ),
        (
            "board-F_Fab.gbr",
            vec![kicad("F_Fab", LayerRole::Other, None)],
        ),
        (
            "board-Dwgs_User.gbr",
            vec![kicad("Dwgs_User", LayerRole::Other, None)],
        ),
        // 只看 basename；层名取最后一个 "-" 之后
        (
            "kicad-style.zip!/board-F_Cu.gbr",
            vec![kicad("F_Cu", LayerRole::CopperTop, Some(1))],
        ),
        (
            "my-board-rev-2-B_Mask.gbr",
            vec![kicad("B_Mask", LayerRole::SoldermaskBottom, None)],
        ),
    ];
    for (name, want) in cases {
        assert_eq!(classify(name), want, "{name}");
    }
    // 作业文件不是层
    assert_eq!(classify("board-job.gbrjob"), []);
}

#[test]
fn altium_style_names() {
    let cases = [
        ("board.GTL", altium("GTL", LayerRole::CopperTop, Some(1))),
        ("board.GBL", altium("GBL", LayerRole::CopperBottom, None)),
        ("board.GTS", altium("GTS", LayerRole::SoldermaskTop, None)),
        (
            "board.GBS",
            altium("GBS", LayerRole::SoldermaskBottom, None),
        ),
        ("board.GTO", altium("GTO", LayerRole::LegendTop, None)),
        ("board.GBO", altium("GBO", LayerRole::LegendBottom, None)),
        ("board.GTP", altium("GTP", LayerRole::PasteTop, None)),
        ("board.GBP", altium("GBP", LayerRole::PasteBottom, None)),
        (
            "board.GKO",
            found(
                Vendor::Altium,
                "GKO",
                LayerRole::Profile,
                None,
                None,
                Strength::Weak,
            ),
        ),
        (
            "board.TXT",
            found(
                Vendor::Altium,
                "TXT",
                LayerRole::Drill,
                None,
                None,
                Strength::Weak,
            ),
        ),
        ("board.GM1", altium("GM<n>", LayerRole::Other, None)),
        ("board.GD2", altium("GD<n>", LayerRole::Other, None)),
        ("board.GG1", altium("GG<n>", LayerRole::Other, None)),
        ("board.GPT", altium("GPT", LayerRole::Other, None)),
        ("board.GPB", altium("GPB", LayerRole::Other, None)),
        // 钻孔文件名中的镀铜标记
        (
            "board-Plated.TXT",
            found(
                Vendor::Altium,
                "TXT",
                LayerRole::Drill,
                None,
                Some(Plating::Plated),
                Strength::Weak,
            ),
        ),
        (
            "board-RoundHoles-NonPlated.TXT",
            found(
                Vendor::Altium,
                "TXT",
                LayerRole::Drill,
                None,
                Some(Plating::NonPlated),
                Strength::Weak,
            ),
        ),
        ("board-nonplated.drl", altium_drl(Some(Plating::NonPlated))),
    ];
    for (name, want) in cases {
        assert_eq!(classify(name), [want], "{name}");
    }
    assert_eq!(classify("board.REP"), []);
}

#[test]
fn eagle_style_names() {
    let cases = [
        ("board.cmp", eagle("cmp", LayerRole::CopperTop, Some(1))),
        ("board.sol", eagle("sol", LayerRole::CopperBottom, None)),
        ("board.stc", eagle("stc", LayerRole::SoldermaskTop, None)),
        ("board.sts", eagle("sts", LayerRole::SoldermaskBottom, None)),
        ("board.drd", eagle("drd", LayerRole::Drill, None)),
        ("board.plc", eagle("plc", LayerRole::LegendTop, None)),
        ("board.pls", eagle("pls", LayerRole::LegendBottom, None)),
        ("board.crc", eagle("crc", LayerRole::PasteTop, None)),
        ("board.crs", eagle("crs", LayerRole::PasteBottom, None)),
        ("board.dim", eagle("dim", LayerRole::Profile, None)),
        ("board.ly2", eagle("ly<n>", LayerRole::CopperInner, Some(2))),
        (
            "board.ly15",
            eagle("ly<n>", LayerRole::CopperInner, Some(15)),
        ),
    ];
    for (name, want) in cases {
        assert_eq!(classify(name), [want], "{name}");
    }
    for name in ["board.ly1", "board.ly16", "board.gbrjob"] {
        assert_eq!(classify(name), [], "{name}");
    }
}

#[test]
fn case_insensitive_extensions() {
    let upper = classify("board.GTL");
    assert_eq!(upper, [altium("GTL", LayerRole::CopperTop, Some(1))]);
    assert_eq!(classify("board.gtl"), upper);
    assert_eq!(classify("BOARD.GTL"), upper);
    assert_eq!(classify("board.Gtl"), upper);

    let kicad_top = classify("board-F_Cu.gbr");
    assert_eq!(kicad_top, [kicad("F_Cu", LayerRole::CopperTop, Some(1))]);
    assert_eq!(classify("board-f_cu.gbr"), kicad_top);
    assert_eq!(classify("BOARD-F_CU.GBR"), kicad_top);
    assert_eq!(classify("board-in2_cu.gbr"), classify("board-In2_Cu.gbr"));
    assert_eq!(classify("board-pth.DRL"), classify("board-PTH.drl"));

    assert_eq!(classify("board.CMP"), classify("board.cmp"));
    assert_eq!(classify("board.LY3"), classify("board.ly3"));
    assert_eq!(classify("board.g2"), classify("board.G2"));
}

#[test]
fn unknown_names_no_match() {
    for name in [
        "notes.pdf",
        "board.REP",
        "README",
        "board.gbrjob",
        "board-job.gbrjob",
        "board.EXTREP",
        "board-F_Cu",
        "F_Cu.gbr",
        "board-Unknown.gbr",
        "board.GM",
        "board.GX1",
        "board-User_0.gbr",
        "pkg.zip!/docs/notes.pdf",
    ] {
        assert_eq!(classify(name), [], "{name}");
    }
    // readme.txt 会命中 Altium 的 TXT 弱规则：只有按内容嗅探为 Excellon 时才会被采用
    assert_eq!(
        classify("readme.txt"),
        [found(
            Vendor::Altium,
            "TXT",
            LayerRole::Drill,
            None,
            None,
            Strength::Weak
        )]
    );
}

#[test]
fn kicad_inner_layer_index() {
    assert_eq!(
        classify("board-In1_Cu.gbr"),
        [kicad("In<n>_Cu", LayerRole::CopperInner, Some(2))]
    );
    assert_eq!(
        classify("board-In15_Cu.gbr"),
        [kicad("In<n>_Cu", LayerRole::CopperInner, Some(16))]
    );
    assert_eq!(
        classify("board-In30_Cu.gbr"),
        [kicad("In<n>_Cu", LayerRole::CopperInner, Some(31))]
    );
    for name in ["board-In0_Cu.gbr", "board-In31_Cu.gbr", "board-In_Cu.gbr"] {
        assert_eq!(classify(name), [], "{name}");
    }
    assert_eq!(
        classify("board-User_3.gbr"),
        [kicad("User_<n>", LayerRole::Other, None)]
    );
}

#[test]
fn altium_inner_layer_index() {
    assert_eq!(
        classify("board.G1"),
        [altium("G<n>", LayerRole::CopperInner, Some(2))]
    );
    assert_eq!(
        classify("board.G30"),
        [altium("G<n>", LayerRole::CopperInner, Some(31))]
    );
    assert_eq!(
        classify("board.GP1"),
        [found(
            Vendor::Altium,
            "GP<n>",
            LayerRole::CopperInner,
            None,
            None,
            Strength::Weak
        )]
    );
    for name in ["board.G0", "board.G31", "board.GP0"] {
        assert_eq!(classify(name), [], "{name}");
    }
}

#[test]
fn eagle9_style_names() {
    let drills = found(
        Vendor::Eagle,
        "drills",
        LayerRole::Drill,
        None,
        None,
        Strength::Weak,
    );
    let layer_pair = found(
        Vendor::Eagle,
        "drill_<a>_<b>",
        LayerRole::Drill,
        None,
        None,
        Strength::Weak,
    );
    let cases = [
        (
            "copper_top.gbr",
            eagle("copper_top", LayerRole::CopperTop, Some(1)),
        ),
        (
            "copper_bottom.gbr",
            eagle("copper_bottom", LayerRole::CopperBottom, None),
        ),
        (
            "soldermask_top.gbr",
            eagle("soldermask_top", LayerRole::SoldermaskTop, None),
        ),
        (
            "soldermask_bottom.gbr",
            eagle("soldermask_bottom", LayerRole::SoldermaskBottom, None),
        ),
        (
            "silkscreen_top.gbr",
            eagle("silkscreen_top", LayerRole::LegendTop, None),
        ),
        (
            "silkscreen_bottom.gbr",
            eagle("silkscreen_bottom", LayerRole::LegendBottom, None),
        ),
        (
            "solderpaste_top.gbr",
            eagle("solderpaste_top", LayerRole::PasteTop, None),
        ),
        (
            "solderpaste_bottom.gbr",
            eagle("solderpaste_bottom", LayerRole::PasteBottom, None),
        ),
        ("profile.gbr", eagle("profile", LayerRole::Profile, None)),
        (
            "TDR1.toplayer.ger",
            eagle("toplayer", LayerRole::CopperTop, Some(1)),
        ),
        (
            "TDR1.bottomlayer.ger",
            eagle("bottomlayer", LayerRole::CopperBottom, None),
        ),
        (
            "TDR1.topsoldermask.ger",
            eagle("topsoldermask", LayerRole::SoldermaskTop, None),
        ),
        (
            "TDR1.bottomsoldermask.ger",
            eagle("bottomsoldermask", LayerRole::SoldermaskBottom, None),
        ),
        (
            "TDR1.topsilkscreen.ger",
            eagle("topsilkscreen", LayerRole::LegendTop, None),
        ),
        (
            "TDR1.bottomsilkscreen.ger",
            eagle("bottomsilkscreen", LayerRole::LegendBottom, None),
        ),
        (
            "TDR1.tcream.ger",
            eagle("tcream", LayerRole::PasteTop, None),
        ),
        (
            "TDR1.bcream.ger",
            eagle("bcream", LayerRole::PasteBottom, None),
        ),
        (
            "TDR1.boardoutline.ger",
            eagle("boardoutline", LayerRole::Profile, None),
        ),
        (
            "board.copper_top.gbr",
            eagle("copper_top", LayerRole::CopperTop, Some(1)),
        ),
        (
            "pkg.zip!/copper_top.gbr",
            eagle("copper_top", LayerRole::CopperTop, Some(1)),
        ),
        ("drills.xln", drills),
        ("TDR1.drills.xln", drills),
        ("drill_1_16.xln", layer_pair),
    ];
    for (name, want) in cases {
        assert_eq!(classify(name), [want], "{name}");
    }

    assert_eq!(classify("COPPER_TOP.GBR"), classify("copper_top.gbr"));
    assert_eq!(classify("TDR1.TopLayer.GER"), classify("TDR1.toplayer.ger"));
    assert_eq!(classify("DRILL_1_2.XLN"), [layer_pair]);
}

#[test]
fn eagle9_rules_need_exact_segment_and_extension() {
    let no_eagle_hit = [
        (
            "profile.GTL",
            [altium("GTL", LayerRole::CopperTop, Some(1))],
        ),
        (
            "board.toplayer.GTL",
            [altium("GTL", LayerRole::CopperTop, Some(1))],
        ),
        ("copper_top.drl", [altium_drl(None)]),
    ];
    for (name, want) in no_eagle_hit {
        let got = classify(name);
        assert!(got.iter().all(|m| m.vendor != Vendor::Eagle), "{name}");
        assert_eq!(got, want, "{name}");
    }

    for name in [
        "x-copper_top.gbr",
        "TINYMODULE-V3_Profile.gbr",
        "mystery.xln",
        "copper_l2.gbr",
        "drill_a_16.xln",
        "drill_1_.xln",
        "drill__16.xln",
        "drill_1_16.gbr",
        "profile.xln",
        "copper_top_x.gbr",
        "copper_top",
    ] {
        assert_eq!(classify(name), [], "{name}");
    }
}

#[test]
fn altium_gm1_outline_fallback() {
    let gm1 = Some(found(
        Vendor::Altium,
        "GM1",
        LayerRole::Profile,
        None,
        None,
        Strength::Weak,
    ));
    assert_eq!(outline_fallback("board.GM1"), gm1);
    assert_eq!(outline_fallback("board.gm1"), gm1);
    assert_eq!(outline_fallback("pkg.zip!/SimpleFOCDriver.GM1"), gm1);
    for name in [
        "board.GM2",
        "board.GM10",
        "board.GM01",
        "board.GM",
        "board.GKO",
        "GM1",
        "board.GM1.bak",
        "board-GM1.gbr",
    ] {
        assert_eq!(outline_fallback(name), None, "{name}");
    }
    // classify 不变：GM1 仍是机械层 Other
    assert_eq!(
        classify("board.GM1"),
        [altium("GM<n>", LayerRole::Other, None)]
    );
}

#[test]
fn altium_mechanical_layer_number() {
    for (name, number) in [
        ("board.GM1", Some(1)),
        ("board.gm2", Some(2)),
        ("board.GM10", Some(10)),
        ("board.GM01", Some(1)),
        ("pkg.zip!/x.GM2", Some(2)),
        ("board.GM", None),
        ("board.GM0", None),
        ("board.GM2.bak", None),
        ("board.GKO", None),
        ("GM2", None),
    ] {
        assert_eq!(mechanical_layer(name), number, "{name}");
    }
}

/// 文件头：第 i 条注释（从 0 起）在第 i + 1 行。
fn header(comments: &[&str]) -> GerberHeader {
    let comments = (1..)
        .zip(comments)
        .map(|(line, text)| HeaderComment {
            text: (*text).to_owned(),
            pos: SrcPos {
                byte_start: 0,
                byte_end: 0,
                line,
                col: 1,
            },
        })
        .collect();
    GerberHeader {
        comments,
        truncated: false,
    }
}

/// Allegro 识别记录；layers 的第 i 条（从 0 起）在第 i + 3 行。
fn allegro_record(layers: &[&str]) -> GerberHeader {
    let layers: Vec<String> = layers.iter().map(|l| format!("Layer:  {l}")).collect();
    let mut comments = vec![
        "=== begin FILE IDENTIFICATION RECORD ===",
        "File Origin:  Cadence Allegro 17.4-S000",
    ];
    comments.extend(layers.iter().map(String::as_str));
    comments.extend([
        "Mode:             Positive",
        "=== end FILE IDENTIFICATION RECORD ===",
    ]);
    header(&comments)
}

/// 命中的 (规则, 角色, 序号, 注释所在行)；不能确定时为 (原因, 行)。
type Conclusion = Result<(&'static str, LayerRole, Option<u32>, u32), (&'static str, u32)>;

fn conclude(
    path: &str,
    header: &GerberHeader,
    vendor: Vendor,
    strength: Strength,
) -> Option<Conclusion> {
    Some(match classify_header(path, header)? {
        HeaderMatch::Found { found, pos } => {
            assert_eq!((found.vendor, found.strength), (vendor, strength));
            assert_eq!(found.plating, None);
            Ok((found.rule, found.role, found.copper_index, pos.line))
        }
        HeaderMatch::Undecided { reason, pos } => Err((reason, pos.line)),
    })
}

fn allegro(header: &GerberHeader) -> Option<Conclusion> {
    conclude("dir/any.art", header, Vendor::Allegro, Strength::Exact)
}

#[test]
fn allegro_header_rules() {
    let top = Ok(("ETCH/TOP", LayerRole::CopperTop, Some(1), 3));
    let cases: [(&[&str], Conclusion); 25] = [
        // A1–A3
        (&["ETCH/TOP", "PIN/TOP", "VIA CLASS/TOP"], top),
        (&["Etch/Top", "pin/TOP", "ETCH/TOP"], top),
        (&["ETCH / TOP"], top),
        (
            &[
                "ETCH/TOP",
                "BOARD GEOMETRY/OUTLINE",
                "BOARD GEOMETRY/PLATING_BAR",
                "DRAWING FORMAT/TITLE_BLOCK",
            ],
            top,
        ),
        (
            &["PIN/BOTTOM", "ETCH/BOTTOM"],
            Ok(("ETCH/BOTTOM", LayerRole::CopperBottom, None, 4)),
        ),
        (
            &["ETCH/L2_GND", "PIN/l2_gnd", "ANTI ETCH/L2_GND"],
            Ok(("ETCH/<name>", LayerRole::CopperInner, None, 3)),
        ),
        // A5：焊盘、板框、图框与制造说明都不影响
        (
            &["PIN/SOLDERMASK_TOP", "VIA CLASS/SOLDERMASK_TOP"],
            Ok(("SOLDERMASK_TOP", LayerRole::SoldermaskTop, None, 3)),
        ),
        (
            &["BOARD GEOMETRY/soldermask_bottom"],
            Ok(("SOLDERMASK_BOTTOM", LayerRole::SoldermaskBottom, None, 3)),
        ),
        (
            &["PIN/PASTEMASK_TOP"],
            Ok(("PASTEMASK_TOP", LayerRole::PasteTop, None, 3)),
        ),
        (
            &["BOARD GEOMETRY/OUTLINE", "PIN/PASTEMASK_BOTTOM"],
            Ok(("PASTEMASK_BOTTOM", LayerRole::PasteBottom, None, 4)),
        ),
        (
            &["PIN/TOP", "REF DES/SILKSCREEN_TOP", "MANUFACTURING/PEN3"],
            Ok(("SILKSCREEN_TOP", LayerRole::LegendTop, None, 4)),
        ),
        (
            &["PIN/BOTTOM", "REF DES/SILKSCREEN_BOTTOM"],
            Ok(("SILKSCREEN_BOTTOM", LayerRole::LegendBottom, None, 4)),
        ),
        (
            &["MANUFACTURING/AUTOSILK_TOP"],
            Ok(("AUTOSILK_TOP", LayerRole::LegendTop, None, 3)),
        ),
        (
            &["MANUFACTURING/AUTOSILK_BOTTOM", "REF DES/SILKSCREEN_BOTTOM"],
            Ok(("AUTOSILK_BOTTOM", LayerRole::LegendBottom, None, 3)),
        ),
        // A8
        (
            &["BOARD GEOMETRY/OUTLINE"],
            Ok(("OUTLINE", LayerRole::Profile, None, 3)),
        ),
        (
            &[
                "BOARD GEOMETRY/CUTOUT",
                "BOARD GEOMETRY/DESIGN_OUTLINE",
                "BOARD GEOMETRY/OUTLINE",
            ],
            Ok(("OUTLINE", LayerRole::Profile, None, 4)),
        ),
        // A9
        (
            &[
                "BOARD GEOMETRY/OUTLINE",
                "BOARD GEOMETRY/DIMENSION",
                "PACKAGE GEOMETRY/DIMENSION",
            ],
            Ok(("OUTLINE+other", LayerRole::Other, None, 4)),
        ),
        (
            &["DRAWING FORMAT/OUTLINE", "BOARD GEOMETRY/DESIGN_OUTLINE"],
            Ok(("OUTLINE+other", LayerRole::Other, None, 3)),
        ),
        // A10
        (
            &["PACKAGE GEOMETRY/ASSEMBLY_TOP", "REF DES/ASSEMBLY_TOP"],
            Ok(("no_fabrication_layer", LayerRole::Other, None, 3)),
        ),
        (
            &["BOARD GEOMETRY/CUTOUT"],
            Ok(("no_fabrication_layer", LayerRole::Other, None, 3)),
        ),
        // A4、A6、A7、A11：位置为第一条矛盾的内容
        (
            &["ETCH/TOP", "PIN/TOP", "VIA CLASS/BOTTOM"],
            Err((
                "the Allegro film combines a copper layer with another copper, mask, paste, \
                 legend or assembly layer",
                5,
            )),
        ),
        (
            &["PIN/SOLDERMASK_TOP", "PIN/SOLDERMASK_BOTTOM"],
            Err((
                "the Allegro film combines several mask, paste, legend or assembly layers",
                4,
            )),
        ),
        (
            &["REF DES/SILKSCREEN_TOP", "PACKAGE GEOMETRY/ASSEMBLY_TOP"],
            Err((
                "the Allegro film combines several mask, paste, legend or assembly layers",
                4,
            )),
        ),
        (
            &["BOARD GEOMETRY/OUTLINE", "CONDUCTOR/TOP"],
            Err((
                "the Allegro film contains pads or vias but no ETCH content",
                4,
            )),
        ),
        (
            &["BOARD GEOMETRY/OUTLINE", "ROUTE KEEPOUT/ALL"],
            Err((
                "the content of the Allegro film does not determine a fabrication layer",
                4,
            )),
        ),
    ];
    for (layers, expected) in cases {
        assert_eq!(
            allegro(&allegro_record(layers)),
            Some(expected),
            "{layers:?}"
        );
    }
}

#[test]
fn allegro_unusable_records() {
    let good = allegro_record(&["ETCH/L2"]);
    let edited = |edit: &dyn Fn(&mut Vec<HeaderComment>)| {
        let mut header = good.clone();
        edit(&mut header.comments);
        allegro(&header)
    };
    let reason = |conclusion: Option<Conclusion>| match conclusion {
        Some(Err((reason, _))) => reason,
        other => panic!("{other:?}"),
    };
    let record = "the Allegro file header does not contain exactly one complete FILE \
                  IDENTIFICATION RECORD";
    assert_eq!(reason(edited(&|c| drop(c.remove(0)))), record);
    assert_eq!(reason(edited(&|c| drop(c.pop()))), record);
    assert_eq!(reason(edited(&|c| c.rotate_left(1))), record);
    assert_eq!(reason(edited(&|c| c.extend_from_within(..))), record);

    let mode = "the Allegro file header does not contain exactly one Mode line with the value \
                Positive";
    assert_eq!(reason(edited(&|c| drop(c.remove(3)))), mode);
    assert_eq!(reason(edited(&|c| c.insert(3, c[3].clone()))), mode);
    assert_eq!(
        reason(edited(&|c| c[3].text = "Mode: Negative".to_owned())),
        mode
    );

    // 有损解码后不可区分的名字不能比较
    let content = "the Allegro file header has no Layer line, or one that cannot be read as \
                   CLASS/SUBCLASS";
    assert_eq!(reason(allegro(&allegro_record(&[]))), content);
    for bad in ["TOP", "/TOP", "ETCH/", "/", "", "ETCH/\u{FFFD}1"] {
        let record = allegro_record(&["ETCH/L2", bad]);
        assert_eq!(allegro(&record), Some(Err((content, 4))), "{bad:?}");
        assert_eq!(inner_layer_name(&record), None);
    }

    let truncated = GerberHeader {
        truncated: true,
        ..good.clone()
    };
    assert_eq!(
        reason(allegro(&truncated)),
        "the Allegro file header is longer than the limit for reading it"
    );

    // 不是 Allegro 的文件头：规则不适用
    assert_eq!(edited(&|c| drop(c.remove(1))), None);
    assert_eq!(
        edited(&|c| c[1].text = "File Origin: Other".to_owned()),
        None
    );
    assert_eq!(allegro(&GerberHeader::default()), None);
}

#[test]
fn allegro_inner_layer_names() {
    assert_eq!(
        inner_layer_name(&allegro_record(&["PIN/L2_GND", "ETCH/L2_GND"])),
        Some("L2_GND")
    );
    for layers in [["ETCH/TOP"], ["ETCH/BOTTOM"], ["PIN/L2"]] {
        assert_eq!(inner_layer_name(&allegro_record(&layers)), None);
    }

    let cases: [(&[&str], Option<&[u32]>); 54] = [
        (&["L2_GND1", "L3_SIG1"], Some(&[2, 3])),
        (&["GND02", "ART03", "GND04", "POWER05"], Some(&[2, 3, 4, 5])),
        (&["GND", "PWR"], None),
        (&["GND1", "PWR2"], None),
        (&["L2", "L4"], None),
        (&["GND2", "GND2"], None),
        // 只有写明是层号的数字才参与：GND3、SIG2 中的数字是普通编号
        (&["GND3_L2", "SIG2_L3"], Some(&[2, 3])),
        (&["L2_GND03", "L3_SIG02"], None),
        (&["L4", "L2", "L3"], Some(&[4, 2, 3])),
        // 两列给出相同的顺序；层号之外的数字不参与
        (&["L2_ART02", "L3_ART03"], Some(&[2, 3])),
        (&["L2_P2", "L3_P3"], Some(&[2, 3])),
        (&["1V8_L3", "1V8_L2"], Some(&[3, 2])),
        // 一个名字没有数字；数值溢出的列不计
        (&["L2", "GND"], None),
        (&["L2_99999999999", "L3_1"], Some(&[2, 3])),
        (&["99999999999"], None),
        (&["L99999999999"], None),
        // 电压
        (&["PWR_3V3", "PWR_2V5"], None),
        (&["VCC3V3", "GND2"], None),
        (&["PWR_5V2", "PWR_4V3"], None),
        (&["VCC_3_3", "VCC_2_5"], None),
        (&["P3_3V", "P2_5V"], None),
        (&["VDD_3", "VDD_2"], None),
        (&["VDD_1V03", "VDD_1V02"], None),
        (&["VDD_1P03", "VDD_1P02"], None),
        (&["VDD_1_03V", "VDD_1_02V"], None),
        (&["P03V3", "P02V5"], None),
        // 前缀恰好是层号前缀的电压；V、P 之后不是数字的仍是层号
        (&["L3V3", "L2V5"], None),
        (&["l3p3", "L2p5"], None),
        (&["L2V5_L3", "L3V3_L2"], Some(&[3, 2])),
        (&["L2GND1", "L4PWR1", "L3VCC1"], Some(&[2, 4, 3])),
        // 两位数字须与字母在同一分段，不要求以 0 开头
        (&["SIG_03", "SIG_02"], None),
        (
            &[
                "GND02", "SIG03", "SIG04", "GND05", "PWR06", "PWR07", "GND08", "SIG09", "SIG10",
                "GND11",
            ],
            Some(&[2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
        ),
        // 前缀与两位数字是两种写法，各自给出顺序，不在一列中混用：两位的电压与编号不影响前缀后的层号
        (
            &[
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
            ],
            Some(&[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
        ),
        (&["PWR03_L2", "GND02_L3", "SIG_L4"], Some(&[2, 3, 4])),
        (&["GND_L2", "VCC33_L3"], Some(&[2, 3])),
        (&["L2_GND", "PWR03"], None),
        // 两种写法的顺序不同；相同；ART03、L02 同时属于两种
        (&["GND02_L3", "PWR03_L2"], None),
        (&["PWR03_L3", "GND02_L2"], Some(&[3, 2])),
        (&["ART03", "L02"], Some(&[3, 2])),
        (&["L02", "GND03"], Some(&[2, 3])),
        (&["L02", "PWR_L3"], Some(&[2, 3])),
        // 没有前缀写法的顺序时，名字中另有数字就不能确定两位的一个是层号
        (&["GND03_L2", "PWR02"], None),
        (&["PWR03_L2", "GND02_L3", "SIG04"], None),
        (&["PWR03_L1", "GND02_L2"], None),
        (&["PWR03_L2", "GND02_L2"], None),
        (&["PWR03_L2V5", "GND02_L3V3"], None),
        (&["PWR03_IN2", "GND02_IN3"], None),
        (&["PWR03_2", "GND02_3"], None),
        (&["PWR03IN2", "GND02"], None),
        (&["GND02", "PWR03_3V3"], None),
        // 层号的前缀须为整个字母串，且在分段开头
        (&["VL3", "VL2"], None),
        (&["1L3", "1L2"], None),
        (
            &["lyr2", "Layer3", "LAY4-PWR1", "LY5", "art6", "SIG_L7"],
            Some(&[2, 3, 4, 5, 6, 7]),
        ),
        (
            &[
                "L2_GND1", "L3_SIG1", "L4_GND2", "L5_SIG2", "L6_GND3", "L7_PWR1", "L8_PWR2",
                "L9_GND4", "L10_SIG3",
            ],
            Some(&[2, 3, 4, 5, 6, 7, 8, 9, 10]),
        ),
    ];
    for (names, expected) in cases {
        assert_eq!(inner_indices(names).as_deref(), expected, "{names:?}");
    }
}

#[test]
fn pads_names() {
    let generator = header(&[
        "other",
        "PADS 9.5 Build Number: 000000 generated Gerber (RS-274-X) file",
    ]);
    let pads = |name: &str| {
        let path = format!("TOP/{name}");
        conclude(&path, &generator, Vendor::Pads, Strength::Weak).expect("a PADS header")
    };
    for (name, rule, role, index) in [
        ("01_top.pho", "top", LayerRole::CopperTop, Some(1)),
        ("TOP", "top", LayerRole::CopperTop, Some(1)),
        ("bottom.pho", "bottom", LayerRole::CopperBottom, None),
        (
            "Top_soldermask.pho",
            "top_soldermask",
            LayerRole::SoldermaskTop,
            None,
        ),
        (
            "soldermask_bottom.pho",
            "bottom_soldermask",
            LayerRole::SoldermaskBottom,
            None,
        ),
        (
            "top_solder_mask.pho",
            "top_soldermask",
            LayerRole::SoldermaskTop,
            None,
        ),
        (
            "07 Bottom pastemask.pho",
            "bottom_pastemask",
            LayerRole::PasteBottom,
            None,
        ),
        (
            "Paste-mask.top.pho",
            "top_pastemask",
            LayerRole::PasteTop,
            None,
        ),
        (
            "TOP-SILKSCREEN.pho",
            "top_silkscreen",
            LayerRole::LegendTop,
            None,
        ),
        (
            "bottom__silkscreen_.pho",
            "bottom_silkscreen",
            LayerRole::LegendBottom,
            None,
        ),
    ] {
        assert_eq!(pads(name), Ok((rule, role, index, 2)), "{name}");
    }
    for name in [
        "bot.pho",
        "top_copper.pho",
        "inner1.pho",
        "02_gnd.pho",
        "01_02_top.pho",
        "top2.pho",
        "top_bottom.pho",
        "top_top.pho",
        "top_drill.pho",
        "01.pho",
        ".pho",
        "",
        // 非 ASCII 的文字属于分段，不是分隔符
        "top\u{5C42}.pho",
        "\u{9876}_top.pho",
    ] {
        assert!(pads(name).is_err(), "{name}");
    }

    // 生成器必须是 PADS
    for comments in [
        &["top layer"][..],
        &["PADS 9.5"],
        &["made by PADS 9.5, generated Gerber"],
        &["PADSX generated Gerber"],
        &[],
    ] {
        assert_eq!(classify_header("top.pho", &header(comments)), None);
    }
}

/// 文件头为 DipTrace 且扩展名为 G<n> 时是内层铜，单个文件不给序号。
#[test]
fn diptrace_header_rules() {
    let generator = "DipTrace 2.4.0.2";
    let hit = |path: &str, comments: &[&str]| {
        let header = header(comments);
        conclude(path, &header, Vendor::DipTrace, Strength::Weak)
    };
    let inner = |line: u32| Some(Ok(("G<n>", LayerRole::CopperInner, None, line)));
    for name in ["dir/b.g1", "b.G2", "b.g30"] {
        assert_eq!(hit(name, &[generator]), inner(1), "{name}");
    }
    assert_eq!(hit("b.g2", &["other", generator]), inner(2));

    for name in ["b.g0", "b.g31", "b.gp1", "b.gtl", "b.gbr"] {
        assert_eq!(hit(name, &[generator]), None, "{name}");
    }
    for comments in [
        &[][..],
        &["other"],
        &["DipTraceX 2.4"],
        &["Made with DipTrace 2.4"],
    ] {
        assert_eq!(hit("b.g2", comments), None, "{comments:?}");
    }
}

#[test]
fn diptrace_inner_indices() {
    let cases: [(&[&str], Option<&[u32]>); 12] = [
        (&["dir/a.g1"], Some(&[2])),
        (&["dir/a.g1", "b.G2"], Some(&[2, 3])),
        (&["a.g1", "b.g2", "c.g3", "d.g4"], Some(&[2, 3, 4, 5])),
        (&["a.g2", "b.g3"], Some(&[2, 3])),
        (&["a.g3", "b.g2"], Some(&[3, 2])),
        (&["a.g2", "b.g3", "c.g4", "d.g5"], Some(&[2, 3, 4, 5])),
        // 铜层数会是奇数：更可能是缺了 G1
        (&["a.g2"], None),
        (&["a.g2", "b.g3", "c.g4"], None),
        (&["a.g3", "b.g4"], None),
        (&["a.g2", "b.g4"], None),
        (&["a.g1", "b.g3"], None),
        (&["a.g2", "b.g2"], None),
    ];
    for (paths, expected) in cases {
        assert_eq!(
            diptrace::inner_indices(paths).as_deref(),
            expected,
            "{paths:?}"
        );
    }
}

/// Mode 行为 mode（None 时没有）的 Allegro 识别记录；truncated 为文件头过长。
fn allegro_film(layers: &[&str], mode: Option<&str>, truncated: bool) -> GerberHeader {
    let mut header = allegro_record(layers);
    let at = header.comments.len() - 2;
    match mode {
        Some(mode) => header.comments[at].text = format!("Mode:             {mode}"),
        None => drop(header.comments.remove(at)),
    }
    header.truncated = truncated;
    header
}

/// 文件头不能确定角色时，能读出的内容与文件名给出的角色是否矛盾；记录不完整或不是正片时同样判断。
#[test]
fn allegro_name_compatibility() {
    use LayerRole::{
        CopperBottom, CopperInner, CopperTop, Other, Profile, SoldermaskBottom, SoldermaskTop,
    };
    const OUTLINE: &str = "BOARD GEOMETRY/OUTLINE";
    const DIMENSION: &str = "BOARD GEOMETRY/DIMENSION";
    const MASK: &str = "PIN/SOLDERMASK_TOP";
    const PASTE: &str = "PIN/PASTEMASK_TOP";
    const KEEPOUT: &str = "ROUTE KEEPOUT/ALL";
    const LEGEND: &str = "REF DES/SILKSCREEN_TOP";
    const ASSEMBLY: &str = "PACKAGE GEOMETRY/ASSEMBLY_TOP";
    let rows: [(&[&str], &str, LayerRole, bool); 23] = [
        (&["ETCH/TOP", "ETCH/BOTTOM"], "Positive", CopperTop, false),
        (&["ETCH/TOP"], "Negative", CopperTop, true),
        (&["ETCH/TOP"], "Negative", CopperBottom, false),
        (&["ETCH/L2"], "Negative", CopperInner, true),
        (&[], "Positive", CopperTop, true),
        (&["PIN/TOP"], "Positive", CopperTop, true),
        (&[KEEPOUT], "Positive", CopperTop, true),
        (&[MASK, PASTE], "Positive", CopperTop, false),
        (&["PIN/TOP", MASK, PASTE], "Positive", CopperBottom, false),
        (&[MASK, LEGEND], "Negative", CopperInner, false),
        (&["PIN/TOP", ASSEMBLY], "Positive", CopperTop, false),
        (&["PIN/TOP", ASSEMBLY], "Positive", Other, true),
        (&[MASK, ASSEMBLY], "Positive", SoldermaskTop, true),
        (&[MASK, PASTE], "Positive", SoldermaskTop, true),
        (&[OUTLINE, MASK, PASTE], "Positive", SoldermaskTop, true),
        (&[MASK], "Negative", SoldermaskBottom, false),
        (&[OUTLINE], "Negative", Profile, true),
        (&[OUTLINE], "Negative", Other, true),
        (&[OUTLINE], "Negative", CopperTop, false),
        (&[OUTLINE, DIMENSION, KEEPOUT], "Positive", Profile, false),
        (&[OUTLINE, DIMENSION, KEEPOUT], "Positive", Other, false),
        (&[OUTLINE, DIMENSION], "Negative", Other, false),
        (&[DIMENSION], "Negative", Other, true),
    ];
    for (layers, mode, role, allowed) in rows {
        let film = allegro_film(layers, Some(mode), false);
        let found = allows_name(&film, role);
        assert_eq!(found, Some(allowed), "{layers:?} {mode} {role:?}");
    }
    // 不是 Allegro 的文件头：不适用
    assert_eq!(allows_name(&GerberHeader::default(), CopperTop), None);
}

/// 有一条 Mode 行为 Negative（不分大小写）时给出它的位置，不要求记录完整。
#[test]
fn allegro_negative_mode() {
    let line = |header: &GerberHeader| negative_mode(header).map(|pos| pos.line);
    let film = |mode| allegro_film(&["ETCH/L2"], mode, false);
    // 唯一的 Layer 行在第 3 行，Mode 行在第 4 行
    for (mode, expected) in [
        (Some("Positive"), None),
        (Some("Not Negative"), None),
        (None, None),
        (Some("Negative"), Some(4)),
        (Some("NEGATIVE"), Some(4)),
    ] {
        assert_eq!(line(&film(mode)), expected, "{mode:?}");
    }
    let record = |comments: &[&str]| {
        let origin = "File Origin:  Cadence Allegro 17.4-S000";
        header(&[&[origin], comments].concat())
    };
    assert_eq!(
        line(&record(&["Mode: Positive", "Mode: Negative"])),
        Some(3)
    );
    assert_eq!(
        line(&record(&["Mode: Negative", "Mode: Positive"])),
        Some(2)
    );
    assert_eq!(
        line(&allegro_film(&["ETCH/L2"], Some("Negative"), true)),
        Some(4)
    );

    // 不是 Allegro 的文件头：不适用
    let other = header(&["File Origin:  Other CAM 1.0", "Mode: Negative"]);
    assert_eq!(line(&other), None);
}

/// 写明 ETCH 的底片上第一条不是导体、焊盘或过孔的内容；没有 ETCH 的底片不适用。
#[test]
fn allegro_non_copper_on_etch() {
    // 第 i 条 Layer 行（从 0 起）在第 i + 3 行
    let rows: [(&[&str], Option<u32>); 9] = [
        (&["ETCH/TOP", "BOARD GEOMETRY/OUTLINE"], Some(4)),
        (
            &["DRAWING FORMAT/TITLE_BLOCK", "PIN/TOP", "ETCH/TOP"],
            Some(3),
        ),
        (&["ETCH/TOP", "PIN/TOP", "REF DES/SILKSCREEN_TOP"], Some(5)),
        (&["ETCH/TOP", "PIN/SOLDERMASK_TOP"], Some(4)),
        (&["ETCH/L2", "ROUTE KEEPOUT/ALL"], Some(4)),
        (&["ETCH/L2", "PIN/L2", "VIA CLASS/L2", "ANTI ETCH/L2"], None),
        (&["etch/L2"], None),
        (&["PIN/TOP", "BOARD GEOMETRY/OUTLINE"], None),
        (&[], None),
    ];
    for (layers, expected) in rows {
        let line = |header: &GerberHeader| non_copper_on_etch(header).map(|pos| pos.line);
        assert_eq!(line(&allegro_record(layers)), expected, "{layers:?}");
        // 记录不完整或不是正片时同样判断
        let film = allegro_film(layers, Some("Negative"), true);
        assert_eq!(line(&film), expected, "{layers:?}");
    }
    let other = header(&["Layer: ETCH/TOP", "Layer: BOARD GEOMETRY/OUTLINE"]);
    assert_eq!(non_copper_on_etch(&other), None);
}

/// 角色不能确定的底片是否可能有铜：写明 ETCH 的可能有；记录完整且没有任何导体内容的没有；其余不能判断。
#[test]
fn allegro_states_copper() {
    const MASK: &str = "PIN/SOLDERMASK_TOP";
    const PASTE: &str = "PIN/PASTEMASK_TOP";
    const LEGEND: &str = "REF DES/SILKSCREEN_TOP";
    const ASSEMBLY: &str = "PACKAGE GEOMETRY/ASSEMBLY_TOP";
    let copper: [&[&str]; 4] = [
        &["ETCH/GND"],
        &["ETCH/TOP", LEGEND],
        &["ETCH/TOP", ASSEMBLY],
        &["PIN/TOP", "etch/TOP", "ETCH/BOTTOM"],
    ];
    let none: [&[&str]; 5] = [
        &[MASK, PASTE],
        &[LEGEND, ASSEMBLY],
        &[MASK],
        &[MASK, "ROUTE KEEPOUT/ALL"],
        &["BOARD GEOMETRY/OUTLINE", "DRAWING FORMAT/TITLE_BLOCK"],
    ];
    let unclear: [&[&str]; 7] = [
        &[],
        &["PIN/TOP"],
        &["ROUTE KEEPOUT/ALL"],
        &["CONDUCTOR/GND", MASK, PASTE],
        &["ANTI ETCH/GND", LEGEND],
        &["PIN/TOP", ASSEMBLY],
        &[MASK, "no subclass"],
    ];
    for (rows, expected) in [
        (&copper[..], Some(true)),
        (&none[..], Some(false)),
        (&unclear[..], None),
    ] {
        for layers in rows {
            for mode in [Some("Positive"), Some("Negative"), None] {
                let film = allegro_film(layers, mode, false);
                assert_eq!(states_copper(&film), expected, "{layers:?} {mode:?}");
                // 记录不完整：没有读到的部分可能写明了铜
                let film = allegro_film(layers, mode, true);
                let expected = expected.filter(|copper| *copper);
                assert_eq!(states_copper(&film), expected, "{layers:?} {mode:?}");
            }
        }
    }
    let other = header(&["Layer: ETCH/TOP"]);
    assert_eq!(states_copper(&other), None);
}

/// Eagle 的层号从两端向中间使用：只有对称的集合能换算，与文件次序无关。
#[test]
fn eagle_inner_indices() {
    let many: Vec<String> = (0..40).map(|i| format!("a{i}.ly2")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let all: Vec<String> = (2..=15).map(|i| format!("a.ly{i}")).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let consecutive: Vec<u32> = (2..=15).collect();
    let rows: [(&[&str], Option<&[u32]>); 11] = [
        (&["dir/p.ly2", "p.LY15"], Some(&[2, 3])),
        (&["p.ly15", "p.ly2"], Some(&[3, 2])),
        (&["p.ly2", "p.ly3", "p.ly14", "p.ly15"], Some(&[2, 3, 4, 5])),
        (&all, Some(&consecutive)),
        (&["p.ly2", "p.ly3"], None),
        (&["p.ly2", "p.ly3", "p.ly15"], None),
        (&["p.ly3", "p.ly14"], None),
        (&["p.ly2", "p.ly2"], None),
        (&["p.ly2"], None),
        (&["p.ly2", "p.g15"], None),
        (&many, None),
    ];
    for (paths, expected) in rows {
        let found = eagle::inner_indices(paths);
        assert_eq!(found.as_deref(), expected, "{paths:?}");
    }
}

/// 介质层的扩展名只含数字，不分位数。
#[test]
fn dielectric_names() {
    for name in ["b.1", "dir.x/b.v2.12"] {
        assert!(names_dielectric(name), "{name}");
    }
    for name in ["b.G1", "b.1a", "b.", "1", "b.1/x", "b.\u{0661}", ""] {
        assert!(!names_dielectric(name), "{name}");
    }
}

/// 说明层的文件名不是铜层；铜层、板框与没有规则的文件名都不能这样断定。
#[test]
fn non_copper_names() {
    for name in [
        "b.GTS",
        "b.gbp",
        "b.GD1",
        "b.GM2",
        "b.GPT",
        "p-B_Paste.gbr",
        "p-Edge_Cuts.gml",
        "dir/X.GTA",
        "x.gba",
        "x.GME",
        "x.GML",
        "x.GDL",
        "x.GDD",
        "x.GCL",
        "x.GTSL",
        "x.GBSL",
        "x.GM",
        "x-macro.APR_LIB",
        "x.apr_lib",
        "p-Drawings.gbr",
        "p-Comments.gbr",
        "p-Eco1.gbr",
        "p-Eco2.gbr",
        "p-PCB_Edges.gbr",
        "p-pcb.edges.gbr",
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
        "dir/p-Dwgs.User.gbr",
        "p-B.Mask.gbr",
    ] {
        assert!(names_non_copper(name), "{name}");
    }
    for name in [
        "b.GTL",
        "b.G1",
        "b.GP1",
        "p-In1_Cu.gbr",
        "p-In1_Cu.GTS",
        "p-F_Cu.gml",
        "p.ly2",
        "b.GKO",
        "b.txt",
        "x.gbr",
        "x.art",
        "x.gl2",
        "x.G2L",
        "b.2",
        "p-GND.gbr",
        "p-Inner1_Cu.gbr",
        "p-F.Cu.gbr",
        "p-In1.Cu.gbr",
        "Drawings.gbr",
        "p-Drawings",
        "GML",
        "",
    ] {
        assert!(!names_non_copper(name), "{name}");
    }
}

/// 只看内容：不能确定角色的底片也算，铜、阻焊、钢网、丝印除外。
#[test]
fn allegro_mixed_outline() {
    let mixed: [&[&str]; 6] = [
        &["BOARD GEOMETRY/OUTLINE", "BOARD GEOMETRY/DIMENSION"],
        &[
            "DRAWING FORMAT/TITLE_BLOCK",
            "BOARD GEOMETRY/DESIGN_OUTLINE",
        ],
        &[
            "BOARD GEOMETRY/OUTLINE",
            "BOARD GEOMETRY/DIMENSION",
            "ROUTE KEEPOUT/ALL",
        ],
        &["BOARD GEOMETRY/OUTLINE", "COMPONENT VALUE/SILKSCREEN"],
        &["PIN/TOP", "BOARD GEOMETRY/OUTLINE"],
        &["ETCH/TOP", "ETCH/BOTTOM", "BOARD GEOMETRY/OUTLINE"],
    ];
    for layers in mixed {
        assert!(mixed_outline(&allegro_record(layers)), "{layers:?}");
    }
    let others: [&[&str]; 7] = [
        &["BOARD GEOMETRY/OUTLINE"],
        &["BOARD GEOMETRY/OUTLINE", "BOARD GEOMETRY/CUTOUT"],
        &["BOARD GEOMETRY/DIMENSION"],
        &["ROUTE KEEPOUT/ALL"],
        &["ETCH/TOP", "BOARD GEOMETRY/OUTLINE"],
        &["PIN/SOLDERMASK_TOP", "BOARD GEOMETRY/OUTLINE"],
        &["REF DES/SILKSCREEN_TOP", "BOARD GEOMETRY/OUTLINE"],
    ];
    for layers in others {
        assert!(!mixed_outline(&allegro_record(layers)), "{layers:?}");
    }
    assert!(!mixed_outline(&GerberHeader::default()));

    // 记录不完整或不是正片时，按能读出的内容判断
    for (mode, truncated) in [
        (Some("Negative"), false),
        (None, false),
        (Some("Positive"), true),
    ] {
        let film = |layers: &[&str]| allegro_film(layers, mode, truncated);
        assert!(mixed_outline(&film(mixed[0])), "{mode:?} {truncated}");
        for layers in others {
            assert!(!mixed_outline(&film(layers)), "{mode:?} {layers:?}");
        }
        assert!(!mixed_outline(&film(&[])), "{mode:?} {truncated}");
    }
}

#[test]
fn designspark_board_outline_name() {
    let generator = "DesignSpark PCB Gerber Version 0.0 Build 0000";
    let hit = |path: &str, comments: &[&str]| {
        board_outline(path, &header(comments)).map(|(found, pos)| {
            let expected = found_designspark();
            assert_eq!(found, expected);
            pos.line
        })
    };
    for name in [
        "X - Y - Board Outline.gbr",
        "dir - x/board outline.gbr",
        "a - BOARD OUTLINE",
    ] {
        assert_eq!(hit(name, &[generator]), Some(1), "{name}");
    }
    for name in [
        "Board Outline 2.gbr",
        "Old Board Outline.gbr",
        "x-Board Outline.gbr",
        "Board Outline - Top.gbr",
        "Board Outline/x.gbr",
        "BoardOutline.gbr",
    ] {
        assert_eq!(hit(name, &[generator]), None, "{name}");
    }
    let name = "Board Outline.gbr";
    assert_eq!(hit(name, &[]), None);
    assert_eq!(hit(name, &["other"]), None);
    assert_eq!(hit(name, &["other", generator]), None);
    // 只是候选：不进入文件头规则的结论
    assert_eq!(classify_header(name, &header(&[generator])), None);
}

#[test]
fn designspark_drill_data_name() {
    let generator = "DesignSpark PCB Gerber Version 0.0 Build 0000";
    let hit = |name: &str, comments: &[&str]| classify_header(name, &header(comments));
    for name in [
        "X - Gerber Drill Data - [Through Hole].gbr",
        "dir/x - gerber drill data - [Top-Inner 1].gbr",
        "X - Gerber Drill Data - [Through Hole].DRL",
    ] {
        let Some(HeaderMatch::Found { found, pos }) = hit(name, &[generator]) else {
            panic!("{name}");
        };
        assert_eq!(pos.line, 1, "{name}");
        assert_eq!(found.vendor, Vendor::DesignSpark, "{name}");
        assert_eq!(found.rule, "Gerber Drill Data", "{name}");
        assert_eq!(found.role, LayerRole::Drill, "{name}");
        assert_eq!((found.plating, found.strength), (None, Strength::Weak));
    }
    for name in [
        "X - Drill Ident Drawing - [Through Hole].gbr",
        "X - Gerber Drill Data.gbr",
        "Gerber Drill Data - Top - x.gbr",
        "X - Old Gerber Drill Data - [Through Hole].gbr",
    ] {
        assert_eq!(hit(name, &[generator]), None, "{name}");
    }
    let name = "X - Gerber Drill Data - [Through Hole].gbr";
    assert_eq!(hit(name, &["other"]), None);
}

#[test]
fn altium_x2_drill_names() {
    let drill = |rule, plating| NamingMatch {
        plating: Some(plating),
        ..altium(rule, LayerRole::Drill, None)
    };
    for (name, expected) in [
        ("a_b_PTH_Drill.gbr", drill("PTH_Drill", Plating::Plated)),
        ("board_pth_drill.GBR", drill("PTH_Drill", Plating::Plated)),
        (
            "board_npth_drill.gbr",
            drill("NPTH_Drill", Plating::NonPlated),
        ),
        ("PTH_Drill.gbr", drill("PTH_Drill", Plating::Plated)),
    ] {
        assert_eq!(gerber_drill(name), Some(expected), "{name}");
        assert_eq!(classify(name), [], "{name}");
    }
    for name in [
        "board_pth_drill_map.gbr",
        "board_drillmap_1.gbr",
        "Gerber_DrillDrawingLayer.gbr",
        "board_xpth_drill.gbr",
        "board-PTH_drill.gbr",
        "pth_drill.txt.pdf",
        "drill.gbr",
        "board_PTH_Drill.drl",
    ] {
        assert_eq!(gerber_drill(name), None, "{name}");
    }
}

fn found_designspark() -> NamingMatch {
    found(
        Vendor::DesignSpark,
        "Board Outline",
        LayerRole::Profile,
        None,
        None,
        Strength::Weak,
    )
}
