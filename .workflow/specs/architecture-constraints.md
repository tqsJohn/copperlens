---
title: "Architecture Constraints"
readMode: required
priority: high
category: arch
keywords:
  - architecture
  - module
  - layer
  - boundary
  - dependency
  - structure
---

# Architecture Constraints

## Module Structure

## Layer Boundaries

## Dependency Rules

## Technology Constraints

## Entries

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-16" sid="S-20261216-c89f6e9959d8e06e" title="i_overlay 布尔的绝对延迟预算：单层 1e6 输入边、单线程 release 构建，在 GitHub Actions ubuntu-latest 标准 runner 上 ≤ 5 s（5000 ms）。S-A 的 D3 判定、S-B " sourceRef="session:20261216-core-parse-measure:KDC-c89f6e9959d8e06e">

### i_overlay 布尔的绝对延迟预算：单层 1e6 输入边、单线程 release 构建，在 GitHub Actions ubuntu-latest 标准 runner 上 ≤ 5 s（5000 ms）。S-A 的 D3 判定、S-B 

i_overlay 布尔的绝对延迟预算：单层 1e6 输入边、单线程 release 构建，在 GitHub Actions ubuntu-latest 标准 runner 上 ≤ 5 s（5000 ms）。S-A 的 D3 判定、S-B 的多线程开启门槛（单线程超预算且 4 线程加速 ≥1.5×）、S-C 的 overflow-checks 开销判断都以此为准

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-16" sid="S-20261216-1a3e656a4cf54f7f" title="D4：上传包只有 Excellon、没有 Gerber 可作几何印证时，沿用有 Gerber 时的规则。没有标准声明（M48 头 / X2 / XNC 属性）也没有白名单生成器注释时，chosen=null，单位 / 零省略 / 位数相关字" sourceRef="session:20261216-core-parse-measure:KDC-1a3e656a4cf54f7f">

### D4：上传包只有 Excellon、没有 Gerber 可作几何印证时，沿用有 Gerber 时的规则。没有标准声明（M48 头 / X2 / XNC 属性）也没有白名单生成器注释时，chosen=null，单位 / 零省略 / 位数相关字

D4：上传包只有 Excellon、没有 Gerber 可作几何印证时，沿用有 Gerber 时的规则。没有标准声明（M48 头 / X2 / XNC 属性）也没有白名单生成器注释时，chosen=null，单位 / 零省略 / 位数相关字段为 Blocked，附排序候选与消歧参数；缺少几何印证只降低 confidence，不允许其他证据填 chosen（关闭 ISS-20261216-001）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-16" sid="S-20261216-629ebf38561020fb" title="measure 的 uncertain 判定（D5-4）对铜面积只适用“区间跨 0”一条；lower &lt; 1 µm 和测得值 ≤ 2·D 两条是长度量纲，只用于线宽 / 线距 / 环宽" sourceRef="session:20261216-core-parse-measure:KDC-629ebf38561020fb">

### measure 的 uncertain 判定（D5-4）对铜面积只适用“区间跨 0”一条；lower < 1 µm 和测得值 ≤ 2·D 两条是长度量纲，只用于线宽 / 线距 / 环宽

measure 的 uncertain 判定（D5-4）对铜面积只适用“区间跨 0”一条；lower < 1 µm 和测得值 ≤ 2·D 两条是长度量纲，只用于线宽 / 线距 / 环宽

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-16" sid="S-20261216-e9d8aa9596e13ada" title="spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 包括：S-A 的 BU" sourceRef="session:20261216-core-parse-measure:KDC-e9d8aa9596e13ada" status="deprecated" superseded-by="S-20261217-cb22cfd10edbf984">

### spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 包括：S-A 的 BU

spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 包括：S-A 的 BUDGET_MS、I64_1E6_P50_MS、D3_ENGINE、SCALE_S、E6、EPSILON_NM、REPAIR_ROUNDS_K_MAX、TRIG_RECOMMENDATION；S-D 的 AREA_BOUND_KIND、UNCERTAIN_D_FACTOR；S-B 的 D10_FUTURE；S-C 的 PRECHECK_BOUND、ABSOLUTE、OVERFLOW_CHECKS_SECOND_LINE、HANG_ISOLATION。依赖 spike 的任务按 key 读取并落实；出现 E6=flipped 或 D3_ENGINE=reevaluate 时先 plan --revise

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261216-143b3634a7c86bc2" title="copperlens-model 依赖 serde、serde_json（raw_value，用于把 area_mm2 作为原始数字文本输出）和 thiserror；不开启 serde_json 的 arbitrary_precision（" sourceRef="session:20261216-core-parse-measure:KDC-143b3634a7c86bc2">

### copperlens-model 依赖 serde、serde_json（raw_value，用于把 area_mm2 作为原始数字文本输出）和 thiserror；不开启 serde_json 的 arbitrary_precision（

copperlens-model 依赖 serde、serde_json（raw_value，用于把 area_mm2 作为原始数字文本输出）和 thiserror；不开启 serde_json 的 arbitrary_precision（它是全局特性）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261217-1fd9dbb5c4f3dd2b" title="copperlens-geom 与 copperlens-engine 的非 render 模块禁止浮点运算：geom lib.rs 用 #![deny(clippy::float_arithmetic)]，engine 在非 render" sourceRef="session:20261216-core-parse-measure:KDC-1fd9dbb5c4f3dd2b">

### copperlens-geom 与 copperlens-engine 的非 render 模块禁止浮点运算：geom lib.rs 用 #![deny(clippy::float_arithmetic)]，engine 在非 render

copperlens-geom 与 copperlens-engine 的非 render 模块禁止浮点运算：geom lib.rs 用 #![deny(clippy::float_arithmetic)]，engine 在非 render 模块声明上加 #[deny(clippy::float_arithmetic)]，不允许 allow 豁免；CI 的 f32 / f64 grep 覆盖 model、formats、geom 与 engine（排除 render）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261217-20c439df29cae4aa" title="spike 的 ## Measurements 段实测值只有在 current-plan 的 spike_gates[].measurement_lines 中显式登记（写明 key、消费任务与取值规则），并有代码 `// spike:` " sourceRef="session:20261216-core-parse-measure:KDC-20c439df29cae4aa">

### spike 的 ## Measurements 段实测值只有在 current-plan 的 spike_gates[].measurement_lines 中显式登记（写明 key、消费任务与取值规则），并有代码 `// spike:` 

spike 的 ## Measurements 段实测值只有在 current-plan 的 spike_gates[].measurement_lines 中显式登记（写明 key、消费任务与取值规则），并有代码 `// spike:` 记录行与文档逐字一致的测试时，才可被代码消费；未登记的 Measurements 值仍视为原始数据，不得当作 spike 结论使用

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261216-2731d3ad7a7f958f" title="F-TRIG：确定性三角运算采用 Q62 定点整数 CORDIC（八分圆对称化到 [0°, 45°]、64 次迭代、乘 CORDIC_GAIN_Q62，溢出返回 None），由 L3 展开任务实现，并用属性测试约束 |c²+s²−1| 的界" sourceRef="session:20261216-core-parse-measure:KDC-2731d3ad7a7f958f">

### F-TRIG：确定性三角运算采用 Q62 定点整数 CORDIC（八分圆对称化到 [0°, 45°]、64 次迭代、乘 CORDIC_GAIN_Q62，溢出返回 None），由 L3 展开任务实现，并用属性测试约束 |c²+s²−1| 的界

F-TRIG：确定性三角运算采用 Q62 定点整数 CORDIC（八分圆对称化到 [0°, 45°]、64 次迭代、乘 CORDIC_GAIN_Q62，溢出返回 None），由 L3 展开任务实现，并用属性测试约束 |c²+s²−1| 的界；S-A 的 TRIG_RECOMMENDATION 只作参考

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261218-27f8eb3a0f632ca3" title="面积证书的工作量安全网（按实际环绕访问 / 叶检查 / 候选命中计数）超限时，copper_area 为 Blocked 并发 measure_work_budget_exceeded；不采用『证书超限降级为 empirical』，以遵守 " sourceRef="session:20261216-core-parse-measure:KDC-27f8eb3a0f632ca3">

### 面积证书的工作量安全网（按实际环绕访问 / 叶检查 / 候选命中计数）超限时，copper_area 为 Blocked 并发 measure_work_budget_exceeded；不采用『证书超限降级为 empirical』，以遵守 

面积证书的工作量安全网（按实际环绕访问 / 叶检查 / 候选命中计数）超限时，copper_area 为 Blocked 并发 measure_work_budget_exceeded；不采用『证书超限降级为 empirical』，以遵守 certified 不因规模降级的锁定约束

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261217-3f9ae979c1e24723" title="Gerber 中被 parse_word 拒绝的 word，只要字节中含 X/Y/I/J/D/G（不分大小写），就按 gerber_operation_malformed（Error）处理：当前点置为 Opaque，整层几何阻断。带坐标或 " sourceRef="session:20261216-core-parse-measure:KDC-3f9ae979c1e24723">

### Gerber 中被 parse_word 拒绝的 word，只要字节中含 X/Y/I/J/D/G（不分大小写），就按 gerber_operation_malformed（Error）处理：当前点置为 Opaque，整层几何阻断。带坐标或 

Gerber 中被 parse_word 拒绝的 word，只要字节中含 X/Y/I/J/D/G（不分大小写），就按 gerber_operation_malformed（Error）处理：当前点置为 Opaque，整层几何阻断。带坐标或 D 码的未知 G 码、D04–D09 同样处理。不带坐标 / D 码的单独未知 G 码仍为 Warning。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261217-4f7674e0a6dabd09" title="资源预算在分配前按存储对象权重计费（图元 1 + 顶点 / 段 / 部件数，Group 按每次 flash × parts 计），每条命令只用一个包级 WorkMeter（PACKAGE_WEIGHT_MAX = 16_000_000），计" sourceRef="session:20261216-core-parse-measure:KDC-4f7674e0a6dabd09">

### 资源预算在分配前按存储对象权重计费（图元 1 + 顶点 / 段 / 部件数，Group 按每次 flash × parts 计），每条命令只用一个包级 WorkMeter（PACKAGE_WEIGHT_MAX = 16_000_000），计

资源预算在分配前按存储对象权重计费（图元 1 + 顶点 / 段 / 部件数，Group 按每次 flash × parts 计），每条命令只用一个包级 WorkMeter（PACKAGE_WEIGHT_MAX = 16_000_000），计费顺序就是命令自身的遍历顺序，释放后不退还。预算耗尽时对应输出为 Blocked 并出诊断，不得改为按规模降级。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261217-57762cd78f0115e6" title="诊断数量分层封顶：每个 (path, code) 最多 100 条，之后输出一条带抑制计数的汇总诊断；MCP 工具结果超过 16 MiB 时返回 resource_limit 错误" sourceRef="session:20261216-core-parse-measure:KDC-57762cd78f0115e6">

### 诊断数量分层封顶：每个 (path, code) 最多 100 条，之后输出一条带抑制计数的汇总诊断；MCP 工具结果超过 16 MiB 时返回 resource_limit 错误

诊断数量分层封顶：每个 (path, code) 最多 100 条，之后输出一条带抑制计数的汇总诊断；MCP 工具结果超过 16 MiB 时返回 resource_limit 错误

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-69b4b3b05148315a" title="宏求值预算按实际变换成本计费，在求值之前计入，求值成功和失败都要计费。旋转（LR 或原语旋转）不是 90° 整数倍时，必须按 MACRO_ROTATED_POINT_WEIGHT 单独计价。" sourceRef="session:20261216-core-parse-measure:KDC-69b4b3b05148315a">

### 宏求值预算按实际变换成本计费，在求值之前计入，求值成功和失败都要计费。旋转（LR 或原语旋转）不是 90° 整数倍时，必须按 MACRO_ROTATED_POINT_WEIGHT 单独计价。

宏求值预算按实际变换成本计费，在求值之前计入，求值成功和失败都要计费。旋转（LR 或原语旋转）不是 90° 整数倍时，必须按 MACRO_ROTATED_POINT_WEIGHT 单独计价。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-717c20ce6885f5e5" title="measure / render 资源预算的计量单位必须覆盖受保护阶段的真实成本增长项（布尔合成的输入边、扫描分段与交点，面积证书的环绕访问，栅格化的像素窗口 × 部件数，PDF 的展平路径点数），并同时用对抗语料（必须在分配前或在有界时间" sourceRef="session:20261216-core-parse-measure:KDC-717c20ce6885f5e5">

