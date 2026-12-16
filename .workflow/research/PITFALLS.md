# Pitfalls Research

> Focus angle: `concerns`（PITFALLS）· 项目：copperlens（greenfield，no existing codebase found）
> 证据来源：直接获取的一手资料——Ucamco Gerber Layer Format Specification **2024.05**（下文记作 `GS §x`）、XNC Format Specification 2021.11（`XNC §x`）、Gerber Job Format Specification 2020.08（`JOB §x`）、gerbv `src/drill.c`、gerbonara（Apache-2.0）解析器源码及其 `tests/resources/` 中各 EDA 真实样例、i_overlay docs.rs。
> 说明：WebSearch 工具在本次会话未返回实时结果，以上资料均为 WebFetch / git clone 直接获取的原文。Ucamco 下载页显示最新版为 **2026.05**（2026-05-19），本文未逐条核对 2026.05，章节号可能有偏移。

## Summary

copperlens 的核心风险不在"能不能解析"，而在"解析出看似合理但其实错误的数值"。主要风险有五类：
（1）Excellon 本身没有规定小数点位置（XNC 前言称之为 "fatal flaw"），多家 EDA（PADS、Allegro、geda、Fritzing）输出的文件缺少单位或零省略声明，甚至把这些信息放在旁路文件里；
（2）Gerber 中已弃用的构造（IP/MI/SF/OF/IR/AS、G74、modal D01、低分辨率 FS）在 Allegro、PADS、Siemens、Altium 的真实输出中仍然存在；
（3）极性、region cut-in、step & repeat、block aperture 的语义一旦实现错，铜面积和线距就全部失真；
（4）整数纳米并不能精确表示所有输入：inch 6 位小数的量子是 25.4 nm，macro 除法、三角函数也无法精确表示，需要明确的舍入策略和跨平台确定性；
（5）公开样例的许可证差异很大（MIT、BSD、CC-BY、CC-BY-SA、CERN-OHL、GPL，还有未声明的），不能整包 vendor 进 MIT 仓库。

---

## Findings

### 1. Gerber 规范陷阱

