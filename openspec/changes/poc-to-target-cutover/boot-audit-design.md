# 启动期 audit drain 设计草稿

> 2026-09-08原方案论证。用户随后授权未逐项决策按推荐推进，以下两项推荐已由
> [D131](../../../docs/decisions/D131-startup-audit-collection.md)采用；复核入口为
> [临时决策记录](decision-review-2026-09-08.md)。本文保留选择过程，正式语义和第一版单条Drain
> 以IPC正文/D131为准；七根实现与定量资源门仍未完成。

## 当前问题

raw-store 必须通过 block IPC 扫描磁盘才能完成 mount。kernel 为每次调用保留一个 audit
capsule，只有 Terminal 记录被消费者接收后才能复用。当前 InvocationArena 有64个 capsule，
生产代码没有调用 `take_terminal_audit` 的消费者。

这不是偶发容量不足。仅读取 raw-store 的 `[8192, 1 MiB)` reserved prefix 就需要254次
4KiB Read，还未计入 anchor、allocation、tree、恢复写入及其他根的调用。已格式化测试镜像在
ReservedPrefixRead 返回 AuditUnavailable(20)，完整 failure digest 已核对，见 [plan §2](plan.md)。

现有约束见 [IPC audit](../../../docs/architecture/kernel/ipc.md)、
[PM职责](../../../docs/architecture/system-services/process-manager.md)、
[M1阶段归属](../../../docs/roadmap/milestones/m1.md)。它们同时要求：

- effect前预留audit，Active不能drain，Terminal不能静默覆盖；
- kernel只生产固定成本事实，收集、hash-chain、持久化和查询由AUDIT-1承担；
- PM负责generation生命周期，HiveBase不解释SoS的Process/IPC策略；
- 当前C3/C4分别固定六根/十根，C3 raw-store没有client domain。

## 建议：提前启动最小 Audit 服务

推荐把AUDIT-1的收集部分提前成为独立SYSTEM root。它从第一版就负责自身的启动期暂存，
后续仍由同一角色负责持久化，避免再把一份PM临时实现转交、迁移或删除。

新增实体的理由是独立的权限和生命周期：Audit需要观察所有受管调用的元数据，拥有这些
记录的存储策略；PM不应因此获得这份全局观察权，raw-store也不应成为自己的审计策略消费者。
这是已有AUDIT-1职责的提前实例化，不再新增“bootstrap audit manager”或另一个监督进程。

| 选择 | 启动期如何工作 | 代价与判断 |
|---|---|---|
| 独立Audit root（推荐） | kernel把Terminal事实交给Audit；Audit在自己的wired内存暂存 | C3改为七根，C4改为十一根；权限边界和后续持久化owner一致 |
| PM临时暂存 | 给PM额外drain权，PM在监督循环中搬运、保存记录 | 保持现有root数，但PM增加审计权限、调度和存储职责，后续仍需交接；不作为推荐的长期结构 |
| kernel/HiveBase写磁盘 | 内核或HS直接保存审计 | 扩张微内核/机器层职责；HiveBase与block driver还需设备lease交接，不采用 |

只把64改成更大的常数不产生消费者。启动前的有限暂存容量仍然需要，但应由明确的Audit
owner、资源预算和失败策略持有，不能充当无限运行的替代方案。

## 所有权和接口

kernel继续拥有尚未交付的capsule及AuditEventId。Audit服务拥有成功交付后的记录及其
易失spool；PM只监督Audit的Ready/退出，不读取或确认记录。

给Audit的InitialHandleTable增加一个generation-scoped的typed `AuditStream` capability。
它只包含读取Terminal事实与等待可读事件的权限，不具备取消IPC、修改记录、改变policy、
改变source容量或读取payload的权限。角色名、PID、环境变量不能代替该handle。

接口先固定语义，数值、布局和revision在批准后的接口切片中统一定义：

- `Drain`：将有界数量的完整Terminal记录复制到当前Audit AddressSpace的已验证可写范围。
  kernel先固定exact source slots及其generation、EventId和完整记录快照，连同当前handle/revocation、
  用户copy目标与全部copy资源一起重验；成功复制
  后在同一个不可失败尾段消费source slots。失败前保持源记录不变。不能由用户提交“已经收到”的
  count/digest释放记录，也不能用现在仅供内部调用的按值take方法直接代替生产交付事务。
  只有成功返回的记录数才确认本次交付；copy失败可能留下部分目标字节，这些字节不构成交付，
  消费者必须忽略，重试覆盖完整目标。不能仅因目标内存出现记录就推进spool或交付cursor。
