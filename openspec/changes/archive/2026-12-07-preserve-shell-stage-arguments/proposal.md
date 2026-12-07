## Why

Shell 使用固定的分词数组，合法命令超过八个普通词后就可能丢掉后续实参及行末重定向，导致程序带着部分参数运行，原本应写入文件的内容也无法捕获。

## What Changes

逐词扫描完整阶段，把普通词交给命令参数编码，按实际编码后的 argv 限制启动。检查选中管道中的重定向语法。

## Capabilities

### Modified Capabilities

- `shell-command-execution`：保留完整的 Shell 阶段实参。

## Impact

涉及 Shell、命令执行验收和架构文档。
