## Why

同一 Workspace 内的包已经可以独立装配，但文件服务只看进程的读写能力。包还没有自己的临时目录，给 Shell 的普通敏感区租约也无法表达用户只想授权某一个包的意图。

## What Changes

- PM 在启动时绑定包身份，VFS 根据实际请求者隔离包的敏感目录和临时目录，保留共享的数据目录。
- 用户通过封存的 `caps` 命令按包名授予或撤销限时访问。最后一个实例退出时释放该包的临时内容。

## Capabilities

### Modified Capabilities

- `cordis-packages` 增加包级文件空间、专属租约和临时目录回收的行为要求。

## Impact

涉及 PM、VFS、权限管理命令、双轨应用的启动与退出，以及双 Workspace 验收。沿用当前 Workspace 的 Lore overlay 和临时文件系统。
