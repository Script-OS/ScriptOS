# ScriptOS Native kernel ABI v22.0

本版为 sealed/current PM 登记逐物理槽 `PmDiscoverReclaimTarget`，与真实 SDK/PM
consumer 一起硬切。`KernelABIRevision=22`，ELF/manifest/descriptor/trap exact22；
没有旧 major decoder。未变条款继承 [v21.0](native-abi-v21.0.md)，包括 ordinary
Permit 的 Acquire-before-Commit、原 witness 重放、Coordinate-only grant 与本地 Close。
Native ABI v2、Startup2、Requirement v4 framing/domain、SystemMemory6/MemoryControl8、
MM Entry5及旧 C3 独立合同保持；Requirement 正文 `kernel-abi=22` 产生新完整 digest。
所有原容量、descriptor 上限、预算和拒绝门保持。

## 请求与授权

复用 `KernelCall::CurrentExecution`，suboperation6 `PmDiscoverReclaimTarget`。
请求 a0..a6 为 `[6, cursor_u32, deadline_ticks, clock_epoch_u32_nonzero, 0, 0, 0]`。
只同步尝试一个原物理 ProcessSlot；没有 descriptor/attachment，不等待回收完成。
deadline 是 syscall-attempt 时限，不是 target/LA 授权刷新。MAX或超出实际槽数的 cursor
在原 Core 返回 canonical outer拒绝；不得当作扫描结束。

authority 来自原 boot handoff 封存的本代本地 PM、当前 ledger、完整 execution
Process/Thread/frame/stack/SATP，以及原角色/source/EntryContract。请求不携带 PID、
PM 身份或 workspace 声明，不增加 control 对象、owner 表或泛 ProcessSelf 权利。
ProcessSelf v2/revision/operation-set、known mask0x3保持，CoordinateReclaim0x4仍独立。
generic lifecycle CurrentExecution 明确拒绝此操作；其它 Root/ordinary/current 漂移
不能转入 PM 路由。

必须是 Active 健康代；Unhealthy 不允许 fresh 或 cached Discover。原 terminal-only
prefilter拒绝本操作，只开放原终止路径。授权/actual current校验在 Clock 和 effect 前，
attempt epoch/deadline 在 grant 前拒绝。随后复用原 Runtime：双向核实际 Root membership
与 subject；Root只在原 ledger exact Term 相等时 skip；本次普通目标只接受原
`ExecutionSubject::System`，并核完整 WorkspaceGeneration。User/F1F2 普通应用路径未由
本片接线。
Term沿原 retained MM/MC AS-owned lease，unACK Completion沿原 kernel closure/tombstone，
不重新要求已合法退休的 AS/MC owner。原 Core完整重投影后才查 canonical非borrow Coord
缓存/容量/issue，普通 Process observer 不充当缓存。已有缓存也不能越过授权或物理身份。

## 无损结果

成功 a0..a3：`[Success, packed_next_and_outcome, target_process_raw, lifecycle_epoch]`。
`packed = (next_code << 2) | tag`；next_code0表示原 Kernel end，否则为 next_u32+1。
实际 ProductionRuntime 物理槽上界在编译期保证可由 u32 表示，不能在 grant effect 后因
编码 next 失败而丢结果。

| tag | 含义 | 后两 words |
| --- | --- | --- |
| 0 | 合法空槽或原 Root skip | 全零 |
| 1 | 原表 canonical Coord grant/cache | 规范 Process raw、原非零 lifecycle epoch |
| 2 | 仅原 inner HandleTableFull，本次 grant 无效果 | 全零 |

tag3、next_code大于u32::MAX+1、非规范 raw/epoch或不符合tag的payload全部拒绝。Some(next)
必须是本 exact请求 cursor的checked+1；SDK/PM不得接受回退、原槽或跳号。None只是原
Kernel end观察，不能被用于推断容量、伪造 target或吞掉OOB。

这三个结果保留原 Runtime 的 nested Result：outer拒绝不携带next、不授权前移；inner
合法空/Rootskip、target、known-full才携带原checked next。tag2是成功解码的inner结果，
不等于 outer `Kernel(HandleTableFull)`；外层错误仍要求零payload。不能把权限/物理漂移
或非规范失败也编码成可前移的known-full。重复未知调用沿原表 exact target缓存去重，
不建立持久 Kernel scan cursor或重新授予已关闭的 Permit witness。

## PM custody 与重试

PM只在原 ordinary请求边界、无未决 Start Pending时至多尝试一个槽。client保存一个
cursor和 exact TrapCall；这是重试观察，不是 owner/生命周期副本。unknown（包括未知
status、noncanonical failure/success）保 exact call/cursor，不能让Receive、Acquire、
Close、Progress、ACK或新Clock越过；仅Yield可介入。canonical attempt deadline/epoch
失败只清本次call、在同cursor换新attempt，不证明早前unknown无效果。

规范target必须先存入原32项长期raw/epoch cache并exact去重，再前移checked next和结束
pending；same raw/different epoch或无空间保持unresolved、不覆盖旧目标。cache满且无
pending时在fresh Clock/grant前背压；已有unknown必须先精确重试，即使cache此时满。
empty/inner-knownfull可按checked next前移；end在后续请求边界重新从0扫描。原Receive/
EndpointWait的level/sequence/deadline合同保持。这不代签健康PM的主动回收或公平progress。

只有新Discover exact调用得到规范 `Kernel(ProcessExiting)` 时，PM可沿原
ProcessExitDeclare请求自身终止，包括此前结果unknown。原terminal-only prefilter的
这一明确拒绝不证明旧grant absent；可能已取得的Coord仍在原Kernel PM表，直到原PM
D90处理。不得为此ACK、Close、回收target或伪造typed failure。NonCanonicalFailure、
泛拒绝、旧OrdinaryStartPending不适用这个例外；fresh deadline Clock仍沿原PM失败策略，
其状态不能冒作Discover outcome。

该terminal request与真实nonActive gate须分别验证，不等同于已执行PM D90/整代物理尾。
旧Unhealthy+ordinaryPending收口仍归原完整生命周期任务。完整DeathJournal先收→exact
ACK、Assembler持久consume后回收日志、typed target Close/槽回收、健康代ProgressReclaim、
生产transport/Device和Guest/M1继续按OpenSpec独立验收；本版不预登记这些operation。
