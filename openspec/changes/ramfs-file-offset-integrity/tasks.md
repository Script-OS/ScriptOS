## 1. 完整offset修正（PROPOSED；未实施）

- [ ] 1.1 复核FileOps与旧helper/service的offset、append和容量合同，沿原源码重现截断现状。
- [ ] 1.2 在FileOps入口保留u64并checked验证offset+length，拒绝不可表示范围；不允许整数offset命中append sentinel。
- [ ] 1.3 增加普通/边界/最大整数/加法溢出回归，拒绝时检查原bytes、len与mtime，明确空write和旧整内容替换范围。
- [ ] 1.4 执行定向offset与既有fs测试，单独核对旧内部append消费者，清理本项专属Cargo缓存。
- [ ] 1.5 完成OpenSpec strict与证据分层回填，不据此勾选VFS-1/4、普通应用或C5 apply。
