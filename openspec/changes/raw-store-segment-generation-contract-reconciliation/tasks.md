## 1. Segment generation 副本同步（PROPOSED；未实施）

- [ ] 1.1 对账架构 §8、格式 §8、generation header、Free activation authoring 和 C5 回收边界，固定同 generation 的 state 变化与下一代激活。
- [ ] 1.2 仅修正架构末段的递增时机，保留全部迁移/引用/持久性/防 ABA 要求；不新增计数或改 Rust/wire。
- [ ] 1.3 复核最小 diff、链接与 OpenSpec；不把现有 host activation checks 计为 GC/真实掉电验收，不改变 C5 apply。
