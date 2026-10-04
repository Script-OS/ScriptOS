## 1. 审计与提案

- [x] 1.1 交叉核对 v10.0 authority、共享 KernelABIRevision、Native note codec、ABI requirement 正文与真实 corpus note；补核同一machine provenance分量与唯一v5完整摘要/CatalogBinding。
- [x] 1.2 核对 tasks 4.2/4.3、C4 最终验收和当前 host LoadPlan/namespace 的权限边界，确认过期现在时陈述；notes/profile/provenance补充复验33项唯一测试通过。
- [x] 1.3 交付限定修正范围及 OpenSpec 提案；同次回填 umbrella 当前审计证据。

## 2. 文档修正

- [x] 2.1 同步 Native notes/profile 与boot-bundle §2.6当前RootImagePlan的Kernel ABI revision及权威引用，以及build-provenance §5当前machine digest的唯一v5域与既有设计引用；不修改历史 checkpoint、formal kernel独立revision、已有ID或摘要实现。
- [x] 2.2 同步 symbol/load recipe 及build-provenance结尾的当前 host 证据与实际 runtime 剩余门，保留tasks 4.2/4.3历史进度、C5 Audit/D130/身份前置边界；不以支持或签名门代签/app/deps执行。
- [x] 2.3 运行 OpenSpec strict validation 与相关链接检查，确认没有修改代码、wire、fixture或启动产物。验收记录见[evidence/results.md](evidence/results.md)。
