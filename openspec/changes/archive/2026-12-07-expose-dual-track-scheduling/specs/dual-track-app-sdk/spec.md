## ADDED Requirements

### Requirement: 双轨应用读取单调时钟并主动让出

SDK SHALL 在原生和 WASM 提供相同的 64 位单调 tick 读取与主动让出接口。两条执行轨 MUST 使用同一 Workspace 的内核时钟与调度器。

#### Scenario: 读取时钟并恢复执行
- **WHEN** 同源应用读取当前 tick，主动让出，再于恢复执行后读取 tick
- **THEN** 后一次读数不小于前一次，调用者可继续执行，64 位时钟的高位保留
