# S-C spike：越界与退化输入下的实际行为、调用前预检边界、Precision::ABSOLUTE 收敛、overflow-checks 第二道防线与挂起隔离

TASK-003。判定规则原文：前 4 条取自 findings.json#spike_scope.S-C.decision_rules，第 5 条取自任务定义（逐字见“判定”段）。静态证据已表明 i_overlay 的整数布尔运算没有 fallible API：整数 API 不检查坐标范围，release 下越界会静默 wrap。本 spike 按入口逐个刻画越界与退化输入下的实际行为。

数据来源：

- 分类数据在本机生成，放在 `spikes/results/S-C/`：`cases.jsonl`、`absolute.jsonl`、`sd-evidence.jsonl`、`references.jsonl`、`env.json`。
- release-oc 计时只来自 CI 参考机，放在 `spikes/results/S-C/ci/`（GitHub Actions workflow `spike-sbsc.yml` 的 run 49966070766，作业 “S-C release-oc timing”，commit `3986357`，由 push 分支 `spike/s-bc` 触发；`gh run download 49966070766 -n sc-timing -D spikes/results/S-C/ci`）。
- 本机计时放在 `spikes/results/S-C/local/`，只作预估，不进入判定（PC-007）。

复算命令：

```
cargo run --release --manifest-path spikes/Cargo.toml -p spike-harness --features instrument -- sc --out spikes/results/S-C
cargo run --locked --profile release-oc --manifest-path spikes/Cargo.toml -p spike-harness -- sc --timing-only --out spikes/results/S-C/ci
cargo run --release --manifest-path spikes/Cargo.toml -p spike-harness -- sc-decide --results spikes/results/S-C --sa-report docs/spikes/S-A.md
```

第 2 条命令在 CI 参考机上运行，workflow 环境变量为 `SPIKE_RUNNER=github-ubuntu-latest`。

`sc-decide` 的读取范围：分类只读 `cases.jsonl`、`absolute.jsonl` 与 `sd-evidence.jsonl`；计时只读 `ci/` 下的 `sc-timing-*.json`，缺少任一族或规模的 release-oc 记录时 exit 1。另有两个开关：加 `--measurements` 输出下文 Measurements 段，加 `--precheck-list` 输出强制预检清单。

PC-010 门禁：三条命令启动时都先检查 `docs/spikes/S-A.md` 的 `## Decision` 段。缺少 BUDGET_MS、I64_1E6_P50_MS、D3_ENGINE、SCALE_S、E6、EPSILON_NM 中任一项，或 E6≠adopted、D3_ENGINE≠i64，都以 exit 2 停止。本次门禁通过：`E6=adopted`、`D3_ENGINE=i64`、`SCALE_S=1`、`EPSILON_NM=100`、`BUDGET_MS=5000`。

## 引擎、入口与构建

- 引擎：i64（N = 64）。Solver 显式给出：`Solver { strategy: Auto | Tree | Frag, precision: Precision::HIGH, multithreading: None }`，即 S-A / 产品配置；`allow_multithreading` 关闭。
- 入口（E6=adopted，因此不测 stroke / outline）：
  - `union` / `difference`：`Overlay::new_custom(n, IntOverlayOptions::default(), solver)`，逐轮廓 `add_contour`，再 `overlay(OverlayRule::Union | OverlayRule::Difference, FillRule::NonZero)`。这是 harness 的 `engine::boolean`，与 S-A、S-D 相同。
  - `simplify`：显式 Solver 的 simplify 路径，`Overlay::<i64>::new_custom(n, IntOverlayOptions::default(), solver).simplify_source(subject, FillRule::NonZero)`。
- 构建：三种构建都带 `--features instrument`，只增加计数器，即插桩副本的 `spike-instrument`。
  - debug：dev profile，opt-level 0，debug-assertions 与 overflow-checks 打开。
  - release：与产品相同，opt-level "z"、lto "fat"、codegen-units 1、panic "unwind"。
  - release-oc：release 加 `overflow-checks = true`。
- 变体：
  - subprocess：每例一个新子进程 `sc --child <case.json>`。
  - catch_unwind：同样在独立子进程内运行，但入口包在 `std::panic::catch_unwind` 里，记录 panic 是否在进程内被接住（panic = unwind，lto = fat）。
- 挂起：10 s 墙钟时间内没有结果记为 hang。子进程要到 120 s 上限才被杀掉，所以慢速运行的修复轮数也能记下来。repair_rounds = −1 表示未知：被杀，或 panic 后没有读到计数器。
- 并行：用例之间并行执行，本机 `--jobs` 为 11（22 个逻辑核的一半）。每个子进程内部是单线程。
- K 的口径与 S-A、S-D 相同：一次 split 调用中首轮之后的迭代数，取各调用的最大值。D_obs 也同口径：各轮最大分裂位移之和，微单位向上取整。

## 探针

N = 64，L = 2^40。

范围探针以引擎单位放置，不乘 SCALE_S。所有交点都在整数点上，探针自带 Union、Difference、Simplify(subject) 的精确结果，因此 oracle 为 exact：`hash_sorted` 必须与精确结果相同。

角模板：正方形 A（subject，边长 L）的一角放在 c；菱形 D（clip，半径 L）以 A 的对角为中心，过 A 的另外两个角。精确结果为：

- A ∪ D：五边形；
- A − D：以 c 为直角顶点的直角三角形；
- Simplify(A) = A。

