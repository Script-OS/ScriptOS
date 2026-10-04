# 设计边界

完整复核 init/refill_rx_all、fill_rx_desc、rx_avail_push、rx_reap、recv 和旧 service handle_recv。对 negotiated legacy direct-descriptor profile 验证原始 id 和 length 后再计算地址；used.idx 的 wrapping distance 必须不超过实际已发布 outstanding 数，不能把任意非零差当作一条可信完成。复用既有槽状态/有界数组，不引入公开 receipt、通用 parser 或第二个队列 owner。

BufferTooSmall 只表示已验证帧大于 caller buffer，保持 cursor、payload 和 metrics；坏设备记录不是可通过更大 buffer 重试的帧。错误后沿单一驱动状态阻断继续使用并保留 backing，只有确认 reset/quiesce 后才能再初始化或释放。不能仅清数组就假定设备停 DMA。TX timeout 的状态机与发布屏障分别由独立 change 持有。

host 观察链接未修改 rlib，使用 owned 2MiB backing 和 modeled legacy MMIO 完成真实 init/prefill；它验证算法后果，不是实际设备、guest 或正式 File/BufferHandle consumer。id=128 的 panic 已被 host 捕获，但它发生在修改状态之后，不能当成安全拒绝。

已实施的 RX 队列在 `VirtioChannel` 内保存已发布槽位及失败状态。每次 reap 先校验 16-bit used 距离不超过当前已发布数，再以完整 u32 校验 id 范围和发布状态，并校验 len 在 `[NET_HDR_LEN, FRAME_BUF_SIZE]`。只有全部设备记录检查通过后才检查 caller 容量及读取帧。设备记录错误进入粘滞失败态；因当前旧驱动没有可证明 DMA quiesce 的 reset receipt，同实例 `init` 也拒绝，DMA backing 保留。caller 缓冲不足则维持可重试的 `BufferTooSmall`，不推进状态。

host 测试使用 owned DMA 与 modeled MMIO/used ring，覆盖有效边界、wrap、畸形 id/len/distance、失败前后状态和失败态 init 拒绝。它不代表真实 NIC 注入、guest 中断行为或 teardown receipt；NET-1/DEV-2 与用户运行门保持各自范围。
