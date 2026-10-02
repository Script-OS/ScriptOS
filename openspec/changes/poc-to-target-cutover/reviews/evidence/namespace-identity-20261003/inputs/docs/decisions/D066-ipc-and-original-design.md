# 原始设计核对与 IPC 性能/安全收束（D66–D110，原 `docs/ARCHITECTURE.md` §4 子块）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## 原始设计核对与 IPC 性能/安全收束（2026-08-19，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D66 | `/bin` 是 assembler 从当前 AssemblyRevision 发布的只读 action view；assembler 是 NORMAL boot/exec、环境激活与 reconciliation 权威。PM 收缩为进程生命周期、死亡事实和 CAP 快照；VERIFY 迁出生产服务 | 消除 FAT/static table/PM 多重启动权威和测试策略污染 |
| D67 | persistent raw store 是 PackageRevision、manifest、依赖对象与引用账本权威；FAT 仅普通授权数据面。固定 cache/QEMU loader 退为过渡，目标为 Package Store 写入、校验、seal 后的动态可驱逐 cache | 保持持久性、不可变多版本、去重与可恢复性 |
| D68 | Package Store 是 dedicated SYSTEM control workspace 中用户不可登录/替换/调试/挂载/遍历的高信任 VU 服务；HiveBase 只给账本/帧/sealed map 机制，微内核不持包策略 | 包核心脱离可替换内核，同时不落入用户信任域 |
| D69 | USER/WORKSPACE/PACKAGE 是对象与执行上下文的正交安全标签；身份至少绑定 `(UserId, WorkspaceId, PackageInstanceId, ProcessId)`。`/data/<username>` 以稳定 UserId 为权威，成员治理对等不等于互读数据 | 恢复原始多用户不可见性并避免 Unix 用户目录成为权限权威 |
| D70 | CAP 升级为 typed `Grant(subject, resource/interface, rights, deadline, grantor, delegation)`；系统边界盖章真实调用者。审计覆盖 typed action、跨边界 IPC/RPC、CAP、package/assembly、namespace、device、workspace/resource，使用 hash-chain append-only 且不默认记录 payload | 单个 u32 权限位无法表达对象、委托、时限和跨边界归因 |
| D71 | content dependency 使用 consumer-local alias→exact export；service dependency 使用 InterfaceId→provider；operation 使用 OperationId；command 使用 assembler action alias。同 workspace 多版本为基本能力，运行期不重新求解 | 取消 D38/D42 的平面键与单 provider 假设 |
| D72 | 只有获授权 driver/resource service 可映射 writable MMIO、块数据面和 DMA；无 IOMMU 时不可信 workspace 禁止直接 DMA。VFS 不作为 DeviceHandle/InterfaceId/资源授权的替代物 | 全 VU U=1 RW 映射是正式安全违规 |
| D73 | clone 统一为 assembly/data/safe 子集投影；parent 只表达 lineage；不提供通用 merge。switch 有界 freeze 非 daemon，daemon 留在后台 quota；destroy→tombstone，purge 才物理删除 | 把原始生命周期设想转成可恢复、可归因的状态机 |
| D74 | data 是经 DataGrant 暴露的用户/workspace 所有数据；safe 分 user/workspace scope、按 package 隔离并使用版本化分支/单写租约；temp activation-scoped。snapshot 原子含 assembly+data+safe、排除 temp | 支持多用户、多版本、迁移与可靠 rollback |
| D75 | workspace 存储 thin-provisioned；quota/reservation 与 on-write allocation 分离，statfs 返回实际可分配量。空间只暴露 system/others 聚合和 own 明细。bootfs→raw store→Package Store→assembler→atomic pivot，失败进入显式 recovery | 避免伪分区、信息泄露与静默 RAM 降级 |
| D76 | 原生 root 是 assembler 构造的 `/bin`、`/app`、`/deps`、`/data`、`/safe`、`/tmp`、`/mnt` 视图；`/app`/`/deps` 用户不可控。包由 Entrypoint/ExecutableObject/RuntimeCode/Resource/Metadata/Export/ProvidedInterface 等可组合特征描述，不设封闭应用类别 | 支持命令、资源应用、服务、WASM 与外部生态，而不引入 Linux 全局安装树 |
| D77 | machine generation 与 workspace boot generation 都是签名不可变代际，只在 boot/single-user/recovery 切换并保留旧代 rollback；运行期只重装配用户态。bootstrap Package Store 可验证后 handoff | SoS kernel 可替换不应破坏包核心与恢复链 |
| D78 | 内存属性正交化的方向保留：package/file cache 可 DropAndReload，heap/stack Preserve+Movable，DMA Pinned，stack 使用 guard+demand growth、无固定物理栈区。单一 Owner 和未定义 Residency/commitment 的部分由 D94/D95 扩展 | 支持热插拔、回收和移动而不混淆“可丢弃”“可移动”“必须驻留”和“由谁计费” |
| D79 | 同步默认不传播：temp 永不、safe opt-in+E2E、data 按 SyncPolicy、package 仅 Package Store；远端进入带 provenance 的 quarantine branch，不能直接成为 root/exec/assembly | 防止同步机制成为恶意软件传播与供应链绕过路径 |
| D80 | 拒绝 universal resource-as-file：VFS 权威只覆盖持久 bytes/namespaces；设备、进程、网络、workspace、package、memory 使用 typed services/cap handles/actions，FHS/dev/proc 仅由 libOS 或管理视图合成 | 路径不具备表达资源所有权和操作契约的能力 |
| D81 | 不新增通用 supervisor；PM 是 boot generation 的首个 VU 生命周期根，只按 immutable BootServiceSet 维持 exact root roles。普通恢复策略仍属 assembler。PM 死亡导致 workspace generation 重启；assembler/Package Store/block root 可局部有界恢复，故障期间已有 sealed 运行态继续、新控制面操作 fail closed。AssemblyHead 使用 OperationId journal + CAS 唯一提交点；预算耗尽逐级升级至 generation rollback/recovery | 避免 PM/assembler 循环依赖，同时不新增第二套进程或授权权威 |
| D82 | versioned interface 的每个 OperationId 显式声明 `Invoke`（有界请求/回复）、`Send`（异步事件）或 `Stream`（共享数据流）；三者共用 EndpointHandle、可信身份、CAP、deadline、取消、错误和审计语义。小参数 inline，大数据只走 typed attachment | 不把所有 IPC 强制成一种同步模型；按业务依赖选择最低总成本路径 |
| D83 | assembler 在激活期把 InterfaceId 解析到 exact provider；IPC 管理服务据此建立 endpoint，微内核签发 per-process generational EndpointHandle。稳态调用不重新查名字/包/grant，不允许 receiver PID 公共寻址；provider 死亡推进 endpoint epoch 使旧 handle 精确失效 | 同时消除运行期重解析成本、PID 复用劫持和服务名伪造 |
| D84 | 调用身份、CallId、origin/current sender、workspace/package、content-addressed HandleTable snapshot、invocation grant digest、delegation、charge owner、deadline/revocation 与 audit trace 均由内核/可信 gateway 盖章。snapshot 覆盖 exact bounded table state、只用于 provenance/audit，不是第二个授权 epoch，也不替代 live handle/revocation 检查。有效下游权限取 endpoint、provider、origin 委托、resource handle、deadline/budget 和 gateway policy 的交集；reply 使用一次性 continuation，handle 仅可 Borrow/Move/收窄 Delegate。handle 的 operation budget 只在 exact interface domain 内解释，40-byte attachment 显式携带 ceiling；CPU/内存/I/O 等多维资源仍由 CallContext/BudgetSet 计量 | 防止 payload 身份伪造、confused deputy、伪造回复、越权委托、预算跨域洗白、可变 epoch 漂移与陈旧调用 |
| D85 | 同一微内核内合格的 `Invoke` 可走 direct handoff：caller 等待，内核在 provider 地址空间和 provider-owned stack 上建立 InvocationContext，捐赠有界调度预算/优先级/deadline并以一次性 continuation 返回。只迁移调度上下文，不迁移 caller 身份/CAP/用户栈；跨 workspace/机器不得 direct handoff | 获得 RPC-like 低延迟，同时保持地址空间、身份和能力隔离 |
| D86 | IPC 使用有 quota 的弹性普通 pool、低水位预扩容和内核专有 reclaim reserve；stack 服从 guard+demand growth。下游消耗默认归因 OriginExecutionContext，provider OwnCall 自行计费。E6/D33/D34 的“回收直到成功”被有界 attempt/time/resource budget 取代，耗尽返回 ResourceExhausted，reserve 失效升级 generation unhealthy | 保证回收控制面 liveness，同时关闭无限重试、资源洗白和 reclaim livelock/DoS |
| D87 | 共享内存零拷贝只能通过 typed SharedRegionHandle/BufferHandle，使用 CallerOwned/ReadBorrowed/WriteTransferred/Returned/Revoked ownership；裸 VA/GPA/HPA 不得作为 capability，默认禁止跨信任域 SharedMutable。驱动/块/网络采用 typed IPC 控制面 + credit ring/buffer 数据面，仍服从 D72 的 MMIO/DMA/IOMMU/bounce-buffer 边界 | 吸收 address-token/数据面性能收益而不牺牲类型、撤销、所有权和设备隔离 |
| D88 | assembler 可在 AssemblyRevision 中显式选择独立 providers 或一个 exact sealed combined provider 同时实现多个 InterfaceIds；不做运行时进程融合。可变状态必须只有一个提交权威，combined provider 扩大的 identity/CAP/safe/fault domain 必须显式记录。当前拒绝 IC0/IC1 式普通服务入内核/内核地址空间 | 优先通过减少调用和重复状态提升性能，不扩大微内核 TCB 或隐式信任域 |
| D89 | 跨 workspace gateway 必须重封 handle/CallContext并保留 provenance；跨机器使用认证加密、channel epoch、sequence/nonce、replay window 与 operation idempotency，transport 语义异步。IPC 验收同时测频率、链深、队列/切换/复制/pool/reclaim/安全路径；安全 audit 固定记录后批量 hash-chain，必要记录不可静默丢弃。可推广“服务预决策、内核执行 typed 预授权机械动作”的快路径，但不得搬入业务策略 | 性能优化覆盖完整调用图，并保持跨边界防伪、防重放、可审计与极简内核边界 |
| D90 | 进程退出是 PM 协调的两阶段资源注销事务：内核介导 `process_exit_declare` 原子停止全部线程并产生可信 TerminationFact；typed handle/mapping attachment 安装与 freeze 共用 ProcessId/lifecycle epoch 线性化门；PM 以 `(ProcessId, ExitOperationId)` 幂等协调 IPC/driver/MM/HiveBase/其他 provider 回收；receipt 齐全后才由内核销毁页表根、调度/IPC 机制对象并发布 CompletionRecord。正常退出、fault 和强制终止复用同一状态机；未确认回收不得复用身份/页/进程槽，失败留在 ReclaimPending 并有界恢复或升级 generation unhealthy | 保留微内核内存三层和资源 provider 单一权威，同时消除“活进程的页先被回收”、回复丢失、退出与新资源发布竞争、裸 PID 伪造、重复 free 和未回收资源被重新分配的事务窗口 |
| D91 | **优先级由 D92 取代，结构性结论保留**：确认 WASM 一进程一身份、Component/WIT/typed host interface、原始 executable 为权威且 AOT/load cache 为派生物；Native ELF 使用版本锁定 custom target；Linux ELF 等基础语义成熟后仅以用户态 personality/libOS 立项 | 先完成了 Rust target 可用性与 Linux/ScriptOS ELF 边界裁决，但“WASM 默认、Native 实验”不再是当前目标 |
| D92 | ScriptOS Native ELF 与 WASM 都是一等执行公民；同一 EntryContract 存在合规目标 ISA Native ELF 时，assembler 默认优先 Native，并在 AssemblyRevision 中一次锁定，禁止失败后静默换轨。两种格式共用 ActionHandle、LaunchOperation、StartCommit、Process/Thread 分层状态和 D90。Native ELF 以 `/app` 主对象、`/deps` RuntimeCode、sealed NativeLoadPlan、PIE/PIC、eager edge-bound relocation、版本/ABI/symbol requirements 和最小 ELF note 扩展运行；WASM 采用 Core bring-up + Component/WIT/WASIp2 正式 profile。二进制与 package manifest 只声明 requirements；PackageRevision 固定自身内容、运行语义和这些 requirements，assembler/系统把最终 provider revision、export 与 CAP 锁入 PackageInstance/AssemblyRevision | 保留 WASM 可移植与受控 runtime 能力，同时让已经具备完整工具链和正式装载契约的机器原生程序成为系统默认高效路径；避免把原生重新退化为 flat blob、环境库搜索或权限旁路 |
| D93 | 内存粒度正式分层：HiveBase 默认以 2MiB workspace extent 做物理分配/回收/hotplug，MM 在其中管理 512 个 4KiB GPA slot；VS 进程页从正式 VM 起一律以 4KiB 为标准，2MiB VS leaf 只在 backing/权限/security/lifecycle 完全一致时作为可拆分优化。跨 workspace sealed 子页使用 4KiB G-stage leaf 或 visibility 完全一致的整 extent | Native ELF 段、WASM linear memory、stack guard、CoW 和文件页不能由 2MiB block 安全/经济地表达；同时保留 workspace extent 与 HPA 管理的简单边界 |
| D94 | 内存长期逻辑对象只有 MemoryObject 与 MappingRecord；页驻留是内部状态，不暴露全局 PageObject。SecurityScope、ChargeOwner、BackingAuthority 与 LifecycleAttachments 分离；MM 是映射/commitment/fault 权威，Package Store 保持 sealed package cache 权威，MM 保持 anonymous/file-backed VM page 权威，同一 backing page 不得出现两个独立 dirty/提交权威。文件 mapping 初期只读，私有写转 anonymous CoW，共享可写 file mapping 延后 | 避免复制 Linux mm/VMA/page-cache 组合体，关闭共享对象计费洗白、双缓存写回冲突和文件 revision TOCTOU |
| D95 | 明确 VirtualReserved/PreserveCommitted/Resident/ReloadableResident 四种量；无 swap 初期禁止匿名内存无担保 overcommit。Preserve 在首次可写前必须取得 HiveBase/workspace commitment，合法已 commit fault 不得再返普通 OOM；WASM memory.grow、heap 和 stack frontier 先 commit 后可见。内存属性扩展为 Reclaim/Mobility/Residency，pager-critical 为 Wired、DMA 为 Wired+Pinned | 把“按需分配”与“是否保证保存内容”分开，防止系统在写入发生后才发现无法兑现不可丢失内存 |
| D96 | SoS 管理的 VS fault 唯一权威语义是内核经不可伪造 `InitialPagerMode` 绑定启动状态：普通进程的 `ServicePager(PagerBinding)` 把可信 FaultContext 派发给 exact SYSTEM MM；BootServiceSet root 以 `BootWired(BootGenerationId, RootRoleId)` 启动，不伪造尚不存在的 MM endpoint，MM Ready 前出现额外 fault 即 generation 不变量破坏。应用不可替换该模式。FaultReplyHandle 一次性绑定 exact process/address-space/mapping/page/epoch，MM 返回 typed Install/Reject/Fail/Cancel，内核只执行 W^X、scope、generation、TLB/I-cache 与 D90 gate 的机械校验。G-stage fault、kernel-mode fault 和完整外来 guest OS 自管的 VS fault 均不得进入该 pager | 实现用户态内存策略，同时防止伪造 fault/reply、陈旧安装、MM 泛化映射权、confused deputy、启动递归和跨特权级异常混淆 |
| D97 | 逐 fault pager IPC 是基线；FaultPermit 只允许 MM 对 exact MappingId/epoch、对象页、权限、已扣 commitment/reserve 和预留 oplog 作批量预决策。zero/COW/已 resident RO page 可机械快化，cache miss、新 commit、权限提升、executable 首次物化和 device mapping 必须慢路径。install、unmap、CoW、共享撤销与 D90 freeze 共享 epoch/attachment 线性化；页复用必须等待跨 hart TLB 和 DMA/device receipts | 吸收微内核 IPC 性能经验，但不让快路径成为第二个 pager 或产生未计费、不可恢复、use-after-free 的 PTE |
| D98 | assembler/BootServiceSet 计算并 Wired pager-critical 闭包，为每 Thread 预留 FaultWait、为 pager/reclaim 保留独立 IPC/内存和 MM replacement budget。MM 死亡后 resident PTE 可继续、旧 permit 默认随 PagerEpoch 失效、新 mutation fail closed；新 MM 依据 checkpoint、bounded recovery journal、KernelMappingView/PTE、HiveBase/Package Store ledger 和 D90 facts 对账，不能闭合则 generation unhealthy。秘密页禁止跨 security scope 内容去重，owner 变更前 scrub；SYSTEM MM 属 TCB，只承诺 fail-stop 恢复和跨 workspace/设备机械遏制，不宣称 Byzantine 容错 | 关闭 pager 自缺页、低内存递归、恢复时猜测归属、fault storm、stale cache、数据残留和共享物理页侧信道等对抗性盲区 |
| D99 | 整机关机/重启是 HiveBase 唯一线性化的 MachineShutdownOperation；调用者必须持有 generational MachinePowerControl，shell exit、PM 或单个 guest SRST 均不构成全机请求。提交后关闭新 workspace/exec/assembly/package/persistent admission，assembler 按 AssemblyRevision 反向依赖 drain，PM 以 WorkspaceCloseEpoch 抑制预期 root restart 并执行 D90，内核发布 KernelQuiesced，HiveBase 最终停止所有 workspace/hart 后调用 SBI。graceful 有界升级为 forced，任何 forced/flush/receipt 失败标记 Unclean 但不得无限阻止关机；clean 只由 store/block durable flush 和 BootSessionClosed 证明。PowerOff 与 RebootCurrentGeneration 共用同一收口路径 | 把会话退出、workspace 停止和整机掉电分开，保持 assembler/PM/HiveBase 既有权威边界，防止伪造关机、root 被重启、单 guest 越权掉电、固定 PID 级联和失败 spin，同时在完整设备/事务设计后置时仍提供可终止且不伪造 clean 的基本系统闭环 |
| D100 | Process 持有地址空间、身份、共享 handle/CAP table 和 D90 生命周期，Thread 是内核唯一可调度实体并拥有寄存器、stack/TLS、wait/fault、预算和 ISA/execution-class tag；语言 task/future/fiber 只存在于用户 runtime。StartCommit 发布初始 Thread，后续创建与 mapping/lifecycle gate 原子关联；thread_exit 只结束自身，唯一 live-thread 1→0 转换触发一次 Process D90，process_exit 冻结全部 Thread；未处理的同步硬件 fault 默认终止共享地址空间的整个 Process | 消除一 ProcessContext 同时承担地址空间、线程、队列和调度状态的混淆，在不增加第三套内核 task 实体的前提下支持 Native/WASM runtime、多线程、join、D90 和未来异构 execution class |
| D101 | 内核只提供一个 wait core：既有 typed handle 通过 WaitSource/readiness sequence 进入 bounded wait_many，空集合+deadline 表达 sleep；每 Thread 至多一个 generational WaitId，registration 后二次检查关闭 lost wake，ready/timeout/cancel/revoke/death 以 terminal CAS 保证只入队一次，恢复时重新 poll/copyout，禁止 wake 跨上下文写保存的用户 VA。异步 Invoke 以 caller-side InvocationHandle 成为 source；AtomicWait 把 local VA 解析为 MemoryObject+offset+SyncEpoch 并绑定 MappingEpoch，支持 spurious wake，不把 VA 当 capability。初期不提供持久 WaitSet、kernel mutex/condvar/semaphore 或 PI-futex | 让 IPC、pager、completion、shutdown、runtime synchronization 共用可证明的等待/取消边界，关闭检查后睡眠、ABA、重复 enqueue、buffer unmap 任意写、超时伪装业务回滚和共享地址伪造，同时控制内核对象数量 |
| D102 | HiveBase 持有 machine-generation BootMonotonic，时间值绑定 ClockEpoch；kernel wait、IPC/CAP/shutdown/reclaim 使用 absolute monotonic deadline，workspace time view 在后台/freeze 时继续前进，wall clock 不参与安全判断，reboot/不连续恢复推进 epoch。runtime 自管 timer heap，初期无公共 Timer 对象；ready queue 为空时内核编程最近 deadline 并 WFI，不能把全部 Waiting 当死锁 halt。SYSTEM root 仍走相同调度器，只能从 BootServiceSet 获得有界、可计费的 recovery CPU reserve | 防止 wall-clock 回拨、freeze 延长授权、相对 timeout 漂移和无工作即停机，同时给 pager/PM/shutdown 在资源压力下留下可审计的最小推进预算而不创建无界 SYSTEM 特权 |
| D103 | StartupContext 分为有界不可变 StartupData/EnvBlock 与显式 InitialHandleTable；argv/env 不产生权限，stdio/working-directory/namespace 等按槽传递 generational typed handle，未列出 handle 不隐式继承。普通 ExecutionContext 只能由 assembler scoped LaunchAuthority seal，root 只能来自 BootServiceSet handoff；PM 只协调/提交不能补填。Process 内部 identity+HandleTable、AddressSpace 与首 Thread 由 StartCommit 一次发布，StartFact 只保存 initial grant digest；initial staging 只允许 exact-generation Move 与受限 Delegate，拒绝 invocation-local Borrow；commit 前重查 revocation/deadline，abort 恢复 Move 原 generation并 release Delegate reservation | 防止环境字符串、PM/PID、父进程 fd 表、启动后补身份/handle、Borrow 生命周期升级或裸 UART 成为隐藏授权面，并让 Native/WASM 共用同一执行输入输出契约 |
| D104 | 标准输入输出采用 ByteSource/ByteSink；匿名 ByteChannel 提供 bounded credit、partial I/O、WaitSource、AtomicWriteLimit、last-writer EOF 与 all-reader BrokenStream。文件重定向复用同一接口，pipeline 的 stages 独立准备并并发 StartCommit；CompletionRecord/ProcessHandle 取代 W-block status，当前不引入内核 process group | 取代固定 capture 区和 `/tmp/.pipe` 顺序模拟，在不复制 POSIX 全套对象的前提下获得真实 backpressure、close、失败回收和 shell 可组合性 |
| D105 | SYSTEM Terminal Provider 持有 InteractiveSeat、workspace-scoped TerminalSession、presentation/profile 与 seat/controller/foreground binding；应用 stdio稳定连接 TerminalSession，workspace 切换只替换外侧 SeatBinding。detach 不 EOF，后台输出留原 session；scrollback有界且截断显式，可靠输出必须使用 lossless file/log sink | 让 A/B workspace 可往返切换且不改写每个进程 stdio，分离物理设备、虚拟终端、调度和持久日志，并阻止后台输出串线 |
| D106 | WorkspaceFocusOperation 由 HiveBase 以 FocusEpoch 唯一线性化；Terminal Provider 只提供 exact generation/epoch/deadline 的 one-shot SeatBindingPermit。FocusEpoch、SeatBindingEpoch、ForegroundEpoch、ControllerEpoch 分离；旧 InputBatch 不得重标，新旧切换窗口 input fail-closed。pre-commit失败保留旧 focus，post-commit provider失败保持新 focus并对账，不静默回滚 | 关闭旧输入重放、A/B 双投递、provider伪造 focus、slot ABA、准备失败先冻结旧 workspace以及跨 shutdown/restart 错接 generation 等竞态 |
| D107 | shell 统一为 InteractiveShellEntryContract-v1.1；assembler 的 InteractiveProfile选择 exact ShellAction并负责 controller-loss恢复。每 TerminalSession只有一个 ControllerLease；并行 shell使用多个 session，同 session嵌套/替换通过 ready-before-commit的 ControllerHandoff推进 ControllerEpoch。无固定 shell PID、shell syscall、隐式 signal或内核 process group | 兼容 bash/zsh 等不同用户态 shell而不固化其语法/实现，让 shell可崩溃恢复、嵌套和替换，同时保持 terminal/focus/launch权威不被 shell接管 |
| D108 | Native v1 正式支持相对/绝对 symlink，但 symlink 只保存 TargetText，不携带 capability、对象身份或执行权。每次解析绑定发起 handle 的 ResolutionRoot：正常 Namespace/WorkingDirectory 以进程 NamespaceRevision 为根，窄 DataGrant/委托 handle 以 synthetic grant root 为根，委托只能收窄。每分量重新校验可见性/grant，open 在一致 directory revisions 上一次签发 exact handle；follow/retry/长度均有界。`/app`/`/deps` 可含 immutable link，`/bin` 永远是 ActionView；hardlink 与动态 mount 后置 | 保留用户和工具链实际需要的 symlink 语义，同时关闭绝对链接逃逸、ambient namespace 扩权、symlink swap TOCTOU、循环 DoS、未声明依赖和伪造 executable/action 等路径 |
| D109 | 本地 capability/handle/CallId 的不可伪造性来自 authority-local typed table、CallerContext、generation/epoch 与不复用纪律，不依赖随机编号。随机字节由用户不可控的单一 SYSTEM Entropy Service 通过显式 RandomInterface 提供；approved source 经授权 driver/HiveBase sealed input 进入，Native/WASI 不得 ambient fallback。无安全熵时最小本地系统进入 DegradedNoEntropy 继续运行，但密钥、不可预测 token 和无独立 nonce 唯一性证明的安全操作 fail-closed。provider state 不进入 workspace snapshot/clone/rollback，崩溃后必须 fresh reseed；VERIFY deterministic provider 只存在于无生产 signing/enrollment capability 的专用测试装配 | 让本地微内核安全不被硬件 RNG 可用性绑架，同时不把时钟、PID、固定 seed 或恢复后的旧 DRBG 状态伪装成密码学安全随机；统一 Native/WASM random 接口并关闭低熵启动、source 伪造、回滚重复流、reply 自动重放、耗尽攻击和测试熵污染生产边界 |
| D110 | 正式 Native VU→VS ABI 完全取代当前 0–12 POC，不承担旧编号兼容；Native ELF/NativeLoadPlan/StartCommit exact 匹配 KernelABIRevision。逻辑陷入面只保留 `cap_invoke`、`wait_control`、`current_execution`：target handle type/revision 分隔 operation schema，blocking invoke/receive 只融合 D101 wait core；大参数使用 typed BufferHandle，除 AtomicWait 外不把 local VA 当 capability。HandleAttachment 固定 40 bytes；Restrict/Duplicate 使用 exact 32-byte GrantRestriction，Close 无 descriptor/deadline且不依赖 provider/object 存活。进程/线程/映射/workspace等策略先由 assembler/BootServiceSet/MM/HiveBase生成 exact one-shot permit，PM 只能机械协调/提交；文件、terminal、包、设备、随机和 service policy不成为 syscall。ProcessExitDeclare 只做 D90 freeze且无需 PM批准；Native/WASI/SYSTEM复用同一能力语义，Linux personality后置 | 把“极简微内核”落实到真实 trap边界，删除 PID/GPA/raw console/SBI passthrough和内核策略入口；同时关闭 generic invoke类型混淆、attachment半转移、预算丢失、PM自填身份、阻塞双状态机、pageable pointer递归 fault、trap寄存器泄漏、退出半回收和旧 ABI残留，并允许 direct handoff/register inline 等性能优化在同一安全语义内实现 |

