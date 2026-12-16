# Architecture Research

> 视角：`arch`。项目：copperlens（greenfield，尚无源码）。
> 输入：`.workflow/project.md`、`docs/idea.md`；只读参考 `~/code/cad/maiyulao-cad`（下文简写为 `MYL/`，即 `/home/chaos/code/cad/maiyulao-cad/`）。
> 本文只提供选项与权衡，最终取舍归 roadmap / planning。

## Summary

copperlens 的核心矛盾是：**解析必须精确、无损，而分析（布尔运算、圆弧离散、渲染）不可避免要引入近似**。因此建议采用“两级模型”：解析层产出保留 Gerber 语义的**有序图形对象流**（整数 nm、精确圆弧、未求值的 aperture macro、显式极性与 step & repeat），几何内核再按需把它展开为整数多边形，并在每个结果上报告误差界。IPC-2581 / ODB++ 的 feature（line / arc / pad / surface + 极性）可以无损映射到同一对象流，所以接入点放在“format importer → board model”这条边界上。maiyulao-cad 中可以直接借用的有：单一 `CommandSpec` 注册表（CLI schema 与 MCP `tools/list` 同源）、非阻塞的 elicitation 歧义信封、`DegradationMeta`，以及“内核物理隔离为独立 crate”这一演进教训。需要规避的是按字符串前缀分类错误，以及过大的 bin / MCP 单文件。确定性方面，最大的风险点在于 f64 超越函数的跨平台差异、HashMap 迭代顺序和并行浮点归约。i_overlay 原生支持 i32 / i64 整数引擎，整个几何链路可以保持全整数。

## Findings

### F1. maiyulao-cad 的分层与可复用约定（证据）

