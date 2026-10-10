# D90 地址空间回收与逐页擦除（D130）

> 状态：2026-08-29 架构定稿。权威运行语义同时见
> [`architecture/execution/startup-and-exit.md`](../architecture/execution/startup-and-exit.md)
> 与
> [`architecture/system-services/memory-service.md`](../architecture/system-services/memory-service.md)。

| # | 决策 | 理由 |
|---|---|---|
| D130 | D90 的 AddressSpace 回收是内核机械 composite，不依赖仍存活的 SYSTEM MM。PM 只以 exact `(Process, ExitOperation)` 协调推进；唯一 production runtime gate 联合 lifecycle、VM、`ResidentPageAuthority` 与现有 HiveBase resident scrub facet，完成 PTE closure、attachment release、必要的 backing scrub/recycle、root/ASID/AddressSpace generation 回收，并在同一不可失败本地提交中铸造和消费 opaque `AddressSpaceReclaimReceipt` | SYSTEM MM 自身也必须能退出；把回收交回 MM 会产生递归依赖。PM、VU 或普通 IPC 只看进度/完成事实，不应得到可代签物理回收的权威 |
| D130-A | 删除 `ReclaimDomain` 以及 `record_reclaim_receipt(..., AddressSpace)`。HandleTable 不再要求调用方先写一个 raw “已回收”布尔值。Published D90 在外部 IPC/Device 等 typed obligations 完成后，对 exact table 做只读预检并在实际 `close_all` 旁生成完成事实；`UnpublishedRollback` 则要求更早的 typed producer/table-abort 事务已经把 table 变为 quiescent，final-release 只核对 exact pre/post snapshot，禁止再调用 generic `close_all` 猜测释放剩余对象。`CompletionRecord` 保存 kernel-minted `AddressSpaceClosureFact`，其 kind 只能是 `PublishedD90` 或 `UnpublishedRollback`，不再用 caller-writable bool 表示资源已经释放；不保留兼容入口 | raw enum 只能表达调用者意图，不能证明 PTE、TLB、backing 或 handle observation 的真实变化。实际动作与完成事实必须在同一 authority gate 旁线性化；分型 closure fact 又避免把从未发布的 BootRoot 伪装成正式 D130 reclaim，也避免 generic object access 静默遗漏 Endpoint、handoff、MemoryControl 或 device 等 typed reference |
| D130-B | production 已发布回收只采用 `Process Reclaiming + AddressSpace Frozen + fault Frozen -> DetachPrepared -> DetachedAwaitingScrub -> Reclaimed`。全地址空间 prepare 先固定全部 resident leaf、exact attachment、映射身份、页权威与 root/ASID closure，任一失败零效果；开始 detach 后不返回可执行状态。scrub 暂时失败时 PTE 已永久关闭、页不可 install/pin/reuse，按相同 page/backing operation exact-idempotent 重试。`DraftBound|InitialLayoutSealed|TerminalRollback`只属于prepublication cleanup，不能铸造D90 receipt或Published `RetainedShared`；它们完成同样真实的attachment/backing/root/ASID closure后只能产生`UnpublishedRollback` closure fact。未发布进程自己的最后引用仍须scrub；由Package Store或其它长作用域owner持有的immutable `ReadBorrowed` backing只记录分型`ReleasedBorrow`并撤本地attachment，不能被误擦除 | 外部 scrub 不能放进不可恢复的大原子事务，但也不能在擦除失败后重新发布旧映射。单向状态机同时保住安全性和可恢复性；拆开未发布清理与正式D90，避免凭空制造已发布/fault-frozen事实，同时不允许StartFailed以“从未运行”为理由泄漏地址空间资源或销毁外部owner的不可变页 |
| D130-C | `AddressSpaceReclaimReceipt` 绑定 exact Process generation、ExitOperation、LifecycleEpoch、AddressSpace generation、translation closure、完整 leaf/attachment set digest、逐 resident-page disposition digest与实际计数。每个 unique page 只有两种合法 disposition：最后一个 attachment 已消失则必须 `ScrubbedAndRecycled`；仍有其它合法 `ReadBorrowed` attachment 则为 `RetainedShared`，并绑定原claims与剩余attachment set。Private/SystemSecret 页不得以 `RetainedShared` 完成 | AddressSpace 退出不等于销毁仍被其它地址空间合法借用的页；反过来，最后引用消失也不能只做 detach 后把旧 bytes 留给下一 owner。分型 disposition 消除了“所有页都擦除”与“共享页被误回收”两个相反错误 |
| D130-D | receipt 不进入 Native ABI、普通 IPC、PM handle table 或可序列化 payload；constructor 只在内核 composite 内可见，并在铸造后立即由 lifecycle 消费。HiveBase 的逐页 `ScrubbedResidentReceipt` 仍是外部 exact-idempotent事实：响应不确定时以同一 `(ResidentPageId, backing operation)` 重试，错误 receipt 不推进 resident generation。kernel crash 不承诺在线恢复，无法证明 closure 时由 HiveBase 保留/quarantine backing | 省去一套 receipt delivery/ack 状态机；丢失 PM 回复只重读 CompletionRecord，不会重做 scrub 或让 PM 持有物理回收 capability |
| D130-E | boot materializer 的 dense journal只可作为 expected-set 约束和 generation rollback 计数来源，不能继续拥有另一套 AddressSpace reclaim authority。已 StartCommit 的 BootRoot rollback与普通进程退出复用 D130 composite；纯 Building、尚未发生boot-root start attempt且尚无外部StartFailed/TerminationFact的Materializing abort仍走既有prepublication rollback，不产生CompletionRecord closure fact。只有同一个prepublication coordinator在全部typed producer/table/permit/WaitSource归一化以后，凭exact unpublished lease和DetachedAwaitingScrub恢复事实提交的StartFailed root，才能进入`UnpublishedRollback` final release；任意boot-start路径已经提交的`PmStartFailed/MmStartFailed`不能借该条件重新取得rollback authority。前者进入BootGeneration typed normalizer，后者由于PM已经Live而先走published D90；两者都要求final-release前的HandleTable quiescent与全部external typed closure。SystemSecret、Credential 或 Entropy 不得建立私有 teardown 状态机 | boot journal知道“期望装了什么”，VM/resident/lifecycle authority才知道“现在真实存在什么”。复用机械closure原语但分开Published与Unpublished typed plan，避免普通退出、root rollback和秘密服务退出形成多套相互漂移的回收协议，也不把尚未成为Process terminal事实的capacity abort伪装成Completion；同时阻止调用者把任意StartFailed当成重入materializer rollback的通行证 |
| D130-F | `RetainedShared` 必须由同一个 kernel mutation gate 逐 owner 核验 exact lifecycle state、AddressSpace generation、当前 `KernelMappingView`、resident PTE、attachment 与 `MemorySecurityClass`。`ResidentAttachment.mapping_epoch` 只表示内核实际安装的 `KernelMappingView.epoch`，绝不表示 `MappingRecord.generation`；初始 sealed mapping 也必须先注册 kernel view、取得非零 epoch，再建立 attachment/PTE | sealed layout generation 不能证明后来仍在执行的 mapping view；若允许初始映射复用 layout generation、动态映射使用 view epoch，D130 会把同一字段按两种语义解释，stale/revoked view 便可能被误认成合法剩余 owner |
| D130-G | 唯一production `FaultDispatchAuthority`从kernel aggregate初始化时就持有view/epoch registry，但fault-reply MAC key初始为`Unarmed`。BootWired初始view与exact Thread owner登记不依赖key，且其fault只能形成bootstrap invariant failure；exact Ready Entropy root首次CryptoReady后，从原DRBG以独立boot-fault-key domain生成32 bytes，通过Native ABI v7.1当前执行bootstrap deposit提交；内核重查原ledger/full StartFact与private SystemSecret resident range，拒绝重复装载并清除显式临时buffer。ServicePager route、exact Thread owner绑定和确定性view/匿名事务不依赖此key；显式CommitResident须按原Ready MM/control/journal权限完成整个范围的initialized resident attachment与RW/NX PTE发布。只有该approved boot entropy一次性装载nonzero key以后，真实fault捕获、FaultContext MAC和reply capability才可启用。key不能由bundle字段、退化布局seed、SYSTEM MM payload或测试常量派生，也不能re-arm | BootWired PM/MM/Entropy必须先于普通pager运行；若构造authority本身要求已有Entropy service，就形成启动环。反过来，无密钥继续派发会把one-shot reply降成可猜bearer。把两者作为同一owner的正交相位，既不增加第二个dispatcher，也不放宽认证边界 |
| D130-H | initial view注册使用kernel-private线性事务：`Staged -> Unpublished -> Published`。Staged一次校验整个AddressSpace的canonical MappingId序列并分配不复用的nonzero epoch；只有持有exact move-only token的materializer能读取对应view用于resident/PTE prepare。全部页准备完成后先提交为Unpublished，再按view epoch发布attachment/PTE；StartCommit先做无副作用publish preflight，auxiliary gate再以不可失败、错配即kernel fail-stop的commit消费lease、发布route并绑定exact首Thread。Staged commit/abort与Unpublished rollback同样必须在消费唯一token/lease前完成全量重查，之后不返回可恢复错误。任一pre-StartCommit失败必须先撤PTE/attachment，再消费同一lease删除view；同一AddressSpace generation可以重试，但必须沿用更高epoch。已Published只能走D90；后续Thread只能在Published ServicePager下继承首发布时固定的exact process、LifecycleEpoch与FaultOrigin，不能形成第二条首发布旁路 | 立即把半成品view当Registered会给失败路径留下假运行态；等到PTE以后才分配epoch又迫使attachment伪造layout generation。三相事务给prepare、物化和StartCommit各一个明确线性点，并把回滚权限制在尚未发布的exact root；generation floor允许跳过从未进入fault owner的失败代际，同时区分可重试的prepublication abort与禁止同代复用的D90 release；线性权威消费不能依赖调用方在错误返回后凭空恢复已经move走的唯一令牌 |
| D130-I | materializer只在页准备期持有Staged token；转成Unpublished以后，每个root的唯一lease立即按root index move进`BootGenerationLedger`。ledger以`RootViewsUnpublished`表示这组线性权威尚未进入resident receipt；rollback消费全部lease以后先进入关闭态`RootViewsRollbackPending`，只有materializer完成capacity/scrub/finalize tail并Retired才回到`InventoryBound`。该pending相位禁止resident commit、source release、freeze、PM handoff、lease重消费与重新物化，只能继续同一个cleanup tail。ledger只承担跨materializer退休的boot orchestration ownership，不能复制、查询或从digest重建view；PM、MM、post-MM root StartCommit与prepublication rollback都消费这里的同一种lease。lease移交后的prepublication rollback不再依赖materializer私有journal：它复用D130的全AddressSpace只读核对、PTE closure和resident detach机械原语，但仍属于`DraftBound|InitialLayoutSealed`事务，不得伪造`Published`、Process `Reclaiming`或D90 receipt。PTE/attachment撤下时，零引用页必须进入现有`DetachedAwaitingScrub`恢复真值并绑定稍后`StartFailed`使用的exact ExitOperation，不能因为VM已经变空而丢失scrub owner；随后同一lease交回fault owner，typed `StartFailed`提交同一termination identity。post-draft整代回滚必须在第一项mutation前，把detach实际leaf/unique-page计数、lease mapping计数与canonical materializer journal/blueprint对账；receipt使用对账后的实际数，不再直接相信旧counter。`ResidentAttachment.mapping_epoch`切换为view epoch的生产提交必须同时闭合三条StartCommit、全部prepublication rollback、D130 exact-view观察与最终fault-domain release；不按root或启动阶段保留旧语义旁路 | post-MM root启动时materializer已经退休，把lease留在materializer会丢失唯一发布/回滚权；分别为PM/MM/later-root保存又会制造多套boot journal。底层detach算法可以复用，但把未发布root强行送进Published/Reclaiming会凭空制造Thread/fault publication事实；反过来，只清PTE和attachment又会让待scrub页脱离空VM扫描。显式rollback-pending相位避免lease已消费却重新开放generation；实际对账避免清理机制事实与审计receipt各说各话。只改attachment而保留旧reclaim比较会直接破坏D90，只发布view而不接release则永久占住AddressSpace generation |
| D130-J | dynamic view安装/撤销与D130 owner证明都只能在唯一runtime gate内使用短生命prepared事务。raw fault-only `install/revoke`不是正式接口：install从accepted `MappingRecord`机械投影、由同一个AddressSpace-local计数器分配nonzero epoch；revoke先证明无引用该exact `(MappingId, epoch)` 的pending fault、PTE或resident attachment。D130再以一个target+全部remaining owner的全有或全无mutation reservation阻止并发mapping/revoke/install；同一`(teardown key, reservation digest)`必须同时占住lifecycle AddressSpace、fault AddressSpace与candidate resident page三类本地mutation lane，逐owner核对lifecycle、fault current view、VM leaf和resident attachment后才形成`RetainedShared`。`Active`与`Reserved`都可以描述已安装页所在区间；`Reserved`不是逐页“尚未resident”的证明，只有具体页的三方事实全等才允许保留 | 只锁target会允许第三个AddressSpace在扫描后加入共享页；只锁lifecycle而不锁fault会允许publish/freeze/pager-death改变已签名相位；只改fault view会留下PTE/attachment；把`Reserved`一概拒绝又会错误否定按页物化后仍合法存在的页。短reservation关闭的是并发写窗口，不跨HiveBase scrub，也不复制全页长期journal |
| D130-K | final release 在同一不可失败提交中铸造 kernel `CompletionRecord` 后，Process slot进入 `CompletionPendingAck`；资源已经关闭，但 allocator 必须跳过该槽。普通进程仅由持 exact `ProcessHandle + CoordinateReclaim` 的 PM 在先写入有界 DeathJournal 后提交 `AcknowledgeCompletion(ExitOperationId)`；BootRoot仅由已记录 exact termination/closure/completion 对的 BootGeneration coordinator确认。ack不携带完成bool、caller digest或raw PID；fresh/exact ack开放既定next generation，但不删除单槽 tombstone。下一generation实际占槽后，旧 exact read/ack仍只读返回同一结果；只有该槽下一份CompletionRecord覆盖tombstone后旧pair才stale，错误generation/exit始终零效果。kernel每槽只保存最新一份completion，不保存无界death log，DeathJournal满时通过不ack形成安全背压 | final release后立即复用会让丢失的Completion回复被下一代覆盖；占槽即删除又会让“ack已提交但回复丢失”在并发allocator抢先复用后变成不可判定的stale。保留一份最近完成直到下一完成，既给出跨复用的exact lost-reply，又不把用户态长期观察职责塞回kernel |

