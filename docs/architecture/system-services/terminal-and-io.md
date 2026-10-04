# 标准流、ByteChannel 与终端输入输出（原 §2.22.2–3、§2.22.7–8）

> **M1部署（D139）**：UART driver与Terminal是SYSTEM普通服务，物理设备和seat分别持有。默认Terminal内部login-control发布交互门、组织typed激活；秘密Move到Credential后本地不保留。Terminal与normal shell经本机typed通道交接，单seat/session，ControllerReady后才attach。详见[M1登录合同](../lifecycle/m1-runtime-composition.md#6-默认登录secretbuffer与会话)。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.22.2 ByteSource、ByteSink 与匿名 ByteChannel

标准流只需要两个最小接口：

```text
ByteSourceHandle: Read / PollReadable / Close
ByteSinkHandle:   Write / Flush / PollWritable / Close
```

两者都是 generational typed handle，read/write 通过 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.21 `WaitSource` 暴露 readiness。Native ABI v10 的匿名 ByteChannel v1 使用唯一的[caller-local range 读写 wire](../../interfaces/service-protocols/byte-stream-v1.0.md)：一次请求只复制当前 credit/数据允许的有界前缀，不存在额外 inline 或 `BufferHandle` 附件形状。接口实现可以来自 terminal、匿名 channel、文件、日志或受控 adapter，但调用者不能根据裸地址、PID 或文件路径冒充 endpoint。

每个 sink 还公开两项不可伪造的能力属性，而不是让程序从路径猜测：

- `DeliveryClass = LosslessStream | PresentationStream`：匿名 pipe 和文件是 lossless 数据通路；terminal 是 presentation 通路，字节被 terminal state machine 消费后，其旧 scrollback 可以按明确规则截断。
- `DurabilityClass = Volatile | Flushable | DurableReceiptCapable`：`Flush` 只表示该 provider 定义的缓冲边界已经完成，不自动等于持久介质落盘。只有持久 store 返回的 durable receipt 才能参与 D99 clean shutdown 或业务事务证明。

匿名 `ByteChannel` 由内核/IPC 机制层维护 source/sink endpoint、generation、bounded credit、readiness sequence 与 close 事实，字节本身可以经 bounded ring/buffer data plane 传送。它不解释文本、编码、换行、terminal escape 或 shell 语法。正式语义是：

- 同一 writer 的字节顺序保持；多个 writer 共享 sink 时只保证每个 writer 的程序顺序，以及不超过公开 `AtomicWriteLimit` 的单次 write 不被其他 writer 拆入。跨 writer 的业务顺序必须由上层协议定义。
- write 允许 partial result；credit 耗尽时返回 `WouldBlock` 或经 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.21 等待，禁止无界内核缓存。读端同样必须处理 partial read。
- 最后一个 writer handle 关闭且已接受的 buffered bytes 被读尽后，reader 才观察 EOF。session detach、workspace background、一个 writer 退出或暂时没有数据都不是 EOF。
- 所有 reader 关闭后，后续 write 返回 `BrokenStream`；ScriptOS 不用 `SIGPIPE` 隐式杀进程。D90 关闭进程持有的 endpoint attachment，参与 launch 的 shell与 assembler 也必须丢弃自己的多余副本，否则 EOF 会被泄漏的 writer handle 永久推迟。
- channel 容量、buffer pages、等待 registration 和复制/映射成本计入 origin workspace/process；SYSTEM reserve 不得用来吞掉普通应用的无限输出。

## 2.22.3 重定向、真实 pipeline 与完成事实

文件服务为已授权文件对象提供同一个 ByteSource/ByteSink 契约，因此 `<`、`>`、`>>` 和 stderr 重定向只是在 LaunchOperation 中选择 exact initial handle。shell 可以请求只授予某个目标文件的 sink，而不是把整个目录 DataGrant 交给子进程。create/truncate 在 child `StartCommit` 前完成时已经是用户可见文件 effect；当前不伪称它与进程启动构成一个跨 VFS/PM 事务，失败时 shell 必须报告“重定向已创建/截断但进程未启动”。

`p0 | p1 | ... | pn` 的正式执行路径是：

1. shell 通过 assembler action lookup 把每个命令解析为绑定 exact AssemblyRevision 的 ActionHandle；
2. 建立 `n` 个有界 ByteChannel，把相邻 stage 的 sink/source 逐槽放入各自 InitialHandleTable；
3. shell 把 pipeline topology 与已有 handles 作为请求交给 assembler；assembler 为每个 stage 独立固定 namespace、load plan、CAP 与 stream bindings并编排 LaunchOperation，PM 发起已批准的进程创建，内核机械安装 lifecycle/handle attachments；
4. assembler 在不要求所有进程“同时一条指令启动”的前提下连续推进 StartCommit，使所有已提交 stage 并发运行；shell 立即关闭自己不再需要的 channel 副本；
5. shell 通过 exact ProcessHandle/CompletionRecord 等待每个 stage，并按 shell 自身策略计算 pipeline status。

中间 stage 启动失败时，尚未提交的 launch 全部 abort；已经提交的 stage 由 shell持有的 ProcessHandle 请求停止，所有多余 endpoint 都要关闭，使 reader 获得 EOF、writer 获得 BrokenStream，而不是永久挂起。这里不新增“原子进程组”：一次 pipeline 的 ProcessHandle 集合由 shell 在用户态持有，Ctrl-C/stop 对集合中的 exact generation 逐一发起，任何失败都返回结构化结果。

普通 child completion 来自 D90 `CompletionRecord`，至少绑定 exact ProcessId/generation、ExitKind、ApplicationStatus、termination cause 和单调时间；PM 不再把“最后退出码”写入 shell 的固定共享 W-block。pipeline 采用最后 stage、pipefail 或自定义聚合规则都属于 shell policy，不能反向改变 PM 的死亡事实。

LaunchOperation 的进程生存关系使用 `LifetimePolicy = BoundToLauncher | Detached | AssemblyManaged`：前台命令通常 BoundToLauncher，显式后台任务可 Detached，服务由 AssemblyManaged。初期不实现 POSIX session/process group/job-control signal。只有出现“任务必须跨 shell crash/reattach 存活，并要求组级 freeze、原子预算或组级授权”的真实需求时，才允许另立 `ExecutionScope` ADR；不能先复制 Unix process group 再寻找用途。

## 2.22.7 输入、terminal profile 与控制事件

物理输入在可信采集边界被组成有界 `InputBatch` 并盖章：

```text
InputBatch {
  SeatId + generation,
  FocusEpoch,
  SeatBindingEpoch,
  InputSequence,
  payload
}
```

Terminal Provider 只能把 batch 投递到其 epoch 指定的 session。FocusCommit 前已经被旧 TerminalSession 接受的 batch 仍属于旧 session；commit 时还停留在 seat/adapter ingress、尚未归属 session 的旧 batch 必须丢弃并产生 sequence gap/`InputInterruptedByDetach`。两类都绝不能重标成新 epoch 给 B。粘贴、IME composition 与其他多事件输入使用同一批次/transaction epoch，切换中未完成的组合被取消或留给旧 session，不能前半段到 A、后半段到 B。key-repeat 状态在 focus commit 清除；commit 后只有新采集事件可以建立新 repeat。

detach 后，session 的 terminal input read 保持 pending/not-ready并收到 `SeatDetached` 控制事件，不返回 EOF，也不缓存“物理 seat 后来输入给别的 workspace”的按键。显式关闭 TerminalSession/ByteSource 或 provider death 才能产生 EOF/SessionLost。输入队列和 incomplete batch 均有界、计入目标 workspace；普通应用不能通过不读取 stdin 消耗 SYSTEM reserve。

安全审计默认只记录 focus/handoff operation、handle subject、epoch、sequence gap、截断与拒绝原因，不记录原始按键、粘贴内容、屏幕字节或 shell命令。provider 释放 input batch、关闭 session或复用缓冲区前必须 scrub；调试/crash dump 也不得把其他 workspace 的 input/presentation 暴露给普通用户。确需会话录制时必须是用户可见、独立授权且有明确 owner/retention 的 lossless sink，不能借普通系统审计静默开启。

TerminalSession 至少支持两种输入 profile：

- `CookedUtf8Lines`：provider 形成有界 UTF-8 line/编辑结果，适合最小 shell；
- `RawKeyEvents`：向 controller 提供规范化 key/text/resize/focus event，行编辑和快捷键由 shell实现。

这是 typed profile，不是把 Linux `termios` 搬入内核。TerminalControl 的 rights 还必须区分 session controller 与 foreground-scoped profile/query：只有 ControllerLease holder 能建立 ForegroundBinding、切换 session 默认 profile或发起 handoff；全屏/交互 child 可以获得绑定 exact TerminalSession/ProcessId/ForegroundEpoch 的受限 control handle，用于请求 raw events、查询 geometry或订阅 resize，但不能 rebind foreground、取得 seat/focus权或把 control再委托给任意进程。foreground变更后，该受限 handle 自动失效/降为 NotForeground。

`Ctrl-C` 等组合键先成为 `InterruptRequested` terminal event 交给当前 shell controller；shell 再对自己持有的 exact foreground ProcessHandles 发 `RequestStop`。ScriptOS 当前没有异步 signal 注入，也不能让 terminal provider 按裸 PID 杀进程。用户请求输入结束也必须是显式的 `EndOfInputRequested(ForegroundEpoch)`：在 cooked profile 中，它只结束当前 foreground input view或由 shell解释为空行退出，不能关闭整个 TerminalSession；detach、background和临时无输入永远不冒充 EOF。resize/focus变化同样以带 GeometryRevision/epoch 的 typed event通知，不使用 signal。

## 2.22.8 输出、presentation、scrollback 与 escape 安全

TerminalSession 为接受的 presentation output 分配单调 `OutputSequence`，更新 `ScreenRevision`，并维护：

```text
PresentationState {
  ScreenRevision,
  GeometryRevision,
  LastAppliedOutputSequence,
  BoundedScrollback,
  TruncatedBeforeSequence?
}
```

detach 不改变 output sink 指向。后台 A 的输出继续进入 A 的 session，不能穿到当前 B 的物理显示；重新 attach A 时，provider先按当前 geometry/capabilities 渲染 screen snapshot，再给出显式 truncation marker 和可用 output delta。UART adapter 无法重建像素屏幕时，也必须输出带 SessionId/epoch 的分隔/replay，不能把多个 workspace 的字节静默混成一个可信 transcript。

presentation history 是有界的：provider 可以在已经把字节应用到 current screen state 后丢弃最旧 scrollback，并设置 `TruncatedBeforeSequence`；current presentation、截断事实和 sequence 不能一起被静默丢掉。如果 provider 连 current state/ingress 都处理不动，必须对 writer施加 ByteSink backpressure，不能无限吃内存。terminal 输出的 CPU、内存和 history quota 计入产生输出的 workspace/package；高信任 provider 身份不能洗白费用。

普通 stdout 是不可信 presentation data。escape parser 必须限制控制序列长度、参数数、嵌套/字符串缓冲和解析 CPU；未知或超限序列按可显示替代/拒绝处理。OSC clipboard、hyperlink、文件打开、通知、字体/窗口控制等危险功能必须有独立 terminal capability 与用户授权，绝不能因为程序打印一段字节就得到 DataGrant 或修改宿主。SYSTEM trusted overlay、鉴权提示、recovery UI 和 audit console 使用与 workspace presentation 可辨识且不可覆盖的通道；普通应用不能用清屏、光标定位或同色文本伪造其来源。

需要完整、可追责、跨 detach/provider crash 保存的输出必须显式写 `LosslessStream` 文件或日志 sink。terminal scrollback 不是 audit log、构建产物仓库或事务记录。D59 的 emergency/raw UART 只服务 kernel/HiveBase panic 与最小诊断，和用户 terminal stdout 完全分离。
