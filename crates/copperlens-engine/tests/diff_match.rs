//! diff 对象匹配集成测试：X2 键 / 几何键两轮匹配、多重集消去与歧义组、X2 不对称降级、容差吸收
//! 格式量化、单版属性矛盾、属性按名比较（.N 集合、"" / "N/C" / 缺失、解码失败 uncertain）、SR 副本与
//! 块 flash 的属性、%LS1.0 与恒等等价、几何轮属性相同优先配对与确定性。所有者：TASK-009

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use copperlens_engine::diff::matcher::{
    aperture_lsb, gerber_lsb, match_objects, match_tolerance_nm, Lsb, MatchInput, MatchOutcome,
    Matched, Tier,
};
use copperlens_engine::diff::objects::{
    attribute_changes, gerber_objects, key_bytes, AttrChange, MatchObject, X2Key,
};
use copperlens_engine::diff::side::{load_side, Side};
use copperlens_engine::load::expand_one_labeled;
use copperlens_engine::x2::AttrMap;
use copperlens_model::board::LayerContent;
use copperlens_model::graphics::ApertureTransform;
use copperlens_model::nm::Point;

/// 公共文件头：LAX46Y46、mm、顶层铜。
const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n";

/// 一侧的一个 Gerber 层：匹配对象、LSB、光圈尺寸 LSB 与带侧前缀的 path。
struct Layer {
    objects: Vec<MatchObject>,
    lsb: Lsb,
    ap_lsb: Option<Lsb>,
    path: String,
}

/// 把完整文件文本写入临时目录并按 diff 一侧加载、展开、投影为匹配对象。
fn layer_text(side: Side, text: &str) -> Layer {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("top.gbr");
    fs::write(&path, text).expect("write gerber");
    let mut loaded = load_side(side, &[path], &[]).expect("load_side succeeds");
    let layer = &loaded.board.layers[0];
    let LayerContent::Gerber(doc) = &layer.content else {
        panic!("not a gerber layer: {:?}", layer.content);
    };
    let label = side.label(&layer.path);
    let expanded = expand_one_labeled(layer, &label, &mut loaded.meter).expect("gerber layer");
    let items = expanded.items.known().expect("items are known");
    Layer {
        objects: gerber_objects(side, layer, doc, items),
        lsb: gerber_lsb(doc).expect("lsb is known"),
        ap_lsb: aperture_lsb(doc),
        path: label,
    }
}

/// HEAD + body。
fn layer(side: Side, body: &str) -> Layer {
    layer_text(side, &format!("{HEAD}{body}"))
}

fn run(old: &Layer, new: &Layer) -> MatchOutcome {
    let tol_nm = match_tolerance_nm(old.lsb, new.lsb).expect("tolerance");
    let size_tol_nm = old
        .ap_lsb
        .zip(new.ap_lsb)
        .and_then(|(a, b)| match_tolerance_nm(a, b));
    match_objects(&MatchInput {
        old: &old.objects,
        new: &new.objects,
        tol_nm,
        size_tol_nm,
        align: Point::default(),
        old_path: &old.path,
        new_path: &new.path,
    })
    .expect("matching succeeds")
}

fn codes(outcome: &MatchOutcome) -> Vec<&'static str> {
    outcome
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

fn map(entries: &[(&str, &[&str])]) -> AttrMap {
    entries
        .iter()
        .map(|(name, fields)| {
            let fields = fields.iter().map(|f| (*f).to_owned()).collect();
            ((*name).to_owned(), fields)
        })
        .collect()
}

fn strings(values: &[&str]) -> Option<Vec<String>> {
    Some(values.iter().map(|v| (*v).to_owned()).collect())
}

fn pad(refdes: &str, pin: &str) -> X2Key {
    X2Key::Pad {
        refdes: refdes.to_owned(),
        pin: pin.to_owned(),
    }
}

/// 匹配对的属性变化（key 取 old 对象的 X2 键）。
fn changes(old: &Layer, new: &Layer, m: &Matched) -> Vec<AttrChange> {
    let (o, n) = (&old.objects[m.old], &new.objects[m.new]);
    let key = match m.tier {
        Tier::X2 => o.x2.as_ref(),
        Tier::Geometry => None,
    };
    attribute_changes(&o.attrs, &o.undecodable, &n.attrs, &n.undecodable, key)
}

