---
title: 含授权 checkpoint 的计划要避免整个 wave 全部 blocked（E002）
type: tip
explicitId: tip-20261216-cc4cfafbc0bf0e8f
created: 2026-12-16T20:33:18.327Z
keywords:
  - session-knowledge
  - manual
  - promoted
sourceRef: "evidence:run:run-283fedbb3949"
lifecycleStatus: active
---

## 坑点：计划里有需要用户授权的 checkpoint 任务时，可能整个 wave 都 blocked（E002）

**失败模式**：execute 的执行规则如下：
- wave 之间串行，wave 内并行。
- 任务无法完成时标为 blocked，wave 结束后询问 continue 或 stop。
- **整个 wave 都 blocked 时报 E002，直接停止执行**。
- 续跑从第一个含未完成任务的 wave 开始。

如果把只有用户授权后才能满足的 convergence（push、`workflow_dispatch`、在 CI 参考机上测量等对外操作）放进早期 wave 的每一个任务，首轮这个 wave 就会全部 blocked，所有下游任务都无法开工。copperlens S1 计划第 1 轮就是这样：W1 的 S-A spike 和 workspace 骨架都把 CI 全绿当作完成条件，被 plan-checker 判为 critical。

**预防**：
1. 每个 wave 至少要有一个无需授权就能完成的任务。骨架类任务的 CI 全绿只作为“可选的提前推送”，失败记入 concerns，不作为完成条件。
2. CI 授权类验证集中放到收尾任务里，并且只覆盖不依赖同一 wave 其他任务产物的作业，否则收尾任务隐含依赖同 wave 的任务。
3. 依赖 checkpoint 产物的下游任务加“步骤 0”上游门禁：检查上游真正产出的符号或文件（例如 `pub fn parse(` 入口、spike 报告中的 Decision key），不能用骨架任务预建的空文件当判断依据。
4. 在 plan.json / waves.json 里写明三件事：哪些 wave 结束时选 continue；首轮哪些任务会成为 upstream_blocked；授权后的续跑顺序。

**取舍**：CI 验证集中到收尾，会让 msrv / cargo-deny / 三平台问题较晚暴露。可以在 W1 由用户事先明确授权一次可选的提前推送来缓解。这一步默认跳过，也不作为完成条件。
