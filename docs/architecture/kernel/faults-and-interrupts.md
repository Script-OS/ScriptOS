# Native 最小陷入 ABI 与 capability invocation（原 §2.24）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.24 Native 最小陷入 ABI 与 capability invocation（D110）

正式 syscall ABI 不能从当前 0–12 编号表继续追加出来。当前表把 raw console、PID IPC、进程创建、2MiB GPA 映射、死亡 watch、mtime 和 workspace 控制全塞进 VU `ecall`，它验证了 trap/调度/服务链可以跑通，但已经和 D66–D109 的职责分层冲突。目标边界更简单：只有必须修改内核调度状态、handle table、wait registration、PTE/AddressSpace 机制或当前执行上下文的动作才陷入微内核；文件、包、terminal、设备、随机数和策略对象都留在 typed provider。

D110 的定量 revision 9 已独立固定在 `docs/interfaces/kernel-abi/native-abi-v11.1.md`，Rust 线级定义在
`shared::kernel_abi`。本节继续作为职责、安全与状态机权威；寄存器编号、位布局、
保留位和稳定状态码以该定量规格为准。当前 POC runtime 尚未激活它，这一点不能
因规格已经写出而被误报为实现完成。

### 2.24.1 三类逻辑入口

目标只保留三类逻辑 trap。revision 9 已固定 `a7=0/1/2`、两个 inline word、
最多八个 attachment、32-byte invocation descriptor header 和 40-byte
HandleAttachment；下列签名表达与定量编码一一对应的逻辑语义：

```text
cap_invoke(
    TargetHandle,
    OperationId,
    InvokeMode,
    AbsoluteDeadline,
    InlineArgs,
    HandleAttachments
) -> KernelStatus + InlineResult + ReturnedHandles

wait_control(
    WaitOperation,
    WaitSpecs,
    AbsoluteDeadline
) -> KernelStatus + ReadyResult

current_execution(
    Yield | ThreadExit | ProcessExitDeclare | BootRootReady | BootRootReadyFailed | BootInstallFaultReplyKey,
    StatusOrRequestedReasonOrReadyContractDigest
) -> KernelStatus | no-return
```

`BootRootReady` 只是当前执行 root 的状态声明，不是可指定任意 root 的管理调用。
调用方只能传 256-bit ready-contract digest；内核从 current Live `StartFact` 派生并
重查 generation/root/Process/sequence。SYSTEM MM 只能由内存 handoff 联合提交 Ready，因此
该普通 operation 必须对 MM 失败关闭。PM 依赖推进不读取裸 Ready mask；它使用
exact child `StartPermit` 的 `CommitEligible|Terminal` readiness facet 经唯一 `wait_many`
事件驱动唤醒。

`BootRootReadyFailed` 同样只描述当前 sealed root。普通 root/PM 的初始化失败进入各自 terminal
D90/generation composite；SYSTEM MM 首次 Ready 前的同一 wire 只更新
`MMInitializationPending` 的结构化stage/status/digest诊断并允许同一进程退避重试，不产生D90、
Unhealthy或Terminal。

这三个名字表示 ABI class，不要求每个 class 最终只能占一个数值。实现可以为常用模式安排多个 entry number 或 fastpath，但它们必须复用同一对象、权限、提交点和错误语义；不能因为多分配了一个 syscall 编号就长出第二套 IPC、wait 或 exit 状态机。

### 2.24.2 `cap_invoke`：handle type 决定 schema

`cap_invoke` 是 capability 调用入口，不是“万能字符串 dispatch”。`TargetHandle` 先在当前进程 handle table 中按 slot/generation/type 解析，然后由 target 的 object/interface revision 选择 operation schema；不同 handle type 的 `OperationId = 1` 完全可以表示不同操作，不存在全系统平面 op namespace。

典型 target/mode 如下：

| TargetHandle | 允许的调用语义 |
|---|---|
| `EndpointHandle` | typed `InvokeStart`、`Send`与runtime同步组合；只有绑定 provider Process/endpoint epoch 且带 `Receive` right 的 provider-side handle 才允许 `Receive`，普通 consumer handle 永远不能冒充接收端；operation set 由 interface revision 固定 |
| `ReplyHandle` | 一次性 `Reply`，绑定 exact CallId/caller/endpoint epoch/deadline |
| `InvocationHandle` | `TakeResult`、`Cancel`、状态读取；completion 同时是 WaitSource |
| `ProcessHandle` / `ThreadHandle` | 只执行 handle rights 允许的机制控制、状态读取与 completion wait，不接受裸 PID |
| one-shot permit | `StartCommit`、`InstallMapping`、`CreateThread`、`FinalizeProcess` 等已经由相应权威准备好的机械提交 |
| `ClockHandle` | 读取 D102 workspace time view/ClockEpoch；未来可被等价 time fast page 优化 |
| HiveBase gateway handle | 向 HS 提交已经类型化并绑定来源的 workspace/resource operation，不转发任意 SBI extension/opcode |

Stream 仍按 D84：先对 EndpointHandle 做 control invoke，得到 BufferHandle/ring/credit
等 typed data-plane handles；不存在单独的 `read/write/socket/file` syscall。handle
的 `Close`、same-process `Restrict/Duplicate` 属于内核保留的 meta operation：

