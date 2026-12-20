//! diff 层配对集成测试（UD-02）：身份键配对、role 兜底、--pair 显式配对、
//! diff_layer_pairing_ambiguous（候选 + resolve_with，不填 chosen）、layer_added / layer_removed、
//! 层字段与 gbrjob 板级声明变化、confidence 降级、结果确定。Gerber / Excellon / gbrjob 在 tempdir 中
//! 手写，逐个文件作为输入（包内 path 即文件名）。所有者：TASK-007

use std::fs;
use std::path::PathBuf;

use copperlens_engine::diff::pairing::{
    pair_layers, Change, LayerPair, PairBasis, PairKey, PairStatus, Pairing,
};
use copperlens_engine::diff::side::{load_side, Side, SideBoard};
use copperlens_model::diag::Confidence;
use copperlens_model::drill::Plating;
use copperlens_model::error::ErrorCode;
use copperlens_model::layer::LayerRole;
use serde_json::json;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

/// Gerber：X2 文件功能 + 4.6 格式 + 一个位于 (x, 0) 的焊盘（x 不同则文件内容不同，避免包内去重）。
fn gerber(function: &str, x: i64) -> String {
    format!(
        "%TF.FileFunction,{function}*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n%ADD10C,0.5*%\nD10*\nX{x}Y0D03*\nM02*\n"
    )
}

/// Excellon：注释中的 X2 文件功能、公制十进制坐标、一个 0.3 mm 孔。
fn excellon(function: &str) -> String {
    format!(
        "M48\n; #@! TF.FileFunction,{function}\n;FORMAT={{-:-/ absolute / metric / decimal}}\nMETRIC\nT1C0.300\n%\nG90\nG05\nT1\nX1.0Y1.0\nM30\n"
    )
}

/// 只声明 BoardThickness（mm）的 gbrjob。
fn job(thickness: &str) -> String {
    format!(
        r#"{{"Header":{{"GenerationSoftware":{{"Vendor":"Test","Application":"Gen","Version":"1"}},"CreationDate":"2000-01-01T00:00:00+00:00"}},"GeneralSpecs":{{"BoardThickness":{thickness}}}}}"#
    )
}

/// 在临时目录中写入各文件并作为一侧加载（每个文件单独作为输入，path 即文件名）。
fn load(side: Side, files: &[(&str, String)]) -> SideBoard {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir");
    let inputs: Vec<PathBuf> = files
        .iter()
        .map(|(name, text)| {
            let path = dir.path().join(name);
            fs::write(&path, text).expect("write test file");
            path
        })
        .collect();
    load_side(side, &inputs, &[]).expect("load_side succeeds")
}

fn pair(old: &SideBoard, new: &SideBoard, pairs: &[(&str, &str)]) -> Pairing {
    let pairs: Vec<(String, String)> = pairs
        .iter()
        .map(|(o, n)| ((*o).to_owned(), (*n).to_owned()))
        .collect();
    pair_layers(old, new, &pairs).expect("pair_layers succeeds")
}

fn layer_path(board: &SideBoard, index: Option<usize>) -> Option<&str> {
    index.map(|i| board.board.layers[i].path.as_str())
}

/// 层对的 (旧 path, 新 path)。
fn paths<'a>(
    old: &'a SideBoard,
    new: &'a SideBoard,
    p: &LayerPair,
) -> (Option<&'a str>, Option<&'a str>) {
    (layer_path(old, p.old), layer_path(new, p.new))
}

fn statuses(pairing: &Pairing) -> Vec<PairStatus> {
    pairing.pairs.iter().map(|p| p.status).collect()
}

/// 两侧都有 path 恰为 (old, new) 的层对。
fn find<'a>(
    pairing: &'a Pairing,
    o: &SideBoard,
    n: &SideBoard,
    old: &str,
    new: &str,
) -> &'a LayerPair {
    pairing
        .pairs
        .iter()
        .find(|p| paths(o, n, p) == (Some(old), Some(new)))
        .unwrap_or_else(|| panic!("no pair {old} -> {new}: {pairing:#?}"))
}

const INNER2: &str = "Copper,L2,Inr";

fn duplicate_inner() -> (SideBoard, SideBoard) {
    let old = load(Side::Old, &[("inner.gbr", gerber(INNER2, 0))]);
    let new = load(
        Side::New,
        &[
            ("inner_a.gbr", gerber(INNER2, 0)),
            ("inner_b.gbr", gerber(INNER2, 1000)),
        ],
    );
    (old, new)
}

