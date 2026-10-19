# kernel ABI

> 状态：当前 VU 规格候选为 [`native-abi-v25.1.md`](native-abi-v25.1.md)，Native major25 硬切首个 SYSTEM ordinary Native consumer 的 ProcessSelf+Namespace handoff、typed Namespace Read 与PM rev2两 Move；规范/实现候选均待验证。此前 [v24.0](native-abi-v24.0.md) 及更早版本只保留历史格式，不接受当前 decoder；
> [v23.0](native-abi-v23.0.md) 保留 Observe/Progress、原责任/已确认单元计数和有界 active ordinary 回收的历史登记；
> [v22.0](native-abi-v22.0.md) 保留逐物理槽 Discover 与无损 checked-next/target/known-full 的历史登记；
> [v21.0](native-abi-v21.0.md) 保留可信 PM 的 exact target Process capability 取得和本地 Close 历史登记；
> [v20.0](native-abi-v20.0.md) 保留 SystemMemory6 Prepared 交付、MemoryControl8 AS-owned backing 与本地 PM StartPermit/typed Commit 的历史登记；
> [v18.0](native-abi-v18.0.md) 保留 major18 的原五动作 creator 历史格式；
> [v17.1](native-abi-v17.1.md) 保留 sealed Source 内容读取的历史规格；继承 major16 的真实不可变 Source 引用；继承 major15 的机器批准 SYSTEM issuer 与 exact child 收窄；StartCommit Started/TargetFailed 观察和普通目标 ProcessSelf staging 继续沿用；
> ReceivedInvocationEnvelope v3 与 AuditRecord v2.1 独立版本化。v10 的匿名 ACK 与空 Virtual Release 继续沿用。
> SYSTEM 九根与 NORMAL 四根分工作区接线；启动验收记录在 OpenSpec 中，不以 wire 固定代替运行证据，不保留旧 major decoder。
> HiveBase 第一次进入 SoS kernel 的独立机器契约 =
> [`kernel-bootstrap-abi-v1.1.md`](kernel-bootstrap-abi-v1.1.md)。二者不是同一 revision domain，
> 不保留旧 VU ABI 或 QEMU loader 兼容路径。
> formal kernel运行期间的HiveBase-private resident operation wire =
> [`boot-resident-gateway-v1.1.md`](boot-resident-gateway-v1.1.md)，它复用`SBH1`但不是VU kernel ABI。
> 语义与边界由 [`architecture/kernel/faults-and-interrupts.md`](../../architecture/kernel/faults-and-interrupts.md) §2.24（D110）定义；
> Rust 侧可执行定义 = `crates/shared/src/kernel_abi.rs`。
> 版本命名统一遵循 [`../versioning.md`](../versioning.md)。

D131 的单条 InvocationTerminal 记录使用独立的
[`audit-record-v2.1.md`](audit-record-v2.1.md)；typed AuditStream 的寄存器、授权和等待契约沿 Native v13.0 继承条款。
