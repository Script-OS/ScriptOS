# ScriptOS (SOS) 权威架构文档

> 状态：**权威系统手册入口**。`architecture/` 全目录共同继承原 `docs/ARCHITECTURE.md` 的目标架构权威；本文件只承载项目定位、章节地图、未决问题和维护规则，不重复各章正文。
> 原设计文档一律视为**历史素材与思路参考**，仅在有明确标注时作为决策依据；本手册与旧文档冲突时，以本手册为准。
> 2026-08-21 文档重组：原单一 `docs/ARCHITECTURE.md` 已按主题拆分（见下方章节地图），本文件是权威入口；阅读顺序见 `docs/index.md` 与根目录 `README.md`。
> 人类与 AI 的实现/验证纪律由 `openspec/dev/implementation-guidelines.md` 规定；它不能修改本文的目标权威，只约束如何安全落地。
> 2026-08-19 至 2026-08-27 已完成一轮早期原始意图与当前架构的人工核对，并基于微内核 IPC 与 mimalloc 内存分配分析继续收束调用安全、进程启动/退出、双轨执行 ABI、用户态 pager、地址空间随机布局、系统托管 workspace env、可信引导、一次性生产切换、身份/凭据/workspace 成员边界、DTB 驱动的平台资源自适应、Native runtime heap、protected boot store、可执行的 kernel bootstrap entry 与 SYSTEM MM runtime control authority；本轮确认的取代关系见 D66–D127。实现现状若与这些目标不变量冲突，属于待迁移债务，不构成事实反向覆盖架构的理由。

## 1. 项目定位

| 维度 | 决策 |
|---|---|
| 根本目标 | **研究驱动、真实可用的操作系统**：允许在实现早期推倒错误 POC，但每个正式里程碑必须形成可启动、可交互、可持久恢复的端到端系统，而不是只验证孤立机制 |
| 硬件平台 | **RISC-V，QEMU 起步**（利用 H 扩展 VU/VS/HS/M 四级特权；真机后置） |
| 技术栈 | **全 Rust**（主线内核/HiveBase/系统服务 + 分布式组网实验线均迁 Rust） |
| 应用执行格式 | **双轨一等公民、Native 优先**：ScriptOS Native ELF 与 WASM 都是正式执行格式；同一入口存在合规的目标 ISA Native ELF 时，默认装配策略优先 Native ELF，WASM 保留可移植、受控运行时与跨 ISA 路径 |
| 实现策略 | **复用基础设施，自研核心**：rustsbi / QEMU / lore 等做底座；HiveBase、内核、workspace 模型、安全机制自研 |
| 后向兼容 | **默认不兼容**（研究型项目无兼容义务） |

## 章节地图（2026-08-21 重组）

原单一 `docs/ARCHITECTURE.md` 已按主题拆分为本手册各章；原章节编号（§2.x / §3 / §4 / §5 / §6 / §7）保留为稳定引用锚点，不因文件位置改变而失效。

