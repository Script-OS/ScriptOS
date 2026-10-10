# RandomInterface v1.1

> 状态：**M1 权威规格**。本文固定 `RandomInterface revision 1` 的业务 wire、状态机、
> QEMU production profile 和失败语义。它不把 random bytes 变成 capability，也不授予
> signing、enrollment、identity 或 secret-store 权限。
>
> 当前实现前置门：本接口只允许在 Native kernel ABI v5 的
> `ReceivedInvocationEnvelope v2` 完成硬切换后进入 production artifact；v4/v1 信封不提供
> `WorkspaceGeneration + Endpoint ObjectRef/Epoch`，不得用 payload 或固定启动槽补齐。
>
> 实现状态（2026-08-29）：§10切片1–3已完成。`shared::random_service`提供authority-free canonical
> request/reply codec，`runtime-native`只提供typed Invoke/ReplyCommit组装；独立`entropy-core`已经闭合
> HMAC_DRBG、source health与production/VERIFY状态机。这里仍只到离线 codec/service-core 层，尚未形成
> provenance 完整的 root package artifact（PackageRevision、RootImagePlan/Image 与 signed
> BuildProvenance），更未进入 six-root generation binding 或 QEMU production reachable；当前仍没有
> production-resident SystemSecret mapping、running Entropy root或production Endpoint publication，因而不能据此宣称Random服务可达。

## 1. 身份与版本

| 项 | 固定值 |
|---|---:|
| `InterfaceId` | `[0x534f_5352_414e_444d, 0x0000_0000_0000_0001]`（`SOSRANDM`） |
| `InterfaceRevision` | `1` |
| `OperationSetId` | `0x534f_5352_414e_0001` |
| `DescribeState` | `OperationId(1)` |
| `RandomFill` | `OperationId(2)` |

两项 operation 都只允许 direct `Own` Invoke；`delegation_depth` 必须为零且
`origin == current_sender`。provider 只接受 kernel-minted Receive envelope 中的身份，不接受
payload 自报 workspace、package、process、endpoint、purpose 或 stream id。

`RandomFill` 的生成域固定覆盖：

```text
ASCII "ScriptOS.RandomFill.v1\0"
BootGenerationId:u64le
provider RootRoleId:u64le
caller WorkspaceId:u64le
caller workspace generation:u32le
caller Process ObjectRef slot:u32le
caller Process ObjectRef generation:u32le
caller PackageInstanceId:u64le
received Endpoint ObjectRef slot:u32le
received Endpoint ObjectRef generation:u32le
received EndpointEpoch:u64le
EntropyEpoch:u64le
next OutputSequence:u64le
quality profile:u8
```

以上字段按所列顺序无padding串接；typed ID必须有效，普通标量identity、epoch与sequence均必须nonzero；
ObjectRef的slot 0合法，只有其generation不得为零。这组canonical bytes先经
SHA-256形成32-byte `additional_input`，再进入
HMAC_DRBG Generate。`current_sender` 仍保留在通用信封中供审计；revision 1 不开放 delegated
RandomFill，因此不定义中间代理替 origin 取随机数的授权语义。

## 2. 状态与 profile

`RandomState` 使用以下 `u8` 值，其余值拒绝：

| 值 | 状态 | 语义 |
|---:|---|---|
| 1 | `Unseeded` | 服务已 Ready，但尚未完成首个 production seed pair |
| 2 | `DegradedNoEntropy` | 首次 seed 前没有可用的 approved healthy source；基础本地系统可继续 |
| 3 | `CryptoReady` | production DRBG 已 seed/reseed，可满足 `Cryptographic` |
| 4 | `ReseedRequired` | 旧 state 不再允许输出，必须先取得 fresh reseed |
| 5 | `DeterministicTestReady` | 仅专用 VERIFY provider；绝不能出现在 NORMAL package/policy 中 |

`RandomProfile`：

| 值 | profile |
|---:|---|
| 1 | `HmacDrbgSha256Rbg2NpV1` |
| 2 | `DeterministicTestV1` |

`RandomQuality`：

| 值 | 请求质量 |
|---:|---|
| 1 | `Cryptographic` |
| 2 | `DeterministicTest` |

