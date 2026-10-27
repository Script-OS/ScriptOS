# Namespace Interface v1.1

> 状态：规范候选，M1 扩展已通过局部 Host codec 与编译检查，完整 Guest 路径待验证。本协议保留首个 SYSTEM ordinary Native content consumer 的只读 Namespace wire，并描述所选 loader 的受限控制扩展。

## 身份与 profile

| 字段 | 值 |
|---|---:|
| InterfaceId | `[0x534f_534e_414d_4553, 1]` |
| InterfaceRevision | `1` |
| OperationSetId | `0x534f_534e_5350_0001` |
| Operation | `Read=1`, `DescribeGrant=2`, `DescribeBinding=3` |
| Capability right | `READ=1` |

此接口只授 Namespace view 的只读字节读取，不授 Action、execute/load、Invoke、Delegate、目录变更、动态 mount 或普通 VFS operation。它服务首 profile 的 immutable `/app` 与 `/deps` 内容。机器/profile source 将为此选定 grant，当前文档固定 wire 语义，不声称 grant producer 已完成。

M1 所选普通 loader 的同一 Namespace view 另有 `ReportHandoff=4`、`LaunchNode=6`、`StopNode=7`。该 loader 的精确初始 rights 为 `READ|REPORT_HANDOFF|LAUNCH_NODE|STOP_NODE=15`；普通内容 consumer 仍只有 `READ=1`。StopNode 使用 inline `[nonzero node_id:u32,nonzero child_epoch:u64]`、零 descriptor words、一个零权 Namespace Borrow；成功 reply `Ok/[nonzero D90_exit,原 child_epoch]` 且无 attachment，失败必须零 inline。Kernel 按原 view/caller/Borrow/endpoint 认证，Assembler 按保留的节点启动事实核 epoch，再通过本地 PM 的原 coordinator 发布 D90。该 reply 不代表 PM completion 已持久消费。

## Read operation

`Read` 为 Start，operation cost 1，单请求 per-origin outstanding 上限 1，delegation depth 0；inline request 精确两 words `[offset:u64,count:u64]`，result inline 上限两 words，descriptor 一个 canonical wire word，request attachments 精确两个 Borrow。operation 没有 Bulk/Device mode；不得把通用 NoBulk 扩为任意双 Borrow，只有 Native25 typed Namespace bridge 可以为此请求放行精确 pair。

Request descriptor 精确 120 bytes：32-byte canonical header、一个 `u64` descriptor word、两个 40-byte Borrow attachment。header/word endian、reserved bits 与唯一 Rust codec 由 Shared Namespace codec 固定。附件0为 immutable Control path Buffer，附件1为 exact invoked Namespace。两 Borrow 均使用这次 Invocation 的同一 BorrowScope 与 nonzero attempt absolute deadline E。path grant 是 `READ`, budget 0, depth 0；Namespace Borrow 的 rights、budget、depth 均为零，deadline 仍为同一 E。附件顺序不可交换。

`count` 必须在 1..=480，`offset + count` 必须 checked 不溢出。path descriptor length 精确等于 path Buffer 实际长度；path 长度 1..=480 bytes，必须为 UTF-8、无 NUL、绝对路径。Read 不接受空路径、相对路径或非法 UTF-8。请求中的 Namespace 是当前 BorrowScope 的 exact target view，不能由调用者提供的另一个 handle 或 descriptor 整数替代。

Provider 对该 path 在 exact retained Namespace view 中解析，再读取 immutable selected object 的 `[offset, min(offset+count, object_len))`。结果只对应当前 Namespace binding 指定的原 node/instance/object index；不得按 bytes、ELF magic、package revision 搜索另一个 package 或替换对象。未存在与不可见统一为 NotVisible。目录、link、ActionView 以及不在选定 content export 的对象均不可读取。

### Reply

业务 status 使用唯一枚举：`Ok=0`、`NotVisible=1`、`InvalidRequest=2`、`Unavailable=3`。Reply 的 inline words 固定两项。

| 结果 | inline | Buffer attachment |
|---|---|---|
| Ok 且 `accepted_count>0` | `[accepted_count, eof(0|1)]` | 一个 immutable Control Buffer Move，rights READ，budget 0，depth 0，E 与本次 attempt 相同，长度精确为 accepted_count |
| Ok 且 EOF、零字节 | `[0,1]` | 无 |
| NotVisible / InvalidRequest / Unavailable | `[0,0]`，status 在业务状态字段 | 无 |

`accepted_count` 不超过 requested count；eof 仅为 0 或 1。零字节、非 EOF 的成功响应无效。错误不能夹带 Buffer 或其它非零字段。Kernel transport status 与上述业务 status 分开编码并保留其既有含义。

Read success Reply 的 Kernel gate 必须看到真实 pending Read invocation、仍存活的 exact Namespace BorrowScope、current revision/provider 与同一个 E；调用端不能用 selector、路径或 payload 自证这些条件。Reply 成功后 Kernel 才消费 result Move 并 terminalize invocation。请求 BorrowScope 在该 terminal commit 中释放。provider 清除本地记录的 request-side borrowed raw，不再次 Close 这些已释放的 Borrow；consumer 仍按自身 HandleTable 中明确 Owned 的 source path/Namespace capabilities 与 request descriptor/Invocation 清理。任何 ambiguous result 都保留原 call 与内存，不得重发或靠 `StaleHandle` 推断已消费。