| 方面 | maiyulao-cad 做法 | 证据 | 对 copperlens 的意义 |
|---|---|---|---|
| Workspace 形态 | 主 crate 兼 workspace 根（`rust/cadpeek_rs`），子 crate 放 `rust/crates/*`，`default-members = ["."]` | `MYL/rust/cadpeek_rs/Cargo.toml:1-10` | 能用，但根目录不直观；copperlens 是 greenfield，可以改用虚拟 workspace |
| 内核隔离 | `cad-kernel` 声明“ZERO dependencies on domain packs”，靠 Cargo 编译期保证 | `MYL/rust/crates/cad-kernel/src/lib.rs:1-6` | 直接对应“厂商命名规则不进入解析 / 几何内核”这条约束 |
| 隔离的演进史 | 早期靠 Python 脚本扫源码（禁止 `domains::`、CJK 字面量、厂商前缀），到 p2 阶段才要求“Physical `cad-kernel` crate” | `MYL/scripts/ci/verify_architecture_gates.py:1-30` | 说明仅靠模块边界和脚本闸门不够，最终还是走到了 crate 边界。greenfield 应一开始就按 crate 切分 |
| 命令单一真相源 | `CommandSpec`/`ArgSpec` 静态表，同时生成 CLI schema、MCP `inputSchema`，并有 `verify_cli_mcp_flag_parity` | `MYL/rust/crates/cad-plugin-api/src/command_spec.rs:1-10,135-160,246-263,1910` | 可整体照搬（schema 反射一致性） |
| 共享执行层 | `command_dispatch.rs` 用 typed Request + 同一 handler，供 Clap 与 JSON-RPC 两个适配器共用 | `MYL/rust/cadpeek_rs/src/command_dispatch.rs:1-10` | 照搬；但要从第一天起覆盖**全部**命令 |
| 反例：适配层膨胀 | bin 5714 行，`mcp_stdio.rs` 3313 行，每个 `tool_*` 各自手写参数解析（`opt_str/opt_f64...`） | `MYL/rust/cadpeek_rs/src/mcp_stdio.rs:755-830`；`wc -l` | 改为让 Request struct 由 serde 反序列化（MCP），并与 clap 派生共用同一校验 |
| 反例：已知 parity 缺陷 | 测试头注释列出已知缺陷：profile 只影响 `tools/list`；`--save-context` 在参数校验之前就写盘；BOM 首行会让会话挂起 | `MYL/rust/cadpeek_rs/tests/cli_mcp_parity.rs:1-10` | 作为 copperlens MCP 实现的反面检查清单 |
| 错误分类 | `classify_error_message(msg: &str)` 按字符串前缀映射 `error_code` | `MYL/rust/cadpeek_rs/src/error_classify.rs:38-60` | 反例：copperlens 应使用 typed error enum，避免回溯解析字符串 |
| 降级元数据 | `DegradationMeta{degraded, degraded_reasons}`，以 `serde(flatten)` 嵌入，保持不变式 `degraded == !reasons.is_empty()` | `MYL/rust/crates/cad-kernel/src/degradation.rs:1-16` | 可借用这一不变式；reason 应改为 typed code 而不是自由字符串 |
| 歧义信封 | `ElicitationEnvelope`：`blocking=false`、每次最多 3 个问题、每个问题带 recommended option / posterior / evidence，以及 MCP flat `requested_schema`；没有歧义时返回 `None` | `MYL/rust/crates/cad-plugin-api/src/elicitation.rs:1-13,56-104,162-245` | 与“歧义宁可报告”的理念一致，可直接复用协议形状 |
| 误差报告 | 布尔运算结果附带 `OverlayError`（grid step、采样面积误差界、不可用原因） | `MYL/rust/cadpeek_rs/src/scene_ir/overlay_error.rs:1-15` | 结果携带误差界的先例；copperlens 应在 measure 输出中以 nm 报告 `error_bound` |
| 资源预算 | `OverlayBudget`（点数预算，原子计数） | `MYL/rust/cadpeek_rs/src/scene_ir/overlay_budget.rs` | zip bomb、超大 SR 展开同样需要预算 |
| 并行保序 | `par_iter().map().collect()` 后按 job 顺序 zip | `MYL/rust/cadpeek_rs/src/scene_ir/overlay_groups.rs:182-196` | 用 collect 保证结果顺序，不使用并行归约 |
| 确定性测试 | 跨进程字节确定性测试（PDF/JPG 不含时间戳），并清除环境变量（hermetic） | `MYL/rust/cadpeek_rs/tests/cli_render_determinism.rs:1-25` | 照搬测试模式 |
| 工具链 | edition 2021、rust-version 1.92、`[lints.rust] warnings="deny"`、release `opt-level="z"`+`lto="fat"` | `MYL/rust/cadpeek_rs/Cargo.toml` | 保持一致 |
| JSON 键序 | `serde_json` 开启 `preserve_order` | 同上 | 输出键序稳定 |

### F2. 建议分层（数据流方向单向）

```
L0 ingest      FileSet（目录 / zip 虚拟文件系统）→ 内容嗅探 → SourceFile{id, bytes, path, sha}
L1 formats     gerber(RS-274X/X2) | excellon | gbrjob | [ipc2581] | [odbpp]
               每个都实现 Importer：sniff() + import() → FormatDoc + Diagnostics
L2 model       format-neutral BoardModel：LayerSet、GraphicsStream（有序对象流）、
               DrillSet、Attributes、Stackup?、Netlist?、Components?、Provenance
   identify    层识别编排：X2 TF.FileFunction > gbrjob FilesAttributes > [naming 插件]
   naming      厂商文件名规则（Altium/KiCad/Eagle），独立 crate，只依赖 model 的枚举
L3 geom        展开（aperture/macro/SR/block → 整数多边形）、布尔（i_overlay）、
               空间索引（rstar）、解析距离（segment/arc/circle 精确距离）
L4 analysis    inspect / query / measure / audit / diff（纯函数：BoardModel → Report）
L5 output      JSON Report（serde）、render（tiny-skia PNG / krilla PDF）、annotate
L6 frontends   CommandSpec 注册表 → clap CLI + MCP stdio + schema + doctor
```

