# 安全熵、随机接口与无熵降级（原 §2.23）

> 2026-09-09 当前阶段：D131 的 C3 七根已验收；C4 十一根无用户准备进入实施，
> 见[实施窗口](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
> 下文带日期的六根、未接线与不可达记录保留历史含义，不覆盖当前阶段结论。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.23 安全熵、随机接口与无熵降级（D109）

ScriptOS 不能把“不可伪造 handle”和“随机数”混成同一个问题。本地 capability 的安全边界必须在系统完全没有安全熵时仍成立；另一方面，WASM/Native 应用、密钥生成和安全协议又确实需要一个不能由调用者伪造的随机来源。所以这里分成两条互不替代的链：本地对象用 authority-local identity 保证完整性，随机字节由单一 SYSTEM 服务提供。

### 2.23.1 本地身份不是 secret token

`Handle`、`EndpointHandle`、`ReplyHandle`、`ProcessId`、`ThreadId`、`CallId` 和各类 operation id 都不以“攻击者猜不到整数”为安全假设：

- handle 是调用进程/权威服务 table 中的 typed slot + generation，并由可信 CallerContext 决定查哪张表；猜中其他进程使用的数值不会跨表取得对象；
- `CallId`、`WaitId`、FaultId 和一次性 reply/permit 只要求在各自 authority epoch 与对象作用域中不复用，可以由单调计数产生；
- slot generation 接近回绕时必须退休 slot 或推进不会与仍存活引用混淆的 authority epoch，不能随机挑一个 generation 后假设碰撞不会发生；
- raw handle 和本地 CallId 不可序列化成跨重启、跨机器或持久 bearer token。需要跨边界认证的引用必须走 D89 gateway/transport 与未来身份、密钥契约，不能拿一个本地整数顶替。

因此 `Unseeded` 不会让 IPC、调度、内存、VFS、exec 或关机 capability 突然可伪造。随机性只进入真正依赖不可预测性或密码学 nonce/key 的接口。

### 2.23.2 唯一随机权威：SYSTEM Entropy Service

系统只建立一个逻辑 Entropy Service。它是用户不可替换、不可登录、不能从普通 workspace 直接控制的 SYSTEM VU 服务；微内核、PM、assembler、runtime 和各设备 driver 不再各自维护第二套通用 CSPRNG。

```text
approved raw source providers
  ├── platform/CPU entropy input（平台存在时）
  ├── authorized RNG device driver
  └── HiveBase sealed early seed（平台确实提供时）
              │ source identity + batch sequence + health/provenance
              ▼
        SYSTEM Entropy Service
        ├── source admission / health state
        ├── versioned mixer + CSPRNG
        ├── EntropyEpoch / reseed budget
        └── caller quota + audit metadata
              │ typed RandomInterface EndpointHandle
              ▼
        Native runtime / WASI adapter / authorized SYSTEM consumer
```

HiveBase 只负责硬件归属，并可以把平台已经提供的 early seed 作为 sealed 启动输入交给服务；它不因为身处 HS 就自动成为通用 random API。MMIO RNG、virtio-rng 或其他设备来源仍服从 D72：只有被授权的 driver 可以触碰数据面。C3 的 virtio-rng 使用pull形态，driver发布exact `EntropySource` Endpoint，Entropy Service以机器装配的唯一client和一个RW Borrow Buffer请求完整sample batch；RISC-V没有write-only user leaf，RW grant只为匹配实际可写mapping，不增加读取operation。其他平台source可以有自己的typed adapter，但不能绕过同一source admission。普通应用提交的字节、时间、PID、地址、调度抖动、日志内容和固定 build seed 一律不计为可信 entropy。

source业务wire不携带PhysicalDeviceId、DeviceLease、lease epoch或provider generation。这些事实只存在于
driver的Device/HiveBase权威链；Entropy Service的sealed initial client在本代固定exact provider，但VU不读取
该对象身份，只接受driver回复的nonzero`source_epoch + batch_sequence`。M1不做同BootGeneration live
rebind，provider死亡使本代source不可用；transport reset则在同一provider内推进source epoch，完整batch推进
sequence。旧epoch、重复/回退或零sequence及不完整batch不能进入health/mixer；首见非零sequence或合法forward gap经health/digest screen后只建立provisional baseline，必须再取得同epoch exact successor才能完成seed pair。该分层避免把物理lease变成可序列化
的VU bearer token，同时仍让服务对重放和driver失效fail closed。

source health test只能发现已知的卡死、重复或接口故障，不能证明攻击者未知的熵位数。服务必须记录machine-
sealed source profile、source epoch、最后成功batch sequence和健康状态，但禁止记录raw sample、内部CSPRNG
state或返回给调用者的随机字节。M1只有一个approved source；首次seed前失效进入DegradedNoEntropy，已经
seed后失效进入ReseedRequired。未来多source policy才可以在一项失效时继续使用另一项，不能把低质量输入
悄悄标成secure。

Entropy Service 自己不能依赖 secure random 才能被 PM/assembler 启动、取得 endpoint、分配内存或注册 provider，否则系统会形成“先有 RNG 才能启动 RNG”的环。它作为 BootServiceSet 中的可降级 root，在 IPC/MM/进程基本机制可用且该root已经通过typed D90/SystemSecret closure capability/admission gate后，以 `Unseeded` 启动；`Unseeded`是合法StartCommit之后的运行时状态，不是允许离线artifact绕过secret teardown gate先运行。PackageRevision 验证、StartCommit 和本地 handle 安装仍走确定性链。只有随后依赖 secure random 的 consumer admission 被它的状态门阻塞。

#### D130-G 启动密钥的唯一消费者

原 FaultDispatchAuthority 在 BootWired 阶段保持 Unarmed。exact Entropy root 的 BootRootReady
只声明服务可用；首次 CryptoReady 后才从同一个 ProductionEntropyCore/DRBG 生成固定 32-byte
FaultReply 密钥，使用 `ScriptOS.BootFaultReplyKey.v1\0` 域，并绑定自身 BootGeneration、RootRole、
EntropyEpoch 与下一 OutputSequence。该生成共用 RandomFill 的健康状态、时钟/reseed 门、调用与
字节预算，不伪造 kernel caller FillContext，不建立第二个 CSPRNG。

密钥写在现有 private SystemSecret 栈，通过 Native ABI v7.1 的当前执行 bootstrap deposit
同步提交。内核先按原 ledger 和 live lifecycle 验证 exact Ready Entropy，再读取整个 secret range，
最后一次性 arm 原 owner。服务与内核清除各自显式临时缓冲区；无非零密钥不得 arm，已 Armed
请求在读取前拒绝。生成推进的序列不因 trap 失败回滚；发送后错误进入原 D90 终止路径，不自动
重试。reseed 不触发 re-arm。后续 Entropy 失效不撤回已经生成的内核密钥，也不能替换它；generation
关闭与 FaultReply 原撤销约束继续生效。该启动例外不授予普通服务读取内核随机字节的能力。

### 2.23.3 对外接口不是 `/dev/random`

包若需要随机性，在 requirement 中声明 `RandomInterface`；assembler 按 workspace policy 绑定 exact Entropy Service endpoint，并在 `InitialHandleTable` 中显式传给进程。Native runtime 与 WASI `random.get` 只做进程内 ABI 适配，不得在缺少 endpoint 时退回时间戳、地址哈希或固定 PRNG。原生 namespace 不建立 ambient `/dev/random`/`/dev/urandom`；Linux personality 日后可以在自己的 sandbox 中投影，但底层仍必须使用同一 endpoint 与授权。

revision 1 的正式 schema 见
[`RandomInterface v1.1`](../../interfaces/service-protocols/random-interface-v1.1.md)。最小 operation
是 `DescribeState` 与 bounded `RandomFill(output, length, quality_requirement)`：

- 要么按请求的 quality 填满全部长度并成功，要么不发布部分成功结果；请求长度、并发数、CPU 和 buffer 使用都计入初始调用者；
- 随机 bytes 一律写入 D87 的offset 0、exact page-rounded、传输前全窗清零的dedicated
  `WriteTransferred Buffer`；在线级使用 invocation-scoped `Borrow +
  Buffer.Read|Write`，不把永久 `Move`、裸 VA/GPA 或默认 SharedMutable 交给服务；reply 的两个 inline
  word只返回 `EntropyEpoch + OutputSequence`；
- transferred output 在返回前对调用者不可见。若 fill、cancel、copyout 或 provider 生命周期在提交前失败，buffer 必须清零后归还或直接撤销，不能把部分 CSPRNG output 和未初始化旧内容一起暴露；内部 counter 即使已经推进也不回滚；
- DRBG output 不等同于每次消耗同等数量的物理 entropy，所以不能让一个应用靠高频读取“抽干熵池”；但是服务仍按 output/reseed budget、deadline 和 caller quota 有界服务，防止 CPU、队列和 reseed source 被耗尽；
- success 的线性化点是内部 state/counter 已推进且结果准备发布。reply 丢失、cancel 或调用者死亡时，这段 output 直接丢弃；重试生成新结果，不重放旧字节。因此 `RandomFill` 是 non-idempotent operation，不能被 IPC/gateway 自动重试；
- 服务按内核盖章的 origin `WorkspaceGeneration + Process ObjectRef + PackageInstanceId`、received
  `Endpoint ObjectRef/Epoch`、自身 BootGeneration/RootRole、EntropyEpoch 与 OutputSequence
  做 domain separation。revision 1 只允许 direct call，payload 不开放可决定安全域的 workspace、purpose
  或 stream id。VU不需要也没有接口读取自身exact Process ObjectRef；provider实例由received Endpoint
  identity隔离，不能从ProcessSelf或启动槽猜一个重复事实。

Random endpoint 只提供随机字节，不代签名、不保管应用长期密钥，也不因为提供随机数而授予网络、Package Store、用户数据或系统身份能力。密钥管理、设备身份、认证和持久 secret store 仍是后置主题。

### 2.23.4 状态机与无熵启动

```text
Unseeded
  ├── approved fresh seed accepted ──> CryptoReady(EntropyEpoch, reseed budget)
  └── boot continues ───────────────> DegradedNoEntropy

DegradedNoEntropy
  └── approved fresh seed accepted ──> CryptoReady(new EntropyEpoch)

CryptoReady
  ├── bounded output / healthy reseed ─> CryptoReady
  ├── reseed deadline/budget exceeded ─> ReseedRequired
  └── service generation dies ─────────> endpoint revoked; replacement starts Unseeded

ReseedRequired
  ├── approved fresh reseed ───────────> CryptoReady(new EntropyEpoch)
  └── secure request ──────────────────> EntropyUnavailable
```

用户确认的策略是：`DegradedNoEntropy` 不阻塞最小本地系统。确定性验证、hash/内容寻址、签名校验、IPC、内存、VFS、shell 和本地进程仍可运行；因为这些机制本身不要求生成新的 secret。以下操作必须 fail-closed：

- 新密钥、不可预测 bearer token、密码学 challenge/session secret；
- 依赖新随机 nonce，且没有独立持久计数/唯一性证明的加密操作；
- package signing、设备 enrollment 或其他明确要求 secure random provenance 的 SYSTEM operation；
- 应用请求 `quality_requirement = Cryptographic` 的 `RandomFill`。

失败是立即、结构化的 `EntropyUnavailable/ReseedRequired`，可以进入普通 WaitSource 等待状态变化，但服务不能把请求无限挂起。系统状态必须通过受控诊断接口和 trusted terminal overlay 明确显示，不能只写一行容易漏掉的日志，也不能把 degraded 标成 healthy/secure NORMAL。已存在且由其他契约证明 nonce 唯一性的密码学状态是否可以继续，不由 D109 猜测；对应协议必须自己声明，不满足就按 fail-closed 处理。

### 2.23.5 crash、snapshot、clone 与 rollback

Entropy Service 的内部 CSPRNG state、raw seed 和 EntropyEpoch 不进入 workspace snapshot、lore 同步或普通 crash dump。ScriptOS 的 workspace 恢复本来就是干净重激活：新 WorkspaceGeneration/ProcessGeneration 获得新 endpoint domain，不恢复旧进程随机流。

承载 raw seed、mixer state 和 CSPRNG state 的 MemoryObject 必须显式标为
`MemorySecurityClass::SystemSecret`，不可执行、不可文件 backing、不可 snapshot/clone/lore/debug/export，
并在服务退出或页归还前取得 exact scrub receipt。该 class 是 `RootImagePlan v3` mapping requirement，
再由 exact machine plan digest 与 root semantic verifier批准；不能从 `Anonymous + Private + RW/NX +
SecurityScopeId` 猜出，也不另建重复的 machine mask/profile。class 必须贯穿 MappingRecord、resident claims、
MM import、materialization digest、bulk/snapshot gate与D90。Entropy的stack、DRBG state/provisional digest和
source scratch必须为SystemSecret，避免编译器spill进入可导出普通页；另保留一页exact Ordinary control
scratch供Receive/result/descriptor使用，禁止写入任何secret-bearing byte；初始RootImagePlan除此之外不得
出现额外writable mapping。RandomFill临时收到的caller Ordinary bulk projection不属于初始plan，只能按
exact invocation custody生存。secret页使用 `Preserve + Wired` 并计入 SYSTEM Entropy Service 的明确配额，不能借“安全关键”
申请无界wired memory。

三块writable页由Entropy专用linker以
`__scriptos_entropy_state_start`、`__scriptos_entropy_source_scratch_start`、
`__scriptos_entropy_control_start`三个PIE相对符号落入互不重叠的独立`PT_LOAD`。host producer只验证
这些真实ELF mapping并为state/source/stack附加`SystemSecret`分类，不能在RootImagePlan尾部合成Native
代码无法寻址的匿名mapping。缺任一符号、别名、非一页、带file bytes、W+X、额外writable load或control
被标为secret均拒绝整个artifact。

source scratch同样属于SystemSecret，但允许一条机器批准的例外：以 `WriteTransferred` custody调用 exact
`SOSENTSR/v1` provider，先撤 owner mapping，再让driver在invocation内写。scratch在每次Invoke前全页清零，
归还后由Entropy service ingest并再次全页清零。它不是 general share。RandomFill 的 caller output不是provider state；若生成开始后不能发布success，
必须先清零exact window或terminal revoke，不能把partial output当普通失败Buffer归还。

当前 resident backing 无 scrub receipt 不会被复用，但 D90 AddressSpace reclaim 与实际逐页 scrub/recycle
仍未闭合；因此SystemSecret class传播完成不等于Entropy production root可达。该generic reclaim债务必须在
Entropy/Credential root接线前按
[`D130-address-space-reclaim.md`](../../decisions/D130-address-space-reclaim.md)独立清零，不能为本服务增加
私有退出旁路。特别是SystemSecret页不允许以`RetainedShared`完成D90；只有exact backing scrub receipt已消费、
resident generation已推进且AddressSpace actual reclaim fact已进入CompletionRecord，服务退出才算完成。

服务崩溃时，旧 endpoint generation 立即失效。replacement 不允许从可能回滚或泄露的普通文件恢复一份旧 DRBG memory image；在持久 secret store/anti-rollback 计数器尚未形成独立契约前，它必须重新取得 approved fresh seed，否则保持 `DegradedNoEntropy`。已经发给应用并被应用写入 data/safe 的随机结果只是应用数据，可以随该数据 rollback；但是 rollback 后再次请求必须来自新鲜服务状态，不能因为恢复了旧 workspace revision 而重放同一 output stream。

clone 同样不复制随机流。父子 workspace 即使拥有相同 PackageRevision、data revision 和 safe revision，也因不同 WorkspaceGeneration/endpoint binding 获得域分离输出。未来若允许 live process checkpoint，必须先定义不可回滚 EntropyEpoch 或 checkpoint-time rekey；在此之前 D37 的“干净重激活”边界保持不变。

### 2.23.6 VERIFY 与开发环境

确定性随机数对测试有价值，但不能作为生产服务中的隐藏分支。VERIFY harness 可以在专用 AssemblyRevision 中绑定一个实现同一 schema 的 deterministic test provider，并固定 seed 复现实验；该 workspace 必须标记 `RandomQuality = DeterministicTest`，且不获得生产 signing、enrollment、secret promotion 或真实外部认证 endpoint。测试 provider 不能被 runtime 根据“真实 RNG 失败”自动选择，也不能让产物声称来自 cryptographic randomness。

QEMU 的 secure NORMAL profile 应显式接入宿主支持的 approved RNG source；首次seed前没有该设备或
source health失败时进入`DegradedNoEntropy`，已经seed后失去source则进入`ReseedRequired`并停止新输出。
两者都不能用QEMU时钟、测试seed或host脚本常量伪装生产熵。

### 2.23.7 对抗性与失败矩阵

| 场景 | 必须结果 |
|---|---|
| 应用猜测另一个进程的 handle/CallId | typed table + CallerContext 不命中；安全性不依赖随机编号 |
| 普通进程伪造 raw entropy source | 没有approved source Endpoint client，payload也不能自报provider/lease；样本不进入mixer |
| RNG driver 重放 batch 或设备输出卡死 | sealed source binding + source epoch/batch sequence + health state 拒绝/降级，不能继续标记 CryptoReady |
| 首次 seed 前所有 source 缺失或尚未 ready | 系统进入 DegradedNoEntropy；基础本地功能继续，secure operation 返回 EntropyUnavailable |
| 已 seed 后 source 失效、epoch变化或出现 sequence gap | 先进入 ReseedRequired 并停止输出；用两项连续新 batch 原子重建 state，失败不退回 DegradedNoEntropy |
| 一个应用持续请求大块随机数据 | bounded request、caller quota、output/reseed budget；不能占用 SYSTEM recovery reserve 无限服务 |
| reply 丢失后自动重试 | 原 output 已消费并丢弃；RandomFill 标记 non-idempotent，生成新结果且 transport 不自动重放 |
| workspace snapshot/clone/rollback | 不包含 provider state；新 generation/domain 不能复现父或旧 revision 的 stream |
| Entropy Service crash/restart | 旧 endpoint 撤销；replacement 从 Unseeded 重新取 fresh seed，禁止恢复普通磁盘中的旧 state 假装安全 |
| 恶意 provider 或虚拟化 host 谎报熵质量 | source policy/provenance 只能限制信任面，无法凭 health test 证明诚实；不能满足部署信任假设时只允许 degraded，强 attestation 后置 |
| 诊断、审计或 crash dump | 只记录状态/来源类别/epoch/计量，不记录 raw sample、CSPRNG state 或 output bytes |
| 测试 seed 泄漏到 NORMAL | VERIFY provider 仅存在于专用装配且无生产 signing/enrollment 能力；NORMAL 不设 deterministic fallback |

### 2.23.8 M1 定量 profile 与实现顺序

D131启动收集窗口内，Entropy在Ready前向MM取得source BulkBufferWindow的逻辑请求最多4次
attempt（首次加3次重试），复用既有C3 bootstrap预算。每次保留相同request identity并取得原
有限deadline；只重试既有Pending、Cancelled、DeadlineExceeded或ClockEpochMismatch分类。
第4次仍未完成则按SourceWindow/ResourceExhausted报告ReadyFailed，不发第5次Invoke，也不作
末次yield。次数进入Entropy ReadyContract v2与对应artifact/profile。这个限制只作用于取得初始
窗口，不改变Ready(Unseeded)、DegradedNoEntropy或长期reseed的状态机，不把Ready冒充CryptoReady。

2026-10-02 实证修订：Ready 后的 source 等待轮（snapshot_control/wait_many/close_snapshot 复用
同一有限 deadline）中，纯时间语义错误 DeadlineExceeded 与 ClockEpochMismatch 在 snapshot 与
close 上与 wait_many 同样归约为 SourceDeadline 优雅收割，attempt 上界仍由主循环 deadline_reached
保证；Cancelled 不属时间语义，不降级。
依据：decision-review §407；host 测试：wait_round_time_expired_distinguishes_time_faults_from_other_errors。

M1 定量值已经由 [`RandomInterface v1.1`](../../interfaces/service-protocols/random-interface-v1.1.md)
固定：HMAC_DRBG-SHA-256、256-bit strength、两个连续4096-byte batch完成首次seed、64KiB单请求、
65,536次Generate/64MiB/600秒/clock-epoch-change任一先到即hard reseed、global queue 16、
per-origin outstanding 1、250ms RandomFill/100ms单次source QEMU call ceiling、400ms service-owned
first-seed/source-gap recovery window，以及针对conditioned
virtio-rng bytes的bounded
catastrophic screen。该screen不具备raw noise/min-entropy输入，因此不声称SP 800-90B验证；C3组合只按
SP 800-90C RBG2(NP)形态设计，不声称NIST/FIPS certification。算法基线为
[SP 800-90A Rev.1](https://csrc.nist.gov/pubs/sp/800/90/a/r1/final)，术语边界另见
[SP 800-90B](https://csrc.nist.gov/pubs/sp/800/90/b/final) 与
[SP 800-90C](https://csrc.nist.gov/pubs/sp/800/90/c/final)。

M1的invocation policy rule是静态sealed记录，不从request inline value派生计费。`DescribeState`的
`operation_units=1`，`RandomFill`无论实际length都按64KiB上限保守准入`operation_units=16`；这是资源
保守而非权限放宽，provider仍按typed codec验证exact length和Buffer window。若以后需要按
`ceil(length/4096)`精确计费，必须给policy schema增加摘要绑定的typed derivation并升版，不能在kernel里
读取某个业务operation的裸inline word形成Entropy私有旁路。

PM、MM、block、virtio-rng与raw-store五个root已有ABI v5/RootImagePlan v3源代码和普通页artifact。
`scriptos-entropy`也已有第六个**不可达哨兵artifact**：专用linker从真实ELF导出state/source/control三块
互不重叠、exact 4KiB、zero-file-byte、RW+NX的`PT_LOAD`，state页的实际静态存储类型是
`MaybeUninit<ProductionEntropyCore>`；producer把state/source/stack标为`SystemSecret`，control保持
`Ordinary`，并从canonical五槽handle、direct RNG依赖和QEMU machine facts形成只读
`EntropyRootArtifact`。formal门同时验证custom target、五个`PT_LOAD`、三个绝对符号、无legacy runtime，
并静态拒绝哨兵调用`boot_root_ready`。这只证明 offline ELF/producer/service-core 可构建，不表示
provenance 完整的 root package artifact（PackageRevision、RootImagePlan/Image 与 signed
BuildProvenance）已形成，更不表示 six-root generation binding 或 QEMU production reachable。
误启动时它只报告`ReadyFailed(WrongState)`后失败退出，不发布Endpoint、不进入provider loop，也不属于
generation-ready roster；因此带SystemSecret resident backing的generation-ready root 产物仍为零。

当前C3的目标是exact六根：PM、MM、block、virtio-rng、raw-store与Entropy。
generic D90逐页scrub/recycle虽已有typed receipt与有界进度，最终
closure仍存在raw bool/enum代签；`PreparedPublishedD90FinalRelease`、
`PreparedUnpublishedRollbackFinalRelease`与kernel-minted `AddressSpaceClosureFact`是把Entropy加入
generation-ready roster以前的硬门。必须先闭合这条 production closure，再完成 Entropy 的静态 service implementation
（offline ELF/producer/service-core 可编译可测，但不宣称运行时 Ready）；随后才把 exact 六根
profile/manifest、signed bundle/raw image 一次接入 `formal-c3`，再经 materialize/StartCommit
发布 `Ready(Unseeded)`，随后 source loop 才能从 virtio-rng 获取批次并最终到 `CryptoReady`。
现有哨兵不能冒充其中任何一步。

Package Store、Identity、Credential与bootstrap assembler不属于C3。它们只在C4的新generation中与前六根
原子形成exact十根，完成无用户准备；首用户 enrollment/admission 与首次普通程序执行在 C5 的可信终端路径闭合（D125/D128）。C3不得为它们预建占位root、可选分支或不可达工件。

当前不把Entropy塞回generic `build-system-root-artifact` host入口：那条路径仍只理解普通root、driver DMA与
raw-store bulk约束。Entropy保持专用producer + 专用linker + formal ELF admission三件套；等 D90
production closure、静态 service implementation 与 six-root generation binding 都完成后，再把它接入
C3 exact 六根的正式 aggregate/provenance 入口；运行时的 `Ready(Unseeded)`、source loop 和
`CryptoReady` 只会在这条接线之后发生，避免现在制造半套并行语义分支。
VERIFY deterministic provider始终是另一
PackageRevision/AssemblyRevision，不进入production binary。需要覆盖无source、常量/重复/跳序、reply丢失、
source epoch/gap fresh state rebuild、source provider death同一BootGeneration不可恢复且下一
BootGeneration fresh seed、clone/rollback、请求洪泛、secret snapshot/export拒绝与NORMAL/VERIFY隔离。

这里的“无权威core”固定实现为独立`entropy-core` crate，而不是继续把可变密码状态塞进只承载wire的
`shared`。它不创造第二个Entropy服务或第二套policy：算法、source screen和状态转换集中在同一crate，
生产`scriptos-entropy`只负责把kernel-sealed identity、BootMonotonic、bulk custody与服务生命周期接到该
机制。exact域编码、原子候选替换、reply-loss无rollback、counter exhaustion fail-stop及secret类型的
zeroize边界以[`RandomInterface v1.1` §6.1](../../interfaces/service-protocols/random-interface-v1.1.md)
为唯一规格。zeroize只是纵深防御，不能用来提前宣称SystemSecret/D90已经闭合。
