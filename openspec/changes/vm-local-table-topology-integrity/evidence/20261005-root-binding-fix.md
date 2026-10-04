# ASID root owner 边补验（2026-10-05）

## 根因与边界

独立复审的[待闭合项](../followups/20261005-root-binding-preflight.md)证明：空的 peer root 被 target root 的 PTE 指为本地 child 时，旧 `verify_local_table_topology` 的树内遍历和树外 PTE parent 扫描都不能看见 peer 的 ASID root binding。`free_root(target)` 会按 target 的 shootdown 集回收 peer 页表页；peer active 或 inactive resident 均可重现。输入由内核私有夹具人工腐化，尚无普通用户构造路径或完整 D130 消费者可达性证明。

[VmCore](../../../../crates/sos-kernel/src/vm.rs)现把 exact `TableRef` 传给共同拓扑预检。遍历完成后，在既有有界 `asid_bindings` 中核对每个已发现表页：只要其 index 被另一 root binding 引用，即使该 binding 携带 stale generation，也在首个 effect 前返回 `Corrupt`。target 自身按 exact index+generation 识别；不从 ASID 猜测 root 身份，不增持久 owner ledger。无 ASID 的新 root 仍可在发布前 abort。`prepare_detach_resident_root`、commit 最终重验和 `free_root` 共用此检查；peer 的 active/resident 集绝不合入 target closure。

周边 owner 路径已核：`alloc_root` 可先于 ASID 分配，`asid_slot_for_root` 拒绝 exact 重复绑定，`page_index` 拒绝 stale target handle；D130/D90 和 abort 的释放顺序为 root 后 ASID，使用同一 VM mutation gate。external supervisor seal 不作为本地 child 遍历，合法 leaf 对同一 ResidentPage 的引用不按 table owner 处理。

## 回归与目标工件

| 检查 | 结果 |
| --- | --- |
| `RUST_MIN_STACK=67108864 cargo test --locked --offline -p sos-kernel --lib vm::tests:: -- --test-threads=1` | 65/65 通过。 |
| 同命令加 `--features c4-memory-import` | 71/71 通过；包含 active peer、inactive resident peer、stale peer binding 三项零效果拒绝，及 commit 前变坏状态重验。旧测试覆盖 sealed supervisor、独立 peer、合法 data alias、无 ASID fresh root abort、重复/stale/capacity。 |
| `RUST_MIN_STACK=67108864 cargo test --locked --offline -p sos-kernel --lib --features c4-memory-import lifecycle::tests::d130_ -- --test-threads=1` | 15/15 通过。 |
| nightly-2026-07-20 + `verify-formal-abi.sh` 中 formal C4 kernel 的 exact target/features/RUSTFLAGS，`cargo build --locked --offline` | `sos-kernel-formal-c3` release ELF 构建成功。 |
| 同一 ELF 经仓库 `formal-call-graph.awk`、`formal-call-depth.awk` 和脚本的 51 个 S1 roots / boundary / recursion bound | bootstrap `_start` 63,184/65,536 字节；S1 51/51 通过，最大 `formal_progress_generation_exit_rust` 425,232/507,904 字节。`verify_local_table_topology` 帧 608 字节，`count_and_hash_detachable_root_leaves` 帧 4,208 字节，取自正式 ELF `.stack_sizes`。 |
| `cargo run --locked --offline -p packaging --release --bin build-kernel-artifact -- --elf ... --stack-bytes 65536 --page-table-bytes 262144` | 正式 ELF 打包资源门通过：plan 448 字节，image 26,763,264 字节。 |

测试对 PTE、pool generation/allocated、root/ASID binding（含 active/resident）、free count、closure 次数和目标 hart 快照做零效果比较。commit 夹具在 prepare 后注入 peer root link，最终重验在任何 effect 前 panic；这符合内部不可失败尾段的损坏状态约束。曾在补充 stale 测试时直接对没有 `Eq/Debug` 的 `PoolPageMeta` 数组使用 `assert_eq!`，host 编译报 E0369/E0277；改为既有 `(generation, allocated)` 投影后通过。没有新增硬件 RFENCE/SMP 实测，host closure 计数和 ELF 静态门均不替代硬件证据。

## 变更收口

`rustfmt --check --edition 2021 --config skip_children=true crates/sos-kernel/src/vm.rs`、`git diff --check`、本 change OpenSpec `--strict` 与相对 Markdown 链接检查通过。仅提交 `vm.rs`、本 change 的 followup/proposal/证据；审计报告保持历史原样。Cargo 增量缓存和临时 plan/image/图输出在取证后清理。
