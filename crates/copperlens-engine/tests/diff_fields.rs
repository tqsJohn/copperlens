//! diff 字段比较集成测试：分字段 modified（geometry / aperture / transform / polarity / attributes /
//! inner_attributes）、D 码换号只计 aperture_code_only、%LS1.0 不算变换修改、走线 / 圆弧 / region
//! 几何命中后只比较属性面（UD-05a）、原点偏移只检测不应用、.SameCoordinates 不一致提示。
//! 所有者：TASK-010

use std::collections::BTreeMap;
use std::fs;

use copperlens_engine::diff::fields::{
    classify, detect_origin_offset, offset_diagnostic, same_coordinates_check, Classified,
    FieldChanges, GeometryChange, OffsetSuspicion,
};
use copperlens_engine::diff::matcher::{
    aperture_lsb, gerber_lsb, match_objects, match_tolerance_nm, Lsb, MatchInput, MatchOutcome,
    Tier, Tolerance,
};
use copperlens_engine::diff::objects::{gerber_objects, AttrChange, MatchObject};
use copperlens_engine::diff::side::{load_side, Side};
use copperlens_engine::load::expand_one_labeled;
use copperlens_geom::expand::ItemKind;
use copperlens_model::attrs::FileAttribute;
use copperlens_model::board::LayerContent;
use copperlens_model::diag::{ConsequenceValue, Severity};
use copperlens_model::graphics::Polarity;
use copperlens_model::nm::{Nm, Point};
use copperlens_model::source::Span;

/// 公共文件头：LAX46Y46、mm、顶层铜。
const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n";

/// 一侧的一个 Gerber 层：匹配对象、LSB、光圈尺寸 LSB、带侧前缀的 path 与文件属性。
struct Layer {
    objects: Vec<MatchObject>,
    lsb: Lsb,
    ap_lsb: Option<Lsb>,
    path: String,
    file_attrs: Vec<FileAttribute>,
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
        file_attrs: doc.file_attrs.clone(),
    }
}

/// HEAD + body。
fn layer(side: Side, body: &str) -> Layer {
    layer_text(side, &format!("{HEAD}{body}"))
}

fn pt(x: i64, y: i64) -> Point {
    Point { x: Nm(x), y: Nm(y) }
}

fn tol(old: &Layer, new: &Layer) -> Tolerance {
    Tolerance {
        point_nm: match_tolerance_nm(old.lsb, new.lsb).expect("tolerance"),
        size_nm: old
            .ap_lsb
            .zip(new.ap_lsb)
            .and_then(|(a, b)| match_tolerance_nm(a, b)),
    }
}

fn run(old: &Layer, new: &Layer, align: Point) -> MatchOutcome {
    let t = tol(old, new);
    match_objects(&MatchInput {
        old: &old.objects,
        new: &new.objects,
        tol_nm: t.point_nm,
        size_tol_nm: t.size_nm,
        align,
        old_path: &old.path,
        new_path: &new.path,
    })
    .expect("matching succeeds")
}

/// 匹配对的分类结果（按 matched 顺序）。
fn classify_all(old: &Layer, new: &Layer, outcome: &MatchOutcome, align: Point) -> Vec<Classified> {
    let t = tol(old, new);
    outcome
        .matched
        .iter()
        .map(|m| classify(&old.objects[m.old], &new.objects[m.new], m.tier, &t, align))
        .collect()
}

/// 两侧对象一一匹配（无 removed / added / 歧义）后的分类结果。
fn classified(old: &Layer, new: &Layer, align: Point) -> Vec<Classified> {
    let outcome = run(old, new, align);
    assert!(
        outcome.removed.is_empty() && outcome.added.is_empty() && outcome.ambiguous.is_empty(),
        "{outcome:#?}"
    );
    assert_eq!(outcome.matched.len(), old.objects.len(), "{outcome:#?}");
    classify_all(old, new, &outcome, align)
}

fn strings(values: &[&str]) -> Option<Vec<String>> {
    Some(values.iter().map(|v| (*v).to_owned()).collect())
}

fn attr(name: &str, old: &[&str], new: &[&str], uncertain: bool) -> AttrChange {
    AttrChange {
        name: name.to_owned(),
        old: strings(old),
        new: strings(new),
        uncertain,
    }
}

const UNCHANGED: Classified = Classified::Unchanged {
    aperture_code_only: false,
};

