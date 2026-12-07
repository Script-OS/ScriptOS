## ADDED Requirements

### Requirement: echo 两个入口共用已安装的分页工具

系统 SHALL 通过同一个封存的 RISC-V PIE 提供 `/bin/echo` 与 `run echo`。它 MUST 保留各调用方传入的参数顺序和内容，且允许应用输出进入管道和文件。

#### Scenario: Shell 与 run 的参数边界
- **WHEN** 用户直接运行系统 echo 或通过 run 运行 echo 并传入多个词
- **THEN** 系统命令回显 Shell 编入的一整段实参，包装器回显逐词转发的各实参和序号，零实参报告 argc=0

#### Scenario: 捕获与系统路径
- **WHEN** 用户捕获 echo 的输出或在 PATH 中让用户程序遮蔽 echo
- **THEN** 捕获结果包含所选进程输出的字节，run echo 继续执行封存的系统文件