| # | 陷阱 | 症状 | 根因 / 证据 | 预防与测试 |
|---|------|------|-------------|------------|
| G1 | 弃用的 image 参数仍被输出 | 遇到 `%IR0*IPPOS*OFA0B0*MIA0B0*SFA1B1*%` 直接报错，或者被静默忽略 | Allegro 17.x 在一个 `%` 块里输出全部五个参数（gerbonara `allegro/l1_primary.art`），PADS 输出 `%IN ...*%`。GS §8.1.1：这些命令"几乎总是用来确认默认值"，建议默认值时跳过，非默认值时报错。执行顺序固定为 MI→SF→OF→IR→AS，与它们在文件中的顺序无关（GS §8.1.2） | 设白名单：取默认值时记 `deprecated` info；取非默认值（如 `IPNEG`、`MIA1`、`SFA0.5`）时报 `ambiguous`/`unsupported` 诊断，不自行变换。GS §7.1 指出 MI/SF 在各家实现里的行为本来就不一致 |
| G2 | `IPNEG` | 整层铜面积反相 | GS §8.1.1：`IPNEG` 怎么处理并不明确，建议警告后跳过。注意不要跳过却不告警 | 一律报 `ambiguous`，measure 拒绝给出该层面积 |
| G3 | G54/G55 前缀、G70/G71、G90/G91 | `G54D10*` 识别失败；单位冲突 | Altium（LimeSDR 样例）同时输出 `%MOMM*%` 和 `G71*`。GS §8.1.1 | G54/G55 直接剥离；G70/G71 视为 MO 的同义写法，与 MO 冲突时报错；G91（incremental）报 unsupported |
| G4 | G74 single-quadrant 与缺失 G74/G75 | 弧变成反向大弧，或者整圆变成点 | GS §8.1.10：G74 的 I/J **无符号**，存在 4 个候选圆心，取方向正确、≤90° 且偏差最小的那个；start==end 时 G74 是 0° 弧，G75 是 360° 整圆。GS §4.7.2：圆弧之前没有 G75 的文件无效。gerbonara 注释说 Mentor/Siemens 的输出普遍使用 G74（`siemens-2/*.gdo` 已证实） | G74 候选圆心用 i128 整数比较半径平方的偏差；文件里既没有 G74 也没有 G75 却出现了弧时，报 `ambiguous`（I/J 出现负号可以作为 multi-quadrant 的佐证，但只能作为推断标注）；分别为 G74/G75 的整圆和零弧写最小样例 |
| G5 | 圆弧圆心不精确（arc deviation） | 起点半径和终点半径不相等，扁平化后出现台阶或自交 | GS §4.7.2.2：半径差带来的"模糊环"内任何单调曲线都合法；圆心落在起止点连线上或连线外侧属于 nonsensical。GS §4.14.2：端点距离 <1 µm 的弧在扰动下可能在极小弧和近 360° 之间翻转 | 记录每段弧的 deviation，超过阈值时出诊断；端点距离 <1 µm 的 G75 弧报 `ambiguous` |
| G6 | Region（G36/G37）有效性 | 平面里的 clearance 消失，铜面积偏大 | GS §4.10.3：cut-in 必须是两条完全重合、水平或竖直的线段，同一轮廓内所有 cut-in 方向一致；禁止部分重叠、切线弧、多于两条线段共端点、zero-length draw。GS §7.1 称 cut-in 粗糙是"平面 clearance 丢失最常见的原因"。D03 不允许出现在 region 内；D02 会结束当前 contour 并开始新的 contour | 对每个 contour 分别用 NonZero 和 EvenOdd 求面积，**两者不一致就说明轮廓无效**，此时报诊断而不是二选一；以 6 位小数为基准检测 zero-length 段和自交 |
| G7 | region 用的 aperture 未定义 | 报 "undefined aperture D10" 后中止 | gerbonara 注释：Zuken CR-8000 会在 region 前选择一个未定义的 D10 | region 内不要求当前 aperture 已定义（GS：region 不受 aperture 影响）；region 外使用未定义 aperture 才报错 |
| G8 | Aperture macro 算术 | 焊盘尺寸有细微偏差，不同平台结果不一致 | GS §4.5.4.2：`/` 的结果是 decimal，不取整；未定义的变量为 0；变量不能重定义。Eagle 的 `%AMOC8*5,1,8,0,0,1.08239X$1,22.5*%` 用**大写 `X`** 表示乘法（规范规定小写 `x`）。KiCad 6+ 的宏（RoundRect 等）里有 `0` 注释原语和 `$1+$1` | 表达式求值用 rational（i128 或 BigInt），只在原语落地时按一次明确的规则舍入到 nm；`X`/`x` 都接受，但出现 `X` 时记 info；`$n` 引用未定义变量时记 warning |
| G9 | Macro 旋转中心与原语语义 | 旋转后焊盘位置偏移；多边形偏小；孔"挖穿"了下层铜 | GS §4.5.3：所有原语绕**宏原点**旋转，不是绕几何中心（GS §7.1 列出 primitive 21 的常见误解）；polygon 的参数是**外接**直径；标准 aperture 的孔和宏的 exposure-off 只在 aperture 本身上开洞，**不清除下层图像**（GS §7.1、§4.4.6） | 为每个误解各写一个反例 fixture（旋转 primitive 21、P 型 aperture、带孔 aperture 叠在 draw 上） |
| G10 | 弃用的宏原语与选项 | 遇到 primitive 2/22/6 或矩形孔就失败 | GS §8.2：primitive 2（同 20）、22（左下角线）、6（moiré）、标准 aperture 的矩形孔（不随 aperture 旋转！）、用矩形 aperture 做 draw（Minkowski sum） | 全部实现或明确报 unsupported；矩形孔要遵守"不随旋转"这条历史语义 |
| G11 | LPD/LPC 顺序 | 铜面积错；clear 对象把后续 dark 也清掉了，或者没清到前面的 dark | GS §2.3.2、§4.9.2：图像是一个**有序**对象流，clear 只作用于它之前的对象。Altium 内层大量使用 `%LPC*%`（LimeSDR `.G1`） | 不能"先 union 全部 dark，再减去全部 clear"；可以把相同极性的连续对象批量 union，以 polarity 切换为界依次做布尔运算。测试：dark→clear→dark 三层叠加的 golden 面积 |
| G12 | LM/LR/LS 变换 | 旋转后的 flash 方向错 | GS §4.9.1：先镜像后旋转，绕 flash 点进行；对 region **无效**；对之后选择的所有 aperture 都有效，直到重新加载 | 参照 GS §4.9 的序列另写一个等价样例（不要复制原文），测试变换的持续性 |
| G13 | Step & Repeat（SR） | 拼板的副本位置错；含 clear 对象的 block 叠加结果错 | GS §4.12：I/J 是 **decimal（MO 单位）**，不是坐标格式；先沿 Y 复制再沿 X 复制；block 内的 clear 会清除 block 外已有的对象，所以复制顺序影响结果；SR 之后 current point 未定义。GS §8.3：`%SRX1Y1I0J0*%` 当关闭命令用、在 SR 内再开一个 SR、文件结束时 SR 未关闭，这些都是弃用但常见的写法 | 按 decimal 解析 I/J；严格按 Y→X 顺序展开；对重复次数设上限（例如 `SRX10000Y10000` 会产生 1e8 个副本），超过上限报 resource 诊断，不 OOM |
| G14 | Block aperture（AB） | 嵌套 block 的极性反了 | GS §4.11：在 LPC 下 flash 一个 block 时，block 内**所有对象的极性都要翻转，并逐层传递到嵌套层**；block 原点是文件的 (0,0)；AB 可以嵌套，但不能包含 SR | 用递归深度上限加显式栈；为极性翻转在嵌套中的传递写 fixture |
| G15 | FS / MO | 坐标被放大或缩小 10^n 倍 | GS §4.2.2：当前只允许 `LA`，小数位必须是 6，X 和 Y 必须相同。实际输出：Altium `FSLAX44`（mm，4 位）、PADS `FSLAX35`（inch，5 位）、Allegro `FSLAX25`（inch，5 位）、Eagle `FSLAX34`。GS §8.2.1：T（trailing omission）和 I（incremental）已弃用；`%FSD..`、`%FSLAN2..` 无效（GS §7.1）。Allegro 把 `%FSLAX25Y25*MOIN*%` 合并在同一个块里 | 没有 MO 或没有 FS 时**报错，不使用默认值**（gerbonara 也这样处理）；FS 重复定义且彼此冲突时报错；低分辨率（小数位 <6）记 info，供下游判断精度 |
| G16 | modal D01 / 缺少操作码 | 换 aperture 后出现多余的线或 flash | GS §8.3：坐标后面不带 D 码只在 D01 之后合法；在 D02、D03 或 Dnn 之后属于**未定义**行为。gerbonara 注释：Siemens 文件里存在隐式重复 D02 的情况；Siemens 文件首条坐标还可能省略 X 或 Y | 在 D01 之后按 D01 处理，并记 deprecated；在其他情况下报 `ambiguous`；首条坐标缺轴时报 `ambiguous`，不要默认为 0 |
| G17 | 语法变体 | `G1`、`D3`、`D02M02`、`%ICAS*%` | GS §8.3：`G1`/`g01`/`G001` 这类写法在 2020.09 被撤销，但旧文件中仍然存在；P-CAD 2006 会输出 `D02M02`（gerbonara）；`%ICAS*%` 无效（GS §7.1） | lexer 对数字宽度宽容处理，并记录每一处变体；未知的扩展命令报 warning，不静默跳过 |
| G18 | 一个文件多幅图像，或多个文件需要合并 | 只读到第一个 M02 之前的内容；一层被拆成多个正负片文件 | GS §7.1：一个文件只能有一幅图像；用正负片文件合并表示一层在 Gerber X 中无效 | 第一个 M00/M02 之后仍有图形数据时报诊断；缺少 M02 时提示文件可能被截断 |
| G19 | X2/X3 属性作用域 | 焊盘功能、net 被挂到错误的对象上 | GS §5.1–5.5：TA 在 **AD/AB 执行时**被快照到 aperture 上，之后再改 TA 对已定义的 aperture 无效；TA 也会附着到 region 上；TO 一直附着到后续对象，直到 TD；不带参数的 TD 会删除所有 aperture 和 object 属性，但**不删除** file 属性；region 内不允许出现属性命令；字段用逗号分隔，`\uXXXX` 转义 | 属性字典要跟踪"快照时机"；为 TA→AD→TA 修改→AD 的序列写 fixture；解析 `\u` 转义时严格按 UTF-8 |
| G20 | 注释形式的 X2 | 漏掉层功能 | `G04 #@! TF...*` 与 `%TF...*%` 等价（GS §4.1、§5.1）；KiCad 关闭 X2 时会输出这种形式。Eagle 9 输出 `G04 #@! %TF.Part,Single*`，在 G04 里放了**不成对的 `%`**（gerbonara 专门处理） | lexer 不能把 G04 内的 `%` 当作扩展块分界；把 `#@!` 注释当作属性来源，并在结果中标注 `source=comment-x2` |
| G21 | X2 值本身不可信 | 层识别错误 | KiCad 论坛的 JLCPCB 道歉帖（gerbonara `kicad-x2-tests/SOURCE`）说明工厂端处理 X2 出过问题；EDA 写出的 `.FileFunction` 也可能和 gbrjob、文件名相互矛盾 | 三个来源（X2、gbrjob、文件名）给出不同结论时报 `conflict`，列出全部来源，不做静默的优先级覆盖 |
| G22 | `%IF` include | 路径穿越、读取本地文件 | gerbonara 默认关闭 include，并刻意不泄露"文件是否存在" | 永不执行 include，只报 unsupported |

