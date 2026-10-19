# Ordinary initial capability：PM 单一 coordinator 合同（待实现）

基底 `0f62c95395e7ce644234ebc7b57775c144629f19`。范围仍是既有 C5 2.1/F1/F2 required initial capabilities 与 healthy-progress 下 ordinary provider（159）；不新增任务 ID。本文选择原事务的接线位置，不表示真实来源、生产接点或执行验收已交付。原 `openspec/changes/c5-native-application-launch/evidence/20261019-initial-staging-pm-custody-gap.md` 的静态事实继续有效。

## 1. 固定取舍与不变量

采用 **先按原 fresh lane 将唯一 StartPermit 交给 PM，再由 exact PM Process generation 成为 staging coordinator**。Assembler 在交接前仍负责 approved immutable Assembly、target/EntryContract、source 选择与 MM Prepare。PM 不另建 Assembly/grant registry。第一次 stage 成功以前 Permit 仍为 coordinator=None、Movable，target initial table 为空且 quiescent；原 typed Move、请求 reservation 与 Receive 交付仍保持全部现有门。

PM Receive 将唯一 Permit 交付为本地 Occupied observation 后，第一次成功 stage 绑定 `Prepared.coordinator=Some(exact PM Process)`，并 pin **同一 PM publication-owned table** 的原 Permit。以后所有 stage、commit、close、death cleanup 都从这张表及 exact target table 操作。不存在“Assembler stage 后清 pin 再 Move”或把原 escrow 隐式改挂到 PM 的步骤；也不复制 Process table、保存表指针、另建 owner/cursor/control object。

不把 PM 的原 `ordinary_target` reclaim observation 与 staging coordinator 混同：前者由 AcquireTargetProcess 固定 D130 观察/协调责任，后者由第一次成功 stage 绑定本次 source/escrow。二者都必须是同一 actual PM Process，但不能靠其中一项猜出另一项已取得。Acquire 必须在首次 stage 前完成；后继不能直接删除其当前拒 pinned guard。

所有 staged grant 的唯一 operation key 仍是 exact generational StartPermit。Move escrow 在 PM 本地原 source slot，目标 reservation 保留 source slot/generation；SelfStaged 没有伪造 source handle。LA staged debit 与 SYSTEM issuer parent staged debit 在 stage 成功时各记一次，commit/abort各结一次；draft debit继续由原 target D90 结算。InitialGrantDigest 仅是启动审计事实，不能用它重建授权。

## 2. 每种真实来源及交付前置

| 用途 | 当前真实来源 | 本合同中的 holder 与限制 |
| --- | --- | --- |
| ProcessSelf | 原 `StartCommitAuthority::start_stage_process_self` 从 exact Prepared target/permit 与 lifecycle revocation 域生成 SelfStaged | 无 Assembler/PM 父 self grant可转交。PM 在自己的 Permit observation 上调用同一 producer。已批准槽规则限定 target_slot、SnapshotControlBuffer 域的 rights、非零 operation budget、depth=0 及有限 lease；沿原 LA scope/epoch/deadline/parent 容量重查。BootRoot self producer及StartPrepare零权观察不能借用。 |
| Required Namespace | 目前没有普通运行时 Namespace typed producer；checked NamespaceProjection/完整七根选择仍只是静态输入 | 原 workspace Assembler 是 namespace/Actions owner，原 normal VFS 保留 data/safe/tmp/File/Directory owner。后续须在这两条原 owner 边界内交付当前 exact readonly NamespaceHandle、其对象/撤销/期限与 backend lifetime，先建立真实 source 再纳入 PM table；不能从 projection、RawStore Block DescribeNamespace geometry、Endpoint 或任意 ObjectRef/非零 grant铸造。首个 SYSTEM consumer也不豁免 Required slot，不另开 SYSTEM VFS owner。 |
| ServiceProvider | 原 EndpointAuthority、PublicationPermitArena 与 InvocationPolicyRegistry 已有 typed 机制；Live `seal` 以当前 provider identity 核 issuer/workspace/package + exact policy seal，Boot `seal_boot` 只接受 BootRootLaunchDraft | 普通 Prepared provider 尚无对应 typed producer，不能把 Boot draft、任意 policy digest 或 Host `publish_fixture` 当来源。实际 producer须根据原同一 Assembly 的 provider 槽/完整 effective policy 与资源批准创建 exact unpublished Endpoint、Receive/WaitReceive grant，并保留原 publication permit。单个 consumer选择不能决定全 provider policy，Receive不推导Invoke/Send。 |
| ServiceClient、Caller、NamedGrant | 已有静态 binding/GrantRef/transfer选择；运行时 source 必须来自当前原 owner认证链及真实 HandleTable | source实际进入 PM 本地表后，才可沿原 Move/Delegate stage；未来producer/source handoff的每次来源认证必须有当前 grant/revocation/bounds事实；这不改变通用StageHandles不收Clock、Commit才重核current grant的原时序。不能把跨 workspace GrantRef、Caller RawHandle 或 static ceiling当授权。Borrow/DelegateExact仍不成为 ordinary initial staging 模式。 |

