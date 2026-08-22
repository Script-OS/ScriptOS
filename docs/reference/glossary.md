# 术语表

> 状态：**种子版**（2026-08-21）。只收录跨章节高频核心术语；定义以权威章节为准，这里只做定位。

| 术语 | 一句话 | 权威位置 |
|---|---|---|
| Workspace | 统一执行/资源边界抽象；隔离级别（虚拟机级/沙盒级）是属性 | `architecture/workspace/lifecycle.md` §2.2 |
| AssemblyRevision | assembler 生成的不可变装配版本（Actions/PackageInstances/Bindings/CapabilityPolicy） | `architecture/foundations/authority-and-trust.md` §2.11.2 |
| PackageRevision / PackageInstance | 内容 hash 固定的不可变包版本 / 由 revision+绑定+realm 确定的实例 | `architecture/storage/immutable-package-store.md` §2.12.1 |
| Endpoint / EndpointHandle | 可路由 provider 对象 / 进程表内不可伪造的 generational handle | `architecture/kernel/ipc.md` §2.16.3 |
| Grant | `Grant(subject, resource/interface, rights, deadline, grantor, delegation)` 授权记录 | `architecture/system-model/capability-model.md` §2.4 |
| UserId / PrincipalRef | 跨 workspace 稳定且永不复用的用户身份 / `User(UserId)\|Group(GroupId)` typed 主体引用 | `architecture/system-services/identity-and-credentials.md` §2.25.2/8 |
| AuthenticatedSessionHandle | Credential Service 签发的 generational 本地认证会话；不是 bearer string | `architecture/system-services/identity-and-credentials.md` §2.25.4 |
| WorkspaceAdmissionHandle | Identity Service 对 exact UserId + WorkspaceGeneration + membership epoch 的进入/控制许可 | `architecture/system-services/identity-and-credentials.md` §2.25.4 |
| CallContext | 内核/网关盖章的不可变调用上下文（origin/current sender/委托链/计费） | `architecture/kernel/ipc.md` §2.16.6 |
| ResolutionRoot | 路径解析权来源（NamespaceRevision `/` 或 synthetic grant root） | `architecture/system-services/filesystem-and-namespace.md` §2.13.5 |
| MemoryObject / MappingRecord | 内存长期逻辑对象 / 映射描述（四层权威不能合并） | `architecture/system-services/memory-service.md` §2.19.1–2 |
| commitment（四态） | VirtualReserved/PreserveCommitted/Resident/ReloadableResident | `architecture/system-services/memory-service.md` §2.19.4 |
| StartCommit / StartPermit | 原子发布进程内部+地址空间+首线程的提交点 / 线性 Move-only 启动许可 | `architecture/execution/startup-and-exit.md` §2.18.3 |
| BootServiceSet | boot generation 签名内容：RootProcessSpec[] 与 root 监督契约 | `architecture/system-services/process-manager.md` §2.15.1 |
| BootMonotonic / ClockEpoch | machine-generation 单调时间 / 绑定时间值的 epoch | `architecture/kernel/process-thread-and-scheduling.md` §2.21.7 |
| FocusEpoch / SeatBinding | workspace 焦点唯一线性化 / 一次性 seat 绑定许可 | `architecture/workspace/sessions-and-switching.md` §2.22.6 |
| GVA / GPA / HPA | 进程虚址 / guest 物理址 / 宿主物理址 | `architecture/kernel/address-space-and-memory.md` §2.10 |