- 三者只接受 `InvokeMode::Blocking` 且 inline/attachment count 都为 0；这里的
  Blocking 只是同 trap 返回，不允许等待 provider；
- Close 的 `a2..a6` 全为 0，没有 descriptor 或 operation deadline。它只按当前
  Process local slot/generation 原子摘除 entry 并执行不可失败的 kernel-local
  release hook，所以 provider/object 已死亡、epoch/revocation 已失效或 grant
  deadline 已过期都不能阻止关闭；
- Restrict/Duplicate 的 `a6` 必须是授权窗口恰好 32 bytes 的 BufferHandle，内容为
  `GrantRestriction { rights, deadline, operation_budget_ceiling,
  delegation_depth, reserved=0 }`。它不是普通 invocation descriptor；
- Restrict 原地收窄且 raw handle 不变。Duplicate 先预留新 local slot 和 object
  reference，成功只在 `a1` 返回新 RawHandle；任一失败都不改变 parent；
- 两者只能保留或收窄 rights、deadline、interface-scoped operation budget 和
  delegation depth，并逐字保留 provenance/revocation stamp，不能借 Duplicate
  刷新授权 epoch。

跨进程 transfer 仍只能作为已校验 40-byte HandleAttachment 以
`Borrow/Move/Delegate/DelegateExact` 发生，payload 中的整数永远不是 handle。

逻辑同步调用严格等于 `InvokeStart -> wait_many(InvocationHandle) -> TakeResult`；provider 的阻塞接收严格等于 `wait(endpoint readiness) -> Receive`。Native ABI v9.1 继续编码这两条 ordinary 路径，并新增 SYSTEM MM fault receive/reply intrinsic；三者都必须完整表达结果信封、fault envelope 与返回附件的拆分路径，不提供 Endpoint `InvokeMode::Blocking` trap。未来 revision 可以把 ordinary 路径融合成一次 trap/direct handoff，减少切换和 copy，但 timeout、cancel、ReplyHandle、ReadinessSeq、D90 freeze 与资源归因必须和拆分路径完全一致。fastpath 失败只退回等价慢路径，不能换错误、扩权或自动重放 operation。

### 2.24.3 `wait_control`：只保留一个阻塞核心

`wait_control` 承载 D101 的 bounded `wait_many`、空 specs 的 sleep-until、`AtomicWait` 和 `AtomicWakeOne/N`。Endpoint receive、Invocation、Process/Thread completion、stream credit、terminal event 与设备 completion 都使用对象自身的 WaitSource，不增加 `select/poll/epoll/park/sleep` 各自的内核状态机。

ABI只在明确的窄边界直接接收 local VA：`AtomicWait/AtomicWake`立即把它解析为 `MemoryObjectId + ObjectGeneration + ByteOffset + SyncEpoch`并校验 mapping/right/alignment/width；`ProcessSelf::SnapshotControlBuffer`只在当前Process内执行一次最多480 bytes的fault-safe copy；`Endpoint.Receive`与`Invocation.TakeResult`只向当前调用者的bounded resident range原子copyout canonical envelope。`BootInstallFaultReplyKey`只从当前 exact Ready Entropy root 的 private SystemSecret range同步读取32 bytes并一次性装载原FaultReply key。它们都必须在本次trap内丢弃VA，不能保存、跨上下文写入或把它变成可传递capability。普通 wait specs、attachment descriptor或大量handle list仍不得传任意用户pointer，按 §2.24.6 走bounded inline/BufferHandle。

`AtomicWake` 只是提示，不证明 mutex owner，也不授予对象访问。`wait_control` 的 registration、二次检查、terminal CAS、copyout 和 freeze 竞争完全沿用 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.21；融合的 receive/invoke 也只能调用这个 core。

### 2.24.4 `current_execution`：无需 handle 也必须终止

当前执行上下文转换必须在 handle table 已耗尽、全部普通 endpoint 已撤销或 PM/MM 正在故障恢复时仍可调用，因此不要求先持有一个“self handle”：

- `Yield` 只是调度提示；没有其他 Ready Thread 时可以立即返回，不承诺发生切换；
- `ThreadExit(status)` 结束当前 Thread，发布 D100 ThreadCompletionRecord；最后一个 live Thread 的唯一 `1 -> 0` 转换触发 Process D90；
- `ProcessExitDeclare(status, requested_reason)` 执行 `docs/architecture/execution/startup-and-exit.md` §2.17 的 freeze commit，原子停止全部 Thread并发布可信 TerminationFact，此后不返回用户态。它不等待 PM 批准，也不立即释放页、endpoint、页表根或进程槽。

当前 Process/Thread 身份与可委托的 self-control handle 由 `StartupData/InitialHandleTable` 提供，不增加 `getpid/gettid` 或 ABI query trap。`KernelABIRevision/TrapAbiClass` 已在 NativeLoadPlan、StartCommit 和只读启动描述中 exact 固定；应用需要展示或适配时读取该描述，不能靠试探未知 syscall 枚举内核能力。

