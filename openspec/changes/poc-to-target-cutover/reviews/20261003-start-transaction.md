# LIFE-1 / 普通启动事务逐项审计（2026-10-03）

审计输入 HEAD：`26aa067de78622aa2dd4a8bd7a39d118f4b781ba`。按 LIFE-1、D113、启动架构及当前 Native ABI10 继承的 §4.3，核对 ordinary StartPrepare→StartStageHandles→StartCommit、Close/abort 与 production publication。未重做完整 BootGeneration/D90 审计，未修改主线实现或权威正文；新增修正任务全部 PROPOSED、未实施。

## 1. 结论与范围

确认一个新的 P2 栈绑定缺口：所选初始栈没有被 final gate 限定为 exact Stack 和对应 pager population。两项隔离 host 观察均成功 ProcessLive，另立[栈绑定完整性项](../../start-stack-binding-integrity/proposal.md)。确认原2026-08-31 request deadline 等号债务仍未修，既有 formal route 测试已直接观察等号接受，另拆[请求期限机械项](../../request-deadline-boundary-integrity/proposal.md)；不改变独立 grant/LaunchAuthority ceiling 的截止 tick 语义。

两项独立文档冲突为 [MappingSet domain v7/v6](../../layout-digest-contract-reconciliation/proposal.md)、[Startup ABI及production当前证据](../../startup-current-evidence-reconciliation/proposal.md)。此处不以源码反向改架构：MappingSet v6 有现行D125/boot bundle/启动正文共同支撑，Stack/DownwardStack 目标则已由启动架构和接口定义。

本轮48项唯一既有host tests通过，51次执行含filter重叠；另2项隔离错误现状观察通过。测试使用真实host VM/HandleTable机制与NoopPublication/FakeObjects等fixture，不证明 production scheduler、真实VU entry、普通User producer或多member运行。未确认公开用户可达越权，没有新QEMU失败证据；原C4出口保持独立。登录、shell、普通`/app`/`/deps`闭包及C5 apply未完成。

## 2. 任务与规范逐项核对

权威：[启动架构 §2.18.3](../../../../docs/architecture/execution/startup-and-exit.md)、[D113](../../../../docs/decisions/D113-startcommit-wire.md)、[Native ABI10](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)及其继承的[v9.1 §4.3](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)，普通/BootRoot边界按[M1归属](../../../../docs/roadmap/milestones/m1.md)与原phase门。[物理索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/start-transaction-evidence-inventory.md)仅提供源码/测试声明及SHA，不代替执行证据。Atlas先project open再scoped搜索；宽scope partial/空结果和一行偏移均以当前物理源码复核，不推出无consumer。