production provider 固定 profile 1，只接受 quality 1；VERIFY provider 固定 profile 2，只接受
quality 2。revision 1 没有 `BestEffort`、弱随机或运行时 fallback。

`EntropyEpoch` 是 provider-local `u64`：未 seed 时为零，首次 production seed 成功变为 1，
以后每次成功 reseed 严格加一；达到 `u64::MAX` 时服务 fail-stop 并由新 Process generation 从
`Unseeded` 重启，禁止回绕。`StateSequence` 是非零 `u32`，首次公开 `Unseeded` 为 1，每次公开
状态改变严格加一；耗尽同样要求服务重启。`OutputSequence` 是每次成功执行 HMAC_DRBG Generate
前分配的非零 `u64`，无论 reply 是否成功送达都不回滚、不复用；若下一次分配将超过
`u64::MAX`，服务必须在 Generate 前 fail-stop，由新 Process generation 从 `Unseeded` 重启。

production转换固定为：Ready先公开`Unseeded`；首次source尝试失败转`DegradedNoEntropy`；任一未seed
状态取得完整seed pair后转`CryptoReady(new epoch)`；CryptoReady触发hard threshold或当前source被
quarantine时先转`ReseedRequired`并停止输出；fresh reseed成功再转CryptoReady。相同状态内的source重试、
DescribeState和普通Generate不推进StateSequence。service死亡不产生可查询终态，旧Endpoint直接撤销，
replacement以新的Process/Endpoint generation从Unseeded开始。

## 3. DescribeState

request 固定为：

```text
inline_count = 0
descriptor_word_count = 0
attachment_count = 0
expects_reply = true
```

success reply 的两个 inline words 为：

```text
word0 bits  0..7   RandomState
word0 bits  8..15  RandomProfile
word0 bits 16..31  reserved = 0
word0 bits 32..63  StateSequence (nonzero)
word1               EntropyEpoch
```

`Unseeded/DegradedNoEntropy` 必须返回 epoch 0；`CryptoReady/ReseedRequired` 必须返回非零
production epoch；`DeterministicTestReady` 必须返回 profile 2 和非零 test epoch。查询无副作用，
不能隐式取 source、推进 state sequence 或等待 CryptoReady。

## 4. RandomFill

request 固定为：

```text
inline_count = 2
inline[0] = requested length, 1..=65536 bytes
inline[1] = RandomQuality; high 56 bits = 0
descriptor_word_count = 1
descriptor[0] = 0
attachment_count = 1
attachment[0] = Buffer, TransferMode::Borrow,
                rights = Buffer.Read | Buffer.Write
expects_reply = true
```

revision 1 不允许 subrange 授权：`buffer_offset` 必须为零，live Buffer window 必须是只为本次输出
新建的 dedicated window，长度 exact 等于 `align_up(requested_length, 4096)`，且在铸造/传输前整个
window 已清零。provider 只写前 `requested_length` bytes 并保持 page padding 为零；typed Native/WASI
wrapper 不得把含有调用者其它数据的 window 传入，也不得复用尚未重新全窗清零的 Buffer。Buffer 必须由
SYSTEM MM 以 exact Endpoint binding 铸造成 `WriteTransferred`：Receive publication 前撤销 caller
window，provider 获得 resident RW+NX projection。RISC-V 没有 write-only user leaf，因此 Read right
只是实际可写映射的机械要求；dedicated-zeroed window 收束了同一 MemoryObject 内的读取面。M1 bulk
仍拒绝永久 `Move`、`Send`、`Delegate` 和一项 invocation 内第二枚 bulk Buffer。面向普通指针/slice的
Native/WASI wrapper只在terminal Success并恢复owner mapping后，把前requested_length bytes复制到用户目标；
失败路径不触碰用户目标。

长度0不进入service：Native/WASI adapter在确认目标range为空后本地成功返回，不消耗CallId、quota、
OutputSequence或DRBG state；把zero-length请求发送给provider属于`InvalidRequest`。

success reply 不携带 result attachment，两个 inline words 为：

```text
word0 = EntropyEpoch (nonzero)
word1 = OutputSequence (nonzero)
```

