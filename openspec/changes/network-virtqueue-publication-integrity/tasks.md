## 1. 限定修正（已实施；验证层级见 evidence）

- [x] 1.1 复核 legacy features、所有 ring publication/observation 与实际 MMIO notification 调用点，冻结当前源码与缺通知观察。
- [x] 1.2 在 existing adapter 中落实 descriptor/entry→idx、observed used.idx→payload 及 idx→MMIO 的正确顺序。
- [x] 1.3 为初次和循环 RX 重填完成通知闭环，处理现有无 event-index profile，避免永久依赖主动扫描。
- [x] 1.4 核对 RV64 target 指令及严格 MMIO mock，并执行保留驱动超过 QUEUE_CAP 的连续收发；分别记录证据与清理缓存。
- [x] 1.5 完成 OpenSpec strict 与回填；不以 host/指令证据代签真实 guest 包交换，不勾选 NET-1 完成。

> 主线 guest 因独立的 `legacy-boot-image-hpa-overlap` 尚不能运行网络场景；本项的 target 指令和 host mock 证据边界见 [evidence](evidence.md)。
