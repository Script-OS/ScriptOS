# C5 raw store 有限空间回收 — 任务

> PROPOSED / M1后置；D137已确认本项不是M1前置，以下实现任务保留后续backlog。

## 1. Ordered slices

- [x] 1.1 记录D137范围选择：物理回收后置，不列M1硬门；逻辑删除和满盘拒写不表示raw空间已回收。
- [ ] 1.2 固定Object removal、Clean/Reclaim、reader/base/in-flight pin、维护reserve及失败恢复唯一规格。[Receipt 迁移的 next-major 方向](design.md#interface--format-gate)已定，完整 wire/closure 与故障矩阵仍开放。
- [ ] 1.3 实现所有domain claim闭包与无claim对象退出索引，保留旧base/reader事实。
- [ ] 1.4 实现有限live迁移与COW roots/anchor提交，逐持久点故障验证。
- [ ] 1.5 实现独立reclaim与segment代际复用，联动物理账/空间观察，不提前退款。
- [ ] 1.6 以VFS/snapshot真实consumer完成多轮写删回收和同盘重启，保全物理空间与安全拒绝证据。

## 2. Handoff gate

- [x] 2.1 回填唯一 [implementation plan](implementation-plan.md)：区分host/cross/guest/掉电恢复，并明确格式已有状态值不代表实现。回收本身仍受1.2 Receipt迁移格式门阻塞；无实现证据未勾选。
