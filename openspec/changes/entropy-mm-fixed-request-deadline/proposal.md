## Why

原 `retry_root_request` 要求 caller 为同一逻辑请求保留同一 runtime deadline。Entropy 的 `call_mm_until_terminal` 虽复用同一 MM request，却在每次重试中重新读取 Clock 并计算 `now + ENTROPY_SOURCE_BATCH_DEADLINE_TICKS`，违反该契约。

这是独立的调用边界修复。源码问题不能证明它导致了某次 Guest 重启失败。

## What Changes

在第一次 attempt 前取得一次 checked absolute deadline，全部 attempt 捕获这个值。保留原 request identity、四次上限、三次间隔 Yield、错误分类与 Invocation 的 cancel/reap/close 语义。没有新的 helper、请求字段或预算。

## Capabilities

`skip_specs: true`。对齐现有 runtime caller 契约，不增加能力或 ABI。唯一相关规则仍由 `retry_root_request` 与原 Entropy source-window contract 持有。

## Impact

只修改 Entropy bootstrap MM caller。有限验收覆盖完整源码差分、既有 retry 控制、实际 Native Entropy linked artifact 和原入口/栈深门。完整 Guest、首次 seed、无熵本地内存、首批 reply loss 与 C5/M1 分别沿原任务验收。
