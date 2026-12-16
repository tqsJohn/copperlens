# Research Summary

> 项目：copperlens（greenfield，单一 Rust 二进制，CLI + MCP stdio，确定性 PCB 制造文件分析）。
> 输入：`STACK.md`（tech）、`ARCHITECTURE.md`（arch）、`FEATURES.md`（features）、`PITFALLS.md`（concerns）、`.workflow/project.md`。4 份文档齐全，无缺失输入。
> 本文只做综合，不引入新研究；最终取舍归 roadmap / planning。下文用 [S] [A] [F] [P] 分别指代 STACK / ARCHITECTURE / FEATURES / PITFALLS。

## 1. 执行摘要

- **解析器自研**：现有 Rust crate 的数值层都用 `f64`，没有 byte span，Excellon 缺省时还会静默套默认值，与"整数纳米 + 歧义必报"的约束冲突 [S F1]。现有 crate 只作参考或 dev-dependency。
- **两级模型**：L1/L2 产出保留 Gerber 语义的**有序**图形对象流（整数 nm、精确圆弧、未求值的 macro AST、显式极性和 SR）。近似只允许出现在 L3 几何层，并且必须量化报告误差界 [A F2–F5]。
- **全整数几何链路**：`Nm(i64)` → i_overlay 整数引擎（调用前自行做范围检查）→ 面积和叉积用 `i128`；三角函数统一用纯 Rust `libm`；关键 DFM 距离走解析几何 [S F2–F3][A F10][P N1–N3]。
- **歧义进入类型系统**：依赖未决歧义的数值一律返回 `Blocked` / `null`，附候选解释、后果预览和可复制的消歧参数；证据只用来给候选排序，不替代决定 [A F8][F F6][P E3]。
- **接口照搬家族模式**：静态 `CommandSpec` 表是单一事实源，同时投影出 CLI schema 和 MCP `inputSchema`；MCP 手写 JSON-RPC，配 clap 对拍测试；同时修复 maiyulao-cad 已知的 parity 缺陷 [S F7][A F1]。
- **差异化在于"确定性、可追溯、离线、显式歧义"**，不在检查项数量。DFM 阈值外置为 profile，并且依赖颜色、铜厚等板级参数 [F F3–F4]。
- **第一风险是 Excellon 格式推断**（PADS、Allegro、geda 等常缺单位或零省略声明），**第二风险是极性 / SR / AB / region 语义** [P Recs 1–2]。
- **写解析器之前必须先定数值策略**：基本单位、舍入规则、i32/i64、圆弧离散容差。四份文档都把它列为最高优先级的前置决策。

## 2. 技术栈（Technology Stack）

| 领域 | 推荐 | 版本 / License | 来源与备注 |
|---|---|---|---|
| Gerber RS-274X/X2、Excellon | **自研**（字节级 lexer → 命令流 → 对象流，整数 nm，带 span） | — / MIT | [S F1][A F2][P G/E] |
| `.gbrjob` | `serde` + `serde_json`，数值取原文后转 nm | 1.x / MIT OR Apache-2.0 | [S F2][P J2]；还需支持 Gerber 语法的 job（Eagle 9）[P J1] |
| 测试样例生成 | `gerber-types`（仅 dev-dep，用其 codegen） | 0.7.0 / MIT OR Apache-2.0 | [S F1] |
| 布尔运算 / stroke | `i_overlay` 整数 API，`MathMode::Integer` | 9.3 / MIT OR Apache-2.0 | [S F3]；是否启用 `allow_multithreading` 待 spike |
| 空间索引 | `rstar`，只用 `[i64;2]` AABB 做粗筛 | 0.14 / MIT OR Apache-2.0 | [S F4]；精确距离由自研整数原语计算 |
| 三角函数 | `libm`（或整数 CORDIC） | 0.2.16 / MIT | [S F2][A F10][P N3] |
| PNG / PDF | `tiny-skia` / `krilla` | 0.12 BSD-3-Clause / 0.8.2 MIT OR Apache-2.0 | [S F5]；`f32` 输入，必须先在整数域换算到像素空间；krilla MSRV = 1.92 |
| zip | `zip`，`default-features=false, features=["deflate"]` | 9.x / MIT | [S F6]；只在内存中读取 |
| CLI / JSON | `clap` 4 derive；`serde_json` + `preserve_order` | 4.x / 1.x | [S F7–F8] |
| MCP stdio | 手写 JSON-RPC 2.0（方案 A），复刻 `CommandSpec` | — | [S F7]；不依赖 `rmcp`，也不跨仓库依赖 maiyulao-cad 的 crate |
| 错误 | `thiserror` + typed `DiagCode` / `error_code` enum | 2.x | [S Recs][A F1, F8]；不采用字符串前缀分类 |
| 明确不用 | `lib_gerber_edit`（f64、静默默认、依赖 i_overlay 4.5）、`gerberx2`（不成熟、依赖重） | — | [S F1] |

