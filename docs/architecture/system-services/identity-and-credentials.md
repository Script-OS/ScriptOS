# 身份、凭据与跨 workspace 主体（新增 §2.25）

> **M1运行组成（D139）**：默认login-control由SYSTEM Terminal中的独立逻辑模块承载，它发布InteractiveGateReady，消费两侧Audit checkpoint、Credential/Identity和normal支持服务事实；不持有verifier或替代admission。normal为预配置无用户容器，首次enrollment才提交真实UserCreatedFact/membership。启动配置管理与MachinePowerControl等机器管理权由machine policy分别显式授权真实初始owner，不能从normal membership自动派生；每次调用仍验证当前会话/epoch。详见[M1配置及登录合同](../lifecycle/m1-runtime-composition.md)。

> 状态：**权威系统手册正文**。本章固定 ScriptOS 本机身份域、凭据验证、
> workspace 成员关系、创建 workspace 时的身份事务，以及 user/group 与内核执行
> 身份之间的边界。决策摘要见 D117–D120。

## 2.25 身份、凭据与跨 workspace 主体

ScriptOS 需要的不是把 `/etc/passwd`、`/etc/shadow` 搬到另一个目录，而是把它们
原本混在文件里的四类事实拆开：谁是用户、如何证明“当前操作者是这个用户”、该
用户能进入哪些 workspace，以及进程最终以什么身份运行。四类事实分别由唯一权威
持有，不能靠用户名、环境变量、文件内容或调用 payload 相互冒充。

### 2.25.1 总不变量与唯一权威

| 组件 | 唯一权威 | 明确不持有 |
|---|---|---|
| SYSTEM Identity Service | 稳定 `UserId`、用户记录、账户状态、workspace 成员关系；后续的 `GroupId` 与组成员关系 | 密码 verifier、workspace 资源账本、进程槽、包选择 |
| SYSTEM Credential Service | 凭据 verifier、凭据代际、验证尝试与限速、认证会话 | 用户名语义、workspace 创建/成员策略、进程启动、用户数据 |
| HiveBase | `WorkspaceId/WorkspaceGeneration`、资源账本、workspace draft/commit/tombstone 生命周期 | 用户/组语义、密码、谁应成为 workspace owner |
| workspace assembler | 已批准用户进入 workspace 后的 AssemblyRevision、namespace、LaunchAuthority 与启动编排 | 登录验证、用户数据库、workspace 资源创建 |
| SoS 微内核 | 把 assembler/BootServiceSet 已密封的 exact `ExecutionContext` 绑定到进程，并在 IPC 中盖章当前调用者 | 查询密码、按用户名授权、解释成员关系 |
| VFS/数据服务 | 按稳定主体和 typed grant 检查对象访问；把名字投影为可读目录 | 通过路径名反推出身份，或自行授予 workspace 成员资格 |

因此：

- 身份服务和凭据服务是 SYSTEM control workspace 中用户不可登录、替换、调试、
  挂载或遍历的高信任 VU 服务，不进入微内核，也不放进普通用户 workspace；
- BootServiceSet 密封的 SYSTEM control identity 不是 UserRecord：它没有 login name、
  credential、group membership 或 `/data` home，不能经 Identity Service 登录。不得为了
  让 root service 填满一个字段而创建可认证的“root 用户”；
- `UserId` 是本机身份域内稳定、带代际且永不复用的主体身份。用户名和显示名只用于
  查找与展示；改名不能改变对象 owner、已签发 handle、审计主体或计费归属；
- workspace A 不是 workspace B 的父权限域。A 中的用户可以发起创建 B，只因为调用
  链证明了该 `UserId` 持有相应创建权，而不是因为 A 对 B 具有继承权；
- HiveBase 不解析用户、组或凭据；Identity Service 不分配 HPA、磁盘 extent 或
  WorkspaceId；Credential Service 不直接创建用户、workspace 或进程；
- 内核稳态不为每次 syscall/IPC 回调 Identity Service。进程的 UserId 在 StartCommit
  时一次绑定；新的登录、workspace admission 和敏感控制操作才重新验证当前 epoch。

本章当前只定义**本机身份域**。跨设备账户合并、网络身份联邦、远程认证和密钥恢复
不由“UserId 跨 workspace 稳定”自动推出，必须另行定义信任根、冲突和撤销语义。

### 2.25.2 用户记录与名字投影

Identity Service 的最小权威记录为：

```text
UserRecord
  UserId                  stable, generational, never reused
  LoginName               current machine-local login alias
  DisplayName?            non-authoritative presentation text
  State                   Draft | Active | Disabled | Tombstoned
  IdentityRevision
  CreatedByFact           trusted CallContext/bootstrap provenance + OperationId
```

