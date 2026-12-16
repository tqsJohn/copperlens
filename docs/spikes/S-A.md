# S-A spike：i64 绝对延迟预算、缩放 S、E6 vs stroke、ε 50/100 nm、修复轮数 K

TASK-001。判定规则原文取自 findings.json#spike_scope.S-A.decision_rules（逐字见“判定”段）。`## Decision` 段只用 CI 参考机的原始数据（`spikes/results/S-A/ci`），可由下面的命令复算（除 TRIG_RECOMMENDATION 外 7 行逐字相同）：

```
cargo run --release --manifest-path spikes/Cargo.toml -p spike-harness -- sa-decide --results spikes/results/S-A/ci --e6-opt-days 1.5
```

本机数据（`spikes/results/S-A/local`）只作预估对照，不进入 Decision。

## 环境

| 项 | CI 参考机（Decision 数据来源） | 本机（只作对照） |
|---|---|---|
| 记录中的 runner 字段 | `github-ubuntu-latest`（workflow env `SPIKE_RUNNER`） | `local` |
| 平台 | GitHub Actions `ubuntu-latest` 标准 runner；workflow `.github/workflows/spike-sa.yml`，由 push 分支 `spike/s-a` 触发，run id 49921918694（`gh run view 49921918694`） | Windows 上的 WSL2 |
| CPU | INTEL(R) XEON(R) PLATINUM 8573C | Intel(R) Core(TM) Ultra 9 185H |
| 逻辑核数 | 4 | 22 |
| 内存 MemTotal | 16365620 kB | 32663704 kB |
| 内核 | Linux 7.0.0-1020-azure | Linux 6.18.33.2-microsoft-standard-WSL2 |
| rustc | rustc 1.98.0 (88d9e12ae 2026-08-18) | rustc 1.98.0 (88d9e12ae 2026-08-18) |
| commit | `79609a55b3f075b6a2d6a7a8e0580f9f8e426f5b` | 提交前生成，源码与 `0b3d8bb` 只差 rustfmt 排版 |

CI 环境信息见 `spikes/results/S-A/ci/env.txt`。构建：spikes 独立 workspace 的 `[profile.release]` 与产品一致（opt-level "z"、lto "fat"、codegen-units 1、panic "unwind"），工具链 1.98.0（`dtolnay/rust-toolchain@1.98.0`）。timing 用不带 feature 的构建，count 用 `--features instrument` 的构建（PC-009），两者分两个 workflow 步骤运行。i_overlay 经 `[patch.crates-io]` 指向插桩副本 `spikes/vendor/i_overlay-9.3.0-instrumented`；不开 `spike-instrument` 时与上游 9.3.0 的差别只有 cfg 块。每次测量都在独立的 `run-once` 子进程中单线程执行。

## 语料

全部语料由 `spikes/corpus` 程序生成（D8：不读取任何外部文件）。族序号 i 的 seed 为 `0x5A00_0000 + i`（SplitMix64，自实现，不依赖 rand crate）。板级坐标统一原点，整体偏移 x + 300_000_000 nm、y − 300_000_000 nm（±0.3 m，正负号都出现）。规模指 **E6 多边形化后实际送入布尔的输入边数**（含清除图元，PC-008），生成器按 ε 对应的 E6 边数模型累加到目标的 ±5% 以内；因此 ε=50 与 ε=100 的同名用例几何不同（ε=50 的图元更少），规则 ④ 另用“同一几何”记录（见方法）。

| 族 | 内容 |
|---|---|
| CapsuleGridT | 走线网格：每行连续胶囊（行半径取 50/75/100 µm），竖向短桩止于下一行中线（T 形交汇），40% 的格子带 45° 折线与过孔焊盘 |
| PourMinusClearance | 一块带倒角的大铺铜区域减去过孔、成对过孔、长圆焊盘与走线的 clearance（部分互相重叠） |
| PadFlashUnion | 大量重叠焊盘 flash：BGA 2×2 组、3 连缝合孔、长圆 SMD 焊盘对加盘中孔、环形过孔焊盘 |
| PlaneAntipads | 内层平面：一个带缺口的大区域减去 LPC 反焊盘（2×2 BGA 簇、单孔、槽）；反焊盘数随规模为 38 / 394 / 3904（1e4 / 1e5 / 1e6，ε=100），任务给出的 2000–5000 个在 1e6 档满足，小规模按输入边口径（PC-008）等比缩小 |
| PanelSr4x6 | 70×62 mm 单板 4×6 拼板（约 305×402 mm），外加不重复的工艺边定位孔（环形）与 fiducial；单板内容按 1/24 的边预算生成，1e4 档每板只容得下 1 组图元（ε=50 时为 0 组，只剩工艺边孔与 fiducial） |
| PaintedPour | 画线铺铜：行距 150 µm、线宽 200 µm 的重叠扫描线，每个 run 为 10–60 段连续 D01 短线（每段 200–300 µm），run 之间留 0.6–1.5 mm 间隙 |
| FlexStrip1200mm | 1.2 m 柔性条：沿长度方向的平行走线（浅锯齿连续 D01），两端金手指矩形与焊盘；坐标超出 i32 引擎范围 |

另有两组对照：

- **PaintedPourStrokes**（规则 ③ 专用，seed `0x5A00_0007`）：与 PaintedPour 同样的 run 结构，按 stroke 条数生成（每条 stroke 一个 D01 段），不参与 I64_1E6_P50_MS。
- **0.1 nm i64 对照组**（op `e6_union_difference_res0p1`）：同一族、同一 seed，坐标 ×10（`Resolution::Nm0_1`），S=1，ε=100 nm（即 1000 个 0.1 nm 单位）。

语料指纹（`spike-harness corpus-hash --scale <n> --eps 100`；SHA-256 覆盖全部图元，edges 为 ε=100 nm 时的 E6 输入边数；TASK-002/003 复用语料时可用它确认生成器未变）：

```
CapsuleGridT 10000 c013ced4a6ad8a46a858233e3d620207aa3f53d05dd2c3ea5bc4157752e949db edges=10088 positive=154 clear=0
PourMinusClearance 10000 cc8f869a7f976264ec69f0bcb3a7b3d0e29a66659baa71948ccba10fc9f66c7f edges=10047 positive=1 clear=70
PadFlashUnion 10000 bedd2c1306ce4acabeae83535e1374d7d944b13fe1f68eae9aacc3bb16cc8f83 edges=10128 positive=78 clear=0
PlaneAntipads 10000 e6e3225a3781d6422419a10f918dab75c9ecad4b8adc33deff6028ac136531eb edges=9748 positive=1 clear=38
PanelSr4x6 10000 5e37b11280f367f988c7383195b046d81149d772b1b670cb658d94295994a3c6 edges=10087 positive=89 clear=0
PaintedPour 10000 f9a02dc6632d033a68f159b97e3f6c3ca8e218b8b13bc856379fdb70121a62fc edges=10032 positive=132 clear=0
FlexStrip1200mm 10000 202b9f0cca92bd4a89d98636ba50d188d54a2f36bdba11d40f0c74713df6c1d0 edges=10028 positive=187 clear=0
PaintedPourStrokes 10000 44fcbee061f3cecac8f5d87039930269195b950fa76ba915e28fb8cec7826cf2 strokes=10000 runs=356
CapsuleGridT 100000 38eab205f24594a1c496b1e624a7ce2338d899272fc807882ec3f7ed0c45367b edges=100014 positive=1506 clear=0
PourMinusClearance 100000 adac94938eaa699b6bf64e7a054acfcad2b60064eac970cc449a61919f0bca39 edges=100085 positive=1 clear=698
PadFlashUnion 100000 35367f13bebb271213f3168539d0103d0c0f15778f03d7eb980a71838ac02e54 edges=100054 positive=791 clear=0
PlaneAntipads 100000 27b22c504d605dd63ac5b1b55577634c3a1116c96ae6823084b4b05cf509edaa edges=100950 positive=1 clear=394
PanelSr4x6 100000 9524a85e8959d0d5efeca792d389b0898f38234cfdf28d1735fb55409c39c69d edges=100009 positive=1199 clear=0
PaintedPour 100000 0fc81019539d81aeb8d5c4547df2cdff3bf879ac3fa66a546ff669e105843574 edges=100016 positive=1316 clear=0
FlexStrip1200mm 100000 0843ae05c4e58a0cbaad6ce18de1e623e295ba193693ca8a7fbaec0b13ea76c8 edges=100042 positive=1858 clear=0
PaintedPourStrokes 100000 902be843b57e409c3d628c9030f22e106b0f176e207c83f88921b39ea9f92e7a strokes=100000 runs=3074
CapsuleGridT 1000000 5de2974d65a0111672b8227d66fce533bc72a44135d05e6c6fafc138f2cd7596 edges=1000205 positive=15006 clear=0
PourMinusClearance 1000000 456409827a8193ef627a2e43f85a7d30a98da324163ead5f575a1a46522f75d8 edges=1000046 positive=1 clear=6973
PadFlashUnion 1000000 0064d382d4aaf3de0e4df26194221d85ba202b13f79417f7a0442262363d4cad edges=1000128 positive=8056 clear=0
PlaneAntipads 1000000 bb7bc60c10c3c729c617ca919083cd242f9df5fd81f2341c8d1cca2f48cf144f edges=1000126 positive=1 clear=3904
PanelSr4x6 1000000 b503bcc5f8cb449efbc2eb43309f4ce8db821f0f8b9476dbdcef22ccac86224e edges=1000075 positive=11885 clear=0
PaintedPour 1000000 379fa9e95a161c07d670052a196cc64dc68ffbb94175e7ef44e8bef124770d65 edges=1000008 positive=13158 clear=0
FlexStrip1200mm 1000000 905fcad3f986aa569efe8623756efd6a5bc632c2efe38c249fe77421d79d259b edges=1000048 positive=18537 clear=0
PaintedPourStrokes 1000000 5b4dc474f4108e68846da99e4ffd0d75fab92bf907581d6ca27ecfc3dc8b1858 strokes=1000000 runs=29200
```

