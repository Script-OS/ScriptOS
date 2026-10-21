# C5 普通用户的包发布、装配与 Native 执行 — 设计

## Status

PARTIAL IMPLEMENTATION；现有权威继续有效。[tasks 2.2](tasks.md) 已交付普通 SYSTEM 的共同 kernel/wire 身份机制；完整 F1/F5 和实际生产授权/启动消费者仍开放，证据边界见[实施方案](implementation-plan.md)。

## Context
输入：[Native执行](../../../docs/architecture/execution/native-elf.md)、[启动退出](../../../docs/architecture/execution/startup-and-exit.md)、[包发布](../poc-to-target-cutover/package-publication-design.md)、[装配身份](../poc-to-target-cutover/assembly-identity-design.md)、[Action](../poc-to-target-cutover/native-action-design.md)。
F1/F2先交普通SYSTEM公用启动，不依赖User；F3以后才依赖A–E的用户消费者出口。start-stack-binding-integrity、request-deadline-boundary-integrity及Native version/layout合同冲突必须在受影响consumer前单独关闭。

## Decisions
1. 先交付普通SYSTEM launch，由本地assembler初始scoped grant和machine service policy授权；供loader/VFS/Env等自举。User纵切随后消费已验证初始包及D真实认证/admission，两者共用密封launch机制，kernel重验、PM消费permit。再接用户staging/Promote，不用catalog-only替代安装验收。
2. staging是workspace获授权内容，不等于可执行包。Promote复用原完整manifest/object/provenance/current-trust验证、publication journal和first-published-wins；普通请求经正确DelegatedCall/charge进入SYSTEM，provider不能借自身raw权限洗白未授权输入。
3. PackageRevision是内容身份；PackageInstance/AssemblyRevision是exact选择；raw对象/CAS成功和Package发布/Assembly激活是三个提交点。Promote成功但Head未改须显示“已安装未激活”，不能伪装全事务回滚。
4. 持久Assembly外层wire固定同源Actions/Content/Service/State/Capability/InteractiveProfile，引用全闭包先durable，再由唯一writer CAS Head。safe新分支先由VFS准备/持久，StateBinding与新AssemblyHead同一CAS变得可见；旧writer已停且lease撤销，不兼容schema无exact迁移Action拒绝。新lookup取新Head，旧Action与运行进程固定旧revision；失败/reply-loss按原operation恢复，禁止按同名最新provider重解。
5. 单次Launch固定Action、Namespace、EnvView、InitialHandles、NativeCodeClosure及MM布局。所有映射/escrow/资源在Draft/Prepared完成，StartCommit内无策略、分配或provider IPC；commit后不得补身份/stdio。
6. loader消费actual ET_DYN、exact direct binding和真实symbol/relocation corpus；W+NX写窗口只在Draft，完成后关闭、RELRO、W^X、fence.i，初始栈kind/pager/population必须机械核验。未知ABI/note/version/relocation稳定拒绝。
7. 真实多member至少包含一个非纯R_RISCV_RELATIVE依赖调用和两个合法版本选择；相同consumer PackageRevision配不同provider必须产生不同closure/instance/assembly，程序结果证明执行了被选版本。
8. ordinary heap/stack沿已定MM/commitment/pager路径，不照搬BootRoot grants；D122单Threadconsumer仍保留page-local结构/隔离/unknown/quarantine/D90要求，不因单Thread删安全收尾。
9. /app和/deps是目标进程自己的exact投影，读取bytes不授load权；/bin Action不能被文件或symlink替代。readonly借用首个实际consumer必须完成D130来源/attachment闭包。
10. pre-Start失败撤准备/escrow且不发布进程；post-Start失败通过D90完成CompletionRecord和资源reclaim。旧revision保留到所有引用退出，M1不实现全局GC，容量不足拒绝而不删live内容。

## Interface Gate
补完整Assembly/Head格式、用户Promote服务操作、Action lookup/launch接口、权限来源、EntryContract固定slots、ordinary MM loader/receipt边界。复用当前正式Native ABI与StartupData，任何变化按版本策略hard cut。

## F1/F2 普通 creator 的取消与回收

`Seal` 成功之后，`StartPrepare` 仍可能因为 scope、期限、descriptor、Process/Thread/
permit 容量或 caller table 容量而拒绝。原实现会保留 exact AddressSpace handle，
此时还没有目标 Process 或 StartPermit。这个 sealed-unbound 窗口必须有原 creator 的
终结路径。现有 `abort_building_address_space` 只接受 `Building`，BootWired rollback
只接受 BootRoot；两者都不能完成这里的 ordinary ServicePager 回收。

### 四个阶段

| 阶段 | 资源 custody | 失败与取消 |
| --- | --- | --- |
| `Building` | 原 MM creator 持有 layout、真实 source/backing 和 initial mapping tokens；assembler 固定原 LaunchOperation 与 exact target | 先终结未完成的 install/mapping tokens，再沿原 VM/resident 机制撤实际 attachment；private last-reference backing 完成 scrub 后才能退资源 |
| `InitialLayoutSealed`，尚未绑定 | 首次 Reply Move 发布前由 MM operation 持有；真实发布后由 exact AS 持有同一 backing payload，assembler 持有唯一 AS handle | StartPrepare 明确拒绝保留该 handle 和原资源账。发布前走 MM creator cancel；发布后由 AS handle 的实际关闭进入 unpublished terminal，不能恢复构建状态 |
| `DraftBound` / Prepared | StartPrepare 在同一 gate 消费唯一 AS handle，并把 custody 交给原 permit/目标生命周期 | 原 StartPermit Abort/Close 恢复 escrow，目标走 StartFailed 的原终结路径；creator cancel 拒绝，不能另退 draft 或 backing |
| `Live` / Committed | 原 target Process/AddressSpace、fault/resident 和 D90 owner | 只由原 published D90 闭合实际资源和 Completion；launch caller 查询同一 operation |

### 原 owner 与身份

assembler 固定 committed full record、Action、AssemblyRevision/PackageInstanceId、workspace/
generation 和本代 `LaunchOperationId`，持有业务 operation 与 Package 闭包。普通 SYSTEM
使用原 exact child LA，User 使用原 admission；这些身份经原 StartPrepare 重验。

SYSTEM MM 是 layout/source/backing 的 resource creator。真实 MM provider、当前 Active
MemoryControl 与 generational Process/LifecycleEpoch 是创建和取消的 kernel 授权来源；
业务请求仍沿原 IPC 的 sealed caller 认证 assembler。kernel 在原 AddressSpace custody
事实中绑定该 creator incarnation、原 launch operation、workspace/target、AS generation
及 seal。输入数字或一个裸 AS id 不能产生取消权。MM provider 可以是实际 BootRoot MM，
目标仍使用 ordinary ServicePager；provider identity 与 target identity 分别核对。

MM 的同一 operation 保留 source lease、backing operations 和资源账；kernel 的 AS/
resident facts 保留实际页表、attachment、detach/scrub 进度。它们分别是业务和机械真值，
不增加另一个 launch journal或全局名字表。首次 Reply 的 AS Move 真实发布是 MM→AS
资源 custody 的线性点；成功 StartPrepare 的第二次 Move 再把执行 custody 交给原目标
生命周期。MM creator terminal 与首次 Move 不能同时成功。取消不依赖已失效的启动
deadline 或 LA 继续授权执行，但必须重验当前 resource custody。

### sealed-unbound terminal

terminal 只接受原 operation 的未绑定、未发布 ServicePager AS。先完整核对 seal、root/
ASID、mapping↔PTE↔resident attachment 的双向集合、所有 alias、实际 source/backing
lease，以及没有 install/DMA/bulk 等中间 custody；拒绝在首个 effect 前保持零修改。
fault registry 必须与 lifecycle 共同核对：已注册 `Unpublished` views 由原 creator/runtime
持有并消费 exact `UnpublishedViewLease`，核 AS/pager/view-set/count/epochs、无 route、
无 bound Thread/owner、pending=0、无 reservation。`Staged` 使用原 `InitialViewToken`
abort；尚未注册则证明 `Vacant` 且无残留 token。裸 view digest 不能重建 lease。

首个 detach 前在同一本地 mutation gate 重验并保留实际预约，creator terminal 与
StartPrepare Move 互斥；提交 terminal/detached 真值后禁止再 StartPrepare。随后沿原
VM/resident detach 和 exact-hart fence 撤本 AS 的全部 leaf/attachment。本地 detach
之后释放共享 owner/page 预约；外部 scrub 或 unknown 等待只保留原 AS/resident 进度，
prepared token 和全 owner 预约不能跨 scrub 持有。

private/SystemSecret last-reference backing 留在原 resident 的 detached scrub 真值中，
逐页核 exact page/generation、backing operation 与实际 scrub receipt，再 recycle。
immutable Package `ReadBorrowed` 核真实 Package/object-page/source lease 与外部 owner
lifetime，只撤本地 attachment/borrow。已发布 Package 的永久存储闭包不等于 resident
attachment；另一个 Process attachment 也不能代替 Package backing lease。共享页的实际
剩余 owner 按原 D130 规则重查，禁止把 unknown owner 降为已释放。

所有 leaf、borrow 和 scrub 闭合后，才释放 empty root、ASID 并推进 AS generation。
终态绑定原 creator/LaunchOperation/AS 与实际 counts、seal/page/disposition/scrub/closure
facts；没有目标 Process 的阶段不构造 Process/ExitOperation/CompletionRecord，也不
产生 PublishedD90 receipt。复用 [D130](../../../docs/decisions/D130-address-space-reclaim.md)
已有普通 launch local linear lease 的 unpublished 合同和底层机械事务，具体 typed
creator custody 与原 adapter 在下一机制片交付。

### unknown、死亡与验收

明确拒绝允许同一 operation 继续；lost reply/unknown 保留同一 custody 和全部 charges，
按 exact operation/AS 查询或继续 cleanup，不能重建新 operation 猜重试。cancel 重复与
终态 query 使用原 retained fact；旧 AS generation 不得清理复用后的槽。creator 或
assembler 死亡由原 runtime owner 根据已持有的 custody 事实接管；先确认是否已 Move，
再推进对应 unpublished terminal 或目标 D90。未证明终态之前不退款。

必须覆盖每类 StartPrepare 拒绝、seal 后取消、creator 死亡、lost reply、重复终态、
wrong owner/launch/seal/generation、已 Move 后取消、mapping/alias 漂移、真实 private
last-reference 和 immutable borrow、scrub pending/wrong backing receipt，以及 root/
ASID 与 charges 的最终单次结算。实际普通 provider/source/wire、MM Prepared、首个
ordinary VU/typed Ready/exit 和 `/app`、`/deps` consumer 继续在原 F1/F2/E2 验收。
本节只补失败合同；2.1x 的 boot Guest 证据不构成这个窗口的已观察泄漏或完成证明。

## F1/F2 ordinary source 与运行时接线

本节展开原 2.1y.2/.3 的实施边界。2.1y.2a 已有物理取消机制；真实 source、普通
MM operation、Native request 和资源结算仍未实现。以下接口和字段是下一联合片的
合同，不是当前可调用的 wire，也不构成普通 Guest 运行证据。

原 `.3a.1` 先实现 HS 私有 cache backend，最初交付的 wire 为
[WorkspaceMemoryGateway v6.0](../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v6.0.md)，
当前私有写入接续联合切换到 [v7.0](../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v7.0.md)。
CacheResident 复用原 journal/FrameLedger，扣实际 resident，不计 Preserve；整对象
独占、全页物化和全部 current leaf 预检后，Seal 才撤销 G-stage 写权、fence 并发布
Sealed。重放不降态，Release 在原引用关闭后 scrub/归还 exact lease，再结算实际
resident。这一机械底座不产生 SealedObject/Package source 引用，也不替代下面的
producer、MM、实际请求和 Guest 门；当前普通运行时接线继续开放。

kernel 接续在原 resident arena 保存 CacheReserved/CacheBacked/CacheClosed，占位和页
generation 不从 wire 重建。原 adapter 的页/operation 回执绑定该 arena 的 exact 页
集合；Release/Abort 后保留 Closed 到 HS ACK，防止迟到回执影响新槽。这里仍无
Package keeper、content approval、AS attachment 或 public source，真实 source custody
与 current-MM/sealed-request 接线继续归原 `.3a`；证据见
[kernel 物理占位](evidence/20261011-f1-source-cache-kernel-owner.md)。


### 当前实际接点

| 原接点 | 当前事实 | 下一实施落点 |
| --- | --- | --- |
| `assembler_catalog::CollectedInputs` / `CollectedAssembly` | 同一完整 checker 保留 Assembly record/source/correspondence/actions、完整 catalog，以及按 catalog forest 顺序的原 winner PackageRecord/全部 objects/provenance；manifest 借用唯一 record 副本。选中 launch 另保留完整 checked plan projection 与按 code member 顺序的 `ContentBinding` 列表；final Clock 和原 MM outer clear 成功后才进入原 RuntimeAssemblyOwner | 沿同一 operation 把完整输入与实际 Source custody 交给 MM，由 MM 用独立 machine 输入重新检查后创建 AS；当前尚未转交 |
| `assembly_runtime::RuntimeAssemblyOwner` | 原 instance 保留 exact child LA；原 owner 已分配同代 LaunchOperation、同一 end 与逐项 Source 槽；actual consumer 代码逐项 AcquireSource/retain，循环后进入 idle；Native97 已观察首项 retain 后的下一 Source Start | 沿同一 operation 转交完整输入/Source 并保存 MM result；ordinary MM 接线与全部 Sources 的实际 retain 验收仍未完成 |
| `package_catalog::CallerPolicy` / `package_runtime` | 唯一 Endpoint 仍只授权 direct BootRoot assembler；ReadContentRange 用 WriteTransferred 窗口，Source acquisition 候选沿同次 full-winner allocation 与原 MM stream 的 Begin/Write/Seal/Move | Native97 首 Source Seal/Move/Invocation Close/retain 接续通过；完成全部 Source 与原业务终态后，由 assembler 显式转交 MM |
| `MmBootRegistry` / MM live receive | requester/layout 来自 boot import，原32槽 journal 支持 device/window/anonymous 和 Source factory 身份/phase；尚无 ordinary target/full-input/load operation，未接 sealed Source 字节读取与独立 recipe 重建 | 原 registry 保存尚无 Process 的 ordinary target、完整输入与 Source custody；MM 独立检查后进入原 creator seam，target 布局与 requester Boot AS 分别保存 |
| `MemoryControlAuthority` / `ProductionRuntimeAuthority` | Active MM、AS/resident/fault、Reply/Invocation 已有各自真值；creator lease 目前只在 internal seam 使用 | 同一 production gate 认证实际 MM control 和原 sealed request，并保留唯一 creator/view custody 跨调用推进 |

这些接点分别见 `crates/system-services/src/assembler_catalog.rs`、`assembly_runtime.rs`、
`package_catalog.rs`、`package_runtime.rs`、`mm_registry.rs`、`bin/memory-manager.rs`，以及
`crates/sos-kernel/src/invocation.rs`、`reply.rs`、`production_runtime.rs`、
`lifecycle_ordinary_creator.rs`。下一片修改这些原 owner；AssemblyHead 的 publication
journal 继续只记录 Assembly 发布事务。

