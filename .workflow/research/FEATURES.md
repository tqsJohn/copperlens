# Features Research

> 研究角度：`features`（能力调研）。项目：copperlens（greenfield，尚无源码）。
> 输入：`.workflow/project.md`、`docs/idea.md`，以及同家族项目 maiyulao-cad（只读参考）。
> 说明：本会话中 WebSearch 不可用，只能用 WebFetch 抓取指定 URL。下文的厂商阈值、KiCad `.gbrjob` 字段和工具能力都来自实际抓取的页面，并附链接。标注 **[未核实]** 的条目来自行业惯例或记忆，没有拿到一手页面，进入实现前需要逐条核对。

## Summary

来料审查和报价最需要的是一组板级事实：铜层数、外形尺寸、最小线宽/线距、最小孔径、孔数、PTH/NPTH、槽孔、环宽，以及板厚和表面处理。前五六项可以从 Gerber/Excellon 几何中确定性地算出来；板厚、表面处理、铜厚、颜色只能读 `.gbrjob`，缺失时必须返回 `null` 并说明原因，不能推断。
现有工具大致分三类：GUI 查看器（gerbv、KiCad GerbView）、上传到云端的厂商 DFM（JLC、PCBWay 等）、昂贵的商业 CAM（Valor DFMStream，前身 CAM350；Genesis/InCAM）。它们都不提供“确定性、可复现、带来源标注、遇到歧义就显式报告”的机器接口。copperlens 的差异点就在这里，而不在检查项的数量。
DFM 阈值因厂商和工艺档差别很大，规则阈值应当外置成可选的 profile，例如 `jlcpcb-standard`，或用户自己的 JSON，不应硬编码。
7 个原语建议这样分期：阶段 1 做 inspect、measure、render，再加一个最小的 query；阶段 2 做 audit 和 annotate；阶段 3 做 diff，以及 X2 net/元件级的 query。
歧义报告要让 Agent 能直接行动：给出稳定的错误码、所有候选解释、每个候选的几何后果预览、受影响的输出字段，以及可直接复制的解决参数。

## Findings

### F1. 报价/来料审查需要的板级事实

参考：JLCPCB 和 PCBWay 的能力页（见 F4）把价格档位划在层数、尺寸、最小线宽/线距、最小孔径、板厚、表面处理、颜色、特殊工艺（半孔、金手指、阻抗、盲埋孔）这些维度上；KiCad 的 `.gbrjob` 输出字段（见 F2）也覆盖其中相当一部分。

