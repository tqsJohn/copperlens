# S-D spike：2^20 放大参照下的面积误差界 |ΔA| ≤ ΣL_e·D_e、拓扑变化阈值与事后证书（G13）

TASK-002。判定规则原文取自 findings.json#spike_scope.S-D.decision_rules（逐字见“判定”段）。全部数据在本地生成：S-D 只做整数运算，不计时，结果与机器无关（同一命令两次运行写出的 5 个结果文件逐字节相同）。原始数据和 `## measure 工作量计量（plan 登记）

1. **来源。** 本节由 S1 第三轮 gap-fix 计划（run-plan-gaps-3）的 TASK-007 / TASK-009 登记，不是 sd-decide 的输出。证书两项权重与 CERT_WORK_MAX 由用户在 RT-B1 (a′) 续跑时裁定，按 spike 消费规则登记到 ## Decision 段（`crates/copperlens-engine/src/measure/config.rs` 中有对应的 `// spike:` 记录行，由 `tests/measure_spike_constants.rs` 校验）；其余常量为计划决策值，只在本节登记。原始数据在 execute Run 的 evidence（t007-r2、t009）。
2. **单位。** tick = 参考机（本机 release，lto = fat，热点包 opt-level 3）上的预测 ns；overlay 单位 = E + F + 2X（输入边、i_overlay 扫描分段、合成交点）；证书 = CE·(E + X_cert) + WV·(W_self + W_cross)；证书闸门计数 = winding_visits + leaf_checks + seg_hits（CertStats::work）。
3. **证书两项权重（TASK-007，用户裁定 800 / 26）。** 按模型计价口径 cert_ns = CE·(E + X_cert) + WV·work 拟合 6 个语料（`scripts/perf/gen-measure-cost.sh`，证书耗时为空闲机 3 次中位数）：

   | 语料 | E + X_cert | work | 证书 ms（实测） | 800 / 26 预测 ms | 残差 |
   |---|---|---|---|---|---|
   | zig 12000 3000 | 2,015,520 | 130,870,680 | 5171 | 5015 | −3% |
   | zig 24000 3000 | 3,647,040 | 249,213,360 | 8904 | 9397 | +6% |
   | zig 50000 3000 | 7,182,000 | 505,622,500 | 15909 | 18892 | +19% |
   | stripes 10000 | 660,000 | 138,640,000 | 3888 | 4133 | +6% |
   | stripes 20000 | 1,320,000 | 277,280,000 | 9227 | 8265 | −10% |
   | stripes 60000 | 3,960,000 | 831,840,000 | 32876 | 24796 | −25% |

   无约束最小二乘得 CE ≈ −611、WV ≈ 41.5（CE 为负，不可用）；在 CE ∈ [800, 4000]、WV ∈ [5, 35] 内按相对误差约束拟合得 CE = 800、WV = 26。早先按计划口径（V = 输出顶点）拟合的 3218 / 23 被套到 4–5 倍大的 E + X_cert 上，使真实语料 z50k 在预检被阻断，已弃用。
4. **CERT_WORK_MAX（TASK-007 步骤 2 (h)，path=b）。** `CERT_FEASIBILITY a4_work=831840000 real_max_work=505622500 ratio=1.65 conv_cap=1442307692 verdict=ok lo=1011245000 hi=1442307692 pick=1200000000 cert_work_max=1200000000 in_range=1`。RT-B1 按 (a′)：stripes 类对抗输入由标定后的合成预检单独阻断，证书闸门只作安全网，超限时 copper_area 为 Blocked，不降级为 empirical。

## Decision` 段可以用下面两条命令复算：

```
cargo run --release --manifest-path spikes/Cargo.toml -p spike-harness --features instrument -- sd --out spikes/results/S-D
cargo run --release --manifest-path spikes/Cargo.toml -p spike-harness --features instrument -- sd-decide --results spikes/results/S-D
```

`sd-decide` 只读取 `cases.jsonl` 与 `counterexamples.jsonl`，重算两项结论，并核对 `certificates.json`、`topology.json` 与重算结果是否一致（不一致时 exit 1）。两条命令启动时都会先检查 `docs/spikes/S-A.md` 的 `## Decision` 段（PC-010）：缺少 SCALE_S、EPSILON_NM、E6、D3_ENGINE 中任一项，或者出现 E6=flipped、D3_ENGINE=reevaluate，都以 exit 2 停止。

## 引擎配置

S-A `## Decision` 段原值如下（PC-010 门禁通过：`E6=adopted`、`D3_ENGINE=i64`）：

```
SCALE_S=1
EPSILON_NM=100
```

- 引擎：i64。`Overlay::<i64>::new_custom(输入边数, IntOverlayOptions::default(), Solver { strategy: Strategy::Auto, precision: Precision::HIGH, multithreading: None })`，Subject / Clip 逐轮廓调用 `add_contour`，再 `overlay(OverlayRule::Union | OverlayRule::Difference, FillRule::NonZero)`。这是 harness 的 `engine::boolean`，与 S-A 相同。
- 被测运算：输入坐标 ×SCALE_S（=1）。参照运算：同一输入坐标 ×2^20，引擎配置不变。
- 插桩：使用 `--features instrument`，即 i_overlay 插桩副本 `spikes/vendor/i_overlay-9.3.0-instrumented` 的 `spike-instrument`，它只加计数器。D_obs 与 S-A 同口径：对每个被取整或被吸附到端点的分裂点，量它到“被分裂线段所在直线”的距离；一次布尔调用内每轮取最大值，再把各轮相加（累积界，微单位向上取整）。D_e = ⌈D_obs⌉，单位是被测网格单位。K 是一次调用中第一轮之后的 split 轮数。
- 同心圆弧的三角运算采用 S-A 的 `TRIG_RECOMMENDATION=q62_table`（1024 项 Q62 表）。步长求解与 S-A 的 E6 多边形化相同（`e6::step_for`，ε = EPSILON_NM）。
- 本机环境：WSL2，Intel Core Ultra 9 185H（22 个逻辑核），rustc 1.98.0。用例之间并行执行，每个线程有独立的计数器，输出按用例顺序写出；每次布尔运算本身是单线程。