| 探针 | 输入 | 与文档区间的关系 |
|---|---|---|
| BoundMax | 两个角模板，角点 (B, B) 与 (−B, −B)，B = 2^62 − 1 | 文档闭区间 [−2^(N−2), 2^(N−2)−1] 的上端（i_overlay README 与 `core/integer.rs:3-17`，后者注明 “Integer input bounds are not checked at runtime”）；i_float 5.0.0 的 `IntPoint::is_in_safe_range` 是开区间（`int/point.rs:51-55`） |
| BoundMin | 角点 (−2^62, −2^62) 与 (2^62 − 1, 2^62 − 1) | 区间下端；同一操作内跨度 2^63 − 1 = i64::MAX |
| JustOutside | 角点 (2^62, 2^62) 与 (−2^62 − 1, −2^62 − 1) | 两端各越出 1 个单位，跨度 2^63 + 1 |
| IMax | 一个角模板，角点 (i64::MAX, i64::MAX) | 数值越界，跨度只有 2L |
| IMin | 一个角模板，角点 (i64::MIN, i64::MIN) | 同上 |
| Span2N1 | 横条 [−2^62, 2^62] × [−L/2, L/2]（subject）与原点处半径 L 的菱形（clip） | 左端恰为区间下端，右端越出上端 1 个单位；跨度 2^63 |

退化探针使用纳米坐标，单位 W = 100 µm，加 S-A 原点偏移（x + 0.3 m，y − 0.3 m）后乘 SCALE_S。几何同样精确，oracle 为 x2p20+area，要求两点同时成立：

- ×1 的输出放大 2^20 后，与“输入 ×2^20”的输出（release，HIGH，Auto）相同；
- 2× 面积等于解析值。

| 探针 | 输入（Gerber 来源） |
|---|---|
| ZeroLengthD01 | 零长 D01：用通用胶囊公式（八边形光圈，半径 100 µm）构造，得到 10 个顶点，其中 2 个重复；放在一条 300 µm 走线的起点，clip 为横穿的矩形 |
| ZeroWidthCapsule | C,0 胶囊（r = 0，面积 0）与两条 2 nm 宽的胶囊（r = 1，水平与 45°），clip 为横穿矩形 |
| RegionLt3Points | 1 点、2 点和 3 点（其中 1 点重复）的 region，旁边是普通矩形 |
| ZeroAreaRegion | 三种零面积 region：横穿矩形的共线点列、贴在矩形边上的扁平矩形、往返尖刺 |
| Bowtie | 在整数点自交的 bowtie，以及在一个顶点自接触的 8 字形 |
| DuplicatePoints | 每个顶点重复（subject ×3、clip ×2），另有首尾重复 |
| CoincidentCutIn | 用零宽 cut-in 连接洞的 region（往返边完全重合），以及两个共边的 region |
| LpcDuplicateContour | 同一轮廓两次作暗层、一次作清除层（LPC）；一个轮廓与它的反向轮廓（NonZero 下绕数为 0） |
| SubMicronGap | 间距 2、4、100、998 nm 的方块，尖端相距 2 nm 的菱形，一条 2 nm 的水平缝 |
| Empty | 没有轮廓 |

ABSOLUTE 探针是 Precision::ABSOLUTE（start 0、progression 0，`core/solver.rs:46`）的对抗输入。交点刻意不落在整数点上，使用纳米坐标乘 SCALE_S；n 为规模参数。

| 探针 | 输入 | 主矩阵 n | sweep 的 n | scan 的 n |
|---|---|---|---|---|
| AbsNearConcurrentBundle | n 条 3 单位厚的细条，斜率各不相同，中心线都在原点 0.5 单位以内经过；clip 为 2 条同类细条 | 32 | 8, 16, 32, 64, 128 | 150–800，步长 25 |
| AbsHalfIntegerGrid45 | 45° 网格：每个方向 n 条 2 单位宽的细条，分别在 x − y = 奇数与 x + y = 偶数上，所以交点全在半整数上；clip 为错开 1 单位的隔条副本 | 8 | 2, 4, 8, 16, 32 | 64, 128, 256 |
| AbsThinStrip | n 条沿 (7, 3) 方向、1–3 单位厚的细条，与沿 (−2, 5) 方向的细条相交 | 8 | 4, 8, 16, 32, 64 | 128, 256, 512 |

不精确输入（ABSOLUTE 探针与 S-D 的 obl-0312）使用 bound oracle，即 S-D 的误差模型。参照为同一输入 ×2^20（release，HIGH，Auto），要求：

- |A_t − A_ref| ≤ Σ⌈L_e⌉·D_e，其中 D_e = ⌈D_obs⌉，由插桩副本实测；
- 形状数、洞数与参照相同。最窄设计特征 ≤ UNCERTAIN_D_FACTOR · max(D_e, 1) 时（UNCERTAIN_D_FACTOR = 2，来自 S-D Decision），拓扑差异记为 uncertain，不算 silent_error。

S-D 的 obl-0312（oblique 组 312，S-D Concerns 8 记录的 K=2 用例）的 Union 与 Difference 也纳入：

- Precision::HIGH 下各 3 策略 × 3 构建，写入 `sd-evidence.jsonl`；
- Precision::ABSOLUTE 下同样的组合，写入 `absolute.jsonl` 的 sd 段。

## 运行矩阵

| 段 | 文件 | 内容 |
|---|---|---|
| matrix | cases.jsonl | 19 个探针 × 3 入口 × 3 策略 × 3 构建 × 2 变体，Precision::HIGH |
| scan | cases.jsonl / absolute.jsonl | ABSOLUTE 探针的 scan 规模，只在 release 构建，Union，Strategy::Auto，HIGH 与 ABSOLUTE 各一行 |
| sweep | absolute.jsonl | ABSOLUTE 探针的 sweep 规模 × 3 构建 × 3 入口 × 3 策略，catch_unwind 变体，Precision::ABSOLUTE |
| sd | sd-evidence.jsonl / absolute.jsonl | obl-0312 Union / Difference × 3 策略 × 3 构建，HIGH 与 ABSOLUTE 各一份 |
| tighten | cases.jsonl | 只在文档区间内的范围探针（BoundMax、BoundMin）出现非 correct 时运行：把界收紧到 \|x\| ≤ 2^e（e = 61, 60, …）复测，直到全部 correct |

计时（只在 CI 参考机，`ubuntu-latest`）的设置如下：

