# Tasks: 有界异步审计

> 设计交接已完成，A1本地窗口与typed接线已有有限实施证据；持久sink/持续压力/激活和关闭consumer仍未完成。设计勾选不代表完整wire、资源预算、guest或M1完成。实施步骤见[implementation-plan.md](implementation-plan.md)，不得因设计清单或部分机制验收就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐4个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. A1机制及后续真实consumer

- [x] 2.1 交付有界创建序窗口、withdraw/drain/唯一seal/exact ack及唯一shared typed wire，限定接受Git `2c4ec4dc` 的local window/接线，证据见[A1独立复审](../poc-to-target-cutover/reviews/20261005-a1-closed-prefix-review.md)。本项不签署持续持久交付或当前正式启动。
- [ ] 2.2 A2：实现Audit自域批次/Head durable提交、原operation恢复及exact ack，完成实际raw回读和关键持久点重启。
- [ ] 2.3 A3：交付真实profile/栈/页/维护预留、持续压力暂停与恢复，验证normal/SYSTEM两侧净额度和满盘停止。
- [ ] 2.4 A4：将异步checkpoint状态接入两侧启动/首次激活与关机业务cut；触发不得等待自己的Terminal，真实consumer与guest另验。
