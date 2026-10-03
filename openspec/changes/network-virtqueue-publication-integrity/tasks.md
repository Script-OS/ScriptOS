## 1. 限定修正（PROPOSED；未实施）

- [ ] 1.1 复核 legacy features、所有 ring publication/observation 与实际 MMIO notification 调用点，冻结当前源码与缺通知观察。
- [ ] 1.2 在 existing adapter 中落实 descriptor/entry→idx、observed used.idx→payload 及 idx→MMIO 的正确顺序。
- [ ] 1.3 为初次和循环 RX 重填完成通知闭环，处理现有无 event-index profile，避免永久依赖主动扫描。
- [ ] 1.4 核对 RV64 target 指令及严格 MMIO mock，并执行所保留驱动超过 QUEUE_CAP 的连续收发；分别记录证据与清理缓存。
- [ ] 1.5 完成 OpenSpec strict 与回填，不用 QEMU 或 host 绿灯独自代签硬件顺序，不勾选 NET-1 完成。
