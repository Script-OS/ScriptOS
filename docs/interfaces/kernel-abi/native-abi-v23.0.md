# ScriptOS Native kernel ABI v23.0

本版为 sealed/current PM 接入 `Process::ObserveReclaim` 和 `Process::ProgressReclaim`，与实际 SDK、PM client 和 formal dispatcher 一起硬切。`KernelABIRevision=23`，ELF、manifest、descriptor 和 trap 只接受 exact23，不保留旧 major decoder。未变条款继承 [v22.0](native-abi-v22.0.md)。

Native ABI ID v2、Startup2、Requirement v4 framing/domain、SystemMemory6、MemoryControl8、MM Entry5 及独立 C3 合同保持。Requirement 全文中的 `kernel-abi=23` 产生新的完整 digest。ProcessSelf v2 的 known rights 仍为 `0x3`；`CoordinateReclaim=0x4` 是单独的 canonical PM facet，不进入 ProcessSelf 或初始 handle 的 ReadyContract。

## 请求

复用 `KernelCall::CapInvoke` 和原 `CapInvokeControl`，target 必须是当前 PM 原表中的 exact Process capability：

| 操作 | OperationId | inline count | inline words |
| --- | --- | --- | --- |
| ObserveReclaim | 3 | 0 | `[0, 0]` |
| ProgressReclaim | 4 | 2 | `[exit_nonzero, expected_sequence]` |

两者均为 Blocking、attachment count0、descriptor INVALID，未使用字必须0。deadline 的 epoch 是非零 u32；它只限制本次 syscall 尝试，不刷新 target、LA 或 grant 时限。expected sequence 是完整 u64，`u64::MAX` 是合法 wire 输入。

校验顺序为 canonical shape、实际 sealed/current PM 与完整 Process/Thread/frame/stack/SATP、原 canonical CoordinateReclaim facet、attempt clock/deadline，最后才读取 exact target/workspace/原物理 owner。拒绝不授予目标回收或结果闭合权。实际 PM terminal-only gate 返回 `ProcessExiting`，不把它解释为目标已退出。

## 三字结果

Success 的三个 result words 为 `[packed, exit_or_zero, completed_step_sequence]`。它是原事实的无权观察，不是 CompletionRecord 或资源释放 proof。

packed bits0..7 是明确 wire phase：Prepared1、Live2、StartFailed3、ExitPending4、Reclaiming5、Completed6。bits8..11 是 pending mask：IPC1、Device2、AddressSpace4、initial backing8。bits12..13 是本次 blocker：None0、Pending1、Unsupported2；值3与 bits14..63 保留且必须0。

| phase | canonical 形状 |
| --- | --- |
| Prepared / Live / StartFailed | exit、sequence、pending、blocker 全0 |
| ExitPending / Reclaiming | exit 非0，AddressSpace pending 必须存在；backing pending 蕴含 AddressSpace pending；sequence 可0 |
| Completed | exit 与 sequence 非0，pending 与 blocker 全0 |

Observe 的 blocker 必须为 None。Progress 的 Pending/Unsupported 只描述仍存在的原责任，不释放 journal。SDK 拒绝未知 phase、保留位、非规范成功/错误 payload，以及 Progress 的错误 exit、低于 expected 的 sequence 或非 Term/Completed phase。

Progress 先检查 exact exit，再检查 future sequence。无 Term 返回 WrongState；错误 exit 返回 AlreadyCompleted；expected 大于当前值返回 InvalidDescriptor；expected 小于当前值只观察，不产生新效果。matching Completed 只读，不要求 counter headroom。原 tombstone 保留完整旧 Completion 和最终 sequence，ACK/同槽新 occupant 不改变这对旧身份；直到下一份 Completion 覆盖这份有界历史，才按原 Core stale 规则拒绝旧 pair。

## active cohort 与物理屏障

目标必须是同 workspace 的真实普通非 Root SYSTEM 进程，具有原 AS-owned initial Output/Private lease。PM current 保持存活，目标 AS 必须不在执行。历史 Completed 只验证原完整 closure，不重建已退休 lease。

pending 来自真实 owner 与原 requires/closure 的联合观察。检查原 Invocation live rows 的 current_sender，保守排除仍作为 caller 的 Pending 和 retained Terminal；检查 bulk owner/provider 的全部 retained binding 及 runtime layout。provider 的 Endpoint/Invocation 与 sticky requires_ipc 必须一致；不能用 flag=false 推断没有 IPC。Device 的 window/pin/attachment/revoke owner 与 typed closure 共同形成屏障。未支持或矛盾责任在首效果前以 Unsupported 和对应 pending domain 返回。

当前支持原 nonbulk provider IPC、active D130 detach、原 initial Output/Private backing 和最终 typed D90 release。未完成的 Device 责任不进入 active Device driver。新 provider publication、caller/owner-client/bulk admission、完整 DeathJournal/ACK/Assembler persistent consume 仍是独立未完责任。

