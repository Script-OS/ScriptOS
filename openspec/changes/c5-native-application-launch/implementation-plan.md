# Implementation Plan: 普通SYSTEM与用户Native启动

> 状态：DESIGN HANDOFF READY / bounded F1 common kernel/wire identity 与机器批准 Boot SYSTEM issuer 已交付。已提交 Assembly 的本代 runtime target 与生产 op2 consumer 已按有限 2.1x 交付；普通 NamespaceHandle、MM Prepared 和 ordinary guest launch 仍未实现，完整 F1/F5 仍开放。本文件是umbrella plan的逐片展开，不是第二份进度账本；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/sos-kernel/src/lifecycle.rs`（F1 的 subject/issuer、LaunchAuthority、pager 与普通 StartPrepare/Commit 消费者）
- `crates/sos-kernel/src/production_runtime.rs`（受权启动与可信调用上下文共同机制）
- `crates/sos-kernel/src/formal_entry.rs`、`crates/sos-kernel/src/formal_runtime.rs`（当前原producer的`formal-m1/sos-kernel-formal-m1`实际入口、dispatcher、动态publication和D90推进）
- `crates/shared/src/kernel_abi.rs`（唯一 Receive 身份 wire 与版本注册）
- `crates/shared/src/audit_record.rs`（origin/sender/charge/provider 身份的共同校验与编解码）
- `crates/system-services/src/bin/package.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/system-services/src/bin/assembler.rs`
- `crates/system-services/src/assembler_runtime.rs`
- `crates/system-services/src/bin/memory-manager.rs`
- `crates/shared/src/memory_service.rs`
- `crates/shared/src/memory_control_anonymous.rs`
- `crates/system-services/src/bin/process-manager.rs`
- `crates/package-native-core/src/native_load.rs`
- `crates/packaging/src/native_load_plan.rs`
- `crates/packaging/src/package_publication.rs`
- `docs/interfaces/storage-formats/package-publication-journal-v1.0.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/assembly_launch.rs`
- `crates/system-services/src/assembly_runtime.rs`
- `docs/interfaces/service-protocols/assembly-launch-v1.0.md`
- `docs/interfaces/storage-formats/assembly-head-v1.0.md`

## Ordered slices

原联合MM实施期间独立发现的完整provenance集合拒绝，先按[tasks6.3](tasks.md)
修复原core并独立验收提交，再恢复已保存的joint7；范围与回执见
[集合审计](evidence/20261012-graph-provenance-set.md)。完整F1/F2和M1继续开放。

完整packaging门另发现的声明carrier服务摘要失配，按原tasks6.4独立修复原
producer/公开夹具并恢复完整Host；不修改生产validator或混入joint7，见
[夹具修复](evidence/20261012-native-notes-service-digest-fixture.md)。原LLVM重建及完整packaging429/0/26通过，
v331有限接纳，6.4按夹具范围完成；普通MM/M1继续开放。

### F1 — 普通launch共同规格与SYSTEM授权

| 项目 | 合同 |
|---|---|
| 前置 | D139、B1；Native version/layout及start-stack审计门 |
| 交付与提交点 | 固定Assembly/Head持久结构、Action lookup、Launch prepare/query/abort、EntryContract slots、MM loading收据。普通SYSTEM authority来自本地assembler初始scoped grant/机器批准service policy；User authority来自admission。二者共用密封StartPrepare/StartCommit，不把包名/配置UserId当授权。 |
| 拒绝/失败/恢复 | 错误subject/grant/scope、deadline==now、布局/EntryContract冲突提前拒绝；不能在StartCommit内分配/查Package或调用provider；不新增第二launch机制。 |
| 必须验收 | T1权限矩阵、prepare/commit/abort与handle escrow、同operation重放；唯一shared codec按实际注册版本，无重复Rust布局。 |
| 交接给 | F2、BP1/BP2、E1/C接口 |

已完成的 bounded common slice 见[tasks 2.2](tasks.md)与[F1 SYSTEM identity evidence](evidence/20261005-f1-system-identity.md)：内核现支持 sealed `ExecutionSubject::System { assembly, package_instance }`，在与 User 共用的 Assembler StartPrepare/Stage/Commit + `ServicePager` 路径中作 exact scope/context/issuer/layout/charge 校验，并由 SealedCaller、Receive、Fault、Audit 和 ordinary exit 共用 canonical identity；BootServiceSet 专用 gate 明确拒绝 System。该 identity 切片交付时 Native ABI revision 为 11（规范 v11.1）；4.1 的普通 ProcessSelf 切片交付时硬切至 12。当前 Source 内容读取候选的 Native major 为 17（[规范 v17.1](../../../docs/interfaces/kernel-abi/native-abi-v17.1.md)），继承 v15.0 的 SYSTEM issuer 与 v14.0/普通 ProcessSelf staging 条款，要求 executable/descriptor exact 17，拒绝旧 major；Receive revision 3、Fault revision 2 和 AuditRecord revision 2（规范 v2.1）保持独立版本；UserRecord/Membership schema 1 仍拒绝 System。此前[B1/F1 独立复审](../poc-to-target-cutover/reviews/20261005-m1-identity-contract-review.md)记录的是当时的基线，不能再读作当前内核/wire 仍为 User-only。

F1 尚未闭合。普通 SYSTEM 的 machine scoped grant 来源与 mint producer、从已批准不可变 Assembly 和 checked deployment 导出的持久 exact ordinary target、BP1/BP2 选择记录与真实 launch consumer 的同目标核对、普通 MM layout/Prepared consumer、raw domain selector 和跨 VM origin 仍须由原切片共同完成。只存在 sealed identity 和 codec 不构成普通服务的生产启动权；B1/BP1 目标 producer 仍按[tasks 2.1](tasks.md)开放，raw domain selector 由 B1/A2 协同、跨 VM 可信 origin 由 B3 消费。F1 的整体验收与 F2 启动交付不能由 2.2 代签。

实际`formal-m1`接点沿原F1/F2闭合：当前current/dispatcher要求BootRoot收据，pager的`active_mm_pager_owner`也要求target处于blueprint roots且subject/issuer为BootRoot/BootServiceSet；ProcessExitDeclare与fatal prepare仍调用BootRoot terminal/D90路径，其中Ordinary selector只是非PM/MM的BootRoot。首个真正普通进程必须以原staged Process/Thread/subject和自身capability table接入current、pager及Exit/Fault，覆盖Prepare失败、Abort、已发布D90的typed reclaim与Completion owner；不得伪造BootRoot收据、角色或固定handle。既有动态publication的reserve/preflight/commit与WaitCore继续复用，已发布ordinary资源的原release机制继续消费。SYSTEM授权从machine-approved service policy经原可信typed mint owner交付LA到assembler初始表；Source/StartupData/Head和checked grant需求都是输入事实，不能自证权限。runtime u64名称由原owner分配，完整RawObjectId不截断为运行身份。这些尚未实现的消费者留在完整2.1/F1/F2范围，不由2.1t的纯合同验收代签。

独立复验及随后完整 formal gate 发现另一入口遗漏，原[tasks 2.3](tasks.md)现按[独立 binary 修复证据](evidence/20261005-f1-kernel-binary-visibility.md)完成：普通 `sos-kernel` binary 的 `proc` 是 library 外的 Rust crate，不能调用 `pub(crate)` 的 `ExecutionSubject::matches_issuer`。保留这个纯 predicate 的 exact 语义和唯一来源，只补必要 public 可见性及其不认证事实/不铸造 authority 的文档，实际 cross build RC=0。原正式脚本复跑已越过该门，随后在 checked profile 比较门 RC=1。此前 host/lib 与 formal-c3 ELF 通过仍只表示原范围；后续 profile、架构债务和整机门各自验收，不混入此可见性修复。

BP1 的当前[144-byte TargetReference](../../../docs/interfaces/storage-formats/native-target-reference-v1.0.md)固定完整不可变Assembly record的原RawObjectId和原112-byte Action，后者绑定完整SOSWSEL2、SYSTEM/User realm和声明名。默认[DAG v3](../../../docs/interfaces/storage-formats/service-blueprint-dag-v3.0.md)与[configuration v2](../../../docs/interfaces/storage-formats/blueprint-selection-v2.0.md)共用同一目标，Selection维持v1/128字节；boot source仍用112字节。原LoadPlan核record/source与独立Store/workspace和完整checked composition，纯codec/resolver不认证committed eligibility/current publications/trust、完整保留、machine grant或User admission。历史DAG v2/112-byte host切片保留[原证据](evidence/20261006-f1-pinned-action-reference.md)。机器批准的SYSTEM source读取与固定由下述2.1.1交付；actual owner的原commit/selection历史认证与launch consumer继续沿tasks 2.1/BP1 2.1a开放项完成。

上述有限2.1t/BP1 2.1c合同已通过Host1492/0/26、本代Native65原20call及原静态门、独立v209验收；原产物保留、metadata归档与owned cache清理见[证据](evidence/20261011-f1-exact-assembly-target.md)。没有普通Guest运行结论。


原 task 2.1.1 的 [boot source 输入闭环](evidence/20261008-f1-boot-source-input.md)已交付：独立机器输入先于 ELF 固定完整 source/Action/EntryContract/ResourceLimits；原 root image/final Manifest、496-byte readonly metadata 和 376-byte StartupData provisioning 同源批准；原 fresh RawStore 在 assembler domain 4 建立 source claim/business Ref，唯一 assembler 恢复链实际读取 exact source。首次/首次磁盘重启 SYSTEM9 与合法磁盘缺 Ref 的 Source-stage 拒绝通过。该 source 选择是无权威输入事实，普通 checked plan consumer、完整 Package 闭包保留、Assembly/exact target、BP2、machine grant/User admission、MM Prepared 和普通 Start 仍属于后续 2.1/F1/F2；既有 PreparationHead 未改作 AssemblyHead。

完整静态 composition checker 已在[独立复用前置](../native-composition-shared-checker/evidence/20261008-native-composition-shared-checker.md)迁入既有 `package-native-core` 的 `no_std + alloc` 边界；host 直接重导同一实现。原 13 个模块的检查函数体、可见性、bounds、borrow 和 canonical bytes 保持，原 host 测试与实际 RV64 编译通过。此项只完成纯检查代码复用，下一步仍需原 Package 服务提供受认证的 immutable content 与独立完整 composition evidence；workspace source 不能自证，也不提供 ordinary launch authority 或 MM Prepared。

见[普通目标边界审阅](evidence/20261006-ordinary-target-boundary-review.md)。本轮静态前置涵盖 deployment subject、namespace matching、resource parent、Action binding 与 load-plan reconstruction，格式代际切换和反例按下节记录。任务 2.1 与 BP1 2.1a 在来源可追溯性及真实 consumer 的同目标行为得到验证前仍保持开放。

#### F1 2.1 静态部署域前置切片

本片沿原 checked factory/import 和 NativeLoadPlan 表达 `Deployment(workspace, realm, key)`：显式 `SYSTEM` 或非零 `UserId`，不新增运行身份或授权来源。SYSTEM 可以位于 SYSTEM 或 normal workspace，实例资源直接受原 WorkspacePolicy 收窄；User 继续受 UserLimits 再受 workspace 收窄。User 资源行只覆盖实际 User，不为 SYSTEM 生成 UserId=0 或伪 admission。

Namespace v1 继续固定完整静态选择，匹配外层 realm 的 User 私有绑定域：SYSTEM 对应 `user=None`，User 对应相同非零 UserId。`None` 本身不授 SYSTEM 权限；checked `/app`、`/deps` 和其余选择不创建 VFS 对象、NamespaceHandle 或 lease。最早 loader 的 Entry 是否需要 namespace grant 仍由真实 EntryContract 决定，本片不新增必需槽，不建立 SYSTEM VFS。本片保留原 DataGrant 的 User 接收者检查：当前 SYSTEM 的 data/mount 不能引用这类 grant，工作区 storage owner 也不能代替执行 subject。空 private/data/mount 是当前首个 fixture 的实际选择，不构成未来所有 SYSTEM 服务的数据访问合同；若需要 SYSTEM view，须沿原 namespace/F1/E 的授权 owner 明确合同，不能伪造 User 或放宽现有检查。`NoEnvironment` 保持独立。

Window/Related/Workspace/Action/LoadPlan 的 producer、importer 和摘要 domain 同步硬切 v2，realm 统一编码为 `SYSTEM=1:u8` 或 `User=2:u8 + UserId:u64le`。namespace 分量仍为 v1 的 OptionUser；旧外层 magic、未知 realm、UserId=0、realm/namespace 错配均拒绝。部署键仍在每个 workspace 唯一，Action 按 `(workspace, realm, name)` 排序，realm 内 UserId 排序，声明/包的宿主序号不成为持久目标。

该切片只验证静态共同表达、重新检查与实际 ELF load-plan 派生。machine scoped grant、User admission、已批准不可变 Assembly 的持久 exact target、SourceFactory、BP1 node/BP2 记录、真实 Start/MM Prepared 与 guest 尚未交付；2.1、BP1 2.1a 和 F2 保持开放。产品、实际 signed ELF 正反语料、完整测试及清理见[静态部署域证据](evidence/20261006-f1-static-deployment-realms.md)。

[生产 assembler 接点审计](../poc-to-target-cutover/reviews/20261005-b1-v3-and-assembler-review.md)进一步固定 F1/F2 的实际前置：旧 assembler 初始六 handle 没有普通 LaunchAuthority/PM client，旧 Entry 在 Ready 前必调 Identity `DescribeRecovery`，Ready 后只有 sleep。D139 的 SYSTEM/normal 共用同一 assembler 主链，由本地批准 profile 与可信本机 exports 参数化；不能重排旧 C4 bytes 或复制常驻 bootstrap assembler。B1/F1 共同交付本地 scoped launch/PM/MM、Package、自域 raw、初始输入及 normal exports 的生产 grant；F2 在 Identity/Credential、用户 namespace/env 尚未运行时完成 assembler 恢复及首普通 loader 的最小交接，原用户 admission 之后仍核真实 Identity。删除 StartAfter 位、忽略 Identity 错误或只报告旧 Ready 均不满足此门。

当前boot路径的有限检查点见[producer23首次/重启记录](evidence/20261009-f1-current23-first-restart.md)：原严格首次PASS；同盘重启在7 Ready后非超时FAIL。公开ReadyFailed摘要只解码固定元组，未证明MM reply/Close或恢复。历史producer19的2.1.2r门交付保持，当前重启及完整2.1.2/F1继续开放；后续query-memory-lifecycle实现由原独立change处理。

当前原graph/Action consumer切片2.1.2g沿完整Package inputs和唯一NativeHeap实施，完整arena及机器backing同源批准；当前Host六组2784/0/30、Native51及两侧kernel/HS原门已通过，新原严格首次SYSTEM9通过（21events/9canonicalSuccessReady/postnine restore-finish，outer RC0/566.569秒），见[有限证据](evidence/20261010-f1-assembler-package-graph.md)。旧Native50严格首次实际FAIL（18events/8SuccessReady，632.882秒，非超时）；独立MM公开诊断将失败收敛到Decommit成功后同一Release的13次Pending，内部ACK原因仍未观察。共用cleanup每次1 Nativepage Decommit、原64 polls/外层64界保持，当前同源实际门已通过，旧失败的内部ACK因果不代签。见[读取设计](package-content-input-design.md)。该临时checked graph不代签source Action、Namespace、参与者覆盖或Assembly/exact target；完整2.1/F1保持开放。

当前完整owner输入切片2.1.2o已沿原machine/Profile/RootImage/Manifest/StartupData批准workspace/isolation/assembler key/全部11项owner limits，唯一Shared无分配codec与原SOSWSEL2复用；selector硬切456、readonly profile680、provisioning prefix560，selected limits独立且受owner收窄。真实RawStore source reader在原ObjectId/Ref/终态范围门后核完整owner，SourceNone只认完整全零。Host四组2698/0/30、Native52/638源、原Native13及两侧kernel/HS、新原strict首次21events/9canonicalSuccessReady/post-nine全部通过，outerRC0/630.781秒。原Host五fixture失败、E验证工具错误及完整归档/清理见[有限证据](evidence/20261010-f1-assembler-owner-input.md)。此项只关闭完整owner交付与比较；独立participant coverage/State/External inputs、Namespace/source Action到原checked deployment/LoadPlan、Assembly/LA/MM Prepared/普通Start与完整F1/M1继续开放。本轮同盘重启未执行。

当前完整composition/Namespace/source Action consumer切片2.1.2n沿原machine/Profile/RootImage/Manifest/StartupData批准完整SOSNSEL2 ObjectId和有限sole-local SYSTEM/同owner PackageInput user=None/完整State与External空集kind；按source canonical revision关联实际包，沿原State/External/Namespace/with_checked_local/NativeLoadPlan核同一Action、Entry与resources。selector硬切496、readonly720、provisioning prefix600；完整owner与selected limits仍分开，原SOSWSEL2 bytes不变。Host四组2703/0/30、Native55原20calls/Native13、两侧kernel51/bootstrap/restore-prefix与HS原13tests/56负门、新原strict首次21events/9canonicalSuccessReady/post-nine均通过，638源同源，outerRC0/615.804秒。Native53 relocation失败、Native54新sort拒绝与其actual stable多函数环分别保留；两path拼接和原BTreeSet逐项insert保持原语义，仅四exact unstable类型按原MAX补有限递归证明，所有预算/NoRelocations/unknown拒绝保持。见[有限证据](evidence/20261010-f1-assembler-composition.md)与[读取设计](package-content-input-design.md)。只关闭静态接点；不可变Assembly/持久exact target与闭包强引用、当前grant、LA、NamespaceHandle、MM Prepared、普通Start/NORMAL/F1/F2/M1继续开放，本轮同盘重启未执行。

原 F1 2.1 的 [2.1p Assembly 持久记录与恢复核心](assembly-persistence-design.md)已交付无权威codec、exact source/完整winner对应和有界恢复：Host1036/0/0、Source641和RV64 no_std库check通过，实际43二进制/1329编译文件完整保留，独立core-v169验收通过，见[有限证据](evidence/20261010-f1-native-assembly-core.md)。复用原SOSWSEL2/RawObjectId/112-byte ActionReference和Package publication winner，不改PreparationHead。完整闭包取得、operation journal/AssemblyHead CAS、真实同目标consumer、BP1/BP2及首ordinary NamespaceHandle分别由同一原owner接通，2.1/F1不因该核心交付而关闭。

原 2.1j 已交付同一 assembler 的 business operation journal codec 和完整历史恢复事实：224-byte Prepare/Committed/Aborted 保持原 token、exact base/candidate 与原终局 sequence，拒绝跨历史 token 复用，当前 Prepare 的 unchanged base 保持 pending，历史终态不由今日 Head 重算。Host1048/0/0、Source644、RV64 no_std库check和独立core-v170通过，43实际二进制/1329编译文件完整保留后清理544060561字节owned target，见[有限证据](evidence/20261010-f1-assembly-operation-core.md)。实际闭包取得、同 owner journal writer/AssemblyHead CAS、取消决定和 Native consumer 继续沿原 2.1 接通；本核心不关闭2.1/F1/M1。

原 2.1w 的[机器批准 Boot SYSTEM issuer 联合交付](evidence/20261011-f1-approved-boot-system-issuer.md)已完成：exact plan 独立批准完整 scope，整代 root/issuer/同时 child 保持原 11 槽容量；同源硬切 ABI15/SYSTEM6/NORMAL5、typed delivery/Close/Duplicate 与原 owner D90，actual formal LA op2 从 current/local grant/Clock 取身份。Host4302/0/34、Native73/原预算门与 SYSTEM9 首次及同盘重启各 21 events/9 canonical SuccessReady/三份 stable current factory 观察通过，独立 v225/v226 接纳有限范围。Guest 未注入 ordinary op2，不实读 Clock counter；immutable Assembly 与本代 runtime 名字的关联、持久 exact target 的实际 launch consumer、普通 MM Prepared/VU/current/pager/Exit/Fault 继续沿原 F1/F2 开放项实施。本片不关闭完整 F1/F2/M1。

原 2.1x 的[本代 runtime target owner](evidence/20261011-f1-runtime-target-owner.md)沿同一 assembler 保留完整 checked correspondence、原 Action association 与 full record/source；pending 在原 persist 前预留，成功后才提交私有非零名字。显式旧 record、A→B→A、provider veto 与新 record 不继承旧 exact child 已通过 Host；唯一 NativeHeap 保留 live pages，history 按实际 retained pages 计算完整 pair，原 source parser 无分配校验复用全部 guards。同652源 Host4313/0/34、Native75/原预算及55完整layouts通过。生产 Entry 在 Ready 后实际执行 Clock、canonical80B Snapshot、LA op2、temporary Close，再绑定 exact child。首次 v4 与 mandatory parent SHA 绑定的同盘 restart-v4 均通过原strict21events/9canonical Ready/三份stable factory及全部10阶段，outer RC0/inputs_stable=true；独立v237接纳有限联合运行期范围，398 metadata成员已归档，2.1x完成。最后观察点是原Clock请求，不能声称回复或读取private owner；普通Namespace、MM Prepared、Start及实际动态lease/复用仍归原F1/F2。

### F2 — 最早普通SYSTEM服务启动

普通 MM creator 接线前，先按[四阶段取消合同](design.md#f1f2-普通-creator-的取消与回收)完成原2.1y：当前Seal后StartPrepare拒绝会正确保留AS handle，但Building abort、BootRoot rollback和Process D90的现有adapter都不能终结这个尚无Process/permit的ServicePager对象。原MM creator负责真实source/backing/resource lease，assembler保持同一LaunchOperation和exact target；成功Move才转交原permit/目标生命周期。未知效果和owner死亡在原custody facts中推进，不能先退款或猜一个新操作。这里是生产creator接入前置，未由2.1x完成。

原2.1y.1已沿原AS arena交付[内部custody与resident lineage](evidence/20261011-f1-ordinary-creator-custody.md)：Active MM与实际assembler child先核才分配，seal固定同一MM pager/target charge，原caller table共用StartPrepare core唯一Move；resident key为封闭来源，完整identity留原AS。Host两配置2411/0/8、同654源Native76原20calls、原Native/kernel/HS预算与63完整compiler blocks通过，独立v241/v242接受有限机制；AS5440不变、storage增加143360，预算未放宽。2.1y.2须在同gate用实际held lease/AS证明旧key afterMove零取消effect，联合fault views/真实backing/scrub/root-ASID和单次账；2.1y.3接实际current MM capability与assembler sealed IPC/source/operation。完整2.1y及普通MM Prepared、Start/VU/Ready/exit仍按原F1/F2门验收。

原2.1y.2a已接[内部物理取消](evidence/20261011-f1-ordinary-creator-physical-cancel.md)：held lease/AS同gate拒绝成功Move后的旧key，Building token/完整coverage先核，共用原D130正反PTE/attachment/actual remaining owner预约与scrub cursor，实际detach后释放预约并消费原views/推进fault floor；原empty root/ASID关闭后move-only lease保留physical fact，新一代旧mutation拒绝。Host default1133/0/4、formal1298/0/4及同654源Native77 producer/66完整compiler blocks通过；它未创建实际Native/IPC入口或ordinary MM operation/source/backing/resource账，physical fact不是refund。2.1y.2的真实borrow lifetime/单次settlement、2.1y.3接线与完整M1保持开放。

下一原2.1y.3a按[实际source与运行时接线](design.md#f1f2-ordinary-source-与运行时接线)联合实施。现有Package窗口读取只产生私有bytes，原CollectedAssembly不持object-page/backing lease；MM boot requester也不提供ordinary target layout。原Package source producer、assembler instance/LaunchOperation、MM registry operation及kernel control/AS/view custody各保留自身真值，创建从实际current MM和原Reply/Invocation取认证；真实Begin/Query/Cancel先核source lifetime和单次结算，再推进materialization/Start/current/pager/Ready/exit。原1.6有限合同已获独立v246 source复审：12项合同门、18处实际anchor及654源map稳定通过，报告 `target/evidence/root-f1-boot-issuer-joint-review-v246/ordinary-source-runtime-contract-review.json`，257376 bytes / `4018353c78147768950a7446f67cb4c0e3d6815ad603dead5e44236443d8d120`；本AS borrow/scrub先于root-ASID，唯一AS handle须由原producer实际交付。1.6合同验收时产品仍为ABI15；当前Source sealed-content READ候选已同源切换Native major17（v17.1），有限接线见[本轮记录](evidence/20261012-f1-source-sealed-content-read.md)。实际2.1y.2/.3/.3a及完整F1/F2/E2/M1未完成。

原 `.3a` 的 MM 死亡接线先按[未发布 source 保留合同](design.md#mm-死亡中的未发布-source)实现：只有实际 Ready MM fatal D90 联合 gate 可消费原 Source owner 的完整 coverage witness，保留原 table snapshot/token 与 unknown custody/charges 后冻结。原 Revoking generation 的实际 Close/ACK 后才经原 frozen reclaim_table 取消、清匹配 pending 并 retire；Source 未终结须阻止 MM control/import 与 generation 复用。ordinary staging 和最终 close 保持严格，unknown Prepare/Seal、coverage 错误、任一联合预检失败、晚 ACK、重放及旧 A/新 B 均需对抗性验证；当前接线未完成。

真实 Source seal→adopt 接入同一 `.3a` 时，先联合原 ObjectAccess/IPC/keeper/D130 与 frozen typed close 排空实际引用，再完成物理 Close/ACK 与 MM control/import/generation 退休；全量 Source-retired 检查不得阻断持最后引用的整个 final-release wave。正常已发布 Source 与 unknown 未发布预约共存的完整收尾须单独在实际交付路径验收，现有私有未发布机制不签该门。

原 `.3a.1` 的 HS v6 CacheResident/Seal/Sealed backend 先沿原 journal/FrameLedger 实现并作有限 Host/同源 Native 原预算验证，见[有限 backend 证据](evidence/20261011-f1-source-cache-backend.md)。它不计 Preserve，只有实际物化后计 resident；全范围预检后撤写，重放保持 sealed permissions/lease，真实释放后才结算。该私有底座仍不产生 Package source/typed transfer 或 MM creator wire，不关闭 `.3a` 的真实 source/Guest 门。

| 项目 | 合同 |
|---|---|
| 前置 | F1、B2的SYSTEM assembler/Package/raw；normal消费另需B3/B4 |
| 交付与提交点 | assembler恢复自身Head后按exact Action读sealed包，MM为普通进程准备layout/stack/TLS/StartupData/grants，PM消费permit。ordinary SYSTEM的初始代码/栈先由MM完整驻留，单Thread服务不依赖未交付的demand heap；仍是普通MM对象而非boot seed。先运行NoEnvironment最小SYSTEM测试服务，再用同机制启动真实loader/Identity/Terminal等；本片不等D真实用户或E完整namespace。 |
| 拒绝/失败/恢复 | Building/SealedUnbound由原creator终结真实source/backing/attachment/scrub/root/ASID；StartPrepare成功Move后只能原permit Abort→StartFailed/目标D90，Commit后原published D90。unknown、lost reply及creator死亡保留同一operation与charges查询/收尾，实际终态后单次结算；loader故障由生命周期观察停止受影响服务。首ordinary ReadBorrowed消费者核D130实际Package source/backing lease、attachment和外部owner lifetime。 |
| 必须验收 | T2 ET_DYN/栈/W^X/guard/fence.i与Start初始栈；T3真实SYSTEM普通VU entry→typed Ready→exit；T4grant越权/异常退出与无提前退款。 |
| 交接给 | BP3；C2/C3、D2、E2/E3；B4 normal同机制 |

### F3 — 真实用户single-member launch

| 项目 | 合同 |
|---|---|
| 前置 | F2、D3、E2/E3、C4；机制接口和admission出口具备后，与D4及G1最小原shell consumer同批实现，D4组织首次登录 |
| 交付与提交点 | 同一launch路径消费真实admission、当前Assembly/Action、namespace、EnvView与stdio，启动普通shell及小应用。/bin仅ActionView；初始User/Workspace从密封context，startup display字段无权威。heap/stack沿ordinary MM commitments。 |
| 拒绝/失败/恢复 | 用户不能请求SYSTEM grants或重放admission；wrong namespace/env/旧Action权限撤销拒绝；执行未知结果查询原LaunchOperation，不重复启动。 |
| 必须验收 | 与D4/G1使用同一真实shell联合验收：T3实际认证用户single-member返回结果/Completion、heap合法fault与guard拒绝；T4用户崩溃仅原owner D90、无BootRoot依赖。三者分别满足各自全部门后才关闭各自切片。 |
| 交接给 | D4/G1联合验收出口、G2、F4/F5 |

### F4 — Promote、Assembly激活及版本投影

| 项目 | 合同 |
|---|---|
| 前置 | F3、E2及原Package publication journal |
| 交付与提交点 | 接用户staging→受权Promote→完整Package/current-trust验证→immutable发布，再单独构造Assembly闭包并CAS本地Head。safe升级先停止受影响writer/撤lease，VFS准备CoW candidate；同schema继承，不兼容schema须exact迁移Action（旧RO/新RW），无迁移则拒绝。candidate durable后与StateBinding一同随AssemblyHead CAS公开，VFS无另一当前safe指针。旧Action/进程pin旧revision；新lookup见新Head。/app与/deps只投影exact实例bytes；依赖失败不退回同名latest。 |
| 拒绝/失败/恢复 | Promote成功/Head失败报告已安装未激活；每阶段reply-loss查询原operation；未授权bytes不能被provider raw权限洗白。满盘保留旧Head，不GC活对象。 |
| 必须验收 | T1提交分离、first-winner与引用闭包；T3从SDK制作/安装/更新，旧Action仍固定旧代码；safe写权须当前合法lease，不能旧Action复活旧writer。至少覆盖同schema分支共享和无迁移拒绝；T6Package、safe候选与AssemblyHead各持久边界恢复无错配。 |
| 交接给 | F5、H2 assembly snapshot、J1 |

### F5 — multi-member与ordinary资源闭环

| 项目 | 合同 |
|---|---|
| 前置 | F3/F4；既有Native ABI/版本/layout裁决已同步 |
| 交付与提交点 | 真实direct ContentBinding装载多member ET_DYN；至少一个非纯RELATIVE依赖调用及两个provider版本改变可观察结果。相同consumer不同binding形成不同closure/instance；补齐MM ordinary Reserve/commit/grow/release和fault consumer，接D122 heap/合法stack fault及process exit回收；权限绑定真实User/Process/Mapping，不能借BootRoot grant。 |
| 拒绝/失败/恢复 | 未知note/ABI/relocation稳定拒绝；无runtime symbol/name search；write窗口关闭后RX/RELRO；unknown资源留原operation/quarantine，不偷退款。 |
| 必须验收 | T2 SDK clean build与relocation corpus；T3真实依赖执行结果、ASLR/heap/stack/all-hart；T4fault/取消/D90资源集合回到合法余量；不得用host ELF解析替代guest执行。 |
| 交接给 | G3真实pipeline、多版本/资源M1验收、J |

F5 的 placement 成本门见[tasks 3.1](tasks.md)：修复前 host `NativeLoadPlan::materialize` 每物化一个 member 都重验全部 bases 并对比每对区间，按原逐 member 用法，一次 N-member 闭包有 `N²(N-1)/2` 次 overlap 比较。[固定输入审计](../poc-to-target-cutover/reviews/20261005-native-closure-geometry-review.md)已用实际 checked 4–64 member fixture 验证调用路径和结果；这是原 F5 的架构债务，不混入 B1 producer。实际 loader 应沿同一次不可变 closure/MM Prepared 布局确定整组核对边界，在首个输出前完成整组 alignment/overflow/overlap 核对，并保留每成员失败不触及该输出的边界；不能仅删掉每次检查，也不新增第二份 placement 权威。当前 host 时间观测不替代实际 member 上限、编译配置、guest budget 和失败/回收验收。

上述修复前 API 已由[host placement 局部交付](evidence/20261005-f5-native-placement.md)硬切替换：`NativeLoadPlan::place` 先核整组，返回私有字段、不可变借用的 `NativeLoadPlacement`；成员物化不能替换 plan/bases，仍沿原 recipe 完成 direct provider/relocation/buffer 检查。每批完整闭包扫描为 `N(N-1)/2` 对，64 成员从 129024 降到 2016；不包含 recipe 的局部比较。完整包装层与实际 fixtures 的 debug/release 正反语料通过，没有 global cache、新运行权威或 quota 调整。此 host view 不代表 MM Prepared、实际 Native 进程或 guest deadline 已交付，原 3.1/F5 保持开放。

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。

## Ordinary ProcessSelf bounded common slice

原 [initial-capability-source-design](../poc-to-target-cutover/initial-capability-source-design.md) 的普通 self producer 缺口先沿 lifecycle/capability owner 关闭。StartPrepare 的 ProcessHandle 只观察，原 Caller Move/Delegate 不能扩权；因此分配明确的 StartPermit target-self operation，而非伪造 source slot 或 BootRoot draft。Native 预留位置义务要求 hard cut 到 ABI 12，实际 fixtures、provenance 和 checked formal profile 需同源重建。实现只新增不可见 self staging 状态，生命周期和 authority 仍归原 owner；同一普通 Commit/Abort/D90 消费其计账。EntryContract slot/policy 来源、原 assembler runtime、immutable Assembly/source admission 及 MM Prepared 仍按 F1/BP1 原项交付，本片只核 common kernel/wire。


### 2026-10-12 原 2.1y.3a 当前接线

Source factory 与 Package v3 producer、同 checker assembler code bindings/projection、
原 LaunchOperation Source custody 和共享 LA deadline 已有同源 Host/Native 有限验证，
见[原 source 接续记录](evidence/20261011-f1-source-package-cache-write.md#2026-10-12source-factorypackage-producer-与-assembler-consumer-候选)。
actual assembler 在取得 Sources 后仍 idle。下一步继续实际 ordinary MM 的完整输入与
Source transfer、current Reply/CallContext/current LA admission、原 creator lease 保留、
Building AS 取消和单次结算；原480B control、8附件、16页bulk机制不放宽，不能以一个
Source或裸plan hash替代完整closure。真实 Guest acquisition、Package death/MM survivor/
physical business ACK与完整 M1各自验收，2.1y.3a/F1/F2/M1保持开放。
