# Local Workspace Channel：OwnCall request v1.0

状态：B3 request/terminal codec、原 Invocation 只读投影、受保护的两侧实例查询、实际 Ready/Published provider 观察及 M1 初始 peer import 静态合约已接线。HS 已在原 handoff owner 中接入一帧 NORMAL→SYSTEM 的受保护字节暂存/领取/消费确认；SoS 尚未调用这些入口，原两侧 Invocation/Buffer 准入、终态、取消和双 kernel RPC 均未完成。B3/B4 保持开放。

权威语义：[D139](../../decisions/D139-m1-runtime-composition.md)、[M1 本机调用](../../architecture/lifecycle/m1-runtime-composition.md#4-本机调用边界)。实现：`shared::local_workspace_channel`；source 消费者：原 `InvocationAuthority::local_workspace_request_snapshot`；typed 数据消费者：原 Package Catalog / RawStore decoder。

## 1. 权威与范围

本格式只支持首跳 OwnCall、expects-reply，origin/current-sender/charge-owner 必须是原 Invocation 中同一个 sealed caller。source kernel 从原 exact Pending Invocation 投影身份、CallId、AuditTrace、grant digest、四维 budget 和 deadline。Send、DelegatedCall 与已 terminal 的 Invocation 拒绝此投影；终态原 request/context 的只读查询仍按原接口保留。

`RequestBinding` 是数据。解析或 `require_binding` 全等不授予 export、scope、对象引用、预算或重放许可。HiveBase 必须先从原已批准的两个 kernel/workspace 实例绑定保护的 Wired 通道；双方 kernel 再消费各自已批准、未撤销的 export/import 和原调用 grant。目的端独立准入、扣账和审计，不把 source reservation 当成本地已付预算。

现行操作集合是 Package Catalog interface revision3 的操作1..5、Assembler RawStore 的 op1..9，以及 Audit 的无 Buffer ProbeReady11；拒绝旧 Package interface revision1/2；AcquireSource6 的 Source Move 不在本 copy 通道中。原 frame magic/layout/version1 保持，接口 revision 属其独立字段。Raw ReleaseObject10、Identity、Terminal、stream 和其他对象尚未分配到本 request 版本。未知接口、revision、operation、copy tag 均拒绝，不解释为旧格式或通用对象导出。`SOSLWR01` 是新格式 magic，不新增 Native syscall、公共 handle type 或 Endpoint operation。

两个现有 consumer 的单一 Buffer 附件按 Ordinary、RW Borrow 处理，寿命限于原调用。wire 不携带 RawHandle、rights、transfer-mode、GVA、ReplyHandle 或本地 Endpoint 对象编号。copy 的方向和长度由 typed operation 推导；Source/receiver kernel 仍须证明实际 Buffer class、rights、custody 和当前 live lease。此片不提供 Move、Secret 或 escrow 机制。

## 2. Canonical bytes

所有整数 little-endian，按下表写入固定宽度，禁止复制 Rust struct 内存。header 为384字节；帧有 exact total length，不含对齐尾填充。reserved 必须全零。

| Offset | 宽度 | 字段 |
|---:|---:|---|
| 0 | 8 | magic `SOSLWR01` |
| 8 | 2 | version = 1 |
| 10 | 2 | header_bytes = 384 |
| 12 | 4 | total_bytes |
| 16 | 8 | machine_policy_epoch，非零 |
| 24 | 8 | channel_generation，非零 |
| 32 | 8 | request_sequence，非零 |
| 40 | 8 | target_export_id，非零 |
| 48 | 8 | target_export_generation，非零 |
| 56 | 8 | source logical workspace_id，非零 |
| 64 | 4 | source workspace_generation，非零 |
| 68 | 4 | reserved |
| 72 | 8 | source kernel_generation，非零 |
| 80 | 32 | source exact kernel revision，非零 |
| 112 | 8 | destination logical workspace_id，非零且与 source 不同 |
| 120 | 4 | destination workspace_generation，非零 |
| 124 | 4 | reserved |
| 128 | 8 | destination kernel_generation，非零 |
| 136 | 32 | destination exact kernel revision，非零 |
| 168 | 16 | interface_id，两项u64 |
| 184 | 4 | interface_revision |
| 188 | 4 | operation |
| 192 | 4 | source CallId.slot |
| 196 | 4 | source CallId.generation，非零 |
| 200 | 4 | source AuditTrace.clock_epoch，非零，与source deadline epoch相同 |
| 204 | 4 | reserved |
| 208 | 8 | source AuditTrace.sequence，非零 |
| 216 | 4 | source deadline.clock_epoch，非零 |
| 220 | 4 | reserved |
| 224 | 8 | source deadline.ticks，按原 AbsoluteDeadline 合同 |
| 232 | 56 | 原 ReceivedCallerIdentity canonical bytes |
| 288 | 32 | source invocation_grant digest，非零 |
| 320 | 32 | source budget：cpu_ticks/resident_pages/io_bytes/io_queue_entries，各u64；cpu_ticks非零 |
| 352 | 1 | inline_count，最多2，须符合操作 |
| 353 | 1 | descriptor_word_count，最多13，须符合操作 |
| 354 | 1 | copy tag：0 None、1 Input、2 Output |
| 355 | 5 | reserved |
| 360 | 8 | copy bytes，须由操作推导且与tag对应 |
| 368 | 16 | reserved |
| 384 | 可变 | inline words → descriptor words → Input copy bytes |

kernel_generation 表示原本地 BootGenerationId；workspace_generation 独立表示原 WorkspaceGeneration，channel_generation 由受信 owner 区分通道重建。origin 的 workspace_id/generation 必须等于 source instance。BootRoot 的 issuer_revision 必须等于 source kernel_generation；User/System 的 AssemblyRevision 沿原身份语义，不替代 kernel incarnation。以上是数据关系，当前 source live StartFact、channel provenance 和 export policy 的认证仍由原 owner 完成。

CallId、AuditTrace 和 identity.process_slot/generation 都保留 source namespace，不是目的端 handle。目的端使用自己的 CallId、Endpoint、ReplyHandle 和 AuditEventId；不得将这些数字 cast 成 ObjectRef/RawHandle。

Source deadline 也保留 source clock namespace。codec 不比较两端 clock epoch、不替目的端创建 deadline。实际通道准入须证明受批准的 clock 关系或在原目标 admission 中推导本地有限期限，不能直接以 foreign epoch 操作本地 timer。

payload 长度为 `8*(inline_count+descriptor_word_count) + Input.bytes`。None/Output 不带请求 Buffer 内容，Input 只带该次 typed 范围。没有多余字节。最大帧65952字节来自实际 WriteObjectChunk：384 header + 16 inline + 16 descriptor + 65536 input。最大descriptor集合是13-word CompareExchangeRef，其帧496字节，不带copy。

## 3. Typed 请求与 Buffer offset

接口号、revision 和 business 字段沿原[Package Catalog](../service-protocols/package-catalog-v3.0.md)与[RawStore](../storage-formats/raw-store-v1.1.md)的 shared 合同。业务 request words 不额外携带域号、PID、caller 自报的 UserId 或设备物理offset。header 的 origin 仍保留源内核观察的 UserId/System/BootRoot 身份投影，须由 channel/admission 认证；它不构成 caller 自报的授权。Raw domain 仍由 provider 对认证 caller 和真实 grant 的原授权决定。

| 接口/操作 | inline | descriptors | Buffer offset word | Copy |
|---|---:|---:|---:|---|
| Package DescribeCatalog1 | 0 | 1 | 0 | Output65536 |
| Package ReadCatalogRange2 | 0 | 3 | 2 | Output `words[1]`，1..65536 |
| Package ReadRecordRange3 | 0 | 7 | 6 | Output `words[5]`，1..65536 |
| Package ReadContentRange4 | 0 | 8 | 7 | Output `words[6]`，1..65536 |
| Package ReadProvenanceRange5 | 0 | 7 | 6 | Output `words[5]`，1..65536 |
| Raw DescribeSession1 | 0 | 1 | 0 | Output264 |
| Raw ReadObjectRange2 | 0 | 7 | 6 | Output `words[5]`，1..65536 |
| Raw ReadRef3 | 0 | 5 | 4 | Output56 |
| Raw DescribeCapacity4 | 0 | 0 | — | None |
| Raw ProbeReady11 | 0 | 0 | — | None |
| Raw BeginObjectPut5 | 2 | 4 | — | None |
| Raw WriteObjectChunk6 | 2 | 2 | 1 | Input `words[0]`，1..65536 |
| Raw CommitObjectPut7 / AbortObjectPut8 | 1 | 0 | — | None |
| Raw CompareExchangeRef9 | 1 | 13 | — | None |

所有wire Buffer offset为0。`normalize_request_words` 先checked `source_offset+bytes`，再将对应word归零并返回原 source offset。原source Invocation request不修改。Source必须按原授权范围复制，目的端在自己的Ordinary Buffer内准备exact范围；该原offset不是共享映射或接收方分配尺寸。

codec先检查接口/操作形状、copy上限、规范长度和零尾部。business ObjectId/RefKey/operation_id、目录offset等继续由原 typed decoder 检查：`package_request`/`raw_request` 要求受信kernel准备的receiver-local envelope的origin、调用模式、接口、操作及全部words/count与wire匹配，再消费原decoder。此结果仍是数据，不能省略 live Buffer observation/custody 的复验。测试中提供合法RawHandle编码不证明实际目的端mint。

## 4. 提交、重复与错误

当前已有 request 与 terminal 数据 codec、HS 单帧字节暂存及字节消费确认；仍没有 Invocation terminal ACK、cancel、完整队列或双端 in-flight registry。Snapshot/encode/decode/typed检查都是只读或写入调用方提供的输出slice；失败不改变原Invocation、引用数、budget reservation、audit occupancy或Buffer custody。encode在取得完整输出范围前验证全部字段，短输出拒绝后不写部分帧。

`Error` 是host/local codec分类，没有新增业务transport status。Native consumer沿原 KernelStatus 返回拒绝；未知业务提交结果不得由codec重新发送、退款、恢复Move权或终结Invocation。

sequence由原channel/Invocation owner分配，不能回绕或在同channel incarnation重用；u64最大值是最后一个可表示序号，耗尽时须退役通道。exact `require_binding` 只比较当前预期tuple，重复同tuple仍可能解析成功：消费一次、重复观察、terminal/ack和通道退役须由原状态机判定。此片测试不声称重放去重、terminal reserve、D90或peer death已实现。

## 5. 后续接线与验收

B3须继续在原 HiveBase、Endpoint/Invocation/Handle owners 中交付批准的Wired绑定、export/import封存、两侧admission/copy/local mint、独立Audit/预算、完成/取消预留、未知终态隔离及peer death撤销。不得为适配当前本地SealedCaller构造proxy Process或新增gateway daemon；目的端remote身份必须来自保护的channel并与本地对象权威区分。

当前验收只覆盖canonical/畸形request、typed业务decoder、原exact Pending Invocation只读事实与RV64库编译。两真实kernel RPC、NORMAL四根、实际source producer、resources/hart freeze及两侧guest均须另行验收。

## 6. 受保护的实例与 publication 查询 v2

原 `SBH1` private extension 的 function 3 为 `LocalWorkspaceChannelBinding`，只在 `c4-memory-import` 下解析；六个参数必须为零。它复用原 U=0、RW、NX control page 和 decision-hart runtime gate。SoS 写完整页、fence/ecall/fence、读到私有 `work_page` 后解析；HiveBase 从 stopped execution 的原 workspace/root/hart 选择 owner，页中字段不能选择其他 owner。

页长固定4096，little-endian：

| Offset | 宽度 | 字段 |
|---:|---:|---|
| 0 | 8 | magic `SOSLWB01` |
| 8 | 2 | version = 2 |
| 10 | 2 | kind：1 request / 2 reply |
| 12 | 2 | status：request 0 / reply 1 unavailable / reply 2 paired |
| 14 | 2 | reserved |
| 16 | 8 | machine policy epoch |
| 24 | 64 | local KernelInstance；尾部8字节reserved |
| 88 | 32 | exact original InventoryBound binding digest |
| 120 | 8 | paired mailbox incarnation；request/unavailable 为0 |
| 128 | 64 | peer KernelInstance；request/unavailable 全零 |
| 192 | 320 | local publication observations：Package / Raw，两个160B可空记录；reply exact echo |
| 512 | 320 | peer publication observations：同样两槽；request/unavailable 全零 |
| 832 | 3264 | reserved |

KernelInstance 在自身 offset 0/8/16/24 放 workspace_id(u64)、logical workspace_generation(u32)、kernel BootGenerationId(u64)、exact revision(32B)；12..16、56..64 reserved。所有 reserved 必须为零，reply 必须完整回显 request。paired 两侧非零且 workspace_id 不同。

HiveBase 只从原 Published local records 投影：原 Bound 或 Frozen session、Entered kernel receipt、live control/resident/G-stage ownership、相同 parent attempt/physical slot generation/source epoch/source digest、相反 VM kind 和同 machine epoch。Frozen 核原 platform receipt；source 已关闭时复验 runtime backing，不重读 source bytes。逻辑 workspace generation 取原 machine root profile 保留的 memory admission；exact revision 取已进入原 kernel receipt hash 的 bootstrap header；kernel generation 取原 InventoryBound，不能使用 source epoch或HS物理slot generation。

`channel_generation = max(两侧非零且不同的原 control reservation epochs)` 只标识同一 parent reservation authority 的固定 mailbox pair。此值不证明 payload queue 存在、独立通道重建或 peer death 撤销。不同 parent tuple、失败/隔离/未发布 peer 不产生 paired 回执；尚未 Bound 的 peer 返回 unavailable，不阻塞本地 boot。允许 Bound 时查询，避免 NORMAL 初始导入准备与它自身 Frozen 的循环前置。

SoS 在原 InventoryBound 初始化后和 interrupt-disabled resumable idle gate 下查询。失败或 unavailable 清除实例观察；原 unresolved resident request 阻止查询，已完成的 authenticated rejection cache 保留且允许查询。查询不推进 resident operation sequence、不修改 MM journal或退款；MM 请求每次从原 journal 重新编码。实例查询本身不授予 export permit、当前 provider Ready、remote caller 或业务 domain 权限；后续 Endpoint/Invocation admission 必须分别取得原权威证明。


### 6.1 实际 source publication 观察

每个160B记录采用以下 canonical LE 布局；export_id为0时整记录必须全零，表示没有观察。两个槽固定Package、Raw，不排序、不压缩。原v1查询页不再接受；OwnCall request仍是独立v1格式。

| Record offset | 宽度 | 字段 |
|---:|---:|---|
| 0 | 8 | export_id：Package1 / Raw2，作用域为完整source KernelInstance |
| 8 | 8 | export_generation：原Endpoint generation高32位、slot低32位的opaque incarnation观察 |
| 16 | 8 | 原 Published endpoint_epoch，非零 |
| 24 | 16 | interface_id |
| 40 | 4 | interface_revision |
| 44 | 4 | reserved，必须零 |
| 48 | 8 | 原 publication operation_set_id |
| 56 | 8 | 原 publication invocation_policy_id，非零 |
| 64 | 32 | 原 registry-issued policy_set_digest，非零 |
| 96 | 56 | 原 live provider 的 ReceivedCallerIdentity观察 |
| 152 | 8 | 首个协议的 operation subset：Package3 / Raw511 |

Subset只说明本协议支持的操作范围，不证明policy rule、caller grant或Raw domain准入。provider限BootRoot；workspace/generation和BootGenerationId必须与该record所属instance一致。codec不核Live/Ready、具体root/process slot，也不能从provider数字构造接收侧SealedCaller或ObjectRef。

Source在原interrupt-disabled idle gate内，从原provider materialization receipt选择process，向Lifecycle读取真实StartFact；原ledger再核同 authenticated M1 SYSTEM source、local blueprint workspace/kernel generation/revision、Healthy Active、exact started receipt/StartFact、语义role及原Ready bit。Ready bit由原匹配ReadyContract的提交路径产生。随后从该provider真实HandleTable读取canonical Endpoint，核原local route/provider/interface/revision/op-set/package/workspace，再由原EndpointAuthority读取Published及Live SealedCaller。缺失、pre-Ready、死亡、Unhealthy或漂移产生空槽；初次Bound查询尚无runtime provider，发送两个空槽。

HiveBase从原stopped-kernel owner取得expected member，校完整request身份与原InventoryBound digest；只允许SYSTEM提供这两类观察，NORMAL非空offer拒绝。成功exchange在同一BootPrivateLocalHandoff中替换两个source观察；peer只有原Published且Bound/Frozen、同parent/source tuple且已Entered/backing有效时才可查询。reply echo完整local records，peer records与其独立instance绑定。没有新的registry、grant、call sequence或in-flight owner。

这些是可陈旧的protected observations。provider撤回后的下一次成功exchange会送出空槽；source整个owner失效则peer查询不可用。query失败/unavailable清除SoS私有peer观察。没有即时跨kernel撤销保证；任何后续RPC仍必须在原source Endpoint/Lifecycle/Ready与双方import/export/admission gate重验当前权威，不能以缓存观察签发能力、发送请求、恢复unknown或退款。PendingUncertain继续禁止覆盖原resident exchange，AuthenticatedRejected及MM unknown journal仍保持原合同。

## 7. M1 初始 peer import 的静态准入

原 InitialHandlePlan 硬切 `SOSIHPL5`/version5，header64B、record64B 的既有 LE 布局不变；旧v4拒绝。新增 `BootHandleSourceKind::M1SystemEndpointClient = 11`，只表示同一 machine-approved M1 parent source 中 SYSTEM bundle 的 typed provider。原 `EndpointClient = 4` 仍只选择同一 local bundle，不能用 SYSTEM 的同 key/provider 满足 NORMAL 本地 client。

kind11 必须 `source_root_index = NO_ROOT_INDEX`。`resource_key` 是 SYSTEM provider 的稳定 symbolic key，随原 signed InitialHandlePlan object digest 认证；它不是 query 的 `export_id`，也不是 source ObjectRef、PID、runtime generation 或局部 root index。只接受当前 Package/Raw interface 与 exact revision，rights 为 Invoke-only、delegation depth0、operation budget非零、queue1..64。root/context 身份、slot、grant revision、预算与 deadline 继续原签名及机器批准合同。

原 `MachineInitialHandlePolicy` 的 exact plan digest/index 必须附 `PeerEndpoint { operation_mask:u16 }`。它是机器批准的非 disk 行为，原 service-set digest 编码 `tag:u8=4 || mask:u16-le`，再进入原完整 topology/source 批准。bit0 表示 op1；mask非零且不超过当前协议 Package3/Raw511。mask 不借用 `operation_budget`，不由 wire 自报。初始 import 仅允许 NORMAL Audit→Raw、NORMAL Assembler→Package/Raw；其他 VM/role/service/subset 拒绝。它不表示实际调用已获 provider policy 决策或 Raw domain authority。

pre-ELF local source emitter 保留该 mask，并与最终同一批准重新生成逐字对账。签名 plan 与编译输入不包含自己/peer 的最终 ELF revision、完整 topology digest 或 runtime channel/kernel generation；这些后继事实由原 protected HiveBase parent/InventoryBound/peer instance 在运行阶段联结。

原 approved source encoder 在两侧 local bundles 逐项匹配机器批准之后，共同核 peer key 指向实际 SYSTEM Package/Raw 的 canonical provider handle slot、正确 semantic role、provider-own index、interface/revision、原 queue 和 Receive/Wait rights，核该 handle 的原机器 Endpoint profile/op-set，逐个所选 operation 要有 OwnCall/Start rule。另一个同 interface、不同 key/slot 的 provider 不能满足它；Raw subset 还须包含于原 topology 的 NormalAudit/NormalAssembler caller mask。provider rule 的具体 Buffer bounds、decision、caller/charge/Raw domain 与 live grant 仍由实际调用准入核验。

SoS 原 Manifest policy 独立核 exact signed plan/index、M1 local roster 和 subset；原 semantic verifier还要求 authenticated receipt 的 local source 是 M1 NORMAL、workspace 与已批准 execution context 全等，在原 source-lifetime proof 中冻结 mask，并由 `BootInitialHandleGrantApproval` 保留原 bundle/plan/root/handle/attempt/physical slot/source lease/deadline 关联。generic SingleKernel、SYSTEM source、None publication 或错误 subset 均拒绝。静态 proof 不要求本侧 Live/Frozen，也不证明目的 provider 已 Ready。

原 C4/M1 materializer 已消费 kind11 的同源批准，按下节准备 receiver-local initial Endpoint。实际 export 激活/OwnCall 发布才共同复验目的 Live/Ready、当前 incarnation、保护通道及两侧 admission。原3.1的运行 import/export、Wired 通道、终态与 guest 保持开放。

### 7.1 原 Endpoint owner 的 pre-Ready 准备与回收

原 `EndpointArena` 的 `M1SystemImport` 分支持有 receiver-local generational ObjectRef、原 revocation stamp/refcount、local BootGeneration/root/handle/actual draft Process、signed intent/subset 与 plan digest。它复用原 Arena 和 ObjectAccess；不复制完整 parent source identity，不产生 foreign Process、PublicationPermit、local FIFO 或 WaitSource。创建前核原 source-owning transaction 的完整 bundle/trust/plan/root/handle/attempt/physical-slot/source-lease tuple，以及 NORMAL workspace、real draft context 与 BootGeneration。所有可失败检查先于唯一 Arena 写入。

准备不要求本侧 Live/Frozen 或 SYSTEM provider Ready。原 materializer 把它交给同一 `PreparedBootInitialHandle`、本地 grant ceiling/deadline 与 BootStaged table；完整 resident receipt 按原 staged journal 的 distinct Endpoint identities 核对象总数，本地 provider/client aliases 只计一个对象。原 `endpoint_count` 仍仅属于 local provider publication journal。Start/abandon/PM-loss 的 effect-free provider 分类把 exact peer 识别为非本地 provider；正常 StartCommit 不发布 peer。

原 complete initial-handle cleanup 与 PM-start-failed child normalizer 先核 peer 的 exact generation/root/handle/owner/plan 与全部 journal references，再消费任何 table/permit。producer failure、staged abort、pending child abandon/PM loss 都沿原 typed handback 释放引用；最后引用将 slot 推到下一代或在实际 RawHandle 24-bit 最大代际退役。原 local provider 的最后引用归还也在同一 RawHandle 24-bit 最大代际退役，普通代际继续复用并回收原 WaitSource；两分支共享原 Arena 的可编码代际不变量。

当前 peer 的 local route、publication、receive/Wait、queue/provider-death 入口继续返回 `OperationDenied`，stale identity 返回原 stale 错误。receiver-local initial reference 不证明 runtime export、foreign caller、目的端 policy/domain、RPC 或 Wire 发布准入；这些仍由原3.1后续闭合。

## 8. 本地 copy 背板

原 `BootHandoffPageReservation` 保留同一个2MiB BootFrameLease及exact本地workspace/epoch记录。前三个4KiB页继续分别承载mailbox、resident scratch、DMA；其后TX/RX各17页，每区69632字节，容纳最大65952字节请求及页尾padding。控制extent完整物理计账已在原prepare中完成，不从resident arena重复扣页，不把这些页当普通Buffer或免费的receiver Borrow。

原SoS正式bootstrap在同一sealed supervisor branch中映射前37页：控制前缀及TX为RW，RX为RO，全部U=0、NX；其余extent bytes不建立VS alias。placement碰撞核完整37页，原页表容量/范围门保留。HiveBase的原private G-stage branch也只映射这个明确prefix：c4配置20页RW、17页RO，其余475个control L0槽为零；非c4配置仅保留前三页RW。原表backing增加一张control L0，总private lower span为32张source表加1张control表；未增加extent/lease，完整物理control backing继续由原reservation持有。source关闭仅撤销其32张表内的source leaves，control映射保留；完整live/closed/runtime校验逐项核control512槽，Drop先撤root并fence，再清全private表span。HiveBase沿自己的physical backing写RX，guest G-stage与VS只读不阻止这个原owner。没有foreign HPA/GVA、peer control映射或caller选择offset。

HS原reservation只从本地TX复制到调用方提供的有界storage、从有界storage写本地RX并清除完整unused tail/padding、在关闭传输phase后scrub本地两区。方法逐次验证原live lease/固定区域/长度，失败先于部分effects；volatile/fence避免借出guest slice，也不在栈上创建整帧数组。调用方仍须证明本次local kernel已停止且自己持有传输phase。source trap不证明peer已停止，不能据此直接改写peer RX。

原 HS handoff owner 的 private function 4/5/6 负责请求：NORMAL Submit 接受 TX 帧长并在精确当前 trap frame 下把整帧复制到本地 control lease 的未映射尾页；SYSTEM Receive 在自己的精确 trap frame 下领取到只读 RX，重复领取返回同一帧；SYSTEM Acknowledge 只标记业务已接收，原只读 RX 与 NORMAL 私有快照保留到最终终态确认，供目的侧重读原请求编码 terminal。function 7/8/9 负责终态：SYSTEM Submit 从自身 TX 暂存 terminal 并对保留的原请求做 codec 关联核对；NORMAL Receive 领取到本地只读 RX；NORMAL Acknowledge 擦除双侧私有暂存与自身 RX，释放唯一 in-flight；SYSTEM RX 保留到 SYSTEM 自己的下一次有效 Receive 覆盖或本地 quarantine scrub。HS timer 可在 Receive 返回长度与 SYSTEM 解码之间切走当前 VM，因此 peer ACK 不能清掉接收者尚可能借用的 RX。无 pending 时 Receive 仍返回零，旧字节不代表有效请求或调用权威；不增加空轮询清页或额外状态。两个 Submit 在各自待处理帧未关闭时返回 WouldBlock。原 owner 保留单帧长度、交付位与最后已接受序号；请求 Submit 核当前 pair、实际 peer advertisement、递增序号。两个 VM 共享唯一决策 hart，任一当前 trap 的另一个 VM 均不执行；缓存 peer record 仅用于核对其原拥有权，不冒称第二个 trap。没有新增 lease、guest alias 或 64KiB 栈数组。

成功 Submit 在写回当前调用结果和 continuation 后，沿原 peer execution record 设置 VSSIP 并交给对端运行。提示只让对端重新轮询保护通道，不携带调用权威。SSIE 仅在 M1 resumable idle 开启；cause1 清除 `sip.SSIP` 后重入原 idle poll。普通运行不启用 SSIE，WaitCore 的精确期限及 VSTIP 保持各自语义。WouldBlock 不发送提示、不切换对端。

六个入口只接通受保护的字节搬运，当前没有 SoS 业务生产调用者；两个 Acknowledge 只推进字节阶段，不替代原 Invocation terminal、退款或 Buffer 归还。原两侧准入、预算/Audit、cancel、peer death、D90 及真实 RPC 仍须沿 3.1 完成，Native peer 业务门保持关闭。


## 9. 原请求关联的 terminal 数据 v1

`shared::local_workspace_channel::terminal` 复用原 `InvocationResultEnvelope`，只表达 attachment-free 的终态观察与有界 output copy。编码/解析显式接受原保留的 `Request` metadata。不会消费 Invocation、归还 Buffer、退款、发布 Audit 或制造 ACK；真正的输出必须在原 receiver-local Invocation terminal 与 Borrow custody 闭合之后从原 Buffer 取得，不能以字节解析证明该时点。

| Offset | 宽度 | 字段 |
|---:|---:|---|
| 0 | 8 | magic `SOSLWT01` |
| 8 | 2 | version = 1 |
| 10 | 2 | header_bytes = 264 |
| 12 | 4 | exact total_bytes |
| 16..216 | 200 | 沿 request 相同 offset，回显 machine/channel/sequence/export、source/destination instances、interface/revision/operation、source CallId 与 AuditTrace；原 reserved 全零 |
| 216 | 48 | 原 canonical `InvocationResultEnvelope`：自身 version/header/total，transport、provider、delivery、counts、两 inline words |
| 264 | 可变 | exact output bytes，无尾填充 |

双端实例方向保持原 request 的 source→destination，不因回传颠倒。全部回显字段与 expected 原 request 必须逐项全等；AuditTrace 不替代目的端本地 AuditEventId。origin、grant、deadline、budget 与 request words 不在 terminal 重传，它们继续由原 immutable Invocation/request owner 保存。Input 内容不用于终态关联：原 request 编码/解析仍要求完整 input，而 terminal metadata 门不要求继续保留或重新获取已复制的 input。

nested result 沿原48B codec，不复制Rust struct。result/delivered attachment counts 都必须0，全部 handle尾为INVALID，delivery必须Success；有附件或 TakeResult delivery failure 不属于本首批服务终态。WouldBlock/AlreadyCompleted 与未知 KernelStatus 拒绝。非Success transport 保留原状态（Cancelled、DeadlineExceeded、ClockEpochMismatch、ProviderDead等），原格式共同要求 provider0/inline0；不能改成 provider Cancelled。Raw provider Cancelled7 是另一项业务结果。provider状态由原Package/Raw枚举解释，未知状态或失败非零inline拒绝；未知设备 effect不能造作 provider Unknown，仍沿原 fail-stop/recovery。

None/Input 不携带回传copy。transport失败或provider拒绝也没有copy。成功Output长度由原服务inline投影：Package Describe取word0，其他首批Output取word1，必须与真实output slice长度全等且不超过该原 request capacity。最大65800B（264+65536），适配原65952B frame背板，无额外lease/页。Raw ReadObjectRange到exact EOF可以成功返回0字节；Package range成功仍由原decoder要求至少1字节。

wire shape与业务canonical是两个连续门。`Terminal::package_reply/raw_reply` 接受原本地 typed Request，沿原request encoder/words归一化唯一的Buffer offset，精确比较接口、operation、counts、inline/descriptor、Copy；再调用原typed reply decoder检查各业务scalar/范围关系。原Buffer handle不被替换或跨wire传递，source非零offset和receiver零offset均可组合；handle语法并不证明当前HandleTable/custody。观察payload内容仍由原Catalog/Raw observation或range消费者验证。低层`decode`通过不等于业务canonical或当前权威准入。

失败在任何输出写入前检查完整shape/容量；短slice不会产生半帧。重复相同帧仍可解析，它不证明一次消费或可安全重试。原 one-winner、cancel、ACK、peer death、D90、Audit持久前缀ACK与双端计账/clock期限继续原3.1；不得由该数据codec恢复unknown或释放slot。原两侧实际terminal producer/consumer、Wired和真实RPC尚待后续接线。


### 9.1 HS稳定帧 inspection 的字节前置

原`BootHandoffPageReservation::with_channel_tx_snapshot` 仍是即看即擦的 crate-private unsafe byte primitive。生产 Submit 改用同一2MiB control lease已映射37页之后的17页`[151552,221184)`，guest G-stage/VS没有此tail映射。先从当前停止的 TX volatile 读取并填零未用尾部，原 HS owner 保持此私有尾页至 SYSTEM 字节确认；领取时借用该尾页，写入 SYSTEM 原 RX 并填零余量。没有新增 lease/页/queue 或固定64KiB栈数组。

unsafe前置由原真实 trap/current ingress 核精确 frame、G-stage 和当前 lease；唯一决策 hart 序列化两侧运行。原`validate_trap_provenance`也用于缓存 peer record 核对，它不能单独证明当前停机。暂存/领取/确认保持在原 owner 门内；panic abort 不恢复 guest，也不以 host unwinding 声称完成清理。当前只完成 HS 数据阶段，SoS 双侧消费和真实 guest RPC 尚待原 3.1。


## Native ABI31 User admission reverse one-shot

The same protected single-in-flight mailbox also carries a fixed 256-byte `SOSLWA01` User
admission frame from SYSTEM to NORMAL. It contains the exact machine/channel/sequence/kernel
pair and the original Identity `Claims` (80 bytes); no local handle crosses the boundary.
The checked machine profile explicitly approves Identity's SourceId and deployment instance.

Only that actual live Identity provider may invoke ServiceReference op3 on its own retained
admission reference. The source kernel joins its original ordinary birth and SYSTEM Assembler
issuer, current provider/reference generation, grant, Clock, and exact NORMAL pair. Private
function10 stages the message without making it receivable. The original Endpoint owner then
revokes the reference; function13 commits visibility. A busy mailbox leaves the reference live
for the same finite retry. Unknown commit is already consumed and cannot be refunded.

NORMAL's original Ready BootRoot Assembler alone may call ProcessSelf v5 op10 with the
explicit machine-approved bit5 grant. Default ProcessSelf rights remain3. Its original
ProcessSelf handle, StartFact, approved root/EntryContract, and current protected pair are
rechecked. Function11 reads the committed frame. The original Lifecycle LA table issues one
local Assembler/User scope with the admission's exact workspace, UserId and expiry, draft
budget1, and the original maximum initial-handle ceiling. Function12 acknowledges after
installation; an ACK failure closes the unpublished local result. Expired admissions are
acknowledged and discarded. Close and D90 retire the local User LA through the original owner.
The returned UserId/expiry are public observations; only the local LaunchAuthority authorizes
ordinary Prepare/Commit. This mechanism does not turn the NORMAL BootRoot into an ordinary
CallerSource and does not yet select or launch a User application.


## Source 数据帧（owner 接线尚未启用）

`local_workspace_channel::source::SourceChunk` 为 Package AcquireSource（op6）提供有界数据帧编码。该请求使用原五个 descriptor words（revision 四字、object index 一字），没有 Buffer Borrow。冻结236/237的机器 Package peer mask 为31。当前工作树将原机器批准、boot import和两侧advertisement统一到六操作mask63，接入源端成功Reply托管/分块输出与目标MM import/seal/local Source result。实际跨VM成功、取消/peer death/D90与最终ACK仍待后续完整producer/Guest验收。

帧 magic为`SOSLWS01`、version为1，header为416B：

| 字节范围 | 内容 |
| --- | --- |
| 0..16 | magic/version/header bytes/total bytes |
| 16..216 | 与原terminal共用的完整request/channel/双kernel/interface/call/audit关联及保留字节 |
| 216..408 | 原192B sealed-object ContentBinding |
| 408..416 | Source字节offset（u64 little-endian） |
| 416..total | 当前有界Source bytes |

offset按65536B块对齐，suffix长度为`min(65536, byte_length-offset)`，末块允许不足一整块。最大帧65952B，落在原66000B帧上限和原17页背板内。`encode_prefix`只写metadata；原Source owner可把实际Source页直接复制到TX suffix，无需临时64KiB栈数组。

codec要求选中revision/object index与原请求一致，并重用原完整调用关联；它不认证payload、不携带foreign Source handle，也不产生InvocationResult或Source capability。原owner仍需验证实际Source custody、连续offset和稳定ContentBinding，目标MM完成实际本地cache写入及whole-object seal后才能返回local Source。AcquireSource的空成功terminal被拒绝，规范transport/provider失败仍沿原terminal编码；重复帧、取消、未知结果、Move唯一提交和最终ACK的运行规则仍由原owner实施。


HS原单在途owner现可在原TerminalSubmit/Receive/Acknowledge门内承载SourceChunk，不新增doorbell、背板或请求序列。它只在当前响应ACK后记录完整ContentBinding和下一个offset；重复/跳块或binding改变拒绝。中间块ACK只清NORMAL RX与SYSTEM响应暂存，保留NORMAL私有请求、SYSTEM请求RX及request ACK状态；末块ACK或原规范失败terminal才清整次调用。末块ACK的调用方必须已完成目标MM封存及本地结果交付，或已确定性取消并收回本地临时资源；未知MM结果不得据此ACK。当前实际源托管、NORMAL MM导入与Source结果接线仍未启用。


SoS侧沿原响应transport提供`with_local_workspace_response`，在原quarantine/current-pair方向检查后借出只读frame，callback自行校验完整request关联与对应Terminal/SourceChunk格式；读取不ACK，引用不得逃出callback。原typed Terminal路径复用该入口。TX输出沿单一`stage_local_workspace_response_output`按264B Terminal或416B Source header暂存，仍由原doorbell提交并由原HS owner验证。目标MM本地Source导入尚未接入该入口。


SYSTEM 源端沿原 peer Reply preflight 核 Package 的实际 Source、原 MM producer/keeper、选中 revision/object index、原 grant 和唯一规范 Move descriptor。prepare不消费句柄；仅成功 ProviderReply 的原提交门消费该句柄而不释放引用，并把它交给原BootRuntime单在途记录。deadline或其他终态胜出不授权此Move，不创建本地假caller table。Source的原publication、cache和grant不改变。

输出从原sealed cache经原resident backing逐页读入原TX suffix；没有64KiB临时数组。提交成功才推进下次输出offset，下一块在HS尚保留上一块时得到WouldBlock并保留原offset；末块提交后保留引用，直到原request被HS最终ACK清除，才由原在途owner释放一次。确定读/交付失败沿原失败terminal完成，不恢复已消费的Package句柄。目标MM Import已有当前代码切片，D90/peer death及实际完整导入/最终ACK仍待联测，236/237的mask31下不可达；当前mask63代码仍须后续完整producer和Guest验收，交叉编译与局部Reply测试不构成实际跨VM Source交付证据。


目标MM仍使用原SourceFactory operation、right和八word descriptor。只读子请求7为`[7,0,0,0,0,0,0,0]`；NORMAL当前MM的原gate核真实pending Source6 Invocation、sealed local Assembler及本generation started root，再从protected SourceChunk投影`[sequence,byte_length,root_index]`，无工作严格为全零。它不建Source、不作物理absence证明，也不ACK。数据子请求8编码`[8,sequence,virtual_operation,residency_operation,objectPacked,mapping_id,source_identity,0]`，不含RawHandle；当前代码的Import dispatch复用真实MM namespace/cache birth、逐页写入、完整hash/Seal和实际MM到caller的结果Move；用户MM从原Receive循环推进原Source journal。成功移交与取消后的传输清理仍必须完成原物理/引用门，236/237的mask31下该Source6路径不可达；当前工作树的mask63开启Source6请求，编译和journal模型不计实际跨VM验收。

MM内部记账复用原Source journal和Begin分配/双维charge路径；offer只能选择已由真实MM窗口/heap请求绑定requester的导入Assembler layout，不构造本地Package或ReceivedCallerIdentity。peer sequence独立于业务请求high-water；同sequence重放不再收费，未定peer记录不会被普通后台恢复误作native未定Begin而自动Cancel。原Source创建数据投影已提取共用cache builder，实际创建仍须通过原current-MM namespace birth/reservation门。这些代码与局部测试不证明目标MM导入；236/237的Package peer mask为31，当前工作树mask63尚待完整制品与Guest验收。


Source6的跨VM帧始终不含handle。目标MM完成本地cache/Seal后，把自己的真实Source Move到原caller的本地结果reservation；NORMAL peer TakeResult复用既有attachment-aware prepare/revalidate/commit，仅提交时发布该本地Source handle。copyout预览/失败不提前消费结果或发布handle，重复TakeResult仍是同一object-level one-shot；零附件Raw/Package结果走同一原delivery实现。该接线没有新增公开wire、grant或资源owner，实际跨VM与D90验收仍须Guest证据。

受保护Source响应到达后，NORMAL沿原WaitCore中断同代Ready MM的原SystemMemory Endpoint单源等待；只匹配该provider的source/interests，使用既有Cancelled结果，不发布Endpoint request readiness。MM收到Cancelled后重回原Receive循环，先推进原peer Source journal；导入后的规范失败也沿相同唤醒推进物理关闭。active trap和resumable idle均接入此进度，不依赖provider polling窗口到期，不新增wait source、队列或业务deadline。该接线的实际交付仍以Guest结果为准。
