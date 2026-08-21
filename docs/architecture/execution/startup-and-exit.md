# 进程退出事务与 exec 启动事务（原 §2.17、§2.18.3–4）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.17 进程退出与资源注销事务

进程退出不是一个“释放当前进程槽”的单点 syscall。ScriptOS 把页表机制、内存分配策略、HPA/G 阶段账本和外部资源所有权拆在 SoS 内核、MM、HiveBase 和各资源 provider 中，因此退出本质上是一个由 PM 协调的跨资源域事务。

这里需要同时保留两个看起来容易冲突的结论：

- 进程退出不需要 PM 做“是否允许退出”的策略审批；PM 只能拒绝伪造、越权或与当前状态不符的请求，不能要求普通进程继续运行。
- 进程不能绕过 PM 直接完成全部销毁；PM 是资源注销事务的唯一协调者，内核只做停止执行、映射机制和最终销毁。

服务的优雅停止是另一个上层协议：assembler 或持有相应 ProcessHandle rights 的控制者先调用 `RequestStop(deadline)`，provider 停止接收新工作、排空必要事务并保存状态，然后由进程自身申明退出。一旦退出申明提交，该进程就不再获得用户态执行机会，不能把“退出后再做清理”当成可依赖路径。

### 2.17.1 状态机与提交点

```text
Draft
  -> Prepared          # executable/namespace/grants/mappings sealed
  -> Live              # kernel StartCommit，首线程可以进入 Ready
  -> ExitPending       # kernel freeze commit
  -> Reclaiming        # PM resource-reclaim transaction
  -> Finalizing        # reclaim receipts complete
  -> Completed         # kernel finalization + completion fact
```

`Draft -> Prepared -> Live` 的启动事务由 `docs/architecture/execution/native-elf.md` §2.18 定义；D90 的退出事务从 `Live -> ExitPending` 开始。`Live` 只表示进程实例已经提交且尚未进入退出事务，不表示某个线程正在 CPU 上运行。`Running`、`Ready` 和 `Blocked` 只属于线程调度状态，不能再作为进程生命周期状态。

一次退出事务由 `(ProcessId, ExitOperationId)` 唯一标识，并绑定当时的 ExecutionContext、HandleTable epoch 与 lifecycle attachment snapshot。该 snapshot 只用于回收/审计，不能重新授权。`ProcessId` 本身就是包含 workspace/boot generation 和内部进程槽 generation 的不透明实例身份，绝不等于可复用的裸 slot 整数。不允许调用方在 payload 里自填身份作为权威。状态只能单向前进，所有跨服务命令都必须以 ExitOperationId 幂等；重复声明、重复回收或重复最终提交只能返回已有状态/结果，不能再释放一次资源。

1. **freeze commit**：进程调用内核介导的 `process_exit_declare(status)`。内核从当前执行上下文取得真实 ProcessId，原子停止该进程全部线程，固定 status/cause/时间/当时 grant snapshot，然后通过 D86 的内核保留生命周期通路向 PM 投递不可伪造的 `TerminationFact`。在该提交点之前，禁止回收任何会影响进程继续执行的资源。
2. **reclaim commit**：PM 把进程置为 `Reclaiming`，根据该进程的资源所有者集合执行注销。每个参与者以同一 ExitOperationId 返回结构化 reclaim receipt；PM 在必要 receipt 齐全前不得宣告完成。
3. **finalize commit**：PM 持回收结果请求内核最终销毁。内核再次校验进程仍是同一 ProcessId/ExitOperationId 的不可运行实例，销毁 VS 页表根、线程、调度上下文、内核 IPC 队列和进程槽机制状态，产生 `FinalizedFact`。进程槽在此提交点之前禁止复用；之后即使复用 slot，也必须使用新 generation 的 ProcessId，旧事务重试只能命中旧 tombstone/最终结果，不能命中新进程。
4. **completion publication**：PM 把 TerminationFact、reclaim outcome 和 FinalizedFact 合并记入 ProcessSnapshot/DeathJournal，发布最终 `CompletionRecord`。assembler 消费该事实执行 provider withdraw/rebind/restart，但不参与页、帧或进程槽释放。

`TerminationFact` 与 `CompletionRecord` 不是两个可竞争的死亡权威：前者是内核对“已不再执行”的不可变事实，后者是 PM 对“资源注销和机制销毁已完成”的聚合结果。外部 wait 语义后续必须明确等待哪个阶段，不能再用单 watcher PID 暗示两者等价。

