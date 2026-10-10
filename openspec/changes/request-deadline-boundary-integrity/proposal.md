# 请求 AbsoluteDeadline 等号边界统一

## Why

[原 LIFE-1 债务](../poc-to-target-cutover/plan.md)已在 2026-08-31 记录：WaitCore 以 `now >= deadline` 判定请求到期，部分 kernel-local request gate 却仅拒绝 `deadline < now`。本轮普通启动事务审计确认债务仍在；既有 `formal_route_launch_transaction_end_to_end` 在请求 deadline 与 now 均为 `(50,3)` 时成功 Prepare、Stage、Commit。相同 tick 的 Wait 则已经到期。

这是本次调用尝试的期限规则，与 grant/LaunchAuthority 的授权 ceiling 分开。过期请求应在读取 descriptor、暂存或推进 lifecycle 前拒绝，不能借此 abort 仍有效的 launch。

## What Changes

立项将有限请求的准入边界统一为同 epoch 且 `now < deadline`，核对 ordinary 与生产 MM/post-MM StartCommit 及其它同类 request gate，保留已有错误码、零效果拒绝和 typed terminal 顺序。不得只修 formal dispatcher，或全仓替换所有 deadline 比较。

本 change 已实施；原债务被限定为独立机械切片，不重开 C4，不启动 C5 apply。实现及验证范围见[证据](evidence/results.md)。

## Capabilities

`skip_specs: true`；Wait/启动架构与 Native ABI 已定义请求期限，沿用现有权威，不新增 deadline 对象、状态表、manager、ABI 或兼容路径。

## Impact

修改 kernel 中实际解释有限请求期限的 gate 与定向回归，范围以[本轮索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/start-transaction-evidence-inventory.md)的逐入口分类为起点。grant ceiling 在截止 tick 可用的既有语义、零 deadline 的 meta operation，以及把 deadline 字段用于 typed status 的 schema 均不在替换范围。证据和运行限制见[逐项审计](../poc-to-target-cutover/reviews/20261003-start-transaction.md)。
