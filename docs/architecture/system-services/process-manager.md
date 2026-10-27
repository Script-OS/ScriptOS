# 控制面监督与崩溃恢复（原 §2.15）

> **M1合同（D139）**：基础健康闭包仅PM/MM/Audit；同一已认证输入中的固定WorkspaceSeed在OSReady后执行。PM消费exact permits，不解析上层DAG。每VM只有一个assembler，不执行M1 BootRoleLease热交接。下文v1统一root失败规则是C3/C4历史合同；M1按已批准profile区分Foundation与WorkspaceSeed，seed失败停止对应就绪/上层依赖，Foundation失败才进入原根失败路径。详见[M1运行组成](../lifecycle/m1-runtime-composition.md#2-三个启动阶段与第一个assembler)，不得只删旧root而保留旧授权/健康检查。

## Native24 ordinary 回收与 Completion 保管范围

当前 sealed/current PM 通过原 canonical CoordinateReclaim capability 调用
[Observe/Progress/Read/ACK](../../interfaces/kernel-abi/native-abi-v24.0.md)。原32项 raw+epoch cache、physical
Discover cursor与一个 client保留selected target/exact TrapCall；先Observe，保存真实exit/sequence，
下一turn才Progress，每turn最多一次回收syscall。保存规范结果后才轮转，持续canonical时覆盖既有32项
至多64次Observe/Progress调用机会；Completed后的Read/ACK另占turn，不构成时间或完成期限。known StartPending且pending_call=None可交替回收，
fresh Discover仍等原request boundary；旧unknown Start/Discover先处理。

unknown/noncanonical保exact call，不fresh Clock/Discover/Receive/Acquire/Close/ACK/其他Progress，
只retry/Yield；canonical timeout/epoch拒绝允许刷新同target/exit/expected的尝试deadline，不能推此前absent。
known Kernel Pending/Unsupported可轮转，原HS/VM责任仍归原journal。实际PM terminal-only的canonical
ProcessExiting允许PM请求自己的ExitDeclare，不ACK/Close目标。Endpoint和已知ordinary StartPermit
Wait使用本地1_000_000 BootMonotonic ticks poll预算，无Hz/ms含义，原Boot请求窗口与Commit/Reply权威不变。

active物理lane限同workspace的普通非Root SYSTEM、原AS-owned initial Output/Private lease，支持
nonbulk provider IPC/真实wake、原D130/页闭合/backing ACK和typed final release。实际caller retained
Invocation、bulk/runtime layout、未完成Device等返回明确Unsupported。观察counter属于原ExitRecord/
SlotTombstone，仅计已确认合同单位；它不代表每个内部效果，尤其Deviceprefix无counter变化不证明无效果。

Native24在原32项cache每行保管完整1280B Completion、单调序号和ACK状态；全部字节先接受，后继turn才exact ACK。
unknown Read保同VA/同storage，canonical timeout仅刷新attempt，窗口仍不交Receive；ACK unknown保原pair，
严格更高代actual bound history只作HistoryReplaced观察，保旧完整事实/cap，不记ACK成功。最后行接受即Full/noACK，
序号耗尽则不接受；两者走原PM fatal自身ExitDeclare→Unhealthy。实际HTable可先满，原no-grant背压与32行日志满分列。
Native24时的Assembler持久consume/确认→typed Close/日志回收缺口由下节v3有限子片交付；完整Unhealthy资源尾仍未完成，PM RAM事实不跨本代PM死亡恢复。
下文相应条款是必须满足的完整合同，不由本片保管或Host测试自动签收；旧StartPending
Unhealthy收尾、新provider publication和caller/bulk admission也仍是独立责任。SDK/PM binary full tests、
Source Runtime测试编排和实际Native linked成本分别给证据，不拼接声称真实PM binary/Kernel同Runtime动态联跑或Guest/M1完成。

## Process Manager service v3.0：正常首 ordinary 持久消费

当前接口见[Process Manager interface v3.0](../../interfaces/service-protocols/process-manager-v3.0.md)。该服务版本从revision 2硬切到3，KernelABIRevision保持25；Start使用216..456B descriptor、13-word CoreInitialPlan revision2，以及StartPermit、Namespace与至多六个typed extras的同批Move。

PM仍以原32项 RAM DeathJournal 接收完整 CompletionRecord，并先执行 Kernel exact ACK。Assembler随后将原完整记录按三块读取，在同一 live boot generation 内用 RawStore immutable ObjectPut、per-object retention Ref 与独立业务 Head CAS 建立持久历史；仅在完整 durable CAS 已知成功后，才向 PM Confirm 原sequence、完整 outcome word 和正文 digest。PM验证后 typed Close 自己持有的原 Coord；只有 Close 已知成功才清原 cache/journal 行并发布 last-consume receipt/Reply。历史链或ObjectIdentity本身不构造RawHandle，也不替代新一代target身份。

同步 RawStore helper 不能充当跨IPC的持久游标。实现可用同步调用序列或显式保存的live事务栈，但必须保留同一durable intent、operation id、exact Raw Invocation/Buffer/owner window及阶段；unknown在typed decoder边界立即冻结该custody，不自动Snapshot/Start/TakeResult重放，不换operation id/Head基线，也不把deadline当完成。canonical Wait timeout/epoch mismatch沿原Cancel/grace后仍hold，不Take/Close或推进后继写。本片正常首ordinary的严格Guest与Host33次原行复用分别通过，见[实施与证据](../../../openspec/changes/c5-native-application-launch/evidence/20261020-ordinary-completion-consume.md)；parent task174的真实profile日志满/Unhealthy收口及完整M1仍开放。


> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.15 控制面监督与崩溃恢复

### 2.15.1 监督根：PM 执行 BootServiceSet

ScriptOS 不另设通用 supervisor 进程。每个 workspace boot generation 的 PM 是该 generation 的首个 VU 进程和生命周期根；SYSTEM Package Store workspace 也使用同一机制。PM 的 root supervision 权威完全来自 immutable `BootServiceSet`，不是 PM 内置的包名、路径或环境策略。

D132明确该规则按本机 SoS 内核实例应用：每个 PM 只管理本 kernel 的 Process/Thread 和 D90，
与本地 MM/Audit 形成互不重叠的对象管理域。HiveBase 只接收可信的 VM 生命周期/资源事实，
不变成全机 PM。下文 C3/C4 七根/十一根属于 SYSTEM boot generation，不能当作 normal VM
本地 root roster，也不能让一个 PM 通过同值 ProcessId 或跨 VM 消息直接操作对端对象。

`BootServiceSet` 是 boot generation 签名内容的一部分。下列 v1 字段描述 C3/C4 历史合同；
M1 的 root 分类与失败范围按 D139，不能把旧统一健康规则套给 WorkspaceSeed：

```text
BootServiceSet
  GenerationId
  RootProcessSpec[]

RootProcessSpec
  RootRoleId
  RootImagePlan: BootObjectRef + digest + wired layout
  ExecutionIdentity
  InitialHandleTableDigest
  StartAfter: RootRoleId[]
  M1FailurePolicy = StrictGenerationUnhealthy   # C3/C4 v1 固定语义，不是磁盘可选字段
```

字段语义：

- `RootRoleId` 是 generation 内稳定角色，不是 `/bin` alias、PackageId 或 IPC 名；
- `RootImagePlan` 的 BootObjectRef 是 bundle 内部 offset/range，不是尚未存在的运行期 handle；它必须指向 persistent raw store 受保护 boot slot 中被 boot generation 验证的 exact sealed bytes 与 wired 初始布局。QEMU 只挂载磁盘和承载 firmware，不提供 root executable source，PM 也不能换成“同名最新版”；
- `ExecutionIdentity` 和 `InitialHandleTableDigest` 是 boot handoff 已经 seal 的
  StartCommit 输入；PM 只能把 exact generation 的 root permit 交给内核消费，不能
  填写、替换或扩张任一身份/授权字段；
- `StartAfter` 只表达固定 bootstrap 顺序，不承担普通 package dependency resolution；
- C3/C4 v1 不接受 bundle 自选 restart/backoff/health 解释：root StartCommit 只证明已启动，后续
  service Ready 由 exact typed interface 证明；任一 root 启动失败、死亡或 required Ready
  失败都执行固定 `StrictGenerationUnhealthy`。D139 M1 的 root 故障归因中，只有 Foundation 失败触发整代
  Unhealthy；WorkspaceSeed 的同类失败保留 exact 终态并停止受影响依赖。预算化原地 restart/HealthContract schema
  在 replacement/page/store recovery 能闭合后以新 version 定义，不能从 reserved bytes
  或 PM 本地默认值猜出。

root bundle 的读取不能依赖尚未启动的 block/store root。HiveBase machine generation 按
D123 内嵌 exact `BootMachinePolicy`，从 D121 已发现资源中唯一选择 boot device并绑定两个
control page、A/B slot、trust roster 与 attempt ceiling；磁盘不能自报 selector、key 或扩大
range。HiveBase boot 层持有一个仅在 machine boot handoff 前有效的 boot-only block reader：
它只能读取 policy 固定的受保护 LBA/range、只能写入 boot-reserved memory、不能访问普通 workspace
数据或作为通用 VFS/Package Store。HiveBase 校验外层长度/边界并把完整 bundle 与
device/boot generation facts 交给 SoS verifier；SoS 再校验 descriptor、object digest、
布局和 grants。PM/正式 block driver Ready 后，该 boot reader 关闭并撤销临时映射，
运行期所有块 I/O 只走 DEV-1 受控数据面。QEMU 仅提供 virtio 设备和 raw disk bytes，
不解析或选择 bundle 内容。

boot-control 使用两个 4096-byte canonical full-state page 交替提交，inactive page 完整写入并
durable flush 是唯一线性化点。HiveBase 只在分别认证 A/B、与 LastGood/Candidate exact identity
对账并持久写入新的 `boot_attempt + InFlight` 后才交付 source。运行期 candidate install/
accept/fail 走同一 protected authority；若 block driver 已持有设备，必须先 quiesce并把 exact
lease 归还，禁止 HiveBase 与 driver 双 queue并发。具体 wire 与 recovery 见
[`boot-slot-v1.1.md`](../../interfaces/storage-formats/boot-slot-v1.1.md)。

bundle 验证后的 blueprint、全量资源预留、boot-only grant staging、permit 到 PM 的 exact
pin 以及 PM-first generation 线性化遵循
[`startup-and-exit.md` §2.18.5](../execution/startup-and-exit.md#2185-bootgeneration-物化事务与-pm-first-线性化)；
PM 不能用自身 HandleTable 充当未审计的中转仓，也不能绕过 generation Ready gate 直接
调用 non-PM StartCommit。

“校验外层”还必须包含 machine boot trust 与 rollback policy，而不只是 hash 相等。
HiveBase 只可通过认证私有 handoff 交付绑定 exact boot attempt/physical slot/trust epoch/
sequence/byte range/BLAKE3-256 的 `BootBundleAuthenticityReceipt`；SoS 对收到的同一字节重算
digest 后再做内层语义验证。磁盘内自报的 digest、sequence 或一个调用方构造的同值 receipt
都不是 authority。SoS 只有在 `RootImagePlan`、ExecutionContext、InitialHandlePlan、
StartAfter DAG 与全部对象验证完毕后才铸造本地 opaque `BootGenerationId`，并把它与 receipt
的完整 digest 永久绑定；不得把 digest 截断值直接当 generation id。v1 内层 exact 编码见
[`interfaces/storage-formats/boot-bundle-v1.1.md`](../../interfaces/storage-formats/boot-bundle-v1.1.md)。
该本地 identity 随后经 boot-private handoff 把 D121 inventory 推进到 `Bound`；全部 root resident、
source exact closure 与资源 authority 对账完成并取得同一 generation 的 `Frozen` receipt 后，才可
进入下述 PM-first handoff。PM 没有铸造、替换、重绑或绕过 inventory generation 的权限。
受保护 A/B slot、Ed25519 trust roster、写入/flush 顺序、选择与 QEMU M1 的 anti-rollback
披露边界见
[`interfaces/storage-formats/boot-slot-v1.1.md`](../../interfaces/storage-formats/boot-slot-v1.1.md)。

root 的 ExecutionContext 使用
`ExecutionSubject::BootRoot(local BootGenerationId, exact RootRoleId)`，绝不填充保留
UserId 或创建可登录的 root 用户。bundle 可以声明受信的 persistent SYSTEM workspace
identity、root role、package revision digest 和 charge policy，但 SoS 只在完整语义通过后
铸造本地 `BootGenerationId`、`PackageInstanceId`、ProcessId 与对象 generation；磁盘整数
不得直接变成运行期 generational identity。相应 BootServiceSet LaunchAuthority 的 scope
必须是 exact role，而不是 `root=true` 这种可启动 generation 内任意 root 的布尔上限。

bootstrap 只允许首先从 BootServiceSet 提交 PM。boot verifier 可以为清单中的其他 root 机械建立 `InitialPagerMode::BootWired` 的 AddressSpace、已经完整驻留且带双侧 guard 的受保护 stack 和已经完整 staging 的线性 `StartPermit`，但不能使它们 Ready；它不能塞入一个尚不存在的 MM endpoint 冒充 PagerBinding。全部 boot-resident pages 先由 boot generation 的 bounded resident ledger 持有，并在 SYSTEM MM Ready 的同一 typed handoff 提交点转移，不得成为无 owner 的永久 kernel allocation。这些 permit 作为 PM 的 exact initial handles 交付。PM 只能按 `StartAfter` DAG 消费这些 permit，不能重排违反依赖的启动、替换 image/identity/grants，或把 root authority 转授给普通进程。普通 process create 仍必须由 assembler 的 workspace-scoped `LaunchAuthority` 发起。

这里的 typed handoff 不是 PM 工作。SYSTEM MM root 的 sealed initial table 独占一个
`BootMemoryHandoff` permit；PM 只消费其不可改写 StartPermit 使 MM 到达
`StartedNotReady`。MM 自身完成 staging import 后调用 kernel 联合 commit，原子接管 boot
MemoryObject/layout/resident accounting 并发布 Ready。PM 不能观察 snapshot bytes、代替 MM
返回 prepared receipt、先写 Ready bit、要求 kernel 保留 shadow registry，或在 handoff 失败后
挑选另一进程接管。只有 MM 已完成 StartCommit、materializer 为 `MmStarted`、同一
`BootMemoryHandoff` 仍为 exact `Armed` 时，首次 Ready 前的初始化报告才是可恢复诊断：MM Process
保持 Live、Ready bit 保持 pending，同一 MM 可在预算内重试。MM StartCommit 的 admission 后
recheck/preflight 失败则已经产生 `MmStartFailed + Unhealthy`；此时 PM 已 Live，必须先由 published
D90/generation coordinator 收束，绝不能解释成上述可重试诊断或进入 unpublished rollback。MM 真正
退出/fault或 HiveBase 明确放弃本代时同样按 exact root/generation 进入受控重启，不在同一
BootGeneration 替换 MM。

non-PM root 的 initial grant staging 与 permit→PM pin 由 boot transaction 在同一内部 gate
完成；PM 不执行、也看不到 staging source。PM InitialHandleTable 发布后才成为这些 permit
的 exact process coordinator，到 Commit/Abort 前不能再把 permit Move 给其它进程。PM
自身进入 D90 时，内核先原子 abort 它仍协调的全部未提交 root launch，再发布 PM 的
TerminationFact；这不等于 PM 批准自己的退出。boot generation policy 随后根据死亡事实
进入 unhealthy/recovery，不能让孤儿 permit 继续启动半套 root DAG。

这里的先后关系是安全边界：kernel/generation coordinator先验证并提交exact
`TerminationFact`、资源closure与`Unhealthy`，PM或HiveBase只能在这些不可伪造事实之后执行
BootServiceSet的受控关机/重启策略。PM自身启动失败、退出或死亡不依赖PM syscall、PM批准或PM自报
清理完成；此时由kernel-private generation coordinator接管，HiveBase只消费typed terminal fact/receipt。

PM StartCommit失败以后也不能把其余root交给generic materializer rollback。PM的exact `StartFailed`
已经确定本代首因；generation coordinator必须在首个mutation以前同时证明PM terminal identity、全部
non-PM BootStaged snapshots、Prepared Endpoint publication permits、typed producer以及每个child
StartPermit WaitSource。随后才可在一个不可失败尾中逆序abort这些未发布资源、把全部未启动permit发布为
Terminal并销毁其exact WaitSource。Consumed permit意味着相应publication已经获胜，必须切换到published
D90 closure；未知Vacant/Retired代际不能被当作幂等成功。进入任何root的final release以前还必须证明其
HandleTable quiescent且Endpoint/provider、handoff、MemoryControl、machine facet、Device和wait registration
均已有typed closure，禁止用generic `close_all`补做遗漏。

PM 主动放弃一个尚未启动 root 时只提交 exact StartPermit，不提交 role、root index、generation
或 producer list。kernel 的 generation-aware Close composite 负责 exact-set producer cleanup、
D90 StartFailed 与受影响未启动 permit 的 Terminal wake；Foundation 失败进入整代 Unhealthy，
WorkspaceSeed 失败只阻断自己的依赖闭包，健康 generation 保持 Active。success 不是“从 PM
table 删除了一个 handle”。PM 自身退出必须走独立的 generation-wide PM-loss composite，整批
清理仍 Prepared 的 child 后才发布 PM TerminationFact；禁止逐 permit 调 Close，也禁止调用普通
source-table child-abort closure。

Native ABI 对普通与 boot permit 复用同一个 StartPermit type/operation number，但内核必须先按
不可伪造的 `IssuerClass/PermitIssuer` 分流。公开 StartPrepare 是 assembler-only；boot roots 必须由
materializer 的 all-root transaction 构造，不能逐个调用普通 StartPrepare。BootServiceSet permit
禁止进入普通 lifecycle-only Stage/Commit/
pre-commit Close：Stage 会篡改 signed InitialHandlePlan，Commit 会跳过 Ready DAG/producer 联合
发布，Close 会遗漏 exact 终态、对应健康 transition 与受影响 permit 的 Terminal wake。唯一合法路径是持有
lifecycle + BootGeneration ledger + wait + typed producer 同一 mutation gate 的 composite router；
该 router 未接线时 fail closed，不以普通 dispatcher 暂代。

MM Ready 后 PM 对 child 的提交输入只有自己持有的 exact StartPermit。PM 不解析 root index、role 或
DAG；WaitOne 观察 `CommitEligible` 后发 StartCommit，kernel ledger 从 permit identity 反查 root 并
重查依赖。Endpoint/facet publication 也不由 PM 列表化：kernel 从目标 BootStaged table 与各 producer
authority 自描述集合形成联合 plan。这样 machine root roster 可以按 generation 改变，而 PM artifact
不需要编入一张会与 signed BootRootPolicy 漂移的 root 表。

这里存在两条启动来源，但只有一套 StartCommit 语义：普通进程的
`ExecutionContext + InitialHandleTable` 只能由 assembler 根据 committed
AssemblyRevision/LaunchOperation seal；bootstrap root 只能由 immutable
BootServiceSet 的 boot handoff seal。PM 负责生命周期槽、死亡事实和 snapshot
协调，也可以作为 permit 的提交者，但它拿到的是不可改写的 one-shot permit。PM
不能从 PID、root role、镜像路径、环境变量或自己的数据库补齐 ExecutionContext，
也不能把普通 assembler permit 改造成 generation-root permit。

root集合不是内核硬编码的“五进程表”。按[D135阶段边界](../lifecycle/boot-and-initialization.md#启动阶段与蓝图边界d135)
及[D139组成](../lifecycle/m1-runtime-composition.md)，每VM Foundation仅PM/MM/Audit，其Ready
即OS启动完成；固定WorkspaceSeed延后执行，再由本地assembler普通启动loader和上层服务。
目标roster已定，B1/B2负责唯一profile及交接实现；服务属于登录配置必需项不使其成为
Foundation root，旧已签generation的permit/健康合同不能仅通过改名或删节点改变。

依赖本身继续成立：Identity/Credential须先恢复其持久store；enrollment/rotation还要等待
`CryptoReady`，不能反向要求PM/handle/StartCommit先取得secure random。Environment可通过
`NoEnvironment`普通EntryContract自举，在需要EnvBlock的应用前Ready。MM的pager-critical
工作集须预先获得保证，不能等MM死亡后向自身申请。普通shell、应用、可选provider与用户安装
的driver不得仅为取得启动方便而提升为基础root。

`InteractiveGateReady`是上层交互服务门，不是OS启动完成、新的BootGeneration phase或授权。
原D128由PM发布该门、bootstrap assembler承载`InteractiveActivationLoop`的部署安排已由
D139替换为SYSTEM Terminal登录控制；PM本地生命周期职责不扩展成服务选择或登录策略。PM不重试密码、选择用户或
消费WorkspaceAdmissionHandle，也不直接选择并启动shell。认证、exact admission、准备、普通
StartCommit、ControllerReady与seat attach的安全顺序保持，一次认证/准入失败只结束本次激活。
当前`normal_boot -> shell`直连仍为待删除POC。上层服务失败按所属配置处理，不能仅因它曾是
C4 root就定义成基础OS失败。旧C3/C4签名profile的统一健康合同及其证据保持历史含义；D139 M1
profile使用Foundation/WorkspaceSeed分类，不同时维护两套兼容部署，也不据正文修订宣称运行验收完成。

当前C3 headless generation的exact七根顺序、role id与direct `StartAfter` DAG由
[D131](../../decisions/D131-startup-audit-collection.md)更新D125：PM、MM、Audit、block、
virtio-rng、raw-store、Entropy。Audit在MM之后、block/rng之前收集；Entropy只消费typed
approved source而不持有DeviceHandle，Ready(Unseeded)与CryptoReady保持独立。
C3七根运行出口已经验收，具体证据由OpenSpec持有。

C4用新的exact十一根generation原子加入Package Store、Identity、Credential与bootstrap
assembler，只闭合无用户控制面恢复与包/装配输入准备，见[当前实施窗口](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
PM仍只消费整代预封permits，不理解catalog、包选择或用户身份；不能用占位UserId激活
默认normal workspace。首次普通用户执行在C5经可信enrollment/admission完成，Terminal、
Environment和shell留到C5。两代无可选root或兼容分支，root数量不提升为kernel ABI常量。

以上C3/C4部署和当前机制不能代替D139固定的目标阶段合同，也不得用单个typed mechanism或host fixture冒充整代production证据。当前`formal-c3`已经由
唯一kernel-private coordinator初始化真实`ProductionRuntimeAuthority`，并接通raw-slot generation导入、
resident/materializer、PM-first StartCommit、First VU，以及PM/MM/ordinary SYSTEM-root的active dispatcher
主干；PM、MM、block、rng、raw-store与Entropy binary也都已有真实service loop。当前已经闭合的是
ordinary op1 IPC 的 zero-attachment active-formal 纵切面：Start、Wait、current-MM `Receive`、typed
`Reply::Commit`、zero-attachment `TakeResult` 与 typed `Close` 都已进入同一 active dispatcher，并用
kernel-owned caller/provider identity、future wake preflight、短 copyout permit 和 exact table snapshot
重验收束为一个正式 transport seam。当前尚未闭合的是其后的 op4 result attachment、MM 内部 op6、typed
Buffer close continuity、exact VirtIO MMIO/DMA/interrupt 路径以及外部签名 key 驱动的 exact-six QEMU
happy path。因此现阶段只能宣称 C3 的 production call graph 已继续推进到普通 root 与 MM 的首条完整零附件
IPC 闭环，仍不能宣称六根已经端到端 Ready，更不能据此跳过 B3b2b/B3b2c/B3c/B3d 直接进入 C4。

M1 只实现单 BootGeneration。Foundation（PM/MM/Audit）的 terminal 启动/Ready 失败或真实死亡，
由内核发布 exact 终态并使 generation 单调进入 unhealthy，由 HiveBase 受控关机/重启。
WorkspaceSeed 的同类失败保留 exact 终态并阻断对应依赖；普通上层服务的失败按所属装配图处理。
每个 root 的终态重放不能改写其首份 exact TerminationFact；generation 一旦 Unhealthy，后续
seed 终态不能改写原失败首因或使其恢复 Active。不得按角色名自行重启，也不允许 PM 临时换 image 自救。
SYSTEM MM首次Ready前的可恢复初始化报告只存在于 materializer 已为`MmStarted`且 exact `BootMemoryHandoff` 仍为`Armed`的窗口；它不是死亡事实，只保持`MMInitializationPending`并允许同一实例退避重试。`PmStartFailed + Unhealthy`进入上述整代typed normalizer，`MmStartFailed + Unhealthy`由于PM已经Live而进入published D90/generation closeout；两者都不属于可恢复诊断窗口，也都不进入generic unpublished rollback。预算化原地 replacement、BootRoleLease handoff 和多 generation 切换只有在 pager-critical closure、持久恢复与替换状态都能证明后才启用。BootServiceSet 可以保留这些策略字段作为后续 schema，但 M1 不宣称已经执行它们。

PM自身退出也分两个内核入口，而不是由PM选择清理算法：尚无non-PM root StartCommit时，只能使用有界的
PM-loss/unstarted-root normalizer；一旦MM或ordinary root已经Live，PM的同一`ProcessExitDeclare`必须触发
kernel-private的`GenerationTeardown` coordinator/barrier；它不新增`BootGenerationPhase`。barrier在内核中
以既有`Unhealthy`与exact PM termination事实关闭调度准入，先禁止整代任何用户Thread再次Running，再由kernel-owned
continuation按root/resource做有界D90与typed reclaim；PM不会在退出后继续作为协调进程，也不能把自己的
用户栈或服务循环当成恢复journal。全部closure receipt完成前只能称为teardown progress，不能称为关机完成、
generation恢复或永久idle。

### 2.15.2 bootstrap/runtime role handoff

本节是后续 BootRoleLease 合同，不是 D139 M1 的部署或恢复路径。M1 每 VM 一个 assembler
终身单 writer；其死亡按 WorkspaceSeed 依赖范围停止，不由第二 assembler 接管或自动重启。

本节 `BootRoleLease` 是同一用户态服务角色在 bootstrap/runtime 实现之间转移“谁提供该
服务”的 lease；它与 §2.15.1 的 `BootMemoryHandoff` 完全不同。后者只发生一次，只把
kernel bootstrap materializer 的 MemoryObject/layout 管理权交给 exact SYSTEM MM，不选择
候选实现、不经过 PM、不能持久恢复，也不能复用 BootRoleLease record/epoch/handle。

bootstrap assembler 与 bootstrap Package Store 可以向已验证的 runtime 实现 handoff，但不得形成两个并行权威。允许 handoff 的 RootProcessSpec 必须声明对应的 typed handoff interface；handoff 使用 generation-scoped `BootRoleLease`：

- 每个 RootRoleId 同时至多有一个 active lease holder；
- bootstrap 实现初始持有 lease；
- candidate 必须先通过 Package Store/boot policy 验证并完成状态恢复检查；
- role state、candidate sealed handle 与 handoff epoch 先写入持久 handoff record，再原子转移 lease；
- bootstrap process 可以进入不持权的 passive recovery 状态，但仍由 PM 维持；
- runtime holder 死亡会撤销 lease并唤醒 bootstrap holder；bootstrap 根据持久 record 决定重试 candidate 或恢复自身实现；
- bootstrap 自身死亡由 PM 从 BootServiceSet exact image 重启；新实例读取 handoff record，不能盲目夺回仍有效的 lease；
- handoff 失败保持旧 holder，不允许“新旧都可写”或无 holder 却发布 ready。

未声明 handoff interface 的 root role 只能随新的 boot generation 更新。PM 只执行 lease/liveness 机制，不选择 runtime candidate 或解释包版本。

### 2.15.3 普通进程与 root process 的恢复权分离

普通进程/provider的装配绑定及实际launch由assembler负责；按D135，独立常驻加载器管理其
服务图的Ready/失败/退出观察与依赖停止协调，通过原owner接口实施。PM报告death fact并执行
合法生命周期请求，不选择服务或决定普通provider是否重启。D139将M1服务的BoundToLauncher
绑定由assembler密封，loader死亡后由PM/D90停止所属子树；不自动重启或重发unknown业务。
BP1/BP3仍须实现精确接口与真实consumer，不能因策略已定就宣称其已实现。root process的
健康/restart合同仍由该代BootServiceSet限定，M1与后续
BootRoleLease能力按本节已有边界区分。禁止混淆各层权威：

- assembler 不能替换 PM 或绕过 BootServiceSet 创建 generation root；
- PM 不能因为某个普通 provider “看起来重要”就自行重启；
- 内核只报告退出、fault 和地址空间事实，不决定 restart；
- HiveBase 只处理 workspace/generation unhealthy，不理解 package/provider 依赖。

RestartPolicy 至少包含 `max_attempts`、`window`、`backoff_floor`、`backoff_ceiling` 和结构化 exhaustion action。每次失败记录 RootRoleId/PackageInstanceId、cause、attempt、first/last failure time 与调用链初始主体。禁止零 backoff 无限重启；预算耗尽必须使故障向上升级，而不是清零计数继续循环。

### 2.15.4 故障域与对外语义

| 故障对象 | 允许继续的状态 | 暂停/失败的操作 | 恢复与升级 |
|---|---|---|---|
| 普通应用 | 其他 package instances 继续 | 指向死亡进程的调用返回 `ProviderDead` | PM 发布 death fact；assembler 按 AssemblyRevision withdraw/restart |
| 普通 provider | 已固定但未依赖该 provider 的进程继续 | 新调用和受影响依赖返回 `ProviderDead`/`DependencyUnavailable` | assembler 有界重启或撤出受影响子图 |
| SYSTEM MM | 已 resident 且 PTE 有效的线程只保留到整代收口；旧 FaultPermit 默认失效 | 新 mapping/commitment/permission change/page-in 暂停，pending fault 保持 FaultBlocked | M1 立即把当前 BootGeneration 标为 Unhealthy，由 HiveBase 受控重启；wired replacement/PagerEpoch 原代接管属于后续 schema |
| 本地 assembler（WorkspaceSeed） | 已有 sealed 映射和持久 AssemblyHead 保留；子树仍服从 BoundToLauncher 停止合同 | 新 `/bin` lookup、exec、装配、provider reconciliation 返回 `ControlPlaneUnavailable` | 停止依赖的 workspace 就绪/上层图并保留诊断；M1 无第二 assembler 热接管，不因 seed 身份触发整代 Unhealthy |
| Package Store（WorkspaceSeed） | 已 pinned/sealed 对象仍是既有事实 | install、upgrade、GC、cache miss、新 reference/signature 校验返回 `PackageStoreUnavailable` | 停止依赖的 workspace 就绪/上层图；后续启动从 raw-store journal/ref 恢复，禁止原代热重启，不因 seed 失败使整代 Unhealthy |
| SYSTEM Identity Service（普通服务） | 已 StartCommit 的进程保持 sealed UserId | 新登录后的 workspace admission、成员变更、用户/组管理和 workspace create 返回 `IdentityUnavailable` | 按 AssemblyRevision 停止受影响依赖，不因该服务失败使整代 Unhealthy；持久恢复只认 SYSTEM-reserved journal，不能按用户名猜测旧 session/membership |
| SYSTEM Credential Service（普通服务） | 已 StartCommit 的进程不改身份 | 新 verify/enroll/rotate/revoke 与旧 service-generation authentication session 使用返回 `CredentialUnavailable` | 按 AssemblyRevision 停止受影响依赖，不因该服务失败使整代 Unhealthy；持久恢复只认专用记录，旧 endpoint session 失效 |
| SYSTEM Entropy Service（WorkspaceSeed） | 未依赖该服务且无须新熵的确定性本地机制继续 | 旧 endpoint generation 失效；新 secure RandomFill、密钥/token 生成和需要新 nonce state 的操作返回 `EntropyUnavailable` | 停止受影响的 workspace 就绪/上层图，不因 seed 失败使整代 Unhealthy；后续启动必须 fresh seed，禁止恢复旧 DRBG state |
| block/raw-store（WorkspaceSeed） | 未依赖该 seed 的纯计算与已驻留只读页继续 | 新持久读写、commit、snapshot 返回 `PersistentStoreUnavailable` | 停止受影响的 workspace 就绪/上层图，不因 seed 失败使整代 Unhealthy；后续启动重新 mount，禁止原代热重启或 RAM fallback |
| SYSTEM Terminal Provider（普通服务） | 非交互工作按依赖范围继续；focus fact 仍由 HiveBase 保持 | 新 seat attach、输入、presentation 与 controller 操作 fail closed；旧 terminal endpoints 返回 `ProviderDead`/`SessionLost` | 按 AssemblyRevision 停止受影响依赖和会话，不因交互服务失败使整代 Unhealthy |
| PM | 不允许旧进程带着不可验证 CAP snapshot 继续 | 整个 workspace generation 失效 | 内核/HiveBase 触发 workspace restart，不做 PM live reconstruction |
| SoS kernel | 无可信 guest 运行态 | 全部 guest 操作停止 | HiveBase 重启相同 workspace generation |
| SYSTEM control workspace | 普通 workspace 已固定运行态继续 | 全机 package mutation/cache miss 暂停 | HiveBase 仅重启 SYSTEM control workspace |
| HiveBase-H | 无可信 workspace 调度/资源账本 | 全机停止 | machine reboot；按 machine generation 失败预算 rollback/recovery |

失败必须 fail closed。`ControlPlaneUnavailable`、`PackageStoreUnavailable`、`PersistentStoreUnavailable`、`ProviderDead`、`DependencyUnavailable` 和 `GenerationUnhealthy` 是不同结构化错误，不能统一吞成 NotFound、空结果或自动 RAM 降级。

### 2.15.5 assembler 恢复所需运行事实

assembler 不能把当前环境权威仅保存在 RAM。它的可恢复状态分为：

- persistent `AssemblyHead`：当前已提交 AssemblyRevision 的唯一指针；
- persistent assembly operation journal：未完成事务和 effects；
- PM `ProcessSnapshot`：当前 ProcessId、ExecutionContext、PackageInstanceId、NamespaceRevision、initial grant digest、当前 HandleTable/lifecycle attachment epoch 与 lifecycle state；这里的 snapshot 是恢复/审计事实，不是服务访问时的授权替身；
- PM bounded `DeathJournal`：kernel-minted `CompletionRecord` 的有界接收日志；普通进程只有在 exact记录先写入该日志后，PM才能以同一generational ProcessHandle/ExitOperationId确认kernel tombstone并开放槽复用；
- provider registry snapshot：由进程存活和 AssemblyRevision 可重建，不能成为独立权威。

PM 在 assembler 不可用时不执行依赖策略，只保留运行事实。DeathJournal 每条记录携带kernel提供的exact
Process generation、ExitOperationId与完整CompletionRecord，并有单调序号；PM不得自行合成或只保存digest。
写入成功后才能调用ProcessHandle上的`AcknowledgeCompletion`，ack丢回复只重试同一pair。assembler恢复时先
读取ProcessSnapshot，再从最后确认序号重放death facts，然后reconcile到AssemblyHead。只有assembler持久确认
消费后，PM才可回收对应记录。DeathJournal达到容量上限时，PM不得ack新的Completion，kernel保留对应槽并形成
背压，同时PM把generation标成unhealthy；禁止覆盖未消费事实后继续假装环境一致。required BootRoot的记录与ack
由BootGeneration ledger/coordinator闭合，不经过PM为自己确认。

assembler 故障期间，已有 ActionHandle 仍保留其目标 revision 身份，但新的进程 namespace 需要 assembler 构造，因此不得由 PM 直接执行。恢复完成并重新发布 ready epoch 前，新的 lookup/exec 都返回 `ControlPlaneUnavailable`。

### 2.15.6 Package Store 恢复所需状态

Package Store 的 RAM index、cache replacement state 和进行中的验证任务都不是权威。恢复来源只有：

- persistent raw store 中的 immutable objects；
- hash/signature 验证结果及其 policy/version provenance；
- append-only publish/reference journal；
- workspace/snapshot/boot generation 持有的 live references；
- HiveBase sealed-object ledger 和仍被 pin 的 handles。

恢复时先停止 GC 和新 promote，校验 journal 完整性，重建 object/reference index，再与 HiveBase sealed ledger 对账，最后发布新的 PackageStore ready epoch。孤立但完整的对象在引用关系确认前只能进入 quarantine/reclaim-candidate，不能自动装配；索引指向缺失/损坏对象时必须报告 corruption 并进入 recovery，不能下载同名对象悄悄替换 hash。

Package Store 不可用期间，assembler 只有在已持有目标 PackageInstance 的全部有效 SealedObjectHandles、NamespaceRevision 和 grants 时才能继续启动它；需要 cache fill、引用续期、签名判断或任何新对象的启动必须失败关闭。

### 2.15.7 AssemblyHead 事务与崩溃一致性

每次装配变更使用全局唯一 `OperationId`，并在 persistent journal 中维护以下单调阶段：

```text
Prepared
  -> ReferencesAcquired
  -> NamespaceBuilt
  -> Validated
  -> HeadCommitted
  -> OldReferencesReleased
  -> Finalized
```

提交协议：

1. 读取 `base = AssemblyHead`，解析并写入 candidate graph；
2. 向 Package Store、safe store 和资源服务取得 candidate 所需 references/leases；
3. 构造尚不可见的 NamespaceRevision 和 provider plan；
4. 验证全部 exact bindings、CAP、safe migration 与启动前置条件；
5. 以 compare-and-swap 执行 `AssemblyHead(base -> candidate)`；这是唯一可见提交点；
6. 提交成功后才撤出旧 provider、释放旧 references 并完成清理；
7. 写入 Finalized，并按 retention policy 回收 journal。

崩溃恢复规则：

- `HeadCommitted` 之前崩溃：旧 AssemblyHead 保持权威；candidate effects 必须可逆或幂等回收；
- `HeadCommitted` 之后崩溃：candidate 已是权威；恢复只补做 provider convergence、旧引用释放和 finalize，禁止退回 base 覆盖用户已观察的新 head；
- CAS 因 head 已变化而失败：candidate 不得强行覆盖，必须基于新 head 重新求解；
- safe migration 的新 SafeBranch 与 candidate 一起提交，旧 branch 在 rollback retention 到期前保留；
- temp 永不参与提交；data/safe 的持久写失败时不得发布 candidate；
- 每个外部 effect 必须接受 OperationId 做幂等去重，或提供可记录的逆操作；
- 同一 workspace 同时只允许一个 AssemblyHead writer lease，读者可并发读取不可变 revisions。

### 2.15.8 generation 失败升级

PM 自身不能监督自己。PM 被 bootstrap 标记为 generation critical root；内核只负责识别该 root 的死亡并向 HiveBase 报告 `GenerationRootLost`，不在内核中实现 restart policy。HiveBase 按 workspace generation ledger 执行：

1. 在 generation restart budget 内重启同一 workspace generation；
2. 同一 generation 重复失败则启动上一个已知可用 boot generation；
3. 无可用旧代、persistent store corruption 或 SYSTEM control workspace 持续失败时进入显式 recovery workspace；
4. 所有切换记录 generation、cause、attempt 和选择依据，写入 SYSTEM audit stream。

workspace 级失败不自动升级为整机 reboot；SYSTEM control workspace 可以单独重启，普通 workspace 保持已固定运行态。只有 HiveBase/machine generation 自身失效，或机器资源账本无法恢复时，才进入 machine reboot/rollback。
