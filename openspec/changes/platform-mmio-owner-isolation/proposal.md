# 设备 rounded MMIO 页准入覆盖 RAM 与全部资源 owner

## Why

审计 I16/I18 确认 P2：page-isolation 只比较 enabled UART/virtio 的向外取整页与其他节点的 MMIO ranges，没有比较 RAM/reserved/security owner。D121 要求 rounded 页不与另一 resource/security owner 相交。

真实 parser 接受位于第二 RAM range 内的 UART，也接受 exact UART bytes 与 RAM 分离但 rounded page 相交的输入。按 frames::init 及原 alloc/context 五项 legacy reservations 做 exact value projection 后，真实未修改 FrameLedger 仍可分配 a0000000 frame，与 UART a0001000..a0001100 相交并可归还。另一个 MMIO owner 同页的既有拒绝对照有效。

证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-platform-inventory.md)与其冻结输入/原始观察。此项 **PROPOSED，未实施**。

## What Changes

在 Discovered/device grant 的原准入边界统一证明 rounded 页的 owner 独占性，覆盖 RAM 和保留范围；冲突 structured MmioIsolationConflict 或保留 HiveBaseOwned 并使用已存在的窄路径。此修复不引入新 adapter。

## Capabilities

`skip_specs: true`。恢复已确认 D121 及现有 parser 的语义，不发明新的平台机制。

## Impact

限定 platform/device 原准入检查及回归；不调整 RAM quota、mapping ABI、driver 权限或另建 ownership 数据库。
