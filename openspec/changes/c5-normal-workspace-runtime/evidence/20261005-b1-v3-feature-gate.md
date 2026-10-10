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

## Root 独立复验

固定修复提交 `0f2ad2fe68ec9b807b3637ef58feb4fae84dc61e`，逐项核对 636 个仓库构建输入的 Git blob、SHA-256、字节数与执行位；相比原失败基线 `a04064ac`，全部 crates 仅多出该 assertion 的一行 feature gate。生产方法、v3 preimage、golden bytes 和其余 635 个构建输入均未变化。

Root 在冻结输入上以 `--locked --offline` 独立运行同一真实 shared library test case `boot_policy::tests::m1_boot_topology_validates_stages_and_kernel_revisions`：default 为 RC0、1 passed/222 filtered；`boot-handoff` 为 RC0、1 passed/264 filtered。源文件及 Cargo.lock 的摘要和执行位在运行后均保持原值。上面的 223/265 全套结果属于实施方，Root 本次只复跑这个因果用例。

完整 argv、环境、stdout/stderr、修复输入清单及可重建 delta 见[独立复验归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-v3-and-assembler-20261005/repair-verification.tar.gz)与[成员校验清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-v3-and-assembler-20261005/repair-manifest.json)。归档保留原失败证据的引用，不重复打包 baseline 源码或编译缓存。本次没有 guest、签名或登录/app-deps 验收结果；B1 2.2/2.3 保持开放。