#[test]
fn identical_packages_pair_by_identity() {
    let old = load_side(
        Side::Old,
        &[fixture("generated/packages/kicad-style.zip")],
        &[],
    )
    .expect("load zip");
    let new = load_side(Side::New, &[fixture("generated/packages/kicad-style")], &[])
        .expect("load directory");
    let pairing = pair(&old, &new, &[]);

    assert_eq!(old.board.layers.len(), 8);
    assert_eq!(pairing.pairs.len(), old.board.layers.len());
    assert!(pairing.diagnostics.is_empty(), "{:#?}", pairing.diagnostics);
    assert!(
        pairing.board_changes.is_empty(),
        "{:#?}",
        pairing.board_changes
    );
    for p in &pairing.pairs {
        assert_eq!(p.status, PairStatus::Paired, "{p:#?}");
        assert_eq!(p.basis, Some(PairBasis::Identity), "{p:#?}");
        assert!(p.changes.is_empty(), "{p:#?}");
        // 同名文件成对：path 不同（zip 成员 vs 目录），按身份配上
        let (Some(o), Some(n)) = paths(&old, &new, p) else {
            panic!("paired layer without both sides: {p:#?}");
        };
        assert_ne!(o, n);
        assert_eq!(o.rsplit('/').next(), n.rsplit('/').next(), "{o} vs {n}");
    }
    let drills: Vec<&PairKey> = pairing
        .pairs
        .iter()
        .map(|p| &p.key)
        .filter(|k| k.role == Some(LayerRole::Drill))
        .collect();
    assert_eq!(drills.len(), 2);
    let platings: Vec<Option<Plating>> = drills.iter().map(|k| k.plating).collect();
    assert!(platings.contains(&Some(Plating::Plated)), "{drills:?}");
    assert!(platings.contains(&Some(Plating::NonPlated)), "{drills:?}");
}

#[test]
fn renamed_files_pair_by_x2_identity() {
    let top = "Copper,L1,Top";
    let old = load(Side::Old, &[("top.gbr", gerber(top, 0))]);
    let new = load(Side::New, &[("F_Cu_v2.gbr", gerber(top, 0))]);
    let pairing = pair(&old, &new, &[]);

    assert_eq!(pairing.pairs.len(), 1);
    let p = &pairing.pairs[0];
    assert_eq!(paths(&old, &new, p), (Some("top.gbr"), Some("F_Cu_v2.gbr")));
    assert_eq!(p.status, PairStatus::Paired);
    assert_eq!(p.basis, Some(PairBasis::Identity));
    assert_eq!(
        p.key,
        PairKey {
            role: Some(LayerRole::CopperTop),
            copper_index: Some(1),
            ..PairKey::default()
        }
    );
    assert!(p.changes.is_empty(), "{p:#?}");
    assert!(pairing.diagnostics.is_empty());
}

#[test]
fn duplicate_key_is_blocked() {
    let (old, new) = duplicate_inner();
    let pairing = pair(&old, &new, &[]);

    assert_eq!(pairing.diagnostics.len(), 1, "{:#?}", pairing.diagnostics);
    let d = &pairing.diagnostics[0];
    assert_eq!(d.code.as_str(), "diff_layer_pairing_ambiguous");
    assert_eq!(d.chosen, None);
    assert_eq!(d.spans[0].path, "new:inner_a.gbr");
    assert_eq!(d.spans[0].byte_start, 0);
    assert_eq!(d.candidates.len(), 2);
    assert_eq!(
        d.candidates[0].interpretation,
        [("new", "new:inner_a.gbr"), ("old", "old:inner.gbr")]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    );
    assert!(d.candidates.iter().all(|c| !c.recommended));
    assert_eq!(d.resolve_with.len(), 2);
    assert_eq!(
        d.resolve_with[0].cli,
        "--pair old:inner.gbr=new:inner_a.gbr"
    );
    assert_eq!(
        d.resolve_with[1].cli,
        "--pair old:inner.gbr=new:inner_b.gbr"
    );
    assert_eq!(
        serde_json::to_value(&d.resolve_with[0].mcp).unwrap(),
        json!({"pair": ["old:inner.gbr=new:inner_a.gbr"]})
    );
    assert_eq!(
        d.affected_outputs,
        [
            "layer:old:inner.gbr/pair",
            "layer:new:inner_a.gbr/pair",
            "layer:new:inner_b.gbr/pair"
        ]
    );
    for path in ["old:inner.gbr", "new:inner_a.gbr", "new:inner_b.gbr"] {
        assert!(d.message.contains(path), "{}", d.message);
    }

    assert_eq!(statuses(&pairing), [PairStatus::Blocked; 3]);
    let blocked: Vec<(Option<&str>, Option<&str>)> =
        pairing.pairs.iter().map(|p| paths(&old, &new, p)).collect();
    assert_eq!(
        blocked,
        [
            (Some("inner.gbr"), None),
            (None, Some("inner_a.gbr")),
            (None, Some("inner_b.gbr"))
        ]
    );
    for p in &pairing.pairs {
        assert_eq!(p.basis, None);
        assert_eq!(p.confidence, None);
        assert!(p.blocked_by.is_empty());
        assert_eq!(p.key.copper_index, Some(2));
    }
}

