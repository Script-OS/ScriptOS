# StartPermit 终态观察的关闭寿命

## Why

Native ABI 允许 Commit/Abort 后继续持有、Move 或 Close 原 StartPermit observation。目标 Process 的 final release 目前调用 `recycle_permits_of`，直接推进许可槽 generation；协调者的原观察句柄可以仍占据 HandleTable，但 lifecycle-aware Close 和 D90 child-permit 闭包都要求旧许可槽仍可解析。

隔离主机观察走过原 ordinary StartCommit、typed D90 freeze、D130 detach、6 页 scrub 及 typed published final release，取得实际 kernel CompletionRecord。原观察仍在 source table；ACK 前后 Close 均返回 `StalePermit`，表快照不变。它不是伪造 completion 的槽位夹具，但使用 host publication、trusted backing/scrub fixture，没有经过真实普通 PM、production trap 或 BootGenerationLedger，不证明当前 C4 启动失败。

## What Changes

分清原许可的启动权终结、目标资源回收和观察释放。在原有界 lifecycle/HandleTable 状态中保留完成 exact terminal observation close 所需的事实，不能因目标 finalization 提前让合法观察不可关闭。原启动权不复活，预算与资源只释放一次，generation 复用不授权旧观察。

现已在原 permit arena 内完成，见[实施证据](evidence/20261005-terminal-observation-fix.md)。原[14 项审计](../poc-to-target-cutover/reviews/20261003-d90-completion.md)及其错误现状观察作为修复前记录保留。

## Capabilities

`skip_specs: true`：落实已有 Native ABI 的终态观察与 D90 闭包契约，不增加公共 handle、服务、无界 tombstone、兼容分支或另一份死亡日志。

## Impact

改动限于原 StartPermit terminal/observation 回收状态、typed Close、协调者 D90 闭包和必要回归。Move、reservation/escrow、BootRoot 线性观察与容量/栈预算沿原合同核对；不忽略所有 stale，不增加通用 Close 旁路。

普通 PM DeathJournal/ACK 接线已属于 C5 Native launch；本项不重复建立该项目，不打开 C5 apply，也不扩张至普通应用装配、持久 Audit 或动态 DMA。