- `Wait`：复用WaitCore的sequence/readiness。只要还有可交付Terminal就保持可读；一次Drain
  有上限，不在kernel gate中执行无界循环、hash-chain或存储IPC。
  首个Terminal使stream可读，Drain耗尽Terminal使其不可读。相关WaitCore publication必须分别
  纳入terminal和Drain事务的联合prepare/revalidate，不得在现有不可失败terminal尾段补做可失败
  的注册或唤醒分配；已经可读时的sequence规则在接口切片中固定。
- `Describe`如确有consumer需要才加入；不预留任意管理opcode。

Drain本身是kernel-local对象操作，不生成新的跨服务Invocation；拒绝借这个接口发起任意
服务调用。普通跨边界调用继续按原规则分配audit capsule。

AuditEventId的sequence是创建顺序，不是完成顺序。存在较早的Active调用时，不能阻止后面的
Terminal交付，否则一个长调用就能阻塞整个sink。每个batch按其中的EventId排序；服务另外保存
实际交付顺序及连续性信息，不把数值上的gap误报为丢失记录。交付cursor不得假设“较小ID已全部完成”。

同一generation只有一个被授权的Audit消费者。M1沿用root失效即generation Unhealthy的规则，
不加入原地重启、第二消费者竞争或跨代重用handle。Audit属于TCB：这里防止其他服务伪造/消费
记录，不声称能在Audit自身被完全攻陷后仍证明日志完整。

## 启动顺序

```text
PM -> MM Ready -> Audit Collecting Ready -> block/rng -> raw-store mount / Entropy
```

Audit的初始代码、栈、spool全部BootWired，在StartCommit前按D121/BootGeneration现有资源
预留机制落实。它达到初始Ready只证明能够消费、保留记录，不依赖raw-store，也不表示durable。
block及后续产生大量IPC的根以Audit初始Ready作为StartAfter前置。PM/MM之前的有限IPC仍由
kernel原capsule承接；bundle容量门必须证明这个前缀有余量。

Audit运行循环优先排空有界batch，再通过统一Wait休眠。每次恢复有工作上限，避免持续审计
流饿死block/MM；scheduler必须让这个SYSTEM消费者获得有界进展。不能依赖PM偶尔poll、日志
字符串或host替guest清空队列。

C3仅接收集与易失保留，保留raw-store零client domain、零ObjectPut staging的边界。C3出口
新增：Audit已收到启动期间Terminal记录、source在反复复用后仍连续可解释，mount/CryptoReady
通过；不得把它记为持久审计或AUDIT-1全量完成。
这里的C3是有限test generation：正常启动观察在CryptoReady checkpoint结束；故障/恢复实验
分别给出自己的有限出口和预算。该阶段不承诺Ready后无限运行，也不开放普通用户工作负载。

## 容量和失败

暂存是启动依赖的一部分：raw-store未Ready之前，本机还没有可用的普通持久sink。
不承诺这段记录可以跨断电恢复；如果要求从第一条IPC起断电零丢失，就需要独立的更早持久介质
或可信外部sink，那是另一项机器信任/存储裁决，不能由本方案伪造。

machine profile必须给出record编码上限、batch上限、spool预算及SYSTEM终止预留。按D131后续
累计准入裁决，spool容量覆盖所有已准入Invocation；额度绑定真实BootWired空间，新retry另计，
abort/Drain/Close不退款。容量不等于承诺任意合法metadata都可成功mount，超出本代额度在下一次
Invocation副作用前返回AuditUnavailable并使generation Unhealthy，既有I/O不伪造回滚。
不能证明真实预留时，在generation发布前拒绝该machine组合，不在运行中申请无界页。
正常mount、unclean recovery和CryptoReady仍各自要求成功证据，不能用额度失败替代验收。
SYSTEM终止预留按D131补充复用ledger每根一个TerminationFact槽（最多16根），随kernel静态存在，
普通调用不可耗尽；不新建队列，canonical持久投影在C5门另行固定。Audit死亡或source满载时，
整代终止不得等待Audit消费，也不得依赖分配新的普通capsule。
终止事实在预留空间内保留至整代回收，仍受本节易失边界约束；不能用审计等待反锁D90闭包。

