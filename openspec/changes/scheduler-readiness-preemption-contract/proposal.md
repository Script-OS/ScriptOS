# Scheduler readiness preemption contract

## Why

[Thread 调度正文](../../../docs/architecture/kernel/process-thread-and-scheduling.md) §2.21.2 把当前 Thread 发起的调度点统一描述为 current-relative round-robin，并要求从完整 Ready 集合选下一项。[plan 临时 §389](../poc-to-target-cutover/plan.md)已记录用户在 2026-09-30 选择受限的 readiness preemption：非空 future-wake batch 切到该批最低槽，空批回当前 root。现行 `formal_runtime.rs:1306` 明确排除批外已有 Ready Thread，InvokeStart、外部中断、provider Reply/Receive 的尾部已接入。普通 Yield、D90 successor 和 idle 又分别采用自己的既有选择规则。正文未交代这个已选定例外，继续按其统一规则理解会误判当前实现或无意改变已经验收的启动行为。

## What Changes

同步正式 scheduler 的当前选择合同：区分普通 Yield、Running D90 的 current-relative 选择、idle 的最低合法 Ready、以及受限事件尾部的批内最低 waking slot；说明 empty/self-only batch、不在批内的既有 Ready、整批预检/提交与 exact lifecycle/VM gate。将“运行期抢占未完成”明确区分为已接入的事件就绪抢占和仍待实现的周期 timer/CPU quota 抢占。

Device/IRQ 审计确认同一规则的另一处投影：`faults-and-interrupts.md` §2.24.7.1 原称 active VU external trap 不强制抢占、只有后续 Yield/idle 才切换；`formal_handle_active_external_interrupt` 已在既有事件尾部使用同一预检/提交，本次已同步该段，不另建调度策略或重复提案。

保留长期公平性、CPU 计量与多 hart 的目标门。这不是重新选择策略，也不把 C4 的 bounded SYSTEM-root 行为推广为普通用户通用调度合同。本 change 仅同步现有合同，不改变实现。

## Capabilities

`skip_specs: true`。同步已有用户选择及当前实现事实，不新增调度实体、ABI、政策阈值或运行权限。

## Impact

已同步 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.21.2、§2.21.8 与 WAIT-1 当前状态，以及 `docs/architecture/kernel/faults-and-interrupts.md` §2.24.7.1 active external 调度段。继续保留异步中断 frame、terminal-only、Wait winner、kernel stack 数字、源码/ABI/phase/C5 apply 等既有边界。与 [wait 文档同步](../wait-contract-evidence-reconciliation/proposal.md)分工，不改其 exact winning-result 合同。证据见[本次同步证据](evidence.md)、[调度逐项审计](../poc-to-target-cutover/reviews/20261003-scheduler-time.md)与 [Device/IRQ 审计](../poc-to-target-cutover/reviews/20261003-device-irq-dma.md) D17。kernel stack 数字沿已有独立提案处理。
