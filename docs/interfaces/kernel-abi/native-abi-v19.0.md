# ScriptOS Native kernel ABI v19.0

> Versioned normative specification。本文固定 Native19 ordinary initial Stack 与同批机械 creator
> wire；运行验收状态由 OpenSpec `c5-native-application-launch` 记录。固定编码、Host
> 测试或 Native 链接均不代表 Guest 七阶段、目标 mapping、Prepared 或 Process 已完成。

`KernelABIRevision=19`。ELF requirement、完整 manifest/接口契约、装配、StartPrepare/
Commit、Invocation descriptor 与 trap gate 必须 exact19；不协商、不解码或回退旧
major。其余条款继承 [v18.0](native-abi-v18.0.md)，继承格式不准许执行 ABI18 或更早
ELF。历史文件保留各自 major 的事实。所有字段 little-endian，未用 words/bytes 必须为零。

单一 wire source 为 `crates/shared/src/kernel_abi.rs`、`memory_service.rs`/
`memory_service_ordinary.rs`、`memory_control_ordinary.rs` 与 `invocation_policy.rs`。
RawHandle、creator key、AS identity 和复制的 Header/Observation 均不成为 capability
或 creator lease。当前 table/grant、真实 Reply/Invocation、当前 caller incarnation 与
独立批准的机器 profile 仍须由实际 gate 验证。

## 同批 revision domain

| Domain | 当前值 | 原身份与变更 |
|---|---|---|
| Native ABI | 19 | 旧18及更早 major 拒绝 |
| C4 SystemMemory | revision5 / operation-set `0x534f534d50520005` | 原 interface ID `[0x534f534d4d50524f,1]`；原 operation1..13，新增14..16 |
| C4 MemoryControl | revision7 / operation-set `0x534f534d43540007` | 原 type20、interface ID `[0x534f534d454d4354,4]`；原 operation9/right `1<<8` 新增 action6；known rights `0x1ff` 不变 |
| MM Boot Entry | `SOS.MM.BOOT.v5!!` | 旧 Entry4 拒绝；独立 MM StartupData provisioning kind3 |
| Package catalog | revision3 / operation-set `0x534f53504b470003` | 继承已登记 Source acquisition，与 [Package v3](../service-protocols/package-catalog-v3.0.md) 同批 |

C3 的 SystemMemory revision1、MemoryControl revision3 是独立冻结 profile，不能从
C4 feature 的启用或上述表值推导 C3 权限。MM 的独立 StartupData 批准完整 CatalogBinding、
Package 验证输入与 source selection；不能从普通请求、copied observation 或 Package
Entry kind1 冒充。Entry5 不改变通用 StartupData 未登记的其他格式。

## Buffer ReadControl

原 Buffer 新 intrinsic `operation2=ReadControl`，需要真实 READ grant、budget0。
Blocking、inline2、finite 原 epoch deadline、无 descriptor/attachments。inline words 为
`[checked_output_GVA, (offset_u32<<32)|length_u32]`，length 固定1..480；地址加法、
object range、当前 table/object、grant deadline/revocation 与 bounded writable uaccess
在 copy 前验证。只读真正 immutable Control Snapshot，bulk/DMA Buffer 拒绝。
成功 a1/a2/a3 固定 `[length,0,0]`。失败必须丢弃整个输出，不能用已写前缀补造 Header。

此读不创建引用、target mapping、creator 或费用。MM 每个 Begin 帧实际读取该 Snapshot；
先前 cached Header 只供完整字节比较，不代替当前授权读取。Source ReadObservation/
ReadContent 的200B/1..480B及其原 page-local 规则继续由 v17.1 固定。

## SystemMemory ordinary operation14/15/16

原 MM Endpoint 的 `14=OrdinaryBegin`、`15=OrdinaryQuery`、`16=OrdinaryCancel`，沿原
per-caller MM request-id stream；inline2 固定 `[request_id,LaunchOperation]`。两值非零，
不建立第二 MmClient、worker、queue 或 custody journal。Header、Chunk、Move、Finalize
保持同一 launch 与原 outer end；held Query/Cancel 只在原 pending Invocation 已知
terminal Close、stream idle 后允许清除创建 end 以收尾，不能再 Begin 或延长旧授权。