| 原章节 | 新位置（docs/ 下） |
|---|---|
| §1 项目定位、§5 未决问题、§7 文档维护规则 | `architecture/index.md`（本文件） |
| §2.1 分层结构、§2.5 内核机制、§2.6 网络与分布式 | [`system-model/layer-model.md`](system-model/layer-model.md) |
| §2.2 核心抽象 Workspace | [`workspace/lifecycle.md`](workspace/lifecycle.md) |
| §2.3 存储与同步底座 lore | [`storage/hivebase-layout.md`](storage/hivebase-layout.md) |
| persistent raw store authority、BootSession 与服务 wire | [`storage/persistent-raw-store.md`](storage/persistent-raw-store.md) |
| §2.4 安全模型 | [`system-model/capability-model.md`](system-model/capability-model.md) |
| §2.7 进程模型 | [`system-model/object-and-identity-model.md`](system-model/object-and-identity-model.md) |
| §2.8 历史设计意图吸收清单 | [`foundations/philosophy.md`](foundations/philosophy.md) |
| §2.9 调度、§2.21 Thread/等待/单调时间 | [`kernel/process-thread-and-scheduling.md`](kernel/process-thread-and-scheduling.md) |
| §2.10 页表与物理内存所有权 | [`kernel/address-space-and-memory.md`](kernel/address-space-and-memory.md) |
| §2.11 运行时权威与服务职责 | [`foundations/authority-and-trust.md`](foundations/authority-and-trust.md) |
| §2.12 包对象、Package Store 与不可变代际 | [`storage/immutable-package-store.md`](storage/immutable-package-store.md) |
| M1运行组成：两VM、seed、配置、调用、Audit、登录、CoW与停止交接 | [`lifecycle/m1-runtime-composition.md`](lifecycle/m1-runtime-composition.md) |
| §2.13.1 启动交接 | [`lifecycle/boot-and-initialization.md`](lifecycle/boot-and-initialization.md) |
| §2.13.2 原生 namespace | [`storage/namespace-layout.md`](storage/namespace-layout.md) |
| §2.13.3 data/safe/tmp/mnt | [`workspace/app-deps-safe-data.md`](workspace/app-deps-safe-data.md) |
| §2.13.4 空间可见性与配额 | [`storage/capacity-accounting.md`](storage/capacity-accounting.md) |
| §2.13.5 Symlink/路径解析 | [`system-services/filesystem-and-namespace.md`](system-services/filesystem-and-namespace.md) |
| §2.14 资源接口原则 | [`foundations/system-invariants.md`](foundations/system-invariants.md) |
| §2.15 控制面监督与崩溃恢复 | [`system-services/process-manager.md`](system-services/process-manager.md) |
| §2.16 IPC/RPC 权威契约 | [`kernel/ipc.md`](kernel/ipc.md) |
| §2.17 进程退出、§2.18.3–4 启动事务/状态机 | [`execution/startup-and-exit.md`](execution/startup-and-exit.md) |
| §2.18 主干 + Native ELF | [`execution/native-elf.md`](execution/native-elf.md) |
| §2.18.5 WASM | [`execution/wasm.md`](execution/wasm.md) |
| §2.19 MemoryObject/pager | [`system-services/memory-service.md`](system-services/memory-service.md) |
| §2.20 关机/重启事务 | [`lifecycle/shutdown-and-reboot.md`](lifecycle/shutdown-and-reboot.md) |
| §2.22.1 StartupData/env | [`system-services/workspace-environment.md`](system-services/workspace-environment.md) |
| §2.22.2–3/7–8 stdio/pipeline/输入输出 | [`system-services/terminal-and-io.md`](system-services/terminal-and-io.md) |
| §2.22 主干 + session/focus | [`workspace/sessions-and-switching.md`](workspace/sessions-and-switching.md) |
| §2.22.9 shell 契约 | [`execution/shell-and-command-execution.md`](execution/shell-and-command-execution.md) |
| §2.23 安全熵 | [`kernel/time-and-entropy.md`](kernel/time-and-entropy.md) |
| §2.24 Native 最小陷入 ABI | [`kernel/faults-and-interrupts.md`](kernel/faults-and-interrupts.md) |
| §2.25 身份、凭据、workspace membership 与 group 路标 | [`system-services/identity-and-credentials.md`](system-services/identity-and-credentials.md) |
| §3 POC 范围 + M1 范围 | [`../roadmap/milestones/m1.md`](../roadmap/milestones/m1.md) |
| §4 ADR 摘要 | [`../decisions/index.md`](../decisions/index.md)（只为有独立论证正文的决策建立 `DNNN-*.md`，不创建空 ADR） |
| §6 演进触发条件 | [`../roadmap/deferred/index.md`](../roadmap/deferred/index.md) |
| 原 `docs/PLAN.md` §1.1 M1 任务映射 | [`../roadmap/milestones/m1.md`](../roadmap/milestones/m1.md) |
| 原 `docs/PLAN.md` §15 当前执行窗口 | [`closed-world-cutover.md`](../../openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md)（openspec） |

