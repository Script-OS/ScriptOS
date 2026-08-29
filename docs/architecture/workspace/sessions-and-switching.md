# 终端会话、workspace 焦点与多 shell 契约（原 §2.22 主干）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.22 标准流、终端会话、workspace 焦点与多 shell 契约（D103–D107）

ScriptOS 的交互不能建立在“当前 UART 属于哪个 PID”上。标准输入输出首先是进程启动时显式授予的 byte stream；terminal 是在这些 stream 之上的用户态 presentation/control 服务；workspace focus 则是 HiveBase 的调度与物理交互路由事务。这三层分开以后，切换 workspace 不需要重写每个进程的 stdio，shell 崩溃不会销毁 terminal session，pipe 也不会借用文件系统模拟。

本节确认的四条总不变量是：

1. 应用的 stdio 始终连接稳定的 `TerminalSession` 或其他 exact stream endpoint；workspace 切换只替换 session 外侧的 seat binding。
2. `WorkspaceFocusOperation` 由 HiveBase 线性化；调度 foreground 与交互绑定引用同一个 `FocusEpoch`，切换窗口内输入 fail-closed，旧事件不得改标签投递给新 workspace。
3. terminal detach 不产生 EOF；presentation state 与有界 scrollback 留在原 session，超限历史可以显式截断，但需要可靠保存的输出必须写文件或日志 sink。
4. shell 遵守 `InteractiveShellEntryContract-v1.1`，每个 session 同时只有一个 controller lease；并行 shell 使用多个 session，同 session 的嵌套/替换使用事务化 `ControllerHandoff`，不依赖固定 shell PID、内核 process group 或 shell 专用 syscall。

### 2.22.4 TerminalSession 是稳定中间层

交互路径固定为：

```text
physical input/output device
  -> trusted device/input adapter
  -> InteractiveSeat
  -> SeatBinding
  -> TerminalSession(workspace generation)
  -> ForegroundBinding
  -> shell or foreground launch-set streams
```

`InteractiveSeat` 表示一套可以承载本地交互的物理输入与显示输出。当前基线只有一个 local seat 和一个机器级 foreground workspace；`SeatId` 仍必须 generational，为未来多 seat 保留无歧义身份。未来多 seat 若需要同时影响 scheduler foreground，必须先定义新的 focus-domain policy，不能让两个 provider 各自声称“全机前台”。一个 workspace 可以拥有多个 TerminalSession；一个 session 在当前基线最多绑定一个可输入 seat，不提供多个 seat 同时控制同一 session。只读镜像也后置，避免借“镜像”产生第二个输入源或 controller。

`TerminalSession` 是 SYSTEM Terminal Provider 持有的 user-and-workspace-scoped 虚拟终端，
同时绑定 exact UserId 与 WorkspaceGeneration，并至少拥有：

- terminal input/output endpoints 与 terminal profile；
- current presentation/screen state、geometry revision、有界 scrollback；
- `SeatBinding`、`ForegroundBinding` 与各自 epoch；
- current `ControllerLease` 与 controller epoch；
- input/output sequence、detach/truncation/controller-lost 等 typed events。

assembler 激活带 `InteractiveProfile` 的 workspace 时，先请求 provider 为 exact WorkspaceGeneration 创建/恢复 TerminalSession，再把 session-scoped stdio/controller handles 放入 ShellAction 的 LaunchOperation。没有 InteractiveProfile 的 headless workspace 不会凭空获得 shell或 seat；把它切为交互目标必须先由有权主体显式生成新的装配/会话操作，`WorkspaceFocusOperation` 不能让 Terminal Provider自行挑一个 shell补齐。

应用 stdio 连接 TerminalSession，而不是 InteractiveSeat 或 UART。因此 A 切到 B 时，A 中仍运行或冻结的进程无需换 handle；其输出只进入 A 的 session，重新切回时再从 A 的 presentation state 继续显示。文件、匿名 pipe 和日志 sink 完全不参与 seat switch。

`ForegroundBinding` 是 session 内部的输入/control 路由事实，由持有当前 ControllerLease 的 shell建立，目标是 exact process/launch set 与标准输入入口；provider 必须校验目标属于同一 WorkspaceGeneration、持有该 TerminalSession 的 input attachment，且调用者确实持有对应 ProcessHandle/control right，不能接受 payload 中的裸 PID。它不是内核 process group，也不赋予 workspace focus right。每次 read 操作捕获 current `ForegroundEpoch`，完成前若 foreground 已变更，旧操作返回 `NotForeground`/cancel，不得消费新 foreground 的输入。原 handle 可以在进程以后再次成为 foreground 时发起新 read，因此不需要通过改写进程 fd 来恢复任务。