fn modified(c: &Classified) -> (&FieldChanges, Point, Point, Point) {
    match c {
        Classified::Modified {
            changes,
            old_at,
            new_at,
            delta_nm,
        } => (changes, *old_at, *new_at, *delta_nm),
        Classified::Unchanged { .. } => panic!("expected modified, got {c:?}"),
    }
}

/// 只有属性面（attributes / inner_attributes）的修改。
fn attributes_only(c: &Classified) -> (&[AttrChange], &[AttrChange]) {
    let (changes, old_at, new_at, delta) = modified(c);
    assert_eq!(changes.geometry, None, "{c:?}");
    assert_eq!(changes.aperture, None, "{c:?}");
    assert_eq!(changes.transform, None, "{c:?}");
    assert_eq!(changes.polarity, None, "{c:?}");
    assert_eq!(delta, pt(new_at.x.0 - old_at.x.0, new_at.y.0 - old_at.y.0));
    (&changes.attributes, &changes.inner_attributes)
}

/// X2 层级、键 1:1 唯一配对的对象的 (new.center − align) − old.center。
fn unique_deltas(old: &Layer, new: &Layer, outcome: &MatchOutcome, align: Point) -> Vec<Point> {
    let count = |objects: &[MatchObject]| {
        let mut n = BTreeMap::new();
        for o in objects {
            if let Some(key) = &o.x2 {
                *n.entry(key.clone()).or_insert(0u32) += 1;
            }
        }
        n
    };
    let (old_n, new_n) = (count(&old.objects), count(&new.objects));
    outcome
        .matched
        .iter()
        .filter(|m| m.tier == Tier::X2)
        .filter_map(|m| {
            let (o, n) = (&old.objects[m.old], &new.objects[m.new]);
            let key = o.x2.as_ref()?;
            (old_n[key] == 1 && new_n[key] == 1).then(|| {
                pt(
                    n.center.x.0 - align.x.0 - o.center.x.0,
                    n.center.y.0 - align.y.0 - o.center.y.0,
                )
            })
        })
        .collect()
}

/// ① D10 / D11 定义互换：几何与属性都相同，只计 aperture_code_only。
#[test]
fn dcode_renumber_is_aperture_code_only() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%ADD11R,1X0.5*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\n%TD*%\n%TO.P,R2,1*%\n\
D11*\nX5000000Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10R,1X0.5*%\n%ADD11C,0.5*%\n%TO.P,R1,1*%\nD11*\nX0Y0D03*\n%TD*%\n%TO.P,R2,1*%\n\
D10*\nX5000000Y0D03*\nM02*\n",
    );
    let results = classified(&old, &new, Point::default());
    assert_eq!(results.len(), 2);
    for c in &results {
        assert_eq!(
            *c,
            Classified::Unchanged {
                aperture_code_only: true
            }
        );
    }
}

/// ② 光圈尺寸变化：size_nm 与 aperture 码；矩形光圈（Polygon）尺寸变化为 outline_changed。
#[test]
fn aperture_size_change_reports_codes() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.8*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,1.0*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let results = classified(&old, &new, Point::default());
    let (changes, old_at, new_at, delta) = modified(&results[0]);
    assert_eq!(
        changes.geometry,
        Some(GeometryChange {
            class: None,
            size_nm: Some((vec![800_000], vec![1_000_000])),
            outline_changed: false,
            moved: false,
        })
    );
    assert_eq!(changes.aperture, Some(("D10".to_owned(), "D10".to_owned())));
    assert_eq!((changes.transform.clone(), changes.polarity), (None, None));
    assert!(changes.attributes.is_empty() && changes.inner_attributes.is_empty());
    assert_eq!((old_at, new_at, delta), (pt(0, 0), pt(0, 0), pt(0, 0)));

    // 矩形 1 × 0.5 → 1 × 0.8（D11 → D12）：Polygon 无 size_nm，轮廓变化
    let old = layer(
        Side::Old,
        "%ADD11R,1X0.5*%\n%TO.P,R1,1*%\nD11*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD12R,1X0.8*%\n%TO.P,R1,1*%\nD12*\nX0Y0D03*\nM02*\n",
    );
    let results = classified(&old, &new, Point::default());
    let (changes, ..) = modified(&results[0]);
    assert_eq!(
        changes.geometry,
        Some(GeometryChange {
            class: None,
            size_nm: None,
            outline_changed: true,
            moved: false,
        })
    );
    assert_eq!(changes.aperture, Some(("D11".to_owned(), "D12".to_owned())));
}

