## 1. Receipt admission 顺序副本同步（PROPOSED；未实施）

- [ ] 1.1 重核 §5.2/§6、mounted owner、shared Receipt verifier、实际 runtime Read/custody 与 Replay 分支，固定准入读取的来源和顺序。
- [ ] 1.2 只明确 §6 该句的允许/禁止范围；保持 authenticated Receipt Read、business/caller payload 前置限制、零 mutation effect 与 typed replay。
- [ ] 1.3 验证正文最小 diff、链接与 OpenSpec；Rust/ABI/预算/task 勾选不变，不新增 RAM receipt authority 或 C5 apply。