工具链与 maiyulao-cad 对齐：edition 2021，`rust-version = "1.92"`，`warnings = "deny"`，release 用 `opt-level="z"` + `lto="fat"` [S F8][A F1]。

## 3. 跨文档共识（Key Decisions / Architecture Direction）

| 共识 | 支持文档 |
|---|---|
| 自研解析器；L1 禁止 `f64`；所有十进制字符串（坐标、AD 参数、SR I/J、gbrjob 数值）走同一个 decimal→nm 整数函数，禁止 `parse::<f64>()` 后再乘系数 | S F1–F2, A F3, P N1, P G13 |
| 整数几何用 i_overlay；进入布尔运算前平移到局部原点并**显式检查范围**（i32 引擎为 ±2^30 ≈ ±1.07 m @1 nm） | S F3, A F10, P N2 |
| 面积和叉积累加用 `i128`（鞋带公式），保证精确且并行求和确定 | A F3, P N2（S F2 用 i128 有理数求 macro 值） |
| 三角函数统一用纯 Rust `libm`，或对 0/90/180/270° 走精确分支；CI 在三平台做 golden 逐字节比较 | S F2, A F10, P N3 |
| 极性按**有序对象流**合成：按极性切换分段，段内 union，段间 union/difference；层级极性（FilePolarity）与对象级 LPD/LPC 是正交的两个字段 | A F6, P G11, F F4 |
| SR 和 macro 在解析层不展开、不求值；L3 展开时受预算约束 | A F5, P G13, P N7 |
| `CommandSpec` 静态表投影出 CLI schema 和 MCP schema，配 clap 1:1 对拍及 CLI/MCP 黑盒对拍；MCP 参数由 serde 反序列化为 typed Request | S F7, A F1, A Recs 4, F F5 |
| DFM 阈值外置为 profile（内置公开厂商档位并附来源 URL 和抓取日期，允许用户 JSON），按颜色、铜厚分档 | F F4, F Recs 3 |
| 层识别：X2 > gbrjob > 文件名；来源冲突时输出 conflict 诊断，**不静默覆盖**；厂商命名规则放在独立模块或 crate，并标注 `source` | project.md, A F7, F F3, P G21/Z2 |
| 确定性：输出容器用 `BTreeMap` / 排序 `Vec`；并行只用 map+collect；L0 按归一化路径排序；同一输入跑 N 次比较哈希 | A F10, P N6 |
| 安全与预算从第一版实现：zip 在内存中读取、限制条目数/大小/压缩比/嵌套深度；永不执行 `%IF`；SR、AB 嵌套、宏深度都设预算 | S F6, A F2, P Z5/G22/N7 |
| 按内容嗅探格式，扩展名只作参考 | A F2, P Z1 |
| measured 与 declared（gbrjob）分开输出，两者不一致本身就是审查发现；gbrjob 中缺失的字段视为 `absent`，不能当作 `false` | F F1–F2, P J4 |

## 4. 核心功能与分期（Core Features，概要）