### measure / render 资源预算的计量单位必须覆盖受保护阶段的真实成本增长项（布尔合成的输入边、扫描分段与交点，面积证书的环绕访问，栅格化的像素窗口 × 部件数，PDF 的展平路径点数），并同时用对抗语料（必须在分配前或在有界时间

measure / render 资源预算的计量单位必须覆盖受保护阶段的真实成本增长项（布尔合成的输入边、扫描分段与交点，面积证书的环绕访问，栅格化的像素窗口 × 部件数，PDF 的展平路径点数），并同时用对抗语料（必须在分配前或在有界时间内被阻断）与真实高密度语料（必须放行且 bound_kind / uncertain 不变）标定；只按图元数或展平顶点数计费、或只调常量，都不算修复

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261217-898da8d8acb6c640" title="release profile 中，热点包（rstar、copperlens-engine、copperlens-geom）的 opt-level = 3 必须同时作用于 bin 包 copperlens（[profile.release." sourceRef="session:20261216-core-parse-measure:KDC-898da8d8acb6c640">

### release profile 中，热点包（rstar、copperlens-engine、copperlens-geom）的 opt-level = 3 必须同时作用于 bin 包 copperlens（[profile.release.

release profile 中，热点包（rstar、copperlens-engine、copperlens-geom）的 opt-level = 3 必须同时作用于 bin 包 copperlens（[profile.release.package.copperlens] opt-level = 3）。原因是 lto = "fat" 时最终 LTO 优化按 bin 包的 opt-level 执行；其余包保持 opt-level = "z"，lto / codegen-units 不变。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261217-8dd629a5720b2940" title="镀铜或镀铜未知的孔，其 tool 直径为 Blocked 或缺失时，annular_ring 为 Blocked（null），并发 measure_annular_tool_diameter_blocked 诊断，message 引用上游诊" sourceRef="session:20261216-core-parse-measure:KDC-8dd629a5720b2940">

### 镀铜或镀铜未知的孔，其 tool 直径为 Blocked 或缺失时，annular_ring 为 Blocked（null），并发 measure_annular_tool_diameter_blocked 诊断，message 引用上游诊

镀铜或镀铜未知的孔，其 tool 直径为 Blocked 或缺失时，annular_ring 为 Blocked（null），并发 measure_annular_tool_diameter_blocked 诊断，message 引用上游诊断 id；不得跳过该孔后用其余孔的最小值输出 proven 结果

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-a0be906887f887f5" title="资源预算类修复的回归测试在测试内生成对抗输入，不依赖临时目录中的文件；release 对抗复现命令一律带 timeout 与 prlimit --as，时间 / 内存判定用 /usr/bin/time -f '%e %M' 加 awk 自动" sourceRef="session:20261216-core-parse-measure:KDC-a0be906887f887f5">

### 资源预算类修复的回归测试在测试内生成对抗输入，不依赖临时目录中的文件；release 对抗复现命令一律带 timeout 与 prlimit --as，时间 / 内存判定用 /usr/bin/time -f '%e %M' 加 awk 自动

资源预算类修复的回归测试在测试内生成对抗输入，不依赖临时目录中的文件；release 对抗复现命令一律带 timeout 与 prlimit --as，时间 / 内存判定用 /usr/bin/time -f '%e %M' 加 awk 自动比较；perf 对比的基线二进制只从基线提交的独立 git worktree（独立 CARGO_TARGET_DIR）构建

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261217-afd33d606aa88d37" title="measure 输出三态：Known 输出原值；NotApplicable 输出 {&quot;not_applicable&quot;: &quot;&lt;reason&gt;&quot;}，reason ∈ no_round_draws | fewer_than_two_islands" sourceRef="session:20261216-core-parse-measure:KDC-afd33d606aa88d37">

### measure 输出三态：Known 输出原值；NotApplicable 输出 {"not_applicable": "<reason>"}，reason ∈ no_round_draws | fewer_than_two_islands

measure 输出三态：Known 输出原值；NotApplicable 输出 {"not_applicable": "<reason>"}，reason ∈ no_round_draws | fewer_than_two_islands | no_measured_holes；只有 Blocked 输出 null，并由诊断的 affected_outputs 列出受影响字段。新增 measure 字段必须沿用 MeasureValue，不得把“不适用”编码为 null。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-b6102dff021c2fe7" title="诊断消息中逐项列举、且项数随输入增长的列表，必须以 DIAG_OUTPUTS_LISTED_MAX 为上限并注明省略数量，不得另设上限数值。" sourceRef="session:20261216-core-parse-measure:KDC-b6102dff021c2fe7">

### 诊断消息中逐项列举、且项数随输入增长的列表，必须以 DIAG_OUTPUTS_LISTED_MAX 为上限并注明省略数量，不得另设上限数值。

诊断消息中逐项列举、且项数随输入增长的列表，必须以 DIAG_OUTPUTS_LISTED_MAX 为上限并注明省略数量，不得另设上限数值。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-c536e86e9d8466cf" title="拟合 measure 成本模型的权重时，必须使用模型计价时实际用到的回归量（例如证书项用 E + X_cert），不能用 output_vertices 等近似量代替。" sourceRef="session:20261216-core-parse-measure:KDC-c536e86e9d8466cf">

### 拟合 measure 成本模型的权重时，必须使用模型计价时实际用到的回归量（例如证书项用 E + X_cert），不能用 output_vertices 等近似量代替。

拟合 measure 成本模型的权重时，必须使用模型计价时实际用到的回归量（例如证书项用 E + X_cert），不能用 output_vertices 等近似量代替。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261217-d591015e392cc59e" title="layer_role_conflict 诊断只在决定层的来源满足 Source::is_format_declaration() 时才填 chosen，即 standard_header、x2_attribute、x2_comment、xn" sourceRef="session:20261216-core-parse-measure:KDC-d591015e392cc59e">

### layer_role_conflict 诊断只在决定层的来源满足 Source::is_format_declaration() 时才填 chosen，即 standard_header、x2_attribute、x2_comment、xn

layer_role_conflict 诊断只在决定层的来源满足 Source::is_format_declaration() 时才填 chosen，即 standard_header、x2_attribute、x2_comment、xnc_attribute、generator_comment 和 user_override。由 gbrjob 或文件名规则决定时，chosen 为 null，candidates[0] 是采用值且 recommended=true，conflicted=true；role 仍为 Known，confidence 按来源层级给出。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261216-e2304e6c1c9d8c8a" title="flatten_tolerance_nm 的回显语义：measure 回显圆弧离散 ε（EPSILON_NM）；render 回显实际使用的 1/4 像素容差 25_400_000/(4·dpi) nm" sourceRef="session:20261216-core-parse-measure:KDC-e2304e6c1c9d8c8a">

### flatten_tolerance_nm 的回显语义：measure 回显圆弧离散 ε（EPSILON_NM）；render 回显实际使用的 1/4 像素容差 25_400_000/(4·dpi) nm

flatten_tolerance_nm 的回显语义：measure 回显圆弧离散 ε（EPSILON_NM）；render 回显实际使用的 1/4 像素容差 25_400_000/(4·dpi) nm

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-3be33ac7595bca9d" title="仓库脚本内嵌的 awk 程序必须兼容 BSD awk / mawk：同一全局标识符不得既作数组又作标量（gawk 容忍，macOS CI 失败）。为 gen-measure-cost.sh 新增 kind 时，先用 mawk 跑一遍全部 k" sourceRef="session:20261216-core-parse-measure:KDC-3be33ac7595bca9d">

### 仓库脚本内嵌的 awk 程序必须兼容 BSD awk / mawk：同一全局标识符不得既作数组又作标量（gawk 容忍，macOS CI 失败）。为 gen-measure-cost.sh 新增 kind 时，先用 mawk 跑一遍全部 k

仓库脚本内嵌的 awk 程序必须兼容 BSD awk / mawk：同一全局标识符不得既作数组又作标量（gawk 容忍，macOS CI 失败）。为 gen-measure-cost.sh 新增 kind 时，先用 mawk 跑一遍全部 kind，确认没有 stderr，并且 cost_corpus_matches_script 通过。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-90d7c48f03a3adfd" title="修改语料生成脚本时，必须对改前和改后各 kind 的代表参数输出做 sha256 比对，证明字节不变；只跑对拍测试不够，对拍只覆盖小规模参数。" sourceRef="session:20261216-core-parse-measure:KDC-90d7c48f03a3adfd">

### 修改语料生成脚本时，必须对改前和改后各 kind 的代表参数输出做 sha256 比对，证明字节不变；只跑对拍测试不够，对拍只覆盖小规模参数。

修改语料生成脚本时，必须对改前和改后各 kind 的代表参数输出做 sha256 比对，证明字节不变；只跑对拍测试不够，对拍只覆盖小规模参数。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-dddc4725db745a11" title="仓库内的 measure 标定 / 对抗语料生成器必须整数确定（awk 中不得用 sin / cos / sqrt，圆弧用整数有理参数化或固定整数表），并与 tests/measure_budget.rs 的 Rust 孪生逐字节对拍；re" sourceRef="session:20261216-core-parse-measure:KDC-dddc4725db745a11">

### 仓库内的 measure 标定 / 对抗语料生成器必须整数确定（awk 中不得用 sin / cos / sqrt，圆弧用整数有理参数化或固定整数表），并与 tests/measure_budget.rs 的 Rust 孪生逐字节对拍；re

仓库内的 measure 标定 / 对抗语料生成器必须整数确定（awk 中不得用 sin / cos / sqrt，圆弧用整数有理参数化或固定整数表），并与 tests/measure_budget.rs 的 Rust 孪生逐字节对拍；review 用的浮点生成器只作形态参考

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-18" sid="S-20261218-6facd3e47ad10522" title="放宽 measure 预算常量或修改成本模型时，现有对抗守护（scripts/ci/measure-adversarial.sh 各项与 measure_budget.rs 的对抗阻断测试）必须按原判据继续阻断；出现冲突时停在 checkp" sourceRef="session:20261216-core-parse-measure:KDC-6facd3e47ad10522">

### 放宽 measure 预算常量或修改成本模型时，现有对抗守护（scripts/ci/measure-adversarial.sh 各项与 measure_budget.rs 的对抗阻断测试）必须按原判据继续阻断；出现冲突时停在 checkp

放宽 measure 预算常量或修改成本模型时，现有对抗守护（scripts/ci/measure-adversarial.sh 各项与 measure_budget.rs 的对抗阻断测试）必须按原判据继续阻断；出现冲突时停在 checkpoint 交用户裁定，不得改守护判据来凑

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261218-a8c416a1af3fdee3" title="measure 包级预算按实际工作量结算（EC-1 = A）：单层准入只看单层预测上限，包级准入条件是已结算余量 &gt; 0，每层测完后按确定性实际计数结算。" sourceRef="session:20261216-core-parse-measure:KDC-a8c416a1af3fdee3">

### measure 包级预算按实际工作量结算（EC-1 = A）：单层准入只看单层预测上限，包级准入条件是已结算余量 > 0，每层测完后按确定性实际计数结算。

measure 包级预算按实际工作量结算（EC-1 = A）：单层准入只看单层预测上限，包级准入条件是已结算余量 > 0，每层测完后按确定性实际计数结算。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-18" sid="S-20261218-3e8ef5ce9fb12bea" title="MEASURE_PACKAGE_TICKS_MAX 按规则 max(60e9, ⌈5 × pkg6 单层结算 / 0.95⌉) 取 69e9；规则值 &gt; 90e9 时必须停下交用户裁定，不得直接上调。" sourceRef="session:20261216-core-parse-measure:KDC-3e8ef5ce9fb12bea" status="deprecated" superseded-by="S-20261218-31576662a3f9e400">

### MEASURE_PACKAGE_TICKS_MAX 按规则 max(60e9, ⌈5 × pkg6 单层结算 / 0.95⌉) 取 69e9；规则值 > 90e9 时必须停下交用户裁定，不得直接上调。

MEASURE_PACKAGE_TICKS_MAX 按规则 max(60e9, ⌈5 × pkg6 单层结算 / 0.95⌉) 取 69e9；规则值 > 90e9 时必须停下交用户裁定，不得直接上调。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,manual" date="2026-12-18" sid="S-20261218-31576662a3f9e400" title="measure 包级 tick 上限 P(n) = max(69e9, n × 14e9) 按参与测量的铜层数缩放；下限 &gt; 90e9 或每层配额 &gt; 单层时长目标时必须交用户裁定" sourceRef="session:20261218-companion-pkg-budget-scale:KDC-31576662a3f9e400" supersedes="S-20261218-3e8ef5ce9fb12bea">

### measure 包级 tick 上限 P(n) = max(69e9, n × 14e9) 按参与测量的铜层数缩放；下限 > 90e9 或每层配额 > 单层时长目标时必须交用户裁定

measure 包级 tick 上限按参与测量的铜层数缩放：P(n) = max(MEASURE_PACKAGE_TICKS_MAX = 69e9, n × MEASURE_PACKAGE_TICKS_PER_LAYER = 14e9)，n 为本命令参与测量的铜层数（selected_layers 个数）。69e9 = max(60e9, ⌈5S / 0.95⌉)、14e9 = ⌈S / 0.95⌉，均向上取 2 位有效数字，S 为 pkg6（6 × zig 28000 3000）单层结算 12,954,939,520；同密度 n 层包 (n − 1)·S < n × 14e9 恒成立，任意层数放行（ISS-20261218-017，用户裁定）。

重新标定时按同一规则重算两个常量：下限超过登记区间上端 90e9，或每层配额超过单层时长目标 MEASURE_LAYER_TICKS_MAX 时，必须停下交用户裁定，不得直接上调。scripts/ci/measure-package.sh 的 pkg6 / pkgp / pkg8 必须每层 certified。

放宽 measure 预算常量或修改成本模型时，现有对抗守护（scripts/ci/measure-adversarial.sh 各项与 measure_budget.rs 的对抗阻断测试）必须按原判据继续阻断；出现冲突时停在 checkpoint 交用户裁定，不得改守护判据来凑。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-0108db19a9710d95" title="acid_trap 的 ArcStroke 侧边必须登记为圆环特征（包围盒粗筛 + 圆环 [max(0, r_lo − ⌈w/2⌉), r_hi + ⌈w/2⌉] 整数精确判定），不得把侧边小半径作用到整个圆弧包围盒。" sourceRef="session:20261216-audit-annotate:KDC-0108db19a9710d95" status="deprecated" superseded-by="S-20261220-e661e29d507fd973">

### acid_trap 的 ArcStroke 侧边必须登记为圆环特征（包围盒粗筛 + 圆环 [max(0, r_lo − ⌈w/2⌉), r_hi + ⌈w/2⌉] 整数精确判定），不得把侧边小半径作用到整个圆弧包围盒。

acid_trap 的 ArcStroke 侧边必须登记为圆环特征（包围盒粗筛 + 圆环 [max(0, r_lo − ⌈w/2⌉), r_hi + ⌈w/2⌉] 整数精确判定），不得把侧边小半径作用到整个圆弧包围盒。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-038f540f65d4c41a" title="修改 audit 检查级输出结构（CheckEntry 字段增删）会同时改变 annotate golden（annotate 输出内嵌 audit data.checks）；在 annotate golden 零 diff 约束下只能改字" sourceRef="session:20261216-audit-annotate:KDC-038f540f65d4c41a">

### 修改 audit 检查级输出结构（CheckEntry 字段增删）会同时改变 annotate golden（annotate 输出内嵌 audit data.checks）；在 annotate golden 零 diff 约束下只能改字

修改 audit 检查级输出结构（CheckEntry 字段增删）会同时改变 annotate golden（annotate 输出内嵌 audit data.checks）；在 annotate golden 零 diff 约束下只能改字段取值语义，不能增删字段。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-06873823b195541c" title="audit 的距离 / 角度下限类检查，profile comparator 只接受 min_inclusive / min_exclusive；acid_trap 阈值 min_inclusive 时不超过 180deg、min_excl" sourceRef="session:20261216-audit-annotate:KDC-06873823b195541c">

### audit 的距离 / 角度下限类检查，profile comparator 只接受 min_inclusive / min_exclusive；acid_trap 阈值 min_inclusive 时不超过 180deg、min_excl

audit 的距离 / 角度下限类检查，profile comparator 只接受 min_inclusive / min_exclusive；acid_trap 阈值 min_inclusive 时不超过 180deg、min_exclusive 时小于 180deg；其他取值报 invalid_args 并附 JSON 指针。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-0a7bd3069c82709a" title="修复任务的 golden 只允许 bless 该任务 golden_whitelist 内的 case（COPPERLENS_BLESS=1 加 COPPERLENS_GOLDEN_FILTER=&lt;case 前缀&gt;），bless 后用 gi" sourceRef="session:20261216-audit-annotate:KDC-0a7bd3069c82709a">

### 修复任务的 golden 只允许 bless 该任务 golden_whitelist 内的 case（COPPERLENS_BLESS=1 加 COPPERLENS_GOLDEN_FILTER=<case 前缀>），bless 后用 gi

修复任务的 golden 只允许 bless 该任务 golden_whitelist 内的 case（COPPERLENS_BLESS=1 加 COPPERLENS_GOLDEN_FILTER=<case 前缀>），bless 后用 git diff --name-status 核对只新增 / 修改白名单文件。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-1b6322e5d989b1b8" title="audit 检查级 suppressed 只计 FINDINGS_PER_SCOPE_MAX 截断（推入的 fail / uncertain 草稿数 − listed）；半径外未逐个评估的实体只计入 counts，不变式 counts.fa" sourceRef="session:20261216-audit-annotate:KDC-1b6322e5d989b1b8">

### audit 检查级 suppressed 只计 FINDINGS_PER_SCOPE_MAX 截断（推入的 fail / uncertain 草稿数 − listed）；半径外未逐个评估的实体只计入 counts，不变式 counts.fa

audit 检查级 suppressed 只计 FINDINGS_PER_SCOPE_MAX 截断（推入的 fail / uncertain 草稿数 − listed）；半径外未逐个评估的实体只计入 counts，不变式 counts.fail + counts.uncertain = listed + suppressed + 半径外非 pass 实体数。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-217bef2c1b2552df" title="组合命令（annotate）全程只用一个包级 WorkMeter，下游阶段复用上游的展开结果，不重复展开、不重复输出展开诊断。" sourceRef="session:20261216-audit-annotate:KDC-217bef2c1b2552df">

### 组合命令（annotate）全程只用一个包级 WorkMeter，下游阶段复用上游的展开结果，不重复展开、不重复输出展开诊断。

组合命令（annotate）全程只用一个包级 WorkMeter，下游阶段复用上游的展开结果，不重复展开、不重复输出展开诊断。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261218-2a0483c9a3c91c2c" title="audit 的 fail / uncertain 发现不影响退出码，与 measure 一致，是否卡 CI 由调用方读取 data.checks 决定" sourceRef="session:20261216-audit-annotate:KDC-2a0483c9a3c91c2c">

### audit 的 fail / uncertain 发现不影响退出码，与 measure 一致，是否卡 CI 由调用方读取 data.checks 决定

audit 的 fail / uncertain 发现不影响退出码，与 measure 一致，是否卡 CI 由调用方读取 data.checks 决定

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261218-36cc75bb50957bed" title="孔到铜的孔径基准由 profile 的 pth_drill_allowance_nm [min, max] 转为距离区间宽度（NPTH 为 0，镀铜未知为 [0, max]）；via / PTH 只按 TA.AperFunction 区分，" sourceRef="session:20261216-audit-annotate:KDC-36cc75bb50957bed">

### 孔到铜的孔径基准由 profile 的 pth_drill_allowance_nm [min, max] 转为距离区间宽度（NPTH 为 0，镀铜未知为 [0, max]）；via / PTH 只按 TA.AperFunction 区分，

孔到铜的孔径基准由 profile 的 pth_drill_allowance_nm [min, max] 转为距离区间宽度（NPTH 为 0，镀铜未知为 [0, max]）；via / PTH 只按 TA.AperFunction 区分，不按孔径推测

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-3768b8e2f886dbf0" title="spacing 几何原语只在 copperlens_geom::spacing 保留一份；engine 只保留 min_spacing 编排，Deviations 的 group_slack 由调用方传 scale(D_EMP_NM)，ge" sourceRef="session:20261216-audit-annotate:KDC-3768b8e2f886dbf0">

### spacing 几何原语只在 copperlens_geom::spacing 保留一份；engine 只保留 min_spacing 编排，Deviations 的 group_slack 由调用方传 scale(D_EMP_NM)，ge

spacing 几何原语只在 copperlens_geom::spacing 保留一份；engine 只保留 min_spacing 编排，Deviations 的 group_slack 由调用方传 scale(D_EMP_NM)，geom 不引用 engine 常量。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-4fedf32ee37c9afb" title="measure / audit 的布尔线距路径不得把 compose_layer 的每个形状当作真实岛：放宽后间隙下界为 0 的形状对必须并入同一 possible 岛，该对 upper 取 UNBOUNDED，全部候选可能同岛时输出 Bl" sourceRef="session:20261216-audit-annotate:KDC-4fedf32ee37c9afb">

### measure / audit 的布尔线距路径不得把 compose_layer 的每个形状当作真实岛：放宽后间隙下界为 0 的形状对必须并入同一 possible 岛，该对 upper 取 UNBOUNDED，全部候选可能同岛时输出 Bl

measure / audit 的布尔线距路径不得把 compose_layer 的每个形状当作真实岛：放宽后间隙下界为 0 的形状对必须并入同一 possible 岛，该对 upper 取 UNBOUNDED，全部候选可能同岛时输出 Blocked（measure_spacing_contact_undecided）；存在外扩偏差（Clear 图元、含 Off 的 Dark Group、多轮廓圆弧 Dark Region）时整层下界取 0；两处扫描共用 evals 并以 SPACING_PAIR_EVAL_MAX 封顶。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-552c39872e91604f" title="audit 守护中 timeout（退出码 124）只打印 TIMEOUT 与 ::warning::，并写入 AUDIT_TIMEOUT_LOG 证据，不计 FAIL；其他非零退出码仍为 FAIL；既有 measure 守护判据不变" sourceRef="session:20261216-audit-annotate:KDC-552c39872e91604f">

### audit 守护中 timeout（退出码 124）只打印 TIMEOUT 与 ::warning::，并写入 AUDIT_TIMEOUT_LOG 证据，不计 FAIL；其他非零退出码仍为 FAIL；既有 measure 守护判据不变

audit 守护中 timeout（退出码 124）只打印 TIMEOUT 与 ::warning::，并写入 AUDIT_TIMEOUT_LOG 证据，不计 FAIL；其他非零退出码仍为 FAIL；既有 measure 守护判据不变

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261218-5ef23a9a39b2ef36" title="内置厂商 profile 只能包含附来源 URL、原文摘录与抓取日期的已核实阈值；未核实项不写入内置档位，对应检查输出 not_applicable(threshold_not_provided)" sourceRef="session:20261216-audit-annotate:KDC-5ef23a9a39b2ef36">

### 内置厂商 profile 只能包含附来源 URL、原文摘录与抓取日期的已核实阈值；未核实项不写入内置档位，对应检查输出 not_applicable(threshold_not_provided)

内置厂商 profile 只能包含附来源 URL、原文摘录与抓取日期的已核实阈值；未核实项不写入内置档位，对应检查输出 not_applicable(threshold_not_provided)

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-77663c005381f943" title="并行 worktree 执行时每个 worktree 设 CARGO_TARGET_DIR=&lt;worktree&gt;/target，判据中的二进制路径写作 ${CARGO_TARGET_DIR:-target}/{debug,release}/" sourceRef="session:20261216-audit-annotate:KDC-77663c005381f943">

### 并行 worktree 执行时每个 worktree 设 CARGO_TARGET_DIR=<worktree>/target，判据中的二进制路径写作 ${CARGO_TARGET_DIR:-target}/{debug,release}/

并行 worktree 执行时每个 worktree 设 CARGO_TARGET_DIR=<worktree>/target，判据中的二进制路径写作 ${CARGO_TARGET_DIR:-target}/{debug,release}/copperlens

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261218-90cbbe0e356b90f4" title="阻焊层检查不得复用铜层的 reject()（它把 FilePolarity Negative 判为 unsupported，会拒绝全部 KiCad 阻焊层）；开窗 = compose(L) 仅当 FilePolarity 为 Negativ" sourceRef="session:20261216-audit-annotate:KDC-90cbbe0e356b90f4">

### 阻焊层检查不得复用铜层的 reject()（它把 FilePolarity Negative 判为 unsupported，会拒绝全部 KiCad 阻焊层）；开窗 = compose(L) 仅当 FilePolarity 为 Negativ

阻焊层检查不得复用铜层的 reject()（它把 FilePolarity Negative 判为 unsupported，会拒绝全部 KiCad 阻焊层）；开窗 = compose(L) 仅当 FilePolarity 为 Negative 或缺失且 image polarity 为 Positive，Positive 阻焊层为 blocked(mask_polarity_unsupported)

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261218-97005a74764a0737" title="D11 铜到板框：量到 Profile 层中心线（不减刀具半径），profile 给 routed 与 vcut 两个阈值，edge_type 只来自 CLI，未声明时按两阈值集合比较，介于两者之间判 uncertain(edge_type" sourceRef="session:20261216-audit-annotate:KDC-97005a74764a0737">

### D11 铜到板框：量到 Profile 层中心线（不减刀具半径），profile 给 routed 与 vcut 两个阈值，edge_type 只来自 CLI，未声明时按两阈值集合比较，介于两者之间判 uncertain(edge_type

D11 铜到板框：量到 Profile 层中心线（不减刀具半径），profile 给 routed 与 vcut 两个阈值，edge_type 只来自 CLI，未声明时按两阈值集合比较，介于两者之间判 uncertain(edge_type_undeclared)

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261219-9d375264f9b72dd3" title="acid_trap 曲率误差采用 DD-G13 前缀截断模型（单侧附加误差 e ∈ {0, DIR, DIR + ⌈asin((L + 2δ)/2R_prefix)⌉}，半径不可定或 L + 2δ ≥ 2R 判 uncertain(wind" sourceRef="session:20261216-audit-annotate:KDC-9d375264f9b72dd3" status="deprecated" superseded-by="S-20261220-e661e29d507fd973">

### acid_trap 曲率误差采用 DD-G13 前缀截断模型（单侧附加误差 e ∈ {0, DIR, DIR + ⌈asin((L + 2δ)/2R_prefix)⌉}，半径不可定或 L + 2δ ≥ 2R 判 uncertain(wind

acid_trap 曲率误差采用 DD-G13 前缀截断模型（单侧附加误差 e ∈ {0, DIR, DIR + ⌈asin((L + 2δ)/2R_prefix)⌉}，半径不可定或 L + 2δ ≥ 2R 判 uncertain(window_on_curve)），不改 ACID_WINDOW_FACTOR / ACID_L_MIN_NM / ACID_DIR_ERR_UDEG。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261218-9f68b0487f39bf19" title="profile 选择器（铜厚、层数、阻焊颜色、边类型、孔类别）未知时一律做候选阈值集合比较，各候选判定不一致即 uncertain(&lt;selector&gt;_undeclared)；CLI 显式值优先，gbrjob 精确值（35 / 70 µm" sourceRef="session:20261216-audit-annotate:KDC-9f68b0487f39bf19">

### profile 选择器（铜厚、层数、阻焊颜色、边类型、孔类别）未知时一律做候选阈值集合比较，各候选判定不一致即 uncertain(<selector>_undeclared)；CLI 显式值优先，gbrjob 精确值（35 / 70 µm

profile 选择器（铜厚、层数、阻焊颜色、边类型、孔类别）未知时一律做候选阈值集合比较，各候选判定不一致即 uncertain(<selector>_undeclared)；CLI 显式值优先，gbrjob 精确值（35 / 70 µm、可归一的颜色）可作为格式声明来源

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-a6e3bda936e441e2" title="孔类别只由 Excellon TA.AperFunction（ViaDrill→via、ComponentDrill+Plated→pth）与 Plated/NonPlated（NonPlated→npth）决定；类别未知时，候选取与已知属" sourceRef="session:20261216-audit-annotate:KDC-a6e3bda936e441e2">

### 孔类别只由 Excellon TA.AperFunction（ViaDrill→via、ComponentDrill+Plated→pth）与 Plated/NonPlated（NonPlated→npth）决定；类别未知时，候选取与已知属

孔类别只由 Excellon TA.AperFunction（ViaDrill→via、ComponentDrill+Plated→pth）与 Plated/NonPlated（NonPlated→npth）决定；类别未知时，候选取与已知属性一致的子集做集合比较，判定不一致即 uncertain(hole_class_undeclared)，不得取最严，不得按孔径推测

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-b2a99915bcfecf94" title="audit 中搜索半径外或未逐个评估的实体必须经 judge_beyond 集合语义计数（FindingSink::count_beyond），不得直接 count_pass：只有全部候选都有 min 型阈值且没有 coverage_los" sourceRef="session:20261216-audit-annotate:KDC-b2a99915bcfecf94">

### audit 中搜索半径外或未逐个评估的实体必须经 judge_beyond 集合语义计数（FindingSink::count_beyond），不得直接 count_pass：只有全部候选都有 min 型阈值且没有 coverage_los

audit 中搜索半径外或未逐个评估的实体必须经 judge_beyond 集合语义计数（FindingSink::count_beyond），不得直接 count_pass：只有全部候选都有 min 型阈值且没有 coverage_loss 时才计 pass；部分候选缺阈值时为 uncertain（<selector>_undeclared、threshold_not_provided）。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261219-b51e3ca0f87a9968" title="flatten_tolerance_nm 在 audit / annotate 的信封中回显 EPSILON_NM=100（findings 的几何来源）；annotate 渲染用的 1/4 像素容差 25_400_000/(4·dpi) " sourceRef="session:20261216-audit-annotate:KDC-b51e3ca0f87a9968">

### flatten_tolerance_nm 在 audit / annotate 的信封中回显 EPSILON_NM=100（findings 的几何来源）；annotate 渲染用的 1/4 像素容差 25_400_000/(4·dpi) 

flatten_tolerance_nm 在 audit / annotate 的信封中回显 EPSILON_NM=100（findings 的几何来源）；annotate 渲染用的 1/4 像素容差 25_400_000/(4·dpi) 放在 data.image.flatten_tolerance_nm

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-bf418b2a3e9309a6" title="hole_to_copper 的比较排除由 exclusion(Ownership, 孔类别) 决定：类别只含 NPTH 时带孔焊盘（PadHole / Possible）一律按外来铜参与 NPTH 间距比较（NPTH 没有自家焊环），np" sourceRef="session:20261216-audit-annotate:KDC-bf418b2a3e9309a6">

### hole_to_copper 的比较排除由 exclusion(Ownership, 孔类别) 决定：类别只含 NPTH 时带孔焊盘（PadHole / Possible）一律按外来铜参与 NPTH 间距比较（NPTH 没有自家焊环），np

hole_to_copper 的比较排除由 exclusion(Ownership, 孔类别) 决定：类别只含 NPTH 时带孔焊盘（PadHole / Possible）一律按外来铜参与 NPTH 间距比较（NPTH 没有自家焊环），npth_copper_ring 只作附加 warning；类别含 NPTH 但不唯一（镀铜未知）时 PadHole 降为 Possible（只给下界）；Contains 对任何类别保持 owner。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261219-c9d51687428ea0c0" title="R8 的每检查预测准入 = prepare 阶段的 admit_compose（铜层准入与 measure --only min_spacing 一致）+ 每 scope 的 SPACING_PAIR_EVAL_MAX 计数封顶（酸角按走窗" sourceRef="session:20261216-audit-annotate:KDC-c9d51687428ea0c0">

### R8 的每检查预测准入 = prepare 阶段的 admit_compose（铜层准入与 measure --only min_spacing 一致）+ 每 scope 的 SPACING_PAIR_EVAL_MAX 计数封顶（酸角按走窗

R8 的每检查预测准入 = prepare 阶段的 admit_compose（铜层准入与 measure --only min_spacing 一致）+ 每 scope 的 SPACING_PAIR_EVAL_MAX 计数封顶（酸角按走窗步数）；检查不另计 tick，超限时该 scope 为 blocked + measure_work_budget_exceeded

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261218-e903d0f994330a9e" title="annotate 只画几何标记、不画文字，fail 用 Medical 红 (229,53,44)，uncertain 用 Industrial 橙 (241,145,86)，JSON 给出 finding_id 与 nm / px 坐标的" sourceRef="session:20261216-audit-annotate:KDC-e903d0f994330a9e">

### annotate 只画几何标记、不画文字，fail 用 Medical 红 (229,53,44)，uncertain 用 Industrial 橙 (241,145,86)，JSON 给出 finding_id 与 nm / px 坐标的

annotate 只画几何标记、不画文字，fail 用 Medical 红 (229,53,44)，uncertain 用 Industrial 橙 (241,145,86)，JSON 给出 finding_id 与 nm / px 坐标的对应

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-ec97328a9c326561" title="内置厂商 profile 规则的数值必须能在 snippet 原文中直接看到；带省略号、看不到具体数值的摘录不得作为规则来源，对应层数输出 not_applicable(threshold_not_provided)" sourceRef="session:20261216-audit-annotate:KDC-ec97328a9c326561">

### 内置厂商 profile 规则的数值必须能在 snippet 原文中直接看到；带省略号、看不到具体数值的摘录不得作为规则来源，对应层数输出 not_applicable(threshold_not_provided)

内置厂商 profile 规则的数值必须能在 snippet 原文中直接看到；带省略号、看不到具体数值的摘录不得作为规则来源，对应层数输出 not_applicable(threshold_not_provided)

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-ecfc4aad9d9b25e4" title="acid_trap 与 silk_over_pad 的 severity 固定为 warning：profile 缺省值为 warning，显式写 error 时按 invalid_args 拒绝并给出 JSON 指针；其余检查的 seve" sourceRef="session:20261216-audit-annotate:KDC-ecfc4aad9d9b25e4">

### acid_trap 与 silk_over_pad 的 severity 固定为 warning：profile 缺省值为 warning，显式写 error 时按 invalid_args 拒绝并给出 JSON 指针；其余检查的 seve

acid_trap 与 silk_over_pad 的 severity 固定为 warning：profile 缺省值为 warning，显式写 error 时按 invalid_args 拒绝并给出 JSON 指针；其余检查的 severity 缺省为 error

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261218-f26e8a0daf926e01" title="audit 的 tick 计数器容量 = P(n_cu) + n_aux × MEASURE_PACKAGE_TICKS_PER_LAYER（n_aux 为合成的 mask / legend 层数），铜层阶段设子上限使铜层输出与 measu" sourceRef="session:20261216-audit-annotate:KDC-f26e8a0daf926e01">

### audit 的 tick 计数器容量 = P(n_cu) + n_aux × MEASURE_PACKAGE_TICKS_PER_LAYER（n_aux 为合成的 mask / legend 层数），铜层阶段设子上限使铜层输出与 measu

audit 的 tick 计数器容量 = P(n_cu) + n_aux × MEASURE_PACKAGE_TICKS_PER_LAYER（n_aux 为合成的 mask / legend 层数），铜层阶段设子上限使铜层输出与 measure 逐字节一致；不改任何预算常量，超限输出 blocked

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261218-f50af14dcb0d72d3" title="丝印压焊盘 = legend 岛与阻焊开窗岛之间的跨层阈值线距，加 winding 包含判定（包含即距离 0）；不使用 Intersect + offset" sourceRef="session:20261216-audit-annotate:KDC-f50af14dcb0d72d3">

### 丝印压焊盘 = legend 岛与阻焊开窗岛之间的跨层阈值线距，加 winding 包含判定（包含即距离 0）；不使用 Intersect + offset

丝印压焊盘 = legend 岛与阻焊开窗岛之间的跨层阈值线距，加 winding 包含判定（包含即距离 0）；不使用 Intersect + offset

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-fc1066dc72d1a595" title="内置厂商档位的规则只在原文可核实的选择器组合上生效；表格行组表头限定的条件（例如 green solder mask）必须写进 when，核实不了的组合回落 threshold_not_provided。" sourceRef="session:20261216-audit-annotate:KDC-fc1066dc72d1a595">

### 内置厂商档位的规则只在原文可核实的选择器组合上生效；表格行组表头限定的条件（例如 green solder mask）必须写进 when，核实不了的组合回落 threshold_not_provided。

内置厂商档位的规则只在原文可核实的选择器组合上生效；表格行组表头限定的条件（例如 green solder mask）必须写进 when，核实不了的组合回落 threshold_not_provided。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261219-fdc89d41a46f0958" title="audit 检查先由框架预声明 CheckId 与模块桩（桩输出明确 blocked 诊断），再由各检查任务替换桩实现，最后统一删除过渡桩，使各检查任务可以同 wave 并行且写目标不冲突" sourceRef="session:20261216-audit-annotate:KDC-fdc89d41a46f0958">

### audit 检查先由框架预声明 CheckId 与模块桩（桩输出明确 blocked 诊断），再由各检查任务替换桩实现，最后统一删除过渡桩，使各检查任务可以同 wave 并行且写目标不冲突

audit 检查先由框架预声明 CheckId 与模块桩（桩输出明确 blocked 诊断），再由各检查任务替换桩实现，最后统一删除过渡桩，使各检查任务可以同 wave 并行且写目标不冲突

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261218-06c3ab530b781291" title="按“预测 ≥ 0.8 × 实测”标定无截距的线性成本模型时，以进程固定开销为主的小语料（耗时数十 ms、内存数十 MB）不参与保真度约束，否则权重会被固定开销推出登记区间。" sourceRef="session:20261216-core-parse-measure:KDC-06c3ab530b781291">

### 按“预测 ≥ 0.8 × 实测”标定无截距的线性成本模型时，以进程固定开销为主的小语料（耗时数十 ms、内存数十 MB）不参与保真度约束，否则权重会被固定开销推出登记区间。

按“预测 ≥ 0.8 × 实测”标定无截距的线性成本模型时，以进程固定开销为主的小语料（耗时数十 ms、内存数十 MB）不参与保真度约束，否则权重会被固定开销推出登记区间。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261218-4592557279c32baf" title="RT-B1 采用 (a′)：stripes 类对抗输入（如 stripes60k）由标定后的合成预检（E+F+2X 与证书项合计）单独阻断。证书闸门 CERT_WORK_MAX 只作安全网，超限时 copper_area 为 Blocked" sourceRef="session:20261216-core-parse-measure:KDC-4592557279c32baf">

### RT-B1 采用 (a′)：stripes 类对抗输入（如 stripes60k）由标定后的合成预检（E+F+2X 与证书项合计）单独阻断。证书闸门 CERT_WORK_MAX 只作安全网，超限时 copper_area 为 Blocked

RT-B1 采用 (a′)：stripes 类对抗输入（如 stripes60k）由标定后的合成预检（E+F+2X 与证书项合计）单独阻断。证书闸门 CERT_WORK_MAX 只作安全网，超限时 copper_area 为 Blocked，不降级为 empirical。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261217-62b6c3335d6795d8" title="min_spacing 布尔路径的区间两侧对称放宽 4·(s + D_EMP_NM)（2x 单位，s 为参与图元的最大偏差）；图元对路径只把精确直线边的相交视为确定接触，无法判定岛连通性时 min_spacing 为 Blocked 并发 " sourceRef="session:20261216-core-parse-measure:KDC-62b6c3335d6795d8">

### min_spacing 布尔路径的区间两侧对称放宽 4·(s + D_EMP_NM)（2x 单位，s 为参与图元的最大偏差）；图元对路径只把精确直线边的相交视为确定接触，无法判定岛连通性时 min_spacing 为 Blocked 并发 

min_spacing 布尔路径的区间两侧对称放宽 4·(s + D_EMP_NM)（2x 单位，s 为参与图元的最大偏差）；图元对路径只把精确直线边的相交视为确定接触，无法判定岛连通性时 min_spacing 为 Blocked 并发 measure_spacing_contact_undecided，不输出虚假的 proven 区间

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261218-6716397d0d06bc4a" title="字节权重除了要满足真实语料的保真度，还必须让需要在预检阶段阻断的对抗语料，其预测值超过固定的内存上限。内存上限由用户决定（UDP-2）时，只能在登记区间内上调权重来保证这种可分性，不得调整上限。" sourceRef="session:20261216-core-parse-measure:KDC-6716397d0d06bc4a">

### 字节权重除了要满足真实语料的保真度，还必须让需要在预检阶段阻断的对抗语料，其预测值超过固定的内存上限。内存上限由用户决定（UDP-2）时，只能在登记区间内上调权重来保证这种可分性，不得调整上限。

字节权重除了要满足真实语料的保真度，还必须让需要在预检阶段阻断的对抗语料，其预测值超过固定的内存上限。内存上限由用户决定（UDP-2）时，只能在登记区间内上调权重来保证这种可分性，不得调整上限。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261217-8d4762e40e441ba3" title="展开与测量的资源预算（ExpandBudget.max_weight、包级 WorkMeter / PACKAGE_WEIGHT_MAX、measure 顶点与线距配对预算）是阻断对抗输入的安全上限：必须在分配内存之前计费（SR 先 che" sourceRef="session:20261216-core-parse-measure:KDC-8d4762e40e441ba3">

### 展开与测量的资源预算（ExpandBudget.max_weight、包级 WorkMeter / PACKAGE_WEIGHT_MAX、measure 顶点与线距配对预算）是阻断对抗输入的安全上限：必须在分配内存之前计费（SR 先 che

展开与测量的资源预算（ExpandBudget.max_weight、包级 WorkMeter / PACKAGE_WEIGHT_MAX、measure 顶点与线距配对预算）是阻断对抗输入的安全上限：必须在分配内存之前计费（SR 先 checked 计算 body_weight × copies，宏 flash 按 parts 逐次计费），耗尽时该层或该字段为 Blocked 并带诊断，不 panic、不分配；不得以规模为由把 bound_kind 降级（certified 不因规模降为 empirical），GAP-1 语料与现有 golden 必须在预算内

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261218-bec607a49e540f94" title="EC-108 修订：宏求值成本 = 语句数 + 表达式节点数 + 放置点。LR 或原语自身的旋转不是 90° 整数倍时，每个放置点计 MACRO_ROTATED_POINT_WEIGHT = 8；“非 90°”的判定包括原语自身的旋转。" sourceRef="session:20261216-core-parse-measure:KDC-bec607a49e540f94">

### EC-108 修订：宏求值成本 = 语句数 + 表达式节点数 + 放置点。LR 或原语自身的旋转不是 90° 整数倍时，每个放置点计 MACRO_ROTATED_POINT_WEIGHT = 8；“非 90°”的判定包括原语自身的旋转。

EC-108 修订：宏求值成本 = 语句数 + 表达式节点数 + 放置点。LR 或原语自身的旋转不是 90° 整数倍时，每个放置点计 MACRO_ROTATED_POINT_WEIGHT = 8；“非 90°”的判定包括原语自身的旋转。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261218-d22a27f057316056" title="EC-114：excellon_plating_unknown 的 tool 列表以 DIAG_OUTPUTS_LISTED_MAX = 100 为上限，只列前 100 个，并注明 &quot;and &lt;n&gt; more tool(s)&quot;；不超过 10" sourceRef="session:20261216-core-parse-measure:KDC-d22a27f057316056">

### EC-114：excellon_plating_unknown 的 tool 列表以 DIAG_OUTPUTS_LISTED_MAX = 100 为上限，只列前 100 个，并注明 "and <n> more tool(s)"；不超过 10

EC-114：excellon_plating_unknown 的 tool 列表以 DIAG_OUTPUTS_LISTED_MAX = 100 为上限，只列前 100 个，并注明 "and <n> more tool(s)"；不超过 100 个时，消息逐字节不变。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261217-dfda71145d5eb09e" title="release profile 中 rstar、copperlens-engine、copperlens-geom 用 package 级 opt-level = 3 覆盖（其余保持 opt-level = &quot;z&quot;）；copper_area" sourceRef="session:20261216-core-parse-measure:KDC-dfda71145d5eb09e">

### release profile 中 rstar、copperlens-engine、copperlens-geom 用 package 级 opt-level = 3 覆盖（其余保持 opt-level = "z"）；copper_area

release profile 中 rstar、copperlens-engine、copperlens-geom 用 package 级 opt-level = 3 覆盖（其余保持 opt-level = "z"）；copper_area 证书端到端延迟预算为 GAP-1 语料（单层 10,000 个 C0.6 flash + 134 条 C0.25 走线）上 `measure --only copper_area` ≤ 5000 ms，GitHub Actions ubuntu-latest 上由 CI 作业 perf-c4 守护；不做规模阈值降级，不做并行

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261217-fd86ac7e7e171d92" title="GAP-1 的延迟守护以 CI 作业 perf-c4 为准：在 ubuntu-latest 上用 scripts/ci/gen-c4-scale.sh 按字节重建语料（sha256 af1b2928…0380314），预热 1 次后计时 3" sourceRef="session:20261216-core-parse-measure:KDC-fd86ac7e7e171d92" status="deprecated" superseded-by="S-20261221-ce654614724806c3">

### GAP-1 的延迟守护以 CI 作业 perf-c4 为准：在 ubuntu-latest 上用 scripts/ci/gen-c4-scale.sh 按字节重建语料（sha256 af1b2928…0380314），预热 1 次后计时 3

GAP-1 的延迟守护以 CI 作业 perf-c4 为准：在 ubuntu-latest 上用 scripts/ci/gen-c4-scale.sh 按字节重建语料（sha256 af1b2928…0380314），预热 1 次后计时 3 次取中位数，阈值固定 5000 ms，不加重试，每次都断言结果为 certified 且 uncertain=false。本地数据只作参考。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261217-cb22cfd10edbf984" title="spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 共 17 个：S-A " sourceRef="session:20261216-core-parse-measure:KDC-cb22cfd10edbf984" supersedes="S-20261216-e9d8aa9596e13ada">

### spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 共 17 个：S-A 

spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 共 17 个：S-A 的 BUDGET_MS、I64_1E6_P50_MS、D3_ENGINE、SCALE_S、E6、EPSILON_NM、REPAIR_ROUNDS_K_MAX、TRIG_RECOMMENDATION；S-D 的 AREA_BOUND_KIND、UNCERTAIN_D_FACTOR、CERT_D_MAX_NM、ANALYTIC_COORD_BOUND_NM；S-B 的 D10_FUTURE；S-C 的 PRECHECK_BOUND、ABSOLUTE、OVERFLOW_CHECKS_SECOND_LINE、HANG_ISOLATION。依赖 spike 的任务按 key 读取并用 `// spike: KEY=VALUE` 记录行落实；出现 E6=flipped 或 D3_ENGINE=reevaluate 时先 plan --revise

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261218-0eefa8a9e9bd66cd" title="audit 判定：每项检查声明 comparator（min_inclusive / min_exclusive / max_inclusive）与阈值区间 [t_lo, t_hi]，按有理数精确比较、不预取整；min 型 upper &lt; " sourceRef="session:20261216-audit-annotate:KDC-0eefa8a9e9bd66cd">

### audit 判定：每项检查声明 comparator（min_inclusive / min_exclusive / max_inclusive）与阈值区间 [t_lo, t_hi]，按有理数精确比较、不预取整；min 型 upper < 

audit 判定：每项检查声明 comparator（min_inclusive / min_exclusive / max_inclusive）与阈值区间 [t_lo, t_hi]，按有理数精确比较、不预取整；min 型 upper < t_lo 判 fail，lower ≥ t_hi 且无覆盖缺失诊断判 pass，其余 uncertain；Blocked 判 blocked，阈值缺失判 not_applicable；不另加容差带

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261219-12a2beb2010de4d9" title="NPTH 孔心被铜包含（Ownership::Contains）沿用 39c23b5 行为：只出 containment ring warning，不出 0.2mm error 级 fail；若要改为按外来铜比较须另立任务。" sourceRef="session:20261216-audit-annotate:KDC-12a2beb2010de4d9">

### NPTH 孔心被铜包含（Ownership::Contains）沿用 39c23b5 行为：只出 containment ring warning，不出 0.2mm error 级 fail；若要改为按外来铜比较须另立任务。

NPTH 孔心被铜包含（Ownership::Contains）沿用 39c23b5 行为：只出 containment ring warning，不出 0.2mm error 级 fail；若要改为按外来铜比较须另立任务。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261219-383c70edb5638b87" title="阈值模式线距检查的“区间跨阈值 → uncertain”端到端测试，须在被测几何之外加一个不接触任何图元的 LPC Clear 图元迫使 route = boolean，并同时断言 basis.route、measured.method、b" sourceRef="session:20261216-audit-annotate:KDC-383c70edb5638b87">

### 阈值模式线距检查的“区间跨阈值 → uncertain”端到端测试，须在被测几何之外加一个不接触任何图元的 LPC Clear 图元迫使 route = boolean，并同时断言 basis.route、measured.method、b

阈值模式线距检查的“区间跨阈值 → uncertain”端到端测试，须在被测几何之外加一个不接触任何图元的 LPC Clear 图元迫使 route = boolean，并同时断言 basis.route、measured.method、bound_kind；圆 / 矩形 flash、region、描边单独出现都走 route = pairs 精确路径，阈值点不会出现 uncertain。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261219-7ec74a17c748cbda" title="镀铜未知且候选类别含 NPTH 的带孔焊盘按 Possible（uncertain，只给下界）处理。" sourceRef="session:20261216-audit-annotate:KDC-7ec74a17c748cbda">

### 镀铜未知且候选类别含 NPTH 的带孔焊盘按 Possible（uncertain，只给下界）处理。

镀铜未知且候选类别含 NPTH 的带孔焊盘按 Possible（uncertain，只给下界）处理。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,manual" date="2026-12-20" sid="S-20261219-cde6f766a6cf5986" title="布尔线距路径必须夹逼真实分岛：possible 同岛对上界无界，外扩偏差时整层下界取 0" sourceRef="session:20261216-audit-annotate:KDC-cde6f766a6cf5986">

### 布尔线距路径必须夹逼真实分岛：possible 同岛对上界无界，外扩偏差时整层下界取 0

measure / audit 的布尔线距路径（compose_layer 输出形状）不得把每个合成形状当作一个真实岛：

1. 拆分方向：放宽后间隙下界为 0 的形状对（floor2 ≤ 4·(s + D_EMP)）必须并入同一 possible 岛（copperlens_geom::spacing::boolean_possible_islands，与图元对路径 prim_islands 同语义），这类对的 upper2 取 UNBOUNDED2；全部候选都是 possible 同岛对时输出 Blocked（measure_spacing_contact_undecided），不得给出有限上界。
2. 合并方向：存在外扩偏差（Clear 图元、含 Off 部件的 Dark Group、轮廓数 ≥ 2 且含圆弧的 Dark Region，outward_deviation > 0）时，合成可能把真实分开的岛合成一个形状、漏测其间间隙，整层下界必须取 0（MinTracker::clamp_lower_to_zero）。
3. 两处扫描共用同一 evals 计数并以 SPACING_PAIR_EVAL_MAX 封顶。阈值模式（audit threshold_spacing）必须与 measure min_spacing 在同一输入上给出相同区间。

反例（ISS-20261219-001 复现）：两个真实重叠 40 nm 的 C2.6 圆被内接离散拆开约 156 nm，旧区间 [0, 357] 不含真值 600000；Clear C2.6 圆内接多边形未切断真实被切断的铜条，旧区间下界约 2.2 mm 远大于真值约 20.3 µm。
整层 lower = 0 是保守取舍（可用性退化、正确性无损），局部化改进见 ISS-20261219-009。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261219-eec74859feea289d" title="hole_to_copper 带孔焊盘 owner（PadHole / Possible）只适用于 PTH / via；类别只含 NPTH 时按外来铜参与 NPTH 间距比较，npth_copper_ring pad_hole 实体只作附加" sourceRef="session:20261216-audit-annotate:KDC-eec74859feea289d">

### hole_to_copper 带孔焊盘 owner（PadHole / Possible）只适用于 PTH / via；类别只含 NPTH 时按外来铜参与 NPTH 间距比较，npth_copper_ring pad_hole 实体只作附加

hole_to_copper 带孔焊盘 owner（PadHole / Possible）只适用于 PTH / via；类别只含 NPTH 时按外来铜参与 NPTH 间距比较，npth_copper_ring pad_hole 实体只作附加 warning。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261219-07ba3c3f82ae255a" title="凹顶点组的判定须基于每个成员各自放宽后的区间（含成员自身的 spans / on_curve），不得按放宽前的 lo 选代表后只判代表" sourceRef="session:20261220-ralph-s2-correctness:KDC-07ba3c3f82ae255a">

### 凹顶点组的判定须基于每个成员各自放宽后的区间（含成员自身的 spans / on_curve），不得按放宽前的 lo 选代表后只判代表

凹顶点组的判定须基于每个成员各自放宽后的区间（含成员自身的 spans / on_curve），不得按放宽前的 lo 选代表后只判代表

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-1e4a59b6a89eca3b" title="acid_trap 估凸顶点（S-B 弦 cross ≤ 0）在 hi + e &gt; 180° 或 lo ≤ e 时取 [max(0, lo − e), 180°] 作为候选；其余可证凸顶点按 [180°, 180°] 经 judge 判定，" sourceRef="session:20261220-ralph-s2-correctness:KDC-1e4a59b6a89eca3b">

### acid_trap 估凸顶点（S-B 弦 cross ≤ 0）在 hi + e > 180° 或 lo ≤ e 时取 [max(0, lo − e), 180°] 作为候选；其余可证凸顶点按 [180°, 180°] 经 judge 判定，

acid_trap 估凸顶点（S-B 弦 cross ≤ 0）在 hi + e > 180° 或 lo ≤ e 时取 [max(0, lo − e), 180°] 作为候选；其余可证凸顶点按 [180°, 180°] 经 judge 判定，不得直接记 pass（保 judge_beyond 集合语义）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-2b9abf6b6e0cb417" title="回退某任务后必须检查为该任务预留的 pub 可见性与模块文档（如『与 X 共用』）是否随之失效，并在回退复审中逐条列出" sourceRef="session:20261220-ralph-s2-correctness:KDC-2b9abf6b6e0cb417">

### 回退某任务后必须检查为该任务预留的 pub 可见性与模块文档（如『与 X 共用』）是否随之失效，并在回退复审中逐条列出

回退某任务后必须检查为该任务预留的 pub 可见性与模块文档（如『与 X 共用』）是否随之失效，并在回退复审中逐条列出

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-3b54a7311fac72c3" title="measure 中把保守不出数（not_applicable + 诊断）替换为 empirical 出数路径前，须先有被测量精确定义、输出区间含真值论证与覆盖嵌套 / 共点 / 孔内 Clear / 贴壁的对抗与随机探针；论证存在危险方向残" sourceRef="session:20261220-ralph-s2-correctness:KDC-3b54a7311fac72c3">

### measure 中把保守不出数（not_applicable + 诊断）替换为 empirical 出数路径前，须先有被测量精确定义、输出区间含真值论证与覆盖嵌套 / 共点 / 孔内 Clear / 贴壁的对抗与随机探针；论证存在危险方向残

measure 中把保守不出数（not_applicable + 诊断）替换为 empirical 出数路径前，须先有被测量精确定义、输出区间含真值论证与覆盖嵌套 / 共点 / 孔内 Clear / 贴壁的对抗与随机探针；论证存在危险方向残差时保持保守不出数

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-453be7178f488ead" title="验收 / issue 关闭用的 grep 判据须锚定完整签名（如 'fn square\('），避免子串误命中同批合法新增符号" sourceRef="session:20261220-ralph-s2-correctness:KDC-453be7178f488ead">

### 验收 / issue 关闭用的 grep 判据须锚定完整签名（如 'fn square\('），避免子串误命中同批合法新增符号

验收 / issue 关闭用的 grep 判据须锚定完整签名（如 'fn square\('），避免子串误命中同批合法新增符号

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261219-5f08237bcb6aef82" title="acid_trap 误差界中的位移项须用窗口局部 δ_w = max(ACID_DELTA_NM, CERT_D_MAX_NM + dev)，dev 直接取 copperlens_geom::spacing 的 Deviations / r" sourceRef="session:20261220-ralph-s2-correctness:KDC-5f08237bcb6aef82">

### acid_trap 误差界中的位移项须用窗口局部 δ_w = max(ACID_DELTA_NM, CERT_D_MAX_NM + dev)，dev 直接取 copperlens_geom::spacing 的 Deviations / r

acid_trap 误差界中的位移项须用窗口局部 δ_w = max(ACID_DELTA_NM, CERT_D_MAX_NM + dev)，dev 直接取 copperlens_geom::spacing 的 Deviations / region_deviation（含 r_hi − r_lo），不得复制公式

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-7f709a133653ea02" title="FindingSink::count_beyond_uncertain 必须先经 judge_beyond 取集合原因再追加原因并计入 uncertain，不产生 finding、不计 suppressed" sourceRef="session:20261220-ralph-s2-correctness:KDC-7f709a133653ea02">

### FindingSink::count_beyond_uncertain 必须先经 judge_beyond 取集合原因再追加原因并计入 uncertain，不产生 finding、不计 suppressed

FindingSink::count_beyond_uncertain 必须先经 judge_beyond 取集合原因再追加原因并计入 uncertain，不产生 finding、不计 suppressed

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261219-8a03365a809eb474" title="钻孔 owner 判定以孔中心线为准（圆孔为退化线段），槽孔不得直接判 Foreign；多段 Route 须每条孔轮廓边的两端点落在同一段胶囊内，含圆弧段的 Route 判 Foreign" sourceRef="session:20261220-ralph-s2-correctness:KDC-8a03365a809eb474">

### 钻孔 owner 判定以孔中心线为准（圆孔为退化线段），槽孔不得直接判 Foreign；多段 Route 须每条孔轮廓边的两端点落在同一段胶囊内，含圆弧段的 Route 判 Foreign

钻孔 owner 判定以孔中心线为准（圆孔为退化线段），槽孔不得直接判 Foreign；多段 Route 须每条孔轮廓边的两端点落在同一段胶囊内，含圆弧段的 Route 判 Foreign

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261220-9655531f1e0660cb" title="copper_to_edge 对板框外铜采用方案 B：不接触 Profile 中心线、且有顶点在中心线包围盒外的铜岛判 uncertain(copper_outside_outline)；包围盒内的板外铜仍按距离判，作为已知限制关联 ISS" sourceRef="session:20261220-ralph-s2-correctness:KDC-9655531f1e0660cb">

### copper_to_edge 对板框外铜采用方案 B：不接触 Profile 中心线、且有顶点在中心线包围盒外的铜岛判 uncertain(copper_outside_outline)；包围盒内的板外铜仍按距离判，作为已知限制关联 ISS

copper_to_edge 对板框外铜采用方案 B：不接触 Profile 中心线、且有顶点在中心线包围盒外的铜岛判 uncertain(copper_outside_outline)；包围盒内的板外铜仍按距离判，作为已知限制关联 ISS-20261219-007

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-b9122b5e9bf37e14" title="acid_trap 测试中区间与真值的断言值必须在测试内用整数（isqrt / 二分 / CORDIC 区间）求出，不得写死计划期浮点复算的常量" sourceRef="session:20261220-ralph-s2-correctness:KDC-b9122b5e9bf37e14">

### acid_trap 测试中区间与真值的断言值必须在测试内用整数（isqrt / 二分 / CORDIC 区间）求出，不得写死计划期浮点复算的常量

acid_trap 测试中区间与真值的断言值必须在测试内用整数（isqrt / 二分 / CORDIC 区间）求出，不得写死计划期浮点复算的常量

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-c3e50720c6b5f508" title="annular 被测量变更的红灯用例必须包含嵌套形状与孔轮廓共点 / 共边、偏心钻孔与孔内 %LPC% 清除的构造，且经 compose_layer 实际输出验证，不能只用手造形状" sourceRef="session:20261220-ralph-s2-correctness:KDC-c3e50720c6b5f508">

### annular 被测量变更的红灯用例必须包含嵌套形状与孔轮廓共点 / 共边、偏心钻孔与孔内 %LPC% 清除的构造，且经 compose_layer 实际输出验证，不能只用手造形状

annular 被测量变更的红灯用例必须包含嵌套形状与孔轮廓共点 / 共边、偏心钻孔与孔内 %LPC% 清除的构造，且经 compose_layer 实际输出验证，不能只用手造形状

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-20" sid="S-20261220-d1f5ffb01be0b7d0" title="acid_trap 的整数夹角计算只能接收已约分的整数格点向量：距顶点 L 的有理点 q 不得以未约分的 N 倍向量送入 angle_bracket_udeg / dot_norms（长边上会超过 u128 / i128 上界，整层变成 B" sourceRef="session:20261220-ralph-s2-correctness:KDC-d1f5ffb01be0b7d0">

### acid_trap 的整数夹角计算只能接收已约分的整数格点向量：距顶点 L 的有理点 q 不得以未约分的 N 倍向量送入 angle_bracket_udeg / dot_norms（长边上会超过 u128 / i128 上界，整层变成 B

acid_trap 的整数夹角计算只能接收已约分的整数格点向量：距顶点 L 的有理点 q 不得以未约分的 N 倍向量送入 angle_bracket_udeg / dot_norms（长边上会超过 u128 / i128 上界，整层变成 Blocked）；参考向量取 p₁ − v（q 在首边上）或 round(q) − v

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261220-d232b916b863c06d" title="区间不含真值按正确性 BLOCK 处理，即使方向为低估（假警报）而非 false pass" sourceRef="session:20261220-ralph-s2-correctness:KDC-d232b916b863c06d">

### 区间不含真值按正确性 BLOCK 处理，即使方向为低估（假警报）而非 false pass

区间不含真值按正确性 BLOCK 处理，即使方向为低估（假警报）而非 false pass

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261220-d708cf945b1a6e79" title="超大坐标溢出返回明确 arithmetic_overflow Blocked 时不计为正确性 BLOCK，只登记 issue" sourceRef="session:20261220-ralph-s2-correctness:KDC-d708cf945b1a6e79">

### 超大坐标溢出返回明确 arithmetic_overflow Blocked 时不计为正确性 BLOCK，只登记 issue

超大坐标溢出返回明确 arithmetic_overflow Blocked 时不计为正确性 BLOCK，只登记 issue

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261220-e2501402b134503e" title="精度类发现（区间偏宽、uncertain 比例高，但区间含真值且无 false pass）不计为正确性 BLOCK，只登记" sourceRef="session:20261220-ralph-s2-correctness:KDC-e2501402b134503e">

### 精度类发现（区间偏宽、uncertain 比例高，但区间含真值且无 false pass）不计为正确性 BLOCK，只登记

精度类发现（区间偏宽、uncertain 比例高，但区间含真值且无 false pass）不计为正确性 BLOCK，只登记

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261220-e661e29d507fd973" title="acid_trap 的真值采用 S-B（L 尺度弦）：顶点 v* 与两侧边界上第一个距 v* 恰为 L = ACID_L_MIN_NM 的真实点所成两弦的夹角；每侧误差为 asin((2δ_w + h)/L)；删除曲率特征机制。取代 spe" sourceRef="session:20261220-ralph-s2-correctness:KDC-e661e29d507fd973" supersedes="S-20261219-9d375264f9b72dd3,S-20261219-0108db19a9710d95">

### acid_trap 的真值采用 S-B（L 尺度弦）：顶点 v* 与两侧边界上第一个距 v* 恰为 L = ACID_L_MIN_NM 的真实点所成两弦的夹角；每侧误差为 asin((2δ_w + h)/L)；删除曲率特征机制。取代 spe

acid_trap 的真值采用 S-B（L 尺度弦）：顶点 v* 与两侧边界上第一个距 v* 恰为 L = ACID_L_MIN_NM 的真实点所成两弦的夹角；每侧误差为 asin((2δ_w + h)/L)；删除曲率特征机制。取代 spec architecture-constraints-045 与 -030；ArcStroke 圆环只保留用于 δ_w 偏差图元的相交筛选

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-0665abda7338c8de" title="diff 跨版本匹配键不得使用 files[].path、AttrSetId、D 码、Excellon tool 号；一对多 / 多对一一律输出 ambiguous_group 加诊断，不用贪心、最近距离或最优分配消解" sourceRef="session:20261216-diff-x2-query:KDC-0665abda7338c8de">

### diff 跨版本匹配键不得使用 files[].path、AttrSetId、D 码、Excellon tool 号；一对多 / 多对一一律输出 ambiguous_group 加诊断，不用贪心、最近距离或最优分配消解

diff 跨版本匹配键不得使用 files[].path、AttrSetId、D 码、Excellon tool 号；一对多 / 多对一一律输出 ambiguous_group 加诊断，不用贪心、最近距离或最优分配消解

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-1418f93c163195c4" title="读取 X2 对象属性一律经 copperlens_engine::x2::effective_attrs（ItemOrigin 自带属性集），不得用 ItemOrigin.object 回查 GraphicsObject.attrs；que" sourceRef="session:20261216-diff-x2-query:KDC-1418f93c163195c4">

### 读取 X2 对象属性一律经 copperlens_engine::x2::effective_attrs（ItemOrigin 自带属性集），不得用 ItemOrigin.object 回查 GraphicsObject.attrs；que

读取 X2 对象属性一律经 copperlens_engine::x2::effective_attrs（ItemOrigin 自带属性集），不得用 ItemOrigin.object 回查 GraphicsObject.attrs；query 与 diff 共用这一纯函数

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-1d53ed0752e54088" title="判断某侧是否仍被阻断要看诊断的 affected_outputs，而不是诊断是否存在（覆盖参数只会填 chosen 并清空 affected_outputs，不删除诊断）" sourceRef="session:20261216-diff-x2-query:KDC-1d53ed0752e54088">

### 判断某侧是否仍被阻断要看诊断的 affected_outputs，而不是诊断是否存在（覆盖参数只会填 chosen 并清空 affected_outputs，不删除诊断）

判断某侧是否仍被阻断要看诊断的 affected_outputs，而不是诊断是否存在（覆盖参数只会填 chosen 并清空 affected_outputs，不删除诊断）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-3a06d0dfb784d039" title="query 与 diff 对拍不变式：某层 query 全部行数 = 该层 diff 记录引用的行 + unchanged 计数 + blocked 计数 + skipped_layers；只含属性面的 modified 记录，其 attr" sourceRef="session:20261216-diff-x2-query:KDC-3a06d0dfb784d039">

### query 与 diff 对拍不变式：某层 query 全部行数 = 该层 diff 记录引用的行 + unchanged 计数 + blocked 计数 + skipped_layers；只含属性面的 modified 记录，其 attr

query 与 diff 对拍不变式：某层 query 全部行数 = 该层 diff 记录引用的行 + unchanged 计数 + blocked 计数 + skipped_layers；只含属性面的 modified 记录，其 attributes / inner_attributes 须与两侧 query 行的 attrs / inner_attrs 一致

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-3fd598794ff729b5" title="ingest 按 SHA-256 内容去重：手写测试包中，同一侧要构造歧义或多层时，各文件内容必须不同，否则会被 ingest_duplicate_content 丢掉" sourceRef="session:20261216-diff-x2-query:KDC-3fd598794ff729b5">

### ingest 按 SHA-256 内容去重：手写测试包中，同一侧要构造歧义或多层时，各文件内容必须不同，否则会被 ingest_duplicate_content 丢掉

ingest 按 SHA-256 内容去重：手写测试包中，同一侧要构造歧义或多层时，各文件内容必须不同，否则会被 ingest_duplicate_content 丢掉

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-4860b8356156b29d" title="diff 记录的 delta_nm 统一取 new_at − old_at，不减 align" sourceRef="session:20261216-diff-x2-query:KDC-4860b8356156b29d">

### diff 记录的 delta_nm 统一取 new_at − old_at，不减 align

diff 记录的 delta_nm 统一取 new_at − old_at，不减 align

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-5773d23fcdd93347" title="clippy::result_large_err / large_enum_variant 一律通过装箱解决（Box&lt;Diagnostic&gt;、Box&lt;FieldChanges&gt;），不得加 allow 抑制" sourceRef="session:20261216-diff-x2-query:KDC-5773d23fcdd93347">

### clippy::result_large_err / large_enum_variant 一律通过装箱解决（Box<Diagnostic>、Box<FieldChanges>），不得加 allow 抑制

clippy::result_large_err / large_enum_variant 一律通过装箱解决（Box<Diagnostic>、Box<FieldChanges>），不得加 allow 抑制

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-5b7ab572549ab16e" title="钻孔多重集消去时，孔径必须参与“几何完全相同”的判定（即使孔径不进匹配键）；同孔心多孔不得按对象顺序配对" sourceRef="session:20261216-diff-x2-query:KDC-5b7ab572549ab16e">

### 钻孔多重集消去时，孔径必须参与“几何完全相同”的判定（即使孔径不进匹配键）；同孔心多孔不得按对象顺序配对

钻孔多重集消去时，孔径必须参与“几何完全相同”的判定（即使孔径不进匹配键）；同孔心多孔不得按对象顺序配对

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-660e2454a1a958ed" title="AttrSetId、D 码、object / instance 下标只在单个文件内有效，跨版本比较 X2 属性必须按属性名与解码后的值比较" sourceRef="session:20261216-diff-x2-query:KDC-660e2454a1a958ed">

### AttrSetId、D 码、object / instance 下标只在单个文件内有效，跨版本比较 X2 属性必须按属性名与解码后的值比较

AttrSetId、D 码、object / instance 下标只在单个文件内有效，跨版本比较 X2 属性必须按属性名与解码后的值比较

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-7a4112c523730ef6" title="UD-05a（补充 UD-05 B）：draw / arc / region 只做几何键精确匹配，几何不同只报 added / removed、不报几何类 modified，铜变化以层 XOR 为准；两侧几何精确命中且两侧都是 draw /" sourceRef="session:20261216-diff-x2-query:KDC-7a4112c523730ef6">

### UD-05a（补充 UD-05 B）：draw / arc / region 只做几何键精确匹配，几何不同只报 added / removed、不报几何类 modified，铜变化以层 XOR 为准；两侧几何精确命中且两侧都是 draw /

UD-05a（补充 UD-05 B）：draw / arc / region 只做几何键精确匹配，几何不同只报 added / removed、不报几何类 modified，铜变化以层 XOR 为准；两侧几何精确命中且两侧都是 draw / arc / region 时，按 UD-09 B 比较属性（按属性名比较解码后的值，.N 按集合，其余按有序列表，解码失败标 uncertain），属性不同报 modified 且只含属性面，属性相同才 unchanged

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261221-7ac4768b6d2d3fa5" title="X2 属性键名与属性值在 engine 输出前都必须经同一个 Redactor 脱敏；属性名不合法时，诊断 message 不得回显原名" sourceRef="session:20261216-diff-x2-query:KDC-7ac4768b6d2d3fa5">

### X2 属性键名与属性值在 engine 输出前都必须经同一个 Redactor 脱敏；属性名不合法时，诊断 message 不得回显原名

X2 属性键名与属性值在 engine 输出前都必须经同一个 Redactor 脱敏；属性名不合法时，诊断 message 不得回显原名

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-7ccff691556524ee" title="Gerber 格式钻孔层的 flash 带 .P 时用 (refdes, pin) 作键，否则进钻孔池以 (镀铜, 孔心) 为键；.N 只作被比较属性，不进键" sourceRef="session:20261216-diff-x2-query:KDC-7ccff691556524ee">

### Gerber 格式钻孔层的 flash 带 .P 时用 (refdes, pin) 作键，否则进钻孔池以 (镀铜, 孔心) 为键；.N 只作被比较属性，不进键

Gerber 格式钻孔层的 flash 带 .P 时用 (refdes, pin) 作键，否则进钻孔池以 (镀铜, 孔心) 为键；.N 只作被比较属性，不进键

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261221-850756232a2e6252" title="diff 光圈尺寸容差的最小单位取 D_ap = max(该层 AD 长度型参数打印小数位, 该层 FS 坐标小数位)，size_tolerance_nm = 两版 ap_lsb 各一半之和并在 layer_pairs 回显；导出器省略尾随" sourceRef="session:20261216-diff-x2-query:KDC-850756232a2e6252">

### diff 光圈尺寸容差的最小单位取 D_ap = max(该层 AD 长度型参数打印小数位, 该层 FS 坐标小数位)，size_tolerance_nm = 两版 ap_lsb 各一半之和并在 layer_pairs 回显；导出器省略尾随

diff 光圈尺寸容差的最小单位取 D_ap = max(该层 AD 长度型参数打印小数位, 该层 FS 坐标小数位)，size_tolerance_nm = 两版 ap_lsb 各一半之和并在 layer_pairs 回显；导出器省略尾随零时不得按打印位数放宽容差（用户确认，补充 MAT-003 裁定）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-897658fd9ea4ced6" title="query / inspect / diff 输出的 X2 属性值都经 pii::redact 脱敏；过滤、计数与 key_digest 一律用原始值计算" sourceRef="session:20261216-diff-x2-query:KDC-897658fd9ea4ced6">

### query / inspect / diff 输出的 X2 属性值都经 pii::redact 脱敏；过滤、计数与 key_digest 一律用原始值计算

query / inspect / diff 输出的 X2 属性值都经 pii::redact 脱敏；过滤、计数与 key_digest 一律用原始值计算

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261221-8c36ba295425983e" title="diff 中量化坐标的规范化排序只用于精确键；容差匹配必须对等价顺序逐一试配（Stroke 两种端点顺序、Polygon 全部循环起点），推导量（圆弧圆心等）按其实际量化误差放宽，不得放宽直接坐标的 UD-08 公式" sourceRef="session:20261216-diff-x2-query:KDC-8c36ba295425983e">

### diff 中量化坐标的规范化排序只用于精确键；容差匹配必须对等价顺序逐一试配（Stroke 两种端点顺序、Polygon 全部循环起点），推导量（圆弧圆心等）按其实际量化误差放宽，不得放宽直接坐标的 UD-08 公式

diff 中量化坐标的规范化排序只用于精确键；容差匹配必须对等价顺序逐一试配（Stroke 两种端点顺序、Polygon 全部循环起点），推导量（圆弧圆心等）按其实际量化误差放宽，不得放宽直接坐标的 UD-08 公式

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261221-9092c3be552d9981" title="diff 输出中由坐标派生的 JSON 整数（如变化包围盒）超出安全整数范围时，置 null 并发 json_integer_out_of_range，不得返回 internal" sourceRef="session:20261216-diff-x2-query:KDC-9092c3be552d9981">

### diff 输出中由坐标派生的 JSON 整数（如变化包围盒）超出安全整数范围时，置 null 并发 json_integer_out_of_range，不得返回 internal

diff 输出中由坐标派生的 JSON 整数（如变化包围盒）超出安全整数范围时，置 null 并发 json_integer_out_of_range，不得返回 internal

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-9255ad3293f707f9" title="X2 层级焊盘的 outline_changed 除比较 extra 外，还比较平移到首点后的相对点列（容差 2·tol），因为矩形 / 多边形光圈的尺寸变化只体现在点列上" sourceRef="session:20261216-diff-x2-query:KDC-9255ad3293f707f9">

### X2 层级焊盘的 outline_changed 除比较 extra 外，还比较平移到首点后的相对点列（容差 2·tol），因为矩形 / 多边形光圈的尺寸变化只体现在点列上

X2 层级焊盘的 outline_changed 除比较 extra 外，还比较平移到首点后的相对点列（容差 2·tol），因为矩形 / 多边形光圈的尺寸变化只体现在点列上

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-997c7f505c712892" title="Group 的几何由 at 与 parts 决定（变换已作用在 parts 上），GroupKey 只是 compose 在单层内的缓存键，不参与跨侧几何相同判定" sourceRef="session:20261216-diff-x2-query:KDC-997c7f505c712892">

### Group 的几何由 at 与 parts 决定（变换已作用在 parts 上），GroupKey 只是 compose 在单层内的缓存键，不参与跨侧几何相同判定

Group 的几何由 at 与 parts 决定（变换已作用在 parts 上），GroupKey 只是 compose 在单层内的缓存键，不参与跨侧几何相同判定

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-a35eb10f11f3f21f" title="transform 规范化复用 geom 的 GroupKey.transform（canonical），diff 内不另写一份规范化规则" sourceRef="session:20261216-diff-x2-query:KDC-a35eb10f11f3f21f">

### transform 规范化复用 geom 的 GroupKey.transform（canonical），diff 内不另写一份规范化规则

transform 规范化复用 geom 的 GroupKey.transform（canonical），diff 内不另写一份规范化规则

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-ade1fb08b1616784" title="diff 的包级展开预算是 UD-12 显式例外：每侧各用一个 WorkMeter::new(PACKAGE_WEIGHT_MAX)，XOR 另用独立 tick 计数器并在调用布尔引擎前计费；其他命令不得照搬，预算常量不改，超限不降级" sourceRef="session:20261216-diff-x2-query:KDC-ade1fb08b1616784">

### diff 的包级展开预算是 UD-12 显式例外：每侧各用一个 WorkMeter::new(PACKAGE_WEIGHT_MAX)，XOR 另用独立 tick 计数器并在调用布尔引擎前计费；其他命令不得照搬，预算常量不改，超限不降级

diff 的包级展开预算是 UD-12 显式例外：每侧各用一个 WorkMeter::new(PACKAGE_WEIGHT_MAX)，XOR 另用独立 tick 计数器并在调用布尔引擎前计费；其他命令不得照搬，预算常量不改，超限不降级

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-b2bcd87194bc9fab" title="CLI 参数校验接受的数值范围，必须保证所有派生输出坐标（如 坐标 − align）仍在 JSON 安全整数范围内；否则在输出前发出明确的 Blocked 诊断，不得落入 internal" sourceRef="session:20261216-diff-x2-query:KDC-b2bcd87194bc9fab">

### CLI 参数校验接受的数值范围，必须保证所有派生输出坐标（如 坐标 − align）仍在 JSON 安全整数范围内；否则在输出前发出明确的 Blocked 诊断，不得落入 internal

CLI 参数校验接受的数值范围，必须保证所有派生输出坐标（如 坐标 − align）仍在 JSON 安全整数范围内；否则在输出前发出明确的 Blocked 诊断，不得落入 internal

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-21" sid="S-20261220-b4cc219cf0eef59c" title="Excellon 坐标 LSB 按单位取该单位下坐标实际打印的最大小数位数（全零坐标不计入），带小数点格式不按 Exact 处理，避免精度不同的两版把同一个孔误报成 removed + added" sourceRef="session:20261216-diff-x2-query:KDC-b4cc219cf0eef59c">

### Excellon 坐标 LSB 按单位取该单位下坐标实际打印的最大小数位数（全零坐标不计入），带小数点格式不按 Exact 处理，避免精度不同的两版把同一个孔误报成 removed + added

Excellon 坐标 LSB 按单位取该单位下坐标实际打印的最大小数位数（全零坐标不计入），带小数点格式不按 Exact 处理，避免精度不同的两版把同一个孔误报成 removed + added

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-bd7c04f98fae3409" title="Region 的 GeoKey.points 必须包含圆弧段圆心，圆心随 align 平移并与端点一样按容差比较；凡会被平移或按容差比较的坐标都不得编码进 extra 字节" sourceRef="session:20261216-diff-x2-query:KDC-bd7c04f98fae3409">

### Region 的 GeoKey.points 必须包含圆弧段圆心，圆心随 align 平移并与端点一样按容差比较；凡会被平移或按容差比较的坐标都不得编码进 extra 字节

Region 的 GeoKey.points 必须包含圆弧段圆心，圆心随 align 平移并与端点一样按容差比较；凡会被平移或按容差比较的坐标都不得编码进 extra 字节

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-cd46392b93d80179" title="diff 诊断的 span、id、affected_outputs、resolve_with 一律带 old: / new: 侧前缀；两侧诊断并入信封时按 id 去重，data 引用的每个诊断 id 都必须存在于信封中" sourceRef="session:20261216-diff-x2-query:KDC-cd46392b93d80179">

### diff 诊断的 span、id、affected_outputs、resolve_with 一律带 old: / new: 侧前缀；两侧诊断并入信封时按 id 去重，data 引用的每个诊断 id 都必须存在于信封中

diff 诊断的 span、id、affected_outputs、resolve_with 一律带 old: / new: 侧前缀；两侧诊断并入信封时按 id 去重，data 引用的每个诊断 id 都必须存在于信封中

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-ce61f74e637f5530" title="判断两侧图元几何相同（如 XOR identical_items）时必须逐字段显式比较几何（坐标、尺寸、region validity 与轮廓段、极性；Group 只比 at 与逐个部件），不得直接用 Shape / Contour / A" sourceRef="session:20261216-diff-x2-query:KDC-ce61f74e637f5530">

### 判断两侧图元几何相同（如 XOR identical_items）时必须逐字段显式比较几何（坐标、尺寸、region validity 与轮廓段、极性；Group 只比 at 与逐个部件），不得直接用 Shape / Contour / A

判断两侧图元几何相同（如 XOR identical_items）时必须逐字段显式比较几何（坐标、尺寸、region validity 与轮廓段、极性；Group 只比 at 与逐个部件），不得直接用 Shape / Contour / Arc 的派生 PartialEq，因为它会带入 Contour.pos（SrcPos）与 GroupKey（D 码 / 变换缓存键），把纯表示变化误判为几何变化

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-cf03e81be1260d13" title="diff 的 query↔diff 行计数不变式测试，fixture 必须覆盖一侧镀铜未知、另一侧镀铜已知的组合；只断言 PoolOutcome 不算覆盖接线层" sourceRef="session:20261216-diff-x2-query:KDC-cf03e81be1260d13">

### diff 的 query↔diff 行计数不变式测试，fixture 必须覆盖一侧镀铜未知、另一侧镀铜已知的组合；只断言 PoolOutcome 不算覆盖接线层

diff 的 query↔diff 行计数不变式测试，fixture 必须覆盖一侧镀铜未知、另一侧镀铜已知的组合；只断言 PoolOutcome 不算覆盖接线层

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-f81eb9d70bede491" title="某池或某输入被 Blocked 时，结论可能依赖它的对侧剩余对象都必须标为 Blocked 并引用同一诊断，不得按确定的 added / removed 输出" sourceRef="session:20261216-diff-x2-query:KDC-f81eb9d70bede491">

### 某池或某输入被 Blocked 时，结论可能依赖它的对侧剩余对象都必须标为 Blocked 并引用同一诊断，不得按确定的 added / removed 输出

某池或某输入被 Blocked 时，结论可能依赖它的对侧剩余对象都必须标为 Blocked 并引用同一诊断，不得按确定的 added / removed 输出

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261221-fa8abdd498bb3506" title="XNC TA / TO 名称按 Gerber 名称文法校验时，必须把带前导 '.' 的片段交给 valid_name；先剥掉 '.' 再校验会让 valid_name 再剥一次点，从而放行 TA..X" sourceRef="session:20261216-diff-x2-query:KDC-fa8abdd498bb3506">

### XNC TA / TO 名称按 Gerber 名称文法校验时，必须把带前导 '.' 的片段交给 valid_name；先剥掉 '.' 再校验会让 valid_name 再剥一次点，从而放行 TA..X

XNC TA / TO 名称按 Gerber 名称文法校验时，必须把带前导 '.' 的片段交给 valid_name；先剥掉 '.' 再校验会让 valid_name 再剥一次点，从而放行 TA..X

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,manual" date="2026-12-21" sid="S-20261221-ce654614724806c3" title="GAP-1 的延迟观测以 CI 作业 perf-c4 为准：certified 断言阻断，超 5000 ms 预算只告警（ISS-20261218-002）" sourceRef="session:20261221-companion-s3-pr-merge:KDC-ce654614724806c3" supersedes="S-20261217-fd86ac7e7e171d92">

### GAP-1 的延迟观测以 CI 作业 perf-c4 为准：certified 断言阻断，超 5000 ms 预算只告警（ISS-20261218-002）

GAP-1 的延迟观测以 CI 作业 perf-c4 为准：在 ubuntu-latest 上用 scripts/ci/gen-c4-scale.sh 按字节重建语料（sha256 af1b2928…0380314），预热 1 次后计时 3 次取中位数，预算 5000 ms。每次都断言结果为 certified 且 uncertain=false，违反即失败（阻断）；中位数超预算只发 ::warning，不阻断。

原因：GitHub runner 上同一份代码的中位数波动约 ±30%（4089–6335 ms），而预算余量只有 0–9%，绝对阈值会持续误报；计时步骤失败还会跳过同一 job 中后续的 measure-adversarial / measure-package 守护。改为同一 runner 上的相对 A/B 判定（ISS-20261218-002）之后，才能把延迟恢复为门禁。本地数据只作参考。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-21" sid="S-20261220-6a2462c0140ae6ec" title="acid_trap 测试独立求 S-B 弦真值时不得对两侧弦端点同时做 N 倍放大后求夹角；先取每轴 floor / ceil 的整数盒，再对角点求并集，避免 u128 溢出" sourceRef="session:20261220-ralph-s2-correctness:KDC-6a2462c0140ae6ec">

### acid_trap 测试独立求 S-B 弦真值时不得对两侧弦端点同时做 N 倍放大后求夹角；先取每轴 floor / ceil 的整数盒，再对角点求并集，避免 u128 溢出

acid_trap 测试独立求 S-B 弦真值时不得对两侧弦端点同时做 N 倍放大后求夹角；先取每轴 floor / ceil 的整数盒，再对角点求并集，避免 u128 溢出

</spec-entry>
