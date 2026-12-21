//! diff 钻孔池集成测试：tool 重排与 PTH / NPTH 拆合不敏感、孔径变化为 resized、镀铜 Unknown 对 Known
//! 跨池配对且 uncertain、槽孔键 = 端点集合 + 孔径、钻孔层被 skip 时全部池 Blocked、孔心移动超过容差为
//! removed + added、Gerber 格式钻孔层带 .P 走 X2、确定性、tool 级属性变化、按实际打印精度推导容差。
//! 所有者：TASK-011

use std::collections::BTreeMap;
use std::fs;

use copperlens_engine::diff::drill::{
    classify_hole, diff_pools, excellon_lsb, pool_sides, DrillClassified, PoolInput, PoolOutcome,
    PoolSide,
};
use copperlens_engine::diff::matcher::{Lsb, Tier};
use copperlens_engine::diff::objects::AttrChange;
use copperlens_engine::diff::side::{load_side, merge_side_diagnostics, Side, SideBoard};
use copperlens_engine::load::expand_one_labeled;
use copperlens_model::board::LayerContent;
use copperlens_model::decimal::LengthUnit;
use copperlens_model::drill::{DrillFunction, Plating};
use copperlens_model::layer::LayerRole;
use copperlens_model::nm::{Nm, Point};

/// 镀铜孔（XNC tool 属性）。
const PTH: &str = "; #@! TA.AperFunction,Plated,PTH,ComponentDrill\n";
/// 非镀铜孔。
const NPTH: &str = "; #@! TA.AperFunction,NonPlated,NPTH,Drill\n";

/// 一侧：加载结果与钻孔池（临时目录随之存活）。
struct Rev {
    _dir: tempfile::TempDir,
    side: SideBoard,
    pools: BTreeMap<Plating, PoolSide>,
    skipped: Vec<usize>,
}

/// 把文件写入临时目录，按 diff 一侧加载，展开 Gerber 格式钻孔层并建池。
fn rev(side: Side, files: &[(&str, &str)]) -> Rev {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths: Vec<_> = files
        .iter()
        .map(|(name, text)| {
            let path = dir.path().join(name);
            fs::write(&path, text).expect("write input");
            path
        })
        .collect();
    let mut loaded = load_side(side, &paths, &[]).expect("load_side succeeds");
    let mut items = BTreeMap::new();
    for (index, layer) in loaded.board.layers.iter().enumerate() {
        let drill = layer.identity.role.known() == Some(&LayerRole::Drill);
        if !(drill && matches!(layer.content, LayerContent::Gerber(_))) {
            continue;
        }
        let label = side.label(&layer.path);
        if let Some(expanded) = expand_one_labeled(layer, &label, &mut loaded.meter) {
            if let Some(known) = expanded.items.known() {
                items.insert(index, known.clone());
            }
        }
    }
    let (pools, skipped) = pool_sides(side, &loaded.board, &items);
    Rev {
        _dir: dir,
        side: loaded,
        pools,
        skipped,
    }
}

fn compare(old: &Rev, new: &Rev) -> Vec<PoolOutcome> {
    let (upstream, ids) = merge_side_diagnostics(&old.side, &new.side);
    diff_pools(
        &PoolInput {
            pools: &old.pools,
            skipped: &old.skipped,
            board: &old.side.board,
        },
        &PoolInput {
            pools: &new.pools,
            skipped: &new.skipped,
            board: &new.side.board,
        },
        Point::default(),
        &ids,
        &upstream,
    )
}

fn pool(outcomes: &[PoolOutcome], plating: Plating) -> &PoolOutcome {
    outcomes
        .iter()
        .find(|o| o.plating == plating)
        .unwrap_or_else(|| panic!("no {plating:?} pool in {outcomes:#?}"))
}

/// M48 + METRIC 头（tools 为 tool 定义及其前面的 XNC 属性行）、G90 / G05、体、M30。
fn drl(tools: &str, body: &str) -> String {
    format!("M48\nMETRIC\n{tools}%\nG90\nG05\n{body}M30\n")
}

/// 池内全部匹配对的分类。
fn classes(old: &Rev, new: &Rev, outcome: &PoolOutcome) -> Vec<DrillClassified> {
    let p = outcome.plating;
    outcome
        .matched
        .iter()
        .map(|&(oi, ni, tier)| {
            classify_hole(
                &old.pools[&p],
                oi,
                &new.pools[&p],
                ni,
                tier,
                Point::default(),
            )
        })
        .collect()
}

