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
| D130-F | `RetainedShared` 必须由同一个 kernel mutation gate 逐 owner 核验 exact lifecycle state、AddressSpace generation、当前 `KernelMappingView`、resident PTE、attachment 与 `MemorySecurityClass`。`ResidentAttachment.mapping_epoch` 只表示内核实际安装的 `KernelMappingView.epoch`，绝不表示 `MappingRecord.generation`；初始 sealed mapping 也必须先注册 kernel view、取得非零 epoch，再建立 attachment/PTE | sealed layout generation 不能证明后来仍在执行的 mapping view；若允许初始映射复用 layout generation、动态映射使用 view epoch，D130 会把同一字段按两种语义解释，stale/revoked view 便可能被误认成合法剩余 owner |
| D130-G | 唯一production `FaultDispatchAuthority`从kernel aggregate初始化时就持有view/epoch registry，但fault-reply MAC key初始为`Unarmed`。BootWired初始view与exact Thread owner登记不依赖key，且其fault只能形成bootstrap invariant failure；只有受信approved boot entropy一次性装载nonzero key以后，ServicePager route、可派发Thread状态、dispatch和reply capability才可启用。key不能由bundle字段、退化布局seed、SYSTEM MM payload或测试常量派生，也不能re-arm | BootWired PM/MM/Entropy必须先于普通pager运行；若构造authority本身要求已有Entropy service，就形成启动环。反过来，无密钥继续派发会把one-shot reply降成可猜bearer。把两者作为同一owner的正交相位，既不增加第二个dispatcher，也不放宽认证边界 |
| D130-H | initial view注册使用kernel-private线性事务：`Staged -> Unpublished -> Published`。Staged一次校验整个AddressSpace的canonical MappingId序列并分配不复用的nonzero epoch；只有持有exact move-only token的materializer能读取对应view用于resident/PTE prepare。全部页准备完成后先提交为Unpublished，再按view epoch发布attachment/PTE；StartCommit先做无副作用publish preflight，auxiliary gate再以不可失败、错配即kernel fail-stop的commit消费lease、发布route并绑定exact首Thread。Staged commit/abort与Unpublished rollback同样必须在消费唯一token/lease前完成全量重查，之后不返回可恢复错误。任一pre-StartCommit失败必须先撤PTE/attachment，再消费同一lease删除view；同一AddressSpace generation可以重试，但必须沿用更高epoch。已Published只能走D90；后续Thread只能在Published ServicePager下继承首发布时固定的exact process、LifecycleEpoch与FaultOrigin，不能形成第二条首发布旁路 | 立即把半成品view当Registered会给失败路径留下假运行态；等到PTE以后才分配epoch又迫使attachment伪造layout generation。三相事务给prepare、物化和StartCommit各一个明确线性点，并把回滚权限制在尚未发布的exact root；generation floor允许跳过从未进入fault owner的失败代际，同时区分可重试的prepublication abort与禁止同代复用的D90 release；线性权威消费不能依赖调用方在错误返回后凭空恢复已经move走的唯一令牌 |
| D130-I | materializer只在页准备期持有Staged token；转成Unpublished以后，每个root的唯一lease立即按root index move进`BootGenerationLedger`。ledger只承担跨materializer退休的boot orchestration ownership，不能复制、查询或从digest重建view；PM、MM、post-MM root StartCommit与prepublication rollback都消费这里的同一种lease。lease移交后的prepublication rollback不再依赖materializer私有journal：它复用D130的全AddressSpace只读核对、PTE closure和resident detach机械原语，但仍属于`DraftBound|InitialLayoutSealed`事务，不得伪造`Published`、Process `Reclaiming`或D90 receipt。PTE/attachment撤下时，零引用页必须进入现有`DetachedAwaitingScrub`恢复真值并绑定稍后`StartFailed`使用的exact ExitOperation，不能因为VM已经变空而丢失scrub owner；随后同一lease交回fault owner，typed `StartFailed`提交同一termination identity，正式D90只续跑既有scrub cursor并释放root/ASID。`ResidentAttachment.mapping_epoch`切换为view epoch的生产提交必须同时闭合三条StartCommit、全部prepublication rollback、D130 exact-view观察与最终fault-domain release；不按root或启动阶段保留旧语义旁路 | post-MM root启动时materializer已经退休，把lease留在materializer会丢失唯一发布/回滚权；分别为PM/MM/later-root保存又会制造多套boot journal。底层detach算法可以复用，但把未发布root强行送进Published/Reclaiming会凭空制造Thread/fault publication事实；反过来，只清PTE和attachment又会让待scrub页脱离空VM扫描。一个既有detached状态同时保存恢复真值，不需要第二份journal。只改attachment而保留旧reclaim比较会直接破坏D90，只发布view而不接release则永久占住AddressSpace generation |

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
  仍由其它 D90-owned `DraftBound|Live|Frozen` AddressSpace持有且保持原
  source/object/security/charge语义与只读权限时，才能记录 `RetainedShared`。
  这里的 owner 存活指 exact AddressSpace generation 仍由 D90 管理，不是要求进程仍处于
  `ProcessLifecycle::Live`；其它共享 owner 已 `Frozen` 仍是合法的；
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

