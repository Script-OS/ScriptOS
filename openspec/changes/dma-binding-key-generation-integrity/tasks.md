## 1. Device DMA key 修正（已实施；证据边界见 evidence）

- [x] 1.1 核对 §3.3、Device/pin/composite/transport 周边代码，固定 key 准入、纯本地 abort、uncertain commit、terminal 与 generation 更替的原 owner/消费点。
- [x] 1.2 在既有 Device authority 修正代内严格递增及同 key 全等，保留 exact replay；新冲突在首个 HS effect 前拒绝，并关闭新的 pin-use reservation。
- [x] 1.3 定向验证第二 pin 的同/低 key 拒绝且 HS effect 为零、更高 key、同 key Prepared/Live/reply-loss 恢复、字段漂移、terminal/recycle、代际隔离与耗尽；保留既有 custody/direction/no-IOMMU tests。
- [x] 1.4 核对最小 diff、OpenSpec/链接与相应正式构建门，明确 host/cross/guest 证据；不改变 ABI、预算、MM profile 发布或原 task VERIFIED/C5 apply。
