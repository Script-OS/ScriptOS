# 旧 NORMAL harness 进程归属实施证据

## 改动与边界

`verify-normal.sh` 和 `normal_retry.sh` 不再按进程名 `pkill` / `pgrep` 清场。各 wrapper 用私有 FIFO 持有自己的注入器、`run.sh` 和 watchdog，停止后等待本轮 child；`run.sh` 持有自己启动的 QEMU、echo helper、tail、注入器和 timer。交互模式的 QEMU 显式继承原 stdin，默认验证模式保留逐条输入节奏。watchdog 向本轮父脚本报告超时，由父脚本回收本轮 child；已完成的 `wait` 不再因迟到信号重新终止旧 PID。注入器和 watchdog 同时回收当前 `sleep` child。原日志判定、guest 输入命令及 QEMU 非零退出判断未改。

## 宿主验证

- `python3 openspec/changes/legacy-normal-harness-process-ownership/tests/test_process_ownership.py`：**8 passed**。隔离复制原 wrapper，mock `run.sh` 消费 stdin，覆盖成功、child 非零、TERM、失败后重试、watchdog timeout、wait 自然返回后的迟到 USR1；无关同名 QEMU/echo 测试进程持续存活，本轮 run/helper/watchdog sleep PID 与私有 FIFO 全部回收。verify-normal 与 normal_retry 各轮收到 `echo hi` → `rollback main` → `exit` 的原输入顺序。
- `sh -n crates/boot/run.sh crates/boot/verify-normal.sh crates/boot/normal_retry.sh` 与 `git diff --check`：通过。

宿主 mock 仅验证 wrapper 生命周期与输入，不执行真实 `run.sh`、QEMU 或 guest。真实 `run.sh` 的直接 child PID 与全局进程名选择器做了静态核对，不能以此代签 guest 行为。

## 原 NORMAL consumer 复验

早期 `./run.sh interactive-debug` 因缺 boot ELF 停在前置检查，未进入 guest；该失败仍为历史收据。[kernel ELF 与固定 HPA 重叠](../legacy-boot-image-hpa-overlap/evidence.md)随后已独立修复。本轮在 `9b0cbb9c` 源码上，以 stable Rust、`--locked --offline --release` 构建原 boot、kernel、全部 legacy service 和 app，以及宿主 `fatimg`；使用隔离 Cargo target 和原 `crates/boot` 脚本字节副本，独立目录中的固件与 54 份构建工件按原路径装配。镜像逐件字节数和 SHA-256 在[完整收据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-normal-harness-process-ownership/evidence/20261005-normal-guest.zip)的 `build-manifest.json`；原 `run.sh`/`normal_retry.sh` 的 SHA-256 分别为 `e51d7cae…`/`1024c6a2…`，与归档副本完全相同。

运行 `sh normal_retry.sh`；每轮调用原 `./run.sh interactive-debug`，没有删减断言。归档保存 `ps` 捕获的完整 QEMU argv（`qemu-argv.txt`）、原驱动 102 个 literal `printf` 片段构成的 1420 字节输入流（`normal-input.bin`，包含历史上箭头 ESC）、原驱动和 runner 脚本、两轮完整 runner/guest 输出、wrapper 摘要与宿主测试结果。输入文件按驱动源码确定性还原，不声称为 UART 接收端直接抓包。归档 99761 字节，SHA-256 `565264fd42aa6f7f46ce9864e6475139d48f2ef9538c3601d07d0281d3402963`；内嵌 manifest 的 11 个文件逐件读回和哈希核对通过。

第一轮 `run.sh` RC 1：UART 输入在 `grep ell /tmp/note.txt` 丢首字节，guest 实收 `rep ell ...`，原 M8-3 断言正确拒绝。原 retry 驱动没有修改输入或放宽断言，开始第二轮。第二轮 `run.sh`/QEMU **RC 0**，wrapper 输出 `SUCCESS attempt=2`、`DONE`，`sh normal_retry.sh` **RC 0**。完整日志有 `grep ell ... -> 1 matches`、A→B `ws switch 1`、B shell 与命令、B→A `ws switch 0`、两次 `exit` 后的 W2 双 workspace SRST 收口和 F2 OK；原所有 NORMAL 断言由 `run.sh` 执行并通过。本轮未见扇区 2144 I/O 错误，但这不关闭独立的[间歇性 B 块读取分流](../legacy-secondary-workspace-block-regression/proposal.md)。运行后无本轮 QEMU、echo helper 或 retry 子进程残留。

同一工作树重新运行 `tests/test_process_ownership.py`：8/8 通过，涵盖成功、非零、信号、timeout、迟到通知、重试及无关同名进程存活。此结果只验旧 NORMAL harness 的进程归属和原断言，不代签 M1 power、branch tuple、formal Native C5 登录或 `/app`/`/deps`。

本项仅涉及旧验证脚本的进程归属，未改端口、日志命名、产品架构、C6/C7 切换或 M1 power 协议。