## 语料

语料全部由 `spikes/corpus/src/sd.rs` 程序生成（SplitMix64，不读取外部文件），共 2308 例。

**随机斜边多边形（oblique，1000 组 × {Union, Difference} = 2000 例）**：第 i 组的 seed = `0x5D00_0001 + i`。近重合间距 g = [0, 1, 2, 3][i mod 4]，细条宽 t = [1, 2, 3][(i div 4) mod 3]，单位都是输入网格单位（S=1 时等于被测网格单位）。组原点在 [−2^38, 2^38]² 内随机选取，所有坐标满足 |x|, |y| ≤ 2^40（单元测试对 1000 组逐一检查）。每组的轮廓如下：

| 轮廓 | 特征 | Union | Difference |
|---|---|---|---|
| 0 P（Subject） | 4–40 顶点的“带屋顶”多边形：底边 AB 取本原勾股方向，屋顶由随机斜边组成 | — | — |
| 1 T1 | 宽 t 的细条，与 AB 相交一次（70–110°） | 凸出 | 槽 |
| 2 T2 | 宽 t 的细条，横穿 P | 两个凸出 | 切缝（P 分成两块） |
| 3 T3 | AB 下方的独立细条，宽 t | 独立的细条形状 | — |
| 4 T4 | P 内部的独立细条，宽 t | — | 细洞 |
| 5 N_cup | AB 下方的 U 形，内边在 v = −g，两腿穿过 AB | 宽 g 的细洞 | 两个缺口 |
| 6 N_arch | AB 上方的拱形，内边在 v = +g，两腿穿过 AB | 两个凸起 | 宽 g 的细岛 |
| 7.. L1–L3 | 2–3 个洞，彼此相隔宽 t 的墙 | — | 相邻的洞 |
| 最后一个 Q | 3–12 顶点的随机星形多边形，跨过屋顶 | 凸起 | 咬口 |

g = 0 时，N_cup / N_arch 的内边与 AB 共线重叠。各特征在 AB 的局部坐标系中各占一条带，设计上只有上表中的特征是窄的；但随机屋顶与 Q 之间偶尔会出现更窄的“顶点到非邻接线段”近距（见 Measurements）。所有设计宽度都是精确整数：特征方向取本原勾股方向 d = (a, b)，|d| = c；两条平行线相距 w，当且仅当它们之间的整数偏移 o 满足 cross(d, o) = w·c，用扩展欧几里得算法求解。每例的输入（全部轮廓）有 47–95 个顶点。

**同心圆弧（arc，308 例）**：圆心 (300 000 000, −300 000 000) nm，半径 0.1 / 1 / 5 / 25 mm。共 4 个圆和 24 个环形扇区（6 个半径对 × 4 个角度范围 (0, 256)、(37, 251)、(301, 717)、(500, 1100)，单位是 1/1024 圈，≥ 1024 时回绕）。顶点在全局 1/1024 圈网格上，按 ε = 100 nm 求每个半径的步长，坐标 = 圆心 + trunc(r·(cos, sin))，与 harness E6 圆的顶点相同。扇区端角在全局网格上，但不一定是该半径步长的整数倍。用例分四类：

- 圆 × 扇区，要求 r_in ≤ r ≤ r_out：Union、圆 − 扇区、扇区 − 圆，共 192 例。
- 同一环上角度范围不同的两个扇区：Union、Difference，共 72 例。
- 共用一个半径、角度范围相同的内外扇区：Union、外 − 内，共 32 例。
- 两个圆：Union、大 − 小，共 12 例。

每例输入有 146–1926 个顶点。25 mm 的圆在 ε=100 nm 时受 MIN_STEP 封顶（S-A Concerns 5）。

## 参照方法