调用者可以提供 application status 和“主动请求退出”原因，但不能伪造 `HardwareFault`、`KilledByController`、`IntegrityViolation` 等系统 termination class；最终 cause 来自 trap、ProcessControlHandle 操作或内核当前路径。Thread 创建时必须已经为 completion/final-thread transition 预留必要内核槽；process exit 使用 D86/D90 专属有界 reserve。即使 reserve 异常耗尽，内核也先保持进程 Frozen/ExitPending 并升级 generation unhealthy，绝不能返回进程让它继续执行或就地释放一半资源。

### 2.24.5 服务先决策，内核消费 one-shot permit

`cap_invoke` 统一入口不代表普通应用可以直接要求内核创建任意进程或映射任意页。跨服务决定必须先形成不可伪造的一次性 permit：

```text
PreparedKernelOperation
├── PermitType + PermitGeneration
├── IssuerAuthority / PolicyRevision
├── exact Process/Thread/AddressSpace/LifecycleEpoch
├── exact object/range/final permission ceiling
├── ChargeOwner + already-reserved budget/receipt
├── deadline/revocation/maximum consumptions
└── operation-specific recovery/oplog attachment
```

- 普通进程只能由 assembler 在完成 LaunchOperation 后 seal StartCommit permit；
  bootstrap/root 只能使用 BootServiceSet boot handoff seal 的 permit。PM 可以协调
  generational Process slot 并提交 permit，但不能创建、改写或补填其中的
  ExecutionContext/InitialHandleTable/initial thread facts；普通启动的 target 是
  workspace-scoped LaunchAuthority，root permit 则被 BootServiceSet 约束到 exact
  BootGeneration/role/image plan，内核不维护 PID/角色授权表；
- MM 维护 MemoryObject/MappingRecord、commitment 和权限策略，内核只消费 exact mapping/thread-stack permit 修改 PTE/调度对象；
- MM Ready 前所有 `BootWired` root 都必须完整 resident；额外 VU fault 是 root 的真实 fatal fault，
  不能派发给尚未 Ready 的 MM，并沿 D90/typed teardown 交给 HiveBase 决定本代终止。
  `BootMemoryHandoff` describe、stream 校验或 candidate import 失败本身不是 fatal fault：MM 只报告
  `MMInitializationPending` 的结构化 stage/status/digest。Candidate 封存前可以清理不完整前缀并在同一
  handoff 上退避重建；Candidate 封存后 Ready 错误不能区分窗口仍为 Armed 还是已进入不可重开的
  Closing，因此必须保留同一 Candidate 与 ready-contract digest 等值重试，不能重读窗口。只有 MM
  真正死亡/fault 或 HiveBase 明确取消 generation，materializer journal 才进入 terminal
  closure；handoff 提交后只允许当前 MM PagerEpoch 处理普通 fault，已退役 materializer 不得保留
  fault resolver、旧 registry 或 fallback route；
- PM 在 D90 receipts 齐全后持 finalize permit 请求内核销毁进程机制对象；
- HiveBase gateway 对 workspace、G-stage extent、power/resource operation 重新校验 origin 和 HS authority，不让 VS kernel 成为裸 SBI 代理；
- Device/driver、Package Store、VFS 等服务如果需要内核机械动作，也只能提交目标、范围、generation 和 rights 已经封死的对应 permit。

permit 的消费与 lifecycle attachment、handle publish、PTE/Thread 可见性在同一个线性化门提交。重复消费返回 `AlreadyCompleted/StalePermit`，不能执行第二次；freeze/revoke 先提交则 permit 失败并回收其预留资源。调用者 payload 中的 PID、VA、GPA、HPA、路径、包 hash 或 provider name 不能替代 permit 字段，内核也不调用 assembler/MM 现场重新做策略求值。

### 2.24.6 参数、buffer 与 attachment ABI

当前参数传递遵守下面的边界：

- 常见 target、operation、mode、deadline 和少量 scalar/inline bytes 走寄存器，保证 IPC fastpath 不先解析一棵用户内存结构；
- 大 payload、wait spec 数组、attachment descriptor 和大结果使用带 length/generation/access mode 的 typed `BufferHandle`，不是裸 VA/GPA/HPA；
- descriptor 是 bounded、versioned、无递归 pointer 的平面布局。revision 9 最多
  16 个额外 `u64` words、8 个 attachment 和 480 bytes，只接受 header/words/
  attachments 的唯一紧凑布局与 exact Buffer window；所有 offset/length/count/end
  运算 checked，拒绝 gap、尾随字节、非规范空 offset、整数回绕、overlap alias、
  重复 handle slot 和超 ABI ceiling；
- revision 9 的 `HandleAttachment` 固定 40 bytes，并显式携带
  `operation_budget_ceiling`；Restrict/Duplicate 则使用独立 exact 32-byte
  `GrantRestriction`，不能把二者或普通 invocation descriptor 互相解释；
