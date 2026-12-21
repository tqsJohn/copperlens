---
title: "Learnings"
readMode: optional
priority: medium
category: learning
keywords:
  - bug
  - lesson
  - gotcha
  - learning
---

# Learnings

Add entries with: `/maestro-spec learning <description>`

## Entries

<spec-entry category="learning" keywords="session-knowledge,manual" date="2026-12-21" sid="S-20261221-c997807ac886480f" title="diff 容差匹配：推导点与量化后规范化的误差界陷阱" sourceRef="session:20261216-diff-x2-query:KDC-c997807ac886480f">

### diff 容差匹配：推导点与量化后规范化的误差界陷阱

diff 跨精度容差匹配的误差界陷阱：凡是不直接来自文件坐标的点，都不能按 match_tolerance_nm（½LSB_o+½LSB_n 向上取整 +1）比较。

- 由两个量化量相加得到的点，上界至少为 2·tol。例如圆弧圆心 = 起点 + I/J；块 flash（%AB）内图元 = flash 位置 + 块内坐标，每嵌套一层多叠加一个 S·tol；SR 实例 = 坐标 + k·I/J，误差随 k 增长。
- 在量化之后才确定的规范形式，会让容差内的扰动改变形式本身，逐点比较因此失效。例如端点 min/max 排序、多边形起点、矩形笔凸包点数（dy=0 时 4 点，否则 6 点）、近正方形长圆退化成圆。容差阶段要对等价表示试配，或改用来源量（端点 + 光圈尺寸）比较；精确键可以保留规范形式。

反例（step-review-1 COR-004/005，step-review-2 CR1-001/002）：old mm FS4.6 与 new inch FS2.4 导出同一设计，被报为 removed + added。

</spec-entry>