### 2.17.2 事务原子性与并发边界

这个事务不是可以将已释放的页、DMA lease 和 endpoint 全部倒放回去的全局 rollback transaction，而是一个只能前进的 monotonic teardown transaction。这里的“原子”指明确提交点之间不暴露非法状态：

- freeze commit 前进程处于 Live，任何可影响它执行的资源都不得被回收；freeze commit 后进程永不恢复为 Live。
- 已成功回收的资源不在失败时回滚；事务留在 ReclaimPending，对未完步骤幂等前进。
- 必要 reclaim receipt 不全时不得 finalize；finalize 失败或回复丢失时，用同一 ExitOperationId 重试并取回同一 FinalizedFact。
- CompletionRecord 只能引用已提交的 TerminationFact/reclaim receipts/FinalizedFact，不能由 PM 根据“大概已清理”自行合成成功。

资源创建与退出并发是最容易漏回收的窗口。所有 process-scoped 资源都必须使用已有 typed handle/映射机制在进程生命周期表中安装一条 attachment，至少绑定 resource domain/reclaim endpoint、owner/scope、ProcessId 和 lifecycle epoch。内核只保存完成注销所需的机制元数据，不理解资源内容或回收策略。无法用普通 typed handle/映射表达的 process-scoped 对象，也必须通过同一内核机制安装 lifecycle attachment；禁止存在只记在 provider 私有表中、退出时无法枚举的孤立资源。

provider 可以先准备尚未发布的局部对象，但只有在内核中安装 handle/attachment 成功后才能把它交给进程。attachment install 与 freeze 使用同一 ProcessId/lifecycle epoch 线性化门：如果 install 先提交，它必须出现在退出的 attachment snapshot 中；如果 freeze 先提交，install 返回 `ProcessExiting`，provider 撤销尚未发布的局部效果。禁止先向进程返回资源、稍后再异步登记 cleanup participant。

freeze commit 会关闭 lifecycle epoch 的新 attachment 提交门，并固定一份只读 attachment snapshot 供 PM 编排注销。安装临界区必须有界且不执行 provider 业务代码；因此 freeze 只需与短小的机制提交线性化，不必持锁等待任意用户态资源创建。

assembler 可以在 TerminationFact 后立即规划 withdraw/restart，但新 provider 只能在旧 endpoint epoch 已关闭后对外发布；如果 StateBinding、DeviceLease 或其他对象要求单写权威，新实例必须等待对应旧 lease 的 reclaim receipt，不能仅凭“旧进程已停止”就形成两个写入权威。

### 2.17.3 分层资源权威

| 层/服务 | 退出事务中持有的权威 | 明确不做 |
|---|---|---|
| PM | 进程生命周期状态、ExitOperationId、资源注销协调、receipt 集合、CompletionRecord | 不修改 MM bitmap/页策略，不直接编辑页表，不选择 restart/provider 策略 |
| SoS 微内核 | 原子停止线程、可信 TerminationFact、handle/mapping lifecycle attachment 线性化、GVA→GPA 映射机制、最终销毁 | 不决定回收/换出策略，不解析资源内容、包或 provider 依赖 |
| MM | 进程区块/页对象/映射账本、回收序与保留/丢弃策略 | 不直接修改 satp PTE，不自行销毁进程身份 |
| HiveBase-H | HPA 帧、G 阶段映射、workspace 物理内存/容量账本 | 不理解进程包、argv、endpoint 或应用退出策略 |
| IPC/driver/FS/其他 provider | 各自 endpoint、buffer、DMA pin/IOMMU domain、lease 和会话引用账本 | 不接受普通进程伪造的“代他人回收”请求 |
| assembler | 基于 AssemblyRevision 处理依赖撤出、重绑定和重启策略 | 不是资源回收协调者，不释放进程页或内核对象 |

PM 必须能在不广播扫描全部服务的前提下找到该进程的生命周期资源所有者。MM/IPC 等必需 attachment 在进程创建提交时安装，动态资源在 handle/映射发布时安装。freeze 后 PM 从只读 attachment snapshot 得到有界 resource domain/reclaim endpoint 集合；每个 provider 继续保有该域内的逐对象账本，PM 不复制第二份 allocation ledger。所有 reclaim 命令都必须验证 PM 的 lifecycle authority 和目标 ProcessId/ExitOperationId，禁止按裸 PID 或全局广播注销。

