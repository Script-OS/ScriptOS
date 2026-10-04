# Boot slot 认证边界的定向负例语料

## Why

[boot-slot v1.1 §3/§7](../../../docs/interfaces/storage-formats/boot-slot-v1.1.md)要求拒绝 malformed/weak key、非 canonical 签名和不合法 header/range，并提供对抗语料。当前 shared slot 模块的五项测试明确覆盖 capacity、flags、padding、roster duplicate/unknown、一般 signature mismatch、payload digest 和 sequence；在本次限定检查的 slot owner、相邻 boot-store/raw-image 与 formal harness 中，没有定位到 weak/malformed slot key、noncanonical signature 及若干 header 边界的专项输入断言。

这是 owner 侧验证覆盖缺口。当前认证调用 `verify_strict`；锁定依赖源码有 small-order 拒绝。已有 C4 post-repair 实际 signature-bit 负例和 HS 拒绝证据，不能因早期 magic 变异记录而否认它。本项没有确认认证绕过，不重开 C4 验收，也不声称全仓没有其它覆盖。范围、原始测试日志及历史更正见[逐项审计](../poc-to-target-cutover/reviews/20261003-boot-trust.md)。

## What Changes

在现有 `shared::boot_slot` 测试模块补齐可重复的 key/signature 专项向量和 header/range 负例。每个 crypto case 保持其它 header 字段有效，使用 known roster key，确保实际进入目标验签分支；同时保留合法正对照。语料不接触外部私钥，不修改验证算法、roster、policy epoch、wire version 或启动事务。

本 change 已在现有 `shared::boot_slot` owner 测试模块补入负例；验证实现未修改。HiveBase hardware/transport、candidate install/acceptance 和普通用户执行分别沿原任务推进，不纳入这个最小闭环。

## Capabilities

`skip_specs: true`；已有规范的验证补全，不新增 capability、receipt、authority、状态机或兼容路径。

## Impact

仅修改 `crates/shared/src/boot_slot.rs` 的测试区。若新语料发现实现违约，保留失败证据并单独立项，不在本项静默修算法。运行定向 host 门并清理自有 Cargo target；这些结果不代替 HS/DMA/QEMU 或完整 BOOT-1 验收，不改变唯一 ActiveBatch/C5 apply。