### 2. Excellon 陷阱

| # | 陷阱 | 症状 | 根因 / 证据 | 预防与测试 |
|---|------|------|-------------|------------|
| E1 | 规范本身缺陷 | 坐标整体错 10^n 倍 | XNC 前言：IPC-NC-349 "provides no way to specify where the decimal point is ... This is the fatal flaw"，各种方言由此泛滥 | 格式推断分三步：显式声明 → 带来源标注的厂商约定 → 都没有则报 `ambiguous` 并列出候选 |
| E2 | `LZ`/`TZ` 语义与 Gerber 相反 | 前导零和尾随零处理颠倒 | Excellon 的 `LZ` 表示**保留**前导零，也就是省略尾随零；Gerber FS 的 `L` 表示**省略**前导零。gerbv 和 gerbonara 都把 `,LZ` 映射为 trailing omission | 用常量表加注释固定这一映射；为 `METRIC,LZ` 加 `;FILE_FORMAT=4:4` 的组合写 fixture（Altium：`X0185225` → 0185.2250 mm） |
| E3 | 缺少头部，或单位、格式未声明 | 无法确定数值 | PADS `Drill.drl`：只有 `%`，没有 M48，没有单位，工具 `T1C.015F095S3` 在正文内联定义，坐标形如 `X01095Y0127`（变长）。gerbv 在缺少 LZ/TZ 时报错后默认按 leading 处理，注释写着 "XXX We should probably ask the user"。gerbonara 遇到裸 `INCH` 时隐式采用 2.4 格式（Fritzing、DipTrace、geda、pcb-rnd 都这样输出） | **按项目约束必须报 ambiguity**：给出候选 {unit × zeros × format}，附上证据（坐标位数分布、是否落在板框和铜焊盘上）作为排序参考，但不自动选定。合成测试：去掉头部后，期望输出诊断，而不是给出数值 |
| E4 | 格式信息在旁路文件里 | 单独上传 `.drl` 时无法解析 | Allegro 在 `ENHANCED_EXCELLON NO` 时没有 M48，格式（`INTEGER-PLACES`、`SUPPRESS-LEAD-ZEROES` 等）写在 `nc_param.txt` 里，工具尺寸以 `;T01 Holesize 1. = 12.0 ... PLATED MILS` 注释形式出现，或者写在 `ncdrill.log` 里；Zuken 的格式写在 log 中（gerbonara `parse_allegro_ncparam`、`parse_zuken_logfile`） | 在 zip 范围内查找旁路文件，并标注 `source=sidecar:<path>`；没有找到时报 ambiguity；注释里两套参数和单位互相冲突时报 conflict（MILS 与文件参数矛盾的情况 gerbonara 遇到过） |
| E5 | 工具定义的位置和顺序 | 未定义工具、工具被重复定义 | 工具在正文内联定义（PADS）；工具倒序排列（geda）；选择了从未定义的工具（Allegro）；`T0` 表示卸刀或结束；`T1`、`T01`、`T001` 是同一个工具；有的 OrCAD/Allegro 文件**没有换刀命令**，而是按孔径顺序以 M00 分隔（gerbonara `allegro_eof_toolchange_hack`）；正文里出现 M71/M72 会改变单位 | 工具号按整数归一化；重定义时报 warning；"没有换刀、用 M00 分段"属于启发式推断，必须报 ambiguity 并标注 |
| E6 | 工具尺寸与坐标单位或格式不同 | 孔径错 25.4 倍或 1000 倍 | gerbv：头部数字格式固定，"while the number format within the file can differ"；gerbv 还会把 ≥4 inch 的孔径当作 mil，这是**静默猜测**，不可取。OrCAD 样例：`METRIC` 下出现 `T04C139.7` | 孔径和坐标分开记录单位来源；孔径超出合理范围（例如 >10 mm 或 <0.05 mm）时出诊断，不自动换算 |
| E7 | 小数点与零省略混用 | 带小数点的值被二次缩放 | KiCad 4 输出 `INCH,TZ`，坐标却带小数点；KiCad 5+ 输出 `;FORMAT={-:-/ absolute / metric / decimal}`；Eagle 9 输出 `METRIC,TZ,000.000`；Target3001 使用显式小数点，但零写成 `00`（gerbonara） | 值里有 `.` 就按 decimal 解析，与 LZ/TZ 无关；对 `00` 这类特例单独测试 |
| E8 | `METRIC,000.000` 之类的格式后缀 | 位数理解错 | gerbv 把 `000.000`、`000.00`、`0000.00` 分别映射到 3.3、3.2、4.2；Altium 和新版 EasyEDA 使用 `;FILE_FORMAT=n:m` 注释，有的文件两种都写 | 两处都有时比对，冲突就报错；格式后缀与 FILE_FORMAT 的优先级要写进文档 |
| E9 | 槽孔与 routing | 槽孔丢失，或变成一个孔 | 槽孔有多种写法：G85 canned slot（`X..Y..G85X..Y..`）；G00 → M15 → G01/G02/G03 → M16（KiCad 默认、Altium SlotHoles）；Siemens 在 routing 状态下使用不带 G 码的裸坐标；XNC §3.13 中 G02/G03 用 `A<radius>`（≤180°，有两个候选圆心），也有方言用 I/J。gerbv 对 G00/G01 的处理是记录 "Unsupported" 后**跳过** | 每种写法都要实现，或者报 unsupported，**不能静默跳过**；按 tool 统计 hit 与 slot 数量，与 `.DRR`/`.LDP` 报表交叉核对（Altium） |
| E10 | 镀铜与非镀铜的划分 | PTH/NPTH 统计错，环宽检查错 | XNC 和 Gerber 用**文件级**属性表示镀铜，规定 PTH 和 NPTH 分开成不同文件（XNC §4）。实际情况：Altium 用 `;TYPE=PLATED`/`;TYPE=NON_PLATED` 在同一文件内分段（composite），还把 RoundHoles 和 SlotHoles 拆开；KiCad 可以选择合并 PTH 和 NPTH；EasyEDA 输出 `_PTH`/`_NPTH`；Allegro 在注释里逐个工具标 `PLATED`/`NON_PLATED`/`OPTIONAL`；gbrjob 允许 `XPlated,i,j,XTH` 表示混合（JOB §2.7） | 镀铜状态是三值的（plated / non-plated / unknown），并记录来源；无法确定时孔的 plating 为 unknown，环宽检查要标为不确定 |
| E11 | 罕见命令 | 孔数偏少 | repeat code `R`（Allegro 参数 `REPEAT-CODES YES`）、`M97/M98` 文字、`M25/M01/M02` pattern、`M70/M80/M90` 镜像或交换轴、`G93` 设零点（Siemens 输出无意义的 `G93X0Y0`）、`ICI,ON`/`G91` 增量、`G40-42`/`F..` 等 CAM 命令 | 每个命令要么实现，要么报 unsupported 诊断；对孔数敏感的命令（R、pattern）未实现时，inspect 必须标注孔数不可信 |
| E12 | 头部杂项 | 解析失败 | Eagle 在头部写 `;GenerationSoftware,...*%`（混入了 Gerber 语法）；Fritzing 同时有 `%` 和 M48；KiCad 和 Ucamco 用 `; #@! TF.FileFunction,Plated,1,2,PTH` 携带 X2 属性（XNC §4.1）；OrCAD/Allegro 头部有 `;LEADER: 12` | `;` 后面的内容全部当作注释处理，但对 `#@!`、`FILE_FORMAT`、`TYPE=`、`Holesize` 做结构化提取，并标注来源 |