| 板级事实 | 首选来源（可追溯） | 后备来源（需标注 `source`） | 报价/审查用途 | 分类 |
|---|---|---|---|---|
| 铜层数 | X2 `.FileFunction,Copper,Ln,…`；gbrjob `GeneralSpecs.LayerNumber` | 文件名规则（厂商模块） | 基础价格档 | 必备 |
| 外形尺寸 X×Y、外形面积 | Profile 层几何（`.FileFunction,Profile`）的 bbox/面积 | gbrjob `GeneralSpecs.Size`（只做交叉核对） | 单价、拼板、最大尺寸校验 | 必备 |
| 板厚 | gbrjob `BoardThickness`，或 `MaterialStackup` 各层厚度之和 | 几何无法推导，返回 `null` + reason | 价格档 | 必备（只读不猜） |
| 表面处理 | gbrjob `GeneralSpecs.Finish` | 几何无法推导，返回 `null` | 价格档 | 必备（只读不猜） |
| 铜厚、阻焊/丝印颜色、板材 | gbrjob `MaterialStackup`（`Thickness` / `Color` / `Material`） | `null` | 价格档 | 有则透出 |
| 最小线宽 / 线距（内外层分开） | 几何测量 | gbrjob `DesignRules`（设计侧的声明值） | 工艺档（例如 4/4 mil、3.5/3.5 mil） | 必备 |
| 最小孔径（via / PTH / NPTH 分开统计） | Excellon 刀具表与实际使用的刀具；X2/XNC `.AperFunction` 区分 ViaDrill / ComponentDrill | 无 | 钻孔档（例如 0.15 / 0.2 / 0.3 mm） | 必备 |
| 孔总数、唯一孔径数、孔密度 | Excellon | 无 | 钻孔工时 | 必备 |
| PTH / NPTH 区分 | drill 文件 X2 `FileFunction,Plated` / `NonPlated` | 文件名；“孔上是否有铜焊盘”启发式（必须标注为 heuristic） | 工艺与价格 | 必备 |
| 槽孔（G85 / 铣槽） | Excellon 命令 | 无 | 加价项 | 必备 |
| 最小环宽 | 几何（孔与焊盘的关系） | 无 | 工艺档、IPC 等级 | 必备 |
| 盲埋孔 / 钻孔层跨 | drill `FileFunction,Plated,i,j,Blind/Buried` | 文件名 | HDI 加价 | 差异点 |
| 半孔（castellated） | gbrjob `Castellated`；`.AperFunction,CastellatedPad` | 几何：PTH 被外形线切割 | 加价项 | 差异点 |
| 金手指 / 边缘连接器、边缘镀铜 | gbrjob `EdgeConnector` / `EdgeConnectorBevelled` / `EdgePlating` | 几何启发（贴近板边、无阻焊的外层焊盘） | 加价项 | 差异点 |
| 阻抗控制 | gbrjob `ImpedanceControlled` | `null` | 加价项 | 差异点 |
| 各层铜面积 / 覆铜率 | 几何（必须正确处理极性、region 和 SR） | 无 | 电镀、蚀刻成本，铜平衡 | 差异点 **[未核实：在打样报价中通常不用，量产 CAM 中常见]** |
| 拼板 / step & repeat | `%SR` 命令，或多个外形 | 无 | 拼板费、交期 | 差异点 |
| 最小 BGA pitch、via-in-pad | `.AperFunction,BGAPad` / `ViaPad` 加几何 | 无 | HDI、塞孔加价 | 差异点 |
| 贴装面（单面/双面） | X2 `.C` 元件属性、paste 层是否为空 | 无 | 组装报价（二期） | 二期 |
| 生成软件 / 版本 | X2 `.GenerationSoftware`；gbrjob `Header.GenerationSoftware` | 文件头注释 | 选择厂商命名模块、排查已知问题 | 必备（元信息） |

要点：

- **两类来源必须区分开**：“几何实测”（measured）和“文件声明”（declared，来自 gbrjob 的 `DesignRules` / `Size`）。两者不一致本身就是有价值的审查发现，例如 `LayerNumber=4` 但只找到 2 个 Copper 文件。
- 报价通常按工艺档报，而不是按精确数值报。所以 `measure` 输出精确值之后，可以选择再输出“该值落在哪个 profile 档位”。这一步属于 audit/profile 的职责，不要写进 measure 本体。

### F2. Gerber Job / X2 能直接提供的事实（证据）

- **KiCad 的 `.gbrjob` 写出逻辑**（`gerber_jobfile_writer.cpp`）中实际出现的 key 如下：
  - `Header.GenerationSoftware{Vendor,Application,Version}`、`CreationDate`
  - `GeneralSpecs`：`ProjectId{Name,GUID,Revision}`、`Size{X,Y}`、`LayerNumber`、`BoardThickness`，以及按条件写出的 `Finish`、`ImpedanceControlled`、`Castellated`、`Press-fit`、`EdgePlating`、`EdgeConnector`、`EdgeConnectorBevelled`
  - `DesignRules[]`：`Layers`（Outer/Inner）、`PadToPad`、`PadToTrack`、`TrackToTrack`、`MinLineWidth`、`TrackToRegion`、`RegionToRegion`
  - `FilesAttributes[]`：`Path`、`FileFunction`、`FilePolarity`
  - `MaterialStackup[]`：`Type`、`Name`、`Color`、`Thickness`、`Material`、`DielectricConstant`、`LossTangent`、`Notes`

  来源：<https://gitlab.com/kicad/code/kicad/-/raw/master/pcbnew/exporters/gerber_jobfile_writer.cpp>
