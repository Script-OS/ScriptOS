# 网络 TX 超时后的完成关联与 DMA 保留

## Why

网络逐项审计 N10–N12 确认 P2：tx_reap 仅看 used.idx != used_tx，不读 completed id，也不约束 pending 提交。send 超时已推进 next_tx，下一 send 可把前帧迟到确认当作自身成功。真实未修改 rlib 的 host 观察中，第一次 send 返回 DeviceError，used 仅确认 id0 后第二次 send 返回 Ok；129 次超时且 used.idx 始终为 0，descriptor0 的 payload 已由 0 改成 128。

原始证据见[网络逐项审计](../poc-to-target-cutover/reviews/20261003-network-channel.md)。

## What Changes

沿现有单 in-flight 纪律保留 exact pending descriptor/游标，校验 used 距离和 id 后才能完成当前 send。超时表示已发布帧结果未知，阻止新提交及 descriptor/buffer 复用；不把未知结果当成未发送、自动重试或免费队列槽。只有确认设备 reset/quiesce 后才能清 pending 并重用。本 change 已在保留的 virtio-net 驱动中实施，验证见[结果记录](evidence/results.md)。

## Capabilities

`skip_specs: true`。消费现有Channel/设备完成和有界数据面不变量；不建立第二份公共规格权威。

## Impact

拟修改 crates/net/src/virtio.rs 的 send/tx_enqueue/tx_reap 及必要的 legacy service 错误处理和定向回归；不改变正式 IPC/设备 ABI，不新增网络协议或多 in-flight 引擎。RX 验证与发布顺序分别立项。
