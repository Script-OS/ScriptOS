# 包对象、Package Store 与不可变代际（原 §2.12）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.12 包对象、Package Store 与不可变代际

### 2.12.1 包不是封闭的应用类型

`PackageId` 表示逻辑包身份，`PackageRevision` 表示经内容 hash 固定的不可变版本；`PackageInstanceId` 由 PackageRevision、DependencyBindings 和 realm policy 确定。它不是机器全局 principal，只有和 exact `ExecutionSubject + WorkspaceId` 放在一起才有身份含义。普通 assembler 在自己的 workspace/subject 域中分配，BootServiceSet 则由 boot transaction 在 exact `(BootGenerationId, RootRoleId, SYSTEM WorkspaceId)` 域中按 canonical root 顺序本地铸造。两个域出现相同数值不表示同一个包实例，也不能只拿一个裸 `PackageInstanceId` 做授权、配额或审计关联。

Boot root 的 closed-world dependency/realm 事实由它的 `root_input_digest` 固定：其中已经包含 exact package revision、StartAfter、image/context/initial-handle plan。运行期 ID 只是在这些事实全部通过后分配的本地名字，不从磁盘整数产生，也不截断 digest。普通 workspace 仍使用 committed AssemblyRevision 中的 PackageRevision、DependencyBindings 与 realm policy；boot 的局部铸造不能变成绕过 assembler 的通用包注册入口。

包不使用“命令/图形应用/服务/资源包”互斥枚举，而由下列可组合内容特征描述：

| 特征 | 含义 |
|---|---|
| Entrypoint | 可由 action、服务启动或显式调用的入口 |
| ExecutableObject | ELF、WASM、脚本或其他 loader 支持的执行对象 |
| RuntimeCode | 动态库、模块、进程内插件 |
| Resource | UI、字体、模型、模板、本地化等不可变数据 |
| Metadata | 图标、许可证和展示信息；不是授权权威 |
| Export | 允许 consumer 从 `/deps` 看到的内容子集 |
| ProvidedInterface | 通过 InterfaceId 暴露的进程外服务 |

独立系统命令只是“有 Entrypoint/ExecutableObject、没有自带资源树”的包形态；完整应用可以同时拥有入口、代码、资源、exports 和 provided interfaces。包形态不隐含信任等级或 SYSTEM 权限。manifest 可以保留任意生态内部布局，但必须为对象声明 hash、内容分类、loader/ABI、execute 权和 export contract；系统不得靠文件扩展名或固定路径猜测对象语义。

### 2.12.2 下载、提升、装配与多版本

包安装使用以下边界：

1. 普通 workspace 包管理器按该 workspace 的代理、网络和用户交互下载到 workspace staging；进度和临时空间计入该 workspace。
2. 包管理器把候选对象句柄、来源和期望 hash 交给 SYSTEM Package Store。
3. Package Store 独立读取、校验 hash/signature、解析内容分类并提升为 persistent raw store 中的不可变 PackageRevision；失败对象不能进入可执行池。
4. Package Store 返回 ready reference；assembler 与 workspace 持有者按策略生成新的 AssemblyRevision。
5. 新装配版本原子激活；成功后 staging 可回收。已有进程和 rollback references 继续固定旧对象。

依赖的选择在装配版本生成时完成，运行期只映射已锁定结果；禁止在首次打开 `/deps` 文件或首次调用接口时静默重新做版本求解。optional dependency 的变化也必须生成新 AssemblyRevision。同一 workspace 内多个版本可以并存，各 consumer 的 exact binding 决定使用哪个版本。

### 2.12.3 Package Store 的信任边界

Package Store 是 dedicated SYSTEM control workspace 中的高信任 VU 服务。普通用户和普通 workspace 不能登录、替换、调试、挂载、遍历或观察其全局池；只通过受限的 stage/promote/reference/inspect-summary 协议交互。它不进入微内核，也不进入 HiveBase-H：

- HiveBase-H 只提供存储账本、配额、物理帧、sealed object handle 和 RO/RX 映射机制；
- SoS 微内核不理解包格式、版本或签名策略；
- Package Store 负责全局 pool/index/refs/GC 和 cache；
- assembler 负责某个 workspace 选择什么以及如何装配。

固定地址、固定大小、QEMU loader 预装的 package cache 只允许作为 POC 过渡。目标 cache 是动态 sealed cache：Package Store 获得已分配帧并写入，校验后 seal/revoke write，得到 `SealedObjectHandle`；assembler 只能请求把该 handle 以 RO/RX 映射给获授权 PackageInstance。cache 可驱逐，persistent raw store 始终是权威来源。

### 2.12.4 不可变系统代际

不可变更新分为两层：

- **machine generation**：firmware、HiveBase-H/M 和最小机器 bootstrap；只在 boot/single-user/recovery 中切换；
- **workspace boot generation**：SoS kernel、BootServiceSet、PM、最小 block/store client、bootstrap assembler，以及 SYSTEM control workspace 中的 bootstrap Package Store，签名且不可变；更新产生新 generation，经重启切换，旧 generation 保留用于 rollback。

运行期只允许用户态 package/assembly 重装配，不替换正在运行的 SoS kernel。bootstrap Package Store 可以在验证 persistent store 后把服务移交给受信任的较新 runtime Package Store，但移交双方、对象版本和恢复入口都属于 boot generation 契约。persistent store 不可用或校验失败时，系统进入显式 recovery workspace，不能静默退回 RAM store 并伪装成正常启动。
