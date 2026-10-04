# WASM signed-LEB 负常量解码修正

## Why

`crates/sos-services/src/wasm.rs` 的 `rd_i32`/`rd_i64` 在遇到多字节负 signed-LEB 时，从前续字节位数开始符号扩展，没有计入末字节的 7 个数据位。合法负 `i32.const`/`i64.const` 因而可能变成另一个整数。前一项 signed division 修复在测试中用减法生成负操作数，刻意绕过了该 parser 缺陷；原证据将此项明确列为独立问题。

## What Changes

仅修正两个宽度的 signed-LEB 符号扩展起点，并加入经真实 `parse`/`run` 执行的有效 MVP 模块回归。保持现有 `Error` 分类、WASM 支持面与 division change 不变。

本 change 已实施；验证和修复前观察见[results](evidence/results.md)。

## Capabilities

`skip_specs: true`；这是既有 MVP 常量解码语义的实现修正，不新增 ABI、error variant、运行时依赖或正式 WASM 支持承诺。

## Impact

仅修改 `crates/sos-services/src/wasm.rs` 的 `rd_i32`/`rd_i64` 与针对性测试，以及本 change 的证据文件。完整 validator、未知编码拒绝策略、Component/WIT、WASM-1 和 Native/C5 启动路径均不属于本项。

规范依据为[WebAssembly Core 3.0 binary values](https://webassembly.github.io/spec/core/binary/values.html#integers) signed LEB128 two's-complement 规则。缺陷由已完成的 [signed division change 审计记录](../wasm-signed-division-semantics/evidence/results.md)单独指出，division change 本身保持不变。