- **参照**：把同一输入坐标 ×2^20，再做相同的布尔运算。输入满足 |x|, |y| ≤ 2^40，放大后 ≤ 2^60 < 2^62。参照本身也有取整：它的 D_obs（记为 D_ref，单位是参照网格单位）全部 ≤ 0.689656，折合被测网格不超过 6.6×10⁻⁷ 单位。参照没有发生端点吸附。
- **面积**：两边都用 `canon::area_i128`（逐轮廓 i128 checked shoelace，结果是 2A）。公分母取 a_den = 2^41·S²，a_test_num = area2_test·2^40，a_ref_num = area2_ref·S²，ΔA = (a_test_num − a_ref_num) / a_den，单位是输入网格单位²。这三个整数以十进制字符串写入 cases.jsonl，全程不经过 f64。
- **bound**：bound = Σ_e ⌈|e|⌉·D_e，e 取被测输出的全部边，⌈|e|⌉ = ⌈√(dx²+dy²)⌉ 用整数平方根求得，单位是被测网格单位²（字段 bound_units）。自然反例的判定为 |a_test_num − a_ref_num| > bound_units·2^41，等价于 |ΔA| > bound / S²。另外记录“超出参照余量”：把参照自身的 Σ⌈L_ref⌉·D_ref 加到 bound 上之后仍然超出的情况。
- **拓扑**：比较被测与参照的 shapes 数和 holes 数。发生拓扑变化时，w 取该例最窄特征的宽度，即 min(设计宽度, 实测近距)。设计宽度在 g > 0 时为 min(t, g)，否则为 t；实测近距是输入中顶点到非邻接线段的最小正距离（只搜索 64 单位以内，用精确整数比较）。T_max 是所有拓扑变化例中 w 的最大值，UNCERTAIN_D_FACTOR = max(2, max ⌈w / D_e⌉)，其中 D_e 取各例自己的值。本语料中拓扑变化例的 D_e 都是 1，所以结果与任务公式 max(2, ⌈T_max / D_obs⌉) 相同。
- **参照 oracle**（只用于筛选注入反例和定义“核验干净集”）：把被测输出放大 2^20/S 倍，与参照比较采样双向距离，即两边全部顶点和边中点到对方线段的距离（坐标加倍使中点为整数，用精确比较）。容差为 D_e·2^20/S + D_ref（参照单位），折合被测单位为 D_e + D_ref·S/2^20。
- **事后证书候选**：只用输入轮廓、被测输出和 D_e，不用参照，因此可以在运行期计算。所有距离判断都是整数精确比较：dist(p, ab) ≤ d ⇔ cross² ≤ d²·|ab|²，用 256 位乘积。
  - C1（单向）：每个输出顶点到最近输入线段的距离 ≤ D_e。
  - C2（双向）：满足 C1，并且每个输入顶点到最近输出线段的距离 ≤ D_e。
  - C3（精确边界，增补候选）：
    - 每条输出边的两个端点都落在同一条“输入共线段链”的 D_e 以内。共线段链是把共线且相接或重叠的输入线段合并后得到的最大线段。
    - 精确结果边界上的每个采样点都在某条输出线段的 D_e 以内。采样点是输入顶点和输入边中点，按每条关联边分别取。一个采样点在不在精确边界上，看它所在边两侧的填充在布尔规则下是否不同；每个操作数的填充按 NonZero 绕数计算，用符号扰动精确判定。
  - C4（角点，增补候选）：满足 C3，并且每个输出顶点都在精确结果某个“角点候选”的 D_e 以内。角点候选有两种：位于精确边界上的输入顶点；两条正常相交（不共端点、不共线重叠）的输入线段，此时要求到两条线段的距离都 ≤ D_e。依据是：精确布尔结果的每个顶点都属于这两种之一，而取整只会把它移动不超过 D。
- **注入反例**：只从同时满足“不是自然反例、拓扑与参照相同、通过 oracle”的干净例中注入。每例每类最多尝试 8 个固定 seed（`0x5DE0_0000_0000 + ((例序号·3 + 类序号) << 4) + 尝试序号`），只保留注入后不再通过 oracle 的变异，也就是真缺陷。三类注入如下：
  - shift_vertex：任选一个输出顶点，沿它入边的法向（随机一侧）移动 s 个单位，s ∈ [D_e+1, max(D_e+1, 4·D_e)]。两个分量都向远离零的方向取整，所以沿法向的位移 ≥ s。
  - drop_thin_strip：删除一条细轮廓（|2A| ≤ 4·周长，即平均宽度 ≤ 4 单位）。如果删的是外轮廓，它的洞也一并删除。
  - merge_holes：同一形状中两个相距 ≤ 8 单位的洞，换成它们的凸包（一个顺时针洞）。凸包不能包含或接触该形状的其他轮廓。
- **捕获与误报**：捕获指证书在反例上返回 false；误报指证书在干净例（非自然反例）上返回 false。另外给出“核验干净集”（干净且通过 oracle）上的误报。所选证书是捕获率 100% 的候选中干净集误报最少的那个，并列时取编号小的。
- **S=1024 交叉核对**：针对任务风险项“插桩若漏记某类位移，bound 会被低估而产生假反例”，每例另以 S=1024 运行一次，与同一个 2^20 参照比较，结果写入 `crosscheck-s1024.jsonl`。

## Measurements

下面的 ### 小节由 `spike-harness sd-decide --results spikes/results/S-D --measurements` 从结果文件生成，逐字粘贴。表中的“单位”指被测网格单位，S=1 时 1 单位 = 1 nm。

### 用例与 D_obs（被测 S=1，ε=100 nm）

D_obs 为累积界（每次布尔调用各轮最大位移之和，单位 = 被测网格单位），D_e = ⌈D_obs⌉；K 为单次 split 调用的修复轮数。

| kind | rule | 例数 | 输入顶点 min–max | D_e=0 | D_e=1 | D_e≥2 | max D_obs | max 单次位移 | 有吸附的例数 | max K |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| arc_circle_circle | difference | 6 | 330–1536 | 6 | 0 | 0 | 0.000000 | 0.000000 | 0 | 0 |
| arc_circle_circle | union | 6 | 330–1536 | 6 | 0 | 0 | 0.000000 | 0.000000 | 0 | 0 |
| arc_circle_sector | difference | 128 | 146–1926 | 86 | 42 | 0 | 0.515509 | 0.515509 | 8 | 1 |
| arc_circle_sector | union | 64 | 146–1926 | 43 | 21 | 0 | 0.515509 | 0.515509 | 4 | 1 |
| arc_sector_sector | difference | 36 | 157–1529 | 23 | 13 | 0 | 0.510491 | 0.510491 | 0 | 1 |
| arc_sector_sector | union | 36 | 157–1529 | 23 | 13 | 0 | 0.510491 | 0.510491 | 0 | 1 |
| arc_shared_radius | difference | 16 | 236–1354 | 16 | 0 | 0 | 0.000000 | 0.000000 | 0 | 0 |
| arc_shared_radius | union | 16 | 236–1354 | 16 | 0 | 0 | 0.000000 | 0.000000 | 0 | 0 |
| oblique | difference | 1000 | 47–95 | 0 | 1000 | 0 | 1.000000 | 1.000000 | 30 | 2 |
| oblique | union | 1000 | 47–95 | 0 | 1000 | 0 | 1.000000 | 1.000000 | 30 | 2 |