### 2.17.4 回收顺序和资源作用域

正常顺序为：

1. freeze commit 保证所有线程不可运行；
2. IPC 管理机制关闭该进程拥有的 endpoint，停止新调用，对无法完成的 in-flight call 返回结构化 provider termination error；
3. driver 撤销 device lease，停止 DMA，解除 IOMMU/pin 或完成 bounce buffer 归还；
4. 共享内存/文件/设备 provider 释放借用或所有权引用；
5. MM 请求内核撤销该进程的 GVA→GPA 映射，回收匿名私有页、stack 和进程私有 buffer，降低共享/package object 的映射引用；
6. HiveBase 根据 workspace capacity/reservation 策略，决定对应 HPA 是留在 workspace 已分配空闲池，还是归还全局帧池；
7. receipt 齐全后才允许 finalize commit。

给子进程分配资源的调用者不等于资源 owner。PM/assembler 可以代为请求分配，但 MM 和资源 provider 记录的 owner/charge subject 必须是目标 ProcessInstance 或经明确声明的更长作用域，不能默认记到 PM。否则 PM 只能按应用名写特例释放路径，无法做可恢复、可审计的通用回收。

资源注销必须服从真实作用域：

- 匿名页、stack、进程私有 buffer 等 ProcessInstance-scoped 资源在该事务中回收；
- 借入的 SharedRegion/Buffer/File/Directory 只撤销当前借用引用，不销毁真实 owner 的对象；
- package 代码/资源页只移除当前映射引用，不删除 Package Store 中的不可变对象；
- `/safe` 与 `/data` 是持久作用域，进程退出不得删除其内容；
- `/tmp` 属于 PackageInstance activation，只在 activation withdraw/rollback 或重激活时按 D74 清理，不因任意单进程退出而删除。

### 2.17.5 fault、强制终止与失败恢复

正常退出、致命 fault 和强制终止只能有一套退出事务：区别只在 freeze commit 的 cause/status/actor，后续都进入同一 `Reclaiming -> Finalizing -> Completed`。fault 由内核先停止并投递 TerminationFact；强制终止只能由持有对应 ProcessHandle rights 的主体发起，PM 验证后请求内核 freeze。不允许通过清除 watcher 使“协议退出”消失于可信死亡事实之外。

任一必要资源服务暂时不可用时，进程保持不可运行的 `ReclaimPending`：PM 在 D86 有界预算内重试或按 BootServiceSet 恢复必需 root role，但不得把超时、断链或 `0 blocks` 当成回收完成证明。资源状态无法重建、receipt 不全或回收预算耗尽时，workspace generation 必须进入 unhealthy/recovery，不能复用进程槽或将未确认页重新分配。

PM 死亡时不存在另一个普通进程接管该事务；按 D81 由内核/HiveBase 将整个 workspace generation 置为不可信并重启，再依据 workspace/G 阶段权威账本统一回收。这是 PM 作为 generation 生命周期根的必然结果，也避免再增加一套互相备份的进程管理权威。

### 2.17.6 现有 POC 的保留与取代关系

当前 `CMD_EXIT_REQUEST -> IPC dereg -> dependent withdraw -> MM reclaim -> exit grant -> process_exit` 证明了“注销先于最终销毁”和“MM 按 owner 回收”的机制可行性，这两点保留。但以下都是迁移期实现，不是目标契约：

- 进程用普通 IPC 发请求、等 PM 回复后再调 `process_exit`；
- 正常退出前清 watcher，使正常退出不产生可信 TerminationFact；
- PM 同步解释 provider 依赖并逐个等待 dependent withdraw ack；
- PM 为子进程申请内存时把 owner 记到自己，再通过应用专用分支手工释放；
- MM 已死或 reclaim 失败时跳过回收并继续宣告退出完成。

D90 保留 D43 的“内核产生死亡机制事实、PM 管生命周期、assembler 管恢复策略”，但取代 D43/POC 中正常退出清 watcher、PM 同步编排依赖和进程获准后再自退的具体协议。

### 2.18.3 exec、启动事务和唯一提交点

