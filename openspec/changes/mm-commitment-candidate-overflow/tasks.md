## 1. 候选账本合计预检（PROPOSED；未实施）

- [ ] 1.1 核定原四态转换、已提交 aggregate 不变量与未验证 snapshot 的边界，复核纯模型/生产 registry 的消费者范围。
- [ ] 1.2 在原候选预检内 checked 两个合计；溢出或超 ceiling 返回 OverCommitted，原账本、region 和线性 token 不变，不增加 authority 或缩小额度。
- [ ] 1.3 在原模块补两个 aggregate 越界和可接受边界回归，区分当前 panic 观察与修复验收；保留栈失败原子性。
- [ ] 1.4 运行限定模块、kernel host 栈闭环、严格 OpenSpec 与范围检查，保留生产接线、MM-2/PAGER-2 全量与 C5 apply 门。
