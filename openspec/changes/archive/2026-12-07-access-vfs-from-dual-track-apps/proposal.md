## Why

SDK 程序已经能读写标准流，还无法按路径读写工作区文件和列目录。两条执行轨需要沿用 VFS 的文件语义和逐次权限检查。

## What Changes

- 提供同源的 `fs::read`、`fs::write` 和 `fs::list`，支持完整二进制文件、短缓冲错误及目录条目。
- 原生进程和 WASM 执行器通过 SEND 句柄调用 VFS，首次访问时才取得独立工作块。直接或经 `run` 启动均按实际调用者的文件权限和 `/safe` 租约执行。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 增加应用对 Workspace VFS 的访问。

## Impact

涉及 SDK、解释器宿主、PM、MM 和 VFS。沿用现有文件后端、能力句柄和块池。