BootRoot 在 Ready MM 后取得首次 ServicePager 时，初始 view 前缀仍保持 BootWired，
不得经动态 revoke 删除，只有原 D90 whole-owner closure 能释放。激活复用原 fault
owner，提交前重验初始 digest、当前完整 view set/next epoch 和唯一首 Thread；D130
reservation 阻止激活。当前 pager route 已纳入原 current-view/release digest，故旧
prepared mutation 或回收证明在 route 变化后失效；初始 seal/digest/attachment 不回写。
此机制的生产调用仍以 exact Ready MM/BootServiceSet 授权和动态 mapping 联合事务为前提，
不能用字段合法的 PagerBinding 或一般 Endpoint Invoke 权限代签。实现证据见临时§243。

原 FaultWait 也保存延后接收所需的捕获 PC 与 delivered 事实。D130 reservation 阻止捕获、
接收、reply 和内核主动取消修改该 owner；release 的原完整身份/view 摘要进一步绑定 Pending/Terminal
记录的 fault generation、pager/mapping epoch、GVA、PC、access/kind 和 delivered。
`D90FaultDomainRelease` 摘要硬切 v2；新的记录摘要是临时派生值，不增加常驻 journal。
冻结后不能继续接收，旧 delivery prepare 不能跨过 release 或 FaultId 复用。实现见临时§244。

