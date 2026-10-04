# 机器启动后的认证、workspace admission 与 shell 激活（D128）

> **后续收敛（2026-10-03，D139）**：[D139](D139-m1-runtime-composition.md)与[M1组成合同](../architecture/lifecycle/m1-runtime-composition.md)固定本地单assembler、Foundation/WorkspaceSeed阶段、普通可替换loader、assembler配置持久owner及Terminal login-control。D114/D115的一次性物化扩展到固定seed但仍在MM Ready后永久退役；旧generation的exact roster/wire/验证证据不改写成新代已实现。D128安全激活顺序保留，交互门由Terminal发布。

> 状态：2026-08-29 用户确认。权威运行语义见
> [`architecture/system-services/identity-and-credentials.md`](../architecture/system-services/identity-and-credentials.md)
> §2.25.11；本文件只记录决策与理由。

> 2026-10-03范围修订：[D135](D135-staged-startup-blueprints.md)区分基础OS启动、上层系统服务
> 准备与每次用户激活。下表中把PM发布`InteractiveGateReady`作为机器启动出口的阶段定义已被
> 取代；PM发布者、bootstrap assembler承载循环及不新增login/session服务的部署限制重新进入
> D3设计门。认证/admission/StartCommit/ControllerReady/attach安全顺序与各业务owner保持。
> D135后续确认默认加载器独立常驻，M1以登录服务节点接入本typed激活流程，步骤级工作流后置；
> 此选择不指定登录循环的具体进程承载，也不把加载器变成认证或准入owner。

| # | 决策 | 理由 |
|---|---|---|
| D128（阶段/部署经D135/D139修订） | 基础OS启动、上层服务准备与用户激活分别完成。`InteractiveGateReady`只表示exact交互前置满足，不是新BootGeneration phase、capability或admission。M1默认DAG以登录入口为服务节点，内部可重入typed流程依次执行trusted login、Credential authentication、Identity exact workspace admission、assembly/env/namespace准备、detached TerminalSession、普通shell StartCommit、ControllerReady和seat attach。默认加载器独立常驻观察/协调服务，SYSTEM Terminal中的逻辑模块发布交互门并承载登录控制；不让PM直接选择shell，认证/admission失败不使健康OS失效 | 用户交互与基础资源就绪分开；可替换加载器编排服务，各业务owner检查安全门。原bootstrap assembler内置循环由Terminal模块替代，不增加login daemon，步骤级插件化后置 |
| D128-A | M1 local seat 只有 `TrustedPresentation` 与 `TerminalSession(exact generation)` 两种互斥输入模式，单 normal workspace 已是 scheduler foreground，不依赖 FOCUS-1。shell 必须验证 StartupData/initial handles 并报告 `ControllerReady` 后才能接收输入；StartCommit 后的失败通过 D90 停止 exact shell、关闭 session并回到登录，不伪造回滚。shell `exit` 结束用户激活而非 machine shutdown | 防止登录残留输入泄露给 shell、双 input consumer 和“进程 Live 即可抢终端”；同时把 M1 最小闭环与后续多 workspace focus 清楚分层 |
| D128-B | UserId 跨 workspace 稳定，但 authority 不跨 workspace 自动传递。后续 A→B 可复用仍满足 freshness 的窄 workspace-entry 认证状态以省去重复输密码，但必须对 B 的 exact generation fresh admission；A 的 membership、handles、TerminalSession 和进程 context 不转移。随后才由 FOCUS-1 切换 scheduler/seat，并区分 `exit` 与跨 workspace `logout` | 易用性来自复用“已认证的同一用户”这一事实，而不是把 A 的授权复制到 B；每次 admission 保留 target generation、membership revision 与撤销边界 |

2026-09-07 用户确认 C4/C5 的实施边界：C4 exact 十根只完成无用户准备，首次 enrollment、
authentication/admission 和普通用户执行移到 C5。C4 不含 Terminal Provider，因此其出口不能
以默认身份或测试注入绕过 D128；C5 的可信终端与用户激活事务不变。machine profile 的对应裁决
见 D125，完整运行语义见 `architecture/lifecycle/boot-and-initialization.md`。

2026-09-08依据用户授权采用D131：C4目标增加既有Audit角色后为十一根，仍只做无用户准备；
C5首次用户激活前增加覆盖本代启动记录的durable audit checkpoint及可用持久sink门。
这不把认证/准入交给PM，也不改变失败激活与机器健康分离的规则。
