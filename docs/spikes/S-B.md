# S-B spike：开启 allow_multithreading 后 i_overlay 结果的确定性（运行次数 × 线程数 × 构建 × 三平台）与 D10

TASK-003。判定规则原文取自 findings.json#spike_scope.S-B.decision_rules（逐字见“判定”段）。本 spike 只决定 D10 将来能否开启：MVP 中 D10 保持关闭，产品 CI 的 feature 门禁由 TASK-004 负责，本任务不修改任何产品依赖（`git grep -n allow_multithreading -- Cargo.toml "crates/*/Cargo.toml"` 无输出）。

三平台数据来自 GitHub Actions workflow `.github/workflows/spike-sbsc.yml`，用 `gh run download` 放在 `spikes/results/S-B/ci-<os>/`；本机数据在 `spikes/results/S-B/local/`，只作对照。原始数据与 `## Decision` 段可以用下面两条命令复算：

```
cargo run --locked --release --manifest-path spikes/Cargo.toml -p spike-harness --features mt -- sb --out spikes/results/S-B/<目录> --runs 20
cargo run --release --manifest-path spikes/Cargo.toml -p spike-harness -- sb-decide --results spikes/results/S-B --sa-report docs/spikes/S-A.md
```

`sb-decide` 递归读取 `--results` 下全部 `sb-*.json`（每个文件是一个 runner × 构建 × 配置 × 语料的 20 次运行），加 `--measurements` 时输出下文 Measurements 段的表格。两条命令启动时都先检查 `docs/spikes/S-A.md` 的 `## Decision` 段（PC-010）：缺少 BUDGET_MS、I64_1E6_P50_MS、D3_ENGINE、SCALE_S、E6、EPSILON_NM 中任一项，或者 E6≠adopted、D3_ENGINE≠i64，都以 exit 2 停止。本次门禁通过（`E6=adopted`、`D3_ENGINE=i64`，`SCALE_S=1`、`EPSILON_NM=100`、`BUDGET_MS=5000`、`I64_1E6_P50_MS=1070`）。

## 引擎配置

- 一次运行 = S-A 的 E6 多边形化（步长求解与 S-A 相同，`TRIG_RECOMMENDATION=q62_table`，ε = EPSILON_NM = 100 nm，坐标 ×SCALE_S = 1）+ 亮图元 Union（NonZero）+ 与清除图元的 Difference。引擎为 i64 的 `Overlay::new_custom(.., IntOverlayOptions::default(), solver)`（harness `engine::boolean`），计时区间与 S-A 相同。每次运行是一个独立子进程（`sb --child <case.json>`），父进程只收集结果。
- 指标：`hash_ordered`（保持输出原有的形状、轮廓、顶点顺序的规范化 SHA-256）、`hash_sorted`（排序后的 SHA-256）、2× 面积（i128）。三者组成一个三元组，同一语料的所有运行必须得到同一个三元组。
- feature：`spike-harness` 的 `mt` = `i_overlay/allow_multithreading` + `dep:rayon`（只在 `spikes/` workspace 内），它同时打开 `i_key_sort/allow_multithreading`。`cargo tree --manifest-path spikes/Cargo.toml -p spike-harness --features mt -e features -i i_overlay` 的输出保存在 `spikes/results/S-B/cargo-tree-features.txt` 与每个结果目录下。路径已改写为相对路径（Windows 上为 `spikes\...`）；CI 副本带 ANSI 颜色码（CI 中 `CARGO_TERM_COLOR=always`）。四份输出的内容相同：`allow_multithreading` 只经由 `spike-harness feature "mt"` 打开。
- i_overlay 9.3.0 / i_key_sort 0.12.0 中受 `multithreading` 影响的代码路径：
  - split 的 fragment solver：`multithreading.is_some()` 时走 `parallel_split`，按列 `par_iter_mut`（`split/solver_fragment.rs:95-99,118`）。段数 > `MIN_FRAGMENT_COUNT` = 32,000 或 `Strategy::Frag` 时使用 fragment solver（`core/solver.rs:146,180-185`）。
  - 段排序、mark 排序与建图时的 End 排序：`parallel = multithreading.is_some()`（`core/solver.rs:196-198`，`segm/sort.rs`、`split/line_mark.rs`、`build/graph.rs:96-107`）。End 只按 (x, y) 排序，度 ≥ 3 的节点就是排序键相等的平局。i_key_sort 在 release 下只有长度 ≥ 2·2^15 = 65,536 且 rayon 线程数 > 1 时才并行；在 debug（debug_assertions）下总是按 `current_num_threads()` 分块并行（`i_key_sort-0.12.0/src/sort/parallel/cpu_count.rs:9-32`）。所以 debug 构建单独跑一遍。
  - `MultithreadOptions::par_sort_min_size`（默认 32768）在 9.3.0 中只被赋值，没有被读取。

