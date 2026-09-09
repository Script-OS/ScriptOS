# 安全模型与 typed Capability 主干（原 §2.4）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.4 安全模型

- **主模型：typed Capability**：授权记录为 `Grant(subject, resource_or_interface, rights, deadline, grantor, delegation)`；权限位只是 `rights` 的局部编码，不能再用单个全局 `u32` 表示系统能力。
- **执行身份由系统绑定**：每个执行上下文至少绑定 `(ExecutionSubject, WorkspaceId, PackageInstanceId, ProcessId)`；`ExecutionSubject = User(UserId) | BootRoot(BootGenerationId, RootRoleId)`。前者只来自 admission/assembler，后者只来自已认证 BootServiceSet，二者不能转换或共用用户成员策略；跨 workspace gateway 必须从可信上下文盖章真实来源，禁止相信 payload 自报身份。
- **主体类型不可混用**：能同时接受用户或组的策略字段使用 `PrincipalRef = User(UserId) | Group(GroupId)`；M1 只激活 direct User grant。group membership 是 Identity Service 的版本化事实，不是共享密码、数字 gid 或 payload claim；普通用户进程的执行身份仍绑定 UserId，不允许“以 group 登录”。BootServiceSet root 使用不可登录的 SYSTEM control identity，不伪造 UserRecord/root 用户。
- **启动快照与检查职责**：assembler 给出已批准的身份、namespace 和初始 grants；PM 保存进程的 initial grant digest、freeze-time lifecycle attachment snapshot 与死亡事实，这些只用于审计/回收，不替代当前 HandleTable；资源/接口提供方在访问点按 exact typed grant 检查。临时授权可按 deadline、重启或显式撤销失效。
- **线性启动授权的本地约束**：StartPermit 在首次 InitialHandle staging 前可以线性 Move；首次成功 staging 后，唯一 Process-local handle 与 exact coordinator Process generation 绑定，直到 Commit/Abort 禁止再次 transfer。协调者退出和最后 observation release 必须在 lifecycle gate 内 terminal-abort 未提交 launch；通用 HandleTable/object release 不能绕开该规则。
- **用户数据授权**：应用不能因“由当前用户启动”而获得用户完整数据树；文件选择、媒体库或目录授权产生 `DataGrant`，再由 namespace 投影或 typed handle 提供访问。授权可撤销，不改变对象所有权与计费归属。
- **DataGrant撤销不止影响lookup**：已打开的目录/文件及派生文件流仍绑定原授权来源；撤销阻止新操作和派生，完成屏障等待旧访问事务及typed映射回收。已接受的effect与已读私有副本不倒放，持久撤销不被workspace rollback复活。状态由原数据provider与既有MM/lifecycle机制处理，不增加SYSTEM grant service，详见[namespace授权设计](../../../openspec/changes/poc-to-target-cutover/namespace-authority-design.md)。
- **路径不携带权限**：symlink 只保存目标文本，路径解析必须从调用者显式提交的 `NamespaceHandle`/`DirectoryHandle` 取得不可扩大的 `ResolutionRoot`，逐分量检查可见性与 grant。服务不得接收一个裸路径后改用自己的 ambient namespace 代调用者解析；窄 DataGrant 中的绝对链接仍以该 grant 的 synthetic root 为 `/`。完整契约见 `docs/architecture/system-services/filesystem-and-namespace.md` §2.13.5 / D108。
- **不可伪造不依赖“随机编号”**：本地 capability、handle、CallId 和 generation 的安全性来自内核/权威服务的 typed table、调用上下文、作用域与不复用纪律，不来自编号难猜。密码学随机性由显式授权的 SYSTEM Entropy Service 提供；无安全熵时基础本地机制继续，但任何依赖不可预测性或未另行证明 nonce 唯一性的操作 fail-closed。完整契约见 `docs/architecture/kernel/time-and-entropy.md` §2.23 / D109。
- **场景补充**：永久只读区采用 BLP（不向上读、不向下写）等模型按需引入。
- **安全职责分层**：
  - HiveBase：workspace 边界、HPA/设备所有权、资源账本、sealed-object 映射原语。
  - SoS 微内核：进程身份绑定、地址空间和 IPC 机制，不持有包或文件策略。
  - SYSTEM/普通 VU 服务：在各自接口边界实施包、命名空间、数据和设备策略。
  - SYSTEM Identity/Credential Service：分别实施账户/成员策略与秘密验证；通过 typed authentication/admission handle 把结果交给 assembler，不成为每次资源访问的在线中转。
- **SYSTEM 边界**：普通用户无 SYSTEM 登录、调试、替换、挂载或自行构造路径。SYSTEM Package Store 可以在正常运行期存在，但只能由 immutable boot generation 建立并通过受限接口服务普通 workspace。
- **设备映射正式不变量**：只有被授权的驱动/资源服务才能获得 writable MMIO、块数据面或 DMA 所有权；禁止把 MMIO 或 RAM disk/块区以 U=1 RW 映射给全部 VU 地址空间。无 IOMMU 时，不可信 workspace 禁止直接 DMA，必须经共享 SYSTEM driver、bounce buffer 或复制数据面。
- **交互输入正式不变量**：物理输入只能沿当前 `InteractiveSeat -> TerminalSession -> ForegroundBinding` 的 exact generation/epoch 路由。旧事件、旧 controller lease、旧 seat permit 和 payload 自报 workspace 均不能改变路由；一个会话的普通 stdout 也不能伪造 SYSTEM trusted overlay、剪贴板授权或文件访问。
- **审计范围**：记录一切系统可观察的安全相关行为——typed action、跨边界 IPC/RPC、CAP 变化、包提升与装配、namespace 变更、设备映射、workspace 与资源操作。保留初始调用者，workspace 日志 hash-chain append-only；SYSTEM 流用户不可改。默认不记录原始 payload 或用户文件内容。
- **双重安全机制（设计方向）**：分布式平行权限层（投票）+ 单点权限隔离（微内核强隔离、用户禁入内核）。
