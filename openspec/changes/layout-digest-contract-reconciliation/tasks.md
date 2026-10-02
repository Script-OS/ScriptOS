## 1. MappingSet domain 副本同步（PROPOSED；未实施）

- [ ] 1.1 对照 D125、boot bundle、启动架构与内核 canonical 编码，确认 initial record 字段和 v6 domain。
- [ ] 1.2 修正 Native ABI8.1/9.1 §4.3 的 v7 domain 及当前格式句；核对 ABI10 继承链，不新增兼容或升版。
- [ ] 1.3 检查相邻 MappingSet/InitialLayoutSeal 分层与链接、OpenSpec strict 和精确 diff；确认实现、签名工件和历史证据未改变。
