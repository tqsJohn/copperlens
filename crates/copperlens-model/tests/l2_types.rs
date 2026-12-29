//! L2 类型：BBox 边界与 i64 极值、X2 .FileFunction 与 layer_role 覆盖值的解析、属性集驻留、
//! LayerRole / Plating 等枚举的 JSON 字符串、SrcPos → Span。

use std::collections::BTreeMap;

use copperlens_model::attrs::{AttrSetId, AttrTable, Attribute};
use copperlens_model::decimal::Decimal;
use copperlens_model::drill::Plating;
use copperlens_model::graphics::{
    ApertureTransform, BBox, FilePolarity, ImagePolarity, Mirror, Polarity, RegionValidity, SrcPos,
};
use copperlens_model::layer::{
    parse_file_function, parse_layer_role_override, CopperPosition, FileFunction, LayerRole,
    LayerSide,
};
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::Span;

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

fn pt(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

fn bbox(x0: i64, y0: i64, x1: i64, y1: i64) -> BBox {
    BBox {
        min: pt(x0, y0),
        max: pt(x1, y1),
    }
}

fn parse(text: &str) -> Result<FileFunction, copperlens_model::layer::FileFunctionError> {
    let fields: Vec<&str> = text.split(',').collect();
    parse_file_function(&fields)
}

fn dict(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    entries
        .iter()
        .map(|(name, fields)| {
            (
                (*name).to_owned(),
                fields.iter().map(|f| (*f).to_owned()).collect(),
            )
        })
        .collect()
}

#[test]
fn bbox_union_intersects_contains() {
    let a = bbox(0, 0, 10, 10);
    let b = bbox(10, 5, 20, 30);
    assert_eq!(a.union(b), bbox(0, 0, 20, 30));
    assert_eq!(b.union(a), bbox(0, 0, 20, 30));
    assert_eq!(BBox::from_point(pt(3, -4)), bbox(3, -4, 3, -4));
    assert_eq!(
        BBox::from_point(pt(3, -4)).union(BBox::from_point(pt(-1, 7))),
        bbox(-1, -4, 3, 7)
    );

    // 共享边与共享角都算相交；相隔 1 nm 不相交
    assert!(a.intersects(b) && b.intersects(a));
    assert!(a.intersects(bbox(10, 10, 12, 12)));
    assert!(a.intersects(bbox(-5, 10, 0, 15)));
    assert!(a.intersects(bbox(2, 2, 3, 3)));
    assert!(!a.intersects(bbox(11, 0, 12, 10)));
    assert!(!a.intersects(bbox(0, 11, 10, 12)));
    assert!(!a.intersects(bbox(-3, -3, -1, 10)));

    // 边界上的点算在内
    for p in [pt(0, 0), pt(10, 10), pt(5, 10), pt(0, 7)] {
        assert!(a.contains(p), "{p:?}");
    }
    for p in [pt(11, 5), pt(5, -1), pt(-1, -1), pt(10, 11)] {
        assert!(!a.contains(p), "{p:?}");
    }

    assert_eq!(a.width(), Some(Nm(10)));
    assert_eq!(b.height(), Some(Nm(25)));
    assert_eq!(BBox::from_point(pt(7, 7)).width(), Some(Nm(0)));

    // i64 极值：比较类方法照常工作，宽高溢出返回 None
    let huge = bbox(i64::MIN, i64::MIN, i64::MAX, i64::MAX);
    assert_eq!(huge.width(), None);
    assert_eq!(huge.height(), None);
    assert_eq!(bbox(i64::MIN, 0, 0, 0).width(), None);
    assert_eq!(bbox(0, i64::MIN, 0, 0).height(), None);
    assert_eq!(bbox(i64::MIN, 0, -1, 0).width(), Some(Nm(i64::MAX)));
    assert_eq!(bbox(0, -1, 0, i64::MAX - 1).height(), Some(Nm(i64::MAX)));
    assert_eq!(bbox(0, -1, 0, i64::MAX).height(), None);
    assert!(huge.contains(pt(i64::MIN, i64::MAX)));
    assert!(huge.intersects(a) && a.intersects(huge));
    assert_eq!(huge.union(a), huge);
    assert!(bbox(i64::MAX, i64::MAX, i64::MAX, i64::MAX).intersects(huge));
    assert!(!bbox(i64::MIN, i64::MIN, i64::MIN, i64::MIN).intersects(a));
}

#[test]
fn file_function_parse_table() {
    use CopperPosition::{Bot, Inr, Top};

    let cases = [
        (
            "Copper,L1,Top",
            FileFunction::Copper {
                index: 1,
                position: Top,
            },
            LayerRole::CopperTop,
            Some(1),
            None,
        ),
        (
            "Copper,L2,Inr,Plane",
            FileFunction::Copper {
                index: 2,
                position: Inr,
            },
            LayerRole::CopperInner,
            Some(2),
            None,
        ),
        (
            "Copper,L4,Bot",
            FileFunction::Copper {
                index: 4,
                position: Bot,
            },
            LayerRole::CopperBottom,
            Some(4),
            None,
        ),
        (
            "Copper,L3,Inr,Signal",
            FileFunction::Copper {
                index: 3,
                position: Inr,
            },
            LayerRole::CopperInner,
            Some(3),
            None,
        ),
        (
            "Soldermask,Bot",
            FileFunction::Soldermask {
                side: LayerSide::Bottom,
            },
            LayerRole::SoldermaskBottom,
            None,
            None,
        ),
        (
            "Soldermask,Top,2",
            FileFunction::Soldermask {
                side: LayerSide::Top,
            },
            LayerRole::SoldermaskTop,
            None,
            None,
        ),
        (
            "Legend,Top",
            FileFunction::Legend {
                side: LayerSide::Top,
            },
            LayerRole::LegendTop,
            None,
            None,
        ),
        (
            "Legend,Bot",
            FileFunction::Legend {
                side: LayerSide::Bottom,
            },
            LayerRole::LegendBottom,
            None,
            None,
        ),
        (
            "Paste,Top",
            FileFunction::Paste {
                side: LayerSide::Top,
            },
            LayerRole::PasteTop,
            None,
            None,
        ),
        (
            "Paste,Bot",
            FileFunction::Paste {
                side: LayerSide::Bottom,
            },
            LayerRole::PasteBottom,
            None,
            None,
        ),
        (
            "Profile,NP",
            FileFunction::Profile { plated: false },
            LayerRole::Profile,
            None,
            None,
        ),
        (
            "Profile,P",
            FileFunction::Profile { plated: true },
            LayerRole::Profile,
            None,
            None,
        ),
        (
            "Plated,1,2,PTH",
            FileFunction::Plated { from: 1, to: 2 },
            LayerRole::Drill,
            None,
            Some(Plating::Plated),
        ),
        (
            "Plated,1,4,Blind,Rout",
            FileFunction::Plated { from: 1, to: 4 },
            LayerRole::Drill,
            None,
            Some(Plating::Plated),
        ),
        (
            "Plated,1,2,PTH,Route",
            FileFunction::Plated { from: 1, to: 2 },
            LayerRole::Drill,
            None,
            Some(Plating::Plated),
        ),
        (
            "NonPlated,1,2,NPTH,Drill",
            FileFunction::NonPlated { from: 1, to: 2 },
            LayerRole::Drill,
            None,
            Some(Plating::NonPlated),
        ),
        (
            "AssemblyDrawing,Top",
            FileFunction::Other {
                name: "AssemblyDrawing".to_owned(),
            },
            LayerRole::Other,
            None,
            None,
        ),
    ];
    for (text, function, role, copper_index, plating) in cases {
        let parsed = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(parsed, function, "{text}");
        assert_eq!(parsed.role(), role, "{text}");
        assert_eq!(parsed.copper_index(), copper_index, "{text}");
        assert_eq!(parsed.plating(), plating, "{text}");
    }

    // 其余规范函数名都映射到 Other，名称保留
    for name in [
        "Glue",
        "Carbonmask",
        "Goldmask",
        "Heatsinkmask",
        "Peelablemask",
        "Silvermask",
        "Tinmask",
        "Depthrout",
        "Vcut",
        "Viafill",
        "Pads",
        "Other",
        "Component",
        "Drillmap",
        "FabricationDrawing",
        "ArrayDrawing",
        "AssemblyDrawing",
        "Keep-out",
    ] {
        let parsed = parse_file_function(&[name, "Top"]).unwrap();
        assert_eq!(
            parsed,
            FileFunction::Other {
                name: name.to_owned()
            }
        );
        assert_eq!(parsed.role(), LayerRole::Other);
    }
}

#[test]
fn file_function_invalid_rejected() {
    for text in [
        "Copper,L0,Top",
        "Copper,Top",
        "Plated,2,1,PTH",
        "Foo,Top",
        "",
        "copper,L1,Top",
        "Copper,L1",
        "Copper,1,Top",
        "Copper,L+1,Top",
        "Copper,L1,Middle",
        "Copper,L1,Top,Foo",
        "Copper,L1,Top,Plane,Extra",
        "Soldermask",
        "Soldermask,Left",
        "Soldermask,Top,0",
        "Legend,Top,x",
        "Profile",
        "Profile,X",
        "Profile,NP,1",
        "Plated,1,2",
        "Plated,0,2,PTH",
        "Plated,1,2,XTH",
        "NonPlated,1,2,NPTH,Laser",
        "NonPlated,a,2,NPTH",
    ] {
        let err = parse(text).expect_err(text);
        assert_eq!(err.value, text);
        assert!(err.to_string().contains("invalid file function"), "{err}");
    }
    assert!(parse_file_function(&[]).is_err());
}

#[test]
fn layer_role_override_colon_syntax() {
    assert_eq!(
        parse_layer_role_override("Copper:L1:Top"),
        Ok(FileFunction::Copper {
            index: 1,
            position: CopperPosition::Top
        })
    );
    assert_eq!(
        parse_layer_role_override("Plated:1:2:PTH"),
        Ok(FileFunction::Plated { from: 1, to: 2 })
    );
    assert_eq!(
        parse_layer_role_override("Profile:NP"),
        Ok(FileFunction::Profile { plated: false })
    );
    let err = parse_layer_role_override("copper_top").unwrap_err();
    assert_eq!(err.value, "copper_top");
    // 覆盖值只用 ":" 分隔；错误中保留原文
    let err = parse_layer_role_override("Copper,L1,Top").unwrap_err();
    assert_eq!(err.value, "Copper,L1,Top");
    assert!(parse_layer_role_override("Copper:L0:Top").is_err());
    assert!(parse_layer_role_override("").is_err());
}

#[test]
fn component_file_function_keeps_index_and_side() {
    for (text, function) in [
        (
            "Component,L1,Top",
            FileFunction::Component {
                index: 1,
                side: LayerSide::Top,
            },
        ),
        (
            "Component,L2,Bot",
            FileFunction::Component {
                index: 2,
                side: LayerSide::Bottom,
            },
        ),
    ] {
        let parsed = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(parsed, function, "{text}");
        assert_eq!(parsed.role(), LayerRole::Other, "{text}");
        assert_eq!(parsed.copper_index(), None, "{text}");
        assert_eq!(parsed.plating(), None, "{text}");
    }
    // 不满足 Component,L<n>,Top|Bot 文法的值保持原行为：Other { name: "Component" }
    for text in [
        "Component,Top",
        "Component,L0,Top",
        "Component",
        "Component,L1,Inr",
        "Component,L1,Top,Extra",
    ] {
        assert_eq!(
            parse(text),
            Ok(FileFunction::Other {
                name: "Component".to_owned()
            }),
            "{text}"
        );
    }
    assert_eq!(
        parse_layer_role_override("Component:L2:Bot"),
        Ok(FileFunction::Component {
            index: 2,
            side: LayerSide::Bottom
        })
    );
}

#[test]
fn attr_table_intern_dedup() {
    let mut table = AttrTable::new();
    assert_eq!(AttrSetId::EMPTY, AttrSetId(0));
    assert_eq!(table.intern(&BTreeMap::new()), AttrSetId(0));
    assert!(table.get(AttrSetId::EMPTY).is_empty());

    let smd = dict(&[(".AperFunction", &["SMDPad", "CuDef"])]);
    let via = dict(&[(".AperFunction", &["ViaPad"])]);
    let via_net = dict(&[(".N", &["GND"]), (".AperFunction", &["ViaPad"])]);
    assert_eq!(table.intern(&smd), AttrSetId(1));
    assert_eq!(table.intern(&smd), AttrSetId(1));
    assert_eq!(table.intern(&via), AttrSetId(2));
    assert_eq!(table.intern(&smd.clone()), AttrSetId(1));
    assert_eq!(table.intern(&via_net), AttrSetId(3));
    assert_eq!(table.intern(&via), AttrSetId(2));
    assert_eq!(table.intern(&BTreeMap::new()), AttrSetId::EMPTY);

    assert_eq!(
        table.get(AttrSetId(1)),
        [Attribute {
            name: ".AperFunction".to_owned(),
            fields: vec!["SMDPad".to_owned(), "CuDef".to_owned()],
            undecodable: false,
        }]
    );
    // 属性按名称排序
    let names: Vec<&str> = table
        .get(AttrSetId(3))
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(names, [".AperFunction", ".N"]);
    assert!(table.get(AttrSetId(4)).is_empty());
    assert_eq!(AttrTable::default(), AttrTable::new());
}

#[test]
fn layer_role_and_plating_serde_strings() {
    let roles = [
        (LayerRole::CopperTop, "copper_top"),
        (LayerRole::CopperInner, "copper_inner"),
        (LayerRole::CopperBottom, "copper_bottom"),
        (LayerRole::SoldermaskTop, "soldermask_top"),
        (LayerRole::SoldermaskBottom, "soldermask_bottom"),
        (LayerRole::LegendTop, "legend_top"),
        (LayerRole::LegendBottom, "legend_bottom"),
        (LayerRole::PasteTop, "paste_top"),
        (LayerRole::PasteBottom, "paste_bottom"),
        (LayerRole::Profile, "profile"),
        (LayerRole::Drill, "drill"),
        (LayerRole::Other, "other"),
        (LayerRole::Unknown, "unknown"),
    ];
    assert_eq!(roles.map(|(role, _)| role), LayerRole::ALL);
    for (role, text) in roles {
        assert_eq!(json(&role), format!("\"{text}\""));
        assert_eq!(role.as_str(), text);
    }

    let platings = [
        (Plating::Plated, "plated"),
        (Plating::NonPlated, "non_plated"),
        (Plating::Unknown, "unknown"),
    ];
    for (plating, text) in platings {
        assert_eq!(json(&plating), format!("\"{text}\""));
        assert_eq!(plating.as_str(), text);
    }

    // 铜层与板面
    let copper: Vec<LayerRole> = LayerRole::ALL
        .into_iter()
        .filter(|r| r.is_copper())
        .collect();
    assert_eq!(
        copper,
        [
            LayerRole::CopperTop,
            LayerRole::CopperInner,
            LayerRole::CopperBottom
        ]
    );
    assert_eq!(LayerRole::PasteTop.side(), Some(LayerSide::Top));
    assert_eq!(LayerRole::CopperBottom.side(), Some(LayerSide::Bottom));
    assert_eq!(LayerRole::CopperInner.side(), None);
    assert_eq!(LayerRole::Drill.side(), None);
}

#[test]
fn srcpos_to_span() {
    let pos = SrcPos {
        byte_start: 120,
        byte_end: 135,
        line: 7,
        col: 3,
    };
    assert_eq!(
        pos.to_span("pkg.zip!/board-F_Cu.gbr"),
        Span {
            path: "pkg.zip!/board-F_Cu.gbr".to_owned(),
            byte_start: 120,
            byte_end: 135,
            line: 7,
            col: 3,
        }
    );
    // SrcPos 是 Copy：转换后原值仍可用
    let copied = pos;
    assert_eq!(copied.to_span("x.gbr").path, "x.gbr");
    assert_eq!(pos, copied);
}

/// graphics 中需要输出的类型的 JSON 形状与恒等变换常量。
#[test]
fn graphics_serde_strings_and_identity() {
    assert_eq!(
        json(&bbox(0, -1, 2, 3)),
        r#"{"min":{"x":0,"y":-1},"max":{"x":2,"y":3}}"#
    );
    assert_eq!(json(&Polarity::Dark), r#""dark""#);
    assert_eq!(json(&Polarity::Clear), r#""clear""#);
    assert_eq!(json(&RegionValidity::Valid), r#""valid""#);
    assert_eq!(json(&RegionValidity::Unclosed), r#""unclosed""#);
    assert_eq!(json(&RegionValidity::Degenerate), r#""degenerate""#);
    assert_eq!(json(&ImagePolarity::Positive), r#""positive""#);
    assert_eq!(json(&ImagePolarity::Negative), r#""negative""#);
    assert_eq!(json(&FilePolarity::Positive), r#""positive""#);
    assert_eq!(json(&FilePolarity::Negative), r#""negative""#);

    let identity = ApertureTransform::IDENTITY;
    assert_eq!(identity.mirror, Mirror::None);
    assert_eq!(
        identity.rotation_deg,
        Decimal {
            mantissa: 0,
            scale: 0
        }
    );
    assert_eq!(
        identity.scale,
        Decimal {
            mantissa: 1,
            scale: 0
        }
    );
}