- 结论：**许多字段是按条件写出的**，缺失并不等于“没有该工艺”。例如没有 `Finish` 只能说明“未声明”，不能理解成“无表面处理”。输出里应当区分 `absent` 和 `false`。
- 规范版本：Gerber Layer Format **2026.05**；Gerber Job Format **2020.08**；下载页为 <https://www.ucamco.com/en/gerber/downloads>。`Finish` 的合法枚举值、spec 里其他可选字段没能从 PDF 中提取出来（本机缺少 PDF 文本工具）**[未核实]**，需要在 tech/arch 阶段对照原文。
- X2 属性中对来料审查最有用的 **[未核实细节，以 2026.05 原文为准]**：
  - 文件级：`.FileFunction`、`.FilePolarity`、`.SameCoordinates`、`.GenerationSoftware`、`.ProjectId`
  - aperture 级：`.AperFunction`，值包括 ViaPad / ComponentPad / SMDPad / BGAPad / Conductor / Profile / ViaDrill / ComponentDrill / CastellatedPad 等
  - 对象级：`.N`（net）、`.P`（pin）、`.C`（component）
  - 元件属性：`.CRot`、`.CMnt` 等

  这些属性同时支撑 F5 中 query 和 diff 的 net/元件语义。

### F3. 可比工具与差异