成功线性化点是：HMAC_DRBG state/counter 和 `OutputSequence` 已单调推进，完整 requested window
已经写完，且同一 invocation 的 terminal success 即将提交。reply 丢失、caller cancel 或
TakeResult 丢失不能重放旧 bytes；调用方重试必须建立新 CallId 并取得新 OutputSequence。
`RandomFill` 因而是 non-idempotent，runtime、gateway 和 transport 都不得自动重试。

provider 在生成前完成 shape、identity、state、deadline、quota 与完整 Buffer window 验证。生成前失败
没有写入 effect，而 dedicated window 本来就必须全零。state/counter 一旦推进就绝不回滚；此后若不能
提交 success，provider 必须先清零整个 live window 再结束，或让 custody 进入 terminal revoke，
禁止把可能含 partial output 的 window恢复为普通可用 Buffer。NORMAL endpoint 的 terminal policy 必须
证明 reply/cancel/deadline/provider-death/D90 都满足该规则后才能发布。

machine-approved RandomFill invocation rule固定
`BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke`。bulk custody尚未Published时失败保持零effect；
一旦Published，只有provider Reply赢得terminal才执行普通return/owner restore，且任何failure Reply都是
服务对“生成前未写入，或整个 live window 已清零”的受信声明。cancel、deadline、provider death、D90及其它
non-Reply terminal一律把Buffer和provider projection推进terminal revoked，不恢复owner mapping；后续只能
由SYSTEM MM按typed cleanup/scrub路径回收，caller不得继续解析旧handle。该disposition进入完整
InvocationPolicy/PolicySetDigest，不是runtime flag；block/store等需要普通return的operation继续使用另一
枚closed enum值，不能共享默认分支。

## 5. provider status

`provider_status:u32` 只允许：

| 值 | status | inline result |
|---:|---|---|
| 0 | `Success` | `[EntropyEpoch, OutputSequence]`，均非零 |
| 1 | `InvalidRequest` | `[0,0]` |
| 2 | `NotAuthorized` | `[0,0]` |
| 3 | `EntropyUnavailable` | `[0,0]` |
| 4 | `ReseedRequired` | `[0,0]` |
| 5 | `ResourceExhausted` | `[0,0]` |

未知 status、failure 携带非零 inline、任何 result attachment 或 noncanonical transport/delivery
组合都必须由 typed decoder 拒绝。deadline/caller death/Reply 竞争的最终结果仍由通用 IPC terminal
事实决定，业务 status 不能伪造 transport success。

status选择固定：shape/range/保留位错误为InvalidRequest；delegation、错误quality/profile或caller policy
不匹配为NotAuthorized；`Unseeded/DegradedNoEntropy` 尚未完成后台 seed 时立即为
EntropyUnavailable；已经进入ReseedRequired但fresh reseed失败为ReseedRequired；provider私有有界slot
不足为ResourceExhausted。可由
kernel先行决定的queue full、deadline、cancel、caller/provider death继续使用transport status，
不得伪装成同名provider status。

## 6. production DRBG profile

M1 production profile 固定为 NIST SP 800-90A Rev.1 的 HMAC_DRBG，哈希为 SHA-256，声明安全强度
256 bits，`prediction_resistance_request = false`。C3 virtio-rng 是 machine-approved、host-backed
non-physical source；整体设计与 SP 800-90C 的 RBG2(NP) 形态对齐，但 ScriptOS 不宣称该 source、
health screen 或组合已经通过 NIST/FIPS validation。

production source profile 不来自业务 reply 或调用者参数。
`SourceProfileId::VirtioRngConditionedV1 = 1:u32`是exact `SOSENTSR/v1 + scriptos-rng PackageRevision +
machine source policy` tuple的确定性语义常量；现有machine profile批准完整tuple并由其digest覆盖，不再
增加一份可分歧的profile字段。以下`source_profile_id`均指这个little-endian常量。

首个 `CryptoReady` 必须取得两个连续、通过 §7 screen 的完整 4096-byte batch：

1. `entropy_input = SHA-256("ScriptOS.EntropySeed.v1" || source_profile_id:u32le ||
   source_epoch:u64le || batch_A_sequence:u64le || batch A)`；
2. `nonce = first 16 bytes of SHA-256("ScriptOS.EntropyNonce.v1" || source_profile_id:u32le ||
   source_epoch:u64le || batch_B_sequence:u64le || batch B)`；