## 语料

语料由 `spikes/corpus/src/sb.rs` 程序生成（SplitMix64，方向取自正方形边界上的整数点，不用浮点，所以三个平台生成同一图层）。坐标为板级纳米，整体加 S-A 的原点偏移（x + 0.3 m，y − 0.3 m）。

| 语料 | seed | 内容 | 目的 |
|---|---|---|---|
| parallel_path | `0x5B00_0000` | 26 × 26 个 1 mm 间距的焊盘 / 走线格：焊盘半径 150 或 200 µm；55% / 45% 的格子带通向右 / 上邻格的走线（半径 50 µm）；20% 带 45° 走线通向过孔环（外 / 内半径 125 / 60 µm）；10% 在焊盘中心有半径 60 µm 的清除圆 | release 下进入两条并行路径：Union 输入段 > 32,000，结果顶点 ≥ 65,536 |
| tie | `0x5B00_0001` | 96 × 96 棋盘格（200 µm 方格只在角点相接，度 4 节点）加 64 个 30 µm 清除圆；20 × 20 个楔形扇（每个 8–64 个楔共用一个顶点）；4 × 5 个 8–64 条走线汇于焊盘中心的星形；6 × 8 个 thermal（焊盘、环与 4 条辐条）；4 × 4 个相接拼板块（共用边框与角点）；60 个完全重合的 cut-in（keyhole）与 60 对共线重叠走线（水平、竖直、45°）；每 20 个图元复制 1 个（重复段） | 度 ≥ 3 节点的 End 排序平局，同时满足并行路径的规模 |
| control | `0x5B00_0002` | 2 × 2 个焊盘格、4 × 4 棋盘格、8 楔扇、1 个 keyhole、1 对共线走线，每 10 个图元复制 1 个 | < 2,000 段的对照组：Solver::AUTO 在 release 下不进入并行路径（frag-n 配置与 debug 构建仍会进入） |

规模与是否进入并行路径的实测值见 Measurements 的“并行路径佐证”表。加速比使用 S-A 的 7 个族在 1e6 输入边档的语料（S-A seed 与生成器，ε=100 nm）。

## 配置

每个配置 × 构建（debug、release）× 语料运行 20 次，每次一个新子进程。

| 配置 | feature `mt` | Solver | 线程数的设定 |
|---|---|---|---|
| baseline | 关闭 | `Strategy::Auto`，`Precision::HIGH`，`multithreading: None`（S-A / 产品配置） | — |
| none | 打开 | 同 baseline（`multithreading: None`） | — |
| auto-n，n ∈ {1, 2, 3, 4, 7, 8, 16, nproc} | 打开 | `Solver::AUTO`（`multithreading: Some(..)`） | 子进程环境变量 `RAYON_NUM_THREADS=n`（全局线程池） |
| pool-n，n 同上 | 打开 | `Solver::AUTO` | 在 `rayon::ThreadPoolBuilder::new().num_threads(n).build()?.install(..)` 内运行 |
| frag-n，n ∈ {1, 4, nproc} | 打开 | `Solver::FRAG`（小图层也走 fragment solver） | `RAYON_NUM_THREADS=n` |
| speedup-1、speedup-4（只在 release） | 打开 | `Solver::AUTO` | `RAYON_NUM_THREADS=1 / 4`，S-A 7 族 1e6 语料，串行运行（不与其他运行共享机器） |