## 方法

- **引擎配置**（与 E6E2 一致，i64）：`Overlay::<i64>::new_custom(输入边数, IntOverlayOptions::default(), Solver { strategy: Strategy::Auto, precision: Precision::HIGH, multithreading: None })`，`add_contour(.., ShapeType::Subject | ShapeType::Clip)`，`overlay(OverlayRule::Union | OverlayRule::Difference, FillRule::NonZero)`。不调用 `Overlay::new`、`from_subj_and_clip`、`Simplify`、`SingleIntOverlay`。i_overlay 全部 feature 关闭（`cargo tree -e features -i i_overlay` 不含 `allow_multithreading`），单线程。面积由 harness 逐轮廓 i128 checked shoelace 计算（上游 `area()` 用 wrapping 运算，不采用）。
- **单层合成（op `e6_union_difference`，计时区间）**：E6 多边形化（每次新建半径缓存）→ 坐标 ×S → 正极性图元 Union → 若有清除图元，再以 Union 结果为 Subject、清除图元为 Clip 做 Difference。语料生成、哈希、面积不计时。
- **E6 多边形化**：自建内接多边形，不用 i_overlay mesh。顶点取全局 1/1024 圈角度网格（与 `ArcOptions::MIN_STEP` 相同），步长 k 取满足 r·(1 − cos(πk/1024)) ≤ ε 的最大网格步数（用整数 cos 表做 256 位比较求解，无 f64 三角函数），k 不细于 MIN_STEP；MIN_STEP 仍超过 ε 时记录实际弦高（`ChordReport.capped_by_min_step`）。顶点 = 圆心 + trunc(r·(c, s))（向圆心截断），保证 (x−cx)² + (y−cy)² ≤ r²（i128 判定）。胶囊 = 内接圆多边形与线段的 Minkowski 和（n+2 条边）；环形 flash = 内接外圈 + 外切洞（洞顶点在半径 r_in+ε 处向外取整，步长按 ε−2 求解，保证洞的每条边都在内圆之外）。矩阵统一用 Q62 表（`q62_table`）。
- **缩放 S**：作用于 E6 多边形化之后的坐标；坐标 ×S 须 ≤ 2^62−1，否则跳过并记录（本语料没有被跳过的用例）。
- **计时协议**：每个用例启动 R 个 `run-once` 子进程，每个子进程只测一次（1e6 规模 R=10，其余 R=30；规则 ③ 的 stroke 用例同样按条数套用此规则）。p50 / p95 用 nearest-rank（R=10 取第 5 / 第 10 个，R=30 取第 15 / 第 29 个）。峰值 RSS 为子进程退出前打印的 `/proc/self/status` VmHWM 的最大值。计时构建不带 instrument feature（PC-009）。
- **计数协议**：`--features instrument` 构建（打开插桩副本的 `spike-instrument`），每个用例 R=2（计数是确定的，两次只用于核对跨进程逐字节一致）。插桩副本只加计数器，不改逻辑；打开 feature 后上游 9.3.0 自带的 440 个单元测试与全部集成测试仍全部通过（另有 2 个插桩自身的单元测试）。
  - **修复轮数 K**：一次布尔调用中 split 循环（list / tree / fragment 三种 solver，互相转交时仍算同一次调用）第一轮之后的迭代数。记录字段 `repair_rounds` 取该样本各次布尔调用（Union、Difference）的最大值，`repair_rounds_per_call` 给出每次调用的值，`marks_per_round` 给出每轮找到的 mark 数。
  - **D_obs**：插桩记录每个被取整（`CrossType::Pure`、is_round）或被吸附到端点的分裂点到“被分裂线段所在直线”的距离，以精确有理数 num/den（距离²）保存。一个样本的 D_obs 取**累积界**：对该样本的每次布尔调用、每一轮，取本轮最大位移，再全部相加（微单位向上取整）。这是输出边相对输入直线偏移的上界（Difference 的输入是 Union 的输出，位移会叠加）。单次事件的最大位移另记在 `d_obs_event_max_units_micro`。单位换算：nm = 单位 / S（0.1 nm 对照组再除以 10）。
- **规则 ④ 的同一几何**：op `e6_union_difference_samegeom` 用 ε=100 nm 的边数模型生成语料（与主矩阵 ε=100 记录的语料逐字节相同），再以 ε=50 nm 多边形化；比值 = p50(samegeom, ε=50) / p50(e6_union_difference, ε=100)，同一 S、同一族。
- **规则 ③ 的两条路径**（PaintedPourStrokes）：
  - `stroke_compare_e6`：每条 stroke 一个 E6 胶囊（r = 100 µm，按 ε 离散）→ ×S → Union。
  - `stroke_compare_stroke`：同一 run 内首尾相接的 stroke 连成一条折线（`track_polylines`），坐标 ×S，调用 `IntStrokeOffset::stroke(&style, false)`（不闭合），其中 `style = IntStrokeStyle::new(2r·S).start_cap(IntLineCap::Round(arc)).end_cap(IntLineCap::Round(arc)).line_join(IntLineJoin::Round(arc))`，`arc = ArcOptions { max_step: ArcOptions::MIN_STEP, ..ArcOptions::default() }`；该 API 内部用 `Solver::default()`（即 `Solver::AUTO`：`Strategy::Auto`、`Precision::HIGH`；其中 `multithreading: Some(..)` 只在 `allow_multithreading` feature 下生效，本构建未开，因此实际配置与 E6 路径相同，单线程）。ε 不作用于这条路径（四个 S×ε 组合各自独立测量）。
  - `stroke_compare_e6_merged`（只作“偏移轮廓优化”估算的依据，不进入判定公式）：先把同一 run 内同光圈、方向完全相同（整数叉积为 0、点积为正）的相邻 stroke 合并为一条，再走 E6 胶囊 + Union；合并计入计时。
- **输出等价性**：同一用例的多个子进程 `hash_ordered` 与计数逐字节相同；timing 与 count 两种构建的 `hash_sorted` 相同；S=1 与 S=1024 的形状 / 洞数与 i128 面积（按 S² 还原后以有理数比较）。哈希字节流：点按 x、y 写 i64 小端，每个轮廓后写 8 字节 0xFF，每个形状后写 8 字节 0xFE。
- **三角候选**：`i_float_rotation`（`i_float::int::angle::Rotation<i64>`，CORDIC，Q30 系数提升到 Q62）与 `q62_table`（1024 项 Q62 字面量表，由 i128 定点 Machin π + Taylor 级数生成并由测试钉住，向零截断，c² + s² ≤ 1 精确成立）。两者都测 max|c²+s²−1|（Q62 单位）与 14 个半径 × 1024 个角度的内接违例数。

