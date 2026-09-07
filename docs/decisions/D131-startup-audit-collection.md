# 启动审计收集与持久化阶段门（D131）

> 状态：2026-09-08 依据用户“未逐项决策按推荐推进”的授权采用，待次日集中复核。
> 取舍记录见[临时决策文档](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md)。
> 本ADR取代D125的C3六根/C4十根目标；D128的C4无用户与C5首次激活分界保持。

## 决策与理由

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
   不承诺Ready后无限运行。Audit的BootWired暂存容量须覆盖受支持输入到相应出口的保守调用上界。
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

这只闭合每个逻辑请求的attempt倍数。整个mount的逻辑I/O次数与spool字节上界仍要独立证明；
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