/// ③ X2 焊盘位移：moved 与 old_at / new_at / delta_nm。
#[test]
fn x2_pad_moved_reports_delta() {
    let old = layer(
        Side::Old,
        "%ADD10R,1.1X0.6*%\n%TO.P,R1,1*%\nD10*\nX10000000Y10000000D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10R,1.1X0.6*%\n%TO.P,R1,1*%\nD10*\nX10000000Y12000000D03*\nM02*\n",
    );
    let results = classified(&old, &new, Point::default());
    let (changes, old_at, new_at, delta) = modified(&results[0]);
    assert_eq!(
        changes.geometry,
        Some(GeometryChange {
            class: None,
            size_nm: None,
            outline_changed: false,
            moved: true,
        })
    );
    assert_eq!(changes.aperture, None);
    assert!(changes.attributes.is_empty());
    assert_eq!(old_at, pt(10_000_000, 10_000_000));
    assert_eq!(new_at, pt(10_000_000, 12_000_000));
    assert_eq!(delta, pt(0, 2_000_000));
}

/// ④ %LS1.0 与恒等相等（X2 与几何两个层级）；%LR90 是变换修改。
#[test]
fn ls_one_is_not_a_transform_change() {
    let macro_def = "%AMBOX*21,1,2,1,0,0,0*%\n%ADD20BOX*%\n";
    // (a) X2 层级
    let old = layer(
        Side::Old,
        &format!("{macro_def}%TO.P,R1,1*%\nD20*\nX0Y0D03*\nM02*\n"),
    );
    let new = layer(
        Side::New,
        &format!("{macro_def}%LS1.0*%\n%TO.P,R1,1*%\nD20*\nX0Y0D03*\nM02*\n"),
    );
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.tier, Tier::X2);
    assert_eq!(
        classify_all(&old, &new, &outcome, Point::default()),
        [UNCHANGED]
    );

    // (b) 几何层级
    let old = layer(Side::Old, &format!("{macro_def}D20*\nX0Y0D03*\nM02*\n"));
    let new = layer(
        Side::New,
        &format!("{macro_def}%LS1.0*%\nD20*\nX0Y0D03*\nM02*\n"),
    );
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.tier, Tier::Geometry);
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    assert_eq!(
        classify_all(&old, &new, &outcome, Point::default()),
        [UNCHANGED]
    );

    // X2 层级 %LR90：transform 以规范文本报告
    let old = layer(
        Side::Old,
        &format!("{macro_def}%TO.P,R1,1*%\nD20*\nX0Y0D03*\nM02*\n"),
    );
    let new = layer(
        Side::New,
        &format!("{macro_def}%LR90*%\n%TO.P,R1,1*%\nD20*\nX0Y0D03*\nM02*\n"),
    );
    let results = classified(&old, &new, Point::default());
    let (changes, ..) = modified(&results[0]);
    assert_eq!(
        changes.transform,
        Some((
            "mirror=none,rotation=0,scale=1".to_owned(),
            "mirror=none,rotation=90,scale=1".to_owned()
        ))
    );
}

/// ⑤ 同 .P flash LPD → LPC。
#[test]
fn polarity_change() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%LPD*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.5*%\n%LPC*%\n%TO.P,R1,1*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let results = classified(&old, &new, Point::default());
    let (changes, ..) = modified(&results[0]);
    assert_eq!(changes.polarity, Some((Polarity::Dark, Polarity::Clear)));
    assert_eq!(changes.geometry, None);
    assert_eq!(changes.aperture, None);
    assert!(changes.attributes.is_empty());
}

/// ⑥ 只改 .N：只有 attributes 非空。
#[test]
fn net_change_only_attributes() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.5*%\n%TO.P,R1,1*%\n%TO.N,GND*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.5*%\n%TO.P,R1,1*%\n%TO.N,VCC*%\nD10*\nX0Y0D03*\nM02*\n",
    );
    let results = classified(&old, &new, Point::default());
    let (attributes, inner) = attributes_only(&results[0]);
    assert_eq!(attributes, [attr(".N", &["GND"], &["VCC"], false)]);
    assert!(inner.is_empty());
}

