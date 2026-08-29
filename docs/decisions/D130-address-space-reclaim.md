# D90 地址空间回收与逐页擦除（D130）

> 状态：2026-08-29 架构定稿。权威运行语义同时见
> [`architecture/execution/startup-and-exit.md`](../architecture/execution/startup-and-exit.md)
> 与
> [`architecture/system-services/memory-service.md`](../architecture/system-services/memory-service.md)。

| # | 决策 | 理由 |
|---|---|---|
| D130 | D90 的 AddressSpace 回收是内核机械 composite，不依赖仍存活的 SYSTEM MM。PM 只以 exact `(Process, ExitOperation)` 协调推进；唯一 production runtime gate 联合 lifecycle、VM、`ResidentPageAuthority` 与现有 HiveBase resident scrub facet，完成 PTE closure、attachment release、必要的 backing scrub/recycle、root/ASID/AddressSpace generation 回收，并在同一不可失败本地提交中铸造和消费 opaque `AddressSpaceReclaimReceipt` | SYSTEM MM 自身也必须能退出；把回收交回 MM 会产生递归依赖。PM、VU 或普通 IPC 只看进度/完成事实，不应得到可代签物理回收的权威 |
| D130-A | 删除 `ReclaimDomain` 以及 `record_reclaim_receipt(..., AddressSpace)`。HandleTable 不再要求调用方先写一个 raw “已回收”布尔值：外部 IPC/Device 等 typed obligations 完成后，finalize 直接对 exact table 做只读预检并在实际 `close_all` 旁生成完成事实。`CompletionRecord` 保存实际 AddressSpace reclaim fact/digest，不再用 caller-writable bool 表示资源已经释放；不保留兼容入口 | raw enum 只能表达调用者意图，不能证明 PTE、TLB、backing 或 handle observation 的真实变化。实际动作与完成事实必须在同一 authority gate 旁线性化 |
| D130-B | 回收采用 `Frozen|DraftBound|TerminalRollback -> DetachPrepared -> DetachedAwaitingScrub -> Reclaimed`。全地址空间 prepare 先固定全部 resident leaf、exact attachment、映射身份、页权威与 root/ASID closure，任一失败零效果；开始 detach 后不返回可执行状态。scrub 暂时失败时 PTE 已永久关闭、页不可 install/pin/reuse，按相同 page/backing operation exact-idempotent 重试 | 外部 scrub 不能放进不可恢复的大原子事务，但也不能在擦除失败后重新发布旧映射。单向状态机同时保住安全性和可恢复性 |
| D130-C | `AddressSpaceReclaimReceipt` 绑定 exact Process generation、ExitOperation、LifecycleEpoch、AddressSpace generation、translation closure、完整 leaf/attachment set digest、逐 resident-page disposition digest与实际计数。每个 unique page 只有两种合法 disposition：最后一个 attachment 已消失则必须 `ScrubbedAndRecycled`；仍有其它合法 `ReadBorrowed` attachment 则为 `RetainedShared`，并绑定原claims与剩余attachment set。Private/SystemSecret 页不得以 `RetainedShared` 完成 | AddressSpace 退出不等于销毁仍被其它地址空间合法借用的页；反过来，最后引用消失也不能只做 detach 后把旧 bytes 留给下一 owner。分型 disposition 消除了“所有页都擦除”与“共享页被误回收”两个相反错误 |
| D130-D | receipt 不进入 Native ABI、普通 IPC、PM handle table 或可序列化 payload；constructor 只在内核 composite 内可见，并在铸造后立即由 lifecycle 消费。HiveBase 的逐页 `ScrubbedResidentReceipt` 仍是外部 exact-idempotent事实：响应不确定时以同一 `(ResidentPageId, backing operation)` 重试，错误 receipt 不推进 resident generation。kernel crash 不承诺在线恢复，无法证明 closure 时由 HiveBase 保留/quarantine backing | 省去一套 receipt delivery/ack 状态机；丢失 PM 回复只重读 CompletionRecord，不会重做 scrub 或让 PM 持有物理回收 capability |
| D130-E | boot materializer 的 dense journal只可作为 expected-set 约束和 generation rollback 计数来源，不能继续拥有另一套 AddressSpace reclaim authority。已 StartCommit 的 BootRoot rollback与普通进程退出复用 D130 composite；未发布的 Building/Materializing 资源仍走既有 prepublication rollback。SystemSecret、Credential 或 Entropy 不得建立私有 teardown 状态机 | boot journal知道“期望装了什么”，VM/resident/lifecycle authority才知道“现在真实存在什么”。复用一个机械 composite避免普通退出、root rollback和秘密服务退出形成三套相互漂移的回收协议 |

