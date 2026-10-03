## 1. 原 owner 内修复（PROPOSED；未实施）

- [ ] 1.1 核对 D121 多 RAM 支持、reservation 类型及 FrameLedger 的相邻区间语义。
- [ ] 1.2 在原 inventory 验证 enabled RAM 联集覆盖，不更改实际 ranges/identity。
- [ ] 1.3 回归两种保留区来源的相邻跨界成功、单区成功与真实 hole/overflow 失败。
- [ ] 1.4 验证乱序 RAM、disabled RAM、首尾边界和容量上限，清理独占缓存。
- [ ] 1.5 回填实际 parser/ledger 与 strict 证据；不顺带修改 boot minimum、旧 REGION 或 C6 矩阵。
