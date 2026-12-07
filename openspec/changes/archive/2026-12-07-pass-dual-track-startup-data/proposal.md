## Why

目前 PIE 能收到位置参数，WASM 只收到模块内容。Shell 已经维护导出环境，但 SDK 程序无法读取，导致同一份命令行工具在两条执行轨上无法处理相同输入。

## What Changes

- 在两条执行轨向应用交付本次启动的位置参数和导出环境。
- SDK 提供按序号读取参数以及按字节键查询变量的接口。用户可直接执行文件，也可经 `/bin/run` 启动。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 增加启动数据快照。

## Impact

涉及 PM 的动态文件启动、WASM 执行器的导入绑定及 SDK。沿用原生的只读启动页和 Shell 已有的参数、环境容量。
