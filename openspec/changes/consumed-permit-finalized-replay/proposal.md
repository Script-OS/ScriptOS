# Finalized StartPermit 的幂等 Commit 重试

## Why

Current Native ABI 14 继承 v13.0 的 StartCommit 结果合同：Consumed permit 的 exact retry 返回原 StartFact 中的 epoch/sequence；permit 要等目标完成且 exact observation 关闭后才回收。当前 `StartCommitAuthority::start_commit_preflight` 对 `Consumed { target_finalized: true, .. }` 单独返回 `StalePermit`，尽管 D90 已将 permit 保留为仍打开的精确观察。这与现有幂等重试合同冲突。

现有测试已覆盖 target 完成后 permit 仍占用容量直到 exact Close，也有目标完成之前的 duplicate retry；缺少通过真实 typed D90 完成后、在 exact Close 之前重试原 Commit 的回归。外部测试候选为 UNRUN，不能当作已验证的失败或通过。

## What Changes

移除 finalized `Consumed` 的特殊拒绝，使仍被当前 holder 精确持有的 observation 沿既有 `AlreadyCommitted(fact)` 返回缓存 StartFact。保留 permit/table generation、exact Occupied observation、status 和 exact Close 校验；Close 后旧 generation 继续拒绝。

不改 wire、operation、ABI revision、permit 状态种类、预算或回收所有者。

## Capabilities

`skip_specs: true`。本修正落实 ABI 14 所继承的 v13 exact retry 与 exact-close 回收合同，没有增加新的规范要求；具体对照见 `specdelta.md`。

## Impact

只涉及 `crates/sos-kernel/src/lifecycle.rs` 的 StartCommit preflight 与既有 typed D90 lifecycle regression。不得并入 F1 ordinary target、MM Prepared、Native guest 启动或其他容量债务。

前序 [start-permit-terminal-observation-lifetime](../start-permit-terminal-observation-lifetime/design.md) 的观察保留仍适用；其当前 design 中仅 Move/Close 的表述另在本片对齐。原 20261005 evidence 的实际 StalePermit 结果保留为历史记录，不用改规范增加 finalized 例外。
