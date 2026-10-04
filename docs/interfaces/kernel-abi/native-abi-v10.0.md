# ScriptOS Native kernel ABI v10.0

> Versioned normative specification。`KernelABIRevision=10`，不兼容旧 major。
> 可执行 wire 定义：`crates/shared/src/kernel_abi.rs` 与
> `crates/shared/src/memory_control_anonymous.rs`。

本版固定匿名事务的 ACK 与空 Virtual Release。寄存器保存、trap frame、capability、
descriptor、deadline、FaultReceive/FaultReply 及其他未列出的线级条款，
沿用 [v9.1](native-abi-v9.1.md) 对应章节；其中当前 Native revision 一律由 10 取代。
这只是规格的引用关系，ELF requirement、装配、StartCommit 和 trap dispatch 均要求
exact revision 10，不存在 revision 9 decoder、协商或运行时回退。

AuditStream 在本代使用[闭合前缀 checkpoint v1.0](audit-checkpoint-v1.0.md)的接口
revision 2：原 Drain/Wait 继续使用同一唯一 handle，新增 ReadProgress、SealPrefix 和
AcknowledgePrefix。旧 revision 1 不作为本代的替代 decoder。

ByteSource/ByteSink 的 operation 1 使用
[Byte I/O wire v1.0](../service-protocols/byte-stream-v1.0.md) 的 exact register shape 与
typed result；当前 production 没有受权创建者或对象路由，wire 解码不表示可调用。

## MemoryControl op7

仍使用原 Active MemoryControl authority、15-word descriptor 与 3-word observation。
method 保持 `Reserve=1 / Preserve=2 / Decommit=3`；请求除 action 外的字段组成完整
操作键，包括原 operation id、process/address-space generation、reservation、object、
mapping/epoch、GVA/length、page range 与 sealed import digest。ACK、Release 不能改键。

| action | 值 | 允许的 method |
|---|---:|---|
| Prepare | 1 | Reserve / Preserve / Decommit |
| Commit | 2 | Reserve / Preserve / Decommit |
| Abort | 3 | Reserve / Preserve / Decommit |
| Observe | 4 | Reserve / Preserve / Decommit |
| Release | 6 | Reserve |
| Acknowledge | 7 | Reserve / Preserve / Decommit |

`Materialize=5` 仍是 HS 私有动作，不能通过 Native descriptor 请求。
Native op7 的 public `Release` 仅作用于 Reserve；Preserve source 的整段退出 Release
仍由内核 D90 私有路径调用 HS，Native Release 不隐式丢弃页。

observation 的 word0 是非零 operation id，word1 是原 lifecycle epoch。word2：

| 位 | 含义 |
|---|---|
| 0..7 | Prepared=1 / Committed=2 / Aborted=3 / Released=4 / Acknowledged=5 |
| 8..15 | 必须为零 |
| 16..47 | `refunded_resident_pages:u32` |
| 48..63 | `rejection:KernelStatus` |

Prepared、Committed、Released 要求非零 lifecycle epoch 与 Success；Aborted 要求
非 Success rejection。Acknowledged 要求 Success，允许 epoch=0。只有 Committed
可以携带非零 resident refund；Released 与 Acknowledged 的 refund 必须为零。

## ACK 与遗忘边界

ACK 只允许遗忘调用者已经知道的终态结果，不能证明原操作成功，也不能触发退款、
释放页或改变布局。Prepared 与任何未决提交/释放意图都拒绝 ACK。Committed Preserve
仍可能持有页，Committed Reserve 仍拥有布局；内核只记录上游已确认，继续保留原记录。

Aborted、Released、Committed Decommit 在无原页引用后，沿
[WorkspaceMemoryGateway v5.0](workspace-memory-gateway-v5.0.md) 完成 HS ACK，再删除
原 kernel 记录。已确认的 Preserve 在最后一页 Decommit 后成为 Released，由同一
Decommit 的 ACK 恢复路径逐条完成 source ACK；没有第二张回收表或后台队列。
ACK 回复未知时保留记录，重试相同 ACK。开始后续 Release 时，原 Commit 的确认位
必须清除；它不能代替未来 Released 结果的确认。

MemoryControl 的 D90 回收先逐条完成终态 HS ACK，再核对全部原始 operation slot 已清空，
才能越过外层退出门。未知 ACK 保留原槽并保持退出门；不能把终态记录当作已经退休。

被删除的旧 id 若不大于持久高水位，ACK 可以返回 `Acknowledged/epoch=0`。
它只表示此 id 已不能再执行，既不认证已遗忘的 target，也不宣称某次 Commit/Release
成功。未知未来 id 的 ACK 拒绝且不推进高水位。旧 Prepare/Commit/Release 不得复活；
object、mapping 的已消费标识边界同样跨 ACK 保留。

## 空 Virtual Release

Release 使用原 Reserve 的操作键。开始前必须证明精确 Live target、原布局和 view、
无竞争 mutation/pending fault，整个数据区及 guards 没有 PTE、resident object 或
attachment，且同布局没有未完成 Preserve/Decommit。遍历受实际页表池约束，不能按
预留虚拟页数循环。非空区域须先由调用方完成 Decommit。

首次预检明确失败时，Release 返回 `Aborted` observation，原 Reserve 仍 Committed、
额度不变。该观察只拒绝这次 Release；MM 保留对应 client request 的失败结果，不能
把它当作原 Reserve 的 Abort，也不能向 HS ACK 原 live Virtual。

预检通过后，原 fault view 进入 Closing，原 kernel journal 进入 ReleasePending，
布局、guards、额度均保留。任何未知或后续错误都不能转换成 Aborted、重开 view 或
退款。只有 exact HS Released 才移除 view、推进原 runtime slot generation，并返回
Released。中途 D90 冻结可以接续同一 ReleasePending。Released 结果持续可重放，
直到本次释放单独得到 ACK。

## C4 SystemMemory revision 3

C4 服务 revision 为 3，operation set 为 `0x534f534d50520003`；C3 仍使用自身 revision 1。
同一个已认证 caller 的更高合法 request id，明确放弃所有较低终态匿名请求的重放保证，
即使新请求最终未获准入。这里的规则只针对匿名请求；C3 device/bulk/query 序列不变。
需要旧结果的 caller 必须在推进 id 前解决其不确定状态。
Prepared/unknown 不因此删除或退款；MM 只 ACK 已知终态。初始 Committed Reserve
记录继续供布局与缺页定位使用，不能因为重放期限结束而消失。

服务 Release 使用新的 client request id，却沿用原 Reserve 的 kernel/HS operation id。
MM 只在 exact Released 后退还 virtual 与两侧 guards。MM 用 `retire_requested` 标记
被匿名请求序列放弃的终态回复；即使标记的是仍存活的 Committed Reserve，GC 仍保留
Reserve 的布局、fault routing 与 live fact，不因回复退休而删除它。失败 Release 恢复
原 Reserve 的 fault routing；清除失败 Release wrapper 不能复活原 Reserve 的旧回复。
开始新的 Release 时只清除新 Release 回复自己的退休位。失败 Release 不能对仍存活的
原 Reserve 执行终态回收。

wire 固定和 host 测试不等于真实 VS→HS/all-hart 执行。匿名 client grants、Native heap
与十一根整代开放仍以 OpenSpec 中各自的生产证据为准。