原 Package current full-winner checker 现在移交通过同一次完整 mapping/provenance/Native
校验的实际选中 Vec，并在 final Ref/deadline 后绑定 publication；真实 provider 保持它到
late Buffer/Reply 结束。该 allocation 在原 quiescent heap query 内 Drop，随后才清 query
binding，避免 implicit Decommit。它是 private producer input，不是 sealed cache keeper。
私有 v7 Write 把 digest-bound scratch prefix 复制到原 HS journal 的 exact 已物化 cache
page，清零 tail；原 resident 槽在 effect 前保持唯一 Writing，完整回执后才进入 Written。
unknown 只重试同 body，Sealed/Release/ACK 或页复用后拒绝迟到写入。公开 source
factory/keeper、typed Close/transfer/result 与 actual current-MM request 仍沿原 `.3a`
联合交付；不得从这些 private bytes 或 HS Sealed 直接补铸 source handle。

### source 的实际持有与释放

沿原 Package Store 的 SealedObject 合同实现源对象。对象绑定完整 publication/winner、
PackageRevision、object hash、exact range、最大权限、seal generation 和实际 cache/backing
owner；每个 object-page 的 backing identity 与 lease epoch 留在原 resident/source owner。
新公开对象类型只在实际 producer、ObjectAccess、Close/transfer/reclaim 和 consumer 联合
交付时分配 tag 并 hard cut Native major。当前保留 tag 继续为 unknown。

原 Package provider 是唯一 source producer。它在真实 immutable content 校验和撤销写权
之后发布对象，在原对象事实中保持 cache owner 引用；source request 只选择已批准的
publication 和 range。首片沿现有 assembler CallerPolicy 请求，在同一 LaunchOperation
中将实际 source observation/lease 转交 MM。MM 不从请求数字、RawStore Ref、摘要或
已经结束的 ReadContentRange 重建 source lease。扩大 Package caller 范围时须由原
machine policy、初始 capability 和 provider gate 联合批准。

Source acquisition 沿原 Package Endpoint 的独立业务 operation，指定 exact revision
和 object index，首片取得完整已校验对象，不由 caller 提供长度、hash 或权限。
Shared codec、原 machine invocation rule 和 assembler 初始 grant 同步硬切服务合同。
同一次 full-winner/current-trust 检查移交实际选中 allocation；原 NativeHeap 内唯一
MM client 保持请求序列和 pending，Source 请求不改变匿名 heap reservation。实际
key-2 owner window 逐页复制并补零 tail，MM 仅在对应 Published ReadBorrowed 窗口
仍 live 时读取。Seal 得到的唯一 Source 用 canonical zero-bounds exact Move 返回；
原 Package keeper 留在 Source owner。准备后的重验证核原 escrow/reservation，失败
回滚恢复原 generation；未发布结果不可见。未知请求先沿原 Invocation 解析，不能
新建第二 client 或以 error 推断费用已返还。实际 selected allocation 先 Drop，再
清原 query Reply/deadline；该链与 original ordinary Begin/Query/Cancel 共同验收。

MM 的 source lease 在 load-plan 读取、copy、InstallPrepared 和 mapping 借用期间保持
live。私有 relocation/GOT/TLS/BSS/writeable data 走目标自己的 private backing；可共享
RX/RO source 沿真实 ReadBorrowed 引用。一次 source transfer 成功后，原 assembler
只保留该操作的结果与查询身份；unknown 保留原 escrow 和 operation，先解析原 transfer
终态，再决定 custody 在哪一方。

取消在首个 detach 前核 exact source object/page/seal/lease 和当前 backing owner。撤掉
本 AS 的 attachment、InstallPrepared 与 TLB 可达性后，才消费本地 borrow。Package
cache owner 仍持有 backing 时，结果为实际 ReleasedBorrow，不能按“最后一个 Process
attachment”擦除或 recycle；其真实 owner 死亡/eviction 时，仍须先关闭全部借用再释放
backing。private last-reference 则完成原 exact scrub。两种尾段分别留在原 source/resident
事实，不能用第二个 Process attachment 代签 Package owner lifetime。

### 原 operation 与三处真值

| owner | 保留的实际字段与 custody |
| --- | --- |
| assembler 原 instance/operation | 本代 LaunchOperationId；完整 record/Action、AssemblyRevision/PackageInstance、workspace generation、exact child LA；source transfer/请求状态与 MM result/permit/目标观察 |
| MM 原 registry operation | sealed assembler incarnation 与原 launch identity；actual ordinary AS generation/layout；source handles/leases、backing operations、未完成 mapping/install tokens、目标 charge owner 和各类子账；结果不明与终态结算进度 |
| kernel 原 control/AS/resident/fault owner | 当前 MM/control incarnation；原 creator lease 和实际 Staged/Unpublished view custody；源页借用、mapping/PTE/attachment、detach/scrub/root/ASID 与原 held physical fact |

MM 的请求者可以是实际 BootRoot assembler，目标是独立 ordinary SYSTEM incarnation。
ordinary AS 尚无 Process 时，账目绑定 exact launch/AS/target；调用现有 boot requester
resolver 只用于认证请求者。target 不占一个虚构 Boot root，也不从 boot import 构造。
kernel 的线性 lease/view 留在原 control/resource operation 的唯一存储中；AS 槽中的
identity 是原机械 custody 事实。MM 只持 public source/operation observations 和其自身
业务账，不持或重建 kernel-private token。

### 实际请求认证与 Native 入口

普通 layout 创建、查询和取消共用原 MM Endpoint 的一次 operation 协议；创建绑定
原 launch identity、caller-local child LA、完整 target/load-plan 输入和实际 source transfer。
请求、回复、descriptor 与 source attachments 共用唯一 Shared codec。具体 revision、
OperationId/rights/tag、字段宽度、最大数量和 canonical framing 在首个适用实施片联合
登记，machine plan/profile/RootImage/Manifest/StartupData、provider/client 和签名 fixtures
同源 hard cut；本设计不开放尚未实现的操作。

MM 的 kernel 创建入口使用本表真实 MemoryControl 与原 request 的 Reply observation。
同一 mutation gate 按以下顺序核对，全部通过才分配 AS：

1. 从实际 current execution/原 MM table 解析 control grant，核 Active control、原 MM
   StartFact/LifecycleEpoch、boot ledger 与当前 generation。创建只接受 Active MM。
2. 从同一 table 解析真实 Reply grant；`ReplyArena::binding_for_use` 证明当前 provider。
   对其原 Invocation 核 Pending/expects-reply、exact reply binding、原 Endpoint epoch、
   audit interface/operation/policy、实际收到的 request 及 current provider。
3. 从原 Invocation 的 `CallContext` 取 origin/current_sender；首片接受 direct、未 delegated
   的已批准 assembler，核完整 incarnation/context 与当前 StartFact。用户可写 envelope
   或 descriptor 中的 Process/LifecycleEpoch 不作为认证来源。
4. 从原 immutable request 取 launch/LA selectors；在真实 assembler 当前原 table 解析
   live、owned、未 Borrow 的 child LA，核原 intrinsic handle 的零 bounds/stamp 形状、
   exact child generation/revocation 与 scope，以及保存的 parent issuer epoch、当前
   parent owner/closing 状态；复用原 scope 期限、assembly/instance 和创建去重预检。
   child 的权威来自原 Occupied scope 与 SystemLaunchParent，不能给其零 grant 套用
   普通 permits 或新增 grant 域。parent scoped issuer 与 MemoryControl/Reply 的实际
   grant 仍按各自原 admission 规则核验。`CallContext`
   中的 caller-table snapshot 仅为 provenance，不替代当前授权。独立 target/source
   比较由原 assembler/MM consumer 沿 checked NativeLoadPlan/ContentBinding 完成，
   核完整 exact object、range、permissions 和 closure；PackageRevision、同名 provider
   或 scope 数字均不能替代该绑定。

创建成功前 MM operation 已留有此次 source custody 与 charges；kernel retained operation
存储已预留。allocation 成功后的未知回复只能查询同一 operation，不重新 begin。首次
明确拒绝没有 target effect，原 source transfer 的已知/未知结果仍分别收尾。

查询/取消从原 retained operation/held lease 进入机械 gate。原创建的 Reply 到期、已
终结或被关闭，不删除已经存在的 resource custody。当前 MM capability 只认证新的
provider 调用；已死亡 creator 的清理由原 runtime death/teardown coordinator 消费实际
retained custody，不能靠已失效的 LA、deadline 或新 MM incarnation取得旧资源。无法
由活 MM 完成的业务账保持关闭/隔离，直到原 generation/workspace teardown 的实际
终态；不把进程死亡直接解释为某笔 source/backing 已释放。

### ordinary MM 完整输入、内存与请求登记

本节落实原 `2.1y.3a` 的下一联合实施片。它引用 D115/D122/D127 和前述 creator
合同；不是当前可调用接口。当前 Native major17、MemoryControl revision5、SystemMemory
revision4 和 MM Boot EntryContract v4 保持原义。新 wire、SDK、machine 输入和实际
工件在联合实现时一起 hard cut，不能先在当前 revision 下解释下述数值。

#### 完整输入与 Package 的当前事实

MM SHALL 独立消费原 `package-native-core` 完整 checker。assembler 的 plan projection、
`ContentBinding` 列表和转发的 Package observation 都是待比较输入。它们不替代
完整 machine catalog、SOSWSEL2、Native Assembly record、Package manifest/全部 objects/provenance、
current trust、Namespace/State/External 和 actual ELF bytes。

MM 的 CatalogBinding、WorkspacePolicy、current trust epoch/完整 key roster 和选中
source/Action/Entry/resources，由原 machine profile、RootImage、最终 Manifest 与
StartupData 独立批准。不得从本次请求或转发 observation 派生这些期待值。record 的
exact RawObjectId 与原 source/Action 一起绑定收到的 exact target；运行期 AssemblyRevision
和 PackageInstance 名字仍由当前 child LA scope/原 assembler owner 关联，不截断摘要。

完整输入取得沿原两个 owner；原 Source交付时的current winner事实与更晚的Raw Ref
重新观察必须区分，不增加MM的Package caller/grant：

1. assembler 沿同一个 LaunchOperation、child LA 和 outer end，交付完整 catalog/record/source、
   canonical Package inputs、exact target和逐项actual Source。原同次checker保留完整catalog、
   winner record、所有object bytes及provenance；不从结束的query、后来的Head或caller
   observation重建。原Assembly publication journal不参与装载。
2. 实际Package AcquireSource已在原Raw/current-trust/full-winner路径核同store、exact
   winner ID/sequence、完整record/provenance，并复核同Ref/end后，把同一选中allocation
   和publication/epoch/hash/range绑定成唯一Source。MM从自己的当前table观察该实际
   Source；这证明交付时的winner事实及retained custody，不声称更晚重新观察Raw Ref。
   原code Sources覆盖的publication直接复用；完整record中未覆盖的publication，沿原
   assembler现有AcquireSource取得该checked manifest中按object ordinal递增的首个
   eligible existing object，只用于publication覆盖，不建立mapping或新的Sourcekind。
   eligibility沿当前Source factory的完整对象1..1MiB边界与已校验manifest，不由caller
   任选object或自报proof role。无eligible object、错publication或实际容量不足在创建AS前
   拒绝，不由copied observation补足。原machine canonicalPackageInput种类须逐项实际
   验收，不删去必需输入来通过首片，不扩大caller policy。
3. MM 以独立CatalogBinding的check_catalog核完整catalog，再以其中canonical forest顺序
   重建原DependencyBindings::check_forest，核每个catalog Action/Entry/code closure；
   原source forest按完整revision匹配回该catalog，不把两个forest的ordinal混用。MM再走
   原selected-source checker的Namespace/State/External/with_checked_local和
   NativeLoadPlan::check_target_reference，独立核exact target/完整publications/Entry/resources
   及code-member顺序，不比较未传输的assembler projection。每个Source先与对应checked
   manifest的exact object ordinal/kind/length/hash/permissions比较完整Observation和全部
   object bytes；code subset再核NativeLoadPlan/ELF/member closure，publication-only subset
   核对应普通object bytes并保持零mapping。code已有coverage复用，余下proof roster按原
   record publication顺序和上述canonical eligible ordinal独立导出；caller的role/ordinal
   只是待核输入。读取不建立target mapping，copied observation不补足其他Package inputs。

Package 当前full-winner query可能从原NativeHeap请求MM backing。首片沿上述已有
Source事实完成覆盖，MM不反向查询Package，原serialized Receive可继续服务assembler/
Package的内存请求。若后续支持种类确实需要未覆盖的current-owner观察，先在同一
原operation/Receive循环登记分步Start/TakeResult/Close及真实grant/route，而不是
同步阻塞MM→Package→MM。Own guard不提供Package authority，不增加delegation
ancestry或借用caller budget；不新增第二worker、队列或publication/费用journal。

#### MM bootstrap heap

首片采用权威 D122 已允许的 MM bootstrap heap：原 MM ELF/RootImage 的独占 RW+NX
`BootWired` arena 在 Ready 前由原 materializer 完整物化。采用当前 `mem::MAX_PAGES *
mem::PAGE` 的有限容量；当前值为 64 * 32KiB = 2MiB。这是 allocator profile，不是
新的 wire quota。MM heap 的 Page descriptors、Heap/allocator 状态、原 registry 和
recovery controls都位于该 arena 外；只复用 `mem::Heap`，不把 typed registry 放进
block allocator，也不从 MM Endpoint 发 self-RPC。

arena、alignment padding、metadata 和扩大后的真实 ELF/BSS，全部计入原 RootImage
mapping、boot/import 页账、MM root limits、workspace/可靠容量及原 resident/VM 槽预算。
原 producer 按实际 mapped bytes独立批准；不能给 runtime 自报成功、借 recovery reserve
或缩小其他 consumer 的 quota。初始化只接受本代实际 MM 已物化范围，runtime-local
serial owner/epoch 不冒充 kernel ThreadId。首片不扩张或另建 bootstrap registry；失败
保持原 operation/Source custody，走确定的 capacity 取消或原 fatal/D90。

MM 的 allocating checker 使用同一个 heap。原 registry 的操作存储和 allocator 的
控制借用必须分离；调用 checker 时不得持有另一份可重新进入的 `&mut registry`。
请求输入、完整Package bytes、checker temporaries和pending custody的共存需求由
实际consumer验收，不以Source字节上限代替heap admission。原checker仍有infallible
Vec::push/collect；输入try_reserve不证明全部OOM可恢复。可失败路径才返回确定的
capacity拒绝，infallible allocation耗尽沿实际fatal/D90保留并关闭原custody，不宣称
服务可复用或已退款。

#### 联合 wire 落点

适用实施片登记为 Native major18；C4 SystemMemory revision5/operation-set5，原
operation14/15/16分别为 OrdinaryBegin/OrdinaryQuery/OrdinaryCancel；原 u16 operation
roster继续覆盖1..16，不额外建立产品 Endpoint。MemoryControl revision6/operation-set6
在原 type20 下增加 operation9、right `1 << 8` 的 ordinary creator mechanical method。
MM Boot EntryContract推进 v5。旧 exact major/interface/Entry/签名 fixtures由原 gate拒绝。
最终定量规格写入 `docs/interfaces`，Shared 为 codec 单一实现源。