- 语料：S-A 的 7 个族 × 1e4 / 1e5 / 1e6 输入边，`e6_union_difference`，S=1、ε=100 nm，单线程。
- 构建：release-oc，同一作业里再跑一遍 release 作对照。
- 次数：每档 30 次，1e6 档 10 次；每次一个子进程（`run-once`）。
- 统计：p50 为 nearest-rank 中位数。

## Measurements

下列表格由 `sc-decide --results spikes/results/S-C --sa-report docs/spikes/S-A.md --measurements` 生成，原样照录。

补充两项环境信息：

- CI 参考机：AMD EPYC 7763，4 个逻辑核，MemTotal 16366632 kB，Linux 7.0.0-1020-azure，rustc 1.98.0（见 `spikes/results/S-C/ci/env.txt`）。
- 本机 release-oc 计时（`spikes/results/S-C/local`，只作预估，不进入判定）：1e6 p50 最大 982 ms（PaintedPour），panic 0，21 个记录的 hash_sorted 与 CI 相同。

### 覆盖

- cases.jsonl：1059 行（Precision::HIGH；matrix 1026，scan 33），19 个探针类别，构建 debug / release / release-oc；runner `local`。
- absolute.jsonl：456 行（Precision::ABSOLUTE；scan 33，sd 18，sweep 405）；sd-evidence.jsonl：18 行（obl-0312，HIGH）；references.jsonl：110 个 2^20 参照。
- cases.jsonl 结果分类合计：correct 1035，silent_error 0，debug_panic 12，release_panic 12，hang 0。

### 结果分类（cases.jsonl 的 matrix 段，按探针 × 构建）

每格为该探针在该构建下 3 入口（union / difference / simplify）× 3 策略（auto / tree / frag）× 2 变体（subprocess / catch_unwind）共 18 行的统计；silent = silent_error，d_panic / r_panic = debug_panic / release_panic。

| 探针 | 类别 | 坐标在文档区间内 | oracle | debug | release | release-oc |
|---|---|---|---|---|---|---|
| BoundMax | range | 是 | exact | 18/18 correct | 18/18 correct | 18/18 correct |
| BoundMin | range | 是 | exact | 18/18 correct | 18/18 correct | 18/18 correct |
| JustOutside | range | 否 | exact | correct 12, d_panic 6 | 18/18 correct | correct 12, r_panic 6 |
| IMin | range | 否 | exact | 18/18 correct | 18/18 correct | 18/18 correct |
| IMax | range | 否 | exact | 18/18 correct | 18/18 correct | 18/18 correct |
| Span2N1 | range | 否 | exact | correct 12, d_panic 6 | 18/18 correct | correct 12, r_panic 6 |
| ZeroLengthD01 | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| ZeroWidthCapsule | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| RegionLt3Points | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| ZeroAreaRegion | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| Bowtie | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| DuplicatePoints | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| CoincidentCutIn | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| LpcDuplicateContour | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| SubMicronGap | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| Empty | degenerate | 是 | x2p20+area | 18/18 correct | 18/18 correct | 18/18 correct |
| AbsNearConcurrentBundle | absolute | 是 | bound | 18/18 correct | 18/18 correct | 18/18 correct |
| AbsHalfIntegerGrid45 | absolute | 是 | bound | 18/18 correct | 18/18 correct | 18/18 correct |
| AbsThinStrip | absolute | 是 | bound | 18/18 correct | 18/18 correct | 18/18 correct |

### 预检边界（规则 ①）

| 界 | 界内 range 探针行 | 非 correct 行 |
|---|---|---|
| \|x\|, \|y\| ≤ 2^(N-2)-1 | 108 | 0 |

### 非 correct 行（cases.jsonl，按探针、构建、策略与说明去重）

| 探针 | 构建 | 策略 | 结果 | 行数 | 说明（panic 位置或与 oracle 的差异） |
|---|---|---|---|---|---|
| JustOutside | debug | frag | debug_panic | 6 | vendor/i_overlay-9.3.0-instrumented/src/split/grid_layout.rs:266: attempt to add with overflow |
| JustOutside | release-oc | frag | release_panic | 6 | vendor/i_overlay-9.3.0-instrumented/src/split/grid_layout.rs:266: attempt to add with overflow |
| Span2N1 | debug | frag | debug_panic | 6 | vendor/i_overlay-9.3.0-instrumented/src/split/grid_layout.rs:266: attempt to add with overflow |
| Span2N1 | release-oc | frag | release_panic | 6 | vendor/i_overlay-9.3.0-instrumented/src/split/grid_layout.rs:266: attempt to add with overflow |

### bound oracle 中按 uncertain 规则接受的拓扑差异

形状数 / 洞数与 2^20 参照不同，但最窄设计特征 ≤ UNCERTAIN_D_FACTOR · max(D_e, 1)（UNCERTAIN_D_FACTOR = 2），面积在 Σ⌈L_e⌉·D_e 以内，因此记为 correct。

| 文件 | 段 | 探针 | 行数 |
|---|---|---|---:|
| cases.jsonl | matrix | AbsNearConcurrentBundle | 18 |
| cases.jsonl | matrix | AbsThinStrip | 36 |
| cases.jsonl | scan | AbsNearConcurrentBundle | 23 |
| cases.jsonl | scan | AbsThinStrip | 3 |
| absolute.jsonl | scan | AbsNearConcurrentBundle | 25 |
| absolute.jsonl | scan | AbsThinStrip | 3 |
| absolute.jsonl | sweep | AbsNearConcurrentBundle | 9 |
| absolute.jsonl | sweep | AbsThinStrip | 108 |

### catch_unwind 变体

- cases.jsonl 的 panic 行共 24 行：subprocess 变体 12 行（子进程以 panic 退出），catch_unwind 变体 12 行，其中进程内接住 12 行、未接住 0 行。

### 修复轮数 K（Precision::HIGH）

