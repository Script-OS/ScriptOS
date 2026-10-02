## 1. Commit-time capacity classification

- [x] 1.1 最小拆分 Object record placement 中非法 page count 与无 committed allocation page 的错误分类；不改生产容量策略及调用方分流。
- [x] 1.2 保留并运行容量正反对照：同一有效 intent/payload/claims，刚好有空间的布局成功；只耗尽 committed page 时经原 allocator 返回 `InvalidAllocationCursor`。
- [x] 1.3 静态核对 Native caller 把该错误作为 `ResourceExhausted` 普通 pre-I/O 失败恢复 owner/ticket；非法 payload/ledger 错误仍进入 Integrity/Fatal（源码链记录于 evidence.md；未宣称 runtime 验收）。
- [x] 1.4 运行相关 host 检查、OpenSpec strict validation 与文档链接检查；报告测试命令、RC、范围和未覆盖的 runtime 证据（见 evidence.md）。