IPC 先逐个终结 Invocation 并在同一 gate 发布真实 WaitCore/FormalReady wakes，最后消费原 FIFO/IPC closure。Device typed closure 也必须先接受。之后才能拆除目标 PTE；真实 Release 后按原 D130 cursor 闭合每页，所有页闭合后才 ACK backing，所有 backing 退休后才最终 release。未知 PTE/fence/teardown 结果保持原 fail-stop/Closing/Revoked 边界，不变成普通 retry 或成功 proof。

## 已确认回收单元

sequence 存在原 ExitRecord，最终与 Completion 在同一提交点移入原 SlotTombstone metadata，不扩展 CompletionRecord 的 wire 或1280B布局。

| 已确认单位 | 增量 |
| --- | --- |
| 一条原 Invocation 实际 terminal | 1 |
| 最终原 FIFO/IPC closure 被 Life 接受 | 1 |
| 原 Device 最终 typed closure 被 Life 接受 | 1 |
| 原 D130 或 unpublished typed detach，并绑定同 gate MC witness | 1 |
| 一个 Output/Private owner 首次 Closing | 1 |
| Output 实际 unattached RP Live→CacheBacked | 1 |
| 一个 Output HS known custody transition，包括原 Prepare absence | 1 |
| absence 后独立取消原 CacheReserved reservation | 1 |
| 一个 Private HS receipt 的原 phase commit | 1 |
| 原 D130 cursor 的一个 typed page account/scrub | 1 |
| 一个原 backing owner 的 local retirement | 1 |
| 最终 typed release/Completion 提交 | 1 |

每个单位在首效果前检查 checked-add headroom，在同一 gate 的不可失败尾提交增量。duplicate/no-op、unknown exchange、旧 expected replay 不增加。已确认的 infallible tail 不因外层稍后报错漏计。旧 ordinary idle 驱动复用相同单位与提交点，并保留全局 inactive gate；active PM 使用精确目标入口。没有 ExitRecord 的 pure creator 取消不创造 exit 或 counter。Root-only runtime-layout/Source-import 清理不属于本普通 PM 观察承诺。

sequence 不是每个底层 mutation、HS 请求、wake 或 PTE 的版本。尤其 Device 的 Stop/wake/Begin/quiesce/unmap/unpin prefix 在最终 typed closure 前仍为 pending；即使 sequence 未变，也不能推断它们没有效果。

## PM 调度与未知结果

PM 复用原32项 raw+epoch cache 和一个 physical discovery cursor。一个 reclaim client 保存 selected target 与 exact pending TrapCall：先 Observe，遇到 Term 则保存真实 exit/sequence，在下一 turn 尝试 Progress。已知结果的业务轮次只推进一个 reclaim 调用，一个 Progress 最多确认一个支持单位；规范结果保存后才轮转。unknown 期间尚未返回外层业务循环，只允许 Yield 后精确重试，并阻止其他业务操作。

持续返回 canonical 结果时，一个目标最多占 Observe+Progress 两次机会，覆盖当时32个目标至多需要64次 reclaim syscall机会。这不是 wall-clock 完成时限，不覆盖未知结果、外部阻塞或新 admission。

unknown/noncanonical Native 结果保留 exact call，不 fresh Clock/Discover/Receive/Acquire/Close/ACK/其他 Progress，只允许 Yield 和 exact retry。canonical attempt timeout/epoch mismatch 仅允许刷新同 target/exit/expected 的 deadline，不证明此前尝试 absent。Kernel 已知 Pending/Unsupported 可轮转，原 journal 仍归 Kernel 保留。

原未知 Start/Discover 优先；已知 StartPending 且 pending_call=None 时可与 reclaim 交替，fresh Discover 仍等待原 request boundary。Endpoint 与已知 ordinary StartPermit Wait 使用本地 `1_000_000` BootMonotonic ticks poll预算，不定义 Hz/ms，也不修改原 `PM_BOOT_REQUEST_WINDOW_TICKS`、Commit/Reply 授权或 ProcessWait 权利。

新 Native23 明确允许收到实际 PM terminal-only 的 canonical ProcessExiting 后请求 PM 自己的 ProcessExitDeclare，包括此前曾有 unknown 的情况；它不 ACK/Close 目标，不解释为 absence。旧 StartPending Unhealthy 收尾与完整 DeathJournal 协议未由本片完成。DeathJournal 满时所需 Unhealthy、no-ACK backpressure 继续保留为未完验收。

## 验证层级

SDK 和 PM binary full tests 验证真实 constructor、decoder、client 和调度边界。Source Runtime 连续测试由测试编排调用相同 formal dispatcher，原 Boot/Source parser、Life/IPC/VM/RP/MC/typed backing/finalizer 均保留；有限 Host clock、semantic/WS RPC 输入与硬件 SATP callback 明确是测试输入。实际 PM Native 通过原 producer、linked roots/depth/成本验证发射调用链。

这些层级不拼接声称 PM binary 与 Kernel 同 Runtime 动态联跑，也不证明真实 Guest/HS/PLIC/DMA 或完整 M1。CompletionPendingAck 不自动产生 DeathJournal、ACK、Assembler persistent consume 或 typed Close。