### ΔA 与 bound = Σ⌈L_e⌉·D_e

|ΔA| / bound 是精确有理数比值，表中为 ×1e6 向下取整后的小数；p50 / p99 为 nearest-rank，只统计 bound > 0 的例。“超出参照余量”指 |ΔA| > bound + 参照自身的 Σ⌈L_ref⌉·D_ref。

| kind | rule | 例数 | ΔA=0 | bound=0 | p50 | p99 | max | 自然反例 | 超出参照余量 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| arc_circle_circle | difference | 6 | 6 | 6 | 0.000000 | 0.000000 | 0.000000 | 0 | 0 |
| arc_circle_circle | union | 6 | 6 | 6 | 0.000000 | 0.000000 | 0.000000 | 0 | 0 |
| arc_circle_sector | difference | 128 | 86 | 86 | 0.020829 | 0.122548 | 0.122548 | 0 | 0 |
| arc_circle_sector | union | 64 | 43 | 43 | 0.013407 | 0.099837 | 0.099837 | 0 | 0 |
| arc_sector_sector | difference | 36 | 23 | 23 | 0.000161 | 0.062461 | 0.062461 | 0 | 0 |
| arc_sector_sector | union | 36 | 23 | 23 | 0.000058 | 0.000986 | 0.000986 | 0 | 0 |
| arc_shared_radius | difference | 16 | 16 | 16 | 0.000000 | 0.000000 | 0.000000 | 0 | 0 |
| arc_shared_radius | union | 16 | 16 | 16 | 0.000000 | 0.000000 | 0.000000 | 0 | 0 |
| oblique | difference | 1000 | 0 | 0 | 0.020670 | 0.090625 | 0.120902 | 0 | 0 |
| oblique | union | 1000 | 0 | 0 | 0.013787 | 0.058549 | 0.082696 | 0 | 0 |

### 被测输出与参照的距离

“与参照距离”是被测输出与 2^20 参照之间的采样双向距离（两边的顶点与边中点到对方线段的最大距离，单位 = 被测网格单位，按参照网格向上取整）；oracle 通过即该距离 ≤ D_e + D_ref·S/2^20。

| kind | rule | 例数 | max 与参照距离 | 距离 > D_e 的例 | 其中有吸附 | 其中拓扑变化 |
|---|---|---:|---:|---:|---:|---:|
| arc_circle_circle | difference | 6 | 0.000000 | 0 | 0 | 0 |
| arc_circle_circle | union | 6 | 0.000000 | 0 | 0 | 0 |
| arc_circle_sector | difference | 128 | 0.557489 | 0 | 0 | 0 |
| arc_circle_sector | union | 64 | 0.655982 | 0 | 0 | 0 |
| arc_sector_sector | difference | 36 | 0.553355 | 0 | 0 | 0 |
| arc_sector_sector | union | 36 | 0.510491 | 0 | 0 | 0 |
| arc_shared_radius | difference | 16 | 0.000000 | 0 | 0 | 0 |
| arc_shared_radius | union | 16 | 0.000000 | 0 | 0 | 0 |
| oblique | difference | 1000 | 519.000000 | 7 | 7 | 1 |
| oblique | union | 1000 | 200.033334 | 4 | 4 | 1 |

### 拓扑变化（shapes / holes 与参照不同）

2308 例中 46 例拓扑变化。w = min(设计宽度, 实测近距)：设计宽度为该组细条宽 t 与近重合间距 g（g > 0 时）的较小者，实测近距为输入中“顶点到非邻接线段”的最小正距离（只搜 64 单位以内）；单位均为被测网格单位。

| case_id | 几何 | shapes/holes 被测 | shapes/holes 参照 | D_e | 设计宽度 | 实测近距 | w | ⌈w/D_e⌉ | 与参照距离 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| obl-0014-union | group 14 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.615926 |
| obl-0053-difference | group 53 gap=1 strip=2 | 2/3 | 3/3 | 1 | 1 | 1.000000 | 1.000000 | 1 | 519.000000 |
| obl-0063-union | group 63 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.600001 |
| obl-0086-union | group 86 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.590331 |
| obl-0135-union | group 135 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.600011 |
| obl-0228-union | group 228 gap=0 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.600253 |
| obl-0230-union | group 230 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.547866 |
| obl-0241-union | group 241 gap=1 strip=1 | 3/1 | 2/2 | 1 | 1 | 0.320495 | 0.320495 | 1 | 0.588227 |
| obl-0277-union | group 277 gap=1 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.651042 |
| obl-0279-union | group 279 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.624733 |
| obl-0302-union | group 302 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.538539 |
| obl-0306-union | group 306 gap=2 strip=2 | 3/1 | 2/1 | 1 | 2 | 0.041438 | 0.041438 | 1 | 0.620691 |
| obl-0360-union | group 360 gap=0 strip=1 | 3/0 | 2/0 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.414017 |
| obl-0363-union | group 363 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.502436 |
| obl-0372-union | group 372 gap=0 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.658011 |
| obl-0373-union | group 373 gap=1 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.684297 |
| obl-0408-union | group 408 gap=0 strip=1 | 3/0 | 2/0 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.461669 |
| obl-0446-union | group 446 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.590158 |
| obl-0447-union | group 447 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.625000 |
| obl-0458-union | group 458 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.461535 |
| obl-0470-union | group 470 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.462401 |
| obl-0481-union | group 481 gap=1 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.529413 |
| obl-0494-union | group 494 gap=2 strip=1 | 3/3 | 2/3 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.585022 |
| obl-0503-union | group 503 gap=3 strip=3 | 3/1 | 2/1 | 1 | 3 | 0.110403 | 0.110403 | 1 | 0.490558 |
| obl-0529-union | group 529 gap=1 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.525681 |
| obl-0543-union | group 543 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.542942 |
| obl-0554-union | group 554 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.585074 |
| obl-0565-union | group 565 gap=1 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.627303 |
| obl-0590-union | group 590 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.513950 |
| obl-0663-union | group 663 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.518318 |
| obl-0675-union | group 675 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.614855 |
| obl-0687-union | group 687 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.627118 |
| obl-0698-union | group 698 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.600002 |
| obl-0699-union | group 699 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.663344 |
| obl-0710-union | group 710 gap=2 strip=1 | 4/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.595221 |
| obl-0711-union | group 711 gap=3 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.549237 |
| obl-0732-union | group 732 gap=0 strip=1 | 3/0 | 2/0 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.614345 |
| obl-0806-union | group 806 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.586208 |
| obl-0818-union | group 818 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.600926 |
| obl-0829-union | group 829 gap=1 strip=1 | 2/0 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 200.033334 |
| obl-0830-union | group 830 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.590298 |
| obl-0852-union | group 852 gap=0 strip=1 | 3/0 | 2/0 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.615561 |
| obl-0853-union | group 853 gap=1 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.999913 |
| obl-0882-union | group 882 gap=2 strip=2 | 3/1 | 2/1 | 1 | 2 | 0.127089 | 0.127089 | 1 | 0.588283 |
| obl-0900-union | group 900 gap=0 strip=1 | 3/0 | 2/0 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.490079 |
| obl-0902-union | group 902 gap=2 strip=1 | 3/1 | 2/1 | 1 | 1 | 1.000000 | 1.000000 | 1 | 0.569197 |