- 阶段 1：`inspect`、`measure`、`render`，加上基础 `query`（按 layer/role/bbox/aperture/tool 查询，稳定分页），以及 `doctor` / `schema` / `mcp`。验收面是 F1 中"必备"行：层数、外形、最小线宽/线距、最小孔（via/PTH/NPTH）、孔数、槽孔、环宽，以及 gbrjob 板厚和表面处理的透传 [F F5, Recs 1–2]。
- 阶段 2：`audit` + `annotate`（基于 findings 结构）[F F5]。阶段 3：`diff` + X2 net/元件 `query` [F F5]。
- 注：project.md 的 MVP 顺序中没有写 query 的分期；在阶段 1 加入基础 query 是 [F] 的建议，依据是 sibling 合约"inspect 汇总的内容可以无损取回"。

## 5. 冲突与张力（Conflicts & Trade-offs）

1. **i_overlay 越界行为的描述互相矛盾**：[S F3] 和 [A F10] 引用 README 原文"Integer input bounds are not checked at runtime"，意思是越界会静默溢出或出错；[P N2] 引用 docs.rs "Infallible APIs panic on invalid bounds"，建议只用 fallible API。两者结论一致的部分是"调用前必须自行检查 bbox"。分歧在于是否存在可依赖的 fallible API，以及它覆盖哪些操作。**建议**：用 spike 验证，在此之前按"不检查"做最坏假设（MCP 服务不能 panic）。
2. **舍入规则**：[A F3] 主张"半值远离零"，[P N1] 主张 `round-half-even`（i128）。[S F2] 只要求"确定性舍入 + `rounding_applied` 标注"。三份文档都要求全局只有一个换算函数。舍入误差上界：坐标 ≤0.4 nm [S]，含任意精度 AD 参数时 ≤0.5 nm [A]。**需要在 planning 中二选一**。
3. **更细单位的取值**：[S] 提 0.2 nm 或 0.1 nm；[A] 提 0.1 nm 或 1 pm，外加"双轨 RawCoord"方案 C；[P] 提 0.1 nm。见 §6 D1。
4. **gbrjob 数值读取**：[S F2] 推荐 `raw_value`，并警告 `arbitrary_precision` 是全局特性、会改变整个二进制中 `Number` 的行为；[P J2] 把两种做法并列。**建议**采用 [S] 的 `raw_value`。
5. **gbrjob 嗅探**：[A F2] 只按 JSON `Header.GenerationSoftware` 嗅探，会漏掉 [P J1] 指出的 Eagle 9 Gerber 语法 job 文件。L0 嗅探规则需要补上首字节判别（`{` 对比 `G04`/`%`）。
6. **Excellon "厂商约定"的地位**：[P E1] 把格式推断写成三步"显式声明 → 带来源标注的厂商约定 → ambiguous"，第二步可能被理解为自动采纳；同文 [P E3]、[A F8] 和 [F F6] 都要求证据只用于排序，`chosen=null`。这与约束"不得擅自套用默认值"直接相关。见 §6 D4。
7. **诊断分级和 code 命名不统一**：[A F8] 用 `Error|Ambiguity|Warning|Info` 和 snake_case（`excellon_units_ambiguous`）；[F F6] 用 `ambiguous|invalid|degraded` 和 UPPER_SNAKE（`EXCELLON_UNITS_UNDECLARED`）；[P] 用 info/deprecated/ambiguous/unsupported/conflict/resource-limit。需要统一成一个 `DiagCode` enum 和一套 severity，`conflict`、`unsupported`、`resource-limit` 都应有明确归属。
8. **溯源 source 枚举不全**：[A F7] 的 `LayerIdentity.source` 只有 X2/GbrJob/ExcellonHeader/NamingRule/UserOverride/Unknown；[F F3] 有 `xnc | header | heuristic`；[P] 有 `comment-x2`、`sidecar:<path>`，以及 G04 元数据（Allegro 只能靠它识别层）。需要合并。
9. **歧义输出形状**：[A F8] 用 `ResultValue::{Known, Blocked}` + 单个 `override_arg`；[F F6] 用 `null` + `affected_outputs[]` + `candidates[].consequence` + 同时给出 CLI 和 MCP 形式的 `resolve_with`。两者方向一致、可以合并，但字段要以一处为准。
10. **弃用的 image 命令**：[A F5] 写"接受并记 `deprecated_construct`"；[P G1] 细化为"取默认值记 info，取非默认值报 ambiguous/unsupported，不自行变换"；[F F6] 把"按旧语义应用"列为候选之一。**建议**以 [P G1] 为准（证据来自 GS §8.1）。
11. **规范版本基线**：[P] 的证据基于 Gerber 规范 **2024.05**；[F] 确认最新版是 **2026.05**；[S] 指出 `gerber_parser` 参照的是 2024.05。章节号和新增弃用项可能有偏差，需要对照 2026.05 核对。
12. **铜面积的优先级**：project.md 把铜面积列为 measure 的必备项；[F F1] 认为它在打样报价中可能用不到 [未核实]，更适合作为差异点。分期不受影响，但会影响阶段 1 的验收权重。
13. **跨文档互相回答的问题**（不算冲突）：[A] 未决的"SR 内 LPC 作用范围"和"AB 极性继承"，[P G13/G14] 已根据 GS 2024.05 §4.11–4.12 给出答案（block 内的 clear 会清除 block 外已有对象，展开顺序是先 Y 后 X；在 LPC 下 flash block 时极性翻转并逐层传递）。[F] 标为 [未核实] 的 Excellon `LZ` 语义和 `;FILE_FORMAT=` 注释，[P E2/E8] 已用 gerbv、gerbonara 的证据证实。这些仍需对照 2026.05 复核。