nproc 是该 runner 的逻辑核数。子进程在实际执行布尔运算的线程池内读取 `rayon::current_num_threads()` 并写入结果，用来佐证线程数设定生效。

## Measurements

下列表格由 `sb-decide --results spikes/results/S-B --sa-report docs/spikes/S-A.md --measurements` 生成，原样照录。

CI 运行信息：

- 来源：workflow `spike-sbsc.yml` 的 run 49966070766（`gh run view 49966070766`），由 push 分支 `spike/s-bc` 触发，commit `3986357`。三个 S-B 作业都成功。
- 下载：`gh run download 49966070766 -n ci-<os> -D spikes/results/S-B/ci-<os>`。每个目录下有 `env.txt`（commit、runner、rustc、host）与 `cargo-tree-features.txt`。
- 单元测试：ubuntu-latest 与 macos-latest 上，`cargo test --locked --workspace` 与 `--features mt` 两组都通过；windows-latest 跳过（见 Concerns 5）。

### 覆盖范围

| runner | 目录 | os / arch | CPU 数 | rustc | 构建 | 配置 × 语料记录数 | 每个记录的 runs（最小 / 最大） |
|---|---|---|---:|---|---|---:|---|
| github-macos-latest | `ci-macos-latest` | macos / aarch64 | 3 | rustc 1.98.0 (88d9e12ae 2026-08-18) | debug | 63 | 20 / 20 |
| github-macos-latest | `ci-macos-latest` | macos / aarch64 | 3 | rustc 1.98.0 (88d9e12ae 2026-08-18) | release | 77 | 20 / 20 |
| github-ubuntu-latest | `ci-ubuntu-latest` | linux / x86_64 | 4 | rustc 1.98.0 (88d9e12ae 2026-08-18) | debug | 63 | 20 / 20 |
| github-ubuntu-latest | `ci-ubuntu-latest` | linux / x86_64 | 4 | rustc 1.98.0 (88d9e12ae 2026-08-18) | release | 77 | 20 / 20 |
| github-windows-latest | `ci-windows-latest` | windows / x86_64 | 4 | rustc 1.98.0 (88d9e12ae 2026-08-18) | debug | 63 | 20 / 20 |
| github-windows-latest | `ci-windows-latest` | windows / x86_64 | 4 | rustc 1.98.0 (88d9e12ae 2026-08-18) | release | 77 | 20 / 20 |
| local | `local` | linux / x86_64 | 22 | rustc 1.98.0 (88d9e12ae 2026-08-18) | debug | 63 | 20 / 20 |
| local | `local` | linux / x86_64 | 22 | rustc 1.98.0 (88d9e12ae 2026-08-18) | release | 77 | 20 / 20 |

### 哈希一致性（每个语料在全部 runner、构建、配置、运行中的不同取值数）

| 语料 | 记录数 | 运行总数 | 不同 (hash_ordered, hash_sorted, 面积) | hash_ordered | hash_sorted | 2×面积（i128） |
|---|---:|---:|---:|---|---|---|
| control | 168 | 3360 | 1 | `f3578171bcf91252…` | `ec26c475fd101de6…` | 5657594824251 |
| parallel_path | 168 | 3360 | 1 | `304ddc6f513b4478…` | `96df4869f6c2455b…` | 245023514482561 |
| sa:CapsuleGridT | 8 | 160 | 1 | `98988db651e6666c…` | `a477c0d7ab92478b…` | 5647583563177314 |
| sa:FlexStrip1200mm | 8 | 160 | 1 | `6c0cf098fcbd1326…` | `dd232bc236311050…` | 11397515108473693 |
| sa:PadFlashUnion | 8 | 160 | 1 | `141ee5cccdc6c7cd…` | `0fa746ef88cf70f6…` | 3453225935580162 |
| sa:PaintedPour | 8 | 160 | 1 | `43a04556ec2117cd…` | `8cdc950bcfb162c0…` | 1039377908918662 |
| sa:PanelSr4x6 | 8 | 160 | 1 | `c64719a755b3ce4a…` | `5c181d2a90251ca4…` | 4679082598018017 |
| sa:PlaneAntipads | 8 | 160 | 1 | `e1f5b4c1cdb45fef…` | `97565068207de025…` | 82936353269890715 |
| sa:PourMinusClearance | 8 | 160 | 1 | `bfcca8becadf1502…` | `cb6b62f7060daac3…` | 70338245765812811 |
| tie | 168 | 3360 | 1 | `085d9f8ff0a3dc08…` | `227b7fc0fb9a1938…` | 1956537566651440 |

