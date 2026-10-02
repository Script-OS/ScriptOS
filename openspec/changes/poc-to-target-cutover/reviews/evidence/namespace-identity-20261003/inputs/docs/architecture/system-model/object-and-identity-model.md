# 进程模型与执行身份（原 §2.7）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.7 进程模型

- **职责收缩**：PM 只负责进程槽/生命周期协调、结构化死亡事实和用于回收/审计的 capability attachment snapshot；assembler 负责 workspace 环境激活、action/entrypoint 解析、启动顺序、provider binding 与死亡后的编排策略。PM snapshot 不是运行期授权来源。
- **进程与地址空间绑定（`docs/architecture/foundations/philosophy.md` §2.8 E5）**：进程拥有独立地址空间 + 程序包装记录自己的区块表（内部看连续虚拟内存）；Task C POC 两进程共享内核页表为简化，Task D 演进。
- **typed action**：任何执行/IPC/RPC/资源操作都以类型化 action 或 interface operation 表达；`/bin/<alias>` lookup 返回绑定具体 AssemblyRevision 的 `ActionHandle`，不是可读写二进制或指向调用者 `/app` 的普通 symlink。
- **Action 名称域**：普通 `/bin` 名称按 namespace 绑定的 workspace/User 区分，同域名称唯一，跨域可同名。Action 引用已选部署及入口，不能从命令字符串补写执行 User；lookup 可见性与实际启动授权分别核对。持久声明与本次 Launch 的分工见[Native Action 设计](../../../openspec/changes/poc-to-target-cutover/native-action-design.md)。
- **更新一致性**：新的 `/bin` lookup 读取当前 workspace AssemblyRevision；返回的 ActionHandle 固定目标 revision，避免 lookup/exec 竞态。已运行进程的 `/app`、`/deps` 与 CAP 快照保持其启动版本，直到退出或明确重新激活。
- **进程内信任闭包**：被加载到同一地址空间的动态库/插件共享宿主身份、CAP、safe 与故障域；需要安全隔离的组件必须作为独立 provider 进程运行。
- **启动输入输出**：assembler 在 `LaunchOperation` 中固定不可变 `StartupData` 与显式 `InitialHandleTable`；标准输入、输出、错误是 typed stream handle，不是环境字符串、公共 PID、裸 UART 或隐式继承的全局 fd。Native libOS 和 WASI adapter 可以在进程内把同一语义适配成各自熟悉的 ABI，不能改变能力边界。完整契约见 `docs/architecture/workspace/sessions-and-switching.md` §2.22。
- **workspace env 权威（D116）**：持久 env 由 SYSTEM control workspace 中统一的 Workspace Environment Service 按 `WorkspaceGeneration` 托管；workspace base、session branch 和 process snapshot 是同一服务的三层 revision。assembler 只消费 exact `EnvViewHandle` 并把服务签发的不可变 EnvBlock 映射进 Startup Arena，不能自行拼装或相信调用者 payload。env 只承载普通配置；权限/资源经 `InitialHandleTable`，身份经内核 sealed execution context，密钥经专用 capability。完整契约见 `docs/architecture/system-services/workspace-environment.md` §2.22.1。
- **执行层次（D100）**：Process 持有地址空间、身份、CAP 和 D90 生命周期，Thread 是内核唯一可调度实体并携带 ISA/execution-class tag；语言 runtime 的 task/future/fiber 留在用户态，不建立第三套内核调度身份。完整状态、等待和退出语义见 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.21。
- **用户身份来源（D117–D120）**：稳定 UserId、凭据验证、workspace membership 与最终 ExecutionContext 是四个不同阶段。Credential Service 签发 typed AuthenticatedSessionHandle，Identity Service 据此签发 exact WorkspaceAdmissionHandle，assembler 派生 scoped LaunchAuthority，StartCommit 才把 UserId 固定进 Process；用户名、env、PM、父进程或 workspace 路径都不能补写身份。完整契约见 `docs/architecture/system-services/identity-and-credentials.md` §2.25。
- **执行身份必须保留 workspace 代际（D109）**：`ExecutionContext`、`BoundExecutionContext`、
  `StartFact`、`SealedCaller` 与 IPC `ReceivedCallerIdentity` 使用同一 exact `WorkspaceGeneration`，
  不能在 StartPrepare 后只剩 WorkspaceId。计费、聚合显示或持久归属只需要稳定 workspace 时才显式投影
  WorkspaceId；授权、domain separation、endpoint调用与审计必须保留generation。Native ABI v5还把
  received Endpoint ObjectRef/Epoch写入每份Receive envelope，服务不能从启动槽或payload猜测。
- libos：进程内服务代理。Linux compatibility 仅是 D92 长期路线，若触发也必须由 sandbox 内 Service adapter/personality/libOS 提供，不能进入微内核核心；当前不把 Linux ELF 标记为可执行入口。