## 6. 待决事项（Unresolved Questions，供 roadmap / planning）

| # | 决策 | 选项 | 支持文档 |
|---|---|---|---|
| D1 | **基本长度单位** | (a) 1 nm，inch 6 位小数做确定性舍入并标注 `rounding_applied` / `coord_quantized_inch_6dec`；(b) 0.1 nm（或 0.2 nm / 1 pm）精确表示；(c) `Nm` 加上保留原始 token 的双轨 `RawCoord` | (a)：S F2 默认、A F3 倾向 A+C、P N1 选项 A；(b)：S F2、A 选项 B、P N1 选项 B（都指出必须用 i64，面积要用 i128）；(c)：A F3。前提数据（真实来料中 MOIN + 6 位小数的比例）[S][P] 都未统计 |
| D2 | **舍入模式** | 半值远离零 vs round-half-even | A F3 vs P N1 |
| D3 | **i32 vs i64 几何引擎** | (a) i32 + 每层平移到局部原点（1 nm 下跨度约 2.1 m；选 0.1 nm 时不可行）；(b) i64，省掉平移，有性能代价但未量化 | S F3（两者并列，需实测）、A F10（i32 + 检查，超界改用 i64）、P N2（检查范围，规模 10^5–10^6 边时 i64 的性能需 spike）。D1 选 (b) 时只能选 i64 |
| D4 | **"明确声明"的边界（自动消歧）** | (a) 只有文件内标准声明（M48 头 `INCH/METRIC`、`LZ/TZ`、X2/XNC `#@!` 属性）才能填 `chosen`；(b) 生成软件的格式注释（`;FILE_FORMAT=`、`;FORMAT={...}`、`;TYPE=PLATED`、`Holesize`）和同 zip 中的旁路文件（Allegro `nc_param.txt`、Zuken log）也算声明，并标 `source`；(c) 跨文件几何印证（孔心与焊盘重合率）超过阈值时自动采纳，标 `EvidenceInferred` | (a)：F F6（只有明确声明才填 `chosen`）、A F8（证据不替代决定）、P E3（不自动选定）；(b)：P E1 第二步、P E4（`source=sidecar`）、P E12（对注释做结构化提取）；F 的 Open Q 把它列为待决产品决策；(c)：A Open Q（需要显式定义阈值）；F 建议几何印证至多影响 `confidence`。另外，sibling 的"≥2 个独立来源互相印证才给 high"口径可以复用 [F F6] |
| D5 | **圆弧离散容差策略** | (a) i_overlay CORDIC，按 sagitta 上界反推 `ArcOptions::max_step`；(b) 自研 sagitta 展开；输出方面：单值 + `flatten_tolerance_nm` / 误差上界，或者面积区间 `{lower, upper}`、单向（内接或外扩）离散；audit 在"阈值 ± 不确定带"内判为 `uncertain` | S F3（默认 0.35°，在 r=5 mm 时弦高约 23.5 nm，误差随半径增大）、A F4（ε 写进 `ToleranceProfile`，给出上下界）、P N4（给出段数和面积误差公式以及 uncertain 带）。三者都同意：线距和环宽优先走解析几何。默认 ε 值未定 |
| D6 | **macro 求值** | exact rational（i128，或按 P 所说用 BigInt）后一次舍入 vs f64 求值后一次舍入 | S F2、P G8 倾向 rational；A F5 两者并列，需要用 KiCad RoundRect 等样例评估 |
| D7 | **crate 布局** | S1 单 crate；**S2 中粒度虚拟 workspace**（`model / formats / naming / geom / engine / spec / bin`，由编译期保证依赖方向）；S3 细粒度。render 是否单独拆成带 feature 门控的 crate 另行决定 | A F9 推荐 S2（依据：maiyulao 最终被迫拆出 `cad-kernel`）；S F7 支持把 `CommandSpec` 拆成独立 crate |
| D8 | **测试 fixture 许可** | (a) 只放自行生成的样例（`gerber-types` codegen；用 `kicad-cli` 从自有 MIT 设计导出；按语义手写最小样例）；(b) 另外 vendor MIT/BSD/CC0/CC-BY（附署名）的公开样例；(c) copyleft 和未声明许可的样例作为外部 opt-in 语料（下载脚本 + SHA-256 + 逐文件 LICENSE）；gerbv 只作为可执行 oracle 运行 | S F1（codegen）、P L1–L6（(a)+(b)+(c) 组合，并加 PII 扫描）。需要确认 CC-BY 是否符合 project.md 中"宽松许可"的含义；Ucamco 规范示例不得逐字复制 |
| D9 | **MCP `outputSchema` / `structuredContent`** | A：不支持（沿用 2024-11-05 基线）；C：用 `schemars` 1.x 由输出结构体生成 `outputSchema`（两套 schema 来源靠测试保持同步）；或者手写 | S F7、S Open Q；A 提到 MCP `elicitation/create` 兼容 schema 是可选增强 |
| D10 | `allow_multithreading` 是否启用 | 视同输入多次运行的哈希对比 spike 结果而定；必要时显式使用单线程 `Solver` | S F3、A F10 |
| D11 | 铜到外形阈值（Gerber 中无法区分 V-cut 和铣边） | profile 参数 vs 用户声明 | F F4、F Open Q |
| D12 | L2 中 `Stackup/Netlist/Components` 在 MVP 中是否只作为 `Option` 占位 | 占位不消费 vs 阶段 1 query 就消费 | A Open Q |
| D13 | license 声明工具 | `cargo-about` / `cargo-deny`（tiny-skia 是 BSD-3-Clause） | S Open Q |

