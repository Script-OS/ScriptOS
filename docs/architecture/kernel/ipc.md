# IPC/RPC 权威契约、安全边界与性能路径（原 §2.16）

> **M1合同补充（D139）**：[本机调用](../lifecycle/m1-runtime-composition.md#4-本机调用边界)固定两侧kernel的有界导出/代理通道、可信origin、局部handle重建、Move escrow、未知结果隔离与Wired完成预留；无网络或gateway daemon。[Audit批次](../lifecycle/m1-runtime-composition.md#5-审计批次与有限额度)固定创建序已闭合前缀、一次一批、durable后exact ack退款和有限维护预留；不新增公开receipt或kernel摘要。SecretBuffer跨服务Move与普通调用级bulk Borrow分别规格化，不能复用Borrow来假装完成秘密所有权移交。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.16 IPC/RPC 权威契约、安全边界与性能路径

本节定义 ScriptOS 进程外调用的目标契约。早期 `Message { sender, recver, payload[32] }`、well-known PID、4-byte 注册名和固定队列只是 POC 传输证据，不是目标 ABI，也不具备安全身份语义。目标 IPC 不是“向某 PID 发送一段由调用者自述身份的字节”，而是：assembler 对 exact provider 的确定装配、IPC 管理服务建立受控 endpoint、微内核签发不可伪造 handle 并携带可信调用上下文、provider 在资源访问点执行 typed grant 策略。

性能动机参考 OSDI 2024 [*Microkernel Goes General: Performance and Compatibility in the HongMeng Production Microkernel*](https://www.usenix.org/conference/osdi24/presentation/chen-haibo)。外部论文只提供经验和测量线索；本节经用户确认的 D82–D89 才是 ScriptOS 权威约束，不能用论文中的 IC0/IC1、address token 或具体实现反向覆盖本系统边界。

### 2.16.1 性能目标与优化顺序

IPC 性能不能只用“一次陷入多少周期”衡量。系统必须同时测量并优化：

```text
total call cost
  = call frequency
  * per-call route/auth/switch/copy cost
  + queue/scheduling delay
  + nested-call amplification
  + duplicated mutable-state synchronization
  + IPC execution-resource allocation/reclaim
  + paging, audit and gateway side effects
```

优化顺序固定为：先消除不必要的调用和重复状态，再让稳态绑定与鉴权成为 O(1)，再优化本地请求/回复交接，最后才考虑扩大信任域。不得为了减少一次地址空间切换，先把普通服务放进微内核或让地址本身变成权限。

每个目标实现至少能按 `InterfaceId/InterfaceRevision/OperationId` 统计：调用次数、成功/失败、inline/attachment 字节、排队时间、执行时间、direct-handoff 命中率、调用链深度、慢路径原因、pool 水位/扩容/回收、deadline/cancel、gateway 往返与结构化错误。性能统计不记录原始 payload；完整链路只做受权限控制的有界采样，不能让观测本身成为无界内存或隐私通道。

### 2.16.2 权威分层

| 组件 | IPC/RPC 权威 | 明确禁止 |
|---|---|---|
| assembler | 从当前 `AssemblyRevision.ServiceBindings` 决定 consumer 的 `InterfaceId -> exact provider instance`；决定独立或 combined provider 形态 | 不路由每次调用，不铸造内核 handle，不按运行时同名重新求解 |
| IPC 管理服务 | 根据已批准 binding 建立/撤销 endpoint，执行受控解析、接口 revision 协商和可见性检查，维护可重建注册事实 | 不自行选择“最新版”provider，不成为 payload 数据中转站，不覆盖 assembler binding |
| SoS 微内核 | endpoint 对象与 epoch、per-process handle table、可信调用上下文、路由/队列/continuation、调度交接、handle transfer、共享映射机制、pool 与结构化死亡转换 | 不理解包版本、文件路径、用户数据或设备业务策略，不相信用户 payload 身份 |
| provider | 实现 `InterfaceId/OperationId` 的业务语义；在具体资源访问点检查对象/接口 grant；管理其 execution context、栈和服务状态 | 不凭 sender 自报字段扩权，不把自己的广泛权限自动借给 origin |
| PM | 创建/退出进程、保存 CAP 快照和死亡事实 | 不选择 provider，不代理普通调用，不成为 IPC 授权中心 |
| HiveBase/gateway | workspace 边界、跨边界来源盖章、资源账本、设备/DMA ownership；跨 workspace/机器重新封装调用 | 不把本地 handle 数值直接转发，不解释 workspace 内接口业务 |

IPC 注册表是 AssemblyRevision 和进程存活事实的可重建投影，不是第三个 provider 选择权威。IPC 管理服务故障时，已经签发且 endpoint epoch 仍有效的本地 handle 可以继续；新的解析、endpoint 发布与更新返回 `ControlPlaneUnavailable`。恢复时从 AssemblyHead、ProcessSnapshot 和 provider liveness 重建，不从残留名字表猜测环境。

### 2.16.3 Endpoint、handle 与稳定标识

`Endpoint` 是微内核持有的可路由 provider 对象。provider 先创建 unpublished endpoint；只有当 IPC 管理服务验证当前 AssemblyRevision 确实把该 `InterfaceId` 绑定到该 `PackageInstanceId/ProcessId`，接口 revision 和 grant policy 均满足时，才能发布。发布至少绑定：

```text
PackageInstanceId
ProviderProcessId
EndpointEpoch
InterfaceId
InterfaceRevision
AllowedOperationSet
Realm / Workspace boundary
Provider entry trampoline
Invocation policy
```

consumer 不持有 endpoint 内核地址，而持有 `EndpointHandle`。handle 只存在于进程的内核 handle table，逻辑上绑定 endpoint、允许的 operations/rights、有效期、delegation 限制和 revocation epoch；用户可见值只是 `(slot, generation, type)` 的局部索引。handle 数值不能序列化后在另一个进程、workspace 或机器中继续作为权限使用。

公开 IPC API 禁止 receiver PID 寻址。`ProcessId` 只是生命周期事实和审计字段，不是授权对象；PID 复用不能劫持旧 endpoint。provider 死亡时内核原子推进/撤销 endpoint epoch，未完成调用得到 `ProviderDead`，旧 handle 变成 stale；若 assembler 启动新 provider，则发布新 endpoint/epoch，只有重新解析或 reconciliation 后签发的 handle 指向新实例。仍存活的旧 generation/provider 可以继续服务绑定其旧 AssemblyRevision 的既有 handle，不能被“同名新版本”隐式替换。

handle 只能通过内核 attachment 传递：

- `Borrow`：只在一次调用/明确期限内借用，原 owner 保留所有权；
- `Move`：接收方获得所有权，发送方 handle 在发布调用时原子失效；
- `Delegate`：创建 rights、deadline、budget 和再委托深度都不超过父 handle 的子 handle。
- `DelegateExact`：wire不重复描述grant ceiling；kernel从source entry原样继承rights、absolute
  deadline、operation budget与revocation，只把delegation depth严格减1并保留source。它只适合受信
  producer已经铸成最小grant、provider仅负责转交的接口，不能作为不知道字段时的宽松fallback。

禁止在 payload 中放 handle 数值模拟传递；禁止 delegate 扩权、延长 deadline、重置 revocation epoch 或清除 provenance。

#### AUTH-1 当前实现切片：编码、授权规则和对象表分离

第一纵切已经把最容易混成一团的三种职责分开：

```text
shared::kernel_abi
  RawHandle 位布局、HandleType、TransferMode、KernelStatus
                 │ 只描述 wire
                 ▼
security
  Rights / finite Deadline / Budget / Delegation / RevocationStamp
                 │ 只证明使用或派生没有扩权
                 ▼
sos-kernel::capability
  per-Process slots / ObjectRef / generation / transfer commit
```

`shared` 不能保存 table 或对象实现，否则用户态 wire crate 会反向拥有内核状态；
`security` 不能铸造 handle 或持有用户数据库，否则纯授权规则会变成第二个授权
中心；只有微内核解释“当前 CallerContext 应该查哪张表”，并在该表中解析 local
slot。kernel 为了让这部分在进 QEMU 前可以做状态机测试，增加了同 package 的
no_std library target；它不是另一个内核或新服务，kernel binary 直接使用同一份
实现。

当前 table 容量是每 Process 32 项，只是实现参数，不进入 Native ABI。每个
occupied entry 是：

```text
local slot generation
ObjectRef { HandleType, object-arena slot, object generation }
GrantCeiling {
  Rights,
  finite BootMonotonic Deadline + ClockEpoch,
  interface-scoped OperationBudgetCeiling,
  remaining DelegationDepth,
  RevocationStamp { authority, epoch }
}
Retention = Owned | Borrowed(BorrowScopeId)
```

`GrantCeiling` 这个名字是有意的：第一切片还没有可信 subject、resource/grantor
身份和 delegation provenance，不能拿 bounds + revocation stamp 冒充 D70 的完整
Grant。完整 Grant 由后续 StartCommit 将 ExecutionContext、ObjectRef、delegation
provenance 和此 ceiling 一起绑定后形成；权限真值仍是当前 HandleTable entry，不能
从启动时 snapshot 恢复已经关闭或撤销的权利。

HandleTable 与 Process 也故意不实现 `Copy/Clone`。capability table 是 Process 的
单所有权安全边界；按值复制整张表会绕过 Duplicate/Move 的 generation 和审计
提交点。静态 Process arena 使用逐槽 const 构造，而不是靠 `Copy` 重复一个初始
值。单个 `Capability` 只允许在持有 authority gate 的内部 prepare/commit 临界区
作为暂存值复制，不能暴露成第二张可独立使用的 table。

entry 不保存内核裸指针、用户 VA、PID 路由或 payload 身份。raw handle 的 type tag
只做快速拒绝；最终仍要同时匹配 table 中 exact local generation、ObjectRef type，
以及随后 object arena 中的 generation/epoch。一个相同的 raw 数值放进另一 Process
只会查另一张 table；如果那里恰好有同值 entry，它代表的是该 Process 自己已有的
capability，不会跨表指向原对象。这正是“不依赖编号难猜”的含义。

slot 状态已经扩展为 `Vacant(next_generation)`、`Occupied`、
`Escrowed(operation, exact generation)`、
`Reserved(operation, transfer mode, source slot/generation)` 和 `Retired`。generation 0
从不签发；第一次签发为 1，Close 后先摘除 entry 再推进
generation。达到 24 bit 最大值的最后一个 handle 被关闭后，slot 永久 Retired，
绝不回绕。尚未使用过的空槽解析为 `InvalidHandle`；用过后空置、generation 不匹配
或 retired 解析为 `StaleHandle`；exact generation 上伪造 type 返回
`WrongHandleType`。Escrowed source 的 exact raw 暂时返回 `OperationDenied`，Reserved
target 的同代或未来代猜测保持 `InvalidHandle`；小于实际 Reserved generation 的旧 raw
返回 `StaleHandle`，不会解析或修改新 reservation。它们都不算用户可见 occupied，却会阻止
Process finalization，必须由 exact LaunchOperation commit/abort 收口。

Close 只完成 local 摘除，所以即使 provider/object 已经死亡、撤销或过期也必须
成功；但它不是“先删 entry，以后有空再清理”。当前机制已经要求调用者同时提供
`ObjectAccess` gate：Close 在摘除 exact slot/generation 后立即调用不可失败
`release(ObjectRef)`；Duplicate、Borrow、Delegate 则只在 target slot 全部预留完成
后调用可失败 `retain`，retain 前缀失败会逐项 release 回滚，table 尚未发生任何
变化。对象引用计数和析构 receipt 不能依赖 provider RPC，也不能晚于 local commit
才临时猜测引用归属。

但“local Close 不等待 provider”不等于“删除 entry 后忘掉对象”。Reply、
Invocation、Borrowed mapping、one-shot permit 等 kernel object 必须有本地、不可
失败的 release hook；hook 负责减少 exact object generation 的引用、解除临时映射
或把遗留状态并入 D90 attachment snapshot，随后 provider 业务清理才可以异步。
第一机制切片固定了 hook 契约；当时的 `BufferArena` 尚未接入正式对象输入，旧
create 只产生空表，退出时因缺少 object gate 而要求 table 完全 quiescent。
当前受限 formal 路径已由 `sos-kernel::objects::ObjectAuthority` 组合 Buffer/Device
对象引用和 IPC 的 `IpcObjectRouter`/`IpcAuthority`；Live `install_live` 把 exact
object generation 转入 HandleTable，D90 `close_all` 经同一 `ObjectAccess` 释放引用。
Escrowed/Reserved 仍须先由 exact operation 收口，不能靠退出时猜测归属。File/VFS
尚未进入该正式对象路由，完整 D70 Grant 与普通用户/DataGrant 仍按后置门验收。
provider 进程的 Endpoint 析构 receipt 是 D90 的 opaque `IpcReclaimReceipt`：只有完整
`IpcAuthority::provider_died` 能在关闭 owned endpoint、终结 in-flight invocation 并释放
request scope 后铸造；lifecycle 只接受其中绑定的 exact provider Process generation，PM
不能用枚举值或布尔位代签。finalize 的 `close_all` 只释放仍在 table 中的 local handle 引用。
旧 `create_process` 仍只创建空表；受限 formal StartCommit 则发布已封装的
InitialHandleTable，不靠 PID、镜像位置或服务角色补铸 handle。
`close_all` 先拒绝未收口 escrow，再以同一 handle/lifecycle gate 完成“摘
local entry + release exact object reference”，最后才允许地址空间 finalization。

授权派生不是“取个看起来更小的数”而是逐域证明：requested rights 必须是父集的
子集；deadline 必须属于同一 ClockEpoch 且不更晚；operation budget 不得增加；
delegation depth 不得增加；RevocationStamp 必须逐字保留。Restrict 和
same-process Duplicate 使用同一收窄规则；Delegate 与 DelegateExact 还必须实际消耗至少一层深度。
DelegateExact的40-byte wire record除source handle、mode外必须全0，任何非零restriction字段都拒绝；
这避免provider复制machine policy，也避免kernel静默忽略一组看似有效的caller ceiling。
Borrowed entry 可以在同一 Process 内 Duplicate，但副本继承 exact BorrowScope；
它不能再次跨 protection boundary transfer，因此无法通过 Move/Delegate/DelegateExact 把一次
调用的临时借用变成长寿命 capability。

这里的 `OperationBudgetCeiling:u64` 不是全系统通用“资源币”。它只在 exact
`(HandleType, InterfaceRevision)` 定义的 budget domain 内解释，schema 必须固定
单位、消耗点和未用额度的处理；不同 interface 的数值不能相加、比较或互换。
CPU、物理内存、I/O bytes/queue entries 等多维资源继续由可信
`CallContext/BudgetSet` 记账，并同时受 workspace/resource quota 约束。这样 handle
可以对自身操作次数/工作量做便宜的单调收窄，又不会让一个标量掩盖真实资源账本。

request attachment 不是普通的“立刻跨表复制”，而是绑定 exact Invocation 的三阶段
事务。它在内部只有 `Prepared -> PublishedUndelivered -> Delivered`，任一未交付终态
进入 `Released`；这些不是新的用户对象或 ABI 状态，而是同一 attachment reservation
的内核阶段：

1. **Prepare**：在 source/target Process authority gate 内一次复制并解析 descriptor，
   拒绝超过八项、同一 source slot 重复、stale/type 错误、borrowed source 再 transfer
   和任何 schema/Grant 不匹配。为 target 预留全部不可见 slots；Move 进入可精确恢复
   原 slot/generation 的 escrow，Borrow/Delegate/DelegateExact 为 reservation retain exact object
   reference。任一失败都 release retain 前缀、恢复 Move 与 target vacancy，两张表对
   外逐字不变；
2. **Invoke publish**：caller InvocationHandle、Endpoint FIFO entry、readiness 与全部
   attachment reservation 在同一线性化点发布。只有此时才推进 Move source
   generation，原 object reference 转归 reservation；Borrow/Delegate/DelegateExact source 保持
   可用。target reservation 仍不可解析，provider 不能绕过 FIFO 提前看到附件；
3. **Receive delivery**：exact provider 成功从 FIFO 领取 request 时，全部 target
   reservations 才一次转为可解析 handle，并与 kernel-observed CallerContext 和不可变
   request 同时交付。若 cancel/deadline/provider death 在 Receive 前先赢得 terminal，
   Move reservation 被 release 而不复活 sender slot，Borrow/Delegate/DelegateExact retain 被
   release，未发布 target slot 恢复原 generation。Receive 后 Move/Delegate/DelegateExact 服从普通
   target handle 生命周期；Borrow 在 invocation terminal 时按 BorrowScope 一次撤销并
   推进 target generation。

`Send` 在 Receive delivery 点就立即 terminal，且不产生 provider 可控的 Reply
生命期，因此只允许 `Move | Delegate | DelegateExact` attachment。`Borrow` 必须在任何 escrow/
reservation/FIFO effect 前以 `InvalidDescriptor` 拒绝；否则 Receive 返回时 BorrowScope
已终结，将会交付一个 provider 还未执行就 stale 的伪 handle。需要临时
借用的单向业务必须改用 `InvokeStart` 并以 Reply/cancel/deadline 作为可验证
terminal，不增加一个隐藏 Send acknowledgement 对象。

这个划分同时保证两件事：publish 成功以后不能把 Move 假装成“从未发生”而交还给
sender；Receive 以前也不能为了减少一次提交就让 provider 提前解析 handle。descriptor
只在 Prepare 前由 immutable BufferHandle exact window 读取一次，之后所有阶段只使用
kernel-owned fixed arrays，不能在排队后重新读取可能变化的调用者内存。

Native provider 必须真实取得上述 immutable request 和 kernel-observed
CallContext，不能只收到 ReplyHandle。D70/D109 因此固定一个 authority-free 的
`ReceivedInvocationEnvelope v2`：它包含 exact interface revision/operation、CallId/
deadline/audit trace、received Endpoint ObjectRef/Epoch、origin/current-sender sealed identity、
inline/descriptor words 和已发布的 provider-local attachment raw handles；不包含内核裸指针、caller
HandleTable snapshot/grant digest、物理地址或可回送的身份权威。每个caller identity中的workspace直接是
`WorkspaceGeneration`，不能由WorkspaceId、issuer revision或payload推测。canonical little-endian layout
和400-byte ceiling由Native ABI v5固定，共享decoder只验证bytes，不恢复capability。

v2 header固定192 bytes：原0..64的request/call/deadline/audit字段保持相同；64..68是received
Endpoint object slot，68..72是nonzero object generation，72..80是nonzero EndpointEpoch，80..136是
origin identity，136..192是current-sender identity，随后才是inline/descriptor/attachment arrays。
`ReceivedCallerIdentity`保持56 bytes，但原reserved 12..16改为nonzero workspace generation，10..12仍为零。
max envelope因此由384变为400。该mandatory identity改变要求`KernelABIRevision 4 -> 5`且删除v4/
envelope-v1 decoder，不保留双路或Entropy私有补丁。

Receive 不为每个请求再创建 Buffer/InvocationContext 对象，也不要求 provider
先有可写共享 Buffer；它把信封 copyout 到 current provider AddressSpace 的一次性
local range。这与 AtomicWait/ProcessSelf control snapshot 使用同一条边界：VA 只在
当前调用的 exact AddressSpace 中立即解析，不持久、不跨 Process、不成为
capability。但 Receive 的线性化更严格：先根据 live queue head 和尚不可见的 target
reservation 计算 exact bytes，再验证并短期固定 U=1/writable/resident/非Device/非guard
的整段输出。`ReceivedInvocationEnvelope.revision` 是 copyout 的发布标记：kernel 先把
该 4-byte 字段清零，再写入其余 canonical bytes；任一步 fault 都保持当前 Pending 队头、
Reply/attachment reservation 与 HandleTable publication 不变，provider 也不能把 revision=0
的残留解释成有效信封。只有全部可失败检查和主体 copy 都成功后，kernel 才在同一个
runtime gate 内不可失败地弹出 FIFO、发布 Reply/attachment handles、标记 Received；最后
写入 canonical revision，发布 exact envelope。最后一次 4-byte store 仍受同一个
`CurrentUserRangePermit` 保护；若它在 resident/PTE/runtime gate 未变化时仍 fault，属于 kernel
不变量破坏而不是可回滚的用户错误。成功返回以前 revision 不得可见，失败返回以后用户必须把
整个输出区视为未定义。不能在弹队后调用普通可失败 uaccess，也不能为绕过这条规则映射一个
所有 provider 共享的接收页。copyout permit 不进入 Invocation/恢复 journal，返回用户态前必须释放。

这里的“短期固定”不是第二套 ResidentPage pin 状态，也不新增 HandleType。kernel 只维护一个
`CurrentUserRangePermit` 形态的局部线性值：它必须由 lifecycle authority 在持有当前 runtime
mutation gate 时，从 production scheduler publication 的 exact Running Thread、Live Process 与
`CURRENT_ADDRESS_SPACE_SATP` 投影取得当前执行身份；VU payload、raw PID、well-known slot 或调用者传入的
`satp` 都不能参与构造。authority 随后要求当前 Thread 的 lifecycle slot 仍属于该 Live Process，并使
该 Process 的 `StartFact(process,lifecycle_epoch,address_space)`、Live AddressSpace 的 owner/ASID/root
和 production Process 保存的 `satp` 全部一致，再由 root/ASID 重新计算 `satp` 作逐位核对。
`StartFact.thread` 只记录初始线程，不能被误用为“进程永远只有一个线程”的限制；任何真正的 current
Thread 仍须以 exact ObjectRef/generation 在同一 Process 下验证。任一事实漂移都在 IPC/Buffer effect
前 fail closed。

permit 的范围固定为本次 immediate uaccess 的 exact `local_va..local_va+bytes`。通用控制/IPC
范围的当前 ABI 上限为 480 bytes；[Native AuditDrain](../../interfaces/kernel-abi/native-abi-v9.1.md) 使用既定的固定 656-byte typed Write permit，
不扩大通用上限。两种范围都最多覆盖两个 4KiB resident leaf。每个覆盖页都必须同时命中一条 Live MappingRecord、
位于 record 正文而非两侧 guard、PTE 为 U=1 且具本次需要的 read/write 权限、leaf owner 为
ResidentPage 而不是 Device，并记录 exact MappingId/generation、ResidentPageId 和权限快照。相邻两个
合法 MappingRecord 可以共同覆盖一个跨页 range；安全边界是“每一个 byte/page 都有独立完整证明”，
不是人为要求同一个 mapping。DownwardStack 的 reserved-but-uncommitted 部分没有 resident PTE，因此
自然拒绝，不触发 pager。

这个 permit 不 `Clone`、不 `Copy`、不序列化，也没有 generation slot、引用计数或长期 pin counter。
它的 Rust lifetime 借用 exact lifecycle authority，令安全代码在 permit 存活期间不能执行
map/unmap/protect/freeze/reclaim；production 单 hart 还由同一 trap gate 保证 scheduler 与 Process table
不变化，未来 SMP 必须把相同语义放进同一显式 runtime lock，不能只靠原子读取几个字段。复制必须在
permit 生命周期内打开最窄的 SUM 窗口并立即关闭；窗口内 fault 由 kernel fault-safe recovery 转成
`InvalidUserBuffer`，不得派发用户 pager、重试半个 IPC 事务或让 permit 跨 trap 保存。具体实现固定为
一个不阻塞的汇编 leaf copy：`sscratch=1` 只包围 exact 用户 load/store，kernel buffer 的 load/store
发生时 marker 必须为 0；entry 仅接受该 marker 下两个已知 instruction PC 的 load/store access/page
fault，并把它们重定向到清 SUM/marker 的失败尾段。错误 PC/cause、kernel buffer fault 或 copy helper
之外的 S-mode trap 继续确定性 panic，不能被一个宽泛的“uaccess active”状态误报成用户错误。这里不
切换 `stvec`，也不新增全局恢复状态、exception table、恢复栈或 pager journal。permit 释放不产生
receipt，因为它从未改变长期 authority state；需要跨 gate、跨进程或异步保存的内存必须使用正式
Buffer/MemoryObject transfer/pin 协议。

formal production 的 HandleTable publication 物理上位于独立的 `FormalPublicationState`，而 lifecycle
authority 只经 publication trait 投影它。`CurrentUserRangePermit` 存活时不得再次调用
`lifecycle.live_handles[_mut]` 绕过其整 authority 借用；Receive/TakeResult 若需在 body copy 与revision publish
之间修改当前 HandleTable，只能在同一个唯一 runtime gate 内使用已经重验 current Process/Thread/SATP 的
`FormalPublicationState::exact_current_handles_mut` 投影。这个投影只改变 capability table，不授权任何
AddressSpace/lifecycle mutation。没有uaccess permit的Start/Reply也不得同时保留publication的current-table
引用再经lifecycle取表：必须先用只读current table解析exact Endpoint/Reply与peer identity，释放该借用，然后
一次取得`SameProcess`单表或不同slot的`live_tables_mut`双表；同slot异generation必须作为stale拒绝，禁止连续
两次`live_handles`或把同一表伪装成两个`&mut`。

result attachment 是反向绑定同一 exact Invocation 的独立三段事务，不是
request BorrowScope 的延长：

1. **Reply Prepare**：provider 的 result descriptor 复用同一 canonical envelope，
   revision 1 要求 scalar words 为空、count 与 control 一致，且只接受
   `Move | Delegate | DelegateExact`。`Borrow` 作为 `InvalidDescriptor` 拒绝，因为 result 离开
   Reply 后没有可信的 provider-local BorrowScope；当前正被消费的 ReplyHandle 也不能
   同时作为 result source。全部 provider source Grant、revocation/deadline、重复 slot
   和 caller table 容量在 effect 前验证；Move 进入可回滚 escrow，Delegate retain
   exact reference，caller slots 仍不可见；
2. **Reply terminal publish**：只有 Reply 赢得 `Pending -> Terminal(Success)` 时，
   terminal fact 才固化 attachment count，全部 caller reservation 才标记为已发布，
   并永久推进 Move source generation。如果 deadline/cancel/provider death 已先赢得
   terminal，或 Reply 在线性化点发现 deadline 已到，则撤销未发布结果：Move 的原
   raw generation 精确恢复，Delegate/DelegateExact retain 释放，不留下半个 caller reservation；
3. **TakeResult delivery / abandon**：带 `Invocation.TakeResult` right 的 exact
   InvocationHandle 先重查全部 child Grant，再一次将全部 caller reservation 变为
   可解析 handle。消费位属于 Invocation object，不属于 raw slot；因此 duplicate
   InvocationHandle 中只有一个能领取，后续返回 `AlreadyCompleted`。如果 child 在
   terminal 后、TakeResult 前被撤销或过期，terminal status/inline fact 不得改写；
   TakeResult 返回独立 delivery status，释放全部 reservation 并一次性消费取回权，
   不允许永久失效的结果反复占用 table slots。

`TakeResult` 的 result-envelope copyout 也是一次发布事务，不能把“没有 result attachment”误解成
可以先消费结果、再尝试写用户内存。production dispatcher 必须先取得 move-only
`PreparedTakeResult`：它绑定 exact Invocation capability/revocation、object-level 尚未消费的 terminal
result、caller HandleTable snapshot、canonical encoded bytes 与 `attachment_count == 0` 的当前切片边界；
随后用 current AddressSpace 的 `CurrentUserRangePermit` 把 revision 清零并写入 body。只有 body copy
已经成功，IPC authority 才能不可失败地提交 `result_taken`，再由同一个 permit 发布 canonical revision
和 trap reply。用户地址、PTE、table 或 Invocation fact 在 prepare 后漂移属于同一 runtime gate 的内核
不变量破坏；prepare/copy body 之前的普通失败必须保持 result 可再次领取。现有直接返回
`TakeResultCommit` 的 convenience path 只能供无需用户 copyout 的机制测试/内核调用，active formal
dispatcher 不得复用它制造“copyout 失败但结果已消费”的半提交。

带 result attachment 的正式路径不得退回“先 delivery/consume、再 copyout”的 convenience API。
B3b2b 在同一个 `PreparedTakeResult` 事务上增加 result reservation 的只读预览：prepare 先重验
exact Invocation capability/revocation、terminal result、caller table snapshot 和全部 result reservation，
再以将来实际发布的 raw handle 编码 revision 0 envelope；此时 handle 仍不可见、`result_taken` 仍未推进。
current AddressSpace permit 完成 revision 0 与 body copy 后，commit 在同一 gate 内再次预检并按 canonical
attachment 顺序发布这些 exact raw handle，随后才消费 one-shot result，最后发布 final revision。commit 前的
copyout、table、grant 或 result 漂移必须保持 result 可再次领取；attachment 已发布后的 final revision fault
只能 fail-stop，不能回滚、重新签发 handle 或把结果伪装成未领取。零附件与带附件共用这一枚 prepared token，
不得增加第二套 result-delivery journal、HandleType 或长期 authority。

若第一次 delivery preflight 已确定某个 published child grant 过期、撤销或永久不可交付，prepare 仍是零effect，
但必须固定一份 `delivery_status != Success`、delivered count为0、全部handle为INVALID的结果信封。用户copyout
失败仍可abort并保留结果；信封body成功写入后，commit才释放整组result reservations并消费one-shot result。
这不会改写已经发布的transport/provider status，也不会让永久失败的reservation靠重复TakeResult无限占槽。
它与“成功preview以后发生table/grant漂移”不同：后者必须在首个delivery effect前abort原token，由下一次
TakeResult重新分类并生成对应信封。

`Invocation.Close` 是无 copyout 的本地观察权释放事务。prepare 绑定 exact raw slot/generation、
Invocation object、table snapshot、observer 数量及 terminal/result 状态；最后 observer 还须预检
全部已发布 result reservations，数量必须与 immutable result 一致。重验通过后，commit 先释放
未领取附件并一次性消费结果，再摘除 handle、释放 object reference。prepare/drop 无副作用，
非最后 observer 不消费结果，Pending Close 不取消 Invocation。当前 formal 闭世界不允许 Invocation
观察 handle 跨表迁移，因此当前表的 observer 数量就是这条释放路径的边界。

Close 不使用 grant，不要求 provider 仍存活。ordinary SYSTEM root 在 Unhealthy 下仍可通过
canonical Invocation Close 释放自己的 local slot；入口与回复使用现有 terminal current-root proof，
重验完整 StartFact、published topology 和 hardware frame。此例外不开放 Wait、Cancel、TakeResult、
Audit Drain 或新 Invoke，也不替代 D90 和 PM whole-generation teardown。

“无人领取”是正式终态，不是泄漏例外。若 caller 在 Reply 之前已关闭所有
InvocationHandle，成功 Reply 仍会提交 Move，然后立即释放无观察者的 result
reservation；不能因为接收者离开就复活 provider source。若最后一个观察 handle 在
terminal 后、TakeResult 前 Close，则先 abandon 结果再释放 Invocation reference；
Close 仍不等于 Cancel。该规则已收入通用 HandleTable meta Close，因此不存在绕过
typed IPC method 的泄漏通道。Process finalization 可以无条件释放已 publish 的
reservation，但遇到未 publish escrow/reservation 仍必须拒绝并要求 D90 先中止 exact
transaction，不能局部 close 后再报错。

StartCommit 的 InitialHandleTable staging 不是普通 invocation attachment。
`prepare_initial_handles` 只接受长期 `Move | Delegate`：Move source 从 Occupied 进入
Escrowed；Delegate source 保持可用，但在任何 table mutation 前为不可见 target
reservation retain 一个 exact object reference。invocation-local Borrow 在
StartCommit 返回时就应失效，因此作为 initial handle 一律拒绝，不能借启动事务延长
BorrowScope。全部 source、Grant 收窄、重复 slot、target 容量和 Delegate retain
通过后，target 才从 Vacant 进入不可见 Reserved；retain 前缀失败会逐项 release，
两张 table 仍逐字不变。

commit 在发布前对每个 reserved child Grant 重新核对当前 revocation stamp 与
BootMonotonic deadline，任何对象死亡、撤销或过期都保持全部 target 不可见。全部
通过后才一次发布 target raw handles，随后推进 Move source generation；Delegate
source 不变，prepare 所持 reference 转归 target entry。abort 则把 Move source 的原
Capability、raw handle、slot 和 generation 逐字恢复，release 每个 Delegate
reservation 的 reference，并把 target 恢复为未消费 generation 的 Vacant。这里用
exact generational internal operation object 作为当前机制测试 key；它仍使用历史
typed `StartPermit`，重复提交/中止的最终幂等结果由同一状态机保存。第一批成功
InitialHandle staging 会把 permit 固定到 exact coordinator Process generation；此后
普通 IPC attachment 也必须拒绝再次 Move，不能借另一条 transfer 入口绕过启动事务。
通用 meta Close 不持 lifecycle authority，对 StartPermit 也必须 fail closed；只有
lifecycle-aware Close route 可先 terminal-abort，再释放本地 observation。
协调者 D90 在 freeze 前闭包中止其未提交 child permits；未来 production IPC 对
未交付 StartPermit Move 的 terminal cleanup 必须进入同一个 lifecycle release hook，
不能仅调用不理解 permit 状态的外部对象 release。当前机制因此在共用
attachment 最终预检层同时拒绝 request/result 中的 StartPermit，只开放
lifecycle-owned InitialHandle Move；只能在 composite release 与 D90 同权威接通并
具备 terminal-cleanup 对抗证据后删除该 fail-closed gate。

formal meta dispatcher 也已经存在于同一 kernel mechanism library：它只接收经过
`shared::kernel_abi::decode_request` 的 `CapInvokeRequest`。Restrict/Duplicate 先按
Buffer interface Read right、当前 ClockEpoch/deadline 和 revocation stamp 解析 exact
Buffer object，先要求授权窗口恰好 32 bytes，再以明确的小端序读取
GrantRestriction；失败结果的 `a1..a3` 全为 0。Close 不读取 buffer、deadline、
revocation 或 provider 状态，直接走 local release hook。非 meta operation 当前明确
返回 UnsupportedOperation，绝不回落到旧消息入口。不可变控制 Buffer arena 已经由
真实 dispatcher test 使用；0/1/2 formal dispatcher 也已按 ProcessAbi 接入
production trap。早期 D114/C3 阶段尚无完整 ScriptOsNative 进程与正式对象输入，
那是机制切片当时的限制。当前受限 BootRoot formal StartCommit、Native VU trap 与
生产 composite object authority 已接通；generic helper 的非 meta
`UnsupportedOperation` 不代表正式 typed IPC 路径缺失，也不代签普通用户应用验收。

普通 invocation descriptor 的第一段真实读取边界也已经落下。
`read_invocation_descriptor` 先从当前 Process HandleTable 解析具有有效 Read grant 的
exact Buffer object，重查 ClockEpoch/deadline/revocation，再一次读取授权 window；
读取以后不再保存 Buffer 引用或用户地址。revision 1 固定 `word_count <= 16`、
`attachment_count <= 8`、最大 480 bytes，并只接受
`header -> u64 words -> 40-byte attachments` 的无 gap/无尾随紧凑布局；空 section 的
offset 必须为 0，非空 offset 只能是规范计算结果，Buffer window 必须恰好等于
`total_bytes`。解析结果进入两个 fixed kernel-owned arrays，同时拒绝 attachment count
与 control 不一致、保留位、非法 transfer mode 和重复 source slot。

同一 HandleTable mechanism 已经实现三阶段所需的真实状态转换，而不是保留在文档：
Prepare 共用 InitialHandle staging 的 `Escrowed/Reserved` 状态，允许 request 的
Borrow/Move/Delegate/DelegateExact；Invoke publish 只把 reservation 标为已发布并推进 Move source
generation，target 仍不可解析；Receive delivery 重查全部 child grant 后才一次发布
target raw handles；publish 前 abort 恢复 Move exact generation，publish 后 terminal
release 则绝不复活 Move，并清理未交付 reservation 或已交付 BorrowScope。

这组原语已经接入同一个 `IpcAuthority` slow-path gate。InvokeStart 在 Endpoint/policy
preflight 后一次读取 descriptor，将额外 words 保存到 immutable Invocation request，
再以 caller/provider 两张 exact HandleTable 准备 reservation；enqueue 成功才推进 Move
并发布 request，enqueue 前任何失败都会 abort Invocation 与全部 staging。Receive 在
弹出 FIFO/创建 Reply 前重查 attachment grants，随后才一次发布 provider handles；若
撤销或对象死亡使 head 永远不能交付，内核先把 exact Invocation 终结为可信 transport
failure、释放 reservation并清扫 queue head，而不是让坏 head 永久阻塞 FIFO。
Reply、Cancel、per-provider deadline expiration 与 provider death 都在赢得 terminal
后清理同一 BorrowScope/未交付 reservation。`IpcObjectRouter` 只把
Endpoint/Invocation/Reply 路由回现有 arenas，其余 Buffer/File/device kind 交给外部
production composite authority，避免 IPC 模块反向拥有所有对象。

Cancel通过grant检查后，仍须由Invocation authority按同一operation deadline仲裁：
`now >= deadline`生成Deadline终局，只有deadline之前才生成Cancelled。grant在截止tick当刻
仍允许使用，不代表操作尚未到期。Cancel入口复用同一prepared terminal、request cleanup和
joint wake事务；prepare/drop不改变Pending，已提交的Reply/Deadline/Cancel终局不再改写。

operation deadline始终是request中唯一决定Reply、expiry与Cancel竞争的期限；InvocationHandle
的观察授权期限与它分离。Start在prepare时把当时已核验的exact Endpoint grant deadline固定为
Invocation的effective observation deadline，供Wait、Cancel与TakeResult共同检查。DelegatedCall
还必须与已核验的parent Reply grant deadline取同一ClockEpoch内的较早值；epoch不同直接拒绝，
不能只比较ticks。源Endpoint/Reply handle随后Close或Restrict不回溯修改已经mint的Invocation
grant，也不能刷新或延长它。Close仍是无deadline的local observation release，不读取grant；
现有formal provenance重验与Unhealthy限制不因观察期限分层而放宽。Send不产生观察handle，digest
以operation deadline作为确定的observation deadline编码值。

这组机制测试证明 request attachment 与 result Move/Delegate/DelegateExact 可经
one-shot TakeResult 反向交付。当前受限 BootRoot VU formal 路径已组合
Endpoint/Invocation/Reply arenas，并在 Active BootGeneration 的当前代政策下
校验操作；provider death 由 IPC authority 收口后铸造 exact
`IpcReclaimReceipt`，供原 D90 lifecycle 路由消费。host 机制测试与既有 C4 guest
验收各有证据边界，不能据此宣称完整 delegation/audit/resource-charge provenance、
普通用户/DataGrant 或 C5/M1 已验收。

当前内核是单 hart，trap 临界区已经提供上述 gate 的独占性；这不是 SMP 语义的
替代。T5 必须让 close/invoke/move/revoke/D90 freeze 在同一个 per-Process
authority/lifecycle gate 上竞争，并证明 publish 线性化，禁止另做一套“多核快
路径”。同理，现有旧进程创建接口没有 StartCommit、可信 ExecutionContext 或
InitialHandleTable，因此只创建空表，不按 PID、镜像位置或 well-known 服务角色
偷偷补 capability。受限 formal StartCommit 已原子绑定其封闭 roots 的
`(UserId, WorkspaceId, PackageInstanceId, ProcessId)`、当前 HandleTable provenance 和
initial handles，formal `cap_invoke` 已接入 production trap、composite object
authority 与 typed operation；普通用户及完整 D70 的正式可用仍按各自后置门验收。

##### IPC-1 当前 Endpoint 切片：publication 引用、epoch 与 bounded FIFO

当前 `sos-kernel::endpoint` 已经实现 fixed-capacity typed generational Endpoint
arena。对象状态严格单向：

```text
Unpublished
  -- sealed publication commit --> Published(endpoint epoch, publication fact)
  -- provider death -------------> Dead

Published
  -- provider death -------------> Dead(next endpoint epoch)
```

provider 创建 Unpublished 对象时只获得一个 root-handle reference，同时分配唯一
receive WaitSource。publish 固化 package instance、workspace、interface id/revision、
operation-set fact 和 invocation-policy fact，并增加一个内核 publication reference；
所以 provider 关闭本地 root handle 只失去该观察/控制引用，不会让已经签给 consumer
的服务绑定凭空消失。provider death 才释放 publication reference。最后一个外部引用
释放后对象 generation 才推进，用尽则 Retired。

`PublicationPermitArena` 已把 publication 收成一次性内部 permit。普通 Assembler 路径从
Live `SealedCaller` 核对 package/workspace/issuer；BootServiceSet 路径不能伪造一个尚不存在的
Live caller，而是在受保护 boot source 仍存活时直接借用 move-only `BootRootLaunchDraft`，从中
取得 exact Process/package/workspace/BootGeneration issuer，再把 machine-approved profile、
Endpoint 和 provider 一次密封。prepublication rollback 只能按 exact permit generation、Endpoint
与 provider 撤销并推进 permit generation，不能取消另一个 provider 的授权。启动 composite
消费时仍须逐字复核这些事实；重复成功消费返回原 EndpointEpoch。`EndpointPublication` 仍是
permit 内的不可变 fact，不是用户 ABI descriptor。低层 `publish` 只在 permit 校验之后做机械
提交；生产 trap 仍不得直接调用它。entry trampoline 当前是不透明 `TrampolineId`，不是用户 VA。

Published Endpoint 自带有界 FIFO 和 request readiness。队列项只有 exact
`Invocation ObjectRef(kind, slot, generation)`；CallerContext、payload sender、PID
数值和用户地址都不进入路由身份。enqueue 在 queue-full 或 readiness sequence 已不可
推进时保持 endpoint/queue 不变；成功则和 WaitSource readiness publish 位于同一个
EndpointAuthority+WaitCore gate。Receive 必须来自 exact provider Process 和当前
EndpointEpoch，FIFO 非空才取项；伪造 provider、旧 epoch 和空队列分别得到
OperationDenied/OperationDenied/WouldBlock，均不改变队列。provider-side wait grant
必须同时含 `Receive` 与 `WaitReceive` right，interest 当前只能是
`RequestAvailable`，consumer Invoke handle 不能借普通 Wait right 冒充 receiver。

provider death 先只读枚举 exact provider 的全部非 Dead endpoint 和 Pending invocation，
预检每个 receive/invocation WaitSource、audit 与 accounting release；任一失败必须保持所有
queue/source/object 不变。通过后才以不可失败半段把 endpoint 置为 Dead、非回绕推进
EndpointEpoch、销毁 receive source并按 FIFO drain queued Invocation，再令全部 Pending
Invocation 赢得 ProviderDead terminal、释放 request scope 与 queue reference。该 gate 最后
铸造 opaque `IpcReclaimReceipt(provider ObjectRef)`；重复调用观察相同 reclaim 身份，但本次
invalidated/drained 计数允许为零，计数不是权限或 receipt identity。当前 `IpcAuthority` 已实现
这个 composite death gate；production Process D90 尚未调用它。

##### IPC-1 当前 slow path：HandleTable、queue reference 与一次性 Reply

`sos-kernel::ipc_core::IpcAuthority` 同时持有 caller/provider HandleTable 调用边界、
EndpointArena、InvocationArena、ReplyArena 和唯一 WaitCore，已经形成第一个不经过
PID Message 的完整 mechanism slow path：

```text
caller local EndpointHandle
  -> fixed-cost grant + exact Endpoint publication/policy check
  -> Invoke: reserve caller InvocationHandle slot + queue/source capacity
     Send:  queue/source capacity only; caller table 不必留新 slot
  -> create immutable Invocation request and wait source
  -> Invoke: publish caller InvocationHandle + exact endpoint FIFO entry
     Send:  publish FIFO entry only; 入队成功即对 caller 完成

provider local EndpointHandle(Receive)
  -> verify trusted current provider + current EndpointEpoch
  -> Invoke: reserve provider ReplyHandle slot, pop exact Invocation,
     transfer queue reference to Reply object, deliver one-shot ReplyHandle
  -> Send: pop exact Invocation, deliver kernel-observed caller + immutable
     request, Success-terminal the one-way object, reply = INVALID

ReplyHandle.Reply
  -> verify local slot/right/revocation + trusted provider + live endpoint epoch
  -> compete for Invocation terminal
  -> consume object-level Reply once + close current raw ReplyHandle
  -> release Reply-owned Invocation reference
```

InvokeStart/Send 的次序有意不把失败留给 commit 后：caller result handle vacancy（仅
Invoke）、Endpoint
queue vacancy、下一次 readiness sequence、Invocation/source capacity、Endpoint grant
的 type/right/deadline/revocation、expected interface revision 和 immutable operation
policy 都在 publish 前检查。Invocation request 固定 expected revision、非保留
OperationId、inline count 与 canonical inline words；provider 看到的是这份 kernel
object fact，不能在 Receive 时从另一块用户内存重新解释。当前
`InterfacePolicyAccess` 是 immutable operation-set registry 的查询 facet；它不允许
每次调用重新按接口名字或最新版 provider 求解。

每条 endpoint queue entry 必须拥有独立 Invocation reference。不能拿 Pending
continuation reference 同时冒充 queue ownership：Cancel/timeout 会释放 continuation；
若 caller 又 Close，队列将只剩 stale ObjectRef。Invoke 的提交顺序是 create 产生
caller handle + continuation 两个 refs，enqueue 前再 retain queue ref；Receive 把
queue ref 无增减转交 Reply object。Send 的 create 只有 continuation，enqueue 前同样
retain queue ref；caller 不持有 InvocationHandle，因此不能 Cancel/TakeResult。
Receive 领取 Send 后在同一 gate 内 Success-terminal 并释放 queue ref，不铸造
ReplyHandle。满队列不得丢弃，背压为 `ResourceExhausted`（v1 `KernelStatus` 尚无独立
`QueueFull` 值）。terminal queue prefix 被清扫或 provider death drain 时才 release
queue ref；Reply 成功、AlreadyCompleted consumption 或最后 ReplyHandle Close 时
release Reply ref。这让每一条结构边都对应一个可审计引用，而不是靠对象“应该还活着”。

Receive 不把已经 Cancel/timeout/provider-terminal 的旧 queue entry 交给 provider。
它在 bounded FIFO 中清扫 terminal prefix、释放 exact queue ref，再尝试第一个
Pending entry。整个“连续 terminal prefix + 至多一个 Pending head”是一次不可分割的
Receive 事务，不是若干个可被 provider 观察的 pop：各个由本次调用新赢得 terminal 的
Invocation source 按 FIFO 顺序各发布一次，已经 terminal 的 entry 不重复发布；Endpoint
source 只在最终 FIFO 状态上发布一次，readiness 为最终的 empty/nonempty level，sequence
也只推进一次。这样同一 future-readiness batch 不含重复 source，sequence 表示一次可观察
的 Endpoint 状态转换，而不是内核为清理不可交付 entry 执行了多少步。当前逐 entry
dequeue 都推进 Endpoint sequence 的机制实现必须按这一契约替换，不保留兼容语义。

Receive prepare 必须在任何清扫、terminal、Reply reservation、attachment delivery 或
copyout publication 前完成整个有界事务的可失败检查；commit 按“新 terminal 的
Invocation source（FIFO 顺序）→最终 Endpoint source”的 canonical event 顺序提交，并
断言实际 WakeBatch 与预演全等。若清扫后才发现 provider handle table、reply pool 或
copyout 无容量，整次调用仍为零修改普通错误，不再允许用 `Failed { status, wakes }`
表示半次 Receive 已经发生。现有该返回形态只属于待删除的旧机制缝，不能进入 active
formal dispatcher。

事务工作集还受 kernel stack profile 约束。当前 C3 签名机器策略的 MM、block、raw
Endpoint queue 都是 4 units，rng 是 2 units；B3 formal Receive 因而只接受 generation
admission 已证明 `resource_units <= 4` 的 Endpoint，并以“最多四个 prefix action + 一个
最终 Endpoint publication”构造短生命 token。验收对象是同一调用路径同时存活的完整集合，
不是逐个证明单 token 小于 stack。release artifact已经证明，仅把formal Thread stack提高到32KiB并不
闭合该路径：`PreparedBoundedReceive<4,5,32>`在prepare临时、wrapper return slot、revalidate重建token与
commit result之间发生按值重叠，使production preflight达到54,144 bytes、完整MM Receive路径达到58,256
bytes。单token或源码`size_of`门不能代签真实调用栈。

因此formal MM Receive使用独立的kernel-private `FormalMmReceiveScratch`，由同一
`FormalRuntimeStorage`持有，但不复用ordinary terminal scratch。它只有
`Empty -> Writing -> Empty`：IPC preflight必须以`*_into`直接写入scratch中
唯一`PreparedFormalActiveMmReceive`，future-wake proof与机械commit staging也原位保存；revalidate逐字段
复查原token的Endpoint/FIFO/Invocation/reply/attachment/readiness snapshot，禁止再次prepare一份完整token。
任何precommit `KernelStatus`先调用同一IPC authority的in-place abort、清回`Empty`，再向当前MM返回结构化
错误；首个IPC mutation以后只允许不可失败IPC/future-wake提交，完成copyout最终发布并清槽以后才交接trap
reply。`Writing`只表示该single-vHart trap独占槽位，字段是否已经初始化由同一条结构化控制流证明，不增加
可跨trap观察的prepared/committing phase。受控uaccess
permit仍保留在当前窄调用栈并维持真实lifetime，不能被转成scratch中的伪`'static` authority。

这个operation scratch只是single-vHart、单次trap内的aggregate驻址，不是第二份IPC authority、长期journal、
恢复phase或用户可见资源；普通trap在非`Empty`时fail-stop，`sscratch=1`的exact uaccess fixup仍按专用分支
返回当前copy。terminal scratch一旦arm只允许切栈后fail-stop commit，而MM Receive必须在首写前恢复并回复，
所以二者不能做成共享union。formal M1 按2026-09-08用户裁决使用256KiB per-Thread stack，保留至少16KiB入口余量，
runtime call-depth/live-token上限为240KiB；上述32KiB及58,256-byte结果只解释历史scratch切片。
最终ELF必须分别核算scratch驻址后的source-stack call depth和scratch BSS尺寸。全局arena的64-unit容量不构成
分配65-event token的许可；未来机器若需要更大queue，必须先给出重新核算过的stack/scratch profile并绑定
generation admission，不能运行时截断prefix或把部分清扫暴露为成功/`WouldBlock`。

ordinary SYSTEM root向MM Endpoint执行direct Start时使用第三块独立的
`FormalMmStartScratch`，同样只允许`Empty -> Writing -> Empty`，不得与Receive或terminal scratch合并。
它只保存exact `PreparedFormalOrdinaryMmInvokeStart`、future-wake proof以及既有`InvokeStartResult`的原位输出；
这些值不是新authority、journal、恢复记录或用户可见对象，也不为省略未使用的`CallId`另造compact结果类型。
Start preflight取得的unpublished Invocation、audit slot、WaitSource与queue reference在commit前都不可见；任一
后续可恢复失败必须由同一IPC authority原位abort该Invocation，随后清空scratch再返回错误。

Start的最后可恢复门必须复核current execution、caller/provider HandleTable snapshot、Endpoint handle与
revocation、published route、canonical request/context、reply binding、audit reservation和future-wake preview；
这组检查返回`KernelStatus`，不能留到commit中的断言来代替。其后first mutation固定为Endpoint readiness/FIFO
publication，接着发布Invocation audit状态并签发caller Invocation handle；从这里开始不得再有普通错误出口。
成功尾段先把Invocation handle结果写入当前Thread的trap frame，再按预演原位发布future wakes，最后复核current
execution、硬件trap事实和HandleTable投影，清回`Empty`后才允许restore。这样被唤醒的其他Thread不可能先于
当前调用的ABI结果落入frame而观察到Start成功，同时scratch也不会跨越trap返回。

active MM提交Reply时使用第四块独立的`FormalMmReplyScratch`，不得与Receive、Start或terminal scratch复用。
它仍只有`Empty -> Writing -> Empty`，并只原位持有既有`PreparedFormalActiveMmReply`、可选的
`PreparedFormalFutureWakeBatch`与`ReplyCommit`；不得为了裁剪未使用字段另造compact Reply结果、持久phase、
journal或第二份IPC authority。Reply core的prepare、abort和terminal commit必须提供direct-output/in-place入口，
而通用by-value API只能保留为host/非formal调用的薄wrapper；formal production路径不得把完整prepared token或
commit result重新搬回栈上。

Reply preflight可以暂存尚未发布的result attachment，但它们在commit前仍是可由同一IPC authority完整abort的
不可见reservation。future-wake预演、current execution与硬件trap事实、provider/caller HandleTable snapshot、
Reply capability/revocation、Endpoint authority、Invocation binding/readiness以及MM delegated-result proof中的exact
source object、mapping与generation事实，必须在首个mutation以前基于scratch中的原token复核；任一可恢复失败都先
原位abort result staging，再清回`Empty`并返回结构化错误。`AlreadyCompleted`仍是一次经过认证的one-shot Reply
消费，其wake集合必须为空，不能绕过Reply handle与binding重查。

provider/caller HandleTable snapshot 的取值点必须晚于上述 abort/cleanup。deadline 已先赢得或
`AlreadyCompleted` 的 Reply 仍可能暂存一组未发布 result attachment；撤销 Move escrow、释放 Delegate retain、
清除 caller reservation 都会推进相应 HandleTable snapshot。`PreparedReplyAttempt` 只能在这批清理全部完成后
写入两张表的最终 snapshot，formal active-MM 外层 token 也必须保存同一时点的值。先记录 snapshot、再做清理会
让合法的 terminal-lost Reply 在外层重验时稳定得到 `StalePermit`；禁止把这种错误解释成调用者竞争或通过跳过
内层 revalidate 规避。

成功线性化顺序固定为“result attachment/request BorrowScope preterminal commit -> Invocation terminal与ReplyHandle
一次性消费 -> 当前MM Thread trap frame写入terminal transport status -> 预演future wakes原位发布 -> current
execution/硬件trap/HandleTable后置断言 -> scratch Empty -> restore”。从preterminal commit开始不得再调用任何
可能返回普通错误的入口；实际`ReplyCommit.wakes`必须与预演全等。先写当前trap frame、后发布其他Thread Ready，
保证被唤醒caller不能在provider当前系统调用结果尚未落入frame时观察到Reply已经完成。

`WakeBatch`不是IPC提交后的尽力通知。formal scheduler接入ordinary SYSTEM root时，凡是可能令
WaitCore终结Waiting项的IPC动作，都必须在首个不可逆effect以前取得短生命、不可伪造的future-readiness
计划：该计划绑定source的旧/新sequence与readiness、exact WaitId/generation、owner Thread、匹配spec和
未来`WaitResult`，并按实际提交顺序联合模拟多个source。scheduler先用计划对整批
`Waiting(Some(WaitId))`、Process/Thread generation、AddressSpace/satp与saved frame做只读预检；IPC随后
提交并断言实际`WakeBatch`与计划全等，最后才不可失败地消费结果、写frame并发布Ready。命中的
`Registering`项不进入batch；当前single-vHart formal切片在preview阶段拒绝这种交叠，不能把它隐式
terminalize后再靠caller碰巧观察Immediate修补。`CapInvokeCommit.wakes`仍是必须消费的机制输出，但不再
授权外层于提交后才开始可能失败的publication检查。

上述规则覆盖的不只是Reply：`InvokeStart/Send`入队会发布Endpoint readiness，Receive清扫terminal前缀或
领取Send可能终结caller，Reply、Cancel、expire与provider-terminal也可能产生wakes。它们必须共用同一
future-readiness/whole-batch publication边界，不能各自增加provider专用ready queue、boot-only poll或
“先成功、后补唤醒”的例外。

Reply 的 one-shot 属于 Reply object，不仅属于某一个 raw slot。same-process
Duplicate 可以产生多个收窄 handle，但第一个 exact authorized Reply 赢得 object
`Available -> Consumed` 后，其他副本只能观察 AlreadyCompleted；伪造 provider、错
Endpoint generation/epoch 在 terminal/consume/Close 前失败。Reply object 自 Receive
起持有转入的 Invocation reference，因此 caller Cancel 并 Close InvocationHandle 后，
provider 的旧 ReplyHandle 仍能确定性观察 AlreadyCompleted，而不是悬空指针或命中新
generation。

provider-death 只接受 exact provider Process，不接受调用者任选一个 endpoint 代替进程死亡事实。
它先全量 preflight 该 Process 的全部 Unpublished/Published Endpoint，再把它们一并推进到
`Closing`、推进各自 epoch并 destroy receive source。`Closing` 已拒绝一切新route/Invoke/Receive，
但仍由death-journal reference保住Endpoint及原FIFO；不能在Invocation terminal以前清空queue后指望
retry重新枚举。随后D90以有界短事务逐份完成该provider的Pending Invocation，最后统一drain queue refs
并推进Dead。in-flight Reply object保留其own ref，稍后由D90 HandleTable teardown关闭；即使Reply数值
泄漏也不能越过endpoint epoch或provider ExecutionContext校验完成调用。

这次全量推进使用checked epoch，不允许`saturating_add`：任一open Endpoint的epoch已经是`u64::MAX`时，
整批在首个Endpoint或WaitSource mutation前以`ResourceExhausted`失败，交给generation recovery，不能让
死亡后的Endpoint继续复用同一epoch。exact provider集合全部已经是`Closing|Dead`时，begin是零事件的幂等
观察，不再推进epoch、reference或source generation；同一集合同时出现open与`Closing|Dead`则说明此前发生了
不被允许的半提交，必须`WrongState` fail closed，禁止从中间位置继续补齐。

prepared provider-closing observation必须保留`NoEndpoints | Fresh | AlreadyClosing`三态以及exact provider；
不能只用`newly_closing_count == 0`同时表示“从未有provider surface”和“全部已经terminal”。普通IPC的
exact-idempotent begin可以把`NoEndpoints`与`AlreadyClosing`都返回零新增事件，但D90外层必须用三态与
lifecycle token绑定的sticky `requires_ipc_reclaim`相互对账：Fresh只接受`false + NoEndpoints`或
`true + Fresh`。exact replay还必须读取ExitRecord已经绑定的IPC closure状态：closure缺席时只接受
`false + NoEndpoints`或`true + AlreadyClosing`；closure已提交时要求`requires=true`，并接受
`AlreadyClosing|NoEndpoints`，因为final reclaim可以销毁最后一个Dead Endpoint槽。该三态只是move-only
prepared token内的观测，不新增长期arena或第二个IPC状态机。

`AlreadyClosing`还必须逐Endpoint证明其保留的receive `WaitSourceId`已经完成exact destroy。Endpoint先写
`Closing/source_live=false`而WaitCore仍保留Live source，是first-half与wait提交之间的撕裂，不得被幂等重试
吸收。唯一可接受观察是well-formed旧ID在WaitCore中返回`StaleHandle`；Live、InvalidHandle或其它结果均
fail closed。source slot复用到下一generation不会破坏该证明，但replay不得读取或修改replacement source。

Endpoint open->Closing 的枚举是全局 preflight，不是边改边找。特别是，不能先关闭一个 Endpoint、
再因另一个坏 WaitSource 返回错误。跨阶段以后允许的只是单调 Closing 和一份份完整 terminal；每一份
Invocation 的 terminal/request-scope/bulk mapping prepare仍必须在该份首个effect前完成，最终
Closing->Dead也必须先证明无Pending Invocation、无bulk journal和无BorrowScope。完成证据由IPC authority
私有构造，lifecycle 的
`record_ipc_reclaim_receipt` 还要重查 exact Process/ExitOperation 与 `requires_ipc`，普通
raw reclaim入口不能表达 IPC 完成。D130同时删除旧`record_reclaim_receipt`及其
HandleTable/AddressSpace枚举：HandleTable在actual close旁形成事实，AddressSpace只接受kernel-local
typed composite产生的receipt；这不改变`IpcReclaimReceipt`必须由IPC authority私有构造并单独消费的边界。

ordinary SYSTEM root从当前VU进入D90时，首次退出事务只负责上述全量`Closing`边，不能把后续有界reclaim
折叠成“退出trap内清完全部Invocation”。它把Process wait freeze、generation未启动StartPermit的Terminal
publication和全部Endpoint source destroy收进同一个future wait-event batch：退出Process自己的waiter先由
freeze排除，外部事件再按root index、Endpoint ObjectRef的canonical顺序模拟。scheduler必须在D90或Endpoint
出现首个effect前预检整批未来结果及successor/idle切换；commit后逐项产生的WakeBatch与preview不全等即为
内核不变量破坏。后续每份Pending Invocation仍在独立、可重试的短事务中使用同一batch规则，final receipt
以前每次progress的wake都必须即时交付，不能延迟合并。

`requires_ipc` 不是“初始表里出现过 Endpoint handle”的近似值。client handle 不承担 provider
清退责任；Boot StartCommit 必须从同一组合门内已经认证且即将由该Process持有的`EndpointProvider`集合导出
该事实，在 Process Live 后、首 Thread Ready 前把它写入 lifecycle。Live Process动态创建provider Endpoint
时，创建与`require_ipc_reclaim`必须处于同一lifecycle/IPC gate；不得等到publish才补写，否则退出可能观察到
`false + Fresh`。先 freeze 的竞态必须失败关闭。这样 D90只在进程实际拥有过provider-side IPC资源时要求
消费opaque receipt，同时不会漏掉boot初始provider或尚未publish但已经归Live Process所有的Endpoint。

SYSTEM MM 在首次 Ready 前报告一次初始化失败时仍是 Live provider；该报告只更新
`MMInitializationPending` 诊断，不调用 `IpcAuthority::provider_died`，也不关闭 Endpoint、request、
WaitSource 或初始 HandleTable。只有 MM 真正 D90 freeze，或 HiveBase 显式授权整代 terminal teardown
后，IPC 才沿唯一 `provider_died` 路径关闭 exact provider surface并把 authority-minted receipt交回
lifecycle。materializer可以提供尚未转移的 boot journal，但不得决定关闭 PM、排列跨 authority
cleanup 顺序或把一次初始化报告冒充 provider death。

当前 composite Start/Send/Receive/Reply/TakeResult 已贯通 canonical descriptor 与
request/result attachment 事务；额外 scalar words 与 attachment count 固化进
kernel-owned immutable Invocation record，Receive/TakeResult 都返回 fixed bounded handle
array。永久失效的 request delivery head 会 terminal+cleanup 后继续 FIFO，
Cancel/deadline/provider death 与 Reply 共用同一 request 清理路径；result
Move/Delegate/DelegateExact 则由 object-level one-shot TakeResult 交付或 abandon。publication fact
已由 `PublicationPermit` 在 publish 提交点铸造，并与 provider StartCommit 身份
对齐。InvokeStart 已从 Live StartCommit
观察 `SealedCaller`（User/Workspace/PackageInstance）与同一 dispatch gate 内取得的
`HandleTableSnapshotId`，Receive 交付
的 `CallContext` 已固化第一跳 origin/current_sender、完整 sealed charge owner、
`InvocationGrantDigest`、root delegation digest 和独立 `AuditTraceId`；payload 自报的
Process ObjectRef 不能通过 identity lookup，Invocation 槽复用也不复用 trace sequence。
Send 已走同一 sealed caller / policy / FIFO 路径，但入队成功不等于 provider 完成；
provider Receive 领取 Send 时不签发 ReplyHandle。固定成本 kernel audit capsule 已实现
`Reserved -> Dispatched -> [Received] -> Terminal -> Drained`，并在任何可观察 effect 前
fail closed；root 与嵌套 `DelegatedCall` 都取得独立 `AuditEventId`，同一调用链共享
`AuditTraceId` 并按 event sequence 排空。尚未展开的是 AUDIT-1 drain consumer/SYSTEM
reserve/hash-chain/持久化，以及跨 scheduler/MM/device 的实际 resource consumption。
`BudgetSet` 与 per-origin/provider-policy reservation ledger 已闭合。D109 对此前 Native ABI v4 的审计
确认其缺少 WorkspaceGeneration 与 received Endpoint identity，不能成为 RandomInterface 的 production
输入；当前 Native ABI v5.1 已以无兼容硬切闭合这两项：`ExecutionContext -> StartFact ->
SealedCaller` 保留完整 WorkspaceGeneration，Endpoint Receive 使用
`ReceivedInvocationEnvelope v2`携带 exact received Endpoint ObjectRef/Epoch。Endpoint Start/Send语义
不变；Invocation Cancel/TakeResult、Reply Commit保持原wire，terminal observation继续使用把immutable
terminal fact 和独立 attachment delivery status 分开的 `InvocationResultEnvelope v1`。v5 不开放
语义残缺的 Endpoint Blocking trap；同步调用由 runtime 组合
InvokeStart → wait(Invocation.Terminal) → TakeResult，阻塞接收组合
wait(Endpoint.RequestAvailable) → Receive。Reply 没有第二个 deadline，exact
`(Reply,Commit)` 将 `a2.low32` 用作 provider status、保留两个完整 inline result word，只有结果
attachment 才需要 descriptor；其他 operation 不得复用这条特例。

v4代码只作为历史迁移证据；v5 shared/kernel/runtime与五个现有Native root已经在同一实现切片重编译，
旧decoder/target已删除。RandomInterface authority-free codec与Native typed wrapper现已只接受该v5输入，
但codec与trap route本身仍不等于production activation；production owner的物理形态已经不再是空白。
`ProductionRuntimeAuthority`的聚合体类型、build-profile容量与逐字段初始化协议位于kernel机制库；每个
实际boot artifact只能在任何trap发生前实例化一次。legacy回归artifact和`formal-c3`是互斥装载的两个
build product，不是同一runtime内的双轨；迁移期允许它们各自使用同一聚合体类型，但禁止一个artifact内
出现第二实例、runtime selector、状态复制或cross-owner bridge。聚合体内部
唯一持有 lifecycle authority、`BootGenerationLedger`、Buffer/Device/DMA object authority、
`WaitCore`、`MemoryControlAuthority`、Endpoint/Invocation/Reply arenas 和
`PublicationPermitArena`。Process、Thread 与其唯一 HandleTable 保存在artifact-specific的
production publication tables中，因为`StartCommit`必须对exact slot做不重叠publication；当前legacy
回归artifact的实现位于`proc`模块，formal artifact不得把PID queue/watcher一并带入。这些table不是第二个
runtime owner。聚合体本身没有 ambient `&mut` 入口；formal trap 的 Endpoint Start/Send/Receive 与
MemoryControl v3 路由均在同一单 hart gate 下只借用实际需要的互不重叠字段，并把 ledger/current
StartFact/Process-local HandleTable 与各自 authority 组成短生命 composite。ordinary boot 尚未发布可达的
Active generation 与 Endpoint/MemoryControl 实例，因此这些路由继续无副作用 fail closed。后续 composite
也不能先把整个聚合体借出去，再从另一个全局补拿 Process HandleTable 或 publication。

当前 C3 kernel build profile 提供 16 个 Endpoint 槽，每个槽最多使用 signed plan 声明的
`1..=64` 个 FIFO unit；64 个 Invocation 槽、64 个 Reply 槽、16 个 publication permit 槽；
28 个最大 480-byte 的不可变 control Buffer；以及 101 个 WaitSource 和 512 个 registration。
100 的组成是 `16 Endpoint + 64 Invocation + 16 root StartPermit + 4 Device interrupt`，512 则是
`32 Thread × ABI v5 MAX_WAIT_SPECS(16)`。这些值只是当前 build 的失败闭合资源 profile，既不是
Native ABI，也不是所有 machine generation 的固定拓扑。bundle/machine policy 必须在任何对象
铸造前证明实际 root graph、per-Endpoint `resource_units`、并发 Invocation/Reply 和 recovery reserve
都落在该 profile 内；超出只能整代拒绝或换一个重新核算过的 kernel build，不能静默截断、共享隐藏
队列或退回 legacy IPC。

owner 已存在不等于当前 boot 已经产生可调用对象。lifecycle mechanism 已能从 exact production current projection
形成上述 lifetime-bound `CurrentUserRangePermit`，并逐页核对 U/perms/MappingRecord/ResidentPage；
production kernel 也已包含按值消费 permit 的 from-user/to-user leaf adapter 与 exact-PC fault fixup。
Endpoint Start/Send/Receive 现已接入唯一 production composite：它联合 Active BootGeneration、exact
generation policy registry、Live caller/provider、IPC/Object/Wait authorities 与所需 HandleTable；Receive
通过同一 current-range permit 先写无效 revision 和 canonical body，提交 FIFO/Reply/attachment/audit 后
才发布 revision，完整 request/context 不再由旧 adapter 丢弃。同 Process attachment 也已使用单表
transaction，不构造重叠的双 `&mut`。但普通 Assembler/boot 启动链尚未向该 owner 发布可用 Endpoint，
现有 legacy boot 的 ledger 也不进入 Active，因此实际 ordinary IPC 仍在入口无副作用 fail closed；
不能为制造运行证据借旧进程号消息、synthetic table 或跨页表写入提前发布对象。
`prepare_wait_control` 已能解析 Endpoint/Invocation handle，并支持同一 wait 上的多个 Invocation source；
wait 的 Cancel/timeout 不 Cancel 仍 Pending 的 invocation。production `wait_control`
已能把普通 formal wait park 到 Thread，Endpoint/Invocation wake 也由 ordinary dispatcher 在同一 trap
gate 内交回唯一 WaitCore；在正式 Endpoint producer/Active test generation 到来前同步组合仍不可达。
Invocation Cancel/TakeResult、Reply Commit、Endpoint meta、普通退出的 provider-death coordinator、
reclaim reserve 和 direct handoff 仍未接入 production composite；
当前 boot MM ReadyFailed provider-death 子阶段属于已否决实现，必须删除；MM 初始化报告不得触发IPC回收。
任何 production 路径都不得绕过上述唯一 composite 暴露 low-level `enqueue_bound_invocation`。

production dispatcher 的借用边界也是安全不变量，而不是 Rust 实现细节。它先从 caller
HandleTable 的 Endpoint capability 和 Endpoint publication 得到 exact provider Process，再由
lifecycle authority 证明 caller/provider 都是 Live sealed identity；随后才投影所需的 HandleTable。
不同 Process 只能取得两个 exact、互不重叠的 table projection。同一 Process 自调用只能取得一张
table，并走 single-table attachment transaction：source slot 与 target reservation slot 必须不同，
Move/Delegate/DelegateExact/Borrow 的 escrow、retain、publish、abort 与普通跨 Process 路径具有相同原子语义。
不得为了复用双表 helper 对同一 table 构造两个 `&mut`，也不得把同进程 attachment 静默降级为
inline raw handle、无 transfer grant 的普通整数或一律拒绝的实现缺口。provider 的 Process slot、
generation 与身份只能由 Endpoint publication + lifecycle 真值导出，不能由 caller、PID 或固定槽补填。

普通 Endpoint operation 还必须在同一个 trap/runtime gate 内联合借用
`BootGenerationLedger`、lifecycle、generation-local policy registry、Endpoint/Invocation/Reply/Wait
arenas、non-IPC object authority 与所需 Process table。只有 ledger=`Active` 且 registry generation
全等时才能进入调用；BootRoot caller 的 subject/issuer generation 还必须等于 active generation。
`Unhealthy` 与全部 pre-Active phase 无副作用 fail closed。该 composite 不导出长期 registry/table
引用，也不新增第二 dispatcher。meta Close/Restrict/Duplicate 与恢复/退出仍按各自 authority gate
处理，不能借 ordinary IPC 的 Active gate 夺走终态清理能力。

### 2.16.4 激活、解析与稳态调用路径

正常成功路径为：

```text
AssemblyRevision commits exact ServiceBinding
  -> assembler activates provider plan
  -> PM creates already-authorized provider process
  -> provider creates unpublished endpoint
  -> IPC manager validates binding/revision/visibility
  -> microkernel publishes endpoint + epoch
  -> consumer receives narrowed EndpointHandle
  -> steady-state calls use handle directly
```

完整的名字、包、版本、realm 和 grant 求值只发生在装配、endpoint 发布、首次解析、委托、授权变化或 reconciliation 边界；稳态 dispatch 不扫描字符串服务名、grant 列表、package manifest，也不调用 assembler/Package Store 再决定目标。新的 lookup 服从当前 AssemblyRevision；已经签发的 handle 固定原 endpoint/epoch，直到 provider 死亡、显式撤销、deadline 到期或 generation 失效。

未获可见性授权的 lookup 返回 `NotVisible`，不能通过 `NotFound`、版本差异或时间差泄漏 endpoint 是否存在。调用者曾合法持有的 handle 若随后失效，可以返回精确的 `StaleHandle`、`ProviderDead`、`GrantRevoked` 或 `GrantExpired`，以便可靠恢复。

### 2.16.5 operation 的三种调用语义

一个 versioned interface schema 必须为每个 `OperationId` 声明 request/reply schema、调用模式、允许的 handle attachment 类型与 transfer mode、inline 上限、错误集合、deadline/cancel、幂等/重放要求、stream credits、所需 rights 和审计类别。目标支持三种模式，但共享同一 endpoint、身份和授权模型：

- `Invoke`：有界 request/reply。调用方逻辑任务在得到 reply、error、cancel 或 deadline 前等待；同一微内核内满足条件时可走 direct handoff，否则进入有界请求队列；
- `Send`：异步单向事件。发布成功只表示进入受限队列，不表示 provider 已完成；必须定义丢弃禁止、背压和确认语义；
- `Stream`：先用受鉴权的 control call 建立 stream，再以 `BufferHandle`/ring 和 credit 流动数据；控制、关闭、错误和 ownership 仍走 typed IPC。

小参数使用固定上限的 inline payload 或寄存器 ABI；大对象、文件页、块、网络帧和媒体数据使用 typed handle attachment。禁止为绕过 schema 把任意大 payload 塞入内核消息，也禁止让所有调用强制异步或强制同步。libOS 可以把 `Invoke` 包装成 future、阻塞函数或语言 runtime task，但不能改变底层 deadline、取消和错误语义。

调用者提交的最小请求逻辑为：

```text
EndpointHandle
ExpectedInterfaceRevision
OperationId
Mode / flags
Deadline
InlinePayload
HandleAttachments[]
```

`CallId`、可信 `CallContext` 和 reply continuation 由内核创建，调用者不能自选。transport error 与 provider 返回的 application error 必须分开编码，不能把 `ProviderDead`、`QueueFull`、`OperationDenied` 吞成业务 `NotFound`。

### 2.16.6 可信调用上下文、防伪与有效权限

任何安全身份都来自微内核或跨边界可信 gateway 的盖章，不来自 payload。一次 dispatch 的不可变 `CallContext` 至少携带：

```text
CallId
OriginExecutionContext       // 链的初始主体
CurrentSenderProcess         // 直接上游
SourceWorkspace
SourcePackageInstance
CallerHandleTableSnapshotId
InvocationGrantDigest
DelegationChain
ResourceChargeOwner
AuditTraceId
Deadline
RevocationEpoch
```

这里的 `CallerHandleTableSnapshotId` 不是另一份会与 Move/Delegate/DelegateExact/abort 事务漂移的
可变计数器。M1 的 HandleTable 容量固定，内核在 dispatch 的可失败 preflight 内对 exact
table state 做域分离摘要：每个 slot 的状态 tag、slot/generation、ObjectRef、GrantCeiling、
BorrowScope/Move mobility、escrow/reservation operation 与 publish phase 都进入摘要；空槽的
下一 generation 和 Retired 也进入。snapshot 只用于 provenance/audit 对账，不替代逐 handle
的 live resolve/revocation 检查，也不能凭摘要恢复 capability。以后若为性能维护缓存摘要，
缓存更新必须与同一 HandleTable 事务提交，结果逐字等价，不能新增独立 epoch authority。

`InvocationGrantDigest` 使用独立 domain，固定本次调用真正消费的授权，而不是 payload
hash：exact Endpoint ObjectRef/GrantCeiling、EndpointEpoch、InterfaceId/revision、
OperationSet/InvocationPolicy、InvokeMode/OperationId、调用 deadline/revocation，以及每个
attachment 的 resolved source ObjectRef、原 GrantCeiling、transfer mode 和收窄后的
GrantBounds 都进入 canonical digest；policy 返回的 actual operation units、四维 reservation、
per-origin outstanding ceiling、四维累计 ceiling 与 maximum delegation depth 也必须进入
同一 digest。DelegatedCall 还必须提交 exact parent Reply capability grant，不能只 hash
descriptor 中的 raw 数值。inline/descriptor
业务 bytes 默认不进入安全审计摘要，
避免把 secret payload 变成可观察元数据；需要内容承诺的 interface 必须在自己的 schema 中
显式提交 typed content digest。digest 是不可变调用事实，不允许 provider 或 payload 回填。

`DelegationChain` 也不实现成无界 caller 数组。每个 Invocation 固定
`{depth, parent_call?, chain_digest}`；root `OwnCall` 由内核铸造新的 AuditTraceId，depth=0，
origin/current_sender/charge owner 都是当前 live `SealedCaller`。`DelegatedCall` 保留 root
AuditTraceId、OriginExecutionContext 和 ResourceChargeOwner，把 current_sender 更新为直接
上游，并以 `prior_digest + parent CallId + sender + child CallId + InvocationGrantDigest`
推进 chain digest/depth。完整逐跳事实写入有界 audit stream；Invocation 内的摘要用于固定
成本检查与恢复对账。达到 parent 继承或目标 operation policy 固定的 maximum depth、parent 已
terminal、或审计槽无法预留时，child call 在 attachment/queue 发布前失败。

revision 1 不新增第二种“call-context 对象”，也不接受 provider 自报 ParentCallId。
`InvokeStart` 的 canonical descriptor 以 `DELEGATED=1` 和一个 local
`ReplyHandle` 指明父上下文；该 handle 只是当前 provider 对 live parent Invocation 的内核证明，
不作为 request attachment 交付给 child。kernel 必须同时解析 exact local slot/generation、
`REPLY_DELEGATE` right/revocation/deadline、Reply object 绑定的 provider/Endpoint epoch，
并确认 parent 仍 `Pending` 且已被该 provider Receive。`ReplyHandle.Reply` 的一次性终结权与
`REPLY_DELEGATE` 是不同 rights：Restrict 可以移除委托权，Duplicate 仍共享同一 Reply object
状态。父调用 terminal 后所有旧 ReplyHandle 都不能再创建 child。

`Send` 在 Receive 时立即 Success-terminal 且没有 ReplyHandle，因此 revision 1 明确禁止从
Send 派生 `DelegatedCall`。需要异步 fan-out 的调用方必须使用非阻塞 `InvokeStart`，让 provider
在最终 Reply 前持有可证明的 delegation lifetime；不能为方便而让 payload context 在父调用
结束后无限续命。若未来确有“父终态后继续委托”的需求，必须以新的有界、可撤销 typed object
和独立 ABI revision 设计，不能放宽 Send。

child create 在同一 Invocation authority gate 内读取 parent context：保留 root
AuditTraceId/origin/charge owner，把 current sender 更新为 parent 的 sealed provider，depth
严格加一并设置 exact parent CallId，child deadline 不得晚于 parent，child BudgetSet 必须逐维
不超过 parent BudgetSet。parent 为所有尚未 terminal 的 direct children 累计保留
`delegated_reserved`，siblings 总和也不得超过 parent BudgetSet；child terminal/未发布回滚在
parent 仍为同一 live generation 时精确退还。parent terminal 可以先发生：已发布 child 仍以
已经盖章的 origin/charge/budget 完成，但 parent terminal 后不得创建新 child，也不把 parent
取消伪装成 child 的外部事务回滚。

内核沿仍 Pending 的 parent ObjectRef/generation 链检查 provider 重入；child 目标 provider 若
已在 active ancestry 中，dispatch 在 effect 前返回 `ReentrantCall`。已 terminal 的祖先不再是
active cycle，且 generation reuse 不能命中旧链。调用深度同时受 parent 继承 ceiling 与 child
immutable policy ceiling 限制，两者取更小值；depth 加法溢出直接拒绝。

AuditTraceId 标识整条 root call chain，不能为 child 另起 trace。每个 audit capsule 另有全局
单调 `AuditEventId`：root 的首 event 同时铸造 trace，child 继承 trace 但取得新的 event，drain
按 event sequence 确定排序。这样 sibling/多跳记录不会因为共享 trace sequence 而顺序不定；
Invocation slot reuse、child terminal 先于 parent 或 parent 提前回收都不能覆盖逐跳事实。

AuditTraceId 与 CallId 是不同命名空间：root call 取 boot/clock epoch 下的下一个内核单调
event sequence 作为 trace sequence，slot reuse 不复用 trace；下游只继承，不接受 payload
自选。统一 event sequence 耗尽会使该 runtime generation fail closed，而不是回绕。
`ResourceChargeOwner` 保存完整
SealedCaller principal，不只保存一个裸 Process slot；DelegatedCall 默认继承 origin charge，
provider 的 maintenance `OwnCall` 必须另起 trace 并以 provider/SYSTEM 自身计费。

dispatch 的组合事务分成唯一的一对 move-only prepare/visibility 操作。prepare 固定为：解析 live
caller/table/endpoint/attachments → 取得 table snapshot 和 grant digest → 从 immutable
InvocationPolicy 收窄 deadline/depth/BudgetSet 并预留 per-origin context 与必需 audit slot → 创建
Invocation/CallId/CallContext及独立 queue reference → prepare attachment → 只读 preflight exact
attachment reservation 集、Endpoint FIFO/WaitCore readiness 与 `Reserved` audit capsule。descriptor 只复制
一次；token 同时保存从 exact source capability 解析出的 `(ObjectRef, TransferMode)` attachment facts，外层
typed gate不能再次相信 raw handle 或 payload 自报对象。此时 source Move 只在 escrow、target handle仍是
不可见 reservation，Endpoint FIFO 与 audit 都没有发布。

所有额外 typed prepare 成功后，visibility tail 不再返回可恢复错误，机械地发布完整 attachment set、
Endpoint FIFO/readiness、`Dispatched` audit fact；Invoke 最后签发 caller InvocationHandle，Send 不签发。
同一 authority gate 内 token 只能 commit 或 abort：abort 必须恢复 Move source 的 exact raw generation，
释放 Borrow/Delegate retain、queue reference、Invocation charge/audit/wait source，而不能推进 Endpoint FIFO。
因此 bulk Buffer outer gate 可在 visibility tail 前提交 PTE/resident/custody，并把 execution lease 保持到
generic visibility 与 caller result handle 都完成，而不新增 IPC coordinator 或回调式第二协议。任一步在
visibility tail 前失败必须退回所有 reservation；发布后的 terminal、Receive、Reply、deadline、Cancel
和 provider death 都只更新同一 CallId 的终局事实。Invocation/reclaim 资源释放前，必要
audit fact 必须已经进入可排空的 bounded sink；不能为避免 `AuditUnavailable` 静默丢记录。

mechanism 侧的 outer prepare 现在直接消费上述 `PreparedCallerInvocation`：它只读取 descriptor 首次复制后
固定的 attachment facts，以及 token 内的 caller/provider/Endpoint+epoch/publication/deadline，再从两侧
Live `StartFact` 取得 exact AddressSpace。它把最多一份 bulk Buffer 的 custody prepare 与全窗口
VM/resident prepare 合成一个 move-only token；control/DmaWindow/非 Buffer attachment 返回 `None` 继续走
generic tail，第二份 bulk、Delegate 类或非 Start bulk 在 PTE effect 前拒绝。mapping prepare 失败时先逆序
释放 execution/resident/leaf reservations，再撤销 invisible custody，不能把失败序列号重用给另一调用。
commit 先完成 owner-all → resident-all → provider-all，再以 receipt 推进 Buffer `Published`，并把双
AddressSpace execution lease 交还给 trap outer gate；该 lease 仍必须跨过 generic visibility tail 才能释放。
当前 formal dispatcher 尚无可信 current-vHart/current-AddressSpace 组合投影，因此这份 mechanism 虽已由
多页集成回归覆盖，生产 trap 仍 fail closed。bulk mapping 与 outer prepare 已删除裸 `u8 current_hart`
入口，只接受 lifecycle 私有字段的 opaque execution projection；当前仅 `cfg(test)` 能构造对抗性 witness，
常量 hart 或另一个模块拼出的 `{space,hart}` 不能进入 production。

M1 的 IPC audit mechanism 使用与 `InvocationArena` 同一 authority gate 的固定容量
audit capsule，而不是在 terminal 时临时申请日志内存。每次 create 在 wait source 与
Invocation 发布前同时取得一个 capsule，状态严格为
`Reserved -> Dispatched -> [Received] -> Terminal -> Drained`：enqueue 前失败只允许
`Reserved -> Vacant`；enqueue 和 attachment publish 后 `Dispatched` 不可失败；exact
provider 真正领取请求时最多写一次 `Received`；任何 terminal winner 必须在释放
continuation/queue/reply reference 前把 result 与 terminal instant 写入同一 capsule。
一个 capsule 同时保存 dispatch 与 terminal 两端事实，避免为每次调用再预留两条互相
关联的记录；Active capsule 不可 drain，Terminal capsule 才能按 `AuditEventId` 的确定顺序
取走。slot 只在 drain 后复用，Invocation slot 即使已经回收也不能覆盖未排空事实。

capsule 记录 CallContext、exact sealed provider identity/Endpoint+epoch、publication 中的
provider workspace/package、
InterfaceId/revision、OperationSetId/InvocationPolicyId、OperationId/actual operation units、
PolicySetDigest、BudgetSet、InvokeMode、attachment count、dispatch/receive/terminal instant 和
transport/provider outcome，但不记录 inline words、descriptor words 或 result
payload。audit capacity 与 Invocation capacity 是两个分别可耗尽的 bounded resource；
audit capsule 不足必须在任何 queue/attachment effect 前返回 `AuditUnavailable`，不能降级为
无审计调用。这个 kernel buffer 只负责不可丢的固定成本事实和背压；SYSTEM reserve、
privacy redaction、hash-chain、批量持久化与审计查询仍属于 AUDIT-1，不在微内核中复制策略。

M1 的 `BudgetSet` 是 kernel-minted、固定维度的资源 reservation fact，当前维度固定为
`cpu_ticks`、`resident_pages`、`io_bytes` 与 `io_queue_entries`。它与
`GrantBounds.operation_budget_ceiling` 是两种不同的量：后者只在 exact
`(HandleType, InterfaceRevision)` domain 内约束一次 operation 的 schema-defined units；
前者约束该调用未来最多可归因的实际系统资源，任何维度都不能互换、借位或压成一个标量。
`CallContext` 固化本次 reservation，provider 与未来的 direct handoff/scheduler/MM/device
路径只能消费或继续收窄，不能在 Receive 后放大。

immutable `InvocationPolicy` 对一次已授权 Own/Delegated operation 返回 `operation_units`、本次
maximum call ticks、`BudgetSet` reservation、per-origin outstanding ceiling、每维累计 ceiling
和 absolute maximum delegation depth。kernel 从
Endpoint publication 自行组成 charge domain
`(provider workspace, provider package instance, invocation_policy_id)`，不能接受 payload
自报 domain。charge owner 从 sealed origin 投影为 `(UserId, WorkspaceId,
PackageInstanceId)`，故同一 package principal 不能靠生成多个 Process 绕过 outstanding
上限；不同 provider policy domain 也不会误用彼此单位。同一 active domain/owner 后续看到
不同 ceiling 是 immutable registry 自相矛盾，ledger 必须 fail closed，不能按较大值刷新
已有账本；跨 idle 周期的稳定性由 boot generation 中 content-bound
`invocation_policy_id` 及 immutable registry 保证，不能改成 provider 可变配置。
`operation_units`、maximum call ticks、`cpu_ticks` reservation 和 outstanding ceiling 必须非零；四维
reservation 必须逐维不超过累计 ceiling。即使 operation 最终只返回错误，也会消耗内核与
provider CPU，不能用零 CPU reservation 制造“不计费调用”。

ordinary assembler因此必须先按同一provider实例的接收槽合成完整规则集合，再交给原
publication/registry安装。provider明确提供候选成本和资源规则，全部client槽只能继续
收窄；operation units、必需reservation及bulk terminal语义不能被client改写。同一集合
的全部operation使用同一个per-origin outstanding和四维累计上限，取所有候选/部署限制
的逐维交集；任何必需reservation放不进去则整组拒绝。多个client引用同一接收槽不会
产生第二个policy计费域，相同bytes的不同接收槽也不能因此合并。这个上限约束每个sealed
origin，不能用静态client数量推导所有origin的资源总额；workspace/provider总体资源
准入仍须独立闭合，静态合成成功不产生当前授权或reservation。

`OperationSetId` 与 `InvocationPolicyId` 在 M1 中只是当前 BootGeneration 内的非零、
不透明 registry key：它们不是 capability，也不是 content hash，不能因为一个 `u64`
“看起来像摘要”就把它当成不可变性证据。真正的不可变事实是 kernel-owned
`InvocationPolicyRegistry` 中经过 canonical encoding 后的完整 BLAKE3-256
`PolicySetDigest`。digest 至少绑定 BootGeneration、producer issuer、InterfaceId/revision、
两个 registry key，以及按 `(OperationId, InvokeMode, CallKind)` 严格递增排列的全部规则。
每条规则固定允许的 inline/descriptor 长度区间、exact attachment 数、逐位置 HandleType、
transfer-mode 集合、最大 rights/operation budget/delegation depth，以及上述完整
`InvocationPolicyDecision`。payload 的业务含义仍由 provider 验证；kernel policy 只负责
不可绕过的 transport shape、capability transfer 与资源上限，不能复制应用协议解析器。

目标schema对现有304-byte `InvocationPolicyRuleProfile`做无兼容硬切但不扩长：byte 11从reserved
改为下述`BulkTerminalDisposition:u8`，bytes 12..15继续必须为零；其余offset保持不变。
`PolicySetDigest`域为`ScriptOS InvocationPolicySet v2\0`。`InvocationGrantDigest`采用下述v3；
其canonical policy字段顺序保留既有布局，并在
`maximum_delegation_depth:u8`之后、`policy_set_digest:[u8;32]`之前插入
`bulk_terminal_disposition:u8`。这枚值同时进入kernel `InvocationPolicyDecision`，防止dispatch、custody
与审计对同一rule采用不同terminal语义，不保留旧domain兼容路径。

观察期限分层把`InvocationGrantDigest`单独提升为
`ScriptOS InvocationGrant v3\0`，`PolicySetDigest`保持v2。v3在既有operation deadline的
`ticks:u64, clock_epoch:u32`之后，依次插入effective observation deadline的
`ticks:u64, clock_epoch:u32`，随后才编码原有Invocation revocation字段；其余字段和顺序不变。
Start编码Endpoint grant deadline，DelegatedCall编码与parent Reply grant核验后的同epoch交集，
Send编码operation deadline。公开wire、ABI revision和policy-set schema均不因此增加字段。

registry 采用 generation-lifetime、固定容量、逐 policy-set 原子追加的模型。BootServiceSet
只能向自己的 exact generation 安装 machine-policy 已证明的集合；ordinary package 只能由
Assembler 根据已验证 package/interface contract 与 exact AssemblyRevision 安装。一次安装先在
输入 view 中完成全量 well-formed、canonical order、容量与冲突检查，随后才不可失败地写入整个
set；同 key+同 digest 是 exact-idempotent，同 key+不同 digest 是 generation integrity failure，
不能覆盖、取较新值或按较宽规则合并。M1 不删除、压缩或复用单个 policy slot；未被 Endpoint
引用的已提交集合也保持为无 authority 的不可变事实，直到整代 teardown 一并回收。
Assembler/boot producer 必须在发布任何 Endpoint 前预留这份有限容量，容量不足只允许整次激活
失败或创建新 generation，不能让不受信调用通过反复发布/撤销耗尽 registry。

registry 不另设一个可独立启动、替换或清空的 production singleton。M1 由唯一
`BootGenerationLedger` 直接持有一个未绑定的固定容量槽：只有 `Empty -> BlueprintDerived` 的
成功 `begin` 才按 kernel 选出的 exact `BootGenerationId` 原地构造 registry；materialization
transaction 只能访问这个内嵌实例，不能接收调用者传入的 registry。任何 begin 前置检查失败都不
创建实例；transaction 提前结束也不释放实例，因为 source lease 与整代 rollback 仍未闭合。
pre-publication 失败只有在 materializer actual cleanup receipt 与 HiveBase `InventoryFailed`
终态回执全部核对成功后，才能在同一 ledger 提交中销毁 registry 并回到 `Empty`。`Active` 或
`Unhealthy` 的 registry 在 M1 不支持单独 reset/replacement，只随整机 generation teardown 回收。
因此不存在 policy owner 与 boot ledger 的 ABA 窗口，也不存在“ledger 已换代、旧 policy 仍可查”
的状态。运行期 dispatcher 只能从同一次对 ledger/IPC authority 的联合借用取得只读 registry，且
必须先证明 ledger=`Active`、registry generation 与 active generation 全等；不得导出长期
`&mut`、缓存 raw pointer，或把 registry digest/slot 当作 capability。

当前 M1 kernel build profile 预留 16 个 policy sets 与 256 条 pooled rules，并让 production
Endpoint capacity 直接取同一 set ceiling。这里的两个数只约束本 kernel image 的常驻容量，不是
Native ABI、package format 或未来 machine profile 的固定上限；扩大它们必须连同 kernel BSS、
BootGeneration capacity preflight 与资源预算重新验证，不能只放宽 parser 常量。

策略 producer 不能把“包声明”、“装配决策”和“内核授权事实”压成一个来自包的
blob。PackageRevision 内的 versioned interface contract 只声明 provider 实现的结构边界：
InterfaceId/revision、operation/mode/call-kind、request shape、逐位 attachment 类型与允许的
transfer/grant 上限，以及业务协议自身的 operation units 解释。包不能决定 CPU、
resident pages、I/O、outstanding、call deadline 或系统级 delegation ceiling。生成
AssemblyRevision 时，Assembler 把已验证的 interface contract、CapabilityPolicy、provider
resource plan 和 workspace/realm policy 做确定性求交，输出一份完整、canonical、可直接安装的
effective rule set。求交无解、任一 operation 缺少资源上限或计数超出本代预留容量时，
整个 AssemblyRevision 不可激活；内核不在 endpoint 发布或 dispatch 时再做“尽量收窄”。

普通包的结构与完整协议声明采用[interface-contract v1.0](../../interfaces/storage-formats/interface-contract-v1.0.md)：
固定operation表与十栏有界协议全文共同进入包内容摘要。Invoke/Send/StreamControl是业务语义，
映射现有kernel Start/Send；它不更改内核selector。`allows_request_policy`只核对一项request
结构范围与bulk语义，不产生安装许可，不代替整组policy求交、来源授权或reply/业务验证。
C3原machine rule与policy-set格式保持不变；此codec不是ordinary Package Store已完成的证据。

ordinary producer的资源求交分量现由`shared::interface_policy::resolve_resources`提供：
完整候选规则与逐dispatch-key部署上限必须覆盖全部接口operation；允许的时长/outstanding/
累计预算可收窄，必需reservation保持原值，任何维度不足则整组失败、output不变。
它复用304-byte规则编码；initial capability/source授权、reply、跨operation总额度及本代
registry容量仍单独验证，成功不产生PolicySetSeal，也不改动C3原machine规则来源。

BootServiceSet 走同一份 authority-free canonical rule schema，但 producer 是 machine
policy，而不是尚未运行的 Assembler。每个 `MachineEndpointPolicyProfile` 必须携带非空、
严格排序的完整 rule set，并随 BootServiceSet policy digest 一起认证；磁盘 bundle 仍只
声明 interface 需求，不能提供或覆盖规则。semantic verifier 将该完整 profile 作为受
source-lease 保护的短期事实传给 materializer；materializer 只允许先把整个 set 安装到
exact-generation registry 并取得 `PolicySetSeal`，再密封 publication permit。不存在空集合、
deny-all 占位、裸 ID fallback 或为测试保留的生产旁路。

Endpoint publication permit 必须绑定 registry 返回的 exact `PolicySetSeal`，并核对
InterfaceId/revision、OperationSetId、InvocationPolicyId、BootGeneration 与完整 digest；只保存
几个裸 ID 的 permit 不足以开放生产 Endpoint。publication commit 必须把该 seal 的 exact
`PolicySetDigest` 固化进 Endpoint 的 `Published` 状态；生产构建不存在省略 seal、只传 publication
字段的直接发布入口。dispatch 只持有 registry 的 read-only facet，按 publication +
operation/mode/call-kind 做唯一 lookup，并在任何 Invocation/audit/attachment effect 前重验 request
shape。lookup 成功返回 decision 与 exact digest；该 digest 必须与 Endpoint 在发布时固化的 digest
全等，不一致返回 `StalePermit` 且零 Invocation/queue/audit/attachment effect。通过后 digest 同时进入
InvocationGrantDigest、CallContext 对应的 audit binding 和最终 audit capsule。这样 ID slot 即使在
另一代重用，旧 invocation bytes、日志或 Endpoint publication 也不能被解释为新策略。

resource ledger 与 `InvocationArena` 位于同一 authority gate。dispatch 固定先完成 policy
求值与 handle operation-units 检查，再同时 preflight Invocation/audit/charge capacity；之后
才允许创建 wait source、prepare attachment 和 enqueue。任何 enqueue 前失败都精确撤销
reservation；任一 terminal winner 在写入 terminal audit fact 的同一 gate 内只归还一次，
caller 提前 Close、provider death、Cancel、deadline、Reply 和 Send Receive 不能漏还或
重复归还。额度不足返回 `ResourceExhausted` 且不消耗 audit trace sequence、不产生 queue/
handle effect。这个 ledger 只闭合 IPC per-origin/provider-policy reservation；workspace 全局
CPU/内存/I/O authority、已消费量和跨子系统结算仍由后续 resource control slice 接入，不能
把“已预留上限”写成“资源已经消费”。

provider 当前正在执行的身份仍由它自己的 `(UserId, WorkspaceId, PackageInstanceId, ProcessId)` 决定，不因接收调用而变成 origin。调用链下游的有效权限是以下集合的交集，而不是任一项的并集：

```text
endpoint-handle operation rights
INTERSECT current provider's downstream right
INTERSECT origin explicitly delegated right
INTERSECT attached resource-handle right
INTERSECT deadline/revocation/budget
INTERSECT gateway/workspace boundary policy
```

面向用户资源的 endpoint 默认使用 `DelegatedCall`：服务只能代表 origin 使用被明确委托的对象和操作。provider 自身维护、恢复、GC 等 `OwnCall` 必须从单独的 SYSTEM/maintenance endpoint 或新的自主调用链发起，并以 provider 自身计费；禁止沿用上一位用户的 origin context，也禁止用 provider 的环境权限替用户访问其未授权数据。这样防止文件选择器、网络代理、包服务或驱动成为 confused deputy。

完整策略在 handle 铸造/刷新时求值；每次 dispatch 仍必须执行固定成本检查：handle slot/generation/type、endpoint epoch、interface revision、operation rights、deadline、grant/revocation epoch、attachment 类型/rights/ownership、调用深度和资源预算。检查完成前不得发布消息、转移 handle、映射 buffer 或让 provider 观察请求；失败必须原子回滚 attachment 状态。

reply 使用内核创建的一次性 continuation/`ReplyHandle`，绑定 `CallId`、caller、provider endpoint epoch 和 deadline。只有当前 invocation 可消费一次；超时、取消、provider 死亡或首次 reply 后即失效。禁止 provider 向 caller PID 另发一条消息冒充回复。

### 启动审计收集（D131）

**Target invariant**：AUDIT-1的最小收集部分在SYSTEM MM Ready之后、block/rng之前启动。
唯一Audit root的InitialHandleTable持有generation-scoped typed `AuditStream`，只获得读取
Terminal事实及Wait的权限；PM只监督Ready/退出，不读取记录。stream不是普通服务Endpoint，
Drain不创建新Invocation，也不允许payload导入或任意provider调用。单条InvocationTerminal编码见
[audit-record v1.1](../../interfaces/kernel-abi/audit-record-v1.1.md)，固定656 bytes并完整保留既有事实；
typed handle及Drain/Wait调用wire仍须在接口接线前固定。

kernel拥有未交付的capsule；Audit拥有成功交付后的记录与BootWired spool，属于TCB。
同代只有一个被授权的消费者，不允许通过普通Move/Delegate把stream交给别的服务，不支持同代
替换消费者或跨代复用handle。stream退出/撤销由现有generation和D90生命周期关闭，不能产生无owner日志。

D132将此处“同代”“唯一”明确限定为exact SoS kernel/workspace generation。每个本机SoS实例
各有自己的Audit和kernel-local source；EventId序列、准入额度、WaitSource和终止预留不跨kernel合并。
跨VM调用保留可信provenance以关联两侧事实，不能让一侧Audit持另一kernel的裸stream handle。
C5持久cut与sink协议仍须逐作用域闭合，D132不批准任何审计豁免或全机聚合服务。

第一实现采用单条完整记录的有界Drain，复用当前source，暂不引入batch游标或额外日志队列：

- prepare选择现有Terminal中EventId最小的一项，固定exact slot、EventId及完整不可变记录快照。
  较早的Active不可消费，但不阻止较后的Terminal；slot/index本身不构成交付权。
- 外层在任何copy或source effect前联合预检当前generation、exact handle/grant/revocation、source
  快照、Audit可写resident目标、copy资源及Wait publication。source被复用、已被消费或内容漂移均拒绝。
- 完整copyout成功后，才在同一不可失败尾段消费source并发布结果/可读状态；失败保持source不变。
  部分copy可能留下目标字节，但只有成功返回确认的完整记录才构成交付，失败目标必须忽略，重试
  覆盖完整记录。不能由用户提交count/digest释放source。
- Audit在Drain前按固定编码上限预留spool空位。成功后即承担保存责任，不能事后以spool不足把
  已交付记录当作仍在kernel。空source只报告不可读；copy失败、stale和容量不足都不能推进cursor。

AuditEventId是创建顺序，不是完成顺序。消费者保存实际交付顺序；不得从一次读到的较大EventId
推定较小ID已全部结束，也不得把尚Active的gap当作丢失。内部按值take仅是机制测试便利入口，
生产交付必须消费上述事务事实，不能copy前先释放source。

AuditStream复用WaitCore的level/sequence：存在Terminal则可读；最后一项成功Drain使其不可读。
首个Terminal的readiness发布必须纳入现有terminal联合prepare/revalidate；Drain同样预检其
readiness转换。不可失败terminal尾段不能新做可失败source注册、唤醒分配或用户copy。
generation累计准入与唯一内部Audit WaitSource在同一InvocationAuthority门安装：source分配失败
不安装额度、不消耗事件号，exact重入不创建新source。每次从无Terminal到可读只递增一次sequence；
最后一项Drain使用既有exact level消费清除可读位，不制造新事件。每个新可读边至少对应一个新
Terminal，因此sequence增长不超过累计准入条数；容量已受`656 × records`的u64溢出检查约束。
普通terminal联合batch至多包含Invocation与Audit两个事件；bounded Receive按整个prefix只追加
一次Audit事件，容量为`PREFIX + 2`（terminal prefix、Audit、Endpoint），不能逐terminal重复发布。
Audit进程退出时撤销消费者grant并通过D90冻结/解除其Wait注册；内部source与未交付记录仍属于
本代kernel，保留至重启，供后续D90 Invocation终局提交使用。不能先销毁这个source，再让其余
终局依赖已失效的readiness发布；留存source不允许死去的Audit继续Drain或换消费者。
全source被Active占满时没有可读Terminal，不伪造可读事件；新调用在effect前AuditUnavailable。
消费者获得有界调度进展，每次恢复仍有工作上限，不引入SYSTEM无限运行或PM偶尔poll的依赖。

以下累计不退款与耗尽即Unhealthy描述D131的C3/C4有限代；C5目标按下文D136区分容量压力与故障。
spool与SYSTEM终止额度在generation发布前真实预留。按D131累计准入裁决，spool必须覆盖本代
全部已准入Invocation；source的并发槽数与整个历史额度分开。每次成功create（包括新建的retry/
delegated调用）计一条，未Dispatched即abort、Drain、Close或slot复用均不退款；失败预检不计数。
唯一create点在Wait/charge/queue/publication前检查generation绑定、额度与sequence上溢；未绑定
或额度耗尽返回AuditUnavailable，生产联合门须使generation Unhealthy而非等待消费者后补额度。
绑定只能来自真实Audit BootWired容量与generation联合提交；同代同额度重入不重置，任何额度
变更或换代均拒绝。C3本代持续至重启，暂不支持已发布代重新绑定。
容量覆盖的是所有已准入事实，不保证任意合法metadata或全部暂态组合都成功启动；超预算必须
作为资源失败保留先前I/O事实，不能声称整次mount无副作用。正常/unclean recovery/CryptoReady
成功验收仍分别保留，不能先选一个能跑的常数再宣称全部输入可用。
普通调用不得消耗终止额度。Audit死亡或source满载时，D90整代终止不得等待Audit排空，
也不得依赖新的普通capsule。C3的独立终止预留复用BootGenerationLedger按canonical root index
持有的TerminationFact槽：每根一槽、最多MAX_BOOT_ROOTS=16，随kernel ledger静态存在，
不与Invocation source或Audit spool共享额度。首次失败摘要不覆盖后续各根事实；相同终止只允许
exact replay，当前已发布代的事实保留至重启。未发布root保存当前最终失败事实及cleanup completion，
按原completion/ack与恢复协议清除或替换，不保存每次attempt历史，不能由Audit Drain清除。
未来若加入已发布代复用，必须先固定事实交接/清除闭包；这是kernel内的结构化终止事实，不是第二条日志队列。
当前InvocationTerminal stream不导出完整TerminationFact或其内部attachment；C5持久化门须另外
固定其无权限投影及durable交接，不能把这些易失槽称作已持久化的审计记录。
spool耗尽时停止Drain并使generation Unhealthy，不覆盖、丢弃或无界扩容。

C3只承诺有限test generation中的易失保留：正常启动观察到mount/CryptoReady，故障/恢复实验
各有有限出口，不支持无限运行或普通用户工作负载。断电/回收可能丢失这段记录，不能报告持久审计。
同一Audit角色在C5首次用户激活前必须接入持久sink并以durable checkpoint覆盖启动记录；
Audit写raw-store所产生的递归审计必须在独立self-accounting协议中闭合，当前不豁免普通IPC。
长期privacy/hash-chain/query仍由AUDIT-1负责，不进入kernel。

#### M1 异步持久化与背压（D136）

[D136](../../decisions/D136-bounded-asynchronous-audit.md)确认M1允许普通业务先成功、审计随后
批量落盘；断电可能丢失有界的成功业务审计，业务效果不因此回滚。容量压力先暂停新业务，
保留已准入操作收尾与审计落盘所需资源，容量恢复后继续准入。暂停不要求新增无界等待队列。

未持久记录必须有容量上限，不能静默覆盖；Drain只转移RAM中记录的保存责任，持久批次
实际提交后才能归还对应累计额度，重复确认不能重复归还。Audit的持久调用仍照常审计并进入
后续批次，空闲时允许留下有界维护尾部，不要求无限追写最后一条。每kernel独立作用域和
首次用户激活前的启动记录durable checkpoint保持。

按实验性OS的范围，优先复用原stream、Audit和raw-store完成最小闭环；不要求零损失、
业务/审计原子提交或精确丢失统计。恢复只认最后有效checkpoint，超出其后的事实不能猜测。
磁盘满而无可用回收路径时可保持暂停，不由本项引入完整历史管理服务。D139已固定stream内
闭合前缀、唯一seal/exact ack和异常边界；唯一wire及真实资源数值由A1/A3交付，不新增kernel摘要或公开receipt对象。
现有raw未知写效果的停止/重启恢复规则保持，正常关机的数据关闭及尾部保证见[D138](../../decisions/D138-minimal-orderly-shutdown.md)。

**Current implementation evidence / Migration debt（2026-09-08）**：历史六根formatted raw mount
因64-capsule source没有消费者而在ReservedPrefixRead返回AuditUnavailable。现行累计准入默认
未绑定；六根没有真实Audit spool，因而更早在首次Invocation拒绝。现有六根镜像、host tests与按值take
不证明本节收集闭包。公开wire、容量证明、Audit root、Wait联合发布、七根签名工件及QEMU/D90
证据按[D131](../../decisions/D131-startup-audit-collection.md)分步实施，不放宽原栈/资源门。

### 2.16.7 本地 `Invoke` direct handoff

direct handoff 是同一 SoS 微内核内 `Invoke` 的可选快路径，不是新的安全模型。满足 operation 允许、provider 可运行、调用链/资源/审计均有余量、没有跨 workspace gateway 且 endpoint 未要求排队串行化时，内核可以绕过一次普通调度选择：

1. 固化 caller continuation 并把 caller Thread 置为 Waiting；用户态 task/future 是否随之挂起由 runtime 决定；
2. 创建 provider-owned `InvocationContext`，使用 provider 地址空间、注册的 entry trampoline 和 provider 栈；
3. 把有界 CPU budget、priority ceiling 和更短 deadline 捐赠给 invocation；
4. 切换到 provider，但保持 provider 的安全身份，只把可信 CallContext 作为调用来源；
5. reply/error 时销毁或回收 invocation context，通过一次性 continuation 恢复 caller；
6. provider fault/exit 时内核完成 `ProviderDead`，不得让 caller 永久悬挂。

调度上下文捐赠只能收窄：provider 不能提升 origin 优先级、延长 deadline、突破 caller/workspace CPU budget，调用结束也不能保留捐赠预算。该机制不是“把 caller thread 连同能力搬进服务”，也不把 caller 用户栈映射给 provider。小参数可由 ABI 寄存器/inline 区传递；大数据仍走 handle attachment。

如果 provider 忙、operation 需要串行化、direct 条件不成立或 fastpath 资源不足，语义等价地退到有界队列；调用者不能据此观察 provider 内部敏感状态。同步 `Invoke` 必须支持 deadline 和 cancellation；取消只撤销尚未发布的 effects，已提交的业务 effect 由 operation 的幂等/事务契约处理，不能假设杀死 invocation 自动回滚外部状态。

嵌套调用必须有 generation 配置的最大深度和环检测。`A -> B -> A` 只有目标 operation 显式声明 reentrant-safe、原 invocation 已处于可安全暂停状态且有独立状态保护时才允许；否则排队或返回 `ReentrantCall`。所谓 ABA 栈复用只能作为经证明安全的实现优化，不能让两个活跃 invocation 共用同一可写栈或未隔离临时状态。

### 2.16.8 invocation pool、紧急回收与资源归因

IPC 执行资源包括队列项、continuation、CallContext、provider invocation stack、临时映射、audit record 和 gateway state。它们必须有独立账本与上限，不能隐式占满普通 heap 后再声称“IPC 没有限额”。

普通资源采用弹性池：

- provider/hart 可以有有界 warm cache，但缓存只是性能状态，不是连接权威；
- 高频 endpoint 可以由 AssemblyRevision/测量结果预热，禁止默认永久“每 caller 一栈”；
- 低水位触发后台扩容，调用关键路径不做无界同步分配；
- invocation stack 服从 D78：`Preserve + Movable`、guard page、demand growth，实际物理提交按需；
- 空闲栈/context 可回收，provider 死亡必须释放其 pool ownership；
- 队列、pool 和 per-origin outstanding call 都必须有显式 quota 与背压。

普通 provider 的 `InvocationPolicy`（队列上限、outstanding 上限、调用深度、warm target、stack 上限、reclaim budget）属于 AssemblyRevision 的 provider plan；boot root endpoint 的对应策略属于 BootServiceSet。具体数值由基准和目标设备决定，但都必须有界、可审计并在 generation 内固定，provider 不能在压力下自行取消上限。pool 当前水位、per-hart cache 和扩容历史是可丢失性能状态，不进入 AssemblyHead，也不能成为恢复权威。

微内核另保留用户不可见、不可转移、不可通过普通 endpoint 消耗的 reclaim reserve，只允许资源回收、必要死亡完成和解除资源环依赖的固定控制路径使用。普通池耗尽时：

```text
detect exhaustion and charge origin
  -> enter reclaim path with reserved context
  -> perform bounded reclaim under attempt/time/resource budget
  -> retry original dispatch
  -> success, or return ResourceExhausted
  -> repeated abuse feeds quota/lifecycle policy
```

本决策明确取代 E6/D33/D34 中“重复回收直到用户 IPC 必然成功”的目标语义。无限重试会造成 reclaim livelock 和拒绝服务；紧急池保障的是回收控制面有机会运行，不保证任意用户请求最终成功。reclaim reserve 自身不足或损坏必须升级为 workspace generation unhealthy，而不是借普通用户内存继续递归回收。

调用链同时保留 `OriginExecutionContext`、当前 provider 和 `ResourceChargeOwner`。由某个用户请求引发的下游 CPU、IPC context、临时 buffer、内存和设备队列默认计入 origin；provider 自主维护从新的 `OwnCall` 链计入 provider/SYSTEM 预算。deadline、priority 和 budget 沿链只能收窄，防止通过中间服务洗掉配额或制造优先级放大。

### 2.16.9 共享内存、BufferHandle 与 stream 数据面

ScriptOS 吸收共享内存零拷贝，但拒绝“虚拟地址就是 capability”。地址没有对象类型、generation、delegation、operation rights 和可靠撤销语义；任何裸 VA、GPA、HPA 或用户指针都不能跨进程充当授权令牌。

共享数据必须由 typed `SharedRegionHandle`/`BufferHandle` 建立，至少绑定 owner、长度/页集合、访问模式、generation、reclaim/mobility、deadline/revocation、可用 endpoint/operation 和资源计费主体。映射页只能包含接口声明的数据布局，禁止暴露内核指针、页表、任意 kernel object 或未净化的相邻内存。

Buffer ownership 使用显式状态机：

```text
CallerOwned
  -> ReadBorrowed -> CallerOwned / Revoked
  -> WriteTransferred -> Returned / Revoked
  -> Revoked
```

- `ReadBorrowed` 期间 sender 写权限必须被冻结，或系统提供调用时点的只读 snapshot/copy；
- `WriteTransferred` 是 Invocation 生命期内的独占可写借用：发送方用户映射在发布时失效，
  provider 只得到同一 BorrowScope 内、不可跨 protection boundary 再传输的 handle；
- `Returned` 必须经内核完成 ownership 转移后原 owner 才能重新写；
- 不同信任域默认禁止 `SharedMutable`；确需共享写必须由专门接口定义单写者、原子/锁协议、失败恢复和撤销，不得成为通用模式；
- provider 不能在 deadline 后继续访问 borrowed buffer；revocation 必须撤销映射或使后续访问 fault/失败；
- stream ring 必须有 producer/consumer ownership、credit、序号、关闭 epoch 和损坏检测；满队列施加背压，禁止覆盖未消费数据。

这里的 ownership 不能只由 HandleTable 的 `Borrow/Move` 表示。MM-backed Buffer 同时存在
MemoryObject window、两侧 MappingRecord、PTE 权限和可能仍驻留在其它 hart TLB 中的旧翻译；只移动
handle 而不关闭旧映射，会让 `WriteTransferred` 仍可被 sender 写入，只做普通 retain 也会让
`ReadBorrowed` 绕过“sender 写权限冻结”。M1 因而固定一个联合 custody transaction：

1. Buffer 由 SYSTEM MM 从 exact MemoryObject window 铸造时，先绑定当前 owner、允许的 Endpoint
   publication、exact provider Process/AddressSpace，以及 provider 侧一个尚未公开的 transfer
   reservation。Device 与 Buffer 共用同一 `VirtualLayoutReservationId` slot/generation 空间；同一
   identity 不能被另一用途解释。Buffer ObjectRef 先做不可见容量预留，随后才与两侧 MappingRecord
   原子绑定；调用 payload 不能提交 provider、地址或 MappingRecord；
2. SYSTEM MM 在铸造每个 Buffer generation 时只封入一种 access shape：`ReadBorrowed` 或
   `WriteTransferred`，不能同时允许两者再由调用者临场选择。两种形态在线级都使用 Invocation-scoped
   `Borrow`；通用 `Move` 仍表示永久所有权转移，M1 bulk 明确拒绝。attachment Prepare 同时预留 target
   handle slot 与 custody journal，但不改 PTE、不发布 provider handle；对象 generation、window、两侧
   mapping generation、endpoint publication、deadline、revocation 和 charge 任一不一致都在此阶段零副作用拒绝；
   generic prepare还必须把一次复制得到的exact child grant rights保存在move-only Invocation token中。
   outer gate读取sealed access shape后要求两者精确相等：`ReadBorrowed = Buffer.Read`，
   `WriteTransferred = Buffer.Read | Buffer.Write`；后者不能声称write-only，因为RISC-V的合法RW leaf必然
   可读。`Buffer.BindDma`不属于non-DMA Endpoint bulk access。operation policy中的maximum rights只是上限，不能
   代替这次相等检查；rights=0、缺Write或夹带BindDma都必须在首个PTE effect前abort不可见custody并返回
   `OperationDenied`，否则capability grant会小于provider真实可访问的mapping；
3. `ReadBorrowed` 在 request 对 provider 可见以前，先把 owner window 降为 RO，完成所需的 all-hart
   TLB shootdown，再把 provider reservation 发布为 RO。owner 可以继续读，但不能写；
4. `WriteTransferred` 在 request 对 provider 可见以前，先撤销 owner window 的用户访问并完成
   shootdown，再把 provider reservation 发布为 RW。sender 的 raw handle 与旧 VA 都不能继续访问；
5. Reply、cancel、deadline、provider death 和 D90 只能消费同一 custody journal。borrow 结束或
   exclusive-write Buffer 归还时，先撤 provider mapping并完成shootdown，再恢复/重建owner mapping，最后
   撤下 provider 的 BorrowScope 并解除 owner 写冻结/不可访问状态；owner handle 从未永久 Move，因而不重新
   签发另一枚 raw handle。owner 已主动 Close 时则在清理闭合后正常销毁对象；不能先恢复 capability 可用性、
   稍后再补 PTE；
6. 任一 mapping mutation 已跨过可回滚点而 shootdown/teardown 未完成时，Buffer 保持 Closing/Revoked，
   调用不得伪装成普通失败或把页交给下一 security scope。清理可按 exact operation 幂等重试。

`InvocationPolicyRuleProfile`必须逐rule明确选择`BulkTerminalDisposition`；这是进入canonical
`PolicySetDigest`的closed enum，不存在省略字段、运行时default或override：

- `NoBulk = 0`：该rule所有live positional attachment policy都不得是`HandleType::Buffer`；零是明确的“无bulk”编码，
  不是parser默认值；
- `ReturnOnAnyTerminal = 1`：rule必须恰有一枚Buffer attachment policy，其transfer-mode set必须
  **exact等于**`Borrow`且actual request也必须为`Borrow`；sealed access shape允许`ReadBorrowed`或
  `WriteTransferred`。完成 provider unmap、resident return 与 owner mapping restore 后发布
  Reply/cancel/deadline/provider-death/D90 terminal；用于普通 block/store 等允许失败时归还原 window 的
  operation；
- `RestoreOnProviderReplyElseRevoke = 2`：rule必须恰有一枚Buffer attachment policy，其transfer-mode set
  必须exact等于`Borrow`且actual request也必须为`Borrow`；dispatch解析出的
  sealed access shape必须为`WriteTransferred`。custody 尚未 Published 的失败仍为零 effect；Published 后只有
  provider `Reply` terminal 可以恢复 owner mapping，cancel、deadline、provider death、D90 及其它
  non-Reply terminal 必须撤销 Buffer 与 provider projection，owner 旧 handle 不再可用。failure Reply
  是 trusted provider 对“未写入或已按业务协议完成全窗 scrub”的声明，kernel 不从 status code猜清零；
- 其它值在 policy set seal 与 Endpoint publication 前拒绝。

`NoBulk`与实际Buffer attachment、非`NoBulk`却无Buffer、`RestoreOnProviderReplyElseRevoke`配到
`ReadBorrowed`、多Buffer、`Borrow|Move`等非exact mode set或actual transfer mode不匹配，都在policy seal
或首个attachment/PTE effect前拒绝。M1一条invocation至多一枚bulk
Buffer，因此disposition是rule级字段；未来多Buffer若需要不同terminal策略，必须提升schema并逐位置编码。

runtime carrier只有一条：profile decoder把byte 11写入kernel-owned `InvocationPolicyRule.decision`；
authorize result把同一值复制进本次invocation-local sealed binding，attachment Prepare在首个PTE effect前
将它写入linear Prepared custody journal。publication只把同一journal推进Published，不重新写入或选择值。
pre-publication abort消费Prepared journal且保持零effect；Published后的Reply/cancel/deadline/provider-death/
D90 terminal只读journal中这枚sealed值，不重新查询provider配置、payload或status，也不从PolicySetDigest
反推语义。rule、authorization、grant digest与journal任一不一致都在首个attachment/PTE effect前fail
closed；journal发布后则只能按其值完成唯一terminal。

terminal disposition只决定custody如何关闭，不改变业务effect的幂等性，也不赋予provider额外MemoryObject
权限。payload、descriptor、runtime wrapper和provider reply都不能临场选择。

`RevokeOwner`不是把Buffer上的`terminal_revoked`置位后就算完成。它必须由同一bulk terminal
transaction产出三层互相绑定的事实，并按下述顺序线性化：

1. 先撤销全部provider PTE并完成所需的all-hart shootdown；`WriteTransferred`下owner PTE从
   publication起已经不可见，revoke不得重建它。M1不允许`ReadBorrowed`进入
   `RestoreOnProviderReplyElseRevoke`，因此不存在“撤销一个仍可由owner读取的窗口”这一含混状态；
2. 每个resident page从published custody推进为typed `BulkRevoked` custody。该事实至少绑定
   Buffer/Invocation/operation sequence、layout reservation、canonical page index与整组
   resident-set digest；provider attachment被删除，owner attachment不恢复。页仍属于原backing
   operation，在exact HiveBase整页scrub receipt被消费前，不得被fault重新安装、普通page-in采用、
   DMA pin、D130普通detach或跨security scope复用；
3. runtime layout slot从`BulkPublished`推进为可恢复的`BulkRevoked` journal，保存原mapping、按
   canonical page order排列的exact ResidentPageId集合、下一scrub位置、已完成计数和单调cleanup
   digest。它不是另一个placement authority；SYSTEM MM仍拥有原reservation，只是kernel以这份
   projection阻止AddressSpace/layout generation提前复用；
4. outer IPC preterminal随后才撤下provider BorrowScope、关闭result staging；Buffer ledger最后进入
   `CallerOwned + terminal_revoked`并推进operation high-water。旧handle从此只能close，不能retain、
   transfer、重新进入custody或解析旧window。即使Buffer对象因最后一枚handle关闭而推进generation，
   runtime/resident中的旧generation事实仍独立保留到cleanup闭合，不能依赖对象槽继续存活；
5. SYSTEM MM按journal给出的唯一下一页请求HiveBase scrub。每枚move-only receipt同时匹配page
   generation与原backing operation；错误、乱序、重复或跨journal receipt均零effect返回。resident
   recycle与journal cursor/digest推进在同一kernel mutation gate提交，崩溃后从同一下一页精确重试；
6. 最后一页recycle后，slot只能进入`Released(Bulk)`，不能直接`Vacant`。SYSTEM MM以exact
   reservation/owner/provider/Buffer identity确认已观察release后，kernel才推进layout generation或在
   generation耗尽时永久`Retired`。`BulkRevoked`与未确认的`Released(Bulk)`都阻塞两侧AddressSpace
   D90、同slot新reservation及任何旧VA fault reinstall。

这条revoke journal在D125 schema硬切以前可以先作为不可达机制和host测试存在，但production
terminal selector不得提前构造`RevokeOwner`。反过来，D125一旦允许
`RestoreOnProviderReplyElseRevoke`进入PolicySet，Reply/cancel/deadline/provider-death/D90所有可达路径
必须在同一切片改为读取sealed disposition与typed terminal cause；不允许以旧return fallback、运行时
开关或“先quarantine以后再补scrub”的方式过渡。

多页提交不是逐页完成上述完整循环。publication 必须先 prepare 全部 owner mutation、provider leaf path
和 resident custody；commit 固定为“全部 owner 限权/撤销并 shootdown -> 全部 resident attachment 转移 ->
全部 provider PTE 发布并 shootdown”。terminal 固定为“全部 provider PTE 撤销 -> 全部 resident attachment
按 sealed action 推进 -> `RestoreOwner` 才恢复全部 owner PTE/权限，`RevokeOwner` 则保持 owner 不可见并
发布清理 journal”。因此不会出现第一页已交给 provider、最后一页仍可被 owner 写入的跨页中间态。
provider MappingRecord 的 `write` 是 SYSTEM MM 为该 generation 封入的 exact access shape：
ReadBorrowed 必须是 RO，WriteTransferred 则要求 provider 与 owner 原 mapping 都允许写。

这里还有一条独立于 TLB shootdown 的执行可见性约束：多页 owner/provider PTE 不能在任一侧仍可
执行时顺序提交。outer gate 在首个 PTE effect 前必须取得
[`address-space-and-memory.md` §2.10.3](address-space-and-memory.md) 定义的双 AddressSpace
mutation lease。M1 publication 要求 owner 只在 current trap hart active、provider 完全 inactive。
正常 Reply 的 terminal 要求 provider 是 current trap hart、owner inactive；caller cancel 则允许 owner 是
current trap hart、provider inactive；原 deadline、provider death、D90 等 quiescent cleanup 入口仍要求两侧
都 inactive。这些原投影必须由 scheduler/lifecycle 当前事实派生，不能来自 descriptor 或调用 payload；
普通 Current 投影的当前执行者不属于两参与 AddressSpace、任一 peer 仍在其它 hart active，或 quiescent
声明与两侧 VM active set 不符时，都必须在首个 PTE effect 前返回 `WouldBlock` 并等待同一 scheduler
rendezvous。普通 Current 仍只接受 Live，不准 Frozen 伪装 current。

同 gate 的 terminal-only execution 联合是另外一条受限机制：实际第三方 current 时要求两参与 AS 都
inactive；actual current 是 Live peer 时，仅允许另一侧 exact 已终止 target Frozen 且 active0。
它沿原 current/VM 与 exact Term 派生、同 gate prepare/revalidate，完整合同见
[startup-and-exit.md §D90](../execution/startup-and-exit.md)。它不能用于 ordinary Published-only
publication/terminal 入口，不放宽原全局 inactive driver，也不证明新的 IPC coordinator 或 survivor-wake
caller 已接线。原 quiescent provider-death 分阶段路径仍按下文执行。

lease
存续期间禁止两侧调度切入/切出、fault/mapping、device projection 和 D90。只有 provider 全窗口、
Buffer custody journal、target handle 与 Invocation visibility 已在同一不可失败尾段发布，才释放
lease。这样 provider 即使最终得到多页窗口，也不存在“先观察第一页，再等待其余页”的提前可见
状态。SMP 必须把同一契约实现为 scheduler rendezvous，不得把当前单 hart 条件静默扩张为并发安全。

一份 Buffer generation 只封一个 exact provider binding 和一个 exact access shape；授权同一 MemoryObject window 给第二个 provider
必须由 SYSTEM MM 另铸一个受限 Buffer view，不能在 invoke 时从 provider 列表选择。kernel-local journal
实际细分为 `CallerOwned -> Prepared -> Published -> Terminating(action) -> TerminalClosed(action) -> CallerOwned`：
`Prepared`开始持有不可见内部 reference；`TerminalClosed(RestoreOwner)` 已完成 provider
unmap/shootdown 和 owner mapping 恢复，`TerminalClosed(RevokeOwner)`则已完成provider closure与resident
revoked publication且没有恢复owner。两者都必须等outer capability transaction撤下provider BorrowScope后
才能释放该reference；Revoke分支同时把Buffer标为terminal revoked。revocation、deadline、
route 和 mapping identity 等所有普通失败必须发生在 PTE mutation 前；同一 mutation gate 内产生的
mapping closure receipt 之后，ledger 翻转不得再返回可恢复错误。receipt 只能由 lifecycle/VM 逐页提交
并完成 exact-hart shootdown 后形成，不能从 wire、Buffer bytes 或任意 nonzero digest 合成。receipt 与
runtime `BulkPublished` fact 共同绑定 ordered ResidentPageId set、两侧 GVA、实际页数、Buffer/Invocation/
operation sequence、mode、terminal action 与 mapping generations；terminal prepare 必须重算同一domain
并constant-time比较，换页或重排一律在首个terminal PTE effect前拒绝。
普通 `Buffer.Revoke` 也不能只推进 grant epoch 后宣称 bulk access 已关闭：当 ledger 已到
`Published/Terminating/TerminalClosed` 时，该窄入口必须返回 `WrongState`，由 invocation terminal、provider
death、deadline 或 D90 进入同一 mapping cleanup/quarantine composite；只有 `CallerOwned/Prepared`
尚无 provider PTE effect，才允许单独推进 epoch，且 Prepared publication 会因 stamp 漂移在改 PTE 前失败。

provider领取Received信封以后，不从信封、descriptor或client raw handle猜测数据面地址。它使用信封中已经
换成provider-local、同一BorrowScope的BufferHandle调用Native ABI v5.1
`Buffer::DescribeLocalWindow(OperationId=1)`。formal lifecycle dispatcher在同一trap gate内先解析当前Live
provider `StartFact`、HandleTable、`Buffer.Read` grant、deadline与revocation，再由真实ObjectAuthority要求
exact bulk generation仍处于`Published`、binding中的provider Process/AddressSpace与当前事实相同，最后才
返回sealed provider MappingRecord派生的GVA、window length和`RO(0x1)|RW(0x3)`观察。control Buffer、
DmaWindow、另一provider、另一AddressSpace以及所有非Published custody phase都不能通过这条路。

这不是第二份mapping权威，也不新增Buffer对象或Received annotation。返回值不带generation、Invocation或
授权能力，adapter必须把它与当前Invocation/Buffer attachment绑定成自己的`BufferTransferId`；块队列只
保存这个关联和kernel观察派生的length/custody，不保存可独立重放的GVA。每次bounce copy、DMA准备或完成
仍要按transfer id回到live adapter关联，确认Invocation/custody尚未进入terminal closure。terminal事务先
撤provider PTE并shootdown，随后撤BorrowScope；因此旧GVA即使被缓存也只会fault，不能成为绕过handle
revocation的旁路。为了保持这个失效模型，`DescribeLocalWindow`只允许有限deadline的Blocking零参数调用，
不能扩张成“查询任意Buffer mapping”或在Terminating阶段继续成功。

Reply、cancel、deadline、provider death 和 D90 共享同一条 action-bound terminal engine：先完成
provider-all unmap 与 shootdown，再把全部 resident page 推进到本次 sealed action 对应的终态。
`RestoreOwner` 随后执行 owner-all restore；`RevokeOwner` 则保持 owner 不可见，并把 exact page set 与
layout projection 留在 `BulkRevoked` 清理 journal 中。受信 execution projection 只证明哪一侧可以安全
改页表，不能替代 terminal action，也不能为“后台清理”保留一条不检查 active/resident hart 的即时
unmap 旁路。

Invocation terminal 本身也必须参与这份联合事务，不能在 mapping terminal closure 之前先写入 `Terminal`，再把
PTE cleanup 当作事后工作。唯一 Invocation authority 先铸造 move-only
`PreparedInvocationTerminal`：它固定 exact Invocation generation/CallId、最终 transport result、
terminal cause 与 terminal 时刻，并只读证明 audit、charge、parent、WaitSource readiness 与零引用销毁容量全部可提交；prepare 后
Invocation 仍为 `Pending`，waiter 不可观察。outer gate 随后按 custody journal 中已密封的
`BulkTerminalDisposition + terminal cause` 完成 bulk terminal、request BorrowScope 撤销及
result attachment 的 publish/abort，最后才不可失败地消费该 token，原子写 terminal audit、归还 charge、
发布 readiness 并解除 continuation。Reply/cancel/deadline/provider death 只能用各自受信入口生成结果，不能
让调用者直接构造通用 terminal token；SMP 必须由同一 IPC/lifecycle runtime lock 保证 prepare 到 commit
之间不交错第二个 terminal contender。

Reply 的正式 bulk 路径进一步拆成同一 runtime gate 内的三个机械阶段：首先认证 ReplyHandle、一次复制并
预留 result attachments、铸造 terminal token，同时只读固定 request reservation/BorrowScope cleanup；
其次在 provider-current execution projection 下提交 provider-all unmap，并按 sealed disposition 与
terminal cause 完成 resident/owner terminal：及时 Reply（包括 provider 明确返回的业务失败）选择
`RestoreOwner`；若 Reply prepare 发现 deadline 条件已经成立，则 cause 必须是 `Deadline`，
`RestoreOnProviderReplyElseRevoke` 必须选择 `RevokeOwner`，不能因为入口来自 ReplyHandle 就恢复 owner。
完成后 custody 推进到对应的 `TerminalClosed(action)`；随后发布或撤销 result staging、撤下 request BorrowScope，把
custody 关回 `CallerOwned` 并释放双 AddressSpace mutation lease；最后才消费 terminal token与一次性
ReplyHandle。`PreparedInvocationTerminal`、`Terminating(action)`、VM/resident plan 与 result staging 在
首个 mapping effect 以前属于同一组可撤销短事务：任一 fallible preflight 失败都必须逆序撤销全部短 reservation，
把 custody 精确恢复到原 `Published`，并保持 Invocation `Pending`。这个失败不得固定 terminal cause 或 action；
例如及时 Reply 的 restore preflight 失败后，稍后的 retry 若 deadline 已成立，必须能由新的 `Deadline` token
选择 `RevokeOwner`。从 mapping commit 的第一个 effect 开始，后续只允许不可失败机械提交；此时
`Terminating(action)` 才成为 crash/fail-stop 恢复依据，不能退回 `Published` 或改选 action。
若 terminal prepare 发现另一竞争者已先获胜，只有在 ObjectAuthority 已不再找到该 Invocation 的published/terminating
bulk generation 时才允许消费迟到的 ReplyHandle。

普通 `IpcAuthority::reply/cancel/expire_provider_due/provider_died` 与 Receive 内部的 deadline/delivery-failure
清扫没有 lifecycle/MM authority。真实 ObjectAuthority 因而按 exact Invocation 反查唯一 bulk generation；
一旦存在，这些便利入口必须在 terminal、FIFO、BorrowScope、Endpoint death 的第一个 effect 前返回
`UnsupportedOperation`（观察到已 terminal 但 custody 尚未关闭时返回 `WrongState`）。它们不能先终结再把
cleanup 交给后台。当前已闭合 host-testable provider-current Reply mechanism composite，但尚未接入
production trap dispatcher。owner-current Cancel 的host-testable mechanism也已复用同一三段事务：caller
Invocation cancel right只读铸造terminal token，owner-current execution完成action-bound mapping terminal，随后撤
provider BorrowScope、关闭custody，最后发布Cancelled readiness；普通Cancel的bulk fail-closed门仍保留给
尚未接线的production dispatcher。exact due Invocation的host-testable deadline mechanism也在同一
lifecycle/VM独占借用中私有构造并立即消费`Quiescent`投影；双方VM active set必须为零，双mutation slot随即
阻止新activation，mapping/capability/custody闭合后才发布DeadlineExceeded。production timer driver仍未接线；
provider-death/D90现已接入同一terminal primitive，但production D90 coordinator仍未接线，generic bulk门不得因此解除。

provider death 不能被实现为“枚举全部 Invocation，然后假定一次调用同时拿住所有 mapping lease”。同一个
provider 可以拥有多份 bulk Invocation，而这些 Invocation 会竞争同一 provider AddressSpace mutation slot；
强行全量 prepare 要么永久 `WouldBlock`，要么诱使实现绕过执行可见性门。D90 因而采用一套有界、单调且
可恢复的内核阶段，不新增 ABI 对象：

1. lifecycle 已先发布 exact `TerminationFact`，冻结 provider 全部 Thread/Wait，并把其 AddressSpace 置为
   `Frozen`；只有进入同一 ExitOperation 的 `Reclaiming` 且 attachment snapshot 明确要求 IPC reclaim 时，
   才能启动下列阶段；
2. IPC 在一次全量 preflight 后把 provider 所有仍开放的 Endpoint 从
   `Unpublished|Published -> Closing`。`Closing` 对 route、Invoke、Receive、wait 和用户观察立即等同
   `ProviderDead`，endpoint epoch 单调推进，WaitSource 被销毁；但 FIFO 中的 exact Invocation reference
   不被提前丢弃。原 publication reference 原子转成内部 death-journal reference；未发布 Endpoint 则显式
   取得同类 reference，所以最后一个普通 handle 此时关闭也不能回收 Endpoint 槽；
3. 后续每个短事务最多处理一份 Pending Invocation。它先铸造 exact `ProviderDead`
   `PreparedInvocationTerminal` 并固定 request-scope cleanup；若存在 bulk，则只在 owner/provider 两侧
   VM active set 都为零时取得 quiescent 双 AddressSpace lease。这里允许 exact provider 或 owner
   AddressSpace 已为 `Frozen`，但 `Current` 投影仍只接受 `Live`；随后仍按 provider-all unmap ->
   resident-all terminal -> action-specific owner restore或revoke journal -> BorrowScope removal ->
   custody CallerOwned -> terminal readiness 的唯一顺序提交。条件不满足返回 `WouldBlock`，Endpoint 保持 Closing、Invocation 保持
   Pending，协调者等待 scheduler rendezvous 后重试；
4. 只有 provider 已无 Pending Invocation、ObjectAuthority 对其全部 Invocation 均找不到
   `Published|Terminating|TerminalClosed` bulk journal、provider HandleTable 中没有残留 request reservation/
   BorrowScope，且所有 Endpoint 都已 Closing 时，最终短事务才把 retained FIFO references 逐项 release、
   推进 `Closing -> Dead`、释放 death-journal reference并铸造 `IpcReclaimReceipt`；lifecycle 在同一调用
   中把 receipt 记入 exact Process/ExitOperation。任一条件不成立都在最终 drain 的首个 effect 前拒绝，
   PM、普通 reclaim enum 或 nonzero digest 不能代签。

每个阶段一旦返回 progress 就可能携带 WaitSource/Invocation wakes，调用者必须交给调度器，不能因为尚未
取得最终 receipt 而丢弃。一个短事务内部仍保持“全部 fallible prepare 在前、mutation 以后无普通错误”；
跨短事务允许的唯一部分进度是 Endpoint Closing 或已经完整终结的一份 Invocation，不存在半张 mapping、
半个 BorrowScope 或已经 Ready 但 custody 未归还的状态。无 bulk 的 `provider_died` 便利入口可在一个
authority gate 内连续消费同样三阶段；发现 bulk 时仍在 Endpoint/terminal/HandleTable 首个 effect 前
`UnsupportedOperation`。当前代码提供 host-testable D90逐步推进与 receipt 记录机制；production fault/
exit coordinator、scheduler rendezvous 和 wake delivery 尚未接线，不得把机制测试解释为 runtime 已开放。

这不是新增 `BufferFactory`、`SharedMutable` 或第二套 IPC。纯控制 Buffer 没有 MemoryObject mapping，
继续走现有 retain/release；DmaWindow Buffer 由 Device/DMA teardown 管理，不得进入普通 bulk custody。
generic capability 算法仍负责 handle reservation，production IPC outer gate 只在对象 kind 为 MM-backed
bulk Buffer 时联合调用这一份 custody authority。一个 Invocation 最多携带一份 ordinary MM-backed bulk
Buffer；其余 attachment 仍可为普通 control/capability 对象。大块 scatter/gather 必须由一个多页 Buffer
window 或 stream/ring 表达，不能为同一 Invocation 叠加多份 AddressSpace lease。该限制是 operation-policy
和 M1 resource profile，不缩小 Native ABI 的八 attachment 编码空间。bulk 只允许有 reply lifetime 的
Invoke，且线级一律为 `Borrow`；SYSTEM MM sealed view 决定其落为 `ReadBorrowed` 或
`WriteTransferred`。`Move`、Send 与 Delegate/DelegateExact 在任何
handle/custody/PTE effect 前拒绝。没有这条联合门时，Endpoint policy 即使允许
Buffer attachment，也必须在任何 handle/PTE effect 前返回 `UnsupportedOperation`。
这一 fail-closed 约束同时覆盖直接 Invoke/Send 与 Reply result attachment：`ObjectAccess` 默认拒绝所有
Buffer，只有真实 Buffer authority 能明确把 immutable control 或受 Device/DMA authority 约束的 DmaWindow
分类为 generic-transferable；MM-backed bulk 必须精确 abort/拒绝，不能借反向 result Move 绕过 custody。

SYSTEM MM operation 4 的成功 result 是这条默认拒绝规则的窄例外，不是 generic Buffer transfer 的放宽。
outer runtime 只可铸造一枚短生命、不可序列化的 scoped `ObjectAccess` 投影；它只对白名单中的 exact
MM-backed Buffer object 通过 `preflight_generic_ipc_transfer`，其余 Buffer 仍返回
`UnsupportedOperation`，retain/release/revocation/长度与实际 transfer 仍委托唯一 `ObjectAuthority`。
该投影必须同时绑定且严格区分三组身份：

1. **控制面**：current SYSTEM MM Process、它服务的 SystemMemory Endpoint、active generation 与
   本次 Reply/Invocation；Reply provider 是 SYSTEM MM；
2. **owner 面**：调用 operation 4 的 raw-store 或 Entropy Process、它的 request id/profile key、owner
   AddressSpace/mapping 与 MM table 中唯一的 source handle；
3. **下游数据面**：`BulkBufferBinding` 中的 Endpoint/publication/epoch/provider 和 provider mapping；这里的
   provider 是 block 或 rng，不是 SYSTEM MM，不能拿控制面 Reply provider 覆盖或代签。

success reply 只能携带 exact one `DelegateExact` result attachment；wire 中 requested rights/deadline/
operation budget/delegation depth 必须全零，实际 child grant 只从 MM 已封存的 source grant 与
`MemoryControlBulkProfileBinding` 派生。source 必须是 MM table 内该 Buffer 的唯一 occupied handle，object
必须等于 `(generation, owner, request_id)` 解析出的 exact bulk Buffer，custody 必须为 `CallerOwned` 且尚未
绑定其它 Invocation；source rights、absolute deadline、operation budget 和 depth=1 必须与 mode/profile/
binding 全等，child 仅作 depth `1 -> 0`，不重新签名或接受 wire 收窄。非Success provider reply 必须是
零inline、零attachment。任何 identity、route、profile、grant、custody 或 duplicate-source 漂移都在 result
reservation/terminal effect 前拒绝；Reply 已输给 deadline/cancel/其它 terminal 时，provider source handle
仍保持可用。这里选 `DelegateExact` 而不是 `Move`，正是为了让 MM 持有的唯一 provisioning source 不因
caller 无 observer、lost reply 或结果 abandon 而消失。

nonzero result attachment 的 revalidate 只能检查第一次 `PreparedReplyAttempt` 与它已经建立的不可见
caller reservations，不能再次调用完整 `prepare_reply_attempt`。第一次 prepare 已经 retain exact object、
占住 caller slots 并把这些 reservation 绑定到 Invocation；第二次 prepare 会重复 staging、误报容量不足或
创建无法与第一份 token 对账的 retain。正式 revalidate 必须 effect-free 地重验 provider/caller table 的
post-prepare snapshot、ReplyHandle/binding、原 Invocation terminal 决策与 readiness preview、reservation
数量/对象/grant/operation identity，以及 outer gate 保存的 exact source/binding；随后只能提交原 token。
`HandleTableSnapshotId v2` 已以256-bit内容摘要覆盖每个slot的Capability、reservation operation、transfer
mode、source slot/generation与published phase；双方post-prepare snapshot、Invocation identity和预期count
已经固定整组staging，不得再把每项object/grant复制成第二份token-local真值。
零附件路径可以继续用等价的 read-only terminal 复算，但不得因此为带附件路径保留 re-prepare 旁路。

生产组合只能经 `ObjectAuthority` 的窄 custody 门分类并推进这份 journal；不得投影或借出整个
`BufferArena`。该门对 control Buffer 与 DmaWindow 返回结构化的“非 bulk”结果，outer gate 继续按普通
capability 处理前者，并让后者保持 Device/DMA 生命周期约束；它不能把两者升级为 MM-backed 数据面。
窄门只暴露 exact generation 的 phase、prepare/abort 与最后 preflight/commit，PTE/resident mutation 仍只
属于 lifecycle/MM composite。这样 IPC 既不能自行伪造 mapping receipt，也不会形成第二份 Buffer 真值。

控制面 descriptor 使用 Buffer 的不可变 snapshot 形态。当前内核机制中的
`BufferArena<N, BYTES>` 以固定容量槽保存 exact 授权窗口、object generation、
revocation stamp 与 kernel reference count；创建时只有一个 owned reference，
Duplicate/Borrow/Delegate 在发布前 retain，Close/生命周期回收在同一 authority gate
不可失败 release。最后引用消失时先净化窗口，再推进 object generation；generation
用尽的槽永久 Retired，不能让旧 ObjectRef 通过回绕复活。revocation epoch 同样禁止
回绕；epoch 已在最大值时再次撤销，会把对象推进为只可 release 的
terminal-revoked，读取、retain 和重新签发全部 fail-closed，不能让 max-epoch grant
永久可用。

长度语义属于调用 schema，不属于“读一下 Buffer”这个动作。对象先报告授权窗口
长度，随后只允许从窗口起点复制调用方要求的有界前缀：GrantRestriction 要求窗口
**恰好** 32 bytes，拒绝短缺和尾随数据；WaitMany 只要求窗口**至少**覆盖
`count * 32`，更大的授权窗口不会被误拒绝，但本次调用也不会读取多余字节。任何
provider 都不能借“大概够长”扩大解析范围。控制 Buffer 的 revocation authority
由 arena 从 exact `Buffer ObjectRef(slot,generation)` 派生；MM-backed Buffer 则只能由
对应 MemoryObject/provider authority 铸造。两者都不能由 VU payload 自报。

这类 control snapshot 不是 bulk data plane 的替代。MM-backed Buffer 仍是现有
MemoryObject 的 exact window，并执行上面的 CallerOwned/ReadBorrowed/
WriteTransferred/Returned 状态机、mapping revoke 和资源计费；不能为了复用当前
inline storage 而增加第二种公开 Buffer handle 或恢复 SharedMutable 默认语义。当前 arena 已具备
single-target MM projection 与 generation-local custody journal，resident authority 已具备逐页
custody journal，kernel runtime layout ledger 已统一 Device/Bulk reservation 名字空间；lifecycle/VM 现已
把两页以上的 publication/return、ordered resident-set digest、exact-hart closure 与 execution lease 组成
一份双向 mapping composite，并将 runtime 状态收束为 `BulkReserved <-> BulkPublished`。generic IPC 已把
Invoke/Send拆成上述 move-only prepare token、effect-free visibility preflight 与不可失败 commit/精确 abort；
但 production dispatcher 尚未把该 token 与 lifecycle/resident/custody mapping composite 联合接线，也尚未
取得可信 current virtual-hart fact。因此 formal MM-backed attachment 仍须 fail closed，不能把“各自的
mapping 与 IPC 机制都存在”
解释为 bulk data plane
已可用。Buffer 仍不提供 WaitSource。

控制 Buffer 的引导入口固定为 Native ABI v5.1 `ProcessSelf::SnapshotControlBuffer`，不新增
`BufferFactory` handle或SYSTEM服务。它只允许当前Live Process把自己当前AddressSpace中的
`1..=480` bytes做一次受检复制，成功后返回与原VA脱钩的kernel-owned immutable Buffer。
内核必须先核对ProcessSelf grant、lifecycle/AddressSpace、完整U=1 readable resident range、
非Device/guard以及HandleTable/object容量，copy或任一preflight失败均零发布；Buffer的revocation
domain从exact ObjectRef派生，调用方不能自报。这个窄uaccess原语只解决“第一个descriptor”循环，
不取代MM-backed bulk/shared/DMA Buffer，也不允许裸VA跨Process、IPC或持久格式传播。

当前 mechanism 已实现 shared decoder、runtime typed constructor、exact ProcessSelf/lifecycle
grant 校验、HandleTable/BufferArena 双容量 preflight、一次复制、immutable publish 与失败零发布；
Buffer slot/generation 上限也已经与 24-bit RawHandle 可表示域一致。production lifecycle 已能形成
真实 mapping/PTE/resident permit，kernel binary 也有 fault-safe SUM leaf adapter。二者现已通过
下述 BootGeneration joint router 交给控制 Buffer composite；当前 legacy boot 的 ledger 仍为
`Empty`，所以 wire 实际无副作用返回 `UnsupportedOperation`，不会因代码入口存在而提前开放。

这里的“同一提交”不要求把尚未具备 immutable operation-policy registry 的 Endpoint IPC 一并
开放。`SnapshotControlBuffer` 是关闭 descriptor bootstrap 环的唯一 ProcessSelf control-Buffer operation，可以先在
一个更窄的 production composite 中独立闭合：trap gate 必须同时观察 `BootGenerationLedger=Active`、
current scheduler publication、exact Live `StartFact`、caller 唯一 HandleTable 与同一
`ProductionRuntimeAuthority` 内的 control Buffer arena；随后以该 `StartFact` 取得一次性
`CurrentUserRangePermit`，并在 permit 的 process/lifecycle epoch/AddressSpace 与前述 fact 全等后才
执行 copy 和 publish。任何检查、copy、mint 或 handle issue 失败均零发布。`Unhealthy` 不等于普通
runtime 可继续铸造控制对象，本 operation 在该 phase 仍 fail closed；恢复、审计和关机使用各自
显式授权的控制路径，不能借 ProcessSelf 绕行。

`DescribeBootContext`是同一接口上独立的authority-free标量观察，只向exact BootRoot返回自身sealed
generation/role/SYSTEM-workspace；它不创建descriptor Buffer，也不使Endpoint或另一个Process的身份提前
可达。provider只能把该本地观察与Receive信封中的kernel-authenticated caller identity联合使用，不能从
payload、StartupData或environment补造任一身份字段。

M1 的 `ProductionRuntimeAuthority` 在一次 kernel lifetime 中只承载一个、激活后不可替换的
BootGeneration，所以普通 assembler 启动的 User process 与该 owner 同域，BootRoot 还必须由
`ExecutionSubject::BootRoot`/`PermitIssuer::BootServiceSet` 精确匹配 active generation。未来若允许
多个 generation 并存或原地 replacement，必须把 generation 纳入 User process 的 StartFact/runtime
domain 并给 object arena 增加 exact generation identity；不得复用本 M1 单代隐含关系。

设备与块/网络路径正式采用“IPC 控制面 + 受控共享数据面”：初始化、配置、授权、错误恢复和关闭走 typed IPC；块、包、网络帧等高频数据走 BufferHandle/ring；完成通知走 `Send` 或 stream event。数据面 handle 不授予 MMIO、整个块设备或 DMA ownership。DMA buffer 必须是 `Pinned` 并绑定设备/IOMMU domain；无 IOMMU 时使用 SYSTEM driver-owned bounce buffer，普通 workspace 不直接 DMA。该规则扩充 D72，并取代全 VU U=1 RW 映射。

DeviceHandle 本身不是通用 IPC attachment：它绑定 exact driver Process 与 HiveBase lease，
普通 Invocation 的 Borrow/Move/Delegate/DelegateExact 在 handle reservation gate 拒绝。client 只接收
driver 发布的 Endpoint/Buffer/ByteSource/ByteSink。设备激活、MMIO/DMA 联合提交、
queue/source epoch 与 D90 teardown receipt 的完整状态机以
[`system-services/device-and-resource.md`](../system-services/device-and-resource.md) 为准。

### 2.16.10 combined provider 与隔离预算

减少 IPC 次数和重复可变状态优先于把单次 IPC 做到极端。assembler 可以在不同 AssemblyRevision 中显式选择：

```text
separate providers:
  InterfaceA -> ProviderA process
  InterfaceB -> ProviderB process

combined provider:
  InterfaceA -> CombinedProvider process
  InterfaceB -> CombinedProvider process
```

combined provider 必须是经 Package Store 校验的 exact sealed PackageRevision/PackageInstance，同时发布多个明确接口；不是运行时把两个任意进程、地址空间或 safe state 自动融合。consumer 仍只依赖稳定 InterfaceId，不能通过部署形态判断权限或改变协议。

同一进程内的接口实现共享地址空间、执行身份、CAP、safe 可见性和故障域，遵循 `docs/architecture/system-model/object-and-identity-model.md` §2.7 的进程内信任闭包。AssemblyRevision 必须显式记录这种扩大后的信任域、grants、StateBindings、restart policy 和资源预算；combined provider 不能假装同时拥有多个互不相干的进程身份，也不能自动挂载被替代 provider 的私有 safe。

一份可变系统状态只能有一个提交权威。分离部署时也禁止 FS、MM、driver 等各自维护可独立提交的同一 page-cache、引用计数或 ownership 副本；必须由一个 provider/object owner 提交，其他组件持受限 handle 或消费事实流。combined provider 可以让这一权威成为进程内共享状态，但不能制造第二个写入权威。

当前明确不引入 HongMeng IC0/IC1 式普通服务入内核或内核地址空间机制隔离：微内核 TCB 仍只含 D7 机制，普通 provider 默认独立 VU 地址空间，可信组合使用 combined VU provider。只有真实 profile 证明在 activation prebinding、direct handoff、共享数据面和 combined provider 后，地址空间切换仍是主要瓶颈，才可重新提出新的特权隔离 ADR；在此之前不得以性能名义映射可写 kernel object、关闭进程隔离或加载服务代码进微内核。

### 2.16.11 跨 workspace、跨机器与重放防护

direct handoff 只适用于同一可信 SoS 微内核内。跨 workspace 调用必须经过可信 gateway：gateway 从内核上下文取得真实来源，重新检查边界 policy，生成新的目标侧 handle/call context，并保留 origin/delegation/audit provenance；本地 handle slot、PID、VA 和 ReplyHandle 数值禁止越界转发。

跨机器 transport 必须使用双向认证、机密性与完整性保护，至少包括 channel epoch、AEAD、单调 sequence/nonce、replay window、peer/workspace/interface binding 和密钥轮换。`CallId` 只解决关联，不单独提供密码学防重放。operation schema 必须声明幂等性/idempotency key 与重试条件；transport 在未知提交结果时不能擅自重放非幂等 mutation。

**当前M1仅本机（D132）**：上段跨机器要求属于后续transport，不能成为本机normal VM启动的前置。
SYSTEM VM与normal VM之间仍须满足本节既有的来源/目标身份、代际、对象翻译与关闭边界，
不得用guest自报workspace或共享裸句柄替代。D132的作用域选择现由D139补齐：两侧kernel局部
引用、HiveBase绑定的有界Wired、可信origin/epoch/sequence与Move escrow；B3仍须交付唯一wire
和真实consumer，不增加网络发现、远程路由或分布式控制面。

跨 workspace/机器在内核层一律视为异步 transport，即使 libOS 向调用方呈现等待式 `Invoke`。deadline 沿 gateway 只能缩短；断链、对端重启、channel epoch 变化分别返回结构化 transport error。remote reply 必须关联 authenticated call/channel 和目标 generation，不能仅凭 CallId 或来源地址接受。

同kernel本地队列依靠内核完整性、唯一 CallId、endpoint epoch 和一次性 ReplyHandle 防止伪造回复/陈旧回复；本机跨VM再绑定受保护通道的两侧身份、epoch与sequence；跨机器才增加认证加密和网络replay window。查找不可见对象仍返回 `NotVisible`，不得利用 gateway 错误泄漏对端 workspace、package 或 provider 存在性。

### 2.16.12 失败、审计与可观测性

目标 transport 至少区分：`NotVisible`、`InvalidHandle`、`StaleHandle`、`InterfaceMismatch`、`OperationDenied`、`GrantExpired`、`GrantRevoked`、`ProviderDead`、`DependencyUnavailable`、`QueueFull`、`ResourceExhausted`、`DeadlineExceeded`、`Cancelled`、`ReentrantCall`、`GatewayUnavailable`、`AuditUnavailable` 与 provider application error。精确数值和 ABI 布局由后续接口规范固定，但实现不得退化为空结果、通用 NotFound、无限等待或静默重试。

每个跨边界调用的安全审计记录至少包含 CallId/AuditTraceId、origin/current provider、workspace/package、InterfaceId/OperationId、grant snapshot/epoch、delegation 摘要、资源归因、结果和时间，不记录默认 payload。fastpath 只生成固定上限记录并进入有界 audit buffer；hash-chain 封装与持久批量写出不在同步调用关键路径逐条完成。必要审计记录不能静默丢弃：buffer 压力先施加有界背压，仍无法记录时按 operation policy fail closed 并返回 `AuditUnavailable`；SYSTEM/recovery 路径使用独立保留额度，不能与普通调用争抢至死锁。

性能 counter 与安全 audit 是两条语义：counter 可聚合且不成为授权事实，audit 必须可归因和防篡改。优化验收必须同时报告吞吐、p50/p95/p99、最大调用链、内存占用、pool/reclaim、失败率和安全路径覆盖；不得只展示无鉴权、无审计、单 provider 空载的最短循环。

### 2.16.13 预授权机制快路径与明确禁止项

IPC 性能分析产生一条可推广但不扩大内核策略面的规则：用户态服务可以提前决定策略并铸造有界 typed grant/handle，内核随后只执行已授权的机械动作并记录事实，复杂或耗尽情形回到用户态慢路径。分页的权威语义已经由 `docs/architecture/system-services/memory-service.md` §2.19 收口：VS fault 基线由内核派发给绑定的 SYSTEM MM；只有 MM 针对 exact MappingId/epoch、对象页、权限、commitment 与有界 reserve 签发 `FaultPermit` 后，内核才可以跳过本次往返并写入预留 oplog。permit 只是 MM 先前决定的批量缓存，不是第二个 pager；reserve 耗尽、file/package cache miss、权限变化和新 commitment 一律回到 pager IPC。本节不授权把 MM/FS/Package Store 策略移入微内核。

以下路径是正式禁止项：

- 相信 payload、caller 填写的 sender/PID/UserId/PackageId 作为安全身份；
- 以 receiver PID、字符串服务名、文件路径或裸地址作为公开 IPC 授权对象；
- 每次调用重新扫描装配图、包 manifest 或完整 grant 图；
- 让 provider 因接到调用而获得 origin 身份，或让 origin 自动继承 provider 的环境权限；
- 通过普通消息伪造 reply、重复消费 ReplyHandle 或在 endpoint epoch 变化后接受旧回复；
- 无界队列、无界嵌套、无界重试、无界 stack pool、无 deadline 的跨边界同步等待；
- 默认跨信任域 shared-mutable memory，或把 kernel object/内核指针映射成所谓 address token；
- 把本地 handle/PID/VA 原值传到另一 workspace/机器；
- 由 IPC 管理服务、PM 或 gateway 绕过 assembler 选择 provider；
- 运行时自动融合服务进程、把普通服务塞入 IC0/IC1、或以性能为由绕过 D72 设备数据面不变量；
- 把 audit、quota、reclaim 或 cancellation 当作可选调试功能而从生产调用契约删除。
