# ScriptOS Native kernel ABI v21.0

本版登记普通 PM 从原 StartPermit 取得 target Process capability，以及该本地观察的 Close。
`KernelABIRevision=21`，ELF/manifest/descriptor/StartPrepare/Commit/trap 要求 exact21，
不保留旧 major decoder。未变条款继承 [v20.0](native-abi-v20.0.md)。Native ABI ID v2、
Startup2、Requirement v4 framing/domain、MM Entry5、C4 SystemMemory6/MemoryControl8
及 C3 冻结 SystemMemory1/MemoryControl3 不变；Requirement 正文改为 `kernel-abi=21`，
因此完整正文 digest 更新。所有原容量、资源门和 descriptor 上限不扩大。

## AcquireTargetProcess

`StartPermit` operation4，Blocking、inline0、attachment0、descriptor=0，有限非零 epoch
的 syscall-attempt deadline。成功寄存器 `[Success, target_process_raw, lifecycle_epoch, 0]`：
raw 为 PM 当前表的 Process capability，epoch 为原 permit 的非零 LifecycleEpoch。
SDK 严格检查 Process 编码、非零 epoch 和保留零；该观测不构造 kernel proof。

授予链为原 boot handoff 中 kernel 封存的本代 PM 身份/工作区、机器批准的本地
Assembler→PM ordinary permit custody，以及该 permit 原 target/AS-owned lease。
Runtime 必须验证实际 current PM 的 Process/Thread/frame/stack/SATP、原 ledger receipt
和 exact 本代 PM role/source，再解析 PM 原表中唯一 owned permit、原 retained owner。
不接受 raw PID、调用方声明的 PM 身份或普通 Root/System/User 旁路。通用 Life intrinsic
没有这些授权事实，明确拒绝 operation4。

Fresh 取得仅接受 ordinary Prepared、未 staging/pin 的 permit，原 target context 与
当前 PM 工作区逐字段一致。它不刷新 LA、不启动 target，也不提前确认死亡。PM 原表
没有空槽时，capability 与原 permit witness 均不发布。成功安装 capability 和记录
`{PM exact Process generation, PM-local raw}` witness 在同一不可失败 gate 中完成。
该 witness 只在原 PermitSlot 中保存，不增加 owner registry 或长期 target 表。

取得的 Process capability 仅含独立 `CoordinateReclaim=0x4`，不含 Snapshot/BootContext。
`PROCESS_KNOWN_RIGHTS=0x3` 仍只定义 ProcessSelf/boot initial-handle 的原权利，原 child
SelfStaged 仍仅可 Snapshot；不通过扩大 known mask 给其他 Root 或 ordinary observer
授予协调能力。目标协调 grant 的 deadline/budget/delegation/revocation 均为零：这是
与 exact target generation 绑定的机械观察，不是要对已回收 target arena 重查的 fresh
服务 grant。原 HandleTable 最终入口拒绝其 Restrict、Duplicate、Borrow、Move、Delegate
和 DelegateExact，包括 same-process attachment；不借用 StartPermit staging pin 语义。

## Unknown 与生命周期

原 witness 随 Prepared→Consumed/Aborted 原样保留，target finalization 不删除仍 open 的
permit observation。相同 PM 与 permit 的重复取得必须核 cached raw 在原 PM 表中仍指向
原 exact target、原 Coordinate-only grant，然后返回原 raw/epoch，不再分配或 retain。
它不能重新要求旧 LA、target Process/AS 或 MC lease 仍存在。显式 Close 或表槽 generation
变化后，旧重试零效果失败，不返回死 raw、不另铸一份观察。不同 PM 不可借旧 witness 领权。

外层 attempt deadline/epoch 拒绝发生在任何 effect 前；unknown 保留原 permit/call，
canonical no-effect 失败后的新 attempt 可刷新 deadline，仍由同一 permit witness 去重，
不刷新目标授权。Unhealthy 本代的仍可信 current PM 只可读回已有 cached observation，
不得 fresh 铸造目标 grant。PM 死亡后该用户态 route 不可使用。

`StartFailed` 覆盖指已成功取得后转 Aborted 的 cached 重放。一个从未取得 capability 的
terminal permit 不可 fresh claim。后继 PM consumer 必须 Acquire-before-Commit，并单独
处理 Receive 时已 terminal、取消或从未交付 PM 的失败目标；本片不声称这些死亡交付已完成。

## Close 与后继交付

`Process` + meta Close，Blocking/inline0/attachment0/descriptor0/zero deadline。
仅 actual trusted PM 可经正式 route 释放自己表内的 Coordinate-only observation。
Close 只摘除 exact local slot/generation，不查询 target arena/LA/MC，不改 target lifetime，
不发布 completion ACK。重复 Close 对原 raw 返回 canonical stale。原 permit 关闭或回收后，
已取得 target capability 仍独立有效；其 witness 不随 permit slot 新 generation 残留。

本版只分配上述取得与 Close 操作；不登记尚未交付的 completion read/ACK/ProgressReclaim
opcode。D130-K 的 full CompletionRecord→有界 DeathJournal→exact ACK 合同继续适用。
PM server 的长期 target ownership、日志与完整 production caller 尚未接入，不能取得后
随 Pending 丢失 raw，也不能以立即 Close 代签长期 PM 权限交付。实现/运行证据按
OpenSpec `c5-native-application-launch`；接口登记与有限 Host 证据不证明 Guest 或 M1 完成。
