# 启动审计收集与持久化阶段门（D131）

> 状态：2026-09-08 依据用户“未逐项决策按推荐推进”的授权采用，待次日集中复核。
> 取舍记录见[临时决策文档](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md)。
> 本ADR取代D125的C3六根/C4十根目标；D128的C4无用户与C5首次激活分界保持。

## 决策与理由

**作用域补充（D132，2026-10-03 用户确认）**：本文件C3七根/C4十一根指SYSTEM boot VM。
每个本机SoS内核实例各有本地Audit；“同一generation唯一Audit/消费者/source”在exact kernel/
workspace generation内成立。normal VM独立建立source、额度和终止预留，不能借用SYSTEM实例的
运行期stream或复制其身份。D131的收集语义与C5 durable门保留。

**持久保证补充（D136，2026-10-03 用户确认）**：[D136](D136-bounded-asynchronous-audit.md)
允许普通业务先成功、审计异步落盘，断电可能丢失有界成功业务审计；容量压力先暂停新业务。
下文C3/C4累计不退款和耗尽即Unhealthy保留为有限代事实，C5不机械继承。采用实验性OS的最小
闭环，不追求零损失或精确丢失统计；批次确认、资源预留和具体失效范围仍需设计。

把已有AUDIT-1职责中的最小收集部分提前为独立SYSTEM Audit root。
kernel产生固定成本事实，Audit持有交付后的记录及存储策略，PM只监督生命周期。
这是一份独立观察权和长期存储owner，不能由PM临时spool或HiveBase磁盘写入代替。
不新增第二个supervisor，不把Audit本地Ready扩为BootGeneration phase。

canonical C3 profile固定如下，仍只允许依赖前序root：

| index | RootRoleId | root | direct StartAfter |
|---:|---:|---|---|
| 0 | 1 | PM | — |
| 1 | 2 | SYSTEM MM | PM |
| 2 | 3 | Audit | SYSTEM MM |
| 3 | 4 | block driver | Audit |
| 4 | 5 | virtio-rng driver | Audit |
| 5 | 6 | raw-store | block driver |
| 6 | 7 | Entropy Service | virtio-rng driver |

Audit的Ready只证明Collecting可用；raw-store仍需mount/recovery后Ready，Entropy仍需另验CryptoReady。
C4在七根后原子加入Package Store、Identity、Credential、bootstrap assembler，得到十一根；
其direct dependencies保持各自指向raw-store、Identity/Entropy或Package/Identity，不引入用户激活。
不保留六/七根可选构建分支，也不为保持旧索引改写拓扑校验。

每root四个object的既有规则不变，C3七个image index为`3/7/11/15/19/23/27`，kernel pair为`28/29`，
即`7 roots / 6 dependencies / 30 objects`；flattened dependencies为`[0,1,2,2,3,4]`。
BootBundle已有变长root/dependency表与16-root容量，无需只因集合变化修改wire。
所有package/object/profile digests必须由真实artifacts重生；具体AuditStream公开wire另由接口规格固定。

## 保证边界

1. C3是有限test generation。正常启动观察止于CryptoReady，故障/恢复实验各有有界出口与预算；
   不承诺Ready后无限运行。Audit的BootWired暂存容量须覆盖本代准入的全部调用；累计准入预算
   与并发source容量分别约束。正常mount、unclean recovery及CryptoReady仍须各自取得成功证据。
2. C3暂存是易失的，断电或整代回收可能丢失记录；raw-store保持零client domain/零put staging。
   spool不能覆盖、丢弃或无限扩容。资源不足在effect前拒绝，运行期无法维持收集则generation Unhealthy。
3. SYSTEM终止预留不能被普通调用耗尽。Audit死亡或source满载时，整代终止不等待消费者，
   不依赖新的普通capsule；终止事实保留至回收，仍受易失边界约束。
4. C5首次用户激活前，同一Audit角色必须完成启动记录的durable checkpoint并保持可用持久sink。
   C4可提前实现，但不能跳过C5门。持久化self-accounting递归协议必须独立闭合，当前不授权审计豁免。
