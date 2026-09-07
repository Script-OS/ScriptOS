# 机器启动后的认证、workspace admission 与 shell 激活（D128）

> 状态：2026-08-29 用户确认。权威运行语义见
> [`architecture/system-services/identity-and-credentials.md`](../architecture/system-services/identity-and-credentials.md)
> §2.25.11；本文件只记录决策与理由。

| # | 决策 | 理由 |
|---|---|---|
| D128 | 机器启动与用户交互激活是两台独立状态机。PM 在 exact BootGeneration 的 required roots 和 trusted presentation Ready 后发布 generation-bound `InteractiveGateReady` fact；它不是新的 BootGeneration phase、capability 或用户 admission。bootstrap assembler 内部运行可重入 `InteractiveActivationLoop`，依次完成 trusted login、Credential authentication、Identity 对 exact WorkspaceGeneration 的 admission、assembly/env/namespace 准备、detached TerminalSession、普通 shell StartCommit、`ControllerReady` 和 seat attach。M1 不新增 login/session SystemService，不让 PM 直接启动 shell；认证或 admission 失败不使健康 generation unhealthy | 机器健康不应依赖某个用户能否登录；把策略留在已有 assembler/Identity/Credential/Terminal 权威内，可以在不增加第二个 supervisor 的情况下闭合重试、退出和故障清理 |
| D128-A | M1 local seat 只有 `TrustedPresentation` 与 `TerminalSession(exact generation)` 两种互斥输入模式，单 normal workspace 已是 scheduler foreground，不依赖 FOCUS-1。shell 必须验证 StartupData/initial handles 并报告 `ControllerReady` 后才能接收输入；StartCommit 后的失败通过 D90 停止 exact shell、关闭 session并回到登录，不伪造回滚。shell `exit` 结束用户激活而非 machine shutdown | 防止登录残留输入泄露给 shell、双 input consumer 和“进程 Live 即可抢终端”；同时把 M1 最小闭环与后续多 workspace focus 清楚分层 |
| D128-B | UserId 跨 workspace 稳定，但 authority 不跨 workspace 自动传递。后续 A→B 可复用仍满足 freshness 的窄 workspace-entry 认证状态以省去重复输密码，但必须对 B 的 exact generation fresh admission；A 的 membership、handles、TerminalSession 和进程 context 不转移。随后才由 FOCUS-1 切换 scheduler/seat，并区分 `exit` 与跨 workspace `logout` | 易用性来自复用“已认证的同一用户”这一事实，而不是把 A 的授权复制到 B；每次 admission 保留 target generation、membership revision 与撤销边界 |

2026-09-07 用户确认 C4/C5 的实施边界：C4 exact 十根只完成无用户准备，首次 enrollment、
authentication/admission 和普通用户执行移到 C5。C4 不含 Terminal Provider，因此其出口不能
以默认身份或测试注入绕过 D128；C5 的可信终端与用户激活事务不变。machine profile 的对应裁决
见 D125，完整运行语义见 `architecture/lifecycle/boot-and-initialization.md`。

2026-09-08依据用户授权采用D131：C4目标增加既有Audit角色后为十一根，仍只做无用户准备；
C5首次用户激活前增加覆盖本代启动记录的durable audit checkpoint及可用持久sink门。
这不把认证/准入交给PM，也不改变失败激活与机器健康分离的规则。