本合同**没有选择一个尚不存在的 Namespace producer，也没有授予 PM 导入 source 的新接口**。完整 source handoff 后续必须把原 immutable Assembly/target/EntryContract、每个启用槽的来源与收窄上限、actual source custody 绑定到同一 retained LaunchOperation。现有 StartOrdinary 只有一枚 Permit attachment、零 descriptor words；原 PM profile也是这一个精确形状。不能不改双方合同就塞入第二附件/额外 words，也不能由 PM 凭默认 slot/rights/期限补齐。

在这些来源及传递合同未交付前，允许单独验收 publication-owned ProcessSelf/原 escrow 机械组合，**不接通声称满足 EntryContract 的实际 ordinary launch consumer**。对 Required Namespace缺失的真实运行调用必须维持失败/未交付状态，不能宣称 empty initial table已合法。这个边界不要求先实现完整 VFS，也不授权为了 Host 阳性造 Namespace grant。

## 3. 同一原 gate 的准备、复核与提交

### 3.1 Source 与 staging

1. 原 trusted Assembler根据 approved immutable Assembly 固定所选 target/EntryContract、enabled/disabled slots 与 sources；required恰好存在一次，未声明槽拒绝。SYSTEM machine-scoped grant 与 User admission 分别认证，NoEnvironment不改变 required capabilities。
2. 原 MM Seal/StartPrepare成功保留 exact LA、LaunchOperation、Process/Permit、retained MC/AS，随后原 canonical Start typed Move→PM Receive→AcquireTargetProcess。这一步以前没有 target staging，unknown保原 exact Invocation continuation，不二次 Move/另发Start。
3. publication-owned stage入口自行定位 actual owner/Permit/target与 source table；owner!=target，PM须仍为原 exact generation，bound coordinator只能None或owner。target槽与RawHandle可编码性、source真实本地observation及transfer bounds、LA generation与parent staged容量沿原stage在写入前检查；ProcessSelf另沿原intrinsic核current scope/revocation/Clock/deadline。通用StartStageHandles目前不接收Clock，其原source/grant current重核在Commit；publication-owned改接不把这个时序改写成已在stage执行。后续真实producer/handoff的当前授权预检另须遵守第2节，不能由静态choice替代。直接猜到 ObjectRef不授权。
4. 复用原 capability stage primitive与 original target slot/generation：成功后才 pin原 Permit、绑定 coordinator、增加 staged账。失败批次零修改，既有成功批次逐字保留。不能先发布临时 Live handle到 Prepared target再迁移，不能为绕Rust借用把source表移出publication真值。

### 3.2 Commit

owned Commit必须验证 `coordinator=None && pending=0` 的原 fresh状态，或 `coordinator==Some(owner) && exact owner table pinned && pending>0` 的原 staged状态。其它组合在目标 effect以前拒绝；不能只去掉当前三处 guard/assert。target/source均由同一 lifecycle generation定位，双可变表只经已有 `ProcessHandleTableAccess::handle_pair_mut` 投影。