/// ⑦ 几何层级的走线 / 圆弧 / region：新侧按另一坐标格式量化（偏移在 tol 内）→ 全部 Unchanged。
#[test]
fn geometry_tier_track_never_moved() {
    let old = layer(
        Side::Old,
        "%ADD10C,0.2*%\nD10*\nX1000003Y0D02*\nX5000000Y0D01*\n\
X2000000Y3000000D02*\nG75*\nG03*\nX0Y5000000I-2000000J0D01*\nG01*\n\
G36*\nX3000004Y3000000D02*\nX4000000Y3000000D01*\nX4000000Y4000000D01*\nX3000004Y3000000D01*\nG37*\n\
M02*\n",
    );
    let new = layer_text(
        Side::New,
        "%FSLAX45Y45*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
%ADD10C,0.2*%\nD10*\nX100000Y0D02*\nX500000Y0D01*\n\
X200000Y300000D02*\nG75*\nG03*\nX0Y500000I-200000J0D01*\nG01*\n\
G36*\nX300000Y300000D02*\nX400000Y300000D01*\nX400000Y400000D01*\nX300000Y300000D01*\nG37*\n\
M02*\n",
    );
    assert_eq!(tol(&old, &new).point_nm, 7);
    let kinds: Vec<_> = old.objects.iter().map(|o| o.kind).collect();
    assert_eq!(
        kinds,
        [
            Some(ItemKind::Draw),
            Some(ItemKind::Arc),
            Some(ItemKind::Region)
        ]
    );
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.tier, Tier::Geometry);
    assert!(outcome.matched.iter().all(|m| m.tier == Tier::Geometry));
    let results = classified(&old, &new, Point::default());
    assert_eq!(results, [UNCHANGED, UNCHANGED, UNCHANGED]);
}

/// 4 个唯一键焊盘；moved 为各焊盘新侧的附加位移（nm）。
fn four_pads(side: Side, moved: [(i64, i64); 4]) -> Layer {
    let base = [
        (0, 0),
        (5_000_000, 0),
        (0, 5_000_000),
        (5_000_000, 5_000_000),
    ];
    let mut body = "%ADD10C,0.5*%\nD10*\n".to_owned();
    for (i, ((x, y), (dx, dy))) in base.iter().zip(moved).enumerate() {
        body.push_str(&format!(
            "%TO.P,U{},1*%\nX{}Y{}D03*\n%TD*%\n",
            i + 1,
            x + dx,
            y + dy
        ));
    }
    body.push_str("M02*\n");
    layer(side, &body)
}

const SHIFT: (i64, i64) = (1_000_000, 2_000_000);

/// ⑧ 全部 4 个唯一键焊盘移动 (1 mm, 2 mm)：检测到偏移、只提示不应用。
#[test]
fn origin_offset_detected() {
    let old = four_pads(Side::Old, [(0, 0); 4]);
    let new = four_pads(Side::New, [SHIFT; 4]);
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.tier, Tier::X2);
    for c in classify_all(&old, &new, &outcome, Point::default()) {
        let (changes, _, _, delta) = modified(&c);
        assert!(changes.geometry.as_ref().is_some_and(|g| g.moved), "{c:?}");
        assert_eq!(delta, pt(SHIFT.0, SHIFT.1));
    }
    let deltas = unique_deltas(&old, &new, &outcome, Point::default());
    assert_eq!(deltas.len(), 4);
    let suspicion = detect_origin_offset(&deltas).expect("offset suspected");
    assert_eq!(
        suspicion,
        OffsetSuspicion {
            dx: 1_000_000,
            dy: 2_000_000,
            support: 4,
            total: 4,
        }
    );
    let span = Span {
        path: new.path.clone(),
        byte_start: 0,
        byte_end: 0,
        line: 1,
        col: 1,
    };
    let diag = offset_diagnostic(&suspicion, span.clone());
    assert_eq!(diag.code.as_str(), "diff_origin_offset_suspected");
    assert_eq!(diag.severity, Severity::Warning);
    assert_eq!(diag.spans, [span]);
    assert_eq!(diag.chosen, None);
    assert!(diag.resolve_with.is_empty());
    assert!(diag.affected_outputs.is_empty());
    assert_eq!(
        diag.message,
        "4 of 4 uniquely keyed X2 pads moved by (1000000, 2000000) nm; if the origins differ, \
         rerun with --align 1000000,2000000"
    );
    assert_eq!(diag.candidates.len(), 1);
    let candidate = &diag.candidates[0];
    assert_eq!(candidate.interpretation["align"], "1000000,2000000");
    assert_eq!(candidate.consequence["support"], ConsequenceValue::Int(4));
    assert_eq!(candidate.consequence["total"], ConsequenceValue::Int(4));
    assert!(!candidate.recommended);
}