const FLASH_R1: &str = "%ADD10C,0.5*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\nM02*\n";

#[test]
fn x2_pad_moved_is_matched() {
    let old = layer(Side::Old, FLASH_R1);
    let new = layer(
        Side::New,
        "%ADD10C,0.5*%\n%TO.P,R1,1*%\nD10*\nX1000000Y0D03*\nM02*\n",
    );
    let outcome = run(&old, &new);
    assert_eq!(outcome.tier, Tier::X2);
    assert_eq!(
        outcome.matched,
        [Matched {
            old: 0,
            new: 0,
            tier: Tier::X2
        }]
    );
    assert!(outcome.removed.is_empty() && outcome.added.is_empty());
    assert!(outcome.ambiguous.is_empty() && outcome.diagnostics.is_empty());
}

#[test]
fn net_change_is_matched_with_attr_change() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%TO.P,R1,1*%\n%TO.N,GND*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.5*%\n%TO.P,R1,1*%\n%TO.N,VCC*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let outcome = run(&old, &new);
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    assert_eq!(outcome.matched[0].tier, Tier::X2);
    assert_eq!(old.objects[0].x2, Some(pad("R1", "1")));
    assert_eq!(
        changes(&old, &new, &outcome.matched[0]),
        [AttrChange {
            name: ".N".to_owned(),
            old: strings(&["GND"]),
            new: strings(&["VCC"]),
            uncertain: false,
        }]
    );
}

#[test]
fn refdes_rename_is_removed_and_added() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%TO.P,R2,1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.5*%\n%TO.P,R5,1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let outcome = run(&old, &new);
    assert!(outcome.matched.is_empty(), "{outcome:#?}");
    assert_eq!(outcome.removed, [(0, Tier::X2)]);
    assert_eq!(outcome.added, [(0, Tier::X2)]);
    assert!(outcome.ambiguous.is_empty());
    assert!(!codes(&outcome).contains(&"diff_match_ambiguous"));
}

#[test]
fn multi_flash_pad_cancels_identical() {
    let body = "%ADD10C,0.5*%\n%TO.P,U1,1*%\nD10*\nX0Y0D03*\nX1000000Y0D03*\nM02*\n";
    let (old, new) = (layer(Side::Old, body), layer(Side::New, body));
    let outcome = run(&old, &new);
    let pairs: Vec<(usize, usize)> = outcome.matched.iter().map(|m| (m.old, m.new)).collect();
    assert_eq!(pairs, [(0, 0), (1, 1)], "{outcome:#?}");
    assert!(outcome.matched.iter().all(|m| m.tier == Tier::X2));
    assert!(outcome.ambiguous.is_empty() && outcome.diagnostics.is_empty());
}

#[test]
fn multiset_leftover_is_ambiguous() {
    // X2：old 3 个、new 2 个同 .P 的 flash，几何各不相同 → 整组歧义
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%TO.P,U1,1*%\nD10*\nX0Y0D03*\nX1000000Y0D03*\nX2000000Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.5*%\n%TO.P,U1,1*%\nD10*\nX3000000Y0D03*\nX4000000Y0D03*\nM02*\n",
    );
    let outcome = run(&old, &new);
    assert!(outcome.matched.is_empty() && outcome.removed.is_empty() && outcome.added.is_empty());
    assert_eq!(outcome.ambiguous.len(), 1, "{outcome:#?}");
    let group = &outcome.ambiguous[0];
    assert_eq!(group.tier, Tier::X2);
    assert_eq!((group.old.len(), group.new.len()), (3, 2));
    assert_eq!(group.key, key_bytes(Tier::X2, &old.objects[0]));
    let diags: Vec<_> = outcome
        .diagnostics
        .iter()
        .filter(|d| d.code.as_str() == "diff_match_ambiguous")
        .collect();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].chosen, None);
    assert!(diags[0].resolve_with.is_empty());
    assert_eq!(diags[0].candidates.len(), 6);
    let first = &diags[0].candidates[0].interpretation;
    assert_eq!(
        first["old"],
        format!("{}#{}.0", old.path, old.objects[0].r.object)
    );
    assert_eq!(
        first["new"],
        format!("{}#{}.0", new.path, new.objects[0].r.object)
    );

    // 几何：三个同尺寸圆 flash（old 在 x = 0、1 nm，new 在 x = 2 nm）两两在 tol = 2 nm 内连成一个
    // 分量 → 歧义组的键与诊断 span 取 ObjRef 序最小的 old 对象
    let old = layer(Side::Old, "%ADD10C,0.5*%\nD10*\nX1Y0D03*\nX0Y0D03*\nM02*\n");
    let new = layer(Side::New, "%ADD10C,0.5*%\nD10*\nX2Y0D03*\nM02*\n");
    assert_eq!(match_tolerance_nm(old.lsb, new.lsb), Some(2));
    let outcome = run(&old, &new);
    assert_eq!(outcome.tier, Tier::Geometry);
    assert_eq!(outcome.ambiguous.len(), 1, "{outcome:#?}");
    let group = &outcome.ambiguous[0];
    assert_eq!((group.old.len(), group.new.len()), (2, 1));
    let first = old
        .objects
        .iter()
        .min_by(|a, b| a.r.order_key().cmp(&b.r.order_key()))
        .expect("old objects");
    assert_eq!(group.key, key_bytes(Tier::Geometry, first));
    let diag = outcome
        .diagnostics
        .iter()
        .find(|d| d.code.as_str() == "diff_match_ambiguous")
        .expect("diff_match_ambiguous");
    assert_eq!(diag.spans, std::slice::from_ref(&first.r.span));
    assert_eq!(diag.chosen, None);
}

