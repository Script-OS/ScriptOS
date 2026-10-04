# 本机 VM 与每个 SoS 内核的本地控制权威（D132）

> 状态：2026-10-03 用户确认。正文见
> [权威作用域](../architecture/foundations/authority-and-trust.md#2113-本机-sos-实例的权威作用域d132)、
> [分层](../architecture/system-model/layer-model.md)、[内存](../architecture/system-services/memory-service.md)、
> [启动](../architecture/lifecycle/boot-and-initialization.md)及[IPC](../architecture/kernel/ipc.md#21611-跨-workspace跨机器与重放防护)。

## 决策

当前 workspace 按本机 VM/GuestOS 模型设计。每个 SoS 内核实例拥有自己的本地 PM、MM、Audit，
只管理该内核内的对象。HiveBase 统一持有物理帧、G-stage、VM 执行与全机资源/设备权威；
不承担 guest 内的进程、虚拟内存分配、文件或包策略。远程 workspace 不进入当前 M1 设计与实施范围。

SYSTEM control VM 与唯一 normal VM 是两个本机执行容器。SYSTEM 表达经可信引导建立的控制身份，
不表示全机只能有一个 MM/PM/Audit 进程。每个本地管理域内仍只有一个相关权威，禁止重叠的 registry
或对端控制根接管本地对象。D90、fault、Invocation/AuditStream 的机制事实由所在内核提交。

本机 normal VM 调用 SYSTEM Package/Identity/Credential 等既定服务仍须经过 D89 的可信边界，
由本机受保护 transport 重建目标侧引用与调用上下文。本地 handle/PID/VA 不越界成为权限。
这个本机边界不以前置实现网络发现、远程认证加密、分布式路由或远程重放协议为条件。

## 取代与保留

- 将“唯一 SYSTEM MM”和“同代唯一 Audit”的作用域明确为 exact SoS kernel/workspace generation。
  D131 的 kernel-local stream、单消费者、终止预留和 C5 durable gate 均继续成立。
- C3 七根/C4 十一根仍只描述 SYSTEM boot generation 的已确认集合，不是两 VM 共用的全机 roster。
  normal VM 必须另有经过验证的本地 BootServiceSet 与资源预算，不复用另一内核的运行期身份。
- D125 的唯一 normal workspace、D90/D114/D115 的 owner/handoff、D128 的认证与用户激活顺序保持。
- 本次没有确认 bootstrap assembler 与 normal runtime assembler 的交接、AssemblyHead writer 切换或
  跨 kernel 的普通 StartPrepare issuer。它们必须继续明确设计，不能从本地 PM/MM/Audit 自动推导。

## 理由与实施边界

把进程、fault 和审计对象留在所属内核的管理域，避免将本地机制改造成依赖远端控制服务的协议。
复用同一套 SoS 实现和启动机制，每个实例分别具备独立 VMID/G-stage、对象命名空间及资源账本。
同值的本地 ID 不构成同一个对象；跨 VM 观察必须附着可信 workspace/kernel generation。

本决策关闭拓扑作用域分歧，不代签 normal VM 的 bootstrap、gateway wire、root roster 或运行证据。
这些规格完成前，C5 生产 apply 继续关闭。全机单 PM/MM/Audit 远程管理多个内核不再作为本轮备选。