状态只能沿受控操作变化：

```text
Draft -> Active -> Disabled -> Active
                    |
                    +-> Tombstoned
Active ----------------> Tombstoned
```

`Tombstoned` 不是“删除后空出编号”。旧对象、日志、snapshot 和 safe/data revision
仍可能引用该 UserId，因此槽和代际不能回绕复用；是否以及何时清除用户数据，是对象
owner/retention 的独立操作。禁用或 tombstone 也不得把已有数据静默改归管理员。

`LoginName` 在当前本机身份域内唯一，用于登录查找；workspace 可以为显示和 namespace
选择别名，但 `/data/<username>` 最终仍解析到 exact UserId。别名冲突必须显式拒绝或
使用 UI 可见的消歧名称，不能让“当前叫同一个名字”成为旧目录或旧授权的继承条件。
`HOME=/data/<username>` 仍只是兼容提示；provider 必须使用 ExecutionContext、
NamespaceHandle 或 DataGrant 鉴权。

管理接口可以按授权读取用户 id、名字、状态和非敏感 revision，但不能因此获得用户
data/safe，也不能读取 Credential Service 的 verifier。列出用户与列出凭据是两个
不同权限域。

C4的[UserRecord v1](../../interfaces/storage-formats/identity-user-record-v1.0.md)已固定原非零u64
UserId、不可变创建来源与精确递增修订，shared提供严格codec和相邻状态检查。创建来源内联
原Receive投影与operation token，不反向引用UserCreatedFact形成哈希环；正式Identity只读
恢复已核完整创建head/journal、名字唯一性和never-reuse历史，并在受限C4空库guest中发布Ready。
格式检查与该出口均不证明真实首用户创建、后续账户修改、当前membership授权或可登录。

### 2.25.3 凭据不是文件，也不是用户记录字段

M1 的认证方式是本地密码 verifier；接口和存储模型必须允许以后增加硬件凭据或恢复
凭据，但不为尚不存在的类型预建通用插件框架。最小记录为：

```text
CredentialRecord
  CredentialId
  UserId
  Type                    PasswordVerifier (M1)
  CredentialGeneration
  VerifierFormatRevision
  VerifierParameters
  Salt
  Verifier
  State                   Prepared | Active | Locked | Revoked
  FailureWindow
  ChangedSequence
```

密码明文永不持久化。密码 verifier 使用经安全规格批准、版本化且 memory-hard 的 KDF，
验证采用适合该格式的 constant-time 比较；具体算法版本、最低参数、密码长度上限、失败
窗口和退避值必须在 IDENTITY-1 开始实现前写进独立接口/安全规格，不能散落为服务内
默认常量。参数升级通过新 CredentialGeneration 完成，不原地伪装旧 verifier 已满足
新策略。

临时§145的[security profile v1](../../interfaces/service-protocols/credential-security-v1.0.md)
已固定Argon2id/输入/退避与会话定量参数；[CredentialRecord v1](../../interfaces/storage-formats/credential-record-v1.0.md)
实现完整记录、同版本不可变字段和Identity创建关联检查。它不执行KDF或签发会话。当前
Credential正式Entry已通过双分类MM窗口、专用联合门和raw domain 3只读恢复完成受限C4接线；
原C4 guest只验空库启动/重启与故障回收，host非空历史不代签真实非空secret路径。持久全局
尝试门、KDF、轮换/会话和完整秘密内存生命周期仍须在C5验收。

Credential Service 只公开 verify、enroll、rotate、revoke、受限状态查询和恢复所需
接口：

- 没有“读取 shadow 文件”“导出所有 hash”或按路径打开 verifier 的接口；
- Identity Service 只能询问一个 exact 凭据/会话是否仍有效，不能取得 verifier；
- 管理 UI 只能得到 `Enrolled/Locked/NeedsRotation` 等脱敏状态；
- 日志不得写入口令、verifier、salt、秘密 buffer 内容或能区分“用户不存在”和“密码
  错误”的远程可观察细节；内部审计仍记录有界的尝试类别、UserId（已解析时）、seat、
  调用主体、结果和限速决定；
- 失败计数和限速以 BootMonotonic/ClockEpoch 为准。wall clock 回拨、workspace freeze
  或重启不能免费清空一个仍在当前 machine generation 内的攻击窗口；
- 服务对未知用户和错误密码提供等价的外部失败形态与相近成本，防止直接枚举账户。

验证输入使用 `SecretBufferHandle` 或同等 typed sensitive buffer，而不是普通 env、argv、
终端历史、可 dump 的共享字符串或日志 payload。该 buffer 至少带
`Sensitive + NoDump + NoClone + ScrubOnRelease` 属性；只允许 Credential Service
接收跨服务Move；KDF只在Credential本地借用受保护映射，不能把跨服务交接降为Borrow。超长输入在进入KDF前有界拒绝，释放、失败和abort都必须清零。
终端的 trusted input mode 只负责安全采集，不因此取得 verifier 或用户管理权。

