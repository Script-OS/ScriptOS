# 网络 TX completion custody 验证记录

## 实施边界

原[网络审计](../../poc-to-target-cutover/reviews/20261003-network-channel.md)保存了超时后下一帧接受迟到 completion、129 次调用复用 descriptor 0 的错误观察。`VirtioChannel` 现在在 avail 发布前记录单个 pending descriptor 和 used 游标。只有 `used.idx` 恰推进一且该槽 `id` 等于 pending descriptor，`tx_reap` 才消费 completion；否则保留 pending 并进入结果未知。轮询超时同样进入结果未知，后续 `tx_enqueue` 在拷贝或发布 DMA 前返回 `DeviceError`，迟到确认不使旧调用重新成功。`send` 的成功计数只在 exact completion 后推进。

`init` 写 status=0 后读回零，依 [Virtio 1.3 §2.4](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html) 视作 reset 完成；只有队列重新设置并读回 DRIVER_OK 后才清 pending/游标。保留的 `service_net` 在 `DeviceError` 后回复 `ERR_DEVICE`；切往 simulated 不销毁 virtio driver/DMA，切回同一实例也不清除其 pending。没有引入自动重试、descriptor 池或新的服务状态表。

## 已执行

- `CARGO_TARGET_DIR=/tmp/scriptos-network-tx-target CARGO_INCREMENTAL=0 RUSTC="$(rustup which rustc --toolchain stable)" rustup run stable cargo test --locked --offline -p net --lib`：18 passed，0 failed。回归覆盖未确认时阻止第二次入队、超时和迟到 used、129 次重复尝试不改 avail/游标/TX buffer、wrong id、异常 used 距离、16-bit wrap，以及确认 reset 后重新准入。
- 同一专用 target 执行 `rustup run stable cargo check --locked --offline -p sos-services --bin service-net --target riscv64gc-unknown-none-elf`：通过，验证 retained service 消费者编译。
- Rustfmt check、`openspec validate network-tx-completion-custody --strict --no-interactive`、本项 `git diff --check`：通过。独占 Cargo target 清理后确认目录不存在；共享 `target/` 未动。

host 内存/MMIO模型不证明真实 QEMU 异步故障、DMA 停止时刻或 guest reset 运行。设备 status 零读回是按 Virtio 合同选择的复用边界；此项没有释放设备 DMA backing，也没有推进 NET-1/DEV-2/C5 门。RX completion/RTT 与 virtqueue publication 的其它缺陷仍按独立 OpenSpec change 处理。
