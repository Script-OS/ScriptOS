## 1. 最小修正

- [x] 1.1 复核保留 id、NORMAL/VERIFY 模式和延迟 B 生命周期，保全错误 NoSpace 基线证据。
- [x] 1.2 动态候选范围从 2 开始，继续拒绝退役槽；同步局部说明，不新增状态表。
- [x] 1.3 增加 ws 1 空缺/存在/销毁后、动态满槽和退役槽回归；检查创建失败没有资源副作用。
- [x] 1.4 用原 `ws_dispatch`/`ws_create` 路径和当前 `workspace.rs` 执行 clean NORMAL host lifecycle harness；记录 guest 验证边界并清理专属 Cargo target。
- [x] 1.5 回填实施证据并通过 OpenSpec strict；不代签正式 create/focus 闭环。
