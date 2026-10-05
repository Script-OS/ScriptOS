# Invocation audit record v2.1

> D131的单条Terminal记录编码。数值revision=2表示major family，遵循接口版本治理。
> 历史切片说明：codec 阶段只固定记录格式；当时不得在 Native ABI v5 中启用保留的
> AuditStream tag，公开 typed stream 接线须随后续 Native major 一起硬切。该限制不表示当前
> stream 未接线。Native ABI v11.1 的当前 AuditStream 接线见[闭合前缀 checkpoint](audit-checkpoint-v1.0.md)：
> 固定 tag 33，原 Drain/Wait 与 revision 2 的前缀操作共用唯一 handle。

## 编码与身份

固定656 bytes，little-endian；不用Rust内存布局、Option discriminant或隐式padding。
所有reserved bytes必须为零。每条只表示一项Invocation Terminal；不是D90整代终止记录。
stream和spool外层绑定exact BootGeneration/kernel incarnation；record内的CallId/ObjectRef和
EventId只在该绑定内解释，不是可调用handle，不允许把slot转换为RawHandle或跨代复用。

四个sealed身份复用Native ReceivedCallerIdentity既有56-byte canonical编码，保留Process
slot/generation、subject、WorkspaceGeneration、PackageInstance和issuer。身份包括User=0、BootRoot=1、
System=2，均通过同一个canonical checker并校验subject/issuer配对；System的primary为AssemblyRevision，
role与common package instance相同，且primary等于Assembler issuer revision。Process kind隐含，
producer必须先验证源ObjectRef确为Process；不能另创一套hash字段顺序当身份wire。
时间统一复用AbsoluteDeadline的16-byte表示：ticks:u64、clock_epoch:u32、reserved:u32=0。
不同clock epoch的ticks不可排序；decoder不以跨epoch时间关系拒绝真实终局事实。

## 唯一字段布局

区间均为左闭右开，未单独说明的整数为LE。三个32-byte digest和delegation digest按原bytes保留。

| bytes | 字段 |
|---|---|
| 0..4 | record_revision:u32=2 |
| 4..8 | record_bytes:u32=656 |
| 8..12 | record_kind:u32=1（InvocationTerminal） |
| 12..16 | reserved=0 |
| 16..20 / 20..24 / 24..32 | EventId clock_epoch:u32 / reserved=0 / sequence:u64 |
| 32..36 / 36..40 | CallId slot:u32 / generation:u32 |
| 40..96 / 96..152 | origin / current_sender，各56 bytes |
| 152..184 / 184..216 | caller_table snapshot digest / invocation_grant digest |
| 216 / 217 / 218 / 219..224 | delegation depth:u8 / limit:u8 / parent_present:u8 / reserved=0 |
| 224..228 / 228..232 / 232..264 | parent CallId slot:u32 / generation:u32 / chain digest |
| 264..320 | charge_owner，56 bytes |
| 320..328 / 328..336 / 336..344 / 344..352 | reservation cpu_ticks / resident_pages / io_bytes / io_queue_entries，各u64 |
| 352..356 / 356..360 / 360..368 | AuditTraceId clock_epoch:u32 / reserved=0 / sequence:u64 |
| 368..384 | context deadline |
| 384..392 / 392..400 | revocation authority:u64 / epoch:u64 |
| 400..456 | provider，56 bytes |
| 456..458 / 458..460 / 460..464 / 464..468 / 468..472 | Endpoint ObjectRef kind:u16 / reserved=0 / slot:u32 / generation:u32 / reserved=0 |
| 472..480 | endpoint_epoch:u64 |
| 480..496 / 496..512 | published provider_package_instance_id / provider_workspace_id，各2个u64 |
| 512..528 / 528..532 | interface_id，2个u64 / interface_revision:u32 |
| 532..536 / 536..544 / 544..552 | OperationId:u32 / OperationSetId:u64 / InvocationPolicyId:u64 |
| 552..584 / 584..592 | PolicySetDigest / actual operation_units:u64 |
| 592 / 593 / 594 / 595 / 596..600 | InvokeMode:u8 / request_attachment_count:u8 / result_attachment_count:u8 / received_present:u8 / reserved=0 |
| 600..616 / 616..632 / 632..648 | dispatched_at / received_at / terminal_at |
| 648..652 / 652..656 | KernelStatus:u32 / provider_status:u32 |

Event/trace sequence、CallId generation、Endpoint generation/epoch、interface revision、operation set、
invocation policy和operation_units必须非零，InterfaceId不得为两个全零word。
OperationId保留其u32 domain，不能假设零是保留操作。opaque digest不保留全零值；
root与delegated都完整保留chain digest，parent缺席不表示chain digest缺席。
Endpoint kind必须为已有HandleType::Endpoint。origin、current_sender、provider 与 charge_owner 必须各自通过 ReceivedCallerIdentity 同一 canonical checker；System charge owner 的 package instance 必须与 common charge package instance 相同；
published provider package/workspace数组必须分别等于provider身份中的`[id,0]`，保留publication
事实的重复字段与一致性验证，不为节省spool自行删除。

depth不得超过limit。depth=0当且仅当parent_present=0；父CallId缺席时两个word均为零，
存在时generation非零。received_present仅允许0/1，缺席时整个16-byte received_at为零；存在时
允许ticks=0，presence不能从时间值推断。所有出现的deadline reserved均为零。
InvokeMode只允许Start=1或Send=2；附件数量均不超过Native MAX_HANDLE_ATTACHMENTS。
transport必须是已知KernelStatus；provider_status原样保留u32，不能按KernelStatus解释或截断。
这些是canonical结构检查；真实性、当前授权和source消费仍由kernel事务负责。

## 交付与验收

encoder必须能直接写入调用者提供的固定输出槽，先验证完整输入，失败不改写输出。
decoder拒绝截断、多余tail、错revision/长度/kind、非零reserved、未知tag和不一致身份。v2.1只接受record revision=2；v1.1 revision=1不作为回退。
不得含payload、RawHandle、用户VA、PTE/SATP/HPA、队列/audit/charge slot或WaitSource。

test覆盖User、BootRoot、System三类身份，以及root/delegated上下文、有/无received时间、非零provider状态，
以及reserved、tag、identity/publication不一致、presence残留和固定边界；不能只用同一encoder
输出回喂decoder作为唯一证据。kernel producer从准备好的Terminal快照只读投影，复用
SealedCaller的唯一身份编码；投影/编码成功不消费source，也不能反向铸造sealed caller。
这些 codec 与只读投影是 record 规范的机制边界，不单独证明生产交付。当前 Drain 在 exact
Audit authority、656-byte typed Write permit 和 source revalidation 后执行 copyout，成功才提交
source 消费；Wait 使用现有 WaitCore。原 tasks 2.7/2.8、C4 guest 出口及其各自证明范围见本 change
的[证据记录](../../../openspec/changes/audit-record-current-evidence-reconciliation/evidence.md)。
本版普通 SYSTEM 身份的 codec 与 kernel host 证据由 F1 实施记录单独保存；历史 C4 的
QEMU/guest copyout 观察不代表本代已重跑。C5 durable
checkpoint/self-accounting 的运行交付、首次用户登录、shell 与普通 `/app`/`/deps` 运行仍未完成；
不能由本记录或 codec 测试宣布完成。
