---
title: "Review Standards"
readMode: required
priority: medium
category: review
keywords:
  - review
  - checklist
  - gate
  - approval
  - standard
---

# Review Standards

## Entries

<spec-entry category="review" keywords="session-knowledge,manual" date="2026-12-20" sid="S-20261219-cf9132b369351730" title="audit 批量计数的实体必须经 judge() 集合语义，距离类检查只接受 min_* comparator" sourceRef="session:20261216-audit-annotate:KDC-cf9132b369351730">

### audit 批量计数的实体必须经 judge() 集合语义，距离类检查只接受 min_* comparator

audit 阈值检查中，凡是不逐个求值、按批量计数的实体（搜索半径外的岛对 / 铜岛 / 孔、无凹顶点的轮廓等），其判定必须经过 judge() 并使用与半径内实体相同的 ThresholdSet 与 coverage_loss：未知选择器下部分候选缺阈值时批量实体同样是 uncertain(<selector>_undeclared, threshold_not_provided)，不得直接 count_pass。批量计数的前提『真值 > radius_nm ≥ 每个候选 hi』只在 min_* comparator 下等价于 pass，距离 / 角度下限类检查只接受 min_inclusive / min_exclusive。

反例（run-review-s2-1 COR-001 / COR-002）：pcbway 只有 edge_type=routed 规则、--edge-type 未给时，copper_to_edge 半径内实体判 uncertain、半径外实体却记 pass，阈值越小结论越乐观；max_inclusive 下应全部 fail 的板输出全 pass。

</spec-entry>
