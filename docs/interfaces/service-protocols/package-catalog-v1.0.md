# Package catalog receipt interface v1

> 历史协议：保留原 C4 固定验收的 revision1/两操作边界。现行接口已硬切至 [v3](package-catalog-v3.0.md)，[v2](package-catalog-v2.0.md) 为中间历史版本；当前 decoder 不接受本版 interface revision。

本接口供同代 bootstrap assembler 读取 Package 已核对的 catalog 验证结果。提供
`DescribeCatalog` 与有界 `ReadCatalogRange`。后者只复制本 provider 已绑定 catalog 的
字节范围，不接受 raw object ID，也不跨 domain。不返回包 record、current trust、Promote
或启动授权。语义沿[十一根实施设计](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)
与[不可变包存储](../../architecture/storage/immutable-package-store.md)；catalog 正文沿
[BootstrapPackageCatalog v1](../storage-formats/bootstrap-package-catalog-v1.0.md)。
发布事实来自独立 machine `CatalogBinding`、真实 revision Ref、winner record ID 与
Ref sequence；服务 journal 只恢复 publication 历史，空 journal 不能否定离线已发布
catalog。shared 持有 wire；system-services 从独立 revision 观察与 `VerifiedCatalog`
编码。Package 五槽 Entry/Ready 已把 DescribeCatalog/ReadCatalogRange Endpoint 写入
grant table（Package grant policy revision 5 / ReadyContract v5）。Native Entry 从 MM 匿名页 heap 分配 catalog、
完整 record 与固定 `MAX_READ_BYTES` mapping scratch；恢复 journal 自身仍是固定容量 BSS。
原一页 owner 窗口只用于逐段传输，不是这些大缓冲的最终存储。Native 在 Ready 前按独立
revision Ref 绑定 catalog，并对当前 Native winners 运行完整 object/provenance 与 profile
验证；另先核所有 Published/Existing 历史闭包。任何检查失败都走 ReadyFailed/D90。
assembler 六槽 consumer 的 catalog 窗口为两页 Ordinary，Range
分块写入 caller-owned 目的地，不加 156KiB BSS。Identity DescribeRecovery 仍是一页；
domain 4 raw 另有一页 Ordinary，不借用本接口槽。Native assembler 在三窗之后走
Identity/recover/Describe/Range/persist：Describe receipt 先核独立 CatalogBinding，
Range 全文重新核长度、ObjectId 与 commitment，再逐项核 receipt 的 action/node 数量和
forest 顺序下的 exact PackageRevision，一致后才持久化并 Ready（assembler grant policy revision 6 / ReadyContract v6）。
receipt 不可用或与正文不一致时不进入 ObjectPut/RefCAS；恢复到匹配的旧 Head 也要重做本代查询。
C4 phase exit 已达：最终验收完成同链新盘、同盘重启、真实 Package/assembler consumer 与故障闭包。出口范围及层级见[最终出口复核](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)和[当前 phase 游标](../../../openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md#1521-当前-phase-游标2026-10-03)。本接口仍只提供两项只读操作；C4 consumer 无用户，未实现运行期用户 Promote、Assembly 激活或普通 `/app`、`/deps` 执行。

## 调用与来源

InterfaceId为`[0x534f53504b474354, 1]`，InterfaceRevision为1，OperationSetId为
`0x534f53504b470001`。该项使用直接Start，要求reply，拒绝delegation与
`origin != current_sender`；接口编号没有内核业务权限含义。

| OperationId | 操作 | inline words | descriptor words | attachment |
| --- | --- | --- | --- | --- |
| 1 | DescribeCatalog | 0 | buffer_offset | 一个Buffer |
| 2 | ReadCatalogRange | 0 | catalog_offset, requested_bytes, buffer_offset | 一个Buffer |

未知operation、revision、额外inline/descriptor/attachment、无效Buffer和offset加窗口
长度溢出都拒绝；所有unused words/handles保持原Receive ABI的零/INVALID约束。Describe
窗口预留 8192 bytes（两页 Ordinary），实际成功长度最多 4736 bytes（最多64个72-byte
node行），且必须整行对齐。Range 的 `requested_bytes` 必须在 1..=8192，成功 inline 为
`[catalog_total, copied]`，只复制已绑定 catalog，offset 越界为 InvalidRequest。

机器合同只向同代bootstrap assembler授予本接口所需Endpoint invoke。Receive adapter在
任何业务查询前检查当前InitialHandleTable/Endpoint绑定、BootRoot/BootServiceSet、
BootGeneration、issuer revision、SYSTEM WorkspaceId/Generation和operation授权。不能
仅凭解码成功或payload中的commitment放行普通User或其它root。provider接收/等待权与
client invoke权分开，沿原机器profile一次生成。CallerPolicy只绑定自身ProcessSelf的
本代BootContext与唯一machine projection选定的assembler角色；零角色或与provider自身
角色相同都拒绝构造。未授权请求返回NotAuthorized且不查catalog、不写output。

Package独立接收机器`CatalogBinding`，不得从本次读盘或本响应派生expected。assembler
解析成功body前必须核对其独立expected的store/ObjectId/长度/commitment。错配是Binding，
不是Success。

## Buffer与回复

Describe需要最多8192-byte窗口，实际返回长度为128 + node_count×72。Range 使用同一
两页 Ordinary 窗口分块复制 catalog 正文；全文接收写入 caller-owned 目的地，不在
assembler 增加 156KiB BSS。attachment使用原 Handle `Borrow`、RW rights、同call
absolute deadline，depth/reserved为0，`operation_budget_ceiling`为1；provider 在实际 `DescribeLocalWindow` 前消费一次 operation。该值与 shared descriptor、machine provider policy 同源。bulk授权另由原
MM/profile绑定`WriteTransferred`、Ordinary class与一次operation。结果放入两页
Ordinary IPC Buffer，不引入长作用域ReadBorrowed cache。

所有回复无attachment。Describe 成功 inline 为 `[written_bytes, 0]`；Range 成功
inline 为 `[catalog_total, copied]`。错误均为 `[0, 0]`。状态编号如下：

| status | 含义 | Describe inline | Range inline |
| --- | --- | --- | --- |
| 0 Success | 完整核对后的 receipt / 一段已绑定 catalog | 200..4736，且 `(bytes-128) % 72 == 0` | total 为 catalog 全文长度，copied≥1 且不超过 requested |
| 1 InvalidRequest | 请求不合法 | 0 | 0 |
| 2 NotAuthorized | 当前调用无权 | 0 | 0 |
| 4 ResourceExhausted | 当前有界资源不足 | 0 | 0 |
| 5 Unavailable | 服务尚未完成核对或无法给出结果 | 0 | 0 |

没有NotFound：catalog要么已按机器expected核对，要么服务不可用。编号3保持未用，避免
与Identity recovery的NotFound混用同一语义。

## 观察正文

little-endian，无对齐填充。Header 128 bytes：

| offset | bytes | 含义 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSPCV01` |
| 8 | 2 | revision = 1 |
| 10 | 2 | header bytes = 128 |
| 12 | 4 | total bytes |
| 16 | 32 | 已认证 raw session store id |
| 48 | 32 | catalog raw ObjectId |
| 80 | 32 | catalog commitment |
| 112 | 8 | catalog 全文长度 |
| 120 | 2 | forest node count，1..64 |
| 122 | 2 | action count，1..node count |
| 124 | 4 | reserved = 0 |

随后 node_count 个 72-byte 行，按 forest 节点顺序：PackageRevision 32、winner record
ID 32、Ref sequence u64。sequence不得为0或`u64::MAX`。revision、winner record ID、
store/ObjectId/commitment必须非零。节点不携带服务 journal phase，也不把 Promote
历史当作发布条件。

成功观察只证明：该机器expected指向的catalog全文已按独立binding核对，且每个forest
node的PackageRevision有独立观察到的 revision Ref（winner record ID 与 Ref sequence）。
它不证明对象闭包、当前trust、assembler代际或LaunchAuthority。
Package 完整对象/claim/record 与当前 trust 验证仍属于 OpenSpec 5.3 的 Ready 前置门；
当前独立工件通过不能作为 5.6 十一根 generation 的启动许可。