首次 pager 激活的 Ready 组合也服从同一规则：原 ledger 保留的 MM Ready fact 只是历史
观察，Unhealthy、MM 非 Live、control Revoking 或 Endpoint Closing 后均不能继续授权。
提交重验当前两份完整 StartFact、能力和完整 Endpoint route，再进入原 fault 事务。
目标可在 Ready 前使用动态内存，MM 自身不能自 pager；独立 PagerEpoch 不替代 Endpoint
发布 epoch。真实 MM D90 后旧计划拒绝的验证见临时§245，回收仍不依赖 MM 恢复运行。


### 无熵期间的显式驻留内存（2026-10-10）

view/epoch、route和Thread绑定只登记原owner与范围，`dispatchable`不证明FaultReply key已装载。
Reserve继续消费原runtime/view槽与HS Virtual journal；只有exact Ready MM授权的联合事务才能发布。
显式CommitResident在原Preserve Committed范围逐页消费initialized HS backing，复用原resident claims、
private-owner、retained VM leaf和exact-hart translation closure，完成RW/NX attachment/PTE后才返回成功。
重试核对完整PTE和双方attachment，不重复charge、zero或推进install authorization epoch；途中失败
保留原Committed journal、已安装前缀和其余retained容量，不产生退款或新operation。
MM沿同一operation在整段成功后计resident一次；Prepare额度保留、未知结果恢复与exact replay
沿用原账本。该Preserve的authenticated Fault Installed不另收费，Decommit只退原exact关闭页数。