### 3. `.gbrjob` 与 zip 打包

| # | 陷阱 | 症状 | 根因 / 证据 | 预防与测试 |
|---|------|------|-------------|------------|
| J1 | 旧版 Gerber 语法的 job 文件 | 按 JSON 解析失败 | Eagle 9.0 输出的 `.gbrjob` 是 **Gerber 语法**（`%TF.FileFunction,JobInfo*%` 加 `%TJ.B_LayerNum,..*%` 之类的 `TJ.*` 属性），不是 JSON（gerbonara `eagle-newer/gerber_job.gbrjob`） | 先嗅探首字节（`{` 还是 `G04`/`%`），两种格式都支持，或对 Gerber 语法的 job 报 unsupported |
| J2 | JSON 数值精度 | 板厚等数值有漂移 | JOB §2.2：单位是 mm，UTF-8 编码，数值在 IEEE double 范围内 | serde_json 开启 `arbitrary_precision`，或者先取原始字符串再按 decimal 转成 nm，不经过 f64 |
| J3 | `Path` 的解析 | 文件对不上 | JOB §2.7：path 相对于 job 文件所在位置；不同操作系统的大小写和 `\` 分隔符可能不一致（推断，未在样例中见到） | 先精确匹配，失败后做大小写不敏感匹配并记 warning；job 里引用的文件缺失、或 zip 里的文件没有出现在 job 中，都列入 inspect 结果 |
| J4 | job 与文件内容矛盾 | 层序或层数错误 | job 的 `LayerNumber`、`FileFunction` 与文件内 `TF.FileFunction` 可能不一致；`MaterialStackup` 如果出现就必须完整（JOB §2.5）；FilePolarity 是 Negative 的情况（JOB §2.7 "solder masks are normally negative"） | 出现矛盾时报 conflict，并列出两个来源；FilePolarity 必须参与面积和覆盖计算 |
| J5 | job 中含 PII | 泄露个人信息 | Eagle 的 `TJ.B_Owner` 包含姓名和邮箱；Allegro 的 G04 里有 `Layout Name: C:/Users/<user>/...` 这样的绝对路径 | 输出中的注释或元数据字段默认脱敏或截断；fixture 入库前要清洗 |
| Z1 | 夹带非制造文件 | 把 BOM 或说明文本误识别为层 | Altium 附带 `.REP .EXTREP .RUL .apr .APR_LIB .DRR .LDP`；EasyEDA 附带 `How-to-order-PCB.txt`、BOM/CPL CSV；Allegro 附带 `art_param.txt`、`photo.log`、`netlist.err`；还有 PDF 图纸 | **按内容嗅探格式**（Gerber、Excellon、job、IPC-356、其他），扩展名只作参考。Upverter 的 `design_export.xln` 实际内容是 Gerber（gerbonara NOTES） |
| Z2 | 扩展名千奇百怪 | 层识别失败 | `.GTL/.G1/.GP1/.GM14/.GKO`（Altium）、`.pho`（PADS）、`.art`（Allegro/OrCAD）、`.gdo/.ncd`（Siemens）、`.fdr`（Zuken）、`.TXT`（Altium 钻孔，但也可能是 readme）、`.xln`、`.cmp/.sol`（旧 Eagle，需验证） | 厂商规则放在独立模块（符合项目约束），文件名推断的结果必须标注 `source=filename:<vendor-rule>` |
| Z3 | 嵌套与重复 | 同一层出现两次 | 多层嵌套目录、zip 中套 zip、`__MACOSX/._*` 资源分叉文件、新旧版本混在一起、大小写不同的同名文件、`.GKO` 与 `.GM1` 同时存在 | 对内容计算 SHA-256 去重；功能相同的不同文件报 `duplicate-layer` 诊断；限制嵌套 zip 层数 |
| Z4 | 文件名编码 | 中文文件名乱码 | ZIP 文件名默认是 CP437，只有 flag bit 11 置位时才是 UTF-8；中文 Windows 工具常用 GBK 写入且不置位（行业常识，需用样本验证） | 记录原始字节；不是合法 UTF-8 时尝试候选编码并标注；不要用文件名中的文本做唯一键 |
| Z5 | 安全 | zip bomb、Zip Slip | `../`、绝对路径、symlink、加密条目、超高压缩比 | 只在内存中读取，不解压落盘；限制条目数、总大小、压缩比 |
| Z6 | 文件内容编码 | 注释乱码；`*` 前混入非 ASCII 字符 | GS §3.1 规定 UTF-8；旧文件可能是 Latin-1 或 GBK，带 BOM，CR/CRLF 混用，末尾有 `0x1A`/NUL 填充（推断） | 字节级 lexer：命令部分只接受 ASCII，注释允许任意字节并做 lossy 标注 |

### 4. 各 EDA 工具已知怪癖（输入侧，仅限证据范围）

| EDA | Gerber | Excellon | 层识别 |
|-----|--------|----------|--------|
| **Altium** | `%FSLAX44Y44*%`+`%MOMM*%`+冗余的 `G71*`；旧版默认 inch 2:5；内层大量使用 LPC | `.TXT`；`METRIC,LZ`+`;FILE_FORMAT=4:4`；`;TYPE=PLATED/NON_PLATED` 在同一文件内分段；拆成 RoundHoles/SlotHoles；槽孔用 G00/M15/G01/M16；工具写成 `T1F00S00C0.2000` | Protel 扩展名；多个 `.GMn` 机械层中哪个是板框存在歧义（gerbonara TODO：取编号最小的并警告），所以板框必须报 ambiguity；`.GKO` 也可能是 keep-out 而不是板框 |
| **KiCad** | 可选 Protel 扩展名、X2 开关（关闭时为 `G04 #@!` 注释形式）、netlist 属性、"disable aperture macros"；FSLAX46 mm；宏里有 `0` 注释原语 | `FMAT,2`；`;FORMAT={...decimal}`；KiCad 4 用 `INCH,TZ` 加小数点；可选 PTH/NPTH 合并；椭圆孔用 route 或 G85 二选一；`; #@! TF.FileFunction,...` | 文件名 `-F_Cu`（6+）与 `-F.Cu`（5）都有；5.1+ 输出 JSON gbrjob |
| **Eagle / Fusion** | 宏 `OC8` 用大写 `X` 做乘法；`G04 #@! %TF...` 中有不成对的 `%`；FSLAX34 | `METRIC,TZ,000.000`；头部有 `;...*%` 杂质 | 9.x 的 gbrjob 是 Gerber 语法；旧版 `.cmp/.sol/.stc/.sts/.plc/.pls`，钻孔为 `.drd`，rack 文件单独存放（需验证） |
| **OrCAD / Allegro** | `%FSLAX25Y25*MOIN*%` 合并块；`%IR0*IPPOS*OF..*MI..*SF..*%`；`.art`；层信息只在 `G04 Layer: ETCH/TOP`、`File Origin: Cadence Allegro` 中 | `ENHANCED_EXCELLON NO` 时没有 M48；格式在 `nc_param.txt`，工具在 `;T01 Holesize` 注释（MILS）或 `ncdrill.log`；OrCAD 有无换刀命令、用 M00 分段的文件；槽孔在 `.rou`；有 backdrill 文件 | 没有通行的命名约定（gerbonara："Allegro doesn't have any widespread convention"），内层文件名随意，只能依据 G04 元数据或 gbrjob |
| **PADS** | `G04 PADS 9.2 ... generated Gerber (RS-274-X)`；`%IN "..."*%`；`%FSLAX35Y35*%` inch | 只有 `%`、没有 M48，没有单位，工具内联定义，零省略方式未声明，是最典型的歧义来源 | `.pho`，名字由用户自定义（`Layer2.pho`、`art001.pho`）；gerbonara："Pads also does not seem to have a factory-default naming schema" |
| **EasyEDA** | `G04 EasyEDA v6.x`；`Gerber_TopLayer.GTL` 这类名字 | `INCH,LZ`+`;FILE_FORMAT=2:4`+`;Holesize 1 = 0.0120 inch`；Holesize 注释中的单位有两种写法（gerbonara 注释）；`_PTH`/`_NPTH` 分开 | 附带 `How-to-order-PCB.txt`、BOM/CPL |
| **Siemens (Mentor/Xpedition)** | 使用 G74；首条坐标可能缺轴；有隐式重复 D02；`%ICAS*%` | `G93X0Y0`；routing 中使用裸坐标；`.ncd` | `.gdo` |
| **Zuken / Target3001 / geda / Fritzing** | Zuken 的 region 使用未定义的 D10；Zuken 用 M00 结束 | Zuken 的格式写在 log 中，有 `VER` 命令；Target 把零写成 `00`；geda 只写裸 `INCH`、工具倒序；Fritzing 同时有 `%` 和 M48 | — |

