# IPC 身份真实性

> 状态：**专题导航页**。本页不复制系统语义；权威内容在 [`kernel/ipc.md`](../kernel/ipc.md)：
> - 可信 CallContext 与防伪（origin/current sender、HandleTable snapshot、委托链、审计）→ [`kernel/ipc.md`](../kernel/ipc.md) §2.16.6
> - 跨 workspace/机器重放防护（认证加密、channel epoch、sequence、replay window、幂等 key）→ [`kernel/ipc.md`](../kernel/ipc.md) §2.16.11
> - 失败/审计/可观测性 → [`kernel/ipc.md`](../kernel/ipc.md) §2.16.12
> - 明确禁止项（payload 身份、PID 寻址、裸地址 capability…）→ [`kernel/ipc.md`](../kernel/ipc.md) §2.16.13
> - UserId 的认证来源、AuthenticatedSession/WorkspaceAdmission typed handle 与匿名登录防枚举 → [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.3–4
> - 决策：D70/D83/D84/D89/D117–D120 见 [`decisions/index.md`](../../decisions/index.md)