/// ⑨ 4 个中只有 2 个移动相同向量：不过半 → None；众数为 0 或支持数 1 也为 None。
#[test]
fn offset_needs_majority() {
    let old = four_pads(Side::Old, [(0, 0); 4]);
    let new = four_pads(Side::New, [SHIFT, SHIFT, (0, 0), (0, 0)]);
    let outcome = run(&old, &new, Point::default());
    let deltas = unique_deltas(&old, &new, &outcome, Point::default());
    assert_eq!(deltas.len(), 4);
    assert_eq!(detect_origin_offset(&deltas), None);

    let shift = pt(SHIFT.0, SHIFT.1);
    assert_eq!(detect_origin_offset(&[]), None);
    assert_eq!(detect_origin_offset(&[shift]), None);
    assert_eq!(
        detect_origin_offset(&[Point::default(), Point::default(), shift]),
        None
    );
    assert_eq!(
        detect_origin_offset(&[shift, shift, pt(1, 1)]),
        Some(OffsetSuspicion {
            dx: SHIFT.0,
            dy: SHIFT.1,
            support: 2,
            total: 3,
        })
    );
}

/// ⑩ 同 ⑧ 但给出 align：全部 Unchanged，检测不到偏移。
#[test]
fn aligned_offset_is_clean() {
    let old = four_pads(Side::Old, [(0, 0); 4]);
    let new = four_pads(Side::New, [SHIFT; 4]);
    let align = pt(SHIFT.0, SHIFT.1);
    let outcome = run(&old, &new, align);
    assert_eq!(outcome.matched.len(), 4);
    assert_eq!(
        classify_all(&old, &new, &outcome, align),
        [UNCHANGED, UNCHANGED, UNCHANGED, UNCHANGED]
    );
    let deltas = unique_deltas(&old, &new, &outcome, align);
    assert_eq!(deltas, [Point::default(); 4]);
    assert_eq!(detect_origin_offset(&deltas), None);
}

/// ⑪ .SameCoordinates 字段 0 不同 → info；相同或一侧缺失 → None。
#[test]
fn same_coordinates_ident_mismatch_is_info() {
    let file = |side, ident: &str| {
        layer(
            side,
            &format!("%TF.SameCoordinates,{ident}*%\n%ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n"),
        )
    };
    let (old, new) = (file(Side::Old, "A"), file(Side::New, "B"));
    let diag = same_coordinates_check(&old.path, &old.file_attrs, &new.path, &new.file_attrs)
        .expect("mismatch reported");
    assert_eq!(diag.code.as_str(), "diff_same_coordinates_mismatch");
    assert_eq!(diag.severity, Severity::Info);
    assert_eq!(diag.spans.len(), 1);
    assert_eq!(diag.spans[0].path, new.path);
    assert_eq!(diag.spans[0].byte_start, 0);
    assert!(
        diag.message.contains("\"A\"") && diag.message.contains("\"B\""),
        "{}",
        diag.message
    );

    let same = file(Side::New, "A");
    assert_eq!(
        same_coordinates_check(&old.path, &old.file_attrs, &same.path, &same.file_attrs),
        None
    );
    let plain = layer(Side::New, "%ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n");
    assert_eq!(
        same_coordinates_check(&old.path, &old.file_attrs, &plain.path, &plain.file_attrs),
        None
    );

    // ident 疑似个人信息时脱敏
    let pii = file(Side::New, "someone@example.com");
    let diag = same_coordinates_check(&old.path, &old.file_attrs, &pii.path, &pii.file_attrs)
        .expect("mismatch reported");
    assert!(!diag.message.contains("example.com"), "{}", diag.message);
    assert!(diag.message.contains("<redacted>"), "{}", diag.message);
}

