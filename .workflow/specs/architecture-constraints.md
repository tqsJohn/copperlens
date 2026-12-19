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

<spec-entry category="arch" keywords="session-knowledge,constraint" date="2026-12-19" sid="S-20261219-0108db19a9710d95" title="acid_trap 的 ArcStroke 侧边必须登记为圆环特征（包围盒粗筛 + 圆环 [max(0, r_lo − ⌈w/2⌉), r_hi + ⌈w/2⌉] 整数精确判定），不得把侧边小半径作用到整个圆弧包围盒。" sourceRef="session:20261216-audit-annotate:KDC-0108db19a9710d95">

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

<spec-entry category="arch" keywords="session-knowledge,decision" date="2026-12-19" sid="S-20261219-9d375264f9b72dd3" title="acid_trap 曲率误差采用 DD-G13 前缀截断模型（单侧附加误差 e ∈ {0, DIR, DIR + ⌈asin((L + 2δ)/2R_prefix)⌉}，半径不可定或 L + 2δ ≥ 2R 判 uncertain(wind" sourceRef="session:20261216-audit-annotate:KDC-9d375264f9b72dd3">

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
