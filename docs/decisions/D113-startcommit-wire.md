# StartCommit wire 与启动契约收束（D113–D116，原 `docs/ARCHITECTURE.md` §4 子块）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## StartCommit wire 与启动契约收束（2026-08-20，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D113 | 启动授权使用长期 scoped `LaunchAuthority` 与线性 Move-only `StartPermit`，删除 generic KernelPermit；StartPrepare 从 authority 派生用户/workspace身份并绑定 sealed-unbound AddressSpace，StartPermit 内部保存 InitialThreadPlan（MappingId+offset），StartCommit 原子发布 Process 内部 ExecutionContext/HandleTable、AddressSpace 和初始 Thread。InitialGrantDigest 只进 StartFact 审计，不存在作为当前授权的 GrantSnapshot 对象；Permit 重复提交幂等，commit 前 Close=abort。具体语义见 `docs/architecture/execution/startup-and-exit.md` §2.18.3 和 `docs/interfaces/kernel-abi/native-abi-v2.md` §4.3 | 消除 payload 身份、内核角色表、permit type 碰撞、PC/SP 所有权混淆、过期 snapshot 权威和五对象人为拆分（2026-08-21 用户确认） |
| D114 | M1 BootGeneration bundle 来自 persistent raw store 的受保护 boot slot，包含不定长 exact RootProcessSpec/DAG/Wired RootImagePlan；kernel boot verifier 机械准备 root 并只先 StartCommit PM，PM 从自己的 InitialHandleTable 消费其余 exact StartPermit。QEMU loader 不提供 root bytes，内核不并行启动固定五角色；交互 generation 必须包含 Terminal Provider，正常包闭环必须包含 Package Store。M1 单 generation，root 失败进入 unhealthy→受控重启，不做原地替换 | 恢复 PM 作为生命周期/死亡事实根，同时避免 boot 对 pager/Package Store 的循环依赖和“loader 已降权但仍是 bytes 来源”的矛盾（2026-08-21 用户确认） |
| D115 | 所有用户 code/deps/private data/heap/thread stack/shared mapping 由 SYSTEM MM 在每个独立 AddressSpace 内随机分配并登记；跨进程 GVA 不要求唯一。不可变 RX/RO 物理页可共享，虚拟 placement 独立；Native ELF 必须 PIE/PIC，栈由系统 reservation+guard+demand growth 管理，StartCommit 校验 PC/SP、mapping generation、seal 与 W^X。熵不足显式记录 DegradedNoEntropy。纯 placement/check/PRF 机制提取到无权威 `no_std layout-core`。MM 未 Ready 时唯一例外是 single-generation kernel-private `BootRootMaterializer`：M1 为每个 RootImageMapping 一对一铸造 MemoryObject、不跨 root 去重，临时持有可移交对象/layout/resident registry 与 rollback journal；SYSTEM MM 以 sealed initial `BootMemoryHandoff` permit 在同一提交点导入 namespace high-water/accounting、永久退役 materializer并最后发布 Ready。handoff 前唯一 owner 是 materializer，提交后唯一 owner 是 SYSTEM MM，不保留 kernel fallback/双 registry | 以统一 MappingRecord/VirtualLayoutRegistry 提供 ASLR 和利用缓解，同时避免全局 VA 表的碎片、低熵与 DoS；算法复用不制造第二布局权威，也解决 MM 自身启动不能先依赖 MM 服务的循环；随机化不替代 capability/W^X/NX（2026-08-21、2026-08-24 用户确认） |
| D116 | SYSTEM Workspace Environment Service 按 WorkspaceGeneration 托管 immutable base revision、session branch 和 process snapshot；shell `export` 修改 session branch，显式 workspace-env commit 才更新 base。LaunchOperation 必须提交 exact EnvViewHandle，服务生成只读 EnvBlock 映射到 Startup Arena；env 非权限，身份/资源/secret 分别走 sealed context、typed handle/credential。Environment Service 以 NoEnvironment EntryContract 自举，不增加 ConfigView 服务 | 统一多 shell、持久化、并发 CAS、snapshot/rollback 与零 IPC getenv，同时阻止 env 成为 ambient capability 或由 assembler/shell 任意伪造（2026-08-21 用户确认） |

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