| 条款 | 当前实现核对与判定 | 证据边界 |
| --- | --- | --- |
| schema在descriptor与mutation前检查 | typed route重查Blocking、inline/count/descriptor、clock epoch与请求期限；错误shape不消耗AS、launch或budget。等号问题单列。 | formal noncanonical/atomic tests；shared decoder与route职责分开。 |
| authority派生身份与ordinary issuer | Prepare从scope固定User/workspace/ABI/class，wire只盖package/launch/assembly；ordinary路径拒绝BootServiceSet，不凭caller payload生成BootRoot。 | ordinary BootServiceSet拒绝与ABI tests；trusted admission/普通producer未完成。 |
| exact AS Move与ownership | 未借用、sealed-unbound、同launch/assembly/pager、成员generation才Prepare；成功AS归Draft Process，取消不返还assembler。 | prepare失败原子性与正常binding tests；fixture sealer不代表真实MM producer。 |
| launch/capacity预留与预算 | Process/Thread/permit/source槽、lifecycle epoch与production reservation均在不可失败尾段前预检；staged预算只在成功批次增加，terminal后归还。 | reserve failure与budget tests；本轮不重算guest容量。 |
| MappingSet canonical身份 | 按MappingId排序、字段/population/class/charge/双guard进入digest；seal重算真实records。ABI8.1/9.1写v7，与D125/实际v6冲突。**F3**。 | 既有digest字段变化test与逐字段静态核对；不是独立重编码的wire golden。 |
| Stage仅Move/Delegate及线性permit | Borrow/DelegateExact拒绝，自控制permit不得被escrow；其它permit仅Move，已pinned不可转移，IPC composite未接通前不放行通用transfer。 | capability/Stage tests；不把kernel handle零grant当授权ceiling。 |
| 首次成功pin与exact coordinator | 先全批preflight/retain，成功后才pin；失败首批仍可Move；后续Stage固定Process generation，Commit/Close入口自行重查当前表observation。 | pin/foreign-table/terminal abort test；不会依赖早期wrapper假设。 |
| 全批escrow/reservation原子性 | target slot有界唯一且不覆盖既有staging；Delegate retain前缀失败逐条release，所有可失败步骤完成后才Move escrow和Reserved。 | mixed Move/Delegate与失败batch tests；ObjectAccess为FakeObjects。 |
| final grant/revocation重验 | Commit全量重验staged对象revocation/ceiling并计算InitialGrantDigest；真正内在失效进入原terminal abort。 | authority revoke/epoch/deadline与staged grant tests；grant等号有独立契约。 |
| 调用deadline与authority失效分开 | expired request应只拒绝当前尝试；当前gate仍用deadline<now，equal可Prepare/Stage/Commit，与Wait到期相反。**F2**，原债务未修。 | 既有formal route的deadline=now=(50,3)执行成功；生产MM/post-MM相同比较仅静态核对。 |
| preflight token与same gate提交 | private non-Copy plan捕获SATP/entry/SP/TLS/startup/grantdigest；同route紧接commit。AS短mutation marker返回WouldBlock；内在失败可terminal abort，不能把整个preflight统称零效果。 | 源码调用顺序与publication rejection tests；没有SMP并发证明。 |
| exact seal/record/PTE与W^X | 同generation、seal/pager digest、逐leaf与record/population双向对应；entry RX/content-sealed、guard及uncommitted空PTE，整个AS无W+X。 | layout/PTE/stack frontier/pager drift tests；真实host VM，不是实际hart fence。 |
| 所选初始Stack及pager/population | final gate仅核RW+NX/SP与已有guard，没有kind与pager/population选择检查；Anonymous/FullyMapped/无guard及ServicePager FullyMapped Stack均成功Live。**F1**。 | 两项新增隔离观察；详情下节，未修改生产函数。 |
| entry/TLS/StartupData及首次frame | entry最低instruction对齐、SP16、TLS exact RW+NX范围；seal固定RO+NX StartupData/revision，production vacant frame归零再填a0/a1/a2。正文仍写Startup1，实际2。**F4**。 | SATP/entry/TLS/startup fixture与proc静态核对；本轮没有首次VU执行。 |
| handles/ProcessLive/ThreadReady发布 | staging全量重查后target转Occupied、Move source消费；immutableStartFact与AS Live/permit Consumed，ProcessLive后ThreadReady，commit无provider调用和Result尾段。 | host正常发布/duplicate与真实proc源码；未执行production ready queue。 |
| cached replay与观察关闭 | Consumed同permit返回原epoch/sequence/fact；Aborted/stale拒绝；Close consumed只释放观察，prepared原abort，route后关闭permit handle。 | duplicate、pre/postcommit Close及formal Close tests；不授予重新启动权。 |
| abort恢复与StartFailed/D90 | abort先全量核coordinator、staging/Move source代际与AS Idle；后不可失败恢复原source、releaseDelegate、unpin/预算/launch reservation，保留StartFailed和AS给D90。 | rollback/batch/close tests；不由此代签完整D90 reclaim。 |
| coordinator退出的child闭包 | snapshot含owned/published/escrow permits，nested child同时预检abort，不让Prepared child阻塞freeze或被generic release静默丢弃。 | 一个既有nested child退出test；完整D90另有前轮证据。 |
| 实际route与production消费者分层 | trap→proc aggregate lifecycle→typed route，production reserve、SATP/frame/WaitCore/ReadyQueue已编译接线；ordinary生产输入尚未形成。 | 物理调用链与hosttyped route；C4根producer由原guest验收持有。 |
| 当前LIFE-1文档与原phase | 无日期段及proc注释仍整体称BootGeneration/MM/D90生产输入未接；应分清受限C4已运行和ordinary/generic剩余门。**F4**。 | 原[C4出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)独立引用，本轮不重跑或修改phase。 |

## 3. F1：Stack selector与pager/population缺检查

`start_prepare`只证明descriptor的entry/stack/TLS属于该AS当前mapping generation。`validate_mapping_object_binding`对kind已是Stack的record限定Private、RW+NX、population与双guard；`initial_mapped_range`对DownwardStack也要求Stack。合法FullyMapped Anonymous数据仍能绕开这些专属检查。最终`validate_layout_snapshot`选择`plan.stack`后只核RW+NX、范围/16字节对齐，`guard_ranges`允许两侧0；因此“已有guard没有PTE”不等于“必须有永久双guard”。