## production composite 的所有权与执行形态

composite 是 `ProductionRuntimeAuthority` 内的窄联合事务，不是新的全局服务或
whole-owner accessor。lifecycle 是唯一能从 exact `Reclaiming` exit record 铸造
move-only `PreparedAddressSpaceReclaim` 的 authority；该 token 绑定 Process generation、
ExitOperation、LifecycleEpoch、AddressSpace generation、root、ASID 与初始 layout closure，
不得从 PM 提供的 raw id 或序列化 payload 恢复。token 也不得写回
AddressSpace slot、PM 状态或任何可重放 journal；一旦这次短 mutation gate 结束，后续恢复
只能从 `DetachPrepared` / `DetachedAwaitingScrub` 的持久事实继续，不能回放旧 prepare
plan。production gate 只借用 lifecycle/VM、
resident authority 和最小 HiveBase scrub facet 这些互不重叠字段，不对外暴露它们的
可变引用。

prepare 到本地 detach 共用一次短的 kernel mutation gate。该 gate 同时关闭目标
AddressSpace、全部 remaining-owner AddressSpace 和候选共享页相关的 VM/resident 变更；
不能只依赖单核 `&mut` 借用来代表多 hart 上的并发闭包。目标 AddressSpace 必须
已不可执行，其 stale translation observation 在清 PTE 时做 exact-hart closure；remaining owner
的只读 PTE 不被修改，可继续执行，不需要为 D130 停机或退出 active hart。
持有 gate 时完成两个有界扫描：

1. 以 GVA 升序扫描 VM leaf，固定 translation、permission、mapping identity、
   resident identity 与 leaf digest；
2. 以 `ResidentPageId(slot,generation)` 升序扫描页权威，证明 VM leaf multiset 与
   目标 AddressSpace attachments 精确相等。如果页在删除目标 attachments 后仍有
   借用，还必须证明每个剩余 owner 都是 exact `DraftBound|Live|Frozen`
   AddressSpace，其 GVA leaf 仍只读地映射同一 page，且
   source/object/security/charge 语义未漂移。`Frozen` 必须允许，否则两个共享只读页的
   进程同时退出会相互等待。`Building|InitialLayoutSealed` 仍属于 prepublication
   teardown authority，不得借 D130 保留；`TerminalRollback` 按契约应已无 leaf/attachment，
   任何残留都是完整性漂移。

剩余 owner 的证明必须读取 kernel aggregate 中已安装的 exact `KernelMappingView`，不能只读
`SealedLayout`，也不能在 D90 期间向 SYSTEM MM 发 RPC。对每个 attachment，gate 必须按 exact
AddressSpace、`MappingId`、`KernelMappingView.epoch` 与 GVA 找到 active view，核对 view 的
object page、share mode、`MemorySecurityClass`、SecurityScope、Workspace、ChargeOwner 与最大权限，
再核对 VM 中仍存在指向同一 `ResidentPageId` 的只读 PTE。`Reserved` view、epoch 不同、class
缺失或漂移、只有 attachment 没有 PTE、只有 PTE 没有 attachment，均不能形成
`RetainedShared`。目标 AddressSpace 与全部候选 remaining owner 必须在一次全有或全无的 D130
mutation reservation 中重查；remaining owner 可继续运行，但其 mapping/revoke/install 事务在该短
gate 内不得并发提交。

两次扫描证明的是 canonical multiset 完全相等，不是“各自看起来都差不多”。duplicate leaf、
duplicate attachment、foreign attachment、alias 计数不平、canonical 顺序漂移、layout seal
与当前 leaf 事实不一致，都必须在第一项 PTE effect 之前拒绝。