原 `start_commit_preflight_readonly` 继续负责 LA/permit/subject/ABI/class、AS mutation/seal/layout/pager、真实 publication与scheduler预约、全部 source/target staging集合及 current grant、digest/sequence等检查；新 owned 接点不复制这组算法。原 Runtime 仍先核 actual current PM五元组、request shape、Clock/attempt deadline、原 retained owner与WaitSource，再进同一 lifecycle gate。attempt到期/epoch错/shape错无 target effect；有效原 permit的内在 LA/seal/grant失效走原 terminal abort。

提交重用 original `publish_initial_handles`：PM source与target均为publication-owned时使用原pair；Move永久消费source escrow，Delegate引用归target，SelfStaged成target Occupied。解除pin、settle staged账、permit Consumed/StartFact、原 fault view辅助提交以及 Process Live/Thread Ready的次序不变，首次可调度是最后一步。无 provider调用、用户内存访问、临时分配或可失败尾段。重复 Commit返回原缓存fact，不重新stage、增引用/扣账或发布Ready。

### 3.3 Provider sticky（原159，独立后继）

普通initial provider的生产接点须先取得上一节合法 typed producer，并在与 StartCommit相同 gate 的 effect-free half核exact provider/Endpoint/PolicySetSeal/publication permit、source grants与资源；不可失败half把原 `ipc_reclaim_required`置真与 Endpoint publication 一并提交，再允许Thread Ready。Prepared provider目前缺 producer与同gate composite，本片不得先标sticky再声称来源已交付。

Live动态 provider沿原真正 `seal`/`publish_with_permit` 来源；同一 lifecycle/IPC gate在首effect前完成全部容量、current identity/policy/generation和Endpoint预检，commit先固定同一Process sticky再发布Endpoint/授Receive或client可见路径。不能先publish再尝试可能失败的 `require_ipc_reclaim`，也不能先记sticky再发现另一条可失败校验。后继应共享原preflight/commit机制，不另建provider表或用一个bool自证来源。无Endpoint publication权限的初始Client grant不能被当作新provider。sticky单调保留到原opaque IPC receipt闭合；Close最后一个handle不清义务，publication/Reply loss不回滚已发生effect。

这两条分别验收，不预设普通Live producer一定依赖完整Namespace，也不因可以沿用Live seal就略过实际source/profile/传递接点。

## 4. 每条退出与失败都保同一责任

