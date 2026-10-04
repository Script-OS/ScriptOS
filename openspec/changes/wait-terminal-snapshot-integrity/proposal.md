# WaitSource Terminal snapshot 完整性

## Why

[统一 wait 架构 §2.21.3](../../../docs/architecture/kernel/process-thread-and-scheduling.md)已保留 `ReadinessSeq=u64::MAX` 作为 source generation 唯一的 typed Terminal snapshot；普通发布只能产生 `1..MAX-1`，Terminal 重试必须观察原 sequence/level，销毁前须证明该 snapshot 与 registration detach。

当前 `WaitCore::publish_readiness`、普通发布 preflight、wait-event batch 预演及 prepared-freeze 后重验只检查溢出或当前 MAX，仍允许普通 `MAX-1 -> MAX`，占用 Terminal 序号。另一个独立入口 `consume_readiness_exact` 允许 ordinary exact ACK 把合法 `(MAX, TerminalLevel)` 清为 `(MAX, 0)`，使原终态重试和关闭证明失败，并允许携带 expected MAX 的后续等待进入 Waiting。两处均已在隔离 host fixture 中复现。

这是既有机制契约的边界缺陷，不是已确认的用户可达越权。第一处使用测试内部 source seed；第二处使用真实 Terminal 发布入口，但没有证明公开 Device ACK 可穿过其 Armed/pending-claim gate 到达 Terminal。当前 C4 验收没有因此变成失败。

## What Changes

统一普通 publication 的序号耗尽边界，并禁止 ordinary level consumption 改写 Terminal snapshot。复用现有 source state、预演 token 和 typed Terminal 生命周期；不增加 source 状态表、manager、ABI 或兼容路径。

主线 Rust 已完成修复，定向 host 回归及 formal kernel 目标构建通过；执行记录见 [evidence/results.md](evidence/results.md)。权威正文与 C5 apply 状态未修改。

## Capabilities

`skip_specs: true`；现有架构已经定义需求，修正实现与它的回归证据，不再复制规格权威。

## Impact

修改 `crates/sos-kernel/src/wait.rs` 的普通 publish/preflight、event preview/revalidation 与 exact ACK 边界，以及相应定向测试。Endpoint、Device、AuditStream 的 typed authority 只做调用影响核对；若发现另一项独立缺陷，另立项。实测、输入和适用限制见[逐项审计](../poc-to-target-cutover/reviews/20261003-wait-core.md)。WAIT-1 文档冲突由[独立 change](../wait-contract-evidence-reconciliation/proposal.md)持有。
