## Why

每次执行 `pwd` 或 `sleep`，PM 都为几行输出或一次定时等待装载整块 2 MiB RWX 命令镜像。现有 SDK 已提供两个命令需要的参数、标准输出、单调时钟和让出接口，可以在真实的只读系统目录中开始迁移。

## What Changes

- 在所有启动模式把这两个系统工具作为无后缀的原生 PIE 安装到原路径。
- 沿用 Shell 的当前目录传参和 `sleep` 的秒数语义，输出可通过 SDK 进入文件或管道。

## Capabilities

### Modified Capabilities

- `shell-command-execution` 增加只读系统工具通过标准 ELF 分页运行的约定。

## Impact

涉及两个命令的构建、冷启动装配、PM 命令分派、镜像验收和用户空间文档。