#[test]
fn one_sided_x2_degrades_to_geometry() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%TO.N,GND*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(Side::New, "%ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n");
    let outcome = run(&old, &new);
    assert_eq!(outcome.tier, Tier::Geometry);
    assert_eq!(
        outcome.matched,
        [Matched {
            old: 0,
            new: 0,
            tier: Tier::Geometry
        }]
    );
    let diag = outcome
        .diagnostics
        .iter()
        .find(|d| d.code.as_str() == "diff_x2_asymmetric")
        .expect("diff_x2_asymmetric");
    // span = 无对象级 X2 一侧的文件开头
    assert_eq!(diag.spans[0].path, new.path);
    assert_eq!(diag.spans[0].byte_start, 0);
    assert!(diag.message.contains("old"), "{}", diag.message);
}

#[test]
fn keyless_track_uses_geometry_round() {
    let body = "%ADD10C,0.5*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\n%TD*%\n%TO.N,SIG*%\n\
X0Y1000000D02*\nX5000000Y1000000D01*\nM02*\n";
    let (old, new) = (layer(Side::Old, body), layer(Side::New, body));
    assert_eq!(old.objects.len(), 2);
    assert_eq!(old.objects[1].x2, None);
    let outcome = run(&old, &new);
    assert_eq!(outcome.tier, Tier::X2);
    assert_eq!(
        outcome.matched,
        [
            Matched {
                old: 0,
                new: 0,
                tier: Tier::X2
            },
            Matched {
                old: 1,
                new: 1,
                tier: Tier::Geometry
            }
        ]
    );
}

#[test]
fn tolerance_absorbs_format_quantization() {
    assert_eq!(
        match_tolerance_nm(
            Lsb::Known {
                unit_nm: 25_400_000,
                dec_digits: 4
            },
            Lsb::Known {
                unit_nm: 25_400_000,
                dec_digits: 4
            }
        ),
        Some(2541)
    );
    let mm6 = Lsb::Known {
        unit_nm: 1_000_000,
        dec_digits: 6,
    };
    let inch6 = Lsb::Known {
        unit_nm: 25_400_000,
        dec_digits: 6,
    };
    assert_eq!(match_tolerance_nm(mm6, mm6), Some(2));
    assert_eq!(match_tolerance_nm(mm6, inch6), Some(15));
    assert_eq!(match_tolerance_nm(Lsb::Exact, mm6), Some(2));

    // 同一点 (25.4 mm, 0)：旧版 inch 2.4，新版 mm 4.6 量化到 25.400001 mm
    let inch = "%FSLAX24Y24*%\n%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n\
%ADD10C,0.0100*%\nD10*\nX10000Y0D03*\nM02*\n";
    let old = layer_text(Side::Old, inch);
    assert_eq!(
        old.lsb,
        Lsb::Known {
            unit_nm: 25_400_000,
            dec_digits: 4
        }
    );
    let new = layer(Side::New, "%ADD10C,0.254*%\nD10*\nX25400001Y0D03*\nM02*\n");
    assert_eq!(match_tolerance_nm(old.lsb, new.lsb), Some(1272));
    let outcome = run(&old, &new);
    assert_eq!(
        outcome.matched,
        [Matched {
            old: 0,
            new: 0,
            tier: Tier::Geometry
        }],
        "{outcome:#?}"
    );
    // 位移 5 µm > tol → removed + added
    let moved = layer(Side::New, "%ADD10C,0.254*%\nD10*\nX25405000Y0D03*\nM02*\n");
    let outcome = run(&old, &moved);
    assert!(outcome.matched.is_empty(), "{outcome:#?}");
    assert_eq!(outcome.removed, [(0, Tier::Geometry)]);
    assert_eq!(outcome.added, [(0, Tier::Geometry)]);
}