- `AbsoluteDeadline` 必须携带/绑定正确 ClockEpoch；旧 epoch、相对 timeout 偷换或超调用者 deadline ceiling 都返回结构化错误；
- kernel 先一次读取 descriptor 到 fixed kernel-owned arrays，再验证全部 scalar、target、
  attachment type/rights/ownership、目标 handle-table 容量和 budget。request attachment
  按 `docs/architecture/kernel/ipc.md` §2.16 的 Prepare → Invoke publish → Receive delivery 推进：Move 只在 Invoke publish
  失效，target handle 只在 Receive 可见；中途失败必须按所处阶段原子撤销或释放
  reservation，不能出现“调用未发布但 Move 已丢失”或“尚未 Receive 已看见附件”；
- reply 返回新 handle 时先预留 caller slot；slot 不足必须在 reply 提交前成为显式 `HandleTableFull/ResourceExhausted` 路径，provider attachment 的归属按 schema 原子保留、返还或撤销，不能悬空。

少数必须读取当前进程普通内存的 copyin/copyout 只允许在显式 fault-safe uaccess 边界进行：不持 address-space/IPC 全局锁、不跨上下文切换、不保存另一个进程的用户 VA 等待以后写入。pageable pointer fault 返回 `InvalidUserBuffer` 或由调用线程在正常 MappingRecord 上先解决，不能让 supervisor fault 递归派发成代表内核访问的普通 pager request。性能 profile 以后如果证明 typed BufferHandle 准备成本过高，可以增加 per-thread call frame/fast page，但它必须是同一 ABI 的优化，不能恢复任意共享内存消息区。

每个实际链接 `uaccess` leaf 的 kernel artifact 都必须在自己的 trap entry 中识别同一个 exact
`sscratch=1` marker，并只把两个已知用户 load/store PC 的 access/page fault送往公共 fixup。
不能因为某个启动 root 按策略应当 `BootWired` 就删除这条 fault containment：PTE/ASID漂移属于
必须安全收束的内核边界，而不是可依赖其永不发生的优化假设。formal artifact 的 entry 在识别
marker 时必须先恢复原 kernel stack，再进入 fixup；公共 fixup 必须在解释 cause/PC 以前独立证明
`sstatus.SPP=1`。其它 privilege、其它 marker、其它 PC、其它 trap cause仍进入
该 artifact 的 invariant-failure路径。公共uaccess汇编不得把意外fault硬编码跳往legacy `_stack_top`
或legacy panic入口；正常与formal artifact分别提供自己的fatal hook，但共享同一个marker、PC集合、
清SUM/marker和`InvalidUserBuffer`返回语义。exact fixup通过`SRET`回到kernel-domain resume
时还必须恢复该artifact进入uaccess前的interrupt-stack不变量：当前单hart trap gate内
`SIE=0、SPIE=0`，因此resume在把控制权交回Rust前要清除`SRET`自动置位的`SPIE`；
公共 leaf 在 marker 置位前必须把外层 trap 的 exact `sepc/scause/stval` 保存到当前
kernel stack 的有界对齐 frame，并让 success、exact-fault 与 invalid 返回共用同一恢复尾。恢复
三项 CSR 和原 `sp` 以后，Rust wrapper 才能把
`InvalidUserBuffer`交给业务层。不能把一次可恢复的用户内存fault变成后续formal hardware gate的
伪不变量失败，也不能用恢复外层CSR掩盖错误 privilege/cause/PC——后者在公共fixup内已经是
不返回的 artifact fatal。

### 2.24.7 trap frame、寄存器与执行状态

正式 trap entry 的首个可写目标只能是 `sscratch` 给出的当前 Thread kernel stack。
entry先在栈顶专用 16 bytes 中 spill `t0` 与 user `sp`，清零 `sscratch`，再使用已保存的
`t0` 完成 `SPP==0`、exact stack-top 和 current frame 核对。只有这些门全部通过后才能写
kernel-owned trap frame、切换到 Rust 或进入任何生命周期权威。`t1/t2` 在写入 frame 前不得借用；
`sepc/stval/scause/sie` 也不得当作任意 XLEN 临时槽，因为 WARL/WLRL 会破坏用户寄存器或 fault 地址。

revision 9 的寄存器、结果清零和 preservation 集已在 `docs/interfaces/kernel-abi/native-abi-v11.1.md` 固定；
实现仍必须把下列 trap-frame 不变量逐项证明并纳入 CORE-1 验证：

- `ecall` 使用的 class/argument/result registers，以及唯一允许改变的返回寄存器；其余 GPR（尤其 `tp`）按契约保存；
- syscall 返回的 `sepc` 只推进一次，blocked/fused call 恢复同一 continuation；非法/未接受 trap 不误跳过下一条指令；
- `sstatus` 中用户可控与内核保留位的保存/清洗规则，SUM/interrupt enable 不能被用户返回态污染；
- 每个 Thread 使用 kernel-owned trap frame/kernel stack，内核不在用户栈上保存敏感状态；
- NativeLoadPlan 允许的 FPU/vector/ISA execution class。允许某扩展就必须按 dirty/ownership 规则保存恢复；未声明的扩展明确 fault，不能在切线程或 syscall 后泄漏前一个 Thread 的寄存器；
- 返回前清除未定义 result register、padding、临时 buffer 和可能包含内核指针/其他进程数据的状态。

