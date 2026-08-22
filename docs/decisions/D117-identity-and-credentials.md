# 身份、凭据、workspace 成员与 group（D117–D120）

> 状态：2026-08-22 用户确认。权威运行语义见
> [`architecture/system-services/identity-and-credentials.md`](../architecture/system-services/identity-and-credentials.md)
> §2.25；本文件只记录决策与理由。

| # | 决策 | 理由 |
|---|---|---|
| D117 | 身份与凭据分别由 SYSTEM control workspace 中用户不可控的 Identity Service 和 Credential Service 持有。Identity Service 管稳定、永不复用的 UserId、账户状态和 workspace membership；Credential Service 只管 verifier、验证 epoch/限速和 typed 认证会话。两者作为可登录 BootGeneration 的 root VU 服务，状态保存在 SYSTEM-reserved raw-store objects，不进入 VFS、Package Store、workspace snapshot/clone/rollback/sync。HiveBase、内核、PM、assembler 不复制用户/密码数据库 | 把 passwd 与 shadow 的有用职责改造成服务边界，避免凭据暴露、workspace 回滚复活旧密码以及内核/HiveBase 吸收可替换策略；分离账户语义与秘密验证也缩小 verifier 可见面（2026-08-22 用户确认） |
| D118 | 认证成功产生不可导出字符串的 generational `AuthenticatedSessionHandle`；Identity Service 再按 exact membership 签发 `WorkspaceAdmissionHandle`，assembler 由其派生 scoped LaunchAuthority，StartCommit 把 UserId 绑定到 ExecutionContext。首用户只能由 store-empty CAS、trusted local seat、CryptoReady 和一次性 IdentityBootstrapPermit 提交；permit 同时绑定可选的 exact 初始 normal workspace membership。M1/QEMU 的初始 approved entropy source 为受控 virtio-rng driver。凭据算法/参数必须版本化并在实现前形成安全规格 | 防止 env/token/payload 伪造登录与 bootstrap 默认密码，保持内核稳态无身份服务回调；把安全熵要求放在 enrollment/rotation 上，而不是让无熵基础系统伪造安全状态（2026-08-22 用户确认） |
| D119 | 用户在任一 workspace 创建新 workspace 时，Identity Service 先签发 one-shot WorkspaceCreatePermit，HiveBase 建不可见 Draft，Identity/assembler 分别给出 exact prepared receipts，HiveBase 以 WorkspaceCreatedFact CAS 作为唯一可见提交点。prepared membership 仅在匹配该 fact 时生效；OperationId 重试返回同一结果。成员关系、账户与凭据不随 workspace snapshot/rollback；clone 默认只给发起 UserId owner，parent/lineage 不产生权限 | 在不新增 supervisor/事务服务、不让 HiveBase 理解用户语义的前提下，关闭“workspace 可见但 owner 还未生效”、崩溃后重复创建、clone 泄露原成员和父 workspace 获得 ambient 管理权等窗口（2026-08-22 用户确认） |
| D120 | 目标身份模型使用 `PrincipalRef = User(UserId) \| Group(GroupId)`；Identity Service 后续持有稳定 GroupId/GroupMembershipRevision，group 可作为 Grant/DataGrant/workspace membership/VFS policy subject，但没有 group password，也不成为内核认证身份。第一阶段只支持扁平 User→Group，不支持嵌套；无全局 primary group，workspace create policy 显式给 DefaultCreateGroup；POSIX uid/gid 只属 adapter。本体 group CRUD、派生授权与 VFS group owner 后置，M1 只实现真实单用户 direct-grant 闭环 | 保留 Unix user/group 的共享授权价值，同时避免共享密码、递归组、全局 primary group 和数字 uid/gid 污染 ScriptOS 稳定身份；先固定可演进 schema而不制造空壳服务（2026-08-22 用户确认） |
