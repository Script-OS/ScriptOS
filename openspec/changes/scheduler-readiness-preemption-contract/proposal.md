# Scheduler readiness preemption contract

## Why

[Thread 调度正文](../../../docs/architecture/kernel/process-thread-and-scheduling.md) §2.21.2 把当前 Thread 发起的调度点统一描述为 current-relative round-robin，并要求从完整 Ready 集合选下一项。[plan 临时 §389](../poc-to-target-cutover/plan.md)已记录用户在 2026-09-30 选择受限的 readiness preemption：非空 future-wake batch 切到该批最低槽，空批回当前 root。现行 `formal_runtime.rs:1306` 明确排除批外已有 Ready Thread，InvokeStart、外部中断、provider Reply/Receive 的尾部已接入。普通 Yield、D90 successor 和 idle 又分别采用自己的既有选择规则。正文未交代这个已选定例外，继续按其统一规则理解会误判当前实现或无意改变已经验收的启动行为。

## What Changes

只立项同步正式 scheduler 的当前选择合同：区分普通 Yield、Running D90 的 current-relative 选择、idle 的最低合法 Ready、以及受限事件尾部的批内最低 waking slot；说明 empty/self-only batch、不在批内的既有 Ready、整批预检/提交与 exact lifecycle/VM gate。将“运行期抢占未完成”明确区分为已接入的事件就绪抢占和仍待实现的周期 timer/CPU quota 抢占。

保留长期公平性、CPU 计量与多 hart 的目标门。这不是重新选择策略，也不把 C4 的 bounded SYSTEM-root 行为推广为普通用户通用调度合同。当前只交付 PROPOSED 提案，正文和实现均未修改。

## Capabilities

`skip_specs: true`。同步已有用户选择及当前实现事实，不新增调度实体、ABI、政策阈值或运行权限。

## Impact

拟修改 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.21.2 的当前切片描述，并限定核对 §2.21.8 和 WAIT-1 相关当前状态文字；与 [wait 文档同步](../wait-contract-evidence-reconciliation/proposal.md)分工，不改其 exact winning-result 合同。证据见 [本轮逐项审计](../poc-to-target-cutover/reviews/20261003-scheduler-time.md)。kernel stack 数字沿已有独立提案处理。本项不修改源码、任务完成状态或 C5 apply。
