## 1. 本地发布顺序（PROPOSED；未实施）

- [ ] 1.1 核对 target tip/history/checkout 的分支独立读取能力和 adapter 失败合同。
- [ ] 1.2 在切换 store 前完成目标 tree/tip 候选的全部可失败读取与校验，成功切换后一次发布一致视图。
- [ ] 1.3 回归已知/未知目标、读取/解析失败、不存在分支、正常双向切换；错误后比较 current/tip/tree。
- [ ] 1.4 故障后执行下一写入与同 backend 重建，逐分支确认不串树；保全实际 adapter 证据与 unknown-result 限制，清理缓存。
- [ ] 1.5 完成 strict/证据回填或 exact 旧路径删除验证，不代签正式 D137 rollback、durable root 或 C5 apply。