**约定**：`PLAN` 一词指 `openspec/changes/poc-to-target-cutover/plan.md`；VU 线级 ABI 定量规格在
`interfaces/kernel-abi/native-abi-v9.1.md`（原 `docs/NATIVE-ABI.md`），HiveBase 首次进入 SoS 的机器
状态在`interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md`；实现纪律在
`openspec/dev/implementation-guidelines.md`。本手册直接写明目标语义、当前实现债务与取代关系，
不以外部历史材料补足正文。

平台提供什么资源以及 HiveBase 如何把它们冻结为唯一启动资源事实，见
[`platforms/qemu/index.md`](../platforms/qemu/index.md) 与 D121。RAM、hart 和设备章节
只能消费该事实，不能各自建立固定地址或人工容量配置。

MM 自举期内存所有权的权威入口见
[`system-services/memory-service.md`](system-services/memory-service.md)、
[`execution/startup-and-exit.md`](execution/startup-and-exit.md) 与 D115：MM Ready 前只有
single-generation kernel-private `BootRootMaterializer`，M1 每个 `RootImageMapping` 恰好一个
MemoryObject；exact SYSTEM MM 通过 sealed `BootMemoryHandoff` 接管 namespace/layout/
resident accounting，并在同一 kernel 提交点最后发布 Ready。该例外不构成常驻 kernel MM、
PM 代理或 handoff 后 fallback registry。

SoS kernel 本身不属于 `BootRootMaterializer`。D123 raw bundle 全局唯一 kernel pair 由 HiveBase
从 D121 typed boot-workspace backing物化；HiveBase持有kernel/G-stage/stack/bootstrap-page-table
唯一receipt，SoS再从同一source独立复核并把kernel object digest与SYSTEM root终态绑定。旧QEMU
loader kernel只属于C7前冻结回归资产，不是另一个启动revision或兼容路径。

## 5. 未决问题