SYSTEM Terminal Provider 是高信任 VU 服务：它能观察物理按键与各 session 的 presentation，普通 workspace 不能替换、调试或登录。它从设备服务获得 typed input/display interface，不获得或接管 MMIO ownership；它也不选择 workspace、shell 包或应用，不解析 `/bin`。每个 input/output/control endpoint 在签发时已经绑定 exact TerminalSession/WorkspaceGeneration，provider 依据内核盖章 CallContext 与 endpoint binding 路由，拒绝 payload 自报的 SessionId/UserId/WorkspaceId。HiveBase 持有 workspace focus/scheduler 权威，assembler 持有 session 的 `InteractiveProfile` 与 shell启动/恢复策略，内核只执行 handle/epoch/route/wait 等机械约束。

登录前的 trusted login/enrollment client 使用 Terminal Provider 的 trusted input/presentation
域采集 `SecretBufferHandle`，并只调用 Identity/Credential typed interface；它不进入普通
workspace TerminalSession，不把口令写入 scrollback、shell history、env 或 argv，也不因
能显示 trusted overlay 而获得成员/凭据数据库权威。认证后由 Identity Service 签发 exact
WorkspaceAdmissionHandle，assembler 才创建用户 session 与 shell。完整边界见
[`system-services/identity-and-credentials.md`](../system-services/identity-and-credentials.md)
§2.25.3–4/7。

