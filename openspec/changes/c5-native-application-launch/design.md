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

## Validation
从SDK clean build真实包；登录后single-member运行、资源与CompletionRecord；Promote/Head每持久点恢复；多版本deps调用、旧Action pin；ASLR/guard/W^X、heap合法fault/unknown/D90；wrongUser/namespace/EnvView/handle和过期deadline拒绝。host与ELF通过不代签VU first-entry。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出F1, F2, F3, F4, F5的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
