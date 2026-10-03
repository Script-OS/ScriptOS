## 1. 原 bulk 发布事务内的单次约束（PROPOSED；未实施）

- [ ] 1.1 核定 generation/owner/profile 与原 request 的消费事实及 Close/terminal/回收寿命；选择原有界状态的保存点，不增平行 authority 或 resolver。
- [ ] 1.2 在 MM 新选址/计费前与 kernel op6 新发布前独立结构化拒绝同 profile 的另一 request，保留原等值恢复与失败原子性，不修改额度/wire。
- [ ] 1.3 加入有额度余量的重复 profile 拒绝、原对象/grant重放、不同 profile 成功与句柄/终态/容量边界回归；当前错误观察不得继续作为正确性测试。
- [ ] 1.4 运行限定 MM/MemoryControl/production-shape host 回归、适用正式构建/栈/容量与 OpenSpec 范围检查；保留十一根端到端与 C5 apply 门。
