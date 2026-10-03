## 1. 原 owner 内修复（PROPOSED；未实施）

- [ ] 1.1 核对 FDT v17 结构、root、padding、reservation-map 与原 parser/header 边界。
- [ ] 1.2 在原 parser 完成全部结构准入，错误不返回可发布 inventory。
- [ ] 1.3 在同一有界 reservation 集合验证 map 内部非重叠，保留 checked overflow。
- [ ] 1.4 回归合法 QEMU/重排/NOP/outer gaps 和七种已确认错误输入，清理独占缓存。
- [ ] 1.5 回填严格验证与实际证据；不代签完整 BOOT-1、签名链或 M1 资源矩阵。