Begin 固定 descriptor3 `[phase,offset,length]`。七 phase 为：

| phase | offset / length | attachments |
|---|---|---|
| 1 Header | 0 / 232 | readonly control Snapshot Borrow |
| 2 CatalogChunk | canonical segment cursor / 本帧非零 byte count | 同 Header Snapshot，加一项 ReadBorrowed bulk Buffer |
| 3 RecordChunk | 同上 | 同上 |
| 4 SourceChunk | 同上 | 同上 |
| 5 PackageChunk | 同上 | 同上 |
| 6 SourceMove | canonical Source ordinal / 0 | 同 Header Snapshot，加一项 actual Source exact Move |
| 7 Finalize | 0 / 0 | 同 Header Snapshot Borrow |

每帧最多两项附件，不混合 bulk 和 Source。control Borrow 为 READ、budget0、depth0；
bulk Borrow 为 READ、budget1、depth0，`ReturnOnAnyTerminal`。Source Move 的
rights/deadline/epoch/budget/depth/reserved 全部为零，继承同真实引用的 grant；非零
bounds 拒绝。原32B InvocationDescriptorHeader 加24B words 与每项40B附件，故 Begin
完整 descriptor 为96B或136B。Query/Cancel 无 payload/attachments、descriptor words0；
可带原 Own guard-only descriptor。Query/Cancel 无 guard 时仍有 canonical32B InvocationDescriptorHeader。

### 完整232B Header

Header revision1，固定11个 u64 LE words 加完整144B NativeTargetReference：

| byte offset | 内容 |
|---|---|
| 0 | Header revision=1 |
| 8 | caller-local child LaunchAuthority RawHandle |
| 16 | 完整 AssemblyRevision |
| 24 | 完整 PackageInstance |
| 32 | outer end clock epoch，必须非零且不超过 u32 |
| 40 | outer end ticks |
| 48 | catalog byte length |
| 56 | record byte length |
| 64 | source byte length |
| 72 | canonical Package input byte length |
| 80 | reserved0 |
| 88..232 | 完整144B target |

LA 须为 typed LaunchAuthority；revision/instance/四段长度非零。catalog/record/source
沿原 codec 完整容量，Package 长度须能表示为本 target 的 usize。这里不新增 wire quota。
独立 allocator admission 必须先准备全部可失败容量，再原子提交新 slot 和可退休旧
terminal record；失败不清旧已 ACK/refused record，也不清 pending custody。

四段按 canonical 顺序和实际 cursor 完整接收。Package 段沿 catalog forest，每 node
依次为三个 u64 LE 长度 `[winner_record_len,all_object_bytes_len,provenance_len]`，随后
record、manifest ordinal 顺序全部 object bytes 与 provenance。object 边界取完整
checked manifest，不由 caller 添 proof role/ordinal 或缩小 roster；原窗口直接序列化，
不建立第二 archive。MM 持唯一私有四段 inputs，用独立完整 checker 重建依赖 forest、
selected source、target/Entry/publications 与 Source roster，再实际读完整 Source 对象。

Header 的 exact initial request replay 比较全部232B，返回原 key/progress，不重建 slot、
重置 cursor/end 或清 Sources。相同 Header 不同 initial request 不是 replay。Chunk
exact last-frame replay 比较 request/phase/offset/length 与原唯一 stored bytes；同 id
正文漂移、跳段、短读、溢出、重排及重复 Source 拒绝。新 Snapshot handle 的同 body
仍须本帧 fresh 授权。低于原 stream high water 的 forgotten/stale 不推断终态。

SourceMove 的 Receive 成功即持有 receiver-local Source；provider 先接原 operation 或
原拒绝 cleanup custody，再进行可失败授权/ordinal/checker 验证。零 target effect
拒绝仍可能有真实 Source transfer effect。Reply/Invocation Close 只收束调用/Borrow，
不能代替 Source Close。重复实际 Source 不作为 replay；拒绝尾段须真实 Close 或保持
unknown 并参加原 fair recovery，旧 ACK 不能代表新接收引用已结算。

