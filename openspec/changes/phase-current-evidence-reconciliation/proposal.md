# M1 与 umbrella 当前 phase/roster 表述同步

## Why

审计 M1 Native heap 前置门时发现，[`m1.md`](../../../docs/roadmap/milestones/m1.md) 的无日期当前段（当前输入行65）仍称系统只有六根、完整 C3 尚未通过；[`umbrella proposal`](../poc-to-target-cutover/proposal.md) 行18仍将 C3/C4 写为六根/十根。这与当前唯一 phase 游标中 C3 七根、C4 十一根已达出口的事实矛盾。

## What Changes

仅同步上述两处当前 phase/roster 投影，引用原 phase 游标、plan §2 与 C4 出口。保留历史 checkpoint，不修改阶段的目标、依赖或验收要求。

本 change 为 PROPOSED，未改上述正文。C5 仍是 DESIGN GATE/APPLY NOT OPEN，尚无登录、shell 或普通 `/app`/`/deps` 运行闭包。

## Capabilities

`skip_specs: true`；既有状态同步，不新增阶段、root、协议或能力。

## Impact

拟修改仅限 M1 当前一句与 umbrella proposal 的阶段摘要。长期 task VERIFIED、C7 删除门、普通用户和 C5 durable Audit 决策不受本项改变；Native heap README 由[独立同步项](../native-heap-consumer-evidence-reconciliation/proposal.md)持有。

证据见[Native heap 审计的前置状态核对](../poc-to-target-cutover/reviews/20261003-native-heap.md)、[当前 phase 游标](../poc-to-target-cutover/milestones/closed-world-cutover.md) §15.2.1 与[原 C4 出口](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本轮没有重新执行启动验收。