## Measurements

下面的 ### 小节由 `spike-harness sa-decide --results spikes/results/S-A/ci --measurements --e6-opt-days 1.5 --criterion spikes/target/criterion` 生成：criterion 小节是本机 `cargo bench` 的数据；三角候选表与 E6 光圈弦高表由 sa-decide 当场计算（纯整数运算，与机器无关）；其余全部来自 CI 参考机的记录。表中“单位”指引擎坐标单位（1 nm 分辨率下 1 单位 = 1 nm，S=1024 时 1 单位 = 1/1024 nm）。其后是 D_obs、优化估算与本机对照。

记录：timing 171 个，count 171 个；runner {"github-ubuntu-latest"}；rustc {"rustc 1.98.0 (88d9e12ae 2026-08-18)"}；CPU {"INTEL(R) XEON(R) PLATINUM 8573C"}。
失败或跳过的记录：无。

### 主矩阵 e6_union_difference（timing，p50 / p95 为 nearest-rank）

| 族 | 规模 | S | ε nm | 输入边 | p50 ms | p95 ms | 峰值 RSS MB | 形状 | 洞 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CapsuleGridT | 10000 | 1 | 100 | 10088 | 5.3 | 5.5 | 4 | 1 | 41 |
| CapsuleGridT | 10000 | 1 | 50 | 10056 | 4.9 | 5.1 | 4 | 1 | 28 |
| CapsuleGridT | 10000 | 1024 | 100 | 10088 | 5.4 | 5.5 | 4 | 1 | 41 |
| CapsuleGridT | 10000 | 1024 | 50 | 10056 | 4.9 | 5.1 | 4 | 1 | 28 |
| PourMinusClearance | 10000 | 1 | 100 | 10047 | 5.5 | 5.7 | 5 | 2 | 55 |
| PourMinusClearance | 10000 | 1 | 50 | 10012 | 5.1 | 5.2 | 4 | 1 | 36 |
| PourMinusClearance | 10000 | 1024 | 100 | 10047 | 5.5 | 5.7 | 5 | 2 | 55 |
| PourMinusClearance | 10000 | 1024 | 50 | 10012 | 5.0 | 5.2 | 4 | 1 | 36 |
| PadFlashUnion | 10000 | 1 | 100 | 10128 | 5.8 | 6.0 | 4 | 50 | 14 |
| PadFlashUnion | 10000 | 1 | 50 | 10365 | 5.7 | 5.8 | 4 | 34 | 10 |
| PadFlashUnion | 10000 | 1024 | 100 | 10128 | 5.9 | 6.2 | 4 | 50 | 14 |
| PadFlashUnion | 10000 | 1024 | 50 | 10365 | 5.6 | 5.7 | 4 | 34 | 10 |
| PlaneAntipads | 10000 | 1 | 100 | 9748 | 3.5 | 3.7 | 4 | 1 | 34 |
| PlaneAntipads | 10000 | 1 | 50 | 9936 | 3.7 | 3.8 | 4 | 1 | 25 |
| PlaneAntipads | 10000 | 1024 | 100 | 9748 | 3.5 | 3.7 | 4 | 1 | 34 |
| PlaneAntipads | 10000 | 1024 | 50 | 9936 | 3.6 | 3.8 | 4 | 1 | 25 |
| PanelSr4x6 | 10000 | 1 | 100 | 10087 | 3.2 | 3.3 | 4 | 41 | 4 |
| PanelSr4x6 | 10000 | 1 | 50 | 10122 | 3.1 | 3.2 | 4 | 27 | 3 |
| PanelSr4x6 | 10000 | 1024 | 100 | 10087 | 3.1 | 3.3 | 4 | 41 | 4 |
| PanelSr4x6 | 10000 | 1024 | 50 | 10122 | 3.3 | 5.2 | 4 | 27 | 3 |
| PaintedPour | 10000 | 1 | 100 | 10032 | 5.8 | 8.1 | 4 | 1 | 0 |
| PaintedPour | 10000 | 1 | 50 | 10080 | 5.1 | 5.3 | 4 | 1 | 0 |
| PaintedPour | 10000 | 1024 | 100 | 10032 | 5.6 | 5.8 | 4 | 1 | 0 |
| PaintedPour | 10000 | 1024 | 50 | 10080 | 5.0 | 5.2 | 4 | 1 | 0 |
| FlexStrip1200mm | 10000 | 1 | 100 | 10028 | 3.8 | 3.9 | 4 | 11 | 0 |
| FlexStrip1200mm | 10000 | 1 | 50 | 10044 | 3.8 | 4.0 | 4 | 11 | 0 |
| FlexStrip1200mm | 10000 | 1024 | 100 | 10028 | 3.8 | 4.0 | 4 | 11 | 0 |
| FlexStrip1200mm | 10000 | 1024 | 50 | 10044 | 3.8 | 4.0 | 4 | 11 | 0 |
| CapsuleGridT | 100000 | 1 | 100 | 100014 | 72.7 | 73.3 | 21 | 1 | 497 |
| CapsuleGridT | 100000 | 1 | 50 | 100131 | 68.1 | 69.4 | 21 | 1 | 340 |
| CapsuleGridT | 100000 | 1024 | 100 | 100014 | 72.3 | 73.0 | 21 | 1 | 497 |
| CapsuleGridT | 100000 | 1024 | 50 | 100131 | 67.9 | 69.7 | 21 | 1 | 340 |
| PourMinusClearance | 100000 | 1 | 100 | 100085 | 72.5 | 74.0 | 24 | 1 | 553 |
| PourMinusClearance | 100000 | 1 | 50 | 100117 | 71.7 | 73.4 | 25 | 1 | 400 |
| PourMinusClearance | 100000 | 1024 | 100 | 100085 | 74.4 | 75.3 | 24 | 1 | 553 |
| PourMinusClearance | 100000 | 1024 | 50 | 100117 | 72.7 | 73.6 | 25 | 1 | 400 |
| PadFlashUnion | 100000 | 1 | 100 | 100054 | 80.4 | 81.2 | 23 | 461 | 104 |
| PadFlashUnion | 100000 | 1 | 50 | 100332 | 78.4 | 79.2 | 23 | 303 | 74 |
| PadFlashUnion | 100000 | 1024 | 100 | 100054 | 80.8 | 82.3 | 23 | 461 | 104 |
| PadFlashUnion | 100000 | 1024 | 50 | 100332 | 78.7 | 80.5 | 23 | 303 | 74 |
| PlaneAntipads | 100000 | 1 | 100 | 100950 | 69.8 | 70.4 | 20 | 1 | 330 |
| PlaneAntipads | 100000 | 1 | 50 | 100610 | 70.1 | 71.2 | 19 | 1 | 228 |
| PlaneAntipads | 100000 | 1024 | 100 | 100950 | 70.1 | 71.1 | 20 | 1 | 330 |
| PlaneAntipads | 100000 | 1024 | 50 | 100610 | 70.5 | 71.5 | 19 | 1 | 228 |
| PanelSr4x6 | 100000 | 1 | 100 | 100009 | 60.7 | 61.4 | 20 | 287 | 4 |
| PanelSr4x6 | 100000 | 1 | 50 | 100096 | 60.8 | 61.4 | 20 | 207 | 4 |
| PanelSr4x6 | 100000 | 1024 | 100 | 100009 | 60.6 | 61.4 | 20 | 287 | 4 |
| PanelSr4x6 | 100000 | 1024 | 50 | 100096 | 61.0 | 62.0 | 20 | 207 | 4 |
| PaintedPour | 100000 | 1 | 100 | 100016 | 98.0 | 99.0 | 29 | 1 | 11 |
| PaintedPour | 100000 | 1 | 50 | 100065 | 88.4 | 93.1 | 26 | 1 | 13 |
| PaintedPour | 100000 | 1024 | 100 | 100016 | 98.3 | 99.2 | 29 | 1 | 11 |
| PaintedPour | 100000 | 1024 | 50 | 100065 | 88.4 | 90.3 | 26 | 1 | 13 |
| FlexStrip1200mm | 100000 | 1 | 100 | 100042 | 56.1 | 58.1 | 19 | 44 | 0 |
| FlexStrip1200mm | 100000 | 1 | 50 | 100012 | 55.2 | 56.5 | 19 | 35 | 0 |
| FlexStrip1200mm | 100000 | 1024 | 100 | 100042 | 56.6 | 57.7 | 19 | 44 | 0 |
| FlexStrip1200mm | 100000 | 1024 | 50 | 100012 | 55.6 | 56.2 | 19 | 35 | 0 |
| CapsuleGridT | 1000000 | 1 | 100 | 1000205 | 868.8 | 1185.1 | 182 | 1 | 5167 |
| CapsuleGridT | 1000000 | 1 | 50 | 1000122 | 825.0 | 830.9 | 182 | 1 | 3635 |
| CapsuleGridT | 1000000 | 1024 | 100 | 1000205 | 870.9 | 876.7 | 182 | 1 | 5167 |
| CapsuleGridT | 1000000 | 1024 | 50 | 1000122 | 828.7 | 835.0 | 182 | 1 | 3635 |
| PourMinusClearance | 1000000 | 1 | 100 | 1000046 | 1002.5 | 1010.0 | 199 | 12 | 5459 |
| PourMinusClearance | 1000000 | 1 | 50 | 1000034 | 996.2 | 1005.1 | 213 | 8 | 3897 |
| PourMinusClearance | 1000000 | 1024 | 100 | 1000046 | 1012.3 | 1023.8 | 199 | 12 | 5459 |
| PourMinusClearance | 1000000 | 1024 | 50 | 1000034 | 1003.2 | 1012.9 | 213 | 8 | 3897 |
| PadFlashUnion | 1000000 | 1 | 100 | 1000128 | 1054.3 | 1062.3 | 181 | 4704 | 932 |
| PadFlashUnion | 1000000 | 1 | 50 | 1000041 | 1006.0 | 1042.7 | 179 | 3170 | 618 |
| PadFlashUnion | 1000000 | 1024 | 100 | 1000128 | 1057.8 | 1063.8 | 181 | 4704 | 932 |
| PadFlashUnion | 1000000 | 1024 | 50 | 1000041 | 1004.3 | 1008.9 | 179 | 3170 | 618 |
| PlaneAntipads | 1000000 | 1 | 100 | 1000126 | 874.8 | 878.9 | 168 | 1 | 3183 |
| PlaneAntipads | 1000000 | 1 | 50 | 1000196 | 913.7 | 917.2 | 172 | 1 | 2438 |
| PlaneAntipads | 1000000 | 1024 | 100 | 1000126 | 873.5 | 884.0 | 168 | 1 | 3183 |
| PlaneAntipads | 1000000 | 1024 | 50 | 1000196 | 919.2 | 936.6 | 172 | 1 | 2438 |
| PanelSr4x6 | 1000000 | 1 | 100 | 1000075 | 754.8 | 759.0 | 162 | 2861 | 4 |
| PanelSr4x6 | 1000000 | 1 | 50 | 1000184 | 729.5 | 738.7 | 160 | 1990 | 4 |
| PanelSr4x6 | 1000000 | 1024 | 100 | 1000075 | 753.4 | 759.4 | 162 | 2861 | 4 |
| PanelSr4x6 | 1000000 | 1024 | 50 | 1000184 | 730.8 | 736.4 | 160 | 1990 | 4 |
| PaintedPour | 1000000 | 1 | 100 | 1000008 | 1069.2 | 1074.3 | 229 | 1 | 230 |
| PaintedPour | 1000000 | 1 | 50 | 1000020 | 935.4 | 966.2 | 196 | 1 | 170 |
| PaintedPour | 1000000 | 1024 | 100 | 1000008 | 1008.5 | 1024.4 | 208 | 1 | 230 |
| PaintedPour | 1000000 | 1024 | 50 | 1000020 | 936.7 | 942.3 | 196 | 1 | 170 |
| FlexStrip1200mm | 1000000 | 1 | 100 | 1000048 | 689.2 | 697.2 | 170 | 143 | 0 |
| FlexStrip1200mm | 1000000 | 1 | 50 | 1000024 | 666.3 | 669.3 | 168 | 119 | 0 |
| FlexStrip1200mm | 1000000 | 1024 | 100 | 1000048 | 691.5 | 695.7 | 170 | 143 | 0 |
| FlexStrip1200mm | 1000000 | 1024 | 50 | 1000024 | 669.8 | 676.9 | 168 | 119 | 0 |

