# Workspace 核心抽象（原 §2.2）

> **M1分支协调（D139）**：本地assembler复用持久控制元数据保存有界branch/snapshot目录；fork创建后不自动激活。停止writer并收尾后取同cut的assembly/data/safe/env版本，先保留引用再发布；rollback/选择先持久提交目标tuple，各owner完成后才重开admission。决定前失败不改变选择，决定后重启继续完成或停在诊断态，不开放混合版本。详见[M1分支合同](../lifecycle/m1-runtime-composition.md#8-fork分支选择与rollback)。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.2 核心抽象：Workspace

- **统一抽象**：所有 workspace 是同一抽象，**隔离级别是属性**（虚拟机级 / 轻量沙盒级），HiveBase 按属性选择实现路径。
- **环境是装配出来的**：包管理器提出期望，Package Store校验并提升不可变对象，assembler独占`AssemblyRevision`生成、reconciliation、环境激活与装配/launch权。D135确认就绪蓝图末项启动可替换加载器，由它依据系统存储配置编排上层服务；调用/配置持久合同按D139收敛，不产生第二个装配writer。用户和应用不能直接挂载或伪造`/bin`、`/app`、`/deps`。
- **装配图是确定绑定**：装配图至少包含 Actions、PackageInstances、ContentBindings、ServiceBindings、StateBindings 与初始 CapabilityPolicy；它是 lore 不可变对象，增量 reconciliation 只替换受影响子图。
- **标识空间分离**：包内容依赖用 consumer-local alias 绑定 exact export；进程外服务依赖用稳定 `InterfaceId`；接口操作用 `OperationId`；命令别名是 assembler action entrypoint。禁止把包依赖键、IPC 服务名、操作名和命令名压成同一平面键空间。
- **多版本是基本能力**：同一 workspace 可同时装配 `A@1.1` 与 `A@1.2`；具体 consumer 的内容 alias 或 `InterfaceId` provider binding 决定其版本，不能依赖 workspace 全局单 provider 假设。
- **快照/热更新语义**：workspace 快照原子包含（AssemblyRevision，data revision，safe state revisions），排除 temp；恢复 = 检出 + 干净重激活，进程从干净状态重启；用户态热更新通过新装配版本完成，不迁移任意进程内存状态。
- **两级混合隔离**：默认虚拟机级（强隔离、验证 H 扩展），轻量沙盒级用于 trusted/内部场景。持久装配按 workspace 显式保存唯一隔离选择，User/包/库不能各自覆盖；选择不代替当前 HiveBase 容器及 trusted admission 认证。模式转换须经过受授权的执行容器重建和旧运行态回收，不能原地重解释已有映射。Native 输入与跨 workspace gateway 边界见[部署域设计](../../../openspec/changes/poc-to-target-cutover/native-realm-design.md)。
- **生命周期（D137）**：M1的持久分支操作称为`fork`，从父本一致状态生成独立可写、可恢复分支，默认assembly/data/safe/env base与父本所选版本一致，用于修改前保留父本；双方后续写入互不影响，不自动跟进或merge。它不创建新WorkspaceId/UserId，也不是进程fork。`clone`留给未来其他语义，本次不定义其创建用户或workspace行为。parent只表达lineage，不授予权限。destroy先释放运行态并进入可恢复tombstone，purge才删除持久对象与引用。
- **持久投影的共享（D133/D137）**：snapshot/fork沿用存储CoW，共享不可变软件对象与未改data/safe子树，各可写分支独立发布后续revision；不能因小范围修改完整复制环境。env base与其它参与项取同一一致持久版本。M1先停止会修改投影的用户应用并收尾写入，再制作快照或分支；rollback后干净启动并重新登录。不复制进程内存、tmp、live handles或session env overlay，不要求运行中无感快照。
- **M1空间边界（D137）**：物理空间回收不作为验收硬门；逻辑删除不代表物理空间立即归还，父本/快照/分支的有效引用须保留。满盘明确拒绝新写入，空间显示按实际分配事实；raw cleaner和完整历史清理后置。具体分支选择及恢复协议见[D137](../../decisions/D137-workspace-persistent-fork.md)与对应OpenSpec。
- **成员关系不随 workspace revision 回滚**：UserId、凭据、workspace membership由SYSTEM Identity/Credential control plane持有，不进入assembly/data/safe/env snapshot/fork。fork沿用当前上下文的有效授权检查，不复制或新建成员关系；parent/lineage不产生admission或管理权。未来若创建新workspace，仍使用Identity permit + HiveBase Draft + membership/assembly prepared receipts，并只在HiveBase `WorkspaceCreatedFact`提交点变得可见，完整事务见`docs/architecture/system-services/identity-and-credentials.md` §2.25.5–6；这不预定未来clone语义。
- **切换语义**：workspace 切换由 HiveBase 的 `WorkspaceFocusOperation` 单点提交，同一个 `FocusEpoch` 同时约束调度前后台事实与交互 seat 绑定；终端输入在提交窗口 fail-closed，旧 epoch 的输入绝不重标为新 workspace。提交后再对旧 workspace 的非 daemon 进程执行有界 freeze，daemon/服务继续在后台配额中运行。终端 detach、workspace background 与 freeze 是三个正交状态，详细契约见 `docs/architecture/workspace/sessions-and-switching.md` §2.22；超时必须是结构化结果，不允许无限等待或把“切换”简化成裸 UART 接收方替换。
- **权限不是目录层级**：`USER`、`WORKSPACE`、`PACKAGE` 是执行主体、对象和资源请求上的正交安全标签；未授权对象在 lookup/枚举阶段即不可见。SYSTEM 是不可由普通用户进入或构造的控制身份，但系统运行期可以存在经 immutable generation 引导的 SYSTEM 服务。
