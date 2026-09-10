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
