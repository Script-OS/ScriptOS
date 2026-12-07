## Why

Shell 把 `<` 和管道输入变成最后一个文件名参数。同源应用无法区分用户传入的路径和标准输入，也无法通过 SDK 读取上游字节。

## What Changes

- 两种载体均可通过 `sos_app::read` 分次读取管道或重定向文件，运行结束后释放本次输入。
- Shell 按实际解析出的程序选择输入约定。平铺工具沿用已有的文件参数接口，`run` 向实际应用转发输入。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 新增顺序读取标准输入的语义。

## Impact

涉及 Shell 的输入重定向、现有 VFS READ 的目标偏移、PM 装载、WASM 宿主导入与 SDK。沿用顺序管道的文件交接方式。
