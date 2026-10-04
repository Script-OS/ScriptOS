# VmCore 本地页表树拓扑修复（2026-10-05）

## 代码边界

[VmCore](../../../../crates/sos-kernel/src/vm.rs) 在整根 detach 的 prepare 与 commit 最终重验、`free_root` 首个 PTE effect 前使用同一个有界本地表拓扑检查。遍历只使用现有 `POOL_PAGES` 上限的临时数组，拒绝同根重复/环、超过 Sv39 L2→L1→L0 的本地表路径，以及其它已分配本地表对目标树中任一表页的引用。external supervisor seal 由原校验负责且不作为本地子表；合法多个 leaf 指向同一 ResidentPage 不属于表页 alias。未增持久 owner 表、wire 或 profile 容量。

## 验证

- 默认配置 `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --lib vm::tests:: -- --test-threads=1`：61/61 通过。C4 配置 `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --lib --features c4-memory-import vm::tests:: -- --test-threads=1`：67/67 通过，包含三项原错误观察转为拒绝、commit 前再验、合法 leaf alias、无 ASID unpublished root 释放、原 map/unmap/protect/device、seal、stale 和容量测试。
- `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --lib --features c4-memory-import lifecycle::tests::d130_ -- --test-threads=1`：15/15 通过。此前未设置 `RUST_MIN_STACK` 的同组运行因主机测试线程栈溢出退出；它不构成目标 ELF 栈证明。
- 使用 `crates/boot/verify-formal-abi.sh` 的 nightly-2026-07-20、`targets/scriptos-rv64.json`、release feature 与 Rust/link flags 在独立 Cargo target 构建 `sos-kernel-formal-c3` 成功。按脚本相同 `formal-call-graph.awk`/`formal-call-depth.awk` 提取新 ELF：bootstrap `_start` 63,184/65,536 字节；51 个 S1 root 全通过，最大 `formal_progress_generation_exit_rust` 425,232/507,904 字节。`verify_local_table_topology` 栈帧 592 字节，`count_and_hash_detachable_root_leaves` 4,208 字节；栈数来自 ELF `.stack_sizes`，不是主机测试计数。
- `rustfmt --check --edition 2021 crates/sos-kernel/src/vm.rs`、`git diff --check`、本 change OpenSpec strict validation 与 Markdown 相对链接检查通过。提交范围只含 `vm.rs` 与本 change 文档。

三项坏拓扑由内核私有测试夹具注入，没有证明普通用户能构造该状态。未运行新 guest RFENCE/SMP 或完整 C4 十一根；既有 C4 正常验收不因修复被重标。原错误观察见[VM 逐项审计](../../poc-to-target-cutover/reviews/20261003-vm-mapping.md)。独立构建缓存验证后清理，保留已有正式签名工件。
