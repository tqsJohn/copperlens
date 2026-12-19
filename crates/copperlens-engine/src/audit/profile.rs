//! audit profile：解析、内置厂商 profile 与规则匹配。所有者：TASK-005
//!
//! profile 是“检查 × 选择器条件 → 阈值”的规则表（`profile_schema` 1）：
//!
//! ```json
//! { "profile_schema": 1, "id": "jlcpcb", "name": "…",
//!   "sources": [{"ref": "J1", "url": "https://…", "fetched": "2026-12-19"}],
//!   "params": {"pth_drill_allowance": {"min": "…", "max": "…", "source": {"ref": "J1", "snippet": "…"}}},
//!   "rules": [{"check": "copper_spacing", "when": {"copper_weight": "1oz", "layer_count": "1-2"},
//!              "threshold": "0.10mm", "comparator": "min_inclusive", "severity": "error",
//!              "enabled": true, "source": {"ref": "J1", "snippet": "…"}}] }
//! ```
//!
//! - 每一层对象都拒绝未知键（deny unknown fields），错误文案以 JSON 指针开头，如
//!   `/rules/3/threshold: invalid threshold '0.1in': …`；JSON 语法错误带 line / column；
//! - when 的键：copper_weight、layer_count（"n" | "a-b" | "a+"，1 ≤ a ≤ b ≤ 64）、layer_position、
//!   mask_color、edge_type、hole_class；值为单个字符串或非空数组；
//! - 规范化 when = 键按固定顺序、值排序去重；同一文件内 (check, 规范化 when) 唯一；
//! - severity 缺省按检查确定：acid_trap 与 silk_over_pad 为 warning 且不得写 "error"，其余为 error；
//! - 内置档位（include_str! 嵌入，与用户文件同一解析器）每条规则必须引用 sources 中的出处并带非空
//!   snippet；只含已核实项，未写的组合在匹配时得到“缺失阈值”候选（judge → threshold_not_provided）。
//!
//! 规则匹配（[`Profile::thresholds`]）：查询中未知、但被该检查任一规则引用的选择器按取值域展开，
//! 每个组合收集匹配规则，全部候选交 judge 做集合比较；不取最严。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::de::{Deserializer as _, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use copperlens_spec::envelope::CommandError;
use copperlens_spec::request::{
    AuditCheck, AuditParams, CopperWeight, EdgeType, MaskColor, ProfileId,
};

use super::context::{HoleClass, LayerPosition, Selectors};
use super::judge::{
    parse_threshold, Comparator, Rational, RuleSeverity, Threshold, ThresholdCandidate,
    ThresholdSet, Unit, RULE_OVERLAP,
};

/// 支持的 profile_schema。
const PROFILE_SCHEMA: u64 = 1;
/// layer_count 选择器的上限。
const MAX_LAYER_COUNT: u32 = 64;

const ROOT_FIELDS: &[&str] = &["profile_schema", "id", "name", "sources", "params", "rules"];
const SOURCES_FIELDS: &[&str] = &["ref", "url", "fetched"];
const PARAMS_FIELDS: &[&str] = &["pth_drill_allowance"];
const ALLOWANCE_FIELDS: &[&str] = &["min", "max", "source"];
const RULE_FIELDS: &[&str] = &[
    "check",
    "when",
    "threshold",
    "comparator",
    "severity",
    "enabled",
    "source",
];
const SOURCE_FIELDS: &[&str] = &["ref", "snippet"];
const WHEN_FIELDS: &[&str] = &[
    "copper_weight",
    "layer_count",
    "layer_position",
    "mask_color",
    "edge_type",
    "hole_class",
];

const LAYER_POSITIONS: [(LayerPosition, &str); 2] = [
    (LayerPosition::Outer, "outer"),
    (LayerPosition::Inner, "inner"),
];
const HOLE_CLASSES: [(HoleClass, &str); 3] = [
    (HoleClass::Via, "via"),
    (HoleClass::Pth, "pth"),
    (HoleClass::Npth, "npth"),
];
/// 6 个检查都是距离 / 角度下限类规则，只接受下限比较（半径外实体的批量判定以此为前提）。
const COMPARATORS: [(Comparator, &str); 2] = [
    (Comparator::MinInclusive, "min_inclusive"),
    (Comparator::MinExclusive, "min_exclusive"),
];
/// acid_trap 阈值上限（µdeg）：拐角内角不超过 180deg。
const ACID_THRESHOLD_MAX_UDEG: i64 = 180_000_000;

/// 解析并合并后的 profile。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    /// 内置基线（`--profile`）。
    pub base: Option<ProfileId>,
    /// 用户文件（`--profile-file`）。
    pub overlay: Option<OverlayInfo>,
    pub sources: Vec<SourceRef>,
    /// 内置档位均为 None。
    pub pth_drill_allowance: Option<Allowance>,
    rules: Vec<Rule>,
}

/// 用户 profile 文件；file 只存 basename（不回显目录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayInfo {
    pub file: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    pub r#ref: String,
    pub url: String,
    pub fetched: String,
}

/// PTH 成品孔径到钻孔孔径的允许增量 [min, max]（长度）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowance {
    pub min: Threshold,
    pub max: Threshold,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    check: AuditCheck,
    when: When,
    threshold: Threshold,
    comparator: Comparator,
    severity: RuleSeverity,
    /// false：合并后删除（用于在 overlay 中删掉基线规则）。
    enabled: bool,
    /// `"<profile id>/rules/<i>"`。
    rule_ref: String,
    source_ref: Option<String>,
}

impl Rule {
    fn candidate(&self) -> ThresholdCandidate {
        ThresholdCandidate {
            threshold: Some(self.threshold.clone()),
            comparator: self.comparator,
            severity: self.severity,
            rule: Some(self.rule_ref.clone()),
            source: self.source_ref.clone(),
        }
    }
}

/// layer_count 区间 [lo, hi]；hi 为 None 表示 "a+"。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct LayerRange {
    lo: u32,
    hi: Option<u32>,
}

impl LayerRange {
    fn contains(self, n: u32) -> bool {
        n >= self.lo && self.hi.is_none_or(|hi| n <= hi)
    }

    /// 区间端点中最大的有限值。
    fn max_bound(self) -> u32 {
        self.hi.unwrap_or(self.lo)
    }
}

/// 规范化的 when：每个选择器的取值排序去重，空表示不限。
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct When {
    copper_weight: Vec<CopperWeight>,
    layer_count: Vec<LayerRange>,
    layer_position: Vec<LayerPosition>,
    mask_color: Vec<MaskColor>,
    edge_type: Vec<EdgeType>,
    hole_class: Vec<HoleClass>,
}

impl When {
    fn matches(&self, s: &Selectors) -> bool {
        fn one<T: Copy + PartialEq>(allowed: &[T], value: Option<T>) -> bool {
            allowed.is_empty() || value.is_some_and(|v| allowed.contains(&v))
        }
        let layer_count = self.layer_count.is_empty()
            || s.layer_count
                .is_some_and(|n| self.layer_count.iter().any(|r| r.contains(n)));
        one(&self.copper_weight, s.copper_weight)
            && layer_count
            && one(&self.layer_position, s.layer_position)
            && one(&self.mask_color, s.mask_color)
            && one(&self.edge_type, s.edge_type)
            && one(&self.hole_class, s.hole_class)
    }
}

/// 未知选择器展开后的全部组合与展开原因。
struct Expansion {
    combos: Vec<Selectors>,
    ambiguity: Vec<&'static str>,
}

impl Expansion {
    /// expand 为真时，把每个组合按 domain 展开（set 写入取值），并记下 reason。
    fn expand<T: Copy>(
        &mut self,
        expand: bool,
        reason: &'static str,
        domain: &[T],
        set: fn(&mut Selectors, T),
    ) {
        if !expand {
            return;
        }
        self.combos = self
            .combos
            .iter()
            .flat_map(|combo| {
                domain.iter().map(move |&v| {
                    let mut c = *combo;
                    set(&mut c, v);
                    c
                })
            })
            .collect();
        self.ambiguity.push(reason);
    }
}

impl Profile {
    /// 是否有该检查的（启用的）规则。
    pub fn has_rules(&self, check: AuditCheck) -> bool {
        self.rules_for(check).next().is_some()
    }

