# fixtures 约定

测试样例以自生成为主（D8 / D13）。入库的每个文件都必须有来源、许可和校验和记录，并通过许可与 PII 门禁。

## 目录

| 路径 | 内容 | 由谁产生 |
|------|------|----------|
| `generated/<set>/` | 生成物（入库，禁止手改） | 生成测试；`generated/{gerber,excellon,packages}` 只由 `crates/copperlens/tests/fixture_codegen.rs` 生成 |
| `handwritten/<set>/` | 手写最小样例（每个文件 5–20 行） | 手写；二进制字节（如 0xE9、0x1A、BOM）用 `printf` 写入 |
| `kicad-frozen/<set>/` | 冻结的 kicad-cli 导出物 | `scripts/fixtures/freeze-kicad-export.sh` |
| `vendored/<set>/` | 许可白名单内的第三方样例 | 原样复制，附 `NOTICE`（CC-BY 必需） |
| `external/sources.tsv` | copyleft / 未声明许可语料的登记表（入库） | 手工登记 |
| `external/.cache/` | opt-in 下载的外部语料（已在 `.gitignore` 中忽略，永不入库） | `scripts/fixtures/fetch-external.sh` |
| `external/copperlens-corpus/` | copperlens-corpus 语料的 pin（`pin.tsv`，唯一 pin 来源）与已知缺陷清单（`known-defects.tsv`）（入库） | 手工登记 |
| `external/.cache/_copperlens-corpus/<commit>/` | 按 pin 浅取的 copperlens-corpus 检出（已在 `.gitignore` 中忽略，永不入库） | `scripts/fixtures/fetch-corpus.sh` |

`fixtures/` 顶层只允许本文件、`external/` 与 4 个类别目录；类别目录下只允许 set 目录。

## 归属

- 新增样例的任务新建自己的 set 目录和 `MANIFEST.tsv`，不修改其他任务的 set，以免同 wave 冲突。
- `fixture_codegen.rs` 的漂移检查只覆盖 `generated/{gerber,excellon,packages}`。其他任务需要生成样例时，新建 `generated/<新 set>/` 和自己的生成测试（例如 `crates/<crate>/tests/fixtures_<set>.rs`），不修改 `fixture_codegen.rs`。
- 需要手写样例时，新建 `handwritten/<新 set>/`。

### handwritten/x2-snapshot

X2 属性快照时机与组合规则的 query 输出层样例（S3 TASK-004，`crates/copperlens/tests/x2_snapshot.rs` 与 `query-x2-*` golden）。
全部手写、MIT，按语义自行编写，不复制规范示例；FD-03 (9) 的 ECO 包对在 TASK-013 的独立 set `handwritten/diff-eco` 中。

| 文件 | 覆盖 |
|------|------|
| `ta-snapshot.gbr` | FD-03 (1)：TA → AD → TA 修改 → AD，已定义的 aperture 不回溯 |
| `region-ta-to.gbr` | FD-03 (2) + FD-02：region 取 TA ∪ TO、同名取 TO，`gerber_attribute_domain_conflict` |
| `td-delete.gbr` | FD-03 (3)：`TD.<name>` 只删一项，`TD` 不删 TF |
| `sr-to.gbr` | FD-03 (4)：SR 内对象的 TO 随每个副本输出 |
| `block-to.gbr` | FD-03 (5)：AB 块内外 TO（`attrs` / `inner_attrs`） |
| `region-attr-ignored.gbr` | FD-03 (6)：region 内属性命令被忽略并诊断 |
| `pads-nets.gbr` | FD-03 (7)：同一焊盘多个 flash、`.N` 多值、保留网络名 `""` 与 `N/C` |
| `component-top.gbr` | FD-03 (8)：元件层 ComponentMain / `.C` / `.CRot` |
| `xnc-to.drl` | UD-14：XNC tool 级 TA（含 `.DrillTolerance`）保留，`TO` 被忽略并诊断 |

### handwritten/diff-eco

FD-03 (9) 的 ECO 包对（S3 TASK-013，`crates/copperlens/tests/parity_diff.rs` 与 `diff-eco-*` golden 依赖它们）。
全部手写、MIT；钻孔 tool 的 `TA.AperFunction` 一律显式写出，钻孔记录只来自孔径 / 孔位变化。