| 边界 | 要求的实际事务及结算 |
| --- | --- |
| Move未Receive / request被Cancel、deadline、ProviderDead清理 | 仍是原fresh zero-staging request reservation lane；用原 request custody + typed release + genuine StartFailed/Wait terminal。不得让通用object release丢PreparedPermit，不扩大此helper到“猜PM表/忽略escrow”的stage清理。 |
| Receive后、第一次stage前Close | 原 PM Occupied observation custody及 retained MC/AS，original fresh target失败路径，Wait terminal/typed Close与D130开始条件保持；不重查已经历史的LA来阻塞清理。 |
| 首次stage后Close / intrinsic authority或source grant失效 | exact PM table + target 的原 `preflight_prepared_abort` 全量检查先完成；同gate `commit_abort_initial_handles`恢复Move原slot/generation、释放Delegate新增引用、清SelfStaged、unpin、原AbortPlan→StartFailed/Aborted及staged账退款。再建立original StartFailed Term、Wait terminal/observation Close及retained D130责任。不能只调用目前要求coordinatorNone/staged0的 failure_target helper或在Abort后再次消费fresh plan。 |
| Cancel/Reply观察到期发生在已Receive之后 | 不把Invocation Cancel或Reply Close解释成target rollback。原PM已取得Permit，沿其exact retained phase推进到真正Commit或owned Close；若目标已经Live，按原D90，不返还已发布initial handles。unknown不伪称没有effect。 |
| PM死亡 / Foundation Unhealthy barrier | PM是BootRoot，必须进原generation-aware composite，不能改走普通generic D90。保持原 Boot PM gate只接其已预检BootPrepared列表、拒ordinary Prepared；仅本事务仍持有的 ordinary Prepared child子集（fresh或staged）须沿原ordinary责任的组合先被规范化为真实terminal；Consumed/Live不回滚，原Committed/Aborted/cached observations沿既有事实与后继D90处理，再进入原Boot barrier，不能混进Boot列表或改走genericD90。新增staged child准入前，必须明确ordinary正常化的完整preflight/commit及与Boot barrier的连接：首个mutation前核全部受影响ordinary child、PMowned tables、WaitSource及后继barrier可失败前置；恢复escrow/清staging后，原Boot列表、ledger/readiness/scheduler/AS事实仍须核同一before→after闭包。具体token/direct-output组织在工程scope中逐项冻结，不能仅在idle里逐个Close后推定原Boot门已安全。受限原wrapper目前拒pinned是实际改接范围，不可只靠通用external-table D90 fixture推定production安全。PM ExitPending以后不能继续当Prepared child coordinator；恢复出的handles纳入同一次真实termination attachment snapshot。 |
| Assembler死亡/LA closing、grant source provider死亡 | Move前由原 source holder/typed request terminal负责；PM收到Permit后无需原Assembler继续当coordinator。LA revoke/expired使 freshCommit terminal abort，但cleanup沿当前custody，不要求失效LA重授权。source provider死亡只使沿该lineage的grant失效并走原owner回收；有独立授权的对象/handles不误回收。unknown保持原operation，不先退款。 |
| Commit已发生、reply丢失 / oldraw重放 | 保留原Consumed/StartFact与source消费事实；重复Commit只返回原fact，Close仅释放observation。旧PM Process、Permit、LA、source/target槽与provider Endpoint generation不得命中新一代；D130/parentdraft退款仍等原真实Completion，不能用LA Close/ReplyClose提前替代。 |

target未发布reservation取消后仍用其原generation的Vacant；Move source恢复原raw/generation。已发布source消费才按原vacated规则推进generation。这里两种情况不能统一成“取消总是增generation”。所有guard重验必须发生在同一原gate，不由持久snapshot/digest替代current authority。

### 4.1 已有 PM barrier 组合缺口先单列

当前 actual `prepare_formal_pm_termination_into`（production_runtime.rs:7112）直接经同文件7066、boot_runtime.rs:1796、boot_start.rs:703/1096进入原Boot PM门；没有先自动调用 ordinary-owned Close。原显式Close（production_runtime_ordinary_start.rs:1035）由PM主动发起；自动 `progress_ordinary_root_owned_permit_close`（1566）只选择已有root termination且execution inactive的事实，是barrier以后的idle收尾。它不能替首次barrier前的ordinary Prepared规范化。当前Boot门也会拒绝尚未staging的已Receive ordinary Prepared；v3合同冻结时此处只有静态caller组合事实；下文第7节另记随后实际Host反例，不把该反例扩大为Guest生产故障结论。

因此不把既有组合债务藏进新stage准入：先在原PM死亡/2.1/F2范围，以真实current PM已Receive/Acquire、target仍Prepared且zero-staging为基准建立确切反例，冻结ordinary preflight→原Boot barrier before/after投影→joint commit的最小工程scope；再推进owned staging及其新增rollback集合。任何有限前置提交都不意味着新stage或Namespace已可用。stage相关机械支持必须在其完整Close/terminal/PM死亡matrix通过以后才允许启用，不能以前置fresh测试代签staged tail。

## 5. 分片实施顺序与必要验收

