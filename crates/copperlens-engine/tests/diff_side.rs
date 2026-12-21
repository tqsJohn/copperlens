//! diff 两侧加载集成测试：侧前缀改写（span / affected_outputs / resolve_with）、(侧, 原 id) → 合并后
//! id 的映射、每侧一个包级 WorkMeter、加载错误标明侧。所有者：TASK-006

use std::collections::BTreeSet;
use std::path::PathBuf;

use copperlens_engine::diff::side::{load_side, merge_side_diagnostics, Side, SideBoard};
use copperlens_geom::expand::PACKAGE_WEIGHT_MAX;
use copperlens_model::board::LayerContent;
use copperlens_model::diag::{DiagId, Diagnostic};
use copperlens_model::error::ErrorCode;
use copperlens_model::result::ResultValue;
use copperlens_model::source::{FileOverride, Source};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn headless() -> Vec<PathBuf> {
    vec![fixture("handwritten/negative/excellon-headless.drl")]
}

const UNDECLARED: &str = "excellon_format_undeclared";

fn side(side: Side, overrides: &[FileOverride]) -> SideBoard {
    load_side(side, &headless(), overrides).expect("load_side succeeds")
}

fn find<'a>(diags: &'a [Diagnostic], id: &str) -> &'a Diagnostic {
    diags
        .iter()
        .find(|d| d.id.0 == id)
        .unwrap_or_else(|| panic!("no diagnostic {id}: {diags:#?}"))
}

#[test]
fn side_diagnostics_are_prefixed() {
    let (old, new) = (side(Side::Old, &[]), side(Side::New, &[]));
    let (merged, _) = merge_side_diagnostics(&old, &new);
    let d = find(
        &merged,
        "excellon_format_undeclared@old:excellon-headless.drl:12",
    );
    find(
        &merged,
        "excellon_format_undeclared@new:excellon-headless.drl:12",
    );
    assert_eq!(d.spans[0].path, "old:excellon-headless.drl");
    assert!(
        d.affected_outputs
            .iter()
            .any(|o| o == "file:old:excellon-headless.drl/format"),
        "{:?}",
        d.affected_outputs
    );
    let first = &d.resolve_with[0];
    assert_eq!(
        first.cli,
        "--excellon-format old:excellon-headless.drl=inch,tz,2:4"
    );
    assert_eq!(
        serde_json::to_value(&first.mcp).unwrap(),
        serde_json::json!({"excellon_format": ["old:excellon-headless.drl=inch,tz,2:4"]})
    );
    // message 原文不改写（已知限制 ISS-20261220-021）
    let original = old
        .diagnostics
        .iter()
        .find(|o| o.code == d.code)
        .expect("old side has the diagnostic");
    assert_eq!(d.message, original.message);
    // 两侧原样保留 load_board 的诊断（path 不带前缀）
    assert_eq!(original.spans[0].path, "excellon-headless.drl");
    let ids: BTreeSet<&DiagId> = merged.iter().map(|d| &d.id).collect();
    assert_eq!(ids.len(), merged.len(), "ids are unique");
    assert_eq!(merged.len(), old.diagnostics.len() + new.diagnostics.len());
}

#[test]
fn side_override_applies_to_one_side() {
    let fix = FileOverride {
        file: "excellon-headless.drl".to_owned(),
        arg: "excellon_format".to_owned(),
        value: "inch,tz,2:4".to_owned(),
    };
    let (old, new) = (side(Side::Old, &[fix]), side(Side::New, &[]));
    let (merged, _) = merge_side_diagnostics(&old, &new);
    // 覆盖后诊断仍保留（chosen 为 user_override），但不再阻断：只剩 new 侧阻断
    let blocking: Vec<&str> = merged
        .iter()
        .filter(|d| d.code.as_str() == UNDECLARED && !d.affected_outputs.is_empty())
        .map(|d| d.id.0.as_str())
        .collect();
    assert_eq!(
        blocking,
        ["excellon_format_undeclared@new:excellon-headless.drl:12"]
    );
    let resolved = find(
        &merged,
        "excellon_format_undeclared@old:excellon-headless.drl:12",
    );
    assert_eq!(
        resolved.chosen.as_ref().map(|c| c.source),
        Some(Source::UserOverride)
    );
}

#[test]
fn id_map_covers_board_blocked_ids() {
    let (old, new) = (side(Side::Old, &[]), side(Side::New, &[]));
    let (merged, map) = merge_side_diagnostics(&old, &new);
    let LayerContent::Drill(doc) = &new.board.layers[0].content else {
        panic!("not a drill layer")
    };
    let ResultValue::Blocked(ids) = &doc.hits else {
        panic!("hits are not blocked: {:?}", doc.hits)
    };
    assert!(!ids.is_empty());
    let mapped = map.map(Side::New, ids);
    assert_eq!(mapped.len(), ids.len());
    let merged_ids: BTreeSet<&DiagId> = merged.iter().map(|d| &d.id).collect();
    for id in &mapped {
        assert!(merged_ids.contains(id), "{id:?} not in merged diagnostics");
        assert!(id.0.contains("@new:"), "{id:?}");
    }
    for (id, final_id) in ids.iter().zip(&mapped) {
        assert_eq!(map.get(Side::New, id), Some(final_id));
    }
}

#[test]
fn each_side_has_its_own_package_meter() {
    let (old, new) = (side(Side::Old, &[]), side(Side::New, &[]));
    for board in [&old, &new] {
        assert_eq!(board.meter.limit(), PACKAGE_WEIGHT_MAX);
        assert_eq!(board.meter.used(), 0);
    }
    assert_eq!((old.side, new.side), (Side::Old, Side::New));
}

#[test]
fn load_error_names_the_side() {
    let err =
        load_side(Side::Old, &[PathBuf::from("nope.zip")], &[]).expect_err("missing input fails");
    assert_eq!(err.code, ErrorCode::InputNotFound);
    assert!(err.message.starts_with("old revision: "), "{}", err.message);
}