| 目录 | 相对 `rev-a` 的变化 |
|------|------|
| `rev-a/` | 基线：顶层铜焊盘 R1 / R2 / U1 与一条走线，底层铜 J1.1 + 走线 + region（网络 A），元件层、PTH / NPTH 钻孔、板框 |
| `rev-b/` | 顶层铜 D10 / D11 互换（只换 D 码）、R1.1 网络 GND → VCC、R2 改号 R5、U1.1 移到 (30,12) mm；底层铜网络 A 改名 B（几何不变，走线 / region 只改 net 名，UD-05a）；元件层 R2 → R5、U1 移动；钻孔合并为无 `TF.FileFunction` 的 `board.drl`（tool 重排、(12,10) 孔径 0.4 → 0.5、U1 孔移动）；板框不变 |
| `shift/` | `rev-a` 全部坐标（含板框与钻孔）平移 (+1 mm, +2 mm)，其他不变 |

## MANIFEST.tsv

每个 set 目录一个，用 TAB 分隔，只用 LF，表头固定：

```
path	origin	license	sha256	generator	notes
```

- `path`：相对 set 目录的 `/` 分隔路径；set 下每个文件恰好登记一行。根目录的 `MANIFEST.tsv` 与 `NOTICE` 不登记。
- `origin`：必须等于类别目录名（`generated`、`handwritten`、`kicad-frozen` 或 `vendored`）。
- `license`：只允许 `MIT`、`BSD-2-Clause`、`BSD-3-Clause`、`CC0-1.0`、`CC-BY-3.0`、`CC-BY-4.0`。`CC-BY-*` 条目要求同 set 的 `NOTICE` 写出该路径及署名。
- `sha256`：文件内容的 SHA-256，64 位小写十六进制（如 `sha256sum <文件>`）。
- `generator`：例如 `fixture_codegen`、`kicad-cli 9.0.9`；手写样例填 `-`。
- `notes`：样例用途；用 f64 传参的生成物在这里注明（见下文 codegen）。

## 许可与来源（PITFALLS L1–L6）

- 只 vendor 白名单许可的样例。CC-BY-SA、GPL、CERN-OHL 以及未声明许可的样例一律不入库，只能登记到 `external/sources.tsv`，走 opt-in 下载（L1）。
- 例外：copperlens-corpus 外部语料是第二条通道，不登记到 `external/sources.tsv`。它只在 `external/copperlens-corpus/pin.tsv` 按 40 位 commit 固定，由 `scripts/fixtures/fetch-corpus.sh` 浅取到 gitignored 的 `external/.cache/_copperlens-corpus/<commit>/`，CI 的 `corpus` 作业默认拉取；板文件与 render 产物不入库，也不作为 CI 缓存或 artifact 上传。许可证据不在本仓库登记，以该 commit 下语料仓的 `boards/<id>/meta.toml`（`license`、`license_url`、`license_evidence`、`attribution`）、`boards/<id>/LICENSE` 与需要时的 `NOTICE` 为准，版本对则以 `pairs/<id>/meta.toml`（`license`、`license_evidence`、`attribution` 在顶层，`license_url` 在 `[old]` / `[new]`）、`pairs/<id>/LICENSE` 与需要时的 `NOTICE` 为准；许可白名单与核对由语料仓 `manifest.toml` 的 `[policy]` 与 `python3 runner/corpus_runner.py verify` 负责，本仓库的测试不检查许可。
- 禁止提交客户文件。
- 手写样例按语义重写，不逐字复制 Ucamco 规范中的示例；规范 PDF 不入库（L4）。
- gerbv 只作为外部可执行 oracle 运行，不复制它的测试文件或代码（L3）。
- 公开样例只有在逐个追溯到上游许可之后才能 vendor（L2）。

## PII 规则（PITFALLS J5 / L5）

`fixture_policy` 对 set 内的全部文件（含 `MANIFEST.tsv` 与 `NOTICE`）做字节级扫描，命中下列任一项即失败：

