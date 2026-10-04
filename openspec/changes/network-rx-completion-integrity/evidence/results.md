# RX completion 完整性实施证据

## 源码范围和准入顺序

修改 `crates/net/src/virtio.rs` 的 `VirtioChannel` RX 状态与 `rx_reap`：

1. Acquire 后用 `used_idx.wrapping_sub(used_rx)` 计算 16-bit completion 距离。距离须非零且不超过当前已发布描述符数量和 `QUEUE_CAP`。
2. 以原始 u32 读取 used id，只有成功转换到 usize、落在 `0..QUEUE_CAP` 且对应 `rx_published` 为真才准入。绝不先窄化成 u16。
3. used len 必须在 `[NET_HDR_LEN, FRAME_BUF_SIZE]`。因此 payload 计算、输出复制、used 游标、descriptor/avail 重填和指标更新都只发生在完整设备记录与 caller 容量验证后。
4. 合法记录超过 caller 缓冲只返回 `BufferTooSmall`：不复制、不消费，仍可用较大缓冲重试。非法设备记录返回 `DeviceError` 并置 `rx_failed`；后续 reap 和同实例 init 都返回 `DeviceError`。该 POC 没有可证明 DMA 已 quiesce 的 reset receipt，因此不清除设备状态、不重填、不释放 backing，也不允许通过重新 init 恢复。

`service_net::handle_recv` 已分别将 `BufferTooSmall` 映射到 `ERR_BUF_TOO_SMALL`、`DeviceError` 映射到 `ERR_DEVICE`；服务代码未改。`echo.rs` 仅调整现有 primitive 测试夹具，先通过 modeled legacy MMIO 执行 init/publish，保持其 RTT 断言与实现不变。

## 逐项审计基线

[网络逐项审计 N07–N09](../../poc-to-target-cutover/reviews/20261003-network-channel.md)记录旧观察：

- id `65536` 被窄化为 0 并误收；
- id `128` 越过 RX 缓冲池边界，先复制 TX 池标记字节、破坏 RX avail 头并更新指标，之后才 panic；
- len `2049` 超过单 RX descriptor 的 2048B 容量，可能读取相邻槽；
- len 小于 10B virtio header 被错误归类为可通过扩大 caller 缓冲重试的 `BufferTooSmall`。

## 回归结果

新增的 owned-DMA host 单测覆盖：id 65536、id 128、已撤销发布状态的 id 0、len 9、len 2049、used 距离 129、caller buffer 不足、合法 len 10/2048 以及 `used_rx = u16::MAX` 回绕到 0。

每个 malformed case 均断言 `DeviceError`、`rx_failed` 粘滞、used cursor 不变、描述符内容与 avail 发布游标不变、caller 输出保持哨兵值、RX metrics 不变；随后再调用 reap 仍失败。将 `mmio=0` 的同一实例调用 init 也立即返回 `DeviceError`，证明故障态不会触发 reset/队列重配。缓冲不足 case 则保持非故障态，较大缓冲重试成功。合法最大长度读取只访问已准入槽位，游标回绕后正常计量并重填。

- `cargo test --locked --offline -p net --target aarch64-apple-darwin --lib`：25 passed。
- `cargo check --locked --offline -p net --target riscv64gc-unknown-none-elf --lib`：通过。
- OpenSpec strict、rustfmt 与 diff check：通过。

构建命令显式固定 rustup stable `cargo/rustc/rustdoc`，host 与 RV64 均使用独占 `/tmp/scriptos-network-rx-integrity-target`，完成后已清理。

## 证据边界

host 测试以 owned 2 MiB 内存模拟 DMA，写入 modeled used ring，不操作真实 virtio 设备。它验证驱动准入算法、队列错误态和拒绝未经 quiesce 的重新初始化；没有执行 QEMU guest、真实 NIC 故障注入或硬件 DMA closure。DMA backing 由调用者持有，本修正不释放该块，也不声称形成正式 Device lease、DMA teardown receipt、NET-1 或 DEV-2 闭环。
