//! 厂商文件名规则：TASK-007 三个样例包的文件名（直接写在测试里，不读 fixtures）、ASCII 大小写、
//! 内层序号与无关名称。

use copperlens_model::drill::Plating;
use copperlens_model::layer::LayerRole;
use copperlens_naming::{classify, NamingMatch, Strength, Vendor};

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