M1 不运行 workspace focus transaction：默认唯一 normal workspace 已是 scheduler foreground。
provider 只在 local seat 内执行 `TrustedPresentation -> TerminalSession(exact generation)` 的
单消费者切换，并且必须等 shell 的 `ControllerReady`。失败或 shell exit 则反向撤销 endpoint、
scrub 未归属输入并回到 trusted presentation。该切换的认证、admission、StartCommit 与故障
顺序由 [`identity-and-credentials.md` §2.25.11](../system-services/identity-and-credentials.md#22511-从-interactivegateready-到用户-shell)
定义；本章后续的 `WorkspaceFocusOperation` 只在多 workspace 路标启用。

同一个 UserId 有权进入多个 workspace，并不意味着它们共享 authority。A→B 时可以复用尚满足
freshness 的窄 workspace-entry 认证状态以省去重复输密码，但 B 的 exact generation 必须重新
经过 Identity admission；A 的 membership、resource handle、TerminalSession 与进程 context 都
不能转移给 B。恢复一个 detached B session 也必须先完成这次 admission，再由 FOCUS-1 提交 seat
与 scheduler foreground 的同一切换事实。

### 2.22.5 四类 epoch 必须分开

“同一 epoch”只适用于同一个状态机，不能拿一个全局整数掩盖不同生命周期：

| Epoch | 权威 | 保护的竞态 |
|---|---|---|
| `FocusEpoch` | HiveBase | 当前机器 foreground WorkspaceGeneration 与 scheduler/seat focus commit 的 ABA |
| `SeatBindingEpoch` | Terminal Provider，受 FocusCommit 约束 | 某 seat attach 到哪一个 exact TerminalSession；旧物理输入和旧 attach permit |
| `ForegroundEpoch` | Terminal Provider，受当前 ControllerLease 操作 | session 内 shell/前台 launch set 的切换、旧 blocked read 消费新输入 |
| `ControllerEpoch` | Terminal Provider | shell crash、controller replacement、嵌套 shell handoff 后旧 lease 继续控制 |

另外，WorkspaceId、TerminalSessionId、ProcessId、SeatId 本身都带 generation。event、permit、handle 或 reply 只绑定它实际需要的 exact generations/epochs；不得因为 `FocusEpoch == ControllerEpoch` 数值碰巧相同就接受，也不得在 slot 复用后只比较裸 id。epoch wrap 前必须停止该 generation 或扩大表示，不能静默回到旧值。

### 2.22.6 WorkspaceFocusOperation 的唯一提交点

workspace switch 的状态机为：

```text
FocusRequested
  -> TargetPrepared
  -> SeatBindingPrepared
  -> FocusCommitted
  -> OldWorkspaceBackgrounded
  -> OldWorkspaceFrozen | OldWorkspaceRunningInBackground

pre-commit failure -> Aborted, old focus remains authoritative
```

成功路径如下：

1. 调用者必须持有 generational `WorkspaceFocusControl`，请求中固定 old/new WorkspaceGeneration、SeatId、operation id 与 absolute deadline；payload 自报身份无效。
2. HiveBase 校验目标可进入 foreground 后，先让目标 workspace 恢复最小 scheduler/terminal/assembler 闭包。此时目标仍不能收到 physical input。
3. SYSTEM Terminal Provider 预备目标 presentation，暂停 seat 的新输入分发，并返回一次性 opaque `SeatBindingPermit`。permit 精确绑定 SeatId、old/new TerminalSession generation、预期 next FocusEpoch/SeatBindingEpoch、operation id 与 deadline；它不能被复制、改目标或跨 operation 重放。
4. HiveBase 重新校验 target generation、permit、shutdown/lifecycle gate 后，在一个线性化点提交 `FocusRecord(new workspace, new FocusEpoch)`；scheduler foreground 事实和 terminal binding 授权都引用该记录。这里的“原子”是唯一逻辑事实，不要求 HiveBase 与用户态 provider 在同一 CPU 指令同时写内存。
5. Terminal Provider 只能在观察到 exact FocusCommit 后消费 permit、推进 SeatBindingEpoch、attach 新 session，并恢复 physical input。提交与 attach 之间输入保持关闭；宁可短暂无输入，也不能让 A/B 双投递。
6. 新 session 获得 `SeatAttached(FocusEpoch, SeatBindingEpoch, GeometryRevision)`；旧 session 获得 detach event。之后才把旧 workspace 标为 background，并按 D73 对非 daemon 做有界 freeze。旧 workspace freeze 不能提前到 commit 之前，否则一个准备失败会让当前用户界面无故被冻结。

commit 前任何校验、target resume、presentation prepare 或 permit 步骤失败，都撤销临时状态并继续使用旧 binding。commit 后不能因 provider ACK 丢失就暗中切回旧 workspace；HiveBase 的 FocusRecord 已是事实，新 workspace 暂时处于 `FocusedButInputUnavailable`，Terminal Provider/replacement 必须按 FocusEpoch 对账。切回 A 是新的 WorkspaceFocusOperation，而不是回滚旧 operation。

并发请求按 HiveBase operation id/FocusEpoch 串行；后到请求引用陈旧 old epoch 时返回 `StaleFocus`。D99 `ShutdownCommitted` 关闭新的 focus admission：未提交 operation abort，已提交 operation 只完成 fail-closed 收口后进入 shutdown。target workspace 在 commit 前死亡或 generation 变化会使 permit 失效；commit 后死亡则进入无交互目标/恢复策略，绝不能把同 id 的新 generation 自动接到旧 seat。


> InteractiveShellEntryContract-v1.1 与多 shell（原 §2.22.9）已迁至 [`execution/shell-and-command-execution.md`](../execution/shell-and-command-execution.md)。

### 2.22.10 detach、background、freeze 与生命周期

TerminalSession 至少有三个正交状态轴，禁止压成一个 `active` 布尔值：

| 状态轴 | 典型状态 | 含义 |
|---|---|---|
| seat attachment | Detached / Attached | 是否投影到物理 InteractiveSeat；决定 physical input/presentation |
| workspace scheduling | Foreground / Background | HiveBase scheduler policy 与配额；不是 terminal 所有权 |
| execution | Running / PartiallyFrozen / Closing | D73 freeze 与 D99/D90 生命周期；不改变 stream 历史事实 |

因此 detached+background+running、detached+partially-frozen、attached+foreground 都是合法组合。D102 BootMonotonic 在这些状态下继续前进；重新 attach 后已经过期的 CAP/deadline 仍过期。TerminalSession 不进入 workspace snapshot/sync，scrollback 初期也不承诺跨 reboot；safe/data/file output 仍按各自持久契约处理。

session close 会撤销 controller/foreground/seat handles，关闭 terminal stream endpoints并进入相应 D90 attachment 回收；它不删除进程写入的 data/safe/file。workspace generation restart 使旧 TerminalSession generation 全部失效，不能把新 workspace generation 接到旧输入队列。D99 shutdown 在 focus admission 关闭后 detach/close sessions，Terminal Provider只能提交自己的 volatile quiesce receipt；它没有资格把未 flush 的文件输出声明为 durable。

Terminal Provider crash 是 fail-stop 边界，而不是透明热备承诺：匿名 pipe、文件 I/O 与非交互进程继续，HiveBase FocusRecord保持；旧 terminal endpoint 返回 `ProviderDead/SessionLost`，input fail-closed。PM 按 BootServiceSet 重启 exact provider，assembler重建受影响 session/shell；初期允许 presentation/scrollback 丢失，但必须显式报告 SessionLost，不能把新 provider generation伪装成旧 session继续投递。若未来要求 provider crash 后无损 reattach，必须先把 presentation journal/endpoint rebinding 做成独立可恢复协议，不能靠复用 id 实现。

### 2.22.11 对抗性与失败矩阵

| 情况 | 必须发生的结果 |
|---|---|
| A→B 切换时旧 UART/driver 队列仍有字符 | 已被 A session接受的仍属 A；尚在 seat ingress 的丢弃并记 gap；绝不改标给 B |
| permit 准备后 target workspace 重启/死亡 | generation 校验失败，permit撤销；commit 前 A 保持 focus |
| HiveBase commit 后 Terminal Provider 在 attach 前崩溃 | B 是权威 foreground但 input fail-closed；replacement按 FocusRecord对账，A 不自动重新获 input |
| 两个 focus request 并发或重放旧 request | HiveBase按 operation id/FocusEpoch串行；陈旧 old epoch 返回 StaleFocus |
| focus 与 D99 shutdown 竞争 | ShutdownCommitted 后拒绝新 focus；未提交的 abort，已提交的有界收口，不阻塞整机关机 |
| old workspace freeze 失败/超时 | focus事实不回滚；返回结构化 background/freeze outcome，daemon按后台 quota继续 |
| blocked stdin read 跨 foreground/controller change | ForegroundEpoch/ControllerEpoch失配使旧 operation cancel/NotForeground，不能偷走新输入 |
| detach 后程序等待 stdin | 保持 not-ready并收到 SeatDetached，不返回 EOF、不读取其他 workspace 输入 |
| 粘贴/IME/按键 repeat 跨 switch | batch留旧 session或取消；repeat state清除，不拆分并重标到新 session |
| 后台恶意程序无限打印 | 输出留本 session，按 workspace quota/backpressure；有界历史截断并留下 marker，不占 SYSTEM reserve |
| 程序用 escape伪造系统提示或读 clipboard | trusted overlay域不可覆盖；危险 escape需要独立 capability/授权，否则被过滤/降级显示 |
| shell crash且 child仍运行 | controller撤销；provider不把权限送给 child。BoundToLauncher按策略停止，其他策略继续但无交互 |
| nested shell handoff ACK 丢失/old shell同时操作 | ControllerEpoch是唯一事实；old lease失效，重试按 operation id幂等，不出现双 controller |
| pipeline某 stage启动失败或 shell崩溃 | 关闭多余 endpoint，已启动 stage按 LifetimePolicy处理；不得因泄漏 writer handle永不 EOF |
| stdout/stderr共享 terminal sink并发输出 | 小于 AtomicWriteLimit 的 record不拆入；跨 writer顺序只按 sink接受序列，不伪造全局业务顺序 |
| application把 terminal Flush 当持久化成功 | 接口暴露 durability class；无 durable receipt不能用于 clean/transaction证明 |
| Terminal Provider重启复用旧 session id | provider/session generation不匹配，旧 handle失效；只允许显式新 session/recovery协议 |

### 2.22.12 当前 POC 的取代与迁移顺序

当前 TERM-1/PIPE-1 只能作为机制烟雾测试：shell通过非阻塞 getchar syscall直接轮询前台 workspace，行编辑只存在于固定 shell；普通应用仍可能直接写 UART；stdout capture 使用固定约 2KiB W-block，`|` 通过 `/tmp/.pipe` 顺序落文件，`<` 甚至可能退化为向 argv追加路径；PM/共享 W-block保存最后 status，shell用裸 PID/轮询判断前台进程。这些行为没有真实 stdin、并发 backpressure、EOF、session、epoch或 controller lease，全部被 D103–D107 取代。

迁移必须保持每一步能独立验证：

1. 先固定 StartupData/InitialHandleTable 与 generational ByteSource/ByteSink ABI，让 Native/WASM 使用同一标准槽；保留 UART 只作为一个临时 terminal sink adapter。
2. 实现有界 ByteChannel、readiness/credit/EOF/BrokenStream，把 PIPE-1 从 capture 文件迁成并发 pipeline；CompletionRecord取代 W-block status。
3. 启动 SYSTEM Terminal Provider，建立单 local InteractiveSeat、TerminalSession、presentation与 input profile；禁止普通应用直接写 raw UART。
4. 实现 HiveBase WorkspaceFocusOperation、one-shot SeatBindingPermit、四类 epoch和切换 fault injection，再把现有 foreground ws polling迁出 shell/应用。
5. 实现 InteractiveProfile、InteractiveShellEntryContract-v1.1、ControllerLease/Handoff/controller-loss恢复；用两个不同 shell package和同 workspace多 session验证兼容性。
6. 最后加入 detach/freeze/shutdown/provider-crash、旧输入重放、输出洪泛、escape滥用、partial pipeline launch和nested handoff极限测试，再根据测量确定 buffer/scrollback/atomic-write等定量默认值。

实现过程中不得为了保留当前 syscall号、W-block布局、固定 PID或 `/tmp/.pipe` 行为而扭曲这些契约；项目无后向兼容义务，迁移完成后应删除旧旁路。
