# 网络 virtqueue 的发布、观察与通知顺序

## Why

网络逐项审计 N13–N15 确认 P2：TX 先写 avail.idx 后才 Release；RX refill 的 idx 前没有发布屏障；TX/RX 在读取 used.idx 前执行 Acquire，观察到设备推进后没有对应 acquire。RX 回收后更新 avail 却不 kick，recv/poll/旧 service 均未补通知。flags=0 的隔离 host 观察中，avail.idx 从128到129，QueueNotify 的 sentinel 在 recv/poll 后仍未改变。

原始证据见[网络逐项审计](../poc-to-target-cutover/reviews/20261003-network-channel.md)。

## What Changes

修正既有 legacy split-ring 发布链：descriptor/entry 在 idx 前可见；确认新的 used.idx 后再读取完成 metadata/payload；idx 发布到通知的 adapter 明确设备可见顺序。对未协商 event-index 的 profile，RX 重填后按 used.flags 通知设备，不依赖设备永久主动扫描。源码修正已实施；目标指令、host mock 与 guest 边界见 [evidence](evidence.md)。

## Capabilities

`skip_specs: true`。消费现有Channel/设备完成和有界数据面不变量；不建立第二份公共规格权威。

## Impact

拟修改 crates/net/src/virtio.rs 的已有 ring/MMIO 边界及验证，必要时核对旧 service 维护调用点。消费 VirtIO split-ring 既定顺序，不新建 public fence framework、现代/legacy 兼容驱动、typed device owner 或网络协议。已有 block-dma-mmio-ordering-integrity 保持独立 block 范围。
