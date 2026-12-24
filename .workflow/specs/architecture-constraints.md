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

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-16" sid="S-20261216-1a3e656a4cf54f7f" title="D4：上传包只有 Excellon、没有 Gerber 可作几何印证时，沿用有 Gerber 时的规则。没有标准声明（M48 头 / X2 / XNC 属性）也没有白名单生成器注释时，chosen=null，单位 / 零省略 / 位数相关字" sourceRef="session:20261216-core-parse-measure:KDC-1a3e656a4cf54f7f" status="deprecated" superseded-by="S-20261224-w3t4">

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

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-20" sid="S-20261220-9655531f1e0660cb" title="copper_to_edge 对板框外铜采用方案 B：不接触 Profile 中心线、且有顶点在中心线包围盒外的铜岛判 uncertain(copper_outside_outline)；包围盒内的板外铜仍按距离判，作为已知限制关联 ISS" sourceRef="session:20261220-ralph-s2-correctness:KDC-9655531f1e0660cb" status="deprecated" superseded-by="S-20261220-f0425dcbc6ab064a">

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

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-095272eaa3b13840" title="measure、audit、render 的 status 和 audit 的判定只作度量，不作 L1 判据；inspect 的 status 必须是 ok" sourceRef="session:20261221-ralph-corpus-validation:KDC-095272eaa3b13840">

### measure、audit、render 的 status 和 audit 的判定只作度量，不作 L1 判据；inspect 的 status 必须是 ok

measure、audit、render 的 status 和 audit 的判定只作度量，不作 L1 判据；inspect 的 status 必须是 ok

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-2642d2c792adb6a4" title="truth.toml 必须用 serde deny_unknown_fields 解析，并校验 schema_version == 2 且 board == 目录 id" sourceRef="session:20261221-ralph-corpus-validation:KDC-2642d2c792adb6a4">

### truth.toml 必须用 serde deny_unknown_fields 解析，并校验 schema_version == 2 且 board == 目录 id

truth.toml 必须用 serde deny_unknown_fields 解析，并校验 schema_version == 2 且 board == 目录 id

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-59c24f1ba03567ef" title="语料 pin 只在 fixtures/external/copperlens-corpus/pin.tsv 登记一处（url&lt;TAB&gt;40 位小写 commit），拉取脚本与测试都从这里读；测试必须校验缓存的 .git/HEAD 等于 pi" sourceRef="session:20261221-ralph-corpus-validation:KDC-59c24f1ba03567ef">

### 语料 pin 只在 fixtures/external/copperlens-corpus/pin.tsv 登记一处（url<TAB>40 位小写 commit），拉取脚本与测试都从这里读；测试必须校验缓存的 .git/HEAD 等于 pi

语料 pin 只在 fixtures/external/copperlens-corpus/pin.tsv 登记一处（url<TAB>40 位小写 commit），拉取脚本与测试都从这里读；测试必须校验缓存的 .git/HEAD 等于 pin

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-7c60bfde274f21fc" title="已登记的 known-defects 检查一旦通过（xpass）就判失败，必须删掉该行；登记的 board 或 fact 在语料中已不存在时同样判失败" sourceRef="session:20261221-ralph-corpus-validation:KDC-7c60bfde274f21fc">

### 已登记的 known-defects 检查一旦通过（xpass）就判失败，必须删掉该行；登记的 board 或 fact 在语料中已不存在时同样判失败

已登记的 known-defects 检查一旦通过（xpass）就判失败，必须删掉该行；登记的 board 或 fact 在语料中已不存在时同样判失败

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-90057cfbe6d9a825" title="corpus manifest [facts] 中的每个事实名都必须在测试的 FACTS 映射表里有对应项，映射表也不能多出 manifest 没有的名字，两边 unit 必须一致；不满足就硬失败，不能用 known-defects 豁免" sourceRef="session:20261221-ralph-corpus-validation:KDC-90057cfbe6d9a825">

### corpus manifest [facts] 中的每个事实名都必须在测试的 FACTS 映射表里有对应项，映射表也不能多出 manifest 没有的名字，两边 unit 必须一致；不满足就硬失败，不能用 known-defects 豁免

corpus manifest [facts] 中的每个事实名都必须在测试的 FACTS 映射表里有对应项，映射表也不能多出 manifest 没有的名字，两边 unit 必须一致；不满足就硬失败，不能用 known-defects 豁免

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-d691c57fedabebeb" title="只能用 known-defects 豁免 fact:&lt;name&gt; 和 l1:inspect:{blocked,unrecognized_file,no_copper,no_files}、l1:render:image_sha_mismatc" sourceRef="session:20261221-ralph-corpus-validation:KDC-d691c57fedabebeb">

### 只能用 known-defects 豁免 fact:<name> 和 l1:inspect:{blocked,unrecognized_file,no_copper,no_files}、l1:render:image_sha_mismatc

只能用 known-defects 豁免 fact:<name> 和 l1:inspect:{blocked,unrecognized_file,no_copper,no_files}、l1:render:image_sha_mismatch；timeout、panic、exit 非 0、JSON 非法、ok!=true、多次运行输出不一致都不能豁免

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-e5e34155b798f5dd" title="语料只能经 scripts/fixtures/fetch-corpus.sh 拉到 fixtures/external/.cache/_copperlens-corpus/&lt;commit&gt;/；板文件、render 产物都不入库，也不作为 C" sourceRef="session:20261221-ralph-corpus-validation:KDC-e5e34155b798f5dd">

### 语料只能经 scripts/fixtures/fetch-corpus.sh 拉到 fixtures/external/.cache/_copperlens-corpus/<commit>/；板文件、render 产物都不入库，也不作为 C

语料只能经 scripts/fixtures/fetch-corpus.sh 拉到 fixtures/external/.cache/_copperlens-corpus/<commit>/；板文件、render 产物都不入库，也不作为 CI artifact 上传

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261221-f2318bab4d824948" title="拉取方式：git init + fetch --depth 1 --no-tags &lt;https url&gt; &lt;40 位 SHA&gt; + checkout --detach FETCH_HEAD，按 commit id 做内容寻址；不用 Git" sourceRef="session:20261221-ralph-corpus-validation:KDC-f2318bab4d824948">

### 拉取方式：git init + fetch --depth 1 --no-tags <https url> <40 位 SHA> + checkout --detach FETCH_HEAD，按 commit id 做内容寻址；不用 Git

拉取方式：git init + fetch --depth 1 --no-tags <https url> <40 位 SHA> + checkout --detach FETCH_HEAD，按 commit id 做内容寻址；不用 GitHub archive tarball，因为它的字节不保证稳定，还得额外 pin 一个 sha256

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261221-f40e9066535da4f7" title="新建独立的 cargo feature corpus-validation，测试目标为 corpus_validation，不复用 external-corpus（sources.tsv 为空时其测试会失败）；测试以 cargo test " sourceRef="session:20261221-ralph-corpus-validation:KDC-f40e9066535da4f7">

### 新建独立的 cargo feature corpus-validation，测试目标为 corpus_validation，不复用 external-corpus（sources.tsv 为空时其测试会失败）；测试以 cargo test 

新建独立的 cargo feature corpus-validation，测试目标为 corpus_validation，不复用 external-corpus（sources.tsv 为空时其测试会失败）；测试以 cargo test --release 运行，被测的是 CARGO_BIN_EXE 指向的 release 二进制

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261221-f96215eabbc0625d" title="fact→命令/JSON 路径的映射是 corpus_validation.rs 里的 Rust 常量表（Pointer 或 Len 两种 JSON Pointer 提取），不用 fixtures/ 下的数据文件，也不移植 resolve_" sourceRef="session:20261221-ralph-corpus-validation:KDC-f96215eabbc0625d" status="deprecated" superseded-by="S-20261222-bc444860c668b96b">

### fact→命令/JSON 路径的映射是 corpus_validation.rs 里的 Rust 常量表（Pointer 或 Len 两种 JSON Pointer 提取），不用 fixtures/ 下的数据文件，也不移植 resolve_

fact→命令/JSON 路径的映射是 corpus_validation.rs 里的 Rust 常量表（Pointer 或 Len 两种 JSON Pointer 提取），不用 fixtures/ 下的数据文件，也不移植 resolve_path 那套路径语法

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261221-0f86f5dff462decf" title="测试数量判据用“0 failed、passed 不少于计划数、计划列出的每个测试名都出现在 cargo test -- --list 中”，不要求精确测试总数" sourceRef="session:20261221-ralph-corpus-validation:KDC-0f86f5dff462decf">

### 测试数量判据用“0 failed、passed 不少于计划数、计划列出的每个测试名都出现在 cargo test -- --list 中”，不要求精确测试总数

测试数量判据用“0 failed、passed 不少于计划数、计划列出的每个测试名都出现在 cargo test -- --list 中”，不要求精确测试总数

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-1823a9baba30826a" title="用 | tee 存证的门禁命令必须先 set -o pipefail，证据末行写 EXIT &lt;code&gt;；判断门禁看 test result 行与退出码，不只看管道 rc" sourceRef="session:20261221-ralph-corpus-validation:KDC-1823a9baba30826a">

### 用 | tee 存证的门禁命令必须先 set -o pipefail，证据末行写 EXIT <code>；判断门禁看 test result 行与退出码，不只看管道 rc

用 | tee 存证的门禁命令必须先 set -o pipefail，证据末行写 EXIT <code>；判断门禁看 test result 行与退出码，不只看管道 rc

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-a11ac29814f5fe30" title="提交只 git add 本任务 files[] 中的显式路径，严禁 git add -A / git add .（仓内有大量未跟踪的 .workflow/、.claude/、docs/idea.md）" sourceRef="session:20261221-ralph-corpus-validation:KDC-a11ac29814f5fe30">

### 提交只 git add 本任务 files[] 中的显式路径，严禁 git add -A / git add .（仓内有大量未跟踪的 .workflow/、.claude/、docs/idea.md）

提交只 git add 本任务 files[] 中的显式路径，严禁 git add -A / git add .（仓内有大量未跟踪的 .workflow/、.claude/、docs/idea.md）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-d23f372f0bd68210" title="corpus 验证测试在 warnings=deny 且禁止 #[allow] 的工作区内实现：定义的每个结构体字段、枚举变体、常量和函数都必须有真实读取方（derive 的 PartialEq 不算读取），否则删除；不得用 #[allow" sourceRef="session:20261221-ralph-corpus-validation:KDC-d23f372f0bd68210">

