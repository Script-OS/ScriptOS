# ScriptOS Native kernel ABI v25.1

本规范将 Native kernel ABI 硬切到 major 25，并固定首个 SYSTEM ordinary Native consumer 所需的 Namespace capability 与启动交付。正式 revision 为 25.1；`KernelABIRevision=25`。ELF、manifest、Requirement、SDK、formal route、PM 与 machine profile 必须同片硬切，不保留 major24 或旧 major25 parser。这里的 minor 1 只表示在 major25 内增加本文件列出的闭合 schema，不表示 major 间兼容。规范候选状态为**实现候选/待验证**；不得把本文当作运行验收记录。

Native v24 的 Completion/ACK 语义不变并在 major25 继续继承；原 `ReceivedInvocationEnvelope v3`、`AuditRecord v2.1`、Startup2、SystemMemory6、MemoryControl8、MM Entry5 等各自 revision domain 不因本版变化。ProcessSelf known-right mask 仍为 `0x3`，普通自身控制仍使用已有 SnapshotControlBuffer、StartStageProcessSelf、ExitDeclare 路径。D129 的普通 StartPrepare/StartCommit 提交语义继续适用。

## ABI 版本及 hard cut

- 所有普通 Native image 与生产调用端声明 `KernelABIRevision=25`，Requirement 使用 major25 且重算完整 digest。
- 旧 PM service revision 1/2 的 decoder 不接受本版 revision 3 completion operations；启动仍必须携带完整 Namespace plan，不兼容省略 Namespace 的旧请求。
- 新 consumer 的 required initial slots 精确为 slot 0 ProcessSelf 与 slot 1 Namespace；不授予 Clock、Environment 或 BootRoot provisioning。槽选择仍来自同一已检查 EntryContract，不由 payload 或路径字符串决定。
- 成功 StartCommit 的 child handle table 必须含同一 Prepared target 对应的精确 ProcessSelf 与 Namespace grant。泛化的空表 StartCommit 能力不替代该 profile 契约。

## ProcessSelf 与 StartPermit 操作

ProcessSelf 仍是 exact target 自身的 ordinary self-control grant。原有 snapshot、ExitDeclare、Completion 等操作保持原 ABI shape 与权利检查。原 `StartStageProcessSelf` 仍按 Prepared target/permit 产生不可见的目标 self grant；其 target slot、rights、absolute deadline 与本版完整 plan 的字段必须相等。

StartPermit 增加唯一的 `CreateNamespace` 操作：

| 操作 | OperationId | 调用 | inline | descriptor | attachment | 成功结果 |
|---|---:|---|---|---|---|---|
| CreateNamespace | 5 | Blocking | 0 words | 136 bytes：`[actual_provider_raw, original_launch_selector] + CoreInitialPlan`（13 words） | 0 | `[namespace_raw, 0, 0]` |

请求只允许来自真实 current Assembler 的原始 ordinary StartPermit owner。Kernel 还须验证当前实际 provider Receive grant、已发布 policy、Prepared target、LA/AS draft、完整 checked profile 和同一 plan。`actual_provider_raw` 与 selector 都是关联输入，不独自授予权限。调用 deadline 为 plan 中的共同绝对 E。成功在原 permit slot 保存一次性 Namespace birth memo；memo 只允许相同 owner、Prepared target、provider、plan 与仍 Owned 的原 source entry 精确重放。Move、Close、stale 或终结后的 permit 不得重铸、复活 Namespace。未知结果保留原调用与页，不发第二次创建请求。

PM 的原 `Process::CoordinateReclaim` grant 另允许 `Stop`，OperationId 7。请求为 Blocking、一个非零 inline word `lifecycle_epoch`、第二 word 零、无 descriptor/attachment，使用有效的绝对 deadline。Kernel 只接受真实 current 且健康的同一 SYSTEM PM、原 canonical coordinator grant 与仍 Live 的同 workspace ordinary target；它以 `Killed/AuthorizedController/ProcessExiting` 对该代提交 D90 及 exact scheduler wakes，PM 保持 current。成功返回 `[exit_id,lifecycle_epoch,0]`，其中 `exit_id` 为本代正式 exit operation。相同代、相同终止事实的重复调用返回相同结果；错代拒绝，已由其它原因终止的目标不得被 Stop 覆盖。Stop 只冻结并开始原 D90 收尾，完成记录、物理回收与 Coord Close 仍走现有 PM reclaim/consume 路径。该 Kernel 操作不赋予 loader 直接的 Process grant。

