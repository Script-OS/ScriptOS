# 用户态契约

> 状态：**规格归属页，通用定量规格尚未建立；MM Entry5 的同批条款已登记**。本页只指向已有语义，不产生任何编码默认值。语义权威：
> - StartupData/EnvBlock 与 InitialHandleTable → [`architecture/system-services/workspace-environment.md`](../../architecture/system-services/workspace-environment.md) §2.22.1
> - InteractiveShellEntryContract-v1.1 与多 shell → [`architecture/execution/shell-and-command-execution.md`](../../architecture/execution/shell-and-command-execution.md) §2.22.9
> - ByteSource/ByteSink/ByteChannel → [`architecture/system-services/terminal-and-io.md`](../../architecture/system-services/terminal-and-io.md) §2.22.2–3
> - trusted login input、AuthenticatedSession/WorkspaceAdmission 与首用户 enrollment → [`architecture/system-services/identity-and-credentials.md`](../../architecture/system-services/identity-and-credentials.md) §2.25.3–4/7
> - 剩余定量 ABI 待定 → [`architecture/index.md`](../../architecture/index.md) §5 未决问题 11

当前 MM Boot Entry `SOS.MM.BOOT.v5!!` 与独立 kind3 provisioning 的同批要求见
[Native v19.0](../kernel-abi/native-abi-v19.0.md#同批-revision-domain)。这不产生未登记通用 StartupData/EnvBlock 字段默认值。
