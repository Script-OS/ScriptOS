# StartCommit wire 与启动契约收束（D113–D116，原 `docs/ARCHITECTURE.md` §4 子块）

> **后续收敛（2026-10-03，D139）**：[D139](D139-m1-runtime-composition.md)与[M1组成合同](../architecture/lifecycle/m1-runtime-composition.md)固定本地单assembler、Foundation/WorkspaceSeed阶段、普通可替换loader、assembler配置持久owner及Terminal login-control。D114/D115的一次性物化扩展到固定seed但仍在MM Ready后永久退役；旧generation的exact roster/wire/验证证据不改写成新代已实现。D128安全激活顺序保留，交互门由Terminal发布。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## StartCommit wire 与启动契约收束（2026-08-20，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D113 | 启动授权使用长期 scoped `LaunchAuthority` 与线性 Move-only `StartPermit`，删除 generic KernelPermit；StartPrepare 从 authority 派生用户/workspace身份并绑定 sealed-unbound AddressSpace，StartPermit 内部保存 InitialThreadPlan（MappingId+offset），StartCommit 原子发布 Process 内部 ExecutionContext/HandleTable、AddressSpace 和初始 Thread。InitialGrantDigest 只进 StartFact 审计，不存在作为当前授权的 GrantSnapshot 对象；Permit 重复提交幂等，commit 前 Close=abort。具体语义见 `docs/architecture/execution/startup-and-exit.md` §2.18.3 和 `docs/interfaces/kernel-abi/native-abi-v8.1.md` §4.3 | 消除 payload 身份、内核角色表、permit type 碰撞、PC/SP 所有权混淆、过期 snapshot 权威和五对象人为拆分（2026-08-21 用户确认） |
| D114 | M1 BootGeneration bundle 来自 persistent raw store 的受保护 boot slot，包含不定长 exact RootProcessSpec/DAG/Wired RootImagePlan；kernel boot verifier 机械准备 root 并只先 StartCommit PM，PM 从自己的 InitialHandleTable 消费其余 exact StartPermit。QEMU loader 不提供 root bytes，内核不并行启动固定五角色；交互 generation 必须包含 Terminal Provider，正常包闭环必须包含 Package Store。M1 单 generation，root 的 terminal failure 进入 unhealthy→受控重启，不做原地替换；SYSTEM MM 首次 Ready 前的可恢复初始化报告按本文后续补充保持 pending | 恢复 PM 作为生命周期/死亡事实根，同时避免 boot 对 pager/Package Store 的循环依赖和“loader 已降权但仍是 bytes 来源”的矛盾（2026-08-21 用户确认；2026-08-27 限定 terminal failure） |
| D115 | 所有用户 code/deps/private data/heap/thread stack/shared mapping 由 SYSTEM MM 在每个独立 AddressSpace 内随机分配并登记；跨进程 GVA 不要求唯一。不可变 RX/RO 物理页可共享，虚拟 placement 独立；Native ELF 必须 PIE/PIC，栈由系统 reservation+guard+demand growth 管理，StartCommit 校验 PC/SP、mapping generation、seal 与 W^X。熵不足显式记录 DegradedNoEntropy。纯 placement/check/PRF 机制提取到无权威 `no_std layout-core`。MM 未 Ready 时唯一例外是 single-generation kernel-private `BootRootMaterializer`：M1 为每个 RootImageMapping 一对一铸造 MemoryObject、不跨 root 去重，临时持有可移交对象/layout/resident registry 与 rollback journal；SYSTEM MM 以 sealed initial `BootMemoryHandoff` permit 在同一提交点导入 namespace high-water/accounting、永久退役 materializer并最后发布 Ready。handoff 前唯一 owner 是 materializer，提交后唯一 owner 是 SYSTEM MM，不保留 kernel fallback/双 registry | 以统一 MappingRecord/VirtualLayoutRegistry 提供 ASLR 和利用缓解，同时避免全局 VA 表的碎片、低熵与 DoS；算法复用不制造第二布局权威，也解决 MM 自身启动不能先依赖 MM 服务的循环；随机化不替代 capability/W^X/NX（2026-08-21、2026-08-24 用户确认） |
| D116 | SYSTEM Workspace Environment Service 按 WorkspaceGeneration 托管 immutable base revision、session branch 和 process snapshot；shell `export` 修改 session branch，显式 workspace-env commit 才更新 base。LaunchOperation 必须提交 exact EnvViewHandle，服务生成只读 EnvBlock 映射到 Startup Arena；env 非权限，身份/资源/secret 分别走 sealed context、typed handle/credential。Environment Service 以 NoEnvironment EntryContract 自举，不增加 ConfigView 服务 | 统一多 shell、持久化、并发 CAS、snapshot/rollback 与零 IPC getenv，同时阻止 env 成为 ambient capability 或由 assembler/shell 任意伪造（2026-08-21 用户确认） |

### D115 的运行期 DeviceLayout 熵依赖补充（2026-08-27）