- 邮箱（`[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}`）；
- `TJ.B_Owner`、`C:/Users/`、`C:\Users\`、`/home/`、`/Users/`、`Layout Name:`；
- `CreationDate` 之后的值不是冻结值 `2000-01-01T00:00:00+00:00`。

## 门禁

```sh
cargo test -p copperlens --test fixture_policy --locked
```

检查全部 set：文件逐一登记、sha256 一致、许可在白名单内、PII 扫描通过，`fixtures/` 下没有 set 之外的文件。
随 `cargo test` 在三平台 CI 运行。

设置 `COPPERLENS_FIXTURE_SETS=<set>[,<set>…]`（相对 `fixtures/`，如 `handwritten/negative`）时只检查列出的 set，
扫描器单元测试照常运行；列出的 set 不存在即失败。并行任务只检查自己的 set：

```sh
COPPERLENS_FIXTURE_SETS=handwritten/negative cargo test -p copperlens --test fixture_policy --locked
```

## codegen 与 BLESS

`fixture_codegen.rs` 生成 `generated/{gerber,excellon,packages}` 的全部文件和 `MANIFEST.tsv`：

- Gerber 用 gerber-types 0.7（dev-dependency）构建命令再序列化；Excellon 与 gbrjob 用测试内的字符串模板。
- 坐标以整数 nm 计算，不用 f64 计算坐标。gerber-types 的 aperture、宏与 SR 参数只能传 f64，因此只传打印结果与十进制字面量完全一致的值，并在 `notes` 中注明。
- gerber-types 0.7 把 `ApertureBlock::Open` 写成 `%AB<n>*%`（缺 `D`），`block-aperture.gbr` 的开块行改用字符串模板 `%ABD100*%`。
- zip 条目按名称排序，Deflated 压缩，时间戳固定为 1980-01-01 00:00:00，权限 0644。

不带 BLESS 运行时逐字节比较磁盘与生成结果，并要求这 3 个 set 下没有多余文件。修改生成代码后重新生成：

```sh
COPPERLENS_BLESS=1 cargo test -p copperlens --test fixture_codegen --locked
cargo test -p copperlens --test fixture_codegen --locked
```

然后检查 `git diff`。zip 字节依赖 zip / flate2 的版本，依赖升级后漂移检查会失败，需要 BLESS 并复核。

### 下游依赖的样例特征

下面这些特征由 `sample_features` 测试固定，TASK-009 / TASK-014 的断言和 TASK-014 / TASK-015 / TASK-016 的 golden 都依赖它们。修改时必须同步更新引用方，并重新 BLESS 对应的 golden：

- `packages/kicad-style/board-Edge_Cuts.gbr`：`%TF.FileFunction,Profile,NP*%`，闭合的 100 × 80 mm 矩形外形（首个 D02 点等于最后一个 D01 终点）；
- `packages/kicad-style/board-PTH.drl`：M48 头中定义 `T01C…`，体内有 `T01` 选刀与钻孔；
- `packages/altium-style/board.TXT`：头部有 `METRIC,LZ` 与 `;FILE_FORMAT=4:4`；
- `packages/eagle-style/`：没有含 `FileFunction,Profile` 的文件（无板框层），Gerber 语法的 `board.gbrjob` 不含 `Size`；
- 三个 zip 的条目数：kicad-style 9 个、altium-style 8 个、eagle-style 6 个，条目名与目录中的文件名相同。

`handwritten/negative/` 下 4 个 Gerber 负例都在缺陷之前声明 `%TF.FileFunction,Copper,L1,Top*%`，让层识别落在铜层上。

## 冻结 kicad-cli 导出

只导出为本仓库编写的 MIT 设计。脚本固定使用 kicad-cli 9.0.9，版本不符时直接退出：

```sh
scripts/fixtures/freeze-kicad-export.sh path/to/board.kicad_pcb fixtures/kicad-frozen/<set>
COPPERLENS_FIXTURE_SETS=kicad-frozen/<set> cargo test -p copperlens --test fixture_policy --locked
```

- kicad-cli 不在 `PATH` 中时，用 `KICAD_CLI` 指定可执行文件路径。
- 输出目录必须不存在或为空。
- 导出参数写死在脚本中，执行前再按 `kicad-cli pcb export gerbers|drill --help` 核对一遍。
- `TF.CreationDate`、G04 与 `; DRILL` 头注释中的日期、gbrjob 的 `"CreationDate"` 都统一替换为 `2000-01-01T00:00:00+00:00`；归一化后仍有时间戳残留时脚本失败。
- 脚本生成的 `MANIFEST.tsv` 为 `origin = kicad-frozen`、`license = MIT`、`generator = kicad-cli 9.0.9`。
- 提交前检查导出物中的项目名等元数据，不得含 PII。

`--self-test` 用内嵌样本和 kicad-cli 替身检查归一化、残留检查、MANIFEST 生成和完整流程，不需要安装 KiCad：

```sh
bash scripts/fixtures/freeze-kicad-export.sh --self-test
```

升级 KiCad 时，先改脚本中的 `KICAD_CLI_VERSION`，按新版本的 `--help` 核对参数，再重新冻结全部 `kicad-frozen` set。

## copyleft 外部语料（opt-in）

1. 在 `external/sources.tsv` 登记一行：`name<TAB>url<TAB>sha256<TAB>spdx<TAB>license_url`。
   - `name` 只含 `[A-Za-z0-9._-]`，以字母或数字开头；
   - `url` 与 `license_url` 只接受 `https://` 或 `file://`。