1. 本合同仅冻结上述PM单一coordinator取舍、真实来源边界及所需组合面。先独立审查，不启用新的Native stage路径、不更改Shared/SDK/PM shape、Boot profile/Root/权限/预算；所有原2.1/F2/159/Namespace/业务Ready/M1勾选保持未完成。
2. 先按4.1拆出原PM death barrier组合前置；其后owned-staging工程片闭合 publication-owned staging/commit/terminal abort/Close/PM generation barrier 的同一原事务，优先复用真实ProcessSelf producer与原Move/Delegate对象机制。须作为完整cleanup组合交付；不能先开放stage准入再把死亡清理留到后续。共享原stage算法与pair-table操作，保留external API语义与fresh Move窄门。此片不借fakeNamespace补槽，也不称actualPMserver已会stage。
3. 后续原source/wire片补真实Namespace/provider/其它source producer与同一immutable Assembly槽规则到PM的认证/custody传递，双方canonical schema/profile与SDK/PM continuation同源切换；Required全槽缺一拒绝，完整生产入口才可启用。必须给出精确bounded schema与来源证据后另审，不能从本合同推导新增API/ABI编号已获实现接受。
4. provider initial/Live sticky按原159各自最小组合验收；完整ordinary EntryContract、第二canonicalStart、实际PMbinary+hardware、真实Guest业务Ready及owner/client/bulk/Device/公平前进仍逐原任务交付。

owned-staging工程片的对抗矩阵必须含：真实PM publication-owned observation、先fresh typed Move/Receive/Acquire后SelfStaged+实际Move/Delegate多批；重复槽/错误source/generation/owner、coordinator漂移、transfer bounds及LA/parent容量错误的stage零效果，source期限/revocation在原Commit重核；ProcessSelf current scope错误的stage零效果；先stage后freshAcquire保持拒绝及已取得原target observation的cache/Close生命周期；成功commit的真实target slot/type/rights/bounds与original digest、exactsource消费及parent四字段；attempt deadline无effect与intrinsic grant/LA失效terminal rollback分开；typed Close、PM死亡前置任一child/Wait/AS预检拒绝整组不变、多child全部实际回滚后barrier、unknown continuation与duplicate退款隔离；Consumed/replay及oldraw/同槽nextgeneration不污染新target。

验证分层：原机制/production-owned table、genuine Runtime current gate、official PMserver continuation、fresh同源Native/原资源门与strictSYSTEM9分别记证；没有实际wire调用不把helper Host通过称PMbinary+hardware。保完整旧名单/reason/should-panic/次数与原预算；同源source freeze、实际cargo/exe/.d、失败日志/receipts留存。未发射新入口成本记未测，不能借旧预算绿代签；如实际发射则验原双Kernel runtime/bootstrap/restore与ELF成本，不能抬预算。结束且确认无进程占用后只清本片自有cargo缓存，保存产物、`.d`与公开证据，opaque仍只stat。

## 6. 当前源码锚点（只读，不是执行结论）

- `lifecycle.rs`：ProcessHandleTableAccess（2759）、ProcessSelf producer（15060）、generic handles stage（15204）、typedClose（15395）、read-only commonCommit（16791附近）、original source publication（17077附近）、prepared abort（17256）、whole coordinator abort（18714/18818）、D90 whole-preflight（20317），Boot PM仅BootPrepared门（16178/16240）。
- `capability.rs`：original explicit-target stage（1908）、pin/typedMove gate（2041）、ProcessSelf SelfStaged（2167）、abort/publish（2205/2705）、original source escrow exact collect（2770附近）。
- `lifecycle_ordinary_start_ipc.rs`：fresh typedMove（293）、ownedCommit（746/789）、Acquire（896）、ownedClose（1197）、zero-staging reserved failure（1320/1357）。
- `production_runtime_ordinary_start.rs`：actualPMcurrent/retained owner admission（698，现仍拒pinned）、originalCommit（880附近）、ownedClose、request terminal（1366/1398）；`formal_runtime.rs`：PM actualdispatch（9767附近），当前没有ordinary Stage分支。
- `endpoint.rs`：Live seal（182）、Boot seal（224附近）、real publish_with_permit（1246）、Boot effect-free/commit（1275/1321）；`ipc_core.rs` realpublish入口（1426）；`invocation_policy.rs` install/validate immutable seal（421/502）。
- `shared/src/process_service.rs`：original StartOrdinaryRequest严格单Permit/零words；`shared/src/entry_contract.rs` Required用途；`package-native-core/src/initial_capability_bindings.rs` source静态检查；`system-services/src/assembler_catalog.rs` CollectedLaunch（583）、原sole RuntimeAssemblyOwner；原assembly-persistence-design的首ordinaryNamespace要求。

