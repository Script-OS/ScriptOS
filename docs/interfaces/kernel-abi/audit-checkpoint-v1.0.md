# AuditStream closed-prefix checkpoint v1.0

> D136/D139, C5 A1. AuditStream interface revision 2 was introduced in Native ABI v11.1;
> current [Native ABI v13.0](native-abi-v13.0.md) inherits this wire.
> The [v9.1 AuditStream v1](native-abi-v9.1.md#auditstream-v1d131) remains a historical contract;
> this revision is a hard cut for a newly built machine generation. The 656-byte
> [Invocation audit record v2.1](audit-record-v2.1.md) uses record_revision=2 independently
> of this checkpoint interface revision.

The sole local Audit root retains the non-transferable `AuditStream` handle (tag 33), its exact
StartFact, initial handle table, generation and `Drain | Wait` rights. InterfaceId remains
`[0x534f_5341_5544_4954, 1]`; InterfaceRevision is **2** and OperationSetId is
`0x534f_5341_5544_0002`. The existing Drain=1 and WaitOne Readable behavior is unchanged.
The following operations use the same `Drain` right. No receipt handle, second wait source,
kernel batch digest, or ordinary Invocation is created.

| OperationId | Input `a4,a5` | Success `a1,a2,a3` |
|---|---|---|
| ReadProgress=2 | exact BootGenerationId, 0 | closed cut, counts, in-flight cut or 0 |
| SealPrefix=3 | exact BootGenerationId, nonzero cut | sealed cut, counts, sealed cut |
| AcknowledgePrefix=4 | exact BootGenerationId, nonzero cut | acknowledged cut, counts, 0 |

All three use `a7=CapInvoke`, `a0=AuditStream`, `a1=CapInvokeControl(operation, Blocking,
inline=1 for ReadProgress or 2 otherwise, attachments=0)`, `a2=a3=a6=0`. There is no deadline
or descriptor. `a2` on success packs delivered count in bits 0..31 and withdrawn count in
bits 32..63. Both are bounded by the installed window. All failures return the original
`KernelStatus` in `a0` and zero in `a1..a3`; malformed shape returns `InvalidDescriptor`,
unknown operation `UnsupportedOperation`. The kernel also checks the exact current Audit root,
live grant, unique handle, Active generation, retained boot activation binding and current
StartFact before it observes or changes the window. The original initial table snapshot remains
part of that immutable binding; unrelated runtime handle changes do not rehash the whole table
as an initial publication. A generation mismatch returns `StaleHandle`.

The kernel assigns a monotonically increasing local sequence at Invocation creation. Each
unacknowledged sequence occupies one position in the bounded window: `Pending`,
`TerminalUndelivered`, `Delivered`, or `Withdrawn`. An unpublished creation abort changes
`Pending` to `Withdrawn`; it does not invent a Terminal record. A Terminal becomes `Delivered`
only after the original Drain completes its full copyout and consumes that exact source.
Drain transfers record bytes to Audit but does not refund window capacity. The window retains
only the closure fact, not a second record copy.

`ReadProgress` scans from the last acknowledged cut in creation order. It stops at the first
Pending or TerminalUndelivered position; later delivered records cannot skip that hole. The
returned counts describe the newly closed prefix after the acknowledged cut. `SealPrefix`
fixes a nonempty cut at or before that closed boundary, with exact delivered and withdrawn
counts. One seal may be in flight. The same cut is an idempotent replay; another cut is denied
until the first is acknowledged. Future, zero and already acknowledged cuts are rejected.

Audit must publish the matching immutable batch and durable Head using its own raw domain
before calling `AcknowledgePrefix`. The kernel trusts only the uniquely authorized Audit owner
for that assertion; it does not parse raw storage or infer durability from Drain. Ack accepts
only the exact in-flight cut, clears its positions and returns that capacity. Repeating the
most recently acknowledged cut returns the same result without another refund. Wrong cut,
wrong generation, or a second in-flight seal cannot release a later ring occupant. Event
sequence and handle generation never wrap; exhaustion fails closed.

The installed capacity is bounded by the machine's Audit spool reservation, currently at most
2048 records. This A1 maximum is a memory bound, not a claim that sustained writes, raw
storage, high-water admission, or restart recovery work. A2 owns durable batch/Head and actual
ack consumption; A3 fixes the measured window, maintenance reserve and backpressure policy.
Until then, the existing cumulative exhaustion behavior remains a safe finite-generation stop.


## Native ABI34：首次启动 consumer

当前 [Native ABI v34.0](native-abi-v34.0.md) 硬切为 AuditStream revision3、operation-set `0x534f534155440003`。原四个操作及闭合前缀/持久 Ack 语义不变。ReadBootCheckpoint=5 使用与 ReadProgress 相同的请求形状和 Drain right，返回 `[fixed_boot_cut_or_zero, current_acknowledged_cut, current_services_ready_0_or_1]`，不可按 Prefix counts 解码。

两侧原 Assembler 在必需节点真实 Ready、触发 ReportNodeReady 的 Reply 已终结后，使用 exact ProcessSelf BootCheckpoint11 固定一次 cut；Kernel 不创建另一个 Invocation。Audit 的同一 durable loop 在闭合前缀抵达此 cut 时提交短批，后续维护调用不移动 cut。早期 Pending 保持未完成，状态查询不产生假的 seal。当前两侧原配对观察及 Terminal 的门消费者以 v34.0 的 exact KernelInstance/current ack 合同为准。
