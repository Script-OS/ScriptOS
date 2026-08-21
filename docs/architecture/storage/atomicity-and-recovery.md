# 原子性与恢复

> 状态：**专题导航页**。本页不复制系统语义；事务与恢复语义分散于：
> - AssemblyHead 事务（OperationId journal + CAS 唯一提交点）→ [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.7
> - 进程退出两阶段注销事务 → [`execution/startup-and-exit.md`](../execution/startup-and-exit.md) §2.17
> - Package Store 恢复 → [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.6
> - 关机/重启持久边界与 ResetCommit → [`lifecycle/shutdown-and-reboot.md`](../lifecycle/shutdown-and-reboot.md) §2.20.7–8
> - MM 恢复对账 → [`system-services/memory-service.md`](../system-services/memory-service.md) §2.19.10