各层职责要点：
- **L0** 负责路径安全（zip-slip、符号链接）、解压预算（文件数、总字节、压缩比）和稳定排序（按归一化路径的字节序排序，不依赖文件系统枚举顺序）。嗅探依据内容而非扩展名：Gerber 看 `%FS`/`G04`/`%TF`，Excellon 看 `M48`，gbrjob 看 JSON `Header.GenerationSoftware`；无法识别的文件给出诊断。
- **L1** 只做“文本 → 语义命令”的解释，**禁止 f64**。坐标由十进制字符串直接按 `FS` 格式转成整数 nm（见 F3）。解析器不知道任何厂商命名规则。
- **L2** 是整个系统的“稳定 ABI”：所有分析只读 L2/L3，不回看源文本。
- **L3** 是唯一允许引入近似的地方，并且必须把近似量化后输出。
- **IPC-2581 / ODB++ 接入点**：在 L1 新增 importer 即可。ODB++ 的 feature 类型（L line、A arc、P pad + symbol、S surface、极性 P/N、step-repeat）与 Gerber 的 D01 / 圆弧 / D03 + aperture / G36 region / LPD,LPC / SR 一一对应；IPC-2581 同理（Features + Padstack + Step）。两者还自带 stackup、netlist、components，所以 L2 中这些结构必须是 `Option`，**不能**假设只有 X2 能填充。Gerber 路线下这些信息来自 X2 `TO`（.N/.P/.C）和 gbrjob `MaterialStackup`。

### F3. 坐标类型：整数 nm 的一个精度陷阱

- Gerber 推荐 mm、6 位小数，1e-6 mm = 1 nm，可精确表示。
- **但英制 6 位小数（`%FSLAX26Y26*%` + `%MOIN*%`）的最小单位 1e-6 in = 25.4 nm，不是整数 nm**。英制 5 位小数（254 nm）和 4 位小数（2540 nm）都是整数。Excellon 常见的 inch 2.4 也没有问题。
- Gerber 现行规范只允许绝对坐标（G91 增量模式已废弃），所以每个坐标独立换算，**不存在累积误差**；inch 2.6 的单点舍入误差 ≤ 0.5 nm，远低于任何 DFM 公差（µm 级）。真正的累积风险来自 Excellon 增量模式（`ICI`）和 Gerber 遗留的 G91，这两种情况必须先在原始文件网格（整数）上累加，最后再换算。

选项：

| 选项 | 内容 | 优点 | 缺点 |
|---|---|---|---|
| A. `Nm(i64)`，1 nm | 符合约束原文；英制 6 位小数四舍五入，记录 info 级诊断 `coord_quantized_inch_6dec` | 简单；1 m² = 1e18 nm²，面积仍落在 i64 范围（9.2e18） | 英制 6 位小数不是位精确 |
| B. 基本单位 0.1 nm 或 1 pm | 英制、公制所有合法格式都精确 | 完全无损 | 面积必须用 i128；进入 i_overlay i32 引擎前要缩放；与约束字面不符 |
| C. 双轨：保留 `RawCoord{value:i64, grid:FormatSpec}` + 派生 `Nm` | 源值无损，可回溯 | 无损且可审计 | 类型更多，需要约定由哪一层使用哪种坐标 |

倾向 A + C 的折中：模型统一使用 `Nm(i64)`；Provenance 保留原始 token 的位置，可以回溯；换算规则（半值远离零的舍入）全局只有一个函数。是否允许这 ≤0.5 nm 的舍入，需要 planning 确认（见 Open Questions）。

其他数值：
- **Aperture 尺寸与 macro 参数**是十进制数（如 `%ADD10C,0.1524*%`），应在解析时用十进制字符串转整数，不经过 f64 `parse()`。
- **角度**（polygon 旋转、macro 旋转、`LR`）只能以“十进制度数”精确保存，在 L3 求值时才进入三角函数。
- **面积 / 叉积**用 i128（鞋带公式），保证精确且满足结合律，使并行求和结果确定。

### F4. 圆弧：精确保存 vs 离散

