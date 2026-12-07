## Why

Shell 已能在 VFS 中找到命令，但请求进程管理器启动时只传命令名的前四字节。这样既丢失了 PATH 选中的目录，也让普通命令无法启动已经能用 `run /路径` 装载的 ELF 和 WASM 文件。

## What Changes

- **BREAKING** Shell 和 PM 的内部 `CMD_EXEC` 协议改传已解析的完整路径。
- 用户可以直接输入应用路径，也可以把应用目录加入 PATH 后按文件名运行。
- 已封存的平铺命令继续使用现有 argv、环境和输出捕获约定。

## Capabilities

### New Capabilities

- `shell-command-execution` 定义从 Shell 发现文件到运行前台应用的行为。

### Modified Capabilities

## Impact

涉及 apps 的 Shell、用户态 PM、共享消息约定和双核 QEMU 验收。此变更覆盖路线图 §1.1 的 ELF、WASM 命令发现，脚本解释器与服务指令调用仍由后续变更承接。