未arm时仍不创建FaultWait Pending、FaultContext或reply capability，也不排队等待Entropy。合法reserved
页或未驻留stack增长一旦实际fault，原formal terminal/D90/HS containment负责终止；当前Ordinary路由
是generation内BootRoot，不能代签未来User/System普通启动的F3。已驻留或显式CommitResident范围可以
继续运行，需求分页不在无熵可用性承诺中。D130冻结、remaining-owner与detach/scrub/recycle规则不变。

## Runtime资源预算补充（2026-09-08，用户裁决）

formal M1的Thread/idle stack从32KiB提高到256KiB，runtime深度与live-token预算240KiB，
入口余量16KiB。优先直接实现有界事务，不为旧24KiB阈值添加拆分或scratch；既有跨栈生命周期、
首写前预检和typed receipt规则保持。最终ELF调用链、kernel image/backing与签名镜像必须重新验证。
D126 bootstrap 64KiB及HS128KiB仍是独立栈域。取舍与PM收尾缺口见
[临时决策§30–31](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md)。

## 线性化与失败边界

一次操作由已有 `(Process ObjectRef, ExitOperationId)` 唯一命名，不再增加第二个公开
operation id。实现可以用有界 scratch 串行化全量 prepare，但 scratch 只是 move-only token
容器，不是长期 authority；`DetachedAwaitingScrub` 的恢复真值必须留在 AddressSpace 与
resident authority 中，不能只在调用栈或 PM 内存中。

```text
Process Reclaiming + AddressSpace Frozen + fault Frozen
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

**整代退出的runtime placement收尾（2026-09-08）**：全D90、全IPC与全Device receipt之后，
SYSTEM MM已不可执行，kernel从原runtime mapping slot接管剩余terminal observation。每个候选
仍须证明所触及的AddressSpace属于同BootGeneration且Frozen、active hart为零、mutation空闲。
DeviceReserved及Released按原release/ack语义终结；BulkRevoked必须先复用原journal逐页scrub。
BulkReserved只可在exact Buffer为CallerOwned、provider range无PTE和resident attachment后，
terminal revoke Buffer再release/ack。owner自身页继续由D130撤映射和擦除，引用留给HandleTable。
Prepared、DeviceLive/Closing、BulkPublished均不是可代签的终态。kernel不重建MM的range registry，
也不增加新的placement owner或进度表。实现与证据见临时评审§43。

`page_set_digest` 至少域分离绑定 Process/Exit/LifecycleEpoch/AddressSpace、每条 leaf 的
GVA、权限、ResidentPageId、MappingId/MappingEpoch与ChargeOwner，以及 resident claims 中的
MemoryObject/object-page、share、`MemorySecurityClass`、SecurityScope、Workspace、source、
resolved backing identity与backing operation。`reclaim_digest` 再绑定 translation closure、
每个 unique page 的 disposition、scrub receipt或剩余 attachment-set digest、actual leaf/
unique/recycled/retained counts，以及最终 AddressSpace generation outcome。digest 是审计和恢复
等值事实，不是 bearer capability；零 digest、重复页、非 canonical顺序或计数不等一律拒绝。

`AddressSpaceClosureFact` 是 CompletionRecord 中的不可变观察事实，不是 capability。kind自身进入域分离
closure digest；两种 kind共享 Process/Exit/LifecycleEpoch/AddressSpace、旧generation、明确的
`Reclaimed(next_generation)|Retired` outcome、root/ASID closure、initial-layout-seal、leaf/page/disposition/
scrub digest与actual counts。`PublishedD90`还必须绑定fault Thread action/pending release digest、pending
before/after和可能的`RetainedShared` set digest/count，且只能由move-only `AddressSpaceReclaimReceipt`在同一
本地commit中产生并立即消费。`UnpublishedRollback`要求TerminationFact为StartFailed或其它明确定义的
prepublication cause，绑定exact unpublished-view lease关闭、final fault registry无route/无bound Thread/
pending=0的closure digest；它的Published-retained count固定为零，但另有`ReleasedBorrow` count/digest绑定每个
外部owner、page identity、被撤attachment与剩余owner/immutable-store lifetime。Private/SystemSecret页不能
进入ReleasedBorrow。BootRoot还必须绑定BootGenerationId、canonical root index/role、
root lease identity、view-set digest、mapping epoch/count与ledger root-set rollback digest，普通launch则绑定其
assembler/launch本地线性lease。它不得被转换成`AddressSpaceReclaimReceipt`。普通IPC、PM、VU都不能构造
任一kind；fact可以Copy供观察，但plan/receipt保持move-only且constructor私有。

BootGeneration ledger为每个canonical root保留exact `AddressSpaceClosureFact`观察槽，与
`TerminationFact`并列而不代替。这些槽不是新的reclaim authority：只有整代unpublished
rollback的prepared aggregate能在同一runtime gate内填入它们。ledger只在canonical root顺序的
termination、closure fact、empty lease和root-set identity全部全等后才能推进rollback；它不
接受materializer传入的完成bool、裸digest或可复制receipt。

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

已发布进程和整代unpublished boot rollback是同一owner上的两个窄入口，不共享可转换
permit。published入口只接受exact generational Process handle与ExitOperationId，从同一
`ProductionRuntimeAuthority` incarnation内借用lifecycle/fault/resident/wait/object事实；PM未来的
`ProgressReclaim`只能路由到该入口。unpublished入口不接受调用者传入materializer或回滚
receipt；它从同一aggregate内私有持有`BootRootMaterializer`的
`ProductionBootGenerationState`借用账本与所有机制authority，先对所有root全量preflight，
然后在单decision-hart gate内按canonical root顺序不可失败提交。逐root写入在gate外不可见；
全部CompletionRecord/closure槽落定后才推进ledger并退役materializer。

正式退出声明本身也是同一个owner中的短复合事务。effect-free prepare必须同时固定exact Process/Exit/
LifecycleEpoch、lifecycle与fault Thread双向全等集合、AddressSpace、fault owner/phase、pending fault计数、
WaitCore freeze以及child-abort计划；fresh fault phase只允许`Published|PagerDead`。不可失败commit在同一
runtime gate中把fault AddressSpace先冻结，再提交WaitCore、lifecycle Thread/AddressSpace和Process
`ExitPending`，最后发布同一`TerminationFact`。exact重复请求只重读既有fact；lifecycle仍Live却fault已
Frozen属于kernel invariant failure。D130 marker冲突只返回`WouldBlock`并保持零效果。 dying Process不获得
后续reclaim权，bounded progress只能由kernel/PM协调面调用。

fault AddressSpace中首发布`owner ThreadKey`是route publication provenance，不是永久的current-thread
membership断言。多线程进程的首Thread可以先按D100退出并释放其FaultWait，sibling继续运行；D90当前集合只
由lifecycle Thread slots与现存FaultWait slots双向全等证明。historic owner仍进入freeze/release digest，
owner_identity仍须exact Process/LifecycleEpoch/Origin，但若该Thread槽已合法推进到Idle/Retired/更高generation，
不得要求旧owner key仍在current集合。

prepare 到本地 detach 共用一次短的 kernel mutation gate。该 gate 同时关闭目标
AddressSpace、全部 remaining-owner AddressSpace 和候选共享页相关的 VM/resident 变更；
不能只依赖单核 `&mut` 借用来代表多 hart 上的并发闭包。目标 AddressSpace 必须
已不可执行，其 stale translation observation 在清 PTE 时做 exact-hart closure；remaining owner
的只读 PTE 不被修改，可继续执行，不需要为 D130 停机或退出 active hart。

当前production artifact只在单decision hart、trap期间SIE关闭的全局runtime临界区内满足这个gate；这是
M1实现边界，不是SMP安全性声明。未来启用多hart以前，所有runtime入口必须一起迁移到包住aggregate与外置
Process/Thread publication tables的同一个显式guard/closure，引用不得逃逸。只给D90新入口加锁、而让旧trap
accessor继续返回`'static mut`，等同于没有建立gate，本切片不做这种伪闭环。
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
AddressSpace、`MappingId`、`KernelMappingView.epoch` 与 GVA 找到 current view，核对 view 的
object page、share mode、`MemorySecurityClass`、SecurityScope、Workspace、ChargeOwner 与最大权限，
再核对 VM 中仍存在指向同一 `ResidentPageId` 的只读 PTE。D130直接从current view解释GVA、object-page
offset与claims，不要求dynamic view能回落到初始`SealedLayout` record；实际PTE只能是view权限上限的
合法子集，不能新增read/write/execute。形成`RetainedShared`时还必须`read && !write`，execute只有在
view ceiling允许时才能保留。view可以是`Active`，也可以是已经对
该具体页完成物化的`Reserved`区间；状态本身不代替页事实。epoch不同、class缺失或漂移、只有
attachment没有PTE、只有PTE没有attachment，均不能形成`RetainedShared`。目标 AddressSpace 与全部候选 remaining owner 必须在一次全有或全无的 D130
mutation reservation 中重查；remaining owner 可继续运行，但其 mapping/revoke/install 事务在该短
gate 内不得并发提交。