### 规则 ② 数据（S）

| S | max D_obs 累积界（单位） | D_obs/S nm | max 单次位移（单位） |
|---:|---:|---:|---:|
| 1 | 0.708553 | 0.708553 | 0.708553 |
| 1024 | 0.700776 | 0.000684 | 0.700776 |

1e6 规模 p50(S=1024)/p50(S=1) 最大值 1.010（PourMinusClearance e100）；规则成立：true；SCALE_S=1。

| 族 | ε nm | p50 S=1 ms | p50 S=1024 ms | 比值 |
|---|---:|---:|---:|---:|
| CapsuleGridT | 100 | 868.8 | 870.9 | 1.002 |
| CapsuleGridT | 50 | 825.0 | 828.7 | 1.004 |
| PourMinusClearance | 100 | 1002.5 | 1012.3 | 1.010 |
| PourMinusClearance | 50 | 996.2 | 1003.2 | 1.007 |
| PadFlashUnion | 100 | 1054.3 | 1057.8 | 1.003 |
| PadFlashUnion | 50 | 1006.0 | 1004.3 | 0.998 |
| PlaneAntipads | 100 | 874.8 | 873.5 | 0.999 |
| PlaneAntipads | 50 | 913.7 | 919.2 | 1.006 |
| PanelSr4x6 | 100 | 754.8 | 753.4 | 0.998 |
| PanelSr4x6 | 50 | 729.5 | 730.8 | 1.002 |
| PaintedPour | 100 | 1069.2 | 1008.5 | 0.943 |
| PaintedPour | 50 | 935.4 | 936.7 | 1.001 |
| FlexStrip1200mm | 100 | 689.2 | 691.5 | 1.003 |
| FlexStrip1200mm | 50 | 666.3 | 669.8 | 1.005 |

### 规则 ④ 数据（ε，S=1，同一几何）

| 族 | 规模 | 输入边 ε=100 | p50 ε=100 ms | 输入边 ε=50 | p50 ε=50 ms | 比值 |
|---|---:|---:|---:|---:|---:|---:|
| CapsuleGridT | 10000 | 10088 | 5.3 | 14369 | 7.1 | 1.329 |
| PourMinusClearance | 10000 | 10047 | 5.5 | 14098 | 7.5 | 1.373 |
| PadFlashUnion | 10000 | 10128 | 5.8 | 15033 | 8.5 | 1.454 |
| PlaneAntipads | 10000 | 9748 | 3.5 | 13016 | 5.0 | 1.433 |
| PanelSr4x6 | 10000 | 10087 | 3.2 | 14304 | 4.4 | 1.377 |
| PaintedPour | 10000 | 10032 | 5.8 | 13860 | 7.2 | 1.243 |
| FlexStrip1200mm | 10000 | 10028 | 3.8 | 14072 | 5.2 | 1.356 |
| CapsuleGridT | 100000 | 100014 | 72.7 | 142078 | 101.2 | 1.393 |
| PourMinusClearance | 100000 | 100085 | 72.5 | 140480 | 106.2 | 1.466 |
| PadFlashUnion | 100000 | 100054 | 80.4 | 149622 | 123.0 | 1.529 |
| PlaneAntipads | 100000 | 100950 | 69.8 | 134834 | 102.2 | 1.464 |
| PanelSr4x6 | 100000 | 100009 | 60.7 | 141360 | 86.4 | 1.424 |
| PaintedPour | 100000 | 100016 | 98.0 | 138180 | 124.7 | 1.273 |
| FlexStrip1200mm | 100000 | 100042 | 56.1 | 140628 | 81.5 | 1.453 |
| CapsuleGridT | 1000000 | 1000205 | 868.8 | 1419976 | 1210.3 | 1.393 |
| PourMinusClearance | 1000000 | 1000046 | 1002.5 | 1403595 | 1397.0 | 1.393 |
| PadFlashUnion | 1000000 | 1000128 | 1054.3 | 1490760 | 1568.5 | 1.488 |
| PlaneAntipads | 1000000 | 1000126 | 874.8 | 1335870 | 1207.9 | 1.381 |
| PanelSr4x6 | 1000000 | 1000075 | 754.8 | 1432296 | 1092.9 | 1.448 |
| PaintedPour | 1000000 | 1000008 | 1069.2 | 1381590 | 1429.9 | 1.337 |
| FlexStrip1200mm | 1000000 | 1000048 | 689.2 | 1406912 | 964.1 | 1.399 |

