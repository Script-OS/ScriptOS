# 新增系统服务

> 状态：**手册入口（正文待建）**。相关约束：
> - 服务职责边界表（谁持有什么权威/不持有什么）→ [`architecture/foundations/authority-and-trust.md`](../../docs/architecture/foundations/authority-and-trust.md) §2.11.1
> - 普通 provider 发布 endpoint 的流程 → [`architecture/kernel/ipc.md`](../../docs/architecture/kernel/ipc.md) §2.16.3
> - root 服务必须进入 BootServiceSet 的约束 → [`architecture/system-services/process-manager.md`](../../docs/architecture/system-services/process-manager.md) §2.15.1
> - 持久状态纪律（CAS/journal/幂等 operation id、单一提交权威）→ [`implementation-guidelines.md`](implementation-guidelines.md) §6
> - 若服务处理身份或秘密，必须复用 Identity/Credential typed handle、SecretBuffer 和 PrincipalRef 边界，不得自建用户表/token/password 文件 → [`architecture/system-services/identity-and-credentials.md`](../../docs/architecture/system-services/identity-and-credentials.md) §2.25
