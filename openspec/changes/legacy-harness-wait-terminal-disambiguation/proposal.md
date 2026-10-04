# 旧 harness 区分 wait 完成与 watchdog 中断

## Why

当前 `normal_retry.sh` 和 `run.sh` 曾用 `TIMED_OUT && status == 128+SIGUSR1` 判断 wait 被 watchdog 中断。但 child 自然返回相同状态也是合法的 wait 结果。若随后收到迟到 USR1，代码会把已完成的退出改为 124，并再次请求 kill 已回收 PID。

原宿主审计的受控 child 返回 158，确认其已被回收后才释放迟到信号观察窗口：wrapper 报告 124 并请求一次旧 PID；原 runner wait 接缝请求 TERM/KILL。信号请求由 adapter 记录并抑制，未证明实际 PID 复用或未知进程被终止。修复后的同值回归保留 158 且零旧 PID signal 请求。见[逐项复审](../poc-to-target-cutover/reviews/20261004-normal-harness-wait-result.md)与[本 change 证据](evidence.md)。

这是一项限定旧工具的 P2 修复，四项任务与回归证据见本 change。原进程归属项目的全局按名终止修复保持其部分实施状态；新问题由其明确的“wait 正常完成后不得再终止旧 PID”约束定位，不代签 NORMAL guest 或 M1 power。

## What Changes

由本轮创建者明确区分 child 完成结果与等待中断/超时事件，完成后不再把该 PID 用作信号目标。迟到通知不能重写已经取得的 child 状态；真实超时仍关闭并回收本轮存活 child，保留 stdin、重试和非零退出语义。

## Capabilities

`skip_specs: true`。修复既有宿主进程生命周期合同，不新增 guest ABI、服务、长期 PID 注册表或关机 owner。

## Impact

限定 `normal_retry.sh` 和 `run.sh` 的 wait/watchdog/清理接缝及其宿主回归。不能用 `kill -0` 或退出数字单独证明仍有可终止的本轮 child。实现需核当前 shell 的 wait/trap/job 行为；端口、日志、镜像隔离、HPA 放置及真正的 QEMU task 2.1 各沿原项目。
