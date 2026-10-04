# Tasks: 流与可信终端

> 设计交接已完成，C1仅有host通道核心部分实施。以下设计勾选不代表完整wire、生产接线、资源预算、guest或M1完成。实施步骤见[implementation-plan.md](implementation-plan.md)；不得因设计清单或部分host测试已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐4个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. C1 typed stream 与 ByteChannel

- [x] 2.1 交付同一有界ring的host机制：partial/atomic write、credit、半关闭、failed copyout无消费；用原WaitCore序列测试data/EOF及atomic背压，证据见[独立复审](../poc-to-target-cutover/reviews/20261005-c1-byte-channel-review.md)。四个机制源与实施方收据随后独立提交；本项不包含2.2–2.4。
- [ ] 2.2 固定唯一ByteSource/ByteSink wire/codec、读写结果及精确sequence返回；验证stdio既有slot/type合同和受权创建入口，不重复分配handle tag。
- [ ] 2.3 将真实对象引用/创建/关闭/D90、WaitCore publication、CapInvoke copyin/copyout与资源计费接入同一authority gate，验证cancel/错代/死端无双重refund或丢唤醒。
- [ ] 2.4 用普通测试包完成实际互传与持续背压，核T2工件/栈/预算及guest运行；随后再推进C2–C4。
