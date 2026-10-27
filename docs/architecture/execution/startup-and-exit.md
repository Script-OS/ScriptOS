# 进程退出事务与 exec 启动事务（原 §2.17、§2.18.3–4）

> 2026-09-09 当前阶段：D131 的 C3 七根已验收；C4 十一根无用户准备进入实施，
> 见[实施窗口](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
> 下文带日期的六根、未接线与不可达记录保留历史含义，不覆盖当前阶段结论。

> M1 健康范围以 [D139 组成](../lifecycle/m1-runtime-composition.md#21-有限自举seed复用一次性物化)为准：
> Foundation 仅 PM/MM/Audit；固定 WorkspaceSeed 的失败保留 exact 终态并停止受影响依赖，
> 不因此把健康 generation 置为 Unhealthy。旧 C3/C4 全 root 规则只保留历史含义。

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

一次退出事务由 `(ProcessId, ExitOperationId)` 唯一标识，并绑定当时的 ExecutionContext、content-addressed `HandleTableSnapshotId` 与 lifecycle attachment snapshot。两个 snapshot 只用于回收/审计，不能重新授权；授权仍逐项解析 exact live handle/revocation。`ProcessId` 本身就是包含 workspace/boot generation 和内部进程槽 generation 的不透明实例身份，绝不等于可复用的裸 slot 整数。不允许调用方在 payload 里自填身份作为权威。状态只能单向前进，所有跨服务命令都必须以 ExitOperationId 幂等；重复声明、重复回收或重复最终提交只能返回已有状态/结果，不能再释放一次资源。

1. **freeze commit**：进程调用内核介导的 `process_exit_declare(status)`。内核从当前执行上下文取得真实 ProcessId，原子停止该进程全部线程，固定 status/cause/时间/当时 grant snapshot，然后通过 D86 的内核保留生命周期通路向 PM 投递不可伪造的 `TerminationFact`。在该提交点之前，禁止回收任何会影响进程继续执行的资源。
2. **reclaim commit**：PM 把进程置为 `Reclaiming`，根据该进程的资源所有者集合执行注销。每个参与者以同一 ExitOperationId 返回结构化 reclaim receipt；PM 在必要 receipt 齐全前不得宣告完成。
3. **finalize commit**：PM 持回收结果请求内核最终销毁。内核再次校验进程仍是同一 ProcessId/ExitOperationId 的不可运行实例，销毁 VS 页表根、线程、调度上下文和内核 IPC 队列，原子产生 kernel-minted `FinalizedFact + CompletionRecord`，并把 exact 结果保留在该 Process slot 的 tombstone 中。资源关闭与死亡事实发布在这里完成，但槽仍处于 `CompletionPendingAck`，不得分配给下一 generation。
4. **completion handoff/ack**：普通进程由 PM 读取 exact `CompletionRecord`，先把它写入自身有界 `DeathJournal`，再以同一个 generational `ProcessHandle + ExitOperationId` 调用 `AcknowledgeCompletion`。只有 exact ack 提交后，kernel allocator 才可复用该槽并分配下一 generation；journal 满或 PM 尚未接受时必须形成有界背压，不能提前开放槽。ack 不删除 tombstone：即使下一代已经占槽，旧 exact pair 的读取与 ack 重放仍返回既有结果，且只读、不接触新进程；只有该槽下一份 kernel-minted `CompletionRecord` 原子覆盖单槽 tombstone 后，旧 pair 才返回 stale。这样仍是一槽一份有界状态，而不会让“ack 已提交但回复丢失”与真正错误在并发复用后不可区分。assembler 消费 PM 的死亡事实执行 provider withdraw/rebind/restart，但不参与页、帧或进程槽释放。BootRoot 不由 PM 为自己确认：BootGeneration coordinator 只有在 ledger 已原子记录 exact `TerminationFact + AddressSpaceClosureFact + CompletionRecord` 后才执行同一机械 ack；M1 Foundation（PM/MM/Audit）死亡使整代进入 unhealthy，WorkspaceSeed 死亡按 D139 停止受影响依赖，两者都不做同代 seed/root 热替换。

`TerminationFact` 与 `CompletionRecord` 不是两个可竞争的死亡权威：前者是内核对“已不再执行”的不可变事实，后者是内核在实际关闭全部机制资源后铸造的聚合结果；PM 只负责有界保存与分发，不得重新签发它。外部 wait 语义后续必须明确等待哪个阶段，不能再用单 watcher PID 暗示两者等价。

### 2.17.2 事务原子性与并发边界

这个事务不是可以将已释放的页、DMA lease 和 endpoint 全部倒放回去的全局 rollback transaction，而是一个只能前进的 monotonic teardown transaction。这里的“原子”指明确提交点之间不暴露非法状态：

- freeze commit 前进程处于 Live，任何可影响它执行的资源都不得被回收；freeze commit 后进程永不恢复为 Live。
- 已成功回收的资源不在失败时回滚；事务留在 ReclaimPending，对未完步骤幂等前进。
- 必要 reclaim receipt 不全时不得 finalize；finalize 失败或回复丢失时，用同一 ExitOperationId 重试并取回同一 `FinalizedFact + CompletionRecord`。在受信 owner 确认前 allocator 必须跳过该槽。
- `AcknowledgeCompletion` 的 ACK success 只接受 kernel 已保存的 exact Process generation/ExitOperationId，不接受调用方提供的完成布尔值、digest 或 raw PID。PM 必须先把同一 CompletionRecord 收入有界 DeathJournal；BootRoot 必须先把同一事实收入 BootGeneration ledger。确认失败或回复不确定只可重试 exact pair，不能换 id 或提前复用槽。
- CompletionRecord 只能引用已提交的 TerminationFact/reclaim receipts/FinalizedFact，不能由 PM 根据“大概已清理”自行合成成功。kernel tombstone只承担“交付确认前禁止复用”的有界机制义务；确认后的长期 wait/审计观察由 PM DeathJournal 承担，不为此在内核增加无界死亡日志。

资源创建与退出并发是最容易漏回收的窗口。所有 process-scoped 资源都必须使用已有 typed handle/映射机制在进程生命周期表中安装一条 attachment，至少绑定 resource domain/reclaim endpoint、owner/scope、ProcessId 和 lifecycle epoch。内核只保存完成注销所需的机制元数据，不理解资源内容或回收策略。无法用普通 typed handle/映射表达的 process-scoped 对象，也必须通过同一内核机制安装 lifecycle attachment；禁止存在只记在 provider 私有表中、退出时无法枚举的孤立资源。

provider 可以先准备尚未发布的局部对象，但只有在内核中安装 handle/attachment 成功后才能把它交给进程。attachment install 与 freeze 使用同一 ProcessId/lifecycle epoch 线性化门：如果 install 先提交，它必须出现在退出的 attachment snapshot 中；如果 freeze 先提交，install 返回 `ProcessExiting`，provider 撤销尚未发布的局部效果。禁止先向进程返回资源、稍后再异步登记 cleanup participant。

freeze commit 会关闭 lifecycle epoch 的新 attachment 提交门，并固定一份只读 attachment snapshot 供 PM 编排注销。安装临界区必须有界且不执行 provider 业务代码；因此 freeze 只需与短小的机制提交线性化，不必持锁等待任意用户态资源创建。

assembler 可以在 TerminationFact 后立即规划 withdraw/restart，但新 provider 只能在旧 endpoint epoch 已关闭后对外发布；如果 StateBinding、DeviceLease 或其他对象要求单写权威，新实例必须等待对应旧 lease 的 reclaim receipt，不能仅凭“旧进程已停止”就形成两个写入权威。

### 2.17.3 分层资源权威

| 层/服务 | 退出事务中持有的权威 | 明确不做 |
|---|---|---|
| PM | 进程生命周期观察、ExitOperationId、资源注销协调、receipt 集合、有界 DeathJournal、普通进程 Completion ack | 不铸造 TerminationFact/FinalizedFact/CompletionRecord，不修改 MM bitmap/页策略，不直接编辑页表，不选择 restart/provider 策略 |
| SoS 微内核 | 原子停止线程、可信 TerminationFact、handle/mapping lifecycle attachment 线性化、GVA→GPA 映射机制、最终销毁、kernel-minted CompletionRecord 与 ack 前槽复用门 | 不决定回收/换出策略，不解析资源内容、包或 provider 依赖，不承担确认后的长期死亡日志 |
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
├── WorkspaceGeneration + ExecutionSubjectScope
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
├── Coordinator = None | exact ProcessId + generation
└── PermitState
```

普通 assembler 持有 workspace-scoped `LaunchAuthority`；BootServiceSet 使用同一
类型但 scope 进一步绑定 `BootGeneration + RootRoleOrdinal + RootImagePlanDigest +
exact initial grants`。内核不保存“哪个 PID 是 assembler”的角色表。`StartPermit`
不能 Duplicate/Delegate/Borrow，只能在 assembler 与 PM 之间 Move。首次成功
`StartStageHandles` 以前 permit 处于 `Movable`，可以完成一次或多次线性交接；首次
staging 把它绑定到发起调用的 exact ProcessId + generation，并把该进程的本地
handle 标成 `CoordinatorPinned`。从此直到 Commit/Abort，任何 IPC、InitialHandle
或其它 attachment Move 都必须返回 `OperationDenied`，后续 Stage/Commit/Close 也
只能从同一个 Process-local HandleTable 发起。绑定不使用 PID-only、表地址或服务名，
每个 Stage/Commit/Close 的最终 authority 入口都必须自行重查该 exact
observation 仍存在于当前表，不能依赖 trap wrapper 的早期解析；只凭猜中的
authority-side ObjectRef 必须 `OperationDenied` 且零修改。Process 槽复用后旧
generation 不能继承协调权。Commit 前 Close 等价于 abort，Commit
后 Close 只释放观察权。终态已经清空全部 staging，因而解除 coordinator pin；
Consumed permit 仍只能线性 Move/Close，不能重新获得启动权。PublicationPermit、FinalizePermit、
FaultReply 等其他一次性对象必须使用各自 type/schema，禁止多个 arena 以同一个
`KernelPermit` raw type 产生碰撞或错型调用。

`ExecutionSubjectScope` 是封闭联合，不允许为 bootstrap root 填一个保留 `UserId`：

```text
ExecutionSubject
├── User(UserId)                                      # WorkspaceAdmission/assembler 用户链
├── BootRoot(BootGenerationId, RootRoleId)            # 已认证 BootServiceSet
└── System { assembly: AssemblyRevision,
            package_instance: PackageInstanceId }    # 普通 Assembler 启动的服务
```

`BootRoot` 是不可登录、generation-scoped 的 SYSTEM control identity；它既不是
`UserRecord`，也不进入 `PrincipalRef = User | Group` 的成员关系数据库。普通 Assembler issuer
可以按 sealed launch scope 派生 `User` 或 `System`；System scope 精确绑定目标
`AssemblyRevision` 与 `PackageInstanceId`。BootServiceSet issuer 仍只能派生与自身 exact
generation/role 相同的 `BootRoot`，保留其专用 gate 与 BootWired 路径。磁盘中的 role/sequence
只是已签名输入；本地 `BootGenerationId`、`PackageInstanceId`、ProcessId 和 capability generation
仍由 SoS 铸造，不能直接采用磁盘整数。`ExecutionContext`、CallContext、ChargeOwner 和审计事实
都保存 typed subject；provider 依据 User、BootRoot、System 的各自语义授权，不能将其互相强转。

System 是运行时 execution identity，不表示 `UserRecord` 或 Membership schema 已可持久化它。
现有 schema 1 明确只接受 User 与 BootRoot；未来由普通 SYSTEM issuer 创建用户或授予 membership，须先定义对应持久记录版本、
创建授权与恢复合同。

`PackageInstanceId` 处于 `(ExecutionSubject, WorkspaceGeneration, PackageInstanceId)` 安全域。
Boot materializer 在占住 exact Process 槽之后，按 canonical root 顺序从 1 开始做 generation-local
单调分配，并绑定 exact `BootRoot`、SYSTEM workspace、reserved Process 与 `root_input_digest`。
普通 System 实例则由 Assembler issuer 绑定到 exact assembly revision 与 package instance；这两个
nonzero `u64` ID 是既有身份字段，不新增实体或从环境、caller bytes 推导。StartPrepare 必须在
`ExecutionContext -> BoundExecutionContext -> StartFact -> SealedCaller` 全链保留 package instance，
不能将其降为 WorkspaceId。计费代码从 `WorkspaceGeneration.workspace` 显式投影 workspace；任何只保存
裸 `PackageInstanceId` 的授权接口都不完整。

Native ABI v5切片已经删除`BootRootLaunchSpec.workspace_generation`：它与已经携带
`WorkspaceGeneration`的`BoundExecutionContext`重复且可能分歧。boot launch scope现在只能从
`spec.context.workspace`唯一派生；`validate_context`必须把signed ExecutionContext plan中的
`workspace_id + workspace_generation`与BoundExecutionContext逐字段全等比较，所有materializer、ledger、
handoff与StartFact equality gate同样不得再投影为裸WorkspaceId。

Boot root 的 `root_input_digest` 当前使用 `ScriptOS BootRootInput v6\0`，除四类 signed object、
package、StartAfter 和 deadline 外还显式绑定 machine-policy-approved ReadyContract、
EntryContractId 以及该root的exact LayoutWindow/stack padding ceiling。
RootImageBytesDigest 本已间接覆盖 StartupData bytes；显式字段用于 source lease 释放后的审计和
启动 profile 核对，不产生第二份 authority。

canonical BLAKE3-256 输入不编码 host struct padding：

```text
domain                         "ScriptOS BootRootInput v6\0"
root_index                     u32 LE
root_role_id                   u64 LE
direct_dependency_mask         u16 LE
root_image_plan_digest         [u8; 32]
execution_context_digest       [u8; 32]
initial_handle_plan_digest     [u8; 32]
root_image_bytes_digest        [u8; 32]
package_revision_digest        [u8; 32]
ready_contract_digest          [u8; 32]
entry_contract_id              [u8; 16]
launch_timeout_ticks           u64 LE
layout_window_start            u64 LE
layout_window_end              u64 LE
max_stack_random_padding       u64 LE
driver_dma_window_count        u32 LE
driver_dma_window_policy_digest [u8; 32]
bulk_buffer_window_count       u32 LE
bulk_buffer_window_policy_digest [u8; 32]
```

mapping/page/handle actual counts 由后续 materialization receipt 绑定，不重复塞入 root input；
它们不能从这个审计 digest 反推出资源授权。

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
├── InitialPagerMode
│   ├── BootWired(BootGenerationId, RootRoleId)
│   └── ServicePager(PagerBinding + PagerEpoch)
├── Startup ABI revision + StartupData MappingId/range
├── optional EnvBlock MappingId
├── LayoutRandomizationGeneration + EntropyQuality
└── SealGeneration

InitialThreadPlan                       # StartPermit 内部记录，不是 handle
├── EntryMappingId + EntryOffset
├── StackMappingId + InitialSpOffset
├── TlsMappingId / TlsOffset
└── ExecutionClass
```

`InitialLayoutSeal` 中每条派生 mapping record 还必须固定初始 PTE population，不能
把“保留了一段 GVA”误写成“整段已经 commitment/resident”：

```text
MappingPopulation
├── FullyMapped
└── DownwardStack {
      ReservedRange,
      InitialCommittedRange = [ReservedEnd-committed_size, ReservedEnd),
      GuardLow,
      GuardHigh,
    }
```

`FullyMapped` 要求 seal 时 record 的全部 4KiB 页都存在且权限逐页一致；普通
`ServicePager` stack 使用下述 `DownwardStack`，而 `BootWired` root 的受保护 stack
必须是带双侧 guard 的 `FullyMapped` RW+NX Stack record，不能在 MM Ready 前靠一次
stack-growth fault 才补页。
`DownwardStack` 只允许 RW+NX、双侧 guard 各至少一页，并且 seal 时只有非空的
`InitialCommittedRange` 可以存在 PTE。低于 committed frontier 的 reserved 页必须
保持 unmapped，但仍由该 StackReservation/MappingRecord 占位，其他 mapping 不得
覆盖。`MappingSetDigest` 必须覆盖 population discriminant、committed size 与双 guard；
record 按 `MappingId` 升序 canonical 编码，bounded 存储槽位/装入顺序不进入身份。
kernel 在 seal gate 对已安装 record 集合自行重算并比较，不接受 MM/assembler 自报一个
与页表事实不符的 digest。旧单 guard/整栈预映射 digest 不能被新 generation 解释。
`MappingPopulation`作为完整runtime record词汇还包含`CustodyLatent`，但InitialLayoutSeal必须拒绝它；
该值只表示SYSTEM MM已经登记non-DMA Endpoint bulk provider range、尚无provider PTE，真正PTE只能由后续exact
Endpoint invocation custody提交。普通/initial MappingId严格小于`2^32`，runtime projection MappingId则
精确等于generation非零的`VirtualLayoutReservationId.raw()`并位于上半域，两个来源不能碰撞或另设allocator。
每条 record 的 exact MemoryObject generation/object-page base、kind/share、
SecurityScope、WorkspaceId 与
`ChargeOwner=(ExecutionSubject, WorkspaceId, PackageInstanceId)` 也
必须进入 digest；System 的 subject tag 为 2，primary 编码 assembly revision，role 编码 package
instance，且必须与 common package instance 相同。fault、handle transfer、unmap 或 D90 都不得从当前
执行者重新推导对象/安全域/计费身份。ChargeOwner 必须来自 MM/HiveBase 已批准的 typed charge plan；
被 digest 固定不等于 assembler 获得任意转嫁额度的权限。

`MappingSetDigest` 不是 `InitialLayoutSealDigest` 的别名。后者再以独立域绑定 seal
generation、LaunchOperation、AssemblyRevision、MappingSetDigest、exact InitialPagerMode
（`BootWired` 的 generation/role，或 `ServicePager` 的
AddressSpace/Endpoint/PagerProcess/PagerEpoch/budget）、Startup ABI revision、StartupData
MappingId/offset/bytes、可选 Env MappingId、可选SYSTEM MM boot-import transport projection、
唯一LayoutWindow、layout generation 和 entropy quality，并由 StartPermit/StartFact 保存。这样只更换 pager
或 env mapping 也会改变启动审计身份。当前实现的域为
`ScriptOS InitialLayoutSeal v5\0`；它已显式编码 InitialPagerMode、StartupData range、LayoutWindow，并用presence
discriminant绑定import projection的generation/role/GVA/exact bytes/schema/source lease epoch/source seal
epoch/transfer digest。当前唯一MappingSet v6已编码typed ChargeOwner与closed MemorySecurityClass；
InitialLayoutSeal本身仍只封装opaque MappingSetDigest，canonical字段不变，故保持v5。旧MappingSet v5与
InitialLayoutSeal v2/v3
不保留decoder。后续把
NativeLoadPlanDigest 接入 seal 时必须再次推进域版本；不得静默改变 v5 字节解释，
也不得让 `BootWired` 伪造一个 Endpoint/Process handle 来满足旧布局。seal gate还必须证明每条初始
mapping及双侧guard完全位于LayoutWindow；运行期`MemoryControl` projection也不得越界。

StartCommit 对 stack 做三重机械重查：InitialSp 位于 exact
InitialCommittedRange 且 ABI 对齐；InitialCommittedRange 的页均为 RW+NX；两侧 guard
和 reserved-but-uncommitted 页均无 PTE。进入 Live 后，只有 exact PagerBinding 的
PAGER-2 stack-growth operation 可以从 frontier 向低地址逐页增加 PTE；它不修改
InitialLayoutSeal，而是作为带 MappingEpoch 的动态 resident attachment 进入 D90。
因此后续一致性检查要求初始 committed 页仍在、guard 仍为空，并允许已经由正式
fault install gate 发布的增长页存在；绝不允许 StartCommit 前预映射整个 reservation
来绕开 commitment。

入口和栈使用 `MappingId + offset`，而不是相信裸 PC/SP。SYSTEM MM 可以在 ProcessId
尚未分配时先把栈归属到 `(AddressSpaceId, LaunchOperationId,
Stack MappingId, MappingEpoch)`；`StartPrepare` 成功时再原子绑定到
`(ProcessId, ThreadId, LifecycleEpoch)`。

正常启动顺序为：

1. assembler 收到绑定 ActionHandle 的受权请求并分配 LaunchOperationId；此时没有 ProcessId；
2. assembler 固定 executable/runtime/deps、namespace、EnvView 和 initial grants；
3. SYSTEM MM 建立随机布局与首栈，loader 完成 eager relocation、RELRO、W^X 和
   I-cache 同步，AddressSpace 进入 `InitialLayoutSealed`；
4. `StartPrepare(LaunchAuthority, Move(AddressSpace))` 从 Assembler issuer 的 sealed scope 派生
   User 或 `System { assembly, package_instance }` 身份，分配 Draft ProcessId 与初始 ThreadId，返回私有
   ProcessHandle 和线性 StartPermit；普通 System 要求 descriptor assembly、System assembly 与 layout seal
   assembly 全等，descriptor package instance 与 System package instance 全等，并要求 `ServicePager`；
   调用者不能在 payload 中自报身份，BootWired 继续只走专用 BootServiceSet gate；
5. `StartStageHandles(StartPermit)` 分批 staging InitialHandleTable，只接受 exact
   generation 的 Move 与受限 Delegate；控制本次 launch 的 exact StartPermit
   不得被 escrow 到自身尚不可见的目标表，但其它 launch 的 StartPermit 可以
   Move 给 PM/assembler 继续编排；第一批成功 staging 同时固定 exact coordinator，
   失败批次既不固定 coordinator，也不改变 permit 的可转移性；
6. `StartCommit(StartPermit)` 完成唯一线性化，Process 进入 Live，初始 Thread 进入
   Ready，并返回缓存的 StartFact。

上述三个 launch operation 在触碰 descriptor、handle staging 或 lifecycle authority 前，先按
`(HandleType, OperationId)` 机械验证 Blocking mode、zero inline、control/descriptor attachment
count、descriptor presence 和有限 request deadline。request deadline 必须与本次 kernel-owned
BootMonotonic snapshot 同 epoch，且严格满足 `now < deadline.ticks`；`deadline == now` 已到期。它只约束本次调用尝试，不取代 LaunchAuthority 的
deadline/revocation ceiling。非规范、旧 epoch 或已过期请求无权把仍有效的 launch 推进到
StartFailed；只有定位到 exact permit 后发现其 authority/seal/generation 等内在事实失效，才按
terminal abort 处理。shared wire decoder 与 lifecycle route 必须各自重复这一检查，不能把前者
当作后者可省略验证的可信前置条件。

协调者死亡属于 D90 的内核事务，不等待 PM 批准，也不能让未提交的 child launch
阻塞退出。freeze 以前，内核对协调者 HandleTable 中 `Occupied`、已发布 reservation
以及 Move escrow 内的全部 StartPermit 做有界闭包快照：Prepared permit 必须未绑定或
绑定到该 exact Process generation；每个 pinned permit 的 InitialHandle source 必须
就是这张表。随后内核在任何 mutation 前同时预检全部 child abort、Delegate release、
当前进程 wait freeze 与自身退出转换；全部通过后，先不可失败地 abort 每个 child
launch、恢复 Move 的 exact source slot/generation、释放 Delegate reservation，再
freeze wait/Thread 并发布 TerminationFact。父 launch abort 恢复出的其它 StartPermit
已经包含在闭包快照中，不能成为漏扫的孤儿。恢复出的普通 handle 进入同一
TerminationFact attachment snapshot，之后仍经 receipt/finalize 回收。

上一段只描述 assembler issuer 的普通 child launch。BootServiceSet root 的外部退出 ABI 仍是
同一个 `ProcessExitDeclare`，但 sealed caller identity 命中 `BootRoot` 后必须进入
generation-aware router；generic lifecycle D90 对任何 BootServiceSet issuer 或 BootRoot subject
一律在 mutation 前 `OperationDenied`。否则 PM 在最后一个 child 已启动/终态后可绕过 ledger
直接退出，或者 Foundation root 死亡遗漏 generation unhealthy 事实。WorkspaceSeed 死亡也必须
由 ledger 固定 exact 终态并阻断依赖闭包，不能借 generic D90 绕过。这个拒绝是内部权威分流，不是
要求 PM 审批退出；production router 尚未接线时 BootRoot 退出保持 fail closed。

在尚只有PM已经StartCommit、所有non-PM root都未启动的早期窗口，PM退出使用一个有界的
PM-loss/unstarted-root transaction，不循环调用单-root `Close(StartPermit)`。ledger 先从
resident receipt 证明 exact started PM，并按 canonical root index 列出所有从未 StartCommit 的
non-PM root；出现任一已经started的non-PM root就不再属于该入口，必须转入下述
`GenerationTeardown`。每个仍为 Prepared 的 root 必须同时预检 exact BootStaged table、Endpoint
publication-permit set、machine-facet set、PM table 中 `Published + CoordinatorPinned` 的 exact
permit，以及 D90 StartFailed；已经 Aborted 的 root 只有在 exact Process/context/layout/
lifecycle 与 StartFailed TerminationFact 全等时才可视为已终态。PM table 中出现当前集合之外的
Prepared boot permit、任何 Prepared ordinary permit、未覆盖 staging 或重复 observation 都整体
拒绝。随后还要预检 PM 的 consumed StartPermit/LaunchAuthority/LaunchOperation/StartFact、全部
WaitCore binding 和自身退出转换。同一 preflight 还必须从 lifecycle 收集 PM 的 exact live
Thread set，将它与 `FaultDispatchAuthority` 中同一 Process/LifecycleEpoch/AddressSpace/
`FaultOrigin` 的完整集合、`Published|PagerDead` phase、pending count 和 thread-set digest
联合核对。PM 的 lifecycle AS 与 fault domain 不得在不同事务中分别冻结。

全部 preflight 成功后，commit 顺序固定为：撤销各 child unpublished view/PTE/resident
attachment 并归还 exact lease；撤销其 publication permit；逆序释放 BootStaged typed producer
references；提交各 child D90 StartFailed 并解除 PM pin；将 PM fault domain 从已预检的
`Published|PagerDead` 不可失败地置为 `Frozen`；随后冻结 PM waits/Thread/AddressSpace 并发布
PM TerminationFact；最后提交 ledger PM-loss。若 generation 原为 Active，PM 是唯一首因，
ledger 写入 `PmLost`、转为 Unhealthy 并向所有未启动 permit 发布 Terminal；若此前已由另一个 root
失败进入 Unhealthy，则保留原始 `Root | AuditCapacity` 首因不变，只另存 exact PM termination audit fact。
这些步骤必须处于同一个 kernel mutation gate，commit 半段不得再分配、调用 provider 或返回普通
错误。exact replay 只在 ledger、lifecycle `TerminationFact` 与同一 `Frozen` fault domain
三者全等时幂等成功；若 ledger/lifecycle 已终态而 fault 仍未冻结，必须 fail closed，
不得用历史 termination 掩盖 split-brain。

早期PM-loss事务不是whole-generation teardown。generation中已经存在Live/Ready的MM或ordinary root时，
PM的同一个`ProcessExitDeclare`必须进入kernel-private的`GenerationTeardown` coordinator，不能继续把已发布root当成unpublished
child扫掉，也不能在PM D90后直接进入永久idle。Active中由PM主动退出时，PM是不可变首因；generation已经
Unhealthy时保留原始`Root | AuditCapacity`首因，只追加PM的exact termination fact。两种情况都不重新开放普通
Active capability。

`GenerationTeardown`不是新的`BootGenerationPhase`、长期receipt或另一套恢复状态机。
PM终态入口同时接受已经Unhealthy的原canonical PM：完整ledger health、原StartFact/receipt、
当前Live execution和PM尚无termination共同证明身份，不能以materializer仍处于某个启动phase
作为运行期授权。MM StartFailed仍须核对原完整失败事实。PM恢复后若先调用Clock、Wait或其它
非终态operation，kernel在子分发之前仅返回ProcessExiting与零结果，不执行其请求；原PM错误
处理再提交自己的ProcessExitDeclare。root死亡事实不能代替PM退出声明，原首因也不被该拒绝
或后到PM事实覆盖。真实PM硬件fatal仍以Fault/Kernel进入原D90。此准入不开放普通Active能力，
也不允许PM barrier后恢复用户执行。

post-MM StartCommit 在原 admitted root 上已经提交 StartFailed 时，回复端须核对失败前从 PM
StartPermit 得到的 canonical plan、lifecycle/ledger 同一 termination、原 lease 的 fault rollback、
RootStartFailed 首因和原错误状态；MM handoff/control 仍须为 Committed/Active。C3该路径继续
要求返回wake为空。验证后将原状态回复给 exact Unhealthy PM，由PM自己的StartCommit错误
分支声明退出。Device reconciliation不构成StartFailed，未提交失败的Active错误仍走原规则。

M1 single-vHart的barrier采用一个固定root上限的事务：先在PM trap中预检所有未启动child的typed rollback、PM D90、
ledger/readiness、scheduler和AddressSpace，再于首个mutation以前切到kernel-owned continuation stack。
随后在同一不可失败gate内提交未启动child清理、真实PM D90与termination、ledger首因/readiness、
必要wake处理以及AS/current清除。Active以PM为首因进入既有Unhealthy；已经Unhealthy则保留原来的
Root或AuditCapacity首因。这个顺序保留PM现有pin与child abort契约，不要求ExitPending PM继续充当
Prepared child的coordinator，也不提前编造PM或child的TerminationFact。

barrier的线性化边界是上述联合提交完成，不能把其中一条字段写入当作全部收尾已经发生。single-vHart
在整个gate中关闭用户调度与中断；首写以后不能回复PM或返回用户态。gate完成后，formal用户调度准入
从“canonical PM的真实termination已经提交”这一既有ledger/lifecycle事实导出，禁止任何用户Thread
再次Running；后续只能由kernel continuation推进。尚未逐root D90的已启动Thread保留原状态，作为
后续typed closure的真实输入，不新增Quarantined状态。未来多hart必须先完成all-hart rendezvous，
不能直接复用single-vHart假设。

barrier不包含任何已启动child的D90或Pending Invocation/bulk/fault/D130全量回收。续段按canonical
root/resource顺序做有界progress：对每个已启动ordinary root提交同一generation-aware D90/Endpoint
Closing；MM须先联合其exact MemoryControl/handoff状态与special D90。IPC、bulk、fault detach、D130
scrub与completion ack仍各自按现有短事务推进。ledger只保留既有Active/Unhealthy相位与per-root
terminal/closure facts，不持久化prepared token或teardown cursor。每步从既有事实重扫选择可推进项，
该步全部可失败预检均在首写以前完成；遇到依赖尚未闭合的资源不能通过重新调度用户Thread来推进。

2026-09-08按扩大runtime stack的用户裁决采用上述有界首事务。旧PM-loss的语义可作为它的核心，
但必须先分开prepare/commit，再接跨栈、调度barrier和真正的kernel continuation；不能直接调用旧
“PM D90后永久idle”尾段来代签2.4。普通退出仍保持原generic staging拒绝规则。

只有全部root不再可执行、Endpoint均为Dead、WaitCore无generation-local registration、MemoryControl/device/
fault/AddressSpace/handle typed closure与completion ack全部存在时，teardown才能产生whole-generation terminal
receipt并进入永久idle或后续power transaction。在此之前的idle必须是kernel-owned teardown continuation，
不是“系统已关闭”。ordinary root首个B3e terminal edge唤醒PM只提供进入这个coordinator的机会，不证明PM
已经能够正常运行或generation已经恢复。

已启动的 non-PM BootRoot 退出使用同一原则但不执行 PM child sweep。ledger 只凭 exact Process
反查 resident root，证明其已经 StartCommit、不是 PM 且尚无 termination fact；Active 时同时
预检所有未启动 permit 的 Terminal publication；already-Unhealthy 时不重复发布，而是按同一 root-index
序列逐项观察已经存在的 exact Terminal snapshot。lifecycle
重查 consumed StartPermit、LaunchAuthority/LaunchOperation、StartFact 与完整 root identity，并将
该 root 作为 ordinary launch coordinator 做 source-backed child closure；若其表中出现
BootServiceSet Prepared permit则拒绝，不能偷用 PM-loss 语义。WaitCore freeze和 D90 transition也在
mutation 前一次预检。

commit 先中止该 root 协调的 ordinary child launch，再 freeze自身 wait/Thread/AddressSpace并发布
TerminationFact，最后由 ledger写入该 root 的 termination slot。若这是 Active 的首次失败，原因是
`RootLost`并 terminalize所有未启动 permit；若 generation 已 Unhealthy，只追加审计事实。ledger
使用 canonical per-root termination fact数组，而不是“一个 first-root fact加一个 PM fact”：
`unhealthy`保留不可变首因：Root记录root/reason，AuditCapacity记录实际create拒绝时的generation、
capacity和attempted sequence。容量失败不写虚假TerminationFact；数组只记录随后每个真实D90。exact
ExitOperation/cause/actor/status重试返回同一 lifecycle+ledger fact且不重复 wake；任一字段不同返回
AlreadyCompleted。root自己的 Endpoint、machine facet、mapping等 live attachments只进入 D90
snapshot，仍等待各 typed reclaim receipt，generation-health commit不得冒充资源已经注销。

formal artifact 不能把上述大事务一直留在将被冻结的 source Thread stack。ordinary root terminal
route先核验 scratch 为`Empty`，再进入`Writing`，把D90 token、formal terminal publication、最终
AddressSpace switch、expected WakeBatch与bounded future-wake staging逐项写入kernel-private固定槽；这些
写入只移动prepared proof，不改变任何OS authority。所有current execution、handle、trap cause、hardware、
source/epoch与successor事实最终全等后，才以release publication把scratch置为`Armed`。汇编continuation再次
核验唯一槽和state，在`SIE=0/sie=0/sscratch=0`下先切换到既有kernel idle stack，再以acquire/CAS推进
`Armed -> Consuming`。第一次lifecycle/fault/ledger/Endpoint/WaitCore mutation只能发生在该切栈之后。

`Consuming`尾段只允许按prepared事实原位机械提交。D90 token、future-wake staging、AddressSpace token与
successor token都不得按值搬回Rust stack；底层若仍以大aggregate by-value参数或返回大commit receipt，必须
提供同一authority内部的in-place消费入口。尾段不得调用返回`Result`的lookup/preflight、不得重新扫描Ready
集合，也不得重新读取用户frame。successor已经发布为Running，或resumable idle tuple已经发布后，scratch才
能回到`Empty`；随后分别进入restore leaf或resumable idle。`Writing/Armed/Consuming`期间的任意重复trap、
重复arm或错配一律fail-stop，不建立rollback/retry journal。该scratch只服务M1 single-vHart且不持久化，未来
并行hart必须在同一runtime owner中改为per-vHart槽或等价的唯一mutation gate。

若该root发布过Endpoint，退出线性边还必须在同一个runtime gate中预检其完整provider集合，并把全部
`Unpublished|Published` Endpoint一次推进到`Closing`。这一步销毁receive WaitSource、推进endpoint epoch、
拒绝新的route/Invoke/Receive，同时把publication reference转换为death-journal reference并原样保留FIFO；
它不清空queue，也不终结任意数量的Pending Invocation。退出Process自身的wait freeze、未启动
StartPermit Terminal以及Endpoint source destroy必须先作为一个canonical wait-event batch联合模拟：先排除
将被freeze的本Process waiter，再按root index和Endpoint ObjectRef递增顺序处理外部source。formal scheduler
在任何mutation前对exact未来WakeBatch、排除退出Process后的successor/idle和AddressSpace switch完成全量
预检；commit后的实际batch必须全等，不能丢弃wake或在D90已发布后再做可恢复检查。

Endpoint `Closing`以后，资源回收继续走同一D90的有界progress，而不是扩大退出trap。协调者令exact
Process进入`Reclaiming`，后续每次至多终结一份Pending Invocation；带bulk时先取得双方quiescent
AddressSpace lease并完整关闭mapping/custody，再发布该Invocation terminal及其独立预演过的WakeBatch。只有
所有Pending、BorrowScope与bulk journal均已关闭，final step才drain retained FIFO、推进Endpoint `Dead`、
铸造`IpcReclaimReceipt`并允许typed finalize。`Closing`、某次terminal成功或调用方填写的计数都不能代签
最终IPC closure。

这条首次退出边不得继续扩充旧`PreparedBootRootExit`。lifecycle必须直接复用同时绑定exact ThreadKey集合、
fault origin/phase/pending计数、thread-set digest、wait freeze与child abort closure的
`PreparedD90ExitFreeze`，并在生成它以前用ledger resident root重查Process/Thread、consumed StartPermit、
LaunchAuthority/LaunchOperation、LifecycleEpoch、AddressSpace、InitialLayoutSeal、完整
`BoundExecutionContext`、BootServiceSet generation/role、ABI revision与非零start sequence。当前ordinary
child closure最终仍会落到只处理Buffer/Device的generic `ObjectAccess`，不能正确释放IPC object；因此本阶段
只接受`child_abort_count == 0`，非零必须在任何mutation前`UnsupportedOperation`，以后再以typed IPC router
独立开放，不能把泄漏隐藏成成功D90。

同一prepared token还必须绑定Process lifecycle中已经存在的sticky `requires_ipc_reclaim`，它不是从当前
Endpoint数量临时推导的bool；AlreadyPublished token还要绑定ExitRecord中opaque IPC closure是否已经提交。
Fresh D90只接受`false + NoEndpoints`或`true + Fresh`。exact replay在closure缺席时只接受
`false + NoEndpoints`或`true + AlreadyClosing`；closure已存在时必须`requires=true`，并接受尚保留Dead槽的
`AlreadyClosing`或final reclaim后槽已消失的`NoEndpoints`。其它组合说明Start/publication、Endpoint Closing、
receipt与D90发生了撕裂。动态provider Endpoint创建必须在同一Live lifecycle gate先固定该obligation，client
Endpoint handle仍不产生provider reclaim责任。

`AlreadyClosing`不是单凭Endpoint记录中的`Closing|Dead + source_live=false`即可成立。Fresh transaction
会先提交Endpoint metadata Closing，再提交同批`DestroySource`；两步之间的状态只允许作为同一个内核mutation
gate中的瞬时态，不能成为replay锚点。replay必须用Endpoint保留的exact `WaitSourceId`观察到旧generation已经
`StaleHandle`；source仍Live、ID畸形或只有metadata变化都必须零修改拒绝。若slot已经复用到N+1，旧ID为stale且
新source保持不变，仍是合法的销毁证明。这个观察只证明first-half source closure，不代表FIFO、Pending
Invocation或最终`IpcReclaimReceipt`已经完成。

ledger在这条边只提供state-only termination token：Active首次失败以root-index顺序描述未启动StartPermit的
Terminal publish；already-Unhealthy和exact replay则描述同序的只读Terminal snapshot观察，绝不重复发布或
把非终态source修补成终态。任一观察的source sequence/level不等、generation漂移或残留active registration都
是跨authority撕裂，必须零修改拒绝。ledger本身不preflight或commit WaitCore。外层先用同一个move-only
`PreparedWaitFreezeBatch`固定D90 exact ThreadKey集合，再用它而不是一份无关raw slice去模拟
StartPermit与Endpoint事件；formal publication也必须绑定同一集合。提交固定为D90 lifecycle/fault freeze、
Endpoint metadata Closing、同一canonical WaitEvent batch、ledger termination state。第一项mutation以后不再
调用任何返回`Result`的查询、preflight或reclaim progress；各commit只返回已预演的事实或以断言处理内核
不变量破坏。

freeze proof不能只保存某个WaitId的registration数量。每个pending Wait必须同时固定完整、canonical且有界的
`spec_index -> WaitSourceId`映射；final revalidation要逐项证明没有missing、extra、duplicate、等量置换或source
generation漂移。lifecycle publication与WaitCore还要对完整ThreadKey集合双向全等，包括没有pending Wait的
Thread；只核对存在WaitId的交集会漏掉wait-free Thread。正式D90只接受`WaitingWaitCore`，冻结的legacy IPC
等待态不得伪装成同一个WaitCore registration。lifecycle/Formal publication是Thread冻结的唯一写入者；formal
terminal token在其后只能assert保存的identity已经是`Frozen + wait=None`并推进自身短生命阶段，不能再次写状态
来修补遗漏的lifecycle commit。

state-only token 不是只核对 `phase + unhealthy` 的快捷入口。每次准入都必须先验证完整 published
topology：ledger 保留的 source lease 必须存在，且每个 canonical root receipt 的 source epoch 与它全等；
每个 root 的 view identity 必须持续绑定同代 role、AddressSpace、`BootWired` pager、digest 与 count；已经
Started 或已经形成 termination fact 的 root 不再持有 unpublished view lease，尚未 Started 且无 termination
fact 的 root 必须仍持有 exact lease。除 PM 外，每个 canonical StartPermit wait source 必须存在，PM 与越界
slot 必须为空；唯一例外是 exact PM-StartFailed normalizer 完成后，全部非 PM source 同时为空，不能接受部分
清理。PM handoff、MM handoff/MemoryControl 与 started/Ready mask 仍按各自 typed fact 全等验证。缺失这些
provenance 的测试夹具不是合法 published generation，不能用来证明 D90 admission。

prepared wait-event token已经拥有source before/after、canonical winner、未来Wait结果与最终WakeBatch时，
commit不得再次调用普通`publish_readiness`、`destroy_source`或`preflight_take_result`。正确的不可失败尾段是
先统一断言全部before与冻结结果，再直接写各source after、按保存WaitId写Terminal并detach，最后原样返回保存
WakeBatch；formal随后只以同一preview做exact result consume和Ready publication。多source命中同一Wait时，
预演中按canonical顺序选出的第一个事件就是唯一winner，commit不得重新计算。完整B3e composite还必须在
AddressSpace/hardware切换完成后才把successor发布为Running；formal token自身的栈大小门不能冒充所有同时
存活token的总栈证明。

最后一个未终态 StartPermit observation 因显式 Close、未交付 Move、接收者死亡或
HandleTable teardown 消失时，同样必须进入上述 terminal abort；通用 object release
不得把 Prepared permit 当成无状态整数静默丢弃。生产 IPC 接入时必须由 composite
object/lifecycle gate 提供该 release hook；在该 gate 就绪以前，不得把 StartPermit
接进可发布后丢弃的生产 IPC attachment 路径。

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
3. 校验 entry 位于当前 RX executable MappingRecord，SP 位于同代 RW+NX 栈的
   `InitialCommittedRange` 且满足 ABI 对齐，reserved-but-uncommitted 与双 guard
   未映射，所有 code page 已 seal，整个 AddressSpace 不存在 W+X；
4. 以 `Process Prepared -> Live` 作为唯一对外线性化点，同时发布初始 handles，
   令 Thread `New -> Ready` 并进入已经预留的调度节点；同一不可失败 publication
   把 `sepc/sp/tp/a0/a1/a2` 写入 fresh TrapFrame，其余 GPR 保持零；
5. 把 permit 置为 `Consumed`，生成绑定 ExecutionContext digest、InitialGrantDigest、
   InitialLayoutSeal digest 和提交序号的 StartFact。

当前授权事实始终是 Process 的 live HandleTable。`InitialGrantDigest` 只是 StartFact
中的启动审计事实，不建立可传递、会随动态 handle 变化而过期的 GrantSnapshot
授权对象。ExecutionContext 是 Process 的 immutable 内部记录，也不需要独立
capability。重复提交同一 permit 返回缓存的 StartFact；其他 permit 命中同一
lifecycle epoch 返回 `AlreadyCompleted/StalePermit`，不能启动第二次。

首次 VU entry 的 `a0/a1/a2` 分别是 sealed StartupData VA、exact canonical bytes 和
Startup ABI revision 2（`a2` 高 32 bit 为零）；`sp` 16-byte aligned，`tp` 无 TLS 时为零，
`a3..a7`、`ra` 和其余 GPR 为零。`_start` 自行以 PC-relative 序列建立 `gp`。StartupData
字节由受信 producer/boot semantic verifier 在 seal 前按共享 decoder 验证；StartCommit
只重验同一代 RO+NX、content-sealed、FullyMapped mapping 的 exact range/revision 和真实 PTE，
不能在生命周期线性化点重新读取可变用户内存。exact wire 与容量见 Native ABI §4.4。

`Requested/Resolved/AddressSpaceBuilt` 在 StartPrepare 前失败时没有 ProcessId，由
MM 回收未绑定 AddressSpace/stack。StartPrepare 成功后，专属于本次启动的
AddressSpace、stack、页表和 code mapping 已不可返还给 assembler；取消、seal 失效
或 Commit 拒绝都以同一 ProcessId 进入
`StartFailed -> Reclaiming -> Completed`。InitialHandleTable 的 Move source 则必须
从 Escrowed 恢复 exact raw handle/slot/generation；Delegate release 新增 reference，
目标 reserved slot 从未可见。abort 以 LaunchOperationId 幂等。StartCommit 之后的普通
runtime/WASM/root 初始化失败属于 Live 进程的 `InitializationFailed`，只走 D90，不能
倒退为“从未启动”或返还已经发布的 handles。唯一例外是 SYSTEM MM 已经成功 StartCommit、
materializer 为 `MmStarted` 且 exact handoff 仍为 `Armed` 时，首次 Ready 前的可重试初始化报告：
它保持同一 Live Process，只更新 nonterminal pending 诊断。`MmStartFailed` 已经是
StartFailed/Unhealthy 终态，不属于这一例外。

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

#### LIFE-1 当前实现：受限 BootRoot 生产接线已运行，普通启动仍待闭环

旧切片曾把 D113 机制与 C3/C7 生产输入分开记录；2026-10-03 的启动事务审计确认，
“生产输入仍待 C3/C7”已不是当前受限 BootRoot 状态。该旧限制作为历史 checkpoint 保留，
不再用作当前接线结论。

`sos-kernel::lifecycle` 已按 D113 删除 generic `KernelPermit`、外部
`GrantSnapshotId` 和 AddressSpace image-facts PC/SP：启动授权是 scoped
`LaunchAuthority -> Move-only StartPermit`，`InitialThreadPlan` 只保存
MappingId+offset，当前授权真值只有 Process 内部唯一 `HandleTable`，
`InitialGrantDigest` 仅进入 `StartFact` 审计。`StartPrepare` 原子预留真实
Process/Thread 槽并绑定 sealed-unbound AddressSpace；`StartStageHandles` 对
Move/Delegate 做长期 escrow；`StartCommit` 先完成 authority、seal、pager、PTE、
grant、ready-node 与 production publication 全部 preflight，再以不可失败 commit
发布 Process、初始 Thread、handles、`satp`、entry/SP/TLS。重复 commit 返回缓存的
同一 `StartFact`；有效 permit 的重查失败进入 terminal `StartFailed`，不会留在
Prepared 反复试探。

D90 的 `Live|StartFailed -> ExitPending -> Reclaiming -> Completed` 与同一
lifecycle gate 共用 Process 真值。`ProcessExitDeclare`/单初始线程 `ThreadExit`
已经从 formal current-execution trap 进入 `declare_exit_with_waits`；freeze 先
preflight 全部 bound WaitCore，再以 `ProcessFrozen` detach waiter、冻结生产
Thread 和 AddressSpace，并固定不可变 `TerminationFact`/attachment snapshot。
目标 finalize 先联合 preflight typed external obligations、唯一 HandleTable、已完成的
AddressSpace reclaim fact、Thread wait binding 和 production reservation，再实际关闭
HandleTable/Thread/Process publication；它不再接受调用方用 raw enum 或 bool 声称资源已经
回收。AddressSpace 的 PTE、resident backing、页表根和 ASID 由 D130 composite在 finalize
以前真实关闭，详见下一小节；任一前置失败保持 Reclaiming，不发布半完成记录。
Live 动态 handle install 与 freeze 继续线性化；Endpoint provider 仍要求先完成全量
`IpcAuthority::provider_died`，并向 lifecycle 提交其 opaque、绑定 exact Process generation 的
`IpcReclaimReceipt`。普通 reclaim 枚举值不能表示 IPC 完成，内核也不代替 PM 伪造回收事实。
这里的“全量”是最终后置条件，不要求一个不可恢复的大事务同时锁住所有 Invocation。正式 D90 IPC
reclaim 已拆成有界 progress：`Frozen/Reclaiming` provider先把全部Endpoint单调关闭为`Closing`并保留
death-journal/FIFO reference；之后每次至多为一个 Pending Invocation准备`ProviderDead` terminal，必要时
原quiescent路径在owner/provider双方actual inactive时完成bulk provider-unmap、resident handback、
owner-restore，再撤BorrowScope并发布terminal；最后才drain FIFO、推进Endpoint Dead并铸造receipt。
provider AddressSpace已Frozen是这条路径的正常输入。普通`Current`投影仍拒绝Frozen，包括普通bulk
publication、Reply、Cancel和Expire；Frozen一侧不能伪装成current执行。

terminal mapping另有同gate、terminal-only的execution联合：第三方仍actual current时，双方AS实际inactive
可沿原quiescent双AS lease；current本身是Live peer时，只准另一侧exact已终止target的Frozen AS且active0。
该短绑定只能由Lifecycle从真实current scheduler/VM与原Term派生，绑定Process generation、真实exit、
lifecycle epoch和AS incarnation；prepare与revalidate均核同一current/target/phase及exact active集合。
current peer必须Live且只占exact单hart，第三方不能掩盖参与AS的active hart；不清current/active/resident，
不放宽普通Current或全局inactive driver。phase-exact Published/Frozen views、mapping/resident-set identity、
原逐页RP/VM reservation、双AS lease、逆序abort和resident-hart shootdown继续复用。本地prepare/revalidate
失败必须回滚且无可见效果；这不消除后继HiveBase/HS unknown，也不代签外层Invocation终态选择、survivor
wake预准入/发布或健康PM主动progress的真实caller验收。阶段间失败保留Closing或完整已终结Invocation以便exact retry，单阶段内部仍保持mutation后的不可失败
提交；所有progress wakes都必须交给scheduler。当前受限 C4 BootRoot 生产链已接入 BootGeneration coordinator、
formal trap 与 D90 teardown；原 C4 出口记录了十一根启动及其所列 root 故障闭包。原 host 测试另覆盖
Closing -> 单Invocation terminal -> receipt 的三步推进及 Frozen provider 的 bulk mapping return。它们不推出
普通 User/assembler 启动、generic ordinary provider-death、shared ReadBorrowed 消费者或完整多-member
路径已验收。普通启动仍需自己的 trusted admission、MM layout、Native assembly 和运行证据；generic
provider-death 与 shared ReadBorrowed 保留各自的支持与验收门。旧 C3/C7 待生产输入说法是早期切片
checkpoint；2026-10-03 审计确认它不描述当前受限 BootRoot 接线。详见
[启动事务逐项审计](../../../openspec/changes/poc-to-target-cutover/reviews/20261003-start-transaction.md)
与[原 C4 出口](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)。
DEV-1 的 post-start DeviceHandle install 还会在同一 gate 标记
`device_reclaim_required`；driver 退出后，只有 Device authority 在 exact
Process/ExitOperation 下完成 lease revoke、hardware stop 和全部 MMIO/DMA detach 才能
铸造 `DriverDeviceReclaimReceipt`。lifecycle 记录与 Device authority 消费该 receipt
必须联合提交；receipt 未消费时即使最后一个 handle 已 Close 也不能复用 Device slot，
receipt 缺失时 D90 finalize 必须保持 Reclaiming。完整顺序见
[`system-services/device-and-resource.md`](../system-services/device-and-resource.md) §7。

#### D130：AddressSpace teardown 与 Completed 的真实边界

D90 的地址空间回收不调用仍存活的 SYSTEM MM 服务。退出 SYSTEM MM 本身也必须走同一机制，
所以唯一可用的权威组合是 production runtime gate 内的 lifecycle + VM +
`ResidentPageAuthority` + HiveBase resident scrub facet；PM 只以 exact
`(Process ObjectRef, ExitOperationId)` 驱动 bounded progress，不选择页、不填写 backing
operation，也不能获得 reclaim receipt。

```text
Process Reclaiming + AddressSpace Frozen + fault Frozen
  -> DetachPrepared
  -> DetachedAwaitingScrub
  -> Reclaimed + AddressSpaceReclaimReceipt consumed
  -> Finalizing
  -> Completed
```

`DetachPrepared` 是全地址空间的 effect-free barrier。它以 GVA 升序固定每条 resident
leaf、VM owner、exact page attachment、MappingId/MappingEpoch、resident claims和root/ASID
closure；任一 leaf、Device projection、DMA pin、bulk custody、install reservation或页权威
不一致都在第一项 PTE effect 前拒绝。实现可用一块 kernel-private有界 scratch串行化该
prepare，但 scratch 不是可复制 authority，也不能成为失败恢复的唯一真值。

这个 barrier 只由 lifecycle 从 exact `Reclaiming` record 铸造的 move-only plan 触发，
并由 `ProductionRuntimeAuthority` 内的窄联合事务执行。prepare 与本地 detach 共用
同一次短 kernel mutation gate：它阻止目标 AS、remaining-owner AS 及候选共享页的
VM/resident 变更。目标 AS 必须已不可执行，并在清 PTE 时对其做 exact-hart
translation closure；remaining owner 的只读 PTE 不变，可继续在 active hart 上执行。实现以
GVA 顺序与 ResidentPageId 顺序各扫描一次，仅保留 canonical digest/counts，不创建
另一份全页长期 journal。该 move-only plan 不得落盘、不得写回 PM，也不能在 gate 结束后
作为 stale plan 重新提交；gate 释放后只能依赖 `DetachPrepared` /
`DetachedAwaitingScrub` 的持久事实继续。`RetainedShared` 不由 resident-local 候选事实直接成立；
外层还必须核对每个剩余 owner 的 exact `DraftBound|Live|Frozen` AddressSpace、
exact read-only leaf 和未漂移 claims。`Frozen` 在这里表示仍由 D90 持有的有效空间，
不是“仍可运行”；允许它是避免多个共享 owner 同时退出死锁的必要条件。
`Building|InitialLayoutSealed` 仍由 prepublication teardown 管理，不能借 D130 跨越 authority。
production target 本身则只能是 exact `Process Reclaiming + AddressSpace Frozen + fault Frozen`，不能把旧
DraftBound/InitialLayoutSealed/TerminalRollback cleanup helper冒充正式退出或铸造D90 receipt/RetainedShared。
remaining `Live` owner 的 fault 可以是`Published`或`PagerDead`：PagerDead 已关闭新 fault/view mutation，
但已经存在的只读映射仍由相同 view/PTE/attachment 事实证明；remaining `Frozen`必须对应fault `Frozen`，
remaining `DraftBound`必须对应fault `Unpublished`。对 Unpublished 的读取只是相位受限观察，不取得或消费
BootGenerationLedger中的唯一lease。

这里的 mapping identity 只接受内核实际安装的 `KernelMappingView.epoch`。它与 sealed
`MappingRecord.generation` 分属不同代际：前者约束当前可 fault/install/revoke 的执行视图，后者只约束
装配布局记录。initial mapping同样必须先由唯一kernel aggregate注册view并取得非零epoch，再建立
resident attachment和PTE；不能把layout generation临时冒充mapping epoch。D130在同一个短mutation
reservation内读取每个remaining owner的exact lifecycle、current view、只读PTE、attachment和
`MemorySecurityClass`，且不向SYSTEM MM发RPC。`MappingViewState`描述的是区间如何物化，不是
逐页resident状态：`Reserved`区间允许通过缺页事务逐页安装PTE，因此不能仅凭view为`Reserved`
拒绝已经存在的合法共享页。D130必须对当前这一页重新证明exact view、PTE与attachment三方全等；
缺少view、epoch/class/claims漂移、只有PTE或只有attachment时一律拒绝`RetainedShared`。没有
resident leaf的空`Reserved`区间不进入remaining-owner集合，也不能凭view本身制造页存在事实。
proof直接由current view覆盖range并机械计算object-page offset，不要求dynamic view存在初始
`SealedLayout`副本。实际PTE权限必须是view ceiling的合法子集；retained页额外要求可读且不可写，
execute位只有在view允许时才能存在。

runtime view 的 prepare/commit 也服从同一个并发模型。fault preflight 产生的 move-only observation token绑定
完整 candidate view 与当时的 view-set/next-epoch，但它本身不占用 lifecycle slot；lifecycle 随后申请
View reservation 时，必须用该 token 向 fault authority 重验 current set、slot 与 epoch。若另一个事务
已经提交，旧 token 在这里结构化失败，不能进入 commit 后靠 assertion 发现 stale。reservation 成功后，
install/revoke 的本地 commit 不再包含可恢复失败。

AddressSpace/page mutation slot 还必须覆盖已经通过各自authority重验、尚未commit/abort的device PTE
map/detach、bulk与resident install组合事务。只在 prepare 开头观察一次 `Idle` 不构成互斥：prepared token仍能在稍后改变PTE，
所以它必须持有 exact AS/page reservation 到线性提交或回滚。这样 View 与 D130 reservation 才真正阻止
所有可能改变其证明输入的旧事务；任一方向的冲突都只返回 `WouldBlock`，不会在 commit 后产生部分效果。

D130 reservation 的建立分成 discovery、全量 reserve、reserved-state revalidation 与本地不可失败 detach。
discovery除target VM/resident双向核对外，还要对每个candidate ResidentPageId扫描全部lifecycle-owned root，
把所有resident PTE与attachment multiset逐项相等；否则remaining owner之外多出的一条PTE会被漏掉。
全部owner的lifecycle-AS、fault-AS与candidate page mutation lane在第一项marker写入前同时预检，随后按
lifecycle AS→fault AS→resident page顺序写入同一`(teardown key, reservation digest)`；二次核验失败则
按exact token与expected counts清理三类marker，PTE/view/attachment均保持不变。cleanup不重新依赖owner
phase或view决定能否解锁；内部identity/count腐败必须fail-stop。核验成功以后，target whole-root detach和
resident marker消费不再返回普通错误。retained页继续是Live，scrub页进入Detached；因此本地提交按D130
marker扫描整组页，旧的“上一页必须已经Detached”cursor只保留给后续scrub阶段。

三类marker关闭不同authority里的同一个写窗口。lifecycle marker阻止DraftBound StartCommit、Prepared
abort、Live exit以及已有view/device/bulk组合提交；fault marker阻止initial publish、dynamic view
install/revoke、freeze、pager death与fault-domain release；page marker阻止install、DMA、bulk与其它
page-local mutation。PagerDead可以在discovery前作为合法Live子相位，但marker持有期间也不得从Published
漂移到PagerDead，因为owner digest绑定exact fault phase。可失败preflight统一返回`WouldBlock`；同一个
outer mutation gate中的不可失败commit对marker为空做强断言。普通resident detach入口只允许
`RequiresScrub`，不能把resident-local `RetainedSharedCandidate`绕过全owner proof直接提交。

当前D130-J代码只形成这个内部protocol-core，尚无production caller。正式接线时，唯一
`ProductionRuntimeAuthority` mutation gate必须覆盖最后一次reserved validation到
`DetachPrepared`/PTE closure/resident disposition/`DetachedAwaitingScrub`的整个本地不可失败提交；Rust
`&mut`借用本身不是多hart并发闭包，也不能替代这个production gate。

这里的“先注册”具体分成三个内核相位，不把半成品暴露为可fault状态。materializer先向唯一
`FaultDispatchAuthority`提交完整canonical initial view set，取得绑定exact AddressSpace generation、
pager mode、view-set digest/count与已分配epoch的move-only staged token；它只能据此读取view并准备
resident attachment/PTE。全部可失败页准备完成后，token提交为Unpublished lease，随后才能发布
attachment和PTE。StartCommit preflight还要准备exact Thread/fault-origin绑定；`commit_boot_start_with`
的auxiliary closure在Process/Thread对production scheduler可见以前消费lease，把route与Thread一并
推进Published。preflight保持lease可用于失败回滚；auxiliary commit重新核对lease/prepared/view epoch/
Thread槽后不再返回可恢复错误，错配在任何publication mutation以前fail-stop。这个commit以后不存在
boot私有unregister；只能freeze并进入D90。

这里所有线性消费都遵循同一规则：`Staged -> Unpublished`、Staged abort与Unpublished rollback先核对
exact token/lease、相位与epoch集合，随后不可失败地完成；不能拿走唯一token/lease后再返回普通错误。
只有publish需要额外的effect-free preflight，因为它还要跨Thread槽与StartCommit publication边界重查。
fault侧的`next_thread_generation`是从未观察过的Thread generation下界，不要求与lifecycle下一次
实际分配值连续相等。未发布root失败时lifecycle可以推进Thread槽而fault从未绑定旧代；后续首发布和
普通Thread绑定接受`actual generation >= floor`、拒绝更小generation，并在commit中绑定实际值。
fault operation generation仍独立单调，不能因为跳过Thread generation而回绕或重放旧fault。

线性所有者也固定下来。`BootRootMaterializer`只在页准备期间持有每个root的Staged token；整代页/content/
PTE prepare闭合后，它在任何attachment/PTE publication以前把token提交为Unpublished lease，并将每个
root的唯一lease原子移交`BootGenerationLedger`。ledger不是第二个view authority：它不能查询、复制或重建
view，只作为跨越materializer退休的boot orchestration owner，按root index把同一move-only lease交给
PM、MM或post-MM root的StartCommit，或者在prepublication teardown完成后交回fault owner rollback。
因此不存在PM/MM路径由materializer持有、later-root路径另造lease的分叉，也不能仅凭digest恢复lease。

这条链的生产切换不可拆成“先改epoch、以后再接publish/D90”。一旦resident attachment开始保存view
epoch，同一提交就必须闭合：canonical initial view prepare、Unpublished lease移交、PM/MM/post-MM三条
StartCommit publish、全部prepublication rollback，以及D90对exact current view的freeze/observe/release。
否则会留下PTE已经可见但view尚未Published、materializer退休后lease失主，或者AddressSpace完成D90而
fault generation仍不可释放的半接线状态。approved entropy arm、ServicePager运行时dispatch和dynamic
view入口不属于该切换；BootWired可以在Unarmed下完成这条初始生命周期闭环。

失败顺序反过来：Staged可以直接abort且epoch不回退；Unpublished必须先清除exact PTE和resident
attachment，再消费同一lease撤下view。没有lease、view已经Published、Thread已经绑定、任一pending
fault存在或digest/count/epoch漂移，都不能走prepublication rollback。BootWired使用同一view registry但
不伪造PagerBinding；其Thread fault只形成bootstrap invariant failure，不能在reply-key未arm时退化成
无认证pager IPC。prepublication abort允许同一AddressSpace generation重试，但新token必须取得更高的
view epoch；D90 release以后该generation进入禁止复用floor。普通进程后续创建的Thread可以在Published
ServicePager下绑定同一route，但必须继承首次publish固定的process、LifecycleEpoch与FaultOrigin，不能
替换AddressSpace owner，也不能给BootWired补出一条可派发旁路。

materializer把lease移交ledger以后，失败清理也不能为了拿回旧journal而延长materializer生命周期。
这里复用的是D130的底层detach机械步骤，不是把未启动root伪装成D90；而且这条机械尾部只接受“从未
创建initial-handle producer”或“whole-generation typed normalizer已经把全部producer归一化”的输入。
kernel-private短事务先以exact
ledger root identity和lease只读核对`DraftBound|InitialLayoutSealed`、未Started、无published/bound
Thread、无pending fault，再证明sealed mapping set、VM leaf、resident attachment和unpublished view
epoch全等。任一检查失败都发生在第一项mutation以前。commit固定先清PTE并完成translation closure，再
释放exact resident attachment；零引用页在这一步必须进入现有D130 `DetachedAwaitingScrub`，其reclaim
identity预先绑定kernel-minted LifecycleEpoch对应的ExitOperation、Process和AddressSpace。随后才从ledger
移出同一lease并调用fault rollback，最后提交typed `StartFailed`。这里的handle abort只能验证并消费
已经quiescent的零对象表，不能充当Endpoint、WaitSource、BootMemoryHandoff、MemoryControl、machine
facet或Device的清理authority；这些producer必须已经由前置typed normalizer关闭。
该termination必须使用同一个ExitOperation。它不把未发布fault view伪造成Frozen，也不铸造
`AddressSpaceReclaimReceipt`。Process进入共同terminal lifecycle的Reclaiming后只从既有scrub cursor继续；
这个phase不等价于`PublishedD90` kind或receipt。它不能重扫已经为空的VM
来猜丢失的resident page；scrub闭合后由prepublication closure plan真实释放root/ASID并产生
`AddressSpaceClosureFact::UnpublishedRollback`。这个fact与已发布路径的`PublishedD90`共享资源关闭字段，但
Published-retained count必须为零，并额外绑定exact unpublished fault-view lease关闭；如果页由Package Store
或其它长作用域owner持有，fact以独立`ReleasedBorrow` count/digest证明只撤掉本地attachment并保留外部backing，
Private/SystemSecret不得进入该分支。BootRoot还绑定ledger root/lease identity，普通launch绑定其
launch-local lease。这样可以共享detach/
scrub机械原语和CompletionRecord，却不会把`Unpublished`、`Published`与fault `Frozen`混成一条旁路。

这项短事务不保存新的长期page journal。materializer resident receipt已经证明过expected set；退休以后
的恢复真值来自lifecycle sealed mapping table、VM leaf ledger、resident authority、fault registry、现有
D130 detached scrub state和ledger中的唯一lease。whole-generation rollback按canonical root index对同一组事实做联合preflight；只有
所有目标root的本地detach和lease rollback都完成，ledger lease槽全部为空，才允许消费HiveBase rollback
ack并清除generation。外部backing scrub可以沿既有resumable cleanup继续，但不能把尚未关闭的本地
PTE/attachment/view伪装成普通`StartFailed`。

这里的双扫描证明的是 VM leaf multiset 与 resident target attachments 的精确相等，不是两个
独立遍历各自“没有明显问题”。duplicate leaf、duplicate attachment、foreign attachment、
alias 计数不平、canonical 顺序漂移、仅有 layout seal 但当前 leaf 真值已变化，都会在第一项
PTE effect 前拒绝。

commit 清除全部 resident PTE并完成 exact-hart translation closure，然后释放属于该
AddressSpace 的全部 exact attachments。一旦第一项 PTE 被清除，AddressSpace 永不返回
Live/Frozen/DraftBound。每个 unique resident page 随后只有两种 disposition：

- 删除本 AddressSpace 的全部 alias 后没有其它 attachment：page authority将其标为绑定
  exact Process/Exit/AddressSpace 的 D90-detached，拒绝 install、pin、普通 release和复用；
  HiveBase以同一 ResidentPageId/backing operation exact-idempotent scrub/revoke，kernel消费
  `ScrubbedResidentReceipt` 后才推进page generation；
- 仍有其它合法 `ReadBorrowed` attachment：保留同一 page identity，记录
  `RetainedShared`、原claims与剩余 attachment-set digest。本次退出不擦除仍被其它 AddressSpace
  合法只读借用的backing。Private、WriteTransferred与SystemSecret页不能走这个分支。

scrub暂时失败时状态保持`DetachedAwaitingScrub`，PTE不可重建、旧page不可复用，下次从
exact未完成页继续；响应不确定只以同一 request重试。全部zero-reference页均已擦除并回收后，
composite才释放空页表根、ASID并推进AddressSpace generation，随后在没有可失败步骤的同一本地
gate中铸造并立即消费move-only `AddressSpaceReclaimReceipt`。receipt至少绑定Process generation、
ExitOperation、LifecycleEpoch、AddressSpace generation、translation closure、完整leaf/page set、
逐页disposition、scrub/remaining-attachment digest和actual counts。它不进入Native ABI、普通IPC、
PM handle table或序列化payload；PM回复丢失只重读同一CompletionRecord。

第一项 PTE 效果前的任意失败均为零效果；效果开始后本地 detach 不再返回可恢复
error，与 prepare plan 不一致属于内核 fail-stop。HiveBase scrub 不在这个短 gate 内
执行；本地 detach 后，AddressSpace 记录保留 teardown key、digests、actual/remaining
counts和规范化 cursor，resident `Detached` slot 保留 exact backing operation。每次
bounded progress 只擦除下一个 ResidentPageId，并在同一本地提交中消费 receipt、
更新 accumulator 与推进 page generation，所以重试不会丢失或重复计入 disposition。

`CompletionRecord` 的AddressSpace部分必须保存kernel-minted `AddressSpaceClosureFact`，不能再保存由
`record_reclaim_receipt(..., AddressSpace)`写入的布尔值。HandleTable同样不需要调用方先报
“已回收”：IPC/Device等外部typed obligations完成后，finalize对exact table做全量preflight，并在
真实`close_all`前后分别固定`HandleTableSnapshotId`，再生成同时绑定Process、Exit、pre/post snapshot与
actual closed count的`HandleTableClosureFact`；只有post snapshot对应quiescent table时才可提交。IPC
同样必须留下由opaque reclaim proof核验后铸造、绑定provider与Exit的closure fact；Device直接保留绑定
driver、Exit与actual device count的typed reclaim receipt。`CompletionRecord`不得把这两域重新压缩成
bool。AddressSpace closure kind只有`PublishedD90`和`UnpublishedRollback`：前者由私有
`AddressSpaceReclaimReceipt`立即消费，后者只证明从未发布root的lease/view/backing/root/ASID实际关闭，
不得伪造Published/fault-Frozen/RetainedShared事实。`ReclaimDomain`因此整体删除，不保留兼容入口。

正式退出不能继续只冻结lifecycle。唯一production aggregate先做effect-free联合preflight，固定exact
Process/Exit/LifecycleEpoch、lifecycle/fault Thread双向集合、AddressSpace owner、fault
`Published|PagerDead` phase和pending计数、WaitCore以及child abort计划；随后在同一个不可失败commit中依次
冻结fault、WaitCore、lifecycle Thread/AddressSpace并发布ExitPending/TerminationFact。exact重复只重读
同一fact；fresh lifecycle Live却fault已Frozen属于内部不变量破坏。后续bounded progress不由dying
Process调用，只能经kernel/PM协调入口推进。

这个协调入口不新增`ProcessControlHandle`类型，也不接受raw PID。PM持有的仍是exact generational
`ProcessHandle`。kernel先在boot handoff中封存本代PM协调身份，再按其原ordinary StartPermit
的exact target授予`CoordinateReclaim`；Native22又允许该sealed/current PM沿原物理槽的
真实Term或unACK Completion发现当前已接线的普通System subject目标；User/F1F2路径仍待实现。
两者都不是所有Root的ProcessSelf权利。继承Native21的
`AcquireTargetProcess`只从真实current PM的原owned Prepared permit取得该capability，
同gate保原PermitSlot重放witness，显式Close不重铸；完整取得/重试/关闭合同见
[Native22](../../interfaces/kernel-abi/native-abi-v22.0.md)。Discover用原CurrentExecution入口，
不扩ProcessSelf2/known mask；outer拒绝不带next，只有规范empty/target/inner-knownfull可按
原checked next前进，unknown保exact cursor/call，先保存target再前进。PM须实际保留该target capability
直到死亡交付结束，不能在Start请求Pending结束时丢失。Native23 接入同一 capability 的
`ObserveReclaim` 与 `ProgressReclaim(exit, expected_sequence)`，完整 wire 合同见
[Native23](../../interfaces/kernel-abi/native-abi-v23.0.md)。普通 controller 不能代签资源完成，
dying Process 自己的 ProcessSelf 也没有 CoordinateReclaim。

kernel 从 exact target handle/原退出记录取得身份、workspace、AddressSpace/epoch和当前责任。
Observe 无效果；matching Progress 最多确认一个原回收单元，旧 expected 只观察，future expected拒绝，
错误 exit 先于 future sequence 拒绝。三字结果是 phase/pending/blocker、exit、已确认 sequence，
不返回 reclaim receipt。sequence 存原 ExitRecord，最终与 Completion 一起移入原 SlotTombstone，
ACK/新 occupant 不覆盖旧历史，只有下一份 Completion 覆盖该有界记录。

active lane 限同 workspace 的普通非 Root SYSTEM 与真实 AS-owned initial Output/Private lease。
实际 caller retained Invocation、bulk participant/runtime layout、未完 Device 或实际 owner与flag矛盾
明确为 Unsupported，不能以 requires=false签闭合。支持原 nonbulk provider IPC，先逐 Invocation terminal
并发布真实 scheduler wakes，再接受最终 FIFO closure；之后进入原 D130、逐页 typed Release/account、
backing ACK/退休和最终 typed release。PM current与survivor可保持执行；旧 idle入口仍要求全局inactive。
无 Receipt/页闭合/ACK不越过屏障，未知 PTE/fence/teardown 仍 fail-stop。

Counter只计合同列明的确认单位，不是每个内部 mutation/HS/wake/PTE 的版本；尤其 Device机械prefix可有
效果但仍未接受最终typed closure，不能由sequence不变推无效果。历史 Completed只读，不重建退休lease。
PM 自身死亡仍走 BootGeneration coordinator/unhealthy/restart，不要求为自己执行最后一次progress。
当前[Native24](../../interfaces/kernel-abi/native-abi-v24.0.md)的PM client沿原Observe→Progress进入Completed后，
另以Read取得完整1280B事实，先写原cache对应journal行和单调序号，后继turn才exact ACK；原每轮32项至多64次
Observe/Progress机会不含新增Read/ACK，也不是完成期限。unknown保exact call只retry/Yield；Read已占用的同VA/
同storage窗口跨canonical timeout仍保留，刷新attempt后重读，直到完整接受才能交Receive。最后行接受即Full/noACK；
序号耗尽不接受新行，两者走原PM自身ExitDeclare→Unhealthy，实际HTable先满的no-grant背压单列。
Assembler persistent consume/确认→typed Close/日志回收和完整Unhealthy资源尾仍未接线；PM RAM custody不跨本代PM
死亡恢复，不能把物理CompletionPendingAck、RAM保管或Host测试当成完整死亡交付。旧StartPending Unhealthy收尾独立未完。

同一个 `CoordinateReclaim` right 还允许 PM 在读取 kernel tombstone 中的 exact CompletionRecord、并成功写入
有界 DeathJournal 后调用 `AcknowledgeCompletion(exit_operation)`；这不是新的 handle 类型或完成权威。
kernel 同时从 target `ProcessHandle` 解析 generation，并把 payload 中唯一的 ExitOperationId 与 tombstone
逐字段匹配。fresh ack只把该槽从 `CompletionPendingAck` 变为可分配；下一 generation 占槽不消费上一份
acknowledged tombstone，old exact retry仍只读返回原结果。只有同槽下一份CompletionRecord原子覆盖这一份
单槽记录后，旧Life generation/exit才返回stale；任何不匹配pair始终零效果。Native24可在原current/grant/clock联合前缀后，独立验证该槽真实更高代bound Completion，只返回只读HistoryReplaced；它不验证已覆盖的旧exit，也不是ACK成功。PM仅在已有完整旧journal且同cap/exit处于ACK pending时接受此分类，继续保留事实和cap。DeathJournal容量不足时 PM 必须停止
确认并形成背压，不能要求kernel丢弃旧完成事实。BootRoot的同一动作不从PM的用户态handle路由，而由BootGeneration coordinator在
ledger完成对应root的termination/closure/completion记录后执行；这样PM退出不会留下一个必须由PM自证的循环。

fault route保留的first-Thread owner只用于首发布provenance。多线程下该Thread可能先独立完成并释放
FaultWait，不能因此让后续Process D90永久等待；freeze/final release的current Thread集合以lifecycle槽与
现存FaultWait槽双向全等为准，同时仍把historic owner key和exact process-level owner identity放入摘要。

scrub闭合后的Published final release也必须先全量prepare：`PreparedFaultDomainRelease`固定每个
Bound/Pending/Terminal thread的exact action，`PreparedPublishedD90FinalRelease`再联合空root、ASID、
AddressSpace generation outcome、
WaitCore unbind和D130实际digests/counts。第一项effect后的顺序固定为Wait unbind、fault Thread release、
fault AddressSpace release、root/ASID release、AddressSpace slot推进、私有receipt原地消费，最后actual
HandleTable close、Thread/Process publication回收和CompletionRecord发布；中间不得返回普通错误。

Unpublished final release使用不可转换的`PreparedUnpublishedRollbackFinalRelease`。它证明StartFailed/
TerminationFact、exact unpublished lease/view已经关闭、fault registry中无route/Thread/pending、scrub cursor
闭合、全部外部borrow已按exact owner/page/attachment释放且root为空；它不含fault-domain release plan，也不能
调用AddressSpaceReclaimReceipt constructor。两种
plan只共享empty-root/ASID机械提交。Boot generation发布前整代失败必须由同一production aggregate先联合preflight
ledger `RootViewsRollbackPending`、canonical root-set/empty-lease事实和全部root closure plan，再在一个不返回
普通错误的commit里写入各CompletionRecord closure fact并推进ledger；materializer不能把“已回滚”作为普通
参数交给lifecycle代签。

两种不可转换的typed plan由`ProductionRuntimeAuthority`按generation联合预检。published路径只从
exact Process/Exit解析当前事实，不读PM提供的资源完成位；unpublished路径只从aggregate
内的私有materializer取得仍持有的draft，或从ledger取得原terminal root及完整fault rollback事实，
再由lifecycle核对原Aborted permit、唯一Frozen Thread与实际AS/scrub/table真值。不得重建退休draft，
不把materializer或rollback receipt暴露给caller。per-root plan不接收整代rollback receipt；其digest
只属于inventory/source回滚边界。删去该per-root字段后的AddressSpaceClosureFact使用v2编码域。
混合代在首个最终effect前联合预检两种原typed plan及完整root set，先提交PM以关闭child
StartPermit观察，再按root index提交其它root。ledger只接纳与原StartFailed和RolledBack fact
全等的非零status Completion；完成观察要求全部root的Completion及双方ack，generation owner
退役仍须独立闭合。
ledger对每个canonical root保存`TerminationFact + AddressSpaceClosureFact`观察对；整代commit在同一
单hart runtime gate内按root顺序写CompletionRecord，全部成功后才一次推进ledger与retire
materializer。因gate内没有外部观察点，这个规范化顺序是M1的本地原子commit；不需要也不允许
为每个root增加持久的半完成phase。早期实现缺少“首个lifecycle mutation以前一次准备全部ledger
completion槽”的整代plan，可能在前一root已经发布CompletionRecord后才由后一root的可失败ledger
record拒绝；必须以整代effect-free preflight和不返回`Result`的commit half关闭，不能增加新phase或receipt。

2026-09-08 的正式已 StartCommit root 收尾已接入该约束：所有原 typed final-release 与 ledger 槽先
完成准备，同时核对跨表 Buffer/Device 总释放数，再同 gate 按 canonical root index 消费。C3 的 PM
先关闭其 child StartPermit observations，child 后续 finalize 才回收 permit 槽。完整 Completion
保存后依次确认 lifecycle 与 ledger；下一 idle 观察必须核对全部已发布 root 的精确三件套和两侧 ack。
v33 QEMU 已覆盖七根全Ready且带Pending bulk的实际完整关闭。该证据不表示未启动root rollback、
未Ready MM的Prepared/Armed收尾或整代materializer/gateway owner retirement已经完成；见临时评审§46。

未 Ready MM 的 boot import transport 先于普通 D130 关闭。全代 D90/IPC/Device/runtime-layout
屏障后，原 window journal 一次关闭整窗 PTE/fence，再每轮清零回收一页；到 Closed 才进入
semantic resident 页的 all-owner scan。每轮重验 exact termination/StartFact、Armed handoff、
Prepared control 与 window arming identity；此时 materializer 仍持 registry，不得把 transport
关闭解释为 MM import 成功或 namespace 退役。该独立切片及未启动 root 后续缺口见临时评审§47。

boot materializer dense journal只可为已发布BootRoot提供expected mapping/page-set约束和generation
rollback计数；它不能代签普通D90 receipt。已StartCommit的BootRoot rollback复用这条composite，
未发布的Building/Materializing对象仍走prepublication rollback。完整裁决与实现分片见
[`D130-address-space-reclaim.md`](../../decisions/D130-address-space-reclaim.md)。在该切片完成前，
generic D90与SystemSecret/Entropy/Credential production root均保持fail closed。
实施期间允许先构造不可达的 typed 内部原语，但不允许为旧路径增加新的
compatibility switch。production coordinator 改接 composite、HandleTable actual close fact 生效、
raw `ReclaimDomain`/布尔 completion 入口删除必须属于同一个原子切换。

production 内核现在已经把 lifecycle、`BootGenerationLedger`、Buffer/Device、IPC arenas、
`WaitCore`、root-pinned `MemoryControl`、generation-local `DeviceGenerationOwnerSlot` 和 Endpoint publication permits 放入同一个
`ProductionRuntimeAuthority`。聚合体类型与逐字段初始化协议属于kernel机制库，每个实际boot artifact
只能建立一个静态实例；legacy回归artifact与formal artifact互斥装载，不能在同一内核中用selector并存，
也不能复制状态跨owner接线。这里解决的是“这一代状态到底由谁持有”，不是新增一个可以绕过
`StartCommit` 的大权限对象。Process/Thread/HandleTable production tables 仍由 exact-slot
publication 维护，但与该聚合体共用同一 gate；代码不提供 whole-owner accessor，只允许联合事务
借用自己需要的互不重叠字段。formal trap的目标契约为Endpoint Start/Send/Receive与MemoryControl v3。
当前代码已经原位切换v3 wire：四项layout operation继续走窄联合路由，第五项
`PublishPinnedDmaWindow`由同一个production aggregate的窄联合事务承接。其中
空槽本身不是owner：artifact init只写`Vacant`，不得预装`ProviderDead`页、假session或可替换token。raw entry
形成真实generation并取得Frozen inventory以后，同一runtime才一次性签发operation namespace，并把它与
private session、绑定本代identity的固定DMA page token放入`Armed`。PM-first和SYSTEM MM Ready不改变这一
设备状态；只有成功StartCommit确实发布Device的post-MM root，才把三者不可失败地转入`Live` owner。普通
post-MM service root即使先启动也必须保持`Armed`。boot source仍存活且所有初始handle producer已经取得
exact ObjectRef时，materializer必须把每个DMA root的完整规范化profile、该root的policy-set digest以及其
唯一初始Device ObjectRef移动进同一个MemoryControl Prepared journal；boot子状态、MM registry和用户态均
不得在Ready后继续充当profile resolver。Ready联合提交把这份journal与Active MemoryControl fact一起封存，
op5 composite只在同一gate借用它与`Live` owner，不能接受第二份policy输入或复制进第二个运行时服务。该composite先确认MM
HandleTable余量，再重解started-not-Ready root、exact seal/mapping、
resident/source identity、唯一Device与同一HiveBase `WorkspaceResourceIdentity`，最后才允许pin与provider
Buffer一起发布；因此它不是可以从其它生产路径直接调用的旁路。v2仍只能按相同原则借用exact字段，boot
ledger也只在这些exact composite内被借用；ordinary boot尚未发布可达的Active
generation、Endpoint/MemoryControl 实例，所以这个 ownership closure 与路由本身都不会让 legacy Process
获得 BootRoot 身份、Endpoint 或控制 Buffer。

formal boot artifact 已经实例化自己的唯一物理 owner，但这一步严格小于启动 generation：它在 authenticated
bootstrap root/vsatp 建立并发布 root fact 后，原地初始化一块不移动的
`FormalRuntimeStorage = lean Process/Thread publication state + ProductionRuntimeAuthority`。formal Process
不含 PID/queue/watcher/ABI selector，formal Thread 不含 legacy wait/fault 占位；不可复制 publication token
只投影 exact Process/Thread/HandleTable storage 与同 owner WaitCore。`StartPrepare` reservation、
`StartCommit` 最后一次 preflight、WaitEntry bind、Process Live/Thread Ready、current identity 反查和 D90
freeze/finalize 都因此只能命中这一份真值。

初始化按 `Empty -> Writing -> Ready` 单向发布，且大型 VM/resident/runtime tables 与每 Thread kernel stack
全部直接写最终 `MaybeUninit` 字段；不存在 reset、第二 owner、跨 artifact 状态迁移或在 boot stack 上构造
aggregate 临时。初始化后的 ledger 仍为 Empty，所有 Process/Thread 仍 Vacant，current projection 仍 invalid；
当前 `formal-c3` 随即 fail closed。因此这一切只证明正式 storage/publication gate 可承载后续 raw producer，
不代表 PM StartCommit、首 Thread Ready→Running、trap dispatcher 或 PLIC 已经接线。

允许从该聚合体开放的两条普通 `ProcessSelf v2.1` runtime operation都只观察当前self，也都要求ledger
已经进入`Active`。`SnapshotControlBuffer`在同一trap gate联合借用current Live StartFact、caller唯一
HandleTable、control Buffer arena与current-AddressSpace uaccess permit后才可提交。
`DescribeBootContext`不发布对象，只允许subject=`BootRoot`且issuer为同一代`BootServiceSet`的调用者读取
自己StartFact中sealed的`(BootGenerationId, RootRoleId, SYSTEM WorkspaceId)`；User process、foreign/stale
Process和调用方自报身份全部拒绝。`Unhealthy`继续拒绝两条operation。raw-store把这个观察与Receive提供的
kernel-authenticated caller identity联合用于持久domain解析，StartupData/env/payload不能替代它。M1单代、
激活后不可替换，因此普通User process仍由同一runtime owner隐含绑定；将来支持并存/替换generation前必须
显式扩展StartFact/object domain，不能让单代假设悄悄变成多代授权。

BootServiceSet的Device initial handle只允许出现在boot-critical driver root：一个root最多一个，PM
genesis和SYSTEM MM root均禁止声明。该限制同时存在于D125 machine profile构造与SoS semantic verifier，
不能靠producer约定；多个物理设备必须拆为多个driver root并显式进入root DAG。

这仍不是完整生产启动闭环。聚合体中的 `BootGenerationLedger` 还处于 Empty，RootProcessSpec、
assembler 普通进程 LaunchAuthority 铸造、SYSTEM MM 的真实 ResidentPage/PageAuthority、pager trap 与
MM endpoint，以及旧 POC runtime 的 C7 原子删除尚未接入；因此当前 legacy
`create_process`/`exit_process` 只作为冻结回归路径存在，不能补写
ExecutionContext、初始 capability 或 BootServiceSet 角色。formal ABI 机制已经是
唯一目标语义，后续不得为早期 QEMU 证据再增加第二 dispatcher 或兼容桥。

入口由 manifest 显式声明行为，不靠包类别或文件名猜测：

| 入口 | 执行语义 |
|---|---|
| command | 运行一次，返回或 trap 后进入 D90；通常由前台调用者等待 CompletionRecord |
| service | 初始化完成后显式提交 Ready，随后才允许发布 endpoint；停止时先 Draining，再进入 D90 |
| library/component | 只能作为 RuntimeCode/content dependency 使用，不能直接从 `/bin` 启动 |

服务端点还有独立的 `Private -> Published -> Draining -> Withdrawn` 状态。`Live` 只说明进程已经开始执行，不代表服务已经 Ready，也不代表 endpoint 已 Published。系统对外区分：

- `Started`：StartCommit 已发生；
- `Ready`：应用/服务显式完成初始化；
- `Completed`：D90 已完成资源注销、finalize 和 CompletionRecord 发布；它不隐含Process槽已复用，槽还要等待上一节的受信completion ack。

### 2.18.5 BootGeneration 物化事务与 PM-first 线性化

SoS 到达本节之前，HiveBase 已经从同一 signed source 的全局唯一
`KernelBootstrapPlan + KernelImageBytes` 物化当前 kernel，并以
[`KernelBootstrapAbiRevision=1`](../../interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md) 的
VS-Bare状态完成一次正式 entry。该事实只产生 HiveBase-private
`KernelBootstrapReceipt/ExecutionRecord`，不产生 BootRoot、MemoryObject、StartPermit 或 Native
handle；SoS 必须从下面仍存活的 source 独立重算 kernel pair digest，不能把“我已经在执行”当成
当前 kernel 与 generation 一致的证明。

`SemanticallyVerifiedBootBundle` 仍借用 boot-reserved source，不能在 source lease 撤销后
充当运行期状态，也不能直接铸造任何 authority。HiveBase→SoS handoff 必须把 exact bundle
buffer 作为 boot-only、只读、不可被普通 VU 映射且已停止相关设备 DMA 的 source lease
保持到全部 root resident materialization 完成；真实性 receipt 只证明“曾经验证过哪些
bytes”，不能代替这份存活租约或阻止验证后的 TOCTOU。
source lease 的内核可见身份固定为
`(boot_attempt, physical_slot_generation, source_lease_epoch, bundle_bytes, bundle_digest)`；
`source_lease_epoch` 由 HiveBase 当前 boot handoff authority 单调铸造，不来自 slot，防止同一
buffer/range 撤销后复用造成 ABA。真实性 receipt 与 source lease receipt 必须在 attempt、
slot generation、长度和 digest 上全等，任一不等都不得进入 capacity preflight。
在 HiveBase 内部，从 mutable selected source 到 sealed source 之间还存在更短的 backing
substitution 边界：payload verifier只能接收实际 `BootSourceReservation`，生成的
`VerifiedBootSlot` 必须携带该 reservation 的单调内存 epoch；seal必须move并复核同一 epoch。
因此“相同长度、相同声明 identity”不能把已验证的 source A 替换成未验证的 source B。这个
reservation epoch只约束本次运行的物理 backing，不写入持久格式，也不能替代下述
`source_lease_epoch = boot_attempt`。
v1 不另设一份无法从掉电状态恢复的 source-epoch ledger：每个已 durable commit 的 attempt
最多铸造一份 lease，并固定 `source_lease_epoch = boot_attempt`。同一 attempt 不能因重读
buffer 而重铸；需要重读时先提交新的 attempt。若未来一个 attempt 确实需要多个并存 source，
必须先升级线级状态和持久高水位契约，不能在内存中临时加计数器。

这里的 `boot_attempt` 不能由内存计数器、SoS 或 slot header 临时生成。D123 要求 HiveBase
先从 `BootMachinePolicy` 唯一选择 exact block resource，严格认证 A/B并恢复双页
boot-control state，再把递增后的 attempt、Candidate attempt 与 exact InFlight 写入 inactive
control page并 durable flush；只有该提交成功后才允许形成 authenticity/source receipt。
D124 把该 production flush具体收窄为现代 VirtIO MMIO Version=2 上成功完成的
`VIRTIO_BLK_T_FLUSH`；Version=1、RO或缺少 FLUSH不能启动 NORMAL，也不存在兼容 fallback。
该提交本身按非阻塞`WRITE -> retire -> FLUSH -> retire -> durability receipt`事务推进；WRITE
完成不能先增加内存`last_boot_attempt`，任意通用trait/fake I/O回调也不能生成production
`CommittedBootAttempt`。只有绑定exact resource、policy、inactive full-page digest、queue epoch与
两次request id的receipt通过`BootControlAuthority`全等复核后，InFlight才同时成为本次运行期事实。
control CRC 只负责 torn-write recovery，不能替代 slot signature；无 platform monotonic
counter 时也不能宣称抵抗离线整盘 replay。
Clock v1 直接把这份已经durable commit的非零`boot_attempt`经checked conversion用作本代唯一
`ClockEpoch`，不再增加第二份clock ledger。由于Native ABI的ClockEpoch是`u32`，HiveBase只允许
`boot_attempt <= u32::MAX`；达到上限后的下一次attempt必须在slot认证、source lease和private
handoff之前拒绝，SoS的InventoryBound仍独立复核这一宽度。禁止截断/取模，否则约四十亿次启动后
旧deadline会重新变成可比较值。HiveBase授予SoS kernel读取machine counter的权限只提供ticks；
若本attempt内counter连续性失证，当前generation失败并通过新的durable attempt取得新epoch，不能
在运行中的generation内静默轮换。
SoS ledger 还必须持久保留本次 boot attempt 已消费的 source epoch 高水位：rollback 只清除
当前 generation，不回退高水位；后续 `begin` 必须拒绝小于或等于高水位的 lease，并把尚未
消费的 source 原样返还给 handoff owner 处理。相同 bundle/slot 的重读也只能以更大的新 epoch
开始，不能靠 local generation id 递增掩盖旧 lease 重放。

SoS 同时把唯一需要长期保留的事实归一化为有界 `BootGenerationBlueprint`：exact
bundle/provenance digest、kernel plan/image object index+digest、kernel ABI/revision、root role、
direct StartAfter mask、四类 root object digest、package
digest，以及 mapping/handle/resident page/endpoint 的 checked resource requirements。
blueprint 不复制 executable bytes、不保存磁盘 offset、不保存 RawHandle/ObjectRef，也不是
第二份 loader 或策略权威；其所有字段仍由 exact bundle digest 统摄。容量预检可以只读
blueprint，但页复制、清零与 seal 必须通过仍借用 exact source 的
`BootGenerationMaterializationSource` 完成，禁止 source 释放后再按磁盘 offset、包名或
QEMU loader 重取“同一个”镜像。

kernel pair 不进入下述 root capacity、resident 或 handoff 账本；它只参与 generation/root-set
operation digest，并由 HiveBase terminal preflight 与仍 live 的 exact kernel execution record
全等核对。随后只有一个 kernel-private `BootGenerationMaterialization` 事务可以消费 blueprint。这里的
`BootGenerationMaterialization<'source, 'ledger>` 只是同时借用 source 与 ledger 的短生命周期
事务视图，用来保证验证输入在 root 物化期间仍然存活；它不拥有 MemoryObject namespace、
layout registry 或 resident accounting，也不是第二个内存权威。真正跨越全部 root、持有并
最终移交这些可写状态的唯一 owner 是 single-generation `BootRootMaterializer`：

该短事务的生命周期也是正式安全不变量。在 ledger 从 `Empty` 进入
`BlueprintDerived` 之后，任何可恢复的错误都不得丢弃唯一
`BootGenerationMaterialization`；否则 ledger 已占用且 source Rust borrow 无法重建，会形成
既不能重试也不能产生 exact rollback receipt 的死状态。production 路径因此必须分成
两个连续且不可插入第二 authority 的阶段：

1. 先完成 bundle/semantic 验证、production 静态 ceiling、resident budget、key 输入和
   materializer capacity 的全部 effect-free admission，再以 ledger `begin` 作为本地唯一提交点并
   把 live transaction 返回给唯一 boot coordinator。`begin`之后不得再发现可预检的静态
   容量错误。
2. coordinator 持续持有该 transaction，再执行 exact `BindGeneration` 与本地
   materializer/resident/gateway 发布。Bind 请求或回执不确定时，HiveBase 必须以同一完整
   request bytes 返回同一 tombstone response，coordinator 在不 drop transaction、不重铸
   generation 的前提下重试。本地 authority 发布所需的全部可失败检查必须在
   `InventoryBound` 入账前完成；入账后只允许不可失败的原地初始化与发布。

第一次可能覆写 SBH1 control mailbox 的 exchange 发生前，coordinator 必须把完整
`SourcePresented` 4 KiB page 复制到 kernel-private `[u8; 4096]` snapshot。`begin`、
`BindGeneration` 及后续 terminal correlation 只能从这份 caller-owned snapshot 重新 parse
digest-verified view，不得跨 exchange 保留指向 live control aperture 的 slice/view。这不是新的
持久状态；snapshot 与 live materialization transaction 一样由唯一不返回 coordinator 的栈作用域持有。

这是同一 stack-owned coordinator 的分段 API，不新增持久 coordinator 实体、恢复线程或第二份
source owner。对于已经进入 `SourceReleasePending` 的请求，可恢复事实继续由 ledger 中的
joint receipt 承担；对于更早的相位，live transaction 本身必须保留到 resident commit 或
exact local rollback 完成。

```text
SemanticVerified
  # 前置：HiveBase exact KernelBootstrapExecutionRecord live，SoS 已独立复核 kernel pair
  -> BlueprintDerived         # SoS 已铸造 local BootGenerationId；尚未物化
  -> InventoryBound           # HiveBase exact Discovered -> Bound receipt 已入账
  -> RootViewsUnpublished     # 全root Staged token已在首个PTE前转成唯一lease并移交ledger
  -> CapacityReserved          # generation/root/process/thread/AS/permit/page/object/handle 全量
  -> RootReceiptsComplete      # 逐 root 回执齐全；联合 resident 回执尚未提交
  -> SourceReleasePending      # 联合回执已持久化，source borrow 已消费；等待 HiveBase 撤租约
  -> RootsMaterialized         # HiveBase exact release ack + inventory Frozen 已提交；仍不可调度/不可被 VU 观察
  -> PmHandoffSealed           # 仅在全部 PM StartCommit preflight 成功后进入；内部不可观察
  -> Active(PM Started)        # PM table/endpoint/facet/ledger 完成后，首 Thread 最后 Ready
  -> Unhealthy(PM StartFailed) # 任一 PM preflight 失败：从 RootsMaterialized 直接进入，不伪造 handoff
  -> Active(MM StartedNotReady)
  -> Active(MM InitializationPending -> retry)*
  -> Active(MM HandoffCommitted + Ready) | Unhealthy(MM process loss/HiveBase cancel)
  -> Active(other root Ready mask) | Unhealthy

rollback side branch:
  RootViewsUnpublished
    -> RootViewsRollbackPending # PTE/attachment已关闭、lease已全部消费；本地capacity/scrub/finalize tail未闭合
    -> InventoryBound            # materializer已Retired且全部本地owner归还；才允许重新物化
```

上图描述单 VM v1 source closure。M1 双 VM [source v2](../../interfaces/storage-formats/m1-boot-source-v2.0.md)
把**成功**的 `SourceReleasePending -> RootsMaterialized` 前置收据限定为本 VM
resident closure、借用/aperture 关闭与本地 InventoryFrozen 的联合 terminal；HiveBase 继续
保留同一父 source 的 normal 借用，直到两个本地 closure 都结束才物理释放。SYSTEM PM
不等待 normal 启动或父 source 释放。失败仍走分型 rollback ack +
`BootInventoryFailedReceipt`，只清 ledger，不得 Frozen/RootsMaterialized/交 PM；未借用的
normal 在整代失败时只由 HiveBase 做 unused abort。新 terminal 需 exact operation 或
rollback digest、相应 root-set 或零字段、workspace/VM kind、source epoch 与 local digest
全等；不能拿旧 v1 整份 source release receipt 代签本地收据。

`RootViewsUnpublished`不是“可以启动”的别名，也不是第二份fault registry。它只表示ledger已经接住
每个root唯一的move-only lease，而root receipt、联合resident receipt与调度可见性仍不存在。
`RootViewsRollbackPending`同样只是一条关闭态：进入它以后不能再走resident commit、source release、
freeze、PM handoff或重新消费lease；失败重试只能继续同一个materializer cleanup tail。只有全部lease
槽为空、materializer本地journal已清空并进入`Retired`、lifecycle capacity与AddressSpace owner均已
归还，ledger才回到`InventoryBound`。因此不会在旧root仍占资源时开始第二次物化，也不会把外部
scrub暂时失败误写成已经完成的rollback。

这条 rollback side branch 只属于尚未发生 boot-root start attempt 的纯 prepublication 事务。
一旦 PM、MM 或其它 root 已进入 `StartCommit`，或者 boot-start composite 已为它提交
`StartFailed` terminal identity，关闭者就切换为现有 kernel-private BootGeneration failure
coordinator；不得再把 generation 塞回 `RootViewsUnpublished/RootViewsRollbackPending`，也不得调用
generic materializer rollback 兜底。这里不新增第三个持久 owner：materializer/ledger journal仍只提供
expected set、exact lease 与 rollback provenance，HandleTable、Endpoint、WaitCore、handoff、
MemoryControl、machine facet、Device 和 D130 authority分别提供真实 typed closure。

`PmStartFailed`同样服从该规则。PM自身虽然没有进入Live，但PM start attempt已经产生exact terminal
identity；其余root仍可能持有BootStaged table、Prepared publication permit、Unpublished Endpoint、
typed producer与已经发布的StartPermit WaitSource。failure coordinator必须先对整代这些事实做全量
无副作用预检，再以不可失败尾逆序终结未启动permit/source、销毁endpoint wait source、typed-route
table abort并归一化producer，随后才允许进入D130 unpublished closure。任一permit为Consumed表示发布
已经获胜，必须改走published D90；Vacant/Retired或代际漂移没有本次有界事务的exact witness时一律
fail closed，不能按“已经清过”跳过。`MmStartFailed`包含Live PM、Published Endpoint与started bit，
只能先走published D90和整代terminal closeout，永远不得回到这条prepublication分支。

`CapacityReserved` 必须按最终随机 placement 真实持有 SYSTEM VU roots 的
Process/Thread/AddressSpace/
LaunchAuthority/StartPermit、InitialHandleTable、Endpoint、MappingRecord、ResidentPage 与
VM leaf reservation；`PreparedLeafReservation` 本身就是 exact page-table path/leaf-ledger 的
线性事实，禁止再补一个无法由 authority 证明的 `page_table_pages` 计数。持久 audit capacity
属于 AUDIT-1 自己的 authority gate，在其正式接入前不得向 boot capacity receipt 填常量冒充
已预留。只统计 bundle bytes、mapping 数或 free-count snapshot 均不构成容量证明。页复制、清零、seal、
PTE 安装、AddressSpace seal、StartPrepare 和初始 grant staging 都发生在未发布 transaction
内。任一步失败必须逆序撤销 attachment/PTE、scrub/recycle 私有页、D90-finalize 已创建 draft、
归还全部 reservation，再使 generation slot 推进或退役；不能留下可重试的半物化 root。
最后一份逐 root receipt 只允许把 ledger 推进到 `RootReceiptsComplete`，不能提前使用
`RootsMaterialized` 这个名字。随后 materializer 对全代 actual resident/page/object/handle
事实做一次 canonical 重查，生成并持久化 boot-resident materialization receipt，同时消费
Rust 层的 source borrow，进入 `SourceReleasePending`。receipt
必须绑定 local generation、boot source lease epoch、bundle digest、逐 root 四类 object digest、
最终 placement/layout digest、resident page/attachment identity 与已 scrub/zero/seal 的结果。
回执完成后才可请求撤销 source lease 和 boot reader；撤销尚未确认时不得 PM handoff。
回执不是 capability，不允许由 VU、PM 或磁盘字段构造，也不能用“重新 hash 当前磁盘 bytes”补造。

HiveBase 必须把 source release 作为持久、exact-idempotent 操作：幂等键至少是
`(BootGenerationId, source_lease_epoch, bundle_digest, operation_digest)`；其中
`operation_digest` 必须同时绑定 kernel plan/image object digest 与 canonical SYSTEM root receipt
set。terminal request 必须另外携带 canonical `root_set_digest`，使 HiveBase 能从仍 live 的 exact
bootstrap receipt重建kernel binding并独立重算operation；只收到最终摘要而没有root-set输入时不得
关闭source。rollback的root-set字段必须为零。相同请求重放返回
同一 release receipt，任一字段不同都拒绝。SoS ledger 在 `SourceReleasePending` 保存联合回执，
即使第一次调用方丢失返回值或 transaction view 被释放，也能恢复同一请求继续重试；只有 private
handoff 返回的 release receipt 与原 lease 的 attempt、physical slot generation、epoch 及联合
回执四元组完全相等，才原子进入 `RootsMaterialized`。此后 ledger 中保留的 source lease 只是
provenance，不再拥有 buffer lifetime。不同 release receipt 不能推进状态，同一 receipt 重放
幂等成功。失败回滚与成功 release 必须分型：本地 materializer 完成 journal scrub/D90/
authority reclaim 后产生绑定 actual cleanup counts 的 `BootGenerationRollbackReceipt`；HiveBase
再以 `(BootGenerationId, source_lease_epoch, bundle_digest, rollback_digest)` 持久幂等消费
source，返回独立 `BootBundleSourceRollbackReceipt`。两份回执全等核对后 ledger 才能原子
清空。不得拿 `root_set_digest` 冒充 rollback digest，也不能在 HiveBase 回执失败时先清 ledger。

成功 release 与 inventory freeze 是同一 boot-private gateway 事务的联合提交，不存在“source 已
关闭但 inventory 仍可由另一路径补 Frozen”的兼容中间入口。HiveBase 在任何 mutation 前同时预检
source closure、同一 local `BootGenerationId` 的 `Bound` binding、machine policy/resource digest、
protected ranges、FrameLedger accounting、resource classifications、仍 live 的 exact
boot-workspace/G-stage/kernel execution record 与 operation-id floor；随后先
执行不可失败的本地 source close，再提交 `Bound -> Frozen` 并返回 source release receipt 与
inventory-freeze receipt。SoS 只有两份回执与 resident receipt/binding 全等时才进入
`RootsMaterialized`。PM handoff 的 all-authority preflight 必须再次核对同一 generation 的 Frozen
receipt；PM 不是可绕过 inventory 的启动特例，未 Frozen 时零修改失败。

SoS 不能只用 Bound receipt 和 final response 推导该 Frozen receipt。内核必须在覆写 mailbox、敲响
private doorbell 前保留 digest-verified terminal request snapshot，返回后联合验证
`Bound response digest -> request correlation -> request digest -> response correlation`，并逐项核对
sequence、operation/root-set 或 rollback digest 与全部 binding facts；缺少任一环都保持
`SourceReleasePending` 或进入失败清理，不能凭 phase、裸 source ack 或兼容旁路推进。

root lifecycle 容量是所有 mapping/resident reservation 的前置 barrier。materializer 必须先按
canonical root index 接管每个 exact Building AddressSpace，再在同一个 lifecycle authority 中
占住真实 Process、首 Thread、StartPermit、LaunchAuthority 槽，核对目标 Process 的唯一
InitialHandleTable 为空且容量覆盖 signed `initial_handle_count`，并让 production publication 占住
同代 Process/Thread 槽。只有全部 root 都完成这一步，materializer 才从
`LifecycleCapacityOpen` 进入 `CapacityOpen`，开始预留 mapping 和 page。后一个 root 容量不足
会使整个 generation terminal-failed；已经接管的 AddressSpace 和前序 root reservation 不退给
调用方零散处理，只能由整代 rollback 逆序归还。

这一阶段的槽状态是 kernel-private `BootReserved`，不是 Draft/Prepared，也没有 ProcessHandle、
RawHandle 或任何可供 PM/VU 观察的 StartPermit。普通 lifecycle query、Close、StageHandles、
StartCommit、exit 和 wait 路径必须对它 fail-closed。boot 不得为了复用普通 StartPrepare 而伪造
caller Process、PM HandleTable 或 GrantSnapshot；唯一目标 InitialHandleTable 已经随真实 Process
槽被排他占住，后续 boot-only staging 只能在线性消费这些 exact reservation 时填充它。

Boot root 的 LaunchAuthority deadline 也不能从 bundle 或 PM 补造。语义验证时，machine
`BootRootPolicy` 为每个 exact `(root index, role)` 返回非零的相对
`launch_timeout_ticks`，并把它固定进 blueprint/root-input digest。全部 layout seal 完成后，
materializer 从唯一受信 BootMonotonic producer 取得同一份 `(now, clock_epoch)`，再对每个
root 执行 `now.ticks.checked_add(timeout)`；任一溢出或 producer 失败都发生在第一个
`BootReserved -> Prepared` mutation 以前。生成的绝对 deadline 进入 root-specific
LaunchAuthority，后续 StartCommit 继续走普通 authority generation、revocation、ClockEpoch、
deadline 与 ABI/class 重查，不设置无限期限，也不增加 bootstrap 跳过检查的分支。

RootImagePlan的root-local策略不再允许在handle/provider graph尚未解析时先调用旧
`allows_image_plan(header, startup)`。semantic verifier必须先解析全部root的完整
`RootImagePlanView`、经`validate_image_bytes`得到的exact `StartupDataHeader`、`InitialHandlePlanView`、
resolved Endpoint graph以及每root DMA/non-DMA Endpoint bulk slices，再在任何`BootRootBlueprint`或
materialization source projection发布前执行一次authority-free联合门。它继续逐root将startup
revision/NoEnvironment/EntryContractId与MachineBootRootProfile exact compare。NORMAL C3 graph必须有且
仅有一个`SOSRANDM` provider，同一root必须恰有一个direct/nondelegated `SOSENTSR` client指向canonical
rng provider；任意孤立、缺失或重复的SOSRANDM/SOSENTSR都整代拒绝。联合门再检查该root的
SystemSecret/Ordinary mapping tuple与唯一transfer例外；kernel不硬编码role/index，VERIFY deterministic
provider使用另一test BootGeneration/profile，policy也不产生新的长期authority。任一root失败都使整个
semantic result不可见。

初始 handle 采用相同的“验证一次、按 exact 事实物化”的原则。semantic verifier 在受保护
source transaction 内为每条完整 signed `InitialHandleIntent` 生成 machine-approved grant
template；policy 回调必须以 `trust_policy_epoch`、`grant_policy_revision`、root index/role、
handle index、target/source/interface、plan digest、rights、operation budget、delegation depth
这一完整 request 为输入，并返回有限 relative BootMonotonic window。这个
`SemanticallyVerifiedBootBundle` 只是短事务验证
事实，不是长期 receipt、ledger 状态或可转移 capability；在 source release 前，实际
`InitialGrantDigest` 与 root materialization receipt 必须接替它成为可审计事实。

当 semantic 结果与受保护 source lease 合成 materialization source 后，供 producer 消费的
短期 approval 还必须绑定 exact `boot_attempt`、physical slot generation 与
`source_lease_epoch`。Rust lifetime 只限制普通代码中的借用存活期，这组三元组则负责拒绝两个
同时存活、bundle digest 相同但 source transaction 不同的 approval 被交叉使用。

grant approval 是 exact-or-reject。signed plan 的 rights、operation budget 和 delegation
depth 必须逐字段得到 machine policy 的完整批准；kernel 不得在 staging、StartCommit 或
资源不足时静默缩权、截断预算、降低 delegation depth 或更换 resource/interface。任一字段
未批准、policy epoch/revision 漂移、intent 交叉绑定不一致、relative window 为零/无限，
或 checked-add 不能产生绝对 deadline，整代在第一次 mutation 前拒绝，assembler 必须重生
成装配图。`allows_handle_plan` 之类的布尔许可、bundle 签名或 root role 许可本身都不是
handle 铸造权。

materializer 不重新读取或求值可变 policy；这样做会把 semantic verification 与实际 grant
之间引入 TOCTOU。它只消费已固定的 policy template，并从一次 trusted
`(BootMonotonic ticks, clock_epoch)` snapshot 为每条 handle 的 relative window 做
checked-add，随后由对应 object authority 绑定 exact ObjectRef 与 current RevocationStamp，
形成最终 `GrantCeiling`。即使 RootStartPermit 或 BootMemoryHandoff 的 wire
rights/budget/depth 为零，也必须有非零且有限的 deadline。任何 epoch 错误、overflow 或
authority 绑定不全都要求整代零修改失败，不能运行时降级协商。

同一 snapshot 还必须产生本代所有 root 的 LaunchAuthority deadline；launch 与 initial
handle 不允许各自采样、使用不同 ClockEpoch。materializer 在任何
`BootReserved -> Prepared` mutation 前遍历完整 canonical root/handle 集并完成全部
checked-add，只把每槽 absolute deadline 保存在自己的短期 journal 中。journal 同时保存并重查
source lease 的 `boot_attempt`、physical slot generation、`source_lease_epoch`；只比较 bundle
digest 或 lease epoch 都不足以把两个独立 boot transaction 区分开。deadline journal 既不是
grant，也不能越过 source release；后续 producer 只能取回对应槽的 exact deadline，不能再次
读取时钟或改写 window。

approval 到 `GrantCeiling` 的合成只允许发生在 materializer 的 typed producer 方法中：它
重新绑定 exact source transaction 与 plan 槽，从 signed intent 原样复制 rights、operation
budget、delegation depth，并取回该槽预计算的 deadline；随后对应 object authority 才能补入
actual ObjectRef/current RevocationStamp。capability-table 的 `PreparedBootInitialHandle`
构造器不审批 policy，它只能消费这一上层合成结果。全代 producer preflight 失败时，尚未进入
`BootStaged` 的 owned reference 必须逆序交还原 authority；已经 staging 的项只能走 exact
table abort，二者不能混用。

`BootMemoryHandoff` 是首个接通这条链的 source kind：materializer 以 actual registry receipt、
MM root draft Process/role/prepared LifecycleEpoch 调用专属 handoff authority 铸造唯一线性对象，
再把其 current revocation 与 approved exact bounds 合成 prepared handle。该对象不执行 retain；
未 staging 的失败归还会推进 handoff object generation，并由 boot-generation high-water 禁止同代
重铸。这个接线不构成其它 source kind 的 fallback：Process/StartPermit、Endpoint 与 machine
facet 必须分别具备自己的 exact authority 后才能进入同一 composite。

`ProcessSelf` 与 `RootStartPermit` 都从 lifecycle 的 exact `BootRootLaunchDraft` 解析，但引用
生命周期不同，不能共用一个“无状态观察 handle”适配器。`ProcessSelf` 必须等于目标 root 自己的
Process ObjectRef；其 revocation authority 由 exact Process generation 与 kernel-minted
LifecycleEpoch 构成，Prepared -> Live 不改变 stamp。该观察权不拥有 Process 寿命，未 staging
归还、prepublication table abort 和 D90 table teardown 都只消费观察，不得据此退出或回收
Process；Delegate 仍由 signed depth（当前 boot plan 固定为 0）拒绝。

每个 non-PM root 的 `RootStartPermit` 则保持线性，lifecycle authority 内部记录唯一观察相位：

```text
BootUnissued
  -> BootReserved(exact PM Process)     # typed producer 已交付，RawHandle 尚不存在
  -> BootPublished(exact PM Process)    # PM StartCommit 的同一发布线性点
  -> Consumed | Aborted
```

producer 只允许把 source root 的 exact Prepared permit 预留给同代 PM draft；重复预留、把 PM
自己的控制 permit 装进自身表、跨 generation/root 替换或 owner 不匹配都零修改拒绝。
`BootReserved` 的 grant revocation domain 是该 permit 保存的 exact LaunchAuthority generation，
current epoch 必须从 authority 真值读取；authority revoke/epoch 推进因而会使 StartCommit
preflight 失败。全代 producer 或 prepublication staging 失败时，只能执行
`BootReserved -> BootUnissued` 并恢复 materializer 对 draft 的独占，随后才做 launch handback；
它不能伪装成“最后 observation 消失”而提前 terminal-abort child。PM table 正式发布时，
必须在同一个不可失败 StartCommit gate 把对应 permit 标成 `BootPublished`，不能先发布 RawHandle
再补记 owner。此后 Close、PM D90/table teardown 或最后 Move observation 丢失必须进入
lifecycle-aware terminal abort；普通 object router 不得把它降级成 no-op release。

Endpoint initial handles 必须按完整 signed graph 物化成“每个 `resource_key` 一个对象”，而不是
provider/client 各建一个 Endpoint。materializer 先按 canonical provider intent 预留 exact
Endpoint slot 和 signed `resource_units` 队列上限；该对象的首个外部 reference 交给 provider，
每条 client intent 再通过同一 EndpointAuthority `retain` 取得一个独立 reference。provider/client
的 interface id/revision、resource key、source root 和 queue units 必须逐字匹配；client grant
可以有自己的 rights/budget/depth/deadline，但 ObjectRef/current revocation stamp 必须与 provider
对象相同。任一 client 解析或 retain 失败时，按 canonical producer 顺序的逆序 release 回收全部
已取得 references；最后一份释放同时销毁 unpublished Endpoint 与 WaitSource。

signed `resource_units` 是该 Endpoint 的实际 queue capacity，不是只用于容量统计的提示；运行时
queue-full 必须按这个 per-object ceiling，而不是编译期 arena 最大值判断。Endpoint 的 boot root
grant revocation domain 由 EndpointAuthority 从 actual Endpoint ObjectRef/generation 铸造，磁盘、
assembler 和调用方不得自报 `RevocationStamp`。Endpoint publication fact 则分层固定：provider
Process/package/workspace 来自 exact boot draft；interface id/revision 来自 provider intent；
operation-set、invocation-policy 与 trampoline profile 由 machine policy 对完整 provider grant
request 返回；profile 同时必须携带非空、canonical 的完整 invocation rule set，该集合进入
BootServiceSet policy digest 并随 semantic proof 冻结，materializer 不得在启动时重查可变
profile。materializer 必须先向 exact-generation immutable registry 原子安装全集并取得
`PolicySetSeal`，publication permit 再把该 seal 与 actual Endpoint、provider 和 draft 共同密封；
仅有 operation/policy 裸 ID 的 profile 不得进入生产发布。StartCommit 消费 permit 时必须把 seal 的
exact `PolicySetDigest` 一并固化进 Endpoint Published 状态；后续 dispatch 从 registry 得到的 digest
与该值不全等时，在产生任何 IPC effect 前 fail closed。Endpoint
在 source 仍受保护时，materializer 必须把该 profile、actual Endpoint 与 move-only provider
`BootRootLaunchDraft` 密封进现有一次性 `PublicationPermitArena`；不得把 profile 裸抄到一个
source-release 后仍可任意复用的配置表，也不得伪造尚未 Live 的 `SealedCaller`。Endpoint 在 root
materialization 阶段仍为 Unpublished；只有 provider StartCommit composite 对 publication
做完整无副作用 preflight 后，才与 Process Live/StartFact/ledger root-start 在同一不可失败 gate
发布并取得 internal publication reference。这样 PM 可以预持 client observation，但 provider
正式发布以前 Invoke 仍 fail closed。

`HiveBaseGateway` 与 `BootMonotonicClock` 是 machine authority 的 **root-bound view**，不是
Endpoint、well-known handle，也不是把底层 HiveBase/时钟 authority 直接交给 VU。semantic
verifier 只对 exact signed intent 冻结非零 `operation_set_id + facet_policy_id`；磁盘上的
`resource_key`、interface、rights/budget/deadline 仍是需求，profile 也仍不是可调用对象。实际
producer 必须再把 profile 与 exact BootGeneration、bundle、boot attempt/physical-slot/
source-lease epoch、root index/role、Process ObjectRef、prepared LifecycleEpoch、
InitialHandlePlan digest/handle index 以及本代唯一 ClockEpoch 合成 machine-facet binding。任一
字段缺失、profile 为零或 source transaction 不一致，都必须在任何 `BootStaged` mutation 前
整代失败。

两种 view 使用不同 ABI object type 和不同 revocation authority：gateway 是
`HandleType::HiveBaseGateway`，clock 是 `HandleType::Clock`；接口 revision 决定各自操作 schema，
不能因为都由 machine authority 产生就共用 dispatcher 或 rights domain。每条 intent 铸造一个
绑定目标 root 的 view，不按相同 resource key 在不同 Process 间共享 ObjectRef。M1 view 只有随
initial table 移入的一份 owned reference；authority 拒绝 retain，所以 same-process Duplicate、
Delegate、Borrow 均无法复制它，跨 Process Move 即使保留 handle 也必须在调用时因 owner
Process/LifecycleEpoch 不匹配而拒绝。需要向普通服务分发功能时，由持有 view 的 SYSTEM root
建立受策略约束的 Endpoint，而不是转交 machine view。

machine view 在 producer/staging 阶段仍是 Prepared，不能执行 machine operation。后续 root
StartCommit composite 必须用同一 gate 把 exact StartFact、InitialHandleTable snapshot 与 binding
全等重查，再使该 root 的 view 可调用；不得先让 VU 获得可用 gateway/clock，再事后补 lifecycle
绑定。prepublication rollback 则在 lifecycle draft handback 前按 target-slot 逆序 release view，
推进其 object generation；同代 materializer 已进入 terminal failure 后禁止重铸。clock view 的
ClockEpoch 必须等于生成全部 launch/handle deadline 的那一次 snapshot，不能另采一次时钟。

BootMonotonic Clock v1 不是 generic machine facet。其 signed intent 必须精确声明 interface id
`[0x534f_5342_4d43_4c4b, 1]`、interface revision 1、仅 `ReadNow` right bit0；machine profile
必须精确选择 operation-set `0x534f_5343_4c4b_0001`。boot plan decoder、semantic verifier 和
facet mint authority 分别执行 shape、policy、runtime binding 三层拒绝，不能让错误 Clock intent
先占用 resident/lifecycle 资源后才在最后一次调用中失败。v1 operation 1 `Now` 使用 zero request
deadline、无 descriptor/inline/attachment；zero 只用于打破“读取 now 前先构造 deadline”的循环，
不绕过 capability 检查。dispatcher 必须从当前 Live `StartFact` 取得 exact Process/LifecycleEpoch，
再重查 Clock handle、`ReadNow` grant、revocation、operation budget、active facet 和 ClockEpoch，最后
返回与上述检查共用的同一 kernel-owned `(ticks, ClockEpoch)` snapshot。Prepared、跨 Process、旧
LifecycleEpoch、错误 operation-set 或错误 ClockEpoch 均无副作用拒绝；禁止检查后重读 timer。

`Device` initial intent只适用于BootServiceSet中的boot-critical driver。它与machine view相同之处是
disk只能声明需求，不同之处是最终对象仍是普通driver-local `HandleType::Device`，由既有
DeviceAuthority拥有。signed record固定symbolic resource key、Device v1 interface、exact rights与
budget；D125 profile按exact plan digest/record index固定platform-resource digest、class/isolation和
activation revision。semantic proof每个root最多保存一份这种profile，避免把最大root×handle矩阵
变成内核栈上的隐性容量；需要多个boot-critical设备时使用不同driver root。普通post-boot设备仍走
resource-service activation，不受这个限制。

Device producer在source materialization期只允许向既有DeviceAuthority预留最终object slot/generation；
该`BootReserved`状态保存authenticated intent/profile与driver draft identity，不含PhysicalDeviceId、lease
或binding。它以最终Device ObjectRef和authority-minted revocation进入BootStaged table，随后绑定同一
`InitialHandleTableSnapshot`；reservation同时绑定boot attempt、physical slot generation、trust-policy
epoch、source lease epoch与Device interface id，因此source closure receipt可以封存完整table，而不伪造
物理设备权威，也不把同digest的另一次启动误认为同一事务。

唯一物理激活线性化点是source closure之后对应driver的BootServiceSet StartCommit composite：它从exact
BootStaged object、其reservation、Frozen inventory、root StartFact和sealed table形成private activation
plan，先用read-only `ResolveResource`按digest取得唯一PhysicalDeviceId并核对class/isolation/interface，
再使用kernel-minted gateway operation取得exact lease。随后本地不可失败提交把同一Device slot原地
`BootReserved -> Live`，并一起发布initial handle、D90 device obligation、root ledger fact和
Process/Thread；table snapshot和ObjectRef均不改变。Process Ready
必须最后发生。ambiguous gateway commit只能按同一operation读取或撤销，不得另租设备；任一本地
preflight失败不得调用HiveBase。这个联合owner现在由typed materializer producer、
`BootObjectRouter`、post-MM root start composite和既有DeviceAuthority共同组成：materializer不再用
`BootDeviceAuthorityUnavailable`挡住整代，而是要求调用方显式交入唯一DeviceAuthority；缺少这份
authority就没有可调用的producer/start路径。legacy runtime仍没有资格构造该owner，不能给driver一个
ambient HiveBaseGateway、固定MMIO映射或先启动后伪报Ready的兼容桥。

boot device operation由本代唯一、持久floor初始化的device-operation allocator铸造；它与普通
post-boot activation使用同一单调命名空间。`ResolveResource`是无副作用查询；查询结果通过本地
shape/policy核对后，composite必须先把operation与exact `PhysicalDeviceResolution`一起写入
`BootReserved`，再发出第一个PrepareLease。这个写入是恢复owner的线性化点：失败重入读取reservation
中的原operation与原resolution，不得重新解析后改写旧attempt、新铸造编号或让调用方覆盖。

如果HiveBase按保存的resolution交付完整grant，则本地余下步骤必须已经被preflight证明不可失败；如果grant读取/abort结果
模糊，generation保留同一reservation、operation及gateway reconciliation owner，禁止普通producer
rollback释放Device slot。其他operation在恢复完成前全部零副作用拒绝。只有HiveBase对同一operation
返回“exact abort已经terminal”的`StalePermit`，或本次调用已确认abort成功，才能清除reservation中的
operation；前者允许随后铸造新operation，后者按原启动错误处理。这个边界不增加新的长期BootGeneration
phase：它是driver StartCommit内部可恢复子事务，但启动scheduler必须保存并重试该owner，不能把
`ProviderDead`转换成普通StartFailed或继续启动依赖root。

这里还存在一个很短但不能忽略的本地崩溃窗口：HS lease已经取得，Device slot已经原地变成Live，
但是Process/Thread publication尚未完成。DeviceAuthority因此暂时保留原Boot reservation provenance，
并拒绝retain、release和普通table teardown；exact retry会从同一个ObjectRef识别“lease已提交但
StartCommit未发布”，跳过第二次租用，再进入同一个不可失败publication half。只有这半段把Device
provenance清除、D90 `device_reclaim_required`置位并发布ledger/Process/Thread后，该Device才变成普通
driver-local对象。`Close(StartPermit)`和PM child sweep都必须先检查这个pending publication标记；命中时
只能报告reconciliation required，不能把外部live lease当成未发布reservation释放。不可失败半段内部也必须
先固定内核Process Live fact和D90 obligation，随后才清除Device boot provenance，production Process/Thread
publication仍然最后发生。
同理，恢复重试时重新执行的lifecycle、Endpoint或machine-facet preflight如果发生漂移，也不能进入普通
terminal cleanup；这时外部lease已经可能存在，只能保留同一个table/operation owner。后续恢复器可以修复
本地authority后重放publication，或者在实现exact Device revoke事务后先关闭lease再terminalize，但不能
直接假设“preflight失败”等于“设备没有租出去”。

producer composite 的正式相位为
`LaunchDraftsPrepared -> InitialHandleProducersPrepared -> InitialHandlesStaged`。第一步先创建
全体 provider Endpoint/publication permits，再按 canonical `(root_index, handle_index)` 产生
ProcessSelf、RootStartPermit、provider/client Endpoint、HiveBase/clock machine views 与
BootMemoryHandoff reservations；所有 target table 此时仍为空。随后必须先对每个 root 的完整
table 做无副作用 preflight，全部成功后
才按 root 顺序执行不可失败 BootStaged commit，并从 actual table 取得非零
`HandleTableSnapshotId`；MM handoff 只能在这一提交之后绑定该 snapshot。任何 producer 或 table
preflight 失败都把本代标成不可重试的 launch-draft failure：先预检全部 publication permit 与
lifecycle observation 回收，再撤 permit，最后按 root/target 的严格逆序归还 client/provider
Endpoint reference、machine-facet view、RootStartPermit observation、ProcessSelf observation
和 handoff。只有这张表重新为空，page/layout/launch handback rollback 才能继续。generic object、
Endpoint 或 well-known handle 不能替代任一 typed producer。

`LayoutsSealed -> LaunchDraftsPrepared` 是一个 **整代事务**，不是逐 root 可观察状态。
materializer 必须先用同一份 BootMonotonic snapshot 对全部 canonical roots 做无副作用
preflight；任一 root 失败时，所有 lifecycle 槽仍保持 `BootReserved`，全部
AddressSpace 仍保持 `InitialLayoutSealed`。每个 preflight plan 只能由下列 exact 事实组成：

- capacity token 中已预留的 Process/Thread/StartPermit/LaunchAuthority/AddressSpace 与
  LifecycleEpoch；
- signed RootImagePlan 的 ABI、ExecutionClass、entry/stack/TLS bundle-local index 与
  offset，经 materializer object registry 解析出的 actual MappingId；
- randomized layout 选出的 final InitialSpOffset；
- signed BootExecutionContext 的 SYSTEM WorkspaceId/WorkspaceGeneration，加上 materializer
  本地铸造的 exact package instance；
- InitialLayoutSeal 中的 LaunchOperation/AssemblyRevision/pager/seal digest；
- policy-relative timeout 与受信 clock snapshot checked-add 得到的 AbsoluteDeadline。

全部 preflight 成功后，materializer 才在同一个 lifecycle gate 中逐项执行不可失败 commit：

```text
AddressSpace InitialLayoutSealed -> DraftBound(exact Process)
Process      BootReserved        -> Prepared(exact image/context/permit)
Thread       BootReserved        -> Created(exact Process/ExecutionClass)
StartPermit  BootReserved        -> Prepared(BootServiceSet issuer, plan, authority snapshot)
LaunchAuth   BootReserved        -> Occupied(scope, drafts_remaining=0, staged=0)
```

这一步不创建 RawHandle，不安装 ProcessHandle/StartPermit observation，不伪造 caller table、
PM table 或 coordinator；production Process/Thread 槽继续保持私有 `Reserved`，直到正式
StartCommit。每个 root 的 move-only `BootRootLaunchDraft` 只是 journal witness，唯一真值仍在
lifecycle authority、production reservation 与目标 Process 的唯一 InitialHandleTable。

在 InitialHandleTable seal 和 PM handoff 前发生整代失败时，必须先把 draft 安全交回，再回滚
页面。handback 只接受 exact BootRoot draft、quiescent target table、尚未 Live/PM handoff 且
production reservation 仍匹配的状态；它原子执行 `DraftBound -> InitialLayoutSealed`、
`Process -> StartFailed(address_space=None)`、`StartPermit -> Aborted` 并撤下 production
launch reservation。随后必须走正式 D90：声明 `StartFailed`、记录空 HandleTable 回执、
finalize Process/Thread/StartPermit、归还 draft budget，再关闭该 root 的空闲
LaunchAuthority。只有 D90 完成后，materializer 才能用 sealed-layout rollback 和既有 page
journal 拆除 Mapping/PTE/resident/backing；D90 不得同时回收同一 AddressSpace，避免双重撤销。

这里的 capacity 不是一个“我看过 free count，应该够用”的数字回执，而是各 authority 中
已经被当前 generation 占住的真实槽。最小实现固定为四类线性 reservation：

- lifecycle root reservation 同时固定 exact Building AddressSpace、Process/Thread/
  StartPermit/LaunchAuthority identity、kernel-minted LifecycleEpoch、唯一 InitialHandleTable
  容量和 production publication 槽；它不发布对象，也不产生第二张 handle table；
- lifecycle 在 exact Building AddressSpace 的 canonical mapping slot 中保存
  `PreparedMappingSlot`；Prepared slot 参与 id、overlap、guard 和容量检查，seal、protect、
  unmap 必须拒绝它；
- `ResidentPageAuthority` 把 exact page slot 从 `Vacant/Reclaimed` 推进为 `Reserved`，铸造
  当前 generation 的 `ResidentPageId`，普通 register 必须跳过该槽；
- `VmCore` 以 `PreparedLeafReservation` 建立 exact page-table path 并占住 sparse leaf-ledger
  slot，但不需要 GPA、不写 leaf owner、也不置 PTE `V`。同一 root 后续页自然复用已经存在的
  reserved path，不同 root 即使 GVA 相同也分别计数。

所以不再增加一个只记 table/page 数的第二 capacity authority，也不让多个 range 各自在旧
snapshot 上签“足够”。逐页真实 reservation 本身就是全代可累加的容量证明；任何普通 map、
register 或 AddressSpace mutation 都无法偷走已经占住的槽。reservation token 不得
`Clone/Copy`，abort/commit 必须消费 exact token，不能在提交时重新 prepare。

这些 token 只保存在现有 `BootRootMaterializer` 的内嵌固定容量 journal 中。journal 是 storage，
不是 authority，也不向调用方返回整代大数组：materializer 通过
`init_from_transaction(MaybeUninit)` 原地初始化；root journal 保存 exact AddressSpace 与
non-`Copy` launch-capacity token，page journal 以 `phase[] + facts[MaybeUninit<_>] + resident[] +
pte[]` 保存每页状态，操作时一次只把一个 token `take/ptr::read` 到栈上。journal 容量来自正式
boot profile；在铸造对象或 backing 前必须证明 root Process/Thread/Permit/Authority/table
容量已经全批占住，且 `blueprint.resident_pages` 同时不超过 journal、Resident slots、VM leaf
和全部 Mapping slots 的真实 ceiling。每页最小状态为：

```text
Empty
  -> CapacityReserved { mapping_slot, resident_slot, leaf }
  -> Materializing { backing_operation, final_content_policy }
  -> ContentReady { typed content receipt consumed }
  -> InstallPrepared { resident_install, prepared_page_map }
  -> Published { resident attachment, live PTE }
  -> RollbackPrepared { prepared_page_unmap, prepared_resident_release }
  -> Detached { PTE/leaf owner/shootdown closed, resident attachment released }
  -> ScrubReadyDetached
  -> Empty
```

对应的 mapping journal 不能在页发布前偷换成正式 record：

```text
CapacityReserved -> RecordPrepared -> Live
Live -> RemovalPrepared -> Removed -> Empty
```

`RecordPrepared -> Live` 只发生在该 mapping 的最后一页已按顺序提交之后。反向的
`Live -> RemovalPrepared` 会占住 exact Building AddressSpace 的 canonical slot，同时拒绝
新的 construction reservation、seal、protect 和 ambient unmap。同一整代可以持有多个
removal token，但 construction 与 removal 两种方向绝不混合。

resident slot 自身的状态必须与这条 journal 对齐：

```text
Vacant/Reclaimed
  -> Reserved
  -> Materializing
  -> Live(OwnedInitialized | VerifiedImmutable)
  -> Live(InstallPrepared)
  -> Live(Attached)
```

`Materializing` 是正式状态，不能省略。`ResidentBackingReceipt` 只证明 HiveBase 交付了一块
fresh-exclusive backing 和 exact backing operation，不证明内容已经清零、复制或 immutable。
普通调用点不得选择 `ResidentPageSource`。唯一 trusted content gateway 在受限写窗口内执行
整页 zero、exact source slice copy、tail zero、digest verify 和 write-window revoke，然后产生
不可伪造、一次性的 `ResidentContentReceipt`。它至少绑定 exact generation/source lease epoch、
ResidentPage/backing operation、MemoryObject/object page、root/mapping/page ordinal 和内容操作；
结果只能是 `OwnedInitialized`，或者带 digest/seal epoch 的 `VerifiedImmutable`。

这点对于 `SealedImage` 特别重要：它的最终 share 可以是 `ReadBorrowed`，但是 fresh backing
只能先停在 `Materializing(final_share=ReadBorrowed)`，直到 copy、tail zero、digest 和关闭写
窗口全部完成后才进入 `Live(VerifiedImmutable)`。不能为了复用现有入口先谎称 `Private`，也
不能让调用点直接构造一个 `VerifiedImmutable` backing receipt。`PrivateImage`、
`ZeroedPrivate` 和 `Stack` 在同一个 gateway 后进入 `Live(OwnedInitialized + Private)`。

完成 content 后，resident authority 消费 exact content receipt，VM 再把
`PreparedLeafReservation + ResolvedResidentPage` 绑定为 `PreparedPageMap`。随后
`prepare_initial_install` 只接受非 Fresh 的 Live page，并把 exact attachment plan 与 PTE plan
一起留在 journal。全代所有 root/page 都到达 `InstallPrepared` 后，发布半段不允许再出现
allocation、lookup-based prepare、可失败 digest 或依赖 `expect` 的容量判断；canonical commit
顺序固定为：

1. mapping slot 保持 Prepared，不先对 seal/query 暴露 Live record；
2. 每页先提交 resident attachment；
3. 再提交 leaf owner/attachment ledger，最后写 PTE `V`；
4. 一条 mapping 的全部页发布后，`PreparedMappingSlot -> Live MappingRecord`；
5. 全部 mapping Live 后才建立 `InitialLayoutSeal` 和 root materialization receipt。

prepare 失败时没有 PTE `V`、没有 resident attachment、没有 Live MappingRecord。materializer
按 journal 逆序执行 `abort_leaf_reservation -> abort resident slot/content/backing -> abort
mapping slot -> release objects -> abort BootReserved launch capacity -> abort empty Building
AddressSpace`。launch abort 的只读 preflight 若失败，必须把 exact move-only token 原样退回
journal，不能丢失恢复权；launch capacity 全部归还后才能释放 AddressSpace root/ASID。已经到达
`RootsMaterialized`、但尚未
handoff 的 generation rollback 是另一条 live cleanup：先为全代所有页 effect-free 准备 exact
`PreparedPageUnmap + PreparedResidentRelease`，全部成功后才统一提交；每页顺序固定为清
PTE/parent、完成必要 shootdown ACK、释放 leaf ledger，再释放 resident attachment，最后由
trusted gateway scrub/revoke 并凭 `ScrubbedResidentReceipt` 推进 page generation。任何一步都
不得按 ResidentPageId 重新猜 attachment，也不得在 commit 中重新 prepare。

这个 live cleanup 不是把每条 mapping 各自拆掉的循环，而是一个全代 barrier：

1. 先为全部 Live MappingRecord 占住 exact canonical removal slot；
2. 再为全部页准备 exact `PreparedPageUnmap + PreparedResidentRelease`，此时 PTE 仍全部
   live，leaf attachment 只处于 `Retiring`；
3. 任一 mapping/PTE/resident fact 不匹配，就先退回当前 token，再按 page→mapping 逆序
   abort 已准备前缀；整代回到原封不动的 Published 状态；
4. 全部准备成功后，逆序提交 PTE/parent invalidation→shootdown→leaf owner release，
   紧接着提交 exact resident attachment release；一条 mapping 的全部页均已撤下后才删
   Live MappingRecord；
5. 一旦开始第 4 步就不再返回 Published。gateway scrub 暂时失败时保持
   `Detached`，下次从 exact 逆序页继续 scrub/recycle，不重建 PTE/unmap/release token。

回滚回执的 page/mapping/object/root-launch/AddressSpace 实际释放计数和 digest 必须在
materializer 中单调累计；digest 必须绑定每个 root 的 Process/Thread/StartPermit/
LaunchAuthority、LifecycleEpoch 与 AddressSpace identity。已完成的 detached page 或已归还的
root lifecycle 槽不能因后续 scrub/AS release 失败而从最终回执消失。

`PagesPublished -> LayoutsSealed` 同样是整代 barrier，不允许逐 root 做“检查一个、立即 seal
一个”。materializer 先用自己 journal 中的 exact MappingRecord 对全部 Building AddressSpace
做 record/PTE 核对，再让 lifecycle 为每个 root 产生 effect-free
`PreparedInitialLayoutSeal`；所有 token 均成功后，才在同一 lifecycle mutation gate 内不可失败地
提交全部 `Building -> InitialLayoutSealed`。token 只是对当前 authority 状态的单次提交计划，
不预留第二份 layout authority，也不允许越过该 mutation gate 保存或转交。

Boot seal 的 `MappingSetDigest` 只能由 lifecycle 对 canonical mapping set 重算，materializer
必须以全零占位请求，不能自报 digest。M1 的 `seal.generation` 与 root-scoped
`LaunchOperationId` 取当前 local `BootGenerationId`，`AssemblyRevision` 取 authenticated bundle
的 `generation_sequence`；后续 boot-only StartPrepare 必须复用这些 exact 值。由于每个 root
持有独立 LaunchAuthority，LaunchOperationId 的去重域是该 authority，不是跨 root 的全局数字。
`pager` 必须是 exact `(generation, role)` 的 `BootWired`，entropy quality 来自已固定的 placement
plan。每个 C3 boot root 必须有独立的 RO+NX sealed StartupData mapping/range，并以
Startup ABI revision 2 进入 seal；headless root 使用 canonical `NoEnvironment`，所以 Env mapping
显式为 `None`。不能用 entry/code mapping 冒充 StartupData，也不能因无 argv/env 而省略 128-byte
header。

sealed-but-unbound generation 回滚先对全部 exact seal 做只读核对，再一次撤销为相同
MappingRecord/PTE 集的 Building 状态，并立即复用上述 live cleanup。若 mapping/PTE/resident
removal 的全量 prepare 随后失败，必须先 abort 全部 removal token，再用 journal 保存的 exact
seal 恢复所有 root，返回时仍是完整 `LayoutsSealed`；一旦开始撤 PTE，则继续遵守 Detached
单向清理规则，不再恢复 seal。

当前实现边界已闭合到整代 `LaunchDraftsPrepared` 及其回滚，并已在任何 page/mapping
reservation 前为全部 root 占住 actual Process/Thread/LaunchAuthority/StartPermit/
InitialHandleTable 与 production publication 容量。materializer 使用一份 trusted monotonic
snapshot 完成全部 root 的无副作用 preflight 后，才把所有 `BootReserved` 槽和 sealed
AddressSpace 原子推进为上述不可见 lifecycle draft；clock unavailable、deadline overflow 或
任一 root 验证失败都不会推进任何 root。反向路径先把整代 draft 交回，再逐 root 完成正式
`StartFailed` D90 和 authority close，全部成功后才允许 seal/live page cleanup；D90 completion
重放是 exact-idempotent，不能重复释放 Process/Thread/Permit。

生产 resident 提交入口不能把 backing gateway、layout entropy decision 或 BootMonotonic
作为调用参数暴露给 orchestrator。当前唯一 production-shaped 入口固定使用同一
`ProductionBootGenerationState` 中随 materializer 一起原地发布的 resident exchange；在 SYSTEM
Entropy Service 尚未存在的 boot phase，它由入口主动选择并记录 `DegradedNoEntropy`，而不是先尝试
某个 approved source、失败后静默降级。`ClockEpoch` 只从 exact `InventoryBound` 的 durable
`boot_attempt` 做 checked-u32 投影，ticks 只读 HiveBase 已向该 formal VS 授权的 machine counter
view；host 不能合成 production time。可替换 gateway/entropy/clock 的通用入口只在 host test
编译，用于 fault injection，不构成另一条生产 authority。这个闭包目前仍未被 `formal-c3` raw
entry 调用，因此它证明的是生产调用面的权威收束，不代表完整 BootServiceSet 已经可启动。

当前 materializer 已把 signed InitialHandlePlan 通过 typed producer graph staging 到每个 exact
unpublished Process table，并由唯一 trusted receipt bridge 对 object registry、每条 live
MappingRecord、每页 resident identity/GPA authority fact、backing/content operation、content
digest/policy/seal、最终 placement/InitialLayoutSeal、完整 lifecycle identity/context 与非零
InitialHandleTable snapshot 做 canonical 重查。bridge 的所有检查先完成，随后才在
`BootGenerationMaterialization` 的独占 ledger borrow 内原子记录
`CapacityReserved -> RootReceiptsComplete -> SourceReleasePending` 并消费 Rust source borrow；
因此失败不会留下可观察的 ledger 前缀。它仍必须等待 HiveBase release ack 才能宣称
`RootsMaterialized`。回滚继续先经 D90 撤销 unpublished lifecycle draft，再复用同一组
seal/live cleanup primitive，最后以 materializer cleanup receipt + HiveBase source rollback
receipt 联合清账，不能增加第二条页表撤销路径。

handoff 时只移交已经消费完 prepared token 后形成的 compact live facts、namespace high-water、
layout/resident accounting 和 rollback-closed digest；`MaybeUninit` journal、content write window
或可继续 commit 的 token 不能越过 `BootMemoryHandoff`。这保证接管的是一个已经闭合的内存
世界，而不是一袋仍能由 kernel 继续推进的半事务。

最终 placement 使用无权威 `layout-core` 机制，但 layout authority 不因此进入 kernel
通用路径。`BootRootMaterializer` 是 SYSTEM MM 尚未 Ready 时唯一的 genesis layout sealer，
并且只能处理当前 blueprint 的 unpublished `BootWired` roots：它为每个 exact
`(generation, role, AddressSpaceId, LayoutGeneration)` 建立独立有界 registry，把 root 的
RootImagePlan 约束、最终 MappingRecord、双侧 guard、entry/SP/TLS 和 entropy quality 一并
固定进 materialization/layout receipt。`layout-core` 不能选择 boot entropy、扩大允许窗口、
铸造 MemoryObject/MappingRecord 或签发 seal；这些仍由 boot transaction 持有的 typed
lifecycle/MM/page/object reservation composite 决定。无 approved entropy 时只能产生并记录
`DegradedNoEntropy` placement。

每个boot root的允许窗口与最大stack随机padding只来自已经通过machine-policy核验的
`MachineBootRootProfile`，并在source仍受保护时进入该root的source-independent blueprint。
production materialization入口不得再接受一份调用方提供的全局`BootLayoutPolicy`；formal-c3、
QEMU machine文件和host fixture也不得绕过profile另行硬编码窗口。当前root可以恰好使用同一数值，
但policy和seal仍逐root绑定，以免未来某一root扩大地址窗口时把其它root的安全边界一起扩大。

RootImagePlan 的 `placement_group` 是不可拆的相对布局单元。genesis sealer 先计算每组包含
内部空洞和 guard 的 checked reservation span、组内最大声明 alignment，再把整组交给
`layout-core` 选址；每个 mapping 的最终 base 只能由 group reservation base + signed
relative offset 得到。stack 必须独占一组，双侧 guard 参与组间 overlap；禁止逐 mapping
随机后尝试“修回”相对位置，也禁止把大于 4KiB 的 alignment 静默缩成页对齐。placement
plan 只是未发布 transaction 内的中间事实，不是 MappingRecord、InitialLayoutSeal 或
capacity receipt；MemoryObject/page/charge/PTE authority 全部提交后才可形成最终 seal。
RootImagePlan 的 `InitialSpTopOffset` 同样只是上界约束：boot layout policy 固定非零、
16-byte-aligned 的最大随机 padding，sealer 从同一 exact domain stream 选择 padding 后才产生
最终 `InitialSpOffset`。entropy source unavailable/retired 必须原样失败；只有 authority 明确
返回 `DegradedNoEntropy` 才能走可复现 stream，不能把 source 故障偷偷转换成降级启动。

MM root 的 StartCommit 只使其进入 `StartedNotReady`，不能自动取得 boot object 状态。
BootServiceSet 的 InitialHandlePlan 必须恰有一个 `BootMemoryHandoff` intent，且 machine policy
只允许它出现在 exact SYSTEM MM root；materializer 据此向该 root 的 sealed initial table
staging 一个线性 handoff object。它采用渐进绑定，不能在 StartCommit 前猜测或预留全局
`start_commit_sequence`：

1. generation-local handoff authority 先铸造唯一 owned reference，固定 exact
   `(BootGenerationId, SYSTEM MM role, MM Process generation, prepared lifecycle epoch,
   materialization registry snapshot digest)`；
2. 该 reference 随完整 signed InitialHandlePlan 进入 MM 的不可见 `BootStaged` table 后，
   authority 再固定由 exact target table 计算的非零 `HandleTableSnapshotId`，此时才成为
   `Prepared`；
3. MM 的 boot StartCommit preflight 同时固定 lifecycle commit plan、ledger root-start plan 与
   handoff arm plan；不可失败提交先形成真实 `StartFact`，再把同一 object 原子推进为
   `Armed(exact StartFact)`，其中 sequence 只能取自该 fact；然后登记 ledger，最后才允许初始
   Thread 被调度；
4. unarmed、错误 Process/lifecycle/table/registry binding、旧 object generation 或不同
   StartFact 任一字段的 handoff 一律拒绝。失败的 StartCommit 不消耗 sequence，也不能留下一个
   猜测 sequence 的 Prepared object；仅 sequence 相等不能替代 Process/Thread/AddressSpace/
   lifecycle/context/layout seal/ABI/issuer 的全等核对。

PM 只能按 DAG 启动该 object 已固定的 MM，不能接收、代理、复制或重定向 handoff。普通
capability retain、Restrict、Duplicate、Delegate、Borrow 与 generic Close 均不适用于它；
prepublication rollback 只能由 materializer composite 释放 exact owned reference。
handoff authority 还必须保存单调 boot-generation high-water；无论 release 发生在 Minted、
Prepared 还是 Armed，都不得为同一或更旧 BootGeneration 重铸替代 object。新的 object 只可能
属于更大的 generation，并使用推进后的 object generation。

D127 为同一 MM root 的 sealed InitialHandlePlan 另外要求唯一
`BootHandleSourceKind::MemoryControl`。它不是 handoff 的第二个引用：materializer建立独立的
Prepared、root-pinned runtime control object，binding固定同一generation/root/MM Process/
LifecycleEpoch/AddressSpace与InitialHandleTable snapshot。boot semantic verifier必须证明
MemoryControl和BootMemoryHandoff intent恰好各一个且同root，不能由PM、磁盘resource key或普通
Endpoint补出。联合MM Ready gate在handoff consume和registry接管后才激活MemoryControl并绑定
registry digest/control epoch。materializer在source lease仍存活时把完整已验证bulk typed profile、owner
root policy-set digest和producer gate解析出的exact initial Endpoint ObjectRef，一次移交同一个Prepared
control；Ready按root复算canonical policy-set digest并以完整profile-binding digest激活、写入ledger，随后
materializer retirement擦除临时source副本，不给MM registry或另一个resolver保留第二份runtime权威。
Ready前所有runtime operation均拒绝。MM退出时由generation/lifecycle
closure撤销它，不能借普通Close或transfer绕过清理。

该 closure 不是 ordinary started-root D90 的一个隐式分支。ledger 必须拒绝 SYSTEM MM 进入通用
root-loss route。Ready MM的专用D90先由ledger选择canonical MM并读取已提交的完整MemoryControl
Ready事实，再证明D90 attachment snapshot中的唯一type20对象与该事实一致。新事务要求control为
exact Active；重放要求exact Revoking，比较完整StartFact、InitialHandleTable、registry、ControlEpoch
和DMA/bulk profile digest，不能只看phase。MM控制撤销与非PM共用的fault/lifecycle/WaitCore冻结、
Endpoint Closing、canonical wait batch、ledger termination组成一个不可失败提交尾段；全部重校验
都在`Active -> Revoking`以前完成。MM持有的其他provider client不会因此被关闭。

Revoking后的pager/device/layout/IPC闭包与最终Retired/finalize仍是显式后续门，Committed handoff
保留原事实。MM已StartCommit但未联合Ready时是另一条Prepared-control/Armed-handoff路径，不能
伪造Active事实或借普通root gate进入。PM首事务只清未启动child并提交PM D90；后续kernel
continuation必须处理这个仍已启动的MM，且在typed资源闭包以前保留其authority。

MemoryControl v3 的 production dispatcher 只能是同一 runtime owner 内的短生命联合门。入口先要求
BootGeneration ledger=`Active`，再从 current Process 的 Live `StartFact` 证明它是本代 exact SYSTEM MM；
随后从该 Process 唯一 HandleTable 解析 type-20 capability；`MemoryControlAuthority` 返回的 Active fact
还必须与 ledger 在 MM Ready 时持久化的 fact/digest 全等，联合重查 object generation、完整 StartFact、
InitialHandleTable、registry digest 与 ControlEpoch。descriptor 中的
AddressSpace `(slot,generation)` 只是要操作的目标 selector，不是调用者身份或 authority；任何字段都不能
替代 current MM + active control 的双重证明。Prepared/Revoking/Retired control、pre-Active/Unhealthy
generation、非 MM caller、旧 raw handle 或不同 lifecycle epoch 均在读取 descriptor 前无副作用拒绝。

六项operation共用immutable Buffer descriptor：kernel在control grant/right/deadline/budget与Buffer
grant/revocation/长度验证后只复制一次 canonical little-endian words，再解码
canonical `MemoryControlRequest`。`Project`、`PublishPinnedDmaWindow`和`PublishBulkBufferWindow`的
operation budget分别等于layout page count、DMA profile page count和bulk profile page count；
Cancel/Observe/Acknowledge各为1。Project只把MM已选择且
page-aligned的GVA reservation投影进exact Live
AddressSpace，不创建 PTE、不选择物理地址；Cancel 只终结尚未被 Device composite 消费的
`DeviceReserved`；Acknowledge 只消费 exact `Released` tombstone 并推进 reservation generation。
Observe 是 lost-result recovery 的唯一只读面，必须从 lifecycle 中同一 generational slot 返回
`DeviceReserved | Prepared | DeviceLive | DeviceClosing | Released`，后三个非终态映射状态同时返回 exact
DeviceAttachment `(slot,generation)` 与 nonzero mapping id；不得从 caller payload补填这些事实。
Project/Cancel/Acknowledge 成功返回零 payload，Observe 返回 canonical 三个 observation words。
`PublishPinnedDmaWindow`只允许exact started-not-ready boot driver和machine policy批准的完整
`ZeroedPrivate` mapping：它从import registry与resident authority解析页面，重算当前
`InitialLayoutSeal` digest并核对每页BootGeneration/root/mapping/page/source-lease identity，以该driver已经绑定的唯一
`DeviceGenerationOwner`完成backing pin，再在MM HandleTable容量已经预留的前提下铸造同一DmaWindow
Buffer并返回provider-local handle/GVA/length。相同generation/driver/request/profile重试返回同一object；
gateway或result不确定保持原journal，不能改用新的pin、Buffer slot或mapping。MM随后只能通过
SystemMemory Reply以DelegateExact转交这个object，不能读取它或替driver BindDma；相同op5重试只能返回首次
签发的同一个MM local handle和原absolute grant，禁止再次占槽或滚动续期。
底层pin/Buffer publication现已用不可见slot reservation闭合上述lost-success窗口，并删除receipt后置mint
旁路；恢复身份同时固定generation、driver、request、profile与HiveBase workspace。联合入口本身把Active
MemoryControl封存的完整profile与exact Device、boot mapping/resident、`Live DeviceGenerationOwner`和MM
HandleTable发放放入同一短事务，host production-shape证据必须覆盖容量先验失败、profile/request漂移、
Device close/replacement及lost-success重放。只有raw boot已把同代Device owner推进到`Live`且SYSTEM MM持有
Active MemoryControl时op5才可达；`Vacant`/`Armed`、Prepared control或普通root调用均fail closed。

op6只接受SYSTEM MM已经在自己的registry封存的provider
`VirtualLayoutReservationId + GVA`；owner只由authenticated SystemMemory caller和profile解析，provider只由
profile引用的InitialHandlePlan Endpoint client target slot及live publication解析。该slot是sealed
HandleTable本地身份，不是handle record ordinal。kernel联合核对owner resident mapping、provider
LayoutWindow/guard/overlap、双方StartFact、Endpoint generation、mode与rights。完整profile、owner root的
policy-set digest及target slot对应的exact initial Endpoint ObjectRef已在Ready时封存进唯一MemoryControl；
op6不接收第二份runtime policy。它要求owner当前slot仍为Occupied、含Invoke grant且ObjectRef全等，
Close后以新Endpoint复用同slot不能重定向profile。provider仍只从该exact Endpoint的live route派生，不复制
第二份route权威。在同一事务中只发布`MappingPopulation::CustodyLatent`的
provider MappingRecord reservation和普通Buffer；provisioning阶段不得安装provider PTE，也不得提前限制
owner。真正的owner限权与provider PTE只由后续exact Endpoint invocation custody事务原子完成。失败不得留下
半边reservation或handle。provider MappingId固定由reservation raw值派生并位于`>=2^32`的runtime域；
普通/initial mapping只允许较低域。相同请求只能恢复第一次的reservation/GVA/ObjectRef、唯一MM handle和
原absolute grant，MM不能在lost reply后重选地址或滚动续期。kernel-private production-shaped composite已
闭合这些机制；formal router在唯一runtime aggregate尚未联合借入policy/Endpoint/resident owners前仍显式
fail closed，不能由静态resolver或crate-private旁路宣称production可达。

SYSTEM MM不得为op6建立独立reservation allocator。Device与bulk共享同一generation-local slot/generation
namespace；bulk request高水位记在owner root，range与双侧guard记在provider layout。首次请求只允许
`Vacant -> Projecting -> Reserved`，其中Reserved必须同时固定provider reservation/GVA与首次返回的
MM-local Buffer handle。普通Device Observe/Cancel/Acknowledge不能接收bulk purpose，M1 bulk只在整代teardown
时回收。这样相同request丢失回复只能恢复同一对象，不会通过另一个allocator产生reservation或handle ABA。

所有 meta Close/Restrict/Duplicate 继续拒绝 MemoryControl；D90/recovery 不得借 ordinary dispatcher 推进。

production kernel 的 crate 边界不能改变上述所有权。`BootRootMaterializer`、
`BootMemoryHandoffAuthority` 与 import-window journal 必须作为同一个 opaque boot 子状态原地存放在唯一
`ProductionRuntimeAuthority` 中；这个子状态只是既有 authority/journal 的物理封装，不是新的授权实体，
也不得提供 whole-owner、raw token 或 materializer registry accessor。大尺寸 materializer 只能从已验证的
`BootGenerationMaterialization` 直接在最终静态存储中初始化，不能先在 boot stack 构造再移动；初始化失败
保持该槽未发布，Live materializer 则只能经完整 handoff 或 typed teardown 退役。

formal `BootMemoryHandoff::ImportWindowDescribe` 路由只允许借用该 opaque 子状态、current Process 的唯一
HandleTable、current Live `StartFact` 与 Active ledger generation。它先解析 exact type-32 handle并按当前
BootMonotonic snapshot重查 root-pinned grant/revocation，再让 materializer重新核对 `MmStarted`、exact MM
draft、完整 registry digest、唯一 Armed handoff和 sealed window binding，最后返回描述。该只读路由不因此
获得 Ready、scrub、resident recycle 或 MM registry commit 权威；这些仍必须等待 production HiveBase
resident gateway与MM private-registry adapter加入同一个联合提交闭包，不能用 fixture、synthetic state或
“Describe成功”替代。

SYSTEM MM 通过 sealed initial table 中的 exact `BootMemoryHandoff` 读取 immutable import stream，但
读取数据与提交权威严格分开。stream 由 handoff-owned、bounded、sealed、`RO+NX` temporary import
window 承载；materializer在 MM `InitialLayoutSeal` 前完成 canonical encoding、tail-zero、digest 与
整窗 seal，boot layout再把该窗口只映射进 exact MM AddressSpace。窗口的 GVA 由系统选择，调用方不能提交地址；
它不是普通 Buffer/MemoryObject，不可 transfer/DMA，也不进入被导入的 MemoryObject/MappingRecord/
VirtualLayoutRegistry 语义集合，但其 PTE/resident/source closure进入boot teardown机械journal。
`InitialLayoutSeal v5`单独绑定AddressSpace的唯一LayoutWindow，以及transport window range、mapping generation、schema、transfer digest与source seal，
而canonical import stream排除该transport projection以及任何依赖完整InitialLayoutSeal的摘要，避免
`stream -> projection -> InitialLayoutSeal -> stream`递归。窗口关闭前MM AddressSpace只允许在decision hart
执行；若调度面无法证明这一点，Ready不得用local fence提交。

Native ABI 只定义一次 `ImportWindowDescribe(1)`：Blocking、零 deadline、零 descriptor/attachment/
inline，成功返回 `(window_gva, exact_byte_count, schema_revision)`。调用逐次重查当前 Live MM
`StartFact`、sealed handoff object、`Armed`状态与exact window binding；相同调用等值返回同一描述。
不存在 cursor、逐chunk receipt、`SnapshotRead`、普通user pointer输入或HiveBase ambient gateway。

stream 是显式 little-endian `u64` schema，不复制 Rust `repr`、padding 或 enum discriminant。这里必须
按形成时间分层：预 seal 的 immutable substrate stream 只绑定 generation/source lease/bundle/registry
high-water、actual root/object/page count、root index/role/AddressSpace 与semantic placement/mapping-set
事实、MemoryObject/MappingRecord以及每页resident/content/seal/accounting事实；它不得编码晚于布局seal
才形成的完整`InitialLayoutSeal`、StartFact、InitialHandleTable snapshot或handoff object。否则既会要求
预言StartCommit sequence，也会让MM自身window digest递归依赖自己。其后记录仍按root index、object
slot、resident journal index canonical排序。stream可以包含generation-qualified object locator，但不得
包含GPA/HPA/PTE pointer、rollback token或page-authority MAC。`transfer_digest`是除自身字段外整个
canonical stream的域分离BLAKE3-256；MM与kernel使用同一authority-free verifier。

晚形成的执行事实不被省略，而是换到正确的权威层绑定：`BootImportWindowBinding`的pre-seal seed固定
generation/bundle/source epoch、exact MM role/AddressSpace、system-selected GVA、exact bytes、schema与
transfer digest；同一resident authority中的typed transport page identity再绑定seed digest与page index。
整窗seal receipt固定source seal epoch后，projection进入`InitialLayoutSeal v5`。MM StartCommit的不可失败
auxiliary gate随后用authority-owned `BootMemoryHandoffArmedFact`追加绑定完整StartFact、handoff object、
InitialHandleTable snapshot与registry digest。`ImportWindowDescribe`和Ready commit每次重查这两层全等；
任何一层都不能由MM payload补报。读取发生在Ready以前，因此stream也不携带或预言
`ready_contract_digest`和`import_operation_digest`。

SYSTEM MM v4 的唯一 bootstrap/runtime Thread 直接顺序读取 RO window，用有界 parser 与少量 BootWired
scratch 完成容量、顺序、reserved、digest、W^X、identity/source-policy 全量校验，并构造自己的最终
private candidate registry；它不使用 heap、pager、VFS，也不接收普通 IPC，不为 serialized maximum 固定
预留整份 staging `.bss`。成功后 registry 已位于 MM 自己的最终私有内存，但仍不可被依赖 root发现。
其sealed initial table固定slot 0 ProcessSelf、slot 1 BootMemoryHandoff、slot 2 MemoryControl、slot 3
BootMonotonic Clock、slot 4 SystemMemory provider Endpoint，五者generation均为1。MM在Ready前用Clock、
ProcessSelf Snapshot/Buffer Close及Endpoint短wait验证完整runtime contract；短wait若观察到request，说明
StartAfter/policy错误开放，必须以`RuntimeContract`阶段保持not Ready且不dequeue。Prepared MemoryControl
不得在该预检中提前调用。随后MM用既有 `CurrentExecution::BootRootReady` 提交绑定五槽、SystemMemory
interface/operation set/provider rights与receive window的exact package ready-contract digest。production router 只能从当前 sealed `StartFact` 识别 SYSTEM MM，
解析其 initial table 中唯一 handoff，再进入专用 composite；ordinary Ready helper 继续硬拒绝 MM。

五槽生产输入不由MM二次描述。QEMU C3 machine source现在保存exact `SOSIHPL3` intents：ProcessSelf固定
Native ABI v1 interface与40-byte control-snapshot ceiling，MemoryControl ceiling覆盖SystemMemory允许的
最大页数，Clock与provider各为一单位，Endpoint symbolic resource key和queue容量固定为4；host producer
用canonical writer生成plan bytes与BootObject digest后，在同一次返回中生成按该digest和record index绑定的
五条machine handle policy。Clock record唯一挂MachineFacet，slot 4唯一挂SystemMemory Endpoint policy，
其余三条publication为None。这个产物仍是无权威构建输入；只有在D90 production closure与Entropy真实
Ready/service loop闭合后，C3 exact六根profile进入同一machine-policy digest、bundle签名并由boot verifier
接收，materializer才能据此铸造句柄。

目标producer、shared/runtime wire、MM artifact、machine handle policy与ReadyContract必须以一个无兼容
切片推进到`mm-v4.1 + SOSMMPRO/v1 + MemoryControl v3`：SystemMemory policy完整列出Reserve、Release、
AcquirePinnedDmaWindow与AcquireBulkBufferWindow四项direct Start；旧InterfaceId、operation set、selector、
decoder、alias和双provider必须同时消失。当前shared/runtime/MM/machine producer已经完成这次closed-world
切换，BootGeneration语义门也会把bulk profile的owner mapping、exact非SystemMemory Endpoint client、
provider ancestry与count/digest纳入`BootRootInput v6`。sealed MM import在C3构建为`SOSMMI5`、当前C4正式构建为`SOSMMI6`，并携带
owner/profile、exact Endpoint client target slot与由InitialHandlePlan派生的provider target projection，
MM Candidate把它复制进同一active
registry且不保留source slice。provider runtime reservation ledger与kernel-private op6联合发布机制已经
完成；formal router现通过唯一`ProductionRuntimeAuthority`短生命联合借用Endpoint/Wait、resident、
lifecycle、Buffer与Active MemoryControl，完整machine bulk profile由MemoryControl journal独占而非另设policy
owner。SYSTEM MM AcquireBulk也已从`Unavailable`切换为Projecting/Reserved恢复闭环。这个机制仍只在真实
authenticated BootGeneration完成materialization、MM Ready和相关roots Start后可达；它不能被解释为尚未
闭合的完整raw generation/root graph已经production-ready。
DMA op5在联合
pin/publish composite接入前仍明确fail closed，C3 exact六根profile和driver client artifacts也尚未进入raw
image。Package Store/Identity/Credential/bootstrap assembler属于C4的新exact十根generation，不是补齐C3
driver路径的前置占位。

MM v4 在自己的 BootWired 零页中原地构造有界 private registry：先检查 actual
root/object/page/bulk-profile count，再把 shared verifier 的 owned canonical records填入四个initialized prefix并封存。
它不保留window slice，不复制serialized maximum，也不在bootstrap stack上形成最大临时registry。
Candidate封存后，Ready调用返回普通错误不能触发清空或重新解析，因为同一错误面无法区分pre-close拒绝与
post-close scrub暂时失败；后一状态的window已经永久不可读。此后MM只以同一ready-contract digest等值
重试，成功返回丢失也同样重试。只有parse/build尚未封存时的失败可以清空前缀并从仍开放的window重新开始；
authorized generation teardown则通过D90/AddressSpace closure整体回收，不由MM猜测机械阶段。

这个 private registry 始终属于 SYSTEM MM 地址空间，kernel 不跨地址空间取得其 Rust 引用或写 phase。
exact current MM 发出 `BootRootReady` 即是“同一 Candidate 已封存”的 trusted/fail-stop 声明；
kernel-private import adapter只形成绑定完整 late facts 的move-only提交计划，不复制registry，也不把
调用方digest当成kernel registry证明。最终kernel提交使该MM Process取得语义所有权；syscall成功返回后
MM再把自己的 Candidate marker置为Active。该本地marker只控制服务是否开始处理请求，不是第二个系统
Ready bit；sealed policy禁止kernel Ready以前的请求。Ready线性化后、syscall返回与本地Active marker之间
到达的请求可以留在Endpoint队列，但MM只能在marker发布后开始Receive，不能观察半初始化registry。

该 composite 的 gateway `prepare_import` 只核对“trusted MM 已完成 staging”的 exact current
identity、transfer/ready/import-operation facts并返回kernel-private move-only plan；它不写另一个VU
地址空间，也不声称密码学证明MM内部Rust container。关闭分成安全的两个线性化点：先effect-free准备
整窗unmap/retire，随后不可失败地清除全部PTE并完成exact fence，进入不可重开的
`Closing`（语义上即window closed、awaiting scrub）；这里不另设`WindowClosedAwaitingScrub`状态或第二份
journal。HiveBase此后才按exact backing operation scrub/revoke。gateway失败时MM保持
StartedNotReady、私有candidate registry保留并按同一identity重试，绝不能为了恢复读取而重开window。
`Closing`中每页凭exact scrub receipt、retirement与closed-page fact联合预检后立即回收该页；
未成功页保留原进度，全部页`Recycled`后才进入`Closed`。最终mutation gate才将SYSTEM MM
私有registry变成唯一策略owner、`BootRootMaterializer`永久退役、handoff consumed、BootGeneration记录
handoff digest/sequence，最后发布MM Ready。`ScrubbedResidentReceipt`表示擦除已发生，不能在PTE可读时
预取；仅有scrub receipt或仅有PTE closure fact都不能回收backing。syscall成功结果即使尚未被MM观察，也不存在“Ready但无
registry”的窗口；M1 中 MM 在提交后死亡会直接使 generation unhealthy，不尝试从 kernel shadow
registry 恢复。威胁模型是 trusted/fail-stop MM，不把这条边界描述成 Byzantine MM 证明。

import window 的 1024 个resident-page ceiling是C2/C3 closed-world codec与machine profile的一部分，不是
为当前样例调节的栈预算。现有C3 fixture只使用少量页面，不能据此把上限压到256或512；以缩小协议能力来
掩盖Rust按值搬运，既没有修复所有权模型，也会无依据地收窄后续root graph。close事务必须保持whole-window
effect-free preflight先于首个PTE mutation，但prepared token本身只保存close lifecycle gate、来源phase和
initialized prefix长度等小型元数据。每页`PreparedPageUnmap`直接写入materializer已有
`prepared_page_unmaps`槽，每页resident retire proof直接写入import-window authority已有`retirements`槽；
禁止在返回值、局部变量或新scratch中再复制两组按profile ceiling展开的数组。

close preflight中途失败时，唯一abort路径按exact initialized prefix逆序撤销page-unmap reservation，并清空
上述既有槽；全部preflight成功后才把page phase推进到`ClosePrepared`。`commit_close`从同一槽原位消费证明，
完成整窗PTE clear、exact fence与resident detach后进入既有`Closing`。这不是新authority、恢复phase或旁路，
也不允许把whole-window preflight拆成逐页“preflight后立即commit”：后者会在后续页拒绝时留下半关闭且尚未
进入canonical `Closing`的window。

materializer retirement同样不得用`self.import_window = BootImportWindowAuthority::new()`在栈上构造完整
profile-sized authority再赋值。import-window authority提供只在`Closed`且所有retire/closed-page前缀已消费后
可调用的字段级原位reset，逐字段清空并回到`Vacant`；materializer随后才清除其余shadow journal并进入
`Retired`。原位reset不产生新代事实，不保留旧token，也不能成为重开已关闭window的接口。

materializer 退役不得同时销毁其余尚未启动 root 的唯一启动身份。这里不新增常驻
`BootControl` authority，也不把 lifecycle draft 复制进 SYSTEM MM：source 仍受保护时形成的
`BootRootMaterializationReceipt` 已经把 exact Process/Thread/AddressSpace/LaunchAuthority/
LaunchOperation/StartPermit、prepared LifecycleEpoch、BoundExecutionContext、InitialLayoutSeal digest 与非零
InitialHandleTable snapshot 固定在 `BootGenerationLedger`。每次 StartCommit admission 由 ledger
从该 receipt 派生短生命 root-start plan；lifecycle 随后必须把 plan 的每个身份重新绑定到当前
slot、BootServiceSet issuer/role、permit plan 与 table snapshot，任何漂移都在 mutation 前
`StalePermit`。该 plan 只证明“本代允许尝试启动哪个既存 draft”，不创建对象、不授予映射或
进程发布权。

同理，materializer 的 endpoint/machine-facet journal 只是全代构造与逆序 rollback storage，不能
成为 MM Ready 后 StartCommit 的 lookup authority。长期 Prepared producer 状态分别留在
`PublicationPermitArena`、EndpointAuthority 与 BootMachineFacetAuthority；运行期 composite 必须
从 exact target `BootStaged` table 枚举对象，再与这些 producer authority 做唯一匹配并联合
preflight/commit。完成该接线前，非 PM/MM boot permit 保持 fail closed；禁止为可达性保留
materializer shadow journal、恢复 raw root index 参数或增加用户可见 BootControl handle。

MM Ready 后的普通 root StartCommit 由一个无持久状态的 kernel-private composite 完成。入口只收
PM 当前 handle table 已解析出的 exact StartPermit；ledger 在 Active generation 的 resident roots 中
反查唯一 root，拒绝 VU 自报 generation/role/root index。lifecycle preflight 同时快照该 target 的
完整 BootStaged object sequence；composite 将其中 provider Endpoint 与
`PublicationPermitArena` 对同一 Process 保存的全部 Prepared permit 做集合全等，将 Clock/
HiveBaseGateway 与 `BootMachineFacetAuthority` 对同一 generation/role/Process/lifecycle 保存的
Prepared set 做集合全等。post-MM root 出现 `BootMemoryHandoff` 必须 terminal fail，因为该 one-shot
object 只属于 exact MM root。

Endpoint 的 operation policy 也必须在 source lease 关闭前完成事实迁移。machine profile 中的
`operation_set_id`/`invocation_policy_id` 只是索引，不能替代实际规则；BootServiceSet producer 必须把
canonical operation-policy set 安装进 exact BootGeneration 的固定容量
`InvocationPolicyRegistry`，取得包含完整 BLAKE3-256 digest 的 kernel-private `PolicySetSeal`，再用
该 seal 密封 `PublicationPermit`。ordinary package 由 Assembler 对已验证 package/interface contract
和 exact AssemblyRevision 执行同一过程。policy set 的安装按完整集合原子追加，发布后只读且 M1
只随整代 teardown 回收；Endpoint StartCommit 只消费已绑定 seal 的 permit，不重新读取 disk、包
manifest、provider memory 或“最新版”策略。Boot machine profile、semantic digest 与 materializer
的完整规则安装/联合密封 mechanism 已闭合。registry 的唯一 generation-local owner 固定为
`BootGenerationLedger` 自身，而不是另一个可独立推进的 service/global：成功 `begin` 在 ledger
进入 `BlueprintDerived` 的同一 gate 内按 exact generation 原地构造 registry；materializer 只能
通过其 transaction 访问这一个实例，不能携入自建 registry。pre-publication rollback 只有在 exact
materializer cleanup 与 HiveBase `InventoryFailed` acknowledgment 均已提交后，才与 ledger 回到
`Empty` 同步销毁 registry；transaction drop、source handoff 失败或普通 Endpoint 撤销都不能清空。
`Active/Unhealthy` 在 M1 没有 registry replacement，整代状态只随 reboot/whole-generation
teardown 消失。production Endpoint Start/Send/Receive dispatcher 已完成对 ledger+registry+IPC
authorities、Live lifecycle identity 与 exact Process HandleTable 的联合借用，并在 pre-Active/Unhealthy
状态无副作用拒绝。尚未完成的是 ordinary Assembler 的 effective-set producer、boot Endpoint 向该
owner 的正式 publication，以及同一启动链进入 Active 的 production generation；这些 producer 完成前
现有启动仍没有可调用的 ordinary Endpoint，不能把 dispatcher 接线误报成 IPC 已激活。

成功路径在 Process 可调度前依次不可失败提交 Endpoint publication permit、machine-facet activation、
ledger started bit 与该 StartPermit 的 Terminal readiness，随后才由 lifecycle 发布 Process Live 和
initial Thread Ready。若 ledger admission 已成功而 lifecycle/producer 的后续 preflight 拒绝，则先
消费该 provider 的全部 publication permit、逆序归还 target BootStaged references、解除 PM permit
pin、发布 exact D90 StartFailed fact。Foundation 失败把 generation 置 Unhealthy 并终结所有未启动
permit；WorkspaceSeed 失败保留健康代的 Active，只终结受该失败依赖闭包影响的未启动 permit。
返回的 WakeBatch 必须在释放 scheduler gate 前交付。这个 composite 是事务协调代码，不拥有 ledger、
lifecycle、Endpoint、facet 或内存状态。

这里的“随后”是同一个 StartCommit gate 内的线性顺序，不允许把 readiness plan 带出 lifecycle commit，等
Process/Thread 已经发布以后再补 terminal wake。PM、MM 与 post-MM root 都必须在 auxiliary publication half
中消费 exact Endpoint/machine-facet prepared token、写入 ledger started/StartCommit sequence、提交
StartPermit terminal snapshot 与 WakeBatch，然后 lifecycle 才能执行外层 Process Live / initial Thread Ready。
auxiliary half 不得重新调用可失败的 Endpoint/facet preflight。每个 root 的 Endpoint provider 与 machine facet
都来自同一 canonical InitialHandle 序列，因此实现只能保留一组至多
`MAX_INITIAL_HANDLE_ENTRIES`（当前32项）的root-local publication token；把两类各扩成一组32项，或误用整代
`MAX_BOOT_INITIAL_HANDLES`（当前512项），都既破坏栈预算，也掩盖了同一handle不可能同时属于两类producer的事实。

M1 的 production primitive 必须把这条边界表达成 kernel-private
`BootMemoryImportGateway`，而不是增加一个可由 VU 构造或序列化的 ABI receipt/handle。
gateway 的 prepared receipt 是实现关联的 move-only 类型：普通调用方既不知道其布局，也不能
复制、缓存后转交另一个 Process。真实 adapter 直接从上述只读 import window构造自身private
candidate registry；gateway不跨地址空间写入。kernel在window seal/describe与最终Ready preflight
从唯一materializer重建同一canonical root/object/mapping/layout/resident/accounting stream，拒绝任何
transfer identity漂移；再由 handoff authority 从 exact Armed
object、真实 `StartFact`、registry digest、transfer digest 与 ready contract 派生非零 import
operation digest。该 operation identity 不能由 MM 自报，也不能用计数相等替代逐项事实核对。

提交方法严格分为两半。第一半依次完成 materializer 全量重查、Armed handoff preflight、
BootGeneration MM-ready preflight，最后才调用 gateway `prepare_import`。`prepare_import` 是全门
最后一个可失败操作：失败必须保证 MM 私有 staging 不存在或已由 gateway 自身完整撤销，kernel
侧 materializer/handoff/ledger 均零修改。成功返回后不得再执行可失败操作；gateway
`prepare_import` 不读取 caller pointer，也不返回对 staging bytes 的新 capability；它只为 exact trusted
MM package已完成的 staging 建立最后一个 kernel-local commit plan。`commit_import` 先令 MM 私有
registry 成为唯一 owner，随后 materializer `MmStarted -> Retired`、handoff `Armed -> Committed`、
MemoryControl `Prepared -> Active`；ledger 同时记录 exact import/handoff digest、control activation
digest 与 StartCommit sequence，最后才发布 MM Ready。MemoryControlEpoch由kernel-owned object
generation派生，不接受caller自报；任一此前失败都必须保持control为Prepared且ledger双摘要为零。
materializer 的 Retired 状态必须令查询、rollback、重新导出和再次 import
全部 fail-closed；进入 Retired 前还必须原地清除 object/mapping/layout/resident/initial-handle/
lifecycle-draft 等 materializer shadow journal 及其 initialized-prefix 计数，不能只改 phase 后在
kernel 内保留一份可误用的策略 registry。页表、resident attachment、Process/Thread 与 Endpoint
的机制真值仍由各自 authority 持有，不随 shadow 清除而销毁。丢弃未 Retired materializer 仍是
kernel invariant violation。尚未启动的其它 bootstrap root 由 PM 已持有的 exact `StartPermit`
继续走正式 lifecycle/assembler 启动 composite；不得为了复用 boot draft 而让 Retired
materializer 重新参与编排。

这份 prepared receipt 不是长期 capability。提交结果的重试/恢复只允许通过 handoff authority
与 BootGeneration ledger 中保存的 exact committed fact 做等值观测；不得再次进入 Retired
materializer、再次调用 MM import，或为同一 generation/sequence 铸造替代 handoff。不同
operation/transfer/ready digest 的重放必须拒绝。

普通 `record_root_ready` 必须拒绝 SYSTEM MM root；它只能走上述
`commit_boot_memory_handoff_and_mm_ready` 联合线性化点。其它 root 若依赖 MM，只有 MM 的
handoff/Ready 联合提交后其 StartAfter 才满足。已经发布的 InitialLayoutSeal 不可变，后续
mapping epoch、fault 与 D90 回收由 SYSTEM MM 单独推进；kernel 只保留 PTE/resident identity
等机制真值，不保留可用于重新解释 MemoryObject/layout policy 的第二份可写 registry。

内核的 M1 `BootGenerationLedger` 只维护一个 generation slot，并把 local generation id、
source lease provenance、blueprint、capacity receipt、逐 root materialization receipt、PM handoff、
BootMemoryHandoff state、Started/Ready mask 与 unhealthy 原因放在同一 mutation gate。
ledger 可见 handoff state 只允许 `Absent -> Prepared -> Armed -> Committed`：`Prepared` 不含
start sequence，`Armed` 必须与 MM 的 exact `StartFact` 同一次提交形成；Prepared 可随
prepublication generation rollback 整体撤销，Armed 下的可恢复初始化报告保持
`MMInitializationPending`并重用同一object。只有 MM真正D90或HiveBase取消本代才进入terminal
cleanup，且不能退回Prepared；Committed不可回退且此后materializer必须拒绝任何operation。
terminal teardown不会先制造`Failed`中间态：handoff保持exact Armed identity直到MM initial table、
temporary window与source closure在同一authorized teardown中被消费，随后authority直接推进object
generation到`Vacant/Retired`，ledger只保留terminal audit fact。
authority 内部短暂的 `Minted` 只表示 producer 尚未把 reference 放入 exact table，
不进入 ledger，也不是可启动或可 handoff 的状态。每个 root receipt 至少绑定
exact bundle/source epoch、role/root-input digest、Process/Thread/AddressSpace/
LaunchAuthority generation、该 authority 去重域中的 exact LaunchOperation、StartPermit generation、
完整 `BoundExecutionContext`、最终 layout digest、
prepared lifecycle epoch、InitialHandleTable snapshot、resident page/attachment 数和 authority
materialization digest；
跨 root 任一 lifecycle 对象复用均拒绝。capacity receipt 必须来自唯一 materializer 已真实
持有并最终重查的 lifecycle/MM/page/object/handle journal，而不是 ledger 按计数自行声称资源
存在；AUDIT-1 未接入前不把不存在的 audit reservation 写进该 receipt。

exact source borrow 不进入长期 ledger 类型；`begin` 返回短生命周期
`BootGenerationMaterialization<'source, 'ledger>`，它独占 non-Clone source 与 ledger mutation
borrow，capacity/root receipt 只能经该事务登记。resident 联合回执成功后事务消费 source，
这只在类型上证明 SoS 不再解引用 source，并不授权 HiveBase 复用 backing；此时 ledger 只进入
`SourceReleasePending`。必须提交 HiveBase release receipt，外部 lease authority 才可回收
boot buffer，ledger 才进入 `RootsMaterialized`。pending transaction 结束后，lifetime-free
ledger 仍可恢复同一联合回执。事务被提前 drop 不会清空 ledger 或伪造 source release；
HiveBase lease 仍保持，ledger 只能凭 exact rollback receipt
退出 pre-publication 状态。

PM handoff digest 覆盖 exact generation/bundle、PM Process、PM InitialHandleTable snapshot、
non-PM permit mask 与逐 root exact StartPermit ObjectRef；ledger 还必须把调用方给出的 table
snapshot 与 PM 的 root materialization receipt 中那一个 snapshot 全等比较，不能只验证 digest
非零。boot initial handles 已由 typed producers 直接进入目标 Process 的 `BootStaged` table，
所以 boot StartCommit 是独立的 **source-less** composite：它不得伪造普通 StartStageHandles 所需的
coordinator source table，也不得把 PM 自己的控制 permit 塞进 PM table。PM 首次启动要求自身
permit 仍为 `BootUnissued`；其它 root 启动则要求该 permit 已在 Live PM table 中唯一出现、
`BootPublished(owner=PM)` 且 handle-local mobility 为 `CoordinatorPinned`。

PM 成功路径先在任何 mutation 前同时完成 lifecycle authority/deadline/ABI/layout/PTE、完整
BootStaged grant/revocation、production Process/Thread reservation、全部 provider Endpoint
publication permit、全部 root-bound machine facet、PM permit set 与 ledger transition-sequence
preflight。随后同一不可失败 gate 严格按下列顺序提交：

1. PM table 中每个 non-PM permit 从 `BootReserved(owner=PM)` 变为
   `BootPublished(owner=PM)` 并先标记 coordinator-pinned，再把整张 table 从 BootStaged 发布；
2. 形成唯一 `StartFact`，推进 PM AddressSpace/permit 的内部生命周期事实；
3. 发布 PM provider Endpoint、激活 PM 的 HiveBase/clock machine views，并联合提交
   `PmHandoffSealed -> Active(PM Started)`；
4. 发布 Process Live/satp；最后才令首 Thread Ready 并进入调度器。

因此 scheduler 不可能观察到“PM 已运行但 endpoint/facet/ledger 尚未提交”的窗口。
调度切换还必须以一个提交点同步发布 current Thread、其 exact Process 和 Process 保存的 AddressSpace
`satp`；这个只读 current-execution projection 是 Native immediate uaccess 的唯一起点。lifecycle
authority 会把投影反查到同一 `StartFact` 与 Live AddressSpace owner/ASID/root，再重新计算 `satp`；
它不能接受 trap payload 自报 PID、AddressSpaceId 或页表根。由此产生的一次性 range permit 只借用
当前 lifecycle/runtime gate，不改变长期 ResidentPage 状态，也不能跨调度、退出、缺页处理或下一次
trap 保存。未来多 hart 调度器必须让 current projection、AddressSpace mutation 与该 permit 共用同一
显式锁；仅把现有单 hart `UnsafeCell` 换成若干原子字段不能维持这项不变量。

`PmHandoffSealed` 只是成功 gate 内的中间状态，外部不能停在这里。PM StartCommit 首先取得
effect-free admission，并在仍未创建 generation-local StartPermit WaitSource 时完成 lifecycle、fault、
Endpoint、machine-facet 与失败回收的全部 preflight。随后 late-arm 在局部数组中创建全部 non-PM
WaitSource：任一容量/readiness 失败都销毁已建前缀，不写 ledger、不改变 materializer/lifecycle，
StartCommit 尚未越过终止性边界；成功后才一次发布完整 source 数组并推进 ledger transition。自该点
起不再允许可恢复错误。若此前某个 authority recheck 已拒绝，则 late-arm 成功后立即撤销 publication
permit、按 target slot 逆序归还 BootStaged references，把 PM 推进为
`StartFailed -> ExitPending` 并产生 exact D90 `TerminationFact`，最后从 `RootsMaterialized`
直接进入 `Unhealthy(PM StartFailed)`。失败路径不得保存一个从未真实发布/固定的
`BootPmHandoffReceipt`。late-arm 之前的 cleanup preflight 若发现 authority 漂移，只有在 late-arm
成功、能够完整发布 Terminal readiness 时才提交上述 D113 terminal failure；若 late-arm 自身失败，
保持全部状态不变并允许整代 typed rollback，不能局部清账。

PM 的用户态工件不重新实现这些 ledger 判定。C3 PM v1 只是一个有界、机械的 boot
coordinator：它从 shared authority-free contract 取得 exact `PM_ENTRY_CONTRACT_ID` 和
`PM BootCoordinator ReadyContract v1`，首先校验 StartupData。它的 fresh InitialHandleTable 严格为：

```text
slot 0      ProcessSelf, generation 1
slot 1..5   root index 1..5 的 RootStartPermit, generation 1
slot 6      root-bound BootMonotonicClock, generation 1
```

这七槽现在也有对应的无权威构建产物：QEMU C3 machine source保存canonical
`SOSIHPL3` intents，host producer在一次调用中返回InitialHandlePlan bytes、它的BootObject digest和
七条绑定同一digest/record index的machine handle policy。slot 0与slot 1..5的publication都为
`None`，只有slot 6挂载与SYSTEM MM共用的BootMonotonic `MachineFacet`；所有record使用同一非零
generation-lifetime deadline window。这个产物只闭合PM signed plan与machine policy的同源性，不表示
C3 exact六根profile已经进入`MachineGenerationManifest`，也不表示PM production activation已经接通。

成功发布 Ready 后，PM 按 canonical root index 顺序对每个 permit 执行有 deadline 的
`WaitOne(CommitEligible | Terminal)`。deadline 到期只重新观察，不改变 permit 的 machine-policy
lifetime；Terminal 或 ABI 边界破坏是 PM 失败。只有 kernel ledger 发布 CommitEligible 后 PM 才调用
typed `StartCommit`，成功后立即 `Close` 已消费的 observation，再处理下一个 root。PM
不自报 root/dependency/generation，不按服务名扫描，不发布尚未实现的 lifecycle Endpoint，
也不取得 ambient HiveBase gateway。workspace 环境激活、装配图与普通 exec 继续由 assembler
权威负责，不属于这条 boot choreography。

普通 root 任一 Ready 前的工件失败调用 `BootRootReadyFailed`，failure digest 必须域分离并绑定
failure stage/status；SYSTEM MM 的同一 wire 在首次 Ready 前只报告 nonterminal initialization
attempt，具体语义见下文。Ready 后的 permit terminal、StartCommit/Close 失败或 ABI 损坏只调用
`ProcessExitDeclare`；它不自行重启机器、不遍历关闭未启动 child，也不伪造 D90/ledger cleanup
receipt。production generation-aware router 是选择 PM-loss 事务的唯一权威。PM 的不可变
PackageRevision 和 root image 生产则遵守 [`immutable-package-store.md` §2.12.5](../storage/immutable-package-store.md)；
手工 nonzero digest 不是有效 SYSTEM root 身份。

PM genesis 和后续 root StartCommit 均采用 `all-authority preflight -> infallible joint commit`，
并持有同一 gate；plan 绑定 ledger transition sequence，期间 Ready/health 或其它账本变化都会成为
内核不变量破坏，不能用可失败的“事后登记”制造已启动但账本未知的进程。Ready receipt 首次固定
exact Process/start sequence/contract digest，完全相同的重试即使在 generation 已进入
Unhealthy 后也只返回当前 health，换 digest 的重放失败。Ready 初始化失败只能由同一 typed
Ready gate 产生绑定 exact Process/start sequence/failure digest 的 terminal receipt；已经
Ready 的 root 不得事后改报 ReadyFailed。SYSTEM MM 首次 Ready 前的报告不产生 terminal receipt，
只更新同一 ledger 中的 latest diagnostic。普通 post-MM service 的 gate 必须先以
`InitializationFailed + ProcessSelf` 完成 generation-aware D90 freeze，再把同一 exact
TerminationFact 与 failure receipt 联合提交为 `RootReadyFailed`；raw receipt 不能单独改变
generation health。PM 失败还必须由仍持有 pre-MM registry 的 materializer 入口 sweep 全部未启动
child；SYSTEM MM 的初始化报告不得关闭 registry/materializer/BootMemoryHandoff，也不得进入普通
service helper。MM Ready bit
尚未发布时，普通 `Fault/Killed/ExitDeclared -> RootLost` 也必须拒绝；只有 handoff 联合提交后，
MM 的后续死亡才进入 ordinary started-root loss。

PM 在自身 Ready 前失败时，SYSTEM MM 必然尚未 StartCommit，`BootRootMaterializer` 仍是 resident
registry、sealed layouts 与 rollback journal 的唯一 owner。因此 PM ReadyFailed 不是 post-MM
PM-loss 的简单别名，而是一个有两个明确线性边界的 pre-MM 失败协议：

1. **逻辑失败提交**：materializer 必须仍处于 `PmStarted`。同一 mutation gate 从 PM 的 exact Live
   `StartFact` 派生失败身份，固定 `ProcessSelf + InitializationFailed`，预检 PM D90、全部未启动
   child 的 BootStaged table/Endpoint publication permit/machine facet，以及 SYSTEM MM table 中
   exact Prepared `BootMemoryHandoff`。提交时先逆序撤销 child producer，令未启动 child 产生
   `StartFailed`，把 handoff 返回下一 generation 的 `Vacant`，再 freeze PM 并把同一 termination/
   failure receipt 写入 ledger。只有这一点发布 `Unhealthy(PM root, RootReadyFailed)` 与全部未启动
   permit 的 Terminal；不得由某个 child StartFailed 抢先决定首因。
2. **可恢复物理清理**：成功后 materializer 进入 `PmReadyFailurePending`，继续独占 resident/layout/
   launch cleanup journal。PM 的已发布 Endpoint、machine facet 和其它 attachment 只在 D90 snapshot
   中冻结，不由 health transaction 冒充已释放；child/PM AddressSpace、resident attachment、backing
   scrub/recycle、LaunchAuthority 与最终 Process 槽由后续 typed reclaim 单调清理。gateway 暂时失败
   只能保留该 pending 状态并从 exact journal 重试，不能撤销 ledger 首因、重放 child cleanup、重新
   启动 MM，或把 journal drop 掉。

这里不增加第二个长期 BootGeneration phase：ledger 的 `Unhealthy` 是不可变因果/审计事实，
materializer 的 `PmReadyFailurePending` 是仍存活的物理清理 owner，职责不同。由于 source lease 在
`RootsMaterialized` 前已经被 exact consume，这也不是 prepublication inventory/source rollback，不能
拿 `BootGenerationRollbackReceipt + InventoryFailed` 清空已发布 generation。只有 materializer 完成
全部 D90 typed reclaim、scrub/recycle 与 shadow journal 擦除后才可进入 `Retired`。外部仍使用同一个
`BootRootReadyFailed` operation；production router 必须按 sealed PM identity 选择上述专用入口，不能
让 PM 进入 ordinary service helper。

上述 `PmReadyFailurePending` 与更早的 `PmStartFailed` normalizer都只是同一个BootGeneration failure
coordinator在不同exact入口下持有的有界清理journal，不授予materializer generic object authority。
两条入口都必须终结全部未启动child的StartPermit Terminal/WaitSource、先完成Endpoint与typed producer
closure，并在final release前证明每个HandleTable quiescent；禁止由`ObjectAccess::close_all`在提交途中
猜测清理。任何root的final-release preflight失败时，整代在首个lifecycle mutation以前零修改；开始提交后
只允许不可失败地建立可恢复的typed cleanup状态，不能出现“前一root已释放、后一root才发现不满足”的
半代完成。

SYSTEM MM 的首次 Ready 前初始化失败与 PM/普通 root 的 terminal ReadyFailed 不同。MM StartCommit
已经证明 PM Ready、handoff `Armed`、materializer 为 registry 唯一 owner，普通 bootstrap roots 仍未
获准继续启动。此时 `BootRootReadyFailed` 的 MM-specialized route 只提交一个非终态观察：

- kernel 从 current Live MM `StartFact` 派生 generation/root/Process/Thread/AddressSpace/lifecycle、
  handoff generation 与 start sequence；调用方只提供结构化stage/KernelStatus和非零、域分离failure digest；
- ledger 保持 `StartedNotReady/MMInitializationPending`，在原有 root slot 内保存 latest stage/status/digest、
  kernel BootMonotonic、首末观察时间与饱和 retry count。它是只读诊断，不是 TerminationFact、
  capability、健康首因或 cleanup receipt；相同连续报告幂等合并，不同报告替换 latest diagnosis；
- 报告成功后 MM 仍是同一 Live Process，Armed handoff、temporary import window、materializer registry、
  provider Endpoint 与其余 root permit 都不改变。permit 既不发布 `CommitEligible` 也不发布
  `Terminal`；PM 继续等待，HiveBase 的 boot-private generation-status projection保存并向trusted boot
  diagnostic面显示stage/status/digest，不能只剩一个“启动卡住”的现象；该投影只读且不成为重试/
  teardown authority；
- Candidate 尚未封存时，MM 必须先清理不完整initialized prefix，再在BootServiceSet授予的有界
  CPU/时间预算和BootMonotonic退避下重新解析整个immutable import stream。Candidate 封存后，普通
  Ready错误无法证明window仍可读，因此MM必须保留同一Candidate并以同一ready-contract digest等值
  重试；每次拒绝后主动yield，预算窗口耗尽时停止主动执行并保持pending。不得busy-loop、累计无界
  错误历史、替换MM Process或重铸handoff；
- MM 后续以同一 handoff 成功提交 Ready 时，pending diagnostics封存为启动审计，不能阻止Ready；
  已 Ready 后再调用失败报告必须拒绝；
- MM 真正调用/进入 D90、发生 fatal fault，或 HiveBase 依据机器策略/操作者请求明确取消本代时，才
  进入 terminal generation path。HiveBase 持有 teardown/restart authority；kernel generation
  composite复用现有 D90、IPC provider-death、AddressSpace/PTE、resident、Device与handoff closure，
  materializer只线性提供journal。所有typed receipt闭合前不得复用资源，也不在同一BootGeneration
  替换MM。

因此目标架构不保留 `MmReadyFailurePending/IpcReclaimed/AllIpcReclaimed/LayoutsRollback/`
`RollbackPrepared/RollbackDetached/MemoryReclaimed/RootsFinalizing/RootsFinalized`、handoff
`Failed` 或 `BootFailedGenerationCleanupReceipt` 这一套 MM-specific whole-generation coordinator。
如果generation被明确终止，普通typed teardown自身的分阶段重试状态留在各自authority中，不复制到
materializer；这与MM Ready后的checkpoint/oplog/PagerEpoch恢复仍是两条不同路径。

丢失成功返回的等值重试必须在 outer current-execution router 分流，不能再次调用上述 materializer
composite。router从current MM live table机械取得唯一 type-32 `BootMemoryHandoff`与type-20
`MemoryControl` object，用完整current StartFact分别观察Committed/Active事实，再要求ledger中的handoff/
control双摘要、ready-contract与Ready bit全等。匹配时只返回当前health且不产生第二批wake；不匹配时
失败且零副作用。grant期限只约束首次Armed handoff使用，不能让已经成功提交但返回丢失的历史观察因时间
经过而变失败；object/StartFact/ledger全等仍是必需条件。

生产物理所有权保持单一：`ResidentPageAuthority`是Ready后仍存活的kernel机制真值，因此作为唯一
`ProductionRuntimeAuthority`的长期同级字段，而不是被materializer retirement清除的boot shadow；
opaque boot子状态只持materializer、handoff及其journal。HiveBase resident/content/scrub adapter是同一
formal boot-workspace owner的私有gateway facet，只能从已认证kernel trap context返回typed backing/content/
scrub事实，不是新的内存策略authority。缺少任一长期resident owner、真实HiveBase operation ledger或
MM Candidate adapter时，production Ready仍必须fail closed。

production aggregate在artifact的唯一runtime-init阶段只为resident owner保留最终静态存储，不构造可用authority。
该初始化必须逐字段直接写最终`MaybeUninit`位置；禁止依赖优化器消除大型`new()`返回值临时，因为这会把
materializer/resident wrapper大小重新压到boot stack上。legacy入口当前调用同一机制库初始化协议；formal
入口只有在正式publication/scheduler gate就绪后才能实例化，不能复制一份简化owner先行。
首个正式BootGeneration transaction先从kernel-boot绑定事实派生non-secret integrity domain并验证
materializer capacity；随后在同一个不可交错初始化门中原地构造materializer和resident arena，二者标记最后
一起发布。该resident arena绑定整个kernel boot incarnation且在Ready/materializer retirement后继续服务
fault、mapping、DMA和D90；服务generation重建不得重新初始化或复制它。C3 ceiling为1024 resident slots、
1024 global VM leaf attachments；主线C4为3584/4096，Native18 M1候选为4096/4096（须重新验收），每页最多16 attachments。这些均非ABI承诺。
admission必须使用actual stream尺寸证明`semantic resident pages + import transport pages <= 本构建的物理resident slots`，且两类
leaf合计也不超过独立global ceiling；`MAX_BOOT_RESIDENT_PAGES`只是本构建semantic journal/codec的数组边界，不能
被当作另有一组transport capacity。

formal resident gateway 不新增平行 extension 或 owner。现有 `SBH1` 的 exact-zero handoff doorbell仍是
function 0；同一 extension 增加独立 `ResidentExchange` function，使用不同codec magic/version，并继续由
formal trap frame中的workspace、decision hart与current hgatp证明调用来源。两种exchange共享物理control
backing但拥有独立状态机；resident request不能推进source/inventory session，handoff request也不能观察或
消费resident operation。旧codec不兼容新function，也不保留generic SBI或legacy dispatcher fallback。

当前M1在进入SoS前一次性取得并清零两个D121 typed 2MiB extents，映射为同一boot-private G-stage branch
中的4MiB resident arena，以两个RWX megapage leaf承载普通resident代码与数据；HPA永不越过
HiveBase，SoS只接收4KiB-aligned GPA和typed operation receipt。MM决定用户mapping policy，
SoS的4KiB VS-stage PTE与resident attachment机制强制用户W^X/NX、alias与撤销检查；
RX用户页不可写，RW+NX用户页不可执行。HiveBase不新增页级权限生命周期，source/control、
kernel image/private/stack的独立G-stage权限保持原契约。
arena的whole-extent lease与formal kernel incarnation同寿命，单页scrub只撤销page operation，不拆掉
megapage。由此root materialization、import transport、后续fault和D90都复用唯一物理pool与长期
`ResidentPageAuthority`，而不是为启动再造allocator。正常最终teardown必须先撤整个private branch并完成
G-stage fence，再scrub/release extents；任何closure不确定都quarantine。

control backing的首个4KiB仍只用于alternating handoff/resident request-response mailbox；紧随其后的独立
4KiB scratch page是唯一动态content数据面，第三个4KiB是本BootGeneration唯一DMA transport control page。
VS Bare入口仍按原GPA读取handoff；首次建立VS分页时，bootstrap root直接把这三个exact page
映射到kernel-only GVA `0x7FE0_0000`、`+4096`、`+8192`，权限为`U=0,RW,NX`。原GPA
`0xC400_0000`、`+4096`、`+8192`不建立identity映射，剩余2MiB backing也不映射。这个alias属于
D126 sealed supervisor branch 的slot 1，因此每个普通AddressSpace root都继承这三个U=0页；source
window、原control GPA所在slot 3以及其余control backing仍不会进入普通root或用户layout。SoS写满
alias scratch一页、tail-zero并release fence后才能doorbell；HiveBase复制/清零到exact resident HPA、计算
digest、擦除scratch，再发布response。G-stage leaf的`U=1`不授予VU访问，普通进程仍只能通过kernel提交的
VS-stage PTE触达自己的映射。该scratch不是content aperture、Buffer、MemoryObject或可重映射窗口，不能
被MM、driver或普通进程发现。

HiveBase resident ledger以4KiB slot为有界记录，区分semantic resident与boot transport identity，并对
`Acquire/Initialize/Seal/Scrub/AbortAcquire`保存exact request digest和terminal tombstone。完全相同的
operation重试返回原结果；同id异参数拒绝。content拒绝保留原backing，纠正请求必须使用更高operation id，
scrub只允许在SoS已经
提交PTE/fence/attachment closure后发生。只有全部这些真实gateway receipts进入materializer journal，首次
MM Ready composite才可能从当前fail-closed状态开放。

source Frozen以后同一HiveBase owner继续持有resident ledger，并把DMA pin作为`ContentLive`页的正交
physical-immobility子状态。function 12先以trap派生的resource workspace、exact GPA和Acquire operation
重解整组semantic页；全组验证成功才进入Prepared，commit后Scrub/reuse被硬阻断，exact unpin后才解除。
No-IOMMU只允许driver-private bounce的连续arena页，并只把page-aligned device address作为binding-scoped
执行值返回。这个HS闭包不等于SoS runtime已经安装`DeviceGenerationOwner`，也不使Native Device调用可达；
后者的`Vacant → Armed → Live`所有权现已进入production aggregate；但formal raw generation producer尚未
驱动这条状态机，Native Device/op5 route也仍未开放，因此不能把HS endpoint存在解释为driver可达。

生产dispatch只在boot source session已经`Bound`且仍持有authenticated source lease时接受function 1；它在
同一次trap provenance检查中联合decision hart、workspace generation、current hgatp、kernel execution record、
control/source/resident backing和G-stage leaves。canonical解析失败或上述任一权威事实失配直接终止boot attempt；
只有canonical request的动态状态/range/source拒绝才写结构化response。ResidentExchange不读写handoff session
sequence，也不能推进`Frozen/Failed`；source terminal closure后function 1不可再达。

生产resident链现已闭合到materializer既有gateway边界。SoS kernel-private adapter使用一个4096-byte原地
work page，先完成canonical encode/digest，再通过固定`ResidentExchange=1`同步交换；transport import先把完整
tail-zero页发布到唯一scratch，随后复用同一work page，避免在16KiB boot stack同时堆叠request、response和
scratch。response必须同时通过canonical/message/receipt digest、request message correlation以及“清除全部
result字段后与原request逐字段全等”检查；畸形或失配的已认证response按provider invariant失败，不导入typed
receipt。`Acquire(Semantic)`额外导入trap-derived HiveBase `WorkspaceResourceIdentity`，从而使后续DMA、recycle
和resource账本使用generation-aware资源workspace，而不是把SoS WorkspaceId错当物理资源身份。

adapter只保存本构建C3 1024/主线C4 3584-slot有界transport-correlation journal（Native18 M1候选4096-slot）：每slot记录exact semantic/transport identity、resident
generation、acquire operation以及BackingLive/ContentLive/Terminal状态；它不拥有frame、page、source lease、
mapping或workspace authority。该记录的必要性来自既有materializer cleanup接口只携带
`(ResidentPageId, backing_operation)`：BackingLive必须机械翻译为`AbortAcquire`，ContentLive必须翻译为
`Scrub`，并用记录中的完整原identity重建canonical wire。如此，content失败保留backing后进入rollback时不会
误发只接受ContentLive的Scrub；已经成功初始化或发布的页也不会误发AbortAcquire。所有success继续只通过现有
`BootResidentBackingReceipt`、`ResidentContentReceipt`、transport backing/content、window seal和scrub
constructors进入`BootRootMaterializer`及唯一`ResidentPageAuthority`，没有第二个page owner。

adapter另外最多保存一条全session pending canonical request。materializer对transport initialize、window
seal或scrub的结构化失败进行同逻辑重试时，必须复用原operation id与逐字段相同request，而不是消耗新id并
撞上HiveBase rejection tombstone；转入不同的确定性后续操作时才分配更高id。若trap transport、response
digest/correlation、typed constructor或本地journal出现provider/invariant失配，adapter永久quarantine该
Bound session，后续调用只返回ProviderDead；不得遗弃一个结果不确定的外部effect后继续生成新operation。

production boot aggregate现在把该adapter与materializer、handoff放在同一原地初始化/发布标记下，并要求
exact `BootInventoryBoundReceipt`先与transaction source/blueprint全等且记录进D114 ledger的InventoryBound
phase；adapter不能从裸generation或默认workspace单独初始化。正式BootGeneration producer尚未调用这道门，
MM Candidate/首次Ready composite也仍未接线，因此该完成点只关闭SoS gateway/materializer接口缺口，不宣称
NORMAL root materialization或Ready可达；不得用直接调用HiveBase ledger、fixture gateway或伪造receipt绕过
剩余production orchestration。

`BootMemoryImportGateway::prepare_import`是关闭window前最后一个可失败点：返回错误必须保证其私有
candidate state不存在或已完整撤销；MM随后可以报告nonterminal initialization failure并按预算重试，
但不能自报“rollback完成”receipt。window closure之后只有exact-idempotent scrub/revoke允许返回可重试
错误；这时window保持不可重开、MM保持NotReady，不能把安全等待状态伪装成事务回滚。全部scrub receipts
消费后，materializer retirement、handoff commit和MM Ready同属最终不可失败提交；系统不存在“registry已交给MM
但ledger仍允许回到InitializationPending”的合法状态，此类调用必须拒绝。

普通 BootRoot 的 Ready 声明必须从当前 Live Process 的 kernel-owned `StartFact` 派生：gate
自行定位 generation/root index，并全等核对 Process/Thread、BootRoot subject/role、issuer、
AddressSpace、lifecycle epoch、InitialLayoutSeal digest 与已经登记的 start sequence。调用方只能
提供本次接口初始化所得的非零 ready-contract digest，不能自报 root index、Process 或 sequence，
也不能序列化/构造一个 receipt 再让 ledger 追认。SYSTEM MM 是唯一例外：普通 Ready gate 必须
硬拒绝 `mm_root_index`，它的 ready bit 只能由后续
`commit_boot_memory_handoff_and_mm_ready` 联合所有权移交提交。该限制同样适用于测试以外的
crate-internal 调用，不能保留第二个 raw receipt producer。

生产`CurrentExecution::BootRootReady`仍只有一条library分类入口，但SYSTEM MM的第一次Ready必须由
formal C3 trap层先提供不可伪造的scheduler/Wait证明。trap从当前Process取得Live `StartFact`，library
composite在同一authority借用下重新读取并逐字核对该fact，再由Active BootGeneration中的exact root
receipt、started bit、未终止事实、role和lifecycle epoch只读分类路由。ordinary root进入普通Ready gate并
返回唯一`WakeBatch`给trap交付；generic/proc入口在MM handoff仍为Armed时保持零副作用
`OperationDenied`，因为它没有权限指定或猜测应被唤醒的PM。只有formal C3专用包装层可以在同一trap中，从
PM materialization receipt和Live `StartFact`导出exact PM Process/Thread/AddressSpace，再从PM table中的
canonical block-driver `StartPermit`导出WaitSource，并要求publication保存的非零`WaitId`在WaitCore中处于
Waiting、只含这一项spec、exact interest且全局恰有这一条active registration。调用方不能自报PM、WaitId、
source或root index。

ordinary Ready的`WakeBatch`也是该事务的必须操作输出，不是可以在ledger Ready之后
尝试交付的附带通知。在改写ready mask、source sequence或WaitResult以前，ledger/WaitCore必须
产生短生命prepared readiness plan，以将提交的exact source level/sequence预演出去重后的完整
`WakeBatch`；scheduler必须用该batch预检每个`Waiting(Some(WaitId))`、saved frame、Process/Thread/
AddressSpace identity及预期terminal result。全部通过后才进入不可失败尾段：提交Ready与
WaitCore result，断言实际batch与预演全等，向当前root frame写Success并仅推进它本次
`sepc`，再消费batch result、写入等待者早已推进的frame并发布Waiting→Ready。当前root
保持Running，WaitSource不指定调度切换。若事前预检失败，Ready必须零修改拒绝；若开始
提交后发现batch或publication漂移，只能fail-stop，不得返回可恢复错误留下“root已Ready但
等待者永久Waiting”的裂缝。精确Ready重放不再生成wake，因为首次成功尾段已必然完成交付。

上述只读证明和`MM AddressSpace -> PM AddressSpace`切换计划全部完成后，MM第一次Ready才进入既有
`commit_boot_memory_handoff_and_mm_ready`：先完成可恢复的import-window关闭、逐页scrub/recycle，再在无可
恢复错误的尾段依次提交gateway import、retire materializer、`BootMemoryHandoff -> Committed`、
`MemoryControl -> Active`和ledger MM Ready。该Ready必须产生且只产生包含上述PM `WaitId`的`WakeBatch`；
kernel只取一次WaitResult，要求Success、spec 0、CommitEligible且非Terminal。MM的ecall frame写Success并把
`sepc`推进一次；PM已在早先WaitOne阻塞时推进过`sepc`，此处只写入wait结果，不得再次推进。最后按
`MM Running -> Ready`、`PM Waiting -> Ready`、MM到PM AddressSpace切换、`PM Ready -> Running`恢复PM。
handoff已Committed时的MM重复声明只走零唤醒observer，不重开window、不访问已retire materializer，也不重演
gateway、MemoryControl或ledger effect。该闭环证明formal生产call graph可以从MM返回PM；在post-MM root
StartCommit、通用Ready-thread选择及外部key-backed QEMU完成前，仍不得宣称NORMAL端到端启动可用。

这里的返回错误不能靠`KernelStatus`事后猜测是否安全。production composite必须在发生错误的具体stage形成
typed outcome：首个PTE mutation以前，只有明确保证零effect的gateway prepare暂时不可用可以回复同一MM并
保留exact Candidate；进入`Closing`后，只有exact backing scrub/recycle尚未完成可以回复同一MM并保留已关闭
window、已完成页前缀和同一prepared import。identity、Candidate digest、handoff、MemoryControl、ledger、
HandleTable或phase漂移属于不变量破坏，必须fail-stop，不能映射成可重试业务错误。重试只接受同一current MM与
同一ready-contract digest，不能清空Candidate、替换prepared import或重开window。

全部页面进入`Closed`以后，最终尾段必须下沉为private `#[inline(never)]`的无`Result` commit leaf：依次执行
gateway import、materializer原位retire、handoff commit、MemoryControl activate和ledger/WaitCore MM Ready。
调用该leaf以前，PM wait/publication、所有receipt identity及最终`WakeBatch`已经完成预检；进入以后不得再有
lookup、状态分类、`?`、普通返回或可能失败的调度选择。formal trap层对上述两个typed retry outcome给当前MM写
确定错误并恢复同一MM；对其它错误fail-stop；成功才继续唯一的MM回复、PM wake和AddressSpace切换机械尾段。

生产实现把这条契约拆成四个同级、短生命的物理栈域，而不是把一个大prepared aggregate留在整个
close/scrub过程。第一段只读生成`PreparedMmReadyAdmission`：从当前MM `StartFact`、registry、handoff和
MemoryControl authority导出两个move-only plan及exact import request。第二段在任何gateway staging以前，
用direct-output临时构造完整ledger/WaitCore Ready proof；该proof成功后原位销毁而不提交，只表示“此刻允许
开始外部staging”，因此错误ready-contract、generation、root identity或WaitSource形状必须保持
`gateway.prepare_import`零调用。第三段才允许prepare import、整窗close与逐页scrub/recycle。第四段在
`Closed`后重新从当前ledger/WaitCore direct-output构造唯一可消费proof，并立即进入最终commit leaf。
前一份proof不是authority、receipt或恢复状态，不能跨retry保留；后一份proof才绑定最终source sequence和
exact `WakeBatch`。这叫双重只读门、单次提交，不是双轨事务。

MM Ready的可恢复结果只有两个由产生点定型的variant，trap层不得按宽泛status allowlist重新分类：
`ImportPrepare`只表示外部staging尚未发生时的固定`ResourceExhausted`，`ResidentScrub`只表示已经进入
`Closing`后exact backing exchange结果不确定的固定`WouldBlock`。scrub transport只有显式`Uncertain`可以
形成后一variant；provider death、authenticated rejection、malformed response、correlation/identity漂移及
本地状态错误全部进入fatal或sticky quarantine。`PendingUncertain`必须保存完整逻辑request并以同一
operation id重发；terminal scrub成功以后，相同request只在本地返回同一完成事实，不再次上wire。retry期间
prepared import、Candidate、已经关闭的window和已完成页前缀均原位保留，formal只给同一MM回复一次并恢复
同一execution；它不得读取PM wait result、发布PM、切换AddressSpace或借用committed-MM observer路径。

ledger的MM Ready plan持有与ordinary Ready同型的move-only `PreparedReadinessBatch`。预检必须按canonical
root-index顺序生成全部source events，并直接写入调用方最终token槽；commit只允许
`commit_publish_readiness_batch_in_place`，不得调用普通`publish_readiness`或
`publish_terminal_readiness`重新lookup/预检。caller-owned `BootGenerationWaitCommit`同样逐字段原位写入，
其中wakes只能来自已消费batch的投影，health只能来自该次ledger transition的直接字段。lost-success重放只
观察已经提交的handoff、MemoryControl和ready facts，不重新进入materializer、gateway或WaitCore publication。

上述四个栈域必须保留`#[inline(never)]`边界并由最终RV64 release ELF的`.stack_sizes`复核，不能用host布局或
单函数大小代签。当前formal route公共前缀为7,056 bytes；transfer admission、staging前ledger/Wait admission、
close/scrub、Closed后最终preflight和最终commit分别处于互斥的sibling call chain。历史最宽链低于24KiB；
2026-09-08用户裁决将Thread/idle stack提高到256KiB，runtime深度与live-token上限240KiB，入口余量16KiB。
后续修改这些helper、`PreparedBootMmReady`、WaitCore batch布局或相关const profile，仍须重建同一artifact
并核对完整调用链与image/backing容量。优先直接实现，不为旧24KiB阈值增加单帧拆分或scratch；
已有原位事务的生命周期、失败原子性和真实uaccess lifetime不能因容量放宽而破坏。

SYSTEM MM 的 StartCommit 是 PM-first 之后第一个 non-PM root composite。其 ledger preflight
必须先证明 generation 仍为 Active、coordinator 是 exact Live PM、MM 尚未 Started，且 MM 的
direct `StartAfter` mask 已完全包含于 typed Ready mask；不满足依赖是无副作用、可稍后重试的
`DependencyNotReady`，不能烧毁 MM permit。通过该门后，后续任一 authority 漂移都是 terminal
start failure。成功 gate 在 mutation 前联合预检：PM table 中 MM 的唯一
`CoordinatorPinned StartPermit` observation、MM exact BootStaged snapshot 与全部 grants、
生命周期/layout/PTE/production slots、唯一 Prepared `BootMemoryHandoff` 的
generation/role/Process/lifecycle/table/registry binding、MM provider Endpoint permits、MM machine
facets 和 ledger transition sequence。提交顺序固定为：

1. 发布 MM BootStaged table，并解除 PM table 中已消费 permit 的 mobility pin；
2. 形成 MM `StartFact`，闭合 AddressSpace/permit 内部事实；
3. 将唯一 handoff `Prepared -> Armed(exact StartFact)`，发布 MM provider Endpoint、
   激活 machine facets，并登记 ledger MM Started；
4. 发布 MM Process Live；最后才把首 Thread 放入 Ready queue。

此处的 Thread Ready 只表示 MM 可以执行初始化，BootGeneration 仍保持 MM
`StartedNotReady`，handoff 仍未消费，materializer 仍是 registry/layout/resident accounting 唯一
owner。若 ledger/DAG 门已经通过而随后任一 preflight 失败，联合失败路径必须先完整准备 MM
table、Endpoint permit、PM permit observation 与 D90 cleanup，再逆序归还 typed BootStaged
references、解除 PM pin、发布 exact `StartFailed` termination，并把 generation 单调置为
Unhealthy；不得留下 Armed handoff、published endpoint/facet、StartFact、started bit 或局部清理。

PM 或其它 root 的 StartCommit 失败只能消费 D90 的 `TerminationFact(cause=StartFailed)`，并与
materialization receipt 中的 prepared lifecycle epoch/AS/context 全等绑定；它不要求存在
`StartFact`。PM preflight 失败从 `RootsMaterialized` 直接单调进入 Unhealthy；已经成功密封 handoff
并启动的 PM 不再允许倒退报告 StartFailed。
Active 后 exact Foundation root death 单调进入 Unhealthy。WorkspaceSeed 的 exact death
保留终态并按 D139 停止对应 workspace 就绪/上层依赖，不触发 Foundation failure。
root death 输入只能是
D90 生命周期权威产生的 `TerminationFact`；ledger 必须把它与该 root 的 exact Process、
StartFact lifecycle epoch、AddressSpace 和完整 `BoundExecutionContext` 全等比较，拒绝裸 PID/
ObjectRef、旧 generation 的死亡重放和仅 role 相同的替代事实。每个 root 第一次接受的 exact
`TerminationFact` 固定该 root 的终态幂等键；不同 exit/cause/context 的第二份事实不得冒充
同一次重试。Foundation failure 另固定 generation 的首因并单调进入 Unhealthy；后来的 seed
或 Foundation 终态不得改写首因，也不得把已经 Unhealthy 的 generation 变回 Active。

pre-publication abort 也不能直接 drop source 或清数组：即使尚未 reserve 资源，也必须消费
绑定 exact generation/bundle/source epoch 的 rollback/source-release receipt；发生过 reserve/
materialization 时，该 receipt 还证明 PTE/attachment 已撤、私有页已 scrub、draft 已 D90
finalize 且全部 reservation 已归还。只有这一步后 ledger 才回到 Empty，下一 local generation
id 必须递增，不能复用失败 id。rollback digest 必须由持有 lifecycle/MM/page/object authority
联合 gate 的 cleanup composite 在上述逆序清理全部成功后签发；ledger 只验证其 exact
generation/bundle/source epoch binding，不能根据若干计数自行重算并声称真实 PTE/page 已清理。
在该 producer 接入前，crate-private receipt constructor 只是状态机测试缝，不是生产回滚证明。
成功 rollback receipt 的完全相同重试必须幂等；它不得再次清理或误清随后开始的新 generation。

BootServiceSet 初始 grant 不走普通 VU `StartStageHandles`，也不伪造一个 live coordinator。
各 object authority 根据已批准的完整 InitialHandlePlan 直接产生 opaque grant reservation；
kernel 在同一 gate 内把 grant 安装到目标 root 的 unpublished staging、把 non-PM permit 从
boot transaction 线性移入 exact PM InitialHandleTable，并把 permit 标成 PM-pinned。不存在
“已经 staging 但仍可普通 Move”的可观察状态；PM 不获得临时超权 source handle，也不能
更换 target slot/object/right/budget/depth。PM 自身的 commit 由 typed boot transaction
作为唯一 genesis coordinator 执行，普通进程路径仍严格要求 process-local coordinator。

这里的 table 机制固定为 kernel-private `BootStaged` slot，而不是伪造普通 `Move`：它没有
`source_slot/source_generation`，只保存 producer 交付的 exact owned capability、目标 slot
generation 与控制该 root 的 StartPermit operation key。`BootStaged` raw value 从未发布，普通
resolve/Close/IPC transfer 全部不可达；它计入 pending/unpublished staging，并进入
`HandleTableSnapshot v2` 与 `InitialGrantDigest`。全 root producer reservation 与 table
preflight 全部成功后，lifecycle 才不可失败地写入各 root 的唯一 production table；正式 boot
StartCommit 在 Process Live 线性化点把它们直接变为 `Occupied`，不经过另一个可观察阶段。

materialization receipt 保留 publication 前的 `BootStaged` snapshot；发布后的 raw snapshot 因
slot 状态和 StartPermit pin 改变而不同。首次 PM VU 与 Clock→Ready 的初始表校验，应只读核对
这次精确变换：所有已发布项仍为 Owned，StartPermit 已 CoordinatorPinned，其余项仍为 Movable；
按原 receipt 的 StartPermit operation 投影回 BootStaged 后，完整 table hash 必须等于封存值。
投影不写回、不改变 raw snapshot，也不代替 live resolve；PM 后续合法修改初始表后不再适用此窄校验。

prepublication rollback 顺序同样固定：先对 exact root table 做全量只读核对，确认其中只有该
StartPermit 的 `BootStaged` set；随后撤下 slots、保持从未公开的 target generation 不变，并经
联合 object router 对每个 producer-owned reference 精确 release；再把 LaunchAuthority 的 staged
budget 归零。只有 table 回到 quiescent，原有 launch handback 才能执行 `StartFailed -> D90`。
因此 D90 不能把 boot staging 当作空表，也不能让普通 coordinator abort 路径猜一个不存在的
source table。snapshot 是 content-addressed provenance，不是 capability；root receipt 仍必须
同时绑定 signed InitialHandlePlan digest 和 actual producer/object/grant materialization digest。

单个未启动 root 的 `Close(StartPermit)` 是 generation-aware abandonment，不是普通 table
close。它只接受 PM table 中的 exact permit，由 ledger 反查 resident root，且不要求 StartAfter
已经满足（Close 不是另一种启动顺序）。提交前 target BootStaged table 必须与 Endpoint
publication-permit、machine-facet authority 的 Prepared producer set 全等；随后撤 publication
permit、逆序释放 BootStaged owned references、解除 PM pin、形成 exact D90 `StartFailed`。
Foundation 失败把 generation 单调置为 `Unhealthy` 并把全部尚未启动 permit 发布为 `Terminal`；
WorkspaceSeed 失败只阻断本 seed 及其依赖闭包，健康 generation 保持 Active。只删除 raw
observation、只关闭某个 wait source或只推进 lifecycle permit 都不构成成功。

PM 自身 D90 是另一项整代事务，不能循环调用上述单-root Close：否则第一个 child 会抢先成为
generation failure 首因，PM 的可信死亡事实反而无法作为同一事务的因果事实。PM-loss composite
分别保留原 ledger 的 BootPrepared 列表和 actual PM publication-owned table 的 ordinary
Prepared 子集；ordinary 不加入 BootRoot plan。该子集包括 fresh 无 staging 的 Permit，以及
经 actual canonical PM Stage 认证的 owned staging。fresh 可仍由同一 source 的其他已选操作
escrow 持有，保持 coordinator=None、unpinned 与 quiescent target；staged control 必须在 PM
source 中唯一 Occupied、pinned、coordinator=exact PM，且完整 target staged set 与同一
source/target operation 精确绑定。原 retained MC/AS custody、原 AbortPlan 与 exact
Permit→WaitSource 绑定须整组通过；已撤销或过期 LA 不重新准入，Consumed/Live、Aborted
observations 保原事实。未知 staging、SourceReserved、不匹配 control/target 或无覆盖操作
继续拒绝。全部 ordinary、Boot rollback、PM freeze、Endpoint、ledger 和 whole Wait 前置通过
并在首 effect 前复核后，按 provider Closing → ordinary pair rollback 与
StartFailed/Kernel/ProviderDead → 原 Boot child 清理 → PM TerminationFact/whole Wait/ledger
的同 gate 顺序提交。回滚通过真实 ObjectAccess 恢复 Move 原 raw/generation/capability、
释放 Delegate 目标引用并清 Self staging，settle staged debit；draft 仍待目标物理闭合。
首 effect 前以原私有 Slot 投影绑定 source expected-after：只恢复已认证 ordinary escrow、
解除已选 ordinary/Boot control pin，其余 slot 精确保留。最终 freeze 前实际 source 必须与此
视图全等；原确定性 attachment fold 因而包含已恢复的 Move，历史 Term 附件不能二次释放。
Wait 保原事件前缀并追加 ordinary terminal，实际 wakes 由原 caller 发布一次。原 Boot 默认
gate 未取得 private ordinary proof 仍拒 ordinary Prepared。
actual PM Stage 复用原 descriptor/attempt/grant 边界，只接受 Active generation 的 exact current
PM 与既存 AcquireTarget 观察：原 owner/raw 必须仍解析到 exact target 与 canonical grant；
历史 Some、关闭后的 slot reuse 或其他观察均不构成授权。首 Acquire/IPC Move 保原 fresh
条件，Commit/Close 通过原 source/coordinator custody 接受 staged observation。
Permit/Acquire observations 按原 typed Close
释放其 slot/reference；request/continuation references 按原 IPC 终态释放。LA/parent draft debit
只在目标 D90 finalize/实际物理闭合后一次结算，未 Close observation 不阻止这次退款。
PM Term 不代表这些物理后继已完成。
普通 D90 的 source-backed `Escrowed/Reserved` abort 明确拒绝 BootServiceSet Prepared permit；
该拒绝是正式类型边界，不依赖两种 staging 当前恰好结构不同。

PM StartCommit 是第一个公开点，并与 generation `Preparing -> Active`、PM root
`Prepared -> Started` 在同一 kernel gate 提交。其余 BootServiceSet permit 的普通
`StartCommit` 路由必须 fail closed；只有 generation gate 确认调用者是 exact PM、permit
属于同一 generation/role、所有 direct StartAfter root 已提交 typed ReadyFact 后才进入
D113 preflight。`Started` 不能替代 `Ready`。Foundation（PM/MM/Audit）启动失败、死亡或
terminal Ready 失败使 M1 generation 单调推进到 `Unhealthy`，撤销未消费 permits 并进入受控
重启。WorkspaceSeed 的同类失败保留 exact 终态，停止其依赖范围内的就绪/上层图；不因 seed
失败把健康代升级为 Foundation failure，也不原地重签 role、替换镜像或清零失败预算。

### 2.18.6 Boot root 未发布回滚的 typed normalization 边界

`unpublished rollback` 只描述“从未形成 root `StartCommit`/`Live`/Endpoint publication 等
生产入口事实，并且所有 generation-local producer 已经归一化为可逆终态”的资源集合，
不等于“Process 还没有进入 Live”。`PmStartFailed` 可以保留一份 exact PM terminal witness，
但这份 witness 只授权下文的 PM-specific normalizer，不能把任何已发布的 root 重新解释为
unpublished。进入 materializer 的
root-view rollback 前，整代 coordinator 必须先对全部 root 做无副作用联合预检，再按 canonical
root 逆序完成 typed cleanup；普通 `ObjectAccess`、若干非零 digest、table 计数相等或调用者声明
“已经清理”都不能替代 Endpoint、WaitSource、PublicationPermit、BootMemoryHandoff、
MemoryControl、machine facet 与 Device authority 的逐项事实。

initial-handle 构造相位与 ledger 的 resident/source 相位不能互相替代。正常顺序中
`LaunchDraftsPrepared`、`InitialHandleProducersPrepared` 以及刚完成的 `InitialHandlesStaged` 仍可与
`RootViewsUnpublished` 并存；只有 `InitialHandlesStaged` 之后提交联合 resident receipt，ledger 才进入
`SourceReleasePending`，HiveBase exact source closure/Frozen acknowledgment 后才进入
`RootsMaterialized`。normalizer 必须同时核对 materializer 资源相位与 ledger 的 exact lease/source
事实，不能只凭任一侧的名字推断可回滚。合法资源矩阵固定如下：

- `LaunchDraftsPrepared`：全部 table quiescent；尚无 Endpoint journal、PublicationPermit 或
  WaitSource；Process/StartPermit 为 Prepared，AddressSpace 为 DraftBound，LaunchAuthority 的
  staged budget 为零。只有该完整形态才可走 draft-only rollback。
- `InitialHandleProducersPrepared`：table 仍 quiescent，但 Endpoint 已是 Unpublished、
  PublicationPermit 为 Prepared、Endpoint 自己的 WaitSource `source_live` 已建立；provider 初始引用与 client
  retain 引用已经存在，但 `provider_reference_in_handle` 尚未 staged。handoff/MemoryControl 为
  Minted，machine facet 为 Prepared，Device 为 BootReserved；Process/StartPermit 仍为 Prepared，
  AddressSpace 为 DraftBound，LaunchAuthority staged budget 为零。generation-local StartPermit
  wait-facet 数组在此阶段仍必须全为 `None`。必须先由对应 typed authority 归还这些 producer，不能把
  quiescent table 当作没有外部资源，也不能把 Endpoint-owned source 与 StartPermit source 混为一谈。
- `InitialHandlesStaged`：每个 root table 是绑定 exact snapshot 的 BootStaged 非 quiescent 状态；
  Endpoint/permit 仍为 Unpublished/Prepared，provider/client refs 已进入 snapshot；handoff 与
  MemoryControl 为 Prepared，machine facet 为 Prepared，Device 为绑定同一 snapshot 的
  BootReserved，LaunchAuthority staged budget 等于本 root 的 handle budget。必须先全量 preflight，
  再经 `BootObjectRouter` 逆序 abort table 和 producer；mutation 开始后不得再调用可失败操作。
- `LaunchDraftsFailed` 只有在上述 producer、permit、WaitSource 和 typed reference 已经完整退回、
  journal 清空且所有 table quiescent 后，才是 materializer rollback 的安全输入。它的 lifecycle
  仍可能保持 Prepared/DraftBound，随后才由同一回滚事务发布 StartFailed 并完成 D90。
- `UnpublishedRollbackPending + RootViewsRollbackPending` 只能表示 exact root leases 已消费、
  detach/fault/table abort/StartFailed 均已完成，只剩有界 scrub 与 final release。该状态不得残留
  Endpoint permit/reference、WaitSource、typed producer 或 Live root。

`PublicationPermit::Consumed` 明确表示 Endpoint publication 已赢得线性化点，Endpoint 为 Published
且 WaitSource 仍 live；它不是“abort 已经完成”的幂等标记。Prepared 与 Consumed 混合时，未发布回滚
必须 fail closed，并把已经发布的 provider/root 交给 published D90 coordinator。Vacant/下一代 slot
同样不能凭 slot 状态推断本次 abort 成功：若没有同一次 bounded attempt 保存的 exact abort witness，
必须按 ABA 风险拒绝，不能再次推进 generation 或重复释放。

ledger 允许进入 unpublished root-view rollback 的必要条件还包括 StartPermit wait-facet 的完整缺席证明：
ledger predicate 必须先观察到 canonical `[0, root_count)` 与越界
`[root_count, MAX_BOOT_ROOTS)` 两段数组都为 `None`；coordinator/normalizer 还必须在同一
typed commit 中独立证明 WaitCore 的 exact source 已销毁。late-arm 一旦成功，predicate 立即为
false；只清空 ledger 数组而未销毁 WaitCore source 同样非法。

`PmStartFailed` 时 PM table 已 quiescent，StartPermit 为 Aborted；`commit_boot_start_failure` 会先把
Process 槽推进到瞬时 `StartFailed`，再在同一个不可失败提交中写入
`TerminationCause::StartFailed` 并把可观察 Process 状态固定为 `ExitPending`。PM endpoint permits 与 typed
refs 已退回，PM lease 已消费；但 PM 从未 Live，started mask 仍为零。非 PM roots 仍保有
BootStaged tables、Prepared endpoint permits、Unpublished endpoints、Prepared/BootReserved typed
producers，并且 non-PM StartPermit WaitSources 已经发布。唯一 production rollback aggregate 必须先调用
PM-specific whole-generation normalizer，不允许 generic ledger-owned rollback 直接解释这个相位。normalizer
以“`PmStartFailed` 最后写入 + 不可变 exact journal + ledger/lifecycle 的 PM StartFailed 事实”作为
同一短事务的 bounded witness；它不再读取或 abort PM 的 PublicationPermit，也不为此增加长期
receipt/phase。它必须先将 ledger root plan 与 materializer draft 的 generation/role/process/thread/
permit/LaunchAuthority/launch operation/AddressSpace/context/lifecycle epoch/layout seal/initial table snapshot
全部对齐，并额外证明每个 non-PM table 当前仍是 exact BootStaged，不接受已 quiescent 的
容错分支。随后对 non-PM Prepared permit、Unpublished Endpoint 完整引用集及其无注册 source、
typed producer、table abort 与 terminal StartPermit source 做全量 effect-free preflight；首个 mutation 后只能
逆序 abort permit/table，归还 typed references，销毁 exact sources，清空 journal，最后把 materializer
推进为 `LaunchDraftsFailed`。任一预检失败必须零修改；direct rollback 仍必须拒绝原始
`PmStartFailed`。只有该 aggregate 完成转换后，才可复用现有 D130/unpublished final-release 尾部。
当前代码已经提供上述 materializer normalizer 的production-shaped正向路径，并以 host fixture 验证它到
D130 尾部的正向闭环；这不是对journal封闭、跨owner provenance与exact PM observable state的完整验收。
`boot_runtime`/`ProductionRuntimeAuthority` 的 aggregate API 也已经由 formal C3 的唯一
kernel-private boot coordinator 调用：PM StartCommit 的 terminal failure 会直接进入同一 owner 上的
normalizer，而不是返回 formal entry、PM syscall 或第二套 dispatcher。该 production caller 已通过
host、ScriptOS cross build 与 final-ELF 静态门；仍未完成的是外部签名 key 驱动的 QEMU 故障注入，
因此只能宣称生产调用图已经接通，不能宣称 SYSTEM-root teardown 已经端到端验收。

ledger 对 post-Frozen unpublished rollback 的相位解释必须只有一种：exact PM
`StartFailed` 已经把 generation 单调转为 `Unhealthy`，且 `started_mask == ready_mask == 0`。
`SourceReleasePending` 尚在等待 HiveBase 对同一份 joint resident receipt 执行 exact-idempotent Freeze，
只允许保留并重试同一 release transaction，不是 R2 入口；`RootsMaterialized` 已获得
Frozen acknowledgment，只允许继续 PM `StartCommit` admission，也不能直接进入 R2。若 PM
启动失败，必须先由唯一启动事务发布 `PmStartFailed + Unhealthy`，再由上文的
PM-specific normalizer 对齐 materializer draft 与 ledger 的 generation、bundle、role、
Process/Thread、AddressSpace、layout seal 和 initial-table snapshot。最终 rollback commit 只接受
这个 exact `Unhealthy` 形态，并继续保留失败首因；不得把它洗回 `InventoryBound`，也不得为
`SourceReleasePending`/`RootsMaterialized` 保留 crate-private 直达旁路。

该caller只能是与raw-slot启动原子接入的kernel-private boot coordinator：它持有formal artifact唯一
runtime mutation gate，并在同一owner内执行`begin -> resident commit -> Bound/Frozen -> PM
StartCommit`。不得新增PM syscall、用户可见generation rollback ABI、idle-loop authority hook或第二套
dispatcher。Frozen前的materialization失败在typed cleanup完成后，才允许以exact rollback digest向
HiveBase提交`CommitRolledBack`并取得`InventoryFailed`回执；如果HiveBase回执不确定，ledger与本地
receipt必须保留并按同一operation exact-idempotent重试。

Formal entry 在第一次 SBH1 write 前必须用 volatile read 把完整 4 KiB `SourcePresented` page 复制到
caller-owned array，并结束对 live mailbox 的借用；bootstrap verification、`BindGeneration` 与全部重试
只能重新解析这份 snapshot。Machine policy、bootstrap placement 与 BootServiceSet policy 还必须来自
同一次 `machine_generation::manifest()`，禁止分别构造两个“等价”manifest。Bootstrap root fact 发布后，
formal entry 只允许把 bootstrap receipt、snapshot 与该 manifest 的 root policy 尾调用给唯一 runtime
aggregate；受保护 source 由 aggregate 从固定 aperture 取得。Formal entry 不得自行逐字段投影 ledger、
materializer 或 lifecycle owner。

“受保护 source”在 Rust 类型上也必须服从同一线性边界：formal entry 只可在 bootstrap
prepare→page-table commit 的紧作用域内从固定 source aperture 构造 `&[u8]`；receipt 产生后该引用必须结束。
Production aggregate 不接收 caller-supplied source 地址或长期 slice，而是从 copied snapshot 取得 exact
`bundle_bytes`，在固定 aperture 内部创建只覆盖 begin/materialize transaction 的短借用。Transaction 消费
source 并 drop 后，所有 Rust source references 必须在 `CommitMaterialized` 撤销 lease 前结束；禁止以“之后
不会再读”为理由让一个普通 slice 跨越外部 buffer lifetime closure。

PM StartCommit 使用的 `Deadline` 不是 coordinator 参数。Production aggregate 必须在 ledger 已是
`RootsMaterialized` 时，从 exact `InventoryBound` 读取非零 `ClockEpoch`，再在同一调用内读取当前
`rdtime`；formal entry、VU 与 host production caller都不能注入 ticks/epoch。Bind、source freeze、scrub
和rollback terminal只有在 provider response 不确定时才使用同一 transaction/receipt exact-idempotent
重试；错误 correlation 或本地不变量漂移一律 fail-stop。PM StartCommit 本身没有外部 provider：若失败已
线性化为 `PmStartFailed + Unhealthy`，只走下述 typed normalizer；若返回错误而 ledger 仍停在
`RootsMaterialized`，说明 admission/capacity 内部不变量被破坏，同样 fail-stop，禁止换一个新时间戳盲重试。

该 terminal 口径的唯一合法入口是：materializer 的 pre-Frozen 本地回滚已交付
`Retired` cleanup receipt，并已把 ledger 收敛回 `InventoryBound`。
`CapacityReserved`、`RootReceiptsComplete`、`SourceReleasePending`、`RootsMaterialized`、
`Unhealthy` 都必须在任何 SBH1 write 前零修改拒绝。尤其是 `PmStartFailed` normalizer
即使最终让 materializer 进入 `Retired`，ledger 仍是 post-Frozen `Unhealthy`，绝不能伪装成
`InventoryFailed`。

`BootMaterializerRollbackReceipt` 由 materializer 自身封闭 exact `source_lease_epoch`、
generation、bundle digest、五类实际释放计数与 rollback digest；转换成 generation
receipt 时不再接受 caller 填写 epoch/digest。Ledger 在发送前仍独立复核
`InventoryBound` 与全部 provenance。C3 的唯一 decision-hart coordinator 不返回且尚未开放
scheduler/trap，因此不新增长期 `RollbackPending` 实体；它在栈上持有这个 opaque receipt，
transport 不确定时使用同一 receipt 重建字节完全相同的请求，直到 HiveBase 返回原
tombstone response。如果未来 coordinator 允许 unwind/调度/跨重启，必须先把回执所有权
收进既有 boot owner，不得从 digest 重建。

同一 coordinator 不得根据 materializer phase 在外部猜测清理算法。Production aggregate
必须在内部将早期 partial capacity/materialization 的 `abort_prepublication` 与已经进入
root-view 回滚的有界 progress 统一成 `Progressed | Retired(receipt)`；只有这个 typed selector
知道当前 journal 归属。Caller 只循环驱动，不得绕过 typed cleanup 直接关闭 inventory。

PM StartCommit的前置条件已经是`RootsMaterialized`，因此`PmStartFailed`发生时HiveBase inventory和
source release早已在同一terminal事务中成为Frozen。此时normalizer只退役尚未发布的child/materializer
资源并保留ledger `Unhealthy`；它不得发送`CommitRolledBack`、不得取得`InventoryFailed`、不得清空
generation。后续只由generation shutdown/restart coordinator消费这个post-Frozen失败终态。

`MmStartFailed` 时 MM table 已 quiescent，MM StartPermit 已进入 Aborted；Process 同样只在
`commit_boot_start_failure` 内部瞬时经过 `StartFailed`，对 coordinator 可观察的终态是携带 exact
`TerminationCause::StartFailed` 的 `ExitPending`，其 AddressSpace 必须是 exact
`DetachedAwaitingScrub`，不得继续暴露 `Frozen` 或兼容两种状态。MM endpoint permits、handoff、MemoryControl、facet 与
device 已退回并消费 MM lease；与此同时 PM 已 Live，PM
table 为 Live、PM permit/endpoint permits 为 Consumed、Endpoint 为 Published 且 WaitSource live，PM
started bit 已置位。该形态只能先走 published PM/generation D90，绝不能进入 unpublished rollback。
即使 PM D90 已关闭公开资源，也必须由显式 terminal transition 消费 started/ready 与整代 producer
事实，不能靠 materializer 自行清 bit。

unpublished final release 的 effect-free preflight 必须要求每个 HandleTable 已 quiescent。root
materialization receipt 保存的 BootStaged snapshot 用于前置 typed abort 的 exact 对账；final-release token
另行锁定 abort 后的 quiescent snapshot，并在 commit 前复核同一 snapshot，二者不能伪装成同一个表状态。
同一 prepare 还必须对 exact Process 的全部 Thread 执行 WaitCore unbind preflight，并在 commit 的首个
mutation 前以同一 WaitCore 重验；只有 `StartFailed` 且从未形成 production binding 的 Thread 可以沿既有
unbound 语义跳过。整代 rollback 必须先为所有 root 完成 table、WaitCore、AddressSpace 与 completion
preflight；这个联合门同时必须包含全部 root 的 ledger record 与 lifecycle/ledger exact ack
admissibility。之后才允许第一个 root 从 `ExitPending` 进入 `Reclaiming`；首个 mutation 之后只能调用
不返回 `Result` 的 mechanical commit half，不能在后一个 root 才发现活动 waiter、completion 冲突或 ack 不可接受。
专用 commit 不得再通过 generic `close_all` 猜测并释放剩余 object；任何 occupied/BootStaged slot 都表示
前置 typed cleanup 未完成，必须在零 mutation 处拒绝。只有满足这组 normalization 不变量后，D130
scrub、AddressSpace closure、CompletionRecord 与相应 generation teardown 尾部才可继续；已经进入
`RootsMaterialized/Unhealthy` 的 generation 不得倒退为 prepublication `InventoryFailed`。尤其
`PmStartFailed` normalizer 与 D130 尾部只退役 materializer/root 资源，不把失败代洗回
`InventoryBound`；ledger 保持 `Unhealthy`，直到后续 generation shutdown/restart coordinator 消费该终态。

Formal 启动链在进入 First VU 前必须经过一个不可绕过的 **PM Active, execution closed**
内部闸门。该闸门必须同时证明：ledger 为
`Active`，仅 PM started bit 为一、ready mask 为零、无 unhealthy；source-release pending 已清空；返回
`StartFact` 与 lifecycle 的 exact PM fact、PM root receipt、AddressSpace、initial table 和 context 全等；
PM Process 为 Live、initial Native Thread 仍为 Ready，所有 child roots 未启动；formal current
thread/context/satp/kernel-stack projection 仍为空，VM active/resident-hart mask 仍为零，硬件 `satp` 仍是
bootstrap root，`stvec/sscratch/sie` 仍为零。它是同一 production caller 内的前置事实，不是可长期
停留或对外宣称可用的里程碑；全部检查通过后才可继续提交 First VU。任何一项漂移都在安装 trap、
写 Running、切换 AddressSpace 或执行 `sret` 以前 fail-stop。

First VU 还有一个明确前置门：普通 VU leaf 的 `PTE_U` 语义不能代签内核在目标
AddressSpace 中可执行。D126 必须由
`BootstrapVsRootReceipt`封存kernel image/private、bootstrap stack与page-table arena所在的唯一
supervisor L2 branch。C3固定kernel为L2 slot 1、普通root `LayoutWindow`为slot 2、D123
source aperture与原control GPA等private aperture从slot 3开始；control mailbox、scratch、DMA三页的
固定kernel-only alias `0x7FE0_0000`、`+4096`、`+8192`纳入slot 1的sealed supervisor branch。旧exact-six
用户窗口仍在slot 1，所以必须先完成一次无兼容machine-generation/profile hard-cut。`VmCore`一次采用这个
seal，并在每个AddressSpace root安装同一个external subtree entry，同时让所有普通user/MM/fault/device
mapping与D130 walk拒绝进入该slot；alias只提供U=0 kernel mapping，不是用户layout或可选映射。AddressSpace
final release只断开entry，不递归释放kernel-owned subtree。

采用时点固定在formal runtime storage完成原位初始化以后、BootGeneration第一次
`address_space_begin`以前：runtime从已经通过relocation proof的bootstrap receipt投影唯一
`BootstrapSupervisorBranchSeal`，先要求`VmCore`无root/ASID/hart residency，再一次adopt；随后
BootRootMaterializer仍走原有`address_space_begin -> alloc_root`，但每个新root在取得ASID以前已经带有
exact supervisor entry。不得在Frozen后扫描并补写六个root，也不得给StartCommit增加caller传入的
branch参数。StartCommit只重查PM及每个root的entry仍等于adopted seal；First VU execution的
`switch_address_space`再对目标root做最后一次同值重查。完整subtree digest已在建表与`VmCore`唯一一次
adopt时验证；adopt后页表树由kernel incarnation独占，没有合法生产写入路径。运行期只重查root的exact
entry，并按实际操作检查本地用户PTE、range与owner，不重复遍历或hash整棵external subtree。bootstrap
arena的U=0、RW data alias不改变这一ownership不变量；内核内存破坏也能改变被hash的数据，因此每次
preflight重复hash不构成独立安全边界。硬件`satp`写入以后仍只执行原有不可失败提交尾部。

只有PM root的exact supervisor entry通过重查后，First VU execution才可在一个不可中断的runtime gate内
完成`switch_address_space(None, Some(PM AS), decision vHart, ...)`、硬件`satp`、VM
active/resident-hart、formal Ready→Running/current tuple、`stvec/sscratch/sstatus`与`sret`。现阶段不为
此门引入KPTI双页trampoline或两阶段VM账本；那会改变“硬件切换后只做不可失败ledger提交”的既有
线性化点，应作为独立硬化任务。

trap 的硬件身份由 CSR 与当前 Thread 保存帧精确匹配，不能把 `sepc=0` 当作内核状态损坏。
用户跳转空地址产生的真实取指页故障同样必须进入 Fault/Kernel D90；不返回的 terminal 路径
无需生成用户 continuation。只有正常 syscall 回复才检查原 PC 与加4后的 ABI 返回地址。
这与 [RISC-V Supervisor ISA 的 sepc 定义](https://docs.riscv.org/reference/isa/v20260120/priv/supervisor.html)
一致：它保存被中断或触发异常的指令地址。

首个 formal ABI trap 的 terminal 分支必须使用另一条不返回的提交序列：从硬件
`scause/stval/sepc` 和 exact current execution 选择 synchronous fatal。在任何D90变更以前，
同一runtime gate必须同时完成formal current/publication clear预检，以及
`switch_address_space(Some(PM AS), None, ...)`的move-only VM/ASID预检；该准备事实
可以跨越D90 commit，因为D90只会使PM AddressSpace `Live -> Frozen`，不改变已封存的
ASID/root/active-hart事实。全部预检在源栈完成，首个D90写入以前切到既有kernel idle栈；
随后消费源栈计划，完成PM的generation-aware D90，使 lifecycle Thread/AddressSpace与fault domain
Frozen，并把ledger固定为`Unhealthy(PmLost)`。D90成功后
不得再调用任何可失败的预检；只能消费已准备的AddressSpace switch，以同一
relocated bootstrap receipt给出的kernel-idle `satp`提交hardware/VM hart迁移，
然后清空formal current tuple。不允许先清current再切VM；否则任何中间失效都会使
调度事实与硬件`satp`分裂。源计划消费完毕后擦除，最后进入现有 formal runtime storage
的 kernel-owned idle 入口，保持 `sscratch/sie=0`。PM 的该次提交在这里结束；
随后由内核开启独立的逐根 D90 事务，按账本选择尚无 TerminationFact 的 started ordinary root，
MM 最后。每根首写前预检自身 D90 与 scheduler future wakes，提交后消费 exact wakes，
再重置 idle SP 开始下一根。没有用户恢复或持久进度游标。PM 自身的 provider/permit 联合
Wait batch 也在 PM 首写前准备 future wakes，提交后消费，不再要求全局 registration 为零。
全根 D90 结束后，内核逐个核对 ledger/lifecycle 的精确 TerminationFact，并要求 Wait 注册数
为零，再按 ordinary/MM/PM 顺序执行 bounded IPC 回收：一次终止一个 Pending Invocation
（含实际 bulk/request-scope closure），或消费一个 provider 的 opaque IPC receipt。Live/Frozen
两侧 mapping view 按实际 AddressSpace phase 分别观察；不放宽 Published/Frozen 门。
每轮仍重置 idle 栈，无需用户 wake，且不得修补本应由 D90 完成的 Endpoint Closing。
全体required IPC receipt齐备后，原Buffer/Device/pin记录驱动下一组有界步骤：先terminal revoke
DmaWindow，再全设备quiesce、逐附件解绑、backing pin释放与resident DMA detach、fn24/WaitSource
销毁，最后经ObjectAuthority联合预检向lifecycle提交driver receipt。每轮验证全体root的原termination
和IPC事实；不增加回收游标，也不把terminal Buffer的残余引用提前清零。全Device receipt齐备后，
继续从原runtime placement slot收尾：同代Frozen owner/provider无active hart和mutation时，
BulkRevoked逐页经过认证HS scrub，再release/ack；DeviceReserved/Released验证provider范围为空
后release/ack，BulkReserved另验证exact CallerOwned Buffer并terminal revoke。MM原range registry
留在其进程页内，随后由D130回收，不重建账本。当前完成这些projection后才暂入 `wfi`；
fault/D130/HandleTable/completion仍须完成typed回收。
该序列没有 `sret`。interrupt、`SPP=1`、current/CSR 漂移或 D90/VM 任一步不一致都进入独立 fail-stop，
不得发布 PM death、清 current 或进入成功 idle 尾段。


## 2026-10-19：首个 SYSTEM ordinary Native 的完整初始能力 handoff（规范候选）

当前首个 SYSTEM consumer 的 checked EntryContract Required slots 精确为 ProcessSelf 和 Namespace，分别落在 slot 0 与 slot 1；没有 Clock、Environment 或 BootRoot provisioning。consumer 的现有 argv/entry-contract predicate、NoEnvironment、AbsentProvisioning、`answer@SOS_TEST_1` 调用与 exit status 均保持原合同。一般 StartPrepare/StartCommit 机制不因这项有限 profile 获得新的空表或隐式授权规则。

普通 ProcessSelf 仍由 exact Prepared target 的 StartStageProcessSelf intrinsic 产生；Namespace 由 StartPermit 的 CreateNamespace operation 5 按同一 13-word CoreInitialPlan 产生。plan 固定 entry contract ID、两个不同 target slots、ProcessSelf SnapshotControlBuffer rights/budget 1、Namespace READ rights/budget 1、两者 depth 0 与同一个非零 absolute deadline/epoch。factory 原 Control Buffer 另携带可选的 checked SourceObjectId/instance ordinal：同代实际 RootAssembler 对其保留的 checked candidate 作 policy attestation，UART 必须精确匹配机器批准来源；原 permit 继续封存动态 AssemblyRevision/PackageInstance，不能从静态序号推导运行名。完整 little-endian schema 见 [Native 26.0](../../interfaces/kernel-abi/native-abi-v26.0.md)。ProcessSelf v3 的 ByteChannel 创建权是独立可选 grant，不进入现有默认 ProcessSelf rights。来源、LA/permit 与 plan 由同一 checked source/profile 计算，不能由 selector、路径或 EntryContractId 单独铸造权限。

Assembler/PM 交接以 PM service revision 3 为界：PM Start 请求携带完整 13-word plan 与按固定顺序的 Move（StartPermit、Namespace、至多六个 typed extras），descriptor 216..456 bytes。PM 首次 Acquire 后 stage ProcessSelf，并将 Namespace 与 Endpoint/Byte extras 一次 stage 到各自初始 slot，以完整 tuple 提交 StartCommit。计划中的 Clock 不进入 Move：它由同一个 StageProcessSelf gate 在原 machine-facet arena 中创建并隐藏 stage，原 StartCommit auxiliary 在 Process Live/Thread Ready 前激活。Clock 的 target/epoch/permit/plan 归属不随 source handle 转移，abort 与 D90 释放原引用。capacity failure/PM death 必须在真实 object table composite 中还原两项与原 source custody；已知结果前不得以两项之一的成功替代整体结果。该服务仍使用 KernelABIRevision 26。

首个 consumer 没有 Clock。它只用自己持有的 Namespace grant 通过 `DescribeGrant` 观察实际 end/epoch，不获取 Now，也不刷新期限。PS 与 NS 同源使用最早合法 common E，覆盖 factory、PM handoff、Read、Wait、Buffer 与所有后续 cleanup。读取 `/app/program/app` 与 `/deps/answer/lib/answer.so` 使用两个固定 path Buffer、64-byte prefix 和 caller 提供的 static aligned 4 KiB response page；4 KiB 页不放在 user stack。普通 prefix/ELF magic 不是 package identity 证据，exact selected object 由真实 node/instance/index 关联与原 verifier 校验。

Namespace Read 是一次 Start 调用，descriptor path Buffer 与 exact Namespace 各作为一个同 scope Borrow。Read response 使用同一次 attempt E，positive bytes 由单个 immutable Control Buffer Move 返回，zero-byte EOF 使用 `[0,1]` 无附件。consumer 在 terminal Read 成功前不关闭请求 Borrow；terminal 后依据 Kernel 明确的 custody 结果清理 descriptor/path/Namespace/Reply，再以原 ProcessSelf ExitDeclare 正常退出。Unknown 保留 exact invocation、阶段、stable VA 与仍 Owned capabilities；不重复 Receive/Snapshot/Start/TakeResult/Reply，也不把 deadline expiry 当作 Close。

规范正文与接口目前均为**实现候选/待验证**。本节只固定首 SYSTEM 主链所需的最小 profile，不改变 NORMAL source、SYS 九根/NORMAL 四根、F2/2.1、第7/8、M1 或整代生命周期的既有范围。

## 2026-10-20：Completion durable consume 与确认（正常首 ordinary 有限交付）

完整 wire 与状态约束见 [Process Manager interface v3.0](../../interfaces/service-protocols/process-manager-v3.0.md)。PM 保留原32项 RAM DeathJournal；完整 CompletionRecord 入日志后才向 Kernel exact ACK。Assembler随后通过三个有界 Fetch chunk 取齐完整原文，以 RawStore immutable ObjectPut、per-object retention Ref 和独立业务 Head CAS 持久化；仅在 durable CAS 已知成功后，才用完整正文 digest 和 actual ACK outcome 向PM Confirm。PM只关闭原row持有的typed Coord；Close已知成功后才清RAM行并发布last-consume receipt/Reply。

Assembler在Namespace clean idle使用同步live事务栈，每步绑定原intent、operation id、exact Raw Invocation、descriptor/Buffer及owner window。任何unknown在typed decoder边界冻结原custody；不得自动重放Snapshot/Start/TakeResult、换Head基线或operation id，也不得从deadline推断完成。canonical Wait timeout/epoch mismatch经原Cancel/grace后仍hold，不Take/Close或推进后继写。正常首ordinary的严格Guest闭环、同World/cache<32>的Host33次真实行复用及原完整Host/Native/资源门已分别验收，见[实施与证据](../../../openspec/changes/c5-native-application-launch/evidence/20261020-ordinary-completion-consume.md)。task174真实profile日志满/完整Unhealthy收口及完整M1仍开放。