> D66–D120 为 2026-08-19 至 2026-08-22 原始设计核对与后续 IPC/进程生命周期/执行载体/内存 pager/关机/线程等待时间/交互终端/namespace/安全熵/Native ABI、可信启动、地址随机化、workspace env、身份/凭据与 group 讨论中确认的目标决策。权威手册、ABI 与 PLAN 必须同步更新，代码现状只作为迁移证据；D111 之后的正文分别见对应决策分卷。

### D109 的 M1 定量收口（2026-08-29）

D109 的算法、wire、health、quota与secret-memory未决项已经由
[`RandomInterface v1.1`](../interfaces/service-protocols/random-interface-v1.1.md) 定稿。production固定
HMAC_DRBG-SHA-256与QEMU virtio-rng non-physical approved source；source screen只能检测明显卡死、重复和
传输错误，不宣称完成SP 800-90B entropy assessment。`RandomFill`固定为direct、non-idempotent、
`WriteTransferred Buffer + invocation-scoped Borrow`，最大64KiB；无BestEffort或弱随机fallback。

对抗审计同时确认D109要求的域事实已存在于内核权威，但审计当时的Native ABI v4在两处丢失：
`LaunchAuthorityScope`中的`WorkspaceGeneration`没有进入StartFact/SealedCaller，Endpoint
`ObjectRef + EndpointEpoch`没有进入Receive envelope。裁决为无兼容硬切Native ABI v5：
`ExecutionContext/BoundExecutionContext/SealedCaller`统一持有既有`WorkspaceGeneration`；
`ReceivedCallerIdentity`使用原56-byte record的reserved 12..16承载nonzero generation；
`ReceivedInvocationEnvelope v2`在header加入exact Endpoint slot/generation/epoch，header由176增至192、
最大值由384增至400。v4/v1 decoder、target和双轨分支必须删除，不能由RandomInterface payload、启动槽或
provider本地配置补齐身份。该硬切已于2026-08-29完成，当前仓库只保留Native ABI v5与
`ReceivedInvocationEnvelope v2`；下文“必须”描述的是已经执行完毕、仍须保持的迁移不变量。

