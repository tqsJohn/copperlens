# Stack Research

> 角度：`tech`（技术栈选型）。项目为 greenfield，尚无源码；结论基于 crates.io 元数据、下载到临时目录的 crate 源码阅读（仅阅读，未编译），以及对 `~/code/cad/maiyulao-cad/rust` 的只读分析。版本信息采集日期为 2026-12-16。

## Summary

Rust 生态里现有的 Gerber 解析 crate（`gerber_parser` + `gerber-types`、`gerberx2`、`lib_gerber_edit`）都满足不了 copperlens 的两条硬约束：一是解析层全程整数纳米，二是遇到歧义时报告诊断而不是静默套默认值。aperture 参数、step & repeat 距离、macro 数值都存成 `f64`，Excellon 的单位和零省略也会静默套默认值。因此建议**自研 Gerber / Excellon / gbrjob 解析器**，现有 crate 只作参考实现和测试样例生成工具（dev-dependency）。几何内核方面，`i_overlay` 9.3 原生支持 `i32`/`i64` 整数引擎和整数确定性的 stroke/outline 构造；`rstar` 0.14 原生支持 `i64`/`i128` 坐标；两者都能承接整数纳米。渲染（`tiny-skia` / `krilla`）接受 `f32` 坐标，属于有损输出端，应在像素/点空间换算后再交给它们，不能参与测量。MCP 部分，maiyulao-cad 没有用 SDK，而是手写 JSON-RPC 2.0 stdio，再加一份静态 `CommandSpec` 注册表，同时投影出 CLI schema 和 MCP `inputSchema`，并配有 clap 对拍测试。copperlens 可以照搬这套模式。

## Findings

### F1. 现有 Gerber / Excellon / gbrjob crate 调研

| Crate | 版本 / 更新 | License | X2 属性 | AM / SR / AB | 数值表示 | Excellon | 结论 |
|---|---|---|---|---|---|---|---|
| `gerber_parser`（MakerPnP） | 0.5.0 / 2026-05 | MIT OR Apache-2.0 | 完整（TF/TA/TO/TD、标准属性及 `.N/.P/.C`） | AM、SR、AB 都支持 | 坐标：`i64`，固定 6 位小数（文件单位）；aperture 参数、SR 距离、LS/LR 用 `f64` | 无 | 参考 / dev-dep |
| `gerber-types`（MakerPnP） | 0.7.0 / 2025-12 | MIT OR Apache-2.0 | 有类型定义 | 有 | `CoordinateNumber { nano: i64 }`，实际是 1e-6 文件单位；`Circle.diameter: f64`、`MacroDecimal::Value(f64)` | 无 | 可用作测试 Gerber **生成器**（codegen） |
| `gerberx2`（diodeinc/pcb） | 0.1.2 / 2026-05 | MIT OR Apache-2.0 | 有 | 有 AM 类型；SR `x_step: f64` | 坐标 `Option<i64>`；aperture `f64`；对象带 `rotation_degrees: f64, scaling: f64` | 无 | 太新（下载 2.5k），依赖 `pcb-ir`，不宜依赖 |
| `lib_gerber_edit` | 0.7.2 / 2026-11 | MIT | 经 `gerber_parser` | 可 flatten AM/SR | **公共 API 全为 mm `f64`** | 有，但缺省时静默套用 `INCH 2.4 LZ / METRIC 3.3 LZ` | 与约束直接冲突；且依赖 `i_overlay 4.5`，与 9.3 版本冲突 |
| `gerber_viewer` | 0.8.0 | MIT OR Apache-2.0 | — | — | egui 渲染，`f64` | — | 不相关 |
| `ipc2581`（diodeinc/pcb） | 0.3.3 | — | — | — | — | — | 后续 IPC-2581 阶段可参考；ODB++ 无可用 crate |

