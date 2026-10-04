# 旧 NORMAL 验证驱动只管理本轮子进程

## Why

`crates/boot/verify-normal.sh:14–15` 在启动前执行全局 `pkill -f`；`normal_retry.sh:32–39` 在重试及 watchdog 超时后按名称查找并终止 QEMU/echo helper。筛选条件不包含本轮 child 身份，其他验证链或交互会话的同名进程也会成为目标。RUN_ID 和输出前缀没有参与进程归属验证。

旧 POC 在 C6/J3 冻结对照、C7 删除前仍是有效的比较工具。其生命周期缺陷应独立修复，不能靠全局清理“消除 flake”，也不能把其他测试被终止后的结果计入当前 OS 验收。见 [H/I/J/K 审计报告](../poc-to-target-cutover/reviews/20261004-m1-persistence-cutover.md)。

## What Changes

让这两个驱动的启动、重试、timeout 和信号退出只终止并回收本轮创建、仍由本轮持有的子进程。删除按程序名查找/清理未知进程的行为。必要时在原 `run.sh` 接缝补齐它自己启动的 QEMU、echo、tail 及 timer 的归属和回收，使 wrapper 无需越界代管。

原审计与提案阶段未修改脚本。现已完成宿主进程归属改造及隔离回归；原 NORMAL QEMU consumer 仍待实际运行，状态见[实施证据](evidence.md)。

## Capabilities

`skip_specs: true`。落实既有验证工具的进程生命周期，不增加 guest capability、服务、ABI 或关机协议。

## Impact

改动限于 `verify-normal.sh`、`normal_retry.sh` 及必要的 `run.sh` 子进程接缝。保持原 guest 输入、模式、断言和失败退出语义；尤其必须保留 QEMU 的 UART stdin。

端口/日志/镜像隔离、M1 power 协议、C6 完整验收和 C7 旧路径删除分别由既有项目或后续独立债务处理，不混入本项。发现端口占用应报告冲突，不能杀未知 owner。
