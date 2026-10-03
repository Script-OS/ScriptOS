### IDENTITY-1 本机用户、凭据、认证与单 workspace admission

- **Status**：`ACTIVE`（仅C4 root/控制面恢复；C5可信首用户与登录集成尚未开窗）
- **Stage boundary**：C4 空库时保持无用户，已有记录只恢复，不签发用户 admission；
  C5 才经 trusted local seat 完成 enrollment、正常 authentication/admission 和初始 membership。
  不把本任务的完整 Required gates 全部设为 C4 出口。
- **Depends on**：STORE-1、RNG-1、BOOT-1、AUTH-1、IPC-1、LIFE-1。
- **Architecture**：`docs/architecture/system-services/identity-and-credentials.md` §2.25 / D117–D120、D128。
- **Goal**：在 SYSTEM control workspace 实现分离的 Identity/Credential roots；固定稳定不复用 UserId、UserRecord/CredentialRecord journal、SecretBufferHandle、memory-hard password verifier 规格、typed AuthenticatedSession/WorkspaceAdmission handles、单 workspace direct User membership、disable/rotate/revoke 和 store-empty + trusted local seat + CryptoReady 的首用户 bootstrap。IDENTITY-1 提供 exact admission→LaunchAuthority 的消费者契约；bootstrap assembler 内的 `InteractiveActivationLoop` 消费它，首用户完成后也返回正常登录，不新增 login root。真实 terminal 登录到普通 shell 的集成证据在 C5 由 ASM/TERM/SHELL 共同给出。
- **Required gates**：T1–T6；store→Identity→Credential StartAfter 无循环、无默认/空密码、secret 只能以 `SecretBufferHandle` Move 给 Credential 且不进入 argv/env/log/scrollback/dump、unknown-user与bad-password等价失败、KDF 并发/限速耗尽、bootstrap并发/ACK丢失且不自动登录、credential/identity root死亡恢复、旧service epoch session、rename/tombstone/同名重建、disable/revoke 与 admission 消费竞争、snapshot/rollback/clone不复活凭据或复制membership、固定UserId/可编辑passwd-shadow debt归零。
- **M1 boundary**：一个本地 UserId、一个 normal workspace 和 direct User grants 必须真实可用；多用户完整对象 enforcement、跨 workspace 创建事务、group CRUD/派生授权属于 IDENTITY-2。