凭据对象保存在 persistent raw store 的 SYSTEM-reserved、只由 Credential Service
持有的 sealed 区域中：

- 不进入 VFS、Package Store、`/safe`、workspace data、普通备份枚举或 package GC；
- 不随 workspace snapshot、rollback、fork 或同步回退/复制；
- RAM cache 和 rate-limit 加速状态可以重建，CredentialRecord/journal 才是持久权威；
- 当前架构只保证运行时不可由普通 workspace 读取。没有设备根密钥与 anti-rollback
  设计前，不宣称 raw disk 被离线窃取时已经具备 at-rest confidentiality。

### 2.25.4 认证会话是 typed handle，不是字符串 token

认证成功后，Credential Service 签发 authority-local、generational、不可伪造的
`AuthenticatedSessionHandle`：

```text
AuthenticatedSession
  UserId
  CredentialGeneration
  AuthenticationEpoch
  MachineEpoch
  SeatOrSessionBinding?
  IssuedAt / AbsoluteDeadline
  AssuranceClass
  SensitiveOperationCeiling
```

这不是可以复制到 env、配置文件、clipboard 或网络的 bearer string。它通过已有 typed
handle transfer 规则 Borrow/Move/收窄 Delegate；目标服务同时检查 Credential Service
endpoint generation、deadline、credential/authentication epoch 和调用链 provenance。
需要重新输入凭据的高风险操作不能只看“当前 shell 的 UserId 相同”，而应要求满足更高
assurance/新鲜度的认证会话。

登录名解析是 Identity Service 的语义，但普通登录 client 不先取得一个可枚举的 UserId。
Credential Service 通过 BootServiceSet 固定的窄 Identity resolver binding 在服务间解析
候选用户；未命中时执行受策略约束的等价验证成本，最终只向 client 返回统一失败。
已认证的用户管理接口可以按其 UserInspect grant 枚举明确允许展示的账户，这与匿名登录
接口是不同 operation/rights。认证流程为：

```text
trusted login client
  -> Credential Service: VerifyLogin(LoginName, SecretBufferHandle, context)
       -> Identity Service: ResolveForAuthentication (trusted narrow binding)
       -> verify matched or dummy candidate under the same public failure policy
  -> AuthenticatedSessionHandle(UserId, epochs, deadline)
  -> Identity Service: EvaluateWorkspaceAdmission(session, WorkspaceGeneration)
  -> WorkspaceAdmissionHandle
  -> assembler: derive scoped LaunchAuthority
  -> StartCommit: bind exact UserId into ExecutionContext
```

`WorkspaceAdmissionHandle` 至少绑定 UserId、WorkspaceGeneration、成员关系 revision/epoch、
允许的 admission/管理 rights、absolute deadline 和 Identity Service generation。它只证明
“该用户可在该 workspace 做哪些进入/控制操作”，不自动携带 data tree、设备、package
或关机权限。assembler 只能从 exact admission handle 和 committed AssemblyRevision 派生
更窄的 LaunchAuthority；PM、shell 和调用 payload 均不能补写 UserId。

Credential Service/Identity Service 故障后，已经 StartCommit 的进程仍保持原 sealed
ExecutionContext，已有资源 handle 按各自 epoch 继续或失效；新的认证、admission、成员
变更和需要重新验证会话的新控制操作 fail closed。服务恢复后不得用名字猜测旧 session；
旧 endpoint generation 的会话默认失效并重新认证。

### 2.25.5 workspace 成员关系独立于 workspace snapshot

Identity Service 持有成员关系，而不是在 workspace 文件树里放一个可由 owner 编辑的
`members` 文件：

```text
WorkspaceMembershipRevision
  WorkspaceId
  Subject                 PrincipalRef
  Rights                  Enter | Inspect | ManageMembers | ManageWorkspace | ...
  MembershipEpoch
  State                   Prepared | Active | Suspended | Revoked
  GrantedByFact           trusted authority provenance
  OperationId
```

M1 只激活 `Subject = User(UserId)` 和一个本地 owner 用户，但 wire/schema 必须使用 typed
`PrincipalRef`，避免以后把 GroupId 塞进 UserId 或复制第二套授权表。成员关系的具体 rights
应按接口拆分，不把上面示例枚举固化成一个无限增长的全局 bitset。