3. personalization 覆盖 BootGeneration、RootRoleId、`source_profile_id`、source epoch、两项 batch
   sequence、两项 batch digest 和 `RandomProfile=1:u8`；
4. Instantiate 成功才把 `EntropyEpoch` 从 0 推到 1 并发布 `CryptoReady`；A/B 原始 bytes 随即清零。

source epoch 提升或同 epoch 出现向前 sequence gap 时，旧 DRBG 先进入 `ReseedRequired`。服务以建立
新baseline的batch A及其下一项exact consecutive batch B执行同一套Instantiate，personalization再加入previous
EntropyEpoch 和当前 OutputSequence；新 state 完全形成后才原子替换旧 state，将
`EntropyEpoch N -> N+1`，而 `OutputSequence` 继续单调、绝不重置。M1 不支持同一 BootGeneration
内的 source provider live rebind：provider 死亡会撤销 sealed client binding，本代 Entropy 保持
`ReseedRequired`，由新 BootGeneration 重建完整 root 图；业务 reply 不补报或自报 provider generation。

同一 healthy source epoch 上的普通 reseed 使用下一项连续完整 batch，以上述 seed-domain SHA-256
作为 entropy input，并把 next EntropyEpoch、source epoch/sequence、固定 source profile 和
RandomProfile 纳入 additional input；成功才将 `EntropyEpoch N -> N+1`。以下任一条件在下一次
Generate **之前**触发 hard reseed：

- 自上次 seed/reseed 起已经成功 Generate 65,536 次；
- 累计输出将超过 64 MiB；
- trusted BootMonotonic 已经过 600 秒；
- BootMonotonic clock epoch 改变；
- source health/sequence 失效。

hard threshold 到达后不得再从旧 state 输出。首次 Instantiate 与 source-gap 恢复由
service-owned orchestration 执行，每个 attempt 有 400ms absolute window、50ms CPU ceiling，其中每次
source 调用另受 100ms ceiling；400ms 包含两次 source wait、IPC/调度/bulk-return/reply-commit 余量。
普通 reseed 发生在 service-owned attempt 或已经进入调用时，只能取 caller absolute deadline、250ms
RandomFill ceiling 与 100ms source-call ceiling中的更早边界；不能完成则返回 `ReseedRequired`，不挂起
invocation。

HMAC_DRBG Known-Answer Tests 必须使用正式算法路径；VERIFY deterministic provider 是另一
PackageRevision/AssemblyRevision，不允许在 production binary 中以 flag、固定 seed 或 source 失败分支选择。

### 6.1 派生字节串与 `entropy-core` 边界

所有 HMAC_DRBG 输入都按下列顺序直接串接；ASCII domain 包含末尾 `\0`，整数均为 little-endian，
没有结构体 padding、长度前缀或可选字段。初次 Instantiate 的 personalization 固定为：

```text
ASCII "ScriptOS.EntropyInstantiate.v1\0"
BootGenerationId:u64le
provider RootRoleId:u64le
source_profile_id:u32le
source_epoch:u64le
batch_A_sequence:u64le
batch_B_sequence:u64le
SHA-256(batch A):[u8;32]
SHA-256(batch B):[u8;32]
RandomProfile:u8 = 1
```

source epoch 提升或同 epoch gap 后的两批重建使用独立 domain
`"ScriptOS.EntropyReinstantiate.v1\0"`，随后字段与上表相同，再依次追加
`previous EntropyEpoch:u64le` 和 `current OutputSequence:u64le`。初次 seed 与重建不得用“是否追加字段”
解释同一个 domain。普通同 epoch reseed 的 `entropy_input` 仍按本节前文的
`ScriptOS.EntropySeed.v1` 形成；它的 32-byte additional input 固定为下列 canonical bytes 的 SHA-256：

```text
ASCII "ScriptOS.EntropyReseed.v1\0"
BootGenerationId:u64le
provider RootRoleId:u64le
source_profile_id:u32le
source_epoch:u64le
batch_sequence:u64le
SHA-256(batch):[u8;32]
next EntropyEpoch:u64le
current OutputSequence:u64le
RandomProfile:u8 = 1
```