#[test]
fn attr_inconsistent_same_pad_different_nets() {
    let body = "%ADD10C,0.5*%\n%TO.P,U1,1*%\n%TO.N,A*%\nD10*\nX0Y0D03*\n%TO.N,B*%\n\
X1000000Y0D03*\nM02*\n";
    let (old, new) = (layer(Side::Old, body), layer(Side::New, body));
    let outcome = run(&old, &new);
    let inconsistent: Vec<_> = outcome
        .diagnostics
        .iter()
        .filter(|d| d.code.as_str() == "diff_attr_inconsistent")
        .collect();
    assert_eq!(inconsistent.len(), 2, "{outcome:#?}");
    let paths: BTreeSet<&str> = inconsistent
        .iter()
        .map(|d| d.spans[0].path.as_str())
        .collect();
    assert_eq!(
        paths,
        BTreeSet::from([old.path.as_str(), new.path.as_str()])
    );
    assert_eq!(inconsistent[0].spans[0], old.objects[0].r.span);
    // 组仍按 X2 轮处理：两侧完全相同的对被消去
    assert_eq!(outcome.matched.len(), 2);
}

#[test]
fn nc_empty_and_missing_net_are_distinct() {
    let none = BTreeSet::new();
    let nc = map(&[(".N", &["N/C"])]);
    let empty = map(&[(".N", &[""])]);
    let missing = AttrMap::new();
    let change = |old: &AttrMap, new: &AttrMap| attribute_changes(old, &none, new, &none, None);
    assert_eq!(
        change(&nc, &empty),
        [AttrChange {
            name: ".N".to_owned(),
            old: strings(&["N/C"]),
            new: strings(&[""]),
            uncertain: false,
        }]
    );
    assert_eq!(
        change(&empty, &missing),
        [AttrChange {
            name: ".N".to_owned(),
            old: strings(&[""]),
            new: None,
            uncertain: false,
        }]
    );
    assert_eq!(
        change(&missing, &nc),
        [AttrChange {
            name: ".N".to_owned(),
            old: None,
            new: strings(&["N/C"]),
            uncertain: false,
        }]
    );
    // .N 按集合比较；其余字段按有序列表
    assert!(change(
        &map(&[(".N", &["A", "B", "A"])]),
        &map(&[(".N", &["B", "A"])])
    )
    .is_empty());
    assert_eq!(
        change(&map(&[(".X", &["A", "B"])]), &map(&[(".X", &["B", "A"])])).len(),
        1
    );
    // Pad 键时 .P 只比字段 2 起；Component 键时跳过 .C
    let p_old = map(&[(".P", &["U1", "1", "GND"])]);
    let p_new = map(&[(".P", &["U1", "1", "VCC"])]);
    let key = pad("U1", "1");
    assert_eq!(
        attribute_changes(&p_old, &none, &p_new, &none, Some(&key)).len(),
        1
    );
    assert!(attribute_changes(&p_old, &none, &p_old, &none, Some(&key)).is_empty());
    let component = X2Key::Component {
        refdes: "U1".to_owned(),
    };
    let c_old = map(&[(".C", &["U1"])]);
    let c_new = map(&[(".C", &["U1", "x"])]);
    assert!(attribute_changes(&c_old, &none, &c_new, &none, Some(&component)).is_empty());
}

