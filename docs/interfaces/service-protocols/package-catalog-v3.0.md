# Package catalog 与不可变输入接口 v3

现行 wire：`shared::package_catalog_service`。原 Package owner 向本代受权 bootstrap assembler 提供 catalog receipt，以及该独立 catalog 内 exact PackageRevision 的不可变输入。五项范围读取复用原 64 KiB Ordinary 窗口；AcquireSource 返回完整不可变对象的唯一 Source 引用。原 Package domain 1 / assembler domain 4 保持各自 owner。机器 `CatalogBinding`、已核对 publication、当前 provenance trust 和真实 revision Ref 决定来源；请求不接受 Raw ObjectId，不授予 Assembly、Action grant、LaunchAuthority 或启动权限。

实现范围见 [F1 2.1.2](../../../openspec/changes/c5-native-application-launch/package-content-input-design.md)。完整 composition、普通 MM Prepared/Start、NORMAL 跨 workspace transport 和完整 M1 仍开放。[v1](package-catalog-v1.0.md) 和 [v2](package-catalog-v2.0.md) 保留历史协议；现行 decoder 只接受 revision3，不协商或解释旧 revision。

## 请求

InterfaceId = `[0x534f53504b474354, 1]`；InterfaceRevision = **3**；OperationSetId = `0x534f53504b470003`。直接 Start、expects reply、无 delegation，`origin == current_sender`；所有操作 inline count 为 0；操作1..5恰有一个 Buffer 附件，操作6无附件。unused words/handles 必须零/INVALID。

所有 descriptor words 为 little-endian u64。`revision[0..4]` 是完整 32-byte PackageRevision 的四个 LE word；这 32 bytes 整体不得全零，单个 word 可以为零。

| OperationId | 操作 | descriptor words（依次） | count |
| --- | --- | --- | --- |
| 1 | DescribeCatalog | buffer_offset | 1 |
| 2 | ReadCatalogRange | catalog_offset, requested_bytes, buffer_offset | 3 |
| 3 | ReadRecordRange | revision[0..4], record_offset, requested_bytes, buffer_offset | 7 |
| 4 | ReadContentRange | revision[0..4], object_index, content_offset, requested_bytes, buffer_offset | 8 |
| 5 | ReadProvenanceRange | revision[0..4], provenance_offset, requested_bytes, buffer_offset | 7 |
| 6 | AcquireSource | revision[0..4], object_index | 5 |

AcquireSource descriptor 为72 bytes（32-byte header + 40-byte words），不接受范围、长度、hash、kind、权限或 caller Buffer。请求的 object_index 仍小于256；实际组件必须非空且不超过1 MiB。

Describe 预留 65536 bytes。所有 Range 的 requested_bytes 为 1..65536，offset+requested、buffer_offset+window 均 checked；Record offset 小于原 PackageRecord 上限 156000，object_index 小于原 manifest 最大对象数 256。具体组件必须存在、offset 必须小于其真实 total；超界为 InvalidRequest。空对象不发 Range，可由已认证 record 中的零长度和 object hash 核对。

Record/content/provenance 查询只允许已绑定 catalog 的 revision；非 catalog revision 在任何 Raw 查询前返回 NotAuthorized。内容 ordinal 指向该 winner record 原 manifest 的 object，不接受 caller 自报 mapping、hash、trust roster 或原始存储地址。

## 授权、验证与复制

Receive adapter 先核本代 sealed BootRoot/BootServiceSet，以及独立机器选定 assembler role。本地 caller 核 SYSTEM workspace ID、subject_primary 与 issuer_revision 所表达的 BootGeneration；M1 NORMAL peer 的 workspace、role 来自同一机器 profile，kernel 通道绑定另核 peer generation 与 sealed caller 身份。provider receive 与 client invoke 权分开，原本地机器 policy 同源批准全部六操作。Package grant policy revision 为 6；assembler grant policy revision 为 8。NORMAL 的机器 import/transport mask 为31，caller policy 接通已批准的操作1..5；AcquireSource6 尚未接入 peer。完整跨 workspace 收发与 B3 仍需真实 Guest 验收。

Package 在 Ready 前核历史成功闭包及当前 winners。每个新的组件查询沿同一原 verifier 重做：真实 session/store、固定 revision Ref 与 publication sequence、完整 record Raw ID/revision、独立当前 provenance trust、全部 record-owned mapping 和 Native/profile gate；选定 content/provenance 再完整遍历到 ObjectVerifier.finish，最后复核同一 publication Ref。请求未覆盖的后缀腐坏也拒绝。范围读取先写 private ≤65536-byte staging，所有检查成功才 Describe caller 的 live Buffer，在没有后续 trap 的区间复制；失败不发布 staging。