T_max = 1.000000 单位；max ⌈w/D_e⌉ = 1；UNCERTAIN_D_FACTOR = max(2, …) = 2。

按 w 分档（全部用例；“无”= 没有设计细条且 64 单位内没有近距）：

| w | 例数 | 拓扑变化 |
|---|---:|---:|
| w < 1 | 76 | 4 |
| w = 1 | 974 | 42 |
| 1 < w < 2 | 10 | 0 |
| 2 ≤ w < 3 | 642 | 0 |
| w ≥ 3 | 391 | 0 |
| 无 | 215 | 0 |

按设计宽度（有设计细条的用例；“是”= 输入中另有比设计宽度更窄的实测近距）：

| 设计宽度 | 实测近距 < 设计宽度 | 例数 | 拓扑变化 |
|---:|---|---:|---:|
| 1 | 否 | 974 | 42 |
| 1 | 是 | 30 | 1 |
| 2 | 否 | 638 | 0 |
| 2 | 是 | 26 | 2 |
| 3 | 否 | 310 | 0 |
| 3 | 是 | 22 | 1 |

### 事后证书（反例集 = 自然 ∪ 注入）

“捕获”= 证书在反例上返回 false；“误报”= 证书在干净例（非自然反例）上返回 false；核验干净集 = 干净且通过参照 oracle 的例。

| 候选 | 捕获 / 反例 | 捕获率 | natural | shift_vertex | drop_thin_strip | merge_holes | 干净集误报 | 误报率 | 核验干净集误报 | 误报率 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| C1 | 1521/5173 | 29.40% | 0/0 | 1521/2235 | 0/1945 | 0/993 | 0/2308 | 0.00% | 0/2297 | 0.00% |
| C2 | 5173/5173 | 100.00% | 0/0 | 2235/2235 | 1945/1945 | 993/993 | 2287/2308 | 99.09% | 2276/2297 | 99.09% |
| C3 | 5168/5173 | 99.90% | 0/0 | 2230/2235 | 1945/1945 | 993/993 | 2/2308 | 0.09% | 0/2297 | 0.00% |
| C4 | 5173/5173 | 100.00% | 0/0 | 2235/2235 | 1945/1945 | 993/993 | 2/2308 | 0.09% | 0/2297 | 0.00% |

捕获率 = 100% 的候选：C2、C4；所选证书（其中干净集误报最少者）：C4。

所选证书在干净集上的误报例：obl-0053-difference（拓扑变化，oracle 未通过）、obl-0829-union（拓扑变化，oracle 未通过）。

### 注入反例

从 2253 个“非自然反例、拓扑与参照相同、通过 oracle”的干净例中注入；每类每例最多试 8 个 seed，只保留注入后不再通过 oracle 的变异（真缺陷）。

| 类别 | 行数 | oblique | arc | 违反面积界 | 拓扑与参照不同 | 平均尝试次数 |
|---|---:|---:|---:|---:|---:|---:|
| shift_vertex | 2235 | 1945 | 290 | 201 | 0 | 1.01 |
| drop_thin_strip | 1945 | 1945 | 0 | 0 | 1945 | 1.00 |
| merge_holes | 993 | 993 | 0 | 0 | 993 | 1.00 |

### S=1024 交叉核对（同一 2^20 参照）

2308 例：自然反例 0 个，拓扑变化 0 个，max |ΔA|/bound = 0.123549，max D_obs = 0.689656 单位（S=1024 网格单位，折合 S=1 网格 0.000673 单位），有吸附的例 0 个，D_e 分布 D_e=0: 219，D_e=1: 2089。

以下补充数据直接从 `cases.jsonl` 查得：

