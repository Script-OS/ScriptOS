# Process Manager interface v3.0 — Completion durable consumption

状态：原 task174 的正常首 ordinary 持久消费子片已实现并完成有限验收，见[实施与证据](../../../openspec/changes/c5-native-application-launch/evidence/20261020-ordinary-completion-consume.md)。父 task174 的真实 profile 日志满、完整 Unhealthy 尾及 M1 继续开放。KernelABIRevision 保持25；本次只把既有 PM Endpoint 硬切为 InterfaceRevision=3、OperationSetId=0x534f535052530003。旧revision2不保留decoder。InterfaceId沿原[0x534f5350524f4353,1]，既有机器批准Assembler client、queue1、NoBulk、调用预算与权限保持。

## 权威与顺序

PM保留原32项target cache与完整1280B RAM DeathJournal，原完整接收→Kernel exact ACK顺序保持。PM不是持久writer；Assembler仍用现有domain4 RawStore client。Kernel ACK、Assembler durable consume确认是两个阶段。只有后者成功后，PM才能typed Close原本地Coord并归还对应journal/cache行。不得从Completion ObjectIdentity构造RawHandle。

所有请求为Own/Start、expects_reply、current_sender=origin、无delegation，沿机器批准的当前Assembler BootRoot身份。Runtime仍核原actual current/Active/role/entry/generation/workspace/provider tuple；retained终态cleanup沿原不可变provenance。Start operation1使用[Native26中的CoreInitialPlan revision2](../kernel-abi/native-abi-v26.0.md)：13word、216..456B descriptor，以及StartPermit、Namespace、至多六个typed extras的同批Move；Stage/Commit/rollback沿原Prepared target与同一Invocation custody完成。

## 新operation2 FetchCompletion

请求inline2=[sequence,offset]，descriptor words0、attachments0、descriptor=INVALID。offset只能0、480、960。sequence0只允许offset0并选择最旧未消费行；非零sequence只能选同一最旧行，缺失或变化不得改选新行。原ACK结果尚未确定时返回WouldBlock，不越过unknown。

成功result为provider_status0，inline2=[actual_sequence,actual_outcome_word]。空队列唯一编码[0,0]且无attachment。Ready必须非零sequence及唯一immutable Control Buffer Move，长度精确为offset0/480/960对应的480/480/320字节；尾attachment为INVALID。response descriptor固定72B：header32、word_count0、attachment1、attachments_offset32，唯一Buffer Move要求READ/budget0/depth0和本Invocation的原deadline E。Snapshot/BufferRead原480B上限不增。

actual_outcome_word=0表示Acknowledged；(u64(new_generation)<<32)|1表示HistoryReplaced。低32仅允许0或1，ACKed必须整word0，HistoryReplaced高32非零且不超过RawHandle generation mask。三块seq与整个word必须相同；完整body齐备后，再用原ProcessCompletionAckOutcome::from_result_words检查new_generation严格大于body process generation，原generation=MAX不能HistoryReplaced。Assembler不能从Completion body推断或重命名ACK outcome。

各块Snapshot必须被完整读取并known typed Close，Invocation/descriptor按原custody闭合后才转下一块。已读prefix留在同一caller-owned1280区间。规范attempt过期只在原handle已知关闭/无未决效果后重取同seq/offset，不能刷新现Buffer的grant E或重选oldest。全文未齐、decode失败或outcome不一致，不得写RawStore或发确认。

## 新operation3 ConfirmCompletion

inline2=[sequence,outcome_word]，sequence非零。descriptor固定64B：header32、4个u64 little-endian words承载完整1280B body的BLAKE3 digest，无attachments/context。PM比较原seq、完整outcome及全文digest，digest零值不作为缺省标记。身份/形状/迟到或不匹配在effect前拒绝。原row及其唯一PM-local target不能由请求提供或替换。

PM只关闭该row保留的原Coord。未知Close保原exact call/row/target，不先清行或接后继请求；只有该typed Close已知成功，才清原cache/row marker。body bank在新accept marker前不可读，原容量不变。先发布一份有界last-consume receipt，再Reply确认同seq/outcome；同一未决确认重放必须匹配原digest，迟到旧确认不得作用于复用后的行。HistoryReplaced本身不Close；其完整旧事实被独立持久消费确认后，typed Close仅摘原local observation，不查询或影响新的target incarnation，不补发Kernel ACK。

Fetch/Confirm成功外的规范provider错误使用KernelStatus数值的InvalidDescriptor、OperationDenied、StalePermit、WouldBlock或ResourceExhausted；inline全零且无attachment，不能当空队列。transport/delivery错误与provider错误分开解码。Confirm成功provider_status0、inline=[sequence,outcome_word]、无attachment；其它成功形状拒绝。

## operation4 StopOrdinary

同一已批准的本地 Assembler 以 Own/Start、非委托请求 `inline2=[launcher_epoch,child_lifecycle_epoch]`，两者均非零，descriptor words0、attachments0。两个 epoch 只用于定位：PM 从原32项 cache 取出与 `BoundToLauncher(launcher_epoch)` 精确匹配的 child，并用原本地 Process coordinator 发起 Kernel `Process::Stop(child_lifecycle_epoch)`。请求不得携带或代替 coordinator；AssemblyManaged seed 不可经此入口停止。Assembler 在接收 loader 的 scoped Stop 请求时仍须核验该 loader 当前 Namespace binding 和原 launch 节点/epoch。

