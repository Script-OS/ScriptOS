# 设计边界

拓扑 identity 与资源分类承担不同含义。复用原 node 表与 parser frame，表示纯拓扑关系时不伪造 MMIO range、PhysicalDevice 或 driver；所有 parent 引用必须可由同份事实追踪。是否需要调整 ResourceKind 的表示由原字段职责决定，不能为单个 fixture 新建表/服务。

对 IRQ-only 节点，先完整保存和校验 interrupt/parent，再使用既定 Unsupported/Failed admission；没有消费路径不等于没有资源。容量预算应包含实际需保留的 topology 和 IRQ facts，耗尽 structured error，不暗中扩大 ceiling 或继续截断。保留已有 translated exact windows、digest 与受支持设备接线。

实现前按当前周边代码再次复核；本审计只交付设计和 tasks，不改 OS 实现，也不开放 C5 apply。
