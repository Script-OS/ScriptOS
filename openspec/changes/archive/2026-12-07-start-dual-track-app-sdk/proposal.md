## Why

目前 PIE 示例自行实现启动、退出和字符系统调用，WASM 示例由手工字节码生成。路线图 1.2 需要一个普通应用可以依赖的同源入口。

## What Changes

- 提供轻量的 `no_std` Rust 应用库 `sos-app`，支持统一入口和字节输出。
- 让同一个示例从 Cargo 构建为 PIE ELF 和 MVP WebAssembly，在正常 Shell 中运行。

## Capabilities

### New Capabilities

- `dual-track-app-sdk` 约定双轨应用的入口、控制台输出和自然返回。

## Impact

影响用户态应用库、示例构建和验收。两种载体继续使用既有的装载器与执行器。
