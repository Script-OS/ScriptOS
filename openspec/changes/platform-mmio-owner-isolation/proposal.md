# 设备 rounded MMIO 页准入覆盖 RAM 与全部资源 owner

## Why

审计 I16/I18 确认 P2：page-isolation 只比较 enabled UART/virtio 的向外取整页与其他节点的 MMIO ranges，没有比较 RAM/reserved/security owner。D121 要求 rounded 页不与另一 resource/security owner 相交。

审计确认真实 parser 曾接受设备页覆盖 RAM/reserved owner，FrameLedger 本身只消费 RAM 和保留区，不识别 MMIO。修复后 parser 在发布 inventory 前结构化拒绝这些 rounded-page owner 冲突。

原问题证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-platform-inventory.md)及其冻结输入/原始观察。实现与验证边界见[验证记录](evidence/results.md)。此项已实施并验证。

## What Changes

在 Discovered/device grant 的原准入边界统一证明 rounded 页的 owner 独占性，覆盖 RAM 和保留范围；冲突 structured MmioIsolationConflict 或保留 HiveBaseOwned 并使用已存在的窄路径。此修复不引入新 adapter。

## Capabilities

`skip_specs: true`。恢复已确认 D121 及现有 parser 的语义，不发明新的平台机制。

## Impact

限定 platform/device 原准入检查及回归；不调整 RAM quota、mapping ABI、driver 权限或另建 ownership 数据库。