`CryptoReady`不是运行期SystemMemory Endpoint的启动前置条件。block与virtio-rng driver自身可能先于
Entropy Service取得device virtual layout；若反向等待approved entropy，会构成driver→MM→Entropy→
virtio-rng driver的启动环。SYSTEM MM在approved provider尚不可用时必须显式选择
`DegradedNoEntropy`，从active BootGeneration/import identity、exact requester/request/spec、目标
AddressSpace与layout generation派生domain-separated确定性stream，并在reservation中保存quality zero与
binding digest。caller不能提供seed或quality，地址变化不能解释为安全随机化。

未来接入approved Entropy provider时，只允许新reservation消费带exact EntropyEpoch、quality与reseed事实的
输出；既有reservation的地址和quality不得原地升级。provider路径失败不能静默退回确定性stream重选地址。
这项降级只影响ASLR强度，不削弱capability、W^X、guard、generation或MemoryControl联合提交边界。

### D115 的 resident/PTE 原子性补充（2026-08-25，用户确认）

D115 的 `BootRootMaterializer` 不允许用 free-count snapshot 或多个单-range preflight 拼成全代
capacity receipt。它必须直接占住 lifecycle mapping slot、resident page slot、page-table path
与 VM leaf-ledger slot；所有 non-Copy prepared token 只保存在 materializer 自己的原地、固定容量
journal。resident page 使用 `Reserved -> Materializing -> Live`，zero/copy/tail-zero/digest/
write-window revoke 只由 trusted content gateway 的一次性 typed receipt 推进，普通调用点不能
选择 `ResidentPageSource`。全代发布固定 resident attachment→leaf owner/ledger→PTE `V` last，
MappingRecord 在全部页发布后才 Prepared→Live；失败与 rollback 都消费 exact token 逆序恢复，
commit 中禁止重新 prepare、lookup 或依赖 `expect`。这是一条对 D115 的实现约束，不引入新的
authority，也不改变 `BootMemoryHandoff` 的唯一所有权转移。

### D114/D115 的 MM 初始化失败与 handoff 传输补充（2026-08-27，用户确认）

SYSTEM MM 已 StartCommit、尚未首次 Ready 时报告一次初始化失败，不再自动把
BootGeneration 推进到 `Unhealthy`，也不触发 MM D90、handoff `Failed` 或 materializer
整代清理。kernel 只把 exact MM 身份、结构化 stage/status、failure digest、当前
BootMonotonic 与有界重试摘要写入 generation ledger 的非终态诊断槽；generation 继续停在
`StartedNotReady/MMInitializationPending`，其余 root 的 StartPermit 保持 pending。Candidate 封存前，
MM 可以在同一 Process、同一 Armed handoff 和同一 BootGeneration 内清理不完整前缀，按BootServiceSet
的有界 CPU/时间预算与退避重新导入；Candidate 封存后只能保留同一 Candidate 与ready-contract digest
等值重试，不得根据普通Ready错误重读可能已经Closing的window。预算暂时耗尽只停止主动重试，不把 pending
伪装成 Ready 或 terminal failure。MM 真正退出/fault、HiveBase 显式取消本代或机器策略决定放弃时，
才进入 generation terminal path；整代 teardown/restart authority 仍属于 HiveBase，kernel 只执行
被授权的 typed teardown mechanism，materializer 只提供仍持有的 boot journal。现有
`MmReadyFailure*` 专用巨型状态机不属于目标架构。

`BootMemoryHandoff` 的 import stream 数据面采用 handoff-owned、bounded、sealed、`RO+NX` 的
temporary import window，不采用逐三个 `u64` 的 `SnapshotRead` trap stream。窗口只映射到 exact
SYSTEM MM AddressSpace，由 boot layout 选择 GVA；其 header 绑定 schema、exact bytes、transfer
digest以及预seal即可确定的generation/source/bundle/registry与memory substrate事实。完整StartFact、
handoff object generation、InitialHandleTable snapshot与registry digest只能在StartCommit形成后由
`BootMemoryHandoffArmedFact + BootImportWindowBinding`追加绑定，不能写入预启动sealed bytes。它是
transport-only kernel projection，不是普通
Buffer/MemoryObject，不进入将被导入的 MemoryObject/MappingRecord/VirtualLayoutRegistry 语义集合，
但必须进入 boot teardown 的机械 PTE/resident journal。MM bootstrap 期间固定在 decision hart，
成功 Ready composite 或 generation teardown 都必须在 source/materializer 可释放前撤销窗口、完成
相应fence并取得exact closure；HiveBase只能在closure后scrub/revoke，失败时保持window已关闭但MM未
Ready的可重试状态，不能重开映射。整窗PTE/fence关闭后，`Closing`中每页凭exact scrub receipt、retirement与closed-page fact联合预检，成功即回收该页并推进其resident generation；其余页保持原`Closing`进度，全部`Recycled`后window才`Closed`并准入最终Ready。Native ABI只保留一次 `ImportWindowDescribe`；旧
`SnapshotDescribe/SnapshotRead` 编号、三-word chunk 和最大 serialized `.bss` staging 直接删除，
不保留 decoder 或 fallback。
