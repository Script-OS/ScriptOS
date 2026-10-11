# Package catalog 与不可变输入接口 v2

> 历史协议：本页记录 revision2/五操作的中间版本；现行接口为 [v3](package-catalog-v3.0.md)，当前 decoder 不接受 revision2。下文保留当时的实现边界。

当时 wire：`shared::package_catalog_service`。原 Package owner 向本代受权 SYSTEM bootstrap assembler 提供 catalog receipt，以及该独立 catalog 内 exact PackageRevision 的不可变输入。原两页 Ordinary 窗口和原 Package domain 1 / assembler domain 4 保持各自 owner。机器 `CatalogBinding`、已核对 publication、当前 provenance trust 和真实 revision Ref 决定来源；请求不接受 Raw ObjectId，不授予 Assembly、Action grant、LaunchAuthority 或启动权限。

实现范围见 [F1 2.1.2](../../../openspec/changes/c5-native-application-launch/package-content-input-design.md)。完整 composition、普通 MM Prepared/Start、NORMAL 跨 workspace transport 和完整 M1 仍开放。[v1](package-catalog-v1.0.md) 保留原 C4 固定验收的历史协议；现行 decoder 拒绝其 interface revision，不提供兼容解释。

## 请求

InterfaceId = `[0x534f53504b474354, 1]`；InterfaceRevision = **2**；OperationSetId = `0x534f53504b470002`。直接 Start、expects reply、无 delegation，`origin == current_sender`；所有操作 inline count 为 0，恰有一个 Buffer 附件。unused words/handles 必须零/INVALID。

所有 descriptor words 为 little-endian u64。`revision[0..4]` 是完整 32-byte PackageRevision 的四个 LE word；这 32 bytes 整体不得全零，单个 word 可以为零。

| OperationId | 操作 | descriptor words（依次） | count |
| --- | --- | --- | --- |
| 1 | DescribeCatalog | buffer_offset | 1 |
| 2 | ReadCatalogRange | catalog_offset, requested_bytes, buffer_offset | 3 |
| 3 | ReadRecordRange | revision[0..4], record_offset, requested_bytes, buffer_offset | 7 |
| 4 | ReadContentRange | revision[0..4], object_index, content_offset, requested_bytes, buffer_offset | 8 |
| 5 | ReadProvenanceRange | revision[0..4], provenance_offset, requested_bytes, buffer_offset | 7 |

Describe 预留 8192 bytes。所有 Range 的 requested_bytes 为 1..8192，offset+requested、buffer_offset+window 均 checked；Record offset 小于原 PackageRecord 上限 156000，object_index 小于原 manifest 最大对象数 256。具体组件必须存在、offset 必须小于其真实 total；超界为 InvalidRequest。空对象不发 Range，可由已认证 record 中的零长度和 object hash 核对。

Record/content/provenance 查询只允许已绑定 catalog 的 revision；非 catalog revision 在任何 Raw 查询前返回 NotAuthorized。内容 ordinal 指向该 winner record 原 manifest 的 object，不接受 caller 自报 mapping、hash、trust roster 或原始存储地址。

## 授权、验证与复制

Receive adapter 先核本代 sealed BootRoot/BootServiceSet、SYSTEM workspace ID、subject_primary 与 issuer_revision 所表达的 BootGeneration，以及独立机器选定 assembler role；此处没有额外的 workspace-generation 字段核对。provider receive 与 client invoke 权分开，原机器 policy 同源批准全部五操作。Package grant policy revision 为 6；assembler grant policy revision 为 8。NORMAL 的机器 import/transport shape 同步五操作，不代表当前 SYSTEM-only CallerPolicy 已授权真实 peer，也不关闭 B3。

Package 在 Ready 前核历史成功闭包及当前 winners。每个新的组件查询沿同一原 verifier 重做：真实 session/store、固定 revision Ref 与 publication sequence、完整 record Raw ID/revision、独立当前 provenance trust、全部 record-owned mapping 和 Native/profile gate；选定 content/provenance 再完整遍历到 ObjectVerifier.finish，最后复核同一 publication Ref。请求未覆盖的后缀腐坏也拒绝。先写 private ≤8192-byte staging，所有检查成功才 Describe caller 的 live Buffer，在没有后续 trap 的区间复制；失败不发布 staging。

