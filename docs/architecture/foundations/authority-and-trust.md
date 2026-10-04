# 运行时权威与服务职责（原 §2.11）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.11 运行时权威与服务职责

### 2.11.1 职责边界

| 组件 | 持有的权威 | 明确不持有 |
|---|---|---|
| HiveBase-H | HPA 帧、G 阶段映射、workspace 资源账本、设备/MMIO/DMA ownership、sealed object/map 机制；raw-slot SoS kernel/boot workspace的唯一物化与执行receipt | root/包版本求解、workspace namespace、应用启动策略；把kernel backing转交BootRootMaterializer |
| SoS 微内核 | 进程/地址空间/IPC/调度/中断机制，可信执行身份绑定；MM 尚未 Ready 时仅为已签Foundation/固定WorkspaceSeed运行一次性 `BootRootMaterializer` | 包、文件、装配、设备策略；MM Ready 后的 MemoryObject/layout 策略 |
| 每个 SoS 实例的 SYSTEM Memory Manager | 本 kernel typed boot handoff 提交后的 MemoryObject/MappingRecord、虚拟区间、commitment、VS fault 解析、匿名/文件 VM 页驻留与回收协调 | 另一 kernel 的对象、HPA 选择、G-stage PTE、VS PTE 写入、包/文件持久字节、进程生命周期策略；接管前伪造 Ready |
| SYSTEM Package Store | 包 hash/signature 校验、全局不可变对象池与索引、引用/GC、sealed cache | workspace 的版本选择、action alias、应用启动顺序 |
| SYSTEM Identity Service | 稳定 UserId、账户状态、workspace membership；后续 GroupId/group membership | 密码 verifier、WorkspaceId/资源账本、进程启动与用户数据 |
| SYSTEM Credential Service | credential verifier、验证 epoch/限速与 typed authentication session | 用户名/成员策略、workspace/进程创建、用户 data/safe |
| 每个 SoS 实例的 Audit | 本 kernel AuditStream 的唯一消费、已交付记录与持久策略 | 另一 kernel 的 source、PM 的生命周期权威、HiveBase 全机资源控制 |
| SYSTEM Terminal Provider | InteractiveSeat、TerminalSession、seat/controller/foreground binding、输入 profile、presentation/scrollback 与输入输出顺序 | workspace 调度权威、focus 最终提交、shell 选择、应用启动、包解析、物理设备/MMIO 所有权 |
| workspace assembler | AssemblyRevision、NamespaceRevision、依赖绑定、环境激活、装配/launch与reconciliation；D139下持久启动选择、RO配置交付和分支目录单writer | HPA分配、包对象校验、进程槽回收；可替换加载器所负责的上层蓝图编排权 |
| 默认系统服务加载器（D135） | 独立普通服务常驻；读取本代选定配置、组织上层服务启动、观察Ready/失败/退出、协调依赖停止与关机准备 | AssemblyHead写权、认证/准入业务权威、进程槽与资源回收、全机ShutdownCommitted/ResetCommit；从配置文字生成新权限 |
| IPC 管理服务 | 按 AssemblyRevision 建立/撤销 endpoint、接口 revision 协商、受控解析与可重建注册事实 | provider 选择、每次调用路由、业务 payload 中转、内核 handle 铸造 |
| 每个 SoS 实例的 PM | 本 kernel boot generation 的首个 VU 生命周期根；按不可变 BootServiceSet 维持 root processes；管理本地普通进程生命周期、结构化死亡事实，并保存已密封 ExecutionContext digest 与 CAP/lifecycle attachment 快照 | 另一 kernel 的进程、用户/凭据/成员权威、`/bin` 内容、版本选择、普通 provider restart policy、依赖撤出策略、NORMAL/VERIFY 场景策略 |
| 测试 harness | VERIFY 场景、断言、故障注入与回归驱动 | 生产服务分支与生产策略 |

