# 网络 RX 完成记录的范围与身份完整性

## Why

网络逐项审计 N07–N09 确认 P2：VirtioChannel::rx_reap 将设备返回的 32-bit id 先缩窄为 u16，且未校验 descriptor 范围、单缓冲长度和 used 游标距离。隔离 host 观察中，id=65536 被当作 0 成功；id=128 先复制 TX 池字节、破坏 RX avail 头并更新指标，再 panic；len=2049 复制了 descriptor 0 之外的下一 RX 槽字节。长度不足 10-byte header 则被误报为可通过扩大 caller 缓冲修复的 BufferTooSmall。

原始证据见[网络逐项审计](../poc-to-target-cutover/reviews/20261003-network-channel.md)。

## What Changes

在读 payload 或改变 cursor/descriptor/metrics 前，保留并校验完整 id、已发布 RX 槽及 completion 距离，要求 NET_HDR_LEN <= len <= 当前 descriptor capacity。真正 caller 缓冲不足继续保留帧以供重试；malformed device completion 使用现有 DeviceError 并停止不确定队列的继续消费/重填。拒绝不得读取相邻槽、panic 或部分提交。实现和验证见[结果记录](evidence/results.md)。

## Capabilities

`skip_specs: true`。消费现有Channel/设备完成和有界数据面不变量；不建立第二份公共规格权威。

## Impact

拟修改 crates/net/src/virtio.rs 的既有接收回收与内部状态及定向 host 回归。当前仅为 legacy POC；未证明普通用户或网络包可直接控制 used ring。typed endpoint、Device lease、正式 DMA teardown 仍归 NET-1/DEV-2。