ScriptOS `exec` 的原生语义不是 POSIX `execve` 的“原地替换当前进程映像”，而是向 assembler 提交一个受权的 `LaunchOperation`。shell 的前台执行、服务激活和应用持有 spawn capability 后的子进程创建都复用这条路径；调用方不能自行把 workspace 可写 bytes 映射成可执行页，也不能绕过 assembler 指定任意 loader。

启动不是 PM 填字段的 create syscall，而是一条由五个权威协作完成的事务链：

| 权威 | 只负责 |
|---|---|
| assembler | Action、PackageRevision、依赖闭包、namespace、初始授权和执行格式 |
| Package Store | 经校验的不可变 code object 与内容身份 |
| loader | 根据 exact NativeLoadPlan 装载/重定位并关闭写窗口 |
| SYSTEM MM | 随机虚拟布局、MappingRecord、首栈、commitment 和 PagerBinding |
| SoS kernel | 校验 capability/映射/PC/SP/W^X/代际并原子发布机制对象 |
| PM | 提交许可、观察生命周期、记录死亡事实并协调回收；不能改变启动内容 |

这里仅需要两种启动能力，不建立通用 `KernelPermit`：

```text
LaunchAuthority                         # 长期、可撤销、受 scope 约束
├── AuthorityId + Generation
├── IssuerClass = WorkspaceAssembler | BootServiceSet
├── WorkspaceGeneration + UserScope
├── AllowedExecutionClasses / ABI revisions
├── RevocationEpoch
└── bounded draft/resource budget

StartPermit                             # 一次、线性、只能 Move
├── LaunchOperationId
├── LaunchAuthorityGeneration
├── ProcessId + LifecycleEpoch
├── AssemblyRevision + PackageInstance
├── InitialLayoutSeal
├── InitialThreadPlan
├── InitialHandleStaging
└── PermitState
```

普通 assembler 持有 workspace-scoped `LaunchAuthority`；BootServiceSet 使用同一
类型但 scope 进一步绑定 `BootGeneration + RootRoleOrdinal + RootImagePlanDigest +
exact initial grants`。内核不保存“哪个 PID 是 assembler”的角色表。`StartPermit`
不能 Duplicate/Delegate/Borrow，只能在 assembler 与 PM 之间 Move；Commit 前 Close
等价于 abort，Commit 后 Close 只释放观察权。PublicationPermit、FinalizePermit、
FaultReply 等其他一次性对象必须使用各自 type/schema，禁止多个 arena 以同一个
`KernelPermit` raw type 产生碰撞或错型调用。

assembler 的控制面与 AddressSpace 内部状态分别推进：

```text
LaunchOperation: Requested -> Resolved -> AddressSpaceBuilt
                              -> DraftAllocated -> Prepared -> StartCommitted

AddressSpace: Building -> InitialLayoutSealed -> DraftBound
                         -> Live -> Frozen -> Reclaimed
```

`PreparedAddressSpace` 不成为新的公共对象类型；它只是 AddressSpace 的
`InitialLayoutSealed` 内部状态。seal 固定初始 mapping 集合和 pager，不会永久冻结
Live 进程后通过正式 MM 协议建立的新 heap/shared/file mapping。

StartPermit 状态只有一条提交边和一条取消边：

```text
Prepared -> Consuming -> Consumed(StartFact)     # Consuming 后不再允许失败工作
Prepared -> Aborting  -> Aborted(StartFailure)   # Close/取消/authority或seal失效
```

`Consuming/Aborting` 是内核 gate 内的瞬时态，对用户不可观察。错误 target/type、非法
descriptor 或未知 operation 在定位到有效事务以前无副作用返回；一旦有效 permit 的
authority/revocation/mapping/seal 重查失败，则必须走唯一 Aborting 路径并缓存同一
StartFailure，不能留在 Prepared 让调用者用已经失效的布局反复试探。

初始布局与首 Thread 事实必须分开：

```text
InitialLayoutSeal
├── AddressSpaceId + Generation
├── LaunchOperationId + AssemblyRevision
├── NativeLoadPlanDigest + MappingSetDigest
├── CodeObjectBindings
├── PagerBinding + PagerEpoch
├── StartupData/EnvBlock MappingId
├── LayoutRandomizationGeneration + EntropyQuality
└── SealGeneration

InitialThreadPlan                       # StartPermit 内部记录，不是 handle
├── EntryMappingId + EntryOffset
├── StackReservationId + InitialSpOffset
├── TlsMappingId / TlsOffset
└── ExecutionClass
```