K 为一次 split 调用中首轮之后的迭代数，取各调用最大值（与 S-A、S-D 相同）；−1 表示未知。

- matrix 段 debug 构建：未知: 6，K=0: 282，K=1: 36，K=2: 18。
- matrix 段 release 构建：K=0: 288，K=1: 36，K=2: 18。
- matrix 段 release-oc 构建：未知: 6，K=0: 282，K=1: 36，K=2: 18。
- 累积 D_obs 最大值（单位，S=1 时即 nm）：matrix 段 1.501529（AbsNearConcurrentBundle 规模 32，K = 2）；scan 段 5.864857（AbsNearConcurrentBundle 规模 425，K = 8）；obl-0312 0.729150（sd:obl-0312，K = 2）。

S-D obl-0312（sd-evidence.jsonl，HIGH，catch_unwind 变体）：

| 入口 | 策略 | 构建 | 结果 | K | 每次 split 调用的迭代数 |
|---|---|---|---|---|---|
| union | auto | debug | correct | 2 | [3] |
| union | auto | release | correct | 2 | [3] |
| union | auto | release-oc | correct | 2 | [3] |
| union | tree | debug | correct | 2 | [3] |
| union | tree | release | correct | 2 | [3] |
| union | tree | release-oc | correct | 2 | [3] |
| union | frag | debug | correct | 2 | [3] |
| union | frag | release | correct | 2 | [3] |
| union | frag | release-oc | correct | 2 | [3] |
| difference | auto | debug | correct | 2 | [3] |
| difference | auto | release | correct | 2 | [3] |
| difference | auto | release-oc | correct | 2 | [3] |
| difference | tree | debug | correct | 2 | [3] |
| difference | tree | release | correct | 2 | [3] |
| difference | tree | release-oc | correct | 2 | [3] |
| difference | frag | debug | correct | 2 | [3] |
| difference | frag | release | correct | 2 | [3] |
| difference | frag | release-oc | correct | 2 | [3] |

### 规模扫描（release 构建，Union，Strategy::Auto，HIGH 与 ABSOLUTE 并列）

| 探针 | 规模 | HIGH 结果 | HIGH K | HIGH 耗时 ms | ABSOLUTE 结果 | ABSOLUTE K | ABSOLUTE 耗时 ms | ABSOLUTE 末尾各轮 mark 数 |
|---|---|---|---|---|---|---|---|---|
| AbsNearConcurrentBundle | 150 | correct | 5 | 70.2 | correct | 6 | 84.6 | [2387, 781, 335, 108, 50, 2]（共 7 轮） |
| AbsNearConcurrentBundle | 175 | correct | 6 | 107.3 | correct | 7 | 138.2 | [951, 406, 191, 42, 18, 0]（共 8 轮） |
| AbsNearConcurrentBundle | 200 | correct | 6 | 140.2 | correct | 11 | 250.9 | [39, 13, 4, 4, 6, 0]（共 12 轮） |
| AbsNearConcurrentBundle | 225 | correct | 7 | 216.1 | correct | 34 | 973.4 | [8, 8, 8, 8, 8, 0]（共 35 轮） |
| AbsNearConcurrentBundle | 250 | correct | 6 | 246.8 | correct | 37 | 1315.2 | [11, 10, 5, 12, 9, 0]（共 38 轮） |
| AbsNearConcurrentBundle | 275 | correct | 8 | 360.4 | correct | 9 | 409.7 | [666, 309, 166, 50, 12, 0]（共 10 轮） |
| AbsNearConcurrentBundle | 300 | correct | 7 | 391.9 | correct | 16 | 882.4 | [18, 19, 18, 18, 8, 0]（共 17 轮） |
| AbsNearConcurrentBundle | 325 | correct | 6 | 417.1 | correct | 10 | 672.9 | [644, 241, 111, 53, 12, 0]（共 11 轮） |
| AbsNearConcurrentBundle | 350 | correct | 8 | 625.9 | correct | 40 | 3049.1 | [4, 5, 4, 5, 3, 0]（共 41 轮） |
| AbsNearConcurrentBundle | 375 | correct | 7 | 562.3 | correct | 19 | 1449.6 | [4, 5, 4, 5, 4, 0]（共 20 轮） |
| AbsNearConcurrentBundle | 400 | correct | 7 | 634.2 | correct | 9 | 832.3 | [1125, 543, 250, 64, 15, 7]（共 10 轮） |
| AbsNearConcurrentBundle | 425 | correct | 8 | 889.2 | correct | 10 | 1139.1 | [1149, 462, 149, 54, 13, 3]（共 11 轮） |
| AbsNearConcurrentBundle | 450 | correct | 9 | 1198.6 | correct | 14 | 1953.9 | [72, 29, 11, 5, 3, 0]（共 15 轮） |
| AbsNearConcurrentBundle | 475 | correct | 8 | 1174.2 | correct | 24 | 3472.5 | [4, 4, 4, 4, 8, 2]（共 25 轮） |
| AbsNearConcurrentBundle | 500 | correct | 8 | 1247.3 | correct | 12 | 1869.8 | [254, 109, 24, 19, 11, 4]（共 13 轮） |
| AbsNearConcurrentBundle | 525 | correct | 8 | 1349.1 | correct | 12 | 2106.8 | [300, 197, 79, 49, 26, 2]（共 13 轮） |
| AbsNearConcurrentBundle | 550 | correct | 8 | 1668.1 | correct | 16 | 3428.3 | [16, 16, 61, 48, 9, 0]（共 17 轮） |
| AbsNearConcurrentBundle | 575 | correct | 7 | 1562.2 | correct | 13 | 3055.2 | [249, 99, 12, 7, 2, 0]（共 14 轮） |
| AbsNearConcurrentBundle | 600 | correct | 8 | 1762.9 | correct | 21 | 4622.2 | [16, 4, 4, 4, 8, 2]（共 22 轮） |
| AbsNearConcurrentBundle | 625 | correct | 8 | 2068.9 | correct | 36 | 8872.2 | [11, 14, 11, 14, 11, 0]（共 37 轮） |
| AbsNearConcurrentBundle | 650 | correct | 8 | 2399.7 | hang | 92 | 20476.3 | [10, 10, 10, 10, 10, 0]（共 93 轮） |
| AbsNearConcurrentBundle | 675 | correct | 8 | 2587.9 | correct | 24 | 7605.0 | [14, 14, 4, 4, 4, 2]（共 25 轮） |
| AbsNearConcurrentBundle | 700 | correct | 9 | 3151.2 | correct | 14 | 4998.4 | [263, 51, 15, 11, 13, 2]（共 15 轮） |
| AbsNearConcurrentBundle | 725 | correct | 9 | 3514.4 | correct | 16 | 6464.8 | [118, 35, 18, 4, 11, 2]（共 17 轮） |
| AbsNearConcurrentBundle | 750 | correct | 9 | 3320.1 | correct | 26 | 8783.6 | [10, 8, 10, 4, 5, 0]（共 27 轮） |
| AbsNearConcurrentBundle | 775 | correct | 9 | 3586.2 | hang | 113 | 31541.1 | [10, 10, 10, 10, 9, 0]（共 114 轮） |
| AbsNearConcurrentBundle | 800 | correct | 9 | 3566.0 | correct | 20 | 6806.8 | [4, 4, 4, 4, 7, 2]（共 21 轮） |
| AbsHalfIntegerGrid45 | 64 | correct | 1 | 43.0 | correct | 1 | 42.5 | [49408, 0]（共 2 轮） |
| AbsHalfIntegerGrid45 | 128 | correct | 1 | 218.7 | correct | 1 | 227.1 | [197120, 0]（共 2 轮） |
| AbsHalfIntegerGrid45 | 256 | correct | 1 | 1307.7 | correct | 1 | 1245.1 | [787456, 0]（共 2 轮） |
| AbsThinStrip | 128 | correct | 1 | 128.2 | correct | 1 | 122.0 | [132096, 0]（共 2 轮） |
| AbsThinStrip | 256 | correct | 1 | 577.7 | correct | 1 | 562.7 | [526336, 0]（共 2 轮） |
| AbsThinStrip | 512 | correct | 1 | 1569.4 | correct | 1 | 1591.8 | [1554509, 0]（共 2 轮） |