Native18 同批登记 Buffer operation2 `ReadControl`：READ、budget0，Blocking inline2
为本次 caller 的 checked output GVA 与 `(offset_u32 << 32) | length_u32`，length 为
1..480；descriptor/attachments 为零，finite end 保持原 epoch。只读取真正 immutable
Control Snapshot，拒绝 bulk/DMA，原 table/grant/revocation/range 与 uaccess 先于 copy；
成功固定 `[length, 0, 0]`。MM 不从 caller 地址或 cached Header 补造输入。

原 invocation policy 的 304-byte canonical rule 在 byte12 登记 `ordinary_phase`，
byte13..15 仍 reserved0；非 ordinary 规则 phase0，OrdinaryBegin 的七条规则为1..7，
固定 Start/Own/inline2/descriptor3。原 registry admission 与 terminal revalidation 都按
真实 retained request 的 descriptor word0 选择同一规则。Header/Finalize 一项 Snapshot；
Chunk 为 Snapshot 加一项 ReadBorrowed bulk；SourceMove 为 Snapshot 加 exact Source Move。
普通规则之外的原 Buffer policy 不以 budget0 区分 control/bulk，仍由实际 object owner
分类。完整 MM set 为原13条加七phase及 Query/Cancel，共22条；本次 producer per-set
framing ceiling 登记22，原 kernel profile **16 sets / 256 pooled rules** 独立保持，
完整 profile admission 仍核 aggregate。不得把 per-set ceiling 相乘而无意扩大物理存储。

SYSTEM assembler 的普通 Chunk 使用原 MM Endpoint 下新批准的 profile key3、2个4KiB页、
ReadBorrowed/READ/budget1/ReturnOnAnyTerminal。独立 named zero-private RW+NX owner mapping
进入原 assembler RootImage/import/root/workspace 实际页账，不能借原 Package/RawStore
window 的不同 Endpoint custody。原 catalog/raw pair 与 kind 保持；NORMAL 当前 idle
producer 无此第三 mapping/普通调用批准。所有实际 ELF/Manifest/Ready/profile 仍同批重建。


OrdinaryBegin 使用原 caller MM request-id stream；inline2 为 request-id/LaunchOperation。
固定 descriptor words 为 phase/offset/length；字段均 u64 LE，所有未用 words/bytes
必须为零。phase固定七种：Header、CatalogChunk、RecordChunk、SourceChunk、PackageChunk、SourceMove、Finalize。
每帧带原 readonly control Snapshot Borrow（READ、budget0/depth0）；Header 正文保存
caller-local child LA、AssemblyRevision、PackageInstance、原 outer end、完整144B target
和catalog/record/source/Package输入总长度。四种Chunk另带原ReadBorrowed bulk Buffer，只复制本次窗口内
范围；SourceMove 另带一个 canonical zero-bounds exact Source Move。最多两个 attachments，
不混合 bulk 与 Source Move。Finalize只有 control Borrow，offset/length为零。
Query/Cancel仍为inline2，无payload/attachments，可使用原 Own guard-only descriptor。

Package输入按完整catalog forest顺序，逐node编码u64 LE的完整winner record长度、全部
object bytes总长度、provenance长度，再放原record、按其manifest顺序的完整objects和
provenance。record复用原PackageRecord codec；object边界只取该manifest的独立校验
长度，拒绝残留、重排、短读和长度溢出。序列化直接填原窗口，不另复制一份archive。
MM保留唯一私有输入并重建原PackageInput借用，早先Package查询已释放不作为引用。
catalog/record/source总长沿原codecs的完整长度和现行上限，chunk沿实际批准窗口，Source数量
沿原完整 code closure/forest上限；不得用八个 attachment上限裁剪闭包。Header后按原
操作保存实际 cursor；允许原 exact request 重放，拒绝跳段、重复 Source、错长度、
溢出、重排或同 id不同正文。unknown Invoke/Move/TakeResult/Close由原 Invocation
收束，caller不得换一个 Start来重发未知的 Source。MM operation记录真实receiver-local
Source handle/identity，不从 cached observation补铸引用。

Header重放在原真实assembler incarnation/current MM/control/LaunchOperation记录中，
逐字段比较完整canonical正文：LA、AssemblyRevision、PackageInstance、outer end的
epoch/ticks、完整144B target、全部四种输入总长、版本与reserved0。相同正文只返回
原progress/key，不重预约、分配、重置cursor/end或清Source；同request id或同launch
任何正文漂移在新effect前拒绝，并保留原已发生custody。Snapshot handle不同不是正文
漂移，但仍须当前fresh授权；权限到期只能沿held Query/Cancel收尾，不刷新end再Begin。

SourceMove的kernel Receive成功即已把owned Source交付MM。provider必须先沿原
ReceivedInvocation/request/operation接住实际receiver-local handle，再做可失败的
Validate、phase/launch/ordinal/LA/parent与内容检查；这些检查不能反向撤销Move。即使
不存在匹配业务记录，也由原Receive拒绝/cleanup路径持有并关闭该实际引用，或保持
unknown并交原fatal/D90消费事实；不另建引用ledger。Reply/Invocation Close只收束
调用和Borrow，不能代签delivered Source Close。这里的拒绝保证零target-AS effect，
不声称零Source transfer effect；Close失败或unknown保持原custody，等实际终态单次结算。

MemoryControl operation9的固定8-word descriptor为
`[action, reply, creator_key, launch, caller_local_la, assembly_revision, package_instance, 0]`。
action依次为Validate1/Begin2/Query3/Cancel4/Acknowledge5。Validate要求真实本次 Reply、key0和完整原身份
字段；同一 current-MM/Reply/Invocation/direct assembler/current LA gate核对后，只在
原 control operation存储预留身份/容量并返回同一个creator key，不建立AS。MM在取得
这个确定key前不转交Source或推进Begin。SourceMove仍以同一原身份Validate，命中同一
原存储并重验当前权威，不预留第二槽。Begin要求真实Finalize Reply、该非零key与完整
原身份字段，再次重验；早先观察不作为后来的创建权限。
Query/Cancel带非零retained key时其余六字段为零。丢失Validate结果时Query允许key0/
真实本次Query Reply与完整原launch/LA/revision/instance selector：由实际Reply取当前
assembler incarnation，只查与本MM/control和该caller精确匹配的原记录，返回其原key。
该lookup不要求旧LA仍live，不创建记录、AS或引用；没有精确记录返回pending/stale，
不把“未找到”解释成终态或退款。caller selector与namespace仍不能代签授权。
只有 MM 已保留完整 checked inputs、所有 actual Source custody及子账，且 kernel原
operation storage已预留后，Begin才调用现有 creator core。结果只返回 retained key、
原 AS identity和phase观察；首片不安装或交付 AS handle。

kernel creator key由原 retained resource operation分配，绑定完整 MM/control与assembler
incarnations、LA generation/parent、LaunchOperation和 target。move-only creator lease/
physical fact留在原 MemoryControl/runtime operation owner；原 AS arena仍保存机械
identity，MM只持观察与业务账。不得将 lease变成Copy、塞进generic observation，或由
裸AS/selector重新构造。Query/Cancel不依赖已结束的创建Reply；它们只重验当前调用
MM control与原 key custody。held-key Query 还根据原 Lifecycle 的实际 caller termination、
LA/parent/scope deadline 与当前 Clock 事实推进失效 creator 的机械取消；MM 的裸死亡报告
或 selector 不能触发取消。Reserved 只能沿原 lease 成为 NoCreator，Building 必须由
原 physical closure 成为 PhysicalClosed；Unbound、WouldBlock 或未知关闭仍保留原记录。
MM 使用这个实际终态继续原 fair loop 的 Source Close/ACK。MM死亡由原teardown消费
该存储，新MM不得取得旧key。

#### 接受、取消与验收

普通 serial MM client 对 `Phase::Start` 的精确 canonical
`KernelCallError::Kernel(WouldBlock)` 可在原有有限 poll 次数和同一 outer end 内继续。
该拒绝没有发布 Invocation；先关闭本次 owned Snapshot，再显式 Yield，之后重新读 Clock、
拍摄描述符并发送同一个 typed request/id/launch。之前的 `start_may_have_effect` 历史不清零，
SourceMove 不因本次拒绝被推定已经交付。未知或非 canonical 返回不进入此分支，
已交付 Move 的未知结果仍禁止重新 Start；其他匿名内存请求与业务拒绝沿原规则收尾。
有限恢复结束仍由原 owner 保持未决 custody，不能凭 WouldBlock 退款、重置截止时间或增大池。
这是 K 候选的客户端恢复策略；J 现场仅有同步 status10，不能据此确定 audit capsule、
AS mutation/active-hart 或 D130 中哪条 preflight 门实际拒绝，也不把原 J 已知失败收尾定为错误。
后续 RV64 接线审查确认 scheduler Yield 自身也可因 AS mutation 返回 canonical
WouldBlock；L 候选在同一个 ordinary `Phase::Yield` 保留 phase 并返回 Pending，直到真实
Yield 成功后才进入 Clock。连续 Yield 拒绝期间不重拍 Snapshot/Start，也不读取 Clock；
这段有限等待的上界是原 finisher 64 次 poll，不能声称每次拒绝都完成了硬 deadline 检查。
原 outer end 没有刷新，Yield 成功后的首次 Clock 仍必须拒绝已到期的重发。

MM 原 journal状态先保存输入与Source custody，再完整检查；检查完成只表示可请求
Finalize。assembler以同一LA/LaunchOperation和未重置的end发Finalize，kernel在该真实
pending Reply下完成创建预检。首次Building AS与requester Boot AS是不同对象；无目标
Process、ExitOperation、AS mapping或Prepared声明。失去创建回复时只查原 retained key/
原operation，不能再分配一次。完全相同的Begin命中同一原结果，身份漂移零target effect。

取消尚未Begin的已验证记录，沿该原key提交明确的consumed NoCreator终态；不能随后
用同一key/launch建立AS。它不持有physical lease，也不证明Source或业务费用已终结。
已建立AS的Cancel沿现有 creator physical closure：真实Building records/token/fault/PTE/attachment
和剩余预约全部闭合后，才关闭MM持有的逐项 Source引用。mapped execution borrow
未交付，不能把首片取消推论到sealed-unbound。Source本地Close只终结该引用；原
Package/MM factory journal继续等实际最后引用、physical Closed和原ACK，才单次退还
其费用。ordinary目标子账同样只按各自exact terminal计数结算，双方保留unknown和重放
终态；新请求的拒绝不清旧记录或提前复用generation。

Acknowledge复用同一MemoryControl operation9/right/原存储。它要求当前原MM/control
和非零exact key，其余selector/Reply为零。kernel只按原held lease的actual PhysicalClosed
或已consumed NoCreator退休，Building/Unbound/AwaitingScrub/unknown拒绝；不接受MM自报
Closed或裸AS/digest替代该事实。MM先保留确切terminal observation、本operation实际
Source引用和各target子账的已知终态，才发ACK。本target可为ReleasedBorrow而其他cache
owner仍live，不强等整个Package死亡，不擦其他owner的backing；kernel ACK不证明全局
Source PhysicalClosed、SourceFactory ACK或其他Package费用已退款。

unknown ACK沿同exact key Query/幂等ACK；MM用自己原known terminal应答，不重铸lease/
Source或再Begin。原consumed namespace/generation防止旧key/launch alias新槽和再次创建；
absent或低于high-water只能返回forgotten-ID barrier，不推断旧Closed/NoCreator/退款。
k2已ACK不能让consumed prefix越过仍live/unknown的k1。MM自己的caller replay只在fully
settled、确定kernel ACK及真正同sealed caller后继请求relinquish该terminal后退休；
被Query/Cancel选中记录保留，高号heap/其他操作不删除live/pending/unknown记录。
序号/代数耗尽确定拒绝，不wrap。死亡仍由原teardown消费同owner，不借ACK给新MM旧权威。

联合门覆盖全部code/必要publication Sources、Header/Chunk/Move/Finalize真实调用、独立完整checker与
actual Building取消；wrong caller/provider/Reply/Invocation/LA/parent/target/trust/winner/
Source/phase/range、错代与重复Begin必须在对应首次effect前拒绝；已Receive的Move依上文
收尾，不把随后业务拒绝标为零Source effect。还须覆盖Receive后撤LA/parent、错phase/
ordinal/launch、校验拒绝与Close unknown，以及保留完整输入
期间Package需要MM backing的实际请求、lost reply、outer expiry、assembler/MM/keeper death、混合已
发布引用与unknown预约、延迟/unknown ACK、乱序ACK、连续取消超过operation槽数量、
共享Source其他owner仍live、caller terminal回复丢失及slot复用。完整Host、同源Native原预算/全部compiler
layouts和实际Guest各自保全新回执。未实现的wire在当前ABI拒绝；历史Native103与首
Source READ不能替代这一门。当前 `2.1y.3a`、ordinary MM/AS/lifetime、F1/F2与M1保持开放。

### MM 死亡中的未发布 source

实际 Ready MM 的 fatal D90 在原联合 prepare/revalidate 中核未发布 Source 的完整
coverage：原 SourceId generation、producer Process/lifecycle epoch、control object/epoch、
boot generation、创建事实与 retained import namespace 一致，唯一 table token 仍在
原 Source 内且引用数为零。该 owner 产生的私有 witness 绑定原 table 完整 snapshot，
不允许裸 key、布尔值、遗漏 slot 或已外逸的 sealed token 替代。普通 D90、活 MM
取消、child StartPermit 和其他 capability staging 仍使用原严格预检。

全部 lifecycle、ledger、control、fault、provider、WaitCore 预检及重验证通过后，
同一不可失败提交段将匹配的未发布 Source 置 Closing、撤销 control 并冻结 MM。
unknown Prepare/Seal/Close 不阻止已确认的 fatal freeze，也不释放原 SourceReserved、
HS/RP custody、charges 或 pending Prepare。Package keeper 死亡与 MM producer 死亡
分别由各自原生命周期事实推进；其他 MM incarnation 或 keeper 的 Source 不受影响。

原 generation teardown 从 retained Revoking fact 与实际原 custody 推进 Close；实际
PhysicalClosed/ACK 后，先对冻结 Process 的原 `reclaim_table` 完整预检，再消费唯一
token、取消原 slot、仅清除匹配 pending SourceId 并 retire。最终 handle close 仍拒绝
SourceReserved。原 Source/HS/RP/charges 未终结前，MM Process/control/import 与 generation
不得退休或复用。实现验收须覆盖 unknown Prepare/Seal 后冻结与延迟 ACK、重放无二次
释放、错误 incarnation/control/epoch、遗漏或伪造 coverage、其他 staging/任一 D90
预检失败零修改、sealed token 外逸拒绝及旧 A 不清后续 B；当前本联合接线保持开放。

真实 seal→adopt 后，已发布 Source 与新的未发布预约可以共存。coverage 只核原
cap-free token，已采用的引用沿原 ObjectAccess/IPC/keeper 与 D130 closure 消费。
最终 MM Process/control/import/generation 退休前，原冻结表的 typed terminal close
必须在实际 mapping detach 后排空 Source/keeper 引用，再由原物理 owner Close/ACK。
不能先以所有 Source 已 retire 阻断整个 final-release wave，导致唯一引用留在永远
无法关闭的表中；也不能在首次不可逆修改后重跑可失败的整波预检。实际联合接线
须验正常已发布引用与 unknown 未发布预约共存并完整收尾，该门尚未由私有底座验收。