fn counts(outcome: &PoolOutcome) -> (usize, usize, usize, usize) {
    (
        outcome.matched.len(),
        outcome.removed.len(),
        outcome.added.len(),
        outcome.ambiguous.len(),
    )
}

#[test]
fn tool_renumber_is_unchanged() {
    let old = rev(
        Side::Old,
        &[(
            "a.drl",
            &drl(
                &format!("{PTH}T1C0.400\n{PTH}T2C1.000\n"),
                "T1\nX1.0Y1.0\nX2.0Y1.0\nT2\nX5.0Y5.0\n",
            ),
        )],
    );
    let new = rev(
        Side::New,
        &[(
            "a.drl",
            &drl(
                &format!("{PTH}T1C1.000\n{PTH}T2C0.400\n"),
                "T1\nX5.0Y5.0\nT2\nX1.0Y1.0\nX2.0Y1.0\n",
            ),
        )],
    );
    let outcomes = compare(&old, &new);
    assert_eq!(outcomes.len(), 1, "{outcomes:#?}");
    let plated = pool(&outcomes, Plating::Plated);
    assert!(!plated.blocked);
    assert_eq!(counts(plated), (3, 0, 0, 0), "{plated:#?}");
    assert!(plated.cross.is_empty());
    assert!(classes(&old, &new, plated)
        .iter()
        .all(|c| *c == DrillClassified::Unchanged));
}

#[test]
fn pth_npth_split_merge_is_unchanged() {
    let old = rev(
        Side::Old,
        &[
            (
                "a.drl",
                &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\nX2.0Y1.0\n"),
            ),
            (
                "b.drl",
                &drl(&format!("{NPTH}T1C3.200\n"), "T1\nX10.0Y10.0\n"),
            ),
        ],
    );
    let new = rev(
        Side::New,
        &[(
            "c.drl",
            &drl(
                &format!("{NPTH}T1C3.200\n{PTH}T2C0.400\n"),
                "T1\nX10.0Y10.0\nT2\nX2.0Y1.0\nX1.0Y1.0\n",
            ),
        )],
    );
    let outcomes = compare(&old, &new);
    let platings: Vec<Plating> = outcomes.iter().map(|o| o.plating).collect();
    assert_eq!(platings, [Plating::Plated, Plating::NonPlated]);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (2, 0, 0, 0), "{plated:#?}");
    let non_plated = pool(&outcomes, Plating::NonPlated);
    assert_eq!(counts(non_plated), (1, 0, 0, 0), "{non_plated:#?}");
    for outcome in &outcomes {
        assert!(classes(&old, &new, outcome)
            .iter()
            .all(|c| *c == DrillClassified::Unchanged));
    }
    // 两个旧文件都在池的层列表中；新侧两个池都来自同一个文件
    assert_eq!(old.pools[&Plating::Plated].layers.len(), 1);
    assert_eq!(old.pools[&Plating::NonPlated].layers.len(), 1);
    assert_ne!(
        old.pools[&Plating::Plated].layers,
        old.pools[&Plating::NonPlated].layers
    );
    assert_eq!(
        new.pools[&Plating::Plated].layers,
        new.pools[&Plating::NonPlated].layers
    );
}

