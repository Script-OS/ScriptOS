# wait 终态与 watchdog 判别修复证据

## 实现

两个脚本的 `USR1` trap 现在调用 `watchdog_timeout`。handler 仅在本轮直接 child 仍出现在 `/bin/sh` 的 `jobs -pr` 输出中时登记 timeout。wait 后的 timeout 收口和 EXIT cleanup 都由 `owned_child_is_running` 再检查一次；child 已完成时只 wait/reap，不向保存的旧 PID 发信号。这样自然退出值 158 不再与中断 wait 的 158 混用，已完成 wait 与 PID 清空之间收到 TERM 的路径也不会 kill 旧 PID。

## macOS shell 观察

宿主为 Darwin arm64；`/bin/sh` 运行 Bash `3.2.57(1)-release`，`kill -l USR1` 为 30。受控直接 child 仍运行时，USR1 trap 中断 `wait`，wait 返回 158，目标 child 同时仍列在 `jobs -pr`。自然 `exit 158` 的 wait 已完成后再发送 USR1，目标不在 `jobs -pr`，trap 不置 timeout。代码按 job 状态区分事件，不依赖 158 这个平台数值。

job table 输出按行分隔多个 PID；helper 用换行边界作精确匹配，避免把 watchdog、producer 等其他 job 当成本轮 child。`jobs -pr` 是此 change 的 macOS `/bin/sh` Bash 接口依据，不宣称适用于任意 POSIX shell。

## 回归

`tests/test_wait_terminal.py` 从两个生产脚本读取并执行相同的 `owned_child_is_running`、`watchdog_timeout` 和 wait 后收口/stop 函数，在 `/bin/sh` 下驱动临时 host child：

| 场景 | child / 信号顺序 | 结果 |
|---|---|---|
| 自然同值终态 + 迟到通知 | child 返回 158，wait 返回后 watchdog 发 USR1 | 保留 158；0 次向 child PID 发信号 |
| 真实等待中断 | child 保持运行，watchdog 发 USR1 中断 wait | child 被终止并 wait；结果 124 |
| 自然 wait 后 cleanup 信号 | child 返回 158 并被 wait，随后 TERM 触发 EXIT cleanup | wrapper 退出 143；0 次向 child PID 发信号 |

定向脚本输出：3 个 Python 测试通过；每个场景分别执行 wrapper 和 runner wait seam。原 `legacy-normal-harness-process-ownership/tests/test_process_ownership.py` 八项也全部通过，覆盖 FIFO 命令输入、普通非零返回、失败后重试、timeout 重试/回收、TERM 清理和无关同名 child 存活。该套旧回归使用 mock `run.sh`，不执行真实 runner。

脚本语法检查通过：

```text
/bin/sh -n crates/boot/normal_retry.sh       PASS
/bin/sh -n crates/boot/run.sh                PASS
bash -n crates/boot/normal_retry.sh          PASS
bash -n crates/boot/run.sh                   PASS
```

OpenSpec strict 通过：

```text
openspec validate legacy-harness-wait-terminal-disambiguation --strict --no-interactive
Change 'legacy-harness-wait-terminal-disambiguation' is valid

openspec validate poc-to-target-cutover --strict --no-interactive
Change 'poc-to-target-cutover' is valid
```

未运行 Cargo、QEMU 或真实 `run.sh`。原 NORMAL task2.1 的 boot ELF 前置检查/HPA 阻塞仍归原进程归属和镜像布局项目；本证据不代签 guest、NORMAL 启动链或 M1 power。