1e6 最大比值 1.488（PadFlashUnion）→ EPSILON_NM=100。

### 规则 ③ 数据（PaintedPourStrokes：E6 胶囊 + Union 对 IntStrokeOffset::stroke）

| stroke 条数 | S | ε nm | E6 输入边 | E6 p50 ms | E6 RSS MB | stroke p50 ms | stroke RSS MB | 比值 E6/stroke | 合并原型输入边 | 合并原型 p50 ms | 比值 合并/stroke |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10000 | 1 | 100 | 760000 | 818.5 | 198 | 339.1 | 82 | 2.414 | 27056 | 20.3 | 0.060 |
| 10000 | 1 | 50 | 1050000 | 1080.1 | 239 | 337.6 | 82 | 3.199 | 37380 | 36.6 | 0.108 |
| 10000 | 1024 | 100 | 760000 | 772.2 | 165 | 339.4 | 82 | 2.275 | 27056 | 20.3 | 0.060 |
| 10000 | 1024 | 50 | 1050000 | 1082.6 | 239 | 340.5 | 82 | 3.180 | 37380 | 36.7 | 0.108 |
| 100000 | 1 | 100 | 7600000 | 9955.3 | 1824 | 3397.7 | 632 | 2.930 | 233624 | 307.2 | 0.090 |
| 100000 | 1 | 50 | 10500000 | 11882.1 | 2212 | 3366.5 | 632 | 3.529 | 322770 | 486.0 | 0.144 |
| 100000 | 1024 | 100 | 7600000 | 9309.4 | 1748 | 3382.3 | 632 | 2.752 | 233624 | 315.5 | 0.093 |
| 100000 | 1024 | 50 | 10500000 | 11942.8 | 2212 | 3372.6 | 632 | 3.541 | 322770 | 491.4 | 0.146 |

### 判定输入汇总

- 规则 ①：S=1、ε=100 nm、1e6 下各族 p50 最大 1070 ms（PaintedPour）。
- 规则 ②：D_obs 累积界 S=1 为 0.708553 单位、S=1024 为 0.700776 单位；p50 比 S=1024/S=1 最大 1.010（PourMinusClearance e100）；规则成立：true。
- 规则 ③：100000 条 stroke、S=1、ε=100 nm 下 E6/stroke = 2.930；偏移轮廓优化估算 1.5 人日。
- 规则 ④：ε=50 / ε=100 最大比值 1.488（PadFlashUnion）。

### 0.1 nm i64 对照组（坐标 ×10，S=1，ε=100 nm）

| 族 | 规模 | p50 1 nm ms | p50 0.1 nm ms | 比值 |
|---|---:|---:|---:|---:|
| CapsuleGridT | 10000 | 5.3 | 5.4 | 1.014 |
| PourMinusClearance | 10000 | 5.5 | 5.5 | 1.003 |
| PadFlashUnion | 10000 | 5.8 | 6.0 | 1.024 |
| PlaneAntipads | 10000 | 3.5 | 3.4 | 0.990 |
| PanelSr4x6 | 10000 | 3.2 | 3.1 | 0.985 |
| PaintedPour | 10000 | 5.8 | 5.5 | 0.948 |
| FlexStrip1200mm | 10000 | 3.8 | 4.0 | 1.037 |
| CapsuleGridT | 100000 | 72.7 | 76.3 | 1.050 |
| PourMinusClearance | 100000 | 72.5 | 76.6 | 1.056 |
| PadFlashUnion | 100000 | 80.4 | 82.3 | 1.023 |
| PlaneAntipads | 100000 | 69.8 | 71.5 | 1.024 |
| PanelSr4x6 | 100000 | 60.7 | 59.9 | 0.988 |
| PaintedPour | 100000 | 98.0 | 91.6 | 0.935 |
| FlexStrip1200mm | 100000 | 56.1 | 56.6 | 1.009 |
| CapsuleGridT | 1000000 | 868.8 | 876.3 | 1.009 |
| PourMinusClearance | 1000000 | 1002.5 | 1010.2 | 1.008 |
| PadFlashUnion | 1000000 | 1054.3 | 1047.3 | 0.993 |
| PlaneAntipads | 1000000 | 874.8 | 904.6 | 1.034 |
| PanelSr4x6 | 1000000 | 754.8 | 767.7 | 1.017 |
| PaintedPour | 1000000 | 1069.2 | 1048.2 | 0.980 |
| FlexStrip1200mm | 1000000 | 689.2 | 694.2 | 1.007 |

### 修复轮数 K 与 mark 数（count 记录）

- 每条记录（取该样本各次布尔调用的最大 K）：K=0: 14，K=1: 157
- 每次布尔调用：K=0: 56，K=1: 157

