# 实施证据（2026-10-04）

本项只同步 `crates/mem/README.md` 中消费者、授权边界和 host 控制区大小；没有改 allocator、client、消费者实现或预算。

## 证据对照

- `crates/system-services/src/bin/package.rs` 以 `NativeHeap` 支持同一 Package `GlobalAlloc`；catalog 保留至服务 D90，scratch 按精确分配释放。`crates/system-services/src/bin/assembler.rs` 使用同一 NativeHeap 暂存 preparation，在 Ready 前完成 dealloc、Decommit、Release。
- [MEM-HEAP-1 逐项审计](../poc-to-target-cutover/reviews/20261003-native-heap.md)确认 Package/assembler 的实现与 C4 限定 owner/incarnation；独立原[C4 出口记录](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)保留受限 root 启动和故障回收证据。二者不证明 ordinary consumer、完整 H3/H4 跨层矩阵、H5/H6 或完整硬件门。
- 原审计执行69项既有 host tests，未执行本项新测试；`02-runtime-native-memory-heap.stdout` 实际报告 `Heap=912 NativeHeap=1136 AnonymousMemory=176 Page=9304`。这些是 host `size_of`，没有换算成 guest/Wired 预算。
- 5872-byte RV64 heap 编译探针是旧证据，本轮没有重新构建；README 将其明确保留为历史口径。

## 验证

- `openspec validate native-heap-consumer-evidence-reconciliation --strict` 通过。
- 本项及 README 所有相对 Markdown 链接可达。
- `git diff --check` 通过；没有运行 Cargo，也没有修改 crate 代码、allocator 行为、授权、budget 或 C5 状态。
