# enabled RAM 联集覆盖验证

## 实现

`PlatformInventory::validate` 先保留原 enabled RAM pairwise overlap 检查，再对每个 enabled `ReservedRam` / `FirmwareReservation` 从 reservation 起点推进覆盖游标：每一步在所有 enabled RAM 中找覆盖当前游标且最远延伸的 tuple；游标到达 reservation end 才接受。RAM tuple 顺序不影响结果，连续边界可接续，有空洞则拒绝。所有结束地址仍使用 `ResourceRange::end()` 的 checked arithmetic。没有复制、排序或修改 inventory ranges，也没有改变 FrameLedger。

## 针对性验收

- `platform::tests::reservations_are_covered_by_the_enabled_ram_union` 覆盖 header memreserve 与 reserved-memory 节点两种来源：乱序的两段相邻 2 MiB RAM 上跨界成功，精确联集首尾边界成功，单一大 tuple 控制成功；带 4 KiB 空洞失败；disabled RAM 不作为覆盖；越界 arithmetic 返回 `InvalidRange`；将范围 budget 限制为 1 时仍返回结构化 `ResourceBudgetExceeded`。
- parser host harness 使用 `aarch64-apple-darwin` target，并设置冻结 QEMU DTB：

  ```text
  SCRIPTOS_QEMU_DTB=/Users/lordcasser/workspace/projects/ScriptOS/target/os-review-20261003/platform-root/qemu-virt-256M-1.dtb
  CARGO_TARGET_DIR=/tmp/scriptos-platform-reservation-target
  CARGO_INCREMENTAL=0 cargo test --manifest-path target/os-review-20261003/platform-host/Cargo.toml \
    --target aarch64-apple-darwin --offline --lib 'platform::tests::' -- --test-threads=1
  ```

  结果：20 passed，包含真实 QEMU DTB 与原 reservation block 重排测试。共享 crate 有 5 条既有 dead-code warning。
- 对照直接编译的原 `frame_ledger.rs` 与 `workspace_memory.rs` host harness，运行 `frame_ledger::tests::adjacent_ranges_merge_before_alignment_and_tails_are_accounted`：1 passed。`FrameLedger::build` 对 RAM 排序、拒绝重叠、合并相邻 interval，再用归一后的区间校验并登记 reservations；该账本语义没有改动。
- 两个独占临时 target 分别峰值约 79 MiB 与 85 MiB。已分别 `cargo clean`，删除约 162.9 MiB；临时 harness 源目录也清理。workspace 原有 `target/` 未动。

## 范围

本验证只确认候选 inventory 的 enabled RAM 覆盖与原 FrameLedger 相邻区间行为，不证明当前 boot minimum、旧固定 REGION、全部启动矩阵或 C6 平台验收。基线误拒绝输入和纯 ledger 对照详见[平台逐项审计](../../poc-to-target-cutover/reviews/20261003-platform-inventory.md)。