### corpus 验证测试在 warnings=deny 且禁止 #[allow] 的工作区内实现：定义的每个结构体字段、枚举变体、常量和函数都必须有真实读取方（derive 的 PartialEq 不算读取），否则删除；不得用 #[allow

corpus 验证测试在 warnings=deny 且禁止 #[allow] 的工作区内实现：定义的每个结构体字段、枚举变体、常量和函数都必须有真实读取方（derive 的 PartialEq 不算读取），否则删除；不得用 #[allow(dead_code)] 或下划线改名规避

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-2435dc3c7e067c63" title="corpus_validation 中某命令出现任何不可豁免的 L1 失败时，该命令的可登记检查不再判 pass/xpass、输出不供 L2 使用；该板 known-defects 登记却因此未被判定的行一律按 CORPUS-FAIL（un" sourceRef="session:20261221-ralph-corpus-validation:KDC-2435dc3c7e067c63">

### corpus_validation 中某命令出现任何不可豁免的 L1 失败时，该命令的可登记检查不再判 pass/xpass、输出不供 L2 使用；该板 known-defects 登记却因此未被判定的行一律按 CORPUS-FAIL（un

corpus_validation 中某命令出现任何不可豁免的 L1 失败时，该命令的可登记检查不再判 pass/xpass、输出不供 L2 使用；该板 known-defects 登记却因此未被判定的行一律按 CORPUS-FAIL（unevaluated）阻断，不能算 xfail

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-e2ff06c2a7071cc7" title="toml 开发依赖保持 default-features = false, features = [&quot;serde&quot;, &quot;parse&quot;]；不得加 std 或 display（会让 Cargo.lock 多出 toml_writer），错误消息" sourceRef="session:20261221-ralph-corpus-validation:KDC-e2ff06c2a7071cc7">

### toml 开发依赖保持 default-features = false, features = ["serde", "parse"]；不得加 std 或 display（会让 Cargo.lock 多出 toml_writer），错误消息

toml 开发依赖保持 default-features = false, features = ["serde", "parse"]；不得加 std 或 display（会让 Cargo.lock 多出 toml_writer），错误消息中的 toml::Value 用 {:?} 打印

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261221-832c9ea5f0a31911" title="加入工作树干净检查后，不再用修改缓存工作树的方式触发 L2 或 zip sha 失败负例（会先在 L0 报 worktree not clean），L2 判定路径由单元测试覆盖" sourceRef="session:20261221-ralph-corpus-validation:KDC-832c9ea5f0a31911">

### 加入工作树干净检查后，不再用修改缓存工作树的方式触发 L2 或 zip sha 失败负例（会先在 L0 报 worktree not clean），L2 判定路径由单元测试覆盖

加入工作树干净检查后，不再用修改缓存工作树的方式触发 L2 或 zip sha 失败负例（会先在 L0 报 worktree not clean），L2 判定路径由单元测试覆盖

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-f0aef2e70c1eea37" title="corpus L0 消息只含相对路径：调用 git 时 stderr 不得拼进 L0 消息，只报退出状态" sourceRef="session:20261221-ralph-corpus-validation:KDC-f0aef2e70c1eea37">

### corpus L0 消息只含相对路径：调用 git 时 stderr 不得拼进 L0 消息，只报退出状态

corpus L0 消息只含相对路径：调用 git 时 stderr 不得拼进 L0 消息，只报退出状态

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-727d2a19591fee62" title="corpus 端到端负例只能改 gitignored 缓存，结束前必须恢复到 HEAD=pin 且工作树干净；恢复前先 git ls-remote 探测网络（fetch-corpus.sh 遇脏缓存先删再取），离线时用 git checko" sourceRef="session:20261221-ralph-corpus-validation:KDC-727d2a19591fee62">

### corpus 端到端负例只能改 gitignored 缓存，结束前必须恢复到 HEAD=pin 且工作树干净；恢复前先 git ls-remote 探测网络（fetch-corpus.sh 遇脏缓存先删再取），离线时用 git checko

corpus 端到端负例只能改 gitignored 缓存，结束前必须恢复到 HEAD=pin 且工作树干净；恢复前先 git ls-remote 探测网络（fetch-corpus.sh 遇脏缓存先删再取），离线时用 git checkout 恢复，不能用其他本地 corpus 副本当来源

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261222-937e58a3dd8400d4" title="ruleset main-protection 允许仓库 admin 以 pull_request 模式绕过，只用于 runner 容量等基础设施导致的必需检查无法完成；代码失败不得绕过" sourceRef="session:20261221-ralph-corpus-validation:KDC-937e58a3dd8400d4">

### ruleset main-protection 允许仓库 admin 以 pull_request 模式绕过，只用于 runner 容量等基础设施导致的必需检查无法完成；代码失败不得绕过

ruleset main-protection 允许仓库 admin 以 pull_request 模式绕过，只用于 runner 容量等基础设施导致的必需检查无法完成；代码失败不得绕过

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261222-d2388a04cac743b4" title="本仓 CI 的 push 只对 main 触发，PR 分支只由 pull_request 跑一遍；新增 workflow 时保持同样触发方式，避免同一 commit 重复占用 macOS runner" sourceRef="session:20261221-ralph-corpus-validation:KDC-d2388a04cac743b4">

### 本仓 CI 的 push 只对 main 触发，PR 分支只由 pull_request 跑一遍；新增 workflow 时保持同样触发方式，避免同一 commit 重复占用 macOS runner

本仓 CI 的 push 只对 main 触发，PR 分支只由 pull_request 跑一遍；新增 workflow 时保持同样触发方式，避免同一 commit 重复占用 macOS runner

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261221-f8bdc4e5c9228c7e" title="对嵌在另一个仓库 gitignored 路径下的 git 工作树做 git status 等校验时，必须用 --git-dir=&lt;dir&gt;/.git --work-tree=&lt;dir&gt;，或先确认 rev-parse --show-tople" sourceRef="session:20261221-ralph-corpus-validation:KDC-f8bdc4e5c9228c7e">

### 对嵌在另一个仓库 gitignored 路径下的 git 工作树做 git status 等校验时，必须用 --git-dir=<dir>/.git --work-tree=<dir>，或先确认 rev-parse --show-tople

对嵌在另一个仓库 gitignored 路径下的 git 工作树做 git status 等校验时，必须用 --git-dir=<dir>/.git --work-tree=<dir>，或先确认 rev-parse --show-toplevel 等于该目录；.git/HEAD 文件存在不能保证 git -C 不向上发现外层仓库，外层仓库忽略该目录时 status 为空会误判干净

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261220-aa624360a0e77959" title="measure annular_ring 对带孔焊盘维持 base 保守行为（no_measured_holes + measure_hole_without_pad），pad_hole 出数路径待 ISS-20261220-014 先裁定" sourceRef="session:20261220-ralph-s2-correctness:KDC-aa624360a0e77959">

### measure annular_ring 对带孔焊盘维持 base 保守行为（no_measured_holes + measure_hole_without_pad），pad_hole 出数路径待 ISS-20261220-014 先裁定

measure annular_ring 对带孔焊盘维持 base 保守行为（no_measured_holes + measure_hole_without_pad），pad_hole 出数路径待 ISS-20261220-014 先裁定图元子集口径（UD-2）并闭合 E-CORNER-CLASS 后再重新设计

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,manual" date="2026-12-22" sid="S-20261220-f0425dcbc6ab064a" title="copper_to_edge 板框外铜（D-012 方案 B）：中心线包围盒外且不接触中心线的铜岛判 uncertain(copper_outside_outline)，盒内板外铜按距离判" sourceRef="session:20261220-ralph-s2-correctness:KDC-f0425dcbc6ab064a" supersedes="S-20261220-9655531f1e0660cb">

### copper_to_edge 板框外铜（D-012 方案 B）：中心线包围盒外且不接触中心线的铜岛判 uncertain(copper_outside_outline)，盒内板外铜按距离判

copper_to_edge 不串链、不判板框闭合。铜岛不接触中心线（没有候选，或距离区间下界 > 0），且外轮廓有顶点落在全部中心线核心包围盒外扩 (dev_max + slack) 之外时，必在全部闭合板框环之外：距离判定为 fail 的保持 fail；否则判 uncertain，原因 copper_outside_outline——半径外的岛经 FindingSink::count_beyond_uncertain 计入 counts 并记 scope reasons（先取 judge_beyond 的集合原因），半径内的岛列 finding。包围盒内的板外铜（异形板凹口、cutout）仍只按距离判，是已知限制，归 ISS-20261219-007。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261218-4349b9011a8c243a" title="G1 单层预检采用 V1（局部平均行长 + 非凸边包围盒接触）；zig 计数级 ≥ 0.5、R5 证书段保真度 ≥ 0.55 是用户裁定的临时放宽，由 ISS-20261218-009 跟踪收紧。" sourceRef="session:20261216-core-parse-measure:KDC-4349b9011a8c243a">

### G1 单层预检采用 V1（局部平均行长 + 非凸边包围盒接触）；zig 计数级 ≥ 0.5、R5 证书段保真度 ≥ 0.55 是用户裁定的临时放宽，由 ISS-20261218-009 跟踪收紧。

G1 单层预检采用 V1（局部平均行长 + 非凸边包围盒接触）；zig 计数级 ≥ 0.5、R5 证书段保真度 ≥ 0.55 是用户裁定的临时放宽，由 ISS-20261218-009 跟踪收紧。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261221-3bfd6729d843ce0a" title="钻孔池 Blocked 的影响按跨池阻断传播处理：unknown 池 Blocked 时，对侧可能与其配对的剩余对象标 Blocked 并引用同一诊断，传播双向并迭代到不动点" sourceRef="session:20261216-diff-x2-query:KDC-3bfd6729d843ce0a">

### 钻孔池 Blocked 的影响按跨池阻断传播处理：unknown 池 Blocked 时，对侧可能与其配对的剩余对象标 Blocked 并引用同一诊断，传播双向并迭代到不动点

钻孔池 Blocked 的影响按跨池阻断传播处理：unknown 池 Blocked 时，对侧可能与其配对的剩余对象标 Blocked 并引用同一诊断，传播双向并迭代到不动点

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261222-229e612f0c3280c8" title="升级 corpus pin 时，pin.tsv、FACTS / PAIR_FACTS 与对应的 known-defects 登记行必须在同一提交，否则 L0 双向一致或 stale 检查会使中间提交失败" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-229e612f0c3280c8">