### 完整初始化与初次 PTE 发布

2026-10-15 的后续实现已在实际 MM Finalize 使用同一 `with_checked_plan`，先完成完整
image window 计数及 fallible metadata reservation，再调用原 Begin；checker 已有的
完整 projection 直接 move 到原 MM operation，不重新编码或复制输入 archive。
同一次 plan borrow 中，全部 member image extents 与当前有限 Stack 的双 guard
共用一个 layout registry，并调用原 `plan.place` 核整组 alignment/overlap。Begin unknown
保留同 operation 的 projection/windows/未放置 bases 与原 key、Source 和 Cancel intent。
这只是 MM metadata；当前 kernel 仍仅走原单页 action6，不是完整未发布 kernel views。

内部 `SealedOutput` 明确表示所有最终 readonly 页（包括 RELRO 与只读纯零页）均需
原 recipe 完整物化、Cache Write 和 object Seal，再由原 `OrdinaryOutput` owner 认证。
最终 R 不表示 bytes 已初始化或已密封，也不提供输入 Package Source/keeper 身份。
final RW 且含 file bytes/relocation 的页标为 PrivateImage，final RW 纯零页为
ZeroedPrivate；RELRO 不因原 ELF 段的 W 位被误送到匿名 private-init owner。
后续 backing 接线仍须实施下面的独立输出/私有页 witness 合同。

最终页内容沿同一 `NativeLoadPlacement` 生成，复用checker已有的bound relocation；
整组placement在首个页输出前完成全部base+value检查。单页接口只处理实际LOAD页，
拒绝空洞与非整页缓冲，先清零再复制file交集并写入该页relocation，不重新解符号。
MM在Begin前预留一个临时4KiB页，placement后逐SealedOutput窗口计算原object-domain
的完整页bytes hash并只保存hash。初始LOAD页加Stack不得超过原kernel RP槽数；这只是
必要容量/工作量上界，不授予剩余额度。不得为hash分配整幅image或每个idle operation
各留4KiB缓冲；unknown Begin仍只保留原metadata并走同key Cancel。


2026-10-15 内部 Output 准入已接原 retained creator lease：按原16个canonical位置
保留cap-free Output ID与已消费的security scope；完整cache requests仍只有原sealed owner
持有。新Output复用Source/anonymous/Stack原namespace计数与同一个pending槽，精确
creation重放先于pending gate。该槽可在Output未决期间保留原单个Source NoOwner tag，
settle/retire恢复该tag；它不把Source absence当Output认证，也不另建replay journal。

取消先在原lease保留单调Closing意图。新Output/Stack初始化不能在未知Close期间借
Building状态复活；原Query/ExactBegin仍观察同AS，机械cleanup不依赖旧LA存活。
实际共有Cancel/expiry Query/MM D90驱动先Close并retire未安装Output，再detach AS；
原prepare_cancel/PhysicalClosed/ACK/死亡终结门均要求Output ID排空。当前Output未进入
Live，故该清理顺序只适用未安装cache；Live桥必须改为Closing→AS detach→原Cache
Release/ACK与D130联合终结，不能沿此早ACK顺序处理已发布页。
创建仍是内部API与Host原namespace验证，公开Native/MM创建调用点尚未启用。

2026-10-16 后续内部桥已沿同一 owner 接到 Live：Sealed proof 借用原 Output，
target 借用已重查的原 creator；专用 install 另借原 canonical slot 的 Prepared mapping
及同一 owner retained Active view。内部新增 OrdinaryOutput kind，原 RP slot/gen/GPA
不变，不铸通用 handle，不借用 Package/Source 身份；通用 install、DMA、Bulk 与
legacy scrub 仍拒绝该 origin。完整请求仍由原 sealed owner 持有，Live 只保留完整请求
摘要、原 Output ID、generation 和 lease 来源，并纳入原 leaf/detach digest。

对应 cancel driver 的有 Output 路径已改为原 owner Closing→原 whole-AS D130 撤
PTE/attachment/TLB→原 Cache Release→原 D130 cursor/count/digest 核平→Cache ACK
及 Virtual Release/ACK→retire→AS physical close。Released proof 只能从原 owner 的实际
HS Released custody 借出；专用核平不接受 scrub receipt，不增加回收游标。核平后 RP
仍为同代 CacheClosed，全部页成为该墓碑之前不得发送 Cache ACK。未知 Release 保留
Detached 和原 owner；未知 ACK 保留同一原请求/ID/页代际。Detached 后 cleanup 从原
Object owner 读取事实，并由原 creator identity 与 AS reclaim owner 重查，不能重铸
Building owner。旧 singleton Stack 新准入在已有 Output 时拒绝，故其未安装 abort
分支不可能等待已经附着的 Output。新 typed 两页 fixture 覆盖真实准备/安装/撤销与
Release/核平/ACK；实际 checked-plan creating consumer、完整 batch 与 Move 仍开放。

完整 loader 先从同一不可变 checked plan 收齐全部 mapping/view（含 stack），一次保留于
原 Fault AS 槽；不得先安装 singleton stack view 再另造 image view registry。原 creator
lease 保留各 mapping 的 exact Virtual/Preserve 请求与阶段，仅保留一个当前初始化意图；
页、无 V leaf、resident 与 attachment 真值仍分别归原 VM/RP/initial_reservations。
`AnonymousImportBinding` 只提供原命名空间高水位，不代替目标 owner。

PrivateImage 使用独立的私有初始化 witness，核当前 MM/assembler/LA、key、Building AS、
mapping/page/backing lease、最终 bytes 及摘要。WorkspaceMemory v9 的逐页 Initialize 与
InitAck 复用原 HS operation；未知保留原输入/不可变输出 lease、页和 canonical 请求摘要，
只按同一意图恢复。HS 的单调 cursor 拒绝确认后的旧页再次写入；它不证明 Building 或
无 VS PTE。Kernel 必须在 InitAck 认证后才把该页绑定为 initialized RP，且仍不发布 PTE。
原 Cache Write 与终局 Acknowledge 不代替此确认，新内线不能由旧 Native anonymous op 调用。
ZeroedPrivate/Stack 继续核原 Materialize 的零化事实，不为纯零页增加初始化写入与逐页 ACK。

最终页 ingress 复用原正式 Source Write 的 bounded UAccess 机械模式：小 control Snapshot
只携带 typed 页请求，目的 AS/object/RP/GPA/lease 全由原 creator 导出；从当前 MM 的
已核私有 Ordinary/RW/NX staging 内存，分段取得原至多480字节 permit 并拷入同一
creator operation 的当前4KiB intent。这里的 MM VA 仅是受 UAccess 核验的输入地址，
不成为目的物理地址。全部字节与 zero tail 收齐、固定内容和 canonical Init 摘要之后才
允许第一次 HS Init；copy fault不发送部分初始化。不扩大全局 BufferArena，不把输入
ReadBorrowed bulk窗口冒作重定位输出，也不拼多个control Buffer形成另一引用闭包。
Init或InitAck unknown继续使用该原4KiB内容，不能返回用户态后再从同VA重新取样。
只保留一个当前初始化意图，避免每个页或每个闲置operation重复配置payload；该storage
仍属于原MemoryControl/creator事务，必须绑定原key和页并实测BSS/栈，不另建owner表。
这条实际ingress与loader consumer尚未实现，不能以既有Source Write通过代签。

所有需写入的 private 页取得 InitAck、readonly 输出完整 seal、views 与 leaf 容量准备完成后，
在一个本地 gate 全量准备 move-only RP install/VM map permits；失败撤销全部暂存 permit，
零 V 位发布。短命有界 `MaybeUninit` scratch 只服务本次 gate，不跨 RPC、不成为新 owner
或关闭 journal；实际尺寸与栈必须编译验收。首个 V 位发布后只有不可失败 commit，完成
整组 initial mappings，再允许 MM Prepared Reply。这样不为逐页远程初始化引入部分 PTE
发布状态：发布前取消按原 retained leaf/RP/HS 请求关闭，发布后沿原完整 D130 闭合。
这些接线尚未交付；当前 action6 单页 stack 的有限取消不代签完整 loader。

整组提交的下一实施必须优先复用 VM 已有 `retain_resident_leaf`/原 leaf ledger 与
`prepare_retained_resident_leaf`：不把最多4096页的大 token 数组放到256KiB栈上，也不
新设页池或旁表。权限、MappingId/epoch、AS/layout generation及canonical slot仍由原
Prepared mapping/retained view确定；VM只保存 exact root/path/leaf slot/resident generation，
不能让裸 root/GVA查询成为创建授权。RP原mutation lane须保留exact pending attachment，
AS原initial_reservations保留record和页进度；RPC之间不保留另一个页token数组。
最终先在同一gate核全组retained leaf、RP pending、原owner/Seal/InitAck、无别名/多余页
及完整layout，再从这些原事实恢复短命token并assert-only提交。现有layout seal preflight
要求PTE已齐，不能冒作first-PTE之前的证明；需真实prospective-layout预检。取消先按
同一原owner撤未发布的RP/VM准备，再进入既有D130。LOAD、Stack及其它resident leaf/
alias共同计入原4096总槽，不能在4096 LOAD之外另加Stack；这些后续接线仍开放。

### Move 与结算

当前 internal begin 只分配 AS 并返回 held creator lease，不安装或交付 AS handle。
后续 materialization/MM Prepared 在 kernel 原 owner 内固定 exact AS generation 和原
creator operation；seal 后沿原 typed handle table/IPC transfer 将唯一 AS handle 实际
交付给该 assembler。table 容量和 transfer 在首个 effect 前预检，unknown/lost reply
保留同一 operation 与 escrow，先查询原 transfer 终态；禁止从 query 的观察结果或裸
AS id 补铸第二个 handle。该交付是普通 Ready/Start 闭环的前置，首片空 Building 的
Begin/Query/Cancel 不宣称已经完成。

完整 Prepared Reply 有两次不同的线性转交。第一次在原 IPC 的 Success Reply terminal
赢得并发布 exact AS Move reservation 的同一不可失败 gate：MM 的 retained creator 与
sealed output custody 移入该 AS 的 kernel-private owner，原 key 保留可查询的 Transferred
事实；MM 源槽永久撤空。准备 escrow/reservation 尚可 abort，未成功发布则 custody 仍归
MM。不能等 assembler TakeResult 或 StartPrepare 才移除旧 MM cancel 权；已发布但未领取、
交付失败或 Invocation Close 均须由 AS owner 的 typed abandoned-result closure 关闭，
不复活 MM 源槽。现 generic ObjectAccess 的 AS release 没有这个D130接点，不能假定现成。

第二次是 StartPrepare 从原 assembler table 消费唯一 AS handle，并沿原 common core
在同 gate 将 AS owner/mapping/view/output custody 接到原 permit/目标生命周期；失败
保留 assembler 所持 AS 与 owner。此后由 permit Abort/StartFailed 或 published D90
推进目标资源。MM 原操作只据实际 Transferred 确认关闭自己的输入Source与完成单次业务
ACK；它不再取消目标，不将成功转交编码为 PhysicalClosed/Settled，也不以 Query Stale
代签成功。当前 ordinary wire 没有 Prepared AS result/Transferred，以上是下一联合 hard cut
的合同，首片 Begin/Query/Cancel 与 action6 取消不能声称已经交付。

未 Move 的 terminal 先关闭本 AS 的未完成 install tokens，按 2.1y.2a 撤掉 PTE、
attachment 与 TLB 可达性，再关闭本 AS 的本地 execution borrows，取得实际
ReleasedBorrow 和所需原 private scrub 事实；这些全部闭合后，才释放 empty root/
ASID 并形成物理终态。仅用于 source 取得、尚未绑定 target 的 prepare handle/transfer
和业务账尾段分别留在原 operation，可以等待 source owner 的实际确认；它们不代签
尚未释放的 execution borrow。空 Building 的首片不能证明 mapped borrow 生命周期。
MM 最后核 source/backing 各项 exact terminal receipts 和实际计数，完成 HiveBase/
workspace 父账与目标子账的单次结算。
local PhysicalClosed、generic Close、provider 回复成功或 elapsed deadline 均不能单独
触发退款。失去回复时原 MM operation 保留 terminal/settlement 结果，重复返回该结果；
旧 generation 的退款或清理不能作用到复用后的对象。

### 下一片交付与拒绝门

原 2.1y.3a 先联合交付真实 source custody 与 current-MM/sealed-request 的 Begin/Query/
Cancel：从生产 assembler 的同一 operation 取得 source，经原 Package/MM/provider/
kernel 入口建立真实 Building AS，再实际取消、释放源引用与结算。Host 机制测试、
同源 Native/原预算门和实际 Guest 请求分别验收。最早空 Building 的取消测试只证明
该阶段；mapped/sealed-unbound、Prepare 各类拒绝和成功 Move 保持后续联合门。

Source 消费前先补原 typed Source 的 READ Observation：当前持有者通过 Blocking
inline2 `(local_va, 200)`、finite deadline、无 descriptor/attachment 请求原 200B
Observation。内核核 exact 本地 Source generation、READ grant/当前 ceiling、revocation、
Sealed/live references，再以当前 Thread/AddressSpace/SATP 的 bounded writable permit
同步复制；返回长度 200，剩余结果 words 为零。调用 deadline 在当前时间达到时失效，
grant ceiling 仍沿原 inclusive 边界。复制失败时调用方丢弃整个缓冲，Source/keeper/
residency 与账目不变。原 assembler 在 acquire 成功后、原 retain 前将整个 ContentBinding
与同次 checked 期望比较；seal_generation 仅作原 seal 观察。该 intrinsic 不要求 MM/
Package 身份，不建立新引用/owner/AS，也不提供 sealed payload 字节。后续 MM admission
仍独立核实际 Reply/direct assembler caller/route、child LA、完整 winner/load plan/trust
输入和原 source custody，不能用 Observation 代替这些门。

#### Source sealed content READ

MM 的完整对象检查需要实际 bytes。Source owner 已持有完整 immutable binding，HS
原 CacheResident journal 持有 exact page/extent/lease；读取直接沿这两个 owner 进行。
不另建页缓存或 Source journal，也不将 CacheBacked 槽解释为普通 AS 的 Live 页。

Native major17 的 `ReadContent=2` 固定 Blocking、inline2
`(local_va, (byte_offset:u32 << 32) | byte_length:u32)`、finite deadline、无
descriptor/attachment。原 Source 创建界已限制完整对象小于 u32 范围；每次读取
1..480 bytes、不得跨4KiB页或越过完整 ContentBinding，地址加法溢出拒绝。沿原
Observation 相同的当前 READ grant、exact generation、clock/deadline/revocation、
Sealed/live refs 门；当前 Running Thread/AS/SATP 的 writable permit 在访问前完成。
成功结果为 `(byte_length,0,0)`，失败时整个用户输出必须丢弃，包括已写前缀。
读取不创建或消费引用，不消耗 budget，也不修改 keeper、custody、hash 或费用。