`RandomFill` 的 32-byte Generate additional input 正是 §1 所列 canonical bytes 的 SHA-256；production
只接受并编码 `quality profile = 1`，deterministic test provider只接受并编码2。任何输入 identity、epoch、
sequence 或加法即将回绕，都必须在调用 HMAC_DRBG 前失败；ObjectRef slot 0仍然合法。

实现新增唯一的 `crates/entropy-core`：它是 `no_std`、无 heap、无 authority 的纯机制 crate，内部只有
HMAC_DRBG-SHA-256、conditioned-source screen/ring、上述域编码以及 production/deterministic 状态机。
它不得依赖 Endpoint/Buffer/Clock handle，不接收 raw VA/GPA，不读取时钟或设备，不提交 Reply，也不持有
quota、mapping、custody、scrub 或 Ready authority。调用方只可喂入已经由服务权威验证的 identity 与
BootMonotonic observation；core 的成功 receipt只是非权威事实。

`entropy-core` 固定使用 RustCrypto `hmac 0.13`、`sha2 0.11` 与 `zeroize 1.9` 的
`default-features = false` 形态，不自研 SHA/HMAC。secret-bearing类型不得实现`Clone`、`Copy`、`Debug`或
任何序列化；Drop时zeroize K/V、provisional seed与digest ring。这只是进程内纵深防御，不替代
SystemSecret整页隔离和D90 exact scrub，因为编译器spill、调用栈与外部borrowed source页仍由服务/内存契约
负责。core借用exact 4096-byte source batch但不保存raw bytes；调用返回后无论成功失败都由caller清零
source scratch。

状态线性化规则固定如下：

- source screen先完整验证，再一次性更新epoch/sequence/ring；失败不得留下半项ring或provisional state；
- 首批或gap批只形成provisional seed fact，下一项exact consecutive batch才以候选DRBG原子替换旧state；
- 同健康epoch的普通reseed先形成候选状态，成功后才同时推进EntropyEpoch并归零reseed预算；
- Generate在写输出前预检状态、长度、OutputSequence、次数/字节/时间/ClockEpoch门；一旦开始则算法路径不可
  再返回普通错误，K/V、DRBG reseed counter、次数、字节和OutputSequence作为一个effect推进；没有rollback API；
- dropped receipt、reply丢失或caller cancel不回滚该effect；下一次Generate必须得到新sequence和新bytes；
- EntropyEpoch、StateSequence、OutputSequence或内部counter耗尽进入不可恢复exhausted，调用方必须终止
  当前Process generation，不能映射成可重试provider status；
- current QEMU M1的BootMonotonic为10MHz，因此600秒门等于`6_000_000_000` ticks；tick回退、epoch变化或
  checked arithmetic失败都先转ReseedRequired。其他clock rate必须以新的machine/profile契约显式修订，
  不能通过普通运行时参数改变这项安全门。

core的source health输出只暴露`baseline/consecutive/gap/quarantined/provider-lost`等非secret分类，不暴露
raw batch、batch digest、provisional seed或K/V。provider-lost是本实例不可恢复终态：即使随后看到更高source
epoch也拒绝；普通quarantine才允许以更高nonzero epoch且sequence=1重新建立baseline。

VERIFY 的 `DeterministicTestV1` 也固定为HMAC_DRBG-SHA-256，但不声称entropy：独立test package把公开
48-byte seed `00,01,...,2f`编入自己的PackageRevision，前32 bytes作entropy input、后16 bytes作nonce，
personalization为ASCII `ScriptOS.DeterministicTest.v1`。它在ordinary Ready时直接发布
`DeterministicTestReady, StateSequence=1, EntropyEpoch=1`，不持有`SOSENTSR` client或production
signing/enrollment capability。Generate仍使用§1 caller domain和单调OutputSequence，因此同一test
package、BootGeneration、endpoint与caller domain可复现；改变公开seed、generation、endpoint或caller
identity会有意改变stream。package/assembly差异本身由下述exact admission隔离，不伪装成未编码的stream域。NORMAL
manifest必须按exact package/policy拒绝该provider，不能只靠调用方请求quality区分。

## 7. QEMU source admission 与 catastrophic screen

