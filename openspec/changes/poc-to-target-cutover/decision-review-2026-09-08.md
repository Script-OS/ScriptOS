# 2026-09-08 临时决策记录

用户授权：尚未逐项决策的部分按推荐方案推进，记录在此，供次日集中复核。
以下是该授权下采用的默认决策，不表示用户已逐条审阅；用户后续调整时同步权威正文、ADR与实现。
本文件保存取舍和复核入口，正式语义仍由架构正文与接口规格持有。

## 1. 启动审计由独立 Audit root 收集

采用已有AUDIT-1角色的最小收集部分。Audit拥有审计读取权限和启动暂存；PM只监督其生命周期，
HiveBase不增加日志持久化或SoS策略。C3改为七根，C4改为十一根；不保留可选Audit或六/七根兼容分支。

canonical顺序是`PM / MM / Audit / block / rng / raw-store / Entropy`。
Audit放在index2，后续索引顺移，以继续使用现有“依赖只指向前序root”的拓扑校验；
没有为保留旧索引新增通用DAG重排。C4在这七根后按原顺序加入四个控制面服务。

理由：生产InvocationArena的64个audit capsule没有消费者，已格式化raw-store在mount时耗尽。
PM临时存储会增加PM的全局观察权并引入后续交接；独立Audit的权限和长期owner一致。
影响：root artifact、PM初始permit表、machine profile、签名bundle均需重新生成。
旧六根测试结果只保留为历史证据，不能代签七根闭包。

## 2. C3只承诺有界易失保留，C5前闭合持久化

C3正常启动观察在CryptoReady checkpoint结束，故障/恢复实验各有自己的有限出口与预算。
spool由machine资源预算预先落实，不覆盖、丢弃或无限扩容。raw-store继续零client domain、零put staging。
这段记录可能因断电或整代回收丢失；不承诺启动第一条IPC起的断电零丢失，也不宣称可无限运行。

在C5首次用户激活前，同一Audit角色必须接入持久sink，并以durable checkpoint覆盖启动记录。
Audit写raw-store产生审计的递归问题单独列为硬门；当前不引入普通IPC的审计豁免。
Audit死亡或source满载时，D90终止不能等待Audit排空，也不能依赖新的普通audit capsule。

## 3. 收集接口是kernel-local Drain/Wait

AuditStream只读取内核已有的Terminal事实。普通Audit Endpoint既无法读取内核source，
其调用又会产生新capsule，因此不采用服务向Audit发普通IPC来替代kernel drain。

第一实现切片采用单条记录的prepare/revalidate/commit接缝：先固定exact source slot、EventId和完整
记录，再由外层预检copyout及Wait publication，成功交付后才释放source。失败copy产生的部分目标字节
不构成交付。Active不可读取；较早Active不能阻止后面的Terminal。
单条交付是有界Drain的最小实现，不增加batch游标或提前优化；公开wire与资源数值在接线前固定。

## 4. 超时取消债务的处理边界

核对结果：当前Invocation handle grant直接沿用operation deadline；通用授权以及Wait都明确检查
handle自身deadline。现有文档没有规定一个可用于超时后Cancel/TakeResult的独立观察期限。
因此这不是可以直接删掉时间检查的机械修复。保留通用Grant检查，不造无限deadline；
先推进已闭合的启动审计方案，再单独设计Invocation执行期限与终局观察权限的分层。
已提交Cancel接线不代表超时清理完成，真实超时/ClockEpochMismatch运行证据仍缺。

## 复核入口与实现状态

容量复核补充：本轮审计时raw-store的bootstrap Read/Write/Flush和raw-store/block/rng的MM请求会刷新
单次deadline后继续重试，尚无总attempt上限。采用的收束方向是把逻辑操作的总尝试预算与期限
落实到受验证的service/machine profile，耗尽按现有ReadyFailed闭包处理；作为独立切片实现，
不把这个问题混入单条Drain。现采用每个Ready前MM请求及raw-store单页Read/Write/Flush最多4次
attempt（首次+3次暂态容忍），正常完成只需首次；这是一项明确的失败容忍策略，不声称可克服
持续不可用。保留原retryable分类与每次有限window，未知副作用不重试；第4次失败后不再Invoke/yield。
相关ReadyContract统一从v1升v2，次数进入digest，真实service artifacts/profile必须同步重生。
64MiB测试盘的normal namespace为32,505,856 bytes（7,936页），arena为30个1MiB segment，
254仅是reserved-prefix逻辑页读次数。现有raw-store artifact资源上限仍是1GiB/1023 segments；
不能把一次成功运行的页数、设备总页数或64个并发capsule误当整个mount的累计事件上界。

只读walker审计得到的粗上界仍很大，不能直接当可用spool配置。后续必须进一步核对树/物理页
唯一性及工作量准入边界；如果所需暂存超过机器真实资源，须在公开接口接线前收束容量方案，
不能借“总数有限”宣称已经适配当前机器。

- [D131](../../../docs/decisions/D131-startup-audit-collection.md)：启动审计的正式取代链与约束。
- [IPC审计正文](../../../docs/architecture/kernel/ipc.md)：所有权、交付、等待和失败不变量。
- [原方案论证](boot-audit-design.md)：比较PM、独立Audit与kernel/HiveBase方案。
- [plan §2](plan.md)：构建、源码和QEMU证据；这里的决策不自动使C3验收通过。

单条Drain机制已完成并通过kernel867与完整正式回归；当前仍是六根generation，Audit root和
公开AuditStream尚未接入，没有用这些机制证据代签七根运行。后续切片继续回填plan/tasks。

启动重试已实现并通过正式门；新signed raw的真实IRQ恰好打断VU driver，暴露了formal HS尾段
固定SPP=1的独立缺陷。推荐并采用按硬件trap前身份恢复VU/VS，保留SoS的SPP拒绝；不能以放宽
检查容忍错误升权。按RISC-V H规范，HS SRET由hstatus.SPV和sstatus.SPP决定V及privilege，
SPVP用于保留虚拟访存身份，不能拿guest可写的vsstatus.SPP代替。具体修复和验证独立为2.7b。
参考：[RISC-V H规范](https://docs.riscv.org/reference/isa/priv/hypervisor.html)。

容量只读审计补充：walker的next_request先发I/O、consume后拒绝越界页，累计上界必须包含
各实例可能的失败读。raw-store namespace查询直接调用start_block_invocation，绕过call_block_once；
后续总量预算须覆盖两路，不能只在后者计数。尚未选定总量/字节值，也未新增预算实体。

2.7a/2.7b现已完成：有界重试及HS保存/恢复真实VU/VS身份均通过完整正式门。QEMU同次运行
观察到1次VU、1184次VS的HS入口，1186次SRET含首次入口的模式断言全过，两次真实块读完成。
旧SPP=1拒绝采样位于SoS trap（V=1），新证据已补齐物理IRQ的HS入口SPP=0；不是RV/QEMU硬件
把VU错误记录成VS。HS修复只使用原frame尾部padding中的一个word，总512 bytes不变。
七根Audit消费者、mount累计资源证明与CryptoReady仍未闭合；下一步继续2.7，不重复请求本轮授权。

单条InvocationTerminal记录采用656-byte固定LE编码，复用四份现有56-byte sealed identity投影，
完整保留publication、delegation、预算和终局字段；不存payload，也不复制Rust struct布局。
细则进入audit-record v1.1，先实现独立codec，公开AuditStream接线仍需Native下一major。
复核时保留root调用的chain digest；无parent不等于无委托链事实。InterfaceId按既有身份契约拒绝零，
opaque digest不擅自保留全零值，revocation words也不新增非零限制。2.7c现已实现，11项codec测试、
完整正式门与signed raw/QEMU两次Read回归通过；尚未把codec接入生产Drain或启动spool。

累计容量推荐进一步收束到唯一Invocation准入点，而非给每个服务叠加计数器。现有event sequence
在abort/Drain/Close后不回退，可作为保守累计计数；但它属于arena lifetime，不能直接冒充整代额度。
代际边界、spool真实预留及首次Invoke前arm必须连同现有generation owner闭合。该方案尚在资源
证明中，未安装数值额度，也未把“额度不足失败”偷换成所有受支持磁盘均能mount的保证。

预留时序核对：formal boot_runtime在PM开始执行前，已经通过reserve_and_materialize_roots
为所有根逐页取得resident slot、实际gateway backing并发布/封存布局，只有最早的
validate_production_resident_budget属于算术检查。4MiB底层extent也已由HiveBase排他claim和scrub。
因此spool可纳入Audit root真实BootWired布局并沿用原materialization owner，不必另建物理extent
owner；但不能把底层整块已占有误认为Audit的页已独占，必须同时进入语义页预算和backing receipt。
PM/MM的Start/Ready都是direct boot call，不创建Invocation。后续累计额度若在Audit激活时安装，
必须与首次可调度/用户执行同一提交边界，且未arm时统一拒绝Invoke，不能只靠CollectingReady阻止
其他根而遗漏Audit自己的首个IPC。具体arm点仍随2.7接线固定。

SYSTEM终止额度采用既有BootGenerationLedger的每根TerminationFact槽，容量MAX_BOOT_ROOTS=16，
独立于Invocation/source/spool，无需新增queue。源码核对了StartFailed、ordinary D90、PM D90与
exact replay路径；首次失败摘要不覆盖其他根事实。已发布代不复用，保留至重启；未发布attempt
清槽/替换仍需原completion/ack闭包，只保留当前最终事实而非全部attempt历史。这满足C3内核易失
终止事实的留存，单个fact不代签完整资源cleanup completion，也不能冒充canonical导出或durable
审计。根终止事实的无权限持久投影继续留在C5门；当前InvocationTerminal stream不复制其内部attachment。

下一编码接缝采用SealedCaller上的唯一ReceivedCallerIdentity投影，既有Receive与MM请求共同复用，
audit使用同一字段映射；先检查隐含的Process kind再校验canonical字段。避免第三份身份编码顺序，
不让invocation基础层反向依赖ipc_core。投影只读取准备好的Terminal快照，编码成功也不释放source；
交付权仍在后续copyout/Wait联合事务中。
2.7d现已完成，Invocation20项、kernel870、完整正式门与signed raw/QEMU两次Read回归通过。

实际页数已从认证六根raw的RootImagePlan核出：477个语义页、35个MemoryObject和3个bulk window，
MM import为14999 words/119992 bytes/30页，启动联合占用507/1024，余517页。子任务初稿将26个
bundle objects代入import公式，复核后已纠正；该参数实际是每mapping一个MemoryObject。
这个余量尚须扣除Audit全部映射与新增import，不能直接作为spool配置；Audit的spool页必须同时
进入语义页预算和import page记录，且不能在已含Audit的语义总数之外重复加页。

## 5. 有限spool采用累计准入，明确资源失败边界

采用generation级Invocation总预算，额度对应已真实预留的656-byte记录空间；每个成功create占
一条，新建retry/delegated同样计数。未Dispatched即abort仍只撤回draft，但不退款；Drain/Close
也不补额度。复用event sequence计算累计用量，不增加第二计数owner或逐条spool分配协议。
未绑定即拒绝；同代同额度重入不重置，额度变更和换代均拒绝，符合C3一代持续至重启的边界。
拒绝位于下一次Invocation的Wait/charge/queue/publication effect前；此前已完成的I/O仍有效。
生产耗尽必须使generation Unhealthy并保留原记录，D90仍使用独立ledger事实槽。

这修正了我先前容量表述过强的问题：1GiB合法geometry不表示有限spool能覆盖其任意metadata和
全部暂态组合直至成功启动。现在承诺所有已准入事实有保存空间；超预算可明确资源失败，不能
误报磁盘格式错误、丢记录、伪造整次mount回滚或把失败记成CryptoReady通过。正常mount与
unclean recovery的成功证据、C5前durable审计和完整系统目标均保留。实际machine额度尚未选定。

2.7e先落实机制；host fixture显式绑定测试预算，不改变生产默认语义。现有六根没有Audit真实
预留，因此将暂时在首次Invocation拒绝。后续七根真实materialization联合绑定后恢复正常进展，
不加六/七根兼容分支或临时无限额度。这里是明确的迁移缺口，不能将之前六根QEMU成功挪用为新代码证据。
2.7e现已完成：Invocation24项、kernel874、完整正式门/签名镜像通过；真实QEMU在MM Ready后
block首个ReserveDeviceLayout Invoke返回AuditUnavailable20，随后ReadyFailed并进入原停止路径。
这证明未绑定确实拒绝，未证明生产spool已预留或七根可启动。ReadyFailed后仍切向RNG并在下一次
Clock停止，整代调度freeze/D90回收仍属2.3/2.4，不能借本次负向证据勾选完成。

容量的一个可复核成功路径：对formatter产出的1GiB committed store（1023 segments、无business
roots、last_transaction=0），allocation leaf每页41项，25个leaf+1个internal root，共26页。
verify_mount读2个anchor、254个reserved-prefix页、26个allocation页、1023个segment header，
合计1305次Read。formatter将26个tree页放在segment0，首次boot session再写26个tree页+1个
transaction仍在该Active segment内，不激活新segment；因此Write为26+transaction1+anchor1=28，
Flush为2。加DescribeNamespace1，block调用总数1336；其中Describe不重试，其余最多4次，
上界为1+4×1335=5341。block/rng/raw-store另各有2个MM请求，正常共6、最多24次attempt。

仅这些路径正常共1342条（880352 bytes，至少215页），全部请求均到第四次才成功时最多5365条
（3519440 bytes，至少860页）。后者连加入Audit前的517页余量都容纳不了；这已是formatter输入，
不必借假设的全盘数据扫描来说明资源冲突。计算依据为raw_store的allocation布局与
RawStoreBootSessionPlan::write_set_page_count、raw-store的verify_mount/commit_generation_plan、
formatter的allocation_cursor及三个服务的MM前缀。尚未包含Entropy/RNG收集与其他失败/恢复，
不把这份局部调用数当成最终七根额度；它解释累计准入裁决为何需要明确资源失败边界。

## 6. Audit等待源随generation存在，终局与可读通知共同提交

推荐把累计准入安装移入已有InvocationAuthority门，同时创建唯一Audit WaitSource。这样没有
额度已安装但等待源分配失败的半状态；同代重入也不会消耗第二个source。测试同样占用真实source。
首次Terminal与Invocation通知一同预检提交；bounded Receive绕过单条wrapper，须单独把Audit
边加进原联合batch，整个prefix最多一条，正式容量从4+1改为4+2。

最后一条Drain采用现有consume_readiness_exact清level并保留sequence。它没有新事件，不能唤醒
一个不存在的可读条件；下一次Terminal才产生新sequence。copy前同时重验所选记录、source及
是否仍有其他Terminal，避免旧的“最后一项”判断清掉新记录的可读位。累计记录数受656倍的u64
字节计算限制，可读边又不超过记录数，因此不需要额外sequence计数器或溢出恢复协议。

Audit退出时只撤销用户能力并清理Wait注册，内部source/未交付记录保留本代至重启。这修正一个
容易误选的收尾顺序：若Audit死亡就destroy source，其余D90的Invocation terminal会反过来依赖
已失效的source，导致清理受阻。留存的是generation内部事实源，不是让死去的Audit继续执行。

公开handle需要Native6，InitialHandlePlan新增source语义需要v4；656-byte记录codec不变。
先完成内部Wait联合机制，再随typed dispatcher/七根工件一起硬切，当前v5不提前接受reserved33。

安装时序复核：当前bind是独立arena/Wait联合机制，内部source提交后只有不可失败赋值。
生产接线必须先完成真实spool及其余外层资源预检，安装之后不得再留可失败的启动步骤；若外层
需要提前携带等待源证明，就复用现有PreparedWaitSource纳入该事务，不能先安装再补abort/unbind。
初始handle沿用MemoryControl的kernel-local intent形状，source_root_index为NO_ROOT_INDEX、
resource_key为0；七根producer单独核对目标是index2的Audit。避免把消费者当成来源provider，
也不新设symbolic resource key。Drain成功返回656字节，沿用现有immediate-copy返回约定。

2.7f现已完成：真实占用一个generation WaitSource（生产静态预算100→101），单条联合事件
容量2，正式bounded Receive容量6。kernel878与完整正式门通过；新增安装失败/重入、终局与
Drain level转换、两终局同批唤醒Audit、准备后最后性和source变化拒绝的测试。冻结QEMU仍在
MM Ready后的首次Invoke返回AuditUnavailable，保持未绑定拒绝；不是公开Drain/七根成功证据。
Native6及InitialHandlePlan4的精确待实施契约见[wire设计](audit-stream-wire-design.md)。

## 7. Entropy启动预算的独立缺口

源码复核补上正常路径：Entropy取得一个MM BulkBufferWindow后，向RNG发两次FillBatch，
每次完整4096 bytes。entropy-core第一批建立PendingSeed，第二批同epoch且sequence连续才进入
CryptoReady。因此formatter 1GiB前述1342条局部正常路径再加3条，共1345条，882320 bytes，
向上取整为216页；这还不包含未来Audit自身的启动IPC，也不代替七根物化证明。

Entropy首次MM请求的call_mm_until_terminal尚未复用4-attempt helper；Ready后的首次播种与
reseed共用SeedAttempt，每个attempt有4,000,000-tick期限、最多两次source请求，但finish_attempt
会继续安排下一次，未设置总attempt上限。不能把已有2.7a的六个重试点外推为整个Entropy启动
已有4次上限。累计Invocation admission仍保证已成功创建的记录有界，且AuditUnavailable在
Entropy被归为Fatal；缺口是服务工作量/有限退出与暂态失败的容忍策略，不是允许突破全代记录额度。

下一独立收束先让Entropy的Ready前MM请求沿用既有4-attempt策略，保持request identity、原暂态
分类和未知副作用拒绝，并更新它的ReadyContract/artifact。首次CryptoReady与长期reseed/Degraded
服务行为须按既有Entropy契约分别核对，不能直接给整个服务loop加总次数限制。这项设计与实现
不混入已验证的2.7f Wait提交。

RNG允许一个virtio completion只交付1..remaining字节，因此4096-byte成功batch可含1..4096次
completion；IRQ/Device/ACK本身不是新Invocation，不把每次completion重复算成审计记录。
依据为system-services entropy.rs的入口、start_source/finish_source/finish_attempt和
call_mm_until_terminal，entropy-core ingest的PendingSeed/连续pair转换，以及validate_rng_completion。

2.7g已完成。Entropy的初始MM请求改用原retry_bootstrap_request，不新增计数器或重复分类层；
原request在closure外保留，每次使用原deadline window和原暂态分类。Entropy ReadyContract
从v1升v2并包含次数，digest变异测试确认次数变化会改变身份；其余ReadyContract保持原值。
公共重试行为测试、Entropy6项和shared236/kernel878/完整正式门通过，工件身份按原producer重生。
QEMU回归仍停在更早的首次Invoke未绑定拒绝，不能将它写成Entropy四次请求或CryptoReady运行证明。

## 8. 下一生产接线采用2048条spool，保留真实预算门

推荐并采用C3初始配置2048条/1,343,488 bytes，恰为328页；它为已核对的1345条正常路径留出
一定暂态余量，并保留前述超预算资源失败语义，不承诺全部四次重试组合成功。当前新认证镜像
再次核出477 semantic+30 import=507/1024，余517页；诊断及输出保留entropy-attempts工件目录。
Audit自己的code/rodata、startup、64KiB stack和新增import须从真实artifact计入，实际超限即
拒绝整代，不能因先选了2048便放宽pool。仅以单code页的布局下界算是872页，尚无Audit真实ELF。

Audit直接Drain到其spool，不增加第二个control buffer或MM bulk window。现有uaccess最多两页
足够656字节，但range预检仍使用control buffer的480字节上限；采用独立固定656-byte Audit Write
入口，共用原映射/current/resident检查，保留其他入口及descriptor上限。它不替代typed授权。
source/admission安装须纳入真实materialization和initial-handle的联合准备/提交，继续核对
Frozen/Published与未发布rollback顺序，不能先绑定再把外层失败当作可忽略。具体见wire设计§8。

## 9. Audit observation 在 StartCommit 启用

物化阶段只 mint 本代唯一 AuditStream，绑定真实 Audit root draft、address space、lifecycle epoch
和 spool 容量；初始表 staging 后再绑定实际 table snapshot。此时尚不能 Drain/Wait，也没有安装
累计 admission。此前的物化、初始 handle 或 PM 启动失败仍可按原 unpublished rollback 归还观察对象。

Audit StartCommit 在检查依赖已 Ready、初始表和全部发布资源后，预检唯一 WaitSource；随后在同一
不可失败尾段提交 source、累计 admission 和 Active observation，再发布 Runnable。Audit 本身没有
Endpoint/Device；其后 block/rng 必须等 Audit Ready 才能启动，因此没有普通 Invocation 抢在启用
之前。若将来允许更早的 PM IPC，必须同时修改此启动依赖证明，不能暗中提前消费未绑定额度。

这把“spool 已经真实物化”和“允许消费额度”分成两个已有启动阶段，不增加第二份队列或 manager。
Active observation 只授予该 Audit 的 exact StartFact；死亡或最终释放只撤销观察权，内部 source 和
终局记录仍留存至本代结束，供其余 D90 终结继续使用。启用后不允许换消费者、重新绑定或返还额度。
本节是本轮采用的接线决策；运行验证结果另记，不能以设计文本代替生产成功证据。

## 10. spool 恰好填满不主动终止 Audit

累计 admission 与 spool 都是2048条。第2048条成功交付后，合法记录已全部留存，不能仅因
剩余空间为零就让已Ready的Audit退出。采用停止构造Drain目标、继续既有有限Wait的处理，
不覆盖旧记录，也不新增满载公开状态。第2049次普通Invocation仍由原准入点在effect前拒绝；
容量耗尽导致generation Unhealthy的接线继续独立验证，不能用消费者主动退出代替。


## 11. 七根启动顺序与实际预算

PM启动MM后的首个阻塞点固定为Audit的StartPermit；MM Ready仍唤醒PM，PM随后StartCommit Audit。
旧block专用等待改成Audit精确等待，不将这段启动特殊路径泛化为任意root。真实签名工件已证明
Audit占352页，整代878/1024页，无需扩大resident pool。QEMU已到Audit Ready、空源Wait和6次
656-byte Drain成功；Entropy尚因独立期限不匹配失败，不能把当前结果写成七根启动完成。

## 12. 容量失败不能伪造成Audit死亡（下一切片推荐）

第2048次成功create只代表已占满额度；若没有第2049次申请，不发生新失败。第2049次申请的
真实事实是generation审计容量耗尽，Audit仍可能继续保存已准入的记录，不能为复用RootLost
枚举而主动杀Audit或伪造其TerminationFact。采用区分root failure与generation capacity failure
的first-failure事实，保留已有各根D90独立槽与首次原因不覆盖规则；不使用哨兵root index。

生产接线必须取得精确capacity/attempted sequence及当前generation证据，在同一预检/提交门
记录容量失败；不能仅凭同时代表未绑定和内部source异常的AuditUnavailable推断原因。
具体代码尚未实施，须结合2.4的Unhealthy收尾闭合；这项不会扩大spool或返还admission额度。


## 13. Entropy的MM启动请求采用source期限

实际四次拒绝来自请求期限不匹配，尚未进入MM。source window的AcquireBulkBufferWindow采用
已有1,000,000-tick source请求期限，保持4次attempt；2,500,000-tick随机服务期限继续属于
random服务调用。machine增加source期限不超过MM policy的编译断言。ReadyContract已经绑定
这两个期限、AcquireBulk operation及attempt次数，数值不变；不扩大MM policy，实际ELF身份
和profile按producer重生。运行成功仍另行取证。


## 14. Entropy source buffer授权寿命与单次调用期限分开

source buffer在Ready前取得一次，随后跨初始两批、随机服务请求和reseed复用。它的grant不能
用单次FillBatch的1,000,000 ticks：该值既不足以跨批次，也会拒绝后续合法Describe窗口。
采用与其他SYSTEM bulk window一致的有限generation ceiling（u64::MAX/2 ticks），仍由
本代revocation/D90结束授权；不滚动续期、不改变每次source/MM请求的1,000,000-tick期限。

该独立寿命纳入Entropy ReadyContract v3、grant policy revision 2，并同步machine、kernel
精确语义和packaging校验。通用MemoryControl mint算法保持。实际SourceWindow失败目前取到
WrongState(22)，digest匹配stage4；它尚不能直接证明就是grant寿命错误，仍需追踪具体请求。
寿命混用由源码独立证明，修正后继续查证其余生产接线，不能把静态修复冒充CryptoReady。

## 15. 七根共用启动授权窗口采用30秒

原10秒从共同launch seal起算，包含Frozen、PM/MM握手及后续所有根StartCommit。七根实际
QEMU中已反复出现Entropy StartCommit的AuthorityRejected(DeadlineExceeded)，随后按现有
RootStartFailed进入Unhealthy；低干扰运行又能越过该点，说明旧值已处于实际执行边界。

采用有限30秒，machine policy epoch从3推进4。窗口仍只采样一次，StartCommit与重试不能
刷新，不改为无限授权；单次StartCommit请求、MM/source调用期限、resident/spool和栈预算
保持各自约束。此值是当前C3测试machine的启动预算，不是所有硬件上的完成时限承诺。

保留v4详细断点的期限失败与低干扰运行证据。QEMU指令计时尝试未到VU入口，且不能正常
接受debug interrupt/terminate，最后终止了该测试进程；不采用该结果作为guest功能或计时证明。
后续默认计时重验30秒窗口及服务路径，2.2/2.7/2.8仍不勾选。

## 16. Entropy到RNG复用现有单Buffer调用机制

FillBatch的既定wire保持：Entropy是唯一caller，RNG是provider，零inline、一条offset和一个
RW Borrow附件，ReturnOnAnyTerminal归还custody。生产Start、Receive与Reply分别重验真实
root/endpoint、已记录的调用身份与附件、canonical状态/epoch/sequence，不增设另一套熵IPC。

SourceWindow在Ready前由MM发布；Ready后两批FillBatch及后续reseed复用同一source buffer。
当前补齐的是已定义接口的生产路由，不能把重复调用纯validator当成custody归还证据。
实际两批完成、CryptoReady与mount仍需同一冻结镜像取证。

## 17. source owner不调用provider专用DescribeLocalWindow

v5真实trap已定位SourceWindow的WrongState：MM op6成功发布4096-byte source window，
Reply与Entropy TakeResult/Close均成功；紧接着Entropy的Buffer Describe返回22并ReadyFailed。
既有DescribeLocalWindow仅观察Published状态的provider映射，不能用于CallerOwned source。

采用修正consumer：启动使用MM精确返回并已核对的owner GVA/length，终局使用已封存的
ReturnOnAnyTerminal和成功TakeResult交付证明owner mapping已恢复；删除两处owner-side Describe。
TakeResult未成功交付时立即传播错误，不读写或scrub可能仍在转移中的source页；成功交付后的
非canonical envelope或Close失败仍先清理已归还的秘密再退出。RNG及random服务的provider侧
Describe保留，不扩大公开观察API或放宽custody检查。

## 18. Entropy双目标WaitMany沿既有WaitCore接入

v6已越过SourceWindow并提交Ready，FillBatch Start成功；两个WaitSpec组成的WaitMany被formal
dispatcher返回InvalidDescriptor。采用补生产binding：同一WaitCore同时等待source Invocation终局
和本地Random Endpoint request，保持原spec index/user key/sequence与单winner语义。既有random
规范要求等待source不阻塞接收random请求，不把consumer改成轮询、串行WaitOne或忙等。

继续复用现有Invocation provenance、Endpoint provider授权和scheduler/AS提交机制；只开放当前
实际消费形状，其余输入继续拒绝，不增加第二wait队列或公开ABI。正式栈门及即时/阻塞/错误路径
仍须独立验证。v6失败后的Cancel成功，cleanup Wait新deadline超过原grant的债务保持独立记录，
不通过删除grant检查掩盖。


## 19. RNG进入既有active-provider身份分类

v7实际双目标WaitMany已经阻塞切换；RNG首次Receive返回OperationDenied7。共享provider身份
入口仍只认MM/Block，因而在RNG专属wire、caller与bulk检查之前拒绝。这是既定RNG provider
角色在外层接线的遗漏，采用补入RNG一项，不增加新身份实体或另一套Receive/Reply路径。

原有active/ready、generation、StartFact/receipt、sealed identity、healthy及MemoryControl Active
检查全部保留；MM专用wrapper仍二次限制为MM，RawStore/Entropy不随此改动开放provider协议。
验证使用现有typed请求测试与真实Receive/Reply链，不为白名单本身再抽仅供测试的helper。
容量失败、cleanup grant与整代Unhealthy收尾继续分开处理。


## 20. FillBatch附件操作预算对齐既有source grant

v8 RNG Receive已成功，provider Describe仍返回OperationDenied。实际不是另一处root白名单：
FillBatch descriptor与RNG source policy把附件operation budget压为0，而Describe以cost1核验。
MM签发source父grant及ReadyContract已采用ENTROPY_SOURCE_BULK_OPERATION_BUDGET=1。

采用让descriptor和source attachment policy使用同一既有常量1，按正常producer重生身份/profile。
不把Describe检查降为0，不开放owner-side Describe，不新增窗口观察API。预算是每次操作的
授权上限，不是逐次扣减余额；既有provider Published custody/process/address-space核验全部保留。
这是既定provider观察行为的契约对齐，成功两批和CryptoReady仍以新冻结镜像的实际运行判定。


RNG ReadyContract同时推进v3并绑定该预算，以覆盖其Describe行为；Entropy当前v3已包含同一值，
不再升版。RNG initial handle授权未改，不调整其grant policy revision；Endpoint policy与真实ELF
依常规producer进入新profile身份。另发现Random服务的附件也使用预算0，待真实Random consumer
接线单独处理，不混入本次source FillBatch修复。


## 21. 容量失败必须由实际Invocation create传播

§12下一切片采用实际create错误路径携带的内部精确capacity事实，包含generation、capacity与
attempted sequence；仅合法下一条capacity+1代表额度用尽。未绑定、source/readiness异常、零值/
溢出与并发audit slot压力继续保留自己的失败分类，不能统称为累计额度耗尽。

不能在formal入口收到通用AuditUnavailable后补查arena推断：请求可能更早就被descriptor、route
或policy拒绝，尚未抵达create。精确事实沿Invocation create → IPC prepare → formal错误分支传播，
再在同一authority gate内预检并提交ledger first failure。health first failure区分Root与AuditCapacity，
保留root termination数组；容量失败不写假的TerminationFact，也不借用PM/Audit的root index。

Active转Unhealthy需联合预检未启动StartPermit的terminal wakes并实际交付；首次原因保持不覆盖，
重放不重复transition。保留已准入Audit source/记录。当前Unhealthy并不允许普通Drain继续运行，
因此不把“保留记录”写成“失败后仍可消费”；Audit waiter随其真实D90撤销。PM整代teardown和
Unhealthy terminal入口收尾仍是独立闭环依赖，不能用first-failure类型重构冒充关闭2.4。
本节代码已接入实际create、IPC prepare和formal失败分支；28项release定向测试、kernel897/
完整正式门通过。v13正常301条Drain/CryptoReady/mount回归通过；专项压力运行另实测
generation1/capacity2048/attempted2049及同次Start返回AuditUnavailable。PM收尾和其余故障
闭包仍未齐，不能据此关闭2.4或2.7。


## 22. 终局读取授权与最后observer关闭分开收束

v9已同时证明正常两批成功/CryptoReady/mount，以及逐trap延迟导致TakeResult过期的独立失败。
进一步审查确认两个原因不同：caller Invocation grant直接复用了operation deadline；Close返回7
则是formal split Close禁止最后observer放弃尚未领取的结果，不是Close检查了过期grant。
通用composite Close已有release_result_attachments与commit_result_taken语义，可作为复用依据。

采用先单独补齐最后observer的result abandon/attachment release事务，保留Close不等于Cancel；
formal Close也应从exact当前本地slot/generation取得释放权，不再要求provider仍存活。不得只删除
unclaimed保护后遗漏reservation/ref释放，必须在同一预检/提交门完成且只释放一次。Unhealthy
入口和PM整代barrier仍按2.4闭合，不能用Close局部机制代签它们。

Invocation的operation deadline继续唯一约束Reply/terminal竞争；延迟Cancel还须先考虑已到期
terminal，不能事后改成Cancelled。独立有限cleanup grant是候选方案，但具体grace的来源与边界
仍需下一切片验证，当前不引入新profile参数、不延长调用时限，也不删TakeResult的授权检查。
本节明确下一实施次序及尚未落实的边界；正常链路通过不代表终局清理债务已关闭。


## 23. Unhealthy只增加本地Invocation Close的返回边

§22的Close释放权以当前进程exact local slot/generation为准；provider失效本身会使本代Unhealthy，
因此只移除Close内部的provider依赖仍不可达。采用在ordinary terminal-only入口额外接受canonical
Invocation Close，使用现有terminal current-root proof返回其成功/结构化错误；不复用Active-only
普通调用的返回门。Wait、Cancel、TakeResult、Audit Drain和新Invoke均不随之开放。

Close proof保留当前execution、完整StartFact与当前table snapshot；ledger的terminal事实重验仍
覆盖完整published topology、generation/role/issuer/start sequence及当前root未终止。底层同时重验
精确capability、observer数量、terminal结果与result reservation快照；最后observer按已有release
机制放弃未领取附件后消费结果，再关闭本地handle。prepare/drop不产生effect，Pending Close不取消
Invocation，非最后observer不消费结果。此边只允许当前存活root释放自己的观察权，不等于PM整代
teardown或barrier后继续运行；2.4仍需单独闭合。

本节实现与完整正式门已通过。v10真实退出注入确认：RNG死亡后，先调度的其他ordinary root
会被Unhealthy guard挡住；夹具显式终止RawStore/Audit后，PM的Unhealthy入口仍先停机。保留
该实际失败边界，不通过调度/ledger篡改跳过PM以冒充Close成功。Unhealthy Close的运行期返回
证据随2.4补齐；当前host/ELF和正常Close通过不代签整代收尾。


## 24. Cancel在operation deadline当刻按到期处理

GrantCeiling::permits允许requested time等于grant deadline；Invocation的deadline_result则在
now >= operation deadline时到期。因此现有IPC入口在精确deadline当刻就能进入prepare_cancel，
错误产生Cancelled；这不是只有扩展终局读取寿命后才会出现的假设问题。

采用在Invocation authority的prepare_cancel复用既有deadline_result：到期或epoch失配生成已有
Deadline terminal/cause，否则生成Cancelled/Cancel。IPC的split Cancel重验接受这两种由同一私有
prepare产生的cause，继续使用原request custody、joint wait preflight与不可失败terminal提交。
不新增expiry路径或token，不延长grant，不改写已经提交的terminal；晚于grant的请求仍在授权
检查处拒绝。此切片先关闭已可达的边界错误，终局读取授权寿命另行审查。


§24已完成：13项定向测试、kernel888与完整正式门通过；v11正常两批source/CryptoReady和
RawStore Ready/301条Drain回归通过。精确tick仲裁由host authority/真实IPC测试证明，未冒充
实际Cancel trap命中deadline的运行证据。


## 25. Invocation观察期限复用发起授权的上界

§22的候选grace不采用。推荐将执行期限与观察授权分开：Invocation object的operation deadline
仍取请求中的唯一deadline，Reply/expiry/Cancel终局竞争不变；Start铸造Invocation handle时，
其Wait/Cancel/TakeResult授权deadline取当时caller的exact Endpoint grant deadline。DelegatedCall
再与已核验parent Reply grant deadline取交集。两者必须在同一ClockEpoch，不能只比较ticks。
这里复用的是发起授权的既有时间上界，不是父Invocation的operation deadline，也不引入新profile
参数、now+grace、长期cleanup对象或无限授权。

该值在Start prepare中固定，经PreparedCallerInvocation贯穿ordinary/formal/bulk commit；
后续不再读取live Endpoint/provider来推导或刷新这个时间界限，不因source handle关闭或收窄
回溯改写已签发grant。现有formal调用来源/路由校验仍保留，Unhealthy TakeResult也不随之开放。
Invocation保留自己的revocation和generation约束，固定rights/budget/depth仍按既有mint规则，
不能把Endpoint interface的operation budget照搬给Invocation。Close仍不使用grant。

Endpoint grant若本身等于operation deadline，就没有额外观察余量，调用方须在既有授权内读取或
取得更长的Endpoint lease；此方案不保证任意延迟都可领取。grant permits的截止仍采用现有
inclusive边界，不改变security通用时间语义；只有operation terminal继续在now >= deadline到期。

InvocationGrantDigest已承诺完整Endpoint和delegated Reply grants，但推导规则改变仍需明确落契约。
实施时提升grant digest domain至v3，并加入effective observation deadline，保留原operation deadline
字段；同步native ABI和调度文档对“绑定同一deadline”的表述。公开wire不增加字段或操作。
先完成§24，再用真实Start/Wait/TakeResult及delegated交集、过期/撤销、source handle关闭不追溯
等行为验证。§25代码已接入共同producer，73项IPC测试和kernel889/完整正式门通过；
v12-late-take2已实测同一Invocation在SleepUntil跨operation deadline后TakeResult/Close成功，
两批/CryptoReady与RawStore Ready/301条Drain通过。Send没有观察handle，digest以operation deadline作为
确定编码值；当前formal C3仍是Own-only，不借此开放delegated生产路由。


## 26. PM Unhealthy入口不能复用早期PM-loss冒充整代收尾

只读审查确认v10停点有多层既有门：PM classifier拒绝unhealthy，current PM validator要求Active，
ordinary terminal validator又明确排除PM/MM。现有PM-loss只清理unstarted roots，随后提交PM
自身D90和ledger事实；formal deschedule也只处理当前PM，没有冻结已启动MM/ordinary roots。
因此不采用“让PM validator接受Unhealthy”的局部修补，它会一并放开普通Invoke/Wait/Yield/Clock，
且仍留下已启动root和资源。

沿用plan中已定的GenerationTeardown私有barrier：先以exact PM provenance预检终止和generation
admission关闭，在同一首写清current、保留既有Unhealthy首因，转kernel-owned continuation；
随后按既有root/resource事实有界推进D90和资源closure，不增加公开phase或持久teardown cursor。
旧PM-loss的commit位于child cleanup之后，不能直接拿来作为这个首写。首个实施机制应拆出真正
可预检/重验的barrier证明，不能伪造已完成D90的termination receipt；生产入口须与可继续推进的
continuation一起接通，单独PM-local验证只能覆盖没有started non-PM root的早期窗口。

§23的local Close只适用于barrier之前仍合法存活的ordinary current root。barrier之后禁止任何
用户Thread再次Running，剩余Invocation观察权应由D90释放；不能为了取得Entropy Close返回证据
让它越过barrier。当前负向trace记录的是PM前置缺口，后续2.4验收应证明资源闭合和不再Running，
而不是要求PM开始整代teardown后仍恢复用户态Close。本节是既定2.4边界的审查记录，尚未落代码。


## 27. Prepared bulk的delegated准入留作独立接缝债务

本轮复核初报“新observation deadline与Endpoint equality冲突”已撤回。PreparedInvokeStart旧
revalidate本就要求delegation depth0/no parent，NoBulk prepare也从入口拒绝descriptor；C3正式
入口使用已认证的Own-only policy及depth0，delegated请求在共同policy authorize阶段就被拒绝。
因此新equality正确固定当前formal Own路径的观察期限，不是§25正式回归。generic invoke_start
才是现有delegated交集的支持路径，已用真实parent Reply/child调用测试两个上界的取交集顺序。

但使用任意测试policy的bulk内部seam，可能先接受delegated Borrow描述符，再由旧revalidate
拒绝并触及commit expect。这是既有prepare/commit接受域不一致，应独立补prepare阶段的明确
拒绝或在将来真正开放formal delegated时完成parent proof重验；不混入此次观察期限修复，
也不因此添加重复authority/token或扩大C3公开调用面。


## 28. Audit Drain失败先补真实请求证据，不增加机制

复核现有顺序没有发现新漏洞：terminal prepare只固定快照，current AddressSpace的完整656-byte
write permit、编码、source重验和copyout全部成功后才consume exact slot；任何提前返回都不消费
记录或改变readiness。最后一条成功Drain只清level，不释放generation-owned source。沿用该实现，
不为验证增加新队列、状态或测试专用生产入口。

冻结v12的`audit-seven-v12-drain-reject/`已取得真实用户请求证据：Audit首次WaitOne观察到
READABLE/sequence1后，将下一次Drain目标依次改为未映射VA1和本进程RX代码页0x9a5a4bcc，
两次均返回InvalidUserBuffer/零附加字。每次失败后通过原Clock和AuditStream WaitOne重新观察，
readiness/sequence完全不变；恢复原Drain地址后Success/656 bytes，读到EventId(1,1)。随后两批
RNG Reply/Entropy TakeResult/Close、CryptoReady、RawStore Ready及301条Drain继续通过。

此证据仅覆盖copyout前的完整range/权限拒绝和随后重试。它没有触发uaccess汇编中的部分store
故障，也没有证明Audit死亡后的D90闭包；两项仍未完成。不修改页表、ledger或kernel状态来
替代正式路径证据。输入身份与trace摘要留在同目录observations.json，运行raw副本已清理。


## 29. 容量首因在原Start gate内完成，失败回复使用终局身份证明

§21采用caller-owned临时`Option<AuditCapacityFailure>`传出精确事实，各prepare入口先清空，
只有实际create在合法source下拒绝capacity+1才写入。保留公开KernelStatus，通用调用不扩散新
错误枚举；这个临时值不成为arena中的持久authority或重试游标。ledger首因改为Root/AuditCapacity
判别类型，root termination数组只保存真实D90事实，后续root死亡不能覆盖容量首因。

失败Start没有已创建Invocation，原同trap scratch可用于容量事务。预检current root、实际audit
admission、ledger generation/policy generation与未启动StartPermit Terminal批次，再预检scheduler
future wakes；首写前重验全部事实，提交ledger与wait后实际交付wake。WaitCore的既有批次已包含
完整source before/after和waiter结果，直接作结构相等重验，不另存一份source snapshot。

提交后generation已经Unhealthy，Active普通回复校验不能再用于这一条返回。采用已有ordinary
terminal current-root证明，完成本次AuditUnavailable回复；与local Close复用同一终局回复helper。
不放开下一次普通Invoke/Wait/Drain，也不借此开放PM Unhealthy入口。PM整代barrier、continuation
及D90资源闭包仍按§26独立实现。

首因类型增大使MM首次Ready的局部健康/唤醒结果多占32 bytes，首轮真实ELF栈门因此拒绝。
该结果改用既有同trap暂存区，Retry和成功观察后释放占用；容量、对齐和无Drop都有静态检查。
第二轮正式门MM首次Ready为24,208 bytes，全部runtime根保留原24KiB预算，未新增持久buffer。

`audit-seven-v13-capacity-proof/`进一步取得真实容量失败：截获Block第一笔原生MM Start，
允许其自然返回后，循环真实Cancel、Close、Yield、Clock和同请求的新deadline重试。Yield使
MM/Audit实际处理队列，没有把并发capsule压力当作累计耗尽。2,046轮Cancel/Close和2,046条
Drain之后，精确容量helper读到`[generation1,capacity2048,attempted2049]`，同一原生Start在
0xa76a53ea返回`[20,0,0,0]`，即提交首因及wake之后的AuditUnavailable回复。其他root也消耗
累计准入，因此循环次数不等于总量；验收以真实helper事实和该次返回为准。

observer只改用户请求寄存器，未改kernel、ledger、PTE或返回值；事实布局由冻结ELF反汇编与
kernel SHA固定。专项运行在这个返回处停止，Block尚未Ready，不能说该压力运行完成mount/
CryptoReady或PM teardown；正常启动成功由同镜像的独立source-proof证明。


## 30. 用户裁决：扩大内核栈，停止围绕旧单帧阈值做优化

用户明确指出“内核栈可以大一点的，没必要一直这么优化单帧”。据此把formal M1每Thread和
既有kernel idle stack从32KiB提高到128KiB，runtime调用深度与live-token预算112KiB，另留
16KiB给trap/uaccess及handler根以外的入口开销。D126 bootstrap input仍为64KiB，HS仍为
128KiB；三者各自取证，不互借预算，也不把host测试线程栈当成kernel栈。

选择128KiB是为了容纳当前有界PM清理并留出正常工程余量。冻结v13的真实ELF中
`terminate_boot_pm_inner`单帧为60,448 bytes，说明32KiB不足，也说明仅升到64KiB不够稳妥；
最终是否足够由完整调用链门决定。既有32个Thread槽加1个idle栈，声明存储增加
33 × 96KiB = 3,244,032 bytes，计入kernel image BSS/backing；不占用用户resident arena的
1024页额度。签名镜像与QEMU仍须重新验证实际装载、共享supervisor映射和可运行性。

保留现有事务/跨栈scratch，避免本次夹带大面积重写。后续简单编码优先普通局部值和直接
调用；只有实际资源预算或线性事务生命周期需要，才做原位输出或专用scratch。此前各节的
“不得扩大32KiB/24KiB门”及历史单帧优化要求由本节裁决取代，历史测试数字仍保持原意。
PM ProcessExit和fatal两条现有路径加入正式ELF根，不能继续用37条其它根通过来代签它们。

容量放宽不证明PM whole-generation teardown已完成。旧PM-loss仍只完成未启动child清理与
PM D90；已启动root的终止、调度准入关闭和IPC/D130/completion仍需2.4独立闭合。此前讨论的
“PM保留pin、先D90再清child”不因单帧超限而直接落实现；先在新预算下选择最简单的有界
事务边界，避免为了栈限制新增ExitPending coordinator分支。

## 31. PM整代收尾的代码接缝记录（尚未实现）

本轮只读核对有三处确定缺口，留在2.4处理，不混入栈容量变更：

- 旧PM commit要求所有owned permit已经Consumed/Aborted，ledger PM commit也要求每个
  unstarted child已有真实StartFailed。PM表中的Occupied coordinator pin本身不是未发布
  staging；若将来选择PM先D90的边界，必须拆PM-only ledger commit，并用exact同代PM
  termination授权child cleanup。当前`prepare_boot_start_failure`只接受Live coordinator，
  不能仅改formal classifier就认为continuation可用。
- child final release会`recycle_permits_of(child)`。必须先通过typed Close移除PM表中的
  exact terminal StartPermit观察，再让该child完成并回收permit；PM final release排在这些
  pin和观察权处理之后。不可用悬空permit或伪造completion证明整代关闭。
- MM已Start但未Ready时，ledger MM-loss要求已提交MemoryControl fact，控制authority的
  revoke又只接受Active；两者都拒绝Armed handoff/Prepared MemoryControl。已Ready MM的
  旧special D90也未联合fault freeze与Endpoint Closing。应复用ordinary D90的机械部分，
  保留MM专用准入；Pending Invocation与provider drain另逐份闭合。Armed/Prepared普通release
  会立即归还槽位，不能先close再等资源closure；Committed handoff release无效，Revoking
  MemoryControl尚无最终退役接口，必须以真实pager/layout/device等closure作为前置。

上述是源码证据，不是故障路径已运行的结论。2.4及整个C3仍未完成。


§30验证结果：v14的39条runtime ROOT全部通过，PM ProcessExit完整调用链81,952 bytes、
fatal82,896 bytes，均低于114,688-byte门；完整897项kernel/host/cross/ELF/debt/signed raw
通过。kernel RW segment memsz从0x5a4000增至0x8bc000，差值正好3,244,032 bytes；
正常QEMU两批RNG成功Reply、Entropy各48-byte TakeResult及Close、CryptoReady、RawStore
Ready和301条Drain通过。冻结输入与源证据在`audit-seven-v14/`及`audit-seven-v14-source-proof/`，
用户resident仍878/1024页。此次没有新增scratch或改写PM生命周期，2.4仍未完成。

追加v14早期PM退出证据：PM Ready真实返回成功后，仅将用户寄存器改为同一ecall处的
ProcessExitDeclare(status7/reason9)。实际进入PM退出handler，完成旧PM D90尾段，抵达
`formal_kernel_idle_entry`入口时current_context和sscratch均为零。证明扩大栈后这条
81,952-byte调用链可执行；此时尚无non-PM StartCommit，observer在idle汇编执行前停止，
不代签D130 final release或整代teardown。证据保留于`audit-seven-v14-pm-early-exit/`。


## 32. 新栈预算下沿用PM清理契约，首事务与续段分工

采用最直接的有界首事务：把旧PM-loss拆成prepare/commit，完整预检未Start child的typed
rollback与PM D90，再与formal wait/scheduler/AS证明组成一次首写前切栈的联合gate。
commit仍按未启动child清理→PM真实D90→ledger/readiness→AS/current清除的顺序，之后进入
kernel continuation处理started roots和逐份资源。这样保留Live PM先处理Prepared child的
既有pin契约，不为降低单帧开辟ExitPending coordinator或长期PM退出请求状态。

这澄清§26中“不能直接复用旧PM-loss作为首写”的实施边界：旧核心可以复用，但必须先有
独立prepare/commit与跨栈gate，且PM终止以后确实还有kernel progress；直接调旧终止helper
再永久idle仍不成立。barrier是整个不可失败gate的线性化边界，第一条写入与barrier完成之间
禁止用户调度、外部重入和普通错误返回。PM termination一定来自已经完成的D90。

用户调度的read-only admission复用完整published health，再检查canonical PM termination。
Active可运行；仅由其他root或AuditCapacity导致的Unhealthy仍可让合法current root走终局
请求；PM真实termination提交后，idle恢复、ordinary终局后继选择和终局current准入全部拒绝。
这条用户准入与kernel查询started-root provenance分开，避免barrier也把后续D90拒之门外。
不增加persistent admission bool、BootGenerationPhase或游标。

本节确定实现方向，出口仍为2.4全部资源闭包。准备事务与准入检查是前置机制，不能单独
放开PM Unhealthy普通调用，也不能把仅有host机制写成formal continuation已可运行。

本轮已落地前置机制：`PreparedBootPmD90`持有完整child/PM/ledger计划，调用方提供输出存储，
成功prepare才发布Fresh/Replay判别；commit只消费一次并转Consumed，getter不再读取已移动槽位。
现有PM退出及ReadyFailed wrapper复用相同prepare/commit，未新增全局scratch或长期退出状态。
实际PM-loss fixture验证prepare无可见副作用、commit真实D90与child清理、consumed getter和exact replay；
另4项准入测试覆盖Active、非PM Root/AuditCapacity失败、PM终止后仍有Live child、损坏published facts。
formal terminal-current、ordinary successor和resumable idle已接入PM终止准入检查；未放开Unhealthy PM。

完整formal22门通过：900项常规kernel+1项真实signed raw语义；39条runtime ROOT均在112KiB内，
PM退出80,624、fatal81,568 bytes，SoS bootstrap59,712、HS122,896 bytes。冻结输入为
`target/c3-test-generation-20260907/audit-seven-v15/`；kernel SHA256
`b4aab3f4ffcc77f2fb5cc44020cfd2a4bf58b871b86b8540e32489693abacf17`，signed raw
`c4cf84440481dd555a0a271f7505ff9fefd9cf8ad14e3fa31dcbb8ec5ea7a834`，provisioned raw
`f53ca3b6588530e2f790bfea2eb81e5245ebf26291aeb8ad58927c4e63a4df53`。
resident预算仍为829 semantic+49 import=878/1024，无新增驻留scratch。

冻结v15正常QEMU回归：ordinary Ready集合{2,3,4,5,6}、两批RNG Reply、两次48-byte
Entropy Take及Close，CryptoReady在第6条Drain后，RawStore Ready在第301条Drain后。
独立早期PM退出在自然Ready成功后只替换用户请求寄存器并重放同一ecall，实际进入PM handler，
到`formal_kernel_idle_entry`入口观察current_context=0、sscratch=0。此时未Start non-PM root；
断点在idle汇编执行前，不能代签D130 final release、跨栈首写或started-root整代回收。
证据目录分别为`audit-seven-v15-source-proof/`和`audit-seven-v15-pm-early-exit/`，含输入与日志SHA。


## 33. Ready MM补齐联合D90，未Ready MM保持独立闭包

审计确认旧`terminate_boot_mm`只做MemoryControl revoke与lifecycle/wait freeze，既没有fault
冻结也没有Endpoint Closing。这轮复用经过ledger选择的非PM D90核心，把control撤销、fault/
lifecycle冻结、provider Closing、wait batch与ledger termination联成一条首写后不可失败的尾段。
ordinary selector仍拒绝MM；只共用已获得正确root计划后的机械事务，不放宽公共准入。

Ready MM从ledger读取真实联合Ready保存的完整MemoryControl事实，绑定D90 snapshot中唯一
control attachment。Fresh只接受对应Active，replay只接受完整事实相同的Revoking；不再以
“phase是Revoking”代替身份校验。预检与commit间若WaitCore或任一authority漂移，必须在control
首写以前拒绝。调用方可直接在扩大后的栈上持有计划，不增全局scratch或持久phase。

未Ready MM另做：ledger目前有三处明确拒绝（MM loss selector、shared MM Ready门、retained
MM consistency）。后续需独立Started-not-Ready选择，绑定真实Armed handoff和Prepared control；
不能调用activation制造ActiveMemoryControlFact，也不能在D90后就把Prepared/Armed释放为Vacant。
D90只冻结并保留attachment snapshot，typed release仍须等待pager/layout/device/fault/IPC等闭包。
本轮不代签这条路径、MM formal trap跨栈尾段或2.4整代回收。

复核还修正ordinary `terminate_boot_root`的replay快路：普通root身份校验现位于任何replay
返回之前，已D90的MM也不能通过普通wrapper跳过专用control校验。host新增真实MM layout
provider fixture，区别MM自己的provider与其持有的PM client，验证只关闭前者；WaitCore漂移
时control保持Active且其余authority不变，成功后fault Frozen、provider Closing、control Revoking，
精确重放不重复推进Endpoint epoch。另2项control单测覆盖完整事实与Fresh/Replay相位组合。
共用D90机制遗留的19KiB单token/24KiB集合局部门已移除或统一到现有112KiB门限；完整调用图
门继续独立生效，不为这次联合事务增加scratch。

首次formal23栈门拒绝本轮候选：通用退出分派使两个PM ROOT也计入MM分支，保守调用深度为
198,304/199,248 bytes。ELF显示MM wrapper单帧116,608 bytes，lifecycle按值计划又分别占
22,448与39,728 bytes。修正方向是显式保留MM prepare/commit的阶段边界，并让现有BootRoot
lifecycle预检复用已有direct-output实现，保持exact root/thread/replay校验。不是把失败的门改成
通过，也不为此新增存储池；后续证据只认修正后完整门与新冻结镜像。

最小复用后的formal24保守深度仍为181,408/182,352 bytes，未通过旧112KiB门。遵循用户优先
扩大栈、停止持续压单帧的裁决，最终采用256KiB Thread/idle stack、240KiB调用深度/live-token门
和原16KiB入口余量。保留上述两处简单复用，不继续引入MM专用原位事务或scratch。相对128KiB
配置，32个Thread槽加1个idle栈增加4,325,376 bytes常驻BSS；D126 bootstrap64KiB与HS128KiB不变。
现有启动槽16MiB，扩大栈后的signed bundle余量须以正式镜像回读核实；容量余量作为单独资源债务
记录，不在本轮扩大机器启动槽或重做raw-store布局。完整门中的精确ELF anchor已同步新预算。

最终formal25完整门通过：902项常规kernel+1项真实signed raw语义，39条runtime ROOT均在
240KiB门内，两个PM入口保守包含MM分支后分别181,408/182,352 bytes；SoS bootstrap59,712、
HS122,896 bytes。kernel RW memsz由0x8bc000变为0xcdc000，差值正好4,325,376 bytes。
冻结`audit-seven-v16/`：kernel SHA256
`bcb9fbb1f4ea1015f7a3093e5b5f39e2044758fc8b2e3e119e458b7a0217c62d`，signed raw
`0b7df3b908edf42daa98ab324c26a59454c5fd995303b3361b5630ce415517f5`，provisioned raw
`f9c97488bea357bd977fcb81b38584f07b3cfe45178245d691d6440d09889fff`。
真实slot header回读：16,777,216-byte槽、bundle offset4,096、bundle16,412,032，剩余361,088 bytes。
resident仍为829 semantic+49 import=878/1024，kernel栈使用独立backing。启动槽余量已很小；
后续单独核查kernel artifact对BSS的零填充编码与槽容量，不把这项资源改动混入MM生命周期事务。

冻结v16的正常QEMU与早期PM退出回归通过，正证据仅在`audit-seven-v16-source-proof2/`及
`audit-seven-v16-pm-early-exit2/`。前者Ready集合{2,3,4,5,6}、两批RNG Reply、两次48-byte
Entropy Take与Close、CryptoReady和RawStore Ready/301条Drain；后者在自然PM Ready成功后
只注入用户ProcessExit请求，实际到达idle入口且current_context/sscratch均为零。仍不代签MM
formal D90入口、跨栈首写、D130 final release或整代回收。无后缀2的两个尝试因旧observer断言
在QEMU启动前失败，已标记无效并清理其run.raw；新脚本绑定v16 kernel SHA并按反汇编确认
Drain返回槽偏移0x30/0x38/0x40，未写kernel、PTE、ledger或伪造返回值。


## 34. 未 Ready MM 的 D90 保留 Armed / Prepared 图

用户允许未裁决部分按推荐推进，本轮选择不增加 MemoryControl 相位。未 Ready MM 的 control
本来就是 Prepared，不能接受运行期操作；handoff 是 Armed。D90 冻结执行与 provider 后继续保留
两者，后续 typed reclaim 取得 pager/layout/device/fault/IPC 闭包凭据后再释放。这里不调用
activation，不制造 ActiveMemoryControlFact，也不提前 abort / release 成 Vacant。

ledger 分开 ordinary、Ready MM 和 Started-not-Ready MM 三种私有选择。未 Ready 分支只接受
canonical MM 已 Start、未 Ready、Ready handoff/control 事实及摘要全空，退出原因不能冒充
StartFailed 或 InitializationFailed。完整 StartFact 来自 retained ConsumedPermit/LaunchAuthority，
与实际 Armed handoff 的 start/table/registry 身份核对，再绑定 Prepared control 的 root、generation、
process、epoch、address space 和封存 profile。MM wrapper 按实际 handoff 相位选择分支，每条分支
再核对 ledger，禁止靠捕获 Ready 预检错误降级到另一条路径。

commit 在首写前重验同一组 authority；Prepared control 与 Armed handoff 全程不变，共用已有
fault/lifecycle freeze、provider Closing、wait batch、ledger termination 尾段。Ready MM 也补上
实际 Committed handoff 与 ledger retained Ready fact 的核对。用户恢复准入继续受 PM termination
约束；内核 D90 使用保留身份，因此 PM 先死不会封死 MM 收尾，MM 先死也不能阻止后续 PM D90。

真实 materializer fixture 覆盖两种先后顺序、首因保持、精确重放、错 handoff authority 的 commit
零效果拒绝以及 Ready/ordinary selector 拒绝。MemoryControl 和 ledger 的独立单测只作为各自
机制证据。formal MM trap、跨栈首写、D130 final release 与整代资源回收仍留给后续切片；本轮不代签。

旧 MM StartFailed→PM D90 fixture 暴露其手工 ledger 缺 published 一致事实；补齐真实 lease adoption、
source receipt、exact PM handoff 和 Ready digest，保留完整 PM health 门。该 fixture 仍是机制测试，
不冒充 materializer 的生产发布证明。907 项 kernel host 回归通过，OpenSpec strict 校验通过。

formal26 完整门通过：907 项常规 kernel + 1 项真实 signed raw 语义；39 条 runtime ROOT 全部
低于 245,760 bytes，PM ProcessExit / fatal 保守含 MM 分支分别 184,240 / 185,184 bytes。
SoS bootstrap 59,712 / 65,536，HS 122,896 / 131,072。继续使用 256 / 240 / 16 KiB，
没有为本轮追加 scratch、池或单帧门。冻结 `audit-seven-v17/`：kernel SHA256
`f474de5290ec9ec68de1ca593003b4d6a2a2328e210c7174663f9cb578ae29e7`，signed raw
`ce95a39dc56b0901f8b70a8d4e2bf19db934ea307bc847654d708fbd7a3df234`，provisioned raw
`e2d41fcaa72f6423905f0fe702e56affd14955f6536ef8a605fe06f3432be643`。
slot 回读 bundle 16,416,128 bytes、offset 4,096、剩余 356,992 bytes；resident 仍 878 / 1024 页。

冻结 v17 两项 QEMU 回归通过：`audit-seven-v17-source-proof/` 观察普通 Ready 集合 {2,3,4,5,6}，
两批 RNG Reply、两次 48-byte Entropy Take 与 Close，CryptoReady 在第 6 条 Drain 后，RawStore
Ready 在第 301 条 Drain 后。`audit-seven-v17-pm-early-exit/` 自然 PM Ready 成功后只替换用户
ProcessExit 请求寄存器并重放 ecall，实际进入 PM handler，到 idle 入口时 current_context / sscratch
均为零；断点仍在 idle 汇编执行前。所有输入、observer、trace 的 SHA 随 observations.json 保留。
Drain 观察点重新核对冻结 ELF：成功分支 0xa91e4，结果槽仍是 sp+0x30/0x38/0x40；没有沿用旧
地址或写 kernel/PTE/ledger。上述回归不代签未 Ready MM 正式 trap 或整代回收，后续从该缺口继续。


## 35. PM 首写前切栈，事务使用已保留的源栈

继续按用户扩大栈、减少单帧优化的方向推进。PM ProcessExit / synchronous fatal / ReadyFailed
共用一次预检：完整 child + PM D90 计划、current publication 和 AS switch 均在源线程栈上准备。
汇编只接收这份短命计划的指针，保持中断关闭，切到现有 idle 栈后才调用不可失败 commit。
计划始终位于 supervisor 独占的 per-Thread kernel stack，D90 不释放该 backing；同一不返回、
不可重入的 mutation gate 消费完计划并擦除源槽后，才清除 current / 进入已有 idle 尾段。

不新建常驻 scratch 或保存退出请求的长期状态。指针准入要求完整计划落在 exact current 的
kernel stack 范围内，拒绝空指针、未对齐、部分越界和算术溢出。两个栈域分别进入真实 ELF
call-depth 门；不能因为汇编切栈就漏计 source 上的预检父帧或 idle 上的 commit 调用链。

本切片保持现有 PM 准入范围和 WaitCore 全局 registration=0 门；因此返回 wake batch 必须为空。
这条门留到整代 continuation 能消费准确 wake / freeze publication 时再替换，不在首写切栈
改动中静默丢弃唤醒。PM Unhealthy classifier、MM formal terminal 与整代 typed release 不据此开放。

MM 正式入口的前置审计：ordinary terminal current validator 明确排除 PM/MM；publication 和 AS
选择本身可以处理 MM 退出并选择 PM，但 PM 后续 trap 会被 Active-only classifier 拒绝。因此
不能只让 MM 调用普通 continuation。后续需 route-specific exact-current 准入、MM control proof
的跨栈消费，以及绑定真实 MM termination / retained Armed+Prepared 或 Committed+Revoking 图
的 PM terminal-only 准入；随后接实际内核整代收尾。此债务保持独立，不扩大当前切片。

PM ReadyFailed 的原 materializer 收尾也保留：只读检查既有 PmStarted/PmReadyFailurePending，
真实 D90 成功后再清 initial handle journal、转 PmReadyFailurePending；没有绕过旧资源归属。
908 项 kernel host 测试通过。formal27 拒绝新汇编结束标记的 4-byte 对齐；在 function size
之后对齐 end marker，执行指令不变，再跑完整 formal28，旧失败日志保留。

formal28 完整门通过并冻结为 v18，尚未运行 QEMU。复核发现 ReadyFailed 也需要作为独立
source ROOT 计入调用父帧，因此将原有该函数固定为 ELF symbol 并加入 ROOT；最终以覆盖三个
PM 入口的 formal29 / v19 为准。此补充只扩大验证覆盖，不改变预算或退出语义。

最终 formal29 完整 host/cross/ELF/debt/signed raw 门通过：908 项常规 kernel + 1 项实际 signed
raw 语义，42 条 runtime ROOT。PM ProcessExit / fatal / ReadyFailed 的 source 调用深度分别
76,672 / 76,704 / 76,736 bytes；共同 source gate 76,624，idle continuation 32,016。
256 / 240 / 16 KiB 保持，SoS bootstrap 59,712、HS 122,896 也保持原门。未新增常驻 scratch。
冻结 `audit-seven-v19/`，kernel SHA256
`654abb6d6a5de91f0d5802958cf0663453d88d140f425c68b81c89e36df04f77`，signed raw
`b26d5dee725fdb644665c68e24af16ec27c11f841a25d28ce45911206b7e1189`，provisioned raw
`7a31f674279089304c761e0c6a3c5deca54081502f6d67fae1c7c3ae52223ee2`。
slot bundle 16,391,552 bytes、offset 4,096、余量 381,568；resident 仍 878 / 1024 页。

v19 的三个早期 PM QEMU 独立场景全部通过：

- `pm-cross-stack`：自然 Ready 成功后，只替换用户 ProcessExit 请求寄存器并重放同一 ecall。
- `pm-ready-failed`：在自然 Ready 用户 ecall 前，只把用户寄存器请求换成 ReadyFailed；尚未 Ready。
- `pm-fault`：自然 Ready 成功后，只将用户 PC 改为未映射 0x1000，真实硬件产生 instruction
  page fault，scause=12、sepc/stval=0x1000，再进入 canonical PM fault 路径。

三者均观察 source kernel stack top=0x4ebc8d10，短命计划仍在该栈内；进入 idle Rust continuation
的 SP=0x4eb79000，且原 current 尚未清除。真实 commit 后到 kernel idle 入口 SP=0x4eb78b80，
current_context=0、sscratch=0，源计划首字回读为零。完整擦除范围由相同计划类型与 volatile loop
固定；本次 QEMU 不把首字回读说成全槽逐字节读回。输入、observer、trace SHA 与观察值分别保存在
`audit-seven-v19-pm-cross-stack/`、`audit-seven-v19-pm-ready-failed/`、`audit-seven-v19-pm-fault/`
的 observations.json。断点均在最终 idle 汇编执行前；仍不代签 D130 release 或整代收尾。

正常启动 `audit-seven-v19-source-proof/` 也通过：普通 Ready 集合 {2,3,4,5,6}、两批成功 RNG
Reply、CryptoReady，最终 302 条 Drain。本次第一次 RNG 的 Buffer Describe 与 Reply 各观察到
一次 DeadlineExceeded(8)，随后两批 Reply 成功；RawStore Ready 在 Drain=299，CryptoReady 在302。
共观察三次 48-byte TakeResult envelope 与三次 Close 成功；不把 envelope 长度等同于其内部应用
终局成功。保留真实时序，不强行复写成之前的301条。Drain成功分支重新核对冻结ELF为0xa6b8c，
结果槽仍为sp+0x30/0x38/0x40。该时序差异不混入PM跨栈改动。


## 36. PM D90 补齐 provider Closing 与联合 Wait 事务

本轮按已授权方向继续。栈仍是256KiB Thread/idle、240KiB调用深度、16KiB余量；不为这次
联合事务增加常驻scratch或拆小单帧。

**Target invariant**：PM死亡也必须关闭它实际提供的Endpoint。Fresh用lifecycle已有的sticky
IPC obligation核对provider集合；replay同时核对真实TerminationFact、frozen Thread/Wait/fault、
Endpoint Closing和旧WaitSource已销毁。Closing保留FIFO与内核引用，不能代替IPC closure。
未启动permit Terminal与PM provider DestroySource必须进入同一个canonical batch，按PM冻结后的
Wait状态预检；先按ledger root顺序发布Terminal，再按Endpoint slot顺序DestroySource。
同一Wait只完成一次，PM自己的Wait冻结为ProcessExiting，不进入返回的wake集合。

**本轮取舍**：在首写前固定全部child cleanup、PM freeze、provider和Wait计划。同一个mutation
gate内，先提交PM Endpoint的Closing metadata，再执行child cleanup/StartFailed、PM freeze/D90、
联合Wait batch和ledger termination。原因是未启动MM的BootStaged表可以持有PM客户端引用；
清理该表会正常减引用，不能在其后用清理前的Closing snapshot回写旧引用数。Closing保留内核引用，
child abort只按预检对象逆序release，不再要求Endpoint可路由，因而这个顺序能复用现有引用机制。
WaitSource直到PM冻结后才销毁；没有新增持久状态、引用变化投影或公开ABI。

**Current implementation evidence**：kernel常规测试910项全部通过。原三根启动夹具已经发布PM
provider并给MM保留client引用；本次直接用这条真实对象链验证PM自身Wait冻结、外部双源Wait
只完成一次、endpoint-only Wait收到ProviderDead、独立Closing在child cleanup前拒绝。原
ReadyFailed测试同时覆盖未启动MM清理导致PM client引用归还，以及精确replay不重复推进epoch。

formal30完整host/cross/ELF/debt/signed raw门通过，kernel共911项（910常规+1签名raw）。42个
runtime ROOT，PM ProcessExit 120,768、fatal120,800、ReadyFailed120,832 bytes；共用source
preflight120,720、idle continuation41,856 bytes，全部在245,760预算内。SoS bootstrap59,712、
HS122,896保持原门。没有因单帧增大继续拆分函数。

冻结`audit-seven-v20/`，kernel SHA256
`2f8dc08c008fd100cbd4e057ff3ea5acb7ab66314da673aacdea2a05c60f2ba4`，signed raw
`4ef4f206e441994bfe1add21491428e8d78a916c5723a9bd7998d5ba5c2c61f4`，provisioned raw
`aa2aaba27f8e5a05db64250feef14ea4863d342dbdb0819f49ed617f271c57fe`。
slot bundle16,391,552 bytes、offset4,096、余量381,568；resident仍878/1024页。

v20四个QEMU场景均通过，输入、observer、trace SHA与观察值在对应目录的observations.json：

- `pm-cross-stack`：自然Ready后只替换用户ProcessExit请求，源计划0x4ebbcf40。
- `pm-ready-failed`：自然Ready请求前只替换用户请求为ReadyFailed，源计划0x4ebbcf00；未提交Ready。
- `pm-fault`：自然Ready后将用户PC设为未映射0x1000，真实scause12、sepc/stval0x1000，
  源计划0x4ebbcf20。

三者source top均0x4ebc8d10；首个D90副作用前已经到idle Rust入口SP0x4eb79000，仍保留旧current。
随后到最终idle入口SP0x4eb78b80，current/sscratch均零，源计划首字回读为零。全部源槽的擦除
仍由volatile loop保证，本次观察只逐例读回首字；断点停在最终idle汇编执行前。

`source-proof`正常启动回归到ordinary Ready集合{2,3,4,5,6}、RawStore Ready（Drain299）、两批
RNG成功Reply与CryptoReady（Drain302）。仍有一次自然发生的早期BufferDescribe/Reply
DeadlineExceeded(8)，随后完成三个48-byte TakeResult envelope与三个Close；没有把envelope长度
当作应用终局成功。Drain结果槽由冻结ELF重新核对为sp+0x30/0x38/0x40，成功分支0xa6e58。
此处只证明正常启动与早期PM终止路径，正式PM provider waiter/整代退出由后续切片闭合。

**Migration debt**：formal PM的registration-zero门继续保留；返回的wake仍需要后续内核整代推进
消费。Unhealthy PM入口、MM正式终止路由以及IPC/bulk/fault/D130/completion整代闭包尚未完成。
本切片不勾选2.4，不把端点Closing当作资源回收完成。


## 37. PM barrier 后由内核逐根完成 D90

本轮继续使用 256 KiB Thread/idle 栈、240 KiB 调用深度预算和 16 KiB 余量。新增路径最深
209,696 bytes，直接返回短命 prepared 值即可，不再为了单帧拆分对象或增加常驻 scratch。

**本轮裁决**：PM 已有精确 TerminationFact，且 current、硬件/VM 执行归属全部清除以后，
由 kernel idle 入口继续处理其余 started root。选择器先校验完整 published health，拒绝
Active、PM 尚存活或仅有 StartFailed 的状态；普通根按 blueprint index 选择，MM 最后。
下一根直接由 started mask 与已保留的 TerminationFact 决定，不增加进度游标。

这些根并未自行请求退出，因此使用 `Killed / Kernel / ProcessExiting` 和已有
`FORMAL_EXIT_OPERATION`，不伪造硬件 fault。整代已有 first failure 保持不变。
MM 的 Armed handoff 走 pre-Ready D90，Committed handoff 走 Ready MM revoke/D90；其它
phase 拒绝，不能在 Ready 路径失败后退回 pre-Ready。

**事务边界**：每根先准备 lifecycle/provider/Wait/ledger 以及 scheduler future-wake 计划，
同一个禁中断 mutation gate 内提交真实 D90，再消费 exact wake batch。Ready 投影只保存
终局回复、清除 Wait 身份，方便下一根正确冻结；整条路径不选择 successor，也不恢复用户执行。
PM 自己同样预检并消费 provider/permit 联合 batch 的 future wakes，因此删除旧的全局
registration-zero 门。PM 自身 Wait 已在 after-freeze 投影中排除。

原 terminal idle 汇编每次调用 Rust 前重置到既有 idle stack top。一次返回 true 对应一根
此前未终止的 root；返回 false 表示 started root 的第一轮 D90 已完成，进入原 WFI 循环。
这里的重复预检属于下一根独立事务，发生在上一根 commit/AS/current 尾段完全结束以后，
没有向 PM 的不可失败尾段插入新的可失败操作。

**验证**：912 项 kernel 常规测试通过，formal31 完整 host/cross/ELF/debt/signed raw 门通过，
另 1 项实际签名 raw 语义测试通过。43 个 runtime ROOT，PM ProcessExit / fatal / ReadyFailed
深度 124,480 / 124,512 / 124,544 bytes，source preflight 124,432，PM idle continuation 41,856；
新 kernel progress 为 209,696。SoS bootstrap 59,712、HS 122,896 仍满足原门。

冻结 `audit-seven-v21/`，kernel SHA256
`612b6daf261964de0e23e5c7a5ff02154feb270f41629c9584d8a76980101296`，signed raw
`3a9d517613bf0439aa8f2d6ccd1ffa198e54118bd9e6cad316535116b5bfde81`，provisioned raw
`34069c7a78296f6e8e168ca0d2b39ff77941af68e7b3f7fcbabc847ab0205318`。
slot bundle 16,407,936 bytes、offset 4,096、余量 365,184；resident 保持 878/1024 页。

**尚未完成**：这一步只处理全体 started root 的 D90/Endpoint Closing 与 MM 控制撤销。
IPC/bulk/fault/D130/completion 的 typed 回收、PM 最后释放、Unhealthy PM 入口及 MM 用户终止
路由继续拆分处理。没有将 WFI 或 Endpoint Closing 当成整代资源闭包，2.4 保持未完成。


v21 实机验证暴露了准入错误：七根 Ready 后注入 PM ProcessExit，PM D90/current 清除均已完成，
但首次 kernel progress 进入 fail-stop；早期 PM ReadyFailed 同样复现。原因是这里误用了首次
启动门 `execution_closed()`，它同时要求 active_harts 和 resident_harts 为零。正常切出
AddressSpace 只清 active_harts，必须保留 resident_harts 供后续 shootdown 使用。

修正为独立的只读 `execution_inactive()`：publication 没有 current/hart execution，VM 全部
active_harts 为零即可开始 D90。原 Gate-1 门不变，也不清除驻留记录或提前确认 translation
closure。现有 VM 的实际 switch/切出/回收测试补断言，验证 inactive 与 retained translation
可以同时成立。912 项 host 再次通过。v21 工件和失败 trace 保留，不把其绿色 ELF 门写成 QEMU
成功；最终运行证据以后续修正版为准。


修正版 formal33 完整门通过（formal32 仅在新增谓词的格式检查处拒绝，未产出 signed raw）。
912 常规 + 1 signed raw 内核测试、43 个 ROOT 和上述栈深度均保持。最终冻结 `audit-seven-v22/`：
kernel SHA256 `355bc471670d2d50de6e643b36e3a7d1922e7436ee70123ddd5e457406aff0f8`，
signed raw `4fee5257b72365964a5b93bcf6de057b0b062f607951d9a5647858309ad33b86`，
provisioned raw `2080bb99ae0870f0f7bd521c42c9843e0e1921755e49be5dc147b9ec1653230f`。
slot 与 resident 用量仍为上述值。

`audit-seven-v22-pm-ready-failed/` 已通过：只在自然 PM Ready 用户 ecall 前将请求换为
ReadyFailed；源计划 0x5de8f070、source top 0x5de9bd10，PM 首个 D90 写入前到 idle Rust 入口
SP=0x5de4c000，仍持有旧 current。PM commit 后 current/sscratch 清零、源计划首字清零；
新 progress 从同一 idle top 执行并真实返回 false，证明没有 started child 待 D90。
此观察不代替未启动 child 资源闭包的完整 typed release 证据。


`audit-seven-v22-generation-d90/` 也通过：按真实保存帧核对 MM 与五根 ordinary Ready 成功回复，
集合为 {1,2,3,4,5,6}。随后只在 PM 本身的用户 ecall 处将请求换为 ProcessExit(status=7,
reason=9)，不改内核页、PTE、账本或返回值。PM barrier 后观察到六次 Rust progress 返回 true；
第六次进入实际 `commit_prevalidated_boot_mm_d90`，随后第七次激活返回 false。每次入口与
返回 SP 都是 0x5de4c000，current_context/sscratch 均为零，入口 sie/SIE 为零；注入后
`formal_restore_leaf` 未再到达。观察停在 idle 的真实调用返回点，尚未执行最终 WFI。
两个成功场景的 observations.json 固定输入、observer、runner、trace 和 UART SHA。

v21 的前两次 observer 失败也保留：第一次错误假设 MM Ready 后立即恢复 MM；第二次试图在
VU 断点读取不可访问的内核页。后续按保存帧匹配回复、只在内核入口读取内核状态。v21 第三次
与早期 ReadyFailed 才是真实内核准入失败，已由上述 active/resident 区分修正；不混淆这些证据。


后续最小切片先梳理 typed IPC closure 的 production 接线。现有 lifecycle `begin_reclaim`、
`record_ipc_reclaim_receipt` 与 IPC 的 `PreparedProviderDeadAttempt::wait_preview()` 可复用；
已有一体化 `reclaim_provider_ipc_step` 同时处理 request attachments/bulk，并在内部提交后返回
wakes，不能直接接到 formal 尾段。下一轮应先确定其预检/提交边界和真实附件闭包，再接内核
推进；不以临时 Unsupported 跳过已有 bulk Invocation，也不在 IPC 完成后立即代签 final release。


## 38. 全根 D90 后复用 typed IPC 回收

上一轮已经把所有 started root 冻结，下一步处理 provider 仍保留的 Pending Invocation、
request BorrowScope 和 Endpoint FIFO。先核对整代 published health、PM barrier 与全体 started
root 的 D90，再逐个将 ledger TerminationFact 与 lifecycle 的真实记录重绑。普通根按 canonical
index，MM 后于普通根，PM 最后；仍不保存进度游标。

**本轮裁决**：IPC wave 只在全根 D90 后运行，入口额外要求 `registration_count()==0` 和
无 current/active hart。D90 的 Wait freeze 已逐 Thread detach 所有 Registering/Waiting 注册，
这个检查还会拒绝账本外的遗留 waiter。与旧的 PM 退出前 registration-zero 门不同，此时没有
需要继续运行的用户根。现有 `reclaim_provider_ipc_step` 不创建 Wait 注册，所以可以复用其
包含 bulk 的完整事务，提交后验证 wakes 为空，无需再引入一套 future-wake prepared 对象。
此门仅用于整代全部冻结后的内核回收，不能套到普通 provider 单独死亡、其它用户仍存活的路径。

每次从 lifecycle 的 `requires_ipc` 与 opaque closure receipt 选择下一项：首写前确认 Endpoint
已经 Closing，拒绝静默补做 D90 遗漏；按 exact exit 进入 Reclaiming。一步最多终止一个 Pending
Invocation，或在 scope/bulk/FIFO 全部满足条件后消费真实 `IpcReclaimReceipt`。bulk prepare
的暂存 custody、PTE/resident reservation 和双 AddressSpace lease 沿用现有回滚；映射提交后
不再有普通失败返回。没有用 Unsupported 绕过已有 bulk 调用。

发现的直接接线缺口是视图 phase：D90 后 fault authority 已 Frozen，但旧 IPC helper 只读
Published view。修复按 lifecycle 的实际 Live/Frozen 状态选择对应 authority 观察，并复用同一
bulk mapping terminal 核心；保留 Published/Frozen 各自检查，不做错误回退或伪造 phase。

完成 IPC receipt 仍不代表 AddressSpace、Device、剩余 bulk ownership、fault 或 D130/completion
闭包已经完成，2.4 保持未完成。沿用 256 KiB Thread/idle 栈及 240 KiB 调用深度预算。


**验证**：913 项 kernel host 测试通过，新增机制测试通过实际 lifecycle `declare_exit` 取得
Frozen provider，核对 Live owner/Frozen provider 各走其自己的 view 观察；这是视图选择与
rollback 机制测试，未用该夹具伪造 InvocationArena 的 Pending 调用。formal34 完整
host/cross/ELF/debt/signed raw 门通过，另 1 项实际签名 raw 内核语义通过。43 个 runtime ROOT，
新 `formal_progress_generation_exit_rust` 最深 209,696 bytes；原 PM source 最深124,544、idle41,856，
常规 Cancel21,952、Reply23,280 bytes，均保持预算。

最终冻结 `audit-seven-v23/`：kernel SHA256
`4bc5b126f2b422c8a5c84d6e07531d0052edd8c04073a9e8713a8343e095dcbf`，signed raw
`fc18aa38488b39040b93df023d423518666af45403407f7ef93d796a85099368`，provisioned raw
`dc580597971ba937a61eb4716dd5e5ff990d970f2105a00caca5abd42837254e`。
slot bundle16,420,224 bytes、offset4,096、余量352,896；resident仍878/1024页。新增回收代码没有
扩大常驻池或 runtime stack。

`audit-seven-v23-generation-ipc/` 实际通过：MM 与五根 ordinary Ready 回复都已成功，随后仅在
PM 用户 ecall 处将请求替换为 ProcessExit。六轮 D90 中 MM 为第六轮；IPC wave 观察到五次
`record_ipc_reclaim_receipt`，另有一次真实 `commit_bulk_mapping_terminal_in_place` 和一次
`commit_provider_dead_terminal`。总计12轮返回true，第13次激活返回false，证明全部required
IPC closure已记录。bulk/terminal断点位于提交函数入口，后续完整gate成功返回且收齐receipt，
才作为该次提交完成的证据；没有把单独命中入口说成已经完成。这里补到了真实Frozen两侧bulk
回收，未写内核页、PTE、账本或伪造返回值。

`audit-seven-v23-generation-ipc-early/` 在 PM 最后一次 StartCommit/Close 之后的唯一自然Yield
用户请求处改为 ProcessExit。此时仅观察到Ready集合{1,2,3,4}，但六次D90证明其余根也已Started；
随后五份IPC receipt成功，无Pending/bulk terminal，总计11轮true，第12轮false。
两例各轮入口/返回SP均为0x50b30000，current_context/sscratch为零，入口sie/SIE为零，
PM退出后未命中任何用户restore。观察都停在真实调用返回点，未将最终WFI当作资源回收完成。
对应observations.json固定输入、observer、runner、trace、UART与boot/PM ELF SHA。


另保留 `audit-seven-v23-generation-ipc-bulk/` 探索性 observer：试图只改用户PC使PM持续Yield，
在观察到bulk publication后再注入Exit。该脚本240秒内未到达Exit注入，最终exit_injected=false、
D90/IPC步数均为零，因此拒绝采纳；状态与SHA在rejected-observation.json。没有据此判断内核
回收失败，也没有用它代签bulk证据；实际bulk成功证据来自上面的自然全Ready退出场景。

## 39. 设备硬件静止先于attachment释放

接在§38之后，下一条生产接线是Block/RNG退出。现有`stop_and_release_device`要求HS的DMA/MMIO
计数先归零；kernel的DMA unmap又要求typed quiesce receipt。真正运行的driver不能按“先解绑，
再在fn24 reset”处理，否则设备仍可能写入已归还的backing。生产`QemuInterruptBackend`的stop
实现和formal fn24目前都显式关闭，旧host的空attachment stop用例不能证明运行设备已可回收。

**本轮裁决**：分开硬件quiesce与lease release，在原HS `LeaseSlot::Revoking`内增加已完成
quiesce的事实，仍绑定原revoke operation。quiesce核对workspace、physical device、lease/epoch、
resource revision、operation和真实physical owner；允许attachment计数非零。成功后关闭该lease
的IRQ记录并保留owner、MMIO/DMA计数和backing。相同operation只返回保留事实，不第二次reset。
零attachment以后，现有terminal入口复用该事实，才经`Revoked -> Released`释放physical owner。
仅quiesced不能进入Revoked，也不能生成`PhysicalDeviceStoppedGrant`或`PhysicalDeviceReleasedGrant`。

可失败的backend阶段允许发出可重试reset并观察完成，不能消费物理claim或释放资源；它失败后
硬件可能已经改变，所以正确承诺是保留原Revoking owner和全部资源，而不是宣称零硬件副作用。
物理claim消费及route关闭留在不可失败尾段，其后同gate必须记录quiesce。可重试失败不铸造事实；
无法安全重试的硬件结果后续按既有Quarantined策略封存，不回收pin。

这里也修正硬件接线的判断依据：[VirtIO 1.3](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html)
要求reset后读回完成状态；写入Status=0本身不够。[PLIC规范](https://github.com/riscv/riscv-plic-spec/blob/master/riscv-plic.adoc)
要求completion对应source对该target仍enabled，不能先永久disable再写completion。后续backend必须
在HS不可重入门下按真实binding处理retained claim及latched pending，不能误消费其它设备的claim。
本切片不以mock的stop计数冒充这些硬件动作已实现。

**实现边界**：先只修改HiveBase authority与其机制测试，不扩shared wire，不开放formal fn24，
不增加用户ABI、manager或teardown cursor。原无attachment的stop入口仍可先quiesce再release；
新独立quiesce入口提供真实运行driver后续接线所需的前置阶段。沿用256KiB Thread/idle stack，
无需单帧优化。2.4仍未完成。

**后续接线按此方向推进**：private `QuiesceDevice`返回与stopped/released不同的可信事实；
kernel先把它落入原Device Revoking slot，再归还generation owner的transport journal供解绑复用。
未知Begin/Quiesce结果仍保留原journal。现有Stop journal从Begin一直占到release，当前会挡住DMA/MMIO
unmap；不能直接删journal来“解决”。DMA quiesce receipt由保留事实与exact attachment私有派生，
不让外层填写completion sequence。逐项DMA/MMIO解绑、pin-use归零、backing unpin、final released
grant和Device WaitSource销毁之后，才消费driver级opaque reclaim receipt。已核对现有
`prepare_device_mapping_detach`明确接受Live/Frozen两种AddressSpace及exact DeviceClosing重试，
不需要照搬上一轮IPC的视图修补。Device/attachment/pin selector按实际需求补，不建第二份资源列表。

另发现`BeginRevoke`的base dispatch尚未用传入workspace核对lease，单独记录为gateway身份债务；
新quiesce入口自身必须完整核对workspace，不借本切片重写其它gateway。

**机制与构建证据**：新增3项authority测试通过，覆盖非零DMA/MMIO计数时quiesce并保留归属、
阻止新binding、逐项计数释放后才允许terminal release；成功和Released重试均不重复backend；
可失败backend保留完整binding/pending/operation；六类错tuple及成功后physical owner漂移均在
backend前拒绝。这是直接构造authority/counter状态的夹具，不是实际DMA、MMIO或PLIC证明。
可复现入口为`target/c3-test-generation-20260907/device-quiesce-host/run.py`，从当前源码抽取
真实类型、相关方法和独立测试module，保存source/harness/shared哈希与编译命令。初次harness
误选不匹配的stable rustc，并对无derive的authority过度抽取；修正后使用与shared同版本的
Homebrew rustc，初次失败日志独立保留，不改production arch来让host测试通过。

formal35完整host/cross/ELF/debt/signed raw门通过：913项常规kernel与1项签名raw语义测试，
43个runtime ROOT；退出入口209,696 bytes、HS入口122,896 bytes，容量不变。冻结
`audit-seven-v24/`的boot SHA256为`03e9bb4b41a22366278678ee91d79d273093d7ac5673986f707a18e1ee8111d1`。
kernel仍为`4bc5b126f2b422c8a5c84d6e07531d0052edd8c04073a9e8713a8343e095dcbf`，signed raw仍为
`fc18aa38488b39040b93df023d423518666af45403407f7ef93d796a85099368`；本次未改SoS资源布局与用户工件。

**QEMU回归**：`audit-seven-v24-generation-ipc/`在六个child Ready真实回复后，仅改PM用户
ecall参数触发ProcessExit。六次D90中MM仍最后，随后一次真实bulk/Invocation terminal和五份IPC
receipt；12轮true、第13次false，done=true，各轮SP仍0x50b30000且无用户恢复。observations.json
固定boot/kernel/raw/PM、runner/observer/trace/UART身份。此证据证明改后的HiveBase仍支持原有
启动与D90/IPC闭包，不证明新quiesce backend已执行；正式Device硬件回收仍关闭，2.4不勾选。


## 40. C3设备静止接入正式退出路径

接续§39，采用已授权的推荐方案。private function 25 `QuiesceDevice`使用fn24相同的exact
physical/lease/epoch/revision/revoke tuple，返回独立`PhysicalDeviceQuiescedGrant`。它不代表
attachment已解绑，也不能转换为Stopped/Released。kernel先将事实写入原Device Revoking slot，
再清空同operation的Stop transport journal，让后续MMIO/DMA解绑可以复用现有transport。
失败或不完整回复保留原journal；同tuple成功重试直接使用已保存事实，不再次reset。

正式PM退出仍先完成全部root D90（MM最后），再完成全部IPC回收。此后每个idle栈迭代至多
静止一个Device，从现有Device slot选择，不增加进度列表。每次核对整代termination事实、
execution inactive、零Wait registration与exact generation owner。关闭用户执行后才允许这条
路径；不把设备静止当driver级reclaim receipt。Thread/idle stack仍为256KiB。

QEMU backend核对冻结hart/PLIC/MMIO binding、VirtIO modern版本与Block/RNG device ID，
复用`virtio-mmio-core`的有界完整reset，读回Status=0、queue 0 Ready=0及InterruptStatus=0。
C3两类driver都只使用queue 0，完整device reset仍停止全部queue。reset失败保留owner与全部
attachment，允许按原operation重试。遵循[VirtIO 1.3](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html)。

PLIC claim按整个target选择，不能依赖threshold过滤。不可失败尾段暂存该context的32个enable
word，关闭其它source，只启用目标source；已有retained claim直接complete，否则只读取一次
claim以排空目标latched pending。completion时目标仍enabled，随后永久屏蔽该source并恢复其它
enable位。retained claim清VSEIP并恢复SEIE；没有本设备retained claim时保留原CSR状态，避免
破坏其它设备的claim。不可重入HS gate内完成全部动作后才记录quiesce；异常硬件读回fail closed。
这128字节短生命快照用于保护其它source，不引入常驻controller影子表。依据[PLIC规范](https://github.com/riscv/riscv-plic-spec/blob/master/riscv-plic.adoc)。

BeginRevoke至quiesce之间仍可能到达物理IRQ，因此HS claim预检与记录覆盖Live和Revoking route；
后者不重新开放用户delivery，而由quiesce消费。开放fn25/fn24的同时补上BeginRevoke对当前workspace
的精确检查，关闭§39记下的身份缺口。这里不扩普通用户ABI，不实现新的driver restart协议。

**实施边界**：本轮接通真实reset/PLIC、可信wire和kernel状态记录。下一步仍是按typed quiesce
事实逐项DMA/MMIO解绑、pin-use与backing释放，最后取得fn24 Released和driver reclaim receipt。
§39关于fn24关闭的描述是上一切片边界，现由本节接续；2.4仍不勾选。验证结果在实际完成后追加。


**Host与完整门证据**：915项常规kernel、241项shared和3项virtio-mmio-core测试通过。
新kernel用例带真实机制层Live MMIO attachment，证明quiesce成功及重试后仍无法最终stop；
不完整fn25回复保留Stop journal。HS hardware harness从当前源码抽取真实backend与测试，
11项通过（6项既有PLIC closure、5项新quiesce），覆盖目标latched pending、retained claim、
其它source enable/CSR保留、reset失败和身份拒绝；authority独立3项回归也通过。这些是模型与
计数机制证据，实际QEMU证据另列。脚本和source/harness/dependency哈希分别保存在
`device-quiesce-hardware-host/`及`device-quiesce-authority-v25-host/`。

初次host编译发现4处旧mock的enum match未覆盖fn25，已加入明确WrongState分支；初次hardware
harness的marker受rustfmt换行影响，修正提取定位后通过。formal36在checked profile一致性门
拒绝：Block/Raw-store完整ELF身份变化，生成的plan/execution/package digest需要同步；其
root_image_bytes_digest未变。使用同一生成命令和公开provenance测试seed重新生成，仅更新
这两根的6个digest字段，未跳过一致性检查。失败日志保留在`/tmp/scriptos-audit-seven-formal36.log`。

formal37全量host/cross/ELF/debt/signed raw门通过（915常规kernel + 1签名raw语义测试）。
退出入口209,696 bytes，HS启动入口126,080 bytes，Thread/idle栈容量仍256KiB。冻结
`audit-seven-v25/`：boot SHA256 `23484f8b76ca7d6bc83d4e40d840377e12442204c4f4be9e023394de81ed4a88`，
kernel `acef573d265579b5e284ce5cbe478ad06be12b3cf9bef196fe65bf0e8de6ec61`，
signed raw `b6c72bd014078a8a5c4a0192e2cc1ce54c75c847b6bab1738f8f8857b26c83ff`。
正常data区provisioned raw为`381d594de344ee3254b8a744e2cd144499b89e66bcbc4c7e75bc477431a5565e`；
protected boot prefix逐字节保持不变。


**实际QEMU证据**：`audit-seven-v25-generation-quiesce/`六个child Ready后仅改PM用户ecall
请求触发ProcessExit。6次D90中MM仍第6次；随后1次bulk/Invocation terminal、5份IPC receipt、
2次真实fn25成功回复及kernel `record_device_quiesced`成功返回。14轮true，第15次false，
done=true；每轮入口/返回SP为0x536f0000，current_context/sscratch为零，无用户restore。
false仅说明当前已接线阶段没有更多工作，不代表整代资源已释放。

HS `commit_stop`入口已经完成reset读回；observer只读冻结ELF确认的prepared binding，并在真实
返回点核对Status/QueueReady/InterruptStatus=0、target priority=0、target pending=0、全部
32个enable word除目标位之外保持一致。Block位于0x10001000/source1，RNG位于
0x10002000/source2；enable word0依次6→4→0，SEIE及其它CSR位保持原值。这次两设备均无
retained claim，因此实际硬件证据只覆盖无retained分支；retained分支证据仍是host模型测试，
不将它写成已经QEMU覆盖。没有读取有副作用的PLIC claim寄存器，也没有改写kernel状态、PTE、
ledger或返回值。每次fn25的完整tuple与kernel实际保存grant逐字节核对。

observations.json固定boot/kernel/PM/raw与runner/observer/trace/UART SHA；observer所用kernel
指令也保存到quiesce-kernel-disassembly.txt。QEMU/GDB已退出，临时run.raw已清理。2.4继续
保留未完成，后续按原attachment/pin来源闭合解绑、backing释放和最终driver reclaim receipt。


## 41. 从已保存的静止事实推进附件解绑

接续§40，正式退出在全部Device已quiesced之后，每个idle迭代处理一个原attachment。
不增加cursor或资源副本：从现有Device/attachment slot核对driver、exit、lease/epoch、
resource revision和revoke operation后选择；同driver优先DMA，再MMIO，整次扫描不因
找到第一个候选而跳过后面的错误状态。尚未quiesced的设备交给原前置阶段；未终结Prepared
不能被当作Live解绑。ReleasedMmio只是既有terminal tombstone，不重复调用HS。

**裁决**：DMA typed receipt只由Device slot保存的fn25 grant与exact LiveDma attachment
私有派生，原任意completion sequence构造器仅保留为测试夹具。沿用attachment已有的
quiesce_sequence字段，以同lease/revoke operation的稳定编号标识这次硬件静止，不再新建
硬件计数器。它与完整Device/lease/binding/pin身份一起核对，不充当随后独立铸造的unmap号。

DMA复用现有reverse composite：同operation HS unmap/release成功后，在同kernel门内删除
Device attachment与pin-use；失败保留原attachment、quiesce sequence、unmap operation和
pin-use。MMIO复用原VS clear+sfence、HS unmap+hfence、HS release、Device与AddressSpace
terminal提交，接受D90后的Frozen AddressSpace及exact DeviceClosing重试。owner的Stop
journal必须已由quiesce成功提交释放；未知Stop/DMA事务不得穿透到MMIO gateway。

**范围与后续债务**：这里只解绑Device附件，pin本身及DmaWindow Buffer仍保留。已有
`PinnedDmaBufferReceipt`保存custodian，清除attached_use后仍能追溯pin，但当前没有正式的
custodian pin枚举与DmaWindow terminal联合回收。Device reclaim receipt目前只检查Device
附件，不能据此宣称pin/Buffer/resident已回收；下一切片需从现有custodian与Buffer来源闭合，
不建第二份owner表。MMIO Released layout tombstone的最终处理继续属于D130闭包。
本轮不调用final fn24或driver reclaim；2.4仍未完成，Thread/idle栈保持256KiB。


**机制与构建证据**：扩展现有DMA逆序测试，先拒绝无quiesce/错driver/错exit，再由保存的
exact grant派生receipt；HS release失败后重新派生仍得到同一receipt，pin-use阻止提前unpin。
selector额外夹具验证第二个同kind附件不会被误拒绝，并验证后续Prepared不能因已有候选而
漏检。MMIO owner测试覆盖Begin前拒绝、Stop journal占用时拒绝、quiesce后HS unmap失败的
DeviceClosing重试、错exit不再次调用transport以及同unmap operation终结。
初次MMIO测试误期望WrongState，实际先命中Stop journal门返回ProviderDead；修正测试预期，
保留生产拒绝顺序，重试通过。

formal38完整host/cross/ELF/debt/signed raw门通过：915常规kernel与1签名raw语义测试，
退出入口209,696 bytes、HS启动入口126,080 bytes，仍使用256KiB Thread/idle栈。
冻结`audit-seven-v26/`：kernel SHA256
`1606a2913758fe941530a35604fe7baea024503dd0c71ec65935754896299112`，boot仍为v25的
`23484f8b76ca7d6bc83d4e40d840377e12442204c4f4be9e023394de81ed4a88`；profile与七个root ELF
均不变。signed raw为`ecbf4934067bc9f062e4a52cb4c44d5c366c02dca8b2d5622410bb051424cf39`，
正常data区provisioned raw为`8d3508e89b3807b9ac1cf035b6d2c8ed7f03422688ec71b19e175af4840feaeb`。


**v26实际运行发现并修复G-stage提交顺序错误**：QEMU完成前置14轮和首个DMA解绑，随后
首个MMIO unmap在HiveBase `device_gstage.rs`触发leaf-table一致性断言，done=false。本次运行
不能作为附件闭包通过证据；rejected-observation.json保留失败状态、输入与observer日志身份。
原因是`commit_unmap`先把UnmapPrepared slot移成Vacant，再按slot核对仍然存在的PTE；该校验
必然把正常leaf看成未记账。修正为仍持有原slot时验证，再移动prepared shootdown token、清leaf、
完成hfence，最后检查新表一致性。没有关闭断言，也没有放宽PTE/owner匹配。

独立host harness直接加载实际`device_gstage.rs`，旧有map→unmap测试在修复前复现同一断言。
修复后5项通过，新增两aperture回归证明撤销第一个不影响peer的leaf、slot及后续shootdown。
脚本与source/dependency哈希在`device-gstage-host/`；该HS module的host测试当前不是原全量
host gate的默认目标，不能把formal38通过写成它已被覆盖。初次harness选到与shared不匹配的
Homebrew rustc，改为与正式host依赖一致的stable rustc后取得上述复现和修复证据。


**最终v27证据**：修复后formal39完整门再次通过；kernel/profile/root ELF和signed raw保持v26
身份，只有boot更新为`a8bb9eb170098cc5bd9082a5ab3281f5084a8ac7cd301dc54a8653775d58d025`。
`audit-seven-v27-generation-attachments/`完成六个child Ready后，通过PM用户请求触发退出。
前置仍为6次D90（MM第6）、1次bulk/Invocation terminal、5份IPC receipt、2次真实硬件quiesce；
随后Block DMA→Block MMIO→RNG DMA→RNG MMIO共4个attachment成功。八次真实HS回复
覆盖fn20/21各两次及fn10/11各两次，unmap与release完整tuple全等，unmap operation依次11–14。
每个owner composite成功返回后才计作attachment完成，没有把入口命中当作解绑成功。

总计18轮true、第19次false，done=true，各轮SP仍0x42380000，current_context/sscratch为零，
退出后无用户restore。没有注入kernel状态、PTE、ledger或返回值。observations.json固定全部
输入和observer/runner/trace/UART SHA，相关kernel指令保存在attachment-disassembly.txt；
QEMU/GDB已退出，临时run.raw已删除。backing pin和DmaWindow仍按设计保留，fn24与driver
reclaim未调用；这不是整代retirement，2.4保持未完成。


## 42. DmaWindow、backing pin与Device完成凭据

接续§41，从原`PinnedDmaBufferReceipt.custodian`恢复driver的pin归属。Device attachment解绑会
清除attached_use，但不会抹掉pin的custodian、BootGeneration、backing、resident pages或原operation。
因此无需新增driver到pin映射，也不把MM已死解释为pin可直接释放。

**裁决**：正式整代退出沿用memory-service已定顺序。全部D90与IPC闭合后，先使该代driver的
DmaWindow terminal revoked，再逐Device quiesce、逐附件解绑、逐pin完成backing unpin/release与
resident DMA attachment移除，最后fn24释放Device并销毁其WaitSource，然后记录driver receipt。
一个idle迭代只推进一项，扫描全部root和原slot验证状态后才执行；不用新游标。Prepared pin、
错误BootGeneration/custodian或未清空的Device use保留为错误，不能跳过它们取得虚假完成。

Buffer复用已有terminal_revoked位，让MM provisioning和所有driver observation同时失效。
不强制清引用：这些句柄仍由后续HandleTable/D130关闭。BackingDetached pin在HS release失败时
保留原身份和unpin operation，重试从原journal继续；terminal Buffer既不阻碍这一步，也不证明
这一步已经成功。lifecycle消费opaque driver receipt必须通过ObjectAuthority联合预检：原pin
journal没有该custodian的任何占用，Buffer arena没有该custodian的非terminal DmaWindow。
DeviceAuthority单独产生的“全部Device已Revoked”只是其中一项事实。

**范围**：这次闭合Device domain，terminal Buffer引用、MM provisioning ledger、剩余fault/bulk
资源、D130与最终Completion/BootGeneration retirement仍是后续工作；2.4不勾选。按用户要求
继续采用256KiB Thread/idle栈，不为压低单帧增加分层或手工搬运大对象。

**机制与构建证据**：host测试覆盖terminal Buffer禁止使用/retain但允许原reference release，
exact receipt与完整custodian扫描，附件解绑失败仍阻止unpin，以及BackingDetached重试保留归属。
owner测试通过真实发布的pin/window验证：活Buffer在transport调用前阻止unpin；错误generation或
custodian无修改拒绝；fn15成功、fn16首次失败后以同tuple只重试fn16，原resident detach不重复。
opaque Device receipt在pin残留时被ObjectAuthority拒绝，pin释放后接受；terminal Buffer引用仍
留待HandleTable关闭。selector测试也分别检查同代Prepared和后续错误generation，避免前一条件
掩盖后一条件。

920项常规kernel host测试通过；formal40完整host/cross/ELF/debt/signed raw门再次通过，另含1项
签名raw语义测试。退出入口上界209,696 bytes、HS启动入口126,080 bytes，不改变256KiB栈。
冻结`audit-seven-v28/`：kernel SHA256
`5abf2cb99b6f9cf8181f0bd045e76446fb02352c6f0a8b51830fd2ec6906f8a6`，boot保持v27的
`a8bb9eb170098cc5bd9082a5ab3281f5084a8ac7cd301dc54a8653775d58d025`，profile与七root ELF不变。
signed raw SHA256为`4859de934a8b41e54d9435005c47f50190854da0e7b2c5e528ea6432b1eda9f8`，
正常data区provisioned raw为`0e7c7822e994d63f5fa5e467eec2c2e48775c33b0e3466dd7bb256d93ee05568`，
protected prefix逐字节保持一致。完整身份在该目录sha256.txt。


**v28实际QEMU证据**：`audit-seven-v28-generation-device-closure/`完成六个child Ready后，只通过
PM用户ecall请求触发ProcessExit。前置6次D90中MM仍最后；随后1次bulk/Invocation terminal与
5份IPC receipt，接着2份DmaWindow terminal revoke、2次硬件quiesce、4个DMA/MMIO附件解绑。
全部附件完成后，两次fn15返回exact backing/pin/unpin tuple及digest，分别进入原resident DMA
unpin commit，再由fn16成功回复与kernel pin composite成功返回终结。unpin operation为15/16，
原pin operation为5/6；DMA/MMIO解绑仍用11–14，未复用或重签。

两次fn24请求完整tuple与原fn25静止事实全等，revoke operation仍为9/10。真实成功回复后，
分别观察到kernel source-destroy composite返回和Device release composite成功返回，随后才是
两次lifecycle driver receipt成功返回。没有把函数入口命中当作完成，也没有让pin尚存时先签receipt。
硬件reset/PLIC仍只有两次，fn24未重复backend；本场景无retained claim，保留该证据范围。

合计26轮true、第27次false，done=true，每轮SP均0x54c7c000，current_context/sscratch为零，
PM退出后没有用户restore。观察器只注入PM用户请求，不修改kernel状态、PTE、ledger或返回值。
observations.json固定输入、runner、observer、trace和UART SHA；新增路径的实际kernel指令保存在
`device-closure-disassembly.txt`。QEMU/GDB已退出，临时run.raw已清理。这里完成Device domain，
不是整代retirement；terminal Buffer引用与D130/HandleTable/completion等后续闭包保持未完成。


## 43. SYSTEM MM退出后的runtime placement收尾

D130的现有prepare拒绝一切仍touch目标AddressSpace的runtime reservation，包括已Released但
未ack的墓碑。Device解绑与IPC terminal已经产生真实资源终态，不能让死掉的MM再来确认它们。
本轮按用户授权采用推荐方案：全代D90、IPC和Device receipt齐备后，kernel在原mutation gate
从runtime mapping slot选择剩余工作，先检查同代Frozen owner/provider、零active hart和Idle
mutation。每轮仅scrub一页或release/ack一个projection，不复制MM range registry，不新增游标。

BulkRevoked继续使用原resident custody、backing operation、逐页index和digest，经过同一已初始化
BootResidentGateway认证HS scrub回复后才commit recycle。未知回复保留原journal并返回错误，
不会签发完成或建立忙等重试。DeviceReserved及Released按原release/ack语义收尾。BulkReserved
表示从未借出或已RestoreOwner；先验证exact CallerOwned Buffer及provider range无PTE/attachment，
再以现有terminal_revoked位同时撤销所有observation，release/ack其provider projection。owner页
仍留给D130回收，Buffer引用仍由之后的HandleTable关闭。Prepared、DeviceLive/Closing和
BulkPublished只能报错，不能因为全部进程已死而直接清slot。

**范围与后续审计**：本轮只处理D130的runtime projection前置，不混入最终HandleTable修订。
已核实published final-handle preflight通过current_revocation检查Buffer/Device，这会把已terminal
但仍持有合法引用的对象当作不可关闭；后续应改为exact引用及typed终态预检，不能重新授予use权限。
MemoryControl普通generation仍有Revoking收尾需要接通。Committed BootMemoryHandoff保留的import
fact不应由普通Close清除，其observation关闭与generation退役分开处理。D130与最终Completion
继续作为后续闭包，2.4不勾选，Thread/idle栈仍为256KiB。

**机制与构建证据**：923项常规kernel测试通过，新增用真实bulk publication及ProviderReply/Cancel
完成RestoreOwner与RevokeOwner两条终态，再验证同代双边Frozen门、后续未终态slot不能被遗漏、
provider仍有PTE时拒绝且不撤销Buffer、逐页scrub先于release/ack。Buffer自身测试覆盖binding漂移、
Prepared/Published拒绝、terminal重试及原引用仍可release。formal41完整host/cross/ELF/debt门和
额外1项signed raw语义测试通过；退出入口上界仍209,696 bytes，Thread/idle仍256KiB。

冻结`audit-seven-v29/`，kernel SHA256为
`a8c4c4f239384a238b2032564b0e1e8b7fa3e56058b6ef33323e32a35510ad03`；boot/profile/七root ELF
与v28相同，全部身份保存在sha256.txt。signed raw为
`ef8bc130edda1fd53a9a1ed831fa069981117cbe449100dd3fef54150c11131c`，provisioned raw为
`25313ac4ee5ccffa7497d6beab70bcabfb7982e9c4237afbf0230326e20435c0`，protected prefix逐字节
相同，SHA256为`4943f3d7001d47e1510100c1a697a2410455feb944dc314705071b144a210a2c`。

**观测器修正**：最初在prelaunch将ResidentExchange ecall归到上层adapter，实际冻结ELF已把它
放在transport函数，符号断言拒绝启动QEMU。修正到实际transport后，首轮全Ready退出走了30轮
true与第31轮false、5个placement release/ack，但没有Pending bulk；原脚本强制要求至少一次
scrub而报错。这是观测器的场景假设失败，不能把它记为scrub覆盖，也没有发生kernel stop。
保留两次拒绝目录。后续分开验证全Ready的自然退出与持有bulk时退出：后者仅通过PM用户态
真实Yield请求等待已有bulk publication，再请求ProcessExit，不改kernel/PTE/ledger或返回值。

**v29自然退出证据**：`audit-seven-v29-generation-runtime-layout-normal/`在六个child Ready后由PM
用户ProcessExit进入内核闭包。本次没有Pending Invocation；原6次D90（MM最后）、5份IPC receipt、
2个DmaWindow revoke、2次硬件quiesce、4个附件解绑、2个pin回收、2台Device释放和2份driver receipt
均通过。随后5个runtime placement release/ack composite逐次成功返回，合计30轮true，第31轮false，
done=true。每轮SP为0x44a10000，current_context与sscratch保持零；退出后没有用户restore。
本场景scrub计数为零，不能用它代替BulkRevoked覆盖。runner/observer/trace/UART摘要已逐项复核，
全部输入身份与计数保存在observations.json，运行raw副本已删除，QEMU/GDB已退出。

第一次bulk专项`audit-seven-v29-generation-runtime-layout-bulk/`在PM Yield回放期间达到240秒
观察上限，尚未触发ProcessExit。回调中改PC并继续的回放方式未取得预期调度证据；该运行不计通过。
后续改为在PM用户返回点停住，再由外层GDB控制循环设置下一条用户请求和继续，避免依赖断点
回调内改PC的步进语义。生产代码和冻结镜像均不变。

第二次bulk专项`audit-seven-v29-generation-runtime-layout-bulk2/`已由PM两次Yield等到一个实际
publication，随后请求ProcessExit；真实完成2个Pending terminal，其中1个带bulk，以及4个placement
release/ack，共31轮true、下一轮false。它仍因“必须scrub”断言被拒绝。进一步核对冻结machine policy：
Block读写及Entropy的RNG source调用均为`ReturnOnAnyTerminal`；只有Entropy公开输出操作2是
`RestoreOnProviderReplyElseRevoke`，当前启动场景没有该输出调用。所以此处实际进入RestoreOwner，
随后由新增BulkReserved回收路径撤销Buffer observation并释放projection，不能要求HS scrub。

最终专项按该sealed policy断言bulk terminal存在、scrub为零，保持同一输入和用户请求场景。
BulkRevoked逐页回收目前只有host机制与正式cross/ELF证据，**没有实际QEMU HS scrub证据**；
后续接入有权调用Entropy输出的实际client时补齐，不能修改已有策略或注入kernel终态来制造覆盖。

**最终ReturnOnAnyTerminal专项**：`audit-seven-v29-generation-runtime-layout-return/`通过。五个
前置child Ready、RawStore已Start但尚未Ready时，PM两次真实Yield等到一个bulk publication，再从
PM用户返回点请求ProcessExit。6次D90仍以MM为最后；2个Pending Invocation终结，其中1个带bulk，
再记录5份IPC receipt。Device完整顺序与自然退出相同；随后4个placement release/ack成功返回。
共31轮true，第32轮false，done=true；SP仍0x44a10000，current_context/sscratch为零，没有用户
restore。scrub为零符合原policy；它覆盖的是退出中RestoreOwner之后的BulkReserved收尾。

两条通过的观测均固定相同v29输入、runner/observer/trace/UART摘要，并保存新增路径的实际ELF
反汇编。摘要已核验，QEMU/GDB与运行raw副本已清理。本轮完成runtime placement前置回收，
不等于D130完成或整代retirement；§43列出的最终引用预检和MemoryControl收尾继续独立处理。


## 44. D130最终关闭与对象使用授权分开

§43记录的最终引用预检债务继续处理。现有BootObjectRouter把Buffer/Device交给
current_revocation，而真正的terminal Buffer和Revoked Device正应拒绝该观察；因此越是完成
资源终结，最终关闭反而越无法通过。另一个问题是相同ObjectRef可在本次HandleTable计划中出现
多次，逐项只检查当前引用非零不能证明连续release都安全。

按用户授权采用最小修订：ObjectAccess增加专用于最终引用释放的只读预检，默认拒绝；真实
Buffer/Device owner验证exact generation、允许关闭的custody/receipt状态与本次总引用数。
生命周期从原短期关闭计划扫描计数，不引入聚合表或持久状态。Buffer允许Control及CallerOwned
Bulk；DMA Window要求terminal revoked。Device要求Revoked和已消费driver receipt。关闭继续
调用原release，既有use/read/retain拒绝保持，未闭合bulk不能被归零引用绕过。

本轮只关闭此项已发现债务。MemoryControl Revoking接线、D130运行推进与最终Completion仍是
后续工作；不借此调整IPC、机器facet或BootMemoryHandoff的生命周期。Thread/idle栈仍256KiB。

**机制与构建证据**：924项kernel常规测试通过，formal42完整host/cross/ELF/debt门通过，并通过
额外1项正式签名raw语义检查。新增lifecycle测试以真实Control Buffer和两份HandleTable observation
复现引用不足：缺少第二次retain时全计划被拒绝、表快照不变；补齐retain后通过，连续两次原release
实际回收对象。既有Buffer/Device测试补充terminal后允许final预检但use/retain仍拒绝、live DMA与
Prepared/Published bulk拒绝、Device receipt未消费拒绝、超量引用与旧generation拒绝。

冻结`audit-seven-v30/`，kernel SHA256为
`f80a41f60d500dfbc92cef1de546c710a6e1d090522e1995df95ec96597f7971`；boot/profile/七root ELF仍同v29。
signed raw SHA256为`464bb9a16d269b44063bac10cd0b4a6182cf88be6dc9c3e3096b2948a2a82f7b`，
正常data区provisioned raw为`fccbc74784e27e3d95a5f6346e6c98b694f2ad4f1b9f7b8460f145b19e1e1175`，
protected prefix逐字节不变。完整输入身份在sha256.txt。退出入口仍209,696 bytes，HS入口126,080，
Thread/idle 256KiB预算不变。

**后续边界**：已核对MM D90只将Ready的MemoryControl推进Revoking并保留绑定，不负责最终句柄
关闭；release_exact对Revoking亦保留原状态。不能把max-generation Retired检查放宽成任意Vacant，
也不能假定MM表中该observation已经消失。后续需区分该表观察的合法关闭与generation owner的
最终回收，并同时检查started-not-Ready MM保留的Prepared control/Armed handoff路径。

**v30观测器修正**：首次全Ready回归实际出现1个待终结bulk，完成31轮true和5个placement
release/ack后进入false分支；继承的自然退出脚本仍把“有bulk terminal”当作“必须scrub”，因此
最后断言拒绝该运行。§43已核实这些启动请求为ReturnOnAnyTerminal，最终脚本据此要求scrub为零，
保留Pending数量随调度变化的原计数公式。没有修改kernel或输入来迎合观测器，拒绝目录保留。

**最终v30 QEMU回归**：`audit-seven-v30-generation-runtime-layout-normal2/`通过，六个child Ready
后由PM用户ProcessExit进入退出。此次无Pending Invocation，6次D90（MM最后）、5份IPC receipt、
完整Device解绑/pin释放/driver receipt与5个placement release/ack成功；共30轮true，第31轮false，
done=true。每轮idle SP 0x44a10000，current_context/sscratch为零，退出后无用户restore。输入、
runner/observer/trace/UART SHA已核验，QEMU/GDB与运行raw副本已清理。

这次QEMU证明新镜像的既有启动/退出路径没有回归；新增final-reference预检由上述host机制测试
证明，尚未通过正式D130尾部运行。2.4继续保持未完成，不把这次回归视为Completion或整代retirement。


## 45. D130正式拆页与MM最终观察关闭

按用户授权采用推荐方案。Ready MM 的 MemoryControl 在 D90 后保留 Revoking，其 StartFact 和
profile 仍属于本代。最终 HandleTable 关闭只移除该观察：必须以 lifecycle 自身保存的 TerminationFact
核对 exact Process、epoch、AddressSpace、context，排除 StartFailed，并在终止附件及最终关闭计划中
各有且仅有这一份 MemoryControl。Active、Vacant 和 max-generation Retired 均不能代替这项证明。
原 release_exact 保持 Revoking，不清 profile，不恢复 use/retain；generation owner 的最终回收另做。
未 Ready MM 的 Prepared control / Armed handoff 路径也不能套用 Ready 证明。

正式 idle progress 在所有 root 的 D90、IPC、Device 和 runtime placement 回收后接入现有 D130。
每次重新核对全部 ledger/lifecycle 精确终止事实，从原 AddressSpace phase 选择一个 Frozen target
执行 all-owner prepare/commit，或从 DetachedAwaitingScrub 原 journal 取下一页，经真实 HS gateway
scrub 后提交原 receipt。保留共享页不进入 scrub 集；没有新增游标、owner 表或第二套回收状态。
Process 先记录幂等 Reclaiming 意图，prepare 失败保留该意图并清除短期 reservation；正式入口按原策略
fail-stop。全部拆页清零后仍不代表 root/ASID、fault domain、HandleTable 与 Completion 已完成。

Thread/idle 栈沿用 256KiB。首次主机测试未设置大型 fixture 所需的线程栈，发生 host stack overflow；
设置 RUST_MIN_STACK=33554432 后 924 项通过。formal43 拒绝新 D130 调用链中的 dyn FnMut 间接调用，
尚未产出通过的 v31 证据。将三个内部 resident 回调参数改为静态 impl FnMut，让 ELF 能解析真实目标；
保持原逻辑和栈预算，不增加回调注册表或豁免检查。


**机制与构建证据**：静态回调修订后仍为 924 项 kernel 测试通过，formal44 完整 host/cross/ELF/debt
和额外一项 signed raw 语义检查通过。退出入口保守调用深度 230,704 bytes，低于 240KiB 可用预算；
Thread/idle 256KiB、HS 128KiB 不变。冻结 `audit-seven-v32/sha256.txt`：kernel SHA256 为
`9363408e52ca2b8f9fbba4ab895bfcb06f453c6273c58ed33aa5a2a16d929a05`，boot/profile/七 root ELF 同 v30。
signed raw 为 `1c0250d97a33e2570520d50b4a958340d646b3e295f94929b3e6948876b3c367`，
provisioned raw 为 `52f17b2599290286d7f24560f33931ff9a4674a9713caf0b2b5cc4366d1aaa14`，
protected prefix `c4c1ea21290a7594860bb1548b21e3afd39b2160d666d10aed3460230151b92c` 逐字节不变。
MemoryControl 定向用例覆盖 Active/Vacant/Retired、错误 owner/epoch/AS/context/object generation、
StartFailed 和重复/缺失 attachment；精确 Revoking 成功后仍可重放 D90，使用观察仍拒绝。


**下一独立切片的接线债务**：最终 release 回收 Process 后，下一次 idle 仍从 IPC/Device 等 barrier
重扫。termination_fact 已支持 exact Completion tombstone，但 IPC/Device receipt 查询仍依赖 live
ProcessSlot。因此 final release 接线必须在外层以 exact Completion 证明跳过已完成 root，或采用全代
最终 composite；仅把 final release 排在最后仍不够。不要放宽 d130_owner_observation：已释放 AS
再次出现在 resident attachment owner 集中应继续作为完整性错误拒绝。


**观测器修正**：v32 第一次运行完成七根 Ready、全部前置收尾和一个 D130 detach，下一轮在
观测脚本断言处拒绝，未出现 kernel stop。冻结 ELF 显示 D130 使用另一个 codegen unit 的
commit_resident_scrub，且其 scrub_backing 已内联 ResidentExchange ecall；旧脚本只观察第一份
同名函数和独立 transport，漏掉这次提交。增加诊断的第二次运行在启动期主动停止，不计验证。
第三次脚本覆盖冻结 ELF 的两份 commit 和两个实际 ecall 点，并保留调用链反汇编；生产代码、
签名镜像均不变，前两次目录保留。

第三次在首次真实 HS scrub 返回处被观测器拒绝：它继承了“a0–a7 全零”的假设，但 ResidentExchange
正式实现只返回六个结果，a6/a7 保留 function/extension；SoS inline asm 亦仅把 a0–a5 声明为输出。
Device gateway 的八字返回不能套用于 ResidentExchange。第四次据 dispatch_exchange 与
boot_kernel frame 写回代码固定断言 `[0,0,0,0,0,0,1,0x53424831]`，同时记录原响应再检查
Success 和 exact request identity。第三次不计通过，生产代码未修改。


**最终 v32 QEMU 证据**：`audit-seven-v32-generation-d130-detach-scrub4/` 通过。六个 child Ready
后仅从 PM 用户返回点请求 ProcessExit；6 次 D90（MM 最后）、5 份 IPC receipt、完整 Device
quiesce/解绑/pin/driver receipt 和 5 个 runtime placement release/ack 成功。本次无 Pending
Invocation 或 bulk terminal。随后 7 个 D130 detach 与 829 次真实 ResidentExchange Scrub 成功，
每个返回都满足六字零结果、保留 a6/a7、Success 和 exact request identity；紧接原
commit_resident_scrub，并由同轮 progress=true 证明 journal 已提交。唯一 backing/resident identity
数量也是 829，按原 root_index 分别为 PM 24、MM 107、Audit 352、Block 33、RNG 31、RawStore 243、
Entropy 39。此计数是本次实际清零的 detached 页，不用此前容量预算代替。

共 866 轮 true，第 867 轮 false，done=true；每轮 idle SP=0x5afa7000，current_context/sscratch
为零，退出后无用户 restore。false 来自全量扫描已无 Frozen target 或剩余 scrub request，不代表
root/ASID/fault/HandleTable final release 完成。BulkRevoked 的独立路径仍未取得实际场景覆盖。
runner SHA256 `8dadc8c5c502e93a87847e24d54199d3acb9065034bdf5fced3366eefb1a25eb`，
observer `189270c48df3e518241b7b9234a47d7be909d84098e29f786038e7ecd97d5707`，
trace `e2a56c876a2f1e5fa6201b5dddbda3992234b3e10f91856840e9f7675d624946`。
完整响应与输入/trace/UART 摘要在 observations.json，已逐项核验；运行 raw 已删除，QEMU/GDB 已退出。
新增 MemoryControl 最终观察预检仍由 host 用例证明，正式最终 HandleTable 路径留待下一切片接线。


## 46. 已发布root最终回收采用整组提交

继续 §45 的独立切片。重新核对 startup-and-exit §2.17 的约束：最终回收前必须准备全部 root 与
ledger completion 槽，不能把后一 root 的可失败检查放在前一 root Completion 发布之后。按用户
授权采用原有整组提交方向，不增加每 root 的持久半完成 phase。

正式 idle 在全部 D130 detach/scrub 完成后，先为每个已 StartCommit root 形成原
PreparedPublishedD90FinalRelease 与 ledger closure plan，并额外统计所有计划中 Buffer/Device
的合计引用释放数。全部只读预检成功后，在同一 gate 按 canonical root index 消费计划。C3 的
PM 是 index 0，先关闭其 child StartPermit observations，随后 child finalize 才回收 permit 槽，
避免 PM 的后续重验遇到已经变为 Vacant 的 permit。fault domain、空 root/ASID、AddressSpace
slot、实际 HandleTable、Thread/Process publication 均由原 lifecycle composite 回收。

ledger 复用已有 root_completion_records / root_completion_acknowledged，保存完整
TerminationFact + AddressSpaceClosureFact + CompletionRecord。完整 record 落定后，同 gate
确认 lifecycle 的 exact tombstone，再确认 ledger；旧的 closure-only replay repair 接口删除。
纯观察同时核对完整三件套与两侧 ack，拒绝仅有相同 closure digest 但 FinalizedFact 不同的记录。
整组全部完成后，下一次 idle 直接凭这些 exact completion 返回“已发布 root 无剩余回收工作”，
不再调用依赖 live ProcessSlot 的 IPC/Device/D130 查询。混合半组 Completion 不是合法 idle 边界。

这不表示整代 retirement：未 StartCommit root 的 rollback、未 Ready MM 的 Prepared control /
Armed handoff、materializer/resident/gateway generation owner 与 AuditStream 最终收束仍需各自证明。
不放宽 remaining owner 校验，也不把未发布 root 套入 PublishedD90。

**代码复核与测试**：subagent 初版 validator 只比较 closure，父复核补齐完整 record 相等；ensure
改为先检查 record 冲突和 ack 一致性，再补写任何 closure，避免失败却产生副作用。新增 ledger
身份 fixture 只验证 record/replay/ack，不代证 VM effects；使用实际小 VM 分配合法 TableRef，未使用
unsafe zeroed。定向用例验证 closure 存在但 record 缺失时拒绝、同 closure 不同 Completion 拒绝、
record 已有但 closure 缺失时冲突重放零副作用、exact ensure 和 ack 重放、错误 exit 拒绝。
既有 lifecycle ack 用例补充只读 ack 状态观察；内核常规测试 925 项通过。

**构建证据**：formal45 完整 host/cross/ELF/debt 与签名 raw 语义门通过（该门运行时新增 unit
fixture 尚未合入，门内为 924+1；新增测试随后单独及全量 host 验证）。退出调用深度仍 230,704
bytes，Thread/idle 256KiB 不变。冻结 audit-seven-v33：kernel
`58c4571b660ad259a89d2971f2356ba70cf03d25f36345b026ea989df99bd594`；boot/profile/七 root ELF
同 v32。signed raw `150c209643bc2dc1f272fd65c8f1c9e58fd74c921e9ecc9f03bdbd243d8da3f6`，
provisioned raw `5981770d6fa8ce3e4b12967a288ef954da718710dc92b2c0764131a2047ab68d`，protected
prefix `e25e18225496cfa82097891769f4ae00574702da3288197cd4711eacadc179ce` 逐字节不变。

首个 v33 观测在启动期主动终止：冻结 ELF 显示 address-space closure、typed completion tail 与
lifecycle ack 已内联，不能依赖它们的独立符号。第二版保留实际生命周期 composite 返回、fault
release、publication finalize、ledger commit/ack 的观测，并由最终 exact completion/ack 观察证明
整组闭合。没有为观测而修改生产代码或添加符号锚点。首个目录保留，不计通过。


**范围复核**：最初只读审计从 generic StartPrepare 推测 PM 表包含 child ProcessHandle；进一步
检查正式 InitialHandlePlan、RootStartPermit producer 与 formal StartCommit，确认 C3 PM 只有
self Process 和 child StartPermit observations，该推测不适用于本场景。因此没有为此放宽最终
Process 分支；普通进程观察句柄的通用关闭语义不混入当前切片。


**最终 v33 QEMU 证据**：`audit-seven-v33-generation-final-release2/` 通过。六个 child Ready 后仅
从 PM 用户请求 ProcessExit；本次存在一个 Pending bulk Invocation，按原 ReturnOnAnyTerminal
策略完成 terminal/归还，随后全部 IPC/Device/placement 前置闭合。7 个 D130 detach、829 次真实
HS scrub/journal commit 后，final wave 的全部 7 次 prepare 均发生在首个提交动作前。
实测每个 root 按 fault release → publication finalize → lifecycle Completion 返回 → ledger
完整 record commit → ledger ack 的顺序结束，共 7 组；原 composite 的 inline root/ASID/句柄
关闭由该实际成功返回与最终 typed closure 校验证明，未伪造单独函数计数。lifecycle ack 位在
下一轮 completion 观察中与 ledger ack 一起逐项核对。

整组提交只占一轮 true；本次累计 868 轮 true，第 869 轮 false，done=true。每轮 idle SP 为
0x4a671000，current_context/sscratch 为零，退出后没有用户 restore。false 的唯一成功来源是
全部已发布 root 的 exact 三件套与两侧 ack 校验通过；其余 source/generation owner 尚未退役。
runner `b7671825a979115e3ee4756d278830dec6c93b6845343049384a717983ba1283`，
observer `ea779b9a179a4d55feb1bf869573915d0841df3d966a03c487efc7fd52867f30`，
trace `e90b91c37385c7ffe913938f73a623f4dcefda686893a55dbafd036bdf7c6ec6`。
完整输入、响应与计数在 observations.json，文件摘要已核验，QEMU/GDB 已退出，运行 raw 已删除。
2.4 仍未勾选；未启动/未 Ready 路径与整代 owner retirement 继续独立推进。


## 47. 未 Ready MM 先关闭 import transport，再进入 D130

本轮按用户授权采用这个顺序。Thread/idle 栈继续使用 256 KiB，保留 240 KiB 调用预算和
16 KiB 余量，不为这个切片继续压缩单帧。

实际触发是 PM 已 Ready、MM 已 StartCommit，PM 在首个 child permit Close 的用户 ecall 处
声明 ProcessExit。此时 MM 尚未 Ready，materializer 保持 `MmStarted`；只有 PM 自身的
InitializationFailed 分支才进入 `PmReadyFailurePending`，不能混用两者。
冻结 v33 两次真实执行都完成 MM D90 后停止。细化观测确认 IPC 收尾完成，Device 与 runtime
layout 均无剩余工作，`progress_generation_address_space_reclaim` 返回 `OperationDenied(7)`。
这份负证据不是退出成功，也不是栈问题。

D130 面向有 MappingRecord/fault view 的 semantic resident 页；MM import window 是独立的
BootTransport，不能绕过其 journal 直接按普通页拆除。已有 `prepare_close` 的 lifecycle gate
接受 Frozen，整窗预检/提交 PTE unmap 与 translation closure；其后 `Closing` journal 支持
逐页 scrub/recycle。因此在全 D90/IPC/Device/runtime-layout 屏障后，D130 前补一个有界步骤：
先关闭整窗，每次后续 activation 最多清零一页，到 `Closed` 才进入普通 AddressSpace 回收。
每次绑定 ledger 的 exact pre-ready MM root、retained StartFact、lifecycle TerminationFact、
Armed handoff 和 Prepared MemoryControl。使用原 window/page journal，不增加持久游标。

本步骤只退还 transport 页。materializer 的 registry/mapping/page journal、Prepared control
和 Armed handoff 保留，不能调用成功 import 的 `commit_retire_after_mm_import`。
整个提前退出仍需后续未启动 root 的 typed rollback/Completion，以及这些 generation owner
的最终收尾；2.4 保持未完成。

另一个独立缺口：PM child cleanup 当前调用返回 `()` 的 `rollback_unpublished_views`，没有
使用 `prepare_unpublished_fault_rollback` / `commit_unpublished_fault_rollback` 生成和保存
typed fact。后续不能靠“fault slot 已空”重建证明。优先考虑把原 root view lease slot 的生命周期
扩展为持有 lease 或已提交 rollback fact，不增加第二张 owner 表。未启动 child 的非零
`StartFailed(ProcessExiting)` 与原 whole-generation rollback receipt 的边界也需同时核对；
不把这些 child 塞入只包含 started roots 的 PublishedD90 iterator。本轮 transport 接线不混入
这部分改动。


**实现与静态门**：原 `progress_generation_address_space_reclaim` 的整代只读扫描完成后，
从唯一 MM handoff attachment 绑定新 transport step；整窗关闭与逐页清零使用原 window methods。
Armed/Closing/Closed 都比较完整 arming fact，ClosePrepared/Sealed/Vacant 拒绝；测试覆盖错误
registry digest、关闭 abort、Closing/Closed 和 reset。925 项完整 host 测试及 formal46 的
host/cross/ELF/debt、signed raw 门通过；退出最深 231,232 / 245,760 bytes。subagent 完成
定向测试扩充与只读复核，父复核补上 ClosePrepared 拒绝断言并跑完整 host。构建后仅补充测试
断言和注释，生产逻辑与冻结 ELF 一致。

**负证据**：v33 `audit-seven-v33-pm-pre-ready-exit2/` 和 `...exit3/` 均只修改 PM 用户 ecall
参数为真实 ProcessExit，未写 kernel/PTE/ledger。第三版确认 AddressSpace progress 返回
`0x700000001`（Err, OperationDenied），前面的 IPC/Device/runtime-layout gate 已通过。
trace 摘要分别为 `d112ee6ede48608143e72f79c6f1f6d84fd6ebed80eb849bb0ff2e447c12f1a9`、
`5a67f50ad46fefd5bd206fc3553432c7fbe77d1a5f9591e58350c6e55dabd306`。第一版 observer 在
创建 GDB script 时使用了不存在的函数符号而停止，没有启动 QEMU；目录保留、run.raw 已删除。

**v34 提前退出切片证据**：`audit-seven-v34-pm-terminal-window/` 已通过 transport 切片验收。
只发生一次 child StartCommit、MM Ready 次数为零；PM 经原 source/idle 跨栈 D90。随后一次
MM D90、一次 IPC step；原 window 整窗 close 一次、49 页各自真实 HS scrub + recycle，合计
50 次 window true。之后完成 2 个 AddressSpace detach 和 131 页 semantic scrub，累计 185
次 true。共 180 个实际 HS scrub 请求的 backing/resident tuple 不重复，响应身份逐项核对。

下一次进入最终回收 prepare，返回 `StalePermit(17)` 后停止；没有任何 published Completion
commit。这与 Armed handoff 尚不满足现有 Committed final-handle admission 的源码边界一致，
属于保留的下一切片，不把它记作整个提前退出通过。131 页由 PM 24 + MM 107 构成；未启动
五根的 698 页不在本轮已启动集合，不能用 transport 完成替代它们的回收证据。

冻结 `audit-seven-v34`：kernel `0174876f8213a0831e8932dffb5e680eaa6d28399d29f34d834e4f27f1cd59c2`；
boot/profile/七个 root ELF 与 v33 相同。signed raw
`0d6082539494c90980730c40fb2c7b59a9a28894d501c6b607a6262a2571e952`，provisioned raw
`5a13da2c227194651fc12546c6de460646a74c9d981df42386ce5a72826153f7`，protected prefix
`09eafd73658e115d05f4de447ced20a6cb2616b12726ddbd63ceb8a342bb0db0`，provision 前后逐字节相同。
runner `5ab3aa45fa2805f00c6c39e224398a0e77793d3c0537416008765f8e1662350d`，observer
`aa6109d48adc51ed09ebba5e83fa2463a85eeeea91893157e2da580e8335fff9`，trace
`35b47816f3a1b99fd649a8ffca219fa9bc151cc379967915bd4049fdb1b5deff`。原请求/响应留在
observations.json；该运行 QEMU/GDB 已退出，run.raw 已删除。


**正常七根回归与 observer 边界**：前两次 v34 normal observer 在启动期即安装全部退出断点，
均在 MM/Audit Ready 后、PM 尚未退出时进入 post-MM StartCommit 的失败分支；没有执行本轮
transport step。第二次记录 s1=0x70007、s2=1、s6=8、s7=11、s10=0；不把 child-only Ready
观测列表当作 ledger.ready_mask，也不据此声称 PM Ready 位缺失。负 trace 摘要为
`6edcc86d112b82ce08862ec4759203423bd5b491ed493b5d4559acff44769f06`、
`ca1d2dc5f790af827053049bd04b7541e51de43811f3401600394315cbac1cf5`，各目录的
failure-observations.json 保存寄存器/输入摘要。这两次不计通过。

第三版仅保留启动 Ready/restore/stop 观测，全部 child Ready 后才安装退出专用断点。未改镜像、
guest 时钟、机器 launch timeout、请求 deadline 或 kernel/PTE/ledger。这个同镜像回归通过：
`audit-seven-v34-generation-final-release3/` 完成 7 次 D130 detach、829 页真实 HS scrub、7 次
最终 prepare，随后一轮提交 7 份完整 Completion 与两侧 ack；867 次 true，第868次false，
done=true，idle SP=0x49954000、current/sscratch=0，退出后无用户恢复。此次 Pending bulk 为0，
不能把 v33 的1次 Pending bulk terminal 计入本次。该对照说明正常回归对观测方式敏感；后续
保持退出断点按阶段安装，启动失败的原始证据不删除，也不借此放宽 production admission。
runner `f14eaceaa97a136c4410f1cfa7a07244412b91dec3a9497b5ccd7badc84e4223`，observer
`a6cdcd941ab9726120d9806da34b3d9fc6dcfbc543a9c4efc4404d2ca9c57137`，trace
`90013c5049881074e13ac5536d139607f651ad11949f1dba0874a38eb6935e92`。
全部 QEMU/GDB 已退出，各 run.raw 已删除；OpenSpec strict 校验通过。下一步仍是未启动 root
的 typed rollback facts/Completion，以及未移交 registry、Prepared control、Armed handoff 的
最终关闭。本切片不宣告提前退出或整代 retirement 完成。


## 48. 未启动 root 的 fault rollback 证明留在原 view journal

沿 §47 发现的缺口继续实现。按用户授权采用原 slot 的状态转换：ledger 原先持有的 unpublished
view lease，在 PM child cleanup、显式 Close(StartPermit) abandonment、post-MM StartCommit
失败的回滚中，由 fault authority 的 typed prepare/commit 消费，原 slot 随即保存返回的完整
`UnpublishedFaultRollbackFact`。不另建 owner 数组，不从空 fault slot 或 digest 重建证明。

全部 typed fault plan 必须与原 detach/table-abort/start-failure 一起在首个副作用前准备。
提交仍使用原 runtime mutation gate：先 detach，再消费 exact lease / fault plan，并保存
rollback fact，随后完成原 handle/producer/StartFailed 与 ledger 事务。已有 ledger transition
计划仍有效，保存 fault fact 不自行递增 transition sequence。成功 StartCommit 仍消费 lease
进入 published fault 图，不能保存 unpublished rollback fact。

原 whole-generation materializer 回滚继续持有其自己的移动后 journal，不复制其中的 facts。
当前切片只补足此前不可恢复地丢失的终态证明；后续未启动 root scrub、typed final release、
Completion 与 ack 必须实际消费这些证明。原 generation rollback receipt 与非零 StartFailed
status 的准入边界不在这里顺手放宽；已启动 MM 的 registry/control/handoff 收尾也保持独立。

复核补充：MM StartFailed 路径已经由 materializer 的 typed commit 保存原 fact。ledger 中的
`None` 在该路径合法，不能为统一三条 cleanup 路径而复制它，或者要求所有 StartFailed 都在
ledger 持有 fact。health 检查在 journal 为 RolledBack 时核对 exact identity；相应 lease-presence
观察同时验证保留 fact。retained getter 只读历史静态 root 身份，不把随后推进的 ledger
transition sequence 或已关闭的 permit WaitSource 当成该证明失效。

host 925 项通过；实际 PM termination fixture 覆盖 child 的原 lease digest、逐项 epoch、
typed commit 后 fact 读回，以及错误 root/epoch/started bit/termination 的拒绝，MM 原 journal
路径仍有效。formal47 全部 host/cross/ELF/debt 与 signed raw-image 门通过；Thread/idle 栈仍为
256 KiB，最深退出调用链231,232 bytes，PM退出入口127,216 bytes，未做单帧压缩。

冻结 `audit-seven-v35/`，kernel
`5c7ff3c98244495b923a4f2a701b15b2610a8ba2b6a4d5550f6c75d27b486633`；boot/profile/七根
ELF 与 v34 相同，完整 manifest 在该目录 sha256.txt。raw
`85103a3006f57e33bf9022f85ff3c6d978d034164ca3b3cc017bfe84390a41c7`，provisioned
`a221dcc54ea523905c480fe059aea997005950b2138ea918740f0b707d9199a4`，受保护前缀逐字节不变，
摘要 `3fee08a15ffbd3b87559da7e8066d2a7cafcf2c2c9155e9bbff48dc08123c8f9`。

真实提前退出 `audit-seven-v35-pm-terminal-window/` 沿 §47 原唯一用户 ecall 注入：MM 已 Start
一次、尚无 Ready，PM 的首个 child permit Close 改为 ProcessExitDeclare。按实际冻结 ELF 的
两个 `commit_unpublished_fault_rollback` clone 设置只读观测，记录五次入口及五次返回。
证明的完整字段保留由上面的真实 host fixture 核对。
其后仍为整窗关闭一次、49 页 transport scrub/recycle、两个 AS detach、131 页 semantic scrub，
共185次true，最终prepare返回StalePermit17，没有Completion。此处只确认新rollback调用与原
transport切片，整代提前退出保持未通过。
runner `2f24545cc2fd5ce1886ac7d9a1405cd261e2ddcab360e6fb754ed9af48fc118e`，observer
`8f599ec2fda23b3ed7865aba0a778f8daba4c09ba03245b0b316812777bf76a5`，trace
`6d8fcf31cd15502b8be9d6a9ac20c971503eb4e92bc4f538b4628a80413ffefc`，uart
`34451cd9225a8afed73acea3068a305d9b7c663471850ffa2a699023d3b51152`。

后续拆分：先把 ledger-owned StartFailed root 的原 DetachedAwaitingScrub journal 接入现有
resident scrub 调度，保持每轮一页与真实 HS receipt；它们在本轮 terminal cleanup 已经 detach，
不进入 published D90 detach 流。混合代最终释放仍需独立收敛：现有 unpublished final-release
输入依赖 BootRootLaunchDraft 和全代 BootGenerationRollbackReceipt，Completion 准入又仅为
PM特例接受非零StartFailed status。这些接口需要与精确原root/fault/termination身份一起设计，
不能为复用旧函数而拼造全代receipt，也不能笼统允许所有非零status。本轮不修改这些接口。

同镜像正常回归 `audit-seven-v35-generation-final-release/` 通过。全部child Ready后才安装退出
断点，完成7次D130 detach、829页真实semantic scrub、7次最终prepare先于任何最终提交，然后
一轮发布7份完整Completion、ledger记录和双方ack。867次true、第868次false，done=true，
此次Pending bulk为0。runner
`19317cf69ead9e39f25e4c13ad787ac87b841145d8b7245a45d93f99f4cf1341`，observer
`e7b3ee28ba8b463c4cd29dad63f6cb478243d78649f2b9d7c58c04b075fa3124`，trace
`becfacd353a24b065c2d2d89bdd5edd94c6555f516d4d0ea81cb9a5a8d788dab`，uart
`1db3eeefcb47d36424e656f89c6d8ff58344eb267e6845139a48ced0eb5abe47`。
两个v35回归的QEMU/GDB均已退出，run.raw已删除；OpenSpec strict与diff检查通过。


## 49. 未启动 root 沿原 detached journal 完成 resident scrub

按 §48 拆分继续实现。ledger 在同一个整代 PM/D90 屏障后，只选择自己持有完整
UnpublishedFaultRollbackFact 的 root，逐个核对静态root/view/StartFailed身份。原materializer
持有的回滚仍由其独立闭包负责，selector不把journal为空解释为已经回滚。

production原address-space回收扫描在started roots之后检查这组root，先由lifecycle重验原
StartFailed termination和DetachedAwaitingScrub状态，再统一检查IPC/Device/runtime-layout
前置屏障。整组扫描无副作用；未Ready MM的原transport仍优先关闭。随后每轮从原resident
journal取得一份scrub request，经真实HS receipt完成原commit_resident_scrub，不另设cursor。
StartFailed不得进入Frozen→D130 detach分支，它的PTE和resident attachments已在terminal
cleanup中关闭。已清零的AS继续等待typed final release，不把无剩余scrub冒充Completion。

这一步预计使“PM/MM已启动、另五根未启动”的提前退出从131页semantic scrub推进到全部829页；
只有实际QEMU计数和完整request/response身份核对才能作为证据。混合代最终释放身份、非零status
准入与未移交registry/control/handoff的终态关闭仍是独立缺口。


后续final-release审计：现有lifecycle的unpublished plan接收整代rollback receipt，但只读取其
generation及非零digest；ledger接受per-root Completion时也只要求该digest非零，没有将其与某份
预期全代receipt全等绑定。实际root回收真值已由原fault rollback、DetachedAwaitingScrub完成状态、
VM/root/ASID和quiescent table提供。下一切片优先拆除这个per-root closure与全代计数receipt的
耦合，整代receipt继续留在materializer/ledger inventory rollback边界；不因现有字段就新建一份
root-scoped receipt。若删除closure字段，按既定schema规则同步换digest域。

混合代最终提交必须联合预检两种原typed plan，保持PM先关闭child StartPermit observations，再
让child回收permit槽。提前关闭PM provider并不等于这些最终HandleTable观察已经关闭，不能据此
先提交未启动child的final release。已退休materializer的draft不重建；ledger-derived root身份
需要直接与尚存lifecycle终态核对，输入适配复用原final-release token即可。这个审计项独立于本轮
scrub调度，尚未据此改动final-release接口。


当前验证：925项host通过，原真实PM清理fixture补齐policy registry初始化后，验证PM未终止时
selector拒绝、终止后只返回ledger-owned child、adoption identity篡改时拒绝。formal49全部
host/cross/ELF/debt与signed raw-image门通过。最深退出调用链231,328 bytes，256KiB栈不变。
冻结`audit-seven-v36/`，kernel
`69e69c9e69fc0e080f9d221fd679c914301a15fb38003b43613fac3cb79b2725`，其余boot/profile/七根ELF
与v35相同；raw `9c4ddc39d22ecd667a86a03b400fed1832c9dae1f2b0ad2b0bb2eca9ac9eb863`，
provisioned `8f75dababe058f0d6b3ec58d97a5cf3434dd066c5a238c45aea418cfd04bf37a`，受保护前缀
逐字节不变，摘要`6d108b5c5d12bd8d3a0f73d55c4d30376fa8e015ad9214496347dc3a8dfb3c3b`。

`audit-seven-v36-pm-unstarted-scrub/`真实提前退出通过本切片：MM Start一次、Ready零次，唯一
用户ecall注入保持不变；五个child typed fault rollback全部返回。整窗关闭一次、49页transport
scrub/recycle、两个published AS detach、829页semantic scrub，共878个唯一resident/backing
请求，逐项request/response身份核验通过；883轮true。新增698页对应五个从未启动root，未重复
调用D130 detach。最终仍在published final prepare返回StalePermit17，未发布Completion，不能宣告
完整提前退出通过。runner
`dfa7afbbcfc82247aefa25fa455bb7481e5b11cf8ca85d65060cd7fd95bb83d6`，observer
`46d0dd8f23c49a76e4fd8e87b235bffe2a5058981455339b485a482c4934914e`，trace
`fd74c8bea949b4ed1192c8dc3ff84ac5752074e877bdae818f010489141c34f3`，uart
`f53d211c3fc564c3834a9a762d46241cea7bd46f43464b19f5dd47ac9eec6235`。

最终prepare的另一个已核对缺口：BootObjectRouter当前只允许Committed handoff，Armed调用
committed_fact返回StalePermit；MemoryControl最终观察也只接受Revoking，Prepared返回WrongState。
不能只放宽这两个检查：handoff普通release会将Armed推进Vacant/Retired，control普通release会
清除Prepared绑定和profiles，届时原未移交registry的后续收尾将失去匹配事实。后续必须把最终观察
关闭与原owner事实的保留/消费一起设计。当前trace只定位到首个published final prepare；按代码
iterator顺序该场景先prepare MM，尚未增加更深只读观测来断言具体首个拒绝分支。


v36同镜像正常回归`audit-seven-v36-generation-final-release/`通过：7次D130 detach、829页
真实HS semantic scrub、7次最终prepare先于全部最终effect，一轮提交7份Completion、ledger记录
及双方ack。867次true，第868次false，done=true；本次Pending bulk为0。退出断点仍在所有child
Ready后安装。runner `daf33371752dd3d5e2db4df264e9669a58596745db7a82a7fe8856cdfc5e142e`，
observer `4c640be8f820f04f2c94960915eb4efa167de726375fd36af35fa4d83e2b961e`，trace
`f5eab5cf5e7c16aeaf4382db90c1368514f81f1abef318a231dba76f16c214db`，uart
`71f386b0a051d068fbb1cee77868d1c4728e9979ff55fffc771eb9b7491085ad`。
两个v36回归的QEMU/GDB已退出、run.raw已删除；OpenSpec strict与diff检查通过。


## 50. per-root final release 只绑定原 root 回收事实

沿 §49 的审计采用删除冗余输入的方案：PreparedUnpublishedRollbackFinalRelease 不再接收整代
BootGenerationRollbackReceipt，UnpublishedRollbackAddressSpaceClosureDetails 删除其
rollback_digest字段。该字段原来没有与预期整代receipt全等绑定，不能成为混合代root释放依据。
实际关闭证明继续来自原UnpublishedFaultRollbackFact、StartFailed、DetachedAwaitingScrub完整
closure、空root/ASID和quiescent HandleTable。AddressSpaceClosureFact编码换为v2域，保留两种
closure kind；不添加替代receipt或兼容入口。整代materializer计数、inventory/source rollback
操作及其digest保持原契约。

unpublished final-release保留原draft输入适配，并增加ledger-derived terminal root输入适配，
两者只构造同一种原typed plan，经同一effect-free校验。新的适配不重建BootRootLaunchDraft，
必须核对原Aborted StartPermit的Process/LaunchOperation/LaunchAuthority，以及exact root的
context/epoch/layout/fault和终态lifecycle真值。commit仍在原gate中重验后关闭实际资源。
混合代caller、非零status的精确准入、全root最终plan联合预检，以及MM剩余owner终态事务继续
接线；未使用新入口的production路径不能被视为已经获得完整混合代Completion。


materializer两处在最终effect前保留原source lease epoch、bundle digest和rollback digest非零
检查，删除的只是为了per-root输入临时构造的整代receipt。925项kernel host、真实PM清理fixture
与formal51完整host/cross/ELF/debt/signed raw-image门通过；fixture验证scrub前拒绝、完成后两种
输入prepare成功，错误authority/launch/thread/layout身份拒绝，prepare不生成Completion。
fixture中的HS receipt仅为host模型，不代签真实HS执行。最深退出调用链仍为231,328 bytes，
Thread/idle栈保持256KiB，不为降低单帧另加拆分或暂存实体。

最终源码冻结为`audit-seven-v38/`，kernel
`2599acb17aaab8d667c1fe98ae187bbc577240ebc00fe091e9df8b64aedb71ea`；boot/profile/七根ELF与v36
相同。raw `7a4b0e232b593a6bff6cb0ede240594d8d30c9fa375a6853e65b77083436e380`，provisioned
`a707698b0f676aaa743bbece686a769f065f0579c54f5da727f1957fa0d509a5`；受保护前缀逐字节不变，
摘要`9da1ea3727d8ae7fcf6f6c2d19d1c9ab9d1e4b29357753f9b6c92b0436e5838f`。
formal50/v37是补回aggregate检查前的中间产物，不作为最终源码证据。


v38同镜像正常回归`audit-seven-v38-generation-final-release/`通过：7次D130 detach、829页真实
HS scrub、7次final prepare先于首个最终effect，一轮提交7份Completion、ledger记录及双方ack。
867轮true，第868轮false，done=true，Pending bulk为0。runner
`b8a7d5ae482952eea9df322f29f906635cfc22619155a5577b181626a55cb80b`，observer
`eed6bcdd4e7eaa8cf3f7829ba0adac20592ac4c893720f5f52bc9b81fa478e2c`，trace
`6d2699a9e07cc1fc886c200b0fb6f5147188cd680deb8e14a58ce1f4ff856086`，uart
`2b8673892335ca5de15d4fdfdc9ba44c474dbf3ae6e8f7edac7292756da259f1`。
该回归覆盖closure v2对原published路径的影响，不作为尚未接入runtime的新terminal adapter证据。
QEMU/GDB已退出，run.raw已删除；OpenSpec strict和diff检查通过。


## 51. 混合 root 集合联合 final release

沿§50接通runtime。原短生命计划数组同时容纳PublishedD90和UnpublishedRollback两种既有
lifecycle token，遍历完整canonical root set；未启动root必须从原ledger journal取得完整rollback
fact，不从materializer重建draft。两类lifecycle计划、ledger目标槽及跨表Buffer/Device引用数都
在首个最终effect前预检。commit先取ledger身份确定的PM，再按原root index处理其它root；PM
关闭所有child StartPermit observations之后，child才回收permit槽。没有新持久cursor或第三种AS
closure。原256KiB栈保留，formal54最深退出调用链仍231,328 bytes。

ledger的非零StartFailed准入只扩展到已记录相同TerminationFact、从未StartCommit、原journal为
RolledBack且fact与root/view身份全等的root；Completion里的fault_closure_digest还须与原fact
全等。原PM StartFailed特例和materializer回滚入口保留。提取原Completion校验为只读函数，写入与
最后ack观察共用；错误status、started bit、缺失journal或已有目标槽都不能被新路径绕过。

最终完成观察从started集合扩展为完整canonical root set。它只读取原termination、Completion和
双方ack，不解析已回收的lifecycle槽；任意部分Completion集合都不是合法idle边界。这仍只表示
root集合闭合，不表示generation owner已退役。未Ready MM的Armed handoff/Prepared control、
原未移交registry/materializer，以及materializer-owned StartFailed root的混合收尾仍需后续事务。
它们的原绑定不在本轮被清除；联合预检失败时不提交任何root Completion。

925项kernel host与formal54完整host/cross/ELF/debt/signed raw-image门通过。原真实PM清理fixture
补充实际PM final close后再finalize child，验证两个permit观察先关闭、child非零status准入、错误
status/缺journal/started bit拒绝和精确重放ack。fixture中的scrub receipt仍是host HS模型。
formal52因target cfg重复import失败，已移除重复项。复核又删除unpublished分支内残留的重复
ledger ack，统一在公共尾部执行lifecycle ack→ledger ack；最终源码证据使用formal54/v40。
v39两次观察脚本分别在符号匹配、MM用户恢复时机断言处退出，均未注入PM退出；Rust v0符号
已按实际ELF匹配，Ready观测改为原commit_mm_handoff_ready_into的真实返回。MM Ready先唤醒PM，
不能等MM自身恢复才认定可截住下一根Start之前的用户ecall。


最终源码冻结为`audit-seven-v40/`，kernel
`9f862266c40b6c181a2ba4f83678b1f604df35301cc14f1e6c494e5fc76dd981`，boot/profile/七根ELF与v38
相同。raw `83179e75c0f85afe0bc691050863b27a731cd19ef8495f245715149a1f4b12f3`，provisioned
`018e2c5bc81b1de686e7d53bd0472491d5b4bb33994427577d300ed95b011d9c`；受保护前缀逐字节不变，
摘要`e7a9b4caace6b98b53a96e6ee8c9e34d70d10c03763148cb7ac464de7aaadd22`。


`audit-seven-v40-pm-after-mm-ready-final/`真实QEMU通过：在原MM handoff Ready提交返回后、
下一根Start之前的PM用户ecall注入唯一ProcessExitDeclare；MM Start一次、Ready一次，其余五根
未启动。五份原typed fault rollback返回、两个published AS detach、829页HS scrub的
request/response身份逐项匹配且resident/backing元组唯一；退出期间无transport重复关闭/清零。
7次final prepare先于所有最终effect，实际返回2份PublishedD90和5份UnpublishedRollback
Completion，分别进入对应ledger记录与ack，lifecycle ack共7次。834轮true，下一轮false且
progress_done=true，无用户恢复、无fatal stop。原整代owner尚未退役，不能据此宣告完整generation退出。

runner `dd16b2ee73e3553de7c7353c52d16f4891565f9ec71f7123f21201a9d12f2a85`，observer
`34d1c728baadedf2ddda326389b7e4c831030016cd1504fbc79dab8f2907d565`，trace
`e8f0c565077507ab84cfe7681377ba1b2b8e12d83c136e0b5c13d13f2d1fab4d`，uart
`e06148bf1fb72e3d6452cf6e7467c17fea82edbd19c43812044c71c80425a421`。
trace中宽名称匹配的progress_generation_root_final_release marker包含Rust迭代器实例，9次不是
9轮最终提交；最终预检/commit/ack证据来自精确方法名的35条事件、7次typed Completion返回及
外层progress结果。正常全Ready回归仍使用独立的原完整observer。


v40同镜像正常回归`audit-seven-v40-generation-final-release/`通过：7次detach、829页真实HS
scrub、7次最终prepare先于全部最终effect，一轮提交7份PublishedD90 Completion、ledger记录
和双方ack。867轮true，第868轮false，done=true；Pending bulk为0。runner
`eb8786ff4e75ad5472fa37364be492d8071f07b69a03218f65a50e90254b8245`，observer
`ec9590fd8d4cbb947a0eaa98bdf4b73413562d5364ac392a880dfaa7d8e9e101`，trace
`c42b30eb7f9ff7198cb7be1fe42f3d41022be7dea07554e5376ef549896289f2`，uart
`ab0556638dc2a6f42fdee5751c4640500e464fd7869daef068c81d7ae5ddc55e`。
两个最终v40回归及此前v39失败观察的QEMU/GDB均已退出，run.raw已删除；OpenSpec strict与diff检查通过。


## 52. pre-Ready 原 registry 退役并入 root final wave

按已授权的推荐方向实施。MM 未 Ready 时，原 MemoryObject namespace 由 materializer 持有；
Armed handoff、Prepared MemoryControl 和 import window 保留同一次启动的绑定。transport
Closed 与 semantic scrub 完成仍不能单独清掉这些 owner。选择在已有混合 root final wave 中
增加一个短生命、不可复制的 registry retirement plan，不增加持久阶段或第三种 AS closure。

首个最终 effect 之前，从原 materializer 重算 registry/transfer digest，逐根完整比较 ledger
materialization receipt，核对原 MM StartFact、完整 TerminationFact、唯一 handoff/control 附件和
Closed window binding。若 Ready 曾 prepare import、但在窗口 scrub 时重试，原 staged token
的完整身份也须匹配。router 只借用这个计划，允许同一个 MM 的唯一 Armed/Prepared 最终观察；
普通 published 路径仍分别要求 Committed/Revoking，不开放通用的 Prepared release 准入。

所有 root 的原 typed final plan、ledger 槽和跨表引用数预检完成后，继续先提交 PM，再按
canonical index 提交其它 root。MM 最终关表消费 handoff/control 绑定时，计划保留原始身份。
全部 Completion 和双方 ack 完成后，在同一不可失败尾部消费 optional PreparedBootMemoryImport，
调用 trusted gateway 的 retire_import，清理原 materializer registry 并进入既有 Retired。
不重建 Armed 事实，不提交 MM Ready，不把 root 集合完成代签为所有 generation owner 已退役。

materializer-owned StartFailed roots、正常 post-Ready owner/inventory 收尾继续拆分处理；2.4 不勾选。
Thread/idle 栈保持 256 KiB。formal55 的最深退出调用链为 231,328 bytes，无需单帧压缩。

复用真实 MM loss→PM loss host fixture，先验证 Armed exact prepare 拒绝，再调用原 terminal
window progress 完成 close/scrub 到 Closed；这时 wrong exit/control 分别拒绝，exact prepare
成功。没有伪造 Completion，也没有跳过 root 最终关闭去调用 owner commit。staged candidate
的 retire 消费尚无独立实测覆盖，当前 fixture 与 QEMU pre-Ready 场景都没有先进入 Ready prepare。

formal55 完整 host/cross/ELF/debt/signed raw-image 门通过；追加测试后的 host 全集 926 项通过。
冻结输入为 `audit-seven-v41/`，kernel `502cb5cdd33d8ca38d8fb8128175234ded493d0a8ed9df26b06c37fd1215d6e0`，
raw `472875ad0b39ed3015b2f9c3c171d9f9702d8f514c31b91d4523cf14ae25b03b`，
provisioned `5ad006e6b7337bc83c1caaec1a229405301e2afba21abacd879622f37513e079`。provision 仅写非保护数据区，boot slot
前缀逐字节不变，摘要 `25e3cea62c80228637acedfa7e6bef160555e9b6b6f2876ccb1929a446977c26`。

`audit-seven-v41-pm-pre-ready-registry-final/` 实际 QEMU 通过：唯一 PM 用户 ecall 在 MM Start 后、
Ready 前声明退出（Start=1、MM Ready=0）。原 transport 整窗关闭一次、49 页 HS scrub/recycle，
五份原 unpublished fault rollback、两次 published D130 detach、829 页 semantic HS scrub；
全部 878 次 scrub request/response 身份匹配且 backing/resident 元组唯一。原七次 final prepare
先于最终 effect，返回两份 PublishedD90 和五份 UnpublishedRollback Completion，原 ledger
记录与双方 ack 各完成七根。只有这 35 条事件及七次 Completion 返回后，原 materializer 的
commit_terminal_registry_retirement 才进入并返回一次；884 轮 true 后下一轮 false，
progress_done=true，无 fatal 或 PM 退出后的用户恢复。这个返回与同版本源码的 Retired 尾部
一起构成原 registry 退役证据，不是通过修改内核状态或写入完成标志得到的。

runner `322e23cf2fa448f190df595a0abe27e7f4d45e91a7bb6221936977a4aeca083e`。
observer `c14a7fc0d9605ccd9bcf2386ea57715eae359a6c0e81936404ee1b8008d8ad02`。
trace `1444af09225baaa66cc595cee4658b07af0d66fab6461f1f1b36e9bb923b1b4f`。
uart `89d949754b37eb5934c342a29b60e314913c863425799226810b9730cbc8d032`。

正常回归观察器首次在启动 QEMU 前发现 revoke_dma_window 已被本次 ELF 内联，因缺失符号退出。
观察点改为实际调用它、返回同一 Result 的 revoke_custodian_dma_window；未修改 guest 或生产代码。

同镜像 `audit-seven-v41-pm-after-mm-ready-final/` 回归通过：MM Ready 真正提交后、下一根 Start
前的 PM 用户 ecall 退出。2 次 detach、829 页 HS scrub，无重复 transport 关闭；2 份 published
和 5 份 unpublished Completion/双方 ack，834 轮 true 后下一轮 false。post-Ready 沿原
Committed/Revoking 路径完成 root 集合，未调用 pre-Ready registry retirement。
runner `3e341caee2a7e6811025bf96375070580d5bb659b9f357bcc0e5fb7ef5356dde`。
observer `5113dfa2840b7873f8f553a02717b14e286ec1d9437efabe9afdb73f15eeeb56`。
trace `dc956a0ed8d07470e57673e784f763ed7785b9d205b97338029172a242d4408c`。
uart `622f9623b15d0efe855b5397fdba9ed2be2d8064e934e011c5600916ffbf59e0`。

追加 router 定向 host 测试通过：无原 plan 时 Armed/Prepared 最终观察拒绝；借用原 plan 后
exact MM 成功、wrong exit 拒绝；通用 published release 入口仍拒绝这两个 pre-Ready 对象。

同镜像正常全 Ready 回归 `audit-seven-v41-generation-final-release-r2/` 通过：真实 Device
关闭/解绑/receipt、7 次 D130 detach、829 页 HS scrub，以及单轮 7 份 PublishedD90 Completion
和双方 ack；7 次最终预检先于全部最终 effect，867 轮 true，第 868 轮 false，done=true。
runner `4b8a21ba2baf2a63809fba9997b5eb5ab3a08641f765b02fd0e66f2b8515393c`。
observer `dec8cfa2cdeafef42334388c16e51449c94bf9f8ff6385e2a2a5b10800ad8503`。
trace `27ab84c0b0767642ad73da1e95b2e9e318282b7ba4970b695e272f46552f1188`。
uart `6c8c333e04408dd1ff8db7832d0a24855c44802c267ea4d57f4170f08db46b53`。

本轮三个 QEMU/GDB 均已退出，临时 run.raw 全部删除；首次正常 observer 的启动前失败目录
也只保留脚本和反汇编。OpenSpec strict 与 diff 检查通过。

下一独立切片的只读定位：post-Ready MemoryControl 仍保留 Revoking，handoff 保留 Committed；
单 Device 回收后 DeviceGenerationOwner/session 也尚未提供整代 terminal 消费。ledger 的
prepublication clear 不能用于已完成 root 集合；boot/resident wrapper 仍保留 generation 和 key。
下一步先核对这些原 owner 与 inventory/source 的终态契约，再设计同一个 terminal owner gate，
以原 Completion/双方 ack、Device/interrupt 终态和实际 resident 页集闭合为前置。不能逐个清字段
来拼出完成状态，也不能从 wrapper 尚不可重初始化直接推导“必须支持下一代启动”的新需求。
这些事项不进入本轮实现；正常 post-Ready owner 收尾与 materializer-owned failed roots 分开推进。


## 53. Ready MM 的 MemoryControl 最终退役

重新核对 D127 与启动/关机规范后，区分“旧 authority 不再可用”和“guest 内可重新初始化”。
D127 明确要求 Ready MM 先 Revoking，pager/device/layout closure 后 Retired；同代不替换 MM。
source lease 在 RootsMaterialized 前已完成外部 release。Frozen inventory 与 ledger 中保留的
provenance 不是仍然开放的 source lease；machine reboot 也不要求把 guest wrapper 清空来复用。
workspace restart 的 G-stage/resource 安全复用需独立实现 HiveBase 授权，不能从 initialized
没有复位直接推导出来。§52 末尾的 owner 定位按此边界收敛，本轮只完成 D127 明确的终态。

复用原 root final wave。在首个最终 effect 前，从 ledger 取得原 ActiveMemoryControlFact
和完整 MM TerminationFact，重新比对 lifecycle、Revoking 的完整绑定和原 canonical DMA/Bulk
profile journal。保留原 fact 即可，不新增 retirement receipt 或持久 phase。MM 最终关表仍只
关闭 observation、保留 Revoking。所有 canonical root 的 typed Completion 和双方 ack 完成后，
在同 gate 不可失败尾部清原 profile journal，进入现有 Retired；旧 handle 永久 stale，普通
release 无权执行此转换。pager/Device/layout/AS 的物理闭包由外层实际 root plans 和此前
barrier 证明，leaf preflight 只验证 owner identity，不把它宣传成独立资源回收证明。

pre-Ready 沿§52 原 registry 退役；Committed handoff 与 ledger 审计事实保留，不清初始化标记，
不加同代 MM replacement 或下一代 guest reuse。Thread/idle 栈维持 256 KiB。

leaf host 测试通过：Prepared/Active/Vacant 拒绝；Revoking 下错误 epoch/profile/termination、
原 binding count 漂移和非空 profile 缺失均拒绝。成功路径使用实际非空 DMA 与 Bulk profile，
证明 ordinary release 只保留 Revoking，commit 后原数组/计数清空且 slot Retired，重复准入及
重新 mint 均拒绝。leaf 测试不伪造 Completion，物理闭包仍由实际外层 QEMU 证明。

formal56 的完整 host/cross/ELF/debt/signed raw-image 门通过：926 项非镜像 kernel host，加上
实际签名 raw-image 语义测试 1 项；追加的非空 profile 定向 release 测试通过。Thread/idle 栈保持
256 KiB，最深退出调用链仍 231,328 bytes。冻结为 `audit-seven-v42/`，kernel
`a05cf569ae920898f51438674097bd5d033203c2ddf1d8a32af16a7bd58c1676`，raw
`e93c0fe4380049e80b444d8f23dbab772e4672b5d9328b1a3feed0d7a8ff3f3c`，provisioned
`ebb50f3e8165fc8da2ce7f6f0da4a9879687b3a1ad0980068af900bd05029ee4`。非保护数据区 provision 后
boot slot 前缀逐字节不变，摘要 `f056e229131cbca43531decde73d12e6551ac5b7311f0f8b749ea1e1dd411c3e`。

`audit-seven-v42-generation-final-release/` 正常全 Ready QEMU 通过：7 次实际 D130 detach、
829 页真实 HS scrub，7 次 final prepare 先于任何 final effect；单轮发布七份 PublishedD90
Completion、ledger 记录和双方 ack。observer 在原 MemoryControlAuthority::commit_retire
入口断言七次 lifecycle/ledger ack 已完成且 final_order 共 35 条，实际进入、返回各一次。
868 轮 true、第 869 轮 false，done=true。这个实际返回与同版本源码的 Retired 尾部一起证明
D127 终态，不写入内核完成标志、不修改 ledger/PTE/函数返回值。
runner `79a4de3b998779bb2f7e44e3d20bbf41461e103896cc1013c81ca4306c1495f1`。
observer `14aab368e69b9f4e230cc1d6814f8a850cc2358f44382243c0258e1fd7d1f3ac`。
trace `07c95ef68f03af1504f8768d1adae48bc5e543e4deb57770ba8f9eb52d625f1e`。
uart `6ebe7d6649c5fbb1e2d80908bc01ac2cf0b67128634b9b45283c2c45b477bdf0`。

本次正常回归有一份退出时仍 Pending 的 Bulk Invocation，实际多执行一轮既有 terminal cleanup，
所以比 v41 正常回归多一轮：terminals=bulk_terminals=1；其它 Device/layout/D130/final 计数不变。
observer 原逐阶段守恒式通过，MemoryControl 退役仍在原同一 final wave 内，没有新增 progress 轮。

`audit-seven-v42-pm-after-mm-ready-final/` 通过：MM Ready 已提交，其余五根未 Start；实际两次
published detach、829 页 HS scrub，原 2 份 PublishedD90+5 份 UnpublishedRollback Completion
和双方 ack 完成后，MemoryControl retire 进入、返回各一次。834 轮 true 后下一轮 false，
没有重复 transport 清零，没有 fatal 或退出后的用户恢复。
runner `193606c483ce5db4aa77a22462f3490be11962c2b7214fa9bd19a9d137306115`。
observer `4192c778ae515532d6cc4f9ead2f4ddb666c651a967a786487e48d248f0e92d5`。
trace `7d9d800c577663d26ab780557b0854bcd51f4afb01abed2ef48d357023915596`。
uart `a4f80034b8af04d43a24261710380135bde8f58044bacc4fd44c973e03c9c97f`。

`audit-seven-v42-pm-pre-ready-registry-final/` 回归通过：MM Start 一次、Ready=0；原 transport
close 一次、49 页清零，加 829 页 semantic HS scrub，七根原 Completion/双方 ack 后原 registry
retire 返回一次。884 轮 true 后下一轮 false，沿原 pre-Ready 事务完成，未要求不存在的 MM Ready fact。
runner `d9a69c4cb9b11ed9f826df1b1869587539f6783b6065ea629e750117761bd691`。
observer `a601ad27db7b2d30b31357347a2a14bda8e76dd7780c3fbc2a6f4ec158c4d066`。
trace `282c80afb9282c708ffeeaa76546251b4c23ab5c697419d2085e9581c3d4f0ff`。
uart `5e5ca1f87f446a530def20ed1d90b7a001c23779519078201ae86cdf6f655e96`。

三条 QEMU/GDB 已退出，三个临时 run.raw 均删除；冻结 manifest 的所有文件重新核对摘要一致。
OpenSpec strict 与 diff 检查通过。本轮只完成 D127 已规定的终态，2.4 整体仍未完成。

## 54. MM 启动失败时保留 import-window 的关闭证明

### 裁决与范围

MM StartCommit 失败后，原 unpublished detach 会清整棵 root 的 PTE。这里包括 import window，
但普通 resident attachment 统计主动跳过 transport 页。所以页表已经空了，原 window journal
却仍是 Sealed，后续也无法再用逐页 unmap 取得关闭证明。

按用户授权采用推荐方案：在同一失败 gate 中，先核对原 window 与 root detach 的包含关系、
全部 RO+NX leaf/resident identity 和 transport retirement；整棵 root 只撤映射一次，原 window
消费这次 translation closure 后保存原逐页关闭事实，进入 Closing，等待既有 HS scrub/recycle。
正常 MM Start 的 admission 只做只读预检，不能提前关闭窗口。D130 正文同步此不变量。

Thread/idle 栈维持 256 KiB。这个切片不做单帧压缩，不为暂存证明增加长期 owner。

### 实现与验证

实现使用原 `retirements` 和 `closed_pages` 数组，只增加同一 gate 内的窗口计划与临时逐页
witness。计划绑定原 projection、root、ASID、target harts、leaf count/digest，提交同时核对
原 window 身份。没有第二次 unmap，也没有新公开 ABI、长期 owner 或 AS closure kind。

先加真实 materializer 失败断言，旧代码实际得到 Sealed 而失败（`/tmp/scriptos-mm-start-failed-window-red.log`）。
修复后同一 fixture 验证：closure 只增加一次、window 为 Closing、StartFailed 原因与 PM Live
状态保持。错误 backing-operation receipt 被拒绝，一次 HS 可重试响应后仍返回原 request，随后
原两页都完成 scrub/recycle 到 Closed；这部分通过 cfg(test) 借用原窗口调用既有机制，没有新增
生产清理入口。相邻 window fixture 验证错误 resident、越界页、错误 projection 拒绝且 Sealed
保留。两个定向测试通过；旧正常逐页关闭也走同一 RO+NX/identity 只读检查。

formal57 的 host/cross/ELF/debt 与实际签名 raw-image 门通过：926 项 kernel host 和 1 项
signed raw 语义验证；最深退出调用链 231,328 bytes，Thread/idle 256 KiB。复核后删除没有调用者
的 abort 接口，formal57-r2 完整门再次通过。该次源码清理改变了 kernel/raw 摘要，因此最终输入
另冻结为 `audit-seven-v43-r2/`，不拿清理前镜像代签。

最终 kernel SHA256 `755a76e6e8a7581c1b1626f9811f5d3f45c2ae98079c8f9ff0d3aff565d07d68`；
boot `a8bb9eb170098cc5bd9082a5ab3281f5084a8ac7cd301dc54a8653775d58d025`，
profile `5c857dd0e492651d8c579de5276c52c58218bfa586f551ae740576c7365af14a`。
signed raw `1a7b6ddf1bb3e63b16197637cb82fce092ad032bc4ed6831e67f12ae40c133e0`；
provisioned raw `5b07cc0754bf4e289e9843a1b8d1bd8f617cc820071da90e460495c0a1adc4b5`，
其 boot protected prefix 逐字节保留，摘要
`4e5627e84665df6b6762be18df24d1b0156e6a841457f41c82cafde8d1ff00c6`。

清理前 v43 的 pre-Ready PM exit 回归已通过：MM Start=1、Ready=0，49 页 window 和 829 页
semantic scrub，七根 Completion/双方 ack 后 registry retire 一次，884 轮 true 后 false。
最终 v43-r2 同一场景也通过：MM Start=1、Ready=0，49 页 window +829 页 semantic HS scrub，
五份原 unpublished fault rollback，七根 Completion/双方 ack 后原 registry retire 进入、返回
各一次；884 轮 true 后下一轮 false，无 fatal 或退出后的用户恢复。最终 frozen manifest 复核
一致，当前构建 kernel 与冻结文件逐字节全等；两次 QEMU/GDB 都已退出，run.raw 均已删除。

这条 QEMU 回归覆盖正常 MM Start admission、共享 detach 机械原语和既有 pre-Ready 退出路径。
MM StartFailed 新路径本轮只有真实 materializer host fixture 证据，尚未取得其 QEMU 整代闭包。

runner SHA256 `463e01486f9c8ebcbce5b583574c81777bdad53537a53aebe5e5e5a1bdf52a80`。
observer SHA256 `b4afc2c51057b57bb79a4112b93f42a52364d65e48fec5e73aca22c0614075f4`。
trace SHA256 `8c4cbdaa12754d0d25a60a4ac4a1d8592b1dce88c37133c8c540a395ecf7c360`。
uart SHA256 `a4fb91f39e55ab4bc910c7931e1c967f44534c5b4130e9a22dd62213f73038d1`。

OpenSpec strict 与 diff 检查通过，2.4 整体保持未完成。

### 独立债务

MM StartFailed 的 fault rollback 目前仍由 materializer 持有。后续应在原 lease 消费点移交
ledger 的 RolledBack journal，并补齐该失败身份的 idle scrub 与 registry retirement admission。
不能事后复制一份回滚权，也不能把已 Live 的 PM 送回整代 prepublication rollback。该项和真实
MM StartFailed QEMU final-release 验收单独推进，2.4 不勾选。

下一切片的 QEMU 触发候选（只读审计，尚未运行）：PM 先 Ready，再经正式零 spec WaitMany
等待到原 `freeze_now + launch_timeout_ticks` 之后；唤醒后用 fresh Clock::Now 生成尚未过期的
invocation deadline，再提交原 MM StartPermit。当前 profile 的 launch window 是 300,000,000
ticks。这里要区分 invocation deadline 与封存的 launch-authority expiry：前者过期只会入口
拒绝，后者在真实 StartCommit 重查时过期才产生 StartFailed。无需改 kernel fact/PTE/return，
也不需要为失败验证新造一套 authority；实际调度可行性与终态仍待 harness 验证。

## 55. MM StartFailed 的原 ledger 归属与最终退役

上一切片已经保留 import-window 的关闭证明，本轮继续原失败事务。按用户授权采用推荐方案：
MM 原 lease 在同一消费点交给 ledger 的 RolledBack journal，窗口与普通页沿现有逐页 HS scrub
推进，原 registry 等全根 Completion/双方 ack 后退役。短生命计划中用可选的原 Armed/control
绑定区分已启动与未启动 MM；没有绑定的计划不能放行这两类 handle 的最终观察关闭。

这个方向不增加公开 phase、AS closure kind、回收 cursor 或第二 registry。PM 已 Live，仍走
原 PM D90；PM/prepublication materializer rollback 保留原所有权。Thread/idle 栈保持256KiB。

### 实现与 host / ELF 证据

失败提交复用 `commit_terminal_root_fault_rollback`，消费原 lease 后只由 ledger 持有证明。
身份预检同时核对原 launch draft、root seal、ledger/lifecycle termination 和 window seed；
Closing/Closed 的空 phase 本身不授予权限。生产扫描按 ledger 的 MM role 选根，因为失败 MM
没有 handoff attachment。最终 registry 计划仍在全部 root effect 前准备，Completion/双方 ack
之后消费，PM 原 published D90 与其余 unpublished rollback 共用既有 final wave。

真实 materializer fixture 验证：原 lease 不能二次消费；错误 termination 拒绝；HS Retry 和
stale receipt 不改变原 window journal；两页经生产 progress 清零到 Closed；失败 registry
计划不授权 handoff/control 关闭，也不提前写 Completion/ack。完整 formal58 门通过：926 项
kernel host、signed raw 语义测试及 host/cross/ELF/debt 门。最深退出链仍为231,328 bytes，
Thread/idle 预算256KiB。全量门曾发现误改正常 Prepared control 测试的状态预期，已恢复原
WrongState 后重跑通过；这不是生产语义变更。

### 冻结构建与运行证据

最终构建：`target/c3-test-generation-20260907/audit-seven-v44/sha256.txt`。
kernel SHA256 `069f2e5f94d02a8fdd8c9d7d287a5506c91c2d42affcb65436aa7cdd60fc6635`。
signed raw SHA256 `f56a4719b57be1f1015f3c9d872ae8284631bdbc2a27636b970a04559d508f76`。
provisioned raw SHA256 `0e5fb307c1adfad17b10f83306287acd204ce3159a3e6f1d3ada9421d05f0180`。
受保护 boot prefix SHA256 `5923e48e932d6cae0abc624b160d1036fda268fbc284ed22420cb4c968cd0ea2`。

同一 v44 的原 pre-Ready PM exit 回归通过：MM Start=1、Ready=0；49 页 window 与829 页
semantic HS scrub，五份 unpublished rollback、七根 Completion/双方 ack，原 registry
退役进入、返回各一次。884 轮 true 后下一轮 false，无 fatal 或 PM 退出后用户恢复。
证据位于 `audit-seven-v44-pm-pre-ready-registry-final/observations.json`；runner SHA256
`5618d556a07ee24d0d1f821d0d24de8731e89175dadba5c5a888f9ff75ba38c0`，observer SHA256
`ffdebbb03d62164546b4034075e106b5d7d08566907dabd6c0fe6429e40bcfaa`，trace SHA256
`6b889888f93448d0c07436c440520561e53db6e0032410dce0d85e68ec81aae7`。

MM StartFailed QEMU r2 通过。PM 在 Clock::Now=1,156,062,850 ticks 时发出零 spec WaitMany，
等待到1,456,062,851 ticks，实际返回 DeadlineExceeded；fresh Clock::Now=1,456,320,490 ticks，
以此加10,000,000 ticks 作为有效 invocation deadline，提交原 MM StartPermit。真实启动重查
产生 DeadlineExceeded；failure commit、原 root window detach 各一次，MM 没有 Ready 或
published MM D90。随后从原用户 ecall 提交 PM ProcessExitDeclare。

实际回收：49 页 window、829 页 semantic HS scrub，共878个唯一 backing/resident tuple；
六份 unpublished fault rollback，一次 PM published D130 detach。七个 final prepare 均先于
所有 final effect；一次 published final release、六次 unpublished final release，七根
Completion/双方 ack 后原 registry retirement 进入、返回各一次。880轮 true 后下一轮 false，
正好对应878页清零、一次 PM detach 和一次 final wave；无 fatal 或 PM exit 后用户恢复。

证据目录：`audit-seven-v44-mm-startfailed-final-r2/observations.json`。
runner SHA256 `cc1d91e38864ebfdca46d6c6ff829ffb8607cce4e0a3e0904f81cccf8b294c5a`。
observer SHA256 `250cde4e91f1b05c65de5d3264ba4ca6008b7c72dec1f7c0b49688095e7cd6e7`。
trace SHA256 `152ca64149f421cc7c4b7da8b444e4b3d77373ff95f744413c9ed3210433c6fb`。
uart SHA256 `56cb16d3b1462703b4bf5549884cdc01d24b327e0181943764f93da542e95b10`。

第一次 harness 在用户态读取内核地址失败，尚未发出故障请求，不计作内核失败或成功证据；
r2 将内核身份观察移到真实 SRET 前，用户态只核对原 syscall 地址和 satp。只在真实用户
ecall/返回地址之间写入下一项公开请求；没有修改 kernel authority、PTE、TrapFrame 或内核
返回值。两个成功场景和第一次探测均已退出 QEMU/GDB，run.raw 已删除。

### 边界

本切片关闭§54留下的 MM StartFailed ledger/scrub/registry 债务，2.4整体仍不勾选。其它故障
场景按原验收矩阵继续。不能仅因 ledger 保留 receipt、initialized 或旧待办注释，就新增
所谓 generation retirement API；历史事实不是存活 lease。Audit admission 的 WaitSource
按既定契约留至整代 reboot，guest 重初始化与 HS reset 仍是独立边界。

## 56. required-root 先终止后的 PM 终态入口

### 已定位的问题

§55闭合从PM发起的回收及MM StartFailed，不代表ordinary root自发退出已能进入同一整代事务。
本轮从冻结v44出发，在Audit真实CollectingReady后，把它下一次公开Drain请求替换为公开
ProcessExitDeclare。原ordinary跨栈尾部完成后恢复了PM，随后PM的真实user ecall在formal入口
停止；没有PM D90，也没有整代progress。原PM classifier只接受Active，MMStartFailedPm特例
又要求MM确实启动失败，因此ordinary root已把代置Unhealthy时，真实PM退出入口不可达。

### 推荐裁决（按用户既有授权实施）

PM仍凭自己的真实ProcessExitDeclare产生ExitDeclared/ProcessSelf事实，保留原Root或
AuditCapacity首因。把现有内部MMStartFailedPm终态路由收敛为PmTerminalOnly；准入必须来自
原ledger完整published-health、原canonical PM StartFact/receipt与当前lifecycle execution，
PM尚无termination、source release已完成且代确为Unhealthy。MM StartFailed仍重用原更强的
failure绑定。普通Active调用不开放，普通/MM不得降格为PM，PM barrier之后一律拒绝用户恢复。

不新建通知handle、公开phase、第二owner或回收游标；继续使用已有PM prepare→idle commit→
整代continuation。r3补录确认PM恢复后的真实请求是Clock::Now；Audit ledger termination已提交并返回。
因此PmTerminalOnly对非ProcessExit的user ecall在任何子分发前返回ProcessExiting和三个零结果，
不读取用户descriptor、不执行Clock/Wait/capability。PM原request_deadline错误分支调用
fail_after_ready，自行提交ProcessExitDeclare；不向用户态注入PM退出。硬件真实fatal继续走
原PM Fault/Kernel D90，而不是编造ExitDeclared。MM失败的原始错误回复仍保留原termination
状态，不改成通用拒绝。Thread/idle栈保持256KiB。


### 验证与证据

三个 ledger 对抗测试验证 Active/非 PM 拒绝、Root/AuditCapacity 首因不变、health/receipt/
首因不一致及 PM 已终止拒绝。formal59 完整门通过：929 项 kernel host、signed raw 语义测试
以及 host/cross/ELF/debt 检查。最深退出链231,328 bytes，Thread/idle各256KiB，runtime预算240KiB。

冻结清单位于 `target/c3-test-generation-20260907/audit-seven-v45/sha256.txt`。
kernel SHA256 `e2f9a8405c1a0dae4c6735e003d1e610bc6aaa141dd20e923e19cbcf3fb9311b`；
signed raw SHA256 `e33d662acd19042ac1216077acb203dd569e67e5bfb142102c4de5b72321e253`；
provisioned raw SHA256 `1031190318189171b0f05de2768e63a85c4880539fc8374945e2f366a81357df`；
受保护 boot prefix SHA256 `c8acb7b99b18fcca6e69acf79b75acf9368fbba33d625ec88a51132748b6c1f9`。

负向依据是 `audit-seven-v44-audit-self-exit-r3/observations.json`：Audit ordinary ledger
termination提交并返回一次；PM下一条真实Clock请求在旧classifier停止，没有PM D90。
其runner SHA256 `ef4ce6b86617116c7e83dc888b31f3179fe07927dcc67cb5c16850e23298c24d`，
observer SHA256 `8f86012e8acde67b76f66451424f0adf9466f6f12f71a50c18528ddb8b46062b`，
trace SHA256 `0c207d7a4793ada2f0354de2252192be589332697533b2d6e6efe1fb67f29164`。
早先r1因符号不可见未启动QEMU，r2错用被inline的hook，均不作为提交次数的证据。

正向 `audit-seven-v45-audit-self-exit-final/observations.json` 通过。只在Audit已Ready后的
真实用户ecall把Drain替换为公开ProcessExitDeclare（status=7、reason=1）；没有改写PM寄存器、
PC、内核authority、PTE或返回值。Audit source/idle各一次、原scratch在PM恢复前全零；
PM原Clock请求实际返回 `[15,0,0,0]`，Clock backend零调用，随后原错误分支自行发出
`[2,15,4,0,0,0,0,2]`，即ProcessExitDeclare（ProcessExiting/Deadline）。

PM、MM、Audit三个已发布root完成D130，四个未启动root完成原fault rollback；829页semantic
HS scrub的请求/响应和唯一backing/resident身份均相符。七份final prepare先于全部effect，
三次published和四次unpublished final release、七根Completion/双方ack后，MemoryControl
retire进入和返回各一次。835轮true后下一轮false；无fatal，PM barrier后无用户恢复。
runner SHA256 `12a1c73a1c5dd78665c9175a8ab33e2800d4b59fa195334feb8e822ded6f7053`；
observer SHA256 `9cb821c632cf8b587bbe8ee06bfabbc2a0e611523d1598b334c1cbaa0bfb79e6`；
trace SHA256 `ee4e838733083faca0b30496ca4eac26f150921cb3363e1dc44aa14e1a8eccbf`；
uart SHA256 `106a900ca8e8ca8f0c372a57dfbe3c64345ca20d69eb646e2e813d5fa35ac827`。

同一v45的 `audit-seven-v45-mm-startfailed-regression/observations.json` 回归通过：公开零spec
WaitMany越过原launch期限，fresh Clock和有效invocation deadline提交原MM StartPermit；
真实StartFailed回复仍是DeadlineExceeded=8，失败提交/root window detach各一次。此独立回归
随后明确注入公开PM Exit，不混同上面的PM自然退出。49页window与829页semantic HS scrub、
一次published和六次unpublished final release、七根Completion/双方ack后原registry退役一次；
880轮true后下一轮false，无fatal或PM barrier后用户恢复。
runner SHA256 `9d505ad8fafb4f591ab503087470003fba62b9e525a508237bc06b1a0ac80c7f`；
observer SHA256 `7c2cf67a45a87053276022fb214b6902ea2bc5cc8169a7e0a779f703eef92fa1`；
trace SHA256 `ebc098339efb71e8f4f043993f06c47bef61e685b30e87931898980cb87d514a`；
uart SHA256 `05eabef6ce30dd32930e84226019d2b98ca3a338ce63b51080556cbfd965470b`。
两次运行均已退出QEMU/GDB并删除run.raw，保留原冻结输入与观察证据。

### 尚未代签的范围

本轮证明启动期Audit self-exit及其PM自然终止链，不代签全部ordinary Fatal/ReadyFailed、
MM自身终止、七根全Ready后的Audit死亡调度或Audit容量耗尽运行矩阵。硬件fatal的PM身份
准入已经复用同一证明，但仍须相应真实故障运行。2.3/2.4/2.7/2.8整体保持未完成；相关缺口
继续按原切片验证，不新增generation owner或用历史receipt代替存活资源判断。


## 57. 零地址用户取指故障不应升级为内核停机

### 实际失败与最小修正

§56之后继续验证ordinary硬件fatal。在冻结v45的Audit真实Ready后，仅把原用户PC改为0，
其余寄存器、kernel authority、TrapFrame与PTE保持原值。硬件实际报告`scause=12, sepc=0,
stval=0`，但在D90前进入formal_runtime_stop；source/idle/PM退出均未发生。
证据保留在 `target/c3-test-generation-20260907/audit-seven-v45-audit-fetch-fault-final/trace.log`，
此命名来自预期正向runner，实际结果明确为负向，不算最终回收通过。

根因是`formal_trap_hardware_matches`在精确CSR/frame比较之外，多加了`read_sepc()!=0`。
[RISC-V Supervisor ISA](https://docs.riscv.org/reference/isa/v20260120/priv/supervisor.html)将sepc
定义为被中断或触发异常的指令地址，不以非零作为硬件来源证明。用户NULL跳转是进程故障，
不能因此使kernel fail-stop。按用户既有授权采用最小修正：移除这一条非零判断，继续核对
当前执行身份、全部CSR/frame与source kernel栈；正常syscall的ABI continuation检查仍独立保留。
不增加trap状态、fault种类或单帧scratch，不改256KiB栈预算。

### 单独保留的后续问题

同时进行七根全Ready后的Audit退出探测。第一次harness把启动期出现的unpublished
rollback也断言为“只能发生于PM退出后”，在Audit故障注入之前停止；该次不能证明Audit后续
调度存在缺口。r2仅修正观察器，保留冻结v45输入继续观察。源码确实显示ordinary terminal
successor按Thread slot轮转，Unhealthy普通root的非终态请求会stop；但ordinary无successor时
走独立resumable idle与WaitCore deadline，并不直接进入PM generation teardown idle。
因此“PM仍Waiting必然误入整代回收”的初次子代理推断已撤回。后续只按真实运行拆分处理，
不把调度策略或新PM通知机制混入本次PC检查修正。

formal60完整门通过：929项kernel host、signed raw语义测试及host/cross/ELF/debt门；
最深退出链仍231,328 bytes。正向QEMU与同内核self-exit回归均通过。


### 冻结输入与正反证据

完整清单位于`target/c3-test-generation-20260907/audit-seven-v46/sha256.txt`。
kernel SHA256 `18c3080dc554eaf57a7748ac1b045bff1c5050656354265276dd2552d52504a6`；
signed raw SHA256 `32889ce84946298bf52fcdb3cf69f8a543b6e0cfb017b6cad6293675989792a8`；
provisioned raw SHA256 `7dc19060537998a212771d829240e9575a3f5e0c41e7a4966f7f627aabcf3a1f`；
受保护boot prefix SHA256 `d19e8577849919d522d6a787f695867959dd68807c1cd1fdfe52a38eff712ff9`。
Boot、七根service ELF及profile均与v45相同，当前kernel/profile字节与冻结输入全等。

负向v45现场另保存为`audit-seven-v45-audit-fetch-fault-final/negative-observation.json`，
没有observer exception，确认hardware `[scause,stval,sepc]=[12,0,0]`及D90前停止。
runner SHA256 `da6734b732f77a440b545cffd6d86aaf67f30ad847505ab87c0d53c678440c80`；
observer SHA256 `b46e14709601b574c33194636d12e774e59ffad2f4cfe402d9ee9c37e2d6a895`；
trace SHA256 `8310b704164e85112eb359acbc318fa3edd415e5f3589c02a0e8d978692996b1`。

正向`audit-seven-v46-audit-fetch-fault-final/observations.json`通过。同样只在Audit真实用户
Drain前把PC改为0，原硬件`[12,0,0]`到达ordinary source/idle尾部；D90 ledger提交一次，
原scratch在PM恢复前全零。PM原Clock获得`[15,0,0,0]`且backend未执行，再自行声明Exit，
没有注入PM动作。三根published D130、四根unpublished rollback；829页semantic HS scrub
逐条核对请求/响应及唯一backing/resident身份。七份final prepare先于全部effect，七根
Completion/双方ack后MemoryControl退役进入和返回各一次，835轮true后下一轮false；
无unexpected stop、PM barrier后无用户恢复。
runner SHA256 `491761672e6ed0da0a5bf4d0e0ec8595a5fb7143be8430ba1b2a47e1062f97d4`；
observer SHA256 `3cdb7c6198a87c013395b465a8c3ccd395d31baf260c6f76abbf6e700b51eb46`；
trace SHA256 `a793938f30c6caf64298b4211dead948069da44836d4639a0540c4f070196110`；
uart SHA256 `fe6cd7c2d8813fe08815c1485de7d2c8c30189e58ed0988c1f7ea12e81adde21`。

同内核`audit-seven-v46-audit-self-exit-final/observations.json`回归同样通过：Audit只提交公开
Exit(status=7,reason=1)，PM仍自然退出；相同3+4根final wave、829页scrub、七根Completion/
双方ack及一次MemoryControl退役，835轮结束。
runner SHA256 `ae062c970c466ed498bcce182db7c20fa22e9abbd33ac3736f34a631ff97a4de`；
observer SHA256 `b5e5a401fc126785699fe847ea762c6921c5c64171578baf90e7576b84ebbf34`；
trace SHA256 `4bee0fb9a73c3ef2a2ea45daea656a8c1b35a2beceb313a4d7b3c10ecf3bd8fa`。
两次正向及全部负向/探测均已退出QEMU/GDB并删除run.raw。2.3仍需其它ordinary故障矩阵，
2.4/2.7/2.8也保持未完成；没有用这条NULL取指故障代签MM或全Ready后故障。


## 58. post-MM StartFailed 拒绝链（待独立处理）

七根全Ready后Audit退出的探测尚未到达注入点。v45 late-exit-probe-r2和r3都在第5次StartCommit
后观察到一次unpublished fault rollback，然后进入production_boot_fatal。实际MM Ready已提交，
ordinary Ready回复确认Audit/Block两根；Audit没有退出、没有PM D90。r3已经将每trap的
LateTrap和ClockBackend观察延后到注入时才安装，仍复现同一停止。因此不能把失败只归咎于
该观察开销，更不能计入“七根Ready后Audit死亡”矩阵。

r2的caller RA为`0x48a10668`，冻结v45 relocation base为`0x48987000`；原ELF偏移`0x89664`
位于`dispatch_formal_post_mm_start_commit`到`production_boot_fatal`的调用。当前
`classify_formal_post_mm_start_failure`只允许Active、无unhealthy且PostMm形状的错误回复，
而真实root启动失败可能已经发布Unhealthy；此外formal回复尾部仍使用Active重验。
具体BootRootStartError、原失败root/permit/termination及wake形状下一切片补录，不能仅凭
Unhealthy字段或非零status直接豁免整个failure proof。普通terminal successor的轮转问题也仍
须在真正全Ready后验证，不提前改调度策略。

证据目录均在`target/c3-test-generation-20260907/`：
`audit-seven-v45-audit-late-exit-probe-r2/observations.json`与
`audit-seven-v45-audit-late-exit-probe-r3/observations.json`。两次原输入kernel/raw与§56一致。
r3 runner SHA256 `69e1326350983785fa77ed127f352e84bdff8aa9976318321ba4eb4083d8a108`；
observer SHA256 `a93d450aea30ce90822f272801909211d3e4a7fc5559a079eb69f8d9d8f709eb`；
trace SHA256 `d59789040f5356b23c898a5f9cd9d75fbc0788d7366aa4e64b2ff100a68ae43a`。
QEMU/GDB已退出，run.raw已删除。这是待处理的启动失败收尾，不混入§57的零PC检查修正。


## 59. post-MM StartFailed 的原错误回复与 PM 自然退出

### 本轮确认与裁决

§58沿当前v46补录后确认，生产停止前原Start结果确为`AuthorityRejected(DeadlineExceeded)`，
失败wake数为0。本次失败落在RNG的原StartPermit(slot4, generation1, kind9)，前三个
post-MM返回依次为成功Audit、成功Block、失败RNG；这是观察时序下的真实launch期限失败，
不能把§58两次第5次Start的root身份套到本次第4次Start。

仅观察原内核返回，没有改用户请求、PC、trap或authority。冻结反汇编证明返回点0x89526从
原栈结果槽读取tag，错误payload与wake count按调用者实际读取偏移取值；成功Result的同偏移
不是failure字段，其原字节只保存，不解释为wake/error。失败call_now=1,741,891,750 ticks，
用户invocation deadline=1,742,880,560，故不是入口拒绝一个已经过期的invocation deadline。
原返回为tag2、error tag1、payload8、wake count0，随后旧回复分类进入production_boot_fatal。

按既有授权采用最小接线：Start之前保留原PM permit解析出的BootRootStartPlan；终态失败时
重用ledger `retained_terminal_root_fault_rollback`与`preflight_terminal_root_closure`，核对
canonical root/StartFailed、lifecycle和ledger同一termination、原lease身份及RootStartFailed
首因。状态须与该错误在原失败提交中的编码相等，拒绝Success和DeviceReconciliationRequired；
MM handoff/control仍为Committed/Active，继续要求wake为空。仅完整证明通过后回复原状态，
formal尾部按§56重验exact Unhealthy PM。PM原StartCommit错误分支自行发出ProcessExitDeclare，
不注入PM退出、不重开Active能力、不增加failure owner或公开phase。未提交的Active错误仍走
原分类；其它root/首因不能凭Unhealthy或非零status得到豁免。

现有真实post-MM WaitSource耗尽fixture已扩展：原ResourceExhausted可回复，termination的
status/AS/context/actor漂移、换MM root、Success/reconciliation/错误status均拒绝，first cause/
原termination/rollback不变。定向lib测试通过；无--lib的host命令会命中既有kernel bin双panic
实现，随后使用仓库lib目标验证。本轮不为此改host启动结构。formal61完整门通过：929项kernel host、signed raw语义及host/cross/ELF/debt检查；
最深退出链仍231,328 bytes/256KiB。稳定期限失败QEMU与零PC回归均通过。


### 负向现场的可复核证据

`target/c3-test-generation-20260907/audit-seven-v46-post-mm-failure-probe/observations.json`
保存原返回slot字节、permit、user request和调用时间，旁边的post-mm-failure-disassembly.txt
保存完整调用者解码。runner SHA256 `529de416fc83291d396e51076f19cb5858a568f332887a4c128335e21d7dcca7`；
observer SHA256 `92cb2b3c08fea494775ae94b7aa07bf0c7d593469814eee7eb5378ccba683d49`；
trace SHA256 `03704fd555f0d5abb12d85b20186bd389210af57ac6a3b109899d41df5f73aa3`。
原v46 kernel/raw身份见§57；本次没有任何寄存器写入，QEMU/GDB已退出、run.raw已删除。


### 冻结v47与整代回收

清单位于`target/c3-test-generation-20260907/audit-seven-v47/sha256.txt`。
kernel SHA256 `97eab02a9dc19b15f178598eeadddceada6819118978f3e56ac31f31789d6d22`；
signed raw SHA256 `dd565e300b4cbbbf75d0a7b0689d251b0f3b3cee3227b45b743479fd767112f2`；
provisioned raw SHA256 `82e94b69e82eda0c1eb4e51da63180b314b042078c103c84b8405601cf5ec5c7`；
受保护boot prefix SHA256 `ccce5085942219f3725984ed845050ef81ff7fdfcfe07fbf604aa49dea1b325d`。
Boot/service ELF及profile保持v46身份；当前kernel/profile与冻结输入字节全等。

稳定期限失败位于`audit-seven-v47-post-mm-expiry-final/observations.json`。MM真实Ready以后，
在PM原Audit StartPermit的公开StartCommit位置先调用Clock、零spec WaitMany、fresh Clock，
最后提交原permit与有效invocation deadline。Clock=1,266,359,970，Wait截止1,566,359,971，
fresh Clock=1,566,482,650，invocation deadline再加10,000,000 ticks。只在原用户ecall/返回
之间组织上述公开请求；没有改kernel authority、PTE或内核返回值。

原Audit StartFailed与fault rollback各提交一次，用户实际收到`[8,0,0,0]`；随后保持真实返回
PC，让PM原StartCommit错误分支自行提交`[2,8,7,0,0,0,0,2]`，没有注入PM Exit。PM source
预检后切idle提交D90并清source plan/current；MM随后走special D90。两根published D130、
五根unpublished fault rollback，829页semantic HS scrub逐条核对请求/响应及唯一backing/
resident身份。七份final prepare先于全部effect，两次published与五次unpublished final release，
七根Completion/双方ack后MemoryControl retire进入/返回各一次。834轮true后下一轮false；
无unexpected stop，PM barrier后无用户恢复。
runner SHA256 `080dbe2937f8695cbfd7ef7828410212d32fc321df1f1b0d0ed4609cb191ac60`；
observer SHA256 `9fbf2921df068ff3f548fe45295b8d4cacf6c1054292d38416c45797b8c29e04`；
trace SHA256 `c151c84e5bb09c28bd59ee72c5838e72c64a9c970881975f230646ac8489146b`；
uart SHA256 `9c410acbbb3de7e08014c9d256d7b15ff98225bc46ba4075de3e32db98ae1965`。

同内核`audit-seven-v47-audit-fetch-fault-final/observations.json`回归通过。原Audit PC=0真实
取指页故障，经ordinary source/idle与原scratch清零，PM Clock获得ProcessExiting后自然退出；
三根published/四根unpublished final wave、829页scrub、七根Completion/双方ack及一次
MemoryControl退役，835轮结束，无unexpected stop或barrier后用户恢复。
runner SHA256 `bbb581d64ec782e68c85882ca894971dd967b664575353c24fe11ca66003c0ec`；
observer SHA256 `62acbf600d210023e7e2736edf30d07ced1221a08b0d7b808058e3821af2c6b6`；
trace SHA256 `6229cb202239dc226545ffdb2346aed05a6f53d795786cc77392d6bd0557430b`。
两次完整回收的QEMU/GDB均已退出并删除run.raw。

全Ready后的Audit死亡矩阵仍未代签。`audit-seven-v47-audit-late-exit-minimal/observations.json`
只在启动期确认各根真实Ready返回：MM及Audit/Block/RNG成功，第6次Start后PM自然发出
Exit(status8, reason7)，探测在PM handler入口主动停止；Audit没有注入、没有全代回收断言。
这补充证明自然发生的启动失败已越过旧fatal，但不能把启动失败当作七根Ready。
runner SHA256 `e98cbc70178976be1078ab893e9397db38d6653fbf9a1b6f328a822d5755d5c2`，
observer SHA256 `9e9985a042557886291f94576d35f268ee2c8b092b7b4a68c543f88cd4a8ccd8`，
trace SHA256 `1af4440606614e2ef3d707abdbd7eec8694caa661e46fe631994ed4959a045cb`。
下一探测继续去除注入前PM syscall回调，不修改生产deadline或假造Ready；2.3/2.4/2.7/2.8
整体保持未完成。


## 60. 七根启动期限与全Ready后故障验证（后续核对见§61）

`audit-seven-v47-audit-late-exit-minimal-r2`继续去除注入前PM syscall回调，只保留每次Start
和每根一次Ready返回观察。原六个StartCommit的invocation deadline依次为1,213,766,600、
1,280,639,380、1,367,351,610、1,405,178,420、1,446,837,150、1,528,243,500 ticks。
第一项到第六项跨度314,476,900 ticks；冻结C3 profile给每根的`launch_timeout_ticks`仍是
300,000,000。MM及Audit/Block/RNG真实Ready，末次Start后PM原错误分支自然发出
`[2,8,7,0,0,0,0,2]`；没有注入任何Audit故障，也没有执行任何用户寄存器写入。

这次观察只停在PM退出handler入口，不代签完整回收或全部七根Ready。§59的稳定失败用例
已另行证明原失败链的最终回收。下一步先核对各root的deadline起算、前置DAG/验证耗时与
测试profile预算来源，再决定合理的有界启动窗口；不因要获得绿色结果就修改已签事实或
在运行中延长期限。ordinary Unhealthy轮转、全Ready后Audit死亡与MM故障矩阵继续保留。

证据：`target/c3-test-generation-20260907/audit-seven-v47-audit-late-exit-minimal-r2/observations.json`。
runner SHA256 `8ac54351c90e8663d20d9ad2620fc20ffdcf113da4f2462757b4a6634de730a7`；
observer SHA256 `f7039f9f8c8729da895141708fdf76768d1380ee60d9f52afbcc906bfbe30ebc`；
trace SHA256 `4a524c46efabe65ea965545d0f4cd54422fc2c4ea850d07002eba075bfc57441`。
所有本轮QEMU/GDB均已退出，run.raw已删除。原v47内核/profile与正式门证据保持，尚未修改deadline。


## 61. 共同启动期限核对与全Ready后Audit退出

### 起算与预算来源

`boot_materializer.rs::seal_root_launch_drafts` 在全部 layout seal 完成后读取一次
`ProductionBootMonotonicSource::snapshot`。全部 root 的 LaunchAuthority 和初始 handle deadline
都在第一次 Prepared mutation 前由这份 `(ticks, clock_epoch)` checked-add 得出；后面的
StartCommit 只重查已经固定的 authority。`production_pm_start_deadline` 另取当前时间供 PM
首次 admission 使用，并没有刷新 root 的 LaunchAuthority。实现与启动退出正文一致。

30秒的权威源是 `machines/qemu-virt-m1-c3.rs::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS`，
按该machine每秒10,000,000 ticks计算。packaging将它投影到七根profile及digest，正式门要求
生成源码与checked profile逐字节相等。§15的10→30秒同时推进了machine policy epoch；
如果未来改变预算，仍须沿原生成/签名链重建，不能只改生成文件或运行时deadline。
initial handle、MM/source和服务单次调用期限是独立约束，没有跟随改值的依据。

### 同镜像观察器对照

§60的r2虽已去掉启动期PM syscall回调，仍在VU启动前安装了全部terminal observer断点。
r3仅保留8个启动观察断点；其它断点在Audit故障注入前才安装。启动观察包括共同clock采样、
六次PM Start、MM handoff Ready commit、普通根Ready的实际用户返回及异常停止。没有更改
guest时钟、kernel/profile、signed raw、用户启动请求或任何authority。

v47实际ELF在 `seal_root_launch_drafts + 0xfc`（镜像偏移0x4560）执行 `rdtime a3`；
只在下一条0x4564读取a3及原clock epoch a2，冻结反汇编和kernel哈希先行验证。
本次共同起点为842,869,280 ticks、epoch1，故原authority截止为1,142,869,280。
六次PM原StartCommit请求的invocation deadline依次为878,201,900、926,413,940、
987,281,310、1,019,194,310、1,050,149,800、1,100,483,000 ticks。
末次请求deadline距共同起点257,613,720 ticks，仍有42,386,280 ticks余量；这不是服务
Ready总耗时，也不把不同运行的起点直接相减。MM handoff及普通根roles 2、3、4、6、5
随后各成功Ready一次。PM Ready由原StartCommit依赖门证明，不把五项ordinary数组写成七项。

这次同镜像对照已经跨过§60未到达的注入点，说明30秒可容纳当前实际启动路径，观察设置
会影响该验收。保留30秒共同起算及原负向超时用例，本轮不改machine policy或deadline；
也不据单次通过宣称所有宿主负载都有同样余量。

### 全Ready后退出的完整回收

证据目录：`target/c3-test-generation-20260907/audit-seven-v47-audit-late-exit-minimal-r3/`。
ordinary Ready handler先记frame/continuation，再于原用户返回核对`[0,0,0,0]`；重复Ready在
pending或returned集合都会拒绝。五根ordinary、MM与六次Start事实齐全后，才在Audit原Drain
ecall处注入公开`ProcessExitDeclare(7,1)`。terminal observer先安装，随后才改用户参数。

Audit原source-stack预检、idle-stack D90及ledger提交各一次。PM下一次原Clock请求返回
`[15,0,0,0]`，PM自己的错误分支随后提交`[2,15,4,0,0,0,0,2]`；没有注入PM退出。
Audit不再恢复，terminal scratch在后续用户恢复处全零；PM barrier之后无用户恢复。
七根全部走published路径：7次D130，829页semantic HS scrub请求/响应逐条相关且身份唯一，
无unpublished rollback、无import-window scrub。7次published prepare先于全部effect，之后
published final release、Completion、lifecycle ack、ledger published ack各7次，35项类别
分布完整核对。MemoryControl retire进入/返回各一次；867轮true后下一轮返回false。
此false是terminal idle progress的内部Rust bool，不能按用户ABI status解读。

kernel/provisioned raw身份仍为§59的v47。runner SHA256
`2636ebe854b679ce4143f789438b1e4c3c538ca9a83a7c09edaf7866c8ff385f`；observer
`3ac09642e6c35cc10a85296f11e8c5790d7ad509b7211b82361be446f9368a44`；trace
`d67e0373f90a30abf64af8edb9cb7ab3615ac4d5a0a3ef4e1da5acd042eca509`；observations
`5aeaa0e844ee1e4259f54af777ed0afd02b4e98b840919bb2a2979c3d2011015`。
最终独立检查结果保存在同目录`verification.json`；检查脚本SHA256
`f0b9578d9d49e06324ac1ba3e73818329b87e9797439d9b3d9192b912853b39e`。
该次QEMU/GDB已退出，run.raw已删除。其余ReadyFailed/MM fatal和ordinary successor不同时序
仍需各自证据，不能由本次PM被选中且完成回收代签。

### 同镜像全Ready后零PC硬件故障

`audit-seven-v47-audit-late-fetch-fault/`沿用同一分阶段observer，只把Audit原Drain位置的
注入改为用户PC=0；不改trap frame、PTE、返回状态或kernel对象。注入前仍核对全部Ready，
随后真实硬件产生`[scause, stval, sepc] = [12,0,0]`。Audit source/idle/D90各一次，原PM
Clock拒绝15后自然退出，七根published D130/final release/Completion/双方ack、829页唯一
HS scrub和MemoryControl退役全部通过，867轮true后false；无unexpected stop、死Audit恢复
或PM barrier后的用户恢复。独立最终检查使用同一脚本，没有按预设总轮数判定成功。

本次共同起点813,023,060 ticks，六次原Start请求deadline为837,188,160、868,444,780、
909,135,440、926,876,450、946,783,570、980,751,550，均在原共同截止1,113,023,060以内。
两次完整回收使用同一v47 kernel/profile/raw，仍沿用formal61的929项kernel host和ELF门证据；
本轮没有生产代码变更，不重跑无变化的构建。所有证据目录均保存runner、observer、反汇编、
observations和verification；QEMU/GDB均已退出，临时run.raw已删除。

runner SHA256 `7ad92636a87c4ab756dc2bb152eb2469a51a41e859df0cdc0824011e97099e3a`；observer
`3a9cb5263818f77098e87418e634473b6dcf33c990ea074b8be7bfd14bcd58ed`；trace
`5f45cdb741e9d254cf7dacdb65a1bc96f10f5a314b6704bd41e44cee8dd6f5d4`；observations
`ed9da2e49772bde7995702d4449d9e238f4c36b9aa5d8dfcdbb78dda23b9247d`。


## 62. ordinary ReadyFailed 与 PM 原 Wait 的终态唤醒

本次验证首次Ready前的Audit初始化失败。沿v47冻结镜像，在Audit首次用户restore处保存
真实frame/entry；冻结ELF证明entry=0且唯一ecall偏移为0xbcc。到原用户ecall时逐字核对
完整BootRootReady请求，再仅把用户参数改为公开BootRootReadyFailed：status22、mm_stage=None、
非零failure digest。digest是本测试域的SHA256，用于opaque失败记录，不是新的machine策略
或服务ReadyContract；没有改kernel、trap frame、PTE、ledger或内核返回值。

该请求走现有ordinary ReadyFailed gate，以InitializationFailed/ProcessSelf预检D90并联合
提交RootReadyFailed。Audit没有成功Ready，也没有开始Drain。source Thread栈预检、idle栈
D90/ledger提交各一次，后续scratch清零，失败Audit不再恢复。

这里的PM路径与§61不同。Audit尚未Ready时，PM已经在原StartPermit上等待；ReadyFailed的
同一D90事件批直接发布Terminal readiness并唤醒它。实际用户Wait返回为
`[0,0,18446744073709551615,8589934592]`：status Success、user_key0、sequence=u64::MAX、
spec index0/readiness Terminal。`wait.rs::publish_terminal_readiness`明确保留MAX给不可逆
终态发布，不能把GDB显示的有符号`-1`当负序列。PM原代码检查Terminal后自行发出
`[2,16,6,0,0,0,0,2]`（ProviderDead/PermitTerminal），没有再调用Clock，也没有注入PM退出。

最终r5闭环通过：只发生MM/Audit两次child Start，MM真实Ready，PM/MM/Audit三根published
D130，后四根unpublished fault rollback；829页semantic HS scrub请求/响应逐项相关且身份唯一，
没有import-window scrub。七次prepare先于所有effect，published final release/Completion/ledger
ack各3次、unpublished各4次，lifecycle ack共7次，35项final事件类别和7次release返回均核对。
MemoryControl retire进入/返回各一次；835轮true后下一轮false。没有unexpected stop，也没有
PM barrier后的用户恢复。

证据目录：`target/c3-test-generation-20260907/audit-seven-v47-audit-ready-failed-r5/`，
包括runner、observer、observations、独立verify.py及verification.json。kernel/profile/raw与
§59、§61相同，继续沿用formal61完整门；本轮没有生产代码或栈预算变更。
runner SHA256 `5fc62c50d6f452954364aaf877a3ce07322e34892e1bb987679e6e62353effc6`；observer
`2ed99d741f88a24d6202e35c7efc2d10e319ee60eccef0deb243e42a0be65bc9`；trace
`4d94c7ce36d128b000bc048e7ba9f32dfe7bcd913fc67f0a3d01e5f6e4ee373d`；observations
`0d2c7b984947494642ceeed5c74ca16871e03176e3f99f957fa9134475cf5926`；verifier
`8dd73fbbb1d5a93943c1f3ca6f1f1ed9abe7d13a16fa7b434bdea921b4c00699`。
该次QEMU/GDB已退出，run.raw已删除。

前四份同名前缀探测不计通过，均保留原trace：r1在注入前发现observer把初始a0误当零而主动
终止（它实际是startup_data_va）；r2在注入前无法从该restore停点调试读取user VA，改为以
冻结ELF和实际用户ecall的完整wire校验；r3已完成Audit D90，但在PM实际PermitTerminal退出
处触发沿用Clock路径的旧断言；r4在真实Wait返回处因GDB有符号显示MAX而停止。r2–r4另存
failure-observations.json。r5只修正这些观察假设，没有更改生产时序/请求期限或伪造终态。


## 63. Ready MM fatal 的正式路由接缝（待实现）

正文规定MM handoff联合Ready之后的死亡进入started-root loss。当前底层事务已经存在，
缺口在正式trap接线：`formal_runtime_dispatch_rust`能识别`MmActive`，但同步fatal guard
只接受PM或ordinary；`formal_handle_terminal_fatal`也没有MM分支，因此MM故障尚不能到D90。

MM身份有两种已存在的Active入口，不能混淆。`validate_formal_current_committed_mm_trap`
只接受started_mask==ready_mask==PM|MM，是首次Ready lost-success的窄形状；后续已有其它
root时，dispatcher用`validate_formal_current_active_root_trap`返回的is_mm=true识别MM。
后者绑定同代current/StartFact/blueprint/materialization receipt，不限制其余root的mask。
后续接线必须覆盖这条通用路径，不能通过删除窄入口的mask检查顺带扩大其职责。

现有`prepare_boot_mm_exit_d90`接受canonical、started、Ready MM，包括其它根也Ready的
generation。它复用common root的lifecycle/fault/Endpoint Closing/Wait预检，同时核对原
ActiveMemoryControlFact、唯一MemoryControl和BootMemoryHandoff attachment、Committed
handoff，准备原MemoryControl撤销；`revalidate_boot_mm_d90`重验这些事实，commit先把
control置为Revoking，再提交同一root D90。handoff/control的历史绑定保留给typed reclaim。
当前production generation入口只能在PM barrier之后、execution inactive时选择该事务，
所以不能直接用它处理仍在用户Thread上发生的MM fault。

后续按既定D90契约补current-MM入口：绑定真实MM execution与硬件fault，再把原MM事务
接到source-stack预检、idle-stack不可失败提交、publication/future wake和AddressSpace尾段。
沿用现有`PreparedGenerationRootD90`对ordinary/MM proof的区分是可复用的实现方向；无需
新增长期owner、phase或故障receipt。ordinary current门仍明确排除MM，MM必须保留自己的
control/handoff约束。是否需要调整短事务carrier的存放位置，以实际调用链和ELF栈门为准，
不为压缩单帧重新扩张scratch体系。

首次Ready前的Armed MM使用的是`prepare_pre_ready_boot_mm_exit_d90`：Prepared control与
Armed handoff，没有ActiveMemoryControlFact。它与Ready后路径分别验证，不能让Ready-MM
wrapper兼容性吞掉该差异。ordinary终态之后的successor选择也作为独立调度覆盖保留；
本轮ReadyFailed/全Ready Audit的通过不证明MM死亡后的每一种唤醒顺序已经正确。

### 当前v47的真实负向现场

`audit-seven-v47-mm-ready-fatal-probe-r3/`在MM原Ready用户返回处先核对`[0,0,0,0]`，
随后只把当前用户PC设为0。正式trap入口确认current仍是原MM frame，真实CSR为
`[12,0,0]`；没有改kernel对象、MM Ready状态、handoff、PTE或内核返回值。此时已发生
MM/Audit两次child Start，不能称为只有PM/MM的窄mask，也不是全七根Ready故障覆盖。

为区分共享stop点的不同前因，r3在v47镜像偏移0xe682e补录内部寄存器投影：
`s2=1 (MmActive), a3=12, s1=u64::MAX`。冻结反汇编显示前置hardware/frame/source-stack
检查已通过；0xe6782计算`s1=s2-2`，0xe6830的unsigned `s1>=4`把MM送到0xe673a的
`formal_runtime_stop`调用，原返回偏移为0xe6742。没有进入MM D90。这是该ELF的内部
控制流证据，寄存器编号/enum投影不构成公开ABI，后续重编必须重新核对。

runner SHA256 `dc43b473f9949d186e0ea6cc18fa878b12ada2e9b2b421005217c8b6d47503b4`；observer
`06b7acdb7ed41b79e54f51bfc8d809cf766884f0a8c38c1e17f49424ffe61cbb`；trace
`c31e29af146af1cceb95345b2c53228985e0dbdaa7fc281b15f698a77dd77ec5`；observations
`fad9d266904bac63aef9a67a1f2d7026436e0a18fffe9957cca673a1c9271299`。
原kernel/raw身份保持v47。r1因user-mode停点无法调试读取kernel地址而在注入前停止，r2已
记录同一MM fault/shared stop，r3才进一步定位具体fatal guard。各自trace及r1的
failure-observations.json保留。所有本轮QEMU/GDB均已退出、run.raw已删除；MM正式fatal接线
仍未实现，不把这个可复现负向现场记为恢复通过。

## 64. Ready-MM fatal 接入原 D90；保留 256 KiB 栈

§63 的正式接线已实现。current Ready-MM 入口绑定原 execution、StartFact、同代 ledger
runtime facts 和 canonical MM 身份，额外要求 Ready bit、Committed handoff、Active control。
随后使用原 `prepare_boot_mm_exit_d90` / `revalidate_boot_mm_d90`，保留 control/handoff
attachment 和 ActiveMemoryControlFact 的完整约束。`MmArmed` 不进入这条路径。

跨栈 scratch 复用已有 `PreparedGenerationRootD90` 的 Ordinary/MM variant，没有增加长期
owner 或故障恢复状态。source Thread 栈允许正常返回并暂存完整 prepare 结果；切到 idle 栈后，
MM commit 只消费小 control proof，先执行原撤销，再原位消费 root D90。publication、future
wake、AS 切换与 successor 发布仍走原公共尾段。三个已无调用者的 ordinary direct-output
prepare wrapper 一并删除，不为单帧尺寸保留重复接口。

用户允许增大内核栈，本轮继续采用既定 Thread/idle 256 KiB，240 KiB 调用链预算及 16 KiB
entry 余量。formal62 实测 Ready-MM fatal 链 172384 字节，ordinary terminal 约 134–135 KiB；
最深仍为 generation exit progress 的 231328 字节，全部通过，不需要继续压缩单帧。
真实 Ready-MM fixture 改用 in-place commit，保留 wait drift 的 StalePermit/零副作用、
Active→Revoking、fault Frozen、endpoint Dead/epoch 更新及 replay fact 不可变检查。

formal62 完整 host/cross/ELF/debt、929 kernel tests 与 signed raw-image 语义门通过；清理
unused wrapper 后，formal63 因源码结构测试使用旧注释锚点失败（928/929），更新锚点后
formal64 再次完整通过。没有把这次测试定位误记为内核行为缺陷。

### v48 真实故障结果与后继缺口

冻结 v48 在 MM 原 Ready 返回 `[0,0,0,0]` 后仅设置 user PC=0，真实 CSR `[12,0,0]`。
MM in-place D90 进入/返回各一次，MemoryControl 原撤销进入/返回各一次，随后恢复另一
frame。此时仍是 MM/Audit 两次 child Start，覆盖了通用 MM 身份入口，未覆盖全根 Ready。
证据目录 `target/c3-test-generation-20260907/audit-seven-v48-mm-ready-fatal-probe-r3/`。
kernel `7cddab8326ab66059560a1fc00ab57f158f742a790632be580dafbf17a58187b`；
runner `e48c128bd49376b5cebe73a438097c62d305156619ff74ba0908853ed7b449c1`；
observer `b439a24d39c087ded8b27e39a84328caa2b541361063077d0775fc0def44ef26`；
trace `1a41120e89ab20a57eb67dcf2c1832d0b1be717449c2a039cfd3b78103a8ce37`。
QEMU/GDB 已退出，run.raw 已删除。

随后 ordinary successor 的非终态 ecall 进入现有 Unhealthy allowlist stop，整代回收尚未完成。
这与 MM fatal 准入是两个缺口。下一项建议保留 current-relative 调度顺序，复用原
`return_formal_ordinary_terminal_reply` 在实际 current/hardware 检查后返回 ProcessExiting，
让 root 原代码声明初始化失败或退出；仍禁止执行 Active capability/Wait/Ready 副作用。
不能为了绕过该问题改变 PM 优先级、伪造 PM Exit，或把普通请求重新放进 Active dispatch。
这个建议按用户授权先记录，作为独立最小闭环处理。

最终清理后的 v49/formal64 再次复现同一真实链路：MM D90/control revoke 各进入/返回一次，
successor 非终态请求逐字确认为 Audit 原 BootRootReady（selector3、原Audit Ready digest、
mm_stage=None），未改用户参数。仍停在原 Unhealthy 拒绝分支。kernel SHA256
`005e4bb4e4bb68de8c60b8c806b648609093a1a6cf5c86af162d0802b67869cf`；runner
`01952c47e438f1a102ab8910e6574726d15c08903958e14e65cb33395d64521c`；observer
`dd00b2a00b6f573e636f1502ed08b18cb4f9d1085208cbd4e6ab540cc3bca3a8`；trace
`eb6f6f059c3b62694b0790a56c2da95018d5c15e390c684c421555605b28ec1b`。
证据目录 `audit-seven-v49-mm-ready-fatal-probe-r3/`，所有进程已结束，运行副本已删除。

## 65. Unhealthy ordinary 的非终态请求返回终态拒绝

§64 的后继缺口按独立最小改动处理。ordinary 已有 terminal-only current 入口和
`return_formal_ordinary_terminal_reply`，用于同代 Unhealthy 的本地 Invocation 释放等收尾。
现在把非终态请求的直接 stop 改为用这个 helper 返回 ProcessExiting；仍先核对 exact current
与原硬件/frame，再更新原 continuation 的返回字。没有更改 current-relative successor 选择，
没有开放任何 Active capability/Wait/Ready 操作，也没有引入新的错误状态或终止事件。
原 ProcessExitDeclare、普通 BootRootReadyFailed 和合法 InvocationClose allowlist 保持。

Audit 原启动代码在 BootRootReady 返回失败后调用 fail_before_ready(stage2, status)，自然
构造 BootRootReadyFailed。对于 ProcessExiting15，其原 blake3 failure digest 为
`e3d67ccc82054395d581ca32d49c3044480f2f787285fdaba7787335d893f773`，由既有 domain、stage2
与 status15 的 LE 编码计算；这个值用于核对真实用户请求，不能替用户注入 ReadyFailed。

formal65 完整 host/cross/ELF/debt 与 signed raw-image 语义门通过，929 kernel tests 通过；
Ready-MM fatal 172384 字节，最深231328字节，256KiB栈保持。冻结 v50 的 kernel SHA256 为
`e4ec043dfc894d593256a7cd8d83f35eeb603d0dea0406157a6e1516c8577abd`。
真实链路仍需核对 MM fault→Audit 自行 ReadyFailed→PM 原 Wait Terminal/自然 Exit→整代回收，
在该证据完成前不把本项记为恢复通过。

首次 v50 probe 已走完真实链路：MM fault、Audit 自然 ReadyFailed15、PM 原 Wait Terminal
及自然 Exit16/stage6；三根 published 与四根 unpublished 最终回收、829页 scrub、35项 final
事件全部到达，834轮 true 后下一轮 false。runner 的结束后断言仍失败，原因是它假设 MM
也会命中独立 common-root D90 符号。实际 MM source/idle 各一次、完整 MM commit 进入/返回
各一次、control revoke 进入/返回各一次；独立 common-root 符号只在 Audit 路径命中。

v50 冻结 ELF 的 MM in-place commit 范围为 0x144bcc..0x144e70，编译器已将 common-root 和
ledger 提交内联到其中，直接执行 lifecycle freeze、endpoint/wait 和 ledger 写入后才返回。
该反汇编与源函数一致；不应为了满足观察脚本而给生产函数加 noinline。原始完整 trace 和
failure-observations 保留在 `audit-seven-v50-mm-ready-fatal/`，它不是 runner 通过记录。
后续 r2 保持生产镜像和注入方式，只按实际 ELF 修正观察断言并保存精确函数反汇编。

已撤销的待办（完整调用链复核见§67）：曾因 ordinary ReadyFailed 的零 failure digest
分支调用 Active-only `return_formal_reply` 而推测 Unhealthy 下会 stop。实际ABI decoder
已经拒绝零digest；该请求在Unhealthy外层直接得到ProcessExiting，不会到此handler分支。
不能把不可达的局部分支当运行缺陷，未据此增加生产代码。

### r2 完整恢复通过

`audit-seven-v50-mm-ready-fatal-r2/` 的 runner 与独立 verify.py 均通过。MM 原 Ready 成功后
仅 user PC=0，真实 fault CSR12/0/0；MM source/idle/完整D90 commit/control revoke 均各一次。
Audit 原 BootRootReady 返回15，随后自然提交原 stage2/status15 digest 的 ReadyFailed；Audit
source/idle/D90 各一次。PM 原 StartPermit Wait 返回 `[0,0,u64::MAX,2<<32]`，自然声明
ProviderDead16/PermitTerminal6。共四次 loss 后 trap（MM fault、Audit Ready、Audit ReadyFailed、
PM Exit），未注入 Audit/PM 请求或内核返回。

PM/MM/Audit 三根 published D130、后四根 unpublished rollback；829份 HS semantic scrub
请求/响应身份逐项相关且唯一，无 import-window scrub。七次 final prepare 先于 effect，
published/unpublished release、completion、ledger ack 各3/4次，lifecycle ack共7次，合计35项
final事件。MemoryControl retire进入/返回各一次。834轮true后下一轮false，PM barrier后
没有user restore，MM/Audit退出后各自不再恢复。所有QEMU/GDB已退出，run.raw已删除。

runner_sha256 `6c87f0b7ad1824174e8cec830f5e4c14205af9b48e0ae01e91b41e81cc5e8a66`；
observer_sha256 `43eefb2b4281984616835f515342c8f90027f8d390061817ec1c54f55b23aa7c`；
trace_sha256 `02ce83358085439c7a1eb561b7813c8c9e0e5d8efa583481c6d607c8edc03529`；
observations SHA256 `92dafb605316cc10cc352e402e456a07711b81ecf7dae296328bc6a148de1335`；
verifier SHA256 `78fe557b74a050802030d6d81bfb31beab2e9348fe8c1bb9b86d0344804ed300`。
本轮覆盖MM首次Ready后的这条实际successor时序，不代签Armed MM、全根Ready后MM故障、
其它SYSTEM根及其余调度时序；2.3/2.4/2.7/2.8整体保持未完成。

## 66. MM 首次 Ready 前的真实 fatal 接线

§64–65 已闭合 Ready-MM 的实际失效链，本轮继续原 Armed/Prepared 分支。复用
`validate_formal_current_mm_trap` 的窄准入：同代 Active，只有 PM/MM 已 Start，只有 PM Ready，
无 Unhealthy/pending release，原 handoff Armed、MemoryControl Prepared，并绑定完整
StartFact/blueprint/receipt。之后再验证传入 execution 与 lifecycle 的 exact current 相同。

同步 fatal 的内核 cause/actor/status 固定为 Fault/Kernel/硬件 scause，调用既有
`prepare_pre_ready_boot_mm_exit_d90`，不合成 Ready、Committed handoff 或 ActiveMemoryControlFact。
原 MM proof 只增加只读 `is_pre_ready()` 投影，让共享尾段的最终 current 检查按实际 Prepared
control variant 选择窄 Armed 门或原 Ready 门。新 `MmArmed` handler 和已存在的 `MmActive`
handler 分别准备各自原事务，继续共用 source-stack/scratch/idle-stack D90、wake、AS 和
successor 提交。Armed/Prepared 分支不会走 Active control revoke，资源保留给原 typed reclaim。

host Armed fixture 改用实际 revalidate+in-place commit，保留 Ready-MM 对 Armed 的拒绝、
错 authority 的零副作用及 Prepared control/Armed handoff 保留与 replay 检查；Ready fixture
同时确认 proof 判别为非 pre-Ready。formal66 的完整 host/cross/ELF/debt、929 kernel tests
和 signed raw-image 语义门通过。pre-Ready MM fatal 实际调用链191200字节，generation exit
最深231328字节，Thread/idle继续256KiB/240KiB预算/16KiB入口余量，无单帧优化改动。

冻结 v51 的 kernel SHA256 为
`fedbea86ad5a1f2ebf23be72bdf0b9497fe0562f6e2b6d08e2980ad5415b35c4`。
验证从 MM 首次真正用户 entry 开始，只设置 user PC=0；不运行 MM 初始化、不改 startup data、
kernel/PTE/ledger 或 PM 请求。需要核对真实CSR12/0/0、MM D90与无control revoke、PM原Wait
终态/自然Exit，以及49页原import transport和829页semantic回收、混合final wave与registry退役。

### 首次用户 entry 故障完整通过

`audit-seven-v51-mm-pre-ready-fatal/` 的 runner 与独立 verify.py 均通过。MM未执行第一条
初始化指令，在实际用户 entry 仅置PC=0，trap CSR12/0/0，仍保留原startup寄存器。
MM source/idle/完整MM D90 commit各一次；Active control revoke计数为0，MM Ready计数为0。
PM原MM StartPermit Wait返回 `[0,0,u64::MAX,2<<32]`，原用户代码自行发出
`[2,16,6,0,0,0,0,2]`，没有代发或注入PM Exit。

原import transport整窗关闭一次，49页HS scrub/recycle；PM/MM两根published D130、其余
五根unpublished fault rollback，829页semantic scrub。878份请求/响应的backing/resident
身份均唯一且逐项相关。七次final prepare先于effect，published/unpublished release、
completion、ledger ack各2/5次，lifecycle ack共7次，合计35项final事件。原registry退役
只在上述完成后进入/返回一次。883轮true后下一轮false，PM barrier后无user restore，
MM D90后不再恢复MM。QEMU/GDB均已结束，run.raw已删除。

runner_sha256 `9f2f698d97fd9d4c18ff3f62d390dad6df285b66f698658d05541bb84f1d61ab`；
observer_sha256 `8c1f561895a8422bd24bd9988bae3041f41d042e03f2c957b29b4005afa08bdb`；
trace_sha256 `20b5eff9d98311e28d574f3f200355dc180f8064b001be177d3cfc1f9047a5ef`；
observations SHA256 `416f11b278582490fd56f6b20eb263520ab3388fe61ed7543cc6d2749cf67917`；
verifier SHA256 `e32dccb93126fcf6d635b42883d8401695228bf4bb9fa409a392ad3b40746661`。
这次实际故障发生在MM初始化之前；已执行import操作或保留staged candidate的pre-Ready
时序仍需独立覆盖，不能用此场景代签。

### 同镜像 Ready-MM 回归通过

`audit-seven-v51-mm-ready-fatal-r2/` 复现§65的原链路：MM实际Ready后零PC fault，Ready
proof仍执行Active control撤销，MM与Audit各自D90一次，Audit原Ready拒绝15后自然ReadyFailed，
PM原Wait Terminal后自然Exit16/stage6。3published/4unpublished，829页semantic scrub，35项
final事件，MemoryControl retire一次，834轮true后false。runner与独立verify均通过，所有
进程已结束，run.raw已删除。pre-Ready与Ready路径没有混用control/handoff准入或收尾证明。

runner_sha256 `27520ad3f2f7d5c7babdbd370aeddfc393d65bae5f37ebda181f6251241273cb`；
observer_sha256 `7f2dff073db90249f15178c13a2f874a0cc4f9eb02cf8d4bd9b711a30dd289cd`；
trace_sha256 `291d476c1502e0accbc55909927e9f900ce715c1b9ac13a945be740eb69b4240`；
observations SHA256 `4d691d1d2e2f361736cc9ddc0e4c180e8b243f5ed6026774f873552d22b755b3`；
verifier SHA256 `7d21be754abbd8df4f28c42c714b8776643d884353dc360103c0c3b77bf76f4c`。


## 67. 撤销零 digest 误报，补初始化后的 pre-Ready MM 时序

先核对§65记录的malformed ReadyFailed待办。`shared::kernel_abi::decode_current_execution`
在构造 `BootRootReadyFailed` 之前拒绝全零digest；已有
`request_decoder_checks_atomic_and_current_execution_shapes`明确覆盖这组wire，定向重跑通过
（`/tmp/scriptos-readyfailed-decoder-proof.log`）。Unhealthy dispatcher的非终态/未解码allowlist
随后通过原terminal reply返回ProcessExiting，因而不会进入handler的零digest分支。
这个待办是漏看上游decoder后的误报，现撤销，不做无效修补。

继续核对未覆盖的MM初始化时序。真实MM在原首次BootRootReady之前已经依次完成
ImportWindowDescribe、窗口完整校验、MM私有registry.stage，以及Clock、ControlBuffer snapshot/
close、Endpoint短Wait的runtime contract预检。选择在该原用户Ready ecall处核对完整请求后，
仅把user PC设为0；这能覆盖初始化读取和私有candidate已形成时的Armed MM死亡。
它仍早于内核Ready admission，不能冒称materializer `prepared_mm_import` 已存在；后者只有
Ready preclose调用gateway.prepare_import成功后才保留，需要独立的retry/retirement测试。
生产代码沿用v51/formal66，不新增栈调整、owner或兼容路径。

### staged import 的 terminal preflight 覆盖

扩展原 `pre_ready_mm_loss_then_pm_loss_retains_exact_prepared_control_graph` fixture，先执行
真实 Ready composite，并让 resident gateway 的下一次 scrub 返回 WouldBlock。这样由原
`prepare_import` 形成 staged candidate，window实际进入Closing；ledger仍只有PM Ready、
handoff仍Armed、control仍Prepared，import prepare一次、commit/retire均零次。

随后继续原MM/PM D90、terminal window progress到Closed、错误termination/control拒绝与
exact terminal registry retirement预检。预检成功后candidate仍staged，commit/retire仍零次，
证明它没有被误当成已移交或被预检消费。定向host测试通过，日志
`/tmp/scriptos-staged-mm-retirement-preflight.log`。这个fixture没有全root Completion/双方ack
屏障，因此没有调用retirement commit；实际 `retire_import` 消费以及完整final wave的组合
仍待覆盖，不能用component preflight测试代签，也不伪造private字段或绕过屏障。

### 初始化后、Ready 请求前的真实故障通过

`audit-seven-v51-mm-initialized-pre-ready-fatal-r2/` 的 runner 与独立 `verify.py` 均通过。
MM实际完成窗口校验和私有registry staging；六次启动调用的完整wire及返回逐项核对，
前五次成功，最后的Endpoint短Wait按原契约返回DeadlineExceeded。随后核对原BootRootReady
请求及MM digest，仅设置user PC=0，实际trap CSR为12/0/0，Ready仍未提交。

MM D90提交一次、Active control撤销零次；PM原Wait返回Terminal后自然Exit16/stage6。
49页transport加829页semantic，共878份唯一HS scrub请求/响应身份相关通过；2根published、
5根unpublished，7次final prepare先于effect，35项release/completion/双方ack事件完成后，
原registry退役一次。883轮true后false，没有恢复已死MM或PM barrier后的用户上下文。
QEMU/GDB均已结束，run.raw已删除；生产工件仍为§66的v51/formal66，本轮仅改host测试。

首次observer在第六次调用前错误假定所有初始化请求都属于KernelCall0；实际WaitOne使用
KernelCall1，因此该轮在故障注入前停止。已保留failure-observations.json；r2只纠正观察器的
wire断言，不修改guest请求或deadline，这次失败不归类为内核故障。

runner SHA256 `eb5e4fe2f7be8738ccd36ef3362b5e4a72e96f3b8e4124e7c3b759362ce66387`；
observer SHA256 `fc5c0c8d880be748080648993302e28e99b2b7d035ff7cda3c4296e16e8cf8d7`；
trace SHA256 `508f78af461da7a71d99907c88b03f6473c5f6bdfc4b129339bd10b967baabc6`；
observations SHA256 `1c3a272269554b72ea6c9c12d34f88b62cb0e105c8152c4ba08f43366d733ef4`；
verifier SHA256 `d84388dacf1b2310e1c3814f2500be168b78b839da838b4d0766c0bfd5dab617`。

这次只补齐MM私有candidate已经形成的pre-Ready时序；内核staged import跨完整final wave
被实际消费的组合仍是下一项，2.3/2.4及C3整体不据此勾选。

## 68. staged import 的运行可达性与全 Ready 后 MM 故障

继续§67之前先追到实际传输。`ProductionBootResidentExchangeTransport::exchange_in_place`
是同步ResidentExchange：寄存器成功才读取完整mailbox，非零寄存器返回Fatal；它没有产出
`BootResidentTransportFailure::Uncertain`的分支。adapter只有Uncertain会形成scrub Retry；
收到已认证的错误是Fatal，坏wire则隔离。production import gateway也只返回Complete或错误，
不会返回ImportPrepare Retry。因此，host fixture中的“staged import后scrub WouldBlock并返回
MM用户态”不能直接映射成当前同步HS的真实时序。首次Ready handler也只对typed Retry返回
用户态；Fatal直接进入原formal stop，不会留下可注入用户取指故障的下一条MM指令。

生产最终调用关系已复核：`progress_generation_root_final_release`先固定原registry/candidate，
预备全部根的final plans及共享引用总量，再逐根提交Completion和双方ack，紧接着检查
`generation_root_reclaim_complete`，最后同gate调用原registry retirement。
production `retire_import`只消费move-only candidate，没有第二份registry；其drop可能被编译器
内联消除，不能要求一个不存在的独立符号命中。现有host fixture不具备这套完整production
aggregate，直接补component commit会绕过所要验证的屏障。

本轮不为覆盖率新增完整aggregate fixture或可注入的生产传输接口，也不篡改Rust内部Result
来制造QEMU成功。§67的staged preflight证据保留，最终组合仍未证明；只有该重试模式或明确的
外部失败时序在production具备可达依据后，才补对应运行组合。接下来验证当前实际可达的
七根全部Ready之后MM同步硬件故障，使用原v51工件、原期限与256KiB栈。

### 全 Ready 后 MM 故障及自然 successor 退出通过

`audit-seven-v51-mm-all-ready-fatal-r2/`的runner及独立`verify.py`均通过。MM原Ready请求与
用户返回、ordinary roles2–6的完整Ready wire/digest及用户返回0逐项核验；六次原PM Start
均实际执行。全部Ready之后，MM再次发出原Clock请求时仅设置user PC=0，实际trap仍是
原MM frame、CSR12/0/0。未修改请求、kernel内存、PTE、账本或启动期限。

MM在source栈准备、idle栈提交原完整D90，Active control撤销各进入/返回一次。其后RNG、
Entropy、block、raw-store依次恢复，各自沿原错误分支声明退出：block/RNG为WrongState22、
Clock stage2，raw-store为WrongState22、RuntimeState32，Entropy为ProcessExiting15、stage7。
四个ordinary source/idle frame和各自原D90返回逐项匹配；这是Unhealthy之后的自然退出，
没有代发Exit，也不把它当成四类provider分别作为首因的故障实验。

PM首次观察到原返回 `[8,0,0,0]` 后调用原Clock；Clock返回 `[15,0,0,0]`，PM自然发出
`[2,15,4,0,0,0,0,2]`。原PM跨栈D90关闭用户执行屏障，剩余Audit由原整代continuation收尾。
七根published D130、829份唯一且相关的HS scrub请求/响应、7次final prepare先于effect、
7份Completion与双方ack（35项final事件）、MemoryControl最后退役一次全部通过。
863轮true后下一轮false；没有恢复已死MM或PM barrier后的用户上下文。QEMU/GDB已结束，
run.raw已删除。生产代码沿用v51/formal66，未重建镜像或调整任何栈帧。

首份脚本在启动QEMU前因旧v47独立D90符号已不存在而停止，保留在无r2后缀目录；其临时
run.raw已清理。复核同时修正kernel handler处应从saved frame读取Ready wire，以及旧
Audit模板的restore断言。r2按v51真实符号观察完整MM commit，不以编译器已内联的子函数
命中数推断失败，也不向production添加noinline或测试接口。

runner SHA256 `74da2e1d83897f89f1a29b4455486580dc16c8118340d782eed315fa43aaf6bf`；
observer SHA256 `53203554e3b28fa972d9cadda556b7195acc106a44f62d9043f8deda0a5f92bb`；
trace SHA256 `16ac641063ffcb278b60a5c58e3489b7dc0d547d7f95bc70190fd4412f519065`；
observations SHA256 `0a1611d725223095d89facc2fae0b22f01e9c7aabfe18b203f11b7ffca47918a`；
verifier SHA256 `7dcd62d2e7e8d9112260900a6455e9e9181e208a2b05e1f4e85e10e2ca00c471`。

下一项聚焦设备provider作为首因且持有进行中Invocation的实际故障，复核同一D90/IPC/Device
收尾链；不枚举无架构差异的全部调度排列。staged import最终组合、raw-store恢复和C3其它
出口证据保持各自边界，整体项不勾选。

## 69. RNG 持有未完成 Invocation 时的首因故障

`audit-seven-v51-rng-pending-fatal/`的runner与独立`verify.py`通过。沿用v51/formal66与原期限，
六次PM Start已完成；MM及Audit/block/RNG/Entropy实际Ready，raw-store尚未Ready。
Entropy原FillBatch Start成功返回caller-local Invocation `844424946909191`；RNG原Receive
交付Reply `562949970198535`和208字节envelope，随后原Reply::Commit仍复用该Reply。
在这个原用户ecall处仅置PC=0，实际RNG frame及CSR12/0/0被核验，Reply没有执行。

独立校验覆盖完整Start/Receive/Reply wire、Receive envelope revision2/header192、FillBatch
operation、0个inline/1个descriptor word/1个Buffer attachment、原deadline、call identity(1,4)、
endpoint/audit字段，以及origin=current sender的Entropy BootRoot身份（role7、generation1）。
caller-local Invocation handle与envelope call identity属于不同namespace，没有拿二者数值
相等冒充关联；同一原Entropy SourcePending、唯一Start、收到的完整envelope与原Reply handle
复用共同构成这里的关联证据。

本次将要提交的provider status是Unavailable5，epoch/sequence均0。因此证明范围是
“RNG已Receive、仍持有未完成Invocation时死亡”，不声称随机数据填充成功或DMA正在执行。
不替Entropy注入TakeResult/Close，不替其它根声明退出，也没有改变kernel/PTE/ledger。

RNG原ordinary D90之后，raw-store尝试原TakeResult/Close并自然ReadyFailed6，Audit原Drain
被拒绝后自然Exit22/stage4；三次source/idle frame与原ordinary D90各自匹配。PM原返回8后
请求Clock，得到15后自然Exit15/stage4。Entropy没有在故障与PM barrier之间再运行，故这里
没有用户态Entropy Close成功证据；其残留Invocation由原整代IPC收尾负责。

PM barrier后，原continuation完成剩余根D90（含MM一次）、七根published D130、829份唯一
且相关的HS scrub请求/响应。7次final prepare先于effect，7份Completion及双方ack共35项
事件完成后，MemoryControl退役一次；865轮true后下一轮false。死RNG没有再恢复，PM barrier
后没有用户restore。QEMU/GDB已结束，run.raw已删除，未修改生产代码或栈配置。

runner SHA256 `7ffa81bb670213af11e95873e49b25d53ee4d71800b611f676acd0567f76d628`；
observer SHA256 `73275fb5563caf0135b46a7c20d99359de5033684d54dc61a1b23a3d89573de2`；
trace SHA256 `d782bc404256f8863e46e675510b53d516db55879c5008f1766a1db8f3ea4f63`；
observations SHA256 `f3602611f68064fdd6a97a82744fcb77bb5e802e30439f10cdf77b4eb7cdd662`；
verifier SHA256 `c67bafeaf04b30575c7191d7533fddb3557df2ef2603847593a64a59b6450b48`。

### 独立待修：Unhealthy 后仍存活 MM 的终态入口

源代码复核确认：MM当前的Armed/committed/active-root分类都要求healthy Active；兜底的
ordinary terminal-only分类明确排除PM/MM。若另一个root先造成Unhealthy、MM在PM barrier
前恢复并发出Clock/Wait等原请求，dispatcher会在分类处进入formal stop，无法走MM原错误
分支。§69本次没有恢复到MM，不能用这次通过覆盖该缺口。

下一独立切片推荐仅增加exact Ready-MM的终态准入：保留原StartFact/current/handoff/control
及PM barrier证明，非终态请求只返回ProcessExiting；MM原entry_contract_failure产生的真实
非法指令继续走原Ready-MM D90。不得借此开放Unhealthy MM能力调用、合成Ready或改变调度
优先级。按用户授权采用该方向，具体实现与验证单独提交，不混入本次证据记录。


## 70. Unhealthy 后仍存活 MM 的终态准入

按§69和用户授权实施最小修复。新 `validate_formal_unhealthy_mm_trap` 只增加 Unhealthy
条件，继续调用原 Ready-MM terminal source 证明：当前 lifecycle execution 与 canonical
StartFact 必须一致，root 必须是未终止 MM，Ready 已发布，handoff 为 Committed，control 为
Active；原 PM 用户执行屏障与 pending source release 检查保留。没有增加 owner、phase、
公开错误或启动特例。

dispatcher 增加内部 `MmTerminalOnly`，所有 ecall 在构造 request words 与 decode 之前返回
`[ProcessExiting,0,0,0]`，仍要求 ABI continuation 有效；非法 continuation 保持原 stop。
回复重验完整 current/hardware/continuation。复用 PM 现有的
重验后回复函数并按用途改名，不扩展 ordinary terminal 身份证明。MM 原 service_deadline、
Wait/Receive 错误分支调用 `entry_contract_failure`，RV 原 `unimp` 随后进入既有 Ready-MM
Fault/Kernel D90。同步故障与外部中断恢复都认识此路由；不开放 Unhealthy MM 的 Wait、Ready
或能力 effect，也不让 PM barrier 后的 MM 返回用户态。

已有 Wait 分类测试改为在 active-sleep 分类之前核对三种终态 route，避免 rustfmt 换行令
旧字符串断言误报。160项 formal 定向测试通过；formal67 完整 host/cross/ELF/debt 与 signed
raw-image 门通过，kernel host 929项及正式签名镜像语义各通过。保持 Thread/idle 256KiB、
runtime预算240KiB；最深链仍为231,328字节，没有为单帧拆分函数或增加 scratch。

工件冻结在 `audit-seven-v52/`。kernel SHA256
`a085d966a894317e99e653621d6f1cf8ca2e0c04f8a34d850a2671b6c203af5d`；formal67 完整日志
`d2aca4b8e591d282bdf2f6bc3dc479907c247c62bd9cbe20636ab99768fc4181`；signed raw
`cef7cf67891a54d20280474345e2217545c96b83d023585745e36a95e76afeeb`；provisioned raw
`a3329340ecb3c89530f16f91a19cdbb4d37ce637ad011c7b3d837395b925db58`。provision 只追加既有
normal store 输入，前 `(34816+32768)*512` 字节原样保留，前缀摘要
`87315f164b5d943192a70feb1de0a34a450c2dad0f087b43eec578518278a549`。

### 真实 MM 恢复与自然非法指令通过

`audit-seven-v52-entropy-wait-fatal/` 的 runner 与独立 `verify.py` 通过。六次 PM Start、MM
Ready 及 ordinary roles2/3/4/6 Ready 已完成；raw-store 尚未 Ready。Entropy 原 FillBatch
Start 返回 Invocation 后，在原 Many2 Wait ecall 处仅置 Entropy user PC=0。保留原请求、
句柄、deadline、kernel 状态与调度；该轮也没有向 MM 或其它根再注入故障/Exit。

Entropy 的真实取指 fault12 在原 source/idle 栈完成 ordinary D90。随后 MM 恢复原 Wait
结果 `[0,0,13,4294967296]`，发出原 Clock 请求。新 terminal-only 路由回复 `[15,0,0,0]`，
MM 原用户错误分支自然触发 CSR2/stval0；独立验证根据本轮 MM ecall 地址与冻结 ELF 的唯一
syscall 偏移定位原故障指令，并确认其位于可执行 LOAD 段、opcode 是原非法指令。没有用
第二次 PC=0 注入冒充该路径。MM 的 source/idle frame 精确一致，原 MM D90 与 control
revoke 的进入/返回各一次。

Audit 随后自然 Exit22/stage4，RNG 自然 Exit22/stage2；Entropy/MM/Audit/RNG 四组
source/idle frame 一一对应，三个 ordinary D90 与一个 MM D90 分别核对。PM 原返回8后
调用 Clock，收到15后自行声明 Exit15/stage4。PM barrier 后没有任何用户 restore，也没有
恢复已死 Entropy。剩余根由原整代 continuation 处理：七根 published D130，829份唯一且
相关的 HS scrub 请求/响应，7次 final prepare 先于 effect，7份 Completion 与双方 ack
共35项，最后 control 退役一次。864轮 true 后下一轮 false；QEMU/GDB 已结束，run.raw
已删除。这里不声称 WaitMany 已执行或 spec Buffer 内容已逐字观察，注入点是原用户请求入口。

runner SHA256 `0cbc2acaa88e6b750b2ee838126a8711eca4e4c0c55408a6781b092965422cf6`；
observer SHA256 `848d7c43ada9d4b6878dfad400af468d389f442722fcf837a43337fe063e8956`；
trace SHA256 `8d1c1d509f9acad122086f25e253e46110f5a9d1f4f027ec30301761be98a4e6`；
observations SHA256 `d665215245af058c57416ee22dc204c588cbe726aa55d36db07c82a378c83f00`；
verifier SHA256 `ee0bf60c14bb63298afce8eefb326c612f8f00d90a4f950ab3a6a3c8a0abfb62`。

该证据闭合§69明确的存活 MM 终态入口缺口。staged import 最终组合、Audit partial copy 的
source 保留、raw-store 恢复等仍是独立未完成项；2.3/2.4及C3整体继续保持未完成。


## 71. Audit Drain 的真实 partial-store fault

继续§28的预检失败证据，核对现有实现后不修改 production。Drain 在 source prepare、完整
656-byte current Write permit、wire encode 和 source revalidate 之后调用 fault-safe copy；
只有 copy 完整成功才 commit exact source。29项 Audit host 测试通过，包含 prepare 无 effect、
active hole、stale token/slot reuse、最后一条 Drain 清 level 及累计容量不退款。host fixture
不能证明 RV 已写出部分字节后的同步 store fault，本轮直接验证这条汇编与 dispatcher 链。

测试沿用 v52/formal67、原256KiB栈及原启动期限。先在 Audit 原用户调用入口保存目标页原字节，
再在内核 uaccess 入口保存原 encoded record 和 outer CSR/frame。byte loop 完成32次 store
之后，只清 CPU 的 sstatus.SUM 位，使原地址、原 store 指令实际触发 store page fault；
不改 a1、PTE、kernel ledger、Invocation/Wait 状态或 Rust 返回值。这是受控 CPU 访存权限
故障注入，不声称正常单 hart、固定 resident 映射在不可中断 copy 中存在映射撤销竞态。

原 Audit 服务遇到 InvalidUserBuffer 会退出。这里在该原返回后，由外部 harness 通过公开
Clock、Audit WaitOne 和完整原 Drain 请求验证重试；没有修改服务实现或伪造成功结果，也不把
harness 的重试说成服务自带恢复。重试成功返回后继续原 Audit 代码，使其按原 offset 推进。

首份 `audit-seven-v52-drain-partial/` 在注入前因为 SUM 关闭时 GDB 读取用户目标页失败而
结束，未产生 store fault，run.raw 已清理。r2 将原目标字节观察移到用户入口，真实 partial
fault、Wait 保留、原 record 重试及301条 Drain/RawStore Ready 均到达；但 GDB 在 ignore_count
期间仍调用 Python stop callback，前32次造成提前 AssertionError。因此 r2 不算无异常通过。
r3 删除 ignore_count，由 callback 记录 remaining 序列并在624之前直接放行，再取完整证据。


### r3 完整通过

`audit-seven-v52-drain-partial-r3/` 的 runner 与独立 `verify.py` 均通过。每次 store 的
remaining 值精确为656至624，原目标只增加32；SUM 单个位清除后，原 store PC 实际产生
cause15/stval=target+32，SP仍为原copy栈减32，sscratch=1。fixup 返回原copy调用点时，
结果为1，outer sepc/scause/stval 与进入前全等（原Audit ecall/8/0），SUM、SIE、SPIE和
sscratch均已清除，原 current frame 未变。

用户实际看到 `[InvalidUserBuffer,0,0,0]`。完整目标比较证明前32字节等于首次 encoded
record、后624字节等于初始内容；它确实改变了前缀，不能归为零字节预检失败。此时 source
commit/return 均为0。公开Clock后，原stream上的WaitOne仍返回 `[0,0,1,4294967296]`，与
故障前完全一致。重试完整原Drain wire后，source commit恰好一次，用户返回 `[0,656,0,0]`，
全部656字节与首次encoded record一致，EventId仍为(1,1)。

harness随后放回原用户continuation，原 Audit 按offset推进；block/RNG/Entropy/RawStore
全部Ready，结束时299次commit/return均完成。这里没有额外观察CryptoReady，也不把不同
调度产生的299/301条差异当成记录丢失。QEMU/GDB已结束，run.raw已清理；没有新增production
接口、状态、测试fixture或单帧优化。

runner SHA256 `accba74334727ece3d7a756b9a79db0179f897c802c97f6dcf8aed181a90b7d2`；
observer SHA256 `d02c4e9795b072ba223fcdaf5acb9570ebeb1d9f2886d9dada45581581e953cb`；
trace SHA256 `f09f5eb40f2baeec874f0326b04851cba62fcff91e812756f75e340524fbe06a`；
observations SHA256 `420eaa2dc97ae79bd99cba4261b01a6d2322765c786092b8fd1979ad53c56f59`；
verifier SHA256 `faf4e24010fb482412cea0cad60fc0931c5d3bdd432050eae6971c21e83316d4`。


下一项核对容量首因后的完整自然收尾：§29/v13仅观察到实际capacity+1拒绝与同次Start的
AuditUnavailable返回，没有继续PM barrier/D90/final release。不能用Root故障实验直接代签
AuditCapacity首因。2.7/2.4暂保留未完成，后续复用原压力请求和终态观察器补该实际组合，
不新增测试专用账本或重新定义容量策略。


## 72. AuditCapacity 首因的完整收尾与非空 source 保留

继续§29/v13在原AuditUnavailable返回处停止的压力实验。沿用v52/formal67和原启动期限，
截获Block原NoBulk MM Start，随后只通过公开用户请求执行Start、Cancel、Close、Yield、
Clock；每次新Start的operation deadline来自原Clock，不延长machine启动授权、不改页表或
kernel authority。真实capacity helper进入后即停止压力注入，让原错误返回由Block/PM消费。

helper中的三字事实按本轮冻结ELF读取：入口为kernel base+0xdef7c，a4指向24字节；当前
caller的0xdeb02构造a4=sp+0xc0，callee的0xdefa0保存到s1，0xdefca/cc/ce分别读取0/8/16。
完整反汇编留在capacity-layout.txt，kernel SHA仍为v52的a085d966…203af5d；这不是把Rust
结构布局声明成公开ABI，也不从内部Result寄存器反推容量事实。

独立host补测 `cumulative_audit_capacity_failure_preserves_nonempty_source_for_drain`：
先经真实create/dispatched/cancel生成未交付Terminal，保存原prepared Drain及source；
capacity+1拒绝后，Invocation slots、audit occupancy、event sequence和Wait `(1,READABLE)`
保持不变，原token仍能revalidate并消费同一record，最后仅清level、不增加sequence。
测试只读取状态、使用原authority操作，没有伪造私有字段或新增production机制。30项Audit
host通过，包括原容量first-failure、后续root loss保持首因的ledger测试。


### 实际容量首因与整代释放通过

`audit-seven-v52-capacity-terminal/` 的 runner 和独立 `verify.py` 均通过。四次PM Start已完成，
MM/Audit/RNG已Ready，Block仍在Ready前的原MM请求。2,046轮Start/Cancel/Close/Yield/Clock
与2,046条Drain逐项匹配；每次复用原请求形状和当前Invocation handle，最后真正的create
返回事实 `[1,2048,2049]`，同次原Start返回 `[20,0,0,0]`。没有把64个并发capsule压力当成
累计预算耗尽，额外两次累计准入仍属于同代其他真实调用。

停止所有压力注入后，Block沿原代码发出ReadyFailed20及原digest，原source/idle D90各一次。
PM从原Wait得到 `[0,0,u64::MAX,2<<32]`，自行声明Exit16/stage6；没有注入Exit、MM故障或
修改kernel first-failure。原ledger host测试另证明后续Root终止保留AuditCapacity首因。
PM barrier后无用户restore，整代continuation完成余下D90，5个published D130、2个unpublished
fault rollback；829份唯一HS scrub请求/响应、7次final prepare先于effect、7份Completion与
双方ack共35项全部通过。control最后退役一次，852轮true后下一轮false。进程已结束，run.raw
已清理；本轮只增host测试，生产仍为v52/formal67，不再构建等价镜像。

runner SHA256 `7da279593582c3d1beef9f4c5e390f4dcddf1b029388fa3d315374b6deb27948`；
observer SHA256 `bd908a42afa9b0a22e1797b378fbf9931f89785ce43c255674a9a0093d11d2aa`；
trace SHA256 `c438de69b55e6371b434704d57d29ff50f71e07e01a0d33d27c6a72a59893832`；
observations SHA256 `231351ec020fb86e2ba8c474bece8c29a1d49179b5f919d81d9cfa3770a86cf7`；
verifier SHA256 `8bbfaee2f824e18826785ed9bdc1adc2bc5a8405168bbc27ecbd2d9895d18a70`；
capacity-layout SHA256 `b54e590db2f56b76b1a8e54e21acded8e56c92cbc47528e885dabb27e23b7191`。

### 当前镜像的无注入正常出口

`audit-seven-v52-normal-ready/` 同一镜像/normal store，没有任何用户请求、CSR、PTE或内存
注入。六次原PM Start、MM及ordinary roles2–6的完整Ready请求/digest与用户返回0逐一核验，
MM Ready早于Audit、Audit早于Block。301条Drain commit/return一致，并观察到CryptoReady。
RawStore的Ready只由已完成mounted owner的 `publish_ready_and_serve` 发出，失败初始化无法
绕过它；因此这里是当前正常store的mount出口，不是重挂载或unclean recovery证据。

Crypto观察点按当前Entropy ELF复核：唯一ecall偏移0x42fe用于定位加载基址，0xc722加载值3，
0xc734写入当前core的state byte，0xc738观察该提交。源码对应 `State::CryptoReady=3`，
`ingest_batch` 在原SystemSecret页中的sole core安装DRBG/epoch后提交状态；只读取该状态字节，
不读取密钥材料，也不依赖kernel内部Result布局。独立verify重放机器码/哈希检查通过。

runner SHA256 `e62877491c00ffa752a05d545766a266d6bf0b993996b7da7575639b568aba78`；
observer SHA256 `bb348dc1dfa39c319ab48bed7d9c3ff7badd20bf34083899dcf52c917eadad55`；
trace SHA256 `dfac8660f7d09838d8a922f4af47900009eadbf50604a6ec2cf0ac9a6248af61`；
observations SHA256 `6ee1489cc189ac345e9ebe68cfc7c70ee37cde430c1da20a53685318316c9082`；
verifier SHA256 `6c543c603e794256876efe82c04349da990a6998606ee9f5798589038c463775`。

### 2.7 完成核对与2.8剩余边界

| 2.7要求 | 当前证据 |
| --- | --- |
| 固定公开wire与exact handle/generation | Native6/InitialHandlePlan4、原typed producer/dispatcher、formal67；当前30项Audit测试中的materialization/activation/release与stale observation拒绝 |
| BootWired spool上界、SYSTEM终止预留 | formal67真实七根artifact/签名raw的2048条、328页spool；原generation ledger独立Root终止槽；实际capacity+1与后续全根D90 |
| copyout与Wait联合交付 | §28预检失败、§71真实partial-store/同record重试；prepare/drop、最后Drain清level且sequence不增的host测试 |
| stale及容量耗尽保留source | 原stale token/slot reuse测试；本轮非空Terminal下capacity+1拒绝后原token仍可消费、Wait不变 |
| 终态不新增可失败步骤、Audit死亡不反锁D90 | 原预留source/capsule与bounded Wait batch；§61 Audit首因死亡、§70 Audit自然successor退出以及本轮容量首因完整final/ack闭包 |

据此勾选2.7，不再把上述已闭合条目重复当待办。2.8的当前正常mount/CryptoReady/跨64条消费、
七根接线与退出/累计有界失败已有证据；仍缺少“暂停Audit消费、其他根继续产生记录”这个实际
运行组合。partial-copy试验并未让其他producer在暂停期间持续运行，累计压力实验也一直让Audit
Drain，不能冒充消费者停顿证据。下一切片聚焦该组合；2.8、2.4其它范围和C3整体保持未完成。


## 73. Audit 消费者停顿与并发槽耗尽

沿用 v52/formal67 和已确定的 256KiB Thread/idle 栈。本轮只补 2.8 的消费者停顿场景，
不改生产代码、不优化单帧。Audit 在首次原 Drain 用户入口改用公开 Yield，使其他根继续
调度；Block 在原 NoBulk MM Start 处执行公开 Start/Cancel/Close/Yield/Clock 循环，每次
operation deadline 仍取自真实 Clock。没有写 kernel authority、页表、审计记录或返回值。

`audit-seven-v52-audit-stall/` 已由 runner 和独立 `verify.py` 核对：Audit 63 次 Yield 成功、
零 Drain，其他根完成 62 轮调用后，原 Start 返回 `[20,0,0,0]`。累计 capacity helper 未命中。
立刻停用压力注入，Block 原错误路径自行发出 ReadyFailed20 和非零 failure digest；这里的
failure digest 不是 ReadyContract digest。PM 原 Wait 返回 Terminal，随后自行 Exit16/stage6。
没有替服务注入 Exit，也没有让 MM 产生额外故障。

Block 的 source/idle D90 各一次。失败后只有 PM 恢复用户态，MM 沿整代 continuation 收尾；
PM barrier 后无用户 restore。5 个 published、2 个 unpublished 根完成回收，829 份唯一
HS scrub 请求/响应逐项匹配，7 次 final prepare 先于 effect，7 份 Completion/双方 ack 共
35 项事件完整；control 最后退役一次。852 轮 true 后下一轮 false，进程和 run.raw 已清理。
Audit 没有在 barrier 前恢复原 Drain，因此本轮证明有界拒绝及自然收尾，不声称消费者恢复。

返回 20 且 capacity helper 未命中，还不能单独排除 Audit source 无效。为固定拒绝来源，
另用同一镜像短程重放，只读观察实际 ELF 的 audit_slots 无 Vacant 分支，然后在同次用户
返回处停止；整代收尾证据继续使用上面的完整运行，不重复跑 829 页回收。

runner SHA256 `ad82c74b64d3802032dd269a609d52e291a5be8798faf8a689b53a5d41557bb2`；
observer SHA256 `17598d99cbc6c3465a8bc80d31fc81fc47fe83bdc6e85c92665a75e5d790a7c4`；
trace SHA256 `7a37cc96e5a936391d27d05c8d19f8bfa3651383e87da785b1e067741618007b`；
observations SHA256 `a7e791535ec18ca8f9951aa6c6058f614c4522639023509c3e962ac6dc8b08f5`；
verifier SHA256 `1fd4555e5597ec560be56cbb917aa6a2e76df69f18d23e553f3fbb8f1f7e512c`。


### 拒绝分支的只读复核通过

`audit-seven-v52-audit-stall-branch/` 同样完成 62 轮调用、63 次 Audit Yield、零 Drain。
冻结 kernel 的 `create_with_audit_failure` 中，0x15b392 将扫描长度设为
`0xc000-0x400 = 64*0x2f0`；0x15b39c 读取槽状态，0x15b3a0 在状态为 Vacant 时跳过拒绝。
非空槽使计数加一、长度减去 0x2f0；0x15b3b2 继续循环，耗尽才到 0x15b3b4 的
`li a0,20`。本轮该点只命中一次，实读 a1=0、a2=2、a3=64、sp+0xe0 的计数=64，
current frame 与 Block 原 Start 一致；随后同次用户返回 `[20,0,0,0]`。

这里 a3 已被循环体改成计数，不能将它误读为最后一个槽的状态。完整机器码、冻结 kernel
SHA 和独立 verifier 一起固定该观察约定；没有推断私有 Rust Result 的 ABI，也没有改写
计数或槽状态。该分支位于原 admission/source 和 Invocation 空槽预检之后，因此这次确实
是并发 Audit 槽耗尽，不是 source 漂移、Invocation 槽耗尽或累计 2048 条额度失败。
短程运行在同次 Start 返回处结束，未宣称它另行完成终态回收。

runner SHA256 `b19baf5b0399d64e06c5c9c248ce332ed73c6938b5231d671435b5d7f8e97777`；
observer SHA256 `4293bb8d5d1525fa73487f19464dbdd6b597bb9f91f63911d2a63686069581b6`；
trace SHA256 `20835a316dff574ba40c151d29bb11a4913749a8ae360016b1312ff0f821cbad`；
observations SHA256 `78f0df8a8f63a2c91cfcffdb7b8b76e411555f13f1e6cb52b55f8aae08a5d33a`；
verifier SHA256 `9aeb2400371b9a960a42b61565bce34a3aaba8b4988d03bc294efc5f4490a7ef`；
layout SHA256 `a0e75dd4f7b0f968cad4cff41e6d01dd9bad715f03e6a4b5e00fd6213c500f6b`。


### 2.8 完成核对

七根真实 ELF/artifact、签名 raw、Native6/InitialHandlePlan4 以及 MM→Audit 启动顺序已由
正式门和当前正常运行核对。§72 无注入运行完成全部 Ready、mount/CryptoReady 和 301 条
Drain，跨越原 64 槽；§61/§70 覆盖 Audit 退出/死亡，§72 覆盖累计有界失败，本节补齐
消费者停顿、并发槽有界拒绝及自然收尾。据此勾选 2.8，不再以缺少消费者停顿为由重复验收。
C3 整体仍未完成；后续按原 2.2–2.5 逐项核对剩余要求，尤其 raw-store 重挂载/unclean recovery。
不增加新架构实体，不展开 C4 或审计持久化协议。


## 74. 签名七根启动收口与同盘 RecoverOpen

上一轮2.8完成后，重新按2.2原要求核对已有证据：v52/formal67从实际七根ELF构建signed raw，
`formal_signed_raw_image_passes_kernel_root_semantics` 回读认证同一镜像；外部签名使用用户已
授权生成的测试密钥。冻结manifest的kernel/profile/boot/七根ELF及formal.log摘要全部一致，
正式门已通过host/cross/ELF/debt和签名raw验证。§72的无注入观察器只用QEMU加载boot stage，
kernel与roots由签名raw取得，六次原PM Start、MM→Audit顺序、全部Ready、mount/CryptoReady
和301条Drain均通过；2.6–2.8前置已闭合。据此勾选2.2，不再把已通过的正常启动当成待办。
C3整体、ordinary/PM故障矩阵和2.5剩余出口仍分别验收。

### 同一持久磁盘跨两次实际启动

本轮保留第一次正常运行后的磁盘，再作为第二次QEMU的唯一磁盘输入。两次均沿原
`verify_mount -> commit_boot_session -> publish_ready_and_serve` 路径；无用户请求、页表、
CSR或kernel状态注入。到全部Ready/CryptoReady后由host harness SIGKILL QEMU，未调用guest
Close或shutdown。两次观察器分别记录301、304条Drain，原PM Start的ClockEpoch分别为1、2，
对应原ledger从durable boot attempt取得的epoch；不能把首次启动的1当成所有运行的常量。

| 输入/结果 | anchor generation | session | sequence | clean sequence | unclean count | selected transaction |
| --- | --- | --- | --- | --- | --- | --- |
| 原formatter normal区 | 1 | Closed | 0 | 0 | 0 | 无 |
| 第一次post.raw | 2 | Open | 1 | 0 | 0 | Open，base=1 |
| 第二次post.raw | 3 | RecoveredOpen | 2 | 0 | 1 | RecoverOpen，base=2 |

第一次镜像SHA256 `deb1cb1b8b230d5792cd28eb26f2e8b6519af404001d56a150bd619906f11d68`，
正是第二次启动的输入摘要；第二次post.raw为
`f26e70b8791cd29435c172cd5a4a5d9d900e0054db06a1682ad7624d198a96ba`。
原始输入仍为v52的 `a3329340ecb3c89530f16f91a19cdbb4d37ce637ad011c7b3d837395b925db58`。

独立只读host inspector复用shared公开anchor/control parser、transaction binding及带domain/
anchor index的`raw_store_anchor_page_digest`。链式verify逐项比较前一anchor与后一transaction
的base generation、session、capacity、cursor、charge、全部root和完整anchor digest；proposed
事实与selected anchor全等。Object/Ref/Receipt根保持EMPTY，allocation COW每轮新增一个tree
页和一个transaction页，charged bytes依次126976、135168、143360，不能误要求元数据charge
不变。第二次Ready仍必须经过生产的allocation/transaction/tree/physical write-set完整校验，
这里的host inspector只作独立磁盘事实核对，不复制或代签完整mount consumer。

BootControl由HiveBase按原协议写入：首轮B页0x2000、第二轮A页0x1000变化，selected record
与boot attempt依次为(1,0)、(2,1)、(3,2)，始终绑定同一LastGood slot/bundle identity。
其余protected prefix、两个签名slot逐字不变。第一轮runner原先错误要求整个prefix不变，
在QEMU结束之后因合法BootControl更新而退出1；保留原runner/退出日志，并从已完成trace
重建observations后独立核验，未重跑或替换运行证据。后续verifier另修正首次epoch常量、
元数据charge不变和把anchor绑定摘要当普通页尾digest的错误假设；均按原源码契约核对。
第二轮runner与两份Ready verifier、链式verify最终全部通过。

证据目录为 `audit-seven-v52-remount-first/`、`audit-seven-v52-remount-second/` 和
`audit-seven-v52-remount-inspector/`；最后一处包含只读工具源码/锁文件/二进制、执行说明、
磁盘事实、链式核验及逐文件SHA清单。清单SHA256：
`fa8cc2205c009052055a02aee5eb97d628a7bb4a6cc3b24618ba2ac5eb9ba7c0`。
运行进程均已结束，run.raw已移走，两个post.raw作为复核输入保留。

该证据闭合C3零client-domain下的重挂载和已挂载后异常中断的RecoverOpen成功路径。
不作为物理断电/torn-sector、事务中途crash矩阵、非空client对象恢复或POWER clean shutdown
的证明；后几项仍按各阶段原有门验收。生产代码、v52镜像及256KiB栈均未修改，不为此次
验证增加公开接口。2.5须继续汇合root failure/final release及其剩余适用边界，暂不勾选。


## 75. B3e 完成核对与 PM 硬件故障收尾

本轮先按原2.3要求核对dispatcher、proof和真实运行，不为root名字排列组合另加门。
ordinary的Exit/Fault/ReadyFailed分别进入已有handler，共同经过
`finish_formal_ordinary_terminal_after_d90` 的current/StartFact/health、Wait/publication和AS
联合预检，再切到idle栈。`commit_formal_ordinary_terminal_in_place`只消费原token，依次提交
D90、thread freeze、future wakes、硬件AS切换及successor；硬件一致性断言仍保留，不新增
authority查询或IPC。返回用户或resumable idle之前均调用`FormalTerminalScratch::empty`。

| 2.3原要求 | 当前证明 |
| --- | --- |
| ordinary三种正式终态入口 | §61 Audit Exit/Fault、§62 Audit ReadyFailed；§69 RNG fatal、§70 Entropy fatal和§73 Block原ReadyFailed分别经实际dispatcher |
| source/idle两栈域 | formal67的两个栈域ELF门及§61/62/69/70/73实际source→idle入口；Thread/idle仍256KiB，runtime240KiB |
| 不可失败提交尾段和scratch清理 | 当前tail源码；formal67的`formal_ordinary_terminal_tail_has_no_late_authority_or_ipc_work`与`terminal_scratch_rejects_out_of_order_entry_and_erases_before_reuse`；§69/70分别7/8次实际scratch空检查 |
| host对抗门 | formal67中exact D90 Wait漂移、registration重复/stale/ABA、publication集合遗漏/重复/身份漂移、future wake拒绝退出process，以及canonical root health/provenance错误均通过 |
| successor实际时序 | §68四个ordinary successor各自D90；§69 RNG死亡后raw-store ReadyFailed/Audit Exit；§70 Entropy死亡后MM自然fatal与Audit/RNG Exit；§73 Block失败后PM原Wait/Exit |

重新读取上述observations：source与idle帧逐项匹配，scratch清理成立，均无unexpected stop，
后续七根final均结束。ordinary validator按canonical身份工作并排除PM/MM，不存在按Audit、
RNG或raw-store名字选择的额外terminal实现。因此“其余SYSTEM根和successor仍待核对”是
后续证据已经覆盖的过期备注，勾选2.3。PM整代事务仍由2.4独立判断。

### 2.4当前资源闭包核对

`formal_progress_generation_exit_rust`按原journal顺序推进root D90、IPC、Device、runtime
layout、AddressSpace和final wave。每阶段要求current inactive及Wait注册为零；IPC关闭依据
原provider Closing，Device完成须取得exact HiveBase quiesce/release grant，DMA window/pin/
attachment也由原authority回收。后续AS阶段在IPC/Device或runtime layout未完时拒绝。
`preflight_typed_final_release`再要求原IPC/Device receipt、无未发布handle staging及完成的
AS reclaim；fault-domain、所有handle和共享Buffer/Device引用数在首个final effect前联合预检。

同gate先释放PM观察，再提交全部根Completion和双方ack，最后才退役MemoryControl或原
pre-Ready registry。`generation_root_reclaim_complete`核对整个canonical集合，部分Completion
不被当成成功。§59/66/67覆盖unpublished/未Ready MM，§61/68–73覆盖published与Unhealthy；
这些证据不会由新的“资源全绿”摘要替代。

剩余明确差异是PM硬件fatal进入上述完整闭包：§35–36的v19/v20 PM fault只到跨栈/D90，不能代签
后续已有MM/设备的全代释放。用v52在全部七根Ready后，原PM下一次用户ecall处只置PC=0，
让真实instruction fault进入`formal_handle_pm_terminal_fatal`；本轮补这一条组合，不注入Exit。
§67 staged-import Retry组合在当前同步production transport没有可达返回路径，按§68保留
为未来该模式启用时的验证债务，不通过伪造Result或增加production测试接口制造覆盖。


### 实测结果与完成判断

v52 `audit-seven-v52-pm-all-ready-fatal/` 已完成，runner退出0，独立`verify.py`通过。
六次原PM Start、MM与五个ordinary Ready请求/成功结果均与冻结profile一致。只改一次用户
PC=0，实际PM fault为`scause=12, stval=0, sepc=0`；原请求字不变，没有注入Exit。
PM fatal handler、source→idle、D90/current清除均命中；barrier后没有用户restore。
MM由kernel continuation提交一次D90，七个published AS均完成D130；829个唯一resident
scrub请求与实际HS响应逐项绑定。35个final事件中，七个prepare先于首个effect，随后七根
final return、Completion及双方ack全部完成，MemoryControl退役一次。867轮返回true后
下一轮false，无stop或Python错误；运行进程和临时run.raw均已清理。

| 2.4原要求 | 完成依据 |
| --- | --- |
| PM丢失及Unhealthy，有界推进 | 本轮全Ready PM硬件fatal；§59、§61、§66–73原PM错误退出与不同已启动根组合；均由既有journal推进到结束 |
| WaitSource/Endpoint闭包 | D90关闭用户注册与唤醒，IPC按原Closing回收；final预检零waiter及真实IPC closure receipt |
| Device、DMA及AS闭包 | exact HS quiesce/release、attachment/pin/window回收在AS前；本轮七个D130与829个真实scrub，早期未发布路径见§59/66/67 |
| final和Completion闭包 | 全根prepare及共享引用数联合预检；published/unpublished使用各自typed proof；七根Completion与双方ack全部结束后才退役control/registry |
| barrier后不再Running | 原恢复准入绑定canonical PM termination；本轮barrier后零用户restore，既有host漂移/重放拒绝门通过 |

这里的WaitSource闭包遵循D131：Audit死亡后关闭用户读取权和Wait注册，内部generation
source及未交付记录保留至重启，为其余D90留出终局记录能力。它们不是遗漏回收的进程资源，
不能为了字面上的“全部释放”删除这项既定留存。结合上表，勾选2.4；2.5继续独立完成整个
C3出口的汇总核对，C4尚未开窗。

本轮证据SHA256：
- runner：`39e2e0d36a5768eafc67be4e094e4517cc29ca65f8584fed1296c4db5a90f6d1`
- observer：`3204de12716c3a125ea3e9fa643b64ac5012b4da846c5b50cbf9812fd0597203`
- trace：`b8bf7e1368200225cf95486f89049b42acd8a9fe1e2da7782795945898b1729d`
- observations：`3f3df04c237a336c4a7d63fafb62065fcc597ec2f0de8dc52f9f167612c30a74`
- verifier：`b10843e395d29ddaa03e4b0cc7f147e94dd339c42af1e6bcc1c88af5a8c80ad7`

用户再次明确内核栈可保留较大容量，不必持续优化单帧。沿用已落地的Thread/idle 256KiB、
runtime 240KiB及16KiB入口余量；bootstrap64KiB和HS128KiB仍各自验证。只有完整调用链
超出预算或存在实际正确性问题时才处理栈布局，不为降低单帧数字另加scratch或拆分机制。
本轮未修改生产代码，沿用v52/formal67及最深231,328 bytes的证明，不重复完整构建。


## 76. C3 完整出口核对与 block 边界数据面

本轮按closed-world §15.1–15.3及tasks 2.5原范围核对，不把C3完成扩大成M1或整个umbrella完成。
正式生产仍为v52/formal67；比较`42500a0..b468119`，唯一Rust变化是cfg(test)下非空Audit
容量拒绝测试，生产路径和冻结工件未变化。全部冻结文件SHA重新核对，formal67的929项kernel
host、signed raw回读及host/cross/ELF/debt门仍适用，runtime最深231,328/245,760 bytes。

| C3出口 | 本轮复核依据与边界 |
| --- | --- |
| 同一signed raw提供kernel和exact七根，只先PM | §72/74；normal runner只有`-kernel boot.elf`和同一raw drive，无kernel/root loader；六次原PM Start、MM→Audit→driver顺序与profile全等 |
| Inventory Discovered→Bound→Frozen | kernel `boot_runtime::bind_production_generation`消费原source及generation，`boot_private_handoff`的Bind/Freeze client完整关联响应；HS `BootPrivateHandoffOwner::bind/commit_terminal`校验原kernel/bound/source，先撤source再commit Frozen。PM与Device正常路径必须经过此门；formal67有mandatory binding、字段漂移与freeze-before-resident拒绝测试 |
| SYSTEM vCPU route和VMID | `KernelBootstrapMachineProfile`从machine profile建立唯一SYSTEM workspace/vHart/VMID；`BootWorkspaceGStageOwner::from_boot_execution`绑定实际receipt/root，`admit_boot_gstage_route`要求decision hart同时属于inventory enabled和online集合；启动前exact VMID closure，正式Device/RFENCE继续核对同一owner。C3当前单decision hart；全部enabled hart调度与资源矩阵继续属于后续M1/C6，不改为当前入口要求 |
| raw-store mount及unclean recovery | §74；原正常Open后host中断，同一post.raw二次实际启动得到RecoverOpen及CryptoReady；canonical anchor/transaction、BootControl和磁盘摘要全链核对。零client domain的已挂载后中断，不代签事务中途crash或POWER clean shutdown |
| virtio-rng→Entropy Ready/CryptoReady | §72无注入观察器核对冻结ELF的真实CryptoReady提交点与全部Ready；§69/70分别验证RNG挂起请求与Entropy故障闭包 |
| root failure、published/unpublished final release | §75已逐项完成2.3/2.4，覆盖ordinary三种终态、PM/MM早晚故障、Unhealthy自然退出及整代资源/Completion双方ack；Audit容量、停顿、partial-copy按§71–73分别验收 |
| 不建立normal workspace | 当前generated profile七根均为同一SYSTEM workspace；`system_boot`的C3 raw domain bindings为空、ObjectPut staging为零，正式raw-store复用该配置且未经授权不进入业务handler；C4 root/身份/用户admission未接入 |

本轮再次执行v52 normal、PM/Entropy fatal、capacity、stall及其refusal分支、partial-copy的
独立verify，v51 MM各阶段/RNG pending与v47 Audit三类终态的原工件verify也全部通过。
remount两次Ready和磁盘链verify均通过。复核时链式工具接受绝对路径会把其派生chain.json中的
路径写成绝对形式；按证据README原命令重新执行后，原逐文件SHA清单全等。原trace/磁盘未改，
不把重新核验当成一次新QEMU运行，也不把历史v47/v51工件说成v52实测。

### 剩余 block 边界验证

当前block从真实设备configuration取得capacity，driver-local queue以授权normal namespace
容量作checked `lba + block_count`，再由namespace唯一映射成physical LBA交给共享现代VirtIO
request planner。host已覆盖overflow/越界/Buffer长度，正常mount和RecoverOpen已有真实
Read/Write/Flush；但保留的运行记录没有直接读取namespace末块的证据。

用原raw-store启动Read作外部平台harness边界探针：保留原Endpoint、snapshot descriptor、
Buffer、deadline和全部Start/Wait/TakeResult/Close，只在用户ecall前改Read的LBA。
每case使用独立测试盘，normal区中点/末页放入不同可复算标记，验证实际owner Buffer copyback；
boot受保护区及签名slot保持原输入。首段、中央、末页及首个越界页各有明确结果，原Close
完成后由host停止，不让raw-store mount parser把探针标记当正常元数据。不新增production
测试接口，不用修改kernel状态或伪造返回值制造成功。2.5在该运行结果核对前保持未完成。


### 四组实际 Read 与 C3 phase exit

同一r2 runner的四次独立QEMU运行均退出0，随case保存的独立`verify.py`全部通过。
原公开DescribeNamespace返回capacity=63,488、logical block bytes=512；每次沿原8-block
Read/Wait/TakeResult/Close，不替换descriptor、权限、deadline或返回值。中点与末页fixture
使用不同逐word标记，独立verify从原provisioned盘重建全部fixture并逐字核对，只有这两页
可变化。三次合法Read返回Success并交付exact4096 bytes；越界返回provider InvalidRequest(1)，
owner Buffer逐字保持原值；四次TakeResult均为`[0,48,0,0]`，原Close均`[0,0,0,0]`。

| case | normal LBA / count | 结果 |
| --- | --- | --- |
| first | 0 / 8 | 首页与fixture anchor逐字一致 |
| middle | 31,744 / 8 | 中点标记逐字一致，证明真实copyback |
| last | 63,480 / 8 | 覆盖最后合法block 63,487，末页标记逐字一致 |
| past | 63,488 / 8 | 首个越界起点被拒绝，Buffer未变 |

证据路径：`target/c3-test-generation-20260907/audit-seven-v52-block-boundary-{case}-r2/`。
每处包含run.py、observe.py、trace.log、observations.json、verify.py、verification.json与
fixture.raw；run.raw和运行进程均已清理。公共runner SHA256为
`ab217ecdc6d2610bc879ffaae4f1ad7bfc475a64f94d47c94c3227a87a3a5fd5`，独立verifier为
`08fa862def1c8f31a762ec2bef63f28e34e3f70304b14b6744131cc694b5dfb8`。

| case | trace SHA256 | observations SHA256 |
| --- | --- | --- |
| first | `0089d4a0f859340592c137447d407fffd803ffb4b2657271152e3fdc524ebbb8` | `65adf37997520e3a9368689db7f400dce48158873aa7df18ea4dbac1c3f86051` |
| middle | `8b7d79aa788c486339ab3dc67018cadc039110e9dda83756cac47e4d9637352a` | `802b0fb91d00a779f87f17445c43e85a20a3c0a8319441cb22aeb3df33bab779` |
| last | `14d24400844c53d21658386adf300b52f795a1b5ae4e83292a68f2aff3802f27` | `80b1c350e7d2b74722296bdda8fc64d36bc86c9ff0e0df85413cdc77e2bab579` |
| past | `1d2f4a8b2fef48b6817c4fa5f2575daafeddf1909436f4bdf736c64264dc3a6b` | `43106baabc7929fe283adefdb7e441f24fea38648963ecdb782c495db505d115` |

最初runner在生成observer前发生局部变量预检错误，尚未创建QEMU；原文件及失败说明保存在
不带r2的first目录。后续由主代理独占r2文件，复核Start返回a1中的Invocation、raw用户入口、
trap类别与公开envelope布局后才运行。这里没有失败guest执行被重写成成功。

边界实验按已完成Read/Close结束，不要求marker盘继续mount；C3正常启动/CryptoReady和
真实恢复仍由§72/74的无注入正常盘证明。结合本节出口表、§75终止闭包和formal67，勾选2.5，
C3记为**EXIT REACHED**。这不代表C7 production cutover、长期任务VERIFIED或整个目标完成。

### 下一窗口的输入

D125/D128/D131已确认C4为新的exact十一根generation，只做无用户准备，C5才执行首用户
enrollment/admission与普通程序启动。现有SYSTEM root的零requirements codec、opaque lifecycle
IDs与RootImagePlan不能冒充ordinary package schema。shared已有512-byte BuildProvenance
attestation和typed验签结果，可在C4复用；独立provenance roster/epoch的manifest输入仍需设计。

下一步按tasks 3.1交接，再依次固定ordinary requirements/PackageRevision preimage与正反corpus、
独立provenance信任配置及boot-key隔离、full Native manifest与first-published-wins/reply-loss
恢复。三门未闭合前不实现Package root artifact、policy page或runtime state core；也不为复用
空requirements而改动已冻结C3的身份或输出。未决取舍按用户授权推荐并记入本临时文档。
本轮只修正Native ELF及plan当前验收口径中的旧六/十根和Entropy哨兵描述，保留带日期历史记录。


## 77. C4 开窗：先固定内容依赖，保留服务身份的独立键域

C3出口已在§76和`a501ebb`完成，本轮完成tasks 3.1交接，唯一ActiveBatch改为
`C4-PACKAGE-DESIGN-GATES`。它只允许设计、共享wire与canonical corpus；Package root、
Identity/Credential/assembler runtime与新machine policy输入都还没有开窗。

先核对现有输入：D92-B已经确定self content/runtime semantics/requirements与resolved binding
分离，SYSTEM root producer只编码空requirements；shared已有BuildProvenance attestation及
不可伪造的typed验签结果，但没有ordinary requirements或完整manifest。lifecycle中的opaque
PackageInstance/AssemblyRevision ID也不是装配图格式，不能拿来代替canonical graph。

### 本轮采用的取舍

| 取舍 | 为什么这样定 |
| --- | --- |
| 内容表只有RuntimeCode/Resource，服务表仍按InterfaceId | workspace正文明确ContentBindings与ServiceBindings分离；复核时撤掉最初把Service放进同一kind的设想，避免把文件slot和IPC服务键压成一类 |
| slot为包内非零u32，严格递增 | 它只标识consumer声明的内容槽位，不是全局provider注册；同provider可用于多个独立slot |
| provider为32-byte logical PackageId，不是内容hash或签名key | 包版本/构建可以变化而logical identity保持；字段相等只证明满足声明的一项条件，provenance及workspace policy仍须独立验证 |
| VersionRange用三个u32的半开区间，upper显式可缺省 | 可以直接比较，不引入字符串求解器；精确版本用字典序successor表示，MAX用无上界闭合；当前不接受prerelease/build metadata/通配符，不静默normalize |
| RuntimeCode必选，Resource可optional | DT_NEEDED对应实际装载边，不能在运行时再找缺失provider；optional内容在装配结果显式缺席，声明变化仍改变self revision |
| DtNeededOrdinal留在单个ELF，核心record由manifest/note共用 | 多ELF包中，同slot可能位于不同局部ordinal；将ordinal塞进包级record会错误合并两个索引域。复用slot要求核心约束全等，不求交或覆盖 |
| 24-byte header、160-byte record、最多64个record | 10,264-byte完整表可一次有界校验，无指针追踪/变长表达式；这是格式上界，不预置solver/运行资源配额，超界拒绝而非截断 |
| 单一shared no_std codec，独立golden bytes | host producer与VU parser消费同一格式；不引入第二个host-only package语言或动态registry。fixture由主代理按规范直接构造，不用被测encoder自证 |

定量规格已写入`docs/interfaces/storage-formats/package-content-requirements-v1.0.md`，D92记录、
Native/Package Store正文与interface索引同步。logical PackageId没有新增铸造服务；ABI/symbol
摘要也只是无权威字段，实际contract与ELF投影的验证不能由非零检查代替。共享parser不解析
ELF、不验签、不选择provider，不产生handle或已授权事实。

内容表不能独自关闭原PKG-1设计门：ServiceRequirements、full Native manifest、symbol-version
canonical投影/NT_SOS_IMPORTS外层、完整PackageRevision preimage及双合法closure身份corpus
仍需4.2；manifest独立provenance roster/epoch在4.3，first-published-wins与reply-loss持久恢复
在4.4。空symbol set的正式digest也由Native投影门给出，本轮fixture只用明确标注的wire测试值。
不为复用这张表而改写C3 root v2的空计数与preimage，C3工件保留原身份。

用户已授权未决按推荐继续，本轮无需再等逐字段确认；尚未规定的后续格式仍明列待办，
不能被本轮codec或OpenSpec切片完成替代。Thread/idle仍256KiB，不处理单帧优化。


### 4.1 实现与验收

唯一实现为`shared::package_requirements`：借用整表的`PackageContentRequirements::parse/get`、
值类型`PackageContentRequirement`与`encode`，附版本比较/精确范围。没有新增依赖或feature。
复核删除了重复RecordView、constructor、parse/error别名和无消费者的encoded_len；后者在
拒绝超大计数前仍会求值乘法，可能debug溢出，直接移除避免多余接口。160-byte值直接返回，
不为单帧大小增加scratch或包装层。parser先限count再计算长度；encoder先完整校验再写。

六组测试使用独立344-byte golden，逐字段检查两种kind及所有摘要、pin、版本字段，并覆盖
未对齐输入、全部截断位置、尾部数据、未知kind/flags、header/record保留值、零slot/identity、
重复/乱序、非法upper/范围/symbol、空表、64/65条、版本进位与MAX精确范围。容量不足或后续
record非法时整块output保持原值，成功时尾部保持原值。

实际验证（rustup stable的cargo/rustc配对）：

- `cargo +stable test -p shared --lib --features machine-generation,raw-store-format`：247 passed，含新增6组。
- `cargo +stable check -p shared --lib --target riscv64gc-unknown-none-elf`：通过，默认空features、no_std。

子代理最初用默认features跑shared测试，遇到已有system_boot测试引用受feature控制的
`audit_ready_contract_digest`；改用现有machine-generation/raw-store测试组合后通过。最初Homebrew
cargo找不到RV64 core也属于工具链配对问题，切到已有rustup target解决，未改其他模块或安装工具链。
只关闭tasks 4.1；4.2–4.5和整个C4设计门继续开放，不以codec验收替代QEMU或生产cutover。

低消耗子代理对最终codec/规范只读复核，未发现实际缺陷；再次确认长度检查先于offset读取、
count有界乘法、canonical字段和encoder零写入。规范不规定容量不足与record非法同时发生时的
错误优先级，只规定任何错误都不能发布部分输出。


## 78. C4 服务依赖表与完整manifest的身份边界

承接`6f2fc96`的4.1内容表，这轮推进4.2。先核对Package Store/Native/IPC/workspace正文、
实际shared invocation_policy与kernel lifecycle ID，而不是从现有root单ELF格式添几个字段。
完整字段归属与验证计划写入`package-manifest-design.md`；本轮没有宣称4.2已完成。

### 采用的决策

| 决策 | 原因和影响 |
| --- | --- |
| 服务表只含InterfaceId、exact InterfaceRevision、whole contract digest；全部mandatory | 延续consumer+InterfaceId键域。当前没有operation子集或optional服务缺席协议，不预置求解分支；candidate/provider与实际调用权限由装配策略决定 |
| InterfaceId沿用现有服务的两个u64，wire逐word LE，按word0/word1数值字典序排序 | 不引入InterfaceId铸造服务或复用16-byte EntryContractId；明确排序，避免不同工具按LE bytes得出不同canonical表 |
| 24-byte header、56-byte record、最多64条 | 有界且无需offset追踪；上界3,608 bytes，不涉及kernel registry容量或runtime预留 |
| 完整manifest保留对象、入口、导出、服务、状态、runtime与多variant特征 | 不将普通包缩成资源包或单ELF包；包内布局可保留，分类/执行语义必须显式，不能按后缀猜 |
| interface contract不能复用304-byte effective InvocationPolicyRule编码 | 该编码含资源、outstanding、deadline；直接纳入会让部署预算改变自身revision。协议结构/行为及bulk terminal语义进contract，实际资源与授权进Assembly |
| ordinary PackageRevision推荐hash一个canonical完整manifest，manifest承诺原始object hash/length | self objects必须逐个重算再promote，不把load-ready bytes或provenance当内容权威；具体外层wire与对象hash域仍待定量定稿 |
| 装配图以本地节点/边表达，排除自身摘要、live handles和反向引用装配的LoadPlan | 避免identity循环。kernel AssemblyRevision和PackageInstanceId仍是authority维护的u64局部名字，不能截断hash或把disk整数直接admit |
| instance相等性取相关exact closure/策略投影，不包含整幅AssemblyHash | 保留增量reconciliation；无关action变化不迫使全部instance重建。闭包按有限图投影，不递归hash provider instance，也不为此禁止服务依赖环 |

服务表规范为`docs/interfaces/storage-formats/package-service-requirements-v1.0.md`。
完整interface contract必须同时绑定transport结构和versioned业务协议；request/reply、错误、
operation-unit解释、cancel/replay/stream/right/audit语义都不能被一个未核对的digest省略。
本轮服务表只检查非零digest，明确不证明这些语义或真实provider存在。

两个低消耗子代理分别核对现有接口类型/权威边界与identity依赖，均确认：ServiceBindings没有
通用DAG要求，EntryContractId不能借用为接口ID，kernel已有u64 lifecycle IDs不构成持久装配图。
启动Ready互等的可运行性仍需startup contract，不能由图能编码推导出来。

### 实现和实际证据

`shared::package_service_requirements`提供ServiceRequirement值、借用整表的parse/get与encode，
无新增依赖/feature/registry。136-byte golden由父代理按规范独立生成，含两个不同revision和完整
可核对digest的record。主代理复核后删除了子代理重复的View/free-parse包装，修正尚未运行测试中
重复ID的容量样本、错误reserved字段及越界offset，随后才执行验收。

新增5组测试逐字段核对golden、独立encode、未对齐get、全部截断位置、尾随/未知格式字段、
零ID/revision/digest、重复/乱序、数字排序255/256、64/65容量及所有小output与后置非法record
的零写入。全部ID比较按Rust array的数值字典序，与规范一致，不按编码字节排序。

实际命令使用已安装rustup stable（cargo/rustc配对）：

- `cargo +stable test -p shared --lib --features machine-generation,raw-store-format package_service_requirements`：5 passed。
- `cargo +stable test -p shared --lib --features machine-generation,raw-store-format --quiet`：252 passed。
- `cargo +stable check -p shared --lib --target riscv64gc-unknown-none-elf`：通过，默认features/no_std。

另一子代理对最终codec/两个文档只读复核，未发现实际缺陷。C3生产输入、kernel策略、256KiB
Thread/idle栈保持原样；没有QEMU或完整promote验证声明。4.2继续开放，下一步是canonical
interface contract及完整manifest外层，再做真实Native note/符号投影和双合法closure corpus。
4.3 provenance roster/epoch与4.4持久发布恢复仍按独立设计门推进。


## 79. C4 接口契约：结构表和完整协议栏目共同进入身份

承接`878e170`。核对IPC §2.16、304-byte InvocationPolicyRule及实际Random typed codec后，
固定`interface-contract-v1.0.md`和唯一`shared::interface_contract`实现。4.2外层manifest、
真实provider/Native对应和双合法closure corpus继续开放，没有提前创建Package root。

### 本轮采用的推荐决策

| 项目 | 取舍与原因 |
| --- | --- |
| 完整协议内容 | 固定machine operation表和每操作十栏length-bounded UTF8全文；不用外部URL/裸digest占位，不引入通用RPC IDL编译器 |
| 栏目 | Request、Reply、Errors、Units、Deadline、Cancel、Replay、Stream、Rights、Audit；作者必须自包含声明，格式检查不能证明业务实现行为 |
| 业务模式 | Invoke/Send/StreamControl独立enum，分别映射kernel Start/Send/Start；不把Blocking/Receive或Reply/Cancel内核操作当provider业务operation |
| Reply | 独立inline范围、attachment count范围和逐位置上限，支持不同业务结果采用prefix；禁止Borrow、Send不带Reply，transport failure不冒充provider status |
| Buffer custody | request最多一个Buffer且exact Borrow，bulk disposition入contract并与effective policy相等；资源配置不能改变归还/撤销语义 |
| canonical bounds | header64、record408、1–16 operations；十栏每栏最多4096 bytes，protocol含prefix最多65536、总长最多72128。count/field上限检查先于长度计算和切片 |
| 文本规则 | exact合法UTF8、非纯空白、单个末尾LF、无BOM/NUL/CR/TAB/ASCII控制字节、首尾空行及行尾ASCII空格；不normalize、trim或从宿主文件换行猜等价 |
| 摘要 | BLAKE3(domain + u64长度 + 全部canonical bytes)，域为`ScriptOS Interface Contract v1\0`。仅已parse值可调用digest；它仍不是verified authority |
| 依赖 | 新增`shared/package-format`只启用既有BLAKE3依赖。默认可解析/编码，RV64摘要配置不引入ed25519或boot-auth |
| policy核对 | `allows_request_policy`只核对单条request key/shape/附件上限/custody及effective自身合法性，允许预算变化；不实现整组求交、reply验证或policy安装 |

协议正文承诺业务含义，运行时仍由服务typed codec执行；Parser能拒绝缺栏目/坏字节，却不能
通过合法文字推导正确业务实现。Package Store/admission需要原始内容、provenance和真实provider
对应，Assembler需要whole contract匹配和完整策略求交；任何bool或非零digest都不能签发Endpoint。
这一区分已由只读架构审查确认，不要求再新建IDL解释器或形式证明服务。

Random审查用于核对request/reply、Borrow Buffer及RestoreOnProviderReplyElseRevoke的既有事实；
其operation-unit业务解释和Random-specific audit枚举没有现成完整声明，本轮没有编造一份
“已验证Random contract”。独立golden明确是wire用echo协议，不冒充真实provider或Native ELF。

### 实现与验证

父代理按规范直接生成独立1,081-byte golden，再实现byte decoder/encoder。保留现有共享
HandleType/InvocationCallKind/attachment值类型，无多余View wrapper、无heap/registry。未使用
attachment在wire上全零，在Rust值中复用EMPTY；不将EMPTY内部Endpoint tag写入tail。
所有encoder检查在首次output写之前结束，parse限定header/count/区域和全部记录再暴露view。

新增8组测试包括：golden逐字段与十栏全文核对、独立encode及未写尾部、未对齐、所有截断位置、
未知enum/schema/保留位/长度/文本、0/16/17 operation及重复dispatch key、Send/StreamControl、
Borrow/Reply/多Buffer约束、后续record失败与每个小output零写入。单栏4096与4097、protocol
65536与65537、总长72128边界分别有实际测试，不只验证普通小输入。

身份测试重算whole contract digest并写入ServiceRequirements；ID/revision/operation/协议文字
的单字节变更都改变摘要。两套合法effective预算可同时满足同一request contract，但其旧policy
编码不同；inline放宽、rights放宽和bulk disposition漂移则被拒绝。这个证据证明声明/部署
分层，不替代整个PackageRevision/Assembly或真实provider closure验收。

实际验证：

- `cargo +stable test -p shared --lib --features machine-generation,raw-store-format,package-format interface_contract`：8 passed。
- 同feature全shared：260 passed。
- `cargo +stable check -p shared --lib --target riscv64gc-unknown-none-elf`：默认no_std通过。
- 同cross check加`--features package-format`：带摘要通过。
- RV64 normal dependency tree仅BLAKE3及其基础依赖，无ed25519/boot-auth。

最终代码与规范经独立只读复核，未发现panic、非canonical接受或失败部分写入缺陷。
C3 kernel/machine policy/root preimage未修改，冻结QEMU工件未重生；Thread/idle仍256KiB。
下一门是完整manifest外层及真实self object/contract交叉校验，再闭合Native symbol/note与
两种合法provider closure的完整身份corpus；本节不能使tasks4.2打勾。


## 80. 完整manifest外层、自身身份和原始对象交叉核对

承接`6497668`，本轮把§78字段稿落实为`package-manifest-v1.0.md`与唯一
`shared::package_manifest`。它能表示组合式Native/WASM入口、RuntimeCode/多对象Resource导出、
ProvidedInterface、内容/服务依赖及safe schema/迁移声明，不以C4暂时只需资源为理由缩减格式。
外层验证完成不等于4.2全部完成，更不是C4 root实施或真实普通Native启动的证据。

### 推荐取舍与边界

| 取舍 | 原因/结果 |
| --- | --- |
| 128-byte header、七固定表、已有两requirements完整表 | 没有第二套依赖语言、offset graph或TLV；总长由count精确推导，所有padding/尾部必须零 |
| 上界256 Objects、其它表64、States2，总长130768 | 采用有界byte解析，不追踪裸指针；mask高位按实际count拒绝。容量是v1格式边界，不是kernel stack/运行预算 |
| UTF8相对路径、固定byte长度与严格byte排序 | 保留生态内部布局，不依赖后缀/宿主filesystem猜语义；拒绝路径穿越、文件/目录前缀冲突和隐式normalize |
| ObjectKind区分原始内容类别，Entry/Runtime/Resource特征由表组合 | 没有“包类型”互斥枚举；Resource能导出多个self对象，读取Native bytes不授予RX |
| Executable保留format/target/features/ABI/Entry/loader/derived语义 | 非零声明仍需target/Native/WASM validator认可；未知profile不得promote或降级后执行 |
| runtime profile、进程内content mask、进程外service mask分开 | 系统内建loader无需捏造服务；同进程RuntimeCode用既有slot，进程外provider用InterfaceId。mask引用排序表ordinal，slot=9也可能对应bit0 |
| Entry和RuntimeCode role均有公开声明闭包 | Entry group的所有variant契约全等；Runtime export只能选对应role对象。对象可同时具有两个role，但不会因声明直接获得启动许可 |
| ProvidedInterface引用self contract object和Entry | 核对object种类/索引后，对原始contract字节再parse并重算ID/revision/whole digest；不记录Endpoint、registry key或effective policy |
| State声明只含scope/schema object/optional migration Entry | User/Workspace各至多一项；无migration时index归零，有声明的Entry0与无声明不混淆。SafeBranch、lease、用户和实际迁移仍属后续consumer |
| 原始对象hash与raw-store分页ObjectId分开 | Package Object域+u64长度+raw bytes确定ObjectHash，不依赖物理布局；PackageRevision按完整canonical manifest重算，不再重复复制所有大对象bytes |

NativeAbiId在本外层为16-byte非零opaque声明；target/ABI/loader/derived profile的合法取值、
具体Native note和WIT/ABI/state内容验证仍由各自validator固定，不能把当前非零检查当成支持。
Service/Input masks不删除包级未被当前variant引用的requirements，也不偷偷改变包身份。

### 实现、复核与测试

公开值结构供host/VU producer编码，borrowed PackageManifest供consumer读取。两者通过私有
Source adapter进入同一套结构/引用校验，避免“encoder写完才parse”的部分输出风险；不是新增
运行时对象或authority。encode通过所有校验与容量检查才首次写output，不分配heap。
parser在限定全部count/长度后才切固定record；所有get对越界索引返回None。

`revision_digest`只重算声明身份。`check_objects`逐个核对实际原始长度/ObjectHash，对全部
InterfaceContract对象调用既有codec，并对Provided引用的ID/revision/digest交叉验证。
它没有验证ELF/WASM、AbiContract或StateSchema的业务语义，也不验签、持久发布或签发任何
已授权包事实。真实promote必须补齐这些对应门，不能只调用check_objects便标ready。

独立fixture由低消耗子代理用Python按布局生成；首版把要求的code export误写为main，形成
main/data乱序，完整parser与独立字段测试直接拒绝。父代理核对脚本后纠正为code/data，未放宽
排序校验。最终脚本逐字再生2,368-byte binary，SHA256：
`88cb7804d5cbe3088fd442bc099a939510afdf60c04992eca41baac5afc7af96`。
脚本和binary一起保存在shared/tests/fixtures；明确只有wire测试数据，不是真实ELF或provenance。

新增9组测试核对全部表与声明字段，覆盖：

- 独立fixture逐字段decode/encode、未对齐、未写tail、全部截断位置和header/record保留值；
- 零/未知类别、坏mask/索引、Entry契约漂移、丢失Executable、role无公开引用和别名错配；
- 路径禁则及非相邻的a/a-b/a/b前缀冲突，encoder后置非法输入和每个小output零写入；
- 同一完整schema承载资源包、WASM与Native声明；256/257对象边界，64 Executables/Entries和bit63；
- slot9仍按bit0引用、多对象Resource export、Some(Entry0)与None的不同编码；
- 真实interface-contract fixture与原始对象hash核对，missing/tamper、Provided revision漂移、
  “对象hash已重算但内部contract非法”均拒绝；这只证明内容核对，不证明wire Native样本可执行；
- 独立preimage重算，PackageId/version、原始内容hash、路径、target/feature/ABI/Entry/derived、
  export/interface/alias/requirement变化均改变self revision。

另外的只读子代理审查了外层规范及最终实现，未发现panic、截断绕过、source/wire分歧或半写入。
它要求明确的State/Provided引用域和mask ordinal措辞均已补入规范，代码原本已检查这些引用。

实际验证：

- shared manifest子集：9 passed；带machine-generation/raw-store-format/package-format的全shared：269 passed。
- rustup stable RV64 no_std默认配置和带package-format摘要配置均通过。
- 独立Python fixture重算逐字相等；OpenSpec严格校验、rustfmt与diff whitespace检查通过。

本轮不修改C3 kernel policy/root preimage，不重生冻结QEMU工件，不进行单帧优化，Thread/idle仍256KiB。
下一步是Native note/符号/ABI与实际对象语义核对，以及两种合法provider closure的完整identity
corpus；4.2仍开放。独立provenance输入与持久发布恢复继续留在4.3/4.4，不混入本次外层codec。

## 81. Native身份改用必需note；关闭声明读取子项

承接`097fb01`，本轮完成Native ABI/imports descriptor、PT_NOTE读取及manifest声明核对。
这是4.2的一个子项，真实symbol/relocation/provider closure与完整Native semantic profile仍未完成。

### 按授权采用的两项修订

1. **取消专用OSABI字节前提。** ordinary v1固定OSABI/ABIVERSION=0/0，靠必需ScriptOS notes
   和manifest交叉验证完整身份。gABI允许0表示未指定；64–255的解释属于processor psABI，
   不是任意OS私有编号池。当前使用标准vendor note，不重定义OS-specific ELF字段，仅为标记
   维护LLVM分支没有必要。此项明确取代原native-elf/plan的provisional OSABI硬切要求，已同步
   两处权威文档及manifest设计稿。C3依然缺ordinary notes/promote，不因此成为普通Native应用。
   仍拒绝0/3双口径、GNU retain漂移、签名后改头；以后出现新ELF字段语义再裁决编号。
2. **首个跨包symbol profile要求版本化strong undefined。** 每个VERNEED.vn_file必须唯一
   对应当前ELF一条DT_NEEDED；重复NEEDED名、无版本跨包undefined、weak undefined拒绝。
   这样直接edge可由标准version表确定，无需新增符号到slot的第二份字符串语言。自身内部符号
   不强制版本化。type/size/visibility/TLS/relocation用途、canonical symbol投影及ABI contract
   内容schema仍要完成；不能因为note含一个非零symbol digest就勾该门。

标准依据：[gABI ELF identification](https://gabi.xinuos.com/elf/02-eheader.html#elf-identification)。
本机LLVM22.1.8的MCELFObjectWriter::getOSABI默认分支返回ELFOSABI_NONE；现有scriptos target
和linker script没有专用头字段开关。子代理核对工具链，父代理复读本地头文件并实际构建载体。
这不是“保持旧头即完成Native”的兼容方案；ordinary识别还必须通过完整notes和后续深验证。

### 已实现与边界

- `native-notes-v1.0.md`固定256-byte ABI descriptor、24-byte imports header、ordinal数组
  和完整既有content表。imports空48/max10544 bytes，ordinal是0..count-1排列，核心表按slot序，
  全部mandatory RuntimeCode。服务摘要绑定当前ELF选中的canonical服务子表，空表也hash。
- shared仅含值/借用codec和域分离摘要，无resolver、发布或授权。固定角色/Kernel/Trap/Startup
  结构，opaque target/profile/feature语义留给真正Native validator，不把非零判定称作支持。
- packaging只通过ELF header/program headers读取两种必需note，不依赖section table。
  逐项拒绝重复/缺项/截断/padding/unknown note及错误0/0头，并重算imports digest。
- `check_manifest`核对当前raw对象长度/hash、Executable字段、exact content子表及service摘要；
  不检查其它对象，不核对DT_NEEDED/dynsym/relocation，不产生verified-package或LoadPlan。
  已解析raw与declarations保持私有，避免调用方替换字段后仍借用原raw hash通过核对。
- notes的DtNeededOrdinal保留ELF局部意义，manifest不重复存该字段。不同合法ordinal排列可以
  有相同包级core requirements；后续dynamic阶段必须逐项核对NEEDED关系。审查提出的ordinal
  “缺口”属于这个已明确的未完成门，不用伪造检查把它藏起来。mask越界由不可伪造的已parse
  PackageManifest拒绝，本层不复制第二套mask规则。

### 真实载体、复核与验证

独立Python generator经clang/ld.lld22.1.8生成RV64 ET_DYN、e_flags1、OSABI/ABIVERSION0/0。
两个note合计352 bytes，位于PT_NOTE；llvm-objcopy --strip-sections后仍可读取，而ObjectHash
不同。carrier只有ret与人工profile，明确不是SDK应用/合法provider；非空imports变异样本
只测声明一致，因缺对应dynamic facts必须在后续阶段拒绝。

carrier2600 bytes，SHA256 `b3981987bf62a62030557cc66eb17abc82e6deb8662c35a9f6978eae82dcea79`；
无section版本1249 bytes，SHA256 `752e05b358eab6aa016158e32e24fa3e37d1fe62d5832d3f3ed0ac5e47884f98`。
另一scratch目录重建后两文件逐字相等，生成器和工件均保留在packaging/tests/fixtures/native-notes。

低消耗子代理实现descriptor，父代理复核后要求摘要只从已parse值获取、删去恒等字段并补边界。
父代理另补失败零写入、反序ordinal、只读封装及integration corpus。首次host测试暴露object crate
的默认宿主指针对齐要求；启用其unaligned byte reader后通过，未放宽文件内offset/alignment规则。
原有packaging67项回归同时通过；没有为fixture拷贝对齐buffer或改原始header。

实际验证：shared275 passed；packaging原67 passed、Native integration5 passed；独立工件再生
相等；RV64gc no_std默认及package-format均通过；OpenSpec严格验证、rustfmt、diff检查通过。
第一次cross误用了未安装的riscv64imac target，已按现有riscv64gc工具链完成codec cross；这不是
ordinary custom target/SDK产物验收，不以此声称lp64生产ELF已经完整通过。

继续保留Thread/idle256KiB，不做单帧压缩；未更改C3 root/kernel源或重生冻结正式/QEMU工件。
4.2保持开放，下一项为实际dynamic符号投影/ABI contract和两个合法provider闭包的identity corpus。

## 82. 从真实ELF核对版本化直接符号，固定slot摘要

承接`fc4a39b`，本轮从真实consumer/provider推进4.2；没有继续以人工非零symbol digest替代
实际解析。新增`packaging::native_dynamic`及native-symbol-requirements-v1.0规范。

### 采用的格式与解析取舍

- 动态表、dynsym/dynstr/hash/version链全部通过PT_LOAD地址转换读取，不依赖section headers。
  指针必须唯一落在一个file-backed范围；alias、跨段、BSS与溢出拒绝。PT_DYNAMIC的虚拟地址
  与文件offset必须指向同一原始字节。复用上一轮RV64 header helper，保持原header规则不变。
- 首个symbol profile要求标准DT_HASH，用nchain确定dynsym范围；producer设hash-style=sysv
  或同时生成两种hash。暂不实现GNU-only hash遍历或从section table补救，不引入第二份count
  metadata。此项是新的profile约束，已写入规范；hash链查找语义仍未由本阶段完整证明。
- DT_NEEDED的原始顺序是局部ordinal；VERNEED.vn_file必须唯一对应它。版本index/hash/链长/
  forward offset、weak/unknown flags、reserved index均检查。名字是有界ELF bytes，不做Unicode
  或路径normalize。保留标准VERDEF parent，但exact匹配不借继承链模糊fallback。
- per-slot symbol摘要固定name/version排序后的type/size字段，使用独立BLAKE3域和完整长度。
  排除dynsym/VERSYM index、ordinal、SONAME、地址与provider选择，保持跨ELF复用slot的核心
  契约不受链接器局部编号影响。FUNC需求size0，数据/TLS声明非零且与provider size全等；
  ABI布局语义、TLS模型和relocation仍需后续验证。
- VERSYM_HIDDEN在provider定义上表示非默认版本，不等于STV_HIDDEN可见性。显式
  answer@SOS_TEST_1可匹配同名非默认导出，STV_HIDDEN导出仍拒绝。子代理复核建议一律拒绝
  default_version=false；父代理用实际lld链接结果与exact版本语义否决该建议，保留针对性测试。

标准参考已链接进规范：gABI dynamic/hash与LSB symbol versioning，只复用格式，不引入Linux
全局搜索或启动语义。check_provider_symbols只检查显式传入的direct provider；PackageId/
version/ABI contract/pin/policy和任何传递绑定仍不由该函数判定。

### 实现和证据

NativeElfDeclarations.check_dynamic_symbols把同一raw对象的真实dynamic facts与自身imports
note逐条核对。上一轮“note/manifest相符，但实际没有DT_NEEDED”的合成样本现在被这个联合
步骤明确拒绝；保留原声明层成功断言以显示两个门各自的意义。

低消耗子代理负责fixture。首版误用其它clang路径并退回GCC，父代理要求使用本机已验证的
/opt/homebrew/opt/llvm/bin/clang22.1.8重新生成；最终全部使用LLVM22.1.8。negative也改为
真实链接未版本化provider，删除ignore-unresolved旁路。父代理将generator改为只写调用者
选择的全新scratch目录、从PATH取工具，不递归删除参数路径或自动覆盖已入库工件。

最终7个ELF：两个provider返回1/2，SONAME都是libanswer.so并导出非默认answer@SOS_TEST_1；
versioned consumer存在真实undefined answer@SOS_TEST_1与R_RISCV_JUMP_SLOT；unversioned
consumer作为负向；三个positive另生成无任何section headers版本。7个工件在独立scratch
重建后逐字一致，尺寸/SHA256见fixture README。

该组证明真实符号事实与两个显式provider的符号兼容，**不是两个合法ordinary package闭包**：
它们没有ScriptOS notes、完整manifest、AbiContract或provenance，也未应用relocation或执行。
OBJECT/TLS的type/size测试为合成字段变异，只证明当前字段检查，不声称加载或TLS模型已工作。

验证：packaging原67项、note5项及新增dynamic6项全部通过，共78项。新测试覆盖剥离section、
未对齐host bytes、独立摘要preimage、note错配、地址/alias/count/terminator、version链/hash/
flags/index、weak/unversioned、准确版本/type/size/visibility错配及所有必需file-backed前缀截断。
OpenSpec严格验证、rustfmt与diff检查通过。没有改shared wire或C3生产root/kernel，不重跑冻结
QEMU或单帧优化。4.2继续开放；下一步是AbiContract及relocation/LoadPlan前置语义，再联合
真实notes/manifest/provenance形成两个合法provider closure与完整身份corpus。

## 83. 用真实RELA闭合host加载配方，不提前生成LoadPlan

承接`d4ae4bf`。新增`packaging::native_load`，复用已检查的dynamic地址转换和符号表，
完成LOAD几何、最终页权限、RELRO及三种eager relocation的宿主字节模板。详细约束见
`docs/interfaces/storage-formats/native-load-recipe-v1.0.md`。没有新增持久化wire格式或运行时
authority；NativeLoadRecipe不是NativeLoadPlan，既不安装映射，也不形成StartCommit事实。

### 本轮按推荐采用的取舍

- LOAD只接受R/RX/RW，按4KiB向外取整后必须不重叠；首段所在页为0，后续可有间隙。
  各段alignment至少4KiB且为2的幂。目标image按完整页范围保留，包括间隙。
- RELRO必须是单个RW LOAD的前缀，起点/file offset一致，memsz结束页对齐，完整落在
  该LOAD内。最终整页降为R。真实lld已经产生这种布局，不需要按单字节临时拆PTE。
- GNU_STACK要求RW、零filesz/memsz；它不设置运行时栈大小。本轮继续保留已放大的内核
  栈，没有调整Thread/idle256KiB或做单帧压缩，也没有改C3冻结kernel/root。
- 仅实现R_RISCV_64=S+A、RELATIVE=B+A、JUMP_SLOT=S；公式按RISC-V psABI。
  eager NOW必需；JUMP_SLOT记录addend必须0，这是本profile约束，不说成psABI要求。
  FUNC addend为0，OBJECT允许0..size，RELATIVE允许非负自身段地址及one-past段尾。
  保留one-past是为了合法end指针；写入目标本身仍须完整位于RW段，不能越界。
- 所有写入8字节对齐、不重叠。PLT必须在完整RELRO GOT.PLT槽内；符号既可显式绑定
  direct provider，也可为自身有效定义，不凭“PLT”推导它必须是跨包调用。
- TLS/RELR/constructors及其他动态加载行为暂拒绝；这是未完成能力的显式门，不宣称
  已覆盖完整NATIVE-1。辅助program headers、GNU hash链与完整ABI语义不被本层代签。
- materialize只接受显式provider ordinal和base；地址范围不重叠，完全相同ELF在同一base
  可显式复用。它不决定包实例身份或realm/policy。先算完全部写入，再清零/复制/patch，
  所有Err保持调用者buffer不变。provider的传递闭包不由该函数递归加载。

低消耗子代理只读复核边界，没有发现必须修复的panic/overflow或失败后输出写入路径；其
提出的本地JUMP_SLOT与one-past疑问按上述定义保留，并写明语义，未引入额外实体。

### 真实工件和验证

子代理生成LLVM22.1.8 consumer PIE，同一对象同时有真实64、RELATIVE、JUMP_SLOT；
包含RELRO GOT、独立可写data及16字节BSS。父代理修正generator为从PATH取工具、只写
显式选择的全新scratch目录；修正README把RELRO filesz误作完整保护范围的描述。
完整与无section headers工件分别3192/1316字节，独立重生逐字一致，SHA256见fixture README。

新增6组integration测试覆盖不同consumer/provider base、两个实际provider、剥离所有section
headers、三种实际LE64写入、代码保留、BSS/padding零填充、buffer尾部保留、最终页权限、
错误provider定义和placement时不写输出、RWX/页面重叠/entry/RELRO错误、RELA表/type/
index/addend/目标错误、未知加载tag及所有必需file-backed前缀截断。另用合成字段变异证明
RELATIVE可初始化BSS并表示one-past，区分于真实链接工件本身的证据。

packaging全套100项通过（含lib67、binary16、dynamic6、note5、新增load6）；OpenSpec
严格验证、rustfmt与diff检查通过。没有改shared wire，不重跑冻结正式镜像/QEMU。

4.2保持未完成：下一步仍需AbiContract内容、完整target/profile与加载语义，以及同一consumer
的真实notes/manifest/provenance在两个合法provider closure下形成不同Assembly/instance/
Action/LoadPlan/cache身份。当前两个provider只证明符号及地址配方可用，未升级成合法包闭包。

## 84. ABI摘要必须有完整self契约对象

上一轮`67f3f29`完成host load recipe。本轮检查4.2剩余输入时确认ContentRequirements/Exports
的abi_contract只有非零摘要，尚没有其对应的完整内容格式。现在固定content-abi-contract v1，
新增shared codec并接入manifest与真实ELF核验。

### 推荐决策和落地边界

采用现有InterfaceContract的分层：机器可见字段用于机械核对，完整协议正文用于承诺公开
调用/内容语义。RuntimeCode保存按name/version排序的FUNC/OBJECT/TLS、size、alignment，
以及Definitions/CallingConvention/DataLayout/Ownership/Errors/ConcurrencyAndInitialization
六栏；Resource无symbol，保存Format/Compatibility/Interpretation/Errors四栏。
所有全文都必须保存实际bytes，不接受外部文件路径或一个新opaque摘要代替它。

这不是建立新的C/Rust类型系统。ELF不能证明函数原型或所有权正确，纯文本parser也不能；
SDK/profile/provenance仍须证明生产路径符合声明。当前host Native checker只证明契约符号
子集/全集关系、type/size、实际definition范围和对齐；未知Rust ABI、target或calling convention
不能凭语法正确准入。Resource正文承诺解释规则，本层没有运行任意资源格式验证器。

wire固定24-byte header、24-byte symbol前缀与有界name/version、长度前缀全文，最大186416
bytes。默认no_std/no_alloc，digest置于package-format feature，复用既定
`ScriptOS Content ABI Contract v1\0`域和完整长度/bytes。没有新增持久化权威、服务或索引实体。

每个Export和ContentRequirement都必须在同包Objects中保存同digest、同kind的AbiContract，
包括consumer要求和optional Resource。check_objects对原始对象hash/length核验后解析全文，
按位覆盖全部引用；仅存到Content/Metadata类不算契约。未被引用的合法契约仍可保留，相同
内容多路径没有选择歧义。没有更改manifest wire；旧的占位非零摘要不保留成功通路。
Executable.abi_requirement是运行ABI需求，不因某些历史合成值碰巧相等就当成内容ABI摘要。

消费者只需使用契约子集；provider必须实现契约全部符号，即使当前consumer没有使用全表。
provider可有其它导出，但consumer不能据此绕过自己契约声明。FUNC不绑定代码长度；data/TLS
声明完整size，实际TLS加载仍Unsupported。base必须保证契约对齐，不能只检查未加base的RVA；
因此声明的alignment不得超过ELF已给出的LOAD base约束。

### 实现复核与证据

低消耗子代理完成codec草稿及测试，父代理复核修正三处会破坏协议的错误：header.total
不应等于symbol区结尾（后面还有全文）、FUNC size应为0、补齐symbol reserved12..16检查。
同时修正测试的变异offset，使非法UTF-8/NUL确实命中正文而不是误坏length；保留独立手工
wire、逐前缀截断及同步total的截断、encoder成功尾部保留与失败零写。

shared新增6组测试，包括RuntimeCode/Resource、OBJECT/TLS声明、排序/重复/reserved/字段
边界和独立digest preimage，逐个全文栏目改变都改变digest。原manifest中只有原始对象hash
与InterfaceContract相符、却没有ABI self对象的合成样本现在按Contract失败，未把占位值代签。

packaging新增2组集成测试：真实answer@SOS_TEST_1要求明确为LP64的int answer(void)，两个
既有LLVM provider返回1/2均满足机器可见声明；缺失/错版/type/data size/过大alignment、
provider少实现契约成员均拒绝。manifest正例同时保存RuntimeCode要求契约与Resource导出契约；
缺失、错kind、错误对象分类、正文变化后未更新requirement、对象篡改分别失败。
这组真实ELF没有ScriptOS notes，声明层仍明确失败，不能叫作两个合法ordinary provider闭包。

验证：shared全features 281项、packaging全套102项通过；shared RV64gc no_std默认及
package-format cross check通过。最初只启用package-format跑shared test时，命中了已有
system_boot测试无条件调用boot-handoff功能的feature组合问题；改用现有全features测试口径，
默认/单package-format库的cross check独立通过。该测试cfg债务不混入本次ABI实现。
OpenSpec严格验证、rustfmt和diff检查通过。未改C3生产源码或重跑冻结QEMU。

另将用户已批准的256KiB栈配置同步到仍写32KiB的native-abi-v6.1手册，独立提交`fcbd504`；
父代理核对formal_runtime源码的256KiB/240KiB常量和bootstrap64KiB，不调整容量或压缩单帧。

4.2保持开放。后续需要将真实notes/manifest/contract/provenance联合成完整输入，再闭合实际
ABI/profile、全部要求的加载语义和两套合法provider闭包的Assembly/instance/Action/LoadPlan/
cache身份corpus，不能把本轮contract grammar当成最终ABI运行证明。

## 85. 把同一包的各层self事实接成一次检查

承接`6991191`。前几轮分别验证了manifest、notes、dynamic、契约和load recipe，但调用者可以
只调用其中一部分，也可能把不同raw对象的解析结果混在一起。本轮新增host
`native_elf::check_package_contents(manifest, objects)`，用同一个不可变完整self对象slice完成
联合检查，不新增validated-package实体或运行权限。

### 联合检查固定的约束

- objects数量exact且按manifest Objects ordinal排列；先核对所有原始hash/length和所有self
  interface/ABI契约。callback内部读到某个对象不再等同于“输入集合完整”，多余对象也拒绝。
- 每个Executable使用自己的object ordinal；同一raw同时通过note/manifest和load recipe。
  复用recipe内部已解析的dynamic来对照imports note，避免额外解析一遍符号表。
- note的每条ABI digest从本包真实AbiContract bytes取出，symbol检查使用原DtNeededOrdinal，
  不把note位置、slot、alias或SONAME猜成provider绑定。契约按digest匹配，重复路径保存完全
  相同契约不会产生歧义，也不新增contract对象索引字段。
- 每个RuntimeCode export的每个masked成员都检查契约全集；不是只验证“该契约在包内存在”。
  Resource契约仍留在内容检查，不强制作为Native定义。Entry role必须与recipe.entry是否存在
  一致；只有runtime role的对象不能靠DF_1_PIE携带入口，Entry对象也不能是没有入口的PIC。
- 此host入口遇到非Native executable返回UnsupportedFormat，不忽略variant。它不是最终
  多格式quarantine dispatcher，不改变WASM一等公民约定，不能因只检查一半variant就promote。

低消耗子代理只读审查了组合约束；父代理落实完整集合、ordinal、export成员及entry的检查。
没有全局搜索、provider选择、AssemblyRevision、MM映射或签发authority。

### 联合真实corpus

新增`packaging/examples/build-native-content-corpus.rs`，使用shared canonical encoder产生
完整answer契约、notes及manifest，调用PATH中的LLVM22.1.8编译/链接。输出目录必须全新，
不覆盖已入库工件，不自动删scratch。先链接consumer取得真实symbol projection，再在最终
链接前加入对应notes；最后对最终ELF执行联合检查，确保投影仍一致，没有patch ELF header。

consumer含真实64、RELATIVE、JUMP_SLOT和BSS；两个provider都导出answer@SOS_TEST_1并
返回1/2，logical PackageId、ABI contract和export相同，版本为1.0.0/1.0.1，符合consumer的
[1.0.0,2.0.0)需求。provider notes为runtime-only/zero-entry，consumer为Entry。每个包都有
自己的原始ELF hash和manifest；选哪个provider不会回写consumer的self bytes。

三个对象各有完整与无section headers版本，每个版本单独生成manifest，共6 ELF、6 manifest
及同一535-byte contract，共13个工件。独立目录重生全部逐字相等，尺寸/SHA256见fixture
README。stripping保留notes、symbol/relocation事实，却改变原始对象与PackageRevision，测试
明确区分两者。consumer仍是linkage stub，不是已实现Startup ABI的普通应用入口。

新增4组integration覆盖全部真实组合、两种provider的声明版本/ABI/symbol匹配和实际重定位；
缺少/额外/乱序/替换self对象；协调改写notes/manifest/hash后伪造symbol digest或ABI契约；
export声明的契约未由实际成员实现；PIE与Entry角色矛盾；RWX段；以及非Native format拒绝。
负例会先断言相关单层验证已成功，再确认联合检查在正确层失败，避免只凭最外层hash错误
让更深层负例“通过”。新增WASM负例首版在变更object kind后才读取旧manifest布局，导致测试
构造器提前失败；改成在变更前保存offset，现已实际到达UnsupportedFormat分支。

packaging全套106项通过，rustfmt/diff检查和OpenSpec严格验证通过。shared wire未变化，
未重跑shared cross或C3冻结QEMU，没有改内核栈容量或做单帧优化。

这组首次把真实notes/manifest/契约/动态加载事实合成一致的self输入，但55/66/77/88/99/aa
profile/entry标识仍是显式fixture声明，没有已准入SDK profile或signed BuildProvenance。
因此还不是两个合法运行provider闭包。4.2继续开放，下一步必须闭合实际semantic profile及
ABI/Startup实现、detached provenance和完整装配身份corpus，不能用联合检查的Ok越过这些门。

## 86. Ordinary provenance复用既有格式，expected revision从self内容计算

承接`86d6c21`。本轮核对现有SOSPROV1后，确认它把PackageRevision当exact外部identity，
并不依赖SYSTEM root布局；ordinary manifest已有独立摘要域，因此无需再设计一份签名格式。
新增host `native_elf::verify_package_provenance`：先对完整self对象做联合检查，再从同一manifest
计算revision并调用既有strict验签，expected epoch和roster只取调用方输入，不由attestation选择。

返回既有VerifiedBuildProvenanceFact，仅表示exact revision/epoch下签名通过；没有新增包验证
authority或trust roster实体。该fact自身没有ordinary/root类型标签，不能脱离expected revision
使用。root继续走自己的revision preimage/admission链，ordinary入口不接收外传expected digest。
低消耗子代理只读复核了分域、roster和返回fact的边界，未引入第二套验证器。

### 本轮按推荐补齐的输入语义

现有payload字段写作raw target spec/Cargo invocation，但当前真实fixture是clang/lld，而非
Rust custom target构建。不能用全零或捏造Cargo命令填满字段。本轮在build-provenance-v1.1
固定当前clang target的明确外部input document，以及target代码未使用Cargo/build-std时的
canonical absence record。它们沿用现有label/length/raw-byte域，不改512-byte wire或C3输入。

absence只描述被打包Native代码的编译路径；host协调器本身由Cargo构建，source snapshot会
保留其源文件供审查，不声称归档了host全部依赖或完成hermetic build。source revision使用
实际source snapshot index的内容身份，不把当前工作树冒充某个Git commit。
默认lld layout也明确记录为默认布局，另外保存answer.map实际版本脚本，不宣称存在自定义
layout linker script。所有scope与格式说明已写入规范/fixture README。

### 实际构建观察与签名

扩展既有native-content builder，在全新输出目录记录每次实际LLVM调用的cwd、执行路径和argv；
记录工具版本与可执行文件hash、实际S/map/note/contract输入及source index、声明的环境输入集。
没有收集全部环境变量，也没有把private signing key加入snapshot或argv日志。
所有六个完整/stripped manifest都通过联合self检查后，才签名各自的ordinary revision。

生成独立于boot signing的临时Ed25519测试key，保存在忽略的target目录且mode0600；仓库仅
保存public key，测试代码显式把它选入本地测试roster。该文件不成为C4生产信任根。
首个尝试误用了macOS自带旧openssl，算法不可用，留下的空文件在确认size0后清理；换用
已安装的Homebrew OpenSSL后生成成功。未覆盖任何既有有效密钥。

工具路径记录首版canonicalize了ld.lld symlink，导致实际argv[0]变成generic lld而构建失败；
修正为保留明确driver路径，以读取的文件hash标识工具内容。失败运行没有输出签名；后续都在
新目录重建，没有把旧partial目录当成功结果或覆盖committed goldens。

最终两次独立构建的13个self工件都与§85逐字相等。由于cwd/环境观察不同，两个consumer
attestation不同，但都支持同一consumer PackageRevision；同一份consumer attestation也不
因测试选择provider1/provider2而被回写。六份首构建attestation、第二次consumer attestation、
全部引用records和public key保存在native-provenance fixture，私钥保持不入库。

新增3组integration重算所有provenance字段的真实record摘要、source index/archive一致性，并
验签六个self revision及同一revision的第二份来源。负例覆盖wrong/zero epoch、空/重复/超限
roster、unknown key、其它package revision、provenance字段/signature漂移、self版本变更、
有效签名却不满足ELF/self规则，以及root-domain标签的另一个外部identity不能冒充ordinary
revision。最后一项是明确的synthetic namespace负例，不宣称构造了合法C3 root artifact。

验证：packaging全套109项通过；两次真实构建、旧self工件逐字对比、输入摘要与签名回读通过；
rustfmt/diff和OpenSpec严格验证通过。shared wire与C3生产路径未变，不重跑shared cross或
冻结QEMU，不调整内核栈或优化单帧。

4.2/4.3仍开放。签名证明受信builder认证这些记录，不独自证明所有构建声明真实、未知fixture
profile可准入、Startup实现存在或provider闭包合法。下一步仍需把实际semantic profile与
ABI/Startup实现闭合，再联合完整装配身份corpus及C4独立policy/roster来源，不能把本轮host
验签入口当Package Store promote或十一根C4准备完成。

## 87. Native corpus使用真实Rust Startup入口，退出走既有CurrentExecution

承接`d2dbf4e`。§85的consumer虽然有真实notes、manifest、符号和重定位，入口仍是
`call answer; ret`。首次VU entry的ra为0，这段链接桩不能作为Startup实现。现有
runtime-native已经有唯一`scriptos_native_entry!`和StartupContext，直接复用，不重写CRT或
另做汇编版StartupData decoder。保留用户要求的256KiB内核栈；本轮没有单帧优化。

### 按授权采用的实现取舍

新增runtime-native的staticlib example。它检查完整canonical StartupData后，要求fixture
EntryContractId 77、唯一argv `native-content`、NoEnvironment；调用`answer@SOS_TEST_1`，
以返回的非负int作为`ProcessExitDeclare(status, 0)`应用声明。它不需要handles、allocator或
服务发现。既有退出ABI接受后不返回；任何返回都进入既有非法指令故障路径，不补ret或spin。
这里的77仍为具名fixture约定，没有因此建立SDK准入身份。

consumer用既有`targets/scriptos-rv64.json`、nightly-2026-07-20和build-std编译，外部lld
再将staticlib、数据/BSS与notes链接成ordinary ET_DYN。C3 root的专用layout不适用于该动态
consumer，不改它来兼容corpus。ordinary fixture沿用lld默认layout、eager binding、RELRO，
显式定义image-relative `__global_pointer$=0x800`；共享入口以PC-relative序列建立gp。
`consumer.S`只保留R_RISCV_64、RELATIVE和BSS负载，Rust实际调用保留JUMP_SLOT。
未使用SHF_GNU_RETAIN或事后改ELF头，最终OSABI/ABIversion仍为0/0。

实际ELF入口RVA为0x17d0；反汇编确认共享入口建立gp并tail到Rust bridge，后续调用版本化PLT。
R64/RELATIVE/JUMP_SLOT、GOT/RELRO、raw self身份及notes合同都继续通过原联合检查。
两个provider的逻辑PackageId/版本范围/完整answer ABI保持原约定，自身工件未因consumer改动
改变。consumer原始ELF与manifest更新为新self revision，不能继续使用旧签名。

### 构建记录与真实指令证据

provenance仍复用SOSPROV1。cargo从absence记录换成实际nightly调用、target、RUSTFLAGS和
输出目录；compiler增加cargo/rustc版本与文件hash，target记录明确区分provider clang选项
和consumer原始JSON，codegen/linker记录真实后续链接选项。snapshot增加consumer/入口源文
与本地runtime-native/shared、workspace Cargo输入的hash清单。没有归档build-std源码或
全部环境配置，不把有限观察说成hermetic build。

在全新`target/native-startup-v2-a`和`-v2-b`分别重建、联合检查、使用原外部测试key签名。
13个self工件和共同source/compiler/target/linker输入逐字一致；第二构建的cwd/Cargo目录使
attestation不同。golden及README的字节数/hash已同步，第二份Cargo记录也明确保留并校验。
私钥继续留在忽略目录，没有修改boot signing或C3 identity。

builder签名后用既有NativeLoadRecipe生成一次性harness输入：consumer base 0x81000000，
每次只选择一个provider放在0x82000000。两个provider的answer RVA相同，所以本fixture在这
个相同base下得到相同数值relocation；实际provider代码不同。这不意味着完整closure身份相同，
也不以固定base宣称MM随机化。StartupData由shared decoder验证，仍是独立运行输入。

低消耗子代理实现独立Python/QEMU M-mode observer，父代理逐项复核修正后实际运行。它设置
精确首次寄存器、清零其它GPR并mret进入U mode；检查trap确由U mode触发、exact退出wire、
gp=base+0x800、tp=0和sp对齐。11项通过：

- 两个provider分别产生status 1/2的ProcessExitDeclare；
- 错revision、StartupData保留字段、argv内容和entry contract分别非法指令终止，禁止ecall；
- 两次模拟退出调用返回，先观察正确请求，随后必须发生非法指令；
- 错ecall、坏输入配置下直接正确ecall、返回配置下未请求就非法指令，验证器均明确报告FAIL。

复核修正了初版验证器的provider地址选择、ra/临时寄存器初始化、trap四字节对齐、返回状态
先后关系、文本pipe缓冲、超时被当预期失败等问题。返回模拟保存被observer使用的t0/t1。
首次真实运行还发现QEMU loader将包含ELF头的物化bytes再次当ELF解析；确认工具参数后为
三份输入显式加force-raw，消除重复加载，不改物化内容或header。

该observer只提供宽RAM PMP和测试M-mode trap接收者。它不是ScriptOS VS kernel，未安装
VS页表/RO seal、未执行StartCommit或D90。因此证据是已链接的真实U-mode指令、Startup消费
与退出请求，不能说内核接受退出、资源回收或普通包准入已完成。C3冻结QEMU不因此重跑。

验证：packaging 109项与runtime-native 11项全部通过；两次真实custom-target构建及13个
工件比较通过；QEMU 11.0.3的8项行为门与3项验证器反例通过。临时§87回填tasks/plan，4.2
继续开放；下一步仍需固定实际semantic profile准入与完整装配identity corpus，并关闭4.3/4.4。

## 88. Ordinary Native支持规则复用既有目标身份，不再接受占位profile

承接`aa20403`。§87已跑通实际Startup/退出请求，但notes中的55/66/88/99/aa只是非零占位值，
不能证明包要求的平台被支持。本轮沿4.2补该门，未修改C3冻结输入、用户admission或内核栈。

### 按授权固定的身份与支持集

核对发现system_boot已有`SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID`，与当前custom target
表达同一RV64/LP64运行语义。因此shared::native_profile直接复用它，不另造目标ID或移动
冻结root常量。新增三个固定版本标识分别命名Native LP64 ABI、EagerPic.NoTls loader与
ClosureCache派生策略。它们属于既有manifest/note字段，不是新的授权对象或动态注册表。
abi_requirement另以完整平台ABI正文的独立domain/length/BLAKE3摘要表达。规则与字节来源见
`docs/interfaces/storage-formats/native-semantic-profile-v1.0.md`和shared常量。

EntryContractId继续属于应用，不能把fixture 77或平台ABI ID设成所有应用的入口契约。
content/interface完整契约、服务requirements和当前部署policy同样保持各自位置。新check
只识别固定支持组合，required_features当前没有分配额外bit，非零一律拒绝；不能忽略它。

EagerPic.NoTls明确命名现有可实现的LOAD/RELRO/eager三类RELA和direct符号规则；同时拒绝
未参与relocation的TLS import/export声明。它没有删除NATIVE-1的TLS、allocator或后续
LoadPlan要求，不能用当前profile支持集宣称全部Native任务完成。ClosureCache约束未来
binding-sensitive派生物的完整closure/policy/SourceAssemblyRevision身份，不声称本轮已有cache。

### 真正检查attributes，而不是比较某次LLVM输出字符串

新host gate先执行完整self内容检查，再逐Native ELF核对上述声明和实际PT_RISCV_ATTRIBUTES。
只读program headers，唯一R/align1/VA与PA为0的attributes段至多1024 bytes，文件范围和
两层vendor/File长度均精确。仅接受标准A/riscv/Tag_File封装；ULEB必须最短且不超u32，
属性有序、无重复，stack_align缺省或显式16，unaligned缺省或显式0，arch必需。

arch按已支持的带版本扩展token核对，允许RV64I/M/A/C/Zicsr/Zifencei及LLVM输出的已包含
子扩展Zmmul/Zaamo/Zalrsc/Zca。代码可声明目标基线的子集，但固定RVC header要求C或Zca。
未知ISA/版本、其它属性、错误对齐或unaligned要求都拒绝，不回退到section或替包猜测。
标准属性含义/默认值对照RISC-V官方psABI §8.1.11，文档保留primary source链接；严格边界
是本profile的选择，不把被拒绝的其它标准ELF说成psABI违法。这里的16是用户调用对齐，
不是内核栈容量，现有256KiB不变。

低消耗子代理完成有界attributes模块并独立只读复核字段分域。父代理复核后补真实program
header缺失/重复、flags/地址/长度/溢出及截断测试，并修正几项负例：必须在其它字段仍合法
的输入上单独改变stack_align/unaligned，否则只能证明无关的缺arch或坏tag被拒绝。

### 准入证据不要求证明任意Native机器码的全部行为

原先“ABI实现未证明”的开放项需要准确分层。metadata、attributes和受信builder签名均
不能证明任意Native函数遵守ownership、错误/并发语义或没有bug。此检查证明完整self、
平台声明、符号/装载条件相符且处于支持集；隔离、W^X、capability、Startup seal与D90仍由
实际运行机制强制。provenance继续独立绑定expected revision/epoch/roster，不从签名推出
代码行为正确。当前answer的具体行为已有两个版本的真实指令观察，不能外推到任意函数。

`check_package`返回Result<(), Error>，不新增VerifiedPackage/LoadPlan权威。正式发布必须
联合profile、provenance与Package Store事务；启动还要完整装配/Action/StartCommit。没有
把已有“仅声明一致性”API改成偷偷忽略未知profile的兼容分支；它保留原格式检查职责，新的
明确支持gate在ordinary builder生成每一份manifest时执行。

### 重生与验证

两个全新目录`target/native-profile-v1-a`和`-v1-b`独立构建同一Rust consumer、两版本provider，
以真实支持ID写notes和manifest，再用原外部测试key签名。全部13个self工件和共同source/
compiler/target/linker记录逐字一致；签名记录按实际cwd/Cargo输入刷新，所有README hash同步。
平台声明改变使三个包的self revision变化，未借用旧签名；EntryContract 77和应用行为保持。

新增联合负例同时改notes/manifest并重算raw hash，先确认原self检查通过，再证明未知target、
feature、NativeABI、loader、ABI requirement或derived policy被支持gate拒绝。另一个负例
只把真实arch中的C改为F，保持self hash诚实，支持gate仍拒绝。六组full/stripped包均走同一
新gate，strip后不依赖section恢复属性。普通provenance的原tamper/roster/domain测试继续通过。

验证：packaging 115项、runtime-native 11项、shared all-features 282项全部通过，共408项；
shared package-format的stable RV64 no_std检查与两次真实custom-target构建通过；原8项
Startup/provider行为门和3项验证器反例在QEMU重跑通过。OpenSpec严格验证、rustfmt/diff
检查通过。没有重建C3生产root或改变任何内核栈预算。

4.2仍未完成。下一步使用这些profile-compatible、具有实际来源的包构造完整装配identity
corpus，证明同一consumer self/provenance在两个exact provider闭包下的实例、Assembly、
Action、LoadPlan和cache身份区分；4.3独立machine roster与4.4持久发布恢复仍须闭合。

## 89. 先核对真实依赖选择，完整装配身份不以占位policy补齐

承接`4f7817a`，继续4.2。核对authority、workspace lifecycle和manifest设计后，完整装配
仍缺ordinary NamespaceRevision、resolved StateBinding、realm、initial grants/resources
及entry/action选择的联合canonical输入。现有InvocationPolicyRuleProfile只是一条effective
operation规则，不能用它替代全部署policy，也不能复用C3物理root资源页冒充ordinary输入。

按用户授权，本轮先实现这些身份共同依赖的显式选择检查与有环依赖投影，后续继续设计真实
policy输入。没有生成几组随机policy hash或空state/namespace表来宣布identity corpus完成。
该分量独立可复核，既不新增运行时权威，也不要求用户再次裁决已授权的设计推进方式。

### 显式选择只校验，不增加resolver

`packaging::dependency_bindings::DependencyBindings::check`接收manifest、完整原始对象slice、
detached provenance、调用方当前epoch/roster和显式边。先对全部包执行self/profile/provenance
联合检查，再逐包消费全部Content与Service requirements。边按consumer及各自键严格排序；
缺失、多余、重复、错序、越界都拒绝。optional Resource也必须显式给absence，不能把遗漏
binding当成可接受缺席。错误不会留下半个checked graph。

Content选择精确到provider节点和export，核对logical PackageId、版本范围、非零revision pin、
种类及完整ABI摘要。RuntimeCode另选export集合中的一个Runtime executable，并把consumer各
ELF的局部DtNeededOrdinal与同一个provider真实符号对应。Resource消费整个export对象集合，
executable必须为空。Service保持InterfaceId键域，核对exact revision/whole contract及
ProvidedInterface指向的entry variant。以上检查不从SONAME、路径、alias或输入顺序搜索候选。

### 环与共享保留为图结构

rooted BFS按Content slot先、Service InterfaceId数值对后的固定边顺序分配局部ordinal。
再次遇到同一节点写back-reference，所以能表达服务环和共享provider，不递归hash provider。
原输入node编号不进入投影；无关子图不进入root输出，但任何无效输入仍使整批check失败。
相同revision的两个显式节点保持两个节点，不能在缺少realm/state/grant决策时仅凭包字节合并。

投影以reachable count、逐节点PackageRevision及两类有界边构成，字段顺序见manifest design。
摘要采用独立`ScriptOS Dependency Projection v1\0`域和长度前缀。这不是新持久格式，没有
import parser；当前64节点、每节点每类最多64条边，输出自然不超过149,762 bytes。
该host容量不是系统总包数限制，无需增加通用图框架、递归栈或逐字节容量状态机。

该digest只是完整身份的依赖分量，不分配PackageInstanceId/AssemblyRevision，不签发Action，
不产生NativeLoadPlan或cache key。依赖分量相同也不能代替完整实例相等性或Ready可启动性。
不同合法provenance不进入self或依赖身份，但构造checked graph仍必须消费当前信任输入。

### 当前证据与未完成项

真实consumer与两个provider沿用§88已签名的完整工件，full/stripped六组均进入联合检查。
同一consumer的self/provenance保持不变，选择两个不同provider后依赖投影不同；全部六种
node排列、增删无关合法provider、同一consumer的第二份合法attestation保持root投影不变。
缺失/多余/重复/错序选择、Runtime absence、错export/variant/reference、过期epoch、空或
未知key roster、无关节点的错签名/原始对象均有拒绝测试。

Resource/Service另用明确synthetic签名的metadata corpus。每个fixture在进入图测试前先单独
通过self/profile/provenance，避免绑定负例因为无关坏包而通过。资源测试覆盖双对象export、
explicit absence/presence、必需资源缺席、上下版本边界、logical ID、完整ABI和exact pin。
服务fixture复用真实consumer ELF，同时新增合法InterfaceContract及package-level服务声明；
ELF不选择这些服务，也不声称实现echo业务。两个服务节点互相依赖，并共同依赖真实Native
provider，验证六种重编号、Content先于Service、共享与两个相同revision显式节点的区别。
另有exact interface/revision/whole contract错配、存在但不属于目标entry的variant、64及65535
越界variant负例，以及63服务节点加1共享Native provider的满容量环。

低消耗子代理完成只读核对并尝试fixture；父代理修正了其fixture中的接口格式、roster、
不存在的export引用和root重编号问题，改用owned测试数据后才运行验证。只读复核提出的
移位panic和无界输出并不成立：前者已有manifest getter范围检查，后者已有上述图上限。
补足边界测试和说明，未为这两项增加重复校验或新的容量管理实体。

验证：packaging全部124项测试通过（新增9项）；OpenSpec严格验证、rustfmt和diff检查通过。
本轮host-only修改复用已验证的实际工件，未重跑无关C3生产QEMU或重新签名这些原始包。

完整Assembly policy及实例/Action/LoadPlan/cache identity corpus继续作为4.2验收，未缩小
原任务成功条件。4.3独立machine policy与4.4持久发布恢复保持开放；C4运行时和用户admission
仍未开窗。此次只修改host packaging与设计记录，没有修改C3冻结工件或内核栈。

## 90. 完整装配输入先分清稳定选择、可变head和本代授权

承接`16f2c37`。上一轮已有依赖检查，但完整policy缺少canonical输入，不能继续靠拼digest
完成4.2。本轮核对namespace、safe、Action、NativeLoadPlan、capability、IPC policy和
kernel lifecycle类型，形成`assembly-identity-design.md`。它是后续codec的架构输入，
没有宣称policy或identity corpus已经实现。

### 按授权采用的裁决

`/bin`绑定workspace assembler的ActionView，新的lookup读取当前已提交AssemblyHead；
旧ActionHandle仍固定原装配、namespace和初始grants。NamespaceRevision固定解析根/binding，
不冻结所有provider的内容head，也不把整张action表递归塞进代码实例身份。否则新增一个
无关alias会让全部实例失效，并形成Assembly→Namespace→Action→Assembly的身份循环。
namespace-layout回填了这个边界；没有新增可自行切换装配的应用接口。

safe的StateBinding固定branch、owner/scope、schema与迁移选择，普通写入改变独立head。
若把head直接并入代码实例，每次正常state commit都要重新装配，违背safe作为持久状态
和snapshot独立记录heads的意图。迁移仍与新Assembly/safe head原子提交，rollback仍干净
重激活并等待旧write lease回收；相同bytes不恢复旧generation/handle。app-deps-safe-data
同步说明，StateSchema深验证仍是缺口，未用任意对象摘要代替。

显示用户名与稳定owner继续分开。新显示视图可以经新namespace/装配供新Action使用，
已有Action和进程保持旧视图；纯显示变化不要求复制代码实例。binding目标、ResolutionRoot
或访问规则变化才进入相关实例policy，不能让parser自行把一般路径差异当作纯显示变化。

持久PackageInstances表采用显式声明键排序，内部node ordinal不承担身份。键是装配map
的引用名，不是新capability或自动独立realm。需要两个独立生命周期/账本/state的部署必须
在相应policy中表达；换个配置名不能凭空获得第二份grant或配额。环的复用核对整组边对应
和共享关系，不做逐节点hash碰撞式复用，也不做bisimulation折叠。原声明键可对应且相关
输入/拓扑未变的组必须保留，不能用全量重建作为无关子图验收的替代。

### 不提前编码错误的policy求交

shared现有304-byte规则可复用，但只承载一个operation；完整集合、interface结构、资源
求交及来源授权仍分别验证。rights/transfer可取交，范围可收窄；一次操作的必需reservation
不能统一取min来满足上限，超出可用额度应失败。bulk disposition和operation units语义也
不能被资源调配改写。期限模板与当前ClockEpoch/AbsoluteDeadline分开，重启不自动续期，
workspace rollback不回滚来源grant/revocation事实。

RuntimeCode作为进程内成员共享宿主身份/CAP/safe，不因库包另有独立服务部署而引入服务
自身的grants。Service provider则是独立进程。完整identity和LoadPlan将按这些实际作用
选择相关policy，而不是把§89整幅包图中的所有节点都映射成ELF或当作一个执行realm。

Action/LoadPlan单向消费已提交Assembly，Assembly不含live handle或反向引用自身的plan。
无关action变化可以保留原实例，但新source的LoadPlan仍需绑定新SourceAssemblyRevision；
可重用已验证纯代码页，不能改写旧plan的来源来冒充新派生物。

低消耗子代理只读复核namespace/safe/环/无关子图边界，父代理核对kernel局部ID与完整IPC
规则，并完成设计和权威文档回填。本轮只改文档，验证OpenSpec严格检查、局部链接及diff；
不为文档重跑host或QEMU，也未修改内核栈。

后续按本文实现完整policy/namespace/state canonical输入，再把真实双provider接入完整
实例/Assembly/Action绑定/LoadPlan/cache corpus；4.2、4.3、4.4保持原成功条件。本文没有
提前开C4运行时，也不代签C5真实admission和普通用户StartCommit。

## 91. 完整operation集的资源求交保留必需需求

承接`124b7b9`，按§90实现已有明确语义的资源policy分量。新增
`shared::interface_policy::resolve_resources`，输入完整InterfaceContract、完整候选规则和
逐dispatch-key的OperationResourceLimits，输出仍是既有InvocationPolicyRuleProfile，直接
复用304-byte编码。没有新增PolicySetSeal、独立持久wire或runtime registry。

limits只表示部署允许的单次reservation、call时长、per-origin outstanding/四维budget与
调用delegation上限，不是设备容量或当前用量。候选与limits必须和接口operation逐项完整
对应，并保留OperationId/mode/call-kind整个键。候选规则先通过canonical和request contract
检查，再收窄允许的时长、outstanding、各预算维度与调用delegation ceiling。

operation units、单次reservation、request/attachment选择及bulk disposition保持候选原值。
reservation必须同时满足部署的单次上限和收窄后的per-origin budget；任何维度不足都失败，
不能靠减少需求凑出一个合法profile。零时长、零outstanding同样拒绝，零delegation则合法。
先预检全部operation再写output，后半组失败不会泄露已收窄的前半组；成功不改output尾部。
沿现有16-operation上限做两遍有界计算，没有堆分配或额外scratch registry。

7项shared测试覆盖完整集合/键域、错序/重复/缺项、request错配、各资源维度的单次与累计
上限、late failure零写入、精确边界、宽松limits不扩大候选、确定性/幂等、16项满集合和
编码字段变化。packaging另复用已有完整Native+synthetic服务声明fixture：改变部署budget
会改变规则bytes，同一manifest/原始对象/provenance仍通过self/profile/签名检查。该fixture
不声称真实IPC服务已运行，也没有把预算写回PackageRevision。

低消耗子代理只读核对IPC与预算语义，父代理实现并复核。helper不求initial capability/source
授权交集，不检查reply或协议正文的实际实现，不代做跨operation/provider/workspace总额度
和本代registry容量检查；max_call_ticks仍是时长而非AbsoluteDeadline。这些门与完整
namespace/state/realm输入继续保留，函数返回Ok不产生安装或执行许可。

验证：shared all-features 289项、packaging 125项通过，共414项；新增键域负例后7项专项
复验通过。shared默认feature的RV64 no_std检查、OpenSpec严格检查、rustfmt/diff通过。
未重建C3冻结root、未启动QEMU、未改变内核栈。4.2完整身份corpus及4.3/4.4仍开放。

## 92. StateSchema验证完整声明，私有数据实现仍归包

承接`05f6f7b`。manifest此前只检查StateSchema的kind与引用，check_objects不解析其正文，
这使任意诚实hash的bytes都能冒充state schema。本轮按§90补这一输入门，没有把safe
数据解释器、迁移执行器或新的状态服务混入shared/Package Store。

按授权采用的格式是包拥有的完整声明：wire major、非零state format revision，及Layout、
Invariants、Initialization、Compatibility、Migration、Concurrency六栏。字段有定量UTF-8/
长度/LF规则、固定顺序和完整摘要；数字版本相同不建立兼容关系，正文不产生权限，也不由
parser推断migration entry、UserId、SafeBranch或lease。平台校验声明身份，包实现私有
布局和数据行为，实际迁移结果继续由既有事务验收。

`state-schema-v1.0.md`固定24-byte header、每栏最多8192 bytes、总长最多49,200 bytes，
没有扩展块、padding或文本normalize。shared新增无分配parser/encoder，摘要覆盖独立
`ScriptOS State Schema v1\0`域、u64长度及全部原始bytes。encoder先完整预检，错误零写入。
manifest先核对raw长度/hash，再解析所有StateSchema对象，包括未被State表引用的对象；
保留State scope/migration-present/index的原规则。

独立Python struct.pack生成655-byte counter schema，6项专项测试覆盖golden、非对齐、
Unicode文本、所有截断、header/保留字节/字段长度/UTF-8/控制字符、边界大小、失败零写入、
每栏及format revision的摘要敏感性。引用和未引用两种manifest都拒绝诚实重hash的坏schema，
不能靠无关hash错误代签负例。旧outer manifest的纯wire golden仍保留其明确占位性质；
原raw-object测试改用有效schema，避免新检查掩盖原本要验证的缺ContentAbiContract错误。

Native联合fixture复用真实consumer ELF、完整Content ABI与runtime provider，只添加明确
synthetic的state metadata/provenance。正文、User/Workspace scope、migration entry选择
分别改变self revision与依赖投影，旧attestation均因expected revision不同而拒绝。它不
证明该consumer实现counter或迁移业务，也未把state分支绑定塞进PackageRevision。

低消耗子代理只读核对safe/StateBinding边界，父代理实现并复核。验证：shared all-features
295项、packaging 126项通过，共421项；RV64 no_std package-format、OpenSpec严格检查、
rustfmt/diff及新增文档链接检查通过。没有重建C3冻结工件或改变内核栈。

完整StateBinding、namespace/realm/capability canonical输入及联合identity corpus继续
推进；实际数据/迁移/lease事务不被本文代签，4.2和4.3/4.4保持原验收条件。

## 93. StateBinding完整保留私有owner域和静态选择

承接`0520553`。新增host `packaging::state_bindings`，完整检查候选节点的State声明与
binding集合，不引入状态服务、branch allocator或lease registry。每个manifest先解析并
核对全部原始对象，再按User/Workspace顺序要求每项State恰有一个binding，拒绝缺项、
额外项和重复项；实际StateSchema摘要必须与binding一致。

按授权采用的branch名字是完整owner域内非零u64：
`(WorkspaceId, Option<UserId>, logical PackageId, branch)`。branch owner负责持久分配并
保证域内永不复用，后续activation认证该关联；这个整数不是capability、路径、raw-store
ObjectId或当前head。User scope必须恰为部署UserId，Workspace scope恰为None，package
必须是manifest的logical PackageId。只读不允许绕过这些检查访问别人的包私有数据。

输入的user采用Option：有User state必须Some(nonzero)，仅Workspace或无State允许None，
Some(0)仍拒绝。低消耗子代理只读复核指出最初无条件要求UserId会过度约束workspace-only
输入；父代理对照safe规范修正，并加上无subject正例及User state缺subject反例。

读写模式明确为ReadOnly/ReadWrite；候选内同一完整branch至多一个写绑定，可有显式只读
视图。branch当前schema兼容性、实际授权、旧write lease回收以及新lease取得继续由事务
检查，静态通过不证明这些运行事实。migration executable可不选；若选择，必须属于该
scope在manifest声明的migration entry且为Entry-role variant。None和Some(0)不同，选择
入口不表示每次launch都迁移，也不从schema文本猜入口或替包证明迁移实现。

节点state投影为u16条数与每条96 bytes，最多194 bytes，完整字段与顺序回填
`assembly-identity-design.md`。输出保留owner/branch/schema/access/迁移entry及variant，
不含输入node序号、可变head、运行lease；无State的部署域由完整realm分量另行保留。
它只是完整实例preimage的一个分量，没有新增独立digest、持久Assembly wire或导入接口。
输入沿已有64-node候选上限，最多128条StateBinding，失败不会返回半套checked结果。

7项专项测试覆盖两scope完整投影、私有owner错配、workspace-only、缺项/重复/错序、
候选重复写入与只读共享、不同完整owner域同号branch、入口所属variant与越界值、
Some(0)、node重编号/无关节点稳定性、选择敏感性、诚实重hash坏schema和最大候选集合。
迁移选型fixture使用真实consumer ELF及Native profile检查，添加的state/entry metadata
明确为synthetic，不声明该consumer实现迁移业务，也不替完整provenance/准入检查。

验证：packaging全量133项通过，包含新增7项；OpenSpec严格检查、rustfmt/diff通过。
本轮只修改host装配输入与文档，未重建C3工件或改变内核栈。完整namespace/realm/grants、
联合实例/Assembly/Action/LoadPlan/cache corpus及4.3/4.4继续开放。

## 94. 不可变symlink是包内entry，不是依赖或可执行对象

承接`8051963`，本轮从namespace输入核对发现D108与ordinary manifest之间的实际缺口：
原ObjectKind只有1–8，没有表达`/app`、`/deps`中不可变symlink的类型。先以独立改动补齐
这项已确定语义，不把namespace/授权图或VFS runtime实现一起塞进manifest。

新增ObjectKind=9 Symlink，raw bytes就是完整TargetText，复用Object.byte_length与
ObjectHash，不增加header、digest域、可变LinkGeneration或独立link对象服务。immutable
link由exact PackageRevision与entry path限定，生命周期及包归属沿既有sealed包对象。

按用户授权推荐固定单target为1–4096 UTF-8 bytes。声明零长度/超上限在外层编码和解析时
拒绝；实际对象先检查完整长度/hash，再拒绝NUL/非法UTF-8，包括未导出的link。共享无分配
`symlink_target`使用同一规则，非package-format构建也可检查文本。长度按bytes不是字符数，
保留非对齐UTF-8输入；没有Unicode、大小写、`.`/`..`、重复斜线或宿主路径normalize。

这个上限是包内容准入界限，不是VFS累计解析预算。follow次数、累计文本/分量、directory
reads及重试仍在VFS ABI门单独固定。目标可相对或绝对，可dangling、自环或互环；包检查
不跟随、不要求目标存在，也不补出requirements、扩大export集合或选择provider。

看似shell变量、`~`、命令替换、URI或magic-link的字符串仍是字面路径文本。D108禁止的是
特殊解释/权限逃逸，不是这些字符组合的黑名单；这里没有新增展开器或target lookup。
link自己的Object.path仍遵守已有严格相对路径规则，link与同路径子对象的前缀冲突仍拒绝。
Resource可显式导出link，namespace必须保留entry类型；Executable和RuntimeCode variant
仍只接收实际执行对象，不能借link绕过。`/bin`继续由Action声明独立表达。

父代理实现shared校验与6项专项测试，另补一项Executable/RuntimeCode拒绝测试。独立手工
构造完整480-byte manifest并与encoder核对，首次运行发现测试requirement header偏移错误，
修正到既有record_bytes@20后通过。测试还覆盖边界、UTF-8/NUL、诚实hash坏目标、原始对象
tamper、缺导出/目标仍合法、声明错误零写入、前缀冲突及kind/原样目标的self身份敏感性。

低消耗子代理只读核对消费者并在原synthetic Resource fixture中加一项联合测试，父代理
复核并收紧等长tamper的预期错误。完整ABI/manifest/profile/签名的显式Resource选择可以
携带dangling link；改变provider TargetText改变provider revision与依赖投影，同一consumer
self/provenance仍通过。该测试不证明VFS真实follow行为或整个namespace身份已完成。

验证：shared all-features 302项、packaging 134项通过，共436项；RV64 no_std package-format
检查、OpenSpec严格检查、rustfmt/diff通过。没有重建冻结C3工件、启动QEMU或调整内核栈。
完整namespace/realm/grants及联合identity corpus仍是4.2开放项，4.3/4.4不被此改动代签。

## 95. 内容namespace直接派生，不复制装配选择

承接`f8c96ef`。按§90继续落实namespace输入，本轮完成能从现有完整输入直接推导的
`/app`与`/deps`内容描述。没有创建第二份可独立选择provider/export/alias的namespace表，
也没有用任意DataGrant或policy摘要冒充其余原生根的完整输入。

新增`DependencyBindings::content_mounts(node)`，只消费已通过全部self/profile/current
provenance和显式Content/Service检查的图。`/app`取本consumer全部self Objects；`/deps`
只取直接ContentBindings的显式export，以本consumer的manifest alias命名。optional
Resource=None不生成alias，Service和传递Content依赖不进入文件树；这不删除固定虚拟
`/deps`根，完整namespace仍须提供全部七个原生根。

按推荐采用的read语义，RuntimeCode export也保留完整显式对象集，包括未选执行variant；
read与execute分开，选中的executable仍由原binding和LoadPlan约束。不能靠读取其它variant
把它加入当前执行闭包，也不能因选型就静默删除已声明可读的export成员。

每个ContentMount只是挂载路径、exact PackageRevision和有序`(object index, Object)`的
派生值，保留原path/kind/length/hash；这些索引引用完整包manifest，不是runtime handle、
物理页或host文件。Symlink保留其entry类型，不跟随或复制目标。mount按路径bytes排序，
对象保持原manifest顺序；slot先正确关联alias，再排序，不把输入node ordinal写入描述。

这些挂载的叶子均为sealed包对象集合，不反向挂到另一个NamespaceRevision；即便依赖图
有合法Service环，或包内容有symlink环，也不构成这里的静态mount cycle。外部view组合的
静态环仍须独立拒绝，不能用当前两根代签D108全图检查。沿已有64-slot/256-object上限，
最多65项mount、16,640项对象描述，借用manifest字符串，不复制原始文件或构造新持久wire。

低消耗子代理先只读核对D108，再承担Resource/Service边界测试；父代理实现派生函数，
独立增加实际signed Native双provider、full/stripped对象投影、完整self隔离、无关节点及
全部六种node排列测试，并复核子代理结果。额外attestation不改变内容视图；未导出provider
metadata保持不可见，选择不同provider只改变对应`/deps`而保留consumer `/app`。

其余输入继续分开处理：`/bin`需要ActionView可见性，`/safe`需要StateBindings，`/tmp`
需要activation规则，`/data`与`/mnt`需要完整DataGrant/volume-share稳定目标、解析根与授权。
当前规范仍将DataGrant对已发布handle的revoke语义列为独立VFS契约。进程NamespaceHandle
与窄DirectoryHandle的synthetic root不能自动合并，本轮不因底层内容相同扩大后者authority。
完整装配identity及4.3/4.4仍开放，C3工件与内核栈保持不变。

Resource联合测试覆盖optional缺项、Symlink类型、多个slot/alias反序、Service环，以及
256-object export在1/63/64/127/128/255位的精确mask。父代理复核后补齐同时存在两个alias
时的排序断言和真实三层Content图的直接可见性，避免只有单alias或Service环间接代签。
验证：packaging全量138项通过，补断言后的11项Resource/Service专项复验通过；OpenSpec
严格检查、rustfmt/diff与局部文档链接通过。只改host派生和测试，无需重建root或重跑QEMU。

## 96. provenance独立签名角色，完整machine接线需联合迁移

承接`0dd07c8`。为推进可独立处理的4.3，本轮核对唯一MachineGenerationManifest与实际
root/ordinary签名消费路径。当前v3 digest只绑定boot roster；C3 root bundle收集key ID的
parse观察、root生成器的临时单key自验，都不能代替machine provenance信任检查。
这项差异按独立改动记录，没有局部接一份环境变量roster去改冻结C3的生产结论。

新增`ProvenanceTrustPolicy`作为未来同一manifest的输入分量，constructor入口为已有
`MachineGenerationManifest::check_provenance_policy`：先验证原manifest，再要求独立非零
epoch、1–8项严格按key ID排序的有效Ed25519公钥。provenance key ID沿已有独立BLAKE3域，
boot ID仍为D125 opaque名字；不因ID构造方法不同就允许同一public key双角色使用。
两表之间同public key或同key ID均拒绝，表内重复/乱序、非法key、空表和超界也拒绝。

按授权推荐的规范分量为epoch u64、count u32、reserved u32=0及完整key ID/public key pairs，
整数LE、80–528 bytes，输出不足零写入，成功保留尾部。不引入第二manifest、独立wire加载器
或digest authority，也不编码attestation、私钥、source/compiler观察。`verify`直接复用
VerifiedBuildProvenanceFact，expected revision仍需从已重查self推导，不让attestation自选epoch
或roster。该分量没有写入旧`policy_digest()`，不能以helper成功声称当前C3已绑定新信任输入。

`machine-provenance-design.md`固定后续完整v4硬切方案：同一manifest必需字段、canonical
字段顺序、跨role隔离、root/ordinary不同self preimage但同policy消费，以及生成器/HiveBase/
formal kernel/raw builder的全部联合入口。policy不包含formal kernel自身hash，保持构建链
单向；C3历史工件不是第二条长期兼容执行路径。完整machine摘要与三方签名工件证据仍须
实现和验收，不用当前分量bytes测试代签4.3，也不提前启动exact十一根。

低消耗子代理先只读定位，再补shared边界/隔离/编码测试；父代理实现policy与实际Native
消费测试并复核。三项shared新测试覆盖两种cross-role冲突、invalid/duplicate/unsorted
roster、最大8项、独立拼接的preimage、epoch/key敏感性、短输出与尾部；旧resource漂移
测试补充拒绝在无效machine上构造新policy。父代理另用六组实际full/stripped签名包重查
self/profile，再验证exact事实；错误epoch/roster/self、等长payload/signature篡改拒绝，
另一份合法attestation仍可支持同一consumer revision。

验证：shared all-features 305项、packaging 140项通过，共445项；补强断言后的9项machine
专项通过。RV64 no_std machine-generation检查、OpenSpec严格检查、rustfmt/diff和局部
文档链接检查通过。冻结C3工件、内核栈及普通用户运行时均未改动；4.2、4.3、4.4仍开放。

## 97. provenance成为唯一machine的必需输入，整代切换v4

承接`e8747cc`和§96，本轮完成同一manifest的联合迁移。按用户授权采用既定推荐：
provenance epoch/roster进入唯一MachineGenerationManifest，不再保留临时分量的公开构造
入口。machine digest硬切`SOS.boot-machine-policy.v4\0`，原字段顺序之后，在boot roster与
BootServiceSet digest之间加入epoch/count/reserved/完整公钥及key ID。测试machine epoch
从4升为5，独立provenance epoch为1；采用既有formal测试builder的公钥，与boot公钥隔离。

TrustedProvenanceKey只持有public key，key ID按原provenance域派生，避免编译期维护两份
同源配置。构造器拒绝零epoch、空/超界/乱序/重复roster、非法公钥，以及与boot任意同公钥
或同key ID。manifest.validate复核，HiveBase将provenance校验失败归入原InvalidTrustRoster。
完整machine摘要使用同一shared算法；没有host专用摘要、第二manifest或运行时v3回退。

root producer删除命令行provenance epoch输入，直接取manifest选择的epoch；外部签名私钥
的公钥必须命中manifest roster。bundle发布逐root重查实际内容派生revision，再用同一
policy验签，保留具体错误原因及root index。unknown signer、wrong epoch、签名篡改均拒绝。
普通Native corpus继续用完整machine输入和真实六组包验证typed事实，不把另一份合法
attestation误当成新的PackageRevision。签名事实没有变成StartPermit或PackageReady。

BootBundle实际仍只承载每root四类对象：plan/context/handle/image，没有detached attestation。
因此host发布门执行provenance验签，target核对boot签名认证的v4 policy和exact内容；不能
声称target再次验证未收到的provenance签名。本轮不为此增加bundle object或新的handoff
权威。未来ordinary admission必须拿完整self/attestation消费machine policy，仍无普通用户
运行准入证据。4.2完整装配identity、4.4持久发布及4.5新root门不由此代签。

首次formal cross检查发现HiveBase错误枚举分支缺失，已补齐原typed拒绝映射；另复核测试
helper借用，将静态测试roster保持为static，避免返回policy携带局部借用。后续profile门正确
拒绝新编译ELF与旧生成记录不符。用新host生成器和旧v52全部ELF，仍逐字生成旧profile，
排除了host身份算法漂移；新profile只有每root四项内容派生摘要变化，所有角色、依赖、
ReadyContract、权限/资源配置保持相同。PM首个LOAD差异为`a2 >= 128`改写为`127 < a2`，
unsigned语义相同，StartupData源代码未改；新的exact内容仍必须生成新profile后整代对账。
受审更新生成source，不绕过原byte-compare，也不把新工件覆盖成v52历史证据。

低消耗子代理补构造器调用、完整preimage与边界测试、只读target消费审计和QEMU观察器
路径适配；父代理复核并补回短output零写入、尾部保留和8-key上界。完整machine摘要测试
独立逐字段拼接，不调用被测分量encoder，域使用规范literal；epoch/key改变完整摘要。

shared all-features 305项、packaging全量141项通过；正式门kernel 930项和signed raw语义
1项通过，host/cross/ELF/debt全部通过。formal首次完整调用深度门通过后，仅被此前
packaging/lib.rs模块顺序的rustfmt要求挡住，已作最小重排后完整重跑通过。当前Thread/idle
256KiB、runtime240KiB加entry16KiB保持；最深runtime231,328字节，bootstrap60,816/65,536，
HS126,096/131,072字节，没有因单帧阈值拆函数或增加scratch。

工件保留在`target/c3-machine-v4-20260909/`，正式日志`formal.log`与逐文件`sha256.txt`。
核心摘要为：kernel `10a093ea6cf394e1746bd4be7dc99855232c5b3ee5d1a535bb4947f05a53b959`；
boot `49bbf1dda40a11e819e5e028d262f6a6fd46239053aae524406892cf54f166c5`；
signed raw `23bbce7984a022f04009f591e6fdbe530248d84b38d9e5881932b53e5ad48067`；
formal log `26c03ec9a3964009f4be2d86a0b3c253e31d03098368c06eb700e5fb842251c7`。
完整machine policy digest为`622ff25948ba3682cfd31ab85ab9606ab04d34367ebdffc3aa3c1a3899cf8854`，
磁盘control的machine epoch为5。仅在受保护前缀之后拼接原formatter normal区，provision后
前67,584个512-byte block逐字相等；没有重签、修改slot或绕过boot认证。

首轮无注入QEMU实测全部Ready/CryptoReady及302次Audit Drain，原盘由Closed进入Open，
boot attempt从0进入1。第二轮直接消费首轮post.raw，全部Ready/CryptoReady、304次Drain及
RecoverOpen通过；host按原shared格式独立核对Closed → Open → RecoveredOpen，anchor
代际1 → 2 → 3、session sequence0 → 1 → 2、unclean count0 → 0 → 1与boot attempt1 → 2。
仅原A/B BootControl页按协议更新，两个签名slot及其余protected prefix逐字不变；两次QEMU
均在完成观察后由host SIGKILL，未伪称guest clean shutdown或物理断电测试。

两次observer/trace/post.raw及独立inspector、磁盘事实、链式verify保留在同一目录，
`runtime-sha256.txt`的SHA256为`1a3bff32b09a385b9eeca2a4b1a1003d785b086e9881b847093f00a9c5a97902`。原machine epoch5及完整v4 digest在两次
control中全等，actual Ready请求/回复、PM Start的ClockEpoch1/2与磁盘事实对应。
OpenSpec严格检查、rustfmt/diff和局部链接检查通过。4.3现已勾选；下一步回到4.2尚缺的
完整namespace/realm/capability及联合装配identity，4.4持久发布继续独立处理，不提前开4.5。

## 98. namespace完整授权输入与已发布DataGrant访问路径的撤销

承接`4f73c69`，4.3已闭合，回到4.2的完整namespace/realm/capability输入。核对D108和
architecture index后发现，已打开文件/目录/派生流在DataGrant revoke后的处理明确仍是
未决项。仅把grant名字或未知digest塞进namespace分量，会绕过这个前置，不能继续用
“/app与/deps已经派生”代签完整namespace。本轮先按用户授权固定取舍，不先造新wire。

新增`namespace-authority-design.md`，定义同一份持久选择与激活/访问事实的分界。持久
输入保留完整grant来源、typed subject/对象根、rights、派生范围与lifetime选择；当前
provider/object/ClockEpoch、grant撤销状态与AbsoluteDeadline必须由原权威重查。持续
授权须由来源显式声明，session授权不可凭重启续期；扩大或改目标需要新的明确授权。
对象名字仍由VFS owner认证，不拿raw-store offset、path或任意摘要自证身份。

推荐采用revoke同时覆盖已打开目录/文件及派生ByteSource/ByteSink的语义：来源mutation
门关闭新操作/派生/发布，与Open/Delegate竞争；所有子授权保持祖先lineage。已接受
effect按原operation保留，pending和部分I/O必须报告真实终态/count，不把已创建/截断/
提交写入倒放。结果不确定仍为Unknown/Pending，revoke完成屏障还要等旧事务结果处理、
buffer/credit附件及MM mapping/fault路径回收。epoch翻转本身不能证明CPU已失去PTE访问。
已读私有bytes和独立授权不受回收，进程退出不撤销owner授给其它主体的授权。

持久撤销独立于workspace snapshot，来源重启后不得把旧名字或clock重新解释为有效
handle。VFS owner处理授权，MM处理原typed映射撤销/D130/shootdown，D90处理进程原
lifecycle附件，不新增SYSTEM grant root、PM授权副本或VFS直接清PTE接口。实际持久
revoke/journal/receipt、文件effect及reply-loss仍按4.4/VFS独立门设计和验收。

七根namespace全部由同一checked选择导出：content/state不能再传一份重绑定；data是
明确授权的稀疏子树，合成祖先不暗示遍历owner整树的权限；不做mount shadow、union
权限合并或默认disk。外部view静态closure要完整且与认证revision一致，DAG共享允许，
任意cycle拒绝；service环、symlink文本与静态mount图分开。

持久binding名称选UTF-8原bytes、大小写敏感，无Unicode normalization/case-folding/
转义；规范path拒绝重复/末尾斜线、dot/dotdot及控制字节。这个规则不预处理运行期
PathText，也不改变D108逐分量的symlink/parent语义。owner alias是显式显示投影，完整
Namespace/Assembly包含它，相关实例投影只剔除被标记的显示段；owner、grant、对象根、
rights和其它路径仍保留，避免把用户rename与权限变更混成一种失效。

低消耗子代理只读审计D108、文件流、D90和映射撤销的既有约束，再复核新增设计。父代理
整理完整输入与完成边界，并同步architecture正文/索引、assembly设计和OpenSpec入口。
本轮未增加无法真实认证的grant fact、假policy codec或新runtime状态。剩余typed名字/
rights/容量与完整canonical编码仍须共同实现；4.2保持开放，已完成4.3及C3证据不变。

复核补充：仍有合法ReadBorrowed attachment时禁止scrub，最后引用必须有真实scrub/recycle
才可复用；选择性grant撤销不铸造整个AddressSpace的D130 receipt。`GrantRevoked`只是
本设计的VFS/文件流业务终态名，当前kernel ABI没有该状态，后续wire须明确映射而非私占
错误码。OpenSpec严格检查、diff检查和新增/改动文档的本地链接核验通过；文档设计变更
不重跑kernel/QEMU，也不把之前的运行证据移作DataGrant实现证明。

## 99. DataGrant选择的稳定名字与分型编码

2026-09-09，继续4.2。按用户授权采用推荐值：选择分量固定208 bytes，部署声明键各最多
64 UTF-8 bytes，后续委托深度0–8。固定长度便于无分配检查，两个名称槽的零尾确保一种
语义只有一种编码；这不是新增持久对象或独立manifest，也不改kernel全局委托上限。
完整格式见[DataGrant选择 v1.0](../../../docs/interfaces/storage-formats/assembly-data-grant-v1.0.md)。

来源使用`(WorkspaceId, provider deployment key, grant)`，对象使用同一provider域内不
复用的非零u64名字；owner保留User/workspace或Workspace，subject保留User/Group，目标
另绑定workspace与exact deployment key。跨workspace以及owner与subject不同可以是合法
共享选择，不能由本地codec一律拒绝；实际来源、对象与目标关联仍须激活路径认证。
Group只固定schema形状，不开放M1 group授权。声明键不是新执行realm，不能靠改名字
获得第二份生命周期、权限或额度。

Directory与File分别编码本地rights，另有ByteSource/ByteSink派生选择，不复用kernel
全局HandleRights。Directory的file rights是解析后子文件的权限上限，要求Lookup；对目录
自身的Metadata/List/Create不强制附赠Lookup。File不能携带目录rights；MapRead须有Read，
ByteSource须有Read，ByteSink须有Write或Append。Read不隐含mapping或execute，Append-only
流不能改写任意offset。子handle继续保持或显式收窄原ResolutionRoot，不接受调用者自报
ancestry事实；挂载位置及进程namespace/窄synthetic view两种来源由完整namespace接线。

独立审计指出派生许可不能只写成模糊的“遵循来源”。补定v1采用现有字段的固定组合：
Directory Lookup允许在原授权域派生子Directory，非零file rights允许派生该ceiling的
File，stream rights对应流派生。不新增“可Lookup但禁止返回等权限窄子目录”的开关。
局部解析取得子handle不等于跨主体/目标委托；后者仍受深度和来源检查。Root只可保持或
显式收窄到认证子树，是本profile固定规则，不存在可选择扩大的bit。

Session与ContinuousSource都选择每次激活的有限时长。持续来源必须是原授权记录明示且
当前仍有效，不能重放session或旧ClockEpoch/deadline。来源必须覆盖已选rights及委托深度，
不足则拒绝；本代deadline受来源与所选时长共同限制。grant epoch、tombstone、签发proof、
原授权记录及Endpoint均不编码为持久选择，不以非零整数或decoder成功代替授权事实。

shared默认feature提供无分配parser/encoder。精确长度、所有tag/保留位/文本零尾和UTF-8
均检查；名称按原bytes比较，不case-fold、Unicode normalize或trim。encode先检查全部
输入和输出容量，失败零写入、成功只写本分量。新增tag/right须升级完整Assembly schema，
不保留忽略未知权限的兼容路径。

低消耗子代理补测试，父代理复核后要求拆开多重违规反例，补合法权限组合、两侧名称边界
和全部身份字段变化；另委托只读审计编码与D108/namespace设计的一致性。完整namespace
静态closure、realm/initial CAP及Assembly/Action/LoadPlan联合identity仍待实现，4.2保持
开放；原C3和4.3运行证据不作为DataGrant授权、撤销或用户启动证据。内核栈沿用已放宽预算。

验证：shared all-features共313项通过（含本分量8组测试，覆盖16种tag组合和逐项正反表），
RV64 `no_std` library编译通过；OpenSpec strict、rustfmt、diff与文档本地链接核验通过。
本轮无target消费接线，不重跑kernel/QEMU或改写已冻结的boot/root工件。

## 100. 七根namespace组合与完整外部view检查

2026-09-09，继续4.2。上一轮§99已提交DataGrant编码，本轮把namespace静态输入实际接入
同一Content/State来源。完整定量和投影布局见[namespace输入设计](namespace-input-design.md)。

复核发现StateBindings原来只保留节点数量：它与另一份同数量DependencyBindings都可能
各自合法，但属于不同self或部署域。现在保留已checked的完整revision/workspace/optional
user，namespace组合入口逐节点核对，连没有State的节点也不能错配。删除冗余packages
计数，继续用同一source表长度；原state projection bytes不变，不保留另一份objects或
branch授权表。app/deps由原content_mounts派生，safe直接取同源state projection。

七根固定，bin只保留当前workspace assembler声明键和AllAuthorized/有序Named visibility；
Named空表即不可见，不把当前Action表/AssemblyHead嵌入投影。tmp选用固定私有RW+NX规则，
最大logical bytes/entries显式输入，同时为零表示空只读根；实际额度预留/退出清理仍须
runtime实现。data/mnt合计最多256项，owner alias和Named action分别最多64项。

/data由typed owner及owner-relative path构造，User显示alias显式标记，Workspace owner只
对应本workspace的@workspace；不靠parser猜用户名段。完整namespace保留alias，相关投影
只去掉这张显示表，剩余binding按typed owner/path排序，避免rename引起排序后间接漂移。
直接grant的subject/target须与本声明user/workspace/deployment一致；user=None可以构造
无DataGrant的workspace namespace，不臆造Workspace principal或默认group授权。实际
UserId和membership仍需admission认证。owner/charge独立保留，挂载不转移原计费域。

自身deployment声明键只供组合关联和grant target核对，完整Assembly另行保存它；它不
独立产生新的执行realm。真实授权target/source和ActionView来源中的键继续进入bytes，
不能借改声明名把授权、state write lease或资源账本复制一份。

外部view为provider发布的完整grant-backed静态挂载描述，最多64个view、总共256条边。
每个稳定source workspace/key/object只定义一次；完整owner/charge/path/target编码进入
revision，View边必须指向完整子描述并exact核对来源/owner/charge和重算的child revision。
从叶到根计算内容承诺，节点序号不入bytes；DAG共享保留，cycle/缺失目标/重绑拒绝。
Object是对真实叶类别的选择，不是认证事实，不能用它隐藏未披露的静态mount；provider
激活路径仍要证明实际类别/完整revision、当前授权与epoch。内部grant不能被调用者从描述
抽出来安装为自己的initial CAP，路径权限逐层收窄，不做union。

低消耗子代理完成source关联、外部view初稿和测试，父代理负责七根组合并逐项复核。复核
修正两处具体问题：target_projection原初稿没有绑定checked集合，可能绕过child/source
重验，现必须通过同一ExternalViews实例；shadow原先只比相邻路径，/a、/a-、/a/b会漏掉
祖先，现检查所有已出现mount。合并target编码，移除按魔数倒插tag的重复路径。

测试用实际已签名Native consumer/provider验证同源组合、双provider选择和节点重编号；
非空User/Workspace safe使用真实schema bytes、测试内扩展metadata与重新签名的attestation，
分别改变每个scope的branch/access，确认同一self/schema/owner下两种namespace投影均变化。
该metadata fixture不宣称真实迁移实现或完整构建来源。父代理去掉测试中的Box::leak，使用
局部借用，并把同时改变branch/access的反例拆开，避免一个字段漏编被另一个变化掩盖。

完整Namespace选择与related投影已实现，完整Assembly外层wire、realm/initial CAP/资源
组合、Assembly/Action/LoadPlan联合identity及当前VFS授权/撤销仍在原后续门。4.2保持
开放，没有发布NamespaceHandle、root、grant或用户进程，不把host静态检查代签runtime。
内核栈继续沿用256KiB和已定完整调用链预算，本轮没有单帧优化、kernel/boot工件变化。

验证：packaging全量161项通过；新增外部view10组、namespace7组及非空state组合1组，
原state suite扩为9组。独立golden核对完整投影字段；64 view、256总边、1024 bytes和32段
的正反边界分别验证。OpenSpec strict、rustfmt、diff和改动文档本地链接核验通过。此为
host-only装配输入变化，不重跑kernel/QEMU，也不改写历史C3 boot/root运行工件。

## 101. 实际Native代码闭包先于realm与initial CAP组合

2026-09-09，继续4.2。核对realm输入时发现，完整声明依赖图不能直接作为同一进程的加载
成员表：一个包的不同Executable可以选择不同Content/Service位，Resource不执行，Service
provider另有进程。按用户授权采用推荐边界，完整布局见[Native代码闭包设计](native-code-closure-design.md)。

复用DependencyBindings的已checked包、ContentBinding和ServiceBinding，从指定root
entry/executable派生NativeCodeClosure。成员键采用原输入(package node, executable index)，
不按object/hash/raw指针合并；同一对只加载一次，全部slot/export边保留。不同node保持原
声明的独立性，同node的不同variant保持各自代码选择。BFS只沿所选Executable的RuntimeCode
位，不把未选声明或Resource加载进来；manifest自身也禁止Executable的content位选Resource。

所选Service位导出(member ordinal, exact ServiceBinding)，供后续宿主initial CAP和realm
核对，不递归加载其provider，也不继承provider的safe/state/grants。RuntimeCode成员属于
宿主ExecutionSubject、namespace和故障域；另一个variant名称不能提供进程隔离。这里不
创建额外权限表、运行期handle或独立loader registry。

成员保留exact PackageRevision、manifest object index/hash；代码投影包含root entry、按
BFS重编号的node/executable成员与完整slot/target/export边。原输入节点编号不进入bytes，
同node多variant与不同node仍可区分。Service provider变化可以不改变纯代码投影，但
typed Service uses不能丢弃，完整相关身份必须另绑定服务和授权。本分量没有独立摘要域，
不冒充PackageInstance/Assembly/Action身份、NativeLoadPlan或可直接使用的cache key。

包数64、每包Executable最多64沿用既有输入约束，故最多4096成员；通过固定成员索引
去重，checked有序binding表直接定位对应声明，避免每条边重新扫描全部选择。没有另建
第二份raw objects表，也未改变NativeLoadRecipe的地址几何接口或MM的placement authority。

父代理复核生产实现并补实际full/stripped包的manifest成员与独立golden bytes、六种输入
节点重编号和不可达节点移除测试；低消耗子代理负责metadata选择测试。所有metadata
fixture仍通过真实self/native profile/provenance检查，测试签名不宣称重新编译或运行结果。

明确保留验收缺口：现有真实consumer只有一个DT_NEEDED/import，provider没有传递依赖，
同时选择同node多个variant、同variant多slot共享和RuntimeCode环须扩展真实链接corpus。
不能把manifest改成两个选中位而沿用单import ELF，也不能伪造checked graph代替这些证据。
此项已写入4.2后续验收，不与Service环或分别选择两个provider的现有测试混称。

realm/initial CAP/资源组合、完整Assembly外层wire与联合identity仍待完成，4.2保持开放。
当前没有target消费变化，不重跑kernel/QEMU或改写冻结boot/root工件。内核Thread/idle
继续256KiB、runtime240KiB加entry16KiB、bootstrap64KiB、HS128KiB，不围绕单帧微调。

验证：packaging全量167项通过。本轮新增6组测试：实际full/stripped成员与golden、六种
节点重编号、未选RuntimeCode/Resource、Service环的选中与未选位、selected Service provider
替换、同node两个variant分别选择。Service metadata通过真实PT_NOTE定位ScriptOS ABI note，
同步修改摘要、object hash与attestation后完整重验；父代理补精确member/ServiceBinding
断言和选中Service环，避免只验证空service表。OpenSpec strict、rustfmt、diff和改动文档
本地链接核验通过。RuntimeCode多import/共享/环的缺口保持上述记录，未以测试数量代替。

## 102. 真实多import与RuntimeCode环，修正ELF版本表边界

2026-09-09，继续4.2。§101代码成员选择已提交，本轮完成其明确留下的真实链接样本门，
不再用单import ELF推测多成员行为。[corpus说明](../../../crates/packaging/tests/fixtures/native-closure/README.md)
保存生成方式、图和证据边界；旧native-content/C3冻结工件保持原样。

E真实链接两个不同SONAME的stub，分别导入answer@LEFT_1和answer_alt@RIGHT_1。stub只
用于链接，不是部署provider；实际P导出两者，其完整contract覆盖两个使用子集。E两条
Content requirement均选择同一logical PackageId，故同一checked图可合法选择一个P
variant共享、同node的两个variant、两个相同self节点的同variant或不同variant。P的两个
Executable对应不同manifest object路径，raw ELF相同，不违反object严格递增约束。

这份真实双依赖ELF暴露生产parser错误：它把vn_next/vd_next当作当前aux链的上界，lld
的headers-then-aux布局因此在DynamicSymbols::parse失败。按Native代码闭包设计中引用的
LSB版本表规范修正：主记录与辅助记录分别按offset链读，image.at继续核对唯一file-backed
范围，保留非零/对齐/计数/终结约束，收集verneed/verdef全部record span后检查字节重叠。
这不是放宽ABI或provider门，也不依赖section headers识别记录。

另生成CE→CA→CB→CA真实RuntimeCode环。先用seed DSO建立版本依赖，再发出exact
ScriptOS note并重链双方；CA/CB都有真实versioned import和相反的RuntimeCode绑定。
函数参数带有界depth，不依赖constructor或隐藏初始化顺序。完整与strip-sections各五个
包分别重算manifest/provenance，全部通过现有self/profile/签名检查。

测试直接从NativeCodeClosure成员和每个ELF的note ordinal派生provider表，再调用原
NativeLoadRecipe，逐项比较真实relocation结果和最终权限。共享时两条导入复用同一成员
base；两个variant或独立node分配不同base；环保留已有成员回引用。四种双import拓扑、
真实环及六种输入重编号分别核对。专门对照同node双variant与不同node同样variant，确认
代码投影仅canonical node字段变化，不被相同object/hash掩盖。

低消耗子代理完成初步链接生成器、环链接probe和parser测试草稿，父代理负责生产修正、
闭包到重定位集成、完整环metadata与最终复核。复核移除初稿使用同一commands hash填写
所有provenance字段的做法，源码、LLVM binary/version、target、commands、linker map、
environment和test builder分别记录；纯汇编payload明确没有Cargo构建，记录host generator
实际调用。源码archive包含生成器/support、assembly、contract和notes，并核对完整index。
只提交公钥和观测，测试私钥留在ignored target。它是本地构建事实，不是hermetic断言。

复核也修正测试草稿的等价布局helper：原函数对当前fixture直接返回原bytes，不能证明
另一种排布。现在真实搬移H0,H1,A0,A1为H0,A0,H1,A1，更新offset并先断言bytes不同，再
比较导入事实；未对齐、对齐但越界、header/aux重叠和错误终结逐项拒绝。两次fresh build
的25项ELF/manifest/contract/source工件完全相同；调用/环境观测与attestation允许变化。

realm审计同时明确：ordinary执行只接受admission/assembler认证的User subject。State/
namespace的user=None不是Workspace执行主体，HiveBase WorkspaceResourceIdentity也不是
realm身份；资源额度仍须来自独立授权，不能用C3物理容量替代。这里只补明确边界，没有
临时创建realm manager、自证权限的整数或第二套额度表。

§101真实多import/共享/RuntimeCode环样本缺口关闭。完整realm/initial CAP/资源、Assembly
外层wire和相关identity仍需联合实现，4.2保持开放；host重定位不作为MM安装、用户准入或
真实程序启动证据。内核栈继续已批准的256KiB及分域预算，本轮不做单帧优化。

验证：最终工件packaging全量173项通过，包含本轮4组闭包/重定位/观测集成测试和2组
版本表回归；ABI合同补全后再次fresh重建，两份最终输出的25项工件逐字相同。OpenSpec
strict、目标rustfmt、diff与改动文档本地链接检查通过。本轮host parser及corpus变化不触及
kernel/boot/root工件，不以重复QEMU替代ordinary Assembly与实际运行接线验收。

## 103. Ordinary EntryContract完整结构与initial CAP授权分域

2026-09-09，继续4.2，按用户授权采用推荐裁决。Native ABI已规定契约固定必需槽位，但
原实现只有StartupData的16-byte ID，没有普通进程的完整声明。先写
[EntryContract设计](entry-contract-design.md)，再实现shared无分配codec，避免从
ServiceRequirements猜槽号或把C3固定root表推广成普通程序协议。

EntryContract只声明启动结构：ID、排序的slot/type/purpose/presence、Endpoint完整接口
三元组和env key allowlist。ID是稳定契约名，完整bytes仍须由manifest对象hash与Assembly
承诺；同ID冲突描述必须拒绝。推荐复用Metadata作为carrier，但必须新增明确entry到对象
引用并完成schema/self/profile迁移，禁止扫描magic、猜路径或依赖对象顺序。本轮没有接入
该引用，已有ordinary包不能因为codec存在就被视为完整契约或通过用户准入。

ProcessSelf和Namespace各恰一条且Required；stdio/cwd可不声明或Optional。ServiceClient/
ServiceProvider均为Required Endpoint，EntrySpecific允许既有已定义HandleType，真实可转移性
和权限仍由initial grant gate决定。最多32条描述但target_slot保持完整24-bit编码范围，
admission另核对真实HandleTable容量，不把声明数量或槽号当成资源预约。

所有Endpoint必须提供非零InterfaceId、exact revision和whole contract digest，非Endpoint
不携带这些字段。实际provider、rights、source authority、operation budget、deadline、
delegation和charge属于Assembly。所选NativeCodeClosure的Service use必须显式映射到初始
槽，共享同槽需相同provider/完整policy/来源授权，不能合并不同grant的权限。RuntimeCode
由宿主通过明确ABI传handle，不建立库私有HandleTable、ambient GetInterface或全局slot表。

NoEnvironment必须没有key；Keys可以是空allowlist但仍要求EnvBlock。最多64个1..64-byte
ASCII标识符，严格byte排序，无normalize/trim/case-fold。Startup核对只比较ID和环境模式，
不替ENV服务认证键内容、来源或MM seal。wire固定64-byte header、64-byte slot和长度前缀
key表，最大6272bytes，unknown/reserved/非规范长度全部拒绝；encode失败不改输出。

低消耗子代理实现codec及测试初稿，父代理复核修正切片前长度校验、encoder槽号上限和
服务槽可缺席性漏检，统一重写反例回归。每个wire mutation先断言确实改变了输入，避免
原草稿把相同key-table长度当反例；最大工件实际同时使用32槽和64个64-byte key，避免用
3槽样本声称最大容量。测试覆盖全部已定义type、用途/类型/可缺席性、完整接口、每个保留
字节、诚实重写total的所有短body、环境键和双方Startup模式；Startup header由真实wire
parser产生。已知线性或特权type的结构正例不作为实际初始授权可授予的证据。

验证：shared all-features全量321项（新增8组）、packaging全量173项通过；RV64
riscv64gc-unknown-none-elf无默认feature编译通过，OpenSpec strict、目标rustfmt、diff和
改动文档本地链接检查通过。当前没有kernel/boot/root行为变化，不重写冻结工件。
内核栈保持Thread/idle256KiB、runtime240KiB加entry16KiB、bootstrap64KiB、HS128KiB。

下一步闭合包内明确契约引用与完整self验证，然后接Assembly slot/service/source/policy
覆盖及实际InitialHandleTable/Startup/ENV消费。realm、资源、完整Assembly身份和普通用户
启动仍须联合验收；本分量不关闭4.2。

## 104. Manifest v2明确EntryContract对象引用与真实样本联合迁移

2026-09-09，继续4.2，按用户授权采用推荐裁决。§103结构codec已提交，本轮把完整描述
接入唯一ordinary self检查路径；权威格式更新为
[package manifest v2](../../../docs/interfaces/storage-formats/package-manifest-v2.0.md)。
没有新增准入入口、Metadata magic扫描或以路径命名代替对象引用的约定。

Entry的128-byte记录复用原reserved空间：u32 contract_object在offset4，offset2..4仍为零。
每个Entry必须指向同self Metadata，长度64..6272；variant的16-byte ID继续与Entry相等。
check_objects在原有逐对象读取中先核对原始长度/hash，再解析被明确引用的EntryContract
并检查ID。同对象被多个Entry引用只解析一次，callback仍对每个对象调用一次；未引用
Metadata不解析，即使其内容以EntryContract magic开头。相同ID的Entry必须引用相同
ObjectHash/byte length，允许不同路径的相同bytes，拒绝同名冲突描述。

ordinary magic/schema升级SOSPKG02/2，PackageRevision域升级v2；ObjectHash域和Native
note/Startup ABI保持现有定义。schema v1拒绝，不加fallback或自动补描述。完整self检查
已经被Native profile/provenance的同一objects slice路径消费，签名不能覆盖非法描述。
同ID冲突目前闭合到一个self，跨self联合装配检查和真正initial CAP授权仍由Assembly推进。

同步所有生成器、独立golden、Resource/State/namespace/Service测试构造器和真实样本。
普通entry样本追加z/entry.contract，但读取只认Entry中的显式object index；consumer/e为
object2，ce为object3，其余已有对象索引不动。Runtime-only库包没有Entry，不增加描述。
描述采用Required ProcessSelf slot0、Namespace slot1及NoEnvironment，与consumer的已有
无环境入口要求一致；这些声明不作为真实kernel CAP授予或应用已消费句柄的证明。

低消耗子代理完成manifest与生成器初稿，父代理统一复核与迁移全部测试。复核修正旧
golden表偏移、遗漏Metadata的完整对象slice、64-variant边界缺少第65个Metadata对象、
旧schema反例未实际改变bytes等问题。生成器新增helper和描述原始bytes均收录实际源码
archive；按实际构建记录签名，不用旧签名或只改manifest后冒充重新构建。

两组corpus各自两次fresh重建：native-content的14项self、native-closure的25项self
分别逐字相同，双方source archive/index也相同。最终目录为ignored target下各组
manifest-v2-final-1/2，提交第一份及consumer第二份独立attestation/调用/环境观测。
旧ELF对照中，仅未剥离consumer有4bytes变化，位于所有program header引用段之外；其
program headers、全部file-backed段、反汇编和section-stripped版本与旧样本完全相同。
仍保留新构建原始ELF并重算完整hash/signature，不回写旧内容。其余15个ELF原始bytes未变。

新增4组shared集成测试覆盖同ID共享/不同对象相同bytes、callback次数、坏引用/type/长度、
同ID hash/length冲突、重hash坏描述/ID漂移、缺失原始对象、拒绝旧schema及未引用Metadata
保持opaque。新增Native provenance测试证明：同ID合法槽位变化改变PackageRevision并使旧
签名失配；诚实重hash并有效重签的非法描述仍在self/profile门失败。原有真实多import/
RuntimeCode环、依赖重编号、State/namespace和完整策略组合回归保留。

验证：shared all-features全量325项、packaging全量174项通过；RV64无默认feature并启用
package-format编译通过。独立Python golden重生逐字相同；Startup QEMU指令harness全部
11项通过，包括两provider、坏输入、意外返回及harness自身反例。OpenSpec strict、目标
rustfmt、diff和改动文档本地链接检查通过。此harness不代签ScriptOS MM/StartCommit/D90。

包内完整描述绑定缺口关闭；Assembly跨self契约冲突、slot/service/source/policy覆盖、
realm/资源、实际InitialHandleTable/ENV消费及完整身份仍待联合实现，4.2保持开放。
C3冻结工件未重写，Thread/idle256KiB、runtime240KiB加entry16KiB、bootstrap64KiB、HS128KiB
继续保持，不做单帧优化。

## 105. 所选Native服务使用与EntryContract客户端槽联合检查

2026-09-09，继续4.2，按用户授权采用推荐裁决。实现见
[Native服务绑定设计](native-service-bindings-design.md)。本次将已有代码闭包、完整启动
描述和接口资源求交接在同一输入路径；没有新增policy wire、局部identity或CAP安装入口。

DependencyBindings保留通过self/profile/current provenance的原始object slice。root描述
和provider接口都从明确manifest对象索引读取，不接受第二份描述。图内所有Entry的相同
ID必须对应相同ObjectHash/length，包括未被当前action选中的入口；同ID相同bytes允许
跨包复用。这里检查的是明确提交的装配包集合，不是solver候选池，也不按内容合并节点。

NativeServiceBindings内部派生所选代码闭包，将每个Service use按原有顺序恰好映射到一个
ServiceClient槽。每个此类槽至少有一个use，独立委托Endpoint由EntrySpecific表达。
多个use共用槽必须指向同一provider节点、ProvidedInterface和executable；不同节点即使
self相同也不能合并，同节点不同variant也不能合并。代码闭包仍只加载RuntimeCode，
不载入服务provider，也不向库注入另一进程的CAP。

每个槽核对完整InterfaceId/revision/digest，再按实际接口全部operation检查候选规则与
资源上限。保留candidates、limits和effective，避免仅保存求交结果丢失部署选择。输入
数量先与已验证的槽、use和operation数量核对，再复制有限结果；失败不改变调用方输入。
一个共享槽只有一份规则，没有跨use权限union；完整Assembly仍须核对唯一来源grant及其
共享权限。本检查不认证grantor、rights、deadline、delegation或charge，也不满足Core、
ServiceProvider、EntrySpecific槽，不能作为PolicySetSeal或initial CAP已安装的证据。

回归使用真实ELF加显式测试note/metadata重建、有效测试签名的图，覆盖六种节点重编号、
共享RuntimeCode成员的服务使用、不同provider节点/variant的共享拒绝与分槽接受、缺失/
多余/错序use和policy、未声明/未使用槽、完整接口不匹配及资源不足。跨self冲突反例先
通过各自self/profile/provenance，再确认在联合图拒绝；未选Entry也检查，同名相同描述
和不同名不同描述保持合法。getter测试证明描述借用原始bytes。测试构造的Service声明
不作为这些ELF实际实现IPC或真实kernel运行的证明。

验证：packaging全量180项通过，OpenSpec strict、目标rustfmt、diff及改动文档本地链接
检查通过。本轮仅修改packaging host检查及设计记录，不重跑无变化的C3镜像或改写冻结
工件。Thread/idle256KiB、runtime240KiB加entry16KiB、bootstrap64KiB、HS128KiB继续保持。

下一步接完整initial grant选择、realm与资源授权，再闭合Assembly/Action/LoadPlan身份和
实际InitialHandleTable/Startup/ENV消费。4.2及C4/C5联合验收保持开放。

## 106. Provider接收槽选择与ordinary初始CAP来源边界

2026-09-09，继续4.2。先复核现有普通StartStageHandles/StartCommit、GrantCeiling和
BootRoot typed producer，再按用户授权采用推荐裁决。来源分工见
[初始CAP来源设计](initial-capability-source-design.md)，provider选择接在原
[Native服务绑定检查](native-service-bindings-design.md)中，没有新建resolver或policy格式。

§105只固定provider节点/ProvidedInterface/variant；同一个entry可以声明多个同接口
ServiceProvider槽，因此还不能确定具体Endpoint位置。现在ServiceSlotPolicy必须显式
给出provider_slot，从该ProvidedInterface.entry指向的原始EntryContract按target_slot
核对ServiceProvider用途和完整interface三元组。拒绝缺失槽、core/client/EntrySpecific
用途和接口不匹配，不扫描其它Entry，不以record ordinal替代稀疏target_slot。

解析结果保留provider接收槽。同provider、相同接口但不同接收槽是不同Endpoint位置；
两个client可以显式选择同一个位置，也可以分别选择不同位置。此差异不改变包self或
宿主代码闭包，但必须进入后续完整授权/身份。接收权不蕴含调用权，不能从receive-only
capability Delegate出Invoke；有权activation仍须分别签发与同一Endpoint绑定的引用。

审计确认普通handle表事务已支持逐槽Move/Delegate、source escrow、失败原样回滚和
提交前grant重验，不必另建事务。尚缺的运行producer单独记录：StartPrepare返回的
ProcessHandle由install_kernel_handle安装，rights/budget均为零，不是可扩权的ProcessSelf
来源；现有prepare_boot_process_self_handle只适用BootRoot。Namespace当前也只有
packaging静态描述，没有可拿摘要充当的真实VFS对象。普通self/VFS producer、完整来源
grant、provider总体规则及realm/资源仍要联合推进，不混用BootRoot专用staging。

来源设计同时分开持久CapabilityPolicy和本次Launch参数：调用者stdio/cwd/EntrySpecific
raw handle不进入持久Assembly identity，但每次实际转交必须认证并逐槽受限；Optional
允许明确缺席，Required不能缺失。ProcessSelf取目标自身草稿，Namespace取该目标完整
namespace，服务来源取已选provider位置；来源grant稳定名字不是当前capability。
不复制父表、不接纳Borrow、不用任意grant digest或authorized布尔值代签来源。

低消耗子代理完成测试迁移与初稿，父代理修正不存在的Core枚举、双Entry同ID不同描述
在self门先失败的问题及追加对象排序。最终双入口fixture分别使用独立ID、Metadata引用
和匹配的真实ELF ABI note，诚实重hash/重签；选entry0缺槽会拒绝，改选entry1及其variant
则接受，证明检查没有借用别的Entry。其余反例覆盖用途、完整接口、稀疏槽和未知槽；
同self的不同接收槽选择保留、共享同槽合法、六种节点重编号保持。它们仍是声明式
host样本，不作为ELF实际IPC或ScriptOS启动运行证据。

验证：packaging全量183项通过；OpenSpec strict、目标rustfmt、diff与改动文档本地链接
检查通过。独立只读复核未发现阻碍正确性的问题。C3冻结工件与256KiB Thread/idle、
240KiB runtime加16KiB入口、64KiB bootstrap、128KiB HS预算保持。4.2及C4/C5仍未关闭。

## 107. 全部初始槽的来源选择与namespace联合检查

2026-09-09，继续4.2，按用户授权实现[初始CAP来源设计](initial-capability-source-design.md)
中的静态组合。InitialCapabilityBindings内部从同一checked依赖图生成NativeServiceBindings，
再核对完整EntryContract槽表、目标Deployment和NamespaceBindings；没有第二份描述输入、
任意authorized布尔值、局部授权摘要或InitialHandleVector。

每个槽恰有一条按target_slot排序的选择；Required不能禁用，Optional可以明确禁用。
启用项保留Source和完整GrantLimits（rights、interface-scoped operation budget、有限
max_lease_ticks、CAP转交深度）。ProcessSelf/Namespace只接受目标自身来源；ServiceClient
接已有provider接收槽选择及明确GrantRef；ServiceProvider必须选择属于当前entry的
ProvidedInterface，并核对完整接口。stdio/cwd/EntrySpecific可以取本次Caller转交或
NamedGrant。NamedGrant保留来源workspace/deployment/grant及对象稳定名字、type和完整
接口；这些只是当前权威的解析输入，不是live handle或来源有效的证明。

GrantRef命名来源域中的不可变授权记录，改变内容需要新名字；当前撤销、过期和membership
不进入workspace snapshot，也不因rollback复活。Caller是该目标槽的本次Launch参数，
不把实际RawHandle写入持久装配。普通转交只允许Move/Delegate；StartPermit只允许本次
Caller Move，不能作为持久NamedGrant；BootMemoryHandoff、MemoryControl和AuditStream
拒绝普通转交。其它对象的当前可转移性和专有rights仍由真实producer核对。

ProcessSelf只允许已有SnapshotControlBuffer right、非零budget和depth0，不带BootContext
观察权。ServiceClient只允许Invoke/Send并覆盖effective operation的mode，标量budget须
容纳每个operation_units；provider必须Receive且只允许Receive/WaitReceive。零rights/budget
仍可表达其它typed观察引用，没有为所有对象发明统一非零权限规则。

普通Deployment明确workspace、非零User和部署键；Namespace须同域并显式带该User，即使
没有User-private state。user=None仍允许独立静态描述，但不能在本普通启动组合里当作
已绑定subject。namespace来源复核重新计算当前图的/app与/deps并逐字段比较，不能用
consumer self相同掩盖不同依赖。结果保留namespace完整/相关投影、全部槽选择及服务输出，
没有新增持久wire或cache入口；隔离/资源、来源授权、provider总体规则和ENV仍须联合编码。

独立复核曾建议把namespace绑定到整幅图，以及把CAP转交深度限制到RPC policy深度；父
代理按实际数据流核对后未采用，复核代理也已撤回。namespace不引用Service边、未选
variant或无关子图；只要相关内容和部署相等就应允许复用。GrantLimits的depth由security
跨表派生规则解释，InvocationPolicy的maximum_delegation_depth进入CallContext并限制
RPC CallChain，两者不能直接比较。新增正例分别固定这两条边界。

低消耗子代理完成4组测试初稿，父代理补4组来源/provider/权限/转交反例和2组真实namespace
联合回归，并修正fixture扩展误改变旧替换语义的问题。完整测试覆盖缺项/多项/重排、
Required/Optional、用途错配、完整named对象及非法来源、同entry provider正反、两侧rights、
operation units不足、Borrow/DelegateExact/Boot专有类型拒绝、StartPermit单次Move、
不同deps拒绝及六种节点重编号。同namespace内容更换服务节点合法且保留新的service选择，
CAP可转交depth3与RPC depth0也明确共存。样本仍是完整self/profile/签名通过后的静态
声明检查，不代签真实IPC、VFS、StartCommit或来源授权。

验证：packaging全量193项通过；OpenSpec strict、目标rustfmt、diff及改动文档本地链接
检查通过。子代理cargo fmt引入的无关shared模块排序已恢复，未改kernel/shared行为或C3
冻结工件。栈预算继续沿用256KiB Thread/idle、240KiB runtime加16KiB入口、64KiB bootstrap、
128KiB HS，不围绕单帧优化。4.2以及普通用户激活/持久Audit的C4/C5联合门保持开放。

## 108. 同一provider接收槽的完整共享策略

2026-09-09，继续4.2。核对IPC正文和InvocationArena计费路径后确认：计费域取provider
workspace/package instance/policy ID，owner取sealed origin；同一active域内出现不同
累计上限会被视为immutable registry矛盾而拒绝。原静态resolve_resources逐operation
独立收窄，可能输出这样的不一致集合。本轮按用户授权采用推荐方案，先在原规则集合
中统一逐origin上限，再接入跨部署的provider/client组合，不新增运行账本或计费名字。

`resolve_resources`对完整operation集合求共同outstanding和四维累计quota，逐维取全部
candidate/limit最小值；每项必需reservation必须放得进去。新增纯函数
`intersect_provider_policy`，只接受同一完整contract的全部canonical dispatch keys。
provider与client的operation_units、reservation和bulk terminal语义须完全相等；区间取
交，附件数量/类型相同，transfer modes和rights按位交，附件budget/派生深度、调用时长
和RPC深度取min，再统一全集合累计quota。失败时output整体不变，成功不改尾部；无
alloc依赖、不扩304-byte规则格式，不把更低reservation当成可协商的实际成本。

host的NativeCapabilityBindings在同一checked图内构造全部InitialCapabilityBindings，
再把client槽连接到唯一provider部署/entry/variant/接收槽。沿用现有host窗口规模，至多
64个显式Native部署，允许空窗口；这不是系统总容量。相同(root,entry,executable)不能
重复，独立实例须在原图选择不同节点；(workspace,deployment key)也必须唯一，不能用
另一个User制造同名GrantRef来源。RuntimeCode成员不因参与调用而成为独立部署。

全部ServiceProvider槽恰有一份按部署序号/target_slot排列的显式provider候选和限制，
无client的槽也不能省略。provider先产生自身完整规则，再与所有client局部effective
求交；任何不相容都拒绝整个结果，不从第一个client猜provider规则。一个client槽被
多个RuntimeCode use共用时只连接一次。不同接收槽保留不同位置，不因规则bytes相同
合并；服务环允许静态连接，不要求拓扑启动顺序。已保留的client effective只作局部
输入，未来安装必须消费唯一provider最终集合，不能分别安装成第二个计费域。

共同quota约束每个sealed origin，包含间接委托来源。静态client数量不等于origin数量，
不能乘一个额度来冒充provider总量；所有origin合计资源仍由workspace/provider资源门
独立处理。过窄client会收窄共享端点；需要独立policy的接收位置必须在原契约中显式
表达，不由checker拆出新Endpoint。原始provider候选/limits、最终规则、client槽引用和
全部初始输入均保留，继续供后续完整身份使用，没有局部hash或可伪造的runtime ID。

低消耗子代理完成shared合成及测试初稿，父代理复核实际charge域、补真实rights按位交/
descriptor空交和零写断言，移除重复dispatch-key检查，并完成host组合与8组联合测试。
覆盖provider全槽覆盖、未引用槽资源失败、缺失/错误entry/variant、来源域歧义、局部合法
成本漂移、同槽共享与不同槽保留、六种部署行重排，以及带RuntimeCode重复use的provider
自环在六种graph节点重编号下相等。全部fixture先通过完整self/profile/签名；这些是
静态声明证据，不声称实际ELF执行IPC、VFS对象或StartCommit已经消费这些选择。

验证：shared全量333项、packaging全量201项，共534项通过；RV64 package-format无标准库
编译、OpenSpec strict、目标rustfmt、diff及改动文档本地链接检查通过。普通registry
producer后续仍须消费这一份最终集合并与当前publication/来源授权联合绑定；本轮没有
改变通用registry安装入口或kernel ledger。realm/所有origin总资源、来源认证、ENV、
完整Assembly wire/identity、ordinary实际producer与staging均继续开放，4.2不关闭。
C3冻结工件和256KiB Thread/idle、240KiB runtime加16KiB入口、64KiB bootstrap、128KiB HS
预算保持，不重新围绕单帧拆分实现。

## 109. 环境持久规则与本次EnvView分离

2026-09-09，继续4.2，按用户授权采用推荐方案。D116要求spawner交付exact EnvView，
Environment Service生成不可变EnvBlock，MM/Startup seal绑定本次revision/digest/mapping；
base/session更新只影响新Launch。现有EntryContract已声明NoEnvironment或key allowlist，
但Native组合尚未保留部署自己的key/容量限制。本轮补这一输入，不提前构建ENV服务。

`shared::environment_policy::EnvironmentPolicy`只保存NoEnvironment，或CallerView的
canonical visible_keys上限与maximum_block_bytes。模式必须与实际EntryContract相等；
key须是契约的严格有序、不重复子集，最多64项；通过对parsed contract的成员检查复用
原ASCII/长度规则，没有复制key grammar。EnvBlock容量沿Startup ABI为1..=256KiB。
allowlist不是必填值列表：可以选择空子集，但它仍要求ENV服务生成合法空EnvBlock，
不能退回NoEnvironment。容量限制不是memory commitment，也不证明已经构造出映射。

NativeCapabilityBindings逐实例在原InitialCapabilityBindings检查后，从该实例实际
EntryContract校验这份规则；输入必须显式提供，没有默认继承。输出NativeInstanceBindings
把初始选择和环境规则保存在一起，输入序号仍只是内部引用。环境规则改变不改self、
代码闭包、namespace或provider policy，完整Assembly/相关实例身份后续须保留这份差异。
没有增加持久ENV wire、局部digest、第二份InitialHandlePlan或运行handle种类。

不采用子代理初次建议的EnvViewSelection（workspace generation、env revision和view
digest）作为持久Assembly输入。这些是本次Launch的参数/事实；旧Action固定原key/容量
规则，仍可接收下一次Launch显式传来的新view。相同Launch的Resolve重试保持原exact
view/revision，不重读新base或自动续期。来源服务当前有效性、revocation与MM seal仍须
由真实权限链验证；没有从静态规则、裸revision或普通字符串生成权威的入口。

父代理完成shared纯检查和Native组合，低消耗子代理完成测试初稿及独立来源复核。测试
初稿曾把Keys契约的空子集误判为错误，父代理按上述语义纠正并补两种空模式及大小写
不同key同时存在的正例。4组shared测试覆盖完整/稀疏/空子集、模式、排序/重复、非法/
未知key、64项及容量边界；3组新集成测试使用重编码并完整self/profile/签名通过的描述，
覆盖同图实际EntryContract、后项失败拒绝整组、规则收窄保留及实例重排后的对应关系。
这些仍是静态声明证据，不声称样本实际执行了getenv或消费ENV映射。

本轮资源审计的后续项单列：LaunchAuthorityScope.resource_budget只计全部outstanding
draft的staged handle数，draft_budget只计未finalize launch；不能用它们代填CPU/resident/
I/O总资源。InvocationBudgetProfile则是调用reservation与逐origin累计限制，不是周期
速率；HiveBase物理capacity也不是部署授权。下一资源设计必须分别固定量纲/周期、
commitment与ceiling、稳定计费归属及真实owner的准入/回收；不能对这些数字统一取min，
也不能因输入改名或新Assembly而重置旧运行资源。此缺口不混入ENV改动。

验证：shared全量337项、packaging全量204项，共541项通过；RV64 package-format无标准库
编译、OpenSpec strict、目标rustfmt、diff与改动文档本地链接检查通过。独立复核确认
contract来自本实例checked graph，模式/容量/key及重排检查有效。ENV-1内容codec、服务
签发/撤销/MM seal、realm/总资源、来源认证、完整Assembly identity和普通运行producer
继续开放；4.2没有关闭。C3冻结工件与既有256KiB/240KiB+16KiB/64KiB/128KiB栈预算保持。


## 110. 资源上限的量纲和 Native 层次检查

2026-09-09，继续 4.2，按用户授权采用推荐方案。现有 LaunchAuthority 计 outstanding
launch/staged handles，Invocation 计调用 reservation；两者都不能代填 ordinary 的
CPU/I/O 速率或进程总资源。因此本轮先补持久输入及层次检查，运行账本单列后续处理。
完整字段与运行约束见[资源策略设计](resource-policy-design.md)。

`ResourceLimits` 用非零 `period_ns` 与 `cpu_time_ns` 表达每周期 CPU 执行时间，允许多核
累计超过一个周期；`io_bytes` 计实际设备提交的数据量。其余字段分别限制同时占用的
virtual/Preserve/resident 页、队列项、Process、Thread、handle 表项和全部接收位置的
非 terminal Invocation 数。页单位为 4KiB，三类内存上限互不推导；零 I/O/存量额度可以
表达禁止，但已选 Native 必须容得下首 Process、Thread、非空初始栈和启用 initial 槽。
页数下界目前只证明非零，真实 layout/activation 仍须计算完整映射和元数据成本。
provider 至少有一个 inbound 名额；handle 计启用表项，不能按最大 raw slot 加一收费。

`NativeResourceBindings` 借用原 `NativeCapabilityBindings`，按其实际 deployment 恰好
覆盖 workspace、(workspace,user) 和实例。两张父级表严格按数值键排序，实例行沿用原
Native 顺序；全部字段保留，不生成摘要或新授权。每层同周期、逐维不增；不同 workspace
可选择不同周期。不能用平均速率比较不同周期，因为 burst 边界不同。

父级是所有 child 共用的 ceiling，所以 child 上限之和可以超过它；真实请求仍须联合
检查父子剩余额度。这个 overlap 不授权 Preserve commitment overcommit：具体承诺
成功必须已经取得 MM 的可靠容量担保。多进程、接收槽、新 Assembly 或部署改名不会
复制 workspace/user 额度，静态 ID 也不证明 membership 或 source grant 当前有效。

CPU 窗口沿 BootMonotonic 推进，只累计可归因 Running 区间；可信 timebase 换算纳秒，
不能硬编码 QEMU 频率或反复舍入微小分段制造免费执行。I/O 实际提交后失败/Cancel 不退
消费；queue 和所有存量只按原事务回收，窗口变化不会释放它们。Invocation 规则仍是
请求 reservation，不与不同时间范围的全局字段直接取 min。实际调用执行归因、跨
logical ChargeOwner 与 provider hosting 的联合扣账、usage receipt、D90 回收，以及
active owner 跨版本修改周期/额度的转换事务，都还没有由本 checker 实现。

本轮不扩展 kernel/runtime 或冻结 C3 工件。沿用用户确认的 256KiB Thread/idle、
240KiB runtime 加 16KiB 入口余量、64KiB bootstrap 和 128KiB HS 栈预算，不因新增
资源字段重新拆单帧。realm、来源认证、完整 Assembly/相关实例身份、ordinary producer
和实际激活仍待闭合，4.2 保持开放。


验证：新增 7 项 shared 量纲/逐维/整数边界测试及 6 项完整 Native fixture 集成测试。
子代理完成测试初稿，父代理纠正其把周期逐层减小的正例，复核同周期约束、同 user ID
跨 workspace 的父级区分、同 workspace 不同 user 的独立上限，以及 slot9 只占第4个
启用 handle 的边界。样本先通过真实 ELF/self/profile/provenance 静态检查；没有以
这些测试声称实际 CPU/I/O 消费已接线。
shared 全量 344 项、packaging 全量 210 项，共 554 项通过；RV64 package-format 无标准库
编译、OpenSpec strict、目标 rustfmt、diff 和新增文档本地链接检查通过。


## 111. workspace 隔离选择与 Native 部署域

2026-09-09，继续 4.2，按用户授权采用推荐方案。正文已经把 VM/轻量沙盒定义为
workspace 属性，每个 Process 独立地址空间，RuntimeCode 共享宿主身份/CAP/safe/故障域。
当前资源组合缺的就是 workspace 隔离选择，不需要再给库定义一套 realm ID。
详细设计见[Native 部署域](native-realm-design.md)。

把原 `NativeResourceBindings` 直接改名为 `NativeDeploymentBindings`，模块改为
`native_deployment_bindings`；原 workspace 行改名 `WorkspacePolicy`，显式加入
`WorkspaceIsolation::{VirtualMachine,TrustedSandbox}`。没有额外 wrapper、兼容别名、
默认值或数值优先级。workspace 行仍恰覆盖且唯一，User/instance 不重复隔离字段；父子
资源检查不变。默认 VM 是选择策略，host 输入仍须明确填写，失败不会降级为轻量模式。

realm 的其它事实沿已有输入取得：稳定 workspace/user/deployment 来自原 initial 选择，
Native 格式/target/ISA/ABI/loader 来自同图已检查 self 与实际所选 executable；不加入
第二份可漂移的 class/profile 声明。RuntimeCode 使用宿主执行域，同包另有 provider
不会把其身份/权限/状态注入宿主。只读代码页可共享内容，但独立 Process 的地址空间、
权限和可写状态不会因此合并。

轻量模式必须通过 trusted/internal 的真实审批，VM 必须匹配 HiveBase 认证的执行容器
和硬件条件。隔离实现改变需要授权的容器重建与旧 D90 回收，不能仅更新 Assembly 就
原地改变仍运行的地址空间。`WorkspaceGeneration` 只属于 activation/Launch 的事实；
子代理审计曾建议把它补进完整 Assembly，本轮明确不采纳，避免跨重启污染持久身份。

跨 workspace provider 边按 IPC §2.16.11 必须经可信 gateway，VM/轻量两种模式都不
提供豁免。即使同 User 或共用物理 kernel，也不转发原 slot/PID/VA/ReplyHandle。当前
结果保留 exact 双方部署/服务关联与隔离选择；gateway/boundary policy、来源授权、
异步 transport/channel、真实资源联合结算仍是待闭合项，不造默认 gateway ID 或授予
跨域访问。这些工作与完整 wire/identity、ordinary admission 一起继续推进，4.2 保持开放。


验证：低消耗子代理完成独立正文复核与 1 项集成测试，父代理复核隔离字段保留和不可变
capabilities 借用关系。VM/TrustedSandbox 的独立选择、同 workspace 冲突行拒绝、多
workspace 同 User 的混合模式与原资源层次共同通过；原代码/服务绑定未复制或重选。
packaging 全量 211 项、目标 rustfmt、OpenSpec strict、diff 和新增文档本地链接检查通过。
本轮只改 host 装配输入和文档，没有修改 shared/kernel/HiveBase 机制或 C3 冻结工件，
不声称测试证明了实际 VM/轻量执行或跨域 IPC。栈继续采用原 256KiB Thread/idle 预算。


## 112. Action 名称引用同一 Native 部署

2026-09-09，继续 4.2，按用户授权采用推荐方案。Native 部署已固定 entry/executable、
workspace/User、初始 CAP、ENV 和资源；Action 不再保存第二份选型。新增
`NativeAction { name, instance }`，只引用同一组合内的已检查部署，直接并入
`NativeDeploymentBindings::check`，旧调用明确传空表，不再套一层绑定对象。
设计见[Native Action 声明](native-action-design.md)。

名称域选 `(目标 workspace,目标 User,name)`，允许不同用户的同名命令，也允许同一
目标有多个别名。同域名称唯一，表按完整三元键严格排序，instance 输入序号不决定
顺序。名称复用现有 ActionView 的 1..=64 UTF-8 bytes 单组件规则；不复制 grammar，
不做大小写/Unicode 自动归一化。越界引用、非法名称、乱序/重复及超过 256 项 host
窗口均拒绝。这个上限不是 runtime quota，也不是 Named 可见性集合的 64 项上限。
部署可以不公开 Action，空 Native 组合只能有空表；别名不创建 Process 或资源份额。

普通 `/bin` 以 namespace 已绑定的 workspace/User 看自己的名称域，再过滤 Named/
AllAuthorized 和当前授权；不扫描其它 User 的同名项。Named 中的名字可以暂时没有
目标，后续 lookup 仍沿当前 AssemblyHead，这一点沿用原 namespace 设计。Action 表
不能改变 namespace 已绑定的 subject，存在一个声明也不意味着调用者已经获准启动。
真实签发/转交、WorkspaceAdmission、scoped LaunchAuthority 及 StartCommit 保持原链路，
不会从名称、裸 UserId 或包签名创建跨用户启动权。

Action 原始目标与声明得到保留，完整 Assembly 将承诺名称/目标，相关实例投影则
不能把整张 Action 表作为输入；新别名不使无关代码实例失效。旧 ActionHandle 的 pin、
新 lookup 的线性化和真实启动尚未实现，不用当前 host 表代签。argv、实际 EnvView、
caller RawHandle、deadline/generation 与已用资源仍是每次 Launch 的输入/事实。
长期直接 RPC 继续按 D71 原后置窗口，NativeAction 不定义永久封闭的 Action 目标全集。

当前仍缺完整 canonical wire/identity、ActionHandle producer 与当前来源授权、gateway
和普通执行联合验收，4.2 保持开放。没有修改 kernel/HiveBase/BootServiceSet 或栈预算。


独立复核补充：`ActionView.assembler_deployment` 必须与真实 assembler binding、当前
Action 表解析域及 head 联合认证。当前 namespace 只校验其名字格式，不能据此认为
该来源有权发布 Action；这项继续保留在完整装配/lookup 门。


验证：低消耗子代理完成调用迁移与两项测试初稿，父代理补充同域不同目标重名拒绝、
跨 workspace/跨 User 同名正例、真实部署/provider 引用重排后的目标与资源保持，以及
UTF-8 64-byte 与 256 项容量边界。原 self/profile/provenance fixture 全部继续通过，
这些是静态声明/引用证据，不是运行 lookup 或启动证据。packaging 全量 213 项、
OpenSpec strict、目标 rustfmt、diff 与新增文档本地链接检查通过。


## 113. 保留跨 Native 部署的依赖共享关系

2026-09-09，继续 4.2。准备完整身份编码时发现现有结果只保留各 Native code closure
和初始服务选择，缺少原包级多根依赖拓扑。两个本地 rooted projection 一样，不能
证明“两个consumer共用一个provider”和“各有相同self的独立provider”相同。本轮按
用户授权采用推荐方案，补这一实际数据缺口，不新增局部身份或运行registry。

新增 `DependencyForest`：有序root引用、原节点/边正文，以及只在当前组合使用的
node ordinal 映射。root先全部播种，之后按原Content/Service固定边序做BFS，保留
环、共享、重复root和optional absence；原node数字不进入编码。root最多64项，
正文最多149,892 bytes，空roots合法，越界/超长拒绝。单根projection/digest v1
继续使用原字节，两条路径共用同一正文encoder，并直接写同一输出Vec。

`NativeCapabilityBindings`在全部选择检查成功后，从同一图按
`(workspace,deployment key)`排序根并保留forest，另提供declaration_order给完整外层
重编号。没有复制原始包对象、trust roster或运行授权，也不从其它图拼接这份结果。
包级未执行variant的显式选择得以保留，但加载仍只消费NativeCodeClosure；forest节点
不等于独立Process。完全不可达的host输入不进入此闭包，仍接受原完整内容/签名检查。
其它格式或独立待保留节点后续须有显式声明锚点，不能靠数组位置补进Native身份。

完整Assembly还需联合realm/namespace/state、全部CAP/provider/ENV/资源和Action正文，
并用相同重编号映射关联边。本forest不能单独成为完整identity或cache key，相关实例
也不能直接hash全局forest，避免不相关部署导致过度失效。详细编码与边界已补入
[assembly身份设计](assembly-identity-design.md)。4.2及实际来源授权/运行门保持开放。


验证：低消耗子代理完成遍历/encoder复用及三项测试初稿；父代理补独立全字节预期、
同root数量且每个单根投影相同的共享/独立节点反例、64根上界，以及Native声明顺序、
六种实例重排和带真实RuntimeCode/provider自环的六种图节点重编号。原完整self/profile/
provenance检查保持，packaging全量216项、OpenSpec strict、目标rustfmt、diff与新增
文档本地链接检查通过。本轮不改shared/kernel/HiveBase或C3工件，不新增单帧优化。

## 114. 联合编码当前 checked Native 选择

2026-09-09，继续 4.2。§113 已保留跨根拓扑，本轮将同一份 checked Native 部署结果
联合编码为 `SOSNSEL1`。按用户授权采用推荐方案，先闭合现有静态输入，不新增局部
hash、运行 registry 或从磁盘数字恢复权限的入口。

`NativeDeploymentBindings::selection_projection()` 依次保留 dependency forest、workspace
隔离/资源、User 资源、Native 部署及资源、实际 code closure、完整 namespace（含 state）、
ENV 规则、全部初始 grant choice、ServiceUse/client policy、provider policy/client 引用及
Action 表。代码成员另编码到 forest 的映射，避免本地 closure 相同掩盖跨根共享差异。
实例按 `(workspace,deployment key)` 排列，provider/client/Action 引用全部重编号；原输入
ordinal 不进入 bytes。完整 namespace 保留显示选择，不能换成 related namespace 分量。

外层列表统一 `u32` count，blob/string 为 `u64` 字节长度加原 bytes；已有嵌入格式不变。
ServiceUse 数量可能超过单个包的 64 项，不能因为实例和包表上限为64就把全部 count
缩成 `u16`。节点/实例引用仍用已检查容量内的 `u16`，NamedGrant 对象类型使用 ABI 的
原生 `u16`。已检查引用若意外缺失，暴露内部不变量错误，不写占位 ordinal。

provider 和 client 均保留 candidate、原始 OperationResourceLimits 和 effective。最终
交集相同不意味着原始选择相同；例如另一个 client 已把调用上限压到25，此时 provider
自身上限35改为36仍是装配变化。11维资源、grant 来源/限制、ENV key/容量和 Action
目标也分别进入编码。没有实际 ENV 内容、当前资源使用量、绝对 deadline、运行代际或
provenance/trust roster。精确字段顺序见 [assembly 身份设计](assembly-identity-design.md)。

此输出是当前 checked Native 选择的静态 preimage，仍不是完整 Assembly wire/identity。
外部 parser、相关实例的有环引用投影与 reconciliation、其它格式/独立声明锚点和完整
binding-sensitive identity corpus 继续处理；来源认证、跨 workspace gateway、实际
PolicySet/资源门及 launch 保持各自运行验收。不能直接 hash 全局表作为相关实例身份，
也不能借本轮越过 4.2/4.4 去构造 C4 新根。内核栈沿用已批准容量，不新增单帧优化。

验证：低消耗子代理实现私有encoder、复核字段并补NamedGrant/Caller固定字节测试；
父代理复核并修正原生类型宽度和引用不变量，补空投影40-byte预期、六种Native输入
重排、真实RuntimeCode/provider自环的六种图重编号、多workspace/User Action引用、
资源各层全部字段、ENV key/容量、grant来源与limits、optional absence/NamedGrant、
namespace变化及最终交集相同的provider/client原始规则反例。packaging全量222项通过，
日志为`target/native-selection-tests.log`；OpenSpec strict、目标rustfmt、diff和新增
文档本地链接检查通过。shared/kernel/HiveBase和C3工件未变。

## 115. 相关 Native 选择沿正向服务边展开

2026-09-09，继续4.2。上一轮已提交完整当前选择的SOSNSEL1，本轮按用户授权采用
推荐边界，实现 `related_projection(instance)` 的SOSNREL1。只添加相关静态preimage，
不把全局Assembly表hash成每个实例身份，不扩展运行registry或新授权实体。

Native实例从指定根按client target slot递增做BFS，沿同一checked组合的实际provider
关系展开，保留环和共享引用。Provider的全部自身candidate/原始limits/final effective
进入相关输入；其反向clients集合和整张Action表不进入。其它client的grant/ENV变化
不自动影响当前实例；改变共同provider的final时则影响所有沿正向关系依赖它的实例。
新增/删除不改变final的client也不强迫原服务集重建。低消耗复核代理独立核对现有
相关裁剪和共享对应要求后，确认该边界无具体冲突；完整装配仍保留反向client集合。

包级选择与Native执行关系分开：以可达Native根的BFS顺序从原checked包图重建forest，
保留它们的全部resolved Content/Service bindings。D92包实例语义要求exact选择改变
产生不同PackageInstance，不能因为当前variant没用某一位就忽略该选择；包图中某节点
可达也不使对应Native部署的realm/grant自动进入闭包。加载成员仍由code closure决定。

只编码可达Native所引用workspace/User的父资源/隔离策略，省掉自身deployment声明key，
namespace采用已有related版本；显式GrantRef等字段中的来源key仍保留。GrantRef是
外部授权记录名字，不按同名Native声明推断图边。client slot明确编码provider的BFS
ordinal，provider表使用同一重编号；没有递归hash或按相同bytes合并节点。

原checked graph由NativeCapabilityBindings只读借用，按需重锚定，不复制原始对象或
预存64份候选森林。SOSNSEL1原字段和字节保持；两种输出复用主体encoder。完整格式
差别及边界见 [assembly身份设计](assembly-identity-design.md)。根越界返回Reference，
checked内部关系缺失则暴露不变量错误，不输出占位引用。

相关投影相等仍不能代替全局reconciliation：两个根分别相等不证明共享provider对应
相同，旧进程/endpoint/lease仍须核对真实关联。完整外层parser/hash、跨根对应算法和
合法双provider的完整身份链验收继续推进，4.2保持开放。内核栈沿用现有批准容量。

验证：低消耗代理实现共享encoder路径和双Native互调夹具，父代理复核并简化重复
集合/查找，使用不同self/EntryContract的A/B验证根身份及六种包重编号与交替Native
顺序；原RuntimeCode/provider自环和六种实例排列也接入相关bytes核对。新反例覆盖
其它client仅改grant、改变共享final、增删不改变final的client、声明key/Action表、
不相关User父资源，以及空表/越界根。packaging全量225项通过，日志为
`target/native-related-tests.log`；OpenSpec strict、目标rustfmt、diff与新增本地链接
检查通过。shared/kernel/HiveBase及C3工件未改。

## 116. 先证明共享对应，再保留静态匹配

2026-09-09，继续4.2。§115的单根投影分别相等，仍不能证明两幅图保持相同跨根共享。
本轮按用户授权采用推荐方案，为两份checked Native组合实现静态correspondence，
不将局部bytes相等直接当作运行实例复用许可。

候选先按相同 `(workspace,deployment key)` 对齐，并比较完整SOSNREL1；改名不隐式
授权rename，也不按相同self从其它声明搜索替身。保留每候选Native BFS与相关forest
原节点的一一见证。Native关系必须符合同一候选映射，所有被依赖Native也必须合格；
收敛后冻结合格集合，再检查全局包节点双射。旧共享→新拆分、新独立→新合并都会
排除参与冲突的两根；最后再向依赖它们的consumer传播失效。

只在当时合格根间比较共享，不让新增/删除或自身选择已变化的根反过来淘汰独立组。
冲突检查必须基于同一快照，不能遍历到A-B时删A，随后遗漏A-C。也不尝试选择某个
最大保留子集：实际共享关系变化的一组显式重建，未受影响的C必须保留；不能整幅图
一处不一致就全量重建。低消耗复核代理独立核对后确认与现有裁剪/共享要求一致。

`NativeDeploymentBindings::correspondence(previous)`返回按current声明键顺序排列的
`NativeInstanceMatch { previous, current }`。二者是原输入局部ordinal，非持久或运行
身份。空组合和无匹配返回空表。内部复用相关遍历/encoder，临时保留有界见证数组，
不生成新hash、持久格式、通用图框架或registry。详细流程见
[assembly身份设计](assembly-identity-design.md)。

这些pair只证明当前静态选择及共享对应，运行reconciliation还须验证真实本代对象、
来源/trust/realm授权、grant和lease/D90回收，保持旧Action pin和既有资源使用事实。
不能据此热替换旧进程namespace或重置账本。完整外层wire/identity链与实际activation
仍继续推进，4.2保持开放；本轮不碰内核栈和C3工件。

验证：低消耗代理实现检查器和强共享反例，父代理复核阶段边界并修正前后必须使用
不同重编号的corpus。真实self/profile/provenance的Runtime包节点分别供A/B共享或
拆分，C独立；每个单根投影前后相等，但拆分/合并仅留下C。覆盖3种current包排列与
6种Native排列，previous保持固定顺序；不变拓扑保留全部。另验证双向服务环保持
对应、provider声明改名使依赖失配、无关grant/Action/新增删除client保持匹配、共享
final变化传播，以及A-B/A-C冲突不能因遍历顺序遗漏。packaging全量228项通过，日志
`target/native-correspondence-tests.log`；OpenSpec strict、目标rustfmt、diff与新增
文档本地链接检查通过。shared/kernel/HiveBase及C3工件未变。

## 117. workspace 的 assembler 来源与联合检查窗口分开

2026-09-09，继续4.2，按用户授权采用推荐设计。核对现有workspace lifecycle、authority
及Action设计后，明确多workspace Native组合只是host联合检查窗口。它可以同时核对
provider、资源和共享对应，但不是多个workspace共用一份持久Assembly；各workspace
仍独立拥有AssemblyHead、namespace/action view和snapshot。普通inspect不得因此暴露
其它workspace的完整声明。当前SOSNSEL1/SOSNREL1是开发中preimage，没有冻结外部协议。

generation、prevHead、CAS、OperationId和当前admission/trust属于提交/激活事务，不放进
不可变选择identity。跨workspace服务的完整外层格式仍需显式external binding，描述
目标域、来源和gateway/boundary约束；不能用live handle、原输入ordinal或互相递归引用
AssemblyHash代填。本轮不添加多Head原子事务，也不删除已有跨workspace联合检查能力。

本轮最小实现是给WorkspacePolicy补必填assembler_deployment，沿用已有稳定键格式。
每个Native namespace的ActionView必须与所属workspace的来源声明相同。它可以引用
本检查窗口之外的assembler来源，不按同名Native推断真实进程或权限。匹配检查只证明
静态选择一致，当前来源认证、Head归属及实际Action签发仍归后续启动/提交门。

NamespaceBindings公开已检查来源键，Native组合沿用原输入字符串的借用供外层核对，
不另复制字符串、不解析opaque投影、不扩大InitialCapabilityBindings的借用范围。
全量和相关encoder在workspace
行的isolation后、11维资源前写入来源blob；相关namespace本来就保留该来源，这里补齐
父域声明。来源变化会改变选择，不能把旧进程namespace悄悄换到新assembler。

详细边界和字段顺序见[assembly身份设计](assembly-identity-design.md)。完整外层wire、
identity链、当前授权和activation继续开放，4.2不勾选。内核栈沿用用户批准的较大容量，
本轮不做单帧优化，不改shared/kernel/HiveBase或C3工件。

验证：低消耗代理实现检查和来源变化反例，父代理复核并消除不必要的字符串复制，
补多workspace各自不同来源及调换拒绝；原输入重编号仍保持全量/相关投影与静态对应。
图外assembler来源合法，但来源变化取消旧静态匹配。packaging全量230项通过，日志
`target/native-workspace-assembler-tests.log`；OpenSpec strict、目标rustfmt、diff与新增
文档本地链接检查通过。

## 118. 跨 workspace 服务边显式选择 gateway 来源和规则

2026-09-09，继续4.2，按用户授权采用推荐设计。§117已分开每workspace Head和多域
host检查窗口，本轮补跨域边缺少的静态来源/规则。核对IPC §2.16.11及原realm/initial CAP
设计：两端同User或都选TrustedSandbox仍须gateway，不能默认为local handoff。

每条实际跨workspace client槽要求一条BoundaryPolicy，引用已有client SlotRef，再明确
gateway GrantRef和完整operation candidates/原始limits；同workspace边不得填写。exact
provider及两端域从原checked图派生，不重复传入另一份目标。漏项、多项、乱序、重复、
不存在的槽和非法来源名字拒绝。gateway可来自当前Native窗口之外，其GrantRef只命名
来源域不可变授权记录，实际TCB、当前授权及channel均不由字符串或nonzero整数证明。

provider调用权和gateway边界权分开：前者仍在原ServiceClient GrantRef，后者放在边界
字段。二者须同时经当前权威核验，不能互相代替，也不新增导出ID或gateway对象ID。
远端仍固定已选择的exact包/entry/variant/接收槽和相关选择，不在activation读新Head
换成同名provider；不可用就失败，重绑定要显式改变装配。完整每workspace外部引用wire
及目标侧导出认证继续闭合，不递归双方AssemblyHash，不引入跨Head原子事务。

边界规则复用目标provider完整InterfaceContract和现有资源求交，再与已完成全部client
合成的共享provider effective求交，只形成该route的结果。它不能回写共享provider，否则
A的出口收窄会影响P的另一个本地client。原candidate/limits与结果全部保留。必需cost、
reservation和bulk不能压低凑额度；gateway额外buffer/channel开销不由这份服务规则代算。

全量/相关encoder直接在已有client槽之后写local=0或gateway=1+GrantRef+PolicyGroup，
无需另建route索引表。只按既有canonical遍历编码，原SlotRef不入bytes。related沿owner
正向边保留边界规则，不沿provider的反向clients把无关出口带进来。详细约束见
[部署域设计](native-realm-design.md)和[assembly字段表](assembly-identity-design.md)。

此轮不创建gateway、转发handle或安装PolicySet。异步transport、真实来源/目标context、
重放保护、deadline/资源和D90回收仍在运行门验收；完整wire/identity链尚未完成，4.2
保持开放。shared/kernel/HiveBase、内核栈和C3工件不变。

验证：低消耗代理起草检查器及机械迁移，父代理完成后续复核、夹具重编号和行为测试。
新增3项覆盖两端TrustedSandbox仍需边界、漏项/重复/错槽/非法来源、完整operation覆盖、
reservation不足和cost漂移拒绝。更换gateway来源的三个字段、原candidate/limits即使
final相等仍改变A；真正收窄final也不回写P或使本地client失配。原多workspace/User夹具
用不同gateway grant验证boundary重排及完整/相关投影、correspondence不变，乱序拒绝。
packaging全量233项通过，日志`target/native-service-boundary-tests.log`；OpenSpec strict、
目标rustfmt、diff与新增本地文档链接检查通过。

## 119. 从依赖森林结构导入回到真实包核验

2026-09-09，继续4.2。核对完整每workspace Assembly与外部target witness时，先澄清一个
边界：现有SOSNREL1是一次有限BFS，整数边可以表达A↔B，并不递归嵌另一份SOSNREL1或
AssemblyHash。完整相关选择不能为压缩外部描述而丢掉远端实际依赖/资源/policy。未来
目标引用还须绑定workspace/声明键、完整preimage的获授权取得与核验；共享对应必须
在同一联合图证明，单独拼几个相关摘要不能证明共享/拆分/合并。完整外层和摘要域仍待
闭合，不在本轮增加另一种局部digest。

本轮实现导入链的依赖分量。唯一shared parser读取原forest bytes，沿原64 roots/nodes、
每node每kind64边和149,892-byte边界工作，无堆分配。root重复、Content/Service共享、
服务环和相同revision的独立节点均保留；canonical顺序先seed全部root，再按node BFS
及Content slot、Service InterfaceId数值对访问。外层仍负责root声明的语义排序。

复核修正草稿中一个漏洞：不能先遍历隐藏节点的出边，最后才看discovery总数。否则两个
未被锚定的自环可能靠自己“补齐可达”。现在访问node正文前就要求它已被root或此前节点
发现；规范已访问集合就是ordinal前缀。截断、尾随、未知presence、非零reserved、非法
absence、越界引用/manifest全局索引、重复/倒序边和跳号全部拒绝，不禁止合法回边。

结构正确仍不证明记录中的revision、包内容或来源。host新增check_forest，接收按canonical
node顺序提供的实际PackageInput，从解析边构建原DependencyBindings。所有self/profile、
当前epoch/roster provenance、requirements/export/interface/variant和符号检查继续走原路径，
再核对每node的实际PackageRevision。替换为另一个同样满足requirements的合法provider
仍因revision不符而失败。没有runtime ID、来源权限、完整Assembly或当前授权导入入口。

零根/零节点的4-byte结构仍合法；原非空包图constructor不对空组件铸造含包图。parser不
增加独立magic，其版本由包含forest的完整格式选择；原producer bytes与单根dependency
hash域不变。详细结构及检查边界见[assembly身份设计](assembly-identity-design.md)。
4.2仍开放；shared仅加无权威格式模块，kernel/HiveBase/C3工件与内核栈预算不变。

验证：低消耗代理起草parser，父代理复核修正隐藏节点检查并接host导入。独立140-byte
golden含重复root、Resource/Service共享和回边；覆盖每个截断位置、尾随、非法字段、
跳号/隐藏自环、数值排序及149,892-byte满容量。真实full/stripped consumer+provider导入
覆盖exact revision、内容篡改、epoch/未知trust和RuntimeCode/Resource错选；相同revision
节点共享/拆分分别保留，实际Service环的六种重编号重新导入后字节一致。
shared/packaging全量583项通过，日志`target/dependency-forest-import-tests.log`；RV64
`package-format` no_std检查通过，日志`target/dependency-forest-rv64-check.log`。
OpenSpec strict、目标rustfmt、diff及新增本地链接检查通过。

## 120. 代码投影从已检查图重新派生后核对

2026-09-09，继续4.2的导入链。依赖forest已能回到真实包核验，代码分量直接复用原
NativeCodeClosure派生器：host入口check_native_code_projection接收外层确定的root和
既有code bytes，先检查76..=2,392,068-byte长度，只取root entry与首成员executable，
再从checked graph重新派生成员、object/hash、revision和RuntimeCode边，逐byte比较。
返回派生的闭包；不另写一套把不可信member/edge字段物化成对象的decoder。

root所属Native声明与外层forest的对应仍须由完整导入检查。这里能证明代码选择与
传入图一致，不能凭同一代码投影认证调用者原本要哪个root。entry/variant依旧经过
合法Entry角色和选择检查，新增root_entry getter只暴露派生结果。没有新格式、摘要域
或运行对象，也不接受blob里的hash作为对象真实内容的证明。

Service选择刻意不在code projection中。另一份checked图如果只换Service provider，
旧code bytes仍可通过，但返回uses必须从新图取得。完整Native字段导入随后还要核对
ServiceClient/provider、namespace、realm、grant及资源；不能沿用旧闭包的服务选择或
把代码相等当作实例可复用。细项见[代码闭包设计](native-code-closure-design.md)。

验证：低消耗代理完成入口，父代理复核并补行为测试。真实full/stripped包覆盖逐byte
篡改、所有截断、尾随、超容量、错误root及另一合法provider闭包拒绝；非零entry和
variant可恢复，不匹配选型拒绝。现有多import、同节点多variant、独立同revision节点和
RuntimeCode环corpus改为检查导入后的闭包，继续验证六种节点重编号、实际重定位和
最终页权限。另验证相同代码bytes在不同服务图导入后携带当前uses。
packaging全量237项通过，日志`target/native-code-import-tests.log`；OpenSpec strict、
目标rustfmt、diff及新增本地链接检查通过。4.2保持开放。

## 121. 外部目标联合核对，聚合规则仍由完整证据重验

2026-09-09，继续4.2。完整每workspace外层有一个必须先保留的区别：目标相关选择可以
省略无关反向client，目标provider final的检查证据不能省略原聚合输入。否则解析
SOSNREL1后从裁剪图重算，会得到另一份更宽的provider policy。只重算相关bytes摘要也
无法证明聚合正确。这里保留IPC和§108/118的全部client求交语义，不因为外层尚未完成
而把跨域client移出共享provider的合成，gateway仍只额外限制本route。

持久选择固定目标workspace/声明键和exact相关选择；目标已发布Assembly及其所需的
完整联合输入承担核验证据，外层还须认证来源、完整覆盖和当前可用性。证据本身不
全塞进本地identity，否则无关client原始规则或action改变也会污染目标选择。final
已在相关投影中，不再单独建立aggregate digest；有限图和独立workspace Head继续保留，
没有相互递归的AssemblyHash或跨Head原子事务。细项见[assembly身份设计](assembly-identity-design.md)。

本轮先接通两份完整checked组合之间的静态target核对。check_external_targets要求
明确workspace，必须是本组合已有域，从该域全部实际跨域boundary派生provider roots，
不能靠调用者漏填target来跳过部分边。按本组合canonical声明顺序去重；两个client
引用同一provider只输出一个pair。别的workspace的无关出口不属于本次目标集合。

原correspondence算法增加内部roots范围：先取目标正向Native闭包的并，再仅在此范围
构造候选，仍按workspace/key与完整related bytes核对，复用Native固定点、包节点共享
冲突及再次Native传播。不能先全图匹配再过滤；不相关root的包共享变化不应使本次
目标失配。但多个所选target之间的共享/拆分必须联合保持，单根bytes相同仍不充分。

所有目标匹配后才返回局部索引pair，任一缺失、改名、选择或共享关系变化即失败。
previous指evidence，current指当前组合。无外部边返回空；未知workspace返回Reference。
它不证明证据的发布权威或当前Head，没有裸blob导入、target对象名或新摘要入口。
完整每workspace wire/identity与获授权证据取得继续实现，4.2仍开放。

验证：低消耗代理抽出限定root的对应逻辑并起草双target夹具，父代理完成workspace
入口、规则/声明反例、输入重编号和证据范围复核。4项新增测试覆盖client原规则变化但
final不变、实际final变化、provider自身原规则变化但final不变、缺失/改名、未知域及
空目标、多client去重；双target单根bytes相同仍拒绝Runtime共享↔拆分。只选P时，
无关Q共享变化会使全图correspondence失败，但本次目标核对仍通过；两种package和
三种Native重编号在共享/独立两类图中均返回正确双向pair。
packaging全量241项通过，日志`target/native-external-target-tests.log`；OpenSpec strict、
目标rustfmt、diff及新增本地链接检查通过。

## 122. 完整namespace与state选择接回原检查器

2026-09-09，继续4.2的持久导入。沿§119/120复用已有编码：NamespaceProjection只接收
v1完整display=1投影，所有字符串和计数先限界；相关display=0缺少显示输入，拒绝拿它
代替完整namespace。按既有字段容量推得总长5,358,429 bytes，不扩大单项容量。

ActionView/tmp/alias/data/mnt恢复为原typed选择，content段仅作有界结构读取。检查时
从真实checked DependencyBindings重新派生/app与/deps，再逐byte比较整份投影，不能
信任blob里的对象hash/path/序号。Native入口要求外层node和Deployment，workspace/user
必须一致；自身声明key仍由外层绑定，grant中明确出现的target key继续核对。

View按DataGrant的source workspace/deployment/object定位同一checked ExternalViews，
再复用原source/owner/charge/完整revision核对；不编码或信任持久host view index。
表重排可以恢复另一局部index，namespace bytes保持；解析对象借用原bytes，返回的
namespace不能脱离其存活期。这里没有来源认证或把View隐藏成Object的权限。

StateBindings::check_projections接收与真实包输入逐node对应的全部状态投影，按原
96-byte记录取回scope/access/branch/schema/migration选择，复用原manifest/object/
owner/迁移与重复写者检查，随后整份canonical比较。派生entry漂移、None附带非零
executable等均拒绝。namespace取出自己的state bytes，再与这份checked StateBindings
联合重建；外层不能把一组写者拆成多个互不知情的检查以绕过单写约束。

实现和格式边界见[namespace输入设计](namespace-input-design.md)。外部view完整描述、
实际包内容及当前授权仍需分别取得和核验；完整初始CAP/realm/资源与每workspace
Assembly outer继续接线。没有新namespace/branch/grant运行对象，4.2保持开放。

验证：低消耗代理完成state入口及基础反例，父代理完成namespace导入、域核对、外部
来源重定位和联合测试，并修正migration反例使其只留下非法executable字段。已有独立
namespace golden重验通过；所有截断、content段逐byte篡改、错误domain/root/provider、
tag/容量/尾随拒绝；AllAuthorized/Named、64名称及256挂载可导入。外部嵌套view重排
保持结果，缺失/正文或charge变化拒绝。非空User/Workspace状态从namespace bytes恢复，
branch/access漂移不再匹配；state覆盖schema/owner/迁移、重复写者、合法只读共享和重编号。
packaging全量244项通过，日志`target/namespace-import-tests.log`；OpenSpec strict、
目标rustfmt、diff及新增本地链接检查通过。

## 123. 完整Native选择窗口导入，派生值重算后才交给消费方

2026-09-09，继续4.2。§119–122已分别恢复依赖forest、实际代码闭包与namespace/state，
本轮把剩余ENV、初始grant、服务candidate/limit、隔离、资源、跨域boundary和Action
接回原Native联合检查。沿用SOSNSEL1，不增加wire版本、摘要或运行对象。实现边界见
[Assembly身份设计](assembly-identity-design.md#完整选择窗口导入临时123)。

parse先检查既有各字段容量，字符串/blob借用输入，表项保留typed选择。shared补原
304-byte InvocationPolicyRule解码，完整读取八个attachment槽、所有预算维度、枚举
及保留字段，再用原encoder检查唯一编码。Native parser不把输入里的final当candidate，
也不拿code成员映射、provider interface/executable或反向client表构造实际关联。

with_checked接收从实际包/profile/provenance检查过的graph和按声明顺序重建的namespace。
先比较多根forest及namespace全文，再从实际graph恢复code closure，调用原能力和部署
检查器，重新求出provider/client/boundary最终规则、引用、覆盖和排序。最后完整编码
必须逐byte等于输入，才执行消费方callback。局部借用结果留在回调存活期内，不增加
自引用owner或可公开使用的半成品。空窗口仍使用原40-byte编码和空Native组合。

架构接缝单独记录：NamespaceBindings目前只保留所选state投影，无法证明多个namespace
来自同一组StateBindings检查。调用者仍须联合检查全部写者，不能用各自成功的检查
绕过单写约束。测试夹具已使用共同状态检查，接口明确此前置条件；正式每workspace
装配入口需要按部署绑定域闭合它，尤其是多个Native共享同一包node但部署域不同的
情况。本轮不扩展状态对象模型，也不宣称回调结果已具备跨实例lease或授权。

SOSNSEL1仍是host多workspace选择窗口。每workspace持久发布wire/hash、获授权的完整
target证据取得、当前可用性和Assembly/Action/LoadPlan/cache身份继续实现，4.2不勾选。
独立代理复核未发现当前解码与回调屏障的阻断问题；父代理补充上述状态接缝的明确限制。

验证：带实际包重新导入的三Native跨workspace组合，含ENV、完整namespace、provider
聚合、两条boundary和Action；导入前后完整bytes、相关对应和外部target核对一致。
篡改final、code成员与反向client引用、ENV成员、实例资源或Action顺序均拒绝；final
失败不会调用消费方。全窗口逐长度截断、尾随、related magic、空窗口和超大计数覆盖。
grant单元测试覆盖Caller四种TransferMode、File/Endpoint NamedGrant、完整接口revision
及digest、未知tag/u16 handle kind/非法presence、UTF-8和整数边界。规则解码覆盖全部
八槽、四维预算、保留字节、尾部与所有截断。

packaging248项、shared349项共597项通过，日志`target/native-selection-import-tests.log`；
联合状态夹具调整后定向回归通过，日志`target/native-selection-import-integration.log`。
RV64 shared package-format no_std编译通过，日志`target/native-selection-import-rv64.log`；
OpenSpec strict、目标rustfmt、diff及新增本地链接检查通过。

## 124. Native组合直接检查全部状态写者

2026-09-09，闭合§123记录的静态写者接缝。原StateBindings能拒绝本次输入里的重复
写者，但两个namespace各自通过检查后，Native组合只看到state字节，无法联合比较。
不要求外层拿同一个StateBindings对象来证明来源；这会把部署域错误绑定到包图node，
也无法覆盖同一个包node所选的不同entry。

NamespaceBindings现在保留实际root的checked StateBinding与派生migration entry，
替换内部state blob。StateBindings与namespace编码复用原96-byte记录encoder，没有
增加字段、摘要、版本或证明对象。typed选择只从原manifest/object/owner/schema/迁移
检查成功的StateBindings取得；外部投影仍经过原导入检查和canonical全文比较。

NativeCapabilityBindings在全部单项initial/ENV和namespace来源核对成功后，对整个
候选集合的ReadWrite目标按完整BranchRef比较。最多64个实例、每个最多两条状态，
直接两两比较足够，无需registry或索引。相同目标出现第二个写者即返回State中的
DuplicateWriter；正常构造与SOSNSEL1导入均经过同一入口，不能拆开namespace检查绕过。

冲突键固定为workspace、Option<user>、logical PackageId和branch。Workspace scope的
user为None，两个不同部署用户仍可能指向同一分支；User scope使用实际用户。不同
包revision、schema或迁移variant不能掩盖同branch重复写者；相同node的不同entry也
不额外获得一份写权限。不同完整branch、全只读或一读一写继续允许。

本条只证明候选集合没有两个写绑定。一读一写的schema兼容、真实branch当前状态、
访问授权、迁移和旧lease回收仍由激活事务核对；没有顺带增加静态schema一致性政策。
设计见[Assembly身份设计](assembly-identity-design.md#已实现的statebinding静态输入)和
[namespace输入](namespace-input-design.md)。每workspace正式发布wire/identity与获授权
证据取得继续推进，4.2保持开放。

验证：低消耗代理完成基础双writer/读写夹具，父代理改为56组矩阵并补完整导入反例。
User/Workspace两种scope，各测同self不同node、同PackageId不同revision、不同PackageId、
同node不同entry，组合双写/全只读/一读一写、不同branch/workspace/user。每个实例先
单独检查成功，再按两个Native输入顺序核对预期结果；独立状态输入只让实际namespace
root选择writer，其余真实包完整检查并选只读，不从占位空包恢复状态。
非空状态含Some(0)迁移选择，合法RW+RO完整SOSNSEL1导入后字节一致；用独立checked
RW namespace替换RO正文且同步传入namespace，导入仍返回Capabilities(State中的
DuplicateWriter)，callback未执行。独立复核确认反例没有被其它错误遮蔽。
packaging全量249项通过，日志`target/native-state-writers-tests.log`；OpenSpec strict、
目标rustfmt、diff及新增本地链接检查通过。本轮只改host packaging，无kernel/shared改动。

## 125. 每workspace独立选择，空owner也保留完整policy

2026-09-09，继续4.2外层设计。按用户授权采用推荐方案：完整host联合窗口只作检查
证据，每个workspace分别生成自己的Native持久选择preimage。SOSWSEL1明确owner
WorkspacePolicy，不从当前Native列表猜默认owner；窗口已有该域则全部字段必须一致，
没有该域则允许显式空装配。空owner仍保留隔离、assembler与资源，user/Native/Action
表为空，不虚构一个实例或删掉workspace属性。初始AssemblyHead提交仍归原创建事务，
本轮不新增默认Head或自行发布它。

所有local Native先按声明键作为BFS种子，再只沿实际client→provider展开远端，回边
和共享继续保留。同一forest覆盖全部根，不拼接独立相关摘要。local保留full namespace
与全部本域Action；远端仅保留带exact声明key的相关选择，不带显示alias和Action。
完整字段/顺序和空owner的独立编码见[Assembly身份设计](assembly-identity-design.md#单workspace的native选择preimage临时125)。

provider反向client不是owner的另一张持久权威表：本域正向槽已经完整，远端输入来自
另行取得的完整联合证据。仍先运行全部client求交，再投影其final；不得从裁剪内容
自行构造final。外部原client变化而final不变，证据可变、owner选择不变；provider原
规则或final、被选相关内容或共享变化则影响版本。远端数据作为exact选择见证，不
赋予本域管理权，普通inspect仍须遵守各域授权。

check_workspace_selection只把输入bytes与完整checked组合重新生成的投影比较，不是
独立parser或认证入口。SOSNSEL1仍可重建完整检查窗口，但证据来源、原聚合参与者
是否完整、发布认证及当前可用性不能靠字节相等代签。三种投影共用原字段encoder，
旧SOSNSEL1/SOSNREL1不改；没有加入hash、target registry或跨Head原子事务。正式
Assembly外层独立导入、hash域与Action/LoadPlan/cache身份继续实现，4.2保持开放。

验证：低消耗代理完成owner/Action及错误路径测试，父代理补完整独立empty golden、
owner字段变更、跨域双向环和包/Native重编号、共享与拆分以及全client聚合边界。
空owner逐字段golden为158 bytes（assembler九字节），四类owner选择变化均改变内容；
非法域/名字/资源与已存在owner字段不一致拒绝，全文篡改返回WorkspaceSelection。
本地Action更名只影响所属workspace，远端Action不污染本地；完整窗口仍记录两者。
双向跨域环在六种包重编号与Native顺序中保持每域结果，forest只有两个Native根和
三个包node，local full/remote related namespace的混合编码逐项核对。单根相关选择
相同的Runtime共享↔拆分仍改变完整workspace投影。外部client原限制变而final不变时
provider域保持；实际final或provider自身原规则变时，依赖方投影变化。
独立复核未发现旧Window/Related字节、域过滤、共享或聚合规则的阻断问题。
packaging全量250项通过，日志`target/workspace-selection-tests.log`；强化empty golden后
定向回归通过，日志`target/workspace-selection-owner.log`。OpenSpec strict、目标rustfmt、
diff及新增本地链接检查通过；本轮只改host packaging。

## 126. workspace选择有界导入，完整聚合仍由证据核对

2026-09-09，继续4.2。SOSWSEL1固定每workspace选择后，本轮接上独立解码；沿用原
Native窗口Reader及grant/policy字段解码，没有另一套规则codec或格式版本。
WorkspaceSelectionProjection只暴露未验证owner、forest与local/remote声明，内部不
开放NativeSelectionProjection的with_checked入口。远端仅有related namespace，不能
拿它重建完整执行namespace或从自报final构造完整provider聚合。

先限界owner/local计数与原body全部列表/字符串/blob。Native数恰等于forest roots数；
前local count项恰为owner域，local为零不能藏remote，owner不能重复进远端域表。
local namespace检查full模式，remote检查related模式；Action必须引用local。code成员、
ServiceUse成员及provider Native/包节点/所属实例先拒绝越界引用。其余合法范围内的
关联、排序、完整namespace含义和派生规则仍由完整checked证据重编码核对；parse成功
只说明有界结构可读，不能作为这些检查的替代。

check显式接收外层expected WorkspacePolicy，全部字段与parsed owner一致后，再走
原check_workspace_selection全文比较。完整证据需包含原provider聚合参与者，不能
用这个裁剪body重建它。证据的原client输入改变而final/所选相关内容不变，可以仍然
匹配；final或关联改变就失败。证据来源、参与者是否完整、发布认证与当前可用性仍
由后续外层接线。设计见[Assembly身份设计](assembly-identity-design.md#单workspace的native选择preimage临时125)。

验证：代理补混合域/empty导入与跨域双向环，父代理补非空全部逐长度截断、类型互换、
错误namespace模式、remote Action、越界code/provider引用，以及合法范围但指向错误
Native和伪final的全文拒绝。owner7恢复一local一remote，owner8恢复两local；空owner
保留完整policy且无实例。两域环在六种包重编号与Native顺序下，各恢复一local一remote，
forest维持两根三node。错误expected owner拒绝；完整evidence原client变但final不变时
仍接受，实际final变则失败。旧完整窗口导入回归保持，独立复核无阻断项。
packaging全量250项通过，日志`target/workspace-selection-import-tests.log`；OpenSpec
strict、目标rustfmt、diff及新增本地链接检查通过。本轮只改host packaging；正式hash
域、发布证据绑定及Action/LoadPlan/cache身份继续推进，4.2保持开放。

## 127. Native内容摘要与固定source的Action绑定

2026-09-09，按用户授权采用推荐方案。SOSWSEL1已经把本域完整Native选择和远端正向
见证放进同一有限图，本轮固定它的内容摘要。v1明确是Native-only/headless，
InteractiveProfile固定为None，不会自动获得shell或seat。以后增加交互profile或其它
执行类型必须换格式/摘要版本；这项选择不削减M1目标，交互装配仍需另行完成。

直接扩展原NativeDeploymentBindings，复用已存在的BLAKE3；三个域分别用于workspace
完整内容、根相关选择、source-bound Action。公式为domain（含末尾NUL）、LE u64
字节长度、原canonical全文，保留32字节。没有新身份struct、registry或内核对象。
精确domain和SOSNACT1字段见[Assembly身份设计](assembly-identity-design.md#native无交互装配的内容摘要临时127)。

Action按原checked声明中的workspace/User/name查找，只能指向原checked目标。
SOSNACT1固定source Assembly内容摘要、声明域/name、目标deployment key、related
摘要及完整namespace；entry、variant、grant等继续由原目标选择承诺。Assembly本身
只收Action声明，不反向收Action binding摘要，所以没有循环。同域另一Action更名
会改变source及已有Action的绑定；远端无关Action不污染本地，related可保持。

related摘要仍不包含根自己的声明键、显示alias或无关Action，不能单独作为运行
PackageInstanceId。两个root的Runtime从共享变成各自独立但内容相同的node时，
各根摘要可能不变；完整Assembly和Action source必须变化，原联合correspondence
仍拒绝复用。没有因为增加摘要而放松全图共享证明。

没有为parsed workspace或裸bytes提供身份入口。导入先按expected owner和完整
checked证据全文核对，再从同一证据派生摘要。聚合参与者完整性、获授权发布来源、
当前trust/可用性仍需外层认证；内容摘要不承担WorkspaceAdmission、LaunchAuthority
或ActionHandle。LoadPlan/profile/cache、交互profile及发布证据链继续推进，4.2保持开放。

验证：真实consumer及provider1/provider2的完整、无section header两套已签构建，保持
同一consumer self/provenance，只切换exact provider；三类摘要均变化。三域/长度前缀
独立hash输入与Action逐字段golden通过。同源另一Action更名改变未改名Action的
source绑定，远端无关Action不影响本地；同名Action按域解析后核对实际目标key、
related摘要和完整namespace，错误User/name/域及owner policy拒绝。

共享↔拆分corpus为两consumer、两service provider和Runtime节点：四根related
摘要全部保持，两workspace内容及四个Action摘要全部变化，联合correspondence拒绝。
包和Native同时重编号并重映射Action引用，四根、两域及全部Action摘要保持。
父代理复核并合并重复夹具调用，生产实现独立复核无阻断。packaging全量254项通过，
日志`target/native-content-identity-tests.log`；强化目标字段与全根共享断言后，75项
定向回归通过，日志`target/native-content-identity-strengthened.log`。只改host packaging，
OpenSpec strict、目标rustfmt、diff及新增本地链接检查通过。

## 128. 同一装配派生NativeLoadPlan，地址留给MM

2026-09-09，按用户授权采用推荐方案。原NativeLoadRecipe能检查并物化单ELF，但
provider数组和base由调用者独立给出。本轮在它上面接完整checked Native装配，形成
NativeLoadPlan静态内容；没有换一个loader、缓存服务或运行owner。

计划按owner及本域Native实例派生，固定source Assembly内容摘要、目标域/User/key、
related摘要、完整namespace和code projection。同目标的多个Action可共用这一计划，
消费时核对source及目标；它不把Action别名误作代码成员身份。所有ELF只取原checked
DependencyBindings保留的不可变对象，不接受替代raw/provider表。包self/profile/
provenance已在这同一图中核对，当前authority/信任仍由外层重新认证。

每个代码成员保留原recipe和256-byte AbiNote，NEEDED ordinal先由实际note slot映射到
原checked代码边。全部recipe形成后才解析provider-relative写入，因此双import共享、
同node双variant、不同node同raw和Runtime环都只用原成员引用。相对resolver从原
materialize提取并由两者复用，继续核对symbol/version/type/size及实际definition范围，
不新增另一套符号搜索。原ELF object hash、dynsym/slot/export和解析后的target/value
共同固定exact选择，symbol名字/version不复制成另一张可变输入表。

SOSNLDP1编码source、目标/related/namespace/code、每成员ABI/image/entry/RELRO/LOAD、
按NEEDED顺序的provider及原RELA与target-relative结果。NoTls/eager、零填充和最终
权限由原loader profile定义；没有第二份page permissions表。内容摘要使用独立
Native Load Plan v1域，直接作为这类binding-sensitive计划的cache key，完整格式见
[Assembly身份设计](assembly-identity-design.md#nativeloadplan静态内容与实际地址临时128)。

实际base不进入持久内容。host materialize在碰输出前检查整个闭包的base数量、逐成员
alignment、完整image加法及两两不重叠，再用原recipe物化指定成员。同一member多边
共享一个base；不同member即使raw相同也不能重叠。这是host几何检查，不承诺MM配额、
canonical地址、entropy、已安装权限或sealed映射。已检查计划可全文核对cache bytes，
不增加裸bytes到权威对象的导入捷径。独立正文导入、持久cache/发布认证、MM安装封页
与普通StartCommit、交互profile仍需接线；4.2和联合门继续开放。

验证：同一consumer的provider1/provider2实际已签构建，在full/stripped两种形态下
都改变LoadPlan全文和cache key，补全§127的provider身份传播链。独立逐字段SOSNLDP1
golden包含完整ABI、段/RELRO、64/RELATIVE/JUMP_SLOT及实际provider符号，独立域/长度
hash一致。仅本地Action声明更名时，related保持、计划只有source32字节改变，旧cache
全文被拒绝；未知实例/错owner、正文篡改、截断和尾随也拒绝。

真实双NEEDED覆盖共享variant、同node双variant及相同raw不同node。原note ordinal
与checked边逐项比对plan provider表；每个member核对全部relative target/value和实际
输出、BSS零填充、RELRO精确R及其余页flags。ce→ca↔cb在full/stripped的六种节点
重编号下保持计划全文/摘要，并逐成员物化。distinct相同raw重叠、未对齐、地址溢出、
bases过多/过少、错误member及输出过小均保持输出未写；ca的物化也拒绝非direct
provider的root坏base。原低层recipe测试保留，没有放宽失败前不写输出的保证。

生产复核先核对整个已检查图的不变量，再核对新组合，最终无阻断项。packaging全量
257项通过，日志`target/native-load-plan-tests.log`。追加relocation条数/offset对应断言
后的7项闭包回归通过，日志`target/native-load-plan-closure.log`。OpenSpec strict、目标
rustfmt、diff及新增本地链接检查通过；本轮只改host packaging，无kernel/shared变更。

## 129. 计划导入只恢复候选来源，完整语义仍核对原计划

2026-09-09，继续4.2。SOSNLDP1已有完整静态内容和cache key，本轮补独立正文导入。
采用借用视图NativeLoadPlanProjection，只保留未验证source、target、related、namespace、
code和member count；不复制段/重定位表，不从cache bytes制造NativeLoadRecipe。
真正的物化仍由原checked计划完成，所以没有第二套loader规则或运行对象。

扫描完整body但不分配列表。key/namespace/code和members沿原容量；segment复用
native_elf的program-header上限，provider复用ImportsNote上限，relocation复用recipe
上限。总长度也从相同字段宽度和组件容量推导，不增加独立运行quota。AbiNote调用
原parser及native_profile检查；entry presence、成员引用和完整尾部明确核对。workspace/
User非零，namespace必须full，code头计数与外层成员数一致。段几何、关联及派生值
只按固定宽度扫描，不把结构可读当成ELF语义有效。

外层可根据metadata取得候选source，但只有check(expected)与独立checked计划全文
重编码一致后才接受这份内容。没有parsed hash或materialize API，也不返回新的授权
证明。发布来源、聚合参与者完整性、当前trust/admission、cache持久化及MM seal仍
独立接线。格式、边界见[Assembly身份设计](assembly-identity-design.md#nativeloadplan静态内容与实际地址临时128)。

验证：真实provider1/provider2的full/stripped计划全部逐长度截断失败；bad magic、零域、
UTF-8/key长度、namespace模式、blob/count上限、code/外层计数不符、ABI/profile字段、
entry tag及provider/relocation target越界均拒绝。来源、合法目标key、namespace/code
正文、ABI的依赖摘要、image/alignment/flags、范围内但错误的provider及相对写入值
可通过结构扫描，随后都被checked计划全文比较拒绝；旧source的正文不能用于新plan。
真实多import共享/variant/不同node和双向Runtime环，经原helper在所有full/stripped和
重编号场景恢复metadata并全文核对。父代理检查实际diff并完成测试，没有增加测试专用
生产API。packaging全量257项通过，日志`target/native-load-plan-import-tests.log`；
追加namespace模式及ABI依赖摘要反例后，定向测试通过，日志
`target/native-load-plan-import-negative.log`。OpenSpec strict、目标rustfmt、diff及新增
本地链接检查通过。本轮只改host codec，运行准入与持久发布没有因此关闭。

## 130. Package Store发布线性点与恢复边界

本轮继续核对发布证据。正式Thread/idle栈已经是256KiB，调用预算240KiB加16KiB入口
余量；沿用用户裁决，不为降低单帧增加scratch或拆函数。

查原raw-store发现两个必须先固定的输入：每domain只保留最新terminal receipt，不能
用它重放一个多步骤Promote的全部历史；raw ObjectId不同于manifest ObjectHash，而且
单raw对象上限256KiB，不能把一个任意大的原始ELF直接当成单raw对象。当前manifest
最大130,768 bytes可单独存放，原始对象的完整映射仍需格式。

按用户“未决按推荐执行”的授权，采用[Package Store发布设计](package-publication-design.md)：
原始对象、manifest、存储映射和本次准入证据先durable；exact PackageRevision索引首次
缺席CAS的durable anchor是唯一包发布点。后到同revision只核对winner，不改写历史。
raw层不遍历包内引用，所以Package Store必须保留完整闭包claim，不能只pin外层记录。
同logical PackageId/version但不同revision的选择继续由assembler处理，不增加全局latest别名。

上层journal保存原operation/candidate与结果语义，原raw id仍从actual anchor checked加一；
效果未知同代fail-stop，下代从mount后的对象/索引/journal恢复，不凭Stale猜未发生。
当前trust撤销不抹去发布历史，也不能被旧成功回执绕过。Package Store发布、assembler
各workspace Head和WorkspaceAdmission/LaunchAuthority分开，没有新增跨Head事务、
签名key、通用receipt registry或Package Store runtime。正式raw-store消费方在
`crates/system-services/src/bin/raw-store.rs`，旧`sos-services/service_store`的RAM POC
不作为这次持久协议的实现证据。

本轮只关闭语义前置，4.4保持开放。下一切片先固定超过单raw对象的存储映射及有界读取，
随后把候选、operation journal、发布记录和terminal的定量格式一起闭合，并覆盖每个
持久点的恢复corpus；不以设计稿或host hard-link代签服务恢复。完整GC和信任证据追加
留在各自消费者窗口，不混入当前最小发布闭环。

复核对照正式raw-store的`commit_generation_plan`与`commit_runtime_generation_plan`，
确认各raw步骤独立走两次Flush，包发布不是跨步骤原子事务；补明发布记录使用有界根
引用较大映射/证据子对象。子代理把底层Fresh允许范围误解成caller可自由选号的建议
未采用：raw正文与PKG-1已经明确caller的actual anchor+1策略，保留该契约。OpenSpec
strict、diff及新增本地Markdown链接检查通过；本轮无代码修改，不重跑runtime测试。

## 131. 原始包对象的分片存储映射与有界校验

§130已经固定包ObjectHash与raw ObjectId分域，这轮实现两者之间的映射，作为完整发布
记录和journal的输入。按用户授权选择固定分片：原始bytes每256KiB一片，末片不补零；
一张4KiB索引页存126个片段raw ID及next，96-byte根描述保存完整u64长度、原始
ObjectHash和索引首ID。空对象没有片段。完整原始摘要不受raw位置或分片影响，未给
ordinary manifest增加单raw对象的长度上限。

4KiB索引页直接利用原raw读取粒度，一页覆盖最多31.5MiB原始内容。使用顺序链，是因为
当前消费者先要完整核验原始对象；不为了尚未开窗的随机访问增加树或cache。每页first
ordinal、count和next都从根总长派生并核对，不能漏页、跳页或重放旧ordinal。索引页
自身是raw payload，不复用底层B+tree header，也不携带物理offset。

唯一格式见[package object storage v1](../../../docs/interfaces/storage-formats/package-object-storage-v1.0.md)，
实现为`shared::package_object_storage`。RootDescriptor/IndexPage的parse只检查结构；
ObjectVerifier入口另收manifest的expected长度/hash，不能由解析内容自证。每次
next_read只请求一张索引页或最多64KiB内容，accept_read核对typed raw reply的完整
对象长度、exact本次长度、索引raw hash和片段raw hash；最后消费finish核对全部覆盖
及完整Package ObjectHash。错误会使本次校验失效，没有分配、递归、I/O、claim或
发布权限对象，部分bytes不能以已验证内容对外使用。原raw hash仍无长度前缀，包对象
hash仍有u64长度前缀；把两处已有domain常量作为唯一共享来源公开，没有改变摘要。

编码失败保持输出原样，索引parser拒绝未知版本、无效count、ordinal边界、零ID和
非零unused padding。共享测试补了通过raw hash的错误覆盖/next、实际读完126片后
重放旧ordinal、u64能表示的末索引页和错误后的poison。算术按完整状态不变量复核：
next_fragment严格小于ceil(length/256KiB)时，片段起点必可表示，u64::MAX也不会溢出。

低消耗子代理独立编写packaging corpus，父代理逐项复核并补强：实际full/stripped三个
Native ELF从各自manifest取expected长度/hash；完整96/4096-byte独立golden、逐长度
截断/尾随/字段变异、空对象、256KiB±1、126+1片跨页和重复片段通过；短读、错误total、
same-length错误内容、提前finish、额外输入、损坏索引、真实manifest错配均失败。
另用两片各自raw hash正确但顺序颠倒的输入证明最终原始对象hash门实际生效。测试的
内存对象表只供codec输入，不作为持久发布证据。

packaging全量264项、shared全量354项通过，日志`target/package-object-storage-full.log`；
定向5项shared与7项packaging日志分别为`target/package-object-storage-shared.log`和
`target/package-object-storage-tests.log`。RV64 shared package-format no_std、默认无特性
check、目标rustfmt、OpenSpec strict、diff及新增本地链接检查通过。本轮未改runtime，
Thread/idle栈仍256KiB。4.4继续开放；下一步把映射接入完整包记录、candidate/journal/
terminal，再对每个原raw持久点做恢复corpus，不能由这次bytes校验代签发布成功。

独立测试债务：仅启用package-format运行shared单元测试时，既有system_boot测试引用
缺少相应feature的audit_ready_contract_digest，导致该配置编译失败。本轮未修改这项
既有feature门；正式all-features测试和package-format库/RV64构建均通过。工作区原有
native_code_closure_corpus测试删除保持原样，未纳入本轮提交。

## 132. 完整包根记录与同源Native候选检查

§131已有原始对象存储映射，这轮将它接到完整包根记录。按用户授权采用推荐方案：
manifest全文直接内联，后接按manifest顺序排列的全部Objects映射、原machine provenance
policy preimage，以及所选证明集合的一个映射。头32 bytes，最大总长由原组件容量
推导为`32 + 130768 + 256×96 + 528 + 96 = 156000`，能够直接放进一个raw对象。
同一记录在索引CAS前后分别作为候选和已发布内容，不增加另一种published wrapper。

完整格式见[package record v1](../../../docs/interfaces/storage-formats/package-record-v1.0.md)。
记录不另存冗余PackageRevision，按其中完整manifest重算，再与外层请求的expected
revision核对。每个映射的原始长度/hash必须与manifest对应Object一致，不只保留ELF。
存储记录的raw ID、所选证明与存储布局不进入PackageRevision。

证明集合按完整512-byte attestation原bytes的字典序严格递增，全部都须验证，拒绝重复
或换序。同一个key允许提供多个不同build history，不把最多8个trusted keys误当成
最多8份证明。集合直接串接，不加第二份header/count；其映射总长必须为u32 count×512，
完整集合采用原字节存储映射和摘要。集合超过256KiB时根记录大小不变，也不新增证明
索引树或可变attestation registry。真实接收的资源预算仍由后续consumer负责。

磁盘policy bytes只保存历史快照。shared parser只约束80–528的结构长度，不据此构造
信任；host入口从当前machine取得原ProvenanceTrustPolicy，重新写完整分量逐字比较。
随后复用现有Native full-self/profile与当前policy的strict验签，再逐个重查所有原始
对象和证明集合的存储映射。原始slice与存储读取都绑定同一套完整hash/长度，不能拿
一份候选验签后用另一份存储内容。成功返回unit一致性结果，没有PublishedPackage、
claim、durability或执行权限对象。根record来自受认证revision索引及其raw ID/长度核对，
仍由后续发布adapter负责。

低消耗子代理实现shared无分配codec，父代理复核layout与写前检查、修正mutable slice
转换并把容量和证明长度关联到原组件常量。所有format/对象行/policy长度/证明count/
output容量错误都在写前返回，成功保留output尾部。父代理另写host联合checker及独立
集成corpus：六组full/stripped Native使用实际manifest Objects和signed provenance；
完整根记录golden、逐长度截断、header/count/对象映射/尾随和零写入反例通过。

当前epoch/roster或快照正文漂移、错revision、缺失输入、跨包证明、坏签名、坏ELF均在
任何存储读取前拒绝。每个原始对象/证明的索引缺失、同长度raw内容损坏、映射重定向、
另一份合法证明替换已选集合都失败；同key双history、513份真实测试签名跨单raw对象
成功。另以完整重hash并重签的非法ELF确认full-self/profile门不能被签名替代。u32最大
证明count只作为metadata解析，输入数量不符时直接失败，不据声明分配或启动读取。

packaging全量272项、shared全量354项通过，日志`target/package-record-full.log`；
定向日志`target/package-record-tests.log`记录新增最大count反例前的7项通过，最终全量
包含8项本切片集成测试。RV64 shared package-format no_std、默认无特性check、目标
rustfmt、OpenSpec strict、diff与新增本地链接检查通过。原工作区测试删除仍未纳入提交。
4.4继续开放；下一切片固定上层operation/candidate身份、journal与terminal格式，并把
根记录接入原revision RefCAS和每个持久点的恢复corpus。不新增C4 root或改动256KiB内核栈。

## 133. 包发布journal、重试名字与历史查询

§132的完整根记录已经能绑定实际候选，这轮固定其上层operation/terminal。采用单个
Package domain writer、同时一个未终结Promote；已知Head Ref指向256-byte不可变链，
Prepare和Terminal交替。每次先ObjectPut记录、再CAS Head；孤立记录不是已接受操作。
格式见[publication journal v1](../../../docs/interfaces/storage-formats/package-publication-journal-v1.0.md)。

caller发送前在自己的持久记录中保存非零32-byte token。操作键是本store中的稳定caller
namespace加token；普通User沿原稳定WorkspaceId/UserId名字，BootServiceSet沿稳定role。
这些名字都须从当前Receive和权威持久记录的关联中取得，不能把runtime workspace槽/
generation、process/instance或payload整数直接保存为授权。新boot查询重新验证当前
issuer、membership和操作权限。未采用Prepare sequence作为caller重试名字，因为第一
次accepted回复丢失时caller可能根本不知道服务分配了哪个sequence；也不新增scope hash
或可转发的operation capability。

candidate用原完整根记录raw ID、长度和expected PackageRevision固定，包含所选证明、
policy快照和存储映射。重试不能以同token更换其中任何字段；新policy下的新候选使用新
token。先验证完整staging、计算原映射，再持久根metadata和Prepare，其后补齐原始对象；
raw不理解子引用，允许此时根记录的子对象尚未durable，但索引发布前仍须全闭包和claim
核对。staging无法恢复且索引仍缺席时可以终结NotPublished，不伪造下载进度或回收事实。

Prepare保存当时索引缺席，或已有winner的exact raw ID及Ref sequence。因未终结Prepare
不允许被另一Promote越过，缺席Prepare恢复后看到本candidate索引可归属本次Published；
已有winner的Prepare只能形成Existing，即使winner和candidate完全相同。其他组合失败。
新token的后到候选不会覆盖winner；取消也不能撤销已经发布的索引。

独立复核抓到初稿把raw Ref sequence当作业务计数器的问题。重新核对raw-store-v1.1
的Ref COW和生产`proposed_ref`后修正：RefCAS的sequence取实际proposed anchor generation，
journal另存自己的连续奇偶ordinal，两者从不相等绑定。记录尾16 bytes分别保存原winner
sequence和terminal publication sequence；Published保存实际首次索引CAS sequence，
Existing复制原winner sequence，Prepare/NotPublished为零。最终索引即使指向相同raw ID，
sequence变化也不再被解释为原publication。current anchor上界仍由原raw来源认证承担。

M1完整保留链及全部claims，用raw容量约束持久增长，不新建operation索引/checkpoint/GC。
host查询只保存相邻记录和目标结果，按给定读取预算核对到genesis；找到目标后也不能
跳过剩余链。预算耗尽返回Incomplete，缺页或坏hash失败，只有完整遍历才可报告缺席。
每次接受新操作先查其exact caller/token，跨非相邻操作复用仍拒绝。历史NotPublished
不会因后来另一操作发布同revision而失效；当前Head关系检查不能用于任意旧记录。

全历史/孤立metadata有真实空间成本。如果Prepare后容量不足、Terminal还没durable，
原操作保持未终结，不能靠RAM终局放行新Promote。格式不承诺额外存储预留或磁盘耗尽后
仍能写终局；已发布索引不回滚，adapter须报告未完成并等待原容量条件改善。

低消耗子代理完成shared codec，父代理复核并修正Prepare+Existing误拒绝、feature门及
上述raw sequence关系。父代理实现host整链查询/完整candidate绑定和9项独立集成测试：
全文golden、截断/保留位/字段/零写入、相邻操作字段漂移、跨操作token复用、读取预算/
缺页/坏hash、同bytes Published与Existing、旧NotPublished后新发布均通过。原raw Ref
observation wire使用publication sequence 77、Head sequence 103、journal ordinal 2
验证分域；同ID不同Ref sequence、最大序号耗尽和终局sequence漂移拒绝。真实Native
manifest根记录核对raw ID/长度/revision，policy变化不改变包revision却改变candidate。

packaging 281项、shared 354项全量通过，日志`target/package-publication-full.log`；
RV64 package-format no_std和默认无特性check通过，日志`target/package-publication-rv64.log`。
定向日志`target/package-publication-tests.log`为最终第9项加入前的8项通过。目标rustfmt、
OpenSpec strict、diff与新增本地链接检查通过。工作区原有native_code_closure_corpus测试
删除继续保留、不纳入提交。

这些测试只验证canonical journal及给定观察之间的关系，没有执行原raw ObjectPut、Head/
revision CAS、两次Flush或设备断电挂载；host返回metadata不提供成功回复、claim或权限。
下一步以原raw plan和挂载链连接真实发布/恢复corpus，4.4/4.5不勾选，不新增Package root，
也不改变已定内核栈。

## 134. 原raw页镜像上的包发布与恢复corpus

这轮把§131–133的对象映射、完整根和journal接到原raw提交计划。新增代码都在packaging
测试目录，没有建立Package root、生产RAM store或另一个持久协议。两个低消耗子代理
分别完成完整mount和原计划渲染的测试适配，父代理连接真实Native候选、审查原路径，
编写中断/恢复及反例。原工作区native_code_closure_corpus测试删除仍不纳入。

初始镜像由原formatter生成16MiB normal namespace、512-byte logical block。mount辅助
函数按生产raw-store的顺序消费原公共verifier：选anchor、reserved prefix、Allocation
inventory/header、selected transaction、current/base Object merge与完整payload、Ref/
claim关系、Receipt、physical write-set及最终generation closure。没有直接填写private
fact、闭包flag或树entry。每次查询Head/index均从闭合的当前Ref树下降，取原typed Ref
relation绑定并检查actual anchor上界；原始bytes还须通过同domain claim和Object record
读取，journal查询不使用RAM的“已完成”表。

写入侧从当前mounted anchor checked加一取raw operation id，读取实际Receipt admission
路径后再建立Object/claim或RefCAS路径。ObjectPut复用原staged payload hash和全部COW
layout，RefCAS复用原desired claim授权；Conflict通过原ReceiptOnly plan持久化。输出
唯一Write-set→transaction→Flush→inactive anchor→Flush事件顺序。计划渲染后直接
丢弃owner，不在执行Flush以前调用promote；后续事实只能从镜像重新mount取得。

corpus使用实际consumer Native ELF、完整manifest Objects和signed provenance，先通过
原Native self/profile/current provenance检查，再写raw根metadata和Prepare。第一操作
在子对象尚未写入时提交NotPublished；随后用新token接受同一候选，逐个写完整内容和
索引页，以原revision缺席CAS发布，最后补写Published Terminal。第三操作再次提交完全
相同的root，记录实际已有winner/sequence并得到Existing，不重复发布。最后一次缺席
CAS得到真实Conflict receipt，原索引ID/sequence不变，旧request通过Receipt admission
得到exact durable Replay。

对每笔raw操作的每个Write/Flush边界都丢弃易失状态，分别让未Flush写入丢失或让其
已提交前缀落盘，共464个中断/落盘组合。每份镜像先完整mount，随后执行原RecoverOpen
事件并再次mount；逐次检查anchor generation、session sequence、unclean count都加一，
session state和transaction operation确为RecoveredOpen/RecoverOpen。恢复前后上层
观测一致：Prepare不等于发布，完整根durable不等于发布，索引CAS成功后丢回复仍是
Published，后续raw mutation替换latest receipt也不抹掉operation历史。后续发布以后，
从实际旧链查询第一操作仍得到原NotPublished，而不是按当前索引覆盖历史结果。

两个实际镜像反例也通过：修改已存根payload会使全量raw mount失败；使用原合法RefCAS
把revision索引重新指向同一raw ID会产生新sequence，raw mount仍合法，但上层journal
核对拒绝把它当成原publication。不是只改一个host观察整数模拟这种错误。

父代理复核修正了测试adapter对非空Receipt/Object/claim树未完成下降就finish的问题，
并明确只有TreeLookupNotFound可作为缺席，其他读/解析失败不能降为None。最终独立复核
无阻塞。packaging 282项、shared 354项全量通过且无warning，日志
`target/package-publication-durable-full.log`；464组合的定向记录在
`target/package-publication-durable.log`。目标rustfmt、OpenSpec strict、diff与新增本地
链接检查通过。本轮没有改shared/runtime实现，因此没有重复RV64或QEMU构建。

证据边界保留：这是host完整4KiB页的持久前缀模型，不模拟任意sector撕裂或写入重排，
也没有运行target Endpoint、设备或当前User/BootRoot admission。当前Existing恢复
corpus使用exact同一record；同revision但不同合法record的winner核对、policy变化时
历史结果与当前准入的分离，仍须在4.4完整覆盖审计中逐项确认。下一轮按原4.4要求核对
现有codec/Native/raw/恢复证据并补齐实际缺口，不再新增平行格式。4.4/4.5暂不勾选，
完整OS目标继续有效。

## 135. 已发布记录的当前检查与4.4设计门收尾

按用户授权采用推荐方向。新候选与已发布记录使用同一个immutable record，但检查时
面对的问题不同：候选必须绑定当次实际policy快照；历史record的快照不能冻结后来的
trust roster。单纯增补一个无关key不应让原本仍可信的包失效，撤销原key或改变epoch
则必须重新拒绝当前检查。无论哪一种变化，都不能抹掉已经发生的publication。

`check_native_candidate`保留当前快照逐字比较，然后调用新入口
`check_native_record_current`。后者用独立machine policy对原记录的全部证明验签，
复用完整Native/self/profile、expected revision和每个对象/证据的存储映射检查。
没有磁盘policy转trust入口，没有跳过校验的bool模式或第二套内容验证。两个接口都不
提供发布来源、claim、caller或执行权限；来源索引仍须由原raw闭包另行认证。

一个低消耗子代理完成当前检查入口与正反测试，父代理把实现收敛为candidate直接复用
current入口，补充“另一份合法证明仍不能替换已存证明”和实际raw内容损坏反例。新增
测试同时覆盖roster增补、撤销、epoch、错误revision、坏proof/Native和缺页。

原raw恢复corpus增加第四操作：用第二份真实合法构建证明生成不同record，完整包revision
与首个候选一致。先写新证明闭包和record，再以同一条Head链接受并提交Existing。每个
恢复点都从actual Head读取操作candidate，按actual revision索引另读原winner；不能拿
winner替换该操作candidate，也不能用后来证明补验原winner。原缺席CAS的Conflict
改为绑定后到record的exact desired，原Receipt admission仍能精确重放。

新增持久点连同原场景共606个Write/Flush前缀组合，每份镜像都执行原RecoverOpen并
完整重挂载。随后用扩充roster重验原winner成功；撤销和新epoch下当前检查失败，但
从恢复后的原链查四个token仍分别得到NotPublished、Published、Existing、Existing，
原publication ID/sequence保持。模型仍只覆盖完整4KiB页前缀，不扩大为设备断电结论。

另一低消耗子代理核对4.4原要求，父代理复核原raw契约、生成计划/挂载流程和生产fatal
路径。raw Fresh边界、exact Replay/Stale已有原shared测试；设备效果未知时原服务
`write_runtime_page`/`flush_runtime_block`返回Fatal，提交owner丢弃而不恢复成可继续写
的mounted状态。Package adapter尚未建立，不能靠新增host假状态机代签其unknown处理。
容量不足又未提交Terminal时保持Prepare的规则已固定，实际Endpoint/授权、unknown
停机和容量耗尽验收保留在C4服务实施，不与格式/语义设计门循环依赖。

`package-publication-design.md`已列出4.4每项要求、证据和后续实施边界。本轮关闭4.4，
并同步格式/authority/design/plan；4.2完整装配/身份链及4.5联合门仍开放，未新增Package
root或投影十一根。下一步回到4.2现有实现的真实缺口，不再追加平行发布格式。

packaging 283项、shared 354项共637项全量通过，无warning/error，日志
`target/package-publication-winner-policy-full.log`；606组合定向日志为
`target/package-publication-winner-policy.log`。本轮只改host packaging检查及corpus，
shared格式/runtime未变，不重复RV64/QEMU。目标rustfmt、OpenSpec strict、diff与新增6个
本地链接检查通过。子代理误触发的shared lib模块排序已按确认归属撤回；原工作区
native_code_closure_corpus删除继续保留且不纳入提交。内核栈沿已定配置，不做单帧优化。

## 136. 双合法provider的完整导入身份链与4.2收尾

上一轮关闭4.4，这轮回到4.2原要求。核对现有实现发现，同一consumer self/provenance
在两份合法provider选择下，related、Assembly、Action、LoadPlan/cache的差异已经有
真实full/stripped样本；缺的是把这些样本贯穿完整选择的导入与重建，而不是再加一种
PackageInstance或Assembly编号。kernel本地u64与持久32-byte内容摘要仍保持分域。

父代理扩展原`dependency_bindings`测试并改名为
`actual_provider_choices_bind_imported_assembly_action_and_load_cache`。每个provider
分支都先用相同consumer原manifest、全部对象、ELF notes/profile和签名构造原checked图，
联合state、namespace、初始CAP、realm/resource与Action选择。随后从原SOSNSEL1 bytes
重新parse，以同图和namespace重跑全部组合检查，再逐byte核对SOSWSEL1并派生related、
Assembly、Action和NativeLoadPlan/cache。导入前后完整bytes与摘要均相同。

负例不再只是翻一个byte：把另一个完全合法provider分支生成的window、workspace记录
和LoadPlan交给当前分支，三个原入口都拒绝；错误window不得到达消费callback。两个
方向都执行，最后重新选择原provider仍得到相同结果。原LoadPlan完整golden、截断、
body反例和source-only变化检查保留；没有新parser、运行registry或cache authority。

低消耗子代理完成4.2要求与现有证据审计，父代理复核原任务、PKG-1设计门和实现。原有
resource每维/周期、grant source/limits、ENV/realm、namespace display alias、state
branch/访问选择以及有向环、共享、重编号、相关投影裁剪矩阵继续作为辅助证据。正常
safe head未进入静态选择，不需要新增一个“当前head”字段再在hash里排除它。

审计时明确纠正了把后续runtime要求当作4.2阻塞的解释：本窗口禁止先造Package root、
policy page和runtime state core，因而不能用“尚无运行ActionHandle/MM seal”迫使设计门
等待它自己放行后的实现。SOSWSEL1/SOSNLDP1及完整checked重建已闭合静态wire/identity；
发布来源、聚合参与者完整性认证、当前授权/可用性、旧Action pin与回收仍在实际服务/
activation窗口验收。Native/headless v1不削去M1交互目标，后续扩充必须换格式版本。

4.2原manifest/self/schema及canonical corpus要求已完成，设计中新增逐项证据矩阵，
同步manifest格式、design/plan/tasks，勾选4.2。现在4.1–4.4全部完成；下一步按4.5联合
核对PKG-1边界并投影exact十一根无用户准备的实施窗口。当前没有生成新root或发布用户
admission，完整OS目标继续有效，内核栈保持原裁决。

定向测试通过，日志`target/native-identity-gate.log`；packaging 283项、shared 354项
共637项全量通过，无warning/error，日志`target/native-identity-gate-full.log`。
本轮只扩展测试与收尾文档，生产代码/格式未变，不重复RV64/QEMU。工作区原有
native_code_closure_corpus删除继续保留，不纳入提交。
目标rustfmt、OpenSpec strict、diff与新增4个本地链接检查通过。


## 137. 十一根实施窗口与无用户准备边界

按用户允许推荐方案落地、次日统一复核的授权，完成4.5联合核对。4.1/4.2已有ordinary
requirements、完整manifest/self和真实双provider导入身份corpus；4.3已落地唯一machine
provenance输入；4.4已完成原raw持久页/RecoverOpen、first-winner与current trust设计门。
这些是新服务实现的前置证据，不是新root运行证据。

当前ActiveBatch切为C4-ELEVEN-ROOT-PREPARATION，tasks §5为实施清单。唯一详细投影见
[c4-implementation-design.md](c4-implementation-design.md)。低消耗子代理核对现有root
producer、profile、共享Entry/Ready与正式路由，父代理复核D125/D131、身份/启动/内存
正文：现有BootBundle支持变长表与16-root上限，无需仅为十一根新增格式；四新root尚无
真实工件或合同。按原规则得46 objects、12条依赖和四独占domain，不在kernel另造角色权威。

新的推荐取舍有三处。第一，C4默认normal workspace仅准备catalog、声明和选择输入；
现有NativeDeploymentBindings要求真实非零User，不以假用户或临时admission绕过。C5认证后
才形成用户Assembly/Action/LoadPlan与启动授权。第二，catalog和包都从原raw namespace
取得，expected commitment/selector来自唯一machine source；5.1一起固定交付wire和无环
构建顺序，离线provisioning也必须经原对象/claims/索引闭包。Package重验结果必须被实际
assembler消费，不能靠host存在文件或Ready日志完成任务。第三，C4 Audit保持D131有界
易失收集，按新调用量扩大spool及终止预留；不造第五个raw domain，C5持久Audit门不变。

Identity/Credential分别恢复自身库，空库无用户、默认密码或membership。严格记录与引用
检查属于C4，可信enrollment/认证/KDF执行仍在C5；secret class与失败擦除不得降级。
普通长作用域ReadBorrowed在首个真实consumer前完成D130剩余owner核验/RetainedShared、
未发布ReleasedBorrow和最后owner scrub。若最小接口只需既有有界IPC Buffer，不提前扩大
sealed code cache范围，但原bulk/D90回收仍必须通过。

资源按真实ELF和最坏路径增加。用户再次指出内核栈可大一些，继续保留Thread/idle 256KiB、
runtime 240KiB+entry 16KiB、bootstrap 64KiB、HS 128KiB；不为旧七根容量反复优化单帧。
新服务工件可逐模块完成，但四root/domain/catalog/profile/内核准入与回收齐备后才跑十一根。
C4之后才投影C5，默认旧POC整体cutover仍是C7/M1；没有削减完整OS目标。

本轮同步authority docs、design、plan和phase/tasks；旧日期六根/不可达记录保留，并加当前
D131/实施状态指针，避免机械改写历史事实。原native_code_closure_corpus工作区删除保留，
不纳入本轮。本轮只修改文档，不重复cargo/RV64/QEMU，也不声称新增运行证据。
OpenSpec strict、diff检查及20个新增本地Markdown链接/锚点通过；独立算术复核十一根、46 objects、12条前序依赖通过，仅证明设计对账。

## 138. Catalog复用原依赖森林，开始5.1

上一轮4.5已完成并提交2a52e50，本轮按5.1实施catalog。先核对D125原要求、当前
NativeDeploymentBindings的真实User输入和DependencyBindings的无用户图；已有完整forest
同时携带exact revisions、Content/Service边、sharing/cycle及规范编号，没必要另造第二图。

推荐采用[BootstrapPackageCatalog v1](../../../docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md)：
32-byte header、1..64条按UTF-8 name严格排序的72-byte action seed、原完整forest。action i
对应root i，seed明确entry/executable；同root多个alias保留，不能按相同包版本合并图节点。
154532-byte上限能容纳在原raw单对象内。commitment按独立域、u64全文长度和canonical全文
计算，与raw ObjectId分开；不加入User/workspace/Assembly、grant或激活状态。C5仍要绑定
实际admission及完整realm/state/namespace/resources，catalog不能代替这些选择或授权。

父代理实现shared无分配借用codec，长度/计数/保留位/名称/entry表界限与forest覆盖完整
预检，encode错误不修改输出。host builder从原checked Native图检查实际entry contract和
native_code_closure，按action顺序派生原forest；import先比较独立expected commitment，再
用原manifest、全部objects、签名与独立当前epoch/keys执行check_forest，最后重查每个
entry/variant。返回的是原DependencyBindings，没有新增“已授权catalog”或用户身份对象。
这只证明静态输入一致，Package原raw claims/publication/全部record证明与真实Endpoint
消费者仍由服务接线完成，不把磁盘自报expected或host文件存在当有效来源。

低消耗子代理核对machine/root构建链并编写真实Native集成测试，父代理复核修改：原输入
编号与forest ordinal不能混用，import只接可达node且按canonical顺序；乱序action拒绝。
另补原ELF损坏与结构合法、commitment匹配但实际entry/variant不存在的反例，不能只翻
catalog末尾byte就声称覆盖原内容损坏。FULL/stripped各自两合法provider，原provider
revision、导入后的完整forest、alias/重编号和双向合法provider混用都实际检查。

machine selector交付、offline raw provisioning、四服务Entry/Ready/initial handles与
持久记录契约继续留在5.1。构建必须保持普通包/catalog→root artifacts→manifest→kernel
单向，catalog不能反向包含承载自身配置的root revision。并不需要让Identity/Credential
消费catalog配置；它们只获得自己的职责输入。本轮不增加manifest字段、root工件或kernel
parser，不提前勾选5.1。既定256KiB Thread/idle及其余栈预算保持，无单帧优化。

验证：shared 359项、packaging 287项，共646项全量通过，无warning/error，日志
`target/bootstrap-catalog-full.log`；其中新增5项shared格式测试与4项真实Native集成测试。
定向日志`target/bootstrap-catalog-shared.log`、`target/bootstrap-catalog-host.log`；RV64
package-format no_std与默认无特性library检查通过，日志`target/bootstrap-catalog-rv64.log`。
目标rustfmt、OpenSpec strict、diff及新增本地链接检查通过。未修改target服务/boot接线，
不重复QEMU；原native_code_closure_corpus工作区删除继续保留，不纳入提交。


## 139. 原raw计划填充离线Package池与完整文件回读

继续5.1的持久provisioning。原raw image builder只生成Closed formatter，完整业务mount
只在恢复corpus中使用。本轮把该mount迁为packaging公共host reader（Read+Seek、实际长度
与显式geometry），原test helper仅用Cursor适配；reserved prefix、allocation/header、
selected transaction、base/current object merge与payload、Ref/claim、receipt及physical
write set流程全部保留，没有造private closure。原606个中断快照继续消费同一实现。

新raw seed builder只接受新image：对象按原raw ObjectId严格递增且唯一，refs按key排序且
目标必须在先写对象集合，明确一个domain。保留原formatter验证后，用实际admitted生成
Open、逐ObjectPutNew和expected-absent RefCAS；每次operation取当前anchor checked加一。
原计划write set→transaction→sync→inactive anchor→sync写进未发布文件，每次重新mount，
不调用promote_after_durable替代回读。计划/容量/I/O错误立即丢弃owner并结束整个artifact，
没有对外发布的中间成功。最终完整mount通过后才走原AtomicNewFile发布，既有文件不覆盖。

bootstrap_provision先导入catalog及真实Native图，再对每个完整PackageRecord检查当前独立
policy、所有排序attestations和原始对象。映射复用原256KiB片段/4KiB索引，含空对象和跨
126-fragment索引页；相同raw bytes在构建材料中去重，所有实际对象获得Package domain 1
的claim。revision RefCAS指向先写好的完整record，catalog自身直接按raw ObjectId定位，
无需CatalogHead。返回的raw ID与catalog commitment不同，后续machine仍须一起固定store、
长度和commitment并交付给Package/assembler。其它三个domain保持空库，没有预建用户。

同revision可以在catalog forest里出现多个独立节点；若对应同一完整record则共用存储，
若输入不同合法完整record则拒绝离线构建，避免遍历顺序暗选winner。离线初始化并非一次
运行Promote，不编造caller/token或空journal；服务首次Promote从真实Prepare开始，原索引
已有winner按原Existing语义处理。本轮host artifact发布不冒充Endpoint durable receipt。

推荐明确保留一个暂时边界：原Close wire已有，但尚无Close authoring plan。离线填充必须
先Open，因此新image保持真实Open，首次runtime走RecoverOpen，unclean计数含离线会话。
不能直接改anchor伪Closed。C4验证分别记录离线Open、runtime RecoverOpen及同盘重启，
不混称都是QEMU证据；POWER/C5真实Close仍要实现，未提前关闭该门。

子代理完成mount机械迁移与raw seed测试，父代理复核全部路径并实现writer/provisioner和
实际文件集成测试。真实consumer/provider与双consumer证明进入新盘；mount后逐对象查claim、
验payload，再读catalog和revision索引并重查完整records/当前policy。实际写入RecoverOpen
两阶段计划、sync并重挂载后重复同一检查。坏追加签名、错policy/commitment以及同revision
不同record均未发布。512/4096 geometry、多页/空payload和已有文件不覆盖通过；60个256KiB
对象触发原InvalidAllocationCursor容量失败且不发布。跨索引映射用原ObjectVerifier完整读完。

本轮只接host provisioning，不修改shared格式、target服务或machine profile；四root
Entry/Ready/initial handles、持久记录合同及machine selector交付继续5.1，不勾选。
内核栈维持既定较大容量，未做单帧优化。原native_code_closure_corpus工作区删除继续保留，
不纳入提交。

验证：packaging 291项、shared 359项，共650项全量通过，无warning/error；日志
`target/bootstrap-provision-full.log`。实际文件/catalog/record恢复见
`target/bootstrap-provision-tests.log`，精确容量失败复验见`target/raw-store-seed-capacity.log`。
原606场景迁移定向日志`target/raw-store-mount-host.log`，现也包含在全量回归中。
目标rustfmt、OpenSpec strict、diff及新增本地链接/锚点检查通过。shared/target未改，不重复RV64/QEMU。


## 140. 在provisioning之前固定catalog完整定位绑定

继续5.1。上一轮provisioner只接expected commitment，raw ObjectId在写盘后返回给调用者；
store和长度尚未成为这个API的共同输入。内容正确但machine预期指向另一盘或另一locator时，
旧API不能在写盘前拒绝。本轮将四项收敛到原shared catalog模块的`CatalogBinding`：store id、
原raw ObjectId、全文byte length和独立catalog commitment。provisioner先核对全部四项，再验证
完整Native图/record/当前policy，最后创建新文件；返回完成状态，locator在构建前就已确定。

推荐明确采用编译期typed输入。该类型是普通Rust值，可const构造，不是新增磁盘wire、ABI
结构、能力或用户身份。字段私有，构造器检查非零标识/摘要与HEADER..MAX粗长度界；有界构造
不声称内容有效，完整canonical语法只能在拿到bytes后检查。`for_catalog`为离线材料派生
raw ID、长度及commitment，不能证明材料的来源。禁止从待验证的读盘结果派生expected自证。

`check_catalog`接受独立观察到的store和完整bytes，核对实际长度、原canonical语法、原raw
hash及catalog语义hash。两个摘要域保持原定义，raw hash不加长度，catalog hash覆盖长度；
store不加入内容摘要，同样bytes移到另一个store需要另一个binding。运行服务仍必须从已授权
原raw domain句柄读取并验证store/claim/current source，调用此helper不取代能力、来源或
publication验证。Identity/Credential不因此携带catalog输入。

审阅现有root工件后，后续输入交付应沿原root不可变内容及完整root revision进入machine
构建链。不能把catalog commitment塞进package_revision_digest冒充root身份，也不能只给
Package一个policy digest却没有实际验签keys/epoch。当前ProvenanceTrustPolicy仍仅由完整
MachineGenerationManifest校验产生；本轮不开放任意policy构造器，不新增manifest字段或
kernel业务parser。具体root静态输入、Entry/Ready/initial handles与无环生成接线继续5.1，
不能因这个host闭环而勾选整个任务。

shared测试覆盖const构造、三个非零字段及首尾长度界、独立raw/semantic域计算、跨store、
相同长度但不同合法catalog、以及两个hash都匹配但grammar非法的输入。低消耗子代理迁移
实际文件恢复测试，父代理复核：分别只改store/ObjectId/长度/commitment，精确拒绝Binding且
不发布输出；保留错policy/追加坏proof/冲突records。有效新文件按预先固定的raw ObjectId查找，
实际mount和写入RecoverOpen后的mount均用anchor观察的store及原始读盘全文核对binding，再以
独立expected commitment导入原图和重验完整records。

内核Thread/idle栈保留256KiB及既定其它栈预算，未做单帧优化。未接十一根target，未重复QEMU。
原native_code_closure_corpus工作区删除继续保留，不纳入本轮提交。

验证：packaging 291项、shared 361项，共652项全量通过，无warning/error，日志
`target/catalog-binding-full.log`。定向shared 7项与实际文件Native集成5项通过，日志
`target/catalog-binding-shared.log`、`target/catalog-binding-integration.log`；RV64 package-format
no_std与默认无特性library检查通过，日志`target/catalog-binding-rv64.log`、
`target/catalog-binding-default.log`。目标rustfmt、OpenSpec strict与diff检查通过。


## 141. Identity UserRecord的精确wire与不可变创建来源

继续5.1。上一轮catalog的构建前定位绑定已闭合，但四服务运行合同还依赖业务恢复记录。
本轮核对D117–D120与实际shared类型：UserId已经以非零u64进入ReceivedCallerIdentity和
PrincipalRef::User，无需再造一种slot/generation布局；IdentityRevision是该主体的记录
修订，不是重新分配UserId。Credential最小record则还依赖独立KDF/参数安全规格，不能在
服务里偷放默认值或用opaque verifier绕过。先落地已具备明确语义的Identity UserRecord。

推荐采用136-byte固定header与紧随的有界UTF-8名字：wire `SOSUSR01` rev1，最大456 bytes。
完整字段/布局见[UserRecord v1](../../../docs/interfaces/storage-formats/identity-user-record-v1.0.md)。
LoginName 1..64 bytes，DisplayName None或1..256 bytes；精确字节比较，不做case folding
或隐式Unicode归一化。control及login分隔码点固定在v1规格中，不依赖编译器Unicode表改变。
DisplayName可含空格，但只用于展示；Some空串拒绝，None唯一编码为零长度。

CreatedByFact采用内联原Receive origin的56-byte ReceivedCallerIdentity和32-byte非零creation operation
token；复用原subject/issuer/代际/reserved检查，不新增来源wire。它保留被Identity当时接受
的原创建来源，后续修订不能改写。UserCreatedFact作为创建事务commit可以引用已准备record，
record不反向引用commit ObjectId，避免哈希环且无需另造只放摘要的fact对象。落盘的caller
投影只是历史数据，不是当前Receive真实性证明；token不是kernel operation selector或认证
bearer。恢复也不能让任意BootRoot来源绕过原bootstrap permit/seat/store-empty/CryptoReady。
后续变更操作者由对应journal记录，不能覆盖CreatedByFact冒充原创建者。

shared仅新增authority-free codec和相邻record检查：UserId、创建来源/token不变，revision
必须checked加一；Draft可保持或转Active，Active/Disabled可保持、互转或转Tombstoned。
Tombstoned没有下一修订，旧owner和ID不释放复用；相同record重试应由operation journal判断
exact replay，不伪装为新修订。编码前完整检查，失败不改变output，原no_std默认特性可用。

这里保留明确的后续接线：单个合法record无法证明名字唯一、UserId从未用过、相邻revision
来自真实历史或哪个head已提交。不能扫描raw对象挑最大revision，也不能见Active就签发
admission、查不到某个record就宣布store-empty。Identity head/创建commit/journal及高水位、
membership引用和Credential安全规格/记录继续5.1；真实domain恢复与服务入口仍须5.4。
本轮不预建用户、密码或membership，不修改machine/BootBundle/内核。内核栈预算保持较大值，
原native_code_closure_corpus工作区删除仍不纳入提交。

验证：shared全量372项通过，无warning/error，日志`target/identity-user-full.log`。新增11项
独立wire/caller/名字/修订测试由低消耗子代理起草，父代理复核并补齐独立状态矩阵、全部reserved、
超长wire、非法名字不改output和修订跳号/回退；最终版本已包含在全量运行中。RV64默认无特性
no_std library检查通过，日志`target/identity-user-rv64.log`。目标rustfmt、OpenSpec strict、
diff和新增文档链接检查通过；本轮仅新增codec，未重复与其无关的packaging/QEMU恢复回归。


## 142. Identity单Head创建日志、预留烧号与原raw提交验证

继续5.1。仅有UserRecord不能判断用户是否已创建，也不能解决凭据Prepared前如何取得稳定
UserId。本轮把创建分成两个明确事实：Prepare Head CAS持久预留ID及候选，Created Head CAS
才成为UserCreatedFact，并同时纳入UserRecord、可选初始membership和首用户bootstrap消费。
不增加跨domain raw事务，不再分别写User索引、member Active、permit consumed制造多个提交点。

推荐使用Identity domain 2的唯一Journal Head Ref，指向176-byte `SOSICJ01` v1不可变链；
完整[创建协议与wire](../../../docs/interfaces/storage-formats/identity-creation-journal-v1.0.md)
固定Prepare/Created/Aborted、Bootstrap/Managed、journal sequence、reserved UserId、previous
raw ID、store、UserRecord/member对象引用及脱敏CredentialId/Generation。UserRecord已持有
原创建来源/token，日志不复制第二份。raw ObjectId继续用原raw域，Head key独立域分离。
后续Identity变更扩同一提交链，不建立第二个可见Head；本v1尚不支持用户变更或membership操作。

分配从恢复高水位checked加一，Prepare纳入Head后才向Credential交付该主体。失败后的Aborted
仍保留高水位，已预留ID烧掉不复用；首个成功用户不保证是1。候选Active/revision 1的bytes
在Prepare之前即使ObjectPut，也不代表预留或用户存在，不能提前签发给外部authority。M1
单writer/单Pending，历史及全部claims保留；journal ordinal与原raw Ref sequence严格分开。
Prepare必须保留下一terminal ordinal，MAX Prepare拒绝；raw child id仍按实际anchor checked加一。

Credential先准备后激活，但Identity不获得domain 3读取权，也不保存verifier/salt/hash导出。
它通过当前可信Endpoint核对exact UserId/creation操作对应的CredentialId/Generation；这个
tuple固定不可变verifier版本，Credential自身协议必须禁止同generation换用户/候选/参数。
Identity提交Created后，Credential沿同一UserCreatedFact完成activation；Identity先恢复
Pending/Created/Aborted查询，Credential再读取事实，启动阶段不双向等待。Aborted后旧Prepared
撤销未完成时，新的首用户仍被原空库条件阻止，不能假装Credential已经清空。

初始membership的原User/WorkspaceGeneration/rights须在提交前完整检查，非零digest不能
代替记录schema。它不反向包含Created对象hash，与UserRecord一样避免内容哈希环。新的
bootstrap permit若无法绑定旧Pending的exact候选/WorkspaceGeneration，只能放弃，不能
用新目标重解释旧记录。无membership时明确零引用，不从machine或User名字猜一个目标。

推荐持久重试namespace为本Identity store内的Bootstrap，或Managed(UserId)，再加原
creation token；不会因为process slot或workspace incarnation改变就创建另一笔操作。
旧Pending只能在当前权限/permit下按原候选继续，复用历史UserRecord而不重写origin。完整
历史必须拒绝同namespace/token换候选、曾有Created后重新Bootstrap、无真实主体的Managed
创建、名字冲突和断链；局部check_successor不能证明这些全局性质。预算不足不返回缺席。
Head丢失/损坏不得静默新建身份域。完整业务恢复与Credential/member合同继续5.1/5.4。

shared实现严格codec、原UserRecord hash/id/Active/rev1/来源类型绑定与相邻链接检查，先限长
解析UserRecord再hash。独立单测由低消耗子代理起草，父代理补齐unknown tags、凭据零值、
编码失败output不变、ordinal预留和ID耗尽，以及重新绑定合法raw hash后的语义拒绝，避免
测试只命中第一层hash不符而误称状态/来源检查已覆盖。

父代理新增原raw集成：复用现有ObjectPut/RefCAS/Write/Flush与完整mount helper，实际domain 2
创建Prepare；另写合法且claimed的孤立Created，Head仍只观察Pending。原Head随后Aborted，
保留ID 1，再预留并创建ID 2。最终Created Head CAS的16个Write/Flush中断快照分别枚举未flush
写入丢失/前缀落盘，mount只看到Prepare或Created；执行原RecoverOpen后观察不变。历史孤立
Created和放弃的UserRecord仍在原对象/claim闭包中，但不因存在而发布。该corpus使用合成凭据
tuple、没有membership或target Endpoint，因此不宣称真实账户/凭据/admission恢复已完成。

内核栈维持既定较大预算，未改target/profile或重复QEMU；原native_code_closure_corpus删除
继续保留，不纳入本轮提交。

验证：packaging 292项、shared 378项，共670项全量通过，无warning/error，日志
`target/identity-creation-full.log`。最终调整UserRecord先限长再hash后，6项wire与原raw集成
定向复验通过，日志`target/identity-creation-wire.log`、`target/identity-creation-durable.log`；
后者记录16个Head CAS中断快照。RV64 raw-store-format及默认无特性no_std library检查通过，
日志`target/identity-creation-rv64.log`、`target/identity-creation-default.log`。目标rustfmt、
OpenSpec strict、diff及新增本地链接检查通过。


## 143. 创建历史的完整内部检查与原Head恢复接线

继续5.1。单条格式和相邻链接已经可用，本轮补齐整条创建链的内部约束，复用已有journal、
UserRecord和唯一Head，不增加用户表、名字索引或token持久缓存。完整规则补入
[创建日志规格](../../../docs/interfaces/storage-formats/identity-creation-journal-v1.0.md)。

调用方按读预算取得原Head与全部journal/UserRecord bytes，HistoryEntry先检查精确绑定。
check_history要求独立expected store、实际Head raw ID和从genesis开始的有序完整记录。
缺前缀、缺尾部、坏链接、预算不足均返回错误；只有已核实的Head缺席可以传None，读取失败
不能折算为空历史。检查器不读盘、不分配，借用调用方记录，以显式max_records限制二次遍历。
调用方还必须在取数前执行自己的预算，不能等全部读完才限制检查器。

Prepare检查此前同namespace/token未使用、名字未被Created占用、Managed创建者确实来自
更早的Created，以及Bootstrap之前从未Created。原进程槽或workspace代际变化不改变
Managed(UserId) namespace；另一个已创建User可以使用相同token。Aborted允许后来重用
未发布名字，但预留ID仍按原链递增烧号。Created拒绝重复CredentialId/Generation tuple。
这些是创建链一致性，不证明历史授权、当前权限或Credential来源；不同generation通过
本地检查也不等于其服务绑定有效。v1仅含创建事件，账户变更必须连同恢复规则一起扩展。

原raw集成从实际domain 2 Head回溯全部claimed对象，检查预算后读取，改为消费同一个
check_history。孤立UserRecord和journal已落盘但Head缺席时，观察仍是零个已创建用户；
最终Created Head CAS的原16个Write/Flush中断快照继续通过实际mount和RecoverOpen核对。
HistorySummary只有latest与created_users，不是store-empty许可、Ready或admission。
外部membership、Credential、授权及四root运行合同仍待5.1/5.4，不据此勾选5.1。

低消耗子代理起草7项历史测试，父代理复核并补入缺尾部、零store/Head、候选不能自证创建者、
精确Credential版本比较，以及相邻检查全部通过但全历史必须拒绝二次bootstrap的案例。
测试使用规范UserRecord和重新计算的原hash链，使语义失败不会被无关的hash错误遮蔽。

用户再次明确内核栈可以更大，无需持续优化单帧。核对正式runtime现为Thread/idle 256KiB，
调用预算240KiB加入口16KiB，bootstrap 64KiB、HS 128KiB；继续沿用。后续容量按真实
调用深度及总内存预算调整，不为压低单帧引入额外scratch或拆函数。本轮没有target栈改动。
原native_code_closure_corpus工作区删除仍保留，不纳入提交。

验证：packaging/shared全量677项通过（292/385），无warning/error，日志
`target/creation-history-full.log`，含7项新历史测试及原raw恢复集成。RV64 raw-store-format
和默认无特性no_std library检查通过，日志`target/creation-history-rv64.log`、
`target/creation-history-default.log`。目标rustfmt、OpenSpec strict、diff和新增本地链接
检查通过。没有target执行路径改动，本轮未重复QEMU。


## 144. 初始membership完整记录与创建Head共同提交

继续5.1。此前创建日志的membership字段仍是未检查引用，本轮补其真实schema并接入同一
历史入口及原raw恢复测试。推荐144-byte固定记录`SOSWMR01` v1，完整布局见
[Membership v1](../../../docs/interfaces/storage-formats/identity-membership-v1.0.md)。
复用现有typed PrincipalRef，不再定义另一套User/Group枚举；WorkspaceGeneration沿原ABI
使用非零u32，WorkspaceId与MembershipEpoch非零u64。GrantedByFact以内联原56-byte
Receive origin和32-byte operation保存，不反向包含未来Created fact hash形成环。

按原权威文档要求，权限分为admission（Enter）、membership-control（Inspect/Manage）与
workspace-management（Manage）三个独立有界字段；已知掩码1/3/1，至少一个非零，字段间
不隐式授予权利。这些是Identity评估范围，不是kernel opcode或可直接使用的capability。
workspace管理仍走原permit/HiveBase，不带来任意创建workspace或读取用户data/safe的权利。
Group与四种state可作格式解析，但M1初始创建只接受direct User，不激活group-derived授权。

初始membership固定epoch 1和Prepared，原授权origin/token必须与同一候选UserRecord一致。
HistoryEntry改为要求调用方交付可选完整membership bytes，先固定长度/schema后hash，再验
exact原引用、User、epoch、state、来源和operation。零引用只接None，非零引用缺bytes
或零引用多带bytes都报错；不再允许只靠一个非零digest通过历史入口。

Prepare/Created/Aborted保留同一Prepared记录。Created Head使用户与初始membership同时
生效，不单独写Active/CAS；历史中Prepared不等于当前有效成员。完整当前许可仍须独立绑定
exact目标WorkspaceGeneration、rights与候选digest，目标不能从磁盘自报值推导expected。
初始grant不要求origin workspace等于目标，因为原设计允许从A获授权操作B；这不是继承权。
普通成员变更/撤销epoch与创建新workspace的HiveBase事实协议仍未接入，保持独立后续工作。

原raw corpus新增两个实际claimed membership对象，分别与放弃的User 1和成功的User 2绑定。
从原Head回溯时读取并验证完整membership，16个最终Created CAS Write/Flush中断快照及实际
RecoverOpen恢复中，用户与成员可见性保持一致。旧member 1即使仍有claim也不获得有效性。
这不证明真实target permit、Credential来源或admission，C4仍保持无用户，5.1/5.4不勾选。

低消耗子代理起草8项独立wire测试；父代理复核后补独立caller golden、两类零主体、decoder
身份零值、合法slot 0及Format错误输出不变，并新增重新计算hash后的创建绑定语义反例。
反例覆盖另一User、Group、epoch、非Prepared状态、origin/token、缺失/额外记录和错raw引用。
未修改machine/BootBundle/target或内核栈预算；原native_code_closure_corpus删除继续不纳入提交。

验证：packaging 292项、shared 394项，共686项全量通过，无warning/error，日志
`target/membership-full.log`。原raw集成定向运行记录16个Head CAS中断快照，日志
`target/membership-creation-durable.log`；8项创建历史/绑定测试亦通过。RV64 raw-store-format
及默认无特性no_std library检查通过，日志`target/membership-rv64.log`、
`target/membership-default.log`。目标rustfmt、OpenSpec strict、diff及新增本地链接/anchor
检查通过；本轮没有target路径改动，未重复QEMU。


## 145. Credential安全profile、完整记录与原创建关联

继续5.1。原权威文档要求在实现Credential前固定安全参数，本轮核对RFC 9106与当前NIST
SP 800-63B-4的原文后，按用户授权选择推荐值，写入独立
[security profile v1](../../../docs/interfaces/service-protocols/credential-security-v1.0.md)。
采用RFC的第二推荐Argon2id配置：version 0x13、64MiB、3 passes、4 lanes、16-byte salt、
32-byte tag；可选K/X为空，不引入没有设备密钥来源的pepper。只接受这个exact profile，
不因资源少降配，也不让磁盘声明更大参数扩张资源预算。4 lanes可由单worker顺序完成。

输入固定完整UTF-8、最多1024 bytes，enroll/rotate最少15 Unicode scalar；不trim、截断、
case-fold或自动归一化，不附加字符类别规则。新密码还需受信machine提供的常见/泄漏
密码blocklist。最大一个KDF，不排队保存secret；64MiB工作区及输入/tag/record缓冲区均沿
SystemSecret、NoDump/NoClone/ScrubOnRelease，资源不足失败，不借普通内存或内核栈绕过。
KDF执行、依赖选型、RFC向量、trusted输入与完整擦除证据仍在C5，codec不是密码验证实现。

连续失败最多100，第n次退避min(2^(n-1),30)秒，不因等待经过清零；100次后Locked禁用该
版本，不能自动解锁，重新绑定/轮换须新generation。原ClockEpoch/ticks持久保存；同epoch
保留期限，跨epoch未Locked版本保留计数并重施完整退避，Locked仍禁用。ticks换算checked，
回退/溢出关闭verify。KDF前必须先在同一Credential链写AttemptPending计费事实，结果或
恢复才落最终failure window；不能将尚未得出结果的第100次提前写成不可解锁的Locked。
服务级持久尝试门、origin计费、未知用户dummy等成本与统一失败仍须C5上线前落实。
会话选择1800秒硬期限、敏感freshness 300秒、LocalPassword单因素，不滑动续期或落盘。
当前Clock/Endpoint/Machine与typed handle/权限合同继续独立核验，不据此宣称NIST符合性。

[CredentialRecord v1](../../../docs/interfaces/storage-formats/credential-record-v1.0.md)固定256 bytes：
原非零CredentialId/UserId/Generation/ChangedSequence、Identity store、原UserRecord raw
引用/token、显式KDF参数、完整salt/verifier与FailureWindow。最后16 bytes为MBZ。零失败
只有全零窗口一种编码；非零失败需非零ClockEpoch和严格递增的窗口ticks。Prepared为空，
Active小于100，Locked恰为100，Revoked保留合法历史。salt/verifier允许任意bytes，包括
全零合法输出；格式不能证明熵来源。解析借用secret bytes，RecordInput/Record不实现
Debug/Copy/普通Eq，同版本secret比较复用constant_time_eq，错误不含内容。

同版本相邻检查固定全部绑定与secret，ChangedSequence checked加一；Prepared到Active或
Revoked，Active到Active/Locked/Revoked，Locked只到Revoked，Revoked无同版本后继。
exact replay、首次Prepared/gen1/sequence1、清零原因和轮换必须由journal证明，不从局部
比较推导恢复事实。下一步仍要实现Credential Head/journal及当前resolver/secret raw/MM接口。

原Identity创建关联检查在Credential消费窄resolver结果时执行，不授予跨domain raw读取权。
复用原UserRecord绑定，核对store/UserRecord/UserId/token；Created再比凭据tuple，Prepare/
Aborted不能关联Active/Locked。它不激活record或认证Endpoint/Head，Created也可关联后续
Locked/Revoked历史状态；原创建版本与后续rotation授权分开处理。

低消耗子代理起草8项wire/相邻测试，父代理复核并要求补全16种状态矩阵、全部MBZ/profile
上下界与真实MAX sequence溢出，修正Active+EMPTY合法及非Copy借用。父代理另补decoder
窗口组合、encode独立golden/尾部和失败不改output，以及2项跨Identity绑定测试，含重新
绑定合法hash后的非法UserRecord反例。未改target/profile、栈预算或实际业务domain；未创建
真实credential。原native_code_closure_corpus工作区删除继续不纳入提交。

验证：shared全量404项通过，无warning/error，日志`target/credential-record-full.log`；
其中新增8项record/相邻和2项Identity绑定测试。RV64 raw-store-format及默认无特性no_std
library检查通过，日志`target/credential-record-rv64.log`、`target/credential-record-default.log`。
目标rustfmt、OpenSpec strict、diff及新增本地链接/anchor检查通过。本轮没有packaging/target
执行路径改动，未重复packaging持久corpus或QEMU，也不声称Credential实际持久恢复已完成。


## 146. Credential enrollment唯一Head与双domain原raw恢复

继续5.1。CredentialRecord已具备完整schema，本轮接入原创建版本的Prepared/Activated/
Aborted日志和完整内部历史，仍沿Credential独占domain 3的唯一Head，不增加跨domain事务。
完整布局和提交规则见[enrollment journal v1](../../../docs/interfaces/storage-formats/credential-enrollment-journal-v1.0.md)。
160-byte `SOSCEJ01`记录包含phase、sequence、CredentialId高水位、previous/store、原
CredentialRecord raw引用及原Identity事件引用；没有第二份caller/token或secret payload。

Identity先持久Prepare预留UserId，Credential核对候选/当前授权并准备verifier，完整record
和journal ObjectPut后以本Head CAS发布Prepared，才返回准备tuple。CredentialId独立从本
高水位checked加一，首个1，不等于UserId。Identity Created后，Credential将同版本Active/
ChangedSequence 2随Activated Head发布；Identity Aborted后写同版本Revoked/sequence 2
随Aborted Head收尾。此前孤立对象不分配可见ID，也不使用户可认证；放弃后的已发布ID烧掉。

M1单writer/单Pending，奇数Prepared/偶数terminal，每次journal序号checked加一并保留
下一terminal容量。初始版本gen1/ChangedSequence 1，terminal gen1/sequence2，窗口EMPTY。
记录原secret/候选不变，pair检查复用Credential同版本和Identity相邻规则；不能拿另一
Identity事件或重写salt/verifier解释原prepare。相同Identity store/UserId的创建只能准备
一次，旧tuple丢回复沿完整Head查原记录；新token不能为同一创建重新编号。

外部identity_event只定位Identity实际Head历史里的原事件，通过当前窄resolver交付原bytes；
不是Credential的跨domain读取权，也不通过copy一个digest制造来源。完整历史借用调用方有界
记录，独立expected own store/Head、genesis/链接/顺序和全历史候选去重，预算不足不返回缺席。
默认无特性可用codec；raw-store-format启用原hash/关联/历史检查。含secret记录的borrowed
view不派生Debug/Copy/Eq，journal引用也不自动格式化到日志。raw hash临时算法状态会接触
secret，已在安全规格补明Credential运行栈/暂存也须分类与擦除，不只检查输入Buffer。

父代理新增实际双domain corpus：Identity Head在domain 2，Credential Head在domain 3，
分别用原ObjectPut/RefCAS/COW/Write/Flush生成页镜像。测试resolver从实际Identity Head
回溯完整原journal/UserRecord/claims并检查历史，只交付可达事件。四个Credential Head
提交点覆盖Prepared 1、Aborted 1、Prepared 2、Activated 2的64个中断快照，每个都实际
mount、RecoverOpen、再观察；旧/新状态唯一，已Created但尚未Activated仍保持凭据Prepared。
原已撤销secret记录仍claimed但不复用，没有扫描record按状态猜Head。

额外把合法且claimed的孤立Identity Created与对应Credential Activated写入隔离页镜像。
二者本地schema/关联/相邻检查全部通过；故障注入Credential Head后，测试resolver因该
Created不属于实际Identity Head历史而拒绝，原RecoverOpen后仍拒绝。这证明raw存在和
内部hash正确不足以完成来源门，不把host全盘测试读取解释为target Credential读取授权。
所有verifier都是合成fixture，不构成真实KDF、秘密class/擦除或Endpoint认证证据。

低消耗子代理机械提取两个旧corpus完全相同的snapshot/complete/claimed-bytes helper，父
代理复核保留原claim sequence/object/header/digest/fullpayload及Flush断言，新测试复用
同一helper。另一子代理起草6项journal/历史测试，父代理要求修正genesis与canonical source，
并补初始Identity完整链、独立Head缺尾部/坏链接、重算hash后的gen/window/tuple语义反例、
全历史重复候选的明确错误及encode预检/最高ordinal边界，避免只靠is_err掩盖错误命中层。

本v1只覆盖初始enrollment。AttemptPending/全局尝试门、轮换/已激活撤销仍扩同一提交链，
不能以本轮active_credentials计数代替将来完整账户状态。当前resolver/secret raw/MM/栈和
四root运行合同继续5.1/5.4；5.1不勾选。内核栈沿既定较大预算，未改target/profile或运行
QEMU；原native_code_closure_corpus工作区删除仍不纳入提交。

验证：packaging 293项、shared 410项，共703项全量通过，无warning/error，日志
`target/credential-enrollment-full.log`。最后补充encode预检/最高ordinal边界后，6项journal
定向复验通过，日志`target/credential-enrollment-wire.log`。原双domain corpus定向日志
`target/credential-enrollment-durable.log`记录64个Credential Head CAS中断快照，最终全量
还包含孤立来源故障镜像RecoverOpen后再次拒绝的复验。两个旧corpus复用helper回归通过。
RV64 raw-store-format与默认无特性no_std library通过，日志`target/credential-enrollment-rv64.log`、
`target/credential-enrollment-default.log`。目标rustfmt、OpenSpec strict、diff和新增本地
链接/anchor检查通过；没有target改动，未重复QEMU。

## 147. 内核栈按需要扩容，256KiB不是架构上限

用户再次明确内核栈可以更大，无需持续优化单帧。当前代码已分配256KiB Thread/idle栈，
runtime预算240KiB，入口余量16KiB；本轮不凭空改容量。C4设计和5.6原有“保持256KiB”
改为当前基线，需要更多空间时优先扩大实际栈，并同步修改ELF anchors与验证门、核对
kernel image/backing及签名bundle容量。不能只提高检查阈值而没有增加实际分配。

继续保留直接、可复核的调用链，不为固定容量增加scratch、拆分单帧或引入新的生命周期。
完整调用图、未知调用边拒绝和入口余量仍须验证；bootstrap与HS按各自栈域单独核算。
这不改变已有事务scratch的语义，也不启动无关清理；主线继续C4四root合同及运行接线。

## 148. Identity恢复查询接入原Credential双domain恢复

继续5.1/5.4。现有Credential corpus直接遍历测试内的Identity完整历史，目标服务缺少
对应的窄resolver。本轮实现[Identity recovery interface v1](../../../docs/interfaces/service-protocols/identity-recovery-v1.0.md)
及system-services查询核心，让Credential消费同一协议的原记录响应，不新增raw domain、
持久格式、历史索引或跨domain读取权。

接口`SOSIDENT/v1`固定两个只读operation：DescribeRecovery和ResolveCreation。两者
直接Start、零inline、一个Buffer；descriptor只有offset，Resolve再带原事件raw ID。
拒绝delegation/current sender漂移、额外字段、无效Buffer/zero event和窗口溢出。Handle
attachment沿原Borrow RW及exact deadline，bulk要求仍是原MM的WriteTransferred，一次
operation、Ordinary class。身份metadata受访问控制，不含Credential verifier或其raw引用。
Describe预留104 bytes，Resolve固定预留880 bytes，一页既有IPC Buffer足够；不提前造
长作用域ReadBorrowed cache或sealed对象。

响应header绑定独立expected store、本次实际Head、journal sequence和Created历史计数；
Resolve附原176-byte journal/UserRecord/可选membership全文。复用原HistoryEntry的全部
hash和语义关联，另比requested event/独立store、事件与Head序号关系，严格长度和原始
body。查询历史事件时返回本次观察Head，不把原事件替换成最新事件；这些bytes不是可以
脱离当前Endpoint转交的来源证明，Created计数也不是Active或已认证用户数。

system-services的只读核心在查event前用原check_history验证完整store/Head/预算，
只有完整历史内缺席才返回NotFound；缺前缀/尾部、坏Head、预算不足返回History错误。
adapter仍须在调用核心前完成当前root/Endpoint/operation权限与Buffer范围/custody核验，
并固定查询期间的历史视图。Identity自己恢复Ready后Credential再查；assembler只获
DescribeRecovery，Credential需要两项。初始槽、queue/CPU/deadline定量预算与Entry/Ready
digest继续随四root合同固定，不从codec代签target启动门。

原16MiB双domain corpus现在先调用同一provider核心，Credential只拿序列化响应并执行
shared parser，再检查自己的enrollment链。四次Credential Head CAS的64个中断快照与
actual RecoverOpen维持原prepare/abort/reprepare/activate结果。孤立但claimed、schema/
hash/相邻关系均合法的Identity Created由resolver返回NotFound，Credential恢复继续拒绝，
不是在consumer里直接查测试数组。packaging仅新增测试依赖system-services以消费真实核心，
没有把host存储实现链接进target。

低消耗子代理只读盘点既有Entry/Ready路径，另一子代理起草5项Request/descriptor/Reply
测试；父代理复核并补齐两种descriptor、原bytes/MBZ、精确offset/结果长度边界和错误字段。
父代理另写5项恢复核心/response测试，包含独立golden、完整880-byte可选membership、历史
与最新事件、独立store/event、所有截断及child hash变异、失败不改output。修正了缺prefix
应保留原Incomplete错误的测试预期，没有放宽原history检查。

本轮不改变栈容量、不运行部分十一根或QEMU。原native_code_closure_corpus工作区删除
继续不纳入提交；四root实际Entry/Ready、来源/bulk和SecretBuffer接线仍待后续实现。

验证：统一PATH使用rustup stable rustc 1.88.0后，packaging 293、shared 415、system-services
37，共745项全量通过，日志`target/identity-service-full.log`。无error；12条warning均来自
未改动的Entropy host二进制dead code，本轮不混入清理。最初PATH混用了Homebrew rustc，
导致RV64缺core，已核实并修正命令环境；最终system-services RV64 no_std library与shared
默认无特性RV64检查通过，日志`target/identity-service-rv64.log`、`target/identity-service-default.log`。
5项wire/5项核心测试及原64快照包含于最终全量；定向磁盘日志为`target/identity-resolver-durable.log`。
目标文件rustfmt、OpenSpec strict、diff及6个新增本地文档链接检查通过。

## 149. Identity五槽启动合同与恢复容量

继续5.1。核对现有Native入口、InitialHandleIntent和原production gate后，沿原机制固定
Identity的`SOS.IDN.BOOT.v1!` Entry与grant revision 1，不另造runtime初始表解析器。
五槽为ProcessSelf、Identity provider、Clock、raw client、MM client；权能分别为原
SnapshotControlBuffer/DescribeBootContext、Receive/WaitReceive、ReadNow和两份Invoke。
当前C3七根表不扩一半，role/index/Endpoint/resource key仍由5.6唯一整代projection绑定。

Identity业务只需raw DescribeSession/ReadObjectRange/ReadRef和MM AcquireBulkBufferWindow。
本轮同时确认原Invoke handle没有operation子集字段；上面数组不能单独限制调用。
选择在各provider的当前Receive caller gate落实最小业务operation，不扩Native handle
mask、不为每项操作新建Endpoint。Identity拒绝assembler的ResolveCreation，raw拒绝
Identity mutation，MM拒绝Identity其它操作，都必须在查业务数据前完成。具体接线继续
5.2/5.4，当前没有把静态合同标为已生效权限。

原两项InvocationPolicyRuleProfile闭集固定Own/Start、零inline、恰1/5 descriptor、
一个Borrow RW Buffer、无委托、ReturnOnAnyTerminal。queue 2、每origin outstanding 1、
operation units 1；call最大2,500,000 ticks、CPU 500,000、resident新增0、I/O bytes为
104/880、queue预留1，per-origin budget等于单call。共享MM已预留bulk页，不能在本call
再次把它算成新增页。Receive/raw请求窗口各1,000,000 ticks；启动尝试沿原上限4与
绝对期限，具体wall time仍由机器Clock决定。

raw读取profile key 1用一页Ordinary WriteTransferred RW，bulk单次budget 1，owner
deadline window沿既有u64::MAX/2，仍checked计算当前期限。恢复只读原176/≤456/144-byte
记录，初始工件选择64个journal事件、最多49,664 bytes原材料；view/暂存另计入真实
内存。这个数不是用户ID空间或持久格式上限，Prepare/Aborted同样占事件。先用足够覆盖
M1初始控制面的有界容量实现，后续按真实工件预算扩大，不先引入分页历史cache或GC。

查询核心已把local budget与64取min，source adapter还须在获取前使用同一上限。父代理
构造完整64-event合法历史与第65条合法Prepare：原通用history checker接受65，当前
服务工件拒绝65，64可正常返回；较小local budget仍有效，失败不改output、不截断为
前64条或返回NotFound。任何超容量存储必须明确拒绝恢复/Ready，不能清空库重新编号。

Ready摘要绑定Entry/grant、五handle/rights/interface、必要operation、完整原canonical
rule bytes及queue/deadline/history/bulk/记录布局；不把实际Head/count、root role或
deployment index塞进package身份。Ready前实际来源/session、完整历史与固定资源仍
必须由未来入口完成。规格更新见[Identity recovery v1](../../../docs/interfaces/service-protocols/identity-recovery-v1.0.md#c4-entryready与初始预算)。

低消耗子代理起草4项slots/只读operation/完整规则及独立Ready preimage测试，父代理
复核并补Entry字节、槽位常量、literal预算、完整set与unused attachment尾部。没有新增
可运行root或假Ready，四root的实际artifact/入口、provider授权与MM页仍继续接线。
内核栈按需扩容的裁决保持，本轮不改栈或旧POC；未纳入原native_code_closure_corpus删除。

验证：rustup stable下packaging 293、shared 419、system-services 38，共750项全量通过，
日志`target/identity-boot-full.log`；无error，12条warning仍仅为未改动Entropy host二进制
dead code。父代理最后补测试字段后4项boot contract定向复验通过，日志
`target/identity-boot-wire.log`；6项恢复核心测试通过，含合法64/65边界，日志
`target/identity-boot-recovery.log`。system-services RV64 no_std及shared默认无特性RV64
library检查通过，日志`target/identity-boot-rv64.log`、`target/identity-boot-default.log`。
目标rustfmt、OpenSpec strict、diff和新增本地链接/anchor检查通过；未运行QEMU或生成新signed镜像。

## 150. Identity公开入口先检查当前caller，再查历史

继续5.1/5.4中已经裁定的provider业务授权。Identity核心的公开入口改为接收原Receive
envelope与本地CallerPolicy，先检查来源和operation，再进入完整Head恢复检查与查询。
原未鉴权查询函数收为内部函数，原核心测试与Credential双domain中断corpus统一改走
公开入口；没有再造authorized token、每操作Endpoint或Native handle权限字段。

CallerPolicy只绑定自身ProcessSelf的BootContext与唯一machine projection选定的两个
caller角色。零角色、角色重合、自身角色混入拒绝初始化；每次检查直接调用、origin与
current sender一致、BootRoot/BootServiceSet、本代generation/issuer、SYSTEM workspace。
Credential可DescribeRecovery和ResolveCreation，assembler只能Describe，其它主体拒绝。
角色来自machine绑定，不写死10/11，也不能从当前请求或历史created_by反推。

这里使用原BootServiceSet同代所有root共享唯一SYSTEM WorkspaceId/Generation和角色
唯一的约束。真实Process/Endpoint存活与package instance仍由StartCommit/Receive建立；
核心不能认证host随意构造的envelope。未来runtime必须从exact initial provider handle
的本次Receive取得它，并验证deadline、Buffer窗口和custody；policy不可跨重启复用。
授权函数可在解释Buffer之前调用，公开查询入口仍自行检查，避免绕过权限直接查历史。

不授权请求在坏历史、查询缺席或短output之前拒绝，失败不写output；结构损坏保持
Protocol错误，合法且获授权请求才进入History/NotFound路径。运行时Reply状态及已接收
Buffer的terminal收尾仍须接入原机制。raw/MM的Identity operation限制、真实服务入口、
固定页/Ready动作及其余三root合同继续后续任务，本轮不勾选5.1/5.4。

低消耗子代理起草授权测试，父代理复核发现部分generation/workspace变异只改origin，
会先被sender不一致挡住；已同步修改双方并先确认well-formed，分别验证目标条件。
另补非固定角色编号、结构损坏与assembler越权在坏历史/短输出之前拒绝。共7项授权
测试，原恢复测试和64个实际磁盘中断快照保持。fixture明确只提供合成Receive，不冒充
真实Endpoint。全量中发现fixture未使用warning，已通过实际调用该共享fixture消除。

验证：rustup stable下全量packaging 293、shared 419、system-services 43，共755项通过，
日志`target/identity-caller-full.log`；父代理补充两项测试与上述条件后7项授权定向复验
通过，日志`target/identity-caller-authorization.log`，本轮最终测试集合为757项。
最终定向日志仅剩原Entropy host二进制12条dead-code warning。system-services RV64
no_std library检查通过，日志`target/identity-caller-rv64.log`；OpenSpec strict、目标
rustfmt与diff检查通过。未运行QEMU或生成新signed镜像。

内核栈继续按§147按需扩大，256KiB是当前基线，不以单帧压缩作为推进条件。本轮没有
新增大栈路径或调整栈容量；原native_code_closure_corpus的工作区删除继续不纳入提交。

## 151. raw的domain绑定同时约束operation

上一轮§150已经提交Identity公开入口权限检查，本轮继续5.2。实际raw Receive原先先比
origin/current sender，再把role解析成domain；同一role没有operation子集，所以只把
Identity三项读取写入Ready合同不会使mutation自动失效。

在原RawStoreBootDomainBinding增加静态operations切片，复用原OperationId，不新增
能力对象、权限mask或每操作Endpoint。每份绑定要求非零、严格升序且唯一的role、互异
domain，操作集合非空、严格升序、无重复且全部属于接口原十项。最多16份绑定、每份
最多10项；空表仍表示不授权任何client。任一配置损坏使整表拒绝，不部分采用。

原domain resolver替换为authorize_raw_store_boot_request：从实际Receive envelope检查
结构、直接reply、无委托、双方caller一致、本代BootRoot/BootServiceSet和SYSTEM，随后
联合role/operation返回唯一domain。raw真实循环在payload decode、Buffer访问与dispatch
之前调用它；失败沿原NotAuthorized Reply/terminal收尾，不进入lookup或mutation。
历史caller、request payload和StartupData都不能提供权限选择器；结构合法的合成envelope
也不能替代本代exact Endpoint的Receive来源。原请求wire解码仍负责业务参数形状。

原Ready中的domain policy revision升为2，绑定编码为revision u32、binding count u64，
各项依次role u64、domain u64、operation count u64及每个原operation u32，均LE。
hash复用一处私有函数，父代理以非空绑定的独立preimage检查它，并分别改变role、domain、
同长度操作集合、集合长度验证摘要变化。raw磁盘版本、请求/回复格式不变；新的Ready
摘要须随后续完整构建签名输入重建，不能复用旧工件的声明。

当前C3仍为空domain绑定及零ObjectPut staging；未提前插入role 9或只生成半份十一根。
测试用非默认role和domain绑定Identity三项读取，逐项拒绝其余原操作，包括DescribeCapacity；
另一role获完整集合时仅解析到自己的domain。未来实际四domain集合来自唯一machine
projection，C4 Identity只读，C5添加enrollment写入时应同步改变该合同，不能偷用Invoke。

低消耗子代理起草4项授权测试，父代理复核修正generation/subject变异的issuer及role组合，
先确认结构合法再测试目标授权条件，补未知role/operation与16/17绑定容量边界。完整
历史和磁盘恢复仍使用原实现，没有把调用权限测试冒充raw读取或写盘证据。

另一子代理只读盘点MM，父代理核对实际源码：MM registry检查当前root/workspace/package
及profile，服务循环尚未按role收窄operation；C3限制来自production_runtime中的
formal_ordinary_root_allows_memory_operation及接收/结果门。block/rng为Reserve/PinnedDMA，
raw/Entropy为AcquireBulk。这里不能只添加一个Identity role常量；5.2/5.6需要从唯一
machine投影把最小集合交给MM provider，并与旧C3 adapter替换一起核对。此迁移单独处理，
本轮不修改MM import wire、通用registry或内核角色分派。

内核栈按§147按需扩容；本轮没有新增大frame，不做单帧压缩。原native_code_closure_corpus
的工作区删除继续不纳入提交，未运行QEMU或生成新的signed十一根镜像。

验证：rustup stable全量packaging/shared/system-services共762项通过，日志
`target/raw-caller-full.log`；只有原Entropy host二进制12条dead-code warning。补充容量
边界后4项授权测试定向复验通过，日志`target/raw-caller-authorization.log`。15项原raw
service单元测试此前通过，日志`target/raw-caller-core.log`。新增Ready测试初次编译缺少
OperationId导入，已修复后重新跑上述完整测试，没有跳过失败项。

正式nightly-2026-07-20、原ScriptOS target与raw-store linker的release构建通过，日志
`target/raw-caller-native.log`，实际产物确认为RISC-V 64-bit static PIE；这只证明该服务
工件构建，不代签十一根Ready或signed输入。shared默认无特性RV64 no_std检查通过，日志
`target/raw-caller-default.log`；目标rustfmt、OpenSpec strict与diff检查通过。

## 152. MM在服务入口执行同一份操作合同

§151已经提交raw的联合权限检查。本轮继续MM provider接线：当前允许集合原本只由
kernel C3 adapter中的role/index分支执行，MM自身在解码后直接进入registry handler。
把该集合移入shared的C3服务合同，由kernel adapter和MM实际Receive共同消费；不再
维护两份操作规则。合同仍按唯一import root index排列，PM/MM/Audit为空，block/rng
为ReserveDeviceLayout与AcquirePinnedDmaWindow，raw/Entropy仅AcquireBulkBufferWindow。
Release仍不向当前七根开放；不能借新增服务gate扩大原授权。

这里选择原OperationId切片数组，不新增MM能力对象、权限mask或BootMemoryImport字段。
单项集合允许空集，非空时要求严格升序、无重复且只有原四个MM operation。运行时数组
长度必须等于本次import root_count，任一坏集合整体拒绝。C4随后用十一根合同整体替换
这份数组，Identity只获AcquireBulk；不把role 9提前塞入当前七根。

MmBootRegistry新增只读authorize_system_memory_request。它要求Active、结构合法、
直接reply、无委托和origin/current sender一致，再通过原resolve_requester核对本代
BootRoot/BootServiceSet、role、workspace、package与已绑定requester，最后从已导入的
layout/root index选择集合。payload和caller自报index不参与选择；任意host envelope
不能替代真实Endpoint的Receive。原handler继续验证具体profile、owner mapping、请求
序号和MemoryControl tuple，操作gate不会授予一个不存在的Bulk/DMA profile。

真实MM循环在payload decode和handler之前调用该gate，失败沿原MM失败Reply路径返回。
方法只借用registry，不触碰layout、reservation或request high-water。初始化的runtime
preflight同时检查import root数量、root index顺序、role与当前合同一致，避免带错表
先发布Ready再拒绝全部请求；不匹配沿原RuntimeContract初始化失败路径停留。

MM Ready摘要域升为v5，保留原import/interface/handle输入，末尾加入root count u64，
逐项root index u32、role u64、operation count u64与各operation u32，全部LE。
初始槽与Entry布局没变，不另升MM Entry或import wire。新的摘要必须随实际工件与
generation构建，旧signed声明不能代替新合同。父代理测试逐项原七根集合及增减/移位
操作后摘要变化，内核独立闭集测试覆盖每个root与已知/未知操作，确认本轮没有放宽C3。

低消耗子代理在原registry fixture上追加3项测试，父代理复核后补User主体、well-formed
前置、非法envelope、委托与空集合。拒绝后reservation仍为零、region仍一项、高水位
仍为零；随后获授权Reserve可继续使用request 1。原generation、role、workspace、package
和绑定Process drift也拒绝。fixture是局部授权/状态检查，不证明新root的MM页已实际发布。

验证：packaging/shared/system-services全量766项通过，日志`target/mm-caller-full.log`；
原Entropy host二进制仍有12条dead-code warning。kernel library的formal_mm定向13项
通过，日志`target/mm-caller-kernel-lib.log`，包括完整原IPC往返和新操作闭集检查。
最初误选只能在正式目标构建的no_main formal bin作为host测试目标，因目标专用符号和
panic handler冲突失败；已改为真实包含production_runtime测试的kernel lib，没有删改
正式bin来绕过它。该失败日志为`target/mm-caller-kernel.log`。

正式nightly-2026-07-20/ScriptOS target/原Native linker的MM release构建通过，日志
`target/mm-caller-native.log`。shared无特性RV64和kernel library RV64检查通过，日志
`target/mm-caller-default.log`、`target/mm-caller-kernel-rv64.log`；kernel检查有大量未使用
代码warning，本轮未混入清理，无编译错误。目标rustfmt、OpenSpec strict与diff通过。

尚未运行十一根或QEMU，也未生成新signed镜像。Identity实际入口、MM profile/固定页、
四domain/staging和剩余kernel来源/bulk特化的整代替换继续5.2/5.6，不勾选完成。栈继续
按§147按需扩容，未做单帧压缩；原native_code_closure_corpus删除继续不纳入提交。

## 153. Identity从捕获Head获取完整历史

§152已提交MM provider权限接线，本轮继续5.4。此前查询核心接收外部预先拼好的历史
slice；原磁盘corpus自己回溯并拼Vec，这部分还不是服务实际可用的恢复路径。现在由
system-services的RecoveredHistory持有固定原bytes并完成回溯，corpus改为只提供本domain
完整claimed对象的读取，不再替Identity拼历史。

恢复输入为受信raw session的store_id、实际ReadRef Result、本地预算和原对象读取函数。
先撤销旧恢复状态，再处理Head结果；ReadRef失败原样保留Source错误，Ok(None)才表示
已核验缺席。每次对象读取也必须返回完整payload长度，不能将I/O失败或超长对象截断成
成功。reader检查journal的请求ObjectId、原格式与store，再读取原UserRecord/可选
membership并复用原hash/字段绑定。Credential自己的秘密记录不进入这份存储。

从Head逆向回溯，获取前把local budget与工件64-event上限取较小值；Head的journal
序号已经超过预算时，在读取其引用前直接拒绝。全部原bytes获得后按旧到新排列，再跑
原完整history checker，检查连续前缀、创建/终止关系、名字/token/ID等全链约束。
只有这一步成功才发布恢复状态。单个对象schema/hash合法不能替代整条历史合法。

存储为64组原journal/UserRecord/membership定长区加有效长度与状态，原bytes上限仍
49,664；元数据和临时HistoryEntry数组另计真实工件预算。构造器可用于root-local静态
初始化，无heap、自引用、持久索引或额外权限对象。原临时view在借用期内重建，query仍
先验证caller并使用原观察编码；失败恢复后的授权query返回NotRecovered，未授权query
优先NotAuthorized，均不改output，不把旧Head或默认空库作为回退。

当前只读恢复捕获的是逻辑Head及其不可变ObjectId，不需要新增全局raw snapshot；其它
domain推进anchor不会改变这些bytes。source仍必须通过同一受信raw session验证本domain
claims和完整对象，不能用任意host bytes代替来源。真实Native raw IPC、MM窗口和Identity
入口尚待接线，当前没有发布假Ready或将这个Rust容器当内核对象。

原Credential双domain测试现经同一reader恢复Identity，再消费其caller检查后的序列化
响应。原Head CAS中断快照、实际RecoverOpen和合法孤立Created拒绝保持。旧查询wrapper
只剩单个测试使用，移回该测试文件；共享fixture只保留合成Receive/policy，未添加lint
豁免或保留未用的公共测试函数。

低消耗子代理追加3项完整membership、错误源/对象和重试/空库测试，父代理补每一个
读取位置失败与Head读取失败，先成功再失败确认旧观察撤销、output保持。另复用原
64/65事件材料验证获取边界：64事件读128个journal/user对象；序号65只读一条journal
便拒绝；预算0不发起对象读取。所有对象hash合法但跳过中间ordinal的链仍被原完整
检查器拒绝。临时slice比较测试继续保留，未放宽任何历史约束。

本轮未改栈容量或做单帧压缩，后续Identity真实ELF/栈预算按§147核算和扩容。没有运行
QEMU、生成signed镜像或勾选5.4；原native_code_closure_corpus的工作区删除不纳入提交。

验证：packaging/shared/system-services全量770项通过，日志`target/identity-reader-full.log`，
包括10项Identity核心测试和原64个磁盘中断快照；只有原Entropy host二进制12条dead-code
warning。父代理新增预算测试初次缺少泛型source错误类型标注，修正后完整重跑通过。
原磁盘定向测试此前通过，日志`target/identity-reader-durable.log`；其中旧fixture未用
warning已通过上述wrapper移位消除，最终全量未再出现。
system-services RV64 no_std library检查通过，日志`target/identity-reader-rv64.log`。
目标rustfmt、OpenSpec strict与diff检查通过；库检查不代签尚未构建的Identity root ELF。

## 154. Identity恢复连接Native raw调用与原owner窗口收尾

按已定方向继续实现。新增Identity专用Native适配器，读取DescribeSession、Identity
自己的Head ref及完整journal/UserRecord/membership对象，然后交给§153的同一有界
恢复器。Endpoint仍来自§149五槽Entry合同；请求不携带domain或提供其它来源配置。
Session给出受信raw服务的store_id，Head捕获不可变对象链；其它domain推进anchor
不需要额外全局snapshot。Session调用之前先撤销旧恢复状态，任何失败都不能留下旧库
或被当成默认空库。只有成功解码的ReadRef NotFound表示Head缺席，对象NotFound仍失败。

复用runtime-native原RawStoreInvocation绑定请求与Invocation，descriptor使用原
SnapshotControlBuffer即时复制；kernel对当前AddressSpace的源range做Read许可核验，
无需额外静态descriptor池。描述符close失败发生在Start之后时，仍等待/收取/关闭原
Invocation再报错。Invocation close失败支配先前业务错误，不将Close当Cancel。

第一次DeadlineExceeded或ClockEpochMismatch只取消这一次调用，允许Cancel已完成的
正常竞态，再领取一次纯清理grace等待terminal并TakeResult/Close。原业务deadline不
延长、不重新发起raw请求，迟到的成功只用于回收，最终保留原timeout。第二次等待失败、
无法TakeResult或close失败进入custody失败。raw ResourceExhausted不借用block接口的
QueueExhausted重试语义；当前每项读取只发起一次，不引入通用重试器。

WriteTransferred期间只保存owner原指针，不持有跨调用的Rust页引用。只有成功的原
TakeResult和封装的ReturnOnAnyTerminal恢复owner映射，再完成描述符/Invocation关闭后，
才借用并读取页内容；下一次借用前消费完毕。DescribeLocalWindow是provider-local
观察，不能拿它充当owner MM绑定证明。当前unsafe入口要求调用者已检查Identity Entry、
初始handles及MM实际给出的单页Ordinary RW窗口和独占生命周期；所有错误交给原
pre-Ready失败/D90路径，不能在custody未确定时读、清零或重新借用页。真实入口/MM获取
会在后续接线，当前没有凭空构造owner证明或发布Ready。

Session与Ref复用shared原schema和reply/body匹配器。对象要求copied等于total且完整
内容适合输出和单页；可以小于requested容量，例如短UserRecord放入456-byte槽。
部分范围不能冒充完整对象。先对完整payload计算原raw ObjectId再复制，hash错误不改
输出；随后原恢复器继续检查字段、引用和完整历史，单个对象hash不替代Head可达性。

测试只在同一私有调用函数注入typed Trap执行结果，实际ScriptOS目标使用原invoke。
这个接点不形成可配置传输层或新的运行时对象。保留原栈策略：Thread/idle当前256KiB
基线，实际需求大时连同分配和验证门扩容，不围绕这轮Native代码压单帧。

低消耗子代理完成独立只读复核，主路径未发现具体缺陷。父代理复核测试初稿后改为
原decode_request分派，核对实际descriptor bytes、Endpoint和原Invocation；不靠猜测
寄存器或调用序号模拟。7项新测试覆盖正常收尾、两种timeout及Cancel竞态、描述符和
Invocation关闭失败、TakeResult/第二次wait失败、Session/Head失败撤销旧状态、body
回显与hash/完整长度。非空Prepare历史实际经过Session→Head→journal→137-byte
UserRecord四次调用；对象NotFound、同长坏hash和合法但不完整的raw range均拒绝。
不可解引用的对齐哨兵只用于错误路径，验证TakeResult失败不读取owner页。

验证：packaging/shared/system-services全量777项通过，日志`target/identity-raw-full.log`，
只有原Entropy host二进制12条dead-code warning。Native适配器7项定向测试通过，日志
`target/identity-raw-tests.log`；原runtime-native raw typed wrapper定向测试通过，日志
`target/identity-raw-trap.log`。实际ScriptOS自定义目标的release库构建通过，日志
`target/identity-raw-native.log`；RV64 no_std库检查通过，日志`target/identity-raw-rv64.log`。
目标rustfmt、OpenSpec strict和diff检查通过。没有构建Identity root ELF或运行QEMU/
signed镜像；实际Entry/MM获取/接收循环与整代接线仍未完成，5.4保持未勾选。
原native_code_closure_corpus工作区改动不纳入提交。

## 155. Identity实际入口、MM获取和provider循环

继续5.4，新增scriptos-identity独立Native ELF。入口检查原EntryContract和无argv/
NoEnvironment形状，从ProcessSelf获取本代context并核对own role，再构造原CallerPolicy。
MM返回的Buffer必须对应linker单独保留的精确单页地址和长度，才能进入§154恢复器；
完整恢复成功后才调用原BootRootReady，随后Wait/Receive提供只读观察。初始handles和
bulk权限仍由StartCommit/签名机器合同封装，入口没有把地址或slot当作权限来源。
所有pre-Ready失败报告原ReadyFailed并进入fault路径；Ready后的内部错误执行原
process_exit_declare。History/NotRecovered等不变量破坏走root fail-stop和D90，不能
伪造普通Unavailable回复后继续。现有root故障/整代回收仍需在5.8实测。

角色输入的构建环需要在这里解开：包含ELF身份的完整BootServiceSetPolicyProfile不能
反过来作为同一ELF的编译前提。原C3 RoleId字面量位于shared::system_boot；现在将其
移为同层唯一QEMU_VIRT_M1_ROOT_ROLE_IDS十一项身份种子，旧C3表仅从该源复制前七项。
Identity直接从同源取own/Credential/assembler项，后续完整machine profile也必须同源。
这一输入只持有generation-local角色值，不包含ELF/Ready/initial plan摘要或activation。
当前仍只有七根真实profile，没有提前激活Identity或增加C3/C4运行选择分支。
没有把整份machine源反向include进shared，也没有新增peer projection对象、argv/env
配置或Identity私有角色表。三项编译期角色现在纳入Identity Ready v2；固定preimage
测试中的9/10/11是独立oracle。角色用于本代业务授权，不作为普通PackageRevision身份。

MM获取只对明确Pending重试，request ID 1、profile key和首次business deadline不变；
最多沿原bootstrap ceiling尝试4次，中间yield。每次都先TakeResult再Close，Close错误
支配Pending/其它结果，不能发起下一次获取。超时不重试未知publication，复用本Identity
服务已有的单次Cancel/grace/reap收尾；原raw调用仍由RawStoreInvocation绑定请求和decode，
仅本服务内部terminal函数参数改为原RawHandle，避免复制第二套取消算法。
MM返回错地址/错长度/拒绝后不读页，交给pre-Ready失败/D90处理新交付handle和窗口。

provider从初始Endpoint取得原Receive envelope，先检查caller，再查完整历史并在本地
880-byte上限数组编码结果。只有需要写结果时才DescribeLocalWindow；它必须是live RW
映射，原buffer_offset加完整request window必须落在窗口内。Describe是最后一次trap，
随后只复制实际编码长度再ReplyCommit；不保留provider映射引用、不触碰padding，也不
将历史O(N²)检查放在Describe与写回之间。未授权/协议错误/NotFound不读取或写入映射；
权限/范围/已取消窗口按原终态reply收尾。ReplyCommit迟到取消等终态竞态允许结束这一
请求；其它边界错误退出root，不继续使用不明映射。

linker复用原Native PIE模式，允许普通.data/.bss持有RecoveredHistory，单独声明
.scriptos.identity.read的4KiB NOLOAD RW+NX PT_LOAD，导出原页start/end符号。没有
新增raw写页、secret页或通用scratch池。ELF页布局仍需正式Identity producer识别并写入
原image plan/MM profile；不能用driver DMA模式或host数组冒充这一页的源合同。
当前ELF只有RX代码、R只读、RW普通数据和RW单页四个LOAD；raw页FileSiz=0、MemSiz=4096，
无运行时relocation，GNU_STACK无执行位。普通历史初始数据为0xc500 bytes，保留编译器
实际布局；后续按真实工件配置resident和用户栈。Thread/idle内核栈继续§147按需扩容，
不以压缩单帧作为进度条件。

低消耗子代理完成linker机械工作和独立只读复核，父代理核对实际ELF并完成边界测试。
5项新增测试通过同一私有Native调用函数注入原typed ABI：精确输出prefix和padding、
鉴权优先于未恢复历史/Buffer操作、缺失事件不写页、RW/范围/取消拒绝、迟到Reply取消、
MM Pending同ID同deadline重试、Close失败不重试、次数上限及错地址/长度/拒绝收尾。
原7项raw调用测试继续通过。初次目标构建暴露入口宏已含panic handler、Wait方法名不符，
修正为直接使用原macro与wait_endpoint_request；测试初稿MM reply取状态方法名也已修正。

另记审计债务，单独处理、不混入本改动：现有Entropy的MM bootstrap take_invocation_result
在首次取消之后仍可不断刷新等待deadline，并可接受迟到provider结果；该路径与Entropy
source异步收尾、raw原严格收尾不同。后续应按原publication/timeout合同验证并闭合，
不在本轮顺带重构Entropy或通用IPC层。

验证：packaging/shared/system-services全量782项通过，日志target/identity-entry-full.log，
仅原Entropy host二进制12条dead-code warning。Identity定向组14项通过（含原raw7项、
新增runtime5项及MM原identity相关2项），日志target/identity-runtime-tests.log。
ScriptOS自定义目标的release Identity ELF构建通过，日志target/identity-entry-native.log；
实际program headers/relocations记录于target/identity-entry-elf.log。RV64 no_std services
和shared无默认特性检查分别通过，日志target/identity-entry-rv64.log、identity-entry-default.log。
未生成正式Identity artifact/签名镜像，也未运行QEMU，5.1/5.4/5.6不勾选。唯一已有的
native_code_closure_corpus未归属工作区删除继续保留，不restore、不纳入提交。
目标rustfmt、OpenSpec strict和diff检查均通过；上述结构/host证据不代替整代启动验收。


## 156. Identity从真实ELF生成原boot工件

承接§155。Identity现在有独立offline producer：从实际ELF生成原RootImagePlan与image，
复用原SYSTEM PackageRevision preimage、原BuildProvenance签名/验证、ExecutionContext和
InitialHandlePlan编码。它不激活部分十一根generation，不为当前七根增加raw domain或MM
操作权限。5.1/5.4/5.6继续开放，完整machine信任准入、签名镜像和启动验收仍在整代接线。

按既有授权采用这些实现取舍：

- role、五个initial intents、provider/clock publication、raw bulk和deadline取唯一machine
  输入；调用者只提供object ordinal、服务栈和workspace/revision metadata。Ready复用v2，
  不另存可漂移的Ready或StartAfter副本。
- 专用ELF模式要求Identity Entry，错误Entry输入直接拒绝。原absolute符号定位一页
  zero-file-byte RW+NX映射，并把实际mapping index交给原MM bulk profile。Identity全部
  映射保持Ordinary；不借用Entropy的Secret class，也不创建driver DMA载体。
- 借用MachineBootRootProfile时核对原StartupData的Entry/no argv/NoEnvironment、ABI、
  context/package/provenance包摘要、exact grants/publications及bulk mapping。该方法检查
  私有构建结果的一致性，不是外部工件导入或独立trust verifier；最终bundle仍需按当前
  machine roster验证provenance。原image digest由完整image bytes计算，不把raw ELF hash
  直接当PackageRevision，也不增加运行时授权实体。
- direct StartAfter保持Identity←raw-store，MM已经在raw的祖先链就绪；没有增加第十三条
  冗余依赖边。独立工件测试使用image ordinal 35，完整46 objects接线仍待5.6。

真实ELF消费发现上一轮仅构建成功没有暴露的问题：raw页的Rust #[used]产生
SHF_GNU_RETAIN，最终OSABI为GNU(3)，原模板严格要求0/0并正确拒绝。页已有实际代码引用
和linker KEEP，本轮去掉多余#[used]，重建后OSABI/ABIversion=0/0、e_flags=1，无relocation。
没有放宽loader或改写成品ELF头。这也修正§155对可交付工件的边界：上一轮证明了编译，
本轮才证明实际ELF通过原模板和完整Identity producer。

新ELF154200 bytes；生成plan512 bytes、image126976 bytes，raw mapping index为3，
仍是RVA0x1e000的4096-byte NOLOAD页。PackageRevision为
1bdcaeb183e0e0011c951ec2763e564ad8ece1526ba4c272e977b16204694fcd。
服务部署测试使用256KiB栈并证明改为512KiB、改object ordinal和workspace metadata不改变
同一ELF的PackageRevision。内核Thread/idle继续已确认的256KiB基线，按实际需要扩容，
不以单帧优化为后续实施门。

低消耗子代理完成ELF机械修改、测试初稿和只读审查，父代理修正测试错误字段名，补齐
raw class、完整intents、部署独立性和StartupData反例，并跑实际ELF。新host测试覆盖错Entry、
raw页非零source/错误长度/非absolute符号、四对象digest与machine绑定，以及plan/context/
StartupData/grants/provenance包摘要/bulk/handle/class不一致的拒绝。实际ELF测试显式ignored，
必须提供绝对路径才能运行；不以缺少环境变量时静默返回算通过。

验证：packaging/shared/system-services全量787项通过，1项实际ELF测试默认ignored，
日志target/identity-producer-full.log；仍只有原Entropy host二进制12条dead-code warning。
实际ELF测试另行显式运行通过，日志target/identity-producer-real-elf.log。此测试使用真实
ELF和测试provenance signer/build fixture，未证明真实compiler环境的attestation或整代
roster准入，不能称为signed generation验证。Native release重建、RV64 services和shared
无默认特性检查通过，日志identity-producer-native.log、identity-producer-rv64.log、
identity-producer-default.log；ELF headers记录于target/identity-producer-elf.log。
未运行QEMU；OpenSpec strict、目标rustfmt和diff检查通过。已有未归属
native_code_closure_corpus删除保持原样、不纳入提交。§155 Entropy timeout债务仍单独保留。


## 157. Credential恢复消费本domain Head与固定Identity观察

承接§156，继续5.4。新增Credential RecoveredHistory，把原enrollment checker接到有界
取数路径；原双domain磁盘恢复corpus也改用它，不再先由host Vec拼出Credential历史。
它仍是实际服务将调用的恢复核心，尚未交付Credential Entry/Ready、Native IPC、secret
MM profile或服务ELF；不把恢复summary当作CryptoReady、authentication或session。

按授权采用的实现取舍：

- C4初始工件最多恢复64条Credential journal，调用方预算只能收紧。取每条journal前检查
  容量，已解析Head sequence超过上限时在读取子记录前拒绝；缺页、短对象或预算不足不
  变成空库。Head None只接受实际ReadRef的已验证缺席，Head错误先撤销旧summary。
- store来自本服务已核对的原raw session；C4的Identity与Credential共享同一个raw store，
  权限分别落在domain 2/3。先DescribeRecovery捕获Identity的Head、sequence、created_users，
  每个ResolveCreation都必须和这次观察完全一致。原Response parser检查请求事件、独立
  store及原User/membership bytes；NotFound仍是恢复错误，不是可自行Abort的依据。
- resolver callback接实际Request及原MM owner Buffer句柄。核心不合成handle、不直接读
  domain 2、不创建Head证明token；当前Endpoint来源、terminal/custody和完整raw claimed
  对象由后续Native adapter负责。C4 Identity只读，观察变化直接使整个load失败，不拼接
  多个Head视图，也不在核心自行重试未知调用。
- 每条原journal、256-byte CredentialRecord和完整Identity响应留在固定root-local存储。
  从数组尾部逆向填充后已经是oldest-first，不reverse秘密bytes。只为原check_history临时
  建立MaybeUninit借用前缀；它只含已初始化的借用视图，没有owned/drop资源，不给秘密
  RecordBytes或CredentialRecord增加Clone/Copy/Debug，也不新增第二份历史检查器或索引。
- 复用仓库已有zeroize 1.9无默认特性依赖。重载开始、任一返回错误、显式invalidate与正常
  Drop都清零全部槽，包括读取失败前已经写入的部分数据；只有完整原checker成功才发布
  summary。Secret存储与调用栈的分类、raw/Identity Buffer的窗口和D90回收仍需实际接线。
  此处清零不证明raw custody，不触碰可能仍在transfer中的source页，也不声称Rust Drop
  能处理异常终止。Native调用栈须为SystemSecret，不能因局部数据是借用而省去分类/擦除。

原Prepared/Activated/Aborted、ID烧号、同版本verifier不可变、EMPTY window及Identity
相邻事件绑定全部复用shared checker。恢复可以报告未终结Prepared，但不据此生成terminal、
默认用户或凭据。后续正式Entry/Ready和machine预算须绑定这项64-record上限及实际secret
布局；C5 KDF、尝试/轮换链与会话门保持独立。内核栈沿用256KiB基线，允许按实测扩大。

新增5项测试覆盖0/1/2/3/4/63/64条合法前缀、Pending/terminal与显式清零；4条历史的全部
8次raw读取和5次resolver调用逐点失败，先载入旧成功状态再验证撤销及部分写入清零；
0/63预算与65条Head在子读取前拒绝；错store、另一合法Head观察、NotFound、截断响应，
以及原对象hash/长度/verifier篡改均拒绝。测试数据为合成verifier，无真实密码或runtime权限。
原双domain corpus保留64个真实raw Head CAS中断快照、RecoverOpen和孤立Identity Created
拒绝，改由同一个服务恢复器消费；没有降低原持久链或跨domain来源门。

验证：5项恢复定向测试及原64快照corpus通过，日志target/credential-recovery-tests.log和
credential-recovery-durable.log。Native自定义target的release服务库、RV64服务库与shared
无默认特性检查通过，日志credential-recovery-native.log、credential-recovery-rv64.log和
credential-recovery-default.log。packaging/shared/system-services全量792项通过，日志
target/credential-recovery-full.log；只有原Entropy host二进制12条dead-code warning。
目标rustfmt、OpenSpec strict和diff检查通过。尚未构建Credential服务ELF或运行QEMU，
5.4保持开放。未归属native_code_closure_corpus工作区删除保持原样、不纳入提交。


## 158. Credential真实入口、双窗口调用和classified ELF

承接§157，继续5.1/5.4。Credential现在有可构建的Native入口、原MM/raw/Identity调用路径，
以及把实际ELF转换为原RootImagePlan/image的专用模式。它还没有完整root工件producer、
provenance和十一根machine接线；当前七根generation未改变，不提前启动部分新根。
合同补入credential-security-v1.0.md的C4恢复入口一节，以下是本轮按授权采用的取舍。

C4只恢复控制面，不预建没有consumer的Credential provider或未使用的Entropy client。
五槽为ProcessSelf/Clock/raw/MM/Identity，Entry为SOS.CRD.BOOT.v1!，grant revision 1；
Ready只表示64条上限内的完整enrollment恢复，不表示verify或CryptoReady。原十二条依赖边
中的Credential←Entropy+Identity保持，依赖就绪不自动产生Endpoint授权。C5新salt、KDF、
用户创建、session和admission仍需自己的完整门，不能把C4 summary升级为这些能力。

Ready v1绑定原五句柄、rights、接口与operation集合、own/Identity角色、call/idle/retry预算、
raw和Identity wire尺寸、原Credential journal/record、96KiB状态区与SystemSecret栈、两个
bulk key/slot/class/mode/budget/deadline/RW/ReturnOnAnyTerminal。实际mapping index从ELF取，
不写进shared输入造成工件构建环。64条容量由原shared合同唯一提供，服务读取器引用它。

入口检查原StartupData Entry/no argv/NoEnvironment，再从ProcessSelf检查role 10；依然使用
唯一QEMU十一角色种子。MM以key/request ID 1获取raw秘密页，以2获取Identity普通页，各自
只有明确Pending可在同一request和首次deadline重试。两页地址必须不同、非零、对齐，MM
返回同handle、错GVA/长度或关闭失败立即fail-stop；第二项失败也不继续使用第一项结果。
恢复成功后原BootRootReady提交，之后只沿原Clock SleepUntil停驻；非预期错误进入D90。

raw沿原RawStoreInvocation解码完整Session、Credential Head与claimed对象；Identity用原
Request descriptor/Snapshot/Endpoint Start/Reply decoder。两路都完整TakeResult和Close后
才进入owner页。在有限的无trap回调中解析/hash/copy后zeroize全页，包括业务正文错误；
原Credential核心还负责清零本地历史。非规范typed结果或关闭失败不算成功归还证明，此时
不碰窗口，交给原pre-Ready失败/D90。测试明确区分这条边界，没有把额外内存访问当作擦除。
两个同步回调用局部RefCell的checked borrow共享executor，避免构造裸指针别名；没有堆、
并行调用或持久client registry。

Identity原terminal算法移到本服务族内部boot_invocation，增加实际clock与grace参数，
Identity仍用自己的角色合同调用。算法保持一次cancel、一次有界grace、同invocation回收，
迟到成功不恢复业务；Credential三个client复用它。没有顺带修改§155的Entropy timeout债务。

linker采用原PIE动态metadata与PC-relative lla符号寻址。状态96KiB、raw 4KiB、Identity 4KiB
三个PT_LOAD都是zero-file-byte RW/NX；禁止多余.data/.bss，未使用#[used]或ELF头改写。
入口在状态区原地构造RecoveredHistory并有容量编译断言。专用ELF producer核对三个绝对符号、
精确长度、互异与无额外可写LOAD，state/raw和stack标SystemSecret、Identity响应页Ordinary，
其余mode不变。测试工件采用512KiB服务栈；内核Thread/idle仍为256KiB基线，按需扩容，
不压构造函数或借用视图的单帧。

实际Credential ELF为ET_DYN、RV64 integer lp64/RVC、OSABI/ABIversion=0/0，无relocation；
state RVA0x11000/96KiB，raw RVA0x29000/4KiB，Identity RVA0x2a000/4KiB。实际ELF测试已通过
原plan/image转换及class/stack/Entry核对，使用fixture package digest、image ordinal39；
不能据此声称完整provenance或signed generation验证。完整producer继续下一切片。

现有MM/MemoryControl SystemSecret例外只允许Entropy→rng。Credential→raw还必须随5.2/5.6
加入精确联合门，核对owner/provider角色、Endpoint、operation与mapping；raw服务及I/O暂存
中的秘密流也需要闭合，不把当前Credential页的正确分类当作端到端保密证据。Identity窗口
保持Ordinary，不复用秘密页，不添加全局Secret豁免。没有运行QEMU，5.1/5.2/5.4/5.6保持开放。

低消耗子代理完成合同、入口/linker和ELF机械修改，父代理核对实际构建并修正遗漏的PC-relative
寻址、PIE metadata与测试字段/窗口假设，补齐真实typed调用脚本。新增5项runtime测试覆盖
空库和一条Prepared的完整raw→Identity链、原descriptor和Request绑定、成功页擦除、坏raw
hash/截断/错Identity store/NotFound、timeout迟到结果、Snapshot/Invocation Close失败、
无归还证明时aligned sentinel页不被访问，以及MM两个request/key、同deadline Pending/四次
上限与错窗口/alias拒绝。原Identity调用回归继续通过；共享合同另有独立Ready preimage两项
测试。无默认特性检查发现并修正Clock right名称只在boot-handoff导入的问题，原generated
profile编译测试也覆盖了该故障。

验证日志：target/credential-runtime-tests.log、credential-reaper-regression.log；实际Credential
release构建credential-entry-native.log和ELF转换credential-entry-real-elf.log通过。原Identity
release及完整独立producer回归通过，日志credential-entry-identity-native.log与
credential-entry-identity-producer.log，使用测试provenance。RV64库/无默认shared分别记录于
credential-entry-rv64.log、credential-entry-default.log。packaging/shared/system-services全量
800项通过，日志target/credential-entry-full.log；仅保留原Entropy host二进制12条dead-code
warning。最终Credential release重建及实际ELF转换复验通过，目标rustfmt、OpenSpec strict
和diff检查通过。并行Cargo曾在嵌套profile编译时等待共享缓存锁，结束本任务等待进程后
按顺序重跑完整验证；没有修改测试或干预其他项目的构建。
未归属native_code_closure_corpus工作区删除保持原样；无关shared/lib.rs排序噪声已恢复。

## 159. Credential完整离线root工件与machine输入

承接§158，继续5.1/5.4/5.6。Credential现在由实际Native ELF生成原RootImagePlan、image、
ExecutionContext、InitialHandlePlan和BuildProvenanceAttestation。新producer沿用Identity的
独立工件接口和原SYSTEM PackageRevision计算：ELF/Entry/Ready决定package identity，部署
ordinal、栈大小、workspace/revision和构建来源分别进入自己的原对象，不拼进package identity。
没有新增磁盘wire、服务registry或运行配置层。

machine新增独立五槽输入：ProcessSelf、Clock、raw、MM、Identity。三个client各自复用实际
provider的resource key、interface/revision与queue，rights沿shared合同，depth 0。只有Clock
发布原MachineFacet，client publication均为None；没有Credential provider或Entropy client。
StartAfter仍为Entropy+Identity，raw/MM由这两支的原祖先路径满足依赖。operation子集由各
provider的caller gate执行，不以client publication伪造新的Endpoint授权，也不缩小原provider
供其它角色使用的整个operation set。当前active七根profile、raw/MM门和generation不变。

两个bulk profile的mapping index来自ELF，分别绑定key 1/raw slot 2和key 2/Identity slot 4；
各一页、WriteTransferred、budget 1、原half-range custody deadline。helper拒绝同index和
越界，不以索引充当security class。producer解析原plan/image后另核对state 96KiB与两页的
ZeroedPrivate、zero source、RW/NX和精确大小；state/raw/stack必须SystemSecret，Identity页
及其它mapping必须Ordinary。除三块声明内存和原stack外拒绝其它可写mapping。stack自身的
唯一kind、RW/NX、双guard、source以及placement由原RootImagePlanView承担，不重写解析器。

工件字段保持private，machine_boot_root_profile再次核对实际StartupData的Entry/no argv/
NoEnvironment、角色10、workspace/revision、package/provenance关联、原五句柄、双bulk和
四个BootObject digest。返回原MachineBootRootProfile的借用视图，不生成运行时权限。构建时
沿原签名/verify路径检查provenance；profile重验是内部工件一致性门，不能替代最终bundle的
trusted builder roster与实际构建环境证明。

4项host测试覆盖五槽来源与无provider、两条依赖边、三块内存/stack分类、四对象digest、
部署元数据及构建来源对各自identity的影响，并用原verifier拒绝错epoch和伪签名。拒绝测试
先证明降级state/raw/stack、升级Identity页、缩小state和把rodata改为可写PrivateImage仍是
通用合法plan，再证明Credential专用门拒绝；双窗口错route/mapping/预算/deadline/mode、
互换、alias、越界、坏原对象/初始句柄和零policy也拒绝。

真实ELF独立producer测试已通过：ELF 101648 bytes，plan 576 bytes，image 73728 bytes，
三个mapping index为[2,3,4]，服务栈512KiB，image object ordinal 39。PackageRevision为
9c4fd59c6c785055e4ff9117e54f3bc7c6e711c6f158f5261f477be0096fcaa0。
provenance输入和签名key仍是测试fixture；没有声称当前generation已信任该builder或已启动。
内核栈继续按§147按需扩容，本轮没有改栈容量或压缩单帧。

低消耗子代理只补machine机械输入，父代理实现producer及测试并复核；另一只读复核确认
原parser承担的通用约束和Credential新增分类门，没有引入重复stack解析。验证日志为
target/credential-producer-tests.log、credential-producer-real-elf.log。packaging/shared/system-services
全量804项通过，日志credential-producer-full.log；保留原Entropy host二进制12条dead-code
warning。formal kernel与boot RV64交叉检查通过，日志credential-producer-kernel-check.log和
credential-producer-boot-check.log，含已有内核/HS警告及未启用machine声明的dead-code警告。
目标rustfmt、OpenSpec strict与diff检查通过；未重建未改动的Native ELF或运行部分generation。
完整Credential→raw Secret联合门、raw/I/O秘密中转、Package/assembler工件和十一根signed
启动继续原任务，5.1/5.2/5.4/5.6保持开放。未归属native_code_closure_corpus删除不纳入提交。

## 160. 控制快照落实Ordinary门，Credential复用原Identity页

沿§159继续5.2秘密数据路径核对时，发现D125已有要求尚未落实：ProcessSelf的两个production
SnapshotControlBuffer source都调用一般prepare_current_user_range，而该通用检查没有class限制。
所以Secret栈可以被复制成普通immutable Buffer。Credential §158直接把栈上descriptor交给
Snapshot，恰好依赖了这个缺口。本轮先修原拒绝门和对应consumer，不为继续运行放宽D125。

lifecycle新增具名prepare_current_control_snapshot，固定Read、480-byte上限、Ordinary；复用
原current execution、Live Process/AddressSpace、exact mapping generation、resident PTE和
权限检查，在每个mapping上核对class，第二页不例外。拒绝发生在uaccess复制与Buffer mint
之前。原private bounded helper只增加内部required class选项；普通IPC与Audit仍使用原访问
语义，不把Secret栈的结果copyout或普通本地读取一并禁止。proc与formal runtime两个source
均改用具名门，wire/rights/ABI revision不变。这是落实已有约束，不是新增用户权限接口。

不为Credential另建control page。它已通过MM取得一页Ordinary Identity响应窗口，单线程
恢复又严格串行，故在无outstanding invocation时复用该页暂存公开raw/Identity descriptor。
步骤固定：从typed request编码公开metadata→复制到这页→同步Snapshot获得独立immutable
对象→无论Snapshot成功或失败都zeroize整页→只有成功才Endpoint Start。Snapshot从不transfer
原页，所以失败后的这次擦除有明确owner证据；不是用错误码猜测bulk已经归还。

后续Identity调用才把同一页WriteTransferred。Take/Close成功以后，响应按原规则解析并清零，
然后才能用于下一次descriptor；late success、取消收尾或任何Close失败都不再触碰响应页，
直接原root fail-stop/D90。raw秘密页没有用于控制暂存，verifier/history没有复制到Ordinary。
原MM双profile和ELF布局不变，Ready v2额外绑定control使用的profile key 2和480-byte上限。

6项Credential调用测试现在逐次断言Snapshot source恰为该Identity页、原descriptor bytes一致、
Start前整页已清零。Snapshot内核失败和非规范success都不Start，并清零仍owned的control页；
取消/Close失败留下模拟provider写入的响应marker，证明没有未经归还证明的擦除。原空库、
Prepared链、hash/来源拒绝、MM Pending和未知raw sentinel测试保留。

kernel新测试构造真实sealed fixture：普通code的两页Snapshot通过，Secret TLS拒绝；另把
普通code尾与Secret TLS页相邻，先证明generic跨页Read成功，再证明Snapshot在第二页拒绝。
Secret页普通Read/Write仍通过。子代理初稿跨到未提交stack页，父代理修正了这个假阳性。
三份lifecycle owner在host默认测试栈溢出，按用户取舍给该测试显式16MiB线程栈，未压单帧
或改变生产内核栈。当前默认cargo test无需额外RUST_MIN_STACK即可通过。

独立审计同时确认一个未解决的端到端问题，按原5.2拆开处理：CredentialRecord payload先经
Native block的BOUNCE_OFFSET payload（原审计误引旧virtio-blk，§161更正），再到raw
BLOCK_READ_BUFFER和TRANSFER_SCRATCH，最后才到Credential
Secret页；raw完整object header还复制到BLOCK_WRITE_BUFFER。现有bounce、raw读写页、transfer
scratch及相关调用栈都是Ordinary；最终Drop清零或下次I/O覆盖不能补回运行中的class保护。
MmDmaPinPlan明确只接受Ordinary，当前Secret bulk例外也只支持Entropy→rng，不能简单把页
标Secret后跳过Device/MM门。子代理提出“保留普通bounce即可”的结论因遗漏同一秘密bytes
在中途存在而未采用；也未采用为此新增业务Secret-read operation或并行registry的建议。
下一切片需沿原storage/bulk/DMA对象确定受签名profile绑定的中转分类与完整quiesce/scrub
路径，再接入Credential；当前DMA拒绝门保持，未声称5.2或十一根启动已完成。

实际Credential重建与完整producer测试通过：ELF 101824 bytes，plan 576 bytes，image 73728
bytes，mapping [2,3,4]，服务栈仍512KiB。PackageRevision为
47cb489ed9fb77b838588d24ed5dec31f843a9deddc330103691289bff8750f4；provenance仍是测试输入，
不代表实际trusted builder roster或签名generation验收。

验证日志：credential-control-tests.log（6项定向）、credential-control-kernel-regression.log
（29项snapshot/current-user-range/Audit等回归）、credential-control-native.log、
credential-control-real-elf.log、credential-control-kernel-check.log（两个kernel binary RV64
检查）。全部在target/下。packaging/shared/system-services全量805项通过，日志
credential-control-full.log；只有原Entropy host二进制12条dead-code warning。kernel回归
及交叉检查保留既有warning，未混入清理。目标rustfmt、OpenSpec strict和diff检查通过，
没有运行部分十一根或QEMU。未归属native_code_closure_corpus删除保持原样，不纳入提交。


## 161. 存储中转统一保护，先闭合block完成后的payload擦除

先更正§160的实现引用：当前Native block使用`virtio_block_core`，不是旧POC的`virtio-blk`。
实际DMA region共8192 bytes，第一页是descriptor/rings/request metadata，第二页从
`BOUNCE_OFFSET=4096`开始，容纳最多4096 bytes payload。原来的秘密中转问题成立，
但不能拿旧DATA_BOUNCE代码作为当前驱动的执行证据。

按用户授权采用以下C4方向，尚未声称这些分类门已实现。raw恢复先扫描物理页，之后才解释
object/domain，所以按业务domain临时决定是否保护读入页已经太晚。原raw读写窗口、transfer
scratch、staging/mutation中的payload和相关调用栈统一使用SystemSecret；block原两页私有
DMA region及调用栈也使用SystemSecret。公开descriptor/control snapshot仍在Ordinary页。
不拆新DMA区、不新增Secret-read operation，也不为逐字节copy可能的spill反复压缩单帧。
Thread/idle沿用户批准的256KiB基线按实际调用链扩容；服务栈同样允许增大。

DMA默认拒绝SystemSecret保留。计划只为原SYSTEM block的DriverPrivateBounce建立exact
machine联合门：同一已签profile/current generation、owner role、DeviceClassBlock、exact
Device与profile key、两页ZeroedPrivate RW/NX、private custodian、namespace、direction和
geometry均须匹配且无alias。原MmDmaPinPlan、receipt以及resume/revalidate继续携带和核对
同一class，不接受caller boolean来开豁免。Credential不直接DMA，转交来的client Buffer
也不能BindDma。设备quiesce、unmap/unpin和D90逐页scrub/quarantine仍走原typed闭包。
这不增加磁盘静态保密或防回滚承诺。

raw到block的读写均采用已有WriteTransferred独占custody。实际机制要求该模式与RW
attachment精确相等，不能把block Write目前的READ attachment解释成它的权限子集。
因此完整C4合同将把Write attachment也改为RW；业务Write仍只读取输入，SYSTEM driver
在独占期间拥有原RW provider映射。这样不用新增ReadTransferred模式或长期Secret共享
例外。interface/Ready、client、machine和kernel导入须随整代一起更新，不能只改profile。
Package/Identity仍按各自已授权的普通响应合同取得业务结果，Credential记录只进入它的
批准Secret窗口；后端页始终保持Secret，不增加通用降级API。实际caller/domain/window
联合来源仍须在接线时验证。

本轮只修明确的完成后残留：`wait_for_completion`返回时，要么已消费exact used entry并
结束唯一queue request，要么reset已完成且原队列重新初始化。成功Read先复制到client，
之后所有返回结果都volatile清零整个payload页，包括DeviceError和完成后revalidate失败。
清理放在ReplyCommit之前。第一页仍有live ring/indices，不能每请求清零整个DMA region；
boot/reset才继续使用原全区清零。前置revalidate失败尚未写入本请求payload，operational
失败走原reset清理；无法证明完成或reset成功的路径继续fail-stop，不抢在设备停下前擦除。

新增CPU边界测试确认整页归零且live transport及前后guard不变；它不模拟硬件完成，也不
代签quiesce。低消耗子代理只读复核全部返回路径及原custody权限相等门，父代理核对实际
Native源并落实改动。system-services全部76项通过，日志`target/block-transit-scrub-full.log`；
定向1项和正式Native block构建也通过，日志`block-transit-scrub-tests.log`与
`block-transit-scrub-native.log`。保留原Entropy host dead-code warning。未运行QEMU。

本轮bounce仍是Ordinary，擦除不能补回运行中的class保护。下一切片继续原5.2的raw/block
classified工件与精确Secret bulk/DMA联合门，十一根一次接线要求不变；不把该局部修复算作
5.2完成。未归属native_code_closure_corpus改动不纳入本轮。


## 162. block classified工件贯穿原MM绑定与DMA pin

本轮沿§161实现block一侧的分类链。原`MmDmaPinPlan::from_system_mm`只收Ordinary，不能
仅删除这个条件就让任意Secret进入DMA；需要在原machine来源仍有效时固定被批准的class，
运行期再和实际mapping/Device比对。后续resident prepare/resume、pin receipt、重复申请及
回收原本已经携带class，因此保留这些机制，没有新增Secret pin种类或回收authority。

boot semantic门从真实StartupData取得Entry，核对原root index/role与image plan。非空DMA
profile一旦涉及Secret栈或DMA mapping，必须是canonical SYSTEM block、exact Entry、唯一
两页DriverPrivateBounce、Bidirectional、原key/预算/deadline；DMA和stack同时Secret，其余
mapping Ordinary。原ZeroedPrivate/RW/NX、zero source、非保留mapping、排序及不重复检查
继续执行。Secret stack但没有DMA profile仍通过这道DMA门，不误拒Entropy/Credential。
两个block DMA预算常量从machine移入shared原合同，machine直接引用；数值未变，没有把
packaging这个dev-dependency带入生产内核，也没有在kernel复制第二份machine预算。

materializer在原capture流程把完整`BootRootMaterializationSource`交给
`MemoryControlDmaProfileBinding`，核对完整profile集合digest、membership、root role与上述
门，再从原image mapping取class。该字段加入原MM Prepared/Active binding，runtime DMA
profile digest推进v2并覆盖它。没有caller提供的“允许Secret”开关或并行授权表。

production pin构造改为只接受该binding与已核验的live DeviceBinding；profile key、kind和
方向直接从binding派生。实际mapping class、整页长度、custodian与workspace必须吻合，
Secret还要求live DeviceClass为Block。MM发布与formal结果重验调用同一构造；原exact
Device ObjectRef、lease/driver epoch/address-space、resident page/source lease和namespace
检查仍在原调用链，未只凭class代替它们。手工Ordinary plan构造仅留在cfg(test) fixture。
子代理曾因`formal_ordinary_*`名字推断这里还有Ordinary class门，父代理核对实际函数后
更正：它们按当前root/operation/profile选路，不检查class，本轮没有为此造第二条入口。

原root ELF转换器根据准确Block Entry选择内部模式，强制原两页DMA声明且不能同时声明
raw bulk。同一linker marker/zero-backed region和stack变为Secret，其它mapping仍Ordinary。
完整block producer再次核对分类；RNG/raw仍用原Ordinary约束。没有新增窗口或classified
兼容工件。block Ready推进v3，绑定原DMA预算及DMA/stack/control三种内存角色的class。
公开Snapshot仍从原Ordinary CONTROL_BYTES发起，payload只经过DMA区、caller窗口和栈。
block本地完成后擦除继续§161的顺序；D90不增加特殊分支。

低消耗子代理实现了boot门与工件机械部分，父代理实现MM/pin链并复核。复核纠正了三处：
生产不能依赖packaging；Secret stack无DMA不能被误拒；工件class反向测试不能写权限低字节
制造parser早退。最终测试只改class高字节，先证明降级DMA/stack、升级原Ordinary zeroed
control页的plan及image仍通用合法，再证明block专用profile门拒绝。还覆盖错root/role/
Entry/key/方向/预算/deadline、重复/额外Secret mapping、class不匹配、非Block live Device、
长度/custodian/workspace漂移、class摘要绑定和原Ordinary捕获。pin测试中的已批准binding
是本层fixture，不冒充实际signed generation的启动证据。

实际Native block ELF与完整producer通过：ELF 79200 bytes，plan 512 bytes，image 57344
bytes，DMA mapping index 3，image object ordinal 15，服务栈64KiB。PackageRevision为
815eb95c90c29872c782e0a7f2400bd38551f5486625596d872e98e8a8fe3c8f。
该producer验证沿用测试provenance，尚不代表完整generation的trusted builder roster已验收。

packaging/shared/system-services全量808项通过，4项真实ELF测试按原规则默认ignored；其中
本轮block实际ELF已单独运行通过。kernel全935项通过；DMA定向27项通过。大型既有host
Device fixture在默认测试栈溢出后，统一以RUST_MIN_STACK=16MiB运行，未改写单帧。
日志均在target/protected-dma-前缀下：full、real-elf、kernel-full、tests、native、kernel-check、
formal-native。保留既有kernel和Entropy host警告。最终正式ELF的调用图证据在stack/目录；
这是提取并执行原formal runner的完整call-depth门，不声称本轮运行了整个formal runner。
45个runtime ROOT全部通过，最深仍231328 bytes/245760-byte运行区；独立bootstrap入口
60816 bytes/65536-byte预算。Thread/idle仍256KiB（运行240KiB、入口余量16KiB），本轮
没有增大生产分配或压缩单帧。目标rustfmt、OpenSpec strict与diff检查均通过。

当前checked七根profile未替换，没有重建部分signed generation或运行QEMU。新的block工件
必须随完整十一根来源重新对账；raw读写窗口、payload暂存/栈、WriteTransferred/RW合同及
Credential→raw Secret联合门继续5.2。5.2/5.6/5.7均保持开放。内核栈继续按用户决策按需
扩大，当前Thread/idle 256KiB基线不视为架构上限。未归属native_code_closure_corpus改动
保持原样，不纳入本轮提交。

## 163. block读写统一独占转交，接口v2（2026-09-10）

继续§161的已授权方向。block Write虽然只读取业务输入，实际WriteTransferred provider
PTE仍为RW，因此descriptor、machine maximum rights、kernel Start/Receive和provider实际
observation必须一致，不能用READ子集伪装RW映射。本轮将原read/write两个独立profile均
设为WriteTransferred，原OperationId 1/2/3/4和LBA/count/offset wire不变。InterfaceId保留
原SOSBLOCK namespace，InterfaceRevision升为2、OperationSetId尾项升为2；没有旧版解码
或运行期兼容分支。原Borrow仍只表示attachment的Invocation寿命，不表示ReadBorrowed。

block Ready v4、raw Ready v3绑定新接口与独占模式；raw还绑定RW rights。完整root producer
重验两个profile的mode，旧只读写窗口拒绝；active checked七根profile不在本轮重生成。
这只是完整十一根替换的构建增量，不把未闭合的Secret bulk提早激活。

raw写页生命周期已从实际Native路径复核。render只在owner拥有原BLOCK_WRITE_BUFFER时
发生，返回的RawStoreAuthoredPage只持offset/digest，不借用output。call_block_once完成
原TakeResult和Close后才允许复用；Close失败升级NonCanonicalSuccess，不能进入业务
重试。runtime只对明确QueueExhausted重试；取消/不可用没有既有写效应时返回错误，有
既有写效应或任何unknown路径仍Fatal。bootstrap原Cancelled重试同样先完成原terminal
收取和Close。没有新增重试队列、cleanup循环或第二枚窗口。

新增/扩展检查覆盖Write RW成功、旧RO拒绝且不占credit、GVA/length/access观察漂移、
terminal release后旧transfer失效，以及read/write旧v1请求和两项ReadBorrowed profile
拒绝。内核已有bulk_mapping_publication_is_multi_page_atomic_and_holds_execution_until_outer_visibility
覆盖WriteTransferred期间owner无PTE、provider RW/NX、abort/terminal归还和外层可见性；
无需为block业务另造一份PTE机制。quiescent_bulk_terminal_selects_exact_live_and_frozen_views
本来就使用WriteTransferred，保留其退出冻结视图检查。

packaging/shared/system-services全量809项通过，4项实际ELF测试默认ignored；block实际ELF
完整producer单独通过，ELF 79336 bytes、plan 512 bytes、image 57344 bytes、DMA mapping
index 3，PackageRevision为72e550b87e169a4be335637a59a56e9dd8f035759871ec03cefa0772b03c68d0。
沿用测试provenance，不等同于完整signed generation信任验证。raw Native ELF构建同样通过。
首轮新增长度漂移fixture误用了非整页2048 bytes，在构造观察时提前拒绝；复核后改为合法
8192 bytes，重跑全量通过，实际抵达adapter的ObservationDrift门。

kernel全935项通过（host RUST_MIN_STACK=16MiB），formal-c3 RV64交叉check与正式Native
内核ELF构建通过。原formal runner完整call-depth段逐字提取执行通过，45个runtime ROOT
最深231328/245760 bytes，独立bootstrap入口仍60816/65536 bytes。Thread/idle实际分配
保持256KiB，内核与服务栈按实际容量需要增大，不为本次合同变化拆单帧。日志位于
 target/block-exclusive- 前缀的full、kernel-full、native-block、native-raw、real-elf、
kernel-check、formal-native与stack.log；调用图输出在target/block-exclusive-stack/。
这是调用栈门证据，不声称本轮运行完整formal runner或QEMU。原有编译警告保留。

raw payload暂存/窗口的Secret分类、Credential→raw exact Secret bulk门继续独立闭合；
5.2/5.6/5.7仍开放。OpenSpec strict、目标文件rustfmt与diff检查通过；未归属的
native_code_closure_corpus改动保持原样，不纳入提交。

## 164. raw物理页与暂存分类，沿原MM转交到block（2026-09-10）

继续§161/163，不按请求domain临时分类。raw恢复会先读整页，transfer scratch保存对象输出，
mutation的receipt/object/claim path保存整页输入；即便之后只解释为metadata，也不能由此
推断原bytes不含秘密。原BLOCK_READ_BUFFER/BLOCK_WRITE_BUFFER保持各一页，原transfer/
mutation暂存合入一个独立NOLOAD RW/NX段，三段与服务栈全部SystemSecret。公开CONTROL/
RECEIVE/RESULT仍Ordinary；walker只保存期待项、key/digest/count，segment ledger和allocation
authoring也不保存object payload，保持原metadata位置。当前ObjectPut staging仍为零页，
不把新scratch当作四domain或staging授权。

RawStoreMutationScratch的EMPTY含source_path_index=u8::MAX，不能从名字推断全零有效。
原static改为MaybeUninit，在唯一Native入口完成类型构造后，才把唯一&mut交给service owner；
原scrub与owner生命周期保留。无新增Buffer、运行期profile或reclaim路径。真实LLVM将该
构造写入原存储，raw_store_main帧7392 bytes；没有手工拆单帧或改变业务算法。

producer只按原RAW_STORE_ENTRY选择RawStore模式，要求原两项一页bulk且无DMA。六个
PT_LOAD由真实ELF和absolute marker对账：RX、R、Ordinary data/control、read、write、scratch。
最后三项必须无文件bytes、RW/NX且不别名，不接受其它Entry带raw profile或旧五段分支。
scratch容量由完整签名plan绑定，允许按实际实现增大，不新造一份运行期页预算。raw Ready
升v4，绑定原WT/RW、操作预算/deadline以及四个Secret用途和Ordinary control；原machine
budget/queue constants移入shared同源定义，数值未变。

boot与完整artifact共用raw storage class检查：read/write/stack及唯一额外private scratch
为Secret，其它mapping为Ordinary。boot窄门还要求canonical raw index/role/Entry、仅直接
依赖block、exact两个有序profile、slot/页数/WT/预算/deadline和block client接口v2/rights/
depth/queue全等。空或部分profile必须进入拒绝门，不能跳过或退回Ordinary路径。

runtime沿原MemoryControl sealed profile与live owner mapping重新核对同一root/Entry/
完整set digest与count、profile selector/预算和block provider Entry/route/interface/opset。
两页均复用原derive_transferred_system_secret_provider_mapping；Secret provider mapping
仍Private，WriteTransferred表示Buffer独占custody，不能把它改成共享Secret内存。
原resident identity、source lease、Endpoint generation、provider StartFact和PTE发布/归还
仍由现有外层与lifecycle共同重验。新增不接受Credential→raw或其它Secret窗口。

实际raw Native ELF及完整producer通过：ELF 522232 bytes、plan 640 bytes、image 753664
bytes，8条最终mapping。read/write各4096 bytes；scratch 172032 bytes（168KiB），file
bytes为0。本轮实际工件用512KiB服务栈、image object ordinal 23；PackageRevision为
4b9939e0bb7db207ddb2081204be4e39014162d162e3796cec142cebee40ef0c。
该检查使用测试provenance，不声称完整signed generation信任或十一根运行已验收。

验证：packaging/shared/system-services全量810项通过，5项真实ELF检查默认ignored，其中
raw实际ELF已独立运行；kernel全937项通过，新增额外Secret mapping拒绝后boot定向再通过。
class负例只改flags高字节，先parse（完整producer测试还validate image），再验证专门门拒绝；
覆盖四类降级、额外Secret、root/role/Entry/依赖、空/部分profile、selector/rights/revision/
mode/预算/alias、live route和Ordinary downgrade。初轮fixture错误已修正：保留ELF的正确
VirtAddr字段；Secret内存share仍Private；旧“第三个zero-file段”负例改成未声明额外段，
并正面验证scratch可扩容。没有修改已有credential/entropy的最终fixture语义。

formal-c3 RV64 check、正式Native内核和原formal runner完整call-depth段通过。45个runtime
ROOT最深231328/245760 bytes；独立bootstrap仍60816/65536。Thread/idle实际分配仍256KiB，
可按后续真实需要增加。本轮另取得raw的314条stack-size记录，最大单帧34448、总和471056
bytes；这不是调用链证明。对该服务ELF运行现有调用图工具，在runtime_native::trap::
validate_round_trip的fa0e编译器表跳转处返回unresolved-indirect，未作许可旁路。完整服务
调用图/初始入口余量及每root实际栈分配继续5.6统一核算；不能由512KiB测试工件或帧总和
宣称正式raw服务栈门通过。

日志在target/raw-secret-前缀下：full、packaging、kernel-full、boot-gate、native、real-elf、
program-headers、service-stack、kernel-check、formal-native和stack.log；kernel调用图在
stack/目录，未闭合的服务图在service-depth/。原有编译警告保留。OpenSpec strict、目标
rustfmt与diff检查通过。当前checked七根profile不重生成，不运行部分signed generation。
Credential→raw Secret门、四domain/staging、实际Package/assembler及十一根联合启动继续，
5.2/5.6/5.7保持开放。未归属native_code_closure_corpus修改保留、不纳入提交。

## 165. Credential双窗口的boot/MM准入（2026-09-10）

沿§158–160/164的原工件接线。Credential读出的记录会含credential payload，所以原raw读取页
保持SystemSecret；Identity返回公开恢复记录，其响应页继续Ordinary，也继续复用为公开
descriptor暂存。两项均为一页RW/NX、WriteTransferred，原key 1/slot 2到raw、key 2/slot 4到
Identity。没有新增页、Buffer类型、操作或运行期profile。Credential仍只直接依赖Entropy(6)
和Identity(8)，raw(5)是Identity的祖先；为了允许这个Endpoint再加一条直接依赖没有必要。

完整producer和boot共用一份Credential布局检查：24页Secret state、Secret raw页、Ordinary
Identity页、Secret stack，其它mapping只能Ordinary且不可写。state从唯一额外Secret private
mapping识别，不能用Entry/startup/TLS/env或窗口别名替代。普通代码与启动段仍合法。
boot从root index或Entry选择专门门，空/部分/额外profile也必须拒绝；完整两项selector、
mode、页数、预算/deadline、两个client的来源/interface/revision/rights/depth/queue全等。
raw queue原值4移到shared由machine引用，不改变已冻结七根profile的数值。

MM沿原Active sealed binding、complete-set digest/count、当前owner mapping和provider route
重验。Credential root 9/role 10/Entry与6|8依赖必须一起匹配；raw profile只接raw Entry，
Identity profile只接Identity Entry，接口revision/opset和live provider Process也一起检查。
raw复用原Secret派生，Identity复用原Ordinary派生；两者底层memory仍Private，独占转交
由Buffer custody表达。class对调不能退回generic分支。原外层的resident/source lease、
Endpoint generation、StartFact、PTE发布和terminal归还检查继续复用；不增加回收旁路。
Credential Ready保持v2，原摘要已经绑定这两类窗口和公开descriptor用途，无需为了新增
校验再造协议版本。raw的role/domain/operation授权仍在原Receive入口先执行；当前四domain
尚未激活，不能用本轮局部准入证明真实服务已运行。

验证：packaging/shared/system-services全量810项通过，5项真实ELF检查默认ignored；kernel
全939项通过。新增boot与MM测试覆盖两profile正例、错class/额外可写、空/部分集合、预算、
角色/Entry/依赖和两种provider路由漂移。boot负例先通过通用plan/handle parser再验证联合门
拒绝；MM私有binding fixture只表示完整集合激活后的输入，不声称signed generation。

真实Credential Native重新构建并经过完整producer：ELF 101792 bytes、plan 576 bytes、image
73728 bytes，state/raw/Identity mapping indices为[2,3,4]，测试工件stack为512KiB。PackageRevision
为7fb4537174f1e2b07ebb16a3c3d980dead22f041e802c3653c6d89582ea64807。使用测试provenance，
不替代完整builder roster和十一根signed/QEMU证明。RV64 formal-c3 check通过。

正式Native内核及原formal runner完整call-depth段通过：45个runtime ROOT最大231328/245760
bytes，bootstrap仍60816/65536。Thread/idle当前256KiB（runtime 240KiB+entry 16KiB）够用，
本轮没有压缩单帧；后续实际需要可以扩大。§164尚未闭合的raw服务间接跳转/各root实际栈
分配仍交5.6，不能把这次内核栈门当作服务调用图证明。

日志保存在target/credential-secret-前缀的full、kernel-full、native、real-elf、kernel-check、
formal-native、stack.log与stack/目录。OpenSpec strict、目标rustfmt和diff检查通过。四domain/
staging、Package/assembler真实服务、十一根联合producer与signed/QEMU及故障回收继续；
5.2/5.4/5.6/5.7仍开放。未归属的native_code_closure_corpus修改保持原样、不纳入提交。

## 166. 完整Native包验证的host/服务共用边界（2026-09-10）

四domain不能先于Package/assembler实际合同填表。当前raw确实只有零页staging；未来四槽
要作为独立typed存储放入原Secret scratch段，不能复用已有transfer/mutation的活跃bytes。
原role/domain/operation授权和同代整体切换要求不变。继续接Package时，先处理一个实际
依赖问题：完整Native ELF、ABI/profile、provenance与package record验证在host packaging中，
服务端尚无可直接使用的同一实现。

本轮采用package-native-core，作为plan模块边界规则的一项具体平台约束裁决。原native_elf、
native_dynamic、native_load、native_attributes、native_profile、package_record六模块整体迁入
no_std+alloc库，host packaging引用它们。shared继续持有wire/view，文件系统、签名工件构建、
选择/装配求解留在host层。这个crate只隔离已有验证算法，无新provider、authority、格式或
运行期模式；原算法/错误语义、ELF限制、完整内容与当前信任检查不变。原测试fixture共用，
只为host NativeLoadPlan现有调用公开两个已有上限和relocation_bindings方法。

原存储回调返回一个跨多次调用的借用，不适合Native服务复用IPC窗口。改为由调用方提供
至少64KiB的private scratch，每次回调只获得request.bytes长的可写slice，复制已经合法归还的
IPC结果并返回原total/copy长度。ObjectVerifier立即检查，再复用同一scratch；不返回窗口引用，
不在core内部申请暂存。读失败、短copy、错total或越界copy长度均停止本次验证；scratch过小
在任何storage callback前拒绝。Package对象和证明仍必须在整个完整验证期间保持immutable，
不能拿这条scratch接口当成全包流式ELF解析或storage claim授权。

alloc只来自原有Vec表，core不定义GlobalAlloc、arena或MM权限。实际Package root消费它时，
仍须接D122的runtime heap及原MM/回收路径，先核算对象、表和暂存的真实资源预算。此次纯
Native验证库的构建不证明allocator或Package Entry/Ready已经可运行；不得为了链接它塞入
旧caller-arena allocator或临时bump heap。内核栈没有变化，不做单帧优化。

验证：package-native-core/packaging/shared/system-services全量811项通过、5项真实ELF专用
检查默认ignored；其中原5项attributes测试随实现迁入core，净新增1项scratch回归。后补
short copy/total漂移后，package_record原10项再次通过。内核依赖回归939项通过。原完整
Native对象/证明、catalog/raw回读、606个持久Write/Flush前缀与current trust撤销检查仍走
同一实现，没有删减原验证条件。独立riscv64gc-unknown-none-elf check与ScriptOS自定义
RV64 target release库构建均通过；后者显式build-std=core,alloc,compiler_builtins。它是
验证库产物，不是Package可启动ELF，不声称实际heap、MM调用、Endpoint或Ready已完成。

日志在target/package-core-{unit,full,record,rv64,native,kernel}.log。OpenSpec strict、目标
rustfmt与diff检查通过。剩余Package原raw读取/journal恢复、当前trust/catalog交付、D122
heap与实际资源预算、assembler、四domain/staging和十一根signed/QEMU继续原目标。未归属
native_code_closure_corpus改动保留，不纳入提交。

## 167. Package原发布journal的服务恢复核心（2026-09-10）

继续5.3，先把原磁盘事实的恢复接进system-services。复用SOSPPJ01和原codec/successor/
reconcile，不新增格式、provider或operation索引。RecoveredJournal保留最多64条完整256-byte
原记录，16KiB root-local存储，不需要heap；容量只是当前资源上限，较长历史返回未完成，
不能删除或截断。实际Package root预算在联合工件接线时统一核算，可以按需要扩大。

恢复从可信raw session给出的store/anchor/Head开始，逐条读完整对象并核对长度、原raw ID、
store、连续sequence、前驱和Prepare/Terminal字段。全部Prepare的caller/token都核对唯一性，
非相邻操作也不能重用。成功前不开放查询，重载首先撤销旧head/lookup观察；
来源错误保留为错误，不能转成缺席。原始bytes可解析成临时view，不额外保存第二份索引。

历史NotPublished保持原字段，后来的同revision发布不改写它。历史Published/Existing则
必须仍对应同revision不可替换的原winner ID和publication sequence，不能因为它不再是
Head就漏查旧索引的丢失或改写。只有当前Head调用原reconcile；Prepare观察到Published或
NotPublished仍是待终结操作，不在RAM中补terminal，也不提供后续写权限。candidate原record、
全部对象/claim及当前trust仍须走§166完整验证，历史发布事实不能恢复当前准入权限。

Ref sequence是实际全局raw anchor generation，不是每Ref独立计数器，也不是journal ordinal。
记录中已经保存的winner/publication sequence必须小于当前Head CAS的generation；连续
journal ordinal不能超过该generation。当前Prepare原索引缺席但后来读到candidate时，该
索引必须晚于Prepare Head CAS。完整恢复继续要求每项当前Ref不超过可信anchor。独占
Package domain在恢复期间不写入，其它domain推进anchor不改变该域的immutable记录；
无须新增全盘snapshot。空Head只表示没有Promote历史，允许原离线catalog已发布包。

原package_publication_durable的observe现在直接消费此服务核心：Head和索引从真实mount
的Ref closure绑定，journal从实际claimed bytes复制；candidate、winner与current trust验证
保留。它仍是host磁盘故障模型，不是已运行的Package Endpoint。实际raw IPC、完整验证
资源预算/D122 heap、catalog服务和Entry/Ready继续5.3；不先造部分十一根generation。

内核栈沿用户要求按实际调用链留足余量，当前Thread/idle为256KiB，需要时连实际分配和
验证门一起扩大。本轮没有单帧压缩，也不以局部服务库构建代替实际服务栈核算。

验证：package-native-core/packaging/shared/system-services全量820项通过，5项真实ELF专用
检查仍默认ignored。新增9项测试分别覆盖原NotPublished后同revision发布、非Head的历史
Published和Existing索引丢失/ID或sequence漂移、跨非相邻操作的token重用、不同caller同token、
64条成功与65条/低预算未完成、Head/object/index来源失败撤销旧查询、原bytes长度/hash/
store/缺页/链跳号，以及anchor和持久先后关系；pending观察保持原Prepare。原606个磁盘
Write/Flush前缀、实际RecoverOpen、完整包/claim/current trust撤销语料通过。独立RV64 no_std
check与ScriptOS自定义target的Native release服务库构建通过；未产生或宣称Package可启动
ELF、allocator、Endpoint或Ready。没有内核运行代码变更，本轮未重跑内核/QEMU门。

日志在target/package-journal-{durable,full,rv64,native}.log。OpenSpec strict、目标rustfmt和
完整diff检查通过。5.3/5.6/5.7继续开放；未归属native_code_closure_corpus修改保持原样，
不纳入提交。

## 168. Package journal的Native raw调用路径（2026-09-10）

沿5.3把§167恢复器接到原raw Endpoint调用。先DescribeSession取得实际store/anchor，再读
固定journal Head，按原对象ID逐条读取完整SOSPPJ01，最后从同一domain核对revision Ref。
业务恢复仍由同一RecoveredJournal处理，不建立RAM published表或另一份history规则。
ReadRef只有原NotFound能形成缺席；坏session/ref正文、inline/body不一致、对象长度/hash/
store错误和provider/transport失败均停止。读取器在Session调用前就撤销旧history观察。

Identity原raw调用的Snapshot→Start→snapshot Close→Wait/TakeResult→invocation Close
移入已有boot_invocation，Identity与Package共用，原顺序和错误语义保持。已Start的调用在
snapshot Close失败后仍尝试收尾；超时只取消并回收原invocation，迟到成功不能重新作为
恢复证据。只有原terminal delivery和必要Close全部成功以后才读取owner页，每次复制在
下一次调用以前结束。Credential的Secret stack仍使用自己的Ordinary控制窗口路径，不能
把这里从Ordinary stack做Snapshot的帮助函数直接接过去。

本段要求调用方交付一个一页Ordinary RW、WriteTransferred/ReturnOnAnyTerminal MM窗口，
journal/Session/Ref都能完整容纳，实际交付仍待Entry/profile接线。ProcessSelf、Clock、raw Endpoint、Buffer与调用期限
由未来Package Entry的sealed合同传入，不从payload、磁盘role或环境变量构造；读取器不
签发这些来源，也不借Identity的槽位充当Package initial table。MM owner/window和本代
Package独占domain授权仍是Entry/联合profile前置。此处只关闭journal读取路径，不固定
完整包验证的bulk大小或未来整个root的预算，不产生占位Entry或Ready。

返回的Session是最初的原始观察，不能当作下一笔mutation的预留号码。恢复期间Package
自身不写入，其它domain可以推进anchor；原Head和不可变索引仍受起始可信anchor约束。
完整Native验证继续需要§166的当前policy、对象/claim和D122 runtime heap，不能为链接
Package root加临时bump heap。catalog、真实Entry/Ready、MM来源与十一根接线继续原任务。
内核栈策略保持按完整调用链扩大，本轮不做单帧优化。

服务库68项测试通过，其中新增7项Package raw脚本检查真实TrapCall解码、完整descriptor、
exact Endpoint Start与terminal事件顺序。覆盖空Head、Published完整原链、pending Prepare
及缺席index、session/ref inline与正文漂移、原object长度/hash/store、Head/index provider
失败与object NotFound、取消后迟到成功、snapshot Close/Take/Close失败时不访问sentinel
owner，以及无效窗口几何/零调用预算在任何trap前拒绝。测试句柄与回执是有类型脚本输入，
不冒充本代已激活的Package Endpoint或MM签发事实。

ScriptOS自定义target的Native服务库构建通过。共用调用路径后的真实Identity ELF重新构建，
并通过原完整producer检查：ELF 158376 bytes、plan 512 bytes、image 131072 bytes、raw mapping
index 3，测试工件stack 256KiB；PackageRevision为
1ce931c0912c87f7b87308c59c13627968ca312d184d4f184f150371a8cf62e5。
其provenance仍为原测试fixture，不证明完整generation信任或服务调用栈门。没有Package
ELF/Ready和部分十一根启动；实际各root栈、D90/D130以及signed/QEMU继续5.6–5.8。

全量package-native-core/packaging/shared/system-services回归827项通过，5项真实ELF专用
测试仍默认ignored（本轮另行显式运行Identity工件检查）。原606个Package磁盘中断组合、
Identity/Credential恢复、当前trust撤销和raw mount/RecoverOpen验证保持通过。OpenSpec
strict、目标rustfmt及diff检查通过。日志在target/package-raw-{unit,native,identity-native,
identity-artifact,full}.log。本轮没有内核运行代码变更，未重跑内核或QEMU门。
5.3/5.6/5.7保持开放；未归属native_code_closure_corpus修改原样保留，不纳入提交。

## 169. Package四槽consumer Entry/Ready（2026-09-10）

沿5.3把§168 journal读取接到独立Package Entry。本切片是Credential式consumer，不是
Identity式provider：四槽ProcessSelf/Clock/raw/MM，无provider Endpoint、无invocation
rules、无Receive。index 7 / role 8。Entry `SOS.PKG.BOOT.v1!`。Ready摘要域
`ScriptOS Package Recovery ReadyContract v1`，只绑定自身role，不绑定assembler或
Identity。一页Ordinary WriteTransferred/ReturnOnAnyTerminal MM窗口；journal恢复仍走
原`package_raw::recover`。空Head仍是合法恢复。失败走pre-Ready ReadyFailed，不擦未归还
窗口。Ready后idle。

Handle、deadline和profile来自sealed Entry，不从payload、环境变量或磁盘role构造。
不新增catalog查询、Promote、D122 heap或占位UserId。C3七根生产路径不变。

linker用独立NOLOAD 4KiB raw页，FileSiz=0 / MemSiz=4096，与普通.data分开的RW PT_LOAD；
RecoveredJournal留在普通.bss。这不是完整root producer，也不写入十一根profile。

验证：`cargo test -p shared --test package_boot --features boot-handoff,raw-store-format,package-format`
3 passed；`cargo test -p scriptos-system-services` 71 passed（新增3项：Pending同deadline
重试/Close失败阻断、错GVA或长度/NotAuthorized、未对齐或零ticks在任何trap前拒绝）；
`cargo test -p packaging --test package_publication` 9 passed，Head键值不变。
Native `scriptos-package` 95240 bytes：RX text、R rodata、RW data、RW raw页
FileSiz=0 MemSiz=4KiB，GNU_STACK无执行。未跑内核或QEMU，未加入C3 formal七根门。

没有Package producer、catalog验证、完整包/current trust或十一根启动。5.3/5.6/5.7保持
开放；未归属native_code_closure_corpus修改原样保留，不纳入提交。

## 170. Package离线producer与Ready bulk槽修正（2026-09-10）

沿Identity §156为Package补独立离线producer。四槽consumer：ProcessSelf/Clock/raw/MM，
无provider Endpoint。index 7 / role 8，StartAfter raw-store（bit 5）。ELF必须导出
`__scriptos_package_read_buffer_start` 的精确一页 Ordinary zero-file-byte RW+NX 窗口。
machine 合同只作为 C4 工件输入写入 `qemu-virt-m1-c3.rs`，不把 Package 加入现行七根
profile，也不改 C3 生产路径。

Ready 摘要的 bulk `endpoint_client_slot` 从 §169 误写的 MM client 改为 raw client。
内核 AcquireBulkBufferWindow 用该槽解析下游 Endpoint（raw-store），不是 MM 调用目标。
Identity/Credential machine profile 同样绑 raw/Identity client。digest 尚未进入任何
signed generation，此修正不需要兼容窗口。

验证：`cargo test -p shared --test package_boot --features boot-handoff,raw-store-format,package-format`
3 passed；`cargo test -p packaging --lib package_` 12 passed / 1 ignored；Identity/
Credential producer 回归 9 passed / 2 ignored。显式 `SCRIPTOS_FORMAL_PACKAGE_ELF` 指向
既有 Native `scriptos-package`（95240 bytes）时 formal 检查通过：raw mapping 3、
Ordinary ZeroedPrivate 4KiB、endpoint_client_slot = raw client。未跑内核或 QEMU，
未加入 C3 formal 七根门。

没有 catalog 验证、D122 heap、Promote、assembler 消费或十一根启动。5.3/5.6/5.7保持
开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 171. Package catalog 发布事实核对（2026-09-10）

5.3 要求 Package 绑定 catalog commitment 与 exact revision 的原发布事实。本切片只
闭合其中不需要 heap、provider 或新 IPC 的部分：调用方提供机器 CatalogBinding 和
已认证 store，对照 catalog 全文；再要求 forest 每个 node 的 PackageRevision 在
已恢复 journal 中存在 Published 或 Existing 终局。Prepare、NotPublished 和空 Head
不能让 nonempty catalog 通过。expected 禁止从本次 bytes 派生。

不在此切片设计 Package 查询协议、assembler 槽位、CatalogBinding 的 runtime 交付
路径，也不把 native-core 的 record/current trust 链进 Native ELF。完整包验证仍
受 D122 heap 约束；Native `scriptos-package` 仍在 journal recover 后 Ready。
`RecoveredJournal::publication` 只返回历史终局，不授权 assembler。

验证：`cargo test -p scriptos-system-services --lib` 79 passed（新增 8 项 catalog
正反例：binding 错 store/commitment、未恢复 journal、空历史、Prepare/NotPublished、
Existing 成功、错 revision）。未跑内核或 QEMU，未加入 C3 formal 七根门。

没有 catalog IPC、machine selector 交付、D122 heap、assembler 消费或十一根启动。
5.3/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 172. Package catalog 只读 receipt wire（2026-09-10）

5.3 要求向同代 assembler 提供绑定 catalog commitment 与 exact revision 的验证结果。
catalog 正文最大 154532 bytes，不能塞进一页既有 IPC Buffer，也不在本切片提前做
D130 sealed cache 或 D122 heap。本切片只固定 Identity §148 同构的只读 receipt：
一项 `DescribeCatalog`，Borrow 一页 Ordinary Buffer，成功正文为独立机器
CatalogBinding 的四项定位加上 forest 每个 node 的 Published/Existing 终局。

不改 §169 四槽 consumer Ready，不加 provider Endpoint、invocation rule 或
assembler 槽位。expected 仍禁止从响应派生；parse 用调用方的 CatalogBinding 重绑。
Prepare/NotPublished 不能编码。完整 catalog 正文、record/current trust、Native
读盘和 assembler 消费继续 5.3/5.5。状态编号沿 Identity recovery，空出 NotFound=3。

验证：`cargo test -p shared --test package_catalog_service` 7 passed；
`cargo test -p shared --test identity_service` 5 passed；
`cargo test -p scriptos-system-services --lib` 81 passed（catalog 10 项，含
receipt 编码/错 expected Binding/Existing 终局）。未跑内核或 QEMU。

没有 Package provider、machine selector 交付、D122 heap、assembler Entry 或
十一根启动。5.3/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，
不纳入提交。

## 173. Package 五槽 provider Entry/Ready（2026-09-10）

§172 固定了 DescribeCatalog receipt，但 Package 仍是四槽 consumer，assembler 没有
可调用的 Endpoint。本切片按 Identity §149：在 ProcessSelf 之后插入 provider 槽，
grant revision 2，Ready 域升 v2。一项 invocation rule 绑定 DESCRIBE_CATALOG、
Borrow 一页 Ordinary Buffer、3200-byte 窗口。Ready 摘要绑定 own 角色 8 与
assembler 角色 11；Native 仍 recover 后 idle，不 Receive。

不在此切片读 catalog 对象、接 CatalogBinding runtime 交付、写 Receive 循环或
assembler 槽位。Invoke right 仍不代表 operation 子集；实际 caller gate 继续
Identity 同款 Receive 授权，尚未接线。C3 七根 profile 与 formal 七根门不变。

验证：`cargo test -p shared --test package_boot --features boot-handoff,raw-store-format,package-format`；
`cargo test -p packaging --lib package_`；`cargo test -p scriptos-system-services --lib package_`。
未跑内核或 QEMU，未加入 C3 formal 七根门。

没有 Native Receive、machine selector 交付、D122 heap、assembler Entry 或
十一根启动。5.3/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，
不纳入提交。

## 174. Package Native Receive 应答 DescribeCatalog（2026-09-10）

§173 把 DescribeCatalog Endpoint 写入 grant table，Native 仍 idle。本切片按
Identity Receive：Wait 后从初始 provider handle 取 envelope，CallerPolicy 只放行
同代 assembler 角色。授权失败 NotAuthorized 且不查 catalog、不写 Buffer。没有
独立 machine CatalogBinding 时对已授权 assembler 回 Unavailable，不把空库或
未读盘当成 Success。绑定后的 Success 仍走原 Describe-then-copy 与 ReplyCommit。

不在此切片读 catalog 对象、发明 CatalogBinding runtime 交付、改 Ready digest
或接 assembler 槽位。C3 七根 profile 与 formal 七根门不变。

验证：`cargo test -p scriptos-system-services --lib` 88 passed（catalog 授权/Unavailable/Success
与 Receive copy/拒绝窗口）；`cargo test -p shared --test package_catalog_service
--features boot-handoff,raw-store-format,package-format` 7 passed。未跑内核或 QEMU，
未加入 C3 formal 七根门。

没有 machine selector 交付、D122 heap、assembler Entry 或十一根启动。
5.3/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 175. Package catalog 对象分页读盘（2026-09-10）

§174 Native 能收 DescribeCatalog，但没有 catalog 字节，已授权 assembler 只能得到
Unavailable。CatalogBinding 的 runtime 交付仍是 5.1 selector 未决项，本切片不发明
argv、环境变量、新 handle 或 kernel ABI。D122 heap 属于 MEM-HEAP-1，不为 154532-byte
上限另造 bump allocator。

本切片按 journal 恢复的同一 raw 路径：一页 Ordinary owner 窗口做 transfer，
ReadObjectRange 按 `expected` 的 ObjectId 与长度分页写入 caller-owned 目的缓冲，
完整拷贝后核 raw ObjectId。`observed_store` 必须先匹配 `expected.store_id`，否则
不发调用。缺对象、错 total/零 copy、坏哈希都是失败，不是空 catalog。读成功后再交给
已有 `verify_published_catalog`。Native 入口仍不持有 CatalogBinding，Receive 继续
Unavailable。

不改 Ready digest、MM page_count、C3 七根 profile 或 assembler 槽位。

验证：`cargo test -p scriptos-system-services --lib` 93 passed（catalog 分页拷贝/跨页、
错 store/短缓冲不发调用、错长度/零 copy/坏哈希/缺对象不是 absence）；未跑内核或 QEMU，
未加入 C3 formal 七根门。

没有 machine selector 交付、assembler Entry、D122 heap 或十一根启动。
5.1/5.3/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 176. assembler DescribeCatalog 客户端（2026-09-10）

§175 能把 catalog 对象读进 caller-owned 缓冲，assembler 仍没有消费 DescribeCatalog
的调用路径。CatalogBinding runtime 交付仍是 5.1 selector 未决项；assembler Entry/
槽位/Ready 会绑定 Package 与 Identity 两个 client 以及 domain 4，本切片不发明那份
合同。D122 heap 与十一根整代仍后置。

本切片按 Credential→Identity 的已定客户端：句柄由调用方传入，一页 Ordinary owner
窗口先暂存 descriptor、Snapshot 后擦除再 Start，TakeResult 后用调用方独立
CatalogBinding 重绑成功 body。expected 从不从响应派生。Unavailable 是合法 provider
答案，即使窗口里有一份看起来合法的 receipt 也不解析成 Success。NotAuthorized 同样
不解析。错 store 的独立 expected 得到 Binding。超时回收同一 invocation。

不改 Package Ready digest、C3 七根 profile，不新增 assembler bin 或 initial handles。

验证：`cargo test -p scriptos-system-services --lib` 98 passed（独立 expected 重绑、
错 Binding、Unavailable/NotAuthorized 不解析、几何错误不发调用、超时回收）；未跑
内核或 QEMU，未加入 C3 formal 七根门。

没有 machine selector 交付、assembler Entry、Identity 消费、D122 heap 或十一根启动。
5.1/5.5/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 177. assembler DescribeRecovery 客户端（2026-09-10）

§176 能消费 Package catalog receipt，assembler 仍没有消费 Identity DescribeRecovery
的调用路径。Identity 规格已规定 assembler 只可 DescribeRecovery、Credential 才可
ResolveCreation；独立 expected_store 不得从响应派生。assembler Entry/槽位/Ready 会
一次绑定 Package、Identity、MM 和 domain 4，本切片不发明那份合同。

本切片按 Credential→Identity 的已定客户端：句柄由调用方传入，一页 Ordinary owner
窗口先暂存 descriptor、Snapshot 后擦除再 Start，TakeResult 后把 104-byte header
拷出再用调用方 expected_store 重绑。空库是 Success（head=None, created_users=0）。
Unavailable 不是空库，即使窗口里有一份看起来合法的 header 也不解析。NotAuthorized
同样不解析。错 store 得到 Binding。超时回收同一 invocation。不发 ResolveCreation。

不改 Identity/Package Ready digest、C3 七根 profile，不新增 assembler bin 或
initial handles。

验证：`cargo test -p scriptos-system-services --lib` 104 passed（空库独立 store
重绑、错 Binding、已占用库只观察不 Resolve、Unavailable/NotAuthorized 不解析、
几何错误不发调用、超时回收）；未跑内核或 QEMU，未加入 C3 formal 七根门。

没有 machine selector 交付、assembler Entry、domain 4 持久输入、D122 heap 或
十一根启动。5.1/5.5/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样
保留，不纳入提交。

## 178. assembler 五槽 consumer Entry/Ready（2026-09-10）

§176/§177 客户端把句柄留给将来的 Entry。Identity/Package/Credential 已经各自固定
Entry 合同；assembler 的来源是已定的 Package+Identity+MM。domain 4 持久格式未定，
本切片不发明 raw 槽或 journal。CatalogBinding/expected_store 仍是 5.1 selector，
Native 不调用那两个客户端。

本切片按 Credential 五槽 consumer：ProcessSelf、Clock、Package、Identity、MM。
两页 Ordinary bulk，profile 分别绑定 Package 与 Identity client 槽，因为同一
owner 窗口不能跨两个 Endpoint。Ready v1 绑定角色 11/8/9、DescribeCatalog 一项、
DescribeRecovery 一项、零 invocation rule。machine intents 写入 C4 路径，不改
C3 七根 profile。Native 核 Entry/角色、获取两页、Ready、idle。

不改 Package/Identity Ready digest，不加 assembler 到 C3 formal 七根门，不做
离线 producer 或十一根 generation。

验证：`cargo test -p shared --test assembler_boot --features boot-handoff,raw-store-format,package-format`
2 passed；`cargo test -p scriptos-system-services --lib` 106 passed（五槽/独立
Ready 预映像、双窗口 Pending 重试、错 GVA 不发调用）；`cargo test -p packaging --lib package_`
12 passed（qemu intents 随 packaging 编译）；host `scriptos-assembler` stub 通过。
未跑 Native ELF/内核/QEMU，未加入 C3 formal 七根门。

没有 machine selector 交付、domain 4、assembler producer、D122 heap 或十一根启动。
5.1/5.5/5.6/5.7 保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 179. assembler 离线 producer（2026-09-10）

§178 固定了五槽 consumer 与两页 Ordinary bulk，但还没有从 ELF 生成可复核的
plan/image/context/handles/provenance。Identity/Credential/Package 已有独立
producer；assembler 的来源是已定的 Package+Identity，domain 4 持久格式未定，
本切片不发明 raw 槽或 journal。

本切片按 Credential producer 的双窗口形状，窗口与栈都是 Ordinary：ELF 必须导出
`__scriptos_assembler_catalog_read_start` 与
`__scriptos_assembler_identity_read_start` 各一页 ZeroedPrivate RW+NX。
StartAfter 为 Package|Identity（mask `1<<7 | 1<<8`）。machine bulk 把 catalog
页绑到 Package client 槽 2、Identity 页绑到 Identity client 槽 3。普通
`.data/.bss` 允许存在，不像 Credential 那样把额外可写当秘密门。不加入 C3
七根 generation，不改 Ready digest。

验证：`cargo test -p packaging --lib assembler_` 6 passed / 1 ignored
（五槽/StartAfter/双 Ordinary bulk、部署元数据不改 package identity、错 class
与错 profile 拒绝、别名/缺符号/非零文件字节/错长度拒绝；额外 Ordinary 可写
页通过，因为 linker 允许 `.data/.bss`）；`package_` 13 passed、`credential_`
5 passed 回归；`cargo test -p shared --test assembler_boot --test package_boot
--features boot-handoff,raw-store-format,package-format` 2+4 passed。
未跑 Native ELF/内核/QEMU，未加入 C3 formal 七根门。

没有 machine selector 交付、domain 4、D122 heap 或十一根启动。5.1/5.5/5.6/5.7
保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 180. assembler 真实 Native ELF 核对（2026-09-10）

§179 producer 只用 fixture ELF。Identity/Credential/Package 都已用真实 Native
ELF 核对窗口形状。assembler linker 与 bin 在 §178 已存在，本切片只构建并交给
同一 producer。

正式 nightly-2026-07-20 / `targets/scriptos-rv64.json` / assembler-linker.ld
release 构建 `scriptos-assembler` 51704 bytes：RX text、R rodata、两页 RW
NOLOAD FileSiz=0 MemSiz=4KiB（`.scriptos.assembler.catalog` 与
`.scriptos.assembler.identity`），GNU_STACK 无执行。无普通 .data LOAD（当前
bin 无数据）。绝对符号 `__scriptos_assembler_catalog_read_start=0x8000`、
`__scriptos_assembler_identity_read_start=0x9000`。

`SCRIPTOS_FORMAL_ASSEMBLER_ELF` 指向该 ELF 时 producer 通过：catalog/identity
mapping 2/3，两页 Ordinary ZeroedPrivate 4KiB，bulk 分别绑 Package client 槽 2
与 Identity client 槽 3。plan 512 bytes，image 36864 bytes。不加入
`verify-formal-abi.sh` C3 七根门。

验证：显式 `SCRIPTOS_FORMAL_ASSEMBLER_ELF` 时
`cargo test -p packaging --lib assembler_root -- --ignored` 1 passed；
`cargo test -p packaging --lib assembler_` 6 passed / 1 ignored。未跑内核或
QEMU。

没有 machine selector 交付、domain 4、D122 heap 或十一根启动。5.1/5.5/5.6/5.7
保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 181. Identity Native raw 页 FileSiz=0（2026-09-10）

§156 真实 Identity ELF 仍把 4KiB owner 页编进 `KEEP(*(.scriptos.identity.read))`
加 `#[link_section]` static，FileSiz=4096。Package §169 已改为 linker
`. += 4K` NOLOAD + `lla`。assembler §178/§180 同一形状。Identity 窗口合同
同样要求 ZeroedPrivate source_bytes=0；本切片只把 Native 页对齐到该合同。

正式 nightly-2026-07-20 / `targets/scriptos-rv64.json` / identity-linker.ld
release 构建 `scriptos-identity` 158704 bytes：RX text、R rodata、RW `.data`
（RecoveredHistory）、一页 RW NOLOAD FileSiz=0 MemSiz=4KiB
（`.scriptos.identity.read`），GNU_STACK 无执行。绝对符号
`__scriptos_identity_read_buffer_start=0x1f000`。bin 用 `lla` 取页，不再
把 4KiB 数组放进 ELF。

`SCRIPTOS_FORMAL_IDENTITY_ELF` 指向该 ELF 时 producer 通过：raw mapping 3，
Ordinary ZeroedPrivate 4KiB，bulk 绑 raw client 槽 3。plan 512 bytes，
image 131072 bytes。不加入 `verify-formal-abi.sh` C3 七根门。

验证：显式 `SCRIPTOS_FORMAL_IDENTITY_ELF` 时
`cargo test -p packaging --lib identity_root -- --ignored` 1 passed；
`cargo test -p packaging --lib identity_` 9 passed / 1 ignored（filter 同时
覆盖 assembler/credential 里含 identity 的回归）。未跑内核或 QEMU。

没有 machine selector 交付、domain 4、D122 heap 或十一根启动。5.1/5.4/5.6/5.7
保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 182. 五槽+Receive 后的 Package 真实 ELF（2026-09-10）

§170 用当时四槽 idle ELF（95240 bytes）核对 producer。之后 §173 改为五槽
provider，§174 接 DescribeCatalog Receive，ELF 正文和 `.data` 都变了。窗口
合同未改：仍要求 `__scriptos_package_read_buffer_start` 的一页 Ordinary
ZeroedPrivate FileSiz=0。本切片只重建当前 Native 并交给同一 producer。

正式 nightly-2026-07-20 / `targets/scriptos-rv64.json` / package-linker.ld
release 构建 `scriptos-package` 112728 bytes：RX text、R rodata、RW `.data`、
一页 RW NOLOAD FileSiz=0 MemSiz=4KiB（`.scriptos.package.read`），GNU_STACK
无执行。绝对符号 `__scriptos_package_read_buffer_start=0x14000`。

`SCRIPTOS_FORMAL_PACKAGE_ELF` 指向该 ELF 时 producer 通过：raw mapping 3，
Ordinary ZeroedPrivate 4KiB，bulk 绑 raw client 槽 3。plan 512 bytes，
image 86016 bytes。不加入 `verify-formal-abi.sh` C3 七根门。

验证：显式 `SCRIPTOS_FORMAL_PACKAGE_ELF` 时
`cargo test -p packaging --lib package_root -- --ignored` 1 passed；
`cargo test -p packaging --lib package_` 13 passed / 1 ignored。未跑内核或
QEMU。Native Receive 仍传 `catalog=None`，已授权 assembler 得 Unavailable。

没有 machine selector 交付、domain 4、D122 heap 或十一根启动。5.1/5.3/5.6/5.7
保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 183. 当前 Credential 真实 Native ELF 核对（2026-09-10）

§159 用当时 Native ELF 核对 producer。之后 Package/Identity/assembler 合同进了
同一 `system_boot` crate，Identity raw 页改为 FileSiz=0。Credential linker/bin
形状未改：96KiB Secret state、raw Secret 页、Identity Ordinary 页，全部 NOLOAD
`. += N`。本切片只重建当前 Native 并交给同一 producer。

正式 nightly-2026-07-20 / `targets/scriptos-rv64.json` / credential-linker.ld
release 构建 `scriptos-credential` 102672 bytes：RX text、R rodata、无普通
`.data` LOAD，三页 RW NOLOAD FileSiz=0（state MemSiz=96KiB @ `0x11000`，raw
4KiB @ `0x29000`，Identity 4KiB @ `0x2a000`），GNU_STACK 无执行。

`SCRIPTOS_FORMAL_CREDENTIAL_ELF` 指向该 ELF 时 producer 通过：mappings 2/3/4
（state Secret、raw Secret、Identity Ordinary），两页 bulk 分别绑 raw client
槽 2 与 Identity client 槽 4。plan 576 bytes，image 73728 bytes。不加入
`verify-formal-abi.sh` C3 七根门。

验证：显式 `SCRIPTOS_FORMAL_CREDENTIAL_ELF` 时
`cargo test -p packaging --lib credential_ -- --ignored` 2 passed；
`cargo test -p packaging --lib credential_` 5 passed / 2 ignored。未跑内核或
QEMU。

没有 machine selector 交付、domain 4、D122 heap 或十一根启动。5.1/5.4/5.6/5.7
保持开放；未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 184. 机械克隆切片已尽（2026-09-10）

对照 tasks §5 与仓库事实：四个新 root 均已有 Entry/Ready、离线 producer，以及
当前 Native ELF 的 FileSiz=0 窗口证据（Identity §181、Package §182、Credential
§183、assembler §180）。DescribeCatalog / DescribeRecovery wire 与 assembler
客户端已在。Native Package Receive 仍传 `catalog=None`；assembler Native 仍
Ready/idle。

此后不再有不需要新架构决策的可验证接线。未采用的旁路：把 CatalogBinding 编进
Package ELF（§140 禁止混入 `package_revision_digest`）；argv/env/假句柄/新 ABI；
预声明 C4 domain 绑定进 C3 Ready（会绑上尚不存在的角色）；156KiB BSS 代替
D122 heap；未定的 domain 4 格式。C3 七根 generation 保持空绑定。

阻塞项仍是 5.1 Native 如何观察 machine CatalogBinding/expected_store、domain 4
持久格式，以及 5.6 四 domain/staging 与 catalog/profile/授权/预算一次闭合。
本轮只记录审计，不改业务代码。

## 185. 十一根 MM 客户表工件输入（2026-09-10）

§184 判定机械克隆已尽。复查后仍有一项已由现有 Native 入口唯一确定、且不需要
新架构决策的投影：四个新 root 只调用 `AcquireBulkBufferWindow`，C3 MM 表前缀
不变。c4-implementation-design 要求 C4 用完整联合表替换，但 5.6 才接入 Ready。

本切片只把 `C4_SYSTEM_ROOT_COUNT = 11` 与 `C4_MM_CLIENT_OPERATIONS` 写入
`system_boot`。C3 前缀共享同一 slice 引用；Package/Identity/Credential/assembler
四项指向与 raw-store/Entropy 相同的 `AcquireBulkBufferWindow` 切片。
`mm_ready_contract_digest` 仍只消费 `C3_MM_CLIENT_OPERATIONS`。不改 PM child
permits、不预声明四 domain、不加四新 root 到 C3 generation。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 12 passed。未跑内核或 QEMU。

selector / domain 4 / 十一根整代仍待架构决策。5.1/5.2/5.6 不勾选。未归属
native_code_closure_corpus 修改原样保留，不纳入提交。

## 186. 十一根 StartAfter 扁表工件输入（2026-09-10）

§185 落地 MM 客户表后，复查仍有一项已由现有 producer 与
c4-implementation-design 唯一确定、且不需要新架构决策的投影：四个新
root 的 StartAfter 分别为 raw-store、raw-store、Entropy|Identity、
Package|Identity；低 bit 展开为 `[0,1,2,2,3,4,5,5,6,8,7,8]`，共 12 条。
生产 flattened edges 仍必须由唯一 profile 派生，本表只作对账工件输入。

本切片把 `PACKAGE/IDENTITY/CREDENTIAL/ASSEMBLER_START_AFTER_MASK`、
`C4_DIRECT_DEPENDENCY_MASKS` 与 `C4_FLATTENED_START_AFTER` 写入
`system_boot`。C3 前缀与现有七根 profile mask `[0,1,2,4,4,8,16]` 对账；
四新 root producer 改引用同一常量。编译期拒绝前向边和边数漂移。不改
PM child permits、不预声明四 domain、不加四新 root 到 C3 generation。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 13 passed；
packaging `package_` 13 passed / 1 ignored，`identity_root` 3/1，
`credential_` 5/2，`assembler_` 6/1，`c3_generation` 7 passed。未跑内核或 QEMU。

selector / domain 4 / 十一根整代仍待架构决策。5.1/5.6 不勾选。未归属
native_code_closure_corpus 修改原样保留，不纳入提交。

## 187. 十一根 object 布局工件输入（2026-09-10）

§186 落地 StartAfter 扁表后，复查仍有一项已由「每 root 四 object + 末尾
kernel pair」与 c4-implementation-design 唯一确定、且不需要新架构决策的
投影：十一根对应 44 个 root objects、kernel 44/45、共 46；image indices
为 `[3,7,11,15,19,23,27,31,35,39,43]`。生产 object 下标仍必须由唯一
profile 派生，本表只作对账工件输入。

本切片把 `C4_OBJECTS_PER_ROOT`、`C4_ROOT_OBJECT_COUNT`、
`C4_KERNEL_PLAN_OBJECT_INDEX`、`C4_KERNEL_IMAGE_OBJECT_INDEX`、
`C4_TOTAL_OBJECT_COUNT` 与 `C4_ROOT_IMAGE_OBJECT_INDICES` 写入
`system_boot`。C3 前缀 image indices `[3,7,11,15,19,23,27]` 与七根
assembler 私有 28/29/30 对账。编译期拒绝与投影值漂移，并核对不超过
`MAX_BOOT_ROOTS/DEPENDENCIES/OBJECTS`。不改 PM child permits、不预声明
四 domain、不加四新 root 到 C3 generation。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 14 passed；
`cargo test -p packaging --lib c3_generation` 7 passed。未跑内核或 QEMU。

selector / domain 4 / 十一根整代仍待架构决策。5.1/5.6 不勾选。未归属
native_code_closure_corpus 修改原样保留，不纳入提交。

## 188. 十一根 PM child permit 槽位工件输入（2026-09-10）

§187 落地 object 布局后，复查仍有一项已由「十个 child permits 由整代账本
产生」与现有 PM 槽位公式唯一确定、且不需要新架构决策的投影：十一根对应
十个 StartPermit（槽 1–10）和时钟槽 11，共 12 个初始句柄。live 七根 PM
仍是六许可 + 时钟槽 7。

本切片把 `C4_PM_LAST_CHILD_PERMIT_SLOT`、`C4_PM_BOOT_CLOCK_SLOT` 与
`C4_PM_INITIAL_HANDLE_COUNT` 写入 `system_boot`。编译期核对 10/11/12、
assembler 末许可下标，以及不超过 `MAX_INITIAL_HANDLE_ENTRIES`。不改
`pm_child_start_permit`、`PM_BOOT_CLOCK_SLOT` 或 qemu-virt-m1-c3 七根
句柄表；四新 root 下标仍返回 None。不预声明四 domain、不加四新 root
到 C3 generation。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 15 passed。未跑内核或 QEMU。

selector / domain 4 / 十一根整代仍待架构决策。5.1/5.6 不勾选。未归属
native_code_closure_corpus 修改原样保留，不纳入提交。

## 189. 四独占 raw domain ID 工件输入（2026-09-10）

§188 落地 PM child permit 槽位后，复查仍有一项已由
`Package→1 / Identity→2 / Credential→3 / assembler→4` 唯一确定、且不需要
新架构决策的投影：四个新 root 的独占 domain 编号。这不是 binding 表：
assembler 的操作子集与持久格式未定，四 domain 必须与 staging 一起进入
Ready，不能预声明进 C3。

本切片把 `PACKAGE/IDENTITY/CREDENTIAL/ASSEMBLER_RAW_STORE_DOMAIN` 与
`C4_RAW_STORE_CLIENT_DOMAINS` 写入 `system_boot`。编译期核对 1/2/3/4
互斥，且数量等于四新 root。`C3_RAW_STORE_BOOT_DOMAIN_BINDINGS` 仍为空，
staging 仍为 0。不发明 assembler raw 槽或 domain 4 格式。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 16 passed。未跑内核或 QEMU。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1/5.2/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 190. 四 domain ID 接到离线 provisioner 与 durable corpus（2026-09-10）

§189 落地四独占 domain ID 后，复查仍有一项已由同一投影唯一确定、且不需要
新架构决策的接线：Package 离线 provisioner 与 Package/Identity/Credential
durable corpus 原先各自写 `RawStoreDomainId::new(1/2/3)`。assembler domain 4
没有真实写入路径，本切片不发明。

`bootstrap_provision` 改为使用 `PACKAGE_RAW_STORE_DOMAIN`；三份 durable
corpus 与 catalog 恢复回读改引用对应常量。不造 `RawStoreBootDomainBinding`
表、不定 staging、不接入 C3 Ready、不加四新 root 到 C3 generation。

验证：`cargo test -p packaging --test bootstrap_catalog --test package_publication_durable --test identity_creation_durable --test credential_enrollment_durable` 5+1+1+1 passed。未跑内核或 QEMU。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1/5.2/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 191. 十一根 plan/context/handles object 下标工件输入（2026-09-10）

§190 接到 provisioner 后，复查仍有一项已由「每 root 四 object」与
c4-implementation-design 唯一确定、且不需要新架构决策的投影：§187 只落地
了 image indices。同一公式还确定 plan `4*i+0`、context `4*i+1`、handles
`4*i+2`。生产 object 下标仍必须由唯一 profile 派生，本表只作对账工件输入。

本切片把 `C4_ROOT_PLAN_OBJECT_INDICES`、`C4_ROOT_CONTEXT_OBJECT_INDICES` 与
`C4_ROOT_HANDLE_OBJECT_INDICES` 写入 `system_boot`，并与已有 image 表共用
同一 helper。C3 前缀 plan/context/handles/image 与七根 assembler 私有
28/29/30 对账。不接入 C3 generation、不改 PM child permits、不预声明四
domain。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 16 passed；
`cargo test -p packaging --lib c3_generation` 7 passed。未跑内核或 QEMU。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 192. 十一根 PM child permit 构造函数工件输入（2026-09-10）

§191 补齐 plan/context/handles 下标后，复查仍有一项已由「十个 child
permits 由整代账本产生」与现有 PM 槽位公式唯一确定、且不需要新架构决策
的投影：§188 只落地了槽位常量。同一公式还确定十个 StartPermit 句柄
（槽 1–10）和时钟句柄（槽 11）。live 七根构造函数仍拒绝四新 root。

本切片把 `c4_pm_child_start_permit` 与 `c4_pm_boot_clock_handle` 写入
`system_boot`。编译期核对七根前缀与 live 句柄相同，四新 root 下标仅 C4
构造函数返回 Some。不改 `pm_child_start_permit`、`PM_BOOT_CLOCK_SLOT`
或 qemu-virt-m1-c3 七根句柄表。不预声明四 domain、不加四新 root 到 C3
generation。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 17 passed。未跑内核或 QEMU。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 193. 十一根 PM initial handle intents 工件输入（2026-09-10）

§192 落地 PM 构造函数后，复查仍有一项已由「十个 child permits 由整代账本
产生」与现有 `PM_INITIAL_HANDLE_INTENTS` 公式唯一确定、且不需要新架构决策
的投影：十一根对应 ProcessSelf、十个 StartPermit（槽 1–10）和时钟槽 11，
共 12 个初始句柄。live 七根表仍是 8 项，时钟槽 7。

本切片把 `C4_PM_INITIAL_HANDLE_INTENTS` 与 `c4_pm_initial_handle_policies`
写入 `qemu-virt-m1-c3`。七根前缀（槽 0–6）与 live intents 相同；槽 7–10
为四新 root StartPermit；时钟 facet 迁到槽 11。live `PM_INITIAL_HANDLE_INTENTS`
与 `build_pm_initial_handle_artifact` 仍为 8 项。不接入 C3 generation、
不预声明四 domain、不加四新 root 到七根 profile。

验证：`cargo test -p packaging --lib c3_system_boot -- c4_pm_initial_handles pm_plan_has_exact` 15 passed / 2 ignored。未跑内核或 QEMU。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 194. 四 raw-store client index/role/domain 配对工件输入（2026-09-10）

§193 落地 PM intents 后，复查仍有一项已由 `Package→1 / Identity→2 /
Credential→3 / assembler→4` 与十一根 roster 唯一确定、且不需要新架构决策
的投影：§189 只落地了四独占 domain ID。同一投影还确定四 client 的 root
index `[7,8,9,10]` 与 role `[8,9,10,11]`。这不是 role→domain 换算，也不
编码 operations 或 staging，因此不是 `RawStoreBootDomainBinding` 表。

本切片把 `C4_RAW_STORE_CLIENT_ROOT_INDICES` 与 `C4_RAW_STORE_CLIENT_ROLE_IDS`
写入 `system_boot`，与已有 `C4_RAW_STORE_CLIENT_DOMAINS` 共用编译期排他与
roster 顺序核对。live `C3_RAW_STORE_BOOT_DOMAIN_BINDINGS` 仍为空。不接入
C3 Ready、不定 staging、不加四新 root 到 C3 generation。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::` 17 passed。未跑内核或 QEMU。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1/5.2/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 195. 对账工件输入已尽（2026-09-10）

§194 落地四 client index/role/domain 配对后，复查 c4-implementation-design
的对账值均已作为工件输入存在，且没有下一项由现有合同唯一确定、又不需要
新架构决策的接线。

已落地且不得替换 live Ready 的输入：`C4_MM_CLIENT_OPERATIONS`、
`C4_FLATTENED_START_AFTER`、46 objects 的 plan/context/handles/image 下标、
十个 PM child permits 及构造函数/intents、四独占 domain ID 及
index/role 配对。四新 root 各有 Entry、离线 producer 与 FileSiz=0
owner 窗口。Package/Identity/Credential 离线写入已引用同一 domain 常量。

明确拒绝的旁路：三 client 读操作合成半张 `RawStoreBootDomainBinding`
（assembler 操作子集未定）；发布 `c4_mm_ready_contract_digest`（MM Ready
domain 是否随十一根 roster 升版未定）；把 C3 assembler 私有 30-object
布局改接到 C4 下标表；把 CatalogBinding 写进 ELF/`package_revision_digest`/
argv/env；发明 domain 4 journal 或 156KiB BSS。

selector / domain 4 持久格式 / 十一根整代仍待架构决策。5.1–5.9 不勾选。
本切片无业务代码。未跑内核或 QEMU。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 196. StartupData v2 BootRoot provisioning codec（2026-09-10）

按 `c4-provisioning-decision-2026-09-10.md` 先做 selector：Startup ABI 升至
revision 2，生产 parser/encoder 一起迁移，不保留 v1 兼容分支。magic 仍为
`SOSSTRT1`，header 仍 128 字节；原 offset 120–127 保留位改为显式
`provisioning_kind:u32`、`provisioning_offset:u16`、`provisioning_bytes:u16`。
argv_count=0 与 NoEnvironment 保持。CatalogBinding 增加 104-byte canonical
编码，作为 Package/assembler 尾区前缀，不是 handle。

generic `StartupDataView` 只检查 kind/放置/已知 kind 的长度公式，不把“有此
字段”当成 BootRoot 权威。Package typed view 再解析 CatalogBinding 与
provenance-trust preimage（epoch、1..=8 把严格递增 key）；assembler typed
view 只解析 CatalogBinding。C3 七根继续走 `encode_no_environment_startup_data`
的明确缺席区。Package/assembler 的 typed encoder 已存在，本切片不改
`root_elf`、Native bin、Ready 时机或 catalog journal。不编入 ELF，不混入
PackageRevision / Ready digest / execution context。C3 exact-seven profile
快照仍记录 `startup_abi_revision: 1`，待下次 formal 七根重建再对账。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- startup_abi::` 5 passed；
`bootstrap_catalog:: boot_root::` 20 passed；`cargo test -p packaging --lib boot_root::` 4 passed；
`runtime-native --lib` 11 passed；package/assembler/identity/credential/root_elf producer 测试通过。
未跑内核或 QEMU。5.1/5.5/5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 197. Package/assembler producer 写入 typed StartupData selector（2026-09-10）

按裁决第 1 项把独立 machine CatalogBinding 写入 StartupData，不编入 ELF。
`build_package_root_artifact` 接受 CatalogBinding 与 provenance-key roster，
编码 Package kind（CatalogBinding ‖ provenance-trust preimage）；
`build_assembler_root_artifact` 接受 CatalogBinding，编码 assembler kind。
`root_elf` 只写入调用方已编码 bytes 并核 kind；缺席/错 kind 拒绝。工件重验
逐项对照独立输入。错 binding 改变 image，不改变 PackageRevision。C3 七根与
Identity/Credential/Entropy 仍写明确缺席并在重验中 require_absent。本切片
不改 Native 消费、Ready 时机或 catalog journal。

验证：`cargo test -p packaging --lib root_elf::` 16 passed（1 ignored）；
`package_root::` 4 passed；`assembler_root::` 5 passed；identity/credential/
entropy/c3_system_boot producer 回归通过。未跑内核或 QEMU。5.1 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 198. Native Package/assembler 消费 typed selector（2026-09-10）

Native 先核 BootRoot/Entry，再从 StartupContext 读有界 typed view。
`package_runtime::boot_selector` 与 `assembler_runtime::boot_selector` 检查
EntryContract、argv_count=0、NoEnvironment，再解析本 kind。缺席、错 kind、
错 Entry 为 AbiRevisionMismatch。assembler 的 expected_store 取
`binding.store_id`，不另增可漂移的 store 字段。Identity/Credential Native
要求明确缺席。DescribeCatalog 仍走 catalog=None/Unavailable；Ready 仍在
journal 恢复或 acquire_windows 之后，catalog journal 偏离未改。不进入
domain 4 或十一根整代。

验证：`cargo test -p scriptos-system-services --lib package_runtime::` 8 passed；
`assembler_runtime::` 3 passed；`cargo test -p packaging --lib package_root::`
与 `assembler_root::` 回归通过。未跑 Native ELF 或 QEMU。5.1 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 199. catalog receipt 走 revision Ref，Describe 窗口两页（2026-09-10）

按 2026-09-10 裁决修正 catalog 发布事实偏离，不是新架构。发布事实来自独立
machine CatalogBinding、真实 revision Ref、winner record ID 与 Ref sequence；
服务 journal 只恢复 Promote 历史。`verify_published_catalog` 接受
`observed_revision` 查找，不再读取 journal terminal；缺席、零 winner 或
0/`u64::MAX` sequence 为 Unpublished。receipt 保持 128-byte header；节点行
72 字节（revision[32]+winner[32]+sequence u64），最多 64 行 / 4736 字节。
Describe 窗口预留两页 Ordinary（8192）；assembler catalog mapping/profile/
linker/acquire 为 2 页，Identity 仍 1 页。Package ReadyContract v3 与 grant
revision 3 绑定新 observation 上限与 invocation IO；assembler ReadyContract
v2 与 grant revision 2 绑定 catalog 两页。Native Package 仍 `catalog=None`
/ Unavailable；Ready 仍在 journal recover / acquire_windows 之后。不进入
domain 4 或十一根整代。

验证：`cargo test -p shared --features boot-handoff,raw-store-format,package-format --test package_catalog_service --test package_boot --test assembler_boot` 13 passed；
`cargo test -p scriptos-system-services --lib -- package_catalog::` 11 passed；
`assembler_catalog::` 5；`package_runtime::` 8；`assembler_runtime::` 3；
`package_raw::` 11；`cargo test -p packaging --lib -- root_elf::` 16 passed
（1 ignored）；`assembler_root::` 5 passed（1 ignored）；`package_root::` 4
passed（1 ignored）。未跑 Native ELF 或 QEMU。5.1 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 200. Native Package Ready 前绑定 catalog（2026-09-10）

按 2026-09-10 裁决修正 Package 提前 Ready 偏离，不是新架构。Entry 读 selector
后仍 recover journal（空 Head 合法），再 `bind_published_catalog`：沿 §175 一页
owner 窗口分页读 catalog 到与 RecoveredJournal 相同的 BSS caller-owned 目的地
（`bootstrap_catalog::MAX_BYTES`），对 forest 每个 PackageRevision 做独立
`ReadRef(revision_ref_key)`，再 `verify_published_catalog`。空 journal 不能否定
离线 catalog；缺 Ref 为 Unpublished/ReadyFailed；raw 失败不是 absence。成功后
才 `boot_root_ready`，Receive 传 `Some((expected, &verified))`。这不是 D122 heap，
也不是 assembler 域禁止的 156KiB 静态 BSS 全文缓存；5.6 必须把该 BSS MemSiz
计入 resident。assembler Ready 仍在 acquire_windows 之后。不进入 domain 4 或
十一根整代。

验证：`cargo test -p scriptos-system-services --lib -- package_raw::` 14 passed
（含 empty-journal bind、missing Ref=Unpublished、ref source failure≠Unpublished）；
`package_runtime::` 8 passed；`package_catalog::` 11 passed。未跑 Native ELF 或
QEMU。5.1 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 201. domain 4 BootstrapPreparationRecord codec（2026-09-10）

按 2026-09-10 裁决开始 domain 4，不是新架构。shared 无分配 codec
`bootstrap_preparation`：128-byte header + 原 SOSBCAT1，magic SOSBPR01，
revision 1，上限 154660。header 写入原 CatalogBinding；parse 经
`check_catalog` 重算 catalog 语法、raw ObjectId 与 commitment。workspace
count 只能为 1。Head 键为 BLAKE3(`ScriptOS Bootstrap Preparation Head v1\0`)，
只在 assembler domain 4 解释。record 对象身份是全文 RawObjectId，不新增
PreparationId，也不做 journal。codec 不观察独立 store、不写 raw、不移动
assembler Ready。规格见
`docs/interfaces/storage-formats/bootstrap-preparation-record-v1.0.md`。

验证：`cargo test -p shared --features boot-handoff,package-format --lib bootstrap_preparation::`
5 passed（roundtrip、Head 键、record id≠catalog id、坏 header=Format、
binding/grammar 分离、encode 失败不写）；`bootstrap_catalog::` 8 passed。
未跑 Native ELF 或 QEMU。5.5 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 202. domain 4 Head 恢复核心（2026-09-10）

按 2026-09-10 裁决继续 domain 4，不是新架构。`assembler_preparation::recover`
从已认证 session store、独立 Head 观察和对象回调恢复一份
`BootstrapPreparationRecord`。空 Head 是 Ok(None)，不读对象，孤立对象不是
准备事实。source 失败、缺对象、不完整拷贝和损坏 record 都不能当空库。
record raw ObjectId 必须等于 Head 所点对象；record CatalogBinding.store_id
必须等于 session store；selector expected_store 必须等于 session store。
结构合法但 catalog 不是当前 selector 时仍返回 record，由调用方重建并以
exact CAS 替换 Head。caller-owned destination，不分配、不加 156KiB BSS、
不移动 assembler Ready、不扩 raw client 槽。

验证：`cargo test -p scriptos-system-services --lib -- assembler_preparation::`
10 passed。未跑 Native ELF 或 QEMU。5.5 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 203. assembler 独立 raw client 与一页 Ordinary 窗口（2026-09-10）

按 2026-09-10 裁决扩 assembler 工件合同，不是新架构。第六槽是 raw-store
client，不能把 domain 4 操作借到 Package/Identity 槽上。槽序为 Process、Clock、
Package、Identity、Raw、MM。grant revision 3，ReadyContract v3 封入 raw 接口、
九项操作子集（无 ReleaseObject）、第三份 Ordinary WriteTransferred 窗口
（1 页，profile key 3，绑 raw client 槽 4）以及 domain 4 record/Head 键尺寸。
StartAfter 仍是 Package+Identity：Credential 同样经传递拿到 raw 句柄，十二条
边的对账值不变。linker 增加 `.scriptos.assembler.raw` 4K NOLOAD；producer 与
fixture 核三份 mapping。Native 获取三窗后仍 Ready/idle，不调用 recover、不写
ObjectPut、不加 156KiB BSS。

验证：`cargo test -p shared --features boot-handoff,package-format --test assembler_boot`
2 passed；`cargo test -p scriptos-system-services --lib -- assembler_runtime::`
3 passed；`cargo test -p packaging --lib -- assembler` 9 passed / 1 ignored
（formal ELF）。未跑 Native ELF 或 QEMU。5.5 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 204. assembler raw client 接到 Head 恢复（2026-09-10）

按 2026-09-10 裁决把 §203 独立 raw 槽接到 §202 recover，不是新架构。
`assembler_raw` 复用 `boot_invocation::raw_call` 与 assembler 六槽句柄：先
DescribeSession，再 ReadRef `BootstrapPreparationHead`（NotFound 是缺席），
然后把 Head 命名的完整对象经一页 Ordinary 窗口分页写入 caller-owned
destination，交给 `assembler_preparation::recover`。空 Head 不读对象；source、
缺对象、错 expected_store 都不能当空库。不发明 156KiB BSS，不写 ObjectPut，
不移动 Native Ready。

验证：`cargo test -p scriptos-system-services --lib -- assembler_raw::`
6 passed；同 crate `assembler_` 32 passed。未跑 Native ELF 或 QEMU。5.5 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 205. Package 有界 ReadCatalogRange（2026-09-10）

按 2026-09-10 裁决在同一 Package catalog 接口增加有界 `ReadCatalogRange`，
不是新架构，也不另开接口。DescribeCatalog 仍只给 receipt；Range 只复制本
provider 已绑定 catalog 的字节范围，不接受 raw object ID，不跨 domain。
descriptor 三字 `catalog_offset/requested_bytes/buffer_offset`，成功 inline
`[catalog_total, copied]`，`requested_bytes` 上限 8192。未绑定 catalog 是
Unavailable；offset 越界是 InvalidRequest。Package 与 assembler grant
revision 4、ReadyContract v4，assembler 操作子集为 Describe+Range。assembler
客户端经已有两页 Ordinary catalog 窗口分页写入 caller-owned 目的地，组装后
`check_catalog` 重绑独立 expected。不加 156KiB BSS，不移动 Native Ready。

验证：`cargo test -p shared --features boot-handoff,package-format --test package_catalog_service --test package_boot --test assembler_boot`
16 passed；`cargo test -p scriptos-system-services --lib -- package_catalog:: package_runtime:: assembler_catalog::`
30 passed（含后续 Receive Range 拷贝一项）；`cargo test -p packaging --lib -- assembler package_root`
13 passed / 2 ignored（formal ELF）。未跑 Native ELF 或 QEMU。5.5 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 206. assembler domain 4 ObjectPut + Head RefCAS（2026-09-10）

按 2026-09-10 裁决用独立 raw client 持久一份 immutable BootstrapPreparationRecord，
再对 observed Head 做 exact RefCAS。Head 已指向相同 object id 时复用。孤立对象
不是准备事实。写失败 Abort；CAS Conflict 与未知写效果 fail-stop，不能当空库。
operation id 从认证 session 的 `anchor_generation` checked 加一取号，Commit 的
新 anchor 再加一作为 CAS 号，不硬编码 1/2。Commit/Abort/DescribeCapacity 无
descriptor，`boot_invocation::raw_call` 对这些请求跳过 Snapshot，仍 reap
invocation。一页 Ordinary 窗口分页写入，不加 156KiB BSS。Native Entry 仍三窗后
Ready/idle，不调用 persist。不移动 Ready，不切十一根整代。

验证：`cargo test -p scriptos-system-services --lib -- assembler_raw::`
14 passed；同 crate `assembler_raw:: identity_raw:: package_raw::` 35 passed
（共享 raw_call 的 Identity/Package 读路径未回归）。未跑 Native ELF 或 QEMU。
5.5 不勾选。未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 207. Native assembler Ready 移到完整准备成功之后（2026-09-10）

按 2026-09-10 裁决修正 assembler 提前 Ready 偏离，不是新架构。Entry 读
selector、核对角色、获取三窗之后调用 `assembler_prepare`：Identity
DescribeRecovery、domain-4 Head recover、ReadCatalogRange、encode 当前
catalog 为 BootstrapPreparationRecord、persist。成功才 `boot_root_ready`。
Identity Unavailable、catalog 未绑定、写失败和 CAS Conflict 都是 ReadyFailed。
匹配当前 selector 也不从旧 record 恢复 Ready。caller-owned 目的地是栈上
`MAX_BYTES`（154660），Ready/idle 前释放，不加 156KiB BSS。grant 5 /
ReadyContract v5。`encode_in_place` 把 header 写在已就位的 catalog 前面，
避免第二份全文缓冲。不切十一根整代。

验证：`cargo test -p shared --features package-format --lib -- bootstrap_preparation::`
6 passed；`cargo test -p shared --features boot-handoff --test assembler_boot`
2 passed；`cargo test -p scriptos-system-services --lib -- assembler_`
48 passed（含 prepare 空 Head put+CAS、匹配 Head 复用、Identity Unavailable
不 recover、短目的地不 trap）；`cargo test -p packaging --lib -- assembler_root::`
5 passed / 1 ignored。正式 nightly-2026-07-20 / `targets/scriptos-rv64.json` /
assembler-linker.ld release 构建 `scriptos-assembler` 107144 bytes：RX text、
R rodata、三页 RW NOLOAD（8KiB catalog + 4KiB Identity + 4KiB raw，FileSiz=0），
GNU_STACK 无执行，无 156KiB BSS LOAD。未跑 QEMU。5.5 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 208. C4 四 domain binding 与四 staging 工件输入（2026-09-10）

按 2026-09-10 裁决把四个独占 domain 与四个 ObjectPut staging slot 写成同一
raw generation 的完整工件输入，不是新架构。assembler 操作子集已在 §203/§206
固定，因此不再是 §195 拒绝的“三 client 读操作半张表”。

`C4_RAW_STORE_BOOT_DOMAIN_BINDINGS` 按 roster 顺序绑定 role `[8,9,10,11]`
与 domain `[1,2,3,4]`。Package/Identity/Credential 沿各自 Ready 的三项读取；
assembler 沿 `ASSEMBLER_RAW_OPERATIONS` 九项，不含 ReleaseObject。staging
4 slot / 256 页（每 slot 64 页）。编译期核对 canonical、binding 数等于
slot 数。live `C3_RAW_STORE_BOOT_DOMAIN_BINDINGS` 仍为空；
`raw_store_ready_contract_digest` 仍哈希该空表。不发布 C4 raw/MM Ready
digest，不改 Native raw-store Receive，不接入 C3 generation，不切十一根。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::`
17 passed。未跑 Native ELF 或 QEMU。5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 209. C4 machine-policy digest v5 哈希 CatalogBinding（2026-09-10）

按 2026-09-10 selector 裁决，CatalogBinding 进入 machine generation canonical
输入/摘要。这不是新架构。live C3 仍为 `SOS.boot-machine-policy.v4\0`，
`MachineGenerationManifest` 不含 catalog，以免改冻结的七根证据。

`C4_BOOT_MACHINE_POLICY_DIGEST_DOMAIN` 为 v5。`c4_canonical_machine_policy_digest`
在原 v4 字段顺序之后哈希 104-byte CatalogBinding canonical bytes。错 binding
改变摘要。不发明 machine-source CatalogBinding 常量（真实 catalog 仍由独立
provisioning 输入在 5.6 固定）。不发布 C4 raw/MM Ready digest，不接入 C3
generation，不切十一根。

验证：`cargo test -p shared --features machine-generation --lib -- machine_generation::`
10 passed。未跑 Native ELF 或 QEMU。5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 210. C4 MM v6 / raw v5 Ready digest 工件输入（2026-09-10）

按 2026-09-10 裁决，Ready 语义变化修订 contract 版本，由同一完整 profile
派生。§195 因 MM Ready domain 是否随十一根 roster 升版未定而拒绝发布
digest；四 domain/staging 与 assembler 操作子集现已固定，升版不再是新
架构。live C3 仍用原 domain，以免改冻结的七根证据。

`C4_MM_READY_CONTRACT_DOMAIN` 为 v6，`c4_mm_ready_contract_digest` 哈希
十一根 `QEMU_VIRT_M1_ROOT_ROLE_IDS` 与 `C4_MM_CLIENT_OPERATIONS`。
`C4_RAW_STORE_READY_CONTRACT_DOMAIN` 为 v5，`c4_raw_store_ready_contract_digest`
哈希 `C4_RAW_STORE_BOOT_DOMAIN_BINDINGS` 与 256 页 staging。仅 domain
升版、表不变也会改变摘要。live `mm_ready_contract_digest` /
`raw_store_ready_contract_digest` 仍为 v5/v4 与七根空表。不改 Native
Receive，不接入 C3 generation，不切十一根。

验证：`cargo test -p shared --lib --features boot-handoff,raw-store-format,package-format -- system_boot::`
17 passed。未跑 Native ELF 或 QEMU。5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 211. C4 PM grant revision 3 与十二槽 handle plan（2026-09-10）

按 2026-09-10 裁决，PM 十个 child permit 属于整代联合切换的授权表。§193
已落地 `C4_PM_INITIAL_HANDLE_INTENTS`，但 grant_policy_revision 仍只有 live
C3 的 2。十二槽表与时钟槽 11 是 grant 语义变化，不是 PM Ready 变化
（Ready digest 仍只哈希 v1 domain）。live C3 仍用 revision 2 与八槽表，
以免改冻结的七根证据。

`C4_PM_GRANT_POLICY_REVISION` 为 3。`encode_initial_handle_plan` 编码
`C4_PM_INITIAL_HANDLE_INTENTS` 得到 12 项、十 child permit、时钟槽 11；
grant revision 进入 plan digest。live `build_pm_root_artifact` 仍为
revision 2 / 八槽。不改 Native PM，不接入 C3 generation，不切十一根。

验证：`cargo test -p packaging --lib -- c3_system_boot::tests::c4_pm_initial_handles`
1 passed。未跑 Native ELF 或 QEMU。5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 212. 独立 C4 PM producer 接到十二槽 grant 表（2026-09-10）

按 2026-09-10 裁决，允许独立 producer；live C3 七根证据冻结。§211 已能
编码十二槽 plan，但 `build_pm_root_artifact` 仍只走 grant 2 / 八槽，
`machine_boot_root_profile` 也不会接受 C4 表。

`build_c4_pm_root_artifact` 使用 `C4_PM_GRANT_POLICY_REVISION` 与
`C4_PM_INITIAL_HANDLE_INTENTS`，Ready 仍为 v1，因此同 ELF 的
PackageRevision 与 live C3 PM 相同。`c4_pm_machine_boot_root_profile`
核对十二槽与 grant 3；live `machine_boot_root_profile` 拒绝该工件，
反向亦然，避免 C4 PM 误入 exact-seven assembly。不改 Native PM，
不接入 C3 generation，不切十一根。

验证：`cargo test -p packaging --lib -- c3_system_boot::tests::c4_pm`
2 passed。未跑 Native ELF 或 QEMU。5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 213. 独立 C4 MM producer 接到 Ready v6（2026-09-10）

按 2026-09-10 裁决，允许独立 producer；Ready 语义变化修订 contract 版本。
§210 已发布 `c4_mm_ready_contract_digest`（v6，哈希十一根 roster），live
`build_mm_root_artifact` 仍走 v5。MM handle 表与 grant revision 4 不变。

`build_c4_mm_root_artifact` 使用同一 live MM 句柄表，但 Ready v6，因此
handle plan digest 与 live 相同，PackageRevision 不同。
`c4_mm_machine_boot_root_profile` 核对 v6；live `machine_boot_root_profile`
拒绝该工件，反向亦然，避免 C4 MM 误入 exact-seven assembly。不改 Native
MM，不接入 C3 generation，不切十一根。

验证：`cargo test -p packaging --lib -- c3_system_boot::tests::c4_mm`
1 passed。live `pm_and_mm` 与 `c4_pm` 3 passed。未跑 Native ELF 或 QEMU。
5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 214. 独立 C4 raw producer 接到 Ready v5（2026-09-10）

按 2026-09-10 裁决，允许独立 producer；Ready 语义变化修订 contract 版本。
§210 已发布 `c4_raw_store_ready_contract_digest`（v5，哈希四 domain binding
与 256 页 staging），live `build_raw_store_root_artifact` 仍走 v4 空表。
raw handle 表与 grant revision 2 不变。

`build_c4_raw_store_root_artifact` 使用同一 live raw 句柄表与双 bulk 窗口，
但 Ready v5，因此 handle plan digest 与 live 相同，PackageRevision 不同。
`c4_raw_store_machine_boot_root_profile` 核对 v5；live
`machine_boot_root_profile` 拒绝该工件，反向亦然，避免 C4 raw 误入
exact-seven assembly。不改 Native Receive，不接入 C3 generation，不切十一根。

验证：`cargo test -p packaging --lib -- c3_system_boot::tests::c4_raw`
1 passed。live `ordinary_driver_and_raw_store` 与 `c4_mm` 2 passed。未跑
Native ELF 或 QEMU。5.6 不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 215. C4 十一根 profile 接到独立工件与 CatalogBinding（2026-09-10）

按 2026-09-10 裁决，允许独立 ELF/producer；catalog/profile 是整代前闭合项。
§212–§214 已有 C4 PM/MM/raw producer，四新 root 独立 producer 已带 StartupData
CatalogBinding，但 live `emit_exact_seven_profile_source` / `manifest()` 仍只
接受七根。

`c4_root_profiles` 按 C4 根表顺序投影十一根：PM/MM/raw 走 C4 profile 方法，
其余走各自 live profile；核对 `QEMU_VIRT_M1_ROOT_ROLE_IDS`、
`C4_DIRECT_DEPENDENCY_MASKS`（12 StartAfter）、`C4_ROOT_IMAGE_OBJECT_INDICES`，
并要求独立 CatalogBinding 与 Package/assembler 一致。v5 machine-policy digest
哈希该十一根 profile 与 CatalogBinding；live v4 `manifest().policy_digest()`
不变。live PM 与错 binding 不能进入 C4 profile。不把 generated source 写入
exact-seven 模块，不签 BootBundle，不改 `PRODUCTION_LAUNCH_AUTHORITIES`。

验证：`cargo test -p packaging --lib -- c4_profile::` 3 passed。live
`c3_profile::tests::exact_seven` 1 passed。未跑 Native ELF 或 QEMU。5.6
不勾选。
未归属 native_code_closure_corpus 修改原样保留，不纳入提交。

## 216. Review：Startup ABI v2 的 ordinary Native 回归闭环（2026-09-12）

§196 已把共享 StartupData codec 硬切到 revision 2，但 ordinary Native requirement、
EntryContract 测试输入和真实 ELF/manifest corpus 仍声明 revision 1。扩大回归后共
18 个 test target 失败；旧 corpus 会在 ABI/EntryContract 检查处提前返回，后面的
catalog、provenance、publication 和 closure 测试也就失去了有效输入。

按原“不保留 v1 decoder”的决定修复：`NativeAbiId` 与 ABI requirement 正文/摘要域
同步改为 v2，kernel ABI 仍为 6，Startup ABI 为 2。RV64 target、loader 和 cache 的
语义未变，保留各自 ID。ordinary EntryContract 的 header 检查和真实 consumer 要求
provisioning 明确缺席；结构合法的 assembler selector 不能混入 ordinary entry。
旧 Startup ABI 和旧 NativeAbiId 继续作为拒绝用例。

真实 corpus 由原 builder 重建，没有修改 ELF 字节冒充编译。native-content 在两个新
目录分别构建，14 份 self 文件逐字相同；native-closure 构建一次，完整和 sectionless
变体都过当前 self/profile/provenance gate。test signer 与 boot signing 分开，记录
实际 source/command/toolchain 输入并重签 detached observations，更新 README 的
文件长度与 SHA256。只保留公钥，临时私钥已删除。source-content 是构建时的明确快照，
不声称它覆盖本轮后续所有源码编辑或完整 hermetic host。

验证（含 §217 改动）：

- `RUST_MIN_STACK=33554432 rustup run stable cargo test -p shared --features machine-generation,raw-store-format,package-format -p scriptos-system-services -p packaging -p runtime-native --tests --no-fail-fast`：69 个 target，963 passed / 0 failed / 7 ignored。此 shell 实际使用 Cargo 1.88.0 与 Homebrew rustc 1.97.1。
- `RUST_MIN_STACK=33554432 rustup run stable cargo test -p sos-kernel --lib`：939 passed。
- 原 `native-content/run-startup.py` 使用真实 linked consumer/provider，在 QEMU 上完成 13 项检查：两个 provider、六个 entry 拒绝、两次 exit 意外返回、三个 harness 自身负例。新增旧 header revision 和结构合法 BootRoot provisioning 拒绝；旧 a2 revision 也继续拒绝。timeout 不算成功。

该 QEMU harness 只有 M-mode trap observer 与 U-mode 指令边界，不安装 ScriptOS MM
映射、不执行 StartCommit/D90；不能用它代替十一根启动证据。C3 七根历史 profile 的
revision 1 快照按 §196 保持冻结，本轮没有重新生成或宣称通过 C3 formal 整代门。
5.1/5.6 仍不勾选。

## 217. assembler 消费本代 receipt 后再持久化（2026-09-12）

review §207 的实际调用序列发现：Entry 只调用 Identity、Head recover、catalog Range
和 persist，已有 `DescribeCatalog` 客户端从未被调用。这样只能核对正文 binding，
没有消费本代 Package 给出的 exact revision 观察。测试先按正确调用序列失败，再修复
`assembler_prepare::prepare_with`：

1. Identity DescribeRecovery 成功后恢复实际 domain-4 Head。
2. 调用 DescribeCatalog，沿原 terminal/close 路径取得 receipt 并核独立 CatalogBinding。
3. Range 直接写进 record header 后的原 caller-owned 空间，完整核长度/ObjectId/commitment。
4. 比较 receipt 与正文的 action/node 数量，以及 forest 顺序下每个 exact PackageRevision；
   一致后才编码 record、ObjectPut/Head RefCAS。匹配旧 Head 也重做本代观察。

receipt Unavailable、错 binding、错 revision、错 node 数量均在持久化前失败；测试检查
真实 TrapCall 顺序、没有后续 raw mutation、当前 invocation 已收尾。此处沿用已定
Ready v5/grant 5 的原语义，不新增 receipt 格式、缓存、authority 或 D122 heap。

原 Entry 把 154660-byte 目的地放进永不返回的主函数中的代码块，源代码作用域不能证明
Ready/idle 时 SP 已释放。现在由 `#[inline(never)] prepare_inputs` 返回函数持有。
真实 RV64 ELF 的 `.stack_sizes` 为：主函数 640 bytes，`prepare_inputs` 154752 bytes，
其直接 preparation callee 10064 bytes；反汇编显示 helper 在 0x552..0x56c 完整恢复 SP
并返回，主函数 0x29a 调用 helper、0x2cc 才调用 Ready。这个检查证明栈生命周期，
不把单帧大小当作完整调用深度证明，也不以此缩小 256KiB 栈预算。

验证：preparation 5 项测试通过（其中负例测试含上述 4 个场景）；host/kernel 总回归见
§216。固定 `nightly-2026-07-20`、原 `targets/scriptos-rv64.json`、build-std core 和
compiler_builtins、原 immediate-abort/PIE/RO dynamic/assembler linker flags，增加
`-Z emit-stack-sizes` 后构建真实 ELF。独立 `formal_assembler_elf_is_checked_when_explicitly_supplied`
通过：ELF 115736 bytes、plan 576 bytes、image 77824 bytes，catalog/Identity/raw 三个
LOAD 的 FileSiz=0、MemSiz 分别为 8192/4096/4096；producer 使用测试 provenance，
不代表 machine trust 或十一根 Ready。ELF SHA256：
`bcb05c49ac39e412800abd9efbc44363fa3068bd5ccdc3ceb1b40cd6fa25781a`。

本轮构建记录、ELF/反汇编/stack sizes、测试日志位于忽略目录
`target/review-2026-09-12/`。只清理本轮创建的重复 Native 编译缓存与测试私钥，保留
review 前的工作区 diff 和证据；清理后该目录约 6.4MiB，磁盘剩余约 87GiB。
`check-architecture-debt.sh` 无增长，OpenSpec strict 校验通过。
5.5/5.6 仍不勾选，未运行十一根 generation。

本轮发现的其余问题按原任务拆开处理：

- **5.3 / Ready 前置门**：Package Native 只取得 selector.binding，未使用交付的 trust
  roster；`bind_published_catalog` 仅核 catalog 与 revision Ref 存在，没有读取 winner
  PackageRecord、claims 和完整对象/证明做 current trust 验证。独立 receipt 的弱语义
  已明确，但仍不能满足最终 C4 Ready；下一步沿原 package-native-core + raw 路径闭合，
  heap 前置遵循 D122，不新增 published 表代替真实内容。
- **5.5 / Head 恢复绑定**：`prepare_with` 丢弃恢复结果，`persist_with` 又读一次 Head，
  CAS 对比的是第二次观察。如果两次观察之间 Head 改变，后者指向的 record 未经恢复
  核验便可能被覆盖。独占单写者的正常路径不证明该故障边界；后续单独把恢复时的 exact
  Head ID/sequence 传到提交门，并用 Head 改变/损坏用例验证不得继续写入。
- **5.5、5.8 / unknown fail-stop**：`put_object` 在 WriteObjectChunk transport/terminal
  错误后仍调用 Abort，且忽略 Abort 结果；此时原写效果或 custody 可能未知。后续独立
  区分已知拒绝与未知效果，未知只收尾原调用后 fail-stop，补迟到成功、close 失败和
  reboot/staging 恢复证据。现有“provider 明确 Unavailable 后 Abort”测试不能覆盖它。
- **5.6 / 独立 trust 输入与整代资源门**：`c4_root_profiles` 只对照独立 CatalogBinding，
  尚未对照 Package StartupData trust preimage 与 manifest 的独立 trust policy。
  四 domain/staging、Native MM/PM/raw 实际接线、完整调用深度及资源预算仍须联合核对。
- **5.1、5.8 / 回归门**：ordinary、Identity、Credential 已检查 provisioning 缺席，
  live C3 七根 Native Entry 自身还未补齐同类显式拒绝。已有 boot/producer 检查不能
  代替各 Entry 的负例。用户原 `native_code_closure_corpus.rs` 移除了若干
  NativeLoadPlanProjection seal/key 断言，本轮保持该修改；其覆盖责任须在原测试层
  单独对账，963 passed 不能证明已删除断言覆盖的行为。

## 218. domain 4 恢复 Head 绑定与未知效果 fail-stop（2026-09-12）

继续 §217 拆出的 5.5 持久化问题。依据原 2026-09-10 domain 4 裁决与
`persistent-raw-store.md` 的 transaction/receipt/RecoveredOpen 语义；没有新的架构选择。
唯一准备事实仍是本 domain 的 Head Ref，ObjectPut 只产生 immutable object/claim。

`prepare_with` 保留完整恢复成功的 Head ID/sequence，缺席仍是 `None`，原 destination
随后才能改写为本代 catalog。`persist_with` 接收这个原值，先核本次 session/anchor，
再重读 Head；出现、消失、换 ID 或仅 sequence 变化都返回 `HeadChanged`，不能进入
复用或 ObjectPut。CAS 继续带恢复时的 exact 原值，因此写入期间若再变化，只能由原
CAS 拒绝，不能把新观察滚成第二个基线。复用既有 tuple/错误枚举，不新增 Head token、
registry 或持久格式。测试先复现“恢复为空、后来同一目标 record 出现便被当成功复用”，
修复后服务管线和 raw 客户端两层都拒绝该路径。

ObjectPut 错误按实际证据处理：`raw_call` 出错、结果提取/关闭失败或 progress 不一致时，
只返回失败，不再调用 Abort。迟到 Success 仍不能恢复业务。正常 terminal/close 后的
canonical provider 拒绝允许尝试一次原 operation Abort，但 Abort 的错误必须上报；
不能丢弃 unknown 后仍只返回原 Unavailable。Commit/CAS 原有的未知效果停止边界保持，
没有同代重试或自动重新取号。Ready v5/grant 5 的验证义务未变，修复不改它们的版本。

TrapCall 故障语料绑定到具体 Begin/Write/Commit/CAS request，在该 invocation 的 Wait、
TakeResult、snapshot close（有 descriptor 时）和 invocation close 注入故障。超时分支
仍交付迟到成功 envelope，验证只取消/回收同一次调用，且没有后续 raw mutation；另测
错 stream progress、非 canonical provider/transport 结果，以及 Abort 自身超时。原
canonical Write Unavailable → Abort 路径保持。未知效果相关的 3 个新测试先失败，修复后
通过，故障不是只在 DescribeSession 上注入。

新增 `packaging/tests/bootstrap_preparation_durable.rs` 复用原 raw COW writer/mount/
claimed object verifier，并调用实际 `assembler_preparation::recover`：

- 空 Head 与完整 ObjectPut 的孤立 record 均返回无准备事实，不能扫描 Object tree 代替 Head。
- 旧有效 Head 到新 catalog record 的 ObjectPut + exact CAS 共 17 个 Write/Flush 事件；
  18 个切点各枚举未 flush 写入丢失/已落盘，形成 36 个独立镜像。每份从真实 bytes mount，
  完成原 RecoveredOpen 事务后再恢复，只接受旧或新完整 record 的 exact ID/sequence。
  结果为 33 个旧值、3 个新值；任何 mount/recover failure 或空 Head 都使测试失败。
- 原 raw claim/object 本身有效、但 preparation catalog commitment 损坏的 Head 返回
  recovery error，不能变为空库。最终 Head 又从真实 claim/object tree 读回全文核对。

低消耗 subagent 只实现这个独立测试文件；主线复核后收紧了切点检查，删除“任意 mount
失败也算允许结果”的分支，并补 exact sequence、坏 preparation 和 RecoveredOpen
验证。临时镜像仅用于 formatter 的原输出，读入后立即删除；各测试使用独立文件名，
不依赖并行线程取得不同时间戳。中断镜像不落盘保存。该测试重放的是原计划的 Write/Flush
事件，不声称执行了 Native IPC、实际设备 I/O、运行期 staging 或 QEMU。

验证：

- `rustup run stable cargo test -p scriptos-system-services --lib`：149 passed。
- `rustup run stable cargo test -p packaging --test bootstrap_preparation_durable -- --nocapture`：3 passed，36 个中断观察全部通过。
- 固定 `nightly-2026-07-20` 和原 assembler linker/PIE/immediate-abort/build-std flags，带 `-Z emit-stack-sizes` 的真实 RV64 build 通过；显式 ELF producer 测试 1 passed。
- 新 ELF 120088 bytes，plan 576、image 81920；三个窗口仍为 FileSiz=0，MemSiz=8192/4096/4096。主函数/返回 helper/preparation 帧分别为 640/154752/10704 bytes；完整调用深度仍须在 5.6 联合验证。ELF SHA256 为 `36f11fe434799da0c146fad9a28b30da668a6c53fc23a03ad5b6d58f76e4f68f`。
- 目标 rustfmt、diff、OpenSpec strict 与 architecture debt 检查通过。Native 缓存已清理，本轮累计证据目录约 7.4MiB，磁盘剩余约 86GiB。

§217 的 Head 绑定和 unknown fail-stop 代码问题已修复；其余 Package 完整验证、独立
trust 输入以及真实四 domain/staging/D90 故障门继续原任务。5.5/5.6/5.8 不勾选，不运行
未闭合的十一根 generation。后续回到 5.3 的完整包/claim/record/current trust 前置门，
不再用已通过的独立工件代替它。

## 219. Package 完整验证依赖：D122 heap H1 基线（2026-09-12）

回到 5.3 后核对 `package-native-core`、Package Native Entry/raw adapter、runtime-native
与原 MM operation 面：完整验证已共用 `no_std + alloc` 核心，实际 Native allocator 和
anonymous MM backing 尚未接通。依照 D122、`memory-service.md` §2.19.4 与原
MEM-HEAP-1 H1→H2→H3/H4 顺序推进，不需要新的架构选择。这是本窗口 NATIVE-1 的
真实依赖；Package 的完整 record/claims/current trust 与十一根 Ready 门保持开放。

先检查 `mem` 的整个实现、测试和两个现有消费者（legacy service allocator、ramfs），
在替换算法前完成 H1。原实现的三项问题由校正后的同一组测试复现：foreign Heap 指针
会改写另一 arena 的 header/payload；live payload 内的伪 header 会被当成 allocation；
2×64KiB arena 的第2049次 class-16 分配与首个仍 live block 重叠，原因是 u16 游标不能
表示65536。旧实现为14 passed/3 failed，修复后这17项全部通过。

释放现先做整数 checked range/alignment 检查，再从该已分配 span 的起点按完整 block
边界定位。非 canonical header、越过当前 bump、已回收 page 和 absorbed large header
拒绝后不写状态。free-list 读取/复用前核 exact free block；large coalesce 和最后一次
free 的 page recycle 在修改前验证完整输入链，循环不能无限运行。没有新增 allocator
registry、旁路权限或公用 HeapHandle。

page 游标改为u32；不足两个page的unified模式按整个arena跟踪live block，修复
64KiB之后的block漏记而可能提前recycle的问题。高端large分配舍弃arena尾部不足
16 bytes的空间，保持alignment；超出header可表示范围的请求返回None。新增七项
对抗测试覆盖不可解引用地址、坏header字段、坏small/large link与环、page重用及large
合并后的旧header、长度边界与unified span尾部仍live的block。

原16-byte header中记录requested，`Stats`给出current requested/实际allocated payload、
各自peak和live block数。allocated包含class rounding与unsplit large reuse，不含header。
三项基线测试核对rounding、真正的大块复用、free/OOM/invalid free记账，固定seed的
2000-step混合trace，以及无bump余量时的分离large空洞。trace的requested总和与payload
sentinel独立检查；capacity从stats delta观察后验证累计释放一致性，不把它称为第二套
容量权威。碎片峰值逐时刻计算，不能把不同时间的两个peak相减。

Homebrew rustc 1.97.1、aarch64-apple-darwin、release构建的一次host基线：

| 指标 | 实测 |
|---|---:|
| alloc 样本数；p50/p99/p999 | 1147；125/1167/4417 ns |
| free 样本数；p50/p99/p999 | 853；125/667/3125 ns |
| requested / allocated peak | 176557 / 254240 bytes |
| 最大瞬时内部浪费 / 最大瞬时比例 | 149827 bytes / 62.59% |
| 分离空洞的空闲payload / 最大可分配payload | 16384 / 2048 bytes |
| 该空洞状态的external fragmentation | 87.5% |

时延只包围allocator调用，不设机器相关绝对阈值。这组数字保留原prototype的实际
碎片和遍历成本，用于后续H2比较，不表示Native延迟或MM commitment/resident/extent账。

验证：`cargo test -p mem` debug 27项、release安全与基线检查通过；
`cargo test -p fs -p sos-services --lib` 为15+32项通过。固定
`nightly-2026-07-20`、显式RUSTC的`cargo check -p mem --target riscv64gc-unknown-none-elf
--locked`通过，仅证明allocator core的RV64 no_std编译。未新增正式Native消费者或改变
冻结的C3 generation；没有把它当作真实MM/QEMU/D90证据。

H1仍以可写header解释block边界，合法格式的恶意metadata伪造和地址重用后的stale ABA
并未解决。H2必须在同一crate替换为class-exclusive page、三list、out-of-band descriptor/
bitmap/generation/cookie、OwnerEpoch和有界队列；随后接原MM慢路径及回收门。当前不把
caller arena或扩大BSS送入Package来代替这些前置，5.3/5.6保持未完成。

OpenSpec strict、目标rustfmt/diff与architecture-debt检查通过。证据在忽略目录
`target/review-2026-09-12/`：`mem-h1-before-corrected.log`记录旧实现复现，
`mem-debug.log`/`mem-release-final.log`记录最终27项，`mem-release-baseline-1.log`
保留上表对应的首轮优化基线。只清理本轮旧实现复现的临时rlib/测试二进制；保留原源码
快照和可复用缓存。累计证据约7.5MiB，最后一次观察磁盘剩余约81GiB；仓库target约3.0GiB。

## 220. D122 H2 page-local core 与原消费者迁移（2026-09-12）

按§219之后的原H2顺序，在同一个`mem` crate替换旧算法。没有另保留mixed-class或
in-band-header兼容路径，没有为Package放入临时BSS heap。H3/H4依赖的实际MM backing
与Package完整验证仍未闭合，当前继续tasks 5.3，不签十一根generation。

每个64KiB page只服务一个class，descriptor由独立`&mut [Page]`控制区提供。Heap创建时
检查page alignment、尺寸和control/arena不重叠，原地初始化；不依赖alloc，不递归申请
metadata。range-first之后检查descriptor、slot alignment、live/pending bitmap和
generation/cookie，用户bytes前不再存在allocation header。free link是页内index编码，
绑定page cookie和slot，不能直接驱动任意地址解引用。

每页有allocation/local-deferred/atomic-remote三list。每次新batch最多初始化32个slot，
本地free进入local，batch耗尽才复用。remote publication使用Release/CAS，不改owner
队列或requested/allocated账；owner每次collection最多处理32项，再更新available/full/
empty-retained的bitmap队列。full candidate每次最多看两个，跨调用轮转。当前API以
`&mut Heap`串行访问，实际Thread并发、owner-exit/takeover、large remote free和全heap
并发通知仍属H5，不能据此宣布多hart安全或完整per-Thread frontend。

large使用独立连续page range；释放后可分给更小range或class page，不再整块吞掉旧
unsplit free block。换class/range时generation递增且不可回绕，cookie绑定owner和
不可变布局。large分配先核全部待复用页的empty bitmap、旧descriptor与generation，
large释放先核全部tail；任一预检失败前序页也不变。测试覆盖坏empty descriptor与
generation耗尽时零部分分配、坏tail时零部分释放。

H1修复前后的源码/日志留在忽略证据目录。H2替换其旧header/混合页假设，新的26项测试
分别为4项内部状态/事务、12项公开API、7项损坏输入和3项计量/固定workload。覆盖
4096个class16槽填满不回绕、各class隔页、local延迟复用、remote重复free/上限/收集记账、
OwnerEpoch错误、slot伪header、损坏或移植编码link、完整64页mask与容量溢出、large tail/
range切分及OOM保持live数据。cookie不是MAC，metadata隔离也不是对进程任意写入的完整
防护；地址重用后的通用stale ABA、安全seed/随机reuse/quarantine/guard仍按D122/H6。

原1KiB large阈值与64KiB range结合后，中等对象造成明显浪费。依据D122允许的profile
调优，将class延伸到32KiB（23个class）。两次使用相同2000-step命令生成器：每一步无论
分配结果都消费相同字段，不因OOM改变后续请求。32页arena的对照如下：

| profile | 成功分配 / OOM | requested peak | allocated peak | 最大瞬时内部浪费比例 |
|---|---:|---:|---:|---:|
| large阈值1KiB | 1049 / 45 | 166944 | 1385280 | 95.86% |
| large阈值32KiB | 1094 / 0 | 227048 | 278368 | 27.08% |

同样命令在4页arena中仍有269次OOM，不隐藏class-exclusive page带来的容量压力。
基线逐步独立计算requested及按profile规定的capacity，核对current/peak，并检查所有
live payload与区间不重叠。八页分离空洞另测external fragmentation 75%。host时延只包围
alloc/free，p50/p99/p999保存在日志，不设绝对阈值，也不作Native延迟承诺。

每页control实际为9304 bytes，Heap控制结构832 bytes；32页控制区为297728 bytes。
这些内存不隐藏在payload统计中，H3/5.6须对其commitment、初始Wired状态和资源预算一起
核对。当前控制表按最大slot数保留requested和bitmap，后续优化只能以真实workload证据
推进；没有为了缩小表而重新把allocation身份塞回用户可写header。

两个原消费者已适配：

- legacy service allocator保持18页可用arena，另有独立静态CONTROL和不足64KiB的对齐
  余量。macOS linker实测会把BSS声明对齐降到16KiB，因此改为显式算出64KiB窗口，没有
  放宽Page对齐要求。其owner/seed只表示串行bootstrap backend，不是正式Native身份/熵。
- ramfs的8KiB内容区不再使用Native heap，直接按原inode的offset/length找有界first-gap；
  写入先取得新span、复制后更新node，unlink清node即释放span。容量保持8KiB，新增hole
  复用、失败保持原bytes/len/mtime、满容量边界测试。未改其它旧VFS生命周期语义。

验证：`cargo test -p mem` debug和release共26项通过；
`cargo test -p fs -p sos-services --lib` 为18+32项通过。固定`nightly-2026-07-20`、
显式RUSTC、`riscv64gc-unknown-none-elf` release core构建通过；rlib `.stack_sizes`中
Heap::new为112、alloc为144、assign为80、prepare_reuse为32 bytes，其余已发出函数
不超过128 bytes。这只证明当前core codegen的单帧，没有签发完整调用深度或最终
ScriptOS Native ELF/Ready/启动证据。

低消耗子任务仅处理ramfs适配、公开API测试和只读复核；主线检查了实现、补足控制状态/
损坏/固定workload证据，并收紧large复用的全段预检。下一步是H3/H4实际MM四类慢路径和
回收事务，随后回到Package完整record/claims/current trust；H5/H6不以当前串行证据代签。

OpenSpec strict、目标格式/diff和architecture-debt门通过。证据仍集中在忽略目录
`target/review-2026-09-12/`：`h2-profile-1024.log`/`h2-profile-32768.log`是profile
对照，`h2-debug-final.log`/`h2-release-final.log`是最终core回归，`h2-libs-final.log`
是消费者回归，`h2-rv64.log`及`h2-rv64-stack-sizes.txt`是交叉构建/单帧观察。复用原
host缓存，新增RV64缓存约1.2MiB；累计review证据约7.6MiB，仓库target约3.1GiB。
最后一次磁盘观察剩余约68GiB，未删除其它任务缓存或重新生成整盘镜像。

## 221. H3 前置审计与 MM 核心归属迁移（2026-09-12）

本轮沿D122 H3/H4核对真实调用路径，没有新增heap handle或匿名wire operation。
现有`memory-manager.rs::serve_system_memory`只分发SystemMemory revision 1的device
Reserve/Release与AcquirePinnedDmaWindow/AcquireBulkBufferWindow；`mm_registry`只为
这些请求保存boot root、runtime layout和profile事实。MemoryControl v3也只有对应的
六项layout/buffer机制。预声明Ordinary Buffer窗口不是匿名heap reservation。

`sos-services::mm_core`原来持有四态commitment、逐页anonymous物化和stack frontier，
但只是host模型。kernel的真实`MappingRecord/MemoryObjectId`、ResidentPageAuthority
install/attachment/scrub机制，并未与它组成Native匿名内存事务。该核心的本地u64
object/operation和resident binding不能直接充当kernel locator、持久journal或backing
receipt；boot resident gateway也不能未经运行期授权就作为H3后门。

先完成同一前置核心的迁移和错误闭环：

- `mm_core.rs`原子迁入`crates/system-services/src/`，保留既有四态/匿名/栈算法。
  删除legacy模块出口及其唯一layout-core依赖，不保留re-export、不增加crate。
  kernel原跨cratestack/fault host测试改用`scriptos_system_services::mm_core`，
  对SYSTEM服务的依赖仍仅在dev-dependencies，不进入production kernel依赖图。
- 审查发现`commit_materialization`在零resident binding、错object等验证失败时会消费
  prepare token；`abort_materialization`在错ledger时也会丢失它。page仍pending，
  resident/commitment账保留，后续fault只得到Coalesced，原调用方却无法再完成或回滚。
  现在错误返回携带同一个move-only token，成功才消费；stack wrapper逐层交还，
  错误不推进frontier或清pending growth。没有通过重造token或自动猜测install失败来补救。
- 新增4项回归：非法binding后exact token重试；错object/ledger后返回原authority
  回滚；stack增长失败保留frontier与三账、abort后新operation可成功；range尾页状态
  或额度错误不留下已commit前缀。原10项模型测试随迁移保留，MM核心合计14项。

验证口径：

- `cargo test -p scriptos-system-services --lib mm_core`：14 passed。
- `RUST_MIN_STACK=33554432 cargo test -p sos-kernel -p scriptos-system-services -p sos-services --lib`：
  163+939+22=1124 passed。首次遗漏已有的大型host fixture栈设置，默认测试栈在
  `failed_production_materialization_keeps_transaction_until_exact_terminal_retry`溢出；
  采用此前§216相同32MiB host口径后通过。未增加生产Thread/entry/bootstrap/HS栈。
- 固定`nightly-2026-07-20`并显式`RUSTC`执行`cargo check -p scriptos-system-services
  --lib --target riscv64gc-unknown-none-elf --release --locked`通过。这是no_std
  library检查，不是正式ScriptOS Native ELF、完整调用深度、QEMU或Ready证据。
  该nightly对原`AtomicU64::fetch_update`给出3处弃用提示，本轮未混入API更新。
- architecture-debt不增加，目标rustfmt、diff与OpenSpec strict通过。

下一步仍是MM-2/PAGER-2的exact caller/object/mapping registry及运行期
commitment/backing/journal组合事务，随后接H3四类操作和H4关闭链。真实Preserve
admission、运行期resident/scrub gateway、全范围PTE/TLB/attachment回收与同OperationId
恢复都尚未完成。Package正式heap/current trust完整验证与tasks 5.3继续未勾选。
本轮不修改冻结C3 profile，也不签发十一根generation。

证据日志保存在忽略目录`target/review-2026-09-12/`的`h3-mm-core.log`、
`h3-libs.log`（默认host栈失败）、`h3-libs-final.log`、`h3-rv64.log`、
`h3-debt.log`、`h3-openspec.log`。构建结束后删除本仓库约3.1GiB的
`target/debug/incremental`再生缓存，保留已有artifacts与review证据；target降至约1.4GiB，
review约8.0MiB，磁盘最后观察约54GiB可用。其他项目的构建与缓存未改动。

## 222. 匿名预留前置路径的永久 guard 投影修复（2026-09-12）

继续审查H3将复用的动态MappingRecord/FaultAuthority路径，发现原
`KernelMappingView::from_initial_record`丢弃了两侧永久guard。其重叠检查只看data
range，后续动态view能占用已有mapping的guard；view/set摘要也没有绑定这两项事实。
先加入回归，原实现两项失败，确认问题后修复同一投影，没有另建reservation authority。

现在view保留`guard_low_size/guard_high_size`，exact record匹配与initial/current/
dynamic摘要都包含二者；两个内部hash domain升为v2。占用范围先检查整页对齐、
加减溢出和canonical地址，再用data+双侧guard排斥重叠，Active/Reserved遵守同一规则。
fault查找、派发和PTE安装仍只命中data，guard不会变成pager增长请求。相邻完整区间
允许共存，撤销后的新epoch仍保留原guard。没有修改Native wire revision。

五项新增测试覆盖已有双侧guard、新view自身guard覆盖data/guard、非法range、
record及两类摘要漂移，以及动态Reserved安装/撤销/复用。验证结果：

- `CARGO_INCREMENTAL=0 RUST_MIN_STACK=33554432 cargo test -p sos-kernel --lib`：
  944 passed。32MiB只用于既有大型host fixture，生产栈不变。
- 固定`nightly-2026-07-20`并显式RUSTC，generic RV64 release检查通过；随后使用
  `targets/scriptos-rv64.json`、重建PIC core/compiler_builtins和正式linker构建实际
  `sos-kernel-formal-c3`。ELF为2225760 bytes，SHA-256为
  `07d3c4dfa089a7ca5b76c6c85c85fe09a3edd5e3dcf30bc591b291cbd6df5714`。
- 从现有`verify-formal-abi.sh`提取并原样运行该ELF的kernel工件检查：入口prefix、
  runtime预算anchors、trap/uaccess/restore/terminal/idle切栈边界均通过。没有重建
  七根或boot ELF，未把这一局部检查称为整套formal/raw/QEMU门。
- 同一ELF的真实反汇编与2101条stack-size记录进入原call-graph/call-depth工具；
  extractor及五个depth fixture先通过。45个runtime roots全部通过，最深为
  `formal_progress_generation_exit_rust`的231376 bytes；bootstrap `_start`为
  60816 bytes。保持runtime240KiB、entry16KiB、bootstrap64KiB预算。这次证据是
  完整kernel调用图及其汇编边界，不用最大的200064-byte单帧代签调用深度。

剩余依赖单独留在MM-2/PAGER-2：动态ordinary view与lifecycle LayoutWindow、初始
保留区、device/bulk投影及实际PTE空洞的联合准入仍需闭合。当前guard排斥只覆盖
FaultAuthority持有的view集合，不把它当全部MM registry或runtime MemoryControl授权。
Native匿名请求、Preserve commitment、运行期backing/scrub、journal和H4释放链继续；
H3及tasks 5.3不勾选，不签发十一根generation。

architecture-debt、目标格式/diff与OpenSpec strict通过。证据集中在忽略目录
`target/review-2026-09-12/`的`h3-guard-*`文件；最终ELF另存为
`h3-guard-sos-kernel-formal-c3.elf`，call-depth子目录保留提取脚本、报告和无损压缩
的完整反汇编/graph输入。校验ELF副本SHA-256后删除本轮约160MiB交叉构建缓存，
全程关闭增量编译；target约1.7GiB，累计review证据约16MiB，磁盘约61GiB可用。
没有生成整盘镜像或清理其它项目。

## 223. 动态 view 与 device/bulk 投影的联合准入（2026-09-12）

沿§222继续审查H3将复用的动态预留入口。原`prepare_dynamic_view_install_mutation`
只重验fault token并取得AddressSpace mutation lease，没有核对sealed LayoutWindow、
lifecycle初始保留区、runtime projection和实际PTE。Device投影反向也不读取已发布的
dynamic view。短期lease在一次事务结束后释放，不能阻止两个先后成功的预留占用同一区间。
Bulk正式入口已有latent-view preflight，但底层projection仍应强制同一跨层检查。

本轮在原authority之间接线：

- lifecycle复用一个`validate_runtime_mapping_range`检查：exact Live AddressSpace、
  Idle mutation slot、完整占用范围位于sealed LayoutWindow、initial mapping/双guard
  和runtime reservation不重叠、每个4KiB PTE为空。range包括ordinary view自带guard；
  runtime reservation到Released但尚未ack时仍排斥新占用。
- ordinary dynamic安装在取得lease前执行该检查；device/bulk projection也消费同一
  检查，随后由实际FaultAuthority核对Published phase、exact owner、mapping id和
  全部view的data/guard。成功后才写原projection slot，失败不改变账、PTE或epoch。
  没有另建interval registry、mapping allocator、heap handle或可选跳过入口。
- 两个project API显式要求fault引用；production MemoryControl device dispatch从
  唯一aggregate投影同一fault owner，boot runtime及原调用点同步接线。Bulk保留
  原`preflight_custody_latent_view_install`、不可见Buffer prepare和最终无失败发布顺序。
  exact既有reservation重放仍返回原记录，不续期或重分配slot。
- 旧独立host fixture从实际Live layouts与StartFacts，经正常fault prepare/commit/
  publish gates补齐peer authority；已有联合fixture继续使用原实例，没有空fault替身。

新增4项回归分别覆盖window/data/guard越界和缺失fault view时的initial guard、device
占用到release/ack的完整期间、dynamic data/双guard对后续device的排斥，以及占用范围
首/中/末页存在PTE时的失败原子性。原bulk测试增加两种安装顺序：先ordinary view再bulk
被拒，撤销ordinary后同一Buffer prepare可成功；已有bulk reservation再ordinary也被拒。
同一fault token在失败后保持有效，页表容量/原PTE和mutation/runtime slot均按原值核对。

验证：`CARGO_INCREMENTAL=0 RUST_MIN_STACK=33554432 cargo test -p sos-kernel --lib`
为948 passed。固定`nightly-2026-07-20`、显式RUSTC、正式ScriptOS target/linker及
重建PIC core/compiler_builtins完成实际formal kernel ELF，2225768 bytes，SHA-256为
`c59b4d01d7b5e1889ace8f78a0b5e4bc4bb727fac16dda098a151bb9a9999680`。
同一ELF的entry/trap/uaccess/restore/terminal/idle工件门、call extractor和5个depth
fixture、45个runtime roots及bootstrap门通过；runtime最深231376、bootstrap60816
bytes，与§222相同。没有扩大生产栈，也没有重建/签发整代或将其称为QEMU运行证据。

这关闭的是kernel机械准入。MM的device/bulk外围guard仍由唯一VirtualLayoutRegistry
占位，投影范围沿原协议不变。匿名对象/预留的实际服务registry、SystemMemory与
MemoryControl请求、Preserve commitment、runtime backing/scrub、journal和H4关闭链
继续按MM-2/PAGER-2/H3推进，tasks 5.3保持未勾选。

architecture-debt未增加，目标格式/diff与OpenSpec strict通过。日志、完整ELF及无损
压缩的反汇编/graph留在忽略目录`target/review-2026-09-12/`的`h3-placement-*`。
校验ELF副本后再次删除本轮约160MiB交叉缓存；target约1.7GiB，累计review约23MiB，
磁盘约61GiB可用。没有生成整盘镜像或清理其它项目。

## 224. Workspace物理租约与HS初始化栈边界（2026-09-12）

沿H3的实际backing依赖继续。MM现有四态计数不构成HiveBase容量承诺；boot resident
gateway的source/bundle lease也不能转用为Ready后的匿名分配权限。本轮只补齐唯一
D121 FrameLedger的workspace物理占用机制，不发布尚未兑现的commitment接口。

`WorkspaceFrameLease`复用shared的资源workspace slot/generation，内部再绑定machine
ledger内单调、不回绕的epoch和exact完整extent。它是不可复制、不能从地址构造的
内部lease；OperationId、reply-loss journal、quota和Preserve receipt留在外层资源事务，
不复制到每个frame，也没有新增第二张物理账。boot与workspace共用原连续空闲run搜索，
全部预检后才写owner；失败不分配frame、不消耗epoch。release/quarantine核对全部frame
的workspace、epoch、extent及reservation，失败交还原lease。quarantine永久计入allocated；
boot/legacy release、重新分配和stale租约都不能将其归还。物理release仍要求外层先完成
映射/引用撤销与scrub，不自行证明这些步骤，也不撤销commitment。

原10项FrameLedger测试保留，新增8项覆盖共享物理计数、跨RAM hole/fragmentation、
错误身份与部分/错位/越界range、末frame损坏时的失败原子性、同址复用的stale epoch、
quarantine、epoch耗尽，以及原frame footprint。直接`cargo test -p hivebase --lib`
在host被原sbi-rt的RISC-V寄存器汇编拒绝；随后用`rustc --edition=2021 --test`编译原
production module，并通过Cargo产物记录解析实际shared rlib，以`--extern shared`
链接同一身份类型，18项全部通过。没有mock身份或重写被测算法。命令、shared产物记录、
失败与成功日志均保存在本轮证据目录。只读独立复核未发现可复现缺陷。

固定nightly-2026-07-20、显式RUSTC、原boot linker、RV64 none-elf HS target和重建
core/compiler_builtins完成真实boot ELF。这次没有构建VS Native ELF或运行完整generation。
首次HS调用图门失败：`_start`为133568 bytes，超过131072-byte预算。为定位问题，
在相同源码/工具链下只还原FrameLedger重建对比；修改前深度126096，原frame record
为56 bytes、ledger28704；修改后record仍56、ledger28712，只有8-byte增量。
反汇编/stack metadata显示内联选择变化让平台解析与账本初始化的临时帧发生重叠。

在原`frames::init`固定`#[inline(never)]`边界后，先发现/采用inventory，再构建和发布
ledger，随后boot admission的顺序不变，临时数组不再进入调用者栈帧。最终实际HS
`_start`调用深度123024 bytes，包括原panic诊断链；128KiB预算不变。原HS汇编精确
契约、完整调用图门与8项proof回归通过。最终boot ELF为750400 bytes，SHA-256：
`2ff320f4e026c14f0a74795e358211b26954420d6e1c9575ff76dc7fe741b2ac`。
新租约尚无production调用者；该HS证据证明现有boot路径与账本布局，不能证明未来
workspace runtime路径的调用深度或D90行为。

剩余工作仍是原MM-2/PAGER-2/H3依赖：runtime gateway授权、资源事务journal及quota/
Preserve receipt、G-stage/ResidentPage backing、exact MM registry与请求，再闭合H4
撤销/清零/commitment释放。此切片不扩大ActiveBatch，不勾选tasks 5.3，不签十一根。

architecture-debt未增加，目标文件格式、diff与OpenSpec strict通过。证据保存在忽略目录
`target/review-2026-09-12/`的`h3-workspace-lease-*`；三个阶段的ELF及调用图输入均保留，
大型反汇编/graph经无损压缩回读验证。校验最终ELF副本后删除本轮133MiB独立构建缓存，
全程关闭增量编译；target约1.7GiB、累计review约29MiB、磁盘约57GiB可用。没有生成
整盘镜像或清理其它项目。

## 225. 现有resident arena接入workspace物理owner（2026-09-12）

沿§224检查新lease的实际消费者。现有formal resident arena已经承担4MiB真实backing、
G-stage投影、逐页写入/scrub和最终branch撤销；它随kernel incarnation存活，物理owner
应绑定machine-profile资源workspace。先接通这一原有owner，不把它扩成Ready后的
匿名acquire，也不另建resident pool或将boot journal当成运行期commitment账。

`raw_boot`从已核验的`KernelBootstrapMachineProfile`取资源身份，交给原
`prepare_resident_arena`。后者从同一FrameLedger取得一个覆盖两个连续2MiB frame的
`WorkspaceFrameLease`，重新核对owner后取得CPU映射并清零；原BootReservationAuthority
继续保存启动期reservation record。boot reservation epoch和物理lease epoch各自推进，
不要求二者数值相等。原`FormalResidentArena` boot-lease purpose删除，没有兼容分支。

原`BootResidentArenaReservation`以Option持有线性lease，直到Released或Quarantined。
每次取得backing先重验状态、boot journal、完整extent和真实ledger owner。aperture的
prepare/commit在写任何leaf前比较resident与G-stage tables的workspace，SourceLive及
SourceClosed下的后续backing/访问验证也执行同一比较。workspace slot或generation
不符，即使物理范围相同仍拒绝。原source关闭与resident长期存活顺序保持。

未发布reservation可清零释放；已发布arena只能在原mapper撤销完整private branch并
完成fence后最终清零释放，独立Drop只能隔离。close/quarantine先完成owner预检才取走
lease，底层操作失败放回同一个token；预检失败不scrub、不改状态或计数。单页操作始终
重验Published backing，不拆分完整物理lease，也不替MM提交Preserve receipt。

验证证据：

- 限定host源模块测试27项通过：FrameLedger原18项、aperture 8项、实际reservation
  生命周期1项。后者以host真实对齐4MiB内存、原frames pool/FrameLedger及
  `fixture=false` reservation验证清零、首末页读写、两个epoch独立、journal错配时
  保留lease/bytes、最终全范围scrub/release，以及published Drop隔离且容量不能复用。
  aperture新增两项分别验证发布前拒绝和source关闭前后重验，原表内容保持。
- Cargo host边界仍被RISC-V `sbi-rt`寄存器汇编阻断。限定harness直接引用被测production
  源文件，只对依赖模块的硬件入口加host边界、补host结果类型并关闭未测旧fixtures。
  platform publication/legacy workspace lookup若被调用立即panic，不伪造receipt。
  真实reservation测试显式初始化admitted profile，没有代签production admission；
  CPU内存测试与aperture表测试分开，也不等同于真实HS指令或QEMU运行。
- 第一轮aperture测试暴露旧terminal fixture漏传必填root-set digest，原解码器正确返回
  InvalidRequest。已给test helper显式digest参数并核对回包，production decoder不变。
  初次失败日志与最终通过日志均保留。其他未测依赖中的旧layout/identity fixtures和
  obsolete test import作为独立host测试接线债务记录，不混入本轮production改动。
- 固定nightly-2026-07-20、显式RUSTC、原boot linker、HS RV64 none-elf target并重建
  core/compiler_builtins，完成最终真实boot ELF：750920 bytes，SHA-256为
  `194e15b5ad53598da6471c7d82a829c8b357351c876d84ab428240b4a30b3a25`。
  同一ELF的原HS汇编契约和完整调用图门通过，`_start`最深122880 bytes，包含原panic
  诊断链；128KiB预算不变。8项证明器回归通过。没有重建VS根服务或执行整代QEMU。
- 只读独立复核未发现可复现缺陷；architecture-debt未增长，六个目标Rust文件格式、
  diff与OpenSpec strict通过。32MiB测试栈只用于host fixture，不改变生产预算。

剩余工作继续原MM-2/PAGER-2/H3：运行期gateway授权、OperationId journal及quota/
Preserve commitment、可增长G-stage/ResidentPage backing、exact MM registry与四类
匿名请求，然后闭合H4撤销/清零/commitment释放。既有boot arena的owner接线不提供
这些运行期权限，不勾选tasks 5.3，不签发十一根generation。

证据保存在忽略目录`target/review-2026-09-12/`的`h3-resident-workspace-*`；host子目录
记录机械mirror完整diff、源码/依赖hash、实际compiler argv、版本和限定重放命令。
最终ELF副本校验后删除本轮133MiB交叉构建缓存，反汇编/graph无损压缩并回读验证。
早期辅助命令误用`-C incremental=off`产生49MiB同名目录；已删除该命令及本轮生成的
`off/`，最终命令统一`CARGO_INCREMENTAL=0`且不传compiler incremental参数。临时host
binary/object也已删除。target约1.7GiB，累计review约31MiB，磁盘最后观察约52GiB可用。
没有生成整盘镜像或清理其它项目。

## 226. H3运行期额度来源与resident读取溢出（2026-09-13）

继续按H3追查真实匿名请求的前置条件。`shared::memory_service`与Native MM provider
当前只有device layout、DMA、bulk；正式HiveBase `KernelBootstrapMachineProfile`
没有匿名页预算/恢复reserve，legacy workspace quota只返回region_size。三者都不能
被解释成已取得Preserve commitment。原MM core也明确是未接production的逻辑模型。

不能由此推断“quota还没设计”：`shared::ResourceLimits`及已批准的
`resource-policy-design.md`已有ordinary workspace/user/instance的virtual/preserve/
resident ceiling、逐维收窄、父子上限可重叠但实际占用共同扣账等语义。静态ceiling不
是reservation；SYSTEM恢复reserve独立，BootRoot没有UserId。这些规则继续沿用。
本轮Atlas scoped查询受既有结构索引覆盖限制，早期没有返回resource_policy模块，
随后以实际源码和设计文档补齐；没有以空搜索结果证明资源策略不存在。

真正待固定的是运行期真值分工和可消费的SYSTEM拨款事实。已形成
`runtime-memory-admission-design.md`待确认稿：HiveBase保存workspace额度与全机
可靠容量账，MM保存user/package或BootRoot逻辑子额度，SYSTEM heap额度进入原
machine-sealed root policy。完整journal绑定caller/lifecycle/object/mapping/range，
分别prepare，跨层提交成功才发布commitment。初始Wired/stack/页表、arena、未关闭
lease、隔离帧与恢复保底都要逐类对账；不能重复计费，也不能拿未实现的cache驱逐
能力保证将来一定可兑现。具体页数随真实资源测量，opcode/字布局无需另作用户裁决。

该稿不取代既有D122语义、不开放Ready后的boot gateway，不把设计状态当实现证据。
已向用户请求确认记账权威分工；待答复期间只完成独立review修复与验证。H3/H4、
Package完整验证及tasks 5.3继续开放，未签十一根generation。

同一resident边界另发现可复现缺陷：`read_page_word`的乘法用了checked_mul，随后
却以`offset + 8 <= 4096`验边界。word为`usize::MAX / 8`时乘法成功，加法溢出；
debug触发panic，关闭溢出检查时可能绕过上界进入非法指针计算。现有production
调用使用header常量或`word_index % 512`，本轮未证明普通请求可达这一极端输入，
但该safe accessor自身必须完整拒绝越界，不能依靠每个调用者重复证明。

先扩展原非fixture 4MiB reservation测试：合法首/末word保持，512、最大不溢出乘法
的word和usize::MAX都必须返回BackingAuthorityMismatch。旧实现于加法处panic，
失败日志保留。修复只将比较改为`offset <= 4096 - 8`，乘法仍checked，owner、fence
和volatile读取顺序不变。修复后同一源模块harness的18+8+1=27项测试通过；沿用§225
的硬件边界mirror，当前source/hash另存，不改写旧快照。独立只读复核通过。

固定nightly-2026-07-20、显式RUSTC、原HS target/linker并重建core/compiler_builtins，
实际最终HS ELF为750840 bytes，SHA-256为
`b26eae512382668dccf70da6072efc87b77a4e5804f40e74b0c4f6b7df68c4da`。
同一ELF的汇编契约/完整调用图通过，`_start`122880 bytes，原128KiB预算不变；8项
证明器回归通过。目标格式、diff、architecture-debt和OpenSpec strict通过。未执行
QEMU、完整generation或Native匿名内存请求，不扩张这些证据的证明范围。

证据位于忽略目录`target/review-2026-09-13/`的`h3-admission-*`。校验最终ELF副本后
删除本轮133MiB交叉构建缓存与临时host binary，反汇编/graph压缩并回读验证；关闭
增量编译。本仓库target回到约1.7GiB，新增review约1.8MiB。磁盘最后观察约34GiB可用，
低于本轮开始的47GiB；本仓库已知构建占用不足以解释该下降，其余用量来源未调查。

## 227. 已批准的H3记账分工与C4内存policy输入（2026-09-13）

用户确认§226的运行期准入分工并授权继续。`runtime-memory-admission-design.md`已标为
已确认，memory-service正文、D125/D127同步权威边界：HiveBase记workspace与可靠容量，
MM记逻辑子额度；unknown/lost-reply保留原journal，只有尚未commit且明确terminal abort
才恢复额度。修正正文此前过宽的“MM更新失败就回滚receipt”，不把本地失败当下层未执行。

沿原BootServiceSet加入显式内存组件：workspace三类页ceiling、四类互斥恢复保底，及
完整root顺序下role绑定的三类子ceiling。workspace ID/generation和machine epoch复用
原字段；不补UserId、不把IPC budget/DTB容量当quota。`MemoryPageLimits`保留独立计量、
零拒绝和父子ceiling可重叠；静态校验拒绝逐维超父额度、超LayoutWindow、页→字节和
reserve累计溢出。原ordinary ResourceLimits语义不改，其投影不生成第二份policy。
该组件只以借用引用进入原profile，未增加实际usage ledger或runtime capability。

BootServiceSet带组件时使用v7完整摘要域，追加workspace/reserve/root的canonical
u64LE字段；live C3无组件时v6字节路径保留，machine外层v4仍冻结。C4外层v5继续绑定
CatalogBinding，但缺内存组件不能生成摘要。只读复核另指出public C4摘要入口可能
绕过packaging的roster检查，已让该入口独立核对exact十一根count/role/PM/MM/直接依赖。
packaging的联合constructor消费同一原root profile与显式组件；没有生产默认页数，
当前数字只来自cfg(test) fixture，不作为5.6容量结论。

当前SOSMMI5和HS owner尚不能消费这些事实。为避免新profile在旧consumer中丢失额度后
继续执行，HS BootMachinePolicy和kernel ManifestBootRootPolicy现在明确拒绝带组件的
profile。这是本轮新增输入的实际运行边界；未来只能随真实boot import、容量/额度owner
联合接线移除，不能简单删guard就开放匿名内存。原kernel实际policy adapter测试覆盖该
拒绝；HS扩展原policy regression，补齐其旧fixture缺失的三项LayoutWindow字段。
HS临时mirror仅剪除无关tests，生产prefix与源文件逐字相同；移除guard时原新增断言
失败，最终源测试通过。未用adapter或host fixture冒充HS硬件执行。

验证：shared 320项，packaging 111项（包括3项C4联合profile测试），kernel 948项通过；
packaging另7项依赖单独Native服务ELF的既有测试仍ignored，本轮未执行。HS原源模块
policy回归1项通过。policy测试覆盖缺项/角色错位、独立ceiling、父子重叠、逐维超额、
reserve溢出和摘要全字段变动；C4公共入口补足短roster/错依赖拒绝。目标文件/修改函数
定向格式检查、diff、架构债务及OpenSpec strict通过。

使用固定nightly-2026-07-20、显式RUSTC、原HS/VS target和linker重建真实工件与core：

| 工件 | bytes | SHA-256 |
| --- | ---: | --- |
| HS boot-formal-c3 | 751016 | `8525f5042c98470eb8154116ae93ed7cfdad9a1054cff0f0bd6e6c99e245cb0f` |
| VS sos-kernel-formal-c3 | 2226096 | `de71096ab1674b44f2f12127e60ef0dbdc8fdf135c510d7ff49cf6473d638b43` |

最终保留ELF的HS完整调用图/汇编门通过，最深122896 bytes；8项HS证明器回归通过。
VS完整调用图/汇编边界通过，runtime231376、bootstrap60832 bytes。HS/bootstrap较上一
切片各增加16 bytes；原128KiB、240KiB runtime、64KiB bootstrap预算全部保持。
本轮没有QEMU、十一根完整generation或Native匿名heap执行证据。

H3第一步目前只闭合构建policy形状、canonical绑定和旧consumer拒绝。真实machine页数/
控制区测量、boot import、HiveBase workspace/reliable-capacity journal、MM逻辑子账、
匿名四操作与Native heap/H4/Package完整验证仍待接通。已有用户授权，无新架构确认门；
继续按原四步次序推进，tasks 5.3和H3/H4不勾选。

证据保留于忽略目录`target/review-2026-09-13/`的`h3-memory-policy-*`：最终ELF/hash、
构建argv/工具链、源哈希、原源host测试及限定mirror差异、调用图/汇编/回归日志。
本轮始终关闭增量编译，校验副本后删除专用交叉构建目录和本轮host测试binary；大反汇编/
graph无损压缩并回读核验。未生成整盘镜像，也未清理其它项目。


## §228 — PROGRESS：C4 内存策略沿原 boot import 到 MM registry（2026-09-13）

继续执行已批准的 H3 第一步，没有新架构确认门。本轮完成 C4 编译 profile 的导入接线：
同一 machine-sealed BootServiceSet 的 policy，经 semantic proof、source-independent
blueprint、原 materializer 和 sealed BootMemoryHandoff，到原 MM registry。默认 C3
仍为 SOSMMI5；C4 明确选中 SOSMMI6，不按收到的版本或 root 数量回退。kernel/MM 编译期
核对 shared revision，只有依赖 crate 打开 C4 feature 时，两条实际 consumer 都编译失败。

SOSMMI6 的 header 为38 words、root payload为19 words，追加 machine epoch、workspace
ID/generation、BootServiceSet policy digest、workspace 三类 ceiling、四类 reserve和每
root 三类 ceiling。共享 codec 校验 exact 长度、非零身份、generation高位、页数与reserve
溢出、子额度/parent/LayoutWindow、object workspace一致。原registry摘要升为v4并绑定
完整policy与子额度，root input摘要升为v7并绑定子额度；默认C3保持原v3/v6摘要内容。

kernel在任何root对象创建前验证初始实际需求：virtual含mapping和两侧guard；private
image/zero/stack的Preserve与全部resident逐root核对，再核对workspace实际用量总和。
child ceiling允许重叠。MM在stage首次写入前复核导入对象、committed population和resident
records的同样三账，任一不足保持Vacant及空record前缀；成功后只在原header/root slots
保留policy，没有第二份registry。临时求和是导入预检，不登记workspace实际账，也不产生
HS commitment receipt。MM工件编译期选择C4十一根role/operation/Ready契约。

复核修正了消费端初稿的三个接线问题：版本import放在局部函数内、preflight残留C3
roster、已按schema增长的容量再次加长。真实RV64构建和最终源码检查覆盖修正。另确认
MM不需内嵌第二份expected machine policy：它从kernel控制的exact sealed handoff取快照，
policy digest是原受信生产链的绑定事实，不是客户端可提交的批准凭据。

本轮测试直接复用原材料化/PM-Ready/MM-Start路径生成导入字节，再交给实际shared parser
与MM owned registry；覆盖身份/epoch错配、缺policy、三类子额度不足、实际父总量不足、
合法重叠额度、guard计量、stage失败不发布后可正常导入、codec长度/高位/版本互拒。
默认host suite：shared321、SYSTEM services163、kernel948通过；C4 suite：shared323、
SYSTEM services164、kernel950通过。shared及consumer没有新增失败测试或ignored项。
目标修改函数格式幂等、diff、架构债务和OpenSpec strict通过。既有全树warning保留。

容量仍按真实schema计算：最大transport为37510 words / 300080 bytes，较C3增加496
bytes，最大transport保留上限仍74页；在16root/128object无bulk的饱和组合中，语义页958
加transport66页正好1024，959页拒绝。未抬高生产resident或栈预算。

固定nightly-2026-07-20、显式RUSTC、原ScriptOS RV64 target和各自linker，重建core与
真实MM工件；C4 kernel库另经同target check。最终工件为：

| 工件 | bytes | SHA-256 |
| --- | ---: | --- |
| h3-memory-import-scriptos-mm-v5.elf | 398800 | `dbe4f9b006264c40aa000ace7c77f46b6353a2efe36090f3d238e9d955016bdd` |
| h3-memory-import-scriptos-mm-c4.elf | 399968 | `4974b6880a9ef78decf6edd21099ae4fd0f28083dba0c6cfffac71eb5e3e224e` |
| h3-memory-import-sos-kernel-formal-c3.elf | 2222000 | `f833e82861e7766689a27434ed9e68f82b70be4e7c37defbf295b6df57df453a` |

最终C3 VS ELF重新执行完整调用图与入口/trap/uaccess/restore/terminal/idle汇编门，
runtime231376、bootstrap60832 bytes，仍在原240KiB/64KiB预算内。C4 MM已实际交叉链接；
本轮没有C4整代ELF调用图、真实十一根generation、QEMU或Native匿名heap证据。HS源码和
拒绝新policy的门均未放开；没有以仅格式接通宣告容量可兑现。

H3后续是同一HS workspace owner下的真实额度/可靠容量journal和lease接线，再接MM
逻辑子账、匿名四操作及Native heap/H4/Package完整验证；machine生产页数仍待实际测量。
tasks5.3/H3/H4不勾选。证据保留于忽略目录target/review-2026-09-13/h3-memory-import-*，
含最终ELF/hash、源hash、工具链与构建命令、default/C4测试及两种feature错配拒绝日志。

全程 CARGO_INCREMENTAL=0；核验最终ELF/源hash后，删除本轮专用交叉构建目录及11个
host测试可执行文件，压缩大调用图/反汇编并回读校验，共回收约563MiB。target约2.3GiB，
可用磁盘约43GiB；未生成raw整盘镜像，未清理其它项目或Atlas缓存。


## §229 — PROGRESS：HS workspace 父账与真实 Preserve lease（2026-09-13）

用户离机前进一步授权后续架构取舍由 agent 自主推进，并要求用对抗性复核补足盲区。
此授权延续原目标，不增加设计确认等待门；架构债务仍分项记录，当前闭环不混入无关重构。
本轮继续 H3 第二步，接入原 BootPrivateHandoffOwner 独占的 ProductionLedgerStorage，
没有另建全局 allocator、MM registry 或 workspace 权威。默认 C3 的新内存 policy 拒绝门
保留，C4 generation/catalog 的正式联合切换继续后续任务。

新的 bounded WorkspaceMemoryJournal 一次性绑定 machine epoch、BootServiceSet digest、
实际 BootGeneration、逻辑 workspace ID/generation 和 HS resource workspace。后两种身份
属于不同编号域，测试明确使用 logical 7 / resource slot 0。启动三账来自受保护 root plan
的实际 mapping、双侧 guard、private/stack 与 sealed resident 数，不从 ceiling 猜 usage。
进入 Frozen 前与原 resident journal 的真实 ContentLive semantic 页数/owner 对账，未完成
的 BackingLive 拒绝。启动 root backing 已由原 arena 持有，不再为其领取第二份 lease。

父额度按 Virtual/Preserve/Resident 独立约束。新匿名 reserve 计入显式 guard low/high，
未完成 H4 的 object slot 或 mapping ID 不能用新 generation/epoch 重占。Preserve prepare
必须落在已 Committed 的 exact object/mapping/range 内；Prepared 和 Committed 共用位图
排斥重叠。物理 backing 直接从唯一 FrameLedger 取得，以 object identity 和512页对齐块
复用2MiB lease；相邻4KiB请求不各耗一个2MiB extent。先检查父额度、journal/extent slots、
范围和物理 owner，再取得所有新 lease，最后一次发布 mask、usage 和 operation。中途
claim 失败只退回本次新 lease；即使 lease epoch 耗尽，也保留旧 commitment 和原 charge。

这里选择提前持有真实 backing 来兑现 promise。FrameLedger 的其它合法消费者仍可消耗
free，因此仅保存一次 free snapshot 不能担保未来 fault。四类 recovery reserve 分别取得
独立受保护 lease，按各自真实 extent 向上取整；ordinary operation 没有选择或借用 reserve
的入口。reserve claim 是 SourceClose 前最后一项可失败工作，启动峰值仍包含未关闭 source。
随后 source revoke/fence、scrub/release、InventoryFrozen 与终局响应走既有无失败提交尾部。
这是保守的峰值准入，不把稍后才释放的 source 当作当前可用容量。

HS 内部 prepare/commit/abort/observe 入口逐次核对当前 decision hart、workspace/hgatp、
同一 InventoryFrozen 与 kernel bound fact，使用实际 FrameLedger borrow；新 ABI 尚未暴露。
exact operation 重试返回原 Prepared/Committed/Aborted receipt，参数改写或旧 epoch 拒绝。
只允许 Prepared abort；Committed 没有匿名 release/decommit 入口。terminal tombstone 不复用，
metadata 满即拒绝新请求。4KiB Preserve 先取得 backing，不在此冒充 PTE/Resident 已安装。

对抗性复核发现 temporary boot import transport 的漏账：stream 为避免自描述，按规范排除
自身的 transport projection，不能把它硬塞进 MM 的 semantic records。修正后 HS 父账额外
计入原 resident ledger 中的 live transport virtual/resident 页；窄父额度会拒绝 Frozen。
原 transport PTE/fence/scrub 事务成功后，按同一 journal 前后 live slot 的差值退回这两项，
在回复发布前提交；重复 Scrub 的差值为零，不重复退款，也不退回 arena 或恢复 reserve。
移除 transport 计费的对抗变异体在新增测试处失败，最终源码通过。此项没有增加第二份
transport registry，也没有开放普通匿名 commitment 的提前回收。

FrameLedger 只增加观察分类：legacy runtime、live boot、live workspace、quarantine 四类
之和恰为 allocated；reserved 与 free 保持原语义，exact workspace 观察按完整2MiB frame。
代码不重复扣 resident/Preserve 的同一物理页，不把隔离、未关闭 lease 或未实现 cache
驱逐路径算作 free。128 operation /64 extent 是本实现 metadata 上限，不是 production
quota；journal 为23,368 bytes，原 FrameLedger 为28,712 bytes，均未新增栈预算。

验证采用记录了 hardware-only 边界和 test-module 裁剪的 host harness，实际源码59项通过：
FrameLedger20、workspace journal17、boot resident7、private aperture8、G-stage5、reservation1、
policy1；并非所有 HS 模块全量测试。覆盖父额度竞争、真实extent复用、跨extent/metadata失败、
lease epoch中途耗尽回滚、fragmented reserve回滚、精确重放/冲突/tombstone、整数溢出、旧身份、
初始root用量与temporary transport计费。格式化的修改函数闭包幂等，diff与架构债务门通过。

固定 nightly-2026-07-20、显式 RUSTC、原 linker，重建 core 和实际 C3 HS ELF：761,768 bytes，
SHA-256 `5116dcb231d1951c910f1d34d4f61ece8d1a5e19a953dc25fa97a7972e0d8cb8`。
原调用图/汇编门通过，最终 HS 上界123,024 bytes <128KiB，证明器8项回归通过。
ProductionLedgerStorage 实际符号大小343,208 bytes，BSS end=0x80300230，仍在原
HS protected range end=0x81000000内；控制存储由既有物理 reservation 覆盖。
这是当前 C3 可达路径的栈证据，不代签尚未链接的 C4 anonymous/fault 路径。

H3 下一步仍需明确 revision 的 MM/kernel 请求、逻辑子账联合提交、resident/PTE/fault，
随后 Native heap、H4 整 range 关闭、Package 完整验证、实际 C4 页数/峰值测量及十一根
QEMU/故障恢复门。tasks5.3/H3/H4不勾选。证据位于
`target/review-2026-09-13/h3-workspace-memory/`：最终 ELF/hash、来源 hash、构建 argv、
工具链、限定 host 边界 diff、测试/反例、调用图、汇编与资源测量。

本轮 CARGO_INCREMENTAL=0，校验最终 ELF/源码 hash 后清理专用 build 目录、4个host binary，
并无损压缩调用图/反汇编，共回收151,228,890 bytes（约144MiB）；证据约2MiB，target约
2.3GiB，可用磁盘约43GiB。没有生成raw整盘镜像，没有清理其它任务或Atlas缓存。


## 230. C4 SystemMemory 固定契约与原 MM 子账：终局前保留请求，不代签父承诺（2026-09-13）

沿用户全权架构授权继续 H3。此次闭合 SystemMemory wire、C4 构建事实与原 MM registry
的逻辑准入；没有接通匿名 kernel/HS 提交、fault 或 Native heap，5.3/H3/H4 不勾选。

SystemMemory 保持稳定 interface ID，C4 明确使用 revision2 / operation-set ...0002，
新增5–8 Reserve/Commit/Decommit/ReleaseAnonymous。尺寸只有页数与 alignment；commit/
decommit携带exact两字页范围descriptor，不接受Process、workspace、GVA、security class、
物理地址或receipt。保留原两字inline与零attachment，完整校验范围、溢出、尾部及回复形状。
Native TrapCall明确传入immutable descriptor Buffer，原device/DMA/bulk caller传INVALID；
协议编码使用原InvocationDescriptorHeader，不新增传输或客户端权威。

审查修正两处契约/身份缺口：

- 原MM requester漏存workspace_generation。现在完整保存；C4首个Receive就须匹配sealed
  import的workspace id/generation，后续Process/subject/package等漂移仍拒绝。
- feature-selected常量不能成为同名C4构建摘要的隐式输入。C3/C4 MM及共用Block/RNG/
  Entropy/RawStore Ready helper显式选择各代事实；四个新增root固定C4。两种host编译下，
  14个命名Ready事实的同一golden aggregate为
  `0f98865f1226bfdc76eb1e0e0dc7332a40688b7e809e86e00a492420adbb2917`。
  Block/RNG/Entropy的C4 producer与profile验证沿原package revision/ELF/provenance链重建，
  不能只替换profile中的Ready字段；新旧工件双向拒绝。原C3 production profile不切换。

匿名对象使用原runtime_layouts槽位、原每AS VirtualLayoutRegistry和同一请求高水位。
对象slot与ordinary MappingId从已验证import高水位继续分配，不借reservation id或lease
 epoch；原boot对象prefix与header仍是不可变事实。anonymous record保存完整caller、object/
mapping、AS/generation、原import digest与页范围，已知target lifecycle epoch随请求保留；
首个epoch仅由后续可信MemoryControl结果固定。匿名策略是owner-private RW/NX、一页双侧
 guard；若root导入的private/stack含SystemSecret，普通control窗口不能把匿名heap降级。
placement仍明确DegradedNoEntropy，不据确定性hash声称不可预测ASLR。

原MM按root保留初始实际virtual/preserve/resident用量；runtime准备先扣子额度，父workspace
实际账仍只在HS。没有复制FrameLedger、HS额度或重新接入旧mm_core的原子计数器。原device/
bulk的C4 virtual准备与abort/release也接同一子账，bulk provider alias沿kernel MappingRecord
保留owner charge，不因映射在provider AS而另换charge owner。初始页、guard与Prepared都计入。

MM journal容量128，是有界控制元数据，不是额度。精确重放返回原Prepared/Committed/Aborted；
同ID改参数拒绝。Prepared堵住同owner新的匿名/device/bulk reserve，确认kernel/HS terminal
abort前不退款。确认abort只退本次delta，保留tombstone和请求/对象/映射高水位；reservation
 slot复用也推进generation。Committed不能走abort，重叠commit和超出reservation的页范围
无副作用拒绝。这里的after_kernel_commit/abort只是MM本地半段，不产生kernel/HS receipt。

验证：默认runtime11、services163、shared323、kernel948全部通过；C4对应11/177/325/950，
其中MM25项覆盖初始用量、guard、子额度、跨root父额度竞争前的独立prepare、身份、重放、
metadata耗尽、页范围重叠、确认退款、旧device/bulk绕过与Native descriptor。C4 packaging4项及最终packaging全库112项通过（7个既有ignored）。
C4全部11个RV64服务bin check通过。

固定nightly-2026-07-20、显式RUSTC、原Native linker/PIC及重建core，实际MM ELF：
C3为400144 bytes，SHA-256 `aad2a2ce502d37593fd6c8f7fb756ee0fe413127a1855637aff78bd0338acc6d`；
C4为434600 bytes，SHA-256 `de4482d55d28bb993bca5a8d1da0e5dcf9b72e504f150bdd6288ffb1031a280a`。
实际REGISTRY符号分别281784/310576 bytes；C4 journal为27648 bytes（包含完整import绑定）。
最大单函数栈帧分别3904/4576 bytes。这是当前可达代码的单帧测量，不能替代调用链上界，
也不证明尚未接到服务入口的匿名准备/fault路径。没有增加任何生产栈预算。

当前C4 client operation subsets仍不授予5–8。MM serve显式拒绝尚未接通的匿名方法；
HS原C4拒绝门和冻结C3 manifest保留。下一项必须实现明确revision的Active MemoryControl
匿名事务、HS operation桥、当前target生命周期与PTE/fault机械事实，并补旧C4 device/bulk
运行期父virtual账；不能凭MM本地commit返回客户端成功。RawStore/PM完整C4运行契约、
数值拨款与十一根generation切换仍属联合验收；H4 exact range关闭、Native heap与Package
完整验证继续开放，不用codec或C4独立工件代签整代可启动。

证据：`target/review-2026-09-13/h3-mm-child/`保存真实ELF、源hash、构建参数、工具链、
完整host输出、跨feature golden、stack/symbol测量与检查记录。全程CARGO_INCREMENTAL=0；
不生成raw整盘镜像，验证后只清理本轮专用build和格式化临时副本，清理字节另见cleanup.json。

本轮清理169516671 bytes（约162MiB），证据约2.3MiB；target约2.4GiB，磁盘可用约42GiB。

## 231. C4 private promise bridge：回复只是原账观察，Unknown 不代签 Abort（2026-09-13）

沿用户全权架构授权继续 H3。此次接通内核 private mailbox adapter 与 HS 原 workspace
journal 的事务编码/入口；Active MemoryControl 匿名操作和 kernel 联合提交 journal
仍是下一项，5.3/H3/H4 不勾选，不返回 Native 匿名成功。

采用 SBH1 的 C4-only function2 WorkspaceMemoryExchange，仍要求六个寄存器参数全零，
复用原 U=0 控制页、原 work_page、原 BootPrivateHandoffOwner 与原 FrameLedger。
没有增加物理页、全局 owner 或另一份父 quota。Frozen 旧 resident 通道仍只允许原关闭
操作，不能借旧 Acquire/Initialize/Seal 获取运行期匿名承诺。HS 在读请求前验证实际
stopped workspace/root、InventoryFrozen、原 kernel binding 和 live arena；共享 feature
被其它 crate 合并启用时，未启用 C4 的 HS 本地门仍拒绝 function2。

SOSWMG01 是独立 domain 的4096-byte canonical page，header128/body128，未使用字节全零。
共享类型直接替代原 HS MemoryOperationRequest/identity/state，物理 extent 几何留在 HS。
Prepare/Commit/Abort/Observe 始终携带原 operation、policy epoch、boot generation、逻辑及
物理 workspace generation、object/mapping/range/method；没有 HPA/GPA、caller capability、
恢复 reserve selector 或额外 quota。response 保留完整请求并关联本次请求 digest。
Prepare/Observe 可观察任一原三态；Commit 成功只能 Committed，Abort 成功只能 Aborted。
error 必须无状态，不能从 Conflict、Stale、容量拒绝或通信错误构造终局 Abort。

HS exchange_page 直接操作原 journal，响应在账与真实 lease 效果完成后写回。丢失 Prepare
或 Commit 回复后，精确 retry/Observe 得到原状态且不重复扣页、不再 claim extent。
已 Committed 的 Preserve 不退款；参数或 generation 漂移无副作用拒绝。内核 adapter
比较 owner、action、完整请求和 correlation，再导入状态；原 resident pending/quarantine
或本地 generation 不符时不发请求，不推进原 resident operation counter。
ProductionBootGenerationState 的窄入口另检查 Active generation，仍须由后续 MemoryControl
composite 提供当前 MM/target 检查及持久 operation journal。NotSent 仅描述本次尝试，
不能推断以前 Unknown 的请求没有提交。首次准入明确拒绝后的 kernel 终局记录与关闭
重发权限仍须在联合提交实现中闭合，不能让 MM 子账无限等待，也不能把任意 error 当退款。

对抗性复核修正了以下缺口，而非依赖“编译成功”或测试名：

- 最初 codec 没有测试，header reserved30..32 漏检；现逐字节重算 digest 后验证全部
  reserved/tail，避免仅被 digest 校验拦下而掩盖结构检查缺失。
- HiveBase+Request 曾落入通用错误分支；闭合 owner/action/status/state 的256组合，
  其中36种合法。补齐 guard 总页数到字节范围的上限；不只检查 u64 加法。
- kernel drift fixture 最初回送的是 SoS 请求，只测试了 owner 拒绝；现从合法 HS response
  单独漂移 action/correlation/operation/range/workspace 并重算 digest，先确认 codec
  仍接受，才验证 adapter 的完整比较。unkeyed digest 不称为签名。
- 实际 ELF 的 bootstrap halt loop 被链接器压缩成 c.j。栈证明器将 c.j 与 jal zero
  统一为相同语义，仍精确核对目标和 link register；错误目标/jal ra 继续拒绝。
  不改变栈预算、不放宽未知汇编，不修改生产 trap 指令来迎合证明器。

验证：shared/kernel 默认分别327/948项、C4分别329/954项全部通过；原 HS 源码限定
host harness 的62项通过，额外以 shared C4 + HS C3 的合并 feature 组合重复验证本地
拒绝门。harness 仍有记录的硬件/汇编边界，不宣称执行了 riscv64-only owner 入口。
实际 C3/C4 HS 均通过原128KiB调用链门，最大123024 bytes；9项证明器回归在两代最终
ELF及旧C3证据ELF通过。固定nightly、原linker/PIC/core构建的C4 kernel ELF通过。
这些结果不证明尚未可达的匿名 Native/fault 路径，也没有启动十一根 C4 QEMU generation。

最终 ELF：

- C3 HS 760272 bytes，SHA-256 `b6aaa2bdbbaa56710e20dbaa487acbfa34e5b02fc29bca2908d05da03fdf5fb4`。
- C4 HS 776448 bytes，SHA-256 `936b6f3dfb722607541250d16dfd6ff504deb59949c4b34cc455d5775428421b`。
- C4 kernel 2227896 bytes，SHA-256 `b96869321a3d3c538517fa529f1ffcb2f9a98bdf0d31f33557fd4e94c55d41e2`。

C4 HS 原 PRODUCTION_LEDGER 仍为343208 bytes；BSS end=0x80302200，未越过原 protected
region。证据目录为 `target/review-2026-09-13/h3-memory-bridge/`，包含实际ELF/hash、
源hash、准确构建命令、host/stack/proof测试与feature边界记录。全程 CARGO_INCREMENTAL=0，
不生成raw整盘镜像；最终验证后仅清理本轮专用build与host测试可执行文件，并压缩大文本证据。
下一步按同一 authority 分工实现 Active MemoryControl 当前 target/operation journal，随后
PTE/fault/ resident 准入、旧C4 runtime父virtual账、H4/Native heap与整代资源验收。

本轮专用build/host executable清理327422597 bytes，证据压缩另节省10784476 bytes，
合计约323MiB；保留证据约6.6MiB，target约2.5GiB，磁盘可用约42GiB。

## 232. 匿名 reservation 复用原生命周期槽，身份不由 descriptor 铸造（2026-09-13）

继续按用户全权架构授权推进 H3。本项先闭合 anonymous projection 的生命周期前置条件：
原32槽同时容纳 device、bulk 和匿名 reservation，保存完整 StartFact 与 MappingRecord。
没有第二张地址空间表、父额度计数或物理 owner。新的 AnonymousReserved population 只表示
运行期地址占用；初始 layout seal 和 boot import 编码明确拒绝它，不能冒充 FullyMapped
或借用 CustodyLatent 的 IPC 语义。

prepare 从当前 Live Process/AddressSpace、BootWired generation/role、initial seal 与
layout generation 派生 private RW/NX mapping。security scope 来自原 sealed private/stack
对象；不同 scope、workspace 或 ChargeOwner 不一致时拒绝。初始 stack/private 任一对象
是 SystemSecret，匿名对象也保持该 class。MM descriptor 不提供 scope、class、计费主体、
lifecycle epoch 或物理 workspace。完整数据范围及两侧固定4KiB guard 一起参与原初始
mapping、runtime reservation、Published fault view 和真实PTE占用检查。

原 common runtime placement 不再按虚拟长度逐页查询，改用 VmCore 已有的实际页表遍历，
同时核对 leaf owner 与 sealed supervisor branch。测试在64GiB空区间完成 prepare，没有
新增页表页；工作量受现有页表池限制。reserve prepare/replay/commit 均不建立PTE或fault
view。Preserve 只能引用同一已提交 reservation，不能在 Prepared 状态推进。目标退出后，
原槽仍阻止 D90 通用释放；迟到的确认 Commit 可以完成本地占位记账，确认 Abort 才推进
slot generation。H4尚未提供 commitment closure，通用退出回收对匿名槽保持拒绝。

物理 workspace identity 固定在原 BootResidentGatewayAdapter：仅从完整校验后的首次
semantic Acquire backing receipt 建立；后续同身份允许，slot/generation漂移则隔离原
adapter，不能发布新本地 backing record。运行期 getter 还核对 Active ledger generation
与原 adapter generation。未绑定、旧代、隔离或请求内物理身份不符时不发送；MM不能用
第一次运行期请求建立该身份。实测 adapter 增加8 bytes，原 runtime mapping slot 仍为
656 bytes，32槽仍20992 bytes；MemoryControlAuthority仍24000 bytes，尚无匿名journal。

C4共享层增加15-word anonymous descriptor 和3-word observation codec，作为后续明确
revision 的输入。此次没有改变 MemoryControl v3、operation集合或初始grant，也没有把
该codec路由到Native入口。import完整摘要、对象/映射高水位与当前MM授权还须在原
MemoryControl journal联合入口核验，不能从本项的内部projection接口绕过。

对抗性复核修正了 Preserve 子范围未受 reservation length 约束的漏洞；旧测试把长度2页、
base_page=4当作合法请求。现使用独立手写raw-word golden，逐项检查身份、flags、范围、
guard、溢出、digest、未知state/status和observation组合，不让先前的非法字段遮住后续
case。生命周期测试直接启动真实BootRoot、建立VM/fault事实，再检查guard/PTE冲突、
device共槽、mapping冲突、abort代际、class/scope/charge和D90联合冻结；不以codec复测
冒充生命周期验收。另修正workspace绑定语句遗漏C4条件编译的缺口，默认C3重新通过。

最终shared/kernel默认327/948项、C4 332/963项通过；其中新增3项codec、7项生命周期和
2项workspace绑定测试。实际C3/C4 kernel交叉链接完成；验证该产物时发现的既有MM
terminal复制问题独立列为§233处理。H3/H4、Native匿名成功、旧runtime父virtual账、
Native heap和十一根C4资源/QEMU门仍开放。下一项仍是原Active MemoryControl匿名
operation journal及其联合路由；不把这些前置机制记作运行期heap已可用。

## 233. 独立修复 C4 MM terminal 从 scratch 搬移 control plan（2026-09-13）

对§232实际C4 ELF运行原汇编门时，commit_formal_ordinary_terminal_in_place 出现416-byte
memcpy，门明确拒绝。对照§231保存的C4 ELF，同一复制已经存在；此前C4只做了实际链接，
不能把旧C3的汇编通过外推到C4。此问题单独处理，不扩大匿名projection的职责。

根因是 commit_prevalidated_boot_mm_d90_in_place 对 PreparedMmControlD90 使用 ptr::read，
随后把其大plan按值传给 MemoryControl。原函数名不能证明原位提交。现直接借用原scratch
中的control字段，通过共用的只读plan helper执行完全相同的Active事实比较及Revoking
状态转换；原拥有plan的调用仍消费自己的token。outer terminal仍负责一次性消费scratch，
没有增加存储、复制授权、恢复状态或放宽assert，也没有修改生产栈预算和证明门。

最终实际C3/C4 ELF均通过从当前verify-formal-abi.sh原样抽取的kernel入口、trap、uaccess、
restore、terminal、idle汇编门，以及fixture回归、45个runtime root和独立bootstrap调用图门。
两代runtime最深均231376/245760 bytes；bootstrap分别60832/65536、61104/65536 bytes。
terminal中已无被门禁止的聚合复制调用。HS源与HS栈本项未修改、未重复验收；这组证明
覆盖当前可达kernel路径，不证明尚未接Native的匿名journal/fault路径。

最终kernel ELF：C3 2226256 bytes，SHA-256
`f702a1babcaeaedd7ec282c5e6c076139277a2184ddd6edf2445c9b19a773422`；C4 2233352 bytes，
SHA-256 `342c724054cf9cd4a0fe7d4cf291adebdf01c81cbe341feab67bb1f5f1f6e306`。
C4 FORMAL_RUNTIME_STORAGE仍为13471744 bytes，与§231相同；结构对齐吸收了adapter的8-byte
增长。证据保存在 `target/review-2026-09-13/h3-anonymous-projection/`：最终/修复前ELF、
源与工件hash、构建命令、实际汇编/调用图、两代host结果及资源测量。全程CARGO_INCREMENTAL=0，
不生成raw整盘镜像；完成检查后仅清理本轮专用构建产物，清理记录见cleanup.json。

补充反例回放：本轮修复前C4及§231保存的C4 ELF，均由原汇编门以同一terminal复制错误
退出1；修复后的两代产物通过，不靠删除检查获得成功。删除本轮专用build的文件内容
230889685 bytes（已分配独立inode约223MiB），压缩大文本证据另节省66849778 bytes；
保留证据约18.7MiB，target约2.5GiB，磁盘可用约42GiB。APFS实际可用空间以df为准。


## 234. 原 MemoryControl journal 接通 C4 匿名事务，拒绝状态不冒充 Abort（2026-09-13）

用户已授权自主架构决策。本轮按既定 H3/MM-2 分工完成内核事务及权限闭环，不另建
workspace 额度或 adapter pending journal。原 MemoryControl 在 Minted 时从 materializer
的 sealed import projection 固定完整 transfer digest、policy/logical workspace identity、
ordinary object/mapping 高水位；physical workspace 只由原 semantic backing getter 提供。
Active op7 重查 exact MM capability/grant/StartFact、ledger、不可变120-byte descriptor，
通过原 production/formal runtime 调用同一 gateway；C3 不包含该操作代码。

新请求在 HS Prepare 前取得 journal 空槽与原 lifecycle 匿名槽，保存全量 target StartFact。
128项 journal 终态不复用。相同 operation id 只能改变 action；包括 Aborted 在内的记录
继续保护原 object/mapping 高水位。未知 Prepare 阻止后来的新 Prepare 越过，已知 Prepared
可并存。不确定 Commit 保持原意图，目标退出也不能改成 Abort；确认 Commit 只完成
PTE-free 占位，原槽阻止提前 D90 回收。决定 Commit 前已退出的目标则驱动原 Abort。

对抗性问题是“某次未发送，是否允许退款”。答案取决于原 journal：首次 NotSent/明确
Prepare rejection 可以关闭原请求；此前有 Unknown 时，新的 NotSent 或 generic Stale
都不证明 absence。HS exact lookup 先于容量检查，所以仅 Prepare/ResourceExhausted
可证明没有原记录；内核落终态并禁止重发后释放本地占位。新增 HS 满 journal 反例确保
原 Prepared/Committed/Aborted 都先被观察到；新缺失 operation 的容量拒绝不产生记录。

C3 id/rev/opset/rights/max words 固定为3/3/0003/0x3f/6；C4 为4/4/0004/0x7f/15。
initial intent wire parser 接受完整元组，machine producer/validator 明确选择。C4 MM grant
revision5、snapshot120 bytes、单次page ceiling2^26；Ready v7 新绑定完整 v4 ABI facts。
实际 signed artifact 测试覆盖 C3/C4 producer、cross profile 拒绝与 exact parsed intents。
复核移除了一项无必要的 packaging feature，依赖 feature 通过 cargo 显式组合验证。

验证：default shared328/kernel948/packaging113；C4 shared333/kernel971/packaging113，
packaging另有7项原有ignored。8项新 kernel 测试使用实际 lifecycle/VM/fault owner，覆盖
未知回复、后续NotSent、terminal replay、换参、容量、高水位、exit/commit、Preserve Abort、
exact grant/ledger/descriptor 与 Revoking 保留。HS 原 FrameLedger/workspace modules 的41项
host harness测试通过；直接 host cargo 无法编译 RV64 SBI，因此该 harness 不冒充硬件运行。

C4 control 从24000增为89616 bytes，其中128*512=65536是唯一新增journal；runtime静态
storage从13471744增为13537280 bytes。C3 storage仍13467648。内核实际ELF和栈门见§235，
全部证据保存在 `target/review-2026-09-13/h3-memory-control-journal/`。

边界与拆分：MM原registry到op7的服务适配、anonymous client grants、PTE/fault/resident、
H4关闭与Native heap继续，不勾选5.3/H3。HS C4整代resource policy guard也未放开。
审计另发现C4 raw/block/rng等producer复用旧SystemMemory client表；下一步显式C4 profile
切换中处理，不通过feature改写固定C3或把跨根改造混入本次journal。长期journal压缩/回收
须依附H4关闭证明，当前满表明确失败，不偷偷回收tombstone。

## 235. 独立补齐正式 MM capability 栈检查入口（2026-09-13）

在实际ELF调用图追踪op7时发现，原45个runtime roots没有 `formal_handle_mm_capability`。
它由formal_runtime_dispatch直接进入，与ordinary capability入口分开；此前45-root通过
不能证明新增anonymous gateway链的栈预算。已只在原verify-formal-abi.sh补入该实际入口，
不改证明器算法、汇编边界或240KiB预算。

同一组当前C3/C4 ELF以46-root重跑原全部fixture/汇编/调用深度门通过。MM root分别为
26272/28304 bytes，最高runtime仍为231376/245760；bootstrap为60832/61104，预算65536。
实际图可从新增MM root到transact_anonymous再到原workspace transport；C3无anonymous函数。
反例保持实际调用图，单独把MM入口frame设为245761：去掉MM root的旧配置返回0，补齐后
返回1，两代均复现。证据包含 `test-mm-stack-root.py`、负例图和日志、reachability路径、
最终ELF SHA256与精确构建命令。该修复独立记录，不把扩root计数当作运行期功能完成。

## 236. MM 原 journal 接到 Native op7，等待循环负责恢复（2026-09-13）

本轮沿既定 H3/MM-2 接通 MM 子账到 Active MemoryControl 的实际服务调用。Receive 先核对
原 root-indexed client subset，原 registry 再分配 operation/object/mapping 与子额度。
15-word descriptor 完全从该记录派生；Native 用原 ProcessSelf 创建只读 snapshot，调用
op7 后关闭该 Buffer。调用者不能提供 descriptor Buffer、物理 workspace 或 lifecycle epoch。
成功结果只在 MM owner 内按共享三字 decoder 解析，核对 operation/epoch 后推进原终态。

MM 不复制 kernel 的 transport phase。每步最多调用一次 Prepare 和一次 Commit；Prepare
也用于恢复 kernel 中已经可能提交的原事务。收到 Prepared 后，在发送 Commit 前完成
原 MM slot/identity/epoch 的 fallible preflight。Confirm Commit 才答 Reserved/Committed；
只有关联正确的 Aborted 才退款。原 journal 增加拒绝原因，失败重试返回同一状态。裸
ResourceExhausted/DeadlineExceeded/WouldBlock 等都保留 Pending；坏关联、坏结果形状或
内部不变量失效进入原 root fail-stop，不伪造成功或退款。

对抗性复核发现 MM 侧也必须保护 operation 顺序：旧事务可能因 snapshot 创建失败而
根本没进入 kernel，后来的调用者若先送达，会推进 kernel/HS 高水位。现在只允许最早的
Prepared operation 推进，其余已受理事务留在原 journal。原 Endpoint 有限等待循环每次
有界推进一个 pending，不依赖原调用者再次请求；没有增加队列、worker 或第二个请求号。
负例暂时去掉这条 guard，同一跨调用者测试以101失败，恢复 guard 后返回0。

决定：RPC deadline 限定本次交付/调用尝试，不是已受理内存承诺的生命周期。恢复使用
MM 自身 exact grant 下新的有限 deadline，同一步的 Prepare/Commit 共用它。descriptor
和原资源 operation 不变。超时或调用者消失不构成取消授权；目标退出由 kernel 原 journal
按是否已决定 Commit 收敛。若没有 pending，不额外读 Clock。首个 precheck Abort 可以
返回 epoch0；它表示未取得 lifecycle projection，不能因该 root 的旧事务有 epoch 就拒绝。

8项新 bridge 测试覆盖原身份/页范围、丢 Commit 回复、无客户端恢复、裸错误保留、稳定
终态拒绝、Preserve Abort、坏结果/epoch、preflight 失败和跨 root 排序。runtime-native
op7 wrapper 在两种 feature 下核对独立 a0..a6 image、错误 handle type 与 deadline。
最终 default/C4：runtime12/12，service163/185，shared329/334，kernel948/971，packaging
113/113（各7项原有ignored）。其中 shared 新增一项256子集穷举测试属于独立§237。

本项没有开放 anonymous client grants。Decommit/Release、fault/resident、H4 与 Native
heap仍待接线，HS整代C4 guard仍保持，5.3/H3不勾选。真实MM工件验收发现的旧relocation
债务单列§237修复，不能用“已交叉链接”冒充可装载Native root。

## 237. 独立修复 MM client roster 的静态 slice relocation（2026-09-13）

原 C3/C4 client roster 类型是嵌套 slice 数组。Native MM 的授权循环和 Ready hash
直接引用它，ELF 分别留下8/16个 R_RISCV_RELATIVE。§230保存的两代MM ELF也有相同
问题：当时链接/单帧测量不是零 relocation 装载证据。本轮以原 verify_native_vu_elf 和
真实 packaging producer 复现拒绝；producer先拒绝旧PT_DYNAMIC header，原ELF汇编门
直接拒绝relocation。没有改 Native loader、relocation门或 Ready语义。

修复仅改变原表的内部表示：MmSystemMemoryOperations 是无指针的单字节集合值，const
构造仍拒绝乱序、重复和未知 operation；按升序迭代保持原 digest byte stream。七根/
十一根表仍是唯一来源，授权者继续绑定当前 Receive 身份与原 root index。此值不是
新 grant、wire 或另一个策略表；私有 bits 防止构造非规范集合，C3边界继续拒绝匿名位。
新增值类型是为了让该集合能驻留在 relocation-free Native 工件，未引入运行期初始化
指针表或硬编码 role switch。256种子集逐一核对成员、顺序、数量及profile边界；原命名
Ready composite golden 两feature均不变。

修复后实际MM ELF通过原零relocation、ET_DYN/zero-entry/RV64、无interpreter、W^X门，
并由真实C3/C4 producer和profile validator接受。测试provenance只用于这些离线校验，
不代替正式构建签名或整代信任。保留修复前8/16-relocation ELF作为拒绝反例。
C3/C4 MM分别399704/460896 bytes，registry281784/311600 bytes；C4拒绝原因使128项原
journal共增加1024 bytes。原import容量不变，没有扩生产stack或机器quota。

实际Native `_start`图用原call-graph/depth工具核对，栈上界19888/20288 bytes，低于本次
producer使用的64KiB栈。objdump需显示零指令，才能保留故障边上的c.unimp地址；未放宽
UNKNOWN检查。仅给实际唯一BLAKE3串行自递归施加保守64MiB/17帧界：MM哈希输入是最大
300080-byte import、StartupData和固定记录，并不接受任意用户缓冲。此证据覆盖实际
Native代码链，仍不是anonymous客户端已获授权或QEMU运行证据。

共享表变化后重新构建两代kernel并跑原全部汇编/fixture/46-root及bootstrap栈门。
runtime仍231376/245760，bootstrap60832/61104（预算65536），原runtime静态大小不变。
本轮最终/修复前ELF、完整命令、源码hash、调用图、host日志、producer结果与负例保存在
`target/review-2026-09-13/h3-mm-anonymous-bridge/`。全程CARGO_INCREMENTAL=0，不生成
raw整盘镜像；完成验证后只清理本轮专用build和可重建临时二进制，大文本压缩留证。

## 238. Preserve 在承诺前占住原 resident/VM 元数据（2026-09-13）

用户已授权自主架构决策，本项按对抗性复核补齐 H3 的必要前置条件。HS 的可靠物理
backing 不会自动保证内核还有 resident identity、首次 private attachment、页表路径与
leaf 槽。若在 Preserve 后首次 fault 才申请这些资源，其他分配可以耗尽容量，形成已经
承诺却不能兑现的普通 NoMemory。只检查 free count 也不能覆盖跨 RPC 的资源竞争。

决定在原 MemoryControl 首次 HS Prepare 前逐页占住真实元数据。Resident 新 phase
AnonymousReserved 保存 BootGeneration/operation/object/page，完整 target 与范围留在
原 operation journal；它不能铸 install handle，也没有 backing/PTE/share/DMA。每个
真实 resident 槽结构性保留首次 attachment，零 attachment 容量直接拒绝。Prepare 的
页数先受原固定 resident arena 约束，不按巨大虚拟长度建立临时数组。

VM 在原 sparse leaf location 的空余位保存 retained/resumed，不增旁路 journal，也不
扩大 BootGeneration 整批持有的线性 token。retained 占住 exact root/path/leaf，但 PTE
仍为零；普通 map、root free 和 sibling unmap 后的路径裁剪不能抢走它。resume 只取
回原容量，不分配新页表或 leaf；错误 backing 的 bind/外层 install abort 回到 retained，
成功才按原 owner-before-V、shootdown 协议发布。权限仍由原 composite 验证，不能把
这个内部 VM 入口当作服务直接传 GPA 的授权方式。

中途容量失败只回滚本次 prefix；先释放 exact VM leaf，再释放 resident 槽。后者跨调用
保留过身份，归还时推进 generation，耗尽则退休。不得套用短 boot token 未逸出时的
同代复用规则。原 operation 收到确认 Abort，或按既定 HS 契约证明 Prepare absent，
才归还这一批；Unknown/后续 NotSent/generic Stale 保留。未决定 Commit 前 target
退出走原 Abort；Commit 可能发送后跨退出继续原 Commit。原 lifecycle projection 始终
钉住 exact root。production 聚合复用原 resident wrapper，并核对其初始化 generation
与 Active MemoryControl；没有新增构建或初始化分支。

9项实际 owner 测试覆盖：第二页 resident/页表容量失败回滚、零 attachment、已保留页
排斥重叠、全部 free table/leaf 耗尽后仍可恢复安装、坏 backing 与安装 abort 不退款、
重复 resume/错误 identity/root generation、损坏 phase、代际耗尽、HS 前的容量拒绝、
终态重放与三类 absence、Unknown 后 target freeze、可能提交前后不同退出收敛。负例
临时只绕过原 metadata prepare 调用，测试以101在“metadata failure reached HS”处
失败；恢复原字节与 SHA-256 后以0通过。最初一次负例尝试遇到新增 generation 校验的
私有字段编译错误，已改用已有 accessor；该编译失败日志单独保留，不计作运行时负例。

最终 kernel host default/C4 为948/980项全部通过。真实两代RV64 ELF通过原全部汇编、
fixture、46 runtime roots 与 bootstrap 栈门；runtime最大231360/245760 bytes，bootstrap
60800/61088 bytes（预算65536）。FORMAL_RUNTIME_STORAGE 仍为13467648/13537280 bytes，
未扩大静态 arena 或生产栈。实际 C4 图从原 MM runtime root 可达 metadata prepare、
resident reserve、VM retain 与原 HS exchange；C3没有匿名事务符号。
C3 ELF 2221984 bytes，SHA-256 `30b5d7efa28605aca2bba3011d93fb624a812aa53ee2d82ee547a83723b1d1a1`；
C4 ELF 2260440 bytes，SHA-256 `bd4843adb6a5bcf8e41263ce1eea5e244a51e9793ca9dc5cc06acfb8a52fedee`。

本步只闭合原 resident/VM 元数据容量。未来 resident headroom 必须由 HS/MM 原账约束，
不能把预留误记为实际 Resident；runtime G-stage/物化/zero receipt、fault view/Pager
容量与 trap/IPC/install、H4/Native heap 仍未闭合。匿名 client grants 和 HS 整代 C4
防线保持，H3/5.3不勾选。没有以 host VM 安装测试冒充 Native 首次 fault 运行证据。
命令、原模块回归、负例、两代 ELF、源码 hash 与调用图在
`target/review-2026-09-13/h3-anonymous-metadata-admission/`。CARGO_INCREMENTAL=0，未生成
raw整盘镜像；验证后只删除本轮独立 build，较大文本压缩留证。

## 239. HS/MM 原账约束未物化承诺的 resident 上界（2026-09-13）

§238占住了内核实际元数据，但审计发现父子准入仍只增加 preserve_pages，resident 检查
停留在启动用量。旧 HS 夹具甚至把 resident ceiling 设为0，仍接受 Preserve。没有 swap
或可证明驱逐路径时，这允许物理 backing 已预留，却在合法首次触碰时被 resident ceiling
拒绝，仍然破坏已返回的承诺。

决定在原 owner 的 fallible Prepare 中检查同时触碰的上界：当前实际 Resident，加原
journal 中所有非 Aborted runtime Preserve 页数，加本次新页数。当前 runtime anonymous
还没有物化入口，因此这些 range 均为未来 demand。HS 计算 workspace 全部子对象；MM
只计算 exact requester 的 root 子账，不自行模拟 HS 父账。使用 checked arithmetic 和
原有128项有界 journal，不新增计数器、bitmap、owner 或 wire。实际 resident_pages
保持原义，未物化页不冒充 Resident；初始 Preserve 已包含于启动 Resident，不能再次
相加。后续物化必须从同一原事实排除已成为实际 Resident 的 runtime 页，避免双算。

exact replay 先于额度检查返回原状态；Prepared 与 Committed 均保留未来 demand，只有
确认原 Abort 后才排除。HS 拒绝发生在 lease/mask/journal publication 前，仍满足
ResourceExhausted 可证明 Prepare absence 的既定查找顺序。原 transport owner 在真实
PTE/fence/scrub 关闭后归还实际 Resident，可释放这部分 headroom，不能退款 Preserve。
失败也不改变 operation/request 高水位、原虚拟占位或其他子对象的 lease。

MM 有界代码由现有低消耗 worker按上述已定规则完成，主 agent复核并补充真实 callback
拒绝、exact replay/终态重复退款和子/父 ceiling 分离断言。6项新 owner 测试，加既有
跨 root 用例的 resident 边界，覆盖：零 resident ceiling、初始计数不双算、父账跨对象
竞争、Prepared/Committed/Abort、transport 关闭、MM 失败无副作用且不进入 kernel。
原每 requester 单 pending guard使第二个同 requester Prepared 请求先返回 WrongPhase，
没有将这个 guard 的结果冒充“已执行 resident 求和”。Committed demand 的独立额度
反例真实经过新增检查。为保留旧物理失败测试的覆盖，修正了 workspace/frame ledger
夹具的 resident allowance；原 lease epoch exhaustion 与 extent metadata 断言继续通过。

真实运行时负例分别移除 HS headroom block、绕过 MM ceiling 判断：HS把零额度 Preserve
误返回 Success/Prepared，MM越过准入进入本应不可到达的 kernel callback，两者均以101
失败。HS负例由当前模块生成单独副本，MM负例后恢复原源码字节与SHA-256；最终正例
通过。未把编译错误或只有形状相似的模型当作负例证据。

最终 service default/C4 为163/188项，HS原 FrameLedger+WorkspaceMemory 模块44项全部
通过。两代真实HS通过原汇编及完整调用深度门，最深123040/123024 bytes，低于128KiB；
证明器9项回归通过。Native MM两代仍是零relocation，通过原装载形状及_start调用图门，
上界19888/20288 bytes（本项沿用64KiB producer stack）。registry仍281784/311600 bytes，
无静态arena/生产栈扩容。HS原PRODUCTION_LEDGER仍为343208 bytes；实际C4图从_start
分别可达HS原exchange_page和MM原prepare_anonymous_admission。shared/kernel ABI未修改，
没有额外重跑无关kernel测试。

HS C3/C4 ELF为760248/776656 bytes，SHA-256分别为
`4ff1a361e3d8aa6c6941747d393b3ace72489a8dbc3faf21e57f973ba93c578c` /
`a0d3ea058e190c183128156d4d8eebfcdc96e9286b0a621c6c5dc1388d7395be`。
MM C3/C4 ELF为399704/460896 bytes，SHA-256分别为
`96678fa42102b395be3d030b1f28662c100f6d2bea0047d5337178837b7adba3` /
`87ba2eb5f09afc7be189088c5d84724bba22f84c3cf541af543fe0b986fc163a`。
命令、当前源码hash、44/163/188回归日志、负例和两代ELF/调用图在
`target/review-2026-09-13/h3-resident-headroom/`。较大文本压缩，验证后只清本轮 build及可
重建的host harness二进制。worker已经开始编辑后的两个MM副本未冒充before-state证据。

下一步继续原 HS extent journal 的实际物化与 G-stage owner 接线。默认2MiB G-stage
leaf 的可见集合是整个extent：首次发布前必须整extent清零；已物化页的重试必须回到
原记录，不能再次zero已含内容的页。GPA slot与物理lease必须由原 owner关联，原aperture
的tail-zero完整性检查不能简单删掉；要由原journal给出允许的exact映射。后续fault view/
Pager/trap/install、H4和Native heap仍开放，匿名client grants与HS整代C4 guard保持。
本轮没有发布runtime GPA/PTE，也没有把已通过的ELF检查写成Native首次fault成功。

## 240. 原 HS extent 的物化、G-stage 发布与幂等 resident 结算（2026-09-13）

按用户离线期间的架构决策授权，继续§239的下一项。先从原FrameLedger、workspace
journal、private_mid与Frozen trap入口核对所有权，再用首次暴露、重试、篡改和容量
反例检验。Atlas仅提供本文件附近的调用者事实，实际源码与最终ELF决定影响范围。

物化不再另建backing owner。原extent记录增加512位resident mask，原Prepared/Committed
mask继续负责承诺占位；前者非空同时说明whole2MiB已清零并映射，4KiB位说明可交付的
具体页。只有完整原Committed Preserve请求及其range内的页可进入data plane；Prepare、
Aborted、错身份/映射epoch/页号都不能触及物理内存。首次物化整extent清零，再在原
private_mid写RW/NX叶、执行HFENCE，最后置位、增加实际Resident并返回GPA/原lease epoch。
已有extent中的新页仅清其4KiB，exact replay重验真实lease/PTE后直接返回，不重清内容。
确认Abort相邻Prepared页不能移除已物化页的extent；Committed仍无提前释放通道。

128MiB连续GPA窗口从启动arena末端0xC4600000开始，复用原private_mid尾部64槽，
原extent记录索引同时预留未来GPA槽，无新页表或地址allocator。允许未物化槽为空，
不是把所有承诺预先映射。Frozen trap的完整性检查现在逐项消费原journal的只读lease
投影，核对使用槽、空洞和窗口之外的整段tail；原boot-only路径仍要求tail全零。
boot resident scrub保留原arena，仅在外层完整trap重验的同一串行事务内检查启动区域。
M1原decision-hart限制保持，本地HFENCE不代表未来多hart closure。HS准入按原位图排除
已经记入实际Resident的runtime页，修正物化后未来demand双计费。

私有wire升级v2/canonical272B，240/248/256偏移承载page_index/GPA/lease_epoch；
264以后全零。Materialize成功只能是Committed与合法backing，失败/其他动作不能带
backing。页号只放传输页，WorkspaceMemoryAction保持1B，避免膨胀原Native/内核journal。
Native op7的validate/to_words/decode明确拒绝Materialize，公开ABI版本与权限不扩张。
原kernel adapter的普通request构造器同样拒绝它，实际fault消费留给下一项联合事务。

机械codec子任务经过主agent逐行复核：发现错误响应仍可夹带resident，以及窗口常量
漏加启动arena长度；前者由重算digest的反例覆盖，后者被原G-stage的静态不相交断言
抓住并修复。raw_hpa_gpa门最初把codec的3处`GPA`偏移常量命中为新增裸地址债务；该
常量实际是wire字段偏移，明确命名为GUEST_PHYSICAL_ADDRESS_OFFSET。没有改变检查器
或baseline，也没有把名称调整说成消除了3项架构债务；私有传输边界由源码与权限门核验。

新增真实原表测试使用对齐的2MiB host RAM、原FrameLedger租约与原journal，覆盖首次
整段清零、丢回复重试保留内容、邻页新物化、相邻Abort、假PTE/尾部叶/旧ledger拒绝。
另外覆盖未Committed/越界/身份漂移零data-plane效果，以及物化后的resident上界不双算。
两份当前源码的独立负例分别去掉整段清零、去掉replay早返回；实际原表测试均以101失败，
未修改生产源码。不能用编译失败冒充语义反例。

最终host：shared `--lib` machine-generation default/C4为252/257；kernel为948/980；
SYSTEM services为163/188。HS原FrameLedger/journal子集46项、含原aperture/reservation
等模块的限定owner harness69项通过，两组有重叠，不相加统计。owner harness保留原
硬件/平台边界stub，不把host测试说成真实trap或远程fence运行。

实际C4 HS最初完整栈为136896 bytes，超过128KiB：编译器将13904B的DTB发现临时帧
内联进initialize_formal_platform，与FrameLedger初始化叠加。给原discover_and_adopt_platform
固定inline(never)边界后，两代HS最深123040/123056 bytes，原128KiB门及9项证明器回归
通过。未保留旧失败ELF，失败值来自本轮工具输出；最终ELF/完整证明保留。
真实C4图从_start到原exchange_page与commit_materialize，后者反汇编包含两条memset
分支、首次发布后的本地HFENCE。resident位图使原PRODUCTION_LEDGER增加4096B至
347304B；没有新增物理表、独立arena或额度counter。

真实kernel两代全部46个runtime根与汇编边界通过，runtime上界231360/245760 bytes，
bootstrap为60800/61088 /65536 bytes；原runtime静态区13467648/13537280B不变。
Native MM两代通过原零relocation/装载形状门，入口上界19888/20288B，registry仍
281784/311600B。没有抬高任何生产栈预算。OpenSpec strict与原debt门通过。

最终ELF的大小、SHA-256、完整命令、源码hash、原始日志、负例和调用图均在
`target/review-2026-09-13/h3-resident-materialization/`，其中hs-artifacts.json、
kernel-artifacts.json、artifacts.json分别绑定三类实际工件。校验后只删除本轮独立
build目录与可重建host测试二进制，压缩较大反汇编文本，不清理全局缓存或用户文件。

本项只完成HS私有物化出口。下一步沿原kernel匿名journal解析完整请求，消费§238
已保留的ResidentPageId与VM leaf，联结实际fault/Pager、MM子resident结算与丢回复恢复；
不能把原boot Acquire/Seal或纯mm_core观察当成runtime授权。随后H4必须先关闭原
PTE/TLB/attachment/fault/device/scrub，再退款或复用extent。匿名grants、HS整代C4
准入继续关闭，没有Native首次fault/QEMU/完整十一根证据，5.3、H3/H4仍不勾选。


## 241. 原 kernel 预留页消费 HS 物化回复（2026-09-13）

继续用户已授权的架构实现。先对原匿名 journal、lifecycle layout、ResidentPageAuthority
和 mailbox adapter 作有界复核；实际 fault 仍要求 ServicePager，而初始 BootRoot 是
BootWired。不能为接通匿名页而放宽这个 gate 或把初始 seal 改写。因此本项先闭合两者
共用的原 resident backing 消费，后续仍沿既定 Pager/动态 view 联合事务推进。

原 Active MemoryControl 解析完整当前 MMReady/StartFact、目标 StartFact、generation、
Committed Preserve、原 layout/range 与预留 ResidentPageId。短期 projection 不可复制，
在同一 runtime mutation gate 内交给原 adapter，Native 不提供 operation、页身份或
物理 selector。发送前拒绝回收中、局部修改中或已经终结的页。adapter 的普通事务和
Materialize 共用原 work page，分别使用合法的请求构造器；回复逐项核对 owner/action、
完整 request、page_index 和 correlation，只有它能生成匿名 backing receipt。

Resident owner 消费同一个 AnonymousReserved 槽；HS 成功以后没有 Vacant 搜索或新分配。
HS 已完成清零，source 为 OwnedInitialized，boot content/Seal 字段保持零。Live 重试
重新读原 journal，验证 GPA、lease、claims、operation、physical workspace 后返回原页，
不改授权 epoch、private owner、attachment 或内容。冲突 backing、错回复、失联都保留
原 commitment 和 VM 元数据；NotSent 只描述本次发送，不构成旧尝试的退款证据。

对抗复核发现原 boot_identity 可选投影不能表达匿名来源，于是原 Live/Detached 存储改为
Boot/Anonymous/Gateway 分型；匿名只增 generation/lease，复用现有 operation/object/page。
进一步发现只改内存 equality 不够：D130 页集合摘要没有来源，BulkRevoked 也会丢来源。
两处补齐 origin，D130 摘要同时绑定 physical workspace。原公开 boot 观察只返回 Boot，
不能把 Anonymous 纳入启动 handoff。终态 custody 仍占身份，旧回复不能复活或再申请它。
匿名新绑定也排除未 scrub 的 backing；旧 TransportDetached 未存物理地址，存在时保守
拒绝新绑定，待原 boot 清理闭合再重试。旧 page+operation scrub receipt 不能代表运行期
extent/commitment 释放，三类泛用 recycle 与 bulk scrub 入口均拒绝 Anonymous。H4 不提前
实现，更不靠这种页级 receipt 退款；完整释放协议仍需原 lease 与所有外层 closure。

机械测试子任务经主代理复核后补强：将容量填满移到首次 bind 之前；重试在 Live 发布后
重新取原 projection；generation/lease 分别漂移，避免只改一个字段的错误 hash 也能通过。
新增原 journal/adapter 测试覆盖未提交、guard/越界、旧 target/generation、控制撤销与退出，
认证页号/operation/workspace/action/correlation 漂移，满表绑定、相邻页地址冲突、Live
状态保持、Detached/BulkRevoked 旧回复拒绝及旧 scrub 拒绝。部分安装/terminal 状态为明确
标注的故障注入，不能据此声称真实 PTE、bulk 或 Native fault 已运行。

两次受控生产源码变异分别删除页号关联检查、Live replay 的 resolved 相等检查；实际
关联测试与状态重放测试均以101失败。脚本 finally 逐字恢复原源码，随后完整 host
C4/default 分别990/949项通过。变异前后源码、hash、命令和日志保留；未以编译失败
充当语义反例。最后只调整一条注释措辞及格式化新测试文件，没有改变已验证行为。

实际两代 kernel ELF 都通过原汇编边界与46个 runtime 根证明。最深调用231456 bytes，
比§240增加96B，仍低于245760；bootstrap保持60800/61088，均低于65536。原 runtime
静态区仍13467648/13537280B。没有扩大任何栈、resident arena 或新增长期缓冲。新增窄
production aggregate 方法尚未被 formal fault 调用，链接器可消除它；这些实际 ELF 证明
的是已有路径回归，不能代签新方法的运行可达性。本轮 HS/MM 源码未改，不重复构建它们。

OpenSpec strict 与原 debt 门通过。首次 debt 扫描把新增解释性注释中的一个 GPA 词计为
611/610；改写为完整 guest-physical address 措辞后回到610。检查器/baseline未改，也未
把这个词法变化记作债务消除。真正的剩余缺口仍记录在原 MM-2/H3/H4 条目。

证据目录：`target/review-2026-09-13/h3-kernel-resident-materialization/`。kernel-artifacts.json
绑定实际 ELF；kernel-stack-summary.json、原调用图、negative-proof.json、完整日志与
源码/文档 hash 可复验。校验后只清理本轮独立 build 目录，压缩可重建的大型证明文本；
cleanup.json记录实际回收和最终磁盘余量，不清理用户文件或全局缓存。

下一项继续原 retained VM leaf、动态 view 与 BootWired→ServicePager 的真实激活交易，
再接 fault/IPC/install、MM 子 Resident 结算、H4/Native heap 和十一根 generation。匿名
client grants、HS整代guard继续关闭；5.3、完整H3/H4和OS目标均未完成。


## 242. Entropy 一次性装载原 FaultReply 密钥与 Native ABI 7（2026-09-13）

用户已授权离线期间全权架构决策。继续§241的 ServicePager 激活前，发现原
FaultDispatchAuthority 没有生产 arm 调用。D130-G 要求先取得启动随机密钥；不能把
Unarmed 当作可用状态，也不能为接 fault 而放宽 BootWired。此项先补齐原 owner 的输入。

选择 CurrentExecution 的窄 bootstrap 操作，由当前 Ready Entropy BootRoot 同步提交
32 bytes。内核不伪造 RandomInterface client，不扩展 ProcessSelf、Buffer 或权限表。
原 BootGenerationLedger 重查完整 StartFact、active generation、exact index/role 和 Ready，
已 Armed 在读取前拒绝。原 lifecycle/uaccess 逐页核对当前私有 SystemSecret RW/NX resident
范围；错误身份、零/溢出/非法范围、共享 custody、零密钥或部分读取失败均不 arm。
内核显式暂存区所有结果均 volatile 清零。原 mutation gate 内只发生一次 Unarmed→Armed。

Entropy 复用同一 ProductionEntropyCore DRBG，专用 domain 与普通 RandomFill 分离，仍共用
clock、reseed、字节/调用额度和 output sequence。Ready 只代表服务准入，不证明 CryptoReady；
受信 sealed Entropy 代码只在 CryptoReady 生成。密钥只在原私有 SystemSecret 栈上暂存，
同步 trap 后成功/失败都擦除显式缓冲；失败进入原 D90 终态，不自动重发已消费的输出。
未产生输出的 reseed 状态沿原 source 恢复流继续，没有第二套 RNG 或长期密钥页。

复核版本准则时否决了最初“新增操作但保留 ABI 6”的设想：此前未知的操作变成有效操作，
必须硬切 KernelABIRevision=7。CurrentExecution op5 只有 source，尾部 words 全零；
成功只返回空 payload。Native LP64 ABI ID v2、StartupData v2 保持原语义，普通平台
ABI_REQUIREMENT 正文/摘要域升级 v3。旧6经原声明/准入门拒绝，不建兼容分支。
规范迁至 native-abi-v7.1.md，引用、producer、golden 与实际链接的 corpus 同步更新。
独立 package fixture 用手写 preimage 先复现旧6摘要，再计算7摘要；未从被测 producer
抄答案，也未补丁修改 ELF header。普通 note carrier 与 Native content/closure 都重新链接。

四个受控生产源码变异分别删除 exact Entropy、读取前一次性、CryptoReady、私有源页门，
对应实际测试均以101语义失败。首次筛选器错误只运行0项，被判为验证失败后修正；
脚本 finally 逐字恢复源码，再跑完整回归。静态辅助审查未发现另一条绕过路径，但其旧文档
提示与当前文件不符，主代理以当前源码复查，没有将陈旧扫描当作缺陷证据。

扩展集成回归另发现两个既有测试问题，独立修正测试前提：四个 C4 根的 Ready preimage
错误消费随 feature 切换的 MM 常量，default 下全部失败，现显式绑定 C4 契约；重建 corpus
的新 provenance 公钥改变排序，双 key 测试须按既定 key_id 排序。没有改变生产准入或签名门。
编译、旧 ABI fixture、linker 选择和验证脚本错误均保留失败日志，不作为语义负例或“偶发”。

C3/default 与 C4 host lib：Entropy core24/24、Native adapter13/13、服务163/188、
shared332/337、kernel952/993。扩展 shared/runtime/services 测试657/687，与 lib 有重叠，
不能相加；packaging 两代各330项通过、原7项ignored保持，含实际 Entropy ELF producer。
Native content 的13个指令/startup QEMU 案例通过，其中3个故意错误的 harness 被拒绝；
它不运行 ScriptOS 内核或新密钥 trap，不能代签正式 BootGeneration。

实际18个 Native ELF 均过原装载形状门，两代 Entropy 从 _start 到 generate/提交可达，
原入口总栈12144/65536 bytes，新 install 帧240B；精确函数区间包含32个逐字节清零 store。
两代 kernel 新入口到原 ledger、uaccess 和 arm 可达，新增入口纳入原47个 runtime 根证明；
最高231456/245760 bytes，bootstrap60800/61088 /65536，新入口16688/16736。
未抬高任何栈预算。静态可达性与显式 store 不证明实际 boot 执行或所有编译器 spill 擦除。

checked 七根 machine profile 由最终实际 C3 ELF 整体生成并逐字复现，全部 kernel7/startup2，
未在旧hash上只改版本数字。原 formal verifier 的 Native 编译合同同步携带 stack metadata
并关闭 jump table，与被证明的实际编译参数逐项一致；用该原合同再次生成仍逐字相同。
provenance 输入沿原公开 test-only roster 与固定观察标签，只是离线 checkpoint，不是
生产 build attestation 或十一根整代 generation。HS/kernel 仍按原 machine 消费契约构建。
实际 HS 两代最深123040/123056 bytes，原128KiB门及9项证明器回归通过；
kernel 原静态 runtime 区13467648/13537280 bytes不变。OpenSpec strict、原debt门和
当前改动区格式检查通过；不把大工作树既有格式差异混入本项。

全部证据、实际 ELF/hash、命令、调用图、反例与磁盘清理记录保留在
`target/review-2026-09-13/h3-fault-key-arming/`。后续仍须闭合原动态 view/ServicePager
激活、retained VM leaf、真实 fault/IPC/install、MM 子 Resident、H4/Native heap 与十一根
整代。匿名 grants、HS 整代 C4 guard 保持，5.3、H3/H4 和 OS 总目标均不勾选。


## 243. 原 fault owner 的首次 pager 激活与启动前缀保护（2026-09-13）

继续用户授予的架构决策权，先复核 StartPrepare、初始 view lease、动态 mutation、匿名
layout seal 与 D130 关闭。关键约束是：BootRoot 初始 seal 只能 BootWired，MM Ready 后
允许的是新的非关键动态 mapping，不能把旧启动页整体改成 pageable。原匿名 journal
也仍消费不可变的 BootWired seal。因此不改初始 seal，不增加第二张每页 pager policy 表。

实现复用原 AddressSpaceFaultSlot 的 initial_view_count/digest 和原 view 连续前缀。
该前缀只随 D90 整 owner 释放；原动态 revoke 的 prepare 与 commit recheck 都拒绝它，
dispatch 即使已取得 ServicePager 也不为这些页创建 pending/reply。动态 view 使用原数组
后续空槽和同一单调 epoch。原 owner_identity 中的 BootRoot origin 表达历史，不新增
常驻字段、dispatcher、页权威或恢复 registry。

首次激活增加 move-only 的 PreparedBootPagerActivation。只读预检要求 Armed、Published、
exact Process/LifecycleEpoch/BootRoot origin、原初始 digest、唯一原始 Bound Thread；
同时检查 Thread 的物理槽位与其身份一致。pending、D130 reservation、冻结或任何错配
均在写入前拒绝。临时 plan 固定当前 view count/digest 和 next epoch，commit 重跑预检，
之后只切当前 pager_mode 和原 Thread 的 dispatchable 位。相同 binding 重放只观察已完成，
另一 binding 拒绝。原 current-view 摘要已经包含当前 route，无需另加版本计数；竞争
latent mutation、旧 dynamic prepare 及旧 release 证明不能跨过 route/view 改变。

三项新增测试覆盖初始 code/stack 不派发、不撤销，动态 Reserved view 的可信 fault 身份
和新 epoch，exact replay、不同 PagerEpoch、错 owner/lifecycle/origin、初始前缀漂移、
首 Thread 消失/错槽、D130 reservation 与 freeze、双向 latent prepare 竞争，以及原 typed
fault-domain release 在 route 漂移后失败、恢复后关闭全部 owner。最终 kernel C3/C4 全库
955/996 项通过。四类受控源码变异分别移除 Wired dispatch、Wired revoke、当前 view
复核和 D130 门禁，均由对应测试实际返回101；每次恢复原源码。随后仅格式化本项修改
区，保留原工作树35处既有格式差异；归档以 rustfmt canonical equality 证明变异基准与
最终源码只有格式差异，最终两套回归和生产 ELF 使用恢复后的最终源码。

真实两代 kernel ELF 重建并通过原47个 runtime 根与汇编边界。runtime 最深均为
231456/245760 bytes，bootstrap 为60800/61088 /65536 bytes；原静态 runtime 区仍为
13467648/13537280 bytes。没有增加生产栈或静态 owner 容量。新激活方法当前没有
production caller，最终 ELF 没有 activation 符号；这些证明只覆盖既有正式入口回归，
不代表激活已在 kernel trap 或 QEMU 执行。HS、Native 和 ABI 本项未变，不重复构建它们。

外层尚须从 immutable BootServiceSet 与原 Ready MM 取得 exact pager endpoint、独立
PagerEpoch 和 fault 保留容量，联结动态 mapping 的原生命周期/VM事务。一般 MM Endpoint
Invoke、MemoryControlEpoch、字段合法的 PagerBinding 都不能代签 kernel-fault origin；
源码注释明确要求外层授权，不能直接发布此窄机制。随后接正式 FaultBlocked/typed IPC、
MM 解析回复、原预留 VM leaf/Resident 安装、子 Resident 结算和 H4。M1 的 pager death
沿整代 D90；文档中的在线替换 RecoveryBinding 属于后续范围，不混入首次激活。

独立只读复核未发现本项前缀覆盖、Prepared 竞争或 ABA 漏洞；其 legacy trap 引用不作为
正式链证据，实际调用者边界由全 kernel source 搜索和最终 ELF 另行核对。OpenSpec strict、
原 debt 与当前修改区格式门通过。证据与磁盘记录在
`target/review-2026-09-13/h3-pager-activation/`。匿名 grants、HS 整代 guard 保持，
onlyActiveBatch 仍为 C4-ELEVEN-ROOT-PREPARATION，5.3、H3/H4 和 OS 总目标继续开放。


## 244. 原 FaultWait 保留捕获事实并支持一次性 pager pull（2026-09-13）

上一轮已经改变权威源码并完成验证，属于有效进展。本轮继续 MM Ready/Endpoint/fault
生产链，先核对原记录能否承受队列拥塞。发现 `dispatch_fault` 只临时返回完整 Context，
原 FaultRecord 有 access/kind，却没有 instruction_pc；把临时返回值塞入普通 Invocation
既会丢掉失败重试的来源，也会争抢 ordinary IPC 对象。按照既定 per-Thread reserve/pager
pull 语义，直接使用原 FaultWait 保留事实，不新增 payload 队列或第二张请求 journal。

捕获改为只返回 `Captured(FaultId)`，不产生 reply capability。原 record 增加 PC 与
delivered，保留原完整 binding、mapping/epoch、page GVA、access/kind。ChargeOwner 仍从
受 pending 引用保护的 exact view 读取，不从当前 sender 推导，也不另存一份 charge。
authority 只增加一个轮转起点；每次成功接收才推进，避免低槽位不断 refault 饥饿高槽位。
原 Thread 槽就是 backlog，每个请求直到原 terminal 提交才归还 AS pending 预算。

PreparedFaultDelivery 是 move-only 内核临时值。preflight_next_fault_delivery 只扫描
未接收记录，按 exact endpoint/pager/PagerEpoch 选择 Published owner；prepared recheck
再次确认同一 fault generation、完整 owner、view/epoch/权限与初始 Wired 前缀。外层的
Ready/Endpoint 授权、输出复制与 readiness 预检还须在同一 runtime gate 内完成。任一
失败或放弃不改变 delivered/cursor/pending；commit 才置 delivered、推进游标。两个
相同 preview 只能提交一个，MM 已接收的请求不再由 pull 重复交付。

Reply 除原 exact caller/one-shot MAC 外，还必须已接收且 record/current PagerEpoch
相同。原 FaultReplyCapability 域硬切 v2，MAC 包含捕获 epoch；即使当前同一 pager
identity 与记录一起漂移到另一 epoch，旧 handle 也不能通过。没有新增 Native 操作或
公共 HandleType，此 MAC 尚未进入生产 wire，不需要为内部域变化再切 Native ABI。

接收会改变原 pending 记录，因此 D130 也必须感知它。fault_domain_snapshot 从原
Pending/Terminal 记录临时派生摘要，绑定 thread/fault generation、dispatchable、delivered、
pager/mapping epoch、GVA、PC、access/kind；process/lifecycle/AS/origin 和完整 view 仍由
原外层摘要固定。D90FaultDomainRelease 域硬切 v2，不增加持久摘要字段。捕获、pull、
reply 和内核主动取消都服从原 D130 reservation。freeze/pager death 保留 pending，旧
delivery plan 不再提交；最终仍由原 D90 whole-owner closure 归还槽与 generation。

五项新测试覆盖失败接收后同事实重试、preview 无权提前 Reply、重复 prepare/receive、
next FaultId 代际、轮转饥饿、错 endpoint/pager/epoch、D130/freeze/death、旧 epoch MAC，
以及七类捕获字段漂移使原 release 证明失效。既有 fault 测试现在经过真实 receive 再
reply，没有加 production 兼容分支。一次新增 release fixture 测试遗漏原已发布首 Thread，
被原逆集合检查拒绝；补齐真实 Thread 集后最终 C3/C4 全库960/1001通过。早期编译错误
和失败 fixture 日志保留，不算有效反例证明。

最终七类受控变异分别移除 D130 主动取消门、一次接收门、Reply 接收门、轮转、epoch
MAC、D130 接收门和捕获记录摘要，均由对应测试实际返回101，排除编译失败与零测试。
每例恢复同一最终源码。独立只读复核未发现权限、失败副作用、初始化遗漏或账务漏洞。
源码中 capture/pull/receive 仍无正式 caller；最终两代 ELF 只保留已被 D90 调用的
fault_domain_snapshot，不保留新 pull/commit 方法，不能据此声称 kernel fault IPC 已运行。

真实 C3/C4 kernel 重建，通过原47个 runtime 根与汇编边界。runtime 最深仍为
231456/245760 bytes，bootstrap 60800/61088 /65536 bytes，原静态 runtime 区
13467648/13537280 bytes不变。新字段与临时摘要没有抬高任何生产预算；不以原静态区
大小不变推断结构体没增加字段。HS、Native 与公开 ABI 本项未改，不重复构建。
OpenSpec strict、原 debt、diff 与本轮修改区格式门通过，保留35处既有格式差异。

证据、实际 ELF/hash、重放脚本、最终源码基准和磁盘清理记录在
`target/review-2026-09-13/h3-fault-pull/`。下一步继续 exact Ready MM/BootServiceSet
与 typed Endpoint/wire/readiness、正式 FaultBlocked 调度、动态 mapping 联合激活及
VM retained leaf/Resident 安装，随后 MM 子 Resident/H4/Native heap 与十一根整代。
匿名 grants、HS 整代 guard 和原 onlyActiveBatch 保持，5.3、H3/H4 与 OS 总目标仍开放。


## 245. MM Ready 与原 Published Endpoint 联合授权首次 pager（2026-09-13）

继续用户授予的架构决策权。本轮从 §243 的机械激活与 §244 的原 FaultWait 往外连接
真实 Ready/Endpoint 权威，先对照 MM Ready、MemoryControl、完整 StartFact、发布 permit
和当前 HandleTable。决定复用 MM 已有 SystemMemory Endpoint，fault 是内核专有接收
来源；普通 SystemMemory Invocation 保留原策略，不能生成 FaultContext，也不取得
fault reply 权限。请求仍留在原 FaultWait，不新增 Endpoint、Invocation 队列或常驻 registry。

对抗复核发现，若要求 target 也先 Ready，Package 必须用 heap 完成验证、验证后才能
Ready，会形成循环依赖。因此 MM 必须 Ready，target 只须完成 StartCommit 且当前完整
事实有效。M1 MM 只有一个 Thread，禁止其自身 AddressSpace 绑定自身 pager；其关键
路径继续 Wired，不添加递归 pager。首次 PagerEpoch 从本 BootGeneration 的 1 开始，
不由 MemoryControlEpoch 或 Endpoint publication epoch 转换。MM 死亡沿整代 D90，
本窗口不做原位替换。per-Thread fault ceiling 为 1，per-AS ceiling 来自原全局 Thread
槽容量；所有 AS 共同受实际 FaultWait 槽约束，不按每个 AS 另造保留量，也不借 ordinary
FIFO 容量。生产原容量32未变，host三根夹具使用其真实容量3。

原 ledger 新增只读 `active_mm_pager_owner`：核健康 Active 代、原 Active control fact、
MM root/Ready 位和双方完整启动事实，拒绝 MM self pager。原 boot_runtime 组合再读
lifecycle 的 Live MM/target StartFact、MemoryControl 当前 Active fact、MM 持有的唯一
原 control capability 和 canonical provider capability。control 在这里是 Ready owner 的
观察权，不是执行 MemoryControl 操作；仍检查 owned、deadline 和 revocation。Endpoint
要求 Receive/WaitReceive、owned、唯一 exact object，且 Published route 的 provider、
package/workspace、interface/revision/opset 与 MM 当前身份及本版契约一致。

`PreparedReadyBootPagerActivation` 是短生命 move-only plan，只保存原事实的快照与
§243 的 fault plan。commit 在第一项写入前重跑全部授权，比较 active fact、两份完整
capability、完整 route（包括独立 publication epoch 与原 policy seal）及完整 fault plan。
没有拿整个当前 HandleTable 冻结 MM 无关的 runtime Buffer 操作。旧计划在能力仍合法
但被收窄、能力关闭、control Revoking、Endpoint Closing、目标冻结或 D130 reservation
后不能提交。剩余动态 mapping/VM 预检必须先完成，激活只应进入同一 gate 的不可失败
提交尾段；独立激活没有公开 Native 操作。原初始 seal/view 前缀和 PTE/attachment 不变。

测试没有使用两根 `freeze_production_boot`：复核发现它的 MM 只有 PM client，没有自身
Published Endpoint。新的 helper 复用原三根 production materializer、真实 MM import/Ready、
MemoryControl、Endpoint permit 和生命周期，按编译合同选择 C3/C4 MM policy，启动第三根
但不为它发布 Ready。原三根夹具的其它策略未改；host resident gateway 和已 Armed 测试
key 只替代其环境，不构成 Entropy/QEMU 证据。四项测试覆盖未 Ready MM、self pager、
完整 StartFact 漂移、错误/过期 clock、pre-Ready target 正常激活、过期 prepare 后重试、
竞争计划一次提交、能力收窄/关闭、control revoke、provider death、fault freeze，以及
真实 MM D90 后历史 Ready fact 仍可读却不能再授权。后一项首版漏了原 WaitCore 的 MM
Thread bind，被 D90 返回 StaleHandle；补齐真实绑定后通过，没有放宽生产门。另一处
早期测试把历史 getter 返回误写为 Option，编译错误日志保留，不计作反例。

最终 C3/C4 全库964/1005项通过。五类受控源码变异分别移除 capability equality、self-pager
门、反向要求 target Ready、跳过外层提交复查及错误绑定 fault capacity，全部由对应
真实测试返回101；排除编译失败与零测试。每例 finally 恢复源码，最终校验所有变异源
SHA 与当前源完全一致。只格式化本轮修改区；原工作树其它格式差异没有混入。

真实 C3/C4 kernel ELF 重建并通过原47个 runtime 根及原汇编边界。runtime 最深仍为
231456/245760 bytes，bootstrap60800/61088 /65536 bytes，静态 runtime 区仍为
13467648/13537280 bytes。没有扩大预算。源码调用核对和最终 ELF 符号检查共同确认
新 Ready 授权组合尚无正式 fault caller；这些 ELF 结果是原入口回归，不能代签其运行
覆盖。HS、Native、公开 ABI 没有变化，不重复构建。KernelABIRevision 仍为7。

OpenSpec strict、原架构债务门、diff 和修改区格式门通过。证据位于
`target/review-2026-09-13/h3-pager-ready/`，保留实际 ELF、脚本、源码 hash、失败日志
和本轮相对 before 快照的差异；仅删除本轮 `target/h3-pager-ready-build` 并压缩大型
反汇编。原用户工作树及其它构建/证据不清理。

下一步继续实际 typed fault receive/wire/readiness、正式 FaultBlocked 调度、动态 mapping
与原 VM retained leaf/Resident 的联合安装，再闭合 MM 子 Resident、H4、Native heap 和
十一根整代。是否新增 Endpoint intrinsic operation 与新的 ABI 必须按完整生产契约一起
实现，不能把普通 ReceivedInvocationEnvelope 冒充 FaultContext。onlyActiveBatch 保持
C4-ELEVEN-ROOT-PREPARATION，匿名 grants 和 HS 整代 guard 保持，5.3、H3/H4与总目标开放。


## 246. 原 Endpoint 的 ordinary 更新保留共享 source 位（2026-09-13）

继续 §245 的同一 MM Endpoint 决策，核对 typed receive 接线前的真实通知路径。原 enqueue
发布1，direct receive 发布0或1，bounded prefix 最后也发布0或1；WaitCore 把这个值当作
完整 readiness。加入 fault level 后，任何 ordinary 入队/接收都可能清掉另一来源的位。
这是现有正式路径必须先解决的聚合问题，不能通过新增 Endpoint、WaitSource 或第二条
sequence 绕开。

保留原 WaitCore/source/event proof，只增加只读 `readiness_after_update` 投影：检查非零
owned mask 和值没有越权位，读取原 source 代际/sequence，在同一 gate 内得到
`(current & !owned_mask) | owned_level`。sequence 已到终态上限则拒绝。普通 enqueue 和
direct receive 只负责 RequestAvailable 位；批量 receive 的 prefix 仍只保存 FIFO 终态，
在 narrowing/classification 完成后、联合 WaitCore preflight 前才计算完整位图。因此
prefix 准备后变化的另一来源不会被早先观察重新覆盖。

没有新增 WaitEvent、持久位图、queue 或 registry。聚合值随即进入原 move-only event
proof，原完整 source before/after、generation、sequence 和未来 WakeBatch 约束提交。
陈旧 event 在原线性化 fence 前 fail-stop，不会回写旧 source。D90 仍 DestroySource；
Device/Invocation 的 `consume_readiness_exact` 是整来源 ack，当前没有 Endpoint caller，
不为未来 fault 改写这些独立语义。shared/native/kernel ABI 没有变化，仍为 ABI7。

对抗复核还确认：WaitResult 本来返回整个 source readiness，sequence 变化即使没有命中
interests 也会产生 Success。不能只在 kernel 发布新位，后续必须一起接 canonical MM 双
interest、Native 解码和 typed fault receive。其它 Endpoint 仍拒绝新 interest。fault level
须从原未接收且当前可交付的记录派生；pending 包含 delivered、Frozen/PagerDead 及 D130
reserved 记录，不能直接用 pending!=0。捕获、接收和这些状态转换都须进入原联合事务的
就绪预检/提交。这部分尚未接线，本轮测试的第二位只是内部 sibling producer 夹具，不能
作为生产 FaultContext/Reply 已运行的证据。

两项新测试覆盖 sibling level 下 enqueue、narrowed prefix、direct receive、聚合前另一个
来源变化，以及非法 mask、sequence-only 唤醒、完整位图返回、陈旧 event、终态和 source
ABA。原完整 bounded receive 测试增加 sibling 位：先预检/放弃，再一次提交 expired、
completed 与 live 前缀；真实普通 Reply/附件/审计路径保持，队列清空后另一位仍在。
四类受控变异分别删除共享聚合、让 enqueue/direct receive/bounded receive 整字覆盖，
全部由对应实际测试返回101，排除编译失败与零测试；每例 finally 恢复源码。

最终 C3/C4 全库966/1007通过。真实两代 kernel ELF 重建，原47个 runtime 根和汇编边界
通过：runtime最深231456/245760 bytes，bootstrap60800/61088 /65536 bytes，原静态
runtime区13467648/13537280 bytes不变。实际 ELF 保留 `readiness_after_update` 和原
enqueue/bounded receive，原反汇编调用图确认 enqueue 调用该投影；这是正式 ordinary
入口的回归和接线证据，不是正式 fault IPC 的执行证据。HS/Native 未改，不重复构建。

OpenSpec strict、原 architecture-debt、diff 与本轮格式门通过。证据、重放脚本、实际
ELF/hash、源码相对 before 差异与清理记录在 `target/review-2026-09-13/h3-endpoint-readiness/`。
只清理本轮专用构建目录并压缩本轮大型反汇编，其它用户文件、缓存与历史证据保留。

下一步仍沿实际 typed fault wire/receive/reply、FaultBlocked 与匿名 mapping/VM 联合提交
继续，公开 intrinsic operation 要与 Native 及 ABI 工件整代切换，不能借普通 Invocation
信封或 ReplyHandleTable 承担 fault。H3/H4、Native heap、5.3 和十一根整代保持开放，
onlyActiveBatch 仍为 C4-ELEVEN-ROOT-PREPARATION，匿名 grants 和 HS 整代 guard 不变。


## 247. 匿名 Reserve 占原 view 槽，Committed 联合发布（2026-09-13）

§245 的 Ready pager 授权已有机制，但真实匿名 Reserve 仍未占 fault view 容量。若只在
HS Prepare 前检查空槽，等待 Commit 期间另一动态映射可以取走容量，使 HS 已承诺而
内核无法发布。本轮沿既有 op7、runtime reservation 和 FaultDispatchAuthority 完成这段
正式链路，不新建 registry，不跨 HS 持有阻塞退出的 AS mutation token。

在原 MappingViewState 增加 Prepared。Prepare 先完成两侧全部身份、区间、PTE holes、
空槽与 Armed 检查，再占原 view 槽和 lifecycle AnonymousPrepared。Prepared 占 guard
范围、槽位及 AS-local epoch，参与原 current-view count/digest；generic install 不能请求
此状态，fault 查找、PTE 安装、公开 live/frozen/D130 view 观察和普通 revoke 均不能使用。
BootWired 初始前缀、initial seal 和 PTE 不变。不存在独立的匿名 view 数组或计数账。

原 MemoryControl journal 确认 HS Committed 后仍记录原 AnonymousReserved；正式 op7 的
返回尾段从该 journal 读取 exact reservation，重验当前 Ready MM、live full StartFacts、
原 control/Endpoint 能力及 Published route，完成剩余区间/PTE holes 预检后，同一 gate
联合首次 pager 激活和 Prepared→Reserved。共同 Ready 授权逻辑由 §245 原组合抽出复用，
没有让普通请求选择 pager。发布沿用 Prepare 消耗的 view epoch。以后同一 pager 的其它
mapping 可以在原 fault pending 时发布；只有 BootWired 首次激活要求没有 pending。

新 Preserve 在 HS/resident/VM 操作之前要求 exact published Reserved view。发布重试在
已经 Reserved 时允许该映射后来安装 PTE，不能把合法驻留页误判为新映射冲突。尚未发布
时仍检查完整 data/guard holes，不能只排除自己的 runtime slot 就忽略实际页表。

不确定 HS 结果保留双方原槽。明确 Abort 或证明未发送的 Prepare 才释放原 Prepared view
和 runtime reservation，已消费的 view epoch 永不回退。HS 已 Committed 而本地发布失败
时保留原 journal/槽，重试补完发布，不重新发送 Prepare 或退款。Frozen/TerminalRollback
的晚到 Commit 只返回原 HS commitment 的已确认观察，保留 Prepared view 待 H4；不重新
发布、不唤醒、不要求旧目标重新 live。D130 reservation 仍阻止局部观察/修改，原匿名
runtime reservation 仍阻止 whole-AS 提前释放，H4 未被本轮偷偷放宽。

对抗复核确认两种 epoch 必须分开：op7 mapping_epoch/MappingRecord.generation 继续是
sealed layout generation；FaultContext.mapping_epoch 是内核 AS-local view epoch。后续 MM
按完整 target、MappingId、GVA 查原 registry，取得自己的 layout generation 供 HS/op7
使用，内核 epoch 只绑定和回显 reply。修正文档中暗示两者可以直接比对的查表表述，未改
现有 wire/ABI。KernelABIRevision 仍为7，匿名 grants 与 HS 十一根整代 guard 保持关闭。

测试覆盖实际原 view 容量耗尽、并存动态映射、Abort 后 epoch 不复用、Prepared 的 live/
frozen/D130 观察隔离、陈旧冻结发布计划、发布前 PTE 冲突与发布后 exact replay。真实三根
materializer/MM Ready 夹具验证当前能力过期拒绝、联合发布后 raw fault 捕获的 exact身份
和 view epoch，以及 pending 时的第二映射发布。该夹具模拟 HS Committed 边界，实际 op7
接线另由正式 ELF 保留与调用路径核验；它不构成真实 trap/FaultBlocked/MM fault IPC/PTE
成功的执行证据。只读独立复核没有发现需要立即修复的权限绕过或丢账路径。

最终 C3/C4 全库966/1012通过。验证中修正了 C4 专属方法缺少 feature gate，以及局部格式
工具重排 import 导致测试导出丢失的问题；本轮格式工具禁用 import/module 重排，重新
运行最终源码全库。六类受控变异分别让 Prepared 可被 fault 看见、Abort 回退 epoch、
跳过联合发布、跳过 Preserve publication gate、跳过发布前 holes 检查，以及让 exact
published replay 重新拒绝已有 PTE；全部运行对应单项测试返回101，排除编译失败和零测试，
各例 finally 恢复原源码并核验 SHA。

两份真实正式 kernel ELF 重建，原47个 runtime 根、bootstrap 和汇编边界通过。最深
runtime231456/245760 bytes，bootstrap60800/61088 /65536 bytes，静态 runtime区
13467648/13537280 bytes 均保持原预算。C4 实际反汇编调用图从 MM capability 经原
layout dispatch 抵达 view reservation 和 Ready publication，再到原 view commit；没有
通过测试 keepalive 伪造正式 caller。OpenSpec strict、architecture-debt、diff 与本轮
格式门通过。HS/Native 未改，未重复构建；没有声称十一根 QEMU 或实际 fault IPC 运行。
只清理本轮专用构建目录与压缩本轮大型反汇编，保留源码 before/after、ELF/hash 和日志。

证据目录：`target/review-2026-09-13/h3-anonymous-view/`。后续继续真实 typed fault wire/
receive/reply、FaultBlocked 和原 VM retained leaf/Resident 联合安装，再闭合 H4、Native
heap 与十一根整代。onlyActiveBatch 仍为 C4-ELEVEN-ROOT-PREPARATION；5.3/H3/H4 与总目标
保持开放，不把本轮成功的 Reserve/view 发布当作首次端到端匿名缺页成功。


## 248. ABI8 fault IPC、FaultBlocked 与匿名页安装（2026-09-13）

本轮把 §245–247 的原 pager/view/readiness 机制接到正式陷入和 Native MM。捕获复用原
FaultWait 槽；Thread 进入独立的 FaultBlocked，保存原 PC/寄存器，不伪造 WaitId。MM 原
Published Endpoint 的第二位表示当前可交付且尚未接收的 fault，普通 FIFO 继续只更新第一位。
捕获、deschedule、未来唤醒与下一线程 VM switch 先联合预检，提交后再恢复下一线程或 idle。
没有第二条 queue、WaitSource 或 fault registry。

公开接口整代切到 KernelABIRevision 8，定量权威为 `native-abi-v8.1.md` §6.2。canonical
Ready MM 经 intrinsic FaultReceive 取得 192-byte ReceivedFaultEnvelope，经 FaultReply
提交 48-byte immutable ControlBuffer。receive 的完整目标/权限与原 raw delivery plan
预检后，先清 revision、写正文、最后发布 revision；所有可能失败的 user copy 完成才消费
原 delivered 状态。reply 的原 MAC、当前 MM/Endpoint/PagerEpoch、fault generation 和
内核 view epoch 均在 HS 操作前验证。普通 Invocation/ReplyHandleTable 不承载该协议。

C4 MM 从原 committed anonymous range 取得完整 owner、目标和自己的 layout generation；
内核 view epoch 只随 capability 回显。只有 NotPresent 的 Read/Write 可请求 Install，
Execute、非匿名及其余策略均 Reject。内核从原 MemoryControl journal 找到 exact backing，
经真实 HS Materialize 与原 ResidentPage 绑定，再联合 retained VM leaf/attachment 安装
RW/NX PTE。已由 HS 清零的 ExistingResident 不重复清零。只有 Installed 才把同一 live
目标、同一 Thread generation、同一 PC 的 FaultBlocked 改回 Ready，MM 才增加原子 resident
账。VM prepare 失败会撤销临时安装保留，原 Live backing/commitment 留给重试，不能退款。
C3 同样接收 fault，但没有匿名物化策略，只回复 Reject。

Reject/Fail/Cancel 先冻结原目标，再消费原 fault。ordinary 走原 D90 联合事务；PM 是
不同目标，不能把正在执行回复的 MM 当作退出者。PM 路径把原 D90 计划留在 MM 内核栈，
跨栈 continuation 完成 PM freeze、fault terminal、唤醒与 source plan 擦除，切换 idle。
MM 仅保留 Ready 记录供整代 D90 继续处理，这条屏障不恢复 MM 或任何用户态执行。

对抗复核补掉了三处易漏边界：MM resident 更新先检查再写，避免错误返回后账已变化；
reply 的成功 action/detail 必须与请求一致；Snapshot/Invoke 后每次都 Close，Close 失败
即进入原 fail-stop，不能重试一个可能已经 Installed 的回复。每个 fault 的 Install 使用
固定 deadline；WouldBlock/暂时容量问题重试不延长。明确资源或完整性失败、Install 超时
转同一 capability 的 Fail，仅此转换新建一次固定 terminal deadline；终态超时进入原 MM
故障收尾。不把 unknown 当作未提交，不做 resident/commitment 退款。

验证使用 Homebrew Rust 1.97.1 做 host、nightly-2026-07-20 做真实 RV64，生产构建不设
RUST_MIN_STACK。C3/C4 的 kernel 为973/1020，shared340/345，system-services163/192，
runtime-native各15项通过，相关 integration 通过。packaging 两模式各330项通过，另各有
7项既有测试忽略。首次 packaging C3 的一个固定 PackageRevision 摘要失败：该摘要按契约
包含 KernelABIRevision，ABI8 使旧期望失效；更新独立 golden 后 C3 库113项通过，原217项
integration无需重跑，C4完整330项通过。失败日志保留，不用最后结果遮掉首次失败。

六项受控变异分别跳过 delivered gate、MAC、view epoch、D90-before-terminal、exact PC，
以及 VM reservation 失败后的 Resident abort。每项都实际运行对应行为测试并返回101，
排除编译失败与零测试；finally 恢复源码并核 SHA，随后完整 C4 kernel1020项再次通过。
测试还覆盖 capture/delivery prepare 放弃、竞争/代际变化、Frozen 拒绝恢复、一次性终态和
原真实 committed MemoryControl 夹具下的失败重试/安装。HS receipt 的 host 夹具不是实际
HS trap 往返，不能据此宣称端到端缺页成功。

真实 C3/C4 kernel 均重建，把4个 fault 入口加入原调用图门，共51个 runtime roots，汇编
边界及完整深度通过。两模式最深仍231456/245760 bytes；bootstrap60800/61088 /65536。
C4 capture、MM fault、ordinary terminal、PM terminal 分别218176、196240、195104、131760
bytes。原 FORMAL_RUNTIME_STORAGE 仍13467648/13537280 bytes。Thread/idle256KiB、entry
预留16KiB、HS128KiB均未提高。HS 同样编入更新后的 exact-seven profile，已补建两份
真实 ELF 并通过原汇编与完整栈门，C3/C4最深123040/123056 bytes。实际 ELF 与 SHA
保留在本轮证据目录。

18份真实 Native ELF 的 shape 均通过，完整 `_start` 深度15份通过原65536-byte门；MM
C3/C4为19888/20464。另登记独立 NATIVE-STACK-1：raw-store C3/C4为118448/118480，assembler
C4为184528。用相同算法检查上一轮 ABI7 ELF 得到相同值，证明超限在本轮之前已存在。
raw-store 路径经过 ref mutation/编码/BLAKE3；assembler 的 prepare_inputs 单帧154752。
这是当前保守资源门失败，不能直接声称发生动态越界；也不能把15份通过写成全量 Native
通过。后续沿原 owner 存储及 H3 heap 单独闭合，不混入 fault 改动；十一根资源门继续阻塞。

ABI8 的真实 native-content corpus 重建两次，14个自文件逐字节一致；native-closure
重建并校验45个 checked 文件。独立 fixtures、provenance、测试 builder roster 和 exact-seven
profile 同步更新。corpus使用本轮离线测试签名键，非生产信任。QEMU startup harness 的
13项检查通过（含3项预期失败的 harness 负向），只证明 Native 启动指令边界，不证明
VS fault→MM→HS→原 PC 恢复、D90 fault 终态或十一根整代运行。

本轮使用单一 `target/h3-fault-ipc-build`；源码 before、受控变异、命令/退出码、真实
ELF/哈希与失败记录保留在 `target/review-2026-09-13/h3-fault-ipc/`。MM anonymous tests
的完整修改前副本缺失，独立标记该证据缺口，不把当前文件冒充 before。只清理本轮可重建
构建目录并压缩本轮大反汇编，记录清理量，不触碰其它缓存或历史证据。

OpenSpec strict、原 architecture-debt、diff 和本轮变更格式门通过。清理本轮构建目录
及补验 HS 的可重建产物共3104900KiB，并压缩24份大反汇编；最终磁盘可用
44467335168 bytes（约41.4GiB），清理过程见 `cleanup.json`。

下一步先沿原 commitment/lease 闭合 H4，再补真实 fault 运行证据、Native heap 与资源门。
匿名 client grants 和 HS 十一根 guard 继续关闭；onlyActiveBatch 仍为
C4-ELEVEN-ROOT-PREPARATION，5.3/H3/H4与总目标不勾选。构建和 host 闭环不足以放行
第一次公开 anonymous touch。


## 249. HS 原 commitment 的 Release 与真实 scrub/revoke（2026-09-13）

§248 的安装链已接到原 HS backing，但其反向生命周期只有 Prepared→Aborted。
Committed 无论是否物化都不能 Abort，D90 也没有合法方法返回它占用的 Preserve/extent。
本轮沿 D122 的关闭顺序补 HS 层；不把未物化的 Committed 当 Prepared 处理，也不另外
建一个 decommit registry。kernel sender、MM收尾和完整H4仍在后续同一链上。

私有 WorkspaceMemoryGateway 硬切v3，固定272/4096-byte布局不变；新增Release=6和
Released=4终态，规范归入 `workspace-memory-gateway-v3.0.md`。请求仍绑定原operation的
完整generation/workspace/object/mapping/range/method。Prepare/Commit/Abort/Materialize
均不能复活Released；只有Observe/重复Release返回原终态。Native ABI8不变，op7仍只接受
原Prepare/Commit/Abort/Observe、Reserve/Preserve与三态观察，codec和MM都明确拒绝新
private Release/Released，未通过“新增enum variant”静默扩大Native权限。

原HS journal的Release先查exact Committed，再检查所有涉及extent的lease、mask、
resident⊆mask、其它活跃operation的非重叠约束、G-stage实际表项和最终quota减法。
全部预检通过后才进入同一序列化owner的提交。没有新增持久字段、容量、可复制lease
或第二份quota；原ops保留Released tombstone，lost reply不会二次清零、扣账或释放
同地址上后来出现的新promise。原operation容量满时仍拒绝新Prepare，不覆盖旧结果。

数据面直接扩展原BootPrivateApertureMap。其它range仍resident时保留G-stage leaf，
只scrub当前range；最后resident关闭而另有Prepared/Committed mask时撤leaf并fence，
保留lease。只有最后mask关闭才scrub整个2MiB extent并归还原move-only lease。数据面
完成以后才减少原parent Preserve/resident账并发布Released。VirtualReserve须等同
object/mapping的Preserve全终结且没有extent，才释放包含guard的virtual账。对象slot/
mapping id用于新VirtualReserve时推进generation/epoch，旧终态不能修改新一代。

对抗复核重点不是只查计数。真实CPU内存夹具先在页7写入旧内容、页9保留另一operation
的内容；Release页7–8后前者必须清零、后者保持且leaf不变。同range重新Commit/写入
以后重放旧Release，新内容与quota必须保持。最后resident消失但有Prepared页时检查
leaf为零、lease仍Live，再Commit该Prepared页并重新物化；最后所有mask关闭则整个
extent清零、leaf为零、原lease归还。重新claim同位置必须得到更高lease epoch，旧
Materialize被拒绝。此测试复用原FrameLedger/journal/aperture，而非模拟清零布尔值。

HS限定49项、组合owner72项通过（后者包含前者相关模块，不相加作独立测试总数）。
六项受控变异分别移除全范围data preflight、破坏终态replay、绕过VirtualReserve最后
Preserve检查、把Released重新计入resident demand、只在空mask时撤leaf，以及跳过
实际scrub；全部实际运行指定单项测试并返回101，排除编译失败/零测试。finally恢复
源码并核SHA后，两组49/72完整重跑通过。

C3/C4全库kernel973/1020、shared341/346、system-services163/192、runtime-native各15
项通过。首次host owner链接命中了旧target路径的virtio依赖，修正为本轮构建返回的
exact rlib后通过；首次shared闭集矩阵仍把Prepare→Released列作合法，已修正期望及
45种合法组合计数，生产decoder原本正确拒绝。两次失败记录保留。原架构债务扫描把
一行HS注释中的裸地址缩写计作新增命中，改为描述真实lease消费顺序；未修改checker
或基线，最终architecture-debt、OpenSpec strict、变更格式和diff门通过。

两份真实MM ELF重建，完整深度19888/20464 bytes，通过65536预算。生成exact-seven
profile时，MM采用本轮ELF，其余6份使用§248已验证的ABI8 ELF和原contract，输入哈希
明确留存；profile使用原离线测试provenance key，不代表十一根签名/资源准入通过。
两份kernel和HS随实际profile重建：kernel原51 roots最深231456/245760，bootstrap
60800/61088 /65536；HS最深123040/123056 /131072，原汇编边界均通过。实际C4反汇编
调用图从原entry经已证明的guest-trap continuation、private exchange/journal到新增
commit_release数据面，未以测试keepalive伪造生产caller。

kernel静态runtime区仍13467648/13537280 bytes。HS两模式PRODUCTION_LEDGER仍347304、
BOOT_PRIVATE_HANDOFF_OWNER仍33344 bytes；栈、journal容量及reserve均未扩大。本轮未
重复运行Native startup或十一根QEMU；§248的raw-store/assembler栈债务继续独立开放。
证据、实际ELF/哈希、脚本、before/差异与清理记录在
`target/review-2026-09-13/h4-workspace-release/`，只清理本轮可重建目录和大反汇编。

下一步在原kernel匿名journal里建立关闭事务，先取得PTE/TLB/fault/Resident/attachment
的exact proof再发送同一Release，未知结果保留冻结范围；HS Released后才完成kernel/MM
结算与有界终态ACK。当前HS释放单位是原commit operation全部range，任意decommit
range分解需要同上下层事务一起闭合，不能通过改旧key、逐页退款或新operation猜测旧
操作失败实现。尚无真实VS→HS释放或all-hart TLB执行证据；onlyActiveBatch不变，
H4、Native heap、5.3和十一根整代均不勾选，匿名client grants与HS整代guard继续关闭。

## 250. kernel 原匿名 journal 的 D90 关闭与 HS sender（2026-09-13）

§249 已有 HS Release，本轮把它接回原 kernel owner。先闭合全代退出：此时所有 started
root 已经 D90，Wait/IPC/Device 义务完成，目标不能继续执行，MM control 已是 Revoking。
原 `progress_generation_runtime_layout_reclaim` 先推进匿名操作，再处理原 bulk/device
布局。sender 使用原 mailbox adapter 和原操作完整请求，不借已失效的 Active MM 能力。
公开 Native op7、ABI8、匿名 grants 和 HS 十一根 guard 都不变。

这个入口选择是范围决定：D90 可用已有的生命周期冻结证明关闭整个原 operation；live
heap 的 decommit-empty 还要共同处理 64KiB AllocationPage、MM 五账和 range 分解，不能
把本轮的全范围 Release 冒充那个接口，也不能为了继续编码替它增加另一套释放注册表。

原 journal 新增 ReleasePending/Released 两个相位。Prepared 的取消复用原 Abort；
PreparePending 保留取消意图，恢复原 Prepare 后再 Abort。CommitPending 即使目标退出，
也必须恢复原 Commit，然后 Release。不确定发送与“请求不存在”不可互换。处理每步前
扫描所有非终态目标，确认同一 generation、原 StartFact/context/AS/placement 和 Frozen
fault owner；Preserve 总在 Virtual 前处理。MM final retire 增加匿名全终态门，不能依赖
调用者碰巧按顺序执行。

关闭 Preserve 时先整范围 effect-free preflight，再提交局部效果。resident 逐页核对原
operation/object/page/workspace、安全属性、private owner 和唯一 exact attachment；
install、D130、DMA pin、bulk custody 都阻止关闭。VM 不只看 PTE 是否为空，还扫描原
leaf ledger，证明该 ResidentPageId 没有其它 root、retained/resumed/retiring 引用。
已初始化但尚未 Install 的页仍是 Live resident 加 dormant leaf，也在这一证明中。

所有页都预检通过后，才将该 mapping 的 Pending FaultWait 通过原 terminalize 变成
Cancelled，保留 Thread binding/terminal，不 wake。随后已映射页撤 PTE 并走原 shootdown；
未映射页释放 retained leaf。attachment 关闭后，原 resident 槽保留 backing/generation，
只设置 closing。下一次安装、pin、回收或旧物化回复不能复活它。

原操作保存 ReleasePending 后才进入 HS。Unknown、Rejected、其它成功状态都不允许退款；
重试验证关闭状态后发送同一个 Release。只有 exact Released 才推进 resident generation。
Virtual 还要从原 resident owner 证明同 object 不再有任何 Reserved/Live/Detached/
BulkRevoked custody，不能让孤儿容量藏在空 PTE 后；HS Released 后才删除 exact 原 view
和 layout。允许 view 仍是 Prepared，覆盖“HS Commit 回复晚到，目标先退出而未发布”
的情况。view epoch 不回退，终态仍在原有界 operation slots，ACK 尚未实现。

对抗复核修正了两个具体盲点。fault 的 kernel view epoch 与 MM layout generation 独立，
关闭必须查前者，不能复用 record.generation；并补了不同 epoch、漂移 owner、Pending
计数不一致的拒绝测试。Virtual 的 journal 终态之外还要查 resident owner，否则仅看
空 PTE 无法发现孤儿 dormant 容量。测试直接注入原 resident 容量，确认 HS exchange 前
拒绝，清掉该测试容量后才能继续原 Virtual Release。

混合测试使用原 Reserve/Preserve、真实 adapter 解析后的物化 receipt、原 fault delivery/
Install：第一页已有 PTE，第二页已物化但尚 dormant，另有 Pending fault。故意占用第二
页的 retained leaf，整范围关闭必须失败，第一页 PTE/attachment/Pending 保持；释放占用
后再关闭，两页都无 leaf/attachment，fault 仅取消一次，resident 直到 Released 才可复用。
测试对 raw pager 和 HS 回复使用已有 host 夹具，未把它写成真实 VS/HS 执行证据。

C4 kernel 1028 项和 C3 kernel 973 项全库测试通过。四项受控变异分别跳过完整范围预检、
接受非 Released 结果、混用 view epoch、跳过 resident closing；指定单项行为测试均实际
失败，排除编译失败或零测试。finally 恢复源码并核哈希后，完整 C4 再次通过。首次新增
测试的终态再 fault 假设不符原实现，另有测试 Debug/局部命名遮蔽编译错误，修正后通过；
失败日志保留，不把编译失败计入变异结果。

两份实际 kernel ELF 的原 51 个入口栈门通过，最深仍231456/245760 bytes；bootstrap
为60800/61088 /65536。HS 为123040/123056 /131072，原汇编门通过。kernel runtime
静态区仍13467648/13537280 bytes，HS PRODUCTION_LEDGER仍347304，handoff owner
仍33344；没有扩大栈预算、arena、journal容量或新增持久owner。实际C4机器调用图从
formal_progress_generation_exit_rust到原runtime-layout步骤、anonymous journal及
exchange_exited_workspace_memory，并可达关闭与finish函数；这是生产静态可达证据，
不是QEMU执行证明。

实际 ELF、资源门、调用图、源码前后差异与清理数字见本轮
`target/review-2026-09-13/h4-kernel-exit/`。本轮未改变 MM/Native 源码和 exact-seven
profile，继续使用§249已验证的 ABI8 输入；没有重复声称 Native 全资源门或十一根启动通过。

本轮清理自己的可重建目录891408KiB，压缩4份大反汇编；最终可用
44213092352 bytes（约41.2GiB），未删除历史证据或其它缓存。
OpenSpec strict、原architecture-debt、变更格式和diff门通过。

剩余工作仍包括 live decommit-empty、MM 结算与双层有界 ACK、真实 VS→HS fault/release
和 all-hart 执行，以及 Native heap 与已单列的 NATIVE-STACK-1。formal exit 对无法确定的
错误继续 fail-stop；原 journal 保留可重试状态，不等于已实现自动恢复调度。onlyActiveBatch
仍是 C4-ELEVEN-ROOT-PREPARATION，H4/heap/5.3/十一根整代不勾选。

## 251. HS 任意范围 Decommit 与原 operation 页归属（2026-09-13）

§250 关闭了全代退出的原 operation，live heap 还需要释放其中的任意页范围。复核发现，
原 extent 只有占用 bitmap：A Commit 0..8、Decommit 2..4、B Commit 2..4 后，旧 A Release
无法分辨洞里的 B。把 heap 的64KiB写进 kernel/HS，或要求每次 Commit 永远整段释放，
都会把上层分配策略变成底层约束。本轮先闭合 HS 这一必要基础，不把它算作完整 live H4。

将原 extent 的64-byte占用 mask换为512-byte owner数组，每个4KiB槽记录原operation
slot+1，0为空。完整不可变identity仍只在原ops中；没有新registry、quota或allocator。
生产仍128个operation/64个extent，bind拒绝超过255个operation的配置。原journal目前
不回收终态槽；未来ACK即使已收到，也必须等该槽不再被任何页owner引用才可复用。
owner是原journal的索引，不是可跨generation复用的独立身份。

私有WorkspaceMemoryGateway硬切v4，保持272/4096-byte形状，新增method Decommit=3。
它使用新OperationId和exact object/mapping/range，可跨多个原Committed Preserve。
Prepare逐页验证源owner、Committed状态、mapping和原lease，并拒绝其它Prepared
Decommit的重叠；只发布原Prepared记录作为范围锁，不改变owner、数据或额度。
范围内旧Materialize与实际owner相交的源Release被拒绝。不同范围的discard可并存，
同一源上的不相交discard可按任意顺序提交。

Commit经原exchange_page分派到带真实data plane的commit_decommit。先完成全部extent、
lease、G-stage和额度预检，然后按原aperture执行scrub/revoke，清owner/resident并返还
Preserve/resident。源还拥有其它页时保留原不可变range和Committed；最后owner消失才将
该源置Released。Decommit自身的Committed表示discard已完成，不表示新内存承诺。
Abort只解锁；Committed重放直接返回原终态，不再按当前洞里的新owner执行一次。
Decommit不能Materialize/Release，也没有Released wire状态。

源Release仍要求原exact key，但只选择它现在拥有的页，按连续选中区间清零，跳过后来
recommit的洞。最后resident消失时撤G-stage leaf并fence，其它Prepared owner保留原
lease；最后owner消失则scrub整个2MiB并归还原move-only lease。Virtual最后释放，还要
排除Prepared Decommit。额度预留改为单次extent扫描，重验原owner/lease并统计仍承诺
但未物化的页，不再按每个operation反复扫全部extent，也不把源原始range重复计入需求。

对抗测试覆盖跨extent后段预检失败时前段不清零/不退款、跨多个source、错误object/
mapping、缺页/Prepared source、范围锁与Abort、额度刚好耗尽后重新承诺、不相交discard
顺序、旧源Materialize拒绝和终态重放。真实CPU内存测试在A的三页写入内容，只Decommit
中页，再让B在洞中写入；旧A Release只能清两侧，旧D Commit不能擦B。最后B/Virtual
关闭后检查整extent清零、leaf移除、原lease归还和boot基线账保留。

57项HS限定测试、81项组合owner测试通过；后者包含前者相关模块，不相加为独立总数。
6个受控变异分别去掉全范围data preflight、按旧原range多算额度、移除范围锁、破坏
Committed重放、擦除其它owner以及跳过实际scrub。每个变异都编译成功并实际运行指定
单项行为测试，均返回101；finally恢复源码并核SHA后完整57/81重跑通过。初次cross
fixture误复用已Committed的id，修正为独立fixture后还校正4-2=2的期望；失败记录保留，
没有把夹具错误计作产品缺陷或变异捕获。最终wire测试直接覆盖全部6 action×5 state
的原始解码组合；Native原descriptor测试继续拒绝method3。

C3/C4全库shared344/349、kernel973/1028、system-services163/192、runtime-native各15项
通过。实际MM两ELF重建，深度19888/20464 /65536。MM采用新ELF、其它6根采用已验证ABI8
输入重生成exact-seven profile，保留全部输入哈希和离线fixture provenance说明。两份
kernel原51入口最深231456/245760，bootstrap60800/61088 /65536；HS为123040/123056
/131072，原汇编边界通过。实际C4机器调用图从原entry经private exchange到
release_owned_pages与真实commit_release；Decommit分派内联在exchange中。这是静态
可达和host行为证明，不是live VS→HS执行证据。

HS PRODUCTION_LEDGER由347304增至375976 bytes，恰为64×448=28672 bytes；handoff
owner仍33344。kernel runtime仍13467648/13537280。栈上限、journal容量、物理reserve
均未扩大。页owner替换是本轮有意接受的28KiB静态成本，不把新增持久字节隐去。
源码before、差异、实际ELF/哈希、失败/变异日志、脚本和资源门见
`target/review-2026-09-13/h4-range-decommit/`；只清理本轮可重建目录与压缩本轮大反汇编。

本轮清理自己的可重建目录1356900KiB，压缩6份大反汇编；最终可用
44044132352 bytes（约41.0GiB）。OpenSpec strict、原architecture-debt、
变更格式与diff门通过；没有删除其它缓存或历史证据。

规范见WorkspaceMemoryGateway v4，v3仅保留为历史记录。Native ABI8的公开方法仍是
Reserve/Preserve，未开放Decommit；匿名client grants与HS十一根guard继续关闭。
下一步接原kernel live范围关闭、MM五账与两个原journal的有界终态ACK，再完成真实fault/
release/all-hart执行和Native heap。NATIVE-STACK-1仍单列，不混入本次owner改动。
onlyActiveBatch保持C4-ELEVEN-ROOT-PREPARATION，H4、heap、5.3和十一根整代不勾选。


## 252. kernel 从原 resident 槽选择当前匿名页来源（2026-09-13）

继续 live Decommit 前，发现 kernel 的 fault 入口也按历史 Committed Preserve 的完整范围
选择来源。A 承诺两页、第一页丢弃后由 B 重新承诺，A 的不可变原范围仍覆盖第一页；旧
选择器会先找 A 或产生歧义。不能改写 A 的事务 key，也不需要在 kernel 再建页归属表：
原 ResidentPageAuthority 已持有每页的 operation/object/page/generation 和回收 custody。

新增只读 anonymous_page_owner，从原页槽唯一反查来源，覆盖 Reserved（含 closing）、
Live Anonymous、Detached 和 BulkRevoked。重复位置、零 operation/generation、custody
中的 page slot 与实际数组位置不符都拒绝。逐槽按引用读取，不复制整张 resident 表。
reserve_anonymous_page 也使用同一查询：精确 identity 重放仍是 AlreadyCompleted，未
退款的旧 owner 阻止其它 operation 重占；原 finish 消费后才推进 ResidentPageId generation。
不同 object 或 boot generation 仍是不同身份。没有新增持久字段、数组或容量。

生产 committed_anonymous_page 先从唯一 Committed Virtual 找到 exact target/object/page，
再由 resident 当前 owner 定位唯一原 Committed Preserve。随后重验完整 projection、原
不可变 range、live lifecycle 和原 materialization 门；owner 只是原 journal 的 locator，
不能独立授权 HS。Virtual 非 Committed、缺失或重复 source、漂移 projection、closing/
terminal resident 均不能变成安装许可。formal fault 的前后两次核验继续经过这一入口。

测试构造 A 保持原记录、洞中 B 已拥有新 resident、相邻页仍归 A 的状态，确认选择 B 而
不修改 A；删除 B journal 后拒绝。此夹具通过原 dormant release primitive 构造释放后的
VM/resident 快照，HS 回复用已有 host stub，不是 live Decommit 或 HS scrub 执行证明。
另覆盖 closing 期间重占、退款后代际推进、重复 resident、Detached/BulkRevoked 错槽、
Virtual 状态、source projection 与重复 journal。两个旧容量夹具原本用重叠对象页占槽，
因此新门先返回 OperationDenied；将占位页移出请求范围后，原 ResourceExhausted 与
prefix rollback 断言恢复。首次失败日志保留，不通过放松生产门修测试。

C4 kernel 1032、C3 kernel 973 项全库测试通过。五个受控变异分别去掉重复 owner 拒绝、
放开跨 operation 重占、恢复历史范围选择器、绕过 source projection、忽略 custody slot；
均编译成功并实际运行单项行为测试，返回101。finally恢复并核SHA后完整C4再次通过。
两份实际 kernel ELF 的原51入口门最深仍231456/245760 bytes，bootstrap60800/61088
/65536；HS为123040/123056 /131072。kernel runtime静态区13467648/13537280，HS原
ledger375976、handoff33344，均未增长。实际C4调用图直接连通formal_install_anonymous_fault
→committed_anonymous_page→anonymous_page_owner；没有保活符号或提高预算。

本轮未改变 MM/Native 源码及 exact-seven profile，继续使用§251已验证的ABI8输入，
不宣称重建全部Native或修复NATIVE-STACK-1。源码before/差异、失败/变异/最终测试日志、
实际ELF/哈希与资源门保留在target/review-2026-09-13/h4-kernel-page-owner/。

对抗复核保留三个后续接缝。live事务必须先Prepare锁范围，再关闭VS PTE、fault/install、
attachment与TLB，最后才HS Commit scrub；HS未知结果沿原journal恢复，不能借D90 Frozen
证明live关闭。MM reply_fault目前缓存source并在内层重试，外层progress_pending_anonymous
此时不会执行；接范围锁前必须让同一原journal能继续推进并重查fault来源，避免自等待。
MM resident在成功Install后计入，而HS可能已物化但尚未安装；结算必须证明哪些页已计费，
不能把全部Kernel Live页盲减MM resident，也不能补第二份页bitmap掩盖语义差异。

§250全代退出仍要求原source完整范围闭合，不能在没有已完成discard证据时静默跳过缺页。
live范围事务、MM五账与双层有界ACK须一起补齐；本轮仅交付当前页来源基础。公开Native
Decommit仍未开放，匿名grants与HS十一根guard保持关闭。onlyActiveBatch仍为
C4-ELEVEN-ROOT-PREPARATION，H4/heap/5.3/十一根整代不勾选。

本轮清理自己的可重建目录892948KiB，压缩4份大反汇编；最终可用
44010586112 bytes（约41.0GiB）。OpenSpec strict、原architecture-debt、
变更格式与diff门通过，未删除其它缓存或历史证据。

## 253. live Decommit 接通原 journal、fault 关闭与 MM 结算（2026-09-13）

本轮把任意 exact range 的 Decommit 接入原 MemoryControl op7。页来源仍由原 resident
槽定位，完整 request、范围锁与恢复意图仍在原 journal；不增加释放队列或第二份页 bitmap。
新 OperationId 固定这次丢弃范围，原 Preserve 的 key/range 不改写。Native ABI 硬切为9，
method tag=3；旧 ELF requirement/trap revision 拒绝，不保留协商或旧 decoder。

不能在 capture 处用范围锁拒绝 fault：现有 formal outer 会把捕获失败转成目标 D90。
因此 fault 继续保留在原 FaultWait。关闭前已有 Pending/Delivered fault，则 Decommit
明确 Abort；原 synchronous runtime gate 内完成最后一次无 pending 检查、全部 resident/
VM 引用预检后，才撤 PTE、走原 shootdown 并关闭 attachment。关闭后立即把 CommitPending
存回原 journal，再发送 HS Commit。之后新 fault 可捕获，但 Install 在 HS Materialize
之前受原范围锁阻挡。Unknown、NotSent、异常成功状态和迟到 Abort 都不能恢复旧映射，
只重试原 Commit。exact HS Committed 才完成 resident 退款并解锁。

关闭状态由原 resident custody 与无 VM/PTE 引用共同证明，不增加可绕过 owner 的 receipt。
每个原 Preserve 增加 discarded_pages，当前归属页数加这个已完成计数必须等于原 page_count。
该计数只在 exact discard 完成后更新；源全部耗尽才 Released。D90 因此能验证已经证明的
洞，不能静默跳过未知缺页，也不必永久保留全部 Decommit 终态来解释历史。退出先恢复
Decommit，再释放剩余 source，最后 Virtual；CommitPending 在原恢复分支处理，完成的
Decommit 已是退出终态，不能误送 Preserve Release。ACK 的 slot 重用证明仍未实现。

MM resident 指成功 Installed，不包含 HS 已物化但尚未安装的页。kernel 关闭时计数实际
mapped attachment，把该值保存在原 Decommit 记录，只有 HS 确认后才能返回。ABI9 的
三字 observation 固定 state 位0..7、保留零位8..15、refund u32位16..47、rejection u16
位48..63；非 Committed 不准有 refund。MM 在任何扣账前重查原 layout、epoch、range 和
boot 基线，在原记录中一次退还 Preserve 与确切 resident，不退 Virtual/guards。相同回执
无第二次效果，变更 refund 的重放拒绝。MM 新 Commit 依据当前使用量预留未来 resident，
真正重叠由 kernel/HS 当前 owner 拒绝；历史不可变 Commit 不能永久阻挡洞中重新承诺。

MM fault 内层每次推进原 pending journal，再重读原 Committed Virtual，不缓存历史
Preserve。特别处理满额与未确认 Decommit：旧计费仍占额度时，先在固定 deadline 内恢复
原事务，不能提前报容量失败，也不能先花掉尚未确认的 refund。期限耗尽仍保留事务，
终态 reply 只给一次有限窗口；一旦转为终态 action 就不回到 Install。普通未承诺页的
kernel WrongState 导向 Reject；本地来源成立但 HS WrongState 是内部不一致，导向
IntegrityViolation。没有增加后台 daemon 或无限重试窗口。

六项 live 内核回归覆盖真实 host adapter 物化与一次性 FaultInstall、mapped/dormant
混合结算、关闭前后插入 fault、Unknown 后各种 action 重试、后页坏来源不改前页、跨原
source 的重新承诺、D90 不依赖完成的 Decommit tombstone，以及同 source 的不相交事务
乱序完成。故意破坏原 source 完成计数会在 HS 之前拒绝。MM 增补错误回执、stale placement、
旧 prepared fact 重放和满额未知释放后重新承诺。旧测试中的重叠判断、fault target 与
packed rejection 按新边界修正；fault Pending 总数校验改为完整扫描后才报告范围竞争，
不能用一个早遇到的 pending 掩盖计数损坏。测试占位容量只调整局部夹具，不改生产容量。

七项变异分别绕过范围安装锁、忽略 Pending、只预检第一页、颠倒 D90 优先级、丢弃源完成
计数、漏退 MM resident、忽略未确认退款。全部编译成功、确实运行对应单项并失败101；
finally 恢复的四份生产源码 SHA 与最终构建前一致。恢复后 kernel C4/C3 为1041/973项，
MM为196/163项，shared库及集成364项、runtime-native15项、packaging库及集成330项通过。
真实 Native ELF 到位后另执行 packaging 全库120项，其中7项原先要求显式 ELF 的测试
全部执行；其余113项同时重验新 exact-seven profile。没有把 ignored 当作通过。

ABI9 独立 manifest、interface fixture、Native note carrier、content/closure/provenance
语料同步重建。content 两次构建的14份 self 内容逐字节相同，closure 逐份验证后保存，
82个生成文件及其哈希、原 before、命令和 compiler/build records 均保留。首次脚本错误地
把机器 roster fixture key 当成 corpus key，原 bootstrap_catalog 信任拒绝回归捕获了
这个问题；改用独立离线 corpus key 后重建，原负面断言未放松。测试 key 留在本轮 target
证据目录，不进入生产信任输入；机器 profile 继续使用其独立的原测试 roster provenance。
语料的 provenance 与 profile 的测试签名都不代表真实部署信任。

18个实际 Native ELF 均通过形状门，其中15个通过原64KiB深度门；MM为19888/20464 bytes，
registry仍为281784/311600 bytes。原 NATIVE-STACK-1 的 raw-store C3/C4 为118448/118480，
assembler C4 为184528、直接prepare_inputs帧154752，仍超限且与既有证据相同，未提高预算。
两份 kernel ELF 原51入口最深仍231456/245760，bootstrap60800/61088 /65536；HS仍为
123040/123056 /131072。kernel runtime C3为13467648、C4为13541376（页对齐增长4KiB）；
HS ledger375976、handoff33344不变。实际调用图从 formal dispatch 到 live close/当前来源，
以及从 MM _start 到 fault 专属 pending recovery 均连通，没有保活符号。

全部本轮证据在 target/review-2026-09-13/h4-live-decommit/。host adapter 和静态调用图
不等于真实 VS→HS、all-hart TLB 或完整 heap 执行。当前只闭合 live exact range、原 MM
结算与 D90 洞证明；whole-reservation live Release、双方有界 ACK、allocator empty/drain、
Native heap 和真实跨层运行继续。匿名 client grants 与 HS 十一根 guard 保持关闭，
onlyActiveBatch仍为C4-ELEVEN-ROOT-PREPARATION，H4/heap/5.3/十一根整代不勾选。

清理仅涉及本轮 target/h4-live-decommit-build（2936549376 bytes，约2.73GiB）、一份失败
回归留下的16MiB临时镜像，以及20份大反汇编的无损压缩。原 ELF、输入/输出哈希、失败与
成功日志、完整反汇编压缩件和 before/差异保留；未删除其它缓存或历史证据。清理后可用
43861422080 bytes（约40.9GiB）。最终 OpenSpec strict、architecture-debt、变更格式与
全工作树 diff-check 的执行结果记录在本轮 final-checks.json。


## 254. 原 journal 的终态 ACK 与空 Virtual Release（2026-09-13）

用户授权自主架构决策并要求对抗性补全盲区。本轮继续 H4，闭合长时间运行的终态槽回收，
以及已无页承诺的整段 Virtual Release；不新增 journal、回收队列、authority 或后台 worker。
Native ABI 硬切10，HS private gateway 硬切 SOSWMG05/v5，C4 SystemMemory revision3；
C3 服务 revision1 保持。15-word 请求、3-word observation 不扩宽，旧 major 直接拒绝。

公开 ACK 为 action7，支持 Reserve/Preserve/Decommit；公开 Release 为 action6，只允许
Reserve。HS 的 Preserve Release 继续由 D90 私有路径使用。Acknowledged=5 是不入账的
瞬时观察，只表示上游可遗忘终态结果，不证明原操作成功，不退款或改变物理状态。Released
与 Acknowledged 都必须零 refund；ACK 可 epoch0，非零 epoch 则必须关联原操作。

HS ACK 先验证绑定和完整 request，Prepared 与 live Committed Virtual/Preserve 拒绝。
Aborted、Released、Committed Decommit 必须遍历全部原 extents，先验证每个 owner/lease，
再证明没有页引用该 operation slot，才删除原记录；不能只看同一 object。Unknown ACK
继续保留，重复旧 id ACK 只给已遗忘屏障，旧 Prepare/Commit 不复活。未来未知 ACK 拒绝，
不推进高水位。operation 与 Virtual object/mapping 的消费边界独立保留，删除不回退。

对抗复核纠正了高水位排序：MM 的 object slot、mapping id 全局递增，generation/epoch
属于各自 locator；不同 root 的 layout epoch 不具备全局先后关系。HS 因此比较字典序
(slot,generation) 与 (id,epoch)，不能把 epoch 放前面。新 locator 来自更低 epoch 的
owner 仍可准入，旧 locator 即使给出更高 epoch 也不能越过已消费的新 locator。该约束
只有固定高水位，没有补身份 tombstone 表；kernel 继续保留 sealed import 的严格递增
next_object_slot/next_mapping_id 与 last_operation_id。

内核 ACK 已知 live Reserve/Preserve 时，只在原记录记上游已确认，继续保存布局/当前
页来源，不向 HS 删除 live commitment。Aborted/Released/Committed Decommit 先验证原
resident 引用及 source 完成计数，再取得 exact HS ACK，才删除 kernel 槽。全部耗尽的
Preserve 由后续 Decommit ACK 一步退休一个已确认 source，最后 ACK Decommit 自身。
已证明未送达的 Prepare 只保留本地 Aborted，不虚构一个 HS operation 来等待 ACK。
开始未来 Release 必须清除旧 Commit 的确认位；旧 ACK 不能替未来 Released 作确认。

MM 复用原 128 项操作记录。更高已认证匿名 request 显式放弃较低终态的 reply 保证，
即使新准入失败；需要未知结果的 caller 应先恢复原请求。Prepared/unknown 不因此
删除或退款。live Reserve 可以停止 replay，但继续供布局与 fault 定位；Committed
Preserve 的 reply 在 kernel 确认保存来源后可退休。最旧待退休记录未知时阻止后续
kernel Prepare 越过它。fault 的当前快照忽略单纯 replay 位变化，其余物理/Release
状态仍必须 exact match；没有用旧缓存继续为已关闭布局计费。

Release 的 client request id 是新的，kernel/HS operation id 仍是原 Reserve。MM 把
这次 request 与 Pending/Released/Aborted 放在原 Reserve 记录内部。开始前验证完整
原布局 tuple；空 data/guards、resident/attachment 与 FaultWait 一起预检，按实际
VM pool 遍历页表，不能按大段预留 GVA 逐页循环。首次明确拒绝只拒绝这次 Release，
原 Reserve 仍 Committed、virtual/guards 不退，已有承诺仍可缺页。

首次通过后原 view 进入 Closing，原 kernel/MM journal 保留 ReleasePending。未知、
裸 transport 错误和异常回执不重开、不退款；exact HS Released 才移除 view/layout，
推进原 runtime slot generation，MM 一次退回 virtual 与两侧 guards。Released 可
重放到新 reply 被放弃并完成 ACK。失败 Release 的 wrapper 仅本地退休，不能 ACK 掉
原 live Virtual；替换 wrapper 的候选状态只放本地，全部 tuple 预检完成后才写原槽。

对抗复核实际修正三类回归：FaultWait 检查传 None 只验证一致性，必须传完整 view 范围
才能阻止 pending fault 与 Release 竞争；失败 Release 不能因 release.is_some() 而永久
禁用 fault target；清除失败 wrapper 不得重新授予旧 Reserve replay。另一 live Virtual
的已放弃 reply 也不能阻挡本次 Release，统一原记录的退休谓词，不增加独立引用队列。

D90 接续 Closing/ReleasePending。页与布局关闭只代表物理终态；随后原 journal 必须
逐个完成 HS 终态 ACK，原 slots 全空才允许 MemoryControl retire。Unknown ACK 保持
退出屏障。最终 ACK 阶段仍重查 exact Frozen target，不能因为 view 已删除就省略退出
身份证明。旧 D90 empty-runtime-layout 按预留虚拟页数扫描的复杂度另记 plan 债务，
本轮不把 live Release 的有界遍历当作已修复全部退出路径。

HS 的三槽 journal 与 kernel 的三槽实例各执行130轮承诺/丢弃/ACK；MM 执行260步
交替操作，并通过原退休入口回收259次，旧请求不得复活。11项行为变异覆盖丢 ACK、
丢高水位、提前退出、忽略 pending fault、错 ACK epoch、失败 Release 禁用 fault、
旧 reply 复活、漏扫 extent、回退身份边界、错误跨 owner epoch 排序，以及提前替换
失败 wrapper。全部编译、实际执行对应单项并失败101，恢复源码 SHA 后重跑。首轮
格式工具曾遗漏一个测试 match 的 ACK 分支，被编译检查捕获；修复后，选择性格式化
额外比较变更前后的完整 rustfmt canonical 输出，拒绝可能改变代码的片段拼接。

最终 kernel C4/C3为1053/973项，MM为206/163项，shared all-features库及集成491项，
runtime-native15项通过。HS独立journal/ledger与组合owner harness分别63/87项通过，
其中硬件宏/设备边界仍由原host harness替换。packaging库及集成337项全部通过、零
ignored；7项要求显式Native ELF的测试实际运行，另向Entropy原producer测试提供真实ELF。
不把host adapter、静态调用图或这些生产外夹具当作真实VS→HS/all-hart执行。

ABI10独立manifest/interface/note及content/closure/provenance语料重建，14份self
两次生成逐字节一致，82份生成工件的before和哈希保留。沿用独立离线corpus测试key，
与机器roster测试key隔离，没有把测试签名纳入生产信任。exact-seven profile由真实
七根ELF的原producer生成，两次输出逐字节相同；没有手改profile digest。

18份Native实际ELF全部通过形状门，15份通过原64KiB栈门。MM C3/C4为19888/20544 bytes，
registry为281784/317744，C4原记录增加6144 bytes。原NATIVE-STACK-1保持：raw-store
C3/C4为118448/118480，assembler C4为184528、直接prepare_inputs帧154752；没有提高
预算或宣称十一根资源门通过。kernel两份51 runtime roots最大仍231456/245760，
bootstrap60800/61088 /65536；runtime storage13467648/13541376不变。HS最大仍为
123040/123056 /131072，ledger376008（增加32）、handoff33344。实际调用图从原MM
capability入口到ACK/live Release、从原generation exit到终态退休，以及MM _start到
Release/原pending恢复均可达，无新增保活入口。

当前交付是原journal有界退休与empty Virtual Release。完整allocator empty/drain、
Native heap、真实跨层fault/decommit/release以及十一根generation资源/故障门继续；
匿名client grants与HS十一根guard保持关闭，onlyActiveBatch仍为
C4-ELEVEN-ROOT-PREPARATION，H4/heap/5.3/十一根整代不勾选。本轮记录与产物位于
`target/review-2026-09-13/h4-terminal-ack/`，后续从原mem crate的实际consumer闭合继续。

清理仅删除本轮 `target/h4-terminal-ack-build`（3061063680 bytes，约2.85GiB），
无损压缩22份反汇编并移除一次性变异测试二进制；最终ELF、host成功/失败日志、before、
源码差异、corpus、输入/输出哈希均保留。证据目录约63.3MiB，清理后可用
43602186240 bytes（约40.6GiB）。未删除其它缓存或历史证据。最终OpenSpec strict、
architecture-debt、选择性格式与全工作树diff-check结果记录于本轮 `final-checks.json`。


## 255. 原 Heap 的 backing 隔离与 Native 串行 MM 客户端（2026-09-13）

用户授权离线期间全权做架构决策，并要求对抗性补足盲区。本轮承接 §254 的 allocator
empty/drain 与 Native slow path，先审计现有 page-local core、MM rev3 journal、Native IPC
原语及 Package bootstrap 请求，再实现最小串行闭环。没有修改匿名 grants、HS 十一根 guard，
没有用 caller arena 代替实际 Package heap，也未勾选 H3/H4、5.3 或整代完成。

### 决策与实际改动

- 原 `mem::Heap` 保留 host/bootstrap 的 fully committed 构造，增加 `new_reserved`。
  原对象只增加 committed bitmap、一个 pending BackingChange 和 checked epoch。局部 selector
  绑定 base/seed/owner/epoch/range/action，既非 capability，也非第二张物理账。已确认 committed
  观察不包含未知 Commit 可能已收取的额度；未知 Decommit 保留旧观察，均不代替 MM 退款证明。
- 空页 Decommit 先完整核验 descriptor、live/requested/remote/pending，再整段摘除 allocator
  队列。未知结果保留 metadata 与旧 commitment，所有 payload/collection 入口拒绝该范围；
  其它 committed 页可继续分配。exact terminal finish 才清 metadata，不读已经不可访问的
  payload；exact abort 才恢复旧队列。页 generation 跨 decommit 保留，recommit 不沿旧 link。
- `prepare_allocation_commit` 寻找能满足本次 allocation 的连续候选 span，只提交其中第一段
  uncommitted run，不重提已承诺页，也不在找不到完整 span 时提交无关页。原 remote collection
  仍每次最多32项，未新增 worker、全局回收表或 runtime 自治 purge timer。
- 新 `runtime-native::memory::AnonymousMemory` 拥有 caller 的原请求序列与一个 outstanding
  request/Invocation/Buffer。每次 poll 最多一次 syscall，控制存储固定。构造显式接续已消费的
  request high water；Package bootstrap 已用过 ID1，不能让 heap 再从1开始。
- Snapshot 同步复制 canonical48-byte descriptor，Start 成功后先保存 Invocation 再关 Buffer。
  close 失败保留原 handle，不分配新的副本；等待超时/ClockEpochMismatch 只 cancel/reap 同一个
  Invocation，新的有限 deadline 仅用于 reap。Wait sequence 变化允许 readiness 已清零，Take
  遇 WouldBlock 必须用原 sequence 再等。Take 是一次性消费，close 成功前不交付 MM terminal。
- MM transport failure、Pending 与 Unavailable 收尾后重放完全相同的 request ID/descriptor；
  未解决前不得推进 ID。anonymous reply 无转移句柄，因此 cancel 竞争后若 Take 得到 exact
  canonical 成功，可以在 close 后采用；不套用 bulk-window 超时后的所有权处理。
- MM 的 Unavailable 同时可能来自 NotActive 与 exact Aborted，不足以证明旧未知请求撤销。
  客户端只把 canonical CapacityExceeded/InvalidRequest 当作确定拒绝；StaleRequest、WrongPhase、
  NotAuthorized 关闭当前 Invocation 后 freeze，保持原 request 与 allocator 隔离。格式错误或
  reservation/GVA 对不上也 freeze；syscall 非 canonical 导致句柄身份未知时，不猜测或重试副作用。Poisoned 后每次poll至多关闭一个已知 Buffer/Invocation观察；
  这是显式abandon，不取消provider，也不撤销MM请求。Close已消耗handle后收到非canonical
  success，后续exact Stale/InvalidHandle可证明该观察已不存在；原request仍freeze。
  deadline加法溢出显式进入Poisoned并报告ResourceExhausted，不反复读取Clock。
- 新 `runtime-native::heap::NativeHeap` 持有原 Heap 与该 client。Reserve 的 GVA/长度/对齐与
  完整控制区排斥通过后才构造 reserved core；alloc 缺页仅 prepare一个 Commit 并返回 Pending，
  明确完成后重试 allocation。Decommit/Release 显式推进，Release 要求整个 Heap 已空且无
  committed/pending。64KiB allocator 页转换为16个4KiB MM页。实际 object/mapping 身份仍在 MM
  原记录中重验，不扩 public reply 或新增 HeapHandle。它还不是 GlobalAlloc 或多 Thread frontend。
- `runtime-native/c4-memory-import` 显式转发 shared feature 与 optional mem dependency，SYSTEM
  services 的 C4 feature 同步转发；默认 C3 不编译新增慢路径。

### 对抗性复核与修复

独立只读复核检查了 quarantine 的 alloc/dealloc/collect/queue 全部入口和整段原子性。
确认旧控制页重新构造时 `clear()` 残留 class/owner/cookie，会让 reserved Commit 被误拒；
现已完整初始化为 Page::EMPTY。构造器重置 backing epoch 后，同址、同 owner、同 seed 会使
不同 incarnation 的 selector 碰撞；unsafe 契约明确要求同址新实例使用 fresh seed，已有
selector 已包含该身份，不增加全局 incarnation ledger。测试覆盖重用控制页与旧 selector
拒绝。seed 的安全熵来源仍是 H6，不能把 caller 提供的数值当密码学保证。

测试不只检查正常返回：包括malformed Wait/Take/Close syscall success、deadline overflow、不可解引用 sentinel arena、后页失败零修改、epoch 耗尽、
被丢弃 payload 中的损坏 link、130轮重承诺、snapshot/Invocation close 失败、超时/reap
时钟变化、cleared readiness、已消费 TakeResult、错误 reservation、错对齐 GVA、request
不回绕、Unavailable 不退款。真实 MM registry 与 Native client 的 host 组合连续260次
Commit/Decommit，定期丢失 terminal reply 后原 ID 恢复；旧终态经原 ACK 回收，journal
始终至多两条，所有 Invocation Start 与 Close 数量相等，没有扩大128项容量。

八项受控 mutation 分别破坏控制页初始化、exact selector、quarantine、Unavailable 处理、
Invocation close、reservation correlation、异常 syscall 后已知句柄清理与 deadline 溢出。每项都先编译成功，再由一个实际测试失败
退出101；逐项恢复源码并验证 SHA。格式化仅处理本轮改动的 hunk，额外校验完整 rustfmt
结果等价，未全库格式化用户更新。

### 资源与验证边界

证据目录：`target/review-2026-09-13/h4-native-heap-backing/`。

- mem 全部36项；Native C4/default31/15；SYSTEM services C4/default207/163；legacy
  sos-services22项，全部通过。原 baseline workload 仍核对 payload/shadow 与碎片/OOM。
- 实测 Page9304、Heap912（原832，增加80）、NativeHeap1128、AnonymousMemory168 bytes。
  Page 数组只借用外部 wired/static control，slow path 无 alloc 依赖和递归 malloc。
- pinned nightly实际RV64编译探针通过 Native ELF shape 与65536-byte全调用深度门：
  `_start`5872 bytes，最大单帧2448。探针覆盖构造、reserve/commit/decommit/release、small/large
  alloc/free、collection及实际 trap sender，但未启动、没有SYSTEM grant，不是整代运行证据。
- 重建实际 C4 MM ELF，shape与全调用深度通过，仍20544/65536 bytes。生产 ABI10、HS v5、
  C4 rev3、quota/profile与所有栈预算不变。§254已知三项NATIVE-STACK-1超限仍未在此修复。

### 后续边界与独立债务

下一项把 NativeHeap 接入真正的 Package 静态控制区与服务工作负载，明确 GlobalAlloc/布局
对齐与 OOM 返回约定；核对 caller request stream 的独占移交及 wired控制区的初始四账。
之后按原设计开放必要匿名 grant、machine Endpoint descriptor policy、kernel正式 caller/
reply routing，取得真实 fault→VS/HS→all-hart→scrub/Release 证据后才签发 Ready/整代完成。
不得仅凭新 probe或host组合测试跳过这些门。

Unavailable 的“服务未 Active/精确 Aborted”语义共用会使客户端保守重放。若真实 consumer
需要从该拒绝继续推进，另项固定可判定的 terminal reply 契约并覆盖服务 phase 变化，不能
把所有 Failed 直接解释成退款。H6安全seed/随机reuse/guard/压力policy、H5并发与owner退出，
以及 §254记录的旧D90虚拟范围扫描债务仍各自保留，不混入当前变更。

本轮结束后只删除独立 `target/h4-native-heap-backing-build` 构建缓存，逻辑文件共
470423588 bytes（约449MiB）；两份objdump无损gzip并校验SHA，ELF/调用图/日志/源差异保留。
磁盘剩余43529662464 bytes（约40.5GiB），未删除工作区源码或既有证据。详见cleanup.json。


## 256. Package 按实际 catalog 使用 Native heap（2026-09-13）

本轮承接§255，把真实 Package Native 入口从最大 catalog BSS 改到原 NativeHeap；用户已
授权独立作架构决策，仍按小闭环处理，未放宽预算，也未打开十一根整代。证据目录为
`target/review-2026-09-13/h4-package-heap/`。本节只记录代码、host组合和实际产物的验证，
不把未启动的 ELF 当成 pager/all-hart/scrub 的运行证据。

### 256.1 存储与生命周期

Package 先通过原 MM request 1 获取 4KiB raw-read window，再把同一 caller 请求流的
high water 1 交给 AnonymousMemory。原 `NativeHeap` 用 64KiB allocator 页；控制区在
wired Ordinary BSS 中保留最大三份 Page（每份9304 bytes）及1128-byte NativeHeap，
实际构造只借用 `ceil(CatalogBinding.byte_length / 65536)` 个控制页。最小146-byte
fixture预留16个4KiB payload页及2个guard、Commit16页；最大154532-byte catalog预留
48+2页、Commit48页。没有新HeapHandle、页账、payload ELF mapping或GlobalAlloc。

初始 sole Thread 只构造一次 process-lifetime heap，Owner.thread=1、Owner.epoch及seed
取当前 boot generation。它们是 runtime-local身份/实例区分，不冒充kernel ThreadId或
不可预测随机数；同一进程不再构造第二个heap。H6安全cookie seed/reuse随机化仍单列。

`allocate_catalog_with` 先推进原pending，再在idle时精确alloc与清零。最多64次poll，
每次最多一个syscall；provider Pending与丢失transport终态继续同ID重放，成功/确定拒绝
必须经原client关闭Invocation后交付。CapacityExceeded/InvalidRequest直接失败，不自动
另开请求；Unavailable不能证明撤销，启动helper停止并保留未知请求，ReadyFailed后的
进程终止交给D90。64步耗尽同样保留pending。VerifiedCatalog持续借用payload直到服务
结束，不在Ready后free/decommit，不把控制区和catalog内容混为同一生命周期。

### 256.2 最小授权与正式接口接线

C4_MM_CLIENT_OPERATIONS只给Package op4..8，其余新root仍只有op4；赋值在复制其他
bulk-only子集之后，避免顺带扩权。C3 roster不变。机器C4 MM endpoint policy包含八项，
Commit/Decommit要求恰好两个descriptor words、零attachments；C3仍为原四项。
Package grant revision5、ReadyContract v5绑定该操作集合。C4 MM Ready因roster内容变化
而变，沿用已有编码/domain；其他已命名C3 Ready仍按原输入构造。

生产kernel补齐Package的MM client及ProcessSelf/Clock精确句柄路由；Start、snapshot后的
InvocationRequest、provider Receive保留同一range并检查零padding，op5..8 reply只接受
canonical标量与正确操作类型。Shared codec与MM仍负责reservation/current caller绑定。
独立review发现Package初始MM client intent仍写C3 revision，导致完整endpoint closure
必然拒绝；已改为明确C4 revision3，并在producer测试中与C4 MM provider直接对账。

### 256.3 对抗性验证和产物预算

- host：SYSTEM services C4/C3为213/163，kernel为1056/975，shared all-features共491，
  packaging共331通过、7个原有ignored；恢复后的定向测试和default C3 named-Ready复验另见
  restored-checks.json。新测试覆盖146/65536/154532长度、实际Reserve页数及Commit范围、
  Take重取、Pending/transport终态重放同ID、确定失败和未知结果保留、64步上限、caller
  拒绝、descriptor范围/尾部、无attachment回复及producer接口版本。
- 四项行为mutation均实际编译并以测试失败101拒绝：不初始化catalog、退回零word范围
  描述符、接受坏匿名reply、Package client恢复旧MM revision。每次finally恢复并校验SHA，
  不是只做字符串检查。mutations.json保留测试名及源身份。
- 实际RV64 Package：150744-byte ELF，_start最坏43792/65536；C4 MM：499128-byte ELF，
  最坏20544/65536、registry317744 bytes。均通过原Native形状及完整调用深度检查。
- Package RW LOAD从175012降到49520 bytes；四个LOAD按4KiB向上取整从62降到35页，
  净减少27页。现有producer接受真实ELF：image143360 bytes、raw mapping3、六个mapping，
  Thread stack仍262144 bytes。其attestation只用显式测试身份，不是机器授权或发布工件。
- 首轮真实kernel C4 bootstrap深度81760，超出65536。对比旧/新stack-sizes显示
  `boot_to_pm_active`被内联进外层boot函数；固定该原有阶段边界为inline(never)后，最终
  C4/C3 bootstrap61024/60800，51个runtime ROOT最高231456/245760，汇编边界门均通过。
  保留before-stack-boundary负例。没有扩栈、永久scratch或记账容量，HS代码与预算不变。

最终ELF/调用图、构建命令、源manifest、局部diff、检查日志和清理统计均保留在本轮目录。

### 256.4 不混入本轮的剩余工作

本轮没有actual十一根Package workload，也没有授予未启动的ELF运行权。production root
count及HS十一根guard仍未切换。Package→RawStore/assembler等完整新root普通IPC路径、
完整同代profile/BootBundle、wired四账准入和真实VS→HS/all-hart/D90执行继续闭合。

独立review还看到Identity/Credential/Assembler的MM client intent保留C3 revision，且其
通用Clock/ProcessSelf及provider路径仍待接线。这是5.6的其余新root闭包工作，另项修改
并验证整套endpoint contract，不能靠profile构造成功代签live generation。
NATIVE-STACK-1中RawStore/assembler原栈超限、旧D90按虚拟范围扫描、Unavailable拒绝
判定、GlobalAlloc/H5/H6均保持独立。H3/H4/heap/5.3/5.6不勾选。


## 257. C4 ordinary service IPC 与初始 Endpoint 闭合（2026-09-13）

用户授权离线期间自行做架构决策，并要求对抗性补足盲区。本轮承接 §256 的
endpoint 审计，仅补齐 C4 服务调用及工件声明；整代联合资源准入和真实运行仍是后续门。
唯一 authority 仍为原 BootGeneration、当前 HandleTable、Endpoint、Invocation 与 MM
bulk mapping/custody。没有新增服务、公开 handle、业务 registry 或独立权限账。

### 决策与边界

- 普通服务使用原 Start → descriptor snapshot → immutable InvocationRequest → bulk
  publication → Receive → Reply/terminal 事务。C4 私有 wire helper 只描述既有 codec 和
  caller 操作子集，不批准调用；实际机器 policy、当前 endpoint、generation、role 与
  StartFact 仍各自重验。允许 caller 在 Ready 前调用已 Ready 的依赖服务。
- 七条调用关系共二十三项操作：Package/Identity/Credential 各有 RawStore 三项读取；
  Assembler 有 RawStore 九项、Package 两项、Identity DescribeRecovery；Credential 另有
  Identity DescribeRecovery/ResolveCreation。Assembler 无 ReleaseObject，读取者无写操作。
- WriteObjectChunk 仅借 READ；其它本轮数据窗口借 READ|WRITE。BeginObjectPut 和 RefCAS
  虽然带 descriptor，仍是 NoBulk 标量调用。原 invisible Start 在完整 shared codec 校验
  后才可发布；校验失败经原 abort 归还预留，不能因为 NoBulk 提前跳过 descriptor 正文。
- RawStore/Package/Identity 使用同一 provider Receive/Wait/Reply。Identity/Credential/
  Assembler 补齐普通 ProcessSelf/Clock 与 MM client。C4 初始 client intent 必须与同一
  十一根 profile 的 provider interface/revision 全等，C3 construction 保留冻结语义。
- 取消获胜后 bulk loan 已归还，迟到 Reply 仍需要原 losing attempt 消耗 Reply。只有
  原 Invocation 仍 Pending 时，才查当前 Borrow 并校验服务 request/reply；已终态不发布
  body，也不要求已经撤销的 Borrow 重新存在。两种路径都保留原 route/identity/policy 门。

### 对抗性复核

首轮纯 wire 测试和 RV64 编译仍不足以证明调用能进入真实 IPC prepare。独立复核发现
`prepare_invoke_start_into` 的 NoBulk seam 在解析前拒绝所有 descriptor，造成
BeginObjectPut/CompareExchangeRef 阻断，也暴露 §256 MM Commit/Decommit 的范围
参数会被同一个门拒绝。本轮修复原 seam：NoBulk 只拒绝附件，descriptor 仍由原 parser
按当前 Buffer capability 快照，机器 policy 验证后保存原 immutable request。原 NoBulk
终态门与 bulk seam 的 exact-one-Borrow 门均保留；不把标量伪装成 bulk。

已终态 Reply 的复核对照原 `revalidate_reply_attempt_already_completed_is_effect_free`：
body 不再能获胜，已关闭的 loan 不能成为消耗 Reply 的额外条件。Pending 仍必须有当前
Borrow，不能以“找不到 buffer”猜测取消成功。Receive 的 NeedsBulkTerminal 仍绑定
尚未终态的原 loan，经原 lifecycle 执行关闭；已完成队列项沿原 bounded cleanup。

### 验证与证据等级

证据目录：`target/review-2026-09-13/c4-ordinary-service-routes/`。

- Kernel C4/C3 为1064/977项；packaging332项通过，保留原7项ignored。新增服务测试
  覆盖七条关系的23项操作、provider Receive入口、错误caller/subset/revision/padding、
  三类成功/错误Reply，以及真实machine/shared policy的字段和权限对账。新root普通
  ProcessSelf/Clock/MM句柄与各自初始表逐项一致。
- 原IPC core新增2/4/13-word descriptor快照往返：prepare时队列仍不可见，abort后重试，
  commit后关闭原descriptor并篡改其存储，Receive仍交付原快照，最终Reply。隐藏附件
  count不匹配、NoBulk却要求bulk policy均在发布前拒绝。该机制测试与服务adapter测试
  分层，不冒充十一根BootGeneration或真实Guest执行。
- 六项受控mutation分别破坏Write权限、caller操作子集、request/reply codec、原标量
  descriptor门和C4 client revision；每项编译成功后由实际测试失败退出101，并恢复
  exact源码SHA。最终正向重跑与实际命令保存在同目录。
- pinned nightly实际C4/C3 RV64 kernel均通过原边界和51个runtime入口的全调用深度门。
  runtime最大231456/245760；bootstrap分别61024/60800，相对65536预算均通过。
  原boot_to_pm_active边界保留；没有提高Thread、kernel、HS或Native栈预算。
- C4 construction现在逐项闭合17条EndpointClient与7个EndpointProvider的source root、
  resource key、interface/revision、provider槽位/publication和plan digest。Block/RNG/
  RawStore/Entropy显式使用C4初始intents；Identity/Credential/Assembler原C4声明中的
  MM revision遗漏一并修复。离线producer与validator只有一个C4选择，不生成混合组合。

### 剩余边界

global7、HS十一根guard仍保持原闸门。本批未签发新的整代输入，也未运行真实
Package→RawStore、Assembler持久化或fault→VS/HS→all-hart→scrub/Release链。
NATIVE-STACK-1、完整wired/五账准入及真实十一根验收继续；H3/H4、5.3、5.6不勾选。
迟到Reply修复的依据是原IPC终态契约及本轮逐路径复核，完整Guest取消/死亡故障矩阵
仍随5.8执行。既有MM Unavailable判定和D90范围扫描债务单独保留，不并入本切片。

本批磁盘收尾：删除专用构建缓存`target/c4-ordinary-service-routes-build`，共1207个文件、
1002776296 logical bytes；26份反汇编先验证gzip往返一致后压缩保留。
清理后可用43253719040 bytes（约40.28 GiB）。保留最终ELF、
调用图、命令、源文件SHA、变异失败与恢复日志；未清理其它构建目录或用户文件。


## 258. Assembler 临时准备对象接入 NativeHeap（2026-09-13）

承接 §257 和用户的离线架构授权。本项只闭合 Assembler 的 Native 栈超限；RawStore
按值页面复制、fault-key 启动时序和十一根联合准入分别记录，不通过提高预算绕过。

### 决策与生命周期

Assembler 原 `prepare_inputs` 的 MAX_BYTES 数组为154660 bytes，实际调用深度184528，
不符合65536的Native门。目的地改为原NativeHeap的payload，三个Page控制对象和唯一
客户端保留在启动wired区；不增加全局allocator、业务registry或第二份准备对象。
控制区的wired成本必须随真实ELF重新纳入5.6，而不是拿payload减少抵消固定成本。

三次MM窗口请求完成并关闭后，客户端接续high-water=3。Reserve/Commit取得完整codec
上限，不能只按当前CatalogBinding长度分配：旧Head可能指向更大的合法旧record，恢复
必须先核验其完整内容。Identity、Head恢复、catalog核验与持久化仍使用原业务顺序。
返回后已无payload借用，才dealloc、Decommit全部三个allocation pages、Release空Virtual；
每一步都等待原客户端的确切成功，最后is_released成立才发Ready。失败进入原ReadyFailed
与D90，未知请求保持在原静态客户端，不以超时推断退款或再发新Reserve。

Package的已有分配循环提取为SYSTEM层无状态`bootstrap_heap`函数，两类consumer共用
有界64-poll策略；每次poll至多一次syscall，未创建新的状态机。明确Failed不能当作成功，
UncertainProvider和预算耗尽保留原pending。Assembler grant/Ready均升为6，Ready preimage
绑定MM op5..8；C4 roster仅给Package与Assembler op4..8，Identity/Credential仍仅op4。
C3 construction和所有栈预算不变。

### 对抗性复核与分项债务

复核临时helper时发现exact Completed仍可能携带Failed；如果把它返回Ok，调用方会错误
继续Release/Ready。最终helper必须明确拒绝该结果，失败测试和生产代码变异将验证此门。
独立Ready preimage也必须更新，不以“编译成功”代替grant/契约闭合。

启动时序另发现：Entropy Ready只代表Unseeded服务准入，fault-key在后续CryptoReady才
装载；Package仅StartAfter RawStore，现有DAG本身不证明heap首次Reserve时key已Armed。
匿名view发布仍须原fault门，不得放松Unarmed拒绝或把Entropy Ready改称密钥就绪。
完整追踪确认首次Reserve的view reservation预检就以OperationDenied拒绝，kernel记录
Aborted，MM回NotAuthorized；Native保留不确定pending并导致Package ReadyFailed。它
不是最初担心的首次HS Commit后才因unarmed失败。后者是另一类发布失败路径，原提交
会保留但MM当前对非暂态错误fail-stop，另行处理。后续优先在原预检/请求流解决就绪等待，
不新增Ready同义词或先放行未认证fault。此门不能被本项host/ELF证据代签。

RawStore独立审计确认旧ELF C3/C4调用深度118448/118480。主要是admitted/plan按值移动、
Facts与Plan内两份页面的构造临时值，以及builder多次4KiB encode返回值；原固定mutation
scratch和BLOCK_WRITE_BUFFER已存在。后续改为原地编码或紧凑认证输入再render，保持
Write/Flush/anchor绑定与唯一admitted owner，不盲目迁入依赖Entropy的fault heap。

### 验证记录

证据目录：`target/review-2026-09-13/h4-assembler-heap/`。

- 完整host服务C4/default为218/163项、kernel1064/977项、shared491项、packaging332项
  通过，原7项ignored保留。新增5项helper测试覆盖实际三页大allocation与request4/5/6/7、
  Decommit拒绝不前进、未知pending和64次暂态上限、零长度无syscall。沿用Package精确
  146-byte、页边界和最大长度、lost reply、Pending及明确拒绝回归。
- 三项编译成功的生产变异分别把Decommit Failed当成功、破坏payload清零、撤去Assembler
  匿名grant，实际测试均以101失败；finally逐字恢复源文件SHA后服务218项/shared lib349项
  重新通过。首次kernel测试遗漏Assembler独立Clock槽位、旧operation mask，以及旧独立
  Ready preimage均经真实失败暴露后修正，日志保留，不将这些fixture更新当生产缺陷。
- pinned nightly实际Assembler ELF为142600bytes，SHA256
  `e55518d099fa8d564186c7a28e576f7f1cc71274d04bc9ea497320ffb07113d4`。
  原Native装载形状与完整call-depth门通过，最大路径32096/65536（原184528）；
  `prepare_inputs`帧154752→32bytes，main2928，最大业务单帧10688。
  Package/MM同次实际ELF深度43792/20544，均保持原65536门。
- Assembler控制BSS29040bytes，占8个4KiB wired页；新增代码另增4页，实际LOAD总计
  23→35页。准备payload仍为MM预留3个64KiB页，成功后显式收回，不能拿动态释放抵消
  初始wired charge。真实ELF经原assembler producer获得8个mapping（含256KiB原Thread
  栈）、6个初始handle、三个原Ordinary窗口及grant6/Ready6。这里是明确test-only
  attestation，未认证或签发新的machine generation，不是实际Guest boot证据。

- 最终C4/C3 kernel ELF分别2423792/2279080bytes，原汇编边界及51个runtime入口全部
  通过；最大231456/245760，bootstrap61024/60800（门限65536）。原boot_to_pm_active
  边界保留，没有提高kernel/HS/Native/Thread栈预算。

本批不签发整代输入，不运行Guest，不声称匿名fault、跨层Decommit/Release或十一根Ready
已验收。NATIVE-STACK-1仅关闭Assembler部分；RawStore、启动密钥等待、完整wired/五账
准入、Unavailable判定和D90扫描复杂度仍按各自条目继续。H3/H4、5.3、5.6保持未完成。

磁盘收尾：仅删除本批`target/h4-assembler-heap-build`，2309个文件、
1719414366 logical bytes；29份反汇编验证gzip往返后压缩保留。
收尾可用43182415872bytes（约40.22GiB）。13项文件改动的本批diff、
15项baseline备份、473项最终源码SHA、命令和正反例日志保留；Cargo.lock未变，未清理
其它目录或用户文件。


## 259. 首次 NativeHeap 等待原 fault 密钥就绪（2026-09-13）

承接§258的启动竞态，用户已授权自行决策。本轮只处理首次Reserve的就绪语义；
RawStore栈、已提交后的其它publication失败、整代资源准入与Guest验证仍各自继续。

### 决策与效果边界

Entropy Ready代表Unseeded服务已准入，不能当作CryptoReady或密钥已安装。Package的
StartAfter RawStore也不提供这种保证。原首次Reserve在fault view预检返回OperationDenied，
kernel将其记录为Aborted，MM回NotAuthorized，Native便ReadyFailed；调度先后会决定启动
结果。这是暂态就绪被误判成终态拒绝，不是缺少新的authority或新的Ready对象。

保留唯一FaultDispatchAuthority的Unarmed→Armed。匿名view reservation先完成原owner、
布局、range、capacity与epoch预检；仅密钥尚未就绪时返回WouldBlock，不交付prepared
view。MemoryControl对Reserve的此类无副作用预检失败直接返回WouldBlock，不新建
anonymous journal/tombstone、不消费kernel operation/object/mapping高水位、不发送HS。
原lifecycle在fault预检后才写入view与runtime mapping，故此出口没有局部资源需要回滚。
Preserve/Decommit及其它明确错误维持原处理；后续publication与fault认证门没有放松。

MM在调用kernel之前已经保留同一Prepared请求、Virtual布局和本地配额，高水位在这里
确实已消费；不能把“kernel未消费”扩大成所有层未消费。WouldBlock经原bridge变为
Pending，原等待循环与Native客户端使用同一request id重放。密钥装载后再做完整预检，
才依次HS Prepare/Commit及原view publication。没有新Ready事实、队列、计时器或重试账。
Native仍受原64-poll上限约束，source长期不可用时保持失败关闭和D90，不能无限等待或
用固定seed降级。公开ABI/codec、grant与Ready preimage均未增加词汇。

### 对抗性复核

- 检查了lifecycle第一次写入的位置，拒绝只在上层把OperationDenied改名为Pending：
  如果保留原Aborted记录，同一ID将永远重放错误，无法在arm后继续。
- 将就绪检查放在原合法性预检之后，错误owner/旧layout不因Unarmed获得暂态重试待遇。
  等待期间target退出，后续arm不能重新给它创建mapping；原D90门必须重新验证。
- 独立审计确认MM bulk与anonymous共用原布局槽，但`require_no_pending_anonymous`按
  完整requester隔离。其它root的bulk仍可推进；kernel的wired bulk range预检不要求
  fault密钥。Entropy实际也先取得source窗口才Ready，随后按原RNG/DRBG流装载密钥。
  MM的共享next_layout_operation不等于kernel anonymous或HS高水位，不能混算。
- 已提交后因其它原因publication失败的保留/恢复语义没有并入本项。§258关于MM非暂态
  错误fail-stop的独立债务继续；本项不声称它已解决。

### 验证记录

证据目录：`target/review-2026-09-13/h4-heap-key-readiness/`。

- 完整host kernel C4/C3为1067/977项、服务220/163项通过。新增kernel测试在真实
  BootWired fixture和原FaultDispatchAuthority上执行129次同ID等待，验证kernel journal、
  operation/object/mapping高水位、VM容量与不可见view不变，再通过真实one-shot arm
  完成同一HS事务并发布Reserved view。HS回执为明确测试注入，不代签实际HS执行。
- 旧layout在Unarmed时仍为明确Aborted/StalePermit；等待后D90退出仍为Aborted且没有
  projection，后续arm不能复活目标。首次退出测试误期望ProcessExiting，实际原start_fact
  只接受Live而返回InvalidHandle；依源码收紧断言，失败日志保留。
- MM新增测试验证WouldBlock维持唯一Prepared、Virtual charge和同一kernel wire，随后
  Prepare/Commit不新建operation；另一requester可经原bulk reservation/publication完成
  窗口，相同requester仍WrongPhase。该双root fixture验证隔离机制，不声称真实Entropy
  BootGeneration已运行。Native Pending同ID重放沿用现有客户端与§258回归。
- 三项编译成功的生产变异：恢复早期OperationDenied、跳过Unarmed门、将等待写为
  terminal tombstone，均由实际行为测试以101失败；finally恢复exact SHA后上述完整
  host集再次通过。没有把编译错误或0项测试当作反例。
- pinned nightly实际C4/C3 kernel ELF为2423800/2279072bytes；原汇编边界及51个runtime
  根全通过，最大231456/245760、bootstrap61024/60800（预算65536）。没有提高任何栈
  或容量。实际命令、ELF/hash、源码473项manifest及调用图保留。Native/MM/HS生产代码
  本批未改，不重复构建它们；其真实跨层时序仍待联合generation验证。

本项只关闭“首次Reserve将未就绪误作终态”的机制缺口。原64-poll边界、source长期
不可用的ReadyFailed/D90、真实十一根调度及fault→HS/跨hart回收还需5.7/5.8验收。
RawStore NATIVE-STACK-1、已提交后的其它publication错误、Unavailable判定、D90扫描与
完整wired/五账准入继续。H3/H4、5.3、5.6及OS总目标保持未完成。

OpenSpec strict、原architecture-debt门、diff和本批改动区格式检查通过。9项baseline备份
与8项本批改动SHA/diff保留，最终473项源码与构建前逐字相同，Cargo.lock未变。
仅清理`target/h4-heap-key-readiness-build`，1004个文件、901127310 logical bytes；
26份反汇编验证gzip往返后压缩保留。收尾可用43128135680bytes
（约40.17GiB），未删除其它缓存或用户文件。

## 260. RawStore generation plan 与挂载路径的栈闭合（2026-09-13）

本项承接§248登记、§254复现的NATIVE-STACK-1，只处理RawStore实际Native调用链的
页面/条目按值传递。原C3/C4深度118448/118480超过65536，不能靠扩大栈或把Ready前
存储移入尚未就绪的heap放行。用户授权自主决策；独立只读审计检查了摘要、owner和Flush
边界，机械性packaging调用迁移由低消耗agent完成后复核。

### 决策与边界

BootSession、ReceiptOnly、RefMutation和ObjectPutNew四类plan原来各持有两张4096-byte
页面，还在builder/Facts/Result之间复制。现在保留原proposed anchor，以及transaction的
624-byte规范头；4064处的transaction digest已有唯一来源，即anchor.last_transaction_digest。
格式规定624..4064全零，故无须把这些字节放在plan中。render先清空调用者页面，再复制
原头和摘要，并走原TransactionPageView parser。没有新交易身份、业务字段重算或格式版本。

Anchor增加encode_into，builder顺序复用一页：placeholder anchor求intent、base求digest、
完整transaction编码并校验、取header/digest、final anchor再次验证intent。规范intent仍将
transaction digest与CRC位置清零，避免循环；完整codec及所有binding/ledger校验保留。
业务commit编码与allocation authoring各有明确不可内联边界，使阶段局部页面不驻留在
后续深层扫描帧内。Receipt/Ref与ObjectRecord相邻校验也顺序复用原临时页。

运行态依旧先写canonical write set与transaction，再第一Flush，再写inactive anchor，
最后第二Flush。transaction render之前可能已有Write成功，render失败必须Fatal/drop；
anchor render失败同样不能恢复base。仅原“零成功Write且provider明确拒绝”出口回收唯一
admitted owner。两次Flush与Write调用的TakeResult/Close都完成后，promotion才取得原
BLOCK_WRITE_BUFFER作为scratch；它从plan重建transaction，不把缓冲区旧内容当作I/O证据。
所有promotion仍完整parse/bind并复核物理ledger，失败消耗并清理sole owner。

segment fact只需摘要，改为96-byte规范头后流式哈希4000个零字节（包含末尾32-byte摘要
槽的规范零），完整page encoder仍使用原raw_store_page_digest。Object merge的current/base
叶先验证root、边界顺序和计数溢出，再就地复制到原两叶journal；拒绝前不触碰已有journal。
没有新增heap、BSS页面、registry、缓存或authority；provider授权与业务边界不变。

### 对抗性复核与证据

证据目录：`target/review-2026-09-13/raw-store-stack/`。

- 第一版compact方案仍在promotion达到76704/76736；复用归还页后峰值转到mount的
  整叶数组复制71008/71040。后续阶段内联和嵌套Receipt/Ref页也逐项由真实调用图定位。
  中间失败的完整深度和帧表保留，没有删边、缩根或提高预算来获得通过。
- 新回归覆盖独立规范transaction/segment完整字节、脏页重复重建、头/摘要篡改、零尾长度、
  segment overflow，以及current/base叶错误root、倒序、计数耗尽时journal不变；已有
  四类plan、重挂载与Write/Flush前缀故障语料继续运行。promotion测试显式使用脏scratch。
- 四项编译成功的生产变异：不清transaction尾、不清anchor保留区、segment少哈希32个零、
  current叶预检前清journal，均由实际单项行为测试以101失败；每次finally恢复exact SHA。
  初次编码用了固定32-byte read_array读取624-byte头，以及Native错误枚举名，两处编译
  失败已修正并保留日志，未计为反例。
- 最终RawStore C3/C4 ELF为518376/518344bytes，完整_start深度65344/65376，原Native
  65536预算、17层BLAKE3保守递归界及原汇编形状门均通过。C4形式余量只有160bytes，
  不宣称后续改动可免测。与§254实际ELF比较，两模式LOAD均227个4KiB页；RW各段仍为
  412376、4096、4096、172032bytes，没有把节省的栈换成额外wired页面。

本项与§258一起关闭已知NATIVE-STACK-1。它不证明真实VS设备执行、十一根Ready或同盘
恢复，也不替代完整wired/五账联合准入。实际generation与跨hart/故障矩阵继续按5.7/5.8；
Unavailable判定、已提交publication错误和D90扫描保持独立债务，H3/H4、5.3、5.6不勾选。

最终完整host：shared 494项、服务C4/C3 220/163项、packaging 332项（原7项ignored）、
kernel C4/C3 1067/977项通过。最终源码重建kernel ELF为2423800/2279072bytes；原
汇编边界与51个runtime根通过，最大231456/245760，bootstrap61024/60800/65536。
RawStore两模式实际ELF、hash、完整调用图与473项源码manifest保留；其它Native/HS未
在本项重复构建，不据此宣称跨层真实执行。9项本批改动、10项baseline备份，Cargo.lock
保持不变；OpenSpec strict、architecture-debt、diff与本批改动区格式检查通过。

仅清理本轮`target/raw-store-stack-build`，1854个文件、1395916017 logical bytes；
28份反汇编验证gzip往返后压缩保留。收尾可用43001032704bytes
（约40.05GiB），未删除其它缓存、测试密钥或用户文件。


## 261. C4 RawStore 真实入口、Secret staging 与完整栈复核（2026-09-13）

### 缺口与本项边界

5.6复核发现：§214的C4 producer已声明四domain/256页staging/Ready v5，但Native入口
仍固定使用C3空domain表、零slot与Ready v4。原fixture也允许同一份零staging ELF进入
C3/C4 producer。故§260的C4 feature构建只证明了当时的零slot代码形状，不能推导实际
四slot ObjectPut路径已经通过栈门。本项接通这条已决定的契约，不切十一根generation。

编译选择现在统一绑定domain表、slot数和Ready函数。C3仍为空；C4为role8/9/10/11、
domain1/2/3/4，前三根三项读取，Assembler九项且不含ReleaseObject。256个4KiB payload
页放在原Secret scratch PT_LOAD尾部，未创建新映射、Buffer、DMA、heap或第二个owner。
原stream table存入同一区域并由sole service owner独占借用，正常owner销毁显式scrub。

两个新绝对符号声明staging首尾。producer要求精确0/256页、页对齐、位于零文件字节
RW/NX Secret scratch的末尾，且前方至少留一页metadata；完整scratch容量仍由原签名
RootImagePlan进入BootWired账。Ready v4/v5与容量必须匹配；C3/C4 ELF交叉使用被拒绝。
额外复核发现generic SystemRootPackagePolicy可选择Audit模式绕过RawStore ELF检查，
现显式拒绝RawStore entry使用audit_spool；真实Audit fixture冒充RawStore也被拒绝。

### 无指针策略与生命周期

实际C4 ELF首次暴露8个R_RISCV_RELATIVE，来自domain表中的静态operation切片指针。
RawStoreBootDomainBinding改为u16 operation_mask；编译期限定原十个连续ID，构造helper
拒绝空、倒序、重复和未知ID，canonical gate拒绝未知位。Ready仍哈希原operation count
及升序u32 ID，独立C4 preimage回归证明字段顺序与权限集合未变，无ABI/Ready版本变化。

开启真实ObjectPut分支后完整栈达到81904bytes。最终按已有生命周期拆分：mount与启动
临时值在initialize_raw_store返回时结束；COW中间布局在prepare_new_object_put_layouts
返回后结束，admitted owner仍由原commit_new_object_put消费为plan；record/object验证
顺序复用一个4KiB页。原Write/transaction→Flush→inactive anchor→Flush→promotion保持。
准备期ResourceExhausted/Fatal分类、原owner恢复和ticket重试边界不变。

Ready失败现在从publish_ready_and_serve正常返回KernelStatus，触发原地Drop，再由entry
声明失败；成功后借用同一owner进入不返回的serve循环，避免为显式按值drop保留整份owner。
正常销毁与fatal退出分开证明：fatal ProcessExit不展开Rust栈，原Secret映射由D90冻结，
D130 detach后逐页scrub再reclaim。本项没有实测十一根staging的具体fatal时序，不能把
通用生命周期测试或Drop测试写成该路径已运行。

### 验证、成本与未完成项

证据：target/review-2026-09-13/c4-raw-store-runtime/。

- 完整host：shared496，服务C4/C3 220/163，packaging334（原7项ignored），kernel
  C4/C3 1067/977。最后的Audit模式约束追加后重新运行完整packaging与真实ELF producer。
- 六项编译成功的生产变异分别移除未知operation位拒绝、staging长度、staging尾部、
  Ready容量绑定、stream state scrub、Audit模式约束；均由实际单项行为测试以101失败，
  finally恢复exact SHA。不是把编译错误当反例；初次autoref、阶段借用编译错误与中间
  栈超限日志单独保留。最终shell形状门counter反例也实际执行，修正了一处样本计数错误。
- 最终RawStore C3/C4 ELF为518864/603752bytes，完整_start深度57808/65168；原65536
  与17层BLAKE3保守界不变，Native形状及零运行时重定位通过。C4仅余368bytes形式余量，
  后续改动须重跑。不能使用§260零slot工件替代这一份实际四slot证明。
- C3/C4 LOAD为227/500页；scratch分别172032/1220608bytes，即42页metadata与
  C4额外256页staging。stream table为40/776bytes，均容纳于原42页metadata；普通
  data映射页数不增。差额273页由256页staging和17页新增可达代码组成。
- 实际C3/C4 ELF均经正式Rust producer接受，反向使用被拒绝；五handles、两个bulk窗口、
  原Secret stack262144bytes与八个plan mappings保持。含startup和stack的RootImagePlan
  memory_bytes共292/565页。这只是该plan常驻页数，不是十一根完整资源准入或额外
  VM/authority/Invocation成本的替代。probe使用明确test-only attestation，未签生产bundle。
- 最终kernel C4/C3 ELF为2423760/2279072bytes；原汇编边界、51个runtime根均通过，
  最大231456/245760，bootstrap61024/60800/65536。只改packaging的末项约束后重建，
  两份ELF须逐字节相同，并刷新完整473项源码manifest。其它Native/HS未在本项重建。

本项关闭实际C4 RawStore入口接线与其已发现的栈阻断。完整wired/五账联合准入、十一根
Ready与真实设备/同盘恢复继续按5.6/5.7/5.8处理；H3/H4、5.3、5.6不勾选。当前全局七根
与HS整代保护门仍关闭，不能把host测试、ELF形状或离线工件写成已完成十一根切换。
15项本批改动、21项baseline备份；Cargo.lock保持不变。

OpenSpec strict、architecture-debt、diff及本批格式门全部通过。仅清理本轮
target/c4-raw-store-runtime-build，1986个文件、1491463923 logical bytes；
28份反汇编验证gzip往返后保留。收尾可用42879881216bytes（约39.94GiB），
未清理其它缓存或用户数据。


## 262. C4 PM 真实协调入口、Clock 路由与根容量（2026-09-13）

### 发现与决策

5.6继续核对实际Native入口时发现，C4 producer已有十二槽PM工件，但process-manager
仍调用七根Clock helper并只遍历六个child permit。kernel的PM CapInvoke分流也直接
比较旧Clock raw handle。只替换服务端常量会在第一次ClockNow就被分流层拒绝。

PM现在在编译期同时选择root count、child permit与Clock helper；C4为十个permit和
Clock槽11，七根构建保持其独立输入。没有runtime版本探测或fallback。原PM Entry与
Ready v1不变，PM仍只执行Clock、Ready、Wait、StartCommit、Close和原idle；StartAfter
资格由原kernel ledger判断，PM不复制DAG，不引入workspace装配或第二套启动状态。

kernel分流改按Clock类型和Now操作识别请求，再把完整request送入原当前publication
句柄表与machine-facet authority。类型识别本身不授权：原表解析仍验证slot、generation、
Clock类型与ReadNow rights，原grant和Clock对象继续核owner/lifecycle/revocation。
十二槽行为测试证明旧槽7不能伪装Clock、槽11不能伪造新generation，错误owner与旧
lifecycle被拒绝，失败返回零结果且不会读时钟或改表。另有源结构检查固定分流到该链。

对抗审计又发现LaunchAuthority池固定为七槽。准确失败时机是整代resident materialization
的reserve_boot_root_layouts阶段：按root顺序为每项预留Process/Thread/Permit/Authority，
第八项Package找不到authority槽；尚未分配该代resident backing、seal draft或启动PM，
原prepublication abort负责回滚。不能把这一缺口误记为Package的StartCommit失败。

池容量现在按相同编译期roster选择7/11，每根仍只有原来的一个LaunchAuthority。未扩大
Process/Thread/Endpoint/Permit数组或改变生命周期。原容量回归扩展为完整roster预留，
验证第N+1项拒绝、失败AddressSpace可回收、撤销一项后slot带递增generation重新使用，
最后释放其余预留。其它wired、Audit和签名generation预算仍按5.6联合处理。

### 验证与资源

证据：target/review-2026-09-13/c4-pm-runtime/。

- Host直接编译并调用生产pm_main；只有trap执行器替换为测试期待队列，逐次比较a7与
  a0..a6。两种配置各4项测试覆盖真实协调循环、Ready前Clock失败、超时原permit重试、
  terminal先于后续启动、一次Yield后Sleep。测试的终止哨兵只存在于host，未增加生产抽象。
- 完整服务C4/C3 220/163，packaging334（原7项ignored），kernel C4/C3 1069/979通过。
  新Clock路由与十二槽authority测试也在变异恢复后重跑。shared仅修正helper注释，未改ABI。
- 五项编译成功的生产变异恢复旧Clock、六child循环、忽略terminal、七authority容量、
  旧Clock分流均被对应测试以101拒绝，finally恢复exact SHA。其中旧分流变异由源结构
  检查捕获，其余为实际host行为；源结构检查不替代guest执行证据。
- 真实PM C3/C4 ELF为42776/42904bytes，完整_start深度均11392/65536，保留原17层
  BLAKE3保守界；ELF形状、零运行时重定位通过。两种工件均为7页LOAD，含startup与
  262144-byte Ordinary stack的单root RootImagePlan均72页、四mapping。
- 正式producer对实际ELF验证C3/C4的8/12槽、6/10个child permit、Clock7/11及grant2/3，
  工件的profile投影交叉使用被拒绝。probe仅使用明确test-only attestation，未签生产bundle。
  PM Ready v1不编码root数，generic producer不能从任意ELF静态证明其协调行为；本项
  的证据是同批源、Native构建、实际入口测试与对应producer输入，不能替任意二进制背书。
- 最终kernel C4/C3 ELF为2423744/2279080bytes，51个runtime根最大231456/245760，
  bootstrap61024/60800/65536，原汇编边界与完整调用图门均通过。实际FORMAL_RUNTIME_STORAGE
  仍分别13541376/13467648bytes，RW LOAD MemSiz仍13561856/13488128，text页数也未增。
  四个新增authority槽没有增加当前完整ELF的常驻页；这不代表其它十一根资源已准入。

### 后续边界

本项关闭PM真实入口与根authority容量两个已定位的缺口，5.6仍不勾选。当前默认整代和HS
仍保持原exact-seven guard；接下来联合核对剩余Native入口、Package selector trust与
machine policy、十一根实际wired/boot/Audit预算和完整signed input。没有运行十一根guest，
也未声称真实Ready、CryptoReady、同盘恢复或D90/D130整代回收已完成。


## 263. C4 最终 manifest 与原制品 provisioning 信任对账（2026-09-13）

### 发现与决策

§217留下的Package selector trust缺口现在有具体反例：Package producer把调用方传入的
epoch与完整roster写入原StartupData，原profile投影只证明wire与artifact自身缓存一致；
它不能证明这些值与后来构造的machine manifest相同。原fixture使用epoch7，公共七根
manifest使用epoch1，单独计算canonical digest并不构成信任准入。

构建方向仍是roots→manifest。新增packaging::c4_machine_policy_digest在最终manifest
已有唯一provenance policy后，重验原十一份工件，再返回原shared canonical digest。
没有公开第二个ProvenanceTrustPolicy构造器，没有让shared反向依赖packaging，也没有
新增生产容器、runtime模式或状态。原shared digest仍是纯编码/散列接口。

新入口先validate manifest与十一根roster，逐根比较完整MachineBootRootProfile，而非
只看ELF或image digest。比较复用原c3_generation函数，仅扩大为crate内可见。再从
Package/Assembler的原plan和image解析StartupData，两份CatalogBinding必须等于同一
构造输入；Package epoch、完整key数量/顺序/key ID/public key字节必须等于最终policy。
最后用该唯一policy校验十一份attestation，期望PackageRevision取自刚与manifest全等的
原artifact profile。原制品自己的signer不能反过来选择trust roster。

手写root_profiles_equal当前覆盖全部字段；未来新增字段仍须同步更新。这是既有维护
约束，单独记录，不在本轮混入shared类型重构。新入口不验证catalog对象的实际内容，
也不提供物理容量、kernel/bundle装配或运行发布证明；后续C4 generation须在此对账后
继续完成这些原准入条件。

### 对抗验证

证据：target/review-2026-09-13/c4-provisioning-trust/。

- 完整packaging338通过，原7项ignored保持；新增四项测试覆盖有效联合输入、无效
  manifest、epoch漂移、八key最大roster、子集/超集/非首key替换、完整profile漂移、
  未受信signer。子集和非首key替换特意保留实际signer，证明“签名仍能验证”不等于
  “provisioning一致”。非首替换保留首项及排序，不能只验首key或数量。
- PM、Package、Assembler分别只改变charge policy时，image相同也必须由完整profile
  对账拒绝。另分别替换这三根的signer，保留原profile及Package embedded roster，必须
  在正确root index返回UnknownSigningKey，覆盖首根、Package与最后一根。
- 七项生产变异全部编译成功并由对应测试以101拒绝：删除manifest validate、删除Package
  epoch比较、删除整表roster比较、退化为image-only profile、漏验PM/Package/Assembler
  attestation。前两项固定错误归属与早期边界，后续验证仍可能拒绝，不把它们写成独立
  绕过；其余反例证明相应遗漏会放过不一致输入。逐项finally恢复exact原源码，随后跑
  完整packaging回归。中间probe编译/fixture布局失败日志保留，不计入变异证明。
- 使用pinned nightly-2026-07-20离线重建全部十一根真实C4 Native ELF，全部通过原
  形状、零运行时重定位及完整_start调用深度门；原65536与17层BLAKE3保守界保持。
  本轮没有修改Native/kernel/HS源码；kernel证明沿用§262，本轮没有重建或声称重验它。
- 十一份实际ELF均经正式C4 producer生成plan/image/handles，并通过本入口联合对账。
  probe使用明确test-only attestation与epoch7，boot/provenance public keys独立；catalog
  只是长度146的fixture binding，没有生成或验证真实signed catalog。测试memory policy
  为workspace4096页、每root1024页、四reserve各4096页，只用于构造信任输入，不能
  当作physical admission或生产memory policy。公共七根manifest、错误epoch/roster和
  PM scalar漂移均被拒绝。

### 同批资源事实与下一项

| Root | ELF LOAD页 | 完整plan页 | Native完整深度bytes |
| --- | ---: | ---: | ---: |
| PM | 7 | 72 | 11392 |
| MM | 111 | 176 | 20544 |
| Audit | 335 | 400 | 11296 |
| Block | 16 | 81 | 12096 |
| RNG | 14 | 79 | 12320 |
| Entropy | 23 | 88 | 12144 |
| RawStore | 500 | 565 | 65168 |
| Package | 35 | 100 | 43792 |
| Identity | 32 | 97 | 51984 |
| Credential | 43 | 108 | 56528 |
| Assembler | 35 | 100 | 32096 |
| 合计 | 1151 | 1866 | — |

完整plan共68 mappings、61 initial handles；每根startup1页与256KiB栈64页在LOAD之外，
总增715页。guard只计虚拟区间，MM import临时传输页尚不在这1866页内。RawStore仍只余
368bytes形式栈余量，后续触及它必须重验完整调用图，不能以本轮通过替代未来构建。

当前MAX_BOOT_RESIDENT_PAGES/VM leaf/fault resident同源1024。因此若将这些plan提交当前
生产路径，首先在boot_runtime的validate_blueprint_admission就会失败；其后的
validate_production_resident_budget还要求semantic+MM transport同时容纳。两者都先于
ledger begin。本结论来自实际plan和源码核对，未运行十一根generation来伪称guest证据。

下一项单独联合处理resident与VM页表池、MM import/registry及MM自身ELF反馈、HS实际
inventory、boot slots/Audit和signed memory policy。禁止单独把某一个1024改大或使用
probe额度放行。本轮不改容量，不打开默认exact-seven/HS保护门，不勾选5.3/5.6/H3/H4；
十一根Ready、CryptoReady、真实设备/同盘恢复和整代回收继续按原5.6/5.7/5.8推进。

本批只改两份packaging源码和三份OpenSpec文档，八项baseline备份；Cargo.lock不变。
OpenSpec strict、architecture-debt、diff及本批格式门通过，最终四项信任回归重跑通过。
保留原Native构建时与最终473项源码manifest，两者仅上述packaging源码有差异。
仅清理本轮target/c4-provisioning-trust-build，共2943个文件、
1689228847 logical bytes；十一份反汇编经gzip往返校验后保留。清理后可用
42738360320bytes（约39.80GiB），未清理其它缓存或用户数据。

## 264. C4 resident、VM 索引与实际栈的联合准入（2026-09-13）

### 决策与实现

§263的实际十一根plan已有1866页，原1024页机制无法物化。容量不能逐个常量放宽：MM
registry随页数增长，增长又进入MM ELF和import；VM还保存设备及临时别名；kernel静态
索引扩大后，D130扫描的完整调用栈也会增长。本项按这条反馈链一次核对。

C4 boot arena取8MiB，即四个2MiB连续extent、2048个4KiB槽；这是容纳当前峰值所需的
最小整extent数量。MM registry、kernel resident authority、materializer和HS boot journal
引用原shared物理profile。C3编译仍为4MiB/1024；没有runtime fallback或第二份资源owner。
VM PTE ownership索引独立取4096，物理页数不再借用VM索引上限。设备PTE没有boot arena
backing，bulk prepare也可同时保存同页在owner/provider的两条PTE，二者都占索引。
原准入继续要求semantic+transport同时小于物理与VM上限，容量不足仍先于物化发布拒绝。

实际C4 D130整代撤销扫描深度423984bytes。按既有允许扩大栈的裁决，Thread/idle实际
分配同步改为512KiB，live-token/call-depth预算496KiB，入口余量仍16KiB；C3保持256/240。
verifier读取ELF的实际allocation/offset/stack/token anchors，只接受这两个精确组合。
bootstrap仍64KiB，HS仍128KiB，Native完整_start仍65536。首次构建的bootstrap153008
失败来自VmCore::init_at把4096项整数组先放到栈上，再写入目标；改成逐项直接写目标，
消除131072byte临时副本。没有新增长期scratch、绕过完整调用图或只抬验证阈值。

8MiB arena使runtime workspace GPA base随原连续布局从0xC4600000移到0xC4A00000。
HS按完整四extent映射、撤销、scrub和recycle；runtime aperture仍在相同1GiB分支。
四处测试文件的旧基址夹具改为shared常量与页偏移。完整C4 kernel最初因此出现8项夹具
失败，修复后1070项通过；没有为旧地址增加兼容入口。

### HS 父账缺口

复核发现§229实现中的实际漏账：prepare_memory_frozen调用validate_memory_admission
取得包含live transport的usage后丢弃返回值，随后用原semantic usage绑定父账；关闭
transport却又退款。现于原BootResidentOperationLedger上把校验与bind放进同一小方法，
production exclusive lease借出原ledger/memory字段并在原FrameLedger闭包内调用。
boot_generation仍由InventoryBoundReceipt填入，不能由外部quota输入提供。

测试改走这个生产组合方法并传原usage，验证超额在物理claim前拒绝、成功绑定含运输页、
关闭后回到semantic usage、重放不二次退款，四类恢复reserve lease仍持有。
这里纠正§263 inventory的适用层次：manifest/shared纯检查不是物理准入，但HS
WorkspaceMemoryJournal::bind会逐类按512页向上取整，真实claim四类reserve的extent，
失败回滚本次claim。不能把“没有物理准入”推广到HS，也不能把probe的fixture额度当成
正式signed memory policy已通过该物理准入。

### 同批实际资源

证据：target/review-2026-09-13/c4-resident-admission/。

MM registry使用结构化Option记录，每槽160bytes，不持有整份wire buffer；1024/2048槽
registry实测317744/481584bytes，增加163840bytes即40页。MM LOAD由111增为151页，
完整plan由176增为216页。wire最大值则为65158words/521264bytes，二者不可混算。
MM Ready绑定原接口、角色、操作和schema，容量由本次ELF/PackageRevision/profile绑定，
不能单靠Ready digest证明静态容量。

| 项目 | 当前C4值 | 限制或说明 |
| --- | ---: | --- |
| 十一根完整plan resident | 1906页 | 68 mappings、61 handles |
| plan virtual / preserve | 1928 / 1627页 | guard仅计virtual |
| bulk窗口 | 10窗 / 11页 | 全部WriteTransferred |
| import实际wire | 55672words / 445376bytes | shared原schema计算 |
| boot同时存活 | 1906+109=2015页 | 2048页，仅余33页 |
| VM混合owner压力 | 2048+256+11=2315项 | 4096项；设备数量是保守机制压力 |
| VM页表池保守上界 | 224页 | 原240页池不扩容 |
| kernel bootstrap / runtime最深 | 61024 / 423984bytes | 65536 / 507904 |
| HS完整_start | 123040bytes | 131072 |

其余十根plan与§263相同：PM72、Audit400、Block81、RNG79、RawStore565、Entropy88、
Package100、Identity97、Credential108、Assembler100。全部Native深度保持，RawStore
65168/65536仍只有368bytes余量；后续改它必须再次跑完整调用图。

VM页表池按11个root+mid计22页、68个小于2MiB的mapping最坏136个L0、连续MM import
最多2个L0、32个共享Device/Bulk/Anonymous runtime槽最多64个L0，合计224。当前user
window是2GiB..3GiB、恰好单个1GiB区域；此前代理误读地址数量级已纠正。当前heap、
设备及bulk单项均小于2MiB，这个界不承诺泛化匿名API的任意大range。bulk provider记在
runtime槽，owner原映射已计入initial mapping，不为其恢复凭空新增第三个范围。
共享supervisor branch来自外部sealed backing，VM只复制root entry，不消耗这240页。
外部页表仍须计入独立HS/boot-wired库存，不能从整代物理账抹去。

C4 kernel整ELF LOAD共6516页，FORMAL_RUNTIME_STORAGE为24973312bytes；C3分别为
3684页/13467648bytes。32个Thread与idle栈增量8650752bytes，其余为resident/VM与
C4类型布局差异，不能全归因于栈。HS C4 LOAD348页、原PRODUCTION_LEDGER695496bytes；
C3为265页/376008bytes。这些实际wired成本保留给下一项完整machine physical inventory，
没有用8MiB user resident arena包揽HS与kernel自身内存。

### 验证与边界

- shared C4/C3为496/491项，services为220/163，PM两档各4，packaging338项与原7项
  ignored，kernel1070/979项通过。HS原owner/aperture/reservation/FrameLedger/workspace
  journal使用限定硬件边界harness，两档分别87+63项通过。直接macOS Cargo编译HS的
  RISC-V寄存器失败和一次C3 harness混合feature失败保留日志，均不计为产品测试证据。
- 新VM测试经实际API映射2048个不同resident、256个device和同resident的11个alias，
  查询真实owner并核对2315项占用。它不声称guest启动实际同时映射256个MMIO页。
- 四项生产变异分别丢掉adjusted usage、将四extent aperture截为二、删除physical gate、
  VM索引退回2048；全部编译成功并被实际测试以101拒绝，逐项finally恢复exact源码。
  第一次实际kernel ELF的153008 bootstrap和423984 runtime超限另作为失败证据保留。
- 全十一根真实C4 Native、C3/C4 kernel与HS均以pinned nightly-2026-07-20离线构建，
  通过原形状/重定位/入口和完整调用深度门。最终源码重新固定制品、proof及source manifest。
- 实际producer输出十一份plan/image/context/handles并通过§263联合信任入口；catalog
  仍是146byte fixture binding，attestation与memory policy仍test-only。2015页是这些实际
  制品加该fixture输入的容量事实，不是完整signed generation或guest Ready证明。

本项关闭已定位的容量耦合和HS漏账，5.6继续开放。下一项先形成完整C4 generation与
真实catalog/签名memory policy，再联合核对HS实际extent库存、kernel wired、boot slots、
Audit spool及启动工作负载；签名raw回读和原host/cross/ELF门通过后才运行十一根。
默认exact-seven与HS整代保护门保持关闭，没有用fixture触发实际发布。
更正（§265）：本节最初把workspace resident ceiling高于2048判断为可能在fault时耗尽
metadata，并提出新增全局上限检查。该判断遗漏了§238已有的逐操作resident/VM实际预留，
后经原路径反证撤回；ceiling是授权上界，实际promise仍须逐次取得可靠容量。没有新增
这条policy约束。MM Ready原事务先回收109运输页，之后Package/Assembler两组heap最多
96页，当前闭合启动需求为1906+96=2002/2048、余46页；这不是任意后续扩容承诺。

D130扫描仍含随profile扩大的按值数据，这是已知栈成本；本轮按明确栈裁决容纳，若未来
继续扩容须重算或单独拆除副本，不把该重构混入本项。未宣称5.3/5.6/H3/H4、CryptoReady、
同盘恢复或十一根D90/D130回收完成。

本批18个文件变更，21项baseline备份；Cargo.lock不变，原工作树status条目仍301。
OpenSpec strict、architecture-debt、diff及本批格式门通过，最终三项kernel容量/索引/栈
回归重跑通过；最终473项源码manifest与制品重建固定。仅删除本轮
target/c4-resident-admission-build，共4189文件、2887539764 logical bytes；
反汇编经gzip往返校验后保留。清理后可用42449182720bytes
（约39.53GiB），未清理其它缓存或用户数据。


## 265. Preserve 容量反证、真实 catalog 与 C4 boot slot 盘点（2026-09-13）

### 撤回不成立的限制

先复核§264尾部关于metadata的怀疑。本批一度在generation begin前增加workspace resident
ceiling不得超过2048的检查，并完成边界测试、三个变异与交叉编译。但继续沿原Preserve
路径检查后，原假设不成立：memory_control_anonymous在首次HS Prepare之前调用
prepare_anonymous_preserve，逐页占用ResidentPageAuthority的真实槽和VM retained leaf。
任一页失败都会释放本次已准备的前缀；合法fault消费已持有的exact槽，不再找Vacant。

这也解决了更难的交错：Decommit在HS完成scrub/退款后丢回复，kernel可以跨调用保留
CommitPending和关闭的resident身份。没有全局pending恢复锁，不重叠Preserve确实可以
继续；但它必须先拿到自己的真实metadata。没有空槽就先于HS Prepare失败，有空槽则
占住该空槽。单次同步gate不是跨调用保证，实际预留才是保证。第一次只读复核对此的
表述不够准确，已用这一控制流纠正。

resource-policy-design的“层次只是共同的上限”与runtime-memory-admission-design §238
已经规定了这两个层次。新增全局ceiling限制没有填补漏洞，反而把授权上界与容量担保
混在一起，因此全部撤回；boot_runtime与boot_generation恢复本批前exact bytes。
撤回实验的源码、三个变异、host结果和C3/C4 ELF保存在rejected-ceiling-experiment，
不计为最终生产变更的证据。最终只补未知Decommit与disjoint Preserve交错的原API回归，
不加资源owner、全局锁、状态或policy字段。

### 用同一 trust policy 检查完整 catalog

证据目录：target/review-2026-09-13/c4-memory-policy-admission/。

复用已签名ordinary consumer/provider1语料，经原DependencyBindings和catalog producer
生成完整268-byte Catalog：两个action指向同一consumer，选中两个node，Native closure
有两个member。CatalogBinding由全文派生，104-byte canonical往返通过。原offline
bootstrap_provision写入16MiB Package-domain raw store，再经mount、object tree walk与
RawStoreObjectRecordVerifier读回全文，核对object ID/commitment并重新import。

随后重用§264最终十一份真实Native ELF，系统工件producer使用独立测试SYS signer。
SYS与ordinary公钥按key ID排序，epoch统一为1；manifest唯一provenance policy同时
验证十一份SYS attestation、Package StartupData中的整表roster和完整ordinary catalog。
ordinary缺签名者/错epoch、SYS错roster/epoch、PM policy scalar漂移与旧七根manifest
均拒绝。boot公钥仍属独立角色。fixture memory取workspace virtual4096、preserve2048、
resident2048，root各1024，四类reserve仍各4096；这些是probe输入，不代表正式物理准入。

实际结果仍为1906 semantic页、68 mappings、61 initial handles、10窗11页，wire为55672
words/445376bytes，import109页，boot峰值2015/2048。新的catalog与两项provenance key
没有跨越现有StartupData页边界。此处已替换§263–264仅有146-byte假binding的证据，
但仍只是fixture trust下的host对账；没有签名十一根bundle或运行guest。

### durable slot 与 Audit 的不同边界

原build-kernel-artifact转换§264实际C4 kernel ELF，输出plan448bytes、image26689536bytes。
bootstrap stack/page-table输入为65536/262144bytes；不能以约2.4MiB ELF文件长度估算
page-template image。按原encoder的11 roots、12 edges、46 objects计算，metadata3840
bytes，payload从4096开始；全部实际对象按8-byte规则对齐后bundle需28856256bytes，
加4096-byte slot prefix共28860352bytes。当前16MiB slot少12083136bytes。

据此决定下一项统一generation采用每槽32MiB，当前输入余4694080bytes。第二slot及
normal block namespace起点一起移动，并进入同一manifest/digest/raw重建。按原起点LBA2048，
两槽分别为[2048,67584)与[67584,133120)，保护区结束于65MiB，原64MiB整盘也放不下。
正式raw工作值取96MiB，normal namespace仍有31MiB；最终须通过原RawStore geometry门。
本批保持
冻结七根machine source；最终kernel编入C4 manifest后须重测。该计数是原producer字节
和原encoder布局的准确盘点，尚未生成或认证正式C4 bundle，不能代替后续46对象assembly。

其余boot对象槽有余量：root11/16、edge12/64、object46/64、mapping68/128；单root最大
handle12/32，EndpointProvider7/16、Device2/4。C4 LaunchAuthority为11，恰好覆盖roster。
Audit spool328页已计入1906页，容量2048条、每条656bytes。64个pending Invocation先在
第65个返回ResourceExhausted；64个未Drain终态capsule会挡住新Audit。Drain释放capsule
但不退款累计预算，第2049次累计create才是AuditCapacityFailure。当前没有十一根启动/
恢复的实际累计调用量，不能直接判断2048够用，也不能无测量扩大spool挤占resident余量。
完整静态槽账、wire first-failure及逐对象SHA见resource-inventory与boot-slot-byte-inventory。

### 正式接线次序

唯一正式source仍是qemu-virt-m1-c3所include的七根profile。MachineGenerationManifest
的policy_digest仍为v4；独立v5构造摘要包含CatalogBinding，但尚未贯穿protected slot、
HS BootStore/source presentation和kernel expected digest。HS对runtime_memory的拒绝
是整代切换门，不能先删除。下一项统一catalog-bearing manifest、可重现typed source、
46对象assembly、32MiB A/B slots与raw签名/回读，再在同源HS/kernel上开放C4；复用原
emitter/encoder/publisher，不增加两份长期手工profile或runtime兼容回退。

5.6/5.7/5.8与H3/H4整代验收继续开放。实际HS extent库存、kernel/HS wired、Audit工作负载、
同盘恢复、十一根Ready/CryptoReady与D90/D130仍须逐项证明。

新增unknown_decommit_disjoint_preserve_never_outruns_resident_metadata回归使用原MemoryControl、
lifecycle、resident/VM API，仅在HS exchange边界返回typed观察。四个case覆盖未物化与已
取得backing但未安装PTE的页，分别保留零/一空槽：不足先于HS Prepare拒绝、两页请求
失败回滚已预留前缀、一页请求仅占真实空槽、原source/filler身份不丢；exact旧Commit恢复
后旧owner消失，槽generation递增复用。它不冒充真实HS丢包或guest故障注入。

两个最终编译变异分别删掉prepare_anonymous_preserve的失败前缀回滚、绕过首次HS前的
metadata预留；前者被新增交错测试拒绝，后者被原preserve_capacity_rejection回归的HS
panic边界拒绝，均为编译后的test failure（exit101），逐项恢复exact源码。

最终kernel host全量C4 1071项、C3 979项通过。473项源码manifest与§264最终manifest
逐项比较，仅新增回归所在测试文件不同，生产代码完全一致；十三份复用Native/kernel ELF
SHA逐项验证，故保留§264已通过的原完整调用图/边界证据，不重复构建未变化的生产制品。
本批交叉编译过的ceiling实验已独立归档，不能与这些最终复用制品混称。

本批最终变更四个文件（一个测试、三份OpenSpec），七项baseline备份；Cargo.lock未变，
原工作树status条目仍301。OpenSpec strict、architecture-debt、diff和本批格式门通过。
仅清理target/c4-memory-policy-admission-build的1158个文件、1037041569 logical bytes；
26份反汇编经gzip往返校验保留。清理后可用42282176512bytes
（约39.38GiB），没有删除其他缓存或用户数据。


## 266. 同一 formatter 生成完整 C4 typed profile（2026-09-13）

§265已取得真实catalog和十一份完整工件，但正式profile emitter仍把七根写死。不能先给
七根manifest塞入占位catalog再放开HS guard。本项先补齐无环构建顺序中缺少的typed
source生成能力，复用现有字段formatter；后续唯一manifest的catalog/v5切换继续进行。

原c3_profile的私有emit_source改为公开emit_boot_service_set_profile_source，输入仍是
原构造器已经验证的BootServiceSetPolicyProfile。它只序列化该事实，不验签、不授予发布
能力。原exact-seven入口仍先重验七个artifact再调用这一formatter；C4使用已有的
c4_root_profiles/c4_boot_service_set_policy得到完整输入。没有复制一套句柄、规则、DMA、
bulk或root字段输出器，也没有新增模式enum、runtime dispatcher或catalog authority。

输出root数组长度取实际root数，私有static统一为ROOT_* / ROOTS。若原profile带memory，
逐项输出MachineBootRootMemoryPolicy的role和三类ceiling、workspace三类ceiling、四类
reserve以及原BootServiceSetMemoryPolicyProfile；目标源码直接调用new_with_runtime_memory。
无memory的输入仍直接生成new。这个分支只存在于host formatter，目标源码只有所选的
一个constructor，不在运行时探测C3/C4。当前shared model与live v4算法未在本项改变。

冻结七根checked source只机械替换符号、generated header和panic文案，全部事实字段不变。
新增测试以当前typed profile重新emit并与checked文件逐byte比较。该文件应保持canonical
emitter格式，因此不交给手写代码rustfmt；最初selective formatter无法安全保持其原格式时
已拒绝写入，随后以exact emitter check替代。其它本批手写hunk仍通过原格式门。

### 编译后的完整回读

证据：target/review-2026-09-13/c4-generation-source/。

新增C4回归使用十一份真实producer类型的fixture工件；各root的virtual/preserve/resident
分别取不同值，四类reserve也互不相同。生成的Rust实际编译并执行，比较canonical policy
digest及完整typed Debug投影，包括嵌套句柄/调用规则和全部memory字段，不能仅由字符串
contains或“成功生成文件”代签。该回归测试serialization，不声称fixture额度已物理准入。

另复用§264最终十一份Native ELF和§265完整268-byte catalog，在同一epoch1双公钥policy
下重验工件与ordinary包。实际生成C4 typed source为140394bytes；独立crate编译并执行后，
105509bytes完整字段投影与原artifact-derived profile完全一致。它仍是fixture trust的构造
证据，没有改当前正式七根source的事实、没有签名十一根bundle或运行guest。

三项编译变异分别丢弃整个runtime-memory分量、把root resident ceiling换成preserve、把
reclaim reserve换成pager。外层测试均已编译，运行生成的Rust后被原投影比较拒绝，exit101；
逐项恢复exact源码。Packaging全量340项通过，原7项ignored保持。源文件名c3_profile暂未
为这项格式器改动单独迁移；唯一正式source切换时再统一工具命名，不创建并行手工profile。

### 下一项的边界已反证

CatalogBinding必须来自独立provisioning输入，Package/Assembler只做equality重验，不能
从它们反向确定expected。现有无参machine manifest仍可在编入最终checked C4输入后
作为唯一来源；不要求调用方运行时传入观察到的catalog。历史evidence冻结，新摘要另写
新目录，不覆盖§263–265的旧结果。

kernel已有正确的machine绑定位置：formal入口用同一manifest构造root policy，并把该
manifest.policy_digest传给prepare_formal_bootstrap；后者先核SourcePresented的machine
digest，再做bundle/object/kernel placement检查。后续使用已检查snapshot。最初代理提出
ManifestBootRootPolicy也必须持有catalog/digest，经这条原路径反证撤回；不增加重复owner，
BootPrivateHandoff已有digest-only字段也无需扩ABI。

下一项将CatalogBinding变为唯一MachineGenerationManifest的必需输入，policy_digest统一
为v5并删除外部独立C4哈希；生成完整checked source后联合原46对象assembler、raw签名/
回读、32MiB双槽与96MiB整盘、HS/SoS同源消费。HS runtime-memory guard在该联合闭环前
保留。原BootPrivateHandoffOwner已有真实memory admission/journal，BootStore注释中
“没有journal”不再准确，但不能据此单独删除整代门。Ready仍绑定schema与义务，具体
CatalogBinding不会因这次manifest切换而塞进Ready digest。

5.6与实际physical inventory、Audit累计workload、guest/同盘恢复和D90/D130出口继续开放。

最终源码复核后重跑实际producer，48个输出文件与已编译回读的输入逐byte一致；复用的
十一份Native ELF逐项重验§264 SHA。kernel与HS因生成符号及文案调整重新构建，不声称
二进制未变。固定nightly的C3/C4 kernel和HS均通过原交叉编译、边界及完整调用深度检查：
kernel bootstrap分别60800/61024bytes，runtime最大231456/423984bytes；HS两者_start
均123040bytes。新ELF与校验记录保存在本批目录；它们仍编入原七根事实，不能据此宣称
正式十一根manifest或guest验收完成。

本批最终变更六个文件（三份源码、三份OpenSpec），七项baseline备份。473项源码manifest
与最终构建输入一致；Cargo.lock未变。工作树status从301增至302，唯一新增的dirty路径
是本批修改的c3_profile.rs，其它status条目不变。OpenSpec strict、architecture-debt、diff
与本批手写hunk格式门通过。

仅清理本批target/c4-generation-source-build的1535个文件、906752131 logical bytes；
28份反汇编经gzip往返校验保留。清理后可用42208124928bytes（约39.31GiB），未删除
其它缓存或用户数据。

## 267. 完整46对象构造与真实物理库存反证（2026-09-13）

§266的typed source已闭合，但按上一项次序切换manifest前，物理admission仍缺实际完整
bundle。不能拿候选quota或resident槽余量替代FrameLedger库存。本项复用原assembler
产出完整构造输入，并以原HS初始化、账本和父额度实现核对。统一v5签名generation继续，
本项不把construction输入当成正式machine source。

### 原assembler的一条对象路径

c3_generation原build_bundle_spec/verify_bundle_semantics改为const N，接原validated root
array与每根plan/context/handles/image四份原始bytes。kernel的plan/image索引从4N推导，
StartAfter按已验profile mask的低位顺序展开并逐项回读。七根旧入口与十一根构造入口
共用这两个函数和原encode_boot_bundle，没有第二套object encoder、手工bundle或新的
runtime dispatcher。

同一opaque输出改中性名BootBundleAssembly，其内部signing key IDs由七项固定array改为
有界入口派生的Vec；没有新增C4输出类型或兼容alias。原raw publisher仍在打开signer/
创建临时输出前，先与唯一嵌入manifest的摘要比较。新的C4构造摘要不能通过当前七根
发布门。模块/旧CLI命名在联合source切换时统一，不因本项增加一条长期并行发布路径。

C4公开projection与assembler现在共用validate_c4_generation_inputs：重验完整十一根
工件、独立CatalogBinding、StartupData全文/完整provenance roster/epoch及十一项签名，
返回同一摘要与已验证signing-role facts。assembler继续回读每一个对象kind/bytes/digest，
并将四项对象digest逐一核对独立root profile，避免错误接线后encoder与verifier互相自证。
保留原kernel plan/image索引校验；嵌入kernel的machine policy仍由正式构建前的source
对账门负责，不把“kernel artifact结构合法”说成“内嵌C4 manifest已匹配”。

新增回归覆盖完整46对象和12边、kernel 44/45、错CatalogBinding、旧kernel image slot29、
最后一根Assembler未知签名者，以及C4构造在打开signer前被原发布门拒绝。另一回归把
Entropy execution context换成RawStore context并重新编码，使bytes/kind/hash互相一致；
仍必须因独立profile摘要不符而拒绝。现有七根30对象机制继续通过同一实现。

证据目录：target/review-2026-09-13/c4-generation-cutover/。
复用§264十一份实际Native ELF、§265的268-byte完整catalog与独立fixture trust，另用§266
实际kernel C4 ELF经原kernel producer生成plan/image。原encoder实际输出28856256bytes，
kernel image为26689536bytes，与§265布局盘点吻合；bundle有11 roots/12 edges/46 objects，
canonical digest记录于assembly-evidence.json。它未签名、未发布；kernel仍含七根manifest，
provenance contract仍标fixture。32MiB单槽的选择未因这份精确字节结果改变。

### 256MiB的resident槽余量不能证明物理页够用

原frames::init总是保留五组legacy区间。用§266实际HS C4 ELF与原rustsbi firmware跑
QEMU初始化，256MiB确为128个2MiB extent、106 reserved、22 free；512MiB为256/106/150。
该观察使用空raw，在后续受保护boot认证处失败，不能冒充完整generation启动。两个进程
均已结束，空raw已删除，原日志/命令/firmware与HS SHA保留。

physical-probe从当前frames/alloc/context源码机械抽取原reservation表达式，使用原
FrameLedger、boot_memory_admission和WorkspaceMemoryJournal。输入是上面的完整bundle
及artifact-derived profile：source需14个连续extent；kernel plan需13 resident、1 stack、
1 VS table，G-stage按其强制一extent上限计。queue/source/kernel/arena/handoff共36个
extent。256MiB在kernel resident ordinal7（第8个）首次失败，此时22个free全部耗尽。
该失败来自原账本逐项claim，不是仅从总字节数推算。

在512MiB，测试刻意保留所有source/queue/kernel/arena/handoff租约，既不预支将来关闭
退款，也不把HS static LOAD页再加一次到已覆盖它的legacy reservation。原boot admission
从完整source算出1928 virtual/1627 preserve/1906 semantic resident；原import格式为
55672words/109页，投影到父账后峰值2015。关闭transport父账的退款后，再经原Prepare/
Commit承诺六个独立16-page heap chunk，覆盖Package/Assembler各三个chunk的并存上界。
每个chunk实际取一个2MiB extent，总共六个；不能按96个4KiB页省略extent舍入。

两个候选floor向量都实际经过原journal.bind：每类512pages时共4extent，固定启动与floor
后余110，六个chunk后余104；每类4096pages时共32extent，分别余82/76。boot/arena原
lease身份全保持。这里只做ledger与quota操作，未Materialize、映射、scrub或执行真实
Frozen owner事务；transport观察使用§264已验证的投影边界，不冒充新的硬件终局证据。
两组floor仍为候选值，正式四类最小需求及control storage测量必须在同一v5输入中明确。

据此把原正式QEMU harness的RAM从256MiB调为512MiB，stage-only断言和签名要求保持。
当前212MiB legacy reservations包含formal路径不再加载的旧kernel/B/cache窗口；删除这些
旧布局要审清遗留消费者并独立完成C7，不能为本次准入直接释放未证明可复用的区间。
这是记录并拆分的既有架构债务，不另造物理池，也不更改parent额度的权威来源。

下一项继续将独立CatalogBinding、正式quota/floor和完整profile编入唯一manifest，统一
policy_digest为v5并撤掉外部construction hash，随后联合原opaque publisher、32MiB双槽/
96MiB raw、HS/SoS消费与实际Audit/guest/恢复。5.6、5.7、5.8和H3/H4整代出口继续开放。

最终packaging全量342项通过，7项原ignored保持。三个编译变异分别漏验第11根签名、
移除对象与独立profile摘要比较、逆序展开StartAfter；均由新增回归在运行时拒绝（exit101），
逐项恢复exact源码。首次测试helper的closure lifetime编译错误已改为普通函数并通过全量；
变异脚本的两次定位失败发生在写入前，没有作为有效变异计数。

473项源码manifest相对§266只有三个host packaging文件与QEMU RAM脚本变化；Native、
kernel、HS的源码/linker/machine输入未改，十五份复用ELF逐项重验SHA，沿用各自已通过
的原目标栈/边界证明。没有为host类型重命名重复交叉编译。本批七个变更文件（三份Rust、
一个shell、三份OpenSpec）、八项baseline备份；Cargo.lock未变。工作树status从302增至304，
仅新增raw_image.rs和QEMU harness两个dirty路径，其余原状态保持。OpenSpec strict、
architecture-debt、diff、手写hunk格式和QEMU shell语法检查通过。

最终源码恢复后重跑producer，51个输出文件与此前用于physical-probe的输入逐byte一致。
仅删除本批target/c4-generation-cutover-build的1110个文件、555050942 logical bytes；
清理后可用42193821696bytes（约39.30GiB）。完整unsigned bundle及最小复现脚本保留，
没有删除其它缓存或用户数据。


## 268. 唯一v5 manifest与十一根签名盘切换（2026-09-13）

先对用户更新及§263–267的接线做对抗复核，再把已确认的构建输入一次切到正式test generation。
`MachineGenerationManifest`直接持有必选CatalogBinding，唯一摘要域推进到
`SOS.boot-machine-policy.v5\0`；删除临时C4外部摘要算法。原字段、boot roster、完整provenance
组件、BootServiceSet digest之后，追加104-byte catalog编码。没有Option兼容分支，也不增加
kernel catalog owner或handoff ABI：HS与SoS沿原SourcePresented核对同一个machine digest。
通用manifest仍服务有界机制测试；QEMU十一根拓扑与runtime memory完整性由原generation门核对。

### 独立输入先固定，再生成工件

唯一machine epoch变为6；checked projection改为`machines/qemu-virt-m1-profile.rs`，原七根
文件退出当前编译来源。shared唯一digest、host两个CLI、HS BootMachinePolicy与formal SoS
同步切换。C4构建的HS接原WorkspaceMemoryJournal，默认未选C4仍拒绝带memory组件的profile。
profile CLI不调用包含旧projection的manifest反推构建输入；catalog、provenance epoch/完整
roster及memory policy先从唯一typed machine source固定，再生成十一份工件和profile。
manifest构造还比较独立memory policy与generated projection，防止漏重生成后悄悄忽略新额度。

ordinary catalog使用§265真实consumer/provider1闭包及两条action，共268bytes，放在checked
`qemu-virt-m1-catalog.bin`。store为32个0x69，ObjectId为
`205749600d059a77a58b06561fe29c1fc814ebdd9955298ceff7f42f30aa20fe`，commitment为
`832ddc08cd8ab2bb3e564eb09cbb0a4a58fbfeeabcdb18f04a4f7524249767a1`。
这些expected值先于Package/Assembler StartupData选择，不从待验证对象或磁盘观察中提取。
provenance epoch仍为1，完整roster包含ordinary fixture builder与原SYS测试builder，严格按
派生key ID排序。Package持有同一整表，最后的Assembler attestation也经过最终独立验签。

旧boot测试私钥在当前环境不可用，已按用户全权授权为epoch6另建外部测试签名输入：
`~/.local/share/scriptos/test-keys/qemu-virt-m1-epoch6-boot.der`，0600，目录0700。只将公钥与
opaque ID编入machine；证据记录其公钥、用途及外部路径，不记录私钥bytes。旧签名工件保留。
SYS provenance仍使用原公开测试fixture seed，临时DER在每个构建进程结束时删除。正式test
build的source/compiler记录仍是明确fixture契约，不冒充可追溯发布证明或生产密钥管理。

### 额度与物理成本分别核算

原正式Native producer和验证门一直使用每root 64KiB栈；§264–267资源探针统一用了256KiB
作为保守构建输入，不能把它误写成正式配置。本次十一根仍按64KiB生成，内核Thread/idle
实际512KiB、IPC预算496KiB、bootstrap64KiB、HS128KiB保持已证明的配置。

| 项目 | 本代精确值 |
|---|---:|
| root / StartAfter / object | 11 / 12 / 46 |
| workspace virtual / Preserve / resident ceiling | 4096 / 2048 / 2048页 |
| 每root三维ceiling | 各1024页 |
| machine / workspace / pager / reclaim reserve | 各512页 |
| 初始virtual / Preserve / resident | 1400 / 1099 / 1378页 |
| mappings / bulk windows / bulk pages | 68 / 10 / 11 |
| SOSMMI6 stream | 41416words，331328bytes，81页 |
| boot导入峰值 | 1459 / 2048页 |
| 六个16-page heap chunk并存的保守resident上界 | 1474 / 2048页 |

四类floor各选一个2MiB extent，是本test deployment保留的有限可靠容量，不是臆测的消费者
最低需求。子额度不预分配，原Preserve的resident/VM metadata预留仍早于HS承诺，未知状态
仍占账；不重新引入§265已撤回的全局ceiling限制。六个heap chunk必须按六个独立extent
记账；Package和Assembler不能因总计只有96个4KiB页就共算一个extent。

原FrameLedger与父journal保留全部启动租约后再次核算：512MiB有150个初始free extents，
queue/source/kernel/arena/handoff共36，四floor再占4，余110；六个heap承诺后余104。
256MiB仍在kernel resident ordinal7处失败。这份host ledger证据不冒充PTE、scrub或Native
执行；原QEMU入口另行证明本代实际启动claim成功。212MiB legacy reservations仍归C7审计删除。

### 原发布事务同时交付完整盘

两个boot slot各32MiB，A从LBA2048开始，B从67584开始，normal从133120（65MiB）开始；
整盘固定96MiB，normal区31MiB。实际kernel image26693632bytes，unsigned bundle28860352bytes，
加4096-byte slot prefix后仍余4689984bytes。外层Bundle parser的64MiB界限保持原义，不能
替代单槽几何检查。host public writer在格式化或读取boot key前拒绝非96MiB的image_bytes。

原bootstrap provisioner只拆出crate-private prepare步骤，仍返回同一个AtomicNewFile；
先完整验证catalog、包内容与所有proof，再用原raw formatter/mount创建私有normal暂存。
原raw publisher在bundle/geometry预检后准备该暂存，验boot key/签名，将受保护区和精确
normal suffix写入同一个最终AtomicNewFile，最后一次no-clobber publish。暂存自身从不publish，
Drop覆盖验证、key、复制和最终发布失败路径，不增加第二个持久owner或更新现存磁盘的入口。

对抗复核最初怀疑profile CLI漏验builder，但原common路径已有roster membership门；真实
CLI用表外测试key运行时拒绝，stdout为空，故撤回该误报。另一个超大image请求的担忧在本代
public writer以固定authoring尺寸闭合；原通用raw formatter潜在无界内存分配仍是独立host
工具债务，不混入本批改造。失败测试证明坏catalog/缺包/巨大尺寸/缺key不遗留暂存文件。

### 验证覆盖与仍开放的门

三项编译成功的生产变异分别删catalog hash、删manifest catalog equality、漏normal suffix
copy，均由对应回归在运行时失败；原源码逐项恢复。packaging完整343项通过、7项原ignored
保持。shared完整默认492/C4 497，最终C4 host group的shared354、services220、kernel1071
通过；实际签名盘再显式供给原kernel语义测试，避免把缺env时的空返回计作镜像验证。
原HS bounded harness默认/C4各63+98通过，覆盖完整BootStore；新增覆盖暴露了九处旧test
fixture把资源digest写死为[3;32]，修正测试输入为原canonical算法，生产资源检查未放宽。

十一根重新交叉构建与§264 ELF逐byte相同，checked source与实际CLI重生成140391bytes完全
一致。完整Native深度分别为PM11392、MM20544、Audit11296、Block12096、RNG12320、
RawStore65168、Entropy12144、Package43792、Identity51984、Credential56528、Assembler32096。
RawStore只余368bytes，维持原全调用图门，后续源码变化必须重新核查。formal脚本加入十一根
同一AWK全栈门与C4 host feature测试。root复核发现旧脚本还要求RawStore staging为空，
已改为scratch尾部精确256页；实际C4全形状门通过，旧C3零槽ELF明确拒绝。

最终HS/kernel重新交叉构建；原HS完整深度123136/131072，kernel完整bootstrap/边界门通过，
最坏D130路径423984，受496KiB预算约束。实际formal脚本的全部Native形状/栈与HS legacy
排除段已执行；host采用上述独立离线完整测试。本批未将未整段执行的混合默认/release/
whole-tree-rustfmt脚本报告为完整pass，dirty baseline的格式差异不通过全仓格式化消除。

同一96MiB signed raw为
`5e2871c6bbb2c53976c74de6f2f1bd8544b180a67948c543abd97fcc9ea1539e`；
kernel ELF为`098641ad736937ce95dd7101766e46bcc6cfec17aee854f16c90aa7adeccc845`，
HS ELF为`f66a5732245453f1bdc82823796cce0f759fa8e32f65f102e047b58ebc3bb5a8`。
原`verify-formal-c3-qemu.sh`用512MiB及原firmware、明确block/RNG bus在运行副本上pass：
认证source并安装private owner后进入formal kernel。副本含boot-control写入，SHA已记录后删除；
pristine signed raw未修改。这个stage-only入口断言不证明PM-first、十一Ready、CryptoReady、
服务端RecoverOpen、assembler消费catalog或无用户准备终局。5.6/5.7/5.8继续不勾选，下一项
以这些同源冻结工件做真实guest/Audit累计与恢复证据，不把本批入口成功当作整个C4出口。

证据目录：`target/review-2026-09-13/c4-v5-manifest/`，包含before、原命令、source/ELF/raw身份、
生成指标、有效变异、完整测试、物理反例与QEMU结果。磁盘收尾和独立普通存储回读结果见下。

独立readback-probe仅按manifest切片实际signed raw，用原mount/tree/object verifier回读：
normal 32505856bytes，session为离线Open；catalog完整binding与两份Package record当前
provenance通过。consumer/provider1 record分别2216/1592bytes。Package domain恰有两条
publication ref；catalog是object-only，不能误记第三条catalog ref。Identity/Credential/
Assembler domain ref均为零。读取前后pristine raw SHA相同；没有执行RecoverOpen或创建用户。

最终474项源码身份核验通过，相对§267的21项源码变化均在本批baseline中；26个改动文件
（含五份权威/OpenSpec文档及generated source替换），Cargo.lock未变。工作树status从
304增至310，变化只在本批路径，原无关状态保持。OpenSpec strict、architecture-debt、
diff、手写变更hunk格式与两个shell语法门通过。

压缩并逐byte回验25份objdump，仅删除本批`target/c4-v5-manifest-build`的5995个文件，
3166019760 logical bytes（约2.95GiB）；清理后可用41861623808bytes
（约38.99GiB）。原signed raw、ELF、最小复现输入和外部epoch6测试key保留，
没有清理其它缓存或用户数据。


## 269. Cold guest execution: an empty fault queue must not require a reply key

Date: 2026-09-14. This is a narrow C4 startup repair and a guest evidence checkpoint; tasks
5.6–5.8 remain open. The user delegated architectural decisions and subsequently requested
English for reasoning and output. The implementation changes only `crates/sos-kernel/src/fault.rs`.
Unrelated startup cost and the newly exposed DMA failure are separate follow-up work.

### Establish the actual execution boundary before diagnosing services

The 474 source identities and frozen §268 kernel/HS/signed-raw identities were rechecked before
execution. QEMU uses the same 512MiB deployment, firmware, block/RNG buses and frozen Native ELFs.
Each probe starts from a private raw copy. The debugger uses hardware breakpoints and does not
write guest memory or registers; ordinary guest boot-control writes remain enabled and recorded.

An initial interrupted sampling probe stopped in HS BLAKE3 and its observer then failed while
reading an invalid return-site address. A second probe counted all 1378 semantic page constructions
and reached `formal_restore_leaf` at 189.586s. A subsequent observer could read the kernel frame
but could not read the VU text page while stopped in VS. These are observer limitations, not
production terminal failures. The working observer verifies the complete executable PT_LOAD at
each Native program's first actual VU instruction. It binds the result to the saved frame and
address-space value, instead of identifying roots by overlapping layout windows or Ready digests.

Ready evidence requires the original request digest, entry into the original Ready handler, the
exact saved continuation advanced by four bytes, and the actual Success return words. Ordinary
responses must restore that same frame. The first-MM exception separately checks MM's saved
Success and the PM wait wake: `[0,0,1,4294967296]`, meaning spec 0, sequence 1 and COMMIT_ELIGIBLE,
without TERMINAL. PM really executes first. PM, MM and Audit each complete this Ready check.

### The original failure and the minimum repair

The original kernel's third trace records MM's actual FaultReceive control word `0x203ffffff10`
(operation `0xffffff10`, Receive mode), the canonical MM Endpoint, a 192-byte output request and
zero deadline. It returns `[7,0,0,0]` (OperationDenied). MM then takes an illegal-instruction trap,
and PM's saved wait receives TERMINAL before PM declares `ProviderDead / PermitTerminal`.
Block and RNG have started, while Entropy has not run. Their ordinary memory requests need MM.

The cause is the ordering in `FaultDispatchAuthority::preflight_next_fault_delivery`: an eager
`armed_key` check rejected even an empty queue. MM's existing fair receive loop probes the fault
queue before ordinary work, so it treated that result as a local invariant failure and executed
`unimp`. Entropy cannot install the key until the original driver/MM startup dependency succeeds.

Remove only the eager key check. A valid empty queue returns WouldBlock. A matching pending
candidate still passes through `fault_context`, which requires the key before creating a delivery
token or reply capability. Selector validation, exact route, Published state, D130, view checks,
queue ownership and commit ordering remain intact. MM continues treating OperationDenied as
fatal; no readiness fact, fallback service, key owner, public ABI, timeout or capacity is added.

Three new regressions cover the unarmed empty queue, malformed endpoint/pager selectors, and an
unarmed matching pending candidate that must remain queued and undelivered. The existing armed
capture/receive/commit test retains actual delivery coverage. Restoring the old check produced a
compiled mutant that failed the new empty-queue regression; the corrected source was restored.
All 1074 C4 kernel tests and 982 default kernel tests pass.

### Corrected artifact and the next observed boundary

The corrected kernel was cross-built with the original nightly/target/codegen contract and passed
the existing actual-ELF bootstrap, boundary and complete call-depth gates. Thread/idle remain
512KiB with a 496KiB token budget; the largest measured D130 path remains 423984 bytes. Frozen
Native and HS artifacts were reused because their production sources did not change. The existing
producer and external epoch6 test signer generated a fresh signed 96MiB raw image; the kernel's
signed-image semantic test also passed with that exact image supplied explicitly.

- Kernel ELF SHA256: `60606272eb19b725a7f4ffbf253779a57a0ca405f79b4c7e5b9033f132bc2ece`.
- Signed raw SHA256: `54a758f551fc0d927ddd0d1dca3f1c5fc9d83bcb5cfaecb0ba1e9b77a380e404`.
- HS and all eleven Native ELF identities remain those recorded in §268.

The corrected guest verifies PM/MM/Audit Ready again and observes six real MM FaultReceive
responses of `[10,0,0,0]` before Entropy Ready. MM keeps serving ordinary requests, with no repeat
of the illegal-instruction failure. The next terminal declaration is from Block: ReadyFailed,
OperationDenied. Recomputing the original shared failure digest identifies stage 5, DmaWindow,
which contains AcquirePinnedDmaWindow and follows the MMIO layout/map steps. The debugger stops
before dispatching that declaration. This does not prove its D90 cleanup or an Audit failure.
The precise DMA rejection gate remains to be traced; do not relax its authorization checks.

RawStore has not started, and the normal suffix is byte-identical before and after this run. The
new read-only probe authenticates the pristine normal namespace: Open, anchor generation 19,
session sequence 1, clean sequence 0, unclean count 0, last transaction RefCompareExchange.
The probe's offline mount action is distinct from the disk's session state. It can inspect a
RawStore-Ready snapshot and compare preparation Head/record identity across a reboot, but those
modes have not yet been exercised on a successful guest. Runtime RecoverOpen, eleven Ready,
CryptoReady, actual assembler consumption, preparation persistence and same-disk restart are
still unproven. In particular, Entropy Ready alone must never substitute for CryptoReady.

### Independent startup-cost debt and disk accounting

The unchanged HS semantic-page path hashes the entire 28860352-byte bundle for every page:
1378 calls account for 39769565056 bytes of full-bundle hashing, before separate plan/image checks.
The measured progression rules out the earlier apparent hang. A read-only authority review found
an existing verified, sealed source lease with immutable access and closed DMA/source write paths.
Any future reduction must consume that existing sealed materialization source, preserve its lease
binding and plan/image verification, and close at the original Bound→Frozen boundary. Do not add
a hash cache or a second source owner, and do not merely remove hashing behind the current raw
constructor. No performance implementation is included in this repair.

Evidence is under `target/review-2026-09-13/c4-guest-start/`: original and corrected observer
sources, commands, full ABI trace, artifact identities, mutation, host/ELF checks, failure digest
reconstruction and readback source. Failed runtime copies and large disassembly are compressed
and byte-verified; duplicate original run copies share one archive. The new pristine signed raw,
corrected ELF and a standalone readback executable remain available. The private build cache is
kept below 1GiB for the next bounded cut; no unrelated cache or external signing key is removed.
Final source/disk/strict-check records accompany the evidence manifest.


## 270. Preserve the sealed Block DMA plan through resident pin preparation

Date: 2026-09-14. This closes a missing link in the already approved §162 protected Block
bounce-buffer path. It is a scoped C4 repair, not a new Secret-DMA policy. Production changes
are confined to `device.rs` and `fault.rs`; `memory_control.rs` extends the existing regression.
The §269 evidence and its empty-FaultReceive fix remain intact.

### Identify the actual rejection before changing policy

The first probe reuses the exact §269 kernel and signed raw, with the same frozen HS and eleven
Native artifacts. Hardware breakpoints observe MM MemoryControl op5 entering profile lookup,
the generation device owner, pin authority and resident preparation. Block's same-frame return
is `[7,0,0,0]`. RNG's subsequent op5 succeeds with an 8192-byte window, and its D125 result proof
and ReplyCommit succeed. This rules out a missing C4 route, a general MM profile failure, and
a D125-only explanation for Block's rejection.

The branch-level probe fixes the original ELF identity and checks the instruction bytes at
relative address `0xa9908`. Block reaches that branch with expected and actual class both 1
(SystemSecret), resident slot 558/generation 1, then reaches the rejection return at `0xa9d0c`
with status 7. RNG's two pages, slots 589/590, pass with class 0 (Ordinary). The source predicate
is the old blanket SystemSecret rejection in `ResidentPageAuthority::prepare_dma_pin`. The
corresponding retry method contains the same obsolete predicate.

The initial broad trace also sampled parked waiter frames after their saved PC advanced, before
they were restored. Those cross-frame samples are explicitly excluded from response evidence.
The branch probe and corrected observer record ordinary replies only on actual same-frame
restoration; the separate MM Ready/PM wake proof keeps its original special handling. One early
branch-probe attempt checked VS instruction bytes while still in HS and failed its observer
assertion. The working probe performs that check at the actual VS branch. Neither observer issue
is treated as a guest failure. No probe writes guest memory or registers, and no deadline changes.

### Carry the existing authority instead of reconstructing it from scalar claims

§162 already binds the exact signed root/profile, canonical Block entry and protected mapping,
then constructs `MmDmaPinPlan` from the MM-sealed profile and live Device binding. That plan's
fields are private, it has no Native decoder, and its ordinary test constructor cannot make a
Secret plan. Discarding it into scalar object/class/share arguments at the resident boundary
left an older unconditional gate contradicting the approved producer and plan constructor.

Both resident prepare and retry now accept that same `MmDmaPinPlan`. Narrow crate-private
read-only accessors supply object, offset, length, workspace, scope, class and kind. The resident
authority derives expected share and exact page count, validates its own live claims against
the plan, then reserves the whole set. Only the blanket Secret predicate is removed. Exact
class, source, resident generation, object-page order, duplicate, mutation, D130, existing pin
and bulk-custody checks remain. The outer pin authority still checks the plan's HiveBase
workspace and complete replay record/page digest. No second owner, stored plan, new pin kind,
caller boolean, public ABI, budget or deadline is introduced.

The expanded MemoryControl regression continues the existing approved-Block fixture through
resident prepare, uncertain-return retry, abort, commit and exact unpin. It rejects a truncated
range, mixed class on the second page, reversed or duplicate pages, an Ordinary plan over Secret
pages, and a changed pin generation. A valid preparation following rejected whole-set attempts
proves no partial reservation remains. Committed pages reject another prepare or prepared retry;
unpin makes the same pages available again. Existing DMA replay, bulk custody, detached-page and
D130 tests retain coverage. These host fixtures do not replace actual signed-generation evidence.

Restoring both obsolete class predicates as a compiled mutant makes this regression fail with
OperationDenied. The corrected source is restored and all 474 source identities match the
recorded manifest. The final full suites pass: 1074 C4 and 982 default kernel tests. Cross-build,
actual ELF boundary/bootstrap/complete call-depth gates and the explicit signed-kernel semantic
test pass. The largest measured runtime path remains D130 at 423984 bytes under the existing
496KiB limit. Frozen HS and Native artifacts are reused because their sources did not change.

- Kernel ELF: 2432072 bytes, SHA256 `b51781f0f8ca13d60efe53eb38aff18efe35a0929a0d541c74011b682e7872c7`.
- Signed raw: 100663296 bytes, SHA256 `0eeb07f6657402ec6a6e44ea6f2c8b308cdf64a28fb8838d409b85c8ee0cec78`.

### Corrected guest checkpoint

Both real MM op5 returns now succeed with 8192-byte windows. The guest verifies PM-first and
PM/MM/Audit/Block/RNG Ready using complete executable text identities, original Ready-handler
entry and exact successful saved-frame returns. Block Ready at 233.847s and RNG Ready at
233.891s follow their original DMA acquisition, binding and device initialization paths. The
prior MM empty-queue repair remains effective, and no Native non-ecall fault is observed.

The next failure is separate: PM successfully StartCommits RawStore, then waits for Entropy's
permit (root index 6, raw handle 2533274807173126) and observes COMMIT_ELIGIBLE. Its Entropy
StartCommit returns `[8,0,0,0]` (DeadlineExceeded). PM then declares ProcessExit with status 8
and stage 7 (StartCommit) at 255.576s. The observer stops before dispatching that declaration.
Neither RawStore nor Entropy has reached its first observed VU instruction. Do not infer the
precise deadline gate, rollback completion, D90 or generation cleanup from this result. Trace
that StartCommit's authorization and timing path next; the unrelated HS hashing cost stays a
separate architectural debt item, and no timeout is enlarged in this repair.

The failed run's complete raw SHA256 is
`ecc21cef54f823e9ae1e744b877b96be2a3549fdc9cfa19880df069f469bd552`.
Its complete 31MiB normal suffix is byte-identical to the pristine signed input. The frozen
session-only offline verifier authenticates Open/session 1, clean 0, unclean 0, anchor generation
19 and last transaction RefCompareExchange. It performs no RecoverOpen action. Runtime
RecoverOpen, CryptoReady, eleven Ready, assembler preparation and same-disk reboot remain
unverified; tasks 5.6–5.8 stay unchecked.

Evidence is in `target/review-2026-09-14/c4-dma-window-guest/`. Three redundant legacy-run raw
copies match the already archived §269 failure bytes and were removed after full decompressed
SHA verification. The corrected failed run is separately gzip-archived and verified before
removing its uncompressed copy: 384MiB of logical raw copies removed in total. The pristine
signed input, corrected kernel and source/evidence manifests remain. The reused build cache is
about 902MiB and free disk remains about 38GiB. No new worktree or dependency download was used.


## 271. Avoid repeated whole-ledger work in the VM detach preflight

Date: 2026-09-14. This is a bounded response to the C4 StartCommit deadline observed in §270.
Production edits remain inside the VM whole-root detach walk and its private helper. The signed
launch window, PM request window, trusted clock, root topology, memory budgets and all Native/HS
sources remain unchanged. The necessity criterion is whether this work advances the blocked
C4 guest; broader boot-performance and admission redesigns remain separate debt.

### Identify the deadline and the expensive proof

The frozen §270 ELF and raw image reproduce launch-authority expiry. In the retained isolated
`cost-observations.json`, Block's request deadline is 2528877970, the trusted StartCommit snapshot
is 2527884710, and the launch-authority ceiling is 2464517370, all in clock epoch 1. The request
passes its early gate; the exact `recheck_authority_scope` branch at ELF offset 0x6e7d0 rejects
because the launch ceiling is older than that snapshot. Instruction bytes are checked at the
actual VS breakpoint. Different observation schedules expire at different later roots; this
trace does not assert that every run fails at Block or that §270's Entropy failure occurred at
an identical tick. No request deadline extension is justified by this evidence.

The retained cost trace bounds nested stages with hardware entry/return breakpoints. The VM
`count_and_hash_detachable_root_leaves` calls take roughly 7.7–9.0 seconds, including the full
failure-path rechecks. The forward resident proof is much smaller; reverse queries also have
measurable cost but are outside this change. These are observed debugger timings, not a timing
SLA. The guest clock and registers are never changed.

An early cost-run copy selected the old observer script and overwrote the first run's observation
JSON. `observer-correction.json` records that error; the first tool transcript is not treated as
a retained full observation file. The misconfigured run is separately named and excluded from
cost claims. The corrected isolated cost probe independently establishes the gate and timings.

### Keep the complete proof while removing repeated internal work

`count_and_hash_detachable_root_leaves` already verifies the exact supervisor branch before
walking the root. Its final reverse check visits the global sparse attachment ledger and calls
`table_membership_in_root` for every nonempty attachment. That private helper has exactly one
caller and repeated the complete external supervisor-arena hash on each visit, including pages
owned by other roots. There are no mutations or callbacks between the enclosing check and these
membership queries. The formal supervisor mappings install A bits in advance and D bits for
writable leaves; the backing remains kernel-owned.

The helper now relies on its caller's check within that same read-only operation. All bounds,
local tree shape, attachment validation, live/reserved/retiring states, owner, PTE and membership
checks remain. Commit independently reruns the complete count/hash and supervisor check before
retiring the first PTE. No cache, new proof type, authority, owner, ABI or persistent storage is
added. This does not remove revalidation from ordinary VM queries or the scheduler boundary.

The first isolated reduction lowers the observed VM walk to about 3.7–5.0 seconds, but still
reaches RawStore StartCommit after its launch deadline. That intermediate guest verifies the
same five Ready roots and leaves the normal namespace unchanged. Its ELF, signed raw, source
and observations are preserved separately; this is not presented as completed C4 startup.

The same operation also looked up the entire sparse attachment ledger for every empty slot in
all reachable L0 tables. The forward pass now validates each PTE encoding, skips the lookup when
it is not live, and keeps the exact lookup for every live PTE. Its mandatory reverse ledger pass
already rejects any reachable attachment lacking a live PTE, including hidden reservations,
retiring or device owners, and malformed records. Live PTEs retain missing/duplicate detection;
duplicates at dead PTEs fail the reverse check. The reverse pass continues validating global
record structure even when a record belongs to another root. No PTE or ledger update is moved
before the complete preflight. This removes redundant scans without adding a second index.

A new corruption regression changes the external supervisor branch before prepare and again
between successful prepare and commit. Prepare rejects, commit fail-stops, and PTEs, attachments
and translation-closure counts remain unchanged. After restoring the branch, normal detach
succeeds. A compiled mutant deleting the enclosing check makes that regression fail; corrected
source is restored and the focused regression passes again. A second compiled mutant removes
the reverse ledger pass; the existing hidden-reservation regression rejects it. Full suites pass: 1075 C4 and 983
baseline kernel tests. Real ELF boundary/bootstrap/call-depth checks and explicit signed-image
semantics pass. The kernel remains within the existing stack budget.

- Kernel ELF: 2432056 bytes, SHA256 `ab68c81eee75815bb16c2db313ab7e1f93147bae9d3f2a4f66a21c1a67fd99ff`.
- Signed raw: 100663296 bytes, SHA256 `7d59304796c504044c0eb613d76892f09e89839f72b916f756b32646b9186448`.
- HS and all eleven Native ELF identities remain those frozen in §268.

### Guest checkpoint and remaining work

With both reductions, observed complete VM detach walks are about 0.4–1.6 seconds across the
roots reached, compared with about 7.7–9.0 seconds in the isolated original probe. These runs
are diagnostic comparisons, not guaranteed performance bounds. The complete original
rollback admission and final commit checks still run.

The final guest verifies PM-first and seven Ready roots using complete executable text identity,
original Ready-handler entry and exact saved-frame Success returns: PM, MM, Audit, Block, RNG,
Entropy, then RawStore. RawStore and Entropy both execute their first VU instructions. Entropy
Ready occurs at 239.443s and RawStore Ready at 297.150s of observer wall time. No synchronous
Native exception is observed. The reported high-bit cause 9 events are external interrupts,
not illegal instructions or page faults.

The paused RawStore-Ready snapshot follows its guest Flush and has the same full raw SHA256 as
the final stopped image:
`6254cdf44f245203100d6bfdd23db985cd21ee98efca697ee58ec498a45f0f9a`.
Both authenticated session-only readbacks report RecoveredOpen, anchor generation 20, session
sequence 2, clean sequence 0, unclean recovery count 1, and last transaction RecoverOpen at
offset 1548288. The pristine input was Open/session 1/anchor 19, with RefCompareExchange last.
The offline verifier performs no recovery action. This establishes the first actual guest
RecoverOpen and persistence through guest Flush; it does not establish a same-disk restart.

After RawStore Ready, PM attempts Package StartCommit (root index 7, permit 2533274807173127).
Its request deadline is 2819802180, the trusted snapshot is 2818808350, and the launch-authority
ceiling is 2424478590, clock epoch 1. The deep authority branch rejects with DeadlineExceeded.
PM declares ProcessExit with status 8 and stage 7; the observer stops before dispatch. Package
has not entered VU. Do not infer D90 cleanup, generation teardown or ordinary user execution.

No CryptoReady-gated fault-key deposit was observed. Entropy Ready does not substitute for it.
Eleven Ready, CryptoReady, actual assembler catalog consumption/preparation and same-disk restart
remain open, and tasks 5.6–5.8 stay unchecked. The next bounded investigation is the real work
between early roots and Package eligibility, including RawStore startup and Entropy progression,
then the signed launch-window policy if evidence requires it. It must distinguish observer
wall time from guest clock ticks; no timeout is enlarged in this batch.

The eager full abortability proof, repeated paired VM queries, global sparse-lookup complexity
and the independent HS full-bundle-per-page hash remain separate architecture/performance debt.
This change does not remove the initial mapping coverage loop or move failure checks after
publication. A proposed reduction of those checks needs its own proof and measured necessity.

Evidence is in `target/review-2026-09-14/c4-start-deadline/`; the final source/ELF/signed-raw and
guest validation are in its `live-scan/` subdirectory. The first reduction and original control
remain distinguishable. Three duplicate original-kernel runtime raws share the verified §270
archive; the first reduction's signed and runtime raws are separately compressed. The final
RawStore-Ready and terminal copies share one verified `runtime-recovered-open.raw.gz`. This
removes 672MiB of logical raw copies across the batch, without claiming equivalent physical
space recovery. The final pristine 96MiB input, corrected ELF and the reused roughly 902MiB
build cache remain; disk is about 38GiB free. No new worktree or dependency download is used.


## 273. Package launch deadline is RawStore RecoverOpen, not remaining kernel preflight

Date: 2026-09-15. This records the investigation §271 deferred: the real work between early
roots and Package eligibility. No production code, timeout, epoch or authority changes in this
cut. Numbers are from the frozen §271 live-scan (`corrected-observations.json` and
`guest-checkpoint.json`). Observer wall time includes GDB; launch admission uses guest
BootMonotonic at 10 MHz. `full_abi_trace_limit` is 512, so later RawStore/block ecalls are not
in the event log; guest `now` still bounds the window.

The shared launch seal is `seal_root_launch_drafts` immediately before first StartCommit, not
HS kernel entry. HS semantic-page hashing (§272) therefore cannot recover this deadline. Inferred
seal = launch ceiling − 300,000,000 ticks = 2,124,478,590 (212.448 s).

| Event | Guest `now` (s) | Observer wall (s) | Delta from seal (guest s) |
|---|---|---|---|
| Launch seal (inferred) | 212.448 | ~213.7 | 0 |
| MM StartCommit | 214.499 | 218.200 | 2.051 |
| Audit StartCommit | 219.924 | 226.027 | 7.476 |
| Block StartCommit | 226.052 | 227.037 | 13.604 |
| RNG StartCommit | 227.001 | 227.975 | 14.553 |
| Entropy StartCommit | 228.264 | 237.555 | 15.816 |
| RawStore StartCommit | 237.502 | 238.976 | 25.054 |
| Entropy Ready | — | 239.443 | — |
| RawStore Ready / RecoverOpen | — | 297.150 | — |
| Package StartCommit rejected | 281.881 | 298.467 | 69.433 |

Seal → RawStore StartCommit already consumes 25.05 s of the 30 s window (PM/MM/Audit/Block/RNG
StartCommit plus unpublished-detach preflight). Entropy Ready is prompt after its first VU
instruction. RawStore Native RecoverOpen then occupies 44.38 s of guest time before Package
admission (`now` 237.502 → 281.881). Request deadlines still pass; only the signed launch
ceiling is older than the trusted snapshot.

This RecoverOpen is required C4 work, not a C3 formatter shortcut. Offline provisioning leaves
`last_transaction_offset != 0`, so first runtime takes the full transaction/tree/object/
relation/physical-generation path in `verify_mount` then `commit_boot_session`. C3's empty
first mount used `last_transaction_offset == 0` / `finish_formatter`. Allocation inventory
walks the allocation tree and segment headers (31 × 1 MiB segments), not a second full 31 MiB
data scan by itself; object-closure and the RecoverOpen write set still issue per-4KiB block
IPC. Remaining kernel VM walks after §271 are 0.4–1.6 s observer each and cannot fit a 44 s
RecoverOpen into the leftover 5 s.

§272 is independent HS boot cost, before the launch seal. The eager abortability proof, paired
VM queries, sparse-lookup complexity and initial mapping coverage loop remain separate debt;
they are not the Package rejection.

Launch-window policy is now blocking 5.7. Enlarging `SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS` changes
signed root profiles and requires a machine-policy epoch bump (6 → 7). Candidate finite windows,
still sampled once at the common seal, never refreshed by StartCommit:

- 90 s: covers the measured 69 s to Package plus ~20 s, likely tight for Identity/Credential/
  assembler.
- 120 s: same 4× step as C3's 10 s → 30 s; plausible for the remaining four control-plane roots
  if they stay far smaller than RecoverOpen.
- 180 s: margin for those four roots and slower D121 resource points; tighten after the first
  eleven-Ready measurement.

Do not implement a new timeout, epoch or I/O batching in this cut. 5.6–5.8 stay unchecked.

## 274. The seven non-provisioned Native roots reject provisioning at Entry (2026-09-15)

Date: 2026-09-15. Startup ABI v2 lets a boot image carry an optional typed BootRoot provisioning
region. Package and assembler consume it; Identity and Credential already demanded its explicit
absence at Native Entry. PM, MM, Audit, block, rng, raw-store and Entropy only compared
`entry_contract`, so an image that carried a region would have been accepted and would have run
its Clock/Ready/import path before anything noticed. The producer side (`c3_system_boot`'s
`require_absent_provisioning`) already refused such images, but a producer check is not an entry
gate: the mapping that reaches the root is what the root must judge.

Each of the seven entries now applies Identity/Credential's predicate verbatim — own
`EntryContract`, `argv_count == 0`, `StartupEnvironment::NoEnvironment`, and
`require_absent_provisioning()` — with `KernelStatus::AbiRevisionMismatch` at the existing
Entry/EntryContract failure path (`fail_before_ready`, `park_initialization_pending`, or the
bin's equivalent). No new stage, status, opcode or startup mapping was introduced, and the
region content is never parsed or interpreted: presence alone fails. Absent StartupData
(kind 0, argv 0, NoEnvironment) proceeds exactly as before.

Verification: PM's host Entry negative is the executable version of this decision. A leaked,
parseable StartupData v2 image with the PM EntryContract, argv 0, NoEnvironment and an
assembler-kind region (kind 2, offset 128, length 104 = `CATALOG_BINDING_BYTES`, zero payload)
queues only `boot_root_ready_failed(EntryContract, AbiRevisionMismatch)`; the mock rejects any
`clock_now` or `boot_root_ready` trap. The same shape covers argv 1 and a present EnvBlock.
All three fail against the previous predicate (they reach `clock_now`), and pass after it.
`cargo test -p scriptos-system-services --bin scriptos-pm -- --test-threads=1` = 7 passed
(also with `--features c4-memory-import`); block 1 passed, entropy 6 passed. All eleven
`scriptos-system-services` bins type-check for `targets/scriptos-rv64.json` with
`c4-memory-import`; the seven roots also type-check without it (package/assembler carry their
own pre-existing C4-only `compile_error!` guards). That check is real, not vacuous: a
deliberate bad variant in Audit's scriptos-gated Entry was caught as E0599 and then reverted.
The six target-only mains have no QEMU evidence in this cut, by design: this slice adds no
launch-window, epoch, profile, Ready-digest or signed-raw change. 5.1, 5.3 and the launch
window of 5.7 remain open; §273's timeout decision is untouched.

## 275. Native Package reads winner records before Ready (2026-09-15)

Date: 2026-09-15. This closes the no-allocative, no-signature part of review §217. Package
already proved that the catalog object matched the machine `CatalogBinding` and that every
forest node revision had an independently observed revision Ref, but a Ref only names a winner
record ID: nothing read that record, so a ServiceReady catalog could point at bytes that no
longer parse into this revision, or that carry a different provenance-trust policy. Package is
the service that decides current trust, so it cannot delegate that read to the assembler.

The Native Package Entry now runs, after `bind_published_catalog` and before
`boot_root_ready`:

- `VerifiedCatalog::publications()` exposes the bound `NodePublication` list in forest order
  (count = parsed forest node count); the receipt wire is unchanged.
- `package_raw::read_object_with` copies the winner object through the same one-page Ordinary
  owner window as the catalog. A catalog node carries the winner record ID but not its length,
  so the first `ReadObjectRange` reply's `total` is the complete object length: it must be
  nonzero, at most `package_record::MAX_BYTES` (156 000) and covered by the caller's scratch;
  later chunks are bounded by that discovered length. The complete copied bytes must then hash
  to the winner object ID under `RAW_STORE_OBJECT_ID_DIGEST_DOMAIN`, exactly as `read_catalog`
  does. `NotFound`, a short copy and a hash mismatch are all source failures: none is absence,
  and none yields an empty publication.
- `package_raw::verify_winner_records_with` parses each record with the shared
  `shared::package_record::PackageRecord` and requires `manifest.revision_digest()` to equal
  that node's revision and `policy_component()` to equal the independently reconstructed
  selector policy preimage: epoch `u64` LE, key count `u32` LE, reserved `u32` zero, then the
  typed selector's `trust_roster()`. `package_runtime::write_provenance_trust_preimage` builds
  that preimage from `PackageBootProvisioning` only; it is never derived from a record. The
  preimage lives in local storage, so no `alloc`, `boot-auth`/ed25519 or `GlobalAlloc` enters
  the image, and D122 is untouched.
- The bin reserves `(CATALOG_MAX_BYTES + RECORD_MAX_BYTES).div_ceil(PAGE)` = 5 allocator pages
  at `NativeHeap::new` instead of only the catalog's own pages, because the bound catalog and
  one maximum-size record scratch are live together. The record scratch is allocated after a
  successful bind, released with `NativeHeap::dealloc` after a successful check, and the
  catalog allocation is retained until D90. A record failure fails at the existing `Catalog`
  stage (ReadyFailed), so no Ready, no grant and no signed-raw change follows from this cut.

Verification (host, Tier 2; no QEMU, no signed raw rebuild):

- `cargo test -p scriptos-system-services --features c4-memory-import package -- --test-threads=1`
  = 61 passed, 0 failed (14 catalog, 21 raw, 9 recovery, 17 runtime).
- The preimage unit test builds a `Package` selector from real StartupData v2 and asserts the
  reconstructed component is byte-for-byte the hand-built 16 + 64*N buffer (epoch 7, count 1,
  reserved zero, key-ID/public-key rows), that it matches `trust_roster()`, that a 79-byte
  output is rejected and that an 80-byte output is exactly filled.
- Raw Fake scripts cover: a record bound to a real catalog bind and revision Ref (Ok, scratch
  untouched past the record); one flipped policy byte (`PolicySnapshot`); a well-formed record
  whose `revision_digest` is not the node revision (`Revision`); `NotFound`
  (`Provider(NotFound)`, explicitly not Ok and not `Unpublished`); a winner object whose bytes
  do not hash to the node's winner ID (`Identity`); `total == 0` and `total == MAX_BYTES + 1`
  (`Body`, scratch untouched); a copy larger than the request (the raw reply codec rejects it
  as `NonCanonicalReply`); a scratch one byte short of `MAX_BYTES` (`Input` before any trap);
  an unaligned owner window (`Body` before any trap); and a 5000-byte object spanning two
  window chunks with whole-object identity.
- Falsifiability: replacing the revision and policy comparisons with `let _ = …` made exactly
  `a_record_for_a_different_revision_is_refused` and
  `a_drifted_policy_snapshot_is_not_current_trust` fail (2 failed, 19 passed); the checks were
  then restored and the suite re-passed. The remaining scripts are live for the same reason:
  they assert exact error values, and the Fake panics on any unscripted or mismatched request.
- Arena: `package_arena_reserves_the_catalog_and_a_maximum_record_scratch` allocates the
  checked-in C4 machine catalog artifact (268 bytes, one small allocator page) plus a
  `MAX_BYTES` scratch in the 5-page arena, asserts two live blocks, releases the record
  (live blocks 2 → 1, requested bytes back to the catalog) and re-allocates the maximum record
  at the same address, which would be impossible without the deallocation.
- `rustup run nightly-2026-07-20 cargo check -Z json-target-spec
  -Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem --target
  targets/scriptos-rv64.json -p scriptos-system-services --features c4-memory-import --bin
  scriptos-package` passes, so the scriptos-gated Entry path (which host `--all-targets` does
  not compile) really type-checks with the new heap sizing, scratch and call.

Deferred and unverified in this cut:

- Attestation ed25519 verification, `native_profile`/ELF checks and object storage mappings
  (`package-native-core::check_native_record_current`) are not called: that core needs `alloc`
  plus `native_elf`, and D122 forbids treating `NativeHeap` as `GlobalAlloc`. Adding
  `boot-auth`/ed25519 to every Native bin is a size/stack risk deferred to a later 5.3 slice.
- `package_runtime::verify_winner_records` has no Fake-level test of its own (its handle
  resolution and preimage buffer are exercised by the RV64 check and the preimage unit test);
  the read/compare behavior is covered at the raw layer.
- Arena sizing is page-granular: the D122 allocator charges whole 64KiB pages per large
  allocation, so 5 pages cover the current machine catalog (1 page) plus a `MAX_BYTES` record
  (3 pages). A machine catalog above 131 072 bytes (2 pages) would need a 6th page (3 + 3) and
  would currently fail closed with `ResourceExhausted` before Ready. Trigger: any future
  catalog artifact above 131 072 bytes; the fix is the page-granular sum, not a larger
  unverified reservation.
- The 5-page reservation (80 + 2 4KiB pages) has no QEMU or machine-anonymous-range evidence in
  this cut; §256's measured evidence covered the 3-page (48 + 2) reservation. No launch
  window, machine epoch, Ready digest, grant or signed raw was changed.
- The new local preimage buffer (528 bytes) and the record-check frames were not measured
  against the Package 64KiB stack gate; this cut rebuilt no ELF and ran no stack-sizes check.
- 5.3 stays unchecked: current trust is still incomplete (attestations, profile/ELF and storage
  mappings remain), and no eleven-root generation ran.

## 276. Native Package stream-verifies winner record storage mappings (2026-09-15)

Date: 2026-09-15. This continues §275. After §275 Package read each winner record, parsed it and
matched its revision and policy snapshot, but it never looked at the record's own storage
mappings: a canonical record could still name index pages or fragments that are missing, short
or do not hash to the IDs the record claims, and Package would have reached Ready. A record
claim is metadata; only the stored bytes can support it.

The Native Package current-trust check now runs, after parse + revision + policy all pass and
still before `boot_root_ready`:

- For every manifest object in order,
  `shared::package_object_storage::ObjectVerifier::new(record.object_mapping(index),
  manifest.object(index).byte_length, manifest.object(index).hash)` is streamed to completion.
  The provenance blob is checked the same way with `record.provenance_mapping()` against its own
  `byte_length == attestation_count * 512` and `object_hash()` claims. No expected hash is taken
  from the live store, from the catalog, or from anywhere but the parsed manifest and the
  provenance mapping's own claim.
- The verifier's requests are satisfied only through Package's original one-page Ordinary owner
  window. Its index request is one 4096-byte page and its fragment requests are at most
  `MAX_READ_BYTES` (64KiB), so each request is assembled by a new local
  `fill_object_range_with` loop that issues 4KiB `ReadObjectRange` copies at
  `request.offset + consumed` into a caller-owned 64KiB scratch, requires every window reply's
  `total` to equal `request.object_bytes` and its `copied` to equal the requested 4KiB, and only
  then calls `accept_read`. No owner-page reference spans an invocation and no object is ever
  loaded whole into the heap; the scratch is reused across all objects and records.
  `ObjectVerifier` itself is unchanged.
- A missing index page or fragment (`NotFound`), a wrong length claim, a short copy (already
  non-canonical at the raw reply codec), a wrong fragment hash, an incomplete walk and a
  length/hash claim mismatch are all failures:
  `WinnerRecordError::Read(..)` for raw source/custody/protocol faults and a new explicit
  `WinnerRecordError::Storage(package_object_storage::Error)` arm so Identity/ReadLength/
  Incomplete stay distinguishable. None of them is Unpublished, absence or Success.
- `verify_winner_records_with` now takes `scratch: &mut [u8]` next to `destination`; a scratch
  below `MAX_READ_BYTES` is rejected as `Input` before the first record read or any trap. The
  bin reserves three independently rounded allocations
  (`CATALOG_MAX_BYTES.div_ceil(PAGE) + RECORD_MAX_BYTES.div_ceil(PAGE) +
  MAX_READ_BYTES.div_ceil(PAGE)` = 3 + 3 + 1 = 7 pages) instead of the previous byte-sum
  `(catalog + record).div_ceil(PAGE)` = 5, which undercounted the third allocation, and passes
  the whole slice to `NativeHeap::new`. After a successful check the mapping scratch is released
  first, then the record; the catalog allocation is retained until D90. A failure still fails at
  the existing `Catalog` stage (ReadyFailed), so no Ready, grant or signed-raw change follows.
- `bind_published_catalog` and the ordering (parse → revision → policy → mapping walk) are
  untouched, so the selector policy preimage stays independent of any record and the existing
  policy/revision/NotFound/object-ID tests keep their dummy mappings: they fail before the walk.

Verification (host, Tier 2; no QEMU, no signed raw rebuild):

- `cargo test -p scriptos-system-services --features c4-memory-import package -- --test-threads=1`
  = 68 passed, 0 failed (14 catalog, 28 raw, 9 recovery, 17 runtime), up from 61.
- The happy path now encodes a real winner record over the checked-in native-content corpus: the
  `consumer.manifest` fixture plus its `answer.contract`, `consumer.elf` and
  `consumer.entry-contract` objects, mapped through the packaging storage helper
  (`FRAGMENT_BYTES` chunks + `encode_index_page` + `package_manifest::object_hash`), with an
  opaque 512-byte provenance blob. The Fake asserts every raw request exactly, and the script is
  an independent 4KiB-window count (one `INDEX_BYTES` page per object and per provenance blob
  plus `ceil(bytes / 4KiB)` per fragment), so the test proves the production loop copies 4KiB at
  a time rather than one 64KiB trap. It also asserts the exact number of completed raw calls and
  that nothing wrote past the largest single request in the shared scratch.
- New raw tests: a missing first index page and a missing fragment are both
  `Read(Source(Provider(NotFound)))` with the record still parsed; a fragment whose stored bytes
  do not hash to their raw ID is `Storage(Identity)`; a record whose mapping disagrees with its
  manifest and a record whose provenance claim does not match its attestation count are refused
  by the shared parser with no mapping read at all; `check_mapping_with` rejects a length or hash
  claim mismatch as `Storage(Identity)` before any trap; a window reply that redefines the
  mapping's object length is `Read(Source(Body))`, while a short window copy is already
  `Protocol(NonCanonicalReply)` at the raw reply codec, so a partial window can never be
  stitched into an accepted fragment; a 327 717-byte two-fragment object
  (256KiB fragment, a full 64KiB request, then a 37-byte remainder) walks through the single
  owner page with all 82 window replies scripted at 4KiB and only the 37-byte tail left in the
  scratch. The existing policy-drift, revision, `NotFound`, winner-object-ID, destination-bound,
  owner-window and scratch-bound tests still pass with their dummy mappings, now asserting the
  mapping scratch stays untouched.
- Falsifiability: (1) the first implementation forgot to add the verifier request's
  `request.offset` to each window's `object_offset`, and exactly
  `mapping_windows_assemble_a_multi_fragment_object_through_one_owner_page` failed on a real
  Fake request mismatch (offset 65 536 expected, 0 sent) before the fix; (2) inserting
  `return Ok(())` after the policy compare makes exactly
  `winner_records_match_the_bound_revision_policy_and_own_storage_mappings`,
  `a_missing_index_page_or_fragment_is_a_source_failure_never_absence` and
  `stored_fragment_bytes_that_do_not_hash_to_their_raw_id_are_refused` fail (3 failed,
  64 passed), while the direct `check_mapping_with` test stays green; both mutations were then
  reverted and the suite re-passed.
- Arena: `package_arena_reserves_the_catalog_and_a_maximum_record_scratch` now asserts the
  7-page count, keeps the 268-byte machine catalog artifact plus a `MAX_BYTES` record plus a
  `MAX_READ_BYTES` mapping scratch live at once (three live blocks, requested bytes = the three
  lengths), releases the mapping scratch and then the record (live blocks 3 → 2 → 1, requested
  bytes back to the catalog) and re-allocates the maximum record at the same address. The Fake
  MM arena backing memory was enlarged from 3 to 7 pages because `allocate_zeroed_with` writes
  every requested allocation, so a 7-page reservation must be really backed.
- RV64: with `nightly-2026-07-20` on `PATH`,
  `cargo check -Z json-target-spec -Z build-std=core,alloc --target targets/scriptos-rv64.json
  -p scriptos-system-services --features c4-memory-import --bin scriptos-package` succeeded and
  built both `scriptos_system_services` (lib) and `scriptos-package` (bin); the only warnings are
  the pre-existing `fetch_update` deprecations in `mm_core.rs`. No ELF was rebuilt and no stack
  measurement was taken.

Deferred and unverified in this cut:

- Ed25519 attestation verification, `native_profile`/ELF checks remain separate: this cut never
  parses SOSPROV1 and never loads `package-native-core` (it would pull `native_elf`,
  `ProvenanceTrustPolicy` and `alloc`).
- The provenance length recheck inside `verify_winner_records_with` is defense in depth: the
  shared encoder and parser already require `byte_length == attestation_count * 512`, so no
  record can reach that branch today; the test proves the parser refuses the shape before any
  mapping read.
- `package_runtime::verify_winner_records` still has no Fake-level test of its own; its new
  scratch argument is exercised only by the RV64 build.
- The 7-page reservation and the 64KiB scratch have no QEMU or machine-anonymous-range evidence
  in this cut; §256's measured evidence covers the earlier 3-page reservation. Launch window,
  machine epoch, Ready digest, grants and signed raw are unchanged.
- The added mapping-walk frames and the 64KiB scratch were not measured against the Package
  64KiB stack gate; this cut rebuilt no ELF and ran no stack-sizes check.
- 5.3 stays unchecked: current trust is still incomplete (attestations and profile/ELF remain),
  and no eleven-root generation ran.

## 277. Native Package parses provenance slots during the storage-mapping walk (2026-09-15)

Date: 2026-09-15. This continues §276. After §276 every winner record's manifest objects and its
provenance blob were stream-verified against the record's own mappings, but the provenance blob
was only compared to the mapping's own `object_hash()` claim: a record could name a blob of the
right length whose stored bytes are all zeros or arbitrary garbage and still reach Ready. The
stored bytes were proved to be exactly what the record claimed, not that the claim was a
well-formed attestation for this node and this selector.

The Native Package current-trust check now, inside the same streaming walk and still before
`boot_root_ready`:

- Keeps `check_mapping_with` for the manifest objects and for the provenance mapping's byte
  identity: `ObjectVerifier::new(mapping, evidence_length, mapping.object_hash())` with
  `evidence_length == attestation_count * 512`, so the stored bytes must still hash to the
  record's own claim. `bind_published_catalog`, the revision compare (`node.revision`) and the
  policy snapshot compare (`policy_preimage`) all still run first and unchanged.
- Adds one window-observation hook to `check_mapping_with`: after `fill_object_range_with`
  returned a reply whose `total` matched the request's `object_bytes` and before
  `accept_read`, the caller sees `(request, scratch[..request.bytes])`. Ordinary objects pass a
  no-op, so their walk is byte-identical to §276; there is no second copy of the walk loop.
- Parses the provenance blob with a new private `AttestationWalk`. `BuildProvenanceView::parse`
  (already available without `boot-auth`) must accept every 512-byte slot, which by itself
  rejects wrong magic/version/algorithm, non-zero reserved fields, zero epoch, zero identity
  digests, zero key ID and an all-zero signature. The walk additionally requires strict
  full-512-byte lexical order (`previous >= slot` is `WinnerRecordError::AttestationOrder`, so
  duplicates and descending slots are refused), `payload.package_revision_digest ==
  node.revision` (`WinnerRecordError::Revision`, whose doc now covers both the record manifest
  and a payload revision) and `payload.trust_policy_epoch == u64::from_le_bytes(
  policy_preimage[0..8])` (`WinnerRecordError::Provenance(
  BuildProvenanceError::TrustPolicyEpochMismatch)`). The expected epoch is read once from the
  selector preimage after the existing non-empty guard, never from the record; the expected
  revision is the already-bound catalog node's, never the payload's.
- Distinguishes index pages from fragment windows by position, not by a byte pattern: the walk
  mirrors `ObjectVerifier`'s deterministic sequence (a page request is issued exactly when every
  fragment of the previous page was consumed, up to `IDS_PER_INDEX`; a fragment request is a
  whole number of 512-byte slots because `evidence_length`, `FRAGMENT_BYTES` and `MAX_READ_BYTES`
  are all multiples of 512). Index pages are therefore never parsed as SOSPROV1, and a
  non-multiple-of-512 fragment window is refused as `Record(Mapping)` instead of being split.
  After `finish()`, every declared slot must have been parsed (`is_complete`), otherwise the
  record is refused as `Record(Mapping)`.
- Keeps the heap unchanged: slots are parsed from the existing 64KiB caller-owned mapping
  scratch in place, so no provenance bytes are accumulated and no new allocation, page count
  (still the §276 independently rounded 7 pages), grant, launch window, machine epoch, Ready
  digest or signed raw is touched. `package_runtime.rs` and `bin/package.rs` are unchanged.

Verification (host, Tier 2; no QEMU, no signed raw rebuild):

- `cargo test -p scriptos-system-services --features c4-memory-import package -- --test-threads=1`
  = 73 passed, 0 failed (14 catalog, 33 raw, 9 recovery, 17 runtime), up from 68; the five new
  tests are the ones listed below.
- The happy path `winner_records_match_the_bound_revision_policy_and_own_storage_mappings` no
  longer maps an opaque zero blob. `native_record` now stores the checked-in real fixture
  `crates/packaging/tests/fixtures/native-provenance/consumer.provenance`, whose payload
  revision was asserted equal to the bound `consumer.manifest` revision digest and whose payload
  epoch is 1; the test's independent selector preimage is therefore built with epoch 1
  (`fixture_policy_preimage`, read through `BuildProvenanceView::parse`, fixture not mutated).
  The same test still asserts the exact 4KiB-window script, the exact completed raw-call count,
  and that the final scratch prefix equals the fixture rather than zeros. The dummy
  revision/policy/record tests keep their epoch-7 preimage and still fail before any mapping
  read, so they still prove the mapping scratch stays untouched.
- New raw tests, each with an honestly mapped blob so only the structural checks can refuse it:
  an all-zero provenance blob (which hashes to its own mapping) is
  `Provenance(BuildProvenanceError::InvalidMagic)`; a copy of the fixture with only
  `package_revision_digest` (offset 24) overwritten is `Revision`; a copy with only
  `trust_policy_epoch` (offset 16) overwritten to another non-zero epoch is
  `Provenance(TrustPolicyEpochMismatch)` while the selector keeps the fixture's epoch; two
  attestations where the second is the fixture with `build_environment_digest` (offset 280)
  bumped are accepted as `Ok` in order (and the 1024-byte scratch prefix equals the
  concatenation), while the reversed and the duplicated pair are both `AttestationOrder`; eight
  slots whose blob is exactly 4096 bytes, so their only fragment request carries
  `INDEX_BYTES`/`INDEX_BYTES` like a page request does, are still parsed as eight slots (`Ok`),
  which pins the positional page/fragment classification. Each negative asserts the script was
  fully consumed, so the refusal really happened on the last provenance window and not before
  the walk.
- Falsifiability, two measured mutations, both reverted: (1) replacing the per-slot
  parse/compare block in `AttestationWalk::accept` with a bare `parsed += 1` count made exactly
  the four structural negatives fail (29 passed, 4 failed) while the rewritten happy path and
  the wide-fragment test stayed green; (2) adding the sketched byte-pattern page test
  (`bytes == INDEX_BYTES && object_bytes == INDEX_BYTES` ⇒ skip) made exactly
  `a_provenance_fragment_as_wide_as_an_index_page_is_still_parsed` fail (32 passed, 1 failed),
  which is why the walk mirrors `ObjectVerifier`'s request position instead of that pattern.
  After reverting both, the package suite re-passed 73/0.
- RV64:
  `cargo check -Z json-target-spec -Z build-std=core,alloc --target targets/scriptos-rv64.json
  -p scriptos-system-services --features c4-memory-import --bin scriptos-package` succeeded and
  rebuilt both `scriptos_system_services` (lib) and `scriptos-package` (bin); the only warnings
  are the pre-existing `fetch_update` deprecations in `mm_core.rs` and the unused import in
  `mm_registry_anonymous.rs`. No ELF was rebuilt and no stack measurement was taken.

Deferred and unverified in this cut:

- Ed25519 attestation verification against the selector roster, `native_profile`/ELF checks and
  any `boot-auth`/`package-native-core`/`GlobalAlloc` integration remain separate: this cut only
  requires the parse-level non-zero signature, so a well-formed but wrongly signed or
  wrong-key-epoch blob still passes. The epoch and revision equality checks are not a signature
  proof.
- `Native Package` still has no evidence that a real eleven-root generation reaches Ready with
  this check; the 7-page arena, the 64KiB scratch and the new walk frames have no QEMU, stack or
  machine-anonymous-range measurement in this cut. `AttestationWalk` itself adds one 512-byte
  `last` slot plus a few counters to the `verify_winner_records_with` frame; that constant stack
  cost was not measured against the Package 64KiB stack gate because no ELF was rebuilt.
- 5.3 stays unchecked: current trust is still incomplete (attestations and profile/ELF remain),
  and no eleven-root generation ran.

## 278. Native Package requires each provenance key ID on the selector roster (2026-09-15)

Date: 2026-09-15. This continues §277. After §277 every provenance slot had to be a syntactically
valid SOSPROV1 attestation for the bound node revision and the selector epoch, but nothing tied
its `signing_key_id` to the machine selector's own trust input: a record could carry a
well-formed attestation naming any arbitrary key and still reach Ready. The selector's
provenance-trust preimage already carries the trusted roster, and that half of the independent
preimage was still unused.

The Native Package current-trust check now, still before `boot_root_ready`:

- Keeps every earlier step and its order: `bind_published_catalog`, the winner-record read and
  `PackageRecord::parse`, `manifest.revision_digest() == node.revision`,
  `policy_component() == policy_preimage`, the manifest and provenance mapping walks and the
  §277 per-slot parse/revision/epoch checks all run first and unchanged.
- Validates the preimage's own roster shape before any raw call: after the existing
  non-empty-preimage and scratch-length guards, `policy_preimage[..8]` is still the epoch,
  `policy_preimage[16..]` is the roster, and an absent header, an empty roster or a roster whose
  length is not a whole multiple of `shared::startup_abi::STARTUP_PROVENANCE_TRUST_KEY_BYTES`
  (64, imported rather than spelled) is refused as `WinnerRecordError::Read(Error::Input)`
  before any mapping walk.
- Adds roster membership to `AttestationWalk`, which now borrows that independent roster slice:
  for every parsed slot, `view.signing_key_id()` must equal `row[..32]` of some 64-byte row, or
  the record is `WinnerRecordError::Provenance(BuildProvenanceError::UnknownSigningKey)`. The
  check sits after the epoch compare and before the lexical-order compare (order is independent
  of keys), and `UnknownSigningKey` is unconditionally available, so no `boot-auth`, Ed25519,
  `package-native-core`, `GlobalAlloc` or feature change is involved.
- Compares raw roster row bytes only: the public-key half is never hashed, re-typed or
  reinterpreted, `provenance_signing_key_id` is not called, no parallel roster type is invented
  and no provenance blob is copied into a new heap allocation — slots are still parsed in place
  from the existing 64KiB caller-owned mapping scratch.
- Keeps the heap, launch window, machine epoch, Ready digest, grants and signed raw unchanged:
  `package_runtime.rs` and `bin/package.rs` already write the roster into the preimage they pass
  down, so they were not touched, and the independently rounded 7 pages stand.

Verification (host, Tier 2; no QEMU, no signed raw rebuild):

- `cargo test -p scriptos-system-services --features c4-memory-import package -- --test-threads=1`
  = 75 passed, 0 failed (14 catalog, 35 raw, 9 recovery, 17 runtime), up from 73; the two new
  tests are the ones below.
- `fixture_policy_preimage` (the independent selector preimage for tests whose record stores the
  real fixture) now carries the fixture's own `signing_key_id()` read through
  `BuildProvenanceView::parse(...).signing_key_id()` in roster row 0, keeping the existing
  non-zero dummy public key in `row[32..64]`; the fixture itself is not mutated and its epoch
  stays 1 (only the epoch field was ever overridden before this cut). The happy path
  `winner_records_match_the_bound_revision_policy_and_own_storage_mappings` now also asserts that
  the fixture key ID is present in that preimage, and the other fixture-blob tests (unparseable,
  wrong payload revision, wrong payload epoch, lexical order, wide fragment) keep a key ID that
  is on the roster, so their previous refusals still come from their own structural check.
- New negative
  `a_provenance_key_id_absent_from_the_selector_roster_is_refused`: a preimage with the fixture
  epoch but `[0x11; 32]` in roster row 0, encoded into the record's own policy snapshot so
  `PolicySnapshot` cannot be the refusal, with the real fixture blob mapped honestly. It is
  refused as `Provenance(UnknownSigningKey)` only after the whole record and blob were streamed
  (script fully consumed, scratch still holds the fixture), which proves the earlier parse,
  revision and epoch checks passed first.
- New positive `a_fixture_key_id_in_a_later_roster_row_is_still_trusted`: a two-row preimage
  (count 2) whose first row is the lexicographically smaller key ID `[0x01; 32]` and whose second
  row is the fixture key ID is still `Ok`, so membership scans every row instead of reading row 0
  only.
- The dummy-mapping negatives are untouched and still pass: policy drift (`drifted[48] ^= 1`),
  the record for another revision, the missing winner record, and the short
  destination/scratch/window cases all fail before any raw call with an untouched mapping
  scratch, and the epoch-mismatch blob test still fails with `TrustPolicyEpochMismatch` because
  it overwrites only the payload epoch bytes.
- Falsifiability, one measured mutation, reverted: making the new membership predicate
  unconditionally true (`if false && !self.roster…`) made exactly
  `a_provenance_key_id_absent_from_the_selector_roster_is_refused` fail (2 passed, 1 failed under
  the roster filter) while the happy path and the two-row positive stayed green. Restoring the
  predicate made the package suite pass 75/0 again.
- RV64:
  `cargo check -Z json-target-spec -Z build-std=core,alloc --target targets/scriptos-rv64.json
  -p scriptos-system-services --features c4-memory-import --bin scriptos-package` was re-run
  after touching both edited files, so the edited crate was really re-checked (it printed
  `Checking scriptos-system-services`); the only warnings are the pre-existing `fetch_update`
  deprecations in `mm_core.rs` and the unused import in `mm_registry_anonymous.rs`. No ELF was
  rebuilt and no stack measurement was taken.

Deferred and unverified in this cut:

- Ed25519 verification is still absent, so a roster key ID with a bogus signature, or a genuine
  signature produced by a key that is on the roster but was never meant for this build, still
  passes; key IDs are compared as bytes and no key material is derived, hashed or interpreted.
  `native_profile`/ELF checks, `boot-auth`, `package-native-core` and `GlobalAlloc` remain
  separate.
- No real selector-produced preimage, eleven-root generation or QEMU run exercises this check:
  the roster shape guard and membership scan are only covered by host scripts, and the added
  constant stack cost (one borrowed slice) was not measured against the Package 64KiB stack gate
  because no ELF was rebuilt.
- 5.3 stays unchecked: current trust is still incomplete (attestations and profile/ELF remain),
  and no eleven-root generation ran.

## 279. The eleven-root launch ceiling becomes a signed 120-second window at machine epoch 7 (2026-09-15)

Date: 2026-09-15. This resolves the §273 blocker. §273's frozen live-scan showed the common launch
seal at ~212.448s guest, RawStore StartCommit at 25.05s into the signed 30s window, and the later
RecoverOpen leg costing another 44.38s, so Package reached its StartCommit at 281.881s against a
242.448s ceiling. The adjudicated value is **120 seconds**, the recommended 4x step from C3's 10s
to 30s; 180s stays authorized only as a later fallback if 120s still misses eleven Ready. This cut
does not pre-widen to 180s.

Signed-input changes, both in `machines/qemu-virt-m1-c3.rs`:

- `MACHINE_POLICY_EPOCH` 6 -> 7. `launch_timeout_ticks` is one field of the signed BootRoot profile
  and of the machine-policy digest, so the window cannot move without the epoch move.
- `SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS` = `120 * BOOT_MONOTONIC_TICKS_PER_SECOND`, i.e. 1_200_000_000
  ticks at the unchanged 10_000_000 Hz QEMU `virt` BootMonotonic rate, and the thirty-second comment
  is now the 120-second comment (same 4x step, still independent of MM's per-invocation budget).

The window is still sampled **once**, at `seal_root_launch_drafts` before the first StartCommit;
StartCommit does not refresh it, no per-root refresh was invented, and no new timeout mechanism,
batching or heap/allocator change is part of this cut. C4's first runtime still has to run the real
`last_transaction_offset != 0` verify/commit, so RecoverOpen remains required work rather than a
cost that the wider window hides.

`machines/qemu-virt-m1-profile.rs` is generated output and was **not** hand-patched. It was
regenerated by the same official CLI `crates/boot/verify-formal-abi.sh` uses
(`cargo run -p packaging --release --bin build-c3-profile-source`, with that script's exact eleven
ELF inputs, contracts, linker scripts and canonical digests) and the generated file was installed
verbatim: 140402 bytes, eleven `launch_timeout_ticks: 1200000000`, no remaining `300000000`.

Artifact identities for this cut:

- Kernel ELF `target/scriptos-rv64/release/sos-kernel-formal-c3`: 2432056 bytes, SHA256
  `c52e75f49be12510d92c4fbc71f4e515212401b97418f4534dece5a91dea7af7`.
- Signed raw `target/c4-epoch7-120s/formal-c3.raw`: 100663296 bytes (96 MiB), SHA256
  `3dc4260cc77938dbe65c6fb91921b0783686bcc26a7288634a1fa2964770a142`. It was produced by the
  official `build-c3-raw-image` CLI, reusing the existing external test signing key
  (`qemu-virt-m1-epoch6-boot.der`, historical filename); no new key was minted and `TEST_PUBLIC_KEY`
  and `TEST_KEY_ID` were not touched.

Gates actually run and their results:

- Official host tier-2 (`shared`, `security`, `layout-core`, `entropy-core`, `packaging`,
  `runtime-native`, `scriptos-system-services`, `sos-kernel`, `--lib --release`, plus the
  c4-memory-import/formal-c3 feature pass): 3370 passed, 0 failed, 7 ignored.
- Targeted: `c3_system_boot` 19 passed / 2 ignored (the profile/constant launch-timeout equality is
  in this set) and the machine-policy filter 6 passed.
- Kernel fixture `boot_generation::tests::formal_signed_raw_image_passes_kernel_root_semantics`
  against the new raw: 1 passed.
- Stage-only QEMU (`SCRIPTOS_C3_QEMU_TIMEOUT_SECONDS=120`) passes the existing anchor
  `formal raw-slot authenticated source + private owner installed`. That harness attaches the image
  as a writable virtio block device, so the guest mutates the file it runs on: the same path hashes
  to `e1d3f5e581cdd0ccc6c7d788b450ff9902e68827fd98c5729244ca8f3b9092f7` afterwards. The signed-image
  identity is the build output, re-verified by rebuilding and reproducing
  `3dc4260cc77938dbe65c6fb91921b0783686bcc26a7288634a1fa2964770a142` byte for byte; the post-guest
  image is retained separately as `target/c4-epoch7-120s/formal-c3.after-stage-only-qemu.raw`, and
  the pristine image is restored at `target/c4-epoch7-120s/formal-c3.raw` for the 5.7 guest cut.

Two limits that this cut does not fix and does not claim away:

- The full `crates/boot/verify-formal-abi.sh` run aborts **before** profile generation, at its own
  legacy step `cargo build -p sos-kernel --release --target riscv64gc-unknown-none-elf`, with
  `error[E0061]`: `memory_control.rs:1335` `dispatch_device_layout` now takes eight arguments
  (a `FaultDispatchAuthority`, already passed by `production_runtime.rs:3862`) while
  `proc.rs:926` still passes seven. That break is pre-existing dirty-baseline state, unrelated to
  the timeout/epoch surface, and `proc.rs` was deliberately left untouched. The profile and raw
  above were therefore produced by the same official CLIs with the script's own arguments rather
  than by the script's end-to-end run, and `rustfmt --check machines/qemu-virt-m1-c3.rs` still
  reports its three pre-existing hunks (byte-identical with this cut's constant change reverted;
  nothing was mass-formatted).
- The installed profile had been stale relative to the tree: the eleven `crates/system-services`
  root bins were rewritten on 2026-09-15 13:16 while the checked profile source dated from
  2026-09-13 22:48. Installing the fresh official output therefore also moved the eleven
  ELF-derived fields (`root_image_plan_digest`, `execution_context_digest`,
  `root_image_bytes_digest`, `package_revision_digest`). The new signed image embeds today's root
  bytes and is **not** the same signed input §271/§273 analyzed. Fields that must not move did not:
  ready digests, grant revisions, handle plans, memory policy, provenance epoch 1 and the roster
  are unchanged.

Deferred and unverified in this cut:

- 5.7 stays **unchecked**. Stage-only QEMU passing is not eleven Ready, CryptoReady, a runtime
  RecoverOpen, assembler catalog consumption or a same-disk restart; the PM-first eleven-root guest
  is the next cut, on top of this signed image.
- The Package 7-page heap was not resized (peak 2015/2048; two more mapping pages stay under 2048
  unless a gate fails); only the fact is recorded.
- `boot-auth` and the ELF/`native_profile` current-trust checks remain deferred, and
  `PROVENANCE_TRUST_POLICY_EPOCH` stays 1 with an unchanged roster.

## 280. The epoch-7/120s signed guest observed read-only: six Ready, no deadline rejection (2026-09-15)

Date: 2026-09-15. This is the §279 follow-up observation cut, not a fix. Nothing in production
changed: no kernel, service, window, epoch, profile or signed-raw byte was touched, `boot-auth`
and the ELF/`native_profile` current-trust checks stay deferred, and 5.8/5.9 are untouched. The
observer is a read-only hardware-breakpoint GDB script
(`target/review-2026-09-15/c4-epoch7-120s-guest/`) run against a **private copy** of the signed
raw; it stops the guest at eleven exact Native text identities, the Ready handler, the restore
leaf, the trap entry, the StartCommit cost stages and the launch-authority gate. It sets only
hardware breakpoints and records `debugger_wrote_guest_memory_or_registers = false`.

### Bind the observation to today's artifacts, not to §268's generation evidence

All five signed inputs were re-hashed before QEMU started and asserted equal to the expected
digests: raw 100663296 bytes `3dc4260c…`, kernel 2432056 bytes `c52e75f4…`, HS 813120 bytes
`29a1094e…`, firmware 249856 bytes `e176b0bb…`, `machines/qemu-virt-m1-profile.rs` 140402 bytes
`4bc62fff…`; the eleven `target/scriptos-rv64/release/scriptos-*` ELFs and their text SHA256 are
recorded in `artifact-identities.json`. Ready contracts were read from the **live** profile's
`static ROOTS` array (root_role_id 1..11) in pm→assembler order and cross-bound by the same
array's eleven `entry_contract` byte strings, so root order is not assumed; §268's
`generation-evidence.json` was not reused. Roots are identified by their exact 128-byte text
prefix plus a full-text SHA256, never by overlapping layout windows, and the eleven text digests
are distinct.

The kernel was rebuilt for §279, so the deadline gate was located again rather than copied:
`23recheck_authority_scopeB8_` is at `0x6e776` in the current kernel, the breakpoint is at
`+0x5a = 0x6e7d0`, and the four instruction bytes there were read live as `6376e500` — the same
`bgeu a0,a4` compare (scope deadline vs `now`) the §271 observer asserted. It matches, so the
gate **is** instrumented; the "could not locate it" fallback was not taken. The rejection path
sits at gate `+4` (`li a0, 8; ret`), and `KernelStatus::DeadlineExceeded == 8` in
`crates/shared/src/kernel_abi.rs`.

### What the guest actually did

- First VU is PM, by exact text identity, and `ready_order` is `pm, mm, audit, block, rng,
  entropy` — **six** roots. Each entry requires the exact text identity, a Ready request whose
  contract digest matches the live profile byte for byte, the Ready handler actually taken, and a
  same-frame saved-frame response of `[0,0,0,0]`.
- `raw-store` **did** enter a VU (text 398030 bytes, identity verified) and completed roughly sixty
  ecalls, but never issued a BootRootReady request, so it is not Ready.
- CryptoReady was **not** observed: no `a7 == 2 && a0 == 5` key-deposit request and no Success.
  The pre-key state is consistent with §269: an empty FaultReceive returns WouldBlock
  (`empty_fault_receive_would_block_before_entropy_ready = true`).
- The 120s window was **not** the binding constraint this time. Machine epoch is 7; the sealed
  `ceiling` is 1535681370 ticks (153.568s at the unchanged 10 MHz rate) and the six instrumented
  launch gates read `now` rising to 594453990 (59.445s), leaving **94.123s** at the last sample.
  `LaunchAuthority deadline rejected` was never observed. The window was not widened to 180s.
- The guest ended on entropy's own declaration at 98.331s of observer time: `ProcessExitDeclare`
  with args `[2,8,8,0,0,0,0,2]`, i.e. status `DeadlineExceeded` (8) at stage
  `EntropyFailureStage::Wait` (8, per `crates/system-services/src/bin/entropy.rs`). It follows two
  entropy Wait responses of `[8,0,0,0]` at 63.842s and 80.691s on an op-4 wait against the same
  handle.

### The persisted disk says RecoverOpen did not commit

Offline readback of the post-run copy shows the C4 normal namespace (lba 133120) **byte-identical
to the pristine image**: still `Open`, session sequence 1, clean 0, unclean recovery 0, anchor
generation 19, `last_transaction` offset 1540096 `RefCompareExchange` — the same values the
pristine raw itself reports. So the first-runtime RecoverOpen did not persist, and unlike §271
(session 2, unclean 1, anchor 20) there is no persisted session-advance evidence in this run.
Exactly one 4 KiB page differs across the whole 96 MiB image (offset `0x2000`, 138 bytes,
containing the magic `SOSCMT1!`), which is why the run copy hashes to `e1d3f5e5…` — the identical
value §279 recorded after its stage-only QEMU run. That write is therefore a reproducible
boot-time commit record, **not** RecoverOpen evidence, and it must not be cited as such.

The full offline readback panics at `src/main.rs:302: assembler preparation head ref`, so no
assembler-domain preparation Head exists on the image. Package, Identity, Credential and
assembler never entered a VU at all, so the Package catalog consumption and the
empty-Identity/Credential "unique normal preparation input" criteria cannot be evidenced from
this run.

The pristine signed raw still hashes to
`3dc4260cc77938dbe65c6fb91921b0783686bcc26a7288634a1fa2964770a142` after the cut.

### One limit that is not claimed away

QEMU's guest monotonic clock advances with the host wall clock, and this observer paused the guest
about eleven thousand times (4909 restores, 4909 traps, 1333 recorded events) so that every stop
is charged to the guest's own deadlines. The entropy Wait that returned `DeadlineExceeded` carried
a short guest-side deadline. This run therefore cannot, by itself, separate genuine guest deadline
pressure from observer-induced inflation, and no conclusion about the underlying entropy deadline
is drawn from it. It is also not a reason to change a kernel or service deadline or to widen the
window this cut.

Deferred and unverified:

- 5.7 stays **unchecked**: six of eleven Ready, no CryptoReady, no persisted RecoverOpen, no
  Package catalog consumption, no assembler preparation input, no Identity/Credential empty-store
  read. Ordinary user execution is not claimed.
- 180s remains authorized but unused; a same-disk restart remains outstanding; the RecoverOpen
  decode on a good run still needs the offline probe's full path.
- Per §279, if Package dies on current-trust (signatures / ELF) that is 5.3 remainder work, not a
  reason to build boot-auth in an observation cut.

## 281. The light epoch-7/120s observer: seven Ready, RecoverOpen on disk, PM's permit terminal (2026-09-15)

Date: 2026-09-15. This is the §280 follow-up observation cut, not a fix. Nothing in production
changed: no kernel, service, window, epoch, profile or signed-raw byte was touched, `boot-auth` and
the ELF/`native_profile` current-trust checks stay deferred, and 5.8/5.9 are untouched. The
already-run 180s no-GDB control was **not** re-run; its facts are used as prior evidence only.
Evidence is `target/review-2026-09-15/c4-epoch7-120s-light/`, and the pristine signed raw is still
`3dc4260c…` after the run.

### The observer is light on purpose

§280 broke on `formal_trap_entry` and `formal_restore_leaf` and paid 4909 trap stops plus 4909
restore stops, which inflated the guest's own short deadlines and is the reason entropy declared
`ProcessExitDeclare(DeadlineExceeded, EntropyFailureStage::Wait)` there. This cut arms only HS
`_enter_formal_boot_kernel` (once, then removed), `formal_handle_boot_root_ready` (`0xe4776`), the
launch-authority deadline gate `0x6e7d0` and its `+4` rejection path, `formal_handle_process_exit`
(`0xe2490`), `formal_handle_ordinary_process_exit` (`0xee9ba`), `install_boot_fault_reply_key`
(`0xbf47a`) and the fatal symbols already carried in the symbol file: **24 guest stops in total**,
hardware breakpoints only, `debugger_wrote_guest_memory_or_registers = false`, `trap_count = 0`,
`restore_count = 0`, and GDB exits cleanly.

The invariant is checked rather than intended. `observe-light.py` asserts at arm time that the armed
offset set is disjoint from both forbidden offsets and from every StartCommit cost stage, and it
records `trap_breakpoint_installed = false` / `restore_breakpoint_installed = false`. Before QEMU
starts, `selfcheck-light.py` re-locates all six breakpoint symbols and all five fatal symbols in the
**current** kernel with `llvm-nm`, asserts that no armed offset lies inside `[0x25c, 0x3ce)`
(`formal_trap_entry`) or `[0x460, 0x53c)` (`formal_restore_leaf`), cross-binds the eleven Ready
digests and entry contracts to the live `machines/qemu-virt-m1-profile.rs`, checks that each root ELF
really carries the recorded `text_bytes` at a page-aligned executable LOAD vaddr, and drives the
shared `identity_walk.resolve` over the real text bytes of all eleven roots: 41 checks, all passing.

### Ready identity is verified in the user's address space, at the return PC

Walking the trapped `sepc` down from the Ready handler alone cannot work on this image: the kernel
runs at its own virtual base `0x4b685000`, its trap frame is readable there while the user text is
not, and the user's `satp` is not in effect in the handler's context. The two stop contexts are
therefore mutually exclusive, and the identity is bound from both sides instead:

- at the Ready handler the saved trap frame yields the request — `a0 = 3`, `a7 = 2`, `a5 = a6 = 0`,
  and a 32-byte digest in `a1..a4` that names the claiming root directly through the profile;
- at a one-shot hardware breakpoint on the Ready ecall return PC (`sepc + 4`) the trap has already
  restored the user's own `satp`, so the walk resolves the exact 128-byte prefix plus full-text
  SHA256 identity, and `$a0..$a3` are the reply words the trap return wrote into the user registers.

That is at most one extra stop per Ready — seven in this run — instead of 4909 restores. The walk
must align down to the page containing `sepc` first: an ecall `sepc` normally has a nonzero page
offset, so stepping straight down from it could never reach the page-aligned text start. Two earlier
observer starts are preserved in `attempt1/` and `attempt2/`; `attempt2` also showed that GDB on this
host aborts (`Abort trap: 6`) when a breakpoint is deleted from inside its own `stop` callback, so the
one-shot point is disabled rather than deleted.

### Observed: seven Ready, then PM's permit terminal

`ready_order` = `pm, mm, audit, block, rng, entropy, raw-store` — **seven** roots, one more than
§280, each with an exact text identity, its profile `ready_digest`, a hit Ready handler and a saved
`[0,0,0,0]` reply, and each with a `satp` whose ASID is `0xb827 + root_role_id` (`…b828` for pm
through `…b82e` for entropy, with `…b82d` for raw-store, role 6).
PM is first, as asserted. `raw-store` is new here: it reaches Ready at 88.440s, so the runtime
RecoverOpen happens inside the window.

The launch window is not the constraint. The gate bytes were read live as `6376e500` (the same
`bgeu a0,a4` compare §271 and §280 assert), the declared window is still 120s at machine epoch 7, and
all eight gate samples hold `now` far below the `ceiling` of 150.935s — the last sample is `now` =
89.308s with 61.627s of window left. There is no `LaunchAuthority deadline rejected` anywhere in the
run, and the window was not widened to 180s.

The run stops on PM itself: at 90.507s `formal_handle_process_exit` is entered with declaration args
`[2, 16, 6, 0, 0, 0, 0, 2]` — `ProcessExitDeclare` with status `KernelStatus::ProviderDead` (16) and
stage `PmBootstrapFailureStage::PermitTerminal` (6) — from PM's own frame, whose `sepc` `0xa75db042`
lies inside the `pm` text identity verified earlier in the same run. It comes after entropy (48.868s)
and raw-store (88.440s) became Ready: PM was waiting on a permit for the remaining four roots, judged
the peer dead, and declared its terminal exit. That is a different terminal from §280's entropy
`DeadlineExceeded` / `EntropyFailureStage::Wait`, and it happens with 24 stops instead of 9818, so the
genuine end state of this image is PM's permit terminal rather than debugger tax.

### CryptoReady is still not observed

`install_boot_fault_reply_key` is never taken in this run. Entropy becomes Ready at 48.868s, but the
boot fault-key install step does not happen before PM's terminal, so CryptoReady remains unverified
exactly as in §280 — now with the debugger-tax explanation removed rather than assumed.

### Disk: the runtime RecoverOpen is on the wire, and it equals the control

The run copy ends at `8dfde2df…`, **byte-identical** to the already-run no-GDB control, with exactly
the four dirty 4KiB pages that control recorded: offset `8192` (138 bytes, the boot commit record
carrying `SOSCMT1`), `normal_start + 4096` (anchor B, 141 bytes), `normal_start + 1544192` (1126
bytes) and `normal_start + 1548288` (469 bytes). Anchor A is still `Open` / generation 19 / session 1
/ clean 0 / unclean 0 / last transaction 1540096. Anchor B is `RecoveredOpen` / generation 20 /
session 2 / unclean 1 / last transaction 1548288, and is the live anchor. The snapshot taken the
moment `raw-store` reported Ready (88.518s) already carries that hash, so the RecoverOpen transaction
was durable as soon as raw-store became Ready and nothing changed the disk afterwards — which is also
why the control's extra 90 seconds produced the same image.

Deferred and unverified:

- 5.7 stays **unchecked**: seven of eleven Ready, no CryptoReady, and `package`, `identity`,
  `credential` and `assembler` never reached Ready, so there is still no empty Identity/Credential
  store read, no unique normal preparation input, and no evidence that the assembler consumed the
  Package catalog. Ordinary user execution is not claimed.
- 180s remains authorized but unused; a same-disk restart remains outstanding.
- Per §279, if Package dies on current-trust (signatures / ELF) that is 5.3 remainder work, not a
  reason to build boot-auth in an observation cut.

## 282. Package and Identity ReadyFail at the MM window, before PM ever sees a terminal permit (2026-09-15)

Date: 2026-09-15. The §281 follow-up, not a fix. No kernel, service, window, epoch, profile or
signed-raw byte changed; `boot-auth` and the ELF/`native_profile` current-trust checks stay deferred;
5.8/5.9 are untouched; the 180s no-GDB control was **not** re-run. Evidence is
`target/review-2026-09-15/c4-epoch7-120s-ready-failed/`, and the pristine signed raw is still
`3dc4260c…` after the run. 5.7 stays unchecked.

### Why this cut exists

§281 ended on PM's own terminal: `ProcessExitDeclare` with `ProviderDead` and
`PmBootstrapFailureStage::PermitTerminal`. That said PM judged a peer dead, but never said what the
dead peer did. Package's `fail(stage, status, ready = false)` path is `BootRootReadyFailed`, not
`ProcessExitDeclare`, and the stage it reports is carried **nowhere except the 32-byte failure
digest** — there is no register holding it. So the observation had to be extended to the handlers
that receive that call, and the digest had to be decoded rather than read.

### The wire, read from the sources rather than guessed

`TrapCall::current_execution` (`crates/runtime-native/src/trap.rs`) and `decode_current_execution`
(`crates/shared/src/kernel_abi.rs`) settle the packing:

    a0 = 4                        BootRootReadyFailed
    a1 = status | mm_stage << 32  TrapCall::boot_root_ready_failed always passes mm_stage: None
    a2..a5 = failure_digest       32 bytes, four little-endian words
    a6 = 0
    a7 = 2                        KernelCall::CurrentExecution

Both observed requests have `a1.high32 = 0`, consistent with `mm_stage: None`; only
`boot_mm_initialization_failed` sets the high half, and that is the SYSTEM MM route, which did not
fire. `status` therefore comes straight out of `a1` and the stage has to come out of the digest.

Every service builds that digest identically — `blake3(domain || stage_le_u32 || status_le_u32)`,
e.g. `crates/system-services/src/bin/package.rs` with `"ScriptOS Package Failure v1\0"`. Because the
status is the same `status as u32` that lands in `a1`, the observed `a1` pins half the preimage and
the search is over roots and stages alone: an exact match, not a heuristic.

### Decoding it required a BLAKE3 the observer could actually run

Neither `b3sum` nor a Python `blake3` module exists on this host — checked in both interpreters that
matter, the system `python3` (3.9) and the CPython 3.14 GDB embeds. So the observer carries a
pure-Python BLAKE3 in `blake3_min.py`, and it is **not** self-certified: `blake3-oracle/` is a
standalone crate pinned to `blake3 = 1.8.6`, the exact version in this workspace's `Cargo.lock`,
built offline against the same registry source. `validate-blake3.py` compares 215 vectors (every
length 0..=200 plus the 64/1024/2048/4096/8192 block, chunk and tree boundaries), the 11 domain byte
strings, 38 stage discriminants, a checksum over the full 16192-entry decode table, 690
declared-stage round-trips, 589 refusals of undeclared stages, and the wrong-status / unknown-digest
negative cases: **0 failures**. That comparison is what caught a real bug — the first implementation
used the last chunk's own block as the root of a multi-chunk tree, which agreed with the reference on
all 207 single-chunk vectors and disagreed on all 8 multi-chunk ones.

The decoder deliberately refuses stages that no source declares, so an unexpected stage is reported
as an unmatched digest instead of being blessed as a plausible-looking wrong root.

### Observed: two ReadyFailed roots, both at the same boundary

`ready_order` is unchanged — `pm, mm, audit, block, rng, entropy, raw-store`, seven roots, each with
its exact text identity and `[0,0,0,0]` reply. Then, inside the window:

| root | stage | status | digest | at | `satp` |
|---|---|---|---|---|---|
| package | 4 `Memory` | 14 `ResourceExhausted` | `c1f88bf2…` | 81.575s | `0x800080000004b82f` |
| identity | 4 `Memory` | 6 `AbiRevisionMismatch` | `1a00f7aa…` | 81.621s | `0x800090000004b830` |

Both digests were recomputed independently on the host and match byte for byte, and a full sweep of
all eleven roots × stages 1..=64 × statuses 0..=22 returns exactly **one** match for each. 81.659s
later PM declares `[2, 16, 6, 0, 0, 0, 0, 2]` — the same `ProviderDead` / `PermitTerminal` terminal
§281 saw, arriving earlier here.

`Stage::Memory` is each root's `acquire_raw_window(owner)`, i.e. the MM
`AcquireBulkBufferWindow` system-memory invoke, in both `package.rs` and `identity.rs`. It is **not**
the catalog, so this is not the 5.3 current-trust remainder and no `boot-auth` was added; §281's
guess that Package was failing on current-trust is not what the evidence shows first. One caveat is
recorded rather than smoothed over: `kernel_call_failure_status` maps `UnknownKernelStatus`,
`NonCanonicalSuccess` and `NonCanonicalFailure` *all* to `AbiRevisionMismatch`, so Identity's 6 is
either a genuine kernel status or a non-canonical reply, and this cut does not distinguish them.

### Method kept honest

The observer stops at most `28` times: the same light set as §281 plus the three ReadyFailed handlers.
The route-independent `formal_handle_ready_failed` and the handler it routes to both stop for the
same request, so hits are de-duplicated on `(frame, sepc, status, digest)` rather than counted twice
— four hits, two requests, and both re-entries are recorded as
`formal_handle_ordinary_ready_failed`. As in §281 the kernel's context cannot read user text (both
roots' walks return `MemoryError`), so the failing roots' identity comes from the digest domain, with
the one-shot `sepc + 4` point armed for the case where a root *does* return to user — it did not, and
both one-shots are recorded as armed-never-fired rather than reported as identity evidence.

A correction to §281's wording, not its conclusion: `satp` bits 59:44 are the ASID and bits 43:0 the
PPN, so the `0x…b828` suffix §281 read as the ASID is really the root page table PPN's low half. In
this run both fields advance with the role — ASID 1..9 and PPN low half `0xb827 + role_id` across the
seven Ready roots plus package (8) and identity (9) — so §281's claim holds on the correct field. The
`satp` label is used only as corroboration and never overrules the digest.

After the first ReadyFailed the run deliberately continues, because the point of the cut is that the
follow-on declaration is still observed; a bounded 90s grace (supervisor) and a 60s in-observer
grace keep that from becoming a spin. The grace never had to fire: PM's declaration arrived 38ms
after the second failure.

### Not the launch window, again, and the disk is unchanged

Epoch 7, declared timeout still `1_200_000_000` ticks, gate bytes read live as `6376e500`. All eight
gate samples hold `now` far below the `ceiling` of 141.732s; the last is 80.552s with **61.180s** of
window left, and there is no `LaunchAuthority deadline rejected` anywhere. The window was not widened
to 180s. CryptoReady is still not observed: the `install_boot_fault_reply_key` breakpoint did not
fire.

The run copy is `8dfde2df…` — byte-identical to both the §281 run and the already-run no-GDB control,
with the same four dirty pages, anchor A still Open at generation 19, anchor B `RecoveredOpen` at
generation 20 / session 2 / unclean 1 / tx 1548288. The raw-store Ready snapshot at 79.747s already
equals the final hash, so the two extra ReadyFailed stops did not perturb what reached disk.

Remaining: seven Ready, no CryptoReady, and package/identity/credential/assembler never Ready — so
there is still no empty-store read, no unique normal preparation input, and no evidence the assembler
consumed the Package catalog. What this cut adds is that the four missing roots are not a single
unknown: package and identity each declare `BootRootReadyFailed` at the MM window boundary before PM
ever sees a terminal permit. Ordinary user execution is not claimed. 5.7 stays `[ ]`.


## 283. The bulk-window failure is the kernel's Buffer pool being full, not an MM registry arm (2026-09-15)

> Corrected in part by §284 (2026-09-15), which measured the gate this section inferred: the two
> failing publishes ran with **21 of 28** Buffer slots vacant, so the "only gate returning 14 is
> `buffer_available() == 0`" chain below is refuted and the failure lies after both occupancy gates.
> Everything else in this section (the reply stream, the attribution, the reproductions) stands.

Date: 2026-09-15. The §282 follow-up, not a fix. No kernel, service, window, epoch, profile or
signed-raw byte changed; `boot-auth` and the ELF/`native_profile` current-trust checks stay deferred;
5.8/5.9 are untouched; the 180s no-GDB control was **not** re-run. Evidence is
`target/review-2026-09-15/c4-epoch7-120s-mm-window/`, and the pristine signed raw is still
`3dc4260c…` after every run. 5.7 stays unchecked.

### Why this cut exists

§282 proved *that* Package and Identity declare `BootRootReadyFailed(Stage::Memory, …)`, and that
`Stage::Memory` is each root's `acquire_raw_window` — an MM `AcquireBulkBufferWindow`. It could not
say which MM arm answered. The two observed statuses admit more than one arm each: Package's 14
(`ResourceExhausted`) is what `crates/system-services/src/package_runtime.rs` builds from
`Failed(Pending | CapacityExceeded)`, and Identity's 6 (`AbiRevisionMismatch`) is what falls out of
the `_ => NonCanonicalSuccess` arm — a window reply whose `gva`/`length` guard failed, a decode miss,
or a failing `close_invocation`. So this cut records the reply itself.

### The two observation points, and the one that was deliberately not armed

Both are hardware breakpoints, both were re-derived from the live ELF with `llvm-nm` rather than
copied out of §282, and `selfcheck-mm-window.py` pins them before QEMU starts (60 checks, 0
failures):

* kernel `publish_bulk_buffer_window` at 0xff9da — the op MM must reach before it can answer a
  window. A run where it never fires is the evidence that MM failed before the kernel op;
* MM Native `TrapCall::reply_commit` at `mm_text_base + 0x130fe`, armed only once this same run has
  resolved `mm_text_base` from MM's own Ready reply. `commit_system_memory_reply` calls it at
  0x102ac, and the self-check requires that callsite to be inside the committer range
  [`commit_system_memory_reply`, next function symbol `park_initialization_pending`) — a constant
  that a rebuild would move is re-derived, not remembered.

`formal_handle_ordinary_invoke_start` and `formal_handle_ordinary_invocation_close` were resolved
during this cut and **not** armed: they fire on every ordinary IPC in the boot, which is exactly the
debugger tax §280 paid 4909 trap stops for. The requester of a reply is therefore attributed from the
reply's position in this run's own Ready/ReadyFailed stream, and that attribution is labelled as a
prediction wherever it appears.

### The MM reply, read from registers whose mapping was itself checked

`TrapCall::reply_commit(reply, provider_status, inline_words, descriptor, attachment_count)` returns
`Result<TrapCall, KernelStatus>`, which is returned *indirectly*, so the hidden return slot takes
`$a0` and every explicit argument shifts by one: `$a1` is the reply handle, `$a2` is the
`MmSystemMemoryProviderStatus`, `$a3` is a pointer to the two inline words (`[gva, length]` for a
window reply, `[0, 0]` for a failure), `$a4` is the descriptor, `$a5` is the attachment count. The
callee body proves it (`mv s3, a3` followed by `ld a1, 0x0(s3)` / `ld a2, 0x8(s3)`), and the callsite
sets `addi a0, sp, 0xc8` immediately before the call. The first run of this cut read `$a1` as the
status and recorded `0x0N000005` — a `RawHandle`, not a status — which is why the mapping is now a
static assertion instead of a comment.

What the reply stream says, in the two runs that reproduced §282 (runs 2 and 3; 42 and 47 stops):

* **seven** `Success` replies before RawStore's Ready — two `Reserve`-shaped replies with no
  attachment (`[reservation, gva]`) and five window replies with an attachment, lengths
  8192 / 8192 / 4096 / 4096 / 4096. The same `AcquireBulkBufferWindow`/window shape therefore
  succeeds for the earlier roots on this image, which is the control §282 lacked;
* after RawStore's Ready, **exactly two** replies, both `Failed(CapacityExceeded)` — provider status
  **5**, `gva = length = 0`, no attachment — and each one 5–10 ms **after** a kernel
  `publish_bulk_buffer_window` entry. Nothing else is committed between RawStore's Ready and the two
  declarations.

### The kernel op answered 14, which is `objects.buffer_available() == 0`

Run 3 also read the publish op's **return**, by arming one hardware stop at its return PC (`0x851a6`
inside `dispatch_bulk_memory_control`, which tail-passes the op's result registers). The three
successful calls returned a pointer-shaped `$a1 = 0x4c0a5c78` with `$a2 = 0xffffffffffff0001`; the two
that failed returned **`$a1 = 14`**, `$a2 = 1`, `$a3 = 1` (`$a0 = 6672` in all five). 14 is exactly
`KernelStatus::ResourceExhausted`, and the two sources line up without interpretation:

* `MemoryControlAuthority::publish_bulk_buffer_window` builds `TrapResultWords { words: [status as
  u64, 0, 0, 0] }` on its `Err` path (`crates/sos-kernel/src/memory_control.rs`);
* in `publish_bulk_buffer_window_inner`, the only gate that returns `ResourceExhausted` on this flow
  is `objects.buffer_available() == 0`; the sibling gate immediately above it returns
  `HandleTableFull` (13), which was not observed;
* `recoverable_memory_control_status` (`crates/system-services/src/bin/memory-manager.rs`) maps
  `KernelStatus::ResourceExhausted` to `MmSystemMemoryProviderStatus::CapacityExceeded` — verbatim —
  and MM then commits `Failed(CapacityExceeded)`, which is what the reply point recorded.

So the failure is on the **kernel** side of the boundary: by the time Package asks, the kernel's
Buffer object pool reports no vacant slot. `PRODUCTION_BUFFERS = PRODUCTION_PROCESS_SLOTS * 2 = 28`,
and `BufferAuthority::available()` counts `BufferSlot::Vacant`, so this is live occupancy, not a
historical counter. Five window Buffers are observable at that moment; **what holds the other slots is
not determined by this cut**, and this cut proposes no production patch. The `1024 virtual pages`
figure and MM's `MM_RUNTIME_LAYOUT_MAX_RESERVATIONS` are not implicated by anything recorded here.

### Attribution, and what Identity's 6 is not

MM is the provider, so `satp` at the reply point is MM's own label (47145) and cannot name the
requester. Ordering does: the boot runs the profile's roots one at a time, the two publishes are
5–10 ms apart, and the two declarations follow in the same order, so reply 1 is Package's and reply 2
is Identity's. Package's own mapping corroborates it (`Failed(CapacityExceeded)` → 14, observed 14).
Identity's 6 does **not**: a canonical `Failed(5)` would have mapped to 14 in
`identity_runtime.rs`, so Identity's status comes from its own invocation path (the
`NonCanonicalSuccess` family: `close_invocation`, `take_terminal`'s envelope, or a decode-shape miss),
not from the provider status MM committed for it. This cut does not say which of those it is.

### Reproduced from §282, and the one run that diverged

Runs 2 and 3 reproduce §282 exactly: seven Ready in the same order (`pm, mm, audit, block, rng,
entropy, raw-store`), the same two 32-byte digests (`c1f88bf2…` for Package at 86.584 s and
`1a00f7aa…` for Identity at 86.630 s in run 3), PM's `ProcessExitDeclare [2,16,6,…]` = `ProviderDead`
(16) + `PermitBootstrapFailureStage::PermitTerminal` (6) at 86.668 s, and the same on-disk result
`8dfde2df…` with anchor B `RecoveredOpen` / generation 20 / session 2 / unclean 1, byte-identical to
§281, §282 and the already-run no-GDB control. RawStore's Ready-time disk snapshot hash equals the
final hash, so the extra stops did not perturb what reached the disk. The 120 s window is again not
the constraint: `MACHINE_POLICY_EPOCH` 7, ceiling 141.869 s, last of eight gate samples leaving
56.433 s, no `LaunchAuthority deadline rejected`, gate bytes `6376e500`. CryptoReady is still not
observed (boot fault-key install: 0 hits).

Run 1 did **not** reproduce §282, and it is recorded rather than discarded: RawStore itself declared
`BootRootReadyFailed(Stage 8 ReservedPrefixRead, 14)` at 62.649 s, six roots ever became Ready, no MM
`Failed` reply was committed at all, PM declared `[2,15,7,…]` at 62.701 s, and the image stopped at
`e1d3f5e5…` with no RecoverOpen on disk. That stage is `retry_bootstrap_request` exhaustion around
block reads, not the MM window. Runs 2 and 3 reproduced §282 with *more* armed points than run 1, so
this cut does not claim the divergence is guest-intrinsic; it notes the known effect from §280 that
debugger stops are charged to the guest's own deadlines, and that run 1's decode bug made every reply
stop read MM's whole 122 948-byte text. The per-event full-text walk is now done once and reduced to a
prefix probe afterwards.

### Limits of this evidence

The observer writes a single `observations.json` per directory, so run 2's JSON was overwritten by
run 3's; run 2's numbers are recorded here and in the task entry, and the next cut should write one
JSON per run tag. The caller attribution is by boot order, not by a breakpoint on the requester, and
is labelled as such. The four remaining roots (credential, assembler, and the two that failed) still
never reach Ready, so there is still no empty-store read, no unique normal preparation input, and no
evidence the assembler consumed the Package catalog. Ordinary user execution is not claimed. 5.7
stays `[ ]`.

## 284. Measured at the gates: the failing bulk publishes ran with 21 of 28 Buffer slots vacant (2026-09-15)

Date: 2026-09-15. The §283 follow-up, not a fix, and this time not an inference either: §283's
"the only gate on this flow that returns `ResourceExhausted` is `objects.buffer_available() == 0`" was
an **overclaim**, and this cut measures the gate instead of arguing from it. No kernel, service,
window, epoch, profile or signed-raw byte changed; `boot-auth` and the ELF/`native_profile`
current-trust checks stay deferred; 5.8/5.9 are untouched; the 180s no-GDB control was **not** re-run.
Evidence is `target/review-2026-09-15/c4-epoch7-120s-buffer-avail/`, the pristine signed raw is still
`3dc4260c…` after the run, and 5.7 stays unchecked.

### Why the §283 claim needed measuring

`publish_bulk_buffer_window_inner` has three `ResourceExhausted` arms after its two occupancy guards,
not one: `now.ticks.checked_add(profile.buffer_deadline_window_ticks).ok_or(ResourceExhausted)`, then
`reserve_bulk_buffer`, then `project_bulk_layout_reservation`. §283 read the op's *return* status (14)
and closed the gap with source reasoning; the return status alone cannot say which arm produced it.

### Two more hardware breakpoints, both inside the one publish function

`selfcheck-buffer-avail.py` re-derives both addresses from the current kernel with `llvm-nm` and
`llvm-objdump` and pins their neighbourhood (69 checks, 0 failures; the disassembly is also kept as
`publish-gate-disassembly.txt`):

* `+0x10054e` — the `beqz a0` immediately after `jalr HandleTable::available` (`+0x10054a`); `$a0` is
  the vacant handle count and 0 selects `HandleTableFull` (13). The predecessor is checked to be that
  `jalr`, and at run time `$ra == $pc` on every stop, so the count really is read at the instruction
  *after* the call;
* `+0x10055c` — the `li s0, 0xe` immediately after `jalr BufferArena<28,480>::available` (`+0x100558`);
  `$a0` is the number of vacant `BufferSlot::Vacant` slots and the next instruction (`+0x10055e`,
  `beqz a0`) selects `Err(ResourceExhausted)`. Both offsets lie inside the single
  `publish_bulk_buffer_window` symbol (`0xff9da`, size `0x1308`).

No third breakpoint: the two deadline operands are the stack slots the code loads two instructions
later (`lui a0,0x2` / `add a0,a0,sp` / `ld s6,-0x3f0(a0)` = `[sp+0x1c10]`, and `ld s7,0xb8(sp)`), and
the observer **reads** those two slots at the second stop to decide the `add s6,s6,s7` / `bltu s6,s7`
arm. The self-check pins both loads, so the slots are not assumed. The source shape is re-read from
the live tree too: `BufferArena::available` counts `BufferSlot::Vacant`, the `HandleTableFull` guard
is immediately above the `ResourceExhausted` guard inside that function, and
`PRODUCTION_BUFFERS = PRODUCTION_PROCESS_SLOTS * 2 = 28`.

### The counts, for every publish of the run

All five publishes stopped at both gates (no unbound stop, one stop per gate per publish), 57 debugger
stops in total, `trap_breakpoint_installed=false`, `restore_breakpoint_installed=false`,
`debugger_wrote_guest_memory_or_registers=false`, gdb exit 0:

| publish | entry → return | handle available | Buffer available (of 28) | slots occupied | op return `$a1` | verdict |
|---|---|---|---|---|---|---|
| 1 | 42.334 s → 42.347 s | 23 | **25** | 3 | `0x4c0d26f8` (pointer) | success |
| 2 | 42.388 s → 42.398 s | 22 | **24** | 4 | `0x4c0d26f8` | success |
| 3 | 42.549 s → 42.560 s | 21 | **22** | 6 | `0x4c0d26f8` | success |
| 4 | 91.840 s → 91.843 s | 20 | **21** | 7 | **14** | `ResourceExhausted` |
| 5 | 91.872 s → 91.875 s | 20 | **21** | 7 | **14** | `ResourceExhausted` |

So on the two failing calls the Buffer pool was **not** empty (21 of 28 slots vacant), the
`HandleTableFull` (13) arm was not selected (`handle_available` 20, never 0), and the deadline sum did
not wrap: `buffer_deadline_window_ticks` reads `9223372036854775807` (`i64::MAX`, the value every
`MachineBulkBufferWindowProfile` in the live profile carries) and `now + window` stays below it, so the
`bltu` arm is not taken either. By the cut's own decision table the 14 therefore comes from **after**
both gates — `reserve_bulk_buffer`, `project_bulk_layout_reservation`, or beyond.

**§283's exclusive-gate claim is refuted by measurement.** This cut does not claim the pool was full,
and it proposes no production change; in particular raising `PRODUCTION_BUFFERS` is not proposed and
only the number is reported: in this run the pool held 7 Buffers (2 reservation-shaped replies plus 5
window replies, all committed by MM earlier in the same boot), 21 slots stayed vacant, and the two
failing publishes show the same 21 → no slot was leaked between them.

### What else was reproduced

Seven Ready in the same order (`pm` 24.503 s … `raw-store` 89.971 s), the same two 32-byte digests
(`c1f88bf2…` Package at 91.921 s, `1a00f7aa…` Identity at 91.966 s, both `Stage::Memory`), PM's
`ProcessExitDeclare [2,16,6,…]` = `ProviderDead` (16) + `PermitTerminal` (6) at 92.002 s, and nine MM
replies in the §283 shape: 7 `Success` before raw-store's Ready (2 with no attachment and 5 window
replies, lengths 8192/8192/4096/4096/4096), then exactly two `Failed(CapacityExceeded)` (status 5,
`gva = length = 0`, no attachment), each 1–2 ms after the publish entry it belongs to. The 120 s window
is not the constraint again (`ceiling` = 142.691 s, last of eight gate samples at 90.841 s leaving
51.850 s, no `LaunchAuthority deadline rejected`, epoch 7 unchanged); CryptoReady is still not observed
(boot fault-key install: 0 hits). The disk is `8dfde2df…`, byte-identical to §281/§282/§283 and the
already-run no-GDB control, live anchor B `RecoveredOpen` / generation 20 / session 2 / unclean 1, and
the raw-store Ready-time snapshot (90.045 s) already carries the final hash.

### Limits

The `beqz` at `+0x10055e` is not itself stopped on: whether it is taken follows from the recorded `$a0`
(the branch tests exactly `a0`, and the self-check pins that), and the deadline arm likewise follows
from the two operands read at the same stop rather than from a third breakpoint. The requester of each
MM reply is still attributed by boot order (MM's own `satp` cannot name a client). The two failing
publishes were not followed past the gates, so this cut narrows the failing arm to "after both gates"
and does not name `reserve_bulk_buffer` versus `project_bulk_layout_reservation` — that is the next
cut's question, on the same evidence directory shape. Identity's 6 is still unexplained (§283's
residual). The four remaining roots still never reach Ready, so there is still no empty-store read, no
unique normal preparation input, and no evidence the assembler consumed the Package catalog. Ordinary
user execution is not claimed. 5.7 stays `[ ]`.

## 285. The 14 is `preflight_custody_latent_view_install`, and it never reaches `reserve_bulk` (2026-09-15)

Date: 2026-09-15. The §284 follow-up, still not a fix. §284 measured both occupancy gates and refuted
§283's exclusive-gate claim, narrowing the failing status to "an arm after those gates"; it could not
say which call produced the 14. This cut stops at the Result check of each of the four calls that follow
the gates and reads the tag and the `KernelStatus` there. No kernel, service, window, epoch, profile or
signed-raw byte changed; `boot-auth` and the ELF/`native_profile` current-trust checks stay deferred;
5.8/5.9 are untouched; the 180s no-GDB control was **not** re-run. Evidence is
`target/review-2026-09-15/c4-epoch7-120s-later-gate/` (a new directory; no earlier evidence directory
was written to), the pristine signed raw is still `3dc4260c…` after every run, and 5.7 stays `[ ]`.
Every guest input was re-hashed before the guest started and matched its recorded identity: kernel
`c52e75f4…` (2432056 bytes), HS `29a1094e…` (813120), firmware `e176b0bb…` (249856), profile `4bc62fff…`
(140402) and the eleven Native ELFs (16 checked inputs in all, `sha256-artifacts.json`).

### Four more hardware breakpoints, at the Result checks rather than at the calls

`publish_bulk_buffer_window_inner` makes four calls after its two occupancy gates, and each result is
tested immediately: `selfcheck-later-gate.py` re-derives the four check addresses from the current
kernel with `llvm-nm`/`llvm-objdump` (79 checks, 0 failures; the window is kept as
`result-site-disassembly.txt`) and pins, per site, the `jalr` it follows, the loads in between, and the
tag that selects `Err`:

* `+0x10064a` — `beq s1, s4` after `jalr BulkBufferBinding::from_mm_authority` (`+0x10063c`), with
  `ld s1, 0x5d0(sp)` / `lw s0, 0x5d8(sp)` / `li s4, 2` in between: tag 2 = `Err`, `s0` = status;
* `+0x1006a0` — the same shape after `jalr FaultDispatchAuthority::preflight_custody_latent_view_install`
  (`+0x100694`), reusing the same hidden return slot;
* `+0x1006ea` — `beqz s1` after `jalr BufferArena::reserve_bulk` (`+0x1006de`), with `lhu s1, 0x3ec(s4)`
  and `lw s0, 0x3c0(s4)`: tag 0 = `Err`, `s0` = status, and `+0x100998` diverts status 18
  (`AlreadyCompleted`) rather than propagating it;
* `+0x1007ac` — `bne a0, a1` (`a1 = 2`) after `jalr StartCommitAuthority::project_bulk_layout_reservation`
  (`+0x1007a2`), with `ld a0, 0x650(s0)` and `li a1, 2` in between: tag 2 = `Err`, the payload at
  slot + 8.

All four are inside the one `publish_bulk_buffer_window` symbol (`0xff9da`, size `0x1308`); all four are
disjoint from the trap/restore ranges, from the StartCommit cost stages and from every other armed
offset; and §284's two occupancy gates are **kept as this cut's control**. A site that does not fire
during a publish is recorded as **not-reached**, never as `Ok` — the op's own return closes the publish
and writes that list.

### What the run shows

Run 3 (the reproducing one; the first two are below) records 5 publishes, 75 debugger stops,
`trap_breakpoint_installed=false`, `restore_breakpoint_installed=false`,
`debugger_wrote_guest_memory_or_registers=false`, gdb exit 0:

| publish | handle / Buffer available | sites that fired | `preflight_view` tag → status | op return `$a1` |
|---|---|---|---|---|
| 1 (46.13 s) | 23 / 25 | all four | 1 → `Ok` | `0x4c0d26f8` |
| 2 (46.20 s) | 22 / 24 | all four | 1 → `Ok` | `0x4c0d26f8` |
| 3 (46.31 s) | 20 / 23 | all four | 1 → `Ok` | `0x4c0d26f8` |
| 4 (97.96 s) | 19 / 22 | `from_mm_authority`, `preflight_view` | **2 → 14 `ResourceExhausted`** | **14** |
| 5 (98.00 s) | 19 / 22 | `from_mm_authority`, `preflight_view` | **2 → 14 `ResourceExhausted`** | **14** |

On both failing publishes `from_mm_authority` returned `Ok`, **`preflight_view` returned
`Err(ResourceExhausted)`**, and **`reserve_bulk` and `project_bulk` were never reached** — the code
branches to `common_err` (`0xffb12`) at `+0x1006a0` and never makes the two later calls. So the 14 does
not come from the Buffer pool at all: §283's "the pool is full" was already refuted by §284's 21 vacant
slots, and this cut shows the failing call is an *earlier* one, `FaultDispatchAuthority::
preflight_custody_latent_view_install` (`crates/sos-kernel/src/fault.rs`), which delegates to
`preflight_view_install` and has exactly two `ResourceExhausted` arms there: `slot.next_epoch ==
u32::MAX`, and no vacant `views` slot (`slot.views.iter().position(|item| item.is_none())` is `None`).
**Which of those two arms it is, this cut does not claim** — that needs its own measurement, and no
production change is proposed, in particular not raising `PRODUCTION_BUFFERS`.

The reading is anchored where it claims to be: every stop's `$pc` is the armed address (not the `jalr`
entry), `$ra` is that `jalr`'s return address, and the records satisfy `armed_address_is_pc`,
`tag_matches_slot` and `status_matches_slot_u32` — i.e. the register values agree word-for-word with the
Result's hidden return slot, which is read as well. Both failing publishes also satisfy the cut's own
stop condition (both post-raw-store publishes closed with their Result sites recorded); the guest then
declared its failures ~90 ms later, so the same run still carries them.

### What else was reproduced

Seven Ready (`pm` … `raw-store`), MM's replies in the §283 shape (8 `Success`, of which 2 carry no
attachment and 6 are window replies, then exactly two `Failed(CapacityExceeded)` at 97.967 s and
98.007 s, 4–6 ms after the publish they belong to), the same two 32-byte digests (`c1f88bf2…` Package
`Stage::Memory` 14 at 98.054 s, `1a00f7aa…` Identity `Stage::Memory` 6 at 98.102 s), PM's
`ProcessExitDeclare [2,16,6,…]` = `ProviderDead` + `PermitTerminal` at 98.144 s, and the disk hash
`8dfde2df…` byte-identical to §281/§282/§283/§284 and the already-run no-GDB control (anchor B
`RecoveredOpen` / generation 20 / session 2 / unclean 1, four dirty pages), with the raw-store Ready-time
snapshot already carrying the final hash. The 120 s window is not the constraint again (8 gate samples,
last leaving 47.276 s, no `LaunchAuthority deadline rejected`, epoch 7 unchanged); CryptoReady is still
not observed (boot fault-key install: 0 hits).

The occupancy control reads 23/25, 22/24, **20/23**, **19/22**, **19/22** — the same shape as §284
(never 0, `bltu` operands never wrap) but one slot different from §284's 21/22, 20/21, 20/21 on the last
three publishes, because this run's MM committed one more attachment-bearing window reply before
raw-store's Ready (6 versus 5). The gates report live occupancy, and live occupancy is not constant
across runs.

### Runs 1 and 2 did not reproduce, and are kept

The first two runs of this cut (same observer, same pristine copy) did not reach the failing publishes:
raw-store itself declared `BootRootReadyFailed` at `Stage::ReservedPrefixRead` with status 14 (digest
`8041283b…`, 75.791 s and 53.125 s), only three bulk publishes happened, and the disk stayed
`e1d3f5e5…` — no RecoverOpen.
That is the same fork §283's first run showed, and as there it is recorded as a fact rather than
attributed to the guest as intrinsic (the observer's stops count against the guest's own deadlines,
§280). Each run's evidence is now kept under its own run tag
(`observations-later-gate-first/second/third.json`, plus tag-named uart/gdb/session/command files),
which is the fix for the §283 note that one `observations.json` per directory was being overwritten; the
observer itself did not change between the three runs (its occupancy control can be dropped with
`LATER_GATE_OCCUPANCY=0`, and all three runs kept it).

### Limits

Which inner `preflight_view_install` arm returns the 14 is not measured here. The requester of each MM
reply is still attributed by boot order (MM's own `satp` cannot name a client). Identity's 6 is still
unexplained (§283's residual), 180 s remains unused, 5.3/5.8/5.9 are untouched, and no production change
is proposed. The four remaining roots still never reach Ready, so there is still no empty-store read, no
unique normal preparation input, and no evidence the assembler consumed the Package catalog. Ordinary
user execution is not claimed. 5.7 stays `[ ]`.

## 286. The 14 is `slot.views` full: both failing publishes reach the views-full arm (2026-09-15)

Date: 2026-09-15. The §285 follow-up, still not a fix. §285 pinned the two failing bulk publishes to
`FaultDispatchAuthority::preflight_custody_latent_view_install` returning `KernelStatus::ResourceExhausted`
(tag 2 / status 14 read at the Result check `+0x1006a0`, with `reserve_bulk` and `project_bulk`
not-reached), and then left it there: that function only checks the record shape and delegates to
`preflight_view_install::<true>`, whose body holds **exactly two** `ResourceExhausted` returns. This cut
arms the instruction of each of those two arms and reads the numbers there. No kernel, service, window,
epoch, profile or signed-raw byte changed; `boot-auth` and the ELF/`native_profile` current-trust checks
stay deferred; 5.8/5.9 are untouched; the 180 s no-GDB control was **not** re-run. Evidence is
`target/review-2026-09-15/c4-epoch7-120s-view-arm/` (a new directory; no earlier evidence directory was
written to -- the frozen §280-§285 directories have no file newer than this session), the pristine signed
raw is still `3dc4260c…` before and after every run, and 5.7 stays `[ ]`. Every guest input was hashed
before the guest started and matched its recorded identity: kernel `c52e75f4…` (2432056 bytes),
HS `29a1094e…` (813120), firmware `e176b0bb…` (249856), profile `4bc62fff…` (140402) and the eleven
Native ELFs (16 checked inputs, `sha256-artifacts.json`, then `sha256-artifacts-after-run.json`).

### Two more hardware breakpoints, at the arms themselves

`selfcheck-view-arm.py` re-derives both addresses from the **current** kernel with
`llvm-nm`/`llvm-objdump` (96 checks, 0 failures) and pins each one as the instruction of its own arm:

* `epoch_exhausted` — kernel `+0xa684e`, inside the single `<true>` monomorphization
  `…preflight_view_installKb1_EB8_` (`0xa6762`, size `0x2b2`): `lw s7, 0x508(s9)` (slot.next_epoch),
  `li a1, -1`, then `beq s7, a1, 0xa68e0`. The breakpoint stops **before** the instruction executes, so
  the decision is recorded as the derived `s7 == a1` next to the raw registers; `s7` is written down, so
  a wrap would be a number in the evidence. The branch target `0xa68e0` is the `li a1, 0xe` that jumps
  into the shared Err store (`sd` tag 2 / `sw` status from `a1`) — pinned as well;
* `views_full` — kernel `+0xa6a08`: `li a1, 0xe` followed by `sd a0, 0x0(s5); sw a1, 0x8(s5)`, reached
  only after the eight `0x80`-stride slot loads at `0x0 … 0x380(s9)` and the `bne a1, a0, 0xa6a08` that
  jumps to it. The self-check pins all eight `ld …, N(s9)` loads, the branch that targets the armed
  offset (and that it is the only one), that there is no `jalr` in the 8 bytes before it, and that the
  scan starts at `0xa68f4` -- the return address of the `jalr memcpy` at `0xa68f0`, which is exactly the
  `$ra` the observer records at that stop. The live source is parsed for the same two arms
  (`if slot.next_epoch == u32::MAX`; `let Some(index) = slot.views.iter().position(|item| item.is_none())
  else { return Err(KernelStatus::ResourceExhausted) };`), for `validate_new_view` having **no**
  `ResourceExhausted` arm of its own (so the `?` between them can only carry `InvalidDescriptor` or
  `OperationDenied`), and for `views: [Option<KernelMappingView>; VIEWS]` in `AddressSpaceFaultSlot`
  with `pub const MAX_LAYOUT_MAPPINGS: usize = 8;` (`crates/sos-kernel/src/lifecycle.rs`).

The §285 four Result-check sites are kept as this cut's control, as are the publish op entry/return
one-shot, the Ready and ReadyFailed handlers, the boot fault-key install, the deadline gate, the fatal
symbols and the MM `reply_commit` point. §284's two occupancy gates are **dropped** in this cut
(`occupancy_control_breakpoints_kept=false`, `publish_availability_armed=[]`; their readings were already
recorded for this kernel in §284 and §285) to cut debugger tax after §285's first two runs diverged. No
trap, restore, StartCommit-stage, ordinary invoke-start or invoke-close breakpoint is armed
(`trap_breakpoint_installed=false`, `restore_breakpoint_installed=false`), all points are hardware
breakpoints, and `debugger_wrote_guest_memory_or_registers=false`.

### The answer, from run 2

Five bulk publishes, and the same control readings §285 recorded: publishes 1-3 succeed
(`a1 = 1275930360`), publishes 4 and 5 return **`a1 = 14`**, and for both of them
`from_mm_authority` reads tag 1 (`Ok`), **`preflight_view` reads tag 2 / status 14
(`ResourceExhausted`)** at the armed instruction, and `reserve_bulk` and `project_bulk` are recorded
**not-reached** (the op return closes the publish, which is what makes "not reached" a finding rather
than a gap). On those same two calls the arm breakpoints record:

* `epoch_exhausted` fired, and `s7 = 9`: `next_epoch` was **9**, not `u32::MAX`, so the branch was
  **not** taken. The stop's `$ra` is `0x4b73f066` = kernel base `0x4b685000` + `0xba066`, the return
  address of the wrapper's `jalr` — i.e. the stop really is the `preflight_custody_latent_view_install`
  call the publish op made;
* `views_full` fired right after it, and the eight slot words read at the scan's own base register have
  **no vacant discriminator** at all (`vacant_slots_at_stop: []`, `all_slots_occupied_at_stop: true`;
  the epoch stop already read the same). Its `$ra` is `0x4b72b8f4` = base + `0xa68f4`, the `memcpy`
  return address inside the scan -- not a `jalr` entry.

So the 14 is the **views-full arm**: `slot.views.iter().position(|item| item.is_none())` found no vacant
slot, and the fixed array is `MAX_LAYOUT_MAPPINGS = 8` (`crates/sos-kernel/src/lifecycle.rs`).
`next_epoch` exhaustion is **not** the cause, and neither is the Buffer pool (§284/§285 already read it
far from empty). The same run also shows the array filling up across the run's publishes: the scan's own
words read two vacant slots (indices 6, 7) on publishes 1-2, one (index 7) on publish 3 and none on
publishes 4-5. **No production change is proposed here** -- in particular not raising
`MAX_LAYOUT_MAPPINGS`; that would be a decision about what the provider address space is allowed to
accumulate, and it is not this cut's call.

### What else was reproduced

Seven Ready (`pm`, `mm`, `audit`, `block`, `rng`, `entropy`, `raw-store`; raw-store Ready at 89.805 s,
its post-Flush disk snapshot taken at 89.865 s), the two 32-byte failure digests (`c1f88bf2…` Package
`Stage::Memory` status 14 at 91.880 s; `1a00f7aa…` Identity `Stage::Memory` status 6 at 91.928 s), PM's
`ProcessExitDeclare [2,16,6,0,0,0,0,2]` = `ProviderDead` + `PermitTerminal` at 91.970 s, MM's replies in
the §284 shape (9 in all: 7 `Success`, of which 2 carry no attachment and 5 are window replies
8192/8192/4096/4096/4096, then exactly two `Failed(CapacityExceeded)` with `gva = length = 0` at
91.793 s and 91.832 s, 5-6 ms after the publish each belongs to), and the disk hash `8dfde2df…`
byte-identical to §281-§285 and the already-run no-GDB control (anchor B `RecoveredOpen` / generation 20
/ session 2 / unclean 1, four dirty pages), with the raw-store Ready-time snapshot already carrying the
final hash. The 120 s window is not the constraint (epoch 7, `1_200_000_000` declared ticks at 10 MHz,
ceiling 143.355814 s, 8 gate samples, last leaving **52.642 s**, no `LaunchAuthority deadline rejected`),
and CryptoReady is still not observed: the boot fault-key install point recorded **0** stops in this run,
so there is not even a handler entry to over-read, and nothing of the sort is claimed. The cut's own stop
condition (extended by one clause: each failing publish must also have recorded an inner-arm stop) was
reached at 91.831 s; the guest then declared its own failures, `gdb` exited 0, and the run used 70
debugger stops (§285 paid 75 with the occupancy gates kept).

### Run 1 did not reproduce, and is kept

The first run (tag `first`, same observer, same pristine copy) did not reach the failing publishes:
raw-store itself declared `BootRootReadyFailed(Stage::ReservedPrefixRead, ResourceExhausted)` with digest
`8041283b…` at 51.522 s, six roots became Ready, only three bulk publishes happened (all `Ok`) and the
disk stayed `e1d3f5e5…` -- no RecoverOpen. That is the fork §283's and §285's first runs showed; it is
recorded as a fact and not attributed to the guest as intrinsic (the observer's stops count against the
guest's own deadlines, §280). Both runs are kept under their own run tag
(`observations-view-arm-first/second.json`, with tag-named uart/gdb/session/command files). In that run
the epoch arm fired three times with `next_epoch` 7/7/8 and `views_full` never fired -- the arms behave
as expected on the successful publishes too, which is what makes the failing publishes' `views_full` a
contrast rather than the only reading.

### Limits

Which inner arm returns the 14 is now measured for these two publishes; the answer is `slot.views` full
at `MAX_LAYOUT_MAPPINGS = 8`, and no production change is proposed (in particular not raising that
constant). Identity's 6 is still unexplained (§283's residual), the requester of each MM reply is still
attributed by boot order (MM's own `satp` cannot name a client), 180 s remains unused, 5.3/5.8/5.9 are
untouched, and nothing here is committed. The four remaining roots still never reach Ready, so there is
still no empty-store read, no unique normal preparation input, and no evidence the assembler consumed the
Package catalog. Ordinary user execution is not claimed. 5.7 stays `[ ]`.

## 287. The views-full slot is the third of three slots, and it was already full before the run's own publish (2026-09-15)

Date: 2026-09-15. The §286 follow-up, still not a fix. §286 measured that both failing bulk publishes
return `KernelStatus::ResourceExhausted` (14) from the **views-full** arm of
`preflight_view_install::<true>` (`slot.views.iter().position(|item| item.is_none())` found no vacant
slot at `MAX_LAYOUT_MAPPINGS = 8`), and read `s9` -- the base register the scan uses -- as one number.
That reading is what this cut corrects: **`s9` is not one array.** §286's sentence that "the same run also
shows the array filling up across the run's publishes ... two vacant slots (indices 6, 7) on publishes
1-2, one (index 7) on publish 3 and none on publishes 4-5" conflates three different
`AddressSpaceFaultSlot`s and is withdrawn here; the views-full conclusion for the failing slot stands.
No kernel, service, window, epoch, profile or signed-raw byte changed; `boot-auth`, the ELF/`native_profile`
current-trust checks, `GlobalAlloc`, the 180 s control and any per-root timeout refresh stay untouched;
5.3/5.8/5.9 are untouched; 5.7 stays `[ ]`. Evidence is
`target/review-2026-09-15/c4-epoch7-120s-view-slots/` (a new directory; no earlier evidence directory was
written to), the pristine signed raw is still `3dc4260c…` before and after both runs, and every guest
input was hashed before the guest started and matched: kernel `c52e75f4…` (2432056 bytes), HS
`29a1094e…` (813120), firmware `e176b0bb…` (249856), profile `4bc62fff…` (140402) and the eleven Native
ELFs (16 checked inputs, `sha256-artifacts.json`, then `sha256-artifacts-after-run.json`).

### One read added, no breakpoint added

The observer keeps §286's set exactly -- the two `ResourceExhausted` arm breakpoints (`epoch_exhausted`
at `+0xa684e`, `views_full` at `+0xa6a08`), the four §285 Result-check sites, the publish op entry/return
one-shot, the Ready/ReadyFailed handlers, the boot fault-key install, the deadline gate, the fatal symbols
and the MM `reply_commit` point -- and §284's two occupancy gates stay **dropped**
(`occupancy_control_breakpoints_kept=false`, `publish_availability_armed=[]`). The armed offset set is
byte-for-byte the §286 set (21 offsets, `selfcheck.json`), and `selfcheck-view-slots.py` re-derives both
arm addresses from the **current** kernel with `llvm-nm`/`llvm-objdump` (101 checks, 0 failures), adds
five checks for this cut's dump (16 words per record at the scanner's `0x80` stride, raw words stored next
to the field reading, no breakpoint beyond the §286 set, occupancy still dropped, no invoke-start/close),
and keeps §286's pins (the eight slot loads, the single `bne` targeting the armed address, no `jalr` in the
8 bytes before it, `0xa68f4` = the `jalr memcpy` return, the two live-source arms, `validate_new_view` with
no `ResourceExhausted`, `MAX_LAYOUT_MAPPINGS: usize = 8`). The only change to the run is **more reading at
stops that already existed**: at every `epoch_exhausted` and `views_full` stop the observer now reads the
eight view records themselves -- 16 little-endian u64 words per record in one `read_memory` of the full
`0x80` bytes, so 8 round-trips per stop instead of 16 reads per record -- plus the slot header u32s at
`s9 + 0x408/0x40c/0x410/0x4f8/0x4fc/0x500/0x504/0x508/0x50c` (read as one `0x108`-byte span), plus
`s9 - publish-1's s9` and that delta in units of `0x510`, plus `satp_ppn_low16`. All of it is `memory()`
at `s9` while stopped inside the scan: `trap_breakpoint_installed=false`,
`restore_breakpoint_installed=false`, `debugger_wrote_guest_memory_or_registers=false`.

### The field hypothesis in the cut brief failed, and the raw words are what stands

The brief's layout guess (mapping = word 1, epoch = low u32 of word 2, base = word 3, size = word 4) is
**wrong**. In every occupied record of every stop, word 1 and word 3 are the constant `1` and word 4 is a
small integer tracking word 2, so that reading would put every view of the failing slot at `base = 1` with
`size = 4`. The observer recorded the guess *next to* the 16 raw words rather than instead of them, which
is why the correction needs no new run. What the words do support:
`word 0 (+0x00)` = the `Option` discriminant (`1 = Some`, `2 = None` -- the scanner compares exactly this
word with 2); `word 5 (+0x28)` = `mapping: MappingId`; `word 6 (+0x30)` = `base: u64`;
`word 7 (+0x38)` = `size: u64`. `word 2` (4/5/6) is left **unnamed**: it is constant across a
boot-installed slot, which the per-view AS-local epoch of `KernelMappingView` would not be. Two header
words are read the way the slot's own numbers support them: `+0x508` is `next_epoch` (pinned by the
`lw s7, 0x508(s9)` the epoch arm executes), and `+0x500` equals the count of records carrying an
initial-range mapping id in every stop seen (6, 6, 8) while staying put when a runtime view is added
(slot `0x4b961180`: `+0x500 = 6` at both reads as the occupied count goes 6 → 7), which is the shape of
`initial_view_count` in the live declaration. `+0x408` reads `3 / 4 / 5` on the three slots and `+0x40c = 1`,
`+0x410 = 4` on all three.

### The answer, from run 2: three slots, and the failing one is the third

The dump groups publishes by `s9` (`view-slot-reading-second.json`), and there are exactly three bases,
each `0x510` bytes apart (`0x4b961690 - 0x4b961180 = 0x510`, `0x4b961ba0 - 0x4b961180 = 2 * 0x510`), so
three consecutive `AddressSpaceFaultSlot`s are involved and no publish scans a slot another publish
scanned unless the base is equal:

| publish | `s9` | slot delta | occupied | `+0x500` | `+0x508` `next_epoch` | `+0x408` | verdict |
|---|---|---|---|---|---|---|---|
| 1, 3 | `0x4b961180` | 0 | 6/8 then 7/8 | 6 | 7 then 8 | 3 | Ok (`a1 = 1275930360` on both) |
| 2 | `0x4b961690` | 1 | 6/8 | 6 | 7 | 4 | Ok |
| 4, 5 | `0x4b961ba0` | 2 | **8/8** | **8** | **9** | 5 | **tag 2 / status 14 at `preflight_view`** |

What occupies the failing slot's eight views (raw words, `view-slot-reading-second.json`):

| record | discriminant | mapping | base | size |
|---|---|---|---|---|
| 0 | 1 (`Some`) | `0x1b` | `0xa2ea6000` | `0x62000` |
| 1 | 1 | `0x1c` | `0xa2f08000` | `0x1000` |
| 2 | 1 | `0x1d` | `0xa2f09000` | `0x65000` |
| 3 | 1 | `0x1e` | `0xa2f6e000` | `0x1000` |
| 4 | 1 | `0x1f` | `0xa2f6f000` | `0x1000` |
| 5 | 1 | `0x20` | `0xa2f70000` | `0x12a000` |
| 6 | 1 | `0x21` | `0xb219c000` | `0x1000` |
| 7 | 1 | `0x22` | `0x870d1000` | `0x10000` |

Four of the eight are exactly 4096 bytes (`0x1000`) -- the size the MM bulk-window replies of this run
carry (three of 4096, two of 8192) and the size the machine profile's two
`MachineBulkBufferWindowProfile`s declare (`page_count: 1`) -- and one is `0x10000`. The mapping ids are
what dates them: the three slots' records carry the consecutive small ids `0xf..0x14` (slot 1),
`0x15..0x1a` (slot 2) and `0x1b..0x22` (slot 3), while the one view **this run's own successful publish
installed** -- slot `0x4b961180`, record 6, written by publish 3 -- carries `0x100000002`, a high range.
So the failing slot's eight records, four of them page-sized, were installed before this run's publish 4
reached it (publishes 1-3 never scanned that base at all), and its `+0x500 = 8` initial-view count is the
whole table. The live declaration explains why that is terminal for a runtime install:
`AddressSpaceFaultSlot::is_boot_wired_view` and the "occupied initial prefix is never removed by runtime
mutations" rule (`crates/sos-kernel/src/fault.rs`). Which address spaces the three `s9` values are is
**answered as three different ones and no further**: each base holds a different view set, `satp_ppn_low16
= 47145` at every stop (MM is the side executing the publish op, so `satp` cannot name the target AS), and
the only per-slot discriminator visible in the dumped words is `+0x408 = 3/4/5`. The profile declares two
bulk windows with `owner_mapping_index: 3` and `4` (`machines/qemu-virt-m1-profile.rs`), which is a
*candidate* reading of that word and not a claim: nothing in this run ties a slot to a named root.

The epoch arm was measured again and is **not** the cause: at both failing stops `s7 = 9`,
`next_epoch = 9`, so `beq s7, a1(-1)` was not taken, and `views_full` then read all eight words as
non-vacant. As a control, the `views_full` stop on each failing publish and that publish's
`epoch_exhausted` stop are compared word for word in the same call and are **identical**
(`records_identical: true`, zero differing records on both publishes). Stop provenance is unchanged:
epoch stops carry `ra = 0x4b73f066 = base + 0xba066` (the custody wrapper's `jalr` return) and `views_full`
stops carry `ra = 0x4b72b8f4 = base + 0xa68f4` (the `memcpy` return inside the scan), so the dumps are
reads at `s9` inside `preflight_view_install`, not a `jalr` entry.

### What else was reproduced

Run 2 (`observations-view-slots-second.json`, 71 debugger stops, `gdb` exit 0): seven Ready (`pm`, `mm`,
`audit`, `block`, `rng`, `entropy`, `raw-store`; raw-store Ready at 93.679 s, its post-Flush snapshot
taken at 93.754 s), the two 32-byte failure digests (`c1f88bf2…` Package `Stage::Memory` status 14 at
95.812 s; `1a00f7aa…` Identity `Stage::Memory` status 6 at 95.863 s), PM's `ProcessExitDeclare
[2,16,6,0,0,0,0,2]` at 95.903 s, the §285 control readings (publishes 1-3 all four Result sites and `Ok`;
publishes 4-5 `from_mm_authority` tag 1, **`preflight_view` tag 2 / status 14**, `reserve_bulk` and
`project_bulk` not-reached, op return `a1 = 14`), MM's replies in the §284 shape (9: 7 `Success` of which
2 carry no attachment and 5 are window replies 8192/8192/4096/4096/4096, then exactly two
`Failed(CapacityExceeded)` with `gva = length = 0` at 95.714 s and 95.758 s, 19 and 20 ms after the publish
each belongs to), and the disk state. The 120 s window is not the constraint (epoch 7, `1_200_000_000`
declared ticks at 10 MHz, ceiling 144.963755 s, 8 gate samples, the last leaving **50.367 s**, no
`LaunchAuthority deadline rejected`). The RecoverOpen disk state hashes to `8dfde2df…`, byte-identical to
§281-§286 and to the already-run no-GDB control (anchor B `RecoveredOpen` / generation 20 / session 2 /
unclean 1, four dirty pages), and the raw-store Ready-time snapshot already carries the final hash.
CryptoReady is still **not** observed and is not claimed: the boot fault-key install point recorded one
stop in this run (90.577 s), its `user_pc` resolved to **no** root
(`fault_key_install_identity_unresolved = true`, `root = null`, `text_sha256 = null`), and it produced no
reply (`fault_key_install_replies = []`).

### Run 1 did not reproduce, and is kept

The first run (tag `first`, same observer, same pristine copy) did not reach the failing publishes:
raw-store itself declared `BootRootReadyFailed` with status 8 (`DeadlineExceeded`) and digest `b8bf5a1e…`
at 88.797 s, six roots became Ready, only three bulk publishes happened (all `Ok`), the epoch arm fired
three times with `next_epoch` 7/7/8 and `views_full` never fired. Its dump is still evidence and is kept
under its own run tag (`observations-view-slots-first.json`; its three stops read the same three-slot
geometry on `0x4b961180`/`0x4b961690`, with the publish-3 record 6 = `0x100000002` at base `0xb5fa9000`,
size `0x1000`). That is the fork §283's, §285's and §286's first runs showed; it is recorded as a fact and
not attributed to the guest as intrinsic (the observer's stops count against the guest's own deadlines,
§280). This run's trigger differs in status from §286's first run (8 here, 14 there) and both are reported
as read.

### Limits

The failing slot's table is now read, not inferred: `slot.views` full at `MAX_LAYOUT_MAPPINGS = 8`
(`crates/sos-kernel/src/lifecycle.rs:1775`) -- with `MAX_ROOT_IMAGE_MAPPINGS = 8`
(`crates/shared/src/boot_root.rs:29`) quoted as well, since both bound per-root mapping arrays and both
are the limits a reader is likely to reach for first -- with its contents published word for word, and
**no** record of that slot carrying a runtime-range mapping id (`>= 1 << 32`), so nothing this run's bulk
publishes created is in it. **No production change is proposed** -- in particular **not** raising either
constant -- and no `pool-full` claim is made here for anything but this one slot's eight-record table (the
Buffer pool reading is §284's, and it is not this cut's).
The three slots are shown to be three address spaces; **which** roots they belong to is not established,
and the `+0x408 = 3/4/5` and `owner_mapping_index 3/4` correspondence stays a candidate. `word 2` inside a
view record is unnamed, and the `+0x500` reading is supported by its arithmetic against the initial-range
ids rather than by a symbol. Identity's 6 is still unexplained (§283's residual), the requester of each MM
reply is still attributed by boot order, 180 s remains unused, 5.3/5.8/5.9 are untouched, and nothing here
is committed. The four remaining roots still never reach Ready, so there is still no empty-store read, no
unique normal preparation input, and no evidence the assembler consumed the Package catalog. Ordinary user
execution is not claimed. 5.7 stays `[ ]`.

## 288. The views-full slot is raw-store's boot-wired layout (2026-09-15)

Date: 2026-09-15. Static identification of the §287 failing slot; still not a fix, and **no new
QEMU run**. Guest numbers are taken from `observations-view-slots-second.json`. ELF numbers are
`llvm-readelf -l` of the signed-input Native binaries whose text SHA256 is already in
`artifact-identities.json`. Production kernel, services, window, epoch, profile and signed raw are
unchanged. 5.7 stays `[ ]`.

### Match

Failing slot `s9 = 0x4b961ba0`, header `+0x408 = 5`, `+0x500 = 8`, eight ordinary-domain mapping ids
`0x1b..0x22`. Guest rec0–5 sizes versus `scriptos-raw-store` PT_LOAD (MemSiz page-rounded at 4KiB):

| rec | guest size | guest bases (contiguous) | ELF |
|---|---|---|---|
| 0 | `0x62000` (401408) | `0xa2ea6000` | LOAD0 `R E` 0x0612ce → 98 pages |
| 1 | `0x1000` | `0xa2f08000` = rec0+`0x62000` | LOAD1 `R` 0xc30 |
| 2 | `0x65000` (413696) | `0xa2f09000` = rec1+`0x1000` | LOAD2 `.data/.bss` 0x064ad8 → 101 pages |
| 3 | `0x1000` | `0xa2f6e000` | `.scriptos.raw_store.read` |
| 4 | `0x1000` | `0xa2f6f000` | `.scriptos.raw_store.write` |
| 5 | `0x12a000` (1220608) | `0xa2f70000` | `.scriptos.raw_store.scratch` through `__scriptos_raw_store_staging_end` (256-page C4 ObjectPut staging plus metadata) |

rec6 (`0xb219c000`, 4096) and rec7 (`0x870d1000`, 65536) are the plan's extra startup mapping and
the 64KiB stack (`stack_bytes: 64 * 1024` in `c3_profile.rs`). That is eight mappings:
`plan.header().mapping_count == 8` for formal raw-store (`c3_system_boot.rs`), which is
`MAX_ROOT_IMAGE_MAPPINGS`.

Control, same run, no new guest:

- slot `0x4b961180`, `+0x408 = 3`, rec0 size `0xc000` = `scriptos-block` LOAD0 0xb662 → 12 pages;
  `C3_BLOCK_DRIVER_ROOT_INDEX = 3`. Publish 3 later wrote runtime id `0x100000002` into rec6 of
  this slot — block has only six boot mappings, so a vacant view exists.
- slot `0x4b961690`, `+0x408 = 4`, rec0 size `0xa000` = `scriptos-rng` LOAD0 0x98d0 → 10 pages;
  `C3_RNG_DRIVER_ROOT_INDEX = 4`.

`C3_RAW_STORE_ROOT_INDEX = 5` matches the failing slot's `+0x408`. `preflight_custody_latent_view_install`
takes `provider_start.address_space`; the three publishes that need a provider view on block/rng
succeed, the two that need one on raw-store hit views-full.

`preflight_view_install` calls `validate_new_view` **before** the vacant-slot scan. The observed
status is 14 from views-full, not `InvalidDescriptor` from overlap, so the custody latent view is a
**ninth distinct range**, not an alias of rec3/rec4. Boot-wired initial prefix is never removed
(`is_boot_wired_view` / `fault.rs`).

### Structural conflict (not implemented)

Package and Identity `AcquireBulkBufferWindow` cannot install a provider-side custody view on
raw-store while:

- `MAX_LAYOUT_MAPPINGS = 8` (`lifecycle.rs:1775`)
- `MAX_ROOT_IMAGE_MAPPINGS = 8` (`boot_root.rs:29`)
- raw-store's sealed image occupies all eight
- boot-wired views are permanent
- each first-time bulk publish still allocates a new latent view

This cut does **not** change production. The remaining choice is an architecture decision, not a
measurement:

1. Raise `MAX_LAYOUT_MAPPINGS` above the boot-wired count so a BootWired AS can still take runtime
   custody views. Smallest local constant change; grows every `AddressSpaceFaultSlot`. Does not
   relax `MAX_ROOT_IMAGE_MAPPINGS`.
2. Stop allocating a new view for this publish (reuse or skip provider-side latent install when the
   owner window is already boot-resolved). Protocol change; `validate_new_view` already treated the
   new range as non-overlapping, so this is not "reuse the same GVA".
3. Shrink raw-store's boot mapping count below 8. The six PT_LOAD segments are already distinct
   (RX / R / RW / read window / write window / scratch+staging). Merging any of them is an image
   contract change.

Option 1 preserves the current publish protocol and the boot-wired immutability rule. Option 2
preserves the 8-slot table and needs a new custody identity rule. Option 3 fights the ELF. None of
these is done here.

### Limits

Identity's `Memory/6` is still not this 14. CryptoReady is still unobserved. 180 s unused.
5.3 / 5.8 / 5.9 untouched. Seven Ready only. 5.7 stays `[ ]`. No commit.

## 289. Identity Memory/6 is NonCanonicalSuccess after MM already Failed (2026-09-15)

Date: 2026-09-15. Static pinning of Identity's `Stage::Memory` status 6. **No new QEMU run.**
Guest numbers are `observations-view-slots-second.json`. Production unchanged. 5.7 stays `[ ]`.

### What Identity's Memory stage can return

`scriptos-identity` `fail(Stage::Memory, kernel_call_failure_status(error))` has one caller:
`identity_runtime::acquire_raw_window`. Mapping from live source:

| acquire_raw_window outcome | ReadyFailed status |
|---|---|
| `Failed(CapacityExceeded)` or `Failed(Pending)` after retries | `ResourceExhausted` (14) |
| `Failed(NotAuthorized)` | `OperationDenied` (11) |
| other `Failed` | `WrongState` (17) |
| `take_terminal` timeout (`DeadlineExceeded` / `ClockEpochMismatch`) if close succeeds | 8 |
| `KernelCallError::NonCanonicalSuccess` | `AbiRevisionMismatch` (6) via `kernel_call_failure_status` |
| matching `BulkBufferWindow` | Ready, not Failed |

Package's `acquire_raw_window` is the same Failed→14 map. Guest Package took it
(`c1f88bf2…`, 14 @ 95.825 s). Identity reported 6 (`1a00f7aa…` @ 95.875 s), so Identity
**did not** complete `close Ok` + `decode Failed(CapacityExceeded)`.

### The second MM Failed is Identity's request

Two MM replies after raw-store Ready, both `provider_status = 5` / `gva = length = 0` /
`attachment_count = 0` (canonical Failed shape for `MmSystemMemoryReply::decode`):

- 95.714 s after publish-4
- 95.758 s after publish-5

The observer labelled both `predicted_requester_root_by_boot_order = package` because
`ready_failed_roots_so_far` was still empty. Package does **not** retry `CapacityExceeded`
(only `Pending`; host test `mm_pending_retries_…`). One Package acquire cannot produce two
Failed replies. The second Failed is Identity's own `AcquireBulkBufferWindow`.

### Remaining arms that produce 6

`close` is issued **before** `decode`, and `if close.is_err() { return NonCanonicalSuccess }`
swallows the envelope — including a canonical Failed that would have been 14. Host test
`mm_pending_retries_same_request_and_deadline_but_close_failure_prevents_retry` records this:
close `Kernel(OperationDenied)` → `NonCanonicalSuccess`, events stop at `"close"`. Any close
error, not just OperationDenied, takes this arm (`expect_empty` also maps non-`[0,0,0]` to
`NonCanonicalSuccess`).

Package ReadyFailed 14 at 95.825 s sits **between** Identity's MM Failed (95.758 s) and
Identity ReadyFailed 6 (95.875 s). That is the window in which Identity is in
`wait` / `take_result` / `close`. A peer terminal can make close or wait non-canonical without
Identity ever mapping the Failed envelope to 14.

Other NonCanonicalSuccess arms in the same function, not distinguished by this cut:

- `take_terminal`: wait words failing `IpcWaitResult` mask; wait Kernel status other than
  timeout; cancel / grace / take_result / envelope decode
- `decode` `NonCanonicalReply` if the take_result envelope is not the Failed shape
  `reply_commit` registers showed (disfavoured: those registers were `[0,0]`, attachment 0,
  provider 5)

Timeout is **not** 6 if close succeeds. Wrong-GVA Success is NonCanonicalSuccess in
`mm_rejects_wrong_owner_window_and_provider_denial_after_closing_invocation`, but MM
committed Failed, not Success.

### Limits

This cut does not add close / wait / take_result breakpoints, so it does not name `close.is_err()`
versus `take_terminal` versus `decode`. Identity 6 may be a consequence of Package's 14, not a
second independent views-full. `MAX_LAYOUT_MAPPINGS` is still the production decision and is
not taken here. CryptoReady unobserved. 180 s unused. 5.7 stays `[ ]`. No commit.

## 290. Raise MAX_LAYOUT_MAPPINGS 8→16 (2026-09-15)

Date: 2026-09-15. Architecture decision for the C4 views-full stall. Implementation is a
separate coder slice. 5.7 stays `[ ]` until a new kernel ELF is observed in guest.

### Why this is not a new protocol

`lifecycle.rs` already labels `MAX_LAYOUT_MAPPINGS` as an implementation parameter, not Native
ABI. C4 already requires Package, Identity, Credential and assembler to
`AcquireBulkBufferWindow` against raw-store. `publish_bulk_buffer_window` already installs a
provider-side custody latent view (`preflight_custody_latent_view_install`). Boot-wired occupied
prefix is never uninstalled (`AddressSpaceFaultSlot::is_boot_wired_view`). Guest evidence
(§287–§288): raw-store arrives with 8/8 boot mappings (`MAX_ROOT_IMAGE_MAPPINGS = 8`), so the
first Package publish is the ninth view and returns `ResourceExhausted`.

The protocol is already decided. The table is too small for that protocol.

### Count

raw-store boot-wired mappings: 8 (ELF PT_LOAD 6 + startup + 64 KiB stack).
C4 client windows on that provider (profile `ROOT_7/8/9/10_BULK`, owner of the *client* window;
each publish still allocates a distinct provider latent view):

| client | bulk profiles |
|---|---|
| package (root 7) | 1 |
| identity (root 8) | 1 |
| credential (root 9) | 2 |
| assembler (root 10) | 3 |

Peak concurrent provider views if none are revoked: 8 + 7 = 15. Choose 16 (one spare).
Do **not** raise to `MM_LAYOUT_REGIONS_PER_ROOT` (8+32=40): that is MM's reservation
namespace, not the kernel view table.

Size: `KernelMappingView` occupied stride is 0x80. Extra 8 slots × 14 production AS ≈ 14 KiB
in `FaultDispatchAuthority`. Acceptable.

### Chosen option (was §288 option 1)

Change `pub const MAX_LAYOUT_MAPPINGS: usize = 8` to `16` in
`crates/sos-kernel/src/lifecycle.rs`. Keep `MAX_ROOT_IMAGE_MAPPINGS = 8`. Do not change
publish, MM, raw-store ELF, profile, epoch, launch window, or the signed raw.

Rejected here:

2. Skip the provider latent view — new custody identity rule, not this cut.
3. Shrink raw-store boot mappings — fights the 256-page ObjectPut staging ELF.

### Host implementation (reviewed)

`MAX_LAYOUT_MAPPINGS = 16` in `lifecycle.rs`. `MAX_ROOT_IMAGE_MAPPINGS` remains 8.
`fault.rs` tests keep `FaultAuthority = FaultDispatchAuthority<4, 2, 8>` and add
`custody_latent_install_admits_boot_wired_prefix_and_exhausts_at_layout_ceiling` on a
separate `VIEWS = MAX_LAYOUT_MAPPINGS` alias: 8 BootWired views + first custody latent
succeeds; the 17th returns `ResourceExhausted`. Independently re-run: pass.
`boot_generation.rs` test fixtures follow the production ceiling via `TestFaultAuthority`
(test-only; 44 call sites). No protocol/image/profile change.

### What this does not prove

Host tests cannot prove 5.7. Identity `Memory/6` may still fail after Package's 14 is gone.
CryptoReady, Credential, assembler, empty-store catalog remain unobserved. No commit.
5.7 stays `[ ]`.

Rebuilt kernel ELF only (same signed raw `3dc4260c…`, 96 MiB):
- before `c52e75f4…` 2432056 B
- after  `6bf2d158caa39207f416b9afce2f41658cd323b3be10b301443eb783a78e10c8` 2436352 B
  (`target/scriptos-rv64/release/sos-kernel-formal-c3`, features `formal-c3,c4-memory-import`,
  nightly-2026-07-20, `targets/scriptos-rv64.json`). Guest not yet observed.

## 292. Layout16 kernel is not in the signed raw (2026-09-15)

Date: 2026-09-15. Revises the §290 isolation constraint "do not rebuild the signed raw".
5.7 stays `[ ]`.

### What was observed

QEMU `-kernel` is HiveBase `boot-formal-c3` (`29a1094e…`). The SoS kernel is boot-bundle
object 45 (`SOSKERN1` plan at raw offset `0x322e00`, `C4_KERNEL_IMAGE_OBJECT_INDEX = 45`).
The epoch-7/120s signed raw still records `kernel_revision_digest = ca02c475…`. Recomputing
`BLAKE3("ScriptOS KernelElfPageTemplate v1\0" ‖ stack=0x10000 ‖ page_table=0x40000 ‖ ELF)`
over host ELF `6bf2d158…` yields `08f8e58b…`. The new ELF's Ready-handler and deadline-gate
windows occur **0** times in the raw and in a whole-RX guest probe (entry stub matches; gate
does not).

layout16 first/second/UART-only therefore ran the **old** bundled kernel (`c52e75f4…`).
UART-only and second both reached RecoverOpen `8dfde2df…` — that is the old kernel's disk
work, not a layout16 result. Second's "LaunchAuthority deadline rejected" is a false stop:
guest bytes at the armed offset were `52950c61`, expected `6376e500`; `now_seconds=0.0` /
`ceiling_seconds=0.122` were registers at the wrong instruction.

### Decision

The §290 "same signed raw" isolation is unsatisfiable for guest proof of `MAX_LAYOUT_MAPPINGS=16`.
Rebuild a **new** signed raw that embeds kernel `6bf2d158…`, using the existing
`build-c3-raw-image` producer:

- keep the eleven Native ELFs, HS, firmware, `qemu-virt-m1-profile.rs`, epoch 7, 120 s window,
  and the epoch-6 boot signing key;
- do **not** overwrite `target/c4-epoch7-120s/formal-c3.raw` (`3dc4260c…`);
- do **not** regenerate the Native checked profile unless the producer rejects the existing
  one (kernel size is objects 44/45, not a Native root mapping);
- do **not** rebuild HS (it hashes `kernel_revision_digest` from the plan, not a baked ELF).

Guest observation of the new raw is a later slice. Do not tick 5.7 from this decision.

### Limits

No new raw has been produced yet. CryptoReady still unobserved. Identity Memory/6 may remain
after Package 14 is gone. 180 s unused. No commit.

## 293. Layout16 guest: Memory/14 gone, Package Heap/15 (2026-09-15)

Date: 2026-09-15. Guest observation of kernel `6bf2d158…` inside new signed raw `de464f53…`.
5.7 stays `[ ]`.

### What ran

QEMU virt + HS `boot-formal-c3` + private copy of
`target/review-2026-09-15/c4-epoch7-120s-layout16-raw/formal-c3.raw`.
Evidence: `target/review-2026-09-15/c4-epoch7-120s-layout16-guest/`, deciding tag **third**.
First kernel-SATP stop: Ready-handler 32 B and gate `6376e500` match the layout16 ELF.

UART-only control (no GDB) on another copy ended at the **same** disk hash as the GDB runs.

### Ready / ReadyFailed

| root | result |
|---|---|
| pm, mm, audit, block, rng, entropy, raw-store | Ready Success `[0,0,0,0]`, exact frozen Native text |
| package | ReadyFailed **Heap / ProcessExiting=15** `cd84b16c3b4b008d4fe7056de9538cd9696ea102b68dececce5d41b0913b4987` |
| identity, credential, assembler | neither Ready nor ReadyFailed |

Package **Memory/14 `c1f88bf2…` did not recur.** `MAX_LAYOUT_MAPPINGS=16` cleared that stall.

Sequence after raw-store Ready: two `ProcessExitDeclare [2, 22, 32]` =
`TrapCall::process_exit_declare(WrongState, RuntimeState)` from raw-store
`fail_after_ready` (a post-Ready reply commit that is not DeadlineExceeded/Cancelled/
StaleHandle/AlreadyCompleted); then Package Heap/15; then PM `[2, 16, 6]`
ProviderDead/PermitTerminal; then `generation-terminal-idle`. Identity never starts.

Package `Stage::Heap` maps `bootstrap_heap::allocate_zeroed_with` kernel errors through
`kernel_call_failure_status` — ProcessExiting is that arm, not `AnonymousMemory::new`
(that arm is InvalidDescriptor).

### Disk / window / CryptoReady

- Pristine new raw `de464f53…` unchanged. Frozen epoch-7 raw `3dc4260c…` unchanged.
- After-run disk `ad01b0197a79af7f200932e70e9d376ee1530fbaf10dfb8d12b3296ed1c293b5`
  (RecoveredOpen), identical with and without GDB. Old-kernel RecoverOpen `8dfde2df…`
  did not appear.
- Launch ceiling ~149.65 s, ~62 s remaining at idle. 120 s is not the constraint.
- CryptoReady: 0 fault-key replies. 180 s unused. No commit.

### Limits

Does not prove 5.7. Does not name *which* post-Ready raw-store reply failed.
Identity Memory/6 is unobserved (generation ended first), not disproven.
No production change in this slice.

## 294. First raw-store request: describe DE then reply_commit StalePermit (2026-09-15)

Date: 2026-09-15. Observation only on kernel `6bf2d158…` inside signed raw `de464f53…`.
5.7 stays `[ ]`. No production change.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-layout16-rawstore-serve/`, deciding tag **third**.
Hardware BPs on `serve()` invoke returns, armed only after raw-store Ready.
Guest `fail_after_ready` first 8 bytes and kernel Ready/gate bytes matched the ELFs.

### Sequence (tag third)

| step | host s | result |
|---|---|---|
| raw-store Ready | ~64.72 | Success `[0,0,0,0]`, text `b6d618d8…` |
| wait_endpoint_request | 66.797 | Ok |
| endpoint_receive | 66.804 | Ok, envelope 208 B |
| describe_runtime_buffer (`buffer_describe_local_window`) | 66.806 | Err **DeadlineExceeded=8** (tolerated here → provider `Cancelled`) |
| raw_store_reply_commit | 66.808 | Err **StalePermit=17** (`error_tag_word=0x1100000000`) |
| fail_after_ready | 66.810 | `ra = text_base+0x12370` (serve cold block). Declares `[2,22,32]` |

`finish_raw_store_reply` tolerates only DeadlineExceeded / Cancelled / StaleHandle / AlreadyCompleted
on the commit itself. StalePermit is not in that set, so this is the `Err(_) => fail_after_ready()`
arm. Grant deadline maps to DeadlineExceeded, not StalePermit (`ipc_core::map_grant_use_error`),
so 17 is a reply-handle / snapshot / revocation mismatch after the helper already observed 8.

Tag first: same commit StalePermit; observer then NameError'd on ProcessExit (non-deciding).
Tag second: `fail_after_ready` from `describe_runtime_buffer` (`ra=+0x69c2`) with
OperationDenied, because describe was not armed; non-deciding.

### Unchanged from §293

Seven Ready. Package ReadyFailed Heap/15 `cd84b16c…` (cascade). Identity/Credential/assembler
never start. Disk `ad01b019…` (RecoveredOpen). Frozen `3dc4260c…` untouched. CryptoReady 0.
120 s not the constraint.

### Limits

Does not prove 5.7. Envelope `operation` and `deadline` (header +16 / +28 / +32) were not
read against the receive-path `clock_now`. Host 1.92 s from Ready to first wait-Ok is not
guest ticks (`RAW_STORE_RECEIVE_WINDOW_TICKS = 1_000_000`). No production change, no commit.

## 295. DescribeSession still had 3.6 ms at Receive (2026-09-15)

Date: 2026-09-15. Observation only. 5.7 stays `[ ]`.

### What ran

`target/review-2026-09-15/c4-epoch7-120s-layout16-envelope-deadline/`, deciding tag **third**.
Same hardware serve BPs as §294, plus `memory()` of `RECEIVE_BYTES` (ELF `0x790c0`,
guest `text_base+0x790c0`) only after Receive Ok. Header revision 2 matched.
Tags `deadline` (Identity Recovery/WrongState, Receive WouldBlock) and `second`
(Package Heap/14, never Receive) are non-deciding.

### Envelope vs now (guest ticks, epoch 1)

| word | value |
|---|---|
| operation | **1 DescribeSession** |
| envelope.deadline.ticks | 698,459,720 |
| receive-path clock_now ticks | 698,423,590 |
| remaining | **+36,130 ticks = +3.613 ms** |
| already_expired | **false** |

Then the same §294 death: describe DeadlineExceeded → reply_commit StalePermit →
`fail_after_ready` `[2,22,32]`. Package Heap/15 `cd84b16c…`. Disk `ad01b019…`.
Frozen `3dc4260c…` untouched.

### What this rules out

The invocation was **not** already past deadline when raw-store received it.
`DeadlineExceeded` is produced on `buffer_describe_local_window` using that remaining
3.6 ms; the 9 ms of host time between Receive return and describe is enough to burn it
(guest clock ≈ realtime here). `finish_raw_store_reply` then dies because StalePermit
is not in `{DeadlineExceeded, Cancelled, StaleHandle, AlreadyCompleted}`.

Grant deadline maps to DeadlineExceeded (`ipc_core::map_grant_use_error`), so 17 is
not "the clock said no"; it is a reply-handle / snapshot mismatch after the helper
already expired the invocation.

By-product: one `wait_endpoint_request` with a 1_000_000-tick window returned Ok after
1.883 s of guest ticks (readiness wake, wait deadline not cutting the park). That is
not this slice's production change.

### Decision (this cut)

Do **not** widen `PACKAGE_CALL_DEADLINE_TICKS` / invent per-root refresh.
Do **not** blanket-tolerate StalePermit on every reply.
Next production question is the kernel reply-commit arm that returns StalePermit
after the invocation is already DeadlineExceeded; the tolerated set already includes
that family. No production change in this slice.

### Limits

Does not prove 5.7. Does not name the exact kernel StalePermit arm. CryptoReady 0.
Identity/Credential/assembler still never start. No commit.

## 296. Reply StalePermit arms named; commit not reproduced (2026-09-15)

Date: 2026-09-15. Observation only. 5.7 stays `[ ]`.

### Arm map (ELF of kernel `6bf2d158…`)

`formal_handle_provider_capability_reply` at `0xea756`. Four mutually exclusive Err tails:

| arm | offset | status | meaning |
|---|---|---|---|
| 1 preflight | `0xea86a` | **s4** | `preflight_formal_active_provider_reply_into` |
| 2 bulk | `0xea894` | **s8** | `prepare_reply_bulk_terminal_in_place` |
| 3 `!current_is_exact` | `0xea9b6` | literal **`li a0, 0x11`** | trap-entry identity no longer exact |
| 4 revalidate | `0xea9f6` | **s0** | `revalidate_formal_active_provider_reply` |

Fifth `Err` tail `0xea9d4` is wake-batch preflight, not one of the four.

Host test: `prepare_reply` after deadline is **Ok** with `invocation_status=DeadlineExceeded`.
Grant DE maps to 8, which `finish_raw_store_reply` already tolerates. 17 is not the clock.

### What ran

`target/review-2026-09-15/c4-epoch7-120s-layout16-reply-stale/`. Independently: **0** describe
invokes, **0** user-mode `raw_store_reply_commit`, **0** stops on raw-store satp
`0x8000600000047ce8`, **0** status 17. Arm 1 fired on other roots with **s4=8** (ASID 2/4/5).
Early tags armed at HS entry; debugger tax produced raw-store AnchorRead/ReservedPrefixRead/14.
Later tags armed after raw-store Ready and skipped non-ASID-6 / non-17; still no §294 shape
(Package Heap/14 `42b2349a…`, Identity Memory/8, Identity Recovery, raw-store bootstrap 14).

Frozen `3dc4260c…` and signed `de464f53…` unchanged.

### Decision (this cut)

Do not guess which arm mints 17. Do not widen deadlines. Do not tolerate StalePermit.
Next observer: keep the §294/§295 serve arms, and **insert the four kernel arms only after
user-mode describe returns DeadlineExceeded**, then continue into the commit. Boot carries
zero reply-handler tax. No production change.

### Limits

Does not prove 5.7. Does not name the StalePermit arm. No commit.

## 297. Deferred reply arms: abort at describe; Identity Recovery fork (2026-09-15)

Date: 2026-09-15. Observation only. 5.7 stays `[ ]`.

### What ran

`target/review-2026-09-15/c4-epoch7-120s-layout16-reply-after-describe/`. Independently:

| tag | shape |
|---|---|
| first, third, fourth, fifth | 7 Ready; Identity ReadyFailed Recovery/WrongState digest `0ff599933d50049b0f46d85994ecf56c79a87900c9cf1eb2b5a632cf72b42751` |
| **second** | wait Ok, receive Ok, **describe DeadlineExceeded** @67.341s, satp `0x8000600000047ce8`; **aborted before commit** |

`kernel_base = 0x47b3f000` is correct: Ready PC `0x47c23a54` − `0xe4a54`. First kernel-SATP image check matched the layout16 ELF. The abort was `MemoryError` reading kernel VAs (`0xea86a`…) **through user SATP**. Hardware BPs do not need that read. No arm was inserted. No user-mode `reply_commit`. Disk `ad01b019…`. Frozen `3dc4260c…` and signed `de464f53…` unchanged.

### Identity Recovery/WrongState (static)

`crates/system-services/src/bin/identity.rs` `fail(Stage::Recovery, …)` hashes
`b"ScriptOS Identity Failure v1\0" ‖ u32le(5) ‖ u32le(22)`. Independently recomputed:
`0ff599933d50049b0f46d85994ecf56c79a87900c9cf1eb2b5a632cf72b42751`. Status 22 is the `_` arm:
`identity_raw::recover` error is **not** `RecoveryError::Source(ReadError::Kernel(_))`.
Remaining: `Body` / `Provider(status)` / `Protocol` / `History` / `ObjectBinding`.
Empty-library recover should be DescribeSession Success + ReadRef NotFound; this catch-all
does not name which. UART-only / §293 still die at Package Heap/15 with Identity never started,
so this fork is debugger-frequent, not the no-GDB 5.7 death.

### Decision (this cut)

Do not guess the StalePermit arm from the abort. Do not treat Identity Recovery as UART-only
fact. Do not widen deadlines. Do not change production.
Next observer: same deferred arming, **no `memory()` of kernel VAs at the describe stop**,
insert hardware BPs at `kernel_base + offset`, continue into commit. Cap 3 tags. Confirm
guest bytes only after a kernel-SATP arm stop.

### Limits

Does not prove 5.7. Does not name the StalePermit arm. Identity WrongState variant unpinned.
No commit.

## 298. Reply StalePermit is preflight arm `0xea86a` / s4=17 (2026-09-15)

Date: 2026-09-15. Observation only. 5.7 stays `[ ]`.

### Deciding tag

`target/review-2026-09-15/c4-epoch7-120s-layout16-reply-arm-live/` tag **second**.
Independently from `observations-rawstore-serve-second.json`, not SUMMARY.

| t (s) | site | fact |
|---|---|---|
| 68.803 | describe `0x6950` | Err **DeadlineExceeded=8**, satp `0x8000600000047ce8` |
| 68.805 | arm insert | five hardware BPs at `kernel_base 0x47b3f000 + offset`; **no** kernel VA read on user SATP |
| 68.810 | **preflight Err `0xea86a`** | pc `0x47c2986a`, **s4=17**, a0=17, guest `9720ffff` = ELF file_off `0xeb86a`, window=true |
| 68.811 | user-mode `reply_commit` | Err **StalePermit**, `error_tag_word=0x1100000000` |
| 68.813 | `fail_after_ready` | then `[2,22,32]` raw-store @68.821 |
| 68.855 | Package ReadyFailed | Heap / ProcessExiting=15 `cd84b16c…` |

bulk `0xea894`, `!current_is_exact` `0xea9b6`, revalidate `0xea9f6`, wake-batch `0xea9d4`: **zero** stops.
first tag: Identity Recovery/WrongState `0ff59993…` (fork). Disk both tags `ad01b019…`.
Frozen `3dc4260c…` and signed `de464f53…` unchanged. Kernel image/gate bytes matched.

### What this is not

Not wait/receive. Not envelope already expired (§295). Not grant-map `DeadlineExceeded` (that is 8).
Not bulk / trap-identity / revalidate. Host `ipc_core` prepare/commit after deadline is
**DeadlineExceeded**, not 17 — formal preflight took a StalePermit return the host IPC test does not.

`preflight_formal_active_provider_reply_into` has several `return Err(StalePermit)` (generation
mismatch, role/issuer mismatch, missing blueprint slot, …). This slice names the **function**,
not the line.

### Decision (this cut)

Do not widen `PACKAGE_CALL_DEADLINE`. Do not blanket-tolerate StalePermit on reply commit.
Do not change production. Next: which `return Err(StalePermit)` inside that preflight fires
on this DescribeSession commit after describe already expired the invocation.

### Limits

Does not prove 5.7. CryptoReady 0. Identity/Credential/assembler still never Ready on this
shape. No commit.

## 299. StalePermit is `preflight_borrowed_request_attachment` (2026-09-15)

Date: 2026-09-15. Observation only. 5.7 stays `[ ]`.

### Deciding tags

`target/review-2026-09-15/c4-epoch7-120s-layout16-preflight-stale-line/`.
Independently from `observations-rawstore-serve-{first,second}.json`, not SUMMARY.

| tag | window |
|---|---|
| first | describe DE 68.979 → `0x9aff2` 68.987 → epilogue `0x9a4ce` s5=17 68.989 (`ra=0x47bda04a` = `kernel_base+0x9b04a`) → `0xea86a` s4=17 → commit 17 |
| **second** | describe DE 65.513 → `0x9aff2` 65.521 → **`0x9b046` 65.522** → epilogue s5=17 65.524 (`ra` same) → `0xea86a` s4=17 → commit 17 |

Both: 7 Ready; `[2,22,32]`; Package Heap/15 `cd84b16c…`; disk `ad01b019…`;
satp `0x8000600000047ce8`; guest bytes match ELF; no kernel VA read at describe.
`0x9b19a` / `0x9b066` / `0x9af64`: **zero** stops.

### Why this is the attachment `?`, not the four named sites

ELF after `bulk_buffer_for_invocation` `0x9aff2`:

- Err tag `0xFFFF` → epilogue with s5 = callee status. Callee writes only
  `InvalidHandle=2` or `OperationDenied=7`. User-mode status was **17**, so not this arm.
- tag 0 (`Ok(None)`) → `0x9b19a` `c.li s5, 17`. Did not fire.
- `Ok(Some)` → `preflight_borrowed_request_attachment` `0x9b046`. Err join
  `0x9a5b2: lw s5, 0x574(sp); j 0x9a4ce`. Source (`capability.rs:2826`) returns
  **StalePermit** on mismatched/missing published Borrow slot.
- `0x9b066` (`c.li s5, 17` after `formal_service_bulk_rights`) is after a successful
  attachment. Did not fire. `prepare_reply_attempt_into` `0x9af64` is after the C4 block.

Tag second stopped **on** `0x9b046` (bytes `e780e08c`). Next armed stop is the epilogue
with s5=17. That is the mint.

### Structural mismatch (not a production change)

Host `ipc_core` prepare/commit after deadline is **DeadlineExceeded** (raw-store
tolerates 8). Guest formal preflight, for a still-Pending C4 provider invocation with
one attachment, re-proves the Borrow slot **before** `prepare_reply`. Describe already
returned 8; the grant is gone; attachment preflight returns **17**, which
`finish_raw_store_reply` does not tolerate → `fail_after_ready` `[2,22,32]`.

Do not widen `PACKAGE_CALL_DEADLINE`. Do not blanket-tolerate 17.
Do not change production without authorization.

### Limits

Does not prove 5.7. Does not name which of the four `StalePermit` returns inside
`preflight_borrowed_request_attachment` (mismatch vs empty selection vs handle).
§300 names the empty-selection arm: Occupied after delivery, helper only matches Reserved.
CryptoReady 0. No commit.

## 300. Reply StalePermit is post-Receive Occupied vs Reserved lookup (2026-09-15)

Date: 2026-09-15. Observation + decision. **Stops for authorization.** 5.7 stays `[ ]`.

### Correction of §299

`preflight_borrowed_request_attachment` (`capability.rs:2826`) does **not** inspect
grant deadline or revocation. The comment is explicit: identity facts even when
delivery fails. §299's "grant already expired → 17" is wrong.

### Current vs intended

| Path | Slot at that moment | Helper |
|---|---|---|
| Invoke publish | `Reserved { published: true, Borrow }` | `preflight_borrowed_request_attachment` |
| Formal receive validate | same Reserved | same helper (`validate_formal_bulk_provider_receive`, "before delivery") |
| `commit_bounded_receive` bulk | `commit_request_attachment_delivery` → **`Occupied`** | — |
| Provider `buffer_describe_local_window` | Occupied (`resolve` only sees Occupied) | — |
| C4 reply `is_pending` block | Occupied | **same Reserved-only helper → empty → 17** |
| host `ipc_core::prepare_reply` after deadline | n/a | trap **Ok**, `invocation_status=DeadlineExceeded` |

Guest: Receive **Ok** 208 B then describe DE (call-attempt remaining ticks, before
`resolve`) then reply 17. UART-only is the same `[2,22,32]` / Package Heap/15:
delivery already happened; reply 17 is independent of the 3.6 ms describe window.

Intended after a successful C4 bulk Receive of a still-pending invocation:
reconstruct the delivered Borrow from **Occupied { retention: Borrowed(scope), object }**
(same identity `release_borrows` already uses), then `prepare_reply`. If the
invocation deadline has passed, that prepare returns **DeadlineExceeded** as the
invocation result; the Reply trap itself is success. `finish_raw_store_reply`
already tolerates 8.

### Rejected as the 5.7 fix

- Widen `PACKAGE_CALL_DEADLINE`: describe might succeed; reply would still be 17.
- Blanket-tolerate 17 on reply commit: hides authority-state errors.
- Change raw-store describe deadline independently: does not unblock reply.

### Proposed change (implemented in §301, guest unproven)

Owner: `preflight_borrowed_request_attachment` in `capability.rs`. Also match

`Slot::Occupied { generation, capability }` where `capability.object == object`
and `capability.retention == Retention::Borrowed(scope)`. Duplicate Occupied+Reserved
for the same invocation still fail-closed (existing `selected.is_some()`).

Wait/receive stay on Reserved (pre-delivery). Reply after Receive hits Occupied.
Host test: after `deliver_request_attachments`, the helper must still return the
handle. Guest: first DescribeSession reply is not 17 when the reservation is
Occupied; if the invocation is already due, trap Ok and status 8.

Frozen `3dc4260c…` / signed `de464f53…` unchanged until a new-path raw.

### Limits

Does not prove 5.7. CryptoReady 0. Identity/Credential/assembler still never Ready
on this shape. No commit.

## 301. Occupied Borrow helper landed; host only (2026-09-15)

Date: 2026-09-15. Implementation + independent host review. 5.7 stays `[ ]`.

### Change

`crates/sos-kernel/src/capability.rs` `preflight_borrowed_request_attachment`:
Reserved arm unchanged (any same-invocation non-exact published Borrow → immediate
17, does not fall through). New Occupied arm: `object` + `Borrowed(scope)` with
`scope = borrow_scope_for(invocation)`. Duplicate acceptable slots fail-closed.
Still no deadline/revocation inspection.

Host `borrowed_request_attachment_survives_delivery`: prepare+publish helper Ok;
after `deliver_request_attachments` same RawHandle+rights and `resolve` Ok;
wrong object / empty table / Owned Occupied of same object / two Occupied copies
→ StalePermit. Independent re-run:

`cargo test -p sos-kernel --lib --offline -- borrowed_request_attachment` ok
`cargo test -p sos-kernel --lib --offline -- delegate_consumes_depth_and_borrow` ok

Not changed: `prepare_reply`, `finish_raw_store_reply` tolerate set,
`PACKAGE_CALL_DEADLINE`, `production_runtime.rs`, ipc_core, raw-store, OpenSpec
5.7 box, signed raws.

### Next

Kernel is object 45. Host tests do not move guest. Rebuild formal kernel ELF,
publish a **new-path** signed raw (do not overwrite `3dc4260c…` or `de464f53…`),
UART-only QEMU: first DescribeSession reply must not be 17 from empty Reserved
lookup. If invocation already due, trap Ok + DeadlineExceeded is the contract.

### Limits

Does not prove 5.7. No commit. 180s unused.

## 302. Occupied kernel in new raw; UART-only cannot discriminate 17 (2026-09-15)

Date: 2026-09-15. Guest UART-only of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### Artifacts

| | |
|---|---|
| kernel ELF | `1b2d46914550f825d420ac42f26f252282d3000b42b36cb80412b73fa17ad2b7`, 2436392 B |
| new signed raw | `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-raw/formal-c3.raw` `33dcaaf746c3213e5d724d9ba98183cf970b875accb71f0661488391bbee1c12` |
| plan digest | `4692e5f1c44ef31e6947a889f14cbf83012ad1b3ced92734e29cdc9e741a7be5` |
| frozen | `3dc4260c…` intact |
| layout16 | `de464f53…` intact |
| UART-only copy | `e3623e8fd7a581a7207bc35361e3e143512fe4f7edf4c9f58c195b2765762b11` |

Ready handler still `0xe4a54` (1× new raw, 1× layout16, 0× frozen). Helper call site still `0x9b046`; Occupied function at `0x15f264`. HS/firmware/profile/eleven Native ELFs unchanged. Producer accepted existing profile.

### UART-only

HS entered the authenticated kernel. Kernel is UART-silent. Disk last write ~60 s then idle to 180 s SIGTERM. C4 namespace 32505856 B is **byte-identical** to layout16 death `ad01b019…` and frozen-kernel control `8dfde2df…`. Page `0x2000` (`SOSBCTL1`) differs from death only in two `bundle_digest` fields and CRC32.

Independent check: `run[ns:ns+nslen] == death[ns:ns+nslen]`. Whole-image SHA differs because the bundled kernel differs, not because serve wrote more.

### Reading

UART-only cannot see reply 17 / `[2,22,32]` / Package Heap/15. Same persisted namespace as the §293 death is **not** proof the helper failed, and **not** proof it worked. Discriminator is the first user-mode `raw_store_reply_commit` status on this raw.

### Next

GDB serve observer copied from `c4-epoch7-120s-layout16-rawstore-serve/` (the §294 observer), retargeted to Occupied raw/kernel. Hardware BPs. Do **not** arm kernel reply Err arms. Do **not** `memory()` kernel VA under user SATP. ProcessExit is never a stop. Re-derive offsets from the Occupied ELF (Ready/exit/reply handler still match layout16; confirm). First DescribeSession `raw_store_reply_commit`: 17 = helper still empty; 8 = Occupied Ok then `prepare_reply` DE (raw-store should continue); 0 = full Ok.

### Limits

Does not prove 5.7. No commit. Frozen/layout16 raws not overwritten.

## 303. First reply is DeadlineExceeded=8, not StalePermit=17 (2026-09-15)

Date: 2026-09-15. Guest GDB of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-serve/`.
Deciding tag **second**. Tag **first** kept: describe `OperationDenied=7` (non-tolerated) →
`fail_after_ready` before any commit — same shape as §294 tag second. Hardware BPs only.
No kernel reply Err arms. Occupied kernel `1b2d4691…`, raw `33dcaaf7…`, plan `4692e5f1…`.
`kernel_base=0x47b3f000`. Ready 32 B and gate `6376e500` match Occupied ELF.

Independent read of `observations-occupied-serve-second.json`:

| t | site | result |
|---|---|---|
| 64.246 | wait | Ok |
| 64.254 | receive | Ok, `a2=208` |
| 64.257 | describe `0x6950` | Err **8** DeadlineExceeded, tolerated |
| **64.259** | **`raw_store_reply_commit` `0x12320`** | Err **8** DeadlineExceeded, `error_tag_word=0x800000000`, payload `0x7`, satp `0x8000600000047ce8` |
| 64.273 | receive | WouldBlock=10, tolerated |
| — | fail_after_ready | **0** |
| 65.237 | Package ReadyFailed | Heap / **14** `42b2349ab41af0a1927f407b8e73c67dc57c97c49e53f17ae09c20f791e9ce90` |
| 65.267 | ProcessExit | PM `[2,16,6]` only (no raw-store `[2,22,32]`) |

### Reading

§300/§301 intended Occupied helper Ok then `prepare_reply` DE. Guest matches: reply is 8, not 17.
raw-store continues. Package no longer dies as Heap/15 `cd84b16c…` from the raw-store cascade.

Does **not** prove 5.7: seven Ready, Package Heap/14 ResourceExhausted, Identity/Credential/assembler
never Ready, CryptoReady 0. Disk namespace still matches the death copy (17 never wrote extra).

Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied pristine `33dcaaf7…` unchanged.

### Next

Locate Package Heap stage ResourceExhausted=14 (`42b2349a…`). Do not widen `PACKAGE_CALL_DEADLINE`
as a 5.7 fix: Occupied already unblocked the 17 path; remaining 8 is the decided DE contract.

### Limits

One deciding tag (run-to-run describe 7 vs 8 is documented). No commit. 180s unused.

## 304. Package Heap/14 is HEAP_PROGRESS_LIMIT exhausted (2026-09-15)

Date: 2026-09-15. Guest GDB of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-package-heap/`.
Deciding tag **second**. Tag **first** kept: observer returned at the first
`mm_system_memory_invoke_start` (duplicate HW BP at `0xae8f823a` + re-arm inside
`stop()`); named_arm null; not a Heap/14 answer.

Independent read of `observations-package-heap-second.json` (not the coder summary):

| t | site | fact |
|---|---|---|
| 93.839 | MM start | AcquireBulkBufferWindow **id 1** (Memory stage; op 3) |
| 94.024 | `NativeHeap::new` | Heap after Memory |
| 94.026 | `allocate_zeroed_with` entry | `0x10` |
| 94.029–95.492 | MM start ×13 | **ReserveAnonymous id 2** every time |
| 64 invoke stops | clock / start / wait / take / close | all **Ok**; 13/13/13/13/12 (no 13th close) |
| **95.605** | **`0x1030` loop-exhausted 14** | **`s5==0`**, `s2==0`, `arm_3_confirmed` |
| 95.608 | `fail` | **a0=9 a1=14 a2=0** |
| 95.62 | ReadyFailed | Heap/14 digest `42b2349a…`, satp `0x8000800000047cea` |

s5 at inlined poll (callee-saved): 63, 58, …, 3 then 0. Five `poll_with` Pending
returns per Reserve round (Clock, Start, Wait, Take, Close) × 13 ≈ 64.

`0x101e` / `0x1028` / `0xb8a` / `0xcfc` / `0xd1e` / `0xd58` / `0x103a` / `0x1060`: **0**.
Arms 1, 2, 4 did not fire.

Take envelope bytes were **not** read. Replay of the same Reserve id after take Ok
and close matches `AnonymousMemory` Take: `Reply::Failed(Status::Pending) => {}`
(no `p.reply`, close, replay). `Failed(CapacityExceeded)` would have been arm 2
immediately.

Hardware BPs. Occupied kernel `1b2d4691…`, raw `33dcaaf7…`. Frozen `3dc4260c…` /
layout16 `de464f53…` / Occupied pristine unchanged. Copy `e3623e8f…` (same as §303).

### Reading

Heap/14 is not allocator exhaustion and not a provider CapacityExceeded return.
`allocate_zeroed_with` spent its 64-step budget polling a Reserve that never left
`Failed(Pending)`. Widening `HEAP_PROGRESS_LIMIT` or `PACKAGE_CALL_DEADLINE` would
only wait longer for the same Pending.

§303 already produced Heap/14 with only serve BPs (~1 s after reply 8), so this is
not unique to the 126 package-heap stops.

### Next

Name why MM answers `Failed(Pending)` for Package `ReserveAnonymous` (spec 7×16
4 KiB pages, align 16; request id 2). Do not bump the 64. Decode the TakeResult
envelope on the next observer; do not treat elimination as the envelope.

### Limits

Does not prove 5.7. Seven Ready. Identity/Credential/assembler never Ready.
CryptoReady 0. Envelope Pending is inferred. No commit.

## 305. First ReserveAnonymous take is Reserved, not Failed(Pending) (2026-09-15)

Date: 2026-09-15. Guest GDB of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-mm-pending/`.
Occupied kernel `1b2d4691…`, raw `33dcaaf7…`, MM ELF `71d748d4…`.
`kernel_base=0x47b3f000`. Hardware BPs. No kernel reply Err arms.

Independent read of `observations-mm-pending-second.json` (not the coder summary).
Tag **first** kept: MM sites armed at MM Ready 28.997 s, **0** hits; first take was
the same Reserved payload but decoded with request-enum 4 instead of wire
`OperationId` 5 (`RESERVE_ANONYMOUS`); Identity Memory/8 `924d74d1…`. Non-deciding
for the MM arm (Pending never occurred).

Tag **second** (late-arm MM sites only after Package ReserveAnonymous id 2 constructor):

| t | fact |
|---|---|
| 84.758 | AcquireBulkBufferWindow id 1 (Memory) |
| 84.943 | ReserveAnonymous **id 2** constructor; five MM Pending sites armed |
| **85.164** | Take envelope **Reserved** `{reservation=0x100000007, gva=0x88ce0000}`; transport 0, provider Success |
| 85.176 | CommitAnonymous id 3 constructor |
| — | MM `0x3bea` / `0x3c52` / `0x3d9c` / `0x3da0` / `0x3e2c` | **0** |
| — | Package `fail` / `0x1030` | **0** |
| 85.205 | Identity ReadyFailed Recovery / WrongState=22 `0ff599933d50049b0f46d85994ecf56c79a87900c9cf1eb2b5a632cf72b42751` |
| 85.232 | PM `[2,16,6]` only |
| 86.852 | generation-terminal-idle |

Copy after `e3623e8f…`. Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied
pristine `33dcaaf7…` unchanged.

Unauthorized tag **third** (keep, do not treat as the Occupied production path):
first take of ReserveAnonymous id 2 is **`Failed(Pending)`** (transport 0,
provider Pending, inline `[0,0]`); constructor then replayed id 2 once; MM five
sites still **0** hits (armed 2 ms after the constructor, after the first
`progress_anonymous_operation` can already have returned); Identity
Recovery/WrongState `0ff59993…` still ended the generation. Package `fail` /
`0x1030` still 0. Same disk copy `e3623e8f…`.

### Reading

`AnonymousMemory` only replays the same Reserve id after take Ok+close when the
reply is `Failed(Pending)`. Tag **second** take is **Reserved**; tag **third**
take is **Failed(Pending)** with no named MM predecessor because late-arm lost
the first progress. MM's merge store `0x3da0` was never observed live.

§304's 13× Reserve + arm 3 is the package-heap observer: 64 `poll_with` invoke
stops burn `PACKAGE_CALL_DEADLINE_TICKS` (0.1 s) so MM's kernel Prepare/Commit
maps DE/WouldBlock/… to Failed(Pending). Do **not** bump `HEAP_PROGRESS_LIMIT`
or the call window as a 5.7 fix.

§303 Heap/14 with only raw-store serve BPs is still a separate death shape
(serve tax on the provider, not 64 Package invoke stops). This slice does not
re-run that light serve path.

Static ELF (Occupied MM `71d748d4…`): `handle_anonymous_admission` @`0x718`
(size 5462) **inlines** `progress_anonymous_operation`; Failed(Pending) merge
store is `0x1934` (`li a0,1; slli 0x22; addi a1,a0,6; sd a1,0(a0)`), bitmask
`0x386700` at `0x1922`. Standalone `progress_anonymous_operation` @`0x3a08`
serves `progress_pending_anonymous` retries. First Reserve admission therefore
cannot hit `0x3da0`. Tag third's Pending envelope with 0 hits on the standalone
copy is consistent with this, not a proof of which inlined predecessor fired.

Identity Recovery/WrongState `0ff59993…` is the previously documented fork
(debugger / race). Credential/assembler never start. CryptoReady 0.

### Next

Light Occupied GDB: Ready / ReadyFailed / idle / ProcessExit-continue **only**.
No Package take, no MM `progress_anonymous_operation` sites, no raw-store serve
arms. Name the production-shaped death after Occupied reply 8 (Package Heap/14
vs Identity Recovery vs other). Do not invent I/O batching or deadline refresh.

### Limits

Does not prove 5.7. Seven Ready. Envelope Pending **refuted** on the late-arm
run, not on UART-only. No commit. 180s unused.

## 306. Light Occupied death is still Package Heap/15 after fail_after_ready (2026-09-15)

Date: 2026-09-15. Guest GDB of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-light-death/`.
Occupied kernel `1b2d4691…`, raw `33dcaaf7…`, `kernel_base=0x47b3f000`.
Hardware BPs **kernel only**: Ready `0xe4a54`, ReadyFailed `0xe2772`,
ProcessExit `0xe2718` (continue), gate `0x6eb26` `6376e500`, idle `0x53c`.
No Package / MM / raw-store user PCs. No `0xea86a` family. trap/restore 0.
`package_mm_rawstore_user_mode_breakpoints_installed` false. debugger_stops 20.

Independent read of `observations-light-death-first.json` (not coder prose):

| t | fact |
|---|---|
| 61.024 | seven Ready: pm/mm/audit/block/rng/entropy/raw-store |
| **62.463** | raw-store ASID 6 ProcessExitDeclare **`[2, 22, 32]`** (`fail_after_ready` WrongState RuntimeState) |
| **62.493** | first ReadyFailed: Package Heap/**15** ProcessExiting `cd84b16c3b4b008d4fe7056de9538cd9696ea102b68dececce5d41b0913b4987` satp `0x8000800000047cea` ASID 8 user_pc `0xae8f8aa4` |
| 62.506 | PM `[2, 16, 6]` |
| 63.558 | generation-terminal-idle |

Copy `e3623e8f…`. Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied pristine
`33dcaaf7…` unchanged.

### Reading

This is the **§293/§294 death shape**, not §303.

`fail_after_ready` runs when a post-Ready raw-store invoke status is not in
{Ok, DeadlineExceeded, Cancelled, StaleHandle, AlreadyCompleted}. §303's first
`raw_store_reply_commit` **DE=8** (tolerated, serve continued, Package Heap/14)
required wait/receive/describe/commit user BPs. Those BPs converted the first
reply into tolerated 8 (describe already DE). Without them, Occupied production
still takes `fail_after_ready` ~1.4 s after raw-store Ready.

Occupied-Borrow helper is **not** guest-proven on the un-taxed path. Host tests
and the taxed serve observer are not this death.

Do not bump `PACKAGE_CALL_DEADLINE` / `HEAP_PROGRESS_LIMIT`. Do not treat §303
Heap/14 as Occupied production.

### Next

After raw-store Ready, arm **one** user BP: `raw_store_reply_commit` @`0x12320`,
continue unless satp ASID 6. Record the first commit KernelStatus (17 vs 7 vs
other), then continue to ReadyFailed. No describe/wait/receive extra arms if
commit alone is enough. Same Occupied raw. Cap 3.

### Limits

Does not prove 5.7. Seven Ready. Identity/Credential/assembler never Ready.
CryptoReady 0. First reply status **not** read on this light run. No commit.

## 307. Occupied production never reaches raw_store_reply_commit (2026-09-15)

Date: 2026-09-15. Guest GDB of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-prod-commit/`.
Occupied kernel `1b2d4691…`, raw `33dcaaf7…`, raw-store ELF
`4b780304c0945929be20a5b15383bcd3e758d9497cbb8c6dd8832b2df43a17cb`.
`kernel_base=0x47b3f000`. Hardware BPs. No wait/receive/describe. No `0xea86a`.

Independent read of `observations-prod-commit-first.json`:

| t | fact |
|---|---|
| 61.530 | seven Ready; text_base `0x87759000` from Ready user PC `0x8776effa` |
| 61.531 | **only** user BP: `0x8776b320` = `0x12320` (`c.beqz a0, 0x12334`) ASID 6 |
| — | first_commit **null**; commit_record_count **0**; other-ASID **0** |
| 63.035 | raw-store `[2, 22, 32]` |
| 63.064 | Package Heap/15 `cd84b16c…` |
| 64.154 | generation-terminal-idle |

Copy after `e3623e8f…`. Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied
pristine `33dcaaf7…` unchanged.

### Reading

Production Occupied dies in `fail_after_ready` **without** executing
`raw_store_reply_commit`'s Result at `0x12320`. Occupied-Borrow helper
(`preflight_borrowed_request_attachment` Occupied arm) is not on this path.
§303's first commit DE=8 required describe/wait/receive tax.

ELF: `describe_runtime_buffer` @`0x6908`. Invoke Result @`0x6950`. Tolerates
only DeadlineExceeded=8, Cancelled=9, ClockEpochMismatch=19. **OperationDenied=7**
falls through to `0x69ba` `fail_after_ready`. §303 tag first already showed
describe 7 → fail_after_ready, no commit. That is now the production-shaped
candidate, not StalePermit=17.

### Next

After raw-store Ready, arm **two** user sites (ASID 6 only): describe Result
`0x6950` (status at `0x48(sp)`) and `fail_after_ready` `0x3e4a` (ra; describe
caller returns `0x69c2`). No wait/receive/commit/`0xea86a`. Do not bump
`PACKAGE_CALL_DEADLINE`.

### Limits

Does not prove 5.7. Describe status not live-read here. No commit. 180s unused.

## 308. Occupied production describe is OperationDenied=7 (2026-09-15)

Date: 2026-09-15. Guest GDB of Occupied-Borrow kernel. 5.7 stays `[ ]`.

### What ran

Evidence: `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-describe-fail/`.
Occupied kernel `1b2d4691…`, raw `33dcaaf7…`, raw-store ELF `4b780304…`.
`kernel_base=0x47b3f000`, raw-store text `0x87759000`. Hardware BPs.
No wait/receive/commit/`0xea86a`.

Independent read of `observations-describe-fail-second.json`:

| t | fact |
|---|---|
| 63.883 | describe `0x6950` + `fail_after_ready` `0x3e4a` armed after raw-store Ready |
| **65.491** | describe Result `0x8775f950` ASID 6. tag Err. u64 `0x48(sp)=0x700000000` → Kernel + **status 7 OperationDenied**. Guest window = ELF `e7804069…`. Not in {8,9,19}. |
| **65.493** | `fail_after_ready` `0x8775ce4a`. **ra=`0x8775f9c2`** = text+`0x69c2` (describe). Guest window = ELF. |
| 65.495 | raw-store `[2, 22, 32]` |
| 65.524 | Package Heap/15 `cd84b16c…` |

Tag **first** (keep): 0 describe/fail hits; Package Heap/14 `42b2349a…`; no `[2,22,32]`. Debugger tax, same family as §303 Heap/14.

Copy `e3623e8f…`. Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied pristine unchanged.

### Reading

Production Occupied `fail_after_ready` is **`describe_runtime_buffer` rejecting OperationDenied=7**, not `raw_store_reply_commit` StalePermit=17. Occupied-Borrow helper never runs on this path.

`route_buffer_describe_local_window` maps grant `RightsDenied | BudgetExceeded | Revoked` to OperationDenied, and may also get 7 from `describe_local_bulk_buffer`. DeadlineExceeded would have been 8 (tolerated).

Do not bump `PACKAGE_CALL_DEADLINE`. Do not treat §301 helper as the remaining 5.7 fix.

### Next

Name which OperationDenied arm fires for this first post-Ready DescribeLocalWindow (grant vs bulk-window). Source first; one GDB site only if source is not unique.

### Limits

Does not prove 5.7. Seven Ready. Identity/Credential/assembler never Ready.
CryptoReady 0. Grant vs window not named live. No commit.

## 309. DescribeLocalWindow 7 is grant BudgetExceeded (2026-09-15)

Date: 2026-09-15. Source of Occupied production path. No new guest GDB. 5.7 stays `[ ]`.

### What was asked

§308: first post-Ready describe is OperationDenied=7 → `fail_after_ready`. Name grant vs
`describe_local_bulk_buffer` (provider mismatch). Source first; GDB only if not unique.

### Route order (`lifecycle.rs` `route_buffer_describe_local_window`)

1. shape / epoch / **route deadline** (8, tolerated by raw-store)
2. `table.resolve(..., BUFFER_READ)` — missing READ is 7
3. `grant.permits(BUFFER_READ, now, **1**, revocation)` — Revoked / RightsDenied /
   DeadlineExceeded / **BudgetExceeded**; last three of those map via `map_grant_use_error`
   (RightsDenied/Budget/Revoked → 7)
4. `describe_local_bulk_buffer` — **only** `provider != binding.provider()` is 7
   (`buffer.rs` `describe_local_bulk_window`; owner-as-provider host test)

### Why bulk-window cannot fire

`raw_store_service::encode_buffer_descriptor` (DescribeSession / ReadObjectRange / ReadRef /
WriteObjectChunk) sets `operation_budget_ceiling: **0**`. Kernel `restrict` copies that into
the minted Borrow grant (`capability.rs` prepare_handle_reservations). Then
`requested_operation_budget=1 > 0` → BudgetExceeded **before** step 4.

`machines/qemu-virt-m1-c3.rs` `raw_store_buffer_rule` policy max is also **0**, so a wire
value of 1 would be rejected at Start, not at describe. Parent MM grant is already 1
(`buffer_operation_budget: 1` in the generated profile).

Resolve-rights is not this 7: those attachments request `BUFFER_RIGHT_READ` (WriteObjectChunk)
or READ|WRITE.

Revoked is earlier in `permits` than budget, but it is not the constant: a just-received
borrow of a live MM buffer does not systematically mismatch stamps. Budget 0 vs charge 1
does, every un-taxed generation.

### Taxed vs production

Route deadline is checked **before** `permits`. Debugger delay → 8, describe continues,
later `reply_commit` (Occupied helper / §303). Untaxed: deadline still valid → budget 7.

### Precedent (do not invent a new mechanism)

2026-09-08 block: shared Borrow descriptor **and** machine Endpoint policy use ceiling=1
so the provider can DescribeLocalWindow. Tests: 1 describes, 0 cannot, 2 fails policy.
`block_service.rs` already encodes 1; `block_driver_io_rule` policy max is 1.
`raw_store_buffer_rule` / `package_invocation_rule` / `identity_invocation_rule` still 0.

Same hole waits after Package Ready: `package_catalog_service` and `identity_service`
also encode 0.

### Next (needs authorization — rebuilds Native ELFs + profile + signed raw)

Do **not** change Occupied helper, `HEAP_PROGRESS_LIMIT`, or `PACKAGE_CALL_DEADLINE`.
Do **not** overwrite frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…`.

When authorized: encode+policy 0→1 for raw-store buffer ops (and the same Package/Identity
client borrows in the same cut), host tests matching the block suite, official
`build-c3-profile-source` + Native ELFs + new-path signed raw, then light Occupied GDB
(kernel-only + describe `0x6950`) expecting describe **Ok or tolerated 8**, not 7.

### Limits

Does not prove 5.7. Seven Ready. No production edit this slice. No commit.

## 310. Host Borrow ceiling 0→1 (block precedent) (2026-09-16)

Date: 2026-09-16. Host-only. Independent architect review of coder cut. 5.7 stays `[ ]`.

### What changed

Same 2026-09-08 block mechanism. Encode `operation_budget_ceiling: 1` **and**
policy `maximum_operation_budget: 1` together:

- `raw_store_service::encode_buffer_descriptor` (DescribeSession / ReadObjectRange /
  ReadRef / WriteObjectChunk)
- `package_catalog_service` / `identity_service` descriptor encode
- `raw_store_buffer_rule` / `package_invocation_rule` / `identity_invocation_rule`

Kernel tests next to `qemu_block_io_descriptor_budget_matches_policy_and_source_grant`:
live encode → policy admits → parent grant 1 `restrict` then `permits(READ, now, 1)` Ok;
rewritten 0 → BudgetExceeded; rewritten 2 → `!admits`.

`named_c3_c4_ready_facts` pin moved `ffe660…` → `7fb22e61…` because Package/Identity
ready contracts hash these rules. Independent re-run printed that digest and passed.
`package_boot` / `identity_boot` independent preimage tests passed.

Not changed: Occupied helper, `permits(..., 1)`, MM `buffer_operation_budget`, RNG encode,
kernel ELF, frozen/layout16/Occupied raws, launch window, epoch.

### Independent evidence

`cargo test -p sos-kernel --lib descriptor_budget` → 4 passed.
`cargo test -p shared --features boot-handoff --lib named_c3_c4_ready_facts` → ok,
print `NAMED_READY_FACTS=[7f, b2, 2e, 61, … 8b, c7, 90, 7d]`.
`cargo test -p shared --features boot-handoff --test package_boot --test identity_boot` → 8 passed.
Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…` intact. HEAD `5ec71a9`. No commit.

### Next

Rebuild Native ELFs (at least raw-store/package/identity; official pipeline is all eleven)
+ `build-c3-profile-source` from those ELFs + **new-path** signed raw via `build-c3-raw-image`.
Keep Occupied kernel `1b2d4691…` as object 45. Same epoch-6 boot signing key, epoch 7, 120 s.
Do **not** overwrite frozen / layout16 / Occupied pristine. Then light GDB: describe
`0x6950` must not be untolerated 7.

### Limits

Does not prove 5.7. Guest still runs ceiling-0 Native ELFs until the new raw exists.

## 311. Ceiling=1 new-path signed raw (Occupied kernel kept) (2026-09-16)

Date: 2026-09-16. Independent architect review of the official rebuild. 5.7 stays `[ ]`.

### Artifacts (architect-hashed)

| | |
|---|---|
| new signed raw | `target/review-2026-09-16/c4-epoch7-120s-describe-budget-raw/formal-c3.raw` `b8ec02cf2e68d4f6d2007ad7c4b8490ca1c8554b751c90238c41752bd44e327c` 100663296 B |
| kernel | still `1b2d46914550f825d420ac42f26f252282d3000b42b36cb80412b73fa17ad2b7` 2436392 B |
| plan digest | still `4692e5f1c44ef31e6947a889f14cbf83012ad1b3ced92734e29cdc9e741a7be5` (SOSKERN1+0x50) |
| profile | `machines/qemu-virt-m1-profile.rs` `a023a92aa8095828ba38b1e14118dbe2982f40f991ca77db410b47196000562f` ≠ Occupied `4bc62fff…` |
| raw-store ELF | `39a52f13e945fdf3b7772b85c63600372e8bf243f3a5ef3184344ee356df22b1` ≠ `4b780304…` |
| package ELF | `a1de7ddcfb4ebdcd3b250974653ccfa643964fcbf40ed0b9690c96e2726a5167` ≠ `4ce101c9…` |
| identity ELF | `0a0bc65fc92ca27d9475449a8b1f30897ae5c2742453654d581741b97ee4be9e` ≠ `f1401d98…` |
| frozen / layout16 / Occupied | `3dc4260c…` / `de464f53…` / `33dcaaf7…` intact |

Generated profile Buffer Borrow `maximum_operation_budget` is 1 at the eight raw-store / Package / Identity sites (positional 4th arg of `InvocationAttachmentPolicyProfile::new`). Entropy still 0 (out of scope). Ready-handler window 1× in the new raw. HEAD `5ec71a9`. No commit. No QEMU this slice.

Independent `llvm-objdump` of the **new** raw-store ELF: `describe_runtime_buffer` still `0x6908`, Result `ld a0,0x40(sp); beqz` still `0x6950`, `fail_after_ready` still `0x3e4a`. Offsets may be reused.

### Next

Light GDB on a **private copy** of `b8ec02cf…`: kernel-only Ready/ReadyFailed/idle + ProcessExit-continue, late-arm ASID-6 describe `0x6950` (and fail_after_ready `0x3e4a` only to name the caller if 7 still fires). Expect describe **Ok or tolerated 8**, not untolerated 7. Do not tick 5.7 from one describe.

### Limits

Does not prove 5.7. Identity/Credential/assembler still unobserved.

## 312. HS refuses ceiling=1 raw at protected-store (2026-09-16)

Date: 2026-09-16. Light GDB tag **first** of `b8ec02cf…`. 5.7 stays `[ ]`.

### Observation

UART: `[hivebase] formal raw-slot boot FAILED at protected-store; authority retained fail-closed`.
HS-entry `0x80200534` never fired. No kernel_base, no Ready, no describe `0x6950`.
Occupied UART of the same HS on `33dcaaf7…` is `authenticated source + private owner installed; entering formal kernel`.

### Discriminator (architect-read)

SOSBCTL1 at raw `0x1000`, machine-policy digest at `+32`:

| raw | digest |
|---|---|
| frozen / layout16 / Occupied | `902458b9f82ef3d7e42b2d65406d264fa98313eced8a932e7106bcbcbdd8f15c` |
| ceiling=1 `b8ec02cf…` | `8f40bb9149325b5c47ba12245781f1cb12e65caeed7c4948a05e9a71adaf08b1` |

`boot_store.rs` `control_commit_digest`: `selected.machine_policy_digest != admitted.policy.policy_digest` → `StaleTransition` → `RawBootError::Store` → UART `protected-store`. `admitted.policy` is the HS compile-time machine profile. Profile `a023a92a…` moved with budget 1 + new root identities; HS `29a1094e…` and Occupied kernel `1b2d4691…` still bake `4bc62fff…`.

Tag first is deciding for admission, not for describe 7. No second tag on the same inputs.

Pristine `b8ec02cf…` intact. Frozen/layout16/Occupied intact. HEAD `5ec71a9`. No commit.

### Next

Rebuild **HS** `boot-formal-c3` and **kernel** `sos-kernel-formal-c3` from the current tree (Occupied helper + ceiling=1 profile) using official `verify-formal-abi.sh` recipes. Keep the eleven Native ELFs and installed profile. Publish a **new-path** signed raw. Do **not** overwrite frozen / layout16 / Occupied / `b8ec02cf…`. Kernel plan digest will move off `4692e5f1…`. Then light GDB describe `0x6950`.

### Limits

Does not prove 5.7. Ceiling-1 describe is unobserved until HS+kernel match the new policy digest.

## 313. HS+kernel rebuilt against ceiling=1 profile (2026-09-16)

Date: 2026-09-16. Independent architect hash of official rebuild. 5.7 stays `[ ]`. No QEMU this slice.

### Artifacts

| | |
|---|---|
| new signed raw | `target/review-2026-09-16/c4-epoch7-120s-describe-budget-hs-raw/formal-c3.raw` `8631641017179014a7711016d7c95830651953ac70e0940d951b6f6691fead9b` |
| HS | `85de9e059a70e63150dc32f801563e06f5bc749f5749ab60a9b43828cffbe661` ≠ `29a1094e…` |
| kernel | `ff5a2dbbf7ebc8a4d4dcacb2494482b27c7ab5a40b37710af50fa40c21616db4` 2436352 B ≠ Occupied `1b2d4691…` |
| plan digest | `cd3677f73406216e8daa1873509b77b655759aa44d31ea69e4fb05b5dba9bb4a` ≠ `4692e5f1…` |
| SOSBCTL1+32 | `8f40bb91…` same as `b8ec02cf…` |
| profile / Native ELFs | still `a023a92a…` / `39a52f13…` raw-store |
| frozen / layout16 / Occupied / `b8ec02cf…` | intact |

`llvm-nm`: Ready `0xe4a54`, ReadyFailed `0xe2772`, ProcessExit `0xe2718`, idle `0x53c`, Occupied helper `0x15f264`, HS `_enter_formal_boot_kernel` `0x80200534`. `MAX_LAYOUT_MAPPINGS` still 16. HEAD `5ec71a9`. No commit.

### Next

Light GDB on a private copy of `86316410…` with **new** HS `85de9e05…` as `-kernel`. UART must show `entering formal kernel`, not `FAILED at protected-store`. Then describe `0x6950` must not be untolerated 7.

### Limits

Does not prove 5.7. Guest unobserved.

## 314. Ceiling=1 describe is Ok; Package still Heap/14 (2026-09-16)

Date: 2026-09-16. Light GDB of `86316410…` with HS `85de9e05…`. Independent architect read of tag **second-corrected** JSON. 5.7 stays `[ ]`.

### Admission

UART: `authenticated source + private owner installed; entering formal kernel`. Not `FAILED at protected-store`. HS-entry `0x80200534` fired. `kernel_base 0x4dd9c000`.

### Describe (deciding tag `second-corrected`)

raw-store Ready user PC `0x80101ffa` − ecall `0x15ffa` → text_base **`0x800ec000`** (Occupied was `0x87759000`; do not reuse). Armed `0x800f2950` / `0x800efe4a`, ASID 6.

Three hits, all **Ok**: `a0=0`, `sp+0x40=0`, payload `0xbc84d000`, length `0x1000`, guest window `e7804069…` = ELF. `fail_after_ready` 0 hits. BudgetExceeded=7 is gone on this path.

Tag `first` armed Occupied `0x87759000` → 0 hits (wrong VA). Tag `second` armed nothing (arm-time MemoryError rule). Neither is a describe Result.

### Death

Seven Ready (pm/mm/audit/block/rng/entropy/raw-store). Package Heap/14 ResourceExhausted `42b2349a…` (ASID 8) at 64.638 s. ProcessExit `[2,16,6]` (ASID 1). No raw-store `[2,22,32]`. Idle.

Occupied production after describe **7** was Heap/**15**. Heap/14 was debugger tax. This run had 3 describe stops; Heap/14 here is **not** proof of production.

Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Kernel-only light GDB on a private copy of `86316410…`: Ready / ReadyFailed / idle + ProcessExit-continue. **No** describe / fail_after_ready / wait / receive / commit arms. Discriminator: Package Ready vs Heap/14 vs Heap/15 vs later root ReadyFailed. Do not tick 5.7.

### Limits

Does not prove 5.7. Identity/Credential/assembler never Ready. CryptoReady 0.

## 315. Kernel-only ceiling=1 death is still Package Heap/14 (2026-09-16)

Date: 2026-09-16. Light kernel-only GDB of `86316410…`. Independent architect read of tag **first**. 5.7 stays `[ ]`.

### Observation

UART: `entering formal kernel`. `kernel_base 0x4dd9c000`. User-mode breakpoints: none. `describe_armed: false`.

Seven Ready (pm/mm/audit/block/rng/entropy/raw-store). One ReadyFailed: Package Heap/14 `42b2349a…` (ASID 8) at 62.462 s. ProcessExit `[2,16,6]` (ASID 1). No raw-store `[2,22,32]`. Idle 63.524 s.

8 launch-authority gate samples (same observer class as Occupied light-death). Occupied kernel-only was Heap/**15** because describe **7** killed raw-store first. This pair: describe Ok, raw-store lives, Package reaches `allocate_zeroed_with` `HEAP_PROGRESS_LIMIT=64`.

New package ELF `a1de7ddc…`: `allocate_zeroed_with` at `0x10`, `li s5, 0x40` at `0x42`, `addi s5,-1` at `0x8b0`, `bnez s5, 0x46` at `0x8b6`.

Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Do **not** bump `HEAP_PROGRESS_LIMIT` or `PACKAGE_CALL_DEADLINE`. Name the first ASID-8 MM `ReserveAnonymous` Take result on this raw (Reserved vs Failed(Pending) vs other), and confirm exhaustion is `s5==0` at `0x8b6`. Late-arm after raw-store Ready; do not stop 64 loop iterations. One HW BP per VA.

### Limits

Does not prove 5.7. Seven Ready. Gate samples remain; they are not 64 invoke stops.

## 316. First ReserveAnonymous Take is Failed(Pending); s5 hits 0 (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-heap/` tag **first**. Independent architect read of `summary-first.json`. 5.7 stays `[ ]`.

### What was asked

First ASID-8 Take of ReserveAnonymous (wire OperationId **5**), and whether `0x8b6` runs with `s5==0`. Continue unless `s5==0`. First Take only.

### What was observed

Package text_base `0xb40fd000` (not Occupied). Guest 16 bytes at `0x578` / `0x8b6` match ELF `a1de7ddc…`.

First Take: **`MmSystemMemoryReply::Failed(Pending)`**, OperationId 5, envelope well-formed, ASID 8, elapsed 59.955 s.

`s5==0` at `0x8b6` after 64 steps. Then Heap/14 `42b2349a…`.

### Tax (do not ignore)

The observer **stopped at `0x8b6` for s5=63..1** (63 extra stops) and recorded 13 Takes, against the spec. First-Take Pending is **not** an un-taxed envelope.

Kernel-only light GDB (§315) still Heap/14 with **zero** Package BPs. So “64 polls are not enough” is production; the Pending envelope this slice read may be the same cause or a taxed shape (Occupied mm-pending first Take was **Reserved**).

Also armed kernel `describe_boot_context` `0xeb12c` (4 hits) to find Package sepc. Extra, not the 64-loop tax.

Do **not** bump `HEAP_PROGRESS_LIMIT`. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

MM-side, **one** late-armed site: first ReserveAnonymous `progress_anonymous_operation` kernel Prepare/Commit exchange result (WouldBlock vs Ok vs ordering-Pending). No loop BP at `0x8b6`. Copy Occupied mm-pending: arm after constructor, OperationId 5. Do not stop 64 times.

### Limits

Does not prove 5.7. Seven Ready.

## 317. First MM Prepare is kernel WouldBlock (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-mm/` deciding tag **first** (three prior boots were observer aborts, archived). Independent architect read of `observations-hs-mm-first.json`. 5.7 stays `[ ]`.

### Observation

MM text_base `0x9fb86000` (identity walk, ASID 2). Inlined sites armed after ReserveAnonymous id 2 constructor. Guest bytes at `0x19de` = ELF `39f9`.

First progress at 60.424 s, PC `0x9fb879de` (`0x19de`): `a0=1`, `a1=0x386700`, `ra=0x9fb87900` = return of `invoke_anonymous_memory_control` at `0x18fc`. ELF: `0x1872 li a2,0` then `kernel_request` — **Prepare**, not Commit (`a2=1` at `0x1a60`) or Release (`a2=5` at `0x15d2`).

Stack: `[sp+0x2d0]=1` (Err), `[sp+0x2d8]=0xa00000000`, low 32 of `[sp+0x2dc]=10` = **WouldBlock**. Mask `0x386700>>10&1=1` → `bnez` to `0x1934` Failed(Pending). Ordering `0x1706`/`0x177e` and release `0x1930`: **0 hits**.

Take #1 99 ms later: envelope Failed(Pending), OperationId 5. Thirteen Prepare→Pending cycles, then Package Heap/14 `42b2349a…`. `package_loop_0x8b6_armed: false`.

### Tax

422 MM Ready-reply probe stops (to find MM base). Do **not** repeat. Occupied heavy (~6900) saw **Reserved**; Occupied light (35) and this pair’s kernel-only Heap/14 agree Pending is the low-tax/production shape. The `0x19de` instruction stream is real; whether production WouldBlock is the same kernel arm is the next question.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Name the **kernel** `transact_anonymous` WouldBlock arm for this first Prepare (`memory_control_anonymous.rs`): `observation()` PreparePending (`li a1,0xa` at `0x10297e`) vs other-PreparePending (~797) vs Reserve preflight (~909) vs HS-exchange (~1193). Production dispatch symbol `0xfa38e`. Late-arm after raw-store Ready. **No** MM Ready probes. ASID 2. First hit only. Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. Identity/Credential/assembler never Ready.

## 318. First kernel WouldBlock is Reserve preflight 0xfa758 (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-kwb/` deciding tag **second**. Tag first archived as observer abort (`Observe.address`). Independent architect read of `observations-kwb-second.json`. 5.7 stays `[ ]`.

### Observation

kernel_base `0x4dd9c000`. Seven Ready then late-arm. Package constructor `0xb410523a` bytes match ELF. ReserveAnonymous id 2 at 57.860 s.

First ASID-2 WouldBlock at 57.914 s: PC **`0x4de96758`** = `+0xfa758`, guest bytes `2945…` = kernel ELF. `s8=0xa` (WouldBlock). `ra=0x4de96742` = return of `prepared()` Es1 at `0xfa73e`. satp ASID 2.

Hit counts: **`0xfa758` 39**, **`0x10297e` 0**, **`0xfa648` 0**. Foreign 0. MM Ready probes **0**. `0x8b6` **0**.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8. Idle 60.011 s.

Source: `memory_control_anonymous.rs` ~909 — Reserve `prepared()` Err(WouldBlock) returns without a tombstone. Not `observation()` PreparePending, not the ~797 scan, not the ~1193 HS-exchange catch-all.

### Tax

39 stops at the same `0xfa758` (13 id-2 constructor replays). First hit is after `prepared()` already computed `s8`; kernel-only light GDB still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Name which callee of `prepared()` (Es1 `0x101844`) returned 10. Source comment at `fault.rs` ~8976–8980: `preflight_anonymous_view_reservation` returns WouldBlock when **`armed_key().is_none()`**. ELF store **`0xba144`** `li a0, 0xa` inside that symbol (`0xb9f42`). Late-arm after raw-store Ready. ASID 2. First hit only. Do not arm 422 MM probes. Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. Identity/Credential/assembler never Ready. Entropy Ready is observed; that does not prove the fault key is armed.

## 319. First prepared() WouldBlock is armed_key().is_none() at 0xba144 (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-key/` deciding tag **first**. Independent architect read of `observations-key-first.json`. 5.7 stays `[ ]`.

### Observation

kernel_base `0x4dd9c000`. Seven Ready. Entropy Ready is among them (ASID 7).

First ASID-2 hit at 56.888 s: PC **`0x4de56144`** = `+0xba144`, guest bytes match kernel ELF (`2945…` = `c.li a0, 10`). `a0=0` at the hit — the `lbu`/`beqz` operand at `0xba112`/`0xba116` is still live, so `armed_key()` was **None**. `ra=0x4de5610c` = fall-through after the payload memcpy.

First `0xfa758` at 56.891 s (`s8=0xa`), 3 ms later, same ReserveAnonymous id 2. Order of all 78 ASID-2 hits is `(0xba144, 0xfa758)` pairs. Foreign 0. MM probes 0. `0x8b6` 0.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8. Idle 58.942 s.

Source: `fault.rs` ~8976–8980, comment already names Ready(Unseeded) Entropy still obtaining its source. Entropy Native installs the key only when `core.snapshot().state == CryptoReady` (`entropy.rs` ~407), then `TrapCall::boot_install_fault_reply_key` → `dispatch_formal_boot_fault_key_install` `0x9176a` → `fault.arm` `0xba9e8`.

### Tax

39 hits at each of the two sites (13 id-2 replays × 3). First pair is after `prepared()`; kernel-only still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Did Entropy ever enter `dispatch_formal_boot_fault_key_install` (`0x9176a`) or `fault.arm` (`0xba9e8`) before Package Heap/14? ASID 7. Late-arm after Entropy Ready. **No** MM probes. **No** `0xba144` (already named). First hit or 0 hits + Heap/14 is the record. Do not bump the limit. Do not treat BootRootReady as CryptoReady.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady is a 5.7 criterion and is **not** observed. Identity/Credential/assembler never Ready.

## 320. Entropy never enters fault.arm before Package Heap/14 (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-arm/` deciding tag **first**. Independent architect read of `observations-arm-first.json`. 5.7 stays `[ ]`.

### Observation

kernel_base `0x4dd9c000`. Late-arm at Entropy Ready 28.346 s: `0x9176a` runtime `0x4de2d76a`, `0xba9e8` runtime `0x4de569e8`. Guest bytes at first kernel-SATP stop match ELF.

Through ReadyFailed 57.610 s: **0 hits** on both sites, ASID 7 and foreign. Callbacks: 7 Ready, 1 ReadyFailed, 1 ProcessExit, 1 idle. MM probes 0. User-mode BPs 0.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8, user_pc `0xb4105aa4`. Idle 58.640 s.

Entropy Native installs the key only when `core.snapshot().state == CryptoReady` (`entropy.rs` ~407), then `TrapCall::boot_install_fault_reply_key` → `dispatch_formal_boot_fault_key_install`. Census: every path to `fault.arm` goes through `0x9176a`. 0 hits ⇒ the one-shot Unarmed→Armed never ran. Agrees with §319 `a0=0` at `0xba144`.

Entropy Ready user_pc `0x96179632` = text_base `0x96175000` + ecall `0x4632`.

### Tax

Kernel-only sites. Debugger stops 11. Kernel-only light GDB still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Did Entropy Native enter `install_boot_fault_key` (`ELF 0x196a`) or `entropy_source_invoke_start` (`ELF 0x3ca4`) before Heap/14? ASID 7. text_base `0x96175000` from Ready user_pc − ecall. Late-arm after Entropy Ready. Confirm bytes at the **user** hit, not at the kernel Ready stop. **No** MM probes. **No** kernel `0x9176a`/`0xba9e8` (already 0). First hit or 0 hits + Heap/14 is the record. Do not bump the limit. Do not treat BootRootReady as CryptoReady.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady not observed. Identity/Credential/assembler never Ready.

## 321. Entropy starts source fill twice, never install_boot_fault_key (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-ent/` deciding tag **second**. Tag first archived as GDB abort after `delete()` of a hitting HW BP in `stop()` (`0x96179612`). Independent architect read of `observations-ent-second.json`. 5.7 stays `[ ]`.

### Observation

text_base `0x96175000` (Ready user_pc `0x96179632` − ecall `0x4632`). Late-arm at Entropy Ready 28.483 s.

`install_boot_fault_key` `0x196a` / `0x9617696a`: **0 hits**. Corroboration `generate_boot_fault_reply_key` `0xd9aa`: **0**. Never thought CryptoReady. Agrees with §320 kernel `fault.arm` 0.

`entropy_source_invoke_start` `0x3ca4` / `0x96178ca4`: **2 hits**, 28.487 s and 28.636 s, ASID 7. Guest bytes `7171…` = ELF. `ra=0x96177e90` = return of inlined `start_source` jal at `0x2e8c`. Foreign 0. MM probes 0.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8, 58.938 s. Idle 60.015 s. Seven Ready.

### Tax

Two user stops at the constructor, not 64-loop. Tag first GDB abort is observer, not guest.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Name the **invoke Result** of those two `start_source` traps. Discriminating site: ELF **`0x2edc`** `ld a0, 0x188(sp); bnez a0, 0x2f74` immediately after `jal invoke` at `0x2ed8`. `a0==0` = trap Ok (then `from_call_success`); `a0!=0` = KernelStatus (Temporary / WouldBlock / DeadlineExceeded / …). Runtime `0x96177edc`. ASID 7. First two hits. Late-arm after Entropy Ready. Confirm bytes at the **user** hit. **No** MM probes. **No** `0x196a` (already 0). Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady not observed. Identity/Credential/assembler never Ready. Two constructor hits do not prove the trap returned Pending.

## 322. Both start_source invokes return Ok/Pending (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-src/` deciding tag **first**. Independent architect read of `observations-src-first.json`. 5.7 stays `[ ]`.

### Observation

text_base `0x96175000`. Late-arm at Entropy Ready 28.257 s: `0x2edc` runtime `0x96177edc`, corroboration `0x3ca4`.

Two ASID-7 hits at `0x2edc`:
- 28.288 s, guest bytes `3a65…` = ELF `ld a0, 0x188(sp); bnez a0, 0x2f74`. `[sp+0x188]` tag **0**. Slot handle `0x0003000001000007` (Invocation, slot 7, gen 1). `a0=0` leftover also 0.
- 28.422 s, same bytes. tag **0**. Handle gen **2**. `a0=0`.

`bnez` not taken: fall-through to `from_call_success` `0x2ef6` → `SourceStart::Pending`. Not WouldBlock/Temporary. Constructor `0x3ca4` also 2 hits, ~25 ms before each Result. Foreign 0. MM probes 0.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8, 57.454 s. Idle 58.480 s. Seven Ready.

Briefing correction: at the `0x2edc` stop the `ld` has not run; the Result tag is the 8-byte word at `[sp+0x188]`, not a leftover `a0`. This run both were 0.

Two Ok Starts 134 ms apart ≈ `ENTROPY_SOURCE_BATCH_DEADLINE_TICKS` (0.1 s). First Pending must have ended before the second `start_source`. Neither seeded: `install_boot_fault_key` still 0 (§321).

### Tax

Four user stops. Kernel-only still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Did `ProductionEntropyCore::ingest_batch` (`ELF 0xbfa4`, runtime `0x96180fa4`) fire before Heap/14? 0 hits = fills started but no DRBG bytes. Optional corroboration: `reap_source` `0xf3e`. ASID 7. Late-arm after Entropy Ready. Confirm bytes at the **user** hit. **No** MM probes. **No** `0x2edc`/`0x196a` (already named). First hit or 0 + Heap/14 is the record. Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady not observed. Identity/Credential/assembler never Ready. Ok/Pending is not ingest.

## 323. One ingest_batch (pair_start), not CryptoReady (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-ing/` deciding tag **first**. Independent architect read of `observations-ing-first.json` and `entropy-core` `ingest_batch`. 5.7 stays `[ ]`.

### Observation

text_base `0x96175000`. Late-arm at Entropy Ready 28.739 s.

`reap_source` `0xf3e` / `0x96175f3e`: **1 hit**, 28.873 s, ASID 7. Guest bytes `1301…` = ELF. `ra=0x96177534` = serve jal at `0x2530`.

`ingest_batch` `0xbfa4` / `0x96180fa4`: **1 hit**, 28.884 s (11 ms later). Guest bytes `1301…` = ELF. `ra=0x96175032` = only direct call (`0x2e` jalr). Foreign 0. MM probes 0.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8, 58.21 s. Idle 59.254 s. Seven Ready.

`ingest_batch` first success is `pair_start` (`pending` set, state `DegradedNoEntropy`). `CryptoReady` only when a second consecutive batch `completes` the pair. One ingest cannot arm `fault.arm`. Agrees with §321 `0x196a` 0 hits.

§322 two Ok Starts vs this one reap: second fill started and was never reaped before Heap/14 (~29 s). Coder “instantiate would set CryptoReady” is **false** for the first batch.

### Tax

Two user stops. Kernel-only still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

How many times did RNG `TrapCall::entropy_source_reply_commit` (`ELF 0x2d7a`) fire before Heap/14? text_base `0xbf7ac000` from RNG Ready user_pc `0xbf7af5b2` − ecall `0x35b2`. Runtime **`0xbf7aed7a`**. ASID **5**. Late-arm after RNG Ready (or Entropy Ready: first fill is after Entropy serve). Optional corroboration: `endpoint_receive` `0x2776` / `0xbf7ae776` — count only, do not stop a 0.1 s wait loop 300 times (record first + count, continue). 1 reply = RNG served the ingested batch and never the second fill. 2 replies = RNG committed twice but second was not reaped. **No** MM probes. **No** `0xbfa4`/`0x196a`/`0x2edc`. Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady not observed. Identity/Credential/assembler never Ready. One ingest is not CryptoReady.

## 324. RNG commits Success then Unavailable (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-rng/` deciding tag **first**. Independent architect read of `observations-rng-first.json` and RNG ELF `0x1e64` / `0x21ca`. 5.7 stays `[ ]`.

### Observation

text_base `0xbf7ac000` (Ready user_pc `0xbf7af5b2` − ecall `0x35b2`). Late-arm at RNG Ready 23.78 s.

`entropy_source_reply_commit` `0x2d7a` / `0xbf7aed7a`: **2 hits**, ASID 5. Guest bytes `7171…` = ELF. Foreign 0. MM probes 0.

1. 29.097 s, `a2=0` Success, `a3=1` `a4=1`, reply gen 1. `ra=0xbf7ae1ce` = serve jal **`0x21ca`** (copy-sample Success terminal). Matches §323 one ingest.
2. 29.261 s, `a2=5` **Unavailable**, `a3=0` `a4=0`, reply gen 2. `ra=0xbf7ade68` = serve jal **`0x1e64`**.

`endpoint_receive` `0x2776`: 4 hits (29.077 / 29.125 / 29.202 / 29.270), all `ra=0xbf7ad88e` = serve `0x188a`. Then silence through Heap/14.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8, 58.485 s. Idle 59.534 s. Seven Ready.

Coder “0 Success commits” is **false** (first `a2=0`). Coder “`0x21ca` not a serve site” is **false** (`0x21ca` is the fifth jal). Coder “second is `ensure_operational`” is **unproven**: `0x1e64` is a merge of describe/window fail (jumps to `0x1e56`, skip `reset_device`) and `reset_transport` then Unavailable (`0x1dc2`…`0x1e44` then `0x1e56`). PC at the jal cannot distinguish.

### Tax

Six user stops. Kernel-only still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Did the second Unavailable go through **`reset_device` ELF `0x1dc2`** (ensure_operational → `reset_transport` → still Unavailable) or skip it (describe/window fail → `0x1e56`)? Arm `0x1dc2` and keep `0x2d7a`. ASID 5. Late-arm after RNG Ready. First `0x1dc2` before the second `0x2d7a` = reset path; second `0x2d7a` with `0x1dc2` still 0 = describe path. Confirm bytes at the **user** hit. **No** MM probes. **No** entropy sites. Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady not observed. Identity/Credential/assembler never Ready. Two commits are not two Success batches. Unavailable vs Entropy-not-reaping the second fill is still open.

## 325. Second Unavailable skipped reset_device (2026-09-16)

Date: 2026-09-16. GDB `c4-epoch7-120s-describe-budget-hs-unav/` deciding tag **first**. Independent architect read of `observations-unav-first.json` and RNG ELF `0x1d02`/`0x1d78`/`0x2168`. 5.7 stays `[ ]`.

### Observation

text_base `0xbf7ac000`. Late-arm at RNG Ready 23.533 s: `0x2d7a`, `0x1dc2`, `0x1e44`.

`0x2d7a`: **2 hits**, ASID 5. Guest bytes match.
1. 28.941 s, `a2=0` Success, `ra` → `0x21ca`, epoch/seq 1/1.
2. 29.106 s, `a2=5` Unavailable, `ra` → **`0x1e64`**, epoch/seq 0/0.

`reset_device` block `0x1dc2` / `0xbf7addc2`: **0 hits**. Epoch increment `0x1e44`: **0**. Foreign 0. MM probes 0.

`0x1d02` `bne a0, 0xf, 0x1dc2` is `ensure_operational`. 0 hits on `0x1dc2` ⇒ the second execute took the operational fall-through, then a later arm jumped to `0x1e56`. Not `reset_transport`.

ReadyFailed: Package Heap/14 `42b2349a…`, ASID 8, 59.012 s. Idle 60.093 s. Seven Ready.

### Tax

Two user stops (commits only). Kernel-only still Heap/14 without these BPs.

`HEAP_PROGRESS_LIMIT` stays 64. Pristine `86316410…` / frozen / layout16 / Occupied / `b8ec02cf…` intact. HEAD `5ec71a9`. No commit.

### Next

Which execute arm rejected the second request?

Inner describe invoke Result: ELF **`0x1d78`** `bnez a0, 0x1e56` immediately after `ld a0, 0x418(sp)` at `0x1d74`. Runtime **`0xbf7add78`**. At this stop `a0` is the tag: **0 = Ok** (then window checks `0x1d86`…); **nonzero = KernelStatus** (DeadlineExceeded=8, WouldBlock=10, …). First execute must be `a0=0` then Success. Second execute is the question.

Optional post-fill: **`0x2168`** `bnez a0, 0x1dbc` after `describe_buffer` `0x2160`. Hit ⇒ fill completed; 0 + inner `a0=0` ⇒ window check; 0 + inner `a0!=0` ⇒ describe trap.

Keep `0x2d7a` to pair the second Unavailable. ASID 5. Late-arm after RNG Ready. Confirm bytes at the **user** hit. **No** MM probes. **No** `0x1dc2` (already 0). **No** `0x2776`. Do not bump the limit.

### Limits

Does not prove 5.7. Seven Ready. CryptoReady not observed. Identity/Credential/assembler never Ready. Skipped reset is not yet which describe/window arm.


## 326. 当前实现的提交前复核（2026-09-16）

本轮按用户要求 review 当前工作区、修复可复现问题后整体提交。范围包括 C4 服务闭包、
匿名内存的 kernel/HS/MM/Native 路径，以及原有 ABI/fixture/profile 改动。没有创建新任务，
也没有把 5.7 的运行调查扩展成另一轮启动架构调整。

### 修复

`MAX_LAYOUT_MAPPINGS` 已在 §290 改成 16，但匿名测试的三个类型位置仍写死 8。
完整 C4 测试因此产生 95 个 E0308，单独跑 custody 用例看不到这个问题。现在直接使用
原常量。容量测试随后暴露另一层夹具问题：从 90 递增的 runtime mapping id 会撞上初始
entry 的 100，先返回 OperationDenied，根本没走到容量耗尽。这个用例改用独立 id 区间，
并精确断言 initial + Prepared = MAX_LAYOUT_MAPPINGS；abort 后 epoch 不复用的检查保留。

`proc::dispatch_current_memory_control` 漏传 `dispatch_device_layout` 新增的 fault authority。
现在在原 runtime gate 下借用同一 aggregate 的 fault 字段，与 formal 路由一致；没有构造
第二份 authority，也没有移除 fault 校验来适配旧调用。

`verify-formal-c3-qemu.sh` 原先让 guest 直接写 builder 的签名 raw。RecoverOpen 会改变它，
所以相同路径的下一次运行已经不是原始输入。现在每次只写 harness 自己的临时副本。
判定也固定到同一次日志快照，先拒绝失败再接受 anchor；先观察进程退出状态再取日志，
避免漏掉进程退出前刚写出的 anchor。新增三项外部假 QEMU 回归，覆盖成功、同批
anchor + PANIC 和无 anchor 退出，同时验证原镜像逐字节不变。它们只证明 harness 行为。

当前 ABI 指引统一指向 v10；Python bytecode 缓存排除出提交。formal gate 的 C4 host
组补上 mem/runtime-native 库测试，避免 Native heap 只被编译、却没有执行自身测试。现有迁移记录保留原证据
边界，不把历史的七根 Ready 写成十一根成功。

### 验证与剩余边界

本机日志保留在 `target/review-2026-09-16-final/`。`formal-abi.log` 是原始 95 项编译失败；
第二、三次分别记录旧容量断言和夹具 id 冲突；第四次在脚本运行中编辑该文件导致 shell
读位置漂移，退出 127，该次作废。第五次在脚本内容固定后通过交叉构建、十一根 profile 比对、HS/Native 栈和重定位检查，
随后在 46 个文件的 rustfmt 差异处退出。按原格式门完成收尾后执行第六次。第六次的真实 Native 重建导致 checked profile
过期，官方 producer 的输出仅改变四类派生摘要（plan/context/image/package），没有改变
roster、grants、Ready、memory policy、epoch 或启动时限。已安装该完整生成输出，未手改
摘要，第七次重新验证。所有失败记录保留，
没有把它们算成通过。

已完成的 host 验证：C4 kernel 1080 项；mem/runtime-native/packaging/shared/system-services
79 组共 1182 项，7 项需要真实 ELF 的测试单列；HS 的原 frame_ledger + workspace_memory
rustc harness 63 项；FS/sos-services 40 项。真实 ELF 专项首次误把 C4 raw 输入
交给 C3-only raw 用例，6 项通过、该项按形状拒绝；随后独立构建 C3 raw 并单独通过原
用例。其构建前两次命令分别被 Homebrew cargo 的 `+toolchain` 解析及 PATH 中的 stable
rustc 拒绝，第三次显式绑定同一 nightly cargo/rustc 后通过，未改测试来接受错误模式。HS harness 直接包含当前两个 owner 源文件，使用 host shared rlib，
不替代真实 G-stage/all-hart 或 VS→HS 运行。架构债务门没有新增类别超限。

5.7、5.8、5.9 仍未完成。§325 的 RNG 第二次 Unavailable、Entropy 未观察到 CryptoReady、
后续四根 Ready，以及完整故障/回收矩阵继续沿原条目处理。不能从上述 host 测试推导这些
运行结果。本轮不改 120s 启动窗口、64 次 heap progress 上限或增加兼容 decoder。

最终第七轮 `sh crates/boot/verify-formal-abi.sh` 输出
`formal ABI host/cross/ELF/debt enforced gates passed`，包含 C3/C4 host、全部十一份
Native ELF、HS/kernel 交叉构建、checked profile 逐字节比对、HS 9 项汇编/栈回归、
Native 栈/重定位、rustfmt 和债务门。Host 共 3426 项通过（包含单独真实 Entropy producer
用例，重复执行的用例不当成额外覆盖）。最终 ELF/profile 的大小与 SHA256 记录在同目录
`artifact-identities.json`。

该脚本随后因未提供 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 退出 2；已请求现有 PKCS#8 路径，
本轮结束时未取得。因此签名 raw 构建、签名镜像语义回归和实际 QEMU 启动未执行，不能
把前一行 gates passed 写成整条脚本通过。未替换机器信任根或自造一个匹配不了的密钥。