私有 gateway v8 的 `Read=10` 使用原 CacheResident 完整 operation request、page
index、exact GPA/lease；请求 payload length/digest 为零。HS 在原 stopped workspace、
hgatp、InventoryFrozen/bound generation 门内重验原 Sealed operation、owner tag、
resident bit、FrameLedger lease 与当前 R/R|X leaf，随后从原 lease 复制整页4096 bytes
到原 disjoint scratch snapshot。成功回复保持 Sealed，echo 全部身份并以独立
`ScriptOS Cache Page Read v1\0` 域绑定整页；错误回复不带 payload length/digest。
控制页仍为4096 bytes、canonical304 bytes；v8 magic/version/message domain联合切换，
不接受v7。Native17同源更新requirement、签名producer/Manifest/EntryContract和dispatcher，
不留旧major解析/route/alias。

公开匿名 MemoryControl op7 不获得 private Read10。typed request 的 validate/to_words
与 raw decode 都须拒绝 Read；其余字段合法的 Reserve 请求也不得绕过此边界。Host
分别验证 typed 校验、编码和 golden raw10 拒绝，保留合法公开动作往返及私有 sealed
Read 成功往返。该联合接口切换差异归本有限读取任务（review v310 C1）。

HS 仅在 authenticated success 时 release-publish 同一scratch及控制回复；VS 在原
唯一同步 gate 返回后 acquire-read 原scratch，核全部 request/页/lease/correlation、
Sealed、4096 length与实际digest，才取对象内的所选范围。共享scratch与kernel work
page在成功和任何拒绝/unknown/digest错误/user copy失败的返回前清零；清零失败不能
回到VU。下一次请求不得使用上次scratch作为结果。没有新4KiB栈数组、GPA裸slice、
映射授权或关闭终态。unknown read可按同一现有引用重试，不推断任何退款或physical ACK。

Host 验证原Source/table/HS journal与实际data plane的正常读取、RX/RO、尾页、越界、
错误operation/page/owner/lease/leaf、Building/Closing、错代/撤销/期限、reply drift与
stale scratch；状态、引用、resident/virtual/Preserve和业务费用须保持。随后核同源
Native原预算/全部compiler layouts及实际consumer Guest copyout。MM 的真实 Reply/
assembler/LA/full-input checker与ordinary Begin/Query/Cancel继续在父3a接线；这个
读取入口单独不能认证完整recipe、建立AS映射或关闭M1。

本片必须观察真实 source/page/backing owner 和账目变化，覆盖 wrong caller/control/
reply/endpoint/interface/policy/LA/target/source/seal/generation、重复 begin、source transfer
unknown、lost reply、MM/assembler/provider 死亡与 slot 复用。拒绝在首个 effect 前保持
零 target 修改；source/backing 未证终态时 charges 保持。首片中的实际 native 调用不能
由 Host fixture、boot materializer receipt 或旧 SYSTEM9 Ready 代签。

Source 的业务 ACK 由原 owner 保留 Waiting/Acknowledged/None 事实；物理 Closed 与已
提交 ACK 都不证明 MM 已取得 known-success。ACK 结果未知时，原 MM namespace 仍阻塞
更高 Source Begin，并可对同一 Source/producer 重放 ACK。更高 Begin 只能在自身全部
实际 admission 预检通过后，按 exact acknowledged fence 退休旧 owner；错误的新请求
不得清除旧终态。MM death 沿原 D90 取消业务等待。Unallocated 固定为 consumed terminal。实际 current-MM Cancel admission 先确认
无原 owner、无未知 Prepare 或尚未 known ACK 的 Closed fence，再按 exact producer
incarnation、virtual/cache pair、object/map 在原 pending 提交 NoOwner tag，并消费原
namespace 边界；该 tuple 不得再出生。Query 只能重放精确已提交终态；generic status、
缺身份、跳号或 high-water prefix 均不证明无 owner，不能退款。更高成功 admission
可替换原 tag，拒绝请求保持原记录。tag 不持有 Source、backing、handle token 或费用。上述接线和未知 ACK/空槽/匿名 interleave/
incarnation/death/reuse 联合验收仍在本项，当前候选代码不构成完成证据。

materialization 接着沿同一 operation 交付原 checked NativeLoadPlan、整组 placement、
真实 private/immutable backing、initial views 和 seal；再接普通 StartPrepare/Abort/
Commit、current/pager/typed Ready/Exit 与 Completion。完整 2.1y.2/.3、F1/F2、login/
shell、`/app`/`/deps` 和 M1 仍以各自实际门为完成条件。

## F1 machine SYSTEM authority 接点草案

状态：内部有限记账机制已实现并验收（task 2.1u）；machine source/ABI15实际交付仍待
联合实施和验收，完整2.1/F1/F2保持开放。本节落实既有machine policy →
assembler scoped grant → exact System LA，不新增第二条Start事务。

### 批准来源与同一LA owner

当前boot source、WorkspacePolicy、AssemblyHead和checked initial slots都是输入事实。
在原`MachineInitialHandlePolicy`的exact plan digest/index上增加机器独立批准的普通SYSTEM
assembler授权行为，沿原InitialHandlePlan、generation admission、materializer预留/发布进入
本地assembler初始表；不从source声明推导该授权。workspace/generation继承原机器批准的
root context；另明确普通授权的Clock窗口、允许的Native class/exact ABI、同时持有的
narrow authority上限，以及outstanding draft/累计staged handle上限。这些不是复用boot
root launch timeout或WorkspacePolicy总资源数的别名。

继续用原`HandleType::LaunchAuthority`和authority table。machine-issued scope只授权
当前workspace/generation的SYSTEM assembler签发，不能直接StartPrepare，也不能派生
User、BootRoot、其它workspace、其它ABI/class或超过父scope的deadline/预算。可信
materializer产生该scope，普通caller无法提交一份scope替代它。原exact LA仍只保存已密封
`System { assembly, package_instance }`；StartPrepare继续从这个narrow scope派生身份、
核原MM seal和descriptor全等，不从descriptor取得启动权。语义操作号与ABI hard cut
在共享wire注册时确定；当前没有新增opcode。

### 原assembler的名字与目标关联

沿[装配身份原合同](../poc-to-target-cutover/assembly-identity-design.md)，唯一assembler
owner维护完整committed record、checked deployment/projection与本代局部名字的关联。
先核原committed journal/Head资格、exact Store/workspace/source、当前publication/trust和
完整保留，再给该不可变record和实际部署projection动态分配非零u64名字。未提交candidate
不进入可启动关联；相同record/相同projection重复消费使用原名字，changed provider/选择
产生不同binding，不允许已有名字改指另一projection。RawObjectId、内容摘要、Ref sequence
和host输入ordinal都不转换为运行名字。不同Action若选择同一个已检查部署，消费同一
package-instance关联。

AssemblyRevision与PackageInstance关联分别结算：每个不同的完整committed record固定
一个新的AssemblyRevision，旧record仍保留自己的名字；新record中的instance不能因此
全部重分配。原`NativeDeploymentBindings::correspondence(previous)`先联合声明键、完整
related projection、Native依赖及跨root共享拓扑给出对应事实，assembler再核同一受权
ordinary SYSTEM部署realm/workspace及runtime generation、本代已有对象关联、当前授权
与lease/reclaim状态。通过这组核对且
相关输入/拓扑未变的instance必须沿原关联复用PackageInstanceId；缺少对应的受影响组
才分配新名字。不能只按逐节点digest合并共享provider，也不能把静态对应当复用授权。
无关Action变化允许保留instance，但新record的Action/LoadPlan仍绑定新source和新的
AssemblyRevision，不能换用旧plan。完整旧record与相关关联仍由原assembler owner保留，
不建立kernel业务名字表或另一份grant registry。

名字在首次向MM/LA/Start事务暴露之前固定；失败重试沿原owner关联继续消费，不重新分配
同一启动目标的名字。单调计数耗尽拒绝，不回绕，也不因一次prepare失败回收已暴露名字。
M1 当前 assembler 是 WorkspaceSeed BootRoot；它的死亡不会自动终止仍活跃的
Foundation MM。原 Lifecycle 提供实际 termination，MM 原 fair loop 通过 held-key Query
推进 creator 取消与 Source 收尾。本片不增加同代热恢复或名字 registry。
新代可重新分配局部名字，旧workspace/runtime/capability代际必须先失效。旧Action/进程若
仍可观察，其exact record/projection与名字关联保持；后续F3/F4通过原owner持有这些关联，
不得让新Head覆盖旧关联。

原assembler在当前受信scoped LA下请求收窄，kernel只核原capability、scope、完整代际、
deadline及资源上限，把该owner选择的exact名字密封到原System LA；不解析Package或
Assembly业务bytes。请求者须为该machine-issued scope绑定的原owner进程代际，不能凭
同一个PID/角色名、猜中的ObjectRef或移到另一表的观察引用签发。User admission仍由其
独立来源产生exact User LA，不经这个SYSTEM issuer scope。

### 容量、失败与生命周期

本代实际kernel features为`c4-memory-import,default,formal-m1`，原LA表11槽，SYSTEM9
root占9槽，normal占本地原root数。原generation准入必须同时计算root、scoped issuer及
ordinary narrow authority占用；每个新producer先预检scope/table/object容量与全部预算，
失败不安装handle、不留下半mint或错误退款。不能只按root roster通过准入，也不据此
增预算、提前撤销root权限或删除现有检查。

收窄是本机同步内核capability事务：可失败步骤在发布前完成，成功返回的LA与原caller
表一同提交。assembler先固定目标关联再调用，明确失败可重用该关联；异常成功结果或
owner死亡进入原终止/回收，不能凭unknown重复签发。StartPrepare/Stage/Commit仍使用原
LaunchOperation与重放规则，无另一个持久业务journal。

### 父子额度与原permit结算

machine scope的draft/staged数是跨全部派生child的aggregate outstanding quota；child
请求数是该exact scope的ceiling，不在derive时预付全部ceiling。machine另批准同时存活
的child LA槽数。原LA表增加issuer状态，保存owner完整Process ObjectRef、workspace/
generation、exact ABI/class、deadline、revocation epoch、closing位及上述三个计数。
exact child仍用原LA状态，另保存父ObjectRef与签发时的父revocation epoch。只支持这
一层收窄，child不能签发child，不增加通用ancestry表。

derive预检child ceiling不超过父ceiling、deadline不超过父deadline、owner仍Live且
same generation、父未closing、child计数与空LA槽、caller结果槽及全部descriptor门。
全部通过后才同时占child LA槽、增加父child计数并安装caller本地handle；失败三者均
不变。derive不扣draft/staged，不存在“拿到一个child就预付其全部未来启动”的预算。

StartPrepare在原全部预检后，同时从child与父各扣一个draft，并在原Prepared permit
保留最小父debit来源（父ObjectRef和签发epoch）。它随原permit转为Consumed/Aborted，
不依赖child槽仍存活；StartPrepare拒绝不扣账。所有普通staging入口先预检child与父
staged总数，然后在原成功staging同一commit各加实际数，失败不改两侧。Commit与Abort
只从两侧减实际staged数，父退款从permit保存的来源查找，不能经已回收child槽猜父。
draft直到原`recycle_permits_of(target)`的D90 finalization才给两侧各退一次：child仍是
exact generation才退child；父仍是exact ObjectRef generation才退父。父撤销epoch变化
使Prepared不能commit，但不禁止原debit完成退款；父generation变化绝不退款给新对象。
原permit的`target_finalized`/observation状态继续保证重复Completion或Close不重复结算。

只有该child不存在Prepared permit且staged为0，才允许typed Close退役child LA槽，
并从exact父generation减一次child计数；Consumed/Aborted的原StartFact与父draft debit
继续由permit保留，Close不归还draft。Movable/Prepared期间不得借Close提前归还额度：
先沿原StartPermit Close/Abort及typed D90收口，再退役child。issuer Close/撤销先标
closing并使全部未提交派生scope的父epoch重查失败；父槽在child计数、outstanding
draft和staged全部清零前保留结算状态，三者清零后才推进generation回收。owner终止
在原lifecycle停止准入接点关闭issuer，prepared coordinator与初始表沿原D90清理；
父owner的finalization不能替仍未finalized的target退款。

closing之后derive/Prepare/Stage/Commit拒绝；Close、原Abort及target D90仍能完成。
terminal清理只核保存的exact issuer ObjectRef generation、child/permit状态及实际计数，
不重要求owner Live、owner当前Process槽generation、仍有效的grant/deadline或未撤销
epoch。父owner先finalize，迟到的child Close/target D90仍沿原父结算状态清零；旧代
terminal不能触新代。新issuer的explicit revoke及max-epoch路径都先置closing，不能
直接走当前exact LA的Vacant/advance-generation分支。revocation epoch已经u32::MAX
时仍可通过closing位撤销准入并完成结算，不递增回绕；全部计数清零才回收/退役槽。

实际SYSTEM9/11槽序列为：9个原BootRoot LA、1个issuer、最后1个narrow A。A Commit
释放staged但占父draft；A的permit已Consumed后，typed Close只退A的child槽及child
计数。随后可在同一个LA slot的新generation派生B，条件是父仍有draft额度；A Live与
B Live同时各占一个父draft。A旧Close不改变B的usage，A的D90只还自己的父debit并
跳过旧child generation；B的draft仍占账。父draft若为1，A未D90前B的StartPrepare
明确ResourceExhausted，即使LA槽已经空闲；这不是扩大11槽或提前撤销BootRoot的理由。

当前generic Close只删LA observation，ObjectAuthority不回收其lifecycle槽；当前
published D90也拒绝LA handle。这两个真实接点必须随本片接上原LA typed terminal：
preflight full handle/object/owner generation及permit状态后，在同一不可失败尾部提交
handle Close与authority结算；generic Duplicate/非typed terminal不得复制或绕过此闭环。
published D90原handle snapshot/preflight/commit须包含该typed LA路径，不能让新初始LA
在owner退出时落入UnsupportedOperation。BootRoot原LA reserve/reclaim合同保持原owner。
local Close仍遵循原“只摘除exact handle slot、不要求provider存活”的合同：若该LA
ObjectRef已是旧generation，只关这个本地观察，不改复用槽中的对象或计数；current
generation才执行上述typed结算。generic Move保持原capability转交规则，派生操作仍核
factory绑定的原owner，移动factory不能把签发权变成接收进程的角色权限。owner停止时
沿原LA表中保存的owner/parent绑定关闭其issuer及未提交child，不依赖handle还在原表。
不为此增加另一份handle来源或authority ancestry registry。

### 实际wire与运行时路由

共享LA注册保留StartPrepare operation 1，计划新增SYSTEM issuer的收窄operation 2；
exact Native major硬切15，拒绝旧major executable/descriptor。收窄调用沿原Blocking
CapInvoke：零inline words、零attachments、原immutable Buffer descriptor；payload固定
六个u64 words，依次为AssemblyRevision、PackageInstanceId、deadline ticks、ClockEpoch、
child draft ceiling、child staged ceiling。两个名字须非零，ClockEpoch/draft须精确u32
且非零，staged须精确u32（0表示不允许staging）；workspace/ABI/class继承父scope，
调用者不能在descriptor替换。禁止
delegation-parent/own-guard、非canonical shape及额外words，reply为`[new LA,0,0]`。
meta Close继承原零deadline/零descriptor shape，typed LA路由按上节结算。

