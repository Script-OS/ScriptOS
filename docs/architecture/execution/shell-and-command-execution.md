# Shell 与命令执行契约（原 §2.22.9）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

> 历史 POC 记录（D54 Shell-app 实现与判定迁移）见 [`archive/shell-app-2026-08-17.md`](../../archive/shell-app-2026-08-17.md)。

## 2.22.9 InteractiveShellEntryContract-v1 与多 shell

assembler 在 AssemblyRevision 的 `InteractiveProfile` 中固定 default `ShellAction`、输入 profile、环境默认值、launcher lifetime policy、detached output policy 和 controller-loss recovery policy。Terminal Provider 不打开 `/bin/shell`，也不根据包名猜 bash/zsh；assembler 按 action/entry contract 选择 exact package revision。

一个实现 `InteractiveShellEntryContract-v1` 的 shell 至少获得：

- StandardInput、StandardOutput、StandardError；
- `TerminalControl(ControllerLease)` 与 `TerminalEvents`；
- WorkingDirectory、Namespace、ProcessSelf；
- assembler 的 action lookup/launch interface；
- 可选的 shell-private config/history safe state、RawKeyEvent source、session inspect 和 background log sink。

contract 规范启动/控制接口，不规范命令语法、提示符、补全、配置文件或 history 格式。bash 风格、zsh 风格或其他 shell 可以共存，只要 adapter/实现满足 contract；不同 shell 的 private safe 数据不会因此互相可读。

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
