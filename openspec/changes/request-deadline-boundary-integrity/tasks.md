## 1. 请求期限机械修正（PROPOSED；未实施）

- [ ] 1.1 按入口分类完整核对 request deadline、grant/authority ceiling、meta 零期限和复用为 status 的字段；回查原 LIFE-1 等号债务。
- [ ] 1.2 统一确认的 request-side gate 为同 epoch 且 now < deadline，覆盖 ordinary 与生产 MM/post-MM StartCommit；保持检查优先级与 mutation 前拒绝。
- [ ] 1.3 用有意义的状态快照覆盖截止前、等号、截止后及错 epoch，验证 expired Prepare/Stage/Commit 不消费或 abort 原 launch，合法后续请求可继续。
- [ ] 1.4 调整原正常 fixture 的未来期限，核对 grant 等号与 meta 操作不变；执行适用 host/构建/正式门并记录真实证据层级，清理专属缓存。
- [ ] 1.5 完成 OpenSpec strict、引用和 diff 检查，回填原债务与证据；不据 host 检查推进普通用户或 C5 apply。