C4的[Membership v1](../../interfaces/storage-formats/identity-membership-v1.0.md)已固定144-byte
记录，复用原typed PrincipalRef与Receive origin，显式绑定exact WorkspaceGeneration。
admission、成员管理和workspace管理分别编码；初始记录保持Prepared，由创建日志的同一
Created Head提交点生效。shared已检查原raw引用、direct User、epoch 1及创建来源/token，
独立permit/目标/权限核验与普通成员变更仍由服务接线完成，不能从codec推导admission。

成员关系属于 SYSTEM 身份控制面，具有以下语义：

- workspace snapshot/rollback 只恢复 assembly/data/safe/env 等 workspace revision，
  不回滚密码、账户状态、成员关系或认证 epoch；
- D137的fork不创建workspace或UserId，沿用当前上下文的有效授权检查，不复制或回滚成员事实。
  未来clone语义另定；若创建新workspace，仍须走下文D119创建事务，额外成员逐项授权；
- parent/lineage 只用于历史与 UI，不产生继承成员、继承权限或父 workspace 管理子
  workspace 的 ambient right；
- suspend/revoke 关闭新的 admission 和新的身份派生；已经运行的进程不被内核原地改写
  UserId。若策略要求立即清退，由 Identity Service 发布可信 revocation fact，assembler
  对 exact WorkspaceGeneration/ProcessHandle 集执行有界 stop；失败保持可审计状态，不能
  假装撤销已完成；
- account Disabled 阻止新的认证/admission。数据 owner 仍是旧 UserId；对已运行进程是
  否立即停止遵循同一显式 revocation policy，不由 Credential Service直接杀进程。

### 2.25.6 用户创建 workspace 的原子事务

“用户 A 在 workspace A 中创建 workspace B”是跨 Identity Service、HiveBase 和
assembler 的事务。系统不增加一个新的 workspace supervisor；OperationId、prepared
receipt 和 HiveBase 的唯一 commit point 足以闭合。

```text
CreateRequested
  -> Authorized
  -> WorkspaceDraftCreated
  -> MembershipPrepared
  -> AssemblyPrepared
  -> WorkspaceCommitted
  -> Finalized

pre-commit failure -> Aborted
```

成功路径固定为：

1. 管理工具提交当前 CallerContext、`AuthenticatedSessionHandle`、base template/
   assembly request、资源要求和唯一 OperationId。workspace A 的名字或 id 不是授权；
2. Identity Service 验证认证 epoch、调用者在当前上下文中的创建权与目标政策，签发一次性
   `WorkspaceCreatePermit`。permit 绑定 UserId、OperationId、资源上限、允许的初始成员
   摘要、template/assembly digest、deadline 和 machine epoch；
3. HiveBase 消费 permit 建立不可见 Draft，分配永不复用的 WorkspaceId/generation 和
   tentative 资源账本；重复 OperationId 返回同一个 Draft/最终结果；
4. Identity Service 写入绑定 exact Draft/WorkspaceGeneration 的 Prepared owner membership，
   返回 `MembershipPreparedReceipt`；assembler 构造不可见的初始 AssemblyRevision/
   NamespaceRevision，返回 `AssemblyPreparedReceipt`；
5. HiveBase 重查 permit、deadline、shutdown gate、资源、两个 exact receipts 后，以 CAS
   发布 `WorkspaceCreatedFact`。**这是 workspace 可见性的唯一提交点**；
6. Prepared membership 的有效性定义为“记录存在且能观察到 exact
   WorkspaceCreatedFact”，因此 commit 一发生，owner admission 在逻辑上同时成立；后续
   Active/finalized 标记、临时引用释放和 UI 通知只是可幂等重放的收尾，不建立第二个
   可见提交点。

commit 前失败时，Draft 不可见，prepared membership/assembly 由同一 OperationId 幂等
回收。commit 后 reply 丢失或任一服务崩溃时，重试返回同一个 WorkspaceCreatedFact，
不能创建 B2；恢复者只补 finalization，不能撤销用户已经观察到的 B。任一 receipt 指向
不同 generation、不同 digest、过期 session/permit 或被撤销的初始成员时，HiveBase 必须
拒绝 commit。HiveBase 只机械验证 typed receipt，不解释“owner”含义。

destroy/tombstone workspace 不自动删除 UserRecord，也不回收 UserId/GroupId。purge
workspace 资源前仍需让 Identity Service 撤销/封存关联 membership revision；反过来，
删除一个用户也不能绕过 workspace lifecycle 直接释放 workspace 资源。

### 2.25.7 首个用户与安全熵

C4 exact 十一根只恢复 Identity/Credential 控制面并完成无用户准备；即使 store-empty，也不在
缺少 trusted local seat 的 headless generation 中建立首用户或签发用户 admission。首用户与
首次普通用户执行在 C5 的可信终端路径完成（D125/D128，2026-09-07 用户裁决）。