成功 provider_status0、inline2=[D90_exit,child_lifecycle_epoch]、无attachment。D90 已发布且终止事实为 Killed/AuthorizedController；它不是 CompletionRecord 已回收或已持久消费的证明。失败使用规范 KernelStatus provider_status、零 inline 和无 attachment。同一 exact Stop 的 Kernel replay 只可接受相同终止事实。PM 持续由原 reclaim journal 读取、ACK，并经 operation2/3 交给 Assembler 持久消费，之后才 typed Close 原 coordinator。

PM 在原 reclaim journal 记录 launcher 死亡后，使用已保存的 `BoundToLauncher` 关系逐个对其未终结 child 执行相同 Stop。父行的 durable Confirm 在子项已知发出 Stop 或已有子项 death row 前返回 WouldBlock，避免过早释放唯一父子绑定。Stop 未知结果保留同一原 coordinator、调用和 Reply；规范 deadline/clock 失配仅允许新 attempt。固定 seed 与未绑定普通服务不受此级联影响。

## 持久CompletionHistory v1

使用现有RawStore object hash/claim、ObjectPut、per-object retention Ref与独立业务Head CAS。不是PreparationRecord或NativeAssemblyRecord，不改它们的Head/格式。Head key=BLAKE3("ScriptOS Completion History Head v1\0")；retention key=BLAKE3("ScriptOS Completion History Retention v1\0" || object_id)。旧对象的encoded prev链接不是RawStore存活引用。

|offset|bytes|field|
|---:|---:|---|
|0|8|SOSCMPH1|
|8|4|revision=1|
|12|4|header_bytes=112|
|16|32|expected store_id|
|48|32|previous Head object_id，None全零|
|80|8|previous Head ref_sequence，None=0|
|88|8|当前authenticated boot_generation标签，非零|
|96|8|原PM journal_sequence，非零|
|104|8|完整actual_outcome_word|
|112|1280|原canonical CompletionRecord v1|

总1392B。prev必须完整None或原RawStore合法非零ID/seq pair，不能半零或MAX序号。读Head时另按实际session/Ref observation验证anchor范围、完整ObjectId和payload/format/store绑定。body仍用原CompletionRecord decoder，不丢任何附件/closure字段。HistoryReplaced按body generation校验。

同一live Assembler只持一份未决同步事务栈（或等价有界cursor），逐阶段保ObjectPut完整intent(store/domain/op_id/object_id/total_bytes)、chunk/phase、retention与Head各自的(op_id,key,expected_id,expected_seq,desired_id)及已确认anchor。Head CAS比较pair必须精等frame.prev；重读变化不得刷新基线后沿用同frame。先确认对象claim和retention已生效，再发布Head；完整durable CAS success后才确认PM。配额满/损坏Head不得当空或RAM降级。

原raw_call是同步且schema-specific writer，未知时交D90/recovery，不能直接冒称本live continuation。消费同步栈复用原SDK RawStoreInvocation/Request，并在Snapshot/Start/Wait/TakeResultDelivery及envelope/operation-specific reply解码边界即保留原栈；保持原Invocation、descriptor和独占MM owner window，无Rust引用跨IPC。任何未知或非canonical的线性调用必须在下次Close/Abort/Start/窗口访问前hold；没有可重放保证的Native Start/Snapshot/TakeResult未知不能靠再次Start/mint或丢handle求前进；仍持原custody并fail closed。只有旧Invocation终态/custody已知后，才允许沿相同durable business intent解决provider已定义的重放，不新分配op_id或改expected Head。hold无完成期限，有限工作/attempt deadline不构成unknown恢复保证。canonical Wait timeout/epoch mismatch仍走原Cancel/grace；即使grace Wait规范成功，仍保原终态Invocation与intent并hold，不Take/Close或推进后继写。完整Unhealthy/跨boot continuation恢复仍另验。

boot_generation和PM RAM sequence不当跨boot唯一键。每次新启动从当前durable Head追加新occurrence，不把旧boot同字节记录当当前PM的确认。append/Ref序号标识持久顺序；本片不声称旧PM复活或跨bootexactly-once。

## 现入口与验收边界

PM mixed FIFO在同一专用bounded Receive机制内逐Invocation按operation验canonical schema；不能预猜下一op选择generic。Start仍走原permit/Namespace escrow/witness，Fetch/Confirm不接受Move。C4 allowlist/shape/received/reply、Start admission、bounded Receive prepare/revalidate/commit、retained guard、Reply实际Snapshot来源/readonly grant/结果reservation/TakeResult/Close和失败回滚均须接齐。无新Kernel opcode/rights/registry。

Assembler仅在Namespace clean idle或RequestComplete调consume pump；单步Advanced不等于已释放Read/Snapshot/Reply/Close custody。旧Namespace、Raw或Confirm unresolved均优先保其原call/window。沿现有限idle deadline，不引入新调度器、timer或自动重启selected action政策。原RawStore窗口可复用；caller control scratch必须有独占稳定Ordinary内存，使用前核清原ownership，不抬预算。

本片已验：codec/role/三chunk身份与非法shape；持久CAS之前无confirm/Close/clear；源码retain边界与Host七类typed-decode/Close负控验证unknown保原custody（不代表逐阶段Guest故障注入）；原row/cache/迟到确认隔离与HistoryReplaced原cap Close不影响新target；原32容量执行超过32次顺序真实行复用。完整同源Host、fresh原producer/Native13/原预算门与严格Guest已分别验收；Guest仅验首child→durable Head→confirm→typedClose→后继empty Fetch/同PMrestore，具体结果与失败谱系见上述证据。Host与Guest分层，不声称Guest已多次重启应用。父174完整日志满/Unhealthy、provider/owner-client/bulk/Device、第7/8/F2/M1仍开放。