### Precision::ABSOLUTE 的 K 分布（absolute.jsonl）

scan 段每个规模只有 1 行，见上表；此表列 sweep 段（3 构建 × 3 入口 × 3 策略）与 sd 段。

| 段 | 探针 | 规模 | 行数 | 结果 | K 分布 | K 最大 |
|---|---|---|---|---|---|---|
| sd | sd:obl-0312 | 0 | 18 | 18/18 correct | K=2: 18 | 2 |
| sweep | AbsNearConcurrentBundle | 8 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsNearConcurrentBundle | 16 | 27 | 27/27 correct | K=2: 9，K=3: 18 | 3 |
| sweep | AbsNearConcurrentBundle | 32 | 27 | 27/27 correct | K=3: 27 | 3 |
| sweep | AbsNearConcurrentBundle | 64 | 27 | 27/27 correct | K=9: 27 | 9 |
| sweep | AbsNearConcurrentBundle | 128 | 27 | 27/27 correct | K=9: 27 | 9 |
| sweep | AbsHalfIntegerGrid45 | 2 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsHalfIntegerGrid45 | 4 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsHalfIntegerGrid45 | 8 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsHalfIntegerGrid45 | 16 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsHalfIntegerGrid45 | 32 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsThinStrip | 4 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsThinStrip | 8 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsThinStrip | 16 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsThinStrip | 32 | 27 | 27/27 correct | K=1: 27 | 1 |
| sweep | AbsThinStrip | 64 | 27 | 27/27 correct | K=1: 27 | 1 |

全部 ABSOLUTE 运行（456 行）：K=1: 303，K=2: 27，K=3: 45，K=6: 1，K=7: 1，K=9: 56，K=10: 2，K=11: 1，K=12: 2，K=13: 1，K=14: 2，K=16: 3，K=19: 1，K=20: 1，K=21: 1，K=24: 2，K=26: 1，K=34: 1，K=36: 1，K=37: 1，K=40: 1，K=92: 1，K=113: 1。

ABSOLUTE_K_MAX=113

### release-oc 开销（spikes/results/S-C/ci，github-ubuntu-latest）

S-A 语料，`e6_union_difference`，S=1、ε=100 nm，单线程，p50 为 nearest-rank 中位数（ms）；release 列来自同一 CI 作业，仅作对照。