- 11 例与参照的距离 > D_e（`oracle_ok=false`），可用 `jq -c 'select(.oracle_ok==false) | [.case_id, .ref_distance_micro, .snapped_events, .topology_equal]' spikes/results/S-D/cases.jsonl` 复查。这 11 例都有端点吸附（`snapped_events` 为 1–2），参照都没有吸附。
  - 9 例拓扑不变，距离为 1.000145–1.000556 单位：obl-0005-union、obl-0037-difference、obl-0053-union、obl-0281-difference、obl-0541-difference、obl-0829-difference、obl-0853-difference、obl-0917-union、obl-0917-difference。
  - 2 例拓扑变化：obl-0053-difference（519 单位，g=1 的细岛消失）、obl-0829-union（200.033334 单位，g=1 的细洞消失）。
- 修复轮数 K：219 例为 0（没有取整或吸附事件），2087 例为 1，2 例为 2（obl-0312-union、obl-0312-difference）。
- 同心圆弧：
  - 同心圆（12 例）和共用半径的扇区（32 例）都没有取整或吸附事件，ΔA = 0。角度范围 (0, 256) 的 48 例圆 × 扇区同样没有。
  - 扇区的径向边与另一半径的折线弦交于非顶点处时，交点需要取整或吸附：89 例 D_e = 1，max D_obs = 0.515509。
  - 结论：全局 1/1024 圈网格只有在交点落在双方的共同顶点上时，才能避开不精确交点。
- 拓扑变化形态：
  - 42 例多出 1 个形状；obl-0710-union 多出 2 个形状；obl-0241-union 多 1 个形状、少 1 个洞；obl-0053-difference 少 1 个形状；obl-0829-union 少 1 个洞。
  - 开发期间抽查过多出形状的例子：1 单位细条的颈部被吸附成一点，分出一个三角形。obl-0241、obl-0306、obl-0503、obl-0882 的变化则发生在屋顶顶点与 Q 边之间的近距处。

## 判定

规则原文逐字照抄 findings.json#spike_scope.S-D.decision_rules。下面代入 `spikes/results/S-D` 的数据（S=1，ε=100 nm，共 2308 例）。落实方式依任务定义：只要有一个证书候选在反例集（自然 ∪ 注入）上的捕获率为 100%，就取 certified；UNCERTAIN_D_FACTOR = max(2, ⌈T_max / D_obs⌉)。

① 「出现 |ΔA| > ΣL·D 的反例 → 面积保持 empirical」

- 代入：2308 例中 |ΔA| > Σ⌈L_e⌉·D_e 的自然反例为 0 例。max |ΔA| / bound = 0.122548，出现在 arc_circle_sector difference；oblique 的最大值为 0.120902。D_e = 0 的 219 例，ΔA 全部恰好为 0。S=1024 交叉核对同样没有反例（max 0.123549）。
- 结论：没有出现反例，本规则不要求保持 empirical。是否升级到 certified 由规则 ③ 决定。

② 「实测拓扑阈值 > 2·D → 放宽 uncertain 规则」

- 代入：
  - 46 例发生拓扑变化（45 例 Union、1 例 Difference），全部是 oblique，D_e 都是 1。
  - w 最大为 1.000000 单位，所以 T_max = 1 ≤ 2·D_e = 2，max ⌈w / D_e⌉ = 1。
  - 按 w 分档：w > 1 的 1043 例、没有窄特征的 215 例，拓扑变化都是 0。
  - 设计宽度为 2 或 3、且没有更窄实测近距的 948 例，拓扑变化也是 0。设计宽度 ≥ 2 的组里只有 3 例变化，这 3 例都另有 < 1 单位的实测近距。
  - S=1024 下拓扑变化为 0 例。
- 结论：实测阈值没有超过 2·D，不放宽规则。UNCERTAIN_D_FACTOR = max(2, 1) = 2。

③ 「证书在反例集上全部捕获 → 允许标 certified」

- 反例集：自然反例 0 例 + 注入反例 5173 例（shift_vertex 2235、drop_thin_strip 1945、merge_holes 993，每类都 ≥ 100）。
- C1（单向）：
  - 捕获 1521 / 5173 = 29.40%，drop_thin_strip 与 merge_holes 一例都没有捕获，G13 指出的反例在这里复现。
  - 干净集误报 0 / 2308。
- C2（双向）：
  - 捕获 5173 / 5173 = 100%。
  - 干净集误报 2287 / 2308 = 99.09%：在 Union / Difference 中被吞掉的内部输入顶点本来就不在输出上，所以它几乎总是报错，不可用。
- C3：捕获 5168 / 5173 = 99.90%（漏掉 5 例 shift_vertex），干净集误报 2 / 2308。
- C4：
  - 捕获 5173 / 5173 = 100%。
  - 干净集误报 2 / 2308 = 0.09%，分别是 obl-0053-difference 和 obl-0829-union。两例都发生了拓扑变化，与参照相距 519 / 200 单位，oracle 也判为不合格。
  - 核验干净集误报 0 / 2297。
- 结论：C2 与 C4 的捕获率都是 100%。所选证书为干净集误报最少的 C4，干净集误报率 0.09%。因此 `AREA_BOUND_KIND=certified`。限制见 Concerns 2–5。

## Concerns

1. **参照不独立于算法。**
   - 参照仍是 i_overlay 9.3.0 的结果，只是网格细 2^20 倍，因此只能发现与网格分辨率有关的误差。与网格无关的算法级错误会同时出现在被测和参照中，ΔA 比较发现不了。
   - 证书 C3 / C4 用精确整数谓词直接对照输入几何，不依赖 i_overlay。但注入反例的筛选（oracle）和“核验干净集”仍依赖参照。
