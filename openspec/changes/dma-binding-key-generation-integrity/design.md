## Context

VU binding key 是 Device generation 内的相关身份。pin-use 属于 SYSTEM MM 已发布的 exact pin；attachment 属于 Device；物理 backing/binding 和 mapping operation 属于 HS transport。单个 pin 的一致性或全局 transport operation 单调性不能替代 Device key 的合同。

## Goals / Non-Goals

在原 authority 中建立完整的代内 key 准入，保留幂等和不确定提交恢复。保持最小闭环，不扩大 MM 发布范围，不增加新的 key registry/service 或 HS wire 字段，不改长期 DEV-1/DEV-2 完成门。

## Decisions

1. 修正前完整核对 Native→pin-use→Device attachment→HS 的提交边；先处理 exact Prepared/Live replay，再拒绝同 key 字段漂移以及不严格递增的新绑定。错误分类消费 §3.3，早期 rights/shape 错误仍由原入口处理。
2. key 的代内状态由既有 Device generation 持有，不能因 pin、attachment slot 的 abort/detach/recycle 而意外丢失。审查已存在的 MMIO floor 模式，复用适合的原状态；实施时明确首次准入、纯本地撤回、HS 不确定与 terminal 后重试的消费点，不用未定的回滚假设绕过严格递增合同。
3. 冲突必须在首次 HS prepare 前拒绝；若 pin-use 已做本地 reservation，按原 composite 撤回新的 reservation，保留已有 Live attachment 与 in-flight journal。不能先产生第二个 HS binding 再靠后置检测回滚。
4. 新 Device generation 可独立开始其 key 域，旧 generation 的 ObjectRef、pin 或 attachment 不能被当作新代身份。key 耗尽只能拒绝新绑定，不能回绕、换域或清空高水位。
5. 保留同 key 全等的回复丢失恢复和既有 operation，不重复 pin/bind，也不改变 no-IOMMU bounce 与 D90 逆序 detach/unpin。不要把底层 admission 修正扩展为普通用户 DMA 或 C5 runtime。

## Risks / Trade-offs

已执行的观察只在 host fixture 上让第二个有效 pin 到达本地 pin-use/Device prepare，并立即撤回；没有第二次 HS bind 或硬件 effect。当前 C4 固定 profile 的单次 pin 发布限制仍在，另一个已知 MM identity 问题必须单独修复。未来回归需覆盖 Native 拒绝前的 effect 计数，不能仅复制此错误现状的通过断言。

## 实施核对（2026-10-04）

`DeviceRecord` 复用 MMIO floor 的代内高水位模式：exact Prepared/Live attachment 先匹配；同 key 的不同 pin/window/direction 返回 `StalePermit`，新绑定仅接受高于 floor 的 key。预留 attachment 成功后推进 floor；纯本地撤回、可信 HS terminal abort 和 attachment slot 复用均不回退，Device generation 正式回收后新记录重新从零开始。pin-use 的同 Device/同 key 字段漂移也返回 `StalePermit`。原 composite 在 Device 拒绝新绑定时撤销 fresh pin-use，HS 调用发生在此门之后。测试与尚未执行的 guest 边界见[证据](evidence.md)。
