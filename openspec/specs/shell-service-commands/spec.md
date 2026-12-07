# shell-service-commands Specification

## Purpose
用户可以在 Shell 与脚本中按服务标签和操作名调用已发布的文本接口，检查真实服务的结果与错误，并给常用操作绑定当前会话中的短名称。

## Requirements

### Requirement: 使用已发布的命令签名

系统 SHALL 按当前注册表中的服务及操作签名编码请求，并通过绑定提供者的发送句柄投递。新的常驻同步服务发布同一布局的操作时，命令入口 MUST 能直接复用该布局。

#### Scenario: 调用块设备查询
- **WHEN** 用户执行 `call blk size 0`
- **THEN** Shell 输出服务返回的块数和每块字节数，并取得成功状态

#### Scenario: 查询服务与处理错误
- **WHEN** 用户执行 `call reg look vfs`，或调用携带非法盘号的 `blk.size`
- **THEN** 前者返回提供者和类型，后者返回非零状态并可通过 `||` 处理

#### Scenario: 不支持的签名
- **WHEN** 指定的操作没有发布文本参数布局，或文本参数类型不符
- **THEN** 命令在发出目标请求前报告错误

### Requirement: 注册会话别名

Shell SHALL 允许把短名称绑定到服务标签与操作名，调用别名时仍通过同一调用入口解析实际提供者及签名。

#### Scenario: 用别名调用服务
- **WHEN** 当前会话执行 `alias blocks blk size` 后，在后续命令或脚本中执行 `blocks 0`
- **THEN** 结果及退出状态与 `call blk size 0` 相同
