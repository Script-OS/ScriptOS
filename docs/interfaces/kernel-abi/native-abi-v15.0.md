# ScriptOS Native kernel ABI v15.0

`KernelABIRevision=15`。ELF requirement、装配、StartPrepare/Commit 和 trap dispatch
必须 exact 15；不解码旧 major，不协商或回退。其余 wire 条款继承
[v14.0](native-abi-v14.0.md)。继承格式不允许运行 ABI14 executable。
Received Envelope、FaultEnvelope、AuditRecord 和 EntryContractId 的独立布局不变。

## SYSTEM issuer 与 exact child

机器以 exact InitialHandlePlan digest/index 独立批准 SYSTEM Assembler 的 owner、
workspace/generation、ABI/class、deadline window 和 child/draft/staged ceilings。
BootHandleSource `12=SystemLaunchIssuer` 在 typed M1 SYSTEM 初始表 slot5 交付
LaunchAuthority；rights=1、operation_budget=1、delegation_depth=0。
SYSTEM Assembler 表为6项，NORMAL为5项。StartupData 的 selector 不授予 factory；
EntryContractId 仍为原16-byte标识，实际数量由 signed plan、machine profile、Manifest
和唯一 local table 共同绑定。

LaunchAuthority op2 `NarrowSystem` 用 Blocking CapInvoke；inline_count=0、
attachment_count=0、a3=a4=a5=a7=0，a6 为当前表的 immutable Buffer descriptor。
descriptor 只准 flags=0、context=0、word_count=6、attachment_count=0；32-byte header
后紧接六个 u64 little-endian words，总长80 bytes，word_offset=32、attachment_offset=0：

| word | 字段 | 约束 |
| --- | --- | --- |
| 0 | AssemblyRevision | 非零 |
| 1 | PackageInstance | 非零 |
| 2 | absolute deadline ticks | 非零，不超过 issuer；当前时间严格早于此值 |
| 3 | ClockEpoch | 非零 exact u32，与原 Clock/issuer 相同 |
| 4 | draft ceiling | 非零 exact u32，不超过 issuer |
| 5 | staged ceiling | exact u32，允许零，不超过 issuer |

DELEGATED、OWN_GUARD、attachments、额外 words 或非 canonical offsets 均拒绝。
内核从当前 execution、实际 local table 和 grant/revocation 重查 owner；workspace、
ABI 和 execution class 只取已密封 issuer。调用不能生成 User 或 BootRoot authority。
成功回复为 `[Success, caller-local ChildLaunchAuthorityHandle, 0, 0]`；错误为
`[KernelStatus, 0, 0, 0]`，不留下 child、table entry 或 aggregate debit。
child 只收窄 exact SYSTEM 名字；生产装配器与 immutable Assembly 的关联仍是后续准入门。

Close issuer 进入 closing，阻止新 child/Prepare，保留存量 child 和 permit debit；
child Close 要求无 Prepared permit 且 staged=0。Close stale 本地 observation 只删除
该表项，不影响复用的 authority 槽。MetaDuplicate/Restrict、Borrow/Delegate 拒绝这类线性 LA；
Move 的机械预检保留原线性唯一性；当前 Native attachment 的原 object/Clock gate
仍拒绝 LA 转交，本项未交付跨进程可用的 LA。内部已转交 observation 的接收者可
本地 Close，但不能替代原 owner 签发 child。
owner D90 清原 BootRoot 的 issuer 关联，但不提前退款或回收存量 parent；target 的原
terminal 路径结算后才退代。整代容量核 root+issuer+同时 child，仍使用原11槽 LA 表；
child ceiling 不是父 outstanding draft 的预付额度。