#[test]
fn user_pair_resolves() {
    let (old, new) = duplicate_inner();
    let pairing = pair(&old, &new, &[("inner.gbr", "inner_a.gbr")]);

    assert!(pairing.diagnostics.is_empty(), "{:#?}", pairing.diagnostics);
    assert_eq!(pairing.pairs.len(), 2);
    let p = find(&pairing, &old, &new, "inner.gbr", "inner_a.gbr");
    assert_eq!(p.status, PairStatus::Paired);
    assert_eq!(p.basis, Some(PairBasis::UserPair));
    assert_eq!(p.confidence, Some(Confidence::High));
    let added = pairing
        .pairs
        .iter()
        .find(|p| p.status == PairStatus::Added)
        .expect("inner_b is added");
    assert_eq!(paths(&old, &new, added), (None, Some("inner_b.gbr")));
}

#[test]
fn user_pair_unknown_path() {
    let (old, new) = duplicate_inner();
    let err = pair_layers(
        &old,
        &new,
        &[("nope.gbr".to_owned(), "inner_a.gbr".to_owned())],
    )
    .expect_err("unknown old path");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(
        err.message,
        "pair path 'old:nope.gbr' is not a layer of the old revision"
    );
    let err = pair_layers(
        &old,
        &new,
        &[("inner.gbr".to_owned(), "nope.gbr".to_owned())],
    )
    .expect_err("unknown new path");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(
        err.message,
        "pair path 'new:nope.gbr' is not a layer of the new revision"
    );
}

#[test]
fn user_pair_reused() {
    let (old, new) = duplicate_inner();
    let pairs = [
        ("inner.gbr".to_owned(), "inner_a.gbr".to_owned()),
        ("inner.gbr".to_owned(), "inner_b.gbr".to_owned()),
    ];
    let err = pair_layers(&old, &new, &pairs).expect_err("old path used twice");
    assert_eq!(err.code, ErrorCode::InvalidArgs);
    assert_eq!(
        err.message,
        "pair path 'old:inner.gbr' is used by more than one --pair"
    );
}

#[test]
fn added_and_removed() {
    let top = ("top.gbr", gerber("Copper,L1,Top", 0));
    let edge = ("edge.gbr", gerber("Profile,NP", 0));
    let with_edge = [top.clone(), edge];
    let without_edge = [top];

    let old = load(Side::Old, &with_edge);
    let new = load(Side::New, &without_edge);
    let pairing = pair(&old, &new, &[]);
    assert_eq!(
        statuses(&pairing),
        [PairStatus::Paired, PairStatus::Removed]
    );
    let removed = &pairing.pairs[1];
    assert_eq!(paths(&old, &new, removed), (Some("edge.gbr"), None));
    assert_eq!(removed.key.role, Some(LayerRole::Profile));
    assert_eq!((removed.basis, removed.confidence), (None, None));

    let old = load(Side::Old, &without_edge);
    let new = load(Side::New, &with_edge);
    let pairing = pair(&old, &new, &[]);
    let added: Vec<&LayerPair> = pairing
        .pairs
        .iter()
        .filter(|p| p.status == PairStatus::Added)
        .collect();
    assert_eq!(added.len(), 1, "{pairing:#?}");
    assert_eq!(paths(&old, &new, added[0]), (None, Some("edge.gbr")));
    assert!(pairing.diagnostics.is_empty());
}

#[test]
fn copper_index_change_by_role_fallback() {
    let old = load(Side::Old, &[("inner.gbr", gerber(INNER2, 0))]);
    let new = load(Side::New, &[("inner.gbr", gerber("Copper,L3,Inr", 0))]);
    let pairing = pair(&old, &new, &[]);

    assert_eq!(pairing.pairs.len(), 1);
    let p = &pairing.pairs[0];
    assert_eq!(p.status, PairStatus::Paired);
    assert_eq!(p.basis, Some(PairBasis::Role));
    assert_eq!(p.confidence, Some(Confidence::Low));
    assert_eq!(
        p.changes,
        [Change {
            field: "copper_index".to_owned(),
            old: json!(2),
            new: json!(3),
        }]
    );
    assert_eq!(
        serde_json::to_value(&p.changes).unwrap(),
        json!([{"field": "copper_index", "old": 2, "new": 3}])
    );
    assert!(pairing.diagnostics.is_empty());
}