v5切片还必须删除`BootRootLaunchSpec.workspace_generation`这份重复authority，LaunchAuthorityScope唯一从
`BoundExecutionContext.workspace`派生；signed ExecutionContext、materializer、StartFact和所有equality gate
均比较完整`WorkspaceId + generation`。`hash_sealed_caller`的消费者
`DelegationChain root/delegated v2`同步升v3；任何直接编码BoundExecutionContext/StartFact的boot digest也必须
换域，不能只改Rust字段而沿用旧canonical bytes。

秘密内存采用闭集`MemorySecurityClass::{Ordinary,SystemSecret}`。class由`RootImagePlan v3` mapping声明
需求、由现有machine profile对exact plan digest批准并经root semantic verifier复核，不增加第二份mask或
machine profile。class必须贯穿MappingRecord、resident/MM import/materialization digest、snapshot/bulk/
DMA/export gate和D90 scrub；仅Entropy source scratch允许对exact approved source执行一条
`WriteTransferred`例外。generic typed AddressSpace reclaim与exact scrub receipt未闭合前，Entropy与
Credential root不得production-reachable。

SystemSecret的实现格式也已定为无兼容硬切：`RootImagePlan v3`的permissions低octet编码RWX、高octet编码
class；`LayoutMappingSet v6`逐record加入class；`SOSMMI5`用object payload word 46编码class；
`ResidentPageClaims`与`ScriptOS ResidentPageHandle v2` integrity domain同样携带class。现有
MachineBootRootProfile继续批准exact plan digest，但BootRootPolicy必须在全部root image/handle、resolved
Endpoint graph与DMA/non-DMA Endpoint bulk slices完成解析后，以一次authority-free联合门验证Entropy exact
tuple，不能只看header或硬编码role。Invocation terminal策略另以304-byte policy rule的
byte 11编码closed `NoBulk/ReturnOnAnyTerminal/RestoreOnProviderReplyElseRevoke`，PolicySet与InvocationGrant
domain均升v2；sealed disposition必须贯穿InvocationPolicyDecision与custody journal，不能只存在digest中。
这不是Random私有kernel入口。