| op | 族 | 规模 | S | ε nm | K（各次调用） | 每轮 mark 数 | 取整事件 | 吸附事件 | D_obs 累积界（单位） |
|---|---|---:|---:|---:|---|---|---:|---:|---:|
| e6_union_difference | CapsuleGridT | 1000000 | 1 | 100 | [1] | [86743, 0] | 26586 | 0 | 0.497435 |
| e6_union_difference_res0p1 | CapsuleGridT | 1000000 | 1 | 100 | [1] | [86742, 0] | 26588 | 0 | 0.499955 |
| e6_union_difference | CapsuleGridT | 1000000 | 1 | 50 | [1] | [61216, 0] | 18760 | 0 | 0.512200 |
| e6_union_difference_samegeom | CapsuleGridT | 1000000 | 1 | 50 | [1] | [86744, 0] | 26584 | 0 | 0.512200 |
| e6_union_difference | CapsuleGridT | 1000000 | 1024 | 100 | [1] | [86742, 0] | 26570 | 0 | 0.497423 |
| e6_union_difference | CapsuleGridT | 1000000 | 1024 | 50 | [1] | [61214, 0] | 18722 | 0 | 0.588937 |
| e6_union_difference_samegeom | CapsuleGridT | 1000000 | 1024 | 50 | [1] | [86742, 0] | 26528 | 0 | 0.588937 |
| e6_union_difference | FlexStrip1200mm | 1000000 | 1 | 100 | [1] | [9622, 0] | 9622 | 0 | 0.502964 |
| e6_union_difference_res0p1 | FlexStrip1200mm | 1000000 | 1 | 100 | [1] | [9622, 0] | 9622 | 0 | 0.541650 |
| e6_union_difference | FlexStrip1200mm | 1000000 | 1 | 50 | [1] | [6902, 0] | 6902 | 0 | 0.620149 |
| e6_union_difference_samegeom | FlexStrip1200mm | 1000000 | 1 | 50 | [1] | [18822, 0] | 18822 | 0 | 0.608629 |
| e6_union_difference | FlexStrip1200mm | 1000000 | 1024 | 100 | [1] | [9622, 0] | 9622 | 0 | 0.552541 |
| e6_union_difference | FlexStrip1200mm | 1000000 | 1024 | 50 | [1] | [6902, 0] | 6902 | 0 | 0.564056 |
| e6_union_difference_samegeom | FlexStrip1200mm | 1000000 | 1024 | 50 | [1] | [18822, 0] | 18822 | 0 | 0.499881 |
| e6_union_difference | PadFlashUnion | 1000000 | 1 | 100 | [1] | [19648, 0] | 19648 | 0 | 0.566996 |
| e6_union_difference_res0p1 | PadFlashUnion | 1000000 | 1 | 100 | [1] | [19648, 0] | 19648 | 0 | 0.590719 |
| e6_union_difference | PadFlashUnion | 1000000 | 1 | 50 | [1] | [13140, 0] | 13140 | 0 | 0.657612 |
| e6_union_difference_samegeom | PadFlashUnion | 1000000 | 1 | 50 | [1] | [19648, 0] | 19648 | 0 | 0.657612 |
| e6_union_difference | PadFlashUnion | 1000000 | 1024 | 100 | [1] | [19648, 0] | 19648 | 0 | 0.547288 |
| e6_union_difference | PadFlashUnion | 1000000 | 1024 | 50 | [1] | [13140, 0] | 13140 | 0 | 0.594182 |
| e6_union_difference_samegeom | PadFlashUnion | 1000000 | 1024 | 50 | [1] | [19648, 0] | 19648 | 0 | 0.594182 |
| e6_union_difference | PaintedPour | 1000000 | 1 | 100 | [1] | [145431, 16] | 145424 | 7 | 0.701391 |
| e6_union_difference_res0p1 | PaintedPour | 1000000 | 1 | 100 | [1] | [145614, 0] | 145614 | 0 | 0.695595 |
| e6_union_difference | PaintedPour | 1000000 | 1 | 50 | [1] | [105167, 0] | 105158 | 9 | 0.708553 |
| e6_union_difference_samegeom | PaintedPour | 1000000 | 1 | 50 | [1] | [145775, 0] | 145764 | 11 | 0.886695 |
| e6_union_difference | PaintedPour | 1000000 | 1024 | 100 | [1] | [145438, 0] | 145438 | 0 | 0.697847 |
| e6_union_difference | PaintedPour | 1000000 | 1024 | 50 | [1] | [105172, 0] | 105172 | 0 | 0.700776 |
| e6_union_difference_samegeom | PaintedPour | 1000000 | 1024 | 50 | [1] | [145774, 0] | 145774 | 0 | 0.697321 |
| e6_union_difference | PanelSr4x6 | 1000000 | 1 | 100 | [1] | [19104, 0] | 8304 | 0 | 0.663633 |
| e6_union_difference_res0p1 | PanelSr4x6 | 1000000 | 1 | 100 | [1] | [19104, 0] | 8304 | 0 | 0.597046 |
| e6_union_difference | PanelSr4x6 | 1000000 | 1 | 50 | [1] | [13440, 0] | 5616 | 0 | 0.574301 |
| e6_union_difference_samegeom | PanelSr4x6 | 1000000 | 1 | 50 | [1] | [19104, 0] | 8304 | 0 | 0.574301 |
| e6_union_difference | PanelSr4x6 | 1000000 | 1024 | 100 | [1] | [19104, 0] | 8304 | 0 | 0.447616 |
| e6_union_difference | PanelSr4x6 | 1000000 | 1024 | 50 | [1] | [13440, 0] | 5616 | 0 | 0.462868 |
| e6_union_difference_samegeom | PanelSr4x6 | 1000000 | 1024 | 50 | [1] | [19104, 0] | 8304 | 0 | 0.683995 |
| e6_union_difference | PlaneAntipads | 1000000 | 1 | 100 | [0, 1] | [0, 268, 0] | 268 | 0 | 0.550409 |
| e6_union_difference_res0p1 | PlaneAntipads | 1000000 | 1 | 100 | [0, 1] | [0, 268, 0] | 268 | 0 | 0.538409 |
| e6_union_difference | PlaneAntipads | 1000000 | 1 | 50 | [0, 1] | [0, 218, 0] | 218 | 0 | 0.522874 |
| e6_union_difference_samegeom | PlaneAntipads | 1000000 | 1 | 50 | [0, 1] | [0, 274, 0] | 274 | 0 | 0.522874 |
| e6_union_difference | PlaneAntipads | 1000000 | 1024 | 100 | [0, 1] | [0, 268, 0] | 268 | 0 | 0.499976 |
| e6_union_difference | PlaneAntipads | 1000000 | 1024 | 50 | [0, 1] | [0, 218, 0] | 218 | 0 | 0.513501 |
| e6_union_difference_samegeom | PlaneAntipads | 1000000 | 1024 | 50 | [0, 1] | [0, 272, 0] | 272 | 0 | 0.513501 |
| e6_union_difference | PourMinusClearance | 1000000 | 1 | 100 | [0, 1] | [0, 6964, 0] | 6366 | 0 | 0.707107 |
| e6_union_difference_res0p1 | PourMinusClearance | 1000000 | 1 | 100 | [0, 1] | [0, 6964, 0] | 6370 | 0 | 0.707107 |
| e6_union_difference | PourMinusClearance | 1000000 | 1 | 50 | [0, 1] | [0, 4874, 0] | 4478 | 0 | 0.707107 |
| e6_union_difference_samegeom | PourMinusClearance | 1000000 | 1 | 50 | [0, 1] | [0, 6964, 0] | 6366 | 0 | 0.707107 |
| e6_union_difference | PourMinusClearance | 1000000 | 1024 | 100 | [0, 1] | [0, 6964, 0] | 6300 | 0 | 0.695726 |
| e6_union_difference | PourMinusClearance | 1000000 | 1024 | 50 | [0, 1] | [0, 4874, 0] | 4438 | 0 | 0.690578 |
| e6_union_difference_samegeom | PourMinusClearance | 1000000 | 1024 | 50 | [0, 1] | [0, 6964, 0] | 6302 | 0 | 0.686773 |

### 输出等价性

- timing 与 count 构建的 hash_sorted：相同 171，不同 0，无对应记录 0。
- 同一用例多个子进程的 hash_ordered 与计数逐字节一致：全部一致。

| 族 | ε nm | 形状/洞 S=1 | 形状/洞 S=1024 | 面积相对差（S² 还原后，ppb） |
|---|---:|---|---|---:|
| CapsuleGridT | 100 | 1/5167 | 1/5167 | 3.913 |
| CapsuleGridT | 50 | 1/3635 | 1/3635 | 1.409 |
| PourMinusClearance | 100 | 12/5459 | 12/5459 | 0.135 |
| PourMinusClearance | 50 | 8/3897 | 8/3897 | 0.055 |
| PadFlashUnion | 100 | 4704/932 | 4704/932 | 0.762 |
| PadFlashUnion | 50 | 3170/618 | 3170/618 | 1.965 |
| PlaneAntipads | 100 | 1/3183 | 1/3183 | 0.001 |
| PlaneAntipads | 50 | 1/2438 | 1/2438 | 0.001 |
| PanelSr4x6 | 100 | 2861/4 | 2861/4 | 0.140 |
| PanelSr4x6 | 50 | 1990/4 | 1990/4 | 0.635 |
| PaintedPour | 100 | 1/230 | 1/230 | 0.624 |
| PaintedPour | 50 | 1/170 | 1/170 | 0.065 |
| FlexStrip1200mm | 100 | 143/0 | 143/0 | 153.696 |
| FlexStrip1200mm | 50 | 119/0 | 119/0 | 391.148 |

### 三角候选（1/1024 圈网格，Q62）

| 候选 | max\|c²+s²−1\|（Q62 单位） | 约为 2^x | 内接违例数（14 个半径 × 1024 角） |
|---|---:|---:|---:|
| i_float_rotation | 10463875296 | 2^-29 | 0 |
| q62_table | 3 | 2^-61 | 0 |

Q62 字面量表与 i128 级数重算结果一致：true。