2. **C4 是看过开发子集之后才补充的候选。**
   - 起因：开发阶段在 20 组语料上，C3 漏掉了 1 例 shift_vertex。那是一个高 1 = D 的细岛沿轴向被拉长 2 单位，新顶点仍在输入直线的 D 以内，精确边界的采样点也都靠近输出。
   - 补救：C4 的角点检查专门针对这类缺陷，依据是精确布尔结果的每个顶点都是边界上的输入顶点或两条输入线段的真交点。在全量 2308 例上，C3 漏 5 例，C4 全部捕获。
   - 适用范围：100% 的捕获率只对这三类注入缺陷和自然反例（0 例）成立，不是一般性证明。其他类型的缺陷（例如顶点沿输入线段滑到另一个角点候选附近）不在本次评估范围内。
3. **没有自然反例。** 证书的捕获率完全来自注入反例。
4. **C4 的运行期成本没有在产品规模上测量。**
   - 本 spike 的用例最多只有 1926 个输入顶点。全部 2308 例，连同参照、证书、注入和交叉核对，共耗时约 0.5 s（22 线程）。
   - C4 使用分桶索引和 256 位精确比较。它在 1e6 边规模上的耗时，需要 TASK-016 在接入前实测。
5. **C4 通过并不代表拓扑与精确结果相同。**
   - 46 例拓扑变化中，有 44 例的输出仍在精确边界的 D 以内，C4 判为通过；只有与参照相距很远的 2 例被拒绝。这 44 例的 |ΔA| 也都在 bound 以内。
   - 拓扑歧义由 D5-4 的 uncertain 规则处理，不由面积证书处理。
6. **吸附会使输出与精确结果的距离略超 D_e。**
   - 11 例 oracle 不通过（见 Measurements 补充），全部有端点吸附。其中 9 例拓扑不变，距离为 1.000145–1.000556 单位（D_e = 1）。原因是 D_obs 量的是分裂点到被分裂线段所在直线的距离，而不是输出到精确结果的距离。
   - 面积界没有因此被违反（max |ΔA| / bound = 0.122548）。但如果长度规则把 D 当作点位移上界（D5-4 的「测得值 ≤ 2·D」），吸附时可能超出约 0.06%。
7. **与 S-A 中 1.44 nm 端点吸附的关系。**
   - 背景：S-A Concerns 3 记录，在 S=1、E6 stroke 语料（1e5 条）上，单次吸附位移达到 1.441345 nm。它超过 S-A 主矩阵的 max D_obs（0.708553 nm），也超过本语料的 max D_obs（1.000000）。
   - 对面积界和证书的影响：bound 用的是每次运算实测的 D_obs，这类输入的 D_e 会是 2，面积界与证书会随之放宽，不受影响。
   - 对 uncertain 规则的影响：如果 TASK-016 用固定的 D_EMP_NM = 1 nm 套用 uncertain 规则，2·D = 2 nm 仍能覆盖 1.44 nm 的位移；而且本语料的拓扑变化全部出现在 w ≤ 1 的特征上。
   - 上游实现（`split/cross_solver.rs:165-219`、`split/snap_radius.rs`、`core/solver.rs`）：Precision::HIGH 第 1 轮的吸附半径是 1 单位，每经过一个修复轮半径² 翻倍，K=1 时为 √2，K=2 时为 2。吸附只会把分裂点移到半径以内的端点，这个位移也计入 D_obs。本语料 K ≤ 2，拓扑变化全部出现在 w ≤ 1 的特征上。
   - 建议：如果产品数据出现 K ≥ 3（此时吸附半径 > 2 单位），应重新评估 2·D。
8. **出现了 K=2。** obl-0312 的 Union 与 Difference 都需要 2 个修复轮，而 S-A 的 `REPAIR_ROUNDS_K_MAX=1` 来自 S-A 的语料。依赖 K ≤ 1 的下游设计需要知道这一点。
9. **w 的归因方式。**
   - w 按任务定义取该例最窄的特征（设计宽度与实测近距中较小者），没有逐一定位到实际发生变化的特征。
   - 如果改按设计宽度归因，obl-0503-union（设计宽度 3，实测近距 0.110403）会得到 T_max = 3，系数变为 3。
   - 但设计宽度为 3 且没有更窄近距的 310 例，拓扑变化为 0；设计宽度为 2 的 638 例也是 0。这说明在本语料中，2–3 单位宽的特征不会发生拓扑变化。
   - 开发期间的临时调试输出（未提交）显示，obl-0241、obl-0306、obl-0503、obl-0882 的变化位置都在其屋顶顶点与 Q 边之间的近距处。
10. **D5-4 的适用范围。** 按执行上下文 §7，铜面积的 uncertain 判定只用「区间跨 0」；「lower < 1 µm」和「测得值 ≤ 2·D」是长度规则。UNCERTAIN_D_FACTOR 只作用于后者。
11. **语料范围有限。**
    - 语料是程序生成的合成几何，只覆盖 S=1（S-A 的选择），另有 S=1024 交叉核对；没有真实 Gerber 数据。
    - 同心圆弧中，25 mm 的圆受 MIN_STEP 封顶。
    - 全局角度网格只在同心圆和共用半径的扇区上避开了不精确交点；扇区径向边与其他半径的折线弦相交时仍要取整（89 例）。
12. **oracle 用的是采样距离。** 它只比较两边的顶点与边中点，不是完整的 Hausdorff 距离。这只影响哪些变异被保留为注入反例（保留下来的都是真缺陷），不影响自然反例和 Decision 的计算。
13. **与任务定义的偏差。**
    - a_den 取 2^41·S²，而不是任务写的 2^40·S²，因为 shoelace 和是 2A。
    - `concentric_arcs` 多了一个 `grid: &dyn ArcGrid` 参数，因为 corpus crate 不能依赖 harness 的 trig / e6。
    - oblique 的 P 有 4–40 个顶点，3 顶点的多边形来自 Q（3–12 顶点）。
    - 增补了 C3、C4 两个证书候选（任务允许）。
    - cases.jsonl 多出若干字段，另外写了 `crosscheck-s1024.jsonl`。
    - 门禁额外要求 TRIG_RECOMMENDATION，供同心圆弧使用。
    - 注入只保留被 oracle 判为真缺陷的变异，每类每例最多尝试 8 次。
    - shift_vertex 沿入边的法向移动，因为整数几何中顶点法向没有定义。
    - certificates.json 中的比率截断到 6 位小数，同时给出整数计数。
    - 用例之间并行执行。
    - 同心圆弧只取有相互作用的组合，共 308 例。

