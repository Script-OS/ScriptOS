## Decisions

- 系统目录中仅安装一个 echo 可执行文件。按名称执行走 Shell 的 PATH 查找，`run echo` 指向确切的系统路径并转发已有参数。两者均通过 VFS 读取并使用 ELF 分页装载器。
- 直接输入 `echo one two` 时 Shell 仍把整段文本作为一个实参，`run echo one two` 按包装器原来的词边界传两个实参。程序从 SDK 读取参数，将带参数个数、序号和值的文本发到标准输出。标准输出可由 Shell 捕获。
