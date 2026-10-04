# 验证记录

## 实施

`CommitmentLedger::transition` 现在 checked-adds 候选 Preserve 和 resident aggregate；任一和不可表示时返回 `OverCommitted`，然后才比较既有 ceiling，仍在单一发布点更新 ledger 与 region。已提交状态观察器继续用于已提交状态。

核对范围：`mm_core.rs` 定义纯 commitment 模型且顶部注明尚未接入 production trap/IPC；同 crate Native MM registry 位于 `mm_registry.rs` 与 `mm_registry_anonymous.rs`。已定位的跨 crate 使用者是 `sos-kernel/src/fault.rs` 的 host 闭环 fixture。没有据此推断生产调用链或更广的 MM 接线状态。

## 命令与结果

- `CARGO_TARGET_DIR=/tmp/scriptos-mm-commitment-overflow-target cargo test -p scriptos-system-services --lib mm_core::tests`：17 passed，0 failed；包括原 14 项、Preserve aggregate overflow、resident aggregate overflow、整页可表示上界成功三项。
- `CARGO_TARGET_DIR=/tmp/scriptos-mm-commitment-overflow-target cargo test -p sos-kernel --lib mm_stack_growth_plan_and_kernel_zero_install_form_one_host_closed_loop`：1 passed，0 failed。
- `openspec validate mm-commitment-candidate-overflow --strict`：valid。
- `rustfmt --check crates/system-services/src/mm_core.rs`：通过（RC 0）。
- `git diff --check -- crates/system-services/src/mm_core.rs openspec/changes/mm-commitment-candidate-overflow`：通过（RC 0）。
- `openspec validate mm-commitment-candidate-overflow --strict`：valid（RC 0）。

构建使用独占 target 路径。检查完成后删除该路径；没有清理共享 `target` 或其他 agent 的缓存。测试只证明 host 纯模型和 kernel host fixture，不证明真实 backing、生产 MM IPC、硬件 fence、启动或 C5 应用链。
