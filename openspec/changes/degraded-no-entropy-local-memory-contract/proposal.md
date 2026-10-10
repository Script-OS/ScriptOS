## Why

架构正文 `docs/architecture/kernel/time-and-entropy.md` §2.23.4 承诺 DegradedNoEntropy 下内存、VFS、shell 与本地进程继续可用。现有 anonymous view Reserve preflight 在 owner/layout 检查后因 fault key 未arm返回 WouldBlock，而 key 只在 CryptoReady 后安装。熵源永久不可用时，两条契约不能同时成立。

## What Changes

独立审计 BootWired anonymous memory 与 FaultReply key 的关系，依据已有无熵降级目标，明确确定性本地内存准入、失败、publication及cleanup的最小实现。保留 owner/generation、ledger、layout、quota、RW/NX、原 transaction不变量。需要安全熵的服务和 secure fault operation 继续使用原 CryptoReady/key authority。

本 change 闭合非认证事务门与显式CommitResident的resident/PTE发布；实际接受范围由原测试与独立Guest证据确定。不得产生替代随机key、伪造CryptoReady或绕过权限，也不把Pending Yield作为永久无熵契约的解决方案。

## Capabilities

`skip_specs: true`。唯一架构权威由既有 kernel 章节与 ADR 持有；本 change 不复制能力规格。

## Impact

预计涉及 `crates/sos-kernel/src/fault.rs` 原anonymous preflight及其 transaction消费路径、定向测试和架构契约说明。以第一项完整审计确定精确范围；不因当前函数边界推定可以只删除一个key检查。与 `native-memory-pending-yield`、C5 application 2.1h及normal workspace seed任务分别验收。