证据（源码位置均为 crate 包内路径）：
- `gerber_parser-0.5.0/src/util.rs:32-47`：坐标字符串先解析成整数，再乘以 `10^(6 - fs.decimal)`，可见坐标本身是精确整数。
- `gerber_parser-0.5.0/src/parser.rs:1468-1545`：aperture 参数用 `parse::<f64>()`；`:1744-1753` 中 SR 的 `distance_x/y` 用 `parse_coord::<f64>`；`:527-578` 中 OF/SF 也是 `f64`。
- `gerber-types-0.7.0/src/coordinates.rs:100-111`：`DECIMAL_PLACES_FACTOR = 1_000_000`，所以 "nano" 指的是 1e-6 **文件单位**。用 mm 时它等于 nm，用 inch 时则是 25.4 nm。
- `gerber_parser-0.5.0/src/document.rs:16`：`commands: Vec<Result<Command, GerberParserErrorWithContext>>`。容错设计不错，但错误只带行号（`error.rs:154-158`），命令本身没有源位置（byte span），annotate / 诊断无法回指原文。
- `lib_gerber_edit-0.7.2/src/excellon_format/mod.rs:711-719, 952-960`：`UnitDefinition::default()` 是 Inches，缺少格式头时 `unwrap_or(default)`。这正是项目约束明令禁止的行为。
- Excellon、`.gbrjob` 在 crates.io 上**没有独立的解析 crate**。`.gbrjob` 是 JSON，用 `serde_json` 即可读取。

**依赖、fork 还是自研：**

| 方案 | 优点 | 缺点 |
|---|---|---|
| 直接依赖 `gerber_parser` | 覆盖面广，X2 属性完整，省掉约 3k 行 | `f64` 进入解析层，违反约束；无 byte span；上游类型变动（0.x）会传导到内核；歧义诊断语义无法定制 |
| Fork 后改为整数 | 有起点 | 要改 `gerber-types` 的公共类型（`f64` → 整数），差异巨大，基本等于重写，还要背负两个仓库 |
| **自研解析器**（推荐方向） | 从 tokenizer 开始就是整数纳米和 byte span；诊断模型与 maiyulao-cad 的"宁报不错"理念一致；IPC-2581 / ODB++ 接入点自己设计 | 工作量大（Gerber 规范约 200 页）；要自己维护规范符合性测试 |

折中做法：`gerber-types` 作为 **dev-dependency**，用它的 codegen 生成自有许可的测试 Gerber（满足"测试样例只用宽松许可或自行生成"的约束）；`gerber_parser` 的测试用例和 README 中的特性表可作为符合性检查清单的参考。

### F2. 整数纳米的数值边界（关键数据结构问题）

- **inch 单位下 6 位小数不能整除到 nm**：1e-6 inch = 25.4 nm，Gerber `FSLAX26Y26` + `MOIN` 的坐标只有在尾数是 5 的倍数时才是整数 nm。5 位小数（1e-5 in = 254 nm）和 Excellon 常见的 2.4 inch（2540 nm）都能整除。可选方案：
  - (a) 基本单位定为 1 nm，inch 6 位小数时做确定性舍入（误差 ≤ 0.4 nm），并在结果中标注 `rounding_applied`；
  - (b) 基本单位定为 0.2 nm 或 0.1 nm（gcd(1 nm, 25.4 nm) = 0.2 nm），可以完全精确表示，但 `i32` 引擎的可用范围会缩小到约 ±0.21 m / ±0.107 m，实际上只能用 `i64`。
  - 这一点属于 **Open Question**，必须在写第一行解析代码之前定下来。
- **十进制字符串 → 整数**：Gerber 的 AD 参数、Excellon 的显式小数点坐标、gbrjob 的 JSON 数值，都应经过同一个 decimal-string → nm 的整数解析函数，不经过 `f64`。gbrjob 有两种做法：一是 `serde_json` 的 `raw_value` 特性取得数字原文；二是 `arbitrary_precision`。后者是全局特性，会改变整个二进制里 `Number` 的行为，需要谨慎。
- **aperture macro 表达式**：规范只允许 `+ - x /` 和括号，可以用有理数（`i128` 分子/分母）精确求值；遇到旋转（primitive rotation、正多边形顶点）才需要三角函数。
- **三角函数的跨平台确定性**：`f64::sin/cos` 调用平台 libm，各平台的结果不保证逐位一致。若要求跨平台可复现，可选 `libm` crate（0.2.16，MIT，纯 Rust musl 移植），或像 i_overlay 那样用整数 CORDIC。`+ - * /` 和 `sqrt` 是 IEEE-754 精确规定的，不受影响。
- **坐标量级**：典型板子 ≤ 600 mm，即 6e8 nm。但 Gerber 坐标格式最多 6 位整数（mm 下约 10 m），而且有些 EDA 输出会带很大的原点偏移，所以 `i64` 存储是必须的；几何运算前是否平移到局部原点，见 F3。