### 每个 runner / 构建的配置一致性（✓ = 该配置在各语料上的每次运行都得到该语料出现最多的三元组；×n 为最少运行次数）

| 配置 | macos-latest debug | macos-latest release | ubuntu-latest debug | ubuntu-latest release | windows-latest debug | windows-latest release | local debug | local release |
|---|---|---|---|---|---|---|---|---|
| auto-1 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-16 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-2 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-3 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-4 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-7 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-8 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| auto-nproc | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| baseline | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| frag-1 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| frag-4 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| frag-nproc | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| none | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-1 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-16 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-2 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-3 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-4 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-7 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-8 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |
| pool-nproc | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 | ✓ ×20 |

### 并行路径佐证（release，Solver::AUTO；E6 输入边、Union 输入段（去重、非零长）、结果顶点数下界即 End 排序长度下界）

| 语料 | E6 输入边 | Union 输入段 | > 32,000 | Union 结果顶点 | ≥ 65,536 | 最终结果顶点 | ≥ 65,536 | 形状 / 洞 |
|---|---:|---:|---|---:|---|---:|---|---|
| control | 833 | 719 | false | 539 | false | 539 | false | 21 / 1 |
| parallel_path | 133256 | 118471 | true | 75954 | true | 79773 | true | 80 / 263 |
| tie | 136785 | 112478 | true | 102500 | true | 103874 | true | 19019 / 268 |

### 子进程中 rayon::current_num_threads() 的取值（release，各 runner）