| 光圈 | ε nm | 边数 | 步长（1/1024 圈） | 实际弦高 nm | MIN_STEP 封顶 |
|---|---:|---:|---:|---:|---|
| 圆 r=50 µm | 100 | 52 | 20 | 95.069 | false |
| 圆 r=100 µm | 100 | 74 | 14 | 93.357 | false |
| 圆 r=200 µm | 100 | 103 | 10 | 95.251 | false |
| 圆 r=1000 µm | 100 | 256 | 4 | 76.297 | false |
| 圆 r=5000 µm | 100 | 512 | 2 | 95.312 | false |
| 圆 r=21000 µm | 100 | 1024 | 1 | 100.168 | false |
| 圆 r=30000 µm | 100 | 1024 | 1 | 142.482 | true |
| 胶囊 r=100 µm 长 250 µm | 100 | 76 | 14 | 93.357 | false |
| 环 300/150 µm | 100 | 222 | 8 | 101.278 | false |
| 圆 r=50 µm | 50 | 74 | 14 | 47.296 | false |
| 圆 r=100 µm | 50 | 103 | 10 | 48.165 | false |
| 圆 r=200 µm | 50 | 147 | 7 | 47.203 | false |
| 圆 r=1000 µm | 50 | 342 | 3 | 43.571 | false |
| 圆 r=5000 µm | 50 | 1024 | 1 | 24.927 | false |
| 圆 r=21000 µm | 50 | 1024 | 1 | 100.168 | true |
| 圆 r=30000 µm | 50 | 1024 | 1 | 142.482 | true |
| 胶囊 r=100 µm 长 250 µm | 50 | 105 | 10 | 48.165 | false |
| 环 300/150 µm | 50 | 333 | 5 | 51.201 | false |

全部记录中 MIN_STEP 封顶的图元 0 个；1 nm 分辨率记录的最大实际弦高 101.278 nm。

### criterion 基准（本机，p50 / p95 为每次迭代时间的 nearest-rank）

| 基准 | 样本数 | p50 ms | p95 ms |
|---|---:|---:|---:|
| e6-primitive/annulus_300-150um | 100 | 0.005 | 0.007 |
| e6-primitive/capsule_r100um | 100 | 0.003 | 0.003 |
| e6-primitive/circle_flash_r100um | 100 | 0.002 | 0.003 |
| e6-primitive/q62_series_table | 100 | 0.057 | 0.059 |
| e6-primitive/unit_error_i_float_rotation | 100 | 0.093 | 0.097 |
| e6-primitive/unit_error_q62_table | 100 | 0.093 | 0.099 |
| sa-10000/difference_PourMinusClearance | 100 | 3.181 | 3.335 |
| sa-10000/e6_CapsuleGridT | 100 | 0.091 | 0.095 |
| sa-10000/stroke_PaintedPourStrokes | 100 | 224.750 | 235.024 |
| sa-10000/union_PadFlashUnion | 100 | 3.369 | 3.593 |
| sa-100000/difference_PourMinusClearance | 10 | 41.191 | 43.296 |
| sa-100000/e6_CapsuleGridT | 10 | 0.851 | 0.863 |
| sa-100000/stroke_PaintedPourStrokes | 10 | 2481.870 | 2530.026 |
| sa-100000/union_PadFlashUnion | 10 | 45.989 | 48.265 |

### D_obs（供 TASK-016 取 D_EMP_NM）

所选 SCALE_S=1 下 ⌈max D_obs / S⌉，单位 nm（累积界口径，见方法；由 `sa-decide --results spikes/results/S-A/ci --print-d-obs` 复算，PC-013）：

D_OBS_PER_S_NM_CEIL=1

### 偏移轮廓优化估算（规则 ③ 第二项）

估算值：1.5 人日（即 `sa-decide --e6-opt-days 1.5`）。

依据：E6 在 PaintedPourStrokes 上慢，是因为每条短 stroke 都生成一个完整胶囊（r = 100 µm、ε=100 nm 时 76 条边），同一 run 内 10–60 个胶囊首尾重叠，Union 的输入边与交点数随 stroke 条数线性增长（100000 条 stroke 对应 7600000 条输入边）。对应的优化是在 E6 多边形化之前，把同一 run 内同光圈、方向完全相同的相邻 D01 段合并成一段（整数叉积为 0 且点积为正才合并，不引入取整），合并后一个 run 只剩一个胶囊。harness 中的原型 `stroke_compare_e6_merged`（`merge_collinear`，约 25 行）在 CI 上实测：100000 条 stroke（S=1、ε=100 nm）的输入边从 7600000 降到 233624，p50 从 9955.3 ms 降到 307.2 ms（含合并耗时），是 stroke 路径（3397.7 ms）的 0.090 倍。产品化工作量：

| 工作项 | 人日 |
|---|---:|
| 合并判定与 run 切分（同光圈、首尾相接、整数叉积为 0 且点积为正，与原型相同的精确判定） | 0.25 |
| 合并后的胶囊生成（复用 E6 胶囊，端点取 run 首尾） | 0.1 |
| 来源追踪（合并图元 → 原始 D01 段序号，供诊断与高亮） | 0.25 |
| 测试（合并与不合并的面积、形状一致；零长度段、反向段、不同光圈、非共线折线不合并） | 0.5 |
| 在 CI 参考机上按 1e6 条 stroke 重测规则 ③ | 0.1–0.4 |
| 合计 | 1.2–1.5，取上限 1.5 |

范围：该优化只覆盖共线连续段（PaintedPourStrokes 的扫描线属于此类）。非共线折线（用短 D01 逼近的圆弧、锯齿线）仍是每段一个胶囊；若要对任意折线做整数域圆角偏移轮廓（相当于自研 stroke offset），估计 3–5 人日。本语料不需要，见 Concerns。

### 本机对照（只作预估，不进入 Decision）

本机用同一 harness 跑了完整矩阵（`spikes/results/S-A/local`：timing 174 个记录，其中 3 个是 1e6 条 stroke 的单次探针；count 171 个记录）。1e6 输入边、S=1、ε=100 nm 的 `e6_union_difference`：

| 族 | 本机 p50 ms | CI p50 ms | CI/本机 | CI p95 ms | CI 峰值 RSS MB |
|---|---:|---:|---:|---:|---:|
| CapsuleGridT | 653.7 | 868.8 | 1.33 | 1185.1 | 182 |
| PourMinusClearance | 783.8 | 1002.5 | 1.28 | 1010.0 | 199 |
| PadFlashUnion | 806.3 | 1054.3 | 1.31 | 1062.3 | 181 |
| PlaneAntipads | 671.3 | 874.8 | 1.30 | 878.9 | 168 |
| PanelSr4x6 | 576.2 | 754.8 | 1.31 | 759.0 | 162 |
| PaintedPour | 819.1 | 1069.2 | 1.31 | 1074.3 | 229 |
| FlexStrip1200mm | 533.5 | 689.2 | 1.29 | 697.2 | 170 |

- 两边都有的 171 对 timing 记录，CI/本机 p50 比值最小 1.26、中位数 1.35、最大 1.50。
- 输出与机器无关：timing 记录的输入边、形状 / 洞数、i128 面积与两种哈希，CI 与本机全部相同（171 对）；count 记录（K、每轮 mark 数、D_obs、取整 / 吸附事件数、哈希），CI 与本机全部逐字段相同（171 对）。
- 本机按同一规则复算（仅供参考）：S=1、ε=100 nm，1e6 p50 最大 819.1 ms（PaintedPour），K 最大 1，与 CI 的结论相同。
- 本机 1e6 条 stroke 单次探针（R=1，S=1、ε=100 nm）：E6 输入边 76 000 000，耗时 108 144.9 ms，峰值 RSS 18 148 MB；stroke 路径 26 404.0 ms，6 041 MB；比值 4.096；合并原型输入边 2 219 200，2 520.4 ms（合并 / stroke = 0.095）。该规模的 E6 峰值内存超过 ubuntu-latest 的 16 GB，CI 因此只跑 1e4 / 1e5 条。
- criterion 基准只在本机运行（上表），覆盖 E6 图元与 1e4 / 1e5 规模，用来交叉核对子进程计时：1e5 条 stroke 的 stroke 路径 criterion p50 为 2 481.9 ms，本机子进程 p50 为 2 645.6 ms（S=1、ε=100 nm）。

## 判定

规则原文逐字照抄 findings.json#spike_scope.S-A.decision_rules，下面代入 CI 参考机数据。耗时只用 instrument=false 的 timing 记录，K 与 D_obs 只用 instrument=true 的 count 记录；p50 为 nearest-rank 中位数。

① 「i64 在 1e6 边上是否满足绝对延迟预算（E2 下 i32 不可行）」

