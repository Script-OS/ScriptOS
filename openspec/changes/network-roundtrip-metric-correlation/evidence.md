# 帧关联时延修复证据

`VirtioChannel` 不再保存 `tx_times` 或用 RX descriptor id 索引 TX 时刻；generic `ChannelMetrics` 只记录收发计数、字节和 elapsed/吞吐。`service-net` 的 `CMD_METRICS` 回复 `[16..24]` 现为 `rx_bytes`，原无身份来源的平均时延数字已移除。`net-test` 和 PM 保留的 echo 场景以完整帧字节匹配唯一发送帧，分别记录 send IPC 调用前与收到完整 RX 后的 `syscall::time()`。两轮 app `RESULT` 包含关联样本数及均值；无关联、重复、歧义或时间倒退不产生样本，空样本通过 `None` 表达，真实零 ticks 为 `Some(0)`。普通 L2 收包不会产生往返样本。

验证：

- `CARGO_TARGET_DIR=/tmp/scriptos-network-rtt-target CARGO_INCREMENTAL=0 cargo test --offline -p net --lib`：23 passed。纯关联测试覆盖重排、无关联、重复、未发送、相同 payload 歧义、空集、零时刻及新一轮槽复用；另通过真实 `SimulatedChannel` send/recv 和 `VirtioChannel` TX/RX 原语加模拟 used ring 分别形成正确样本，后者 RX descriptor 3 与 TX descriptor 0 故意不同。
- `RUSTC="$(rustup which rustc --toolchain stable)" CARGO_TARGET_DIR=/tmp/scriptos-network-rtt-target CARGO_INCREMENTAL=0 cargo check --offline -p sos-services --bin net-test --bin service-pm --bin service-net --target riscv64gc-unknown-none-elf`：通过。完整 guest echo 往返未运行，当前 host used ring 由测试注入，不能代替设备或正式 NET-1 性能接口证据。
- `openspec validate network-roundtrip-metric-correlation --strict --no-interactive`、`git diff --check` 通过；专用 Cargo target 在验证后清理。

该修复不更改普通 L2 帧的 wire，也不将 TX used completion 当作对端收到。吞吐口径及频率的长期接口治理仍归 NET-1。