### D92 的 PackageRevision/dependency/provenance hard cut（2026-08-30，用户确认）

本条明确取代 2026-08-27“PackageRevision 绑定 exact dependency revisions”的补充，不保留双重解释。
`PackageRevision` 是 canonical package content、运行语义与 dependency requirements 的自身身份，不是
一次 workspace 装配闭包，也不是完整构建过程身份。它绑定 exact payload/object bytes、会改变装载或
运行行为的 canonical semantic contract（target/ISA feature、Entry/Ready、Kernel/Trap/Startup ABI、
loader policy），以及按 `DependencySlotId` 严格递增的 canonical requirements：provider identity、
version constraint、ABI contract、symbol-version set、optional revision pin 与 requirement flags。

resolved `DependencySlotId -> exact provider PackageRevision/export` 不进入 consumer PackageRevision。
assembler 在当前 workspace policy 下完成选择，并把 exact graph、realm 与 effective CAP 一次锁入
`PackageInstance + AssemblyRevision`；随后 `ActionHandle`、`NativeLoadPlan`和派生cache key只引用这份
closed result。requirement变化会产生新的consumer PackageRevision；只改变满足同一requirements的
provider选择，不改consumer PackageRevision，但必须产生新的PackageInstance、AssemblyRevision和全部
依赖闭包派生物。Package Store只验证candidate与requirements，不能替assembler选择workspace绑定。