### 升级 corpus pin 时，pin.tsv、FACTS / PAIR_FACTS 与对应的 known-defects 登记行必须在同一提交，否则 L0 双向一致或 stale 检查会使中间提交失败

升级 corpus pin 时，pin.tsv、FACTS / PAIR_FACTS 与对应的 known-defects 登记行必须在同一提交，否则 L0 双向一致或 stale 检查会使中间提交失败

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261222-3b4a7ff419e0f877" title="corpus 的内层铜事实 inner&lt;N&gt; 必须按 inspect data.layers 中 copper_index == N+1 的唯一铜层取 path，再按 path 关联 measure 输出；不得依赖 measure data" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-3b4a7ff419e0f877">

### corpus 的内层铜事实 inner<N> 必须按 inspect data.layers 中 copper_index == N+1 的唯一铜层取 path，再按 path 关联 measure 输出；不得依赖 measure data

corpus 的内层铜事实 inner<N> 必须按 inspect data.layers 中 copper_index == N+1 的唯一铜层取 path，再按 path 关联 measure 输出；不得依赖 measure data.layers 的顺序（按文件名排序）

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261222-be7c0dfd92e40e90" title="known-defects 登记 fact:&lt;name&gt; 只豁免无值（FactError）；取到值但与真值不符时，登记与否都判失败；登记且相符仍为 xpass 失败；文件格式与 check 词表不变" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-be7c0dfd92e40e90" status="deprecated" superseded-by="S-20261224-0dec85e4dbe17239">

### known-defects 登记 fact:<name> 只豁免无值（FactError）；取到值但与真值不符时，登记与否都判失败；登记且相符仍为 xpass 失败；文件格式与 check 词表不变

known-defects 登记 fact:<name> 只豁免无值（FactError）；取到值但与真值不符时，登记与否都判失败；登记且相符仍为 xpass 失败；文件格式与 check 词表不变

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261222-a58e9609ecba4ff2" title="用 git diff 证明产品代码未改时，pathspec 必须写成 ':(glob)crates/*/src/**'；加引号的 'crates/*/src' 不匹配任何文件，判据恒通过" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-a58e9609ecba4ff2">

### 用 git diff 证明产品代码未改时，pathspec 必须写成 ':(glob)crates/*/src/**'；加引号的 'crates/*/src' 不匹配任何文件，判据恒通过

用 git diff 证明产品代码未改时，pathspec 必须写成 ':(glob)crates/*/src/**'；加引号的 'crates/*/src' 不匹配任何文件，判据恒通过

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-22" sid="S-20261222-6e8e1cc1e1d6b369" title="corpus 行数与逐条比对判据只能读单独运行端到端测试（--exact corpus_validation --nocapture）的证据；单测用 --exact --skip corpus_validation 另行存证，避免单测打印的" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-6e8e1cc1e1d6b369">

### corpus 行数与逐条比对判据只能读单独运行端到端测试（--exact corpus_validation --nocapture）的证据；单测用 --exact --skip corpus_validation 另行存证，避免单测打印的

corpus 行数与逐条比对判据只能读单独运行端到端测试（--exact corpus_validation --nocapture）的证据；单测用 --exact --skip corpus_validation 另行存证，避免单测打印的 CORPUS 行混入

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-22" sid="S-20261222-f04f893aa9ac5f02" title="需要改 known-defects.tsv 或 pin.tsv 的 corpus 端到端负例在一次性克隆里运行，不改主工作树的已跟踪文件与缓存；需要触发 L2 失败时，把改动提交为克隆缓存里的新 commit 并让克隆的 pin 指向它" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-f04f893aa9ac5f02">

### 需要改 known-defects.tsv 或 pin.tsv 的 corpus 端到端负例在一次性克隆里运行，不改主工作树的已跟踪文件与缓存；需要触发 L2 失败时，把改动提交为克隆缓存里的新 commit 并让克隆的 pin 指向它

需要改 known-defects.tsv 或 pin.tsv 的 corpus 端到端负例在一次性克隆里运行，不改主工作树的已跟踪文件与缓存；需要触发 L2 失败时，把改动提交为克隆缓存里的新 commit 并让克隆的 pin 指向它

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-0fe7431a2f4a60e9" title="判断铜在板框内必须按连通分量做奇偶判断并排除与中心线接触，不得用包围盒或整层总奇偶" sourceRef="session:20261222-ralph-inferred-outline:KDC-0fe7431a2f4a60e9">

### 判断铜在板框内必须按连通分量做奇偶判断并排除与中心线接触，不得用包围盒或整层总奇偶

判断铜在板框内必须按连通分量做奇偶判断并排除与中心线接触，不得用包围盒或整层总奇偶

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-15693442f81d86bf" title="几何推断的板框不得用于钻孔格式候选的几何印证；GM1 文件名回退的现有行为除外" sourceRef="session:20261222-ralph-inferred-outline:KDC-15693442f81d86bf">

### 几何推断的板框不得用于钻孔格式候选的几何印证；GM1 文件名回退的现有行为除外

几何推断的板框不得用于钻孔格式候选的几何印证；GM1 文件名回退的现有行为除外

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261222-4fad8c2ec4d7347b" title="GM&lt;n&gt; 候选唯一按文件名计：仅由文件名声明为 Other 的 GM&lt;n&gt; 恰好一个且 n≥2，几何不参与挑选" sourceRef="session:20261222-ralph-inferred-outline:KDC-4fad8c2ec4d7347b">

### GM<n> 候选唯一按文件名计：仅由文件名声明为 Other 的 GM<n> 恰好一个且 n≥2，几何不参与挑选

GM<n> 候选唯一按文件名计：仅由文件名声明为 Other 的 GM<n> 恰好一个且 n≥2，几何不参与挑选

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-5f3fbf5c8555bd8b" title="推断板框必须以显式布尔 inferred 标记，不得由 confidence 或 role_detail 推导，也不得改变 outline.source 的取值" sourceRef="session:20261222-ralph-inferred-outline:KDC-5f3fbf5c8555bd8b">

### 推断板框必须以显式布尔 inferred 标记，不得由 confidence 或 role_detail 推导，也不得改变 outline.source 的取值

推断板框必须以显式布尔 inferred 标记，不得由 confidence 或 role_detail 推导，也不得改变 outline.source 的取值

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-689580ab40e0926a" title="copper_to_edge 对推断板框必须把 coverage_loss 传入每个 judge / count_beyond 调用，不能只记 scope 级原因" sourceRef="session:20261222-ralph-inferred-outline:KDC-689580ab40e0926a">

### copper_to_edge 对推断板框必须把 coverage_loss 传入每个 judge / count_beyond 调用，不能只记 scope 级原因

copper_to_edge 对推断板框必须把 coverage_loss 传入每个 judge / count_beyond 调用，不能只记 scope 级原因

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261222-5eeaf6dbc26ba54b" title="判断 gbrjob 未声明 Size 时，要求其导入没有任何诊断：Size 写了非法值时解析结果为 None，不等于未声明；GM1 回退沿用原条件" sourceRef="session:20261222-ralph-inferred-outline:KDC-5eeaf6dbc26ba54b">

### 判断 gbrjob 未声明 Size 时，要求其导入没有任何诊断：Size 写了非法值时解析结果为 None，不等于未声明；GM1 回退沿用原条件

判断 gbrjob 未声明 Size 时，要求其导入没有任何诊断：Size 写了非法值时解析结果为 None，不等于未声明；GM1 回退沿用原条件

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-e91faa21f0fb29f0" title="推断结论依赖“全部某类层”时，前置条件必须覆盖未成为层的输入文件（无法识别、因内容重复被丢弃、gbrjob 声明但缺失），不能只检查已建立的层" sourceRef="session:20261222-ralph-inferred-outline:KDC-e91faa21f0fb29f0">

### 推断结论依赖“全部某类层”时，前置条件必须覆盖未成为层的输入文件（无法识别、因内容重复被丢弃、gbrjob 声明但缺失），不能只检查已建立的层

推断结论依赖“全部某类层”时，前置条件必须覆盖未成为层的输入文件（无法识别、因内容重复被丢弃、gbrjob 声明但缺失），不能只检查已建立的层

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-23cc7156d4a06808" title="版本对两侧 inspect 的同名 L1 检查合并后只判定一次：任一侧失败即失败，两侧都通过才算通过，消息注明 old 或 new" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-23cc7156d4a06808">

### 版本对两侧 inspect 的同名 L1 检查合并后只判定一次：任一侧失败即失败，两侧都通过才算通过，消息注明 old 或 new

版本对两侧 inspect 的同名 L1 检查合并后只判定一次：任一侧失败即失败，两侧都通过才算通过，消息注明 old 或 new

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261222-44448019b7ba84ef" title="corpus 比较只用输出的 value 与真值容差，uncertain=true 不判失败，只在事实行中标出；mm² 按 1 µm² 量子换算为整数后比较" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-44448019b7ba84ef">

### corpus 比较只用输出的 value 与真值容差，uncertain=true 不判失败，只在事实行中标出；mm² 按 1 µm² 量子换算为整数后比较

corpus 比较只用输出的 value 与真值容差，uncertain=true 不判失败，只在事实行中标出；mm² 按 1 µm² 量子换算为整数后比较

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261222-5aac70dd515370fc" title="known-defects.tsv 格式不变，board 列可写 board id 或 pair id；l1:inspect 的可豁免检查名同样适用于版本对，不新增 diff 类豁免" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-5aac70dd515370fc" status="deprecated" superseded-by="S-20261224-0dec85e4dbe17239">

### known-defects.tsv 格式不变，board 列可写 board id 或 pair id；l1:inspect 的可豁免检查名同样适用于版本对，不新增 diff 类豁免

known-defects.tsv 格式不变，board 列可写 board id 或 pair id；l1:inspect 的可豁免检查名同样适用于版本对，不新增 diff 类豁免

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-7276b6b17dda719c" title="corpus L2 取值为 null、not_applicable 或前置条件不满足时，一律记为该 fact 失败，不得当作 0 或跳过；命令因不可豁免的 L1 失败而无输出时仍为 unavailable，不可登记" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-7276b6b17dda719c">