D135/D139下Identity/Credential是SYSTEM默认上层蓝图的普通服务，不再属于Foundation或固定seed；必须从SYSTEM-reserved store恢复并达到各自Ready后才开放normal workspace admission。它们可以与 Package
Store 并行恢复，但 Identity 依赖 persistent store ready，凭据 enrollment/rotation 还
依赖 Entropy Service `CryptoReady`。验证已有密码不要求生成新 salt，但不能在无熵时
新建/轮换 verifier 或签发依赖不可预测 secret 的外部凭据。

默认上层图消费已Ready raw，依赖方向是 `store ready -> Identity resolver ready -> Credential
verify ready`；Entropy Service 可以更早以 Unseeded 启动，CryptoReady 只是 enrollment/
rotation gate。Identity 恢复 UserRecord/membership 不回调 Credential，Credential 恢复
verifier 不修改 Identity，因而启动阶段没有双向等待。assembler、Terminal Provider 可以
先启动自己的无用户闭包，但在 Identity+Credential ready 前 normal admission/login 一律
关闭，不能退回固定 UserId。

临时§148的[Identity recovery interface v1](../../interfaces/service-protocols/identity-recovery-v1.0.md)
已实现只读恢复查询核心和原记录响应，Credential原双domain恢复corpus通过该响应消费
实际Identity Head历史；正式Endpoint、MM bulk与Entry/Ready已接入受限C4十一根路径，
原guest只验空库控制面及重启/故障回收。查询计数、host非空历史和C4 Ready均不能代替
真实首用户创建、认证、bootstrap permit或admission。

首个用户不能靠硬编码 `uid=0/password`、空密码、镜像中的通用 hash 或普通 workspace
自注册产生。boot generation 向 trusted local enrollment path 交付一次性
`IdentityBootstrapPermit`，仅当下列条件同时成立时可用：

- Identity store 经恢复确认没有 UserRecord/UserCreatedFact，Credential store 没有 Active
  credential；崩溃重试时只允许复用同一 bootstrap OperationId 的 Prepared credential，
  其他 prepared/active 记录都使空库条件失败；
- 当前没有 `UserCreatedFact`，且 bootstrap permit 尚未消费；
- 请求来自机器/装配策略密封且经当前Terminal交互门核验的trusted local seat，而不是网络或普通
  workspace；
- permit 绑定 BootGeneration 允许的 exact 初始 normal WorkspaceGeneration 与 owner
  membership digest；M1 由此建立单 workspace direct User membership，不使用固定 UserId
  或可编辑 members 文件。若 generation 不声明初始 workspace，则只创建用户，不得自行
  猜一个 workspace；
- Entropy Service 已达到 CryptoReady；M1/QEMU 的初始 approved source 是由授权
  virtio-rng driver 经 D109 source-health policy 交给 Entropy Service 的字节流；
- 新 verifier 先由 Credential Service Prepared；Identity Service 在同一 store-empty CAS
  中提交首个 UserCreatedFact、UserRecord 和 exact 初始 membership，并原子消费 permit；
  Credential Service 以该 fact 激活 verifier。

在 Identity commit 前崩溃，不存在可登录的半用户；commit 后 ACK 丢失，恢复按
UserCreatedFact 完成 verifier activation，不能再次开放 bootstrap。以后创建用户复用
“credential prepared -> identity commit fact -> credential active”的事务，但必须由持有
明确 UserManage grant 的已认证主体发起，不再使用 bootstrap permit。

C4的[创建日志 v1](../../interfaces/storage-formats/identity-creation-journal-v1.0.md)固定原Identity
Head：Prepare先持久预留ID，Created的Head CAS同时纳入UserRecord、可选初始membership与
脱敏credential版本，Aborted保留并烧掉预留ID。孤立raw Created对象不算UserCreatedFact；
codec、相邻链接及原raw CAS中断corpus已实现，完整历史/权限/凭据/membership恢复仍须接线。

若系统丢失或损坏身份 store，只能进入显式 recovery，不能静默创建新的首用户覆盖旧
UserId。账户恢复、凭据重置和离线恢复介质的信任模型仍需单独设计。

M1 把 QEMU host 与其 virtio-rng device 放在平台信任边界内；source-health policy 只能
发现卡死、常量、明显重复和设备协议异常，不能在恶意宿主控制全部输入时凭空证明熵。
真机或不信任 VMM 场景必须另行指定硬件信任源与混合策略，不能沿用“QEMU 测试通过”
作为证明。

### 2.25.8 group 的目标模型与分阶段边界

Linux 风格 user/group 的有用部分保留，但 group 是 Identity Service 的一等主体，不是
密码共享账户，也不是内核调度组。所有可接受用户或组的策略字段使用：