compiler identity、source revision、Cargo/build-std invocation、完整codegen/link flags、linker script
与构建环境进入独立 signed `BuildProvenanceAttestation`，由Package Store/admission policy验证并绑定
exact self PackageRevision。相同bytes、semantic contract与requirements可以共享一个PackageRevision，
即使provenance或最终dependency bindings不同；策略仍可按attestation分别信任或拒绝。只有确实改变
运行语义的工具链事实才以canonical semantic contract id进入PackageRevision，原始命令行本身不进入。

C3 closed-world SYSTEM roots没有ordinary runtime package requirement。它们的exact root revision集合、
`StartAfter`与generation-local role由BootServiceSet profile和`root_input_digest`固定，不能作为
“boot特殊所以exact dependency仍进入PackageRevision”的例外。未来root若允许RuntimeCode依赖，必须与
新的loader policy/BootGeneration schema原子换域，并把exact graph留在boot deployment closure。

## D71/D77 长期目标补充（2026-09-07 用户确认）

- **D77：每 workspace 的 kernel 选择保留。** 不同 VM workspace 长期可选不同 kernel 版本或
  完整外来 guest OS；M1 的单 SoS kernel pair 不构成永久限制。kernel 的选择、可信分发、
  workspace generation 绑定和失败/回滚契约后续独立设计；不引入运行期原地 kernel 热替换。
  正文见 `architecture/lifecycle/boot-and-initialization.md` 与 MM 的外来 guest 页表边界。