### corpus L2 取值为 null、not_applicable 或前置条件不满足时，一律记为该 fact 失败，不得当作 0 或跳过；命令因不可豁免的 L1 失败而无输出时仍为 unavailable，不可登记

corpus L2 取值为 null、not_applicable 或前置条件不满足时，一律记为该 fact 失败，不得当作 0 或跳过；命令因不可豁免的 L1 失败而无输出时仍为 unavailable，不可登记

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-9f2404a4aabb2daf" title="corpus 的 min_annular_ring 取 annular_ring.plated 与 unknown_plating 的较小值；任一类为 null 时视为无值，not_applicable 的一类忽略，两类都 not_appl" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-9f2404a4aabb2daf">

### corpus 的 min_annular_ring 取 annular_ring.plated 与 unknown_plating 的较小值；任一类为 null 时视为无值，not_applicable 的一类忽略，两类都 not_appl

corpus 的 min_annular_ring 取 annular_ring.plated 与 unknown_plating 的较小值；任一类为 null 时视为无值，not_applicable 的一类忽略，两类都 not_applicable 时视为无值

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261222-bc444860c668b96b" title="corpus 事实映射仍用 Rust 常量表，并在 Pointer / Len 之外增加按层、环宽、钻孔、XOR、板框差值取值的变体；不引入路径语法或数据文件" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-bc444860c668b96b" supersedes="S-20261221-f96215eabbc0625d">

### corpus 事实映射仍用 Rust 常量表，并在 Pointer / Len 之外增加按层、环宽、钻孔、XOR、板框差值取值的变体；不引入路径语法或数据文件

corpus 事实映射仍用 Rust 常量表，并在 Pointer / Len 之外增加按层、环宽、钻孔、XOR、板框差值取值的变体；不引入路径语法或数据文件

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261222-f35953515665fe1f" title="manifest 的 [pair_facts] 与 [[pairs]] 必填且非空，pair_facts 与测试的 PAIR_FACTS 双向一致且 unit 相同；board id 与 pair id 不得相同；不满足即 L0 失败" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-f35953515665fe1f">

### manifest 的 [pair_facts] 与 [[pairs]] 必填且非空，pair_facts 与测试的 PAIR_FACTS 双向一致且 unit 相同；board id 与 pair id 不得相同；不满足即 L0 失败

manifest 的 [pair_facts] 与 [[pairs]] 必填且非空，pair_facts 与测试的 PAIR_FACTS 双向一致且 unit 相同；board id 与 pair id 不得相同；不满足即 L0 失败

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-1b00a3f190779c44" title="Allegro 内层名中只有两种数字可作层号：分段的字母串恰为 L、LY、LYR、LAY、LAYER、ART 时紧邻其后的数字，或分段恰为字母串加两位补零数字；其余数字可能是电压或编号，一律忽略" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-1b00a3f190779c44">

### Allegro 内层名中只有两种数字可作层号：分段的字母串恰为 L、LY、LYR、LAY、LAYER、ART 时紧邻其后的数字，或分段恰为字母串加两位补零数字；其余数字可能是电压或编号，一律忽略

Allegro 内层名中只有两种数字可作层号：分段的字母串恰为 L、LY、LYR、LAY、LAYER、ART 时紧邻其后的数字，或分段恰为字母串加两位补零数字；其余数字可能是电压或编号，一律忽略

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-26bde545017b4183" title="叠层闭合检查与 DesignSpark 板框推断必须共用同一个“可能有没检查到的铜”的判断" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-26bde545017b4183">

### 叠层闭合检查与 DesignSpark 板框推断必须共用同一个“可能有没检查到的铜”的判断

叠层闭合检查与 DesignSpark 板框推断必须共用同一个“可能有没检查到的铜”的判断

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-3c4288478ca250f5" title="混有其他内容的 Allegro 板框底片角色为 other，不得作板框，也不得列入 Profile:NP 建议" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-3c4288478ca250f5">

### 混有其他内容的 Allegro 板框底片角色为 other，不得作板框，也不得列入 Profile:NP 建议

混有其他内容的 Allegro 板框底片角色为 other，不得作板框，也不得列入 Profile:NP 建议

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-44720c1f945f6dda" title="X2 属性的尾随空格只在解释 FileFunction 与 FilePolarity 时容忍，属性原文保持不变" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-44720c1f945f6dda">

### X2 属性的尾随空格只在解释 FileFunction 与 FilePolarity 时容忍，属性原文保持不变

X2 属性的尾随空格只在解释 FileFunction 与 FilePolarity 时容忍，属性原文保持不变

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-5d4a89f3385719eb" title="无法识别的文件只按扩展名与文件名规则判断是否可能为铜层，不以主干与铜层相同为判据：PADS 会随层文件输出同名报告" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-5d4a89f3385719eb">

### 无法识别的文件只按扩展名与文件名规则判断是否可能为铜层，不以主干与铜层相同为判据：PADS 会随层文件输出同名报告

无法识别的文件只按扩展名与文件名规则判断是否可能为铜层，不以主干与铜层相同为判据：PADS 会随层文件输出同名报告

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-62425b064eeb2fc6" title="Allegro 内层名的前缀写法与两位写法各自独立求顺序，不混用，顺序全部相同才给出序号；没有前缀写法的顺序且名字中另有数字时为 null" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-62425b064eeb2fc6">

### Allegro 内层名的前缀写法与两位写法各自独立求顺序，不混用，顺序全部相同才给出序号；没有前缀写法的顺序且名字中另有数字时为 null

Allegro 内层名的前缀写法与两位写法各自独立求顺序，不混用，顺序全部相同才给出序号；没有前缀写法的顺序且名字中另有数字时为 null

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-a85aec1b3899c1fa" title="GM&lt;n&gt; 板框推断要求全部铜层可测；DesignSpark Board Outline 可跳过不可测铜层，但至少一层通过，且诊断必须列出未检查的层" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-a85aec1b3899c1fa">

### GM<n> 板框推断要求全部铜层可测；DesignSpark Board Outline 可跳过不可测铜层，但至少一层通过，且诊断必须列出未检查的层

GM<n> 板框推断要求全部铜层可测；DesignSpark Board Outline 可跳过不可测铜层，但至少一层通过，且诊断必须列出未检查的层

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-ba50996be791d7c1" title="文件头认定板框时，文件名 GM&lt;n&gt; 的 Other 与之相容；其他同级矛盾仍阻断" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-ba50996be791d7c1">

### 文件头认定板框时，文件名 GM<n> 的 Other 与之相容；其他同级矛盾仍阻断

文件头认定板框时，文件名 GM<n> 的 Other 与之相容；其他同级矛盾仍阻断

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-c6b3cd963ea640d9" title="叠层本来可知且有铜层由 g04_metadata 或 Weak 文件名决定时，只要存在角色未知的 Gerber 层或未成为层的 .art/.pho 输入，就阻断叠层与 copper_layer_count" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-c6b3cd963ea640d9">

### 叠层本来可知且有铜层由 g04_metadata 或 Weak 文件名决定时，只要存在角色未知的 Gerber 层或未成为层的 .art/.pho 输入，就阻断叠层与 copper_layer_count

叠层本来可知且有铜层由 g04_metadata 或 Weak 文件名决定时，只要存在角色未知的 Gerber 层或未成为层的 .art/.pho 输入，就阻断叠层与 copper_layer_count

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-cb18384dcd876f3c" title="板框推断成功时，必须删除该文件已输出的 layer_role_unknown" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-cb18384dcd876f3c">

### 板框推断成功时，必须删除该文件已输出的 layer_role_unknown

板框推断成功时，必须删除该文件已输出的 layer_role_unknown

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-dd917e786ad173cd" title="PADS 先由文件头确认生成器，再按文件名明确词判定，来源 naming_rule、confidence 为 low；同一侧有多个铜层文件时都不采用" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-dd917e786ad173cd">

### PADS 先由文件头确认生成器，再按文件名明确词判定，来源 naming_rule、confidence 为 low；同一侧有多个铜层文件时都不采用

PADS 先由文件头确认生成器，再按文件名明确词判定，来源 naming_rule、confidence 为 low；同一侧有多个铜层文件时都不采用

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-e1210259b4ac322e" title="G04 文件头原文（Layout Name、Film Name、CLASS/SUBCLASS）不得进入任何输出，只输出静态规则名、静态原因与位置" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-e1210259b4ac322e">

### G04 文件头原文（Layout Name、Film Name、CLASS/SUBCLASS）不得进入任何输出，只输出静态规则名、静态原因与位置

G04 文件头原文（Layout Name、Film Name、CLASS/SUBCLASS）不得进入任何输出，只输出静态规则名、静态原因与位置

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-e1374a52555d77ee" title="叠层闭合检查中，因内容重复被丢弃的 .pho 若按 PADS 规则为非铜层，不算未识别的铜层" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-e1374a52555d77ee">

### 叠层闭合检查中，因内容重复被丢弃的 .pho 若按 PADS 规则为非铜层，不算未识别的铜层

叠层闭合检查中，因内容重复被丢弃的 .pho 若按 PADS 规则为非铜层，不算未识别的铜层

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-e569aae2f9ad08d2" title="Allegro 按识别记录的 CLASS/SUBCLASS 判定，来源 g04_metadata，与 Exact 文件名规则同级；内层序号只在全板只有一种顺序时给出" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-e569aae2f9ad08d2">

### Allegro 按识别记录的 CLASS/SUBCLASS 判定，来源 g04_metadata，与 Exact 文件名规则同级；内层序号只在全板只有一种顺序时给出

Allegro 按识别记录的 CLASS/SUBCLASS 判定，来源 g04_metadata，与 Exact 文件名规则同级；内层序号只在全板只有一种顺序时给出

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-f51e122e981f955d" title="内层 copper_index 只有在内层名数字恰为 2..n-1 的唯一排列时给出，否则全板内层为 null" sourceRef="session:20261223-ralph-layer-id-allegro-pads-dsp:KDC-f51e122e981f955d">

### 内层 copper_index 只有在内层名数字恰为 2..n-1 的唯一排列时给出，否则全板内层为 null

内层 copper_index 只有在内层名数字恰为 2..n-1 的唯一排列时给出，否则全板内层为 null

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-0633795a2aa744ae" title="Excellon 测试夹具一律在 fixtures/handwritten/excellon 手写仿写，不复制语料文件内容；新增夹具须同步 MANIFEST.tsv 与夹具数量断言。Allegro 的 ;FILE / ;DESIGN 注释值" sourceRef="session:20261223-ralph-excellon-completion:KDC-0633795a2aa744ae">