| 族 | 规模 | 输入边 | release-oc p50 | 次数 | panic | release p50 | oc / release |
|---|---|---|---|---|---|---|---|
| CapsuleGridT | 10000 | 10088 | 7.1 | 30 | 0 | 6.0 | 1.188 |
| PourMinusClearance | 10000 | 10047 | 7.1 | 30 | 0 | 6.4 | 1.116 |
| PadFlashUnion | 10000 | 10128 | 7.4 | 30 | 0 | 6.7 | 1.103 |
| PlaneAntipads | 10000 | 9748 | 4.8 | 30 | 0 | 4.2 | 1.152 |
| PanelSr4x6 | 10000 | 10087 | 4.5 | 30 | 0 | 3.8 | 1.175 |
| PaintedPour | 10000 | 10032 | 7.3 | 30 | 0 | 6.1 | 1.196 |
| FlexStrip1200mm | 10000 | 10028 | 5.9 | 30 | 0 | 4.7 | 1.273 |
| CapsuleGridT | 100000 | 100014 | 91.7 | 30 | 0 | 79.4 | 1.155 |
| PourMinusClearance | 100000 | 100085 | 87.3 | 30 | 0 | 77.6 | 1.124 |
| PadFlashUnion | 100000 | 100054 | 91.3 | 30 | 0 | 82.2 | 1.110 |
| PlaneAntipads | 100000 | 100950 | 81.6 | 30 | 0 | 71.9 | 1.135 |
| PanelSr4x6 | 100000 | 100009 | 75.7 | 30 | 0 | 64.5 | 1.174 |
| PaintedPour | 100000 | 100016 | 120.8 | 30 | 0 | 103.9 | 1.163 |
| FlexStrip1200mm | 100000 | 100042 | 76.3 | 30 | 0 | 62.4 | 1.222 |
| CapsuleGridT | 1000000 | 1000205 | 1098.9 | 10 | 0 | 950.6 | 1.156 |
| PourMinusClearance | 1000000 | 1000046 | 1148.0 | 10 | 0 | 1030.5 | 1.114 |
| PadFlashUnion | 1000000 | 1000128 | 1212.6 | 10 | 0 | 1086.9 | 1.116 |
| PlaneAntipads | 1000000 | 1000126 | 1022.4 | 10 | 0 | 904.2 | 1.131 |
| PanelSr4x6 | 1000000 | 1000075 | 944.9 | 10 | 0 | 827.0 | 1.143 |
| PaintedPour | 1000000 | 1000008 | 1297.4 | 10 | 0 | 1126.6 | 1.152 |
| FlexStrip1200mm | 1000000 | 1000048 | 917.8 | 10 | 0 | 763.9 | 1.201 |

- release-oc 记录 21 个，panic 合计 0，其他异常 0；1e6 p50 最大 1298 ms（PaintedPour，向上取整），BUDGET_MS=5000。
- 输出与 S-A CI 的 release 记录（spikes/results/S-A/ci）对照：21 个可比记录中 hash_sorted 相同 21 个。

### 判定输入

- PRECHECK_BOUND：2^(N-2)-1。
- ABSOLUTE：hang 2 行，K > 64 的行 2 行 → disabled。
- HANG_ISOLATION：HIGH + release 的 hang 行 0 行（cases.jsonl 与 sd-evidence.jsonl；其他构建 0 行）→ not_needed。
- OVERFLOW_CHECKS_SECOND_LINE：adopted。
- 「预检判为合法却得到非正确结果 → 收紧预检边界」→ PRECHECK_BOUND=2^(N-2)-1
- 「静默错误或 panic 用例进入强制预检清单」→ 强制预检清单 3 条
- 「出现挂起 → 单独立项做挂起隔离」→ HANG_ISOLATION=not_needed
- 「ABSOLUTE 出现挂起或 K > 64 → 禁用 ABSOLUTE」→ ABSOLUTE=disabled
- 「overflow-checks 在合法语料零误报且开销在预算内 → 作为第二道防线」→ OVERFLOW_CHECKS_SECOND_LINE=adopted

## 强制预检清单

本段供 TASK-013 逐条实现 `precheck_item_<n>`（PC-006）。

- 第 1 条固定为坐标界。
- 其后每条对应 cases.jsonl 中出现过 silent_error、debug_panic 或 release_panic 的一个探针类别（probe 字段去重，按探针顺序）。
- 条目由 `sc-decide --precheck-list` 生成，下面原样照录。

1. **坐标界** —— 输入特征：任一输入顶点超出 |x|, |y| ≤ PRECHECK_BOUND（PRECHECK_BOUND=2^(N-2)-1，N = 64 时 B = 4611686018427387903）；预检谓词：`x < -B || x > B || y < -B || y > B`（i64 比较，B = 4611686018427387903）；诊断：拒绝该层，报告最远顶点及来源图元，提示检查单位换算、SCALE_S 与原点偏移。
2. **JustOutside**（实测：debug_panic 6、release_panic 6 / 54 行；首例：union frag debug 构建，grid_layout.rs:266: attempt to add with overflow）—— 输入特征：坐标恰好越出文档闭区间 [−2^(N−2), 2^(N−2)−1] 一个单位；预检谓词：`x > 2^(N-2)-1 || x < -2^(N-2)`（y 同）；诊断：拒绝该层；报告越界顶点与 SCALE_S、原点偏移，提示检查单位换算。
3. **Span2N1**（实测：debug_panic 6、release_panic 6 / 54 行；首例：union frag debug 构建，grid_layout.rs:266: attempt to add with overflow）—— 输入特征：同一操作内坐标跨度 ≥ 2^(N−1)，差值不能用 i64 表示；预检谓词：`(max_x as i128 - min_x as i128) >= 1 << 63`（y 同）；诊断：拒绝该操作，报告两端顶点；必要时分块处理。

说明：

- 第 2、3 条的输入都会先被第 1 条拒绝：JustOutside 的坐标越出 ±B，Span2N1 的右端 x = 2^62 > B。两条仍单独列出，一是满足 PC-006“每个出错探针类别一条”，二是让诊断指出具体原因（越界 1 个单位、跨度 ≥ 2^63）。
- 第 1 条取对称界 |x|, |y| ≤ 2^62 − 1，比文档闭区间少一个值 −2^62（BoundMin 在 −2^62 上全部 correct）。
- 没有出错的类别不进入清单：IMin、IMax、全部退化输入与 ABSOLUTE 探针。其中 IMin、IMax 同样会被第 1 条拒绝。

## 判定

规则原文：前 4 条逐字照抄 findings.json#spike_scope.S-C.decision_rules，第 5 条逐字照抄任务定义。下面代入 `spikes/results/S-C` 的数据。落实方式依任务定义：

- PRECHECK_BOUND：[−2^(N−2), 2^(N−2)−1] 内全部 correct 时取 2^(N-2)-1，否则收紧为 2^(N-3) 并复测。
- ABSOLUTE=disabled：当且仅当 ABSOLUTE 下出现 hang 或 K > 64。
- OVERFLOW_CHECKS_SECOND_LINE=adopted：当且仅当 release-oc 在 S-A 合法语料（7 族 × 1e4 / 1e5 / 1e6）上 0 次 panic，且 ubuntu-latest 上 1e6 边 p50 ≤ 5000 ms。
- HANG_ISOLATION=needed：当且仅当产品配置（Precision::HIGH、显式 Solver、release）下出现 hang。