/// ⑫ 无 .P 的过孔 flash（几何轮匹配）只改 .N → 只有 attributes 非空。
#[test]
fn geometry_tier_flash_reports_attributes() {
    let file = |side, net: &str| {
        layer(
            side,
            &format!(
                "%TA.AperFunction,ViaPad*%\n%ADD10C,0.5*%\n%TO.N,{net}*%\nD10*\nX0Y0D03*\nM02*\n"
            ),
        )
    };
    let (old, new) = (file(Side::Old, "GND"), file(Side::New, "VCC"));
    assert_eq!(old.objects[0].x2, None);
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    assert_eq!(outcome.matched[0].tier, Tier::Geometry);
    let results = classify_all(&old, &new, &outcome, Point::default());
    let (attributes, inner) = attributes_only(&results[0]);
    assert_eq!(attributes, [attr(".N", &["GND"], &["VCC"], false)]);
    assert!(inner.is_empty());
}

/// ⑬ 块 flash：外层 .P 不变、块内 flash 自身 .N 改变 → 只有 inner_attributes。
#[test]
fn inner_attribute_change_is_reported() {
    let file = |side, inner: &str| {
        layer(
            side,
            &format!(
                "%ABD100*%\n%ADD11C,0.3*%\n%TO.N,{inner}*%\nD11*\nX0Y0D03*\n%TD*%\n%AB*%\n\
%TO.P,U1,1*%\nD100*\nX1000000Y1000000D03*\nM02*\n"
            ),
        )
    };
    let (old, new) = (file(Side::Old, "INNER_A"), file(Side::New, "INNER_B"));
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.tier, Tier::X2);
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    let results = classify_all(&old, &new, &outcome, Point::default());
    let (attributes, inner) = attributes_only(&results[0]);
    assert!(attributes.is_empty(), "{attributes:?}");
    assert_eq!(inner, [attr(".N", &["INNER_A"], &["INNER_B"], false)]);
}

/// 走线、圆弧（G75 G03）与 region，各自带 .N（每个对象之后 %TD）。
fn track_arc_region(side: Side, track: &str, arc: &str, region: &str) -> Layer {
    layer(
        side,
        &format!(
            "%ADD10C,0.2*%\nD10*\n%TO.N,{track}*%\nX0Y0D02*\nX5000000Y0D01*\n%TD*%\n\
%TO.N,{arc}*%\nX2000000Y3000000D02*\nG75*\nG03*\nX0Y5000000I-2000000J0D01*\nG01*\n%TD*%\n\
%TO.N,{region}*%\nG36*\nX7000000Y0D02*\nX8000000Y0D01*\nX8000000Y1000000D01*\nX7000000Y0D01*\n\
G37*\n%TD*%\nM02*\n"
        ),
    )
}

/// ⑭ UD-05a：走线 / 圆弧 / region 几何不变、只改 .N → 只含属性面的 Modified；几何也变 →
/// removed + added。
#[test]
fn track_arc_region_net_change_is_attributes_only() {
    let old = track_arc_region(Side::Old, "SIG", "A", "A");
    let new = track_arc_region(Side::New, "GND", "B", "B");
    let kinds: Vec<_> = old.objects.iter().map(|o| o.kind).collect();
    assert_eq!(
        kinds,
        [
            Some(ItemKind::Draw),
            Some(ItemKind::Arc),
            Some(ItemKind::Region)
        ]
    );
    let outcome = run(&old, &new, Point::default());
    assert!(outcome.matched.iter().all(|m| m.tier == Tier::Geometry));
    let results = classified(&old, &new, Point::default());
    let expected = [("SIG", "GND"), ("A", "B"), ("A", "B")];
    assert_eq!(results.len(), expected.len());
    for (c, (o, n)) in results.iter().zip(expected) {
        let (attributes, inner) = attributes_only(c);
        assert_eq!(attributes, [attr(".N", &[o], &[n], false)]);
        assert!(inner.is_empty());
    }

    // 同一走线位移超过 tol 且 .N 改变：几何不同 → removed + added，没有 modified
    let old = layer(
        Side::Old,
        "%ADD10C,0.2*%\nD10*\n%TO.N,SIG*%\nX0Y0D02*\nX5000000Y0D01*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.2*%\nD10*\n%TO.N,GND*%\nX0Y10000D02*\nX5000000Y10000D01*\nM02*\n",
    );
    let outcome = run(&old, &new, Point::default());
    assert!(outcome.matched.is_empty(), "{outcome:#?}");
    assert_eq!(outcome.removed, [(0, Tier::Geometry)]);
    assert_eq!(outcome.added, [(0, Tier::Geometry)]);
}

