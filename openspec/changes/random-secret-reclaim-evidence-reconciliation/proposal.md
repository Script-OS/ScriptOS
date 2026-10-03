# Random secret 回收当前证据同步

## Why

[RandomInterface v1.1 §9](../../../docs/interfaces/service-protocols/random-interface-v1.1.md)结尾无日期的当前陈述（输入行430–434）仍称 D90 允许 raw `ReclaimDomain::AddressSpace` receipt、release 未逐页 scrub/recycle，要求这些工作在 Entropy/Credential production root 前完成。

当前 lifecycle 已持有 typed detached address-space closure、逐页 scrub receipt 消费与 recycle；正式 generation reclaim 在同一 owner 链调用真实 backing scrub。Entropy/Credential 已是 C4 production roots，原 C4 出口与 D90 审计也分别记录了其证据层级。这段陈述会误导后续实现者重建一条 secret 私有回收路径，或将已经完成的前置误当成新窗口。

## What Changes

仅同步该段当前证据陈述，引用 generic typed owner 链与原 C4 验收，保留 SystemSecret classification、隔离、exact scrub receipt 和无法回收时 quarantine 的规范要求。带日期历史 checkpoint 不修改。

本项 PROPOSED，尚未修改协议正文，不开放 C5 apply，也不宣称所有 ordinary/SMP/真实硬件回收已经验收。

## Capabilities

`skip_specs: true`；既有事实投影同步，不新增或改变需求、状态机、wire 与 authority。

## Impact

拟修改仅限 RandomInterface §9 结尾的一段当前证据。保持同节规范条款、generic D90/D130 路径与 secret lifecycle 不变；不勾选长期 RNG-1、PAGER-1 或 C5 tasks。

证据见[Entropy/RNG 逐项审计](../poc-to-target-cutover/reviews/20261003-entropy-rng.md) E19 和[已有 D90 审计](../poc-to-target-cutover/reviews/20261003-d90-completion.md)。
