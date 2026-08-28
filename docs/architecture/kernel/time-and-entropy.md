# 安全熵、随机接口与无熵降级（原 §2.23）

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

source业务wire不携带PhysicalDeviceId、DeviceLease或lease epoch。这些事实只存在于driver的Device/HiveBase权威链；Entropy Service从exact Endpoint/Invocation绑定识别provider generation，并只接受driver回复的nonzero `source_epoch + batch_sequence`。transport reset推进source epoch，完整batch推进sequence；旧epoch、重复/跳跃sequence或不完整batch不能进入health/mixer。该分层避免把物理lease变成可序列化的VU bearer token，同时仍让服务对重放和driver换代fail closed。

source health test 只能发现已知的卡死、重复或接口故障，不能证明攻击者未知的熵位数。服务必须记录 source class、provider generation、最后成功 batch sequence 和健康状态，但禁止记录 raw sample、内部 CSPRNG state 或返回给调用者的随机字节。单一 source 失败时可以继续使用仍被批准的其他来源；所有来源都不能满足当前 seed/reseed policy 时进入降级状态，不能把低质量输入悄悄标成 secure。

Entropy Service 自己不能依赖 secure random 才能被 PM/assembler 启动、取得 endpoint、分配内存或注册 provider，否则系统会形成“先有 RNG 才能启动 RNG”的环。它作为 BootServiceSet 中的可降级 root，在 IPC/MM/进程基本机制可用后以 `Unseeded` 启动；PackageRevision 验证、StartCommit 和本地 handle 安装仍走确定性链。只有随后依赖 secure random 的 consumer admission 被它的状态门阻塞。

### 2.23.3 对外接口不是 `/dev/random`

包若需要随机性，在 requirement 中声明 `RandomInterface`；assembler 按 workspace policy 绑定 exact Entropy Service endpoint，并在 `InitialHandleTable` 中显式传给进程。Native runtime 与 WASI `random.get` 只做进程内 ABI 适配，不得在缺少 endpoint 时退回时间戳、地址哈希或固定 PRNG。原生 namespace 不建立 ambient `/dev/random`/`/dev/urandom`；Linux personality 日后可以在自己的 sandbox 中投影，但底层仍必须使用同一 endpoint 与授权。

最小 operation 是 bounded `RandomFill(output, length, quality_requirement)`：

- 要么按请求的 quality 填满全部长度并成功，要么不发布部分成功结果；请求长度、并发数、CPU 和 buffer 使用都计入初始调用者；
- 小结果可以 inline reply，大结果使用 D87 的 transferred/returned `BufferHandle`，不能把裸 VA/GPA 或默认 SharedMutable 交给服务；
- transferred output 在返回前对调用者不可见。若 fill、cancel、copyout 或 provider 生命周期在提交前失败，buffer 必须清零后归还或直接撤销，不能把部分 CSPRNG output 和未初始化旧内容一起暴露；内部 counter 即使已经推进也不回滚；
- DRBG output 不等同于每次消耗同等数量的物理 entropy，所以不能让一个应用靠高频读取“抽干熵池”；但是服务仍按 output/reseed budget、deadline 和 caller quota 有界服务，防止 CPU、队列和 reseed source 被耗尽；
- success 的线性化点是内部 state/counter 已推进且结果准备发布。reply 丢失、cancel 或调用者死亡时，这段 output 直接丢弃；重试生成新结果，不重放旧字节。因此 `RandomFill` 是 non-idempotent operation，不能被 IPC/gateway 自动重试；
- 服务按内核盖章的 WorkspaceGeneration、ProcessGeneration、PackageInstanceId、endpoint generation 和 EntropyEpoch 做 domain separation。调用者 payload 自报的 workspace、purpose 或 stream id 只能作为附加上下文，不能决定安全域。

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

承载 raw seed、mixer state 和 CSPRNG state 的 MemoryObject 必须标为 SYSTEM-secret、不可分享、不可执行、不可文件 backing、不可 debug/export，并在服务退出或页归还前 scrub。最小实现将这一小组页设为 `Preserve + Wired`，避免 pager/reclaim 把秘密状态当普通匿名页迁出；它仍计入 SYSTEM Entropy Service 的明确配额，不能借“安全关键”申请无界 wired memory。source input 与失败 output scratch 使用同样的清零纪律。