assembler 以独立 CatalogBinding 核完整 catalog 与 receipt 顺序，再对每个固定 publication 读完整 record、核 Raw ID/revision，并按 record 中的原 length/hash 读完所有 content/provenance。该完整性核对不构造独立当前 trust、namespace 或 composition evidence；这些是后续 full checker 的另外输入。

## 完整 Source 取得

AcquireSource 在同一次完整 winner/current-trust 校验中保留选中对象的 allocation，复核原 publication Ref 后移交给原 Package producer。它不从已结束的范围读取重建 lease。原 ContentBinding 固定 store、publication、trust epoch、object index/kind/hash/length 和最大映射权限。非 NativeElf 最大权限为 `Read=1`；只有通过原完整 Native/profile 检查的 NativeElf 可为 `Read|Execute=5`。调用者不能提供或扩大这些字段，Source 引用本身也不授予启动权。

producer 使用原 NativeHeap 内唯一 MM client/request stream、同一 query Reply 与 absolute deadline。machine profile key2 对应16页/64 KiB Ordinary ReadBorrowed 窗口，独立于原 Raw profile key1 的 WriteTransferred 窗口。沿原 SourceFactory Begin→逐4 KiB Write→Seal 写入完整已验证对象；末页未使用后缀清零，每页调用的原 Borrow 终结后才能覆盖窗口。MM/HS 原 owner 持有 source、物理 backing 和费用账。

Begin 的 ContentBinding 来自真实 SnapshotControlBuffer，其 READ grant、Borrow attachment 与 NoBulk policy 都固定 budget0/depth0，MM 按 units0 读取不可变控制快照。Write 传递真实 ReadBorrowed bulk Buffer，budget1/depth0，由原 bulk custody 事务终结；MM 按 units1 校验该窗口。两者均保留同 call deadline、当前撤销与真实 Invocation 的授权检查。

精确 Begin 重放核完整 Creation 后观察原 owner，包括 Closing/Closed，不重新创建。后台 Query 发现 Sealed cache 仅剩 keeper 引用时，沿原 factory Cancel 与物理 Close/ACK 淘汰；消费者或 result escrow 仍持有引用时保持原 cache。MM 只依据真实 Closed 退还费用，原 business ACK 仍先于 owner 退休与槽复用。

Seal 后由原 Reply exact Move 转移唯一 owned Source。Move attachment 的 rights/deadline/budget/depth 都为零，表示继承当前实际 grant；不另 mint 引用。Prepare 后重验同一 Source capability/slot/generation、Invocation escrow、caller reservation 与原 current-MM/Package keeper/grant。调用者通过原 TakeResult 取得结果。

Begin/Write/Seal 或 InvocationClose 未知时，actual Package 回调在返回 allocating checker 的 `?`/Drop/clear 前进入原 fail/D90，保留同一选中 allocation、query guard、MM pending/Invocation/Buffer 和费用。已知 Reply 拒绝关闭原本地 Source 后仍沿原 fatal 收尾；未知 Reply custody 保留原引用。fatal 不能证明死亡结算。Package keeper 关闭后，存活 MM 在原 Receive 中有限轮转查询未结算 Building/Sealed 记录；Closed 观察只返还一次业务费用，原 ACK 成功后才允许物理 owner 退休。真实死亡与物理 ACK 联合验收仍见原3a任务。

## 有界工作与内存边界

机器在原 system_boot owner 固定每 query：content+provenance aggregate ≤1 MiB、provenance ≤64 KiB、实际 Raw Endpoint Start 尝试≤2048。读取 record 后、任何 mapping/大对象分配前，以 checked 加法核 aggregate；计数在实际 Start 时扣1，descriptor/Snapshot准备失败不扣，已执行的拒绝尝试不退款。Raw内部的Block工作由原Raw provider独立计数，不在Package重复预扣最坏重试。绝对deadline沿原请求；record 156000-byte ceiling 不代表整包 closure 上限。三项进入 Package Ready 摘要。

每次嵌套 Raw 调用核同一 outer absolute deadline/epoch，inner end 不晚于 outer end；有限 grace 只 reap 同一已取消 Invocation。assembler 一次完整 machine-catalog input 检查共享一个 absolute end 与 32768 次实际 Package invocation 计数，后者进入 assembler Ready 摘要。该计数不是 CPU work meter、整图配额或最大 workload 的 guest 时间验收。

