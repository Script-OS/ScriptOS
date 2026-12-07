## Why

每个交互 Workspace 都能运行脚本，但初始化环境仍需首次进入后手动配置。A、B 拥有各自的会话与可写层，镜像构建者需要分别指定它们的初始命令。

## What Changes

- 镜像构建支持为两个交互 Workspace 各提供一份可选启动脚本。
- Shell 在首次提示符前解释自己的脚本，工作区切换后保留会话状态。

## Capabilities

### New Capabilities

- `workspace-shell-init` 定义可选模板的装配、选择、首次运行和返回提示符的行为。

### Modified Capabilities

## Impact

使用启动镜像已有的共享只读元数据区域。变更涉及宿主构建脚本及用户态 Shell。