`SOSENTSR/v1` 返回的 4096 bytes 已是 host/virtio 层提供的 conditioned output。guest 侧没有 raw
noise sample 或 min-entropy model，所以以下规则只能发现明显卡死、重复和传输故障，**不能**被描述为
SP 800-90B entropy assessment：

1. Endpoint/Process generation 由sealed initial handle graph和kernel invocation binding固定；source业务
   reply不重复暴露provider ObjectRef，payload也不能自报provider；M1不做同generation live rebind，
   provider死亡使本代source永久不可用；
2. 在现有`ProviderLost`和quarantine gates允许观察、且该批通过本节全部source health与digest screen后，
   尚未初始化的source或严格更高nonzero `source_epoch`的首项接受任意nonzero `batch_sequence`：sequence 1
   建立正常baseline，sequence大于1标记为forward gap并建立provisional baseline；不回填或重放未观察批次。
   已观察的同一epoch只有exact `last_sequence + 1`可作为正常连续项；更大的sequence只允许按下段forward-gap
   恢复规则成为provisional baseline；小于或等于`last_sequence`、epoch regression、sequence零值及所有
   算术回绕都拒绝；
3. 每批至少出现 32 个不同 byte value；
4. 按 little-endian 解析的 512 个 `u64` 中，不得出现连续 4 个相同 word；
5. SHA-256 batch digest 不得等于当前 source epoch 内最近八项 accepted batch digest 中的任何一项；
   ring 未满前只比较已占用槽，满后按 sequence 替换最旧项。

首次观察尚未初始化的 source 或首次观察更高 source epoch 时，sequence 1 建立正常 baseline，sequence
大于 1 建立带 gap 标记的 provisional baseline；更高 epoch 的首项通过 screen 并接受时仍清空旧 epoch 的
digest ring，再记录该项。该项与后续 forward gap 一样只建立一个 provisional baseline；服务必须再取得同 epoch 的 exact
`last_sequence + 1` 才能组成 seed pair，单项不得成为 CryptoReady。旧 sequence、重复 sequence、零值、算术
回绕、screen 失败或 ring 内 digest 重复仍会 quarantine 当前 source epoch；quarantine 仍只能由更高 nonzero
source epoch 恢复。
provider death 不在本代 rebind。gap 可能来自 lost reply，因此不永久 quarantine endpoint，但旧 DRBG 已到 hard
reseed 门时仍不得继续输出。
`ProviderLost`是本代终态：后续零epoch/sequence等非法metadata也不能把它降为可恢复的quarantine，
更高source epoch或健康双批不能重新启用这个provider。

## 8. 有界资源与 Ready 边界

QEMU M1 policy 固定：

- 一个 service thread，同一时刻最多执行一个 request；
- Endpoint queue capacity 16；每个 origin 最多一个 outstanding invocation；
- `RandomFill` 最大64KiB；单次调用最大250ms BootMonotonic window。首次seed不在该调用内串行完成，
  由上述400ms service-owned attempt主动预取；Unseeded/Degraded caller立即得到EntropyUnavailable；
- operation budget unit的语义粒度固定为4KiB，但M1的sealed
  `InvocationPolicyRuleProfile`只表达每个operation的静态admission cost：DescribeState计1，RandomFill按
  单次上限保守计16。provider仍独立拒绝0或大于64KiB的length；kernel不能从未类型化的inline word临时
  改写policy decision。按`ceil(length/4096)`精确计1..16需要后续为policy schema增加经过摘要绑定的typed
  derivation并整体升版，不能在v1.1里靠runtime特判补入；
  每项invocation的QEMU CPU reservation ceiling为50ms，等待source的时间只消耗deadline不消耗CPU额度；
- Entropy通过`ProcessSelf::DescribeBootContext`取得BootGeneration/role/workspace，但不需要也不猜测自身
  Process ObjectRef；provider实例隔离由每次RandomFill envelope中的Endpoint ObjectRef/Epoch完成；
- DRBG state/counters/provisional digest恰占一页SystemSecret，source scratch另占一页4096 bytes
  SystemSecret并使用machine-approved `WriteTransferred` bulk profile调用`SOSENTSR/v1`；
- 一页exact Ordinary control scratch只服务Receive/TakeResult/descriptor；任何secret-bearing byte不得写入；
- 所有 queue、DRBG、source、output 与审计资源预先有界；SYSTEM recovery reserve 不借给普通 caller。