5. kernel-local typed AuditStream只交付Terminal元数据并等待可读，不生成新的跨服务Invocation，
   不读取payload。copyout、source消费和Wait publication采用联合预检及不可失败提交；
   完整语义由[IPC正文](../architecture/kernel/ipc.md#启动审计收集d131)持有。

## 当前实现证据与迁移债务

### 启动期重试预算补充（2026-09-08，按同一用户授权采用）

raw-store/block/rng在Ready前的MM请求，以及raw-store bootstrap单页Read/Write/Flush，
每个逻辑请求固定最多4次attempt（含首次），即最多3次重试。正常无压力操作只需首次；
额外三次是有限的暂态容忍策略，不承诺硬件/资源持续不可用时仍能启动。该值进入三个服务的
ReadyContract，相关digest domain从v1推进v2，artifacts和machine profile同步重生。

每次继续使用原有有限request window，但总attempt不因重读Clock、收到Pending、
ClockEpoch变化或创建新的Invocation而重置；request id、profile key、页位置/请求内容始终不变。
只保留此前明确定义的retryable结果；预算耗尽按当前stage报告ResourceExhausted/ReadyFailed，
没有第五次调用，也不做一次无意义的最终yield。未知副作用、关闭/custody未闭合或Write/Flush
不确定仍立即失败，不能以预算剩余为由重试。Ready后的请求继续继承原caller deadline，不受本补充改写。

这只闭合每个逻辑请求的attempt倍数。整个mount的逻辑I/O次数与spool字节上界仍要独立核对；
不得把“每次最多4次”当作整个启动历史只有4条记录，或当作任意输入都能在有限RAM完成收集的证明。

2026-09-08代码仍是六根。真实formatted raw mount已越过anchor选择，在ReservedPrefixRead返回
AuditUnavailable；当前64个capsule没有生产消费者。该事实解释本次开窗，不是七根完成证据。
实现须先固定公开wire与资源上界，再交付最小Audit root、七根artifact/profile/bundle，复验formal
栈、签名raw、QEMU mount/CryptoReady、source复用、消费失败与D90；不得只放大source常数过关。

### 单条记录编码（2026-09-08）

采用[audit-record v1.1](../interfaces/kernel-abi/audit-record-v1.1.md)的656-byte固定LE编码，
四个身份复用已有ReceivedCallerIdentity；完整保留CallContext与publication重复事实，严格检验
一致性。不序列化Rust布局，不借用Native v5的reserved tag；typed stream公开接线另作major硬切。
record codec可独立实现和验证，不能代签启动spool或D90终止记录的资源闭包。

### SYSTEM终止预留复用既有ledger（2026-09-08）

C3每根的终止额度由BootGenerationLedger既有`root_termination_facts`承担，最多16根各占一槽，
不增加终止队列，也不从普通Invocation或Audit spool借容量。ledger跟随本代kernel内存存在，
ledger只接受经D90联合门绑定的TerminationFact；first-failure摘要与每根终局事实分别保留。Audit死亡不会妨碍
这些槽写入，相同终止的重入只接受exact replay。已发布代持续至重启；未发布attempt仍须完成
原completion/ack闭包才能清除或替换当前最终失败事实，不保留每次attempt历史。单个fact也不代签
完整资源cleanup completion。当前stream仅编码InvocationTerminal，C5前再固定根终止事实
的无权限导出与durable交接；不为D90可完成性引入对用户态copyout或新分配的依赖。

### 累计准入与资源不足边界（2026-09-08）

有限易失spool不能承诺任意合法metadata及全部暂态重试组合都能在有限RAM内到达CryptoReady。
1GiB是raw-store的geometry/格式上限，不是启动历史的条数上限。采用generation级累计Invocation
准入预算：真实Audit BootWired空间须能保存每条已准入调用至多一项656-byte Terminal记录；
重试若创建新Invocation就另计一次，未Dispatched即abort的draft仍按原语义撤回，但预算不返还。
Drain/Close/slot复用也不返还。kernel不为用户态spool逐条分配位置，总容量证明与Audit本地保存
责任共同保证空间；不得把64个并发capsule当成总量预算。

唯一Invocation create点在Wait/charge/queue/publication副作用前检查绑定、剩余额度和sequence
上溢，拒绝为AuditUnavailable。真正未成功的create预检不消耗额度；成功create在原不可失败
提交尾段推进既有event sequence，以其计算累计用量，不另建计数owner。初始状态未绑定即拒绝，
同generation及额度的重入不重置，扩大/缩小额度或换代均拒绝。C3已发布代持续至重启，暂不引入
无重启重新绑定协议。arena标签由外层唯一generation联合门绑定，不冒充每个User subject内含代号。

实际额度与编码字节数必须经Audit artifact/BootWired materialization及generation绑定后才能安装，
并在首次Invocation前生效；没有真实预留就不能使用生产默认值或无限预算。额度耗尽的生产接线
必须沿现有first-failure/D90使generation Unhealthy，保留已准入记录及独立根终止槽，不能等待
Audit继续Drain后恢复额度。这里保证的是下一次调用没有新副作用，先前已提交I/O仍有效，
不宣称能在首次I/O前预测未知磁盘的整个mount工作量，也不伪造已完成操作的回滚。

累计耗尽事实只由实际create在合法source/readiness下拒绝`capacity + 1`时产生，携带本代identity、
capacity和attempted sequence。formal入口不得收到通用AuditUnavailable后再查arena猜原因：
未绑定、source异常、sequence非法及并发capsule不足都不是这个首因。事实沿同次IPC prepare
的临时输出传播；前置descriptor/route/policy拒绝清空该输出。公开错误仍为AuditUnavailable。
ledger首因区分Root和AuditCapacity；后者不占任何root termination slot。提交前重验current、
实际admission及完整wait批次，联合发布未启动StartPermit的Terminal并交付所有wake；随后只完成
本次失败回复，不开放Unhealthy普通调用。后续D90追加真实root事实，保留原首因。

这显式收紧此前“容量覆盖所有受支持geometry/recovery输入到成功出口”的表述：超出本代预算
可因资源不足终止启动，不能把合法磁盘误报为格式错误，也不能把这种失败当作正常/恢复成功验收。
具体machine额度和七根实际页预算仍需在接线中给出证据；C5前durable门及完整系统目标保持。

### 唯一Audit等待源与终局联合提交（2026-09-08）

累计准入安装复用InvocationAuthority的arena/Wait联合门，同时取得唯一内部Audit WaitSource；
失败不留下半安装额度，重入不另建source。首个Terminal的可读边进入原terminal联合batch；
bounded Receive自行合批，必须按整个prefix只追加一次Audit边。对应容量是单条最多2个事件、
bounded Receive最多`PREFIX + 2`，不新建通知队列。

最后一项成功Drain用既有exact level消费清零，不增加sequence；在copy前重验exact source和
“是否还有其他Terminal”，copy成功后才不可失败地清level/释放slot。可读边数不超过已准入调用数，
后者已有656-byte乘法上界，因此不会在有限本代预算内用尽Wait sequence。

Audit死亡关闭用户读取权和Wait注册；内部source及未交付记录保留至重启，使其余D90终局仍能
提交。source属于generation而非消费者进程的可回收存储，留存不表示允许已死消费者运行或同代替换。
七根真实安装、typed handle和用户copyout另行接线；内部Wait机制不能冒充公开AuditStream已可用。

## C4实施预算（2026-09-09，临时§137）

当前进入[十一根实施窗口](../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
本ADR七根前缀和D125四根后缀合为十一根；既有object规则推得46 objects/12条direct
StartAfter edges，实际值从唯一profile生成。四个新业务root各持独占raw domain，Audit
不增加第五个domain。C4仍是有界headless准备：需从真实mount、包验证、恢复和失败调用
核算spool及终止预留，容量不足不得覆盖记录或full-drop。C5首次用户激活前的durable
checkpoint与递归self-accounting硬门保持，本窗口的易失收集不代签该门。
