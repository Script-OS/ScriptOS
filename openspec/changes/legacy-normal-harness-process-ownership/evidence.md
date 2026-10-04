# 旧 NORMAL harness 进程归属实施证据

## 改动与边界

`verify-normal.sh` 和 `normal_retry.sh` 不再按进程名 `pkill` / `pgrep` 清场。各 wrapper 用私有 FIFO 持有自己的注入器、`run.sh` 和 watchdog，停止后等待本轮 child；`run.sh` 持有自己启动的 QEMU、echo helper、tail、注入器和 timer。交互模式的 QEMU 显式继承原 stdin，默认验证模式保留逐条输入节奏。watchdog 向本轮父脚本报告超时，由父脚本回收本轮 child；已完成的 `wait` 不再因迟到信号重新终止旧 PID。注入器和 watchdog 同时回收当前 `sleep` child。原日志判定、guest 输入命令及 QEMU 非零退出判断未改。

## 宿主验证

- `python3 openspec/changes/legacy-normal-harness-process-ownership/tests/test_process_ownership.py`：**8 passed**。隔离复制原 wrapper，mock `run.sh` 消费 stdin，覆盖成功、child 非零、TERM、失败后重试、watchdog timeout、wait 自然返回后的迟到 USR1；无关同名 QEMU/echo 测试进程持续存活，本轮 run/helper/watchdog sleep PID 与私有 FIFO 全部回收。verify-normal 与 normal_retry 各轮收到 `echo hi` → `rollback main` → `exit` 的原输入顺序。
- `sh -n crates/boot/run.sh crates/boot/verify-normal.sh crates/boot/normal_retry.sh` 与 `git diff --check`：通过。

宿主 mock 仅验证 wrapper 生命周期与输入，不执行真实 `run.sh`、QEMU 或 guest。真实 `run.sh` 的直接 child PID 与全局进程名选择器做了静态核对，不能以此代签 guest 行为。

## 原 NORMAL consumer 复验状态

在 `crates/boot` 执行原命令 `./run.sh interactive-debug`，前置检查返回 **RC 1**：缺少 `../../target/riscv64gc-unknown-none-elf/release/boot` ELF，因此未构造 QEMU argv，也未进入 guest 或断言阶段。当前构建目录还缺多项 service/app 镜像；即使补齐产物，已记录的[kernel ELF 与固定 HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md)仍阻断可靠启动。本项任务 2.1 保持未完成；不能把上述宿主测试或失败的 preflight 计为原 NORMAL 验收。待启动链另项修复与产物齐备后，用单轮原 consumer 保存实际 argv、输入、RC 和断言结果。

本项仅涉及旧验证脚本的进程归属，未改端口、日志命名、产品架构、C6/C7 切换或 M1 power 协议。
