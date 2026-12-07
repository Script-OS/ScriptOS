## Why

已有时钟和让出系统调用，普通双轨程序仍缺少共用入口。让 WASM 执行器接入同一个 Workspace 的内核时钟和调度器，应用就能在两种载体上使用同一段计时代码，并在主动让出后继续执行。

## What Changes

- SDK 暴露读取单调 tick 和主动让出执行机会的统一入口。WASM 执行器调用与原生端相同的内核接口。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 增加时钟与调度接口。

## Impact

修改 SDK、WASM 宿主绑定和来宾验收。沿用已有调度器与时钟单位。
