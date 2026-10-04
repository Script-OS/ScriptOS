## 1. 原 owner 内修复（已实施；[证据](evidence.md)）

- [x] 1.1 核对 D121 topology/resource-bearing 划分、kind 用途、phandle 与消费者。
- [x] 1.2 在原 inventory 保留 node identity/parent closure，避免伪造资源对象。
- [x] 1.3 覆盖 IRQ-only 事实与引用校验，未知 compatible 显式 Unsupported 或 structured rejection。
- [x] 1.4 回归正常 root/bus/cpus、IRQ-only 两种 parent、reg counterpart、digest 和预算耗尽，清理缓存。
- [x] 1.5 对实际 QEMU 资源集合重新对账并回填 strict 证据；不代签 device self-description/driver 或 all-hart schedulability。
