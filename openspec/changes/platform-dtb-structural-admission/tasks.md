## 1. 原 owner 内修复（已实施）

- [x] 1.1 核对 FDT v17 结构、root、node padding、reservation-map 与原 parser/header 边界，并记录 QEMU property padding 的规范偏差。
- [x] 1.2 在原 parser 完成唯一空名 root、完整结构结束与 node padding 准入，错误不返回可发布 inventory。
- [x] 1.3 在同一有界 reservation 集合验证 map 内部非重叠，保留 checked overflow。
- [x] 1.4 回归合法 QEMU/重排与七类错误结构输入（含 root 关闭后 NOP），清理独占缓存。
- [x] 1.5 回填严格验证与实际证据；不代签完整 BOOT-1、签名链或 M1 资源矩阵。