### F3. `i_overlay` 9.3 的整数坐标支持

证据：`i_overlay-9.3.0/src/core/integer.rs:1-25`、`README.md`（"Integer Coordinate Limits"、"Buffering"）、`i_float-5.0.0/src/int/point.rs:29`。

- 整数引擎是 sealed trait `OverlayInt`，支持 `i16 / i32 / i64`；`IntPoint<T = i32>`。
- 输入坐标的安全范围是 `±2^(N-2)`：`i32` 为 ±1,073,741,823，在 1 nm 单位下约 ±1.07 m；`i64` 为 ±4.6e18。**运行时不做检查**（"Integer input bounds are not checked at runtime"），越界会静默溢出或给出错误结果。因此 copperlens 必须在调用前自己校验 bbox，并在越界时返回诊断。
- 两种可选路线：
  - `i64` 引擎：省掉平移步骤，范围绰绰有余，代价是性能（README 的 Performance 段落列出了各引擎，但没有给 i32 对 i64 的具体比例，需要实测）。
  - `i32` 引擎 + 先把每层平移到局部原点：1 nm 单位下覆盖约 2.1 m 的跨度，足够容纳单板和拼版；若选 0.1 nm 单位则不可行。
- **Stroke / outline 构造**（`mesh::int`）：圆形 aperture 的走线就是 round-cap/round-join 的 stroke，可以直接用 `IntStrokeOffset`。README 明确写着 `MathMode::Integer` 是"cross-platform deterministic construction"，与确定性目标一致。注意以下几点：
  - 圆弧采用 CORDIC 细分，`ArcOptions { max_step: Angle, rotation_precision }`（`src/mesh/int/arc.rs:28-37`），控制量是**角度步长**而不是弦高误差（sagitta），默认 1/1024 turn ≈ 0.35°。对半径 5 mm 的圆弧，弦高约为 r·(1−cos(θ/2)) ≈ 23.5 nm；半径越大误差越大。如果测量要求"误差上界可报告"，就需要按 sagitta 反推 `max_step`，或者自己展开圆弧。
  - 整数 miter join 的最小内角为 5°。矩形 aperture 的走线不是 stroke（形状是矩形的 Minkowski 和），需要自己生成多边形。
  - Stroke 半径 = `ceil(width/2)`，奇数 nm 线宽会向上取整 0.5 nm。
- **铜面积的偏差**：展开后的多边形面积相对真实圆弧有系统偏差（内接时偏小）。可选做法：（a）输出 `flatten_tolerance_nm` 和面积误差上界；（b）只对 flash 圆形用解析式 πr²。但两者叠加后（LPC 擦除、重叠）只能走多边形，所以 (a) 更通用。
- **线距 / 环宽**：对展开后的多边形测距，误差受 sagitta 约束；也可以对原始 arc 和 segment 做解析距离计算（不展开），精度更高，但要自写几何原语。这属于实现取舍，留给 arch/phase 研究。
- **`EdgeOverlay`**（边级 provenance）：布尔运算后可以保留输入边的 payload（例如源对象 id、X2 `.N` net 名），对 query 和 annotate 回溯很有价值。
- **多线程**：maiyulao-cad 启用了 `features = ["allow_multithreading"]`（rayon）。i_overlay 源码 `src/split/solver_fragment.rs:181` 有"ensuring the right order for deterministic results"的注释，但并行路径的输出顺序是否逐位一致，仍需用快照测试验证。
- **版本冲突**：maiyulao-cad 为此专门 patch 了 `geo`（`cadpeek_rs/Cargo.toml` 中的 `[patch.crates-io]` 注释写明 geo 与 curvo 的 i_overlay 版本范围冲突）。copperlens 不需要 `geo` / `curvo`，冲突不会出现，但应避免引入依赖旧版 i_overlay 的 crate（例如 `lib_gerber_edit` 依赖 `i_overlay 4.5`）。

### F4. `rstar` 0.14 的整数点支持