### Excellon 测试夹具一律在 fixtures/handwritten/excellon 手写仿写，不复制语料文件内容；新增夹具须同步 MANIFEST.tsv 与夹具数量断言。Allegro 的 ;FILE / ;DESIGN 注释值

Excellon 测试夹具一律在 fixtures/handwritten/excellon 手写仿写，不复制语料文件内容；新增夹具须同步 MANIFEST.tsv 与夹具数量断言。Allegro 的 ;FILE / ;DESIGN 注释值不提取，也不回显到任何输出。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-06ab476fd956f42f" title="等待 PR CI 时，gh pr checks --watch 遇到 GraphQL 网络错误（unexpected EOF）会以 exit 1 提前退出，这不是 CI 结果；应改用容忍网络错误的轮询，以最后一次完整的 gh pr chec" sourceRef="session:20261223-ralph-excellon-completion:KDC-06ab476fd956f42f">

### 等待 PR CI 时，gh pr checks --watch 遇到 GraphQL 网络错误（unexpected EOF）会以 exit 1 提前退出，这不是 CI 结果；应改用容忍网络错误的轮询，以最后一次完整的 gh pr chec

等待 PR CI 时，gh pr checks --watch 遇到 GraphQL 网络错误（unexpected EOF）会以 exit 1 提前退出，这不是 CI 结果；应改用容忍网络错误的轮询，以最后一次完整的 gh pr checks 输出为准。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-09d8ed8b838b59ea" title="几何印证（rerank 的 inside_outline 证据）与 DesignSpark 刀具字段宽度只能影响 Excellon 候选的置信度与 recommended，不得填 chosen；chosen 只来自格式声明、裁定认可的满位豁" sourceRef="session:20261223-ralph-excellon-completion:KDC-09d8ed8b838b59ea">

### 几何印证（rerank 的 inside_outline 证据）与 DesignSpark 刀具字段宽度只能影响 Excellon 候选的置信度与 recommended，不得填 chosen；chosen 只来自格式声明、裁定认可的满位豁

几何印证（rerank 的 inside_outline 证据）与 DesignSpark 刀具字段宽度只能影响 Excellon 候选的置信度与 recommended，不得填 chosen；chosen 只来自格式声明、裁定认可的满位豁免或用户覆盖。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-0a02263925bda1d8" title="Excellon 满位豁免（D-1）另有两个前提：文件中不得有任何 decimal（小数点格式）声明；任何含 X 或 Y 后跟数字、又无法解析的行（不论行首前缀，如 G81、G05、R02X）都按无法解析的坐标行记为 undecodable" sourceRef="session:20261223-ralph-excellon-completion:KDC-0a02263925bda1d8">

### Excellon 满位豁免（D-1）另有两个前提：文件中不得有任何 decimal（小数点格式）声明；任何含 X 或 Y 后跟数字、又无法解析的行（不论行首前缀，如 G81、G05、R02X）都按无法解析的坐标行记为 undecodable

Excellon 满位豁免（D-1）另有两个前提：文件中不得有任何 decimal（小数点格式）声明；任何含 X 或 Y 后跟数字、又无法解析的行（不论行首前缀，如 G81、G05、R02X）都按无法解析的坐标行记为 undecodable，从而阻止豁免。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-0ec90a42ddf3fd80" title="Excellon 满位豁免（D-1）的零省略 provenance 只有在零省略既没有文件声明、也没有用户覆盖时才写成 “not declared; full width”；用户覆盖了零省略时，来源必须是 UserOverride。" sourceRef="session:20261223-ralph-excellon-completion:KDC-0ec90a42ddf3fd80">

### Excellon 满位豁免（D-1）的零省略 provenance 只有在零省略既没有文件声明、也没有用户覆盖时才写成 “not declared; full width”；用户覆盖了零省略时，来源必须是 UserOverride。

Excellon 满位豁免（D-1）的零省略 provenance 只有在零省略既没有文件声明、也没有用户覆盖时才写成 “not declared; full width”；用户覆盖了零省略时，来源必须是 UserOverride。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-252b09f76735a170" title="drill_plating 覆盖产生的 excellon_override_applied 按被替换线索的来源决定措辞：只要有一条被替换线索的来源是声明（Source::is_format_declaration() 为 true），消息与" sourceRef="session:20261223-ralph-excellon-completion:KDC-252b09f76735a170">

### drill_plating 覆盖产生的 excellon_override_applied 按被替换线索的来源决定措辞：只要有一条被替换线索的来源是声明（Source::is_format_declaration() 为 true），消息与

drill_plating 覆盖产生的 excellon_override_applied 按被替换线索的来源决定措辞：只要有一条被替换线索的来源是声明（Source::is_format_declaration() 为 true），消息与位置逐字保持“replaces the plating declared in the file”；全部是推断来源时写“replaces the plating inferred from the file”。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-299f0bc10a591dad" title="Excellon R&lt;n&gt; 的“不钻孔”判定只针对可能移动当前位置或可能钻孔的行：带 X/Y 的 A/I/J 钻孔行，以及含带数字 X/Y 字的无法解析行；不带 X/Y 的单独 A/I/J 等未知命令不改变位置，其后的 R 照常从上一个孔展" sourceRef="session:20261223-ralph-excellon-completion:KDC-299f0bc10a591dad">

### Excellon R<n> 的“不钻孔”判定只针对可能移动当前位置或可能钻孔的行：带 X/Y 的 A/I/J 钻孔行，以及含带数字 X/Y 字的无法解析行；不带 X/Y 的单独 A/I/J 等未知命令不改变位置，其后的 R 照常从上一个孔展

Excellon R<n> 的“不钻孔”判定只针对可能移动当前位置或可能钻孔的行：带 X/Y 的 A/I/J 钻孔行，以及含带数字 X/Y 字的无法解析行；不带 X/Y 的单独 A/I/J 等未知命令不改变位置，其后的 R 照常从上一个孔展开。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-40e16205679251c5" title="Excellon R&lt;n&gt; 只在上一条落刀语句真正钻出孔（或是已展开的 R）时展开；钻孔模式下带 A/I/J 的行、含带数字 X/Y 字但无法解析的坐标行在语句序列中都记为“不钻孔”，其后的 R&lt;n&gt; 不展开，孔数标 untrusted，孔" sourceRef="session:20261223-ralph-excellon-completion:KDC-40e16205679251c5">

### Excellon R<n> 只在上一条落刀语句真正钻出孔（或是已展开的 R）时展开；钻孔模式下带 A/I/J 的行、含带数字 X/Y 字但无法解析的坐标行在语句序列中都记为“不钻孔”，其后的 R<n> 不展开，孔数标 untrusted，孔

Excellon R<n> 只在上一条落刀语句真正钻出孔（或是已展开的 R）时展开；钻孔模式下带 A/I/J 的行、含带数字 X/Y 字但无法解析的坐标行在语句序列中都记为“不钻孔”，其后的 R<n> 不展开，孔数标 untrusted，孔位不输出。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-4764f80dc3d33678" title="上限、阈值类的边界测试用字面值构造输入和期望（如 1_999_999 / 2_000_000），不引用被测常量，否则修改常量的变异体会存活。" sourceRef="session:20261223-ralph-excellon-completion:KDC-4764f80dc3d33678">

### 上限、阈值类的边界测试用字面值构造输入和期望（如 1_999_999 / 2_000_000），不引用被测常量，否则修改常量的变异体会存活。

上限、阈值类的边界测试用字面值构造输入和期望（如 1_999_999 / 2_000_000），不引用被测常量，否则修改常量的变异体会存活。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-5d5fb6e88ee19c19" title="Allegro Holesize 注释按严格文法识别（T 前缀可选），列入格式声明白名单，来源为 GeneratorComment（allegro:Holesize）。它只声明对应刀具的孔径（MILS 按 0.001 inch，MM 按 m" sourceRef="session:20261223-ralph-excellon-completion:KDC-5d5fb6e88ee19c19">

### Allegro Holesize 注释按严格文法识别（T 前缀可选），列入格式声明白名单，来源为 GeneratorComment（allegro:Holesize）。它只声明对应刀具的孔径（MILS 按 0.001 inch，MM 按 m

Allegro Holesize 注释按严格文法识别（T 前缀可选），列入格式声明白名单，来源为 GeneratorComment（allegro:Holesize）。它只声明对应刀具的孔径（MILS 按 0.001 inch，MM 按 mm）与镀铜属性，不作为坐标单位，也不提供零省略或位数。与 M48 的 C 孔径换算为 nm 后不一致，或同一刀具的两条 Holesize 互相不一致时，报 excellon_tool_diameter_conflict（Error）并阻断该刀具孔径，双方不设优先级；该比较只在格式已确定、可以解码时进行。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-5f8a1e63b16d759e" title="测试累积型布尔标志（flag |= cond，或循环内按“任一条满足”累积）时，必须有满足条件的元素排在不满足条件的元素之前的用例，否则把 |= 改成 = 的变异体会存活。" sourceRef="session:20261223-ralph-excellon-completion:KDC-5f8a1e63b16d759e">

### 测试累积型布尔标志（flag |= cond，或循环内按“任一条满足”累积）时，必须有满足条件的元素排在不满足条件的元素之前的用例，否则把 |= 改成 = 的变异体会存活。

测试累积型布尔标志（flag |= cond，或循环内按“任一条满足”累积）时，必须有满足条件的元素排在不满足条件的元素之前的用例，否则把 |= 改成 = 的变异体会存活。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-64be952908d864b3" title="Excellon R&lt;n&gt; 在以下情况一律不展开并保持 untrusted：位于任何 M48 头段内（包括文件中途重新进入的头段）、n=0、X 与 Y 都缺、文件内尚无钻孔、上一条几何语句是 G85 或路由。" sourceRef="session:20261223-ralph-excellon-completion:KDC-64be952908d864b3">

### Excellon R<n> 在以下情况一律不展开并保持 untrusted：位于任何 M48 头段内（包括文件中途重新进入的头段）、n=0、X 与 Y 都缺、文件内尚无钻孔、上一条几何语句是 G85 或路由。

