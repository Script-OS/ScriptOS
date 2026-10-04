# Device generation 内 DMA binding key 完整性

## Why

[`device-and-resource.md` §3.3](../../../docs/architecture/system-services/device-and-resource.md)规定 `BindDma.binding_key` 非零、在当前 Device generation 内严格递增；同 key 的 Buffer/pin/window/direction 必须全等重试，字段漂移返回 `StalePermit`，attachment terminal 后旧 key 也不得复活。

当前 `DmaPinAuthority::preflight_device_use` 只比较单个 pin 的 use，`DeviceAuthority::prepare_dma` 只查找相同 pin 的 attachment。Device record 具有 MMIO mapping floor，却没有对应的 DMA key 代内约束。Native 路由的 Binding journal 只约束未完成的同一 transport operation；HiveBase 消费 mapping operation，不持有 VU binding key，不能补足这项检查。

独立 test-only 观察先保留原 Native host fixture 的 key55 成功及 reply-loss 恢复，再给同 Device 的另一个合法 live pin 分别请求 key55、key54：两者都获准预留不同 attachment。第二次没有调用 HS bind。这个结果证明本地准入偏差；fixture 的第二个 pin 来自受信 host 工厂，不证明当前 C4 单 profile 发布门或普通应用可以获得两个 pin，也不证明设备已实施第二次 DMA。

## What Changes

立项修正既有 Device authority 的 generation 内 key 准入与 replay 身份，保持首个 HS effect 前拒绝冲突。精确 Prepared/Live/回复丢失恢复继续复用原 attachment、operation 和结果；合法的新绑定必须使用更高 key，terminal/recycle 后保留同 generation 的拒绝依据。

本项已在原 Device authority 和 pin-use/composite 路径实施；host 回归与 RV64 formal 构建见[证据](evidence.md)。权威规格未改，不开放 C5 apply。

## Capabilities

`skip_specs: true`。消费已经确定的 §3.3 合同，不复制规格或新增公共 ABI、manager、服务与物理授权实体。

## Impact

拟修改范围为 kernel Device 的 key 验证、必要的 pin-use/composite 错误回滚和定向回归。不得把 driver key 当作 capability，不改变 MM profile、Buffer.BindDma 权限、one-pin/one-use、方向/window、no-IOMMU bounce 或 HS mapping-operation namespace。

MM 请求 id/sequence 的缺口仍归 [`mm-pinned-dma-request-identity`](../mm-pinned-dma-request-identity/proposal.md)，与本项关联键的域不同。证据见 [Device/IRQ/DMA 审计](../poc-to-target-cutover/reviews/20261003-device-irq-dma.md) D09 与隔离观察日志；审计未执行签名/QEMU 或普通用户 DMA。