证据：`rstar-0.14.0/src/point.rs:108, 221-235`。
- `RTreeNum` 已为 `i8/i16/i32/i64/i128/isize` 实现，`[i64; 2]` 可以直接作为 `Point`，`AABB<[i64;2]>` 可以直接用。
- 溢出风险：`distance_2` 和包络面积都在同一个数值类型内计算。纳米坐标跨度 1e9 时，平方是 1e18，接近 `i64::MAX` ≈ 9.2e18；跨度超过约 3e9 nm（3 m）就会溢出。可选做法：（a）局部原点平移后用 `i64`；（b）用 `[i128; 2]`，代价是速度。CHANGELOG 中有修复整数溢出 panic 的历史（例如 `drain_within_distance` 在空树上溢出）。
- 推荐只用 rstar 做 **AABB 粗筛**（候选对检索），精确距离由自研整数几何原语计算，这样溢出风险只剩包络运算。
- MSRV 1.90 ≤ 1.92，没有问题。

### F5. 渲染：`tiny-skia` 0.12（PNG）与 `krilla` 0.8.2（PDF）

- `tiny-skia` 0.12.0：BSD-3-Clause（与 MIT 项目兼容，但 license 清单要列出）。默认 features 为 `std, simd, png-format`。路径坐标是 `f32`，只有 24 位尾数，nm 坐标（例如 3e8）直接传入会丢精度，必须先在整数域减去视口原点、乘以缩放系数，再转换成像素坐标。支持 `FillRule::EvenOdd/Winding`、`Mask`，可以用来按 LPD/LPC 顺序合成；但更稳妥的是先用 i_overlay 求出极性合成后的多边形再填充，保证"所见即所测"。
- `krilla` 0.8.2：MIT OR Apache-2.0，MSRV **1.92**（正好等于项目的 rust-version，升级 krilla 时可能迫使工具链一起升级）。默认 features 为 `raster-images, simple-text`，`simple-text` 会引入 `rustybuzz`。annotate 在 PDF 上加文字标注需要它；如果只输出几何，可以考虑 `default-features = false` 缩减体积。坐标同样是 `f32` 点单位，处理方式同上。
- 两者都在 maiyulao-cad 中实际使用（`cadpeek_rs/Cargo.toml`：`tiny-skia = "0.12"`、`krilla = "0.8.2"`），在工具链和行为上都已验证过。
- 渲染输出不参与测量结论，因此 `f32` 的有损可以接受；但 annotate 的标记坐标应由整数结果换算而来，不应反向从图像推导。

### F6. zip：`zip` crate

- `zip` 9.9.0（zip-rs/zip2），MIT，MSRV 1.89。maiyulao-cad 用的是 `zip = { version = "9.1", default-features = false, features = ["deflate"] }`。
- 建议延续 `default-features = false, features = ["deflate"]`。EDA 打包几乎都用 stored / deflate；其他算法（bzip2、zstd、lzma、`legacy-zip`）遇到时返回 `UNSUPPORTED_COMPRESSION` 诊断，不必默认引入。
- 安全要点（细节交给 PITFALLS 研究）：只在内存中读取，不解压到磁盘，从而规避路径穿越；需要限制条目数、单条和总解压大小（防 zip bomb）；加密条目（`aes-crypto`）直接报告不支持；嵌套 zip 要限制深度。

### F7. MCP stdio 与 schema 反射：maiyulao-cad 的做法

证据路径（只读）：`~/code/cad/maiyulao-cad/rust/`

- **没有使用 MCP SDK**：手写 JSON-RPC 2.0（`cadpeek_rs/src/mcp_stdio.rs`，约 3.3k 行，另有 `mcp_stdio/runtime.rs` 和 `mcp_stdio/output.rs`），只依赖 `serde_json`（`preserve_order`）和 `base64`。
  - 帧格式：同时支持换行分隔和 `Content-Length` 头（`mcp_stdio.rs:1-6`）；有单条消息上限 `MAX_MCP_MESSAGE_BYTES = 32 MiB`（`:46`）。
  - 协议版本：默认 `2024-11-05`，可协商 `2025-06-18` / `2025-11-25`（`:43, :478-497`）。
  - 方法：`initialize / ping / tools/list / tools/call`，通知不回复（`:470-518`）。
  - 健壮性：`catch_unwind` 把 panic 转成 `InternalPanic` 错误（`:590-625`）；`runtime.rs` 采用"一个 reader + 有界 worker 队列 + 一个 writer"结构，支持取消；`output.rs` 设有输出字节预算（`CADPEEK_MCP_OUTPUT_MB`，默认 64）。
  - 参数校验：`validate_mcp_args_against_spec`（`:663`）依据 spec 中的 `ArgType` 做类型检查。