### 普通响应

已知 provider success 为 inline2 `[nonzero_creator_key,state]`，result attachments0，
不交付 AS/Process handle。state 固定：Receiving1、Checked2、Building3、Closing4、
Settled5、NoCreator6。Failed 沿原 provider status codec，inline/attachments 全零；
失败或 key0 不代表退款/physical terminal。Settled/NoCreator 只在原 creator 已知终态、
该 operation 的真实 Source Close 与 kernel ACK 后返回。

## MemoryControl ordinary mechanical creator

原 operation9、right `1<<8`。同步 Blocking、inline0、finite deadline，descriptor 为
真实 immutable Snapshot 内固定8个 u64 LE words，无 IPC attachments。action1..5 保持：
`[action,reply,creator_key,launch,caller_local_la,assembly_revision,package_instance,0]`。
原 MemoryControl 最大 descriptor15words 不因本 operation 增大。

| action | selector / retained key |
|---|---|
| Validate1 | key0；真实本次 Reply 与完整 launch/LA/revision/instance；只预留原 creator 身份/容量 |
| Begin2 | 非零 retained key；真实 Finalize Reply 与完整同一身份；fresh gate 后才请求 creator |
| Query3 | 非零 key 时其他六字段全零；key0 lookup 必须真实本次 Query Reply 加完整 selector |
| Cancel4 | 非零 retained key，其他六字段全零 |
| Acknowledge5 | 非零 retained key，其他六字段全零 |

selector 含 typed Reply/LA 与非零 launch/revision/instance，但不是权限。kernel 从真实
Reply/Invocation/direct assembler/current MM 与 LA parent/scope核完整身份。key0 Query
只查精确 current-MM/caller incarnation 的原记录，不要求旧 LA 仍 live，不新建引用/AS；
没有匹配记录返回 pending/stale，不能解释为 NoCreator 或退款。key0 Cancel 不构造
Query Reply，不允许 provider 伪造 selector authority。

结果 a1/a2/a3 为 `[nonzero_key,mechanical_phase,AS_packed]`；AS_packed 为
`(generation_u32<<32)|slot_u32`，只是内部机械 identity，不是 AS handle。phase 为
Reserved1、Building2、Unbound3、AwaitingScrub4、PhysicalClosed5、ConsumedNoCreator6。
Reserved/ConsumedNoCreator 的 AS_packed=0，其余必须是 valid exact identity。
creator lease 和 physical fact 保留于原 kernel operation storage，不复制到 observation。

held Query 根据 kernel Lifecycle 实际 caller termination、LA/parent/scope deadline 与
当前 Clock 推进 Reserved/Building 取消。原 MM fair loop 查询所有未 ACK 的非零 key，
包括尚未 Finalize 的 Reserved；live Reserved 不 Close accepted Sources。Building 必须
真实 physical closure，Unbound/WouldBlock/unknown 不作终态。known physical terminal
后 MM 才 Close accepted Sources 并 ACK，不能把 ACK 扩大为全部 Package factory 或
全局 refund。

原同步 Native first Validate 若收到 canonical Kernel failure，可确定没有 new creator；
noncanonical/unknown Native boundary 或 descriptor Close unknown 走原 MM fatal teardown，
让真实 MM death 消费 kernel-held storage/table。裸 MM 死亡报告或 caller selector
不能授权取消。分布式 Header 回复丢失时 MM 已保存实际 key，沿同原记录恢复；unknown
Invocation/Move/TakeResult/Close 仅收束原 invocation，不换 Start 重送 Source。

### action6：ordinary initial Stack

同一 operation9 新增独立的8-word descriptor variant，固定为：

`[6,creator_key,base,pages,guard_low_pages,guard_high_pages,0,0]`。

word1 是非零 retained creator key，不是 Reply handle；word2 是目标 GVA，不是 key。
action1..5 的 selector decoder 不接受此 variant，原五 action 的字段、授权和 observation
保持不变。最后两 word 必须为零，长度必须 exact8；没有 IPC attachments。