1. **轻量沙盒级 workspace 的安全下限细节**：与虚拟机级共享接口语义已定（D23），具体隔离机制实现细节待任务中确认。
2. **驱动接口/实现分层的治理机制细节**：规范归属已定（D26），治理流程（注册/进主线标准）待驱动任务细化。
3. ~~lore 引擎集成的裁剪范围~~ → **已收口（2026-08-14，D35 + E1 评估）**：整 crate no_std 化不可行；系统内自研语义子集（blake3+fastcdc）、lore 本体 host 侧经 CLI/server。
4. **WASM profile 的实现规格**：D92 已确认“Core bring-up + Component/WIT/`wasm32-wasip2` 正式应用”的分阶段组合；仍需在实现前固定 WIT world/version、WASI 接口覆盖、validator conformance、engine revision、AOT key 和 adapter 生成位置。engine 可以替换，但不得改变一进程一身份、StartCommit 后实例化和 typed host capability 边界。
5. **同步文件标记 API 语义**：D25 定为设计方向，具体 API 形态待 lore 集成阶段产出。
6. ~~**SYSTEM 的调度特权**~~ → **已收口（D102）**：SYSTEM 与普通 Thread 共用调度机制，只允许 BootServiceSet 明示有界 recovery CPU reserve/priority ceiling/周期上限；reserve 耗尽升级 unhealthy/forced，不存在无界“自由执行”。
7. ~~**UART RX 中断路由的 guest 面语义**~~ → **已收口（D105/D106）**：D60 的 raw getchar 轮询只用于 POC；正式输入经 SYSTEM Terminal Provider 的 typed ByteSource/TerminalEvents、WaitSource 与 epoch 路由，UART RX 中断只负责唤醒可信 input adapter，不决定 workspace/session。
8. **IPC 剩余定量默认值**：D82–D89/D110 与 `docs/interfaces/kernel-abi/native-abi-v9.1.md` 已固定对象、权限、状态、cap_invoke 边界、handle 位宽、inline/attachment 上限、40-byte attachment、32-byte GrantRestriction 和失败语义；最大调用深度、队列/warm pool/reclaim 预算、各 interface 的 operation budget 单位及 schema 编码仍需基于 QEMU/真机基准形成独立可测试规格。这些数值可以调优，但不得重新引入 PID 寻址、裸地址 capability、跨 interface budget 换算、无界资源或 payload 身份。
9. **内存/pager/runtime heap 具体 ABI 与定量值**：D93–D98/D115/D122/D127 已固定 MemoryObject/MappingRecord、4KiB VS 页、commitment、PagerBinding/FaultContext/FaultReply、FaultPermit、page-cache 权威、Wired 闭包、失败与恢复语义、MM Ready 前唯一 `BootRootMaterializer`、逐 mapping 独立对象、`BootMemoryHandoff` 的唯一所有权转移、Ready后唯一root-pinned `MemoryControl`，以及 mimalloc 只进入 Native block allocator、不新增 HeapHandle 的分层边界。当前迁移实现的Native ABI v9.1固定`MemoryControl=20`与`BootMemoryHandoff=32`：前者当前C4通过op7公开Reserve/Preserve/Decommit，Decommit=3使用15-word descriptor与packed observation退款字段，并保留既有device layout及buffer publication；后者只暴露`ImportWindowDescribe(1)`，二者不能复用；MM初始化失败stage/status wire也已固定。每个AddressSpace唯一LayoutWindow进入InitialLayoutSeal v5和SYSTEM MM import registry，kernel拒绝所有越界projection。当前closed-world import按构建profile选择`LayoutMappingSet v6 + SOSMMI5`（C3）或`LayoutMappingSet v6 + SOSMMI6`（C4），每个parser只接受本版，class只能取`Ordinary`或`SystemSecret`，旧MappingSet v5/SOSMMI4 decoder均已删除；stream上限分别为37,448 words / 299,584 bytes与106,630 words / 853,040 bytes；Native18 M1候选4096-page profile为120,454 words / 963,632 bytes且整机验收仍开放，不把codec ceiling升级为ABI或同时live页容量承诺。该格式只能与SYSTEM MM package和BootGeneration policy共同推进，也不表示SystemSecret production root已经可达。剩余问题只包括重试预算与退避定量值、FaultContext字节布局、每线程FaultWait大小、recovery/oplog编码、PTE software bits、ASID/VMID分配、最大mapping/fault/object数、commit/reserve默认值和基准阈值，以及AllocationPage大小、size class、retention/purge/large threshold的workload profile（当前32KiB及既有有限验收见D122的profile补充与B1记录）。这些编码和数值可以调优，但不得重新打开bootstrap authority、逐mapping对象基数、handoff/Ready顺序，也不得把MemoryControl扩成ambient kernel admin，或重新引入裸地址、应用自选pager、匿名overcommit、双page cache、handoff后kernel fallback、G-stage fault普通补页、allocator对PTE/HPA的第二权威。
10. **启动、线程与二进制剩余编码**：D92/D100–D104/D110/D113/D115 已收口 assembler-authoritative exec、scoped LaunchAuthority/typed StartPermit、PM 非身份权威、StartupData/InitialHandleTable、typed stdio、Process/Thread/用户 task 分层、三类逻辑 trap、permit consumption、Thread/process exit、统一 wait/AtomicWait、monotonic deadline、WASM 实例化时机、NativeLoadPlan、ELF requirement/selection、per-AddressSpace random layout 和双轨优先级；`docs/interfaces/kernel-abi/native-abi-v9.1.md` 固定线级编码。实现前仍需以生成源固定 ELF note 编号、完整 relocation whitelist/corpus、TLS、未来 FPU/vector class、constructor/destructor、panic/unwind、LaunchAuthority restriction 和 EnvBlock 字节上限。它们不得重新打开执行权威、静默换轨、runtime 搜索依赖、CAP 自声明、PM 自填身份、隐式 handle 继承、任意 user pointer、旧 syscall兼容分支或第二套等待状态机。
11. **stream/terminal 的定量 ABI**：D103–D107 已固定对象、权威、状态、失败和安全语义；实现前仍需以独立规格和基准固定 handle/epoch 位宽、StartupData 与 event schema、channel credit/buffer/AtomicWriteLimit、wait fan-out、terminal ingress/output limits、scrollback quota、escape parser limits、focus/handoff deadline、geometry/profile negotiation 和各类审计字段。数值可以调优，但不得重新引入裸 UART路由、旧输入重标、detach EOF、无界历史、双 controller、固定 shell PID或 `/tmp/.pipe`。
12. **Native VFS/namespace/DataGrant 完整契约与 symlink 定量 ABI**：D108 已固定 symlink、ResolutionRoot、follow/final-component、TOCTOU 和执行隔离语义；2026-09-09的[namespace授权设计](../../openspec/changes/poc-to-target-cutover/namespace-authority-design.md)补定持久binding原bytes命名、显示投影及已发布handle/流/映射的revoke边界。实现前仍需固定完整handle/schema与typed对象名字编码、path/follow/retry累计预算、enumeration continuation、create/rename/unlink/write/durable线性点及backend conformance；撤销也仍需持久协议和实际回收证据。D108不能被实现成旧路径IPC上的字符串递归，设计选择不代签VFS实现。
13. ~~**Entropy Service 算法与定量规格**~~：已由
    [`RandomInterface v1.1`](../interfaces/service-protocols/random-interface-v1.1.md) 收口
    HMAC_DRBG-SHA-256、seed/reseed、conditioned-source catastrophic screen、64KiB/queue/caller quota、
    EntropyEpoch/状态查询、QEMU approved source与VERIFY隔离。Native ABI v5身份链和SystemSecret格式传播
    已完成；剩余工作可先按PLAN构建仍不可达的Entropy production artifact，但把它纳入
    generation-ready bundle、materialize或StartCommit以前仍必须闭合generic typed D90 secret scrub/final-closure门，
    不再属于架构数值未决项。