    /// 该检查在选择器 sel 下的全部候选阈值：
    ///
    /// - sel 中为 None 且被该检查任一规则 when 引用的选择器按取值域展开（layer_count 的域为
    ///   1..=最大边界 + 1，hole_class 为 {via, pth, npth}），并在 ambiguity 加 `<selector>_undeclared`；
    /// - 每个组合：没有匹配规则 → 一个 threshold 为 None 的候选；≥ 2 条 → 全部加入并加 `rule_overlap`；
    /// - 候选按 rule_ref 去重、按字节序排序（缺失阈值的候选 rule 为 None，排在最前）；
    /// - 不取最严：集合比较由 judge 完成。
    pub fn thresholds(&self, check: AuditCheck, sel: &Selectors) -> ThresholdSet {
        let rules: Vec<&Rule> = self.rules_for(check).collect();
        let referenced = |f: fn(&When) -> bool| rules.iter().any(|r| f(&r.when));
        let max_layers = rules
            .iter()
            .flat_map(|r| r.when.layer_count.iter().map(|range| range.max_bound()))
            .max()
            .unwrap_or(0);
        let layer_counts: Vec<u32> = (1..=max_layers.saturating_add(1)).collect();

        let mut x = Expansion {
            combos: vec![*sel],
            ambiguity: Vec::new(),
        };
        x.expand(
            sel.copper_weight.is_none() && referenced(|w| !w.copper_weight.is_empty()),
            "copper_weight_undeclared",
            &CopperWeight::ALL,
            |s, v| s.copper_weight = Some(v),
        );
        x.expand(
            sel.layer_count.is_none() && referenced(|w| !w.layer_count.is_empty()),
            "layer_count_undeclared",
            &layer_counts,
            |s, v| s.layer_count = Some(v),
        );
        x.expand(
            sel.layer_position.is_none() && referenced(|w| !w.layer_position.is_empty()),
            "layer_position_undeclared",
            &LAYER_POSITIONS.map(|(p, _)| p),
            |s, v| s.layer_position = Some(v),
        );
        x.expand(
            sel.mask_color.is_none() && referenced(|w| !w.mask_color.is_empty()),
            "mask_color_undeclared",
            &MaskColor::ALL,
            |s, v| s.mask_color = Some(v),
        );
        x.expand(
            sel.edge_type.is_none() && referenced(|w| !w.edge_type.is_empty()),
            "edge_type_undeclared",
            &EdgeType::ALL,
            |s, v| s.edge_type = Some(v),
        );
        x.expand(
            sel.hole_class.is_none() && referenced(|w| !w.hole_class.is_empty()),
            "hole_class_undeclared",
            &HOLE_CLASSES.map(|(c, _)| c),
            |s, v| s.hole_class = Some(v),
        );

        let mut candidates: BTreeMap<Option<String>, ThresholdCandidate> = BTreeMap::new();
        let mut ambiguity = x.ambiguity;
        for combo in &x.combos {
            let matched: Vec<&&Rule> = rules.iter().filter(|r| r.when.matches(combo)).collect();
            if matched.is_empty() {
                candidates
                    .entry(None)
                    .or_insert_with(|| ThresholdCandidate {
                        threshold: None,
                        comparator: Comparator::MinInclusive,
                        severity: default_severity(check),
                        rule: None,
                        source: None,
                    });
            }
            if matched.len() >= 2 {
                ambiguity.push(RULE_OVERLAP);
            }
            for rule in matched {
                candidates
                    .entry(Some(rule.rule_ref.clone()))
                    .or_insert_with(|| rule.candidate());
            }
        }
        ambiguity.sort_unstable();
        ambiguity.dedup();
        ThresholdSet {
            candidates: candidates.into_values().collect(),
            ambiguity,
        }
    }

    fn rules_for(&self, check: AuditCheck) -> impl Iterator<Item = &Rule> {
        self.rules
            .iter()
            .filter(move |r| r.check == check && r.enabled)
    }
}

/// 内置档位。数据文件解析失败即 panic（由单元测试守护）。
pub fn builtin(id: ProfileId) -> Profile {
    let text = match id {
        ProfileId::Jlcpcb => include_str!("profiles/jlcpcb.json"),
        ProfileId::Pcbway => include_str!("profiles/pcbway.json"),
        ProfileId::Oshpark => include_str!("profiles/oshpark.json"),
    };
    let mut profile =
        parse(text, true).unwrap_or_else(|e| panic!("built-in profile {}: {e}", id.as_str()));
    profile.base = Some(id);
    profile
}

/// `--profile` / `--profile-file` → profile：
///
/// - 只给 profile：内置档位；
/// - 只给 profile_file：该文件就是完整 profile；
/// - 两者都给：按 (check, 规范化 when) 整条替换基线同键规则，其余追加；
///
/// 最后删除 enabled = false 的规则。文件读取 / 解析失败 → invalid_args
/// `profile_file <basename>: <原因>`（只回显 basename）。
pub fn resolve(params: &AuditParams) -> Result<Profile, CommandError> {
    let overlay = params
        .profile_file
        .as_deref()
        .map(read_profile_file)
        .transpose()?;
    let mut profile = match (params.profile, overlay) {
        (Some(id), Some((file, overlay))) => merge(builtin(id), overlay, &file)?,
        (Some(id), None) => builtin(id),
        (None, Some((file, overlay))) => Profile {
            overlay: Some(OverlayInfo {
                file,
                id: overlay.id.clone(),
            }),
            ..overlay
        },
        (None, None) => {
            return Err(CommandError::invalid_args(
                "one of the arguments 'profile' or 'profile_file' is required",
            ))
        }
    };
    profile.rules.retain(|r| r.enabled);
    Ok(profile)
}

/// 读取并解析用户 profile 文件，返回 (basename, profile)。
fn read_profile_file(path: &Path) -> Result<(String, Profile), CommandError> {
    let file = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let fail =
        |reason: String| CommandError::invalid_args(format!("profile_file {file}: {reason}"));
    let text = std::fs::read_to_string(path).map_err(|e| fail(e.to_string()))?;
    let profile = parse(&text, false).map_err(fail)?;
    Ok((file, profile))
}

/// 基线 + overlay：同键规则整条替换，其余追加；sources 追加（同 ref 必须完全相同）。
fn merge(mut base: Profile, overlay: Profile, file: &str) -> Result<Profile, CommandError> {
    for (j, source) in overlay.sources.iter().enumerate() {
        match base.sources.iter().find(|s| s.r#ref == source.r#ref) {
            None => base.sources.push(source.clone()),
            Some(existing) if existing == source => {}
            Some(_) => {
                return Err(CommandError::invalid_args(format!(
                    "profile_file {file}: /sources/{j}/ref: source '{}' is already defined \
                     differently by built-in profile {}",
                    source.r#ref, base.id
                )))
            }
        }
    }
    for rule in overlay.rules {
        let slot = base
            .rules
            .iter_mut()
            .find(|r| r.check == rule.check && r.when == rule.when);
        match slot {
            Some(slot) => *slot = rule,
            None => base.rules.push(rule),
        }
    }
    if overlay.pth_drill_allowance.is_some() {
        base.pth_drill_allowance = overlay.pth_drill_allowance;
    }
    base.overlay = Some(OverlayInfo {
        file: file.to_owned(),
        id: overlay.id,
    });
    Ok(base)
}

/// 解析一个 profile 文本；builtin 为真时要求每个数值都有出处（sources 中的 ref + 非空 snippet）。
/// 错误文案以 JSON 指针开头；JSON 语法错误带 line / column。
pub fn parse(text: &str, builtin: bool) -> Result<Profile, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    reject_duplicate_keys(text)?;
    if !root.is_object() {
        return Err("invalid profile: the top level must be a JSON object".to_owned());
    }
    let obj = Obj::new(&root, "", ROOT_FIELDS)?;
    let schema = obj.required("profile_schema")?;
    if schema.as_u64() != Some(PROFILE_SCHEMA) {
        return Err(at(
            &obj.ptr("profile_schema"),
            &format!("unsupported profile_schema {schema}; expected {PROFILE_SCHEMA}"),
        ));
    }
    let id = obj.required_string("id")?;
    if !valid_id(id) {
        return Err(at(
            &obj.ptr("id"),
            &format!("invalid id '{id}'; expected 1 to 32 characters from a-z, 0-9, '_' and '-'"),
        ));
    }
    obj.required_string("name")?;
    let sources = match obj.get("sources") {
        Some(value) => parse_sources(value, &obj.ptr("sources"))?,
        None => Vec::new(),
    };
    let pth_drill_allowance = match obj.get("params") {
        Some(value) => parse_params(value, &obj.ptr("params"), &sources, builtin)?,
        None => None,
    };
    let rules_ptr = obj.ptr("rules");
    let items = obj
        .required("rules")?
        .as_array()
        .ok_or_else(|| at(&rules_ptr, "expected an array"))?;
    let mut rules: Vec<Rule> = Vec::with_capacity(items.len());
    let mut keys: BTreeMap<(AuditCheck, When), usize> = BTreeMap::new();
    for (i, item) in items.iter().enumerate() {
        let ptr = format!("{rules_ptr}/{i}");
        let rule = parse_rule(item, &ptr, id, &sources, builtin)?;
        if let Some(j) = keys.insert((rule.check, rule.when.clone()), i) {
            return Err(at(
                &ptr,
                &format!("duplicate rule: same check and when as {rules_ptr}/{j}"),
            ));
        }
        rules.push(rule);
    }
    Ok(Profile {
        id: id.to_owned(),
        base: None,
        overlay: None,
        sources,
        pth_drill_allowance,
        rules,
    })
}