| runner | 配置 | 设定线程数 | 观测值 |
|---|---|---:|---|
| github-macos-latest | auto-1 | 1 | 1 |
| github-macos-latest | auto-16 | 16 | 16 |
| github-macos-latest | auto-2 | 2 | 2 |
| github-macos-latest | auto-3 | 3 | 3 |
| github-macos-latest | auto-4 | 4 | 4 |
| github-macos-latest | auto-7 | 7 | 7 |
| github-macos-latest | auto-8 | 8 | 8 |
| github-macos-latest | auto-nproc | 3 | 3 |
| github-macos-latest | baseline | 1 | —（feature 关闭） |
| github-macos-latest | frag-1 | 1 | 1 |
| github-macos-latest | frag-4 | 4 | 4 |
| github-macos-latest | frag-nproc | 3 | 3 |
| github-macos-latest | none | 1 | 3 |
| github-macos-latest | pool-1 | 1 | 1 |
| github-macos-latest | pool-16 | 16 | 16 |
| github-macos-latest | pool-2 | 2 | 2 |
| github-macos-latest | pool-3 | 3 | 3 |
| github-macos-latest | pool-4 | 4 | 4 |
| github-macos-latest | pool-7 | 7 | 7 |
| github-macos-latest | pool-8 | 8 | 8 |
| github-macos-latest | pool-nproc | 3 | 3 |
| github-macos-latest | speedup-1 | 1 | 1 |
| github-macos-latest | speedup-4 | 4 | 4 |
| github-ubuntu-latest | auto-1 | 1 | 1 |
| github-ubuntu-latest | auto-16 | 16 | 16 |
| github-ubuntu-latest | auto-2 | 2 | 2 |
| github-ubuntu-latest | auto-3 | 3 | 3 |
| github-ubuntu-latest | auto-4 | 4 | 4 |
| github-ubuntu-latest | auto-7 | 7 | 7 |
| github-ubuntu-latest | auto-8 | 8 | 8 |
| github-ubuntu-latest | auto-nproc | 4 | 4 |
| github-ubuntu-latest | baseline | 1 | —（feature 关闭） |
| github-ubuntu-latest | frag-1 | 1 | 1 |
| github-ubuntu-latest | frag-4 | 4 | 4 |
| github-ubuntu-latest | frag-nproc | 4 | 4 |
| github-ubuntu-latest | none | 1 | 4 |
| github-ubuntu-latest | pool-1 | 1 | 1 |
| github-ubuntu-latest | pool-16 | 16 | 16 |
| github-ubuntu-latest | pool-2 | 2 | 2 |
| github-ubuntu-latest | pool-3 | 3 | 3 |
| github-ubuntu-latest | pool-4 | 4 | 4 |
| github-ubuntu-latest | pool-7 | 7 | 7 |
| github-ubuntu-latest | pool-8 | 8 | 8 |
| github-ubuntu-latest | pool-nproc | 4 | 4 |
| github-ubuntu-latest | speedup-1 | 1 | 1 |
| github-ubuntu-latest | speedup-4 | 4 | 4 |
| github-windows-latest | auto-1 | 1 | 1 |
| github-windows-latest | auto-16 | 16 | 16 |
| github-windows-latest | auto-2 | 2 | 2 |
| github-windows-latest | auto-3 | 3 | 3 |
| github-windows-latest | auto-4 | 4 | 4 |
| github-windows-latest | auto-7 | 7 | 7 |
| github-windows-latest | auto-8 | 8 | 8 |
| github-windows-latest | auto-nproc | 4 | 4 |
| github-windows-latest | baseline | 1 | —（feature 关闭） |
| github-windows-latest | frag-1 | 1 | 1 |
| github-windows-latest | frag-4 | 4 | 4 |
| github-windows-latest | frag-nproc | 4 | 4 |
| github-windows-latest | none | 1 | 4 |
| github-windows-latest | pool-1 | 1 | 1 |
| github-windows-latest | pool-16 | 16 | 16 |
| github-windows-latest | pool-2 | 2 | 2 |
| github-windows-latest | pool-3 | 3 | 3 |
| github-windows-latest | pool-4 | 4 | 4 |
| github-windows-latest | pool-7 | 7 | 7 |
| github-windows-latest | pool-8 | 8 | 8 |
| github-windows-latest | pool-nproc | 4 | 4 |
| github-windows-latest | speedup-1 | 1 | 1 |
| github-windows-latest | speedup-4 | 4 | 4 |
| local | auto-1 | 1 | 1 |
| local | auto-16 | 16 | 16 |
| local | auto-2 | 2 | 2 |
| local | auto-3 | 3 | 3 |
| local | auto-4 | 4 | 4 |
| local | auto-7 | 7 | 7 |
| local | auto-8 | 8 | 8 |
| local | auto-nproc | 22 | 22 |
| local | baseline | 1 | —（feature 关闭） |
| local | frag-1 | 1 | 1 |
| local | frag-4 | 4 | 4 |
| local | frag-nproc | 22 | 22 |
| local | none | 1 | 22 |
| local | pool-1 | 1 | 1 |
| local | pool-16 | 16 | 16 |
| local | pool-2 | 2 | 2 |
| local | pool-3 | 3 | 3 |
| local | pool-4 | 4 | 4 |
| local | pool-7 | 7 | 7 |
| local | pool-8 | 8 | 8 |
| local | pool-nproc | 22 | 22 |
| local | speedup-1 | 1 | 1 |
| local | speedup-4 | 4 | 4 |

### 加速比（github-ubuntu-latest，release，S-A 语料 1e6 输入边，S=1、ε=100 nm，Solver::AUTO；p50 为 nearest-rank）