这里的启动例外不是第二个常驻 MM。`BootRootMaterializer` 是 kernel-private、single-
generation、无 trap/IPC 公共入口的线性事务对象，只能为当前 authenticated
BootGeneration 中尚未发布的 `BootWired` roots 暂存 MemoryObject registry、layout registry
与 resident accounting。SYSTEM MM 已 StartCommit 但尚未 Ready 时，必须通过 exact typed
`BootMemoryHandoff` 一次导入这些状态；同一个不可失败提交点先发布 SYSTEM MM 的唯一所有权、
再永久退役 materializer，最后才发布 MM Ready。提交前失败由 boot rollback journal 逆序
撤销。SYSTEM MM 已 StartCommit 但首次 Ready 前报告一次初始化失败时，generation 保持
`StartedNotReady/MMInitializationPending`，materializer 与 Armed handoff 继续持有原有 owner/journal，
其余 root 的 permit 继续 pending；报告只更新有界的stage/status/digest诊断槽，不触发D90、handoff
`Failed`或整代清理。
同一 MM 可以在有界预算和退避下重试，暂时耗尽预算只停止主动重试。MM 真正死亡或 HiveBase 明确
放弃本代时才进入 terminal teardown；HiveBase 持有 generation teardown/restart authority，kernel
只执行 typed mechanism，materializer 只线性提供仍持有的 journal，不成为第二个跨 authority 协调者。
提交后 mapping/fault/D90 全部只认 SYSTEM MM。禁止用“kernel 留一份兜底”、MM
先 Ready 后补账、共享可写 registry 或双 dispatcher 制造双权威窗口。

