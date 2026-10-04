# Native heap 当前消费者与控制区证据同步

## Why

[`crates/mem/README.md`](../../../crates/mem/README.md) 的无日期当前段仍称实际 Package consumer、匿名授权及正式 Native consumers 尚未接入，并把原 Package grant/十一根 guard 阻塞作为现在时。当前 Package 已通过同一 NativeHeap 提供全局 allocator，assembler 在 Ready 前确切完成 Decommit/Release；受限 C4 授权和 phase exit 已有独立证据。

README 的当前 host 大小还写 NativeHeap1128/AnonymousMemory168 bytes，本轮既有测试实际输出1136/176 bytes。这些是当前 host 结构大小，不能直接替代 RV64 ELF、wired 或调用深度门。

## What Changes

仅同步 README 的当前消费者、授权和 host 控制区大小表述（当前输入行48–50、68–70、89–92）。区分 caller-arena bootstrap、受限 Package/assembler 消费者、原编译探针与当前运行证据，引用原 C4 出口及本轮审计。

本 change 已实施，仅同步 README 当前消费者、授权与 host 控制区证据。完整 H3/H4、H5/H6、ordinary admission、压力回收和硬件证据门仍保留。

## Capabilities

`skip_specs: true`；同步既有实现事实，不另写 allocator 规范，不改变 D122 的 authority、生命周期或安全要求。

## Impact

修改仅限 `crates/mem/README.md`；不修改 allocator/client/消费者、MM/HS wire、权限、profile、资源预算或 C5 apply 状态。Memory Service 的 grants 状态由[原匿名内存同步项](../anonymous-current-evidence-reconciliation/proposal.md)持有，phase/roster 状态另项处理。

证据见[Native heap 逐项审计](../poc-to-target-cutover/reviews/20261003-native-heap.md)。69 项既有 host tests 不代签本轮未执行的 QEMU、RV64 或普通程序运行。
