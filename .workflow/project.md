# Project: copperlens

## What This Is

copperlens 是面向 AI Agent 的确定性 PCB 制造文件分析工具：单一 Rust 二进制，同时提供 CLI 和 MCP（stdio）。它解析 Gerber / Excellon / Gerber Job 等制造文件，输出结构化、可复现的检查和测量结果。它与 maiyulao-cad 属于同一产品家族，遵循同一理念：遇到歧义宁可明确报告，也不悄悄返回错误数值。

## Core Value

来料审查（incoming review / quoting）：对任意 EDA 工具输出的制造文件，稳定识别层、给出确定性的 inspect / measure / audit 结果；无法确定时返回明确的歧义诊断，绝不返回悄悄出错的数值。

## Requirements

### Validated

<!-- Shipped and confirmed valuable. -->

- [x] 解析 MVP 输入格式：Gerber RS-274X / X2、Excellon 钻孔、Gerber Job（.gbrjob）、zip 打包 — PR #1
- [x] 公共接口与 maiyulao-cad 对齐：7 个正交原语 inspect / query / measure / render / audit / diff / annotate，外加 doctor / schema / mcp — PR #1、#3、#5
- [x] inspect：层数与叠层、板框尺寸、孔数与孔径分布、aperture 统计 — PR #1
- [x] measure：各层铜面积、最小线宽/线距、环宽 — PR #1
- [x] render：叠层渲染输出 PNG/PDF — PR #1
- [x] audit：DFM 检查（线距、孔到铜距离、酸角、丝印压焊盘、阻焊桥） — PR #3
- [x] query：按 X2 属性查 net、元件、焊盘、孔 — PR #1、#5
- [x] diff：新旧版本对比（ECO） — PR #5
- [x] annotate：在图上标出 DFM 问题位置 — PR #3
- [x] 层识别：优先依据 X2 属性和 .gbrjob；文件名规则（Altium / KiCad / Eagle）只作后备，并在结果中标注识别来源 — PR #1

### Active

<!-- Current scope being built toward. These are hypotheses until shipped. -->

（无：MVP 需求已全部交付，下一阶段需求待定）

### Out of Scope

<!-- Explicit boundaries. Include reasoning to prevent re-adding. -->

- IPC-2581、ODB++ 解析（MVP 阶段）— 列为后续格式；数据结构需预留接入点，但 MVP 不实现
- 提交客户制造文件作为测试样例 — 许可与数据安全要求；只用宽松许可来源或自行生成的样例

## Context

- 同家族项目 maiyulao-cad：公共接口原语、MCP stdio 实现、schema 反射一致性都以它为参考。
- 场景优先级：来料审查与报价排第一（inspect / measure / audit，能稳定识别各家 EDA 输出）；设计评审（diff / audit / X2 net 与元件语义）排第二。
- MVP 顺序：1）解析 + inspect / render / measure；2）audit；3）diff。
- 初始化调研：`.workflow/research/`（STACK / FEATURES / ARCHITECTURE / PITFALLS），汇总见 `.workflow/research/SUMMARY.md`；其中待决事项 D1–D13（基本长度单位、舍入、i32/i64、「明确声明」边界等）留给 roadmap / planning。

## Constraints

- **精度**：坐标全程使用整数纳米，解析层不得引入浮点累积误差 — 确定性与可复现是核心价值
- **歧义处理**：Excellon 的单位或零省略方式无法确定时返回歧义诊断，不得擅自套用默认值 — 宁可报告，不可悄悄出错
- **语义正确性**：极性（LPD/LPC）、region、aperture macro、step & repeat 的语义必须正确 — 否则铜面积、线距等测量结论全部失真
- **层识别来源**：X2 属性 / .gbrjob 优先，文件名规则只作后备并在结果中标注来源 — 结果可追溯
- **模块边界**：各 EDA 厂商的命名规则放在独立模块，不进入解析和几何内核 — 内核保持厂商无关
- **许可**：MIT 许可；测试样例只用宽松许可来源或自行生成，禁止提交客户文件
- **扩展性**：数据结构为 IPC-2581 / ODB++ 预留接入点

## Tech Stack

- **Language**: Rust（工具链与 maiyulao-cad 一致：edition 2021，rust-version 1.92）
- **Framework**: clap（CLI）、serde_json（输出）、MCP stdio（参考 maiyulao-cad 实现）
- **Geometry / Render**: i_overlay（布尔运算）、rstar（空间索引）、tiny-skia（PNG 渲染）、krilla（PDF 输出）
- **Database**: 无
- **Distribution**: 单一二进制，同时提供 CLI 与 MCP

## Key Decisions

<!-- Decisions that constrain future work. Add throughout project lifecycle. -->

| Decision | Rationale | Outcome |
|----------|-----------|---------|
| 主要用途：来料审查与报价优先，设计评审其次 | 用户在 init 访谈中选定；与 MVP 顺序（解析→audit→diff）一致 | — Pending |
| 公共接口与 maiyulao-cad 对齐（7 原语 + doctor / schema / mcp） | 同一产品家族，Agent 使用体验一致 | — Pending |
| 坐标采用整数纳米 | 消除浮点累积误差，保证确定性 | — Pending |
| 层识别 X2 / gbrjob 优先，文件名规则作后备并标注来源 | 结果可追溯，避免启发式静默误判 | — Pending |
| 单一 Rust 二进制，复用 maiyulao-cad 依赖栈 | 工具链一致，降低维护成本 | — Pending |

## Stakeholders

- AI Agent（主要调用方，经 MCP / CLI）
- PCB 来料审查与报价人员（第一场景）
- 硬件设计评审人员（第二场景）

---
*Last updated: 2026-12-24 after MVP delivery (S1–S3)*