## 证书阈值与解析坐标范围（plan 登记）

1. **来源。** 本节两个值由 S1 gap-fix 计划（run-plan-gaps-2，用户决策 4）登记，不是 sd-decide 的输出；sd-decide 只输出 AREA_BOUND_KIND 与 UNCERTAIN_D_FACTOR 两行。登记到 ## Decision 段，是为了让影响 bound_kind 与线距路径选择的阈值都能按 spike 消费规则追溯（代码中的 `// spike:` 记录行在 `crates/copperlens-engine/src/measure/config.rs`，由 `tests/measure_spike_constants.rs` 校验）。数值沿用 TASK-016 的实现取值，没有改动。
2. **CERT_D_MAX_NM=4 的依据。**
   - 证书（C4）逐层求出满足条件的最小取整位移 d_cert（nm）；d_cert ≤ CERT_D_MAX_NM 时该层 bound_kind = certified，B2 用 d_cert；超过时该层降级为 empirical，B2 用 D_EMP_NM，并输出 measure_area_certificate_failed。
   - 上界取 4 nm 的理由见本文 Concerns 6–8 与 S-A Concerns 3：Precision::HIGH 修复轮的吸附半径在 K ≤ 2 时不超过 2 单位，S = 1 时为 2 nm；S-A 在 S = 1 的 E6 stroke 语料上观测到 1.441345 nm 的单次端点吸附。4 nm 在 2 nm 之上留出 2 倍余量，覆盖已观测到的吸附与修复轮；位移更大的层（例如 K ≥ 3 或未知的引擎行为）证书不成立，降级为 empirical，不会给出 certified。
3. **certified 与 empirical 的区间宽度。**
   - 面积区间的取整项 B2 = 2·P·d·S（P 为结果周长上界）。certified 用 d = d_cert，empirical 用 d = D_EMP_NM = 1 nm。
   - 因此 d_cert ∈ (1, 4] nm 的层被标为 certified 时，区间比同一层降级为 empirical 时更宽；d_cert ≤ 1 nm 时不比 empirical 宽。
   - bound_kind 表示证据强度，不表示区间宽度：certified = 逐层证书确认了该层的取整位移 ≤ d_cert；empirical = 只依据语料统计的 D（S-A 的 D_OBS_PER_S_NM_CEIL）。判断紧度应看区间本身（lower / upper），不看 bound_kind。
4. **ANALYTIC_COORD_BOUND_NM=536870912 的推导。** 该值 = 2^29 nm ≈ 536.9 mm，与 config.rs 的 `1 << 29` 等值。线距的“图元对”路径只在层外包框较长边 ≤ 该值时使用，否则改走布尔路径并输出 measure_analytic_range_fallback（info）。逐一核对该路径依赖坐标范围的整数运算（S = 1，缩放单位即 nm；设层内坐标差上界为 L）：
   - `measure/spacing.rs` 的搜索半径：从 START_RADIUS = 2^16 起 `checked_mul(2)` 加倍，直到半径 ≥ 外包框边长，所以半径 < 2L（另加图元半径与偏差，量级为毫米），i64 要求 L < 2^62；`reach + radius` 为 i64 checked，`2·radius` 在 i128 中计算。包围盒外扩用 `inflate`，饱和到 i64，不溢出。
   - `copperlens-geom/src/distance.rs`：坐标差在 i128 中计算（两个 i64 之差不溢出）；`point_seg_dist2` 的叉积与 `norm2` 为 i128 / u128 checked，坐标差 ≤ 2^62 时 |叉积| ≤ 2^125；`Dist2::bound(2)` 先算 2·叉积（checked），`floor_div_sqrt` 要求 2 倍距离 < 2^64，即距离 < 2^63；比较用 `mul_wide` 的 256 位乘积，不溢出。
   - 与外包框边长无关、只看坐标绝对值的运算：region 的 `area2` 是绝对坐标的 i128 checked 叉积和；判断 region 填充规则的 `fill_area2` 经 `CheckedEngineInput`，坐标绝对值受 S-C 的 PRECHECK_BOUND = 2^62 − 1 约束。这两条布尔路径同样适用，不由本值限制。
   - 结论：实际最紧的约束是坐标差（与搜索半径）< 2^62 量级，2^29 距它还有 2^33 倍余量。所有运算都是 checked，即使超出也只会得到阻断的 arithmetic_overflow 诊断，不会静默给出错误结果。所以 2^29 是保守的产品范围取值，不是溢出界。它的实际作用是把半径加倍限制在约 13–14 轮（2^16 → 2^29）以内，并让解析路径只处理单板尺度的层。
   - 覆盖范围：536.9 mm 覆盖常见单板外形；但长边 609.6 mm 的 18 × 24 英寸生产拼板超过它，这类层的线距改走布尔路径（bound_kind = empirical），属于设计内的降级，不是错误。

## Decision

AREA_BOUND_KIND=certified
UNCERTAIN_D_FACTOR=2
CERT_D_MAX_NM=4
ANALYTIC_COORD_BOUND_NM=536870912
MEASURE_TICKS_PER_CERT_EDGE=800
MEASURE_TICKS_PER_WINDING_VISIT=26
CERT_WORK_MAX=1200000000