共享BootHandleSourceKind增加ordinary SYSTEM issuer来源，原Machine publication profile
独立批准其完整scope/三个ceilings；source intent只选定本root/current plan row，不自行
批准scope。原generation capacity reservation加入真实issuer LA槽，materializer绑定其
已经保留的assembler Process ObjectRef与批准workspace/generation，并在原初始handle
transaction发布。shared wire/Native规范、Runtime trap wrapper、实际formal Native
dispatcher、RootImage/Manifest/Profile/EntryContract及签名fixtures必须同源更新。实际
dispatcher从原current execution gate得到caller Process与Clock，使用原本地table；
不得只给host dispatcher添case后声称生产入口已接通。不能在derive内部调用provider IPC
或分配heap。同步syscall失败结果保证零签发；成功返回一个已安装的exact LA。调用返回
值非canonical或owner死亡沿原终止处理，不能把unknown当明确失败再次derive；后续
Start操作继续沿原LaunchOperation，不新增通用journal。

### 本接点必须验收

独立机器批准与exact初始表交付；wrong workspace/generation/owner、scope扩权、User/
BootRoot借权、过期/错ClockEpoch、counter溢出与capacity不足的零修改；相同目标关联
稳定与不同provider的名字分离；全部stage/commit/abort/close和旧generation退款；原实际
Native编译/预算及SYSTEM首次/同盘新代的grant观察。纯host mint通过不关闭actual F1/F2，
首次ordinary VU、pager、MM Prepared、Exit/Fault与Completion仍按原F2联合门验收。

内部机制片先限于原LA表、permit和typed reclaim seam，不改变当前ABI14已注册
MetaClose/Duplicate/dispatcher/descriptor，不启用operation 2，也不发布production
issuer初始capability。不增加临时feature、双ABI或兼容分支。上述wire/初始表行为一旦
实施，必须与ABI15、机器批准/容量reservation/materializer delivery及实际dispatcher
共同切换。原runtime名字owner及跨record关联仍须由生产assembler单独接线。

## 独立审计 6.3：完整 provenance 集合

原 `DependencyBindings::check_forest` 经 `check` 将每包完整 provenance blob传入
`native_elf::verify_package_provenance`，后者返回单份事实并要求strict512-byte输入。
因此格式已允许的两份同key不同history证明在graph层被InvalidLength拒绝。
本项在原core补集合检查：完整self-content只检查一次，按原512-byte边界遍历，
验证完整bytes严格递增、每份同重算revision与独立当前epoch/full roster的签名。
集合返回unit一致性结果；原单份fact仍只描述那份attestation。输入原slice借用，
不新建证明archive/owner，不以trusted key数量限制证明数量，不跳过后续证明。

真实两包Native图及其canonical forest重建覆盖合法同key多history与第二份错误、
重复/反序、旧epoch、撤销key、wrong revision、空与非整份拒绝。原预算和当前
wire不变；完整输入RootDescriptor映射绑定、MM实际转交/heap/creator仍归原联合实施。
这项审计修复独立于joint7，验收后才恢复联合改动，证据见
[原task6.3](evidence/20261012-graph-provenance-set.md)。

原Native sort proof的wholefile指纹覆盖这两个core模块；任何变化先拒绝并要求
完整sort/call/type closure重审。新增set遍历不引入排序或递归，512-byte比较不
改变原排序元素界；它仍复用既有self-content检查的分配路径。重审登记后只更新
两处指纹，不修改Rust排序递归下降、输入数量或Stack/SP门。verifier作为独立
verification input绑定fresh Native回执，不把历史失败或source-only审计当Native通过。

## Root：跨调用的原布局准备边界（2026-10-16）

整幅 image 的页准备不能在内核栈保存最多4096份 RP/VM token。当前先实现
Output-only 的内部机制：完整 canonical records 一次进入原 AS 的
`InitialMappingReservation::RetainedPrepared`，完整 view set 一次进入原 fault
custody；短 RP install token 消费为原 Live slot mutation lane 的 exact pending
attachment，VM 的原 retained leaf ledger 保留同一零 PTE 路径。跨调用只保存这些
原记录及 mapping 页计数，不新增 owner 表、逐页 token 数组或回收 journal。

原 namespace 的 MappingId 按对象创建次序分配，与 canonical slot 无关。最多16个
views 在局部数组按 MappingId 排好后交给原 fault gate；AS slots 继续按 canonical
slot 记录。所有 Output 必须先 birth，再固定完整 records/views。原 AS 一旦含
Output 的 Prepared、RetainedPrepared 或已发布 mapping，新增 Output birth 就在
纯 namespace preflight 后拒绝；已有对象的 exact replay 仍先于该门处理。
这样保留原 pending/WouldBlock、零名字消费和 Stack-only 合同，无需另存 frozen flag。
这是对 `ORDINARY-LAYOUT-OUTPUT-SET-01` 的实现处置；不能扩写成已发生的 Guest 故障。

每次新页准备重验当前 MM、LA、creator、Sealed owner 和原 mapping/view，精确页重放
只核原 RP/VM 对。整组提交前，原 VM 完整零 PTE root 遍历与原 RP pending attachment
集合必须等于所有 record 的完整页集；随后同一 gate 内恢复短 token 并以断言式尾部
提交 attachment、PTE 与 AS 页进度。没有每页容量申请、IPC、时钟读取或可传播失败。
取消在原 owner Closing 后完整核对已准备 prefix，再反向撤 RP/VM/AS 准备与 views，
随后进入原 whole-AS D130、Cache Release/ACK、retire 和物理/业务关闭。LA 过期只撤
创建准入，不能阻止这条机械清理。后续页准备失败可能留下尚未 attached 的同槽 Live
页，原 Output owner 仍负责关闭；零 PTE 承诺不等于所有局部状态毫无变化。

这不是完整 image 创建交付：当前 API 只接受 Output 且拒已有 Stack/live mappings，
不产生 InitialLayoutSeal，也不提供成功 batch commit 的 wire 重放合同。原完整
checked-plan placement 的实际 consumer、PrivateImage Init/InitAck、ZeroedPrivate、
Stack、首 PTE 前 prospective seal、PreparedReply AS Move 与 actual wire hard cut
仍必须共同收口。当前 Host fixture 或未发射的 creating 函数不能代签这些运行/资源门。
原有限 capacity 的扫描保持有界，无新增常驻索引；真实成本以本片 ELF 和原资源门为准。

## Root：PrivateImage 初始化与原 canonical backing custody

原 creator 的16个 canonical slots 使用同一 `initial_backings` 集合，variant 为原
Output ID binding 或真正的 Private window。Private variant 自己保留原 Virtual/
Preserve request、record 与确认前缀，不伪造 Cache/Source、不使用公开 anonymous
operation 授权。不同 Private record 的重叠在名字提交前交给原 mapping validator
拒绝。所有 variant 都必须真正关闭才可完成原 creator/AS/MemoryControl 退休。

一份完整4KiB初始化意图属于原 MemoryControl，不能复制到每个 lease/页。生产 staging
快照入口重验 current MM owner，通过原≤480B UAccess permit 只读取 private Ordinary
RW/NX范围；完整 body、zero tail 和Init message digest固定之后才允许第一次HS效果。
未知重试只读原body；同一页改地址/长度是StalePermit，另一owner争用是WouldBlock。
HS的原Preserve operation已拥有自己的Init cursor/nonce，Kernel不另建HS journal。
Materialize/Init成功均不能把PrivateImage置OwnedInitialized；只有精确逐页InitAck
认证后，原RP slot/generation/GPA取得初始化身份并推进原window确认前缀。此时仍无PTE。

当前未发布Private关闭先核完整RP前缀没有VM引用、关闭RP准入，再沿原Preserve/Virtual
请求查重、终止及terminal ACK。未知Init/Ack的原body一直保留到原两terminal认证、原
RP generation实际退役才擦除。实际cancel driver先驱动此关闭链，再回原AS回收路径；
不要求已过期的创建LA重新授权。未进入Preserve阶段时不能凭本地状态杜撰“已关闭
Preserve”，只机械关闭已可能发送的Virtual请求。

这是完整private初始化所需的原owner接点，还不是实际整幅创建入口。组合布局尚未接通
期间，旧Output-only target/layout遇Private拒绝，Private也不借旧singleton Stack
或已固定Output records准入；不能把两个单类路径拼成部分已发布AS。最终joint必须用
原完整checked-plan同时准备Output/Private/Zeroed/Stack、容量、views/VM/RP与prospective
seal后一次提交，取代这一临时边界。PreparedReply/Start的AS Move、真实MM dispatcher、
wire/Native/profile hard cut、新producer及Guest仍开放，不继承Host或旧ELF资源证据。

## Validation
从SDK clean build真实包；登录后single-member运行、资源与CompletionRecord；Promote/Head每持久点恢复；多版本deps调用、旧Action pin；ASLR/guard/W^X、heap合法fault/unknown/D90；wrongUser/namespace/EnvView/handle和过期deadline拒绝。host与ELF通过不代签VU first-entry。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出F1, F2, F3, F4, F5的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。

### Oct16：Private Release 与 D130 的同一身份尾程

已安装Private的原Preserve认证Released只能借用原creator window取得typed proof。
原D130逐页planner在唯一cursor/count/digest上核平后，RP保留为同generation的原
AnonymousReserved closing身份，直至该window原Preserve和Virtual terminal ACK齐备才
走原finish回收。未物化尾页不造RP，未知Release/ACK不改变原请求或提前退款。runtime
先whole-AS detach，再按RP identity与原lease Private槽共同判别owner；Anonymous
来源不能单独判Private，因为旧singleton Stack共用该来源。seal后而尚未Move到
DraftBound的原creator仍可走相同D130取消；Move后由原process/Start清理负责。

原seal的纯记录/窗口/StartupData/Env验证已抽取供prospective candidate复用，真实
PTE/reservation核查保留；Entry/SP/TLS仍归原InitialThreadPlan/Start阶段。candidate
当前只读且没有生产combined调用点；不得由本片test/资源门宣称whole-image原子seal、
实际创建、AS Move或M1已完成。

### Oct16：统一 retained 全组 seal 线性化点

Output、PrivateImage、ZeroedPrivate、typed Stack共用原creator canonical16槽。Private
window完整Ready才可进入统一records/views；RP原RetainedInitialInstall与VM原retained
ledger保存跨调用准备，完整集合校验前零PTE。生产batch入口同时要求shared pure seal
预检和exact pager/view/record/RP/VM closed-world证明，随后同gate不可失败发布全部
PTE、records和InitialLayoutSealed。无seal批提交只供cfg(test)旧夹具，不是生产替代入口。
取消先撤原完整准备前缀再close Private；已seal则原whole-AS D130及真实Release/ACK。
ZeroedPrivate内部固定zero body走同一个Init intent链，禁止借用户staging提供其内容。

Kernel机制已用真实五window夹具覆盖；实际MM still旧15image+singleton Stack，尚未
计StartupData独立槽。实际consumer必须在原16槽内计StartupData/Env，NoEnv最多14个
image windows，不能用Stack冒只读StartupData或扩大pool。实际wire/AS Move/Start/
Guest与其自身emitted资源仍是M1未完成项。

### Oct16：Root 收口实际创建和两次 Move 的实施边界

当前 WIP 已在原 checked-layout 路径独立计入 NoEnvironment StartupData 和 Stack，
最多14个 image windows；StartupData 来自本次完整 checker 的实际 EntryContract，
使用 shared 的唯一固定 header encoder，先 parse 和 check_startup_header，再进入
Begin。MM仍只有布局元数据，尚未创建对应 Output 或返回 Prepared AS。

Output 与 Private 共用原 MemoryControl 的一个4KiB body和一个互斥typed intent。
未知 Write 不重读 staging；只在原Write已认证并由RP消费、或真正关闭ACK并退役该
Output后清除。HS原Write允许相同digest/bytes重复制，未承诺物理copy只发生一次；
不得新增去重journal或用发送前失败的fixture冒称已apply后丢回复。

后续创建wire沿原op9 hard cut，与Native/profile/producer和实际MM consumer联合切换，
原全局15-word descriptor上限不扩大。完整16个placement可用八个packed u32页索引
表达，余下字段保留规范零值；页索引只允许SV39低半用户范围，零代表absent。pager、
namespace、charge和backing identity由原当前授权和lease推导，不从wire接受。创建、
逐页填充、Output Seal、全组prepare和联合seal分别推进原状态；每次HS effect前后
重查当前MM、原descriptor、deadline/LA及Ready pager，已确认前缀重放只读原状态。

AS结果必须是新协议中明确的成功结果与唯一Move attachment；现有零attachment的
Begin/Query/Cancel观察结果不能偷带AS。仅真实IPC result publication允许MM→AS
custody转移，provider Success、准备token、terminal winner或裸AS identity均不能
单独代替Move已交付。准备失败、losing Reply和发送未知保留原MM custody。

为控制空间，backing payload继续只占原16个operation槽；增加单调的owner区分并以
exact AS slot+generation做有界反查，不复制16个backings到每个AS，不建sidecar表。
首次Move真实发布之后，MM cancel/死亡清理不能关闭或清空此AS-owned payload；
原generation retirement必须等待它真实关闭。StartPrepare第二次Move仍沿原完整
LA/target/seal/Entry/SP/TLS校验；拒绝保留assembler持有的AS handle。其后无论
StartFailed还是Live退出，都在原D130单一cursor内按同一payload区分Output Cache
Release和Private Preserve Release，消费真实receipt并完成各原terminal ACK，才能
退役backings及AS。尚未实现的接口/移交/回收接线不能用本片机制测试代签。


### Oct16：Prepared 回复与 PM 启动消费的精确边界

MM Finalize 的成功结果固定为 `[creator_key, Prepared]`，按序 Move 唯一 AS 与
不可变136B metadata Snapshot Buffer；Query/Cancel仅观察状态。metadata保存同一
StartPrepare的11 words及key/AS arena/seal/layout generation，不授予能力。
AS 的 caller-local RawHandle 编码与metadata的AS arena selector分属两个命名空间，
userspace不能互转；Kernel必须由实际capability.object核arena全等，StartPrepare再从
原assembler表解析唯一AS。Stack的初始SP满足原实际RW页与16-byte对齐合同。

两Move的真实IPC publication在terminal清理之前提交原lease的单调owner stamp。
已无Invocation observer时，terminal随即释放AS；此release只触发原owner终结，
不先退页/namespace/ASID。已绑定Process的backing清理只能绑定原D130真实
Process/Exit journal，并在所有Release/ACK结束后消费原D90的真实AS closure fact。
不得把creator closure重新签成PublishedD90，或在post-commit再执行可失败授权。

StartPrepare成功后child LA仍被Prepared permit和staged账占用。Assembler保留LA，
把exact permit沿机器批准本地PM Endpoint移交；不得在PM已知Commit/Abort前Close LA，
也不得以PM provider拒绝或unknown当作permit终态。PM只消费permit，不读取metadata、
AS或LA，不解析上层DAG。固定Endpoint不能绕过原StartPermit IPC禁门；开放前必须
先接同一lifecycle Abort/terminal/ref回收、Fault views及D130，不能只放宽transfer类型。

普通StartCommit沿原Lifecycle单次提交core发布。原Fault AS槽已保存的views在同gate
预检，先完成views owner/thread binding，再发布Process Live与Thread Ready；重复
Commit只返回原Consumed事实，不重复publish。动态child的死亡事实由原Lifecycle
Process槽选择，不借用Boot root ledger。Live D130、原backing Release/ACK、原D90
closure、MC lease退役及completion ACK必须先于MM/root generation退休检查。

