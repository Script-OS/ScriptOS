# 旧 VERIFY SRST terminal guest 再进入修复证据

## 原 owner 与修复

`run_rotation` 在 SRST 分支先解除当前 guest 的 deadline，再将其标为 `Done`。原 VERIFY 再次 SRST 的 `rotate_to_next(current).unwrap_or(current)` 把“没有可运行后继”的 `None` 错当成“继续当前 guest”，导致下一轮请求进入 `Done`。现改为只在 `Some(next)` 时继续；`None` 先调用既有 `close_out_all`，再离开循环，沿原 SBI reset 尾段收口。不改变 `sched::rotate_to_next` 的 live current `None` 语义，timer/STIP 分支仍可继续单个 Running guest。原先记录进入 `Done` 的[审计观察](../poc-to-target-cutover/reviews/20261004-hs-terminal-rotation.md)是修复前证据，不再作为通过断言。

## 验证

- [`tests/run.py`](tests/run.py) 从当前 `context.rs` 提取完整 `GuestState` enum/impl，从当前 `lib.rs` 提取 `run_rotation`、`close_out_all`、`reprogram_timer` 原函数，并 `#[path]` 导入当前完整 `sched.rs`。临时 host adapter 编译后，**10 项原调度测试和 7 项独立进程轮转场景全部通过**：A 首次 SRST 创建 WB，WB 再次 SRST 后只有两次 live entry、一次 stop/reset、没有 `Done` 再进入；Ready successor 仍被选择；普通 termination、NORMAL SRST、单 live timer/STIP 与 B_READY 五点窗口保持原出口。
- `RUSTC="$(rustup which rustc --toolchain stable)" CARGO_INCREMENTAL=0 "$(rustup which cargo --toolchain stable)" build --locked --offline -p hivebase --lib --release --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-srst-target --quiet`：**RC 0**。第一次直接使用环境默认 `cargo/rustc` 因缺少该目标的 `core` 返回 E0463；改用已安装目标的 rustup stable toolchain 后构建成功。现有未使用项告警不涉及本修复。随后 `cargo clean --target-dir /tmp/scriptos-srst-target` 删除专属产物267项、45.7MiB。

宿主 adapter 的 trap、guest、CSR 和 SBI reset 是模型，`Stop::Halted` 只表示沿原函数到达 reset 尾段。当前原 NORMAL 启动命令仍在缺少 boot ELF 的 preflight 返回1；另有独立[kernel ELF/HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md)，因此未执行真实 guest SRST，不把宿主测试代签整机或正式 ResetCommit。该客观限制不改变本项限定旧 caller 的修复与 RV64 编译结果。
