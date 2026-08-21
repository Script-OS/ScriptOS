# `crates/virtio-blk` — virtio-blk 块设备驱动

对标 Asterinas 的 block 层，**不是** FS。`crates/fs` 不依赖本 crate。

## 当前 POC 约束（FS-BLK）

- **零 `.bss` / `.data`**：无 `static`。驱动状态由调用方放进 `service-blk` 的 2MiB W 块（`0x40404200` 状态、`0x40410000` 环）。
- QEMU 11 virt 机 **legacy**（Version=1）：GuestPageSize=4096、**QueueAlign=4**（写 0 则 avail/used 恒 NULL）、QueuePFN=`GPA>>12`。无 FEATURES_OK。
- 扫描 `0x10001000` 起 8 槽 × `0x1000`，`DeviceID==2`。**不硬编码槽号**。net 仍是 DeviceID=1 自扫描。
- QueuePFN 必须填 **GPA**（`W_GPA+0x10000`），禁止宿主物理地址。
- 每 I/O 三条描述符：`hdr(16B) + data(512B) + status(1B)`。轮询 used，无中断。
- `capacity` 只读 config+0 的 u64，不猜 64MiB。
- 驱动实现 IN 与 OUT；盘 1 写闸在 `service-blk`（FS-FAT-W 再开）。
- **B workspace 无 MMIO**。`service-pm` `normal_boot` 不填 W_GPA；VERIFY A 的 `j_scenario` 才 init。FS-FAT 不得让 B 扫 MMIO。
- 实测（2026-08-19）：blk 槽 6 = `0x10007000`；net 仍 `0x10008000`。

本节记录当前驱动事实，不定义目标设备安全边界。目标设备映射不变量和数据面由
`docs/architecture/security/device-isolation.md` 与
`docs/architecture/system-services/device-and-resource.md` 定义；
`docs/archive/fs-arch-2026-08-19.md` 只保留旧块层设计证据。