这些规则同时适用于 timer interrupt、page fault、IPC direct handoff 和 nested kernel path。中断可以延迟当前 syscall，但不能观察半安装 handle/PTE 或用另一个 Thread 的 trap frame 返回。架构只要求定义明确的 preserved/clobbered set，不要求永远保存所有未来向量扩展；具体集合由 `KernelABIRevision + ExecutionClass` 固定。

#### 2.24.7.1 formal external interrupt 路径

formal raw-slot artifact 的外部中断只能沿正式入口闭环，不能接入迁移期
`hivebase::trap::run_guest`、旧 guest rotation 或 VERIFY scenario。HiveBase 先由
`formal_trap::configure` 建立 HS 边界，进入 kernel 后由 `_boot_kernel_trap_entry` 与
`boot_kernel_trap_handle` 保持 exact decision hart、HGATP root 和 workspace provenance；
ScriptOS VS kernel 再使用自己的 formal trap entry 接收 VU trap。任何只修改旧
`trap.rs`、但没有进入这条调用图的 PLIC/VSEIP 实现，都不构成 production 证据。
production formal runtime 已按本小节接通 external cause、动态 `sie` 投影、Device/WaitCore
publication 与 Ack 本地尾；这只证明正式调用图和 host/cross 机制闭合。外部签名 raw slot、live
DTB、真实 QEMU PLIC/virtio 中断与六根启动是否共同可达，仍只能由 B3d 的独立 QEMU harness
给出端到端证据，不能从源码存在性推导。

切换后物理 supervisor external interrupt 保留在 HS，不经 `hideleg` 下放；`hideleg` 只让
VSTIP 与注入态 VSEIP 进入 VS，HS `sie` 只增加 STIE 与 SEIE。物理 SEIP 的 cause 是 interrupt bit 加 9，
VSEIP 注入后 VS 观察到的 supervisor external interrupt 仍是 interrupt bit 加 9；
两者不能靠同一个布尔位或同一 dispatcher 分支混写。VSEIP 是在 function 23 完成旧
physical claim 以前持续成立的 level，而不是一次 edge；因此 VS `sie.SEIE` 不能按“存在
external route”静态开启。普通 trap entry 必须在进入 Rust 前显式把当前 hart 的 `sie`
清零；active restore 与 resumable-idle arm 再从 `DeviceAuthority` 的唯一 post-commit
pending 事实做一个不可失败、无缓存的纯投影：`pending=None` 才能打开 VS SEIE，
`pending=Some(claim)` 必须保持 VS SEIE 关闭。idle 另按 WaitCore deadline 打开 STIE；
pending、没有 Ready target 且没有有限 deadline 时不能进入 STIE-only 的无进展 WFI，
必须 fail-stop。无 pending、无 deadline 时可以只等待下一次 external progress。未知
interrupt、错误 privilege、错误 hart、错误 HGATP 或未绑定 source 一律 fail closed。
`hvip` 与底层 pending 状态共享位语义，因此 VSTIP/VSEIP 的设置和清除必须分别做
bit-level RMW，禁止整字覆盖或在切换 timer 时顺带丢失 external pending。

HS physical ingress 的唯一物理线性点是读取 frozen QEMU PLIC context 的 claim
register。该读取以前必须完成 controller/context/source、live lease、route epoch、
generation owner、pending 容量和注入目标的全部预检；读取以后只能不可失败地 mask
该 source、记录同一个 physical claim，并设置 VSEIP，或者因不变量破坏而 fail-stop，
不能返回普通可恢复错误。重复 SEIP 在旧 claim 未完成时不得再次读取 claim register，
也不得生成第二个 sequence 或第二次 wake。PLIC binding、claim/mask 和 VSEIP 注入属于
HiveBase 私有物理权威，不进入 Native ABI、普通 IPC payload 或 VU 可见 handle。

VS external trap 不重新解释 DTB，也不接收 VU 自报 source。它只通过现有 private Device
gateway function 22 读取先前 formal physical ingress 已认证并保存到 claim ledger 的 exact claim，随后由唯一
BootGeneration owner 联合预演 Device WaitSource、read journal、readiness batch、blocked
future wake 与 scheduler publication。在同一不可分 mutation gate 内必须先固化
`claim -> Device pending`，再以 WaitCore exact readiness commit 作为对 VU 可见的线性点；
其后只能不可失败地提交 wake 和 journal 收尾。同一个 claim
的 trap/reply-loss 重试只能返回 AlreadyPublished，不能重复提高 readiness sequence。
active VU 的 `interrupt|9` 不是一次 syscall completion：它不推进当前 Thread 的 `sepc`，
不写 `a0..a3` reply，也不把 current Thread 改成 Waiting。对 MmArmed、MmActive、PM 与 ordinary
active route，本次 external event 可以沿 §2.21.2 的受限 readiness-preemption 尾部切换：只选本次
整体预检 future-wake batch 中最低槽号、且不是 current 的 waking Thread；批外 Ready 不参与，空批或
self-only wake 恢复原 current。terminal-only D90 route 保持精确原 restore。目标及 lifecycle/VM switch
在首个 event effect 前预检；随后提交 exact wake batch，并经 Running→Ready、prepared AddressSpace
switch、target Ready→Running 的不可失败尾段恢复目标。若无该批内目标，external event 只发布 Ready，
保持原 current。idle 收到 external trap 时继续按 idle 规则从 wake/Ready 集合选 canonical target；
它不使用 active route 的批内抢占选择。