## 7. Phase 1（解析）的首要陷阱与预防（Risk Mitigation）

| 陷阱 | 预防 | 来源 |
|---|---|---|
| Excellon 缺少单位、零省略或位数声明（PADS 只有 `%`，没有 M48） | 输出 {unit × zeros × digits} 候选和排序证据；`chosen=null`；受影响字段 `Blocked`；合成"去头"样例，期望输出诊断 | P E1/E3, A F8, F F6 |
| Excellon `LZ` 的含义与 Gerber `L` 相反 | 用常量表固定映射；为 `METRIC,LZ` + `;FILE_FORMAT=4:4` 写 fixture | P E2 |
| 带小数点的值被二次缩放；`000.000` 后缀与 `FILE_FORMAT` 冲突 | 出现 `.` 就按 decimal 解析；两处声明冲突时报错 | P E7/E8 |
| 槽孔被静默跳过（G85、M15/M16 route、Siemens 裸坐标） | 实现或报 unsupported；按 tool 分别统计 hit 和 slot | P E9 |
| PTH/NPTH 混在同一文件 | 镀铜状态三值（plated / non-plated / unknown）并带来源 | P E10, F F1 |
| 缺少 FS/MO；低分辨率 FS；坐标被放大或缩小 10^n 倍 | 缺少时报错，不用默认值；冲突时报错；小数位 <6 记 info | P G15 |
| 弃用的 IR/IP/MI/SF/OF、G54/G55、G70/G71、G91 | 白名单 + 分级诊断；`IPNEG` 一律报 ambiguous，measure 拒绝给出该层面积 | P G1–G3 |
| G74 单象限、缺少 G74/G75、圆心偏差 | i128 比较半径平方选圆心；记录 deviation；端点距离 <1 µm 的 G75 弧报 ambiguous | P G4–G5, A F4 |
| modal D01、首条坐标缺轴、语法变体 | 只在 D01 之后按 D01 处理；其他情况报 ambiguous；lexer 对数字宽度宽容并记录变体 | P G16–G17 |
| 注释形式的 X2（`G04 #@!`，Eagle 在其中放不成对的 `%`） | lexer 不把 G04 内的 `%` 当作分界；标注 `source=comment-x2` | P G20 |
| X2 属性快照时机（TA 在 AD/AB 时被快照；TD 不删除 file 属性） | 属性字典 intern 为 `AttrSetId`，为 TA→AD→TA 修改→AD 的序列写 fixture | P G19, A F7 |
| macro 中的大写 `X`、`0` 注释原语、除法 | 只建 AST；`X` 和 `x` 都接受并记 info | P G8, A F5 |
| region 用的 aperture 未定义（Zuken D10） | region 内不要求当前 aperture 已定义 | P G7 |
| gbrjob：Gerber 语法、`f64` 精度、`Path` 大小写和分隔符 | 首字节嗅探；`raw_value`；先精确匹配再做大小写不敏感匹配并告警 | P J1–J3, S F2 |
| zip：bomb、slip、嵌套、`__MACOSX`、文件名编码、夹带非制造文件 | 只在内存中读取并设预算；SHA-256 去重；记录原始文件名字节；按内容嗅探 | P Z1–Z6, S F6 |
| 元数据中的 PII（`TJ.B_Owner`、`C:/Users/...`） | 输出中默认脱敏；fixture 入库前做 PII 扫描 | P J5/L5 |

