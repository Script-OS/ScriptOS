# MM 四态账本候选合计的溢出拒绝

## Why

`mm_core::CommitmentLedger::transition` 对各分账执行 checked 加减，却在验证候选总额时调用带 `expect` 的已提交状态观察器。候选 `PreserveCommitted + Resident` 或 `Resident + ReloadableResident` 合计溢出时，会先 panic，无法返回已有 `OverCommitted` 错误。

公开 API 在整页对齐 ceiling 下可构造该状态，无需改私有字段或申请真实 backing。两种边界在 debug/release 均观察到 panic；原账本和 region 未发布。该模型尚未接入生产 trap/IPC，当前 Native MM 使用另一套 registry/journal，本项不声称存在当前启动崩溃或用户可达故障。

## What Changes

立项将未验证候选的两个合计纳入原 checked 预检，溢出或超过 ceiling 返回 `OverCommitted`，保留账本/region/线性 token 的失败原子性。已提交状态的观察器仍只观察已证明不变量的账本；不缩小可表达额度、不引入新账本或新 authority。

状态 **IMPLEMENTED；本 change 的限定实现与验证已完成**。背景审计见 [MM 四态与栈增长逐项审计](../poc-to-target-cutover/reviews/20261003-mm-core.md)，实施证据见 [验证记录](evidence/results.md)。

## Capabilities

`skip_specs: true`：修正现有内部数值拒绝契约，不新增 capability、wire 或 Native ABI；现有 commitment/失败原子性规范已覆盖目标行为。

## Impact

拟限改 `crates/system-services/src/mm_core.rs` 的候选账本预检及该模块边界回归。保留 Preserve 与 resident 独立 ceiling、reloadable 不占 Preserve、整页范围和四态转换表。MM runtime registry、HS、栈安装、C4 工件/预算与 C5 apply 不由本项改变；完整生产接线和模型去重债务独立处理。