VU 只能凭 exact Device handle 和 WaitOne 返回的同一 sequence 请求
`AcknowledgeInterrupt`。VS 通过 private function 23 完成同一 claim tuple；HiveBase 必须先
证明设备 interrupt status 已清且原因已知，再提交 PLIC completion，随后才允许重新 enable
source并清除 physical pending；VS kernel 随后在同一个、仍关闭 VS interrupt 的 Ack trap gate 内
不可失败地清除 Device pending 与 WaitCore readiness，最后才恢复 VU 可观察执行。该顺序允许
HS在尾部记录下一个物理 claim，但新 VSEIP 在本地 Ack 尾完成前不能被 VS 观察。
still-asserted、未知原因、stale sequence、
route/device/generation 漂移或 completion reply 丢失均保留同一 pending/journal 供 exact
重试或进入 quarantine，不能伪造成功。Device Ack validator、function 22/23、VS external
trap 与 PLIC backend 必须原子开放；在此之前它们都保持 fail-closed，不能用 host fixture、
手工注入 VSEIP 或旧 QEMU harness 代签可达性。

### 2.24.8 handle close、并发调用与 D90

close 只阻止该 local handle 之后发起新操作，不自动撤销已经成功发布的 Borrow、Invocation 或 provider 业务 effect。需要取消 in-flight Invoke 时必须持有并消费 InvocationHandle 的 Cancel right；需要撤销远端授权时必须走 grant/revocation epoch。`Move` 在调用发布点让 sender slot 失效，`Delegate` 同时创建收窄 child；close、invoke、move、revoke 和 D90 freeze 都在 handle/lifecycle gate 上竞争，不能靠执行顺序猜测。

阻塞 syscall 进入 Waiting 后，D90 freeze 一旦提交就不再返回用户态；wait registration、InvocationHandle、ReplyHandle、prepared permit 和待安装 result slots 都进入 attachment snapshot。provider reply、deadline、cancel、close、provider death 和 freeze 仍由各自 terminal CAS 决定唯一结果。非幂等 operation、RandomFill、文件 mutation 或设备 command 不得因为 trap 被中断、reply 丢失或用户 wrapper 收到 transient error而自动重试；是否安全重试只来自 interface schema/idempotency key。

`cap_invoke` 可能形成调用链，但 D85 的最大深度、cycle/reentrant policy、budget donation 和 direct-handoff ceiling继续生效。generic entry 不能因为 target 是 kernel object 就跳过 origin/charge/deadline，也不能因为 target 是 SYSTEM endpoint 就把 provider 身份和 caller identity合并。

### 2.24.9 Native、WASM、SYSTEM 与未来 personality

ScriptOS Native ELF 通过 SDK/libOS 使用这三类入口。程序可以手写 `ecall`，但只能提交自己 handle table 中的 slot；知道一个别处 handle/PID/GPA 数值不会增加权限。SYSTEM VU 服务使用同一 ABI，只是 BootServiceSet/assembler 给它的初始 root handles 不同，不存在未文档化的“服务专用 syscall 表”。

WASM module 不直接拥有 syscall ABI。Component/WASI adapter 把 guest resource 调用转换为 runtime Process 已持有的同一 typed handles；AOT/JIT code 只有通过 validator、engine code-generation policy和 W^X sealed mapping 才能执行。如果 guest 借 runtime bug 取得任意 native code execution，它至多进入该 runtime Process 的既有 trust closure，仍不能越过内核 handle table；需要更强隔离的 WASM consumer必须使用独立 Process。

未来 Linux compatibility 不加入第二张内核 Linux syscall 语义表。若静态 musl personality 立项，Process 的 `TrapAbiClass` 必须在 StartCommit 固定，foreign trap 由内核盖章 caller/generation/sequence 后转给 exact personality endpoint；VFS、signal、fd、fork 等语义仍在 sandbox 用户态。ScriptOS syscall number、Linux number 和 service OperationId 不因数值相同而进入同一 namespace。D110 当前不启用 foreign route。

### 2.24.10 ABI revision 与错误分层

每个 machine/SoS boot generation 只承诺它声明的 exact `KernelABIRevision` 集合；目标起步只激活一个正式 Native revision，不为历史 POC 或旧 Native revision保留兼容分支。Native ELF requirement 与 loader/runtime requirement 由 assembler 固定进 NativeLoadPlan，StartCommit 前再次由内核核对：不匹配就拒绝启动，不能等第一条未知 syscall 才猜测 ABI，也不靠应用循环 probe feature。

kernel revision、service interface revision、WIT world revision 和 PackageRevision 是不同标识。VFS 增加 operation 不要求修改 kernel ABI；重新排列 kernel trap frame 也不能假装只是某个 service minor version。kernel 更新需要新 boot generation和 workspace 干净重激活；旧进程 trap frame/地址空间不跨 kernel ABI恢复，data/safe/AssemblyRevision 按既有事务重新装配。

返回值至少分两层：