Entropy root 的 ordinary BootRoot Ready 固定发布 `Unseeded, StateSequence=1, EntropyEpoch=0`。Ready
只证明 exact package/handles/secret mappings/source Buffer/Random Endpoint 与 event loop 已安装，绝不等于
`CryptoReady`。服务必须在 Ready 后启动 service-owned seed attempt；`RandomFill` 不驱动首次 seed。
seed attempt是持有source InvocationHandle的有界异步状态机，不占用caller Invocation、也不在等待source时
阻塞Endpoint receive；单service thread用同一WaitCore同时等待source terminal与Random request readiness。
`DescribeState`一旦出队就只返回当前observation，不等待CryptoReady或隐式推进source。

服务 crash/restart 不恢复 DRBG state、EntropyEpoch 或 provisional source state；旧 endpoint generation
撤销，新 Process generation 从 `Unseeded` 开始。workspace snapshot/clone/rollback、raw-store、lore、
普通 crash dump和debug/export都不得包含这些 bytes。

## 9. SYSTEM-secret realization

`SYSTEM-secret` 不是新的 HandleType，也不由运行时配置补写。`RootImagePlan v3` 的每条 mapping
直接声明闭集 `MemorySecurityClass::{Ordinary,SystemSecret}` 需求；64-byte mapping record保持不变，
原permissions `u16`低octet只用bits0..2编码RWX，高octet编码class：`0=Ordinary,1=SystemSecret`，
其余class值与低octet bits3..7必须拒绝。v2/magic2 decoder
随 v3 硬切换删除。生产 `MachineBootRootProfile` 已 exact 批准完整 `root_image_plan_digest`，semantic
verifier再按 root role核对所需 class，所以不增加第二份 mask 或 `MachineSecretProfile`。

materializer 必须把 class 带入
`MappingObjectBinding`、object/layout/import/resident/materialization digest 与 D90 reclaim。Entropy root
的stack、DRBG state/provisional digest与source scratch必须标记SystemSecret；sealed RX/RO image、只读
StartupData和一页exact control scratch保持Ordinary。control scratch只承载Receive/result bytes、descriptor
和不含secret的协议计数，不能存raw sample、DRBG state或output；否则
`ProcessSelf::SnapshotControlBuffer`按class拒绝后服务将无法自举。除这项明确control mapping外，初始
RootImagePlan不得出现额外writable mapping。invocation期间临时发布的caller Ordinary bulk projection
不属于初始plan，仍只能按§4 exact custody生存。secret mapping 必须
`Private + Preserve + Wired + RW + NX`、zero-backed、受明确 SYSTEM charge、不可 file-back、不可
ReadBorrowed/general share、不可 snapshot/clone/lore/debug/export，并在 backing 复用前取得 exact scrub
receipt。当前不存在的 dump/debug/export route 继续 fail closed，不能因“尚未实现”省略 classification。
其中Wired由RootImagePlan v3 header的`WIRED_ONLY`派生，SystemSecret自身确定性派生Private+Preserve；
wire不再增加一份可由producer选择且可能分歧的Preserve标志。

`ProcessSelf::SnapshotControlBuffer`、一般non-DMA Endpoint bulk、DMA、debug和content-export gate都必须从 exact
MappingRecord/ResidentPage claims重查 class，不能因为 caller 本来拥有可读 mapping 就复制
`SystemSecret`。唯一 M1 共享例外是 source scratch 对 exact approved `SOSENTSR/v1` provider 的
`WriteTransferred` invocation：owner window先撤销，provider只在该 invocation 内写，terminal 后恢复给
Entropy service；scratch 在每次 Invoke 前必须全页清零，样本被 ingest 后再次立即全页清零。它不允许
caller/provider并发可见，也不把 secret mapping
变成可委托的通用 Buffer。

source success只有完整4096-byte batch与exact epoch/sequence同时通过§7后才允许ingest。partial、failure
Reply、timeout、cancel或provider death都不得把scratch内容输入DRBG；若custody正常归还，Entropy必须先取得
全页custody，并在同一受信服务状态机内逐字清零整页、确认zeroed state后才能复用；若无法归还或完成清零，
则scratch与backing保持Revoked/Quarantined直到generic typed D90 cleanup完成。每次正常归还后的复用不新增
Entropy私有scrub receipt/API；typed exact scrub receipt只属于backing跨owner回收、generation复用与D90。
这里不把SystemSecret开放成一般bulk class。