14. ~~**Start 授权模型**~~ → **已收口（D113）**：StartPrepare target 是 workspace/root scoped LaunchAuthority，输出线性 Move-only StartPermit；内核无 PID/角色表，PM 只能 Move/消费 exact permit。剩余的字段宽度、rights bit 和 operation id 属于 `docs/interfaces/kernel-abi/native-abi-v9.1.md` 的定量实现任务，不再是架构分歧。
15. **凭据恢复与运行合同**：临时§145的[Credential security profile v1](../interfaces/service-protocols/credential-security-v1.0.md)已固定Argon2id版本/参数、密码上限、失败退避及session lifetime/assurance；完整CredentialRecord和同版本/Identity关联检查已实现。持久Head/attempt journal、全局尝试门、SecretBuffer及Entry/Ready/会话IPC合同仍须5.1/C5接线，不由codec代替实际KDF/来源/恢复。entropy source-health沿RandomInterface v1.1。账户恢复、离线恢复介质和设备根密钥/at-rest encryption仍是独立架构问题。
16. ~~**SYSTEM MM 首次初始化失败的启动状态**~~ → **已收口（2026-08-27，D114/D115 补充）**：一次失败只写入有界、只读的 ledger `stage/status/digest` 诊断槽，BootGeneration 与其余 StartPermit 保持 `StartedNotReady/MMInitializationPending`；同一 MM 可在有界预算与退避下重试，不能因此触发 D90、handoff `Failed` 或 materializer 整代清理。MM 真正死亡或 HiveBase 明确放弃 generation 时才进入 terminal path；teardown/restart authority 属于 HiveBase，现有 `MmReadyFailure*` 巨型状态机必须删除。
17. ~~**BootMemoryHandoff import stream 的数据传输形状**~~ → **已收口（2026-08-27，D115 补充）**：采用 handoff-owned、bounded、sealed、exact-MM-only 的 `RO+NX` temporary import window；窗口不进入被导入 registry 的语义集合，但进入 boot teardown 的机械映射账本，Ready/teardown 前必须精确撤销。Native ABI 只保留一次 `ImportWindowDescribe`；删除 `SnapshotDescribe/SnapshotRead`、三-word trap stream 与最大 serialized `.bss` staging，不保留兼容 decoder。
18. ~~**PackageRevision、dependency binding 与构建 provenance 的边界**~~ → **已收口（2026-08-30，D92 hard cut）**：PackageRevision 只绑定 canonical content、运行语义 contract 与 canonical dependency requirements；exact provider revisions/exports只进入PackageInstance/AssemblyRevision。完整 compiler/source/Cargo/flags/linker/environment 进入独立 signed `BuildProvenanceAttestation`，由 Package Store/admission policy按策略验证。只有改变运行语义的工具链事实以 canonical semantic contract id 进入 PackageRevision。