#[test]
fn step_repeat_copies_match_individually() {
    let body = "%ADD10C,0.5*%\n%SRX2Y1I5J5*%\n%TO.P,U1,1*%\nD10*\nX0Y0D03*\n%SR*%\nM02*\n";
    let (old, new) = (layer(Side::Old, body), layer(Side::New, body));
    assert_eq!(old.objects.len(), 2);
    // F-02 回归：SR 内图元的属性不为空集
    for obj in old.objects.iter().chain(&new.objects) {
        assert!(!obj.attrs.is_empty(), "{obj:#?}");
        assert_eq!(obj.x2, Some(pad("U1", "1")));
    }
    let outcome = run(&old, &new);
    assert_eq!(outcome.matched.len(), 2, "{outcome:#?}");
    let mut instances = Vec::new();
    for m in &outcome.matched {
        assert_eq!(m.tier, Tier::X2);
        let (o, n) = (&old.objects[m.old].r, &new.objects[m.new].r);
        assert_eq!(o.instance, n.instance);
        instances.push(o.instance);
    }
    instances.sort_unstable();
    assert_eq!(instances, [0, 1]);
}

#[test]
fn block_flash_uses_outer_attrs() {
    let body = "%TA.AperFunction,ComponentPad*%\n%ABD100*%\n%ADD11C,0.3*%\n%TO.N,INNER*%\n\
D11*\nX0Y0D03*\n%AB*%\n%TD*%\n%TO.N,OUTER*%\n%TO.P,U1,1*%\nD100*\nX1000000Y1000000D03*\nM02*\n";
    let (old, new) = (layer(Side::Old, body), layer(Side::New, body));
    assert_eq!(old.objects.len(), 1);
    let obj = &old.objects[0];
    assert_eq!(obj.x2, Some(pad("U1", "1")));
    assert_eq!(obj.attrs[".N"], ["OUTER"]);
    assert_eq!(obj.inner_attrs, Some(map(&[(".N", &["INNER"])])));
    assert!(obj.has_object_x2);
    let outcome = run(&old, &new);
    assert_eq!(
        outcome.matched,
        [Matched {
            old: 0,
            new: 0,
            tier: Tier::X2
        }]
    );
}

#[test]
fn matching_is_deterministic() {
    let old_body = "%ADD10C,0.5*%\n%ADD11R,1X0.5*%\n%TO.P,U1,1*%\n%TO.N,A*%\nD10*\nX0Y0D03*\n\
X1000000Y0D03*\nX2000000Y0D03*\n%TD*%\n%TO.P,U2,1*%\nD11*\nX0Y3000000D03*\n%TD*%\n\
%TO.N,SIG*%\nD10*\nX0Y1000000D02*\nX5000000Y1000000D01*\nG36*\nX0Y5000000D02*\n\
G01*\nX1000000Y5000000D01*\nX1000000Y6000000D01*\nX0Y5000000D01*\nG37*\n%TD*%\n\
%SRX2Y2I5J5*%\n%TO.P,U3,2*%\nD10*\nX9000000Y0D03*\n%SR*%\nM02*\n";
    let new_body = "%ADD10C,0.5*%\n%ADD11R,1X0.5*%\n%TO.P,U1,1*%\n%TO.N,B*%\nD10*\n\
X0Y0D03*\nX1500000Y0D03*\n%TD*%\n%TO.P,U5,1*%\nD11*\nX0Y3000000D03*\n%TD*%\n\
%TO.N,SIG*%\nD10*\nX0Y1000000D02*\nX5000000Y1000000D01*\nX0Y1000000D02*\n\
X5000000Y1000000D01*\n%TD*%\n%SRX2Y2I5J5*%\n%TO.P,U3,2*%\nD10*\nX9000000Y0D03*\n%SR*%\nM02*\n";
    let once = || {
        let (old, new) = (layer(Side::Old, old_body), layer(Side::New, new_body));
        let outcome = run(&old, &new);
        format!("{:?}\n{:?}\n{outcome:?}", old.objects, new.objects)
    };
    let first = once();
    assert!(first.contains("AmbiguousGroup"), "{first}");
    assert_eq!(first, once());
}

