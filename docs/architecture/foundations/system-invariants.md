# 资源接口原则与系统不变量（原 §2.14）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.14 资源接口原则

VFS 只对持久字节、命名空间和经授权的文件视图具有权威性。拒绝把所有资源统一伪装成文件：

- 设备、MMIO、DMA、块数据面使用 DeviceHandle/映射 grant；
- 进程、workspace、package、网络和内存使用 typed services、cap handles 与 actions；
- 标准流、terminal session、shell control 和 workspace focus 使用 typed stream/session/control handles；`/dev/tty`、裸 UART 与临时文件不能成为原生控制接口；
- `/proc`、`/dev`、`/sys` 风格只读视图只是管理工具或 libOS 的可选投影，不能成为权限授予或对象所有权的权威；
- 文件路径及 symlink `TargetText` 不能替代 InterfaceId、OperationId、ActionHandle、SealedObjectHandle、DataGrant 或任何 typed capability。

共享磁盘/网络设备由 SYSTEM driver 服务多个 workspace。只有设备可以安全独占时，driver 才能运行在目标 workspace；没有 IOMMU 时，不可信 workspace 不能直接拥有 DMA。InterfaceId 分稳定/实验等级并带版本化契约，禁止全局 MMIO 扫描发现设备或让应用自行解释硬件寄存器。