#[test]
fn resized_hole() {
    let old = rev(
        Side::Old,
        &[("a.drl", &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\n"))],
    );
    let new = rev(
        Side::New,
        &[("a.drl", &drl(&format!("{PTH}T1C0.500\n"), "T1\nX1.0Y1.0\n"))],
    );
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (1, 0, 0, 0), "{plated:#?}");
    assert_eq!(
        classes(&old, &new, plated),
        [DrillClassified::Resized {
            old_nm: Nm(400_000),
            new_nm: Nm(500_000),
        }]
    );
}

#[test]
fn unknown_vs_known_plating_is_uncertain() {
    let old = rev(
        Side::Old,
        &[("a.drl", &drl("T1C0.400\n", "T1\nX1.0Y1.0\n"))],
    );
    let new = rev(
        Side::New,
        &[("a.drl", &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\n"))],
    );
    assert_eq!(old.pools[&Plating::Unknown].plating_of, [Plating::Unknown]);
    let outcomes = compare(&old, &new);
    let unknown = pool(&outcomes, Plating::Unknown);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(unknown.cross, [(Plating::Unknown, 0, Plating::Plated, 0)]);
    // 跨池配对的对象不再是 removed / added
    assert_eq!(counts(unknown), (0, 0, 0, 0), "{unknown:#?}");
    assert_eq!(counts(plated), (0, 0, 0, 0), "{plated:#?}");
    let classified = classify_hole(
        &old.pools[&Plating::Unknown],
        0,
        &new.pools[&Plating::Plated],
        0,
        Tier::Geometry,
        Point::default(),
    );
    let DrillClassified::Modified {
        plating,
        function,
        attributes,
        delta_nm,
    } = classified
    else {
        panic!("expected modified: {classified:?}");
    };
    assert_eq!(plating, Some((Plating::Unknown, Plating::Plated, true)));
    assert_eq!(function, Some((None, Some(DrillFunction::Component))));
    assert!(attributes.is_empty(), "{attributes:?}");
    assert_eq!(delta_nm, Point::default());
}

#[test]
fn slot_key_uses_endpoints_and_diameter() {
    let tools = format!("{PTH}T1C0.800\n");
    let old = rev(
        Side::Old,
        &[("a.drl", &drl(&tools, "T1\nX1.0Y1.0G85X3.0Y1.0\n"))],
    );
    let reversed = rev(
        Side::New,
        &[("a.drl", &drl(&tools, "T1\nX3.0Y1.0G85X1.0Y1.0\n"))],
    );
    let outcomes = compare(&old, &reversed);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (1, 0, 0, 0), "{plated:#?}");
    assert_eq!(
        classes(&old, &reversed, plated),
        [DrillClassified::Unchanged]
    );
    assert_eq!(old.pools[&Plating::Plated].objects[0].r.shape, "slot");

    let wider = rev(
        Side::New,
        &[(
            "a.drl",
            &drl(&format!("{PTH}T1C1.000\n"), "T1\nX3.0Y1.0G85X1.0Y1.0\n"),
        )],
    );
    let outcomes = compare(&old, &wider);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (0, 1, 1, 0), "{plated:#?}");
}

#[test]
fn headless_drill_blocks_all_pools() {
    let headless = include_str!("../../../fixtures/handwritten/negative/excellon-headless.drl");
    let old = rev(
        Side::Old,
        &[
            ("a.drl", &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\n")),
            (
                "b.drl",
                &drl(&format!("{NPTH}T1C3.200\n"), "T1\nX10.0Y10.0\n"),
            ),
        ],
    );
    let new = rev(
        Side::New,
        &[
            ("a.drl", &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\n")),
            ("headless.drl", headless),
        ],
    );
    assert!(old.skipped.is_empty());
    assert_eq!(new.skipped.len(), 1, "{:?}", new.side.board.layers);
    let outcomes = compare(&old, &new);
    assert!(!outcomes.is_empty());
    for outcome in &outcomes {
        assert!(outcome.blocked, "{outcome:#?}");
        assert_eq!(counts(outcome), (0, 0, 0, 0));
        assert!(outcome.cross.is_empty());
        assert_eq!(outcome.tol_nm, None);
        assert_eq!(outcome.tier, None);
        assert_eq!(outcome.diagnostics.len(), 1, "{outcome:#?}");
        let d = &outcome.diagnostics[0];
        assert_eq!(d.code.as_str(), "diff_drill_pool_blocked");
        assert_eq!(
            d.affected_outputs,
            [format!(
                "board:board/drill_pools/{}",
                outcome.plating.as_str()
            )]
        );
        let first = d.resolve_with.first().expect("resolve_with is copied");
        assert!(
            first.cli.starts_with("--excellon-format new:"),
            "{}",
            first.cli
        );
        assert!(d.spans[0].path.starts_with("new:"), "{:?}", d.spans);
    }
}

#[test]
fn hole_moved_is_removed_and_added() {
    let tools = format!("{PTH}T1C0.400\n");
    let old = rev(Side::Old, &[("a.drl", &drl(&tools, "T1\nX1.0Y1.0\n"))]);
    let new = rev(Side::New, &[("a.drl", &drl(&tools, "T1\nX1.5Y1.0\n"))]);
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (0, 1, 1, 0), "{plated:#?}");
    assert_eq!(plated.tier, Some(Tier::Geometry));
}

#[test]
fn gerber_drill_with_pads_uses_x2() {
    let gerber = "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Plated,1,2,PTH*%\n\
                  %TA.AperFunction,ComponentDrill*%\n%ADD10C,0.400*%\n%TD*%\nD10*\n\
                  %TO.P,U1,1*%\nX1000000Y1000000D03*\n%TD*%\n\
                  %TO.P,U1,2*%\nX2000000Y1000000D03*\n%TD*%\nM02*\n";
    let old = rev(Side::Old, &[("drill.gbr", gerber)]);
    let new = rev(Side::New, &[("drill.gbr", gerber)]);
    assert!(old.skipped.is_empty());
    let plated = &old.pools[&Plating::Plated];
    assert_eq!(plated.objects.len(), 2);
    assert_eq!(plated.diameter_of, [Some(Nm(400_000)), Some(Nm(400_000))]);
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(plated.tier, Some(Tier::X2));
    assert_eq!(counts(plated), (2, 0, 0, 0), "{plated:#?}");
    assert!(plated.matched.iter().all(|&(_, _, tier)| tier == Tier::X2));
    assert!(classes(&old, &new, plated)
        .iter()
        .all(|c| *c == DrillClassified::Unchanged));
}

#[test]
fn pools_are_deterministic() {
    let old_files = [
        (
            "a.drl",
            drl(
                &format!("{PTH}T1C0.400\nT2C0.600\n"),
                "T1\nX1.0000Y1.0\nX1.0001Y1.0\nT2\nX3.0Y3.0\nX1.0Y5.0G85X2.0Y5.0\n",
            ),
        ),
        (
            "b.drl",
            drl(&format!("{NPTH}T1C3.200\n"), "T1\nX10.0Y10.0\n"),
        ),
    ];
    let new_files = [(
        "c.drl",
        drl(
            &format!("{NPTH}T1C3.200\n{PTH}T2C0.400\nT3C0.600\n"),
            "T1\nX10.0Y10.0\nT2\nX1.00005Y1.0\nX1.00006Y1.0\nT3\nX3.0Y3.0\n",
        ),
    )];
    let run = || {
        fn refs<'a>(files: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
            files
                .iter()
                .map(|(name, text)| (*name, text.as_str()))
                .collect()
        }
        let old = rev(Side::Old, &refs(&old_files));
        let new = rev(Side::New, &refs(&new_files));
        let outcomes = compare(&old, &new);
        (old.pools, new.pools, outcomes)
    };
    let first = run();
    let second = run();
    assert_eq!(first, second);
    // mm 4 位对 5 位：tol = 56 nm；两个旧孔与两个新孔在容差内互连、不是一对一 → 一个 2 × 2 歧义组；
    // (3, 3) 精确匹配，旧槽孔 removed
    let plated = pool(&first.2, Plating::Plated);
    assert_eq!(plated.tol_nm, Some(56));
    assert_eq!(plated.ambiguous.len(), 1, "{plated:#?}");
    assert_eq!(
        (plated.ambiguous[0].old.len(), plated.ambiguous[0].new.len()),
        (2, 2)
    );
    assert_eq!(plated.matched.len(), 1, "{plated:#?}");
    assert_eq!(plated.removed.len(), 1, "{plated:#?}");
    assert!(plated.added.is_empty(), "{plated:#?}");
}

#[test]
fn drill_tolerance_change_is_attribute() {
    let old = rev(
        Side::Old,
        &[(
            "a.drl",
            &drl(
                &format!("{PTH}; #@! TA.DrillTolerance,0.05,0.05\nT1C0.400\n"),
                "T1\nX1.0Y1.0\n",
            ),
        )],
    );
    let new = rev(
        Side::New,
        &[(
            "a.drl",
            &drl(
                &format!("{PTH}; #@! TA.DrillTolerance,0.10,0.10\nT1C0.400\n"),
                "T1\nX1.0Y1.0\n",
            ),
        )],
    );
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (1, 0, 0, 0), "{plated:#?}");
    let strings = |v: &[&str]| Some(v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    assert_eq!(
        classes(&old, &new, plated),
        [DrillClassified::Modified {
            plating: None,
            function: None,
            attributes: vec![AttrChange {
                name: ".DrillTolerance".to_owned(),
                old: strings(&["0.05", "0.05"]),
                new: strings(&["0.10", "0.10"]),
                uncertain: false,
            }],
            delta_nm: Point::default(),
        }]
    );
    assert!(!old.pools[&Plating::Plated].objects[0]
        .attrs
        .contains_key(".AperFunction"));
}

/// 一个钻孔文件的 DrillDoc。
fn drill_doc(r: &Rev) -> &copperlens_model::drill::DrillDoc {
    match &r.side.board.layers[0].content {
        LayerContent::Drill(doc) => doc,
        other => panic!("not a drill layer: {other:?}"),
    }
}

const fn mm(dec_digits: u8) -> Lsb {
    Lsb::Known {
        unit_nm: 1_000_000,
        dec_digits,
    }
}

#[test]
fn fixed_vs_decimal_tolerance() {
    let tools = format!("{PTH}T1C0.400\n");
    let fixed = format!("M48\nMETRIC,TZ,000.000\n{tools}%\nG90\nG05\nT1\nX1000Y1000\nM30\n");
    let old = rev(Side::Old, &[("a.drl", &fixed)]);
    assert_eq!(
        drill_doc(&old).coord_decimals,
        BTreeMap::from([(LengthUnit::Mm, 3)])
    );
    assert_eq!(excellon_lsb(drill_doc(&old)), Some(mm(3)));

    let near = rev(Side::New, &[("a.drl", &drl(&tools, "T1\nX1.0004Y1.0\n"))]);
    assert_eq!(
        drill_doc(&near).coord_decimals,
        BTreeMap::from([(LengthUnit::Mm, 4)])
    );
    assert_eq!(excellon_lsb(drill_doc(&near)), Some(mm(4)));
    let outcomes = compare(&old, &near);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(plated.tol_nm, Some(551));
    assert_eq!(counts(plated), (1, 0, 0, 0), "{plated:#?}");
    assert_eq!(classes(&old, &near, plated), [DrillClassified::Unchanged]);

    let far = rev(Side::New, &[("a.drl", &drl(&tools, "T1\nX1.0006Y1.0\n"))]);
    let outcomes = compare(&old, &far);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(plated.tol_nm, Some(551));
    assert_eq!(counts(plated), (0, 1, 1, 0), "{plated:#?}");
}

#[test]
fn decimal_precision_mixed() {
    let tools = format!("{PTH}T1C0.400\n");
    let old = rev(
        Side::Old,
        &[(
            "a.drl",
            &drl(&tools, "T1\nX10.000Y10.000\nX20.000Y10.000\n"),
        )],
    );
    let new = rev(
        Side::New,
        &[(
            "a.drl",
            &drl(&tools, "T1\nX10.0005Y10.0000\nX20.0006Y10.0000\n"),
        )],
    );
    assert_eq!(
        drill_doc(&old).coord_decimals,
        BTreeMap::from([(LengthUnit::Mm, 3)])
    );
    assert_eq!(
        drill_doc(&new).coord_decimals,
        BTreeMap::from([(LengthUnit::Mm, 4)])
    );
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(plated.tol_nm, Some(551));
    assert_eq!(plated.matched, [(0, 0, Tier::Geometry)]);
    assert_eq!(plated.removed, [(1, Tier::Geometry)]);
    assert_eq!(plated.added, [(1, Tier::Geometry)]);
    assert_eq!(classes(&old, &new, plated), [DrillClassified::Unchanged]);

    let zero = rev(Side::Old, &[("z.drl", &drl(&tools, "T1\nX0Y0\n"))]);
    assert!(drill_doc(&zero).coord_decimals.is_empty());
    assert_eq!(excellon_lsb(drill_doc(&zero)), Some(Lsb::Exact));
}

// ---- 跨池阻断传播（COR-003）与同孔心多孔径（COR-002），TASK-001 ----

/// 来源 run-3af3ca6db70a/work/repro/drx/c4/old：T1 无镀铜属性、孔 (1, 1)；T2 未定义、孔 (5, 1)。
fn blocked_unknown_old() -> Rev {
    rev(
        Side::Old,
        &[("a.drl", &drl("T1C0.400\n", "T1\nX1.0Y1.0\nT2\nX5.0Y1.0\n"))],
    )
}

/// 来源 run-3af3ca6db70a/work/repro/drx/c1/new：PTH T1，两孔 (1, 1)、(5, 1)。
fn plated_two_holes_new() -> Rev {
    rev(
        Side::New,
        &[(
            "a.drl",
            &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\nX5.0Y1.0\n"),
        )],
    )
}

/// 一侧一个 a.drl：两个 PTH tool（孔径 d1、d2，mm 文本），两孔都在 (1, 1)。
fn coincident(side: Side, d1: &str, d2: &str) -> Rev {
    rev(
        side,
        &[(
            "a.drl",
            &drl(
                &format!("{PTH}T1C{d1}\n{PTH}T2C{d2}\n"),
                "T1\nX1.0Y1.0\nT2\nX1.0Y1.0\n",
            ),
        )],
    )
}

/// 一侧一个 a.drl：一个 PTH tool（孔径 d，mm 文本），孔在 (1, 1)。
fn single_hole(side: Side, d: &str) -> Rev {
    rev(
        side,
        &[("a.drl", &drl(&format!("{PTH}T1C{d}\n"), "T1\nX1.0Y1.0\n"))],
    )
}

/// 1e（COR-003，来源 repro/drx/c4/old 对 c1/new）：unknown 池被阻断，plated 池剩余两孔可能与之跨池
/// 配对 → plated 池整池阻断，诊断点名被依赖的 unknown 池。
#[test]
fn blocked_unknown_pool_blocks_known_pool_with_leftovers() {
    let old = blocked_unknown_old();
    let new = plated_two_holes_new();
    let outcomes = compare(&old, &new);
    let unknown = pool(&outcomes, Plating::Unknown);
    let plated = pool(&outcomes, Plating::Plated);
    assert!(unknown.blocked, "{unknown:#?}");
    assert!(plated.blocked, "{plated:#?}");
    assert_eq!(counts(plated), (0, 0, 0, 0), "{plated:#?}");
    assert_eq!(plated.diagnostics.len(), 1, "{plated:#?}");
    let d = &plated.diagnostics[0];
    assert_eq!(d.code.as_str(), "diff_drill_pool_blocked");
    assert!(
        d.message.contains("drill pool plated is not compared"),
        "{}",
        d.message
    );
    assert!(d.message.contains("drill pool unknown"), "{}", d.message);
    assert_eq!(d.affected_outputs, ["board:board/drill_pools/plated"]);
    assert_eq!(d.spans[0].path, "new:a.drl", "{:?}", d.spans);
    assert_eq!(plated.blocked_via, [Plating::Unknown]);
    assert!(unknown.blocked_via.is_empty());
}

/// 1g（COR-003 不扩大）：unknown 池被阻断，但 plated 池没有剩余 removed / added → plated 池照常比较。
#[test]
fn blocked_unknown_pool_without_leftovers_stays_local() {
    let old = rev(
        Side::Old,
        &[(
            "a.drl",
            &drl(&format!("{PTH}T1C0.400\n"), "T1\nX1.0Y1.0\nT2\nX5.0Y1.0\n"),
        )],
    );
    let new = single_hole(Side::New, "0.400");
    let outcomes = compare(&old, &new);
    let unknown = pool(&outcomes, Plating::Unknown);
    let plated = pool(&outcomes, Plating::Plated);
    assert!(unknown.blocked, "{unknown:#?}");
    assert!(!plated.blocked, "{plated:#?}");
    assert_eq!(counts(plated), (1, 0, 0, 0), "{plated:#?}");
    assert!(plated.diagnostics.is_empty(), "{plated:#?}");
}

/// COR-003 反方向的端到端用例：已知池（plated，文件级 TF.FileFunction 使未定义的 T2 也为 plated，
/// 其孔径 Blocked）被阻断、unknown 池未被阻断且有剩余 added → unknown 池整池阻断。
#[test]
fn blocked_known_pool_blocks_unknown_pool_end_to_end() {
    let plated_blocked = "M48\n; #@! TF.FileFunction,Plated,1,2,PTH\nMETRIC\nT1C0.400\n%\nG90\n\
                          G05\nT1\nX1.0Y1.0\nT2\nX5.0Y1.0\nM30\n";
    let old = rev(
        Side::Old,
        &[
            ("a.drl", plated_blocked),
            ("b.drl", &drl("T1C0.400\n", "T1\nX9.0Y9.0\n")),
        ],
    );
    let new = rev(
        Side::New,
        &[("b.drl", &drl("T1C0.400\n", "T1\nX9.0Y9.0\nX7.0Y7.0\n"))],
    );
    assert_eq!(
        old.pools.keys().copied().collect::<Vec<_>>(),
        [Plating::Plated, Plating::Unknown]
    );
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    let unknown = pool(&outcomes, Plating::Unknown);
    assert!(plated.blocked, "{plated:#?}");
    assert!(unknown.blocked, "{unknown:#?}");
    assert_eq!(counts(unknown), (0, 0, 0, 0), "{unknown:#?}");
    assert_eq!(unknown.diagnostics.len(), 1, "{unknown:#?}");
    let d = &unknown.diagnostics[0];
    assert_eq!(d.code.as_str(), "diff_drill_pool_blocked");
    assert!(
        d.message.contains("drill pool unknown is not compared"),
        "{}",
        d.message
    );
    assert!(d.message.contains("drill pool plated"), "{}", d.message);
    assert_eq!(unknown.blocked_via, [Plating::Plated]);
}

/// 1i（COR-002，来源 repro/drx/c2）：同孔心两孔只对调 tool 孔径 → 按孔径消去，两对都 Unchanged
/// （GAP_BASE 上为两条 Resized 0.3 ↔ 0.5）。
#[test]
fn coincident_holes_tool_swap_is_unchanged() {
    let old = coincident(Side::Old, "0.300", "0.500");
    let new = coincident(Side::New, "0.500", "0.300");
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (2, 0, 0, 0), "{plated:#?}");
    assert_eq!(
        classes(&old, &new, plated),
        [DrillClassified::Unchanged, DrillClassified::Unchanged]
    );
}