Excellon R<n> 在以下情况一律不展开并保持 untrusted：位于任何 M48 头段内（包括文件中途重新进入的头段）、n=0、X 与 Y 都缺、文件内尚无钻孔、上一条几何语句是 G85 或路由。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-745a95de77f2839f" title="Excellon 刀具的 Holesize 派生孔径与 M48 C 定义分开存放：definition、unit、diameter_text 只表示 C 定义并保留文件单位原文；Holesize 孔径存在独立字段，诊断消息用 nm 与 Ho" sourceRef="session:20261223-ralph-excellon-completion:KDC-745a95de77f2839f">

### Excellon 刀具的 Holesize 派生孔径与 M48 C 定义分开存放：definition、unit、diameter_text 只表示 C 定义并保留文件单位原文；Holesize 孔径存在独立字段，诊断消息用 nm 与 Ho

Excellon 刀具的 Holesize 派生孔径与 M48 C 定义分开存放：definition、unit、diameter_text 只表示 C 定义并保留文件单位原文；Holesize 孔径存在独立字段，诊断消息用 nm 与 Holesize 序号表述，不得合成或显示虚构的 C 值。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-7b37457fd0a1d9cb" title="Allegro Holesize 注释的严格文法只在 excellon::holesize::parse 一处实现，header（孔径、镀铜声明，M00 分段归属）与 sniff（无 M48 头识别）都调用它，不另写正则或宽松匹配；snif" sourceRef="session:20261223-ralph-excellon-completion:KDC-7b37457fd0a1d9cb">

### Allegro Holesize 注释的严格文法只在 excellon::holesize::parse 一处实现，header（孔径、镀铜声明，M00 分段归属）与 sniff（无 M48 头识别）都调用它，不另写正则或宽松匹配；snif

Allegro Holesize 注释的严格文法只在 excellon::holesize::parse 一处实现，header（孔径、镀铜声明，M00 分段归属）与 sniff（无 M48 头识别）都调用它，不另写正则或宽松匹配；sniff 判为 Excellon 还要求文件中至少有一行完整的坐标对。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-9593ffecf5aa7a98" title="D4 例外（满位豁免）：Excellon 文件的单位与位数各自只有一个已接受的文件声明值，任何格式分量都没有冲突，零省略未声明，所有需要按格式解码的无小数点、非全 0 坐标数字串（孔坐标、R 增量、G00–G03 的 X/Y 与 A/I/J" sourceRef="session:20261223-ralph-excellon-completion:KDC-9593ffecf5aa7a98">

### D4 例外（满位豁免）：Excellon 文件的单位与位数各自只有一个已接受的文件声明值，任何格式分量都没有冲突，零省略未声明，所有需要按格式解码的无小数点、非全 0 坐标数字串（孔坐标、R 增量、G00–G03 的 X/Y 与 A/I/J

D4 例外（满位豁免）：Excellon 文件的单位与位数各自只有一个已接受的文件声明值，任何格式分量都没有冲突，零省略未声明，所有需要按格式解码的无小数点、非全 0 坐标数字串（孔坐标、R 增量、G00–G03 的 X/Y 与 A/I/J、G85 两端）都恰为 整数位 + 小数位 位，并且没有无法解析的坐标数字串或坐标行时，格式视为已确定并按 TZ 解码。provenance 中零省略一项写“未声明；满位，零省略不影响任何取值”，不得写成 LZ/TZ 声明，也不报 excellon_format_undeclared。只有文件声明的单位与位数能触发该豁免，用户覆盖给出的不能；任一条件不满足时格式保持 Blocked 并附候选。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-9dcf7b242510a756" title="无选刀的 Allegro 钻孔文件按 M00 分段推断刀具。同时满足以下条件时，第 n 段归第 n 条 Holesize（有 T 前缀时用其刀号），来源标为推断（allegro:Holesize+M00），并给出 Info 诊断 excel" sourceRef="session:20261223-ralph-excellon-completion:KDC-9dcf7b242510a756">

### 无选刀的 Allegro 钻孔文件按 M00 分段推断刀具。同时满足以下条件时，第 n 段归第 n 条 Holesize（有 T 前缀时用其刀号），来源标为推断（allegro:Holesize+M00），并给出 Info 诊断 excel

无选刀的 Allegro 钻孔文件按 M00 分段推断刀具。同时满足以下条件时，第 n 段归第 n 条 Holesize（有 T 前缀时用其刀号），来源标为推断（allegro:Holesize+M00），并给出 Info 诊断 excellon_tools_inferred_from_sections：文件中没有任何 T 选刀；Holesize 序号连续为 1..k；含孔的 M00 分段恰为 k 段；每段孔数（含 R 展开）都等于对应 Quantity。任一条件不满足，或出现 T 前缀混用或重复、无前缀 Holesize 与 T<n>C 定义并存、存在 G85 槽或 M15 路由时，维持 excellon_tool_change_missing（Ambiguous），并附按顺序归属的低置信度、不推荐候选及失败原因。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-9ea6f81a1162a7f6" title="Excellon M00 分段归属（D-3）的预计数诊断中只要出现 excellon_hit_count_untrusted 或 excellon_slot_unsupported，分段孔数就不能用来核对 Quantity，必须维持 exc" sourceRef="session:20261223-ralph-excellon-completion:KDC-9ea6f81a1162a7f6">

### Excellon M00 分段归属（D-3）的预计数诊断中只要出现 excellon_hit_count_untrusted 或 excellon_slot_unsupported，分段孔数就不能用来核对 Quantity，必须维持 exc

Excellon M00 分段归属（D-3）的预计数诊断中只要出现 excellon_hit_count_untrusted 或 excellon_slot_unsupported，分段孔数就不能用来核对 Quantity，必须维持 excellon_tool_change_missing 并为每条这类诊断给出失败原因。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-a873b17ccbf7e3f7" title="M00 分段推断的镀铜与守卫失败证据以 Source::GeometryEvidence（序列化为 geometry_evidence）为来源，作为非声明来源可接受：该变体在项目中已承载位数分布等非几何的内容分析证据；不新增 Source " sourceRef="session:20261223-ralph-excellon-completion:KDC-a873b17ccbf7e3f7">

### M00 分段推断的镀铜与守卫失败证据以 Source::GeometryEvidence（序列化为 geometry_evidence）为来源，作为非声明来源可接受：该变体在项目中已承载位数分布等非几何的内容分析证据；不新增 Source 

M00 分段推断的镀铜与守卫失败证据以 Source::GeometryEvidence（序列化为 geometry_evidence）为来源，作为非声明来源可接受：该变体在项目中已承载位数分布等非几何的内容分析证据；不新增 Source 变体，若下游需要区分推断机制，再在 inspect tools[] 追加 plating_detail 或新增变体。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-ae21e053160ea250" title="在同一工作树里先 cargo build --release -p copperlens、再跑 cargo test --release -p copperlens --features corpus-validation，后者会把 tar" sourceRef="session:20261223-ralph-excellon-completion:KDC-ae21e053160ea250">

### 在同一工作树里先 cargo build --release -p copperlens、再跑 cargo test --release -p copperlens --features corpus-validation，后者会把 tar

在同一工作树里先 cargo build --release -p copperlens、再跑 cargo test --release -p copperlens --features corpus-validation，后者会把 target/release/copperlens 换成带该 feature 的构建；语料对照用的二进制必须在门禁前复制出来，或在门禁后重新 build 并核对 sha256。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-ae429bf6a9eb15ed" title="Excellon 满位豁免（D-1）只检查实际按格式解码的数字串；M02 图案偏移、非零 G93、钻孔固定循环与 M48 头段内 R 的数字串从不解码、所在文件孔位被阻断，因此不计入 DigitStats；将来实现这些命令时，必须同时把它们" sourceRef="session:20261223-ralph-excellon-completion:KDC-ae429bf6a9eb15ed">

### Excellon 满位豁免（D-1）只检查实际按格式解码的数字串；M02 图案偏移、非零 G93、钻孔固定循环与 M48 头段内 R 的数字串从不解码、所在文件孔位被阻断，因此不计入 DigitStats；将来实现这些命令时，必须同时把它们

Excellon 满位豁免（D-1）只检查实际按格式解码的数字串；M02 图案偏移、非零 G93、钻孔固定循环与 M48 头段内 R 的数字串从不解码、所在文件孔位被阻断，因此不计入 DigitStats；将来实现这些命令时，必须同时把它们的数字串计入 DigitStats。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-bb166fe50082ea13" title="Excellon R&lt;n&gt; 重复码展开必须先用 checked 运算对孔数预算计费再分配内存（对候选读法重跑同样适用）；超限时只阻断 hits 并给出明确诊断，不得靠 catch_unwind 兜底。" sourceRef="session:20261223-ralph-excellon-completion:KDC-bb166fe50082ea13">

### Excellon R<n> 重复码展开必须先用 checked 运算对孔数预算计费再分配内存（对候选读法重跑同样适用）；超限时只阻断 hits 并给出明确诊断，不得靠 catch_unwind 兜底。

Excellon R<n> 重复码展开必须先用 checked 运算对孔数预算计费再分配内存（对候选读法重跑同样适用）；超限时只阻断 hits 并给出明确诊断，不得靠 catch_unwind 兜底。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-c6e6874abfacadf5" title="不带 T 前缀的 Allegro Holesize 只在 M00 分段归属成立时才对应 tool；文件自己选刀时（T&lt;n&gt;，或体中内联的 T&lt;n&gt;C…）不得把 Holesize 序号当刀号来取孔径或镀铜，体中内联定义同样算选刀，会使 M00" sourceRef="session:20261223-ralph-excellon-completion:KDC-c6e6874abfacadf5">

### 不带 T 前缀的 Allegro Holesize 只在 M00 分段归属成立时才对应 tool；文件自己选刀时（T<n>，或体中内联的 T<n>C…）不得把 Holesize 序号当刀号来取孔径或镀铜，体中内联定义同样算选刀，会使 M00

不带 T 前缀的 Allegro Holesize 只在 M00 分段归属成立时才对应 tool；文件自己选刀时（T<n>，或体中内联的 T<n>C…）不得把 Holesize 序号当刀号来取孔径或镀铜，体中内联定义同样算选刀，会使 M00 分段归属不成立。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-23" sid="S-20261223-c8f3dd55b8905a89" title="Excellon R&lt;n&gt; 展开后的孔数与坐标格式无关：格式未定时 counts_trusted 仍可为 true，孔位、孔径等依赖格式的字段继续 Blocked。" sourceRef="session:20261223-ralph-excellon-completion:KDC-c8f3dd55b8905a89">