当前 D90 address-space teardown 已沿 generic typed owner 链闭合：冻结并 detach 后进入
`DetachedAwaitingScrub`，lifecycle 为每个 resident page 生成 exact scrub request，只消费匹配的
`ScrubbedResidentReceipt`，全部完成后才允许 reclaim/recycle。generation owner 在同一链调用
backing scrub，并将 exact receipt 交回 lifecycle。原 C4 出口记录覆盖十一根 production-root
启动及其所列故障闭包；D90 审计与 Entropy/RNG 审计分别记录了 host lifecycle receipt 证据和本次
源码对照。它们不证明本轮重新运行了 guest/物理清零，也不覆盖 ordinary user、所有 pager replacement、
SMP 或真实硬件持久性验收。SystemSecret 仍须隔离至 generic typed cleanup 完成；无法完成时保持
Quarantined 且不可复用，禁止为 Entropy 增加私有 reclaim 旁路。详见[Entropy/RNG E19](../../../openspec/changes/poc-to-target-cutover/reviews/20261003-entropy-rng.md)、[D90 审计](../../../openspec/changes/poc-to-target-cutover/reviews/20261003-d90-completion.md)及[原 C4 出口](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)。

## 10. 实现与验收切片

实现必须按以下互不冒充的切片推进：

1. Native ABI v5：`WorkspaceGeneration` 贯穿 StartFact/SealedCaller，Receive envelope v2 增加 exact
   Endpoint ObjectRef/Epoch；删除 v4/v1 decoder，不保留双轨。
2. shared `RandomInterface` codec、runtime typed wrappers和 hostile wire tests；此时仍无 production root。
   **已完成（2026-08-29）**：唯一codec拒绝delegation/caller drift、未知quality/status、脏保留位、
   非canonical Buffer descriptor与request/reply operation错配；runtime没有任意call escape hatch。
3. 无权威 `no_std` DRBG/health/state core：SP 800-90A KAT、sequence/gap/reseed/overflow/reply-loss tests。
   **已完成（2026-08-29）**：唯一`entropy-core`关闭default features并只依赖RustCrypto
   `hmac/sha2/zeroize`；production与deterministic test使用不同Rust类型，不存在运行时mode flag。
   source screen、provisional pair、普通reseed与候选DRBG替换失败原子，Generate只在全部preflight通过后
   产生不可回滚effect；NIST CAVP/PDF KAT、全部hard gate、counter exhaustion、quarantine/recovery、
   provider-lost和dropped receipt已经由host测试覆盖，并在标准RV64与exact ScriptOS target交叉构建。
4. `scriptos-entropy`静态 service implementation、secret mappings、source bulk、InitialHandlePlan、Ready
   contract与 machine policy；随后形成 provenance 完整的 root package artifact，但仍不进入运行时。
5. 先闭合 D90 production closure，再完成 Entropy 的静态 service implementation；随后把
   PM/MM/Audit/block/virtio-rng/raw-store/Entropy 的 exact 七根 profile/manifest、signed bundle/raw image
   接入 `formal-c3`，再经 materialize/StartCommit 发布 `Ready(Unseeded)`，随后 source loop 才能从
   virtio-rng 获取批次并最终到 `CryptoReady`；才允许 QEMU NORMAL/VERIFY 故障矩阵。
6. Package Store/Identity/Credential/bootstrap assembler不进入C3。它们只在C4的新generation中与前七根
   一次形成exact十一根，并准备默认唯一normal workspace的装配输入（不激活用户workspace）；禁止把后四根以占位、可选root或兼容分支提前塞回C3。

参考算法与术语边界：

- [NIST SP 800-90A Rev.1](https://csrc.nist.gov/pubs/sp/800/90/a/r1/final)
- [NIST SP 800-90B](https://csrc.nist.gov/pubs/sp/800/90/b/final)
- [NIST SP 800-90C](https://csrc.nist.gov/pubs/sp/800/90/c/final)
