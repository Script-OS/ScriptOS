## ADDED Requirements

### Requirement: 已安装的 pwd 与 sleep 使用分页 ELF 执行

系统 SHALL 将 `pwd`、`sleep` 作为标准 RISC-V PIE 安装到只读的原有命令路径。PM MUST 使用已有的 4 KiB W^X ELF 装载器启动它们。Shell SHALL 保留当前目录和秒数的调用约定，并允许标准输出被捕获。

#### Scenario: 切换目录后执行 pwd
- **WHEN** 用户切换工作目录后按名称或绝对路径执行系统 pwd，并选择将输出重定向
- **THEN** 两个入口均报告当前目录，重定向包含同样的输出

#### Scenario: 等待和错误参数
- **WHEN** 用户执行 sleep 并提供零秒、正秒数、非十进制值或错误数量的实参
- **THEN** 有效输入按秒等待并回显原输入，其他输入产生既有的用法或非法秒数提示，命令结束后 Shell 可继续使用