服务崩溃时，旧 endpoint generation 立即失效。replacement 不允许从可能回滚或泄露的普通文件恢复一份旧 DRBG memory image；在持久 secret store/anti-rollback 计数器尚未形成独立契约前，它必须重新取得 approved fresh seed，否则保持 `DegradedNoEntropy`。已经发给应用并被应用写入 data/safe 的随机结果只是应用数据，可以随该数据 rollback；但是 rollback 后再次请求必须来自新鲜服务状态，不能因为恢复了旧 workspace revision 而重放同一 output stream。

clone 同样不复制随机流。父子 workspace 即使拥有相同 PackageRevision、data revision 和 safe revision，也因不同 WorkspaceGeneration/endpoint binding 获得域分离输出。未来若允许 live process checkpoint，必须先定义不可回滚 EntropyEpoch 或 checkpoint-time rekey；在此之前 D37 的“干净重激活”边界保持不变。

### 2.23.6 VERIFY 与开发环境

确定性随机数对测试有价值，但不能作为生产服务中的隐藏分支。VERIFY harness 可以在专用 AssemblyRevision 中绑定一个实现同一 schema 的 deterministic test provider，并固定 seed 复现实验；该 workspace 必须标记 `RandomQuality = DeterministicTest`，且不获得生产 signing、enrollment、secret promotion 或真实外部认证 endpoint。测试 provider 不能被 runtime 根据“真实 RNG 失败”自动选择，也不能让产物声称来自 cryptographic randomness。

QEMU 的 secure NORMAL profile 应显式接入宿主支持的 approved RNG source；没有该设备或 source health 失败时，按同一个 `DegradedNoEntropy` 状态运行，不能用 QEMU 时钟、测试 seed 或 host 脚本常量伪装生产熵。

### 2.23.7 对抗性与失败矩阵

| 场景 | 必须结果 |
|---|---|
| 应用猜测另一个进程的 handle/CallId | typed table + CallerContext 不命中；安全性不依赖随机编号 |
| 普通进程伪造 raw entropy source | 没有approved source Endpoint client，payload也不能自报provider/lease；样本不进入mixer |
| RNG driver 重放 batch 或设备输出卡死 | source identity/generation + batch sequence + health state 拒绝/降级，不能继续标记 CryptoReady |
| 所有 source 缺失或启动期尚未 ready | 系统进入 DegradedNoEntropy；基础本地功能继续，secure operation 返回 EntropyUnavailable |
| 一个应用持续请求大块随机数据 | bounded request、caller quota、output/reseed budget；不能占用 SYSTEM recovery reserve 无限服务 |
| reply 丢失后自动重试 | 原 output 已消费并丢弃；RandomFill 标记 non-idempotent，生成新结果且 transport 不自动重放 |
| workspace snapshot/clone/rollback | 不包含 provider state；新 generation/domain 不能复现父或旧 revision 的 stream |
| Entropy Service crash/restart | 旧 endpoint 撤销；replacement 从 Unseeded 重新取 fresh seed，禁止恢复普通磁盘中的旧 state 假装安全 |
| 恶意 provider 或虚拟化 host 谎报熵质量 | source policy/provenance 只能限制信任面，无法凭 health test 证明诚实；不能满足部署信任假设时只允许 degraded，强 attestation 后置 |
| 诊断、审计或 crash dump | 只记录状态/来源类别/epoch/计量，不记录 raw sample、CSPRNG state 或 output bytes |
| 测试 seed 泄漏到 NORMAL | VERIFY provider 仅存在于专用装配且无生产 signing/enrollment 能力；NORMAL 不设 deterministic fallback |

### 2.23.8 实现顺序与未决数值

最小实现已经先固定QEMU `SOSENTSR/v1` source wire和真实virtio-rng root artifact：4096-byte完整batch、RW Borrow、partial device completion累计、source epoch/sequence和整批失败语义均已有host/cross/ELF证据，但完整十root BootGeneration仍不可达。下一步在Entropy root中固定 `RandomInterface` schema、状态查询、source health/admission、`RandomFill` 的非幂等语义和 `EntropyUnavailable`，再把该root与一个外部 VERIFY deterministic provider分别纳入各自generation；随后做 service crash、source卡死、重复batch、reply丢失、clone/rollback和请求洪泛测试。CSPRNG/mixer算法与版本、seed/reseed阈值、最大请求、per-caller quota、source health policy、EntropyEpoch编码和平台source列表必须形成独立可测试规格，但这些数值不能改变“单一SYSTEM权威、无熵基础系统继续、secure operation fail-closed、provider state不随workspace回滚”的D109不变量。
