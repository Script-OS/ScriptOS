## 1. 本地发布顺序（已实施；验证层级见 evidence）

- [x] 1.1 核对 target root/checkout 的分支独立读取能力和 adapter 失败合同，见 [evidence](evidence.md)。
- [x] 1.2 在切换 store 前完成目标 tree/root 候选的全部可失败读取与校验，成功切换后一次发布一致视图。
- [x] 1.3 回归已知/外部创建目标、checkout/解析失败、不存在分支、正常双向切换；错误后比较 current/root/tree。
- [x] 1.4 故障后执行下一写入与同 backend 重建，逐分支确认不串树；retained adapter 已接入 current-branch 查询并完成 RV64 编译，记录 unknown-result 限制，清理缓存。
- [x] 1.5 完成 strict 和证据回填；不代签正式 D137 rollback、durable root 或 C5 apply。

> 本项验证的是读失败发生在切换前时的本地发布顺序；没有运行 guest IPC 故障注入。切换请求已生效但回复丢失的 unknown-result 闭包仍归正式 owner，详见 [evidence](evidence.md)。