- source将满：存在Terminal时保持消费者可读并按既有规则背压；若全部是尚不可交付的记录，
  不伪造可读事件。无capsule时新调用在effect前返回AuditUnavailable。终止与recovery使用独立、
  真实预留的额度，不能把记录挤掉后再记一个告警。
- Audit spool将满：停止Drain，保留源记录。C3不能通过覆盖旧记录、丢弃低优先级事件或凭空
  扩容继续启动；通过现有root failure使generation Unhealthy。
  Audit必须在Drain前按固定记录编码上限核算free slots，请求数量不得超过已预留空位；成功交付
  后由Audit持有记录，不能在事后发现spool不足时假称这些记录仍保留在kernel source。
- Audit进程退出：成功交付的记录仍是易失记录；暂停正常进展，进入整代失败闭包。回收/断电
  可能丢失该代易失日志，不能报告完整持久审计。保留可用的失败诊断直到现有整代回收边界。
- Drain的用户copy失败、stale handle、generation变化：源slot不释放，后续重试仍使用原记录。
- sequence/capacity计数溢出：fail closed，不回绕到旧event identity。

启动期易失窗口是本方案需要明确批准的保证边界，不是“所有必要记录永不丢失”的替代说法。

## 后续持久化，以及审计写入的递归

正常用户执行不能长期依赖这个有限spool。在C5首次用户激活前，应给同一Audit角色接入
raw-store的独立SYSTEM domain；首次durable checkpoint覆盖启动期记录后，才允许需要持久
安全审计的用户操作。C3不提前装配尚未存在的raw-store写handle，也不引入late-binding特例。
C4是否提前完成持久化，只影响实施顺序，不能让C5跳过该门。

这里没有PM到Audit的owner交接。Audit从启动起就是消费者，只从“易失收集”推进到“持久sink
可用”。跨BootGeneration的原地服务/handle交接不在M1范围；新generation重新认证自己的stream。

审计写入不能简单按普通无限递归处理：Audit -> raw-store -> block的每层IPC都会产生新记录。
batching可以降低比例，却不能让“为最后一次日志写入再写一次日志”自然收束。也不能由用户
设置`no_audit=true`逃逸。

持久化切片必须另行闭合self-accounting协议：交付事务事实由谁持有、在哪里持久化、如何表达
尚未观察到的最终写入结果，以及如何阻止普通调用借用维护权限，都需在C5门前裁决。
受kernel约束的专用delivery context只能列为候选，当前没有证明它能闭合递归，不授权任何
capsule豁免。尤其不能从provider身份推定父调用链：现有OwnCall不会自动成为DelegatedCall。
本轮七根方案的批准不包含更改普通IPC审计覆盖口径。

durable成功至少要求raw-store原子事务/flush receipt与exact batch对账；确认前保留spool，
重试必须幂等，不因Reply丢失重新编号。最后一次落盘的物理完成无法靠无限自证写入证明；
恢复以已提交storage transaction及缺失/不确定的下一批为准，不能伪造未观察到的terminal instant。

## 实施与验收切片

批准收集方案后，先将以下内容落到权威正文和新的ADR，再修改实现：

1. 调整C3/C4 root集合与StartAfter，明确Audit初始Ready只表示收集可用、C5持久审计门；同步
   D125、M1和closed-world口径，不保留六/七根兼容分支。
2. 固定AuditStream wire和真实有界资源预算，补Drain交付事务、Wait及stale/copy失败门。
3. 实现最小Audit root与artifact，按machine profile预留wired spool；正式ELF栈/容量、签名bundle
   及BootMemoryHandoff检查保持原标准。
4. QEMU验证至少跨越原64-slot上限，完成formatted raw-store mount和CryptoReady；重复drain、
   Active夹在Terminal之间、消费者停顿、spool/source耗尽、Audit退出与D90均有独立证据。
5. 持久化/self-accounting规则单独设计/实现，在首次用户激活前通过掉电、重复batch、Reply丢失、
   raw-store失败及恶意请求借用维护规则的对抗门。

## 已按授权采用的本轮决策

- 独立Audit root，C3六根改七根、C4十根改十一根。
- C3启动期明确易失保留窗口，持久审计在C5首次用户激活前完成。

持久化的递归处理已列为独立硬门，但本轮不把尚未展开的wire、SYSTEM额度或storage receipt
伪装成已定规格。若选择维持原root数，应转而明确批准PM承担启动期drain与spool职责，并接受
相应的权限扩张和后续迁移；不在代码里偷偷合并这个角色。