assembler 以独立 CatalogBinding 核完整 catalog 与 receipt 顺序，再对每个固定 publication 读完整 record、核 Raw ID/revision，并按 record 中的原 length/hash 读完所有 content/provenance。该完整性核对不构造独立当前 trust、namespace 或 composition evidence；这些是后续 full checker 的另外输入。

## 有界工作与内存边界

机器在原 system_boot owner 固定每 query：content+provenance aggregate ≤1 MiB、provenance ≤64 KiB、实际 Raw business invocation ≤2048。读取 record 后、任何 mapping/大对象分配前，以 checked 加法核 aggregate 与保守 work floor；每次真实 Raw 调用消耗同一计数，短复制不能无限重试。record 156000-byte ceiling 不代表整包 closure 上限。三项进入 Package Ready 摘要。

每次嵌套 Raw 调用核同一 outer absolute deadline/epoch，inner end 不晚于 outer end；有限 grace 只 reap 同一已取消 Invocation。assembler 一次完整 machine-catalog input 检查共享一个 absolute end 与 32768 次实际 Package invocation 计数，后者进入 assembler Ready 摘要。该计数不是 CPU work meter、整图配额或最大 workload 的 guest 时间验收。

当前 Native GlobalAlloc 仅在 Package 已 Ready、query binding 存在且原 MM stream/local backing 均 quiescent 时，允许已核准的 typed allocation refusal 返回 null，沿 fallible reserve 传递 Capacity。Commit 容量拒绝须已 Close 原 Invocation 并 exact abort；取消/超期须证明整个 request 从未 Start、owned snapshot Close 成功并 exact abort。其余 heap 错误仍进入 fail_heap，pending/unknown/Close 失败保留 custody。

同一 query 的 MM backing 绑定 outer absolute end/epoch 与 ABI14 OWN_GUARD；业务调用不越过该 end，有限 grace 只收束原 request。query Drop 复用原 free-only dealloc，保留 committed backing 供下一 query 使用；Ready 前未绑定 query 的 bootstrap policy 保持。已确认无新 Invocation outstanding 的 Raw outer clock 超期/epoch 错配可结束当前请求；未知 Kernel/Protocol/terminal custody 保持 fail-stop。实现及 host 边界见 [package-query-memory-lifecycle](../../../openspec/changes/package-query-memory-lifecycle/tasks.md)，真实 Native 容量拒绝、caller Buffer 与随后同 provider 可服务仍由其 2.2/2.3 验收。

## Buffer 与回复

附件沿原 Handle Borrow、RW rights、同 call deadline、operation_budget_ceiling=1、depth/reserved=0；bulk profile 为 Ordinary / WriteTransferred / ReturnOnAnyTerminal。DescribeLocalWindow 消耗该一次 operation。原 Raw owner window 与 Package/assembler private heap scratch不作为 caller Buffer 的 cache。

所有回复无附件。Describe Success 为 `[written_bytes, 0]`；所有 Range Success 为 `[complete_component_length, copied]`，copied≥1 且不超过 requested 或剩余长度。Record total≤156000，Catalog total≤154532；content/provenance 的 wire total 为 u64，机器 aggregate 准入属于 provider policy，不能从回复自导。

| status | 含义 | inline |
| --- | --- | --- |
| 0 Success | 完整验证后 receipt 或组件范围 | 如上 |
| 1 InvalidRequest | 请求/组件范围不合法，或已确认 quiescent 的 outer end失效 | [0,0] |
| 2 NotAuthorized | caller 或 catalog revision 未受权 | [0,0] |
| 4 ResourceExhausted | 独立有界字节/调用准入不足，或上述已核准的 query allocation refusal | [0,0] |
| 5 Unavailable | 尚未绑定，或真实来源损坏/不可用 | [0,0] |

没有 NotFound，编号3未用。此表描述当前实现分支，host Capacity 不证明真实 Native 内存拒绝与服务恢复；其验收仍开放。

## 观察正文

Describe body 保持原 `SOSPCV01` / body revision1，独立于新的 interface revision2：128-byte header 后按 forest 顺序附 node_count 个72-byte行。header 字段、reserved、store/catalog ObjectId/commitment/byte_length 与 [v1正文表](package-catalog-v1.0.md#观察正文)相同。每行仍是 PackageRevision32、winner record ID32、Ref sequence u64；sequence非0且非u64::MAX。Describe body只表达已独立绑定的 catalog/publication 观察，不自证完整 composition 或执行权。
