# ScriptOS Native kernel ABI v14.0

> Versioned normative specification。`KernelABIRevision=14`，ELF requirement、装配、
> StartPrepare/Commit 和 trap dispatch 必须 exact 14；不解码旧 major，不协商或回退。
> 未改写的 wire 条款继承 [v13.0](native-abi-v13.0.md)。格式继承不允许运行 ABI 13
> executable/descriptor。Received Envelope、FaultEnvelope、AuditRecord 的独立版本不变。

## 1. Own InvokeStart 的 query 准入约束

沿既有 `a6: BufferHandle` immutable invocation descriptor，32-byte header 的 flags
新增 `2=OWN_GUARD`。`0`、`1=DELEGATED`、`2=OWN_GUARD` 是全部合法值，不能组合。
flags=0 时 context 两个 u32 必须为零；其余两种模式的 context 组成 caller-local
exact-generation ReplyHandle。word/attachment count、canonical offsets、总长度及
Buffer snapshot 合同不变。零 word、零 attachment 的 OWN_GUARD descriptor 恰为
32 bytes，两个 offset 均为零。空的无 context descriptor 仍不合法。

OWN_GUARD 只准用于期待 Reply 的 InvokeStart。内核沿当前 caller HandleTable 解析
Reply USE grant，核 grant/revocation、exact Reply generation、Available/nonconsumed、
原 Invocation Pending、已 Receive 的 dispatched audit 及原 provider 的完整 sealed
execution identity。新调用的 caller 必须是该 provider，deadline 必须同 epoch 且不
超过原 query end。该 Reply 不能同时作为 attachment 或以另一 handle alias 转移。
错误身份/权限拒绝为 OperationDenied，terminal 原 Invocation 拒绝为 AlreadyCompleted；
stale handle、错 epoch 和原 grant 错误沿既有 KernelStatus。拒绝不产生新的 Start effect。

此约束不构成 delegation：新调用仍为 Own，origin/current sender、charge owner、预算、
depth=0 和 audit trace 均沿它自己的原调用。Received Envelope 的 delegated=false；
不消费 query Reply，不保留父预算、不增加 ancestry，也不创建新的 authority object。
immutable descriptor 与实际消费的 Reply grant 纳入原 invocation grant digest。

prepare 与最终 visibility commit 门都核同一 guard；最终核对与 FIFO、attachment、
audit/handle publication 沿原 IPC/runtime mutation lease 原子排序。取消先提交则原
unpublished token abort，恢复原 charge/wait/attachment custody，不能入队；Start先提交
则取消不撤销已经产生的 MM 效果。禁止单次 liveness probe 后无约束地另发 Start。

正式路由在可返回错误并 abort 的最终准入门读取一次原 machine clock，核同 epoch 且
sample严格早于新调用deadline（该deadline不超过query end）。通过后该sample写入原
prepared token的now字段；不可失败commit复核同一sample及实时authority，不再刷新
clock。过期即使query仍Pending也不能通过。时间判定点为该最终准入sample，不声称
最后一条publication指令发生时硬件clock尚未推进。

## 2. SYSTEM MM 与 Native heap

MM anonymous Reserve/Commit/Decommit/Release 仍是 Own，business inline/descriptor
words 不变。Reserve/Release 可用上述32-byte空 business descriptor；Commit/Decommit
仍是48 bytes和两个 exact range words。MM business decoder看不到 context，仍拒绝
delegated。Ready后 query 在原唯一 AnonymousMemory stream 同时绑定收到的 Reply和
absolute end，整个验证与临时对象 Drop 共用绑定；idle 才能清除或替换。Ready前无
query 的 bootstrap 不携带 guard。固定 deadline/epoch/reap grace 合同保持。

取消后任何新业务 Start，包括 Drop 的 Decommit及原 unknown request 的再次 Start，
均必须经过同一 guard。已成功 Start 的原 Invocation 只沿原 identity 有限 reap/Close；
关闭 unknown Invocation 后同 request 的重试不能因 handle INVALID 当成从未执行。

本切片的 guard 拒绝沿既有 kernel-error/pending/quarantine/fatal 出口，不编码 MM
CapacityExceeded，不据此 abort 本地 backing change，也不承诺取消后 provider 可用。
此次 Start 无 effect 与整个原 request 从未有 effect 是不同事实；确定无 effect request
退休、descriptor Close、本地 cleanup及随后 provider 复用由独立1.2c验收。

## 3. 验收边界

1.2b 仅交付原子准入与原 Native 接线；必须分别验证取消在 prepare前、prepare与commit
之间、Start后，以及错 owner/generation/consumed/terminal/epoch/deadline和组合flags。
原 Own charge/预算、Reply不消费、无队列/附件/审计发布及 abort收束独立核验。
源码、host和RV64静态门不代表真实 guest query或完整取消生命周期完成。

## 4. Assembler BootRoot 的当前 provenance 输入

本条改写 v13.0 §3 的 assembler provisioning 长度。StartupData header revision
仍为 2，`kind=2` 尾区为 104-byte CatalogBinding、272-byte source selection、
完整 provenance-trust preimage。source selection 的字段与全零表示 preparation-only
的语义不变；两种 source 状态都必须携带当前信任输入。旧 376-byte 尾区拒绝。

trust preimage 与 Package provisioning 共用原格式：LE epoch:u64、count:u32、
reserved:u32=0，随后 count 个 64-byte key-id/public-key pair。epoch 非零，count
为 1..8，完整 roster 按 key-id 严格递增；解码可信 key 时核同一 provenance domain
派生的 key-id。尾区总长为 `376 + 16 + 64*count`，不得截断或隐含其余 policy keys。

Package 和 Assembler 的实际 RootImage/StartupData 均须逐字绑定独立机器 Manifest
的同一 epoch 与完整 roster。provider Observation、record 中的历史 policy、source
或 attestation signer 不选择当前信任输入。Assembler 在原 Package 范围读取完成并
核所有 content/provenance hash 后，以该独立 policy 验证全部 512-byte attestation
slots、exact manifest revision 和原严格 slot 字节顺序。整个检查沿原 absolute end、
epoch、调用总计数和窗口 custody；复用原 scratch，不另设读取预算或 allocator。

StartupData 及签名事实不产生 composition、参与者覆盖、Assembly、LaunchAuthority
或普通启动许可。这些来源继续由原批准和启动链认证。
