# 服务启动

> 状态：**专题导航页**。本页不复制系统语义；权威内容分散于：
> - 分阶段蓝图：基础OS资源闭包 → OSReady → 上层系统服务 → 用户激活；现有联合boot路径按D135重新分类 → [`boot-and-initialization.md`](boot-and-initialization.md#启动阶段与蓝图边界d135) §2.13.1
> - workspace就绪蓝图末项：可替换加载器最小交接 → 读取系统存储配置 → 加载器自定格式的上层流程；有权用户可修改，坏配置停图并明确选择下次恢复 → [D135](../../decisions/D135-staged-startup-blueprints.md)
> - 默认加载器运行期故障：停止受影响依赖服务、保留诊断、用户显式恢复；M1无自动重启循环或在线加载器替换 → [D135](../../decisions/D135-staged-startup-blueprints.md)
> - PM 执行 BootServiceSet（RootProcessSpec/StartAfter DAG/HealthContract）→ [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.1
> - StartCommit 启动事务与 InitialHandleTable → [`execution/startup-and-exit.md`](../execution/startup-and-exit.md) §2.18.3；[`system-services/workspace-environment.md`](../system-services/workspace-environment.md) §2.22.1
> - M1完整组成、固定seed、单assembler、配置/恢复与具体owner → [m1-runtime-composition.md](m1-runtime-composition.md)；M1不做角色热交接
> - 后续bootstrap/runtime role handoff（BootRoleLease）→ [`system-services/process-manager.md`](../system-services/process-manager.md) §2.15.2
> - 首用户 bootstrap 与 normal workspace admission → [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.4/7
> - 新增服务的实现纪律 → [`openspec/dev/adding-system-services.md`](../../../openspec/dev/adding-system-services.md)