该例外只针对每个本地kernel的已签Foundation和固定WorkspaceSeed，不为运行期新进程开放；seed执行晚于OSReady，分类与失败范围见[M1组成合同](../lifecycle/m1-runtime-composition.md#2-三个启动阶段与第一个assembler)。SoS kernel由HiveBase先从signed raw-slot kernel pair物化，并以独立
bootstrap ABI进入；kernel resident、G-stage root、stack与bootstrap page tables始终留在HiveBase
owner域。SoS只复核同一source并在terminal generation digest中绑定该kernel，不把它重新包装为
MemoryObject、ResidentPage或StartPermit。

按D135，workspace就绪蓝图最后启动可替换加载器；加载器读取系统存储的启动配置，组织上层
服务。有权限用户可以修改其蓝图，修改按D134于下一次启动生效。D139固定由本地assembler持久发布启动选择、交付exact配置RO视图与受限普通launch能力；默认加载器独立且常驻，使用受限且绑定本次版本的配置读取入口，不等待
完整用户VFS。assembler继续承担装配/launch，不再因旧文“启动编排”而独占上层流程。图的必需
目标全部达成才记录可用配置；M1默认图以登录服务节点接入D128 typed流程，不逐步编排秘密操作。

下面保留原联合启动与exec路径作为待迁移部署说明；其Package/Identity/Credential的先后位置
不能成为新阶段的基础闭包约束，目标阶段以[启动正文](../lifecycle/boot-and-initialization.md#启动阶段与蓝图边界d135)为准：

```text
immutable boot generation
  -> bootstrap creates PM from BootServiceSet
  -> PM starts exact bootstrap root processes
  -> persistent raw store validated
  -> Package Store + Identity/Credential state ready
  -> assembler activates AssemblyRevision
  -> assembler resolves ActionHandle / PackageInstance
  -> PM creates the already-authorized process
```

PM 可以拒绝非法的进程创建参数并报告死亡，也可以按 BootServiceSet 对固定 root role 执行有界重启；它不能自行扫描 FAT、VFS 或静态命令表选择镜像。BootServiceSet 的静态启动依赖不属于 workspace 装配图，不能被普通包或用户修改。assembler 也不能绕过 Package Store 把任意 workspace staging 内容变成可执行映射。

登录、workspace admission 与成员关系的唯一链路见
[`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md)
§2.25。PM 不创建默认用户、不读取 verifier；HiveBase 只机械消费一次性 workspace create
permit/receipts，不理解 owner 或 group 语义；assembler 只有拿到 exact
WorkspaceAdmissionHandle 后才能为该 UserId 派生 LaunchAuthority。

### 2.11.2 AssemblyRevision 与检视语义

一个生效装配版本至少包含：

```text
AssemblyRevision
├── Actions              alias -> PackageInstance + Entrypoint（当前执行轨；长期直接 RPC 见下）
├── PackageInstances     PackageRevision + resolved bindings + loader + realm policy
├── ContentBindings      consumer + DependencySlotId -> exact provider revision/export
├── ServiceBindings      consumer + InterfaceId -> provider instance
├── StateBindings        package instance -> safe state branch
├── CapabilityPolicy     initial grants + resource constraints
└── InteractiveProfile?  ShellAction + terminal/input/lifetime policy
```

`ContentBindings`是workspace中exact dependency graph的唯一选择权威；PackageRevision只声明
canonical requirements，不提前选择provider。PackageInstance identity由同一AssemblyRevision中的
resolved projection固定，ActionHandle只引用该结果，不复制第二份可独立漂移的binding决定。
满足同一requirements但选择不同provider时，consumer PackageRevision不变，PackageInstance、
AssemblyRevision、ActionHandle与任何binding-sensitive LoadPlan必须改变。

用户检视“当前 workspace 可用二进制”时，检视的是 assembler 对当前装配版本提供的只读视图，而不是遍历磁盘：

- **可直接执行项**：Actions，即 `/bin` 的有效内容；
- **已激活环境**：当前 AssemblyRevision 中的 package instances、content/service/state bindings；
- **保留版本**：workspace 因 rollback、snapshot 或其他 consumer 引用而保留、但未必可直接执行的 PackageRevisions；
- **已下载未激活对象**：只表示 staging/Package Store ready 状态，不自动成为当前环境。

assembler 的 inspect 操作可以向有 `WorkspaceInspect` 权限的管理工具展示 PackageId、revision hash、签名状态、依赖闭包、provider binding、保留原因和脱敏空间统计；它不能暴露全局 Package Store、其他 workspace 的引用或底层 raw store 路径。普通应用只看自身 `/app`、`/deps` 和获授权接口，不能枚举完整 workspace 装配图。

`/bin/<alias>` 是 action endpoint：lookup 返回绑定某个 AssemblyRevision 的 `ActionHandle`，exec 时 assembler 为目标进程构造其自身 namespace。它既不是二进制文件，也不是调用者 namespace 中指向 `/app` 的 symlink。新的 lookup 读取当前激活版本；已经签发的 handle 与已运行进程继续固定旧版本，避免检查/使用竞态和隐式热替换。

### 直接 RPC 命令（D71，长期目标，M1 后置）

Action 长期允许直接绑定已装配 provider 的 typed interface operation，不必为了把 RPC 暴露成
命令而创建包装二进制。选择 provider 仍属于 assembler，绑定随 AssemblyRevision 固定；action
alias、InterfaceId、OperationId 与 package dependency key 继续分开。命令 lookup 不重新按 PID
或运行期字符串寻找 provider，执行仍受调用者的 typed capability 与可信调用上下文约束，不能
借 provider 身份扩大权限。

上面的 PackageInstance + Entrypoint 描述当前进程启动轨，不是长期 Action 目标的封闭全集。
直接 RPC action 的参数/结果编码、stdio、deadline/cancel、completion、授权传递与更新失效契约
尚需独立设计和可测试规格。M1 不要求该执行形态；不得仅凭已有 cap_invoke 或 typed operation
宣称直接 RPC 命令已经实现，也不为此预造新的 HandleType 或通用 dispatcher。

### 2.11.3 本机 SoS 实例的权威作用域（D132）

当前 workspace 按本机 VM/GuestOS 模型运行。每个 SoS 内核实例各有本地 PM/MM/Audit，
只管理本内核的 Process、AddressSpace、MemoryObject、Invocation/AuditStream 等对象。
本章“唯一 SYSTEM MM”“唯一 Audit”均在该实例及其 generation 内成立；SYSTEM 是可信控制身份，
并不要求所有本地控制根与机器级 Package/Identity/Credential 服务共处一个 VM。

HiveBase 统一持有物理帧、G-stage、VM 执行调度和全机资源/设备账本。每个 MM 仅通过本 VM 的
typed resource authority 获取 backing，由其所在内核执行 VS 映射与 fault 机制；PM/D90 不管理
另一内核的进程，Audit 不消费另一内核的 source。各本地 ID 只有在可信 workspace/kernel generation
限定下才可作跨边界关联，不能因数值相同混淆对象。

SYSTEM control VM 与一个 normal VM 使用独立的本地根、对象空间和预算。本地 fault 与 D90 的
机制收尾不得依赖另一 VM 的 PM/MM。需要机器级服务的调用经D139选定的两侧kernel局部引用与
HiveBase绑定的有界Wired传输，不新增gateway daemon；远程 workspace、
网络 transport 和分布式控制不属于当前 M1。各 owner 以原机制执行拒绝、D90 和整代故障处理，
另一 VM 不能在失败后无协议接管其 registry。

本地控制权威确认不隐含assembler的跨kernel权限交接。D128继续规定用户激活顺序；
D139已固定每VM终身单assembler，持本地AssemblyHead唯一writer及普通launch authority，
以真实exact admission密封User启动，不进行bootstrap/runtime双assembler热交接。
B/F切片仍须交付该合同的wire、资源账和consumer。[D132](../../decisions/D132-local-sos-authority.md)
保留原确认范围，当前工程组成见[D139](../../decisions/D139-m1-runtime-composition.md)。