精确整文件pin与本草案hash另存在同目录freeze文件；实际实现前再冻结允许改动文件与前后bytes。此草案不授权修改protected ledgers，不产生执行PASS或新的完成勾选。


## 7. 原 PM-loss 前置：随后实际 Host 反例（未修复）

独立review接受v3有限合同（20596B / `37ad9e1ddc14931d2bda215d6991255f219c74d0ef504db8de8d8ad792d7803b`）及一次test-only诊断范围。原main/index为上述0f62c953，临时只在 `formal_runtime_pm_current_tests.rs` 的215832B原prefix后追加8961B单个新test，其他713项源码不变；没有产品语义、wire、profile或预算修改。

同一新方法的两个独立matching genuine SYSTEM9 Runtime worlds均使用原semantic-adapter=true fixture及真实ordinary MC/AS Prepared producer。control里target已Prepared、Permit仍在Assembler表，actual canonical current PM的原 `prepare_formal_pm_termination_into` 返回Ok；三表/LA用量/phase保持，PM与target无Term、target Prepared/pending0/原Permit unpinned。这里只成功预检，没有消费control计划、提交PM死亡或物理closure。

被测world真实park PM、resume Assembler、原canonical typed Move发布、park Assembler、wake PM、实际Receive与SDK→正式Acquire，原target仍Prepared/pending0，PM原Permit unpinned，acquired witness真实保留。随后同一正式PM退出预检返回 `OperationDenied`，期望Ok的断言实际失败。失败前已越过三表snapshot、LA usage、ledger phase、current PM、PM/target无Term，以及Prepared/pending0/unpinned/same acquired witness复核；这些是实际有界采样，不代表整个Runtime每个状态都被拷贝或检查。失败plan未读取、未commit，方法后半commit/Term断言不可达，不能列作通过。

实际cargo RC101，87.958825792秒；0 passed / 1 failed / 0 ignored / 1622 filtered。compile完成25.29秒，原Running与Cargo fresh=false记录指向保存exe 72057056B / `c165720ce19251fe082098c9a158a92cc63a069bcaece1ada499db3c4493929d`，`.d` 13334B / `5e1293cb68f640efd2b7a10502dc946a327618b205ec066c34455cc6422b816d`；包含原test源与A184 machine manifest。使用上片已保留A184作为本次exact Host fixture，22个公开输入实际前后hash稳定，两个opaque Source只stat并由原compiled Rust consumer消费；没有新Native/Guest运行或完整Host验收声明。

原始request、stdout/stderr、exe/`.d`、所有稿件和恢复回执保留于 `target/evidence/m1-20261019/initial-capability-owned-staging-contract-v1/`。exact receipt为1701B / `25655e1b4a8a1f51e6cd8789812e3f4531f5f2458e637a691254be12bb99bba2`；实际candidate714为118158B / `11d65b85bcbed38887e8255336522ef5f14ddf85703d178d5da5e5c657fbfd5b`，恢复回执1371B / `82fe35bd0b7bf02b9b4469de728992af9c4239f3d7a3aa6548d11a0fdb7ea0d7`。运行后原位恢复完整215832B前缀，714源码精等0f62c953且worktree干净；不把保留的红例源码混入主分支作为通过测试。

来源归因分两层：实际结果证明成功control与已Receive场景在上述正式预检边界不同；静态逐段caller链与Life对ordinary Prepared的明确拒绝解释原接口组合。没有Guest故障、whole-runtime取证、PM binary/hardware trap联合结论。该反例尚未修复，仍归原 ORDINARY-AS-MOVE-PUBLISH-01 / 2.1y.3 及PM死亡/F2责任；不新增重复ID、不勾任何完成项。下一工程scope先冻结whole preflight、原Boot before→after投影与joint commit，所有ordinary child/Wait/AS/Boot前置失败须整组零effect；不先开放staging、Namespace或provider。第7/8、F2、M1继续开放。
