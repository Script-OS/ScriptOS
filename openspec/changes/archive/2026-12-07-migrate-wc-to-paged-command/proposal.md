## Why

`wc` 出现在脚本和管道验收中，每次启动仍需载入 2 MiB 平铺镜像。它只需读取一个文件、计数和返回状态，现有 SDK 可以承担这些操作。迁移后，计数结果也能被下一级命令或重定向使用。

## What Changes

- 安装分页 ELF 版 `wc`，复用原有选项解析、换行计数与 SDK 文件读取。
- 让 Shell 按当前目录传递系统 wc 的文件操作数，保留已有管道文件及输入重定向的路径语义。

## Capabilities

### Modified Capabilities

- `shell-command-execution` 规定已安装 wc 的文件、计数和状态行为。

## Impact

涉及命令源码、现有 Shell 参数编码、构建与 QEMU 验收，依赖双轨退出状态。