#[test]
fn conflicted_identity_downgrades() {
    let top = "Copper,L1,Top";
    let old = load(Side::Old, &[("board-F_Cu.gbr", gerber(top, 0))]);
    // X2 声明顶层，KiCad 文件名规则给出底层：identity.conflicted
    let new = load(Side::New, &[("board-B_Cu.gbr", gerber(top, 0))]);
    let (o, n) = (&old.board.layers[0].identity, &new.board.layers[0].identity);
    assert!(!o.conflicted);
    assert!(n.conflicted, "{n:#?}");
    assert_eq!(
        (o.confidence, n.confidence),
        (Confidence::High, Confidence::High)
    );

    let pairing = pair(&old, &new, &[]);
    assert_eq!(pairing.pairs.len(), 1);
    let p = &pairing.pairs[0];
    assert_eq!(p.basis, Some(PairBasis::Identity));
    assert_eq!(p.confidence, Some(Confidence::Medium));
}

#[test]
fn component_layers_pair_by_side() {
    let top = || gerber("Component,L1,Top", 0);
    let bot = || gerber("Component,L2,Bot", 0);
    let old = load(
        Side::Old,
        &[("comp_top.gbr", top()), ("comp_bot.gbr", bot())],
    );
    let new = load(
        Side::New,
        &[("comp_top_v2.gbr", top()), ("comp_bot_v2.gbr", bot())],
    );
    let pairing = pair(&old, &new, &[]);

    assert_eq!(statuses(&pairing), [PairStatus::Paired; 2]);
    for (o, n, function) in [
        ("comp_top.gbr", "comp_top_v2.gbr", "Component,L1,Top"),
        ("comp_bot.gbr", "comp_bot_v2.gbr", "Component,L2,Bot"),
    ] {
        let p = find(&pairing, &old, &new, o, n);
        assert_eq!(p.basis, Some(PairBasis::Identity));
        assert_eq!(
            p.key,
            PairKey {
                role: Some(LayerRole::Other),
                function: Some(function.to_owned()),
                ..PairKey::default()
            }
        );
    }
    assert!(pairing.diagnostics.is_empty());
}

#[test]
fn drill_layers_pair_by_plating_and_span() {
    let old = load(
        Side::Old,
        &[
            ("pth.drl", excellon("Plated,1,2,PTH")),
            ("npth.drl", excellon("NonPlated,1,2,NPTH")),
        ],
    );
    let new = load(
        Side::New,
        &[
            ("plated.drl", excellon("Plated,1,2,PTH")),
            ("nonplated.drl", excellon("NonPlated,1,2,NPTH")),
        ],
    );
    let pairing = pair(&old, &new, &[]);

    assert_eq!(statuses(&pairing), [PairStatus::Paired; 2]);
    for (o, n, plating) in [
        ("pth.drl", "plated.drl", Plating::Plated),
        ("npth.drl", "nonplated.drl", Plating::NonPlated),
    ] {
        let p = find(&pairing, &old, &new, o, n);
        assert_eq!(p.basis, Some(PairBasis::Identity));
        assert_eq!(
            p.key,
            PairKey {
                role: Some(LayerRole::Drill),
                plating: Some(plating),
                span: Some((1, 2)),
                ..PairKey::default()
            }
        );
    }
    assert!(pairing.diagnostics.is_empty());
}

#[test]
fn job_changes() {
    let top = || ("top.gbr", gerber("Copper,L1,Top", 0));
    let old = load(Side::Old, &[top(), ("board.gbrjob", job("1.6"))]);
    let new = load(Side::New, &[top(), ("board.gbrjob", job("1.0"))]);
    let pairing = pair(&old, &new, &[]);

    assert_eq!(
        pairing.board_changes,
        [Change {
            field: "job/board_thickness".to_owned(),
            old: json!(1_600_000),
            new: json!(1_000_000),
        }]
    );
    assert_eq!(statuses(&pairing), [PairStatus::Paired]);
}

#[test]
fn pairing_is_deterministic() {
    let (old, new) = duplicate_inner();
    let first = pair(&old, &new, &[]);
    let second = pair(&old, &new, &[]);
    let (old2, new2) = duplicate_inner();
    let third = pair(&old2, &new2, &[]);
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    assert_eq!(format!("{first:?}"), format!("{third:?}"));
}