入口和栈使用 `MappingId + offset`，而不是相信裸 PC/SP。SYSTEM MM 可以在 ProcessId
尚未分配时先把栈归属到 `(AddressSpaceId, LaunchOperationId,
StackReservationId)`；`StartPrepare` 成功时再原子绑定到
`(ProcessId, ThreadId, LifecycleEpoch)`。

正常启动顺序为：

1. assembler 收到绑定 ActionHandle 的受权请求并分配 LaunchOperationId；此时没有 ProcessId；
2. assembler 固定 executable/runtime/deps、namespace、EnvView 和 initial grants；
3. SYSTEM MM 建立随机布局与首栈，loader 完成 eager relocation、RELRO、W^X 和
   I-cache 同步，AddressSpace 进入 `InitialLayoutSealed`；
4. `StartPrepare(LaunchAuthority, Move(AddressSpace))` 从 authority scope 派生
   User/Workspace 身份，分配 Draft ProcessId 与初始 ThreadId，返回私有
   ProcessHandle 和线性 StartPermit；调用者不能在 payload 中自报这些身份；
5. `StartStageHandles(StartPermit)` 分批 staging InitialHandleTable，只接受 exact
   generation 的 Move 与受限 Delegate；
6. `StartCommit(StartPermit)` 完成唯一线性化，Process 进入 Live，初始 Thread 进入
   Ready，并返回缓存的 StartFact。

StartPrepare 返回的 ProcessHandle 仍是同一种 generational ProcessHandle，不新增
DraftProcessHandle；但是 Draft 状态下只有私有查询/取消语义，service registry 和普通
观察者不得在 StartCommit 前获得它。所有可能失败的容量工作必须在 Commit 前完成：
Process/Thread/handle slots、ready-queue 节点、StartFact 槽和 lifecycle attachment
全部预留。StartCommit 不能调用用户态服务或临时分配内存。

`StartCommit` 在同一个 per-Process authority/lifecycle gate 中：

1. 重查 LaunchAuthority/permit generation、revocation/deadline、LaunchOperation、
   AssemblyRevision、ABI、AddressSpace/seal、PagerBinding 和全部 staged grants；
2. 把 permit 从 `Prepared` 置为内部 `Consuming`，安装尚不可见的目标 HandleTable，
   绑定 immutable ExecutionContext、AddressSpace 和初始 Thread；
3. 校验 entry 位于当前 RX executable MappingRecord，SP 位于同代 RW+NX 栈且满足
   ABI 对齐，guard 未映射，所有 code page 已 seal，整个 AddressSpace 不存在 W+X；
4. 以 `Process Prepared -> Live` 作为唯一对外线性化点，同时发布初始 handles，
   令 Thread `New -> Ready` 并进入已经预留的调度节点；
5. 把 permit 置为 `Consumed`，生成绑定 ExecutionContext digest、InitialGrantDigest、
   InitialLayoutSeal digest 和提交序号的 StartFact。

当前授权事实始终是 Process 的 live HandleTable。`InitialGrantDigest` 只是 StartFact
中的启动审计事实，不建立可传递、会随动态 handle 变化而过期的 GrantSnapshot
授权对象。ExecutionContext 是 Process 的 immutable 内部记录，也不需要独立
capability。重复提交同一 permit 返回缓存的 StartFact；其他 permit 命中同一
lifecycle epoch 返回 `AlreadyCompleted/StalePermit`，不能启动第二次。

`Requested/Resolved/AddressSpaceBuilt` 在 StartPrepare 前失败时没有 ProcessId，由
MM 回收未绑定 AddressSpace/stack。StartPrepare 成功后，专属于本次启动的
AddressSpace、stack、页表和 code mapping 已不可返还给 assembler；取消、seal 失效
或 Commit 拒绝都以同一 ProcessId 进入
`StartFailed -> Reclaiming -> Completed`。InitialHandleTable 的 Move source 则必须
从 Escrowed 恢复 exact raw handle/slot/generation；Delegate release 新增 reference，
目标 reserved slot 从未可见。abort 以 LaunchOperationId 幂等。StartCommit 之后的
runtime/WASM 初始化失败属于 Live 进程的 `InitializationFailed`，只走 D90，不能
倒退为“从未启动”或返还已经发布的 handles。