- **Schema 反射是单一事实源**：`crates/cad-plugin-api/src/command_spec.rs`
  - `pub static COMMAND_SPECS: &[CommandSpec]`（`:980`），由 `ArgSpec { name, mcp_name, cli_flag, arg_type, enum_values, default_json, mcp_schema_json, ... }` 组成。
  - `generate_cli_schema_json()`（`:1654`）和 `generate_mcp_tools_list(profile)`（`:1696`）都从同一张表投影出来；`verify_cli_mcp_flag_parity()`（`:1910`）做自检。
  - CLI 侧用 clap 4 derive，测试 `test_clap_ast_matches_command_spec_1_to_1`（`cadpeek_rs/src/bin/cadpeek_rs.rs` 约 `:5700`）通过 `clap::CommandFactory` 遍历子命令，并与 `COMMAND_SPECS` 一一核对；`test_v6_schema_matches_all_clap_core_flags` 核对全局 flag。
  - 黑盒对拍测试 `cadpeek_rs/tests/cli_mcp_parity.rs`：同一输入经 CLI 和 MCP 两条路径，结果必须一致。
  - **没有使用 `schemars`**：JSON Schema 由 `ArgType::mcp_schema_type()` 手工映射。
- 该测试文件头注释记录了几个**已知缺陷，不应照搬**：BOM 前缀或非 JSON 首行会被当作 `Content-Length` 头块，导致会话挂起；单条非 UTF-8 消息会终止整个会话；profile 只影响 `tools/list`，不限制 `tools/call`。

**copperlens 的可选方案：**

| 方案 | 优点 | 缺点 |
|---|---|---|
| A. 照搬 maiyulao-cad 模式（手写 JSON-RPC + 静态 `CommandSpec` + clap 对拍测试） | 同一家族的接口和行为一致；零异步运行时；依赖极少；已有成熟的对拍测试模板 | 需要自己跟进 MCP 协议版本演进（例如 `structuredContent`、`outputSchema`） |
| B. 官方 SDK `rmcp` 3.15（Apache-2.0，MSRV 1.88） | 跟随协议演进；用 schemars 从类型自动生成 schema | 引入 tokio 和 async；schema 来源从 `CommandSpec` 变成 Rust 类型，与 maiyulao-cad 的反射机制不一致，CLI/MCP 对拍要另起炉灶 |
| C. A + 用 `schemars` 1.x 生成**输出** schema | 输出结构体 derive 出 `outputSchema`，便于 Agent 校验 | 多一个依赖；两套 schema 来源要靠测试保持同步 |

copperlens 的工具规模只有 7 个原语加 3 个元命令，远小于 maiyulao-cad 的 21 个，A 的成本可控。另一种选择是把 `CommandSpec` 抽成独立 crate 的模式（类似 `cad-plugin-api`）复刻进 copperlens workspace，但**不应跨仓库直接依赖 maiyulao-cad 的 crate**：版本耦合太紧，而且其中混有 CAD 领域的 profile。

### F8. 工具链与工程约定（对齐 maiyulao-cad）

见 `cadpeek_rs/Cargo.toml`：edition 2021，`rust-version = "1.92"`，`license = "MIT"`，`[lints.rust] warnings = "deny"`；release profile 为 `opt-level = "z"`、`lto = "fat"`、`codegen-units = 1`、`strip = "symbols"`；`clap` 是 optional 并放在 `cli` feature 后面（maiyulao-cad 还要兼顾 pyo3 cdylib）。copperlens 只产出单一二进制，`clap` 可以直接作为必选依赖。

## Recommendations

推荐栈（按优先级排序，版本以 2026-12-16 时 crates.io 为准）：

