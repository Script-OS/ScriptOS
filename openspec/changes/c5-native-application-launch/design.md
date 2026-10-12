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
| `InitialLayoutSealed`，尚未绑定 | 同一 MM operation 保留资源 lease；交给 assembler 的唯一 Move handle 仍指向 exact AS generation | StartPrepare 明确拒绝保留该 handle 和原资源账。取消仅从这个原 operation 进入 unpublished terminal，不能恢复可写/可执行的构建状态 |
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
不增加另一个 launch journal、全局名字表或回收 owner。成功 StartPrepare 是 custody
转交的唯一线性点：creator terminal 与 Move 不能同时成功。取消不依赖已失效的启动
deadline 或 LA 继续授权执行，但必须重验原 resource custody 尚未被转交。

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
MM control与原 key custody。MM死亡由原teardown消费该存储，新MM不得取得旧key。

#### 接受、取消与验收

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

### Move 与结算

当前 internal begin 只分配 AS 并返回 held creator lease，不安装或交付 AS handle。
后续 materialization/MM Prepared 在 kernel 原 owner 内固定 exact AS generation 和原
creator operation；seal 后沿原 typed handle table/IPC transfer 将唯一 AS handle 实际
交付给该 assembler。table 容量和 transfer 在首个 effect 前预检，unknown/lost reply
保留同一 operation 与 escrow，先查询原 transfer 终态；禁止从 query 的观察结果或裸
AS id 补铸第二个 handle。该交付是普通 Ready/Start 闭环的前置，首片空 Building 的
Begin/Query/Cancel 不宣称已经完成。

StartPrepare 继续从原 assembler table 消费唯一 AS handle，使用原 common core。
同 gate 成功 Move 移除 creator cancel 权，把 actual source/mapping/view custody 接到
原 permit/目标生命周期；MM operation 记录该转交的实际结果。以后只由 permit Abort/
StartFailed 或 published D90 推进目标资源。迟到的 creator cancel/query 不撤目标资源。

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
M1当前assembler是BootRoot，死亡走整代终止/重启；本片不增加同代热恢复或名字registry。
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

## Validation
从SDK clean build真实包；登录后single-member运行、资源与CompletionRecord；Promote/Head每持久点恢复；多版本deps调用、旧Action pin；ASLR/guard/W^X、heap合法fault/unknown/D90；wrongUser/namespace/EnvView/handle和过期deadline拒绝。host与ELF通过不代签VU first-entry。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出F1, F2, F3, F4, F5的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