PM的Wait terminal只表示需要解析结果，混合Commit/Abort/Unhealthy，不能据此回
TargetFailed或先关闭permit。PM须保同permit、reply与当前请求，用经过认证的Commit
winner/StartFailed结果决定回复。syscall attempt的deadline/epoch拒绝只说明该次未
执行，不能抹掉早前unknown；刷新请求deadline不刷新LA或grant ceiling。生产普通
dispatch须把已发生的target terminal abort规范成typed TargetFailed，Consumed重试
还原原Started；此语义随下一Native/MemoryControl/SystemMemory hardcut一起验收。
目前旧BootServiceSet的tag2定义不单独证明普通StartFailed事实。

普通StartFailed保留DraftBound与原retained views，需从实际Aborted permit、原LA/
launch/context和真实TerminationFact导出未发布rollback，再消费原D130单游标。
BootWired rollback receipt含Boot generation/role/rootindex，不能填假值用于动态child；
也不能重签creator closure或published closure。普通未发布闭包使用独立kind，其detail
只保存原permit/LA/launch与实际Fault rollback digest/count/closure。原Aborted槽从Prepared
捕获issuer/epoch，原lease在D130实际commit后保存紧凑receipt并置closing；prepare受阻
仍保留views/PTE/RP，不让backing driver误当作unbound取消。原resident cursor与所有
backing ACK齐备后才finalize，再record真实closure、MC退役和completion ACK。

观察者Close与targetfinal分开：原open位可先关闭，原permit槽与预算留到targetfinal；
最终两事实齐备才recycle。未finalized的Aborted Close必须核真实Kernel StartFailed
TerminationFact，finalized后使用captured issuer/epoch，不依赖可替换Process tombstone。
此权限只关观察者，不重授已过期LA，也不签物理回收。普通StartPermit生产IPC准入
继续关闭，直到未Receive清理、PM typed outcome与原reservation终局composite接通；
机制夹具成功不改变该边界。

### Oct17：普通 Permit 生产接线与 Native20 边界

Root 保留原 Lifecycle/MC/IPC/WaitCore owner，不建立第二张 permit 表、Ready 序列、
运行身份表或 cleanup journal。StartPrepare 在消费 AS 前预留真实 WaitCore source，
失败销毁该私有 source；成功绑定原 Prepared PermitSlot 并发布 Eligible。原本地
assembler→PM typed Move 必须同时核原 LA/prepare identity、实际 AS-owned lease、
两张真实 capability 表和原 Invocation reservation，发布前失败恢复原引用，发布后
由原 reservation/PM-owned observation 收尾。Boot coordinator permit 保持原门。

PM Commit 先核外层 attempt deadline/epoch，再进入同一个 StartCommit readonly core。
实际 LA terminal failure 由原 abort 状态与真实 Term 固定原原因；typed TargetFailed
不能由 syscall raw status 推断。Consumed replay 返回原 StartFact，不能重发 Fault
views。源的 Terminal publication 在实际 Commit/StartFailed 后，观察者 Close 先实际
销毁 source，再释放原 permit observation；target finalize 与 Close 保持两个独立事实。
finalize 先发生时，读取原 captured terminal identity，不查询已复用 Process 或退休 lease。

Root 当前仅开放机器批准 M1 本地 PM 的普通 Receive/Reply/Wait/Commit/Close，保持
通用 active-root validator 的 BootRoot 边界。原 D90 的 reserved 和已交付 owned permit
均在其实际 reference-release 阶段沿同一 Lifecycle/IPC composite 收束；物理 detach、
backing Release/ACK、D130、MC retirement 和 completion 继续由原单游标推进。

本批 hardcut 为 Native20、MemoryControl8、SystemMemory6，具体条款见
`docs/interfaces/kernel-abi/native-abi-v20.0.md`。Requirement v4 framing、Native ABI v2、
Startup2、MM Entry5、C3 冻结 profile、固定容量和 descriptor 上限保持原合同。
正向 fixtures 必须由原 producer 重建，原字段旧 major 负控保留；独立 preimage 必须
先重现旧 pin。SystemMemory6 改变九项 C4 Ready facts，不能只替换 C4-MM 一项。

`ORDINARY-PM-REPLY-TERMINAL-01` 的 Cancel 分支已由独立 review 有限接纳，但恰在
Invocation deadline 的 Reply 还可能消费后返回 raw DeadlineExceeded。Native20 统一
从真实 ReplyCommit 消费回执规范 Native 返回：provider result 成功为 Success，其余
已消费结果为 AlreadyCompleted；原 Invocation 的 transport winner 与 audit 不变。
提交前的 deadline/grant 拒绝没有回执，原样返回且保留 observation。PM 不吞任意
DeadlineExceeded/StaleHandle，也不凭非规范 words 判已消费。

普通 dynamic child 运行与退出仍是下一联合实施门。运行证明必须来自原 AS-owned lease、
StartFact 与 Live AS/Thread，不能依赖已被 PM 关闭的 permit observation 或 LA 当前有效，
也不能向 BootRoot ledger 填假 row。scheduler/current/VU/trap/Exit、PM barrier 后
inactive dynamic D90 与真实 IPC reclaim 必须同时接通，再以新13根 producer/资源/Guest
验收。本节描述已接线边界和剩余工作，不把 Host 或 fixture 构建作为 M1 完成。


Oct17 checkpoint 补充：canonical pre-effect DeadlineExceeded/ClockEpochMismatch 不能
再靠重试同一已过期 Reply 推进。PM 进入 CloseExpiredReply，沿原 META_CLOSE 释放
Reply observation；unknown Close 保留 exact call，只有已知 Close 阶段的代际消失
证据才允许结束。原 Invocation deadline/Cancel winner 和 caller observation 不被改写。
后继 HandleTable 已补齐旧 raw 在新 Reserved 槽上的代际判断，并以真实 Reply 关闭、
跨表预约及交付回归覆盖。2026-10-22 PM 首次过期 Close 的 `StaleHandle` 终态也与
原未知结果重试分支统一；见[有限证据](evidence/20261022-pm-expired-reply-first-close.md)。
正式 META_CLOSE/Reserved 交错、动态 execution/D90 与新13根 Guest 门仍开放。

### Oct18：完整 completion 的历史观察格式

D130-K 的 PM DeathJournal 必须接收完整原 `CompletionRecord`，不能只保留成功位或closure digest。`ORDINARY-COMPLETION-OBSERVATION-01` 先固定 authority-free v1 的1280B little-endian编码：全部Termination/Finalized/Handle/AS/可选IPC与Device字段、32个Option附件槽及三种AS details均无损投影，整数宽度显式固定，None与padding全零。ObjectIdentity是全局历史观察，TableRef仅是最终历史pool index/generation；都不能还原local RawHandle或live VM/reclaim proof。`ReceivedCallerIdentity`要求原context没有的issuer，不能借用后伪造该字段。Kernel仅从原事实getter单向生成，Shared只返回普通数据。详细offset与验收见[完整completion前置](evidence/20261018-ordinary-completion-observation.md)。

该格式前置不注册Native21 trap/opcode，不交付PM死亡通知。紧随后继仍是原sealed PM的单槽Discover与长期cap custody、actual-current下单目标有界ProgressReclaim、完整bounded journal先接收后exact ACK，以及Assembler真实持久consume。Unknown保留exact call/phase，journal满不ACK也不覆盖；PM死亡沿整代退出，不能重建一个用户态PM继续接管旧目标。格式或局部codec执行不能代签这些caller、实际资源或M1出口。

### Oct18：既有 Native21 的 PM target custody consumer

`ORDINARY-PM-TARGET-CUSTODY-01` 先接已有 `AcquireTargetProcess`，不为此新增 ABI。
PM 在 `serve_ordinary_starts` 的 Receive 循环外保留 32 项
`Option<StartTargetProcessResult>`；它仅保存原 PM 表内的 Process raw 与原 lifecycle epoch，
同 exact 结果去重。32 是当前本地 PM HandleTable 的既有上界，不扩大表、启动容量或 journal；
该 cache 不复制 target ProcessId、owner、生命周期状态或回收账本。本片按 Native 实际
frame、调用图和 SP 验成本；Option/cache 的实际布局须另有布局测量，不能按两个 u64
推断整个 cache 只有 512B。

普通请求仍沿原 single Pending 串行处理，原 Wait 后新增 Acquire 阶段：

1. `CommitEligible` 允许尝试 Acquire，不允许先 Commit。只有 SDK 规范解码成功且原 raw/epoch
   已保存到长期 cache 后，才能以该 exact Permit 进入 Commit。Permit Close、Reply 完成与下一次
   Receive 都不删除已保存 target，不立即 Close target 或假称已交付死亡事实。
2. 原 Wait 已观察到 `Terminal` 时，仍先尝试原 witness 的缓存重放；仅当前实现明确没有 fresh
   效果的 canonical `OperationDenied` 或 `ProcessExiting` 允许转原 typed Commit 解析终态。
   `TargetFailed` 才允许按失败结果 Close/Reply；没有已保存 target 却得到 `Started` 时保留原
   exact Commit 与待解决状态，禁止 Close/Started 回复和下一请求。没有此前 Terminal 观察的
   Acquire 泛拒绝不得转 Commit；Stale 或 noncanonical failure 也不是终态凭据。
3. Acquire 结果未知时，保原 exact call/phase/Permit/Reply，除调度 Yield 外，不允许下一 Receive、
   Start、Discover、Progress、ACK 或 Close 越过。只有 canonical deadline/clock-epoch/HandleTableFull
   这类 attempt 前无效果拒绝可清除本次 call 后刷新 deadline；原授权 ceiling、Permit witness 与
   target 不变。丢成功回复后的 exact 重试仍从原 Kernel witness 取回同 raw，只保存一项观察。
4. 本地 cache 满时在 fresh Acquire/启动前背压，保已收 Move/Reply；Terminal 的 exact cached
   witness 可在满 cache 时去重。Receive 因原 HandleTable 满而 known-noeffect 拒绝也只形成
   背压，不能因此让 PM 退出。缓存不覆盖、不随请求清空；后继 full journal→exact ACK→typed
   target Close 的真实 consumer 交付前，不宣称已经实现槽回收或满载前进。

从未取得 capability 的 terminal target、取消后未交付 PM 的 target 仍由后续 Discover 恢复，
本片没有 fresh claim 它们。健康 PM 的主动单目标 progress、有界 DeathJournal、Assembler 持久
消费和生产 transport 仍分别开放；这些不能靠延长 raw 的本地寿命或有限 PM mock trace 代签。

另外保留现有已发布代收口边界：Foundation loss 可使未获 witness 的 Acquire 返回
`ProcessExiting`；原 ordinary Permit Wait 只收 Active，原 Commit 对非 Active 且尚未提交的
target 也拒绝。PM 此时仍持 ordinary Pending 时，尚未证明可有界进入整代收口。这属于
2.1y.3 完整 ordinary 生命周期与 `ORDINARY-AS-MOVE-PUBLISH-01` 的当前 M1 收口再验，沿
handoff 第6/8项追踪；健康代 `ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01` 不能代签它。
旧 cutover 2.4 已完成的 PM-loss teardown 证据保持原适用范围，不扩成当前新增 Pending 的
运行结论。当前未确认 Active 内已 Receive/PM-owned Prepared 会被外部 abort 的生产入口：
LA revoke/epoch 仅在 Commit 时失效，D90 abort closure 从原 owner 表取 Permit，As Move 后
已不持该 raw；不能为未证实的竞争扩大本片状态机或把最新 no-effect 当成早前 unknown 无效果。

### Oct18：Native22 的 PM 单槽 discovery consumer

`ORDINARY-PM-DISCOVER-WIRE-01` 将原 Core/Runtime discovery 接到真实
`CurrentExecution::PmDiscoverReclaimTarget`（subop6）、SDK 和 PM server，并同步硬切
Native22。完整字节、授权和失败合同见 [Native22](../../../docs/interfaces/kernel-abi/native-abi-v22.0.md)。
这次不增加 ProcessSelf operation、control object 或 owner 表；ProcessSelf2/known mask0x3、
其它独立 revision、固定容量、原 checker 与资源预算保持。

该入口从 actual Active/current PM 五元组和 sealed coordinator 取得权威，先于 Clock 和
原 grant/cache effect 校验；请求只带物理 cursor 和 syscall attempt deadline。当前普通目标
只接原 `ExecutionSubject::System`，User/F1F2 路径仍待后续交付。原 Runtime 先核 Root
membership↔subject、完整 workspace generation 和阶段物理身份，再进入原表：Term 依赖
retained MM/MC lease；unACK completion 依赖原 kernel closure/tombstone，不重建已合法
退休的 AS/MC owner。generic lifecycle 明确 Unsupported，terminal-only prefilter 不开放
Discover；已有缓存也不能越过 current、健康和物理身份。

SDK 无损区分原 nested Result。outer 拒绝没有 next；成功 tag0/1/2 分别为合法空/Root skip、
规范 raw+epoch target、仅原 inner HandleTableFull。Some(next) 必须等于本 exact cursor
的 checked+1；None 只观察原 end。ProductionRuntime 的原14槽在编译期满足 u32 表示，
不能在 grant 后才因编码 next 失败丢失结果。未知 tag、宽度、raw/epoch 或失败 payload
均不转成可前进的观察。

PM 在原请求边界、无 unresolved ordinary Pending 时至多扫一个槽。只保存 cursor 和
exact TrapCall；target 复用前述32项长期 cache。unknown 的 exact 重试先于本地满容量，
除 Yield 外不允许 Receive、Acquire、Close、Progress、ACK 或新 Clock 越过；canonical
attempt deadline/epoch 拒绝只允许同 cursor 换新 attempt，不抹去早前 unknown。规范 target
必须先按 exact raw/epoch 保存并去重，才前移 next/结束 pending；same raw/different epoch
保持 unresolved。无 pending 且 cache 满时在 fresh Clock/grant 前背压，empty/inner-knownfull
才可按 checked next 前移。原 Receive/EndpointWait level、sequence 和 deadline 保持。

只有新 Discover exact 调用得到规范 `Kernel(ProcessExiting)`，PM 才沿既有
ProcessExitDeclare 请求自身终止；此前 unknown 也不被解释成 grant absent。可能已 issue
的观察仍在原 Kernel PM 表，直到原 PM D90。noncanonical failure、泛拒绝和旧
OrdinaryStartPending 不适用这个例外；fresh deadline Clock 继续原 PM 失败策略，不能冒作
Discover outcome。exit 请求与 nonActive gate 的有限测试不等同于执行完整 PM D90/整代尾。

本片只交付 discovery/custody wire。健康代单目标 bounded progress、完整 DeathJournal
先接收→exact ACK、Assembler 持久 consume、typed target Close/槽回收仍分别验收；
原 Unhealthy+ordinary Pending 的整代有界收口继续归2.1y.3/`ORDINARY-AS-MOVE-PUBLISH-01`。
第7/8项、生产 transport/Device、Guest/F1/F2/M1 不由 ABI、mock 或静态资源门代签。

### Oct19：F2 逐 launch 显式 argv（ORDINARY-LAUNCH-ARGV-INPUT-01，有限交付）