/// ⑮ UD-05a / UD-09 B：.N 只有顺序不同 → Unchanged；用户属性按有序列表比较。
#[test]
fn net_set_order_only_is_unchanged() {
    let file = |side, net: &str| {
        layer(
            side,
            &format!(
                "%ADD10C,0.2*%\nD10*\n%TO.N,{net}*%\nX0Y0D02*\nX5000000Y0D01*\n%TD*%\n\
%TO.N,{net}*%\nG36*\nX7000000Y0D02*\nX8000000Y0D01*\nX8000000Y1000000D01*\nX7000000Y0D01*\n\
G37*\n%TD*%\nM02*\n"
            ),
        )
    };
    let (old, new) = (file(Side::Old, "A,B"), file(Side::New, "B,A"));
    assert_eq!(
        classified(&old, &new, Point::default()),
        [UNCHANGED, UNCHANGED]
    );

    let track = |side, value: &str| {
        layer(
            side,
            &format!("%ADD10C,0.2*%\nD10*\n%TOMyTag,{value}*%\nX0Y0D02*\nX5000000Y0D01*\nM02*\n"),
        )
    };
    let (old, new) = (track(Side::Old, "1,2"), track(Side::New, "2,1"));
    let results = classified(&old, &new, Point::default());
    let (attributes, inner) = attributes_only(&results[0]);
    assert_eq!(attributes, [attr("MyTag", &["1", "2"], &["2", "1"], false)]);
    assert!(inner.is_empty());
}

/// ⑯ UD-05a / UD-09 B：走线属性解码失败 → uncertain；两侧原文相同 → Unchanged。
#[test]
fn undecodable_track_attr_is_uncertain() {
    let file = |side, net: &str| {
        layer(
            side,
            &format!("%ADD10C,0.2*%\nD10*\n%TO.N,{net}*%\nX0Y0D02*\nX5000000Y0D01*\nM02*\n"),
        )
    };
    let bad = "G\\qND";
    let (old, new) = (file(Side::Old, "GND"), file(Side::New, bad));
    let results = classified(&old, &new, Point::default());
    let (attributes, inner) = attributes_only(&results[0]);
    assert_eq!(attributes, [attr(".N", &["GND"], &["G\\qND"], true)]);
    assert!(inner.is_empty());

    let old = file(Side::Old, bad);
    assert_eq!(classified(&old, &new, Point::default()), [UNCHANGED]);
}

/// ⑰ UD-05a：没有任何属性的走线、圆弧、region 与圆 flash → Unchanged；走线 D 码换号只计
/// aperture_code_only。
#[test]
fn attributeless_geometry_hit_is_unchanged() {
    let body = "%ADD10C,0.2*%\n%ADD11C,0.5*%\nD10*\nX0Y0D02*\nX5000000Y0D01*\n\
X2000000Y3000000D02*\nG75*\nG03*\nX0Y5000000I-2000000J0D01*\nG01*\n\
G36*\nX7000000Y0D02*\nX8000000Y0D01*\nX8000000Y1000000D01*\nX7000000Y0D01*\nG37*\n\
D11*\nX9000000Y9000000D03*\nM02*\n";
    let (old, new) = (layer(Side::Old, body), layer(Side::New, body));
    let kinds: Vec<_> = old.objects.iter().map(|o| o.kind).collect();
    assert_eq!(
        kinds,
        [
            Some(ItemKind::Draw),
            Some(ItemKind::Arc),
            Some(ItemKind::Region),
            Some(ItemKind::Flash)
        ]
    );
    assert_eq!(
        classified(&old, &new, Point::default()),
        [UNCHANGED, UNCHANGED, UNCHANGED, UNCHANGED]
    );

    let old = layer(
        Side::Old,
        "%ADD10C,0.2*%\n%ADD11C,0.3*%\nD10*\nX0Y0D02*\nX5000000Y0D01*\nM02*\n",
    );
    let new = layer(
        Side::New,
        "%ADD10C,0.3*%\n%ADD11C,0.2*%\nD11*\nX0Y0D02*\nX5000000Y0D01*\nM02*\n",
    );
    assert_eq!(
        classified(&old, &new, Point::default()),
        [Classified::Unchanged {
            aperture_code_only: true
        }]
    );
}