> 已通过默认决策收口的原问题（GUI 归属 D20、补充模型时机 D21、进程包装范围 D22、隔离语义 D23、server 拓扑 D24、标记 API D25、驱动分层 D26）不再列为未决。
> 跨 workspace UserId、认证、成员关系、默认不可见性、`/data/<username>` 与 group 目标模型已由 D69/D74/D117–D120 收口；完整 group enforcement、共享 UI、账户恢复与设备根密钥仍按触发条件后续设计，但不能回退为固定单用户标签、可编辑 passwd/shadow 文件或共享 group 密码。
> 2026-10-03：D132–D138确认每SoS本地资源服务、分阶段可替换启动、有界异步审计、持久fork与最小数据关闭保证。[D139](../decisions/D139-m1-runtime-composition.md)将工程合同收敛到[M1运行组成](lifecycle/m1-runtime-composition.md)：每VM单assembler、有限signed seed、配置单writer/RO入口、Terminal登录、本机typed通道、闭合Audit前缀、路径复制CoW树及串行恢复。当前没有剩余D1–D5用户待决项；唯一wire与实际预算、runtime按[46切片](../../openspec/changes/poc-to-target-cutover/m1-implementation-handoff.md)实施。远程workspace、clone语义、物理回收和在线替换继续后置。

## 7. 文档维护规则

- `architecture/` 全目录共同构成目标架构的**单一权威系统手册**。新架构决策必须先完成讨论、确认并更新对应正文与 ADR，再修改 PLAN、接口规格或实现。
- 每项正式决策不能只留 ADR 一句话；正文必须给出术语/实体、唯一权威、成功路径、状态转换、持久提交点、故障与恢复、可见性与安全边界、明确禁止路径，以及它取代的旧决策/过渡实现。尚未确认的推测只能进入“未决问题”，不得混写成目标事实。
- ADR 记录“决定了什么及为何”，正文记录“系统必须如何工作”；PLAN 只能引用已确认 ADR/正文拆解任务，不能借实现任务自行创造架构。ADR、正文与受影响接口必须在同一次文档更新中保持一致。
- 旧文档仅作为历史素材与设计动机参考，不修改其内容（除非后续明确立项重写）。
- 实现与本文档冲突时，未经新的明确架构决策，现状一律视为迁移债务；不得以“已经实现”为由反向覆盖手册。若新证据确实要求改架构，先回到讨论与 ADR，再更新正文、PLAN 和实现。
- 文档更新必须直接重构到自洽状态；Git 保存历史，不为保留旧文字而让权威正文长期并存互斥结论。历史 POC 行若保留，必须明确标注被哪个新 ADR 取代。
- 接口规格、runtime contract identifier 与持久格式的版本名统一遵循
  [`interfaces/versioning.md`](../interfaces/versioning.md)：`vMAJOR.MINOR` 中 major 表示破坏性
  变化，minor 只允许后向兼容新增；wire 数值字段是否编码 minor 只能由具体规范决定。
- 文档位置规则（2026-08-13 起；2026-09-06 分离修订）：事实文档一律置于 `docs/` 下对应目录（`architecture/`、`interfaces/`、`roadmap/` 粗粒度里程碑事实、`reference/` 等）；开发过程文档（实现纪律、实施计划、执行窗口）以 OpenSpec 形式置于 `openspec/`（`dev/`、`changes/`）；根目录 `README.md` 与 `docs/index.md` 仅保留入口导航。
