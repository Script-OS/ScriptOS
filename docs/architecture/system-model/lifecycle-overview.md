# 生命周期总览

> 状态：**专题导航页**。本页不复制系统语义；各对象的生命周期权威分散在：
> - workspace：创建/切换/快照/destroy-tombstone/purge → [`workspace/lifecycle.md`](../workspace/lifecycle.md) §2.2；停止与 WorkspaceCloseEpoch → [`lifecycle/shutdown-and-reboot.md`](../lifecycle/shutdown-and-reboot.md) §2.20
> - 进程/线程：启动 → [`execution/startup-and-exit.md`](../execution/startup-and-exit.md) §2.18.3；退出事务 → 同文件 §2.17；Thread 完成 → [`kernel/process-thread-and-scheduling.md`](../kernel/process-thread-and-scheduling.md) §2.21
> - 装配：AssemblyHead 事务 → [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.7
> - 用户/凭据/membership：UserRecord/CredentialRecord、首用户 bootstrap 与 workspace create transaction → [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.2–3/6–7
> - 服务：启动交接 → [`lifecycle/boot-and-initialization.md`](../lifecycle/boot-and-initialization.md) §2.13.1；故障域与恢复 → [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.4