> 上表中的 Altium、KiCad、Eagle、Allegro、PADS、EasyEDA、Siemens 各项都有 gerbonara 中的真实样例或源码注释作为证据；标"需验证"的条目还缺少样例。不同版本的 EDA 行为不同，结论都应绑定生成软件的版本（`TF.GenerationSoftware`、注释中的版本号）。

### 5. 数值陷阱

| # | 陷阱 | 症状 | 根因 / 证据 | 预防与测试 |
|---|------|------|-------------|------------|
| N1 | inch→nm 并非总是精确 | 往返转换不一致；结果有 0.4 nm 级的偏差 | 1 in = 25 400 000 nm（精确）。inch 4 位小数的量子是 2 540 nm，5 位是 254 nm，都精确；**6 位（现行规范要求）的量子是 25.4 nm，不是整数 nm**。AD 参数是任意精度的 decimal（例如 `0.0118110` in）；mm 7 位以上小数也低于 1 nm | 选项 A：内核单位仍用 nm，转换走"整数 mantissa × 25 400 000 ÷ 10^d"，用 i128 做 round-half-even，并记录每个文件的最大舍入误差。选项 B：内核单位改为 0.1 nm，inch 6 位就能精确表示，但必须用 i64。这是需要上游做的架构决策，这里只列出权衡。**禁止**用 `str::parse::<f64>()` 后再乘系数 |
| N2 | 位宽与溢出 | 大坐标溢出；布尔运算 panic | i32 nm 的范围是 ±2.147 m；**i_overlay 的 i32 引擎输入范围只有 ±2^30 ≈ ±1.07 m**（docs.rs："`-2^(N-2)..=2^(N-2)-1`"），而且 "Infallible APIs panic on invalid bounds"。FS 最多允许 6 位整数（inch 下约 25 km）。面积：叉积的单项可达 (1.07e9)² ≈ 1.15e18，累加后会超过 i64（9.22e18） | 解析层用 i64 存坐标；进入布尔运算前平移到局部原点并检查范围，超出范围报诊断；**只用 fallible API**（MCP server 不能 panic）；面积、叉积累加用 i128 |
| N3 | 三角函数不确定 | 不同 OS 或架构下输出的位不同 | 宏旋转、P 型 aperture、primitive 5/7、LR 都需要 sin/cos；Rust std 的 `f64::sin` 依赖平台 libm，文档不保证精度一致 | 用纯 Rust 的 `libm` crate（musl 移植），或对 0/90/180/270° 走精确分支；CI 在 Linux、macOS、Windows 上对 golden JSON 做逐字节比较 |
| N4 | 圆弧扁平化误差 | 铜面积偏小；线距偏大；结果随容差变化 | 弦高误差 e = r(1−cos(θ/2))，整圆需要的段数 n = ⌈π / acos(1−e/r)⌉。r=10 mm、e=100 nm 时约 703 段；r=0.1 mm 时约 71 段。内接多边形的面积相对误差约为 (4/3)·e/r（上述 r=10 mm 时约 1.3e-5）；每一侧的 clearance 被高估最多 e | 容差作为显式参数写进输出（`flatten_tolerance_nm`）；线距、环宽优先用解析几何计算（点到弧距离）；audit 设置"阈值 ± 不确定带"，落在带内的项判定为 `uncertain` |
| N5 | 布尔运算鲁棒性 | 自交、细缝、碎片；clearance 消失 | GS §4.14.2：允许 ±0.5 µm 扰动，非重合元素之间至少要相隔 1 µm；cut-in 的零宽桥；共线重叠边；坐标对齐到网格时会产生新的自交 | 布尔运算全程用整数（i_overlay 的整数 API）；按 G6 的方法比较 NonZero 和 EvenOdd；对布尔结果做不变量检查（面积单调、无自交）；用 property test 随机生成重叠和极性序列 |
| N6 | 输出顺序不确定 | 同一输入两次运行结果不同 | `HashMap` 迭代顺序是随机的；rayon 并行归约的顺序不固定 | 输出容器用 `BTreeMap` 或 `IndexMap`；并行结果按稳定的 key 排序后再归约；同一输入跑 N 次，对比哈希 |
| N7 | 拒绝服务 | OOM 或卡死 | SR 次数相乘、AB 深层嵌套、宏表达式深度、绘制操作数量巨大（painted pour，GS §7.2） | 每一类都设预算上限，超出时报 `resource-limit` 诊断 |

