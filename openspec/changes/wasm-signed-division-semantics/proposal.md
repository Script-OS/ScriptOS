# WASM MVP signed division 溢出终局

## Why

旧 D46 MVP 解释器在已声明支持的整数指令中，`i32.div_s` 与 `i64.div_s` 只检查除数为零，再调用 Rust `wrapping_div`。两个位宽的 `MIN / -1` 因而继续执行并返回成功；[WebAssembly整数除法规则](https://webassembly.github.io/spec/core/exec/numerics.html#op-idiv)要求这种不可表示商触发trap。

本轮用未修改的 `crates/sos-services/src/wasm.rs` 运行8个合法Core模块，并由独立Node WebAssembly engine验证和执行。两个溢出模块均被当前解释器解析成功、返回 `Ok(5)`，独立engine均trap；六个除零、普通除法与MIN余数控制模块的trap/return分类一致。这是有效模块的运算语义偏差，不依赖缺失的validator，也不是编译失败。[逐项审计与原始证据](../poc-to-target-cutover/reviews/20261003-wasm-runtime.md)记录完整边界。

该代码仍只承载POC/VERIFY机制，`runtime-wasm`是占位，WASM-1为TODO且非M1前置。不能把这一缺陷扩大为正式Component runtime、当前Native启动或用户授权问题；也不能将旧错误语义继承到后续Core bring-up。

## What Changes

立项修正保留的MVP signed division：两个位宽的除零及不可表示商统一返回既有 `Error::Trap`；正常除法保持截向零，signed remainder的 `MIN % -1` 仍成功并得到0。增加有效Core模块的边界回归及结果断言，区分执行错误与host Rust panic。

本change修正两个signed division执行分支并增加有效Core模块回归。WASM-1的完整validator、真实Rust Core产物、Component/WIT、host handle adapter和D90接入继续按原任务推进，不开WASM或C5生产apply。

## Capabilities

`skip_specs: true`；沿用已有MVP整数指令语义与外部Core规则，不新增公开ABI、Error variant、engine、状态表或重复规格权威。

## Impact

修改 `crates/sos-services/src/wasm.rs` 两个signed division分支和定向host回归；旧 `service-exec` 的固定fixture/import→syscall/PM退出路径仍归FINAL-1删除门。本项不修复旧路径的所有差异，也不保留向后兼容语义。正常74条指令/6次print fixture保持通过，仅证明其限定机制。
