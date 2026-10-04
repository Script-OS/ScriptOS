# SYSTEM Workspace Environment Service 与 StartupData（原 §2.22.1）

> **M1部署（D139）**：Environment是normal VM本地、以SYSTEM主体运行的普通服务；SYSTEM身份不意味着部署于SYSTEM VM。它以NoEnvironment启动，拥有独立raw domain及env base/session/view；用户EnvView在admission后选择。fork仅含持久base，配置读取不依赖Env。详见[M1持久版本合同](../lifecycle/m1-runtime-composition.md#7-vfsenvironment与持久版本)。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../../architecture/index.md)。

## 2.22.1 StartupData 与 InitialHandleTable

`StartupBlock` 只是总称，必须分成不可伪造权威之外的启动数据与显式 handle 表：

```text
StartupContext
├── StartupData                 immutable, bounded, length-coded
│   ├── EntryContractId
│   ├── argv[]
│   ├── EnvBlock mapping reference     absent only for NoEnvironment EntryContract
│   └── ABI/action display metadata
└── InitialHandleTable          typed, generational, rights-bounded
    ├── StandardInput?
    ├── StandardOutput?
    ├── StandardError?
    ├── WorkingDirectory?
    ├── Namespace
    ├── ProcessSelf
    └── entry-contract-specific handles
```

真实 `UserId/WorkspaceId/PackageInstanceId/ProcessId`、当前 HandleTable、namespace
revision 和 charge owner 仍由内核可信执行上下文与 assembler（root 为
BootServiceSet）sealed LaunchOperation/StartCommit permit 绑定；PM 只保存并转交
内核已盖章的 ProcessSnapshot，不能补填这些字段。`StartupData` 中即使存在便于
展示的同名字段，也不构成授权依据。argv 与 EnvBlock 都是有界、长度编码、只读的
启动投影，禁止依赖调用者用户地址或无上限字符串。环境变量只能影响应用自己的
普通策略：它不能选择 `/deps` 绑定、loader、pager、provider、namespace、DataGrant
或设备权限。`PATH` 在原生 shell 中至多是 `/bin` ActionView lookup 策略，不能把
任意文件变成 executable authority。

### Workspace Environment Service：base、session branch 与 process snapshot（D116）

workspace env 的唯一持久权威是 SYSTEM control workspace 中的统一 Workspace
Environment Service，不是 shell 内存、assembler 临时 map、普通 VFS 文件或内核。
服务实现用户不可替换，但值可以由持有相应写 capability 的用户工具修改；服务必须
从 sealed caller context 取得 workspace/user scope，拒绝 payload 自报身份。

同一个服务托管三层 revision：

```text
Workspace Base Environment             persistent, per WorkspaceGeneration
        ↓ derive
Session Environment Branch             per shell/session, persistent across shell handoff
        ↓ seal for LaunchOperation
Process Environment Snapshot           immutable EnvBlock mapped read-only
```

Workspace base 使用不可变 `WorkspaceEnvRevision`：

```text
WorkspaceEnvRevision
├── WorkspaceId + WorkspaceGeneration
├── RevisionId + ParentRevisionId
├── CanonicalEnvironmentMap + ContentDigest
├── CommitSequence
└── AuthorIdentityFact
```

修改必须提交 `expected_revision + bounded mutations` 并以 CAS 产生新 revision；并发
写冲突返回 `RevisionConflict`，不能 last-writer-wins 静默覆盖。base revision 属于
workspace metadata，随 workspace snapshot/fork/rollback 选择 exact revision（D137；fork默认取父本同一持久版本），不作为
`/data` 中可绕过服务编辑的普通文件。服务自身通过声明 `NoEnvironment` 的普通
EntryContract 由 assembler 启动，从而不形成“先有 env 才能启动 env 服务”的循环。

普通 `export KEY=value` 修改当前 session branch；显式的
`workspace-env set/commit` 才以具有 `WorkspaceEnvWrite` right 的操作更新 workspace
base。多个 terminal/shell session 可以从同一 base 派生不同 branch；shell 替换、
controller handoff 或 workspace 切出/切回不自动销毁 branch。进程内 `setenv()` 只改
libOS 本地 overlay，既不写回 session，也不写回 workspace。持有 spawn/EnvDerive
rights 的进程若要把 local overlay 传给新进程，必须向 Environment Service 提交有界
mutation 派生新的 EnvViewHandle，再把 exact handle 交给 assembler；系统不隐式复制
父进程内存中的字符串表。

裸 RevisionId 不是选择凭证。Environment Service 签发 scoped `EnvViewHandle`：

```text
EnvViewHandle
├── WorkspaceGeneration
├── BaseRevision + SessionBranchRevision
├── VisibleKeySet
├── Expiration + RevocationEpoch
└── ViewDigest
```

shell/spawner 向 assembler 交付 exact EnvViewHandle，而不是自报 `KEY=value`。assembler
核对同一 workspace generation、EntryContract/package 声明的 key allowlist 和 view
有效性；Environment Service 生成 canonical EnvBlock，SYSTEM MM 把它映射到 Startup
Arena，InitialLayoutSeal/StartPermit 同时绑定 `EnvRevision + ViewDigest + MappingId`。
运行中的 `getenv()` 由 libOS 直接读取该只读映射，稳态零 IPC；base/branch 后续更新
只影响新 LaunchOperation。确需 live config 的应用必须另获显式 watch/service handle，
不能让同一启动页在背后可变。

持久Assembly只固定环境来源规则：NoEnvironment，或调用者显式交付EnvView的模式，
后者保存可见key上限和EnvBlock最大bytes。key上限必须是EntryContract allowlist的
canonical子集，容量为1..=Startup ABI的256KiB；空子集仍要求Environment Service生成
合法空EnvBlock，不等于NoEnvironment。实际view可以更窄，缺少某个允许key不构成
契约缺失；allowlist不把key声明成必填值。超过容量的新启动失败，不截断配置或静默
退回NoEnvironment。这个上限不是内存commitment，也不证明已存在可容纳的EnvBlock。

base/session revision、实际values、view digest、expiration/revocation和WorkspaceGeneration
不进入持久Assembly的环境选择。旧Action仍固定原key/容量规则，每次Launch接收本次
显式view；同一Launch的Resolve重试继续使用已固定的exact view/revision，不重读最新
base或自动续期。assembler不能从静态策略构造EnvView，也没有默认继承父环境的分支。

key 大小写敏感并使用受限 ASCII identifier，value 为无 NUL 的 UTF-8；duplicate key、
非法编码和超过单 key/value/总 map 上限的输入全部拒绝。canonical encoding 按 key
排序；服务存字面值，不执行变量、`~`、command substitution 或路径展开。

env 永不成为权限事实：cwd/namespace/stdio/DataGrant/device 走 typed handles，真实
身份走 sealed ExecutionContext，secret/token 走 credential capability。`HOME`、
`PWD`、workspace id 等兼容字符串至多是显示提示，任何 provider 都不得据此授权。
认证 secret 不进入 env；Credential Service 只接受 §2.25 定义的 SecretBufferHandle，
AuthenticatedSession/WorkspaceAdmission 也是 typed handle 而不是可导出的 token 字符串。
Environment Service 故障不影响已有 EnvBlock；需要 env 的新启动在 Resolve 阶段
fail-closed，只有 EntryContract 明确声明 `NoEnvironment` 才可在服务不可用时继续。

handle 不做 Unix 式“复制整个父进程 fd table”隐式继承。shell/调用者只能向
assembler 提交期望的 stream binding 与自己有权提供的 source handles；assembler
在 LaunchOperation 中逐槽批准 `Move`、受限 `Delegate` 或新建 endpoint，PM/内核
只执行已批准参数。未列出的 handle 不进入子进程，delegate 只能收窄
rights/deadline/interface-scoped operation budget/delegation depth。

InitialHandleTable 不接受 `Borrow`。这里的 BorrowScope 属于一次 invocation，
StartCommit 返回后必须统一回收；把它放进初始表会把临时调用引用静默升级成进程
生命周期引用。需要共享长期入口时由 assembler 批准受限 Delegate；需要唯一所有权
时使用 Move；新建 endpoint 则由启动事务直接持有新对象的初始 reference。

`Move` 在 Prepared 阶段把 source slot 从 `Occupied` 变成
`Escrowed(LaunchOperationId, exact generation)`：原持有者暂时不能使用，目标进程
也只能持有不可见的 reserved entry。StartCommit 在发布目标表的同一线性化点永久
消费 escrow；abort 则把原 source slot 恢复为 `Occupied`，raw handle/slot/generation
逐字不变。禁止先 Close 推进 generation，再“补发一个差不多的 handle”；那会破坏
等待者、审计和幂等重试。所有启动数据、初始 handles、stream endpoint attachment、
ExecutionContext、AddressSpace、首 Thread 和目标 HandleTable 都在 Draft/Prepared
阶段建立，并与 D90 lifecycle gate 一起由 `StartCommit` 一次发布；提交前失败必须
原子撤销已经 escrow/reserve 的 handles，提交后不得再偷偷补 stdin、身份或扩权。

Native libOS 可以把三个标准槽在进程内部适配成 `0/1/2`，WASI adapter 可以映射到同一组 host streams；数字 fd 与 WASI resource 都只是局部 ABI，不成为内核公共命名空间。没有输入输出的 headless service 可以缺省相应槽，应用必须看到明确的 `NoStandardStream`，不能自动回落裸 UART。

### StartupData v2 的固定边界

StartupData v2 的 exact wire、容量和首次 entry 寄存器由
[`native-abi-v9.1.md`](../../interfaces/kernel-abi/native-abi-v9.1.md#44-entrycontract-v11-与-startupdata-v2)
唯一规定。这里的服务契约只拥有 EnvBlock 内容和 EnvView 生命周期，不能另造 StartupData
变体。`a0/a1/a2` 分别发布 StartupData VA、exact bytes 和 revision；StartupData 必须是
RO+NX、完整 resident、content-sealed 的独立 mapping range，EnvBlock 如存在则是另一块满足
同样属性的 mapping。

StartupData 对 EnvBlock 的引用字段已经固定为 `VA + bytes + EnvBlock ABI revision +
WorkspaceEnvRevision + ViewDigest`；EnvBlock 内部 canonical key/value encoding 仍由 ENV-1
的同一生成源固定。Environment Service 和 assembler 必须在 layout seal 前核对引用与 mapping
一致性，StartCommit 只重验不可变布局事实，不在生命周期提交点重新解析用户内存。

InitialHandleTable 是唯一初始 capability 真值，不提供平行的 `InitialHandleVector`。fresh Process
table 的每个未用槽 generation 从 1 开始，EntryContract 固定必需 slot/type/interface；失败 staging
回滚后目标槽 generation 不变，成功 StartCommit 才一次发布。该约束只是让 libOS 能机械形成首次
raw handle，不把 slot 数值变成全局名字或 ambient authority。