### Excellon R<n> 展开后的孔数与坐标格式无关：格式未定时 counts_trusted 仍可为 true，孔位、孔径等依赖格式的字段继续 Blocked。

Excellon R<n> 展开后的孔数与坐标格式无关：格式未定时 counts_trusted 仍可为 true，孔位、孔径等依赖格式的字段继续 Blocked。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-ce89492ecb401926" title="gh pr checks 把 conclusion=cancelled 的 job 显示为 fail；记录 CI 结果前须用 gh api repos/&lt;owner&gt;/&lt;repo&gt;/actions/jobs/&lt;id&gt; 查看 runner_n" sourceRef="session:20261223-ralph-excellon-completion:KDC-ce89492ecb401926">

### gh pr checks 把 conclusion=cancelled 的 job 显示为 fail；记录 CI 结果前须用 gh api repos/<owner>/<repo>/actions/jobs/<id> 查看 runner_n

gh pr checks 把 conclusion=cancelled 的 job 显示为 fail；记录 CI 结果前须用 gh api repos/<owner>/<repo>/actions/jobs/<id> 查看 runner_name、steps 与 annotation，区分 runner 未分配等基础设施原因和代码失败。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-cfcd7f49f4f66afe" title="Excellon“形如坐标的无法解析行”判定不区分字母大小写，字母与数值之间允许 ASCII 空白，X / Y / R / G 规则相同；以 R 开头的行只有跳过空白后紧接数字时才算坐标行或重复行，R,T、R,C、R,H 和单独的 R 不算" sourceRef="session:20261223-ralph-excellon-completion:KDC-cfcd7f49f4f66afe">

### Excellon“形如坐标的无法解析行”判定不区分字母大小写，字母与数值之间允许 ASCII 空白，X / Y / R / G 规则相同；以 R 开头的行只有跳过空白后紧接数字时才算坐标行或重复行，R,T、R,C、R,H 和单独的 R 不算

Excellon“形如坐标的无法解析行”判定不区分字母大小写，字母与数值之间允许 ASCII 空白，X / Y / R / G 规则相同；以 R 开头的行只有跳过空白后紧接数字时才算坐标行或重复行，R,T、R,C、R,H 和单独的 R 不算，不阻止满位豁免，也不改变“R before any hole”诊断。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-e470ad9d0aaf2b27" title="Excellon 位数证据：只有当所有需按格式解码的无小数点、非全 0 数字串都满位时，“最长位数 = 整数位 + 小数位”才算支持证据；否则该项为中性，只保留“总位数 ≥ 最长位数”的过滤。TZ 读法只按小数位比较、LZ 读法只按整数位比" sourceRef="session:20261223-ralph-excellon-completion:KDC-e470ad9d0aaf2b27">

### Excellon 位数证据：只有当所有需按格式解码的无小数点、非全 0 数字串都满位时，“最长位数 = 整数位 + 小数位”才算支持证据；否则该项为中性，只保留“总位数 ≥ 最长位数”的过滤。TZ 读法只按小数位比较、LZ 读法只按整数位比

Excellon 位数证据：只有当所有需按格式解码的无小数点、非全 0 数字串都满位时，“最长位数 = 整数位 + 小数位”才算支持证据；否则该项为中性，只保留“总位数 ≥ 最长位数”的过滤。TZ 读法只按小数位比较、LZ 读法只按整数位比较，取值完全相同的候选合并为一个；候选表必须覆盖语料实测读法（含 metric 2:5 的 TZ 与 LZ）。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-23" sid="S-20261223-f5ce6c7df768e05f" title="变异体必须在可以编译的前提下被测试杀死才算数；编译失败（包括 -D warnings 下的 unused_mut）不算杀死，要改用可编译的等价变异。" sourceRef="session:20261223-ralph-excellon-completion:KDC-f5ce6c7df768e05f">

### 变异体必须在可以编译的前提下被测试杀死才算数；编译失败（包括 -D warnings 下的 unused_mut）不算杀死，要改用可编译的等价变异。

变异体必须在可以编译的前提下被测试杀死才算数；编译失败（包括 -D warnings 下的 unused_mut）不算杀死，要改用可编译的等价变异。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-24" sid="S-20261223-1a32386cfc4e0d29" title="由推理得出、而非文件逐字声明的值（如 M00 分段归属的镀铜、分段守卫证据），来源必须是非声明来源（Source::is_format_declaration() 为 false），不得复用 GeneratorComment；文件逐字给出的" sourceRef="session:20261223-ralph-excellon-completion:KDC-1a32386cfc4e0d29">

### 由推理得出、而非文件逐字声明的值（如 M00 分段归属的镀铜、分段守卫证据），来源必须是非声明来源（Source::is_format_declaration() 为 false），不得复用 GeneratorComment；文件逐字给出的

由推理得出、而非文件逐字声明的值（如 M00 分段归属的镀铜、分段守卫证据），来源必须是非声明来源（Source::is_format_declaration() 为 false），不得复用 GeneratorComment；文件逐字给出的 Holesize 声明仍为 GeneratorComment（allegro:Holesize）。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261222-1e813ec32e71e6c8" title="GM&lt;n&gt; 推断要求所有 gbrjob 均可解析且都未声明 SizeX 或 SizeY；GM1 沿用原 job_has_size 条件" sourceRef="session:20261222-ralph-inferred-outline:KDC-1e813ec32e71e6c8">

### GM<n> 推断要求所有 gbrjob 均可解析且都未声明 SizeX 或 SizeY；GM1 沿用原 job_has_size 条件

GM<n> 推断要求所有 gbrjob 均可解析且都未声明 SizeX 或 SizeY；GM1 沿用原 job_has_size 条件

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261222-7e61f759cc72eab3" title="推断板框的 finding 以 basis.edge_source=inferred 标记，仅在推断时写入，不增加 CheckEntry 字段" sourceRef="session:20261222-ralph-inferred-outline:KDC-7e61f759cc72eab3">

### 推断板框的 finding 以 basis.edge_source=inferred 标记，仅在推断时写入，不增加 CheckEntry 字段

推断板框的 finding 以 basis.edge_source=inferred 标记，仅在推断时写入，不增加 CheckEntry 字段

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-24" sid="S-20261221-8088004846102de4" title="corpus_validation 的 L0 在 .git/HEAD 等于 pin 之后、读取 manifest/truth/meta/board.zip 之前，必须确认缓存工作树干净：git -C &lt;cache&gt; status --por" sourceRef="session:20261221-ralph-corpus-validation:KDC-8088004846102de4">

### corpus_validation 的 L0 在 .git/HEAD 等于 pin 之后、读取 manifest/truth/meta/board.zip 之前，必须确认缓存工作树干净：git -C <cache> status --por

corpus_validation 的 L0 在 .git/HEAD 等于 pin 之后、读取 manifest/truth/meta/board.zip 之前，必须确认缓存工作树干净：git -C <cache> status --porcelain --untracked-files=all 无输出（与 fetch-corpus.sh 的 is_clean 同判据）；不干净即不可豁免的 L0 失败，消息须提示先运行 scripts/fixtures/fetch-corpus.sh

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261221-3e4409c3a0610b02" title="子进程超时：stdout/stderr 重定向到每次运行的临时目录文件，try_wait 轮询，单次 300 s，超时就 kill 并回收进程" sourceRef="session:20261221-ralph-corpus-validation:KDC-3e4409c3a0610b02">

### 子进程超时：stdout/stderr 重定向到每次运行的临时目录文件，try_wait 轮询，单次 300 s，超时就 kill 并回收进程

子进程超时：stdout/stderr 重定向到每次运行的临时目录文件，try_wait 轮询，单次 300 s，超时就 kill 并回收进程

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261222-8558ab0de22a7fa9" title="版本对的 L1 为 diff 与新旧两版 inspect 各运行 3 次；diff 的 status 只作度量" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-8558ab0de22a7fa9">

### 版本对的 L1 为 diff 与新旧两版 inspect 各运行 3 次；diff 的 status 只作度量

版本对的 L1 为 diff 与新旧两版 inspect 各运行 3 次；diff 的 status 只作度量

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261222-4ddf2675ee68e089" title="CORPUS-XFAIL 行末打印本次实际原因（| actual: &lt;原因&gt;），L1 与 fact 登记都适用" sourceRef="session:20261222-ralph-corpus-pin-e3333dc:KDC-4ddf2675ee68e089">

### CORPUS-XFAIL 行末打印本次实际原因（| actual: <原因>），L1 与 fact 登记都适用

CORPUS-XFAIL 行末打印本次实际原因（| actual: <原因>），L1 与 fact 登记都适用

</spec-entry>


<spec-entry category="arch" keywords="decision,excellon,d4" date="2026-12-24" sid="S-20261224-w3t4" title="D4（PR #16 修订）：只有 Excellon、无 Gerber 印证时沿用有 Gerber 时的规则；格式 chosen 只来自格式声明、D-1 满位豁免或用户覆盖，D-2 Holesize 白名单不声明坐标格式" sourceRef="PR #16" supersedes="S-20261216-1a3e656a4cf54f7f">

### D4（PR #16 修订）：只有 Excellon、无 Gerber 印证时沿用有 Gerber 时的规则；格式 chosen 只来自格式声明、D-1 满位豁免或用户覆盖，D-2 Holesize 白名单不声明坐标格式

D4：上传包只有 Excellon、没有 Gerber 可作几何印证时，沿用有 Gerber 时的规则。没有标准声明（M48 头 / X2 / XNC 属性）也没有白名单生成器注释时，chosen=null，单位 / 零省略 / 位数相关字段为 Blocked，附排序候选与消歧参数；缺少几何印证只降低 confidence，不允许其他证据填 chosen（关闭 ISS-20261216-001）。