#[test]
fn undecodable_attr_change_is_uncertain() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%TO.P,R1,1*%\n%TO.N,GND*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let bad = "%ADD10C,0.5*%\n%TO.P,R1,1*%\n%TO.N,G\\qND*%\nD10*\nX0Y0D03*\nM02*\n";
    let new = layer(Side::New, bad);
    let outcome = run(&old, &new);
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    assert_eq!(
        changes(&old, &new, &outcome.matched[0]),
        [AttrChange {
            name: ".N".to_owned(),
            old: strings(&["GND"]),
            new: strings(&["G\\qND"]),
            uncertain: true,
        }]
    );
    // 两侧原文相同（非法转义逐字节保留）→ 不输出
    let old = layer(Side::Old, bad);
    let outcome = run(&old, &new);
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    assert!(changes(&old, &new, &outcome.matched[0]).is_empty());
}

#[test]
fn ls_one_geometry_tier_is_matched() {
    let old = layer(
        Side::Old,
        "%AMBOX*21,1,2,1,0,0,0*%\n%ADD20BOX*%\nD20*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%AMBOX*21,1,2,1,0,0,0*%\n%ADD20BOX*%\n%LS1.0*%\nD20*\nX0Y0D03*\nM02*\n",
    );
    assert_eq!(old.objects[0].geo, new.objects[0].geo);
    assert_eq!(
        old.objects[0].geo.transform,
        Some(ApertureTransform::IDENTITY)
    );
    let outcome = run(&old, &new);
    assert_eq!(outcome.tier, Tier::Geometry);
    assert_eq!(
        outcome.matched,
        [Matched {
            old: 0,
            new: 0,
            tier: Tier::Geometry
        }]
    );
    let rotated = layer(
        Side::New,
        "%AMBOX*21,1,2,1,0,0,0*%\n%ADD20BOX*%\n%LR90*%\nD20*\nX0Y0D03*\nM02*\n",
    );
    let outcome = run(&old, &rotated);
    assert!(outcome.matched.is_empty(), "{outcome:#?}");
    assert_eq!(outcome.removed, [(0, Tier::Geometry)]);
    assert_eq!(outcome.added, [(0, Tier::Geometry)]);
}

#[test]
fn geometry_round_pairs_equal_attrs_first() {
    let track = |net: &str| format!("%TO.N,{net}*%\nX0Y0D02*\nX5000000Y0D01*\n%TD*%\n");
    let file = |nets: &[&str]| {
        let tracks: String = nets.iter().map(|n| track(n)).collect();
        format!("%ADD10C,0.2*%\nD10*\n{tracks}M02*\n")
    };
    let old = layer(Side::Old, &file(&["A", "B"]));
    let new = layer(Side::New, &file(&["B", "A"]));
    let outcome = run(&old, &new);
    assert_eq!(outcome.matched.len(), 2, "{outcome:#?}");
    for m in &outcome.matched {
        assert_eq!(m.tier, Tier::Geometry);
        assert!(changes(&old, &new, m).is_empty(), "{m:?}");
    }

    // .N 只有顺序不同也算属性相同：p ↔ p′，q ↔ q′
    let old = layer(Side::Old, &file(&["A,B", "D"]));
    let new = layer(Side::New, &file(&["E", "B,A"]));
    let outcome = run(&old, &new);
    let pairs: BTreeMap<usize, usize> = outcome.matched.iter().map(|m| (m.old, m.new)).collect();
    assert_eq!(pairs, BTreeMap::from([(0, 1), (1, 0)]), "{outcome:#?}");
    let q = outcome
        .matched
        .iter()
        .find(|m| m.old == 1)
        .expect("q is matched");
    assert_eq!(
        changes(&old, &new, q),
        [AttrChange {
            name: ".N".to_owned(),
            old: strings(&["D"]),
            new: strings(&["E"]),
            uncertain: false,
        }]
    );
    let p = outcome
        .matched
        .iter()
        .find(|m| m.old == 0)
        .expect("p is matched");
    assert!(changes(&old, &new, p).is_empty());
}

/// mm 4.6 对 inch 2.4 的同一圆弧（来源 review repro mat/arc）：起止点差 1200 / 140 / 1200 nm（≤ tol
/// 1272），推导圆心差 2400 nm（≤ 2·tol）。
const ARC_OLD: &str = "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.254*%\n\
D10*G75*\nX1200Y0D02*\nG02*X1018400Y1017200I1017200J0D01*\nM02*\n";
const ARC_NEW: &str = "%FSLAX24Y24*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.0100*%\n\
D10*G75*\nX0Y0D02*\nG02*X401Y400I400J0D01*\nM02*\n";

