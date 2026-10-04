# VU block 的 DMA 发布与 MMIO 通知顺序

## Why

当前 `DriverRuntime::publish_request` 在 descriptor/available entry 后执行 `fence(Ordering::Release)`，再写 `avail.idx`，随后直接调用 `notify_queue`。`virtio-mmio-core` 的通知只委托 `write32`；VU `MmioRegisters::write32` 只执行 volatile store，没有内存到 I/O 的硬件屏障。因此 idx 写入与 QueueNotify 之间缺少明确的设备可见顺序。

Device §2.1 把 fence 责任留在 HiveBase/Native 各自的 authority adapter；D124 的 split-ring 顺序要求分别处理 entry→idx 和 idx→notification。RISC-V 对普通内存写到设备寄存器写的顺序要求 `FENCE W,O` 或更强屏障，不能由 volatile 或仅覆盖 R/W 的 fence 替代。[RISC-V 官方说明](https://docs.riscv.org/reference/isa/v20260120/unpriv/mm-eplan.html)与 [VirtIO 1.2 §2.7.13](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)支持该判断。

本轮仅对简化 Rust 序列做 RV64 编译观察：`Release` 被降为 `fence rw,w`，idx 与 MMIO 两个 store 之间没有 fence。它不是完整 ScriptOS block ELF、guest 测试或真实乱序故障复现。生产路径的缺口由源码链确认；QEMU 启动验收及主机 mock 通过不能证明硬件发布顺序。

## What Changes

在既有 VU block authority adapter 内补足 admitted coherent-DMA profile 的发布到 MMIO 通知顺序，明确 volatile access 与硬件 I/O ordering 的职责。先保留 descriptor/entry→idx 的 release，再保证 idx→QueueNotify 覆盖内存写和 I/O 写。检查同一 MMIO adapter 的初始化、reset 与 interrupt-closure 访问，避免把不存在的硬件 ordering 写入 safety 注释。

本项已在 VU block MMIO adapter 实施；构建、反汇编、聚焦回归和真实 guest 设备观察见 [验收记录](evidence.md)。未改公共 ABI、预算、权威规格和原 cutover task，不开放 C5 apply。

## Capabilities

`skip_specs: true`。消费 [Device §2.1](../../../docs/architecture/system-services/device-and-resource.md)和 [D124](../../../docs/decisions/D124-modern-virtio-boot-block.md)既定顺序，不复制规格，不引入公共 fence framework、服务、handle、物理授权或兼容层。

## Impact

范围限定为 `crates/system-services/src/bin/block-driver.rs` 的 DMA/MMIO 边界及必要的定向验证。共享两个 authority-free core 继续不持有 DMA owner、queue epoch 或 capability；HiveBase 现有 `device_fence` 对照只用来理解边界，不据此改写其正常路径。

验收必须区分源码顺序、目标汇编与真实设备结果，不能用 source-string assert 或 QEMU 绿灯单独代签。Block 完成后的 Buffer 复核/RawStore provider status 疑点仍未证明正式可达，不混入本项。证据见 [逐项审计 B13](../poc-to-target-cutover/reviews/20261003-block-data-plane.md)及其原始记录。
