# 旧 guest 生命周期说明对账证据

复核基线为 `e953132b8c05a6168e39d9385dd4d901afcc9151`。

## 源码事实

- `crates/hivebase/src/lifecycle.rs` 定义 `MAX_GUESTS = 8`。guest 表槽位数不等于页表池组数。
- `crates/hivebase/src/alloc.rs` 由 `FRAME / PT_GROUP_STRIDE` 定义 `PT_POOL_GROUPS`，编译期断言为 64。
- `lifecycle::destroy` 仅在状态为 `GuestState::Running { .. }` 时返回 `BadHandle`。因此 Ready、Dead、Done 当前均能进入后续资源回收路径。
- `workspace::ws_destroy_impl` 在调用 `lifecycle::destroy` 前，独立比较目标上下文地址与 `current_guest_ptr()`，命中当前活动 guest 时返回 `ERR_INVALID_ARG`。这是 workspace API 的额外边界守卫，不是 lifecycle API 的通用 all-hart quiescence 证明。

## 历史观察的边界

[2026-10-04 逐项报告](../poc-to-target-cutover/reviews/20261004-legacy-guest-lifecycle.md)记录了宿主 harness 使用原 lifecycle 控制流观察到 Ready guest 回收成功。该报告的 allocator/backing 接缝是受控宿主模型；它只佐证历史 Ready 路径，不证明真实物理内存、正式停止/排空、TLB/fence 或正式生命周期合同。

同一报告中的 backing 初始化缺口已由独立项目修复并验证。本 change 只校准容量和状态说明，不合并 backing 实现，也不把其修复列为本 change 的工作。

## 变更与检查

本 change 仅更新 `lifecycle.rs` 模块头与 `destroy` 文档注释，以及本 change 的 proposal/tasks/证据和总审计报告的一条后续跟踪；不改运行时代码，不新增或运行测试。

- `openspec validate legacy-guest-lifecycle-contract-reconciliation --strict`：通过。
- `openspec validate poc-to-target-cutover --strict`：通过。
- `rustfmt --check crates/hivebase/src/lifecycle.rs`：通过。
- `git diff --check`（限定于本 change 文件）：通过。
- 相对 Markdown 链接检查（proposal、证据、总审计报告）：所有目标存在。