### 6. 测试样例许可陷阱

| # | 陷阱 | 证据 | 预防 |
|---|------|------|------|
| L1 | 公开样例许可证混杂 | gerbonara `tests/resources/` 各子目录：eagle-newer、fritzing、siemens-2 是 **MIT**；diptrace 是 **BSD**；altium-composite-drill 和 zuken-emulated 是 **CC-BY 3.0**；kicad-older 和 siemens 是 **CC-BY-SA**；fab-3000、geda、fusion360 是 **CERN-OHL-S/W**；Target3001 是 CERN-OHL v1.2；pads、pcb-rnd、upverter、p-cad 是 **GPL-2/3**；allegro、easyeda、kicad-x2-tests、orcad 等**没有声明许可**（来自 issue 附件或论坛）。gerbonara 代码本身是 Apache-2.0，但这不覆盖样例 | 只有 MIT、BSD、CC-BY（附署名）、CC0 可以直接 vendor；copyleft 和未声明许可的样例**不入库**，改为外部语料：下载脚本加 SHA-256 加逐文件 LICENSE，作为单独的 opt-in 集成测试目标（不是 skip） |
| L2 | tracespace fixtures | README 只写 "sample open-source PCB files"，没有逐板许可证 | 逐板追溯上游许可证之后再用 |
| L3 | gerbv 测试文件 | 项目是 GPL-2.0，测试文件没有单独声明许可 | 只把 gerbv 当作差分对照的**可执行 oracle** 来运行，不复制它的文件或代码 |
| L4 | Ucamco 规范示例 | GS §1.4："All rights reserved. No part of this document ... may be re-distributed, reproduced"；Gerber Format® 是注册商标 | 不要逐字复制规范示例作为 fixture，应按语义重写最小样例；规范 PDF 不入库 |
| L5 | 客户文件和 PII | 项目约束禁止提交客户文件；公开样例中也含有作者姓名、邮箱、本机路径（J5） | 加一个 pre-commit 或 CI 检查，扫描 fixture 中的 `TJ.B_Owner`、邮箱、`C:/Users/` 路径；**自行生成为主**：用 `kicad-cli` 从自有的 MIT 设计导出，覆盖各种选项组合（X2 开/关、Protel 扩展名、PTH/NPTH 合并、G85 与 route、inch/mm、零省略方式），再配合手写的规范构造最小样例 |
| L6 | 在线参考查看器 | GS §1.3 提供 Reference Gerber Viewer | 只上传自有或公开样例做对照，**不要上传客户数据** |