dynamic view 的 prepared token 只记录一次 effect-free fault 观察，不是脱离 fault authority 后仍然
有效的预约凭据。lifecycle 取得 View reservation 时必须拿同一个 move-only token 回到
`FaultDispatchAuthority` 重验 current view-set digest、next epoch、目标 slot 与完整 candidate view digest；
两个调用即使从同一旧集合各自 prepare，前一个提交以后，后一个也必须在 reservation 前以结构化 stale
结果结束，不能把漂移拖到 infallible commit 再触发断言。candidate digest 覆盖 view 的 range、object、
object-page base、kind、权限、seal/share/security、workspace、charge owner、state 与 kernel-minted epoch，
不能只绑定 `MappingId`。

同一 gate 约束的是“已经获得稍后修改 PTE 权力的事务”，不只是此刻正在写页表的函数。fault-only dynamic
view token只是待重验观察，本身不占slot；只有lifecycle重验后形成的组合prepared transaction才占AS slot。
device map、device detach、bulk、resident install 与后续 D130 prepare只要已经形成可提交的prepared token，就必须从
prepare 一直持有对应 AddressSpace/page mutation slot，直到 commit 或 abort 精确释放。禁止先 prepare
device PTE，随后让 View/D130 reservation 成功，再拿旧 token 提交；反向顺序同样只返回 `WouldBlock`。
外部 HiveBase 操作可以让 device transaction 暂时持有这个 AS-local reservation，但 D130 的全 owner
reservation 本身仍不得跨 HiveBase scrub。

production D130 的 target 只接受 exact Process `Reclaiming`、AddressSpace `Frozen` 与 fault `Frozen`；
旧 zero-reference helper 对 `DraftBound|TerminalRollback` 的接受只是 prepublication 清理遗留，不能借此
扩展新的 retained-shared 入口。remaining owner 的允许组合固定为：

- AddressSpace `Live` + exact live Process，fault 为 `Published` 或 `PagerDead`；后者已经关闭新 fault 与
  view 变更，但现存只读页仍可继续作为被证明的 owner；
- AddressSpace `Frozen` + exact `ExitPending|Reclaiming` Process，fault 为 `Frozen`；它不再执行，但仍持有
  尚未由自己的 D90 撤下的合法 PTE；
- AddressSpace `DraftBound` + exact Prepared Process/image，fault 为 `Unpublished`；D130 只有只读观察权，
  不能消费、复制或重建 ledger 中的 unpublished lease。

`Building|InitialLayoutSealed|TerminalRollback`、fault `Staged`，以及上述三组合法组合以外的所有
lifecycle/fault配对一律拒绝。
两个 Frozen owner 同时退出时，先取得 target+remaining+page reservation 的一方完成本地 detach并立即释放；
另一方只返回 `WouldBlock`，释放后重扫，此时它成为最后 owner并进入 scrub。不得等待另一方恢复 Live，
也不得把 owner reservation 带进 scrub。