## 8. 源文档中的未核实条目

明确标注 [未核实] 的条目（均来自 [F]）：
1. 铜面积和覆铜率在打样报价中通常不用、在量产 CAM 中常见（F1）。
2. Gerber Job 2020.08 中 `Finish` 的合法枚举值及其他可选字段（F2）。
3. X2 属性细节（文件级、aperture 级、对象级、元件属性），以 2026.05 原文为准（F2）。
4. 厂商在线 DFM（JLC、PCBWay、HQDFM）的具体检查项清单（F3）。
5. Genesis/InCAM、UcamX 的能力细节（F3）。
6. 酸角的角度阈值（F4）。
7. IPC-6012 Class 2/3 的环宽和破环判定（F4）。
8. Excellon `LZ` 与 Gerber `FSL` 语义相反（F6）。[P E2] 已用 gerbv 和 gerbonara 证据证实。
9. `;FILE_FORMAT=` 格式注释（F6）。[P E8] 已用 Altium 和 EasyEDA 样例证实。
10. 弃用的 image 命令（IP/MI/SF/OF）的规范旧语义（F6）。[P G1] 依据 GS 2024.05 §8.1 部分回答。

其他标为"需验证 / 推断 / 未统计"的条目（[S][A][P]）：
- Gerber 2026.05 相对 2024.05 的变更和章节号偏移；gbrjob 规范的最新版本号 [S][P]。
- 各 EDA 的默认 FS（Altium inch 2:5、KiCad mm 4.6）未逐家核实；MOIN + 6 位小数在来料中的占比 [S][P]。
- 旧版 Eagle 的 `.cmp/.sol/.drd` + rack 文件、Altium 旧版是否输出 `G54`、ZIP 文件名使用 GBK 的实际情况 [P Z2/Z4]；gbrjob `Path` 的大小写和分隔符问题（推断）[P J3]；文件内容编码问题（推断）[P Z6]。
- i_overlay 的 i32 与 i64 性能对比、`allow_multithreading` 是否逐字节确定、fallible API 的覆盖范围 [S][A][P]。
- 没有 G74/G75 的文件在主流 CAM 中默认按哪种模式处理；`IPNEG` 和负片平面层在当前来料中的常见度 [P]。
- SR/AB 极性规则已由 [P] 按 2024.05 给出，但 [A] 称未逐条核对规范原文。