这两次扫描只形成绑定 canonical digest 和 actual counts 的 move-only plan，不保留
`MAX_LEAVES` 份页事实副本。在同一 mutation gate 内重查 plan 后，lifecycle 先持久化
`DetachPrepared` identity/digest/counts，再以同样的 canonical 顺序清除 PTE、完成
exact-hart fence，并按 unique page 撤销目标 AddressSpace 的全部 alias attachments。
所有可拒绝的结构检查必须在第一项 PTE 效果前完成；效果开始后本地路径不再返回
可恢复 error，出现与 plan 不一致的内核状态必须 fail-stop。

本地 detach 完成后立即释放短 mutation gate，不在其内等待 HiveBase。
AddressSpace 记录保留 teardown key、page-set digest、已累积 disposition digest、
actual/remaining counts 与规范化 progress cursor；每个需要擦除的 resident slot 保留
exact `Detached` fact。bounded progress 每次只处理按 `ResidentPageId` 排序的下一页：
在收到匹配的 scrub receipt 前不改变 resident generation；消费 receipt、推进页
generation 与更新 AddressSpace accumulator 属于同一个本地不可失败提交。因此
response 丢失只会重发同一 request，不会重复计数或丢失恢复真值。

最后一个 detached page 完成后，composite 重查累积 digest/counts 和空 root，
再以一个本地不可失败提交释放 root、ASID 并推进 AddressSpace slot generation。
generation 耗尽导致 slot `Retired`也是合法的 closure outcome，不得因无法复用而恢复旧
AddressSpace。move-only `AddressSpaceReclaimReceipt` 在这个 gate 内铸造并立即被
lifecycle 消费；对外只留 `CompletionRecord` 中的实际事实。

## 实现切片

1. 先建立不可由其它 crate module 伪造的 resident detach/scrub/recycle 原语、effect-free
   zero-reference prepare、短本地 detach 与有界 scrub progress；这些原语在共享 owner proof
   尚未闭合时不得获得 production caller。
2. **已完成（2026-08-30）**：无兼容硬切 `MemorySecurityClass` 的唯一 closed enum 与完整身份链：RootImagePlan、
   `MappingRecord`、`KernelMappingView`、resident claims/handle integrity、boot memory import 和
   所有直接解释class或changed child receipt的 canonical digest已经在同一切片显式携带class并换域；
   旧decoder/domain已删除，禁止用缺省 `Ordinary` 过渡。直接逐项编码class的
   `AddressSpaceReclaimLeafSet`、`AddressSpaceReclaimResidentSet`和
   `AddressSpaceDetachedResidentSet`同步升v2；只转运opaque child digest且schema未变的
   PageSet/Prepared/ScrubProgress envelope保持v1。
3. 把 `FaultDispatchAuthority` 纳入唯一 production aggregate，按D130-G/H完成unarmed reply-key、
   staged/unpublished/published initial view事务，并统一 initial/dynamic view 的kernel-minted nonzero
   epoch。materializer、StartCommit与prepublication rollback必须消费同一线性lease；不得为BootWired伪造
   PagerBinding，也不得让unpublished view进入fault routing。随后建立 D130 专用的全有或全无 mutation reservation 和上述
   remaining-owner proof；同一页 alias、动态 mapping、外部 `ReadBorrowed` owner、exact-hart
   closure 和 prepare 失败零效果均须覆盖。
4. 加入 `RetainedShared` disposition 与 canonical remaining-owner digest；覆盖 active/frozen
   remaining owner、多个 owner 同时退出、stale/revoked/reserved view、class 漂移、PTE/attachment
   单边残留和 duplicate alias。新路径在完成前不接 production trap，也不为旧入口增加
   compatibility switch。
5. 在一个原子切换中，将 production D90 coordinator 改为只按 exact Process/Exit 驱动
   composite，并同时删除 raw `ReclaimDomain`、caller-writable AddressSpace/HandleTable bool
   及旧 `record_reclaim_receipt` 路由。HandleTable 在该切换中以 actual `close_all` fact取代
   raw receipt；不允许两条 production dispatcher 并存。
6. 只有 actual root/ASID/AddressSpace slot 已回收后才铸造并消费 receipt，再允许 Process finalize。
7. 将已发布 BootRoot generation rollback改为调用同一 composite并核对 materializer expected-set；
   删除它对 AddressSpace completion 的私有代签路径。
8. production trap/coordinator只暴露 bounded progress/Completed observation；SYSTEM MM、SystemSecret与
   普通应用退出均跑同一机制。完成 host/cross/formal ABI/debt门后，才解除秘密服务 production root阻塞。
