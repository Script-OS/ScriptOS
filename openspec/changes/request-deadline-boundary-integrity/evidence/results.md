# 请求期限等号边界验证记录

## 范围核对

原[审计](../../poc-to-target-cutover/reviews/20261003-start-transaction.md)和[2026-08-31 LIFE-1 债务](../../poc-to-target-cutover/plan.md)均指出有限请求等号仍被接受。逐个核对 `sos-kernel` 内的 deadline 比较后，修正 lifecycle ordinary Start、ProcessSelf DescribeBootContext、Buffer DescribeLocalWindow、production MM/post-MM StartCommit、Buffer snapshot 与 bulk custody、MemoryControl 和 Device 的请求准入，以及 bulk custody 发布前的最后 fallible gate。入口 gate 在访问 descriptor 和 mutation 前拒绝；bulk custody 的后续 gate 在映射发布前拒绝。保留两个 LaunchAuthority scope 的 `now > ceiling`、grant 的独立到期语义、Wait/Invocation 已有 `now >= deadline`、MM wait immediate path，以及零 deadline 的 Close/ClockNow/IRQ Ack。

原 `formal_route_launch_transaction_end_to_end` 的正常请求由 deadline `(50,3)` 改成 `(51,3)`，测试时刻仍为 `(50,3)`。Prepare 的等号、过期与错 epoch 请求先于描述符/AS 消费被拒，随后原请求成功；Stage 被拒后源 File handle 仍可用且 pending 为零；Commit 被拒后 Prepared、pending、StartPermit 保持原状，随后原请求成功。成功结果的过期 replay 也先被拒，而未来期限 replay 继续返回缓存结果。Process、Buffer、MemoryControl 与 Device 的现有 corpus 增加等号边界；bulk custody 等号准入和发布前等号均被拒，未推进 custody。

## 已执行

- `CARGO_TARGET_DIR=/tmp/scriptos-request-deadline-target CARGO_INCREMENTAL=0 RUSTC="$(rustup which rustc --toolchain stable)" RUST_MIN_STACK=67108864 rustup run stable cargo test --locked --offline -p sos-kernel --lib -- --test-threads=1`：998 passed，0 failed。定向 `formal_route_launch_transaction_end_to_end` 先通过，最终整套 host corpus 再通过。
- 同一独占 target、stable rustc 执行 `rustup run stable cargo check --locked --offline -p sos-kernel --target riscv64gc-unknown-none-elf`：通过，覆盖 production MM/post-MM 的 target cfg 编译。
- `rustup run stable rustfmt --check --edition 2021` 对五个改动 Rust 文件、`openspec validate request-deadline-boundary-integrity --strict --no-interactive` 与本项 `git diff --check` 均通过。独占 Cargo target 验证后清理；共享 `target/` 未动。

host route 及目标编译不证明真实 BootMonotonic tick、scheduler、guest trap 或 C5 普通用户路径已运行。授权 ceiling 的截止 tick 可用语义未改变；本项不推进 C4/C5 总门。
