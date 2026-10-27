# Tasks: 流与可信终端

> 设计交接已完成，C1已有host通道核心和shared读写wire/codec，但没有受权创建者、生产对象路由、资源预算或guest互传。以下设计勾选不代表C1或M1完成。实施步骤见[implementation-plan.md](implementation-plan.md)；不得因设计清单或部分host测试已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐4个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. C1 typed stream 与 ByteChannel

- [x] 2.1 交付同一有界ring的host机制：partial/atomic write、credit、半关闭、failed copyout无消费；用原WaitCore序列测试data/EOF及atomic背压，证据见[独立复审](../poc-to-target-cutover/reviews/20261005-c1-byte-channel-review.md)与[实施收据](evidence/20261005-c1-channel-core.md)。四个机制源和收据已于`f3a742a7`提交并推送；本项不包含2.2–2.4。
- [ ] 2.2 固定唯一ByteSource/ByteSink wire/codec、读写结果及精确sequence返回；验证stdio既有slot/type合同和受权创建入口，不重复分配handle tag。shared寄存器解码与typed结果已实现，见[部分证据](evidence/20261005-c1-byte-wire.md)；受权创建入口与实际sequence来源仍待生产接线。

[Native typed 调用入口](evidence/20261023-c1-native-byte-callers.md)已复用同一 shared wire 与结果codec，回读两个真实 `TrapCall` 并完成本地 library/原sort门。生产对象、创建者与 sequence 来源仍开放，2.2 不勾选。

[ByteChannel/WaitCore 单门读写与 typed pair 机制](evidence/20261023-c1-byte-wait-io.md)已把已收费 ring 的读写、双 source 原子创建、generational refs、最后引用关闭、精确 sequence、peer terminal 和 wake batch 收入同一机制入口，HandleTable 同时具备双 owned handle 无部分签发。它尚未接入生产创建/CapInvoke/D90，2.2–2.4 不勾选。

同一机制现提供 `ByteChannelArena::create_owned`：在一个 authority gate 内先预检两个本地 handle 槽，再创建通道/WaitSource，最后同时签发双端；容量拒绝不会发布通道。定向 ByteChannel 15 项通过。此入口仍需生产受权调用者及计费接线，2.2–2.4 保持开放。
- [ ] 2.3 将真实对象引用/创建/关闭/D90、WaitCore publication、CapInvoke copyin/copyout与资源计费接入同一authority gate，验证cancel/错代/死端无双重refund或丢唤醒。
- [ ] 2.4 用普通测试包完成实际互传与持续背压，核T2工件/栈/预算及guest运行；随后再推进C2–C4。


## 3. C2/C3 主链接续

- [ ] 3.1 完成普通 UART→Terminal 真实启动、Byte peers Move、可信输出和 NodeReady。[部分接线与实际包证据](evidence/20261024-c3-terminal-byte-consumer.md)现补记 collector 与 Enroll/Verify/admission 源码接线；无 ABI32 Guest 成功证据；InteractiveGateReady和NORMAL Assembler session/stdio消费的Guest验证及完整 Guest 仍开放。