```text
PrincipalRef = User(UserId) | Group(GroupId)

GroupRecord
  GroupId                  stable, generational, never reused
  Name                     display/lookup only
  Scope                    Machine | Workspace(WorkspaceId)
  State                    Active | Disabled | Tombstoned
  GroupRevision

GroupMembershipRevision
  GroupId
  UserId
  MembershipEpoch
  State                    Active | Suspended | Revoked
  GrantedByFact            trusted authority provenance
  OperationId
```

目标语义为：

- group 可以成为 typed Grant、DataGrant、workspace membership 和 VFS owner/policy 的
  subject；Identity Service 在 admission/grant 签发阶段解析 group，把派生 grant 绑定到
  exact GroupMembershipRevision/epoch 与 revocation stamp。资源 provider 不相信 payload
  GroupId，也不为每次 I/O 在线展开 group；最终有效授权仍取 exact derived grant、当前
  revocation、resource policy、deadline 与 CallContext 的交集。成员撤销推进 epoch 并
  撤销依赖旧 membership 的派生 grants，不能让已移除成员继续靠旧 group handle访问；
- Credential Service 只认证 UserId。没有 group password、以 group 身份登录或把共享
  密码当组成员关系的路径；
- 第一阶段只支持扁平 `User -> Group`，禁止 group 嵌套，因而没有循环、跨 scope 展开
  或递归撤销问题。确有嵌套需求时必须另立 ADR 并给出有界展开与 cycle policy；
- 不定义一个跨所有 workspace 的“primary group”。新文件/目录的默认 group 由当前
  workspace admission/create policy 中的 `DefaultCreateGroup` 明确给出，且调用者必须
  是该 group 的有效成员；没有默认值时只记录 UserId owner；
- POSIX `uid_t/gid_t` 只是 Linux/personality adapter 在其 sandbox/namespace 内维护的
  映射，不能成为 ScriptOS 核心身份或持久 owner；
- group membership与用户membership一样不进入workspace snapshot/fork/rollback；fork不新建
  membership。未来若创建新workspace，group admission仍须创建请求显式包含并获授权，
  不因内容分支或父本关系自动复制；clone名称的具体行为另定。

M1 只实现单用户的真实 Identity/Credential/认证/admission 闭环和直接 User grant。完整
group CRUD、group-derived grant、VFS group owner/default create group 与 POSIX uid/gid
adapter按路线图分阶段实现。M1 的 schema 使用 PrincipalRef 是为避免未来破坏性重写，
不是允许提前暴露空壳 group API 或宣称 group policy 已生效。

### 2.25.9 故障、撤销与对抗性矩阵

| 情况 | 必须发生的结果 |
|---|---|
| payload 自报另一个 UserId/username | Identity/assembler/provider只相信 CallContext 与 typed session/admission handle；拒绝或忽略 payload 身份 |
| 复制 AuthenticatedSession 为字符串 | 没有可导出的 bearer token；只有 generational typed handle 能被受控转移 |
| workspace rollback 到“密码修改前” | 凭据与 authentication epoch 不回滚；旧密码/旧 session 不复活 |
| fork 当前workspace的持久数据 | 不创建UserId/workspace/membership；数据分支不复制或回滚成员、group及凭据 |
| 删除用户后创建同名用户 | 得到新 UserId；旧数据、审计、membership 与 handle 绝不转移 |
| Credential Service 死亡 | 已运行进程不改身份；新 verify/rotate和旧 service-generation session使用失败，root有界恢复 |
| Identity Service 死亡 | 已运行进程和现有资源handle按自身epoch继续；新 admission/member/create fail closed，root有界恢复 |
| 错误密码洪泛 | 等价外部错误、有界KDF并发与BootMonotonic限速；攻击计费给origin，不能耗尽SYSTEM reserve |
| secret buffer被进程退出/取消打断 | D90 attachment回收并scrub；Credential Service不得保留用户VA或明文副本 |
| workspace create在commit前崩溃 | Draft不可见，prepared effects按OperationId回收；重试不另分配新workspace |
| workspace create在commit后ACK丢失 | 返回同一个WorkspaceCreatedFact，只补finalization，不回滚或创建第二个workspace |
| account disable与并发launch | Identity membership/admission epoch为线性化门；disable后不能签发/消费新的admission；已commit进程走显式stop policy |
| 离线读取raw disk | 当前不宣称凭据at-rest confidentiality；运行时隔离不应在文档中冒充设备根密钥保护 |
| 伪造group id或陈旧membership | PrincipalRef type、GroupId generation与membership epoch校验失败；名字/数值gid不参与授权 |

明确禁止：

