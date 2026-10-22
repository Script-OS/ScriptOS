# A3：按挂载容量计算 Raw mutation 工作上界

RawStore 原 `CommitObjectPut` / `CompareExchangeRef` 的运行期 Block Start 预算始终使用 1 GiB 支持上限的 26 页 Allocation tree；当前 M1 normal 区为 63 个 segment，完整 Allocation tree 实际只有 3 页。预算是在收到父 Raw Invocation 后、执行 nested Block 调用前建立的同请求累计上限；它不修改 Raw plan、写入页数、设备操作或已有的 Audit 物理下限。

现在用已验证的 mounted anchor `committed_capacity_bytes` 计算与 RawStore Allocation tree authoring 相同的 leaf/internal 层数；容量必须满足最小值、arena/segment 对齐和现有 1023-segment 上限。Audit 物理下限与两种 mutation 工作上限复用这一页数。Commit 与 CAS 的 read/COW/record/segment-header/transaction/Flush 及四次 Block 尝试界保持原式。63 segment 时两种 nested 上界从 980/424 收紧为 **888/332**；1023 segment 时仍为 **980/424**。父 Raw Start、Raw 请求重试及其他请求的成本仍另计。

## 验证

- `cargo test --offline -p scriptos-system-services --bin scriptos-raw-store --quiet`：2 通过，0 失败。聚焦用例核 63/1023 segment 的 Allocation tree 3/26 页、Commit/CAS 888/332 与 980/424，及超出已支持容量时拒绝。原 Audit 两代物理下限仍为 112/158 页。`git diff --check` 通过。
- 用户授权的既有 Ed25519 测试密钥用于 generation 82。`build-m1-machine.py` 的 28 个构建调用通过，`source_inputs_unchanged=true`，source SHA-256 `5ecf30dc7f85f03e19b0633288251829138d802e318d4a1c0582f43df92d6e5e`；`completed.json` SHA-256 `e0e54ec6cf4be55de66b674df31ccccc9ff5773a8bf6d013cbf03dd78e408617`。Native Stack/SP proof 为 PASS、13 roots、输入稳定，收据 SHA-256 `bd3c40068862779cb83bcd1bb09d7c485b99a7cc99f235b096d802130dc7fd2a`。正式工件在 `/private/tmp/scriptos-m1-a3-allocation-budget-generation82-20261022-output`。
- 同源严格 `--native-namespace-mainline --ordinary-completion-consume` Guest **PASS**：九个规范 Ready，Namespace mainline 与普通 Completion consume 完成；1518 条公开事件、1141.090 秒，QEMU/GDB 返回 0、无超时、`inputs_stable=true`。收据 SHA-256 `f4383034b4ddc31fa4a076282abf13e8f1d9ad41ff6fec197acca8f3fe1cc425`；停止盘、事件与收据位于 `/private/tmp/scriptos-m1-a3-allocation-budget-generation82-20261022-guest-completion`。

这只消除当前容量的静态高估，使隔离的 Audit 恢复再写一批上界可按 63-segment 的 1692 次和最大容量的 1876 次继续核算。Kernel 尚未在父调用准入时预约子工作，普通 Commit 与 Audit 批次仍不能在 2048 窗口内同时全额预约；`DescribeCapacity` claim 扫描及 Package 总调用也未由本片收紧。2.3d、2.3r、A3 与完整 M1 继续开放。