/// ⑱ UD-05a × DD-25：块内走线自身 .N 改变 → 只有 inner_attributes。
#[test]
fn block_inner_track_attr_change_is_inner_only() {
    let file = |side, net: &str| {
        layer(
            side,
            &format!(
                "%ABD20*%\n%ADD11C,0.1*%\n%TO.N,{net}*%\nD11*\nX0Y0D02*\nX1000000Y0D01*\n%TD*%\n\
%AB*%\nD20*\nX5000000Y5000000D03*\nM02*\n"
            ),
        )
    };
    let (old, new) = (file(Side::Old, "X"), file(Side::New, "Y"));
    assert_eq!(old.objects.len(), 1);
    assert_eq!(old.objects[0].kind, Some(ItemKind::Draw));
    let results = classified(&old, &new, Point::default());
    let (attributes, inner) = attributes_only(&results[0]);
    assert!(attributes.is_empty(), "{attributes:?}");
    assert_eq!(inner, [attr(".N", &["X"], &["Y"], false)]);
}

/// 跨单位（mm 4.6 对 inch 2.4）的圆弧、region 圆弧段与近竖直走线 + 矩形 flash（来源 review repro
/// mat/arc、mat/stroke）：一一匹配，逐对分类全部 Unchanged。
#[test]
fn cross_unit_arc_region_stroke_classify_unchanged() {
    const MM: &str = "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n";
    const IN: &str = "%FSLAX24Y24*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n";
    let cases = [
        (
            "%ADD10C,0.254*%\nD10*G75*\nX1200Y0D02*\nG02*X1018400Y1017200I1017200J0D01*\nM02*\n",
            "%ADD10C,0.0100*%\nD10*G75*\nX0Y0D02*\nG02*X401Y400I400J0D01*\nM02*\n",
        ),
        (
            "G75*G36*X1200Y0D02*G02*X1018400Y1017200I1017200J0D01*G01*X1200Y0D01*G37*M02*\n",
            "G75*G36*X0Y0D02*G02*X401Y400I400J0D01*G01*X0Y0D01*G37*M02*\n",
        ),
        (
            "%ADD10C,0.254*%\nD10*G01*\nX1200Y0D02*\nX0Y5080000D01*\n%ADD11R,0.254X0.508*%\nD11*\n\
X3000000Y3000000D03*\nM02*\n",
            "%ADD10C,0.0100*%\nD10*G01*\nX0Y0D02*\nX0Y2000D01*\n%ADD11R,0.0100X0.0200*%\nD11*\n\
X1181Y1181D03*\nM02*\n",
        ),
    ];
    for (old_body, new_body) in cases {
        let old = layer_text(Side::Old, &format!("{MM}{old_body}"));
        let new = layer_text(Side::New, &format!("{IN}{new_body}"));
        assert_eq!(tol(&old, &new).point_nm, 1272);
        let all = classified(&old, &new, Point::default());
        assert!(
            all.iter().all(|c| *c
                == Classified::Unchanged {
                    aperture_code_only: false
                }),
            "{all:#?}"
        );
    }
}

/// X2 层级的焊盘尺寸超出光圈尺寸容差（MAT-003 / DD-MAT3）：mm C1.000000 对 inch C0.040000
/// （= 1016000 nm），size_tol = 15，差 16000 nm → Modified，size_nm 1000000 → 1016000。
#[test]
fn x2_pad_size_beyond_tolerance_is_modified() {
    let old = layer_text(
        Side::Old,
        "%FSLAX46Y46*%%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n\
         %ADD10C,1.000000*%\n%TO.P,R1,1*%\nD10*X0Y0D03*\nM02*\n",
    );
    let new = layer_text(
        Side::New,
        "%FSLAX46Y46*%%MOIN*%\n%TF.FileFunction,Copper,L1,Top*%\n\
         %ADD10C,0.040000*%\n%TO.P,R1,1*%\nD10*X0Y0D03*\nM02*\n",
    );
    assert_eq!(
        tol(&old, &new),
        Tolerance {
            point_nm: 15,
            size_nm: Some(15)
        }
    );
    let outcome = run(&old, &new, Point::default());
    assert_eq!(outcome.matched.len(), 1, "{outcome:#?}");
    assert_eq!(outcome.matched[0].tier, Tier::X2, "{outcome:#?}");
    let all = classify_all(&old, &new, &outcome, Point::default());
    let (changes, ..) = modified(&all[0]);
    let geometry = changes.geometry.as_ref().expect("geometry change");
    assert_eq!(
        geometry.size_nm,
        Some((vec![1_000_000], vec![1_016_000])),
        "{changes:?}"
    );
}