/// `[a-z0-9_-]{1,32}`。
fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn parse_sources(value: &Value, ptr: &str) -> Result<Vec<SourceRef>, String> {
    let items = value
        .as_array()
        .ok_or_else(|| at(ptr, "expected an array"))?;
    let mut sources: Vec<SourceRef> = Vec::with_capacity(items.len());
    for (j, item) in items.iter().enumerate() {
        let obj = Obj::new(item, &format!("{ptr}/{j}"), SOURCES_FIELDS)?;
        let r = obj.required_string("ref")?;
        if r.is_empty() {
            return Err(at(&obj.ptr("ref"), "must not be empty"));
        }
        if sources.iter().any(|s| s.r#ref == r) {
            return Err(at(&obj.ptr("ref"), &format!("duplicate source ref '{r}'")));
        }
        sources.push(SourceRef {
            r#ref: r.to_owned(),
            url: obj.required_string("url")?.to_owned(),
            fetched: obj.required_string("fetched")?.to_owned(),
        });
    }
    Ok(sources)
}

fn parse_params(
    value: &Value,
    ptr: &str,
    sources: &[SourceRef],
    builtin: bool,
) -> Result<Option<Allowance>, String> {
    let obj = Obj::new(value, ptr, PARAMS_FIELDS)?;
    let Some(value) = obj.get("pth_drill_allowance") else {
        return Ok(None);
    };
    let a = Obj::new(value, &obj.ptr("pth_drill_allowance"), ALLOWANCE_FIELDS)?;
    let min = typed_threshold(&a, "min", Unit::Nm, "pth_drill_allowance")?;
    let max = typed_threshold(&a, "max", Unit::Nm, "pth_drill_allowance")?;
    if min.hi > max.lo {
        return Err(at(&a.ptr("max"), "must not be less than min"));
    }
    parse_source(a.get("source"), &a.ptr("source"), sources, builtin)?;
    Ok(Some(Allowance { min, max }))
}

fn parse_rule(
    value: &Value,
    ptr: &str,
    profile_id: &str,
    sources: &[SourceRef],
    builtin: bool,
) -> Result<Rule, String> {
    let obj = Obj::new(value, ptr, RULE_FIELDS)?;
    let name = obj.required_string("check")?;
    let check = AuditCheck::from_name(name).ok_or_else(|| {
        at(
            &obj.ptr("check"),
            &format!(
                "unknown check '{name}'; expected one of: {}",
                AuditCheck::ALL.map(AuditCheck::as_str).join(", ")
            ),
        )
    })?;
    let when = match obj.get("when") {
        Some(value) => parse_when(value, &obj.ptr("when"))?,
        None => When::default(),
    };
    let threshold = typed_threshold(&obj, "threshold", threshold_unit(check), check.as_str())?;
    let comparator = match obj.string("comparator")? {
        None => Comparator::MinInclusive,
        Some(text) => lookup(&COMPARATORS, text).ok_or_else(|| {
            at(
                &obj.ptr("comparator"),
                &format!(
                    "invalid comparator '{text}'; expected one of: {}",
                    names(&COMPARATORS)
                ),
            )
        })?,
    };
    let acid_max = Rational::from_int(ACID_THRESHOLD_MAX_UDEG);
    if check == AuditCheck::AcidTrap
        && (threshold.hi > acid_max
            || (comparator == Comparator::MinExclusive && threshold.hi >= acid_max))
    {
        return Err(at(
            &obj.ptr("threshold"),
            "acid_trap thresholds must not exceed 180deg (and must be below 180deg with min_exclusive)",
        ));
    }
    let severity = match obj.string("severity")? {
        None => default_severity(check),
        Some("warning") => RuleSeverity::Warning,
        Some("error") if default_severity(check) == RuleSeverity::Warning => {
            return Err(at(
                &obj.ptr("severity"),
                "acid_trap and silk_over_pad are always warning",
            ))
        }
        Some("error") => RuleSeverity::Error,
        Some(text) => {
            return Err(at(
                &obj.ptr("severity"),
                &format!("invalid severity '{text}'; expected error or warning"),
            ))
        }
    };
    let enabled = match obj.get("enabled") {
        None => true,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| at(&obj.ptr("enabled"), "expected true or false"))?,
    };
    let source_ref = parse_source(obj.get("source"), &obj.ptr("source"), sources, builtin)?;
    Ok(Rule {
        check,
        when,
        threshold,
        comparator,
        severity,
        enabled,
        rule_ref: format!("{profile_id}{ptr}"),
        source_ref,
    })
}

/// 规则 / 参数的出处 `{ref, snippet}`；builtin 时必填，ref 必须在 sources 中，snippet 非空。
fn parse_source(
    value: Option<&Value>,
    ptr: &str,
    sources: &[SourceRef],
    builtin: bool,
) -> Result<Option<String>, String> {
    let Some(value) = value else {
        if builtin {
            return Err(at(
                ptr,
                "missing required field: built-in profiles cite a source for every value",
            ));
        }
        return Ok(None);
    };
    let obj = Obj::new(value, ptr, SOURCE_FIELDS)?;
    let r = obj.required_string("ref")?;
    let snippet = obj.string("snippet")?;
    if builtin {
        if !sources.iter().any(|s| s.r#ref == r) {
            return Err(at(
                &obj.ptr("ref"),
                &format!("source '{r}' is not listed in /sources"),
            ));
        }
        if snippet.is_none_or(str::is_empty) {
            return Err(at(
                &obj.ptr("snippet"),
                "built-in profiles require a non-empty snippet",
            ));
        }
    }
    Ok(Some(r.to_owned()))
}

fn parse_when(value: &Value, ptr: &str) -> Result<When, String> {
    let obj = Obj::new(value, ptr, WHEN_FIELDS)?;
    Ok(When {
        copper_weight: obj.selector("copper_weight", CopperWeight::from_name)?,
        layer_count: obj.selector("layer_count", parse_layer_range)?,
        layer_position: obj.selector("layer_position", |s| lookup(&LAYER_POSITIONS, s))?,
        mask_color: obj.selector("mask_color", MaskColor::from_name)?,
        edge_type: obj.selector("edge_type", EdgeType::from_name)?,
        hole_class: obj.selector("hole_class", |s| lookup(&HOLE_CLASSES, s))?,
    })
}

