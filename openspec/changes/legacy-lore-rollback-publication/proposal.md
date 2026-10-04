# lorefs 回滚先验证根，再发布分支切换

## Why

逐项审计 L22/L23 确认 P2：rollback 先切换 store/current，随后才 checkout/parse 根或读取外部分支历史。后续读取失败时，分支名和 tip 已指向目标，tree 却保留旧分支；调用返回 Err 后仍允许写入。

真实 unchanged lore-store rlib + FsStore 受控读取错误观察：s1→main checkout 失败后，store/FS current 均为 main，tip 是旧 main root，tree 仍含 s1-only；下一 write 将 s1-only 提交进 main，重新 bootstrap 仍可读该内容。外部分支 history 失败也留下 target current + ZERO tip + 旧树。见[逐项审计](../poc-to-target-cutover/reviews/20261003-lore-store.md)。

## What Changes

用既有访问面先读取并完整校验目标根候选，全部可失败读取/解析成功后才切换 store，随后一次发布 current/tree/tip。读取/解析失败不得改变当前分支及可写视图。host `FsBackend`/`Repo` 与 retained `StoreIpc` 的 current-branch 查询均已接线；验证层级及 IPC 未知结果边界见 [evidence](evidence.md)。

## Capabilities

`skip_specs: true`。既有 branch/tree 一致性修正，不新增公共 Workspace rollback 或持久 fork 协议。

## Impact

限定 FsBackend::rollback 与相邻 bootstrap/root 选择接缝及 host 回归。复用现有 FsStore 按分支名查询、按 revision checkout；与 root provenance 项协调但不把 root 格式、durable 发布或 legacy transport 不确定结果混入此局部修正。正式 D137 rollback 停应用、干净启动/重新登录仍归原 C5。