/// 两侧一一匹配为 n 个几何层级对（无 removed / added / 歧义）。
fn assert_all_matched(outcome: &MatchOutcome, n: usize) {
    let expected: Vec<Matched> = (0..n)
        .map(|i| Matched {
            old: i,
            new: i,
            tier: Tier::Geometry,
        })
        .collect();
    assert_eq!(outcome.matched, expected, "{outcome:#?}");
    assert!(
        outcome.removed.is_empty() && outcome.added.is_empty() && outcome.ambiguous.is_empty(),
        "{outcome:#?}"
    );
}

#[test]
fn arc_center_is_derived_and_matches_across_units() {
    let (old, new) = (
        layer_text(Side::Old, ARC_OLD),
        layer_text(Side::New, ARC_NEW),
    );
    assert_eq!(match_tolerance_nm(old.lsb, new.lsb), Some(1272));
    assert_all_matched(&run(&old, &new), 1);
}

#[test]
fn region_arc_center_matches_across_units() {
    let old = layer_text(
        Side::Old,
        "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
G75*G36*X1200Y0D02*G02*X1018400Y1017200I1017200J0D01*G01*X1200Y0D01*G37*M02*\n",
    );
    let new = layer_text(
        Side::New,
        "%FSLAX24Y24*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n\
G75*G36*X0Y0D02*G02*X401Y400I400J0D01*G01*X0Y0D01*G37*M02*\n",
    );
    assert_eq!(match_tolerance_nm(old.lsb, new.lsb), Some(1272));
    assert_all_matched(&run(&old, &new), 1);
}

/// 近竖直走线（来源 review repro mat/stroke）：量化使两侧端点的 (x, y) 序翻转。
const STROKE_OLD: &str =
    "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.254*%\n\
D10*G01*\nX1200Y0D02*\nX0Y5080000D01*\n%ADD11R,0.254X0.508*%\nD11*\nX3000000Y3000000D03*\nM02*\n";
const STROKE_NEW: &str =
    "%FSLAX24Y24*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.0100*%\n\
D10*G01*\nX0Y0D02*\nX0Y2000D01*\n%ADD11R,0.0100X0.0200*%\nD11*\nX1181Y1181D03*\nM02*\n";

#[test]
fn near_vertical_stroke_endpoint_flip_matches() {
    let (old, new) = (
        layer_text(Side::Old, STROKE_OLD),
        layer_text(Side::New, STROKE_NEW),
    );
    assert_eq!(match_tolerance_nm(old.lsb, new.lsb), Some(1272));
    assert_all_matched(&run(&old, &new), 2);
}

/// 来源：run-3af3ca6db70a/work/repro/mat/size（逐字转写）。mm FS 4.6 对 inch FS 4.6：坐标与光圈尺寸
/// 容差都为 15 nm；C0.009843 = 250012 nm 对 250000、C0.039370 = 999998 nm 对 1000000。
#[test]
fn cross_unit_size_within_tolerance_matches() {
    let old = layer_text(
        Side::Old,
        "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
         %ADD10C,0.250000*%%ADD11C,1.000000*%\nD10*G01*\nX0Y0D02*X25400000Y0D01*\nD11*\n\
         X25400000Y2540000D03*\nM02*\n",
    );
    let new = layer_text(
        Side::New,
        "%FSLAX46Y46*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n\
         %ADD10C,0.009843*%%ADD11C,0.039370*%\nD10*G01*\nX0Y0D02*X1000000Y0D01*\nD11*\n\
         X1000000Y100000D03*\nM02*\n",
    );
    assert_eq!(match_tolerance_nm(old.lsb, new.lsb), Some(15));
    let size_tol = old
        .ap_lsb
        .zip(new.ap_lsb)
        .and_then(|(a, b)| match_tolerance_nm(a, b));
    assert_eq!(size_tol, Some(15));
    let outcome = run(&old, &new);
    assert_eq!(outcome.matched.len(), 2, "{outcome:#?}");
    assert!(
        outcome.removed.is_empty() && outcome.added.is_empty(),
        "{outcome:#?}"
    );
}