| 族 | p50 1 线程 ms | p50 4 线程 ms | 加速比 |
|---|---:|---:|---:|
| CapsuleGridT | 873.7 | 591.8 | 1.476 |
| FlexStrip1200mm | 690.0 | 452.8 | 1.524 |
| PadFlashUnion | 1036.4 | 744.3 | 1.393 |
| PaintedPour | 1071.7 | 737.0 | 1.454 |
| PanelSr4x6 | 743.1 | 511.9 | 1.452 |
| PlaneAntipads | 855.0 | 618.0 | 1.384 |
| PourMinusClearance | 989.2 | 726.1 | 1.362 |

github-macos-latest（只作对照，不进入判定）：

| 族 | p50 1 线程 ms | p50 4 线程 ms | 加速比 |
|---|---:|---:|---:|
| CapsuleGridT | 797.5 | 485.6 | 1.642 |
| PourMinusClearance | 760.1 | 522.2 | 1.456 |
| PadFlashUnion | 747.1 | 565.9 | 1.320 |
| PlaneAntipads | 631.5 | 507.9 | 1.244 |
| PanelSr4x6 | 658.5 | 453.2 | 1.453 |
| PaintedPour | 814.8 | 607.8 | 1.341 |
| FlexStrip1200mm | 557.0 | 436.6 | 1.276 |

github-windows-latest（只作对照，不进入判定）：

| 族 | p50 1 线程 ms | p50 4 线程 ms | 加速比 |
|---|---:|---:|---:|
| CapsuleGridT | 909.9 | 641.1 | 1.419 |
| PourMinusClearance | 983.3 | 754.8 | 1.303 |
| PadFlashUnion | 1026.5 | 753.0 | 1.363 |
| PlaneAntipads | 856.0 | 648.7 | 1.320 |
| PanelSr4x6 | 776.7 | 548.3 | 1.416 |
| PaintedPour | 1105.1 | 803.3 | 1.376 |
| FlexStrip1200mm | 741.1 | 519.4 | 1.427 |

local（只作对照，不进入判定）：

| 族 | p50 1 线程 ms | p50 4 线程 ms | 加速比 |
|---|---:|---:|---:|
| CapsuleGridT | 670.7 | 466.5 | 1.438 |
| PourMinusClearance | 781.8 | 602.8 | 1.297 |
| PadFlashUnion | 803.9 | 613.3 | 1.311 |
| PlaneAntipads | 654.0 | 500.6 | 1.306 |
| PanelSr4x6 | 576.2 | 414.8 | 1.389 |
| PaintedPour | 819.0 | 568.6 | 1.440 |
| FlexStrip1200mm | 518.0 | 352.6 | 1.469 |

### 判定输入

- 规则 ①「任一哈希不一致 → 永久关闭并加 CI feature 门禁」：全部一致 = true（不一致或失败的记录 0 个）。
- 三平台齐全（github-ubuntu-latest、github-macos-latest、github-windows-latest，每个 runner 至少一个 runs ≥ 20 的记录）= true。
- 规则 ②「全部一致 → 只有 S-A 显示单线程超预算且 4 线程加速 ≥1.5× 才考虑开启」：S-A I64_1E6_P50_MS = 1070 ms，BUDGET_MS = 5000 ms，单线程超预算 = false；4 线程加速比（单线程 p50 最大的族）= 1.454，≥ 1.5 = false。
- D10_FUTURE=closed

## 判定

规则原文逐字照抄 findings.json#spike_scope.S-B.decision_rules。落实方式依任务定义：所有配置、平台的 hash_ordered 与 hash_sorted 全部一致，且 S-A 的 I64_1E6_P50_MS > 5000，且 4 线程加速比 ≥ 1.5 → D10_FUTURE=eligible；其余情况 D10_FUTURE=closed。

① 「任一哈希不一致 → 永久关闭并加 CI feature 门禁」

