# 设备隔离

> 状态：**专题导航页**。设备完整权威契约见
> [`system-services/device-and-resource.md`](../system-services/device-and-resource.md)；其余交叉约束为：
> - 设备映射正式不变量（仅授权 driver/resource service 得 writable MMIO/块数据面/DMA；无 IOMMU 时不可信 workspace 禁止直接 DMA）→ [`system-model/capability-model.md`](../system-model/capability-model.md) §2.4
> - 设备数据面（IPC 控制面 + BufferHandle/ring；DMA buffer Pinned + IOMMU domain / bounce buffer）→ [`kernel/ipc.md`](../kernel/ipc.md) §2.16.9
> - 资源接口原则（DeviceHandle/映射 grant，非 `/dev` 文件）→ [`foundations/system-invariants.md`](../foundations/system-invariants.md) §2.14
> - 决策：D26/D72/D87；实施任务 DEV-1/2 见 [`openspec/changes/poc-to-target-cutover/plan.md`](../../../openspec/changes/poc-to-target-cutover/plan.md)
