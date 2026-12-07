## ADDED Requirements

### Requirement: Shell 捕获双轨应用标准输出

直接执行或通过 `run` 启动应用时，Shell SHALL 能将原生 SDK 输出以及 WASM 宿主打印的字节用于 `|`、`>` 与 `>>`。每次捕获 MUST 使用本次运行的输出，容量和现有 Shell 一致。

#### Scenario: 两条执行轨输出相同文件内容
- **WHEN** 相同 SDK 程序分别编译成 ELF 和 WASM，输出被重定向到文件或管道
- **THEN** 下游能读到相同的字节，解释器统计不进入文件

#### Scenario: 超限和连续捕获
- **WHEN** 程序写入超过 2048 字节，随后运行只写少量字节或没有输出的程序
- **THEN** 第一份结果包含最初的 2048 字节，后续结果中只有各自写出的字节
