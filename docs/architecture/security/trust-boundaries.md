# 信任边界

> 状态：**专题导航页**。本页不复制系统语义；边界与职责定义以各权威章节为准。

| 边界 | 权威位置 |
|---|---|
| VU ↔ VS 陷入面（唯一逻辑入口） | [`kernel/faults-and-interrupts.md`](../kernel/faults-and-interrupts.md) §2.24 |
| 进程间 IPC（不可伪造 handle + CallContext） | [`kernel/ipc.md`](../kernel/ipc.md) §2.16 |
| 普通 workspace ↔ SYSTEM 控制域 | [`system-model/capability-model.md`](../system-model/capability-model.md) §2.4；[`storage/immutable-package-store.md`](../storage/immutable-package-store.md) §2.12.3 |
| 跨 workspace / 跨机器 gateway | [`kernel/ipc.md`](../kernel/ipc.md) §2.16.11 |
| HiveBase / SoS 内核 / SYSTEM MM 三层 | [`kernel/address-space-and-memory.md`](../kernel/address-space-and-memory.md) §2.10；[`system-services/memory-service.md`](../system-services/memory-service.md) §2.19.2 |
| boot handoff 与 root 监督 | [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.1；[`lifecycle/boot-and-initialization.md`](../lifecycle/boot-and-initialization.md) §2.13.1 |
| 包下载 → promote → 装配 | [`storage/immutable-package-store.md`](../storage/immutable-package-store.md) §2.12.2 |
| Login client ↔ Credential ↔ Identity ↔ assembler | [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.1/3–4 |
| UserId/成员策略 ↔ HiveBase workspace 资源生命周期 | [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.5–6 |