- **L2 保存精确圆弧**：`Arc{start, end, center: Point<Nm>, dir: Cw|Ccw, full_circle: bool}`。多象限模式（G75）下起点等于终点表示整圆；单象限模式（G74，已废弃，但旧文件中仍会出现）的 I/J 不带符号，需要在 4 个候选圆心里按确定规则选出唯一 ≤90° 的弧，若无法唯一确定则输出歧义诊断。
- 圆心到起点、终点的半径不一致时（Gerber 允许少量偏差），输出带 `delta_nm` 的 warning；偏差超过阈值则升级为 error。
- **离散只在 L3 进行**，并采用显式容差策略：
  - 以弦高（sagitta）ε 为参数，由 ε 和半径推出分段数，**确定性地**生成顶点；
  - ε 作为 `ToleranceProfile` 的一部分出现在每个输出的 `meta` 中（可以参考 maiyulao 的 `OverlayError`）；
  - 离散一律向外或向内（例如铜面积取内接、线距取外扩），或者同时给出上下界 `area_nm2: {lower, upper}`，不给出“看起来精确”的单值。
- **关键测量尽量走解析几何**：线宽 / 线距 / 环宽中最常见的情形是“圆形 aperture 画线段”（即胶囊体）、圆弧带和圆形焊盘，它们之间的距离可以精确计算（segment-segment 距离减半宽之和），离散多边形只作为通用兜底。这样 audit 的最小线距不受 ε 影响。

### F5. Aperture / macro / block / step & repeat 表示

```text
ApertureDef =
  | Circle   { d: Nm, hole: Option<Hole> }
  | Rect     { w, h, hole }   | Obround { w, h, hole }
  | Polygon  { outer_d, vertices: u8, rot: Decimal, hole }
  | Macro    { macro_id: MacroId, params: Vec<Decimal> }   // 实例 = 模板 + 实参
  | Block    { objects: Range<ObjId> }                    // AB 块 aperture

MacroTemplate = { name, body: Vec<MacroStmt> }  // AST：变量赋值、表达式、primitive
MacroStmt = Assign(var, Expr) | Prim { code: 1|4|5|7|20|21|..., exposure: Expr, args: Vec<Expr>, rot: Expr }
```

- 解析层只建 AST，不求值，从而满足“解析层无浮点”。macro 表达式含有除法，结果可能是无限小数；求值放在 L3，规则为“exact rational（i128 分子/分母）→ 最终一次舍入到 nm”，或者 f64 求值后一次舍入（单次误差 ≤0.5 nm，不累积）。两种做法需要在 planning 中选定。
- macro primitive 自带 exposure on/off，即 aperture 内部有局部极性；展开时它在 aperture 内部先合成，再整体套用当前对象的 LPD/LPC。
- 实例展开结果按 `(MacroId, params)` 精确键缓存（BTreeMap 或排序 Vec），保证确定性。
- 废弃 primitive（2、22、6 moiré）以及标准 aperture 的 hole：解析阶段接受，但给出 `deprecated_construct` 诊断，不静默丢弃。
- **Step & Repeat**：L2 保存 `SR{ block: Range<ObjId>, nx, ny, dx: Nm, dy: Nm }`，不在解析阶段展开；L3 展开时受预算限制（nx×ny×对象数）。**SR 内 LPC 对相邻副本的作用范围需要对照规范与样例确认**（Open Question）。
- **Load transforms**：`LM`（镜像）、`LR`（旋转）、`LS`（缩放）属于图形状态，作用于其后的 flash / draw。L2 中每个对象记录生效的 `ApertureTransform`，L3 再负责实际变换。

### F6. 极性叠加（LPD/LPC）

- Gerber 图像的语义是**按顺序叠加**：dark 对象加入，clear 对象擦除**它之前**已有的内容。因此 L2 的单层数据必须是 `Vec<GraphicsObject>`（顺序有语义），每个对象带 `polarity`，绝不能存成无序集合。
- L3 的合成算法：把连续同极性的对象分为一组（run），组内先做 union，组之间做 `acc = acc ∪ run` 或 `acc = acc − run`。这与逐个对象叠加等价，但布尔运算次数从 O(n) 降到 O(极性切换次数)。
- `TF.FilePolarity,Negative`、gbrjob 的 `FilePolarity`（阻焊等负片层）属于**层级**极性，与对象级 LPD/LPC 是两个正交的字段，L2 需要分开保存。
- ODB++ / IPC-2581 的 feature 级 P/N 极性也映射到同一机制。

