## Why

Shell 已能按路径启动应用，但同一串命令仍需逐条输入。用户需要把可复用的流程保存为 VFS 文件，并依据每一步的退出状态决定是否继续执行。

## What Changes

- 从现有命令入口运行 `.sos` 或首行为 `#!sos` 的文本文件。
- 交互输入和脚本共享变量展开、管道、重定向及按退出码短路的 `&&`、`||`。

## Capabilities

### New Capabilities

- `shell-scripts` 规定脚本识别、行执行、嵌套和条件执行语义。

### Modified Capabilities

## Impact

修改 Shell、PM 的 `CMD_EXEC` 回复以及双核 QEMU 验收。Workspace 初始化文件的来源和生命周期另行设计。
