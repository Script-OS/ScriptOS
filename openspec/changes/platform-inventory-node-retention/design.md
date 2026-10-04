# 设计边界

拓扑 identity 与资源分类承担不同含义。复用原 node 表与 parser frame，表示纯拓扑关系时不伪造 MMIO range、PhysicalDevice 或 driver；所有 parent 引用必须可由同份事实追踪。是否需要调整 ResourceKind 的表示由原字段职责决定，不能为单个 fixture 新建表/服务。

对 IRQ-only 节点，先完整保存和校验 interrupt/parent，再使用既定 Unsupported/Failed admission；没有消费路径不等于没有资源。容量预算应包含实际需保留的 topology 和 IRQ facts，耗尽 structured error，不暗中扩大 ceiling 或继续截断。保留已有 translated exact windows、digest 与受支持设备接线。

实现沿用 `ResourceNode` 的 populated prefix：`Empty` 且 `id` 存在表示纯拓扑身份，数组尾部的 `EMPTY` 不参与清单；所有节点均受原 node 预算约束并进入 digest。`Frame` 原有的 inherited `effective_interrupt_parent` 在 IRQ 子节点形成 `InterruptProperty`，原引用校验先运行；enabled、无 reg、无已支持 kind 的 IRQ-only 节点随后以 `UnsupportedResource { node }` 拒绝。`ResourceKind` 不承担 ownership 分类，故不为此新增伪 MMIO 或 Device。

本 change 不代签 C5 apply、设备自描述/driver 或 all-hart schedulability；验证边界见[实施证据](evidence.md)。
