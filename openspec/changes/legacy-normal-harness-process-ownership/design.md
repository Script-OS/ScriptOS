# Design: NORMAL harness 的进程归属

## 原接缝与最小闭环

`verify-normal.sh` 提供 stdin 管道，`normal_retry.sh` 增加尝试和 watchdog，真正的 QEMU/echo/tail 在 `run.sh` 内创建。wrapper 持有 watchdog PID，却用全局进程名决定其终止目标；交互 `run.sh` 前台执行 QEMU，不能不理解 POSIX stdin 规则就改成普通后台命令。

实现前重新阅读三层创建/等待/信号路径，明确每个 child 的唯一 owner。优先让原创建者保存仍有效的 child 身份并负责 signal、wait/reap，wrapper 只请求其本轮 child 关闭。若使用进程组，必须证明该组由本轮独立创建且未包含调用终端或其他验证进程；裸进程名、未经归属验证的 PID 文件和遗留 PID 都不是授权。

## 退出与重试

成功、失败、timeout、HUP/INT/TERM 及部分启动失败都结束本轮 helper/watchdog 并等待回收。清理可重复但不能信号已被回收后可能复用的身份。上一轮终止和回收完成后才启动下一轮，watchdog 不得残留并在稍后命中新一轮或别人的 QEMU。

保持原 stdin 管道和 UART 命令注入，保留 guest 日志判定及 child 返回码。未知端口 owner/旧日志不是本轮 child，拒绝或报告冲突；本项不通过引入额外 daemon、兼容模式或更宽的 kill pattern 处理它们。

实现使用本轮私有 FIFO，让 wrapper 的注入器和 `run.sh` 分别成为可等待的直接 child。`run.sh` 显式复制原 stdin 到后台 QEMU；默认验证模式的注入器也使用私有 FIFO。每个创建者记录自身直接 child 的 PID，watchdog 只向创建它的脚本发送超时信号，由该脚本终止并等待未回收的 child。注入器及 watchdog 在当前 `sleep` 被中断时一并回收它，避免只终止外层 shell 后留下睡眠进程。wait 正常完成后的迟到超时信号不得再把已回收 PID 当作终止目标。

## 验证边界

宿主 helper 场景覆盖成功、child 非零、timeout、wrapper 被信号终止和重试；同时运行一个无关、可识别的测试 child，证明其继续存活且没有收到信号。必须核实本轮所有 child 已回收，不能只断言 wrapper 返回。

原 NORMAL 路径的 guest 输入/断言/退出码另以单轮受控 QEMU 复验。测试 mock 只能证明宿主所有权，不能代签 guest 启动、M1 snapshot/rollback 或受控关机。C7 按真实 C6 删除清单退役旧脚本，不能为了保留该修复引入运行时兼容桥。
