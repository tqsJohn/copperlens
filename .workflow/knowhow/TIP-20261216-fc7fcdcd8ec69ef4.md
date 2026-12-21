---
title: run next 分派后 upstream 为空时用 run create --input 重新绑定
type: tip
explicitId: tip-20261216-fc7fcdcd8ec69ef4
created: 2026-12-16T20:33:18.075Z
keywords:
  - session-knowledge
  - manual
  - promoted
sourceRef: "evidence:run:run-283fedbb3949"
lifecycleStatus: active
---

## 坑点：`maestro run next` 分派的 Run 可能不绑定 upstream

**现象**（maestro CLI 0.5.91）：用 `maestro run next` 分派某个 chain 步骤后，birth packet 和 `maestro run brief` 里的 `upstream` 可能是空的 `{}`，`task.input_refs` 也为空。即使 Session 的 `artifacts.json` 里已经有该步骤 contract `consumes` 声明的别名（例如 plan 消费的 `current-analysis`、`session-priors`），情况也一样。`run next` 没有 `--input` 选项。

**为什么要处理**：run-mode 规定只能从 canonical upstream map 消费上游。upstream 为空时如果改成按路径直接读取产物，Run 的 `input_refs` 会是空的，产物血缘就断了，下游 execute / verify 无法追溯到计划依据。

**做法**（在 Run 开始做任何工作之前）：
1. 检查 birth packet 的 `upstream`。为空、但 Session registry 里有对应别名时，继续下面的步骤。
2. 对每个要消费的 Artifact 运行只读检查：`maestro artifact inspect <ART-id> --session <sid> --consumer <command> --alias <alias> --json`。只有 `classification=compatible` 才继续。
3. 取消这个空 Run：`maestro run cancel <run-id> --session <sid> --actor <actor> --expected-run-revision <r> --expected-orchestration-revision <o> --json`。chain 步骤会回到 pending。
4. 重建并显式绑定：`maestro run create <command> "<task args>" --session <sid> --run <new-run-id> --step <step-id> --input <ART-1> --input <ART-2> --actor <actor> --expected-orchestration-revision <cancel 返回的 revision> --json`。新 Run 的 `task.input_refs` 和 `upstream` 就会包含这些 Artifact。
5. `--retry-of-run` 只用于 failed Run，重建 cancelled Run 时不要加。

**适用范围**：下一步 execute 消费 `current-plan`（以及 plan 之后的 verify / review）时，分派后都要先检查 upstream 是否已绑定。