这组 reservation 使用三类短生命 marker，而不是再增加一个可观察的长期 phase：lifecycle AddressSpace
marker 阻止 DraftBound StartCommit、Prepared abort、Live exit以及view/device/bulk等组合提交；fault
AddressSpace marker 阻止 initial publish、dynamic view install/revoke、freeze、pager death和fault-domain
release；resident page marker阻止install、DMA、bulk以及其它page-local mutation。`PagerDead`可以作为
discovery以前的合法Live子相位，但reservation digest绑定exact fault phase，因此`Published -> PagerDead`
在marker持有期间同样必须返回`WouldBlock`，不能把“两个相位都合法”误当成“事务中可以漂移”。可失败
preflight遇到marker返回结构化`WouldBlock`；同一外层mutation gate里的不可失败commit必须强断言marker
仍为空，不能静默越过已经形成的reservation。

move-only prepared plan跨prepare/commit调用持有三类marker。prepare安装marker以后发生reserved rescan、
VM detach prepare或digest失败，commit最后一次验证失败，或者调用方显式abort，都必须只按exact
`(teardown key, reservation digest, expected counts)`清理三类marker；cleanup不再重读可能漂移的owner
phase、view或PTE来决定自己是否有权解锁。marker身份或数量内部腐败属于kernel invariant failure并
fail-stop，不能部分释放以后返回普通错误，也不能释放另一事务的marker。普通resident detach入口固定为
scrub-only；`RetainedSharedCandidate`只能由持有完整三类reservation的D130私有提交路径消费。

全 owner prepare 固定为四段。第一段无副作用 discovery：按 target GVA、ResidentPageId、page 内 attachment、
AddressSpaceId 的规范顺序完成 target VM→resident 与 resident→VM 双向扫描，并对每个 candidate page 反扫
全部 lifecycle-owned root，证明不存在 attachment 之外的 PTE-only owner。第二段在写第一个 marker 前，
一次验证全部 owner lifecycle-AS slot、fault-AS slot与candidate page slot可占用，然后按
lifecycle AS→fault AS→resident page顺序不可失败地写入同一reservation digest。第三段在marker下完整重跑
discovery；owner/page set、view、PTE、attachment、claims、counts 或 digest 任一漂移，都以exact token
清理resident、fault、lifecycle三类marker并以零效果失败。第四段才把
target 写成 `DetachPrepared`、一次清 whole-root PTE并完成 exact-hart closure，再由 resident authority按
自身 marker 集合移除 target aliases：零 remaining attachment 的页进入 `Detached`，其余已证明页保持
`Live`并形成最终 `RetainedShared`。全部实际 counts/digests核对后，target AddressSpace进入
`DetachedAwaitingScrub`并记录scrub/retained两类实际计数；只有zero-reference页进入resident `Detached`
子集，全部短marker在本地分类/commit中消费。跨HiveBase scrub的恢复真值只有Detached事实与cursor。

mixed scrub/retained 不能复用只会从 `Detached` 页继续的旧 scrub cursor：retained 页提交后仍是 `Live`，
target attachment 已消失，旧 cursor 会失去推进依据。prepare token只保存owner/page/disposition的规范
counts与digests，以及move-only VM/resident reservation；短期 owner scratch不成为长期journal。resident
commit按自身D130 marker扫描并一次消费整集合，后续持久 cursor只遍历真正`RequiresScrub`的Detached页。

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

Published最终关闭前先形成短生命`PreparedFaultDomainRelease`和`PreparedPublishedD90FinalRelease`。preflight必须证明
Reclaiming/DetachedAwaitingScrub/fault Frozen三方身份、空VM root、ASID可释放、scrub与retained累计闭合、
无device/DMA/bulk/runtime mapping reservation、lifecycle/fault Thread集合双向全等，以及每个Bound/Pending/
Terminal fault slot都绑定exact Process/LifecycleEpoch/AddressSpace。commit开始后不再返回普通错误，顺序固定为
WaitCore unbind、fault Thread release、fault AddressSpace release、empty root/ASID release、AddressSpace slot
推进或Retired、私有receipt铸造并立即消费，随后才close exact HandleTable并回收Thread/Process publication、
发布CompletionRecord。Pending fault只在其prepared action中减一次pending；Completed重试只读tombstone。

这里的Completed表示机制回收和CompletionRecord已经提交，不等于Process slot已经可分配。tombstone必须同时
保存exact Process generation、ExitOperationId、CompletionRecord和ack状态；所有Process allocator在选择
`Vacant(next_generation)`时还必须证明该槽不存在待确认completion。首次exact ack只推进本地ack状态，不改写
任何Completion字段；allocator消费开放条件并让下一generation占槽时也不删除该记录，旧exact pair继续
只读返回同一结果，不能触碰当前进程。只有这个槽产生下一份CompletionRecord时才原子覆盖上一份tombstone，
此后旧pair返回stale。不得为了更久重放在kernel旁再建跨generation completion数组；普通进程的后续wait/
审计由PM DeathJournal承担，BootRoot则由generation ledger承担。

**最终句柄引用预检（2026-09-08）**：最终关闭不调用Buffer/Device的use授权观察来证明可释放。
先在原HandleTable关闭计划中按exact ObjectRef计数，验证该对象足以承担本次全部release，再进入
不可失败的commit。Control Buffer可释放合法引用；Bulk必须已回到CallerOwned（包括已terminal
revoked），DmaWindow必须terminal revoked；Device必须Revoked且driver reclaim receipt已消费。
Prepared/Published/Terminating等未闭合custody不能被最后一次引用释放绕过。这里的观察不授予read、
write、retain或新的transfer权限，也不新增引用账本。