- 在 HiveBase、微内核、PM、env、`/data` 文件或 Package Store 中另建第二份用户/密码
  权威；
- 让普通 workspace 直接挂载 identity/credential store，或通过备份、snapshot、clone、
  crash dump、审计日志和 package export 间接读出 verifier；
- 用用户名、`HOME`、shell 当前用户、父 workspace、裸 uid/gid、PID 或 payload sender
  代替 UserId/PrincipalRef 与可信调用上下文；
- 由 Credential Service 直接创建 workspace/进程、由 Identity Service 分配资源，或由
  PM 在启动时“补一个默认用户”；
- 把密码重置、账户 disable、成员撤销实现成 workspace rollback；
- 在没有 CryptoReady 时使用固定 salt、时钟、PID、测试 seed 或静默弱随机完成 enrollment；
- 为 group 复用共享密码、递归嵌套或把 adapter-local gid 写回核心 owner。

### 2.25.10 实现切片

最小实现顺序固定为：

1. 固定 identity/credential service protocol、UserId/PrincipalRef、敏感 buffer 与持久
   journal schema；
2. 让 BootServiceSet 启动 Identity/Credential/Entropy 所需 root，接通 SYSTEM-reserved
   store 和 QEMU virtio-rng approved source；
3. 完成首用户 bootstrap、密码 verify、typed authentication session、disable/rotate 与
   故障恢复；
4. 完成单 workspace 的 direct User membership、WorkspaceAdmissionHandle、assembler
   LaunchAuthority 派生和真实登录到 shell；
5. 完成跨 workspace create transaction、snapshot/fork/rollback 排除项和撤销竞争；
6. 再按路线图加入 group CRUD/group-derived grants、VFS group policy 与 POSIX adapter。

前五步未闭合时，不得用固定 UserId、环境变量 `USER`、空密码、测试 harness 注入身份或
可编辑 members 文件冒充 M1 身份系统完成。

### 2.25.11 从 InteractiveGateReady 到用户 shell

按[D135](../../decisions/D135-staged-startup-blueprints.md)，基础OS启动、上层系统服务准备与
每次用户激活分别有完成条件。基础资源组件Ready时OS已启动；身份/凭据store与trusted local
presentation随后作为上层交互配置的依赖准备。`InteractiveGateReady`表示这些exact-generation
前置事实可用，不是OS启动完成、新的BootGeneration phase、用户admission或可转授authority，
也不以某个用户成功登录为健康条件。[D139](../../decisions/D139-m1-runtime-composition.md)已将
此门的发布与可重入登录控制固定于SYSTEM Terminal的逻辑模块；本地assembler只承担
admission后的普通装配和launch，PM保持生命周期职责。
空 identity store 的 enrollment 分支还必须等待 CryptoReady；已有 verifier 的正常登录不把
CryptoReady 误设为前置门。
generation进入unhealthy或该门所需服务事实失效后，不得开始新的激活尝试。每次登录、退出
或shell崩溃由Terminal内可重入激活循环处理；下文原owner的认证、准入、装配和Terminal事务
保持，不增加login daemon或将Terminal提升为Foundation root。

