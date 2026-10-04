# Random quality 拒绝分类修正

## Why

[RandomInterface v1.1 §5](../../../docs/interfaces/service-protocols/random-interface-v1.1.md)规定 shape/range/保留位错误返回 `InvalidRequest`，合法编码但不匹配生产 profile 的 quality 返回 `NotAuthorized`。共享 codec 接受已定义的 `Cryptographic=1` 与 `DeterministicTest=2`；生产 `EntropyRuntime::serve_random_fill` 在后者分支却返回 `InvalidRequest`（当前输入 `entropy.rs:1032–1042`）。

这是明确的拒绝分类偏差，不是随机数输出、权限放行或普通用户可达性证明。该分支在生成和 Buffer Describe 前拒绝；当前 C4 无普通 RandomFill 客户端，本轮没有 guest 重现。既有40项测试通过，但不覆盖这个生产 provider status。

## What Changes

立项修正生产 quality/profile 拒绝，使其消费既有分类；为合法 quality 不匹配与 malformed quality 分别验证无生成、无 counter 推进、无 Buffer 内容 effect。保持拒绝发生在首个相关 effect 前。

本 change 已按 [tasks](tasks.md) 修正主线 Rust 并完成隔离 host、生产构建及栈门验证；没有修复后的 guest RandomFill 证据，不开放 C5 apply。

## Capabilities

`skip_specs: true`；现有规格已经定义行为，只修正其实现，不复制规格权威。

## Impact

拟修改仅限 Entropy production RandomFill 的 quality 拒绝分支与必要的定向回归。保持 wire、closed enum、profile、权限、bulk custody、DRBG、预算与 deterministic provider 隔离。Native/WASI 消费者仍由已有 C5/后续窗口交付。

证据见[Entropy/RNG 逐项审计](../poc-to-target-cutover/reviews/20261003-entropy-rng.md) E16。
