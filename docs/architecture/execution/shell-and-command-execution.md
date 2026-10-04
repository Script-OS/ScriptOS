# Shell 与命令执行契约（原 §2.22.9）

> **M1默认shell范围（D139）**：支持word、单/双引号、转义、`$NAME`、pipeline和`<`/`>`/`>>`；builtin仅help/cd/export/exit，其他功能用普通Actions。暂不实现glob、命令替换、作业控制或脚本；下文多shell/handoff为后续目标。pipeline先准备端点，部分启动失败停止已启动成员并close，末stage给默认退出码；Ctrl-C按exact子进程handles停止，不增进程组。退出关闭本次激活后回可信登录。完整交接见[M1应用合同](../lifecycle/m1-runtime-composition.md#9-普通应用shell与关机交接)。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.22.9 InteractiveShellEntryContract-v1.1 与多 shell

assembler 在 AssemblyRevision 的 `InteractiveProfile` 中固定 default `ShellAction`、输入 profile、环境默认值、launcher lifetime policy、detached output policy 和 controller-loss recovery policy。Terminal Provider 不打开 `/bin/shell`，也不根据包名猜 bash/zsh；assembler 按 action/entry contract 选择 exact package revision。

一个实现 `InteractiveShellEntryContract-v1.1` 的 shell 至少获得：

- StandardInput、StandardOutput、StandardError；
- `TerminalControl(ControllerLease)` 与 `TerminalEvents`；
- WorkingDirectory、Namespace、ProcessSelf；
- assembler 的 action lookup/launch interface；
- 可选的 shell-private config/history safe state、RawKeyEvent source、session inspect 和 background log sink。

shell 启动后不能只靠“进程已 Live”取得物理输入。它必须先校验 StartupData、InitialHandleTable
的 ABI、必需 slot/type/interface revision 和自身可观察的 TerminalSession/WorkspaceGeneration，
再以 typed `ControllerLease` 调用最小
`ControllerReady(ControllerLease, StartupDataDigest)`。UserId 不从 StartupData、环境变量或
payload 读取：Terminal Provider 在消费 ready 时联合核验内核密封的 caller context、exact
TerminalSession 的 `(UserId, WorkspaceGeneration)` binding 和 current ControllerEpoch。该操作只
证明当前 controller 已能处理 terminal control，不授予 workspace focus、额外身份或资源权限。
provider 观察到 exact ready fact 后才可按 §2.25.11 把 trusted local seat attach 到 session；在
此之前 session 保持 detached，shell input 不 ready。

contract 规范启动/控制接口，不规范命令语法、提示符、补全、配置文件或 history 格式。bash 风格、zsh 风格或其他 shell 可以共存，只要 adapter/实现满足 contract；不同 shell 的 private safe 数据不会因此互相可读。

shell 内部可以借鉴传统 shell 的 `prompt -> read -> parse -> expand -> resolve -> launch ->
wait/continue` 分层，但每层都必须服从 ScriptOS 的显式对象边界：

- parser 只产生命令、参数、重定向和 pipeline 的语法结果，不按路径猜测包身份，也不把
  输入文本当 capability；
- 环境展开只读取启动时授予的 EnvView 与 shell 自己的 session overlay，`export` 产生新
  env revision，不修改其他进程或 workspace 的 ambient 全局表；
- 外部命令解析通过 assembler 的 action lookup 得到 exact ActionHandle；`/bin` 只是当前
  AssemblyRevision 的只读可检视投影，shell 不能修改它，也不能直接从 `/app`/`/deps`
  选择可执行 bytes；
- redirection 与 pipeline 通过显式 ByteSource/ByteSink/ByteChannel handles 进入
  LaunchOperation。创建或截断文件已经发生时，后续 launch 失败必须报告部分 effect，不能
  假装整个操作从未发生；
- 内建命令只处理必须修改 shell 自身状态或 controller 的操作，例如 cwd、env overlay、
  job/controller handoff 和退出。普通系统功能仍通过 typed service/action 调用，不因做成
  builtin 获得额外 authority；
- history、补全缓存和 shell-private 配置进入该 shell package 的 safe state；history 不得
  记录 trusted login secret、SecretBuffer、不可展示 handle 或被策略标记为 sensitive 的
  参数；
- parse、resolve、launch、wait 和 child failure 都返回结构化结果。空输出、`NotFound`、
  `PermissionDenied`、`DependencyUnavailable` 与 child 非零完成状态不能互相折叠。

这套结构吸收的是 REPL、内建/外部命令分离、环境展开、history、管道与错误处理的通用经验，
不继承固定 shell PID、getchar 专用 syscall、PM 路径 exec、共享 W-block argv/status、
`/tmp` 文件模拟 pipe 或生产服务中的 VERIFY 分支。当前 POC 中仍存在这些机制时，它们只构成
SHELL-1/STREAM-1/TERM-1 的删除清单。

每个 TerminalSession 同时至多一个有效 `ControllerLease`。要在同一 workspace 并行运行多个独立 shell，应创建多个 TerminalSession；每个 session 有自己的 input/output/presentation/controller/foreground 状态。要在同一 session 启动嵌套 shell或替换当前 shell，必须走：

```text
ControllerHandoffPrepared
  -> TargetShellReady
  -> ControllerHandoffCommitted(ControllerEpoch + 1)
  -> OldControllerWaiting(HandoffCompletionHandle)
  -> TargetRelinquishedOrExited
  -> PreviousControllerRestored | AssemblerFallback
```

target shell 先按 exact ProcessId/generation 和 EntryContract 启动但不获得 controller；其 startup/terminal handles 校验且报告 ready 后，old controller提交一次性 handoff。commit 推进 ControllerEpoch，使 old lease 当场失效，新 shell获得新 lease；old shell只能等待 HandoffCompletionHandle，不能与 child 同时读 input 或改 foreground。target exit/relinquish 后，只有 exact previous process generation 仍存活时才能发新 epoch lease返还；否则 assembler 按 InteractiveProfile 启动 fallback controller。handoff depth、pending handles 与恢复栈有界，循环/超限返回结构化错误，不能用无限嵌套耗尽 provider。

TerminalSession 的寿命长于 shell。controller 进程 D90/fault 时，provider撤销 lease并进入 `ControllerMissing`，停止/有界拒绝新的 interactive input，向 assembler发布 `ControllerLost(SessionId, ControllerEpoch, cause)`；assembler 决定启动哪个 replacement shell，成功后获得新 ControllerEpoch。Terminal Provider 不自行启动包。若旧 shell死时仍有 foreground child，provider不把 controller偷偷交给 child也不替它选生死；`BoundToLauncher` child 按 launcher/D90策略停止，Detached/AssemblyManaged 则继续但没有交互输入，直到 assembler建立合法 controller/foreground binding。

ControllerLease 只管理自己的 TerminalSession。它不包含 WorkspaceFocusControl、InteractiveSeat 所有权、其他 session inspect、用户完整 DataGrant 或 provider debug right；恶意 shell不能通过 delegate controller lease 获得切 workspace 或窃听其他会话的能力。

M1 的普通 `exit` 结束当前唯一用户激活而不是关闭机器：controller relinquish/进程退出使
Terminal Provider 禁止输入并撤销 session endpoints，assembler 停止 `BoundToLauncher` 子项、
关闭本次认证session/env overlay；Terminal的login-control恢复trusted login presentation，assembler不采集新的秘密。`shutdown` 必须走独立的
MachineShutdownOperation。后续存在多个 workspace/session 时，`exit` 仅关闭当前 TerminalSession，
`logout` 才撤销可用于跨 workspace 重新 admission 的认证会话；两者在 M1 不预建空壳 API。

直接 RPC 命令是 D71 保留的长期目标（2026-09-07 用户确认）：shell 经 assembler 解析的 Action
可以直接调用已绑定 provider 的 typed operation，无需包装二进制。M1 先验收 package entrypoint
启动轨；直接 RPC 的参数、标准流、取消与 completion 契约后续与 assembler 一起设计，不借 shell
builtin 绕过授权。完整边界见 `architecture/foundations/authority-and-trust.md`。
