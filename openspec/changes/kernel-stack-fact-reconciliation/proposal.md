# Kernel stack fact reconciliation

## Why

Native load recipe 和 plan §2 的当前范围段仍写 Thread/idle 256KiB、runtime 240KiB+16KiB。plan 已记录用户批准的 C4 512KiB/496KiB 裁决；当前 `c4-memory-import` 源码、正式门及本轮直接读取的正常正式 ELF anchors 也都是 stack=524288、IPC live-token=507904、non-IPC reserve=16384。旧当前段会把已批准预算误写成未完成迁移或超限。

## What Changes

立项校正 plan 当前预算描述；从 Native recipe 删除与 ELF GNU_STACK 几何无关的 kernel stack 数字副本，改为指向 runtime policy。区分 C3 非 C4 配置和当前 C4，以及 kernel Thread/idle 与 Native VU 栈。保留带日期旧 checkpoint。

本项只同步已批准并由当前实现/正式 ELF anchors 固定的事实，不改源码、容量、栈分配或 ELF；不把事实同步变成再次扩容，也不改变 C5 apply 状态。Native recipe、调度 §2.21.2 与 plan §2 当前预算句已完成正文同步。

## Capabilities

`skip_specs: true`。同步已批准并实现的事实，不产生新预算、接口或架构决策。

## Impact

已修改 `docs/interfaces/storage-formats/native-load-recipe-v1.0.md` 的 GNU_STACK 说明、`docs/architecture/kernel/process-thread-and-scheduling.md` §2.21.2 的当前 formal/dispatcher budget，以及 `openspec/changes/poc-to-target-cutover/plan.md` §2 的单句当前预算描述。plan 的其他并行未提交内容未纳入本项。完整基线证据见 [Native host 审计](../poc-to-target-cutover/reviews/20261003-native-load-path.md#5-当前-revision-与证据同步反例)和 [调度审计](../poc-to-target-cutover/reviews/20261003-scheduler-time.md)。本次文档核验见 [证据记录](evidence.md)。

2026-10-03 [调度审计](../poc-to-target-cutover/reviews/20261003-scheduler-time.md)核实 §2.21.2 的当前 formal 段和 dispatcher 描述无条件使用256/240KiB。本次按已批准 C3/C4 分档同步；带日期旧 checkpoint 保留，不全局替换。