PR #16 裁定补充：
- D-1 满位豁免：文件声明的单位与位数各自唯一、无冲突，零省略未声明，且所有需按格式解码的数字串都恰为满位时，格式视为已确定，按 TZ 解码，零省略来源写 not declared; full width，不报 excellon_format_undeclared。这是本条之外唯一允许不靠格式声明确定格式的途径；用户覆盖给出的单位或位数不触发豁免。条件与排除项见 S-20261223-9593ffecf5aa7a98、S-20261223-0a02263925bda1d8。
- D-2 Holesize 白名单：Allegro ;Holesize 注释按严格文法列入白名单生成器注释（GeneratorComment，allegro:Holesize），只声明对应刀具的孔径与镀铜，不声明单位、零省略或位数，不能使坐标格式确定；见 S-20261223-5d5fb6e88ee19c19。
- 格式的 chosen 只来自格式声明、D-1 满位豁免或用户覆盖（S-20261223-09d8ed8b838b59ea）。

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-0dec85e4dbe17239" title="known-defects.tsv 为 5 列 board、check、issue、reason、observed。observed 是登记时的失败指纹，逐字节比较：有值不符写 value=&lt;serde_json 紧凑值&gt;（面积为 um² " sourceRef="session:20261224-ralph-corpus-pin-4058ea2:KDC-0dec85e4dbe17239" supersedes="S-20261222-be7c0dfd92e40e90,S-20261222-5aac70dd515370fc">

### known-defects.tsv 为 5 列 board、check、issue、reason、observed。observed 是登记时的失败指纹，逐字节比较：有值不符写 value=<serde_json 紧凑值>（面积为 um² 

known-defects.tsv 为 5 列 board、check、issue、reason、observed。observed 是登记时的失败指纹，逐字节比较：有值不符写 value=<serde_json 紧凑值>（面积为 um² 整数）；无值写原因原文，blocked 末尾附诊断 code 集合；L1 写失败消息原文；连续空白压成一个空格。登记且指纹相等才是 xfail，指纹不等即失败；登记项通过为 xpass 失败，stale 与 unevaluated 仍失败。有值不符因此可以登记。只有可登记的失败在行末打印 | observed: <指纹>，timeout、panic 等不可豁免的失败不打印。check 词表不变；board 列可写 board id 或 pair id；l1:inspect 的可豁免名同样适用于版本对；不新增 diff 类豁免。本条取代 S-20261222-be7c0dfd92e40e90 与 S-20261222-5aac70dd515370fc

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-f6cb9fe6e7353c52" title="corpus 事实的值为 null（blocked）时，单板与版本对的全部事实都在消息末尾附阻断它的诊断 code：按产品登记 affected_outputs 的输出名匹配（* 恰配一段），并展开消息中 see &lt;id&gt;, &lt;id&gt; 引用" sourceRef="session:20261224-ralph-corpus-pin-4058ea2:KDC-f6cb9fe6e7353c52">

### corpus 事实的值为 null（blocked）时，单板与版本对的全部事实都在消息末尾附阻断它的诊断 code：按产品登记 affected_outputs 的输出名匹配（* 恰配一段），并展开消息中 see <id>, <id> 引用

corpus 事实的值为 null（blocked）时，单板与版本对的全部事实都在消息末尾附阻断它的诊断 code：按产品登记 affected_outputs 的输出名匹配（* 恰配一段），并展开消息中 see <id>, <id> 引用的 code，去重升序，不看 severity。只查板级输出名会漏：有层的 role 未定时铜层数为 null，诊断只登记在 layer:<path>/role；Profile 层几何或图元被阻断时板框为 null，诊断只登记在该层的 geometry、items。guard、missing、not_applicable、type 不附 code

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-2bddfdd3a658725a" title="批量登记 known-defects 时，observed 由空表运行的 CORPUS-FAIL 行机械生成，不手抄；写入前须与独立于测试代码算出的预期表逐字节比对，不同就停止登记并查明原因" sourceRef="session:20261224-ralph-corpus-pin-4058ea2:KDC-2bddfdd3a658725a">

### 批量登记 known-defects 时，observed 由空表运行的 CORPUS-FAIL 行机械生成，不手抄；写入前须与独立于测试代码算出的预期表逐字节比对，不同就停止登记并查明原因

批量登记 known-defects 时，observed 由空表运行的 CORPUS-FAIL 行机械生成，不手抄；写入前须与独立于测试代码算出的预期表逐字节比对，不同就停止登记并查明原因

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-24" sid="S-20261224-76d077f38a9498da" title="corpus FACTS 只能取 copperlens 输出 JSON 中的字段；输出里没有可按 manifest 定义取值的量时（例如只计 G85 的 total_slots），不得在测试里解析板文件重算，应登记口径差异 issue，等产" sourceRef="session:20261224-ralph-corpus-pin-4058ea2:KDC-76d077f38a9498da">

### corpus FACTS 只能取 copperlens 输出 JSON 中的字段；输出里没有可按 manifest 定义取值的量时（例如只计 G85 的 total_slots），不得在测试里解析板文件重算，应登记口径差异 issue，等产

corpus FACTS 只能取 copperlens 输出 JSON 中的字段；输出里没有可按 manifest 定义取值的量时（例如只计 G85 的 total_slots），不得在测试里解析板文件重算，应登记口径差异 issue，等产品输出可区分的字段

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-a6d7fac5e6e94152" title="DipTrace 内层编号集合为 {1..k} 时序号为 n+1；为 {2..k+1} 且 k 为偶数时序号为 n；k 为奇数时可能是从 1 编号而缺 .g1，序号为 null" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-a6d7fac5e6e94152">

### DipTrace 内层编号集合为 {1..k} 时序号为 n+1；为 {2..k+1} 且 k 为偶数时序号为 n；k 为奇数时可能是从 1 编号而缺 .g1，序号为 null

DipTrace 内层编号集合为 {1..k} 时序号为 n+1；为 {2..k+1} 且 k 为偶数时序号为 n；k 为奇数时可能是从 1 编号而缺 .g1，序号为 null

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-24" sid="S-20261224-23c021b899bfef68" title="DipTrace 内层只有在没有未识别或对不上的可能铜层、恰有一个顶层铜与一个底层铜、内层全部带 diptrace:G&lt;n&gt; 声明、编号集合能确定且与其他来源的序号一致时才编号；任一条不成立时，没有其他来源序号的内层都为 null" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-23c021b899bfef68">

### DipTrace 内层只有在没有未识别或对不上的可能铜层、恰有一个顶层铜与一个底层铜、内层全部带 diptrace:G<n> 声明、编号集合能确定且与其他来源的序号一致时才编号；任一条不成立时，没有其他来源序号的内层都为 null

DipTrace 内层只有在没有未识别或对不上的可能铜层、恰有一个顶层铜与一个底层铜、内层全部带 diptrace:G<n> 声明、编号集合能确定且与其他来源的序号一致时才编号；任一条不成立时，没有其他来源序号的内层都为 null

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-24" sid="S-20261224-75e9c6ab6d26596a" title="由整包推断的 DipTrace 内层序号必须在层识别与板框推断之后、求叠层顺序之前给出，并以各层的最终角色判断，不得只看文件名" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-75e9c6ab6d26596a">

### 由整包推断的 DipTrace 内层序号必须在层识别与板框推断之后、求叠层顺序之前给出，并以各层的最终角色判断，不得只看文件名

由整包推断的 DipTrace 内层序号必须在层识别与板框推断之后、求叠层顺序之前给出，并以各层的最终角色判断，不得只看文件名

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-1e8ac6b2efca1443" title="DipTrace 的 G&lt;n&gt; 文件不采用文件名规则给出的内层铜声明，其他角色的文件名声明照常参与" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-1e8ac6b2efca1443">

### DipTrace 的 G<n> 文件不采用文件名规则给出的内层铜声明，其他角色的文件名声明照常参与

DipTrace 的 G<n> 文件不采用文件名规则给出的内层铜声明，其他角色的文件名声明照常参与

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261222-8f00b626572af259" title="存在角色为 Unknown 的 Gerber 层或角色被阻断的层时，不推断 GM&lt;n&gt; 板框" sourceRef="session:20261222-ralph-inferred-outline:KDC-8f00b626572af259">

### 存在角色为 Unknown 的 Gerber 层或角色被阻断的层时，不推断 GM<n> 板框

存在角色为 Unknown 的 Gerber 层或角色被阻断的层时，不推断 GM<n> 板框

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-117b2d98009f9ad8" title="有角色被阻断的 Gerber 层时不给 DipTrace 内层编号，因为它可能是内层铜；角色被阻断的钻孔文件不影响编号" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-117b2d98009f9ad8">

### 有角色被阻断的 Gerber 层时不给 DipTrace 内层编号，因为它可能是内层铜；角色被阻断的钻孔文件不影响编号

有角色被阻断的 Gerber 层时不给 DipTrace 内层编号，因为它可能是内层铜；角色被阻断的钻孔文件不影响编号

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-362f1c3022c52e06" title="需要整包判断的内层编号以一次 load_board 的全部输入为范围，不按目录划分" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-362f1c3022c52e06">

### 需要整包判断的内层编号以一次 load_board 的全部输入为范围，不按目录划分

需要整包判断的内层编号以一次 load_board 的全部输入为范围，不按目录划分

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-67451cc8a3c4f634" title="DipTrace 的 G&lt;n&gt; 声明来源为 naming_rule、detail 为 diptrace:G&lt;n&gt;、强度为 Weak，因此受叠层闭合检查约束" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-67451cc8a3c4f634">

### DipTrace 的 G<n> 声明来源为 naming_rule、detail 为 diptrace:G<n>、强度为 Weak，因此受叠层闭合检查约束

DipTrace 的 G<n> 声明来源为 naming_rule、detail 为 diptrace:G<n>、强度为 Weak，因此受叠层闭合检查约束

</spec-entry>

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-24" sid="S-20261224-c62febaa2bf156ff" title="DipTrace 内层因叠层可能不全而没有编号时，除缺序号的诊断外，另报一条 layer_stackup_order_unknown 指出可能是铜层的文件或对不上的 gbrjob；其他厂商在叠层已阻断时不重复报" sourceRef="session:20261224-ralph-diptrace-inner-index:KDC-c62febaa2bf156ff">

### DipTrace 内层因叠层可能不全而没有编号时，除缺序号的诊断外，另报一条 layer_stackup_order_unknown 指出可能是铜层的文件或对不上的 gbrjob；其他厂商在叠层已阻断时不重复报

DipTrace 内层因叠层可能不全而没有编号时，除缺序号的诊断外，另报一条 layer_stackup_order_unknown 指出可能是铜层的文件或对不上的 gbrjob；其他厂商在叠层已阻断时不重复报

</spec-entry>