当前 Native GlobalAlloc 仅在 Package 已 Ready、query binding 存在且原 MM stream/local backing 均 quiescent 时，允许已核准的 typed allocation refusal 返回 null，沿 fallible reserve 传递 Capacity。Commit 容量拒绝须已 Close 原 Invocation 并 exact abort；取消/超期须证明整个 request 从未 Start、owned snapshot Close 成功并 exact abort。其余 heap 错误仍进入 fail_heap，pending/unknown/Close 失败保留 custody。

同一 query 的 MM backing 绑定 outer absolute end/epoch 与 ABI17 OWN_GUARD；业务调用不越过该 end，有限 grace 只收束原 request。query Drop 复用原 free-only dealloc，保留 committed backing 供下一 query 使用；Ready 前未绑定 query 的 bootstrap policy 保持。已确认无新 Invocation outstanding 的 Raw outer clock 超期/epoch 错配可结束当前请求；未知 Kernel/Protocol/terminal custody 保持 fail-stop。实现及 host 边界见 [package-query-memory-lifecycle](../../../openspec/changes/package-query-memory-lifecycle/tasks.md)，真实 Native 容量拒绝、caller Buffer 与随后同 provider 可服务仍由其 2.2/2.3 验收。

## Buffer 与回复

操作1..5的附件沿原 Handle Borrow、RW rights、同 call deadline、operation_budget_ceiling=1、depth/reserved=0；bulk profile 为 Ordinary / WriteTransferred / ReturnOnAnyTerminal。DescribeLocalWindow 消耗该一次 operation。原 Raw owner window 与 Package/assembler private heap scratch不作为 caller Buffer 的 cache。

AcquireSource 请求使用 NoBulk、5个 descriptor words、0附件、最多一个 outstanding。Package Ready 合同 C4 v10 / M1 v11 纳入这项规则与 key2 Source 窗口。成功回复 inline 为 `[byte_length, maximum_permissions]`，length 为1..1 MiB，权限只允许1或5，恰有一个 result attachment 且恰交付一个 `HandleType::Source`，Buffer复制字节为0。非成功回复 inline `[0,0]` 且无附件；缺失/多余 Source、错误 handle kind 或 writable 权限均拒绝。

操作1..5的回复无附件。Describe Success 为 `[written_bytes, 0]`；所有 Range Success 为 `[complete_component_length, copied]`，copied≥1 且不超过 requested 或剩余长度。Record total≤156000，Catalog total≤154532；content/provenance 的 wire total 为 u64，机器 aggregate 准入属于 provider policy，不能从回复自导。

| status | 含义 | inline |
| --- | --- | --- |
| 0 Success | 完整验证后 receipt、组件范围或完整 Source | 如上 |
| 1 InvalidRequest | 请求/组件范围不合法，或已确认 quiescent 的 outer end失效 | [0,0] |
| 2 NotAuthorized | caller 或 catalog revision 未受权 | [0,0] |
| 4 ResourceExhausted | 独立有界字节/调用准入不足，或上述已核准的 query allocation refusal | [0,0] |
| 5 Unavailable | 尚未绑定，或真实来源损坏/不可用 | [0,0] |

没有 NotFound，编号3未用。此表描述当前实现分支，host Capacity 不证明真实 Native 内存拒绝与服务恢复；其验收仍开放。

## 观察正文

Describe body 保持原 `SOSPCV01` / body revision1，独立于新的 interface revision3：128-byte header 后按 forest 顺序附 node_count 个72-byte行。header 字段、reserved、store/catalog ObjectId/commitment/byte_length 与 [v1正文表](package-catalog-v1.0.md#观察正文)相同。每行仍是 PackageRevision32、winner record ID32、Ref sequence u64；sequence非0且非u64::MAX。Describe body只表达已独立绑定的 catalog/publication 观察，不自证完整 composition 或执行权。

## 验收边界

本协议定义实际 Package Source producer 与回复接线，不证明 assembler 已将 Source 转交普通 target，也不证明普通 Building AS Begin/Query/Cancel、Prepare/Move、Start 或实际死亡已完成。Host 回归、RV64 编译、链接后的 Native 原预算以及真实 Guest 请求分别验收；完整 [2.1y.3a/F1/F2/M1](../../../openspec/changes/c5-native-application-launch/tasks.md) 保持开放。核心 Source 引用与 Close 边界见 [Native ABI17](../kernel-abi/native-abi-v17.1.md)。