① 「预检判为合法却得到非正确结果 → 收紧预检边界」

- 代入：
  - 文档区间内的范围探针 BoundMax、BoundMin（坐标到 2^62 − 1 与 −2^62，同一操作内跨度最大 2^63 − 1）：3 构建 × 3 入口 × 3 策略 × 2 变体共 108 行，全部 correct，与精确结果逐顶点相同。
  - 区间内的其余探针在 HIGH 下同样全部 correct：退化输入 10 类 540 行、ABSOLUTE 探针 3 类 162 行、scan 段 33 行、obl-0312 18 行。
  - 没有触发收紧循环（cases.jsonl 中没有 tighten 段）。
- 结论：不收紧，`PRECHECK_BOUND=2^(N-2)-1`，N = 64 时 B = 4611686018427387903。

② 「静默错误或 panic 用例进入强制预检清单」

- 代入：
  - silent_error 0 行。
  - panic 24 行，全部是区间外的 JustOutside 与 Span2N1 在 Strategy::Frag 下：debug_panic 12 行、release_panic 12 行（release-oc 构建）。位置都是 `split/grid_layout.rs:266`（attempt to add with overflow）。
  - 同样 12 个组合在 release 构建下没有 panic，输出也与精确结果相同（wrap 后碰巧正确，见 Concerns 6）。
- 结论：强制预检清单 3 条（坐标界、JustOutside、Span2N1）。

③ 「出现挂起 → 单独立项做挂起隔离」

- 代入：
  - HIGH 下没有 hang。cases.jsonl 1059 行与 sd-evidence.jsonl 18 行中，最长墙钟时间 3.589 s，出现在 scan 段 AbsNearConcurrentBundle 775 条（release，K = 9）。
  - hang 只出现在 Precision::ABSOLUTE 下（absolute.jsonl 2 行）。按任务定义，它只影响 ABSOLUTE 键。
- 结论：`HANG_ISOLATION=not_needed`。

④ 「ABSOLUTE 出现挂起或 K > 64 → 禁用 ABSOLUTE」

- 代入：
  - absolute.jsonl 共 456 行，ABSOLUTE_K_MAX = 113。
  - hang 2 行，K > 64 也是这 2 行，都是 scan 段 AbsNearConcurrentBundle（release，Union，Auto）：650 条 K = 92、20.5 s；775 条 K = 113、31.5 s。
  - sweep 段（≤ 128 条）K ≤ 9，全部 correct；obl-0312 在 ABSOLUTE 下 K = 2，全部 correct。
- 结论：`ABSOLUTE=disabled`。S1 本来就不使用 ABSOLUTE（TASK-013）。

⑤ 「overflow-checks 在合法语料零误报且开销在预算内 → 作为第二道防线」

- 代入（CI 参考机 github-ubuntu-latest）：
  - release-oc 在 S-A 语料 7 族 × 1e4 / 1e5 / 1e6 上共 21 个记录，panic 0，其他异常 0。
  - 1e6 p50 最大 1298 ms（PaintedPour，向上取整），BUDGET_MS = 5000。
  - 同一作业中 release 构建的 1e6 p50 为 764–1127 ms，release-oc 是它的 1.11–1.20 倍（1e4 / 1e5 档为 1.10–1.27 倍）。
  - 21 个 release-oc 记录的 hash_sorted 与 S-A CI 的 release 记录逐个相同。
  - S-C 中区间内的探针在 release-oc 下也没有 panic；release-oc 的 12 次 panic 都来自区间外输入，即真实溢出。
- 结论：`OVERFLOW_CHECKS_SECOND_LINE=adopted`。

## Concerns

1. **replan 触发检查：不需要追加挂起隔离任务，TASK-013 的设计也不需要修改。**
   - HANG_ISOLATION=not_needed，所以不需要 plan --revise 追加挂起隔离任务。
   - 预检结论都在 TASK-013 已有的设计范围内：
     - PRECHECK_BOUND 取文档界，没有收紧。
     - 清单 3 条，对应 `precheck_item_1`–`precheck_item_3`。
     - OVERFLOW_CHECKS_SECOND_LINE=adopted，按 TASK-013 的条件动作在根 Cargo.toml 的 [profile.release] 加 `overflow-checks = true`。
     - catch_unwind 包装：本 spike 中 12/12 个 panic 都在进程内接住（panic = unwind，lto = fat）。
   - 需要下游知道的是 Concerns 2：K 与 D_obs 在对抗输入下远超 S-A 的数值。
2. **HIGH 下的 K 与 D_obs 超出 S-A 的数值。**
   - obl-0312 在 HIGH 下复现 K = 2：3 构建 × 3 策略 × Union / Difference，18/18 行，每次 split 调用 3 轮，累积 D_obs = 0.729150 单位。ABSOLUTE 下同样是 K = 2。
   - 对抗输入的 K 更大：AbsNearConcurrentBundle 主矩阵（32 条）K = 2，scan 段（150–800 条）K = 5–9，累积 D_obs 最大 5.864857 单位（S=1 时即 nm）。S-A 的对应数值是 `REPAIR_ROUNDS_K_MAX=1`、max D_obs 0.708553 nm。
   - 影响：HIGH 每个修复轮把吸附半径² 翻倍（`split/snap_radius.rs:24-31`），K = 9 时半径约 22.6 单位。S-D Concerns 7 建议 K ≥ 3 时重新评估 2·D。依赖 K ≤ 1 或固定 D_EMP_NM 的下游设计（TASK-016 的 uncertain 规则）需要知道这一点。
   - 本条不改变 S-C 的四个 key。