---

## Recommendations

按风险高低排序：

1. **Excellon 格式推断改为"证据链 + 歧义报告"**（E1–E6）。这是来料审查的首要失败点，PADS、Allegro、geda 等的真实样例都缺少关键声明。输出候选解释和排序证据，但不自动选定，这与项目约束一致。
2. **极性与图像模型按有序对象流实现**（G11、G13、G14）。按 polarity 分段批量做布尔运算。dark/clear 叠加、SR 重叠、AB 在 LPC 下翻转这几类 golden 测试是铜面积正确性的底线。
3. **数值策略在写解析器之前定下来**（N1–N3）。内核单位（nm 还是 0.1 nm）、i64/i128 的使用边界、舍入规则、libm 的选择要先决定。这些属于架构决策，PITFALLS 只给出权衡，建议由 `arch` 研究或 roadmap 决定。
4. **弃用构造用"白名单 + 分级诊断"处理**（G1–G3、G15–G17）：取默认值时记 info，取非默认值时报 ambiguous 或 unsupported，绝不静默变换或跳过。
5. **region 有效性做双填充规则比较**（G6、N5），用来低成本检测无效 contour，给出诊断。
6. **层识别冲突要显式输出**（G21、J4、Z2）：X2、gbrjob、注释元数据、文件名四个来源给出的结论都带 `source` 字段，不一致时报 conflict。
7. **fixture 以自行生成为主，外部语料 opt-in**（L1–L5）。仓库内只放 MIT、BSD、CC-BY 样例和自行生成的样例，并加一道 PII 扫描。
8. **资源预算和安全**（Z5、N7、G22）从第一版就实现，因为 MCP 服务会处理不可信输入。

## Open Questions

- Gerber 规范 2026.05 相对 2024.05 的变更（新增弃用项、章节号变化）尚未核对。
- 内核单位选 nm 还是 0.1 nm：inch 6 位小数的文件在来料中占多大比例，需要用真实样本统计。
- 旧版 Eagle（≤7）的 `.drd` 加 rack 文件、OrCAD Layout 的扩展名、Altium 旧版是否输出 `G54`、ZIP 文件名 GBK 的实际情况，都缺少样例证据，需要补充。
- i_overlay 的 i64 引擎在 copperlens 典型规模（10^5–10^6 条边）下的性能，以及 fallible API 能覆盖哪些操作，需要做 spike 验证。
- G02/G03 前没有 G74/G75 的文件，在主流 CAM（CAM350、Genesis/InCAM）中默认按哪种模式处理？这决定歧义报告中候选的排序依据。
- `IPNEG` 和负片平面层（如 Altium 旧版内电层）在当前来料中是否仍然常见，需要抽样统计。
- 外部 opt-in 语料的托管方式（独立仓库还是下载脚本）和 CI 策略，需要与 test-conventions 协调。
