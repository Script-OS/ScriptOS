## ADDED Requirements

### Requirement: 前台工作区显示交互提示符

Shell SHALL 在首次读取命令前完成所属工作区的初始化。完成命令或启动模板后，只有仍在前台的 Shell SHALL 显示下一条提示符。

#### Scenario: 切换后的第一条输入
- **WHEN** A 执行 `ws switch 1`，B 的模板将目录设置为 `/tmp`
- **THEN** 用户在 B 的 `/tmp` 提示符后输入第一条命令，A 的旧提示符和切换成功消息均不会插入两者之间