Ready MM 的 MemoryControl 最终观察只接受 Revoking，并核对 lifecycle-owned TerminationFact 与
保留 StartFact 的 exact Process、epoch、AddressSpace、context；StartFailed 不适用。终止附件和最终
关闭计划各须唯一包含该 control。关闭继续保留 Revoking binding/profile；原全根 final wave
另在首个 effect 前核对 ledger activation/termination 与 canonical profiles，在全部 Completion/
双方 ack 后同 gate 清 profile 并进入既有 Retired（D127、临时§53）。Active、Vacant、Retired
不是最终关表的合法替代证明，未 Ready 的 Prepared/Armed 路径也不能混用。

正式 idle caller 在整代 D90/IPC/Device/runtime placement 屏障后，每次从原 AddressSpace phase 和
resident scrub journal 推进一个 detach 或一页 HS scrub。all-owner reservation 只活在本次 gate，
不跨 gateway scrub。全部 DetachedAwaitingScrub 页完成后，再一次准备完整canonical root set的
两种final-release plan与ledger completion槽；跨表Buffer/Device合计引用也须在首个effect前预检。
同gate先提交由ledger身份确定的PM，再按root index提交其它root；PM先关闭child permit
observations，child finalize才能回收这些permit。每个完整Completion进入原ledger数组后，
确认lifecycle tombstone和ledger。最终idle只读核对全部root的精确Completion与两侧ack；
generation owner retirement不由该结果代签。实现与实际QEMU证据见临时评审§45–46、§51。

Unpublished路径使用另一个不可转换的`PreparedUnpublishedRollbackFinalRelease`：它只接受exact
StartFailed/TerminationFact、已关闭的unpublished lease/view、无fault route/thread/pending、完成的scrub
cursor、exact `ReleasedBorrow`集合与空root，不包含`PreparedFaultDomainRelease`，也没有
`AddressSpaceReclaimReceipt` constructor可达。
两种plan只共享底层empty-root/ASID mechanical commit。Boot generation发布前整代失败时，唯一aggregate必须先
全量preflight所有root的ledger `RootViewsRollbackPending` identity、root-set/empty-lease事实和每个root的
closure plan，再在不返回普通错误的同一提交中写入全部CompletionRecord closure facts并推进ledger；禁止
materializer先交一个“已回滚”参数，再由lifecycle单独相信它完成finalize。

per-root unpublished plan绑定原Aborted StartPermit的Process、LaunchOperation与LaunchAuthority，
唯一Frozen Thread、StartFailed/context/epoch、原fault rollback fact，以及已经闭合的detached
scrub/root/ASID/table真值。输入可来自仍被materializer持有的draft，或ledger持有完整rollback
fact的terminal root身份；后者不得重建已退休draft。两种输入适配使用同一个原typed plan及
prepare/commit校验，不产生新的回收authority。

整代BootGenerationRollbackReceipt及其digest只留在materializer/ledger inventory/source
rollback边界，不作为per-root final-release输入。UnpublishedRollback closure details不携带
这份全代digest，AddressSpaceClosureFact编码使用v2域。全代aggregate仍须在首个effect前完成
自己的root-set、ledger槽和external owner预检，不能以per-root prepare成功代签整代退役。

混合代final wave必须预检整个canonical root set，再先提交PM、其余按root index提交。
未启动root的非零StartFailed status只能来自ledger原TerminationFact，且原RolledBack journal
与最终fault closure digest全等；最终完成观察必须核对每根Completion及双方ack。只完成started
子集不得返回root集合已闭合；root集合闭合本身也不代签generation owner退役。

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
5. 先建立无production caller的`PreparedD90ExitFreeze`、`PreparedFaultDomainRelease`、
   `PreparedPublishedD90FinalRelease`、`PreparedUnpublishedRollbackFinalRelease`与`AddressSpaceClosureFact`
   host闭环；随后一次硬切普通/已发布BootRoot退出、bounded
   progress、root/ASID/fault-domain联合release、CompletionRecord schema和全部旧入口。未发布BootRoot使用
   `UnpublishedRollback` closure kind，不进入Published D130 target。
6. 在一个原子切换中，将 production D90 coordinator 改为只按 exact Process/Exit 驱动
   composite，并同时删除 raw `ReclaimDomain`、caller-writable AddressSpace/HandleTable bool
   及旧 `record_reclaim_receipt` 路由。HandleTable 在该切换中以绑定Process/Exit、pre/post
   `HandleTableSnapshotId`与actual closed count的`close_all` fact取代raw receipt，post table必须
   quiescent；IPC closure保存provider+Exit typed fact，Device closure保存driver+Exit+actual count typed
   receipt，二者均不得退化为bool。不允许两条production dispatcher并存。
7. 只有 actual root/ASID/AddressSpace slot 已回收后才铸造并消费 receipt，再允许 Process finalize。
8. 将已发布 BootRoot generation rollback改为调用同一 composite并核对 materializer expected-set；
   删除它对 AddressSpace completion 的私有代签路径。
9. production trap/coordinator只暴露 bounded progress/Completed observation；SYSTEM MM、SystemSecret与
   普通应用退出均跑同一机制。完成 host/cross/formal ABI/debt门后，才解除秘密服务 production root阻塞。
10. 在 lifecycle core 先实现CompletionPendingAck槽门与exact ack重放；随后把普通进程ack接入PM的
    `CoordinateReclaim` ProcessHandle操作，把BootRoot ack接入同一aggregate的ledger completion commit。
    PM DeathJournal持久接受、kernel ack与槽开放的顺序必须在production caller测试中可观察；在caller接线前，
    host-only ack core不能被解释为D90 production完成。


### 未 Ready SYSTEM MM 的 transport 前置关闭（2026-09-08）

PM 退出且 MM 已 StartCommit、尚未 Ready 时，MM 仍是 published D90 root，但其 boot import
window 仍可能为 Armed/Closing。BootTransport 不属于 ordinary MappingRecord/fault view 页集。
正式 idle 在全 D90、IPC、Device、runtime layout 屏障后，先由原 import-window journal 整窗
关闭 PTE 并完成 translation closure，再逐页执行真实 gateway scrub 和 resident recycle；到
Closed 后才调用普通 D130 prepare。原 lifecycle window-close gate 已支持 Frozen，无需放宽
D130 的 all-owner 检查，也不新增页表权限或进度表。

