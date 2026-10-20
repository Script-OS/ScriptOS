# BP3 PM 启动回执的进程 epoch（2026-10-20）

## 不变量与接线

普通进程的 `StartOrdinary` 成功回执现为 `[Started, lifecycle_epoch]`；失败回执的第二字必须为零。PM 仅在同一 StartPermit 的 typed `StartCommit::Started` epoch 与已保存的 `AcquireStartTargetProcess` 进程 epoch 相等时回复成功。不一致时保留原 Commit 调用和许可，不关闭许可或回复成功。内核 Reply gate、公共 codec 与 assembler Invocation continuation 使用同一回执形状；assembler 在完成 Invocation Close 前保留 typed 回执。这个 epoch 是进程实例标识，不表示业务 Ready。

## 验证

- `cargo test -p shared --lib`：358 通过。
- `cargo test -p scriptos-system-services --lib`：373 通过。
- `cargo test -p scriptos-system-services --bin scriptos-pm`：34 通过；覆盖 Commit epoch 不一致时不 Reply、取消 Invocation 后 exact Reply 消费及失败路径零 epoch。
- `RUST_MIN_STACK=16777216 cargo test -p sos-kernel --lib --features formal-m1 start_reply_requires_epoch_only_for_started`：1 通过；内核拒绝 Started 零 epoch、失败非零 epoch。
- `RUST_MIN_STACK=16777216 cargo test -p sos-kernel --lib --features formal-m1 canonical_pm`：1 通过。

默认 kernel 全集测试在未增大栈时，于未修改的 `boot_generation::tests::failed_production_materialization_keeps_transaction_until_exact_terminal_retry` 栈溢出中止；未将其计为本片通过。此片尚无 loader 到 assembler 的 scoped launch、status、stop；PM 的 Started 也不构成图目标 Ready 或 M1 Guest 验收。
