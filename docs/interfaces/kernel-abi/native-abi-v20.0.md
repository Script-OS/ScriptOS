# ScriptOS Native kernel ABI v20.0

本版登记 ordinary Prepared 交付、StartPermit 本地 PM 移交与 typed StartCommit。
运行验收按 OpenSpec `c5-native-application-launch`；接口登记不证明 Guest 或 M1 完成。

`KernelABIRevision=20`。ELF、manifest、装配、Invocation descriptor、StartPrepare/
Commit 与 trap gate 要求 exact20，不回退旧 major。未变条款继承
[v19.0](native-abi-v19.0.md)。原 Native ABI `SOS.RV64.ABI.v2`、Startup2、Requirement
v4 的 framing/domain 不变；Requirement 完整正文中的 `kernel-abi=20` 产生新的 digest。

| Domain | 当前值 | 身份与格式 |
|---|---|---|
| Native kernel ABI | 20 | 旧19及更早 major 拒绝 |
| C4 SystemMemory | revision6 / operation-set `0x534f534d50520006` | 原 interface ID `[0x534f534d4d50524f,1]`，原 operation14..16 |
| C4 MemoryControl | revision8 / operation-set `0x534f534d43540008` | 原 type20、interface ID `[0x534f534d454d4354,4]`、operation9、rights `0x1ff` |
| MM Boot Entry | `SOS.MM.BOOT.v5!!` | provisioning 格式未变 |

C3 SystemMemory1/MemoryControl3 独立冻结。Package catalog、descriptor15-word 上限、
Header232B、七阶段请求与原资源限额不随本次 semantic hardcut 扩大。

## Prepared 与 backing owner

SystemMemory Finalize 成功为 inline2 `[creator_key, Prepared]`，按序 Move 唯一
AddressSpace 与 immutable136B metadata Snapshot Buffer。Query/Cancel 不交付 AS。
metadata 保存同一 StartPrepare 的11 words、creator key、AS arena identity、seal/layout
generation；它不授予能力。caller-local RawHandle 与 AS arena selector 不可互转。

实际 Reply result publication 才将原 creator lease 从 MM-owned 转为 AS-owned；
provider Success、准备 token 或 copied observation 均不是移交。失败或未知结果保留
原 custody。首次真实移交后，MM cancel/death 不得关闭 AS-owned backing。StartPrepare
从 assembler 当前 capability 表消费唯一 AS，核原 LA/target/Entry/SP/TLS/seal。
拒绝不改变原 AS custody。未发布失败与 Live 退出共用原 D130 单游标、真实 Release/
ACK 和 D90 closure，完成后才退休 MC lease 与 completion；不另建回收 journal。

## StartPermit 的唯一观察者

普通 Prepared permit 仅允许机器批准的本地 assembler→PM Endpoint exact Move。
授权来自原 Invocation、当前表、原 LA/prepare identity、实际 AS-owned lease；
Boot coordinator permit、旁路 provider、复制 handle、重放或非规范 bounds 拒绝。
准备未发布失败恢复原 caller grant/generation；发布后持原 provider reservation，
Cancel、deadline、ProviderDead 收束同一次 transfer，不另造观察者或退款。

同一 PermitSlot 保存真实 WaitCore source；Prepared 发布 Eligible，真实 Commit 或
Kernel StartFailed 后发布 Terminal。Wait 只观察，不能从 Terminal 猜 Started/Failed。
原观察者 Close 在真实 terminal 后销毁 source；target finalize 与 observation Close
可任意先后，只有两事实齐备才回收 permit slot/预算。finalize 后由原 captured terminal
identity 识别结果，不依赖可重用 Process tombstone。cleanup 不重新授予过期 LA。

## PM typed Commit 与 Reply

PM 保留 exact permit、Reply 与当前请求。fresh Commit 沿原 Lifecycle core，在同 gate
预检并发布原 Fault views，然后发布 Process Live/Thread Ready；Consumed replay 返回
原 Started，不重复发布。原 LA terminal failure 先提交真实 StartFailed Term，再返回
typed TargetFailed 的原 epoch/status。外层 syscall attempt deadline/epoch 拒绝保持
raw failure，不能覆盖早前 unknown；刷新 attempt deadline 不刷新 LA/grant。

PM 仅在 typed Started/TargetFailed 已知后 Close permit。Commit、Close 或 Reply 的
unknown 均保留原 call 精确重试。Native Reply 的成功提交回执证明唯一 Reply 已消费：
provider result 成功成为终态时返回空 Success；其余已消费结果（含已终局 Invocation
的 losing Reply、恰在 Invocation deadline 由该提交选出的到期终态）统一 canonical
返回 `AlreadyCompleted`。原 Invocation 仍保存实际 transport 终态与原因。该规范化只在
真实 commit 回执之后发生；提交前的 grant/deadline/epoch 等拒绝原样返回、保留 Reply。
任意 StaleHandle、raw DeadlineExceeded、未知 status 或 noncanonical words 均不能代签
消费事实。PM 只将空 Success 与 canonical AlreadyCompleted 当作 Reply 已完成。

canonical Reply DeadlineExceeded/ClockEpochMismatch 表示本次未提交；其旧 grant 已不可
再用于回复。PM 转入原观察者 Close 阶段，实际释放该 caller-local Reply 后继续 Receive，
不伪造 provider result 或 Invocation terminal。Close 不取消原 Invocation，也不要求旧
caller 仍 Live。unknown Close 仍精确重试；只在这个已知不可再回复的机械 Close 阶段，
canonical StaleHandle 可确认原引用已不存在。Reply 阶段的 StaleHandle 保持 unknown。

动态 child 的运行身份与退出来自原 Lifecycle/AS owner，不属于 Boot root roster。
实现必须接通真实 scheduler/current/VU/trap/Exit 与原 D130；本文不能代替这些实施门。