| 隔离输入 | 实际结果 |
| --- | --- |
| 原fixture不改records、digest或PTE；descriptor word6选原TLS record（Anonymous/FullyMapped、guard=0），word7=0，word8/9=0 | Prepare和Commit成功，Process与AddressSpace Live，原digest不变；被选record仍Anonymous/无guard。 |
| 保留正确Stack、RW+NX与双guard；只通过test sealer将ServicePager人口改为FullyMapped并重算digest；SP offset=0x3fe0 | Prepare和Commit成功，Process/AS Live；选中record仍Stack/FullyMapped，原权限/guard不变。 |

修正应在共享final gate证明typed Stack与pager/population，保留原真实PTE/guard/commitment校验。普通fully committed栈可用DownwardStack/committed_size=size，不需要兼容FullyMapped别名。这里没有当前生产ordinary assembler或公开用户可达性证明；fixture仍使用NoopPublication，不能声称实际线程已经运行或构成越权。

## 4. F2：原request deadline等号债务

LIFE-1的2026-08-31债务明确要求request-side未过期为now<deadline，并禁止只修formal而保留generic launch。当前ordinary validator及production MM/post-MM StartCommit仍为deadline<now拒绝；既有formal route测试的helper设deadline=(50,3)，同测试now=(50,3)，成功执行三步及缓存重放。WaitCore在相同tick已经到期。

此项仅修有限请求尝试的门。grant/LaunchAuthority ceiling按自身契约在截止tick可用；它们不应因变量都叫deadline而被全仓改写。canonical零期限Close/ClockNow及将字段用于typed status的schema不属于到期判断。过期Prepare/Stage/Commit须在descriptor/mutation前拒绝，不abort仍有效launch；原正常fixture应改为未来deadline，另加等号/after/epoch与完整前后状态回归。

## 5. F3/F4：限定规范与证据同步

Native ABI10继承v9.1启动章节，v9.1与v8.1§4.3的MappingSet domain及“唯一格式”写v7；D125、boot bundle、启动正文和唯一内核函数都明确v6。逐字段静态对照，initial record class紧随share、charge/population/双guard顺序一致；这里应修规范副本，不为文字冲突重生digest链或升版实现。

启动entry正文的Startup1与shared常量/ABI/实际publication的2冲突。LIFE-1无日期“生产输入待C3/C7”、production D90 rendezvous未接线的总括和proc输入注释也过期；受限C4十一根、整代D90/D130与ordinary生产缺口必须分层。两份新文档提案只同步这些确认过的条款，不改带日期历史，不重复已有Native symbol version-chain/接口状态项目，也不把generic bulk或登录路径标为完成。

## 6. 执行与证据保全

主线既有tests分29条串行filter命令，全部RC0、无0命中；51次执行、48个唯一名，重复计数不相加为覆盖数。三项前缀带入的邻接测试为IPC invoke_start_prepare、prepared tombstone和BootGeneration permit wait facet，清单如实保留。物理声明集合与实际名由[只读verifier](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/verify-evidence.py)独立核对；每条命令、原stdout/stderr、时刻、filtered数及源/Cargo输入前后SHA均保存。

managed worktree从同HEAD建立，仅在lifecycle tests模块新增102行、0删除，生产函数与Cargo不变；一条命令运行2项观察，RC0/1091filtered。原[纯测试补丁](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/observation/start-stack-observation.patch)断言错误现状，不能直接合入为正确性回归。本轮没有原型实现补丁、QEMU、RV64构建、实际trap/first-entry/ready queue/all-hart运行。

两轮统一RUST_MIN_STACK=67108864，只影响host测试线程。专属targets的初始absent检查留在工具输出，未独立保存机器日志/runner；[运行者声明](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/start-runner-declaration.md)明确记录这一证据限制，不伪造补录。清理前754112/755160KiB、删除RC0及最终absent均有原日志；其他缓存与C4fixture保留。观察证据保全后归档本轮review worktree。主线Rust/规范与baseline逐字一致；[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/manifest.json)保存原字节SHA、LIFE-1任务片段与执行分类，[交付检查](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-transaction-20261003/delivery-checks.json)记录OpenSpec strict、链接及原始stdout/patch的精确空白排除。本轮不修实现、不重开C4，不推进C5或普通登录、shell、`/app`/`/deps`。

## 7. 后续修复追踪（2026-10-04）

上述 F1 是 2026-10-03 审计时的历史观察。独立 change [start-stack-binding-integrity](../../start-stack-binding-integrity/proposal.md) 已在共享 final gate 补足 Stack kind、pager/population 与双 guard，并将两项观察改为拒绝及 terminal rollback 回归。该 change 的[执行证据](../../start-stack-binding-integrity/evidence.md)记录 host 全库测试、BootWired 正向路径、RV64 构建及未完成的 guest/普通 User producer 边界。F2、F3、F4 不属于本次修复。