## 9. 对 roadmap 的启示（只是排序提示，不是 roadmap）

- **先决策，后解析**：D1–D4 和 D6 必须在第一行解析代码之前定下来，因为它们决定 `Nm` 类型、i_overlay 引擎、JSON 数值格式和 Excellon 诊断语义。D3、D10 和 i_overlay fallible API 的问题适合放进一个早期 spike 一起回答。
- **骨架先行**：虚拟 workspace（若选 S2）、`DiagCode` / `ResultValue` 诊断模型、`CommandSpec` + CLI/MCP 对拍、确定性测试基线（多次运行哈希比较 + 三平台 CI）、预算和安全框架，宜在首个里程碑同时建立，避免重演 maiyulao 的适配层膨胀和后期拆 crate [A Recs 3–6]。
- **fixture 管线要早于解析器**：D8 的许可策略和 PII 扫描需要先确定，因为每个陷阱都要对应最小样例；codegen 和 `kicad-cli` 导出可以与解析器并行开发。
- **阶段 1 内部的建议顺序**：L0 ingest/zip → Gerber 和 Excellon 两个解析器（可以并行）以及 gbrjob → L2 模型与层识别（naming 隔离）→ L3 展开与极性合成 → inspect/render → measure（线距和环宽工作量最大，优先走解析几何）→ 基础 query。
- **阶段 1 的验收应包括"拒绝出数"**：去头 Excellon、`IPNEG`、无效 region 等样例必须得到诊断而不是数值。这与正常值测试同等重要。
- **阶段 2（audit + annotate）的前置条件**：profile 格式、D5 的不确定带语义、D11，以及厂商阈值的复核（§8 第 4、6、7 条）。
- **阶段 3（diff + X2 query）**依赖 X2 属性快照的正确性和 D12；IPC-2581 / ODB++ 只在 L1 预留 importer 接入点，L2 中的 stackup、netlist、components 保持为 `Option` [A F2]。

## 10. Architecture Template Evidence

`architecture_template_evidence`（原样保留自 ARCHITECTURE.md，按 `template_id` 去重后只有 1 条；其他文档没有提供模板证据）：

```json
{
  "architecture_template_evidence": {
    "status": "loaded",
    "query": "pcb gerber",
    "templates": [
      {
        "template_id": "arch-tpl-automotive-ee",
        "title": "车载电子电气(E/E)架构模板",
        "source": "arch-kb",
        "kind": "template",
        "source_ref": "templates/automotive-ee/README.md",
        "load_command": "maestro load --type template --id arch-tpl-automotive-ee",
        "reference_only": true,
        "disposition": "rejected",
        "applies_to": [],
        "rationale": "模板面向车载 ECU / 总线 / OTA 分布式系统，与“离线、确定性的制造文件解析 CLI/MCP 工具”在问题域和约束上都不重合；仅因关键词“电子”命中。另一命中 arch-tpl-system-prompt-architecture（query: architecture layering）同样无关，未加载。"
      }
    ]
  }
}
```