每轮只提交一次整窗关闭或一页清零，绑定 retained StartFact、ledger MM 身份、lifecycle exact
TerminationFact、Armed handoff、Prepared MemoryControl 及 window 自己的 arming fact。Closed
保留该绑定供重试观察。此步骤不提交 Ready/import、不退役 materializer，也不释放未移交的
registry/control/handoff owner；它们与未启动 root 的最终回收继续由后续 typed 闭包处理。

### 未 Ready registry 的最终退役（2026-09-08）

原 materializer namespace 的退役预检加入已有完整 root final wave。其短生命计划绑定原
registry/transfer digest、逐根 ledger materialization receipt、完整 MM TerminationFact、
StartFact、Armed handoff、Prepared control 和 Closed window；若有未提交 import candidate，
还须比较其原 request 身份。terminal router 只借用该计划，要求 MM 终止附件和最终关表计划
各自唯一包含 exact handoff/control。普通 published observer 仍要求 Committed/Revoking。

全根 lifecycle/ledger 及跨表引用预检后，先关 PM 的 child permit observations，再完成其余
root。MM 关表消费原绑定后，计划保留原事实；全根 Completion/双方 ack 后，同 gate 消费
原 candidate 并把 materializer 清至既有 Retired。不得重建或伪造 MM import/Ready 事实，也不
新增 AS closure kind。这一闭包只证明原 pre-Ready registry owner 退役，其余 generation
owner 与 materializer-owned failed roots 保持各自待完成事务。实现和证据见临时评审§52。

### 未启动 root 的 detached scrub 调度（2026-09-08）

PM terminal cleanup、abandonment 或 post-MM StartCommit 失败已消费 unpublished lease，并在
原 ledger view slot 保存完整 fault rollback fact 的 root，可在同一整代 D90/IPC/Device/layout
屏障后加入 resident scrub 扫描。每轮先核对全部 root 的 ledger/lifecycle exact StartFailed
身份与原 DetachedAwaitingScrub journal，再经同一 HS scrub request/receipt 提交一页。未 Ready
MM 的 transport 关闭仍在 semantic scrub 之前。这些 root 不得再次进入 Frozen→published D130
detach，也不从空 fault slot 重建回滚证明。原 materializer-owned 回滚保留独立所有权。

这一扫描只推进真实 scrub/recycle；空 scrub journal 不构成 unpublished Completion 或整代
退役。混合代的 typed final-release 与全代 rollback receipt 之间的身份契约另行收敛。

### MM StartFailed 的 import-window 关闭（2026-09-08）

Target invariant：MM 尚未 StartCommit 时，整棵 root 的 resident PTE detach 也覆盖原 sealed
import window。普通 MappingRecord 的 resident attachment 集不包含 transport 页，因此
同一失败事务必须预检原 window projection、全部 RO+NX leaf/resident identity 和 transport
retirement，再让原 window journal 消费这次 whole-root translation closure，保存逐页关闭事实
并进入 Closing。随后仍须使用原 HS scrub/recycle 协议。不得重复逐页 unmap、伪造 Armed/StartFact，
或根据空页表丢弃 transport backing。成功启动的预检只检查关闭能力，不改变 Sealed window。

Current implementation evidence 与 Migration debt 分列在临时评审§54；这个 transport 闭包不
自动转移 materializer-owned fault rollback，也不证明 MM StartFailed 后的整代 final release。

### MM StartFailed 的 ledger 与 registry 收尾（2026-09-08）

Target invariant：MM terminal start failure 必须在原 lease 消费点，把完整 fault rollback fact
保存在 ledger 原 RolledBack slot；materializer 保留原 registry 元数据，不再拥有第二份回滚权。
PM 后续 D90 和其余 root 的 typed terminal cleanup 完成后，原 window 的 Closing 页先经 HS
逐页清零，再推进 ledger-owned DetachedAwaitingScrub 普通页。失败身份必须同时匹配原 MM
root plan、ledger/lifecycle TerminationFact 与原 window binding，不补造 StartFact/Armed。

未成功启动的 MM 已在原 table abort 中释放 Prepared handoff/control，final wave 不再为它
提供这两种观察权的关闭豁免。原 registry 的短生命 retirement plan 可以携带此 StartFailed
身份；同一 gate 完成全部 canonical roots 的 Completion 和双方 ack 后，消费原 registry 至
Retired。不得把这些已发布/未发布 root 混合解释为整代 prepublication rollback，也不得用
control/handoff 的空 phase 代替原 root/termination/rollback 身份证明。实现与证据见临时§55。


### 匿名 view 预留的退出边界（review §247，2026-09-13）

匿名 Reserve 在 HS Prepare 前持有原 runtime reservation 和原 view 数组中的 Prepared 槽。
Prepared 占真实区间与容量，却不能作为公开 live/frozen/D130 page observation，也不能走
普通 dynamic revoke。它参与原 current-view digest，初始 Wired 前缀保持不变。

D90 可以冻结该目标；runtime reservation 继续阻止 whole-AS 提前释放。不确定的 HS 结果
保留全部证据，明确 Abort 才在同一 gate 释放 Prepared view 与原 reservation，view epoch
不回退。晚到的 Commit 保留原 AnonymousReserved/journal commitment 与 Prepared view，
只观察已确认 commitment，不新发布 view 或唤醒线程。正式 op7 对 live 目标须先完成 Ready
MM 授权的联合发布再返回成功。D130 reservation 会阻止新的保留观察和局部变更。

H4 仍需把这两种匿名保留状态纳入原 commitment/backing/translation closure；当前不新增
旁路回收表，也不把缺少 PTE 当作 commitment 已归还。此项没有完成 H4 或整代 D90。
