## Why

现有平铺文件工具在参数或 VFS 访问失败时返回非零，Shell 用这个值决定是否执行后续命令。分页 ELF 与 WASM 的正常结束目前都被 PM 记作成功，将这些工具迁到 SDK 会使脚本走错分支。

## What Changes

- 同源应用可以从入口返回退出码，缺省成功。直接执行与 `run` 路径转发都将子进程的结果交给 Shell。
- 保留 ELF 的退出与故障区别，以及 WASM 的解释错误与程序正常返回的区别。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 增加正常返回退出状态的约定。

## Impact

涉及已有退出系统调用、死亡通知、WASM 解释结果、PM 和前台包装器的完成回复。
