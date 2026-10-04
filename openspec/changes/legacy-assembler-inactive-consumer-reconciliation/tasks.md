## 1. 最小 inactive 恢复闭环

- [ ] 1.1 核原移除、替换闭包、same-revision 跳过和 inactive/failed 区别；保全 provider 交接及返回的冷/热差异，限定 VERIFY/F1 与 NORMAL/formal 边界。
- [ ] 1.2 由原四槽表在显式图更新中恢复受影响 inactive 消费者，覆盖同次移除+新增/替换和跨次 provider 返回；保持 failed 不自动重试、无关条目跳过及撤出顺序，不增持久图或 owner。
- [ ] 1.3 将三条错误现状观察改为恢复预期；复验三层链、原三个控制、failed 不重试、共享需求、有限环及无关条目，比较同图活跃键和绑定有效性。
- [ ] 1.4 完成适用宿主回归、RV64 构建与 OpenSpec strict；保全实际 guest 结果或独立启动阻塞并清理专属产物，不代签普通 `/app`、`/deps`。
