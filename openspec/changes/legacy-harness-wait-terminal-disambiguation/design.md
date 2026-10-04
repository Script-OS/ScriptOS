# Design: wait 状态与 child 活跃状态分别判定

macOS `/bin/sh` 在本机对照实验中表现为 Bash。捕获 `USR1` trap 时，阻塞中的 `wait PID` 可返回 `128+SIGUSR1`（本机为 158）；自然 child 也能返回 158。等待结束后再到达的信号因此不能通过退出数字来判断是否超时。

两个 owner 现在都从 shell job table 判断本轮直接 child 是否仍在运行。`USR1` handler 仅在 child 仍被 `jobs -pr` 列为运行中时登记 timeout；自然 wait 完成后的迟到通知不会设置该事件。wait 后的 timeout 收口和 EXIT cleanup 也在 signal 前复查该 job 状态：仍运行时才发终止信号，已经完成时只尝试 wait/reap。由此覆盖自然 wait 返回到 owner 清空 PID 之间的 cleanup 信号窗口。

这是 macOS `/bin/sh` 的 Bash job-control 接口，不把 `jobs -pr` 当成通用 POSIX `sh` 扩展。wait 中断且 child 仍运行时，owner 终止并 wait 本轮 child，再报告 124。完成的自然退出值（包括 158）保持原值；没有增加 creator、进程服务、长期 PID 表或 guest 行为。

专项宿主测试直接从两个生产脚本提取 helper 和 timeout 收口语句，在 `/bin/sh` 下执行可控 child，覆盖自然 158 后迟到 USR1、wait 中断且 child 仍运行、以及 wait 完成后 TERM 触发 EXIT cleanup。原进程归属 change 的八项 wrapper 回归另行执行，覆盖 FIFO 输入、失败重试、真实 watchdog 收口和无关同名进程。真实 `run.sh`/QEMU 未启动；其完整前置检查、argv、guest 和原 task2.1 验收继续沿原项目。
