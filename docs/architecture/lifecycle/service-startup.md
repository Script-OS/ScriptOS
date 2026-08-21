# 服务启动

> 状态：**专题导航页**。本页不复制系统语义；权威内容分散于：
> - boot 交接（bootfs → persistent store → Package Store → assembler → pivot）→ [`boot-and-initialization.md`](boot-and-initialization.md) §2.13.1
> - PM 执行 BootServiceSet（RootProcessSpec/StartAfter DAG/HealthContract）→ [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.1
> - StartCommit 启动事务与 InitialHandleTable → [`execution/startup-and-exit.md`](../execution/startup-and-exit.md) §2.18.3；[`system-services/workspace-environment.md`](../system-services/workspace-environment.md) §2.22.1
> - bootstrap/runtime role handoff（BootRoleLease）→ [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.2
> - 新增服务的实现纪律 → [`development/adding-system-services.md`](../../development/adding-system-services.md)

