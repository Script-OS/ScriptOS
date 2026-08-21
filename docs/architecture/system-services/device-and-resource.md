# 设备与资源服务

> 状态：**索引槽位（内容待建）**。设备/资源面权威内容分散于：
> - 资源接口原则（拒绝 universal resource-as-file）→ [`filesystem-and-namespace.md`](filesystem-and-namespace.md) §2.14
> - 设备数据面（IPC 控制面 + BufferHandle/ring 数据面、MMIO/DMA/IOMMU/bounce）→ [`kernel/ipc.md`](../kernel/ipc.md) §2.16.9
> - 设备映射不变量（writable MMIO/块数据面/DMA ownership）→ [`system-model/capability-model.md`](../system-model/capability-model.md) §2.4
> - 实施任务：DEV-1 / DEV-2 见 [`roadmap/plan.md`](../../roadmap/plan.md) P2 / P7