## Namespace typed capability

Namespace 是独立 typed capability variant，带自己的 generation/refcount 与不可变 owner、target Process、assembly revision、package instance 和 original operation selector；它引用原 shared provider Endpoint。它没有私有 queue、WaitSource、publication ref 或额外 policy registry。普通 Endpoint locator 与 Namespace locator 不可互换；原 RawHandle retag 不可把任一类型变成另一种类型。最后一个真实 Namespace 引用释放后，Kernel 退役该 view 并释放 underlying Endpoint reference 一次。此局部寿命不代替整代 D90 或持久 PM journal。

Namespace grant 对首 profile 精确为 `READ=1`、operation budget ceiling 1、delegation depth 0，并以同一个非零 epoch 的绝对 end E 限时。ProcessSelf 精确为原 `SnapshotControlBuffer=1`、budget ceiling 1、depth 0；二者在同一 `CoreInitialPlan` 中以不同 slot 表达。Namespace 不给 Invoke、Delegate、Action 或 execute 权限。

## CoreInitialPlan 与 PM service revision 3

`CoreInitialPlan` 是唯一完整初始授权投影，固定 11 个 little-endian `u64` words：

| word | 含义 |
|---:|---|
| 0 | plan revision `1`；高位保留为零 |
| 1..2 | 非零 `EntryContractId` 的 16-byte little-endian 表示 |
| 3 | ProcessSelf target slot，`u32` 值，高位为零 |
| 4 | ProcessSelf rights，精确 `1` |
| 5 | ProcessSelf operation ceiling，精确 `1` |
| 6 | 与 ProcessSelf 不同的 Namespace target slot，`u32` 值，高位为零 |
| 7 | Namespace rights，精确 `READ=1` |
| 8 | Namespace operation ceiling，精确 `1` |
| 9 | common absolute deadline ticks，非零 |
| 10 | common clock epoch，非零 `u32`，高位为零 |

两项 delegation depth 都固定为零，非 plan 字段不能扩大权利。plan 必须由同一次 checked EntryContract/source 计算；当前 profile 不允许隐含第三项 Required 来源。

所选普通 loader 的同一 11-word plan 使用受限控制扩展：word7 精确为 `READ|REPORT_HANDOFF|LAUNCH_NODE|STOP_NODE=15`，不改变其他 slot、ceiling、deadline 或委托边界。`StopNode` 的 Namespace operation7 在原 Borrow/Endpoint 门内传递节点 ID 和 PM Started epoch，由 Assembler 复核原绑定后调用 PM service operation4；普通内容 consumer 仍是 `READ=1`。

PM service 从 revision 2 硬切到 revision 3，operation-set ID 为 `0x534f_5350_5253_0003`；旧 revision decoder 不接受本协议。它是服务 Endpoint 版本，不改变 `KernelABIRevision=25`。原 `Start` operation 的请求 descriptor 仍固定 200 bytes：11-word plan（88 bytes）后接 StartPermit Move（40 bytes）及 Namespace Move（40 bytes），attachments 按此顺序各一个。Permit Move 是 canonical zero-grant source，Namespace Move 精确携带 `READ`、budget 1、depth 0 与 plan E。原两个 Move、各 source/destination entry、same Prepared target、factory memo、plan 与批量 reservation gate 保持。

Completion consume 顺序与 Fetch/Confirm wire 固定见 [Process Manager interface v3.0](../service-protocols/process-manager-v3.0.md)：PM 保留 32 行 RAM journal，完整写入 CompletionRecord 后才 Kernel exact ACK；Assembler 再以三块 Fetch 取齐完整1280B正文，以一个1392B RawStore immutable ObjectPut、retention Ref 与独立 Head CAS 持久消费；完整正文及 ACK outcome/digest 经 Fetch/Confirm 闭合后，PM 才 typed Close 原本地 Coord 并复用行。此 userspace 服务版本不增加 Kernel opcode、rights 或 KernelABI major。Unknown custody 保留原精确 call/intent，不能自动重发或以超时推断完成。

首次 Acquire 后，PM 必须按 plan 中不同的 target slots 依序 StageProcessSelf 与 StageHandles(Namespace)，再以完整两项提交 StartCommit。两次成功的返回 words 分别为 `[1, 0, 0]`、`[2, 0, 0]`，首 word 是同一 permit 的累计 staging 数，其余为零；它们不是空结果。每次 stage 的 rights/deadline 精确对应 plan；Commit 只接受完整 pair。容量失败、Close 和死亡回滚必须在真实 Objects/table composite 中同时恢复 NS、Endpoint reference、permit 与原 source entry。未知结果保留原 tuple，不再造第二 tuple。

