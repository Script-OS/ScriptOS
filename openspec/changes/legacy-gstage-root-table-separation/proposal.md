# 旧 G-stage RAM 与 MMIO 根项使用各自的中间表

## Why

旧 `hivebase/src/mmu.rs` 为 RAM 的 root[2] 和 MMIO 的 root[0] 安装同一个中间表地址。两个根项的低级索引相同，因而 RAM/cache/ramdisk 在低 GPA 区出现额外别名，MMIO 又在 RAM 所在的 1GiB 窗口出现别名。例如 A 的 GPA `0x05000000` 也会指向 HPA `0x85000000`，GPA `0x90000000` 也会指向 MMIO `0x10000000`。两个叶索引没有覆盖彼此，仍不足以维持不同根窗口的映射边界。

该路径由保留的 A/B fixture 实际调用。正式 C4 使用独立 bootstrap/device G-stage 后端，本项不能据旧页表拓扑推断 C4 同样存在问题，也不能声称实际 guest 已访问这些别名。审计与原 PTE 观察见 [报告](../poc-to-target-cutover/reviews/20261004-legacy-gstage-topology.md)。

## What Changes

在原页表分组 owner 内，让不同 root 索引的 RAM 与 MMIO 使用独立中间表；同一 RAM root 窗口内的 kernel/cache/ramdisk 继续共享表。保持 A/B 的恒等与偏移映射、原权限、页表组回收及容量；新建和复用时清理所有实际使用的表。优先使用既有 32KiB 页表组的空余空间，不新增全局池或地址翻译权威。

本项已实施：RAM 与 MMIO root 项分别指向页表组内的两张中间表，见 [实施证据](evidence.md)。

## Capabilities

`skip_specs: true`。修正 D28/D44/D50/Task H 已有映射范围，不增加 ABI、设备服务、shadow page table 或正式 Device 路径。

## Impact

限于旧 `mmu.rs`、`alloc.rs` 页表组布局及 `lifecycle.rs` 等实际调用接缝。需核对 workspace 的 RAM map/unmap/grow/shrink 使用同一正确中间表，避免混入既有散帧前缀修复。保持正式 C4 与 C5/M1 工作独立；C7若通过可验证删除关闭旧路径，不为保留兼容而重造它。
