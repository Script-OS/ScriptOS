# B1 v3 golden assertion feature 边界修复（2026-10-05）

## 原因与修改

独立审计固定的 `a04064ac` 基线在默认配置执行 `cargo test -p shared --lib` 时，`boot_policy.rs:1742` 对仅在 `boot-handoff` 下存在的 `M1BootTopologyPolicyProfile::policy_digest()` 无条件调用，报 E0599。当前主树同一基线以隔离 target 再跑 `CARGO_TARGET_DIR=/tmp/scriptos-m1-b1-default-target cargo test -p shared --lib --offline --quiet`，退出 101，唯一编译错误仍为该 E0599。

修复仅在 golden `assert_eq!` 前加 `#[cfg(feature = "boot-handoff")]`。同一测试中构造 topology、SYSTEM/normal 固定索引、零摘要拒绝和其他无权威值层断言仍在默认配置运行；生产方法的 feature、v3 preimage、source/slot/control 布局均未更改。

## 验证与清理

- `CARGO_TARGET_DIR=/tmp/scriptos-m1-b1-default-target cargo test -p shared --lib --offline --quiet`：退出 0，223/223。
- `CARGO_TARGET_DIR=/tmp/scriptos-m1-b1-default-target cargo test -p shared --lib --features boot-handoff --offline --quiet`：退出 0，265/265；包含原 golden v3 向量及四项 pair digest 变化断言。
- `git diff --check`：退出 0。两种配置均有旧代码的 dead-code 警告，没有编译或测试失败。
- 专属 `/tmp/scriptos-m1-b1-default-target` 清理前约 169 MiB，测试后已删除；主树 `target` 未触碰。

本项只关闭 B1 2.4 的测试 feature 回归。B1 2.2/2.3 尚无真实双 kernel artifact/manifest producer、HiveBase 批准、initial grants、source lease 或 guest 验收；assembler 与普通 loader 的生产主链仍由原 F1/F2/BP3 接续。