### F7. Provenance（溯源）

```text
SourceFileId(u32)            → FileTable[...]{ normalized_path, sha256, archive_member? }
Span { file: SourceFileId, line: u32, col: u32, byte: u32 }
GraphicsObject { kind, polarity, aperture?, transform, attrs: AttrSetId, span: Span }
LayerIdentity {
  function: LayerFunction (Copper{L1..}, SolderMask{Top}, Legend, Paste, Profile, Drill{Plated|NonPlated, span}, ...),
  side, polarity,
  source: X2FileFunction | GbrJob | ExcellonHeader | NamingRule{ vendor, rule_id } | UserOverride | Unknown,
  confidence: Certain | Heuristic,
  conflicts: Vec<DiagId>    // 例如 X2 与 gbrjob 不一致
}
```

- X2 属性字典是一种“当前状态”：`TA`/`TO` 设置、`TD` 删除，每个对象继承创建时的属性快照。实现上应把属性快照 intern 为 `AttrSetId`，避免每个对象复制一份 map。
- 来源优先级固定为 X2 > gbrjob > 文件名规则。多个来源冲突时**不静默选一个**，而是输出冲突诊断，并按优先级给出 recommended 选项。
- 输出中每个 finding 和测量值都能回溯到 `(file, line)`，annotate 也基于这一信息定位。

### F8. 诊断 / 歧义模型（所有命令共享）

建议的 typed 结构（借鉴 maiyulao 的信封形状，但不采用字符串分类）：

```text
Diagnostic {
  id: DiagId,                 // 稳定排序键（code + span），不依赖运行顺序
  code: DiagCode,             // enum，序列化为稳定的 snake_case，例如 excellon_units_ambiguous
  severity: Error | Ambiguity | Warning | Info,
  message: String,
  spans: Vec<Span>,
  candidates: Vec<Interpretation>,   // 仅 Ambiguity：{ value, evidence, recommended }
  override_arg: Option<&'static str>,// 可用于消歧的参数名，例如 "excellon_units"
}
ResultValue<T> = Known{ value: T, error_bound_nm?, depends_on: Vec<DiagId> }
               | Blocked{ blocked_by: Vec<DiagId> }   // 依赖未决歧义 → 不给数值
```

- **核心不变式：依赖未决 Ambiguity 的数值一律为 `Blocked`**。例如 Excellon 单位不确定时，孔径分布和孔到铜距离都返回 `Blocked`，而板框、铜面积等不受影响的值照常输出。这是“宁可报告、不可悄悄出错”在类型层面的落实。
- 消歧方式：Agent 带上 `override_arg` 重新调用（例如 `--excellon-units mm --excellon-zeros leading`），被覆盖的项以 `source: UserOverride` 记录在结果中。命令本身无状态、非阻塞，与 maiyulao elicitation 的 `blocking=false` 一致。是否同时生成 MCP `elicitation/create` 兼容的 flat schema 属于可选增强。
- 证据可以帮助排序候选，但**不能替代决定**。例如用钻孔坐标与铜层焊盘的对齐率来推断 Excellon 单位或零省略：对齐率可以作为 candidate 的 `evidence` 和推荐依据，但仍然输出 Ambiguity，除非 planning 明确定义某个“足够确定”的阈值。
- 致命错误（文件不存在、zip 越界、预算超限）与诊断分开处理：统一输出 `{ok:false, error_code, message, hint}`（与 maiyulao 的 `AGENT_INVARIANTS` 一致，见 `command_spec.rs:39-45`），`error_code` 来自 enum。
- `DegradationMeta` 的不变式可以保留，但 reason 改为 `DiagCode`，并由 diagnostics 自动派生，避免两套信息不一致。

### F9. Workspace / crate 布局选项