- 预算（C2，arch spec 1）：单层 1e6 输入边、单线程 release 构建、GitHub Actions ubuntu-latest，5000 ms。
- 代入：S=1、ε=100 nm 下 7 个族在 1e6 输入边（实际 1000008–1000205 边）的单层合成 `e6_union_difference`（E6 多边形化 + Union + Difference）p50 最大值为 1069.2 ms（PaintedPour），向上取整为 1070 ms ≤ 5000 ms，余量约 4.7 倍。
- i32 不可行的依据：E2 以 1 nm 为坐标单位，i_overlay 的 32 位引擎坐标闭区间为 [−2^30, 2^30−1]（约 ±1.07 m，运行时不检查、越界静默 wrap）；FlexStrip1200mm 长 1.2 m，再加 0.3 m 原点偏移即超出该区间，S=1024 时超过约 1.05 mm 的坐标就会越界。因此只评估 i64。
- 结论：`D3_ENGINE=i64`，`I64_1E6_P50_MS=1070`。

② 「取 D_obs/S ≤ 1 nm 且耗时 ≤ 1.2 倍的最小 S」

- 候选 S ∈ {1, 1024}，耗时基准为 S=1。D_obs 取全部 `e6_union_difference` count 记录（3 个规模 × 7 族 × 2 个 ε）的累积界最大值。
- 代入：S=1 时 max D_obs = 0.708553 单位 = 0.708553 nm ≤ 1 nm，耗时比为 1（基准本身），满足；S=1024 时 D_obs/S = 0.000684 nm，1e6 规模 p50(S=1024)/p50(S=1) 最大 1.010（PourMinusClearance e100），同样满足但不是最小的 S。
- 结论：`SCALE_S=1`。边际见 Concerns。

③ 「E6 布尔耗时 > stroke 路径 2 倍且偏移轮廓优化 > 2 人日 → E6 翻盘」

- 代入：取 CI 上两条路径都有记录的最大 stroke 规模 100000 条（1e6 条在 ubuntu-latest 上内存不足，见 Concerns）、S=1、ε=100 nm：E6 胶囊 + Union p50 9955.3 ms ÷ `IntStrokeOffset::stroke` p50 3397.7 ms = 2.930 > 2，第一项成立；偏移轮廓优化估算 1.5 人日 ≤ 2 人日（估算依据见 Measurements 的“偏移轮廓优化估算”，合并原型实测 p50 307.2 ms，是 stroke 路径的 0.090 倍），第二项不成立。
- 结论：`E6=adopted`。

④ 「ε=50 nm 耗时 ≤ 100 nm 的 1.2 倍 → ε 改为 50 nm」

- 代入：同一几何（以 ε=100 nm 生成的语料分别按 ε=100 与 ε=50 多边形化），S=1、1e6 输入边，p50(ε=50)/p50(ε=100) 最大 1.488（PadFlashUnion），最小 1.337（PaintedPour），7 个族都超过 1.2。
- 结论：`EPSILON_NM=100`。

⑤ 「禁止按板子尺寸自动切换引擎」

- 本报告只给出单一引擎结论：所有规模都用 i64 + 显式单线程 Solver（`Strategy::Auto`、`Precision::HIGH`、`multithreading: None`），不出现按板子尺寸或边数分档的方案；SCALE_S 与 EPSILON_NM 也是全局常量。

修复轮数 K（不是判定规则，只记录证据，C4：不向 i_overlay 上游提交 issue / PR）：全部 171 个 count 记录中每次布尔调用的 K 最大为 1（分布见 Measurements），`REPAIR_ROUNDS_K_MAX=1`。

三角运算参考建议（只作参考：F-TRIG 已由 TASK-012 选定 cordic-q62，PC-021）：`q62_table`。两种候选在 14 个半径 × 1024 个网格角上都没有内接违例；Q62 字面量表 max|c²+s²−1| 为 3 个 Q62 单位（约 2^-61），`i_float::int::angle::Rotation` 为 10463875296（约 2^-29），表的误差小 9 个数量级以上，而且由 i128 级数生成、可在测试中逐项重算。S-A 没有实测 CORDIC，因此不给出 `cordic`；1/1024 圈网格上的 Q62 表可作为 TASK-012 cordic-q62 实现的测试基准（oracle），任意角度旋转仍需 CORDIC。

## Concerns

1. **规则 ③ 只在 CI 上测到 1e5 条 stroke，不是任务给定的 1e6 条。** 未优化的 E6 路径在 1e6 条 stroke 上有 7.6e7 条输入边，本机单次探针峰值 RSS 18 148 MB，超过 ubuntu-latest 的 16 GB，因此 workflow 用 `--stroke-scales 1e4,1e5`。本机 1e6 条探针（R=1，记录在 `spikes/results/S-A/local`）的 E6/stroke 比值为 4.096，随规模上升（CI 上 1e4 → 1e5：2.414 → 2.930）；三个规模第一项都成立，所以缩小规模不改变规则 ③ 的结论，结论取决于第二项（优化估算）。
2. **E6=adopted 以“共线连续段合并”为前提。** 不做该优化时，1e6 条短 stroke 的画线铺铜本机需约 108 s、18 GB，远超 5000 ms 预算。建议下游 E6 实现任务把合并（估算 1.5 人日）列为必做项，并在 CI 参考机上按 1e6 条 stroke 重测规则 ③。该优化不覆盖非共线折线（短 D01 逼近的圆弧、锯齿线）；若真实数据中这类 stroke 占比高，需要整数域圆角偏移轮廓（估计 3–5 人日），届时应按规则 ③ 重新评估。
3. **SCALE_S=1 的余量不大。** 主矩阵 max D_obs 为 0.708553 nm（≤ 1 nm）；同一几何 ε=50 记录为 0.886695 nm；规则 ③ 的 E6 stroke 语料在 S=1、1e5 条（7.6e6 条重叠严重的输入边）上，单次端点吸附（snap）就把分裂点移离被分裂线段所在直线 1.441345 nm（该样本共吸附 84 次，修复轮又找到 88 个 mark），超过 1 nm；同一语料在 S=1024 下没有吸附事件，最大 0.700525 单位（约 0.0007 nm）。按规则 ② 的口径（只看 `e6_union_difference`）仍取 S=1。TASK-016 按 PC-013 取 D_EMP_NM = max(1, D_OBS_PER_S_NM_CEIL) = 1；若产品会把未合并的大规模画线铺铜直接送入布尔，1 nm 的容差可能不够，建议 TASK-016 参考这条证据。
4. **D_obs 用累积界。** 单次事件最大位移与累积界都给出 S=1（见 Measurements 规则 ② 表）；累积界把同一样本中每次布尔调用、每一轮的最大位移相加，是输出边相对输入直线偏移的上界，不是逐点实测。
5. **实际弦高包含顶点取整。** E6 顶点向圆心截断（每个坐标最多 1 nm），环形 flash 的洞顶点向外取整，因此实际弦高可比 ε 多出不到 √2 nm（1 nm 分辨率记录中最大 101.278 nm）；半径约 21 mm 以上的圆在 ε=100 nm 时受 MIN_STEP 封顶（r=30 mm 时 142.482 nm），本语料没有这样的图元。
6. **计数只跑 R=2。** count 结果是确定的，两个子进程只用于核对跨进程逐字节一致；本机与 CI 的 count 记录逐字段相同（见 Measurements“本机对照”），K 与 D_obs 与机器无关。
7. **小规模用例的代表性。** PanelSr4x6 在 1e4 档每板只有 1 组图元（ε=50 时为 0 组）；PlaneAntipads 的反焊盘数在 1e6 档才落在任务给出的 2000–5000 个区间。这些只影响 1e4 / 1e5 档，不影响 1e6 的判定。
8. **CI 只跑了一次。** I64_1E6_P50_MS 所对应的 p50 为 1069.2 ms，远离任务风险项给出的 4500–5500 ms 复测区间，因此没有复测；ubuntu-latest 的硬件可能随时间变化，复算请以已提交的 `spikes/results/S-A/ci` 为准。

## Decision

BUDGET_MS=5000
I64_1E6_P50_MS=1070
D3_ENGINE=i64
SCALE_S=1
E6=adopted
EPSILON_NM=100
REPAIR_ROUNDS_K_MAX=1
TRIG_RECOMMENDATION=q62_table
