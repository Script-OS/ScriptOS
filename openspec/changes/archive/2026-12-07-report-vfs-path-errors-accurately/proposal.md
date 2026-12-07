## Why

查询不存在的 `/pkg/absent` 时，VFS 向调用方返回 `ENOENT`，串口却报告路径格式错误。用户从日志看到的失败原因与实际查询结果不符。

## What Changes

VFS 在现有路径诊断中显示本次操作实际返回的协议错误名称。

## Capabilities

### Modified Capabilities

- `shell-command-execution` 约定命令触发的 VFS 路径诊断与协议回复一致。

## Impact

涉及 `service-vfs` 的错误格式化和启动脚本中的 QEMU 日志验收。
