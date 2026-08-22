# 信息泄漏控制

> 状态：**专题导航页**。本页不复制系统语义；权威语义分散于：
> - 未授权/不存在对象统一 `NotVisible`，禁止存在性 oracle → [`system-services/filesystem-and-namespace.md`](../system-services/filesystem-and-namespace.md) §2.13.5；[`kernel/ipc.md`](../kernel/ipc.md) §2.16.4/§2.16.12
> - 审计默认不记录原始 payload/用户文件内容 → [`system-model/capability-model.md`](../system-model/capability-model.md) §2.4
> - 容量脱敏（system/others 聚合、own 明细）→ [`storage/capacity-accounting.md`](../storage/capacity-accounting.md) §2.13.4
> - assembler inspect 不得暴露全局 Package Store/其他 workspace/底层 raw store 路径 → [`foundations/authority-and-trust.md`](../foundations/authority-and-trust.md) §2.11.2
> - 熵降级显式披露（DegradedNoEntropy）→ [`kernel/time-and-entropy.md`](../kernel/time-and-entropy.md) §2.23
> - credential verifier/secret buffer 不可枚举、导出、记录或进入 snapshot；匿名登录失败不提供用户存在性 oracle → [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.3–4/9