| 选项 | 描述 | 优点 | 缺点 |
|---|---|---|---|
| S1 单 crate + 模块 | `src/{ingest,gerber,excellon,model,geom,...}` | 启动最快，编译单元少 | 边界只能靠 CI 脚本守护；maiyulao 最终还是被迫拆出 `cad-kernel`（F1） |
| S2 中粒度 workspace（推荐候选） | 见下 | Cargo 编译期强制依赖方向；命名规则隔离天然成立；IPC-2581/ODB++ 以新增 crate 方式接入 | 初期需要维护多个 `Cargo.toml`；跨 crate 重构稍慢 |
| S3 细粒度（每种格式和每个分析一个 crate） | 10+ crates | 隔离最彻底 | 过度拆分，违反“避免过早抽象” |

S2 草案（名称仅为示意）：

```
Cargo.toml                    # 虚拟 workspace；[workspace.package] 统一 version/edition/rust-version/license；[workspace.lints]
crates/
  copperlens-model/           # Nm/Point/Arc/Decimal、BoardModel、GraphicsStream、Diagnostic、Provenance；仅依赖 serde
  copperlens-formats/         # gerber + excellon + gbrjob 解析器 + Importer trait（模块级分格式）；依赖 model
  copperlens-naming/          # Altium/KiCad/Eagle 文件名规则；仅依赖 model（不依赖 formats）
  copperlens-geom/            # 展开、i_overlay、rstar、解析距离；依赖 model
  copperlens-engine/          # ingest(zip)、层识别编排、inspect/query/measure/audit/diff、render/annotate
  copperlens-spec/            # CommandSpec/ArgSpec、schema 与 MCP tools 生成、parity 校验（对应 cad-plugin-api 的 command_spec）
  copperlens/                 # bin：clap 适配器 + MCP stdio 适配器 + 共享 dispatch
```

依赖方向：`model ← formats`、`model ← naming`、`model ← geom`、`{formats,naming,geom,spec} ← engine ← bin`。`formats` 和 `geom` 互不依赖，`naming` 只被 `engine` 的层识别编排调用，从而保证“厂商规则不进入解析 / 几何内核”由编译器而非约定来保证。

- 也可以按 maiyulao 的形态，以主 crate 作为 workspace 根并把子 crate 放进 `crates/`。差别只在目录美观，不影响架构。
- render（tiny-skia、krilla 依赖较重）是否单独拆 crate，取决于是否需要 feature 门控来减小二进制；maiyulao 有 23 MiB 二进制上限闸门（`verify_architecture_gates.py`）作为先例。
- 未来新增 `copperlens-ipc2581` 和 `copperlens-odbpp` 时只依赖 `model`，在 `engine` 的 importer 注册表中登记即可。

### F10. 确定性风险与对策