- **D71：直接 RPC 命令保留。** 命令可绑定已装配 provider 的 typed interface operation，
  不要求为转发 RPC 新建包装二进制；M1 后置。D71 的 action alias、InterfaceId、OperationId
  与 package dependency 命名空间仍然分离，命令文本不成为权限。参数编码、stdio、取消和
  completion 等完整命令契约尚需独立设计，不能由当前 ASM/SHELL 实现自行补默认值。
  正文见 `architecture/foundations/authority-and-trust.md` 与 shell 契约。

理由：版本化 workspace 与服务可直接组合的长期意图不应因 M1 只实现一条可用路径而被静默
删除；同时，保留目标不等于授权当前 C3 预建 loader、RPC adapter 或新的运行期实体。

## D72/D90 设备退出补充（2026-09-08，按用户授权采用推荐方案）

设备硬件静止与资源释放必须是两个事实。driver D90后，HiveBase在原Revoking lease及原
revoke operation下先完成queue/reset/IRQ quiesce，保留全部MMIO/DMA attachment、physical
owner和backing；随后才能解绑。只有attachment计数归零，才能产生stopped/released grant。
成功quiesce重试不重复硬件；失败保留原owner，不能以reset写入或driver已死代签DMA停止。
不新建quiesce manager或持久游标。规范与实施边界见
[`设备与资源服务§7`](../architecture/system-services/device-and-resource.md#7-revokedriver-death-与-d90)，
裁决原因与后续wire/journal接线见
[`临时记录§39`](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md#39-设备硬件静止先于attachment释放)。


**2026-09-08 D72/D90补充的正式接线**：private fn25独立返回quiesced grant，先记入kernel
原Revoking slot，再清Stop journal供解绑使用。全D90与全IPC后逐设备执行真实VirtIO reset/PLIC
closure；没有attachment/pin terminal与Released，不签driver级回收完成。保持256KiB栈，
不增加常驻进度表。实现边界与证据见[临时记录§40](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md#40-c3设备静止接入正式退出路径)。


**2026-09-08 D72/D90附件接线补充**：全部Device已静止后，原attachment slot驱动逐项
DMA/MMIO逆序解绑。DMA typed completion只从保存的fn25 grant与exact attachment派生，
复用revoke operation编号，拒绝外层自报。pin/Buffer terminal及driver reclaim另行闭合，
详见[临时记录§41](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md#41-从已保存的静止事实推进附件解绑)。

**2026-09-08 D72/D90 pin与Device闭包补充**：正式整代退出先terminal revoke原DmaWindow，
再quiesce/解绑，从原custodian pin journal完成backing unpin/release和resident DMA detach，最后
fn24及driver receipt。lifecycle由ObjectAuthority联合核对无残余pin和无可用DmaWindow；terminal
Buffer引用保留至后续D130/HandleTable关闭，不把引用清零当作DMA停止事实。不增加owner副本，
裁决与验证见[临时记录§42](../../openspec/changes/poc-to-target-cutover/decision-review-2026-09-08.md#42-dmawindowbacking-pin与device完成凭据)。


### D92 内容依赖表的定量取舍（2026-09-09，用户授权推荐）

C4先固定[content requirements v1.0](../interfaces/storage-formats/package-content-requirements-v1.0.md)：
包内nonzero u32 slot、logical PackageId、RuntimeCode/Resource分型、版本三元组半开区间及显式pin。
Native DT_NEEDED不允许optional binding，Resource可按workspace policy缺席。DtNeededOrdinal
留在单ELF，ServiceRequirements按InterfaceId另表，不创造统一服务/文件名字空间。该codec只检查
内容约束的canonical shape，不能代签完整PackageRevision、ELF、provenance或已授权provider选择。
剩余设计门与裁决理由见OpenSpec临时记录§77。
