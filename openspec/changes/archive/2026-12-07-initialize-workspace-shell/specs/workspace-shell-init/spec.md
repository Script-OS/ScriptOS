## Purpose

允许镜像构建者分别为两个交互 Workspace 准备启动命令，让它们在第一次接受用户输入前完成各自的会话初始化，并在用户切换工作区期间保留已有状态。

## ADDED Requirements

### Requirement: 选择与执行工作区启动模板

Shell MUST 按当前 Workspace 身份，从只读启动映像选择自己的可选文本模板。每个 Shell 会话 SHALL 在首次前台提示符前使用常规脚本语义执行一次，命令使用 Shell 已有权限。

#### Scenario: 两个工作区分别初始化
- **WHEN** A、B 的镜像模板为同一变量分别设置不同的值，用户先进入 A，再进入 B
- **THEN** 两个 Shell 各自首次接受命令时都能读到本工作区的值

#### Scenario: 返回已经初始化的工作区
- **WHEN** 用户在 A 修改该变量，随后切到 B，再返回 A
- **THEN** A 保留用户修改后的值

#### Scenario: 模板可选且允许返回
- **WHEN** 工作区没有配置模板，或模板以非零状态返回
- **THEN** Shell 仍进入交互提示符，非零结果可见