2. 下载并校验：

   ```sh
   scripts/fixtures/fetch-external.sh [--sources <tsv>] [--dest <dir>]
   ```

   默认下载到 `external/.cache/<name>`，SHA-256 不符时删除下载并以非 0 退出。许可文本保存为 `<name>.LICENSE`。
3. 运行 opt-in 测试：

   ```sh
   cargo test -p copperlens --features external-corpus --test external_corpus --locked
   ```

   测试对每个文件校验 SHA-256 与 LICENSE，再运行 `copperlens inspect <file> --json`。要求退出码为 0 或 1（101 = panic），且 stdout 是合法 JSON。登记为空或缓存缺文件时失败。

默认 CI 不运行下载脚本和这个测试目标。

## copperlens-corpus 外部语料验证（CI 阻断）

[copperlens-corpus](https://github.com/tqsJohn/copperlens-corpus) 提供 40 块开源板（KiCad / Altium / Allegro / EasyEDA / Eagle / DipTrace / DesignSpark / CircuitMaker / Siemens PADS）、3 组新旧版本对（`pairs/<id>/` 的 `old.zip` 与 `new.zip`）与独立推导的真值事实（`truth.toml`：单板 schema 2，版本对 schema 1）。板文件不入库，只按固定 commit 拉到缓存。

1. pin：`external/copperlens-corpus/pin.tsv`，表头 `url<TAB>commit`，恰好一行；`url` 只接受 `https://`，`commit` 为 40 位小写十六进制。拉取脚本与测试都只从这里读 pin。
2. 拉取：

   ```sh
   bash scripts/fixtures/fetch-corpus.sh [--pin <tsv>] [--dest <dir>]
   ```

   默认检出到 `external/.cache/_copperlens-corpus/<commit>/`（git 按 commit 浅取）。缓存已在该 commit 且工作树干净时直接退出、不联网；缓存脏或 commit 不符时删除重取。
3. 运行（release 二进制）：

   ```sh
   cargo test --release -p copperlens --features corpus-validation --test corpus_validation --locked -- --nocapture
   ```

   - L0：缓存 `.git/HEAD` 等于 pin，且缓存工作树干净（`git status --porcelain --untracked-files=all` 无输出，含未跟踪文件；与拉取脚本判断缓存命中的条件相同），否则提示先运行 `scripts/fixtures/fetch-corpus.sh` 重取；`manifest.toml` 的 `[facts]`、`[pair_facts]` 分别与测试内 `FACTS`、`PAIR_FACTS` 映射表双向一致且 unit 相同；`[[boards]]` 与 `[[pairs]]` 都非空，id 不重名；`truth.toml` 严格解析（单板 schema 2，版本对 schema 1）；`board.zip` 的 SHA-256 等于 `meta.toml` 的 `board_zip_sha256`，`old.zip`、`new.zip` 的 SHA-256 等于 `[old]`、`[new]` 的 `zip_sha256`。L0 失败不可豁免。
   - L1：每块板 inspect / measure / audit（`--profile jlcpcb`）/ render（`--out render.png --dpi 600`）各运行 3 次（`RAYON_NUM_THREADS` 依次为 1 / 4 / 16；单次超时 300 s，某次超时后不再重复该命令，记为不可豁免的 `l1:<cmd>:timeout`），要求退出码 0、stdout 为 `ok: true` 的 JSON 且 3 次逐字节一致；render 每次写出 PNG，3 次一致且等于 `data.sha256`；inspect 的 `status` 为 `ok`、`data.files` 非空且无未识别文件、`copper_layer_count` ≥ 1。measure / audit / render 的 `status` 与耗时只作度量（`CORPUS-METRIC` 行）。
     每组版本对运行 `diff --old old.zip --new new.zip` 与两版各自的 inspect，同样各 3 次、同样判定；`diff` 的 `status` 只作度量。两版 inspect 的同名检查合并为一项 `l1:inspect:<code>`：任一版失败即失败，消息用 `old: ` / `new: ` 注明是哪一版；两版都通过才算通过。
   - L2：truth 事实按 `FACTS`、`PAIR_FACTS` 映射取自上述命令的第 1 次输出；无容差时整数精确相等，有容差时 `|actual - expect| <= max(abs_tol, rel_tol * |expect|)`。取不到值即该事实失败，不当作 0。measure 与版本对事实的取值：
     - `copper_area_*`、`min_spacing_*`、`min_line_width_*`：先在 inspect `data.layers` 中定层，再按 `path` 取 measure 的同一层；`top` / `bottom` 按 `role`，`inner<N>` 为 `copper_index` 等于 N+1 的内层（measure 的层按文件名排序，不能按顺序取）。面积由 mm² 换算为 um²，不是 1 um² 的整数倍时按类型错误处理。
     - `total_slots`：取 inspect 的 `holes.g85_slots`。manifest 只计 G85 槽；inspect 的 `holes.total_slots` 另含路由槽（`routed_slots`）。
     - `min_annular_ring`：取 `plated` 与 `unknown_plating`（未声明镀铜按镀铜计）中较小的一个；`not_applicable` 的一类忽略，任一类为 null 即无值。manifest 规定盲埋孔只计其贯穿的铜层，measure 不区分钻孔的层跨度：带盲埋孔的 `allegro-beaglev-ahead` 与 `allegro-beagley-ai` 目前因钻孔格式未声明而无值（已登记），格式确定后可能出现口径差异。
     - `drill_hits_unchanged`：diff 各钻孔池 `unchanged` 之和；`drill_hits_removed` / `drill_hits_added`：旧版 / 新版各钻孔层 `total − unchanged` 之和。要求两版 inspect 的 `counts_trusted` 为 true、没有槽孔，钻孔层没有 `blocked`，且各层 `total` 之和等于 inspect 的 `total_hits`，否则无值。
       这三项以 diff 的判定为准，与 manifest 的定义（孔位、孔径相差 1 um 以内即 unchanged，不比较镀铜）不完全一致，主要有两处不同：同位同径但镀铜标注（或功能、属性）变化的孔，diff 记为 modified，不计入 unchanged，而同时计入 removed 与 added；diff 的匹配容差取自坐标打印精度，可以大于 1 um（`kicad-kvm-opto-harness` 的 NPTH 池为 55001 nm），移动量在此以内的孔仍计为 unchanged。现有 3 组版本对的取值不受影响；以后的版本对若含这类孔，会取到与真值不符的值而误报 `CORPUS-FAIL`（ISS-20261222-017），可按下文以 `value=<v>` 登记。
     - `copper_xor_area_*`：diff 中该层唯一一对已配对铜层的 XOR 面积，换算同上。
     - `outline_width_delta` / `outline_height_delta`：两版 inspect 板框尺寸之差（new − old，可为负），两版板框都必须来自 Profile 层。
     - 值带 `uncertain: true` 时只在 `CORPUS-FACT` 行标出 `uncertain=true`，不影响判定。
   - 输出行：L0 通过后先输出一行 `CORPUS-PIN`（pin commit、板数、版本对数、事实数、known-defects 行数）；每块板每条命令一行 `CORPUS-METRIC`（status 与耗时，只作度量；版本对的命令名为 `diff`、`inspect-old`、`inspect-new`）；每条事实一行 `CORPUS-FACT`；阻断项 `CORPUS-FAIL`（可登记的失败行末为 `| observed: <指纹>`）、`CORPUS-XPASS`；已登记且指纹相等的失败 `CORPUS-XFAIL`（行末 `| actual: ` 后是本次实际原因）；每块板一行 `CORPUS-BOARD`，每组版本对一行 `CORPUS-PAIR`；末尾一行 `CORPUS-SUMMARY`。`CORPUS-BOARD`、`CORPUS-PAIR` 与 `CORPUS-SUMMARY` 中的 `pass` 只计事实，`xfail`、`xpass`、`failures` 同时计入 L1 检查与事实。
4. 已知缺陷：`external/copperlens-corpus/known-defects.tsv`，表头 `board<TAB>check<TAB>issue<TAB>reason<TAB>observed`，只用 LF，5 个字段非空，`board` 列可写板 id 或版本对 id，`issue` 为 `ISS-YYYYMMDD-NNN`，`observed` 为该项失败的指纹（首尾无空白，中间不连续出现空白）。
   - 只能登记 `fact:<name>`、`l1:inspect:blocked`、`l1:inspect:unrecognized_file`、`l1:inspect:no_copper`、`l1:inspect:no_files`、`l1:render:image_sha_mismatch`；超时、panic、退出码非 0、JSON 非法、`ok` 不为 true、多次输出不一致、缺 PNG 都不能豁免。
   - `observed` 与本次失败的指纹逐字节比较：相等记为 xfail（`CORPUS-XFAIL`，不失败）；不等记为 `CORPUS-FAIL`，消息同时给出登记的与本次的指纹。值变了、无值变成错值、无值的原因或诊断 code 变了都是不等，须查明原因后再改行。指纹写法：
     - 事实取到值但与真值不符：`value=<v>`，`<v>` 为 JSON 值（面积为换算后的 um² 整数），不含真值、容差与 `uncertain`。
     - 事实取不到值（字段缺失、null、`not_applicable`、前置条件不符，或取值时类型不符）：原因原文，例如 `guard /data/board/outline/source missing`。取值处为 null（`blocked (null)`）时，不论哪个事实，末尾都附阻断它的诊断 code：`affected_outputs` 匹配该输出的诊断（铜层数另看 `role` 未定的层，板框差另看 Profile 层的几何与图元）与其消息以 `see <id>` 引用的诊断，去重升序，例如 `blocked (null) /data/annular_ring [excellon_format_undeclared measure_annular_drill_format_blocked]`。其他原因不附 code。同一 code 出现在新的位置时指纹不变。
     - L1 检查：失败消息原文，例如 `status is "blocked" [layer_outline_missing]`；版本对的消息带 `old: ` / `new: `，失败的版本变化也是不等。
   - 登记行由测试输出生成：先让文件只留表头运行一次测试，取每条 `CORPUS-FAIL <board> <check> …` 行末 `| observed: ` 之后的文本作 `observed` 列（测试失败时这些行会在断言消息里再出现一次，须去重），逐条归因后填 `issue` 与 `reason`。行末没有 `| observed: ` 的失败（不可豁免的 L1、`<cmd>_unavailable`、`unevaluated`）不能登记。
   - 登记项通过记为 xpass（`CORPUS-XPASS`，测试失败，须删除该行）；登记的板、版本对或事实已不在语料中时测试失败。
   - 某条命令出现不可豁免的 L1 失败时，该命令的可登记检查不再判定，其输出也不供 L2 使用：依赖它的事实（不论是否登记）记为 `CORPUS-FAIL <board> fact:<name> <cmd>_unavailable`；该板已登记、却因此未判定的行记为 `CORPUS-FAIL <board> <check> unevaluated: known-defects.tsv:<行号> could not be checked`。两者都阻断、不算 xfail，登记 known-defects 不能让这类失败不阻断。
   - `external/` 不在 `fixture_policy` 的 PII 扫描范围内，`reason` 列只写检查与现象，不写个人信息；`observed` 列同样会打印到 CI 日志，登记前须确认其中的文件名与原因不含个人信息。

CI 的 `corpus` 作业（ubuntu-latest，每份上限 45 分钟）依次运行拉取和上面的测试，用 `COPPERLENS_CORPUS_SHARD=<k>/<n>` 分成 n 份并行：板与版本对按语料顺序轮流分配，每份都对整个语料做 L0，`CORPUS-PIN` 与 `CORPUS-SUMMARY` 的板数、版本对数、事实数只计本份；未设置该变量即运行全部。不缓存、不上传语料或 render 产物。带 `corpus-validation` feature 的 clippy 在 `fmt-clippy` 作业运行，不需要语料。