### 2.18.4 进程、线程、入口和服务发布是不同状态机

进程生命周期由 PM 协调、内核强制提交：

```text
Draft -> Prepared -> Live -> ExitPending -> Reclaiming -> Finalizing -> Completed
```

线程调度状态只由微内核管理：

```text
New -> Ready -> Running
Running -> Ready          # preempt/yield
Running -> Blocked        # IPC/wait/page wait
Blocked -> Ready          # wake
New|Ready|Running|Blocked -> Frozen -> Terminated
```

进程可以有多个线程；一个或全部线程处于 `Waiting` 时，进程仍然是 `Live`。历史 POC 的 `ProcState::{Running, Blocked, Exited}` 曾把进程生命周期和线程调度混在一起，而且可能在所有映射尚未完成时先标记 Running。CORE-1 已删除这组混合状态并建立独立 Process/Thread 表。

##### LIFE-1 当前实现切片：旧五对象机制与 D113 迁移债务

`sos-kernel::lifecycle` 已把 `Draft -> Prepared -> Live` 和 D90 的
`Live|StartFailed -> ExitPending -> Reclaiming -> Completed` 收成同一个
host-testable authority gate。`declare_exit_with_waits` 在 freeze 提交点把该
Process 的 bound WaitCore waiter 以 ProcessFrozen 终结，Waiting Thread 不会
进入 ready queue。内核分配 Process 槽并绑定 ProcessId；Assembler 或
BootServiceSet 才能密封内部 `KernelPermit`；提交点一次发布旧命名的 GrantSnapshot、
ExecutionContext、AddressSpace 令牌、首 Thread 和已经 staging 的
InitialHandleTable，并盖章 `StartFact`。失败保持 Prepared 或进入 `StartFailed`，
不把槽退回 Vacant，也不把 Thread 标 Ready。freeze commit 固定不可变
`TerminationFact` 和只读 attachment snapshot，关闭 live attachment 门，并把该
Process 的全部 Thread 置 Frozen；未发布 Prepare 必须先 abort。Live 之后的动态
handle 经同一 gate 安装：install 先提交则进入 freeze snapshot，freeze 先提交则
返回 `ProcessExiting`。PM 侧 reclaim 目前记录内核机制域（HandleTable、AddressSpace）以及按需的 IPC
域幂等 receipt：Live provider 在第一次 Endpoint 发布后调用
`require_ipc_reclaim`，freeze 固定该需求；`IpcAuthority::provider_died` 成功后
才允许记录 `ReclaimDomain::Ipc`。receipt 齐全后 finalize 才 `close_all`、释放
Thread 槽、回收 StartPermit 槽，并以新 generation 复用 Process 槽，旧 ProcessId
只命中 tombstone 上的 `CompletionRecord`。这套五对象/通用 KernelPermit 只证明
原子 staging 与 D90 gate，必须按 D113 收缩为 Process 内部 identity+HandleTable、
typed StartPermit 与审计 digest 后才可进入正式 ABI。这仍不是生产路径：POC
`create_process`/`exit_process` 继续立即装配或销毁根/queue/初始 Thread。内核
不得把 well-known PID 或镜像地址编成 BootServiceSet `ExecutionContext`，也不得
在 freeze 后自行签发 MM/IPC reclaim receipt；那两条路径分别属于 BOOT-1 与 PM
协调的 D90 reclaim。

入口由 manifest 显式声明行为，不靠包类别或文件名猜测：

| 入口 | 执行语义 |
|---|---|
| command | 运行一次，返回或 trap 后进入 D90；通常由前台调用者等待 CompletionRecord |
| service | 初始化完成后显式提交 Ready，随后才允许发布 endpoint；停止时先 Draining，再进入 D90 |
| library/component | 只能作为 RuntimeCode/content dependency 使用，不能直接从 `/bin` 启动 |

服务端点还有独立的 `Private -> Published -> Draining -> Withdrawn` 状态。`Live` 只说明进程已经开始执行，不代表服务已经 Ready，也不代表 endpoint 已 Published。系统对外区分：

- `Started`：StartCommit 已发生；
- `Ready`：应用/服务显式完成初始化；
- `Completed`：D90 已完成资源注销、finalize 和 CompletionRecord 发布。