base 按4KiB对齐，pages、guard_low_pages、guard_high_pages 均非零。低 guard 范围为
`[base-guard_low_pages*4096,base)`，映射范围为 `[base,base+pages*4096)`，高 guard
紧随映射结束；所有乘法与加减法必须不溢出、不下溢。guard 不产生 target PTE。

请求只提供目标虚拟范围。kernel 从实际 current MM 与同一 retained creator 核对
LaunchOperation、AS/generation、target/workspace charge 和原生命周期；MemoryObject、
security scope、backing/page identity 由原 owner 派生，不接受请求自报。实际容量与
原 per-target/workspace/physical admission 仍须通过，descriptor 数字不是资源批准。
Stack 沿原 `Stack/Private`、RW+NX 与 guard 语义物化，不成为共享代码或执行权限。

成功仍返回原 `[nonzero_key,mechanical_phase,AS_packed]` observation，不增加 AS handle、
reply attachment 或 Prepared/Start 权限。unknown 保留同一 key、AS 与原未决效果；不能
重新 Begin、猜测退款或假定仍为空 AS。Cancel/Query/ACK 仍沿原 creator 的实际
PTE/attachment/TLB、private scrub、root/ASID、Source Close 与单次结算链推进。

该有限 Stack mapping 不替代完整 loader 的 SealedImage/SealedPackage/ReadBorrowed，
也不关闭其首个真实 readonly 借用消费者的 D130 来源与外部 owner closure 门。
只读 relocation 输出可在真实 backing 初始化和撤写/seal 后成为新的 sealed
MemoryObject；不能以 Private 执行映射、raw ELF Source bytes 或 projection 冒充。

本次 hard cut 仅改变 Native major 与 C4 MemoryControl revision/operation-set。
SystemMemory revision5、operation-set `0x534f534d50520005`、MM Boot Entry5、七阶段
Header/Chunk/SourceMove/Finalize 与原零附件 ordinary response 均保持不变。

## Invocation policy 与机器批准

原304B canonical rule 的 byte12 为 `ordinary_phase`；byte13..15 reserved0。
非 ordinary 规则 phase0。七条 OrdinaryBegin 规则固定 Start/Own、inline2、descriptor3，
按 retained descriptor word0 选择 exact phase；admission 与 terminal revalidation 使用
同一规则。Header/Finalize 的一项 Snapshot 是 NoBulk；Chunk 的两 Borrow 使用真实
bulk owner 分类和 ReturnOnAnyTerminal；SourceMove 的 Snapshot+Source 是 NoBulk。
原 Buffer policy 不由 budget0 推断 control/bulk。

完整 MM set 为原13条规则、七 phase 与 Query/Cancel，共22条。producer per-set framing
ceiling=22；原 kernel16 sets/256 pooled rules 与 aggregate admission 独立保持，不将
per-set ceiling 相乘为新物理容量。

SYSTEM assembler 原 MM Endpoint profile key3，独立 RW+NX owner span 为两个4KiB页、
ReadBorrowed/READ、budget1、ReturnOnAnyTerminal。原 catalog/raw mapping/profile 不变，
新 span 必须计入实际 ELF/RootImage/import/root/workspace 页账、Ready 与 signed profile。
actual acquire receipt 须 typed Buffer、exact GVA/8192B；READ 由独立 profile mint 和
随后真实 attachment gate 验证，不伪调用 provider-only Describe 作为 owner 观察。
NORMAL idle assembler 不批准 ordinary operation14..16，也没有此第三 mapping。

MM BootWired 私有 heap 沿原64×32KiB=2MiB allocator profile；Page descriptors/registry/
allocator controls 在 arena 外。完整 inputs、checker temporaries 与 pending Sources 共存
沿实际容量验收，不以 wire quota 或缩小 Source roster代替。checker 可重入 allocator 时
不得持 registry 的另一个 mutable borrow。infallible allocation exhaustion 沿原 fatal/D90
保留与消费 custody，不宣称服务复用或全退款。本版登记同一 Building 的有限 initial Stack 机械入口；
真实 mapping/guard/cancel 必须以原 backing/PTE 与闭包证据验收，不能由 wire 登记代签。
完整 loader/ReadBorrowed、Prepared、AS handle、Process/Start/Ready/Exit 仍按后续实施门验收。
