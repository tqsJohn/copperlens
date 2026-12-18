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

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-16" sid="S-20261216-e9d8aa9596e13ada" title="spike 结论只以 docs/spikes/S-A.md、S-B.md、S-C.md、S-D.md 末尾 ## Decision 段的 KEY=VALUE 行为准，原始数据放 spikes/results/。key 包括：S-A 的 BU" sourceRef="session:20261216-core-parse-measure:KDC-e9d8aa9596e13ada">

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