D135进一步确认M1默认DAG以登录入口为服务节点，内部保留下述typed激活流程，不将凭据采集、
认证、admission逐步暴露为通用可重排节点。独立常驻加载器观察登录服务的Ready/失败与停止，
不接管Credential/Identity/assembler/Terminal的业务权威。默认配置可用以可信登录入口及所
声明的必需前置Ready为目标，不等待实际用户登录；Terminal承载登录循环的精确合同见
[M1组成§6](../lifecycle/m1-runtime-composition.md#6-默认登录secretbuffer与会话)。

```text
FoundationOSBoot
  -> OSReady (描述性阶段事实)

SystemServiceStartup
  -> InteractiveDependenciesReady
  -> InteractiveGateReady

InteractiveActivationAttempt
  -> TrustedLogin
  -> Authenticated
  -> WorkspaceAdmitted
  -> WorkspacePrepared
  -> TerminalSessionPrepared(detached)
  -> ShellStartCommitted
  -> ControllerReady
  -> SeatAttached
  -> Interactive

pre-StartCommit failure -> scrub attempt -> TrustedLogin
post-StartCommit failure -> D90 stop + close session -> TrustedLogin
shell exit/fault -> close activation -> TrustedLogin
```

一次 M1 激活严格按下列顺序执行：

1. Terminal Provider 令 local seat 处于 `TrustedPresentation`，向 BootServiceSet 绑定的
   trusted login client 提供不可被普通 workspace 覆盖的输入/显示域。登录 client 属于
   assembler 的协议角色，不持用户数据库、workspace 成员关系或启动权威；口令只写入
   `SecretBufferHandle`，该 handle 只能 Move 给 Credential Service；
2. Credential Service 验证登录并返回绑定 exact UserId、credential/authentication epoch、
   machine epoch 与 deadline 的 `AuthenticatedSessionHandle`。首用户 enrollment 成功后也
   必须回到这一正常认证步骤，不能把 bootstrap permit 当自动登录；
3. assembler 从 HiveBase committed catalog 选择 M1 唯一 normal WorkspaceGeneration，交给
   Identity Service 执行 `EvaluateWorkspaceAdmission`。Identity Service 在消费点线性化账户
   state、session epoch、direct membership revision 和目标 generation；disable/revoke 先提交则
   admission 失败，admission 先提交则本次激活可继续。立即清退已提交进程属于后续 revocation
   policy，不在登录路径伪装成回滚；
4. assembler 消费一次性 `WorkspaceAdmissionHandle`，固定目标 AssemblyRevision、
   `InteractiveProfile` 和 exact `ShellAction`，构造 NamespaceRevision、`/data/<username>` 到
   exact UserId 的绑定、working directory 与 immutable EnvBlock。用户名、`HOME` 和 workspace
   显示名都不参与授权；
5. Terminal Provider 为 exact `(UserId, WorkspaceGeneration)` 创建 detached
   TerminalSession。assembler 把 session stdio/controller/event handles、Namespace、cwd、
   EnvBlock 与窄 action lookup/launch interface 放入 shell 的 InitialHandleTable；
6. assembler 以普通进程启动路径提交 shell。内核只接受已密封的 exact context：

   ```text
   ExecutionContext
     Subject = User(UserId)
     Workspace = WorkspaceGeneration
     PackageInstance = exact PackageInstanceId

   TerminalSession
     Identity = TerminalSessionId + generation
     Owner = UserId
     Workspace = exact WorkspaceGeneration
   ```

   `StartCommit` 是 UserId/WorkspaceGeneration 进入进程可信 CallContext 的唯一提交点；PM
   不选择用户、workspace 或 shell，也不能从路径、PID、环境变量补字段；
7. shell 校验 StartupData 和初始 handles 后，以最小 `ControllerReady` 操作证明自己能够
   接收 terminal control。Terminal Provider 随后暂停 trusted ingress，丢弃并记录尚未归属
   session 的残留输入，推进 SeatBindingEpoch、使旧 trusted-input generation 失效，再启用
   shell 输入。M1 的 `SeatMode` 只有 `TrustedPresentation` 与
   `TerminalSession(exact generation)`，任一时刻只有一个 input consumer；单 normal workspace
   已是 scheduler foreground，因此这次 provider-local attach 不依赖 FOCUS-1。

assembler 不把完整 `AuthenticatedSessionHandle` 交给 shell。shell 获得的是 StartCommit 后
已密封的 UserId、workspace-scoped handles 和完成日常资源操作所需的窄 grants；敏感管理操作
仍须另取满足 assurance/freshness 的认证会话。权限校验因此分四层：Credential 证明“是谁”，
Identity 决定“能否进入此 exact workspace”，assembler 与内核决定“以什么 context 启动”，
各资源 provider 依据 typed handle、CallContext 与本地 epoch 决定“能否执行这次操作”。

失败不能制造不存在的原子回滚。`StartCommit` 前失败只撤销准备状态、scrub secret/ingress 并
回到 trusted login；`StartCommit` 后若 `ControllerReady`、seat attach 或初始化失败，assembler
按 D90 停止 exact shell 及其 `BoundToLauncher` 子项、关闭 TerminalSession，再回到登录界面。
M1 中 shell 正常 `exit` 同样结束本次用户激活：provider 先禁止输入并撤销 session endpoints，
assembler 回收环境/session 与 launcher-bound 进程，scrub presentation 后恢复
`TrustedPresentation`。它不是 machine shutdown；跨 workspace 认证会话与 `exit`/`logout`
分离要等后续多 workspace 路标。

后续 workspace A→B 不传递 A 的权限、handle 或进程 context。若同一 UserId 已持有仍有效且
允许 workspace-entry 的窄认证会话，UI 可以省略重复输入口令，但 Identity Service 仍须对 B 的
exact WorkspaceGeneration 重新 admission；然后恢复/新建绑定同一 UserId 与 B generation 的
TerminalSession，最后由 FOCUS-1 原子切换 seat。重新 attach 一个既有 B session 也要做 fresh
admission。此时才把 M1 的 provider-local `TrustedPresentation <-> TerminalSession` 切换推广为
`TerminalSession(A) <-> TerminalSession(B)`，并区分 `exit`（关闭当前 terminal session）与
`logout`（结束可跨 workspace 使用的认证会话）。
