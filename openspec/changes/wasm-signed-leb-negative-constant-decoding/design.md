## Context

`rd_i32`/`rd_i64` 是旧 MVP parser 的共享 signed immediate reader。`rd_i32` 除了 `i32.const` 与指令长度扫描，也用于 data segment offset expression；`rd_i64` 用于 `i64.const` 与指令长度扫描。执行时常量通过 `sext32` 或 `i64 as u64` 入值栈。没有 validator 的事实不会改变一个合法模块应有的常量值。

## Goals / Non-Goals

让合法 signed-LEB 负常量在 parser 与执行值栈中保持其二进制编码所表示的二补数值。当前只实现解码正确性，不扩大 malformed/overlong 编码策略，不改变 division/remainder，也不建立正式 WASM consumer。

## Decisions

1. 在最终字节确定后，符号扩展边界使用累计数据位数 `previous_shift + 7`。若该边界小于目标宽度且最终字节的 sign bit 为 1，才扩展剩余高位；目标宽度内的 payload 位不被覆盖。
2. 用有效 Core 模块将负 `i32.const`/`i64.const` 传给 imported capture function，观察完整 `parse`/`run` 的值；覆盖多字节负数与位宽边界。host panic 不能被视作 WASM 结果。
3. 不调整当前 parser 对过长或非规范 signed-LEB 的接纳/拒绝策略；它是独立 validator/format-hardening 问题。

## Risks / Trade-offs

合法常量值改变会影响所有使用负 immediate 的现存模块，这是修复预期。审计中的旧 division regression 是有效模块但刻意不编码负常量；新增回归必须直接编码常量，防止再次绕开 parser。
