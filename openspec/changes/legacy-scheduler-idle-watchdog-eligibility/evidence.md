# 旧 HS watchdog idle 资格修复证据（2026-10-04）

## 机制

原 `sched::QueueSnapshot::capture` 与 `is_valid_pick` 都要求 guest live 且 `!idle`。本次仅修同一 `sched.rs` 的 `apply_starve`：非选中的 Ready guest 只有 `!idle` 才累计并可强制选取；idle、Dead/Done 与不处于 Ready 的 guest 清除旧 skip。`idle_disarm` 同步归零，rearm 后从新的连续等待期计数。普通 RR/前台 pick、64 次阈值、诊断与 state transition 保持原 owner。

## 实际验证

| 命令 | 结果和范围 |
| --- | --- |
| `rustc --edition 2021 --test openspec/changes/legacy-scheduler-idle-watchdog-eligibility/tests/observe.rs -o /tmp/scriptos-sched-idle-tests`；`/tmp/scriptos-sched-idle-tests --test-threads=1` | 13 passed：原完整 `sched.rs` 的 10 个 RR/前台测试，加 3 个调用原 `rotate_to_next` 的 host 接缝测试。 |
| `RUSTC=<rustup-stable-rustc> cargo check -p hivebase --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-sched-rv-target --quiet` | RC0，旧 HS crate 的 RV64 检查。 |
| `RUSTC=<rustup-stable-rustc> cargo build -p hivebase --lib --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-sched-rv-target --quiet` | RC0，RV64 rlib 实际构建。 |

host 接缝使用单 owner 的 context/workspace fixture，原 `sched.rs` 以相对路径原样编译。测试覆盖超过两倍阈值的 idle guest 仍为 Ready 且 skip=0、带旧 credit 的 disarm→rearm 在第 64 次新等待被合法强制选取、Dead/Done 旧 credit 清零且不复活。它不运行 CSR/SBI、真实 guest 或 UART 唤醒；现有 VERIFY/NORMAL guest 尚不调用 idle hook。没有把本机制测试作为正式 M1 idle/多 hart 验收。原审计的错误现状断言保留为历史输入，不作为修复 PASS。

专属 RV64 target 和临时 host test binary 在验证后清理。原宿主观察与其证据仍见[审计报告](../poc-to-target-cutover/reviews/20261004-hs-rotation-rpc.md)。
