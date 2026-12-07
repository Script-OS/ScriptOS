## Why

Shell 可以把平铺工具的输出接到管道和文件，直接执行 ELF 或 WASM 时却会拒绝同样的命令。SDK 输出需要接入现有 Shell 的捕获路径。

## What Changes

- 为使用 SDK 的原生应用和通过宿主 print 输出的 WASM 应用接入管道与文件重定向。
- 按当前 Shell 的容量保留前 2048 字节。把捕获交给实际执行文件的进程，并保证连续执行不会复用上一次的内容。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 增加标准输出的管道与重定向语义。

## Impact

涉及 Shell、PM、WASM 执行器与原生 SDK。沿用现有 Shell 文件管道和页映射机制。