## Metadata intrinsics

`DescribeGrant` 与 `DescribeBinding` 是 Kernel intrinsic，不是 Namespace IPC request，不使用 `InvocationResultEnvelope`。两者均为 Blocking、无 descriptor、无 attachments，使用 inline request words，返回 `KernelCallSuccess.words:[u64;3]`。

| intrinsic | inline request | deadline | result words |
|---|---|---|---|
| DescribeGrant | `[]` | `(0,0)` marker | `[actual_holder_end_ticks, actual_holder_epoch, call_end_ticks]` |
| DescribeBinding | `[received_call_slot_u32, received_call_generation_u32]` | `(0,0)` marker | `[original_operation_selector, assembly_revision, package_instance]` |

`(0,0)` 只作为这两个 intrinsic 的 deadline marker，不是通用 deadline 许可。Kernel 必须核 actual current time、非零 grant end、epoch、Namespace generation/underlying Endpoint revocation state。DescribeGrant 的前两项描述当前 holder 的有效、可能较窄 grant；第三项与其同 epoch，取 holder end 与当前 now 加 `namespace::MAX_CALL_TICKS`（既有 100_000_000_000 ticks 单次调用窗口）的较小值，不续期、增权或产生新的授权。DescribeBinding 只允许在真实 pending Read 的 exact borrowed Namespace scope 内，以 call slot/generation 从 Kernel 当前表反查 Invocation 与 exact Borrow，不信任用户给定 selector。撤销、expiry、cancel、terminal 或 current revision mismatch 均拒绝。

## Close、deadline 与 Unknown

两个 receiver-side Borrow 与 Read invocation 共享原 Request `BorrowScope`；在 success Reply terminal commit 以前，provider 不得 Close path Borrow 或 Namespace Borrow。success Reply 已 terminalize invocation 并由 Kernel 释放 BorrowScope 后，provider 清除本地记录的两个 Borrow raw，不再次 Close 它们。consumer 侧的 source path/Namespace capabilities 仍是 consumer 自己的 handles，按其真实已知 custody，在 result descriptor 与 invocation cleanup 顺序中关闭；不能把 receiver Borrow raw 与 source handle 混为同一 raw。各项 Close 仅在 Kernel 明确报告仍 owned 时调用，Unknown 保留原 raw/call/phase。

首 consumer 没有 Clock capability。它在实际 Namespace holder grant 上 `DescribeGrant` 同时取得授权期限和本次调用期限 E。Read/Control cursor 固定使用 E，后续各阶段不得把长期授权期限用作 RPC deadline；用于子进程 Move 的 lease end 仍取实际 holder end。provider 对 Read response Buffer、结果 Snapshot 和 Reply descriptor Snapshot 一律使用原 request attempt E。不得刷新为 later-now + window。错误/expiry 不能推断上次 Move 或 Close 是否已发生。

## 首 SYSTEM profile 路径与边界

路径长度上限为 480 bytes，必须 absolute UTF-8 无 NUL。合法 `/deps/<alias>/<object>` 形状最大 327 bytes 完整支持。解析必须逐 component 检验当前节点是目录，再处理 `.` 与 `..`；不得先词法规约跳过普通文件。普通文件后出现 `/.` 或 `/..` 被拒绝为 NotVisible。根上的 `..` clamp 到 root；mount root 的 `..` 返回 namespace 可见父目录，不能进入 backing tree 的隐藏 parent。

首 profile 仅可见七个标准 root：`/app`、`/deps`、`/safe`、`/data`、`/mnt`、`/tmp`、`/bin`。`/safe`、`/data`、`/mnt`、`/tmp` 的空目录仍可见。`/app` 精确保留选定 native self package 的全部 objects；`/deps` 精确保留 direct content edge 的已选 export、所有对象种类及原 manifest index。初始 catalog adapter 保留原 publication/revision 解析，并在同次受检 ordered PackageInput 中捕获原 OwnedPackage index；Namespace provider/checked view 回转阶段禁止按 revision 首查 package，定位依赖该已捕获 locator、独立 source graph 的 node ordinal、package instance 和 original object index。不存在的/transitive/hidden/other-instance/currentHead 对象一律 NotVisible。

任何 visible symlink、非空 state/data/mount 或 nonzero tmp policy 均使该首 profile 在 MM/StartPrepare 前 unsupported。`/bin` 保留原 ActionView，但 Read 不授 Action，也不能通过 ELF magic 声称 exact executable identity。普通 consumer 读前缀用于原 application contract；exact object identity 由被信任的 producer/verifier 按对象关联核对。

## 不变量与验证状态

一个 provider cursor 串行接收单请求，未知调用冻结同一 call、稳定 VA、descriptor/result bytes 和仍 Owned capabilities；不得再次 Receive、Snapshot、Start、TakeResult 或 Reply。实际 resolver/provider、Kernel bridge、metadata 结果与 Close 顺序目前均为**实现候选/待验证**。历史 Host/Kernel/Guest 回执不代签本协议的验证门。