/// when 中一个选择器的取值：单个字符串或非空字符串数组；结果排序去重，缺省为空（不限）。
fn selector_values<T: Ord>(
    value: Option<&Value>,
    ptr: &str,
    key: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Vec<T>, String> {
    let one = |text: &str, ptr: &str| {
        parse(text).ok_or_else(|| {
            at(
                ptr,
                &format!("invalid {key} '{text}'; expected {}", selector_domain(key)),
            )
        })
    };
    let mut values = match value {
        None => Vec::new(),
        Some(Value::String(text)) => vec![one(text, ptr)?],
        Some(Value::Array(items)) if !items.is_empty() => {
            let mut values = Vec::with_capacity(items.len());
            for (j, item) in items.iter().enumerate() {
                let item_ptr = format!("{ptr}/{j}");
                let text = item
                    .as_str()
                    .ok_or_else(|| at(&item_ptr, "expected a string"))?;
                values.push(one(text, &item_ptr)?);
            }
            values
        }
        Some(_) => return Err(at(ptr, "expected a string or a non-empty array of strings")),
    };
    values.sort_unstable();
    values.dedup();
    Ok(values)
}

/// 选择器取值域的文字说明（错误文案用）。
fn selector_domain(key: &str) -> String {
    match key {
        "copper_weight" => CopperWeight::ALL.map(CopperWeight::as_str).join(", "),
        "layer_count" => format!("\"n\", \"a-b\" or \"a+\" with 1 <= a <= b <= {MAX_LAYER_COUNT}"),
        "layer_position" => names(&LAYER_POSITIONS),
        "mask_color" => MaskColor::ALL.map(MaskColor::as_str).join(", "),
        "edge_type" => EdgeType::ALL.map(EdgeType::as_str).join(", "),
        _ => names(&HOLE_CLASSES),
    }
}

/// "n" | "a-b" | "a+"，1 ≤ a ≤ b ≤ 64；只接受十进制数字。
fn parse_layer_range(text: &str) -> Option<LayerRange> {
    let count = |t: &str| -> Option<u32> {
        if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        t.parse().ok().filter(|n| (1..=MAX_LAYER_COUNT).contains(n))
    };
    let range = if let Some(lo) = text.strip_suffix('+') {
        LayerRange {
            lo: count(lo)?,
            hi: None,
        }
    } else if let Some((lo, hi)) = text.split_once('-') {
        LayerRange {
            lo: count(lo)?,
            hi: Some(count(hi)?),
        }
    } else {
        let n = count(text)?;
        LayerRange { lo: n, hi: Some(n) }
    };
    range.hi.is_none_or(|hi| range.lo <= hi).then_some(range)
}

/// 读取阈值字段并要求单位：acid_trap 只能 deg，其余只能 mm / mil / um。
fn typed_threshold(obj: &Obj, key: &str, unit: Unit, label: &str) -> Result<Threshold, String> {
    let ptr = obj.ptr(key);
    let threshold = parse_threshold(obj.required_string(key)?).map_err(|e| at(&ptr, &e))?;
    if threshold.unit != unit {
        let expected = match unit {
            Unit::Udeg => "deg",
            Unit::Nm => "mm, mil or um",
        };
        return Err(at(
            &ptr,
            &format!("{label} thresholds must be in {expected}"),
        ));
    }
    Ok(threshold)
}

/// 检查的阈值单位。
fn threshold_unit(check: AuditCheck) -> Unit {
    match check {
        AuditCheck::AcidTrap => Unit::Udeg,
        _ => Unit::Nm,
    }
}

/// 缺省 severity：acid_trap 与 silk_over_pad 固定 warning，其余 error。
fn default_severity(check: AuditCheck) -> RuleSeverity {
    match check {
        AuditCheck::AcidTrap | AuditCheck::SilkOverPad => RuleSeverity::Warning,
        _ => RuleSeverity::Error,
    }
}

fn lookup<T: Copy>(table: &[(T, &str)], text: &str) -> Option<T> {
    table
        .iter()
        .find_map(|&(value, name)| (name == text).then_some(value))
}

fn names<T>(table: &[(T, &str)]) -> String {
    table
        .iter()
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `<pointer>: <message>`。
fn at(ptr: &str, message: &str) -> String {
    format!("{ptr}: {message}")
}

/// 对象 ptr 下键 key 的 JSON 指针（RFC 6901 转义 `~` 与 `/`）。
fn child(ptr: &str, key: &str) -> String {
    format!("{ptr}/{}", key.replace('~', "~0").replace('/', "~1"))
}

/// 重复键扫描：[`Value`] 解析对同一对象内的重复键静默取后者，这里在其后按原文再走一遍结构，
/// 第一处重复报 `<pointer>: duplicate key '<k>'`（指针指向重复键）。
fn reject_duplicate_keys(text: &str) -> Result<(), String> {
    let raw: &RawValue = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    scan_duplicate_keys(raw, "")
}

/// 只对对象 / 数组递归；值一律借为 [`RawValue`]（只截取原文），标量不解析。
fn scan_duplicate_keys(raw: &RawValue, ptr: &str) -> Result<(), String> {
    let text = raw.get();
    match text.trim_start().as_bytes().first() {
        Some(b'{') => {
            let mut de = serde_json::Deserializer::from_str(text);
            let entries = (&mut de)
                .deserialize_map(Entries)
                .map_err(|e| format!("invalid JSON: {e}"))?;
            let mut seen = BTreeSet::new();
            for (key, value) in entries {
                let key_ptr = child(ptr, &key);
                if !seen.insert(key.clone()) {
                    return Err(at(&key_ptr, &format!("duplicate key '{key}'")));
                }
                scan_duplicate_keys(value, &key_ptr)?;
            }
            Ok(())
        }
        Some(b'[') => {
            let items: Vec<&RawValue> =
                serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
            for (i, item) in items.into_iter().enumerate() {
                scan_duplicate_keys(item, &format!("{ptr}/{i}"))?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// 对象的 (键, 原文值) 序列，保留重复键；只接受 JSON 对象。
struct Entries;

impl<'de> Visitor<'de> for Entries {
    type Value = Vec<(String, &'de RawValue)>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while let Some(entry) = map.next_entry::<String, &'de RawValue>()? {
            out.push(entry);
        }
        Ok(out)
    }
}

/// 一个 JSON 对象及其 JSON 指针；构造时拒绝 fields 以外的键。
struct Obj<'a> {
    map: &'a Map<String, Value>,
    ptr: String,
}

impl<'a> Obj<'a> {
    fn new(value: &'a Value, ptr: &str, fields: &[&str]) -> Result<Obj<'a>, String> {
        let map = value
            .as_object()
            .ok_or_else(|| at(ptr, "expected an object"))?;
        if let Some(key) = map.keys().find(|k| !fields.contains(&k.as_str())) {
            return Err(at(
                &child(ptr, key),
                &format!(
                    "unknown field '{key}'; expected one of: {}",
                    fields.join(", ")
                ),
            ));
        }
        Ok(Obj {
            map,
            ptr: ptr.to_owned(),
        })
    }

    fn ptr(&self, key: &str) -> String {
        child(&self.ptr, key)
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.map.get(key)
    }

    fn required(&self, key: &str) -> Result<&'a Value, String> {
        self.get(key)
            .ok_or_else(|| at(&self.ptr(key), "missing required field"))
    }

    fn required_string(&self, key: &str) -> Result<&'a str, String> {
        self.required(key)?
            .as_str()
            .ok_or_else(|| at(&self.ptr(key), "expected a string"))
    }

    fn string(&self, key: &str) -> Result<Option<&'a str>, String> {
        self.get(key)
            .map(|value| {
                value
                    .as_str()
                    .ok_or_else(|| at(&self.ptr(key), "expected a string"))
            })
            .transpose()
    }

    /// when 中选择器 key 的取值（见 [`selector_values`]）。
    fn selector<T: Ord>(
        &self,
        key: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<Vec<T>, String> {
        selector_values(self.get(key), &self.ptr(key), key, parse)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::audit::judge::{judge, CheckVerdict, MeasuredInterval, THRESHOLD_NOT_PROVIDED};

    fn no_selectors() -> Selectors {
        Selectors {
            copper_weight: None,
            layer_count: None,
            layer_position: None,
            mask_color: None,
            edge_type: None,
            hole_class: None,
        }
    }

    /// 候选阈值（nm 或 µdeg 整数；None = 缺失阈值）。
    fn values(set: &ThresholdSet) -> Vec<Option<i128>> {
        set.candidates
            .iter()
            .map(|c| {
                c.threshold.as_ref().map(|t| {
                    assert_eq!((t.lo, t.lo.den()), (t.hi, 1), "{}", t.text);
                    t.lo.num()
                })
            })
            .collect()
    }

    fn missing(check: AuditCheck) -> ThresholdCandidate {
        ThresholdCandidate {
            threshold: None,
            comparator: Comparator::MinInclusive,
            severity: default_severity(check),
            rule: None,
            source: None,
        }
    }

    fn interval(nm: i64) -> MeasuredInterval {
        MeasuredInterval {
            lower: crate::audit::judge::Rational::from_int(nm),
            upper: Some(crate::audit::judge::Rational::from_int(nm)),
            unit: Unit::Nm,
        }
    }

    fn name_of<T: Copy + PartialEq>(table: &[(T, &'static str)], v: T) -> String {
        lookup_name(table, v).to_owned()
    }

    fn lookup_name<T: Copy + PartialEq>(table: &[(T, &'static str)], v: T) -> &'static str {
        table
            .iter()
            .find(|(t, _)| *t == v)
            .map(|(_, n)| *n)
            .unwrap()
    }

    /// 规范化 when 的文字形式（只用于断言）。
    fn when_text(w: &When) -> String {
        fn list<T: Copy>(values: &[T], name: impl Fn(T) -> String) -> String {
            values
                .iter()
                .map(|&v| name(v))
                .collect::<Vec<_>>()
                .join(",")
        }
        let range = |r: LayerRange| match r.hi {
            None => format!("{}+", r.lo),
            Some(hi) if hi == r.lo => format!("{hi}"),
            Some(hi) => format!("{}-{hi}", r.lo),
        };
        let parts = [
            (
                "copper_weight",
                list(&w.copper_weight, |v| v.as_str().to_owned()),
            ),
            ("layer_count", list(&w.layer_count, range)),
            (
                "layer_position",
                list(&w.layer_position, |v| name_of(&LAYER_POSITIONS, v)),
            ),
            ("mask_color", list(&w.mask_color, |v| v.as_str().to_owned())),
            ("edge_type", list(&w.edge_type, |v| v.as_str().to_owned())),
            (
                "hole_class",
                list(&w.hole_class, |v| name_of(&HOLE_CLASSES, v)),
            ),
        ];
        parts
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// (check, 规范化 when, 阈值 nm, source ref, severity) 逐条。
    fn table(p: &Profile) -> Vec<(&'static str, String, i128, &str, RuleSeverity)> {
        p.rules
            .iter()
            .map(|r| {
                assert_eq!((r.threshold.lo.den(), r.threshold.unit), (1, Unit::Nm));
                assert_eq!(r.comparator, Comparator::MinInclusive);
                assert!(r.enabled);
                (
                    r.check.as_str(),
                    when_text(&r.when),
                    r.threshold.lo.num(),
                    r.source_ref.as_deref().unwrap(),
                    r.severity,
                )
            })
            .collect()
    }

    fn minimal(rules: Value) -> String {
        json!({"profile_schema": 1, "id": "user", "name": "u", "rules": rules}).to_string()
    }

    fn rule_err(rule: Value) -> String {
        parse(&minimal(json!([rule])), false).unwrap_err()
    }

    fn assert_prefix(err: &str, prefix: &str) {
        assert!(err.starts_with(prefix), "expected prefix {prefix:?}: {err}");
    }

    fn params(profile: Option<ProfileId>, file: Option<&Path>) -> AuditParams {
        AuditParams {
            inputs: Vec::new(),
            overrides: Vec::new(),
            profile,
            profile_file: file.map(Path::to_path_buf),
            copper_weight: None,
            mask_color: None,
            edge_type: None,
            checks: Vec::new(),
            layer: Vec::new(),
        }
    }

    #[test]
    fn builtin_profiles_parse() {
        for (id, count) in [
            (ProfileId::Jlcpcb, 15),
            (ProfileId::Pcbway, 8),
            (ProfileId::Oshpark, 4),
        ] {
            let p = builtin(id);
            assert_eq!(p.id, id.as_str());
            assert_eq!(p.base, Some(id));
            assert_eq!(p.overlay, None);
            assert_eq!(p.rules.len(), count, "{}", p.id);
            assert_eq!(p.pth_drill_allowance, None);
            assert!(!p.has_rules(AuditCheck::AcidTrap));
            assert!(p.sources.iter().all(|s| s.fetched == "2026-12-19"));
            for (i, r) in p.rules.iter().enumerate() {
                assert_eq!(r.rule_ref, format!("{}/rules/{i}", p.id));
            }
        }
    }

    #[test]
    fn builtin_values_table() {
        use RuleSeverity::{Error as E, Warning as W};
        let jlcpcb: Vec<(&str, &str, i128, &str, RuleSeverity)> = vec![
            (
                "copper_spacing",
                "copper_weight=1oz;layer_count=1-2",
                100_000,
                "J1",
                E,
            ),
            (
                "copper_spacing",
                "copper_weight=1oz;layer_count=4+",
                90_000,
                "J1",
                E,
            ),
            (
                "copper_spacing",
                "copper_weight=2oz;layer_count=2",
                160_000,
                "J1",
                E,
            ),
            (
                "copper_spacing",
                "copper_weight=2oz;layer_count=4+",
                150_000,
                "J1",
                E,
            ),
            ("hole_to_copper", "hole_class=via", 200_000, "J1", E),
            ("hole_to_copper", "hole_class=pth", 280_000, "J1", E),
            ("hole_to_copper", "hole_class=npth", 200_000, "J1", E),
            (
                "hole_to_copper",
                "layer_position=inner;hole_class=via",
                200_000,
                "J1",
                E,
            ),
            (
                "hole_to_copper",
                "layer_position=inner;hole_class=pth",
                300_000,
                "J1",
                E,
            ),
            ("copper_to_edge", "edge_type=routed", 200_000, "J1", E),
            ("copper_to_edge", "edge_type=vcut", 400_000, "J1", E),
            (
                "mask_bridge",
                "copper_weight=1oz;mask_color=green,red,yellow,blue,purple",
                100_000,
                "J1",
                E,
            ),
            (
                "mask_bridge",
                "copper_weight=1oz;mask_color=black,white",
                130_000,
                "J1",
                E,
            ),
            ("mask_bridge", "copper_weight=2oz", 200_000, "J1", E),
            ("silk_over_pad", "", 150_000, "J1", W),
        ];
        let pcbway: Vec<(&str, &str, i128, &str, RuleSeverity)> = vec![
            (
                "copper_spacing",
                "copper_weight=1oz;layer_position=outer",
                152_400,
                "P1",
                E,
            ),
            (
                "copper_spacing",
                "copper_weight=2oz;layer_position=outer",
                203_200,
                "P1",
                E,
            ),
            (
                "hole_to_copper",
                "layer_count=4;layer_position=inner",
                177_800,
                "P1",
                E,
            ),
            (
                "hole_to_copper",
                "layer_count=10+;layer_position=inner",
                254_000,
                "P1",
                E,
            ),
            ("copper_to_edge", "edge_type=routed", 250_000, "P1", E),
            (
                "mask_bridge",
                "copper_weight=1oz;mask_color=green",
                101_600,
                "P1",
                E,
            ),
            (
                "mask_bridge",
                "copper_weight=1oz;mask_color=red,yellow,blue,purple,black,white",
                114_300,
                "P1",
                E,
            ),
            (
                "mask_bridge",
                "copper_weight=2oz;mask_color=green",
                127_000,
                "P1",
                E,
            ),
        ];
        let oshpark: Vec<(&str, &str, i128, &str, RuleSeverity)> = vec![
            (
                "copper_spacing",
                "copper_weight=1oz;layer_count=2",
                152_400,
                "O2",
                E,
            ),
            ("copper_spacing", "layer_count=4", 127_000, "O4", E),
            ("copper_to_edge", "", 381_000, "O2", E),
            ("mask_bridge", "", 101_600, "O2", E),
        ];
        for (id, expected) in [
            (ProfileId::Jlcpcb, jlcpcb),
            (ProfileId::Pcbway, pcbway),
            (ProfileId::Oshpark, oshpark),
        ] {
            let p = builtin(id);
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(c, w, nm, s, sev)| (c, w.to_owned(), nm, s, sev))
                .collect();
            assert_eq!(table(&p), expected, "{}", p.id);
        }
    }

    #[test]
    fn fixed_warning_checks_reject_error() {
        for (check, threshold) in [("acid_trap", "60deg"), ("silk_over_pad", "0.15mm")] {
            let err =
                rule_err(json!({"check": check, "threshold": threshold, "severity": "error"}));
            assert_prefix(
                &err,
                "/rules/0/severity: acid_trap and silk_over_pad are always warning",
            );
            let params_err = {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("fixed.json");
                std::fs::write(
                    &path,
                    minimal(json!([{"check": check, "threshold": threshold, "severity": "error"}])),
                )
                .unwrap();
                resolve(&params(None, Some(&path))).unwrap_err()
            };
            assert_eq!(
                params_err,
                CommandError::invalid_args(format!("profile_file fixed.json: {err}"))
            );
        }
        // 显式 warning 允许
        let p = parse(
            &minimal(json!([{"check": "acid_trap", "threshold": "60deg", "severity": "warning"}])),
            false,
        )
        .unwrap();
        assert_eq!(p.rules[0].severity, RuleSeverity::Warning);
    }

    #[test]
    fn max_inclusive_comparator_is_rejected() {
        // 6 个检查都是下限类规则：上限比较会让半径外的批量判定反向
        let err = rule_err(
            json!({"check": "copper_spacing", "threshold": "0.1mm", "comparator": "max_inclusive"}),
        );
        assert_prefix(
            &err,
            "/rules/0/comparator: invalid comparator 'max_inclusive'",
        );
    }

    #[test]
    fn acid_threshold_is_at_most_180deg() {
        let err = rule_err(json!({"check": "acid_trap", "threshold": "180.000001deg"}));
        assert_prefix(&err, "/rules/0/threshold: ");
        let exclusive = parse(
            &minimal(json!([{"check": "acid_trap", "threshold": "180deg",
                             "comparator": "min_exclusive"}])),
            false,
        );
        assert!(exclusive.is_err(), "{exclusive:?}");
        assert!(parse(
            &minimal(json!([{"check": "acid_trap", "threshold": "180deg"}])),
            false
        )
        .is_ok());
    }

    #[test]
    fn severity_defaults_by_check() {
        let p = parse(
            &minimal(json!([
                {"check": "acid_trap", "threshold": "60deg"},
                {"check": "silk_over_pad", "threshold": "0.15mm"},
                {"check": "copper_spacing", "threshold": "0.1mm"},
                {"check": "mask_bridge", "threshold": "0.1mm", "severity": "warning"},
            ])),
            false,
        )
        .unwrap();
        let severities: Vec<RuleSeverity> = p.rules.iter().map(|r| r.severity).collect();
        assert_eq!(
            severities,
            vec![
                RuleSeverity::Warning,
                RuleSeverity::Warning,
                RuleSeverity::Error,
                RuleSeverity::Warning
            ]
        );
        // 缺失阈值的候选同样按检查取缺省 severity
        let set = p.thresholds(AuditCheck::HoleToCopper, &no_selectors());
        assert_eq!(set.candidates, vec![missing(AuditCheck::HoleToCopper)]);
        assert_eq!(
            missing(AuditCheck::AcidTrap).severity,
            RuleSeverity::Warning
        );
    }

    #[test]
    fn parse_errors_carry_json_pointer() {
        let base = |extra: Value| {
            let mut v = json!({"profile_schema": 1, "id": "user", "name": "u", "rules": []});
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            parse(&v.to_string(), false).unwrap_err()
        };
        assert_prefix(&base(json!({"extra": 1})), "/extra: unknown field 'extra'");
        assert_prefix(
            &base(json!({"profile_schema": 2})),
            "/profile_schema: unsupported",
        );
        assert_prefix(&base(json!({"id": "JLC"})), "/id: invalid id 'JLC'");
        assert_prefix(&base(json!({"rules": {}})), "/rules: expected an array");
        assert_prefix(
            &base(json!({"sources": [
                {"ref": "A", "url": "u", "fetched": "f"},
                {"ref": "A", "url": "u", "fetched": "f"}]})),
            "/sources/1/ref: duplicate source ref 'A'",
        );
        assert_prefix(
            &base(json!({"params": {"pth_drill_allowance": {"min": "0.1mm", "max": "0.05mm"}}})),
            "/params/pth_drill_allowance/max: ",
        );
        assert_prefix(
            &base(json!({"params": {"pth_drill_allowance": {"min": "1deg", "max": "2deg"}}})),
            "/params/pth_drill_allowance/min: ",
        );
        let missing = parse(r#"{"profile_schema": 1, "name": "u", "rules": []}"#, false);
        assert_prefix(&missing.unwrap_err(), "/id: missing required field");
        let syntax = parse("{\n  \"profile_schema\": 1,\n  \"id\" \"x\"\n}", false).unwrap_err();
        assert!(syntax.contains("line 3 column"), "{syntax}");
        assert!(parse("[]", false).is_err());

        let cases = [
            (
                json!({"check": "copper_spacing", "when": {"copper": "1oz"}, "threshold": "0.1mm"}),
                "/rules/0/when/copper: unknown field 'copper'",
            ),
            (
                json!({"check": "copper_spacing", "when": {"layer_count": "0"}, "threshold": "0.1mm"}),
                "/rules/0/when/layer_count: invalid layer_count '0'",
            ),
            (
                json!({"check": "copper_spacing", "when": {"layer_count": ["1-2", "3-2"]},
                       "threshold": "0.1mm"}),
                "/rules/0/when/layer_count/1: invalid layer_count '3-2'",
            ),
            (
                json!({"check": "mask_bridge", "when": {"mask_color": []}, "threshold": "0.1mm"}),
                "/rules/0/when/mask_color: expected a string or a non-empty array of strings",
            ),
            (
                json!({"check": "acid_trap", "threshold": "0.1mm"}),
                "/rules/0/threshold: acid_trap thresholds must be in deg",
            ),
            (
                json!({"check": "copper_spacing", "threshold": "45deg"}),
                "/rules/0/threshold: copper_spacing thresholds must be in mm, mil or um",
            ),
            (
                json!({"check": "copper_spacing", "threshold": "0.1in"}),
                "/rules/0/threshold: invalid threshold '0.1in'",
            ),
            (
                json!({"check": "copper_spacing", "threshold": 0.1}),
                "/rules/0/threshold: expected a string",
            ),
            (
                json!({"check": "min_width", "threshold": "0.1mm"}),
                "/rules/0/check: unknown check 'min_width'",
            ),
            (
                json!({"check": "copper_spacing", "threshold": "0.1mm", "comparator": "min"}),
                "/rules/0/comparator: invalid comparator 'min'",
            ),
            (
                json!({"check": "copper_spacing", "threshold": "0.1mm", "severity": "fatal"}),
                "/rules/0/severity: invalid severity 'fatal'",
            ),
            (
                json!({"check": "copper_spacing", "threshold": "0.1mm", "enabled": "no"}),
                "/rules/0/enabled: expected true or false",
            ),
            (
                json!({"check": "copper_spacing", "threshold": "0.1mm", "a/b": 1}),
                "/rules/0/a~1b: unknown field 'a/b'",
            ),
        ];
        for (rule, prefix) in cases {
            assert_prefix(&rule_err(rule), prefix);
        }

        // 重复 (check, 规范化 when)：键序与值序、重复值都不影响
        let dup = parse(
            &minimal(json!([
                {"check": "mask_bridge", "when": {"copper_weight": "1oz", "mask_color": ["red", "green"]},
                 "threshold": "0.1mm"},
                {"check": "copper_spacing", "threshold": "0.1mm"},
                {"check": "mask_bridge", "when": {"mask_color": ["green", "red", "green"], "copper_weight": ["1oz"]},
                 "threshold": "0.2mm"},
            ])),
            false,
        );
        assert_prefix(
            &dup.unwrap_err(),
            "/rules/2: duplicate rule: same check and when as /rules/0",
        );

        // 内置：出处必填、ref 在 sources 中、snippet 非空
        let builtin_err = |source: Value| {
            let text = json!({"profile_schema": 1, "id": "b", "name": "b",
                "sources": [{"ref": "J1", "url": "https://example.invalid", "fetched": "2026-12-19"}],
                "rules": [{"check": "copper_spacing", "threshold": "0.1mm", "source": source}]});
            let mut v = text;
            if v["rules"][0]["source"].is_null() {
                v["rules"][0].as_object_mut().unwrap().remove("source");
            }
            parse(&v.to_string(), true).unwrap_err()
        };
        assert_prefix(
            &builtin_err(json!({"ref": "J1"})),
            "/rules/0/source/snippet: ",
        );
        assert_prefix(
            &builtin_err(json!({"ref": "J1", "snippet": ""})),
            "/rules/0/source/snippet: ",
        );
        assert_prefix(
            &builtin_err(json!({"ref": "J9", "snippet": "x"})),
            "/rules/0/source/ref: source 'J9' is not listed",
        );
        assert_prefix(
            &builtin_err(Value::Null),
            "/rules/0/source: missing required field",
        );
        // 用户文件可以省略出处
        assert!(parse(
            &minimal(json!([{"check": "copper_spacing", "threshold": "0.1mm"}])),
            false
        )
        .is_ok());
    }

    #[test]
    fn layer_count_syntax() {
        let r = |lo, hi| Some(LayerRange { lo, hi });
        assert_eq!(parse_layer_range("2"), r(2, Some(2)));
        assert_eq!(parse_layer_range("1-2"), r(1, Some(2)));
        assert_eq!(parse_layer_range("4+"), r(4, None));
        assert_eq!(parse_layer_range("64"), r(64, Some(64)));
        assert_eq!(parse_layer_range("3-3"), r(3, Some(3)));
        for bad in [
            "0",
            "65",
            "3-2",
            "a",
            "",
            "1-",
            "-2",
            "+4",
            "4++",
            " 2",
            "2 ",
            "1-65",
            "0+",
            "1-2-3",
            "99999999999",
        ] {
            assert_eq!(parse_layer_range(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn thresholds_expand_unknown_selectors() {
        let p = builtin(ProfileId::Jlcpcb);
        // 铜厚未知、2 层：1oz → 0.10mm、2oz → 0.16mm
        let sel = Selectors {
            layer_count: Some(2),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::CopperSpacing, &sel);
        assert_eq!(values(&set), vec![Some(100_000), Some(160_000)]);
        assert_eq!(set.ambiguity, vec!["copper_weight_undeclared"]);
        assert_eq!(
            set.candidates[0],
            ThresholdCandidate {
                threshold: Some(parse_threshold("0.10mm").unwrap()),
                comparator: Comparator::MinInclusive,
                severity: RuleSeverity::Error,
                rule: Some("jlcpcb/rules/0".to_owned()),
                source: Some("J1".to_owned()),
            }
        );
        // 3 层、1oz：没有规则 → 一个缺失阈值候选
        let sel = Selectors {
            copper_weight: Some(CopperWeight::Oz1),
            layer_count: Some(3),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::CopperSpacing, &sel);
        assert_eq!(set.candidates, vec![missing(AuditCheck::CopperSpacing)]);
        assert!(set.ambiguity.is_empty());
        // 层数与铜厚都未知：域 1..=5，覆盖 1、2、3（缺失）、4、5（4+）
        let set = p.thresholds(AuditCheck::CopperSpacing, &no_selectors());
        assert_eq!(
            values(&set),
            vec![
                None,
                Some(100_000),
                Some(90_000),
                Some(160_000),
                Some(150_000)
            ]
        );
        assert_eq!(
            set.ambiguity,
            vec!["copper_weight_undeclared", "layer_count_undeclared"]
        );
        // 板边类型未知：routed / vcut 两个候选
        // 候选按 rule_ref 字节序：rules/10 在 rules/9 之前
        let set = p.thresholds(AuditCheck::CopperToEdge, &no_selectors());
        assert_eq!(values(&set), vec![Some(400_000), Some(200_000)]);
        assert_eq!(set.ambiguity, vec!["edge_type_undeclared"]);
        // 阻焊颜色未知、1oz：0.10 / 0.13 两个候选
        let sel = Selectors {
            copper_weight: Some(CopperWeight::Oz1),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::MaskBridge, &sel);
        assert_eq!(values(&set), vec![Some(100_000), Some(130_000)]);
        assert_eq!(
            set.candidates
                .iter()
                .map(|c| c.rule.as_deref().unwrap())
                .collect::<Vec<_>>(),
            vec!["jlcpcb/rules/11", "jlcpcb/rules/12"]
        );
        assert_eq!(set.ambiguity, vec!["mask_color_undeclared"]);
        // 没有规则的检查
        assert!(!p.has_rules(AuditCheck::AcidTrap));
        let set = p.thresholds(AuditCheck::AcidTrap, &no_selectors());
        assert_eq!(set.candidates, vec![missing(AuditCheck::AcidTrap)]);
    }

    #[test]
    fn hole_to_copper_overlap_and_hole_class_expansion() {
        let p = builtin(ProfileId::Jlcpcb);
        let sel = Selectors {
            layer_position: Some(LayerPosition::Inner),
            hole_class: Some(HoleClass::Pth),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::HoleToCopper, &sel);
        assert_eq!(values(&set), vec![Some(280_000), Some(300_000)]);
        assert_eq!(set.ambiguity, vec![RULE_OVERLAP]);
        let sel = Selectors {
            layer_position: Some(LayerPosition::Outer),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::HoleToCopper, &sel);
        assert_eq!(
            values(&set),
            vec![Some(200_000), Some(280_000), Some(200_000)]
        );
        assert_eq!(set.ambiguity, vec!["hole_class_undeclared"]);
        // 层位置未知：内层规则参与，内层 via / pth 与通用规则重叠
        let sel = Selectors {
            hole_class: Some(HoleClass::Npth),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::HoleToCopper, &sel);
        assert_eq!(values(&set), vec![Some(200_000)]);
        assert_eq!(set.ambiguity, vec!["layer_position_undeclared"]);
    }

    #[test]
    fn hole_class_subset_is_set_compared() {
        let p = builtin(ProfileId::Jlcpcb);
        let outer = |c| Selectors {
            layer_position: Some(LayerPosition::Outer),
            hole_class: Some(c),
            ..no_selectors()
        };
        let via = p.thresholds(AuditCheck::HoleToCopper, &outer(HoleClass::Via));
        let pth = p.thresholds(AuditCheck::HoleToCopper, &outer(HoleClass::Pth));
        assert_eq!(values(&via), vec![Some(200_000)]);
        assert_eq!(values(&pth), vec![Some(280_000)]);
        assert!(via.ambiguity.is_empty() && pth.ambiguity.is_empty());
        // 调用方合并 {via, pth} 子集的候选，交 judge 做集合比较：不取最严
        let union = ThresholdSet {
            candidates: [via.candidates, pth.candidates].concat(),
            ambiguity: vec!["hole_class_undeclared"],
        };
        let j = judge(&interval(250_000), &union, false);
        assert_eq!(j.verdict, CheckVerdict::Uncertain);
        assert!(
            j.reasons.contains(&"hole_class_undeclared"),
            "{:?}",
            j.reasons
        );
        // 两类都满足 / 都违反时一致判定
        assert_eq!(
            judge(&interval(300_000), &union, false).verdict,
            CheckVerdict::Pass
        );
        assert_eq!(
            judge(&interval(150_000), &union, false).verdict,
            CheckVerdict::Fail
        );
    }

    #[test]
    fn pcbway_6_and_8_layer_inner_hole_rules_absent() {
        let p = builtin(ProfileId::Pcbway);
        for n in [6, 8] {
            let sel = Selectors {
                layer_count: Some(n),
                layer_position: Some(LayerPosition::Inner),
                ..no_selectors()
            };
            let set = p.thresholds(AuditCheck::HoleToCopper, &sel);
            assert_eq!(
                set.candidates,
                vec![missing(AuditCheck::HoleToCopper)],
                "{n}"
            );
            let j = judge(&interval(1_000_000), &set, false);
            assert_eq!(j.verdict, CheckVerdict::NotApplicable);
            assert_eq!(j.reasons, vec![THRESHOLD_NOT_PROVIDED]);
        }
        // 4 层与 ≥10 层有规则
        for (n, nm) in [(4, 177_800), (10, 254_000), (12, 254_000)] {
            let sel = Selectors {
                layer_count: Some(n),
                layer_position: Some(LayerPosition::Inner),
                ..no_selectors()
            };
            assert_eq!(
                values(&p.thresholds(AuditCheck::HoleToCopper, &sel)),
                vec![Some(nm)]
            );
        }
    }

    #[test]
    fn pcbway_inner_copper_spacing_not_applicable() {
        let p = builtin(ProfileId::Pcbway);
        assert!(p.has_rules(AuditCheck::CopperSpacing));
        let sel = Selectors {
            layer_position: Some(LayerPosition::Inner),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::CopperSpacing, &sel);
        assert!(set.candidates.iter().all(|c| c.threshold.is_none()));
        assert_eq!(set.ambiguity, vec!["copper_weight_undeclared"]);
        let j = judge(&interval(0), &set, false);
        assert_eq!(j.verdict, CheckVerdict::NotApplicable);
        // PCBWay 不写丝印与 V-cut
        assert!(!p.has_rules(AuditCheck::SilkOverPad));
        let sel = Selectors {
            edge_type: Some(EdgeType::Vcut),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::CopperToEdge, &sel);
        assert_eq!(set.candidates, vec![missing(AuditCheck::CopperToEdge)]);
    }

    #[test]
    fn overlay_replaces_deletes_and_appends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("strict.json");
        std::fs::write(
            &path,
            minimal(json!([
                {"check": "copper_spacing", "when": {"layer_count": "1-2", "copper_weight": "1oz"},
                 "threshold": "0.12mm"},
                {"check": "copper_to_edge", "when": {"edge_type": "vcut"}, "threshold": "1mm",
                 "enabled": false},
                {"check": "acid_trap", "threshold": "60deg"},
            ])),
        )
        .unwrap();
        let p = resolve(&params(Some(ProfileId::Jlcpcb), Some(&path))).unwrap();
        assert_eq!(p.id, "jlcpcb");
        assert_eq!(p.base, Some(ProfileId::Jlcpcb));
        assert_eq!(
            p.overlay,
            Some(OverlayInfo {
                file: "strict.json".to_owned(),
                id: "user".to_owned()
            })
        );
        assert_eq!(p.rules.len(), 15);
        assert!(p.rules.iter().all(|r| r.enabled));
        // 替换：同键规则整条换成用户的
        let sel = Selectors {
            copper_weight: Some(CopperWeight::Oz1),
            layer_count: Some(2),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::CopperSpacing, &sel);
        assert_eq!(values(&set), vec![Some(120_000)]);
        assert_eq!(set.candidates[0].rule.as_deref(), Some("user/rules/0"));
        assert_eq!(set.candidates[0].source, None);
        // 删除：vcut 规则不再存在
        let sel = Selectors {
            edge_type: Some(EdgeType::Vcut),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::CopperToEdge, &sel);
        assert_eq!(set.candidates, vec![missing(AuditCheck::CopperToEdge)]);
        // 追加：acid_trap 60deg，severity warning
        assert!(p.has_rules(AuditCheck::AcidTrap));
        let set = p.thresholds(AuditCheck::AcidTrap, &no_selectors());
        assert_eq!(values(&set), vec![Some(60_000_000)]);
        assert_eq!(set.candidates[0].severity, RuleSeverity::Warning);
        assert_eq!(
            set.candidates[0].threshold.as_ref().unwrap().unit,
            Unit::Udeg
        );
        // 其余基线规则不变
        assert_eq!(
            p.rules
                .iter()
                .filter(|r| r.rule_ref.starts_with("jlcpcb/"))
                .count(),
            13
        );
    }

    #[test]
    fn resolve_reads_file_and_hides_directory() {
        let dir = tempfile::tempdir().unwrap();
        let dir_text = dir.path().to_string_lossy().into_owned();
        // 只给 profile_file：文件就是完整 profile，enabled false 的规则删除
        let path = dir.path().join("mine.json");
        std::fs::write(
            &path,
            minimal(json!([
                {"check": "copper_spacing", "threshold": "4mil"},
                {"check": "mask_bridge", "threshold": "4mil", "enabled": false},
            ])),
        )
        .unwrap();
        let p = resolve(&params(None, Some(&path))).unwrap();
        assert_eq!((p.id.as_str(), p.base), ("user", None));
        assert_eq!(p.overlay.as_ref().unwrap().file, "mine.json");
        assert!(p.has_rules(AuditCheck::CopperSpacing));
        assert!(!p.has_rules(AuditCheck::MaskBridge));
        // 读失败：只回显 basename
        let err = resolve(&params(
            Some(ProfileId::Oshpark),
            Some(&dir.path().join("missing.json")),
        ))
        .unwrap_err();
        assert_eq!(err.code, CommandError::invalid_args("").code);
        assert_prefix(&err.message, "profile_file missing.json: ");
        assert!(!err.message.contains(&dir_text), "{}", err.message);
        // 解析失败：basename + JSON 指针
        let bad = dir.path().join("bad.json");
        std::fs::write(
            &bad,
            minimal(json!([{"check": "copper_spacing", "threshold": "0.1in"}])),
        )
        .unwrap();
        let err = resolve(&params(None, Some(&bad))).unwrap_err();
        assert_prefix(
            &err.message,
            "profile_file bad.json: /rules/0/threshold: invalid threshold",
        );
        assert!(!err.message.contains(&dir_text), "{}", err.message);
        // 与内置 sources 冲突的同名 ref
        let clash = dir.path().join("clash.json");
        std::fs::write(
            &clash,
            json!({"profile_schema": 1, "id": "c", "name": "c",
                   "sources": [{"ref": "J1", "url": "https://example.invalid", "fetched": "x"}],
                   "rules": []})
            .to_string(),
        )
        .unwrap();
        let err = resolve(&params(Some(ProfileId::Jlcpcb), Some(&clash))).unwrap_err();
        assert_prefix(&err.message, "profile_file clash.json: /sources/0/ref: ");
        // 都不给
        assert_eq!(
            resolve(&params(None, None)).unwrap_err().message,
            "one of the arguments 'profile' or 'profile_file' is required"
        );
        // 只给内置
        assert_eq!(
            resolve(&params(Some(ProfileId::Pcbway), None)).unwrap(),
            builtin(ProfileId::Pcbway)
        );
    }

    #[test]
    fn duplicate_keys_are_rejected_with_pointer() {
        // 原始字符串：json! 宏会合并重复键
        let cases = [
            (
                r#"{"profile_schema":1,"id":"user","name":"u","rules":[],"rules":[]}"#,
                "/rules: duplicate key 'rules'",
            ),
            (
                r#"{"profile_schema":1,"id":"user","name":"u","rules":[{"check":"copper_spacing","threshold":"4mil","threshold":"1mil"}]}"#,
                "/rules/0/threshold: duplicate key 'threshold'",
            ),
            (
                r#"{"profile_schema":1,"id":"user","name":"u","rules":[{"check":"copper_spacing","threshold":"4mil","when":{"copper_weight":"1oz","copper_weight":"2oz"}}]}"#,
                "/rules/0/when/copper_weight: duplicate key 'copper_weight'",
            ),
            (
                r#"{"profile_schema":1,"id":"user","name":"u","sources":[{"ref":"A","ref":"B","url":"u","fetched":"f"}],"rules":[]}"#,
                "/sources/0/ref: duplicate key 'ref'",
            ),
        ];
        for (text, prefix) in cases {
            match parse(text, false) {
                Ok(_) => panic!("expected {prefix:?}, got Ok for {text}"),
                Err(err) => assert_prefix(&err, prefix),
            }
        }
        // 不同对象里的同名键不算重复
        let ok = r#"{"profile_schema":1,"id":"user","name":"u","rules":[{"check":"copper_spacing","threshold":"4mil"},{"check":"mask_bridge","threshold":"4mil"}]}"#;
        assert!(parse(ok, false).is_ok());
    }

    #[test]
    fn resolve_rejects_duplicate_keys_in_profile_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dup.json");
        std::fs::write(
            &path,
            r#"{"profile_schema":1,"id":"user","name":"u","rules":[{"check":"copper_spacing","threshold":"4mil","threshold":"1mil"}]}"#,
        )
        .unwrap();
        let err = match resolve(&params(None, Some(&path))) {
            Ok(_) => panic!("expected duplicate key error"),
            Err(err) => err,
        };
        assert_eq!(err.code, CommandError::invalid_args("").code);
        assert_prefix(
            &err.message,
            "profile_file dup.json: /rules/0/threshold: duplicate key 'threshold'",
        );
    }

    #[test]
    fn pcbway_2oz_mask_bridge_is_green_only() {
        let p = builtin(ProfileId::Pcbway);
        let sel = |color| Selectors {
            copper_weight: Some(CopperWeight::Oz2),
            mask_color: Some(color),
            ..no_selectors()
        };
        let set = p.thresholds(AuditCheck::MaskBridge, &sel(MaskColor::Green));
        assert_eq!(values(&set), vec![Some(127_000)]);
        let set = p.thresholds(AuditCheck::MaskBridge, &sel(MaskColor::Black));
        assert_eq!(set.candidates, vec![missing(AuditCheck::MaskBridge)]);
    }

    #[test]
    fn pcbway_snippets_match_verified_rows() {
        // pcbway-rows.txt（Advanced PCB 表，Normal process 列）第 11 / 12 / 13 行原文
        let routed = "19 Line to board edge distance CNC milling 0.25mm 0.20mm <0.20mm";
        let green_1oz = "green solder mask Bridge（mil） copper thicknesss<2OZ 4（spacing between \
                         ICs is 8 mil, green oil），variegated or black oil≥4.5mil 3-4（spacing \
                         between ICs is 7-8 mil, green oil），variegated or black oil≥4mil";
        let oz2 = "copper thicknesss≥2OZ 5 4";
        let root: Value = serde_json::from_str(include_str!("profiles/pcbway.json")).unwrap();
        let rules = root["rules"].as_array().unwrap();
        let snippet = |pred: &dyn Fn(&Value) -> bool| -> String {
            let hits: Vec<&Value> = rules.iter().filter(|r| pred(r)).collect();
            assert_eq!(hits.len(), 1);
            hits[0]["source"]["snippet"].as_str().unwrap().to_owned()
        };
        assert_eq!(
            snippet(&|r| r["check"] == "copper_to_edge" && r["when"]["edge_type"] == "routed"),
            routed
        );
        assert_eq!(
            snippet(&|r| r["check"] == "mask_bridge"
                && r["when"] == json!({"copper_weight": "1oz", "mask_color": "green"})),
            green_1oz
        );
        assert_eq!(
            snippet(&|r| r["check"] == "mask_bridge" && r["when"]["copper_weight"] == "2oz"),
            oz2
        );
    }

    #[test]
    fn duplicate_scan_keeps_float_pointer_errors() {
        let cases = [
            (
                r#"{"profile_schema":1.5,"id":"user","name":"u","rules":[]}"#,
                Some("/profile_schema: unsupported"),
            ),
            (
                r#"{"profile_schema":1,"id":"user","name":"u","rules":[{"check":"copper_spacing","threshold":0.1}]}"#,
                Some("/rules/0/threshold: expected a string"),
            ),
            (
                r#"{"profile_schema":1,"id":"user","name":"u","rules":[{"check":"copper_spacing","threshold":"0.1mm","when":{"copper_weight":1e3}}]}"#,
                None,
            ),
        ];
        for (text, prefix) in cases {
            let err = match parse(text, false) {
                Ok(_) => panic!("expected an error for {text}"),
                Err(err) => err,
            };
            assert!(!err.starts_with("invalid JSON"), "{err}");
            if let Some(prefix) = prefix {
                assert_prefix(&err, prefix);
            }
        }
    }
}