- 代入：
  - 共 560 个记录、11,200 次子进程运行，没有失败运行。记录来自 4 个 runner（github-ubuntu-latest、github-macos-latest（aarch64）、github-windows-latest、本机），每个 runner 有 debug 63 个、release 77 个，每个记录 20 次。
  - 每个语料只出现 1 个 (hash_ordered, hash_sorted, 面积) 三元组。这覆盖 parallel_path、tie、control 与 speedup 用的 S-A 7 族。
  - 一致的范围包括：运行次数、线程数（1–16 与 nproc）、全局线程池与自定义线程池、Solver::AUTO 与 Solver::FRAG、debug 与 release、三个平台，以及 feature 关闭的 baseline。
- 结论：没有出现不一致，规则 ① 不触发。

② 「全部一致 → 只有 S-A 显示单线程超预算且 4 线程加速 ≥1.5× 才考虑开启」

- 代入：
  - S-A 的 I64_1E6_P50_MS = 1070 ms，不超过 BUDGET_MS = 5000 ms，所以单线程没有超预算。
  - github-ubuntu-latest 上的 4 线程加速比：单线程 p50 最大的族是 PaintedPour，1071.7 ms → 737.0 ms，加速比 1.454。7 个族的范围是 1.362–1.524。
- 结论：单线程没有超预算，4 线程加速也不到 1.5×，因此 `D10_FUTURE=closed`。

## Concerns

1. **closed 来自规则 ②，不是规则 ① 的“永久关闭”。**
   - 本次三平台、两种构建下哈希全部一致，所以没有触发规则 ①。closed 的原因是单线程没有超预算，同时 4 线程加速比 1.454 < 1.5。
   - 将来如果单线程超预算（板子更大或机器更慢），可以按规则 ② 重新评估，但需要在当时的依赖版本上重跑本矩阵。
   - MVP 中 D10 保持关闭。产品依赖不含 `allow_multithreading`，CI 的 feature 门禁由 TASK-004 负责。
2. **一致性只是在有限次数上观测到的。**
   - 运行次数：每个配置在每个平台、每种构建下各 20 次。低概率的调度相关差异可能没有被观测到。
   - 并行路径的证据是间接的，包括三项：段数与顶点数超过门槛；子进程内 `rayon::current_num_threads()` 等于设定值；debug 构建下 i_key_sort 总是并行。没有插桩确认每次运行都真的拆成了多个并行任务。
   - none 配置的观测值是全局线程池大小，但它的 Solver 是 `multithreading: None`，不会调用并行路径。
3. **结论只对本次的依赖版本成立。**
   - 版本：i_overlay 9.3.0（插桩副本，关闭 spike-instrument 时与上游相同）、i_key_sort 0.12.0、rayon 1.12.0 / rayon-core 1.13.0、rustc 1.98.0。
   - 升级任何一项都需要重跑。
4. **4 个 runner 上的加速比都在 1.5 附近或以下。**
   - 判定只用 ubuntu-latest（4 vCPU）：单线程 p50 最大的族加速 1.454。
   - 其他 runner 只作对照：macOS 1.244–1.642（3 vCPU）、Windows 1.303–1.427、本机 1.297–1.469。
   - 4 线程只能把 1e6 档缩短约 30%；S-A 的单线程 p50 本来只占预算的 21%。
5. **Windows 上没有跑单元测试。**
   - 原因：runner 的测试依赖 sh 与 Unix 信号。
   - Windows 上 S-B 矩阵本身完整运行，140 个记录、2,800 次运行全部成功。
6. **与任务定义的偏差。**
   - 增加了配置 frag-1、frag-4、frag-nproc（显式 Strategy::Frag，让小图层也走 fragment solver）。
   - 增加了配置 speedup-1、speedup-4（S-A 1e6 语料，串行运行）。
   - 本机结果（runner = local）同样参与一致性比较。
   - CI 运行的是 commit `3986357`。最终分支上的 `dd86df7` 只改了 sb.rs 的 rustfmt 排版与 sc-decide 的输出，不影响 `sb` 的运行。

## Decision
D10_FUTURE=closed