| 风险 | 说明 | 对策 |
|---|---|---|
| HashMap 迭代顺序 | std `HashMap` 使用随机种子，每次运行迭代顺序不同；FxHash 虽无种子，但哈希值依赖平台字长 | 凡是会影响输出或处理顺序的集合，一律用 `BTreeMap` 或按 id 索引的 `Vec`；HashMap 只用于纯查找。可加 clippy `disallowed_types` 闸门 |
| 并行 | rayon `collect` 保序，但 `reduce`/`sum` 在 f64 上不满足结合律 | 只用 map+collect；求和使用整数（i128）。参见 `overlay_groups.rs:182-196` |
| i_overlay 多线程 | `allow_multithreading` 会让默认 `Solver` 并行执行 split（`i_overlay-9.3.0/src/split/solver_fragment.rs:90`） | 输出理论上应确定，但需要用“同输入 N 次运行比较哈希”的测试验证；必要时显式使用单线程 `Solver` |
| i_overlay 整数范围 | i32 引擎要求坐标在 ±2^30（±1.07e9）以内，**库本身不做检查**（`i_overlay-9.3.0/README.md` “Integer Coordinate Limits”）；1 nm 单位对应约 ±1.07 m | 把层的 bbox 平移到局部原点并显式检查范围；超出时报错或改用 i64 引擎（9.x 支持 `OverlayInt for i64`，见 `core/integer.rs:53-55`） |
| 布尔运算交点舍入 | 整数引擎的交点会吸附到整数网格（±0.5 nm），结果确定，但不是数学精确值 | 输出 `error_bound`；关键距离走 F4 的解析路径 |
| f64 超越函数 | `sin/cos/atan2` 调用平台 libm，glibc、macOS、MSVC 之间可能差 1 ulp；IEEE 基本运算和 `sqrt` 是正确舍入的，所以跨平台确定（Rust 不会自动合并为 FMA） | 圆弧离散、旋转统一使用纯 Rust 的 `libm` crate（本机 registry 已有 `libm-0.2.16`）；或者每个弧只算一次步进角的 sin/cos，之后用乘加递推 |
| 输出数值格式 | f64 打印成 JSON 可能出现 `0.30000000000000004` 一类的值 | 主字段用整数 nm；mm 视图由整数精确格式化成十进制字符串或数字 |
| 输入顺序 | 文件系统和 zip 的枚举顺序不稳定 | L0 按归一化路径排序；diagnostics 按 `(code, file, line)` 排序 |
| 时间戳与环境 | PDF 元数据时间、环境变量改变行为 | 参照 maiyulao 的 hermetic 确定性测试（`cli_render_determinism.rs:10-25`）；krilla 输出不写时间戳 |
| 缓存 | MCP 会话中重复解析 | 缓存键使用内容哈希（参照 maiyulao `doc_loader.rs:733` 的 `load_cad_doc_cached`），不能用 mtime |

## Recommendations

1. **采用两级模型（有序 GraphicsStream + 按需几何）**：先满足语义正确性（极性顺序、SR、macro），再把近似限定在 L3 并量化报告。这是满足“确定性 + 宁可报告”的结构性前提。
2. **`ResultValue::{Known, Blocked}` + typed `DiagCode`**：把“歧义不出数”写进类型，而不是写进约定；同时复用 maiyulao 的非阻塞信封语义。
3. **中粒度 workspace（S2）**：用 Cargo 依赖图强制隔离 naming 与内核；maiyulao 的演进史证明这一步迟早要做，greenfield 阶段做的成本最低。
4. **照搬 `CommandSpec` 单一注册表与 parity 测试**，并在第一天就把 MCP 参数解析统一成 serde 反序列化为 typed Request，避免出现 maiyulao 的 3000+ 行适配器和已知 parity 缺陷。
5. **全整数几何链路**：Nm(i64) → i_overlay 整数引擎（做范围检查）→ i128 面积；超越函数统一用 `libm`；关键 DFM 距离用解析计算。
6. **从第一个里程碑起就建立确定性测试基线**：同输入多次运行和多线程数下输出字节一致；CI 覆盖 Linux / macOS / Windows 矩阵。

## Open Questions

- 英制 6 位小数（25.4 nm 网格）是否接受 ≤0.5 nm 的舍入（选项 A），还是要求位精确（选项 B/C）？这会影响约束“整数纳米”的字面解释。
- macro 表达式求值采用 exact rational 还是 f64 单次舍入？需要用真实 macro 样例（如 KiCad 的圆角矩形 macro）评估差异。
- SR 块内 LPC 是否作用于相邻副本、AB 块的极性继承，需要对照 Ucamco Gerber 规范最新修订版的对应章节和官方 test files 确认（本文未逐条核对规范原文）。
- Excellon“证据推荐”能否在某个阈值以上自动采纳？若允许，则需要把它定义为显式策略并在结果中标注 `source: EvidenceInferred`。
- i_overlay `allow_multithreading` 在相同输入下的输出是否逐字节确定，尚未验证；需要一个 spike 测试。
- 离散容差 ε 的默认值以及面积给区间还是单值，由 measure 的产品需求决定（与 features 视角交叉）。
- 层的 `Stackup`/`Netlist`/`Components` 在 MVP 中是否只建 `Option` 占位而不消费？会影响 query 命令的范围。

## Architecture Template Evidence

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