/// 1k（COR-002）：新侧删去 0.3 的孔 → 0.3 的孔 removed、0.5 的孔 Unchanged（GAP_BASE 上为
/// resized 0.3 → 0.5 + removed 0.5）。removed 记录的键只有 (plating, center)，故按 ObjRef.object 判定。
#[test]
fn coincident_hole_removed_keeps_identical_diameter() {
    let old = coincident(Side::Old, "0.300", "0.500");
    let new = single_hole(Side::New, "0.500");
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (1, 1, 0, 0), "{plated:#?}");
    let removed = plated.removed[0].0;
    assert_eq!(old.pools[&Plating::Plated].objects[removed].r.object, 0);
    assert_eq!(
        old.pools[&Plating::Plated].diameter_of[removed],
        Some(Nm(300_000))
    );
    assert_eq!(classes(&old, &new, plated), [DrillClassified::Unchanged]);
}

/// 1l（COR-002）：同孔心两侧各一个孔、孔径不同 → 仍经容差候选图配对为 Resized。
#[test]
fn coincident_single_hole_resized() {
    let old = single_hole(Side::Old, "0.300");
    let new = single_hole(Side::New, "0.500");
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (1, 0, 0, 0), "{plated:#?}");
    assert_eq!(
        classes(&old, &new, plated),
        [DrillClassified::Resized {
            old_nm: Nm(300_000),
            new_nm: Nm(500_000),
        }]
    );
}

/// 1m（COR-002）：同孔心两侧各两个孔、孔径两两不同 → 一个 2 × 2 歧义组与一条 diff_match_ambiguous，
/// 不按顺序硬配。
#[test]
fn coincident_holes_many_to_many_is_ambiguous() {
    let old = coincident(Side::Old, "0.300", "0.500");
    let new = coincident(Side::New, "0.400", "0.600");
    let outcomes = compare(&old, &new);
    let plated = pool(&outcomes, Plating::Plated);
    assert_eq!(counts(plated), (0, 0, 0, 1), "{plated:#?}");
    let group = &plated.ambiguous[0];
    assert_eq!((group.old.len(), group.new.len()), (2, 2), "{group:#?}");
    let ambiguous: Vec<_> = plated
        .diagnostics
        .iter()
        .filter(|d| d.code.as_str() == "diff_match_ambiguous")
        .collect();
    assert_eq!(ambiguous.len(), 1, "{plated:#?}");
}