## 线性化与失败边界

一次操作由已有 `(Process ObjectRef, ExitOperationId)` 唯一命名，不再增加第二个公开
operation id。实现可以用有界 scratch 串行化全量 prepare，但 scratch 只是 move-only token
容器，不是长期 authority；`DetachedAwaitingScrub` 的恢复真值必须留在 AddressSpace 与
resident authority 中，不能只在调用栈或 PM 内存中。

```text
Frozen / DraftBound / TerminalRollback
  -> DetachPrepared             # 全 leaf、attachment、root/ASID 只读预检；零效果可放弃
  -> DetachedAwaitingScrub      # 清 PTE + exact-hart fence + release 本 AS attachments
  -> DetachedAwaitingScrub      # 逐个 zero-reference backing exact scrub/recycle；可重试
  -> Reclaimed                  # free empty root、release ASID、推进 AS generation
  -> lifecycle receipt consumed # 与上一项同一本地不可失败提交
  -> Process finalize/Completed # 仍须满足 IPC、Device、Wait、HandleTable 等其它 gate
```

全量 prepare 的 canonical leaf 顺序为 GVA 升序；同一 resident page 可因 alias 出现多条
leaf/attachment记录。逐页 disposition 以 `ResidentPageId(slot,generation)` 排序且每个 unique
page 只出现一次：

- 删除本 AddressSpace 的全部 alias 后 attachment 为零：resident authority把 exact live page
  标成 D90-detached，保存 teardown key与backing operation；此后只有同一 scrub/recycle路径可改变它；
- 删除后仍有 attachment：只有原 claims 为可多方只读的 `ReadBorrowed`、剩余 attachment 全部
  仍由其它 live AddressSpace持有且保持原source/object/security/charge语义与只读权限时，才能记录 `RetainedShared`；
- `Private`、`WriteTransferred`、live DMA pin、bulk custody、install-prepared、device projection或
  无法解释的 attachment组合都不能降格为共享保留。前四项必须先由各自 typed terminal路径闭合，
  完整性漂移则 fail-stop。

`page_set_digest` 至少域分离绑定 Process/Exit/LifecycleEpoch/AddressSpace、每条 leaf 的
GVA、权限、ResidentPageId、MappingId/MappingEpoch与ChargeOwner，以及 resident claims 中的
MemoryObject/object-page、share、`MemorySecurityClass`、SecurityScope、Workspace、source、
resolved backing identity与backing operation。`reclaim_digest` 再绑定 translation closure、
每个 unique page 的 disposition、scrub receipt或剩余 attachment-set digest、actual leaf/
unique/recycled/retained counts，以及最终 AddressSpace generation outcome。digest 是审计和恢复
等值事实，不是 bearer capability；零 digest、重复页、非 canonical顺序或计数不等一律拒绝。

## 实现切片

1. 先删除 raw `ReclaimDomain`/AddressSpace bool 入口，以 host tests 固定 opaque receipt 和
   `CompletionRecord` 的 actual fact；尚未接线时 finalize 必须 fail closed，而不是临时补回 bool。
2. 在 VM/lifecycle/resident authority 间建立全量 effect-free detach prepare；同一页 alias、动态
   mapping、exact-hart shootdown、prepare失败零效果均须覆盖。
3. 加入 `DetachedAwaitingScrub` 与逐页 D90 marker，接 existing HiveBase resident scrub facet；覆盖
   第 N 页失败、错误 operation、回复丢失重试、generation耗尽永久 Retired。
4. 只有 actual root/ASID/AddressSpace slot 已回收后才铸造并消费 receipt，再允许 Process finalize。
5. 将已发布 BootRoot generation rollback改为调用同一 composite并核对 materializer expected-set；
   删除它对 AddressSpace completion 的私有代签路径。
6. production trap/coordinator只暴露 bounded progress/Completed observation；SYSTEM MM、SystemSecret与
   普通应用退出均跑同一机制。完成 host/cross/formal ABI/debt门后，才解除秘密服务 production root阻塞。
