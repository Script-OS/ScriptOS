# StartPermit 终态观察关闭寿命（2026-10-05）

## 实施边界

修复前的[14 项审计](../../poc-to-target-cutover/reviews/20261003-d90-completion.md)通过真实 typed PublishedD90 completion 观察到：source HandleTable 仍持有原 StartPermit raw，但 target finalization 提前推进 permit generation，ACK 前后 typed Close 都返回 `StalePermit`。

本次只改[原 lifecycle 状态机](../../../../crates/sos-kernel/src/lifecycle.rs)。`Consumed`/`Aborted` 在同一 bounded permit slot 中记 `observation_open` 和 `target_finalized`：普通 StartPermit 有一条线性观察；BootRoot 的 Unissued 不虚构观察，Reserved/Published 才保留。target finalization 仍一次性归还 launch reservation 与 draft budget；观察尚在则保留终态 slot，关闭后才推进 generation。若先 Close，target finalization 才回收；MAX generation 进入 Retired。未增新的 registry、无界历史、wire 或 profile 容量。

ordinary typed Close、BootRoot 专用 Close、holder PublishedD90 final handle commit 在机械摘掉 exact table observation 后调用同一释放点。coordinator freeze 与 final-handle preflight 对仍存活的 terminal observation 接纳，对错误或已关闭的对象 fail closed；原 HandleTable raw 错误先于 permit 状态判断。target finalization 后的旧 `StartCommit` 返回 `StalePermit`，不重新授予启动权；completion/ACK 仍由原 Process tombstone 持有。

## 验收

| 门 | 结果 |
| --- | --- |
| `RUST_MIN_STACK=67108864 cargo test --locked --offline -p sos-kernel --lib lifecycle::tests:: -- --test-threads=1` | 155/155 通过。 |
| 同上增加 `--features c4-memory-import` 并运行完整 `--lib` | 1116/1116 通过，含 BootRoot canonical final release、PM 先关闭 child observation、coordinator Move/escrow 闭包与 D90 回归。 |
| `terminal_observation_closes_on_both_sides_of_typed_completion_and_ack` | 原审计夹具转正：实际 typed freeze、D130 detach、6 页 scrub receipt、PublishedD90 completion；Close 在 completion 前、completion 后 ACK 前、ACK 后均成功一次。ACK 后 Process 槽先再占用，旧 permit Close 不影响下一代；holder 的 terminal child observation 在同次 typed D90 final handle commit 被回收。 |
| `aborted_terminal_observation_and_target_release_commute`、`terminal_permit_max_generation_retires_after_both_release_orders` | Aborted 的先后顺序、单次预算归还、MAX generation 退休与旧 raw 拒绝通过；这两项在私有状态机层直接触发 target 回收，不冒充完整 ordinary PM finalization。 |
| `finalized_observation_holds_permit_capacity_until_exact_close` | 单 permit 槽在终态观察尚在时对下一次 StartPrepare 返回 `ResourceExhausted` 且 launch 预检零效果；exact Close 后同一请求取得下一代 permit。 |
| nightly-2026-07-20 的正式 C4 kernel ELF 构建，按 `verify-formal-abi.sh` 同一 target/features/RUSTFLAGS、`formal-call-graph.awk`/`formal-call-depth.awk` 的 boundary/递归域和 51 个 S1 roots | release ELF 成功；bootstrap `_start` 63,200/65,536 字节，S1 51/51 通过，最大 `formal_progress_generation_exit_rust` 425,232/507,904 字节。 |
| `build-kernel-artifact` 对同一正式 ELF，`--stack-bytes 65536 --page-table-bytes 262144` | 资源打包门通过，plan 448 字节、image 26,763,264 字节。 |

首次容量测试错误地把夹具 `prepare_launch` 自行安装 AddressSpace raw 的表变化算作被拒绝请求的 effect；改为显式安装一次 raw 后，连续两次调用生产 `start_prepare` 验证拒绝与重试。完整 C4 回归还发现 BootRoot 重复 Close 的错误优先级被新增状态预检改为 `StalePermit`；将预检移到 exact raw resolve 后，原 `StaleHandle` 回归通过，完整 1116 项通过。这些失败没有被记作成功门。

以上是 host 机制与目标 ELF 静态证据。D90 fixture 使用 Noop publication、trusted scrub receipt 与一个私有 terminal child 状态；未运行真实普通 PM、production trap、硬件清零/RFENCE、DeathJournal、登录/shell 或完整用户启动。普通 PM 接线仍由 C5 Native launch 持有。

`rustfmt --check --edition 2021 --config skip_children=true crates/sos-kernel/src/lifecycle.rs`、`git diff --check`、本 change OpenSpec `--strict` 和 Markdown 相对链接检查通过。仅提交本 change 文档与 `lifecycle.rs`；本轮临时 ELF 图、plan/image、log 和 Cargo debug incremental 缓存取证后清理。
