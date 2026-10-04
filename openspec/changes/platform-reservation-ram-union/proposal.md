# 按 enabled RAM 联集校验 DTB 保留区

## Why

审计 I10 确认 P2：PlatformInventory::validate 要求每个 reservation 完整落在某一个 RAM tuple 中。D121 正式支持多 node/multi-range；当两段 RAM 连续时，一个合法保留区跨越它们的分界会被错误拒绝。

真实 parser 对 header memreserve 和 reserved-memory 两种来源均返回 ReservationOutsideRam；同一字节范围改由单一 RAM tuple 表达则成功。未修改的 FrameLedger::build 对相同两段相邻 RAM 与跨界保留区成功，两个 frame 均 reserved，不能分配。真正有 RAM hole 的对照仍被正确拒绝。

基线证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-platform-inventory.md)与其冻结输入/原始观察；修复及验证见[结果记录](evidence/results.md)。

## What Changes

候选 inventory 按全部 enabled RAM 的 checked 联集证明 reservation 覆盖，保留真正 hole、越界和溢出的拒绝。不要把相邻 tuple 边界当成不存在的 RAM。

## Capabilities

`skip_specs: true`。恢复已确认 D121 及现有 parser 的语义，不发明新的平台机制。

## Impact

限定候选 inventory 的覆盖判断及 host tests；不修改 FrameLedger owner、预算、热插拔或 workspace grant。
