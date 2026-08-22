# 威胁模型

> 状态：**专题导航页**。本页不复制系统语义；威胁与对抗性不变量已随各权威章节确认，本文件只做归类索引；完整语义以被引章节为准。

| 威胁类别 | 权威位置 |
|---|---|
| payload/环境字符串伪造执行身份、confused deputy | [`system-model/capability-model.md`](../system-model/capability-model.md) §2.4；[`kernel/ipc.md`](../kernel/ipc.md) §2.16.6（有效权限 = 交集） |
| symlink 逃逸、TOCTOU、循环 DoS、存在性 oracle | [`system-services/filesystem-and-namespace.md`](../system-services/filesystem-and-namespace.md) §2.13.5 |
| 跨机器重放、陈旧回复、端点伪造 | [`kernel/ipc.md`](../kernel/ipc.md) §2.16.11 |
| 熵降级与低熵启动 | [`kernel/time-and-entropy.md`](../kernel/time-and-entropy.md) §2.23 |
| 登录名枚举、口令/verifier 泄漏、认证会话伪造、snapshot 复活旧凭据 | [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.3–4/9 |
| workspace create 半提交、clone 成员泄漏、陈旧 group membership | [`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md) §2.25.5–6/8–9 |
| 旧 epoch 输入重标、A/B 双投递、focus 伪造 | [`workspace/sessions-and-switching.md`](../workspace/sessions-and-switching.md) §2.22.4–6 |
| pager 自缺页、fault storm、stale PTE、数据残留 | [`system-services/memory-service.md`](../system-services/memory-service.md) §2.19.11 |
| 无限重试/回收 DoS、资源洗白 | [`kernel/ipc.md`](../kernel/ipc.md) §2.16.8 |
| 修订链恶意传播、供应链绕过 | [`storage/hivebase-layout.md`](../storage/hivebase-layout.md) §2.3（§2.8 E7） |

审计范围与双重安全机制（设计方向）见 [`system-model/capability-model.md`](../system-model/capability-model.md) §2.4。
