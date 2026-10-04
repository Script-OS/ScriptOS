# Wait 契约与当前证据同步

## Why

[process/thread/wait 正文](../../../docs/architecture/kernel/process-thread-and-scheduling.md) WAIT-1 仍把 PM/MM prepared wait 的最终 authority 重验、D90 Waiting 终结、production timer/idle 和 VU 接线统一写成当前缺失。当前受限 formal 路径、同文后续 exact-freeze 条款与 C4 原 D90/D130 验收已提供不同的实现事实；这些事实也不能反向证明通用 scheduler、普通 WaitMany 或 SMP 已完成。

同文 §2.21.4 第 7 步要求恢复 syscall 时重新 poll 全部 specs，返回当前 ReadySet；§2.21.2 的 exact terminal-result 交付和 [IPC whole-batch publication](../../../docs/architecture/kernel/ipc.md)却要求不可逆 effect 前固定未来 WaitResult，提交后精确消费并写 frame。当前 ABI 将 sequence/level 定义为同一次、可立即变化的竞态观察。这两种返回时点需要在权威正文消除冲突，不能用实现自行选择另一套语义。

## What Changes

立项限定文档修正：把 WAIT-1 的当前状态按已接入受限 formal、已有 host 机制和仍未闭合的通用路径区分；将恢复步骤与既有 exact winning-result/future-readiness 契约同步，保留 typed operation 重新检查当前 authority 的职责。

本项已按审计结论完成限定文档同步：权威正文区分受限 formal 接线与普通路径未闭合，并让 syscall 恢复交付既有 terminal winner。Rust、ABI 与 phase 均未修改。

## Capabilities

`skip_specs: true`；同步既有 authority 和证据，不新增公共机制、wire 或需求副本。

## Impact

本项修改 `process-thread-and-scheduling.md` 的 WAIT-1 当前实现段和 §2.21.4 第 7 步；IPC/ABI 作为交叉核对 authority。旧栈数字由[现有预算事实 change](../kernel-stack-fact-reconciliation/proposal.md)持有，本项未改动。Terminal 机制缺陷由[独立 change](../wait-terminal-snapshot-integrity/proposal.md)持有。证据见[本轮逐项审计](../poc-to-target-cutover/reviews/20261003-wait-core.md)及本 change 的 [evidence](evidence.md)。