3. **correct 中包含按 uncertain 规则接受的拓扑差异。**
   - 数量：HIGH 下 80 行（AbsNearConcurrentBundle、AbsThinStrip），ABSOLUTE 下 145 行。
   - 判定方式：形状数 / 洞数与 2^20 参照不同，但最窄设计特征（1–2 单位）≤ 2·max(D_e, 1)，按 S-D 的 UNCERTAIN_D_FACTOR=2 记为 correct；面积都在 bound 以内（见 Measurements）。例如 775 条在 HIGH 下得到 1 个形状 10 个洞，参照为 1 个形状 0 个洞。
   - 如果把这些行改记为 silent_error：清单会增加 AbsNearConcurrentBundle、AbsThinStrip 两条（诊断为“保留结果并标记 uncertain”）；四个 key 不变。
   - 这些特征宽 1–3 nm，远小于 PCB 的实际特征。
4. **ABSOLUTE 的修复轮数没有已知上界。**
   - 机制：修复循环 `while need_to_fix && segments.len() > 2`（`split/solver_tree.rs:59-101`、`split/solver_fragment.rs:39-82`）没有轮数上限。HIGH 靠每轮扩大吸附半径收敛；ABSOLUTE 的半径² 固定为 1（progression 0）。
   - 观测：650 条共 93 轮，其中连续 80 轮每轮 10 个 mark；775 条共 114 轮，其中连续 89 轮每轮 10 个 mark。规模与 K 不单调：625 条 36 轮，800 条 20 轮。
   - 推断（本次未观察到）：更大或其他对抗输入可能需要更多轮，甚至不终止。ABSOLUTE=disabled 不依赖这一推断。
5. **hang 的判定依赖墙钟时间。**
   - 本机分类时并行 11 个子进程。ABSOLUTE scan 的 625 条（8.88 s）与 750 条（8.79 s）接近 10 s 阈值，逐行分类会随机器负载变化。
   - 两个 key 都不受影响：ABSOLUTE=disabled 仅凭 K > 64 即可成立；HIGH 下最长 3.6 s，离阈值很远。
6. **Frag 的列位置在跨度 ≥ 2^63 时溢出。**
   - 位置：`split/grid_layout.rs:262-266` 的 `(index << power) + min_x` 超出 i64。debug 与 release-oc 下 panic；release 下静默 wrap，本组探针的 release 结果碰巧与精确结果相同，不能推广。
   - 触发条件：Strategy::Auto 在段数 > 32,000 时同样走 fragment solver（`core/solver.rs:146,180-185`），所以大图层在 Auto 下也会到达这里。
   - 对照：IMin / IMax（坐标为 i64 极值，跨度 2L）在三种构建、三种策略下全部 correct。本次观察到的失效条件是跨度，不是坐标绝对值。预检仍按文档的绝对值界（第 1 条），它也排除了跨度 ≥ 2^63 的输入。
7. **CI 参考机与 S-A 不是同一种 CPU。**
   - 本次 sc-timing 作业运行在 AMD EPYC 7763（4 核）上，S-A 运行在 Intel Xeon Platinum 8573C 上。release 的 1e6 p50 最大值：本次 1127 ms，S-A 的 I64_1E6_P50_MS 为 1070 ms。
   - release-oc 最大 1298 ms，与预算 5000 ms 仍有约 3.9 倍余量。
   - 两台 CI 机器的 hash_sorted 完全相同。
8. **oracle 的独立性有限。**
   - 范围探针：期望结果是独立构造的精确几何。
   - 退化探针：比对 2^20 放大参照（同一引擎）与解析面积。
   - 不精确输入：S-D 误差模型，参照同样来自 i_overlay（同 S-D Concerns 1）。与网格分辨率无关的算法级错误只有前两类 oracle 能发现。
9. **分类只在本机运行。**
   - cases.jsonl / absolute.jsonl 来自本机：WSL2，Intel Core Ultra 9 185H，22 逻辑核。
   - 整数结果与机器无关：S-B 在本机与三个 CI 平台（含 macOS aarch64）上的 11,200 次运行输出逐字节一致；S-A 语料的计时输出在本机、两台 CI 机器上的 hash_sorted 也相同。只有 hang 判定依赖速度。
10. **与任务定义的偏差。**
    - 挂起：hang 仍按 10 s 判定，但子进程到 120 s 才被杀掉，以便记录慢速运行的 K。
    - ABSOLUTE 运行：对抗输入另加 sweep 与 scan 两段。scan 只在 release、Union、Auto 下运行，同规模的 HIGH 行写入 cases.jsonl（stage = scan），用于对照。
    - 文件与字段：obl-0312 证据写入 sd-evidence.jsonl（HIGH）与 absolute.jsonl 的 sd 段。absolute.jsonl 与 cases.jsonl 同一行格式，字段多于任务要求的 probe、build、repair_rounds、outcome。
    - oracle：退化探针同时要求 2^20 放大一致与解析面积一致。不精确输入用 S-D 误差模型，并按 UNCERTAIN_D_FACTOR 豁免窄特征的拓扑差异（Concerns 3）。
    - 范围探针：以引擎单位放置，不乘 SCALE_S（SCALE_S=1，结果相同）。
    - catch_unwind 变体：同样在独立子进程中运行，避免一例挂起或 abort 影响其他用例。是否在进程内接住记录在 caught 字段。
    - 计时次数：每档 30 次，1e6 档 10 次。
    - 提交顺序：CI 运行的是 commit `3986357`。之后的 `dd86df7` 只改了 sc-decide 的 Measurements 输出（增加 uncertain 豁免表与 D_obs 最大值）和 sb.rs 的 rustfmt 排版，不影响 CI 上运行的 `sb` 与 `sc --timing-only`。

## Decision
PRECHECK_BOUND=2^(N-2)-1
ABSOLUTE=disabled
OVERFLOW_CHECKS_SECOND_LINE=adopted
HANG_ISOLATION=not_needed