## Namespace Interface v1.1

Namespace 使用 `InterfaceId=0x534f_534e_414d_4553`、revision `1`、operation-set `0x534f_534e_5350_0001`。完整 request/reply 编码见 [Namespace Interface v1.1](../service-protocols/namespace-v1.1.md)。本 Native ABI 只固定 Kernel 侧 capability、intrinsic、typed bridge 与 result custody；协议 codec 只有 shared 唯一实现。

Kernel intrinsic `DescribeGrant` 与 `DescribeBinding` 返回 `KernelCallSuccess.words:[u64;3]`，不是 IPC `InvocationResultEnvelope`。两者使用 `(0,0)` deadline marker，仅限这两个 metadata 操作；Kernel 仍取实际 now、校验当前 grant/revocation 与 exact Namespace generation。`DescribeGrant` 返回 `[holder_end_ticks, epoch, call_end_ticks]`：前两项是实际 holder grant 的截止时间；第三项与其同 epoch，取 holder end 与当前 now 加 Namespace 既有单次调用窗口的较小值。`DescribeBinding` 仅在真实 pending Read BorrowScope 中返回 `[original_selector, assembly_revision, package_instance]`，并确认 Namespace 与原调用 target exact 关联。

## Typed Namespace Read bridge

通用 Endpoint Invoke 仍要求真实 Endpoint Invoke grant。Namespace Read 先验证 Namespace view 和 exact Read grant，再由 Kernel 私有 typed proof 进入原 Endpoint policy/queue/Invocation transaction；不创建临时 caller Endpoint entry，不从 receive-only provider capability 或 raw retag 推导调用权限。

对本 profile 唯一开放的 `Read` 是 Start / operation 1，inline 为 `[offset,count]`，descriptor 为 canonical 120-byte request，attachments 精确为两个 Borrow：附件0是 immutable Control path Buffer，附件1是本次被调用的 exact Namespace view。两 Borrow 均沿同一 Request `BorrowScope`、attempt E；path grant 为 READ/budget0/depth0，Namespace grant 为 NONE/budget0/depth0。Kernel 只在此 typed proof 下允许两个 Borrow；旧 generic NoBulk gate 仍拒绝任意多 Borrow。

`DescribeBinding` 以 received call slot/generation 选择本次 scope；授权必须由 Kernel 从真实 pending Invocation、精确 Borrowed Namespace 与当前 provider/Endpoint、epoch 和 attempt E 反查，payload selector 不得作为权威。Read success Reply 需重核真实 Pending、仍存活的 exact Namespace BorrowScope、current revision/provider 和同一个 attempt E。response Buffer 必须实际为 immutable Control、READ/budget0/depth0、same E，且长度精确等于 accepted count 且不大于 requested count。

业务 status 与 transport status 分域。业务 status 为 `Ok=0`、`NotVisible=1`、`InvalidRequest=2`、`Unavailable=3`，由 Invocation result 的业务状态字段表达。成功 inline `[accepted_count,eof]`，非空恰有一个 Buffer Move，zero-length EOF 不带附件并返回 `[0,1]`；其它零长度成功无效。业务错误无附件、inline 全零。Kernel transport failure 保留原语义，不能伪装成业务成功。

结果 Snapshot 与 Reply descriptor Snapshot 必须使用收到的 attempt E，不读取 Clock 来延长。known success Move 后不 Close 已消费的 source result；known unconsumed result 只按明确 Kernel 结果 Close。Reply success 的 terminal 已原子释放请求 BorrowScope/准确 Borrow；client 再 Close result descriptor、path Borrow、Namespace Borrow 与 Reply 按原 invocation close contract。对 Unknown 保持同一 call、稳定 VA、bytes 与仍 Owned capabilities，不 Receive、Snapshot、Reply 或重复 TakeResult；expiry 本身不证明消费或 Close。准确的协议顺序见 Namespace Interface v1.1。

## 版本与验收状态

本文件是规范候选，编码、formal route、PM caller、factory、对象回收和真实 Native 启动均为**实现候选/待验证**。任何旧测试/历史 PASS 都不能代替 Native25.1 的新验证，也不能据此关闭 F2、2.1、第7/8、M1 或整代生命周期事项。