| 工具 | 类型 | 主要能力（已核实部分） | 对 Agent 的不足 |
|---|---|---|---|
| gerbv / libgerbv | 开源 GUI + C 库 | 查看 RS-274X、Excellon、PnP；CLI 导出 `-x png/pdf/ps/svg/rs274x/drill`；测量工具；图层 and/or/xor 叠加；Excellon 缺少刀具定义时**从刀号推导孔径并打印警告**（man page 原话是“probably not what you want”） | 没有结构化 JSON；遇到歧义时只打警告、照样继续，正是 copperlens 要避免的“悄悄出错”。来源：[gerbv](https://gerbv.github.io/)、[man page](https://manpages.debian.org/testing/gerbv/gerbv.1.en.html) |
| tracespace | 开源 JS（MIT） | parser → plotter → SVG renderer；`identify-layers` **只靠文件名**猜层 | 项目处于“indefinite hiatus”，v5 已停止；文件名识别有已知误判（#49、#307）。来源：<https://github.com/tracespace/tracespace> |
| gerbonara | 开源 Python | 读写 Gerber / Excellon / IPC-356；按文件名和元数据识别层，已用 Allegro / Altium / Diptrace / Eagle / EasyEDA / KiCad / PADS / Xpedition / Zuken 等的样例测试；CLI 支持 render / analyze / merge | 官方说明非默认命名可能识别失败；X2 支持情况没有在首页说明。是**层识别规则的最佳参考来源**。来源：<https://gerbolyze.gitlab.io/gerbonara/> |
| KiCad GerbView | 开源 GUI | 可按 X2 的 component / net / attribute 高亮；测量；可转回 PCB（负片对象不能转） | 纯 GUI，没有批处理接口。来源：<https://docs.kicad.org/9.0/en/gerbview/gerbview.html> |
| 厂商在线 DFM（JLCPCB、PCBWay、NextPCB HQDFM 等） | 云端 / 桌面 | 上传后自动识别层并给出 DFM 提示和报价 | 必须上传设计文件（IP 外泄风险）；规则不透明，绑定单一厂商；结果不可复现。具体检查项清单本次没有抓到（页面 404 或连接失败）**[未核实]** |
| Valor DFMStream（原 DownStream CAM350，原 URL 现在 301 跳转到 Siemens） | 商业桌面 | 分析 Gerber / ODB++ / IPC-2581 / Excellon / Sieb&Meyer；DFM 分析；“Design Analyzer” 报告可直接发给工厂估价 | 商业授权、GUI 优先、无法嵌入 Agent。来源：<https://www.siemens.com/en-us/products/pcb/valor/dfmstream/> |
| Frontline Genesis / InCAM、Ucamco UcamX | 工厂侧 CAM | 工厂前处理、DFM、拼板 **[未核实细节]** | 昂贵，面向 CAM 工程师而不是 Agent |

copperlens 的定位差异（与 maiyulao-cad 的 Agent 合约一致，见 `maiyulao-cad/docs/agent_requirements.md` §1）：

1. **先保证精度，再追求召回**：遇到歧义返回 `null` + reason，而 gerbv 的做法是“警告后继续”。
2. **确定性**：同样的输入加同样的版本，输出字节一致的 JSON；结果不受厂商云端规则变化影响。
3. **每个事实都带来源**：`source = x2 | gbrjob | xnc | header | filename:<vendor> | heuristic`。
4. **本地、离线**：适合把来料文件当作敏感资产处理的场景。
5. **规则外置**：阈值通过 profile 选择，不绑定任何一家厂商。

### F4. DFM 检查：典型阈值与计算口径

**厂商阈值（已抓取）**，单位 mm，标准工艺，1 oz 铜：

| 检查项 | JLCPCB | PCBWay（标准 / 高级） |
|---|---|---|
| 线宽 / 线距 | 1–2 层 0.10/0.10；多层 0.09/0.09（BGA 扇出可到 3 mil） | 0.1/0.1（4 mil）；高级工艺外层 ≥5/6 mil |
| 最小机械孔 | 0.15（≤1 mm 板厚 + ENIG/OSP 可做 0.1，需加价）；NPTH 最小 0.50 | 0.15（<0.2 需加价）/ 0.20 |
| 环宽（PTH） | 推荐 ≥0.20；2 层绝对最小 0.18，多层 0.15 | 0.15（6 mil）；高级：via ≥5 mil，元件孔 ≥8 mil |
| 孔到铜 | via 孔到线 0.2；PTH 到线 0.28（推荐 0.35）；NPTH 到线 0.2 | 未列出 |
| 孔到孔 | via 0.2；焊盘孔 0.45 | 元件孔 ≥16 mil；via ≥11 mil |
| 铜到外形 | 铣边 ≥0.2；V-cut ≥0.4 | 0.25（normal）/ 0.20（medium） |
| 阻焊桥（dam） | 0.10（绿/红/黄/蓝/紫）；0.13（黑/白）；0.20（2 oz） | 4 mil（绿，<2 oz）；4.5 mil（杂色/黑）；5 mil（≥2 oz） |
| 丝印到焊盘 | 0.15 | 未列出 |
| 丝印线宽 / 字高 | ≥0.15 / 1.0 | 字宽 0.15 / 字高 0.8 |

来源：<https://jlcpcb.com/capabilities/pcb-capabilities>、<https://www.pcbway.com/capabilities.html>（两页都注明数值可能变动）。
结论：**同一个检查项在不同厂商、不同颜色、不同铜厚下阈值都不一样**。阻焊桥甚至依赖阻焊颜色，而颜色只能从 gbrjob 读到，所以阈值必须是 profile 加板级参数的函数。

**酸角（acid trap）**：本次没有抓到一手资料。业界惯例是把铜与铜之间夹角 < 90° 的空隙楔形标为风险，部分工具用更严格的角度 **[未核实]**。IPC-6012 Class 2/3 的环宽判定标准（例如 Class 3 外层最小环宽、Class 2 允许的破环角度）也需要对照原文 **[未核实]**。

**计算口径**（几何层面的通用方法；具体选哪种由 tech/arch 角度决定）：

| 检查 | 前提 | 常见计算方法 | 输出要素 |
|---|---|---|---|
| 线距（clearance） | 每层先按极性正确合成（LPD/LPC、region、SR 展开） | 布尔并集得到铜岛（连通分量），再用空间索引查询不同铜岛之间的最小距离。有 X2 `.N` 时可以按 net 区分“同网”和“异网”；没有 `.N` 时只能以几何连通作为“网”，需要在结果中注明 | 最小值、两端对象、位置 |
| 线宽 | 同上 | 两种口径：一是用 trace 的 aperture 直径（快，但 region 铺铜得不到）；二是形态学腐蚀（负偏置 w/2 后消失或断开的部位）。两种口径应分别报告并注明 `method` | 最小值、`method`、位置 |
| 环宽 | 钻孔与铜层对齐（同一坐标系） | 对每个孔，在每个铜层上找覆盖孔心的焊盘：环宽 = 孔心到焊盘边界的最小距离 − 孔半径。若为负数或孔心落在焊盘外，判定为 breakout | 每个孔每层的最小环宽、是否破环 |
| 孔到铜 | 同上，并且需要知道孔属于哪个焊盘/网 | 孔壁（孔心加半径）到**非自身焊盘**的铜之间的距离；内层需要单独计算（反焊盘不足） | 最小值、层、孔 |
| 孔到孔、铜到外形 | Profile 已闭合 | 孔壁间距；铜到 Profile 的距离（V-cut 和铣边阈值不同，但 Gerber 中通常无法区分加工方式，见 Open Questions） | 最小值、位置 |
| 酸角 | 铜层合成后得到多边形 | 在铜多边形的边界顶点上，计算**非铜一侧**的夹角；小于阈值并且楔形开口窄（开口宽度 < 某值）时报告。圆弧要先离散或解析求切线夹角 | 角度、位置 |
| 阻焊桥 / 阻焊 sliver | 阻焊层是**开窗**图形（正片表示开口） | 求相邻开窗多边形之间的最小距离（即阻焊材料条的宽度），低于 dam 阈值时报告；同时检查开窗是否露出相邻异网铜 | 最小宽度、位置 |
| 丝印压焊盘 | 丝印层、阻焊开窗层、铜层 | 丝印多边形与“阻焊开窗 ∩ 铜”（或直接与开窗）求交，或计算两者间距 < 阈值。很多厂商会自动裁掉压焊盘的丝印，所以这一项通常定为 warning | 面积 / 间距、位置 |

说明：上述检查都依赖“极性和 region 语义正确”加上“文件间坐标对齐正确”这两个前提（参见 project.md 的约束）。任一前提不成立时，相关检查应当整体标记为 `degraded`，而不是给出数值。

### F5. 7 个原语与 MVP 分期

对齐 maiyulao-cad：MCP 工具名使用 `<prefix>_<verb>` 形式（sibling 用的是 `cad_inspect` 等）；所有输出带 `ok`，失败时为 `{"ok":false,"error_code","message"}`；错误分类由单一函数统一给出 `(code, exit_code, hint)`；输出中有 `degraded` / `degraded_reasons`。这些出处见 `maiyulao-cad/rust/cadpeek_rs/src/error_classify.rs`、`mcp_stdio/output.rs`、`agent_requirements.md` §3。

| 原语 | 建议阶段 | 最小输出（MVP 必备字段） | 备注 / trade-off |
|---|---|---|---|
| `inspect` | 1 | `files[]`：路径、格式（RS-274X X1/X2、Excellon、gbrjob）、单位与 FS、生成软件、识别出的 `role` 以及 `role_source`。`stackup[]`：有序的层，含铜层数。`outline`：bbox、尺寸、面积、是否闭合。`drills`：按孔径分布，含 PTH/NPTH/slot 计数、最小孔。`apertures`：各类计数和 `AperFunction` 分布。`job`：gbrjob 原样透出。`job_vs_geometry` 一致性对照。`ambiguities[]`。`degraded` | 来料审查的入口；F1 中的“必备”行主要由它承载 |
| `measure` | 1 | 每层铜面积和覆铜率；外层/内层的最小线宽和线距（带 `method` 与位置）；最小环宽；孔到孔；铜到外形。每个值都带 `location` 和 `evidence` 引用 | 线距/环宽需要空间索引与布尔运算，这是阶段 1 工作量最大的部分。可以考虑参照 sibling 的 `--only` 按需计算，避免全量求解 |
| `render` | 1 | 指定层或叠层合成的 PNG/PDF；top/bottom 视角；可按 bbox 裁剪；输出确定性（同样的输入得到同样的像素） | 主要用于 Agent 的视觉核对，不是人看的出版物 |
| `query`（基础） | 1（建议） | 按 layer/role、bbox、aperture、AperFunction、drill tool 查询对象，支持稳定分页 | 遵守 sibling 的合约“inspect 汇总的内容都能通过 query 无损取回”。不做的话 inspect 只能截断 |
| `audit` | 2 | `profile`（名称加阈值快照）、`findings[]`：`rule_id`、`severity`、`measured`、`required`、`layer`、`location{x,y,bbox}`、`objects[]`；按规则汇总计数；`skipped_rules[]` 并附原因（前提不满足） | profile 外置：内置一两个公开厂商档位，并允许用户自定义 JSON |
| `annotate` | 2 | 把 audit findings 叠加到 render 图上（标记加编号）；可选地输出一个独立的 Gerber 标注层（不修改原文件） | 依赖 audit 的 finding 结构，因此跟 audit 同期 |
| `diff` | 3 | 新旧两组文件按层配对；每层的 XOR 面积和变化区域；钻孔的增、删、移、改径；外形变化；有 X2 时给出 net/元件级变化；对齐方式（原点偏移检测）与容差 | 第二场景（设计评审 / ECO）。没有 X2 的文件只能做到几何级别的 diff |
| `query`（X2 语义） | 3（或随 diff） | 按 `.N` net、`.C` 元件、`.P` pin 查焊盘和孔 | 依赖 X2 属性，多数旧输出没有，需要显式说明“文件无 X2 属性” |
| `doctor` / `schema` / `mcp` | 1 | 环境自检；schema 与 CLI 参数做反射一致性校验（sibling 的做法）；MCP stdio | 基础设施，阶段 1 就要有 |

### F6. 歧义报告应包含什么

**歧义类别清单**（项目约束点名的放在前面）：

| 建议 code | 触发条件 | 常见候选解释 | 可用于消歧的证据 |
|---|---|---|---|
| `EXCELLON_UNITS_UNDECLARED` | 头部没有 `INCH` / `METRIC`（或 M71/M72） | mm / inch | XNC/X2 注释、生成软件已知格式、与铜层叠合时的几何一致性 |
| `EXCELLON_ZERO_MODE_UNDECLARED` | 没有 LZ/TZ，坐标又不带小数点 | 前导零省略 / 后导零省略。注意 Excellon 的 `LZ` 表示“保留前导零”，与 Gerber 的 `FSL` 语义相反 **[未核实，需对照原文]** | 坐标带小数点时这一项无关；同上的几何证据 |
| `EXCELLON_DIGITS_UNDECLARED` | 整数位和小数位格式不明（例如 2.4、3.3） | 若干种数字格式 | 生成软件注释（例如 `;FILE_FORMAT=`，**[未核实]**） |
| `EXCELLON_TOOL_UNDEFINED` | 使用了未定义的刀号 | 无法确定孔径（gerbv 会从刀号推导，copperlens 应报告） | 外部刀具表 |
| `DRILL_PLATING_UNKNOWN` | PTH 和 NPTH 混在一个文件里，且没有属性 | plated / non-plated | X2 `FileFunction`、文件名、孔上是否有焊盘 |
| `LAYER_ROLE_UNKNOWN` / `LAYER_ROLE_CONFLICT` | 无法识别，或 X2、gbrjob、文件名三者结论冲突 | 多个 role | 来源优先级：X2 > gbrjob > 文件名 |
| `STACKUP_ORDER_UNKNOWN` | 内层编号无法确定顺序 | 多种排列 | gbrjob `MaterialStackup`、X2 `Copper,Ln` |
| `OUTLINE_MISSING` / `OUTLINE_OPEN` / `OUTLINE_MULTIPLE` | 没有 Profile；外形不闭合；有多个候选外形（例如多个机械层） | 若干候选层或若干闭合环 | X2 `Profile`、gbrjob `Size` 核对 |
| `FILE_ALIGNMENT_MISMATCH` | 钻孔与铜层的 bbox 或孔心对不上 | 偏移、单位错、镜像 | `.SameCoordinates`、孔与焊盘的重合率 |
| `GERBER_DEPRECATED_IMAGE_TRANSFORM` | 出现 IP / MI / SF / OF 等已废弃命令 | 按旧语义应用 / 忽略 | 规范规定的旧语义 **[未核实]** |
| `LAYER_POLARITY_NEGATIVE` | `FilePolarity=Negative` 或负片平面层 | 正片 / 负片 | gbrjob `FilePolarity`、X2 |
| `JOB_GEOMETRY_MISMATCH` | gbrjob 的 `LayerNumber` / `Size` 与几何结果不一致 | 以哪一方为准 | 只报告，不裁决 |

**一条歧义记录的建议字段**（字段名仅为示意，最终由 arch/tech 决定）：

- `code`：稳定的枚举，Agent 可以据此分支处理；`severity`：`ambiguous`（多个合法解释）、`invalid`（违反规范）、`degraded`（超出预算或前提缺失）。这三类要分开。
- `subject`：文件、行号或字节偏移、层、相关对象。
- `question`：一句话说明哪一点无法确定。
- `candidates[]`：每个候选包括 `interpretation`（例如 `{units:"mm", zeros:"TZ", digits:"3.3"}`）、`evidence[]`（支持和反对它的证据及各自来源）、`consequence`（采用该解释后的关键后果，例如钻孔 bbox、落在外形内的孔比例、孔心与焊盘的重合率、最小孔径）。**后果预览是 Agent 能在不重新调用的情况下做判断的关键。**
- `chosen`：默认是 `null`。只有存在明确的声明证据时才填写，同时填 `resolution_source`。
- `affected_outputs[]`：因为这条歧义被置为 `null` 的字段路径，例如 `drills.min_diameter`、`measure.annular_ring`。
- `resolve_with`：可以直接复制的消歧参数，同时给出 CLI 和 MCP 两种形式，例如 CLI `--drill-format file.drl=mm,TZ,3.3`，或 MCP 的等价 JSON 参数。
- 排序确定（按 file、offset、code），保证输出可复现。

**与 sibling 对齐**：maiyulao-cad 的做法是 `null` 加 `*_unavailable_reason`、`degraded_reasons`，并且只有当 ≥2 个独立来源互相印证时才给 `confidence="high"`（`agent_requirements.md` T5）。copperlens 可以复用同样的“多来源印证”口径。

## Recommendations

1. **阶段 1 以 F1 的“必备”行作为验收面**：层数、外形、最小线宽/线距、最小孔（分 via/PTH/NPTH）、孔数、槽孔、环宽，加上 gbrjob 的板厚和表面处理透传。每一项都带 `source`，并区分 measured 和 declared。理由：这是报价的最小闭环，也覆盖了 project.md 中 inspect 和 measure 的条目。
2. **阶段 1 同时提供基础 `query`**：理由是 sibling 的“inspect 汇总可以无损取回”合约；否则大板的 inspect 只能截断，Agent 无法下钻。X2 net/元件语义查询放到阶段 3。
3. **audit 的阈值外置成 profile**：内置公开厂商档位时附上来源 URL 和抓取日期，并允许用户提供 JSON。阈值要考虑颜色和铜厚（阻焊桥就依赖这两项）。理由：F4 显示阈值差异很大。
4. **annotate 与 audit 同期（阶段 2）**：先做 render 叠加，再考虑输出 Gerber 标注层。理由：annotate 唯一的输入就是 findings。
5. **歧义报告按 F6 的字段设计**，核心是 `candidates[].consequence` 和 `resolve_with`。理由：没有这两项，Agent 只能盲目重试或询问人类。
6. **层识别规则以 gerbonara 支持的工具列表作为覆盖目标的参考**（KiCad / Altium / Eagle 优先，其余逐步补充）。理由：它是目前公开的、测试覆盖面最广的文件名识别实现；tracespace 已停止维护。
7. **差异化宣传点放在“确定性、可追溯、离线、显式歧义”**，而不是检查项的数量。理由：在检查项数量上无法和 Valor 或厂商 DFM 竞争。

## Open Questions

- Gerber Job 2020.08 中 `Finish` 的合法枚举值，以及其他可选字段（例如孔公差相关字段）：PDF 没能提取，需要对照原文。
- 生成软件的已知格式注释（例如 Altium、KiCad 写在 Excellon 头部的格式注释）算不算“明确声明”，从而允许自动消歧？还是只能作为 candidate 的证据？这直接关系到“不得擅自套用默认值”这条约束的边界，需要做产品决策。
- 跨文件的几何印证（某个单位解释下孔心与焊盘重合率为 99%）能否作为自动消歧的依据？建议至多用来给出 `confidence`，`chosen` 仍保持 `null`。待定。
- Gerber 中通常无法区分 V-cut 和铣边，铜到外形的阈值应当取哪一个？需要 profile 参数或用户声明。
- 酸角角度阈值、IPC-6012 Class 2/3 环宽判定：缺少一手来源，需要补充核实。
- 厂商在线 DFM 的具体检查项清单（JLC、PCBWay、HQDFM）：本次抓取失败，可在 arch/roadmap 阶段补查，用来确定 audit 规则集的覆盖目标。
- 铜面积和覆铜率在报价中的实际权重（打样与量产的差别）：需要报价侧人员确认，决定它属于阶段 1 必备还是差异点。