- `KernelStatus`：`Success`、`InvalidHandle`、`StaleHandle`、`WrongHandleType`、`UnsupportedOperation`、`AbiRevisionMismatch`、`OperationDenied`、`DeadlineExceeded`、`Cancelled`、`WouldBlock`、`InvalidUserBuffer`、`HandleTableFull`、`ResourceExhausted`、`ProcessExiting`、`ProviderDead` 等 transport/mechanism 结果；
- provider application result：由 versioned interface schema 定义，只有 KernelStatus 成功取得合法 reply 后才解释。

Native libOS 可以映射为自己的 error type或兼容 errno，但内核不维护每线程 errno。未知 trap class/operation 必须无副作用返回 `UnknownKernelCall/UnsupportedOperation`，不再像当前 POC 一样直接杀进程；重复恶意调用照常计入 CPU/audit/budget，不能借错误处理取得无限 reserve。真正硬件非法指令、MemoryViolation、伪造 return privilege 或完整性破坏仍进入 D100/D90 fault termination。

### 2.24.11 当前 0–12 的取代关系

| 当前 POC syscall | 正式目标 |
|---|---|
| `PRINT` / `GETCHAR` | 删除；stdout/stdin 使用 ByteSink/ByteSource 与 Terminal Provider，raw console 只供 kernel/HiveBase emergency diagnostics |
| PID `IPC_SEND/IPC_RECV` | `cap_invoke(EndpointHandle, ...)`；内核生成 CallerContext/ReplyHandle，不按 PID 寻址 |
| `PROCESS_CREATE` | assembler（root 为 BootServiceSet）seal LaunchOperation/StartCommit permit，PM 只协调 generational slot/提交，内核消费 exact permit；普通应用无裸 create syscall |
| `MAP_BLOCK/UNMAP_BLOCK` | 删除 raw PID/VA/GPA 形式；MM 决策 MappingRecord，内核消费 mapping permit 执行 4KiB PTE 机制 |
| `PROCESS_EXIT` | `current_execution(ProcessExitDeclare)`，只 freeze/发布事实，D90 后续回收 |
| `WATCH(pid)` | ProcessHandle/ThreadHandle WaitSource + TerminationFact/CompletionRecord，删除 watcher PID 槽 |
| `TIME` | `cap_invoke(ClockHandle, Now)`；未来只读 time fast page 必须语义等价 |
| `WORKSPACE(op,id)` | typed HiveBase gateway handle，按 origin/rights/operation schema 调用；不开放任意 HS/SBI passthrough |
| `YIELD` | 保留为 `current_execution(Yield)`；只是 hint |

当前 `crates/shared` 的“syscall 编号固化、只可追加”、40-byte Message、`Error` enum、`service_vfs`/shell/PM wrapper 和 `kernel_trap_handle` 大型 `match a7` 都是 POC 兼容纪律，不约束 D110。正式迁移完成后直接删除旧分支和旧 wrapper，不维护双 ABI。`print/getchar/workspace` 的内核转发、固定 PID、跨上下文写用户 VA、2MiB map 和 exit 即释放等旁路必须随各自正式 provider/机制落地而消失。

### 2.24.12 对抗性与失败矩阵

| 场景 | 必须结果 |
|---|---|
| 用另一个进程的 handle 数值调用 | 只查当前 handle table；slot/generation/type 不匹配，返回 Invalid/StaleHandle |
| 用 Endpoint operation id 调 kernel object或反向混用 | target type/revision 选择独立 schema，返回 WrongHandleType/UnsupportedOperation，无平面 op 混淆 |
| 普通应用提交 PID/GPA/HPA/path 请求创建映射/进程 | 没有对应 one-shot permit，内核拒绝；不会现场向 MM/assembler 猜测授权 |
| attachment 校验到一半失败 | 调用、slot reservation、Move/Delegate/DelegateExact 和 provider visibility 全部不发布，原 owner 保持一致 |
| reply 成功但 caller handle table 已满 | reply 提交前走显式容量结果；returned handles 按 schema 原子保留/返还/撤销，不形成孤儿 |
| close 与 in-flight Invoke/revoke竞争 | 各自在线性化点决定；close 不伪装 cancel，revoke epoch阻止后续使用，已提交业务 effect 不倒放 |
| fused blocking Invoke/Receive 与慢路径结果不同 | 视为内核错误；两者必须共用同一 WaitId、deadline、cancel、reply与resource accounting |
| syscall 参数指向 pageable/unmap/恶意重叠内存 | 普通 payload 不接受裸 pointer；受控 uaccess失败返回 InvalidUserBuffer，不在持锁内递归 fault |
| trap entry 先使用 `t1`/FPU/vector再保存 | 禁止；必须先保存声明的用户状态，返回前清洗未定义寄存器，防止破坏/泄漏 |
| ProcessExitDeclare 时内核 reserve耗尽 | 进程保持 Frozen/ExitPending并升级 unhealthy；不返回用户态、不半释放、不等待 PM批准 |
| 用户把主动 status伪造成硬件 fault/killed cause | kernel只接受 application status/requested reason；可信 termination class由实际 trap/control path生成 |
| 旧 Native ELF 在新 kernel revision上运行 | assembler/StartCommit exact mismatch拒绝；不保留旧编号兼容、不用运行时 probe |
| WASM guest或 SYSTEM服务尝试隐藏 syscall旁路 | WASM只经 adapter；SYSTEM同一 ABI/handle检查；无 raw SBI/MMIO/console/pager旁路 |
| 未知 syscall/opcode洪泛 | 无副作用结构化失败并计费/审计；不能扩权或耗尽 recovery reserve，也不因普通未知号直接整机/进程崩溃 |

