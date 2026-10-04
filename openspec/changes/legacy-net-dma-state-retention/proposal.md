# 旧网络服务初始化保留启动 DMA 地址

## Why

网络逐项审计 N16 确认 P2：service_net::rust_main 在 STATE_DMA_HPA=0x4042600c 写入 GO 的 DMA HPA，紧接着清零0x40426000起32字节，将该地址覆盖。初始 simulated 时 virtio 尚未构造，第一次 CMD_SWITCH 到 virtio 就传入读回的0；现有H演示只走初始virtio→simulated，未覆盖该分支。

原始证据见[网络逐项审计](../poc-to-target-cutover/reviews/20261003-network-channel.md)。

## What Changes

在同一状态初始化边界先清旧内容，再保存已接收启动参数；保持 state flags 与 DMA 地址不相互覆盖。virtio 首次构造前拒绝零、未对齐或无法表示 legacy QueuePFN 的 DMA 地址。旧 `service_net` 状态/地址路径及 retained guest 的 simulated-first→virtio 首次切换均已验证，见[证据](evidence.md)。

## Capabilities

`skip_specs: true`。消费现有Channel/设备完成和有界数据面不变量；不建立第二份公共规格权威。

## Impact

拟修改 crates/sos-services/src/bin/service_net.rs 的局部初始化顺序及必要回归。保留当前 fixed-state 布局而不加第二份 DMA 地址、全局 registry、额外 manager 或新的 GO wire；不把 legacy 服务接入正式启动。
