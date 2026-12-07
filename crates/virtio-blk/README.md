# `crates/virtio-blk` —— 零静态状态 `virtio-blk` 驱动

本 crate 实现面向 QEMU `virt` 平台的 `virtio-mmio`（Legacy Version 1，`DeviceID = 2`）扇区级块设备驱动，供用户态 `service-blk` 调用。

## 实现要点

- **零 `.bss` / `.data`**：crate 内不包含任何可变 `static` 变量；驱动状态 `VirtioBlk` 与环形描述符队列全部存放在调用方显式传入的可写共享内存块中，满足共享只读包缓存（`R|X`）直接运行服务的约束。
- **设备归属**。A 的 FAT 和 Lore CAS 使用 MMIO 总线 3、4，B 使用 5、6。每个设备拥有独立队列，驱动从设备配置区读取扇区数。
- **三描述符链扇区传输**：每次读写通过 `16B 请求头 + 512B 数据跳板页 + 1B 状态字节` 三段描述符链完成，采用有界轮询与显式内存屏障（`fence`）同步。
- **DMA 地址**。service-blk 从 Workspace 身份确定物理映射偏移，按设备可见地址建立队列。used 环从第二个 4 KiB 页开始，设备完成请求后复用描述符。

## 宿主端测试

```bash
cargo test -p virtio-blk
```