| 领域 | 选择 | 版本 | License | 依据 |
|---|---|---|---|---|
| Gerber RS-274X/X2 解析 | **自研**（tokenizer → 命令流 → 图形对象，整数 nm 并带 byte span） | — | MIT | F1：现有 crate 的数值层都用 `f64`，没有 span，也没有歧义诊断语义 |
| Excellon 解析 | **自研**，单位 / 零省略无法确定时返回诊断 | — | MIT | F1：没有独立 crate；`lib_gerber_edit` 会静默套默认值 |
| `.gbrjob` | `serde` + `serde_json`（数值用 `raw_value` 取原文再转 nm） | serde 1.0.230 / serde_json 1.0.157 | MIT OR Apache-2.0 | F2：避免经过 `f64` |
| 测试样例生成 | `gerber-types`（仅 dev-dependency） | 0.7.0 | MIT OR Apache-2.0 | F1：codegen 可生成自有许可样例 |
| 布尔运算 / stroke | `i_overlay`（整数 API，`MathMode::Integer`） | 9.3（MSRV 1.88） | MIT OR Apache-2.0 | F3；是否启用 `allow_multithreading` 由确定性快照测试决定 |
| 空间索引 | `rstar`（`[i64;2]` AABB 粗筛） | 0.14（MSRV 1.90） | MIT OR Apache-2.0 | F4 |
| 确定性三角函数 | `libm`（或自研整数 CORDIC） | 0.2.16 | MIT | F2：跨平台逐位一致 |
| PNG 渲染 | `tiny-skia` | 0.12 | BSD-3-Clause | F5：家族一致；输入前先换算到像素空间 |
| PDF 输出 | `krilla` | 0.8.2（MSRV 1.92） | MIT OR Apache-2.0 | F5：家族一致；评估 `default-features` |
| zip | `zip`，`default-features = false, features = ["deflate"]` | 9.x（9.9.0，MSRV 1.89） | MIT | F6：与 maiyulao-cad 配置一致 |
| CLI | `clap` derive | 4.x（4.6.10） | MIT OR Apache-2.0 | F7/F8 |
| JSON 输出 | `serde_json`，`preserve_order` | 1 | MIT OR Apache-2.0 | 输出字段顺序稳定，与家族一致 |
| MCP stdio | **手写 JSON-RPC 2.0**（方案 A），复刻 `CommandSpec` 单一事实源和 clap 对拍测试 | — | — | F7 |
| 错误类型 | `thiserror` | 2.x | MIT OR Apache-2.0 | 惯例；需与 maiyulao-cad 的 `error_code` 分类风格对齐（由 arch 研究决定） |

其他说明：
1. 第一优先是在写解析器之前决定基本长度单位（F2：1 nm 加舍入标注，还是 0.1/0.2 nm 精确表示）。这个决定会连锁影响 i_overlay 用 `i32` 还是 `i64`、rstar 的溢出余量，以及 JSON 输出格式。
2. 第二优先是决定圆弧展开策略：按 sagitta 上界反推 `ArcOptions::max_step`（或自研展开），并在 measure 结果中输出误差上界。
3. MCP 实现照搬 maiyulao-cad 的帧处理、取消、输出预算和 panic 隔离设计，同时修掉 F7 列出的三个已知缺陷。
4. 不要依赖 `lib_gerber_edit`、`gerberx2`：前者违反约束且有版本冲突，后者成熟度低、依赖链重。

## Open Questions

- **基本长度单位**：1 nm 加舍入标注，还是 0.1/0.2 nm 精确表示 inch 6 位小数？需要统计真实 EDA 输出中 `MOIN` + 6 位小数的出现比例（Altium 常用 inch 2:5，KiCad 用 mm 4.6，这一点尚未逐家核实）。
- `i_overlay` 的 `i32` 与 `i64` 引擎在 PCB 典型规模（数万到数十万个多边形）下的实测性能差距；`allow_multithreading` 下输出是否逐位确定。
- i_overlay 的 CORDIC 圆弧（角度步长控制）能否满足"可报告误差上界"，还是需要自研 sagitta 展开。
- MCP 协议版本：是否需要支持 `outputSchema` / `structuredContent`（2025-06-18 之后的版本）；若支持，输出 schema 用 schemars 生成还是手写。
- Gerber 规范版本：`gerber_parser` 参照的是 2024.05 版，需确认 Ucamco 是否有更新版本，以及 gbrjob 规范的最新版本号（本次未联网核实规范文档本身）。
- `tiny-skia` 的 BSD-3-Clause 需要写进最终二进制的 license 声明（例如用 `cargo-about` / `cargo-deny` 生成），工具选型交给 arch/concerns 研究。
