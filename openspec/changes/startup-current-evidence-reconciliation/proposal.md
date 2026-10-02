# 启动正文当前 entry 与 production 证据同步

## Why

[startup-and-exit](../../../docs/architecture/execution/startup-and-exit.md) 当前 entry 段仍写 Startup ABI revision 1；shared codec、Native ABI 与实际 publication 已要求 2。同文 LIFE-1 无日期切片标题仍称生产输入待 C3/C7，随后把 production D90 coordinator/scheduler rendezvous 写为未接线。`proc.rs` 的 publication 注释也整体沿用 BootGeneration/MM 输入缺失的现在时。

原 C4 出口已验证受限十一根启动与整代 D90/D130，这不能证明普通 assembler/User 启动或 generic bulk provider death 全部完成。旧注释和正文需要拆清当前证据范围，不能继续把两者统写为缺失或完成。

## What Changes

立项同步启动 entry 的 Startup ABI2，并将 LIFE-1 当前说明与 production publication 注释分为机制、受限 C3/C4 实际运行、普通启动剩余门。保留 exact 初始寄存器、StartFact、D90 和授权规则。

本 change 为 PROPOSED；当前只交付审计，正文和源码注释均未修改。登录、shell、普通 `/app`/`/deps` 与 C5 apply 状态保持原门。

## Capabilities

`skip_specs: true`；现有 entry 契约和证据同步，不增加 runtime 语义、producer、权限、预算或 ABI。

## Impact

拟修改 `startup-and-exit.md` 的 entry revision 与无日期 LIFE-1 当前证据段，以及 `proc.rs` 相应 production 输入注释；不改函数行为，不重写历史 checkpoint。MappingSet domain 冲突由[独立提案](../layout-digest-contract-reconciliation/proposal.md)持有。范围和边界见[逐项审计](../poc-to-target-cutover/reviews/20261003-start-transaction.md)及[原 C4 出口](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。