### 2.24.13 实现顺序、已经固定的数值与剩余门

迁移先定义 `KernelABIRevision`、三类 logical request/result、typed target dispatch、KernelStatus 与 trap-frame preservation；随后用 EndpointHandle 替换 PID IPC，并把 wait_many/direct handoff贯通。再依次用 Process/Thread/Mapping permits替换 process_create/map/watch/exit，接 ClockHandle和 HiveBase gateway，最后删除 raw console/workspace/0–12 wrapper。Native SDK/libOS 与一个真实 Native ELF作为第一消费者；WASI adapter复用同一 handles做交叉验证。

定量 ABI 不再停留在“之后再定”。`docs/interfaces/kernel-abi/native-abi-v11.1.md` 与
`shared::kernel_abi` 已经固定 revision 9 的 `a7=0/1/2`、argument/result
registers、inline word ceiling、descriptor/attachment/wait wire layout、
`RawHandle = slot24 + generation24 + type16` 和 KernelStatus 数值；Rust host
layout/invalid-bit tests、RISC-V release build及 ELF 常量检查已经通过。汇编中的
call 编号由 `global_asm const` 直接取 Rust 常量，不维护第二份手写编号。

CORE-1 同时固定了第一版 RV64 integer trap contract：`TrapFrame = regs[32] +
sepc + scause + stval`，size `0x118`；formal M1 production 每 Thread 使用 256KiB kernel stack，
legacy 迁移实现暂留 16KiB，二者都不是用户可查询 ABI；`satp` 通过独立
AddressSpace projection 恢复；VU 运行时 `sscratch` 只能是 exact current kernel-stack top，
进入 kernel 并完成 16-byte spill 后立即清零；返回 mask `0xC6702` 清
`SIE/SPP/VS/FS/SUM/MXR`，再置
`SPIE=0x20`。按地址猜测 trap 来源的 `trap_from_s` 已删除。旧 runtime 的
QEMU VERIFY 与 `GPR31_OK` canary 只是历史机制证据，不能代签这个新 formal frame。
正式验收必须对 `x5/x6/x7` 的任意低位、nonzero `stval`、Ready 前/后 fatal、
foreign/null/misaligned `sscratch`、`SPP=1`、interrupt 以及返回寄存器集分别给出
formal artifact/QEMU 证据；外部 signing key 未提供时只能记录为未运行，不得把 host/cross
编译或旧 harness 写成新路径已验证。

fatal 的成功终态还必须区分“进程不再 current”和“CPU 已离开该进程的内核栈”。普通
SYSTEM root 的 generation-aware terminal edge 在源 Thread 栈完成全部 effect-free preflight 后，
先把唯一 prepared transaction 发布到 kernel-private scratch，再在第一次 D90/fault/lifecycle mutation
以前把 CPU 切到 formal runtime storage 内的 kernel-owned idle stack。之后才在该栈上原位提交 D90、
future wake、kernel-idle 或 successor `satp`、VM active-hart 与 current tuple；不能等 Thread 已经
`Frozen` 后仍用它的 Thread 栈运行大型 Rust commit 链。

没有 successor 时，成功尾段清空 scratch 后以 `sscratch=0` 进入 resumable idle，并只按已证明的
timer/device source重新开放中断；存在 successor 时则从同一 idle stack进入 restore leaf。永久
interrupts-off terminal idle只属于已经证明整代闭合的 finalizer。停留在 Frozen Thread stack 上
`spin_loop`、普通 invariant fail-stop 或把 64KiB bootstrap stack借来继续运行，都不能伪装成上述成功
终态。

剩余的不是重新讨论这些数值，而是完成它们的消费者和压力门：

1. 让新 dispatcher 真正消费 0/1/2，逐项校验保留位，并一次删除旧 0–12；
2. 保持 TrapFrame/runtime-storage offset 只从 Rust 布局生成，并让最终 ELF 门继续逐条证明
   `AUIPC+ADDI` 的精确目标；不得退回 GOT `la`、汇编字面 offset 或只看指令外形的检查；
3. 把已经进入 formal production owner 的 handle table、Endpoint、WaitId 与 D90 沿同一
   dispatcher 继续接到 MM 与其余 SYSTEM roots；
4. 在已经通过的 host/cross/ELF 静态门之外，用 kernel synchronous fault、恶意
   descriptor、两 Thread、`-smp 2/4` 和真机/profile 固定其余 preservation 与
   fastpath 门槛。

后续实现可以在新 ABI revision 中改变尚未承诺的容量，但不得回写 revision 7
既有字段，也不得重新引入 Linux syscall policy、PID 寻址、裸资源地址、任意用户
pointer、第二套 wait/exit 状态机或旧 ABI compatibility branch。