本片补已有F2的argv输入欠项。v12只观察到规范128B空argv头及随后Fault，不据此声称唯一consumer失败谓词；v13已经独立验证单Fault cohort的完整Completion与PM exact ACK。两轮证据不拼成同次exact ELF/entry身份。本节立项时尚无实现/执行验收；Oct19有限交付范围见本节末尾，不改变父7/8、DYNAMIC、F2/M1状态。

#### 输入责任与唯一 owner

每次 `RuntimeAssemblyOwner::begin_launch(reference, arguments, end)` 的调用方显式给完整参数序列，包括是否有argv0；不从Action名、EntryContract或display制造/插入argv0。argv为无权威业务数据，不授予身份、handle、Namespace、LA或资源。当前ordinary仅交付NoEnvironment、display/provisioning absent，不重新定义NoEnvironment，也不顺带实现EnvBlock。

复用StartupData v2：最多256参数、每参数4096B、编码总长128..=65536B、原UTF-8/text/连续record规则；空字符串遵循原parser。共享层提供无分配canonical encoder/size计算，调用方给output，先完整核容量/溢出/字段再写。Runtime从当前完整checker的实际NoEnvironment EntryContract取得ID，reserve并复制这一份owned bytes后才分配launch id/公开原operation或进行首次Source acquisition；失败无部分operation。RuntimeLaunch固定这份bytes至原终局，不保存第二解析树/字符串表，不允许替换未终局同instance operation，不隐式继承Root自身argv。

MM将原 `inputs:[Vec<u8>;4]` 扩为同一operation的五段，保原segment/cursor和accept_frame/append两层重放；StartupData在第5个Vec唯一持有至retirement，checked后不可变。layout只保长度/placement/hash元数据，place/Fill/Seal短借同份bytes；不在fallible prepare中take移空原Vec，不clone第二份64KiB payload，不加owner表、client或恢复journal。check/prepare/complete的原完整checker重查均访问这同一份输入。独立checker输出用实际NoEnvironment EntryContractId取代虚构的empty StartupData header；caller自报ID/hash不成为checker期待。

#### M1 bootstrap 的窄 Root 输入例外

一般C4 SYSTEM Root的argc0和NoEnvironment是两个独立约束。只有独立typed M1 **SYSTEM Assembler、sourceSome/selected action**的bootstrap，可以把其已签RootImage StartupData的argv作为这**一次**selected action显式launch输入；这不是一般Runtime后续launch的默认值。M1 producer从现有机器fixture配置显式传参数，`native-content`只属于该测试机器输入，不进入通用checker/loader或consumer补丁。RootImage/Manifest仍照原链批准实际字节，machine-input记录配置；参数内容不参与身份/LA授权推导。

同步修订生成器、`root_elf::check_boot_root_startup`、`assembler_root::machine_boot_root_profile_for`、唯一生产`assembler_runtime::boot_selector`及bin适配。lower Root ELF入口须收原独立typed M1 profile/expected source，复用actual ELF profile metadata匹配、typed provisioning/source逐字匹配，才向内部startup检查交付窄条件。旧 `ordinary:bool` 只代表SYSTEM窗口形状，sourceNone也为true，不能单凭它放开argv。Entry仍先核原Root身份、EntryContract/NoEnvironment和实际编译profile期待；不从claimed selector/argv推M1身份。

C4 Assembler、M1 NORMAL、M1 sourceNone及其它Root保持原argc规则。Root StartupData连同typed provisioning仍限**一页4096B**及u16字段边界，不扩大Root映射/资源；一般Runtime ordinary输入仍遵循v2总长64KiB上限。当前Native24文档在交付时明确此M1例外；Startup2和Kernel Native24不变，不新增Kernel操作或扩大权限。

#### MM ordinary Header rev2 与第5段

原MM Endpoint保留一个请求流/outer end/Source custody。Header rev2复用word10(offset80)为 `startup_bytes`，在原144B target后追加32B `startup_digest`：总长由232B硬切为**264B**；旧revision1/旧长度拒绝，无兼容decoder。原descriptor word/attachment数量及15word上限不变。

`startup_bytes`为128..=65536。digest用现有内容摘要函数计算完整canonical bytes，只固定同operation输入，不授予真实性/权限。仅length不足以阻止同长度新参数混入已接受prefix；exact Header重放须包括len/digest、原LA/end/target和全部长度精等。

原phase1..7含义保持，新增 `StartupChunk=8`，沿原Header借用/owner window/offset/length传完整第5段。sender必须先发齐catalog/record/source/package/startup五段，MM独立检查后再Source Move/Finalize。重复原块逐字节精等；缺块/乱序/错重复/超长与Header漂移沿原拒绝语义。未知保持同一Invocation/request/Buffer/Source/费用，不能发另一操作代替。

Shared decode/from_raw/is_chunk、sender、MM定长Header buffer、registry、以及Kernel `production_runtime_source` 的exact Header长度/phase/bound消费者联合切换。新增phase bound为Header.startup_bytes；原真实MM current/LA/Reply/Invocation/bulk owner/profile/ReadBorrowed/disposition/authority gate保持，target offset与provider window offset仍是不同域：每块从原两页window的byte0读，不把目标offset加到映射起点。

原Header及每帧先op9 Validate并可能建立Reserved creator；此准入时序保持。收齐后MM先核完整digest，再按自身独立provisioning/实际checked target EntryContract核完整parser、header/NoEnvironment、display/provision absent，才允许Kernel creator **Begin/Window/映射**。错误内容不能声称所有Kernel effect为零：已Reserved须走原Query/Cancel，Source closure/费用保留到原确认。纯Header shape/len错误仍在初次Validate前拒绝，不新增取消日志或退款来源。

#### 原一个 StartupData window 的多页密封

StartupData仍是原独立OutputRO window、一个mapping slot；页数为ceil(total/4096)，不伪装Stack。原16槽、至多14image windows及Stack独立槽保持；prepare的resident-page总数从固定startup1+stack1改为实际startup页数+stack1，并保原owner/全局页预算。

placement/hash/Fill/SealOutput遍历全部startup页，最后页尾补零；hash按真实完整映射页长度及padding计算，复用原唯一4KiB staging，不创建64KiB stack临时或第二page cache。全部placement/overflow/overlap/资源/费用在原时点检查，不能扩大预算。unknown Fill/Seal保原staging/owner，cancel/D90沿原Output/Private Release→page account→ACK→MC closure。

SealLayout.startup_bytes取canonical实际总长，Prepared仍原11个start_words。现有Kernel seal支持128..65536B位于一条FullyMapped/sealed RO+NX mapping内，并逐页核retained RP/VM；StartCommit只重核metadata和发布a0=VA/a1=bytes/a2=revision，不解析任意用户payload。本片不加Kernel payload copy/parser，不新增argv寄存器；既有跨页能力须由真实新增边界测试验证，不凭字段上限代签。

#### 必要验收与边界

- Shared：empty/多参数/empty string/UTF-8与256/4096/64KiB边界，NUL/超限/短output拒绝且无部分输出。
- Runtime：显式不同输入、复制后原输入变化不影响operation、未终局不可替换、reserve/编码失败不推进id/Source effect；原authority/end/custody保持。
- MM：264B/rev2 strict、len/digest漂移、5段完整性及两层exact重放、unknown保原call；实际独立contract/NoEnv/noProv/UTF8/length拒绝在Begin/Window前，Reserved原Cancel/Source闭合。Kernel真实Header/bulk授权接点含StartupChunk target bound与window byte0负控，不能只以264<480代签。
- layout/Start：128B、跨页、近64KiB、非整页padding、真实hash/逐页Fill/Seal/SealLayout长度/initial a1；超过原页/slot/owner预算拒绝，不抬预算。复用原SDK→Kernel genuine fixture。
- Root：M1 System/sourceSome实际已签参数通过并匹配独立profile/source；C4/Normal/sourceNone及错profile/ELF/contract/env/provision拒绝，Root4096总长边界保持。
- 完整必要Host涵盖Shared、services lib/两个bins、SDK、packaging affected harness、Kernel default/formal及完整SourceCaller；旧roster/reason/ignored/shouldpanic/多重度保持。fresh原20calls/Native13、双Kernel原完整linked门、16ELF成本、同源strict SYSTEM9与后继Guest，所有原预算。proof fingerprint只有原checker实际拒绝、独立核语义闭包后才能重绑，不预先松门。
- 同源未改consumer执行原参数检查、versioned provider调用与CurrentExecution ExitDeclare；公开完整Completion须为ExitDeclared/ProcessSelf/预期业务status，再经PM exact ACK。不读Guest argv/env/provision payload，不改consumer绕过。后继失败独立定位，不扩本scope遮盖。

本finite child交付前保持未勾；不代签typed业务Ready、所需初始capability/Namespace完整交付、生产IPC provider/owner-client/bulk、activeDevice物理尾、持续Ready公平前进、满journal/Unhealthy、持久consume/typedClose/行回收、父7/8或完整M1。

### ORDINARY-LAUNCH-ARGV-INPUT-01：第八阶段的 policy 表示容量

本段补齐同一 Header rev2/StartupChunk8 协议所需的容量合同。原13条 MM 规则、原七阶段和 Query/Cancel 全部保留，增加一条严格 Start/Own、inline2/descriptor3、Header Borrow READ/budget0 + 原两页 ReadBorrowed Buffer READ/budget1、ReturnOnAnyTerminal 的 StartupChunk 规则；完整 MM set 为23条。Shared `MAX_INVOCATION_POLICY_RULES_PER_SET` 从22精确改为23，Kernel raw/profile 两入口继续复用同一 canonical verifier/上限，24条拒绝。byte12 phase允许1..8，byte13..15仍reserved0；原1..7语义、每条304B canonical encoding和所有授权/预算字段保持。

此上限是每组 producer schema 的表示容量。单组最大 canonical规则payload为23×304=6992B（原6688B，增加304B），不含外围身份/count。现有machine digest为u32 count+逐条编码，Kernel registry digest为u64 count+逐条编码；不改变字段宽度/domain、不建新的固定6992B临时buffer。`c3_profile`仍按实际rules.len生成静态Rust数组。现有原始Native ABI Requirement正文不包含此schema容量常量；Kernel Native24、Startup2、SystemMemory6/MemoryControl8和方法shape保持，userspace Header按rev2硬切并拒绝rev1/232B。

生产 registry仍精确 `MAX_BOOT_ROOTS=16` sets / `BOOT_GENERATION_POLICY_RULES=256` pooled rule slots；这些常量、数组类型与初始化方式保持。每组上限不会与sets相乘。实际安装23条比22条多占原池一槽，完整generation仍由原aggregate剩余槽门决定是否可装；不足时原CapacityExhausted且不发布部分set。原owner page/handle/heap/stack、每次operation/call/Deadline/Source/Buffer费用和所有Native预算均不扩大。历史容量review中“pool由sets×MAX计算”的说明已过时，本次仅以当前显式256源码为准，不借历史表代签当前generation安装数量。

同片必需验证：Shared23条canonical完整集通过、24条拒绝；Kernel原16/256实例中23条set安装及exact replay、不同内容冲突、24条invalid零mutation、aggregate满拒绝零mutation并保原可用余量；真实MM完整profile保原规则及第八阶段exact shape。实际双Kernel、16个Native ELF、linked gates、完整same-source SourceCaller/strict SYSTEM9和Guest仍在原门/预算测量，不能由304B codec差额推算text/rodata/BSS/stack/资源成本或声称通过。历史Native18/19文档保留原版本事实，当前Native24文档追加本userspace协议条款。


#### Oct19 argv engineering 子项的验收范围

本节合同已由0d0fc31a基底的v4产品实现，完整同714 Host/SourceCaller、原producer/Native13/双Kernel门和strictSYSTEM9验收。实际同次v14的公有150B/argc1 header、同frame ExitDeclare(status1)、完整ExitDeclared/ProcessSelf Completion及exact PMACK，与公有SATP/AS闭合字段关联相符。该诊断仍为原FAIL；原producer/checker/选定public fixture/entry位置形成受限来源链，没有额外读取或hash Guest executable/argv/env/provision bytes。

这里只交付显式argv输入与原密封启动参数路径。required ProcessSelf/Namespace初始slot、业务Ready、生产IPC/Device/Unhealthy整代、Assembler持久consume/typedClose、父7/8/F2和M1仍开放。参见[实施证据](evidence/20261019-ordinary-launch-argv-input.md)，保留原E0061、root8容量argc0遗漏、sort proof旧pin拒绝和真实Host高VA失败，不改原预算或consumer来绕过门。

### Oct19：初始staging、coordinator与PM transport（未交付）

现有Assembler先initial staging再typed Move到PM不能直接组合：成功stage会pin原permit并绑定coordinator，typed Move与ordinary PM owned commit均限fresh/zero-staging；通用StartCommit的source/escrow支持不能代签actual PM lane。后继须在既有2.1/F2 initial-capability与第7 provider159范围定义真实typed source、coordinator/source table/escrow、终局回滚与同gate sticky，不预设一定搬pin、改Kernel或依赖完整Namespace；不松现有guard或伪造grant。这是静态交付缺口，不是已复现生产bug，不新增ID或完成勾选。

这不选择新的handoff算法。先固定每个typed source由谁认证和持有、实际staging coordinator及source table/escrow归属，再定义同gate prepare/revalidate/commit与Cancel/expiry/revoke/死亡/unknown的终局；原grant bounds、revocation、LA/parent staged charge及generation隔离必须保持。PM先取得permit再stage也须交代真实source和owned-commit接线，不能以通用primitive存在代签。详见[现有接口逐段记录](evidence/20261019-initial-staging-pm-custody-gap.md)。

### Oct20：ORDINARY-DYNAMIC-COMPLETION-ACK-01 正常首 ordinary 持久消费有限交付

当前实现将PM service endpoint硬切为revision 3，KernelABIRevision仍为25。PM保留既有32项RAM journal和完整CompletionRecord；必须先完整记录再做Kernel exact ACK。Assembler在同live boot generation内按原sequence三次Fetch并验证完整body及ACK outcome，使用RawStore immutable ObjectPut、per-object retention Ref及独立Head CAS持久化；完整durable结果已知后才发带sequence/outcome/full-body digest的Confirm。PM验证成功后typed Close原row的local Coord；仅Close已知成功后清RAM行、发布last-consume receipt/Reply并允许重用行。合同与精确wire见[Process Manager interface v3.0](../../../docs/interfaces/service-protocols/process-manager-v3.0.md)。

Assembler在Namespace clean idle保留同步live事务栈，携带同一intent、operation id、Raw Invocation/descriptor/Buffer/owner window和Head CAS基线。unknown在typed decoder边界即冻结原custody；不得自动重放线性Snapshot/Start/TakeResult、重发Confirm或改Head基线，不把超时当成功/失败。canonical Wait timeout/epoch mismatch沿原Cancel/grace后仍hold，不Take/Close或推进后继写。原完整Host、fresh20call/Native13、双Kernel原资源门及严格Guest首child持久消费闭环已分别通过；Host同一World/cache<32>真实顺序33次复用与Guest首次消费分层签收，见[实施与证据](evidence/20261020-ordinary-completion-consume.md)。父task174真实profile日志满/完整Unhealthy尾、生产provider/owner-client/bulk/activeDevice与完整M1仍开放。
